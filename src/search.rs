//! Shared note query parsing and matching for terminal and headless callers.

use fuzzy_matcher::{FuzzyMatcher, skim::SkimMatcherV2};

#[derive(Clone, Copy, Debug, Default, clap::ValueEnum)]
pub enum MatchMode {
    #[default]
    Literal,
    Fuzzy,
}

pub struct TextMatcher {
    query: String,
    mode: MatchMode,
    fuzzy: SkimMatcherV2,
}

impl TextMatcher {
    pub fn new(query: &str, mode: MatchMode) -> Self {
        Self {
            query: query.to_lowercase(),
            mode,
            fuzzy: SkimMatcherV2::default(),
        }
    }

    pub fn matches(&self, text: &str) -> bool {
        if self.query.is_empty() {
            return true;
        }
        let text = text.to_lowercase();
        match self.mode {
            MatchMode::Literal => text.contains(&self.query),
            MatchMode::Fuzzy => self.fuzzy.fuzzy_match(&text, &self.query).is_some(),
        }
    }

    pub fn matches_subnote(&self, note: &crate::storage::SubNote) -> bool {
        self.matches(&note.title) || self.matches(&note.content)
    }
}

#[derive(Debug, Clone, Default)]
pub struct SearchQuery {
    pub text: String,
    pub folder_filter: Option<String>,
    pub pinned_only: bool,
    pub tag_filter: Option<Vec<String>>,
    pub grep_mode: bool,
    pub grep_text: String,
    pub subnote_text: Option<String>,
}

impl SearchQuery {
    pub fn matches_filters(&self, folder: &str, tags: &[String], pinned: bool) -> bool {
        (!self.pinned_only || pinned)
            && self.folder_filter.as_ref().is_none_or(|filter| {
                if filter.is_empty() {
                    folder.is_empty()
                } else {
                    folder == filter || folder.starts_with(&format!("{filter}/"))
                }
            })
            && self.tag_filter.as_ref().is_none_or(|filter| {
                filter.is_empty() || tags.iter().any(|tag| filter.contains(&tag.to_lowercase()))
            })
    }
}

/// Returns true when `id` names a note hidden from note search by one of the
/// configured `search.exclude` entries.
///
/// Each entry is a vault-relative path. An entry hides the note whose id equals
/// it, and when the entry names a folder it hides every note under that folder.
/// Leading `./` or `/` and trailing `/` are ignored; empty entries match nothing.
pub fn is_excluded_from_search(id: &str, exclude: &[String]) -> bool {
    let id = id.trim_start_matches("./").trim_start_matches('/');
    exclude.iter().any(|entry| {
        let entry = entry
            .trim()
            .trim_start_matches("./")
            .trim_start_matches('/')
            .trim_end_matches('/');
        !entry.is_empty()
            && (id == entry
                || id
                    .strip_prefix(entry)
                    .is_some_and(|rest| rest.starts_with('/')))
    })
}

