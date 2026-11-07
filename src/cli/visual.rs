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

pub(super) fn saved(snapshot: &DocumentSnapshot, changed: bool) -> Result<Output> {
    Output::new(
        json!({"path": snapshot.id(), "revision": snapshot.revision(), "changed": changed,
            "persisted": true}),
        format!("{}\t{}\n", snapshot.id(), snapshot.revision()),
    )
}

pub(super) fn publish(
    writer: &SavedDataWriter<'_>,
    before: &DocumentSnapshot,
    source: &str,
) -> Result<Output> {
    let after = DocumentSnapshot::loaded(before.id().to_owned(), source.to_owned());
    let output = saved(&after, before.source() != source)?;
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
