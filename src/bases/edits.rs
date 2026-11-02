//! Guarded property transactions and bounded session undo. No note serialization or decryption.

use crate::operation::{ErrorCode, OperationError};
use crate::{
    frontmatter::properties::{PropertyDocument, edit_properties, parse_mapping},
    storage::{
        Storage,
        documents::DocumentSnapshot,
        metadata::{PropertyTypes, VaultMetadata},
    },
};
use anyhow::{Context, Result, bail};
use serde_yaml_ng::Value;
use std::sync::atomic::{AtomicBool, Ordering};

pub const MAX_HISTORY_BYTES: usize = 32 * 1024 * 1024;
#[derive(Clone, Debug)]
pub struct Change {
    pub before: DocumentSnapshot,
    pub after: DocumentSnapshot,
}
#[derive(Clone, Debug)]
pub struct Transaction {
    pub changes: Vec<Change>,
    pub moves: Vec<crate::storage::public_moves::FileMove>,
}
impl Transaction {
    pub fn bytes(&self) -> usize {
        self.changes
            .iter()
            .map(|change| change.before.source().len() + change.after.source().len())
            .sum::<usize>()
            + self
                .moves
                .iter()
                .map(crate::storage::public_moves::FileMove::history_bytes)
                .sum::<usize>()
    }
    pub fn replay(&self, storage: &Storage, forward: bool, cancelled: &AtomicBool) -> Result<()> {
        if !self.moves.is_empty() {
            if !self.changes.is_empty() {
                bail!("mixed public move/property history is invalid");
            }
            let plans: Vec<_> = self
                .moves
                .iter()
                .map(|plan| {
                    if forward {
                        plan.clone()
                    } else {
                        plan.reversed()
                    }
                })
                .collect();
            return storage.apply_public_file_moves(&plans, cancelled);
        }
        let plans = self
            .changes
            .iter()
            .map(|change| {
                if forward {
                    (change.before.clone(), change.after.source().to_owned())
                } else {
                    (change.after.clone(), change.before.source().to_owned())
                }
            })
            .collect();
        apply(storage, plans, cancelled).map(|_| ())
    }
}

pub fn property_key(column: &str) -> Result<&str> {
    if column.starts_with("file.") || column.starts_with("formula.") {
        bail!("file metadata and formulas are read-only");
    }
    let key = column.strip_prefix("note.").unwrap_or(column);
    if key.is_empty() || key.chars().any(char::is_control) {
        bail!("invalid note property name");
    }
    Ok(key)
}

pub fn parse_input(
    types: &PropertyTypes,
    key: &str,
    source: &str,
    current: Option<&Value>,
) -> Result<Value> {
    let text = matches!(types.declared_type(key), Some("text" | "date" | "datetime"))
        || (types.declared_type(key).is_none() && current.is_some_and(Value::is_string));
    let value = if text {
        Value::String(source.to_owned())
    } else {
        let mapping = parse_mapping(&format!("value: {source}"))?;
        if mapping.len() != 1 {
            bail!("cell input must contain one YAML value");
        }
        mapping
            .get(Value::String("value".into()))
            .cloned()
            .context("cell input requires a value")?
    };
    types.validate(key, &value)?;
    Ok(value)
}

/// Called when edit starts, not when it finishes: prompt input cannot silently refresh its baseline.
pub fn prepare(
    storage: &Storage,
    metadata: &VaultMetadata,
    ids: &[String],
    cancelled: &AtomicBool,
) -> Result<Vec<DocumentSnapshot>> {
    let mut snapshots = Vec::with_capacity(ids.len());
    let mut bytes = 0usize;
    for id in ids {
        if cancelled.load(Ordering::Relaxed) {
            bail!(OperationError::new(
                ErrorCode::Interrupted,
                "property edit cancelled"
            ));
        }
        let file = metadata
            .file(id)
            .context("edit target is absent from public metadata")?;
        if file.extension != "md" {
            bail!("{id}: only Markdown note properties are editable");
        }
        let snapshot = storage.load_document(id)?;
        if &PropertyDocument::parse(snapshot.source())?.properties != file.properties()? {
            bail!("{id}: properties changed; refresh Bases before editing");
        }
        bytes = bytes
            .checked_add(snapshot.source().len() * 2)
            .context("edit size overflow")?;
        if bytes > MAX_HISTORY_BYTES {
            bail!("bulk edit exceeds 32 MiB undo budget; select a smaller batch");
        }
        snapshots.push(snapshot);
    }
    if snapshots.is_empty() {
        bail!("no editable note selected");
    }
    Ok(snapshots)
}

