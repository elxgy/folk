# UI revamp round 6 — deep audit (6 agents) + implementation

Feedback addressed:

- "font still small as shit"
- "chat/chat features like rendering and elements are bad as fuck"
- "look into t3 code how they do it … dispatch agents for each type of work …
  write a doc about changes needed, prints, markings of every shitty thing"

## Audit artifacts (preserved from `/tmp/opencode/ui-r6/`)

Six read-only audit agents ran in parallel, each writing a dense doc + marked-up
screenshots (numbered callouts mapped to findings):

- `docs/audit-r6/01-t3-reference.md` — T3 Code design tokens, typography, chat,
  composer, shell → concrete egui numbers.
- `docs/audit-r6/02-typography-scale.md` — type ramp, off-ramp literals, geometry
  coupling, measurement, annotated hero/chat/settings.
- `docs/audit-r6/03-chat-rendering.md` — 19 chat rendering deficiencies with
  P0/P1/P2, T3 CSS values, annotated chat/fence/table/error captures.
- `docs/audit-r6/04-shell-panels.md` — 39 shell findings (sidebar, header, right
  panel, file viewer, picker, toasts, icons, scrollbars).
- `docs/audit-r6/05-composer-modals-settings.md` — 46 composer/hero/modal/settings
  findings + legends.
- `docs/audit-r6/06-chat-features.md` — 16 chat feature/interaction gaps (F1–F16)
  with roadmap and agent-vs-GUI dependencies.
- `docs/audit-r6/annotated/` — every marked-up source screenshot.
- `docs/audit-r6/after/` — post-change verification captures.

Note: `shots/t3-reference-rendered.png` used during the audit was a mislabeled
minag capture; all T3 numbers in the docs were corrected to T3 source/CSS only.

## Implemented (P0 + high-impact P1)

### Typography & scale (the "small as shit" fix)
- Ramp: `T_MICRO 13→15`, `T_SMALL 14→16`, `T_UI 16→18`, `T_PROSE 17→20`,
  `T_MONO 14→16`, `T_MONO_MICRO 13→15`, `T_TITLE 19→22`.
- Killed sub-ramp literals: keycaps 12.5→14, helper `mono(12)`→14, monogram
  `fm(11.5)`→14, chat inline code `T_MONO+2` (18), code fence label mono 15,
  table 18, Markdown h1–h6 **28/25/22/20/19/18**, wordmark stays 28, hero
  heading 28.
- Geometry grew with the type: sidebar 280→**320**, footer 36→44, search row
  42, thread rows 44 (search two-line 62), project rows 44, draft cards 68,
  add-project 44; header 56 (10+36+10) with 36px toggles / 20px icons;
  right panel default **384** (320–600) with section headers 36 and rows:
  project 56 (tile 24), context 38 (5px bar, 2px tick), tasks 36, files 34
  (chevron 16/folder 18/text 42), widgets 40 (32px controls); widget body
  margins 12/12/8/8; chat lane 820→**880**; composer max height 232.
- Contrast: chat prose/body kept high-contrast; metadata using readable muted
  tones; composer/selection states neutral; header toggle on-state now 10%
  white fill + border (was 1.26:1 on C_BG).
- True cog icon for Settings (was a 3-slider glyph).

### Chat rendering (T3-derived)
- Code fence: surface lifted to `C_CODEBG #1b1b21`, border `C_CODEBORDER
  #3a3a44`, radius 8, 34px header, mono 15 language label, larger copy control;
  line-height and 12px padding.
- Tables: header no longer smaller than body (both 18, header medium/bold ink),
  header row fill `#1c1c23`, rounded outer border, 12px cell padding,
  vertically centred cells, separators only between rows, columns stretch to
  full lane width; floor-scaling fallback kept for narrow lanes.
- Work rows: 28px rows with full-row hover, 14px chevron + 16px label,
  `Thought` chips now show a one-line reasoning preview and expand with a bar;
  failures show a red X + "failed" instead of raw rising mono text; tool output
  indented 22px, mono 15.
- Inline code matches sentence size (`mono(18)`), links use T3 blue-400
  `C_LINK_PROSE`, paragraph gaps 8, prose line gap 0.34 row height, headings
  get real hierarchy, blockquote bar 3px `#555560`, hr color lifted, task
  checkboxes 18px, bullets 2.6px, list/number gutters grown.
- User bubble: radius 16, 14/11 padding, fill `#1c1c22`, max 80% (no 640 cap);
  20px prose, spacing 4/28 top, 18 bottom.
- Copy control: fixed width, no id collision (`next_auto_id`), shows
  Check+`Copied` 1.5s, tooltip; sits under the answer.
- Error card: tinted `C_ERR_BG`, red-alpha border, red dot, muted detail,
  readable hint, **Retry** button (re-runs `last_prompt` without duplicating
  the user bubble; removes the failed error card first); `Open Settings`
  omitted to keep the card minimal (settings reachable via sidebar/gear).
