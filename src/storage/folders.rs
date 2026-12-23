//! Coordinated public folder operations and dependent subnote ownership.

use super::*;
use crate::operation::{ErrorCode, OperationError};

impl Storage {
    pub fn create_folder(&self, path: &str) -> Result<()> {
        let _guard = self.write_guard()?;
        self.create_folder_locked(path)
    }

    pub(super) fn create_folder_locked(&self, path: &str) -> Result<()> {
        let full_path = self.move_path(path)?;
        fs::create_dir_all(full_path).context("failed to create folder")
    }

    pub fn trash_folder(&self, path: &str) -> Result<()> {
        let _guard = self.write_guard()?;
        self.trash_folder_locked(path)
    }

    pub(super) fn trash_folder_locked(&self, path: &str) -> Result<()> {
        let full_path = self.trash_folder_path(path)?;
        trash::delete(&full_path).context("failed to move folder to trash")?;
        Ok(())
    }

    pub(crate) fn trash_folder_path(&self, path: &str) -> Result<PathBuf> {
        let full_path = self.move_path(path)?;
        validate_tree(&full_path, true)?;
        Ok(full_path)
    }

    pub fn rename_folder(&self, old_path: &str, new_path: &str) -> Result<()> {
        let _guard = self.write_guard()?;
        self.rename_folder_locked(old_path, new_path)
    }

    pub(super) fn rename_folder_locked(&self, old_path: &str, new_path: &str) -> Result<()> {
        let old_full = self.move_path(old_path)?;
        let new_full = self.move_path(new_path)?;
        anyhow::ensure!(
            !new_full.starts_with(&old_full),
            OperationError::new(ErrorCode::InvalidInput, "Cannot move a folder into itself")
        );
        validate_tree(&old_full, true)?;
        if new_full.try_exists()? {
            return Err(OperationError::new(
                ErrorCode::DestinationExists,
                "Target folder already exists",
            )
            .into());
        }
        if let Some(parent) = new_full.parent() {
            fs::create_dir_all(parent)?;
        }

        let root = self.notes_dir.canonicalize()?;
        let old_id = old_full
            .strip_prefix(&root)?
            .to_string_lossy()
            .replace('\\', "/");
        let new_id = new_full
            .strip_prefix(&root)?
            .to_string_lossy()
            .replace('\\', "/");
        let prefix = format!("{old_id}/");
        let mut db = self.load_subnotes_db()?;
        let parents: Vec<_> = db
            .keys()
            .filter_map(|id| {
                id.strip_prefix(&prefix)
                    .map(|suffix| (id.clone(), format!("{new_id}/{suffix}")))
            })
            .collect();
        for (old, new) in &parents {
            Self::check_subnotes_writable(&db, old)?;
            Self::check_subnotes_writable(&db, new)?;
            anyhow::ensure!(
                !db.contains_key(new),
                OperationError::new(
                    ErrorCode::DestinationExists,
                    "Destination already has subnotes; both records retained"
                )
            );
        }
        for (old, new) in &parents {
            db.insert(new.clone(), db[old].clone());
        }
        if !parents.is_empty() {
            self.save_subnotes_db(&db)?;
        }
        let result = (|| -> Result<()> {
            fs::rename(&old_full, &new_full).context("failed to rename folder")?;
            #[cfg(unix)]
            for parent in [old_full.parent(), new_full.parent()].into_iter().flatten() {
                fs::File::open(parent)?.sync_all()?;
            }
            Ok(())
        })();
        let cleanup = if !parents.is_empty() {
            if !old_full.exists() && new_full.exists() {
                for (old, _) in &parents {
                    db.remove(old);
                }
            } else if old_full.exists() && !new_full.exists() {
                for (_, new) in &parents {
                    db.remove(new);
                }
            }
            self.save_subnotes_db(&db)
                .context("subnotes cleanup failed; parent records retained for inspection")
        } else {
            Ok(())
        };
        result.and(cleanup).map_err(|error| {
            if new_full.exists() && !old_full.exists() {
                partial(
                    error,
                    new_path,
                    "Folder moved, but metadata or durability cleanup failed.",
                )
            } else {
                error
            }
        })
    }

