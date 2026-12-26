# UI-R7 · Detail audit A — Interface & configuration coverage (minag vs T3 Code)

Scope: **configuration / interface / quality gaps still open** in current minag. Verified against the regenerated `/tmp/opencode/ui-r7/shots/*` (1896×1014; narrow 938×1014) and current `src/`. Historical `docs/audit-r6/*` + `REVAMP-ROUND6.md` items already fixed (Retry card, streaming order, Thought preview, type ramp, etc.) are **not** re-reported. Annotated images: `/tmp/opencode/ui-r7/marked/A/`. T3 refs are exact source files in `/mnt/secondary/datasets/test/t3code`.

## 1. Marked screenshots → legend

**A/hero.png** ① sidebar fixed 320px, no drag/resize (`SIDEBAR_W` const `gui_main.rs:1351`; still follow-up `REVAMP-ROUND6.md:101`) ② sidebar search only filters title/project substrings (`gui_main.rs:1871-1878`) — no global search / command palette ③ thread rows have no hover actions (rename/delete/pin/archive/fork) ④ project rows have no context menu (rename/reorder/remove/pin) ⑤ composer has only text+send: no attach, `/` commands, `@` mentions, per-thread effort/model ⑥ context row `0 / 262,144` fine here; on loaded threads always `Unavailable` (see chat-live ④) ⑦ Files tree: no filter, collapse-all, reveal-active, drag ⑧ Widgets: no collapse/hide-all/visibility toggle, huge README widget dominates panel (`DESIGN-SHEET.md:220-238`) ⑨ header model chip is a passive status label (not a model/effort switcher) ⑩ header crumb/thread title not editable.

**A/chat-rich.png** ① user bubble: no timestamp, copy, edit/resend, meta row ② answer Copy floats always-visible; no hover action row (regenerate/copy) ③ `Thought` row single collapsed line, no meta/tool detail ④ long thread title clipped, no tooltip/rename ⑤ context `Unavailable` on a loaded thread (code bug, see chat-live ④) ⑥ giant Notes widget occupies 40% of pane; no collapse/height cap ⑦ code block: copy only, no wrap toggle / language switch / table copy menu ⑧ no turn footer (`Done · N tools · time`) on loaded history.

**A/chat-live-final.png** ① no end-of-turn `Done · Ns` line or timestamps on loaded thread — summary is only pushed live (`gui_main.rs:572-580`), `session_lines()` never reconstructs it ② floating Copy at rest; no hover action row / regenerate / copy-prompt ③ Comparison table cells left-aligned (design says centred) and header fill `#1c1c23` is barely separable from body rows; row separators very faint ④ context shows **`Unavailable`** although the thread has a full answer: `open_session` computes `ctx_tokens` at `gui_main.rs:2293-2304` then unconditionally resets it to 0 on the next lines (`gui_main.rs:2310`) — reloaded threads never show context usage ⑤ Notes widget body dominates right panel ⑥ code fence: copy only; no wrap toggle / non-interactive language label ⑦ full user prompt rendered as header title, clipped, no truncation tooltip/edit.

**A/offline-error.png** ① error card (`gui_render.rs:649-720`): only **Retry**; no `Open Settings` action though the hint says "Check the Base URL in Settings" — user must find gear manually ② raw detail `chat request failed after 2 attempts: connect 127.0.0.1:1: Connection refused (os error 111)` shown as flat text: no copy/details expand, no port/server-start hint ③ hint line has no actionable link ④ header only shows dim dot + grey model; no global offline banner/status strip and no "server down since…" state ⑤ context `Unavailable` with dead track (offline, expected) ⑥ Notes widget dominates panel here too.

**A/project-picker.png** (open) ① picker (`gui_main.rs:6160`): no search/filter, no keyboard hint (↑/↓/Enter), no per-row manage/remove — only "Add project…" ② rows show monogram/title/path/check but no thread count or last-used time to disambiguate projects ③ "Add project…" row sits inside list without divider/hover emphasis distinct from project rows.

**A/add-project.png** (open) ① modal (`gui_main.rs:4730`): path is typed blind — no **Browse…**/OS file picker and no "New folder" affordance ② folder list shows only 4 rows with no scrollbar, no breadcrumb/current-dir label, no parent folder (ChevUp) row visible; "Added" marker only ③ status line under the field is blank (only placeholder `~/projects/my-app`); no "will be added but not set default" hint.

