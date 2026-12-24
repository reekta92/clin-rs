use super::{
    BasesAction, CanvasAction, DrawAction, EditAction, GraphAction, HelpAction, KeyCombo,
    KeyMatcher, Keybinds, KeybindsToml, ListAction, MatchOutcome, OutlineAction, SetupAction,
};
#[cfg(test)]
use crate::keybinds::PresetBindings;
use anyhow::{Context, Result};
use crossterm::event::KeyEvent;
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::path::Path;

// ── Generic keybind-section helpers ─────────────────────────────────────────

fn merge_section<A: std::hash::Hash + std::cmp::Eq + Clone + std::fmt::Debug>(
    into: &mut HashMap<A, Vec<KeyCombo>>,
    from: &BTreeMap<A, Vec<String>>,
    warnings: &mut Vec<String>,
) {
    for (action, strs) in from {
        let mut combos = Vec::with_capacity(strs.len());
        for s in strs {
            match KeyCombo::parse(s) {
                Some(c) => combos.push(c),
                None => warnings.push(format!(
                    "Keybind parse error: skipping invalid combo {:?} for action {:?}",
                    s, action
                )),
            }
        }
        if strs.is_empty() || !combos.is_empty() {
            into.insert(action.clone(), combos);
        }
    }
}
fn section_to_toml<A: std::hash::Hash + std::cmp::Eq + Clone + std::cmp::Ord>(
    from: &HashMap<A, Vec<KeyCombo>>,
) -> BTreeMap<A, Vec<String>> {
    from.iter()
        .map(|(a, c)| {
            (
                a.clone(),
                c.iter().map(KeyCombo::to_config_string).collect::<Vec<_>>(),
            )
        })
        .collect()
}

/// Repair compact sequences emitted by older shipped Helix/Vim preset files.
pub(crate) fn repair_legacy_preset_sequences(
    path: &Path,
    preset: crate::config::KeybindPreset,
) -> Result<bool> {
    let replacements: &[(&str, &str, &str)] = match preset {
        crate::config::KeybindPreset::Helix => &[
            ("jump_to_top", "gg", "g g"),
            ("jump_to_bottom", "ge", "g e"),
        ],
        crate::config::KeybindPreset::Vim => &[
            ("delete", "dd", "d d"),
            ("jump_to_top", "gg", "g g"),
            ("jump_to_bottom", "gG", "g G"),
        ],
        _ => return Ok(false),
    };
    let locked = crate::config::document::ConfigFile::lock(path, true)?;
    let Some(raw) = crate::config::document::read_source(&locked.path)? else {
        return Ok(false);
    };
    let mut doc = raw
        .parse::<toml_edit::DocumentMut>()
        .context("failed to parse keybind preset")?;
    let Some(list) = doc.get_mut("list").and_then(toml_edit::Item::as_table_mut) else {
        return Ok(false);
    };
    let mut changed = false;
    for &(action, old, new) in replacements {
        let Some(values) = list.get_mut(action).and_then(toml_edit::Item::as_array_mut) else {
            continue;
        };
        for value in values.iter_mut() {
            if value.as_str() == Some(old) {
                *value = toml_edit::Value::from(new);
                changed = true;
            }
        }
    }
    if changed {
        locked
            .publish(Some(&raw), &doc.to_string())
            .context("failed to write repaired keybind preset")?;
    }
    Ok(changed)
}

/// Emits the three parallel accessor families (`matches_*`, `*_keys_display`,
/// `display_*`) for one keybind scope from a single template.
/// Add a scope by adding one `keybind_scope!(...)` line below.
macro_rules! keybind_scope {
    ($field:ident, $Action:ty, $matches:ident, $kd:ident, $display:ident) => {
        impl Keybinds {
            pub fn $matches(&self, action: $Action, event: &KeyEvent) -> bool {
                self.$field
                    .get(&action)
                    .is_some_and(|c| c.iter().any(|x| x.matches(event)))
            }
            pub fn $kd(&self, action: $Action) -> String {
                self.$field
                    .get(&action)
                    .map(|c| {
                        c.iter()
                            .map(|k| k.to_display_string())
                            .collect::<Vec<_>>()
                            .join("/")
                    })
                    .unwrap_or_default()
            }
            pub fn $display(&self, action: $Action) -> String {
                self.$field
                    .get(&action)
                    .map(|v| Self::pick_hint_key(v))
                    .unwrap_or_else(|| "?".to_string())
            }
        }
    };
}

macro_rules! keybind_resolve {
    ($field:ident, $Action:ty, $resolve:ident, $counts:literal) => {
        impl Keybinds {
            pub fn $resolve(
                &self,
                m: &mut KeyMatcher,
                event: KeyEvent,
                seq: bool,
                _counts: bool,
            ) -> MatchOutcome<$Action> {
                m.resolve(event, &self.$field, seq, $counts)
            }
        }
    };
}

keybind_resolve!(edit, EditAction, resolve_edit, false);
keybind_resolve!(help, HelpAction, resolve_help, false);
keybind_resolve!(graph, GraphAction, resolve_graph, true);
keybind_resolve!(draw, DrawAction, resolve_draw, true);
keybind_resolve!(canvas, CanvasAction, resolve_canvas, true);
keybind_resolve!(outline, OutlineAction, resolve_outline, true);
keybind_resolve!(setup, SetupAction, resolve_setup, false);
keybind_resolve!(bases, BasesAction, resolve_bases, true);
keybind_scope!(
    bases,
    BasesAction,
    matches_bases,
    bases_keys_display,
    display_bases
);