pub fn commit(
    storage: &Storage,
    snapshots: Vec<DocumentSnapshot>,
    changes: &[(String, Option<Value>)],
    cancelled: &AtomicBool,
) -> Result<Transaction> {
    apply(
        storage,
        property_plans(storage, snapshots, changes)?,
        cancelled,
    )
}

pub(crate) fn commit_saved(
    writer: &crate::storage::documents::SavedDataWriter<'_>,
    snapshots: Vec<DocumentSnapshot>,
    changes: &[(String, Option<Value>)],
    cancelled: &AtomicBool,
) -> Result<Transaction> {
    let storage = writer.storage();
    apply_locked(
        storage,
        property_plans(storage, snapshots, changes)?,
        cancelled,
    )
}

fn property_plans(
    storage: &Storage,
    snapshots: Vec<DocumentSnapshot>,
    changes: &[(String, Option<Value>)],
) -> Result<Vec<(DocumentSnapshot, String)>> {
    let types = storage.load_property_types()?;
    for (key, value) in changes {
        if let Some(value) = value {
            types.validate(key, value)?;
        }
    }
    snapshots
        .into_iter()
        .map(|snapshot| {
            let source = edit_properties(snapshot.source(), changes)?;
            Ok((snapshot, source))
        })
        .collect()
}

pub(super) fn retarget_group_links(
    metadata: &VaultMetadata,
    value: &Value,
    from: &str,
    to: &str,
) -> Result<Value> {
    Ok(match value {
        Value::String(text) if text.starts_with("[[") && text.ends_with("]]") => {
            let wiki = &text[2..text.len() - 2];
            let (target, alias) = wiki
                .split_once('|')
                .map_or((wiki, None), |(target, alias)| (target, Some(alias)));
            if let Some(file) = metadata.resolve_link(from, target) {
                let directory = to.rsplit_once('/').map_or("", |(directory, _)| directory);
                let folders: Vec<_> = directory
                    .split('/')
                    .filter(|part| !part.is_empty())
                    .collect();
                let path: Vec<_> = file.id.split('/').collect();
                let common = folders
                    .iter()
                    .zip(&path)
                    .take_while(|(left, right)| left == right)
                    .count();
                let relative = format!(
                    "{}{}",
                    if common == folders.len() {
                        "./".into()
                    } else {
                        "../".repeat(folders.len() - common)
                    },
                    path[common..].join("/")
                );
                let relative = relative
                    .replace('%', "%25")
                    .replace('#', "%23")
                    .replace('|', "%7C")
                    .replace('[', "%5B")
                    .replace(']', "%5D");
                let anchor = target.split_once('#').map_or("", |(_, anchor)| anchor);
                Value::String(format!(
                    "[[{relative}{}{}]]",
                    if anchor.is_empty() {
                        String::new()
                    } else {
                        format!("#{anchor}")
                    },
                    alias.map_or_else(String::new, |alias| format!("|{alias}"))
                ))
            } else {
                let directory = to.rsplit_once('/').map_or("", |(directory, _)| directory);
                let destination = metadata
                    .file(to)
                    .or_else(|| metadata.files().find(|file| file.folder == directory))
                    .map_or(to, |file| file.id.as_str());
                if from != to && metadata.resolve_link(destination, target).is_some() {
                    bail!(
                        "unresolved group link would resolve differently in target note; original retained"
                    );
                }
                value.clone()
            }
        }
        Value::Sequence(values) => Value::Sequence(
            values
                .iter()
                .map(|value| retarget_group_links(metadata, value, from, to))
                .collect::<Result<_>>()?,
        ),
        Value::Mapping(values) => Value::Mapping(
            values
                .iter()
                .map(|(key, value)| {
                    Ok((
                        key.clone(),
                        retarget_group_links(metadata, value, from, to)?,
                    ))
                })
                .collect::<Result<_>>()?,
        ),
        Value::Tagged(tagged) => {
            let mut tagged = tagged.clone();
            tagged.value = retarget_group_links(metadata, &tagged.value, from, to)?;
            Value::Tagged(tagged)
        }
        _ => value.clone(),
    })
}

