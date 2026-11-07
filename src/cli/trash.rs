use super::TrashCmd;
use super::context::CommandContext;
use super::output::Output;
use crate::operation::{ErrorCode, OperationError};
use anyhow::{Result, ensure};

pub(super) fn run(context: &CommandContext, action: TrashCmd) -> Result<Output> {
    ensure!(
        context.config.features.trash.is_enabled(),
        OperationError::new(ErrorCode::FeatureDisabled, "Trash management is disabled.")
    );
    #[cfg(all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    ))]
    {
        supported::run(context, action)
    }
    #[cfg(not(all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    )))]
    {
        let _ = action;
        Err(OperationError::new(
            ErrorCode::Unsupported,
            "Guarded trash commands require an inspectable Freedesktop trash backend; Windows and macOS are unsupported.",
        ).into())
    }
}

#[cfg(all(
    unix,
    not(target_os = "macos"),
    not(target_os = "ios"),
    not(target_os = "android")
))]
mod supported {
    use super::*;
    use crate::cli::discovery::collection;
    use crate::cli::input::InterruptGuard;
    use crate::storage::Storage;
    use crate::storage::documents::{check_source_revision, source_revision};
    use ring::digest::{Context as Digest, SHA256};
    use serde_json::json;
    use std::fs;
    use std::io::Read;
    use std::os::unix::fs::MetadataExt;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    const MAX_BYTES: u64 = 64 * 1024 * 1024;
    const MAX_ENTRIES: usize = 10_000;

    struct Snapshot {
        item: trash::TrashItem,
        id: String,
        path: String,
        payload: PathBuf,
        revision: String,
        size: u64,
        directory: bool,
    }

    fn cancelled(signal: &AtomicBool) -> Result<()> {
        ensure!(
            !signal.load(Ordering::Relaxed),
            OperationError::new(ErrorCode::Interrupted, "Trash inspection cancelled.")
        );
        Ok(())
    }

    fn stamp(metadata: &fs::Metadata) -> [u64; 8] {
        [
            metadata.dev(),
            metadata.ino(),
            metadata.len(),
            u64::from(metadata.mode()),
            metadata.mtime() as u64,
            metadata.mtime_nsec() as u64,
            metadata.ctime() as u64,
            metadata.ctime_nsec() as u64,
        ]
    }

