use super::Action;
use crate::app::App;
use crate::editor_document::EditorDocument;
use anyhow::{Result, anyhow};
use std::borrow::Cow;

pub struct RasterizeNoteAction;

impl Action for RasterizeNoteAction {
    fn id(&self) -> Cow<'static, str> {
        Cow::Borrowed("note.rasterize")
    }

    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed("Rasterize Note Spacing")
    }

    fn description(&self) -> Cow<'static, str> {
        Cow::Borrowed("Remove redundant empty lines without changing note content")
    }

    fn category(&self) -> super::ActionCategory {
        super::ActionCategory::Notes
    }

    fn glyph(&self) -> (&'static str, &'static str) {
        crate::ui::icons::ALIGN.pair()
    }

    fn execute(&self, app: &mut App, context_note_id: Option<&str>) -> Result<()> {
        let note_id = context_note_id
            .map(str::to_owned)
            .or_else(|| app.get_selected_note_id())
            .ok_or_else(|| anyhow!("No note selected"))?;

        if note_id.ends_with(".clin") {
            app.set_temporary_status_static(
                "Legacy encrypted notes require the previous release; data retained.",
            );
            return Ok(());
        }

        let editing_selected_note = app.editor.editing_id.as_deref() == Some(note_id.as_str());
        let mut note = if editing_selected_note {
            None
        } else {
            Some(app.storage.load_note(&note_id)?)
        };
        let source_content = note.as_ref().map_or_else(
            || app.editor.body.lines().join("\n"),
            |note| note.content.clone(),
        );
        let content = rasterize_spacing(&source_content);
        if content == source_content {
            app.set_temporary_status_static("Note spacing already rasterized");
            return Ok(());
        }

        if let Some(note) = &mut note {
            note.content = content;
            note.updated_at = crate::ui::now_unix_secs();
            let saved = app.storage.save_note_snapshot(&note_id, note)?;
            app.refresh_note_single(None, &note_id);
            app.record_saved_note_goals(note.baseline.as_ref(), &saved);
        } else {
            app.editor.body = EditorDocument::from_text(&content);
            app.rebuild_outline();
            app.editor.links = app.compute_links();
            app.request_preview_update();
            app.write_draft();
            app.autosave().map_err(anyhow::Error::msg)?;
        }

        app.set_temporary_status_static("Note spacing rasterized");
        Ok(())
    }
}

pub fn rasterize_spacing(content: &str) -> String {
    let mut output = String::with_capacity(content.len());
    let mut previous_blank = true;
    let mut in_fenced_code = false;

    for line in content.lines() {
        let trimmed = line.trim_start();
        let is_fence = trimmed.starts_with("```") || trimmed.starts_with("~~~");
        let line = if in_fenced_code {
            line
        } else {
            line.trim_end()
        };
        let blank = line.trim().is_empty();

        if blank && !in_fenced_code && previous_blank {
            continue;
        }

        if !output.is_empty() {
            output.push('\n');
        }
        output.push_str(line);

        if is_fence {
            in_fenced_code = !in_fenced_code;
        }
        previous_blank = blank && !in_fenced_code;
    }

    while output.ends_with('\n') {
        output.pop();
    }

    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rasterization_preserves_editor_baselines_and_conflicting_edits() -> Result<()> {
        let _guard = crate::config::ConfigTestGuard::lock();
        let root = tempfile::tempdir()?;
        crate::config::set_config_path_override(root.path().join("config.toml"));
        let vault = root.path().join("vault");
        std::fs::create_dir(&vault)?;
        let storage = crate::storage::Storage {
            data_dir: vault.clone(),
            notes_dir: vault.clone(),
            config_dir: root.path().join("config"),
            templates_dir: vault.join(".clin/templates"),
            skip_dir_patterns: Vec::new(),
            frontmatter_policy: crate::frontmatter::WritePolicy::default(),
        };
        storage.create_document("note.md", "original")?;
        let mut app = App::new(storage)?;
        app.load_and_open_note("note.md", None);
        app.editor.body = EditorDocument::from_text("local  \n\n\nbody");
        RasterizeNoteAction.execute(&mut app, Some("note.md"))?;
        assert_eq!(app.storage.load_note("note.md")?.content, "local\n\nbody");
        app.editor.body.insert_str("next ");
        app.autosave().map_err(anyhow::Error::msg)?;
        let saved = app.storage.load_document("note.md")?;
        assert!(saved.source().contains("next "));

        app.editor.body = EditorDocument::from_text("retained  \n\n\nlocal");
        app.storage.save_document(&saved, "external")?;
        assert!(
            RasterizeNoteAction
                .execute(&mut app, Some("note.md"))
                .is_err()
        );
        assert_eq!(app.storage.load_document("note.md")?.source(), "external");
        assert_eq!(app.editor.body.lines().join("\n"), "retained\n\nlocal");
        assert!(app.flush_drafts().is_ok());
        let storage = app.storage.clone();
        drop(app);
        assert!(storage.pending_document_recovery()?);
        assert_eq!(storage.recover_documents_explicit()?.len(), 1);
        assert_eq!(storage.load_document("note.md")?.source(), "external");
        Ok(())
    }

    #[test]
    fn removes_redundant_empty_lines_and_edge_spacing() {
        assert_eq!(
            rasterize_spacing("\n\n# Title\n\n\nBody\n\n"),
            "# Title\n\nBody"
        );
    }

    #[test]
    fn preserves_non_empty_content_and_single_separators() {
        let content = "# Title\n\nParagraph\n\n- one\n- two";
        assert_eq!(rasterize_spacing(content), content);
    }

    #[test]
    fn preserves_empty_lines_inside_fenced_code() {
        let content = "```text\none\n\n\n two\n```\n\n\nAfter";
        assert_eq!(
            rasterize_spacing(content),
            "```text\none\n\n\n two\n```\n\nAfter"
        );
    }

    #[test]
    fn removes_trailing_whitespace_outside_fenced_code() {
        let content = "export TEST_ROOT=\"$(mktemp -d)\"                                                                                                                          ";
        assert_eq!(
            rasterize_spacing(content),
            "export TEST_ROOT=\"$(mktemp -d)\""
        );
    }
}
