//! Explicit, coordinated vault copies with complete preflight and per-file outcomes.
use crate::operation::{ErrorCode, OperationError, error_code};
use anyhow::{Context, Result};
use serde::Serialize;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, clap::ValueEnum, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictPolicy {
    #[default]
    Error,
    Skip,
    Overwrite,
}

#[derive(Debug, Serialize)]
pub struct MigrationItem {
    pub source: String,
    pub destination: String,
    pub overwritten: bool,
}

#[derive(Debug, Serialize)]
pub struct MigrationFailure {
    pub source: String,
    pub destination: String,
    pub error: OperationError,
}

#[derive(Debug, Serialize)]
pub struct MigrationReport {
    pub source: PathBuf,
    pub destination: PathBuf,
    pub complete: bool,
    pub completed: Vec<MigrationItem>,
    pub skipped: Vec<MigrationItem>,
    pub directories_created: Vec<String>,
    pub failed: Option<MigrationFailure>,
    pub unattempted: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Fingerprint {
    digest: [u8; 32],
    len: u64,
}

fn fingerprint(path: &Path) -> Result<Fingerprint> {
    let metadata = fs::symlink_metadata(path)?;
    anyhow::ensure!(
        metadata.is_file(),
        invalid("Migration requires regular non-symlink files.")
    );
    let mut file = fs::File::open(path)?;
    let before = file.metadata()?;
    let mut digest = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buffer = [0; 16 * 1024];
    let mut len = 0u64;
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
        len += count as u64;
    }
    let after = file.metadata()?;
    anyhow::ensure!(
        len == before.len()
            && after.len() == before.len()
            && after.modified().ok() == before.modified().ok(),
        OperationError::new(
            ErrorCode::StaleRevision,
            "Migration input changed during preflight."
        )
    );
    Ok(Fingerprint {
        digest: digest.finish().as_ref().try_into().expect("SHA-256 length"),
        len,
    })
}

struct FilePlan {
    source: String,
    destination: String,
    source_fingerprint: Option<Fingerprint>,
    destination_fingerprint: Option<Fingerprint>,
    skip: bool,
    replace: bool,
}

struct DirectoryPlan {
    source: PathBuf,
    destination: PathBuf,
    permissions: fs::Permissions,
}

struct Plan {
    source: PathBuf,
    destination: PathBuf,
    directories: Vec<DirectoryPlan>,
    files: Vec<FilePlan>,
    root_permissions: fs::Permissions,
}

fn invalid(message: &str) -> OperationError {
    OperationError::new(ErrorCode::InvalidInput, message)
}

fn identity(path: &Path) -> Result<String> {
    path.components()
        .map(|component| {
            component
                .as_os_str()
                .to_str()
                .ok_or_else(|| invalid("Migration paths must be UTF-8."))
        })
        .collect::<std::result::Result<Vec<_>, _>>()
        .map(|parts| parts.join("/"))
        .map_err(Into::into)
}

fn mapped(path: &Path, legacy: bool) -> PathBuf {
    if legacy {
        if let Ok(suffix) = path.strip_prefix("notes") {
            return suffix.to_path_buf();
        }
        if let Ok(suffix) = path.strip_prefix("templates") {
            return Path::new(".clin/templates").join(suffix);
        }
    }
    path.to_path_buf()
}

