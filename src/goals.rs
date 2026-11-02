use crate::app_theme::AppThemeColors;
use crate::config::GoalsConfig;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Padding, Paragraph},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;

/// A qualified note identity scoped to a vault.
#[derive(Debug, Clone, Serialize, Deserialize, Eq, PartialEq, Ord, PartialOrd)]
pub struct TrackedNote {
    pub vault: String,
    pub note_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DailyProgress {
    pub date: String, // "YYYY-MM-DD"
    pub words_written: usize,
    pub notes_modified: BTreeSet<TrackedNote>,
}

impl DailyProgress {
    #[must_use]
    pub fn for_date(&self, date: &str) -> Self {
        if self.date == date {
            self.clone()
        } else {
            Self {
                date: date.to_owned(),
                ..Self::default()
            }
        }
    }
}

/// Merge only a successful note body's change; publication and feature gating belong to callers.
pub(crate) fn record_saved_note(
    state_path: &Path,
    vault: &Path,
    id: &str,
    before: Option<&str>,
    after: &str,
) -> anyhow::Result<Option<DailyProgress>> {
    if !Path::new(id)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| matches!(ext, "md" | "txt"))
    {
        return Ok(None);
    }
    let before = before.map(|source| crate::frontmatter::parse(source).1);
    let body = crate::frontmatter::parse(after).1;
    if before == Some(body) {
        return Ok(None);
    }
    let added = count_words(body).saturating_sub(count_words(before.unwrap_or("")));
    let today = chrono::Local::now().date_naive().to_string();
    let vault = crate::local_state::vault_identity_path(vault)?
        .to_string_lossy()
        .into_owned();
    let saved = crate::local_state::LocalState::update_strict(state_path, |state| {
        state.goals = state.goals.for_date(&today);
        state.goals.words_written = state.goals.words_written.saturating_add(added);
        state.goals.notes_modified.insert(TrackedNote {
            vault,
            note_id: id.to_owned(),
        });
        Ok(())
    })?;
    Ok(Some(saved.goals))
}

pub fn count_words(text: &str) -> usize {
    text.split_whitespace().count()
}

fn make_progress_bar(
    current: usize,
    target: usize,
    width: usize,
    theme: &AppThemeColors,
) -> Line<'static> {
    if target == 0 {
        return Line::from(vec![Span::styled(
            "Disabled",
            Style::default().fg(theme.muted),
        )]);
    }

    let pct = {
        let p = (current as u128 * 100) / target as u128;
        p.min(100)
    };

    let inner_width = width.saturating_sub(4);
    let bar_width = inner_width.saturating_sub(5); // space + 3-char pct + '%'

    let mut spans = Vec::new();

    if bar_width > 0 {
        if current >= target {
            let completed_color = theme.accent;
            let label = "COMPLETED";
            if bar_width >= label.len() {
                let pad_total = bar_width - label.len();
                let pad_left = pad_total / 2;
                let pad_right = pad_total - pad_left;

                if pad_left > 0 {
                    spans.push(Span::styled(
                        "█".repeat(pad_left),
                        Style::default().fg(completed_color),
                    ));
                }
                spans.push(Span::styled(
                    label,
                    Style::default()
                        .bg(completed_color)
                        .fg(theme.bg.unwrap_or(Color::Black))
                        .add_modifier(Modifier::BOLD),
                ));
                if pad_right > 0 {
                    spans.push(Span::styled(
                        "█".repeat(pad_right),
                        Style::default().fg(completed_color),
                    ));
                }
            } else {
                spans.push(Span::styled(
                    label[..bar_width].to_string(),
                    Style::default()
                        .bg(completed_color)
                        .fg(theme.bg.unwrap_or(Color::Black))
                        .add_modifier(Modifier::BOLD),
                ));
            }
        } else {
            let filled_chars = {
                let f = (current as u128 * bar_width as u128) / target as u128;
                f.min(bar_width as u128) as usize
            };
            let empty_chars = bar_width.saturating_sub(filled_chars);

            if filled_chars > 0 {
                spans.push(Span::styled(
                    "█".repeat(filled_chars),
                    Style::default().fg(theme.success),
                ));
            }
            if empty_chars > 0 {
                spans.push(Span::styled(
                    "░".repeat(empty_chars),
                    Style::default().fg(theme.muted),
                ));
            }
        }
    }

    spans.push(Span::styled(
        format!(" {:>3}%", pct),
        Style::default().fg(theme.text),
    ));

    Line::from(spans)
}

