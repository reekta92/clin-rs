use super::context::CommandContext;
use super::output::Output;
use super::{Pagination, SubnotesCmd};
use crate::operation::{ErrorCode, OperationError};
use crate::search::TextMatcher;
use crate::storage::documents::{SavedDataWriter, check_source_revision};
use crate::storage::{Storage, SubNote, subnotes_revision};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::fmt::Write;

fn parent_path(context: &CommandContext, storage: &Storage, parent: &str) -> Result<()> {
    let path = storage.move_path(parent)?;
    ensure!(
        context.config.features.file_view_enabled(parent),
        OperationError::new(
            ErrorCode::FeatureDisabled,
            "The parent file's view is disabled."
        )
    );
    ensure!(
        std::fs::metadata(path)?.is_file(),
        OperationError::new(
            ErrorCode::InvalidInput,
            "Subnote parent must be a public regular file."
        )
    );
    Ok(())
}

fn target(notes: &[SubNote], id: &str) -> Result<usize> {
    let mut matches = notes.iter().enumerate().filter(|(_, note)| note.id == id);
    let (index, _) = matches.next().ok_or_else(|| {
        OperationError::new(
            ErrorCode::NotFound,
            "Subnote ID was not found in this parent.",
        )
    })?;
    ensure!(
        matches.next().is_none(),
        OperationError::new(
            ErrorCode::AmbiguousTarget,
            "Duplicate subnote IDs; records retained."
        )
    );
    Ok(index)
}

fn summary(parent: &str, note: &SubNote, revision: &str) -> Value {
    json!({"parent": parent, "id": note.id, "title": note.title,
        "updated_at": note.updated_at, "revision": revision})
}

fn collection(mut items: Vec<Value>, page: Pagination, warnings: Vec<String>) -> Result<Output> {
    items.sort_by(|a, b| {
        (a["parent"].as_str(), a["id"].as_str()).cmp(&(b["parent"].as_str(), b["id"].as_str()))
    });
    let total = items.len();
    let has_more = total.saturating_sub(page.offset) > usize::from(page.limit);
    let items: Vec<_> = items
        .into_iter()
        .skip(page.offset)
        .take(usize::from(page.limit))
        .collect();
    let mut text = String::new();
    for item in &items {
        writeln!(
            &mut text,
            "{}\t{}\t{}",
            item["parent"].as_str().unwrap_or_default(),
            item["id"].as_str().unwrap_or_default(),
            item["title"].as_str().unwrap_or_default()
        )
        .expect("formatting into String");
    }
    let complete = warnings.is_empty();
    let mut output = Output::new(
        json!({"items": items, "complete": complete, "total": complete.then_some(total),
            "limit": page.limit, "offset": page.offset,
            "next_offset": has_more.then(|| page.offset + usize::from(page.limit))}),
        text,
    )?;
    output.partial = !complete;
    output.warnings = warnings;
    Ok(output)
}

fn summaries(parent: &str, notes: &[SubNote], matcher: Option<&TextMatcher>) -> Result<Vec<Value>> {
    let revision = subnotes_revision(parent, notes)?;
    let mut items = Vec::new();
    for note in notes {
        if matcher.is_none_or(|matcher| matcher.matches_subnote(note)) {
            let mut item = summary(parent, note, &revision);
            if matcher.is_some() {
                item["snippet"] = json!(crate::fsutil::truncate_ellipsis(&note.content, 160));
            }
            items.push(item);
        }
    }
    Ok(items)
}

fn publish(
    writer: &SavedDataWriter<'_>,
    parent: &str,
    id: &str,
    before: &[SubNote],
    notes: &[SubNote],
    did_change: bool,
) -> Result<Output> {
    let revision = subnotes_revision(parent, notes)?;
    let output = Output::new(
        json!({"parent": parent, "id": id, "revision": revision,
        "changed": did_change, "persisted": true}),
        format!("{parent}\t{id}\t{revision}\n"),
    )?;
    writer
        .replace_subnotes(parent, before, notes)
        .map_err(|error| {
            if let Some(failure) = error.downcast_ref::<OperationError>()
                && failure.code == ErrorCode::PartialCompletion
                && failure.details["published"] == true
            {
                let mut failure = failure.clone();
                failure.details["result"] = output.data.clone();
                return anyhow::Error::new(failure).context(error);
            }
            error
        })?;
    Ok(output)
}

