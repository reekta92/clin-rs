//! Inventory gate for saved-data equivalents; this does not replay live UI actions.
use super::Cli;
use crate::keybinds::{
    BasesAction, CanvasAction, DrawAction, EditAction, GlobalAction, GraphAction, HelpAction,
    ListAction, OutlineAction, SetupAction,
};
use clap::CommandFactory;
use std::collections::BTreeSet;
use strum::IntoEnumIterator;

#[derive(Clone, Copy)]
enum Coverage {
    Command(&'static [&'static str], &'static str),
    Config(&'static [&'static str]),
    Excluded(&'static str),
}
use Coverage::{Command, Config, Excluded};

const SESSION: &str =
    "Session: active view, focus, navigation, or popup state; live TUI/IPC is outside scope.";
const CURSOR: &str = "Cursor: movement, selection, expansion, or search within the active view.";
const MENU: &str =
    "Menu: tool selection or confirmation gesture; use explicit saved-data payloads instead.";
const VIEWPORT: &str = "Viewport: pan, zoom, grid, preview, or transient rendering state.";
const BUFFER: &str = "Unsaved buffer: text, clipboard, or setup draft state; publish explicit saved payloads instead.";
const UNDO: &str = "Undo: history belongs to a running session; saved commands use revisions and explicit payloads.";

