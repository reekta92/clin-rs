use crate::actions::Action;
use crate::app::{App, EditFocus, EditSidebar};
use crate::keybinds::EditAction;
use crate::keybinds::SequenceConfig;
use crate::text_edit::{MouseTextSelection, apply_text_shortcuts, update_selection_for_move};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui_textarea::Input;

use super::{
    contains_cell, edit_view_input_areas, edit_view_md_preview_area, get_title_text,
    make_title_editor, move_textarea_cursor_to_mouse,
};

fn leave_editor(app: &mut App, focus: &mut EditFocus) {
    if let Err(e) = app.autosave() {
        app.set_temporary_status(&e);
        return;
    }
    app.editor.find_popup = None;
    app.editor.link_picker = None;
    let prev_id = app.editor.editing_id.clone();
    let new_id = app.editor.editing_id.clone();
    app.back_to_list(prev_id.as_deref(), new_id.as_deref());
    *focus = EditFocus::Body;
}

/// Collect notes matching `query` (fuzzy on title/id; all visible notes when empty).
fn collect_link_picker_results(app: &App, query: &str) -> Vec<(String, String)> {
    use fuzzy_matcher::FuzzyMatcher;
    let query = query.trim();
    let current_id = app.editor.editing_id.as_deref();
    if query.is_empty() {
        return app
            .visible_notes()
            .filter(|(_, n)| Some(n.id.as_str()) != current_id)
            .map(|(_, n)| (n.id.clone(), n.title.clone()))
            .collect();
    }
    let matcher = fuzzy_matcher::skim::SkimMatcherV2::default();
    let mut scored: Vec<(i64, String, String)> = app
        .visible_notes()
        .filter(|(_, n)| Some(n.id.as_str()) != current_id)
        .filter_map(|(_, n)| {
            let score = matcher
                .fuzzy_match(&n.title, query)
                .into_iter()
                .chain(matcher.fuzzy_match(&n.id, query))
                .max()?;
            Some((score, n.id.clone(), n.title.clone()))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.2.cmp(&b.2)));
    scored
        .into_iter()
        .map(|(_, id, title)| (id, title))
        .collect()
}

/// Auto-close Markdown/bracket pairs, skip over already-present closing delimiters,
/// and delete empty pairs on Backspace. Returns `true` when the key was handled.
fn handle_auto_close_pair(
    body: &mut crate::editor_document::EditorDocument,
    key: KeyEvent,
) -> bool {
    if body.selection_range().is_some() {
        return false;
    }
    let pos = body.cursor();
    let line = body.lines().get(pos.row).map(String::as_str).unwrap_or("");
    let prev_char = pos.col.checked_sub(1).and_then(|idx| line.chars().nth(idx));
    let next_char = line.chars().nth(pos.col);

    if key.code == KeyCode::Backspace && key.modifiers == KeyModifiers::NONE {
        let is_empty_pair = matches!(
            (prev_char, next_char),
            (Some('['), Some(']'))
                | (Some('('), Some(')'))
                | (Some('{'), Some('}'))
                | (Some('"'), Some('"'))
                | (Some('\''), Some('\''))
                | (Some('`'), Some('`'))
        );
        if is_empty_pair {
            body.input(Input::from(KeyEvent::new(
                KeyCode::Delete,
                KeyModifiers::NONE,
            )));
            body.input(Input::from(KeyEvent::new(
                KeyCode::Backspace,
                KeyModifiers::NONE,
            )));
            return true;
        }
        return false;
    }

    if !matches!(key.modifiers, KeyModifiers::NONE | KeyModifiers::SHIFT) {
        return false;
    }
    let KeyCode::Char(c) = key.code else {
        return false;
    };

    // Skip over an existing closing delimiter instead of duplicating it.
    if matches!(c, ']' | ')' | '}' | '"' | '\'' | '`') && next_char == Some(c) {
        body.move_cursor(ratatui_textarea::CursorMove::Forward);
        return true;
    }

    // Typing the second '*' of "**" auto-inserts the closing "**".
    if c == '*' && prev_char == Some('*') && next_char != Some('*') {
        body.insert_str("***");
        body.move_cursor(ratatui_textarea::CursorMove::Back);
        body.move_cursor(ratatui_textarea::CursorMove::Back);
        return true;
    }

    // Don't auto-pair apostrophes inside words (e.g. "don't").
    if c == '\'' && prev_char.is_some_and(char::is_alphanumeric) {
        return false;
    }

    let closing = match c {
        '[' => Some(']'),
        '(' => Some(')'),
        '{' => Some('}'),
        '"' => Some('"'),
        '\'' => Some('\''),
        '`' => Some('`'),
        _ => None,
    };
    let Some(close) = closing else {
        return false;
    };
    let mut pair = String::with_capacity(2);
    pair.push(c);
    pair.push(close);
    body.insert_str(&pair);
    body.move_cursor(ratatui_textarea::CursorMove::Back);
    true
}

