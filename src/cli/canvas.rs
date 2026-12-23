use super::context::CommandContext;
use super::discovery::collection;
use super::input::InterruptGuard;
use super::output::Output;
use super::visual::{document_path, export, invalid, publish, saved};
use super::{ContentInput, Pagination};
use crate::operation::{ErrorCode, OperationError};
use crate::storage::{Storage, documents::DocumentSnapshot};
use anyhow::{Result, ensure};
use clap::Subcommand;
use pinstar::data::{CanvasData, CanvasEdge, CanvasNode};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Subcommand, Debug)]
pub enum CanvasCmd {
    Create {
        path: String,
        #[command(flatten)]
        content: ContentInput,
    },
    Get {
        path: String,
        /// Return exact source, including unsupported documents, for repair.
        #[arg(long, conflicts_with = "json")]
        raw: bool,
    },
    Validate {
        path: String,
    },
    /// Export exact validated .canvas JSON without fetching remote content.
    Export {
        path: String,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        overwrite: bool,
    },
    Nodes {
        #[command(subcommand)]
        action: CanvasNodesCmd,
    },
    Edges {
        #[command(subcommand)]
        action: CanvasEdgesCmd,
    },
}

#[derive(Subcommand, Debug)]
pub enum CanvasNodesCmd {
    List {
        path: String,
        #[command(flatten)]
        page: Pagination,
    },
    Get {
        path: String,
        id: String,
    },
    /// Add a native Canvas node JSON object with an explicit stable ID.
    Add {
        path: String,
        #[arg(long)]
        if_match: Option<String>,
        #[command(flatten)]
        content: ContentInput,
    },
    /// Apply a sparse JSON object of native fields; ID and type cannot change.
    Update {
        path: String,
        id: String,
        #[arg(long)]
        if_match: String,
        #[command(flatten)]
        content: ContentInput,
    },
    Delete {
        path: String,
        id: String,
        #[arg(long)]
        if_match: String,
        /// Also remove every edge connected to this node.
        #[arg(long)]
        cascade: bool,
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand, Debug)]
pub enum CanvasEdgesCmd {
    List {
        path: String,
        #[command(flatten)]
        page: Pagination,
    },
    Get {
        path: String,
        id: String,
    },
    Add {
        path: String,
        #[arg(long)]
        if_match: Option<String>,
        #[command(flatten)]
        content: ContentInput,
    },
    /// Apply a sparse JSON object of native fields; ID cannot change.
    Update {
        path: String,
        id: String,
        #[arg(long)]
        if_match: String,
        #[command(flatten)]
        content: ContentInput,
    },
    Delete {
        path: String,
        id: String,
        #[arg(long)]
        if_match: String,
        #[arg(long)]
        yes: bool,
    },
}

fn cancelled(flag: &AtomicBool) -> Result<()> {
    ensure!(
        !flag.load(Ordering::Relaxed),
        OperationError::new(ErrorCode::Interrupted, "Canvas operation cancelled")
    );
    Ok(())
}

fn parse(storage: &Storage, path: &str, source: &str) -> Result<CanvasData> {
    // The interactive loader initializes all-zero layouts; saved-data inspection must not.
    let data: CanvasData = serde_json::from_str(source).map_err(|error| invalid(error.into()))?;
    data.validate().map_err(invalid)?;
    crate::pinstar_adapter::validate_canvas_references(storage, path, &data)?;
    Ok(data)
}

fn load(storage: &Storage, path: &str) -> Result<DocumentSnapshot> {
    document_path(storage, path, "canvas")?;
    storage.load_document(path)
}

fn missing(kind: &str, id: &str) -> anyhow::Error {
    OperationError::new(
        ErrorCode::NotFound,
        format!("Canvas {kind} not found: {id}"),
    )
    .into()
}

fn confirm(yes: bool) -> Result<()> {
    ensure!(
        yes,
        OperationError::new(ErrorCode::InvalidInput, "Deletion requires --yes")
    );
    Ok(())
}

fn edit(
    storage: &Storage,
    path: &str,
    revision: Option<&str>,
    flag: &AtomicBool,
    change: impl FnOnce(&mut CanvasData) -> Result<()>,
) -> Result<Output> {
    document_path(storage, path, "canvas")?;
    let writer = storage.saved_data_writer()?;
    let before = load(storage, path)?;
    if let Some(revision) = revision {
        before.check_revision(revision)?;
    }
    let original = parse(storage, path, before.source())?;
    let mut data = original.clone();
    change(&mut data).map_err(invalid)?;
    data.validate().map_err(invalid)?;
    crate::pinstar_adapter::validate_canvas_references(storage, path, &data)?;
    cancelled(flag)?;
    if data == original {
        return saved(&before, false);
    }
    let source = pinstar::formats::save_to_format(
        &data,
        before.source(),
        pinstar::formats::SupportedFormat::Canvas,
        false,
    )
    .map_err(invalid)?;
    cancelled(flag)?;
    publish(&writer, &before, &source)
}

