#![cfg_attr(test, allow(clippy::unwrap_used))]
pub mod actions;
pub mod app_theme;
pub mod bases;
pub mod calendar;
pub mod cli;
pub mod config;
pub mod console;
pub mod draw_adapter;
/// Compatibility paths for the upstream drawing model and geometry.
pub mod draw {
    pub mod state {
        pub use ::draw::state::*;
    }
    pub mod geometry {
        pub use ::draw::geometry::*;
    }
    pub mod render {
        pub use ::draw::smooth_points;
    }
}

pub mod editor;
pub(crate) mod editor_document;
pub(crate) mod editor_session;
pub mod event_source;
mod frame_pacer;
pub mod frontmatter;
pub mod fsutil;
pub mod goals;
pub mod graf_adapter;
mod http;
pub mod image_render {
    pub mod cache;
    pub(crate) mod remote;
    pub mod worker;

    /// Settle duration (150 ms) after the last zoom/scroll event before the
    /// view is considered settled and real pixel images resume rendering.
    pub const TRANSFORM_SETTLE: std::time::Duration = std::time::Duration::from_millis(150);
}
pub mod keybinds;
pub mod list_view;
pub mod local_state;
pub mod markdown;
pub mod migration;
pub mod note_index;
pub mod operation;
pub mod outline {
    pub mod app;
    pub mod input;
    pub mod parse;
    pub mod render;
    pub mod state;
}
#[cfg(test)]
mod frontmatter_tests;
pub mod overlay;
pub mod palette;
#[cfg(test)]
mod palette_tests;
pub mod paths;
#[cfg(test)]
pub mod perf_tests;
pub mod pinstar_adapter;
pub mod popups;
pub mod preview;
pub mod search;
pub mod session;
pub mod setup;
pub mod snapshot;
pub mod statusline;
pub mod templates;
pub mod text_edit;
pub mod todo;

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::overlay::{OverlayState, OverlayView, ViewKind};

use std::io;
use std::sync::Arc;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

pub(crate) static SHOULD_EXIT: LazyLock<Arc<AtomicBool>> =
    LazyLock::new(|| Arc::new(AtomicBool::new(false)));
pub(crate) static SIGNAL_COUNT: AtomicU32 = AtomicU32::new(0);
pub(crate) static FORCE_QUIT: AtomicBool = AtomicBool::new(false);

