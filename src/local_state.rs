//! Versioned local state (`state.json`).
//!
//! This replaces ad‑hoc `goals_progress.json`, `CoreConfig.previous_storage_path`,
//! and `ListConfig.expanded_folders` with a single versioned JSON document stored
//! under `<AppPaths::data_local_dir>/state.json`.
//!
//! All writes are atomic (temp‑file + rename) with mode `0o600` on Unix.

use crate::goals::DailyProgress;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------

const LOCAL_STATE_VERSION: u32 = 1;

// ---------------------------------------------------------------------------
// Top‑level state
// ---------------------------------------------------------------------------

/// The versioned on‑disk state document.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalState {
    /// Schema version (currently 1).
    pub version: u32,
    /// Storage‑migration record, set by `storage set`/`storage reset` and
    /// cleared by a matching successful `maintenance migrate`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage_migration: Option<StorageMigrationState>,
    /// Global daily goals progress.
    #[serde(default)]
    pub goals: DailyProgress,
    /// App-wide command access counts; no document names or contents.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub command_usage: BTreeMap<String, CommandUsage>,
    /// Per‑vault UI state keyed by absolute vault identity path.
    #[serde(default)]
    pub vaults: BTreeMap<String, VaultState>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct CommandUsage {
    pub count: u64,
    pub last_used: u64,
}

impl CommandUsage {
    pub(crate) fn record(&mut self, now: u64) {
        self.count = self.count.saturating_add(1);
        self.last_used = now;
    }
}

/// Record of a pending storage‑path migration.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StorageMigrationState {
    /// The previous storage path (from `CoreConfig.previous_storage_path`).
    pub previous_path: PathBuf,
    /// The target (current) storage path.
    pub target_path: PathBuf,
}

/// Per‑vault remembered UI state.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct VaultState {
    /// Expanded folder paths for this vault.
    #[serde(default)]
    pub expanded_folders: BTreeSet<String>,
    #[serde(default)]
    pub canvas_orthogonal: bool,
}