const REGISTRY: &[(&str, Coverage)] = &[
    ("app.quit", Excluded(SESSION)),
    ("bases.clear", Command(&["bases properties apply"], "")),
    (
        "bases.config.add_group",
        Command(&["bases views set", "bases views unset"], ""),
    ),
    ("bases.config.add_view", Command(&["bases views add"], "")),
    (
        "bases.config.automatic_groups",
        Command(&["bases views set", "bases views unset"], ""),
    ),
    (
        "bases.config.card_width",
        Command(&["bases views set", "bases views unset"], ""),
    ),
    (
        "bases.config.column_summaries",
        Command(&["bases views set", "bases views unset"], ""),
    ),
    (
        "bases.config.column_widths",
        Command(&["bases views set", "bases views unset"], ""),
    ),
    (
        "bases.config.cover",
        Command(&["bases views set", "bases views unset"], ""),
    ),
    ("bases.config.export", Command(&["bases export"], "")),
    (
        "bases.config.formula",
        Command(&["bases formulas set", "bases formulas remove"], ""),
    ),
    (
        "bases.config.global_filter",
        Command(&["bases fields set", "bases fields unset"], ""),
    ),
    (
        "bases.config.group_by",
        Command(&["bases views set", "bases views unset"], ""),
    ),
    (
        "bases.config.group_left",
        Command(&["bases views set", "bases views unset"], ""),
    ),
    (
        "bases.config.group_order",
        Command(&["bases views set", "bases views unset"], ""),
    ),
    (
        "bases.config.group_right",
        Command(&["bases views set", "bases views unset"], ""),
    ),
    (
        "bases.config.hide_group",
        Command(&["bases views set", "bases views unset"], ""),
    ),
    (
        "bases.config.hide_groups",
        Command(&["bases views set", "bases views unset"], ""),
    ),
    (
        "bases.config.image_aspect_ratio",
        Command(&["bases views set", "bases views unset"], ""),
    ),
    (
        "bases.config.image_fit",
        Command(&["bases views set", "bases views unset"], ""),
    ),
    (
        "bases.config.indent_properties",
        Command(&["bases views set", "bases views unset"], ""),
    ),
    (
        "bases.config.kanban_width",
        Command(&["bases views set", "bases views unset"], ""),
    ),
    (
        "bases.config.layout",
        Command(&["bases views set", "bases views unset"], ""),
    ),
    (
        "bases.config.limit",
        Command(&["bases views set", "bases views unset"], ""),
    ),
    (
        "bases.config.markers",
        Command(&["bases views set", "bases views unset"], ""),
    ),
    ("bases.config.new_note", Command(&["notes create"], "")),
    (
        "bases.config.properties",
        Command(&["bases views set", "bases views unset"], ""),
    ),
    (
        "bases.config.property_label",
        Command(&["bases fields set", "bases fields unset"], ""),
    ),
    (
        "bases.config.remove_view",
        Command(&["bases views remove"], ""),
    ),
    (
        "bases.config.rename_view",
        Command(&["bases views set", "bases views unset"], ""),
    ),
    (
        "bases.config.row_height",
        Command(&["bases views set", "bases views unset"], ""),
    ),
    (
        "bases.config.separator",
        Command(&["bases views set", "bases views unset"], ""),
    ),
    (
        "bases.config.sort",
        Command(&["bases views set", "bases views unset"], ""),
    ),
    (
        "bases.config.source",
        Command(&["bases get", "bases replace"], ""),
    ),
    (
        "bases.config.summary",
        Command(&["bases fields set", "bases fields unset"], ""),
    ),
    (
        "bases.config.view_filter",
        Command(&["bases views set", "bases views unset"], ""),
    ),
    ("bases.copy", Excluded(BUFFER)),
    ("bases.create", Command(&["bases create"], "")),
    ("bases.edit", Command(&["bases properties apply"], "")),
    ("bases.export", Command(&["bases export"], "")),
    (
        "bases.move_to_group",
        Command(&["bases properties apply"], ""),
    ),
    ("bases.new_note", Command(&["notes create"], "")),
    ("bases.next_property", Excluded(CURSOR)),
    ("bases.next_view", Excluded(SESSION)),
    ("bases.open_cover", Excluded(SESSION)),
    (
        "bases.paste",
        Command(
            &["bases properties apply"],
            "Explicit values; clipboard state is excluded.",
        ),
    ),
    ("bases.previous_property", Excluded(CURSOR)),
    ("bases.previous_view", Excluded(SESSION)),
    ("bases.redo", Excluded(UNDO)),
    ("bases.refresh", Command(&["bases query"], "")),
    (
        "bases.search",
        Command(
            &["bases query"],
            "Use --search; active Find-bar state is excluded.",
        ),
    ),
    ("bases.select", Excluded(CURSOR)),
    ("bases.select_all", Excluded(CURSOR)),
    ("bases.toggle_group", Excluded(CURSOR)),
    ("bases.undo", Excluded(UNDO)),
    ("calendar.export", Command(&["calendar export"], "")),
    ("calendar.import", Command(&["calendar import"], "")),
    (
        "calendar.manage_note_events",
        Command(
            &[
                "calendar events create",
                "calendar events update",
                "calendar events delete",
                "calendar links add",
                "calendar links remove",
            ],
            "",
        ),
    ),
    ("calendar.new", Command(&["calendar events create"], "")),
    ("calendar.open", Excluded(SESSION)),
    (
        "calendar.schedule_note",
        Command(
            &[
                "calendar events create",
                "calendar links add",
                "notes properties set",
            ],
            "",
        ),
    ),
    ("calendar.sync", Command(&["calendar sync"], "")),
    ("create_canvas", Command(&["canvas create"], "")),
    (
        "document.save",
        Command(
            &[
                "notes replace",
                "bases replace",
                "canvas nodes update",
                "canvas edges update",
                "draw items update",
            ],
            "Explicit saved-data payloads; flushing an active unsaved buffer is excluded.",
        ),
    ),
    ("draw.create", Command(&["draw create"], "")),
    ("editor.frontmatter", Excluded(SESSION)),
    ("editor.insert_date", Excluded(BUFFER)),
    (
        "external_editor.toggle",
        Config(&["editor.external_enabled"]),
    ),
    ("graph.open", Excluded(SESSION)),
    ("help.open", Excluded(SESSION)),
    (
        "info.show",
        Command(
            &["files get"],
            "Saved metadata; popup presentation is excluded.",
        ),
    ),
    (
        "insert.clipboard_append",
        Command(
            &["import clipboard"],
            "Use --append for the exact saved destination.",
        ),
    ),
    (
        "insert.clipboard_new",
        Command(&["import clipboard"], "Create an exact saved destination."),
    ),
    (
        "insert.csv_append",
        Command(
            &["import file"],
            "Use --append for the exact saved destination. CSV/JSON use the native file converter.",
        ),
    ),
    (
        "insert.csv_new",
        Command(
            &["import file"],
            "Create an exact saved destination. CSV/JSON use the native file converter.",
        ),
    ),
    (
        "insert.file_append",
        Command(
            &["import file"],
            "Use --append for the exact saved destination.",
        ),
    ),
    (
        "insert.file_new",
        Command(&["import file"], "Create an exact saved destination."),
    ),
    (
        "insert.json_append",
        Command(
            &["import file"],
            "Use --append for the exact saved destination. CSV/JSON use the native file converter.",
        ),
    ),
    (
        "insert.json_new",
        Command(
            &["import file"],
            "Create an exact saved destination. CSV/JSON use the native file converter.",
        ),
    ),
    (
        "insert.url_append",
        Command(
            &["import url"],
            "Use --append for the exact saved destination.",
        ),
    ),
    (
        "insert.url_new",
        Command(&["import url"], "Create an exact saved destination."),
    ),
    (
        "insert_image_from_file",
        Command(
            &["attachments add", "notes append"],
            "Explicit file input and Markdown link.",
        ),
    ),
    ("keybind.preset", Config(&["core.keybind_preset"])),
    (
        "manage_subnotes_list",
        Command(
            &[
                "subnotes list",
                "subnotes get",
                "subnotes create",
                "subnotes replace",
                "subnotes delete",
            ],
            "Explicit saved subnotes; manager UI state is excluded.",
        ),
    ),
    ("navigation.back", Excluded(SESSION)),
    ("navigation.forward", Excluded(SESSION)),
    ("note.rasterize", Command(&["notes rasterize"], "")),
    ("notes.open", Excluded(SESSION)),
    (
        "ocr.paste",
        Command(
            &["import ocr"],
            "Explicit image file and saved destination; clipboard state is excluded.",
        ),
    ),
    ("outline.open", Excluded(SESSION)),
    (
        "paste_image",
        Command(
            &["attachments add", "notes append"],
            "Explicit file input and Markdown link; clipboard state is excluded.",
        ),
    ),
    ("settings.calendar", Config(&["features.calendar"])),
    (
        "settings.code_line_numbers",
        Config(&["core.code_line_numbers"]),
    ),
    (
        "settings.configure_smart_folders",
        Config(&["list.custom_smart_folders"]),
    ),
    (
        "settings.confirm_delete",
        Config(&["core.confirm_on_delete"]),
    ),
    ("settings.confirm_quit", Config(&["core.confirm_on_quit"])),
    ("settings.cycle_list_density", Config(&["list.density"])),
    (
        "settings.cycle_sort",
        Config(&["list.default_sort_field", "list.default_sort_order"]),
    ),
    ("settings.cycle_week_start", Config(&["list.week_start"])),
    (
        "settings.edit_mode_highlight",
        Config(&["editor.edit_mode_highlight"]),
    ),
    (
        "settings.extended_markdown",
        Config(&["editor.extended_markdown_features"]),
    ),
    ("settings.features", Config(&["features"])),
    (
        "settings.folder_graph_preview",
        Config(&["list.folder_graph_preview"]),
    ),
    ("settings.folders_first", Config(&["list.folders_first"])),
    ("settings.ghost_syntax", Config(&["editor.ghost_syntax"])),
    ("settings.goals", Config(&["features.goals"])),
    (
        "settings.graph_show_legend",
        Config(&["graf.visual.show_legend"]),
    ),
    (
        "settings.graph_show_minimap",
        Config(&["graf.visual.show_minimap"]),
    ),
    (
        "settings.graph_show_orphan",
        Config(&["graf.filter.show_orphan"]),
    ),
    ("settings.hint_bar_style", Config(&["ui.hint_bar_style"])),
    ("settings.icon_mode", Config(&["ui.icon_mode"])),
    ("settings.inline_info", Config(&["list.inline_info"])),
    (
        "settings.layout_edit",
        Config(&[
            "list.preview_width_ratio",
            "list.calendar_height",
            "list.preview_position",
            "list.calendar_position",
            "list.sections",
        ]),
    ),
    (
        "settings.line_numbers",
        Config(&["editor.show_line_numbers"]),
    ),
    ("settings.note_goal", Config(&["goals.note_goal"])),
    (
        "settings.notes_section_tabs",
        Config(&["list.section_tabs"]),
    ),
    ("settings.pinned_on_top", Config(&["list.pinned_on_top"])),
    ("settings.preview_pane", Config(&["list.preview_enabled"])),
    (
        "settings.scrollbar_pan_mode",
        Config(&["ui.scrollbar_pan_mode"]),
    ),
    ("settings.scrollbars", Config(&["ui.scrollbars"])),
    ("settings.show_all_files", Config(&["list.file_extensions"])),
    ("settings.show_file_size", Config(&["list.show_file_size"])),
    (
        "settings.show_hidden_files",
        Config(&["list.show_hidden_files"]),
    ),
    (
        "settings.smart_folders",
        Config(&["features.smart_folders"]),
    ),
    (
        "settings.syntax_highlighting",
        Config(&["core.syntax_highlighting"]),
    ),
    ("settings.tab_icons_only", Config(&["ui.tab_icons_only"])),
    (
        "settings.text_align",
        Command(
            &["notes properties set"],
            "Set the saved note property text_align; active editor state is excluded.",
        ),
    ),
    (
        "settings.toggle_canvas_view",
        Config(&["features.canvas_view"]),
    ),
    ("settings.toggle_draw_view", Config(&["features.draw_view"])),
    (
        "settings.toggle_graph_view",
        Config(&["features.graph_view"]),
    ),
    ("settings.toggle_help_view", Config(&["features.help_view"])),
    ("settings.toggle_import", Config(&["features.import"])),
    (
        "settings.toggle_outline_view",
        Config(&["features.outline_view"]),
    ),
    ("settings.toggle_subnotes", Config(&["features.subnotes"])),
    ("settings.toggle_tags", Config(&["features.tags"])),
    ("settings.toggle_templates", Config(&["features.templates"])),
    ("settings.toggle_trash", Config(&["features.trash"])),
    ("settings.word_goal", Config(&["goals.word_goal"])),
    (
        "settings.wrap",
        Config(&["core.preview_wrap", "editor.soft_wrap"]),
    ),
    ("settings.zen", Excluded(SESSION)),
    ("setup.cancel", Excluded(SESSION)),
    ("setup.finish", Excluded(SESSION)),
    ("setup_wizard", Excluded(SESSION)),
    ("switch_theme", Config(&["ui.theme"])),
    (
        "templates.edit_folder_variables",
        Command(
            &[
                "templates variables get",
                "templates variables set",
                "templates variables remove",
            ],
            "",
        ),
    ),
    ("toggle_notes_layout", Config(&["list.default_view"])),
    (
        "vault.switch",
        Command(
            &["vaults list", "storage set"],
            "Set the persisted default vault; running sessions remain unchanged.",
        ),
    ),
];

