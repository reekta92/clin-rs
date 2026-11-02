<div align="center">
<img width="256" height="256" alt="clin logo" src="assets/icon.svg" />

**A TUI reimagination of [Obsidian](https://obsidian.md/) — feature-packed note management in your terminal.**

<div align="center">
 
[![Patreon](https://img.shields.io/badge/Patreon-Support%20clin-f96854.svg?logo=patreon&logoColor=white)](https://www.patreon.com/MehmetDag/posts/clin-rs-project-163784358)
[![GitHub Downloads](https://img.shields.io/github/downloads/reekta92/clin-rs/total?label=Source&color=2ea44f&logo=github)](https://github.com/reekta92/clin-rs/releases)
[![Crates.io Downloads](https://img.shields.io/crates/d/clin-rs?label=crates.io&color=2ea44f&logo=rust)](https://crates.io/crates/clin-rs)

</div>

[![CI](https://github.com/reekta92/clin-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/reekta92/clin-rs/actions/workflows/ci.yml)
[![Release](https://github.com/reekta92/clin-rs/actions/workflows/release.yml/badge.svg)](https://github.com/reekta92/clin-rs/actions/workflows/release.yml)
[![License: GPL-3.0](https://img.shields.io/badge/License-GPL--3.0-blue.svg)](LICENSE)
[![MSRV: 1.90.0](https://img.shields.io/badge/MSRV-1.90.0-orange.svg)](https://blog.rust-lang.org/2025/09/18/Rust-1.90.0/)
[![GitHub release](https://img.shields.io/github/v/release/reekta92/clin-rs.svg?logo=github)](https://github.com/reekta92/clin-rs/releases)
[![last commit](https://img.shields.io/github/last-commit/reekta92/clin-rs.svg)](https://github.com/reekta92/clin-rs/commits/main)


<a href="https://terminaltrove.com/clin" title="This tool is Tool of The Week on Terminal Trove, The $HOME of all things in the terminal"><img src="https://cdn.terminaltrove.com/media/badges/tool_of_the_week/svg/terminal_trove_tool_of_the_week_green_on_dark_grey_bg.svg" alt="Terminal Trove Tool of The Week" height="60" /></a>

</div>

## About
`clin` is a free, open-source terminal note manager inspired by Obsidian. It packs Obsidian's core features — markdown editing and rendering, `.canvas` files, and a force-directed graph view — into a single Rust binary, while keeping the UI approachable.

Open an existing Obsidian vault in `clin` to use public Markdown, Canvas and Bases workflows. Native image rendering uses `ratatui-image` (sixel/kitty/iTerm/halfblocks auto-detected; controlled by `[features] images = true`). See [Bases compatibility](docs/BASES.md) and [upgrade requirements](docs/UPGRADING.md) before migrating a vault. Obsidian plugins are not executed.

## Screenshots

<table>
  <tr>
    <td><img src="https://github.com/user-attachments/assets/1de315ca-1585-4315-94b4-6e57c310b322" alt="Notes view" width="100%"><br></td>
    <td><img src="https://github.com/user-attachments/assets/a1f56629-9c40-4151-95b3-e35494106c43" alt="Graph view" width="100%"><br></td>
  </tr>
  <tr>
    <td><img src="https://github.com/user-attachments/assets/ac972010-3a15-4faf-869a-11ea475e4ee0" alt="Canvas view" width="100%"><br></td>
    <td><img src="https://github.com/user-attachments/assets/ac3291f2-21a9-452a-b603-366f1d8bd3fe" alt="Editor view" width="100%"><br></td>
  </tr>
</table>

<details>
<summary><b>More screenshots</b></summary>
<table>
  <tr>
    <td><img src="https://github.com/user-attachments/assets/aa67af28-be2a-472d-ac08-6d50e31dcd1f" alt="clin screenshot" width="100%"></td>
    <td><img src="https://github.com/user-attachments/assets/b15238a8-f5ca-4ca0-b476-ad949b9e7add" alt="clin screenshot" width="100%"></td>
    <td><img src="https://github.com/user-attachments/assets/db546168-5f4d-45ed-a0b4-0187b090edb2" alt="clin screenshot" width="100%"></td>
  </tr>
  <tr>
    <td><img src="https://github.com/user-attachments/assets/5e252087-d056-4adf-85ca-f0a322053ba3" alt="clin screenshot" width="100%"></td>
    <td><img src="https://github.com/user-attachments/assets/6cd3f836-674a-4c55-99c2-b286bc5c4245" alt="clin screenshot" width="100%"></td>
    <td><img src="https://github.com/user-attachments/assets/e8c123dd-cc31-432b-a9ba-cd50300d79d8" alt="clin screenshot" width="100%"></td>
  </tr>
  <tr>
    <td><img src="https://github.com/user-attachments/assets/d6ae988e-6016-4508-800f-ca534770e4d4" alt="clin screenshot" width="100%"></td>
    <td><img src="https://github.com/user-attachments/assets/720ef7c4-0ccb-4de8-a320-aed5f5e717ab" alt="clin screenshot" width="100%"></td>
    <td><img src="https://github.com/user-attachments/assets/fda03fa8-0c2d-420a-98a9-978dfec55bce" alt="clin screenshot" width="100%"></td>
  </tr>
  <tr>
    <td><img src="https://github.com/user-attachments/assets/a38e8cb8-7e85-447a-8389-e6ab2e5829c0" alt="clin screenshot" width="100%"></td>
    <td><img src="https://github.com/user-attachments/assets/7bc4eadc-72a1-4b6c-8f68-5e6cdb849956" alt="clin screenshot" width="100%"></td>
  </tr>
</table>
</details>

---

## Highlights

- **Calendar view** — month/week/day/agenda, note scheduling and inline date/event references, iCalendar import/export, and manual CalDAV sync with conflict handling. See [Calendar](docs/CALENDAR.md).
- **Notes view** — folder tree with recursive folder counts in the header, tags, markdown preview pane (built-in renderer), search, filter, sort, pin, multi-select, `inline_info` toggle to control metadata rendering, trash management, file management (copy, paste, delete, rename, move), customizable bottom strip with activity heatmap, goals, and widget previews; auto-refresh on external file changes; show-info popup with word/char/header metrics.
- **Editor view** — title/body editing with optional Markdown preview, built-in find popup, soft-wrap toggle, sidebars with wikilink previews, mouse support, line numbers, undo/redo, editor context menu, external editor integration, insert-date action. See [EDITOR.md](docs/EDITOR.md).
- **Graph view** — fully integrated force-directed graph visualization of your note corpus. Edges from `[[wikilinks]]`. Physics simulation, minimap, legend, search, configurable colors and layout. See [GRAPH_VIEW.md](docs/GRAPH_VIEW.md).
- **Canvas view** — Obsidian-compatible `.canvas` file format. Place text/file/link/group/image nodes on an infinite 2D canvas, connect them with edges. Right-click context menu, mouse-drag panning, zoom-to-cursor, drag, resize, zoom. See [CANVAS.md](docs/CANVAS.md).
- **Draw view** — powered by the reusable [draw-rs](https://github.com/reekta92/draw-rs) engine and its standalone `draw` app; freehand drawing canvas with shapes (rect, ellipse, diamond, line, arrow), text, draw smoothing (binomial filter), mouse-drag panning, zoom-to-cursor, and eraser tool. `.draw` file format. See [DRAW.md](docs/DRAW.md).
- **Outline view** — view to see the content of a `.md` file as a tree with headers being the parents and content being the children.
- **Help view** — tabbed in-app reference with auto-generated keybind index, per-view descriptions, popup accordion, and preset-aware tips. See [HELP.md](docs/HELP.md).
- **Subnotes** — virtual notes attached to physical notes, with a browsable grid tab, virtual tree folder, radial graph, and manager popup. See [SUBNOTES.md](docs/SUBNOTES.md).
- **Image rendering** — native pixel image rendering via `ratatui-image` (sixel/kitty/iTerm) in canvas, notes preview, and editor preview. See [IMAGE_RENDERING.md](docs/IMAGE_RENDERING.md).
- **Command palette** (Ctrl+Space or F6) — contextual actions across all views, including theme switching, OCR paste, canvas/draw creation and navigation. Bindings are configurable. See [COMMAND_PALETTE.md](docs/COMMAND_PALETTE.md).
- **Theme system** — 19 built-in themes (default, TokyoNight, CatppuccinMocha, OneDark, Gruvbox, Dracula, Nord, RosePine, Everforest, Kanagawa, Solarized, Catppuccin Frappé, Catppuccin Macchiato, Rose Pine Moon, Gruvbox Material, GitHub Dark, Ayu Mirage, Synthwave '84, Material), transparent/solid backgrounds, per-color overrides. See [THEME_SYSTEM.md](docs/THEME_SYSTEM.md).
- **Custom themes** — drop-in TOML themes in the active configuration directory’s `themes/` subdirectory, no recompile needed. See [THEME_SYSTEM.md](docs/THEME_SYSTEM.md).
- **Status line customization** — fully configurable status headers and footers per view layout via the `[statusline]` configuration section. See [CONFIG_REFERENCE.md](docs/CONFIG_REFERENCE.md).

- **Obsidian .canvas import** — existing Obsidian canvas files are read and rendered, with image files displayed through terminal graphics or fallback placeholders. See [compatibility limits](docs/CANVAS.md#obsidian-compatibility).
- **Templates** — TOML-based note templates with variable substitution (`{date}`, `{time}`, `{weekday}`, etc.). See [TEMPLATES.md](docs/TEMPLATES.md).
- **Goals system** — daily word-count and note-count goals with in-app progress bars. Configurable via `[goals]` config section and command palette.
- **Import & conversion** — import File/CSV/JSON/URL/Clipboard content as a new note or append to the current note. PDF, DOCX, HTML converted via external tools.

---

## Dependencies
These are highly recommended for the best experience:
- **A Nerd Font** — recommended for `icon_mode = "nerd"`. `JetBrains Mono Nerd Font` works well; see [Nerd Fonts](https://www.nerdfonts.com/font-downloads). Use `"unicode"` for single-cell text symbols with a regular monospace font, `"emoji"` for emoji icons, or `"none"` for text labels without decorative icons. These modes also replace Powerline separators.
- **A modern terminal** — such as `kitty`, `ghostty`, `alacritty`, `foot` etc. preferably a terminal with **image protocol support**. **Note that some shortcuts might conflict with a specific terminals shortcuts** in that case you can either customize the shortcuts of the `clin` or your terminal to avoid conflicts.

---

## Optional Tools

These tools are **optional** — clin works without them:

| Tool | Purpose | Package |
|---|---|---|
| `tesseract` | OCR paste (clipboard image → text) | `tesseract-ocr` |
| `wl-clipboard` | Clipboard access (Wayland) | `wl-clipboard` |
| `xclip` or `xsel` | Clipboard access (X11) | `xclip` |
| `markitdown` or `pandoc` | Convert PDF/DOCX/HTML and other imported files to Markdown | `pip install markitdown` / `pandoc` |
| `trafilatura` | Extract article text and metadata for HTML URL imports; falls back to the general converters | `pip install trafilatura` |

---

## Installation



| Platform | Method | Command |
|---|---|---|
| Any (from source) | Cargo build | `cargo build --locked --release` |
| Any | Cargo install | `cargo install --locked clin-rs` |
| Debian/Ubuntu (amd64) | `.deb` | `sudo dpkg -i clin-rs_*_amd64.deb` |
| Debian/Ubuntu (arm64) | `.deb` | `sudo dpkg -i clin-rs_*_arm64.deb` |
| Fedora/RHEL (x86_64) | `.rpm` | `sudo rpm -i clin-rs-*.x86_64.rpm` |
| Fedora/RHEL (aarch64) | `.rpm` | `sudo rpm -i clin-rs-*.aarch64.rpm` |
| Arch (local) | PKGBUILD | `makepkg -si` |
| Arch | AUR | `yay -S clin-rs-bin` |
| Nix | Flakes | `nix run github:reekta92/clin-rs` |
| Linux (portable x86_64) | AppImage | `./clin-*-x86_64.AppImage` |
| Linux (tar.gz x86_64) | binary | see details |
| Linux (tar.gz aarch64) | binary | see details |
| Windows | `.zip` | `Expand-Archive …` |
| macOS (Apple Silicon) | `.dmg`/`.tar.gz` | see details |

<details>
<summary><b>Source & Cargo</b> (cargo build + cargo install)</summary>

### From Source
```bash
git clone https://github.com/reekta92/clin-rs.git
cd clin-rs
cargo build --locked --release
```

### With Cargo
```bash
cargo install --locked clin-rs
```

</details>

<details>
<summary><b>Debian / Ubuntu</b> (.deb, amd64 + arm64)</summary>

### Debian/Ubuntu (.deb)
Download the latest `.deb` from the [Releases](https://github.com/reekta92/clin-rs/releases) page.
```bash
sudo dpkg -i clin-rs_*_amd64.deb
```

### Debian/Ubuntu (aarch64)
Download the latest `.deb` from the [Releases](https://github.com/reekta92/clin-rs/releases) page.
```bash
sudo dpkg -i clin-rs_*_arm64.deb
```

</details>

<details>
<summary><b>Fedora / RHEL</b> (.rpm, x86_64 + aarch64)</summary>

### Fedora/RHEL (.rpm)
Download the latest `.rpm` from the [Releases](https://github.com/reekta92/clin-rs/releases) page.
```bash
sudo rpm -i clin-rs-*.x86_64.rpm
```

### Fedora/RHEL (aarch64)
Download the latest `.rpm` from the [Releases](https://github.com/reekta92/clin-rs/releases) page.
```bash
sudo rpm -i clin-rs-*.aarch64.rpm
```

</details>

<details>
<summary><b>Arch Linux</b> (PKGBUILD + AUR)</summary>

### Arch Linux (PKGBUILD)
A `PKGBUILD` is included in the root of the repository.
```bash
git clone https://github.com/reekta92/clin-rs.git
cd clin-rs
makepkg -si
```

### Arch Linux (AUR)
```bash
yay -S clin-rs-bin
```

</details>

<details>
<summary><b>Nix</b> (Flakes)</summary>

### Nix (Flakes)
*Note: Requires `nix-command` and `flakes` experimental features enabled.*

Run directly:
```bash
nix run github:reekta92/clin-rs --extra-experimental-features "nix-command flakes"
```
Install to profile:
```bash
nix profile install github:reekta92/clin-rs
```
Add to your flake `inputs`:
```nix
{
  inputs.clin.url = "github:reekta92/clin-rs";
}
```
Then include `inputs.clin.packages.${system}.default` in your `environment.systemPackages` or `home.packages`.

</details>

<details>
<summary><b>AppImage</b> (portable x86_64)</summary>

### AppImage
Download the latest `.AppImage` from the [Releases](https://github.com/reekta92/clin-rs/releases) page.
```bash
chmod +x clin-*-x86_64.AppImage
./clin-*-x86_64.AppImage
```

</details>

<details>
<summary><b>Linux</b> (tar.gz, x86_64 + aarch64)</summary>

### Other
Download the latest `.tar.gz` from the [Releases](https://github.com/reekta92/clin-rs/releases) page.
```bash
tar -xzf clin-rs-x86_64-unknown-linux-gnu.tar.gz
chmod +x clin
mkdir -p ~/.local/bin
mv clin ~/.local/bin/
```

### Other (aarch64)
Download the latest `.tar.gz` from the [Releases](https://github.com/reekta92/clin-rs/releases) page.
```bash
tar -xzf clin-rs-aarch64-unknown-linux-gnu.tar.gz
chmod +x clin
mkdir -p ~/.local/bin
mv clin ~/.local/bin/
```

</details>

<details>
<summary><b>Windows</b> (.zip)</summary>

### Windows
Download the latest `.zip` from the [Releases](https://github.com/reekta92/clin-rs/releases) page.
```powershell
Expand-Archive -Path clin-rs-x86_64-pc-windows-msvc.zip -DestinationPath clin
cd clin
.\clin.exe
```

Windows builds are provided but TUI glyph rendering depends on your terminal. [Windows Terminal](https://apps.microsoft.com/detail/9n0dx20hk701) is recommended for the best experience.

</details>

<details>
<summary><b>macOS</b> (Apple Silicon)</summary>

### macOS (Apple Silicon)
Download the latest `.dmg` (or `.tar.gz`) from the [Releases](https://github.com/reekta92/clin-rs/releases) page.

```bash
# Using .dmg
hdiutil attach clin-rs-aarch64-apple-darwin.dmg
cp -r /Volumes/clin/clin.app /Applications/
hdiutil detach /Volumes/clin

# Or using .tar.gz
tar -xzf clin-rs-*-apple-darwin.tar.gz
chmod +x clin
mkdir -p ~/.local/bin
mv clin ~/.local/bin/
```

Apple Silicon only (no Intel build ships).
The included `clin.app` opens clin in Terminal and uses the application icon in Finder.

</details>

> **Rust not installed?** Run `curl https://sh.rustup.rs -sSf | sh` to install Rust.

---

## Quick Start

```bash
# Launch the interactive TUI
clin

# Create a quick note
clin notes create standup-2026-06-13.md --body "Meeting notes from today"

# Initialize templates, then create a note using its display name
clin templates init
clin notes create --template "Meeting Notes" --title "Weekly Standup"

# Open a specific note
clin tui --open my-note.md
```

Once inside the TUI (default preset): navigate with `j`/`k`, open notes with `Enter`, open the command palette with `:` or `Ctrl+P`, and view the graph with `Ctrl+G`. Press `?` or `F1` for help, `F2` for quick keybinds, `F3` for messages, and `F4` to switch vaults. In Editor, `Ctrl+P` toggles Markdown preview instead of opening the palette.

CLI templates render built-in and folder-local variables in the title and body. Explicit title/body arguments remain literal and override the corresponding template fields. See [Templates](docs/TEMPLATES.md).

Create a note from shell input without opening the TUI:

```sh
printf 'Meeting notes\n' | clin notes create meeting.md --title 'Meeting' --stdin
clin notes create imported.md --input notes.txt
```

Input must be UTF-8 and at most 16 MiB. `--body`, `--input`, and `--stdin` are
mutually exclusive. Stdin is read only with `--stdin`; creation always exits.
See [CLI automation](docs/CLI.md) for JSON output, revision checks, and migration. See [Editor](docs/EDITOR.md#clipboard-transport) for
native clipboard, SSH/OSC 52, tmux, and app-local fallback behavior.

---

## Features

**Plaintext-only:** backup and encryption features have been removed. Existing encrypted notes and recovery records require the previous release; files and keys are preserved. Read [Upgrading](docs/UPGRADING.md) before opening an encrypted vault.

| View | Purpose | Key Actions |
|---|---|---|
| **List / Notes** | Browse, search, filter, manage notes | Grid/Tree layout, format chooser, folders, tags, sort, pin, markdown preview, search, trash, copy/move/delete; Subnotes grid + radial graph |
| **Editor** | Write and edit notes | Title + body, undo/redo, mouse support, line numbers, markdown preview pane, external editor |
| **Graph** | Visualize note connections | Force-directed layout, [[wikilinks]] edges, physics, preview pane, minimap, legend, search, grid, configurable colors |
| **Canvas** | Obsidian-compatible node/edge canvas | Text/file/link/group nodes, edges, drag/resize, context menu, raw JSON editor |
| **Draw** | Freehand drawing and shapes | Stroke, rect/ellipse/diamond/line/arrow, text, eraser, pan/zoom |
| **Outline** | Note outline and navigation | Header-based tree parsing, collapsible sections, jump-to-section |
| **Bases** | Public `.base` queries and authoring | Table/List/Cards/Kanban, formulas, guarded property edits, live embeds |
| **Calendar** | Schedule events and link notes | Month/Week/Day/Agenda, iCalendar import/export, manual CalDAV sync |
| **Setup Wizard** | First-run onboarding / reopenable via palette | Theme/background/hint-bar/icon-mode/keybind-preset cycling with live markdown preview |

| Feature | Description |
|---|---|
| **Templates** | TOML-based with `{date}`, `{time}`, `{weekday}` variables |
| **Themes** | 19 built-in themes, transparent/solid backgrounds, per-color overrides, Nerd Font/Unicode/Emoji/None icon modes, 13 hint-bar styles |
| **Goals** | Daily word-count and note-count goals with in-app progress bars, configurable via `[goals]` |
| **Import** | File/CSV/JSON/URL/Clipboard → new note or append to current; PDF/DOCX/HTML via external converters |
| **Keybinds** | Fully customizable through active-preset keybind files, with navigation-only Helix/Vim/Emacs presets (not modal body editing) |
| **OCR** | Clipboard image to text via `tesseract` (optional dependency) |

---

## Configuration

Run `clin config path` to print the active configuration file path. Active-preset keybinds live at `<config-dir>/keybinds/<preset>.toml`.

See the [full configuration reference](docs/CONFIG_REFERENCE.md) for all available options and [keybind presets](docs/KEYBIND_PRESETS.md) for editor-style presets.

### config.toml example

```toml
[features]
images = true
calendar = true

[core]
storage_path = "/path/to/your/vault"
mouse_enabled = true
confirm_on_delete = true
confirm_on_quit = false

[ui]
theme = "tokyo_night"
background = "transparent"
show_status_bar = true
icon_mode = "nerd"
hint_bar_style = "classic"
# accent = "#ff6600"

[list]
preview_enabled = true
preview_position = "right"
show_file_size = false
date_format = "%Y-%m-%d"
density = "comfortable"
default_view = "grid" # grid, tree, list, multi
section_tabs = false # true: section tabs in every layout; false: section folders
# default_sort_field = "title"
# default_sort_order = "ascending"
pinned_on_top = false

[editor]
external_command = "nvim"
external_enabled = false
preview_enabled = false
show_line_numbers = true
```


See [THEME_SYSTEM.md](docs/THEME_SYSTEM.md) for theme options and [CONFIG_REFERENCE.md](docs/CONFIG_REFERENCE.md) for all options and sections.

### keybinds/<preset>.toml example

See the [full keybinds reference](docs/CONFIG_REFERENCE.md) for all available actions and defaults.

```toml
[list]
move_up = ["Up", "k"]
move_down = ["Down", "j"]
open = ["Enter"]
delete = ["d", "Delete"]
quit = ["q"]
help = ["?", "F1"]
open_command_palette = [":", "Ctrl+p"]
# ... see CONFIG_REFERENCE.md for full list

[edit]
back = ["Esc"]
cycle_focus = ["Ctrl+t"]
copy = ["Ctrl+c"]
# ... see CONFIG_REFERENCE.md

[graph]
quit = ["Esc"]
pan_up = ["Up", "k"]
# ... see CONFIG_REFERENCE.md
```

---

## CLI Commands

```
clin                              Launch interactive TUI (default)
clin tui --open <PATH>            Launch TUI and open an explicit document
clin capabilities --json         Inspect implemented commands and JSON support
clin notes list                  List saved notes in deterministic path order
clin notes get <PATH>            Read content and revision (--source, --raw)
clin notes get --title <TITLE>   Explicit title lookup; ambiguity is an error
clin notes create [PATH]         Create and exit (--title, --template, --folder, --body, --input, --stdin)
clin notes replace <PATH>        Replace body/source; --if-match REVISION required
clin notes append <PATH>         Append body content (--body, --input, --stdin)
clin notes edit <PATH>           Edit externally against a captured baseline
clin notes rename <PATH> <DEST>  Change filename without changing the title
clin notes move <PATH> <DEST>    Move to an exact destination
clin notes copy <PATH> <DEST>    Copy bytes, permissions, and dependent subnotes
clin notes trash <PATH> --yes    Use the operating-system trash
clin notes properties ...       Inspect/set/remove typed frontmatter properties
clin notes tags ...             List/add/remove/set frontmatter tags
clin notes pin set <PATH> <BOOL> Set pinned state explicitly
clin search [QUERY]              Search titles/paths (--body, --folder, --tag, --pinned, --match)
clin files list/get              Inspect public file inventory and metadata
clin links <PATH>                List outbound links and embeds
clin backlinks <PATH>            List public source paths linking to a target
clin outline <PATH>              Inspect Markdown structure and body line numbers
clin folders list/create/rename/move/copy/trash Manage exact public folder paths

clin vaults init                  Create the selected vault directory explicitly
clin vaults list/add/remove/rename Manage registry entries and display names; preserve vault files
clin maintenance inspect          Inspect pending recovery records without changes
clin maintenance recover --yes    Recover supported records; retain conflicts
clin maintenance migrate --from SOURCE --yes Copy an explicit vault source to the selected vault
clin maintenance migrate --from SOURCE --to DEST --yes Copy to an explicit destination

clin storage show                 Show storage path
clin storage set <PATH>           Select a custom absolute path; does not move or initialize data
clin storage reset                Select the default storage path; does not move data

clin keybinds get [SCOPE] [ACTION] Inspect effective bindings and the preset file path
clin keybinds export              Export keybinds as TOML
clin keybinds set SCOPE ACTION [KEYS] Replace bindings; omit keys to unbind
clin keybinds reset --yes         Reset only the selected preset to defaults
clin keybinds ... --preset PRESET Select default/helix/vim/emacs without changing active config

clin cache status                 Inspect current vault's scoped note-summary cache
clin cache reset                  Delete only current vault's scoped note-summary cache

clin templates list               List templates; report invalid files as partial results
clin templates init               Create example templates
clin templates get/create/replace/delete Inspect or publish exact .toml filenames
clin templates validate           Validate a saved template
clin templates render             Render with inherited variables without creating a note
clin templates variables get/set/remove Manage complete folder-local variable configurations
clin subnotes list/get/create/replace/delete Manage subnotes by parent path and stable ID
clin subnotes search QUERY         Search saved subnote titles and bodies
clin tasks list/add/update/complete/reopen/delete Manage todo.txt by line and whole-file revision
clin goals get/set/reset           Inspect daily progress, set targets, or reset with --yes
clin attachments add/list         Copy local attachments or inspect the configured folder
clin import file/url/clipboard    Convert into an explicit note path; --append preserves the note

clin config path                  Print the config file path
clin config get [KEY]             Read effective settings or one dotted key
clin config set KEY --value JSON  Validate and update a typed setting
clin config unset KEY             Remove an explicit setting so its default applies
clin config validate              Validate config without changes
clin config edit                  Edit a private copy; validate and publish against its baseline
clin config reset --yes           Reset config to default values

clin --setup                      Force first-run setup wizard
clin --version                    Print version
clin --config <PATH>              Override config file (global)
clin --vault <VAULT>              Override the storage/vault path (global)
clin --help                       Show help
```

---

## Documentation

Browse the [GitHub Wiki](https://github.com/reekta92/clin-rs/wiki) for all project documentation, with page navigation and search. The wiki automatically syncs from `main`; source files live in [`docs/`](docs/INDEX.md) and the repository root.

- [Architecture](docs/ARCHITECTURE.md) — system overview, event loop, threading model
- [List View](docs/LIST_VIEW.md) — notes list view: Grid/Tree/List/Multi layouts, format chooser, preview pane

- [Configuration Reference](docs/CONFIG_REFERENCE.md) — all config.toml and preset keybind-file options
- [Keybind Presets](docs/KEYBIND_PRESETS.md) — Helix, Vim, and Emacs presets and sequence syntax
- [Graph View](docs/GRAPH_VIEW.md) — force-directed graph visualization
- [Bases](docs/BASES.md) — public queries, four layouts, guarded authoring and live embeds
- [Calendar](docs/CALENDAR.md) — scheduling, linked notes, iCalendar, and CalDAV setup
- [Canvas](docs/CANVAS.md) — Obsidian-compatible canvas view

- [Draw](docs/DRAW.md) — freehand drawing canvas
- [Outline](docs/OUTLINE.md) — nested outline navigation
- [Editor](docs/EDITOR.md) — title/body editing, find, soft-wrap, sidebars, wikilink previews
- [Help](docs/HELP.md) — 3-pane help view: tabs, keybind index, tips, popup accordion
- [Image Rendering](docs/IMAGE_RENDERING.md) — ratatui-image pixel rendering, protocols, [image] config
- [Theme System](docs/THEME_SYSTEM.md) — built-in themes and customization
- [Setup](docs/SETUP.md) — first-run setup wizard
- [Command Palette](docs/COMMAND_PALETTE.md) — extensible action system
- [Subnotes](docs/SUBNOTES.md) — attached plaintext notes, grid tab, radial graph, manager popup
- [Templates](docs/TEMPLATES.md) — TOML-based note templates


## Roadmap

See [ROADMAP.md](ROADMAP.md) for project ideas; these are not release commitments.

## Architecture

Full detail in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Contributing

Contributions are welcome! See [CONTRIBUTING.md](CONTRIBUTING.md) for guidelines.

## Support

`clin` is free and open-source. If it's useful to you, consider supporting its development on Patreon:

[![Patreon](https://img.shields.io/badge/Patreon-Support%20clin-f96854.svg?logo=patreon&logoColor=white)](https://www.patreon.com/MehmetDag/posts/clin-rs-project-163784358)

## License

Licensed under the [GNU General Public License v3.0](LICENSE).

## Credits

Built with [Ratatui](https://ratatui.rs), [Crossterm](https://github.com/crossterm-rs/crossterm), upstream [graf](https://github.com/reekta92/graf) (fdg-sim physics), and [pinstar](https://github.com/reekta92/pinstar). Markdown preview via built-in comrak/syntect renderer.
