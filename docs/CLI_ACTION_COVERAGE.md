# Saved-data CLI action coverage

This inventory covers the current command registry, all ten keybinding enums, and
native saved operations that have no registry action. It documents saved-data
equivalents, not replay of keys or control of an existing terminal session. Every
command path below is checked against the actual Clap leaf tree. Config keys are
checked against the typed configuration and use explicit `config set` / `config
unset`; toggles become explicit values, and unset restores the typed default.

Interactive shell, IPC, live TUI automation, session navigation, cursor/selection
movement, menu gestures, viewport controls, unsaved buffer operations, and undo
history are outside this reduced scope. Each excluded action has a reason below.
Where a gesture has a saved equivalent, supply exact document IDs/paths and
payloads; opening its popup or flushing a live buffer is still excluded. Native
clipboard flows use explicit files/text. Revision checks and destructive-operation
confirmation remain governed by the command's normal contract; see [CLI.md](CLI.md).

`src/cli/action_coverage.rs` is test-only. Its explicit registry-ID table must equal
`get_all_actions()`, including Bases configuration and Calendar actions. Its ten
keybinding matches have no wildcard, so a new enum variant fails compilation
until it is classified. Enum iteration supplies the document rows (Global's
single variant is explicitly listed and exhaustively matched). The document's
entire inventory table must equal those mappings, preventing stale prose rows.
The native-operation rows explicitly include system trash list, restore, and
purge; that UI is not represented by the action registry.

