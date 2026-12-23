//! Plaintext document I/O shared by Bases and property editing.

use super::{Storage, write_guard::CoordinationGuard};
use crate::operation::{ErrorCode, OperationError};
use anyhow::{Context, Result, bail};
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

pub(crate) fn read_bounded_text(path: &Path, max_bytes: usize) -> Result<String> {
    if !fs::metadata(path)
        .context("failed to inspect document")?
        .is_file()
    {
        return Err(OperationError::new(
            ErrorCode::InvalidInput,
            "failed to read document: not a regular file",
        )
        .into());
    }
    let file = fs::File::open(path).context("failed to open document")?;
    let mut source = String::new();
    file.take(max_bytes as u64 + 1)
        .read_to_string(&mut source)
        .context("failed to read UTF-8 document")?;
    if source.len() > max_bytes {
        return Err(OperationError::new(
            ErrorCode::InvalidInput,
            format!("document exceeds {max_bytes}-byte safety limit"),
        )
        .into());
    }
    Ok(source)
}

pub(crate) fn source_revision(source: &[u8]) -> String {
    use std::fmt::Write;
    let digest = ring::digest::digest(&ring::digest::SHA256, source);
    let mut token = String::with_capacity(71);
    token.push_str("sha256:");
    for byte in digest.as_ref() {
        write!(&mut token, "{byte:02x}").expect("formatting into String");
    }
    token
}