**A/edit-widget.png / A/new-widget.png** (open; see **A/widget-modals-side.png** side-by-side) ① modal: no helper text/example explaining Kind (File tree/Text/List) or spec field (changes File/Root/Command without explanation) ② File spec is free-text (`README.md`) — no Browse/picker, no validation against workspace, no "Test" for list commands ③ no live preview of the widget output in the modal; Save/Add and Cancel are the only feedback.

**A/settings-model.png** ① Settings nav has only 4 pages (`gui_main.rs:3282-3289`); no **Appearance/Interface** (theme, UI font size, density, contrast) ② Model is free-text; probed model list never offered as picker (`start_probe` only writes the single loaded id `gui_main.rs:3170-3199`) ③ Reasoning-effort chips ignore model capabilities (`reasoning_efforts` returned but not used to gate chips); no per-thread override/default effort ④ Connection row is bare `Offline` — no diagnostic, retry, last-error, or link ⑤ Presets hard-coded 2 entries (`gui_util.rs:677-688`), no manage/custom ⑥ Max tokens/Max turns/Temperature are raw text fields with blur-only validation; bottom row clipped with no scroll cue ⑦ no Reset-to-defaults / advanced (context override, compact threshold).

**A/settings-keyboard.png** ① bindings are read-only hardcoded list (`gui_main.rs:4624-4642`) ② only 6 shortcuts; no palette, thread next/prev, copy, zoom, find, resize sidebar, edit-resend (`keybindings.ts:64-130` has ~60 commands) ③ no filter, no conflict detection, no reset; ~450px dead space below card.

**A/settings-about.png** ① Data paths Copy-only — no Open folder / size / export ② no session management (delete/clear/archive, per-thread delete, storage usage) (`_chat.settings.storage.tsx`, `threads.tsx` in T3) ③ no diagnostics/logs/update check/issue link/reset settings ④ Version row static `v0.1.0` (no commit/build/update) ⑤ Active model static text; no jump-to-settings.

**A/file-viewer.png** ① header has copy/close only — no in-file search, line jump, open-in-editor ② >1200 lines falls back to plain mono with **no line numbers/syntax** (`REVAMP-ROUND6.md:176-177`) and no wrap toggle / markdown preview ③ Files selected row synced but no reveal/expand path ④ breadcrumb single filename only (no ancestor path).

**A/narrow-hero.png** ① 320px sidebar eats 34% of 938px viewport, cannot resize/collapse by drag (only Ctrl+B) ② right-panel toggle gives no hint why panel vanished (auto-hidden at `avail<260`, `DESIGN-SHEET.md:193-197`).

## 2. Configuration gaps (T3 source ref · relevance · design · effort)

