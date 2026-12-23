use super::AttachmentsCmd;
use super::context::CommandContext;
use super::discovery::{collection, file_data};
use super::output::Output;
use crate::operation::{ErrorCode, OperationError};
use anyhow::{Context, Result, ensure};
use serde_json::json;

pub(super) fn run(context: &CommandContext, action: AttachmentsCmd) -> Result<Output> {
    ensure!(
        context.config.features.images.is_enabled(),
        OperationError::new(
            ErrorCode::FeatureDisabled,
            "Images and attachment actions are disabled."
        )
    );
    let storage = context.storage()?;
    let folder = &context.config.image.attachments_subdir;
    match action {
        AttachmentsCmd::List { page } => {
            let scan = storage.scan_public_folder(folder)?;
            let mut warnings = scan.warnings;
            let mut items = Vec::new();
            for entry in scan.files {
                match storage.load_public_file_metadata(&entry.id) {
                    Ok(Some(file)) => {
                        if let Some(error) = file.property_error() {
                            warnings.push(format!("{}: {error}", file.id));
                        }
                        items.push(file_data(&file));
                    }
                    Ok(None) => {
                        warnings.push(format!("{}: file disappeared or is a symlink", entry.id))
                    }
                    Err(error) => warnings.push(format!("{}: {error:#}", entry.id)),
                }
            }
            let mut output = collection(items, &page, warnings)?;
            output.data["folder"] = json!(folder);
            Ok(output)
        }
        AttachmentsCmd::Add { source } => {
            let writer = storage.saved_data_writer()?;
            let path = writer.import_attachment(&source, folder)?;
            let resolved = storage.document_path(&path)?;
            let resolved_path = resolved
                .strip_prefix(&storage.notes_dir)?
                .to_str()
                .context("attachment path is not UTF-8")?
                .replace('\\', "/");
            Output::new(
                json!({"path": path, "resolved_path": resolved_path,
                "changed": true, "persisted": true}),
                format!("{path}\n"),
            )
        }
    }
}