pub(crate) fn check_source_revision(actual: &str, expected: &str) -> Result<()> {
    let valid = expected.strip_prefix("sha256:").is_some_and(|hex| {
        hex.len() == 64
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    });
    if !valid {
        return Err(OperationError::new(ErrorCode::InvalidInput, "Invalid revision token.").into());
    }
    if expected != actual {
        return Err(OperationError::new(
            ErrorCode::StaleRevision,
            "Saved data changed since the supplied revision.",
        )
        .into());
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub struct DocumentChange {
    pub before: DocumentSnapshot,
    pub after: DocumentSnapshot,
}

#[derive(Clone, Debug)]
pub struct DocumentSnapshot {
    id: String,
    source: std::sync::Arc<str>,
    existing: bool,
    recovery_id: uuid::Uuid,
}

impl DocumentSnapshot {
    pub(crate) fn loaded(id: String, source: String) -> Self {
        Self {
            id,
            source: source.into(),
            existing: true,
            recovery_id: uuid::Uuid::new_v4(),
        }
    }
    pub(crate) fn new(id: String) -> Self {
        Self {
            id,
            source: "".into(),
            existing: false,
            recovery_id: uuid::Uuid::new_v4(),
        }
    }
    pub(crate) fn from_recovery(
        id: String,
        source: Option<String>,
        recovery_id: uuid::Uuid,
    ) -> Self {
        Self {
            id,
            existing: source.is_some(),
            source: source.unwrap_or_default().into(),
            recovery_id,
        }
    }
    pub(crate) fn exists(&self) -> bool {
        self.existing
    }
    pub(crate) fn for_destination(&self, id: String) -> Self {
        Self { id, ..self.clone() }
    }
    pub(crate) fn retain_recovery_id(mut self, previous: &Self) -> Self {
        self.recovery_id = previous.recovery_id;
        self
    }

    pub(crate) fn recovery_id(&self) -> uuid::Uuid {
        self.recovery_id
    }
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    /// Revision of the exact persisted UTF-8 bytes, including line endings and BOM.
    pub fn revision(&self) -> String {
        source_revision(self.source.as_bytes())
    }

    pub fn check_revision(&self, expected: &str) -> Result<()> {
        check_source_revision(&self.revision(), expected)
    }
}

/// Holds recovery-before-document coordination for one saved-data command.
/// Active TUI draft workers may coexist; recovery cannot replay during publication.
pub struct SavedDataWriter<'a> {
    storage: &'a Storage,
    _recovery: CoordinationGuard,
    _write: CoordinationGuard,
}

impl SavedDataWriter<'_> {
    pub(crate) fn storage(&self) -> &Storage {
        self.storage
    }
    pub fn import_attachment(&self, source: &Path, folder: &str) -> Result<String> {
        self.storage.import_attachment_locked(source, folder)
    }
    pub fn replace_subnotes(
        &self,
        parent_id: &str,
        before: &[super::SubNote],
        subnotes: &[super::SubNote],
    ) -> Result<()> {
        self.storage
            .replace_subnotes_locked(parent_id, before, subnotes)
    }
    pub fn initialize_templates(&self) -> Result<Vec<crate::templates::TemplateSummary>> {
        self.storage.create_example_templates_locked()
    }
    pub fn create_template_document(&self, path: &Path, source: &str) -> Result<DocumentSnapshot> {
        self.storage.create_template_document_locked(path, source)
    }
    pub fn save_template_document(
        &self,
        baseline: &DocumentSnapshot,
        source: &str,
    ) -> Result<DocumentSnapshot> {
        let path = self.storage.data_dir.join(baseline.id());
        self.storage
            .save_template_document_to_locked(baseline, source, &path)
    }
    pub fn delete_template_document(&self, baseline: &DocumentSnapshot) -> Result<()> {
        self.storage.delete_template_document_locked(baseline)
    }
    pub fn create_document(&self, id: &str, source: &str) -> Result<DocumentSnapshot> {
        self.storage.create_document_locked(id, source)
    }
    pub fn save_document(
        &self,
        baseline: &DocumentSnapshot,
        source: &str,
    ) -> Result<DocumentSnapshot> {
        self.storage.save_document_locked(baseline, source)
    }
    pub fn save_properties(
        &self,
        baseline: &DocumentSnapshot,
        changes: &[(String, Option<serde_yaml_ng::Value>)],
    ) -> Result<DocumentSnapshot> {
        let source = self.storage.properties_source(baseline, changes)?;
        self.save_document(baseline, &source)
    }
    pub fn relocate_document_to(
        &self,
        baseline: &DocumentSnapshot,
        destination: &str,
    ) -> Result<DocumentSnapshot> {
        self.storage
            .relocate_document_to_locked(baseline, destination)
    }
    pub fn copy_document_to(
        &self,
        baseline: &DocumentSnapshot,
        destination: &str,
    ) -> Result<DocumentSnapshot> {
        self.storage.copy_document_to_locked(baseline, destination)
    }
    pub fn trash_note(&self, id: &str) -> Result<()> {
        self.storage.trash_note_locked(id)
    }
    pub fn create_folder(&self, path: &str) -> Result<()> {
        self.storage.create_folder_locked(path)
    }
    pub fn rename_folder(&self, source: &str, destination: &str) -> Result<()> {
        self.storage.rename_folder_locked(source, destination)
    }
    pub fn copy_folder_to(&self, source: &str, destination: &str) -> Result<()> {
        self.storage.copy_folder_to_locked(source, destination)
    }
    pub fn trash_folder(&self, path: &str) -> Result<()> {
        self.storage.trash_folder_locked(path)
    }
}