fn global(action: GlobalAction) -> Coverage {
    match action {
        GlobalAction::CommandPalette => Excluded(SESSION),
    }
}

fn list(action: ListAction) -> Coverage {
    match action {
        ListAction::MoveUp
        | ListAction::MoveDown
        | ListAction::MoveLeft
        | ListAction::MoveRight
        | ListAction::CollapseFolder
        | ListAction::ExpandFolder
        | ListAction::Search
        | ListAction::JumpToTop
        | ListAction::JumpToBottom
        | ListAction::PageUp
        | ListAction::PageDown
        | ListAction::ToggleSelectMode
        | ListAction::ToggleSelectItem
        | ListAction::CollapseAll
        | ListAction::ExpandAll
        | ListAction::ExpandToLevel => Excluded(CURSOR),
        ListAction::Open
        | ListAction::Quit
        | ListAction::Help
        | ListAction::OpenLocation
        | ListAction::CycleFocus
        | ListAction::ReverseCycleFocus
        | ListAction::Confirm
        | ListAction::Cancel
        | ListAction::OpenCommandPalette
        | ListAction::OpenGraph
        | ListAction::OpenCanvas => Excluded(SESSION),
        ListAction::Delete => Command(&["notes trash", "folders trash"], ""),
        ListAction::ToggleExternalEditor => Config(&["editor.external_enabled"]),
        ListAction::NewFromTemplate | ListAction::CreateNote => Command(&["notes create"], ""),
        ListAction::CreateFolder => Command(&["folders create"], ""),
        ListAction::RenameFolder => Command(&["folders rename"], ""),
        ListAction::MoveNote | ListAction::MoveToParent => Command(&["notes move"], ""),
        ListAction::ManageTags => Command(&["notes tags set"], ""),
        ListAction::RemoveTagsFromSelected => Command(&["notes tags remove"], ""),
        ListAction::Rename => Command(&["notes rename"], ""),
        ListAction::Duplicate => Command(&["notes copy"], ""),
        ListAction::TogglePin => Command(
            &["notes pin set", "config set", "config unset"],
            "Folder pin preferences use list.pinned_folders; note pins use notes pin set.",
        ),
        ListAction::CycleSort => Config(&["list.default_sort_field", "list.default_sort_order"]),
        ListAction::OpenTrash => Command(&["trash list", "trash restore", "trash purge"], ""),
        ListAction::TogglePreview => Config(&["list.preview_enabled"]),
        ListAction::TogglePreviewFullscreen
        | ListAction::PreviewPageUp
        | ListAction::PreviewPageDown => Excluded(VIEWPORT),
        ListAction::ToggleWrap => Config(&["core.preview_wrap", "editor.soft_wrap"]),
        ListAction::ToggleCalendar => Config(&["features.calendar"]),
        ListAction::ToggleFoldersFirst => Config(&["list.folders_first"]),
        ListAction::RefreshNotes => Command(&["notes list"], ""),
        ListAction::ManageSubnotes => Command(
            &[
                "subnotes list",
                "subnotes create",
                "subnotes replace",
                "subnotes delete",
            ],
            "",
        ),
        ListAction::ShowInfo => Command(&["files get"], ""),
    }
}

