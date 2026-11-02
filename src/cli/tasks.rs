use super::context::CommandContext;
use super::output::Output;
use super::{Pagination, TasksCmd};
use crate::markdown::todotxt::parse_todotxt_line;
use crate::operation::{ErrorCode, OperationError};
use crate::storage::documents::{SavedDataWriter, source_revision};
use crate::todo::document::{PATH, TaskChange, TaskDocument};
use anyhow::{Result, ensure};
use serde_json::json;
use std::fmt::Write;

fn list(document: &TaskDocument, page: Pagination) -> Result<Output> {
    let total = document.lines().count();
    let has_more = total.saturating_sub(page.offset) > usize::from(page.limit);
    let mut items = Vec::new();
    let mut text = String::new();
    for task in document
        .lines()
        .skip(page.offset)
        .take(usize::from(page.limit))
    {
        let parsed = parse_todotxt_line(task.text);
        items.push(json!({"line": task.number, "text": task.text, "completed": parsed.completed,
            "priority": parsed.priority, "completion_date": parsed.completion_date, "creation_date": parsed.creation_date}));
        writeln!(&mut text, "{}\t{}", task.number, task.text).expect("formatting into String");
    }
    Output::new(
        json!({"path": PATH, "exists": document.baseline.exists(),
        "revision": document.baseline.exists().then(|| document.baseline.revision()),
        "items": items, "total": total, "complete": true, "limit": page.limit, "offset": page.offset,
        "next_offset": has_more.then(|| page.offset + usize::from(page.limit))}),
        text,
    )
}

fn publish(
    context: &CommandContext,
    storage: &crate::storage::Storage,
    writer: &SavedDataWriter<'_>,
    document: &TaskDocument,
    source: &str,
    line: usize,
) -> Result<Output> {
    let revision = source_revision(source.as_bytes());
    let output = Output::new(
        json!({"path": PATH, "line": line, "revision": revision,
        "changed": !document.baseline.exists() || source != document.baseline.source(), "persisted": true}),
        format!("{PATH}\t{line}\t{revision}\n"),
    )?;
    let output = output.after_publication(document.publish(writer, source))?;
    super::goals::record_saved(
        context,
        storage,
        PATH,
        document
            .baseline
            .exists()
            .then(|| document.baseline.source()),
        source,
        output,
    )
}

pub(super) fn run(context: &CommandContext, action: TasksCmd) -> Result<Output> {
    let storage = context.storage()?;
    let (target, change) = match action {
        TasksCmd::List { page } => return list(&TaskDocument::load(&storage)?, page),
        TasksCmd::Add { if_match, content } => {
            let input = content.read_required()?;
            crate::todo::document::task_input(&input)?;
            let writer = storage.saved_data_writer()?;
            let document = TaskDocument::load(&storage)?;
            if let Some(expected) = if_match {
                ensure!(
                    document.baseline.exists(),
                    OperationError::new(ErrorCode::NotFound, "todo.txt does not exist.")
                );
                document.baseline.check_revision(&expected)?;
            }
            let (source, line) = document.append(&input)?;
            return publish(context, &storage, &writer, &document, &source, line);
        }
        TasksCmd::Update { target, content } => {
            (target, TaskChange::Update(content.read_required()?))
        }
        TasksCmd::Complete { target } => (
            target,
            TaskChange::Complete(chrono::Local::now().date_naive()),
        ),
        TasksCmd::Reopen { target } => (target, TaskChange::Reopen),
        TasksCmd::Delete { target, yes } => {
            ensure!(
                yes,
                OperationError::new(ErrorCode::InvalidInput, "Task deletion requires --yes.")
            );
            (target, TaskChange::Delete)
        }
    };
    let writer = storage.saved_data_writer()?;
    let document = TaskDocument::load(&storage)?;
    ensure!(
        document.baseline.exists(),
        OperationError::new(ErrorCode::NotFound, "todo.txt does not exist.")
    );
    document.baseline.check_revision(&target.if_match)?;
    let source = document.edit(target.line as usize, change)?;
    publish(
        context,
        &storage,
        &writer,
        &document,
        &source,
        target.line as usize,
    )
}
