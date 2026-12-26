# folk design sheet

> **Folk Rebrand, Silver Stamp Icon (Option E), Storm Slate Default & Multi-Theme Engine (current):**
> - **Brand detachment:** renamed crate/CLI/GUI/packaging `minag` → `folk`
>   (`folk`, `folk-gui`, `~/.folk/` with read-only fallback to `~/.minag/`,
>   `FOLK_*` env vars with fallback to `MINAG_*`); removed inherited FreeHand
>   raster logos (`assets-logo-mark.png`, `assets-logo-on-dark.png`) and
>   replaced the blank-canvas hero with a quiet Folk-native draft screen
>   (`paint_folk_mark` + `"folk"` + `"Start a thread in <project>"`).
> - **Official Icon — Option E (`Silver Stamp`):**
>   - Primary dark-dock / launcher assets: `assets/folk-icon.svg`,
>     `assets/folk-icon-128.png` (embedded as window icon via
>     `ViewportBuilder::with_icon`), `assets/folk-icon-512.png`, and inverted
>     light-surface stamp `assets/folk-icon-light.svg`.
>   - In-app vector renderer `paint_folk_mark(painter, rect, theme)` decomposes
>     the chamfered `F` into 3 strictly convex shapes (vertical stem + 2
>     chamfered bars) plus the bottom-right accent keystone so `egui`
>     triangulates cleanly at any DPI and adapts live to Dark/Light and every
>     theme.
> - **Live Multi-Theme Engine (`src/gui/theme.rs`):**
>   - `Copy` `Theme` struct stored in thread-local `Cell<Theme>`, updated each
>     frame via `set_active_theme(...)`; `apply_theme(...)` flips
>     `egui::Visuals::dark()` / `Visuals::light()` live and persists `theme_id`
>     and `appearance` in `settings.json`.
>   - Zero hardcoded dark-only `Color32` literals across `src/gui/`; semantic
>     tints (`diff_add_bg`, `diff_del_bg`, `diff_hunk_bg`, `pill_fill`,
>     `chip_subtle`, `draft_tint`, `scrim`, `shadow`, `top_sheen`) adapt cleanly
>     for both Dark and Light modes.
>   - **4 built-in dual-mode themes** (selectable from `Settings › Appearance`
>     2-column swatch cards or `Ctrl+K` Command Palette):
>     1. **`storm-slate` (*Storm Slate* / *Cloudbreak*) — Default** (radii `4 / 6 / 8 / 10`):
>        - Dark: `side #0a0d13`, `bg #0f131a`, `raised #151c26`, `message #19222e`,
>          `hair #1e2733`, `input_border #2a3647`, `ink #e8ecef`, `muted #8593a3`,
>          `link #4f738e`, `primary_fg #f7fafc`, `badge_accent #c5ccae`,
>          `mark_bg #d2d9cd`, `mark_fg #0d121a`, `mark_accent #3c5e78`.
>        - Light: `side #e7edf2`, `bg #f2f5f7`, `raised #ffffff`, `message #e5ecf2`,
>          `hair #d3dde6`, `input_border #bcc9d6`, `ink #141c26`, `muted #5c6c7d`,
>          `link #385a73`, `primary_fg #ffffff`, `badge_accent #64735a`,
>          `mark_bg #151d28`, `mark_fg #e8ecef`, `mark_accent #c5ccae`.
>     2. **`elbe-nocturne` (*Elbe Nocturne* / *Morning Mist*)** — pine-slate + moonlight gold `#dad6a7` (dark `#0e1516` `primary_fg`).
>     3. **`dresden-lantern` (*Dresden Lantern* / *Vellum Folio*)** — smoked iron + bridge fire amber `#bd732e`.
>     4. **`obsidian` (*Obsidian* / *Paper*)** — T3 neutral monochrome + cobalt `#346bf1` (radii `4 / 8 / 12 / 16`).
>   - **Custom JSON themes (`~/.folk/themes/*.json`):** std-only loader using
>     `folk::json::parse`. Supports `id`, `name`, `dark_name`, `light_name`,
>     `subtitle`, `base` (defaults to `"storm-slate"`), `appearance` + `colors`,
>     or separate `dark` / `light` override objects with `#RRGGBB` / `#RRGGBBAA`
>     hex values.