fn edit(action: EditAction) -> Coverage {
    match action {
        EditAction::Back
        | EditAction::CycleFocus
        | EditAction::ToggleFrontmatter
        | EditAction::ToggleZenMode
        | EditAction::ToggleOutline
        | EditAction::ToggleLinks
        | EditAction::ToggleBases
        | EditAction::PreviewLink => Excluded(SESSION),
        EditAction::InsertTab
        | EditAction::SelectAll
        | EditAction::Copy
        | EditAction::Cut
        | EditAction::Paste
        | EditAction::DeleteWord
        | EditAction::DeleteNextWord
        | EditAction::InsertDate
        | EditAction::InsertLink => Excluded(BUFFER),
        EditAction::Undo | EditAction::Redo => Excluded(UNDO),
        EditAction::MoveToTop
        | EditAction::MoveToBottom
        | EditAction::Find
        | EditAction::GoToLine
        | EditAction::NextHeading
        | EditAction::PrevHeading => Excluded(CURSOR),
        EditAction::ToggleMarkdownPreview => Config(&["editor.preview_enabled"]),
        EditAction::ToggleMermaidRendering
        | EditAction::TogglePreviewFullscreen
        | EditAction::PreviewPageUp
        | EditAction::PreviewPageDown => Excluded(VIEWPORT),
        EditAction::ToggleWrap => Config(&["core.preview_wrap", "editor.soft_wrap"]),
        EditAction::ManageSubnotes => Command(
            &[
                "subnotes list",
                "subnotes get",
                "subnotes create",
                "subnotes replace",
                "subnotes delete",
            ],
            "Explicit saved subnotes; manager UI state is excluded.",
        ),
        EditAction::PasteImage => Command(
            &["attachments add", "notes append"],
            "Explicit file input and Markdown link; clipboard state is excluded.",
        ),
        EditAction::InsertImageFromFile => Command(
            &["attachments add", "notes append"],
            "Explicit file input and Markdown link.",
        ),
        EditAction::Save => Command(
            &[
                "notes replace",
                "bases replace",
                "canvas nodes update",
                "canvas edges update",
                "draw items update",
            ],
            "Explicit saved-data payloads; flushing an active unsaved buffer is excluded.",
        ),
        EditAction::CycleAlignment => Command(
            &["notes properties set"],
            "Set the saved note property text_align; active editor state is excluded.",
        ),
    }
}

