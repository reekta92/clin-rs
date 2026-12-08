//! Setup wizard rendering: centered logo, vault selector, options, hint, Done.

use crate::app::App;
use crate::app_theme::AppThemeColors;
use crate::keybinds::ListAction;
use crate::setup::{CLIN_ASCII, LOGO_CURSOR_ASCII, OPTION_ROWS, SetupState};
use crate::ui::{GridTileSpec, grid_dims, grid_tile_rect, render_grid_tile};
use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, List, ListItem, ListState, Padding, Paragraph, Wrap},
};

const COL_HEIGHT: u16 = 20;
/// Vertical column: logo (5), gap, options (8), gap, hint (2), Done (3).
const COL_WIDTH: u16 = 44;
const VALUE_WIDTH: usize = 18;
const PREVIEW_WIDTH: u16 = 50;
const LOGO_WIDTH: u16 = 28;
const LOGO_CURSOR_GAP: u16 = 2;
const LOGO_CURSOR_WIDTH: u16 = 4;
const SETUP_PREVIEW_MD: &str = r#"# Welcome to Clin

A terminal note-taking app with `inline code`, **bold**, and _italics_.

## Features

- Markdown rendering
- Tags and folders
- Coalesced recovery drafts

> Recovery drafts are plaintext with private Unix permissions, not encryption.

```rust
fn main() {
    println!("Hello, Clin!");
}
```

| Key   | Action    |
|-------|-----------|
| j / k | navigate  |
| Enter | open      |
"#;
pub(crate) struct SetupLayout {
    pub logo: Rect,
    pub options: Rect,
    pub hint: Rect,
    pub done: Rect,
    pub preview: Rect,
}

pub(crate) fn setup_layout(area: Rect) -> SetupLayout {
    let total_w = COL_WIDTH + 2 + PREVIEW_WIDTH;
    let actual_w = total_w.min(area.width);

    let col = Rect {
        x: area.x + (area.width.saturating_sub(actual_w)) / 2,
        y: area.y + (area.height.saturating_sub(COL_HEIGHT)) / 2,
        width: actual_w,
        height: COL_HEIGHT.min(area.height),
    };

    let h_chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Length(COL_WIDTH + 2),
            Constraint::Length(col.width.saturating_sub(COL_WIDTH + 2)),
        ])
        .split(col);

    let left_col = h_chunks[0];
    let preview_col = if actual_w >= COL_WIDTH + 2 + PREVIEW_WIDTH {
        h_chunks[1]
    } else {
        Rect::default()
    };

    let v_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(5),
            Constraint::Length(1),
            Constraint::Length(OPTION_ROWS as u16),
            Constraint::Length(1),
            Constraint::Length(2),
            Constraint::Length(3),
        ])
        .split(left_col);

    SetupLayout {
        logo: v_chunks[0],
        options: v_chunks[2],
        hint: v_chunks[4],
        done: v_chunks[5],
        preview: preview_col,
    }
}

/// Content rect for the Features preview block: `preview` minus the block's
/// `Borders::ALL` (2) and `Padding::new(1, 1, 1, 0)` (1 top). Must match the
/// block used by `draw_preview_features`; the mouse handler reuses it for
/// hit-testing.
pub(crate) fn features_preview_inner(area: Rect) -> Rect {
    Rect {
        x: area.x.saturating_add(2),
        y: area.y.saturating_add(2),
        width: area.width.saturating_sub(4),
        height: area.height.saturating_sub(3),
    }
}

fn draw_setup_logo(frame: &mut Frame, area: Rect, style: Style, cursor_visible: bool) {
    let logo_group_width = LOGO_WIDTH + LOGO_CURSOR_GAP + LOGO_CURSOR_WIDTH;
    let group_x = area.x + area.width.saturating_sub(logo_group_width) / 2;
    let logo_area = Rect::new(group_x, area.y, LOGO_WIDTH.min(area.width), area.height);
    frame.render_widget(
        Paragraph::new(CLIN_ASCII)
            .style(style)
            .alignment(Alignment::Left),
        logo_area,
    );

    if cursor_visible && area.width >= logo_group_width {
        let cursor_area = Rect::new(
            group_x + LOGO_WIDTH + LOGO_CURSOR_GAP,
            area.y,
            LOGO_CURSOR_WIDTH,
            area.height,
        );
        frame.render_widget(Paragraph::new(LOGO_CURSOR_ASCII).style(style), cursor_area);
    }
}

