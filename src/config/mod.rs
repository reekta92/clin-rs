use parking_lot::RwLock;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use anyhow::{Context, Result};

#[cfg(test)]
use parking_lot::Mutex;

pub mod custom_themes;
pub(crate) mod document;
pub mod merge;
pub mod path;
mod retired;
pub mod structs;
pub mod types;
pub mod vaults;

pub use {custom_themes::*, merge::*, path::*, structs::*, types::*};

pub mod themes;

// ── Path overrides ──────────────────────────────────────────────────────────

static CONFIG_PATH_OVERRIDE: RwLock<Option<PathBuf>> = RwLock::new(None);

#[cfg(test)]
pub(crate) static CONFIG_TEST_MUTEX: Mutex<()> = Mutex::new(());

#[cfg(test)]
pub struct ConfigTestGuard {
    _lock: parking_lot::MutexGuard<'static, ()>,
    _profile: tempfile::TempDir,
}

#[cfg(test)]
impl ConfigTestGuard {
    pub fn lock() -> Self {
        let lock = CONFIG_TEST_MUTEX.lock();
        let profile = tempfile::tempdir().expect("isolated test config directory");
        set_config_path_override(profile.path().join("config.toml"));
        Self {
            _lock: lock,
            _profile: profile,
        }
    }
}

#[cfg(test)]
impl Drop for ConfigTestGuard {
    fn drop(&mut self) {
        *CONFIG_PATH_OVERRIDE.write() = None;
    }
}
/// Set (or reset) the config path override. Normally called once at startup
/// from the parsed `--config` value. Tests may call it multiple times under
/// [`CONFIG_TEST_MUTEX`].
pub fn set_config_path_override(path: PathBuf) {
    *CONFIG_PATH_OVERRIDE.write() = Some(path);
}

static STORAGE_PATH_OVERRIDE: OnceLock<Option<PathBuf>> = OnceLock::new();

/// Set once at startup from the parsed `--vault` value. No-op on later calls.
pub fn set_storage_path_override(path: PathBuf) {
    let _ = STORAGE_PATH_OVERRIDE.set(Some(path));
}

/// Effective storage-path override for this run, if `--vault` was passed.
fn storage_path_override() -> Option<PathBuf> {
    STORAGE_PATH_OVERRIDE.get().and_then(|opt| opt.clone())
}

/// Platform-aware config directory.
///
/// macOS: `~/.config/clin/` (XDG convention for CLI/TUI apps).
/// Linux/Windows: `ProjectDirs::config_dir()` (standard).
pub(crate) fn clin_config_dir() -> Result<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var("HOME").context("HOME environment variable not set")?;
        Ok(PathBuf::from(home).join(".config").join("clin"))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let proj_dirs = directories::ProjectDirs::from("com", "clin", "clin")
            .context("could not determine config directory")?;
        Ok(proj_dirs.config_dir().to_path_buf())
    }
}
/// Whether this process received a `--vault` override.
pub(crate) fn has_storage_path_override() -> bool {
    storage_path_override().is_some()
}

// ── ClinConfig impl ─────────────────────────────────────────────────────────

fn write_config_file(config_path: &Path) -> Result<()> {
    if let Some(parent) = config_path.parent() {
        fs::create_dir_all(parent).context("failed to create config directory")?;
    }
    let content = merge::default_config_content();
    #[cfg(unix)]
    crate::fsutil::atomic_write_with_mode(config_path, content.as_bytes(), 0o600)
        .context("failed to write config file")?;
    #[cfg(not(unix))]
    crate::fsutil::atomic_write_str(config_path, &content)
        .context("failed to write config file")?;
    Ok(())
}

impl ClinConfig {
    /// Returns true if key sequences are enabled: either explicitly via config
    /// or because the active keybind preset uses multi-key sequences.
    pub fn sequences_enabled(&self) -> bool {
        self.core.enable_key_sequences || self.core.keybind_preset.uses_sequences()
    }
    /// Returns true if count-prefix is enabled for the active keybind preset
    /// (Vim and Helix only — matching `:q`/`gg`/`ge` count semantics).
    pub fn counts_enabled(&self) -> bool {
        matches!(
            self.core.keybind_preset,
            KeybindPreset::Vim | KeybindPreset::Helix
        )
    }

    pub fn config_path() -> Result<PathBuf> {
        if let Some(p) = CONFIG_PATH_OVERRIDE.read().as_ref() {
            return Ok(p.clone());
        }
        Ok(clin_config_dir()?.join("config.toml"))
    }