fn help(action: HelpAction) -> Coverage {
    match action {
        HelpAction::Close => Excluded(SESSION),
        HelpAction::ScrollUp
        | HelpAction::ScrollDown
        | HelpAction::NextTab
        | HelpAction::PrevTab
        | HelpAction::Search => Excluded(CURSOR),
        HelpAction::Reroll => Excluded(VIEWPORT),
    }
}

fn graph(action: GraphAction) -> Coverage {
    match action {
        GraphAction::Quit | GraphAction::OpenNote | GraphAction::Help => Excluded(SESSION),
        GraphAction::PanUp
        | GraphAction::PanDown
        | GraphAction::PanLeft
        | GraphAction::PanRight
        | GraphAction::ZoomIn
        | GraphAction::ZoomOut
        | GraphAction::AutoFit
        | GraphAction::ToggleMinimap
        | GraphAction::ToggleLegend
        | GraphAction::ToggleGrid
        | GraphAction::ToggleStatus
        | GraphAction::TogglePreview
        | GraphAction::LocalGraph
        | GraphAction::ShowGroup
        | GraphAction::LookingGlass => Excluded(VIEWPORT),
        GraphAction::ToggleSearch => Excluded(CURSOR),
        GraphAction::Refresh => Command(&["graph nodes", "graph edges"], ""),
        GraphAction::OpenContextMenu
        | GraphAction::MenuClose
        | GraphAction::MenuUp
        | GraphAction::MenuDown
        | GraphAction::MenuSelect => Excluded(MENU),
        GraphAction::CreateConnection => Command(
            &["notes append"],
            "Append an explicit wikilink; graph connection gestures are excluded.",
        ),
        GraphAction::DeleteConnection => Command(
            &["notes replace"],
            "Replace explicit saved content with the selected link removed.",
        ),
        GraphAction::DeleteNode => Command(&["notes trash"], ""),
    }
}

fn draw(action: DrawAction) -> Coverage {
    match action {
        DrawAction::Quit | DrawAction::Help => Excluded(SESSION),
        DrawAction::SelectCursorTool
        | DrawAction::SelectDrawTool
        | DrawAction::ToggleShapeSelector
        | DrawAction::SelectTextTool
        | DrawAction::SelectEraseTool
        | DrawAction::ShapeSelectorUp
        | DrawAction::ShapeSelectorDown
        | DrawAction::ShapeSelectorConfirm
        | DrawAction::ShapeSelectorCancel
        | DrawAction::ToggleColorSelector
        | DrawAction::ColorSelectorUp
        | DrawAction::ColorSelectorDown
        | DrawAction::ColorSelectorConfirm
        | DrawAction::ColorSelectorCancel
        | DrawAction::TextEditorConfirm
        | DrawAction::TextEditorCancel
        | DrawAction::MenuClose
        | DrawAction::MenuUp
        | DrawAction::MenuDown
        | DrawAction::MenuSelect => Excluded(MENU),
        DrawAction::Copy | DrawAction::Paste => Excluded(BUFFER),
        DrawAction::Undo | DrawAction::Redo => Excluded(UNDO),
        DrawAction::ToggleGrid => Excluded(VIEWPORT),
    }
}