/// Collect all lines containing the query (case-insensitive), returning (line_index, line_text) pairs.
fn collect_find_results(
    document: &crate::editor_document::EditorDocument,
    query_lower: &str,
) -> Vec<(usize, String)> {
    document
        .lines()
        .iter()
        .enumerate()
        .filter(|(_, line)| line.to_lowercase().contains(query_lower))
        .map(|(index, line)| (index, line.to_string()))
        .collect()
}

/// Jump the cursor to the next search match starting at or after the current cursor position.
/// Wraps around to the beginning of the document. Returns true if a match was found.
fn jump_to_next_search_match(
    document: &mut crate::editor_document::EditorDocument,
    query: &str,
) -> bool {
    if query.is_empty() {
        return false;
    }
    let query_lower = query.to_lowercase();
    let cursor = document.cursor();
    let lines = document.lines();
    if lines.is_empty() {
        return false;
    }
    for offset in 0..lines.len() {
        let row = (cursor.row + offset) % lines.len();
        let from_col = if offset == 0 { cursor.col } else { 0 };
        let line_lower = lines[row].to_lowercase();
        for (byte_offset, _) in line_lower.match_indices(&query_lower) {
            let col = line_lower[..byte_offset].chars().count();
            if col >= from_col {
                document.move_cursor(ratatui_textarea::CursorMove::Jump(row as u16, col as u16));
                return true;
            }
        }
    }
    false
}

/// Count total matches and current-match index (1-based) for a plain-text query.
/// Returns `None` when the query is empty or there are zero matches.
fn search_match_stats(
    lines: &[String],
    (row, col): (usize, usize),
    query: &str,
) -> Option<(usize, usize)> {
    if query.is_empty() {
        return None;
    }
    let ql = query.to_lowercase();
    let total: usize = lines
        .iter()
        .map(|l| l.to_lowercase().matches(&ql).count())
        .sum();
    if total == 0 {
        return None;
    }
    let before_row: usize = lines[..row]
        .iter()
        .map(|l| l.to_lowercase().matches(&ql).count())
        .sum();
    let line = &lines[row];
    let line_lower = line.to_lowercase();
    let on_row = line_lower
        .match_indices(&ql)
        .take_while(|(b, _)| line_lower[..*b].chars().count() <= col)
        .count();
    let current = before_row + on_row;
    Some((current.min(total), total))
}

