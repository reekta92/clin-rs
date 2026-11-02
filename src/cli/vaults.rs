use super::VaultsCmd;
use super::context::CommandContext;
use super::output::Output;
use crate::config::vaults::same_vault;
use crate::operation::{ErrorCode, OperationError};
use anyhow::Result;
use serde_json::json;

pub(super) fn run(context: &CommandContext, action: VaultsCmd) -> Result<Output> {
    if let VaultsCmd::Init = action {
        let existed = context.vault.try_exists()?;
        std::fs::create_dir_all(&context.vault)?;
        let storage = context.storage()?;
        return Output::new(
            json!({"path": storage.data_dir, "changed": !existed}),
            format!("{}\n", storage.data_dir.display()),
        );
    }
    let configured = context.config.configured_vault()?;
    let configured_raw = context.config.core.storage_path.as_ref().map_or_else(
        || configured.to_string_lossy().into_owned(),
        |path| path.to_string_lossy().into_owned(),
    );
    if let VaultsCmd::List { page } = action {
        let mut rows = context
            .config
            .vault_rows(configured.clone(), configured_raw);
        if let Some(index) = rows
            .iter()
            .position(|row| same_vault(&context.vault, &row.path))
        {
            let current = rows.remove(index);
            rows.insert(0, current);
        } else {
            rows.insert(
                0,
                crate::config::vaults::VaultRow {
                    path: context.vault.clone(),
                    raw_path: context.vault.to_string_lossy().into_owned(),
                },
            );
        }
        let total = rows.len();
        let has_more = total.saturating_sub(page.offset) > usize::from(page.limit);
        let items: Vec<_> = rows
            .into_iter()
            .skip(page.offset)
            .take(usize::from(page.limit))
            .map(|row| {
                json!({
                    "raw_path": row.raw_path, "path": row.path,
                    "name": context.config.core.vault_names.get(&row.raw_path),
                    "current": same_vault(&context.vault, &row.path),
                    "configured_default": same_vault(&configured, &row.path),
                })
            })
            .collect();
        let mut text = String::new();
        for item in &items {
            text.push_str(item["path"].as_str().unwrap_or(""));
            text.push('\n');
        }
        return Output::new(
            json!({"items": items, "complete": true, "limit": page.limit,
            "offset": page.offset, "total": total,
            "next_offset": has_more.then(|| page.offset + usize::from(page.limit))}),
            text,
        );
    }
    let mut config = context.config.clone();
    let (path, changed) = match action {
        VaultsCmd::Add { path } => {
            let changed = config.register_vault(path.clone())?;
            (path, changed)
        }
        VaultsCmd::Remove { path } => {
            let target = crate::config::expand_path(&path.to_string_lossy());
            let changed = config.unregister_vault(&target)?;
            (path, changed)
        }
        VaultsCmd::Rename { path, name } => {
            let target = crate::config::expand_path(&path.to_string_lossy());
            let raw = config
                .vault_rows(configured, configured_raw)
                .into_iter()
                .find(|row| same_vault(&row.path, &target))
                .ok_or_else(|| {
                    OperationError::new(
                        ErrorCode::NotFound,
                        "Vault is not registered or configured as default.",
                    )
                })?
                .raw_path;
            let changed = config.set_vault_alias(&raw, &name);
            (path, changed)
        }
        VaultsCmd::Init | VaultsCmd::List { .. } => {
            unreachable!("vault query/init dispatched above")
        }
    };
    if changed {
        config.save_at(&context.config_path, false)?;
    }
    Output::new(
        json!({"path": path, "changed": changed, "persisted": true}),
        format!("{}\n", path.display()),
    )
}
