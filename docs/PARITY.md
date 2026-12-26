# Parity & GUI depth

> **Historical document.** The app has moved on since this milestone (T3-style UI pass, Qwen-first defaults, threaded widgets, markdown/table rewrite, modal scrim, etc.). For the current contract see `docs/DESIGN-SHEET.md`, `docs/UI-AUDIT.md` and `docs/T3-REFERENCE.md`; the source is authoritative.


Continuation of `minag` (Phase 1 CLI, Phase 2 desktop app, POLISH, EXTRAS).
Option 1 = FreeHand parity subsets; option 3 = GUI depth. The agent core is std-only Rust
(the GUI binary uses egui/eframe);
E2E-tested against the real Muse Glimmer llama-server on `127.0.0.1:8083`
against `~/Projects/F-15C`.

## Parity

### Snapshots — `src/snapshots.rs`, `minag snapshot`

Git-backed checkpoint of a workdir, recorded in `<session>/snapshots.json`:

```sh
minag snapshot checkpoint [--label TEXT] [--session DIR] [--workdir DIR]
minag snapshot list [--session DIR]
minag snapshot restore <id|commit-prefix> [--session DIR] [--workdir DIR]
```

- `checkpoint`: inits git if needed, `git add -A`, commits with
  `-c user.name=minag -c commit.gpgsign=false` (the global
  `commit.gpgsign=true` otherwise hangs on a passphrase prompt), records
  `{id, label, created, commit}`. Ids are millisecond+pid unique.
- `restore`: `git checkout -f <commit>` (full checkout, discards dirty files).
- `--session` defaults to the most recent session under `~/.minag/sessions`.

### Daemon — `src/daemon.rs`, `minag daemon`

```sh
minag daemon start [--workdir DIR] [--session DIR] [--base-url URL] [--model NAME] ... <task>
minag daemon status
minag daemon stop
```

- `start` spawns a detached `minag --daemon-child` (stdout/stderr → `~/.minag/daemon.log`),
  writes `~/.minag/daemon.json` (`pid`, `session_dir`, `workdir`, `started_at`, `task`),
  refuses a second daemon while one is alive.
- The child runs the agent and writes `~/.minag/daemon-status.json`
  (`state`: `done`/`error`, `final`, `error`, `finished_at`).
- `status` reports pid state plus the status file; `stop` SIGTERMs the pid and
  removes `daemon.json`.

### MCP — `src/mcp.rs`, `minag mcp`

Newline-delimited JSON-RPC 2.0 over stdio: `initialize`, `notifications/initialized`,
`ping`, `tools/list`, `tools/call` (tool `bash`, `inputSchema` with required `command`),
`isError` from the exit code. `agent::run_bash_with_code` exposes the exit status.

### ACP — `src/acp.rs`, `minag acp`

