//! Application icons: single-cell font symbols and emoji alternatives.

use crate::config::IconMode;

#[derive(Clone, Copy, Debug)]
pub struct Icon(&'static str, &'static str, &'static str);

impl Icon {
    pub const fn pair(self) -> (&'static str, &'static str) {
        (self.0, self.1)
    }

    pub fn get(self, mode: IconMode) -> &'static str {
        match mode {
            IconMode::Nerd => self.0,
            IconMode::Unicode => self.1,
            IconMode::Emoji => self.2,
            IconMode::None => "",
        }
    }

    pub fn char(self, mode: IconMode) -> char {
        self.get(mode).chars().next().unwrap_or(' ')
    }
}

macro_rules! icons {
    ($($name:ident: $nerd:literal, $unicode:literal, $emoji:literal;)+) => {
        $(pub const $name: Icon = Icon($nerd, $unicode, $emoji);)+

        const ALL: &[(&str, Icon)] = &[$((stringify!($name), $name)),+];
    };
}

// Font Awesome's original BMP set avoids version-sensitive Nerd Font mappings.
// Unicode fallbacks avoid emoji presentation, combining marks and wide glyphs.
icons! {
    FILE: "\u{f15c}", "≡", "📄";
    MARKDOWN: "\u{f02d}", "¶", "📘";
    DOCUMENT: "\u{f0f6}", "▤", "📃";
    WORD: "\u{f1c2}", "W", "📝";
    SPREADSHEET: "\u{f1c3}", "X", "📈";
    PRESENTATION: "\u{f1c4}", "P", "📑";
    LOCK: "\u{f023}", "⊠", "🔒";
    DRAW: "\u{f1fc}", "✎", "🎨";
    CANVAS: "\u{f247}", "◇", "💠";
    BASES: "\u{f0ce}", "▦", "📊";
    PNG: "\u{f1c5}", "▧", "🌄";
    JPEG: "\u{f030}", "▣", "📷";
    GIF: "\u{f008}", "▷", "🎥";
    WEBP: "\u{f03e}", "◎", "🌐";
    AUDIO: "\u{f1c7}", "♪", "🎵";
    VIDEO: "\u{f1c8}", "▶", "📹";
    ARCHIVE: "\u{f1c6}", "⊟", "📦";
    DATA: "\u{f1c0}", "⌸", "💽";
    UNKNOWN: "\u{f128}", "?", "❓";
    FOLDER: "\u{f07b}", "▱", "📁";
    OPEN_FOLDER: "\u{f07c}", "▰", "📂";
    PIN: "\u{f08d}", "♦", "📌";
    TAG: "\u{f02b}", "#", "🔖";
    SUBNOTES: "\u{f0c5}", "⊞", "📚";
    SETTINGS: "\u{f013}", "⚙", "🔧";
    EXPANDED: "\u{f078}", "▾", "🔽";
    COLLAPSED: "\u{f054}", "▸", "🔸";
    PARENT: "\u{f062}", "↑", "🔼";
    ADD: "\u{f067}", "+", "➕";
    SEARCH: "\u{f002}", "⌕", "🔍";
    TODAY: "\u{f133}", "□", "📅";
    CALENDAR: "\u{f073}", "▦", "📆";
    UNTAGGED: "\u{f02b}", "∅", "🔖";
    FILTER: "\u{f0b0}", "∇", "🔎";
    CLOCK: "\u{f017}", "◷", "🕒";
    LIST: "\u{f0ca}", "≡", "📋";
    IMPORT: "\u{f019}", "↓", "📥";
    VIEWS: "\u{f06e}", "◉", "👀";
    INFO: "\u{f05a}", "i", "💡";
    HELP: "\u{f059}", "?", "❔";
    EDIT: "\u{f040}", "✎", "📝";
    GRAPH: "\u{f1e0}", "○", "🔗";
    OUTLINE: "\u{f03a}", "≡", "📑";
    TEMPLATE: "\u{f0c5}", "▤", "📜";
    SELECT: "\u{f245}", "+", "🎯";
    SHAPE: "\u{f096}", "□", "🔷";
    TEXT: "\u{f031}", "T", "🔤";
    ERASE: "\u{f12d}", "×", "🧽";
    TRASH: "\u{f1f8}", "×", "🚮";
    IMAGE: "\u{f03e}", "▧", "🌅";
    OCR: "\u{f065}", "T", "🔠";
    CLIPBOARD: "\u{f0ea}", "▤", "📋";
    CODE: "\u{f121}", "λ", "💻";
    WEB: "\u{f0ac}", "◎", "🌍";
    LINK: "\u{f0c1}", "∞", "🔗";
    PLAY: "\u{f04b}", "▷", "🎬";
    MAIL: "\u{f0e0}", "✉", "📧";
    CHAT: "\u{f075}", "»", "💬";
    THEME: "\u{f042}", "◐", "🌗";
    KEYBOARD: "\u{f11c}", "K", "🎹";
    TERMINAL: "\u{f120}", ">", "💻";
    COLUMNS: "\u{f0db}", "║", "🏢";
    WRAP: "\u{f03b}", "↩", "🔁";
    ZEN: "\u{f186}", "☾", "🌙";
    NUMBER: "\u{f0cb}", "#", "🔢";
    QUIT: "\u{f08b}", "×", "🚪";
    SORT: "\u{f0dc}", "↕", "🔃";
    ICONS: "\u{f031}", "A", "🔣";
    GOAL: "\u{f140}", "⊙", "🎯";
    LAYOUT: "\u{f009}", "⊞", "🔲";
    SCROLL: "\u{f07d}", "↕", "🔃";
    ALIGN: "\u{f036}", "≡", "📐";
    MAP: "\u{f279}", "⊡", "🌎";
    UNLINK: "\u{f127}", "∅", "🔓";
    BACK: "\u{f060}", "←", "👈";
    FORWARD: "\u{f061}", "→", "👉";
    SAVE: "\u{f0c7}", "✓", "💾";
    SUCCESS: "\u{f00c}", "✓", "✅";
    CANCEL: "\u{f00d}", "✗", "❌";
}