- Live streaming: live `Thinking` row + streaming tail now render **above**
  the streaming answer; answer streams through the Markdown renderer (fences,
  tables, lists render as they arrive) with a `▌` cursor; a "Working… Ns" row
  appears while waiting for first token; streaming follows the new turn
  (`submit` sets follow=true so long threads don't hide the response).
- Stop: Esc while running stops; send button becomes a red stop circle with
  "Stop (Esc)" tooltip; `Stopped.` flushes partial answer + reasoning into the
  transcript as settled content and adds a faint `Stopped.` note.
- End-of-turn: always pushes `Done · N tools · Xs` (or `Done · Xs`) below the
  final answer instead of only for tool runs.
- Session context tokens are recomputed from `transcript.json` on load
  (`agent::estimate_tokens`) so reloaded threads show real usage.
- File viewer: 52px header, larger crumbs/actions, line-number gutter (46px)
  and syntax colouring for files ≤1200 lines (fallback single label above),
  larger mono 16, lifted code surface + border.
- Widget markdown text strips raw HTML tags, drops blank lines and renders at
  0.72 heading scale (no more literal `<p>/<img>` or giant H1s), lists body 14
  lines + remaining count.

### Shell / panels
- Sidebar: rows re-laid out on the bigger ramp; truncation reserve reduced
  (time slot 44, title max = width−100); project right cluster reserves space
  so count/plus/chevron no longer collide; selected file row uses 8% white +
  border; sidebar resize drag handle still not implemented (follow-up).
- Right panel: 384px default, 50/50 Files/Widgets split with min 170/150;
  Details/Context/Tasks spacing retuned; context row shows an explicit
  `Unavailable` disabled state instead of a bare dash; task/file/widget
  headers 16px medium; widget controls 32px; Files selected state visible.
- Header: 56px, 20px icons in 36px zones, active toggles visible, gap 8,
  model dot 8px, context suffix only while panel hidden.
- Toasts: elevated surface (`#202026` / error tint), shadow, 16/12 padding,
  18px icon, 10px gap, stronger border.
- Scrollbars: floating 8px width, 6px dormant, 4px inner margin, 28px min
  handle.
- Project picker: anchored under the hero project trigger (clamped to
  viewport, fallback bottom), 400px wide, 54px rows, tile 24, name 16, path 15.
- New/Edit widget modal: shadow, 18px padding, real segmented Kind control
  (single track, equal thirds), 76px label column preserved, action row
  indented to field edge, reserved error slot, 40px fields.
- Add project modal: layered shadow, 52px input row, field-only 2px teal focus
  ring (no longer wraps CTA), primary teal CTA with inline Enter keycap,
  44px suggestion rows + selected left bar, 15px status, updated height math,
  20/18 icons and 16px labels.
- Settings: bigger controls (inputs/buttons 40px, chips 40, keycaps 30/14px,
  icon buttons 36), row padding 14 + 28 gap, nav 272px with 44px items / 42px
  search / 68px results, breadcrumb header 60, modal shadow, active chip
  stronger fill/border.
- Session title is persisted in `meta.json` (`title`), written when a draft is
  materialised and backfilled on older sessions in `open_session`; sidebar
  labels no longer change when later turns rewrite `transcript.json`.

## Follow-up: compact composer + placeholder size

- Composer reduced back to a compact single-line minimum card (single-line
  TextEdit, inline 36px send/stop circle, 16/14/12/12 margins); removed the
  2-line-min body, footer band and composer status text (run state now lives
  in the transcript `Working… Ns` row + red stop circle; transient states are
  toasts/notes).
- Placeholder text was rendering at egui's default Body 14px because
  `hint_text` atoms don't inherit the TextEdit `.font()`. All placeholders
  now pass `RichText` at the field's font: composer `Ask anything` 20px
  `C_FAINT`; sidebar/settings search 18px; settings/add-project/widget spec
  hints 18px.

## Final detail polish

- Sidebar and Settings nav search rows aligned to the same icon/text columns
  as their rows (icon center 20/22, text 42/44; search placeholder 18px).
- Removed dead write-only UI state (`status`, `status_last_seen`,
  `status_at`, `last_elapsed`, `settings_msg`, unused `write_session_meta`)
  and stale geometry comments; simplified the HTML tag stripper.
- Error-card Retry only renders when a `last_prompt` exists and no run is
  active (loaded transcript errors from older sessions don't show a dead
  button).
- R7 audit fix: removed `open_session`'s leftover `ctx_tokens = 0` reset so
  loaded threads show their estimated context usage instead of `Unavailable`.

## Verification

- `cargo test --offline`: **48 lib + 17 gui = 65 passed**; clean debug build.
- Live Basalt run (with permission; server stopped afterwards): context
  detected at `262,144` and live stream showed Thinking-above-answer order,
  muted Running footer, red stop circle, markdown streaming, end-of-turn
  `Done · 3s`, context updated `~760 / 262,144`.
- Offline test (Basalt stopped): error card tinted with Retry button rendered.
- Visual shots: `docs/audit-r6/after/` (hero, rich chat, settings pages,
  add-project, edit-widget, live streaming/final, offline error, narrow hero,
  file viewer). Narrow (938×1014): sidebar 320 + chat 618, right panel
  auto-hides, hero heading still fits one line.
- Audit agents were read-only; no app/computer conflicts. Basalt and ydotoold
  are stopped; test app left open on workspace 7 only.

## Remaining follow-ups (from audit docs, not yet implemented)

- Hover message meta rows + timestamps + "Edit & resend" (F5), long user
  bubble folding (F13), follow memory per thread (F10), scroll-to-end missed
  count, top fade gradient (F9), per-tool icons/expanded inspector (F6),
  context persistence in agent meta, queued/steer messages (F16).
- Sidebar resizable width + persisted; sidebar empty-state; true focus ring
  offset + custom scrollbar thumb colors; widget list "view full output".
- File viewer markdown preview + wrap toggle; viewer line numbers only for
  ≤1200-line files (larger files use plain labelled card).
- T3-style table copy menu, wrap toggle in code fences, links hover dotted
  underline, inline images rendering.
- Settings page in-card section titles, input flex widths, rebindable keys.