Newline-delimited JSON-RPC 2.0: `initialize` (validates `protocolVersion` positive int
and `clientCapabilities` object, replies `protocolVersion: 1`, `agentInfo`,
`agentCapabilities` with `loadSession`/`promptCapabilities`/`mcpCapabilities`,
`authMethods: []`); pre-`initialize` requests → `-32600`.
`session/new` → `{sessionId}`; `session/load` → `{}`; `session/prompt`
streams `session/update` notifications (`tool_call`, `tool_call_update`,
`agent_message_chunk`) then replies `{stopReason: "end_turn"}`.
`session/cancel` is a notification; it sets a flag the next prompt checks
(the synchronous handler can't be interrupted mid-run — documented limitation).

### Web UI — `src/web.rs`, `minag web [--port 8080]`

Std-only HTTP server: `GET /` renders a task form plus the session transcript;
`POST /run` runs the agent synchronously and re-renders with the final result.
Each connection is handled in a thread. HTML escaping applied to all content.

## GUI depth — `src/gui_main.rs`

- **Caret/selection editor** (`EditorState`): byte-offset cursor + selection range,
  rendered as line divs with a `▌` caret marker and highlighted selection.
  Arrows (char/line), Home/End, Ctrl+Home/End, Shift-select, Ctrl+A, Delete,
  Backspace, Tab (two spaces), Ctrl/Cmd+Enter submits, Enter inserts a newline.
  Ctrl+C copies the selection, Ctrl+V pastes from the clipboard.
- **Session history browser**: `📁 Sessions` toggle lists `~/.minag/sessions`
  (newest first, label = first user message); clicking loads the transcript
  read-only into the view.
- **Reasoning persisted**: a `thinking:` line is pushed into the transcript on
  `ToolCall`/`Final` before the accumulated reasoning is cleared.

## E2E evidence

- Snapshots: two checkpoints + list; restore reverted `a.txt` from `three` to
  `one`; prefix restore also works.
- Daemon: `start` → `status` running → completed with the correct answer
  (`source-register.md`, 263,658 bytes); second `start` refused; `stop` OK.
- MCP: initialize, `tools/list`, `tools/call` with `isError` true/false, unknown
  method → `-32601`.
- ACP: pre-init `-32600`, initialize, `session/new`, prompt streamed 128
  `session/update` notifications, final `stopReason: end_turn`.
- Web: `GET /` renders form; `POST /run` returns the result and a 7-entry
  transcript.
- CLI and `minag-gui --selftest` on F15: correct answers, exit 0.

## Known limits

- ACP `session/cancel` only takes effect before the next prompt (synchronous handler).
- Web UI is single-task-at-a-time per request; no auth.
- GUI editor is plain text (no IME, no undo/redo).

## GUI toolkit migration: gpui → egui/eframe (2025-12-23)

The desktop shell (`src/gui_main.rs`) was rewritten on **egui/eframe 0.38.1**;
the gpui dependencies were removed from `Cargo.toml`. The agent core
(`agent.rs`, daemon, MCP, ACP, web, snapshots) is untouched.

Why: gpui-ce 0.2.2 lacked corner radii, dispatched keys only to focused-path
divs, and cancelled `Task`s on drop. egui gives direct painting (exact FreeHand
palette, radii, spacing), a built-in multiline `TextEdit` with caret and
selection, `ScrollArea::stick_to_bottom`, and native Wayland via winit.

What the egui shell implements:

- FreeHand dark palette and metrics copied from `FreeHand/src/freehand/web/app.css`
  (`#0f0f11` bg, 264px sidebar, 62px header band, 14px/1.55 body type,
  760px centered transcript measure).
- Sidebar: brand, `+ New conversation`, live conversation list, settings entry.
- Header: workdir crumb, conversation title, model chip.
- Transcript: `You:` bubbles, accent-dot tool steps, indented muted tool output,
  faint `thinking:`/`Final` markers, muted compaction notes, red errors.
- Composer: multiline `TextEdit` with hint text, `Ctrl+Enter` submit, 30px send button.
- Settings window: model / base URL / max turns / temperature, server presets,
  apply persists to `~/.minag/settings.json`.

egui 0.38 API notes (differences from older egui docs):

- Panels are unified: `egui::Panel::top/bottom/left/right`, not `TopBottomPanel`/`SidePanel`.
- `eframe::App` requires `fn ui(&mut self, ui: &mut egui::Ui, frame)`; `update()` no longer exists.
- `RichText::font(FontId)` (not `font_id`); `Margin` is integer-only (`symmetric`, `same`, struct literal).
- `Button` has `fill/stroke/corner_radius/min_size/frame(bool)` but no `inner_margin`.
- Repaint: background threads deliver events over mpsc; the UI loop calls
  `request_repaint_after(50ms)` while events drain or a run is active, otherwise
  egui sleeps and streaming updates would freeze.

Test hooks: `minag-gui --demo "<task>"` auto-submits on startup (deterministic
E2E without synthetic input); `MINAG_UI_DEMO_SETTINGS=1` opens the settings
window at startup. Used for the desktop visual audit on workspace 4 against
basalt (8082); screenshots captured with `grim` and reviewed in-thread.

Known environment flakiness (not an app bug): synthetic pointer/keyboard
injection on this Hyprland session intermittently drops events; the app-side
handlers were verified with instrumented builds (pointer press at correct
window coords, editor focus gain, Ctrl+Enter detection) plus the demo hook.

### 1:1 pass against app.css (2025-12-23)

Second refactor pass made the render literal to the stylesheet: Noto Sans /
Noto Sans Mono loaded as the proportional/monospace families (FreeHand's
`--sans`/`--mono` resolve to Noto Sans on this box); composited hover/press
colors (`rgba(255,255,255,.06/.10)` over `--side`/`--bg`); exact paddings
(`#side` 16/12/12 gap 8, `#head` 10/24 min-62, `#log` 20/32/32 with 760px
column, `#composer` 14/10/8/16 radius 16, `.you` 10/14 radius 12 at 14.5px,
rows 5/8/5/24 radius 8 at 13.5px, `.side-head` 11.5px, `#crumb` 11px,
`#hint` 11.5px); step dots 7px with 1.5px faint border and 1px hair thread
line; `.step pre` full column width on `--codebg`; final answers render
markdown fences as mono code blocks instead of raw ``` lines; send button
dimmed to ink@28% when the input is empty.
Fixes from the crop-level audit: `Ui::put()` centers its content by design
(ui.rs `Layout::centered_and_justified`), so sidebar head/rows/foot now use a
left-aligned `scope_builder`; `.you` is a block element in FreeHand and now
spans the full 760px column like the web UI.

### Asset integration (2025-12-23)

egui 0.38 registers no image loader, so minag ships its own: assets/*.png are
`include_bytes!`-embedded, registered through `ctx.add_image_loader` behind a
`bytes://` uri map (the `image` crate decodes PNG only). Rasterized straight
from FreeHand's web assets with rsvg-convert: the brand logo (glyph +
wordmark, natural aspect, 27px tall), plus (New conversation), gear
(Settings foot), send (round button), moreVertical (header icon). Composer and
hint now live in the same centered 760px column as `#log` children, per
`#dock > * { max-width: 760px; margin: auto }`.

