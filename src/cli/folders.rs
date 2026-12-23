use super::FoldersCmd;
use super::context::CommandContext;
use super::output::Output;
use crate::operation::{ErrorCode, OperationError};
use anyhow::Result;
use serde_json::json;

pub(super) fn run(context: &CommandContext, action: FoldersCmd) -> Result<Output> {
    let storage = context.storage()?;
    if let FoldersCmd::List { page } = action {
        let scan = storage.scan_vault(false, false)?;
        let total = scan.folders.len();
        let has_more = total.saturating_sub(page.offset) > usize::from(page.limit);
        let items: Vec<_> = scan
            .folders
            .into_iter()
            .skip(page.offset)
            .take(usize::from(page.limit))
            .collect();
        let mut text = String::new();
        for path in &items {
            text.push_str(path);
            text.push('\n');
        }
        let mut output = Output::new(
            json!({"items": items, "complete": scan.complete,
            "total": scan.complete.then_some(total), "limit": page.limit, "offset": page.offset,
            "next_offset": has_more.then(|| page.offset + usize::from(page.limit))}),
            text,
        )?;
        output.warnings = scan.warnings;
        output.partial = !scan.complete;
        return Ok(output);
    }
    if matches!(action, FoldersCmd::Trash { yes: false, .. }) {
        return Err(
            OperationError::new(ErrorCode::InvalidInput, "Folder trash requires --yes.").into(),
        );
    }
    if matches!(action, FoldersCmd::Trash { .. }) && !context.config.features.trash.is_enabled() {
        return Err(OperationError::new(ErrorCode::FeatureDisabled, "Trash is disabled.").into());
    }
    let writer = storage.saved_data_writer()?;
    if let FoldersCmd::Trash { paths, .. } = action {
        return super::batch::run(
            paths,
            |path| storage.trash_folder_path(path).map(|_| ()),
            |path| writer.trash_folder(path),
        );
    }
    let (path, destination, changed) = match action {
        FoldersCmd::Create { path } => {
            let existed = storage.document_path(&path)?.try_exists()?;
            writer.create_folder(&path)?;
            (path, None, !existed)
        }
        FoldersCmd::Rename { path, destination } | FoldersCmd::Move { path, destination } => {
            writer.rename_folder(&path, &destination)?;
            (path, Some(destination), true)
        }
        FoldersCmd::Copy { path, destination } => {
            writer.copy_folder_to(&path, &destination)?;
            (path, Some(destination), true)
        }
        FoldersCmd::Trash { .. } | FoldersCmd::List { .. } => {
            unreachable!("folder list/trash dispatched above")
        }
    };
    Output::new(
        json!({"path": path, "destination": destination, "changed": changed, "persisted": true}),
        format!("{}\n", destination.as_ref().unwrap_or(&path)),
    )
}