impl Keybinds {
    pub fn load_layered(
        path: &Path,
        base: Keybinds,
        warnings: &mut Vec<String>,
    ) -> Result<Keybinds> {
        let content = crate::config::document::read_source(path)?.unwrap_or_default();
        Self::parse_layered(&content, base, warnings)
    }

    pub fn parse_layered(
        content: &str,
        base: Keybinds,
        warnings: &mut Vec<String>,
    ) -> Result<Keybinds> {
        let mut keybinds = base;
        let toml: KeybindsToml =
            toml::from_str(content).context("failed to parse keybinds file")?;

        merge_section(&mut keybinds.global, &toml.global, warnings);
        merge_section(&mut keybinds.list, &toml.list, warnings);
        merge_section(&mut keybinds.edit, &toml.edit, warnings);
        merge_section(&mut keybinds.help, &toml.help, warnings);
        merge_section(&mut keybinds.graph, &toml.graph, warnings);
        merge_section(&mut keybinds.draw, &toml.draw, warnings);
        merge_section(&mut keybinds.canvas, &toml.canvas, warnings);
        merge_section(&mut keybinds.outline, &toml.outline, warnings);
        merge_section(&mut keybinds.setup, &toml.setup, warnings);
        merge_section(&mut keybinds.bases, &toml.bases, warnings);
        Ok(keybinds)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let toml = self.to_toml();
        let content = toml::to_string_pretty(&toml).context("failed to serialize keybinds")?;

        let locked = crate::config::document::ConfigFile::lock(path, true)?;
        let before = crate::config::document::read_source(&locked.path)?;
        locked.publish(before.as_deref(), &content)?;
        Ok(())
    }

    pub(crate) fn initialize(&self, path: &Path) -> Result<bool> {
        let locked = crate::config::document::ConfigFile::lock(path, true)?;
        if crate::config::document::read_source(&locked.path)?.is_some() {
            return Ok(false);
        }
        let content = toml::to_string_pretty(&self.to_toml())?;
        locked.publish(None, &content)
    }

    pub fn to_toml(&self) -> KeybindsToml {
        KeybindsToml {
            global: section_to_toml(&self.global),
            list: section_to_toml(&self.list),
            edit: section_to_toml(&self.edit),
            help: section_to_toml(&self.help),
            graph: section_to_toml(&self.graph),
            draw: section_to_toml(&self.draw),
            canvas: section_to_toml(&self.canvas),
            outline: section_to_toml(&self.outline),
            setup: section_to_toml(&self.setup),
            bases: section_to_toml(&self.bases),
        }
    }

    // -- Resolve wrappers (delegate to KeyMatcher::resolve) --
    pub fn resolve_list(
        &self,
        m: &mut KeyMatcher,
        event: KeyEvent,
        seq: bool,
        counts: bool,
    ) -> MatchOutcome<ListAction> {
        let mut filtered = self.list.clone();
        filtered.remove(&ListAction::Confirm);
        filtered.remove(&ListAction::Cancel);
        m.resolve(event, &filtered, seq, counts)
    }

    /// Pick the best key combo to display in hint bars.
    /// Skips arrow keys, function keys, and page-nav keys to prefer
    /// letter keys (j/k) or conventional keys (Enter, Esc, Tab).
    fn pick_hint_key(combos: &[KeyCombo]) -> String {
        for combo in combos {
            let s = combo.to_display_string();
            let skip = matches!(
                s.as_str(),
                "Up" | "Down" | "Left" | "Right" | "Home" | "End" | "PageUp" | "PageDown"
            ) || (s.starts_with('F') && s[1..].parse::<u8>().is_ok());
            if !skip {
                return s;
            }
        }
        // All keys were nav/function keys, use first
        combos
            .first()
            .map(|k| k.to_display_string())
            .unwrap_or_else(|| "?".to_string())
    }
}

