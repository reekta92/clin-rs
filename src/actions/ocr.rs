use super::Action;
use super::import::{ConvertedImport, MAX_IMPORT_BYTES, process};
use crate::app::App;
use crate::operation::{ErrorCode, OperationError};
use anyhow::{Context, Result, ensure};
use arboard::Clipboard;
use image::{DynamicImage, RgbaImage};
use std::borrow::Cow;
use std::io::Read;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub struct OcrPasteAction;

fn is_wayland() -> bool {
    std::env::var("WAYLAND_DISPLAY").is_ok() || std::env::var("WAYLAND_DISPLAY_NAME").is_ok()
}

fn get_clipboard_image_wayland() -> Result<DynamicImage> {
    let mut command = Command::new("wl-paste");
    command.args(["--type", "image/png"]);
    let output = process::run(
        command,
        None,
        &AtomicBool::new(false),
        Duration::from_secs(5),
    )
    .context("Failed to run wl-paste; install wl-clipboard for Wayland clipboard support")?;
    ensure!(
        output.status.success(),
        "wl-paste failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    crate::image_render::worker::decode_public_image(output.stdout, 0)
        .context("Failed to decode clipboard image data")
}

fn get_clipboard_image_arboard() -> Result<DynamicImage> {
    let mut clipboard = Clipboard::new().context("Failed to initialize clipboard")?;
    let image_data = clipboard
        .get_image()
        .context("No image found in clipboard")?;

    let limits = crate::image_render::worker::public_image_limits();
    let width = u32::try_from(image_data.width)?;
    let height = u32::try_from(image_data.height)?;
    ensure!(
        width > 0
            && height > 0
            && limits.max_image_width.is_none_or(|max| width <= max)
            && limits.max_image_height.is_none_or(|max| height <= max)
            && limits
                .max_alloc
                .is_none_or(|max| image_data.bytes.len() as u64 <= max),
        OperationError::new(
            ErrorCode::InvalidInput,
            "Clipboard image exceeds safety limits"
        )
    );
    let img = RgbaImage::from_raw(width, height, image_data.bytes.into_owned())
        .context("Failed to construct image from clipboard data")?;

    Ok(DynamicImage::ImageRgba8(img))
}

pub(crate) fn convert_file(path: &Path, cancelled: &AtomicBool) -> Result<ConvertedImport> {
    ensure!(
        !cancelled.load(Ordering::Relaxed),
        OperationError::new(ErrorCode::Interrupted, "OCR cancelled")
    );
    let source = path
        .canonicalize()
        .context("Failed to resolve OCR source")?;
    ensure!(
        source.is_file(),
        OperationError::new(ErrorCode::InvalidInput, "OCR source must be a regular file")
    );
    let mut bytes = Vec::new();
    std::fs::File::open(source)?
        .take(MAX_IMPORT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= MAX_IMPORT_BYTES,
        OperationError::new(
            ErrorCode::InvalidInput,
            "OCR image exceeds 16 MiB safety limit"
        )
    );
    let image = crate::image_render::worker::decode_public_image(bytes, 0).map_err(|error| {
        OperationError::new(
            ErrorCode::InvalidInput,
            format!("Invalid OCR image: {error:#}"),
        )
    })?;
    Ok(ConvertedImport {
        title: super::import::file_stem_title(&path.to_string_lossy()),
        content: extract_text(&image, cancelled)?,
        warning: None,
    })
}

fn extract_text(image: &DynamicImage, cancelled: &AtomicBool) -> Result<String> {
    ensure!(
        crate::fsutil::can_run("tesseract"),
        OperationError::new(
            ErrorCode::Unsupported,
            "Tesseract is required for OCR; install it on PATH"
        )
    );
    let directory = process::ImportDirectory::new()?;
    let path = directory.path.join("image.png");
    image.save_with_format(&path, image::ImageFormat::Png)?;
    let mut command = Command::new("tesseract");
    command.arg(path).args(["-", "-l", "eng"]);
    let output = process::run(command, None, cancelled, Duration::from_secs(60))?;
    ensure!(
        output.status.success(),
        "Tesseract failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8(output.stdout).map_err(|error| {
        OperationError::new(
            ErrorCode::InvalidInput,
            format!("Invalid OCR text: {error}"),
        )
    })?;
    let text = super::import::sanitize_import_content(text.trim().to_owned());
    ensure!(
        !text.trim().is_empty(),
        OperationError::new(ErrorCode::InvalidInput, "OCR extracted no text")
    );
    Ok(text)
}

