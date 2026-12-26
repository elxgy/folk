# R7 detail audit — interface/config gaps + visual quality vs T3

Two agents (opencode-go/deepseek-v4.1-flash) audited the current build against
T3 Code source; each drew callouts directly on the latest screens.

- `A-interface-config-gaps.md` + `marked/A/` (14 annotated screens)
- `B-visual-quality-detail.md` + `marked/B/` (13 annotated screens)

Both passes reported **0 open P0s** after the loaded-thread context bug below
was fixed.

## Fixed immediately

- `open_session` computed `ctx_tokens` from the transcript and then reset it to
  `0` a few lines later, so loaded threads always showed `Context window
  Unavailable`; removed the reset.

## Top findings

**Config / interface (A)**
- Only 9 settings fields persist (panel/sidebar width, sidebar state, expanded
  projects, last session lost); drafts are memory-only.
- No Appearance page (UI scale/font size/theme); keybindings read-only; model
  field free-text with 2 hardcoded presets and ungated effort chips; no
  tool/permission config; no thread rename/delete/pin/archive or storage/data
  management.
- No command palette / message search; picker lacks filter + keyboard nav;
  add-project lacks Browse/parent-nav/scroll cue; widget modal lacks
  help/preview/validation; loaded history loses `Done` summary/timestamps.
- Sidebar fixed 320px (no resize handle/rail); Notes widget dominates panel;
  Copy floats always visible; table contrast subtle; file viewer loses
  gutter/syntax for >1200-line files.

**Visual detail (B)**
- Right-panel widget markdown hierarchy inverted (H2 18px < body 20px, 40px
  pitch).
- Prose wrapped line pitch ~2.0× (40px for 20px) vs T3 1.625×; block gaps
  ~2× T3.
- New/Edit widget + Add-project modals sit 150–200px above viewport centre.
- Composer still measures ~85px for one line; placeholder C_FAINT; focus only
  1px #303036; disabled arrow low contrast.
- Settings control column cramped: `xhigh` chip orphan; inputs 280px with
  large row void; presets ragged; project path clipped mid-path.
- Selection vs hover states differ ~1.18:1 (sidebar/picker/chips/nav);
  consistent status colours missing (offline red vs muted vs gray probe dot).
- File viewer long lines clip (no wrap/h-scroll); table columns unbalanced;
  bullet indent/pitch loose; no composer elevation; 14 distinct radii.

See the two docs for measured values, T3 source references, exact egui fixes
and prioritized P1/P2 tables.