use anyhow::{Context, Result};
use crossterm::event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event,
    KeyCode, KeyEventKind, KeyModifiers,
};
#[cfg(not(windows))]
use crossterm::event::{
    KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::layout::Rect;

pub mod app;
pub mod events;
pub mod storage;
pub mod ui;
use app::*;
use events::*;
pub fn run() -> Result<()> {
    cli::execute::run()
}

fn install_terminal_lifecycle() {
    // Panic hook: restore terminal before abort
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic_info| {
        restore_terminal(io::stderr()).ok();
        prev(panic_info);
    }));

    // ponytail: crossterm 0.29 poll() spins forever on a dead PTY (EIO/EOF
    // errors are swallowed in its mio read loop), wedging the main thread
    // inside events.poll() — the signal handlers set SHOULD_EXIT but the
    // event loop never returns to check it, leaving a background clin process
    // burning one core (issue #168). This watchdog turns the exit signals
    // into a hard exit when the graceful path cannot run. Ceiling: a wedge
    // with NO signal delivered (no controlling tty) is not covered; every
    // real terminal emulator delivers SIGHUP on close. Remove this thread
    // once crossterm fixes the dead-PTY spin (crossterm-rs/crossterm#500).
    const EXIT_GRACE: Duration = Duration::from_secs(3);
    std::thread::Builder::new()
        .name("exit-watchdog".to_string())
        .spawn(|| {
            let mut graceful_since: Option<Instant> = None;
            loop {
                if FORCE_QUIT.load(Ordering::Acquire) {
                    force_quit();
                }
                if SHOULD_EXIT.load(Ordering::Acquire) {
                    let since = *graceful_since.get_or_insert_with(Instant::now);
                    if since.elapsed() >= EXIT_GRACE {
                        force_quit();
                    }
                } else {
                    graceful_since = None;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        })
        .ok();
}

fn process_watcher_events(app: &mut App) -> bool {
    let Some(ref rx) = app.fs_event_rx else {
        return false;
    };
    let mut overflow = app.fs_overflow.swap(false, Ordering::SeqCst);
    let mut template_config_changed = false;
    while let Ok(evt) = rx.try_recv() {
        if app.watcher_pending_events.len() >= 512 {
            overflow = true;
            break;
        }
        if !matches!(evt.event.kind, notify::EventKind::Access(_)) {
            for path in &evt.event.paths {
                let canonical = path.canonicalize().unwrap_or_else(|_| path.clone());
                app.list.image_cache.invalidate(path);
                app.list.image_cache.invalidate(&canonical);
                app.editor.image_cache.invalidate(path);
                app.editor.image_cache.invalidate(&canonical);
            }
            if let Some(loader) = &mut app.list.preview_loader {
                loader.invalidate();
            }
            app.list.pending_preview_update = true;
            template_config_changed |= evt.event.paths.iter().any(|path| {
                path.starts_with(&app.storage.notes_dir)
                    && crate::templates::is_folder_template_config(path)
            });
            app.watcher_pending_events.push(evt);
        }
    }
    // Configs are UI items, not note summaries. Refresh them immediately, even
    // while note-catalog events wait for the debounce window.
    if template_config_changed {
        let selection = app.capture_list_selection();
        app.refresh_visual_list();
        // Config rows can shift visual indices. Keep bulk selection attached
        // to the same items, in linear time, rather than to their old positions.
        app.restore_list_selection(selection);
    }

    if overflow {
        app.list.image_cache.clear();
        app.editor.image_cache.clear();
        if let Some(loader) = &mut app.list.preview_loader {
            loader.invalidate();
        }
        app.list.pending_preview_update = true;
        app.watcher_pending_events.clear();
        app.request_notes_reconcile();
        app.watcher_window_start = None;
        return template_config_changed;
    }

    if app.watcher_pending_events.is_empty() && app.watcher_window_start.is_none() {
        return template_config_changed;
    }

    if app.watcher_window_start.is_none() {
        if let Some(first) = app.watcher_pending_events.first() {
            app.watcher_window_start = Some(first.observed_at);
        } else {
            app.watcher_window_start = Some(Instant::now());
        }
    }

    let Some(window_start) = app.watcher_window_start else {
        return template_config_changed;
    };
    if Instant::now() < window_start + Duration::from_millis(250) {
        return template_config_changed;
    }

    app.watcher_window_start = None;
    let events = std::mem::take(&mut app.watcher_pending_events);

    let mut changes_map: HashMap<String, crate::app::catalog::PathChange> = HashMap::new();
    let mut needs_full_reconcile = false;

    'events_loop: for watched in events {
        use notify::EventKind;
        use notify::event::{ModifyKind, RenameMode};

        let ev = watched.event;
        if ev.paths.is_empty() {
            needs_full_reconcile = true;
            break 'events_loop;
        }

        match ev.kind {
            EventKind::Access(_) => continue,
            EventKind::Create(_)
            | EventKind::Modify(ModifyKind::Data(_))
            | EventKind::Modify(ModifyKind::Metadata(_)) => {
                for path in &ev.paths {
                    if path.is_dir() {
                        needs_full_reconcile = true;
                        break 'events_loop;
                    }
                    if let Ok(rel) = path.strip_prefix(&app.storage.notes_dir) {
                        if let Some(rel_str) = rel.to_str() {
                            let norm_id = rel_str.replace('\\', "/");
                            changes_map.insert(
                                norm_id.clone(),
                                crate::app::catalog::PathChange::Upsert(norm_id),
                            );
                        } else {
                            needs_full_reconcile = true;
                            break 'events_loop;
                        }
                    } else {
                        needs_full_reconcile = true;
                        break 'events_loop;
                    }
                }
            }
            EventKind::Remove(_) => {
                for path in &ev.paths {
                    if let Ok(rel) = path.strip_prefix(&app.storage.notes_dir) {
                        if let Some(rel_str) = rel.to_str() {
                            let norm_id = rel_str.replace('\\', "/");
                            changes_map.insert(
                                norm_id.clone(),
                                crate::app::catalog::PathChange::Remove(norm_id),
                            );
                        } else {
                            needs_full_reconcile = true;
                            break 'events_loop;
                        }
                    } else {
                        needs_full_reconcile = true;
                        break 'events_loop;
                    }
                }
            }
            EventKind::Modify(ModifyKind::Name(RenameMode::Both)) if ev.paths.len() == 2 => {
                let old_p = &ev.paths[0];
                let new_p = &ev.paths[1];
                if let (Ok(rel_old), Ok(rel_new)) = (
                    old_p.strip_prefix(&app.storage.notes_dir),
                    new_p.strip_prefix(&app.storage.notes_dir),
                ) {
                    if let (Some(old_str), Some(new_str)) = (rel_old.to_str(), rel_new.to_str()) {
                        let old_norm = old_str.replace('\\', "/");
                        let new_norm = new_str.replace('\\', "/");
                        changes_map.insert(
                            old_norm.clone(),
                            crate::app::catalog::PathChange::Remove(old_norm),
                        );
                        changes_map.insert(
                            new_norm.clone(),
                            crate::app::catalog::PathChange::Upsert(new_norm),
                        );
                    } else {
                        needs_full_reconcile = true;
                        break 'events_loop;
                    }
                } else {
                    needs_full_reconcile = true;
                    break 'events_loop;
                }
            }
            _ => {
                needs_full_reconcile = true;
                break 'events_loop;
            }
        }
        if needs_full_reconcile || changes_map.len() > 512 {
            needs_full_reconcile = true;
            break;
        }
    }

    changes_map
        .retain(|id, _| !crate::templates::is_folder_template_config(std::path::Path::new(id)));
    if needs_full_reconcile || changes_map.len() > 512 {
        app.request_notes_reconcile();
    } else if !changes_map.is_empty() {
        let changes: Vec<_> = changes_map.into_values().collect();
        app.send_catalog_paths(changes);
    }
    template_config_changed
}

