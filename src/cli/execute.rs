use super::{Cli, Command};
use crate::run_tui_session;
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
    // Clap does not catch every conflict involving an inherited global argument.
    if cli.json
        && matches!(
            &cli.command,
            Some(Command::Canvas {
                action: super::CanvasCmd::Get { raw: true, .. }
            }) | Some(Command::Draw {
                action: super::DrawCmd::Get { raw: true, .. }
            }) | Some(Command::Bases {
                action: super::BasesCmd::Get { raw: true, .. }
            }) | Some(Command::Notes {
                action: super::NotesCmd::Get { raw: true, .. }
            }) | Some(Command::Subnotes {
                action: super::SubnotesCmd::Get { raw: true, .. }
            }) | Some(Command::Templates {
                action: super::TemplatesCmd::Get { raw: true, .. }
                    | super::TemplatesCmd::Render { raw: true, .. }
            }) | Some(Command::Calendar {
                action: super::CalendarCmd::Events {
                    action: super::CalendarEventsCmd::Get { raw: true, .. }
                }
            })
        )
    {
        return Err(crate::operation::OperationError::new(
            crate::operation::ErrorCode::InvalidInput,
            "--raw conflicts with --json.",
        )
        .into());
    }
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
            app.storage.load_direct_document(&path)?;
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
    if let Some(Command::Templates { action }) = cli.command {
        return super::templates::run(&context, action)?.write(cli.json);
    }
    if let Some(Command::Subnotes { action }) = cli.command {
        return super::subnotes::run(&context, action)?.write(cli.json);
    }
    if let Some(Command::Tasks { action }) = cli.command {
        return super::tasks::run(&context, action)?.write(cli.json);
    }
    if let Some(Command::Goals { action }) = cli.command {
        return super::goals::run(&context, action)?.write(cli.json);
    }
    if let Some(Command::Bases { action }) = cli.command {
        return super::bases::run(&context, action)?.write(cli.json);
    }
    if let Some(Command::Calendar { action }) = cli.command {
        return super::calendar::run(&context, action)?.write(cli.json);
    }
    if let Some(Command::Graph { action }) = cli.command {
        return super::graph::run(&context, action)?.write(cli.json);
    }
    if let Some(Command::Canvas { action }) = cli.command {
        return super::canvas::run(&context, action)?.write(cli.json);
    }
    if let Some(Command::Draw { action }) = cli.command {
        return super::draw::run(&context, action)?.write(cli.json);
    }
    if let Some(Command::Trash { action }) = cli.command {
        return super::trash::run(&context, action)?.write(cli.json);
    }
    if let Some(Command::Vaults { action }) = cli.command {
        return super::vaults::run(&context, action)?.write(cli.json);
    }
    if let Some(Command::Folders { action }) = cli.command {
        return super::folders::run(&context, action)?.write(cli.json);
    }
    if let Some(Command::Attachments { action }) = cli.command {
        return super::attachments::run(&context, action)?.write(cli.json);
    }
    if let Some(Command::Import { action }) = cli.command {
        return super::imports::run(&context, action)?.write(cli.json);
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
    unreachable!("all implemented commands dispatched above")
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
                    || path.starts_with("attachments ")
                    || path.starts_with("import ")
                    || path.starts_with("folders ")
                    || path.starts_with("notes ")
                    || path.starts_with("subnotes ")
                    || path.starts_with("tasks ")
                    || path.starts_with("goals ")
                    || path.starts_with("bases ")
                    || path.starts_with("calendar ")
                    || path.starts_with("graph ")
                    || path.starts_with("canvas ")
                    || path.starts_with("draw ")
                    || path.starts_with("trash ")
                    || path.starts_with("config ")
                    || path.starts_with("keybinds ")
                    || path.starts_with("storage ")
                    || path.starts_with("cache ")
                    || path.starts_with("maintenance ")
                    || path.starts_with("vaults ")
                    || path.starts_with("templates ");
                let platform_supported = !path.starts_with("trash ")
                    || cfg!(all(
                        unix,
                        not(target_os = "macos"),
                        not(target_os = "ios"),
                        not(target_os = "android")
                    ));
                paths.push(serde_json::json!({"command": path, "json": json,
                    "platform_supported": platform_supported}));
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

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn global_json_before_subcommands_cannot_hide_raw_conflicts() {
        for arguments in [
            vec!["notes", "get", "note.md"],
            vec!["subnotes", "get", "note.md", "1"],
            vec!["templates", "get", "note.toml"],
            vec!["templates", "render", "note.toml"],
            vec!["bases", "get", "inventory.base"],
            vec!["calendar", "events", "get", "event"],
            vec!["canvas", "get", "board.canvas"],
            vec!["draw", "get", "art.draw"],
        ] {
            let mut args = vec!["clin", "--json"];
            args.extend(arguments);
            args.push("--raw");
            let cli =
                Cli::try_parse_from(args).expect("global flag conflict needs execution guard");
            let error = execute(cli).expect_err("raw must not emit a JSON envelope");
            assert_eq!(
                crate::operation::error_code(&error),
                crate::operation::ErrorCode::InvalidInput
            );
            assert_eq!(error.to_string(), "--raw conflicts with --json.");
        }
    }
}