pub(super) fn run(context: &CommandContext, action: SubnotesCmd) -> Result<Output> {
    ensure!(
        context.config.features.subnotes.is_enabled(),
        OperationError::new(ErrorCode::FeatureDisabled, "Subnotes are disabled.")
    );
    let storage = context.storage()?;
    match action {
        SubnotesCmd::Search {
            query,
            parent,
            mode,
            page,
        } => {
            ensure!(
                !query.trim().is_empty(),
                OperationError::new(
                    ErrorCode::InvalidInput,
                    "Subnote search requires a nonempty query."
                )
            );
            let matcher = TextMatcher::new(query.trim(), mode);
            if let Some(parent) = parent {
                parent_path(context, &storage, &parent)?;
                let notes = storage.get_subnotes(&parent)?;
                return collection(
                    summaries(&parent, &notes, Some(&matcher))?,
                    page,
                    Vec::new(),
                );
            }
            let scan = storage.scan_subnotes()?;
            let mut warnings = Vec::new();
            if scan.unsupported_parents > 0 {
                warnings.push(format!(
                    "Skipped {} unsupported legacy subnote parents; opaque data retained.",
                    scan.unsupported_parents
                ));
            }
            let mut items = Vec::new();
            let mut unavailable_parents = 0;
            for (parent, notes) in scan.parents {
                if !context.config.features.file_view_enabled(&parent) {
                    continue;
                }
                if parent_path(context, &storage, &parent).is_err() {
                    unavailable_parents += 1;
                    continue;
                }
                items.extend(summaries(&parent, &notes, Some(&matcher))?);
            }
            if unavailable_parents > 0 {
                warnings.push(format!("Skipped {unavailable_parents} non-public or unavailable subnote parents; records retained."));
            }
            collection(items, page, warnings)
        }
        SubnotesCmd::List { parent, page } => {
            parent_path(context, &storage, &parent)?;
            let notes = storage.get_subnotes(&parent)?;
            let mut output = collection(summaries(&parent, &notes, None)?, page, Vec::new())?;
            output.data["parent"] = json!(parent);
            output.data["revision"] = json!(subnotes_revision(&parent, &notes)?);
            Ok(output)
        }
        SubnotesCmd::Get { parent, id, raw: _ } => {
            parent_path(context, &storage, &parent)?;
            let notes = storage.get_subnotes(&parent)?;
            let note = &notes[target(&notes, &id)?];
            let mut data = summary(&parent, note, &subnotes_revision(&parent, &notes)?);
            data["content"] = json!(note.content);
            Output::new(data, &note.content)
        }
        SubnotesCmd::Create {
            parent,
            title,
            if_match,
            content,
        } => {
            parent_path(context, &storage, &parent)?;
            let content = content.read()?.unwrap_or_default();
            let writer = storage.saved_data_writer()?;
            parent_path(context, &storage, &parent)?;
            let before = storage.get_subnotes(&parent)?;
            if let Some(expected) = if_match {
                check_source_revision(&subnotes_revision(&parent, &before)?, &expected)?;
            }
            let mut id = uuid::Uuid::new_v4().to_string();
            while before.iter().any(|note| note.id == id) {
                id = uuid::Uuid::new_v4().to_string();
            }
            let mut notes = before.clone();
            notes.push(SubNote {
                id: id.clone(),
                title,
                content,
                updated_at: crate::ui::now_unix_secs(),
            });
            publish(&writer, &parent, &id, &before, &notes, true)
        }
        SubnotesCmd::Replace {
            parent,
            id,
            title,
            if_match,
            content,
        } => {
            parent_path(context, &storage, &parent)?;
            let content = content.read_required()?;
            let writer = storage.saved_data_writer()?;
            parent_path(context, &storage, &parent)?;
            let before = storage.get_subnotes(&parent)?;
            check_source_revision(&subnotes_revision(&parent, &before)?, &if_match)?;
            let index = target(&before, &id)?;
            let did_change = before[index].title != title || before[index].content != content;
            let mut notes = before.clone();
            if did_change {
                notes[index].title = title;
                notes[index].content = content;
                notes[index].updated_at = crate::ui::now_unix_secs();
            }
            publish(&writer, &parent, &id, &before, &notes, did_change)
        }
        SubnotesCmd::Delete {
            parent,
            id,
            if_match,
            yes,
        } => {
            ensure!(
                yes,
                OperationError::new(ErrorCode::InvalidInput, "Subnote deletion requires --yes.")
            );
            let writer = storage.saved_data_writer()?;
            parent_path(context, &storage, &parent)?;
            let before = storage.get_subnotes(&parent)?;
            if let Some(expected) = if_match {
                check_source_revision(&subnotes_revision(&parent, &before)?, &expected)?;
            }
            let index = target(&before, &id)?;
            let mut notes = before.clone();
            notes.remove(index);
            publish(&writer, &parent, &id, &before, &notes, true)
        }
    }
}
