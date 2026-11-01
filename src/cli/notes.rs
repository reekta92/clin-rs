use super::context::CommandContext;
use super::output::Output;
use super::{NoteTarget, NotesCmd, Pagination, PinCmd, PropertiesCmd, TagsCmd};
use crate::frontmatter::properties::{PropertyDocument, PropertyFrame};
use crate::operation::{ErrorCode, OperationError};
use crate::storage::documents::DocumentSnapshot;
use crate::storage::{Note, Storage};
use anyhow::{Context, Result};
use serde::Serialize;
use serde_yaml_ng::Value;
use std::fmt::Write;
use std::path::Path;

#[derive(Serialize)]
pub(super) struct NoteInfo {
    pub path: String,
    pub title: String,
    pub revision: String,
    pub tags: Vec<String>,
    pub pinned: bool,
}

fn invalid(error: impl std::fmt::Display) -> anyhow::Error {
    OperationError::new(ErrorCode::InvalidInput, error.to_string()).into()
}

fn note_path(storage: &Storage, path: &str) -> Result<()> {
    storage.document_path(path)?;
    if !Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| matches!(ext, "md" | "txt"))
    {
        return Err(OperationError::new(
            ErrorCode::Unsupported,
            "Note commands require a .md or .txt path.",
        )
        .into());
    }
    Ok(())
}

pub(super) fn info(snapshot: &DocumentSnapshot) -> Result<NoteInfo> {
    let document = PropertyDocument::parse(snapshot.source()).map_err(invalid)?;
    if let Some(tags) = document.properties.get("tags") {
        crate::storage::metadata::PropertyTypes::default()
            .validate("tags", tags)
            .map_err(invalid)?;
    }
    let (frontmatter, _) = crate::frontmatter::parse(snapshot.source());
    Ok(NoteInfo {
        path: snapshot.id().to_owned(),
        title: frontmatter.title.unwrap_or_else(|| {
            Path::new(snapshot.id())
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("Untitled note")
                .to_owned()
        }),
        revision: snapshot.revision(),
        tags: crate::storage::metadata::property_tags(document.properties.get("tags")),
        pinned: frontmatter.pinned,
    })
}

fn validate_source(storage: &Storage, source: &str) -> Result<()> {
    let parsed = PropertyDocument::parse(source).map_err(invalid)?;
    let types = storage.load_property_types()?;
    for (key, value) in parsed.properties {
        if let Some(key) = key.as_str() {
            types.validate(key, &value).map_err(invalid)?;
        }
    }
    Ok(())
}

fn resolve(storage: &Storage, target: NoteTarget) -> Result<String> {
    if let Some(path) = target.path {
        note_path(storage, &path)?;
        return Ok(path);
    }
    let title = target.title.context("a path or --title is required")?;
    let scan = storage.scan_vault(false, false)?;
    if !scan.complete {
        return Err(OperationError::new(
            ErrorCode::PartialCompletion,
            "Cannot resolve a title from an incomplete vault scan; use its explicit path.",
        )
        .into());
    }
    let mut candidates = Vec::new();
    for entry in scan.files {
        if !is_note(&entry.id) {
            continue;
        }
        let snapshot = storage.load_document(&entry.id)?;
        if info(&snapshot)?.title.to_lowercase() == title.trim().to_lowercase() {
            candidates.push(entry.id);
        }
    }
    match candidates.as_slice() {
        [path] => Ok(path.clone()),
        [] => Err(
            OperationError::new(ErrorCode::NotFound, "No note matches the supplied title.").into(),
        ),
        _ => {
            let mut error = OperationError::new(
                ErrorCode::AmbiguousTarget,
                "Multiple notes match the title; use an explicit path.",
            );
            error.details = serde_json::json!({"paths": candidates});
            Err(error.into())
        }
    }
}

pub(super) fn is_note(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| matches!(ext, "md" | "txt"))
}

