# UI revamp round 4 — corrections from the redesigned app

## User corrections addressed
1. Project/thread creation felt janky vs T3 Code.
2. File tree belongs in the right side panel.
3. Widgets must not be tied to the side-panel toggle and must be on by default.
4. Default UI was too small for comfortable reading/use.
5. Misalignments/sloppy placement (notably the composer placeholder).
6. Icons, glyphs, fonts, indicators and colours were used inconsistently.

## Three parallel agents
- **Project/thread flows planner** (`/tmp/opencode/fix-plan-flows.md`): diagnosed
  destructive eager thread creation and designed virtual drafts, default/view
  project split, running guard, draft cards, hero project picker and the
  folder-browser Add-project flow with origin-aware outcomes.
- **Layout planner** (`/tmp/opencode/fix-plan-layout.md`): designed one docked,
  resizable right workspace panel (Details + Files + Widgets) open by default,
  responsive width/floor rules, internal scroll regions and removal of the left
  Files tab/floating Details popover.
- **Visual reviewer** (`/tmp/opencode/fix-plan-visual.md`): measured the
  composer placeholder (6.5px high) and zero-padded settings inputs, defined the
  +2px-ish default type/container scale, SVG icon redraws, semantic colour
  split, alignment fixes and screenshot acceptance checks.

## Implemented
- **Flows**: virtual in-memory drafts materialised on first send (no eager
  session dirs); Draft cards with prompt preview + discard; folder `+`, top
  `+`/Ctrl+N, hero project chip + project picker (moves draft with text);
  running guard (no silent cancel); Add-project modal rebuilt with live path
  states, folder suggestions/parent/prefix browse, Up/Down/Tab/Enter, focus
  ring, inline errors and origin-aware outcomes (Sidebar moves/opens draft,
  Settings stays open, picker moves current draft); Settings > Projects uses
  Default project + New thread + Default pill with guarded removal.
- **Layout**: left sidebar 280px with no tabs (threads/drafts only); header
  56px with workspace-panel toggle (default open) + sidebar toggle, gear only
  when sidebar hidden; right workspace panel 360px default (resizable
  300–560, auto-hide <260 room) containing compact Details (project actions,
  context bar/tick, collapsible tasks), Files tree (30px rows, folder icons,
  +N more rows) and Widgets (all kinds incl. extra filetree roots, always
  rendered, own scroll); file viewer stays in the centre with the panel
  visible; context shown exactly once (panel vs header fallback).
- **Scale/alignment**: T_MICRO 13, T_SMALL 14, T_UI 16, T_PROSE 17, T_MONO 14,
  T_MONO_MICRO 13, T_TITLE 19; default window 1360×880, min 900×640;
  composer rewritten with explicit TextEdit frame padding + computed top pad
  (placeholder shares typed text x/baseline and centers on the 36px send
  button; `weak_text_color = C_FAINT`); settings inputs/buttons/chips 36px
  with inner padding and aligned right edges; sidebar row/indent/footer
  geometry unified; file viewer 48px subheader, 14px crumbs, 14px mono code;
  markdown headings 22–14 and prose gap 0.32.
- **Icons/colours**: icon stroke optical scaling, redrawn sliders/settings,
  refresh, copy, square; added FolderOpen/Circle/CircleDot; unified 20px
  monogram tiles; C_MUTED lifted to #a6a6b0, C_HAIR #2b2b32, C_CHEV_DIM
  #6f6f7a; semantic split (teal = interactive/running/focus, green = healthy/
  completed, amber/red = thresholds/errors, dark raised + ink = active);
  connection row no longer repeats “Unreachable”; model name no longer red
  offline; toasts with semantic icon + ink text, panel-aware anchor; markdown
  task checkboxes and bullets painted instead of font glyphs; copy controls
  use Ico::Copy + “Copy”.

## Verification
- `cargo test --offline`: 45 lib + 16 gui = 61 passed.
- Visual checks with isolated HOME at 1896×1014 and 938×1014:
  `shots/nv1-hero.png`, `nv2-settings.png`, `nv3-projects.png`,
  `nv4-draft.png`, `nv6-t3-draft.png`, `nv7-modal.png`, `nv10-addmodal.png`,
  `nv13-tab2.png`, `nv14-added.png`, `nv15-kb.png`, `nv16-about.png`,
  `nv17-fileview.png`, `nv18-narrow.png`, `nv19-narrow-hero.png`,
  `nv20-narrow-settings.png`, `nv22-thread.png`, `nv25-moved.png`.
- Add-project flow verified with Tab completion + Enter; draft text preserved
  on folder `+` and project-picker moves; no session dir created before send.

## Known follow-ups
- Background turns while switching threads (navigation is blocked during a
  run instead of running threads in parallel).
- Drafts are in-memory only (lost on app restart); right-panel width/open
  state is in-memory (panel is always open by default).
- File viewer syntax highlighting/line-number gutter/wrap toggle; markdown
  preview for `.md` in the source viewer.
- Rich inline widget editing (add-widget flow still uses the modal).