> **T3 Code Dark Redesign & Background-Invoking Hardening (historical baseline):**
> - **Obsidian palette (zero cyan/teal, zero milky purple cast):**
>   `C_SIDE #060607`, `C_BG #0a0a0b`, `C_RAISED #111113`, `C_MESSAGE #161619`,
>   `C_HAIR #1f1f23`, `C_INPUT_BORDER #2a2a30`, `C_INK #f5f5f5`, `C_SOFT #c8c8ce`,
>   `C_MUTED #8a8a92`, `C_FAINT #63636b`, `C_LINK #346bf1` (cobalt primary),
>   `C_SEND_HOVER #2b5cd6`, `C_PRIMARY_FG #ffffff`, `C_SELECT #24334f`,
>   `C_OK #4ade80`, `C_WARN #fbbf24`, `C_RED #f87171`, `C_DESTRUCTIVE #dc3c44`,
>   `C_DIFF_MOD #7aa2d4`, `C_FIND_BG` (`#8c6c1f` @ 45%), `C_FIND_ACTIVE #eea52b`,
>   and `C_TOP_SHEEN` (subtle 1px top inset highlight via `paint_top_sheen`).
> - **Refined Lucide-style icons:** thinner optical stroke
>   `clamp(size × 0.072, 1.05, 1.55)`; removed `Sparkles`; replaced `Quote` →
>   `Reply` and `Split` → `GitFork`; added `Shield` (approvals) and
>   `ArrowUpRight` (Oracle transcript entry); symmetric 8-tooth `Gear` and
>   smooth 24-segment `Refresh`.
> - **T3-authentic interactive elements:**
>   - **Buttons & chips:** primary buttons use cobalt fill + white text + top
>     sheen; destructive confirms (`Delete thread`) use `s_button_destructive`;
>     selected chips (`s_chip_flow`, presets) use neutral `C_SEL_SIDE` +
>     `C_HOVER_STRONG` border + `fm` ink (never blue borders).
>   - **Message meta row (`render_final`):** compact left-aligned icon-only
>     ghost buttons (`Copy`, `GitFork`, `Reply`, and `Refresh` on last answer).
>   - **Oracle approval card:** amber `Shield`, right-aligned `kind · model`,
>     single dark `C_BG` inset box for the question, quiet flat `FileText`
>     context line below (no nested pill boxes), right-aligned `Decline` /
>     `Approve`.
>   - **`ask_user` card:** quiet muted header, borderless `OptionRadio` /
>     checkbox rows, subtle right-aligned `<Kbd>` `1..4` badges, clean free-text
>     field, right-aligned `Skip` / `Submit`.
>   - **Thread find & minimap:** active match outlines right-aligned `You:`
>     bubbles directly with `C_FIND_ACTIVE` (no orphaned left bar); left-aligned
>     rows use a flush 2.5px bar; subtle right-edge turn minimap (3+ user turns).
>   - **Changes & diff viewer:** async git status/diffstat (`4s` TTL), `Files |
>     Changes (N)` switcher with muted-blue `M` badges, syntax-highlighted diff
>     lines with subtle emerald/crimson row + gutter tints, clickable gutter
>     (`Cite L2-L5`).
> - **Background invoking & telemetry:**
>   - Quiet `KV % · prefill / decode t/s` micro-line (`C_MUTED`, `C_WARN` only
>     below 35% hit ratio).
>   - Foreground-aware polling pauses git/server probes while unfocused & idle,
>     resuming immediately on focus regain.
>   - Background thread attention indicators: amber `C_WARN` sidebar dot +
>     toast when an inactive thread awaits `ask_user` or `confirm_oracle`;
>     emerald `C_OK` dot on unread completion; cobalt `C_LINK` while running.
>   - `Oracle (bigger model)` settings section appears once (after `Context`).
>   - OpenCode backend injects `OPENCODE_CONFIG_CONTENT` disabling background
>     compaction, supports `MINAG_OPENCODE_ATTACH_URL`, terminates gracefully
>     (`SIGTERM` → 1s → `SIGKILL`), redacts secrets, and classifies `SQLITE_BUSY`.
> - **Anti-patterns avoided:** zero idle repaint animations, zero composer
>   clutter at rest (Steer/Queue via `Enter` / `Ctrl+Enter` while running;
>   stash chip only when non-empty), zero colored composer focus ring, zero
>   synchronous git/disk stalls in `ui()`, full `Esc` unwind order.

> **Modularization & Harness Revamp (historical):**
> - **Architecture:** `src/gui_main.rs` (~160 lines) is now a thin entrypoint
>   over `src/gui/{mod,theme,persistence,render,sidebar,chat,right_panel,file_viewer,settings,modals}.rs`
>   (legacy `gui_util.rs` / `gui_render.rs` removed).
> - **Radii & icons:** unified radii `R_CHIP 4`, `R_CTRL 8`, `R_CARD 12`,
>   `R_MODAL 16`; added `Ico::Sliders` (Settings › Appearance) and `Ico::Wrap`
>   (file viewer line wrap). Removed unused `C_CHEV_DIM`.
> - **Concurrent threads & queue:** per-session `ActiveRun` map replaces the
>   single global run state; sidebar shows teal dots on active threads; users
>   can switch threads freely and queue follow-up chips above the composer.
>   Only deleting a currently running thread is blocked.
> - **Header & model controls:** clickable model/effort/preset switcher popover
>   anchored in the header; editable presets with `Save current` and optional
>   `Import from Pi` (`~/.pi/agent/models.json`); `/v1/models` model picker
>   chips; masked optional API key; auto-compact toggle & threshold.
> - **Composer & transcript:** `ScrollArea` (`min_scrolled_height(0.0)`,
>   `max_height(200.0)`, `auto_shrink([false, true])`); `/` slash commands
>   (`/compact`, `/effort`, `/checkpoint`, `/undo`, `/clear`, `/help`); `@file`
>   mention autocomplete; selectable shrink-to-fit user bubbles, single
>   `LayoutJob` selectable syntax code fences, clickable prose links
>   (`xdg-open`), live bash streaming tail (12 lines) + subagent status,
>   `Regenerate` button beside `Copy`, persisted `@turn Done · … · tok/s`.
> - **Sidebar & right panel:** search matches titles, project names, and
>   cached transcript content with excerpts; right panel adds file filter and
>   project-scoped widgets (`Project` / `Global` badge), stdout+stderr capture
>   (stderr in `C_RED`), and modal `Test` preview + kind helper line.
> - **File viewer:** cached width-bucket wrap + `ScrollArea::show_rows`
>   virtualized gutter and syntax colors for all file sizes (no 1200-line
>   cliff), wrap toggle, and `Ctrl+F` in-file search with match counter.
> - **Appearance & shortcuts:** Settings › Appearance adds Chat width
>   (`760/880/1000px`) and Density (`Comfortable/Compact`); Settings › Keyboard
>   lists `Ctrl+K`, `Ctrl+F`, and `Esc` stop/close.
> - **Precedence:** `defaults → settings.json → MINAG_* env → CLI flags`,
>   preserving all UI/preset/compact/API key settings across restarts.

