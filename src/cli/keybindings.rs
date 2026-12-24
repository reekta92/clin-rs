use super::KeybindsCmd;
use super::context::CommandContext;
use super::output::Output;
use crate::config::{KeybindPreset, document};
use crate::keybinds::PresetBindings;
use crate::keybinds::{KeyCombo, Keybinds, KeybindsToml};
use crate::operation::{ErrorCode, OperationError};
use anyhow::Result;
use serde_json::json;

fn invalid(error: impl std::fmt::Display) -> anyhow::Error {
    OperationError::new(ErrorCode::InvalidInput, error.to_string()).into()
}

pub(super) fn run(
    context: &CommandContext,
    preset: Option<KeybindPreset>,
    action: KeybindsCmd,
) -> Result<Output> {
    let preset = preset.unwrap_or(context.config.core.keybind_preset);
    let paths = crate::paths::discover(context.config_path.clone())?;
    let path = paths
        .config_dir()
        .join("keybinds")
        .join(format!("{preset}.toml"));
    match action {
        KeybindsCmd::Get { scope, action } => {
            let source = document::read_source(&path)?.unwrap_or_default();
            let mut warnings = Vec::new();
            let keybinds = Keybinds::parse_layered(&source, preset.base_keybinds(), &mut warnings)
                .map_err(invalid)?;
            let all = serde_json::to_value(keybinds.to_toml())?;
            let bindings = match scope.as_deref() {
                Some(scope) => {
                    let bindings = all.get(scope).ok_or_else(|| {
                        OperationError::new(ErrorCode::NotFound, "Unknown keybinding scope.")
                    })?;
                    if let Some(action) = action {
                        bindings.get(action).cloned().ok_or_else(|| {
                            OperationError::new(
                                ErrorCode::NotFound,
                                "Action has no configured bindings.",
                            )
                        })?
                    } else {
                        bindings.clone()
                    }
                }
                None => all,
            };
            let complete = warnings.is_empty();
            let mut output = Output::new(
                json!({"path": path, "preset": preset, "bindings": bindings, "complete": complete}),
                format!("{}\n", serde_json::to_string_pretty(&bindings)?),
            )?;
            output.partial = !complete;
            output.warnings = warnings;
            Ok(output)
        }
        KeybindsCmd::Export => {
            let source = document::read_source(&path)?.unwrap_or_default();
            let mut warnings = Vec::new();
            let keybinds = Keybinds::parse_layered(&source, preset.base_keybinds(), &mut warnings)
                .map_err(invalid)?;
            let bindings = keybinds.to_toml();
            let mut output = Output::new(
                json!({"path": path, "preset": preset, "bindings": bindings, "complete": warnings.is_empty()}),
                toml::to_string_pretty(&bindings)?,
            )?;
            output.partial = !warnings.is_empty();
            output.warnings = warnings;
            Ok(output)
        }
        KeybindsCmd::Reset { yes } => {
            if !yes {
                return Err(invalid("Keybinding reset requires --yes."));
            }
            let locked = document::ConfigFile::lock(&path, false)?;
            let before = document::read_source(&locked.path)?;
            let source = toml::to_string_pretty(&preset.base_keybinds().to_toml())?;
            let changed = locked.publish(before.as_deref(), &source)?;
            Output::new(
                json!({"path": locked.path, "preset": preset, "changed": changed, "persisted": true}),
                "Keybindings reset\n",
            )
        }
        KeybindsCmd::Set {
            scope,
            action,
            keys,
        } => {
            if keys.iter().any(|key| KeyCombo::parse(key).is_none()) {
                return Err(invalid("Invalid key combination."));
            }
            let mut edit = toml_edit::DocumentMut::new();
            let item = document::item(&toml::Value::Array(
                keys.into_iter().map(toml::Value::String).collect(),
            ))?;
            document::set_item(
                edit.as_table_mut(),
                &[scope.clone(), action.clone()],
                Some(item.clone()),
            )?;
            let requested: KeybindsToml = toml::from_str(&edit.to_string()).map_err(invalid)?;
            if serde_json::to_value(requested)?
                .get(&scope)
                .and_then(|scope| scope.get(&action))
                .is_none()
            {
                return Err(invalid("Unknown keybinding scope or action."));
            }
            let locked = document::ConfigFile::lock(&path, false)?;
            let before = document::read_source(&locked.path)?;
            let mut edit: toml_edit::DocumentMut =
                before.as_deref().unwrap_or("").parse().map_err(invalid)?;
            document::set_item(edit.as_table_mut(), &[scope, action], Some(item))?;
            let source = edit.to_string();
            let mut warnings = Vec::new();
            Keybinds::parse_layered(&source, preset.base_keybinds(), &mut warnings)
                .map_err(invalid)?;
            if !warnings.is_empty() {
                return Err(invalid(warnings.join("; ")));
            }
            let changed = locked.publish(before.as_deref(), &source)?;
            Output::new(
                json!({"path": locked.path, "preset": preset, "changed": changed, "persisted": true}),
                "Keybindings saved\n",
            )
        }
    }
}
