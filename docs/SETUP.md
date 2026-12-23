# Setup Wizard

Technical docs for the setup wizard (`ViewMode::Setup`) — a first-run / onboarding screen also reopenable via the command palette.

**Source:** `src/setup.rs` (state), `src/ui/setup.rs` (rendering), `src/events/setup.rs` (input handling)

---

## Overview

`ViewMode::Setup` is a first-run wizard, reopenable from command palette. It
selects vault plus appearance and keybind preset. Vault changes rebootstrap
same process; content is never copied. Use `clin maintenance migrate --from SOURCE --yes` explicitly.

Palette-launched Theme and Navigation Preset selectors stay inside the palette.
Changes preview immediately but remain pending until **Finish Setup**; Cancel
retains its existing discard confirmation. Esc returns from a selector to the
command list. Direct Setup controls retain their existing presentation.

---

## Layout

The screen is centered both horizontally and vertically. The left column contains the CLIN ASCII logo and option rows; the right column (when space permits) shows a live markdown preview pane.

```
┌─────────────────────────────────────────────┬──────────────────────────────────┐
│             CLIN ASCII logo (5 rows)         │                                  │
│                                              │         Live Markdown            │
│  [Vault]           Current vault   [select]  │
│  [Theme]           Tokyo Night     [next]    │         Preview Pane             │
│  [Background]      Transparent     [next]    │                                  │
│  [Hint Bar Style]  Classic         [next]    │  (rendered by built-in           │
│  [Icon Mode]       Nerd            [next]    │   comrak/syntect renderer)       │
│  [Layout]          Grid            [next]    │
│  [Features]        Default         [next]    │
│  [Keybind Preset]  Default         [next]    │                                  │
│                                              │                                  │
│        [ Done — Finish Setup ]               │                                  │
└─────────────────────────────────────────────┴──────────────────────────────────┘
```

### Constants (`src/setup.rs` row indices; `src/ui/setup.rs` layout)

| Constant | Value | Description |
|---|---|---|
| `COL_WIDTH` | 44 | Width of left column |
| `COL_HEIGHT` | 20 | Total centered-column height |
| `OPTION_ROWS` | 8 | Vault plus seven option rows |
| `DONE_ROW` | 8 | Done button index |
| `PREVIEW_WIDTH` | 50 | Markdown preview width |

### Rows

| Row | Option | Behavior |
|---|---|---|
| Vault | `[Vault] [Select]` | Native directory picker; text fallback permits absolute paths |
| Theme | `[Theme]` | Built-in and custom themes |
| Background | `[Background]` | Transparent / Solid |
| Hint bar | `[Hint bar]` | Hint bar styles |
| Icons | `[Icons]` | Nerd / Unicode / None / Emoji |
| Layout | `[Layout]` | Notes view Grid / Tree / List / Multi |
| Features | `[Features]` | Default / Expanded / Minimal / Custom feature toggles |
| Keybinds | `[Keybinds]` | Default / Helix / Vim / Emacs (navigation only) |
---

## Keybindings

| Key | Action |
|---|---|
| `Up` / `Down` | Move focus between rows |
| `Enter` / `Space` on Vault | Select vault |
| Left / Right | Cycle selected non-Vault option |
| `Esc` | Confirm setup exit, or cancel vault modal |
| `F2` | Toggle global QuickKeybinds |

On the Features row in Custom mode: ↑/↓ move the feature cursor in the preview
list, `Enter` toggles the highlighted feature, and ←/→ cycle the preset
(cycling away from Custom and back preserves the custom toggles).

Above Done, wizard always shows: `Remember: press ? for help or F2 for keybinds.`
`?` is display-only during setup; `F1` is also skipped there. Help opens after setup. `clin --setup` reopens the wizard even when config already exists.

### Vault behavior

Picker cancellation leaves current path unchanged. Fallback validates absolute
paths, expands `~` and environment variables, preserves symlinks, and creates
missing directories only on Finish. Non-empty directories without `.clin`
require confirmation. `--vault` shows `[CLI override]`, disables Vault row,
and is never persisted to config.

---

## Connections

- [THEME_SYSTEM.md](THEME_SYSTEM.md) — theme options cycled in the Theme row
- [KEYBIND_PRESETS.md](KEYBIND_PRESETS.md) — keybind presets cycled in the Keybind Preset row
- [CONFIG_REFERENCE.md](CONFIG_REFERENCE.md) — all config.toml options affected by the wizard
- [ARCHITECTURE.md](ARCHITECTURE.md) — how Setup integrates into the view state machine and event loop
