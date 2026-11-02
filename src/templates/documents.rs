//! Baselines and publication for template sources and folder-variable files.
use super::is_folder_template_config;
use crate::operation::{ErrorCode, OperationError};
use crate::storage::Storage;
use crate::storage::documents::{DocumentSnapshot, read_bounded_text};
use anyhow::{Context, Result, ensure};
use std::fs;
use std::path::{Component, Path, PathBuf};

const MAX_SOURCE_BYTES: usize = 16 * 1024 * 1024;

fn invalid(message: &str) -> OperationError {
    OperationError::new(ErrorCode::InvalidInput, message)
}

impl Storage {
    /// Exact filenames are separate from the TUI's display-name sanitization.
    pub fn template_file_path(&self, filename: &str) -> Result<PathBuf> {
        ensure!(
            !filename.is_empty()
                && !filename.starts_with('.')
                && !filename.contains(['/', '\\'])
                && Path::new(filename)
                    .extension()
                    .is_some_and(|ext| ext == "toml"),
            invalid("Template identity must be one non-hidden filename including .toml.")
        );
        self.managed_template_path(&self.templates_dir.join(filename))
    }

    pub(crate) fn managed_template_path(&self, path: &Path) -> Result<PathBuf> {
        let root = self.data_dir.canonicalize()?;
        let relative = path
            .strip_prefix(&self.data_dir)
            .or_else(|_| path.strip_prefix(&root))
            .map_err(|_| invalid("Template is outside the vault."))?;
        ensure!(
            relative
                .components()
                .all(|part| matches!(part, Component::Normal(_))),
            invalid("Invalid template path component.")
        );
        let path = root.join(relative);
        if is_folder_template_config(&path) {
            let folder = path
                .parent()
                .context("folder config has no parent")?
                .strip_prefix(&root)?
                .to_str()
                .context("Folder paths must be UTF-8")?;
            let path = self
                .template_folder_path(folder)?
                .join(super::FOLDER_TEMPLATE_CONFIG);
            self.check_folder_template_config_path(&path)?;
            return Ok(path);
        }
        let directory = root.join(self.templates_dir.strip_prefix(&self.data_dir)?);
        ensure!(
            path.parent() == Some(directory.as_path())
                && path.extension().is_some_and(|ext| ext == "toml")
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| !name.starts_with('.')),
            invalid("Path does not name a managed template.")
        );
        let mut current = root.clone();
        for component in relative.components() {
            ensure!(
                matches!(component, Component::Normal(_)),
                invalid("Invalid template path component.")
            );
            current.push(component);
            match fs::symlink_metadata(&current) {
                Ok(metadata) => {
                    ensure!(
                        !metadata.file_type().is_symlink(),
                        invalid("Template paths cannot traverse symlinks.")
                    );
                    ensure!(
                        if current == path {
                            metadata.is_file()
                        } else {
                            metadata.is_dir()
                        },
                        invalid("Template path contains an incompatible entry.")
                    );
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(current)
    }

    pub(crate) fn template_snapshot(
        &self,
        path: &Path,
        source: String,
    ) -> Result<DocumentSnapshot> {
        let path = self.managed_template_path(path)?;
        ensure!(
            source.len() <= MAX_SOURCE_BYTES,
            invalid("Template source exceeds 16 MiB.")
        );
        let root = self.data_dir.canonicalize()?;
        let id = path
            .strip_prefix(root)?
            .components()
            .map(|part| {
                part.as_os_str()
                    .to_str()
                    .ok_or_else(|| invalid("Template paths must be UTF-8."))
            })
            .collect::<std::result::Result<Vec<_>, _>>()?
            .join("/");
        Ok(DocumentSnapshot::loaded(id, source))
    }

    pub fn load_template_document(&self, path: &Path) -> Result<DocumentSnapshot> {
        let path = self.managed_template_path(path)?;
        self.template_snapshot(&path, read_bounded_text(&path, MAX_SOURCE_BYTES)?)
    }

    pub(crate) fn save_template_document_to(
        &self,
        baseline: &DocumentSnapshot,
        source: &str,
        destination: &Path,
    ) -> Result<DocumentSnapshot> {
        let _guard = self.write_guard()?;
        self.save_template_document_to_locked(baseline, source, destination)
    }

    pub(crate) fn create_template_document_locked(
        &self,
        path: &Path,
        source: &str,
    ) -> Result<DocumentSnapshot> {
        let snapshot = self.template_snapshot(path, source.to_owned())?;
        let path = self.managed_template_path(path)?;
        if is_folder_template_config(&path) {
            super::FolderTemplateConfig::parse(source)?;
        }
        fs::create_dir_all(path.parent().context("template has no parent")?)?;
        self.managed_template_path(&path)?;
        crate::fsutil::atomic_create(&path, source.as_bytes())?;
        Ok(snapshot)
    }

    pub(crate) fn save_template_document_to_locked(
        &self,
        baseline: &DocumentSnapshot,
        source: &str,
        destination: &Path,
    ) -> Result<DocumentSnapshot> {
        let path = self.managed_template_path(&self.data_dir.join(baseline.id()))?;
        let destination = self.managed_template_path(destination)?;
        let next = self.template_snapshot(&destination, source.to_owned())?;
        ensure!(
            is_folder_template_config(&path) == is_folder_template_config(&destination),
            invalid("Cannot move a template into a folder-variable file.")
        );
        if is_folder_template_config(&path) {
            ensure!(
                path == destination,
                invalid("Folder-variable files cannot be renamed.")
            );
            super::FolderTemplateConfig::parse(source)?;
        }
        self.check_template_baseline(baseline)?;
        if path == destination && source == baseline.source() {
            return Ok(baseline.clone());
        }
        ensure!(
            !fs::metadata(&path)?.permissions().readonly(),
            OperationError::new(ErrorCode::PermissionDenied, "Template is read-only.")
        );
        if path == destination {
            crate::fsutil::atomic_write_preserving_permissions(&path, source.as_bytes())?;
        } else {
            crate::fsutil::atomic_create_preserving_permissions(
                &destination,
                &path,
                source.as_bytes(),
            )?;
            if let Err(error) = fs::remove_file(&path) {
                if fs::remove_file(&destination).is_err() {
                    let mut failure = OperationError::new(
                        ErrorCode::PartialCompletion,
                        "Template copy published, but source removal and rollback failed.",
                    );
                    failure.details = serde_json::json!({"published": true, "path": next.id(), "source_retained": true});
                    return Err(anyhow::Error::new(failure).context(error));
                }
                return Err(error.into());
            }
            sync_removed(&path)?;
        }
        Ok(next)
    }

    fn check_template_baseline(&self, baseline: &DocumentSnapshot) -> Result<()> {
        let current = self.load_template_document(&self.data_dir.join(baseline.id()))?;
        ensure!(
            current.source() == baseline.source(),
            OperationError::new(
                ErrorCode::StaleRevision,
                "Template changed on disk; reload before saving."
            )
        );
        Ok(())
    }

    pub(crate) fn delete_template_document_locked(
        &self,
        baseline: &DocumentSnapshot,
    ) -> Result<()> {
        self.check_template_baseline(baseline)?;
        let path = self.managed_template_path(&self.data_dir.join(baseline.id()))?;
        ensure!(
            !fs::metadata(&path)?.permissions().readonly(),
            OperationError::new(ErrorCode::PermissionDenied, "Template is read-only.")
        );
        fs::remove_file(&path)?;
        sync_removed(&path)
    }
}

fn sync_removed(path: &Path) -> Result<()> {
    #[cfg(unix)]
    if let Err(error) = fs::File::open(path.parent().context("template has no parent")?)
        .and_then(|directory| directory.sync_all())
    {
        let mut failure = OperationError::new(
            ErrorCode::PartialCompletion,
            "Template removed, but directory synchronization failed.",
        );
        failure.details = serde_json::json!({"published": true, "path": path, "removed": true});
        return Err(anyhow::Error::new(failure).context(error));
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn storage(root: &Path) -> Storage {
        Storage {
            data_dir: root.into(),
            notes_dir: root.into(),
            config_dir: root.into(),
            templates_dir: root.join(".clin/templates"),
            skip_dir_patterns: Vec::new(),
            frontmatter_policy: crate::frontmatter::WritePolicy::default(),
        }
    }

    #[test]
    fn template_writers_reject_stale_sources_and_share_native_coordination() -> Result<()> {
        let root = tempfile::tempdir()?;
        let storage = storage(root.path());
        let path = storage.template_file_path("example.toml")?;
        let baseline = storage
            .saved_data_writer()?
            .create_template_document(&path, "original")?;
        let writer = storage.saved_data_writer()?;
        assert_eq!(
            crate::operation::error_code(
                &storage
                    .save_template(
                        "example",
                        &super::super::Template::parse("name='Example'\n[content]")?
                    )
                    .unwrap_err()
            ),
            ErrorCode::Busy
        );
        fs::write(&path, "other writer")?;
        assert_eq!(
            crate::operation::error_code(
                &writer.save_template_document(&baseline, "new").unwrap_err()
            ),
            ErrorCode::StaleRevision
        );
        assert_eq!(
            crate::operation::error_code(&writer.delete_template_document(&baseline).unwrap_err()),
            ErrorCode::StaleRevision
        );
        assert_eq!(fs::read_to_string(&path)?, "other writer");
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn template_publication_preserves_modes_and_rejects_aliases_and_escapes() -> Result<()> {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let root = tempfile::tempdir()?;
        let outside = tempfile::tempdir()?;
        let storage = storage(root.path());
        let path = storage.template_file_path("example.toml")?;
        let baseline = storage
            .saved_data_writer()?
            .create_template_document(&path, "original")?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640))?;
        let saved = storage
            .saved_data_writer()?
            .save_template_document(&baseline, "new")?;
        assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o640);
        let target = storage.template_file_path("occupied.toml")?;
        fs::write(&target, "keep")?;
        assert_eq!(
            crate::operation::error_code(
                &storage
                    .save_template_document_to(&saved, "rename", &target)
                    .unwrap_err()
            ),
            ErrorCode::DestinationExists
        );
        assert_eq!(fs::read_to_string(&path)?, "new");
        assert_eq!(fs::read_to_string(&target)?, "keep");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o400))?;
        let writer = storage.saved_data_writer()?;
        for error in [
            writer
                .save_template_document(&saved, "blocked")
                .unwrap_err(),
            writer.delete_template_document(&saved).unwrap_err(),
        ] {
            assert_eq!(
                crate::operation::error_code(&error),
                ErrorCode::PermissionDenied
            );
        }
        drop(writer);
        symlink(&path, storage.templates_dir.join("alias.toml"))?;
        assert!(storage.template_file_path("alias.toml").is_err());
        symlink(outside.path(), root.path().join("escape"))?;
        let escape = root.path().join("escape/new/.clin-template.toml");
        assert!(
            storage
                .saved_data_writer()?
                .create_template_document(&escape, "")
                .is_err()
        );
        assert!(!outside.path().join("new").exists());
        Ok(())
    }

    #[test]
    fn example_initialization_is_coordinated_and_preserves_existing_sources() -> Result<()> {
        let root = tempfile::tempdir()?;
        let storage = storage(root.path());
        let created = storage.create_example_templates()?;
        assert_eq!(created.len(), 3);
        let path = storage.template_file_path("meeting.toml")?;
        fs::write(&path, "custom source")?;
        assert!(storage.create_example_templates()?.is_empty());
        assert_eq!(fs::read_to_string(&path)?, "custom source");
        for invalid in [
            "",
            "../escape.toml",
            ".hidden.toml",
            "directory/name.toml",
            "name",
            "name\\other.toml",
        ] {
            assert!(storage.template_file_path(invalid).is_err());
        }
        Ok(())
    }
}