keybind_scope!(
    list,
    ListAction,
    matches_list,
    list_keys_display,
    display_list
);
keybind_scope!(
    edit,
    EditAction,
    matches_edit,
    edit_keys_display,
    display_edit
);
keybind_scope!(
    help,
    HelpAction,
    matches_help,
    help_keys_display,
    display_help
);
keybind_scope!(
    graph,
    GraphAction,
    matches_graph,
    graph_keys_display,
    display_graph
);
keybind_scope!(
    draw,
    DrawAction,
    matches_draw,
    draw_keys_display,
    display_draw
);
keybind_scope!(
    canvas,
    CanvasAction,
    matches_canvas,
    canvas_keys_display,
    display_canvas
);
keybind_scope!(
    outline,
    OutlineAction,
    matches_outline,
    outline_keys_display,
    display_outline
);
keybind_scope!(
    setup,
    SetupAction,
    matches_setup,
    setup_keys_display,
    display_setup
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::KeybindPreset;
    use crossterm::event::{KeyCode, KeyModifiers};

    #[test]
    fn test_parse_key_combo_simple() {
        let combo = KeyCombo::parse("q").unwrap();
        assert_eq!(combo.keys.len(), 1);
        assert_eq!(combo.keys[0].code, KeyCode::Char('q'));
        assert_eq!(combo.keys[0].modifiers, KeyModifiers::NONE);
    }

    #[test]
    fn test_parse_key_combo_ctrl() {
        let combo = KeyCombo::parse("Ctrl+q").unwrap();
        assert_eq!(combo.keys.len(), 1);
        assert_eq!(combo.keys[0].code, KeyCode::Char('q'));
        assert_eq!(combo.keys[0].modifiers, KeyModifiers::CONTROL);
    }

    #[test]
    fn test_parse_key_combo_ctrl_shift() {
        let combo = KeyCombo::parse("Ctrl+Shift+z").unwrap();
        assert_eq!(combo.keys.len(), 1);
        assert_eq!(combo.keys[0].code, KeyCode::Char('z'));
        assert_eq!(
            combo.keys[0].modifiers,
            KeyModifiers::CONTROL | KeyModifiers::SHIFT
        );
    }

    #[test]
    fn test_parse_shift_plus_letter_canonicalizes() {
        // lowercase + SHIFT (sole modifier) → uppercase Char + SHIFT,
        // identical to KeyCombo::shift(KeyCode::Char('J')).
        for input in ["Shift+j", "Shift+J", "shift+j", "Shift + j"] {
            let combo = KeyCombo::parse(input).unwrap();
            assert_eq!(combo.keys.len(), 1, "input {input:?}");
            assert_eq!(combo.keys[0].code, KeyCode::Char('J'), "input {input:?}");
            assert_eq!(
                combo.keys[0].modifiers,
                KeyModifiers::SHIFT,
                "input {input:?}"
            );
        }
    }

    #[test]
    fn test_parse_shift_plus_letter_matches_terminal() {
        // crossterm sends Shift+j as Char('J') with NONE or SHIFT; both match.
        let combo = KeyCombo::parse("Shift + j").unwrap();
        assert!(combo.matches(&KeyEvent::new(KeyCode::Char('J'), KeyModifiers::NONE)));
        assert!(combo.matches(&KeyEvent::new(KeyCode::Char('J'), KeyModifiers::SHIFT)));
        // plain 'j' (no shift) MUST NOT trigger the Shift+j binding
        assert!(!combo.matches(&KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE)));
    }

    #[test]
    fn test_parse_spaces_around_plus_non_shift() {
        // Spaces around '+' tolerated for non-SHIFT modifiers too.
        let combo = KeyCombo::parse("Ctrl + q").unwrap();
        assert_eq!(combo.keys[0].code, KeyCode::Char('q'));
        assert_eq!(combo.keys[0].modifiers, KeyModifiers::CONTROL);
    }
    #[test]
    fn test_parse_special_keys() {
        assert_eq!(
            KeyCombo::parse("Enter").unwrap().keys[0].code,
            KeyCode::Enter
        );
        assert_eq!(KeyCombo::parse("Esc").unwrap().keys[0].code, KeyCode::Esc);
        assert_eq!(KeyCombo::parse("F1").unwrap().keys[0].code, KeyCode::F(1));
        assert_eq!(
            KeyCombo::parse("Delete").unwrap().keys[0].code,
            KeyCode::Delete
        );
    }

    #[test]
    fn test_parse_sequence() {
        let combo = KeyCombo::parse("g g").unwrap();
        assert_eq!(combo.keys.len(), 2);
        assert_eq!(combo.keys[0].code, KeyCode::Char('g'));
        assert_eq!(combo.keys[0].modifiers, KeyModifiers::NONE);
        assert_eq!(combo.keys[1].code, KeyCode::Char('g'));
        assert_eq!(combo.keys[1].modifiers, KeyModifiers::NONE);

        let ctrl_combo = KeyCombo::parse("Ctrl+x Ctrl+s").unwrap();
        assert_eq!(ctrl_combo.keys.len(), 2);
        assert_eq!(ctrl_combo.keys[0].code, KeyCode::Char('x'));
        assert!(ctrl_combo.keys[0].modifiers.contains(KeyModifiers::CONTROL));
        assert_eq!(ctrl_combo.keys[1].code, KeyCode::Char('s'));
        assert!(ctrl_combo.keys[1].modifiers.contains(KeyModifiers::CONTROL));

        // single-key backward compat
        let single = KeyCombo::parse("q").unwrap();
        assert_eq!(single.keys.len(), 1);
        assert_eq!(single.keys[0].code, KeyCode::Char('q'));
    }

    #[test]
    fn test_key_combo_matches() {
        let combo = KeyCombo::ctrl(KeyCode::Char('q'));
        let event = KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL);
        assert!(combo.matches(&event));
        let wrong_event = KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE);
        assert!(!combo.matches(&wrong_event));

        // BackTab matching should ignore the SHIFT modifier
        let bt_combo1 = KeyCombo::simple(KeyCode::BackTab);
        let bt_combo2 = KeyCombo::shift(KeyCode::BackTab);
        let bt_event1 = KeyEvent::new(KeyCode::BackTab, KeyModifiers::NONE);
        let bt_event2 = KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT);
        assert!(bt_combo1.matches(&bt_event1));
        assert!(bt_combo1.matches(&bt_event2));
        assert!(bt_combo2.matches(&bt_event1));
        assert!(bt_combo2.matches(&bt_event2));

        // Other modifiers like CONTROL should still distinguish them
        let bt_ctrl_event = KeyEvent::new(KeyCode::BackTab, KeyModifiers::CONTROL);
        assert!(!bt_combo1.matches(&bt_ctrl_event));
    }

    #[test]
    fn test_display_single_and_multi() {
        let single = KeyCombo::simple(KeyCode::Char('q'));
        assert_eq!(single.to_display_string(), "q");

        let ctrl_single = KeyCombo::ctrl(KeyCode::Char('s'));
        assert_eq!(ctrl_single.to_display_string(), "Ctrl+s");

        // Multi-key simple (all ascii letters) joins without separator
        let gg = KeyCombo::parse("g g").unwrap();
        assert_eq!(gg.to_display_string(), "gg");

        // Multi-key with modifier uses space
        let ctrl_seq = KeyCombo::parse("Ctrl+x Ctrl+s").unwrap();
        assert_eq!(ctrl_seq.to_display_string(), "Ctrl+x Ctrl+s");

        // Space key in sequence
        let space_seq = KeyCombo::parse("Space f").unwrap();
        assert_eq!(space_seq.to_display_string(), "Space f");
    }

    #[test]
    fn test_default_keybinds() {
        let keybinds = Keybinds::default();
        assert_ne!(keybinds.list.len(), 0);
        assert_ne!(keybinds.edit.len(), 0);
        assert_ne!(keybinds.help.len(), 0);
        assert_ne!(keybinds.draw.len(), 0);
        assert_ne!(keybinds.canvas.len(), 0);

        assert_ne!(keybinds.outline.len(), 0);

        let toml = keybinds.to_toml();
        assert_ne!(toml.draw.len(), 0);
        assert_ne!(toml.canvas.len(), 0);
        assert_ne!(toml.outline.len(), 0);
        let temp_dir = tempfile::tempdir().unwrap();
        let path = temp_dir.path().join("keybinds.toml");
        keybinds.save(&path).unwrap();
        let loaded_keybinds =
            Keybinds::load_layered(&path, Keybinds::default(), &mut Vec::new()).unwrap();
        assert_eq!(loaded_keybinds.draw, keybinds.draw);
        assert_eq!(loaded_keybinds.canvas, keybinds.canvas);

        assert_eq!(loaded_keybinds.outline, keybinds.outline);
    }

    #[test]
    fn test_preview_paging_keybinds() {
        let keybinds = Keybinds::default();

        // New variants are bound in the default maps.
        assert!(keybinds.list.contains_key(&ListAction::PreviewPageUp));
        assert!(keybinds.list.contains_key(&ListAction::PreviewPageDown));
        assert!(keybinds.edit.contains_key(&EditAction::PreviewPageUp));
        assert!(keybinds.edit.contains_key(&EditAction::PreviewPageDown));

        // Display strings match the documented defaults.
        assert_eq!(
            keybinds.list_keys_display(ListAction::PreviewPageUp),
            "Shift+Up"
        );
        assert_eq!(
            keybinds.list_keys_display(ListAction::PreviewPageDown),
            "Shift+Down"
        );
        assert_eq!(
            keybinds.edit_keys_display(EditAction::PreviewPageUp),
            "PageUp"
        );
        assert_eq!(
            keybinds.edit_keys_display(EditAction::PreviewPageDown),
            "PageDown"
        );

        // Round-trip: serialize to snake_case TOML keys and reload.
        let temp_dir = tempfile::tempdir().unwrap();
        let path = temp_dir.path().join("keybinds.toml");
        keybinds.save(&path).unwrap();

        let toml_text = std::fs::read_to_string(&path).unwrap();
        assert!(toml_text.contains("preview_page_up"));
        assert!(toml_text.contains("preview_page_down"));

        let loaded = Keybinds::load_layered(&path, Keybinds::default(), &mut Vec::new()).unwrap();
        assert_eq!(loaded.list, keybinds.list);
        assert_eq!(loaded.edit, keybinds.edit);
    }

    #[test]
    fn test_matches_list_action() {
        let keybinds = Keybinds::default();
        let event = KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE);
        assert!(keybinds.matches_list(ListAction::Quit, &event));
    }

    #[test]
    fn test_new_action_displays() {
        let keybinds = Keybinds::default();
        assert_eq!(keybinds.draw_keys_display(DrawAction::SelectDrawTool), "d");
        assert_eq!(keybinds.canvas_keys_display(CanvasAction::Quit), "Esc/q");
        assert_eq!(keybinds.canvas_keys_display(CanvasAction::Save), "Ctrl+s");
    }

    #[test]
    fn test_matcher_sequences_disabled() {
        let mut matcher = KeyMatcher::new();
        let mut bindings: HashMap<ListAction, Vec<KeyCombo>> = HashMap::new();
        bindings.insert(ListAction::JumpToTop, vec![KeyCombo::parse("g g").unwrap()]);
        // With sequences disabled, "g" alone should not match JumpToTop
        let event = KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE);
        let result = matcher.resolve(event, &bindings, false, false);
        assert_eq!(result, MatchOutcome::NoMatch);
    }

    #[test]
    fn test_matcher_full_match() {
        let mut matcher = KeyMatcher::new();
        let mut bindings: HashMap<ListAction, Vec<KeyCombo>> = HashMap::new();
        bindings.insert(ListAction::JumpToTop, vec![KeyCombo::parse("g g").unwrap()]);

        // First 'g' should be Pending
        let e1 = KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE);
        let r1 = matcher.resolve(e1, &bindings, true, false);
        assert_eq!(r1, MatchOutcome::Pending);

        // Second 'g' within timeout should match
        let e2 = KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE);
        let r2 = matcher.resolve(e2, &bindings, true, false);
        assert_eq!(r2, MatchOutcome::Matched(ListAction::JumpToTop, None));
    }

    #[test]
    fn test_matcher_timeout() {
        let mut matcher = KeyMatcher {
            pending: Vec::new(),
            last_event_at: None,
            timeout: std::time::Duration::from_millis(1), // very short
            count: None,
        };
        let mut bindings: HashMap<ListAction, Vec<KeyCombo>> = HashMap::new();
        bindings.insert(ListAction::JumpToTop, vec![KeyCombo::parse("g g").unwrap()]);

        // First 'g' -> Pending
        let e1 = KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE);
        let r1 = matcher.resolve(e1, &bindings, true, false);
        assert_eq!(r1, MatchOutcome::Pending);

        // Wait longer than timeout
        std::thread::sleep(std::time::Duration::from_millis(5));

        // Second 'g' after timeout should NOT match (pending cleared)
        let e2 = KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE);
        let r2 = matcher.resolve(e2, &bindings, true, false);
        // Should re-start sequence
        assert_eq!(r2, MatchOutcome::Pending);
    }

    #[test]
    fn test_matcher_single_key_still_works() {
        let mut matcher = KeyMatcher::new();
        let mut bindings: HashMap<ListAction, Vec<KeyCombo>> = HashMap::new();
        bindings.insert(ListAction::Quit, vec![KeyCombo::simple(KeyCode::Char('q'))]);
        bindings.insert(ListAction::JumpToTop, vec![KeyCombo::parse("g g").unwrap()]);

        // 'q' alone should still match Quit (length-1)
        let event = KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE);
        let result = matcher.resolve(event, &bindings, true, false);
        assert_eq!(result, MatchOutcome::Matched(ListAction::Quit, None));
    }

    #[test]
    fn test_matcher_sequence_break() {
        let mut matcher = KeyMatcher::new();
        let mut bindings: HashMap<ListAction, Vec<KeyCombo>> = HashMap::new();
        bindings.insert(ListAction::Quit, vec![KeyCombo::simple(KeyCode::Char('q'))]);
        bindings.insert(ListAction::JumpToTop, vec![KeyCombo::parse("g g").unwrap()]);

        // First event 'g' -> Pending (start of "g g" sequence)
        let e1 = KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE);
        let r1 = matcher.resolve(e1, &bindings, true, false);
        assert_eq!(r1, MatchOutcome::Pending);
        assert_eq!(matcher.pending.len(), 1);

        // Second event 'q' -> should break the sequence and immediately match Quit
        let e2 = KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE);
        let r2 = matcher.resolve(e2, &bindings, true, false);
        assert_eq!(r2, MatchOutcome::Matched(ListAction::Quit, None));
        assert_eq!(matcher.pending.len(), 0);
    }

    #[test]
    fn test_preset_edit_unchanged() {
        let default_edit = &Keybinds::default().edit;
        for preset in &[
            KeybindPreset::Default,
            KeybindPreset::Helix,
            KeybindPreset::Vim,
            KeybindPreset::Emacs,
        ] {
            assert_eq!(
                &preset.base_keybinds().edit,
                default_edit,
                "preset {preset} must not change edit bindings"
            );
        }
    }

    #[test]
    fn test_helix_preset_bindings() {
        let kb = KeybindPreset::Helix.base_keybinds();
        // gg → JumpToTop
        assert!(
            kb.list
                .get(&ListAction::JumpToTop)
                .unwrap()
                .iter()
                .any(|c| c.to_display_string() == "gg")
        );
        // Space Space → OpenCommandPalette
        assert!(
            kb.list
                .get(&ListAction::OpenCommandPalette)
                .unwrap()
                .iter()
                .any(|c| c.to_display_string() == "Space Space")
        );
        // Space t → NewFromTemplate
        assert!(
            kb.list
                .get(&ListAction::NewFromTemplate)
                .unwrap()
                .iter()
                .any(|c| c.to_display_string() == "Space t")
        );
        // k → MoveUp (with arrow fallback)
        assert!(
            kb.list
                .get(&ListAction::MoveUp)
                .unwrap()
                .iter()
                .any(|c| c.to_display_string() == "k")
        );
        assert!(
            kb.list
                .get(&ListAction::MoveUp)
                .unwrap()
                .iter()
                .any(|c| c.to_display_string() == "Up")
        );
    }

    #[test]
    fn test_vim_preset_bindings() {
        let kb = KeybindPreset::Vim.base_keybinds();
        // : q → Quit
        assert!(
            kb.list
                .get(&ListAction::Quit)
                .unwrap()
                .iter()
                .any(|c| c.to_display_string() == ": q")
        );
        // d d → Delete
        assert!(
            kb.list
                .get(&ListAction::Delete)
                .unwrap()
                .iter()
                .any(|c| c.to_display_string() == "dd")
        );
        // gg → JumpToTop
        assert!(
            kb.list
                .get(&ListAction::JumpToTop)
                .unwrap()
                .iter()
                .any(|c| c.to_display_string() == "gg")
        );
        // gG (from "g G") → JumpToBottom
        assert!(
            kb.list
                .get(&ListAction::JumpToBottom)
                .unwrap()
                .iter()
                .any(|c| c.to_display_string() == "gG")
        );
    }

    #[test]
    fn test_emacs_preset_bindings() {
        let kb = KeybindPreset::Emacs.base_keybinds();
        // Ctrl+p → MoveUp
        assert!(
            kb.list
                .get(&ListAction::MoveUp)
                .unwrap()
                .iter()
                .any(|c| c.to_display_string() == "Ctrl+p")
        );
        // Ctrl+h → Help
        assert!(
            kb.list
                .get(&ListAction::Help)
                .unwrap()
                .iter()
                .any(|c| c.to_display_string() == "Ctrl+h")
        );
        // Ctrl+x Ctrl+c → Quit
        assert!(
            kb.list
                .get(&ListAction::Quit)
                .unwrap()
                .iter()
                .any(|c| c.to_display_string() == "Ctrl+x Ctrl+c")
        );
        // Ctrl+d → Delete
        assert!(
            kb.list
                .get(&ListAction::Delete)
                .unwrap()
                .iter()
                .any(|c| c.to_display_string() == "Ctrl+d")
        );
    }

    #[test]
    fn test_enter_key_resolves_to_open_not_confirm() {
        let kb = KeybindPreset::Default.base_keybinds();
        let mut matcher = KeyMatcher::new();
        let enter_event = crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Enter,
            crossterm::event::KeyModifiers::NONE,
        );
        let outcome = kb.resolve_list(&mut matcher, enter_event, false, false);
        assert_eq!(outcome, MatchOutcome::Matched(ListAction::Open, None));

        // Also verify y and n do not resolve to Confirm/Cancel in list view
        let mut matcher_y = KeyMatcher::new();
        let y_event = crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('y'),
            crossterm::event::KeyModifiers::NONE,
        );
        let outcome_y = kb.resolve_list(&mut matcher_y, y_event, false, false);
        assert_eq!(
            outcome_y,
            MatchOutcome::Matched(ListAction::Duplicate, None)
        );
    }

    #[test]
    fn test_canvas_quit_resolves_for_esc_and_q() {
        let kb = Keybinds::default();
        let mut m = crate::keybinds::KeyMatcher::new();

        // Esc is bound to Quit, plus cancel actions (RenameCancel, MenuClose, etc.).
        // HashMap iteration picks non-deterministically — the handler's catch-all
        // checks matches_canvas(Quit) so either route works.
        let esc = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        let res = kb.resolve_canvas(&mut m, esc, false, false);
        assert!(
            matches!(res, MatchOutcome::Matched(_, _)),
            "Esc should resolve to some canvas action, got {:?}",
            res
        );

        // q with sequences disabled
        let q = KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE);
        let res = kb.resolve_canvas(&mut m, q, false, false);
        assert!(
            matches!(res, MatchOutcome::Matched(CanvasAction::Quit, _)),
            "q should resolve to CanvasAction::Quit (seq=false), got {:?}",
            res
        );

        // q with sequences enabled (default)
        let mut m = crate::keybinds::KeyMatcher::new();
        let res = kb.resolve_canvas(&mut m, q, true, false);
        assert!(
            matches!(res, MatchOutcome::Matched(CanvasAction::Quit, _)),
            "q should resolve to CanvasAction::Quit (seq=true), got {:?}",
            res
        );
    }

    #[test]
    fn test_uses_sequences() {
        assert!(KeybindPreset::Default.uses_sequences());
        assert!(KeybindPreset::Helix.uses_sequences());
        assert!(KeybindPreset::Vim.uses_sequences());
        assert!(KeybindPreset::Emacs.uses_sequences());
    }

    #[test]
    fn test_helix_preset_has_ge() {
        let kb = KeybindPreset::Helix.base_keybinds();
        assert!(
            kb.list
                .get(&ListAction::JumpToBottom)
                .unwrap()
                .iter()
                .any(|c| c.to_display_string() == "ge")
        );
    }

    #[test]
    fn test_pending_display() {
        use std::collections::HashMap;
        let mut m = crate::keybinds::KeyMatcher::new();
        let mut b: HashMap<ListAction, Vec<KeyCombo>> = HashMap::new();
        b.insert(ListAction::JumpToTop, vec![KeyCombo::parse("g g").unwrap()]);
        let e = KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE);
        assert_eq!(m.resolve(e, &b, true, false), MatchOutcome::Pending);
        assert_eq!(m.pending_display().as_deref(), Some("g"));
        assert_eq!(
            m.resolve(
                KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE),
                &b,
                true,
                false
            ),
            MatchOutcome::Matched(ListAction::JumpToTop, None)
        );
        assert_eq!(m.pending_display(), None);
    }

    #[test]
    fn test_count_prefix_simple() {
        let mut matcher = KeyMatcher::new();
        let mut bindings: HashMap<ListAction, Vec<KeyCombo>> = HashMap::new();
        bindings.insert(
            ListAction::MoveDown,
            vec![KeyCombo::simple(KeyCode::Char('j'))],
        );

        // Type '3' — should be consumed as count prefix
        let e1 = KeyEvent::new(KeyCode::Char('3'), KeyModifiers::NONE);
        let r1 = matcher.resolve(e1, &bindings, true, true);
        assert_eq!(r1, MatchOutcome::Pending);
        assert_eq!(matcher.count, Some(3));

        // Type 'j' — should match MoveDown with count 3
        let e2 = KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE);
        let r2 = matcher.resolve(e2, &bindings, true, true);
        assert_eq!(r2, MatchOutcome::Matched(ListAction::MoveDown, Some(3)));
        assert_eq!(matcher.count, None); // consumed
    }

    #[test]
    fn test_count_prefix_zero_alone() {
        let mut matcher = KeyMatcher::new();
        let mut bindings: HashMap<ListAction, Vec<KeyCombo>> = HashMap::new();
        bindings.insert(ListAction::Help, vec![KeyCombo::simple(KeyCode::Char('0'))]);

        // '0' alone should NOT be consumed as count (bare '0' is not a count digit)
        let e = KeyEvent::new(KeyCode::Char('0'), KeyModifiers::NONE);
        let r = matcher.resolve(e, &bindings, true, true);
        assert_eq!(r, MatchOutcome::Matched(ListAction::Help, None));
        assert_eq!(matcher.count, None);
    }

    #[test]
    fn test_count_prefix_multi_digit() {
        let mut matcher = KeyMatcher::new();
        let mut bindings: HashMap<ListAction, Vec<KeyCombo>> = HashMap::new();
        bindings.insert(
            ListAction::MoveDown,
            vec![KeyCombo::simple(KeyCode::Char('j'))],
        );

        // Type '1' then '0' — accumulates to 10
        let e1 = KeyEvent::new(KeyCode::Char('1'), KeyModifiers::NONE);
        let r1 = matcher.resolve(e1, &bindings, true, true);
        assert_eq!(r1, MatchOutcome::Pending);
        assert_eq!(matcher.count, Some(1));

        let e2 = KeyEvent::new(KeyCode::Char('0'), KeyModifiers::NONE);
        let r2 = matcher.resolve(e2, &bindings, true, true);
        assert_eq!(r2, MatchOutcome::Pending);
        assert_eq!(matcher.count, Some(10));

        // Type 'j' — should match with count 10
        let e3 = KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE);
        let r3 = matcher.resolve(e3, &bindings, true, true);
        assert_eq!(r3, MatchOutcome::Matched(ListAction::MoveDown, Some(10)));
        assert_eq!(matcher.count, None);
    }

    #[test]
    fn test_count_prefix_disabled() {
        let mut matcher = KeyMatcher::new();
        let mut bindings: HashMap<ListAction, Vec<KeyCombo>> = HashMap::new();
        bindings.insert(ListAction::Quit, vec![KeyCombo::simple(KeyCode::Char('q'))]);

        // With counts_enabled=false, 'q' should match normally (no count)
        let e = KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE);
        let r = matcher.resolve(e, &bindings, true, false);
        assert_eq!(r, MatchOutcome::Matched(ListAction::Quit, None));
        assert_eq!(matcher.count, None);

        // With counts_enabled=false, digits should pass through (not consumed)
        let mut bindings2: HashMap<ListAction, Vec<KeyCombo>> = HashMap::new();
        bindings2.insert(
            ListAction::MoveDown,
            vec![KeyCombo::simple(KeyCode::Char('j'))],
        );
        let e2 = KeyEvent::new(KeyCode::Char('3'), KeyModifiers::NONE);
        let r2 = matcher.resolve(e2, &bindings2, true, false);
        assert_eq!(r2, MatchOutcome::NoMatch); // '3' is not bound
    }
    #[test]
    fn test_per_preset_path_load() {
        let dir = std::env::temp_dir().join("clin_test_preset");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("keybinds_vim.toml");
        let _ = std::fs::write(&path, "[list]\nquit = [\": q\"]\n");
        let kb = crate::keybinds::Keybinds::load_layered(
            &path,
            crate::config::KeybindPreset::Vim.base_keybinds(),
            &mut Vec::new(),
        )
        .unwrap_or_default();
        assert!(
            kb.list
                .get(&ListAction::Quit)
                .unwrap()
                .iter()
                .any(|c| c.to_display_string() == ": q")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn repair_legacy_preset_sequences_preserves_custom_content() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vim.toml");
        std::fs::write(
            &path,
            "# keep me\n[list]\ndelete = [\"dd\", \"x\"]\njump_to_top = [\"gg\"]\njump_to_bottom = [\"gG\"]\ncustom = [\"z\"]\n",
        )
        .unwrap();
        assert!(repair_legacy_preset_sequences(&path, crate::config::KeybindPreset::Vim).unwrap());
        let repaired = std::fs::read_to_string(path).unwrap();
        assert!(repaired.contains("# keep me"));
        assert!(repaired.contains("delete = [\"d d\", \"x\"]"));
        assert!(repaired.contains("jump_to_top = [\"g g\"]"));
        assert!(repaired.contains("jump_to_bottom = [\"g G\"]"));
        assert!(repaired.contains("custom = [\"z\"]"));
    }

    #[test]
    fn all_presets_round_trip_without_warnings() {
        for preset in [
            crate::config::KeybindPreset::Default,
            crate::config::KeybindPreset::Helix,
            crate::config::KeybindPreset::Vim,
            crate::config::KeybindPreset::Emacs,
        ] {
            let expected = preset.base_keybinds();
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("preset.toml");
            expected.save(&path).unwrap();
            let mut warnings = Vec::new();
            let loaded =
                Keybinds::load_layered(&path, preset.base_keybinds(), &mut warnings).unwrap();
            assert!(warnings.is_empty(), "{preset:?}: {warnings:?}");
            assert_eq!(loaded.list, expected.list);
            assert_eq!(loaded.edit, expected.edit);
            assert_eq!(loaded.help, expected.help);
            assert_eq!(loaded.graph, expected.graph);
            assert_eq!(loaded.draw, expected.draw);
            assert_eq!(loaded.canvas, expected.canvas);

            assert_eq!(loaded.outline, expected.outline);
            assert_eq!(loaded.setup, expected.setup);
        }
    }

    #[test]
    fn empty_override_unbinds_an_action_and_initialization_preserves_existing_overrides() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("default.toml");
        std::fs::write(&path, "[list]\nquit = []\n").unwrap();
        assert!(!Keybinds::default().initialize(&path).unwrap());
        let mut warnings = Vec::new();
        let keybinds = Keybinds::load_layered(&path, Keybinds::default(), &mut warnings).unwrap();
        assert_eq!(
            keybinds.list[&ListAction::Quit].as_slice(),
            &[] as &[KeyCombo]
        );
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            "[list]\nquit = []\n"
        );
        assert!(warnings.is_empty(), "{warnings:?}");
    }
}

