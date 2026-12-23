use super::context::CommandContext;
use super::output::Output;
use super::{BasesCmd, BasesExportFormat, BasesQuery, Pagination};
use crate::bases::{eval::Environment, format::BaseDocument, query::Query, value::Value};
use crate::operation::{ErrorCode, OperationError};
use crate::storage::{Storage, documents::DocumentSnapshot};
use anyhow::{Result, ensure};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, atomic::AtomicBool};

mod edits;

fn invalid(error: anyhow::Error) -> anyhow::Error {
    if error.downcast_ref::<OperationError>().is_some()
        || error.downcast_ref::<std::io::Error>().is_some()
    {
        error
    } else {
        OperationError::new(ErrorCode::InvalidInput, format!("Bases: {error:#}")).into()
    }
}

fn operation_error(error: anyhow::Error, cancelled: &AtomicBool) -> anyhow::Error {
    if crate::operation::error_code(&error) != ErrorCode::PartialCompletion
        && cancelled.load(std::sync::atomic::Ordering::Relaxed)
    {
        OperationError::new(ErrorCode::Interrupted, "Bases operation cancelled").into()
    } else {
        invalid(error)
    }
}

fn base_path(storage: &Storage, path: &str) -> Result<()> {
    storage.document_path(path)?;
    ensure!(
        Path::new(path).extension().is_some_and(|ext| ext == "base"),
        OperationError::new(
            ErrorCode::Unsupported,
            "Bases commands require a .base path"
        )
    );
    Ok(())
}

fn parse(source: &str) -> Result<BaseDocument> {
    BaseDocument::parse(source).map_err(invalid)
}

fn validate(document: &BaseDocument) -> Result<Vec<String>> {
    ensure!(
        !document.config.views.is_empty(),
        OperationError::new(ErrorCode::InvalidInput, "Base has no views")
    );
    let mut warnings = Vec::new();
    for (index, view) in document.config.views.iter().enumerate() {
        if view.layout.supported() {
            Query::compile(document, index).map_err(invalid)?;
        } else {
            warnings.push(format!(
                "View {:?} uses unsupported layout {:?}; configuration retained.",
                view.name,
                view.layout.name()
            ));
        }
    }
    Ok(warnings)
}

fn saved(snapshot: &DocumentSnapshot, changed: bool) -> Result<Output> {
    Output::new(
        json!({"path": snapshot.id(), "revision": snapshot.revision(), "changed": changed,
            "persisted": true}),
        format!("{}\t{}\n", snapshot.id(), snapshot.revision()),
    )
}

fn value(value: &Value) -> serde_json::Value {
    let data = match value {
        Value::Null => serde_json::Value::Null,
        Value::Boolean(value) => json!(value),
        Value::Number(value) if value.is_finite() => json!(value),
        Value::Number(value) => json!(if value.is_nan() {
            "NaN"
        } else if value.is_sign_positive() {
            "Infinity"
        } else {
            "-Infinity"
        }),
        Value::String(text) | Value::Image(text) | Value::Icon(text) | Value::Html(text) => {
            json!(text.display())
        }
        Value::Date(_) => json!(value.to_text().display()),
        Value::Duration(value) => {
            json!({"months": value.months, "milliseconds": value.milliseconds})
        }
        Value::File(path) | Value::Host(path) => json!(path),
        Value::List(values) => json!(values.iter().map(self::value).collect::<Vec<_>>()),
        Value::Object(values) => json!(values.iter().map(|(key, item)| {
            json!({"key": self::value(&Value::String(key.clone())), "value": self::value(item)})
        }).collect::<Vec<_>>()),
        Value::Link(link) => json!({
            "target": self::value(&Value::String(link.target.clone())), "source": link.source,
            "display": link.display.as_deref().map(self::value),
        }),
        Value::Regex { pattern, flags } => json!({"pattern": pattern, "flags": flags}),
    };
    let mut output = json!({"type": value.type_name(), "value": data});
    if let Value::String(text) | Value::Image(text) | Value::Icon(text) | Value::Html(text) = value
        && text.utf8().is_err()
    {
        output["utf16"] = json!(text.0);
    }
    output
}