> **Round 7 delta (historical):** composer is now a compact single-line 56–58px
> card (no footer/status band, no ScrollArea), placeholder `C_MUTED`, neutral
> focus outline `#4b4b57`; prose line gap 0.10 row height (≈1.6×), paragraph
> 5, code fence 8, headings 26/23/20/18/17/16 (h1–h2 Bold, h3+ Medium, 12/6);
> tables header `#23232a`, separators `#34343c`; widget md uses compact
> renderer (body 15, headings 17/15, code 13) and Widgets share 42%;
> `C_SEL_SIDE #2e2e36` for selected rows; Add-project centered; widget modal
> CENTER_CENTER; picker offset 10 + selected fill; error card full lane with
> Retry/Open Settings/Copy details; file viewer header aligned to code column
> and hard-wraps long tokens; sidebar drag-resizable 260–420 (persisted);
> settings persist `ui_scale`, `sidebar_open`, `sidebar_w`,
> `right_panel_open`, `right_panel_w`; Settings › Appearance adds UI scale
> 90–125% (applied via `ctx.set_zoom_factor`, persisted); header dot red once
> offline; loaded-thread context estimate restored.

> **Round 6 update (current):** this section supersedes the older numbers below
> where they differ (kept as historical detail; see `REVAMP-ROUND6.md` and
> `docs/audit-r6/` for the six marked-up audit docs).
>
> - **Type ramp:** `T_MICRO 15`, `T_SMALL 16`, `T_UI 18`, `T_PROSE 20`,
>   `T_MONO 16`, `T_MONO_MICRO 15`, `T_TITLE 22`; keycaps mono 14, helper mono
>   14, monograms fm 14, inline code mono 18, code fence label mono 15, code 16,
>   table 18, Markdown h1–h6 28/25/22/20/19/18, hero heading 28, wordmark 28.
> - **Colors added:** `C_CODEBG #1b1b21`, `C_CODEBORDER #3a3a44`,
>   `C_ERR_BG #1d1518`, `C_LINK_PROSE #60a5fa`; user bubble `#1c1c22`; header
>   active toggles 10% white fill + 1px `C_HOVER_STRONG`; toast surface
>   `#202026` + shadow.
> - **Sidebar:** 320px, footer 44, search 42 (icon 20), rows 44 (search two-line
>   62), draft card 68, project 44 (tile 24, text x42), add-project 44, Settings
>   footer 44 (cog 20); title truncation reserves 44px time slot.
> - **Header:** 56px (10+36+10), toggles 36×36 with 20px icons, gap 8, model
>   chip dot 8px.
> - **Right panel:** default 384 (320–600), auto-hides when
>   `vw − sidebar − 380 < 260`; Details project row 56 (tile 24, text +34),
>   context row 38 (5px bar, 2px tick, `Unavailable` + disabled track when
>   unknown), Tasks 36 heading/rows (icon 18 at 18, text 16 at 40); Files header
>   36, rows 34 (indent 14/depth, chevron 16/+8, folder 18/+26, text 16/+42,
>   selected = 8% white + `C_HAIR` + ink); Widgets header 36, rows 40 (16 medium
>   title max w−108, 32px edit/refresh/X at w−82/−50/−18, icons 18); divider
>   10+1+10 `C_HOVER_STRONG`; Files/Widgets split 50/50 min 170/150; widget
>   markdown strips HTML tags/blank lines and renders at 0.72 heading scale.
> - **File viewer:** 52px header, crumbs 16, actions 36px 20px icons at w−30/
>   −72; 15px meta; `C_CODEBG` card radius 12 border `C_CODEBORDER` 16/14 pad;
>   mono 16 with 46px right-aligned line-number gutter + syntax colours for
>   ≤1200-line files (fallback single wrapped mono label); column max 1100.
> - **Hero:** logo 48, wordmark 28, no subtitle; 28px sentence `What should we
>   build in Project ▾` (lead muted, inline medium ink trigger, no pill box,
>   borderless hover 48px trigger); stacked narrow = lead 24 + trigger 21;
>   picker 400px anchored 8px below trigger, rows 54, tile 24, name 16, path 15.
> - **Composer:** card radius 16, neutral `C_HAIR` → `C_HOVER_STRONG` border
>   (never teal), margins 16/14/12/12; compact **single-line minimum**
>   TextEdit 20px inline with a 36px send/stop circle on the right (no footer
>   band; placeholder `Ask anything` rendered as `RichText` 20px `C_FAINT`,
>   hidden while running); grows/scrolls past 232px; button enabled `C_LINK`
>   + `Send (Enter)` tooltip, empty `C_TRACK`+`C_MUTED`, running red
>   `#dc4b4b`/hover `#ef5a5a` square + `Stop (Esc)`; Esc stops a run; submit
>   sets `follow=true`. All other `hint_text`s (search 18px, settings/add/
>   widget fields 18px) also pass RichText at the field font.
> - **Settings:** controls 40px high (inputs 10/8 pad, buttons 16 pad/18 icon,
>   chips 40, icon buttons 36), keycaps 30px mono 14, row padding 14 + 28 gap,
>   nav 272px (search 42, group 32, items 44, results 68), content header 60,
>   modal shadow, active chip `C_HOVER_STRONG` + `C_MUTED` border.
> - **Add project modal:** height `204 + list_h` (rows 44, empty 26), 36px
>   header (title/X centered y+18), input row y+52 h52, field-only 2px teal
>   focus ring, primary teal CTA 40px + Enter keycap mono 14, status at +44
>   y+18, suggestion rows 44 (icon 18 at 20, text 16 at 44, selected left bar),
>   layered shadow.
> - **Widget modal:** 440px (404 content), 18px padding, drop shadow; 40px
>   fields (10/8 pad), labels 16 `C_SOFT`; real segmented Kind track 40px equal
>   thirds; action row indented 76px; reserved 24px error slot.
> - **Toasts:** shadow, 16/12 padding, 18px icon, 10px gap, surface `#202026`
>   (error `C_ERR_BG`).
> - **Chat:** lane 880px; user bubble `#1c1c22` radius 16 14/11 pad max 80%;
>   prose 20px gap 0.34 row height, paragraph gaps 8; work rows 28px
>   (chevron 14 at +7, label 16 at +22, full-row hover), `Thought` preview,
>   failure X + "failed"; code fence radius 8, `C_CODEBG`/`C_CODEBORDER`,
>   34px header, mono 16; tables 18px, header fill `#1c1c23`, rounded border,
>   12px cell pad, centred cells, full-lane stretch, separators between rows;
>   copy fixed width + `Copied` 1.5s; inline code 18; links `C_LINK_PROSE`;
>   blockquote bar 3px `#555660`; task boxes 18px; live reasoning above live
>   Markdown answer + `▌`; "Working… Ns" while waiting; error card `C_ERR_BG`
>   + red border/hint + 32px `Retry` (re-runs `last_prompt`, removes error,
>   no duplicate user bubble); `Done · N tools · Xs` end line always; stopped
>   runs flush partial + `Stopped.` note; loaded sessions estimate `ctx_tokens`
>   from transcript; `meta.json.title` persists thread titles.
> - **Scrollbars:** floating, bar width 8, dormant 6, inner margin 4, min
>   handle 28.
>
Single source of truth for colour, type, geometry and interaction in the
current `minag-gui` (egui 0.38). Values are constants in `src/gui_main.rs` /
`src/gui_util.rs`; the code is the implementation and this sheet is kept in
sync with it. Earlier design passes are historical (`POLISH.md`, `PARITY.md`,
`EXTRAS.md`, `UI-AUDIT*.md`).