pub fn draw_setup_view(frame: &mut Frame, app: &mut App) {
    let theme = &app.app_theme;
    let Some(state) = app.setup_state.as_mut() else {
        return;
    };

    // Full-screen background.
    frame.render_widget(Block::default().style(theme.bg_style()), frame.area());

    let layout = setup_layout(frame.area());

    // The cursor owns a fixed rectangle beside the wordmark, so blinking it
    // never changes the logo's position or the surrounding layout.
    let logo_style = Style::default()
        .fg(theme.accent)
        .add_modifier(Modifier::BOLD);
    draw_setup_logo(
        frame,
        layout.logo,
        logo_style,
        state.logo_cursor_visible_at(std::time::Instant::now()),
    );

    // Option rows.
    let hovered_row = app.mouse_pos.and_then(|(col, row)| {
        if col >= layout.options.x
            && col < layout.options.x + layout.options.width
            && row >= layout.options.y
            && row < layout.options.y + OPTION_ROWS as u16
        {
            Some((row - layout.options.y) as usize)
        } else {
            None
        }
    });
    let mut lines: Vec<Line> = Vec::with_capacity(OPTION_ROWS);
    for row in 0..OPTION_ROWS {
        let active = state.selected == row;
        let is_hovered = !active && Some(row) == hovered_row;
        let disabled = row == 0 && state.vault_cli_override;
        let base = if disabled {
            Style::default().fg(theme.muted)
        } else if active {
            Style::default()
                .fg(theme.highlight_fg)
                .bg(theme.highlight_bg)
                .add_modifier(Modifier::BOLD)
        } else if is_hovered {
            theme.hover_style()
        } else {
            Style::default().fg(theme.text)
        };
        let arrow = if active {
            Style::default()
                .fg(theme.highlight_fg)
                .bg(theme.highlight_bg)
        } else if is_hovered {
            theme.hover_style()
        } else {
            Style::default().fg(theme.muted)
        };
        let label = crate::setup::SetupState::row_label(row);
        let value = state.row_value(row);
        let truncated_value = if value.chars().count() > VALUE_WIDTH {
            let head: String = value.chars().take(VALUE_WIDTH - 2).collect();
            format!("{head}..")
        } else {
            format!("{:^VALUE_WIDTH$}", value)
        };
        // Keep Vault and cycle rows at the same fixed width. Vault reserves
        // both arrow/action columns as whitespace because selecting it opens
        // the directory flow rather than cycling a value.
        let spans = if row == 0 {
            vec![
                Span::styled(format!("{:<10} ", label), base),
                Span::styled("  ", arrow),
                Span::styled(truncated_value, base),
                Span::styled("         ", arrow),
            ]
        } else {
            vec![
                Span::styled(format!("{:<10} ", label), base),
                Span::styled("◂ ", arrow),
                Span::styled(truncated_value, base),
                Span::styled(" ▸", arrow),
                Span::styled("       ", arrow),
            ]
        };
        lines.push(Line::from(spans));
    }

    frame.render_widget(
        Paragraph::new(lines).alignment(Alignment::Center),
        layout.options,
    );

    frame.render_widget(
        Paragraph::new("Remember: press F1 for help or F2 for keybinds.")
            .style(
                Style::default()
                    .fg(theme.muted)
                    .add_modifier(Modifier::ITALIC),
            )
            .alignment(Alignment::Center)
            .wrap(Wrap { trim: true }),
        layout.hint,
    );

    // Done button.
    let done_active = state.is_done_selected();
    let btn_w = 14u16.min(layout.done.width);
    let btn_area = Rect::new(
        layout.done.x + (layout.done.width - btn_w) / 2,
        layout.done.y,
        btn_w,
        layout.done.height,
    );
    let done_hovered = !done_active
        && app
            .mouse_pos
            .is_some_and(|(col, row)| crate::events::contains_cell(btn_area, col, row));
    let done_border_style = if done_active {
        Style::default().fg(theme.accent)
    } else if done_hovered {
        theme.hover_style()
    } else {
        Style::default().fg(theme.muted)
    };
    let done_style = if done_active {
        Style::default().fg(theme.fg).add_modifier(Modifier::BOLD)
    } else if done_hovered {
        theme.hover_style()
    } else {
        Style::default().fg(theme.muted)
    };
    let done_block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .style(done_border_style);
    let done = Paragraph::new(Line::from(Span::styled("  Done  ", done_style)))
        .block(done_block)
        .alignment(Alignment::Center);
    frame.render_widget(done, btn_area);

    if layout.preview.width > 0 && layout.preview.height > 0 {
        draw_setup_preview(
            frame,
            layout.preview,
            state.selected,
            theme,
            app.config.ui.icon_mode,
            &app.keybinds,
            state,
        );
    }

    if let Some(modal) = state.vault_modal.as_mut() {
        let content = crate::ui::draw_popup_frame(
            frame,
            frame.area(),
            "VAULT DIRECTORY",
            crate::ui::PopupSize::Prompt,
            crate::ui::PopupHints::Keybinds(&[
                ("Enter".to_string(), "confirm"),
                ("Esc".to_string(), "cancel"),
            ]),
            theme,
        );
        match modal {
            crate::setup::SetupVaultModal::PathInput { input, notice } => {
                let text = notice
                    .as_deref()
                    .or(state.vault_error.as_deref())
                    .unwrap_or(
                        "Enter an absolute vault path. Existing directories are never modified.",
                    );
                let chunks = Layout::default()
                    .direction(Direction::Vertical)
                    .constraints([Constraint::Length(2), Constraint::Length(1)])
                    .split(content);
                frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: true }), chunks[0]);
                frame.render_widget(&**input, chunks[1]);
            }
            crate::setup::SetupVaultModal::ConfirmNonEmpty { path } => {
                frame.render_widget(
                    Paragraph::new(format!(
                        "Use this non-empty directory as the vault? Existing files will not be modified.\n{}",
                        path.display()
                    ))
                    .wrap(Wrap { trim: true }),
                    content,
                );
            }
        }
    }

    fn draw_setup_preview(
        frame: &mut Frame,
        area: Rect,
        selected: usize,
        theme: &AppThemeColors,
        icon_mode: crate::config::IconMode,
        keybinds: &crate::keybinds::Keybinds,
        state: &mut SetupState,
    ) {
        match selected {
            0 => draw_preview_vault(frame, area, theme, state),
            1 | 2 => draw_preview_markdown(frame, area, theme, icon_mode, state),
            3 => draw_preview_hint_bar(frame, area, theme),
            4 => draw_preview_icons(frame, area, theme, icon_mode),
            5 => draw_preview_layout(frame, area, theme, icon_mode, state),
            6 => draw_preview_features(frame, area, theme, state),
            7 => draw_preview_keybinds(frame, area, theme, keybinds),
            _ => draw_preview_overview(frame, area, theme, state),
        }
    }

    fn draw_preview_layout(
        frame: &mut Frame,
        area: Rect,
        theme: &AppThemeColors,
        icon_mode: crate::config::IconMode,
        state: &SetupState,
    ) {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .title(Span::styled(
                " Layout ",
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ))
            .padding(Padding::new(1, 1, 1, 0));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        if inner.width < 4 || inner.height < 1 {
            return;
        }

        let layout = crate::setup::layout_at(state.notes_layout);
        if matches!(
            layout,
            crate::config::NotesLayout::List | crate::config::NotesLayout::Multi
        ) {
            let (left, right) = crate::ui::browser_columns(inner, &layout);
            let folder = crate::ui::icons::FOLDER.get(icon_mode);
            let note = crate::ui::icons::MARKDOWN.get(icon_mode);
            for (column, names, selected) in [
                (
                    Some(left),
                    vec![
                        format!("{folder} Documents"),
                        format!("{note} Ideas"),
                        format!("{note} Journal"),
                    ],
                    true,
                ),
                (
                    right,
                    vec![format!("{note} Project"), format!("{note} Recipe")],
                    false,
                ),
            ] {
                if let Some(column) = column {
                    let rows = names.into_iter().map(ListItem::new).collect::<Vec<_>>();
                    let mut selection =
                        ratatui::widgets::ListState::default().with_selected(selected.then_some(0));
                    frame.render_stateful_widget(
                        List::new(rows)
                            .block(Block::default().padding(Padding::new(2, 2, 1, 1)))
                            .highlight_style(
                                Style::default()
                                    .fg(theme.highlight_fg)
                                    .bg(theme.highlight_bg),
                            ),
                        column,
                        &mut selection,
                    );
                }
            }
            if let Some(right) = right {
                crate::ui::draw_dim_vline(
                    frame,
                    Rect::new(right.x.saturating_sub(1), right.y, 1, right.height),
                    theme.border,
                );
            }
            return;
        }

        if state.notes_layout == 0 {
            // Grid: exactly the notes-view grid — same tile geometry and the
            // same tile renderer, plus the vault breadcrumb it shows on top.
            let buf = frame.buffer_mut();
            let vault_icon = crate::ui::icons::FOLDER.get(icon_mode);
            buf.set_string(
                inner.x,
                inner.y + 1,
                format!(" {vault_icon} Vault"),
                Style::default()
                    .fg(theme.folder)
                    .add_modifier(Modifier::BOLD),
            );

            let folder = crate::ui::icons::FOLDER.char(icon_mode);
            let (note, _, _) = crate::ui::note_file_glyph("example.md", theme, icon_mode);
            let samples = [
                GridTileSpec {
                    icon_char: folder,
                    text_label: "F",
                    glyph_color: theme.folder,
                    raw_name: "Documents",
                    is_muted: false,
                    has_local_template: false,
                    is_selected: true,
                    in_selection: false,
                    is_hovered: false,
                    has_tags: false,
                    is_pinned: true,
                },
                GridTileSpec {
                    icon_char: note,
                    text_label: "MD",
                    glyph_color: theme.text,
                    raw_name: "Ideas",
                    is_muted: false,
                    has_local_template: false,
                    is_selected: false,
                    in_selection: false,
                    is_hovered: false,
                    has_tags: true,
                    is_pinned: false,
                },
                GridTileSpec {
                    icon_char: note,
                    text_label: "MD",
                    glyph_color: theme.text,
                    raw_name: "TODO",
                    is_muted: false,
                    has_local_template: false,
                    is_selected: false,
                    in_selection: false,
                    is_hovered: false,
                    has_tags: false,
                    is_pinned: false,
                },
                GridTileSpec {
                    icon_char: note,
                    text_label: "MD",
                    glyph_color: theme.text,
                    raw_name: "Recipe",
                    is_muted: false,
                    has_local_template: false,
                    is_selected: false,
                    in_selection: false,
                    is_hovered: false,
                    has_tags: false,
                    is_pinned: false,
                },
                GridTileSpec {
                    icon_char: note,
                    text_label: "MD",
                    glyph_color: theme.text,
                    raw_name: "Journal",
                    is_muted: false,
                    has_local_template: false,
                    is_selected: false,
                    in_selection: false,
                    is_hovered: false,
                    has_tags: false,
                    is_pinned: false,
                },
                GridTileSpec {
                    icon_char: note,
                    text_label: "MD",
                    glyph_color: theme.text,
                    raw_name: "Project",
                    is_muted: false,
                    has_local_template: false,
                    is_selected: false,
                    in_selection: false,
                    is_hovered: false,
                    has_tags: false,
                    is_pinned: false,
                },
            ];

            let (cols, rows) = grid_dims(inner, 3);
            for (i, spec) in samples.iter().copied().enumerate() {
                let (c, r) = (i % cols, i / cols);
                if r >= rows {
                    break;
                }
                render_grid_tile(buf, grid_tile_rect(inner, c, r, 3), spec, theme, icon_mode);
            }
        } else {
            // Tree: the same List the notes view renders (see
            // `App::format_visual_item`): caret + folder icon with BOLD
            // folder color and an inline-info count, notes indented two
            // spaces with a file icon + title + date/tags, Create new at the
            // bottom, and the cursor row highlighted exactly like the real
            // list widget.
            fn tree_folder(
                theme: &AppThemeColors,
                icon_mode: crate::config::IconMode,
                name: &str,
                count: usize,
            ) -> Line<'static> {
                let text = if icon_mode == crate::config::IconMode::None {
                    format!("{name} ({count})")
                } else {
                    let caret = crate::ui::icons::EXPANDED.get(icon_mode);
                    let glyph = crate::ui::icons::FOLDER.get(icon_mode);
                    format!("{caret} {glyph} {name} ({count})")
                };
                Line::from(Span::styled(
                    text,
                    Style::default()
                        .fg(theme.folder)
                        .add_modifier(Modifier::BOLD),
                ))
            }

            fn tree_note(
                theme: &AppThemeColors,
                icon_mode: crate::config::IconMode,
                title: &str,
                tag: Option<&str>,
            ) -> Line<'static> {
                let mut spans = vec![Span::raw("  ")]; // depth-0 note indent
                spans.extend(crate::ui::note_file_icon(title, theme, icon_mode));
                if tag.is_some() && icon_mode == crate::config::IconMode::None {
                    spans.push(Span::styled("t ", Style::default().fg(theme.tag)));
                }
                spans.push(Span::raw(title.to_string()));
                if let Some(tag) = tag {
                    spans.push(Span::raw(" "));
                    spans.push(Span::styled(
                        format!("[{tag}]"),
                        Style::default().fg(theme.tag),
                    ));
                }
                spans.push(Span::raw(" "));
                spans.push(Span::styled(
                    "(2026-09-27)",
                    Style::default().fg(theme.muted),
                ));
                Line::from(spans)
            }

            fn tree_create(
                theme: &AppThemeColors,
                icon_mode: crate::config::IconMode,
            ) -> Line<'static> {
                let icon = crate::ui::icons::ADD.get(icon_mode);
                let text = if icon.is_empty() {
                    "Create new...".to_string()
                } else {
                    format!(" {icon} Create new...")
                };
                Line::from(Span::styled(text, Style::default().fg(theme.success)))
            }

            let mut items = vec![
                ListItem::new(tree_folder(theme, icon_mode, "Documents", 3)),
                ListItem::new(tree_note(theme, icon_mode, "Meeting notes.md", None)),
                ListItem::new(tree_note(theme, icon_mode, "Ideas.md", Some("ideas"))),
                ListItem::new(tree_note(theme, icon_mode, "TODO.md", None)),
                ListItem::new(tree_folder(theme, icon_mode, "Personal", 2)),
                ListItem::new(tree_note(theme, icon_mode, "Recipe.md", None)),
                ListItem::new(tree_note(theme, icon_mode, "Journal.md", None)),
                ListItem::new(tree_create(theme, icon_mode)),
            ];
            // Cursor on the first row, styled like the real list's cursor.
            let cursor_style = Style::default()
                .fg(theme.highlight_fg)
                .bg(theme.highlight_bg)
                .add_modifier(Modifier::BOLD);
            items[0] = items[0].clone().style(cursor_style);

            let mut rel_state = ListState::default();
            rel_state.select(Some(0));
            let list = List::new(items)
                .block(
                    Block::default()
                        .style(theme.bg_style())
                        .borders(Borders::NONE)
                        .padding(Padding::new(2, 2, 1, 1)),
                )
                .highlight_style(
                    Style::default()
                        .fg(theme.highlight_fg)
                        .add_modifier(Modifier::BOLD),
                );
            frame.render_stateful_widget(list, inner, &mut rel_state);
        }
    }

    fn draw_preview_features(
        frame: &mut Frame,
        area: Rect,
        theme: &AppThemeColors,
        state: &SetupState,
    ) {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .title(Span::styled(
                " Features ",
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ))
            .padding(Padding::new(1, 1, 1, 0));
        frame.render_widget(block, area);
        let inner = features_preview_inner(area);
        if inner.width < 2 || inner.height < 1 {
            return;
        }

        let is_custom = state.feature_preset == 3;
        let preset = match state.feature_preset {
            1 => crate::setup::FeaturePreset::Expanded,
            2 => crate::setup::FeaturePreset::Minimal,
            _ => crate::setup::FeaturePreset::Default,
        };
        let cfg = if is_custom {
            state.custom_features.clone()
        } else {
            crate::setup::features_for_preset(preset)
        };

        let mut lines: Vec<Line> = Vec::new();
        if !is_custom {
            let desc = match state.feature_preset {
                1 => "Most features, no graph/canvas/draw",
                2 => "Core features only",
                _ => "All features enabled",
            };
            lines.push(Line::from(Span::styled(
                desc,
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            )));
        }

        let visible = crate::setup::feature_visible_rows(inner.height);
        let start = if is_custom { state.feature_scroll } else { 0 };
        let end = if is_custom {
            (start + visible).min(crate::setup::FEATURE_NAMES.len())
        } else {
            crate::setup::FEATURE_NAMES.len()
        };
        for i in start..end {
            let enabled = crate::setup::get_feature(&cfg, i).is_some_and(|s| s.is_enabled());
            let mark = if enabled { "✓" } else { "✗" };
            let mark_fg = if enabled { theme.accent } else { theme.muted };
            let highlight = is_custom && i == state.feature_cursor;
            let name_style = if highlight {
                Style::default()
                    .fg(theme.highlight_fg)
                    .bg(theme.highlight_bg)
            } else {
                Style::default().fg(theme.text)
            };
            let mark_bg = if highlight {
                theme.highlight_bg
            } else {
                Color::Reset
            };
            lines.push(Line::from(vec![
                Span::styled(
                    format!(" {mark} "),
                    Style::default().fg(mark_fg).bg(mark_bg),
                ),
                Span::styled(crate::setup::FEATURE_NAMES[i], name_style),
            ]));
        }

        if is_custom {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "↑/↓ select feature, Enter toggles, ←/→ change preset",
                Style::default()
                    .fg(theme.muted)
                    .add_modifier(Modifier::ITALIC),
            )));
        }

        frame.render_widget(Paragraph::new(lines), inner);
    }

    fn draw_preview_markdown(
        frame: &mut Frame,
        area: Rect,
        theme: &AppThemeColors,
        icon_mode: crate::config::IconMode,
        state: &mut SetupState,
    ) {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .title(Span::styled(
                " Preview ",
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ))
            .padding(Padding::new(1, 1, 1, 0));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        if inner.width < 2 || inner.height < 1 {
            return;
        }

        let cols = inner.width;
        let md_theme = crate::markdown::MarkdownTheme::from_app_theme(theme);
        let opts = crate::markdown::MdRenderOpts {
            syntax_hl: true,
            wrap: true,
            render_mermaid: true,
            render_bases: false,
            icon_mode,
            code_theme: crate::markdown::default_code_theme().to_string(),
            code_line_numbers: true,
            wrap_indicator: false,
            link_url_max: 80,
            is_todo_txt: false,
            image_preview_rows: crate::config::ImageConfig::default().preview_rows as usize,
        };

        let next_key = crate::setup::SetupPreviewKey {
            cols,
            theme: md_theme,
            opts: opts.clone(),
        };

        let mut should_render = false;
        if state.preview_key.is_none() {
            should_render = true;
        } else if let Some(ref cur) = state.preview_key {
            if cur.theme != next_key.theme || cur.opts != next_key.opts {
                should_render = true;
                state.pending_preview_resize = None;
            } else if cur.cols != next_key.cols {
                let now = std::time::Instant::now();
                if let Some((pending_w, _)) = state.pending_preview_resize {
                    if pending_w != next_key.cols {
                        state.pending_preview_resize = Some((next_key.cols, now));
                    }
                } else {
                    state.pending_preview_resize = Some((next_key.cols, now));
                }
            }
        }

        if let Some((_, inst)) = state.pending_preview_resize
            && inst.elapsed() >= std::time::Duration::from_millis(50)
        {
            should_render = true;
            state.pending_preview_resize = None;
        }

        if should_render {
            let viewport = crate::markdown::RenderViewport {
                start: 0,
                height: inner.height as usize,
            };
            state
                .preview_renderer
                .render_with(SETUP_PREVIEW_MD, cols, theme, &opts, viewport);
            state.preview_key = Some(next_key);
        }

        if let Some(doc) = state.preview_renderer.document() {
            let widget = crate::markdown::MarkdownWidget::new(doc, 0..inner.height as usize);
            frame.render_widget(widget, inner);
        } else {
            let loading = Paragraph::new("Loading...").alignment(Alignment::Center);
            frame.render_widget(loading, inner);
        }
    }

    fn draw_preview_hint_bar(frame: &mut Frame, area: Rect, theme: &AppThemeColors) {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .title(Span::styled(
                " Preview ",
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ))
            .padding(Padding::new(1, 1, 1, 0));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        if inner.width < 2 || inner.height < 2 {
            return;
        }

        // Header bar example — adapts to theme.hint_bar_style (powerline separators).
        let header_area = Rect::new(inner.x, inner.y, inner.width, 1);
        let left_segs = vec![crate::statusline::Segment::Text("Notes".to_string())];
        let left_line = crate::statusline::line_from_segments(&left_segs, theme, true, false);
        let right_segs = vec![
            crate::statusline::Segment::Text("3 pinned".to_string()),
            crate::statusline::Segment::Text("5 notes".to_string()),
        ];
        let right_line = crate::statusline::line_from_segments(&right_segs, theme, true, true);
        crate::ui::draw_view_title_bar(
            frame,
            header_area,
            theme,
            left_line,
            Some(right_line),
            None,
            0,
        );

        // Footer hint bar example — adapts to theme.hint_bar_style via format_keybind_hints.
        let sample_hints: Vec<(String, &'static str)> = vec![
            ("j/k".to_string(), "navigate"),
            ("Enter".to_string(), "select"),
            ("q".to_string(), "quit"),
        ];
        let hint_line = crate::ui::format_keybind_hints(theme, &sample_hints);
        let footer_area = Rect::new(inner.x, inner.bottom().saturating_sub(1), inner.width, 1);
        frame.render_widget(
            Paragraph::new(hint_line).style(theme.hint_line_bg_style()),
            footer_area,
        );
    }

    fn draw_preview_icons(
        frame: &mut Frame,
        area: Rect,
        theme: &AppThemeColors,
        icon_mode: crate::config::IconMode,
    ) {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .title(Span::styled(
                " Icon Preview ",
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ))
            .padding(Padding::new(1, 1, 1, 0));
        let pairs: [(crate::ui::icons::Icon, &'static str, Color); 4] = [
            (crate::ui::icons::FOLDER, "Folder", theme.folder),
            (crate::ui::icons::FILE, "Note", theme.text),
            (crate::ui::icons::PIN, "Pinned", theme.heading),
            (crate::ui::icons::TAG, "Tagged", theme.tag),
        ];
        let lines: Vec<Line> = pairs
            .iter()
            .map(|(icon, label, color)| {
                let icon = icon.get(icon_mode);
                Line::from(vec![
                    Span::styled(format!("  {}  ", icon), Style::default().fg(*color)),
                    Span::styled(*label, Style::default().fg(theme.text)),
                ])
            })
            .collect();
        frame.render_widget(Paragraph::new(lines).block(block), area);
    }

    fn draw_preview_keybinds(
        frame: &mut Frame,
        area: Rect,
        theme: &AppThemeColors,
        keybinds: &crate::keybinds::Keybinds,
    ) {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .title(Span::styled(
                " Navigation Keys ",
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ))
            .padding(Padding::new(1, 1, 1, 0));
        let kb_items = [
            (keybinds.display_list(ListAction::MoveUp), "move up"),
            (keybinds.display_list(ListAction::MoveDown), "move down"),
            (keybinds.display_list(ListAction::Open), "open"),
            (keybinds.display_list(ListAction::Search), "search"),
            (keybinds.display_list(ListAction::CreateNote), "new note"),
        ];
        let lines: Vec<Line> = kb_items
            .iter()
            .map(|(key, label)| {
                Line::from(vec![
                    Span::styled(format!("  {}  ", key), Style::default().fg(theme.accent)),
                    Span::styled(*label, Style::default().fg(theme.text)),
                ])
            })
            .collect();
        frame.render_widget(Paragraph::new(lines).block(block), area);
    }

    fn draw_preview_vault(
        frame: &mut Frame,
        area: Rect,
        theme: &AppThemeColors,
        state: &SetupState,
    ) {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .title(Span::styled(
                " Vault ",
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ))
            .padding(Padding::new(1, 1, 1, 0));
        let default_path = crate::config::ClinConfig::default_storage_path()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|error| format!("Unavailable: {error}"));
        let active_label = if state.vault_cli_override {
            "Active path (CLI override)"
        } else {
            "Active path"
        };
        let mut lines = vec![
            Line::from(Span::styled(
                "Vault controls where notes and .clin metadata are stored.",
                Style::default().fg(theme.text),
            )),
            Line::from(""),
            Line::from(vec![
                Span::styled(
                    format!("{active_label:<24}"),
                    Style::default().fg(theme.heading),
                ),
                Span::styled(
                    state.initial_vault_path.display().to_string(),
                    Style::default().fg(theme.accent),
                ),
            ]),
            Line::from(vec![
                Span::styled(
                    "Selected path           ",
                    Style::default().fg(theme.heading),
                ),
                Span::styled(
                    state.vault_path.display().to_string(),
                    Style::default().fg(theme.accent),
                ),
            ]),
            Line::from(vec![
                Span::styled(
                    "Default path            ",
                    Style::default().fg(theme.heading),
                ),
                Span::styled(default_path, Style::default().fg(theme.muted)),
            ]),
        ];
        if state.vault_cli_override {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "CLI override is active; setup cannot change this path.",
                Style::default().fg(theme.muted),
            )));
        }
        frame.render_widget(
            Paragraph::new(lines).block(block).wrap(Wrap { trim: true }),
            area,
        );
    }

    fn draw_preview_overview(
        frame: &mut Frame,
        area: Rect,
        theme: &AppThemeColors,
        state: &SetupState,
    ) {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .title(Span::styled(
                " Summary ",
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ))
            .padding(Padding::new(1, 1, 1, 0));

        let mut lines: Vec<Line> = Vec::with_capacity(OPTION_ROWS + 3);
        lines.push(Line::from(""));

        for row in 0..OPTION_ROWS {
            let label = SetupState::row_label(row);
            let value = state.row_value(row);
            lines.push(Line::from(vec![
                Span::styled(
                    format!("{:<12}", label),
                    Style::default()
                        .fg(theme.heading)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(value, Style::default().fg(theme.accent)),
            ]));
        }

        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "Press Enter to confirm.",
            Style::default().fg(theme.muted),
        )));

        frame.render_widget(Paragraph::new(lines).block(block), area);
    }

    // Esc → confirm overlay.
    if state.confirm_exit {
        draw_setup_confirm(frame, frame.area(), theme, app.mouse_pos);
    }
}