fn list(storage: &Storage, page: Pagination) -> Result<Output> {
    let scan = storage.scan_vault(false, false)?;
    let paths: Vec<_> = scan
        .files
        .into_iter()
        .filter(|entry| is_note(&entry.id))
        .collect();
    let total = scan.complete.then_some(paths.len());
    let has_more = paths.len().saturating_sub(page.offset) > usize::from(page.limit);
    let mut items = Vec::new();
    let mut warnings = scan.warnings;
    let mut complete = scan.complete;
    for entry in paths
        .into_iter()
        .skip(page.offset)
        .take(usize::from(page.limit))
    {
        match storage
            .load_document(&entry.id)
            .and_then(|snapshot| info(&snapshot))
        {
            Ok(note) => items.push(note),
            Err(error) => {
                complete = false;
                warnings.push(format!("{}: {error:#}", entry.id));
            }
        }
    }
    let mut text = String::new();
    for note in &items {
        writeln!(&mut text, "{}\t{}", note.path, note.title).expect("formatting into String");
    }
    let mut output = Output::new(
        serde_json::json!({
            "items": items, "complete": complete, "limit": page.limit, "offset": page.offset,
            "next_offset": has_more.then(|| page.offset + usize::from(page.limit)), "total": total,
        }),
        text,
    )?;
    output.warnings = warnings;
    output.partial = !complete;
    Ok(output)
}

fn changed(snapshot: &DocumentSnapshot, did_change: bool) -> Result<Output> {
    Output::new(
        serde_json::json!({
            "path": snapshot.id(), "revision": snapshot.revision(), "changed": did_change, "persisted": true,
        }),
        format!("{}\t{}\n", snapshot.id(), snapshot.revision()),
    )
}

fn update_properties(
    storage: &Storage,
    path: &str,
    expected: Option<&str>,
    changes: &[(String, Option<Value>)],
) -> Result<Output> {
    note_path(storage, path)?;
    let writer = storage.saved_data_writer()?;
    let baseline = storage.load_document(path)?;
    if let Some(expected) = expected {
        baseline.check_revision(expected)?;
    }
    let saved = writer.save_properties(&baseline, changes)?;
    changed(&saved, saved.source() != baseline.source())
}