pub fn handle_edit_keys(app: &mut App, key: KeyEvent, focus: &mut EditFocus) -> bool {
    // --- Go-to-line input popup ---
    if app.editor.go_to_line_input.is_some() {
        app.seq_matcher.clear();
        let input = app.editor.go_to_line_input.take();
        match key.code {
            KeyCode::Esc => {}
            KeyCode::Enter => {
                if let Some(line_str) = &input
                    && let Ok(line) = line_str.parse::<usize>()
                {
                    let target = line.saturating_sub(1); // 1-based → 0-based
                    let max = app.editor.body.lines().len().saturating_sub(1);
                    let row = target.min(max);
                    app.editor
                        .body
                        .move_cursor(ratatui_textarea::CursorMove::Jump(row as u16, 0));
                    app.request_editor_preview_update();
                }
            }
            KeyCode::Char(c) if c.is_ascii_digit() => {
                let mut s = input.unwrap_or_default();
                s.push(c);
                app.editor.go_to_line_input = Some(s);
            }
            KeyCode::Backspace => {
                let mut s = input.unwrap_or_default();
                s.pop();
                if !s.is_empty() {
                    app.editor.go_to_line_input = Some(s);
                }
            }
            _ => {
                // Re-insert unhandled input
                if let Some(s) = input {
                    app.editor.go_to_line_input = Some(s);
                }
            }
        }
        return false;
    }

    if let Some(popup) = &mut app.editor.link_picker {
        app.seq_matcher.clear();
        match crate::ui::quick_search::handle_quick_search_keys(popup, key, &app.keybinds, 10) {
            crate::ui::quick_search::QuickSearchAction::Submit => {
                if let Some((_, title)) = popup.results.get(popup.selected).cloned() {
                    let link = format!("[[{title}]]");
                    app.editor.body.insert_str(&link);
                    app.request_editor_preview_update();
                    app.editor.links = app.compute_links();
                }
                app.editor.link_picker = None;
            }
            crate::ui::quick_search::QuickSearchAction::Cancel => {
                app.editor.link_picker = None;
            }
            crate::ui::quick_search::QuickSearchAction::Edited => {
                let query = popup.query();
                let results = collect_link_picker_results(app, &query);
                if let Some(popup) = &mut app.editor.link_picker {
                    popup.results = results;
                    if popup.selected >= popup.results.len() {
                        popup.selected = popup.results.len().saturating_sub(1);
                    }
                    popup.scroll_to_selected(10);
                    popup.info = Some(format!("{} notes", popup.results.len()));
                }
            }
            crate::ui::quick_search::QuickSearchAction::Navigated => {}
        }
        return false;
    }

    if let Some(popup) = &mut app.editor.find_popup {
        app.seq_matcher.clear();
        match crate::ui::quick_search::handle_quick_search_keys(popup, key, &app.keybinds, 10) {
            crate::ui::quick_search::QuickSearchAction::Submit => {
                if let Some(&(line_idx, ref line_text)) = popup.results.get(popup.selected) {
                    let ql = popup.query().to_lowercase();
                    let col = line_text
                        .to_lowercase()
                        .find(&ql)
                        .map(|b| line_text[..b].chars().count())
                        .unwrap_or(0);
                    app.editor
                        .body
                        .move_cursor(ratatui_textarea::CursorMove::Jump(
                            line_idx as u16,
                            col as u16,
                        ));
                }
                app.editor.find_popup = None;
                app.editor.link_picker = None;
            }
            crate::ui::quick_search::QuickSearchAction::Cancel => {
                app.editor.find_popup = None;
                app.editor.link_picker = None;
            }
            crate::ui::quick_search::QuickSearchAction::Edited => {
                let query_lower = popup.query().to_lowercase();
                if query_lower.is_empty() {
                    popup.results.clear();
                } else {
                    popup.results = collect_find_results(&app.editor.body, &query_lower);
                }
                if popup.selected >= popup.results.len() {
                    popup.selected = popup.results.len().saturating_sub(1);
                }
                popup.scroll_to_selected(10);
                let query = popup.query();
                let _ = jump_to_next_search_match(&mut app.editor.body, &query);
                let cursor = app.editor.body.cursor();
                popup.info =
                    search_match_stats(app.editor.body.lines(), (cursor.row, cursor.col), &query)
                        .map(|(n, total)| format!("{n}/{total}"));
            }
            _ => {}
        }
        return false;
    }
    if app.editor.link_preview && crate::events::is_cancel_popup(&app.keybinds, &key, false) {
        app.close_link_preview();
        return false;
    }

    let _ = app.editor.ensure_frontmatter();
    if *focus == EditFocus::Frontmatter
        && app
            .editor
            .frontmatter
            .as_ref()
            .is_none_or(|state| !state.visible)
    {
        *focus = EditFocus::Body;
    }
    if *focus == EditFocus::Frontmatter
        && key.code == KeyCode::Esc
        && app
            .editor
            .frontmatter
            .as_ref()
            .is_some_and(|state| state.input.is_some())
    {
        app.frontmatter_key(key);
        return false;
    }
    // Esc: leave editor.
    if key.modifiers == KeyModifiers::NONE && key.code == KeyCode::Esc {
        leave_editor(app, focus);
        return false;
    }

    let seq = app.config.sequences_enabled();
    let counts = app.config.counts_enabled();
    let outcome = app
        .keybinds
        .resolve_edit(&mut app.seq_matcher, key, seq, counts);
    if let crate::keybinds::MatchOutcome::Matched(action, _) = outcome
        && let Some(id) = action.palette_action_id()
    {
        app.record_command_usage(id);
    }
    match outcome {
        crate::keybinds::MatchOutcome::Matched(action, _count) => match action {
            EditAction::ToggleFrontmatter => {
                app.toggle_frontmatter();
                *focus = if app
                    .editor
                    .frontmatter
                    .as_ref()
                    .is_some_and(|state| state.visible)
                {
                    EditFocus::Frontmatter
                } else {
                    EditFocus::Body
                };
                return false;
            }
            EditAction::CycleFocus => {
                *focus = match *focus {
                    EditFocus::Title
                        if app
                            .editor
                            .frontmatter
                            .as_ref()
                            .is_some_and(|state| state.visible) =>
                    {
                        EditFocus::Frontmatter
                    }
                    EditFocus::Frontmatter | EditFocus::Title => EditFocus::Body,
                    EditFocus::Body => {
                        if app.editor.sidebar != EditSidebar::None {
                            EditFocus::Sidebar
                        } else {
                            EditFocus::Title
                        }
                    }
                    EditFocus::Sidebar => EditFocus::Title,
                };
                return false;
            }
            EditAction::Back => {
                leave_editor(app, focus);
                return false;
            }
            EditAction::Save => {
                if app.autosave().is_ok() {
                    app.editor.autosave_status = crate::editor::AutosaveStatus::RecentlySaved;
                    app.editor.last_saved_time = Some(std::time::Instant::now());
                    app.editor.autosave_timer = None;
                }
                return true;
            }
            EditAction::ToggleMermaidRendering => {
                app.toggle_mermaid_rendering();
                return false;
            }
            EditAction::ToggleMarkdownPreview => {
                app.toggle_markdown_preview();
                if *focus == EditFocus::Sidebar {
                    *focus = EditFocus::Body;
                }
                return false;
            }
            EditAction::ToggleOutline => {
                if app.feature_disabled(
                    app.config.features.outline_view.is_enabled(),
                    "Outline view",
                    "outline_view",
                ) {
                    return false;
                }
                app.toggle_outline_pane();
                if app.editor.sidebar == EditSidebar::None && *focus == EditFocus::Sidebar {
                    *focus = EditFocus::Body;
                }
                return false;
            }
            EditAction::ToggleBases => {
                app.toggle_bases_pane();
                return false;
            }
            EditAction::ToggleLinks => {
                app.toggle_links_pane();
                if app.editor.sidebar == EditSidebar::None && *focus == EditFocus::Sidebar {
                    *focus = EditFocus::Body;
                }
                return false;
            }
            EditAction::PreviewLink => {
                app.open_link_preview();
                return false;
            }
            EditAction::PreviewPageUp => {
                if let Some(renderer) = &mut app.editor.md_preview_renderer {
                    renderer.prev_page();
                    return false;
                }
            }
            EditAction::PreviewPageDown => {
                if let Some(renderer) = &mut app.editor.md_preview_renderer {
                    renderer.next_page();
                    return false;
                }
            }
            EditAction::ManageSubnotes => {
                app.open_subnotes_popup();
                return false;
            }
            EditAction::PasteImage => {
                if *focus != EditFocus::Body {
                    return false;
                }
                if app.feature_disabled(app.config.features.import.is_enabled(), "Import", "import")
                {
                    return false;
                }
                let action = &crate::actions::ocr::PasteImageAction;
                if let Err(e) = action.execute(app, None) {
                    app.set_temporary_status(&format!("Paste image failed: {e}"));
                }
                return false;
            }
            EditAction::InsertImageFromFile => {
                if *focus != EditFocus::Body {
                    return false;
                }
                if app.feature_disabled(app.config.features.import.is_enabled(), "Import", "import")
                {
                    return false;
                }
                let action = &crate::actions::ocr::InsertImageFromFileAction;
                if let Err(e) = action.execute(app, None) {
                    app.set_temporary_status(&format!("Insert image failed: {e}"));
                }
                return false;
            }
            EditAction::GoToLine if *focus != EditFocus::Body => return false,
            EditAction::GoToLine => {
                app.editor.go_to_line_input = if app.editor.go_to_line_input.is_some() {
                    None
                } else {
                    Some(String::new())
                };
                return false;
            }
            EditAction::NextHeading if *focus != EditFocus::Body => return false,
            EditAction::NextHeading => {
                app.jump_heading(true);
                return false;
            }
            EditAction::PrevHeading if *focus != EditFocus::Body => return false,
            EditAction::PrevHeading => {
                app.jump_heading(false);
                return false;
            }
            EditAction::InsertDate => {
                let Ok(s) = crate::ui::format_configured_date(
                    &jiff::Zoned::now(),
                    &app.config.editor.date_format,
                ) else {
                    app.set_temporary_status("Invalid editor date format");
                    return false;
                };
                match *focus {
                    EditFocus::Title => {
                        let _ = app.editor.title_editor.insert_str(&s);
                    }
                    EditFocus::Body => {
                        let _ = app.editor.body.insert_str(&s);
                    }
                    EditFocus::Frontmatter | EditFocus::Sidebar => {
                        // no-op
                    }
                }
                app.request_editor_preview_update();
                return false;
            }
            EditAction::InsertLink if *focus != EditFocus::Body => return false,
            EditAction::InsertLink => {
                let mut popup =
                    crate::ui::quick_search::QuickSearch::new("Insert Link", &app.app_theme);
                popup.results = collect_link_picker_results(app, "");
                popup.info = Some(format!("{} notes", popup.results.len()));
                app.editor.link_picker = Some(popup);
                return false;
            }
            EditAction::ToggleZenMode => {
                app.toggle_zen_mode();
                return false;
            }
            EditAction::ToggleWrap => {
                app.toggle_wrap();
                return false;
            }
            EditAction::CycleAlignment => {
                app.cycle_text_alignment();
                return false;
            }
            EditAction::InsertTab if *focus == EditFocus::Frontmatter => {
                app.frontmatter_key(key);
                return false;
            }
            EditAction::InsertTab => {
                match *focus {
                    EditFocus::Title => {
                        let _ = app.editor.title_editor.insert_str("\t");
                    }
                    EditFocus::Body => {
                        let _ = app.editor.body.insert_str("\t");
                    }
                    EditFocus::Frontmatter | EditFocus::Sidebar => {
                        // no-op
                    }
                }
                app.request_editor_preview_update();
                return false;
            }
            EditAction::Find if *focus != EditFocus::Body => return false,
            EditAction::Find => {
                let theme = &app.app_theme;
                let mut popup = crate::ui::quick_search::QuickSearch::new("Find", theme);
                let query_lower = popup.query().to_lowercase();
                if !query_lower.is_empty() {
                    popup.results = collect_find_results(&app.editor.body, &query_lower);
                }
                app.editor.find_popup = Some(popup);
                return false;
            }
            _ => {}
        },
        crate::keybinds::MatchOutcome::Pending => return false,
        crate::keybinds::MatchOutcome::NoMatch => {}
    }
    if app
        .keybinds
        .matches_edit(EditAction::TogglePreviewFullscreen, &key)
    {
        app.toggle_preview_fullscreen();
        return false;
    }

    match *focus {
        EditFocus::Frontmatter => {
            app.seq_matcher.clear();
            app.frontmatter_key(key);
        }
        EditFocus::Sidebar => {
            app.seq_matcher.clear();
            if app
                .keybinds
                .matches_list(crate::keybinds::ListAction::MoveUp, &key)
            {
                app.sidebar_move(-1);
                return false;
            }
            if app
                .keybinds
                .matches_list(crate::keybinds::ListAction::MoveDown, &key)
            {
                app.sidebar_move(1);
                return false;
            }
            if app
                .keybinds
                .matches_list(crate::keybinds::ListAction::Confirm, &key)
            {
                app.sidebar_activate(focus);
                return false;
            }
            // Bare Esc / Back leaves sidebar focus → returns to Body (pane stays visible).
            if key.modifiers == KeyModifiers::NONE && key.code == KeyCode::Esc {
                *focus = EditFocus::Body;
                return false;
            }
            // Any other key is swallowed (no editor insertion while sidebar focused).
            return false;
        }
        EditFocus::Title => {
            app.seq_matcher.clear();
            if key.code == KeyCode::Enter {
                *focus = EditFocus::Body;
                return false;
            }
            update_selection_for_move(&mut app.editor.title_editor, &key);
            if apply_text_shortcuts(&app.keybinds, &mut app.editor.title_editor, key) {
                return false;
            }
            if app.editor.title_editor.input(Input::from(key))
                && app.editor.title_editor.lines().len() > 1
            {
                let normalized =
                    get_title_text(&app.editor.title_editor).replace(['\r', '\n'], " ");
                app.editor.title_editor = make_title_editor(
                    &normalized,
                    app.app_theme.highlight_fg,
                    app.app_theme.highlight_bg,
                );
            }
        }
        EditFocus::Body => {
            app.seq_matcher.clear();
            let revision = app.editor.body.revision();
            update_selection_for_move(&mut app.editor.body, &key);
            if apply_text_shortcuts(&app.keybinds, &mut app.editor.body, key) {
                if app.editor.body.revision() != revision {
                    app.request_editor_preview_update();
                }
                return false;
            }
            if app.config.editor.auto_close_pairs
                && handle_auto_close_pair(&mut app.editor.body, key)
            {
                if app.editor.body.revision() != revision {
                    app.request_editor_preview_update();
                }
                return false;
            }
            if app.editor.body.input(Input::from(key)).content_changed {
                app.request_editor_preview_update();
            }
        }
    }

    false
}