pub(crate) fn setup_confirm_buttons(area: Rect) -> [Rect; 3] {
    let popup = crate::ui::centered_rect(crate::ui::PopupSize::Confirm, area);
    let inner = Block::bordered().inner(popup);
    let rows = Layout::vertical([
        Constraint::Length(2),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(0),
    ])
    .margin(1)
    .split(inner);
    [rows[1], rows[2], rows[3]]
}

fn draw_setup_confirm(
    frame: &mut Frame,
    area: Rect,
    theme: &AppThemeColors,
    mouse: Option<(u16, u16)>,
) {
    let inner = crate::ui::draw_confirm_popup_frame(
        frame,
        area,
        "Exit setup?",
        crate::ui::PopupSize::Confirm,
        false,
        None,
        theme,
    );
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .margin(1)
        .constraints([
            Constraint::Length(2),
            Constraint::Length(2),
            Constraint::Min(1),
        ])
        .split(inner);
    let msg = Paragraph::new("Save choices and exit, or discard?").alignment(Alignment::Center);
    frame.render_widget(msg, chunks[0]);
    for (rect, label, color) in setup_confirm_buttons(area)
        .into_iter()
        .zip([
            ("Save & exit (y/Enter)", theme.success),
            ("Discard changes (q)", theme.destructive),
            ("Back (n/Esc)", theme.text),
        ])
        .map(|(rect, (label, color))| (rect, label, color))
    {
        let mut style = Style::default().fg(color);
        if mouse.is_some_and(|(x, y)| rect.contains((x, y).into())) {
            style = style.patch(theme.hover_style());
        }
        frame.render_widget(
            Paragraph::new(label)
                .style(style)
                .alignment(Alignment::Center),
            rect,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};

    fn render_logo(cursor_visible: bool) -> ratatui::buffer::Buffer {
        let mut terminal = Terminal::new(TestBackend::new(COL_WIDTH, 5)).unwrap();
        terminal
            .draw(|frame| {
                draw_setup_logo(frame, frame.area(), Style::default(), cursor_visible);
            })
            .unwrap();
        terminal.backend().buffer().clone()
    }

    #[test]
    fn full_height_cursor_blinks_without_moving_logo() {
        let visible = render_logo(true);
        let hidden = render_logo(false);
        let group_x = (COL_WIDTH - (LOGO_WIDTH + LOGO_CURSOR_GAP + LOGO_CURSOR_WIDTH)) / 2;
        let cursor_x = group_x + LOGO_WIDTH + LOGO_CURSOR_GAP;

        for y in 0..5 {
            for x in group_x..group_x + LOGO_WIDTH {
                assert_eq!(
                    visible.cell((x, y)).unwrap().symbol(),
                    hidden.cell((x, y)).unwrap().symbol(),
                );
            }
            for x in cursor_x..cursor_x + LOGO_CURSOR_WIDTH {
                assert_eq!(visible.cell((x, y)).unwrap().symbol(), "█");
                assert_eq!(hidden.cell((x, y)).unwrap().symbol(), " ");
            }
        }
    }

    #[test]
    fn short_top_row_keeps_l_and_i_aligned() {
        let logo = render_logo(true);
        let group_x = (COL_WIDTH - (LOGO_WIDTH + LOGO_CURSOR_GAP + LOGO_CURSOR_WIDTH)) / 2;

        for (y, line) in CLIN_ASCII.lines().enumerate() {
            for (x, glyph) in line.chars().enumerate() {
                assert_eq!(
                    logo.cell((group_x + x as u16, y as u16)).unwrap().symbol(),
                    glyph.to_string(),
                    "logo glyph at row {y}, column {x} shifted",
                );
            }
        }
    }

    #[test]
    fn setup_view_renders_new_rows() {
        let _lock = crate::config::ConfigTestGuard::lock();
        let temp = tempfile::tempdir().unwrap();
        let (data_dir, config_dir, notes_dir, templates_dir) = (
            temp.path().join("data"),
            temp.path().join("config"),
            temp.path().join("notes"),
            temp.path().join("templates"),
        );
        for d in [&data_dir, &config_dir, &notes_dir, &templates_dir] {
            std::fs::create_dir_all(d).unwrap();
        }
        let storage = crate::storage::Storage {
            data_dir,
            config_dir,
            notes_dir,
            templates_dir,
            skip_dir_patterns: Vec::new(),
            frontmatter_policy: crate::frontmatter::WritePolicy::default(),
        };
        let mut app = crate::app::App::new(storage).unwrap();
        app.mode = crate::app::ViewMode::Setup;
        app.setup_state = Some(crate::setup::SetupState::from_config(
            &app.config,
            &crate::app_theme::AppThemeColors::default(),
            std::path::PathBuf::from("/vault"),
            false,
        ));

        fn render(app: &mut crate::app::App) -> String {
            let backend = TestBackend::new(120, 40);
            let mut terminal = Terminal::new(backend).unwrap();
            terminal
                .draw(|frame| crate::ui::draw_ui(frame, app, crate::app::EditFocus::Body))
                .unwrap();
            let buf = terminal.backend().buffer().clone();
            let mut text = String::new();
            for y in 0..buf.area.height {
                for x in 0..buf.area.width {
                    text.push_str(buf.cell((x, y)).unwrap().symbol());
                }
            }
            text
        }

        let text = render(&mut app);
        assert!(text.contains("Layout"));
        assert!(text.contains("Features"));

        let state = app.setup_state.as_mut().unwrap();
        state.selected = 5;
        state.notes_layout = 1;
        let text = render(&mut app);
        // Tree preview: real list items — folder count, note indent + icon,
        // inline-info tag/date, Create-new row.
        assert!(text.contains("Documents (3)"));
        assert!(text.contains("Meeting notes.md"));
        assert!(text.contains("[ideas]"));
        assert!(text.contains("(2026-09-27)"));
        assert!(text.contains("Create new..."));

        // Grid preview: real grid tiles — truncated name, plain tile border.
        let state = app.setup_state.as_mut().unwrap();
        state.notes_layout = 0;
        let text = render(&mut app);
        assert!(text.contains("Documen"));
        assert!(text.contains('┌'));

        let state = app.setup_state.as_mut().unwrap();
        state.selected = 6;
        state.feature_preset = 3;
        let text = render(&mut app);
        assert!(text.contains("Graph View"));
        assert!(text.contains("Enter toggles"));
    }
}