    fn real_ancestors(path: &Path) -> Result<bool> {
        for ancestor in path.ancestors() {
            if fs::symlink_metadata(ancestor)?.file_type().is_symlink() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn public_path(storage: &Storage, item: &trash::TrashItem) -> Option<String> {
        let original = item.original_path();
        let path = original.strip_prefix(&storage.notes_dir).ok()?.to_str()?;
        storage.move_path(path).ok()?;
        Some(path.to_owned())
    }

    fn identity(storage: &Storage, item: &trash::TrashItem) -> Result<String> {
        let metadata = fs::symlink_metadata(Path::new(&item.id))?;
        let source = serde_json::to_vec(&(
            storage.notes_dir.as_os_str().as_encoded_bytes(),
            item.id.as_encoded_bytes(),
            metadata.dev(),
            metadata.ino(),
        ))?;
        Ok(source_revision(&source).replacen("sha256:", "trash:", 1))
    }

    fn snapshot(
        storage: &Storage,
        context: &CommandContext,
        item: trash::TrashItem,
        signal: &AtomicBool,
    ) -> Result<Option<Snapshot>> {
        let Some(path) = public_path(storage, &item) else {
            return Ok(None);
        };
        let info = Path::new(&item.id);
        let Some(root) = info.parent().and_then(Path::parent) else {
            return Ok(None);
        };
        let Some(name) = info.file_stem() else {
            return Ok(None);
        };
        if info
            .extension()
            .is_none_or(|extension| extension != "trashinfo")
            || !fs::symlink_metadata(info)?.is_file()
            || !real_ancestors(info)?
        {
            return Ok(None);
        }
        let payload = root.join("files").join(name);
        if !real_ancestors(&payload)? {
            return Ok(None);
        }
        let id = identity(storage, &item)?;
        let mut hash = Digest::new(&SHA256);
        hash.update(id.as_bytes());
        let mut pending = vec![
            (info.to_path_buf(), None),
            (payload.clone(), Some(path.clone())),
        ];
        let mut size = 0_u64;
        let mut inspected_bytes = 0_u64;
        let mut entries = 0;
        let directory = fs::symlink_metadata(&payload)?.is_dir();
        while let Some((source, public)) = pending.pop() {
            cancelled(signal)?;
            entries += 1;
            ensure!(
                entries <= MAX_ENTRIES,
                OperationError::new(
                    ErrorCode::Unsupported,
                    "Trash item exceeds the 10,000-entry inspection limit."
                )
            );
            if let Some(public) = &public
                && (storage.move_path(public).is_err()
                    || !context.config.features.file_view_enabled(public))
            {
                return Ok(None);
            }
            let before = fs::symlink_metadata(&source)?;
            if before.file_type().is_symlink()
                || !(before.is_file() || before.is_dir())
                || !real_ancestors(&source)?
            {
                return Ok(None);
            }
            hash.update(&serde_json::to_vec(&(public.as_deref(), stamp(&before)))?);
            if before.is_dir() {
                let mut children = fs::read_dir(&source)?
                    .take(MAX_ENTRIES + 1)
                    .collect::<std::io::Result<Vec<_>>>()?;
                children.sort_by_key(std::fs::DirEntry::file_name);
                ensure!(
                    entries + pending.len() + children.len() <= MAX_ENTRIES,
                    OperationError::new(
                        ErrorCode::Unsupported,
                        "Trash item exceeds the 10,000-entry inspection limit."
                    )
                );
                for child in children.into_iter().rev() {
                    let Some(name) = child.file_name().to_str().map(str::to_owned) else {
                        return Ok(None);
                    };
                    pending.push((
                        child.path(),
                        Some(format!("{}/{name}", public.as_deref().unwrap_or_default())),
                    ));
                }
            } else {
                inspected_bytes = inspected_bytes
                    .checked_add(before.len())
                    .filter(|size| *size <= MAX_BYTES)
                    .ok_or_else(|| {
                        OperationError::new(
                            ErrorCode::Unsupported,
                            "Trash item exceeds the 64 MiB inspection limit.",
                        )
                    })?;
                if public.is_some() {
                    size += before.len();
                }
                let mut input = fs::File::open(&source)?;
                let mut buffer = [0; 16 * 1024];
                let mut read = 0;
                loop {
                    cancelled(signal)?;
                    let count = input.read(&mut buffer)?;
                    if count == 0 {
                        break;
                    }
                    read += count as u64;
                    ensure!(
                        read <= before.len(),
                        OperationError::new(
                            ErrorCode::StaleRevision,
                            "Trash item changed during inspection."
                        )
                    );
                    hash.update(&buffer[..count]);
                }
                ensure!(
                    read == before.len() && stamp(&input.metadata()?) == stamp(&before),
                    OperationError::new(
                        ErrorCode::StaleRevision,
                        "Trash item changed during inspection."
                    )
                );
            }
            ensure!(
                stamp(&fs::symlink_metadata(source)?) == stamp(&before),
                OperationError::new(
                    ErrorCode::StaleRevision,
                    "Trash item changed during inspection."
                )
            );
        }
        Ok(Some(Snapshot {
            item,
            id,
            path,
            payload,
            revision: source_revision(hash.finish().as_ref()),
            size,
            directory,
        }))
    }

    fn items(storage: &Storage, context: &CommandContext) -> Result<Vec<trash::TrashItem>> {
        storage.list_trash(&context.config.features).map_err(|_| {
            OperationError::new(
                ErrorCode::Internal,
                "The operating system trash could not be listed.",
            )
            .into()
        })
    }

    pub(super) fn run(context: &CommandContext, action: TrashCmd) -> Result<Output> {
        let storage = context.storage()?;
        let signal = Arc::new(AtomicBool::new(false));
        let _interrupt = InterruptGuard::new(&signal)?;
        if let TrashCmd::List { page } = action {
            let mut values = Vec::new();
            let mut warnings = Vec::new();
            for item in items(&storage, context)? {
                cancelled(&signal)?;
                let Some(path) = public_path(&storage, &item) else {
                    continue;
                };
                match snapshot(&storage, context, item, &signal) {
                    Ok(Some(snapshot)) => {
                        values.push(json!({"id": snapshot.id, "path": snapshot.path,
                        "revision": snapshot.revision, "deleted_at": snapshot.item.time_deleted,
                        "kind": if snapshot.directory { "directory" } else { "file" },
                        "size_bytes": snapshot.size}))
                    }
                    Ok(None) => {}
                    Err(error) => {
                        cancelled(&signal)?;
                        let message = error
                            .downcast_ref::<OperationError>()
                            .map_or("Trash item could not be inspected safely.", |error| {
                                error.message.as_str()
                            });
                        warnings.push(format!("{path}: {message}"));
                    }
                }
            }
            values.sort_by(|left, right| {
                (left["path"].as_str(), left["id"].as_str())
                    .cmp(&(right["path"].as_str(), right["id"].as_str()))
            });
            warnings.sort();
            return collection(values, &page, warnings);
        }
        let (id, expected, purge) = match action {
            TrashCmd::Restore { id, if_match } => (id, if_match, false),
            TrashCmd::Purge { id, if_match, yes } => {
                ensure!(
                    yes,
                    OperationError::new(ErrorCode::InvalidInput, "Trash purge requires --yes.")
                );
                (id, if_match, true)
            }
            TrashCmd::List { .. } => unreachable!("listing handled above"),
        };
        ensure!(
            id.strip_prefix("trash:").is_some_and(|hex| hex.len() == 64
                && hex
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))),
            OperationError::new(ErrorCode::InvalidInput, "Invalid trash item ID.")
        );
        let _writer = storage.saved_data_writer()?;
        let mut targets = Vec::new();
        for item in items(&storage, context)? {
            if public_path(&storage, &item).is_some()
                && identity(&storage, &item).is_ok_and(|actual| actual == id)
            {
                targets.push(item);
            }
        }
        ensure!(
            targets.len() <= 1,
            OperationError::new(
                ErrorCode::AmbiguousTarget,
                "Trash item identity is ambiguous."
            )
        );
        let item = targets.pop().ok_or_else(|| {
            OperationError::new(ErrorCode::NotFound, "Public trash item was not found.")
        })?;
        let snapshot = snapshot(&storage, context, item, &signal)?.ok_or_else(|| {
            OperationError::new(ErrorCode::NotFound, "Public trash item was not found.")
        })?;
        check_source_revision(&snapshot.revision, &expected)?;
        let destination = storage.move_path(&snapshot.path)?;
        if !purge {
            match fs::symlink_metadata(&destination) {
                Ok(_) => {
                    return Err(OperationError::new(
                        ErrorCode::DestinationExists,
                        "Restore destination already exists; trash item retained.",
                    )
                    .into());
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        cancelled(&signal)?;
        let output = Output::new(
            json!({"id": snapshot.id, "path": snapshot.path,
            "action": if purge { "purge" } else { "restore" }, "changed": true, "persisted": true}),
            format!(
                "{} {}\n",
                if purge { "Purged" } else { "Restored" },
                snapshot.path
            ),
        )?;
        let result = if purge {
            storage.purge_trash_items(vec![snapshot.item])
        } else {
            storage.restore_trash_items(vec![snapshot.item])
        };
        match result {
            Ok(()) => Ok(output),
            Err(error)
                if matches!(
                    error.downcast_ref::<trash::Error>(),
                    Some(trash::Error::RestoreCollision { .. })
                ) =>
            {
                Err(OperationError::new(
                    ErrorCode::DestinationExists,
                    "Restore destination already exists; trash item retained.",
                )
                .into())
            }
            Err(_) => {
                let mut failure = OperationError::new(
                    ErrorCode::PartialCompletion,
                    "Trash operation failed; inspect the original path and trash before retrying.",
                );
                failure.details = json!({"id": snapshot.id, "path": snapshot.path,
                    "action": if purge { "purge" } else { "restore" },
                    "complete": false, "outcome": "uncertain", "requires_inspection": true,
                    "published": null, "payload_remaining": snapshot.payload.try_exists().ok()});
                Err(failure.into())
            }
        }
    }
}
