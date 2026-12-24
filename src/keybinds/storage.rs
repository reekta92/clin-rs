use crate::keybinds::PresetBindings;
use crate::storage::Storage;
use anyhow::Result;
use std::fs;
use std::path::PathBuf;

pub trait StorageKeybinds {
    fn keybinds_dir(&self) -> PathBuf;
    fn keybinds_path_for_preset(&self, preset: crate::config::KeybindPreset) -> std::path::PathBuf;
    fn save_keybinds_for_preset(
        &self,
        keybinds: &crate::keybinds::Keybinds,
        preset: crate::config::KeybindPreset,
    ) -> Result<()>;
    fn load_keybinds_with_preset(
        &self,
        preset: crate::config::KeybindPreset,
    ) -> (crate::keybinds::Keybinds, Vec<String>);
}
impl StorageKeybinds for Storage {
    fn keybinds_dir(&self) -> PathBuf {
        self.config_dir.join("keybinds")
    }

    fn keybinds_path_for_preset(&self, preset: crate::config::KeybindPreset) -> std::path::PathBuf {
        self.keybinds_dir().join(format!("{preset}.toml"))
    }
    fn save_keybinds_for_preset(
        &self,
        keybinds: &crate::keybinds::Keybinds,
        preset: crate::config::KeybindPreset,
    ) -> Result<()> {
        let path = self.keybinds_path_for_preset(preset);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        keybinds.save(&path)
    }