impl LocalState {
    /// Inspect state without quarantining, replacing, or downgrading its source.
    pub fn read_existing(path: &Path) -> Result<Self> {
        let raw = match crate::storage::documents::read_bounded_text(path, 16 * 1024 * 1024) {
            Ok(raw) => raw,
            Err(error)
                if error
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|error| error.kind() == std::io::ErrorKind::NotFound) =>
            {
                return Ok(Self::default_v1());
            }
            Err(error) => return Err(error),
        };
        let state: Self = serde_json::from_str(&raw).map_err(|error| {
            crate::operation::OperationError::new(
                crate::operation::ErrorCode::InvalidInput,
                format!("Invalid local state; source retained: {error}"),
            )
        })?;
        anyhow::ensure!(
            state.version == LOCAL_STATE_VERSION,
            crate::operation::OperationError::new(
                crate::operation::ErrorCode::Unsupported,
                "Local state version is unsupported; source retained."
            )
        );
        Ok(state)
    }
    /// Load state from `path`, returning v1 defaults if the file is missing.
    ///
    /// * Missing / empty file → returns default v1 state.
    /// * Malformed JSON → quarantines the file and returns defaults.
    /// * Future version → hard error (caller must not silently downgrade).
    pub fn load(path: &Path) -> Result<Self> {
        let raw = match std::fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default_v1());
            }
            Err(e) => return Err(e).context("failed to read state file"),
        };

        if raw.trim().is_empty() {
            return Ok(Self::default_v1());
        }

        // Peek version before full deserialization.
        // Peek the version before typed deserialization so we never overwrite
        // a newer document. Corrupt or versionless state is quarantined and
        // immediately replaced with a clean v1 default.
        let version: VersionOnly = match serde_json::from_str::<VersionOnly>(&raw) {
            Ok(version) if version.version == LOCAL_STATE_VERSION => version,
            Ok(version) if version.version > LOCAL_STATE_VERSION => {
                anyhow::bail!(
                    "state version {} is newer than supported {}",
                    version.version,
                    LOCAL_STATE_VERSION
                );
            }
            Ok(_) | Err(_) => {
                Self::quarantine(path)?;
                let state = Self::default_v1();
                state.save(path)?;
                return Ok(state);
            }
        };

        debug_assert_eq!(version.version, LOCAL_STATE_VERSION);
        match serde_json::from_str::<LocalState>(&raw) {
            Ok(state) => Ok(state),
            Err(_) => {
                Self::quarantine(path)?;
                let state = Self::default_v1();
                state.save(path)?;
                Ok(state)
            }
        }
    }

    /// Save state to `path` atomically with pretty JSON, mode `0o600` on Unix.
    pub fn save(&self, path: &Path) -> Result<()> {
        let json = serde_json::to_string_pretty(self).context("failed to serialize state")?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).context("failed to create state directory")?;
        }
        // Validate round‑trip before writing.
        let _: LocalState =
            serde_json::from_str(&json).context("state round‑trip validation failed")?;
        #[cfg(unix)]
        {
            crate::fsutil::atomic_write_with_mode(path, json.as_bytes(), 0o600)
                .context("failed to write state")?;
        }
        #[cfg(not(unix))]
        {
            crate::fsutil::atomic_write(path, json.as_bytes()).context("failed to write state")?;
        }
        Ok(())
    }

    /// Convenience: load, apply `f`, and save.
    ///
    /// `f` receives `&mut Self` (already populated) and should modify in place.
    /// Returns the final state.
    pub fn update<F>(path: &Path, f: F) -> Result<Self>
    where
        F: FnOnce(&mut Self) -> Result<()>,
    {
        Self::update_using(path, f, Self::load, true)
    }

    pub(crate) fn update_strict<F>(path: &Path, f: F) -> Result<Self>
    where
        F: FnOnce(&mut Self) -> Result<()>,
    {
        Self::update_using(path, f, Self::read_existing, false)
    }

    fn update_using<F>(
        path: &Path,
        f: F,
        read: fn(&Path) -> Result<Self>,
        wait: bool,
    ) -> Result<Self>
    where
        F: FnOnce(&mut Self) -> Result<()>,
    {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).context("failed to create state directory")?;
        }
        let lock_path = path.with_extension("json.lock");
        if let Ok(metadata) = std::fs::symlink_metadata(&lock_path) {
            anyhow::ensure!(
                metadata.is_file() && !metadata.file_type().is_symlink(),
                "state lock must be a regular non-symlink file"
            );
        }
        let mut options = std::fs::OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let lock = options
            .open(lock_path)
            .context("failed to open state lock")?;
        if wait {
            lock.lock().context("failed to lock state")?;
        } else {
            lock.try_lock()
                .context("local state is busy; retry shortly")?;
        }
        let mut state = read(path)?;
        f(&mut state)?;
        state.save(path)?;
        Ok(state)
    }

    // -- Internal helpers ---------------------------------------------------

    fn default_v1() -> Self {
        Self {
            version: LOCAL_STATE_VERSION,
            storage_migration: None,
            goals: DailyProgress::default(),
            command_usage: BTreeMap::new(),
            vaults: BTreeMap::new(),
        }
    }

    /// Move corrupt state to the first available quarantine path. A failed
    /// move is fatal: callers must not overwrite the original state.
    fn quarantine(path: &Path) -> Result<()> {
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        let file_name = path
            .file_name()
            .ok_or_else(|| anyhow::anyhow!("state path has no file name"))?
            .to_string_lossy();
        for suffix in 0.. {
            let candidate = parent.join(format!(
                "{file_name}.corrupt{}",
                if suffix == 0 {
                    String::new()
                } else {
                    format!(".{suffix}")
                }
            ));
            if !candidate.exists() {
                std::fs::rename(path, &candidate).with_context(|| {
                    format!(
                        "failed to quarantine corrupt state {} to {}",
                        path.display(),
                        candidate.display()
                    )
                })?;
                return Ok(());
            }
        }
        unreachable!("unbounded quarantine suffix loop always returns")
    }
}