pub(super) fn assign_group(
    storage: &Storage,
    metadata: &VaultMetadata,
    snapshots: Vec<DocumentSnapshot>,
    key: &str,
    value: Option<&Value>,
    source: &str,
    cancelled: &AtomicBool,
) -> Result<Transaction> {
    let types = storage.load_property_types()?;
    let plans = snapshots
        .into_iter()
        .map(|snapshot| {
            let value = value
                .map(|value| retarget_group_links(metadata, value, source, snapshot.id()))
                .transpose()?;
            if let Some(value) = &value {
                types.validate(key, value)?;
            }
            let source = edit_properties(snapshot.source(), &[(key.to_owned(), value)])?;
            Ok((snapshot, source))
        })
        .collect::<Result<_>>()?;
    apply(storage, plans, cancelled)
}

fn apply(
    storage: &Storage,
    plans: Vec<(DocumentSnapshot, String)>,
    cancelled: &AtomicBool,
) -> Result<Transaction> {
    let _guard = storage.write_guard()?;
    apply_locked(storage, plans, cancelled)
}

fn apply_locked(
    storage: &Storage,
    plans: Vec<(DocumentSnapshot, String)>,
    cancelled: &AtomicBool,
) -> Result<Transaction> {
    let bytes: usize = plans
        .iter()
        .map(|(baseline, source)| baseline.source().len() + source.len())
        .sum();
    if bytes > MAX_HISTORY_BYTES {
        bail!("bulk edit exceeds 32 MiB undo budget; original files retained");
    }
    // Preflight every target. Each actual write rechecks baseline and uses permission-preserving atomic replacement.
    for (baseline, _) in &plans {
        if storage.load_document(baseline.id())?.source() != baseline.source() {
            bail!(OperationError::new(
                ErrorCode::StaleRevision,
                format!(
                    "{}: document changed on disk; reload before saving",
                    baseline.id()
                )
            ));
        }
        if std::fs::metadata(storage.document_path(baseline.id())?)?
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
            "property edit cancelled"
        ));
    }
    let journal = storage.begin_document_transaction(&plans)?;
    let mut transaction = Transaction {
        changes: Vec::new(),
        moves: Vec::new(),
    };
    for (before, source) in plans {
        let result = if cancelled.load(Ordering::Relaxed) {
            Err(OperationError::new(ErrorCode::Interrupted, "property edit cancelled").into())
        } else {
            storage.save_document_locked(&before, &source)
        };
        match result {
            Ok(after) => {
                if before.source() != after.source() {
                    transaction.changes.push(Change { before, after });
                }
            }
            Err(error) => {
                let mut retain = true;
                if let Ok(after) = storage.load_document(before.id()) {
                    retain = after.source() != before.source() && after.source() != source;
                    if after.source() == source && before.source() != source {
                        transaction.changes.push(Change { before, after });
                    }
                }
                return abort(storage, transaction, journal, error, retain);
            }
        }
    }
    if cancelled.load(Ordering::Relaxed) {
        return abort(
            storage,
            transaction,
            journal,
            OperationError::new(ErrorCode::Interrupted, "property edit cancelled").into(),
            false,
        );
    }
    let entries = transaction
        .changes
        .iter()
        .map(|change| {
            (
                change.before.id(),
                change.before.source(),
                change.after.source(),
            )
        })
        .collect();
    if let Err(error) = storage.finish_document_transaction(&journal, entries) {
        return abort(storage, transaction, journal, error, false);
    }
    Ok(transaction)
}

