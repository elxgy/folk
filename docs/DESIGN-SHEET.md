# folk design sheet

Single source of truth for the desktop app's visual language. The code is the
implementation; this sheet describes it. All values live in `src/gui/theme.rs`
and the render modules under `src/gui/`.

## Architecture

- `src/gui_main.rs` (~200 lines) is a thin entrypoint over
  `src/gui/{mod,theme,persistence,render,sidebar,chat,right_panel,file_viewer,settings,modals}.rs`.
- The `Theme` struct is `Copy` and stored in a thread-local `Cell<Theme>`;
  `apply_theme(...)` flips `egui::Visuals::dark()` / `Visuals::light()` live
  and persists `theme_id` + `appearance` in `settings.json`.
- Zero hardcoded dark-only colors across `src/gui/`: every surface uses
  semantic tokens (`ink`, `soft`, `muted`, `faint`, `side`, `bg`, `raised`,
  `message`, `hair`, `input_border`, `pill_fill`, `chip_subtle`, `draft_tint`,
  `scrim`, `shadow`, `top_sheen`, …) that adapt to both modes and every theme.

## Themes

Four built-in dual-mode themes, selectable from `Settings › Appearance` swatch
cards or the `Ctrl+K` Command Palette:

| id | dark / light | character |
| --- | --- | --- |
| `storm-slate` | Storm Slate / Cloudbreak | moonlit slate, steel-blue primary, silver-sage accent — **default** |
| `elbe-nocturne` | Elbe Nocturne / Morning Mist | pine-slate + moonlight gold |
| `dresden-lantern` | Dresden Lantern / Vellum Folio | smoked iron + bridge-fire amber |
| `obsidian` | Obsidian / Paper | neutral monochrome + cobalt |

Custom themes: drop JSON into `~/.folk/themes/*.json` (std-only loader via
`folk::json::parse`). Supported keys: `id`, `name`, `dark_name`, `light_name`,
`subtitle`, `base` (default `storm-slate`), `appearance`, `colors`, or separate
`dark` / `light` override objects with `#RRGGBB` / `#RRGGBBAA` hex values, plus
per-theme radii (`r_chip`, `r_ctrl`, `r_card`, `r_modal`).
The built-ins share a radius scale based on T3’s compact controls. Chips and
small icons use 4 points, tabs and controls use 6, cards and menus use 8, and
large surfaces such as dialogs and the composer use 12.

## Silver Stamp icon

The chamfered `F` mark is decomposed by `paint_folk_mark(painter, rect, theme)`
into 3 strictly convex shapes (vertical stem + 2 chamfered bars) plus a
bottom-right accent keystone, so egui triangulates cleanly at any DPI and the
mark adapts live to Dark/Light and every theme (`mark_bg`, `mark_border`,
`mark_fg`, `mark_accent` tokens).

Launcher assets: `assets/folk-icon.svg`, `folk-icon-128.png` (window icon via
`ViewportBuilder::with_icon`), `folk-icon-512.png`, and the inverted
light-surface stamp `folk-icon-light.svg`.

## Type ramp

Constants in `src/gui/theme.rs`; fonts are Noto Sans / Noto Sans Mono
(`/usr/share/fonts/noto/`):

| token | px | role |
| --- | --- | --- |
| `T_CAPTION` / `T_MONO_CAPTION` | 13 | captions, keycaps |
| `T_MONOGRAM` | 14 | monograms |
| `T_MONO_MICRO` / `T_MONO_INLINE` | 14 / 15 | inline code, mono labels |
| `T_MICRO` | 15 | micro labels |
| `T_SMALL` | 16 | secondary UI |
| `T_MONO` | 15 | code |
| `T_PROSE` | 17 | chat prose |
| `T_UI` | 18 | controls |
| `T_TITLE` | 22 | headings |

## Interaction principles

- Zero idle repaint animations; repaints are paced (16/50 ms) via
  `request_repaint` / `request_repaint_after`.
- Zero composer clutter at rest: Steer/Queue via `Enter` / `Ctrl+Enter` while
  running; the stash chip appears only when non-empty.
- No synchronous git/disk stalls inside `ui()` — background threads +
  channels, TTL'd caches (`dir_cache`, `io_cache`, `thumb_cache`, …), and
  foreground-aware polling that pauses while the window is unfocused.
- Full `Esc` unwind order; modal dismissal shared by the Escape cascade and
  scrim clicks.
- Syntax highlighting uses per-theme tokens (`syn_k`, `syn_s`, `syn_n`,
  `syn_f`) plus diff tints (`ok`, `red`, `diff_mod`).