/// Record a pending migration while keeping earliest source across vault switches.
pub fn record_storage_migration(
    state_path: &Path,
    previous: &Path,
    target: &Path,
) -> Result<LocalState> {
    LocalState::update_strict(state_path, |state| {
        match &mut state.storage_migration {
            Some(migration) => migration.target_path = target.to_path_buf(),
            None => {
                state.storage_migration = Some(StorageMigrationState {
                    previous_path: previous.to_path_buf(),
                    target_path: target.to_path_buf(),
                });
            }
        }
        Ok(())
    })
}
/// Canonicalize a vault path for use as a state key.
///
/// Converts to absolute, canonicalises the deepest existing ancestor,
/// appends any nonexistent suffix, and rejects non‑UTF‑8 paths.
pub fn vault_identity_path(path: &Path) -> Result<PathBuf> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .context("failed to get current directory")?
            .join(path)
    };

    // Walk up ancestors to find the deepest existing one.
    let components: Vec<_> = absolute.components().collect();
    let mut existing_end = 0;
    for i in (1..=components.len()).rev() {
        let prefix: PathBuf = components[..i].iter().collect();
        if prefix.exists() {
            existing_end = i;
            break;
        }
    }

    let existing: PathBuf = components[..existing_end].iter().collect();
    let remainder: PathBuf = components[existing_end..].iter().collect();

    let canon_existing = std::fs::canonicalize(&existing)
        .with_context(|| format!("failed to canonicalize {}", existing.display()))?;

    let result = if remainder.as_os_str().is_empty() {
        canon_existing
    } else {
        canon_existing.join(remainder)
    };

    // Reject non‑UTF‑8.
    result
        .to_str()
        .map(|_| result.clone())
        .ok_or_else(|| anyhow::anyhow!("vault path is not valid UTF-8: {}", result.display()))
}