#[test]
fn test_display_picks_hint_key() {
    let kb = Keybinds::default();
    // Navigation: prefer letter over arrow
    assert_eq!(kb.display_list(ListAction::MoveDown), "j", "MoveDown");
    assert_eq!(kb.display_list(ListAction::MoveUp), "k", "MoveUp");
    // Conventional keys for primary actions
    assert_eq!(kb.display_list(ListAction::Open), "Enter", "Open");
    assert_eq!(kb.display_list(ListAction::Help), "?", "Help");
    assert_eq!(kb.display_list(ListAction::Quit), "q", "Quit");
    // Edit: Tab for InsertTab, Ctrl+t for CycleFocus, Esc for Back
    assert_eq!(kb.display_edit(EditAction::InsertTab), "Tab", "InsertTab");
    assert_eq!(
        kb.display_edit(EditAction::CycleFocus),
        "Ctrl+t",
        "CycleFocus"
    );
    assert_eq!(kb.display_edit(EditAction::Back), "Esc", "Back");
    // Edit: F10 for ToggleWrap
    assert_eq!(kb.display_edit(EditAction::ToggleWrap), "F10", "ToggleWrap");
    // Canvas: letter for nav, conventional for quit
    assert_eq!(
        kb.display_canvas(CanvasAction::MoveUp),
        "k",
        "Canvas MoveUp"
    );
    assert_eq!(kb.display_canvas(CanvasAction::Quit), "Esc", "Canvas Quit");
}

