//! Explicit configuration coordination, baseline checks, and permission-preserving publication.
use super::ClinConfig;
use crate::operation::{ErrorCode, OperationError};
use anyhow::{Context, Result};
use std::fs;
use std::path::{Path, PathBuf};

pub(crate) fn read_source(path: &Path) -> Result<Option<String>> {
    match crate::storage::documents::read_bounded_text(path, 16 * 1024 * 1024) {
        Ok(source) => Ok(Some(source)),
        Err(error)
            if error
                .downcast_ref::<std::io::Error>()
                .is_some_and(|error| error.kind() == std::io::ErrorKind::NotFound) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

pub(crate) fn identity(path: &Path) -> Result<PathBuf> {
    match fs::canonicalize(path) {
        Ok(path) => Ok(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Ok(std::path::absolute(path)?)
        }
        Err(error) => Err(error.into()),
    }
}

pub(crate) struct ConfigFile {
    pub path: PathBuf,
    file: fs::File,
}

impl Drop for ConfigFile {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

impl ConfigFile {
    pub fn lock(path: &Path, wait: bool) -> Result<Self> {
        let path = identity(path)?;
        let parent = path.parent().context("config has no parent")?;
        fs::create_dir_all(parent)?;
        let path = parent
            .canonicalize()?
            .join(path.file_name().context("config has no filename")?);
        let lock_path = path.with_file_name(format!(
            ".{}.lock",
            path.file_name()
                .context("config has no filename")?
                .to_string_lossy()
        ));
        match fs::symlink_metadata(&lock_path) {
            Ok(metadata) if !metadata.is_file() || metadata.file_type().is_symlink() => {
                return Err(OperationError::new(
                    ErrorCode::InvalidInput,
                    "Config lock must be a regular non-symlink file.",
                )
                .into());
            }
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
        let mut options = fs::OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options.open(lock_path)?;
        if wait {
            file.lock().context("failed to coordinate config loading")?;
        } else {
            file.try_lock()
                .context("another config write is in progress")?;
        }
        Ok(Self { path, file })
    }

    pub fn publish(&self, expected: Option<&str>, source: &str) -> Result<bool> {
        let current = read_source(&self.path)?;
        if current.as_deref() != expected {
            return Err(OperationError::new(
                ErrorCode::StaleRevision,
                "Configuration changed; reload it before saving. Local changes retained.",
            )
            .into());
        }
        if current.as_deref() == Some(source) {
            return Ok(false);
        }
        if current.is_some() {
            if fs::metadata(&self.path)?.permissions().readonly() {
                return Err(OperationError::new(
                    ErrorCode::PermissionDenied,
                    "Configuration is read-only.",
                )
                .into());
            }
            crate::fsutil::atomic_write_preserving_permissions(&self.path, source.as_bytes())?;
        } else {
            crate::fsutil::atomic_create(&self.path, source.as_bytes())?;
        }
        Ok(true)
    }
}

pub(crate) fn validate(source: &str) -> Result<ClinConfig> {
    let config =
        ClinConfig::parse_config(source.to_owned(), None, &mut Vec::new()).map_err(|error| {
            OperationError::new(
                ErrorCode::InvalidInput,
                format!("Invalid configuration: {error:#}"),
            )
        })?;
    let errors = config.validate();
    if !errors.is_empty() {
        return Err(OperationError::new(
            ErrorCode::InvalidInput,
            format!("Invalid configuration: {}", errors.join("; ")),
        )
        .into());
    }
    Ok(config)
}

pub(crate) fn item(value: &toml::Value) -> Result<toml_edit::Item> {
    let wrapper = std::collections::BTreeMap::from([("value", value)]);
    toml_edit::ser::to_document(&wrapper)?
        .remove("value")
        .context("serialized value missing")
}

pub(crate) fn lookup<'a>(value: &'a toml::Value, path: &[String]) -> Option<&'a toml::Value> {
    path.iter().try_fold(value, |value, key| value.get(key))
}

pub(crate) fn set_item(
    table: &mut dyn toml_edit::TableLike,
    path: &[String],
    value: Option<toml_edit::Item>,
) -> Result<()> {
    let Some((key, rest)) = path.split_first() else {
        return Err(OperationError::new(ErrorCode::InvalidInput, "Config key is empty.").into());
    };
    if rest.is_empty() {
        if let Some(value) = value {
            if let Some(existing) = table.get_mut(key) {
                super::merge::merge_edit_item(existing, value);
            } else {
                table.insert(key, value);
            }
        } else {
            table.remove(key);
        }
        return Ok(());
    }
    if !table.contains_key(key) {
        if value.is_none() {
            return Ok(());
        }
        table.insert(key, toml_edit::Item::Table(toml_edit::Table::new()));
    }
    let child = table
        .get_mut(key)
        .and_then(toml_edit::Item::as_table_like_mut)
        .ok_or_else(|| {
            OperationError::new(
                ErrorCode::InvalidInput,
                "Config path traverses a non-table value.",
            )
        })?;
    set_item(child, rest, value)
}

pub(crate) fn merge_changes(
    document: &mut toml_edit::DocumentMut,
    baseline: Option<&ClinConfig>,
    current: &ClinConfig,
    desired: &ClinConfig,
) -> Result<()> {
    let baseline = baseline.map(toml::Value::try_from).transpose()?;
    let current = toml::Value::try_from(current)?;
    let desired = toml::Value::try_from(desired)?;
    let mut changes = Vec::new();
    collect_changes(
        baseline.as_ref(),
        Some(&desired),
        baseline.is_some(),
        &mut Vec::new(),
        &mut changes,
    );
    for (path, desired) in changes {
        if let Some(baseline) = &baseline {
            let current = lookup(&current, &path);
            if current != lookup(baseline, &path) && current != desired.as_ref() {
                let mut error = OperationError::new(
                    ErrorCode::StaleRevision,
                    format!(
                        "Configuration field {} changed; reload before saving. Local changes retained.",
                        path.join(".")
                    ),
                );
                error.details = serde_json::json!({"key": path.join(".")});
                return Err(error.into());
            }
        }
        set_item(
            document.as_table_mut(),
            &path,
            desired.as_ref().map(item).transpose()?,
        )?;
    }
    Ok(())
}

fn collect_changes(
    baseline: Option<&toml::Value>,
    desired: Option<&toml::Value>,
    tracked: bool,
    path: &mut Vec<String>,
    changes: &mut Vec<(Vec<String>, Option<toml::Value>)>,
) {
    if tracked && baseline == desired {
        return;
    }
    if let Some(toml::Value::Table(table)) = baseline
        && desired.is_none()
    {
        // Omitted default sections remove known fields, preserving unknown source fields.
        for (key, value) in table {
            path.push(key.clone());
            collect_changes(Some(value), None, tracked, path, changes);
            path.pop();
        }
        return;
    }
    if let Some(toml::Value::Table(table)) = desired
        && baseline.is_none_or(toml::Value::is_table)
    {
        let mut keys: std::collections::BTreeSet<_> = table.keys().cloned().collect();
        if let Some(toml::Value::Table(baseline)) = baseline {
            keys.extend(baseline.keys().cloned());
        }
        for key in keys {
            path.push(key.clone());
            collect_changes(
                baseline.and_then(|value| value.get(&key)),
                table.get(&key),
                tracked,
                path,
                changes,
            );
            path.pop();
        }
    } else {
        changes.push((path.clone(), desired.cloned()));
    }
}
