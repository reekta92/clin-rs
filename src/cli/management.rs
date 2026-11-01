use super::context::CommandContext;
use super::output::Output;
use super::{CacheCmd, Command, KeybindsCmd, MaintenanceCmd, StorageCmd, TemplatesCmd, VaultsCmd};
use crate::operation::{ErrorCode, OperationError};
use anyhow::Result;
use serde_json::json;
use std::fs;

/// Read and explicit maintenance commands that need no TUI initialization.
pub(crate) fn run(context: &CommandContext, command: &Command) -> Result<Option<Output>> {
    let output = match command {
        Command::Storage {
            action: StorageCmd::Show,
        } => Output::new(
            json!({"path": context.vault}),
            format!("{}\n", context.vault.display()),
        )?,
        Command::Keybinds {
            action: KeybindsCmd::Show | KeybindsCmd::Export,
        } => {
            let preset = context.config.core.keybind_preset;
            let paths = crate::paths::AppPaths::discover(context.config_path.clone())?;
            let path = paths
                .config_dir()
                .join("keybinds")
                .join(format!("{preset}.toml"));
            match fs::metadata(&path) {
                Ok(metadata) if !metadata.is_file() => {
                    return Err(OperationError::new(
                        ErrorCode::InvalidInput,
                        "Keybindings path must be a regular file.",
                    )
                    .into());
                }
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(error.into());
                }
                _ => {}
            }
            let mut warnings = Vec::new();
            let keybinds = crate::keybinds::Keybinds::load_layered(
                &path,
                preset.base_keybinds(),
                &mut warnings,
            )
            .map_err(|error| {
                if error.downcast_ref::<std::io::Error>().is_some() {
                    error
                } else {
                    OperationError::new(
                        ErrorCode::InvalidInput,
                        format!("Invalid keybindings: {error:#}"),
                    )
                    .into()
                }
            })?;
            let bindings = keybinds.to_toml();
            let text = if matches!(
                command,
                Command::Keybinds {
                    action: KeybindsCmd::Export
                }
            ) {
                toml::to_string_pretty(&bindings)?
            } else {
                format!("{}\n", path.display())
            };
            let mut output = Output::new(json!({"path": path, "bindings": bindings}), text)?;
            output.warnings = warnings;
            output
        }
        Command::Templates {
            action: TemplatesCmd::List { page },
        } => {
            if !context.config.features.templates.is_enabled() {
                return Err(OperationError::new(
                    ErrorCode::FeatureDisabled,
                    "Templates are disabled.",
                )
                .into());
            }
            let scan = context.storage()?.scan_templates()?;
            let total = scan.items.len();
            let has_more = total.saturating_sub(page.offset) > usize::from(page.limit);
            let items: Vec<_> = scan
                .items
                .into_iter()
                .skip(page.offset)
                .take(usize::from(page.limit))
                .collect();
            let mut text = String::new();
            for template in &items {
                use std::fmt::Write;
                writeln!(&mut text, "{}\t{}", template.filename, template.name)
                    .expect("formatting into String");
            }
            let complete = scan.warnings.is_empty();
            let mut output = Output::new(
                json!({"items": items, "complete": complete,
                "limit": page.limit, "offset": page.offset, "total": complete.then_some(total),
                "next_offset": has_more.then(|| page.offset + usize::from(page.limit))}),
                text,
            )?;
            output.warnings = scan.warnings;
            output.partial = !complete;
            output
        }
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
        Command::Vaults {
            action: VaultsCmd::Init,
        } => {
            let existed = context.vault.try_exists()?;
            fs::create_dir_all(&context.vault)?;
            let storage = context.storage()?;
            Output::new(
                json!({"path": storage.data_dir, "changed": !existed}),
                format!("{}\n", storage.data_dir.display()),
            )?
        }
        Command::Maintenance { action } => {
            let storage = context.storage()?;
            let before = storage.document_recovery_records()?;
            match action {
                MaintenanceCmd::Inspect => Output::new(
                    json!({"vault": storage.data_dir, "records": before, "recovery_required": !before.is_empty()}),
                    format!("Recovery required: {}\n", !before.is_empty()),
                )?,
                MaintenanceCmd::Recover { yes } => {
                    if !yes {
                        return Err(OperationError::new(
                            ErrorCode::InvalidInput,
                            "Recovery requires --yes.",
                        )
                        .into());
                    }
                    let warnings = storage.recover_documents_explicit()?;
                    let retained = storage.document_recovery_records()?;
                    let removed: Vec<_> = before
                        .into_iter()
                        .filter(|path| !retained.contains(path))
                        .collect();
                    let remaining = !retained.is_empty();
                    let mut output = Output::new(
                        json!({"vault": storage.data_dir, "recovery_required": remaining, "complete": !remaining, "records_removed": removed, "records_retained": retained}),
                        format!("Recovery required: {remaining}\n"),
                    )?;
                    output.warnings = warnings;
                    if remaining {
                        output.warnings.push("Records remain for inspection; editor-only drafts require the TUI and legacy encrypted records require the previous release.".to_owned());
                    }
                    output.partial = remaining;
                    output
                }
            }
        }
        _ => return Ok(None),
    };
    Ok(Some(output))
}
