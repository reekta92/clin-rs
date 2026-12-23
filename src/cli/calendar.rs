use super::context::CommandContext;
use super::output::Output;
use super::{CalendarCmd, CalendarConflictsCmd, CalendarEventsCmd, Pagination};
use crate::calendar::{
    ical,
    store::{self, Resource, Store},
};
use crate::operation::{ErrorCode, OperationError};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

mod mutations;
mod sync;

fn failure(error: anyhow::Error, cancelled: &AtomicBool) -> anyhow::Error {
    if crate::operation::error_code(&error) != ErrorCode::PartialCompletion
        && cancelled.load(Ordering::Relaxed)
    {
        OperationError::new(ErrorCode::Interrupted, "Calendar operation cancelled").into()
    } else if error.downcast_ref::<OperationError>().is_some()
        || error.downcast_ref::<std::io::Error>().is_some()
    {
        error
    } else {
        OperationError::new(ErrorCode::InvalidInput, format!("Calendar: {error:#}")).into()
    }
}

fn resource(resource: &Resource) -> (Value, Option<String>) {
    let draft = ical::Draft::from_source(&resource.source);
    let warning = draft
        .as_ref()
        .err()
        .map(|error| format!("{}: {error:#}; source retained", resource.id));
    let event = draft.ok().map(|draft| {
        json!({
            "title": draft.title, "start": draft.start, "end": draft.end,
            "location": draft.location, "description": draft.description, "repeat": draft.repeat,
        })
    });
    (
        json!({"id": resource.id, "uid": ical::parse(&resource.source).and_then(|doc| ical::uid(&doc)).ok(),
        "event": event, "collection": resource.collection, "deleted": resource.deleted,
        "pending_sync": resource.collection.is_some() && resource.dirty(), "conflict": resource.conflict.is_some()}),
        warning,
    )
}

fn collection(
    store: &Store,
    items: Vec<Value>,
    page: &Pagination,
    warnings: Vec<String>,
) -> Result<Output> {
    let mut output = super::discovery::collection(items, page, warnings)?;
    output.data["revision"] = json!(store.source_revision());
    Ok(output)
}

