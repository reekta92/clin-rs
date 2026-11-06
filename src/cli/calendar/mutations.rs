use super::failure;
use crate::calendar::{
    ical::Draft,
    store::{Data, Resource, Store},
};
use crate::cli::{
    CalendarEventTarget, CalendarScope, ContentInput, context::CommandContext, output::Output,
};
use crate::operation::{ErrorCode, OperationError};
use crate::storage::Storage;
use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) fn mutate(
    storage: &Storage,
    mut store: Store,
    expected: Option<&str>,
    cancelled: &AtomicBool,
    edit: impl FnOnce(&mut Data) -> Result<Value>,
) -> Result<Output> {
    let _writer = storage.saved_data_writer()?;
    let _calendar = storage.calendar_guard()?;
    store.check_current(storage)?;
    if let Some(expected) = expected {
        store.check_revision(expected)?;
    }
    let mut data = (*store.data).clone();
    let mut result = edit(&mut data).map_err(|error| failure(error, cancelled))?;
    let changed = data != *store.data;
    ensure!(
        !cancelled.load(Ordering::Relaxed),
        OperationError::new(
            ErrorCode::Interrupted,
            "Calendar operation cancelled before publication"
        )
    );
    let publication = store.save_locked(storage, data);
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