| # | Gap (minag current) | T3 has it | Rel. | Concrete design | Effort |
|---|---|---|---|---|---|
| C1 | **No Appearance page**: single fixed dark theme, fixed type ramp (`gui_util.rs` T_*), no UI scale/font size (`settings_pages` only 4) | `components/settings/AppearanceSettingsPanel.tsx:160-560` (themes, interface font size via `appearanceFonts.ts:101`, code font, contrast, chat width, panel animations); `themePalette.ts:106-114` | **High** | Add Appearance page: Interface scale 90–125% (scale `T_*` constants at startup), font family choice, optional accent (keep single dark canvas), persist in `GuiSettings` | M |
| C2 | **Settings not persisted beyond 9 fields** (`GuiSettings` `gui_util.rs:509-524`: base_url, model, gen, workdir, projects) — `right_panel_w` (`gui_main.rs:201`), sidebar width/open, follow, last session, expanded folders all lost on restart | T3 `uiStateStore.ts`, `clientPersistenceStorage.ts`, `sidebarProjectGrouping.ts`, `rightPanelLayout.ts` | **High** | Extend settings.json/state.json: `right_panel_w`, `sidebar_open`, `sidebar_w`, `last_session_dir`, `open_projects`, draft park | S |
| C3 | **Unsent drafts are memory-only** (`pending_drafts` `gui_main.rs:172,391`); quitting loses typed prompts | T3 `composerDraftStore.ts` (persisted drafts, `homeDraft.ts`, prompt stash `promptStashStore.ts`) | **High** | Persist drafts to `~/.minag/drafts.json` (debounced on edit, remove on materialize/discard) | S |
| C4 | **Keybindings read-only**, 6 hardcoded (`gui_main.rs:4624-4642`, handling `7452-7480`) | `packages/contracts/src/keybindings.ts:64-130` (60+ commands, MAX 256, when-clauses; `_chat.settings.keybindings.tsx`) | Med | Store `keybindings: {action: chord}` in settings.json; capture UI (click row → press chord → conflict warn → reset); editable: new thread, search, palette, toggle panels, stop, prev/next thread | M |
| C5 | **Model config weak**: free-text model, single detect, 2 hardcoded presets, effort chips ungated, prompt-level gen knobs only | T3 `providerModels.ts`, `modelSelection.ts`, `modelOrdering.ts`, `settings.ts:1354` defaultModelSelection, `CustomModelEditor.tsx` | **High** | Populate model dropdown from `/v1/models` (`agent/models.rs` already returns list); show only supported `reasoning_efforts`; allow per-thread model/effort chip in composer; editable presets; numeric steppers+sliders with reset | M |
| C6 | **No tool/permission config**: agent tools bash/plan/widget/subagent all always-on, no approval, no cwd/sandbox indicator (`agent/tools.rs:9,33,134`; no permission code) | T3 `settings/tools.tsx`+`ToolsSettingsPanel.tsx` (1365 ln), `contracts/managedPolicy.ts`, `clientRpcPermissions.ts`, `secretRequest.ts` | Med-High | Settings › Tools card: enable/disable bash+widget, confirm-before-shell toggle, read-only mode/allowlist globs, show cwd; inline approval row in chat | M/L |
| C7 | **Project management thin**: add + remove only; no rename/label, pin, reorder, color/monogram choice, archive, open-terminal, rescan threads | T3 `projects.tsx`, `projectIconOptions.ts`, `projectIdentity.ts`, `threadRepositoryPinsStore.ts`, `sidebarProjectGrouping.ts` | Med | Drag-reorder + pin in sidebar/Settings; custom color monogram; "Reveal in file manager" row; archive project (hide without deleting) | M |
| C8 | **Session/data management absent**: threads cannot be deleted, archived, exported, or cleared; About only copies paths | T3 `settings/threads.tsx`, `archived.tsx`, `storage.tsx`, `maintenance.tsx` (usage, cache clear, delete) | **High** | Sidebar row hover menu: Rename / Delete (confirm) / Copy path; Settings › Data: sessions disk usage, delete-all with confirm, export transcript JSON/MD | S/M |
| C9 | **No notification/attention config**: offline/background completion only visible if window open | T3 `settings.ts:468-482` (inApp/host notifications), `threadNotifications.ts` | Low-Med | Native desktop notification on run finished/failed while unfocused; toggle in Settings; taskbar attention | M |
| C10 | **Default send behaviour not configurable** (Enter=send only; `gui_main.rs:2769`) | T3 `settings.ts:595` sendShortcut, `598` followUpBehavior | Low | Move send/newline rule into keybindings; optional Ctrl+Enter mode | S |
| C11 | **Onboarding/first-run absent**: fresh install lands on empty hero; only Add-project is modal-driven | T3 `onboarding/firstRun.ts`, `welcomeState.ts`, `providerReadiness.ts` | Med | 3-step first-run modal: pick project folder → server URL/preset → "Test connection" live status; skippable | S/M |
| C12 | **T3 features worth skipping** (web-IDE surface, low relevance): terminal, diffs/PRs, browser preview, worktrees, cloud/relay/devices, voice/dictation, OpenVSX themes, usage/cost, workflows, i18n, math, secrets vault | many | Skip | — | — |

## 3. Interface & feature coverage (must / nice / skip)