pub(super) fn run(context: &CommandContext, action: CalendarCmd) -> Result<Output> {
    ensure!(
        context.config.features.calendar.is_enabled(),
        OperationError::new(ErrorCode::FeatureDisabled, "Calendar is disabled")
    );
    let storage = context.storage()?;
    let cancelled = Arc::new(AtomicBool::new(false));
    let _signal = super::input::InterruptGuard::new(&cancelled)?;
    if let CalendarCmd::Sync { account, timeout } = action {
        return sync::run(context, &storage, account.as_deref(), timeout, &cancelled);
    }
    let store = Store::load(&storage).map_err(|error| failure(error, &cancelled))?;
    match action {
        CalendarCmd::Sync { .. } => unreachable!(),
        CalendarCmd::Import { source, if_match } => {
            let source = crate::storage::documents::read_bounded_text(&source, ical::MAX_BYTES)?;
            let resources = ical::prepare_import(&source, &cancelled)
                .map_err(|error| failure(error, &cancelled))?;
            mutations::mutate(&storage, store, if_match.as_deref(), &cancelled, |data| {
                let ids = data.import_events(resources, &cancelled)?;
                Ok(json!({"imported": ids.len(), "ids": ids}))
            })
        }
        CalendarCmd::Export { output, overwrite } => {
            mutations::export(store, output, overwrite, &cancelled)
        }
        CalendarCmd::Links {
            action: super::CalendarLinksCmd::Add { target },
        } => mutations::link(&storage, store, target, true, &cancelled),
        CalendarCmd::Links {
            action: super::CalendarLinksCmd::Remove { target },
        } => mutations::link(&storage, store, target, false, &cancelled),
        CalendarCmd::Events {
            action:
                CalendarEventsCmd::Create {
                    content,
                    collection,
                },
        } => mutations::create(context, &storage, store, content, collection, &cancelled),
        CalendarCmd::Events {
            action: CalendarEventsCmd::Update { target, content },
        } => mutations::update(context, &storage, store, target, content, &cancelled),
        CalendarCmd::Events {
            action: CalendarEventsCmd::Delete { target, yes },
        } => {
            ensure!(
                yes,
                OperationError::new(ErrorCode::InvalidInput, "Deleting an event requires --yes")
            );
            let super::CalendarEventTarget {
                id,
                if_match,
                scope,
            } = target;
            mutations::mutate(&storage, store, Some(&if_match), &cancelled, |data| {
                mutations::series_scope(data.resource(&id)?, scope)?;
                data.delete_event(&id, &context.config.calendar.caldav)?;
                Ok(json!({"id": id, "deleted": true,
                    "pending_sync": data.resources.iter().any(|item| item.id == id && item.deleted)}))
            })
        }
        CalendarCmd::Conflicts {
            action:
                CalendarConflictsCmd::Resolve {
                    id,
                    if_match,
                    choice,
                },
        } => mutations::mutate(&storage, store, Some(&if_match), &cancelled, |data| {
            data.resolve_conflict(&id, matches!(choice, super::CalendarConflictChoice::Local))?;
            Ok(json!({"id": id, "resolved": true, "choice": match choice {
                super::CalendarConflictChoice::Local => "local", super::CalendarConflictChoice::Remote => "remote",
            }}))
        }),
        CalendarCmd::Events {
            action: CalendarEventsCmd::Get { id, raw },
        } => {
            let item = store
                .data
                .resources
                .iter()
                .find(|item| item.id == id)
                .ok_or_else(|| {
                    OperationError::new(ErrorCode::NotFound, "Calendar event was not found")
                })?;
            let (mut data, warning) = resource(item);
            data["source"] = json!(item.source);
            data["revision"] = json!(store.source_revision());
            let mut output = Output::new(
                data,
                if raw {
                    item.source.clone()
                } else {
                    format!("{}\t{}\n{}", item.id, store.source_revision(), item.source)
                },
            )?;
            output.warnings.extend(warning);
            Ok(output)
        }
        CalendarCmd::Events {
            action: CalendarEventsCmd::List { deleted, page },
        } => {
            let mut resources: Vec<_> = store
                .data
                .resources
                .iter()
                .filter(|item| deleted || !item.deleted)
                .collect();
            resources.sort_by(|left, right| left.id.cmp(&right.id));
            let mut warnings = Vec::new();
            let items = resources
                .into_iter()
                .map(|item| {
                    let (data, warning) = resource(item);
                    warnings.extend(warning);
                    data
                })
                .collect();
            collection(&store, items, &page, warnings)
        }
        CalendarCmd::Collections { page } => {
            let mut collections: Vec<_> = store.data.collections.iter().map(|item|
                json!({"url": item.url, "name": item.name, "account": item.account, "writable": item.writable})
            ).collect();
            collections.sort_by(|left, right| left["url"].as_str().cmp(&right["url"].as_str()));
            collection(&store, collections, &page, Vec::new())
        }
        CalendarCmd::Conflicts {
            action: CalendarConflictsCmd::List { page },
        } => {
            let mut resources: Vec<_> = store
                .data
                .resources
                .iter()
                .filter(|item| item.conflict.is_some())
                .collect();
            resources.sort_by(|left, right| left.id.cmp(&right.id));
            let items = resources.into_iter().map(|item| json!({"id": item.id,
                "deleted": item.deleted, "collection": item.collection,
                "remote_deleted": item.conflict.as_ref().is_some_and(|conflict| conflict.remote.is_none()),
            })).collect();
            collection(&store, items, &page, Vec::new())
        }
        CalendarCmd::Occurrences { from, until, page } => {
            ensure!(
                until > from,
                OperationError::new(
                    ErrorCode::InvalidInput,
                    "--until must be later than --from; the end date is exclusive"
                )
            );
            let (events, mut warnings) = store::expand_events(&store.data, from, until, &cancelled)
                .map_err(|error| failure(error, &cancelled))?;
            let links = match store::note_links_cancelled(&storage, &cancelled) {
                Ok(mut links) => {
                    for notes in links.values_mut() {
                        notes.sort();
                        notes.dedup();
                    }
                    Some(links)
                }
                Err(error) if cancelled.load(Ordering::Relaxed) => {
                    return Err(failure(error, &cancelled));
                }
                Err(error) => {
                    warnings.push(format!("Note associations unavailable: {error:#}"));
                    None
                }
            };
            let zone = jiff::tz::TimeZone::system();
            let local = |time: jiff::Timestamp| {
                time.to_zoned(zone.clone())
                    .strftime("%Y-%m-%dT%H:%M:%S%:z")
                    .to_string()
            };
            let utc = |time: jiff::Timestamp| time.strftime("%Y-%m-%dT%H:%M:%S+00:00").to_string();
            let items = events.into_iter().map(|event| {
                let start = event.start_utc.map_or_else(|| event.start.date().to_string(), local);
                let end = event.end_utc.map_or_else(|| event.end.date().to_string(), local);
                json!({"id": event.resource, "title": event.title, "start": start, "end": end,
                    "start_utc": event.start_utc.map(utc),
                    "end_utc": event.end_utc.map(utc),
                    "all_day": event.all_day, "recurring": event.recurring,
                    "location": event.location, "description": event.description,
                    "linked_notes": links.as_ref().map(|links| links.get(&event.resource).cloned().unwrap_or_default()),
                })
            }).collect();
            let mut output = collection(&store, items, &page, warnings)?;
            output.data["from"] = json!(from.to_string());
            output.data["until"] = json!(until.to_string());
            Ok(output)
        }
    }
}
