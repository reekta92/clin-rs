use super::context::CommandContext;
use super::output::Output;
use super::visual::{document_path, export, invalid, saved};
use super::{ContentInput, Pagination};
use crate::operation::{ErrorCode, OperationError};
use crate::storage::{Storage, documents::DocumentSnapshot};
use anyhow::{Result, ensure};
use clap::Subcommand;
use draw::{DRAW_SCHEMA_VERSION, DrawData, DrawElement, DrawItem, DrawItemId, DrawTransform};
use serde_json::json;
use std::path::PathBuf;

#[derive(Subcommand, Debug)]
pub enum DrawCmd {
    /// Create an empty native v2 drawing without replacing an existing path.
    Create {
        path: String,
    },
    /// Inspect the saved drawing; --raw returns exact source bytes for repair.
    Get {
        path: String,
        #[arg(long, conflicts_with = "json")]
        raw: bool,
    },
    Validate {
        path: String,
    },
    /// Copy validated native JSON to an explicit filesystem destination.
    Export {
        path: String,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        overwrite: bool,
    },
    Items {
        #[command(subcommand)]
        action: DrawItemsCmd,
    },
}

#[derive(Subcommand, Debug)]
pub enum DrawItemsCmd {
    List {
        path: String,
        #[command(flatten)]
        page: Pagination,
    },
    Get {
        path: String,
        id: String,
    },
    /// Append a native DrawElement JSON value with a generated UUID v4.
    Add {
        path: String,
        #[command(flatten)]
        content: ContentInput,
        #[arg(long)]
        if_match: Option<String>,
    },
    /// Replace a complete DrawItem JSON record, retaining its ID and order.
    Update {
        path: String,
        id: String,
        #[command(flatten)]
        content: ContentInput,
        #[arg(long)]
        if_match: String,
    },
    Delete {
        path: String,
        id: String,
        #[arg(long)]
        if_match: String,
        #[arg(long)]
        yes: bool,
    },
    /// Replace the complete absolute native DrawTransform in world coordinates.
    Transform {
        path: String,
        id: String,
        #[command(flatten)]
        content: ContentInput,
        #[arg(long)]
        if_match: String,
    },
}

fn parse(source: &str) -> Result<DrawData> {
    // Legacy migration creates fresh IDs on each read, so CLI targets require saved v2 IDs.
    let version: serde_json::Value = serde_json::from_str(source).map_err(|e| invalid(e.into()))?;
    ensure!(
        version.get("version") == Some(&json!(DRAW_SCHEMA_VERSION)),
        OperationError::new(
            ErrorCode::Unsupported,
            "Draw CLI requires a saved v2 document; use draw get --raw to inspect legacy or unsupported source."
        )
    );
    serde_json::from_str(source).map_err(|e| invalid(e.into()))
}

fn item<'a>(data: &'a DrawData, id: &DrawItemId) -> Result<&'a DrawItem> {
    data.item(id).ok_or_else(|| {
        OperationError::new(
            ErrorCode::NotFound,
            format!("Draw item '{id}' was not found."),
        )
        .into()
    })
}

fn edit(
    storage: &Storage,
    path: &str,
    if_match: Option<&str>,
    change: impl FnOnce(&mut DrawData) -> Result<DrawItemId>,
) -> Result<Output> {
    document_path(storage, path, "draw")?;
    let writer = storage.saved_data_writer()?;
    let baseline = storage.load_document(path)?;
    if let Some(expected) = if_match {
        baseline.check_revision(expected)?;
    }
    let mut data = parse(baseline.source())?;
    let previous = data.clone();
    let id = change(&mut data)?;
    let changed = data != previous;
    let source = if changed {
        serde_json::to_string(&data).map_err(|e| invalid(e.into()))?
    } else {
        baseline.source().to_owned()
    };
    let after = DocumentSnapshot::loaded(path.to_owned(), source.clone());
    let mut output = saved(&after, changed)?;
    output.data["id"] = json!(id);
    output.text = format!(
        "{path}\t{id}\t{}\n",
        output.data["revision"].as_str().unwrap_or_default()
    );
    if changed {
        output.after_publication(writer.save_document(&baseline, &source).map(|_| ()))
    } else {
        Ok(output)
    }
}