fn find_filter_tokens(s: &str) -> Vec<(usize, &'static str)> {
    let spaced = [" f:", " g:", " p:", " t:", " sn:"];
    let bare = ["f:", "g:", "p:", "t:", "sn:"];
    let mut tokens: Vec<(usize, &'static str)> = Vec::new();

    let is_escaped = |s: &str, pos: usize, _prefix_len: usize| -> bool {
        pos >= 3 && s.as_bytes().get(pos - 3..pos) == Some(b"\\e\\")
    };

    for &prefix in &spaced {
        let mut start = 0;
        while let Some(pos) = s[start..].find(prefix) {
            let abs_pos = start + pos;
            if !is_escaped(s, abs_pos, prefix.len()) {
                tokens.push((abs_pos, prefix));
            }
            start = abs_pos + prefix.len();
        }
    }

    for &prefix in &bare {
        if s.starts_with(prefix)
            && !tokens.iter().any(|&(p, _)| p == 0)
            && !is_escaped(s, 0, prefix.len())
        {
            tokens.push((0, prefix));
        }
    }
    tokens.sort_by_key(|&(pos, _)| pos);
    tokens
}

fn strip_escape_filter(s: &str) -> String {
    if !s.contains("\\e\\") {
        return s.to_string();
    }
    let filter_chars = ['f', 'g', 'p', 't'];
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().collect::<Vec<_>>().into_iter().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && chars.peek() == Some(&'e') {
            chars.next();
            if chars.peek() == Some(&'\\') {
                chars.next();

                let next = chars.peek().copied();
                let after = {
                    let mut it = chars.clone();
                    it.next();
                    it.next()
                };
                let is_filter = next
                    .zip(after)
                    .is_some_and(|(ch, colon)| filter_chars.contains(&ch) && colon == ':');
                if is_filter {
                    continue;
                }

                out.push('\\');
                out.push('e');
                out.push('\\');
            } else {
                out.push('\\');
                out.push('e');
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub fn parse_search_query(query: &str, tags_enabled: bool, subnotes_enabled: bool) -> SearchQuery {
    let text = query.to_string();
    let mut folder_filter = None;
    let mut pinned_only = false;
    let mut grep_mode = false;
    let mut grep_text = String::new();
    let mut tag_filter = None;
    let mut subnote_text = None;

    let tokens = find_filter_tokens(&text);
    // Disabled features: leave their tokens in the query as literal text.
    let tokens: Vec<(usize, &'static str)> = tokens
        .into_iter()
        .filter(|&(_, prefix)| match prefix {
            " t:" | "t:" => tags_enabled,
            " sn:" | "sn:" => subnotes_enabled,
            _ => true,
        })
        .collect();
    if tokens.is_empty() {
        return SearchQuery {
            text,
            folder_filter,
            pinned_only,
            grep_mode,
            grep_text,
            tag_filter,
            subnote_text,
        };
    }

    let mut ranges: Vec<(usize, usize)> = Vec::with_capacity(tokens.len());

    for i in 0..tokens.len() {
        let (pos, prefix) = tokens[i];
        let val_start = pos + prefix.len();
        let val_end = tokens.get(i + 1).map_or(text.len(), |&(next, _)| next);
        let value = text[val_start..val_end].trim().to_string();
        ranges.push((pos, val_end));

        match prefix {
            " f:" | "f:" => {
                folder_filter = Some(if value.is_empty() {
                    String::new()
                } else {
                    strip_escape_filter(&value)
                });
            }
            " p:" | "p:" => {
                pinned_only = true;
            }
            " g:" | "g:" => {
                grep_mode = true;
                grep_text = strip_escape_filter(&value);
            }
            " t:" | "t:" => {
                let stripped = strip_escape_filter(&value);
                let tags: Vec<String> = stripped
                    .split(',')
                    .map(|s| s.trim().to_lowercase())
                    .filter(|s| !s.is_empty())
                    .collect();
                tag_filter = Some(tags);
            }
            " sn:" | "sn:" => {
                subnote_text = Some(strip_escape_filter(&value));
            }
            _ => {}
        }
    }

    let mut clean = text.clone();
    for (start, end) in ranges.into_iter().rev() {
        clean.replace_range(start..end, "");
    }
    clean = strip_escape_filter(&clean);
    clean = clean.trim().to_string();

    SearchQuery {
        text: clean,
        folder_filter,
        pinned_only,
        grep_mode,
        grep_text,
        tag_filter,
        subnote_text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_after_multibyte_characters_preserve_character_boundaries() {
        let query = parse_search_query("Žė f:work g:ČIA t:RUST, Cli p:", true, true);
        assert_eq!(query.text, "Žė");
        assert_eq!(query.grep_text, "ČIA");
        assert!(query.matches_filters("work/sub", &["Rust".into()], true));
        assert!(!query.matches_filters("workshop", &["Rust".into()], true));
        assert!(!query.matches_filters("work", &["Rust".into()], false));
        assert!(!query.matches_filters("work", &["other".into()], true));
    }

    #[test]
    fn search_exclusions_match_exact_notes_and_folder_subtrees() {
        let exclude = vec![
            "archive".to_string(),
            "/notes/old.md".to_string(),
            "./drafts/".to_string(),
            "  ".to_string(),
        ];
        assert!(is_excluded_from_search("archive", &exclude));
        assert!(is_excluded_from_search("archive/old.md", &exclude));
        assert!(is_excluded_from_search("archive/sub/deep.md", &exclude));
        assert!(is_excluded_from_search("notes/old.md", &exclude));
        assert!(is_excluded_from_search("drafts/today.md", &exclude));
        assert!(is_excluded_from_search("./archive/old.md", &exclude));
        assert!(!is_excluded_from_search("archive-notes.md", &exclude));
        assert!(!is_excluded_from_search("keep.md", &exclude));
        assert!(!is_excluded_from_search("notes/old.md.bak", &exclude));
        assert!(!is_excluded_from_search("archive/old.md", &[]));
    }

    #[test]
    fn literal_and_fuzzy_modes_are_case_insensitive_and_distinct() {
        let literal = TextMatcher::new("ŽĄ", MatchMode::Literal);
        assert!(literal.matches("Žąsis"));
        assert!(!literal.matches("Žalias ąžuolas"));
        let fuzzy = TextMatcher::new("ŽĄ", MatchMode::Fuzzy);
        assert!(fuzzy.matches("Žalias ąžuolas"));
        assert!(TextMatcher::new("", MatchMode::Literal).matches(""));
    }
}