    /// Default vault location: `<Documents>/clin Vault`.
    ///
    /// Resolves Documents via XDG user dirs (Linux), `~/Documents` (macOS) or the
    /// known folder (Windows); falls back to `$HOME/Documents` when unresolvable.
    pub fn default_storage_path() -> Result<PathBuf> {
        let user_dirs =
            directories::UserDirs::new().context("could not determine home directory")?;
        let documents = user_dirs
            .document_dir()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| user_dirs.home_dir().join("Documents"));
        Ok(documents.join("clin Vault"))
    }

    pub fn load() -> (Result<Self>, Vec<String>) {
        let mut warnings = Vec::new();
        let res = Self::load_inner(&mut warnings);
        (res, warnings)
    }

    fn load_inner(warnings: &mut Vec<String>) -> Result<Self> {
        let locked = document::ConfigFile::lock(&Self::config_path()?, true)?;
        let mut config = Self::load_at(&locked.path, warnings)?;
        config.saved_source = Some((locked.path.clone(), document::read_source(&locked.path)?));
        Ok(config)
    }

    fn load_at(config_path: &Path, warnings: &mut Vec<String>) -> Result<Self> {
        if !config_path.exists() {
            if let Some(parent) = config_path.parent() {
                fs::create_dir_all(parent).context("failed to create config directory")?;
            }
            // macOS migration: if old Library/Application Support config exists, move to new location
            #[cfg(target_os = "macos")]
            {
                let old_proj_dirs = directories::ProjectDirs::from("com", "clin", "clin")
                    .ok_or_else(|| anyhow::anyhow!("no home dir"))?;
                let old_config_dir = old_proj_dirs.config_dir();
                let old_config_path = old_config_dir.join("config.toml");
                if old_config_path.exists() {
                    // Copy entire old config dir contents to new location
                    if let Ok(entries) = std::fs::read_dir(old_config_dir) {
                        for entry in entries.flatten() {
                            let dest = config_path.parent().unwrap().join(entry.file_name());
                            if !dest.exists() {
                                let _ = std::fs::copy(entry.path(), &dest);
                            }
                        }
                    }
                }
            }

            #[cfg(target_os = "macos")]
            let graf_path = {
                let old_pd = directories::ProjectDirs::from("com", "clin", "clin")
                    .ok_or_else(|| anyhow::anyhow!("no home dir"))?;
                old_pd.config_dir().join("graf.toml")
            };
            #[cfg(not(target_os = "macos"))]
            let graf_path = {
                let proj_dirs = directories::ProjectDirs::from("com", "clin", "clin")
                    .ok_or_else(|| anyhow::anyhow!("no home dir"))?;
                proj_dirs.config_dir().join("graf.toml")
            };
            let mut config = Self::default();

            if graf_path.exists() {
                if let Ok(content) = fs::read_to_string(&graf_path)
                    && let Ok(graf_config) = toml::from_str::<merge::GrafConfigOnly>(&content)
                {
                    config.graf.visual = graf_config.visual;
                    config.graf.physics = graf_config.physics;
                    config.graf.interaction = graf_config.interaction;
                    config.ui = graf_config.ui;
                    config.graf.filter = graf_config.filter;
                    config.graf.search = graf_config.search;
                }
                if let Err(e) = fs::rename(&graf_path, graf_path.with_extension("toml.migrated")) {
                    warnings.push(format!("graf path migration rename failed: {e}"));
                }
            }

            write_config_file(config_path)?;
            return Ok(config);
        }

        let content = fs::read_to_string(config_path).context("failed to read config")?;
        Self::parse_config(content, Some(config_path), warnings)
    }

    /// Load configuration without creating files, persisting migrations, or falling back
    /// after a parse failure. Only a missing default path may use in-memory defaults.
    pub fn read_existing(path: &Path, allow_missing: bool) -> Result<Self> {
        let source = document::read_source(path)?;
        if source.is_none() && !allow_missing {
            return Err(std::io::Error::from(std::io::ErrorKind::NotFound).into());
        }
        let mut config = document::validate(source.as_deref().unwrap_or(""))?;
        config.saved_source = Some((document::identity(path)?, source));
        Ok(config)
    }

    fn parse_config(
        mut content: String,
        migration_path: Option<&Path>,
        warnings: &mut Vec<String>,
    ) -> Result<Self> {
        let mut document: toml_edit::DocumentMut =
            content.parse().context("failed to parse config")?;
        if retired::remove_retired_options(&mut document) {
            content = document.to_string();
            if let Some(config_path) = migration_path {
                match crate::fsutil::atomic_write(config_path, content.as_bytes()) {
                Ok(()) => warnings.push("Removed retired backup/encryption options and title-to-filename syncing. Ordinary saves now keep filenames stable; legacy encrypted data and keys remain untouched.".into()),
                Err(error) => warnings.push(format!("Retired settings ignored, but config cleanup failed: {error:#}")),
                }
            }
        }
        // Check if the original config had hint_bar_style = "accent" (migration scan)
        let had_accent = {
            let mut found = false;
            for line in content.lines() {
                let trimmed = line.trim();
                if trimmed.starts_with("hint_bar_style")
                    && let Some(rhs) = trimmed.split('=').nth(1)
                    && rhs.trim().trim_matches('"').trim() == "accent"
                {
                    found = true;
                    break;
                }
            }
            found
        };

        // Phase E: Migration (visual.notes_layout -> default_view, and flat graf/list/editor keys to nested namespaces)
        let mut value: toml::Value =
            toml::from_str(&content).context("failed to parse config for migration")?;
        let mut changed = false;
        let mut core_table = toml::value::Table::new();
        let core_legacy_keys = [
            "storage_path",
            "previous_storage_path",
            "mouse_enabled",
            "default_folder",
            "confirm_on_delete",
            "confirm_on_quit",
        ];
        if let Some(root) = value.as_table_mut() {
            for key in &core_legacy_keys {
                if let Some(v) = root.remove(*key) {
                    core_table.insert(key.to_string(), v);
                    changed = true;
                }
            }
        }
        if !core_table.is_empty()
            && let Some(root) = value.as_table_mut()
        {
            if let Some(existing_core) = root.get_mut("core").and_then(|c| c.as_table_mut()) {
                for (k, v) in core_table {
                    existing_core.insert(k, v);
                }
            } else {
                root.insert("core".to_string(), toml::Value::Table(core_table));
            }
        }

        let mut ui_table = toml::value::Table::new();
        if let Some(root) = value.as_table_mut() {
            if let Some(theme) = root.remove("theme") {
                if let Some(t) = theme.as_table() {
                    for (k, v) in t {
                        ui_table.insert(k.clone(), v.clone());
                    }
                }
                changed = true;
            }
            if let Some(display) = root.remove("display") {
                if let Some(d) = display.as_table() {
                    for (k, v) in d {
                        ui_table.insert(k.clone(), v.clone());
                    }
                }
                changed = true;
            }
        }
        if !ui_table.is_empty()
            && let Some(root) = value.as_table_mut()
        {
            if let Some(existing_ui) = root.get_mut("ui").and_then(|u| u.as_table_mut()) {
                for (k, v) in ui_table {
                    existing_ui.insert(k, v);
                }
            } else {
                root.insert("ui".to_string(), toml::Value::Table(ui_table));
            }
        }

        if let Some(visual) = value.get_mut("visual").and_then(|v| v.as_table_mut())
            && let Some(notes_layout) = visual.remove("notes_layout")
            && value.get("default_view").is_none()
            && let Some(root) = value.as_table_mut()
        {
            root.insert("default_view".to_string(), notes_layout);
            changed = true;
        }
        // Migrate graf.filter.max_nodes -> graf.max_node
        if let Some(graf) = value.get_mut("graf").and_then(|g| g.as_table_mut())
            && let Some(filter) = graf.get_mut("filter").and_then(|f| f.as_table_mut())
            && let Some(max_nodes) = filter.remove("max_nodes")
            && graf.get("max_node").is_none()
        {
            graf.insert("max_node".to_string(), max_nodes);
            changed = true;
        }

        let mut editor_table = toml::value::Table::new();
        if let Some(root) = value.as_table_mut() {
            if let Some(v) = root.remove("external_editor") {
                editor_table.insert("external_command".to_string(), v);
                changed = true;
            }
            if let Some(v) = root.remove("external_editor_enabled") {
                editor_table.insert("external_enabled".to_string(), v);
                changed = true;
            }
            if let Some(v) = root.remove("editor_preview_enabled") {
                editor_table.insert("preview_enabled".to_string(), v);
                changed = true;
            }
            if let Some(v) = root.remove("show_line_numbers") {
                editor_table.insert("show_line_numbers".to_string(), v);
                changed = true;
            }
        }
        if !editor_table.is_empty()
            && let Some(root) = value.as_table_mut()
        {
            if let Some(existing_editor) = root.get_mut("editor").and_then(|e| e.as_table_mut()) {
                for (k, v) in editor_table {
                    existing_editor.insert(k, v);
                }
            } else {
                root.insert("editor".to_string(), toml::Value::Table(editor_table));
            }
            changed = true;
        }

        let mut list_table = toml::value::Table::new();
        let list_legacy_keys = [
            ("preview_enabled", "preview_enabled"),
            ("preview_position", "preview_position"),
            ("date_format", "date_format"),
            ("list_density", "density"),
            ("show_file_size", "show_file_size"),
            ("default_view", "default_view"),
            ("default_sort_field", "default_sort_field"),
            ("default_sort_order", "default_sort_order"),
            ("pinned_on_top", "pinned_on_top"),
        ];
        if let Some(root) = value.as_table_mut() {
            for (old_key, new_key) in &list_legacy_keys {
                if let Some(v) = root.remove(*old_key) {
                    list_table.insert(new_key.to_string(), v);
                    changed = true;
                }
            }
        }
        if !list_table.is_empty()
            && let Some(root) = value.as_table_mut()
        {
            if let Some(existing_list) = root.get_mut("list").and_then(|l| l.as_table_mut()) {
                for (k, v) in list_table {
                    existing_list.insert(k, v);
                }
            } else {
                root.insert("list".to_string(), toml::Value::Table(list_table));
            }
        }

        if let Some(list) = value.get_mut("list").and_then(toml::Value::as_table_mut)
            && let Some(legacy) = list.remove("show_all_files")
        {
            if legacy.as_bool() == Some(true) {
                list.entry("file_extensions")
                    .or_insert_with(|| toml::Value::Array(vec![toml::Value::String("all".into())]));
            }
            changed = true;
        }

        let mut graf_addons = toml::value::Table::new();
        if let Some(root) = value.as_table_mut() {
            // Legacy graf.toml keys at top level moved into [graf]. Top-level
            // [search] now also holds note-search options (exclude), so only
            // the legacy graph-layout keys move and the rest stay in place.
            if let Some(search) = root.get_mut("search").and_then(|s| s.as_table_mut()) {
                let mut legacy = toml::value::Table::new();
                for key in ["max_results", "max_visible"] {
                    if let Some(v) = search.remove(key) {
                        legacy.insert(key.to_string(), v);
                        changed = true;
                    }
                }
                if !legacy.is_empty() {
                    graf_addons.insert("search".to_string(), toml::Value::Table(legacy));
                }
                if search.is_empty() {
                    root.remove("search");
                }
            }
            if let Some(v) = root.remove("graph_preview_enabled") {
                graf_addons.insert("preview_enabled".to_string(), v);
                changed = true;
            }
        }

        let graf_keys = ["visual", "physics", "interaction", "filter"];
        for key in &graf_keys {
            if let Some(val) = value.as_table_mut().and_then(|t| t.remove(*key)) {
                graf_addons.insert(key.to_string(), val);
                changed = true;
            }
        }
        if !graf_addons.is_empty()
            && let Some(root) = value.as_table_mut()
        {
            if let Some(existing_graf) = root.get_mut("graf").and_then(|g| g.as_table_mut()) {
                for (k, v) in graf_addons {
                    existing_graf.insert(k, v);
                }
            } else {
                root.insert("graf".to_string(), toml::Value::Table(graf_addons));
            }
        }

        // State migration: extract machine state from config and persist to state.json.
        let mut state_changed = false;
        if let Some(root) = value.as_table_mut() {
            // -- previous_storage_path -> state.json storage_migration --
            let core_prev = root
                .get_mut("core")
                .and_then(|c| c.as_table_mut())
                .and_then(|t| t.remove("previous_storage_path"));
            if let Some(toml::Value::String(prev_path_str)) = &core_prev {
                let prev_path = std::path::PathBuf::from(prev_path_str);
                let target_path = match root
                    .get("core")
                    .and_then(|c| c.as_table())
                    .and_then(|t| t.get("storage_path"))
                {
                    Some(toml::Value::String(p)) => crate::config::path::expand_path(p),
                    _ => Self::default_storage_path()?,
                };
                if let Some(config_path) = migration_path
                    && let Ok(paths) = crate::paths::AppPaths::discover(config_path.to_path_buf())
                {
                    let state_path = paths.state_path();
                    if let Err(e) = crate::local_state::LocalState::update(&state_path, |s| {
                        if s.storage_migration.is_none() {
                            s.storage_migration = Some(crate::local_state::StorageMigrationState {
                                previous_path: prev_path,
                                target_path,
                            });
                        }
                        // Conflicting record: leave untouched
                        Ok(())
                    }) {
                        warnings.push(format!("Failed to persist local state: {e}"));
                    }
                }
                state_changed = true;
            }

            // -- expanded_folders -> state.json per-vault --
            let list_expanded = root
                .get_mut("list")
                .and_then(|l| l.as_table_mut())
                .and_then(|t| t.remove("expanded_folders"));
            if let Some(toml::Value::Array(folders)) = &list_expanded {
                let folder_set: std::collections::BTreeSet<String> = folders
                    .iter()
                    .filter_map(|v| match v {
                        toml::Value::String(s) => Some(s.clone()),
                        _ => None,
                    })
                    .collect();
                if !folder_set.is_empty() {
                    let storage_path = match root
                        .get("core")
                        .and_then(|c| c.as_table())
                        .and_then(|t| t.get("storage_path"))
                    {
                        Some(toml::Value::String(p)) => crate::config::path::expand_path(p),
                        _ => Self::default_storage_path()?,
                    };
                    if let Ok(vault_id) = crate::local_state::vault_identity_path(&storage_path) {
                        let vault_key = vault_id.to_string_lossy().into_owned();
                        if let Some(config_path) = migration_path
                            && let Ok(paths) =
                                crate::paths::AppPaths::discover(config_path.to_path_buf())
                        {
                            let state_path = paths.state_path();
                            if let Err(e) =
                                crate::local_state::LocalState::update(&state_path, |s| {
                                    let vault = s.vaults.entry(vault_key).or_default();
                                    if vault.expanded_folders.is_empty() {
                                        vault.expanded_folders = folder_set.clone();
                                    }
                                    // Non-empty existing set: keep it (already have state)
                                    Ok(())
                                })
                            {
                                warnings.push(format!("Failed to persist local state: {e}"));
                            }
                        }
                    }
                }
                state_changed = true;
            }
        }
        // Feature toggles migration: consolidate per-section `enabled` flags
        // into a single `[features]` table. Runs once — only when `[features]`
        // is absent from the parsed document.
        if let Some(root) = value.as_table_mut()
            && root.get("features").is_none()
        {
            let defaults = FeaturesConfig::default();
            let images = root
                .get("image")
                .and_then(|s| s.as_table())
                .and_then(|t| t.get("enabled"))
                .and_then(|v| v.as_bool())
                .map(|b| {
                    if b {
                        FeatureState::Enabled
                    } else {
                        FeatureState::Disabled
                    }
                })
                .unwrap_or(defaults.images);
            let goals = root
                .get("goals")
                .and_then(|s| s.as_table())
                .and_then(|t| t.get("enabled"))
                .and_then(|v| v.as_bool())
                .map(|b| {
                    if b {
                        FeatureState::Enabled
                    } else {
                        FeatureState::Disabled
                    }
                })
                .unwrap_or(defaults.goals);
            let calendar = root
                .get("list")
                .and_then(|s| s.as_table())
                .and_then(|t| t.get("calendar_enabled"))
                .and_then(|v| v.as_bool())
                .map(|b| {
                    if b {
                        FeatureState::Enabled
                    } else {
                        FeatureState::Disabled
                    }
                })
                .unwrap_or(defaults.calendar);
            let smart_folders = root
                .get("list")
                .and_then(|s| s.as_table())
                .and_then(|t| t.get("smart_folders_enabled"))
                .and_then(|v| v.as_bool())
                .map(|b| {
                    if b {
                        FeatureState::Enabled
                    } else {
                        FeatureState::Disabled
                    }
                })
                .unwrap_or(defaults.smart_folders);

            let mut features = toml::value::Table::new();
            for (k, v) in [
                ("graph_view", defaults.graph_view),
                ("canvas_view", defaults.canvas_view),
                ("draw_view", defaults.draw_view),
                ("outline_view", defaults.outline_view),
                ("help_view", defaults.help_view),
                ("tags", defaults.tags),
                ("trash", defaults.trash),
                ("subnotes", defaults.subnotes),
                ("templates", defaults.templates),
                ("import", defaults.import),
                ("images", images),
                ("goals", goals),
                ("calendar", calendar),
                ("smart_folders", smart_folders),
            ] {
                features.insert(
                    k.to_string(),
                    match v {
                        FeatureState::Enabled => toml::Value::Boolean(true),
                        FeatureState::Disabled => toml::Value::Boolean(false),
                        FeatureState::Deleted => toml::Value::String("deleted".to_string()),
                    },
                );
            }

            if let Some(t) = root.get_mut("image").and_then(|s| s.as_table_mut()) {
                t.remove("enabled");
            }
            if let Some(t) = root.get_mut("goals").and_then(|s| s.as_table_mut()) {
                t.remove("enabled");
            }
            if let Some(t) = root.get_mut("list").and_then(|s| s.as_table_mut()) {
                t.remove("calendar_enabled");
                t.remove("smart_folders_enabled");
            }

            root.insert("features".to_string(), toml::Value::Table(features));
            changed = true;
        }

        changed = changed || state_changed;
        if changed {
            let migrated: toml_edit::DocumentMut = toml::to_string_pretty(&value)
                .context("failed to serialize migrated config")?
                .parse()?;
            merge::merge_edit_item(document.as_item_mut(), migrated.into_item());
            let migrated_content = document.to_string();
            if let Some(config_path) = migration_path {
                let _ = crate::fsutil::atomic_write(config_path, migrated_content.as_bytes());
            }
            let mut config: ClinConfig =
                toml::from_str(&migrated_content).context("failed to parse migrated config")?;
            config.normalize_sections();
            config.accent_hint_migrated = had_accent;
            return Ok(config);
        }

        let mut config: ClinConfig = toml::from_str(&content).context("failed to parse config")?;
        config.normalize_sections();
        config.accent_hint_migrated = had_accent;
        Ok(config)
    }

    pub fn save(&mut self) -> Result<()> {
        self.save_at(&Self::config_path()?, true)
    }

    pub(crate) fn save_at(&mut self, path: &Path, wait: bool) -> Result<()> {
        let locked = document::ConfigFile::lock(path, wait)?;
        self.save_locked(&locked)
    }

    pub(crate) fn save_locked(&mut self, locked: &document::ConfigFile) -> Result<()> {
        let config_path = &locked.path;
        let current = document::read_source(config_path)?;
        let baseline = if let Some((path, source)) = &self.saved_source {
            anyhow::ensure!(
                document::identity(path)? == *config_path,
                crate::operation::OperationError::new(
                    crate::operation::ErrorCode::StaleRevision,
                    "Configuration destination changed; reload before saving."
                )
            );
            Some(document::validate(source.as_deref().unwrap_or(""))?)
        } else {
            None
        };
        let current_config = document::validate(current.as_deref().unwrap_or(""))?;
        let mut doc: toml_edit::DocumentMut = current.as_deref().unwrap_or("").parse()?;
        document::merge_changes(&mut doc, baseline.as_ref(), &current_config, self)?;

        retired::remove_retired_options(&mut doc);
        let source = doc.to_string();
        let mut saved = document::validate(&source)?;
        locked.publish(current.as_deref(), &source)?;
        saved.saved_source = Some((config_path.clone(), Some(source)));
        *self = saved;
        Ok(())
    }
    /// Atomically replace the effective config file with canonical defaults.
    /// Local state, cache, keys, themes, keybinds, and vault content are retained.
    pub fn reset() -> Result<Self> {
        let locked = document::ConfigFile::lock(&Self::config_path()?, false)?;
        let current = document::read_source(&locked.path)?;
        let source = merge::default_config_content();
        let mut config = document::validate(&source)?;
        locked.publish(current.as_deref(), &source)?;
        config.saved_source = Some((locked.path.clone(), Some(source)));
        Ok(config)
    }

    pub fn effective_storage_path(&self) -> Result<PathBuf> {
        if let Some(path) = storage_path_override() {
            return Ok(path);
        }
        match &self.core.storage_path {
            Some(path) => Ok(expand_path(&path.to_string_lossy())),
            None => Self::default_storage_path(),
        }
    }

    /// Extra vaults from `[core] vaults`, `~`/`$VAR` expanded, order preserved.
    pub fn expanded_vaults(&self) -> Vec<PathBuf> {
        self.core
            .vaults
            .iter()
            .map(|p| expand_path(&p.to_string_lossy()))
            .collect()
    }
    pub fn set_storage_path(&mut self, path: PathBuf) {
        self.core.storage_path = Some(path);
    }

    pub fn reset_storage_path(&mut self) {
        self.core.storage_path = None;
    }

    pub fn has_custom_storage_path(&self) -> bool {
        storage_path_override().is_some() || self.core.storage_path.is_some()
    }

    pub fn theme_colors(&self) -> ThemeColors {
        let resolved = custom_themes::resolve_theme(&self.ui.theme, &mut Vec::new());
        let mut colors = match resolved {
            custom_themes::ResolvedTheme::Custom(file) => {
                themes::custom_theme_colors(&file.graph, self.graf.visual.graph_background.clone())
            }
            custom_themes::ResolvedTheme::Builtin(t) => {
                themes::theme_colors(&t, self.graf.visual.graph_background.clone())
            }
        };

        if let Some(ref c) = self.graf.visual.colors.node_color {
            colors.node_colors = vec![*c];
        }
        if let Some(c) = self.graf.visual.colors.edge_color {
            colors.edge_color = c;
        }
        if let Some(c) = self.graf.visual.colors.label_color {
            colors.label_color = c;
        }
        if let Some(c) = self.graf.visual.colors.selection_ring_color {
            colors.selected_indicator_color = c;
        }
        if let Some(c) = self.graf.visual.colors.border_color {
            colors.border_color = c;
            colors.minimap_border_color = c;
        }
        if let Some(c) = self.graf.visual.colors.background_color {
            colors.background_color = Some(c);
            colors.minimap_bg_color = Some(c);
        }

        colors
    }

    fn normalize_sections(&mut self) {
        for extension in &mut self.list.file_extensions {
            *extension = extension
                .trim()
                .trim_start_matches('.')
                .to_ascii_lowercase();
        }
        self.list.file_extensions.retain(|ext| !ext.is_empty());
        self.search.exclude.retain(|entry| !entry.trim().is_empty());
        let secs = &mut self.list.sections;
        let mut seen = std::collections::HashSet::new();
        secs.retain(|s| seen.insert(*s));
        secs.truncate(2);
        if secs.is_empty() {
            secs.extend([NotesSection::Calendar, NotesSection::Goals]);
        }
    }

    pub fn validate(&self) -> Vec<String> {
        let mut errs = Vec::new();
        for pattern in &self.list.skip_dirs {
            if let Err(error) = regex::Regex::new(pattern) {
                errs.push(format!("list.skip_dirs: {error}"));
            }
        }
        let mut calendar_urls = std::collections::HashSet::new();
        for account in &self.calendar.caldav {
            if let Err(error) = account.validate() {
                errs.push(format!("calendar.caldav: {error:#}"));
            }
            if !calendar_urls.insert(account.url.trim_end_matches('/')) {
                errs.push("calendar.caldav URLs must be unique".into());
            }
        }
        if self.graf.visual.label_max_length < 1 || self.graf.visual.label_max_length > 60 {
            errs.push(format!(
                "graf.visual.label_max_length must be 1-60, got {}",
                self.graf.visual.label_max_length
            ));
        }
        if self.graf.visual.node_size < 1.0 || self.graf.visual.node_size > 5.0 {
            errs.push(format!(
                "graf.visual.node_size must be 1.0-5.0, got {}",
                self.graf.visual.node_size
            ));
        }
        if self.graf.visual.edge_thickness < 1 || self.graf.visual.edge_thickness > 3 {
            errs.push(format!(
                "graf.visual.edge_thickness must be 1-3, got {}",
                self.graf.visual.edge_thickness
            ));
        }
        if self.list.sections.len() > 2 {
            errs.push(format!(
                "list.sections has {} entries, max is 2",
                self.list.sections.len()
            ));
        }
        {
            let mut seen = std::collections::HashSet::new();
            for s in &self.list.sections {
                if !seen.insert(s) {
                    errs.push(format!("list.sections contains duplicate: {s}"));
                }
            }
        }
        if self.list.sections.is_empty() {
            errs.push("list.sections is empty, will use defaults".to_string());
        }
        let attachment_path = Path::new(&self.image.attachments_subdir);
        let valid_attachments_subdir = !self.image.attachments_subdir.is_empty()
            && attachment_path
                .components()
                .all(|component| matches!(component, std::path::Component::Normal(_)));
        if !valid_attachments_subdir {
            errs.push(
                "image.attachments_subdir must be a non-empty relative path of normal components"
                    .to_string(),
            );
        }
        errs
    }
}