    fn load_keybinds_with_preset(
        &self,
        preset: crate::config::KeybindPreset,
    ) -> (crate::keybinds::Keybinds, Vec<String>) {
        let per_preset = self.keybinds_path_for_preset(preset);
        let mut warnings = Vec::new();

        // Migration from legacy flat paths
        let legacy_per_preset = self.config_dir.join(format!("keybinds_{preset}.toml"));
        let legacy_generic = self.config_dir.join("keybinds.toml");
        if !per_preset.exists() {
            let legacy = [&legacy_per_preset, &legacy_generic]
                .into_iter()
                .find(|path| path.exists());
            if let Some(legacy) = legacy {
                // Create keybinds directory and migrate
                let result = (|| -> Result<()> {
                    let locked = crate::config::document::ConfigFile::lock(&per_preset, true)?;
                    if crate::config::document::read_source(&locked.path)?.is_none() {
                        crate::fsutil::atomic_copy(legacy, &locked.path, false)?;
                    }
                    Ok(())
                })();
                if let Err(error) = result {
                    warnings.push(format!(
                        "Keybind migration failed; source retained: {error:#}"
                    ));
                }
            }
        }
        // Generic legacy file is now superseded by per-preset — remove it
        // only through an explicit maintenance action; startup retains its source.

        if !per_preset.exists() {
            let defaults = preset.base_keybinds();
            match defaults.initialize(&per_preset) {
                Ok(true) => return (defaults, warnings),
                Ok(false) => {}
                Err(error) => {
                    warnings.push(format!(
                        "Failed to create keybind preset {}: {error}. Falling back to '{preset}' preset.",
                        per_preset.display()
                    ));
                    return (defaults, warnings);
                }
            }
        }

        if let Err(error) = crate::keybinds::repair_legacy_preset_sequences(&per_preset, preset) {
            warnings.push(format!(
                "Failed to repair legacy keybind sequences in {}: {error}",
                per_preset.display()
            ));
        }
        let keybinds = crate::keybinds::Keybinds::load_layered(
            &per_preset,
            preset.base_keybinds(),
            &mut warnings,
        )
        .unwrap_or_else(|e| {
            warnings.push(format!(
                "Keybinds parse error: {}: {e}. Falling back to '{preset}' preset.",
                per_preset.display()
            ));
            preset.base_keybinds()
        });
        (keybinds, warnings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ClinConfig;
    use crate::storage::SubNote;
    use std::path::Path;
    fn fixture(root: &Path) -> Storage {
        Storage {
            data_dir: root.to_owned(),
            notes_dir: root.to_owned(),
            config_dir: root.join("config"),
            templates_dir: root.join("templates"),
            skip_dir_patterns: Vec::new(),
            frontmatter_policy: crate::frontmatter::WritePolicy::default(),
        }
    }
    #[test]
    fn keybinds_follow_the_active_configuration_directory() -> Result<()> {
        let _guard = crate::config::ConfigTestGuard::lock();
        let root = tempfile::tempdir()?;
        let profile = root.path().join("profile");
        crate::config::set_config_path_override(profile.join("custom.toml"));
        let mut config = ClinConfig::default();
        config.core.storage_path = Some(root.path().join("vault"));
        config.save()?;
        let (storage, _) = crate::session::init_storage();
        let storage = storage?;
        assert_eq!(storage.config_dir, profile);
        let preset = crate::config::KeybindPreset::Vim;
        storage.save_keybinds_for_preset(&preset.base_keybinds(), preset)?;
        assert_eq!(
            storage.keybinds_path_for_preset(preset),
            profile.join("keybinds/vim.toml")
        );
        assert!(profile.join("keybinds/vim.toml").is_file());
        Ok(())
    }

    #[test]
    fn legacy_keybinding_migration_keeps_its_original_source() -> Result<()> {
        let root = tempfile::tempdir()?;
        let storage = fixture(root.path());
        fs::create_dir_all(&storage.config_dir)?;
        let legacy = storage.config_dir.join("keybinds.toml");
        let source = "# retained legacy source\n[list]\nquit = ['Ctrl+q']\n";
        fs::write(&legacy, source)?;
        let (keybinds, warnings) =
            storage.load_keybinds_with_preset(crate::config::KeybindPreset::Default);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(
            keybinds.to_toml().list[&crate::keybinds::ListAction::Quit],
            ["Ctrl+q"]
        );
        assert_eq!(fs::read_to_string(legacy)?, source);
        assert!(
            storage
                .keybinds_path_for_preset(crate::config::KeybindPreset::Default)
                .is_file()
        );
        Ok(())
    }

    #[test]
    fn extension_migration_requires_drawing_structure() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut storage = fixture(root.path());
        let canvas = r#"{"nodes":[{"text":"version"}],"edges":[]}"#;
        for (id, source) in [
            ("board.canvas", canvas),
            ("empty.canvas", "{}"),
            ("broken.canvas", "{\"elements\": ["),
            ("legacy.canvas", "{\"elements\":[]}"),
            ("current.canvas", "{\"version\":2,\"elements\":[]}"),
            ("future.canvas", "{\"version\":255,\"elements\":[]}"),
            ("collision.canvas", "{\"elements\":[]}"),
            ("collision.draw", "existing"),
        ] {
            fs::write(root.path().join(id), source)?;
        }
        let children = vec![SubNote {
            id: "child".into(),
            title: "Child".into(),
            content: "keep".into(),
            updated_at: 1,
        }];
        storage.set_subnotes("legacy.canvas", &children)?;
        storage.migrate_extensions(crate::session::is_drawing)?;
        assert_eq!(storage.get_subnotes("legacy.draw")?, children);
        assert_eq!(
            storage.get_subnotes("legacy.canvas")?,
            Vec::<SubNote>::new()
        );
        assert_eq!(
            fs::read_to_string(root.path().join("collision.draw"))?,
            "existing"
        );
        assert!(root.path().join("collision.canvas").exists());
        assert_eq!(
            fs::read_to_string(root.path().join("board.canvas"))?,
            canvas
        );
        for id in [
            "empty.canvas",
            "broken.canvas",
            "future.canvas",
            "legacy.draw",
            "current.draw",
        ] {
            assert!(root.path().join(id).is_file(), "{id}");
        }
        Ok(())
    }
    #[test]
    fn missing_keybind_preset_regenerates_without_warning() {
        let temp_dir = tempfile::tempdir().unwrap();
        let storage = Storage {
            data_dir: temp_dir.path().join("data"),
            config_dir: temp_dir.path().join("config"),
            notes_dir: temp_dir.path().join("notes"),
            templates_dir: temp_dir.path().join("templates"),
            skip_dir_patterns: Vec::new(),
            frontmatter_policy: crate::frontmatter::WritePolicy::default(),
        };
        let preset = crate::config::KeybindPreset::Vim;
        let path = storage.keybinds_path_for_preset(preset);

        let (keybinds, warnings) = storage.load_keybinds_with_preset(preset);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(path.exists());
        assert_eq!(keybinds.list, preset.base_keybinds().list);

        fs::remove_dir_all(storage.keybinds_dir()).unwrap();
        let (_, warnings) = storage.load_keybinds_with_preset(preset);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(path.exists());
    }
}
