pub use clin_core::config::*;

pub(crate) fn load() -> (anyhow::Result<ClinConfig>, Vec<String>) {
    let mut warnings = Vec::new();
    let result = ClinConfig::config_path()
        .and_then(crate::paths::discover)
        .and_then(|paths| ClinConfig::load_profile(&paths, &mut warnings));
    (result, warnings)
}

#[cfg(test)]
static CONFIG_TEST_MUTEX: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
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
        clear_config_path_override();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn custom_theme_appearance_end_to_end() {
        // Full pipeline: custom theme file → AppThemeColors → ThemeColors
        let _lock = ConfigTestGuard::lock();
        let dir = tempfile::tempdir().expect("temp dir");
        let config_path = dir.path().join("config.toml");
        std::fs::write(&config_path, b"[ui]\ntheme = \"redtest\"\n").unwrap();
        set_config_path_override(config_path);

        let themes_dir = dir.path().join("themes");
        std::fs::create_dir_all(&themes_dir).unwrap();
        std::fs::write(
            themes_dir.join("redtest.toml"),
            br##"[chrome]
accent = "#ff0000"
heading = "#00ff00"
success = "#0000ff"
warning = "#ffff00"
destructive = "#ff00ff"
muted = "#888888"
text = "#ffffff"
fg = "#ffffff"
border = "#444444"
tag = "#ffa500"
folder = "#00ffff"
highlight_fg = "#000000"
highlight_bg = "#ff0000"
background = "#000000"

[graph]
nodes = ["#ff0000","#00ff00","#0000ff","#ffff00","#ff00ff","#00ffff","#ffffff","#888888"]
chrome = "#444444"
text = "#cccccc"
fg = "#ffffff"
bg = "#000000"
"##,
        )
        .unwrap();

        // 1. ThemeColors via ClinConfig
        let mut config: crate::config::ClinConfig = toml::from_str(
            r#"[ui]
theme = "redtest"
"#,
        )
        .unwrap();
        config.graf.visual.graph_background = crate::config::Background::Solid;
        let tc = config.theme_colors();
        assert_eq!(
            tc.node_colors[0],
            Color::Rgb(255, 0, 0),
            "first node color from custom theme"
        );
        assert_eq!(tc.edge_color, Color::Rgb(0x44, 0x44, 0x44), "chrome color");
        assert_eq!(
            tc.background_color,
            Some(Color::Rgb(0, 0, 0)),
            "background from custom theme (solid)"
        );

        // 2. AppThemeColors via from_config
        let ui_config = crate::config::UiConfig {
            theme: "redtest".to_string(),
            background: crate::config::Background::Solid,
            ..Default::default()
        };
        let app_colors = crate::app_theme::AppThemeColors::from_config(&ui_config, &mut Vec::new());
        assert_eq!(
            app_colors.accent,
            ratatui::style::Color::Rgb(255, 0, 0),
            "accent from custom theme"
        );
        assert_eq!(
            app_colors.heading,
            ratatui::style::Color::Rgb(0, 255, 0),
            "heading from custom theme"
        );
        assert_eq!(
            app_colors.bg,
            Some(ratatui::style::Color::Rgb(0, 0, 0)),
            "background from custom theme"
        );
    }
}
