use super::GoalsCmd;
use super::context::CommandContext;
use super::output::Output;
use crate::config::{ClinConfig, document};
use crate::goals::DailyProgress;
use crate::local_state::LocalState;
use crate::operation::{ErrorCode, OperationError};
use crate::storage::Storage;
use anyhow::{Result, ensure};
use serde_json::json;

pub(super) fn record_saved(
    context: &CommandContext,
    storage: &Storage,
    path: &str,
    before: Option<&str>,
    after: &str,
    mut output: Output,
) -> Result<Output> {
    if !context.config.features.goals.is_enabled() {
        return Ok(output);
    }
    let result = crate::paths::AppPaths::discover(context.config_path.clone()).and_then(|paths| {
        crate::goals::record_saved_note(&paths.state_path(), &storage.data_dir, path, before, after)
    });
    match result {
        Ok(Some(_)) => output.data["goals_recorded"] = json!(true),
        Ok(None) => {}
        Err(error) => {
            output.partial = true;
            output.data["goals_recorded"] = json!(
                error
                    .downcast_ref::<OperationError>()
                    .is_some_and(|failure| failure.details["published"] == true)
            );
            output.data["goals_error"] = serde_json::to_value(OperationError::new(
                crate::operation::error_code(&error),
                format!("{error:#}"),
            ))?;
            output.warnings.push(format!(
                "Document saved, but goals progress could not be recorded: {error:#}"
            ));
        }
    }
    Ok(output)
}

pub(super) fn run(context: &CommandContext, action: GoalsCmd) -> Result<Output> {
    let paths = crate::paths::AppPaths::discover(context.config_path.clone())?;
    let path = paths.state_path();
    let today = chrono::Local::now().date_naive().to_string();
    if matches!(action, GoalsCmd::Get) {
        let state = LocalState::read_existing(&path)?;
        let progress = state.goals.for_date(&today);
        return Output::new(
            json!({"enabled": context.config.features.goals.is_enabled(),
            "targets": context.config.goals, "progress": progress, "scope": "application", "state_path": path}),
            format!(
                "{}\t{} words\t{} notes\n",
                progress.date,
                progress.words_written,
                progress.notes_modified.len()
            ),
        );
    }
    ensure!(
        context.config.features.goals.is_enabled(),
        OperationError::new(ErrorCode::FeatureDisabled, "Goals are disabled.")
    );
    match action {
        GoalsCmd::Set { words, notes } => {
            let locked = document::ConfigFile::lock(&context.config_path, false)?;
            let mut config = ClinConfig::read_existing(
                &locked.path,
                context
                    .config
                    .saved_source
                    .as_ref()
                    .is_some_and(|(_, source)| source.is_none()),
            )?;
            ensure!(
                config.features.goals.is_enabled(),
                OperationError::new(ErrorCode::FeatureDisabled, "Goals are disabled.")
            );
            let before = config.goals.clone();
            if let Some(words) = words {
                config.goals.word_goal = words;
            }
            if let Some(notes) = notes {
                config.goals.note_goal = notes;
            }
            let changed = config.goals != before;
            if changed {
                config.save_locked(&locked)?;
            }
            Output::new(
                json!({"path": locked.path, "targets": config.goals, "changed": changed, "persisted": true}),
                "Goals targets saved.\n",
            )
        }
        GoalsCmd::Reset { yes } => {
            ensure!(
                yes,
                OperationError::new(ErrorCode::InvalidInput, "Goals reset requires --yes.")
            );
            let state = LocalState::update_strict(&path, |state| {
                state.goals = DailyProgress {
                    date: today,
                    ..DailyProgress::default()
                };
                Ok(())
            })?;
            Output::new(
                json!({"state_path": path, "progress": state.goals, "scope": "application", "persisted": true}),
                "Today's goals progress reset.\n",
            )
        }
        GoalsCmd::Get => unreachable!("get dispatched above"),
    }
}