pub fn draw_goals_progress(
    frame: &mut Frame,
    rect: Rect,
    theme: &AppThemeColors,
    progress: &DailyProgress,
    config: &GoalsConfig,
    bottom_border: bool,
    strip_rect: Rect,
) {
    if rect.height < 7 || rect.width < 7 {
        return;
    }

    let mut lines = Vec::with_capacity(7);

    // Row 0: Title "Daily Goals"
    lines.push(Line::from(vec![Span::styled(
        "Daily Goals",
        Style::default()
            .fg(theme.heading)
            .add_modifier(Modifier::BOLD),
    )]));

    // Row 1: Blank line
    lines.push(Line::from(""));

    // Row 2: Words progress label
    let words_label = if config.word_goal == 0 {
        format!("Words: {}", progress.words_written)
    } else {
        format!("Words: {} / {}", progress.words_written, config.word_goal)
    };
    lines.push(Line::from(vec![Span::styled(
        words_label,
        Style::default().fg(theme.text),
    )]));

    // Row 3: Progress bar for words
    lines.push(make_progress_bar(
        progress.words_written,
        config.word_goal,
        rect.width as usize,
        theme,
    ));

    // Row 4: Blank line
    lines.push(Line::from(""));

    // Row 5: Notes progress label
    let notes_label = if config.note_goal == 0 {
        format!("Notes: {}", progress.notes_modified.len())
    } else {
        format!(
            "Notes: {} / {}",
            progress.notes_modified.len(),
            config.note_goal
        )
    };
    lines.push(Line::from(vec![Span::styled(
        notes_label,
        Style::default().fg(theme.text),
    )]));

    // Row 6: Progress bar for notes
    lines.push(make_progress_bar(
        progress.notes_modified.len(),
        config.note_goal,
        rect.width as usize,
        theme,
    ));

    // Border at the interface edge spans the full strip width so that a single
    // centered section still gets a full-width border.
    // Content area = section rect clipped to the border's inner area.
    let content_area = crate::ui::widget_strip_area(frame, rect, strip_rect, bottom_border, theme);
    let pad_top = content_area.height.saturating_sub(lines.len() as u16) / 2;
    let inner_block = Block::default()
        .style(theme.bg_style())
        .padding(Padding::new(0, 0, pad_top, 0));
    let paragraph = Paragraph::new(lines)
        .style(theme.bg_style())
        .block(inner_block);
    frame.render_widget(paragraph, content_area);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_bars_accept_large_automation_targets_and_totals() {
        let theme = AppThemeColors::default();
        for current in [usize::MAX, usize::MAX / 2] {
            let bar = make_progress_bar(current, usize::MAX, 20, &theme);
            assert_eq!(
                bar.spans.last().unwrap().content.trim(),
                if current == usize::MAX { "100%" } else { "49%" }
            );
        }
    }

    #[test]
    fn saved_note_accounting_merges_deltas_and_preserves_unrelated_state() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("state.json");
        let first_vault = root.path().join("first");
        let second_vault = root.path().join("second");
        std::fs::create_dir(&first_vault).unwrap();
        std::fs::create_dir(&second_vault).unwrap();
        crate::local_state::LocalState::update_strict(&path, |state| {
            state.command_usage.insert(
                "note.new".into(),
                crate::local_state::CommandUsage {
                    count: 7,
                    last_used: 1,
                },
            );
            state.goals.date = "2000-01-01".into();
            state.goals.words_written = 100;
            Ok(())
        })
        .unwrap();
        let first = record_saved_note(
            &path,
            &first_vault,
            "a.md",
            None,
            "---\ntitle: Metadata words excluded\n---\none two",
        )
        .unwrap()
        .unwrap();
        assert_eq!(first.words_written, 2);
        record_saved_note(&path, &second_vault, "a.md", None, "three").unwrap();
        record_saved_note(&path, &first_vault, "a.md", Some("one two"), "one").unwrap();
        let saved = record_saved_note(&path, &first_vault, "a.md", Some("one"), "one two three")
            .unwrap()
            .unwrap();
        assert_eq!(saved.words_written, 5);
        assert_eq!(saved.notes_modified.len(), 2);
        assert_eq!(
            crate::local_state::LocalState::read_existing(&path)
                .unwrap()
                .command_usage["note.new"]
                .count,
            7
        );
        let before = std::fs::read(&path).unwrap();
        assert!(
            record_saved_note(
                &path,
                &first_vault,
                "a.md",
                Some("same"),
                "---\ntitle: Changed\n---\nsame"
            )
            .unwrap()
            .is_none()
        );
        assert!(
            record_saved_note(&path, &first_vault, "a.base", None, "visual source")
                .unwrap()
                .is_none()
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn saved_note_accounting_retains_corrupt_or_busy_state_without_hanging() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("state.json");
        let missing = root.path().join("missing/state.json");
        assert!(
            record_saved_note(&missing, root.path(), "a.md", Some("same"), "same")
                .unwrap()
                .is_none()
        );
        assert!(!missing.parent().unwrap().exists());
        std::fs::write(&path, b"corrupt").unwrap();
        assert!(record_saved_note(&path, root.path(), "a.md", None, "body").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"corrupt");
        std::fs::remove_file(&path).unwrap();
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path.with_extension("json.lock"))
            .unwrap();
        lock.try_lock().unwrap();
        let error = record_saved_note(&path, root.path(), "a.md", None, "body").unwrap_err();
        assert_eq!(
            crate::operation::error_code(&error),
            crate::operation::ErrorCode::Busy
        );
        assert!(!path.exists());
    }

    #[test]
    fn test_count_words() {
        assert_eq!(count_words(""), 0);
        assert_eq!(count_words("hello"), 1);
        assert_eq!(count_words("hello world"), 2);
        assert_eq!(count_words("  hello   world  "), 2);
        assert_eq!(count_words("one\ntwo\tthree"), 3);
    }
}