## Surfaces & ink

| Token | Value | Role |
| --- | --- | --- |
| `C_BG` | `#0f0f11` | window/transcript canvas, Settings content, composer input fill |
| `C_SIDE` | `#141417` | left sidebar, right workspace panel, Settings nav column |
| `C_RAISED` | `#18181c` | composer card, user bubble, Settings cards, Add-project/New-widget modals, toast, project-picker card, monogram tiles |
| `C_CODEBG` | `#151518` | fenced code blocks, file viewer code surface |
| `C_HAIR` | `#2b2b32` | 1px borders, dividers, card strokes (crisper on raised cards) |
| `C_HOVER_SIDE` | `#222225` | hover fill on `C_SIDE` rows/buttons |
| `C_PRESS_SIDE` | `#26262a` | active/selected row, active toggle fill, active chip, monogram tile |
| `C_HOVER_STRONG` | `#303036` | hover on rows resting on `C_PRESS_SIDE`; neutral composer hover/focus outline |
| `C_HOVER_BG` | `#1d1d20` | hover fill on `C_BG` (header icons, copy controls) |
| `C_SELECT` | `#393254` | text selection |
| `C_INK` | `#ededf0` | primary text, active icons, card titles |
| `C_SOFT` | `#c9c9cf` | body labels, idle titles, code text |
| `C_MUTED` | `#a6a6b0` | secondary text, section labels, inactive icons |
| `C_FAINT` | `#8e8e98` | metadata, paths, timestamps, placeholders, disabled glyphs |
| `C_LINK` | `#0096af` | the single interactive accent: links, focus rings (2px), primary buttons/send, running state; never a passive status colour |
| `C_SEND_HOVER` | `#00b0c7` | primary/send hover |
| `C_OK` | `#34d399` | connected/healthy dot, completed task check + all-done count, success toast/copy check |
| `C_WARN` | `#fbb900` | context ≥80% value + bar, unsent-draft tint (4% over side) |
| `C_RED` | `#f87171` | errors, offline dot, destructive hover, context ≥90% |
| `C_TRACK` | `#3d3d45` | context bar track on `C_SIDE`/`C_RAISED` |
| `C_TICK` | `#b4b4ba` | auto-compaction tick on the context bar |
| `C_CHEV_DIM` | `#6f6f7a` | file-viewer breadcrumb separators |

Semantics: active/selected = dark raised fill + ink (never teal); connected =
green dot; running/focus/primary = teal; warning/error = amber/red only at
thresholds or failures. Informational values (model name, offline model,
context row) stay neutral ink/soft; a dot/status word carries state. The
composer card never gets a coloured focus border (T3 inspiration: neutral
card outline only).

## Typography

Constants in `gui_util.rs`: `T_MICRO 13` · `T_SMALL 14` · `T_UI 16` ·
`T_PROSE 17` · `T_MONO 14` · `T_MONO_MICRO 13` · `T_TITLE 19`.

- Faces: `fc-match sans-serif` (Noto Sans Regular), and real `Medium`, `Bold`,
  `Italic`, `BoldItalic` families (`fm()`, `fb()`, `fi()`, `fbi()`); fallback
  paths are verified readable before loading. Mono: `fc-match monospace`
  (Noto Sans Mono). Never `.strong()` or weight 600 (fontconfig maps 600 to
  Black here).
- Roles: `fm(T_UI)` project/thread titles, settings row titles/nav labels,
  hero project chip; `f(T_UI)` body labels, inputs, transcript UI;
  `fm(T_SMALL)` buttons/details action rows; `f(T_SMALL)` secondary
  rows/tree labels/crumbs; `f(T_MICRO)` metadata, timestamps, paths, section
  labels; `fm(T_MICRO)` section headings/counts/key labels; `T_PROSE 17`
  prose + composer; `fb(T_TITLE)` settings/modal section titles and wordmark
  (hero wordmark `fb(28)`); Markdown h1–h6 = 22/20/18/16/15/14.
