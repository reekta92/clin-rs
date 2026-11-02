use super::context::CommandContext;
use super::output::Output;
use super::{Pagination, TemplateVariablesCmd, TemplatesCmd};
use crate::operation::{ErrorCode, OperationError};
use crate::storage::Storage;
use crate::storage::documents::DocumentSnapshot;
use crate::templates::{FolderTemplateConfig, Template};
use anyhow::{Result, ensure};
use serde_json::json;
use std::path::PathBuf;

fn invalid(error: impl std::fmt::Display) -> anyhow::Error {
    OperationError::new(ErrorCode::InvalidInput, error.to_string()).into()
}

fn changed(snapshot: &DocumentSnapshot, did_change: bool) -> Result<Output> {
    Output::new(
        json!({"path": snapshot.id(), "revision": snapshot.revision(), "changed": did_change, "persisted": true}),
        format!("{}\t{}\n", snapshot.id(), snapshot.revision()),
    )
}

fn list(storage: &Storage, page: Pagination) -> Result<Output> {
    let scan = storage.scan_templates()?;
    let total = scan.items.len();
    let has_more = total.saturating_sub(page.offset) > usize::from(page.limit);
    let items: Vec<_> = scan
        .items
        .into_iter()
        .skip(page.offset)
        .take(usize::from(page.limit))
        .collect();
    let mut text = String::new();
    for template in &items {
        use std::fmt::Write;
        writeln!(&mut text, "{}\t{}", template.filename, template.name)
            .expect("formatting into String");
    }
    let complete = scan.warnings.is_empty();
    let mut output = Output::new(
        json!({"items": items, "complete": complete, "limit": page.limit, "offset": page.offset,
            "total": complete.then_some(total), "next_offset": has_more.then(|| page.offset + usize::from(page.limit))}),
        text,
    )?;
    output.warnings = scan.warnings;
    output.partial = !complete;
    Ok(output)
}

pub(super) fn run(context: &CommandContext, action: TemplatesCmd) -> Result<Output> {
    ensure!(
        context.config.features.templates.is_enabled(),
        OperationError::new(ErrorCode::FeatureDisabled, "Templates are disabled.")
    );
    let storage = context.storage()?;
    match action {
        TemplatesCmd::List { page } => list(&storage, page),
        TemplatesCmd::Init => {
            let created = storage.saved_data_writer()?.initialize_templates()?;
            Output::new(
                json!({"path": storage.templates_dir, "changed": !created.is_empty(), "created": created, "persisted": true}),
                format!("Created {} example templates.\n", created.len()),
            )
        }
        TemplatesCmd::Get { filename, raw } => {
            let snapshot =
                storage.load_template_document(&storage.template_file_path(&filename)?)?;
            let mut output = Output::new(
                json!({"filename": filename, "path": snapshot.id(),
                "revision": snapshot.revision(), "source": snapshot.source()}),
                snapshot.source(),
            )?;
            if !raw {
                match Template::parse(snapshot.source()) {
                    Ok(template) => {
                        output.data["template"] = serde_json::to_value(template)?;
                        output.data["valid"] = json!(true);
                    }
                    Err(error) => {
                        output.data["valid"] = json!(false);
                        output.partial = true;
                        output.warnings.push(format!("{error:#}"));
                    }
                }
            }
            Ok(output)
        }
        TemplatesCmd::Create { filename, content } => {
            let path = storage.template_file_path(&filename)?;
            let source = content.read_required()?;
            Template::parse(&source)?;
            let writer = storage.saved_data_writer()?;
            changed(&writer.create_template_document(&path, &source)?, true)
        }
        TemplatesCmd::Replace {
            filename,
            if_match,
            content,
        } => {
            let path = storage.template_file_path(&filename)?;
            let source = content.read_required()?;
            Template::parse(&source)?;
            let writer = storage.saved_data_writer()?;
            let baseline = storage.load_template_document(&path)?;
            baseline.check_revision(&if_match)?;
            let saved = writer.save_template_document(&baseline, &source)?;
            changed(&saved, source != baseline.source())
        }
        TemplatesCmd::Delete {
            filename,
            if_match,
            yes,
        } => {
            ensure!(yes, invalid("Template deletion requires --yes."));
            let path = storage.template_file_path(&filename)?;
            let writer = storage.saved_data_writer()?;
            let baseline = storage.load_template_document(&path)?;
            if let Some(expected) = if_match {
                baseline.check_revision(&expected)?;
            }
            writer.delete_template_document(&baseline)?;
            Output::new(
                json!({"path": baseline.id(), "changed": true, "persisted": true}),
                format!("Deleted {}\n", baseline.id()),
            )
        }
        TemplatesCmd::Validate { filename } => {
            let snapshot =
                storage.load_template_document(&storage.template_file_path(&filename)?)?;
            Template::parse(snapshot.source())?;
            Output::new(
                json!({"path": snapshot.id(), "revision": snapshot.revision(), "valid": true}),
                "Valid template.\n",
            )
        }
        TemplatesCmd::Render {
            filename,
            folder,
            raw,
        } => {
            variable_path(&storage, &folder)?;
            let snapshot =
                storage.load_template_document(&storage.template_file_path(&filename)?)?;
            let template = Template::parse(snapshot.source())?;
            let rendered = storage
                .render_template_in_folder(&template, &folder)
                .map_err(invalid)?;
            let mut output = Output::new(
                json!({"path": snapshot.id(), "revision": snapshot.revision(),
                "folder": folder, "title": rendered.title, "content": rendered.content,
                "missing_variables": rendered.missing_variables, "persisted": false}),
                if raw {
                    rendered.content.clone()
                } else {
                    format!(
                        "{}\n{}",
                        rendered.title.as_deref().unwrap_or(""),
                        rendered.content
                    )
                },
            )?;
            if let Some(warning) = rendered.warning() {
                output.warnings.push(warning);
            }
            Ok(output)
        }
        TemplatesCmd::Variables { action } => variables(&storage, action),
    }
}

