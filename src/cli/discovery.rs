use super::SearchArgs;
use super::context::CommandContext;
use super::notes::{info, is_note};
use super::output::Output;
use crate::frontmatter::properties::PropertyDocument;
use crate::operation::{ErrorCode, OperationError};
use crate::search::{TextMatcher, parse_search_query};
use anyhow::Result;
use serde::Serialize;
use serde_json::json;
use std::fmt::Write;
use std::path::Path;

#[derive(Serialize)]
struct LineHit {
    line_number: usize,
    snippet: String,
}

pub(super) fn search(context: &CommandContext, args: SearchArgs) -> Result<Output> {
    let storage = context.storage()?;
    let mut query = parse_search_query(
        &args.query,
        context.config.features.tags.is_enabled(),
        context.config.features.subnotes.is_enabled(),
    );
    if query.subnote_text.is_some() {
        return Err(OperationError::new(
            ErrorCode::Unsupported,
            "Subnote discovery is not yet available through search; this command searches public note files.",
        )
        .into());
    }
    if !args.tag.is_empty() {
        if !context.config.features.tags.is_enabled() {
            return Err(
                OperationError::new(ErrorCode::FeatureDisabled, "Tags are disabled.").into(),
            );
        }
        query.tag_filter = Some(
            args.tag
                .iter()
                .map(|tag| tag.trim().to_lowercase())
                .collect(),
        );
    }
    if let Some(folder) = args.folder {
        query.folder_filter = Some(folder);
    }
    if let Some(folder) = &query.folder_filter
        && !folder.is_empty()
    {
        storage.document_path(folder)?;
    }
    query.pinned_only |= args.pinned;
    if let Some(body) = args.body {
        query.grep_mode = true;
        query.grep_text = body;
    }
    let title = TextMatcher::new(query.text.trim(), args.mode);
    let body = TextMatcher::new(query.grep_text.trim(), args.mode);
    let scan = storage.scan_vault(false, false)?;
    let mut warnings = scan.warnings;
    let mut complete = scan.complete;
    let mut items = Vec::new();
    let mut total = 0usize;
    let mut line_count = 0usize;
    let mut truncated = false;
    for entry in scan.files.into_iter().filter(|entry| is_note(&entry.id)) {
        let loaded = storage
            .load_document(&entry.id)
            .and_then(|snapshot| info(&snapshot).map(|note| (snapshot, note)));
        let (snapshot, note) = match loaded {
            Ok(loaded) => loaded,
            Err(error) => {
                complete = false;
                warnings.push(format!("{}: {error:#}", entry.id));
                continue;
            }
        };
        let folder = Path::new(&entry.id)
            .parent()
            .and_then(Path::to_str)
            .unwrap_or("");
        if !query.matches_filters(folder, &note.tags, note.pinned) {
            continue;
        }
        let title_match = title.matches(&note.title);
        let path_match = title.matches(&note.path);
        if !title_match && !path_match {
            continue;
        }
        let mut lines = Vec::new();
        let mut match_count = 0usize;
        let on_page = total >= args.page.offset && items.len() < usize::from(args.page.limit);
        if !query.grep_text.trim().is_empty() {
            let document = PropertyDocument::parse(snapshot.source())?;
            for (index, line) in document.body.lines().enumerate() {
                if body.matches(line.trim()) {
                    match_count += 1;
                    if on_page && lines.len() < 200 && line_count < 20_000 {
                        lines.push(LineHit {
                            line_number: index + 1,
                            snippet: crate::fsutil::truncate_ellipsis(line.trim(), 160),
                        });
                        line_count += 1;
                    }
                }
            }
            if match_count == 0 {
                continue;
            }
        }
        total += 1;
        if on_page {
            let note_truncated = match_count > lines.len();
            truncated |= note_truncated;
            items.push(json!({
                "path": note.path, "title": note.title, "revision": note.revision,
                "title_match": title_match, "path_match": path_match, "lines": lines,
                "match_count": match_count, "truncated": note_truncated,
            }));
        }
    }
    if truncated {
        warnings.push("Body matches were truncated to 200 lines per note and 20000 lines per page; match_count includes omitted lines.".to_owned());
    }
    complete &= !truncated;
    let has_more = total.saturating_sub(args.page.offset) > usize::from(args.page.limit);
    let mut text = String::new();
    for item in &items {
        writeln!(
            &mut text,
            "{}\t{}",
            item["path"].as_str().unwrap_or(""),
            item["title"].as_str().unwrap_or("")
        )
        .expect("formatting into String");
    }
    let mut output = Output::new(
        json!({"items": items, "complete": complete, "truncated": truncated,
            "limit": args.page.limit, "offset": args.page.offset,
            "total": complete.then_some(total),
            "next_offset": has_more.then(|| args.page.offset + usize::from(args.page.limit))}),
        text,
    )?;
    output.warnings = warnings;
    output.partial = !complete;
    Ok(output)
}
