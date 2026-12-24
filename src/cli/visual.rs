//! Publication and export rules shared by saved visual documents.

use super::output::Output;
use crate::operation::{ErrorCode, OperationError};
use crate::storage::{
    Storage,
    documents::{DocumentSnapshot, SavedDataWriter},
};
use anyhow::{Result, ensure};
use serde_json::json;
use std::path::{Path, PathBuf};

pub(super) fn invalid(error: anyhow::Error) -> anyhow::Error {
    if error.downcast_ref::<OperationError>().is_some()
        || error.downcast_ref::<std::io::Error>().is_some()
    {
        error
    } else {
        OperationError::new(
            ErrorCode::InvalidInput,
            format!("Visual document: {error:#}"),
        )
        .into()
    }
}

pub(super) fn document_path(storage: &Storage, path: &str, extension: &str) -> Result<()> {
    storage.document_path(path)?;
    ensure!(
        Path::new(path)
            .extension()
            .is_some_and(|ext| ext == extension),
        OperationError::new(
            ErrorCode::Unsupported,
            format!("Expected a .{extension} document")
        )
    );
    Ok(())
}

pub(super) fn saved(path: &str, source: &str, changed: bool) -> Result<Output> {
    let revision = crate::storage::documents::source_revision(source.as_bytes());
    Output::new(
        json!({"path": path, "revision": revision, "changed": changed, "persisted": true}),
        format!("{path}\t{revision}\n"),
    )
}

pub(super) fn publish(
    writer: &SavedDataWriter<'_>,
    before: &DocumentSnapshot,
    source: &str,
) -> Result<Output> {
    let output = saved(before.id(), source, before.source() != source)?;
    output.after_publication(writer.save_document(before, source).map(|_| ()))
}

pub(super) fn export(
    snapshot: &DocumentSnapshot,
    output: PathBuf,
    overwrite: bool,
) -> Result<Output> {
    let result = Output::new(
        json!({"path": output, "source_path": snapshot.id(), "revision": snapshot.revision(),
            "persisted": true}),
        format!("{}\n", output.display()),
    )?;
    result.after_publication(if overwrite {
        crate::fsutil::atomic_write_preserving_permissions(&output, snapshot.source().as_bytes())
    } else {
        crate::fsutil::atomic_create(&output, snapshot.source().as_bytes())
    })
}
