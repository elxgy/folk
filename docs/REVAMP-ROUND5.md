# UI revamp round 5 — minimalism, agent widgets, context detection, T3 chat/composer

Feedback addressed:

1. **Still text misalignment + unnecessary subtitles/explainers** hurting
   minimalism.
2. **Context seemed fixed / not detected** by the local model server.
3. **Widgets could not be customized through minag itself** (agent-made
   widgets).
4. **Composer and chat UI still janky** compared with T3 Code.

## Copy strip (subtitles / explainers removed)

- Hero: removed `Local agent · your files, your model` subtitle and
  `Enter sends · Shift+Enter new line` hint; composer placeholder shortened
  to `Ask anything`.
- Project picker: removed `Start in` label.
- Settings: removed **every** section/row description (Server, Generation,
  Default project, Your projects, Add project, 6 Keyboard row descriptions,
  About tagline/rows, Data description). Only data descriptions stay
  (project `<path> · N threads`; Connection `<model> · <ctx> tok` when
  connected). Keyboard and About now render their single card directly under
  the breadcrumb instead of repeating the page title. `minag` About row
  became `Version`; Add project button shortened to `Add`.
- Add-project modal: removed `Add a local folder to minag.` subtitle, empty
  status hint (placeholder is `~/projects/my-app`), footer key hints and
  `Local folders only`; status line only carries real state (`Already in your
  projects`, resolved path, `Folder not found`, file/error detail).
- New-widget modal: removed the long panel/context explanation; placeholder
  examples only (`docs`, `README.md`, `git log --oneline -5`).
- Right panel: empty widgets hint is `No widgets yet.`
- Toasts: removed noisy success toasts (add/remove project, draft discard,
  open folder, `Draft in …`); copy actions toast `Copied`; `Loaded
  conversation.` status removed; Default project commit toasts `Saved`.

## Alignment sweep (code + pixel checks)

- Sidebar text column unified at x+40: Settings footer, outline button,
  reveal rows (chevron center 20), Add project row, project names, thread
  titles; picker rows text at +40.
- Right panel: project tile at +2 aligns with Context/Tasks/Files/Widgets
  labels; Tasks toggle moved to w−16 with a 32px zone like Files/Widgets.
- Hero project chip right padding checked (10px trailing); hero vertical
  estimate retuned (272) to centre the shorter hero.
- Work rows: both `Thought` and `Used N tools` rows are 24px with chevron
  center +7 and label +20.
- Copy control: fixed width (`Copy`/`Copied`), 8px icon→text gap.
- Add-project modal: 32px header row aligns title and close X on the same
  centre (y+16, previously 12 vs 16); suggestion icons at +18 and labels at
  +38 align with the input row's field/status x; modal height recomputed.
- Settings `s_row`: 24px gap and 120px left-column floor.
- Toast icon is allocated (16px box) so wrapped text and icon align.
- Header model dot allocation tightened to 8px.
- New-widget modal label column 76px with 332px fields; labels share the
  control centres; fields/segmented buttons/action buttons on one grid.
- Widget row title leaves 122px for pencil/refresh/remove controls.

## Context window detection

- Root cause: startup probe only ran once, so if minag started before Basalt
  the GUI stayed on the 131,072 placeholder / offline state forever; while
  offline it also displayed the guessed `131,072` as if detected.
- Fix: `ctx_window` now starts at `0` = unknown (`Context window —` in the
  panel, no header suffix, no invented value). Silent automatic probes retry
  every **2s while offline** (so starting Basalt after minag maps the loaded
  model and context within seconds), refresh every **20s while online**, and
  an agent request error schedules an immediate re-probe. Silent probes never
  touch status/toasts. Startup probe and Detect/preset flows unchanged.
- Unit test `offline_probe_retries_fast_and_success_maps_model_and_context`
  covers offline → 2s retry → success mapping (model + 262,144) without
  status/toast noise. Live Basalt test remains gated on user permission
  (`app_state_uses_detected_context_window` still asserts 262,144 when up).

## Agent-manageable widgets

- `widget` tool schema rewritten: describes right workspace panel widgets,
  kinds/specs, relative-to-workspace paths, and actions `list`, `create`
  (upsert), `update` (rename/kind/spec), `remove`; parameters documented with
  enums.
- `handle_widget_tool` refactored around pure `apply_widget_action` with
  `update` support (lookup by slug, rename with collision check, kind switch
  requires the matching spec, preserves other fields); `list` now reports
  kind + spec. 2 new unit tests cover create/update/rename/remove/validation.
- System prompt widget section rewritten: live UI widgets in the right
  workspace panel, 3 kinds, upsert/update/remove, explicit "call widget
  directly, never edit widgets.json or verify with bash", example for `list`
  (git log widget). New prompt test.
- Agent loop emits a readable tool row (`widget create Recent commits`)
  instead of duplicating the result text.
- GUI: new Edit (Pencil) button on every widget row opens the modal in edit
  mode (`Edit widget`, Save → action `update`); New widget (+) resets stale
  fields; save/remove clear list/io/dir caches; widgets reload immediately on
  any `widget` tool call event in addition to mtime watching.

## Composer + chat (T3 Code as main inspiration)

- Composer rebuilt: card with body TextEdit + in-card footer row (T3
  structure). Text area single-line minimum, grows, scrolls past 208px;
  placeholder `Ask anything` aligned to card content; footer holds run state
  / transient status on the left and a 32px circular send/stop button on the
  right. Removed the floating status row under the card. Card outline is
  neutral `C_HAIR` → `C_HOVER_STRONG` on hover/focus (no blue/teal border on
  the card), per T3.
- User bubbles radius 16, 80% / 640px cap, 4/24 top spacing, 16px bottom.
- Work rows unified to 24px with matching geometry; completed reasoning is
  labelled `Thought` (live = `Thinking`).
- Live answer streams through the Markdown renderer (fences, headings,
  tables render as they arrive) with a `▌` cursor; live reasoning shown as a
  `Thinking` work row with indented streaming tail.
- Copy buttons show `Check + Copied` for 1.5s without changing width.
- Error card/hint retained; offline send shows the classified unreachable
  card.

## Verification (offline only; Basalt stopped throughout)

- `cargo test --offline`: **48 lib + 17 gui = 65 passed**; clean debug and
  release builds.
- Visual checks with isolated HOME on workspace 7 only at 1896×1014 and
  938×1014: hero, settings (Model/Projects/Keyboard/About), add-project
  modal, edit-widget modal, project picker, offline send/error card, rich
  markdown fixture (headings, list, code fence, table, blockquote, task
  list, copy), narrow hero. Screenshots under `/tmp/opencode/shots/r6-*.png`.
- Basalt was not started for this round (per user instruction); context
  detection verified by state-machine unit test + earlier live probe. Basalt
  stays stopped.
