use super::ConfigCmd;
use super::output::Output;
use crate::config::{ClinConfig, document};
use crate::operation::{ErrorCode, OperationError};
use anyhow::Result;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

fn invalid(message: impl std::fmt::Display) -> anyhow::Error {
    OperationError::new(ErrorCode::InvalidInput, message.to_string()).into()
}

fn key_path(key: &str) -> Result<Vec<String>> {
    let path: Vec<_> = key.split('.').map(str::to_owned).collect();
    if path.iter().any(|part| {
        part.is_empty()
            || !part
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
    }) {
        return Err(invalid(
            "Config keys use dot-separated names containing letters, digits, or underscores. Set named maps and arrays through their owning key.",
        ));
    }
    Ok(path)
}

fn lookup<'a>(value: &'a Value, path: &[String]) -> Option<&'a Value> {
    path.iter().try_fold(value, |value, key| value.get(key))
}

fn known_fields(requested: &Value, effective: &Value) -> bool {
    match requested {
        Value::Object(object) => object.iter().all(|(key, value)| {
            effective
                .get(key)
                .is_some_and(|effective| known_fields(value, effective))
        }),
        Value::Array(array) => array.iter().enumerate().all(|(index, value)| {
            effective
                .get(index)
                .is_some_and(|effective| known_fields(value, effective))
        }),
        _ => true,
    }
}

pub(super) fn run(config_path: Option<PathBuf>, action: ConfigCmd) -> Result<Output> {
    let explicit = config_path.is_some();
    let path = config_path.map_or_else(ClinConfig::config_path, Ok)?;
    if matches!(action, ConfigCmd::Path) {
        return Output::new(json!({"path": path}), format!("{}\n", path.display()));
    }
    match action {
        ConfigCmd::Get { key } => {
            let config = ClinConfig::read_existing(&path, !explicit)?;
            let effective = serde_json::to_value(config)?;
            let value = match &key {
                Some(key) => lookup(&effective, &key_path(key)?)
                    .cloned()
                    .ok_or_else(|| {
                        OperationError::new(ErrorCode::NotFound, "Config key is unknown or unset.")
                    })?,
                None => effective,
            };
            Output::new(
                json!({"path": path, "key": key, "value": value}),
                format!("{}\n", serde_json::to_string_pretty(&value)?),
            )
        }
        ConfigCmd::Validate => {
            ClinConfig::read_existing(&path, !explicit)?;
            Output::new(
                json!({"path": path, "valid": true, "exists": path.try_exists()?}),
                "Configuration valid\n",
            )
        }
        ConfigCmd::Set { key, value } => update(&path, explicit, &key, Some(&value)),
        ConfigCmd::Unset { key } => update(&path, explicit, &key, None),
        ConfigCmd::Reset { yes } => {
            if !yes {
                return Err(invalid("Config reset requires --yes."));
            }
            let locked = document::ConfigFile::lock(&path, false)?;
            let before = document::read_source(&locked.path)?;
            let source = crate::config::default_config_content();
            document::validate(&source)?;
            let changed = locked.publish(before.as_deref(), &source)?;
            Output::new(
                json!({"path": locked.path, "changed": changed, "persisted": true}),
                "Configuration reset\n",
            )
        }
        ConfigCmd::Edit => edit(&path, explicit),
        ConfigCmd::Path => unreachable!("config path dispatched above"),
    }
}

fn update(path: &Path, explicit: bool, key: &str, input: Option<&str>) -> Result<Output> {
    let keys = key_path(key)?;
    let locked = document::ConfigFile::lock(path, false)?;
    ClinConfig::read_existing(&locked.path, !explicit)?;
    let before = document::read_source(&locked.path)?;
    let mut document: toml_edit::DocumentMut =
        before.as_deref().unwrap_or("").parse().map_err(invalid)?;
    let requested = input
        .map(|input| {
            if input.len() > super::input::MAX_TEXT_BYTES {
                return Err(invalid("Config value exceeds the text input limit."));
            }
            serde_json::from_str::<Value>(input).map_err(invalid)
        })
        .transpose()?;
    let item = requested
        .as_ref()
        .map(|value| {
            let value = toml::Value::try_from(value).map_err(invalid)?;
            crate::config::document::item(&value)
        })
        .transpose()?;
    crate::config::document::set_item(document.as_table_mut(), &keys, item)?;
    let source = document.to_string();
    let config = document::validate(&source)?;
    let effective = serde_json::to_value(config)?;
    if let Some(requested) = &requested
        && !lookup(&effective, &keys).is_some_and(|value| known_fields(requested, value))
    {
        return Err(invalid("Config key or a nested field is unknown."));
    }
    let changed = if before.is_none() && source.is_empty() {
        false
    } else {
        locked.publish(before.as_deref(), &source)?
    };
    Output::new(
        json!({"path": locked.path, "key": key, "value": lookup(&effective, &keys), "changed": changed, "persisted": true}),
        format!("{key}\n"),
    )
}

fn edit(path: &Path, explicit: bool) -> Result<Output> {
    let before = document::read_source(path)?;
    if explicit && before.is_none() {
        return Err(std::io::Error::from(std::io::ErrorKind::NotFound).into());
    }
    let editor = before
        .as_deref()
        .and_then(|source| document::validate(source).ok())
        .and_then(|config| config.editor.external_command)
        .or_else(|| std::env::var("VISUAL").ok())
        .or_else(|| std::env::var("EDITOR").ok())
        .ok_or_else(|| {
            invalid("Set editor.external_command, VISUAL, or EDITOR before using config edit.")
        })?;
    let initial = before
        .clone()
        .unwrap_or_else(crate::config::default_config_content);
    super::input::edit_source(
        "toml",
        &initial,
        &editor,
        &path.to_string_lossy(),
        |source| {
            document::validate(&source)?;
            let locked = document::ConfigFile::lock(path, false)?;
            let changed = locked.publish(before.as_deref(), &source)?;
            Output::new(
                json!({"path": locked.path, "changed": changed, "persisted": true}),
                "Configuration saved\n",
            )
        },
    )
}
