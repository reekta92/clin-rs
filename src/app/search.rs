use super::*;
use crate::list_view::*;
use crate::popups::*;
use std::time::{Duration, Instant};

impl App {
    /// Cycle between Vault, Pinned, Smart, and Subnotes tabs.
    pub fn cycle_grid_tab(&mut self) {
        if !self.config.list.section_tabs {
            return;
        }
        let sf = self.config.features.smart_folders.is_enabled();
        let sn = self.config.features.subnotes.is_enabled();
        let cur = self.list.grid_folder.clone();
        let next = if cur == VIRTUAL_PINNED_PATH {
            if sf {
                VIRTUAL_SMART_PATH
            } else if sn {
                VIRTUAL_SUBNOTES_PATH
            } else {
                ""
            }
        } else if sf && (cur == VIRTUAL_SMART_PATH || cur.starts_with('@')) {
            if sn { VIRTUAL_SUBNOTES_PATH } else { "" }
        } else if sn && (cur == VIRTUAL_SUBNOTES_PATH || Self::is_subnotes_parent_grid_path(&cur)) {
            ""
        } else {
            VIRTUAL_PINNED_PATH
        };
        self.enter_list_directory(next.to_owned(), 0);
    }

    /// Reverse-cycle between Vault, Pinned, Smart, and Subnotes tabs.
    pub fn reverse_cycle_grid_tab(&mut self) {
        if !self.config.list.section_tabs {
            return;
        }
        let sf = self.config.features.smart_folders.is_enabled();
        let sn = self.config.features.subnotes.is_enabled();
        let cur = self.list.grid_folder.clone();
        let next = if sf && (cur == VIRTUAL_SMART_PATH || cur.starts_with('@')) {
            VIRTUAL_PINNED_PATH
        } else if cur == VIRTUAL_PINNED_PATH {
            ""
        } else if sn && (cur == VIRTUAL_SUBNOTES_PATH || Self::is_subnotes_parent_grid_path(&cur)) {
            if sf {
                VIRTUAL_SMART_PATH
            } else {
                VIRTUAL_PINNED_PATH
            }
        } else if sn {
            VIRTUAL_SUBNOTES_PATH
        } else if sf {
            VIRTUAL_SMART_PATH
        } else {
            VIRTUAL_PINNED_PATH
        };
        self.enter_list_directory(next.to_owned(), 0);
    }

    pub fn begin_search(&mut self) {
        let input = crate::ui::make_popup_textarea(&self.app_theme, "Search notes...");

        self.popups.active = Some(crate::popups::ActivePopup::Search(SearchPopup {
            input,
            focus: crate::popups::SearchFocus::Input,
            title_result_ids: Vec::new(),
            title_selected: 0,
            grep_results: Vec::new(),
            grep_row_offsets: Vec::new(),
            grep_expanded: std::collections::HashSet::new(),
            grep_selected: 0,
            globally_truncated: false,
            read_errors: 0,
            grep_generation: 0,
            results_scroll_offset: 0,
            subnote_results: Vec::new(),
            subnote_selected: 0,
            original_index: self.list.visual_index,
            original_folder_expanded: self.list.folder_expanded.clone(),
            last_scroll: None,
        }));
    }

    fn jump_to_note_index(&mut self, note_idx: usize) {
        if let Some(note) = self.notes.get(note_idx) {
            if self.list.notes_layout.browses_folders() || self.config.list.section_tabs {
                // Grid: navigate into the folder holding the note.
                self.list.grid_folder = note.folder.clone();
            }
            self.list.folder_expanded.insert(String::new());
            if !note.folder.is_empty() {
                let mut path = String::new();
                for part in note.folder.split('/') {
                    if !path.is_empty() {
                        path.push('/');
                    }
                    path.push_str(part);
                    self.list.folder_expanded.insert(path.clone());
                }
            }
        }

        self.refresh_visual_list();

        for (idx, item) in self.list.visual_list.iter().enumerate() {
            if let VisualItem::Note { summary_idx, .. } = item
                && *summary_idx == note_idx
            {
                self.list.visual_index = idx;
                self.request_preview_update();
                return;
            }
        }
    }