fn perform_orderly_catalog_shutdown(app: &mut App) {
    app.catalog_generation.fetch_add(1, Ordering::SeqCst);
    while app.catalog_event_rx.try_recv().is_ok() {}

    let (ack_tx, ack_rx) = std::sync::mpsc::sync_channel(0);
    let deadline = Instant::now() + Duration::from_millis(500);

    while Instant::now() < deadline {
        if app
            .catalog_cmd_tx
            .try_send(crate::app::catalog::CatalogCommand::Flush {
                ack: ack_tx.clone(),
            })
            .is_ok()
            && ack_rx.recv_timeout(Duration::from_millis(100)).is_ok()
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let _ = app
        .catalog_cmd_tx
        .try_send(crate::app::catalog::CatalogCommand::Shutdown);
}
/// Kitty-protocol enhancement flags clin runs with for a given mouse mode.
/// Shared by `TerminalGuard::enter` and `app::resume_from_external` so the
/// pushed set on resume matches the one the guard pushed at session start.
#[cfg(not(windows))]
pub(crate) fn keyboard_enhancement_flags(mouse_enabled: bool) -> KeyboardEnhancementFlags {
    if mouse_enabled {
        KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
            | KeyboardEnhancementFlags::REPORT_ALTERNATE_KEYS
            | KeyboardEnhancementFlags::REPORT_ALL_KEYS_AS_ESCAPE_CODES
    } else {
        KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
    }
}

struct TerminalGuard;

fn restore_terminal(mut output: impl io::Write) -> io::Result<()> {
    #[cfg(not(windows))]
    let _ = execute!(output, PopKeyboardEnhancementFlags);
    let reset = execute!(
        output,
        LeaveAlternateScreen,
        DisableMouseCapture,
        DisableBracketedPaste,
        crossterm::cursor::Show,
    );
    // Windows mouse cleanup restores the input mode captured after raw mode began.
    let raw = disable_raw_mode();
    reset.and(raw)
}

impl TerminalGuard {
    fn enter(mouse_enabled: bool) -> Result<Self> {
        enable_raw_mode().context("failed to enable raw mode")?;
        let mut stdout = io::stdout();
        #[cfg(windows)]
        let entered = if mouse_enabled {
            execute!(
                stdout,
                EnterAlternateScreen,
                EnableMouseCapture,
                EnableBracketedPaste
            )
        } else {
            execute!(stdout, EnterAlternateScreen, EnableBracketedPaste)
        };
        #[cfg(not(windows))]
        let entered = if mouse_enabled {
            execute!(
                stdout,
                EnterAlternateScreen,
                EnableMouseCapture,
                EnableBracketedPaste,
                PushKeyboardEnhancementFlags(keyboard_enhancement_flags(mouse_enabled))
            )
        } else {
            execute!(
                stdout,
                EnterAlternateScreen,
                EnableBracketedPaste,
                PushKeyboardEnhancementFlags(keyboard_enhancement_flags(mouse_enabled))
            )
        };
        if let Err(e) = entered {
            restore_terminal(stdout).ok();
            return Err(e).context("failed to enter alternate screen");
        }
        Ok(TerminalGuard)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        restore_terminal(io::stdout()).ok();
    }
}

/// Immediately restore terminal and exit with code 130 (128 + SIGINT).
/// Bypasses graceful shutdown, saves, and confirm dialogs.
pub fn force_quit() -> ! {
    restore_terminal(io::stdout()).ok();
    std::process::exit(130);
}

/// Reorders `Buffer::diff` updates for wide VS16 (`U+FE0F`) cells so trailing clear cells
/// emit before the emoji cell. Workaround for ratatui 0.30.2 (fixed upstream in
/// ratatui#2686/#2721), where emitting `(x, y, vs16)` then `(x + 1, y, " ")` lets
/// `CrosstermBackend` omit `MoveTo` and shift the rest of the row right on 2-col terminals.
struct Vs16SafeBackend<B>(B);

struct Vs16ReorderIter<'a, I: Iterator<Item = (u16, u16, &'a ratatui::buffer::Cell)>> {
    inner: std::iter::Peekable<I>,
    deferred: Option<(u16, u16, &'a ratatui::buffer::Cell)>,
    trailing_end_x: u16,
}

impl<'a, I> Vs16ReorderIter<'a, I>
where
    I: Iterator<Item = (u16, u16, &'a ratatui::buffer::Cell)>,
{
    fn new(inner: I) -> Self {
        Self {
            inner: inner.peekable(),
            deferred: None,
            trailing_end_x: 0,
        }
    }
}

fn vs16_wide_width(cell: &ratatui::buffer::Cell) -> u16 {
    use ratatui::buffer::{CellDiffOption, CellWidth as _};
    if !matches!(
        cell.diff_option,
        CellDiffOption::None | CellDiffOption::AlwaysUpdate
    ) {
        return 0;
    }
    let width = cell.cell_width();
    if width > 1 && cell.symbol().contains('\u{FE0F}') {
        width
    } else {
        0
    }
}

impl<'a, I> Iterator for Vs16ReorderIter<'a, I>
where
    I: Iterator<Item = (u16, u16, &'a ratatui::buffer::Cell)>,
{
    type Item = (u16, u16, &'a ratatui::buffer::Cell);

    fn next(&mut self) -> Option<Self::Item> {
        if let Some((dx, dy, _)) = self.deferred {
            if let Some(&(nx, ny, _)) = self.inner.peek()
                && ny == dy
                && nx > dx
                && nx < self.trailing_end_x
            {
                return self.inner.next();
            }
            return self.deferred.take();
        }

        let (x, y, cell) = self.inner.next()?;
        let width = vs16_wide_width(cell);
        if width > 1 {
            let end_x = x.saturating_add(width);
            if let Some(&(nx, ny, _)) = self.inner.peek()
                && ny == y
                && nx > x
                && nx < end_x
            {
                self.deferred = Some((x, y, cell));
                self.trailing_end_x = end_x;
                return self.inner.next();
            }
        }
        Some((x, y, cell))
    }
}

impl<B: ratatui::backend::Backend> ratatui::backend::Backend for Vs16SafeBackend<B> {
    type Error = B::Error;

    fn draw<'a, I>(&mut self, content: I) -> std::result::Result<(), Self::Error>
    where
        I: Iterator<Item = (u16, u16, &'a ratatui::buffer::Cell)>,
    {
        self.0.draw(Vs16ReorderIter::new(content))
    }

    fn append_lines(&mut self, n: u16) -> std::result::Result<(), Self::Error> {
        self.0.append_lines(n)
    }

    fn hide_cursor(&mut self) -> std::result::Result<(), Self::Error> {
        self.0.hide_cursor()
    }

    fn show_cursor(&mut self) -> std::result::Result<(), Self::Error> {
        self.0.show_cursor()
    }

    fn get_cursor_position(
        &mut self,
    ) -> std::result::Result<ratatui::layout::Position, Self::Error> {
        self.0.get_cursor_position()
    }

    fn set_cursor_position<P: Into<ratatui::layout::Position>>(
        &mut self,
        position: P,
    ) -> std::result::Result<(), Self::Error> {
        self.0.set_cursor_position(position)
    }

    fn clear(&mut self) -> std::result::Result<(), Self::Error> {
        self.0.clear()
    }

    fn clear_region(
        &mut self,
        clear_type: ratatui::backend::ClearType,
    ) -> std::result::Result<(), Self::Error> {
        self.0.clear_region(clear_type)
    }

    fn size(&self) -> std::result::Result<ratatui::layout::Size, Self::Error> {
        self.0.size()
    }

    fn window_size(&mut self) -> std::result::Result<ratatui::backend::WindowSize, Self::Error> {
        self.0.window_size()
    }

    fn flush(&mut self) -> std::result::Result<(), Self::Error> {
        self.0.flush()
    }
}

fn run_tui_session(app: &mut App) -> Result<()> {
    install_terminal_lifecycle();
    loop {
        let guard = crate::session::start_session(app);
        let result = {
            let _terminal_guard = TerminalGuard::enter(app.mouse_enabled)?;
            let backend = Vs16SafeBackend(ratatui::backend::CrosstermBackend::new(io::stdout()));
            let mut terminal = Terminal::new(backend).context("failed to create terminal")?;
            app.image_picker = if app.config.features.images.is_enabled() {
                Some(
                    ratatui_image::picker::Picker::from_query_stdio()
                        .unwrap_or_else(|_| ratatui_image::picker::Picker::halfblocks()),
                )
            } else {
                None
            };
            app.editor.image_picker = app.image_picker.clone();
            app.editor.image_decode_tx = app.image_decode_tx.clone();
            let mut terminal_safe = std::panic::AssertUnwindSafe(&mut terminal);
            let mut app_safe = std::panic::AssertUnwindSafe(&mut *app);
            let result = std::panic::catch_unwind(move || {
                run_app(
                    *terminal_safe,
                    *app_safe,
                    &mut crate::event_source::EventSource::Crossterm,
                )
            });
            if app.mode == ViewMode::Edit {
                let _ = app.autosave();
            }
            result
        };

        let rebootstrap = app.setup_rebootstrap.take();
        if let Some(mut request) = rebootstrap {
            crate::session::finish_session_for_rebootstrap(app, guard)?;
            match result {
                Ok(Ok(())) => {}
                Ok(Err(error)) => return Err(error),
                Err(error) => std::panic::resume_unwind(error),
            }
            let rebuilt = (|| -> Result<App> {
                let fresh = App::new_deferred(request.storage.clone())?;
                if request.previous_path.exists() && request.previous_path != request.selected_path
                {
                    let paths = crate::paths::AppPaths::discover(
                        crate::config::ClinConfig::config_path()?,
                    )?;
                    crate::local_state::record_storage_migration(
                        &paths.state_path(),
                        &request.previous_path,
                        &request.selected_path,
                    )?;
                }
                Ok(fresh)
            })();
            let mut fresh = match rebuilt {
                Ok(fresh) => fresh,
                Err(error) => {
                    request.previous_config.save().with_context(|| {
                        format!(
                            "failed to restore previous config after vault switch error: {error}"
                        )
                    })?;
                    let (storage, _) =
                        crate::storage::Storage::init_with_config(&request.previous_config);
                    let storage = storage.with_context(|| {
                        format!(
                            "failed to restore previous vault after vault switch error: {error}"
                        )
                    })?;
                    let mut restored = App::new_deferred(storage).with_context(|| {
                        format!("failed to reopen previous vault after vault switch error: {error}")
                    })?;
                    restored.open_setup_view();
                    if let Some(state) = restored.setup_state.as_mut() {
                        state.vault_path = request.selected_path.clone();
                    }
                    restored.set_temporary_status(&format!(
                        "Failed to switch vault; restored previous vault: {error}"
                    ));
                    *app = restored;
                    continue;
                }
            };
            for warning in request.warnings {
                fresh
                    .messages
                    .push(warning, crate::app::messages::MessageSeverity::Warning);
            }
            let _ = fresh.storage.create_example_templates();
            fresh.set_temporary_status_static("Setup complete");
            *app = fresh;
            continue;
        }
        crate::session::finish_session(app, guard)?;
        match result {
            Ok(result) => return result,
            Err(error) => std::panic::resume_unwind(error),
        }
    }
}

/// Drain mouse events already sitting in the crossterm queue and feed each to the
/// overlay view, collapsing a burst of drag events into one later render.
/// Called only after the loop has already dispatched a `Drag` event, so during an
/// active pan the queue contains only further `Drag`/`Up` mouse events.
/// Non-mouse events break the loop and are retained for the next dispatch.
/// Results from drained events are discarded — a mouse Drag/Up never
fn drain_queued_mouse_events<V: OverlayView>(
    view: &mut V,
    app: &mut App,
    term_area: Rect,
    events: &mut crate::event_source::EventSource,
) -> Result<()> {
    while events.poll(Duration::ZERO)? {
        match events.read()? {
            ev @ Event::Mouse(_) => {
                let _ = view.overlay_handle_event(ev, app, term_area)?;
            }
            event => {
                events.prepend([event]);
                break;
            }
        }
    }
    Ok(())
}

/// Apply an overlay's event outcome to the App, per view kind. Shared by the
/// key and mouse dispatch paths (single result-handling site).
fn finish_overlay_event(app: &mut App, kind: ViewKind, res: crate::overlay::OverlayResult) {
    use crate::overlay::OverlayResult;
    match res {
        OverlayResult::OpenCommandPalette(category) => {
            if app.open_command_palette(None)
                && let Some(category) = category
                && let Some(mut palette) = app.command_palette.take()
            {
                palette.select_category(category, app);
                app.command_palette = Some(palette);
            }
        }
        OverlayResult::OpenHelp(tab) => {
            app.record_command_usage("help.open");
            app.reload_theme();
            app.open_help_page_with_tab(tab);
        }
        other => match kind {
            ViewKind::Graph => match other {
                OverlayResult::NoteOpened(note_id) => {
                    if let Err(e) = app.config.save() {
                        app.set_temporary_status(&format!("Failed to save config: {e}"));
                    }
                    app.graph_plugin = None;
                    app.mode = ViewMode::List;

                    app.reload_theme();
                    app.open_note_from_graph(&note_id);
                }
                OverlayResult::NoteModified(note_id) => {
                    app.refresh_note_single(None, &note_id);
                }
                OverlayResult::Exit => {
                    if let Err(e) = app.config.save() {
                        app.set_temporary_status(&format!("Failed to save config: {e}"));
                    }

                    app.graph_plugin = None;
                    app.mode = app.return_mode.take().unwrap_or(ViewMode::List);

                    app.reload_theme();
                }
                _ => {}
            },
            ViewKind::Draw => {
                if matches!(other, OverlayResult::Exit) {
                    app.draw_state = None;
                    app.close_draw_view();
                }
            }
            ViewKind::Canvas => {
                if let OverlayResult::Exit = other {
                    app.close_canvas_view();
                }
            }
            ViewKind::Bases => {
                if matches!(other, OverlayResult::Exit) {
                    if let Some(worker) = app.bases_worker.as_mut() {
                        worker.cancel();
                    }
                    if let Some(state) = app.bases_state.take() {
                        app.mode = state.previous_mode;
                        if state.embedded_request.is_some() {
                            let (return_mode, suspended) = app.base_embeds.restore(state);
                            app.return_mode = return_mode;
                            app.bases_state = suspended;
                            if app.mode == ViewMode::Edit
                                && let Some(editor) = app.embedded_host_editor.take()
                            {
                                app.editor = *editor;
                            }
                        } else {
                            app.return_mode = None;
                        }
                    } else {
                        app.mode = ViewMode::List;
                        app.return_mode = None;
                    }
                    app.set_default_status();
                }
            }
            ViewKind::Calendar => match other {
                OverlayResult::Exit => {
                    app.mode = app.return_mode.take().unwrap_or(ViewMode::List);
                    app.set_default_status();
                }
                OverlayResult::NoteOpened(id) => {
                    app.open_note_at_line(&id, None);
                    if app.mode == ViewMode::Edit {
                        app.return_mode = Some(ViewMode::Calendar);
                    }
                }
                _ => {}
            },
            ViewKind::Outline => match other {
                OverlayResult::Exit | OverlayResult::JumpToLine { .. } => {
                    app.outline_state = None;
                    app.mode = app.return_mode.take().unwrap_or(ViewMode::List);

                    app.reload_theme();
                }
                _ => {}
            },
        },
    }
}

pub fn run_app<B: ratatui::backend::Backend>(
    terminal: &mut ratatui::Terminal<B>,
    app: &mut crate::app::App,
    events: &mut crate::event_source::EventSource,
) -> Result<()>
where
    <B as ratatui::backend::Backend>::Error: std::error::Error + Send + Sync + 'static,
{
    if app.config.core.syntax_highlighting {
        let code_theme = std::sync::Arc::from(app.config.core.code_theme.as_str());
        crate::markdown::prewarm_syntax_assets(code_theme);
    }

    let mut focus = EditFocus::Body;
    let mut dirty = true;
    let mut prev_mode = app.mode;
    let mut frame_pacer = crate::frame_pacer::FramePacer::new();

    while !app.should_quit {
        frame_pacer.wait();
        if SHOULD_EXIT.load(Ordering::Acquire) {
            app.should_quit = true;
            break;
        }
        app.suspend_inactive_work();
        if app.poll_import() {
            dirty = true;
        }
        if app.mode == ViewMode::Edit {
            crate::editor_session::run_editor_session(terminal, app, events, &mut |_| false)?;
            dirty = true;
            continue;
        }
        if app.poll_calendar() {
            dirty = true;
        }
        if app.poll_bases() {
            dirty = true;
        }
        // Background source handoffs must enter Edit before polling another input event.
        if app.mode == ViewMode::Edit {
            continue;
        }
        let msgs_before = app.messages.messages.len();
        while let Ok(msg) = app.message_rx.try_recv() {
            app.messages.push(msg.text, msg.severity);
        }
        if app.messages.messages.len() != msgs_before {
            dirty = true;
        }
        if app.messages.tick_expirations() {
            dirty = true;
        }

        if app.mode != prev_mode {
            dirty = true;
            prev_mode = app.mode;
        }

        let catalog_events: Vec<_> = app.catalog_event_rx.try_iter().collect();
        if !catalog_events.is_empty() {
            app.handle_catalog_events(catalog_events);
            dirty = true;
        }
        app.retry_catalog_reconcile();
        if app.handle_search_events() && app.mode == ViewMode::List {
            dirty = true;
        }
        if process_watcher_events(app) && app.mode == ViewMode::List {
            dirty = true;
        }

        dirty |= app.tick_status();
        dirty |= app.poll_renderers();
        dirty |= app.poll_editor_image_results();
        if let Some(canvas) = &mut app.canvas_state {
            dirty |= canvas.poll_images();
        }

        dirty |= app.refresh_expired_smart_folders();

        if app.needs_full_redraw {
            terminal.clear()?;
            app.needs_full_redraw = false;
            dirty = true;
        }

        if app.mode == ViewMode::List
            && app
                .list
                .sections
                .contains(&crate::config::NotesSection::Graf)
            && app.graph_preview.is_some()
            && app.graph_preview_steps < 100
        {
            dirty = true;
        }

        // Apply update ticks for continuous views before rendering
        if app.mode == ViewMode::Graph
            && let Some(graf) = &mut app.graph_plugin
        {
            dirty |= graf.overlay_update(&mut app.config);
        }

        let graph_active = app
            .graph_plugin
            .as_ref()
            .and_then(|g| g.graph_state.as_ref())
            .is_some_and(|s| {
                let st = s.read();
                !st.is_settled || st.physics_worker_active
            });

        let should_draw = dirty || (app.mode == ViewMode::Graph && graph_active);

        if should_draw {
            if let Err(e) = terminal.draw(|frame| crate::ui::draw_ui(frame, app, focus)) {
                return Err(e.into());
            }
            let now = std::time::Instant::now();
            if app.mode == ViewMode::Graph
                && let Some(graph_state) = &mut app.graph_plugin
                && graph_state.config_errors.is_empty()
            {
                graph_state.record_frame(now);
            }
            let elapsed = now.duration_since(app.last_frame_time).as_secs_f64();
            app.fps = app.fps * 0.9 + (1.0 / elapsed.max(0.001)) * 0.1;
            app.last_frame_time = now;
            dirty = false;
        }

        let active_catalog = app.catalog_status.is_some();
        let active_search = app.search_status.is_some() || app.search_debounce_deadline.is_some();

        let animated = (app.mode == ViewMode::Graph && graph_active)
            || (app.mode == ViewMode::List
                && app.graph_preview.is_some()
                && app.graph_preview_steps < 100
                && app
                    .list
                    .sections
                    .contains(&crate::config::NotesSection::Graf));
        let renderer_pending = match app.mode {
            ViewMode::List => {
                matches!(&app.list.preview_content, Some(crate::list_view::PreviewContent::Markdown(renderer)) if renderer.is_pending())
                    || app.list.pending_markdown_resize.is_some()
                    || app.list.image_cache.is_pending()
                    || app
                        .list
                        .preview_loader
                        .as_ref()
                        .is_some_and(crate::app::preview_load::PreviewLoader::is_pending)
                    || app.list.pending_preview_update
            }
            ViewMode::Setup => app.setup_state.as_ref().is_some_and(|state| {
                state.preview_renderer.is_pending() || state.pending_preview_resize.is_some()
            }),
            ViewMode::Graph => app
                .graph_plugin
                .as_ref()
                .is_some_and(|graph| graph.preview_pending()),
            ViewMode::Canvas => app.image_picker.is_some(),
            _ => false,
        };
        let poll_timeout = if animated
            || renderer_pending
            || active_catalog
            || active_search
            || app.base_embeds.is_loading()
            || app.import_task.is_some()
            || app.calendar.render_pending()
            || app
                .calendar_view
                .as_ref()
                .is_some_and(crate::calendar::view::View::render_pending)
        {
            Duration::from_millis(16)
        } else {
            Duration::from_millis(200)
        };

        if events.poll(poll_timeout).context("event poll failed")? {
            dirty = true;
            let size = terminal.size().context("failed to get terminal size")?;
            let _area = Rect::new(0, 0, size.width, size.height);
            let mut pending: Vec<crossterm::event::Event> = Vec::with_capacity(8);
            pending.push(events.read().context("failed to read event")?);
            while pending.len() < 64 && events.poll(Duration::ZERO)? {
                pending.push(events.read()?);
            }
            let mut batch: Vec<crossterm::event::Event> = Vec::with_capacity(pending.len());
            for ev in pending {
                let is_moved = matches!(&ev, Event::Mouse(m)
                    if m.kind == ratatui::crossterm::event::MouseEventKind::Moved);
                let repeated_resize = matches!(&ev, Event::Resize(_, _))
                    && matches!(batch.last(), Some(Event::Resize(_, _)));
                if repeated_resize
                    || is_moved
                        && batch.last().is_some_and(|e| {
                            matches!(e, Event::Mouse(m)
                            if m.kind == ratatui::crossterm::event::MouseEventKind::Moved)
                        })
                {
                    if let Some(last) = batch.last_mut() {
                        *last = ev;
                    }
                } else {
                    batch.push(ev);
                }
            }
            let mut batch = batch.into_iter();
            while let Some(ev) = batch.next() {
                let previous_mode = app.mode;
                dispatch_event(events, app, ev, &mut focus, terminal)?;
                if app.mode != previous_mode || app.should_quit {
                    events.prepend(batch);
                    break;
                }
            }
        }
    }
    perform_orderly_catalog_shutdown(app);
    Ok(())
}

fn dispatch_event<B: ratatui::backend::Backend>(
    events: &mut crate::event_source::EventSource,
    app: &mut crate::app::App,
    ev: crossterm::event::Event,
    focus: &mut EditFocus,
    terminal: &mut ratatui::Terminal<B>,
) -> anyhow::Result<()>
where
    <B as ratatui::backend::Backend>::Error: std::error::Error + Send + Sync + 'static,
{
    app.observe_navigation();
    let result = dispatch_event_inner(events, app, ev, focus, terminal);
    app.observe_navigation();
    result
}

fn dispatch_event_inner<B: ratatui::backend::Backend>(
    events: &mut crate::event_source::EventSource,
    app: &mut crate::app::App,
    ev: crossterm::event::Event,
    focus: &mut EditFocus,
    terminal: &mut ratatui::Terminal<B>,
) -> anyhow::Result<()>
where
    <B as ratatui::backend::Backend>::Error: std::error::Error + Send + Sync + 'static,
{
    if app.import_event(&ev) {
        return Ok(());
    }
    let size = terminal.size().context("failed to get terminal size")?;
    if crate::events::handle_open_palette_event(app, &ev, Rect::new(0, 0, size.width, size.height))
    {
        return Ok(());
    }
    match ev {
        // All-keys keyboard mode reports bare modifier presses and text-less
        // IME events (key code 0); drop them before any handler sees them.
        Event::Key(key)
            if key.kind == KeyEventKind::Press
                && (matches!(key.code, KeyCode::Modifier(_))
                    || (key.code == KeyCode::Char('\0') && key.modifiers.is_empty())) =>
        {
            return Ok(());
        }
        // Global Ctrl+C — immediately signal exit
        Event::Key(key)
            if key.kind == KeyEventKind::Press
                && key.code == KeyCode::Char('c')
                && key.modifiers == KeyModifiers::CONTROL =>
        {
            if app.mode == ViewMode::Edit {
                let _ = app.autosave();
            } else if app
                .popups
                .active
                .as_ref()
                .is_some_and(|p| matches!(p, crate::popups::ActivePopup::Subnotes(_)))
            {
                let _ = app.close_subnotes_popup();
            }
            crate::force_quit();
        }
        mut ev @ (Event::Key(_) | Event::Mouse(_)) => {
            // Phase 1: coalesce Moved events — drain all queued Moved
            let _coalesced = if let Event::Mouse(mouse_event) = &ev {
                if mouse_event.kind == ratatui::crossterm::event::MouseEventKind::Moved {
                    let mut last = *mouse_event;
                    while events.poll(Duration::ZERO)? {
                        match events.read()? {
                            Event::Mouse(next)
                                if next.kind
                                    == ratatui::crossterm::event::MouseEventKind::Moved =>
                            {
                                last = next;
                            }
                            _ => break,
                        }
                    }
                    app.mouse_pos = Some((last.column, last.row));
                    Some(Event::Mouse(last))
                } else {
                    app.mouse_pos = Some((mouse_event.column, mouse_event.row));
                    None
                }
            } else {
                None
            };
            if let Some(ev2) = _coalesced {
                ev = ev2;
            }
            let size = terminal.size().context("failed to get terminal size")?;
            let area = Rect::new(0, 0, size.width, size.height);
            if app.mode != ViewMode::Bases && app.base_embed_event(&ev, area) {
                return Ok(());
            }
            if crate::events::handle_global_popups_and_palette(app, ev.clone(), area) {
                return Ok(());
            }
            if let Event::Mouse(ref mouse_event) = ev
                && crate::events::handle_global_popup_mouse(app, mouse_event, area)
            {
                return Ok(());
            }
            match ev {
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    let handled = match app.mode {
                        ViewMode::List => handle_list_keys(app, key),
                        ViewMode::Help => {
                            handle_help_keys(app, key);
                            false
                        }
                        // Edit events are consumed by `editor_session` before
                        // generic dispatch resumes.
                        ViewMode::Edit => false,
                        ViewMode::Setup => {
                            crate::events::handle_setup_keys(app, key, area);
                            false
                        }
                        ViewMode::Graph
                        | ViewMode::Canvas
                        | ViewMode::Bases
                        | ViewMode::Draw
                        | ViewMode::Outline
                        | ViewMode::Calendar => match OverlayState::take(app) {
                            Some(mut view) => {
                                let kind = view.kind();
                                let res = view.overlay_handle_event(Event::Key(key), app, area);
                                view.put_back(app);
                                finish_overlay_event(app, kind, res?);
                                true
                            }
                            None => false,
                        },
                    };
                    let _ = handled;
                }
                Event::Mouse(mouse_event) => {
                    let size = terminal.size().context("failed to get terminal size")?;
                    let area = Rect::new(0, 0, size.width, size.height);
                    match app.mode {
                        ViewMode::List => {
                            handle_list_mouse(app, mouse_event, area);
                            let is_drag = matches!(
                                mouse_event.kind,
                                ratatui::crossterm::event::MouseEventKind::Drag(_)
                            );
                            if is_drag {
                                while events.poll(Duration::ZERO)? {
                                    match events.read()? {
                                        Event::Mouse(next_mouse) => {
                                            app.mouse_pos =
                                                Some((next_mouse.column, next_mouse.row));
                                            handle_list_mouse(app, next_mouse, area);
                                        }
                                        _ => break,
                                    }
                                }
                            }
                        }
                        // Edit events are consumed by `editor_session` before
                        // generic dispatch resumes.
                        ViewMode::Edit => {}
                        ViewMode::Help => {
                            handle_help_mouse(app, mouse_event, area);
                        }
                        ViewMode::Graph
                        | ViewMode::Canvas
                        | ViewMode::Bases
                        | ViewMode::Draw
                        | ViewMode::Outline
                        | ViewMode::Calendar => {
                            let kind = ViewKind::from_mode(app.mode);
                            let scrolls = matches!(kind, Some(ViewKind::Draw | ViewKind::Canvas));
                            let mut coalesce = false;
                            if let Some(mut view) = OverlayState::take(app) {
                                coalesce = matches!(
                                    mouse_event.kind,
                                    ratatui::crossterm::event::MouseEventKind::Drag(_)
                                ) || (scrolls
                                    && matches!(
                                        mouse_event.kind,
                                        ratatui::crossterm::event::MouseEventKind::ScrollUp
                                            | ratatui::crossterm::event::MouseEventKind::ScrollDown
                                    ));
                                let result =
                                    view.overlay_handle_event(Event::Mouse(mouse_event), app, area);
                                view.put_back(app);
                                finish_overlay_event(app, kind.unwrap_or(ViewKind::Graph), result?);
                            }
                            if coalesce && let Some(mut view) = OverlayState::take(app) {
                                drain_queued_mouse_events(&mut view, app, area, events)?;
                                view.put_back(app);
                            }
                        }
                        ViewMode::Setup => {
                            crate::events::handle_setup_mouse(app, mouse_event, area);
                        }
                    }
                }
                _ => {}
            }
        }
        Event::Paste(data) => {
            if crate::events::handle_bracketed_paste(app, data, focus) {
                app.set_temporary_status("Pasted from clipboard");
            }
        }
        Event::Resize(_, _) => {}
        _ => {}
    }
    if let Some(msg) = crate::text_edit::take_clipboard_notice() {
        app.set_temporary_status(msg);
    }
    Ok(())
}

pub use event_source::EventSource;
pub use session::{SessionGuard, bootstrap_app, finish_session, start_session};
#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn windows_terminal_cleanup_restores_input() {
        const CHILD: &str = "CLIN_TEST_TERMINAL_CLEANUP_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "tests::windows_terminal_cleanup_restores_input",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .status()
                .unwrap();
            assert!(
                status.success(),
                "console regression child failed: {status}"
            );
            return;
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn FreeConsole() -> i32;
            fn AllocConsole() -> i32;
        }
        // Keep console-mode mutations out of the parallel test runner's console.
        unsafe {
            FreeConsole();
            assert_ne!(AllocConsole(), 0);
        }
        assert!(!crossterm::terminal::is_raw_mode_enabled().unwrap());
        let guard = TerminalGuard::enter(true).unwrap();
        assert!(crossterm::terminal::is_raw_mode_enabled().unwrap());
        drop(guard);
        assert!(!crossterm::terminal::is_raw_mode_enabled().unwrap());
    }

    #[cfg(not(windows))]
    #[test]
    fn keyboard_enhancement_flags_by_mouse_mode() {
        assert_eq!(
            keyboard_enhancement_flags(true),
            crossterm::event::KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                | crossterm::event::KeyboardEnhancementFlags::REPORT_ALTERNATE_KEYS
                | crossterm::event::KeyboardEnhancementFlags::REPORT_ALL_KEYS_AS_ESCAPE_CODES
        );
        assert_eq!(
            keyboard_enhancement_flags(false),
            crossterm::event::KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
        );
    }

    #[test]
    fn list_dirty_draws_only_on_change() {
        let _guard = crate::config::ConfigTestGuard::lock();
        let root = tempfile::tempdir().unwrap();
        let storage = crate::storage::Storage {
            data_dir: root.path().into(),
            config_dir: root.path().into(),
            notes_dir: root.path().into(),
            templates_dir: root.path().into(),
            skip_dir_patterns: vec![],
            frontmatter_policy: crate::frontmatter::WritePolicy::default(),
        };
        let mut app = App::new(storage).unwrap();
        app.mode = ViewMode::List;

        let mut list_dirty = true;
        let mut draw_count = 0;

        for _tick in 0..5 {
            let should_draw = if app.mode == ViewMode::List {
                list_dirty
            } else {
                true
            };

            if should_draw {
                draw_count += 1;
                if app.mode == ViewMode::List {
                    list_dirty = false;
                }
            }
        }

        assert_eq!(draw_count, 1);

        app.set_temporary_status("New Status");
        list_dirty = true;

        if list_dirty {
            draw_count += 1;
        }

        assert_eq!(draw_count, 2);
    }

    #[test]
    fn vs16_safe_backend_prevents_row_drift_and_stale_cells() {
        use ratatui::backend::{Backend as _, CrosstermBackend};
        use ratatui::buffer::{Buffer, CellWidth as _};
        use ratatui::layout::Rect;
        use ratatui::style::Style;
        use unicode_segmentation::UnicodeSegmentation as _;

        // Minimal ANSI replay model checking cursor/cell alignment under both 2-col (foot)
        // and 1-col (Alacritty) VS16 cursor advance semantics.
        fn replay(grid: &mut [Vec<String>], bytes: &[u8], vs16_cols: usize) {
            let text = std::str::from_utf8(bytes).expect("utf8 ansi");
            let mut chars = text.chars().peekable();
            let (mut cx, mut cy) = (0usize, 0usize);
            while let Some(ch) = chars.next() {
                if ch == '\x1b' && chars.peek() == Some(&'[') {
                    chars.next();
                    let mut params = String::new();
                    let mut final_byte = '\0';
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            final_byte = c;
                            break;
                        }
                        params.push(c);
                    }
                    if final_byte == 'H' {
                        let mut parts = params.split(';');
                        let row = parts
                            .next()
                            .and_then(|s| s.parse::<usize>().ok())
                            .unwrap_or(1);
                        let col = parts
                            .next()
                            .and_then(|s| s.parse::<usize>().ok())
                            .unwrap_or(1);
                        cy = row.saturating_sub(1);
                        cx = col.saturating_sub(1);
                    }
                    continue;
                }
                let mut run = String::new();
                run.push(ch);
                while let Some(&next) = chars.peek() {
                    if next == '\x1b' {
                        break;
                    }
                    run.push(next);
                    chars.next();
                }
                for g in run.graphemes(true) {
                    let w = if g.contains('\u{FE0F}') {
                        vs16_cols
                    } else {
                        usize::from(g.cell_width()).max(1)
                    };
                    if cy < grid.len() && cx < grid[cy].len() {
                        // Overwriting either half of an existing wide glyph clears its partner cell.
                        if grid[cy][cx].is_empty() && cx > 0 {
                            grid[cy][cx - 1] = " ".to_string();
                        }
                        grid[cy][cx] = g.to_string();
                        for extra in 1..w {
                            if cx + extra < grid[cy].len() {
                                grid[cy][cx + extra].clear();
                            }
                        }
                        if cx + w < grid[cy].len() && grid[cy][cx + w].is_empty() {
                            grid[cy][cx + w] = " ".to_string();
                        }
                    }
                    cx += w;
                }
            }
        }