fn variable_path(storage: &Storage, folder: &str) -> Result<PathBuf> {
    if !folder.is_empty() {
        storage.move_path(folder)?;
    }
    storage.folder_template_config_path(folder).map_err(invalid)
}

fn local_source(storage: &Storage, path: &std::path::Path) -> Result<Option<DocumentSnapshot>> {
    match storage.load_template_document(path) {
        Ok(snapshot) => Ok(Some(snapshot)),
        Err(error)
            if error
                .downcast_ref::<std::io::Error>()
                .is_some_and(|error| error.kind() == std::io::ErrorKind::NotFound) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

fn variables(storage: &Storage, action: TemplateVariablesCmd) -> Result<Output> {
    match action {
        TemplateVariablesCmd::Get { folder } => {
            let path = variable_path(storage, &folder)?;
            let snapshot = local_source(storage, &path)?;
            let mut output = Output::new(
                json!({"folder": folder, "path": storage.template_snapshot(&path, String::new())?.id(), "exists": snapshot.is_some(), "local": null,
                "revision": snapshot.as_ref().map(DocumentSnapshot::revision), "source": snapshot.as_ref().map(DocumentSnapshot::source)}),
                "",
            )?;
            if let Some(snapshot) = &snapshot {
                match FolderTemplateConfig::parse(snapshot.source()) {
                    Ok(config) => output.data["local"] = serde_json::to_value(config)?,
                    Err(error) => output.warnings.push(format!("{error:#}")),
                }
            } else {
                output.data["local"] = serde_json::Value::Null;
            }
            match storage.folder_template_variables(&folder) {
                Ok(variables) => {
                    output.text = toml::to_string_pretty(&variables)?;
                    output.data["effective"] = json!(variables);
                }
                Err(error) => {
                    output.data["effective"] = serde_json::Value::Null;
                    output.warnings.push(format!("{error:#}"));
                }
            }
            output.partial = !output.warnings.is_empty();
            output.data["complete"] = json!(!output.partial);
            Ok(output)
        }
        TemplateVariablesCmd::Set {
            folder,
            if_match,
            content,
        } => {
            let path = variable_path(storage, &folder)?;
            let source = content.read_required()?;
            FolderTemplateConfig::parse(&source).map_err(invalid)?;
            let writer = storage.saved_data_writer()?;
            if let Some(baseline) = local_source(storage, &path)? {
                let expected = if_match.ok_or_else(|| {
                    invalid("Replacing local variable source requires --if-match.")
                })?;
                baseline.check_revision(&expected)?;
                changed(
                    &writer.save_template_document(&baseline, &source)?,
                    source != baseline.source(),
                )
            } else {
                ensure!(
                    if_match.is_none(),
                    OperationError::new(
                        ErrorCode::StaleRevision,
                        "Local variable file no longer exists."
                    )
                );
                changed(&writer.create_template_document(&path, &source)?, true)
            }
        }
        TemplateVariablesCmd::Remove {
            folder,
            if_match,
            yes,
        } => {
            ensure!(yes, invalid("Removing local variables requires --yes."));
            let path = variable_path(storage, &folder)?;
            let writer = storage.saved_data_writer()?;
            let baseline = storage.load_template_document(&path)?;
            if let Some(expected) = if_match {
                baseline.check_revision(&expected)?;
            }
            writer.delete_template_document(&baseline)?;
            Output::new(
                json!({"path": baseline.id(), "changed": true, "persisted": true}),
                format!("Removed {}\n", baseline.id()),
            )
        }
    }
}