    pub fn update_search(&mut self) {
        let Some(crate::popups::ActivePopup::Search(popup)) = &self.popups.active else {
            return;
        };
        let query_text = popup.input.lines().join("");
        let parsed = parse_search_query(
            &query_text,
            self.config.features.tags.is_enabled(),
            self.config.features.subnotes.is_enabled(),
        );
        let title_query = parsed.text.trim().to_lowercase();
        let grep_query = parsed.grep_text.trim().to_lowercase();
        let subnote_text = parsed.subnote_text.clone();

        let no_filters = title_query.is_empty()
            && grep_query.is_empty()
            && parsed.folder_filter.is_none()
            && !parsed.pinned_only
            && parsed.tag_filter.is_none()
            && subnote_text.is_none();
        if no_filters {
            if let Some(crate::popups::ActivePopup::Search(popup)) = &mut self.popups.active {
                popup.title_result_ids.clear();
                popup.title_selected = 0;
                popup.grep_results.clear();
                popup.grep_row_offsets.clear();
                popup.grep_expanded.clear();
                popup.grep_selected = 0;
                popup.globally_truncated = false;
                popup.read_errors = 0;
                popup.subnote_results.clear();
                popup.subnote_selected = 0;
            }
            self.search_query_generation.fetch_add(1, Ordering::SeqCst);
            self.search_debounce_deadline = None;
            self.unsent_search_request = None;
            self.search_status = None;
            return;
        }

        // sn: prefix — exclusive subnote search (no note/grep matching).
        if let Some(sn_query) = subnote_text {
            let q = sn_query.trim().to_lowercase();
            let hits: Vec<crate::popups::SubnoteHit> = if q.is_empty() {
                Vec::new()
            } else {
                self.refresh_subnotes_view_cache();
                let excluded = &self.config.search.exclude;
                self.subnotes_view_cache
                    .iter()
                    .filter(|(parent_id, _)| {
                        self.config.features.file_view_enabled(parent_id)
                            && !crate::search::is_excluded_from_search(parent_id, excluded)
                    })
                    .flat_map(|(parent_id, subs)| {
                        let parent_title = self
                            .visible_notes()
                            .find(|(_, n)| n.id == *parent_id)
                            .map(|(_, n)| n.title.clone())
                            .or_else(|| {
                                let stem = std::path::Path::new(parent_id)
                                    .file_stem()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or(parent_id);
                                self.visible_notes()
                                    .find(|(_, n)| {
                                        std::path::Path::new(&n.id)
                                            .file_stem()
                                            .and_then(|s| s.to_str())
                                            == Some(stem)
                                    })
                                    .map(|(_, n)| n.title.clone())
                            });
                        subs.iter().enumerate().filter_map({
                            let parent_id = parent_id.clone();
                            let parent_title = parent_title.clone();
                            let matcher = crate::search::TextMatcher::new(
                                &q,
                                crate::search::MatchMode::Literal,
                            );
                            move |(i, s)| {
                                if matcher.matches_subnote(s) {
                                    let label = match &parent_title {
                                        Some(p) => format!("{p} / {}", s.title),
                                        None => format!("{parent_id} / {}", s.title),
                                    };
                                    Some(crate::popups::SubnoteHit {
                                        parent_id: parent_id.clone(),
                                        subnote_idx: i,
                                        label,
                                    })
                                } else {
                                    None
                                }
                            }
                        })
                    })
                    .collect()
            };
            if let Some(crate::popups::ActivePopup::Search(popup)) = &mut self.popups.active {
                popup.title_result_ids.clear();
                popup.title_selected = 0;
                popup.grep_results.clear();
                popup.grep_row_offsets.clear();
                popup.grep_expanded.clear();
                popup.grep_selected = 0;
                popup.globally_truncated = false;
                popup.read_errors = 0;
                popup.subnote_results = hits;
                popup.subnote_selected = popup
                    .subnote_selected
                    .min(popup.subnote_results.len().saturating_sub(1));
            }
            self.search_query_generation.fetch_add(1, Ordering::SeqCst);
            self.search_status = None;
            self.search_debounce_deadline = None;
            self.unsent_search_request = None;
            return;
        }

        let mut candidate_ids: Vec<Arc<str>> = Vec::new();
        let mut title_result_ids: Vec<Arc<str>> = Vec::new();

        let title_matcher =
            crate::search::TextMatcher::new(&title_query, crate::search::MatchMode::Literal);
        for (_, note) in self.visible_notes() {
            if !parsed.matches_filters(&note.folder, &note.tags, note.pinned) {
                continue;
            }
            if crate::search::is_excluded_from_search(&note.id, &self.config.search.exclude) {
                continue;
            }
            let matched_title =
                title_matcher.matches(&note.title) || title_matcher.matches(&note.id);

            let note_id_arc: Arc<str> = Arc::from(note.id.as_str());

            if matched_title {
                title_result_ids.push(note_id_arc.clone());
            }

            if !grep_query.is_empty() && matched_title {
                candidate_ids.push(note_id_arc);
            }
        }

        if let Some(crate::popups::ActivePopup::Search(popup)) = &mut self.popups.active {
            popup.title_result_ids = title_result_ids;
            if popup.title_selected >= popup.title_result_ids.len() {
                popup.title_selected = popup.title_result_ids.len().saturating_sub(1);
            }
        }

        if !grep_query.is_empty() {
            let gen_num = self.search_query_generation.fetch_add(1, Ordering::SeqCst) + 1;
            self.search_status = Some("Searching…".to_string());
            self.search_debounce_deadline = Some(Instant::now() + Duration::from_millis(150));
            self.unsent_search_request = Some(crate::app::search_worker::SearchRequest {
                generation: gen_num,
                query: grep_query,
                candidate_ids: candidate_ids.into_boxed_slice(),
            });
        } else {
            self.search_query_generation.fetch_add(1, Ordering::SeqCst);
            self.search_status = None;
            self.search_debounce_deadline = None;
            self.unsent_search_request = None;
            if let Some(crate::popups::ActivePopup::Search(popup)) = &mut self.popups.active {
                popup.grep_results.clear();
                popup.grep_row_offsets.clear();
                popup.grep_expanded.clear();
                popup.grep_selected = 0;
                popup.globally_truncated = false;
                popup.read_errors = 0;
            }
        }
    }

