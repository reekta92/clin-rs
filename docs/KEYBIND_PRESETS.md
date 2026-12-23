# Keybind Presets

This document details the navigation keybind presets available in clin-rs: Helix, Vim, and Emacs.

These presets apply to all navigation surfaces throughout the application (such as the main notes list, help view, graph view, and canvas), but **never affect text-input surfaces** (such as the note body editor, note title editor, search boxes, templates, tag managers, and popups).

**Command palette:** `Ctrl+Space` and `F6` work in all ten views under every shipped preset. Remap `[global] command_palette` in the active preset file, including multi-key sequences. View bindings take priority over colliding global shortcut strokes. Notes/Bases aliases remain available; `Ctrl+p` keeps its existing editor and Emacs behavior. Palette body insertion requires editor Body focus. Modal dialogs and active gestures block opening.

---

## Configuration

Set the preset under `[core]` in the active configuration file; `clin config path` prints its path. Keybind files are stored at `<config-dir>/keybinds/<preset>.toml`.

Use `clin keybinds get/export/set/reset` for automation; `--preset default|helix|vim|emacs` selects a file without changing the active preset. `keybinds set SCOPE ACTION` with no key combinations writes an explicit empty override and disables that action. Reset requires `--yes`. See [CLI keybindings](CLI.md#keybindings).

```toml
[core]
# Choose from: "default", "helix", "vim", "emacs"
keybind_preset = "helix"

# Explicitly enable sequences. Presets containing sequences enable them automatically,
# including the default preset's Ctrl+g image commands.
enable_key_sequences = true
```

---

## Preset Mappings

### Helix Preset

Helix style mappings rely on the `Space` key as a leader key for application-level commands, and application navigation.

| View | Action | Key Sequence |
|---|---|---|
| List | Move Up | `k` / `Up` |
| List | Move Down | `j` / `Down` |
| List | Move Left | `h` / `Left` |
| List | Move Right | `l` / `Right` |
| List | Open Command Palette | `Space Space` |
| List | Jump to Top | `g g` |
| List | Jump to Bottom | `g e` |
| List | Page Up / Down | `Ctrl+b` / `Ctrl+f` |
| List | Create Note / Folder | `Space n` / `Space N` |
| List | New from Template | `Space t` |
| List | Toggle Pin | `Space p` |
| List | Open Graph View | `Space g` |
| List | Toggle Preview | `Space P` |
| List | Open Trash | `Space T` |
| List | Cycle Sort Mode | `Space s` |
| List | Manage Tags | `Space .` |
| List | Delete selected | `Space d` |
| List | Quit | `q` |
| Graph | Navigation | `h`/`j`/`k`/`l` / Arrows |
| Graph | Auto Fit | `Space a` |
| Graph | Refresh | `Space r` |
| Graph | Toggle Minimap | `Space m` |
| Graph | Zoom In / Out | `=` / `-` |

### Vim Preset

Vim style mappings support standard hjkl navigation, multi-key application commands and colon shortcuts.

| View | Action | Key Sequence |
|---|---|---|
| List | Move Up | `k` / `Up` |
| List | Move Down | `j` / `Down` |
| List | Move Left | `h` / `Left` |
| List | Move Right | `l` / `Right` |
| List | Delete selected | `d d` |
| List | Jump to Top / Bottom | `g g` / (`g G` or `G`) |
| List | Page Up / Down | `Ctrl+u` / `Ctrl+d` (also PageUp/PageDown) |
| List | Open Command Palette | `Ctrl+p` |
| List | Quit | `: q` |
| Graph | Navigation | `h`/`j`/`k`/`l` / Arrows |
| Graph | Quit | `: q` / `q` |

### Emacs Preset

Emacs mappings use Ctrl-heavy bindings for navigation and Ctrl-x prefix commands.

| View | Action | Key Sequence |
|---|---|---|
| List | Move Up | `Ctrl+p` / `Up` |
| List | Move Down | `Ctrl+n` / `Down` |
| List | Move Left | `Ctrl+b` / `Left` |
| List | Move Right | `Ctrl+f` / `Right` |
| List | Page Up | `Alt+v` / `PageUp` |
| List | Page Down | `Ctrl+v` / `PageDown` |
| List | Open Command Palette | `Ctrl+x Ctrl+p` |
| List | Delete selected | `Ctrl+d` / `Delete` |
| List | Help | `Ctrl+h` / `F1` |
| List | Quit | `Ctrl+x Ctrl+c` / `q` |
| Graph | Navigation | `Ctrl+b`/`Ctrl+n`/`Ctrl+p`/`Ctrl+f` / Arrows |
| Graph | Quit | `Ctrl+x Ctrl+c` / `q` |

---

## Count Prefixes

Vim and Helix enable numeric count prefixes on navigation surfaces (for example `3j` or `3E`). Default and Emacs do not. Counts and sequences never apply to typing in text-input fields.

## Shared Edit-View Mermaid Shortcut

All presets inherit **Alt+m** for `toggle_mermaid_rendering`. Rendering starts on;
the shortcut switches Mermaid fences in the main edit preview to/from ordinary
code blocks without modifying note source. Preference lasts for the current
clin session. Override under `[edit]` in your keybind file if desired.

```toml
[edit]
toggle_mermaid_rendering = ["Alt+m"]
```

## TOML Custom Keybind Sequence Syntax

UI/help may display compact simple sequences (`gg`, `dd`, `gG`). Persisted TOML
always separates strokes with one ASCII space.

```toml
[list]
jump_to_top = ["g g"]
quit = ["Ctrl+x Ctrl+c", "q"]
```

Every token follows modifier parsing conventions (for example `Ctrl+Shift+Z`,
`Alt+Key`).

## Shared Bases Sidebar Shortcut

All presets inherit **Ctrl+g Ctrl+b** (`toggle_bases`) in Edit. Place the cursor
on a public `.base` wikilink to open its active-file sidebar; repeat to close it.
Click a live region to use the configured `bases` bindings. Its command-palette
binding expands the region into the full Bases view and opens the palette.
Ctrl+Enter is an additional region expansion shortcut. Esc dismisses a popup,
then returns focus to the containing surface.

```toml
[edit]
toggle_bases = ["Ctrl+g Ctrl+b"]
```

## Shared frontmatter shortcut

**F7** maps to `edit.toggle_frontmatter` in every preset. It opens and focuses the configured properties/raw-YAML region above Body; repeat to hide while retaining input. Remap it in the active keybind file with `toggle_frontmatter = ["Alt+f"]` under `[edit]`. `Ctrl+t` includes the region in focus cycling when visible. Body insertion/image actions remain scoped to Body. Unbound Ctrl+Space/F6 continue to open the contextual command palette.
