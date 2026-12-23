use super::{base_path, invalid, operation_error, parse, saved};
use crate::bases::{
    authoring::validate_edit,
    format::{BaseDocument, Layout},
};
use crate::cli::output::Output;
use crate::cli::{
    BaseMutation, BasesFieldsCmd, BasesFormulasCmd, BasesPropertiesCmd, BasesViewsCmd,
};
use crate::operation::{ErrorCode, OperationError};
use crate::storage::Storage;
use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, atomic::AtomicBool};

fn name(value: &str) -> Result<()> {
    ensure!(
        !value.trim().is_empty() && !value.chars().any(char::is_control),
        OperationError::new(
            ErrorCode::InvalidInput,
            "Names must be nonempty and contain no control characters"
        )
    );
    Ok(())
}

fn yaml(source: &str) -> Result<serde_yaml_ng::Value> {
    let value: serde_json::Value =
        serde_json::from_str(source).map_err(|error| invalid(error.into()))?;
    serde_yaml_ng::to_value(value).map_err(|error| invalid(error.into()))
}

fn mutate(
    storage: &Storage,
    target: BaseMutation,
    edit: impl FnOnce(&BaseDocument) -> Result<(BaseDocument, usize)>,
) -> Result<Output> {
    base_path(storage, &target.path)?;
    let writer = storage.saved_data_writer()?;
    let before = storage.load_document(&target.path)?;
    if let Some(revision) = target.if_match {
        before.check_revision(&revision)?;
    }
    let document = parse(before.source())?;
    let (updated, view) = edit(&document).map_err(invalid)?;
    validate_edit(&document, &updated, view).map_err(invalid)?;
    let snapshot = writer.save_document(&before, updated.source())?;
    let mut output = saved(&snapshot, before.source() != snapshot.source())?;
    for (index, view) in updated.config.views.iter().enumerate() {
        if let Err(error) = crate::bases::query::Query::compile(&updated, index) {
            output.warnings.push(format!(
                "View {:?} remains unavailable: {error:#}",
                view.name
            ));
        }
    }
    Ok(output)
}