    pub fn confirm_search(&mut self) {
        if matches!(
            self.popups.active,
            Some(crate::popups::ActivePopup::Search(_))
        ) {
            self.popups.active = None;
        }
    }

    pub fn jump_to_selected_result(&mut self) {
        if let Some(crate::popups::ActivePopup::Search(popup)) = &self.popups.active {
            // Subnote results — exclusive sn: mode.
            if popup.focus == crate::popups::SearchFocus::Results
                && !popup.subnote_results.is_empty()
            {
                if let Some(hit) = popup.subnote_results.get(popup.subnote_selected).cloned() {
                    self.jump_to_subnote(&hit.parent_id, hit.subnote_idx);
                    self.open_subnotes_popup_for(&hit.parent_id, Some(hit.subnote_idx));
                }
                return;
            }

            let mut target_line = None;
            let mut target_id = None;

            if popup.focus == crate::popups::SearchFocus::Results {
                let has_grep = !popup.grep_results.is_empty();
                if has_grep {
                    if popup.grep_selected < popup.total_grep_rows() {
                        let hit_idx =
                            match popup.grep_row_offsets.binary_search(&popup.grep_selected) {
                                Ok(i) => i,
                                Err(i) => i.saturating_sub(1),
                            };
                        let base = popup.grep_row_offsets.get(hit_idx).copied().unwrap_or(0);
                        if let Some(hit) = popup.grep_results.get(hit_idx) {
                            target_id = Some(hit.note_id.to_string());
                            if popup.grep_selected > base {
                                let line_idx = popup.grep_selected - base - 1;
                                if let Some(line_hit) = hit.lines.get(line_idx) {
                                    target_line = Some(line_hit.line_number);
                                }
                            }
                        }
                    }
                } else if !popup.title_result_ids.is_empty() {
                    target_id = popup
                        .title_result_ids
                        .get(popup.title_selected)
                        .map(|id| id.to_string());
                }
            }

            if let Some(id) = target_id
                && let Some(idx) = self.notes.iter().position(|n| n.id == id)
            {
                self.jump_to_note_index(idx);
                self.open_note_at_line(&id, target_line);
            }
        }
    }