pub(crate) fn run(context: &CommandContext, action: NotesCmd) -> Result<Output> {
    let storage = context.storage()?;
    let copying = matches!(&action, NotesCmd::Copy { .. });
    match action {
        NotesCmd::List { page } => list(&storage, page),
        NotesCmd::Get {
            target,
            source,
            raw,
        } => {
            let path = resolve(&storage, target)?;
            let snapshot = storage.load_document(&path)?;
            let content = if source {
                snapshot.source()
            } else {
                PropertyFrame::parse(snapshot.source())
                    .map_err(invalid)?
                    .body
            };
            let data = serde_json::json!({"path": path, "revision": snapshot.revision(),
                "content": content, "format": if source { "source" } else { "body" }});
            let text = if raw {
                content.to_owned()
            } else {
                format!("{path}\t{}\n{content}", snapshot.revision())
            };
            Output::new(data, text)
        }
        NotesCmd::Create {
            path,
            title,
            folder,
            template,
            content,
            source,
        } => {
            let body = content.read()?;
            let folder = path
                .as_ref()
                .and_then(|path| Path::new(path).parent())
                .and_then(|path| path.to_str())
                .unwrap_or(&folder)
                .to_owned();
            let mut warnings = Vec::new();
            let rendered = if let Some(name) = template {
                if !context.config.features.templates.is_enabled() {
                    return Err(OperationError::new(
                        ErrorCode::FeatureDisabled,
                        "Templates are disabled.",
                    )
                    .into());
                }
                let candidates: Vec<_> = storage
                    .list_templates()?
                    .into_iter()
                    .filter(|item| item.name == name)
                    .collect();
                let template = match candidates.as_slice() {
                    [item] => item,
                    [] => {
                        return Err(OperationError::new(
                            ErrorCode::NotFound,
                            "Template not found.",
                        )
                        .into());
                    }
                    _ => {
                        return Err(OperationError::new(
                            ErrorCode::AmbiguousTarget,
                            "Template display name is ambiguous.",
                        )
                        .into());
                    }
                };
                let mut template = storage.load_template(&template.filename)?;
                if title.is_some() {
                    template.title.template = None;
                }
                if body.is_some() {
                    template.content.template.clear();
                }
                let rendered = storage
                    .render_template_in_folder(&template, &folder)
                    .map_err(invalid)?;
                if let Some(warning) = rendered.warning() {
                    warnings.push(warning);
                }
                Some(rendered)
            } else {
                None
            };
            let title = title
                .or_else(|| rendered.as_ref().and_then(|value| value.title.clone()))
                .or_else(|| {
                    path.as_ref()
                        .and_then(|path| Path::new(path).file_stem())
                        .and_then(|stem| stem.to_str())
                        .map(str::to_owned)
                })
                .unwrap_or_else(|| "New Note".to_owned());
            let body =
                body.unwrap_or_else(|| rendered.map(|value| value.content).unwrap_or_default());
            let path = path.unwrap_or_else(|| {
                let filename = format!("{}.md", storage.note_file_stem_from_title(&title));
                if folder.is_empty() {
                    filename
                } else {
                    format!("{folder}/{filename}")
                }
            });
            note_path(&storage, &path)?;
            let content = if source {
                body
            } else {
                storage
                    .note_source(
                        &path,
                        &Note {
                            baseline: None,
                            title,
                            content: body,
                            updated_at: crate::ui::now_unix_secs(),
                            tags: Vec::new(),
                        },
                    )
                    .map_err(invalid)?
            };
            validate_source(&storage, &content)?;
            let writer = storage.saved_data_writer()?;
            let snapshot = writer.create_document(&path, &content)?;
            let mut output = changed(&snapshot, true)?;
            output.warnings = warnings;
            Ok(output)
        }
        NotesCmd::Replace {
            path,
            if_match,
            content,
            source,
        } => {
            note_path(&storage, &path)?;
            let input = content.read_required()?;
            let writer = storage.saved_data_writer()?;
            let baseline = storage.load_document(&path)?;
            baseline.check_revision(&if_match)?;
            let updated = if source {
                input
            } else {
                let frame = PropertyFrame::parse(baseline.source()).map_err(invalid)?;
                frame.with_yaml_and_body(frame.yaml(), &input)
            };
            validate_source(&storage, &updated)?;
            let snapshot = writer.save_document(&baseline, &updated)?;
            changed(&snapshot, updated != baseline.source())
        }
        NotesCmd::Append {
            path,
            if_match,
            content,
        } => {
            note_path(&storage, &path)?;
            let input = content.read_required()?;
            let writer = storage.saved_data_writer()?;
            let baseline = storage.load_document(&path)?;
            if let Some(expected) = if_match {
                baseline.check_revision(&expected)?;
            }
            let frame = PropertyFrame::parse(baseline.source()).map_err(invalid)?;
            let body = format!("{}{input}", frame.body);
            let updated = frame.with_yaml_and_body(frame.yaml(), &body);
            validate_source(&storage, &updated)?;
            let snapshot = writer.save_document(&baseline, &updated)?;
            changed(&snapshot, updated != baseline.source())
        }
        NotesCmd::Rename { path, destination }
        | NotesCmd::Move { path, destination }
        | NotesCmd::Copy { path, destination } => {
            note_path(&storage, &path)?;
            note_path(&storage, &destination)?;
            if Path::new(&path).extension() != Path::new(&destination).extension() {
                return Err(invalid("Relocation must preserve the document extension."));
            }
            let writer = storage.saved_data_writer()?;
            let baseline = storage.load_document(&path)?;
            let copied = copying;
            let snapshot = if copied {
                writer.copy_document_to(&baseline, &destination)?
            } else {
                writer.relocate_document_to(&baseline, &destination)?
            };
            let mut output = changed(&snapshot, copied || path != destination)?;
            if !copied && path != destination {
                output.warnings.push(
                    "Wikilinks and other references are not rewritten automatically.".to_owned(),
                );
            }
            Ok(output)
        }
        NotesCmd::Trash { paths, yes } => {
            if !yes {
                return Err(invalid("Trashing requires --yes."));
            }
            if !context.config.features.trash.is_enabled() {
                return Err(
                    OperationError::new(ErrorCode::FeatureDisabled, "Trash is disabled.").into(),
                );
            }
            let writer = storage.saved_data_writer()?;
            super::batch::run(
                paths,
                |path| {
                    note_path(&storage, path)?;
                    storage.trash_note_path(path).map(|_| ())
                },
                |path| writer.trash_note(path),
            )
        }
        NotesCmd::Properties { action } => {
            match action {
                PropertiesCmd::Get { path } => {
                    note_path(&storage, &path)?;
                    let snapshot = storage.load_document(&path)?;
                    let properties = PropertyDocument::parse(snapshot.source())
                        .map_err(invalid)?
                        .properties;
                    if properties.keys().any(|key| !key.is_string()) {
                        return Err(OperationError::new(
                            ErrorCode::Unsupported,
                            "JSON properties require string keys; use notes get --source --raw.",
                        )
                        .into());
                    }
                    let data = serde_json::to_value(&properties).map_err(|_| OperationError::new(
                    ErrorCode::Unsupported, "Properties cannot be represented as JSON; use notes get --source --raw."))?;
                    Output::new(
                        serde_json::json!({"path": path, "revision": snapshot.revision(), "properties": data}),
                        serde_yaml_ng::to_string(&properties)?,
                    )
                }
                PropertiesCmd::Set {
                    path,
                    key,
                    value,
                    if_match,
                } => {
                    let value: serde_json::Value = serde_json::from_str(&value).map_err(invalid)?;
                    let value = serde_yaml_ng::to_value(value).map_err(invalid)?;
                    update_properties(&storage, &path, if_match.as_deref(), &[(key, Some(value))])
                }
                PropertiesCmd::Remove {
                    path,
                    key,
                    if_match,
                } => update_properties(&storage, &path, if_match.as_deref(), &[(key, None)]),
            }
        }
        NotesCmd::Tags { action } => tags(context, &storage, action),
        NotesCmd::Pin {
            action: PinCmd::Set { path, pinned },
        } => {
            note_path(&storage, &path)?;
            let baseline = storage.load_document(&path)?;
            if info(&baseline)?.pinned == pinned {
                return changed(&baseline, false);
            }
            update_properties(
                &storage,
                &path,
                Some(&baseline.revision()),
                &[("pinned".to_owned(), Some(Value::Bool(pinned)))],
            )
        }
        NotesCmd::Edit { path } => edit(context, &storage, &path),
    }
}