**Must-have (local desktop agent parity)**
- **M1 Command palette / quick open** (T3 `CommandPalette.tsx`, `commandPaletteStore.ts`, `commandPaletteCommands.ts:98-115`): Ctrl+K → projects, threads, settings pages, actions (new thread, toggle panels, appearance, delete thread). Size M, high impact; fixes hero ②/③/④ discoverability. Also fix project-picker ① (filter + keyboard nav + manage).
- **M2 Thread lifecycle + rename** (T3 `Sidebar.tsx`, `Sidebar.drag.ts`, `threadTitle.ts`): editable title from header crumb (hero ⑩, live ⑦), delete with confirm, duplicate/fork; `meta.json.title` already persisted (`gui_main.rs:2279`). Size S.
- **M3 Global/message search** (T3 `threadSearch.ts`, `Sidebar.search.browser.test.tsx` history, `searchQueryHistoryStore.ts`): sidebar search over message text + sender, recent queries; no-result state. Size M.
- **M4 Settings search coverage** (current `settings_index` `gui_main.rs:3292-3317`): index new Appearance/Tools/Data rows + Enter-to-open, Esc-to-clear. Size S.
- **M5 App/path actions**: About + project rows "Open folder"/Reveal (Settings › Projects already has Open folder for default only); modal folder list needs Browse… + parent navigation (add-project ①②). Size S.
- **M6 Composer controls**: attach file(s), slash-menu (`/plan` `/clear` `/compact` `/model`), `@` file mentions from Files tree, token-estimate hint. T3 `ComposerControlsBar.tsx`, `ComposerCommandMenu.tsx`, `composer-editor-mentions.test.ts`, `ComposerAttachmentStrip.browser.test.tsx`. Size M–L (attachments need agent support).
- **M7 Empty/error recovery**: error card actions Open Settings + Copy details (offline ①②③); global offline banner (offline ④); hero suggestion chips (T3 `homeWidget.ts`); empty-state hints in Files/Widgets; widget modal inline help/preview (widget ①②③). Size S.
- **M8 Keyboard navigation**: sidebar thread ↑/↓ + Enter, Ctrl+K, prev/next thread, focus search; Esc layering already exists. Size S.

**Nice-to-have**
- Loaded-thread fidelity: persist/reconstruct turn summary + timestamps in transcript so reloaded threads match live ones (live ①②).
- Thread pin/archive + real sections; persisted expanded folders (C2).
- Hover message action row + timestamps + edit-resend/regenerate (r6 follow-up, T3 `MessagesTimeline.tsx`, `MessageCopyButton.tsx`).
- Code-fence wrap toggle, table copy menu, inline image render (T3 `markdown/*`).
- File viewer: markdown preview, search-in-file, wrap toggle, line numbers for large files, open-in-editor.
- Sidebar resize drag + persisted; collapse to icon rail at narrow widths (T3 `threadSidebarWidth.ts`).
- Widgets: collapse/hide, per-widget menu (refresh, view full output, remove), drag reorder.
- Right panel: context-help when unknown/offline, compact/clear context button, usage history.
- Undo toast on destructive project remove / thread delete (T3 `confirmDialog.ts`).

**Skip** (out-of-scope for minimal local agent): terminal, git diff/PR pane, browser preview, worktrees, multi-environment/relay, voice/speech, telemetry, ACP registry, cloud auth, scheduled tasks, snap-shot, usage billing, theme editor, OpenVSX store.

## 4. Visual / quality gaps visible in current shots (tied to marked #)