fn values(values: &BTreeMap<String, Value>) -> BTreeMap<&str, serde_json::Value> {
    values
        .iter()
        .map(|(key, item)| (key.as_str(), value(item)))
        .collect()
}

fn query(
    storage: &Storage,
    args: BasesQuery,
    page: Option<Pagination>,
    export: Option<(BasesExportFormat, std::path::PathBuf, bool)>,
) -> Result<Output> {
    base_path(storage, &args.path)?;
    let snapshot = storage.load_document(&args.path)?;
    let document = parse(snapshot.source())?;
    let (view_index, view) = document.view(args.view.as_deref()).map_err(invalid)?;
    let mut query = Query::compile(&document, view_index).map_err(invalid)?;
    query
        .set_search(args.search.as_deref().unwrap_or_default())
        .map_err(invalid)?;
    let cancelled = Arc::new(AtomicBool::new(false));
    let _signal = super::input::InterruptGuard::new(&cancelled)?;
    let result = (|| {
        let metadata = storage.load_vault_metadata(&cancelled)?;
        query.execute(
            &metadata,
            &Environment {
                host: Some(args.path.clone()),
                ..Environment::default()
            },
            &cancelled,
        )
    })()
    .map_err(|error| operation_error(error, &cancelled))?;
    if let Some((format, path, overwrite)) = export {
        let text = crate::bases::export::export(
            &query.columns,
            &result,
            matches!(format, BasesExportFormat::Markdown),
        )
        .map_err(invalid)?;
        ensure!(
            !cancelled.load(std::sync::atomic::Ordering::Relaxed),
            OperationError::new(
                ErrorCode::Interrupted,
                "Bases export cancelled before publication"
            )
        );
        let mut output = Output::new(
            json!({"path": path, "source": args.path,
            "revision": snapshot.revision(), "view": view.name, "rows": result.rows.len(),
            "persisted": true}),
            format!("{}\n", path.display()),
        )?;
        output.warnings = result.diagnostics;
        return output.after_publication(if overwrite {
            crate::fsutil::atomic_write_preserving_permissions(&path, text.as_bytes())
        } else {
            crate::fsutil::atomic_create(&path, text.as_bytes())
        });
    }
    let page = page.expect("queries provide pagination");
    let total = result.rows.len();
    let next = total.saturating_sub(page.offset) > usize::from(page.limit);
    let rows: Vec<_> = result
        .rows
        .iter()
        .enumerate()
        .skip(page.offset)
        .take(usize::from(page.limit))
        .map(|(index, row)| json!({"index": index, "path": row.id, "values": values(&row.values)}))
        .collect();
    let groups: Vec<_> = result
        .groups
        .iter()
        .filter_map(|group| {
            let indexes: Vec<_> = group
                .rows
                .iter()
                .copied()
                .filter(|index| {
                    *index >= page.offset
                        && *index < page.offset.saturating_add(usize::from(page.limit))
                })
                .collect();
            (!indexes.is_empty()).then(|| {
                json!({"value": value(&group.value), "row_indexes": indexes,
            "summaries": values(&group.summaries)})
            })
        })
        .collect();
    let mut output = Output::new(
        json!({
            "path": args.path, "revision": snapshot.revision(),
            "view": {"index": view_index, "name": view.name, "layout": view.layout.name()},
            "columns": query.columns, "items": rows, "groups": groups,
            "summaries": values(&result.summaries), "matched": result.matched,
            "total": total, "limit": page.limit, "offset": page.offset,
            "next_offset": next.then(|| page.offset + usize::from(page.limit)), "complete": true,
        }),
        rows.iter()
            .map(|row| row["path"].as_str().unwrap_or_default())
            .collect::<Vec<_>>()
            .join("\n")
            + "\n",
    )?;
    output.warnings = result.diagnostics;
    Ok(output)
}