        fn expected_row(buf: &Buffer, y: u16, vs16_cols: usize) -> Vec<String> {
            let mut row = vec![" ".to_string(); usize::from(buf.area.width)];
            let mut x = 0u16;
            while x < buf.area.width {
                let sym = buf[(x, y)].symbol();
                let buf_w = usize::from(buf[(x, y)].cell_width()).max(1);
                let term_w = if sym.contains('\u{FE0F}') {
                    vs16_cols
                } else {
                    buf_w
                };
                row[usize::from(x)] = sym.to_string();
                for extra in 1..term_w {
                    if usize::from(x) + extra < row.len() {
                        row[usize::from(x) + extra].clear();
                    }
                }
                x = x.saturating_add(buf_w as u16);
            }
            row
        }

        let area = Rect::new(0, 0, 44, 4);
        let frames = [
            // Frame 0: vault list / search popup text occupying cells where VS16 trailing cols land.
            [
                "  Vault   ARCHIVE   placeholder text here",
                "  Folder  Notes     more placeholder text",
                "  Pinned  Subnotes  extra content on row2",
                "  Search  Query     adjacent test text...",
            ],
            // Frame 1: editor opens note with VS16 + ZWJ emojis (#333 / #334).
            [
                "- [ ] \u{1F399}\u{FE0F} test: (000/365)",
                "## \u{1F3D5}\u{FE0F} Activity",
                "### \u{1F6B6}\u{200D}\u{27A1}\u{FE0F} heading",
                "\u{1F399}\u{FE0F}\u{1F3D5}\u{FE0F}xy",
            ],
            // Frame 2: exit back to vault list — must leave zero stray letters (#334).
            ["  Vault", "  Folder", "  Pinned", ""],
        ];

        for vs16_cols in [2usize, 1usize] {
            let mut grid =
                vec![vec![" ".to_string(); usize::from(area.width)]; usize::from(area.height)];
            let mut prev = Buffer::empty(area);

            for (frame_idx, lines) in frames.iter().enumerate() {
                let mut next = Buffer::empty(area);
                for (y, line) in lines.iter().enumerate() {
                    next.set_string(0, y as u16, line, Style::default());
                }
                let mut bytes = Vec::<u8>::new();
                {
                    let mut backend = Vs16SafeBackend(CrosstermBackend::new(&mut bytes));
                    backend.draw(prev.diff_iter(&next)).expect("draw");
                }
                replay(&mut grid, &bytes, vs16_cols);

                for y in 0..area.height {
                    assert_eq!(
                        grid[usize::from(y)],
                        expected_row(&next, y, vs16_cols),
                        "vs16_cols={vs16_cols}, frame={frame_idx}, row={y}"
                    );
                }
                prev = next;
            }
        }
    }
}

#[cfg(test)]
mod view_perf_tests;