<!-- inventory:start -->
| Source | Action | Saved-data equivalent or exclusion |
| --- | --- | --- |
| registry | `app.quit` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| registry | `bases.clear` | `bases properties apply` |
| registry | `bases.config.add_group` | `bases views set`, `bases views unset` |
| registry | `bases.config.add_view` | `bases views add` |
| registry | `bases.config.automatic_groups` | `bases views set`, `bases views unset` |
| registry | `bases.config.card_width` | `bases views set`, `bases views unset` |
| registry | `bases.config.column_summaries` | `bases views set`, `bases views unset` |
| registry | `bases.config.column_widths` | `bases views set`, `bases views unset` |
| registry | `bases.config.cover` | `bases views set`, `bases views unset` |
| registry | `bases.config.export` | `bases export` |
| registry | `bases.config.formula` | `bases formulas set`, `bases formulas remove` |
| registry | `bases.config.global_filter` | `bases fields set`, `bases fields unset` |
| registry | `bases.config.group_by` | `bases views set`, `bases views unset` |
| registry | `bases.config.group_left` | `bases views set`, `bases views unset` |
| registry | `bases.config.group_order` | `bases views set`, `bases views unset` |
| registry | `bases.config.group_right` | `bases views set`, `bases views unset` |
| registry | `bases.config.hide_group` | `bases views set`, `bases views unset` |
| registry | `bases.config.hide_groups` | `bases views set`, `bases views unset` |
| registry | `bases.config.image_aspect_ratio` | `bases views set`, `bases views unset` |
| registry | `bases.config.image_fit` | `bases views set`, `bases views unset` |
| registry | `bases.config.indent_properties` | `bases views set`, `bases views unset` |
| registry | `bases.config.kanban_width` | `bases views set`, `bases views unset` |
| registry | `bases.config.layout` | `bases views set`, `bases views unset` |
| registry | `bases.config.limit` | `bases views set`, `bases views unset` |
| registry | `bases.config.markers` | `bases views set`, `bases views unset` |
| registry | `bases.config.new_note` | `notes create` |
| registry | `bases.config.properties` | `bases views set`, `bases views unset` |
| registry | `bases.config.property_label` | `bases fields set`, `bases fields unset` |
| registry | `bases.config.remove_view` | `bases views remove` |
| registry | `bases.config.rename_view` | `bases views set`, `bases views unset` |
| registry | `bases.config.row_height` | `bases views set`, `bases views unset` |
| registry | `bases.config.separator` | `bases views set`, `bases views unset` |
| registry | `bases.config.sort` | `bases views set`, `bases views unset` |
| registry | `bases.config.source` | `bases get`, `bases replace` |
| registry | `bases.config.summary` | `bases fields set`, `bases fields unset` |
| registry | `bases.config.view_filter` | `bases views set`, `bases views unset` |
| registry | `bases.copy` | Excluded — Unsaved buffer: text, clipboard, or setup draft state; publish explicit saved payloads instead. |
| registry | `bases.create` | `bases create` |
| registry | `bases.edit` | `bases properties apply` |
| registry | `bases.export` | `bases export` |
| registry | `bases.move_to_group` | `bases properties apply` |
| registry | `bases.new_note` | `notes create` |
| registry | `bases.next_property` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| registry | `bases.next_view` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| registry | `bases.open_cover` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| registry | `bases.paste` | `bases properties apply` — Explicit values; clipboard state is excluded. |
| registry | `bases.previous_property` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| registry | `bases.previous_view` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| registry | `bases.redo` | Excluded — Undo: history belongs to a running session; saved commands use revisions and explicit payloads. |
| registry | `bases.refresh` | `bases query` |
| registry | `bases.search` | `bases query` — Use --search; active Find-bar state is excluded. |
| registry | `bases.select` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| registry | `bases.select_all` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| registry | `bases.toggle_group` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| registry | `bases.undo` | Excluded — Undo: history belongs to a running session; saved commands use revisions and explicit payloads. |
| registry | `calendar.export` | `calendar export` |
| registry | `calendar.import` | `calendar import` |
| registry | `calendar.manage_note_events` | `calendar events create`, `calendar events update`, `calendar events delete`, `calendar links add`, `calendar links remove` |
| registry | `calendar.new` | `calendar events create` |
| registry | `calendar.open` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| registry | `calendar.schedule_note` | `calendar events create`, `calendar links add`, `notes properties set` |
| registry | `calendar.sync` | `calendar sync` |
| registry | `create_canvas` | `canvas create` |
| registry | `document.save` | `notes replace`, `bases replace`, `canvas nodes update`, `canvas edges update`, `draw items update` — Explicit saved-data payloads; flushing an active unsaved buffer is excluded. |
| registry | `draw.create` | `draw create` |
| registry | `editor.frontmatter` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| registry | `editor.insert_date` | Excluded — Unsaved buffer: text, clipboard, or setup draft state; publish explicit saved payloads instead. |
| registry | `external_editor.toggle` | `config set` / `config unset`: `editor.external_enabled` |
| registry | `graph.open` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| registry | `help.open` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| registry | `info.show` | `files get` — Saved metadata; popup presentation is excluded. |
| registry | `insert.clipboard_append` | `import clipboard` — Use --append for the exact saved destination. |
| registry | `insert.clipboard_new` | `import clipboard` — Create an exact saved destination. |
| registry | `insert.csv_append` | `import file` — Use --append for the exact saved destination. CSV/JSON use the native file converter. |
| registry | `insert.csv_new` | `import file` — Create an exact saved destination. CSV/JSON use the native file converter. |
| registry | `insert.file_append` | `import file` — Use --append for the exact saved destination. |
| registry | `insert.file_new` | `import file` — Create an exact saved destination. |
| registry | `insert.json_append` | `import file` — Use --append for the exact saved destination. CSV/JSON use the native file converter. |
| registry | `insert.json_new` | `import file` — Create an exact saved destination. CSV/JSON use the native file converter. |
| registry | `insert.url_append` | `import url` — Use --append for the exact saved destination. |
| registry | `insert.url_new` | `import url` — Create an exact saved destination. |
| registry | `insert_image_from_file` | `attachments add`, `notes append` — Explicit file input and Markdown link. |
| registry | `keybind.preset` | `config set` / `config unset`: `core.keybind_preset` |
| registry | `manage_subnotes_list` | `subnotes list`, `subnotes get`, `subnotes create`, `subnotes replace`, `subnotes delete` — Explicit saved subnotes; manager UI state is excluded. |
| registry | `navigation.back` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| registry | `navigation.forward` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| registry | `note.rasterize` | `notes rasterize` |
| registry | `notes.open` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| registry | `ocr.paste` | `import ocr` — Explicit image file and saved destination; clipboard state is excluded. |
| registry | `outline.open` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| registry | `paste_image` | `attachments add`, `notes append` — Explicit file input and Markdown link; clipboard state is excluded. |
| registry | `settings.calendar` | `config set` / `config unset`: `features.calendar` |
| registry | `settings.code_line_numbers` | `config set` / `config unset`: `core.code_line_numbers` |
| registry | `settings.configure_smart_folders` | `config set` / `config unset`: `list.custom_smart_folders` |
| registry | `settings.confirm_delete` | `config set` / `config unset`: `core.confirm_on_delete` |
| registry | `settings.confirm_quit` | `config set` / `config unset`: `core.confirm_on_quit` |
| registry | `settings.cycle_list_density` | `config set` / `config unset`: `list.density` |
| registry | `settings.cycle_sort` | `config set` / `config unset`: `list.default_sort_field`, `list.default_sort_order` |
| registry | `settings.cycle_week_start` | `config set` / `config unset`: `list.week_start` |
| registry | `settings.edit_mode_highlight` | `config set` / `config unset`: `editor.edit_mode_highlight` |
| registry | `settings.extended_markdown` | `config set` / `config unset`: `editor.extended_markdown_features` |
| registry | `settings.features` | `config set` / `config unset`: `features` |
| registry | `settings.folder_graph_preview` | `config set` / `config unset`: `list.folder_graph_preview` |
| registry | `settings.folders_first` | `config set` / `config unset`: `list.folders_first` |
| registry | `settings.ghost_syntax` | `config set` / `config unset`: `editor.ghost_syntax` |
| registry | `settings.goals` | `config set` / `config unset`: `features.goals` |
| registry | `settings.graph_show_legend` | `config set` / `config unset`: `graf.visual.show_legend` |
| registry | `settings.graph_show_minimap` | `config set` / `config unset`: `graf.visual.show_minimap` |
| registry | `settings.graph_show_orphan` | `config set` / `config unset`: `graf.filter.show_orphan` |
| registry | `settings.hint_bar_style` | `config set` / `config unset`: `ui.hint_bar_style` |
| registry | `settings.icon_mode` | `config set` / `config unset`: `ui.icon_mode` |
| registry | `settings.inline_info` | `config set` / `config unset`: `list.inline_info` |
| registry | `settings.layout_edit` | `config set` / `config unset`: `list.preview_width_ratio`, `list.calendar_height`, `list.preview_position`, `list.calendar_position`, `list.sections` |
| registry | `settings.line_numbers` | `config set` / `config unset`: `editor.show_line_numbers` |
| registry | `settings.note_goal` | `config set` / `config unset`: `goals.note_goal` |
| registry | `settings.notes_section_tabs` | `config set` / `config unset`: `list.section_tabs` |
| registry | `settings.pinned_on_top` | `config set` / `config unset`: `list.pinned_on_top` |
| registry | `settings.preview_pane` | `config set` / `config unset`: `list.preview_enabled` |
| registry | `settings.scrollbar_pan_mode` | `config set` / `config unset`: `ui.scrollbar_pan_mode` |
| registry | `settings.scrollbars` | `config set` / `config unset`: `ui.scrollbars` |
| registry | `settings.show_all_files` | `config set` / `config unset`: `list.file_extensions` |
| registry | `settings.show_file_size` | `config set` / `config unset`: `list.show_file_size` |
| registry | `settings.show_hidden_files` | `config set` / `config unset`: `list.show_hidden_files` |
| registry | `settings.smart_folders` | `config set` / `config unset`: `features.smart_folders` |
| registry | `settings.syntax_highlighting` | `config set` / `config unset`: `core.syntax_highlighting` |
| registry | `settings.tab_icons_only` | `config set` / `config unset`: `ui.tab_icons_only` |
| registry | `settings.text_align` | `notes properties set` — Set the saved note property text_align; active editor state is excluded. |
| registry | `settings.toggle_canvas_view` | `config set` / `config unset`: `features.canvas_view` |
| registry | `settings.toggle_draw_view` | `config set` / `config unset`: `features.draw_view` |
| registry | `settings.toggle_graph_view` | `config set` / `config unset`: `features.graph_view` |
| registry | `settings.toggle_help_view` | `config set` / `config unset`: `features.help_view` |
| registry | `settings.toggle_import` | `config set` / `config unset`: `features.import` |
| registry | `settings.toggle_outline_view` | `config set` / `config unset`: `features.outline_view` |
| registry | `settings.toggle_subnotes` | `config set` / `config unset`: `features.subnotes` |
| registry | `settings.toggle_tags` | `config set` / `config unset`: `features.tags` |
| registry | `settings.toggle_templates` | `config set` / `config unset`: `features.templates` |
| registry | `settings.toggle_trash` | `config set` / `config unset`: `features.trash` |
| registry | `settings.word_goal` | `config set` / `config unset`: `goals.word_goal` |
| registry | `settings.wrap` | `config set` / `config unset`: `core.preview_wrap`, `editor.soft_wrap` |
| registry | `settings.zen` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| registry | `setup.cancel` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| registry | `setup.finish` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| registry | `setup_wizard` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| registry | `switch_theme` | `config set` / `config unset`: `ui.theme` |
| registry | `templates.edit_folder_variables` | `templates variables get`, `templates variables set`, `templates variables remove` |
| registry | `toggle_notes_layout` | `config set` / `config unset`: `list.default_view` |
| registry | `vault.switch` | `vaults list`, `storage set` — Set the persisted default vault; running sessions remain unchanged. |
| keybind | `bases.back` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `bases.clear` | `bases properties apply` |
| keybind | `bases.command_palette` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `bases.configure` | `bases views set`, `bases views unset`, `bases fields set`, `bases fields unset`, `bases formulas set`, `bases formulas remove` — Saved authoring; popup state is excluded. |
| keybind | `bases.copy` | Excluded — Unsaved buffer: text, clipboard, or setup draft state; publish explicit saved payloads instead. |
| keybind | `bases.edit` | `bases properties apply` |
| keybind | `bases.export` | `bases export` |
| keybind | `bases.first` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `bases.help` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `bases.last` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `bases.move_down` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `bases.move_left` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `bases.move_right` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `bases.move_to_group` | `bases properties apply` |
| keybind | `bases.move_up` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `bases.new_note` | `notes create` |
| keybind | `bases.next_property` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `bases.next_view` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `bases.open` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `bases.open_cover` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `bases.page_down` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `bases.page_up` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `bases.paste` | `bases properties apply` — Explicit values; clipboard state is excluded. |
| keybind | `bases.previous_property` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `bases.previous_view` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `bases.redo` | Excluded — Undo: history belongs to a running session; saved commands use revisions and explicit payloads. |
| keybind | `bases.refresh` | `bases query` |
| keybind | `bases.search` | `bases query` — Use --search; active Find-bar state is excluded. |
| keybind | `bases.select_all` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `bases.toggle_group` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `bases.toggle_select` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `bases.undo` | Excluded — Undo: history belongs to a running session; saved commands use revisions and explicit payloads. |
| keybind | `canvas.add_group` | `canvas nodes add` |
| keybind | `canvas.add_image_node` | `canvas nodes add` |
| keybind | `canvas.add_text_node` | `canvas nodes add` |
| keybind | `canvas.cancel_resize` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `canvas.close_editor` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `canvas.close_editor_alt` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `canvas.confirm_resize` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `canvas.copy_nodes` | Excluded — Unsaved buffer: text, clipboard, or setup draft state; publish explicit saved payloads instead. |
| keybind | `canvas.create_connection` | `canvas edges add` |
| keybind | `canvas.cycle_focus` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `canvas.delete_all_connections` | `canvas edges delete` |
| keybind | `canvas.delete_connection` | `canvas edges delete` |
| keybind | `canvas.delete_node` | `canvas nodes delete` |
| keybind | `canvas.duplicate_nodes` | `canvas nodes add`, `canvas edges add` |
| keybind | `canvas.edit_or_connect` | `canvas nodes update`, `canvas edges add` — Explicit payloads; editor/connection-mode state is excluded. |
| keybind | `canvas.editor_unfocus` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `canvas.help` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `canvas.menu_close` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `canvas.menu_down` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `canvas.menu_select` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `canvas.menu_up` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `canvas.move_down` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `canvas.move_left` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `canvas.move_right` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `canvas.move_up` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `canvas.open_context_menu` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `canvas.paste_nodes` | Excluded — Unsaved buffer: text, clipboard, or setup draft state; publish explicit saved payloads instead. |
| keybind | `canvas.quit` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `canvas.redo` | Excluded — Undo: history belongs to a running session; saved commands use revisions and explicit payloads. |
| keybind | `canvas.rename_cancel` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `canvas.rename_confirm` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `canvas.rename_node` | `canvas nodes update` |
| keybind | `canvas.resize_mode` | `canvas nodes update` |
| keybind | `canvas.save` | `canvas nodes update`, `canvas edges update` — Explicit saved payloads; active buffer flush is excluded. |
| keybind | `canvas.set_color` | `canvas nodes update`, `canvas edges update` |
| keybind | `canvas.toggle_editor_pane` | Excluded — Viewport: pan, zoom, grid, preview, or transient rendering state. |
| keybind | `canvas.toggle_grid` | Excluded — Viewport: pan, zoom, grid, preview, or transient rendering state. |
| keybind | `canvas.toggle_orthogonal` | Excluded — Viewport: pan, zoom, grid, preview, or transient rendering state. |
| keybind | `canvas.undo` | Excluded — Undo: history belongs to a running session; saved commands use revisions and explicit payloads. |
| keybind | `canvas.zoom_fine_in` | Excluded — Viewport: pan, zoom, grid, preview, or transient rendering state. |
| keybind | `canvas.zoom_fine_out` | Excluded — Viewport: pan, zoom, grid, preview, or transient rendering state. |
| keybind | `canvas.zoom_in` | Excluded — Viewport: pan, zoom, grid, preview, or transient rendering state. |
| keybind | `canvas.zoom_out` | Excluded — Viewport: pan, zoom, grid, preview, or transient rendering state. |
| keybind | `draw.color_selector_cancel` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `draw.color_selector_confirm` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `draw.color_selector_down` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `draw.color_selector_up` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `draw.copy` | Excluded — Unsaved buffer: text, clipboard, or setup draft state; publish explicit saved payloads instead. |
| keybind | `draw.help` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `draw.menu_close` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `draw.menu_down` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `draw.menu_select` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `draw.menu_up` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `draw.paste` | Excluded — Unsaved buffer: text, clipboard, or setup draft state; publish explicit saved payloads instead. |
| keybind | `draw.quit` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `draw.redo` | Excluded — Undo: history belongs to a running session; saved commands use revisions and explicit payloads. |
| keybind | `draw.select_cursor_tool` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `draw.select_draw_tool` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `draw.select_erase_tool` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `draw.select_text_tool` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `draw.shape_selector_cancel` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `draw.shape_selector_confirm` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `draw.shape_selector_down` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `draw.shape_selector_up` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `draw.text_editor_cancel` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `draw.text_editor_confirm` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `draw.toggle_color_selector` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `draw.toggle_grid` | Excluded — Viewport: pan, zoom, grid, preview, or transient rendering state. |
| keybind | `draw.toggle_shape_selector` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `draw.undo` | Excluded — Undo: history belongs to a running session; saved commands use revisions and explicit payloads. |
| keybind | `edit.back` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `edit.copy` | Excluded — Unsaved buffer: text, clipboard, or setup draft state; publish explicit saved payloads instead. |
| keybind | `edit.cut` | Excluded — Unsaved buffer: text, clipboard, or setup draft state; publish explicit saved payloads instead. |
| keybind | `edit.cycle_alignment` | `notes properties set` — Set the saved note property text_align; active editor state is excluded. |
| keybind | `edit.cycle_focus` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `edit.delete_next_word` | Excluded — Unsaved buffer: text, clipboard, or setup draft state; publish explicit saved payloads instead. |
| keybind | `edit.delete_word` | Excluded — Unsaved buffer: text, clipboard, or setup draft state; publish explicit saved payloads instead. |
| keybind | `edit.find` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `edit.go_to_line` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `edit.insert_date` | Excluded — Unsaved buffer: text, clipboard, or setup draft state; publish explicit saved payloads instead. |
| keybind | `edit.insert_image_from_file` | `attachments add`, `notes append` — Explicit file input and Markdown link. |
| keybind | `edit.insert_link` | Excluded — Unsaved buffer: text, clipboard, or setup draft state; publish explicit saved payloads instead. |
| keybind | `edit.insert_tab` | Excluded — Unsaved buffer: text, clipboard, or setup draft state; publish explicit saved payloads instead. |
| keybind | `edit.manage_subnotes` | `subnotes list`, `subnotes get`, `subnotes create`, `subnotes replace`, `subnotes delete` — Explicit saved subnotes; manager UI state is excluded. |
| keybind | `edit.move_to_bottom` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `edit.move_to_top` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `edit.next_heading` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `edit.paste` | Excluded — Unsaved buffer: text, clipboard, or setup draft state; publish explicit saved payloads instead. |
| keybind | `edit.paste_image` | `attachments add`, `notes append` — Explicit file input and Markdown link; clipboard state is excluded. |
| keybind | `edit.prev_heading` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `edit.preview_link` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `edit.preview_page_down` | Excluded — Viewport: pan, zoom, grid, preview, or transient rendering state. |
| keybind | `edit.preview_page_up` | Excluded — Viewport: pan, zoom, grid, preview, or transient rendering state. |
| keybind | `edit.redo` | Excluded — Undo: history belongs to a running session; saved commands use revisions and explicit payloads. |
| keybind | `edit.save` | `notes replace`, `bases replace`, `canvas nodes update`, `canvas edges update`, `draw items update` — Explicit saved-data payloads; flushing an active unsaved buffer is excluded. |
| keybind | `edit.select_all` | Excluded — Unsaved buffer: text, clipboard, or setup draft state; publish explicit saved payloads instead. |
| keybind | `edit.toggle_bases` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `edit.toggle_frontmatter` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `edit.toggle_links` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `edit.toggle_markdown_preview` | `config set` / `config unset`: `editor.preview_enabled` |
| keybind | `edit.toggle_mermaid_rendering` | Excluded — Viewport: pan, zoom, grid, preview, or transient rendering state. |
| keybind | `edit.toggle_outline` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `edit.toggle_preview_fullscreen` | Excluded — Viewport: pan, zoom, grid, preview, or transient rendering state. |
| keybind | `edit.toggle_wrap` | `config set` / `config unset`: `core.preview_wrap`, `editor.soft_wrap` |
| keybind | `edit.toggle_zen_mode` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `edit.undo` | Excluded — Undo: history belongs to a running session; saved commands use revisions and explicit payloads. |
| keybind | `global.command_palette` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `graph.auto_fit` | Excluded — Viewport: pan, zoom, grid, preview, or transient rendering state. |
| keybind | `graph.create_connection` | `notes append` — Append an explicit wikilink; graph connection gestures are excluded. |
| keybind | `graph.delete_connection` | `notes replace` — Replace explicit saved content with the selected link removed. |
| keybind | `graph.delete_node` | `notes trash` |
| keybind | `graph.help` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `graph.local_graph` | Excluded — Viewport: pan, zoom, grid, preview, or transient rendering state. |
| keybind | `graph.looking_glass` | Excluded — Viewport: pan, zoom, grid, preview, or transient rendering state. |
| keybind | `graph.menu_close` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `graph.menu_down` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `graph.menu_select` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `graph.menu_up` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `graph.open_context_menu` | Excluded — Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead. |
| keybind | `graph.open_note` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `graph.pan_down` | Excluded — Viewport: pan, zoom, grid, preview, or transient rendering state. |
| keybind | `graph.pan_left` | Excluded — Viewport: pan, zoom, grid, preview, or transient rendering state. |
| keybind | `graph.pan_right` | Excluded — Viewport: pan, zoom, grid, preview, or transient rendering state. |
| keybind | `graph.pan_up` | Excluded — Viewport: pan, zoom, grid, preview, or transient rendering state. |
| keybind | `graph.quit` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `graph.refresh` | `graph nodes`, `graph edges` |
| keybind | `graph.show_group` | Excluded — Viewport: pan, zoom, grid, preview, or transient rendering state. |
| keybind | `graph.toggle_grid` | Excluded — Viewport: pan, zoom, grid, preview, or transient rendering state. |
| keybind | `graph.toggle_legend` | Excluded — Viewport: pan, zoom, grid, preview, or transient rendering state. |
| keybind | `graph.toggle_minimap` | Excluded — Viewport: pan, zoom, grid, preview, or transient rendering state. |
| keybind | `graph.toggle_preview` | Excluded — Viewport: pan, zoom, grid, preview, or transient rendering state. |
| keybind | `graph.toggle_search` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `graph.toggle_status` | Excluded — Viewport: pan, zoom, grid, preview, or transient rendering state. |
| keybind | `graph.zoom_in` | Excluded — Viewport: pan, zoom, grid, preview, or transient rendering state. |
| keybind | `graph.zoom_out` | Excluded — Viewport: pan, zoom, grid, preview, or transient rendering state. |
| keybind | `help.close` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `help.next_tab` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `help.prev_tab` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `help.reroll` | Excluded — Viewport: pan, zoom, grid, preview, or transient rendering state. |
| keybind | `help.scroll_down` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `help.scroll_up` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `help.search` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `list.cancel` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `list.collapse_all` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `list.collapse_folder` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `list.confirm` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `list.create_folder` | `folders create` |
| keybind | `list.create_note` | `notes create` |
| keybind | `list.cycle_focus` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `list.cycle_sort` | `config set` / `config unset`: `list.default_sort_field`, `list.default_sort_order` |
| keybind | `list.delete` | `notes trash`, `folders trash` |
| keybind | `list.duplicate` | `notes copy` |
| keybind | `list.expand_all` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `list.expand_folder` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `list.expand_to_level` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `list.help` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `list.jump_to_bottom` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `list.jump_to_top` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `list.manage_subnotes` | `subnotes list`, `subnotes create`, `subnotes replace`, `subnotes delete` |
| keybind | `list.manage_tags` | `notes tags set` |
| keybind | `list.move_down` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `list.move_left` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `list.move_note` | `notes move` |
| keybind | `list.move_right` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `list.move_to_parent` | `notes move` |
| keybind | `list.move_up` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `list.new_from_template` | `notes create` |
| keybind | `list.open` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `list.open_canvas` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `list.open_command_palette` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `list.open_graph` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `list.open_location` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `list.open_trash` | `trash list`, `trash restore`, `trash purge` |
| keybind | `list.page_down` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `list.page_up` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `list.preview_page_down` | Excluded — Viewport: pan, zoom, grid, preview, or transient rendering state. |
| keybind | `list.preview_page_up` | Excluded — Viewport: pan, zoom, grid, preview, or transient rendering state. |
| keybind | `list.quit` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `list.refresh_notes` | `notes list` |
| keybind | `list.remove_tags_from_selected` | `notes tags remove` |
| keybind | `list.rename` | `notes rename` |
| keybind | `list.rename_folder` | `folders rename` |
| keybind | `list.reverse_cycle_focus` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `list.search` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `list.show_info` | `files get` |
| keybind | `list.toggle_calendar` | `config set` / `config unset`: `features.calendar` |
| keybind | `list.toggle_external_editor` | `config set` / `config unset`: `editor.external_enabled` |
| keybind | `list.toggle_folders_first` | `config set` / `config unset`: `list.folders_first` |
| keybind | `list.toggle_pin` | `notes pin set`, `config set`, `config unset` — Folder pin preferences use list.pinned_folders; note pins use notes pin set. |
| keybind | `list.toggle_preview` | `config set` / `config unset`: `list.preview_enabled` |
| keybind | `list.toggle_preview_fullscreen` | Excluded — Viewport: pan, zoom, grid, preview, or transient rendering state. |
| keybind | `list.toggle_select_item` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `list.toggle_select_mode` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `list.toggle_wrap` | `config set` / `config unset`: `core.preview_wrap`, `editor.soft_wrap` |
| keybind | `outline.back` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `outline.collapse_all` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `outline.expand_all` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `outline.help` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `outline.move_down` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `outline.move_up` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `outline.open` | Excluded — Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope. |
| keybind | `outline.toggle_collapse` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `setup.activate` | Excluded — Unsaved buffer: text, clipboard, or setup draft state; publish explicit saved payloads instead. |
| keybind | `setup.cycle_next` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `setup.cycle_prev` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `setup.down` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| keybind | `setup.finish` | Excluded — Unsaved buffer: text, clipboard, or setup draft state; publish explicit saved payloads instead. |
| keybind | `setup.up` | Excluded — Cursor: movement, selection, expansion, or search within the active view. |
| native saved operation | `calendar.saved_inspection` | `calendar events list`, `calendar events get`, `calendar occurrences`, `calendar collections`, `calendar conflicts list` |
| native saved operation | `calendar.saved_mutations` | `calendar events update`, `calendar events delete`, `calendar links remove`, `calendar conflicts resolve` |
| native saved operation | `canvas.document` | `canvas create`, `canvas get`, `canvas validate`, `canvas export` |
| native saved operation | `canvas.edges` | `canvas edges list`, `canvas edges get`, `canvas edges add`, `canvas edges update`, `canvas edges delete` |
| native saved operation | `canvas.nodes` | `canvas nodes list`, `canvas nodes get`, `canvas nodes add`, `canvas nodes update`, `canvas nodes delete` |
| native saved operation | `draw.document` | `draw create`, `draw get`, `draw validate`, `draw export` |
| native saved operation | `draw.items` | `draw items list`, `draw items get`, `draw items add`, `draw items update`, `draw items delete`, `draw items transform` |
| native saved operation | `folders.pins` | `config set` / `config unset`: `list.pinned_folders` |
| native saved operation | `graph.saved_inspection` | `graph nodes`, `graph edges`, `graph neighbors`, `graph export` |
| native saved operation | `notes.content` | `notes get`, `notes replace`, `notes append` |
| native saved operation | `outline.saved_inspection` | `outline` |
| native saved operation | `tasks.saved_mutations` | `tasks list`, `tasks add`, `tasks update`, `tasks complete`, `tasks reopen`, `tasks delete` |
| native saved operation | `trash.list` | `trash list` |
| native saved operation | `trash.purge` | `trash purge` |
| native saved operation | `trash.restore` | `trash restore` |
<!-- inventory:end -->
