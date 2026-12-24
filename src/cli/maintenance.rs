use super::context::CommandContext;
use super::output::Output;
use super::{MaintenanceCmd, StorageCmd};
use crate::config::vaults::same_vault;
use crate::operation::{ErrorCode, OperationError};
use anyhow::Result;
use serde_json::json;

pub(super) fn storage(context: &CommandContext, action: StorageCmd) -> Result<Output> {
    if matches!(action, StorageCmd::Show) {
        return Output::new(
            json!({"path": context.vault}),
            format!("{}\n", context.vault.display()),
        );
    }
    let next = match action {
        StorageCmd::Set { path } => Some(path),
        StorageCmd::Reset => None,
        StorageCmd::Show => unreachable!("storage show dispatched above"),
    };
    let paths = crate::paths::discover(context.config_path.clone())?;
    let clin_core::context::VaultSelection {
        previous,
        target,
        changed,
        migration,
    } = context.set_vault(next, &paths)?;
    Output::new(
        json!({"path": target, "previous_path": previous, "changed": changed,
        "persisted": true, "migration": migration}),
        format!("{}\n", target.display()),
    )
}

pub(super) fn run(context: &CommandContext, action: MaintenanceCmd) -> Result<Output> {
    if let MaintenanceCmd::Migrate(args) = action {
        if !args.yes {
            return Err(
                OperationError::new(ErrorCode::InvalidInput, "Migration requires --yes.").into(),
            );
        }
        let source = crate::config::expand_path(&args.from.to_string_lossy());
        let destination = args
            .to
            .map(|path| crate::config::expand_path(&path.to_string_lossy()))
            .unwrap_or_else(|| context.vault.clone());
        let report =
            crate::migration::migrate(&source, &destination, args.conflict, args.legacy_layout)?;
        let mut output = Output::new(
            &report,
            format!(
                "Copied: {}\nSkipped: {}\nComplete: {}\n",
                report.completed.len(),
                report.skipped.len(),
                report.complete
            ),
        )?;
        output.data["copy_complete"] = json!(report.complete);
        output.data["state_record_cleared"] = json!(false);
        output.partial = !report.complete;
        if report.complete && report.skipped.is_empty() {
            match clear_migration_record(context, &report.source, &report.destination) {
                Ok(cleared) => output.data["state_record_cleared"] = json!(cleared),
                Err(error) => {
                    output.partial = true;
                    output.data["complete"] = json!(false);
                    output.data["state_error"] = serde_json::to_value(
                        error
                            .downcast_ref::<OperationError>()
                            .cloned()
                            .unwrap_or_else(|| {
                                OperationError::new(
                                    crate::operation::error_code(&error),
                                    format!("{error:#}"),
                                )
                            }),
                    )?;
                    output.warnings.push(format!("Vault files copied, but migration-state cleanup failed; local state retained: {error:#}"));
                }
            }
        }
        if let Some(failed) = report.failed {
            output
                .warnings
                .push(format!("{}: {}", failed.destination, failed.error));
        }
        return Ok(output);
    }
    if matches!(action, MaintenanceCmd::Inspect) {
        let exists = context.vault.try_exists()?;
        let records = if exists {
            context.storage()?.document_recovery_records()?
        } else {
            Vec::new()
        };
        let paths = crate::paths::discover(context.config_path.clone())?;
        let mut warnings = Vec::new();
        let migration = match crate::local_state::LocalState::read_existing(&paths.state_path()) {
            Ok(state) => state.storage_migration,
            Err(error) => {
                warnings.push(format!("Local state retained: {error:#}"));
                None
            }
        };
        let mut output = Output::new(
            json!({"vault": context.vault, "vault_exists": exists, "state_path": paths.state_path(),
            "records": records, "recovery_required": !records.is_empty(), "migration": migration, "complete": warnings.is_empty()}),
            format!("Recovery required: {}\n", !records.is_empty()),
        )?;
        output.partial = !warnings.is_empty();
        output.warnings = warnings;
        return Ok(output);
    }
    let storage = context.storage()?;
    let before = storage.document_recovery_records()?;
    match action {
        MaintenanceCmd::Inspect => unreachable!("inspection dispatched above"),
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
                json!({"vault": storage.data_dir, "recovery_required": remaining,
                "complete": !remaining, "records_removed": removed, "records_retained": retained}),
                format!("Recovery required: {remaining}\n"),
            )?;
            output.warnings = warnings;
            if remaining {
                output.warnings.push("Records remain for inspection; editor-only drafts require the TUI and legacy encrypted records require the previous release.".to_owned());
            }
            output.partial = remaining;
            Ok(output)
        }
        MaintenanceCmd::Migrate(_) => unreachable!("migration dispatched above"),
    }
}

fn clear_migration_record(
    context: &CommandContext,
    source: &std::path::Path,
    destination: &std::path::Path,
) -> Result<bool> {
    let paths = crate::paths::discover(context.config_path.clone())?;
    let path = paths.state_path();
    let matches = |state: &crate::local_state::LocalState| {
        state.storage_migration.as_ref().is_some_and(|record| {
            same_vault(&record.previous_path, source)
                && same_vault(&record.target_path, destination)
        })
    };
    if !matches(&crate::local_state::LocalState::read_existing(&path)?) {
        return Ok(false);
    }
    let mut cleared = false;
    crate::local_state::LocalState::update_strict(&path, |state| {
        if matches(state) {
            state.storage_migration = None;
            cleared = true;
        }
        Ok(())
    })?;
    Ok(cleared)
}