impl Storage {
    pub fn saved_data_writer(&self) -> Result<SavedDataWriter<'_>> {
        let recovery = self.recovery_guard(false)?;
        let write = self.write_guard()?;
        if self.pending_document_recovery()? {
            return Err(OperationError::new(
                ErrorCode::RecoveryRequired,
                "Recovery records remain; inspect and recover them before changing saved data.",
            )
            .into());
        }
        Ok(SavedDataWriter {
            storage: self,
            _recovery: recovery,
            _write: write,
        })
    }

    /// Resolve a public vault path without permitting symlink or hidden-data escapes.
    /// Missing suffixes are allowed for creation; existing ancestors are checked first.
    pub(crate) fn document_path(&self, id: &str) -> Result<PathBuf> {
        let path = self.public_path(id)?;
        if [Path::new(id), path.as_path()].iter().any(|path| {
            path.extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("clin"))
        }) {
            return Err(OperationError::new(
                ErrorCode::Unsupported,
                "Legacy encrypted notes are unsupported; use the previous release to decrypt them.",
            )
            .into());
        }
        Ok(path)
    }

    pub(crate) fn public_path(&self, id: &str) -> Result<PathBuf> {
        if id.contains('\\') || id.split('/').any(|part| matches!(part, "" | "." | "..")) {
            return Err(OperationError::new(
                ErrorCode::InvalidInput,
                "Document identity must use forward slashes and normal path components.",
            )
            .into());
        }
        let path = self
            .validate_path_within_notes_dir(id)
            .filter(|p| p != &self.notes_dir)
            .ok_or_else(|| {
                OperationError::new(
                    ErrorCode::InvalidInput,
                    "Document path must be a non-empty public vault-relative path.",
                )
            })?;
        let root = self
            .notes_dir
            .canonicalize()
            .context("failed to resolve vault")?;
        let mut ancestor = path.as_path();
        let mut suffix = Vec::new();
        loop {
            match fs::symlink_metadata(ancestor) {
                Ok(_) => break,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    suffix.push(ancestor.file_name().context("invalid document path")?);
                    ancestor = ancestor.parent().context("invalid document ancestor")?;
                }
                Err(error) => return Err(error).context("failed to inspect document path"),
            }
        }
        let mut resolved = ancestor
            .canonicalize()
            .context("failed to resolve document path")?;
        let relative = resolved.strip_prefix(&root).map_err(|_| {
            OperationError::new(
                ErrorCode::InvalidInput,
                "Document path resolves outside vault.",
            )
        })?;
        if relative.components().any(
            |c| matches!(c, Component::Normal(name) if name.to_string_lossy().starts_with('.')),
        ) {
            return Err(OperationError::new(
                ErrorCode::InvalidInput,
                "Document path resolves to private vault data.",
            )
            .into());
        }
        for part in suffix.into_iter().rev() {
            resolved.push(part);
        }
        Ok(resolved)
    }

    pub(crate) fn load_public_attachment(&self, id: &str) -> Result<Vec<u8>> {
        let path = self.document_path(id)?;
        let file = fs::File::open(&path).context("failed to open public attachment")?;
        if !file.metadata()?.is_file() {
            bail!("public attachment must be a regular file");
        }
        let mut bytes = Vec::new();
        file.take(8 * 1024 * 1024 + 1).read_to_end(&mut bytes)?;
        if bytes.len() > 8 * 1024 * 1024 {
            bail!("public attachment exceeds 8 MiB preview limit");
        }
        Ok(bytes)
    }

    pub fn load_document(&self, id: &str) -> Result<DocumentSnapshot> {
        let path = self.document_path(id)?;
        let source = read_bounded_text(&path, 16 * 1024 * 1024)?;
        Ok(DocumentSnapshot::loaded(id.to_owned(), source))
    }

    /// Validate the baseline before writing; no title synchronization or clin metadata.
    pub fn save_document(
        &self,
        baseline: &DocumentSnapshot,
        source: &str,
    ) -> Result<DocumentSnapshot> {
        let _guard = self.write_guard()?;
        self.save_document_locked(baseline, source)
    }

    /// Caller holds the native document writer through publication and any rollback.
    pub(crate) fn save_document_locked(
        &self,
        baseline: &DocumentSnapshot,
        source: &str,
    ) -> Result<DocumentSnapshot> {
        self.replace_document_locked(baseline.id(), baseline.source(), source)?;
        Ok(DocumentSnapshot {
            id: baseline.id.clone(),
            source: source.into(),
            existing: true,
            recovery_id: baseline.recovery_id,
        })
    }

    pub(crate) fn replace_document(&self, id: &str, before: &str, source: &str) -> Result<()> {
        let _guard = self.write_guard()?;
        self.replace_document_locked(id, before, source)
    }

    fn replace_document_locked(&self, id: &str, before: &str, source: &str) -> Result<()> {
        if source.len() > 16 * 1024 * 1024 {
            return Err(OperationError::new(
                ErrorCode::InvalidInput,
                "document exceeds 16777216-byte safety limit",
            )
            .into());
        }
        let path = self.document_path(id)?;
        let current = read_bounded_text(&path, 16 * 1024 * 1024)?;
        if current != before {
            return Err(OperationError::new(
                ErrorCode::StaleRevision,
                "document changed on disk; reload before saving",
            )
            .into());
        }
        if current != source {
            if fs::metadata(&path)?.permissions().readonly() {
                return Err(OperationError::new(
                    ErrorCode::PermissionDenied,
                    "document is read-only",
                )
                .into());
            }
            crate::fsutil::atomic_write_preserving_permissions(&path, source.as_bytes())?;
        }
        Ok(())
    }

    pub fn save_properties(
        &self,
        baseline: &DocumentSnapshot,
        changes: &[(String, Option<serde_yaml_ng::Value>)],
    ) -> Result<DocumentSnapshot> {
        let updated = self.properties_source(baseline, changes)?;
        self.save_document(baseline, &updated)
    }

    pub(crate) fn properties_source(
        &self,
        baseline: &DocumentSnapshot,
        changes: &[(String, Option<serde_yaml_ng::Value>)],
    ) -> Result<String> {
        if !Path::new(baseline.id())
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
        {
            return Err(OperationError::new(
                ErrorCode::Unsupported,
                "note properties can only be edited on Markdown files",
            )
            .into());
        }
        let types = self.load_property_types()?;
        for (key, value) in changes {
            if let Some(value) = value {
                types.validate(key, value).map_err(|error| {
                    OperationError::new(ErrorCode::InvalidInput, error.to_string())
                })?;
            }
        }
        crate::frontmatter::properties::edit_properties(baseline.source(), changes)
            .map_err(|error| OperationError::new(ErrorCode::InvalidInput, error.to_string()).into())
    }

    /// Publish a new document without replacing an existing file, even on collision.
    pub fn create_document(&self, id: &str, source: &str) -> Result<DocumentSnapshot> {
        let _guard = self.write_guard()?;
        self.create_document_locked(id, source)
    }

    fn create_document_locked(&self, id: &str, source: &str) -> Result<DocumentSnapshot> {
        if source.len() > 16 * 1024 * 1024 {
            return Err(OperationError::new(
                ErrorCode::InvalidInput,
                "document exceeds 16777216-byte safety limit",
            )
            .into());
        }
        let path = self.document_path(id)?;
        let parent = path.parent().context("document has no parent directory")?;
        fs::create_dir_all(parent).context("failed to create document directory")?;
        crate::fsutil::atomic_create(&path, source.as_bytes())?;
        Ok(DocumentSnapshot {
            id: id.to_owned(),
            source: source.into(),
            existing: true,
            recovery_id: uuid::Uuid::new_v4(),
        })
    }

    pub fn rename_document(&self, id: &str, title: &str) -> Result<String> {
        self.document_path(id)?;
        let ext = Path::new(id)
            .extension()
            .and_then(|e| e.to_str())
            .context("document has no extension")?;
        let stem = self.note_file_stem_from_title(title);
        let target_id = self.unique_note_id(&stem, ext, id);
        if ext.eq_ignore_ascii_case("base") {
            let cancelled = std::sync::atomic::AtomicBool::new(false);
            let plans =
                self.prepare_public_file_paths(&[(id.to_owned(), target_id.clone())], &cancelled)?;
            self.apply_public_file_moves(&plans, &cancelled)?;
        } else {
            let _guard = self.write_guard()?;
            self.relocate_note_locked(id, &target_id, None)?;
        }
        Ok(target_id)
    }

    /// Exact-path relocation for callers that already captured a source baseline.
    pub fn relocate_document_to(
        &self,
        baseline: &DocumentSnapshot,
        destination: &str,
    ) -> Result<DocumentSnapshot> {
        let _guard = self.write_guard()?;
        self.relocate_document_to_locked(baseline, destination)
    }

    fn relocate_document_to_locked(
        &self,
        baseline: &DocumentSnapshot,
        destination: &str,
    ) -> Result<DocumentSnapshot> {
        let current = self.load_document(baseline.id())?;
        current.check_revision(&baseline.revision())?;
        if let Err(error) = self.relocate_note_locked(baseline.id(), destination, None) {
            if !self.document_path(baseline.id())?.try_exists()?
                && self.document_path(destination)?.try_exists()?
            {
                let mut failure = OperationError::new(
                    ErrorCode::PartialCompletion,
                    "Document moved, but metadata or durability cleanup failed; inspect both paths.",
                );
                failure.details = serde_json::json!({"published": true, "path": destination});
                return Err(anyhow::Error::new(failure).context(error));
            }
            return Err(error);
        }
        Ok(baseline.for_destination(destination.to_owned()))
    }

    /// Copy source bytes, permissions, and dependent subnotes to an exact destination.
    pub fn copy_document_to(
        &self,
        baseline: &DocumentSnapshot,
        destination: &str,
    ) -> Result<DocumentSnapshot> {
        let _guard = self.write_guard()?;
        self.copy_document_to_locked(baseline, destination)
    }

    fn copy_document_to_locked(
        &self,
        baseline: &DocumentSnapshot,
        destination: &str,
    ) -> Result<DocumentSnapshot> {
        let current = self.load_document(baseline.id())?;
        current.check_revision(&baseline.revision())?;
        let source = self.document_path(baseline.id())?;
        let target = self.document_path(destination)?;
        if target.try_exists()? {
            return Err(OperationError::new(
                ErrorCode::DestinationExists,
                "Destination already exists.",
            )
            .into());
        }
        let mut db = self.load_subnotes_db()?;
        Self::check_subnotes_writable(&db, baseline.id())?;
        Self::check_subnotes_writable(&db, destination)?;
        if db.contains_key(destination) {
            return Err(OperationError::new(
                ErrorCode::DestinationExists,
                "Destination already has subnotes; records retained.",
            )
            .into());
        }
        fs::create_dir_all(target.parent().context("copy destination has no parent")?)?;
        crate::fsutil::atomic_create_preserving_permissions(
            &target,
            &source,
            baseline.source().as_bytes(),
        )?;
        if let Some(notes) = db.get(baseline.id()).cloned() {
            db.insert(destination.to_owned(), notes);
            if let Err(error) = self.save_subnotes_db(&db) {
                let mut failure = OperationError::new(
                    ErrorCode::PartialCompletion,
                    "Document copied, but subnotes could not be copied; source records retained.",
                );
                failure.details = serde_json::json!({"published": true, "path": destination});
                return Err(anyhow::Error::new(failure).context(error));
            }
        }
        Ok(DocumentSnapshot {
            id: destination.to_owned(),
            source: baseline.source.clone(),
            existing: true,
            recovery_id: uuid::Uuid::new_v4(),
        })
    }

    pub fn duplicate_document(&self, id: &str, folder: &str) -> Result<String> {
        let source = self.document_path(id)?;
        let path = Path::new(id);
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .context("document has no extension")?;
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .context("document has no filename")?;
        let preferred = format!("{stem} (Copy)");
        let initial = Path::new(folder).join(format!("{}.{}", self.new_note_id(), ext));
        let initial = initial.to_str().context("invalid target folder")?;
        // Validate before collision probing, which uses the legacy note-path helper.
        self.document_path(initial)?;
        let target_id = self.unique_note_id(&preferred, ext, initial);
        let target = self.document_path(&target_id)?;
        fs::create_dir_all(target.parent().context("document has no parent")?)?;
        let bytes = fs::read(source).context("failed to read source document")?;
        crate::fsutil::atomic_create_preserving_permissions(
            &target,
            &self.document_path(id)?,
            &bytes,
        )?;
        Ok(target_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault() -> (tempfile::TempDir, Storage) {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage {
            notes_dir: dir.path().to_owned(),
            data_dir: dir.path().to_owned(),
            config_dir: dir.path().to_owned(),
            templates_dir: dir.path().join("templates"),
            skip_dir_patterns: Vec::new(),
            frontmatter_policy: crate::frontmatter::WritePolicy::default(),
        };
        (dir, storage)
    }

    #[test]
    fn open_existing_does_not_initialize_or_migrate_vault() {
        let root = tempfile::tempdir().unwrap();
        let config = crate::config::ClinConfig::default();
        let config_path = root.path().join("config.toml");
        let vault = root.path().join("vault");
        assert!(Storage::open_existing(&config, &vault, &config_path).is_err());
        assert!(!vault.exists());
        fs::create_dir(&vault).unwrap();
        fs::write(vault.join("legacy.pinstar"), "{}").unwrap();
        let storage = Storage::open_existing(&config, &vault, &config_path).unwrap();
        assert_eq!(storage.notes_dir, vault.canonicalize().unwrap());
        assert_eq!(fs::read_dir(&vault).unwrap().count(), 1);
        assert_eq!(
            fs::read_to_string(vault.join("legacy.pinstar")).unwrap(),
            "{}"
        );
        assert!(!config_path.exists());
    }

    #[test]
    fn document_revisions_cover_exact_bytes_and_reject_stale_or_invalid_tokens() {
        let (_dir, storage) = vault();
        let snapshot = storage.create_document("a.md", "abc").unwrap();
        assert_eq!(
            snapshot.revision(),
            "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        snapshot.check_revision(&snapshot.revision()).unwrap();
        let updated = storage.save_document(&snapshot, "abc\r\n").unwrap();
        let error = updated.check_revision(&snapshot.revision()).unwrap_err();
        assert_eq!(
            error.downcast_ref::<OperationError>().unwrap().code,
            ErrorCode::StaleRevision
        );
        let error = snapshot.check_revision("arbitrary").unwrap_err();
        assert_eq!(
            error.downcast_ref::<OperationError>().unwrap().code,
            ErrorCode::InvalidInput
        );
        let error = storage.save_document(&snapshot, "lost update").unwrap_err();
        assert_eq!(
            error.downcast_ref::<OperationError>().unwrap().code,
            ErrorCode::StaleRevision
        );
    }

    #[test]
    fn invalid_trash_targets_never_resolve_to_the_invalid_fallback() {
        let (dir, storage) = vault();
        fs::write(dir.path().join("invalid"), "retain me").unwrap();
        for id in ["../outside.md", ".clin/private.md", "", "/absolute.md"] {
            assert!(storage.trash_note(id).is_err());
            assert_eq!(
                fs::read_to_string(dir.path().join("invalid")).unwrap(),
                "retain me"
            );
        }
    }

    #[test]
    fn saved_data_writer_excludes_other_writes_and_recovery_but_allows_idle_draft_workers() {
        let (dir, storage) = vault();
        assert!(!storage.pending_document_recovery().unwrap());
        assert!(!dir.path().join(".clin").exists());
        let active_worker = storage.recovery_guard(false).unwrap();
        assert!(storage.recover_documents_explicit().is_err());
        let lease = storage.saved_data_writer().unwrap();
        assert!(storage.write_guard().is_err());
        assert!(storage.recovery_guard(true).is_err());
        drop(active_worker);
        drop(lease);
        let snapshot = storage.create_document("a.md", "original").unwrap();
        storage
            .write_document_draft(&snapshot, "recover me")
            .unwrap();
        assert!(storage.pending_document_recovery().unwrap());
        let error = storage.saved_data_writer().err().unwrap();
        assert_eq!(
            error.downcast_ref::<OperationError>().unwrap().code,
            ErrorCode::RecoveryRequired
        );
        assert_eq!(storage.load_document("a.md").unwrap().source(), "original");
        assert_eq!(
            storage.recover_documents_explicit().unwrap(),
            Vec::<String>::new()
        );
        assert!(!storage.pending_document_recovery().unwrap());
        assert_eq!(
            storage.load_document("a.md").unwrap().source(),
            "recover me"
        );
    }

    #[test]
    fn exact_relocation_and_copy_preserve_bytes_subnotes_and_reject_collisions() {
        let (_dir, mut storage) = vault();
        let source = storage
            .create_document("a.md", "---\n# keep\nname: 'verbatim'\n---\nbody\r\n")
            .unwrap();
        let notes = vec![super::super::SubNote {
            id: "stable".into(),
            title: "Child".into(),
            content: "Content".into(),
            updated_at: 1,
        }];
        storage.set_subnotes("a.md", &notes).unwrap();
        let copied = storage.copy_document_to(&source, "folder/copy.md").unwrap();
        assert_eq!(copied.source(), source.source());
        assert_eq!(storage.get_subnotes(copied.id()).unwrap(), notes);
        assert_eq!(storage.get_subnotes(source.id()).unwrap(), notes);
        assert!(storage.copy_document_to(&source, copied.id()).is_err());
        assert!(storage.relocate_document_to(&source, copied.id()).is_err());
        let moved = storage
            .relocate_document_to(&source, "folder/moved.md")
            .unwrap();
        assert_eq!(moved.source(), source.source());
        assert_eq!(storage.get_subnotes(moved.id()).unwrap(), notes);
        assert_eq!(
            storage.get_subnotes("a.md").unwrap(),
            Vec::<super::super::SubNote>::new()
        );
        assert!(storage.load_document("a.md").is_err());
        let stale = storage.save_document(&copied, "newer").unwrap();
        assert!(storage.copy_document_to(&copied, "stale.md").is_err());
        assert!(storage.relocate_document_to(&copied, "stale.md").is_err());
        assert_eq!(
            storage.load_document(copied.id()).unwrap().source(),
            stale.source()
        );
    }

    #[test]
    fn raw_document_lifecycle_preserves_bytes_and_extension() {
        let (dir, mut storage) = vault();
        let original = "# Keep comment\r\nviews:\r\n  - type: table\r\n    name: 'A'\r\n    pluginKey: {x: 1}\r\n";
        let snapshot = storage.create_document("data.base", original).unwrap();
        storage.save_document(&snapshot, original).unwrap();
        assert!(storage.create_document("data.base", "overwrite").is_err());
        let copy = storage.duplicate_note("data.base", "copies").unwrap();
        assert!(copy.ends_with(".base"));
        assert_eq!(fs::read_to_string(dir.path().join(copy)).unwrap(), original);
        let renamed = storage.rename_note("data.base", "Renamed").unwrap();
        assert_eq!(renamed, "Renamed.base");
        assert_eq!(
            fs::read_to_string(dir.path().join(renamed)).unwrap(),
            original
        );
        assert!(!dir.path().join("data.base").exists());
    }

    #[test]
    fn plaintext_files_in_clin_named_directories_are_allowed() {
        let (_dir, storage) = vault();
        let snapshot = storage
            .create_document("public.clin/new.base", "views: []\n")
            .unwrap();
        assert_eq!(
            storage.load_document(snapshot.id()).unwrap().source(),
            "views: []\n"
        );
    }

    #[test]
    fn stale_save_and_note_operations_cannot_overwrite_base() {
        let (dir, mut storage) = vault();
        let snapshot = storage.create_document("a.base", "views: []\n").unwrap();
        fs::write(dir.path().join("a.base"), "# external\nviews: []\n").unwrap();
        assert!(
            storage
                .save_document(&snapshot, "views: [{type: table}]\n")
                .is_err()
        );
        assert!(storage.load_note("a.base").is_err());
        let note = super::super::Note {
            baseline: None,
            title: "Wrong".into(),
            content: "bad".into(),
            tags: Vec::new(),
            updated_at: 1,
        };
        assert!(storage.save_note("a.base", &note).is_err());
        assert!(storage.toggle_pin("a.base").is_err());
        assert_eq!(
            fs::read_to_string(dir.path().join("a.base")).unwrap(),
            "# external\nviews: []\n"
        );
        assert!(!dir.path().join("Wrong.md").exists());
    }

    #[test]
    fn property_edits_do_not_rename_or_inject_clin_fields() {
        use serde_yaml_ng::Value;
        let (dir, storage) = vault();
        let original = "---\n# Keep\ntitle: 123\nother: 'exact'\n---\nBody\n";
        let snapshot = storage.create_document("original.md", original).unwrap();
        let updated = storage
            .save_properties(
                &snapshot,
                &[("title".into(), Some(Value::String("Different".into())))],
            )
            .unwrap();
        assert_eq!(updated.id(), "original.md");
        assert!(updated.source().contains("# Keep\n"));
        assert!(updated.source().contains("other: 'exact'\n---\nBody\n"));
        assert!(!updated.source().contains("updated_at:"));
        assert!(!dir.path().join("Different.md").exists());
        assert!(
            storage
                .save_properties(&snapshot, &[("title".into(), Some(Value::Null))])
                .is_err()
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("original.md")).unwrap(),
            updated.source()
        );
        let base = storage.create_document("view.base", "views: []\n").unwrap();
        assert!(
            storage
                .save_properties(&base, &[("title".into(), Some(Value::Null))])
                .is_err()
        );
    }

    #[test]
    fn invalid_declared_type_is_rejected_before_property_write() {
        let (dir, storage) = vault();
        fs::create_dir(dir.path().join(".obsidian")).unwrap();
        fs::write(
            dir.path().join(".obsidian/types.json"),
            r#"{"types":{"done":"checkbox"}}"#,
        )
        .unwrap();
        let snapshot = storage
            .create_document("a.md", "---\ndone: false\n---\nBody")
            .unwrap();
        assert!(
            storage
                .save_properties(
                    &snapshot,
                    &[(
                        "done".into(),
                        Some(serde_yaml_ng::Value::String("true".into()))
                    )]
                )
                .is_err()
        );
        assert_eq!(
            storage.load_document("a.md").unwrap().source(),
            snapshot.source()
        );
        assert!(
            storage
                .save_properties(
                    &snapshot,
                    &[("done".into(), Some(serde_yaml_ng::Value::Bool(true)))]
                )
                .is_ok()
        );
    }

    #[test]
    fn text_reads_are_bounded_and_invalid_utf8_is_rejected() {
        let (dir, storage) = vault();
        fs::write(dir.path().join("large.md"), b"abcdef").unwrap();
        assert!(read_bounded_text(&dir.path().join("large.md"), 5).is_err());
        assert_eq!(
            read_bounded_text(&dir.path().join("large.md"), 6).unwrap(),
            "abcdef"
        );
        fs::write(dir.path().join("bad.md"), [0xff]).unwrap();
        assert!(storage.load_document("bad.md").is_err());
    }

    #[test]
    fn private_and_outside_paths_are_rejected() {
        let (_dir, storage) = vault();
        for id in [
            "",
            ".",
            "../outside.md",
            "/outside.md",
            ".clin/subnotes.bin",
            ".obsidian/types.json",
            "secret.clin",
            "secret.CLIN",
        ] {
            assert!(storage.document_path(id).is_err(), "{id}");
        }
        assert!(storage.create_document("../outside.base", "").is_err());
        assert!(
            storage
                .duplicate_document("anything.base", "../outside")
                .is_err()
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_cannot_expose_private_or_external_data() {
        use std::os::unix::fs::symlink;
        let (dir, storage) = vault();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("outside.md"), "private").unwrap();
        fs::create_dir(dir.path().join(".clin")).unwrap();
        fs::write(dir.path().join(".clin/hidden.md"), "private").unwrap();
        fs::write(dir.path().join("secret.clin"), "ciphertext").unwrap();
        symlink(outside.path(), dir.path().join("escape")).unwrap();
        symlink(dir.path().join(".clin"), dir.path().join("hidden")).unwrap();
        symlink(dir.path().join("secret.clin"), dir.path().join("alias.md")).unwrap();
        for id in [
            "escape/outside.md",
            "escape/new.base",
            "hidden/hidden.md",
            "hidden/new.base",
            "alias.md",
        ] {
            assert!(storage.document_path(id).is_err(), "{id}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn destructive_operations_reject_public_aliases_instead_of_deleting_the_target() {
        use std::os::unix::fs::symlink;
        let (dir, storage) = vault();
        storage.create_document("original.md", "retain me").unwrap();
        symlink("original.md", dir.path().join("alias.md")).unwrap();
        let snapshot = storage.load_document("alias.md").unwrap();
        assert!(storage.trash_note("alias.md").is_err());
        assert!(
            storage
                .relocate_document_to(&snapshot, "renamed.md")
                .is_err()
        );
        assert_eq!(
            storage.load_document("original.md").unwrap().source(),
            "retain me"
        );
        assert!(dir.path().join("alias.md").is_symlink());
    }

    #[cfg(unix)]
    #[test]
    fn saves_keep_permissions_and_reject_readonly_documents() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, storage) = vault();
        let snapshot = storage.create_document("a.base", "views: []\n").unwrap();
        let path = dir.path().join("a.base");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        let snapshot = storage
            .save_document(&snapshot, "# edit\nviews: []\n")
            .unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o640
        );
        fs::set_permissions(&path, fs::Permissions::from_mode(0o440)).unwrap();
        assert!(storage.save_document(&snapshot, "views: []\n").is_err());
    }
}