Icon provenance (scout-verified 2025-12-23): paths are verbatim from
app.js ICONS (send :13, plus :16, moreVertical :14, gear :41-43); stroke
widths 1.7 base (app.css:84), 2.6 for moreVertical (app.js:59), 2.2 chevron
(app.css:53). Open flags: `stop` is a filled icon (app.css:113) — unused, we
have no stop state; chevron color is theme-dependent — unused, dark-only app.

### Regression sweep vs basalt 8082 (2025-12-23, worker-run)

All six checks pass: CLI agent run (hello.txt written+read, transcript
persisted), snapshot checkpoint/list/restore (git auto-init, gpgsign off),
daemon start/status/stop, MCP stdio JSON-RPC (initialize, tools/list,
tools/call, error paths incl. -32601), ACP session/new+prompt (25
session/update notifications, end_turn), web GET / + POST /run (200/200).
Drift fixed: `minag mcp` now honors MINAG_BASE_URL/MINAG_MODEL like the
other entrypoints (was hardcoded to 8083). Known by-design: ACP sessions
are per-process in memory; help lives in top-level `minag --help`.

### Deviations (2025-12-23 multi-turn capture pass)

- Tool output cap: FreeHand caps `.step pre` at 200px with an inner scroll
  area; the nested egui scrollarea clipped mid-content, so minag caps at 24
  lines plus a faint "… N more lines" pointer. Full data stays in the
  session transcript file.
- Prose markdown: inline `code` renders as mono chips; **bold** stays raw
  (egui RichText has no mixed-weight spans in 0.38).
- `--script "a|b|c"` test hook sends queued tasks back-to-back with a 2.5s
  pause, for deterministic multi-turn captures.

### Feature pass (2025-12-23, post-capture review)

- Stop state: while a run is active the send round shows FreeHand's stop
  glyph (`M8.5 8.5h7v7h-7z`, filled, app.js:15 + `.round.stop` app.css:113);
  clicking it sets an AtomicBool the agent loop polls at turn boundaries and
  before each tool call (mid-stream cancel would ripple through the stream
  callback; local turns are seconds). Cancelled runs write the transcript
  and report "Stopped.".
