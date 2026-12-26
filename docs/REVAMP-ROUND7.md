# Round 7 — R7 audit corrections applied

Source audits: `docs/audit-r7/A-interface-config-gaps.md` (14 marked prints)
and `docs/audit-r7/B-visual-quality-detail.md` (13 marked prints). This round
applies the high-impact/open items; remaining feature work is listed at the
bottom.

## Applied

### Correctness
- **Context reset bug**: removed `open_session`'s leftover `ctx_tokens = 0`
  that erased the transcript token estimate; loaded threads now show real
  context usage instead of `Unavailable`.
- Header model dot: red when offline after first probe (was flipping gray
  while retrying); `probed_once` tracks initial unknown state.
- Error card now full lane width with **Retry** (teal primary) + **Open
  Settings** + **Copy details**, and Retry only shows when retryable.

### Visual quality (Agent B)
- **Composer**: removed wrapping `ScrollArea` (it was forcing a ~85px card);
  compact single-line 56–58px card with 10px outer padding, TextEdit 4/4
  inner margin, placeholder `C_MUTED`, neutral focus outline `#4b4b57`.
- **Prose rhythm**: line gap reduced from 0.34→0.10 row height (~1.6× pitch);
  paragraph gaps 8→5; code fence gaps 12→8; list gaps 3; blockquote 6; hr 10;
  headings 26/23/20/18/17/16 with Bold h1–h2, Medium h3–h6, 12/6 margins.
- **Widget panel markdown**: compact renderer (body 15px, headings 17/15
  medium, code 13px mono, marker lists, inline md stripped) replaces 20px
  transcript renderer at 0.72 heading scale; max 10 md lines / 24 mono lines;
  Widgets share capped to 42%.
- **Tables**: header fill `#23232a`, row separator `#34343c`; bubble max-width
  accounts for padding (80% of lane); radius stays 16.
- **Modals**: Add-project centered vertically (was 16% top); New/Edit widget
  window anchored CENTER_CENTER (was +150px top bias).
- **Hero sentence**: gap between "in" and project trigger reduced 25→~10px
  (gap 4 + trigger pad 5, chevron gap 4).
- **Selection/hover states**: added `C_SEL_SIDE #2e2e36` for selected sidebar
  rows/drafts/settings nav/picker current; header active toggle hover lifts to
  14% white (active resting 10%, off hover 5.5%).
- **Picker**: offset 10px below trigger, stronger selected fill, added rows
  muted; Add-project "Added" suggestion rows muted / no hover lift.
- **Error/status colors**: header dot consistent red offline; error card
  actions as above.
- **File viewer**: header crumbs/actions aligned to the measured code column;
  long lines hard-split char-wise so they wrap instead of clipping (Cargo.lock
  URL), line number only on first visual chunk.
- **Settings**: control column widened (inputs 360, chips/presets 400) fixing
  the orphan `xhigh` chip and ragged presets; Appearance page added.
- **Placeholders**: all `hint_text` use `C_MUTED` (brighter, T3 closer).

### Configuration / interface (Agent A)
- **Persistence**: `settings.json` now stores `ui_scale`, `sidebar_open`,
  `sidebar_w`, `right_panel_open`, `right_panel_w` (in addition to existing
  fields); panel/sidebar widths/toggles saved after drag/toggle.
- **Appearance page**: new Settings › Appearance with **UI scale** chips
  90/100/110/120/125% (`ctx.set_zoom_factor`), persisted and applied at
  startup; indexed in Settings search.
- **Resizable sidebar**: left panel drag-resizable 260–420px (default 320),
  width persisted; `rp_layout`/toggle use live width.
- **Session titles** already persisted in `meta.json` (R6).

## Still open (from R7 docs)

- Drafts persistence (`~/.minag/drafts.json`), expanded-projects/last-session
  restore.
- Thread lifecycle: hover actions, rename, delete/archive, confirmation, undo;
  Data storage usage / open folder / export.
- Command palette (`Ctrl+K`), message-content search, picker filter + keyboard
  navigation, thread keyboard nav (↑/↓/Enter).
- Editable keybindings; model dropdown from `/v1/models` + gated effort chips
  + per-thread model/effort; tool/permission settings; presets management.
- Composer controls (`/` commands, `@` files, attachments, token hint);
  hero suggestion chips; offline banner.
- Message features: hover action rows/timestamps/edit-resend/regenerate,
  loaded-history `Done` summaries, long user bubble folding, follow memory.
- Widget/modal polish: kind help/preview/validation, disable Add until name,
  widget collapse/menu; Add-project Browse/parent crumbs; file viewer search,
  wrap toggle, virtualized gutter for >1200-line files.
- Settings geometry: section titles in-card, input widths flex, About lower
  space, keyboard page rebind UI.
- Design tokens: radii/spacing/icon-scale unification, composer shadow,
  subtle motion/fades, status color helper, sidebar tree guide, text color
  promotions (C_FAINT→C_MUTED for timestamps/reasoning previews).

## Second correction batch (open items)

- **Thread lifecycle**: sidebar row hover reveals Rename (pencil) + Delete
  (trash) actions replacing the timestamp; Rename opens a centered dialog and
  updates `meta.json.title` (header/sidebar refresh); Delete opens a
  confirmation dialog and removes the session folder ("Thread deleted" toast,
  active thread falls back to a fresh draft, running active thread blocked).
  Header title now prefers the persisted session title.
- **Drafts persistence**: unsent non-empty drafts are saved (debounced 0.8s) to
  `~/.minag/drafts.json` and restored on startup as Draft cards (project list
  extended automatically); materialize/discard update the file.
- **Command palette** (`Ctrl+K`): centered searchable palette over actions
  (New thread, Toggle sidebar/right panel, Open Settings, Add project, New
  widget), all 5 Settings pages, projects (switch/open draft) and threads
  (open session); ↑/↓/Enter/Esc + mouse, scrim click-outside.
- **Project picker**: search/filter field ("Search projects"), keyboard
  ↑/↓/Enter selection, empty state "No matching projects", selected row
  highlight; picker opens with filter cleared/focused.
- **Widgets**: click title/chevron to collapse/expand a widget body; chevron
  indicator; body hidden when collapsed (independent of edit/refresh/remove).
- **Reasoning effort chips** now gated by the last `/v1/models` probe's
  advertised `reasoning_efforts` (falls back to all chips when unknown).
- **Settings › About › Data**: Sessions row shows thread count + on-disk size
  and adds an "Open folder" action alongside Copy.
- **Bench check**: `cargo test --offline` 48 lib + 17 gui = 65 passed; clean
  build. Remaining post-batch items are those still unchecked in this file
  (message hover actions/timestamps/edit-resend, loaded-history Done lines,
  editable keybindings, model dropdown/per-thread overrides, tools/permissions,
  composer `/` `@` controls/attachments, hero chips/offline banner, widget
  modal preview/validation/Browse, >1200-line file viewer gutter/search,
  design-token unification & motion).