- Prose line gap factor 0.32 of `row_height(T_PROSE)`; paragraph spacing 6.
- Icons: hand-painted 24-unit Lucide-style strokes with optical stroke
  `clamp(size × 0.09, 1.25, 1.9)` and scaled corner radii/dot sizes. Set:
  ChevRight/ChevDown/ChevUp, Plus, X, Refresh, ArrowUp, Square, Search, Panel,
  Sidebar, Gear (sliders), Folder, FolderOpen, FolderPlus, SquarePen, Copy,
  Check, Trash, Info, Server, Keyboard, FileText, Circle, CircleDot, Pencil.
  Sizes: 18 header toggles/sidebar nav/details actions/file actions/send;
  16 buttons, section/refresh/plus/project actions, widget actions; 14–15
  chevrons/tree icons; 16 task glyphs. Hit zones are 28–32px (icon-only
  buttons 32px). Monogram tiles are unified 20×20, radius 6,
  `C_PRESS_SIDE` + 1px `C_HAIR`, `fm(11.5)` `C_SOFT`.
- Text alignment rhythm: sidebar text column at x+40 for icon rows/monogram
  rows (icon centers 20; folder monogram tile at 10; witness Settings footer,
  Add project row, project names, thread titles; reveal rows chevron center
  20 + label 40); picker rows text at +40 (tile at +10); panel section
  labels/tile at +2, project text at +30 (8px tile gap); settings rows
  left/right aligned on one 24px gap grid; work rows chevron center +7,
  label +20.

## Layout

- **Left sidebar**: 280px, full height, `C_SIDE`, 1px `C_HAIR` right border,
  12px inner margins. Top: 38px search row (Search 18, inline input, 26px
  clear slot, hover/focus `C_HOVER_SIDE`, radius 9) + 32px SquarePen New-thread
  button (tooltip `New thread in <project> (Ctrl+N)`; opens Add project when
  no projects). No tabs. Content (scroll): **Drafts** block (non-empty
  virtual drafts, newest first) → project folders → `Add project` row (36px,
  FolderPlus 18 at 20, medium label 16 at 40) → pinned 36px Settings footer
  (gear 18 at 20, label 16 at 40, active `C_PRESS_SIDE` + ink).
- **Draft card** (58px, radius 8): line 1 = SquarePen 14 + project monogram
  tile 16 + project name 13 medium muted + hover/focus-only 28px X
  (`Discard draft`); line 2 = first non-empty prompt line, whitespace
  collapsed, 14 medium ink, x+12. Rest fill = 4% warm tint over side, hover
  `C_HOVER_SIDE`, active `C_PRESS_SIDE`. Empty drafts are never listed.
- **Project folder**: 36px header, radius 8, hover `C_HOVER_SIDE`; 20px
  monogram tile at 10, 16 medium name at 40 (`C_INK` active project, `C_SOFT`
  otherwise), count 13 right-aligned at w−34 only when collapsed, 28px `+`
  zone centered w−38 revealed on row hover or focus (always tabbable, tooltip
  `New thread in <name>`), 14px chevron at w−16 (down expanded/right
  collapsed). Name truncation never underlaps count/plus (`w−104−count`).
- **Thread rows**: 40px inside folders, radius 6, title 16 at x+40 (medium +
  ink when active), trailing 13px relative time right-aligned at w−12;
  active `C_PRESS_SIDE`, hover `C_HOVER_SIDE`. Search results replace the
  list with flat 52px two-line rows (title 14 medium y+16, `project · time`
  13 muted y+39). Preview = 6 threads + active thread, then a 40px
  “Show N more/less” row (Chevron 16 at 20, label 14 at 40). Keyboard focus
  gets a 2px `C_LINK` inset ring on rows/buttons.
- **Header** (top panel, 56px = 8 + 40 + 8, 24px side padding): left crumb =
  project basename 14 muted (pixel-ellipsized to `clamp(28% width, 96, 220)`)
  + `/` + thread title 16 medium ink (pixel-ellipsized against measured right
  side; draft fallback `New thread`). Right (RTL): optional Settings gear
  (18) only when the sidebar is hidden; **workspace-panel toggle** (Panel 18,
  32×32, active = `C_PRESS_SIDE` + ink, tooltip Hide/Show/needs-room);
  sidebar toggle (Sidebar 18, 32×32, active same); local-model chip =
  status dot 3.5px in an 8px box (`C_OK` connected / `C_RED` offline /
  `C_FAINT` probing) + model 13 muted (never red) + context suffix 13 faint
  **only while the right panel is not actually shown and the context is
  known** (context appears exactly once).