    /// Recursively copy folder `src_rel` (relative to notes dir) into `target_folder`
    /// (relative, "" = vault root). On name conflict at target, append " (Copy)" then
    /// " (Copy 2)", etc. — never overwrites. Bails if `src_rel` is empty or if the
    /// resolved destination sits inside `src_rel`'s own subtree (would recurse forever).
    pub fn duplicate_folder(&self, src_rel: &str, target_folder: &str) -> Result<()> {
        let _guard = self.write_guard()?;
        if src_rel.is_empty() {
            anyhow::bail!("Cannot copy the vault root");
        }
        let base = src_rel.rsplit('/').next().unwrap_or(src_rel);
        let mut new_rel = if target_folder.is_empty() {
            base.to_string()
        } else {
            format!("{target_folder}/{base}")
        };

        // Copying "a" -> "" resolves to "a" (copy in place): NOT recursion, so let the
        // conflict-suffix loop below rename it to "a (Copy)". Only a destination that is
        // a strict descendant of src (e.g. target="a" -> "a/a") is forbidden.
        if new_rel.starts_with(&format!("{src_rel}/")) {
            anyhow::bail!("Cannot copy a folder into itself");
        }

        let mut suffix: u32 = 0;
        while self
            .validate_path_within_notes_dir(&new_rel)
            .is_some_and(|p| p.exists())
        {
            suffix += 1;
            let label = if suffix == 1 {
                format!("{base} (Copy)")
            } else {
                format!("{base} (Copy {suffix})")
            };
            new_rel = if target_folder.is_empty() {
                label
            } else {
                format!("{target_folder}/{label}")
            };
        }

        self.copy_folder_to_locked(src_rel, &new_rel)
    }

    /// Copy to an exact destination without suffixing or replacing existing data.
    pub fn copy_folder_to(&self, source: &str, destination: &str) -> Result<()> {
        let _guard = self.write_guard()?;
        self.copy_folder_to_locked(source, destination)
    }

    pub(super) fn copy_folder_to_locked(&self, source: &str, destination: &str) -> Result<()> {
        let src_full = self.move_path(source)?;
        let new_full = self.move_path(destination)?;
        anyhow::ensure!(
            !new_full.starts_with(&src_full),
            OperationError::new(ErrorCode::InvalidInput, "Cannot copy a folder into itself")
        );
        validate_tree(&src_full, false)?;
        if new_full.try_exists()? {
            return Err(OperationError::new(
                ErrorCode::DestinationExists,
                "Target folder already exists",
            )
            .into());
        }
        let mut db = self.load_subnotes_db()?;
        let prefix = format!("{source}/");
        let parents: Vec<_> = db
            .keys()
            .filter_map(|id| {
                id.strip_prefix(&prefix)
                    .map(|suffix| (id.clone(), format!("{destination}/{suffix}")))
            })
            .collect();
        for (old, new) in &parents {
            Self::check_subnotes_writable(&db, old)?;
            Self::check_subnotes_writable(&db, new)?;
            anyhow::ensure!(
                !db.contains_key(new),
                OperationError::new(
                    ErrorCode::DestinationExists,
                    "Destination already has subnotes; records retained."
                )
            );
        }
        fs::create_dir_all(new_full.parent().context("copy has no parent")?)?;
        create_copy_directory(&src_full, &new_full)?;
        (|| -> Result<()> {
            copy_dir_recursive(&src_full, &new_full)?;
            for (old, new) in &parents {
                db.insert(new.clone(), db[old].clone());
            }
            if !parents.is_empty() {
                self.save_subnotes_db(&db)?;
            }
            #[cfg(unix)]
            fs::File::open(new_full.parent().context("copy has no parent")?)?.sync_all()?;
            Ok(())
        })().map_err(|error| partial(error, destination,
            "Folder copy is incomplete; source retained. Inspect the destination before retrying."))
    }
}

fn partial(error: anyhow::Error, destination: &str, message: &str) -> anyhow::Error {
    let mut failure = OperationError::new(ErrorCode::PartialCompletion, message);
    failure.details = serde_json::json!({"published": true, "path": destination});
    anyhow::Error::new(failure).context(error)
}

fn validate_tree(root: &Path, writable: bool) -> Result<()> {
    if !fs::symlink_metadata(root)?.is_dir() {
        return Err(OperationError::new(
            ErrorCode::InvalidInput,
            "Folder target must be a real directory.",
        )
        .into());
    }
    let mut pending = vec![root.to_path_buf()];
    while let Some(path) = pending.pop() {
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.file_type().is_symlink() || !(metadata.is_file() || metadata.is_dir()) {
            return Err(OperationError::new(ErrorCode::InvalidInput, "Folder operations require regular files and real directories; symlinks are unsupported.").into());
        }
        if path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("clin"))
        {
            return Err(OperationError::new(
                ErrorCode::Unsupported,
                "Folder contains legacy encrypted files; use the previous release. Data retained.",
            )
            .into());
        }
        if writable && metadata.permissions().readonly() {
            return Err(OperationError::new(
                ErrorCode::PermissionDenied,
                "Folder contains read-only data.",
            )
            .into());
        }
        if metadata.is_dir() {
            let mut entries = fs::read_dir(path)?
                .map(|entry| entry.map(|entry| entry.path()))
                .collect::<std::io::Result<Vec<_>>>()?;
            entries.sort();
            pending.extend(entries.into_iter().rev());
        }
    }
    Ok(())
}
