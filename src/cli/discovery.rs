use super::SearchArgs;
use super::context::CommandContext;
use super::notes::{info, is_note};
use super::output::Output;
use super::{Command, FilesCmd, Pagination};
use crate::frontmatter::properties::PropertyDocument;
use crate::operation::{ErrorCode, OperationError};
use crate::search::{TextMatcher, parse_search_query};
use anyhow::Result;
use serde::Serialize;
use serde_json::json;
use std::fmt::Write;
use std::path::Path;
use std::sync::atomic::AtomicBool;

fn not_found() -> anyhow::Error {
    OperationError::new(ErrorCode::NotFound, "Public file was not found.").into()
}

pub(super) fn file_data(file: &crate::storage::metadata::FileMetadata) -> serde_json::Value {
    let unix_time = |time: Option<std::time::SystemTime>| {
        time.and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs())
    };
    json!({"path": file.id, "name": file.name, "basename": file.basename,
        "extension": file.extension, "folder": file.folder, "size_bytes": file.size,
        "created_at": unix_time(file.created), "modified_at": unix_time(file.modified),
        "tags": file.tags, "links": file.links, "embeds": file.embeds})
}

pub(super) fn collection(
    mut items: Vec<serde_json::Value>,
    page: &Pagination,
    warnings: Vec<String>,
) -> Result<Output> {
    let total = items.len();
    let has_more = total.saturating_sub(page.offset) > usize::from(page.limit);
    items = items
        .into_iter()
        .skip(page.offset)
        .take(usize::from(page.limit))
        .collect();
    let complete = warnings.is_empty();
    let mut text = String::new();
    for item in &items {
        writeln!(
            &mut text,
            "{}",
            item["path"]
                .as_str()
                .or_else(|| item["target"].as_str())
                .or_else(|| item["id"].as_str())
                .or_else(|| item["url"].as_str())
                .unwrap_or("")
        )
        .expect("formatting into String");
    }
    let mut output = Output::new(
        json!({"items": items, "complete": complete, "limit": page.limit, "offset": page.offset,
            "total": complete.then_some(total),
            "next_offset": has_more.then(|| page.offset + usize::from(page.limit))}),
        text,
    )?;
    output.warnings = warnings;
    output.partial = !complete;
    Ok(output)
}

pub(super) fn run(context: &CommandContext, command: &Command) -> Result<Option<Output>> {
    if !matches!(
        command,
        Command::Files { .. }
            | Command::Links { .. }
            | Command::Backlinks { .. }
            | Command::Outline { .. }
    ) {
        return Ok(None);
    }
    let storage = context.storage()?;
    let output = match command {
        Command::Files {
            action: FilesCmd::List { page },
        } => {
            let scan = storage.scan_public_vault()?;
            let mut warnings = scan.warnings;
            let mut items = Vec::new();
            for entry in scan.files {
                match storage.load_public_file_metadata(&entry.id) {
                    Ok(Some(file)) => {
                        if let Some(error) = file.property_error() {
                            warnings.push(format!("{}: {error}", file.id));
                        }
                        items.push(file_data(&file));
                    }
                    Ok(None) => {
                        warnings.push(format!("{}: file disappeared or is a symlink", entry.id))
                    }
                    Err(error) => warnings.push(format!("{}: {error:#}", entry.id)),
                }
            }
            collection(items, page, warnings)?
        }
        Command::Files {
            action: FilesCmd::Get { path },
        } => {
            storage.document_path(path)?;
            let file = storage
                .load_public_file_metadata(path)?
                .ok_or_else(not_found)?;
            let mut data = file_data(&file);
            let properties = file
                .properties()
                .and_then(|properties| Ok(serde_json::to_value(properties)?));
            let mut output = match properties {
                Ok(properties) => {
                    data["properties"] = properties;
                    Output::new(data, format!("{path}\n"))?
                }
                Err(error) => {
                    data["complete"] = json!(false);
                    let mut output = Output::new(data, format!("{path}\n"))?;
                    output.warnings.push(format!("{path}: {error:#}"));
                    output.partial = true;
                    output
                }
            };
            output.data["complete"] = json!(!output.partial);
            output
        }
        Command::Links { path, page } | Command::Backlinks { path, page } => {
            storage.document_path(path)?;
            let metadata = storage.load_vault_metadata(&AtomicBool::new(false))?;
            let file = metadata.file(path).ok_or_else(not_found)?;
            let mut warnings: Vec<_> = metadata
                .files()
                .filter_map(|file| {
                    file.property_error()
                        .map(|error| format!("{}: {error}", file.id))
                })
                .collect();
            warnings.sort();
            let mut items = if matches!(command, Command::Backlinks { .. }) {
                file.backlinks
                    .iter()
                    .map(|path| json!({"path": path}))
                    .collect::<Vec<_>>()
            } else {
                let mut targets = file
                    .links
                    .iter()
                    .map(|target| (target, "link"))
                    .chain(file.embeds.iter().map(|target| (target, "embed")))
                    .collect::<Vec<_>>();
                targets.sort();
                targets.into_iter().map(|(target, kind)| json!({
                    "target": target, "kind": kind,
                    "resolved_path": metadata.resolve_link(path, target).map(|file| &file.id),
                })).collect()
            };
            if matches!(command, Command::Backlinks { .. }) {
                items.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
            }
            let mut output = collection(items, page, warnings)?;
            output.data["path"] = json!(path);
            output
        }
        Command::Outline { path, page } => {
            if Path::new(path)
                .extension()
                .and_then(|extension| extension.to_str())
                != Some("md")
            {
                return Err(OperationError::new(
                    ErrorCode::Unsupported,
                    "Outline requires a Markdown file.",
                )
                .into());
            }
            let snapshot = storage.load_document(path)?;
            let note = info(&snapshot)?;
            let document = PropertyDocument::parse(snapshot.source())?;
            let nodes = crate::outline::parse::parse_outline(&note.title, document.body);
            let total = nodes.len();
            let has_more = total.saturating_sub(page.offset) > usize::from(page.limit);
            let nodes: Vec<_> = nodes
                .into_iter()
                .skip(page.offset)
                .take(usize::from(page.limit))
                .collect();
            let mut text = String::new();
            for node in &nodes {
                writeln!(
                    &mut text,
                    "{}\t{}{}",
                    node.line,
                    "  ".repeat(node.depth),
                    node.full_text()
                )
                .expect("formatting into String");
            }
            Output::new(
                json!({"path": path, "revision": snapshot.revision(), "items": nodes,
                "complete": true, "limit": page.limit, "offset": page.offset, "total": total,
                "next_offset": has_more.then(|| page.offset + usize::from(page.limit))}),
                text,
            )?
        }
        _ => unreachable!("discovery command checked above"),
    };
    Ok(Some(output))
}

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
            "Use subnotes search QUERY for subnote discovery; search queries public note files.",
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
    for entry in scan.files.into_iter().filter(|entry| {
        is_note(&entry.id)
            && !crate::search::is_excluded_from_search(&entry.id, &context.config.search.exclude)
    }) {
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
