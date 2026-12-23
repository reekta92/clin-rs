use super::GraphCmd;
use super::context::CommandContext;
use super::discovery::{collection, file_data};
use super::input::{InterruptGuard, MAX_TEXT_BYTES};
use super::output::Output;
use crate::operation::{ErrorCode, OperationError};
use crate::storage::metadata::VaultMetadata;
use anyhow::{Result, ensure};
use serde::Serialize;
use serde_json::json;
use std::collections::BTreeMap;
use std::fmt::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Serialize, PartialEq, Eq, PartialOrd, Ord)]
struct Edge<'a> {
    source: &'a str,
    target: Option<&'a str>,
    link: &'a str,
    kind: &'a str,
}

fn check_cancelled(cancelled: &AtomicBool) -> Result<()> {
    ensure!(
        !cancelled.load(Ordering::Relaxed),
        OperationError::new(ErrorCode::Interrupted, "Graph operation cancelled")
    );
    Ok(())
}

fn edges<'a>(metadata: &'a VaultMetadata, cancelled: &AtomicBool) -> Result<Vec<Edge<'a>>> {
    let mut edges = Vec::new();
    for file in metadata.files() {
        check_cancelled(cancelled)?;
        for (link, kind) in file
            .links
            .iter()
            .map(|link| (link, "link"))
            .chain(file.embeds.iter().map(|link| (link, "embed")))
        {
            check_cancelled(cancelled)?;
            edges.push(Edge {
                source: &file.id,
                target: metadata
                    .resolve_link(&file.id, link)
                    .map(|target| target.id.as_str()),
                link,
                kind,
            });
        }
    }
    edges.sort();
    edges.dedup();
    Ok(edges)
}

pub(super) fn run(context: &CommandContext, action: GraphCmd) -> Result<Output> {
    ensure!(
        context.config.features.graph_view.is_enabled(),
        OperationError::new(ErrorCode::FeatureDisabled, "Graph view is disabled")
    );
    let storage = context.storage()?;
    let cancelled = Arc::new(AtomicBool::new(false));
    let _signal = InterruptGuard::new(&cancelled)?;
    let result = (|| {
        if let GraphCmd::Neighbors { path, .. } = &action {
            storage.document_path(path)?;
        }
        let metadata = storage.load_vault_metadata(&cancelled)?;
        if let GraphCmd::Neighbors { path, .. } = &action {
            ensure!(
                metadata.file(path).is_some(),
                OperationError::new(ErrorCode::NotFound, "Public graph node was not found")
            );
        }
        let mut files: Vec<_> = metadata.files().collect();
        files.sort_by(|left, right| left.id.cmp(&right.id));
        let mut warnings: Vec<_> = files
            .iter()
            .filter_map(|file| {
                file.property_error()
                    .map(|error| format!("{}: {error}", file.id))
            })
            .collect();
        warnings.sort();
        warnings.dedup();
        let output = match action {
            GraphCmd::Nodes { page } => {
                collection(files.into_iter().map(file_data).collect(), &page, warnings)?
            }
            GraphCmd::Edges { page } => {
                let edges = edges(&metadata, &cancelled)?;
                let mut text = String::new();
                for edge in edges.iter().skip(page.offset).take(usize::from(page.limit)) {
                    writeln!(
                        &mut text,
                        "{}\t{}{}\t{}",
                        edge.source,
                        edge.target.unwrap_or(edge.link),
                        if edge.target.is_none() {
                            " [unresolved]"
                        } else {
                            ""
                        },
                        edge.kind
                    )
                    .expect("formatting into String");
                }
                let items = edges
                    .into_iter()
                    .map(serde_json::to_value)
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                let mut output = collection(items, &page, warnings)?;
                output.text = text;
                output
            }
            GraphCmd::Neighbors { path, page } => {
                let mut neighbors = BTreeMap::<&str, (bool, bool)>::new();
                for edge in edges(&metadata, &cancelled)? {
                    check_cancelled(&cancelled)?;
                    let Some(target) = edge.target else {
                        continue;
                    };
                    if edge.source == path {
                        neighbors.entry(target).or_default().1 = true;
                    }
                    if target == path {
                        neighbors.entry(edge.source).or_default().0 = true;
                    }
                }
                let items = neighbors
                    .into_iter()
                    .map(|(path, (incoming, outgoing))| {
                        json!({"path": path, "incoming": incoming, "outgoing": outgoing})
                    })
                    .collect();
                let mut output = collection(items, &page, warnings)?;
                output.data["path"] = json!(path);
                output
            }
            GraphCmd::Export { output, overwrite } => {
                let edges = edges(&metadata, &cancelled)?;
                let nodes: Vec<_> = files.into_iter().map(file_data).collect();
                let complete = warnings.is_empty();
                let bytes = serde_json::to_vec(&json!({
                    "schema_version": 1, "nodes": nodes, "edges": edges,
                    "complete": complete, "warnings": warnings,
                }))?;
                ensure!(
                    bytes.len() <= MAX_TEXT_BYTES,
                    OperationError::new(
                        ErrorCode::InvalidInput,
                        "Graph export exceeds 16 MiB safety limit"
                    )
                );
                let mut result = Output::new(
                    json!({"path": output, "nodes": nodes.len(), "edges": edges.len(),
                        "complete": complete, "persisted": true}),
                    format!("{}\n", output.display()),
                )?;
                result.warnings = warnings;
                result.partial = !complete;
                check_cancelled(&cancelled)?;
                return result.after_publication(if overwrite {
                    crate::fsutil::atomic_write_preserving_permissions(&output, &bytes)
                } else {
                    crate::fsutil::atomic_create(&output, &bytes)
                });
            }
        };
        check_cancelled(&cancelled)?;
        Ok(output)
    })();
    result.map_err(|error| {
        if crate::operation::error_code(&error) != ErrorCode::PartialCompletion
            && cancelled.load(Ordering::Relaxed)
        {
            OperationError::new(ErrorCode::Interrupted, "Graph operation cancelled").into()
        } else {
            error
        }
    })
}