fn items(storage: &Storage, action: DrawItemsCmd) -> Result<Output> {
    match action {
        DrawItemsCmd::List { path, page } => {
            document_path(storage, &path, "draw")?;
            let snapshot = storage.load_document(&path)?;
            let data = parse(snapshot.source())?;
            let values = data.elements.iter().map(|item| json!(item)).collect();
            let mut output = super::discovery::collection(values, &page, Vec::new())?;
            output.data["path"] = json!(path);
            output.data["revision"] = json!(snapshot.revision());
            Ok(output)
        }
        DrawItemsCmd::Get { path, id } => {
            document_path(storage, &path, "draw")?;
            let snapshot = storage.load_document(&path)?;
            let data = parse(snapshot.source())?;
            let item = item(&data, &DrawItemId(id))?;
            Output::new(
                json!({"path": path, "revision": snapshot.revision(), "item": item}),
                serde_json::to_string(item)? + "\n",
            )
        }
        DrawItemsCmd::Add {
            path,
            content,
            if_match,
        } => {
            let element: DrawElement =
                serde_json::from_str(&content.read_required()?).map_err(|e| invalid(e.into()))?;
            let item = DrawItem::new(element);
            edit(storage, &path, if_match.as_deref(), |data| {
                let id = item.id.clone();
                data.add_item(item)
                    .map_err(|e| invalid(anyhow::anyhow!(e)))?;
                Ok(id)
            })
        }
        DrawItemsCmd::Update {
            path,
            id,
            content,
            if_match,
        } => {
            let replacement: DrawItem =
                serde_json::from_str(&content.read_required()?).map_err(|e| invalid(e.into()))?;
            let id = DrawItemId(id);
            edit(storage, &path, Some(&if_match), |data| {
                item(data, &id)?;
                data.update_item(&id, replacement)
                    .map_err(|e| invalid(anyhow::anyhow!(e)))?;
                Ok(id)
            })
        }
        DrawItemsCmd::Delete {
            path,
            id,
            if_match,
            yes,
        } => {
            ensure!(
                yes,
                OperationError::new(
                    ErrorCode::InvalidInput,
                    "Draw item deletion requires --yes."
                )
            );
            let id = DrawItemId(id);
            edit(storage, &path, Some(&if_match), |data| {
                item(data, &id)?;
                data.delete_item(&id)
                    .map_err(|e| invalid(anyhow::anyhow!(e)))?;
                Ok(id)
            })
        }
        DrawItemsCmd::Transform {
            path,
            id,
            content,
            if_match,
        } => {
            let transform: DrawTransform =
                serde_json::from_str(&content.read_required()?).map_err(|e| invalid(e.into()))?;
            let id = DrawItemId(id);
            edit(storage, &path, Some(&if_match), |data| {
                item(data, &id)?;
                data.transform_item(&id, transform)
                    .map_err(|e| invalid(anyhow::anyhow!(e)))?;
                Ok(id)
            })
        }
    }
}

pub(super) fn run(context: &CommandContext, action: DrawCmd) -> Result<Output> {
    ensure!(
        context.config.features.draw_view.is_enabled(),
        OperationError::new(ErrorCode::FeatureDisabled, "Draw is disabled.")
    );
    let storage = context.storage()?;
    match action {
        DrawCmd::Create { path } => {
            document_path(&storage, &path, "draw")?;
            let source = serde_json::to_string(&DrawData::default())?;
            let writer = storage.saved_data_writer()?;
            let predicted = DocumentSnapshot::loaded(path.clone(), source.clone());
            saved(&predicted, true)?
                .after_publication(writer.create_document(&path, &source).map(|_| ()))
        }
        DrawCmd::Get { path, raw } => {
            document_path(&storage, &path, "draw")?;
            let snapshot = storage.load_document(&path)?;
            if raw {
                return Output::new(
                    json!({"path": path, "revision": snapshot.revision(), "source": snapshot.source()}),
                    snapshot.source(),
                );
            }
            let data = parse(snapshot.source())?;
            Output::new(
                json!({"path": path, "revision": snapshot.revision(), "document": data}),
                format!(
                    "{path}\t{}\n{}\n",
                    snapshot.revision(),
                    serde_json::to_string(&data)?
                ),
            )
        }
        DrawCmd::Validate { path } => {
            document_path(&storage, &path, "draw")?;
            let snapshot = storage.load_document(&path)?;
            let data = parse(snapshot.source())?;
            Output::new(
                json!({"path": path, "revision": snapshot.revision(), "valid": true,
                    "version": data.version, "items": data.elements.len()}),
                format!("{path}: valid\n"),
            )
        }
        DrawCmd::Export {
            path,
            output,
            overwrite,
        } => {
            document_path(&storage, &path, "draw")?;
            let snapshot = storage.load_document(&path)?;
            parse(snapshot.source())?;
            export(&snapshot, output, overwrite)
        }
        DrawCmd::Items { action } => items(&storage, action),
    }
}