fn canvas(action: CanvasAction) -> Coverage {
    match action {
        CanvasAction::Quit | CanvasAction::CycleFocus | CanvasAction::Help => Excluded(SESSION),
        CanvasAction::Undo | CanvasAction::Redo => Excluded(UNDO),
        CanvasAction::Save => Command(
            &["canvas nodes update", "canvas edges update"],
            "Explicit saved payloads; active buffer flush is excluded.",
        ),
        CanvasAction::ZoomFineIn
        | CanvasAction::ZoomFineOut
        | CanvasAction::ZoomIn
        | CanvasAction::ZoomOut
        | CanvasAction::ToggleGrid
        | CanvasAction::ToggleOrthogonal
        | CanvasAction::ToggleEditorPane => Excluded(VIEWPORT),
        CanvasAction::MoveLeft
        | CanvasAction::MoveRight
        | CanvasAction::MoveUp
        | CanvasAction::MoveDown => Excluded(CURSOR),
        CanvasAction::EditOrConnect => Command(
            &["canvas nodes update", "canvas edges add"],
            "Explicit payloads; editor/connection-mode state is excluded.",
        ),
        CanvasAction::OpenContextMenu
        | CanvasAction::RenameConfirm
        | CanvasAction::RenameCancel
        | CanvasAction::MenuClose
        | CanvasAction::MenuUp
        | CanvasAction::MenuDown
        | CanvasAction::MenuSelect
        | CanvasAction::CloseEditor
        | CanvasAction::CloseEditorAlt
        | CanvasAction::ConfirmResize
        | CanvasAction::CancelResize
        | CanvasAction::EditorUnfocus => Excluded(MENU),
        CanvasAction::CreateConnection => Command(&["canvas edges add"], ""),
        CanvasAction::DeleteConnection | CanvasAction::DeleteAllConnections => {
            Command(&["canvas edges delete"], "")
        }
        CanvasAction::RenameNode | CanvasAction::ResizeMode => {
            Command(&["canvas nodes update"], "")
        }
        CanvasAction::CopyNodes | CanvasAction::PasteNodes => Excluded(BUFFER),
        CanvasAction::DuplicateNodes => Command(&["canvas nodes add", "canvas edges add"], ""),
        CanvasAction::SetColor => Command(&["canvas nodes update", "canvas edges update"], ""),
        CanvasAction::DeleteNode => Command(&["canvas nodes delete"], ""),
        CanvasAction::AddTextNode | CanvasAction::AddGroup | CanvasAction::AddImageNode => {
            Command(&["canvas nodes add"], "")
        }
    }
}

fn outline(action: OutlineAction) -> Coverage {
    match action {
        OutlineAction::MoveUp
        | OutlineAction::MoveDown
        | OutlineAction::ToggleCollapse
        | OutlineAction::ExpandAll
        | OutlineAction::CollapseAll => Excluded(CURSOR),
        OutlineAction::Open | OutlineAction::Back | OutlineAction::Help => Excluded(SESSION),
    }
}

fn bases(action: BasesAction) -> Coverage {
    match action {
        BasesAction::Back
        | BasesAction::Help
        | BasesAction::Open
        | BasesAction::NextView
        | BasesAction::PreviousView
        | BasesAction::CommandPalette
        | BasesAction::OpenCover => Excluded(SESSION),
        BasesAction::MoveUp
        | BasesAction::MoveDown
        | BasesAction::MoveLeft
        | BasesAction::MoveRight
        | BasesAction::PageUp
        | BasesAction::PageDown
        | BasesAction::First
        | BasesAction::Last
        | BasesAction::ToggleSelect
        | BasesAction::SelectAll
        | BasesAction::ToggleGroup
        | BasesAction::PreviousProperty
        | BasesAction::NextProperty => Excluded(CURSOR),
        BasesAction::Refresh => Command(&["bases query"], ""),
        BasesAction::Edit | BasesAction::Clear | BasesAction::MoveToGroup => {
            Command(&["bases properties apply"], "")
        }
        BasesAction::Copy => Excluded(BUFFER),
        BasesAction::Paste => Command(
            &["bases properties apply"],
            "Explicit values; clipboard state is excluded.",
        ),
        BasesAction::Undo | BasesAction::Redo => Excluded(UNDO),
        BasesAction::Configure => Command(
            &[
                "bases views set",
                "bases views unset",
                "bases fields set",
                "bases fields unset",
                "bases formulas set",
                "bases formulas remove",
            ],
            "Saved authoring; popup state is excluded.",
        ),
        BasesAction::NewNote => Command(&["notes create"], ""),
        BasesAction::Export => Command(&["bases export"], ""),
        BasesAction::Search => Command(
            &["bases query"],
            "Use --search; active Find-bar state is excluded.",
        ),
    }
}