#[test]
fn test_matches_help_coverage_gap_closed() {
    // matches_help did not exist before macro consolidation; prove it works.
    use crossterm::event::KeyEvent;
    let kb = Keybinds::default();
    // Find any single-key Help binding so matches() (which requires len==1) applies.
    let single = kb
        .help
        .values()
        .flatten()
        .find(|c| c.keys.len() == 1)
        .cloned();
    let Some(combo) = single else {
        return;
    };
    let stroke = &combo.keys[0];
    let event = KeyEvent::new(stroke.code, stroke.modifiers);
    // The generated matches_help must return true for the exact event of a bound combo.
    let matched = kb
        .help
        .iter()
        .any(|(a, cs)| cs.contains(&combo) && kb.matches_help(*a, &event));
    assert!(
        matched,
        "matches_help should fire for a bound single-key Help action"
    );
}

#[test]
fn test_macro_resolve_parity() {
    use crossterm::event::KeyCode;
    let kb = Keybinds::default();
    let mut matcher = KeyMatcher::new();
    let event = KeyEvent::new(KeyCode::Char('k'), crossterm::event::KeyModifiers::NONE);

    // Edit
    let outcome1 = kb.resolve_edit(&mut matcher, event, false, false);
    let outcome2 = matcher.resolve(event, &kb.edit, false, false);
    assert_eq!(outcome1, outcome2);

    // Help
    let outcome1 = kb.resolve_help(&mut matcher, event, false, false);
    let outcome2 = matcher.resolve(event, &kb.help, false, false);
    assert_eq!(outcome1, outcome2);

    // Graph
    let outcome1 = kb.resolve_graph(&mut matcher, event, false, true);
    let outcome2 = matcher.resolve(event, &kb.graph, false, true);
    assert_eq!(outcome1, outcome2);

    // Draw
    let outcome1 = kb.resolve_draw(&mut matcher, event, false, true);
    let outcome2 = matcher.resolve(event, &kb.draw, false, true);
    assert_eq!(outcome1, outcome2);

    // Canvas
    let outcome1 = kb.resolve_canvas(&mut matcher, event, false, true);
    let outcome2 = matcher.resolve(event, &kb.canvas, false, true);
    assert_eq!(outcome1, outcome2);

    // Outline
    let outcome1 = kb.resolve_outline(&mut matcher, event, false, true);
    let outcome2 = matcher.resolve(event, &kb.outline, false, true);
    assert_eq!(outcome1, outcome2);

    // Setup
    let outcome1 = kb.resolve_setup(&mut matcher, event, false, false);
    let outcome2 = matcher.resolve(event, &kb.setup, false, false);
    assert_eq!(outcome1, outcome2);
}