// ---------------------------------------------------------------------------
// Helper struct for version‑only peek
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct VersionOnly {
    #[serde(default)]
    version: u32,
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strict_reads_and_updates_preserve_corrupt_or_future_state() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("state.json");
        for source in ["", "invalid [", "{}", "{\"version\":999}"] {
            std::fs::write(&path, source).unwrap();
            assert!(LocalState::read_existing(&path).is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
            assert!(!root.path().join("state.json.lock").exists());
        }
        assert!(LocalState::update_strict(&path, |_| Ok(())).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"version\":999}");
        assert!(!root.path().read_dir().unwrap().any(|entry| {
            entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains("corrupt")
        }));
    }
    use tempfile::TempDir;

    fn state_path(tmp: &TempDir) -> PathBuf {
        tmp.path().join("state.json")
    }

    #[test]
    fn test_load_missing_returns_defaults() {
        let tmp = TempDir::new().unwrap();
        let state = LocalState::load(&state_path(&tmp)).unwrap();
        assert_eq!(state.version, 1);
        assert!(state.storage_migration.is_none());
        assert_eq!(state.vaults.len(), 0);
        assert!(state.command_usage.is_empty());
    }

    #[test]
    fn command_usage_updates_preserve_existing_state_and_concurrent_counts() {
        let tmp = TempDir::new().unwrap();
        let path = state_path(&tmp);
        std::fs::write(
            &path,
            r#"{"version":1,"goals":{"date":"today","words_written":42,"notes_modified":[]}}"#,
        )
        .unwrap();
        std::thread::scope(|scope| {
            for _ in 0..4 {
                let path = &path;
                scope.spawn(move || {
                    for tick in 0..10 {
                        LocalState::update(path, |state| {
                            state
                                .command_usage
                                .entry("help.open".into())
                                .or_default()
                                .record(tick);
                            Ok(())
                        })
                        .unwrap();
                    }
                });
            }
        });
        let saved = LocalState::load(&path).unwrap();
        assert_eq!(saved.command_usage["help.open"].count, 40);
        assert_eq!(saved.goals.words_written, 42);
    }

    #[test]
    fn test_save_and_load_roundtrip() {
        let tmp = TempDir::new().unwrap();
        let path = state_path(&tmp);
        let mut state = LocalState::load(&path).unwrap();
        state.storage_migration = Some(StorageMigrationState {
            previous_path: PathBuf::from("/old/path"),
            target_path: PathBuf::from("/new/path"),
        });
        state.goals.words_written = 42;
        state.vaults.insert(
            "/vault/path".into(),
            VaultState {
                expanded_folders: ["a", "b"].into_iter().map(Into::into).collect(),
                canvas_orthogonal: false,
            },
        );
        state.save(&path).unwrap();

        let loaded = LocalState::load(&path).unwrap();
        assert_eq!(loaded.version, 1);
        assert_eq!(
            loaded.storage_migration,
            Some(StorageMigrationState {
                previous_path: PathBuf::from("/old/path"),
                target_path: PathBuf::from("/new/path"),
            })
        );
        assert_eq!(loaded.goals.words_written, 42);
        assert_eq!(loaded.vaults.len(), 1);
        let vs = loaded.vaults.get("/vault/path").unwrap();
        assert!(vs.expanded_folders.contains("a"));
        assert!(vs.expanded_folders.contains("b"));
    }

    #[test]
    fn test_update_modifies_state() {
        let tmp = TempDir::new().unwrap();
        let path = state_path(&tmp);
        let state = LocalState::update(&path, |s| {
            s.goals.words_written = 100;
            Ok(())
        })
        .unwrap();
        assert_eq!(state.goals.words_written, 100);

        // Reload from disk
        let loaded = LocalState::load(&path).unwrap();
        assert_eq!(loaded.goals.words_written, 100);
    }

    #[test]
    fn test_future_version_rejected() {
        let tmp = TempDir::new().unwrap();
        let path = state_path(&tmp);
        let bad = r#"{"version": 99}"#;
        std::fs::write(&path, bad).unwrap();
        let err = LocalState::load(&path).unwrap_err();
        assert!(err.to_string().contains("version 99"));
    }

    #[test]
    fn test_corrupt_json_quarantined() {
        let tmp = TempDir::new().unwrap();
        let path = state_path(&tmp);
        std::fs::write(&path, "not valid json").unwrap();

        let state = LocalState::load(&path).unwrap();
        assert_eq!(state.version, LOCAL_STATE_VERSION);

        let quarantine = tmp.path().join("state.json.corrupt");
        assert_eq!(
            std::fs::read_to_string(&quarantine).unwrap(),
            "not valid json"
        );
        assert_eq!(
            LocalState::load(&path).unwrap().version,
            LOCAL_STATE_VERSION
        );
    }

    #[test]
    fn test_vault_identity_path() {
        let tmp = TempDir::new().unwrap();
        let sub = tmp.path().join("a").join("b");
        std::fs::create_dir_all(&sub).unwrap();
        let id = vault_identity_path(&sub).unwrap();
        assert!(id.ends_with(Path::new("a/b")));
        assert!(id.is_absolute());

        // Non‑existent suffix is preserved
        let non_existent = tmp.path().join("a").join("nonexistent");
        let id2 = vault_identity_path(&non_existent).unwrap();
        assert!(id2.ends_with(Path::new("a/nonexistent")));
    }

    #[test]
    fn record_storage_migration_preserves_original_source_and_updates_target() {
        let tmp = TempDir::new().unwrap();
        let path = state_path(&tmp);
        record_storage_migration(&path, Path::new("/first"), Path::new("/second")).unwrap();
        record_storage_migration(&path, Path::new("/second"), Path::new("/third")).unwrap();
        assert_eq!(
            LocalState::load(&path).unwrap().storage_migration,
            Some(StorageMigrationState {
                previous_path: PathBuf::from("/first"),
                target_path: PathBuf::from("/third"),
            })
        );
    }
}
