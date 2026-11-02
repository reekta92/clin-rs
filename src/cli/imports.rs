use super::context::CommandContext;
use super::output::Output;
use super::{ContentInput, ImportCmd, NotesCmd};
use crate::operation::{ErrorCode, OperationError};
use crate::popups::ImportSource;
use anyhow::{Result, ensure};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

struct ImportSignal(signal_hook::SigId);

impl Drop for ImportSignal {
    fn drop(&mut self) {
        signal_hook::low_level::unregister(self.0);
    }
}

fn import_error(error: &anyhow::Error, cancelled: bool) -> anyhow::Error {
    let code = if cancelled {
        ErrorCode::Interrupted
    } else if error
        .downcast_ref::<reqwest::Error>()
        .is_some_and(reqwest::Error::is_timeout)
    {
        ErrorCode::Timeout
    } else if error.downcast_ref::<serde_json::Error>().is_some()
        || error.downcast_ref::<csv::Error>().is_some()
    {
        ErrorCode::InvalidInput
    } else {
        crate::operation::error_code(error)
    };
    OperationError::new(
        code,
        crate::fsutil::sanitize_for_terminal(&format!("Import failed: {error:#}")).into_owned(),
    )
    .into()
}

pub(super) fn run(context: &CommandContext, action: ImportCmd) -> Result<Output> {
    ensure!(
        context.config.features.import.is_enabled(),
        OperationError::new(ErrorCode::FeatureDisabled, "Imports are disabled.")
    );
    let ocr = matches!(&action, ImportCmd::Ocr { .. });
    let (source, input, target) = match action {
        ImportCmd::File { source, target } | ImportCmd::Ocr { source, target } => (
            ImportSource::File,
            source
                .to_str()
                .ok_or_else(|| {
                    OperationError::new(
                        ErrorCode::InvalidInput,
                        "Import source path must be UTF-8.",
                    )
                })?
                .to_owned(),
            target,
        ),
        ImportCmd::Url { url, target } => (ImportSource::Url, url, target),
        ImportCmd::Clipboard { target } => (ImportSource::Clipboard, String::new(), target),
    };
    let storage = context.storage()?;
    super::notes::note_path(&storage, &target.destination)?;
    let before = if target.append {
        let baseline = storage.load_document(&target.destination)?;
        if let Some(expected) = &target.if_match {
            baseline.check_revision(expected)?;
        }
        Some(baseline)
    } else {
        ensure!(
            !storage.document_path(&target.destination)?.try_exists()?,
            OperationError::new(
                ErrorCode::DestinationExists,
                "Import destination already exists."
            )
        );
        None
    };
    // Validate recovery before expensive work; conversion must not hold the document lock.
    drop(storage.saved_data_writer()?);
    let cancelled = Arc::new(AtomicBool::new(false));
    let _signal = ImportSignal(signal_hook::flag::register(
        signal_hook::consts::SIGINT,
        Arc::clone(&cancelled),
    )?);
    let converted = if ocr {
        crate::actions::ocr::convert_file(std::path::Path::new(&input), &cancelled)
    } else {
        crate::actions::import::convert_source(source, &input, &cancelled)
    }
    .map_err(|error| import_error(&error, cancelled.load(Ordering::Relaxed)))?;
    ensure!(
        !cancelled.load(Ordering::Relaxed),
        OperationError::new(
            ErrorCode::Interrupted,
            "Import cancelled before publication."
        )
    );
    let content = ContentInput {
        body: Some(if target.append {
            if ocr {
                format!("\n\n---\n**OCR Extract:**\n{}", converted.content)
            } else {
                format!("\n\n{}", converted.content)
            }
        } else {
            converted.content
        }),
        ..ContentInput::default()
    };
    let action = if let Some(before) = before {
        NotesCmd::Append {
            path: target.destination,
            if_match: Some(before.revision()),
            content,
        }
    } else {
        NotesCmd::Create {
            path: Some(target.destination),
            title: target.title.or(Some(converted.title)),
            folder: String::new(),
            template: None,
            content,
            source: false,
        }
    };
    let mut output = super::notes::run_with_storage(context, &storage, action)?;
    if let Some(warning) = converted.warning {
        output.warnings.push(warning);
    }
    Ok(output)
}