    fn jump_to_subnote(&mut self, parent_id: &str, subnote_idx: usize) {
        if self.list.notes_layout.browses_folders() {
            self.list.grid_folder = format!("subnotes:{parent_id}");
        } else {
            if self.config.list.section_tabs {
                self.list.grid_folder = VIRTUAL_SUBNOTES_PATH.to_owned();
            }
            self.list
                .folder_expanded
                .insert(crate::app::VIRTUAL_SUBNOTES_PATH.to_string());
            self.list
                .folder_expanded
                .insert(format!("subnotes:{parent_id}"));
        }
        self.refresh_visual_list();
        for (idx, item) in self.list.visual_list.iter().enumerate() {
            if let VisualItem::Subnote {
                parent_id: pid,
                subnote_idx: si,
                ..
            } = item
                && pid == parent_id
                && *si == subnote_idx
            {
                self.list.visual_index = idx;
                self.request_preview_update();
                return;
            }
        }
    }

    pub fn handle_search_events(&mut self) -> bool {
        use crate::app::search_worker::SearchEvent;
        let mut changed = false;
        let cur_gen = self.search_query_generation.load(Ordering::SeqCst);

        if let Some(deadline) = self.search_debounce_deadline
            && Instant::now() >= deadline
        {
            self.search_debounce_deadline = None;
            if let Some(req) = self.unsent_search_request.take()
                && req.generation == cur_gen
                && let Err(e) = self.search_worker.req_tx.try_send(req)
                && matches!(e, std::sync::mpsc::TrySendError::Disconnected(_))
            {
                self.messages.push(
                    "Search worker disconnected; search unavailable".to_string(),
                    crate::app::messages::MessageSeverity::Warning,
                );
                changed = true;
            }
        }

        while let Ok(event) = self.search_worker.event_rx.try_recv() {
            match event {
                SearchEvent::Batch {
                    generation,
                    hits,
                    finished,
                    errors,
                    globally_truncated,
                } => {
                    if generation == cur_gen {
                        if let Some(crate::popups::ActivePopup::Search(popup)) =
                            &mut self.popups.active
                        {
                            if popup.grep_generation != generation {
                                popup.grep_results.clear();
                                popup.grep_row_offsets.clear();
                                popup.grep_expanded.clear();
                                popup.grep_selected = 0;
                                popup.globally_truncated = false;
                                popup.read_errors = 0;
                                popup.grep_generation = generation;
                            }
                            popup.grep_results.extend(hits);
                            popup.globally_truncated = globally_truncated;
                            popup.read_errors = errors;
                            popup.rebuild_grep_offsets();
                            if popup.grep_selected >= popup.total_grep_rows() {
                                popup.grep_selected = popup.total_grep_rows().saturating_sub(1);
                            }
                        }
                        if finished {
                            self.search_status = None;
                            if errors > 0 {
                                self.set_temporary_status(&format!(
                                    "Search completed with {errors} read error(s)"
                                ));
                            }
                        }
                        changed = true;
                    }
                }
            }
        }
        changed
    }
    pub fn cancel_search(&mut self) {
        if let Some(crate::popups::ActivePopup::Search(popup)) = self.popups.active.take() {
            self.list.visual_index = popup.original_index;
            self.list.folder_expanded = popup.original_folder_expanded;
            self.refresh_visual_list();
            if !self.list.visual_list.is_empty() {
                self.list.visual_index = self
                    .list
                    .visual_index
                    .min(self.list.visual_list.len().saturating_sub(1));
            }
            self.request_preview_update();
        }
    }

    /// Jump to list top (top=true) or bottom (top=false). With a count, jump to
    /// absolute 0-based index `count - 1` instead (vim `nG`/`ngg` parity).
    pub fn jump_to(&mut self, count: Option<u32>, top: bool) {
        let len = self.list.visual_list.len();
        let idx = match count {
            Some(c) => (c as usize).saturating_sub(1).min(len.saturating_sub(1)),
            None if top => 0,
            None => len.saturating_sub(1),
        };
        self.list.visual_index = idx;
        self.request_preview_update();
    }

