use super::{CacheCmd, Cli, Command, ConfigCmd, KeybindsCmd, StorageCmd, TemplatesCmd};
use crate::config::ClinConfig;
use crate::storage::Storage;
use crate::{console, migration, run_tui_session};
use anyhow::{Context, Result};
use clap::{CommandFactory, FromArgMatches};
use std::fs;
use std::io::{self, Write};

fn parse() -> Cli {
    let matches = Cli::command()
        .styles(crate::console::CLAP_STYLES)
        .get_matches();
    Cli::from_arg_matches(&matches).unwrap_or_else(|error| error.exit())
}

pub(crate) fn run() -> Result<()> {
    execute(parse())
}

pub fn entrypoint() -> std::process::ExitCode {
    let cli = parse();
    let json = cli.json;
    match execute(cli) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => super::output::write_error(&error, json).into(),
    }
}

fn execute(cli: Cli) -> Result<()> {
    if cli.command.is_none() || matches!(cli.command, Some(Command::Tui { .. })) {
        if cli.json {
            return Err(crate::operation::OperationError::new(
                crate::operation::ErrorCode::InvalidInput,
                "The TUI does not produce JSON results.",
            )
            .into());
        }
        if let Some(path) = cli.config {
            crate::config::set_config_path_override(path);
        }
        if let Some(vault) = cli.vault {
            crate::config::set_storage_path_override(crate::config::expand_path(
                &vault.to_string_lossy(),
            ));
        }
        let open = match cli.command {
            Some(Command::Tui { open }) => open,
            _ => None,
        };
        let mut app = crate::session::bootstrap_app(None, cli.setup)?;
        if let Some(path) = open {
            app.storage.load_document(&path)?;
            app.load_and_open_note(&path, None);
        }
        return run_tui_session(&mut app);
    }
    if cli.setup {
        return Err(crate::operation::OperationError::new(
            crate::operation::ErrorCode::InvalidInput,
            "--setup requires a TUI launch.",
        )
        .into());
    }
    if matches!(cli.command, Some(Command::Capabilities)) {
        return capabilities()?.write(cli.json);
    }
    let context = super::context::CommandContext::open(cli.config.clone(), cli.vault.clone())?;
    if let Some(Command::Notes { action }) = cli.command {
        return super::notes::run(&context, action)?.write(cli.json);
    }
    // The remaining command families retain their human output during the staged migration.
    if cli.json {
        return Err(crate::operation::OperationError::new(
            crate::operation::ErrorCode::Unsupported,
            "This command family has not yet migrated to JSON; inspect capabilities.",
        )
        .into());
    }
    if let Some(path) = cli.config {
        crate::config::set_config_path_override(path);
    }
    if let Some(vault) = cli.vault {
        crate::config::set_storage_path_override(crate::config::expand_path(
            &vault.to_string_lossy(),
        ));
    }
    match cli.command {
        Some(Command::Storage { action }) => run_storage(action),
        Some(Command::Keybinds { action }) => run_keybinds(action),
        Some(Command::Templates { action }) => run_templates(action),
        Some(Command::Config { action }) => run_config(action),
        Some(Command::Cache { action }) => run_cache(action),
        _ => unreachable!("TUI, notes, and capabilities handled above"),
    }
}

