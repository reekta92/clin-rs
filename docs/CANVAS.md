# Canvas View (Pinstar)

Technical docs for the pinstar canvas module — an Obsidian-compatible node/edge canvas with interactive TUI rendering.

---

## Overview

The canvas view provides an infinite 2D space for visual note mapping. Users can place text nodes, link to files/URLs, group nodes, and connect them with edges. Canvas files use the `.canvas` extension and follow Obsidian's canvas JSON schema for compatibility.

**Source:** upstream [`pinstar`](https://github.com/reekta92/pinstar) crate (registry version locked in `Cargo.lock`, `images` and `mermaid-preview` features) — clin integrates it through `src/pinstar_adapter.rs` (`PinstarPlugin`), which owns clin keybinds, host status integration, the image file dialog, the system clipboard and per-vault preferences. Canvas engine modules (`state`, `input`, `render`, `data`, plus `formats` for Mermaid/DOT/PlantUML) live in the upstream crate. For local compatibility checks, use `python3 scripts/check_upstream.py ../pinstar` from the Clin root; this tests the candidate without changing Clin's manifest or lockfile. See [checking upstream libraries](../CONTRIBUTING.md#checking-upstream-libraries).

---

## File Format

`.base` file nodes and text nodes containing `![[File.base#View]]` or fenced
`base` definitions render live native Bases regions within visible node bounds.
Click a region to use its row/property controls. Esc returns Canvas focus; the
Bases palette binding expands it into the full view with a return path.
Inline configuration edits use a guarded, exact JSON text-string replacement;
save unsaved node text first. See [BASES.md](BASES.md).

Canvas files are JSON with a `.canvas` extension. Schema:

```json
{
  "nodes": [
    { "type": "text",   "id": "...", "x": 0, "y": 0, "width": 200, "height": 100, "text": "...",              "color": "#ff0000" },
    { "type": "file",   "id": "...", "x": 0, "y": 0, "width": 200, "height": 100, "file": "...",              "color": "#00ff00" },
    { "type": "link",   "id": "...", "x": 0, "y": 0, "width": 200, "height": 100, "url": "...",               "color": "#0000ff" },
    { "type": "group",  "id": "...", "x": 0, "y": 0, "width": 200, "height": 100, "label": "...", "color": "#888888" }
  ],
  "edges": [
    { "id": "...", "fromNode": "...", "fromSide": "right", "toNode": "...", "toSide": "left", "label": "...", "color": "#cccccc" }
  ]
}
```

### Node Types

| Type | Struct | Description |
|---|---|---|
| `text` | `TextNode` | Inline text displayed in a floating box |
| `file` | `FileNode` | References a note file by path; opens on activation |
| `link` | `LinkNode` | URL link; opens on activation |
| `group` | `GroupNode` | Container with label; visually groups child nodes |
| `image` | `FileNode` | References an image file by path (rendered as a `file` type node in JSON); renders using terminal graphics (Sixel/Kitty) if supported, or as a filled block/icon placeholder |

All nodes share fields: `id` (string; clin creates UUIDs), `x`, `y`, `width`, `height`, `color` (optional color string). Text/file/link nodes also support an optional `title`; text nodes support `shape` (`rectangle`, `diamond`, `circle`, `cylinder`, `stadium`). Canvas data adds `orientation` (`topDown`, `leftRight`, `rightLeft`, `downTop`).

### Edge Schema

`CanvasEdge` connects two nodes:

```rust
pub struct CanvasEdge {
    pub id: String,
    pub from_node: String,
    pub from_side: Option<String>,   // "top", "right", "bottom", "left"
    pub to_node: String,
    pub to_side: Option<String>,
    pub label: Option<String>,
    pub color: Option<String>,
    pub style: EdgeStyle, // solid (default), dashed, dotted, thick
}
```

### Obsidian Compatibility

The four node types and common node/edge fields follow Obsidian's JSON Canvas format. Image nodes are `file` nodes, not a fifth serialized type. Pinstar adds titles, text-node shapes, orientation, and edge styles.

Compatibility is not a guarantee of lossless round-tripping every Obsidian property: the typed schema does not retain arbitrary unknown fields (for example unsupported edge-end or group-background properties). Back up externally authored canvas files before editing them in clin.

---

## Interaction Model

```
┌─────────────────────────────────────────────────────────┐
│  Canvas (infinite, zoomable, pannable)                  │
│                                                         │
│  ┌──────────┐         ┌──────────┐                      │
│  │ Text A   │◄────────│ File B   │                      │
│  │(selected)│  edge   │          │                      │
│  └──────────┘         └──────────┘                      │
│                                                         │
│              ┌──────────────┐                           │
│              │ Group        │                           │
│              │   ┌────────┐ │  ┌───────┐                │
│              │   │ Link C │ │  │ Text D│                │
│              │   └────────┘ │  └───────┘                │
│              └──────────────┘                           │
└─────────────────────────────────────────────────────────┘
```

### Mouse

| Action | Gesture |
|---|---|
| Select node | Left-click on node |
| Rectangle-select nodes | Right-click-drag |
| Move node | Left-click-drag on node body |
| Pan canvas | Left-click-drag on empty space or middle-click-drag |
| Zoom | Scroll wheel (zooms to cursor) |
| Resize node | Drag bottom-right corner handle |
| Context menu | Right-click on node or empty space |
| Edit text | Double-click text node |
| Create edge | Right-click node → "Create Connection" → click target node |

### Keyboard

| Key | Action |
|---|---|
| Arrow keys | Directional node selection |
| `+` / `-` | Zoom in / out |
| `a` | Open context menu (add node / edge) |
| `Enter` | Edit selected text node |
| `y` / `v` | Copy / paste selected node(s) and internal edges |
| `u` | Duplicate selected node(s) and internal edges |
| `x` | Delete selected node(s) |
| `d` | Start connection deletion |
| `Esc` | Deselect / exit canvas |
| `Ctrl+S` | Save canvas |
| `Shift+G` | Toggle grid |
| `Ctrl+e` | Show/hide raw JSON editor pane |
| `Tab` / `Shift+Tab` | Cycle focus between visible panes |
| `Ctrl+z` / `Ctrl+y` | Undo / redo |
| `?` / `F1` | Open help |

---

## Key Types

### `PinstarState`

The main state struct for the canvas view:

```rust
pub struct PinstarState {
    pub path: PathBuf,
    pub data: CanvasData,
    pub viewport_x: f64,
    pub viewport_y: f64,
    pub zoom: f64,
    pub selection: Selection<String>,
    pub selected_edge_id: Option<String>,
    pub floating_editor: Option<TextArea<'static>>,
    pub raw_editor: TextArea<'static>,
    pub editor_focus: bool,
    pub context_menu: Option<PinstarContextMenu>,
    pub connection_source_id: Option<String>,
    pub resizing_node_id: Option<String>,
    pub is_dragging_resize_handle: bool,
    pub deleting_connection_source_id: Option<String>,
    pub show_editor_pane: bool,
    pub drag_captured_nodes: HashSet<String>,
    pub show_grid: bool,
    pub mouse_selecting: bool,
    pub mouse_dragged: bool,
    pub help_requested: bool,
    // ...
}
```

### `PinstarContextMenu`

```rust
pub struct PinstarContextMenu {
    pub x: u16,
    pub y: u16,
    pub selected: usize,
    pub items: Vec<MenuItemSpec>,
    pub menu_type: PinstarMenuType,  // Canvas, Editor, ColorPicker
}
```

---

## Data Flow

```
Storage::list_note_ids()
    └─ discovers *.canvas files
        └─ PinstarState::load(path) -> reads JSON
            └─ CanvasData deserialized from serde_json
                │
User interacts → PinstarState mutated
    │
PinstarState::save() -> serialize JSON
    └─ adapter save handler -> Storage::replace_document()
         └─ baseline/read-only checks, permission-preserving atomic replacement
```

Failed saves retain the live model and report the error. External edits already
present at the save check reject replacement. Do not rely on Clin's cooperative
lock to coordinate another editor; see [save guarantees](UPGRADING.md#safe-note-saving).

### View Lifecycle

Canvas is an `OverlayView` owned by `App` (see [ARCHITECTURE.md](ARCHITECTURE.md)):

```
User enters Canvas view
  ├─ Plugin created: PinstarPlugin::new_in_storage(..., storage)
  ├─ Owned by App as Option<PinstarPlugin>
  ├─ overlay_render() called from draw_ui() each frame
  ├─ Events dispatched to overlay_handle_event()
  │     └─ returns OverlayResult::{Continue, Exit}
  └─ On Exit:
       ├─ reject unfinished interactions
       ├─ save_for_navigation() retries the guarded save
       └─ after success: state = None; restore return_mode
```

---

## Rendering

Rendering happens in the upstream `pinstar` crate (`draw_pinstar_view`); Clin renders the shared header/footer outside the engine canvas rectangle. The canvas uses:

- **Braille markers** (`ratatui::symbols::braille`) for node shapes and edge lines
- **half-block** characters for dense rendering
- Viewport transform: screen coordinates = (world - viewport) * zoom
- Nodes are drawn as bordered rectangles with type-specific labels
- Edges are drawn as lines between node centers at specified sides
- Upstream grid is drawn when `show_grid` is enabled
- Context menu renders as a popup at cursor position
- Floating text editor renders within the selected text node area
- Raw JSON editor is shown/hidden with `Ctrl+e`; `Tab` changes focus — full TextArea with entire canvas JSON

---

## Connection with Other Systems

- [ARCHITECTURE.md](ARCHITECTURE.md) — overall state machine and event loop
- [COMMAND_PALETTE.md](COMMAND_PALETTE.md) — `CreateCanvasAction` (palette → Create Canvas Map)
- [ARCHITECTURE.md](ARCHITECTURE.md) — data flow and storage overview

Guarded inline Bases writes reload the containing Canvas and clear its ordinary
undo/redo snapshots, which predate the replacement. Use Bases undo/redo for those
writes. Finish and save pending raw, floating-editor, rename, resize, or drag edits
before writing inline configuration. Invalid raw input stays in the editor.