fn setup(action: SetupAction) -> Coverage {
    match action {
        SetupAction::Up | SetupAction::Down | SetupAction::CycleNext | SetupAction::CyclePrev => {
            Excluded(CURSOR)
        }
        SetupAction::Activate | SetupAction::Finish => Excluded(BUFFER),
    }
}

const NATIVE_SAVED: &[(&str, Coverage)] = &[
    (
        "calendar.saved_inspection",
        Command(
            &[
                "calendar events list",
                "calendar events get",
                "calendar occurrences",
                "calendar collections",
                "calendar conflicts list",
            ],
            "",
        ),
    ),
    (
        "calendar.saved_mutations",
        Command(
            &[
                "calendar events update",
                "calendar events delete",
                "calendar links remove",
                "calendar conflicts resolve",
            ],
            "",
        ),
    ),
    (
        "canvas.document",
        Command(
            &[
                "canvas create",
                "canvas get",
                "canvas validate",
                "canvas export",
            ],
            "",
        ),
    ),
    (
        "canvas.edges",
        Command(
            &[
                "canvas edges list",
                "canvas edges get",
                "canvas edges add",
                "canvas edges update",
                "canvas edges delete",
            ],
            "",
        ),
    ),
    (
        "canvas.nodes",
        Command(
            &[
                "canvas nodes list",
                "canvas nodes get",
                "canvas nodes add",
                "canvas nodes update",
                "canvas nodes delete",
            ],
            "",
        ),
    ),
    (
        "draw.document",
        Command(
            &["draw create", "draw get", "draw validate", "draw export"],
            "",
        ),
    ),
    (
        "draw.items",
        Command(
            &[
                "draw items list",
                "draw items get",
                "draw items add",
                "draw items update",
                "draw items delete",
                "draw items transform",
            ],
            "",
        ),
    ),
    ("folders.pins", Config(&["list.pinned_folders"])),
    (
        "graph.saved_inspection",
        Command(
            &[
                "graph nodes",
                "graph edges",
                "graph neighbors",
                "graph export",
            ],
            "",
        ),
    ),
    (
        "notes.content",
        Command(&["notes get", "notes replace", "notes append"], ""),
    ),
    ("outline.saved_inspection", Command(&["outline"], "")),
    (
        "tasks.saved_mutations",
        Command(
            &[
                "tasks list",
                "tasks add",
                "tasks update",
                "tasks complete",
                "tasks reopen",
                "tasks delete",
            ],
            "",
        ),
    ),
    ("trash.list", Command(&["trash list"], "")),
    ("trash.purge", Command(&["trash purge"], "")),
    ("trash.restore", Command(&["trash restore"], "")),
];

fn keybind_rows() -> Vec<(String, Coverage)> {
    fn add<A: serde::Serialize>(
        rows: &mut Vec<(String, Coverage)>,
        scope: &str,
        actions: impl IntoIterator<Item = A>,
        classify: impl Fn(A) -> Coverage,
    ) {
        for action in actions {
            let name = serde_json::to_value(&action).unwrap();
            rows.push((
                format!("{scope}.{}", name.as_str().unwrap()),
                classify(action),
            ));
        }
    }
    let mut rows = Vec::new();
    add(&mut rows, "global", [GlobalAction::CommandPalette], global);
    add(&mut rows, "list", ListAction::iter(), list);
    add(&mut rows, "edit", EditAction::iter(), edit);
    add(&mut rows, "help", HelpAction::iter(), help);
    add(&mut rows, "graph", GraphAction::iter(), graph);
    add(&mut rows, "draw", DrawAction::iter(), draw);
    add(&mut rows, "canvas", CanvasAction::iter(), canvas);
    add(&mut rows, "outline", OutlineAction::iter(), outline);
    add(&mut rows, "bases", BasesAction::iter(), bases);
    add(&mut rows, "setup", SetupAction::iter(), setup);
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    rows
}