    /// True when `idx` is a real note/folder item selectable in Select mode.
    /// `CreateNew` is excluded so bulk-tag/selection never lands on the
    /// "Create a new note..." sentinel row.
    pub fn is_selectable_index(&self, idx: usize) -> bool {
        !matches!(
            self.list.visual_list.get(idx),
            Some(
                crate::list_view::VisualItem::CreateNew { .. }
                    | crate::list_view::VisualItem::TemplateConfig { .. }
            )
        )
    }

    /// Single-step list directional movements (grid-aware).
    pub fn move_up(&mut self) {
        let is_grid = self.list.notes_layout == crate::config::NotesLayout::Grid;
        let cols = if is_grid {
            self.list.grid_columns.max(1)
        } else {
            1
        };
        if is_grid {
            if self.list.visual_index >= cols {
                self.list.visual_index -= cols;
                if self.list.list_mode == crate::list_view::ListMode::Select
                    && !self.is_selectable_index(self.list.visual_index)
                    && self.list.visual_index >= cols
                {
                    self.list.visual_index -= cols;
                }
            }
            self.request_preview_update();
        } else if self.list.visual_index > 0 {
            self.list.visual_index -= 1;
            if self.list.list_mode == crate::list_view::ListMode::Select
                && !self.is_selectable_index(self.list.visual_index)
                && self.list.visual_index > 0
            {
                self.list.visual_index -= 1;
            }
            self.request_preview_update();
        }
    }

    pub fn move_down(&mut self) {
        let is_grid = self.list.notes_layout == crate::config::NotesLayout::Grid;
        let cols = if is_grid {
            self.list.grid_columns.max(1)
        } else {
            1
        };
        let len = self.list.visual_list.len();
        let in_select = self.list.list_mode == crate::list_view::ListMode::Select;
        if is_grid {
            let next = self.list.visual_index + cols;
            if next < len && (!in_select || self.is_selectable_index(next)) {
                self.list.visual_index = next;
            } else if self.list.visual_index / cols < (len.saturating_sub(1)) / cols {
                self.list.visual_index = len.saturating_sub(1);
            }
            self.request_preview_update();
        } else if self.list.visual_index < len.saturating_sub(1)
            && (!in_select || self.is_selectable_index(self.list.visual_index + 1))
        {
            self.list.visual_index += 1;
            self.request_preview_update();
        }
    }

    pub fn move_left(&mut self) {
        let is_grid = self.list.notes_layout == crate::config::NotesLayout::Grid;
        if is_grid {
            self.list.visual_index = self.list.visual_index.saturating_sub(1);
            self.request_preview_update();
        } else {
            self.collapse_selected_folder();
        }
    }

    pub fn move_right(&mut self) {
        let is_grid = self.list.notes_layout == crate::config::NotesLayout::Grid;
        let len = self.list.visual_list.len();
        if is_grid {
            if len > 0 {
                self.list.visual_index = self
                    .list
                    .visual_index
                    .saturating_add(1)
                    .min(len.saturating_sub(1));
            }
            self.request_preview_update();
        } else {
            self.expand_selected_folder();
        }
    }

    pub fn page_up(&mut self) {
        self.list.visual_index = self.list.visual_index.saturating_sub(self.list.page_size);
        self.request_preview_update();
    }

    pub fn page_down(&mut self) {
        let max_index = self.list.visual_list.len().saturating_sub(1);
        self.list.visual_index = (self.list.visual_index + self.list.page_size).min(max_index);
        self.request_preview_update();
    }
}
#[cfg(test)]
mod tests {

    #[test]
    fn tree_search_jumps_switch_tabs_to_the_result_section() {
        let _guard = crate::config::ConfigTestGuard::lock();
        let tmp = tempfile::TempDir::new().unwrap();
        let mut storage = make_test_storage(tmp.path());
        std::fs::write(storage.note_path("target.md"), "# Target\nBody\n").unwrap();
        storage
            .set_subnotes(
                "target.md",
                &[crate::storage::SubNote {
                    id: "child".into(),
                    title: "Child".into(),
                    content: "Body".into(),
                    updated_at: 1,
                }],
            )
            .unwrap();
        let mut app = crate::app::App::new(storage).unwrap();
        app.list.notes_layout = crate::config::NotesLayout::Tree;
        app.config.list.section_tabs = true;
        app.config.features.subnotes = crate::config::FeatureState::Enabled;
        app.enter_list_directory(crate::app::VIRTUAL_SMART_PATH.to_owned(), 0);
        let index = app
            .notes
            .iter()
            .position(|note| note.id == "target.md")
            .unwrap();
        app.jump_to_note_index(index);
        assert_eq!(app.list.grid_folder, "");
        assert!(
            matches!(&app.list.visual_list[app.list.visual_index], crate::list_view::VisualItem::Note { summary_idx, .. } if *summary_idx == index)
        );
        app.jump_to_subnote("target.md", 0);
        assert_eq!(app.list.grid_folder, crate::app::VIRTUAL_SUBNOTES_PATH);
        assert!(
            matches!(&app.list.visual_list[app.list.visual_index], crate::list_view::VisualItem::Subnote { parent_id, subnote_idx: 0, .. } if parent_id == "target.md")
        );
    }