- **Right workspace panel** (docked `Panel::right`, resizable, open by
  default; toggle header icon or `Ctrl+Shift+B`): `C_SIDE`, 1px `C_HAIR`,
  12px L/R and 10px T/B insets. Responsive width:
  `avail = vw − sidebar − 320`; shown when open and `avail ≥ 260`; width
  `clamp(right_panel_w or 360, min(300, hi), hi)` with `hi = min(560, avail)`
  (1896 → 360, 938 with sidebar → 338, 800 with sidebar → auto-hidden;
  clicking the toggle while auto-hidden closes the sidebar to make room).
  Three stacked sections in a fixed column:
  1. **Details block** (natural height): 46px project row (20 tile at +2,
     16 medium name + 13 faint path at +30, Copy + FolderOpen 32px icon
     buttons at right w−50/w−16); 32px Context row (13 muted `Context window`
     at +2, measured label + 12px gap, 4px track from x≈102 to value−12, fill
     4px min 8px neutral `C_SOFT` below 80% / `C_WARN` 80–90 / `C_RED` ≥90,
     1.5×11 tick at auto-compact, 13 medium value right-aligned at w−2 or
     `—` when the context window is not yet known; full tooltip); Tasks block
     hidden when no plan: 32px heading (`Tasks` at +2 + `done / total` 13
     medium right-aligned at w−34, `C_OK` when all done, 32px chevron toggle
     centered w−16 with 7px hover fill) with 32px rows (16px glyph at 18:
     Check `C_OK` completed / CircleDot `C_LINK` running / Circle `C_FAINT`
     pending; goal 14 at 34; completed/pending muted, running ink; list cap
     `clamp(panel_h × 0.25, 96, 208)` in its own scroll; collapsed shows the
     current step or `All done`).
  2. **Files** (own scroll): 32px header `Files` at +2 + Refresh 32px (center
     w−16); tree rows 30px, indent `depth × 16 + 2`, chevron 14 at +8,
     Folder/FolderOpen or FileText 15 at +24, label 14 at +38, hover
     `C_HOVER_SIDE`, selected file `C_PRESS_SIDE` + ink, 2px focus ring;
     hidden dotfiles/target/node_modules; capped +N more rows are 30px hover
     rows with ChevDown + label; empty folder hint `No files in this folder.`
     Divider 8+1+8 `C_HAIR`.
  3. **Widgets** (own scroll; lower 45% when widgets exist, min 110; or
     88px header+hint when none): 32px header `Widgets` at +2 + `+` (center
     w−16, tooltip `New widget`; opens New widget modal, name auto-focused).
     ALL widgets render unconditionally — text/list and extra `filetree` roots
     (capped 12 rows, wrapped in `push_id`) — each with a 32px title row
     (14 medium name at 10, ellipsized leaving 122px, 28px Edit Pencil at
     w−80, 28px Refresh for list at w−48, 28px remove X at w−18 hover red)
     and inset body (12/10 margins; `.md` text rendered through the prose
     Markdown renderer first 14 lines + “N more lines”, other text selectable
     mono first 30 lines, list shows worker output or `no output`,
     `loading…`, timeout). Empty hint: `No widgets yet.` No visibility
     toggle. Widgets are also **agent-manageable**: the agent `widget` tool
     supports list/create/update/remove (create upserts; update changes
     name/kind/spec; relative paths resolve against the workspace; list runs
     in the workspace with a 2s timeout) writing `~/.minag/widgets.json`. The
     GUI reloads on file mtime and immediately on any `widget` tool call
     event, so agent-created widgets appear in the panel during the run. The
     row pencil opens the modal prefilled in edit mode (`Edit widget`; Save
     calls action `update`).
- **File viewer** (center, opened by clicking a file in the right Files tree;
  right panel stays visible with the row highlighted): 48px subheader with
  bottom hairline, breadcrumbs 14 (ancestors `C_MUTED`, current `fm(14)`
  `C_INK`, 14px `ChevRight` `C_CHEV_DIM` separators, leading segments
  collapsed to `…`), right 32px Copy (`w−68`) and Close (`w−28`) actions;
  scroll area id keyed per relative path; 13 faint meta line; `C_CODEBG`
  code card radius 12, 1px `C_HAIR`, 18×16 padding, mono 14 selectable
  wrapped text; column `(avail − 48).clamp(200, 1100)` centered; binary /
  non-UTF-8 files show a size notice; copy raises a `Copied` toast; read cap
  300 KB / 6000 lines. Esc/X closes and returns to chat with draft preserved.
- **Draft hero** (empty transcript): logo 56, wordmark `fb(28)`, **no
  subtitle**; heading `What should we build in [project ▾]?` where the project
  chip (20 tile + 16 medium name + ChevDown 14, 34px tall, radius 8) opens
  the project picker (project rows with monogram/name/path/check +
  `Add project…`; no `Start in` label; choosing a project moves the current
  draft with its text; outside click/Esc closes it). At narrow widths the
  heading stacks above the chip. Composer below; **no hint line** (shortcuts
  live in Settings › Keyboard).
- **Composer** (dock + hero): T3-style card: radius 16, `C_RAISED`, 1px
  `C_HAIR` outline that lifts to `C_HOVER_STRONG` on hover/focus (neutral,
  never a coloured focus border), inner margins 16 L/R, 12 top, 10 bottom.
  Body = `TextEdit::multiline` 17px `C_INK`, placeholder `Ask anything`
  (`C_FAINT` via `weak_text_color`), frame inner margin left 2 right 2 top 2;
  single-line minimum, grows with content, scrolls internally past 208px
  (hidden scrollbar, no overflow). In-card footer row 34px: left = run state
  (`Running…/Stopping… Ns` teal) or transient status (6s, muted, ellipsized;
  `Ready.`/`New thread.` filtered); right = 32px circular send/stop button
  (radius 16, icon 16; enabled `C_LINK` hover `C_SEND_HOVER` with `C_BG`
  glyph; empty `C_PRESS_SIDE` + `C_FAINT`; running `Ico::Square`; keyboard
  focus draws a 2px inner ring `C_LINK`/`C_BG`). `want_focus` returns focus
  after hero→dock or draft switches. Enter sends only from the focused
  composer (Shift+Enter newline). The old separate status row under the dock
  card is gone — status lives inside the card footer.