fn check_destination(root: &Path, relative: &Path) -> Result<Option<fs::Metadata>> {
    anyhow::ensure!(
        fs::symlink_metadata(root)?.is_dir(),
        invalid("Migration root is no longer a real directory.")
    );
    let mut path = root.to_path_buf();
    let mut metadata = None;
    let components: Vec<_> = relative.components().collect();
    for (index, component) in components.iter().enumerate() {
        anyhow::ensure!(
            matches!(component, std::path::Component::Normal(_)),
            invalid("Invalid migration path component.")
        );
        path.push(component);
        metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => {
                anyhow::ensure!(
                    !metadata.file_type().is_symlink(),
                    invalid("Migration cannot traverse destination symlinks.")
                );
                if index + 1 < components.len() {
                    anyhow::ensure!(
                        metadata.is_dir(),
                        OperationError::new(
                            ErrorCode::DestinationExists,
                            "Migration destination ancestor is not a directory."
                        )
                    );
                }
                Some(metadata)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
    }
    Ok(metadata)
}

impl Plan {
    fn build(
        source: PathBuf,
        destination: PathBuf,
        conflict: ConflictPolicy,
        legacy: bool,
    ) -> Result<Self> {
        if legacy {
            anyhow::ensure!(
                fs::symlink_metadata(source.join("notes"))?.is_dir(),
                invalid("Legacy migration requires a real notes/ directory.")
            );
        }
        let mut directories = Vec::new();
        let mut files = Vec::new();
        let mut collisions = Vec::new();
        let mut seen = std::collections::BTreeMap::new();
        let mut pending = vec![PathBuf::new()];
        while let Some(relative) = pending.pop() {
            let path = source.join(&relative);
            let metadata = fs::symlink_metadata(&path)?;
            anyhow::ensure!(
                !metadata.file_type().is_symlink(),
                invalid("Migration cannot copy source symlinks.")
            );
            let target = mapped(&relative, legacy);
            identity(&relative)?;
            if target.parent() == Some(Path::new(".clin"))
                && matches!(
                    target.file_name().and_then(|name| name.to_str()),
                    Some("write.lock" | "calendar.lock" | "recovery.lock")
                )
            {
                continue;
            }
            if !target.as_os_str().is_empty() {
                let is_directory = metadata.is_dir();
                if let Some(previous_is_directory) = seen.insert(target.clone(), is_directory) {
                    anyhow::ensure!(
                        previous_is_directory && is_directory,
                        OperationError::new(
                            ErrorCode::DestinationExists,
                            "Multiple source entries map to an incompatible destination."
                        )
                    );
                }
            }
            if metadata.is_dir() {
                if !target.as_os_str().is_empty() {
                    if let Some(existing) = check_destination(&destination, &target)? {
                        anyhow::ensure!(
                            existing.is_dir(),
                            OperationError::new(
                                ErrorCode::DestinationExists,
                                "Migration directory collides with a file."
                            )
                        );
                    }
                    directories.push(DirectoryPlan {
                        source: relative.clone(),
                        destination: target,
                        permissions: metadata.permissions(),
                    });
                }
                let mut entries = fs::read_dir(&path)?
                    .map(|entry| entry.map(|entry| relative.join(entry.file_name())))
                    .collect::<std::io::Result<Vec<_>>>()?;
                entries.sort();
                pending.extend(entries.into_iter().rev());
            } else {
                anyhow::ensure!(
                    metadata.is_file(),
                    invalid("Migration cannot copy special files.")
                );
                let source_id = identity(&relative)?;
                let destination_id = identity(&target)?;
                let exists = check_destination(&destination, &target)?;
                if let Some(existing) = &exists {
                    anyhow::ensure!(
                        existing.is_file(),
                        OperationError::new(
                            ErrorCode::DestinationExists,
                            "Migration file collides with a directory."
                        )
                    );
                    if matches!(conflict, ConflictPolicy::Error) {
                        collisions.push(destination_id.clone());
                    }
                    if matches!(conflict, ConflictPolicy::Overwrite)
                        && existing.permissions().readonly()
                    {
                        return Err(OperationError::new(
                            ErrorCode::PermissionDenied,
                            "Migration destination contains a read-only file.",
                        )
                        .into());
                    }
                }
                let skip = exists.is_some() && matches!(conflict, ConflictPolicy::Skip);
                files.push(FilePlan {
                    source: source_id,
                    destination: destination_id,
                    source_fingerprint: None,
                    destination_fingerprint: None,
                    skip,
                    replace: exists.is_some() && matches!(conflict, ConflictPolicy::Overwrite),
                });
            }
        }
        if !collisions.is_empty() {
            let mut error = OperationError::new(
                ErrorCode::DestinationExists,
                "Migration destination collisions; choose an explicit conflict policy.",
            );
            collisions.sort();
            error.details = serde_json::json!({"paths": collisions});
            return Err(error.into());
        }
        files.sort_by(|a, b| a.destination.cmp(&b.destination));
        directories.sort_by(|a, b| {
            a.destination
                .components()
                .count()
                .cmp(&b.destination.components().count())
                .then(a.destination.cmp(&b.destination))
        });
        for file in &mut files {
            if !file.skip {
                file.source_fingerprint = Some(fingerprint(&source.join(&file.source))?);
                if file.replace {
                    file.destination_fingerprint =
                        Some(fingerprint(&destination.join(&file.destination))?);
                }
            }
        }
        let root_permissions = fs::metadata(&source)?.permissions();
        Ok(Self {
            source,
            destination,
            directories,
            files,
            root_permissions,
        })
    }

    fn execute(self, root_created: bool) -> MigrationReport {
        let mut report = MigrationReport {
            source: self.source.clone(),
            destination: self.destination.clone(),
            complete: true,
            completed: Vec::new(),
            skipped: Vec::new(),
            directories_created: Vec::new(),
            failed: None,
            unattempted: Vec::new(),
        };
        let mut created = Vec::new();
        if root_created {
            report.directories_created.push(".".to_owned());
            created.push(DirectoryPlan {
                source: PathBuf::new(),
                destination: PathBuf::new(),
                permissions: self.root_permissions,
            });
        }
        for directory in self.directories {
            let result = (|| -> Result<bool> {
                if let Some(metadata) =
                    check_destination(&self.destination, &directory.destination)?
                {
                    anyhow::ensure!(
                        metadata.is_dir(),
                        invalid("Migration directory changed after preflight.")
                    );
                    return Ok(false);
                }
                create_directory(
                    &self.destination.join(&directory.destination),
                    &directory.permissions,
                )?;
                Ok(true)
            })();
            match result {
                Ok(true) => {
                    report
                        .directories_created
                        .push(identity(&directory.destination).expect("preflight UTF-8 path"));
                    created.push(directory);
                }
                Ok(false) => {}
                Err(error) => {
                    report.unattempted = self
                        .files
                        .iter()
                        .map(|file| file.destination.clone())
                        .collect();
                    return fail(
                        report,
                        identity(&directory.source).unwrap_or_default(),
                        identity(&directory.destination).unwrap_or_default(),
                        error,
                    );
                }
            }
        }
        for (index, file) in self.files.iter().enumerate() {
            if file.skip {
                report.skipped.push(MigrationItem {
                    source: file.source.clone(),
                    destination: file.destination.clone(),
                    overwritten: false,
                });
                continue;
            }
            let result = (|| -> Result<()> {
                let target = self.destination.join(&file.destination);
                check_destination(&self.destination, Path::new(&file.destination))?;
                check_destination(&self.source, Path::new(&file.source))?;
                let current = match fs::symlink_metadata(&target) {
                    Ok(_) => Some(fingerprint(&target)?),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                    Err(error) => return Err(error.into()),
                };
                anyhow::ensure!(
                    current == file.destination_fingerprint,
                    OperationError::new(
                        ErrorCode::StaleRevision,
                        "Migration destination changed after preflight; file retained."
                    )
                );
                let expected = file
                    .source_fingerprint
                    .as_ref()
                    .expect("preflight fingerprint");
                crate::fsutil::atomic_copy_checked(
                    &self.source.join(&file.source),
                    &target,
                    file.destination_fingerprint.is_some(),
                    &expected.digest,
                )
            })();
            if let Err(error) = result {
                report.unattempted = self.files[index + 1..]
                    .iter()
                    .map(|file| file.destination.clone())
                    .collect();
                return fail(report, file.source.clone(), file.destination.clone(), error);
            }
            report.completed.push(MigrationItem {
                source: file.source.clone(),
                destination: file.destination.clone(),
                overwritten: file.destination_fingerprint.is_some(),
            });
        }
        for directory in created.into_iter().rev() {
            let path = self.destination.join(&directory.destination);
            if let Err(error) = finish_directory(&path, directory.permissions) {
                return fail(
                    report,
                    identity(&directory.source).unwrap_or_default(),
                    identity(&directory.destination).unwrap_or_default(),
                    error,
                );
            }
        }
        report
    }
}

fn fail(
    mut report: MigrationReport,
    source: String,
    destination: String,
    error: anyhow::Error,
) -> MigrationReport {
    report.complete = false;
    let error = error
        .downcast_ref::<OperationError>()
        .cloned()
        .unwrap_or_else(|| OperationError::new(error_code(&error), format!("{error:#}")));
    report.failed = Some(MigrationFailure {
        source,
        destination,
        error,
    });
    report
}

fn create_directory(path: &Path, permissions: &fs::Permissions) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        fs::DirBuilder::new()
            .mode(permissions.mode() | 0o700)
            .create(path)?;
    }
    #[cfg(not(unix))]
    {
        let _ = permissions;
        fs::create_dir(path)?;
    }
    Ok(())
}