fn input(content: ContentInput) -> Result<Value> {
    serde_json::from_str(&content.read_required()?).map_err(|error| invalid(error.into()))
}

const COMMON_NODE_FIELDS: &[&str] = &["id", "type", "x", "y", "width", "height", "color"];
const EDGE_FIELDS: &[&str] = &[
    "id", "fromNode", "fromSide", "toNode", "toSide", "label", "color", "style",
];

fn node_fields(value: &Value) -> Result<Vec<&'static str>> {
    let mut fields = COMMON_NODE_FIELDS.to_vec();
    fields.extend(match value["type"].as_str() {
        Some("text") => ["text", "title", "shape"].as_slice(),
        Some("file") => ["file", "title", "subpath"].as_slice(),
        Some("link") => ["url", "title"].as_slice(),
        Some("group") => ["label"].as_slice(),
        _ => {
            return Err(OperationError::new(
                ErrorCode::Unsupported,
                "Unsupported Canvas node type",
            )
            .into());
        }
    });
    Ok(fields)
}

fn check_fields(value: &Value, fields: &[&str]) -> Result<()> {
    let object = value.as_object().ok_or_else(|| {
        OperationError::new(
            ErrorCode::InvalidInput,
            "Expected a JSON object of native Canvas fields",
        )
    })?;
    for key in object.keys() {
        ensure!(
            fields.contains(&key.as_str()),
            OperationError::new(
                ErrorCode::InvalidInput,
                format!("Unsupported Canvas edit field: {key}")
            )
        );
    }
    Ok(())
}

fn patch(mut current: Value, changes: Value, fields: &[&str]) -> Result<Value> {
    check_fields(&changes, fields)?;
    for key in ["id", "type"] {
        ensure!(
            changes.get(key).is_none_or(|value| value == &current[key]),
            OperationError::new(
                ErrorCode::InvalidInput,
                format!("Cannot change Canvas {key}")
            )
        );
    }
    current
        .as_object_mut()
        .expect("serialized native object")
        .extend(changes.as_object().expect("checked object").clone());
    Ok(current)
}

fn inspect_objects(
    storage: &Storage,
    path: &str,
    kind: &str,
    id: Option<&str>,
    page: Option<&Pagination>,
) -> Result<Output> {
    let snapshot = load(storage, path)?;
    parse(storage, path, snapshot.source())?;
    let source: Value = serde_json::from_str(snapshot.source())?;
    let items = source[kind]
        .as_array()
        .expect("validated native collection");
    let mut output = if let Some(id) = id {
        let item = items
            .iter()
            .find(|item| item["id"] == id)
            .ok_or_else(|| missing(kind, id))?;
        Output::new(
            json!({"item": item}),
            format!("{}\n", serde_json::to_string_pretty(item)?),
        )?
    } else {
        collection(items.clone(), page.expect("list pagination"), Vec::new())?
    };
    output.data["path"] = json!(path);
    output.data["revision"] = json!(snapshot.revision());
    Ok(output)
}

