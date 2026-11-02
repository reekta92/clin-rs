use super::context::CommandContext;
use super::output::Output;
use super::{CacheCmd, Command};
use anyhow::Result;
use serde_json::json;
use std::fs;

/// Read and explicit maintenance commands that need no TUI initialization.
pub(crate) fn run(context: &CommandContext, command: &Command) -> Result<Option<Output>> {
    let output = match command {
        Command::Cache { action } => {
            let storage = context.storage()?;
            let paths = crate::paths::AppPaths::discover(context.config_path.clone())?;
            let digest = crate::paths::vault_cache_digest(&storage.data_dir);
            let path = paths.scoped_summary_cache_path(digest);
            match action {
                CacheCmd::Status => {
                    let metadata = match fs::metadata(&path) {
                        Ok(metadata) => Some(metadata),
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                        Err(error) => return Err(error.into()),
                    };
                    Output::new(
                        json!({"path": path, "exists": metadata.is_some(), "size_bytes": metadata.map(|metadata| metadata.len())}),
                        format!("{}\n", path.display()),
                    )?
                }
                CacheCmd::Reset => {
                    let removed = crate::fsutil::remove_file_if_exists(&path)?;
                    Output::new(
                        json!({"path": path, "changed": removed}),
                        format!(
                            "{}\n",
                            if removed {
                                "Cache removed"
                            } else {
                                "Cache already empty"
                            }
                        ),
                    )?
                }
            }
        }
        _ => return Ok(None),
    };
    Ok(Some(output))
}