fn abort(
    storage: &Storage,
    transaction: Transaction,
    journal: crate::storage::document_recovery::DocumentTransaction,
    error: anyhow::Error,
    retain: bool,
) -> Result<Transaction> {
    let mut failures = Vec::new();
    for change in transaction.changes.iter().rev() {
        if let Err(rollback) = storage.save_document_locked(&change.after, change.before.source()) {
            failures.push(format!("{}: {rollback:#}", change.before.id()));
        }
    }
    let cleanup = if retain || !failures.is_empty() {
        Ok(())
    } else {
        storage.abort_document_transaction(journal)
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
            "paths": transaction.changes.iter().map(|change| change.after.id()).collect::<Vec<_>>()});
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
    Err(error.context("property transaction aborted; completed writes rolled back"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rollback_reports_publication_truthfully_and_preserves_external_conflicts() -> Result<()> {
        for conflict in [false, true] {
            let (vault, storage) = super::super::tests::vault();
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
            let error = abort(
                &storage,
                Transaction {
                    changes: vec![Change { before, after }],
                    moves: Vec::new(),
                },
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
    fn saved_bulk_edits_share_one_writer_and_preflight_all_targets() -> Result<()> {
        let (vault, storage) = super::super::tests::vault();
        for path in ["a.md", "b.md"] {
            std::fs::write(vault.path().join(path), "---\nscore: 1\n---\nBody")?;
        }
        let cancelled = AtomicBool::new(false);
        let metadata = storage.load_vault_metadata(&cancelled)?;
        let snapshots = prepare(
            &storage,
            &metadata,
            &["a.md".into(), "b.md".into()],
            &cancelled,
        )?;
        let writer = storage.saved_data_writer()?;
        let error = commit(&storage, snapshots.clone(), &[], &cancelled).unwrap_err();
        assert_eq!(crate::operation::error_code(&error), ErrorCode::Busy);
        let transaction = commit_saved(
            &writer,
            snapshots.clone(),
            &[("score".into(), Some(Value::Number(2.into())))],
            &cancelled,
        )?;
        assert_eq!(transaction.changes.len(), 2);
        assert!(!storage.pending_document_recovery()?);
        let error = commit_saved(
            &writer,
            snapshots,
            &[("score".into(), Some(Value::Number(3.into())))],
            &cancelled,
        )
        .unwrap_err();
        assert_eq!(
            crate::operation::error_code(&error),
            ErrorCode::StaleRevision
        );
        for path in ["a.md", "b.md"] {
            assert!(storage.load_document(path)?.source().contains("score: 2"));
        }
        Ok(())
    }
    #[test]
    fn typed_bulk_edits_undo_redo_preserve_bodies_and_reject_stale_or_private_targets() {
        let (vault, storage) = super::super::tests::vault();
        for id in ["a.md", "b.md"] {
            std::fs::write(
                vault.path().join(id),
                "---\n# retain\nscore: 1\nunknown: {x: 2}\n---\nBody\n",
            )
            .unwrap();
        }
        std::fs::write(vault.path().join("secret.clin"), "private").unwrap();
        let cancelled = AtomicBool::new(false);
        let metadata = storage.load_vault_metadata(&cancelled).unwrap();
        assert!(prepare(&storage, &metadata, &["secret.clin".into()], &cancelled).is_err());
        assert!(property_key("formula.score").is_err());
        let snapshots = prepare(
            &storage,
            &metadata,
            &["a.md".into(), "b.md".into()],
            &cancelled,
        )
        .unwrap();
        let original = snapshots[0].source().to_owned();
        let transaction = commit(
            &storage,
            snapshots,
            &[("score".into(), Some(Value::Number(2.into())))],
            &cancelled,
        )
        .unwrap();
        for change in &transaction.changes {
            assert!(change.after.source().contains("# retain"));
            assert!(change.after.source().ends_with("Body\n"));
            assert!(!change.after.source().contains("updated_at"));
        }
        transaction.replay(&storage, false, &cancelled).unwrap();
        assert_eq!(storage.load_document("a.md").unwrap().source(), original);
        transaction.replay(&storage, true, &cancelled).unwrap();
        std::fs::write(vault.path().join("b.md"), "External edit\n").unwrap();
        assert!(transaction.replay(&storage, false, &cancelled).is_err());
        assert_eq!(
            storage.load_document("a.md").unwrap().source(),
            transaction.changes[0].after.source()
        );
    }
    #[test]
    fn type_input_and_cancelled_bulk_commit_keep_original_files() {
        let (vault, storage) = super::super::tests::vault();
        std::fs::create_dir(vault.path().join(".obsidian")).unwrap();
        std::fs::write(
            vault.path().join(".obsidian/types.json"),
            r#"{"types":{"score":"number","title":"text","done":"checkbox"}}"#,
        )
        .unwrap();
        std::fs::write(vault.path().join("a.md"), "---\nscore: 1\n---\nBody\n").unwrap();
        let types = storage.load_property_types().unwrap();
        assert!(parse_input(&types, "score", "wrong", None).is_err());
        assert_eq!(
            parse_input(&types, "title", "[literal]", None).unwrap(),
            Value::String("[literal]".into())
        );
        let baseline = storage.load_document("a.md").unwrap();
        assert!(
            commit(
                &storage,
                vec![baseline.clone()],
                &[("score".into(), Some(Value::Number(2.into())))],
                &AtomicBool::new(true)
            )
            .is_err()
        );
        assert_eq!(
            storage.load_document("a.md").unwrap().source(),
            baseline.source()
        );
    }
}