- **Settings modal**: dim scrim black α150, modal `min(viewport−48,
  1280×960)` centered, radius 16, `C_BG`, 1px `C_HAIR`; nav column 264px
  `C_SIDE` (64px icon rail when modal width < 760) with 12/14 insets:
  38px search row (Search 18 at 17, input text at 38, `/` keycap 22 or 28px
  clear; `/` focuses unless a text edit is focused), group headings 28px
  13 medium muted, items 38px radius 8 (18 icon at 20, 16 medium label at
  40; active `C_PRESS_SIDE` + ink; hover fill) and 56px two-line search
  results (title 16 medium + `Page / Section` 13 muted; click commits,
  jumps to the page, scrolls+highlights the matched row for 1.6s). Content:
  56px header (`Settings › Page`, 24px left pad, 14 Chevron with 8px gaps,
  32px Close at w−28); scroll column `(avail−56).clamp(260, 920)` centered,
  28 top / 36 bottom. Sections 32px apart: `fb(19)` title (no section
  descriptions) + `C_RAISED` card radius 14, 1px `C_HAIR`, 20px side
  padding, 1px dividers, rows 16px vertical padding: 16 medium title (plus
  optional data-only desc like project path · thread count or connected
  model · context) left, 24px gap, right control column. Explainers are gone
  from every settings row; pages with a single card (Keyboard, About) start
  directly with the card — the breadcrumb already names the page.
  Controls: text input 36px (outer width = requested control width, radius
  8, `C_BG`, 1px `C_HAIR`, inner padding 10/7, `C_INK`, 2px teal focus ring);
  outline/primary buttons 36px radius 8 (14 medium, 14px padding, 16 icon
  with 8 gap); icon buttons 32px radius 8; chip groups wrap (`s_chip_flow`)
  36px chips radius 8 with 8 gap, active `C_PRESS_SIDE` + `C_HOVER_STRONG`;
  keycaps 26px mono 12.5 radius 6, chords split on `+`; Default pill 26px
  radius 13 `C_PRESS_SIDE`.
  - **Model & server**: Server (Base URL, Model, Reasoning effort chips
    Default/none/low/high/xhigh, Connection — desc only when connected:
    `<model> · <ctx> tok`; right dot/status `Connected`/`Offline`/`Probing…`
    (`C_OK`/`C_RED`/`C_FAINT`), Detect model 36px button, Presets chips);
    Generation (Max tokens, Max turns, Temperature). Text fields commit on
    blur/Enter via `commit_settings_fields` (validates, saves, toasts `Saved`,
    probes on Base URL change; invalid values revert with red toast). Commit
    also runs before Esc/X/backdrop, page switch, search jump and Add project
    / New thread actions.
  - **Projects**: `Default project` (Project folder input; Actions Copy path
    / Open folder for the default project); `Your projects` (Add project row
    with outline `Add` button opening the modal with origin Settings;
    per-project rows: title 16, `<path> · N threads` 13 desc, right-aligned
    fixed 32px trailing slot (Trash for non-default, blank for default) +
    `New thread` 36px button + `Default` pill on the default row; New thread
    commits and opens a draft in that project, closing Settings; remove
    guards default/active view).
  - **Keyboard**: single card (no heading/description), 6 rows (Send message
    Enter, New line Shift+Enter, New thread Ctrl+N, Toggle sidebar Ctrl+B,
    Toggle right panel Ctrl+Shift+B, Close Esc) with split keycaps; no row
    descriptions.
  - **About**: single card (no heading/description) with Version `v0.1.0`
    and Active model (`model · ctx tok`, plus ` · offline` when offline,
    neutral color); Data section (no description) with Settings/Sessions/
    Widgets paths and Copy buttons.
- **Add project modal** (origin-aware: Sidebar / Settings / Project picker):
  width `(vw−48).clamp(380,620)`, top `max(16% vh, 24)` clamped to fit, height
  `190 + list_h` (list rows 40px, `list_h = 24` when empty), radius 16,
  `C_RAISED`, 1px `C_HAIR`, 14px inner padding: 32px header row (`Add project`
  `fb(19)` + 32px X, both centered on y+16; no subtitle); input row at y+46,
  48px (radius 10, `C_BG`, focus teal 1.5px / error red border, Folder 18 at
  18, field text at 38, placeholder `~/projects/my-app`, 162px CTA button
  `Add project`/`Open` + `Enter` keycap 46×24, enabled raised/ink, invalid
  quiet); 20px status line 16px below the row (blank when empty / `Already in
  your projects` / resolved short path / `Folder not found` / red detail
  after submit / `That's a file, not a folder.`); 24px `Folders` label + up
  to 6 folder rows 40px (Parent folder with ChevUp first when browsing;
  Folder 16 at 18; 14 label at 38; `Added` marker; hover/selected fills; read
  from `default_project.parent()` when empty, or parent of typed path
  filtered by case-insensitive prefix; hidden dirs excluded unless prefix
  starts with `.`). No footer hint row (the CTA carries the Enter keycap; Tab
  completes). Keyboard: autofocus + retain focus on completion, Up/Down
  cycle selection, Tab completes (first non-parent match by default) and
  keeps focus, Enter submits valid dirs, completes the highlighted/first
  non-parent match when the field is not yet a directory, otherwise submits
  to surface errors. Outcomes: Sidebar new → add + move empty draft (or open
  a new draft if a loaded thread/non-empty draft is showing; running →
  add/expand only); Sidebar existing → open latest thread or draft; Settings
  → add + keep Settings open, no default change; ProjectPicker → move active
  draft with text, update view/default. Errors stay inline and keep the modal
  open. No success toasts for add/open/remove/draft-discard; copy actions
  toast `Copied`.
- **New widget modal** (`New widget` / `Edit widget`): 440px window (408
  content), radius 16 `C_BG`, 16px padding, title `fb(19)` + 24px close X, no
  description copy; 76px label column (`Name`, `Kind`, `File`/`Root`/
  `Command`, 14 muted, vertically centered on the 36px controls), fields
  332px wide, 36px tall, 10/7 inner padding, radius 8, `C_RAISED` + `C_HAIR`;
  kind segmented buttons (File tree/Text/List, 36px, active `C_PRESS_SIDE`);
  minimal example placeholders (`docs`, `README.md`, `git log --oneline -5`);
  inline error; 36px primary `Add`/`Save` + outline `Cancel`; Enter submits,
  duplicate-name validation, name autofocus. New mode starts cleared; edit
  mode prefills from the widget and saves via action `update` (id stays
  stable unless renamed); save clears list/io/dir caches.