- Prose markdown: tokenizer renders `code` mono chips, **bold** via
  RichText::strong, [text](url) as --violet (#a48bff dark) per app.css:72.
- Sidebar: Activity nav row toggles a Recent-activity list (last transcript
  line per session, mtime meta); Search sessions input filters rows live.
  FreeHand hides #find behind a quick switcher; minag shows it always
  (deviation, fewer moving parts for a local-only app).

## Rendering stress round (sessions sa/sb2/sc/sd/se/sf)

Two stress sessions against basalt 8082 in `~/Projects/F-15C`: tool-heavy (wc/head/failing cat/write+cat) and
markdown-heavy (headings, lists, table, fences, quote, rule, bold, link, inline code). FreeHand side rendered
through its real `md.js` + `app.css` in a node+chromium harness on the identical model text.

Changed in `src/gui_main.rs`:
- Block-level markdown renderer `render_blocks()`: headings h1-h6 (h5/h6 styled 13.5/12.5 — FreeHand leaves them
  unstyled to UA defaults), `---` rules, blockquotes with left hair bar, bullet/numbered lists with indent levels,
  pipe tables (header muted-bold, hair row borders), paragraphs via `prose_line`.
- Fenced code: per-language token colors ported from FreeHand dark palette (`--syntax-*`, app.css:24-25) —
  keyword `#e5a0cb`, string `#8bc7a3`, number `#d7b87a`, function `#baa7ed`; language label top-left like
  `.code-bar`; copy button only while the pointer is over the block (FreeHand hides its bar buttons until
  hover/focus). Full column width; zero inter-segment spacing; 24-line cap + `… N more lines` kept.
- Tool boxes: empty output renders nothing (`.step pre:empty`); failed runs get red dot + red frame + `exit N`
  meta; stopped runs amber. FreeHand's `.stopped` class is dead CSS (no rule ever toggles it) — our amber state
  is an improvement beyond parity.
- FreeHand weaknesses observed and not copied: dead `.stopped` CSS, unstyled h5/h6, hover-only copy with no
  touch fallback for tool output (we add it to every block), no language label on tool output (intentional:
  tool output is not model prose).

## Parity corrections (post-report pass)

- Links: teal `#0096af` (`--link` dark, app.css:989), replacing the violet guess — model links carry
  FreeHand's `.web-link` class.
- `.say.finish`: green 2px left bar (`--ok` #4ade80, app.css:411) around final bodies.
- `.say blockquote`: left hair bar (app.css:393). Bug found en route: `Ui::cursor().max.y` is unbounded
  (`inf`); heights must use `cursor().min.y` captured after the content.
- Reviewer report persisted: `docs/FREEHAND-RENDER-REPORT.md` (was inline-only; read-only child could not write).
- Report weaknesses #2 (.stopped dead CSS), #8 (h5/h6 unstyled), #3 (unbounded fences), #4 (scroll traps)
  are addressed in minag; #5 hover-only copy is partially improved (tool boxes always offer copy).

## Alignment pass (2026-12-23, round 3)

- Stray hairline above the composer: egui `Panel` draws a separator line on its inner
  edge by default (`show_separator_line: true`, color = `visuals.widgets.noninteractive.bg_stroke`,
  which we set to the hair token). Disabled on left/bottom/right panels; deliberate edges are
  painted by hand (sidebar right hair, rail left hair). FreeHand has no dock separator at all
  (its `#dock::before` is a 22px fade, dropped here because opaque stripes artifact over the rail).
- Composer: single-row layout — multiline TextEdit + 30px send/stop button on one `horizontal_top`
  (button top-aligned with the text line); the old `.bar` row left a dead band above the arrow.
  Composer centers over the transcript column: dock offset = (avail-col)/2 - rail/2 + 6.
- Transcript column: `Panel::right` already reserves the rail width, so the column must not
  subtract it again (double-shift fixed). Single-line galley overflow (egui 0.38 labels do not
  wrap to `set_width`) fixed with manual word-wrap (`wrap_chars`) for bubbles; prose wraps at
  column via multi-line galley; step titles and tree names truncate with ellipsis to measured width.
- Rail sections live in a vertical ScrollArea with bottom padding: panel clip never mid-row.

## Post-refactor state (this round)
- Empty thread = T3 draft-hero adapted: mark (favicon.svg @128px) + 24px wordmark +
  muted line + composer card centered; dock hidden until content exists.
- Scroll anchor: follow off on submit (new turn pinned near pane top), resumes at Final.
- Inline code = one mono chip per run on C_RAISED pill radius 4.
- Block rhythm ~10px; header toggles icon-only with hover text (Ico::Panel added);
  docked composer has no hint line; session rows carry no second-line icon.
- widgets_panel / render_message split into 25 helpers (max cc 12); renders pixel-identical.
- Smoke after refactor: CLI turn, daemon status, MCP initialize all green.