pub fn vault_path_or_dot(config: &ClinConfig) -> PathBuf {
    config
        .effective_storage_path()
        .unwrap_or_else(|_| PathBuf::from("."))
}

// ── Tests ───────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn read_existing_interprets_legacy_config_without_writes() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("config.toml");
        let source = "# preserved\nstorage_path = '/old/vault'\nprevious_storage_path = '/older/vault'\n[display]\nmouse_enabled = false\n[list]\nexpanded_folders = ['one']\n";
        fs::write(&path, source).unwrap();
        let config = ClinConfig::read_existing(&path, false).unwrap();
        assert_eq!(config.core.storage_path, Some(PathBuf::from("/old/vault")));
        assert_eq!(fs::read_to_string(&path).unwrap(), source);
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
    }

    #[test]
    fn read_existing_only_defaults_for_missing_default_config() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("missing/config.toml");
        assert!(ClinConfig::read_existing(&path, true).is_ok());
        assert!(ClinConfig::read_existing(&path, false).is_err());
        assert!(!path.parent().unwrap().exists());
        let path = root.path().join("config.toml");
        for source in [
            "[",
            "[core]\nmouse_enabled = 'yes'",
            "[graf.visual]\nnode_size = 99",
            "[list]\nskip_dirs = ['[']",
        ] {
            fs::write(&path, source).unwrap();
            assert!(ClinConfig::read_existing(&path, true).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), source);
        }
    }

    #[test]
    fn config_test_guard_isolates_and_removes_its_profile() {
        let guard = ConfigTestGuard::lock();
        let path = ClinConfig::config_path().unwrap();
        assert!(path.starts_with(guard._profile.path()));
        ClinConfig::default().save().unwrap();
        assert!(path.is_file());
        drop(guard);
        assert!(!path.exists());
    }

    #[test]
    fn test_default_config() {
        let config = ClinConfig::default();
        assert!(config.core.storage_path.is_none());
        assert!(!config.has_custom_storage_path());
    }

    #[test]
    fn default_storage_path_is_clin_vault_under_documents() {
        let path = ClinConfig::default_storage_path().unwrap();
        assert_eq!(path.file_name().unwrap().to_str().unwrap(), "clin Vault");
    }

    #[test]
    fn test_set_storage_path() {
        let mut config = ClinConfig::default();
        config.set_storage_path(PathBuf::from("/custom/path"));
        assert!(config.has_custom_storage_path());
        assert_eq!(
            config.core.storage_path,
            Some(PathBuf::from("/custom/path"))
        );
    }

    #[test]
    fn test_reset_storage_path() {
        let mut config = ClinConfig::default();
        config.set_storage_path(PathBuf::from("/custom/path"));
        config.reset_storage_path();
        assert!(!config.has_custom_storage_path());
    }

    #[test]
    fn test_effective_storage_path_expands_tilde() {
        let home = std::env::var("HOME").expect("HOME must be set");
        let mut config = ClinConfig::default();
        config.core.storage_path = Some("~/x".into());
        let result = config.effective_storage_path().unwrap();
        let s = result.to_string_lossy().into_owned();
        assert!(s.starts_with(&home), "expected {s} to start with {home}");
        assert!(s.ends_with("/x"), "expected {s} to end with /x");
    }

    #[test]
    fn test_toml_roundtrip() {
        let mut config = ClinConfig::default();
        config.set_storage_path(PathBuf::from("/custom/path"));

        let toml_str = toml::to_string_pretty(&config).unwrap();
        let parsed: ClinConfig = toml::from_str(&toml_str).unwrap();

        assert_eq!(config.core.storage_path, parsed.core.storage_path);
    }

    #[test]
    fn test_serde_defaults() {
        let toml_str = r#"
[graf.visual]
# all fields omitted
"#;
        let config: ClinConfig = toml::from_str(toml_str).unwrap();
        assert!(!config.graf.visual.show_minimap);
        assert_eq!(config.graf.visual.node_color_mode, NodeColorMode::Folder);
        assert_eq!(config.graf.visual.edge_color_mode, EdgeColorMode::Uniform);
        assert_eq!(config.graf.visual.graph_background, Background::Solid);
    }

    #[test]
    fn test_unknown_field_tolerance() {
        let toml_str = r#"
[graf.physics]
damping = 0.5
unknown_field = "ignore me"
"#;
        let config: ClinConfig = toml::from_str(toml_str).unwrap();
        assert_eq!(config.graf.physics.ideal_distance, 80.0);
    }

    #[test]
    fn test_new_fields_roundtrip() {
        let mut config = ClinConfig::default();
        config.core.mouse_enabled = false;
        config.list.date_format = "%d/%m/%Y".to_string();
        config.list.density = ListDensity::Compact;
        config.list.show_file_size = true;
        config.list.inline_info = false;
        config.list.default_view = NotesLayout::Tree;
        config.features.calendar = crate::config::FeatureState::Disabled;

        let toml_str = toml::to_string_pretty(&config).unwrap();
        let parsed: ClinConfig = toml::from_str(&toml_str).unwrap();

        assert!(!parsed.core.mouse_enabled);
        assert_eq!(parsed.list.date_format, "%d/%m/%Y");
        assert_eq!(parsed.list.density, ListDensity::Compact);
        assert!(parsed.list.show_file_size);
        assert!(!parsed.list.inline_info);
        assert_eq!(parsed.list.default_view, NotesLayout::Tree);
        assert!(!parsed.features.calendar.is_enabled());
    }

    #[test]
    fn calendar_defaults_enabled_when_key_omitted() {
        // A [features] section that omits calendar must deserialize to true
        // (visible by default), matching the FeaturesConfig default.
        let cfg: ClinConfig = toml::from_str("[list]\npreview_enabled = false\n").unwrap();
        assert!(cfg.features.calendar.is_enabled());

        // Explicitly setting it false also survives a round-trip.
        let cfg2: ClinConfig = toml::from_str("[features]\ncalendar = false\n").unwrap();
        assert!(!cfg2.features.calendar.is_enabled());
    }

    #[test]
    fn file_extensions_migrate_legacy_all_and_normalize_overrides() {
        let _guard = ConfigTestGuard::lock();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        set_config_path_override(path.clone());

        for (settings, expected) in [
            ("show_all_files = true", vec!["all"]),
            ("show_all_files = false", vec![]),
            (
                "show_all_files = true\nfile_extensions = [\".ODT\"]",
                vec!["odt"],
            ),
        ] {
            fs::write(&path, format!("[list]\n{settings}\n")).unwrap();
            let config = ClinConfig::load().0.unwrap();
            assert_eq!(config.list.file_extensions, expected);
            assert!(
                !fs::read_to_string(&path)
                    .unwrap()
                    .contains("show_all_files")
            );
        }
    }

    #[test]
    fn note_search_exclude_survives_load_and_legacy_graf_search_keys_migrate() {
        let _lock = ConfigTestGuard::lock();
        let temp_dir = tempfile::tempdir().unwrap();
        let path = temp_dir.path().join("config.toml");
        fs::write(
            &path,
            "[search]\nexclude = ['archive', 'notes/old.md']\nmax_results = 7\n",
        )
        .unwrap();
        set_config_path_override(path.clone());

        let (config, _warnings) = ClinConfig::load();
        let config = config.unwrap();
        assert_eq!(
            config.search.exclude,
            vec!["archive".to_string(), "notes/old.md".to_string()]
        );
        assert_eq!(config.graf.search.max_results, 7);
        assert_eq!(config.graf.search.max_visible, 10);

        let reloaded = ClinConfig::load().0.unwrap();
        assert_eq!(reloaded.search.exclude, config.search.exclude);
        assert_eq!(reloaded.graf.search.max_results, 7);
    }

    #[test]
    fn features_migration_consolidates_legacy_enabled_flags() {
        let _lock = ConfigTestGuard::lock();
        let temp_dir = tempfile::tempdir().unwrap();
        let config_file_path = temp_dir.path().join("config.toml");

        std::fs::write(
            &config_file_path,
            "[image]\nenabled = false\n[backup]\nenabled = true\n[goals]\nenabled = false\n[list]\ncalendar_enabled = false\nsmart_folders_enabled = true\n",
        )
        .unwrap();
        set_config_path_override(config_file_path.clone());

        let config = ClinConfig::load().0.unwrap();

        assert!(!config.features.images.is_enabled());

        assert!(!config.features.goals.is_enabled());
        assert!(!config.features.calendar.is_enabled());
        assert!(config.features.smart_folders.is_enabled());
        // Flags without a legacy counterpart fall back to defaults.
        assert!(config.features.tags.is_enabled());

        let saved = fs::read_to_string(&config_file_path).unwrap();
        assert!(saved.contains("[features]"));
        assert!(!saved.contains("backup ="));
        assert!(!saved.contains("enabled ="));
    }

    #[test]
    fn test_migration_logic() {
        let toml_str = r###"
external_editor = "nvim"
preview_position = "left"
mouse_enabled = false
confirm_on_quit = true

[visual]
notes_layout = "tree"

[physics]
ideal_distance = 120.0

[theme]
theme = "tokyo_night"

[display]
show_status_bar = false
"###;
        let mut value: toml::Value = toml::from_str(toml_str).unwrap();

        // 1. Move notes_layout to default_view
        if let Some(visual) = value.get_mut("visual").and_then(|v| v.as_table_mut())
            && let Some(notes_layout) = visual.remove("notes_layout")
            && value.get("default_view").is_none()
            && let Some(root) = value.as_table_mut()
        {
            root.insert("default_view".to_string(), notes_layout);
        }

        // 2. Map legacy editor keys to editor namespace
        let mut editor_table = toml::value::Table::new();
        if let Some(root) = value.as_table_mut()
            && let Some(v) = root.remove("external_editor")
        {
            editor_table.insert("external_command".to_string(), v);
        }
        if !editor_table.is_empty()
            && let Some(root) = value.as_table_mut()
        {
            if let Some(existing_editor) = root.get_mut("editor").and_then(|e| e.as_table_mut()) {
                for (k, v) in editor_table {
                    existing_editor.insert(k, v);
                }
            } else {
                root.insert("editor".to_string(), toml::Value::Table(editor_table));
            }
        }

        // 3. Map legacy list keys to list namespace
        let mut list_table = toml::value::Table::new();
        let list_legacy_keys = [
            ("preview_position", "preview_position"),
            ("default_view", "default_view"),
        ];
        if let Some(root) = value.as_table_mut() {
            for (old_key, new_key) in &list_legacy_keys {
                if let Some(v) = root.remove(*old_key) {
                    list_table.insert(new_key.to_string(), v);
                }
            }
        }
        if !list_table.is_empty()
            && let Some(root) = value.as_table_mut()
        {
            if let Some(existing_list) = root.get_mut("list").and_then(|l| l.as_table_mut()) {
                for (k, v) in list_table {
                    existing_list.insert(k, v);
                }
            } else {
                root.insert("list".to_string(), toml::Value::Table(list_table));
            }
        }

        // 4. Map legacy core keys to core namespace
        let mut core_table = toml::value::Table::new();
        let core_legacy_keys = [
            "storage_path",
            "previous_storage_path",
            "mouse_enabled",
            "default_folder",
            "confirm_on_delete",
            "confirm_on_quit",
        ];
        if let Some(root) = value.as_table_mut() {
            for key in &core_legacy_keys {
                if let Some(v) = root.remove(*key) {
                    core_table.insert(key.to_string(), v);
                }
            }
        }
        if !core_table.is_empty()
            && let Some(root) = value.as_table_mut()
        {
            if let Some(existing_core) = root.get_mut("core").and_then(|c| c.as_table_mut()) {
                for (k, v) in core_table {
                    existing_core.insert(k, v);
                }
            } else {
                root.insert("core".to_string(), toml::Value::Table(core_table));
            }
        }

        // 5. Nest visual, physics, interaction, filter under graf
        let mut graf_addons = toml::value::Table::new();
        let graf_keys = ["visual", "physics", "interaction", "filter"];
        for key in &graf_keys {
            if let Some(val) = value.as_table_mut().and_then(|t| t.remove(*key)) {
                graf_addons.insert(key.to_string(), val);
            }
        }
        if !graf_addons.is_empty()
            && let Some(root) = value.as_table_mut()
        {
            if let Some(existing_graf) = root.get_mut("graf").and_then(|g| g.as_table_mut()) {
                for (k, v) in graf_addons {
                    existing_graf.insert(k, v);
                }
            } else {
                root.insert("graf".to_string(), toml::Value::Table(graf_addons));
            }
        }

        // 6. Map legacy theme and display tables to ui namespace
        let mut ui_table = toml::value::Table::new();
        if let Some(root) = value.as_table_mut() {
            if let Some(theme) = root.remove("theme")
                && let Some(t) = theme.as_table()
            {
                for (k, v) in t {
                    ui_table.insert(k.clone(), v.clone());
                }
            }
            if let Some(display) = root.remove("display")
                && let Some(d) = display.as_table()
            {
                for (k, v) in d {
                    ui_table.insert(k.clone(), v.clone());
                }
            }
        }
        if !ui_table.is_empty()
            && let Some(root) = value.as_table_mut()
        {
            if let Some(existing_ui) = root.get_mut("ui").and_then(|u| u.as_table_mut()) {
                for (k, v) in ui_table {
                    existing_ui.insert(k, v);
                }
            } else {
                root.insert("ui".to_string(), toml::Value::Table(ui_table));
            }
        }
        let migrated_toml = toml::to_string(&value).unwrap();
        let config: ClinConfig = toml::from_str(&migrated_toml).unwrap();
        assert_eq!(config.list.default_view, NotesLayout::Tree);
        assert_eq!(config.graf.physics.ideal_distance, 120.0);
        assert_eq!(config.editor.external_command, Some("nvim".to_string()));
        assert_eq!(config.list.preview_position, PreviewPosition::Left);
        assert!(!config.core.mouse_enabled);
        assert_eq!(config.ui.theme, "tokyo_night");
        assert!(!config.ui.show_status_bar);
    }

    #[test]
    fn default_config_template_parses_and_calendar_visible_by_default() {
        // The embedded default template is what a first-run user gets. It must
        // be valid ClinConfig TOML and ship with the calendar visible.
        let config: ClinConfig = toml::from_str(&merge::default_config_content()).unwrap();
        assert!(config.features.calendar.is_enabled());
        // Sanity: a few other shipped defaults still hold.
        assert!(config.list.preview_enabled);
        // [statusline] section is present but fields are commented → parsed as None.
        assert!(
            config.statusline.header_left.is_none(),
            "statusline fields must be commented in default template (runtime defaults apply)"
        );
    }

    #[test]
    fn test_goals_config_deserialization() {
        let config: ClinConfig = toml::from_str(&merge::default_config_content()).unwrap();
        assert!(config.features.goals.is_enabled());
        assert_eq!(config.goals.word_goal, 500);
        assert_eq!(config.goals.note_goal, 3);

        let empty_config: ClinConfig = toml::from_str("").unwrap();
        assert!(empty_config.features.goals.is_enabled());
        assert_eq!(empty_config.goals.word_goal, 500);
        assert_eq!(empty_config.goals.note_goal, 3);
    }

    #[test]
    fn legacy_graf_grid_options_are_ignored() {
        let config: ClinConfig = toml::from_str(
            r##"
[graf.visual]
show_grid = false
grid_divisions = 4

[graf.visual.colors]
grid_color = "#222222"
"##,
        )
        .unwrap();

        let serialized = toml::to_string(&config).unwrap();
        assert!(!serialized.contains("show_grid"));
        assert!(!serialized.contains("grid_divisions"));
        assert!(!serialized.contains("grid_color"));
    }

    #[test]
    fn test_actual_save_preserves_comments() {
        let _lock = ConfigTestGuard::lock();
        let temp_dir = tempfile::tempdir().unwrap();
        let config_file_path = temp_dir.path().join("config.toml");

        std::fs::write(
            &config_file_path,
            "# Enable mouse support (clicking, scrolling, panning).\n[core]\nmouse_enabled = true\n[features]\ngraph_view = true\n",
        )
        .unwrap();
        set_config_path_override(config_file_path.clone());

        let mut config = ClinConfig::load().0.unwrap();

        let initial_content = fs::read_to_string(&config_file_path).unwrap();
        assert!(initial_content.contains("# Enable mouse support (clicking, scrolling, panning)."));
        assert!(initial_content.contains("mouse_enabled = true"));

        config.core.mouse_enabled = false;
        config.save().unwrap();

        let saved_content = fs::read_to_string(&config_file_path).unwrap();
        assert!(saved_content.contains("# Enable mouse support (clicking, scrolling, panning)."));
        assert!(saved_content.contains("mouse_enabled = false"));
    }

    #[test]
    fn test_save_config_with_custom_smart_folders() {
        let _lock = ConfigTestGuard::lock();
        let temp_dir = tempfile::tempdir().unwrap();
        let config_file_path = temp_dir.path().join("config.toml");

        set_config_path_override(config_file_path.clone());

        let mut config = ClinConfig::load().0.unwrap();
        assert!(config_file_path.exists());

        config.list.custom_smart_folders = vec![super::structs::CustomSmartFolder {
            name: "Work Projects".to_string(),
            tags: vec!["work".to_string()],
            title_contains: Some("todo".to_string()),
            folder_prefix: Some("work/".to_string()),
            updated_within_days: Some(5),
        }];

        config.save().unwrap();

        let saved_content = fs::read_to_string(&config_file_path).unwrap();
        assert!(saved_content.contains("name = \"Work Projects\""));
        assert!(saved_content.contains("tags = [\"work\"]"));
        assert!(saved_content.contains("title_contains = \"todo\""));
        assert!(saved_content.contains("folder_prefix = \"work/\""));
        assert!(saved_content.contains("updated_within_days = 5"));

        // Reload and verify parsed struct values
        let reloaded = ClinConfig::load().0.unwrap();
        assert_eq!(reloaded.list.custom_smart_folders.len(), 1);
        assert_eq!(reloaded.list.custom_smart_folders[0].name, "Work Projects");
        assert_eq!(reloaded.list.custom_smart_folders[0].tags, vec!["work"]);
        assert_eq!(
            reloaded.list.custom_smart_folders[0].title_contains,
            Some("todo".to_string())
        );
        assert_eq!(
            reloaded.list.custom_smart_folders[0].folder_prefix,
            Some("work/".to_string())
        );
        assert_eq!(
            reloaded.list.custom_smart_folders[0].updated_within_days,
            Some(5)
        );
    }

    #[test]
    fn test_empty_custom_smart_folders_not_written() {
        let _lock = ConfigTestGuard::lock();
        let temp_dir = tempfile::tempdir().unwrap();
        let config_file_path = temp_dir.path().join("config.toml");

        set_config_path_override(config_file_path.clone());

        let mut config = ClinConfig::load().0.unwrap();
        assert!(config_file_path.exists());

        // Ensure custom_smart_folders is empty
        config.list.custom_smart_folders = Vec::new();
        config.save().unwrap();

        let saved_content = fs::read_to_string(&config_file_path).unwrap();
        assert!(!saved_content.contains("custom_smart_folders ="));
    }
    #[test]
    fn test_sections_default() {
        let toml_str = r#"
[list]
"#;
        let config: ClinConfig = toml::from_str(toml_str).unwrap();
        assert_eq!(
            config.list.sections,
            vec![NotesSection::Calendar, NotesSection::Goals]
        );
    }

    #[test]
    fn test_sections_roundtrip() {
        let toml_str = r#"
[list]
sections = ["draw", "graf"]
"#;
        let config: ClinConfig = toml::from_str(toml_str).unwrap();
        assert_eq!(
            config.list.sections,
            vec![NotesSection::Draw, NotesSection::Graf]
        );

        let serialized = toml::to_string(&config).unwrap();
        let parsed: ClinConfig = toml::from_str(&serialized).unwrap();
        assert_eq!(
            parsed.list.sections,
            vec![NotesSection::Draw, NotesSection::Graf]
        );
    }

    #[test]
    fn test_sections_clamp() {
        let toml_str = r#"
[list]
sections = ["calendar", "goals", "draw"]
"#;
        let mut config: ClinConfig = toml::from_str(toml_str).unwrap();
        config.normalize_sections();
        assert_eq!(config.list.sections.len(), 2);
        assert_eq!(config.list.sections[0], NotesSection::Calendar);
        assert_eq!(config.list.sections[1], NotesSection::Goals);
    }

    #[test]
    fn test_sections_empty_fallback() {
        let toml_str = r#"
[list]
sections = []
"#;
        let mut config: ClinConfig = toml::from_str(toml_str).unwrap();
        config.normalize_sections();
        assert_eq!(
            config.list.sections,
            vec![NotesSection::Calendar, NotesSection::Goals]
        );
    }

    #[test]
    fn test_sections_duplicates_removed() {
        let toml_str = r#"
[list]
sections = ["draw", "draw", "graf"]
"#;
        let mut config: ClinConfig = toml::from_str(toml_str).unwrap();
        config.normalize_sections();
        // "draw" kept once, truncated to 2 → [draw, graf]
        assert_eq!(config.list.sections.len(), 2);
        assert_eq!(config.list.sections[0], NotesSection::Draw);
        assert_eq!(config.list.sections[1], NotesSection::Graf);
    }

    #[test]
    fn folder_graph_preview_defaults_off() {
        // The Default derive sets bool to false, and serde default sets it to false.
        let config: ClinConfig = toml::from_str("[list]\n").unwrap();
        assert!(!config.list.folder_graph_preview);
        // TOML round-trip preserves explicit true.
        let toml_str = "[list]\nfolder_graph_preview = true\n";
        let parsed: ClinConfig = toml::from_str(toml_str).unwrap();
        assert!(parsed.list.folder_graph_preview);

        let serialized = toml::to_string(&parsed).unwrap();
        let roundtripped: ClinConfig = toml::from_str(&serialized).unwrap();
        assert!(roundtripped.list.folder_graph_preview);
    }

    #[test]
    fn skip_dirs_defaults_empty_and_roundtrips() {
        let config: ClinConfig = toml::from_str("[list]\n").unwrap();
        assert_eq!(config.list.skip_dirs.len(), 0);
        let toml_str = "[list]\nskip_dirs = [\"attachments\", \"assets\"]\n";
        let parsed: ClinConfig = toml::from_str(toml_str).unwrap();
        assert_eq!(parsed.list.skip_dirs, vec!["attachments", "assets"]);
        let serialized = toml::to_string(&parsed).unwrap();
        let roundtripped: ClinConfig = toml::from_str(&serialized).unwrap();
        assert_eq!(roundtripped.list.skip_dirs, vec!["attachments", "assets"]);
    }

    #[test]
    fn test_default_config_content_roundtrip() {
        // The default config template must parse and produce defaults matching Rust impl
        let content = merge::default_config_content();
        let parsed: ClinConfig = toml::from_str(&content).unwrap();
        let default = ClinConfig::default();

        // Compare field-by-field (some fields have #[serde(skip)] or special comparison)
        assert_eq!(parsed.core, default.core, "core config mismatch");
        assert_eq!(parsed.ui, default.ui, "ui config mismatch");
        assert_eq!(parsed.list, default.list, "list config mismatch");
        assert_eq!(parsed.editor, default.editor, "editor config mismatch");
        assert_eq!(parsed.graf, default.graf, "graf config mismatch");
        assert_eq!(parsed.goals, default.goals, "goals config mismatch");
        assert_eq!(parsed.image, default.image, "image config mismatch");

        assert_eq!(
            parsed.statusline, default.statusline,
            "statusline config mismatch"
        );
    }

    #[test]
    fn test_default_config_content_is_valid_toml() {
        let content = merge::default_config_content();
        // Must parse without errors
        let value: toml::Value =
            toml::from_str(&content).expect("default_config_content must be valid TOML");
        // Must contain all expected sections
        let table = value.as_table().expect("must be a table");
        for section in &[
            "core",
            "ui",
            "list",
            "editor",
            "graf",
            "goals",
            "image",
            "statusline",
        ] {
            assert!(table.contains_key(*section), "missing section: {section}");
        }
    }

    #[test]
    fn test_list_config_default_matches_serde() {
        // ListConfig::default() should produce the same as serde Default when parsing empty
        let from_empty: ListConfig = toml::from_str("").unwrap();
        let from_default = ListConfig::default();
        assert_eq!(from_default, from_empty);
    }
    #[test]
    fn test_max_node_default() {
        let default_config = ClinConfig::default();
        assert_eq!(default_config.graf.max_node, 500);

        let parsed: ClinConfig = toml::from_str("[graf]").unwrap();
        assert_eq!(parsed.graf.max_node, 500);
    }

    #[test]
    fn test_max_node_migration() {
        let toml_str = r#"
[graf.filter]
max_nodes = 42
"#;
        let mut value: toml::Value = toml::from_str(toml_str).unwrap();
        if let Some(graf) = value.get_mut("graf").and_then(|g| g.as_table_mut())
            && let Some(filter) = graf.get_mut("filter").and_then(|f| f.as_table_mut())
            && let Some(max_nodes) = filter.remove("max_nodes")
            && graf.get("max_node").is_none()
        {
            graf.insert("max_node".to_string(), max_nodes);
        }
        let parsed: ClinConfig = value.try_into().unwrap();
        assert_eq!(parsed.graf.max_node, 42);
    }

    #[test]
    fn test_hint_bar_style_roundtrip() {
        let style = HintBarStyle::Hexagon;
        let mut config = ClinConfig::default();
        config.ui.hint_bar_style = style;

        let toml_str = toml::to_string_pretty(&config).unwrap();
        let parsed: ClinConfig = toml::from_str(&toml_str).unwrap();

        assert_eq!(config.ui.hint_bar_style, parsed.ui.hint_bar_style);
        assert_eq!(
            parsed.ui.hint_bar_style.as_config_str(),
            style.as_config_str()
        );
    }

    #[test]
    fn coordinated_config_saves_merge_unrelated_fields_and_reject_same_field_conflicts() {
        let profile = tempfile::tempdir().unwrap();
        let path = profile.path().join("config.toml");
        fs::write(&path, "# retain comment\n[core]\nmouse_enabled = true # keep inline\n[custom]\nkeep = 'unknown'\n").unwrap();
        let mut first = ClinConfig::read_existing(&path, false).unwrap();
        let mut second = first.clone();
        first.goals.word_goal = 650;
        first.save_at(&path, true).unwrap();
        second.goals.note_goal = 7;
        second.save_at(&path, true).unwrap();
        assert_eq!(second.goals.word_goal, 650);
        assert_eq!(second.goals.note_goal, 7);
        let source = fs::read_to_string(&path).unwrap();
        assert!(source.contains("# retain comment"));
        assert!(source.contains("# keep inline"));
        assert!(source.contains("keep = 'unknown'"));
        first.goals.word_goal = 700;
        first.save_at(&path, true).unwrap();
        second.goals.word_goal = 900;
        let error = second.save_at(&path, true).unwrap_err();
        assert_eq!(
            error
                .downcast_ref::<crate::operation::OperationError>()
                .unwrap()
                .code,
            crate::operation::ErrorCode::StaleRevision
        );
        assert_eq!(
            ClinConfig::read_existing(&path, false)
                .unwrap()
                .goals
                .word_goal,
            700
        );
        assert_eq!(second.goals.word_goal, 900);
    }

    #[test]
    fn config_save_removes_cleared_optional_values_and_preserves_unknown_values() {
        let profile = tempfile::tempdir().unwrap();
        let path = profile.path().join("config.toml");
        fs::write(
            &path,
            "[core]\nstorage_path = '/tmp/old'\ncustom = 'retain'\n",
        )
        .unwrap();
        let mut config = ClinConfig::read_existing(&path, false).unwrap();
        config.core.storage_path = None;
        config.save_at(&path, true).unwrap();
        let source = fs::read_to_string(&path).unwrap();
        assert!(!source.contains("storage_path"));
        assert!(source.contains("custom = 'retain'"));
        config.goals.note_goal = 8;
        config.save_at(&path, true).unwrap();
    }

    #[test]
    fn config_save_rejects_destination_changes_without_overwriting_another_profile() {
        let _guard = ConfigTestGuard::lock();
        let first = ClinConfig::config_path().unwrap();
        fs::write(&first, "[goals]\nword_goal = 600\n").unwrap();
        let mut config = ClinConfig::read_existing(&first, false).unwrap();
        let second = first.with_file_name("other.toml");
        fs::write(&second, "# separate profile\n").unwrap();
        set_config_path_override(second.clone());
        config.goals.word_goal = 700;
        let error = config.save().unwrap_err();
        assert_eq!(
            error
                .downcast_ref::<crate::operation::OperationError>()
                .unwrap()
                .code,
            crate::operation::ErrorCode::StaleRevision
        );
        assert_eq!(fs::read_to_string(second).unwrap(), "# separate profile\n");
    }

    #[test]
    fn config_rollback_preserves_unrelated_changes_after_a_published_candidate() {
        let _guard = ConfigTestGuard::lock();
        let path = ClinConfig::config_path().unwrap();
        fs::write(&path, "[core]\nstorage_path = '/tmp/original'\n").unwrap();
        let mut previous = ClinConfig::read_existing(&path, false).unwrap();
        let mut candidate = previous.clone();
        candidate.core.storage_path = Some(PathBuf::from("/tmp/selected"));
        candidate.save().unwrap();
        previous.saved_source = candidate.saved_source.clone();
        let mut concurrent = ClinConfig::read_existing(&path, false).unwrap();
        concurrent.goals.word_goal = 650;
        concurrent.save().unwrap();
        previous.save().unwrap();
        let restored = ClinConfig::read_existing(&path, false).unwrap();
        assert_eq!(
            restored.core.storage_path,
            Some(PathBuf::from("/tmp/original"))
        );
        assert_eq!(restored.goals.word_goal, 650);
    }
}