fn command_leaves(command: &clap::Command, prefix: &str, leaves: &mut BTreeSet<String>) {
    for child in command.get_subcommands() {
        let path = if prefix.is_empty() {
            child.get_name().to_owned()
        } else {
            format!("{prefix} {}", child.get_name())
        };
        if child.get_subcommands().next().is_none() {
            leaves.insert(path);
        } else {
            command_leaves(child, &path, leaves);
        }
    }
}

#[test]
fn every_registry_action_has_an_explicit_saved_mapping_or_exclusion() {
    let actual: BTreeSet<_> = crate::actions::get_all_actions()
        .iter()
        .map(|action| action.id().into_owned())
        .collect();
    let expected: BTreeSet<_> = REGISTRY.iter().map(|(id, _)| (*id).to_owned()).collect();
    assert_eq!(
        actual.len(),
        crate::actions::get_all_actions().len(),
        "duplicate registry IDs"
    );
    assert_eq!(expected.len(), REGISTRY.len(), "duplicate inventory IDs");
    assert_eq!(
        actual, expected,
        "update the explicit coverage table for changed registry actions"
    );
}

#[test]
fn all_typed_keybinding_scopes_participate_in_the_gate() {
    let configured = serde_json::to_value(crate::keybinds::KeybindsToml::default()).unwrap();
    let expected: BTreeSet<_> = configured.as_object().unwrap().keys().cloned().collect();
    let actual: BTreeSet<_> = keybind_rows()
        .iter()
        .map(|(id, _)| id.split_once('.').unwrap().0.to_owned())
        .collect();
    assert_eq!(
        actual, expected,
        "classify any newly added keybinding scope"
    );
}

#[test]
fn mapped_commands_are_real_clap_leaves_and_config_keys_are_typed() {
    let mut leaves = BTreeSet::new();
    command_leaves(&Cli::command(), "", &mut leaves);
    let mut config = crate::config::ClinConfig::default();
    // Empty custom-folder arrays are omitted by serialization.
    config.list.custom_smart_folders =
        serde_json::from_value(serde_json::json!([{"name": "coverage"}])).unwrap();
    let config = serde_json::to_value(config).unwrap();
    let keybinds = keybind_rows();
    for (id, coverage) in REGISTRY
        .iter()
        .chain(NATIVE_SAVED)
        .map(|(id, coverage)| (*id, *coverage))
        .chain(
            keybinds
                .iter()
                .map(|(id, coverage)| (id.as_str(), *coverage)),
        )
    {
        match coverage {
            Command(paths, _) => {
                assert!(!paths.is_empty(), "{id}: missing command mapping");
                for path in paths {
                    assert!(leaves.contains(*path), "{id}: absent Clap leaf {path}");
                }
            }
            Config(keys) => {
                assert!(leaves.contains("config set") && leaves.contains("config unset"));
                assert!(!keys.is_empty(), "{id}: missing config key");
                for key in keys {
                    assert!(
                        key.split('.')
                            .try_fold(&config, |value, key| value.get(key))
                            .is_some(),
                        "{id}: unknown typed config key {key}"
                    );
                }
            }
            Excluded(reason) => assert!(!reason.trim().is_empty(), "{id}: unexplained exclusion"),
        }
    }
}

fn describe(coverage: Coverage) -> String {
    fn quoted(values: &[&str]) -> String {
        values
            .iter()
            .map(|value| format!("`{value}`"))
            .collect::<Vec<_>>()
            .join(", ")
    }
    match coverage {
        Command(paths, "") => quoted(paths),
        Command(paths, note) => format!("{} — {note}", quoted(paths)),
        Config(keys) => format!("`config set` / `config unset`: {}", quoted(keys)),
        Excluded(reason) => format!("Excluded — {reason}"),
    }
}

#[test]
fn coverage_document_matches_the_exhaustive_inventory() {
    let mut expected = String::from(
        "| Source | Action | Saved-data equivalent or exclusion |\n| --- | --- | --- |\n",
    );
    for (id, coverage) in REGISTRY {
        expected.push_str(&format!(
            "| registry | `{id}` | {} |\n",
            describe(*coverage)
        ));
    }
    for (id, coverage) in keybind_rows() {
        expected.push_str(&format!("| keybind | `{id}` | {} |\n", describe(coverage)));
    }
    for (id, coverage) in NATIVE_SAVED {
        expected.push_str(&format!(
            "| native saved operation | `{id}` | {} |\n",
            describe(*coverage)
        ));
    }
    let document = include_str!("../../docs/CLI_ACTION_COVERAGE.md").replace("\r\n", "\n");
    let actual = document
        .split_once("<!-- inventory:start -->\n")
        .unwrap()
        .1
        .split_once("<!-- inventory:end -->")
        .unwrap()
        .0;
    assert_eq!(
        actual, expected,
        "update the checked-in coverage document when mappings change"
    );
}