pub(super) fn views(storage: &Storage, action: BasesViewsCmd) -> Result<Output> {
    match action {
        BasesViewsCmd::List { path } => {
            base_path(storage, &path)?;
            let snapshot = storage.load_document(&path)?;
            let document = parse(snapshot.source())?;
            Output::new(
                json!({"path": path, "revision": snapshot.revision(), "items":
                document.config.views.iter().enumerate().map(|(index, view)| json!({
                    "index": index, "name": view.name, "layout": view.layout.name(),
                    "supported": view.layout.supported(),
                })).collect::<Vec<_>>(), "complete": true}),
                document
                    .config
                    .views
                    .iter()
                    .map(|view| view.name.as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
                    + "\n",
            )
        }
        BasesViewsCmd::Add {
            target,
            name: view,
            layout,
        } => {
            name(&view)?;
            mutate(storage, target, |document| {
                Ok((
                    document.add_view(&Layout::from_name(&layout), &view)?,
                    document.config.views.len(),
                ))
            })
        }
        BasesViewsCmd::Set {
            target,
            view,
            key,
            value,
        } => {
            name(&key)?;
            let value = yaml(&value)?;
            mutate(storage, target, |document| {
                let (index, _) = document.view(Some(&view))?;
                let updated = document.set_view_field(index, &key, Some(&value))?;
                if key == "name" {
                    name(&updated.config.views[index].name)?;
                }
                Ok((updated, index))
            })
        }
        BasesViewsCmd::Unset { target, view, key } => {
            name(&key)?;
            mutate(storage, target, |document| {
                let (index, _) = document.view(Some(&view))?;
                Ok((document.set_view_field(index, &key, None)?, index))
            })
        }
        BasesViewsCmd::Remove { target, view, yes } => {
            ensure!(
                yes,
                OperationError::new(ErrorCode::InvalidInput, "Removing a view requires --yes")
            );
            mutate(storage, target, |document| {
                let (index, _) = document.view(Some(&view))?;
                Ok((document.remove_view(index)?, usize::MAX))
            })
        }
    }
}

pub(super) fn formulas(storage: &Storage, action: BasesFormulasCmd) -> Result<Output> {
    match action {
        BasesFormulasCmd::List { path } => {
            base_path(storage, &path)?;
            let snapshot = storage.load_document(&path)?;
            let document = parse(snapshot.source())?;
            Output::new(
                json!({"path": path, "revision": snapshot.revision(),
                "formulas": document.config.formulas}),
                format!("{}\n", serde_json::to_string(&document.config.formulas)?),
            )
        }
        BasesFormulasCmd::Set {
            target,
            name: formula,
            expression,
        } => {
            name(&formula)?;
            mutate(storage, target, |document| {
                let updated = document.set_formula(&formula, Some(&expression))?;
                crate::bases::eval::Formulas::compile(&updated.config.formulas)?;
                Ok((updated, usize::MAX))
            })
        }
        BasesFormulasCmd::Remove {
            target,
            name: formula,
        } => {
            name(&formula)?;
            mutate(storage, target, |document| {
                Ok((document.set_formula(&formula, None)?, usize::MAX))
            })
        }
    }
}

pub(super) fn fields(storage: &Storage, action: BasesFieldsCmd) -> Result<Output> {
    let (target, key, value) = match action {
        BasesFieldsCmd::Set { target, key, value } => (target, key, Some(yaml(&value)?)),
        BasesFieldsCmd::Unset { target, key } => (target, key, None),
    };
    mutate(storage, target, |document| {
        Ok((document.set_global_field(&key, value.as_ref())?, usize::MAX))
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Target {
    path: String,
    revision: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PropertyEdit {
    targets: Vec<Target>,
    #[serde(default)]
    set: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    remove: Vec<String>,
}

pub(super) fn properties(storage: &Storage, action: BasesPropertiesCmd) -> Result<Output> {
    let BasesPropertiesCmd::Apply { content } = action;
    let edit: PropertyEdit =
        serde_json::from_str(&content.read_required()?).map_err(|error| invalid(error.into()))?;
    ensure!(
        !edit.targets.is_empty() && edit.targets.len() <= 1000,
        OperationError::new(
            ErrorCode::InvalidInput,
            "Supply between 1 and 1000 property targets"
        )
    );
    let mut changes = BTreeMap::new();
    for (key, value) in edit.set {
        let key = crate::bases::edits::property_key(&key)
            .map_err(invalid)?
            .to_owned();
        ensure!(
            changes
                .insert(key, Some(serde_yaml_ng::to_value(value)?))
                .is_none(),
            OperationError::new(ErrorCode::InvalidInput, "Property keys must be unique")
        );
    }
    for key in edit.remove {
        let key = crate::bases::edits::property_key(&key)
            .map_err(invalid)?
            .to_owned();
        ensure!(
            changes.insert(key, None).is_none(),
            OperationError::new(
                ErrorCode::InvalidInput,
                "A property cannot be set and removed in one operation"
            )
        );
    }
    ensure!(
        !changes.is_empty(),
        OperationError::new(ErrorCode::InvalidInput, "Supply a set or remove operation")
    );
    let mut ids = BTreeSet::new();
    for target in &edit.targets {
        storage.document_path(&target.path)?;
        ensure!(
            Path::new(&target.path)
                .extension()
                .is_some_and(|ext| ext == "md"),
            OperationError::new(
                ErrorCode::Unsupported,
                "Bases property targets must be Markdown notes"
            )
        );
        ensure!(
            ids.insert(target.path.clone()),
            OperationError::new(ErrorCode::InvalidInput, "Property targets must be unique")
        );
    }
    let cancelled = Arc::new(AtomicBool::new(false));
    let _signal = crate::cli::input::InterruptGuard::new(&cancelled)?;
    let writer = storage.saved_data_writer()?;
    let metadata = storage
        .load_vault_metadata(&cancelled)
        .map_err(|error| operation_error(error, &cancelled))?;
    let snapshots = crate::bases::edits::prepare(
        storage,
        &metadata,
        &edit
            .targets
            .iter()
            .map(|target| target.path.clone())
            .collect::<Vec<_>>(),
        &cancelled,
    )
    .map_err(|error| operation_error(error, &cancelled))?;
    for (snapshot, target) in snapshots.iter().zip(&edit.targets) {
        snapshot.check_revision(&target.revision)?;
    }
    let mut items: BTreeMap<_, _> = snapshots
        .iter()
        .map(|snapshot| {
            (
                snapshot.id().to_owned(),
                json!({"path": snapshot.id(), "revision": snapshot.revision(), "changed": false}),
            )
        })
        .collect();
    let transaction = crate::bases::edits::commit_saved(
        &writer,
        snapshots,
        &changes.into_iter().collect::<Vec<_>>(),
        &cancelled,
    )
    .map_err(|error| operation_error(error, &cancelled))?;
    for change in &transaction.changes {
        items.insert(
            change.after.id().to_owned(),
            json!({"path": change.after.id(),
            "revision": change.after.revision(), "changed": true}),
        );
    }
    Output::new(
        json!({"items": items.into_values().collect::<Vec<_>>(), "complete": true,
        "changed": !transaction.changes.is_empty(), "persisted": true}),
        format!("{} documents changed\n", transaction.changes.len()),
    )
}