pub(super) fn run(context: &CommandContext, action: BasesCmd) -> Result<Output> {
    ensure!(
        context.config.features.bases_view.is_enabled(),
        OperationError::new(ErrorCode::FeatureDisabled, "Bases is disabled")
    );
    let storage = context.storage()?;
    match action {
        BasesCmd::List { page } => {
            let scan = storage.scan_public_vault()?;
            let items = scan
                .files
                .into_iter()
                .filter(|file| file.id.ends_with(".base"))
                .map(|file| json!({"path": file.id}))
                .collect();
            super::discovery::collection(items, &page, scan.warnings)
        }
        BasesCmd::Get { path, raw } => {
            base_path(&storage, &path)?;
            let snapshot = storage.load_document(&path)?;
            Output::new(
                json!({"path": path, "revision": snapshot.revision(), "source": snapshot.source()}),
                if raw {
                    snapshot.source().to_owned()
                } else {
                    format!("{path}\t{}\n{}", snapshot.revision(), snapshot.source())
                },
            )
        }
        BasesCmd::Create { path, content } => {
            base_path(&storage, &path)?;
            let source = content
                .read()?
                .unwrap_or_else(|| BaseDocument::new_table().source().to_owned());
            let warnings = validate(&parse(&source)?)?;
            let writer = storage.saved_data_writer()?;
            let snapshot = writer.create_document(&path, &source)?;
            let mut output = saved(&snapshot, true)?;
            output.warnings = warnings;
            Ok(output)
        }
        BasesCmd::Replace {
            path,
            if_match,
            content,
        } => {
            base_path(&storage, &path)?;
            let source = content.read_required()?;
            let warnings = validate(&parse(&source)?)?;
            let writer = storage.saved_data_writer()?;
            let baseline = storage.load_document(&path)?;
            baseline.check_revision(&if_match)?;
            let snapshot = writer.save_document(&baseline, &source)?;
            let mut output = saved(&snapshot, baseline.source() != source)?;
            output.warnings = warnings;
            Ok(output)
        }
        BasesCmd::Validate { path } => {
            base_path(&storage, &path)?;
            let snapshot = storage.load_document(&path)?;
            let document = parse(snapshot.source())?;
            let warnings = validate(&document)?;
            let mut output = Output::new(
                json!({"path": path, "revision": snapshot.revision(),
                "valid": true, "complete": warnings.is_empty(), "views": document.config.views.len()}),
                format!("{path}: valid\n"),
            )?;
            output.partial = !warnings.is_empty();
            output.warnings = warnings;
            Ok(output)
        }
        BasesCmd::Query { query: args, page } => query(&storage, args, Some(page), None),
        BasesCmd::Export {
            query: args,
            format,
            output,
            overwrite,
        } => query(&storage, args, None, Some((format, output, overwrite))),
        BasesCmd::Views { action } => edits::views(&storage, action),
        BasesCmd::Formulas { action } => edits::formulas(&storage, action),
        BasesCmd::Fields { action } => edits::fields(&storage, action),
        BasesCmd::Properties { action } => edits::properties(&storage, action),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_values_preserve_non_finite_numbers_and_utf16_units() {
        assert_eq!(
            value(&Value::Number(f64::NAN)),
            json!({"type": "number", "value": "NaN"})
        );
        assert_eq!(value(&Value::Number(f64::INFINITY))["value"], "Infinity");
        assert_eq!(
            value(&Value::Number(f64::NEG_INFINITY))["value"],
            "-Infinity"
        );
        let output = value(&Value::String(crate::bases::value::Text(vec![0xd800])));
        assert_eq!(output["utf16"], json!([0xd800]));
        assert!(value(&Value::text("ordinary")).get("utf16").is_none());
        let list = value(&Value::List(vec![Value::Null, Value::Boolean(true)]));
        assert_eq!(list["value"][1], json!({"type": "boolean", "value": true}));
    }
}