impl Action for OcrPasteAction {
    fn id(&self) -> Cow<'static, str> {
        Cow::Borrowed("ocr.paste")
    }

    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed("OCR Paste")
    }

    fn description(&self) -> Cow<'static, str> {
        Cow::Borrowed("Extract text from image in clipboard using Tesseract and append to note")
    }
    fn category(&self) -> super::ActionCategory {
        super::ActionCategory::Append
    }

    fn glyph(&self) -> (&'static str, &'static str) {
        crate::ui::icons::OCR.pair()
    }

    fn execute(&self, app: &mut App, context_note_id: Option<&str>) -> Result<()> {
        let note_id = context_note_id.context("No note selected for OCR Paste")?;

        let dynamic_image = if is_wayland() {
            get_clipboard_image_wayland().or_else(|e| {
                app.messages.push(
                    format!("Wayland clipboard failed: {e}. Falling back to arboard."),
                    crate::app::messages::MessageSeverity::Warning,
                );
                get_clipboard_image_arboard()
            })?
        } else {
            get_clipboard_image_arboard()?
        };

        let extracted_text = extract_text(&dynamic_image, &AtomicBool::new(false))?;
        app.insert_content(
            crate::popups::ImportTarget::AppendCurrent,
            Some(note_id),
            String::new(),
            format!("---\n**OCR Extract:**\n{extracted_text}"),
        )?;
        app.set_temporary_status("OCR text appended successfully");

        Ok(())
    }
}

/// Paste an image from the clipboard into the active view.
/// Saves the image as a PNG attachment and inserts the appropriate reference.
pub struct PasteImageAction;

impl Action for PasteImageAction {
    fn id(&self) -> Cow<'static, str> {
        Cow::Borrowed("paste_image")
    }

    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed("Paste Image")
    }

    fn description(&self) -> Cow<'static, str> {
        Cow::Borrowed("Paste an image from the clipboard into the active view as an attachment")
    }

    fn category(&self) -> super::ActionCategory {
        super::ActionCategory::General
    }

    fn glyph(&self) -> (&'static str, &'static str) {
        crate::ui::icons::IMAGE.pair()
    }

    fn execute(&self, app: &mut App, _context_note_id: Option<&str>) -> Result<()> {
        ensure_image_owner(app)?;
        // Get image from clipboard
        let dynamic_image = if is_wayland() {
            get_clipboard_image_wayland().or_else(|e| {
                app.messages.push(
                    format!("Wayland clipboard failed: {e}. Falling back to arboard."),
                    crate::app::messages::MessageSeverity::Warning,
                );
                get_clipboard_image_arboard()
            })?
        } else {
            get_clipboard_image_arboard()?
        };

        // Save to temp file then import
        let directory = process::ImportDirectory::new()?;
        let temp_path = directory.path.join("image.png");
        dynamic_image
            .save_with_format(&temp_path, image::ImageFormat::Png)
            .context("Failed to save clipboard image to temp PNG")?;

        let rel_path = app
            .storage
            .import_attachment(&temp_path, &app.config.image.attachments_subdir)?;
        insert_image_reference(app, &rel_path)?;
        Ok(())
    }
}

/// Insert an image from a file picker dialog into the active view.
pub struct InsertImageFromFileAction;

impl Action for InsertImageFromFileAction {
    fn id(&self) -> Cow<'static, str> {
        Cow::Borrowed("insert_image_from_file")
    }

    fn name(&self) -> Cow<'static, str> {
        Cow::Borrowed("Insert Image from File")
    }

    fn description(&self) -> Cow<'static, str> {
        Cow::Borrowed("Pick an image file and insert it into the active view as an attachment")
    }

    fn category(&self) -> super::ActionCategory {
        super::ActionCategory::General
    }

    fn glyph(&self) -> (&'static str, &'static str) {
        crate::ui::icons::IMAGE.pair()
    }

    fn execute(&self, app: &mut App, _context_note_id: Option<&str>) -> Result<()> {
        ensure_image_owner(app)?;
        let picked = crate::ui::pick_file("Image", "png;jpg;jpeg;gif;webp;bmp")?;
        if let Some(path_str) = picked {
            let src = std::path::Path::new(&path_str);
            let rel_path = app
                .storage
                .import_attachment(src, &app.config.image.attachments_subdir)?;
            insert_image_reference(app, &rel_path)?;
        }
        Ok(())
    }
}

/// Shared helper: insert an attachment reference into the currently active view.
fn ensure_image_owner(app: &App) -> Result<()> {
    let context = super::ActionContext::capture(app, None, None);
    anyhow::ensure!(
        context.markdown_editor(app)
            || (app.mode == crate::app::ViewMode::Canvas
                && app.canvas_state.as_ref().is_some_and(|s| !s.state.locked
                    && s.state.path.is_file()
                    && s.palette_input_available())),
        "Image insertion requires an active Markdown editor or editable Canvas"
    );
    Ok(())
}

