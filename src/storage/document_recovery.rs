//! Private plaintext recovery for guarded documents. Legacy encrypted records stay untouched.

use super::{
    Storage,
    documents::{DocumentChange, DocumentSnapshot},
    write_guard::CoordinationGuard,
};
use crate::operation::{ErrorCode, OperationError};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

pub(crate) const MAX_DOCUMENT_TRANSACTION_BYTES: usize = 32 * 1024 * 1024;
const MAX_BYTES: usize = 40 * 1024 * 1024;
#[derive(Serialize, Deserialize)]
enum Record<T> {
    Pending(Vec<T>),
    Committed(Vec<T>),
    Draft(T),
    NewDraft((String, String)),
    Moves {
        entries: Vec<super::public_moves::FileMove>,
        committed: bool,
    },
    Editor(EditorRecovery),
}
/// Editor input is deliberately never replayed into a canonical document.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct EditorRecovery {
    pub id: String,
    pub before: Option<String>,
    pub title: String,
    pub loaded_title: String,
    pub yaml: String,
    pub body: String,
    pub input: Option<(String, String, bool, Option<String>)>,
}
type Entry = (String, String, String);
pub(crate) struct DocumentTransaction {
    path: PathBuf,
    _lease: CoordinationGuard,
}

fn sync_directory(path: &Path) -> Result<()> {
    #[cfg(unix)]
    fs::File::open(path)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}
impl Storage {
    pub fn pending_document_recovery(&self) -> Result<bool> {
        Ok(!self.document_recovery_records()?.is_empty())
    }

    pub fn document_recovery_records(&self) -> Result<Vec<PathBuf>> {
        let mut records = Vec::new();
        let directory = self.document_recovery_dir(false)?;
        if directory.try_exists()? {
            for entry in fs::read_dir(directory)? {
                records.push(entry?.path());
            }
        }
        for name in ["editor_draft.bin", "document-recovery"] {
            let path = self.data_dir.join(".clin").join(name);
            if path.try_exists()? {
                records.push(path);
            }
        }
        records.sort();
        Ok(records)
    }

