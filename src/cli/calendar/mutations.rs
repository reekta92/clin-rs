use super::failure;
use crate::calendar::{
    ical::Draft,
    store::{Data, Resource, Store},
};
use crate::cli::{
    CalendarEventTarget, CalendarLinkTarget, CalendarScope, ContentInput, context::CommandContext,
    output::Output,
};
use crate::operation::{ErrorCode, OperationError};
use crate::storage::Storage;
use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) fn link(
    storage: &Storage,
    store: Store,
    target: CalendarLinkTarget,
    linked: bool,
    cancelled: &AtomicBool,
) -> Result<Output> {
    let result = store.link_note(
        storage,
        &target.note,
        &target.id,
        target.if_match.as_deref(),
        linked,
        cancelled,
    )?;
    let output = Output::new(
        json!({"id": target.id, "path": target.note, "linked": linked,
        "revision": result.value,
        "calendar_revision": store.source_revision(), "changed": result.changed, "persisted": true}),
        format!("{}\t{}\n", target.note, target.id),
    )?;
    output.after_publication(result.publication)
}

pub(super) fn export(
    store: Store,
    output: std::path::PathBuf,
    overwrite: bool,
    cancelled: &AtomicBool,
) -> Result<Output> {
    let (source, count) = store
        .data
        .export_events(cancelled)
        .map_err(|error| failure(error, cancelled))?;
    ensure!(
        !cancelled.load(Ordering::Relaxed),
        OperationError::new(
            ErrorCode::Interrupted,
            "Calendar export cancelled before publication"
        )
    );
    let result = Output::new(
        json!({"path": output, "events": count, "revision": store.source_revision(),
        "persisted": true}),
        format!("{}\n", output.display()),
    )?;
    result.after_publication(if overwrite {
        crate::fsutil::atomic_write_preserving_permissions(&output, source.as_bytes())
    } else {
        crate::fsutil::atomic_create(&output, source.as_bytes())
    })
}

pub(super) fn mutate(
    storage: &Storage,
    mut store: Store,
    expected: Option<&str>,
    cancelled: &AtomicBool,
    edit: impl FnOnce(&mut Data) -> Result<Value>,
) -> Result<Output> {
    let crate::calendar::store::Publication {
        value: mut result,
        changed,
        publication,
    } = store.mutate(storage, expected, cancelled, edit)?;
    result["revision"] = json!(store.source_revision());
    result["changed"] = json!(changed);
    result["persisted"] = json!(true);
    Output::new(&result, format!("{result}\n"))?.after_publication(publication)
}

pub(super) fn series_scope(resource: &Resource, scope: Option<CalendarScope>) -> Result<()> {
    ensure!(
        !resource.recurring()? || scope.is_some(),
        OperationError::new(
            ErrorCode::InvalidInput,
            "Recurring event changes require --scope series"
        )
    );
    Ok(())
}

pub(super) fn create(
    context: &CommandContext,
    storage: &Storage,
    store: Store,
    content: ContentInput,
    collection: Option<String>,
    cancelled: &AtomicBool,
) -> Result<Output> {
    let draft: Draft = serde_json::from_str(&content.read_required()?)
        .map_err(|error| failure(error.into(), cancelled))?;
    mutate(storage, store, None, cancelled, |data| {
        let id = data.create_event(&draft, collection, &context.config.calendar.caldav)?;
        Ok(json!({"id": id, "pending_sync": data.resource(&id)?.collection.is_some()}))
    })
}

fn string_change<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> std::result::Result<Option<String>, D::Error> {
    String::deserialize(input).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Changes {
    #[serde(default, deserialize_with = "string_change")]
    title: Option<String>,
    #[serde(default, deserialize_with = "string_change")]
    start: Option<String>,
    #[serde(default, deserialize_with = "string_change")]
    end: Option<String>,
    #[serde(default, deserialize_with = "string_change")]
    location: Option<String>,
    #[serde(default, deserialize_with = "string_change")]
    description: Option<String>,
    #[serde(default, deserialize_with = "string_change")]
    repeat: Option<String>,
}

impl Changes {
    fn apply(self, mut draft: Draft) -> Draft {
        for (field, change) in [
            (&mut draft.title, self.title),
            (&mut draft.start, self.start),
            (&mut draft.end, self.end),
            (&mut draft.location, self.location),
            (&mut draft.description, self.description),
            (&mut draft.repeat, self.repeat),
        ] {
            if let Some(value) = change {
                *field = value;
            }
        }
        draft
    }
}

pub(super) fn update(
    context: &CommandContext,
    storage: &Storage,
    store: Store,
    target: CalendarEventTarget,
    content: ContentInput,
    cancelled: &AtomicBool,
) -> Result<Output> {
    let changes: Changes = serde_json::from_str(&content.read_required()?)
        .map_err(|error| failure(error.into(), cancelled))?;
    let CalendarEventTarget {
        id,
        if_match,
        scope,
    } = target;
    mutate(storage, store, Some(&if_match), cancelled, |data| {
        let resource = data.resource(&id)?;
        series_scope(resource, scope)?;
        let draft = changes.apply(Draft::from_source(&resource.source)?);
        ensure!(
            draft.repeat.is_empty() || scope.is_some(),
            OperationError::new(
                ErrorCode::InvalidInput,
                "Recurring event changes require --scope series"
            )
        );
        data.update_event(&id, &draft, &context.config.calendar.caldav)?;
        let resource = data.resource(&id)?;
        Ok(json!({"id": id, "pending_sync": resource.collection.is_some() && resource.dirty()}))
    })
}