- **Toasts**: radius 12 `C_RAISED`, 1px border (`C_HAIR` success / `C_RED`
  error), 14/10 padding, allocated 16px icon (Check `C_OK` / Info `C_RED`)
  with 8px gap to `T_SMALL` `C_INK` text; 2.4s success / 4.2s error, paused
  while hovered, click-to-dismiss; anchored bottom-right of the central area
  (left of the right panel when shown) or bottom-centre inside
  Settings/Add-project. Used sparingly: save/validation errors, `Saved`,
  `Copied`, probe results; no toasts for actions whose result is already
  visible (add/remove project, draft discard, open folder).
- **Radii**: 16 composer/modals/cards/wordmark containers, 14 settings
  cards, 12 code surfaces/toasts/file code, 9 search row, 8 rows/buttons/
  inputs/chips/toggles, 7 icon buttons (28px), 6 segmented thumbs/small
  buttons/tiles, 5 monogram (20px tile uses 6), 2 bars.

## Project / thread state model

- `projects: Vec<String>` (canonical paths, persisted) is the sidebar library.
- `default_project` (persisted as `settings.json.workdir`) is where new
  threads start after restart / from Settings; `cfg.workdir` is the active
  view project (thread or draft) used by header, Details, Files tree, and
  agent cwd. Opening a thread aligns both to its recorded project; changing
  Default project or adding from Settings never changes a loaded thread's
  view project.
- **Virtual drafts**: `pending_drafts: Vec<ProjectDraft { id, project, text,
  created_seq }>`, `active_draft: Option<u64>`. `cfg.session_dir == None` for
  a draft; no filesystem writes until first send (`materialize_active_draft`
  validates the project dir, allocates the session dir + meta, removes the
  draft, reloads sessions). Empty drafts are reused per project and never
  listed; non-empty drafts appear as Draft cards and preserve text across
  navigation and project switches. Discard removes the draft and falls back
  to the latest thread in that project or a fresh empty draft.
- Top `+`/Ctrl+N target the active project; folder `+` opens a draft in that
  project without touching other threads; opening a session never cancels a
  running turn. Navigation (thread/draft switch, folder `+`, New thread from
  Settings) is blocked while a turn runs with toast `Agent is running — stop
  it before switching threads.` Add project is still allowed (adds/expands
  only). The composer text is saved per draft/session, so no cross-thread leak.
- Header crumb, right panel Details/Files/Widgets, and context usage all
  follow the active view. Sidebar search filters thread titles/projects and
  clears on navigation; Esc clears a non-empty search.

## Markdown rendering

- Prose on canvas (no assistant card); user turns right-aligned `C_RAISED`
  bubbles radius 16, max 80% capped 640px, padding 14/10, prose 17px. Live
  answer text streams through the same Markdown renderer with a `▌` cursor
  instead of snapping from plain text to rich text at the end.
- Inline code/bold/italic/strike/links/images; code chips 5px radius.
- Headings 22/20/18/16/15/14; lists with painted bullets (r≈2.2px centered
  on the prose row), numbered markers right-aligned in a 32px gutter, and
  task checkboxes painted as 15px rounded squares with `Ico::Check` `C_OK`
  (no Unicode ☐/☑ glyphs).
- Fenced code: `C_CODEBG` card radius 10, 28px header with language 13 and
  icon+`Copy` control, mono 14 syntax highlight, 16px side padding, soft
  wrapped; unclosed fences render. Final answers end with a quiet
  right-aligned icon+`Copy` control (24px row). Copy buttons keep a fixed
  width (no layout jump) and show `Check + Copied` for 1.5s after clicking.
  Error card: red dot + classified headline + detail.

## Interaction rules

- Enter sends only when the composer has focus; Shift+Enter newline;
  Ctrl+N new thread; Ctrl+B sidebar; Ctrl+Shift+B workspace panel; `/`
  focuses Settings search unless a text edit is focused; Esc dismisses the
  topmost overlay (Add project → New widget → Settings → project picker →
  file view → active search) even when an overlay field has focus.
- Follow-to-bottom: wheel up over transcript releases follow; jump-to-bottom
  appears only when released, overflowing and not at bottom; panel/sidebar
  wheel events do not affect follow.
- Work rows: 24px rows with a 12px chevron at x+7 and 14px label at x+20 —
  `› Used N tools` (red exit badge on failure, expandable to mono
  command/output lines indented 16px), and reasoning chips labelled `Thought`
  when completed (collapsible, persisted `reasoning_content` re-renders in
  order). While a run is active the live reasoning row reads `Thinking` and
  shows the streaming tail indented 20px; live answer text is Markdown. Turn
  summary shows tool count + wall time.
- Local-model data come from one `/v1/models` probe (loaded model id, context
  length, reasoning efforts; `/props` fallback then 131,072 for the agent's
  compaction window). GUI `ctx_window` starts at 0 = unknown (`—` in the
  panel, no header suffix) until a probe answers — no invented 131,072.
  Probes are silent from startup and automatic: while offline they retry
  every 2s (so starting the local server after minag maps the model + context
  within seconds), while online they refresh every 20s, and an agent request
  error schedules an immediate re-probe; silent probes never touch status or
  toasts. Detect/preset probes toast results.
- File tree expand/collapse keys, caps and 2s dir cache; hidden heavy dirs;
  per-path viewer scroll; widgets.json `{"custom": [...]}` reloads on mtime
  and on widget tool events; list widgets run on a worker thread bounded by
  `timeout --kill-after=1s 2s` (launch/first paint, 15s cache) and never
  block the UI.