    fn document_recovery_dir(&self, create: bool) -> Result<PathBuf> {
        let root = self.data_dir.canonicalize()?;
        let mut directory = root;
        for part in [".clin", "document-recovery-v2"] {
            directory.push(part);
            match fs::symlink_metadata(&directory) {
                Ok(metadata) => {
                    if metadata.file_type().is_symlink() || !metadata.is_dir() {
                        bail!("document recovery directory is not a private real directory");
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    if !create {
                        return Ok(directory);
                    }
                    fs::create_dir(&directory)?;
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        fs::set_permissions(&directory, fs::Permissions::from_mode(0o700))?;
                    }
                    sync_directory(
                        directory
                            .parent()
                            .context("recovery directory has no parent")?,
                    )?;
                }
                Err(error) => return Err(error.into()),
            }
            #[cfg(unix)]
            if create {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&directory, fs::Permissions::from_mode(0o700))?;
            }
        }
        Ok(directory)
    }
    fn write_document_record<T: Serialize>(&self, path: &Path, record: &Record<T>) -> Result<()> {
        let bytes = bincode::serde::encode_to_vec((2u8, record), bincode::config::standard())?;
        if bytes.len() > MAX_BYTES {
            bail!("document recovery record exceeds safety limit");
        }
        crate::fsutil::atomic_write_with_mode(path, &bytes, 0o600)?;
        sync_directory(path.parent().context("recovery record has no directory")?)
    }
    fn remove_document_record(&self, path: &Path) -> Result<()> {
        match fs::remove_file(path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        sync_directory(path.parent().context("recovery record has no directory")?)
    }
    pub(crate) fn begin_document_transaction(
        &self,
        plans: &[(DocumentSnapshot, String)],
    ) -> Result<DocumentTransaction> {
        let lease = self.recovery_guard(false)?;
        let entries = plans
            .iter()
            .map(|(snapshot, after)| {
                self.document_path(snapshot.id())?;
                Ok((snapshot.id(), snapshot.source(), after.as_str()))
            })
            .collect::<Result<Vec<_>>>()?;
        let path = self
            .document_recovery_dir(true)?
            .join(format!("{}.bin", uuid::Uuid::new_v4()));
        self.write_document_record(&path, &Record::Pending(entries))?;
        Ok(DocumentTransaction {
            path,
            _lease: lease,
        })
    }
    pub(crate) fn begin_public_move_transaction(
        &self,
        entries: &[super::public_moves::FileMove],
    ) -> Result<DocumentTransaction> {
        let lease = self.recovery_guard(false)?;
        let path = self
            .document_recovery_dir(true)?
            .join(format!("{}.bin", uuid::Uuid::new_v4()));
        self.write_document_record(
            &path,
            &Record::<Entry>::Moves {
                entries: entries.to_vec(),
                committed: false,
            },
        )?;
        Ok(DocumentTransaction {
            path,
            _lease: lease,
        })
    }
    pub(crate) fn commit_public_move_transaction(
        &self,
        journal: &DocumentTransaction,
        entries: &[super::public_moves::FileMove],
    ) -> Result<()> {
        self.write_document_record(
            &journal.path,
            &Record::<Entry>::Moves {
                entries: entries.to_vec(),
                committed: true,
            },
        )
    }
    pub(crate) fn finish_document_transaction(
        &self,
        journal: &DocumentTransaction,
        entries: Vec<(&str, &str, &str)>,
    ) -> Result<()> {
        // Retain prior bytes in the durable marker too, including failed cleanup/rollback paths.
        self.write_document_record(&journal.path, &Record::Committed(entries))?;
        self.remove_document_record(&journal.path)
    }
    pub(crate) fn abort_document_transaction(&self, journal: DocumentTransaction) -> Result<()> {
        self.remove_document_record(&journal.path)
    }
    /// Applies guarded edits under the caller's write guard, journaling them and rolling back on failure.
    pub(crate) fn apply_document_changes(
        &self,
        plans: Vec<(DocumentSnapshot, String)>,
        cancelled: &AtomicBool,
    ) -> Result<Vec<DocumentChange>> {
        let bytes: usize = plans
            .iter()
            .map(|(baseline, source)| baseline.source().len() + source.len())
            .sum();
        if bytes > MAX_DOCUMENT_TRANSACTION_BYTES {
            bail!("document edits exceed the 32 MiB transaction limit; original files retained");
        }
        // Preflight every target. Each actual write rechecks baseline and uses permission-preserving atomic replacement.
        for (baseline, _) in &plans {
            if self.load_document(baseline.id())?.source() != baseline.source() {
                bail!(OperationError::new(
                    ErrorCode::StaleRevision,
                    format!(
                        "{}: document changed on disk; reload before saving",
                        baseline.id()
                    )
                ));
            }
            if std::fs::metadata(self.document_path(baseline.id())?)?
                .permissions()
                .readonly()
            {
                bail!(OperationError::new(
                    ErrorCode::PermissionDenied,
                    format!("{}: document is read-only", baseline.id())
                ));
            }
        }
        if cancelled.load(Ordering::Relaxed) {
            bail!(OperationError::new(
                ErrorCode::Interrupted,
                "document edits cancelled"
            ));
        }
        let journal = self.begin_document_transaction(&plans)?;
        let mut changes = Vec::new();
        for (before, source) in plans {
            let result = if cancelled.load(Ordering::Relaxed) {
                Err(OperationError::new(ErrorCode::Interrupted, "document edits cancelled").into())
            } else {
                self.save_document_locked(&before, &source)
            };
            match result {
                Ok(after) => {
                    if before.source() != after.source() {
                        changes.push(DocumentChange { before, after });
                    }
                }
                Err(error) => {
                    let mut retain = true;
                    if let Ok(after) = self.load_document(before.id()) {
                        retain = after.source() != before.source() && after.source() != source;
                        if after.source() == source && before.source() != source {
                            changes.push(DocumentChange { before, after });
                        }
                    }
                    return self.abort_document_changes(changes, journal, error, retain);
                }
            }
        }
        if cancelled.load(Ordering::Relaxed) {
            return self.abort_document_changes(
                changes,
                journal,
                OperationError::new(ErrorCode::Interrupted, "document edits cancelled").into(),
                false,
            );
        }
        let entries = changes
            .iter()
            .map(|change| {
                (
                    change.before.id(),
                    change.before.source(),
                    change.after.source(),
                )
            })
            .collect();
        if let Err(error) = self.finish_document_transaction(&journal, entries) {
            return self.abort_document_changes(changes, journal, error, false);
        }
        Ok(changes)
    }

    fn abort_document_changes(
        &self,
        changes: Vec<DocumentChange>,
        journal: DocumentTransaction,
        error: anyhow::Error,
        retain: bool,
    ) -> Result<Vec<DocumentChange>> {
        let mut failures = Vec::new();
        for change in changes.iter().rev() {
            if let Err(rollback) = self.save_document_locked(&change.after, change.before.source())
            {
                failures.push(format!("{}: {rollback:#}", change.before.id()));
            }
        }
        let cleanup = if retain || !failures.is_empty() {
            Ok(())
        } else {
            self.abort_document_transaction(journal)
        };
        if retain || !failures.is_empty() || cleanup.is_err() {
            let mut failure = OperationError::new(
                ErrorCode::PartialCompletion,
                format!(
                    "{error:#}; private plaintext recovery record retained; inspect affected files: {}",
                    failures.join("; ")
                ),
            );
            failure.details = serde_json::json!({"published": !failures.is_empty(),
                "recovery_required": true, "rollback_failures": failures,
                "cleanup_failure": cleanup.err().map(|error| format!("{error:#}")),
                "paths": changes.iter().map(|change| change.after.id()).collect::<Vec<_>>()});
            return Err(anyhow::Error::new(failure).context(error));
        }
        if crate::operation::error_code(&error) == ErrorCode::PartialCompletion {
            let mut failure = OperationError::new(
                ErrorCode::PartialCompletion,
                "Property transaction aborted; completed writes rolled back",
            );
            failure.details = serde_json::json!({"published": false, "rolled_back": true});
            return Err(anyhow::Error::new(failure).context(error));
        }
        Err(error.context("document transaction aborted; completed writes rolled back"))
    }

    pub fn write_document_draft(&self, baseline: &DocumentSnapshot, source: &str) -> Result<()> {
        self.document_path(baseline.id())?;
        let path = self
            .document_recovery_dir(true)?
            .join(format!("draft-{}.bin", baseline.recovery_id()));
        if baseline.exists() {
            self.write_document_record(
                &path,
                &Record::Draft((baseline.id(), baseline.source(), source)),
            )
        } else {
            self.write_document_record::<Entry>(
                &path,
                &Record::NewDraft((baseline.id().to_owned(), source.to_owned())),
            )
        }
    }
    fn read_document_record(&self, path: &Path) -> Result<Record<Entry>> {
        let metadata = fs::symlink_metadata(path)?;
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            bail!("recovery record is not a real file");
        }
        let mut bytes = Vec::new();
        fs::File::open(path)?
            .take((MAX_BYTES + 1) as u64)
            .read_to_end(&mut bytes)?;
        if bytes.len() > MAX_BYTES || bytes.is_empty() {
            bail!("invalid recovery record size");
        }
        let ((version, record), used) = bincode::serde::decode_from_slice::<(u8, Record<Entry>), _>(
            &bytes,
            bincode::config::standard().with_limit::<MAX_BYTES>(),
        )?;
        if version != 2 || used != bytes.len() {
            bail!("unsupported document recovery record");
        }
        Ok(record)
    }
    pub(crate) fn write_editor_draft(
        &self,
        baseline: &DocumentSnapshot,
        editor: &EditorRecovery,
    ) -> Result<()> {
        self.document_path(&editor.id)?;
        let path = self
            .document_recovery_dir(true)?
            .join(format!("draft-{}.bin", baseline.recovery_id()));
        self.write_document_record::<Entry>(&path, &Record::Editor(editor.clone()))
    }
    pub(crate) fn editor_drafts(&self) -> Result<Vec<(DocumentSnapshot, EditorRecovery)>> {
        let _lease = match self.recovery_guard(true) {
            Ok(lease) => lease,
            Err(error) if recovery_busy(&error) => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let directory = self.document_recovery_dir(false)?;
        if !directory.exists() {
            return Ok(Vec::new());
        }
        let mut paths = fs::read_dir(directory)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<std::io::Result<Vec<_>>>()?;
        paths.sort_by_key(|path| {
            fs::metadata(path)
                .and_then(|metadata| metadata.modified())
                .ok()
        });
        let mut drafts = Vec::new();
        for path in paths {
            if let Ok(Record::Editor(editor)) = self.read_document_record(&path) {
                self.document_path(&editor.id)?;
                let extension = Path::new(&editor.id)
                    .extension()
                    .and_then(|ext| ext.to_str());
                if !(matches!(extension, Some("md" | "txt"))
                    || (editor.before.is_none() && extension.is_none()))
                {
                    continue;
                }
                let Some(identity) = path
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                    .and_then(|name| name.strip_prefix("draft-"))
                    .and_then(|name| uuid::Uuid::parse_str(name).ok())
                else {
                    continue;
                };
                let baseline = DocumentSnapshot::from_recovery(
                    editor.id.clone(),
                    editor.before.clone(),
                    identity,
                );
                drafts.push((baseline, editor));
            }
        }
        Ok(drafts)
    }
    pub fn clear_document_draft(&self, baseline: &DocumentSnapshot) -> Result<()> {
        let directory = self.document_recovery_dir(false)?;
        if directory.exists() {
            self.remove_document_record(
                &directory.join(format!("draft-{}.bin", baseline.recovery_id())),
            )?;
        }
        Ok(())
    }
    /// Startup storage recovery, before catalogs/queries. Conflicts and corrupt records remain for inspection.
    pub fn recover_documents(&self) -> Result<Vec<String>> {
        let _lease = match self.recovery_guard(true) {
            Ok(lease) => lease,
            Err(error) if recovery_busy(&error) => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        self.recover_documents_locked()
    }

    /// Unlike TUI startup, an explicit recovery command reports a busy lease.
    pub fn recover_documents_explicit(&self) -> Result<Vec<String>> {
        let _lease = self.recovery_guard(true)?;
        self.recover_documents_locked()
    }

    fn recover_documents_locked(&self) -> Result<Vec<String>> {
        let directory = self.document_recovery_dir(false)?;
        if !directory.exists() {
            return Ok(Vec::new());
        }
        let mut warnings = Vec::new();
        let mut paths = fs::read_dir(&directory)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<std::io::Result<Vec<_>>>()?;
        paths.sort();
        for path in paths {
            let result = (|| {
                let record = self.read_document_record(&path)?;
                match record {
                    Record::Editor(_) => return Ok(()),
                    Record::Moves { entries, committed } => {
                        let _guard = self.write_guard()?;
                        self.recover_public_moves(&entries, committed)?;
                    }
                    Record::Committed(entries) => {
                        let mut rollback = false;
                        for (id, before, after) in &entries {
                            let current = self.load_document(id)?;
                            if before != after && current.source() == before {
                                rollback = true;
                            } else if current.source() != after {
                                bail!(
                                    "{id}: committed recovery record conflicts with external changes; record retained"
                                );
                            }
                        }
                        if rollback {
                            for (id, before, after) in entries {
                                let current = self.load_document(&id)?;
                                if current.source() == after {
                                    self.save_document(&current, &before)?;
                                }
                            }
                        }
                    }
                    Record::Pending(entries) => {
                        for (id, before, after) in entries {
                            let current = self.load_document(&id)?;
                            if current.source() == after {
                                self.save_document(&current, &before)?;
                            } else if current.source() != before {
                                bail!(
                                    "{id}: recovery conflicts with external changes; original record retained"
                                );
                            }
                        }
                    }
                    Record::NewDraft((id, after)) => {
                        let path = self.document_path(&id)?;
                        if !path.exists() {
                            self.create_document(&id, &after)?;
                        } else if self.load_document(&id)?.source() != after {
                            bail!(
                                "{id}: new-note recovery conflicts with existing file; draft retained"
                            );
                        }
                    }
                    Record::Draft((id, before, after)) => {
                        let current = self.load_document(&id)?;
                        if current.source() == before {
                            self.save_document(&current, &after)?;
                        } else if current.source() != after {
                            bail!("{id}: draft conflicts with external changes; draft retained");
                        }
                    }
                }
                self.remove_document_record(&path)
            })();
            if let Err(error) = result {
                warnings.push(format!(
                    "Document recovery retained {}: {error:#}",
                    path.display()
                ));
            }
        }
        Ok(warnings)
    }
}

fn recovery_busy(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<std::fs::TryLockError>()
        .is_some_and(|error| matches!(error, std::fs::TryLockError::WouldBlock))
}
#[cfg(test)]
mod tests {
    use super::*;
    fn vault() -> (tempfile::TempDir, Storage) {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage {
            data_dir: dir.path().into(),
            config_dir: dir.path().into(),
            notes_dir: dir.path().into(),
            templates_dir: dir.path().join("templates"),
            skip_dir_patterns: Vec::new(),
            frontmatter_policy: crate::frontmatter::WritePolicy::default(),
        };
        (dir, storage)
    }
    #[test]
    fn rollback_reports_publication_truthfully_and_preserves_external_conflicts() -> Result<()> {
        for conflict in [false, true] {
            let (vault, storage) = vault();
            std::fs::write(vault.path().join("a.md"), "original")?;
            let before = storage.load_document("a.md")?;
            let _guard = storage.write_guard()?;
            let journal =
                storage.begin_document_transaction(&[(before.clone(), "updated".into())])?;
            let after = storage.save_document_locked(&before, "updated")?;
            if conflict {
                std::fs::write(vault.path().join("a.md"), "external")?;
            }
            let mut error =
                OperationError::new(ErrorCode::PartialCompletion, "directory sync failed");
            error.details = serde_json::json!({"published": true});
            let error = storage
                .abort_document_changes(
                    vec![DocumentChange { before, after }],
                    journal,
                    error.into(),
                    false,
                )
                .unwrap_err();
            let failure = error.downcast_ref::<OperationError>().unwrap();
            assert_eq!(failure.code, ErrorCode::PartialCompletion);
            assert_eq!(failure.details["published"], conflict);
            assert_eq!(storage.pending_document_recovery()?, conflict);
            assert_eq!(
                storage.load_document("a.md")?.source(),
                if conflict { "external" } else { "original" }
            );
        }
        Ok(())
    }

    #[test]
    fn interrupted_bulk_recovers_exact_public_bytes_from_private_record() {
        let (dir, storage) = vault();
        let a = storage.create_document("a.md", "original a").unwrap();
        let b = storage.create_document("b.md", "original b").unwrap();
        let journal = storage
            .begin_document_transaction(&[
                (a.clone(), "edited a".into()),
                (b.clone(), "edited b".into()),
            ])
            .unwrap();
        let journal_path = journal.path.clone();
        let bytes = fs::read(&journal.path).unwrap();
        assert!(bytes.windows(10).any(|window| window == b"original a"));
        storage.save_document(&a, "edited a").unwrap();
        assert_eq!(storage.recover_documents().unwrap(), Vec::<String>::new());
        assert_eq!(storage.load_document("a.md").unwrap().source(), "edited a");
        drop(journal);
        assert_eq!(storage.recover_documents().unwrap(), Vec::<String>::new());
        assert_eq!(
            storage.load_document("a.md").unwrap().source(),
            "original a"
        );
        assert_eq!(
            storage.load_document("b.md").unwrap().source(),
            "original b"
        );
        assert!(!journal_path.exists());
        assert!(dir.path().join(".clin/document-recovery-v2").exists());
    }
    #[test]
    fn committed_records_never_rollback_and_draft_conflicts_are_retained() {
        let (_dir, storage) = vault();
        let a = storage.create_document("a.md", "original").unwrap();
        let journal = storage
            .begin_document_transaction(&[(a.clone(), "edited".into())])
            .unwrap();
        let after = storage.save_document(&a, "edited").unwrap();
        storage
            .write_document_record(
                &journal.path,
                &Record::Committed(vec![("a.md", "original", "edited")]),
            )
            .unwrap();
        drop(journal);
        assert_eq!(storage.recover_documents().unwrap(), Vec::<String>::new());
        assert_eq!(storage.load_document("a.md").unwrap().source(), "edited");
        storage.write_document_draft(&after, "draft").unwrap();
        storage.save_document(&after, "external").unwrap();
        assert_eq!(storage.recover_documents().unwrap().len(), 1);
        assert_eq!(storage.load_document("a.md").unwrap().source(), "external");
        assert!(
            storage
                .document_recovery_dir(false)
                .unwrap()
                .join(format!("draft-{}.bin", after.recovery_id()))
                .exists()
        );
    }
    #[test]
    fn draft_sessions_never_overwrite_each_other_and_cleanup_is_scoped() {
        let (_dir, storage) = vault();
        let a = storage.create_document("a.md", "original a").unwrap();
        let b = storage.create_document("b.md", "original b").unwrap();
        storage.write_document_draft(&a, "draft a").unwrap();
        storage.write_document_draft(&b, "draft b").unwrap();
        let saved_b = storage.save_document(&b, "saved b").unwrap();
        storage.clear_document_draft(&saved_b).unwrap();
        assert_eq!(storage.recover_documents().unwrap(), Vec::<String>::new());
        assert_eq!(storage.load_document("a.md").unwrap().source(), "draft a");
        assert_eq!(storage.load_document("b.md").unwrap().source(), "saved b");
    }
    #[test]
    fn draft_recovery_never_injects_clin_fields_or_reads_encrypted_note_paths() {
        let (_dir, storage) = vault();
        let source = storage.create_document("note.md", "Body").unwrap();
        storage
            .write_document_draft(&source, "---\nscore: 2\n---\nBody\n")
            .unwrap();
        assert_eq!(storage.recover_documents().unwrap(), Vec::<String>::new());
        assert!(
            !storage
                .load_document("note.md")
                .unwrap()
                .source()
                .contains("updated_at")
        );
        let path = storage
            .document_recovery_dir(true)
            .unwrap()
            .join("forged.bin");
        storage
            .write_document_record(
                &path,
                &Record::Draft(("secret.clin", "ciphertext", "changed")),
            )
            .unwrap();
        assert_eq!(storage.recover_documents().unwrap().len(), 1);
        assert!(path.exists());
    }
}