pub(crate) fn handle_edit_mouse(
    app: &mut App,
    mouse_event: MouseEvent,
    terminal_area: Rect,
    focus: &mut EditFocus,
    mouse_selection: &mut MouseTextSelection,
) {
    if let Some(popup) = &mut app.editor.link_picker {
        if let Some(action) = crate::ui::quick_search::handle_quick_search_mouse(
            popup,
            mouse_event,
            terminal_area,
            10,
            app.config.ui.icon_mode,
        ) {
            match action {
                crate::ui::quick_search::QuickSearchAction::Submit => {
                    if let Some((_, title)) = popup.results.get(popup.selected).cloned() {
                        app.editor.body.insert_str(format!("[[{title}]]"));
                        app.request_editor_preview_update();
                        app.editor.links = app.compute_links();
                    }
                    app.editor.link_picker = None;
                }
                crate::ui::quick_search::QuickSearchAction::Cancel => {
                    app.editor.link_picker = None;
                }
                crate::ui::quick_search::QuickSearchAction::Edited => {
                    let query = popup.query();
                    let results = collect_link_picker_results(app, &query);
                    if let Some(popup) = &mut app.editor.link_picker {
                        popup.results = results;
                        if popup.selected >= popup.results.len() {
                            popup.selected = popup.results.len().saturating_sub(1);
                        }
                        popup.scroll_to_selected(10);
                        popup.info = Some(format!("{} notes", popup.results.len()));
                    }
                }
                crate::ui::quick_search::QuickSearchAction::Navigated => {}
            }
        }
        return;
    }

    if let Some(popup) = &mut app.editor.find_popup {
        if let Some(action) = crate::ui::quick_search::handle_quick_search_mouse(
            popup,
            mouse_event,
            terminal_area,
            10,
            app.config.ui.icon_mode,
        ) {
            match action {
                crate::ui::quick_search::QuickSearchAction::Submit => {
                    if let Some(&(line_idx, ref line_text)) = popup.results.get(popup.selected) {
                        let ql = popup.query().to_lowercase();
                        let col = line_text
                            .to_lowercase()
                            .find(&ql)
                            .map(|b| line_text[..b].chars().count())
                            .unwrap_or(0);
                        app.editor
                            .body
                            .move_cursor(ratatui_textarea::CursorMove::Jump(
                                line_idx as u16,
                                col as u16,
                            ));
                    }
                    app.editor.find_popup = None;
                    app.editor.link_picker = None;
                }
                crate::ui::quick_search::QuickSearchAction::Cancel => {
                    app.editor.find_popup = None;
                    app.editor.link_picker = None;
                }
                crate::ui::quick_search::QuickSearchAction::Edited => {
                    let query_lower = popup.query().to_lowercase();
                    if query_lower.is_empty() {
                        popup.results.clear();
                    } else {
                        popup.results = collect_find_results(&app.editor.body, &query_lower);
                    }
                    if popup.selected >= popup.results.len() {
                        popup.selected = popup.results.len().saturating_sub(1);
                    }
                    popup.scroll_to_selected(10);
                    let query = popup.query();
                    let _ = jump_to_next_search_match(&mut app.editor.body, &query);
                    let cursor = app.editor.body.cursor();
                    popup.info = search_match_stats(
                        app.editor.body.lines(),
                        (cursor.row, cursor.col),
                        &query,
                    )
                    .map(|(n, total)| format!("{n}/{total}"));
                }
                crate::ui::quick_search::QuickSearchAction::Navigated => {}
            }
        }
        return;
    }

    if app.frontmatter_mouse(mouse_event, focus, mouse_selection) {
        return;
    }
    let metadata_height = crate::editor::frontmatter::region_height(
        terminal_area.height.saturating_sub(2),
        app.editor
            .frontmatter
            .as_ref()
            .is_some_and(|state| state.visible),
    );
    let input_area = Rect::new(
        terminal_area.x,
        terminal_area.y + metadata_height,
        terminal_area.width,
        terminal_area.height.saturating_sub(metadata_height),
    );
    let (title_inner, body_inner, sidebar_inner) = edit_view_input_areas(
        input_area,
        app.preview_fullscreen,
        app.editor.editor_preview_enabled,
        app.editor.body.lines().len(),
        app.editor_show_line_numbers(),
        app.editor.sidebar,
        app.preview_position,
        app.editor.header_title_rect,
        app.zen_padding(),
    );

    let md_area = if app.preview_fullscreen {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),
                Constraint::Min(0),
                Constraint::Length(1),
            ])
            .split(input_area);
        Some(chunks[1])
    } else if app.editor.editor_preview_enabled {
        edit_view_md_preview_area(
            input_area,
            app.editor.sidebar,
            app.preview_position,
            app.zen_padding(),
        )
    } else {
        None
    };

    if let Some(md_area) = md_area
        && contains_cell(md_area, mouse_event.column, mouse_event.row)
    {
        match mouse_event.kind {
            MouseEventKind::ScrollUp => {
                if let Some(renderer) = &mut app.editor.md_preview_renderer {
                    let h = app.editor.last_body_height.max(1) as usize;
                    renderer.scroll_up(3.min(h));
                    app.editor.preview_scroll_overridden = true;
                }
                return;
            }
            MouseEventKind::ScrollDown => {
                if let Some(renderer) = &mut app.editor.md_preview_renderer {
                    let h = app.editor.last_body_height.max(1) as usize;
                    renderer.scroll_down(3.min(h), h);
                    app.editor.preview_scroll_overridden = true;
                }
                return;
            }
            _ => {}
        }
    }
    if let Some(sb) = sidebar_inner
        && contains_cell(sb, mouse_event.column, mouse_event.row)
    {
        match mouse_event.kind {
            MouseEventKind::ScrollUp => {
                let len = app.sidebar_len();
                let viewport = app.editor.sidebar_list_rect.height as usize;
                app.editor.sidebar_scroll_offset =
                    crate::ui::scroll_viewport(app.editor.sidebar_scroll_offset, -1, len, viewport);
                app.editor.sidebar_selected = crate::ui::clamp_selected_to_view(
                    app.editor.sidebar_selected,
                    app.editor.sidebar_scroll_offset,
                    len,
                    viewport,
                );
                return;
            }
            MouseEventKind::ScrollDown => {
                let len = app.sidebar_len();
                let viewport = app.editor.sidebar_list_rect.height as usize;
                app.editor.sidebar_scroll_offset =
                    crate::ui::scroll_viewport(app.editor.sidebar_scroll_offset, 1, len, viewport);
                app.editor.sidebar_selected = crate::ui::clamp_selected_to_view(
                    app.editor.sidebar_selected,
                    app.editor.sidebar_scroll_offset,
                    len,
                    viewport,
                );
                return;
            }
            _ => {}
        }
    }

    if app.preview_fullscreen {
        return;
    }

    // Scrollbar drag/click on editor body
    if app.config.ui.scrollbars
        && let Some(meta) = app.editor.last_scroll
    {
        let max_pos = meta.content_len.saturating_sub(meta.viewport_len);
        let frac = app.editor.body_viewport_row as f32 / max_pos.max(1) as f32;
        if let Some(new_frac) = crate::ui::scrollbar::handle_scrollbar_mouse(
            &mouse_event,
            meta,
            frac,
            &mut app.editor.scroll_drag,
        ) {
            let new_pos = ((new_frac * max_pos as f32).round() as usize).min(max_pos);
            let delta = new_pos as i16 - app.editor.body_viewport_row as i16;
            if delta != 0 {
                app.scroll_editor(delta, 0);
            }
            return;
        }
    }

    match mouse_event.kind {
        MouseEventKind::Down(MouseButton::Left) => {
            mouse_selection.active = false;
            mouse_selection.dragged = false;
            if let Some(sb) = sidebar_inner
                && contains_cell(sb, mouse_event.column, mouse_event.row)
            {
                *focus = EditFocus::Sidebar;
                let len = app.sidebar_len();
                if let Some(clicked) = crate::ui::list_index_at(
                    mouse_event.row,
                    app.editor.sidebar_list_rect.y,
                    1,
                    app.editor.sidebar_scroll_offset,
                    len,
                ) {
                    let is_double_click = if let Some((lx, ly, lt)) = app.editor.last_sidebar_click
                    {
                        lx == mouse_event.column
                            && ly == mouse_event.row
                            && lt.elapsed().as_millis() < 500
                    } else {
                        false
                    };
                    app.editor.sidebar_selected = clicked;
                    if is_double_click {
                        app.sidebar_activate(focus);
                        app.editor.last_sidebar_click = None;
                    } else {
                        app.editor.last_sidebar_click = Some((
                            mouse_event.column,
                            mouse_event.row,
                            std::time::Instant::now(),
                        ));
                    }
                }
                return;
            }
            app.editor.last_sidebar_click = None;
            if contains_cell(body_inner, mouse_event.column, mouse_event.row) {
                *focus = EditFocus::Body;
                let align = app.editor.text_align;
                let wrap_mode = app.editor.body.textarea().wrap_mode();
                if align != crate::config::TextAlignment::Left
                    && wrap_mode != ratatui_textarea::WrapMode::None
                {
                    let gutter: u16 = if app.editor_show_line_numbers() {
                        app.editor.body.lines().len().max(1).to_string().len() as u16 + 2
                    } else {
                        0
                    };
                    let text_left = body_inner.x + gutter;
                    let text_width = body_inner.width.saturating_sub(gutter);
                    let screen_row = mouse_event.row.saturating_sub(body_inner.y);
                    let rel_col = mouse_event.column.saturating_sub(text_left);
                    let tab_len = app.editor.body.textarea().tab_length();

                    if let Some((r, c)) = crate::ui::aligned_cursor_target(
                        app.editor.body.lines(),
                        &app.editor.visual_row_cache.rows,
                        app.editor.body_viewport_row,
                        screen_row,
                        rel_col,
                        text_width,
                        align,
                        tab_len,
                    ) {
                        app.editor
                            .body
                            .move_cursor(ratatui_textarea::CursorMove::Jump(r as u16, c as u16));
                    }
                } else {
                    let _ = app.editor.body.hit_test_cursor(
                        body_inner,
                        mouse_event.column,
                        mouse_event.row,
                        app.editor.body_viewport_row,
                        app.editor.body_viewport_col,
                    );
                }
                mouse_selection.begin(&mut app.editor.body);
            } else if contains_cell(title_inner, mouse_event.column, mouse_event.row) {
                *focus = EditFocus::Title;
                move_textarea_cursor_to_mouse(
                    &mut app.editor.title_editor,
                    title_inner,
                    mouse_event.column,
                    mouse_event.row,
                    app.editor.title_viewport_row as usize,
                    app.editor.title_viewport_col as usize,
                );
                mouse_selection.begin(&mut app.editor.title_editor);
            }
        }
        MouseEventKind::Drag(MouseButton::Left) => {
            if mouse_selection.active {
                mouse_selection.mark_drag();
                if *focus == EditFocus::Body {
                    let align = app.editor.text_align;
                    let wrap_mode = app.editor.body.textarea().wrap_mode();
                    if align != crate::config::TextAlignment::Left
                        && wrap_mode != ratatui_textarea::WrapMode::None
                    {
                        let gutter: u16 = if app.editor_show_line_numbers() {
                            app.editor.body.lines().len().max(1).to_string().len() as u16 + 2
                        } else {
                            0
                        };
                        let text_left = body_inner.x + gutter;
                        let text_width = body_inner.width.saturating_sub(gutter);
                        let screen_row = mouse_event.row.saturating_sub(body_inner.y);
                        let rel_col = mouse_event.column.saturating_sub(text_left);
                        let tab_len = app.editor.body.textarea().tab_length();

                        if let Some((r, c)) = crate::ui::aligned_cursor_target(
                            app.editor.body.lines(),
                            &app.editor.visual_row_cache.rows,
                            app.editor.body_viewport_row,
                            screen_row,
                            rel_col,
                            text_width,
                            align,
                            tab_len,
                        ) {
                            app.editor
                                .body
                                .move_cursor(ratatui_textarea::CursorMove::Jump(
                                    r as u16, c as u16,
                                ));
                        }
                    } else {
                        let _ = app.editor.body.hit_test_cursor(
                            body_inner,
                            mouse_event.column,
                            mouse_event.row,
                            app.editor.body_viewport_row,
                            app.editor.body_viewport_col,
                        );
                    }
                } else {
                    move_textarea_cursor_to_mouse(
                        &mut app.editor.title_editor,
                        title_inner,
                        mouse_event.column,
                        mouse_event.row,
                        app.editor.title_viewport_row as usize,
                        app.editor.title_viewport_col as usize,
                    );
                }
            }
        }
        MouseEventKind::Up(MouseButton::Left) => {
            let notice = if *focus == EditFocus::Body {
                mouse_selection.finish(&mut app.editor.body, app.config.editor.copy_on_select)
            } else {
                mouse_selection.finish(
                    &mut app.editor.title_editor,
                    app.config.editor.copy_on_select,
                )
            };
            if let Some(notice) = notice {
                app.set_temporary_status(notice);
            }
        }
        MouseEventKind::ScrollDown => {
            if *focus == EditFocus::Body {
                app.scroll_editor(3, 0);
            }
        }
        MouseEventKind::ScrollUp if *focus == EditFocus::Body => {
            app.scroll_editor(-3, 0);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor_document::EditorDocument;

    fn type_char(body: &mut EditorDocument, c: char) {
        let key = KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE);
        if !handle_auto_close_pair(body, key) {
            body.input(Input::from(key));
        }
    }

    #[test]
    fn auto_close_pairs_brackets_wikilinks_bold_quotes_and_backspace() {
        let mut body = EditorDocument::from_text("");
        // [[ -> [[|]]
        type_char(&mut body, '[');
        assert_eq!(&*body.snapshot(), "[]");
        assert_eq!(body.cursor().col, 1);
        type_char(&mut body, '[');
        assert_eq!(&*body.snapshot(), "[[]]");
        assert_eq!(body.cursor().col, 2);
        // Skip over closing ]]
        type_char(&mut body, ']');
        type_char(&mut body, ']');
        assert_eq!(&*body.snapshot(), "[[]]");
        assert_eq!(body.cursor().col, 4);

        // ** -> **|**
        let mut bold = EditorDocument::from_text("");
        type_char(&mut bold, '*');
        assert_eq!(&*bold.snapshot(), "*");
        type_char(&mut bold, '*');
        assert_eq!(&*bold.snapshot(), "****");
        assert_eq!(bold.cursor().col, 2);

        // Contraction apostrophe does not auto-close
        let mut word = EditorDocument::from_text("don");
        word.move_cursor(ratatui_textarea::CursorMove::End);
        type_char(&mut word, '\'');
        type_char(&mut word, 't');
        assert_eq!(&*word.snapshot(), "don't");

        // Backspace inside empty () deletes both chars
        let mut parens = EditorDocument::from_text("");
        type_char(&mut parens, '(');
        assert_eq!(&*parens.snapshot(), "()");
        assert!(handle_auto_close_pair(
            &mut parens,
            KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE)
        ));
        assert_eq!(&*parens.snapshot(), "");
    }

    #[test]
    fn link_picker_filters_notes_and_inserts_wikilink() {
        let dir = tempfile::tempdir().unwrap();
        let storage = crate::storage::Storage {
            data_dir: dir.path().to_path_buf(),
            config_dir: dir.path().to_path_buf(),
            notes_dir: dir.path().to_path_buf(),
            templates_dir: dir.path().to_path_buf(),
            skip_dir_patterns: Vec::new(),
            frontmatter_policy: crate::frontmatter::WritePolicy::default(),
        };
        std::fs::write(dir.path().join("alpha.md"), "---\ntitle: Alpha Note\n---\n").unwrap();
        std::fs::write(dir.path().join("beta.md"), "---\ntitle: Beta Guide\n---\n").unwrap();
        let mut app = App::new(storage).unwrap();
        app.editor.editing_id = Some("alpha.md".into());
        app.editor.body = EditorDocument::from_text("See ");
        app.editor
            .body
            .move_cursor(ratatui_textarea::CursorMove::End);
        let mut focus = EditFocus::Body;

        // Open link picker via Ctrl+k
        handle_edit_keys(
            &mut app,
            KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL),
            &mut focus,
        );
        assert!(app.editor.link_picker.is_some());
        assert_eq!(app.editor.link_picker.as_ref().unwrap().results.len(), 1);

        // Confirm selection with Enter
        handle_edit_keys(
            &mut app,
            KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
            &mut focus,
        );
        assert!(app.editor.link_picker.is_none());
        assert_eq!(&*app.editor.body.snapshot(), "See [[Beta Guide]]");
    }
}