pub(super) fn run(context: &CommandContext, action: CanvasCmd) -> Result<Output> {
    ensure!(
        context.config.features.canvas_view.is_enabled(),
        OperationError::new(ErrorCode::FeatureDisabled, "Canvas view is disabled")
    );
    let storage = context.storage()?;
    let flag = Arc::new(AtomicBool::new(false));
    let _signal = InterruptGuard::new(&flag)?;
    match action {
        CanvasCmd::Create { path, content } => {
            document_path(&storage, &path, "canvas")?;
            let source = content
                .read()?
                .unwrap_or_else(|| "{\"nodes\":[],\"edges\":[]}\n".into());
            parse(&storage, &path, &source)?;
            let writer = storage.saved_data_writer()?;
            cancelled(&flag)?;
            let after = DocumentSnapshot::loaded(path.clone(), source.clone());
            saved(&after, true)?
                .after_publication(writer.create_document(&path, &source).map(|_| ()))
        }
        CanvasCmd::Get { path, raw } => {
            let snapshot = load(&storage, &path)?;
            if !raw {
                parse(&storage, &path, snapshot.source())?;
            }
            cancelled(&flag)?;
            let data = if raw {
                Value::Null
            } else {
                serde_json::from_str(snapshot.source())?
            };
            Output::new(
                json!({"path": path, "revision": snapshot.revision(), "document": data}),
                snapshot.source(),
            )
        }
        CanvasCmd::Validate { path } => {
            let snapshot = load(&storage, &path)?;
            let data = parse(&storage, &path, snapshot.source())?;
            cancelled(&flag)?;
            Output::new(
                json!({"path": path, "revision": snapshot.revision(), "valid": true,
                "nodes": data.nodes.len(), "edges": data.edges.len()}),
                format!("{path}\tvalid\n"),
            )
        }
        CanvasCmd::Export {
            path,
            output,
            overwrite,
        } => {
            let snapshot = load(&storage, &path)?;
            parse(&storage, &path, snapshot.source())?;
            cancelled(&flag)?;
            export(&snapshot, output, overwrite)
        }
        CanvasCmd::Nodes { action } => nodes(&storage, action, &flag),
        CanvasCmd::Edges { action } => edges(&storage, action, &flag),
    }
}

fn nodes(storage: &Storage, action: CanvasNodesCmd, flag: &AtomicBool) -> Result<Output> {
    match action {
        CanvasNodesCmd::List { path, page } => {
            inspect_objects(storage, &path, "nodes", None, Some(&page))
        }
        CanvasNodesCmd::Get { path, id } => {
            inspect_objects(storage, &path, "nodes", Some(&id), None)
        }
        CanvasNodesCmd::Add {
            path,
            if_match,
            content,
        } => {
            let value = input(content)?;
            check_fields(&value, &node_fields(&value)?)?;
            let node: CanvasNode =
                serde_json::from_value(value).map_err(|error| invalid(error.into()))?;
            edit(storage, &path, if_match.as_deref(), flag, |data| {
                data.add_node(node)
            })
        }
        CanvasNodesCmd::Update {
            path,
            id,
            if_match,
            content,
        } => {
            let changes = input(content)?;
            edit(storage, &path, Some(&if_match), flag, |data| {
                let node = data.node(&id).ok_or_else(|| missing("node", &id))?;
                let value = serde_json::to_value(node)?;
                let fields = node_fields(&value)?;
                let node = serde_json::from_value(patch(value, changes, &fields)?)?;
                data.update_node(&id, node)
            })
        }
        CanvasNodesCmd::Delete {
            path,
            id,
            if_match,
            cascade,
            yes,
        } => {
            confirm(yes)?;
            edit(storage, &path, Some(&if_match), flag, |data| {
                ensure!(data.node(&id).is_some(), missing("node", &id));
                data.delete_node(&id, cascade)
            })
        }
    }
}

fn edges(storage: &Storage, action: CanvasEdgesCmd, flag: &AtomicBool) -> Result<Output> {
    match action {
        CanvasEdgesCmd::List { path, page } => {
            inspect_objects(storage, &path, "edges", None, Some(&page))
        }
        CanvasEdgesCmd::Get { path, id } => {
            inspect_objects(storage, &path, "edges", Some(&id), None)
        }
        CanvasEdgesCmd::Add {
            path,
            if_match,
            content,
        } => {
            let value = input(content)?;
            check_fields(&value, EDGE_FIELDS)?;
            let edge: CanvasEdge =
                serde_json::from_value(value).map_err(|error| invalid(error.into()))?;
            edit(storage, &path, if_match.as_deref(), flag, |data| {
                data.add_edge(edge)
            })
        }
        CanvasEdgesCmd::Update {
            path,
            id,
            if_match,
            content,
        } => {
            let changes = input(content)?;
            edit(storage, &path, Some(&if_match), flag, |data| {
                let edge = data.edge(&id).ok_or_else(|| missing("edge", &id))?;
                let edge = serde_json::from_value(patch(
                    serde_json::to_value(edge)?,
                    changes,
                    EDGE_FIELDS,
                )?)?;
                data.update_edge(&id, edge)
            })
        }
        CanvasEdgesCmd::Delete {
            path,
            id,
            if_match,
            yes,
        } => {
            confirm(yes)?;
            edit(storage, &path, Some(&if_match), flag, |data| {
                ensure!(data.edge(&id).is_some(), missing("edge", &id));
                data.delete_edge(&id)
            })
        }
    }
}