/// Resolve built-in action icon pairs through the same catalog as view icons.
pub(crate) fn emoji_for_pair(nerd: &str, unicode: &'static str) -> &'static str {
    ALL.iter()
        .find(|(_, icon)| icon.0 == nerd && icon.1 == unicode)
        .map_or(unicode, |(_, icon)| icon.2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

    #[test]
    fn note_file_icons_are_distinct_and_case_insensitive() {
        let theme = crate::app_theme::AppThemeColors::default();
        for mode in [IconMode::Nerd, IconMode::Unicode, IconMode::Emoji] {
            let mut seen = std::collections::HashSet::new();
            for ext in [
                "md", "txt", "clin", "draw", "canvas", "base", "png", "jpg", "gif", "webp", "doc",
                "xls", "ppt",
            ] {
                let (glyph, label, color) =
                    super::super::note_file_glyph(&format!("note.{ext}"), &theme, mode);
                assert!(seen.insert(glyph), "duplicate file icon: {ext}, {mode:?}");
                assert_eq!(
                    super::super::note_file_glyph(
                        &format!("note.{}", ext.to_ascii_uppercase()),
                        &theme,
                        mode
                    ),
                    (glyph, label, color),
                );
            }
            assert_eq!(
                super::super::note_file_glyph("unknown.bin", &theme, mode).0,
                UNKNOWN.char(mode)
            );
        }
    }

    #[test]
    fn office_file_icons_are_recognized_in_all_icon_modes() {
        let theme = crate::app_theme::AppThemeColors::default();
        for mode in [
            IconMode::Nerd,
            IconMode::Unicode,
            IconMode::Emoji,
            IconMode::None,
        ] {
            for ext in [
                "doc", "docx", "odt", "xls", "xlsx", "ods", "ppt", "pptx", "odp", "odg",
            ] {
                let id = format!("folder/document.{ext}");
                let (glyph, label, color) = super::super::note_file_glyph(&id, &theme, mode);
                assert_eq!(label, ext.to_ascii_uppercase(), "{id}: {mode:?}");
                assert_eq!(
                    super::super::note_file_glyph(&id.to_ascii_uppercase(), &theme, mode),
                    (glyph, label, color),
                );
                if mode == IconMode::None {
                    assert_eq!(glyph, ' ');
                    assert!(super::super::note_file_icon(&id, &theme, mode).is_none());
                } else {
                    assert_ne!(glyph, UNKNOWN.char(mode), "{id}: {mode:?}");
                }
            }
        }
    }

    #[test]
    fn categorical_file_icons_are_recognized_in_all_icon_modes() {
        let theme = crate::app_theme::AppThemeColors::default();
        let cases = [
            ("script.trelby", DOCUMENT, "DOC"),
            ("manual.pdf", DOCUMENT, "DOC"),
            ("book.epub", DOCUMENT, "DOC"),
            ("notes.org", FILE, "TXT"),
            ("app.log", FILE, "TXT"),
            ("table.csv", SPREADSHEET, "TBL"),
            ("deck.key", PRESENTATION, "PPT"),
            ("vector.svg", IMAGE, "IMG"),
            ("track.mp3", AUDIO, "AUD"),
            ("clip.mp4", VIDEO, "VID"),
            ("bundle.zip", ARCHIVE, "ARC"),
            ("main.rs", CODE, "CODE"),
            ("config.json", DATA, "DATA"),
            ("serif.ttf", TEXT, "FONT"),
        ];
        for mode in [
            IconMode::Nerd,
            IconMode::Unicode,
            IconMode::Emoji,
            IconMode::None,
        ] {
            for (name, expected_icon, expected_label) in cases {
                let id = format!("folder/{name}");
                let (glyph, label, color) = super::super::note_file_glyph(&id, &theme, mode);
                assert_eq!(glyph, expected_icon.char(mode), "{id}: {mode:?}");
                assert_eq!(label, expected_label, "{id}: {mode:?}");
                assert_eq!(
                    super::super::note_file_glyph(&id.to_ascii_uppercase(), &theme, mode),
                    (glyph, label, color),
                    "{id}: case insensitive"
                );
                if mode == IconMode::None {
                    assert!(super::super::note_file_icon(&id, &theme, mode).is_none());
                } else {
                    assert_ne!(glyph, UNKNOWN.char(mode), "{id}: {mode:?}");
                }
            }
            for unknown in ["folder/raw.bin", "folder/mystery.xyz", "folder/noext"] {
                let (glyph, label, _) = super::super::note_file_glyph(unknown, &theme, mode);
                assert_eq!(glyph, UNKNOWN.char(mode), "{unknown}: {mode:?}");
                assert_eq!(label, "?", "{unknown}: {mode:?}");
            }
        }
    }

    #[test]
    fn task_widget_file_has_a_special_glyph_and_theme_color() {
        let theme = crate::app_theme::AppThemeColors::default();
        for mode in [
            IconMode::Nerd,
            IconMode::Unicode,
            IconMode::Emoji,
            IconMode::None,
        ] {
            assert_eq!(
                super::super::note_file_glyph("todo.txt", &theme, mode),
                (SUCCESS.char(mode), "TODO", theme.success),
            );
            for id in ["notes.txt", "other-todo.txt", "folder/todo.txt", "TODO.TXT"] {
                assert_eq!(
                    super::super::note_file_glyph(id, &theme, mode),
                    (FILE.char(mode), "TXT", theme.text),
                    "{id}: {mode:?}",
                );
            }
        }
    }

    #[test]
    fn emoji_icons_keep_the_full_glyph_in_char_and_action_paths() {
        for &(name, icon) in ALL {
            let glyph = icon.get(IconMode::Emoji);
            assert_eq!(glyph.chars().count(), 1, "{name}");
            assert_eq!(glyph.width(), 2, "{name}");
            assert_eq!(icon.char(IconMode::Emoji).to_string(), glyph, "{name}");
            assert_eq!(
                super::super::get_icon(icon.0, icon.1, IconMode::Emoji),
                glyph,
                "{name}"
            );
        }
    }

    #[test]
    fn every_icon_is_one_cell_and_respects_icon_mode() {
        for &(name, icon) in ALL {
            for mode in [IconMode::Nerd, IconMode::Unicode] {
                let glyph = icon.get(mode);
                assert_eq!(glyph.chars().count(), 1, "{name}: {mode:?}");
                assert_eq!(glyph.width(), 1, "{name}: {mode:?}");
                assert_eq!(icon.char(mode).width(), Some(1), "{name}: {mode:?}");
                if mode == IconMode::Unicode {
                    assert!(glyph.chars().all(|c| c <= '\u{ffff}'), "{name}");
                }
            }
            assert_eq!(icon.get(IconMode::None), "", "{name}");
            assert_eq!(icon.char(IconMode::None), ' ', "{name}");
        }
    }
}