fn finish_directory(path: &Path, permissions: fs::Permissions) -> Result<()> {
    #[cfg(unix)]
    let directory = fs::File::open(path)?;
    fs::set_permissions(path, permissions)?;
    #[cfg(unix)]
    {
        directory.sync_all()?;
        fs::File::open(path.parent().context("migration directory has no parent")?)?.sync_all()?;
    }
    Ok(())
}

fn storage(root: &Path) -> crate::storage::Storage {
    crate::storage::Storage {
        data_dir: root.into(),
        notes_dir: root.into(),
        config_dir: root.into(),
        templates_dir: root.join(".clin/templates"),
        skip_dir_patterns: Vec::new(),
        frontmatter_policy: crate::frontmatter::WritePolicy::default(),
    }
}

/// Copy the complete vault, including attachments, subnotes and recovery records.
/// Native coordination files stay local; active writers block migration.
pub fn migrate(
    source: &Path,
    destination: &Path,
    conflict: ConflictPolicy,
    legacy_layout: bool,
) -> Result<MigrationReport> {
    let source = source.canonicalize()?;
    anyhow::ensure!(
        source.is_dir(),
        invalid("Migration source must be a directory.")
    );
    let destination = crate::local_state::vault_identity_path(destination)?;
    anyhow::ensure!(
        !destination.starts_with(&source) && !source.starts_with(&destination),
        invalid("Migration vaults must not contain each other.")
    );
    let root_created = !destination.try_exists()?;
    if root_created {
        fs::create_dir_all(
            destination
                .parent()
                .context("migration destination has no parent")?,
        )?;
        create_directory(&destination, &fs::metadata(&source)?.permissions())?;
    }
    anyhow::ensure!(
        destination.is_dir(),
        invalid("Migration destination must be a directory.")
    );
    let mut roots = [storage(&source), storage(&destination)];
    roots.sort_by(|a, b| a.data_dir.cmp(&b.data_dir));
    let mut calendar = Vec::new();
    let mut recovery = Vec::new();
    let mut documents = Vec::new();
    for root in &roots {
        calendar.push(root.calendar_guard()?);
    }
    for root in &roots {
        recovery.push(root.recovery_guard(true).context(
            "Vault has live recovery writers; close other clin sessions before migrating",
        )?);
    }
    for root in &roots {
        documents.push(root.write_guard()?);
    }
    Ok(Plan::build(source, destination, conflict, legacy_layout)?.execute(root_created))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_preflights_all_collisions_and_honors_explicit_policies() -> Result<()> {
        let source = tempfile::tempdir()?;
        let destination = tempfile::tempdir()?;
        fs::write(source.path().join("a.md"), "new")?;
        fs::write(source.path().join("z.md"), "source")?;
        fs::write(destination.path().join("z.md"), "keep")?;
        let error = migrate(
            source.path(),
            destination.path(),
            ConflictPolicy::Error,
            false,
        )
        .unwrap_err();
        assert_eq!(error_code(&error), ErrorCode::DestinationExists);
        assert!(!destination.path().join("a.md").exists());
        let report = migrate(
            source.path(),
            destination.path(),
            ConflictPolicy::Skip,
            false,
        )?;
        assert!(report.complete);
        assert_eq!(report.completed.len(), 1);
        assert_eq!(report.skipped[0].destination, "z.md");
        assert_eq!(fs::read(destination.path().join("z.md"))?, b"keep");
        let report = migrate(
            source.path(),
            destination.path(),
            ConflictPolicy::Overwrite,
            false,
        )?;
        assert!(report.complete);
        assert!(report.completed.iter().all(|item| item.overwritten));
        assert_eq!(fs::read(destination.path().join("z.md"))?, b"source");
        assert_eq!(fs::read(source.path().join("z.md"))?, b"source");
        Ok(())
    }

    #[test]
    fn source_and_destination_changes_stop_copy_with_exact_partial_outcomes() -> Result<()> {
        for change_source in [true, false] {
            let source = tempfile::tempdir()?;
            let destination = tempfile::tempdir()?;
            for id in ["a.md", "b.md", "c.md"] {
                fs::write(source.path().join(id), id)?;
            }
            let plan = Plan::build(
                source.path().into(),
                destination.path().into(),
                ConflictPolicy::Error,
                false,
            )?;
            if change_source {
                fs::write(source.path().join("b.md"), "new source")?;
            } else {
                fs::write(destination.path().join("b.md"), "new destination")?;
            }
            let report = plan.execute(false);
            assert!(!report.complete);
            assert_eq!(report.completed.len(), 1);
            assert_eq!(report.completed[0].destination, "a.md");
            let failure = report.failed.unwrap();
            assert_eq!(failure.destination, "b.md");
            assert_eq!(failure.error.code, ErrorCode::StaleRevision);
            assert_eq!(report.unattempted, ["c.md"]);
            assert!(!destination.path().join("c.md").exists());
            if change_source {
                assert!(!destination.path().join("b.md").exists());
            } else {
                assert_eq!(
                    fs::read(destination.path().join("b.md"))?,
                    b"new destination"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn legacy_layout_preserves_root_assets_and_never_replaces_native_locks() -> Result<()> {
        let source = tempfile::tempdir()?;
        let destination = tempfile::tempdir()?;
        fs::create_dir_all(source.path().join("notes/.clin"))?;
        fs::create_dir_all(source.path().join("templates"))?;
        for (path, body) in [
            ("notes/a.md", "note"),
            ("templates/meeting.toml", "template"),
            ("table.base", "base"),
            ("notes/.clin/write.lock", "do not copy"),
        ] {
            fs::write(source.path().join(path), body)?;
        }
        let report = migrate(
            source.path(),
            destination.path(),
            ConflictPolicy::Overwrite,
            true,
        )?;
        assert!(report.complete);
        assert_eq!(report.completed.len(), 3);
        assert_eq!(fs::read(destination.path().join("a.md"))?, b"note");
        assert_eq!(fs::read(destination.path().join("table.base"))?, b"base");
        assert_eq!(
            fs::read(destination.path().join(".clin/templates/meeting.toml"))?,
            b"template"
        );
        assert_eq!(fs::read(destination.path().join(".clin/write.lock"))?, b"");
        fs::write(source.path().join("a.md"), "ambiguous mapping")?;
        let error = migrate(
            source.path(),
            destination.path(),
            ConflictPolicy::Overwrite,
            true,
        )
        .unwrap_err();
        assert_eq!(error_code(&error), ErrorCode::DestinationExists);
        assert_eq!(fs::read(destination.path().join("a.md"))?, b"note");
        Ok(())
    }

    #[test]
    fn legacy_structural_collisions_fail_before_copying_any_files() -> Result<()> {
        for file_in_notes in [true, false] {
            let source = tempfile::tempdir()?;
            let destination = tempfile::tempdir()?;
            let (file, directory) = if file_in_notes {
                ("notes/shared", "shared")
            } else {
                ("shared", "notes/shared")
            };
            fs::create_dir_all(source.path().join("notes"))?;
            fs::create_dir_all(source.path().join(directory))?;
            fs::write(source.path().join(file), "file")?;
            fs::write(source.path().join("notes/a.md"), "not published")?;
            let error = migrate(
                source.path(),
                destination.path(),
                ConflictPolicy::Overwrite,
                true,
            )
            .unwrap_err();
            assert_eq!(error_code(&error), ErrorCode::DestinationExists);
            assert!(!destination.path().join("a.md").exists());
            assert!(!destination.path().join("shared").exists());
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn new_vault_and_directory_permissions_match_the_source() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let source = tempfile::tempdir()?;
        let parent = tempfile::tempdir()?;
        let destination = parent.path().join("new-vault");
        fs::create_dir(source.path().join("private"))?;
        fs::write(source.path().join("private/note.md"), "keep private")?;
        fs::set_permissions(source.path(), fs::Permissions::from_mode(0o700))?;
        fs::set_permissions(
            source.path().join("private"),
            fs::Permissions::from_mode(0o750),
        )?;
        fs::set_permissions(
            source.path().join("private/note.md"),
            fs::Permissions::from_mode(0o640),
        )?;
        let report = migrate(source.path(), &destination, ConflictPolicy::Error, false)?;
        assert!(report.complete);
        for (path, mode) in [("", 0o700), ("private", 0o750), ("private/note.md", 0o640)] {
            assert_eq!(
                fs::metadata(destination.join(path))?.permissions().mode() & 0o777,
                mode
            );
        }
        Ok(())
    }

    #[test]
    fn vault_migration_rejects_live_calendar_sync_and_keeps_coordination_files_local() -> Result<()>
    {
        let source = tempfile::tempdir()?;
        let destination = tempfile::tempdir()?;
        let storage = crate::storage::Storage {
            data_dir: source.path().into(),
            notes_dir: source.path().into(),
            config_dir: source.path().into(),
            templates_dir: source.path().join(".clin/templates"),
            skip_dir_patterns: Vec::new(),
            frontmatter_policy: crate::frontmatter::WritePolicy::default(),
        };
        fs::write(source.path().join("a.md"), "body")?;
        let lock = storage.calendar_guard()?;
        assert!(
            migrate(
                source.path(),
                destination.path(),
                ConflictPolicy::Error,
                false
            )
            .is_err()
        );
        drop(lock);
        assert_eq!(
            migrate(
                source.path(),
                destination.path(),
                ConflictPolicy::Error,
                false
            )?
            .completed
            .len(),
            1
        );
        Ok(())
    }

    #[test]
    fn vault_migration_rejects_live_recovery_owners() -> Result<()> {
        let source = tempfile::tempdir()?;
        let destination = tempfile::tempdir()?;
        let storage = crate::storage::Storage {
            data_dir: source.path().into(),
            notes_dir: source.path().into(),
            config_dir: source.path().into(),
            templates_dir: source.path().join("templates"),
            skip_dir_patterns: Vec::new(),
            frontmatter_policy: crate::frontmatter::WritePolicy::default(),
        };
        fs::write(source.path().join("note.md"), "before")?;
        let worker = crate::storage::drafts::DraftWorker::spawn(storage)?;
        assert!(
            format!(
                "{:#}",
                migrate(
                    source.path(),
                    destination.path(),
                    ConflictPolicy::Error,
                    false
                )
                .err()
                .unwrap()
            )
            .contains("live recovery writers")
        );
        assert!(!destination.path().join("note.md").exists());
        drop(worker);
        assert_eq!(
            migrate(
                source.path(),
                destination.path(),
                ConflictPolicy::Error,
                false
            )?
            .completed
            .len(),
            1
        );
        Ok(())
    }

    #[test]
    fn vault_migration_retains_attachments_bases_hidden_files_and_private_records() -> Result<()> {
        let source = tempfile::tempdir()?;
        let destination = tempfile::tempdir()?;
        for id in [
            "notes/note.md",
            "table.base",
            "attachments/photo.png",
            ".clin/subnotes.bin",
            ".clin/document-recovery-v2/draft.bin",
            ".clin/templates/meeting.toml",
            ".obsidian/types.json",
            ".git/HEAD",
        ] {
            let path = source.path().join(id);
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(path, id)?;
        }
        let report = migrate(
            source.path(),
            destination.path(),
            ConflictPolicy::Error,
            false,
        )?;
        assert_eq!((report.completed.len(), report.skipped.len()), (8, 0));
        for id in [
            "notes/note.md",
            "table.base",
            "attachments/photo.png",
            ".clin/subnotes.bin",
            ".clin/document-recovery-v2/draft.bin",
            ".clin/templates/meeting.toml",
            ".obsidian/types.json",
            ".git/HEAD",
        ] {
            assert_eq!(fs::read_to_string(destination.path().join(id))?, id);
        }
        assert!(
            migrate(
                source.path(),
                &source.path().join("nested"),
                ConflictPolicy::Error,
                false
            )
            .is_err()
        );
        assert!(
            migrate(
                &source.path().join("missing"),
                destination.path(),
                ConflictPolicy::Error,
                false
            )
            .is_err()
        );
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn migration_rejects_symlink_escapes_and_preserves_conflicting_files() -> Result<()> {
        let source = tempfile::tempdir()?;
        let destination = tempfile::tempdir()?;
        let outside = tempfile::tempdir()?;
        fs::write(outside.path().join("secret"), "private")?;
        std::os::unix::fs::symlink(outside.path(), source.path().join("escape"))?;
        assert!(
            migrate(
                source.path(),
                destination.path(),
                ConflictPolicy::Error,
                false
            )
            .is_err()
        );
        assert!(!destination.path().join("escape/secret").exists());
        fs::write(source.path().join("note.md"), "source")?;
        fs::write(destination.path().join("note.md"), "destination")?;
        fs::remove_file(source.path().join("escape"))?;
        let report = migrate(
            source.path(),
            destination.path(),
            ConflictPolicy::Skip,
            false,
        )?;
        assert_eq!(report.skipped.len(), 1);
        assert_eq!(
            fs::read_to_string(destination.path().join("note.md"))?,
            "destination"
        );
        Ok(())
    }
}
