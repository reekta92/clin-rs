use super::*;
use crate::list_view::*;

impl App {
    pub(crate) fn sync_retained_view_settings(&mut self) {
        let theme = &self.app_theme;
        if let Some(s) = &mut self.draw_state {
            s.keybinds = self.keybinds.clone();
            s.seq_matcher.clear();
        }
        if let Some(s) = &mut self.graph_plugin {
            s.app_theme = theme.clone();
            s.keybinds = self.keybinds.clone();
            s.seq_matcher.clear();
        }
        if let Some(s) = &mut self.canvas_state {
            s.keybinds = self.keybinds.clone();
            s.seq_matcher.clear();
        }
        if let Some(s) = &mut self.outline_state {
            s.keybinds = self.keybinds.clone();
            s.seq_matcher.clear();
        }
    }
    /// Load, patch, and save an editor config field.  Replaces the
    /// `ClinConfig::load().0 → set → save()` boilerplate used by toggle methods.
    pub(super) fn persist_config(
        &mut self,
        field_update: impl FnOnce(&mut crate::config::ClinConfig),
    ) -> anyhow::Result<()> {
        let result = (|| {
            let mut config = crate::config::ClinConfig::load().0?;
            field_update(&mut config);
            config.save()
        })();
        self.sync_retained_view_settings();
        if let Err(error) = &result {
            self.set_temporary_status(&format!("Failed to save config: {error:#}"));
        }
        result
    }
    /// Show on/off status for `val` and persist config via `set` (closure receives the new value).
    fn flag_status_persist(
        &mut self,
        val: bool,
        on: &'static str,
        off: &'static str,
        set: impl FnOnce(&mut crate::config::ClinConfig, bool),
    ) -> anyhow::Result<()> {
        self.set_temporary_status_static(if val { on } else { off });
        self.persist_config(|c| set(c, val))
    }

    pub fn toggle_external_editor_mode(&mut self) {
        self.editor.external_editor_enabled = !self.editor.external_editor_enabled;
        let msg = if self.editor.external_editor_enabled {
            "External editor mode enabled"
        } else {
            "External editor mode disabled"
        };
        self.set_temporary_status(msg);
        let val = self.editor.external_editor_enabled;
        let _ = self.persist_config(|c| c.editor.external_enabled = val);
    }

    pub fn toggle_pin(&mut self) {
        match self.list.visual_list.get(self.list.visual_index) {
            Some(VisualItem::Note { summary_idx, .. }) => {
                let id = self.notes[*summary_idx].id.clone();
                match self.storage.toggle_pin(&id) {
                    Ok(pinned) => {
                        self.refresh_note_single(None, &id);
                        if pinned {
                            self.set_temporary_status_static("Note pinned");
                        } else {
                            self.set_temporary_status_static("Note unpinned");
                        }
                    }
                    Err(e) => {
                        self.set_temporary_status(&format!("Failed to toggle pin: {e}"));
                    }
                }
            }
            Some(VisualItem::Folder { path, .. }) => {
                self.toggle_pin_folder(path.clone());
            }
            Some(VisualItem::SmartFolder { .. })
            | Some(VisualItem::CreateNew { .. })
            | Some(VisualItem::TemplateConfig { .. })
            | Some(VisualItem::Subnote { .. }) => {
                self.set_temporary_status_static("Cannot pin virtual folders or actions");
            }
            None => {
                self.set_temporary_status_static("Nothing selected");
            }
        }
    }

    pub fn toggle_preview(&mut self) {
        self.list.preview_enabled = !self.list.preview_enabled;
        if self.list.preview_enabled {
            self.update_preview();
            self.set_temporary_status_static("Preview enabled");
        } else {
            self.list.preview_content = None;
            self.set_temporary_status_static("Preview disabled");
        }
        let val = self.list.preview_enabled;
        let _ = self.persist_config(|c| c.list.preview_enabled = val);
    }

    pub fn toggle_calendar(&mut self) {
        self.list.calendar_enabled = !self.list.calendar_enabled;
        if self.list.calendar_enabled {
            self.set_temporary_status_static("Widget pane enabled");
        } else {
            self.set_temporary_status_static("Widget pane disabled");
        }
        let val = self.list.calendar_enabled;
        let _ = self.persist_config(|c| {
            c.features.calendar = if val {
                crate::config::FeatureState::Enabled
            } else {
                crate::config::FeatureState::Disabled
            }
        });
    }