- **S0 Chat-live ④ / Chat-rich ⑤ / Hero ⑥**: loaded threads show `Context window ▬ Unavailable` because `gui_main.rs:2310` zeroes the value computed at `2293-2304`. Remove the reset; then show `~N / 262,144` / estimated suffix. Offline hero `Unavailable` should carry a 1-line reason.
- **S1 Hero ① / Narrow ①**: fixed 320px sidebar with no border affordance/resize handle; dominates at 938px. Add 4px drag hit-zone + `ResizeHorizontal` cursor + persisted width, collapse to rail in narrow.
- **S2 Hero ⑤ / Chat ②**: composer is text+send only; no context row (project/model/effort/attach) or token hint — reads like a search box. Add compact in-card context chips (T3 `ComposerFooterControls.tsx`).
- **S3 Live ① / ② / Chat ⑧**: loaded history loses the end-of-turn `Done · Ns` line and any timestamps; floating `Copy` under each answer is visual noise (T3 hover/focus gated). Persist summary + meta, hover-gate Copy.
- **S4 Live ③**: table header fill/row separators too subtle; cells left-aligned vs design "centred"; header bold weight reads closer to body than T3. Bump header fill (`#23232a`), re-enable separators, center numeric/`Year` columns.
- **S5 Offline ①②③**: error card has Retry but no Open-Settings/Copy-details; raw connect string is flat body text; hint not actionable. Add primary Retry + secondary `Open Settings` + `Copy details`; give the technical line mono/micro + expandable.
- **S6 Picker ①② / Add-project ①②③**: picker and modal lack search/browse/parent-nav/manage; folder list shows 4 items with no scroll cue; status line blank. Add filter + keyboard hint to picker; Browse… + breadcrumb + scroll to modal; row-remove in picker.
- **S7 Widget modals ①–③ (A/widget-modals-side.png)**: no per-Kind help/examples, spec is free text with no validation/preview. Add one-line helper under Kind, `Browse`/path picker for File/Root, `Test` for List, preview strip.
- **S8 Settings-Model (3,6) / Projects**: fixed right input column (~300px) leaves dead gap and clips long paths (`…/test/F`); raw text numeric fields lack steppers/units/slider. Make inputs flex (min 280/max 420), add steppers + %/tok hints.
- **S9 Settings-Keyboard ③ / About ③ / Model ⑦**: cards end mid-modal leaving 35–50% blank at 1280×960. Fill with secondary actions (Reset defaults, Advanced, Open data folder) and tighten spacing.
- **S10 Chat ⑥ / Live ⑤ / Offline ⑥ / Hero ⑧**: widget body typography (H2 ~20px, bold) competes with panel section labels; widget >40% panel with no max height/collapse. Cap body height + scroll, scale headings to 0.8, add collapse; default Notes widget should not mirror README.
- **S11 Files ⑦ / Viewer ②③④**: no file filter/collapse-all/reveal-active; large-file fallback drops syntax+line numbers; no in-file search/wrap/preview. Add tree filter + `Reveal` on open; keep line numbers (virtualized) for large files.
- **S12 Hero ⑩ / Live ⑦ / Chat ④**: long titles hard-clip in header and sidebar without hover tooltip or rename affordance; add title tooltip + inline rename.

## 5. Prioritized roadmap

| Pri | Item | Size | Impact |
|---|---|---|---|
| **P0** | S0 context-tokens reset bug (delete `gui_main.rs:2310`) | XS | High — removes permanently misleading `Unavailable` |
| **P0** | C2 persistence (panel/sidebar/last-session/expanded) + C3 persisted drafts | S | High — no data/layout loss |
| **P0** | C1 Appearance page (UI scale/font size + theme tokens; persist) | M | High — answers "font still small" without code edits |
| **P0** | C8 thread delete/rename + Data usage/open folder; S1 sidebar resize handle; S3 summary/meta on reload | S/M | High — basic management |
| **P0** | M1 command palette (Ctrl+K) + picker search/manage | M | High — unifies hidden actions |
| **P0** | S5 error card Open Settings/Copy; M7 empty states (offline banner, hero chips, widget modal help/preview) | S | High — recovery + testability |
| **P1** | C5 model dropdown from `/v1/models`, gated effort chips, per-thread model/effort, presets manage | M | High |
| **P1** | C4 editable keybindings + M8 nav shortcuts | M/S | Med-High |
| **P1** | M3 message search + history; M4 settings search index coverage | M/S | Med |
| **P1** | M6 composer controls: `/` menu + `@` files (attachments later) | M/L | High |
| **P1** | S6 add-project Browse/breadcrumb; S8 settings layout; S10 widget caps/collapse | S/M | Med — perceived quality |
| **P1** | C6 tool/permission settings (bash toggle, confirm, read-only mode) | M | Med-High for trust |
| **P2** | C7 project pin/reorder/label/color/archive; C11 onboarding wizard | M/S | Med |
| **P2** | Message hover actions/edit-resend/regenerate; code wrap/table menu; file viewer markdown/search/wrap | M | Med |
| **P2** | S4 table contrast/alignment; S9 settings dead space; S11 tree filter/reveal; S12 titles tooltip/rename | S | Low-Med |
| **P2** | C9 desktop notifications; C10 send-shortcut; thread pin/archive | M/S | Low-Med |
| — | Skip T3 web-IDE features (C12) | — | — |
