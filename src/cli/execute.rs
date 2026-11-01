use super::{Cli, Command, ConfigCmd, KeybindsCmd, StorageCmd, TemplatesCmd};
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
    if matches!(
        cli.command,
        Some(Command::Config {
            action: ConfigCmd::Show
        })
    ) {
        let path = cli.config.map_or_else(ClinConfig::config_path, Ok)?;
        return super::output::Output::new(
            serde_json::json!({"path": path}),
            format!("{}\n", path.display()),
        )?
        .write(cli.json);
    }
    let context = super::context::CommandContext::open(cli.config.clone(), cli.vault.clone())?;
    if let Some(Command::Folders { action }) = cli.command {
        return super::folders::run(&context, action)?.write(cli.json);
    }
    if let Some(Command::Search(args)) = cli.command {
        return super::discovery::search(&context, args)?.write(cli.json);
    }
    if let Some(command) = &cli.command
        && let Some(output) = super::discovery::run(&context, command)?
    {
        return output.write(cli.json);
    }
    if let Some(command) = &cli.command
        && let Some(output) = super::management::run(&context, command)?
    {
        return output.write(cli.json);
    }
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
        Some(Command::Cache { .. } | Command::Vaults { .. } | Command::Maintenance { .. }) => {
            unreachable!("management command dispatched above")
        }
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
                let json = path == "capabilities"
                    || path == "search"
                    || matches!(path.as_str(), "links" | "backlinks" | "outline")
                    || path.starts_with("files ")
                    || path.starts_with("folders ")
                    || path.starts_with("notes ")
                    || path.starts_with("cache ")
                    || path.starts_with("maintenance ")
                    || path.starts_with("vaults ")
                    || matches!(
                        path.as_str(),
                        "config show"
                            | "storage show"
                            | "templates list"
                            | "keybinds show"
                            | "keybinds export"
                    );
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
        StorageCmd::Show => unreachable!("read command dispatched above"),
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
        KeybindsCmd::Show | KeybindsCmd::Export => unreachable!("read command dispatched above"),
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
        TemplatesCmd::List { .. } => unreachable!("read command dispatched above"),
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
        ConfigCmd::Show => unreachable!("read command dispatched above"),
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