fn tags(context: &CommandContext, storage: &Storage, action: TagsCmd) -> Result<Output> {
    if !context.config.features.tags.is_enabled() {
        return Err(OperationError::new(ErrorCode::FeatureDisabled, "Tags are disabled.").into());
    }
    let (path, requested) = match &action {
        TagsCmd::List { path } => (path, &[][..]),
        TagsCmd::Add { path, tags }
        | TagsCmd::Remove { path, tags }
        | TagsCmd::Set { path, tags } => (path, tags.as_slice()),
    };
    note_path(storage, path)?;
    let writer = if matches!(action, TagsCmd::List { .. }) {
        None
    } else {
        Some(storage.saved_data_writer()?)
    };
    let baseline = storage.load_document(path)?;
    let document = PropertyDocument::parse(baseline.source()).map_err(invalid)?;
    if let Some(value) = document.properties.get("tags") {
        storage
            .load_property_types()?
            .validate("tags", value)
            .map_err(invalid)?;
    }
    let mut tags = crate::storage::metadata::property_tags(document.properties.get("tags"));
    let original = tags.clone();
    if matches!(action, TagsCmd::List { .. }) {
        return Output::new(
            serde_json::json!({"path": path, "revision": baseline.revision(), "tags": tags}),
            if tags.is_empty() {
                String::new()
            } else {
                format!("{}\n", tags.join("\n"))
            },
        );
    }
    let requested = requested
        .iter()
        .map(|tag| {
            let tag = tag.trim_start_matches('#');
            if tag.is_empty() || tag.chars().any(|c| c.is_whitespace() || c == ',') {
                return Err(invalid(
                    "Tags must be nonempty and cannot contain whitespace or commas.",
                ));
            }
            Ok(tag.to_owned())
        })
        .collect::<Result<Vec<_>>>()?;
    match action {
        TagsCmd::Add { .. } => {
            for tag in requested {
                if !tags.contains(&tag) {
                    tags.push(tag);
                }
            }
        }
        TagsCmd::Remove { .. } => tags.retain(|tag| !requested.contains(tag)),
        TagsCmd::Set { .. } => {
            tags.clear();
            for tag in requested {
                if !tags.contains(&tag) {
                    tags.push(tag);
                }
            }
        }
        TagsCmd::List { .. } => unreachable!(),
    }
    if tags == original {
        return changed(&baseline, false);
    }
    let value = Value::Sequence(tags.into_iter().map(Value::String).collect());
    let saved = writer
        .as_ref()
        .expect("tag mutation owns a writer")
        .save_properties(&baseline, &[("tags".to_owned(), Some(value))])?;
    changed(&saved, saved.source() != baseline.source())
}