    fn make_test_storage(dir: &std::path::Path) -> crate::storage::Storage {
        crate::storage::Storage {
            data_dir: dir.to_path_buf(),
            config_dir: dir.to_path_buf(),
            notes_dir: dir.to_path_buf(),
            templates_dir: dir.to_path_buf(),
            skip_dir_patterns: vec![],
            frontmatter_policy: crate::frontmatter::WritePolicy::default(),
        }
    }

    #[test]
    fn grep_query_queues_worker_request_and_builds_tree() {
        let tmp = tempfile::TempDir::new().unwrap();
        let mut storage = make_test_storage(tmp.path());
        storage
            .save_note(
                "grepme.md",
                &crate::storage::Note {
                    baseline: None,
                    title: "Grep Target".to_string(),
                    content: "alpha zebra\nno match\nbeta zebra\n".to_string(),
                    updated_at: 1000,
                    tags: vec![],
                },
            )
            .unwrap();
        let mut app = crate::app::App::new(storage).unwrap();
        app.begin_search();
        if let Some(crate::popups::ActivePopup::Search(popup)) = &mut app.popups.active {
            popup.input.insert_str("g:zebra");
        }
        app.update_search();

        assert!(app.unsent_search_request.is_some());
        assert!(app.search_debounce_deadline.is_some());

        app.search_debounce_deadline = Some(std::time::Instant::now());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut saw_change = false;
        loop {
            saw_change |= app.handle_search_events();
            let done = app
                .popups
                .active
                .as_ref()
                .is_some_and(|p| {
                    matches!(p, crate::popups::ActivePopup::Search(sp) if !sp.grep_results.is_empty())
                });
            if done || std::time::Instant::now() > deadline {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        assert!(saw_change, "result arrival must report changed=true");

        let popup = match &mut app.popups.active {
            Some(crate::popups::ActivePopup::Search(p)) => p,
            _ => panic!("search popup missing"),
        };
        assert_eq!(popup.grep_results.len(), 1);
        let hit = &popup.grep_results[0];
        assert_eq!(hit.lines.len(), 2);
        assert_eq!(hit.lines[0].line_number, 1);

        assert_eq!(popup.total_grep_rows(), 1);
        popup
            .grep_expanded
            .insert(popup.grep_results[0].note_id.clone());
        popup.rebuild_grep_offsets();
        assert_eq!(popup.total_grep_rows(), 3);

        // drain until finish
        loop {
            let changed = app.handle_search_events();
            if !changed && app.search_status.is_none() {
                break;
            }
            assert!(
                std::time::Instant::now() <= deadline,
                "timeout waiting for worker to finish"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            !app.handle_search_events(),
            "idle drain must report changed=false"
        );

        use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
        for code in [KeyCode::Char('h'), KeyCode::Left] {
            let Some(crate::popups::ActivePopup::Search(popup)) = &mut app.popups.active else {
                panic!("search popup missing");
            };
            popup.focus = crate::popups::SearchFocus::Results;
            popup
                .grep_expanded
                .insert(popup.grep_results[0].note_id.clone());
            popup.rebuild_grep_offsets();
            popup.grep_selected = 2;
            assert!(crate::events::handle_global_popups_and_palette(
                &mut app,
                Event::Key(KeyEvent::new(code, KeyModifiers::NONE)),
                ratatui::layout::Rect::default(),
            ));
            let Some(crate::popups::ActivePopup::Search(popup)) = &app.popups.active else {
                panic!("search popup missing");
            };
            assert_eq!(popup.total_grep_rows(), 1);
            assert_eq!(popup.grep_selected, 0);
        }
    }

    #[test]
    fn update_search_hides_excluded_notes_and_folders() {
        let tmp = tempfile::TempDir::new().unwrap();
        let mut storage = make_test_storage(tmp.path());
        for (id, title) in [
            ("keep.md", "Keep"),
            ("archive/old.md", "Old"),
            ("archive/sub/deep.md", "Deep"),
            ("archive-notes.md", "Archive Notes"),
        ] {
            storage
                .save_note(
                    id,
                    &crate::storage::Note {
                        baseline: None,
                        title: title.to_string(),
                        content: "needle\n".to_string(),
                        updated_at: 1000,
                        tags: vec![],
                    },
                )
                .unwrap();
        }
        let mut app = crate::app::App::new(storage).unwrap();
        app.config.search.exclude = vec![" ./archive/ ".to_string()];
        app.begin_search();
        if let Some(crate::popups::ActivePopup::Search(popup)) = &mut app.popups.active {
            popup.input.insert_str("keep");
        }
        app.update_search();
        let Some(crate::popups::ActivePopup::Search(popup)) = &app.popups.active else {
            panic!("search popup missing");
        };
        let mut ids: Vec<String> = popup
            .title_result_ids
            .iter()
            .map(|id| id.to_ascii_lowercase())
            .collect();
        ids.sort();
        assert_eq!(ids, vec!["keep.md".to_string()]);

        if let Some(crate::popups::ActivePopup::Search(popup)) = &mut app.popups.active {
            popup.input = ratatui_textarea::TextArea::default();
            popup.input.insert_str("g:needle");
        }
        app.update_search();
        let request = app
            .unsent_search_request
            .as_ref()
            .expect("grep query queues a search request");
        let mut candidates: Vec<String> = request
            .candidate_ids
            .iter()
            .map(|id| id.to_ascii_lowercase())
            .collect();
        candidates.sort();
        assert_eq!(candidates.len(), 2, "{candidates:?}");
        assert!(
            candidates.iter().any(|id| id == "keep.md"),
            "{candidates:?}"
        );
        assert!(
            !candidates.iter().any(|id| id.starts_with("archive/")),
            "{candidates:?}"
        );
    }

    #[test]
    fn clearing_grep_filter_cancels_pending_request() {
        let tmp = tempfile::TempDir::new().unwrap();
        let storage = make_test_storage(tmp.path());
        let mut app = crate::app::App::new(storage).unwrap();
        app.begin_search();

        if let Some(crate::popups::ActivePopup::Search(popup)) = &mut app.popups.active {
            popup.input.insert_str("g:zebra");
        }
        app.update_search();
        assert!(app.unsent_search_request.is_some());

        if let Some(crate::popups::ActivePopup::Search(popup)) = &mut app.popups.active {
            popup.input = ratatui_textarea::TextArea::default();
            popup.input.insert_str("zebra");
        }
        app.update_search();

        assert!(app.unsent_search_request.is_none());
        assert!(app.search_debounce_deadline.is_none());

        let popup = match &app.popups.active {
            Some(crate::popups::ActivePopup::Search(p)) => p,
            _ => panic!("search popup missing"),
        };
        assert_eq!(popup.grep_results.len(), 0);
    }
    #[test]
    fn sn_prefix_parses_and_is_exclusive_of_grep_consumption() {
        let q1 = crate::app::parse_search_query("sn:needle", true, true);
        assert_eq!(q1.subnote_text.as_deref(), Some("needle"));
        assert_eq!(q1.text, "");
        assert!(!q1.grep_mode);

        let q2 = crate::app::parse_search_query("g:foo sn:bar", true, true);
        assert_eq!(q2.subnote_text.as_deref(), Some("bar"));
        assert_eq!(q2.grep_text, "foo");
        assert!(q2.grep_mode);
        // exclusivity is enforced at consumption
    }

    #[test]
    fn disabled_tag_token_treated_as_literal() {
        let q = crate::app::parse_search_query("t:foo", false, true);
        assert_eq!(q.tag_filter, None);
        assert_eq!(q.text, "t:foo");
    }

    #[test]
    fn disabled_subnote_token_treated_as_literal() {
        let q = crate::app::parse_search_query("sn:needle", true, false);
        assert_eq!(q.subnote_text, None);
        assert_eq!(q.text, "sn:needle");
    }

    #[test]
    fn grid_search_jump_enters_result_folder() {
        let tmp = tempfile::TempDir::new().unwrap();
        let mut storage = make_test_storage(tmp.path());
        storage
            .save_note(
                "sub/target.md",
                &crate::storage::Note {
                    baseline: None,
                    title: "Target".to_string(),
                    content: "hello".to_string(),
                    updated_at: 1000,
                    tags: vec![],
                },
            )
            .unwrap();

        let mut app = crate::app::App::new(storage).unwrap();
        app.list.notes_layout = crate::config::NotesLayout::Grid;
        app.refresh_subnotes_view_cache();
        app.refresh_visual_list();

        app.begin_search();
        if let Some(crate::popups::ActivePopup::Search(popup)) = &mut app.popups.active {
            popup.input.insert_str("target");
        }
        app.update_search();

        if let Some(crate::popups::ActivePopup::Search(popup)) = &mut app.popups.active {
            popup.focus = crate::popups::SearchFocus::Results;
            popup.title_selected = 0;
        }
        app.jump_to_selected_result();
        app.confirm_search();

        assert_eq!(app.list.grid_folder, "sub");
        let current_item = &app.list.visual_list[app.list.visual_index];
        if let crate::list_view::VisualItem::Note { summary_idx, .. } = current_item {
            assert_eq!(app.notes[*summary_idx].id, "sub/Target.md");
        } else {
            panic!("jumped to wrong visual item: {:?}", current_item);
        }
        assert_eq!(app.mode, crate::app::ViewMode::Edit);
    }

    #[test]
    fn sn_search_lists_and_jumps_to_subnote() {
        let tmp = tempfile::TempDir::new().unwrap();
        let mut storage = make_test_storage(tmp.path());
        storage
            .save_note(
                "parent.md",
                &crate::storage::Note {
                    baseline: None,
                    title: "Parent".to_string(),
                    content: "hello".to_string(),
                    updated_at: 1000,
                    tags: vec![],
                },
            )
            .unwrap();
        storage
            .set_subnotes(
                "parent.md",
                &[crate::storage::SubNote {
                    id: "s1".into(),
                    title: "Secret Plan".into(),
                    content: "needle here".into(),
                    updated_at: 1,
                }],
            )
            .unwrap();

        let mut app = crate::app::App::new(storage).unwrap();
        app.config.features.subnotes = crate::config::FeatureState::Enabled;
        app.list.notes_layout = crate::config::NotesLayout::Grid;
        app.refresh_subnotes_view_cache();
        app.refresh_visual_list();

        app.begin_search();
        if let Some(crate::popups::ActivePopup::Search(popup)) = &mut app.popups.active {
            popup.input.insert_str("sn:needle");
        }
        app.update_search();

        if let Some(crate::popups::ActivePopup::Search(popup)) = &mut app.popups.active {
            assert_eq!(popup.subnote_results.len(), 1);
            assert_eq!(popup.title_result_ids.len(), 0);
            assert!(app.unsent_search_request.is_none());
            popup.focus = crate::popups::SearchFocus::Results;
        } else {
            panic!("popup missing");
        }

        app.jump_to_selected_result();
        app.confirm_search();

        assert_eq!(app.list.grid_folder, "subnotes:parent.md");
        let current_item = &app.list.visual_list[app.list.visual_index];
        if let crate::list_view::VisualItem::Subnote {
            parent_id,
            subnote_idx,
            ..
        } = current_item
        {
            assert_eq!(parent_id, "parent.md");
            assert_eq!(*subnote_idx, 0);
        } else {
            panic!("jumped to wrong visual item: {:?}", current_item);
        }

        if let Some(crate::popups::ActivePopup::Subnotes(p)) = &app.popups.active {
            assert_eq!(p.parent_id, "parent.md");
            assert_eq!(p.selected, 0);
        } else {
            panic!("subnotes popup did not open or was cleared");
        }
    }
}