pub(crate) fn insert_image_reference(app: &mut App, rel_path: &str) -> Result<()> {
    ensure_image_owner(app)?;
    match app.mode {
        crate::app::ViewMode::Edit => {
            // Insert `![](path)` at cursor in the editor body
            let ref_text = format!("![]({rel_path})");
            app.editor.body.insert_str(&ref_text);
            app.editor.autosave_status = crate::editor::AutosaveStatus::Unsaved;
            app.editor.autosave_timer =
                Some(std::time::Instant::now() + std::time::Duration::from_secs(2));
            app.request_editor_preview_update();
        }
        crate::app::ViewMode::Canvas => {
            if let Some(plugin) = &mut app.canvas_state {
                let state = &mut plugin.state;
                state.record_undo_state();
                let (cx, cy) = (state.viewport_x, state.viewport_y);
                let id = format!(
                    "img_{}",
                    uuid::Uuid::new_v4()
                        .to_string()
                        .split('-')
                        .next()
                        .unwrap_or("0")
                );
                state
                    .data
                    .nodes
                    .push(pinstar::data::CanvasNode::File(pinstar::data::FileNode {
                        id,
                        x: cx,
                        y: cy,
                        width: 200.0,
                        height: 150.0,
                        file: rel_path.to_string(),
                        subpath: None,
                        title: None,
                        color: None,
                    }));
                state.sync_to_raw_editor();
                state
                    .save()
                    .context("Image inserted in Canvas; save failed, live node retained")?;
            }
        }
        crate::app::ViewMode::Draw => {
            app.set_temporary_status("Image pasting not supported in this view");
        }
        _ => {
            app.set_temporary_status("Image pasting not supported in this view");
        }
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    #[test]
    fn ocr_preserves_lines_and_tabs_in_the_saved_note() -> Result<()> {
        let Ok(root) = std::env::var("CLIN_OCR_TEST_ROOT") else {
            let root = tempfile::tempdir()?;
            DynamicImage::new_rgba8(1, 1).save(root.path().join("image.png"))?;
            for (name, script) in [
                (
                    "wl-paste",
                    "#!/bin/sh\nexec /bin/cat \"$CLIN_OCR_TEST_ROOT/image.png\"\n",
                ),
                (
                    "tesseract",
                    "#!/bin/sh\nprintf 'first line\\nsecond line\\tcolumn\\007\\n'\n",
                ),
            ] {
                let path = root.path().join(name);
                fs::write(&path, script)?;
                fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
            }
            let output = Command::new(std::env::current_exe()?)
                .args([
                    "--exact",
                    "actions::ocr::tests::ocr_preserves_lines_and_tabs_in_the_saved_note",
                ])
                .env("CLIN_OCR_TEST_ROOT", root.path())
                .env("WAYLAND_DISPLAY", "test")
                .env("PATH", root.path())
                .output()?;
            assert!(output.status.success(), "{output:?}");
            return Ok(());
        };
        let _guard = crate::config::ConfigTestGuard::lock();
        crate::config::set_config_path_override(Path::new(&root).join("config.toml"));
        let vault = std::path::Path::new(&root).join("vault");
        fs::create_dir_all(&vault)?;
        let storage = crate::storage::Storage {
            data_dir: vault.clone(),
            notes_dir: vault.clone(),
            config_dir: vault.clone(),
            templates_dir: vault.join(".clin/templates"),
            skip_dir_patterns: Vec::new(),
            frontmatter_policy: crate::frontmatter::WritePolicy::default(),
        };
        storage.create_document("note.md", "original")?;
        let mut app = App::new(storage)?;
        OcrPasteAction.execute(&mut app, Some("note.md"))?;
        assert_eq!(
            app.storage.load_note("note.md")?.content,
            "original\n\n---\n**OCR Extract:**\nfirst line\nsecond line\tcolumn"
        );
        app.load_and_open_note("note.md", None);
        app.editor.body = crate::editor_document::EditorDocument::from_text("pending local");
        OcrPasteAction.execute(&mut app, Some("note.md"))?;
        assert_eq!(
            app.storage.load_note("note.md")?.content,
            "pending local\n\n---\n**OCR Extract:**\nfirst line\nsecond line\tcolumn"
        );
        let before = app.storage.load_document("note.md")?;
        app.editor.body = crate::editor_document::EditorDocument::from_text("retained local");
        app.storage.save_document(&before, "external")?;
        assert!(OcrPasteAction.execute(&mut app, Some("note.md")).is_err());
        assert_eq!(app.storage.load_document("note.md")?.source(), "external");
        assert_eq!(
            app.editor.body.lines().join("\n"),
            "retained local\n\n---\n**OCR Extract:**\nfirst line\nsecond line\tcolumn"
        );
        Ok(())
    }
}
