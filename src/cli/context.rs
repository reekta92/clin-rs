use crate::config::ClinConfig;
use crate::operation::{ErrorCode, OperationError};
use crate::storage::Storage;
use anyhow::Result;
use std::path::PathBuf;

/// Command options stay local so shell invocations can use independent contexts.
pub(crate) struct CommandContext {
    pub config: ClinConfig,
    pub config_path: PathBuf,
    pub vault: PathBuf,
}

impl CommandContext {
    pub fn open(config: Option<PathBuf>, vault: Option<PathBuf>) -> Result<Self> {
        let explicit = config.is_some();
        let config_path = config.map_or_else(ClinConfig::config_path, Ok)?;
        let config = ClinConfig::read_existing(&config_path, !explicit).map_err(|error| {
            if error.downcast_ref::<std::io::Error>().is_some() {
                error
            } else {
                OperationError::new(
                    ErrorCode::InvalidInput,
                    format!("Invalid configuration: {error:#}"),
                )
                .into()
            }
        })?;
        let vault = match vault.or_else(|| config.core.storage_path.clone()) {
            Some(path) => crate::config::expand_path(&path.to_string_lossy()),
            None => ClinConfig::default_storage_path()?,
        };
        Ok(Self {
            config,
            config_path,
            vault: std::path::absolute(vault)?,
        })
    }

    pub fn storage(&self) -> Result<Storage> {
        Storage::open_existing(&self.config, &self.vault, &self.config_path)
    }
}