fn capabilities() -> Result<super::output::Output> {
    fn collect(command: &clap::Command, prefix: &str, paths: &mut Vec<serde_json::Value>) {
        for child in command.get_subcommands() {
            let path = if prefix.is_empty() {
                child.get_name().to_owned()
            } else {
                format!("{prefix} {}", child.get_name())
            };
            if child.get_subcommands().next().is_some() {
                collect(child, &path, paths);
            } else {
                let json = path == "capabilities" || path.starts_with("notes ");
                paths.push(serde_json::json!({"command": path, "json": json}));
            }
        }
    }
    let mut commands = Vec::new();
    collect(&Cli::command(), "", &mut commands);
    let text = commands
        .iter()
        .filter_map(|entry| entry["command"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    super::output::Output::new(
        serde_json::json!({"commands": commands,
        "saved_data_schema_version": super::output::SCHEMA_VERSION,
        "live_control": false, "platform": std::env::consts::OS}),
        text,
    )
}

fn prompt_migrate_default(
    to: &std::path::Path,
    info_msg: &str,
) -> Result<Option<std::path::PathBuf>> {
    let default = ClinConfig::default_storage_path()?;
    if default.exists() && default.is_dir() && default.as_path() != to {
        println!("{}", console::info(info_msg));
        println!(
            "Found data at default location: {}",
            console::path(&default)
        );
        print!("{}", console::warning("Migrate from there? [y/N]: "));
        io::stdout().flush()?;
        let mut input = String::new();
        io::stdin().read_line(&mut input)?;
        if input.trim().eq_ignore_ascii_case("y") {
            Ok(Some(default))
        } else {
            println!("{}", console::warning("Migration cancelled."));
            Ok(None)
        }
    } else {
        anyhow::bail!("No previous storage location found. Nothing to migrate.");
    }
}

fn run_storage(action: StorageCmd) -> Result<()> {
    match action {
        StorageCmd::Show => {
            let bootstrap = ClinConfig::load().0?;
            let effective = bootstrap.effective_storage_path()?;
            println!(
                "{} {}",
                console::bold("Storage path:"),
                console::path(&effective)
            );
            if bootstrap.has_custom_storage_path() {
                println!("{}", console::yellow("(custom path)"));
            } else {
                println!("{}", console::dim("(default path)"));
            }
            Ok(())
        }
        StorageCmd::Set { path } => {
            let mut bootstrap = ClinConfig::load().0?;
            let path = crate::config::expand_path(&path.to_string_lossy());
            let old_path = bootstrap.effective_storage_path()?;

            if !path.is_absolute() {
                anyhow::bail!("Storage path must be absolute: {}", path.display());
            }

            fs::create_dir_all(&path)
                .with_context(|| format!("failed to create directory: {}", path.display()))?;

            // Record storage migration in state.json (not in config.toml)
            if old_path.exists()
                && old_path != path
                && let Ok(paths) = crate::paths::AppPaths::discover(ClinConfig::config_path()?)
            {
                let _ = crate::local_state::record_storage_migration(
                    &paths.state_path(),
                    &old_path,
                    &path,
                );
            }

            bootstrap.set_storage_path(path.clone());
            bootstrap.save()?;

            println!(
                "{}",
                console::success(&format!("Storage path set to: {}", console::path(&path)))
            );

            // Check for migration hint
            if let Ok(paths) = crate::paths::AppPaths::discover(ClinConfig::config_path()?)
                && let Ok(state) = crate::local_state::LocalState::load(&paths.state_path())
                && state.storage_migration.is_some()
            {
                println!();
                println!(
                    "{}",
                    console::hint("Run 'clin storage migrate' to migrate your existing data.")
                );
            }

            Ok(())
        }
        StorageCmd::Reset => {
            let mut bootstrap = ClinConfig::load().0?;
            let old_path = bootstrap.effective_storage_path()?;
            let default = ClinConfig::default_storage_path()?;

            // Record migration before resetting
            if old_path != default
                && let Ok(paths) = crate::paths::AppPaths::discover(ClinConfig::config_path()?)
            {
                let _ = crate::local_state::record_storage_migration(
                    &paths.state_path(),
                    &old_path,
                    &default,
                );
            }

            bootstrap.reset_storage_path();
            bootstrap.save()?;
            println!(
                "{}",
                console::success(&format!(
                    "Storage path reset to default: {}",
                    console::path(&default)
                ))
            );
            Ok(())
        }
        StorageCmd::Migrate { legacy_layout } => {
            let bootstrap = ClinConfig::load().0?;
            let to = bootstrap.effective_storage_path()?;

            // Read storage migration from state.json
            let from = if let Ok(paths) =
                crate::paths::AppPaths::discover(ClinConfig::config_path()?)
            {
                if let Ok(state) = crate::local_state::LocalState::load(&paths.state_path()) {
                    if let Some(ref m) = state.storage_migration {
                        let prev = m.previous_path.clone();
                        if prev.exists() && prev.is_dir() {
                            prev
                        } else {
                            match prompt_migrate_default(
                                &to,
                                "Recorded previous path does not exist.",
                            )? {
                                Some(p) => p,
                                None => return Ok(()),
                            }
                        }
                    } else {
                        match prompt_migrate_default(&to, "No previous storage path recorded.")? {
                            Some(p) => p,
                            None => return Ok(()),
                        }
                    }
                } else {
                    match prompt_migrate_default(&to, "No previous storage path recorded.")? {
                        Some(p) => p,
                        None => return Ok(()),
                    }
                }
            } else {
                match prompt_migrate_default(&to, "No previous storage path recorded.")? {
                    Some(p) => p,
                    None => return Ok(()),
                }
            };

            if from == to {
                anyhow::bail!("Source and destination are the same. Nothing to migrate.");
            }

            println!("{}", console::bold("Migrating data:"));
            println!("  {} {}", console::dim("From:"), console::path(&from));
            println!("  {} {}", console::dim("To:"), console::path(&to));
            println!();

            fs::create_dir_all(&to)
                .with_context(|| format!("failed to create destination: {}", to.display()))?;

            let (migrated_count, skipped_count, _) = if legacy_layout {
                migration::migrate_legacy_vault_with_conflict(&from, &to, None)?
            } else {
                migration::migrate_note_files_with_conflict(&from, &to, None)?
            };

            // Clear storage migration record after successful migration
            if let Ok(paths) = crate::paths::AppPaths::discover(ClinConfig::config_path()?) {
                let state_path = paths.state_path();
                let _ = crate::local_state::LocalState::update(&state_path, |s| {
                    s.storage_migration = None;
                    Ok(())
                });
            }

            println!();
            println!("{}", console::success("Migration complete!"));
            println!(
                "  {} {}",
                console::dim("Migrated:"),
                console::bold(&format!("{migrated_count} items"))
            );
            if skipped_count > 0 {
                println!(
                    "  {} {}",
                    console::dim("Skipped:"),
                    console::yellow(&format!("{skipped_count} items"))
                );
            }
            println!();
            println!("Your old data remains at: {}", console::path(&from));
            println!(
                "{}",
                console::dim(
                    "Keep the source until files, subnotes, recovery records, and any external legacy keys are verified."
                )
            );

            Ok(())
        }
    }
}

fn run_keybinds(action: KeybindsCmd) -> Result<()> {
    match action {
        KeybindsCmd::Show => {
            let (storage, _) = Storage::init();
            let storage = storage?;
            let config = crate::config::ClinConfig::load().0.unwrap_or_default();
            println!(
                "{}",
                storage
                    .keybinds_path_for_preset(config.core.keybind_preset)
                    .display()
            );
            Ok(())
        }
        KeybindsCmd::Export => {
            let (storage, _) = Storage::init();
            let storage = storage?;
            let config = crate::config::ClinConfig::load().0.unwrap_or_default();
            let preset = config.core.keybind_preset;
            let (keybinds, _warnings) = storage.load_keybinds_with_preset(preset);
            let toml = keybinds.to_toml();
            let content = toml::to_string_pretty(&toml)?;
            println!("{content}");
            Ok(())
        }
        KeybindsCmd::Reset => {
            let (storage, _) = Storage::init();
            let storage = storage?;
            let config = crate::config::ClinConfig::load().0.unwrap_or_default();
            let preset = config.core.keybind_preset;
            let keybinds = preset.base_keybinds();
            storage.save_keybinds_for_preset(&keybinds, preset)?;
            println!("{}", console::success("Keybinds reset to defaults"));
            println!(
                "{} {}",
                console::dim("Keybinds file:"),
                console::path(storage.keybinds_path_for_preset(preset))
            );
            Ok(())
        }
    }
}

fn run_templates(action: TemplatesCmd) -> Result<()> {
    let (config_res, _) = ClinConfig::load();
    let config = config_res.unwrap_or_default();
    if !config.features.templates.is_enabled() {
        anyhow::bail!("Templates disabled ([features] templates = false)");
    }
    match action {
        TemplatesCmd::List => {
            let (storage, _) = Storage::init();
            let storage = storage?;
            let templates = storage.list_templates()?;

            if templates.is_empty() {
                println!("{}", console::info("No templates found."));
                println!(
                    "Templates directory: {}",
                    console::path(&storage.templates_dir)
                );
                println!();
                println!(
                    "{}",
                    console::hint("Run 'clin templates init' to create example templates.")
                );
            } else {
                println!("{}\n", console::bold("Available templates:"));
                for (i, t) in templates.iter().enumerate() {
                    println!(
                        "  {} {} {}",
                        console::dim(&format!("{}.", i + 1)),
                        console::bold(&t.name),
                        console::dim(&format!("({})", t.filename))
                    );
                }
                println!(
                    "\nTemplates directory: {}",
                    console::path(&storage.templates_dir)
                );
            }
            Ok(())
        }
        TemplatesCmd::Init => {
            let (storage, _) = Storage::init();
            let storage = storage?;
            storage.create_example_templates()?;
            println!(
                "{}",
                console::success(&format!(
                    "Example templates created in: {}",
                    console::path(&storage.templates_dir)
                ))
            );

            let templates = storage.list_templates()?;
            for t in templates {
                println!(
                    "  {} {} {}",
                    console::dim("-"),
                    console::bold(&t.name),
                    console::dim(&format!("({})", t.filename))
                );
            }
            Ok(())
        }
    }
}

fn run_config(action: ConfigCmd) -> Result<()> {
    match action {
        ConfigCmd::Show => {
            let path = ClinConfig::config_path()?;
            println!("{}", console::path(&path));
            Ok(())
        }
        ConfigCmd::Edit => {
            let path = ClinConfig::config_path()?;
            let editor = std::env::var("VISUAL")
                .or_else(|_| std::env::var("EDITOR"))
                .map_err(|_| {
                    anyhow::anyhow!(
                        "no editor set; define $VISUAL or $EDITOR (e.g. export EDITOR=nvim)"
                    )
                })?;
            std::process::Command::new(&editor)
                .arg(&path)
                .status()
                .with_context(|| format!("failed to launch editor: {editor}"))?;
            Ok(())
        }
        ConfigCmd::Reset => {
            let _ = ClinConfig::reset()?;
            println!(
                "{}",
                console::success("Configuration reset to default values.")
            );
            Ok(())
        }
    }
}

fn run_cache(action: CacheCmd) -> Result<()> {
    match action {
        CacheCmd::Reset => {
            let (storage, _) = Storage::init();
            let storage = storage?;
            let app_paths = crate::paths::AppPaths::discover(ClinConfig::config_path()?)?;
            let vault_id = crate::local_state::vault_identity_path(&storage.data_dir)?;
            let digest = crate::paths::vault_cache_digest(&vault_id);
            let scoped_cache = app_paths.scoped_summary_cache_path(digest);

            let mut cache_locations = vec![scoped_cache, app_paths.summary_cache_path()];
            cache_locations.push(app_paths.config_root_cache_path());
            let default_root = app_paths.default_config_root_cache_path();
            if !cache_locations.contains(&default_root) {
                cache_locations.push(default_root);
            }

            let mut any_removed = false;
            for path in &cache_locations {
                if crate::fsutil::remove_file_if_exists(path).with_context(|| {
                    format!("failed to remove note-summary cache: {}", path.display())
                })? {
                    any_removed = true;
                    println!(
                        "{}",
                        console::success(&format!(
                            "Note-summary cache cleared: {}",
                            console::path(path)
                        ))
                    );
                }
            }

            if !any_removed {
                println!(
                    "{}",
                    console::info(&format!(
                        "Note-summary cache already empty: {}",
                        console::path(&cache_locations[0])
                    ))
                );
            }
            Ok(())
        }
    }
}