    pub fn toggle_inline_info(&mut self) {
        self.list.inline_info = !self.list.inline_info;
        let msg: &'static str = if self.list.inline_info {
            "Inline info shown"
        } else {
            "Inline info hidden"
        };
        self.set_temporary_status_static(msg);
        let val = self.list.inline_info;
        let _ = self.persist_config(|c| c.list.inline_info = val);
    }

    pub fn toggle_layout_edit(&mut self) {
        self.layout_edit = !self.layout_edit;
        self.layout_drag = None;
        self.set_temporary_status_static(if self.layout_edit {
            "Layout edit mode: drag borders / hjkl←→↑↓ / s swap / c cal / Esc"
        } else {
            "Layout edit mode off"
        });
        if !self.layout_edit {
            self.persist_list_layout();
        }
    }

    pub fn adjust_preview_width_cells(&mut self, delta: i16) {
        let width = self.list.last_area.width;
        if width == 0 {
            return;
        }
        let current = (self.list.preview_width_ratio * f32::from(width)).round() as u16;
        self.adjust_preview_width_to(
            f32::from(current.saturating_add_signed(delta)) / f32::from(width),
        );
        self.persist_list_layout();
    }

    pub fn adjust_preview_width_to(&mut self, ratio: f32) {
        self.list.preview_width_ratio = ratio.clamp(0.2, 0.8);
    }

    pub fn adjust_calendar_height(&mut self, delta: i16) {
        self.adjust_calendar_height_to(self.list.calendar_height.saturating_add_signed(delta));
        self.persist_list_layout();
    }

    pub fn adjust_calendar_height_to(&mut self, height: u16) {
        self.list.calendar_height = height.clamp(9, 20);
    }

    pub fn swap_preview_position(&mut self) {
        self.preview_position = match self.preview_position {
            crate::config::PreviewPosition::Left => crate::config::PreviewPosition::Right,
            crate::config::PreviewPosition::Right => crate::config::PreviewPosition::Left,
        };
        self.set_temporary_status_static(
            if matches!(self.preview_position, crate::config::PreviewPosition::Left) {
                "Preview moved to left"
            } else {
                "Preview moved to right"
            },
        );
        self.persist_list_layout();
    }

    pub fn swap_calendar_position(&mut self) {
        self.config.list.calendar_position = match self.config.list.calendar_position {
            crate::config::CalendarPosition::Top => crate::config::CalendarPosition::Bottom,
            crate::config::CalendarPosition::Bottom => crate::config::CalendarPosition::Top,
        };
        self.set_temporary_status_static(
            if matches!(
                self.config.list.calendar_position,
                crate::config::CalendarPosition::Top
            ) {
                "Widget pane moved to top"
            } else {
                "Widget pane moved to bottom"
            },
        );
        self.persist_list_layout();
    }

    pub fn active_strip_sections(&self) -> Vec<crate::config::NotesSection> {
        let mut v: Vec<_> = self
            .list
            .sections
            .iter()
            .copied()
            .filter(|s| match s {
                crate::config::NotesSection::Goals => self.config.features.goals.is_enabled(),
                crate::config::NotesSection::Graf => self.config.features.graph_view.is_enabled(),
                crate::config::NotesSection::Draw => self.config.features.draw_view.is_enabled(),
                _ => true,
            })
            .collect();
        if v.is_empty() {
            v.push(crate::config::NotesSection::Calendar);
        }
        v
    }

    pub fn active_strip_sections_for(&self, width: u16) -> Vec<crate::config::NotesSection> {
        let mut v = self.active_strip_sections();
        let section_width = width / v.len().max(1) as u16;
        if section_width < 21 {
            v.retain(|s| !matches!(s, crate::config::NotesSection::Goals));
        }
        if v.is_empty() {
            v.push(crate::config::NotesSection::Calendar);
        }
        v
    }

    pub fn swap_section_order(&mut self) {
        if self.list.sections.len() >= 2 {
            self.list.sections.reverse();
            self.set_temporary_status_static("Sections swapped");
            self.persist_list_layout();
        }
    }

    pub fn cycle_section(&mut self, slot: usize) {
        if slot >= self.list.sections.len() {
            return;
        }
        self.list.sections[slot] = match self.list.sections[slot] {
            crate::config::NotesSection::Calendar => crate::config::NotesSection::Goals,
            crate::config::NotesSection::Goals => crate::config::NotesSection::Draw,
            crate::config::NotesSection::Draw => crate::config::NotesSection::Graf,
            crate::config::NotesSection::Graf => crate::config::NotesSection::Todo,
            crate::config::NotesSection::Todo => crate::config::NotesSection::Activity,
            crate::config::NotesSection::Activity => crate::config::NotesSection::Calendar,
        };
        self.set_temporary_status_static("Section changed");
        self.persist_list_layout();
    }

    pub fn toggle_section(&mut self) {
        if self.list.sections.len() < 2 {
            self.list.sections.push(crate::config::NotesSection::Goals);
            self.set_temporary_status_static("Section added");
        } else {
            self.list.sections.truncate(1);
            self.set_temporary_status_static("Section removed");
        }
        self.persist_list_layout();
    }

    pub(crate) fn persist_list_layout(&mut self) {
        if let Ok(mut config) = crate::config::ClinConfig::load().0 {
            config.list.preview_width_ratio = self.list.preview_width_ratio;
            config.list.calendar_height = self.list.calendar_height;
            config.list.preview_position = self.preview_position;
            config.list.calendar_position = self.config.list.calendar_position;
            config.list.sections = self.list.sections.clone();
            if let Err(e) = config.save() {
                self.set_temporary_status(&format!("Failed to save layout: {e}"));
            }
        }
    }

    pub(crate) fn persist_folder_state(&mut self) {
        // Save pinned_folders to config.toml (preference)
        if let Ok(mut config) = crate::config::ClinConfig::load().0 {
            config.list.pinned_folders = self.list.pinned_folders.iter().cloned().collect();
            if let Err(e) = config.save() {
                self.set_temporary_status(&format!("Failed to save folder state: {e}"));
            }
        }

        // Save expanded_folders to state.json per vault (session state)
        let vault_id = crate::local_state::vault_identity_path(&self.storage.data_dir)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| self.storage.data_dir.to_string_lossy().into_owned());
        let expanded: std::collections::BTreeSet<String> =
            self.list.folder_expanded.iter().cloned().collect();
        if let Ok(state_path) = self.local_state_path()
            && let Err(e) = crate::local_state::LocalState::update(&state_path, |s| {
                let vault = s.vaults.entry(vault_id.clone()).or_default();
                vault.expanded_folders = expanded.clone();
                Ok(())
            })
        {
            self.messages.push(
                format!("Failed to persist folder state: {e}"),
                crate::app::messages::MessageSeverity::Warning,
            );
        }
    }

    pub fn toggle_mermaid_rendering(&mut self) {
        self.editor.mermaid_rendering_enabled = !self.editor.mermaid_rendering_enabled;
        self.update_editor_markdown_preview();
        self.set_temporary_status_static(if self.editor.mermaid_rendering_enabled {
            "Mermaid diagrams enabled"
        } else {
            "Mermaid diagrams disabled — showing code blocks"
        });
    }

    pub fn toggle_markdown_preview(&mut self) {
        self.editor.editor_preview_enabled = !self.editor.editor_preview_enabled;
        if self.editor.editor_preview_enabled {
            self.editor.sidebar = EditSidebar::None;
            self.update_editor_markdown_preview();
            self.set_temporary_status_static("Markdown preview enabled");
        } else {
            self.editor.md_preview_renderer = None;
            self.set_temporary_status_static("Markdown preview disabled");
        }
        let val = self.editor.editor_preview_enabled;
        let _ = self.persist_config(|c| c.editor.preview_enabled = val);
    }
    pub fn toggle_preview_fullscreen(&mut self) {
        if matches!(
            self.config.core.preview_expand_mode,
            crate::config::PreviewExpandMode::External
        ) {
            self.open_external_preview();
            return;
        }
        self.preview_fullscreen = !self.preview_fullscreen;
        match self.mode {
            ViewMode::Edit => self.update_editor_markdown_preview(),
            _ => self.update_preview(),
        }
        if self.preview_fullscreen {
            self.set_temporary_status_static("Preview expanded");
        } else {
            self.set_temporary_status_static("Preview restored");
        }
    }

    pub fn toggle_zen_mode(&mut self) {
        self.zen_mode = !self.zen_mode;
    }

    /// Horizontal padding (percent of body width per side) when zen mode is on; 0 when off.
    pub fn zen_padding(&self) -> u16 {
        if self.zen_mode {
            self.config.editor.zen_padding_percent.min(45)
        } else {
            0
        }
    }

    /// Line numbers actually rendered: user pref, suppressed in zen mode when configured.
    pub fn editor_show_line_numbers(&self) -> bool {
        self.editor.show_line_numbers
            && !(self.zen_mode && self.config.editor.zen_hide_line_numbers)
    }

    pub fn toggle_wrap(&mut self) {
        let new_wrap = match self.mode {
            ViewMode::Edit => !self.config.editor.soft_wrap,
            _ => !self.preview_wrap,
        };
        self.preview_wrap = new_wrap;
        self.config.core.preview_wrap = new_wrap;
        self.config.editor.soft_wrap = new_wrap;

        let mode = if new_wrap {
            ratatui_textarea::WrapMode::WordOrGlyph
        } else {
            ratatui_textarea::WrapMode::None
        };
        self.editor.body.set_wrap_mode(mode);
        self.editor.title_editor.set_wrap_mode(mode);

        let val = new_wrap;
        let _ = self.persist_config(|c| {
            c.core.preview_wrap = val;
            c.editor.soft_wrap = val;
        });

        match self.mode {
            ViewMode::Edit => self.update_editor_markdown_preview(),
            _ => self.update_preview(),
        }
        self.set_temporary_status_static(if new_wrap { "Wrap on" } else { "Wrap off" });
    }

    pub fn cycle_text_alignment(&mut self) {
        if self.editor.body.textarea().wrap_mode() == ratatui_textarea::WrapMode::None {
            let key = self
                .keybinds
                .display_edit(crate::keybinds::EditAction::ToggleWrap);
            self.set_temporary_status(&format!("Alignment requires soft wrap — enable with {key}"));
            return;
        }

        let new_align = self.editor.text_align.cycle();
        self.editor.text_align = new_align;

        if self.editor.frontmatter_supported()
            && let Err(error) = self.editor.ensure_frontmatter().and_then(|()| {
                self.editor
                    .frontmatter
                    .as_mut()
                    .ok_or_else(|| anyhow::anyhow!("alignment requires a text note"))?
                    .patch(
                        "text_align".into(),
                        Some(serde_yaml_ng::to_value(new_align)?),
                    )
            })
        {
            self.set_temporary_status(&format!("Alignment: {error:#}"));
            return;
        }
        self.write_draft();
        self.editor.autosave_status = crate::editor::AutosaveStatus::Unsaved;
        self.editor.autosave_timer =
            Some(std::time::Instant::now() + std::time::Duration::from_secs(2));

        if self.mode == ViewMode::Edit {
            self.update_editor_markdown_preview();
        }

        self.set_temporary_status(new_align.status_label());
    }

    pub fn apply_editor_prefs(&mut self) {
        let _ = self.editor.ensure_frontmatter();
        let mode = if self.config.editor.soft_wrap {
            ratatui_textarea::WrapMode::WordOrGlyph
        } else {
            ratatui_textarea::WrapMode::None
        };
        self.editor.body.set_wrap_mode(mode);
        self.editor.title_editor.set_wrap_mode(mode);
    }

    pub fn toggle_show_line_numbers(&mut self) {
        self.editor.show_line_numbers = !self.editor.show_line_numbers;
        let val = self.editor.show_line_numbers;
        let _ = self.flag_status_persist(
            val,
            "Line numbers enabled",
            "Line numbers disabled",
            |c, v| c.editor.show_line_numbers = v,
        );
    }

    pub fn toggle_confirm_on_delete(&mut self) {
        self.confirm_on_delete = !self.confirm_on_delete;
        let val = self.confirm_on_delete;
        let _ = self.flag_status_persist(
            val,
            "Delete confirmation enabled",
            "Delete confirmation disabled",
            |c, v| c.core.confirm_on_delete = v,
        );
    }

    pub fn toggle_confirm_on_quit(&mut self) -> anyhow::Result<()> {
        self.confirm_on_quit = !self.confirm_on_quit;
        let val = self.confirm_on_quit;
        self.config.core.confirm_on_quit = val;
        self.flag_status_persist(
            val,
            "Quit confirmation enabled",
            "Quit confirmation disabled",
            |c, v| c.core.confirm_on_quit = v,
        )
    }

    pub fn toggle_pinned_on_top(&mut self) {
        self.pinned_on_top = !self.pinned_on_top;
        self.sort_notes();
        self.refresh_visual_list();
        let val = self.pinned_on_top;
        let _ = self.flag_status_persist(
            val,
            "Pinned notes shown on top",
            "Pinned notes in natural order",
            |c, v| c.list.pinned_on_top = v,
        );
    }

    pub fn toggle_show_hidden_files(&mut self) {
        self.list.show_hidden_files = !self.list.show_hidden_files;
        self.request_notes_reconcile();
        let val = self.list.show_hidden_files;
        let _ =
            self.flag_status_persist(val, "Hidden files shown", "Hidden files hidden", |c, v| {
                c.list.show_hidden_files = v
            });
    }

    pub fn toggle_show_all_files(&mut self) {
        let extensions = &mut self.config.list.file_extensions;
        let show_all = !extensions.iter().any(|ext| ext == "all");
        if show_all {
            extensions.push("all".into());
        } else {
            extensions.retain(|ext| ext != "all");
        }
        let extensions = extensions.clone();
        self.request_notes_reconcile();
        let _ = self.flag_status_persist(
            show_all,
            "Showing all files",
            "Showing configured file types",
            |c, _| c.list.file_extensions = extensions,
        );
    }

    pub fn toggle_folders_first(&mut self) {
        self.list.folders_first = !self.list.folders_first;
        self.refresh_visual_list();
        let val = self.list.folders_first;
        let _ = self.flag_status_persist(
            val,
            "Folders first in list",
            "Files first in list",
            |c, v| c.list.folders_first = v,
        );
    }

    pub fn toggle_smart_folders(&mut self) {
        self.config.features.smart_folders = !self.config.features.smart_folders;
        self.refresh_visual_list();
        let val = self.config.features.smart_folders.is_enabled();
        let _ = self.flag_status_persist(
            val,
            "Smart folders enabled",
            "Smart folders disabled",
            |c, v| {
                c.features.smart_folders = if v {
                    crate::config::FeatureState::Enabled
                } else {
                    crate::config::FeatureState::Disabled
                }
            },
        );
    }

    pub fn toggle_tab_icons_only(&mut self) -> anyhow::Result<()> {
        self.config.ui.tab_icons_only = !self.config.ui.tab_icons_only;
        let val = self.config.ui.tab_icons_only;
        self.flag_status_persist(val, "Tab icons only", "Tab icons + labels", |c, v| {
            c.ui.tab_icons_only = v
        })
    }

    pub(crate) fn apply_notes_layout_selection(&mut self, selected: usize) -> anyhow::Result<()> {
        let layout = crate::setup::layout_at(selected);
        if self.list.notes_layout == layout {
            return Ok(());
        }
        // #2: persist
        self.persist_config(|config| config.list.default_view = layout.clone())?;
        self.config.list.default_view = layout.clone();
        self.list.notes_layout = layout;
        // #1: entering any layout opens its root: the Vault tab when tabs are enabled,
        // or the section folders when tabs are disabled.
        self.enter_list_directory(self.notes_root_directory(), 0);
        Ok(())
    }

    pub fn toggle_notes_section_tabs(&mut self) -> anyhow::Result<()> {
        let enabled = !self.config.list.section_tabs;
        self.persist_config(|config| config.list.section_tabs = enabled)?;
        self.config.list.section_tabs = enabled;
        self.enter_list_directory(self.notes_root_directory(), 0);
        self.set_temporary_status_static(if enabled {
            "Notes sections shown as tabs"
        } else {
            "Notes sections shown as folders"
        });
        Ok(())
    }
    fn local_state_path(&self) -> anyhow::Result<std::path::PathBuf> {
        #[cfg(test)]
        {
            // Hand-built Storage fixtures intentionally do not resolve XDG
            // state; keep their state in their temporary config root.
            Ok(self.storage.config_dir.join("state.json"))
        }
        #[cfg(not(test))]
        {
            let config_path = crate::config::ClinConfig::config_path()?;
            Ok(crate::paths::AppPaths::discover(config_path)?.state_path())
        }
    }

    pub fn load_goals_progress(&self) -> crate::goals::DailyProgress {
        let today = jiff::Zoned::now().date().to_string();
        let fresh = || crate::goals::DailyProgress {
            date: today.clone(),
            words_written: 0,
            notes_modified: std::collections::BTreeSet::new(),
        };

        let Ok(state_path) = self.local_state_path() else {
            return fresh();
        };
        let Ok(state) = crate::local_state::LocalState::load(&state_path) else {
            return fresh();
        };
        if state.goals.date == today {
            state.goals
        } else {
            fresh()
        }
    }

    pub(crate) fn record_saved_note_goals(
        &mut self,
        before: Option<&crate::storage::documents::DocumentSnapshot>,
        after: &crate::storage::documents::DocumentSnapshot,
    ) {
        self.check_and_reload_config();
        if !self.config.features.goals.is_enabled() {
            return;
        }
        let result = self.local_state_path().and_then(|path| {
            crate::goals::record_saved_note(
                &path,
                &self.storage.data_dir,
                after.id(),
                before
                    .filter(|snapshot| snapshot.exists())
                    .map(|snapshot| snapshot.source()),
                after.source(),
            )
        });
        match result {
            Ok(Some(progress)) => self.goals_progress = progress,
            Ok(None) => {}
            Err(error) => {
                let message =
                    format!("Note saved; goals progress could not be recorded: {error:#}");
                self.set_temporary_status(&message);
                self.messages
                    .push(message, crate::app::messages::MessageSeverity::Warning);
            }
        }
    }

    pub fn get_current_goals_progress(&mut self) -> &mut crate::goals::DailyProgress {
        self.check_and_reload_config();
        let today = jiff::Zoned::now().date().to_string();
        if self.goals_progress.date != today {
            self.goals_progress = self.load_goals_progress();
        }
        &mut self.goals_progress
    }
    pub(crate) fn refresh_view_file_features(&mut self) {
        // 1. Clear positional multi-selection, drag, and grid_tiles; clear list preview content, index, cached geometry, pending resize, reset snapshot scroll.
        self.list.selected_indices.clear();
        self.list.note_drag = None;
        self.list.drag_hover = None;
        self.list.grid_tiles.clear();
        self.list.preview_content = None;
        self.list.preview_content_index = None;
        self.list.preview_content_width = None;
        self.list.preview_content_height = None;
        self.list.preview_content_scale = None;
        self.list.preview_content_offset_x = None;
        self.list.preview_content_offset_y = None;
        self.list.pending_markdown_resize = None;
        self.list.snapshot_scroll_offset = 0;

        // 2. Clear draw/graph previews and link preview.
        self.draw_preview = None;
        self.graph_preview = None;
        self.graph_preview_sig = 0;
        self.graph_preview_steps = 0;
        self.editor.link_preview = false;
        self.editor.link_preview_renderer = None;
        self.editor.link_preview_target = None;
        self.editor.link_preview_error = None;
        if self.editor.sidebar == crate::editor::EditSidebar::Links {
            self.editor.links = self.compute_links();
            let len = self.editor.links.len();
            if len > 0 {
                self.editor.sidebar_selected = self.editor.sidebar_selected.min(len - 1);
            } else {
                self.editor.sidebar_selected = 0;
            }
            self.editor.sidebar_scroll_offset = 0;
        }

        // 3. Search and Trash popups.
        self.search_query_generation
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.unsent_search_request = None;
        self.search_debounce_deadline = None;
        self.search_status = None;

        let has_trash_view = matches!(
            self.popups.active,
            Some(crate::popups::ActivePopup::TrashView(_))
        );
        if has_trash_view {
            self.close_trash_view();
            self.open_trash_view();
        }

        if let Some(crate::popups::ActivePopup::Search(popup)) = &mut self.popups.active {
            popup.title_result_ids.clear();
            popup.grep_results.clear();
            popup.grep_row_offsets.clear();
            popup.grep_expanded.clear();
            popup.subnote_results.clear();
            popup.title_selected = 0;
            popup.grep_selected = 0;
            popup.subnote_selected = 0;
            popup.globally_truncated = false;
            popup.read_errors = 0;
            self.update_search();
        }

        // 4. Index and Graph plugin.
        self.notes_revision += 1;
        self.rebuild_note_index();
        if let Some(plugin) = &mut self.graph_plugin {
            plugin.notes.clone_from(&self.notes);
            plugin.refresh_simulation(&self.config);
            plugin.sync_preview(&self.config);
        }

        // 5. Visual list and redraw.
        self.refresh_visual_list();
        self.needs_full_redraw = true;
    }
    pub fn ensure_draw_preview(&mut self) {
        if !self.config.features.draw_view.is_enabled() {
            self.draw_preview = None;
            return;
        }
        let target = self
            .get_selected_note_id()
            .filter(|id| id.ends_with(".draw"))
            .or_else(|| {
                self.visible_notes()
                    .map(|(_, n)| n)
                    .filter(|n| n.id.ends_with(".draw"))
                    .max_by_key(|n| n.updated_at)
                    .map(|n| n.id.clone())
            });
        let target = match target {
            Some(id) => id,
            None => {
                if !matches!(
                    self.draw_preview.as_ref().map(|(id, _)| id.as_str()),
                    Some("")
                ) {
                    self.draw_preview =
                        Some((String::new(), crate::draw::state::DrawData::default()));
                }
                return;
            }
        };
        if self
            .draw_preview
            .as_ref()
            .map(|(id, _)| id == &target)
            .unwrap_or(false)
        {
            return;
        }
        match self
            .storage
            .document_path(&target)
            .and_then(|path| ::draw::DrawState::load(&path))
        {
            Ok(state) => self.draw_preview = Some((target, state.data)),
            Err(error) => {
                self.draw_preview = None;
                self.set_temporary_status(&format!("Drawing preview unavailable: {error:#}"));
            }
        }
    }

    pub fn ensure_graph_preview(&mut self) {
        let sig = self.notes.len();
        if self.graph_preview.is_some() && self.graph_preview_sig == sig {
            return;
        }
        let specs = crate::graf_adapter::note_specs(&self.notes, &self.config.features);
        let settings = crate::graf_adapter::clin_settings(&self.config);
        match graf::GraphState::from_specs(&specs, &settings) {
            Ok(mut gs) => {
                gs.viewport = gs
                    .viewport
                    .auto_fit_from_graph(gs.simulation.get_graph(), 1.4);
                gs.graph_bounds = graf::compute_graph_bounds(gs.simulation.get_graph());
                self.graph_preview = Some(gs);
                self.graph_preview_sig = sig;
                self.graph_preview_steps = 0;
            }
            Err(_) => {
                self.graph_preview = None;
                self.graph_preview_sig = sig;
                self.graph_preview_steps = 0;
            }
        }
    }

    /// Scroll the body editor and keep the cached viewport offset in sync.
    /// Mirrors `ratatui_textarea::Viewport::scroll` (widget.rs:68) so the
    /// mouse-to-cursor cache (`body_viewport_row/col`) matches the real viewport
    /// after explicit scrolls (mouse wheel, pinstar).
    pub fn scroll_editor(&mut self, rows: i16, cols: i16) {
        self.editor.body.scroll((rows, cols));
        fn apply(pos: u16, d: i16) -> u16 {
            if d >= 0 {
                pos.saturating_add(d as u16)
            } else {
                pos.saturating_sub((-d) as u16)
            }
        }
        self.editor.body_viewport_row = apply(self.editor.body_viewport_row, rows);
        self.editor.body_viewport_col = apply(self.editor.body_viewport_col, cols);
    }

    pub fn toggle_edit_mode_highlight(&mut self) {
        self.config.editor.edit_mode_highlight = !self.config.editor.edit_mode_highlight;
        let val = self.config.editor.edit_mode_highlight;
        let _ = self.flag_status_persist(
            val,
            "Edit mode highlighting enabled",
            "Edit mode highlighting disabled",
            |c, v| c.editor.edit_mode_highlight = v,
        );
    }

    pub fn toggle_ghost_syntax(&mut self) {
        self.config.editor.ghost_syntax = !self.config.editor.ghost_syntax;
        let val = self.config.editor.ghost_syntax;
        let _ = self.flag_status_persist(
            val,
            "Ghost syntax enabled",
            "Ghost syntax disabled",
            |c, v| c.editor.ghost_syntax = v,
        );
    }

    pub fn toggle_extended_markdown(&mut self) {
        self.config.editor.extended_markdown_features =
            !self.config.editor.extended_markdown_features;
        let val = self.config.editor.extended_markdown_features;
        let _ = self.flag_status_persist(
            val,
            "Extended markdown features enabled",
            "Extended markdown features disabled",
            |c, v| c.editor.extended_markdown_features = v,
        );
    }

    pub fn toggle_scrollbars(&mut self) -> anyhow::Result<()> {
        self.config.ui.scrollbars = !self.config.ui.scrollbars;
        let val = self.config.ui.scrollbars;
        self.flag_status_persist(val, "Scrollbars on", "Scrollbars off", |c, v| {
            c.ui.scrollbars = v
        })
    }

    pub fn toggle_scrollbar_pan_mode(&mut self) -> anyhow::Result<()> {
        self.config.ui.scrollbar_pan_mode = !self.config.ui.scrollbar_pan_mode;
        self.list.list_viewport_offset = None;
        let val = self.config.ui.scrollbar_pan_mode;
        self.flag_status_persist(
            val,
            "Scrollbar pan mode on",
            "Scrollbar pan mode off",
            |c, v| c.ui.scrollbar_pan_mode = v,
        )
    }

    pub fn toggle_syntax_highlighting(&mut self) {
        self.config.core.syntax_highlighting = !self.config.core.syntax_highlighting;
        let val = self.config.core.syntax_highlighting;
        let _ = self.flag_status_persist(
            val,
            "Syntax highlighting enabled",
            "Syntax highlighting disabled",
            |c, v| c.core.syntax_highlighting = v,
        );
    }

    pub fn toggle_code_line_numbers(&mut self) {
        self.config.core.code_line_numbers = !self.config.core.code_line_numbers;
        let val = self.config.core.code_line_numbers;
        let _ = self.flag_status_persist(
            val,
            "Code line numbers enabled",
            "Code line numbers disabled",
            |c, v| c.core.code_line_numbers = v,
        );
    }

    pub fn toggle_show_file_size(&mut self) {
        self.list.show_file_size = !self.list.show_file_size;
        self.refresh_visual_list();
        let val = self.list.show_file_size;
        let _ = self.flag_status_persist(val, "File sizes shown", "File sizes hidden", |c, v| {
            c.list.show_file_size = v
        });
    }

    pub fn cycle_list_density(&mut self) {
        self.list.list_density = match self.list.list_density {
            crate::config::ListDensity::Compact => crate::config::ListDensity::Comfortable,
            crate::config::ListDensity::Comfortable => crate::config::ListDensity::Compact,
        };
        self.refresh_visual_list();
        self.set_temporary_status_static(
            if self.list.list_density == crate::config::ListDensity::Compact {
                "List density: compact"
            } else {
                "List density: comfortable"
            },
        );
        let val = self.list.list_density.clone();
        let _ = self.persist_config(|c| c.list.density = val);
    }

    pub fn cycle_week_start(&mut self) {
        self.list.week_start = match self.list.week_start {
            crate::config::WeekStart::Sunday => crate::config::WeekStart::Monday,
            crate::config::WeekStart::Monday => crate::config::WeekStart::Sunday,
        };
        self.set_temporary_status_static(
            if self.list.week_start == crate::config::WeekStart::Sunday {
                "Week starts: Sunday"
            } else {
                "Week starts: Monday"
            },
        );
        let val = self.list.week_start;
        let _ = self.persist_config(|c| c.list.week_start = val);
    }

    pub fn toggle_goals(&mut self) {
        self.config.features.goals = !self.config.features.goals;
        self.refresh_visual_list();
        let val = self.config.features.goals.is_enabled();
        let _ = self.flag_status_persist(val, "Goals enabled", "Goals disabled", |c, v| {
            c.features.goals = if v {
                crate::config::FeatureState::Enabled
            } else {
                crate::config::FeatureState::Disabled
            }
        });
    }

    pub fn toggle_graph_view(&mut self) {
        self.config.features.graph_view = !self.config.features.graph_view;
        let val = self.config.features.graph_view.is_enabled();
        let _ =
            self.flag_status_persist(val, "Graph view enabled", "Graph view disabled", |c, v| {
                c.features.graph_view = if v {
                    crate::config::FeatureState::Enabled
                } else {
                    crate::config::FeatureState::Disabled
                }
            });
    }

    pub fn toggle_canvas_view(&mut self) {
        self.config.features.canvas_view = !self.config.features.canvas_view;
        let val = self.config.features.canvas_view.is_enabled();
        self.refresh_view_file_features();
        let _ = self.flag_status_persist(
            val,
            "Canvas view enabled",
            "Canvas view disabled",
            |c, v| {
                c.features.canvas_view = if v {
                    crate::config::FeatureState::Enabled
                } else {
                    crate::config::FeatureState::Disabled
                }
            },
        );
    }

    pub fn toggle_draw_view(&mut self) {
        self.config.features.draw_view = !self.config.features.draw_view;
        let val = self.config.features.draw_view.is_enabled();
        self.refresh_view_file_features();
        let _ = self.flag_status_persist(val, "Draw view enabled", "Draw view disabled", |c, v| {
            c.features.draw_view = if v {
                crate::config::FeatureState::Enabled
            } else {
                crate::config::FeatureState::Disabled
            }
        });
    }

    pub fn toggle_outline_view(&mut self) {
        self.config.features.outline_view = !self.config.features.outline_view;
        let val = self.config.features.outline_view.is_enabled();
        let _ = self.flag_status_persist(
            val,
            "Outline view enabled",
            "Outline view disabled",
            |c, v| {
                c.features.outline_view = if v {
                    crate::config::FeatureState::Enabled
                } else {
                    crate::config::FeatureState::Disabled
                }
            },
        );
    }

    pub fn toggle_help_view(&mut self) {
        self.config.features.help_view = !self.config.features.help_view;
        let val = self.config.features.help_view.is_enabled();
        let _ = self.flag_status_persist(val, "Help enabled", "Help disabled", |c, v| {
            c.features.help_view = if v {
                crate::config::FeatureState::Enabled
            } else {
                crate::config::FeatureState::Disabled
            }
        });
    }

    pub fn toggle_tags(&mut self) {
        self.config.features.tags = !self.config.features.tags;
        self.refresh_visual_list();
        let val = self.config.features.tags.is_enabled();
        let _ = self.flag_status_persist(val, "Tags enabled", "Tags disabled", |c, v| {
            c.features.tags = if v {
                crate::config::FeatureState::Enabled
            } else {
                crate::config::FeatureState::Disabled
            }
        });
    }

    pub fn toggle_trash(&mut self) {
        self.config.features.trash = !self.config.features.trash;
        let val = self.config.features.trash.is_enabled();
        let _ = self.flag_status_persist(val, "Trash enabled", "Trash disabled", |c, v| {
            c.features.trash = if v {
                crate::config::FeatureState::Enabled
            } else {
                crate::config::FeatureState::Disabled
            }
        });
    }

    pub fn toggle_subnotes(&mut self) {
        self.config.features.subnotes = !self.config.features.subnotes;
        self.refresh_visual_list();
        let val = self.config.features.subnotes.is_enabled();
        let _ = self.flag_status_persist(val, "Subnotes enabled", "Subnotes disabled", |c, v| {
            c.features.subnotes = if v {
                crate::config::FeatureState::Enabled
            } else {
                crate::config::FeatureState::Disabled
            }
        });
    }

    pub fn toggle_templates(&mut self) {
        self.config.features.templates = !self.config.features.templates;
        let val = self.config.features.templates.is_enabled();
        let _ = self.flag_status_persist(val, "Templates enabled", "Templates disabled", |c, v| {
            c.features.templates = if v {
                crate::config::FeatureState::Enabled
            } else {
                crate::config::FeatureState::Disabled
            }
        });
        self.refresh_visual_list();
    }

    pub fn toggle_import(&mut self) {
        self.config.features.import = !self.config.features.import;
        let val = self.config.features.import.is_enabled();
        let _ = self.flag_status_persist(val, "Import enabled", "Import disabled", |c, v| {
            c.features.import = if v {
                crate::config::FeatureState::Enabled
            } else {
                crate::config::FeatureState::Disabled
            }
        });
    }

    pub fn toggle_folder_graph_preview(&mut self) {
        self.config.list.folder_graph_preview = !self.config.list.folder_graph_preview;
        self.refresh_visual_list();
        self.request_preview_update();
        let val = self.config.list.folder_graph_preview;
        let _ = self.flag_status_persist(
            val,
            "Folder graph preview enabled",
            "Folder graph preview disabled",
            |c, v| c.list.folder_graph_preview = v,
        );
    }

    pub fn toggle_graph_show_legend(&mut self) {
        self.config.graf.visual.show_legend = !self.config.graf.visual.show_legend;
        let val = self.config.graf.visual.show_legend;
        if let Some(graph) = &mut self.graph_plugin {
            graph.show_legend = val;
        }
        let _ =
            self.flag_status_persist(val, "Graph legend shown", "Graph legend hidden", |c, v| {
                c.graf.visual.show_legend = v
            });
    }

    pub fn toggle_graph_show_minimap(&mut self) {
        self.config.graf.visual.show_minimap = !self.config.graf.visual.show_minimap;
        let val = self.config.graf.visual.show_minimap;
        if let Some(graph) = &mut self.graph_plugin {
            graph.show_minimap = val;
        }
        let _ = self.flag_status_persist(
            val,
            "Graph minimap shown",
            "Graph minimap hidden",
            |c, v| c.graf.visual.show_minimap = v,
        );
    }

    pub fn toggle_graph_show_orphan(&mut self) {
        self.config.graf.filter.show_orphan = !self.config.graf.filter.show_orphan;
        let val = self.config.graf.filter.show_orphan;
        if let Some(graph) = &mut self.graph_plugin {
            graph.refresh_simulation(&self.config);
        }
        let _ =
            self.flag_status_persist(val, "Orphan nodes shown", "Orphan nodes hidden", |c, v| {
                c.graf.filter.show_orphan = v
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_app() -> App {
        let temp_dir = tempfile::tempdir().unwrap();
        let data_dir = temp_dir.path().join("data");
        let config_dir = temp_dir.path().join("config");
        let notes_dir = temp_dir.path().join("notes");
        let templates_dir = temp_dir.path().join("templates");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&config_dir).unwrap();
        std::fs::create_dir_all(&notes_dir).unwrap();
        std::fs::create_dir_all(&templates_dir).unwrap();

        let storage = crate::storage::Storage {
            data_dir,
            config_dir,
            notes_dir,
            templates_dir,
            skip_dir_patterns: Vec::new(),
            frontmatter_policy: crate::frontmatter::WritePolicy::default(),
        };
        App::new(storage).unwrap()
    }

    #[test]
    fn mermaid_shortcut_toggles_preview_without_editing_source() {
        let _lock = crate::config::ConfigTestGuard::lock();
        let mut app = make_app();
        app.editor.editor_preview_enabled = true;
        app.editor
            .body
            .insert_str("```mermaid\nflowchart TD\nA-->B\n```");
        let source = app.editor.body.snapshot();
        let revision = app.editor.body.revision();
        let mut focus = crate::editor::EditFocus::Body;
        let key = crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('m'),
            crossterm::event::KeyModifiers::ALT,
        );
        assert!(app.editor.mermaid_rendering_enabled);
        for enabled in [false, true] {
            app.editor.preview_scroll_synced_anchor = Some((3, 1));
            app.editor.preview_scroll_overridden = true;
            crate::events::handle_edit_keys(&mut app, key, &mut focus);
            assert_eq!(app.editor.mermaid_rendering_enabled, enabled);
            assert_eq!(app.editor.preview_scroll_synced_anchor, None);
            assert!(!app.editor.preview_scroll_overridden);
            assert_eq!(app.editor.body.snapshot(), source);
            assert_eq!(app.editor.body.revision(), revision);
            let mut opts = crate::markdown::MdRenderOpts::from_config(&app.config, None);
            opts.wrap = app.config.editor.soft_wrap;
            opts.render_mermaid = enabled;
            assert!(
                !app.editor.md_preview_renderer.as_ref().unwrap().is_changed(
                    &source,
                    &app.app_theme,
                    &opts
                )
            );
        }
    }

    #[test]
    fn cycle_alignment_with_wrap_off_shows_warning() {
        let _lock = crate::config::ConfigTestGuard::lock();
        let mut app = make_app();
        app.editor
            .body
            .set_wrap_mode(ratatui_textarea::WrapMode::None);
        app.cycle_text_alignment();
        assert!(app.status.contains("requires soft wrap"));
        assert_eq!(app.editor.text_align, crate::config::TextAlignment::Left);
        // With wrap on the plain label shows instead.
        app.editor
            .body
            .set_wrap_mode(ratatui_textarea::WrapMode::WordOrGlyph);
        app.cycle_text_alignment();
        assert_eq!(
            app.status,
            crate::config::TextAlignment::Center.status_label()
        );
    }

    #[test]
    fn test_swap_section_order_reverses() {
        let _lock = crate::config::ConfigTestGuard::lock();
        let mut app = make_app();
        app.list.sections = vec![
            crate::config::NotesSection::Calendar,
            crate::config::NotesSection::Draw,
        ];
        app.swap_section_order();
        assert_eq!(app.list.sections[0], crate::config::NotesSection::Draw);
        assert_eq!(app.list.sections[1], crate::config::NotesSection::Calendar);
    }

    #[test]
    fn test_swap_section_order_noop_on_single() {
        let _lock = crate::config::ConfigTestGuard::lock();
        let mut app = make_app();
        app.list.sections = vec![crate::config::NotesSection::Calendar];
        app.swap_section_order();
        assert_eq!(app.list.sections.len(), 1);
        assert_eq!(app.list.sections[0], crate::config::NotesSection::Calendar);
    }

    #[test]
    fn test_cycle_section_calendar_to_goals() {
        let _lock = crate::config::ConfigTestGuard::lock();
        let mut app = make_app();
        app.list.sections = vec![crate::config::NotesSection::Calendar];
        app.cycle_section(0);
        assert_eq!(app.list.sections[0], crate::config::NotesSection::Goals);
    }

    #[test]
    fn test_cycle_section_todo_to_activity() {
        let _lock = crate::config::ConfigTestGuard::lock();
        let mut app = make_app();
        app.list.sections = vec![crate::config::NotesSection::Todo];
        app.cycle_section(0);
        assert_eq!(app.list.sections[0], crate::config::NotesSection::Activity);
    }

    #[test]
    fn test_cycle_section_graf_to_todo() {
        let _lock = crate::config::ConfigTestGuard::lock();
        let mut app = make_app();
        app.list.sections = vec![crate::config::NotesSection::Graf];
        app.cycle_section(0);
        assert_eq!(app.list.sections[0], crate::config::NotesSection::Todo);
    }

    #[test]
    fn test_cycle_section_out_of_range_noop() {
        let _lock = crate::config::ConfigTestGuard::lock();
        let mut app = make_app();
        app.list.sections = vec![crate::config::NotesSection::Calendar];
        app.cycle_section(5); // out of range
        assert_eq!(app.list.sections.len(), 1);
        assert_eq!(app.list.sections[0], crate::config::NotesSection::Calendar);
    }

    #[test]
    fn apply_setup_live_writes_7_fields() {
        let _lock = crate::config::ConfigTestGuard::lock();
        let mut app = make_app();

        let (themes, is_custom) = crate::setup::build_theme_list();
        app.setup_state = Some(crate::setup::SetupState {
            theme: 4, // gruvbox
            themes,
            is_custom,
            background_solid: true,
            hint_bar_style: 1, // Sharp
            icon_mode: 1,      // Unicode
            keybind_preset: 2, // Vim
            notes_layout: 1,   // Tree
            feature_preset: 2, // Minimal
            custom_features: crate::config::FeaturesConfig::default(),
            feature_scroll: 0,
            feature_cursor: 0,
            selected: 0,
            confirm_exit: false,
            vault_path: std::path::PathBuf::from("/vault"),
            initial_vault_path: std::path::PathBuf::from("/vault"),
            vault_cli_override: false,
            vault_modal: None,
            confirmed_nonempty_path: None,
            vault_error: None,
            preview_renderer: crate::markdown::MarkdownRenderer::new(),
            preview_key: None,
            pending_preview_resize: None,
            logo_blink_started: std::time::Instant::now(),
        });

        app.finish_setup();

        assert_eq!(app.config.ui.theme, "gruvbox");
        assert_eq!(app.config.ui.background, crate::config::Background::Solid);
        assert_eq!(
            app.config.ui.hint_bar_style,
            crate::config::HintBarStyle::Sharp
        );
        assert_eq!(app.config.ui.icon_mode, crate::config::IconMode::Unicode);
        assert_eq!(
            app.config.core.keybind_preset,
            crate::config::KeybindPreset::Vim
        );
        assert_eq!(
            app.config.list.default_view,
            crate::config::NotesLayout::Tree
        );
        assert_eq!(app.list.notes_layout, crate::config::NotesLayout::Tree);

        assert!(app.config.features.tags.is_enabled());
        assert!(!app.config.features.graph_view.is_enabled());
        // Calendar is disabled in Minimal
        assert!(!app.config.features.calendar.is_enabled());
        assert!(!app.list.calendar_enabled);
        // finish_setup tears down the view.
        assert!(app.setup_state.is_none(), "{:?}", app.status);
        assert_eq!(app.mode, crate::app::ViewMode::List);
    }

    #[test]
    fn setup_cycle_live_applies_theme() {
        let _lock = crate::config::ConfigTestGuard::lock();
        let mut app = make_app();

        let (themes, is_custom) = crate::setup::build_theme_list();
        app.setup_state = Some(crate::setup::SetupState {
            theme: 0,
            themes,
            is_custom,
            background_solid: false,
            hint_bar_style: 0,
            icon_mode: 0,
            keybind_preset: 0,
            notes_layout: 0,
            feature_preset: 0,
            custom_features: crate::config::FeaturesConfig::default(),
            feature_scroll: 0,
            feature_cursor: 0,
            selected: 1, // Theme row
            confirm_exit: false,
            vault_path: std::path::PathBuf::from("/vault"),
            initial_vault_path: std::path::PathBuf::from("/vault"),
            vault_cli_override: false,
            vault_modal: None,
            confirmed_nonempty_path: None,
            vault_error: None,
            preview_renderer: crate::markdown::MarkdownRenderer::new(),
            preview_key: None,
            pending_preview_resize: None,
            logo_blink_started: std::time::Instant::now(),
        });

        // Cycle theme forward → apply_setup_live writes it to config.
        app.setup_state.as_mut().unwrap().cycle(true);
        app.apply_setup_live();
        assert_eq!(app.config.ui.theme, "tokyo_night");

        // Flip background via row 2 → config mirrors it.
        let state = app.setup_state.as_mut().unwrap();
        state.selected = 2;
        state.cycle(true);
        app.apply_setup_live();
        assert_eq!(app.config.ui.background, crate::config::Background::Solid);
    }

    #[test]
    fn setup_esc_opens_confirm_then_y_finishes() {
        use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};
        let _lock = crate::config::ConfigTestGuard::lock();
        let mut app = make_app();

        let (themes, is_custom) = crate::setup::build_theme_list();
        app.setup_state = Some(crate::setup::SetupState {
            theme: 4, // gruvbox — non-default so we can confirm it propagates
            themes,
            is_custom,
            background_solid: true,
            hint_bar_style: 0,
            icon_mode: 0,
            keybind_preset: 0,
            notes_layout: 0,
            feature_preset: 0,
            custom_features: crate::config::FeaturesConfig::default(),
            feature_scroll: 0,
            feature_cursor: 0,
            selected: 0,
            confirm_exit: false,
            vault_path: std::path::PathBuf::from("/vault"),
            initial_vault_path: std::path::PathBuf::from("/vault"),
            vault_cli_override: false,
            vault_modal: None,
            confirmed_nonempty_path: None,
            vault_error: None,
            preview_renderer: crate::markdown::MarkdownRenderer::new(),
            preview_key: None,
            pending_preview_resize: None,
            logo_blink_started: std::time::Instant::now(),
        });

        let esc = KeyEvent {
            code: KeyCode::Esc,
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Press,
            state: KeyEventState::empty(),
        };
        crate::events::handle_setup_keys(&mut app, esc, ratatui::layout::Rect::new(0, 0, 120, 40));
        assert!(app.setup_state.as_ref().unwrap().confirm_exit);

        // 'n' cancels the confirm overlay.
        let n = KeyEvent {
            code: KeyCode::Char('n'),
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Press,
            state: KeyEventState::empty(),
        };
        crate::events::handle_setup_keys(&mut app, n, ratatui::layout::Rect::new(0, 0, 120, 40));
        assert!(!app.setup_state.as_ref().unwrap().confirm_exit);

        // Re-open and confirm with 'y' → finish_setup saves + closes.
        app.setup_state.as_mut().unwrap().confirm_exit = true;
        let y = KeyEvent {
            code: KeyCode::Char('y'),
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Press,
            state: KeyEventState::empty(),
        };
        crate::events::handle_setup_keys(&mut app, y, ratatui::layout::Rect::new(0, 0, 120, 40));
        assert!(app.setup_state.is_none(), "{:?}", app.status);
        assert_eq!(app.mode, crate::app::ViewMode::List);
        assert_eq!(app.config.ui.theme, "gruvbox");
    }

    #[test]
    fn test_toggle_smart_folders() {
        let _lock = crate::config::ConfigTestGuard::lock();
        let mut app = make_app();

        app.config.features.smart_folders = crate::config::FeatureState::Disabled;
        app.toggle_smart_folders();
        assert!(app.config.features.smart_folders.is_enabled());
        app.toggle_smart_folders();
        assert!(!app.config.features.smart_folders.is_enabled());
    }

    #[test]
    fn test_custom_smart_folders_rule_matching() {
        let mut app = make_app();
        app.config.features.smart_folders = crate::config::FeatureState::Enabled;
        app.list.grid_folder = crate::app::VIRTUAL_SMART_PATH.to_string();

        // Define custom rules
        app.config.list.custom_smart_folders = vec![crate::config::structs::CustomSmartFolder {
            name: "Work Projects".to_string(),
            tags: vec!["work".to_string()],
            title_contains: Some("project".to_string()),
            folder_prefix: Some("work/".to_string()),
            updated_within_days: Some(7),
        }];

        let now = crate::ui::now_unix_secs();

        // Create mock notes
        app.notes = vec![
            // Matches all criteria
            crate::storage::NoteSummary {
                id: "1.md".to_string(),
                title: "My work project".to_string(),
                updated_at: now - 3600, // 1 hour ago
                tags: vec!["work".to_string(), "active".to_string()],
                folder: "work/active".to_string(),
                pinned: false,
                links: Vec::new(),
                size_bytes: 0,
            },
            // Fails folder_prefix
            crate::storage::NoteSummary {
                id: "2.md".to_string(),
                title: "My work project".to_string(),
                updated_at: now - 3600,
                tags: vec!["work".to_string()],
                folder: "personal/".to_string(),
                pinned: false,
                links: Vec::new(),
                size_bytes: 0,
            },
            // Fails title_contains
            crate::storage::NoteSummary {
                id: "3.md".to_string(),
                title: "My work tasks".to_string(),
                updated_at: now - 3600,
                tags: vec!["work".to_string()],
                folder: "work/active".to_string(),
                pinned: false,
                links: Vec::new(),
                size_bytes: 0,
            },
            // Fails tags
            crate::storage::NoteSummary {
                id: "4.md".to_string(),
                title: "My work project".to_string(),
                updated_at: now - 3600,
                tags: vec![],
                folder: "work/active".to_string(),
                pinned: false,
                links: Vec::new(),
                size_bytes: 0,
            },
            // Fails updated_within_days (8 days ago)
            crate::storage::NoteSummary {
                id: "5.md".to_string(),
                title: "My work project".to_string(),
                updated_at: now - 8 * 86400,
                tags: vec!["work".to_string()],
                folder: "work/active".to_string(),
                pinned: false,
                links: Vec::new(),
                size_bytes: 0,
            },
        ];

        app.refresh_visual_list();

        // Find the SmartFolder in visual_list
        let smart_folder = app.list.visual_list.iter().find(|item| {
            matches!(item, VisualItem::SmartFolder { label, .. } if label == "Work Projects")
        });

        assert!(
            smart_folder.is_some(),
            "Custom smart folder should be present"
        );
        if let Some(VisualItem::SmartFolder { note_count, .. }) = smart_folder {
            assert_eq!(*note_count, 1, "Only one note should match all criteria");
        }
    }

    #[test]
    fn finish_setup_vault_change_requests_rebootstrap() {
        let _lock = crate::config::ConfigTestGuard::lock();
        let temp = tempfile::tempdir().unwrap();
        let config_path = temp.path().join("config.toml");
        crate::config::set_config_path_override(config_path);
        let old_path = temp.path().join("old");
        let new_path = temp.path().join("new");
        std::fs::create_dir_all(old_path.join("notes")).unwrap();
        std::fs::create_dir_all(old_path.join("templates")).unwrap();
        let storage = crate::storage::Storage {
            data_dir: old_path.clone(),
            config_dir: temp.path().join("config"),
            notes_dir: old_path.join("notes"),
            templates_dir: old_path.join("templates"),
            skip_dir_patterns: Vec::new(),
            frontmatter_policy: crate::frontmatter::WritePolicy::default(),
        };
        let mut app = App::new(storage).unwrap();
        let mut state =
            crate::setup::SetupState::from_config(&app.config, &app.app_theme, old_path, false);
        state.vault_path = new_path;
        app.setup_state = Some(state);

        app.finish_setup();

        assert!(app.should_quit);
        assert!(app.setup_rebootstrap.is_some());
    }
}
