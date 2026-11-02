//! Vault registry identities and aliases, shared by automation and the switcher.
use super::ClinConfig;
use crate::operation::{ErrorCode, OperationError};
use anyhow::Result;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct VaultRow {
    pub raw_path: String,
    pub path: PathBuf,
}

/// Identity comparison via canonicalized vault identity, falling back to raw
/// equality when canonicalization fails (missing ancestors, non-UTF-8).
pub fn same_vault(a: &Path, b: &Path) -> bool {
    match (
        crate::local_state::vault_identity_path(a),
        crate::local_state::vault_identity_path(b),
    ) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

impl ClinConfig {
    pub fn vault_rows(&self, active: PathBuf, active_raw: String) -> Vec<VaultRow> {
        let mut rows = vec![VaultRow {
            raw_path: active_raw,
            path: active,
        }];
        for raw in &self.core.vaults {
            let path = super::expand_path(&raw.to_string_lossy());
            if !rows.iter().any(|row| same_vault(&row.path, &path)) {
                rows.push(VaultRow {
                    raw_path: raw.to_string_lossy().into_owned(),
                    path,
                });
            }
        }
        rows
    }

    pub fn configured_vault(&self) -> Result<PathBuf> {
        self.core
            .storage_path
            .as_ref()
            .map(|path| super::expand_path(&path.to_string_lossy()))
            .map_or_else(Self::default_storage_path, Ok)
    }

    pub fn register_vault(&mut self, raw: PathBuf) -> Result<bool> {
        let path = super::expand_path(&raw.to_string_lossy());
        if !path.is_absolute() {
            return Err(OperationError::new(
                ErrorCode::InvalidInput,
                "Vault registry paths must expand to absolute paths.",
            )
            .into());
        }
        match std::fs::metadata(&path) {
            Ok(metadata) if !metadata.is_dir() => {
                return Err(OperationError::new(
                    ErrorCode::InvalidInput,
                    "Vault registry target must be a directory.",
                )
                .into());
            }
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
        if self
            .expanded_vaults()
            .iter()
            .any(|vault| same_vault(vault, &path))
        {
            return Ok(false);
        }
        self.core.vaults.push(raw);
        Ok(true)
    }

    pub fn unregister_vault(&mut self, target: &Path) -> Result<bool> {
        if same_vault(&self.configured_vault()?, target) {
            return Err(OperationError::new(
                ErrorCode::InvalidInput,
                "The configured default vault cannot be removed; change the storage path first.",
            )
            .into());
        }
        let before = self.core.vaults.len();
        let aliases_before = self.core.vault_names.len();
        self.core
            .vaults
            .retain(|path| !same_vault(&super::expand_path(&path.to_string_lossy()), target));
        self.core
            .vault_names
            .retain(|raw, _| !same_vault(&super::expand_path(raw), target));
        Ok(self.core.vaults.len() != before || self.core.vault_names.len() != aliases_before)
    }

    pub fn set_vault_alias(&mut self, raw: &str, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() {
            self.core.vault_names.remove(raw).is_some()
        } else if self
            .core
            .vault_names
            .get(raw)
            .is_some_and(|current| current == name)
        {
            false
        } else {
            self.core
                .vault_names
                .insert(raw.to_owned(), name.to_owned());
            true
        }
    }
}