fn edit(context: &CommandContext, storage: &Storage, path: &str) -> Result<Output> {
    use std::io::Write;
    note_path(storage, path)?;
    let baseline = storage.load_document(path)?;
    let temp = crate::fsutil::unique_temp_path("md");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(&temp)
        .context("failed to create editor input")?;
    let guard = crate::fsutil::SecretTempFile::new(temp.clone());
    file.write_all(baseline.source().as_bytes())?;
    drop(file);
    let editor = context
        .config
        .editor
        .external_command
        .clone()
        .or_else(|| std::env::var("VISUAL").ok())
        .or_else(|| std::env::var("EDITOR").ok())
        .ok_or_else(|| {
            invalid("Set editor.external_command, VISUAL, or EDITOR before using notes edit.")
        })?;
    let result = (|| -> Result<Output> {
        let mut command = crate::fsutil::external_command(&editor);
        command.arg(&temp);
        super::input::editor_stdout_to_stderr(&mut command)?;
        let status = command
            .status()
            .context("failed to launch external editor")?;
        if !status.success() {
            return Err(OperationError::new(
                ErrorCode::Internal,
                format!("External editor exited with {status}."),
            )
            .into());
        }
        let source =
            crate::storage::documents::read_bounded_text(&temp, super::input::MAX_TEXT_BYTES)?;
        validate_source(storage, &source)?;
        let writer = storage.saved_data_writer()?;
        let saved = writer.save_document(&baseline, &source)?;
        changed(&saved, saved.source() != baseline.source())
    })();
    match result {
        Ok(output) => Ok(output),
        Err(error) => {
            let retained = guard.persist();
            let published = error
                .downcast_ref::<OperationError>()
                .and_then(|error| error.details.get("published"))
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            let mut failure = OperationError::new(
                super::output::error_code(&error),
                format!(
                    "External edit {}; edits retained at {}.",
                    if published {
                        "was published, but finalization failed"
                    } else {
                        "was not published"
                    },
                    retained.display()
                ),
            );
            failure.details = serde_json::json!({"published": published, "path": path, "retained_path": retained});
            Err(anyhow::Error::new(failure).context(error))
        }
    }
}
