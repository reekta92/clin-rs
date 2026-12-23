use crate::calendar::dav::{self, Account, SyncProgress};
use crate::cli::{context::CommandContext, output::Output};
use crate::operation::{ErrorCode, OperationError};
use crate::storage::Storage;
use anyhow::{Result, ensure};
use serde_json::json;
use std::{collections::HashSet, sync::atomic::AtomicBool, time::Duration};

fn selected(accounts: &[Account], name: Option<&str>) -> Result<Vec<Account>> {
    let accounts: Vec<_> = accounts
        .iter()
        .filter(|account| name.is_none_or(|name| account.name == name))
        .cloned()
        .collect();
    ensure!(
        !accounts.is_empty(),
        OperationError::new(
            if name.is_some() {
                ErrorCode::NotFound
            } else {
                ErrorCode::InvalidInput
            },
            "No matching CalDAV accounts configured"
        )
    );
    ensure!(
        name.is_none() || accounts.len() == 1,
        OperationError::new(
            ErrorCode::AmbiguousTarget,
            "CalDAV account name is ambiguous"
        )
    );
    let mut urls = HashSet::new();
    for account in &accounts {
        account.validate().map_err(|_| {
            OperationError::new(
                ErrorCode::InvalidInput,
                "Invalid CalDAV account configuration",
            )
        })?;
        let mut url = dav::validate_url(&account.url)?;
        // Collection roots with or without a trailing slash identify the same account.
        let path = format!("{}/", url.path().trim_end_matches('/'));
        url.set_path(&path);
        ensure!(
            urls.insert(url),
            OperationError::new(
                ErrorCode::AmbiguousTarget,
                "Selected CalDAV accounts have duplicate URLs"
            )
        );
        if !account.password_env.is_empty() {
            ensure!(
                std::env::var(&account.password_env).is_ok_and(|value| !value.is_empty()),
                OperationError::new(
                    ErrorCode::PermissionDenied,
                    "CalDAV password environment variable is missing or empty"
                )
            );
        }
    }
    Ok(accounts)
}

fn failure(error: anyhow::Error, progress: &SyncProgress) -> anyhow::Error {
    let mut failure = error
        .downcast_ref::<OperationError>()
        .cloned()
        .unwrap_or_else(|| {
            OperationError::new(crate::operation::error_code(&error), "Calendar sync failed")
        });
    failure.details["result"] = json!(progress);
    failure.details["published"] = json!(progress.changed);
    failure.into()
}

pub(super) fn run(
    context: &CommandContext,
    storage: &Storage,
    name: Option<&str>,
    timeout: u64,
    cancelled: &AtomicBool,
) -> Result<Output> {
    let mut progress = SyncProgress::default();
    (|| {
        let accounts = selected(&context.config.calendar.caldav, name)?;
        // Preflight recovery, then release the writer while the domain owns synchronization.
        drop(storage.saved_data_writer()?);
        crate::http::run(
            cancelled,
            Duration::from_secs(timeout),
            dav::sync_with_progress(storage, &accounts, &mut progress),
        )
    })()
    .map_err(|error| failure(error, &progress))?;
    let mut output = Output::new(
        &progress,
        format!(
            "Synchronized {} collections; {} saved conflicts\n",
            progress.collections, progress.conflicts
        ),
    )?;
    if progress.conflicts > 0 {
        output.warnings.push(format!(
            "{} saved Calendar conflicts require resolution",
            progress.conflicts
        ));
        output.partial = true;
    }
    Ok(output)
}
