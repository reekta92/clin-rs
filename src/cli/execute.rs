use super::{Cli, Command, TemplatesCmd};
use crate::config::ClinConfig;
use crate::storage::Storage;
use crate::{console, run_tui_session};
use anyhow::Result;
use clap::{CommandFactory, FromArgMatches};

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
    if let Some(Command::Config { action }) = cli.command {
        return super::configuration::run(cli.config, action)?.write(cli.json);
    }
    let context = super::context::CommandContext::open(cli.config.clone(), cli.vault.clone())?;
    if let Some(Command::Storage { action }) = cli.command {
        return super::maintenance::storage(&context, action)?.write(cli.json);
    }
    if let Some(Command::Maintenance { action }) = cli.command {
        return super::maintenance::run(&context, action)?.write(cli.json);
    }
    if let Some(Command::Keybinds { preset, action }) = cli.command {
        return super::keybindings::run(&context, preset, action)?.write(cli.json);
    }
    if let Some(Command::Vaults { action }) = cli.command {
        return super::vaults::run(&context, action)?.write(cli.json);
    }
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
        Some(Command::Storage { .. }) => unreachable!("storage dispatched above"),
        Some(Command::Keybinds { .. }) => unreachable!("keybindings dispatched above"),
        Some(Command::Templates { action }) => run_templates(action),
        Some(Command::Config { .. }) => unreachable!("config dispatched above"),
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
                    || path.starts_with("config ")
                    || path.starts_with("keybinds ")
                    || path.starts_with("storage ")
                    || path.starts_with("cache ")
                    || path.starts_with("maintenance ")
                    || path.starts_with("vaults ")
                    || path == "templates list";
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
