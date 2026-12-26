# minag GUI redesign — independent UI/UX + code review (round 3)

Read-only audit of the redesigned egui/eframe 0.38 GUI.

**Snapshot reviewed:** `src/gui_main.rs` @ 2026-12-24 10:52:21 (5639 lines, md5 `ee7a8db449cd5434dbbebd22ecd1a802`), `src/gui_util.rs` @ 10:26 (md5 `4e7877644eaef10bff42a79d5a83374b`), `src/gui_render.rs` unchanged since 09:00.
The file was edited several times while I reviewed (`fm()` medium weights, 32px settings gap, floating scrollbars, slash-focus in Settings, details hidden under New widget, ps-36 thread rows). Findings below were re-checked against the 10:52 snapshot; screenshots are from 09:17–10:17, so a few (font weight, scrollbars) are slightly stale, which I note where relevant. Line numbers may drift if edits continue.

Screenshots referenced by path are in `/tmp/opencode/shots/`. Coordinate notes are approximate pixels in the window-only captures.

---

## P1 — Must fix (broken / confusing / ugly)

### P1-1. The Details popover covers the composer — including Send/Stop — on narrow windows

**Evidence**
- `details_popover` (`src/gui_main.rs:3942-3988`): card is fixed 280px wide at `x = viewport - 292`, `top = 62`, `max_h = viewport_h - 74`, painted in `Order::Foreground` *after* the dock/transcript (`src/gui_main.rs:5343-5356`).
- The composer uses the full centred central column (up to 820px) (`src/gui_main.rs:1866-1877`, `src/gui_main.rs:1943-2018`), not a right-inset lane.
- At 938×1014 (`m29-start.png`): composer spans x≈288–906, y≈923–978; the send button circle is at ≈(874, 949). The popover spans x=646–926, y=62–1002. At 1896×1014 (`w2-details.png`) the popover is already at max height (measured fill rows y≈63–1000, x=1604–1885), so at 938 width with current widget content it reaches y≈1002 and covers the right ~260px of the composer, completely hiding Send/Stop.
- Because the popover `Area` sits on `Foreground` and is hit-tested, those covered composer pixels cannot be clicked. While a turn is running, the mouse-only **Stop** button is unreachable (Enter still sends, but there is no mouse stop; Esc does not close the popover either — see P2-1). `m50-empty-details.png` shows the same horizontal geometry next to the draft hero (short card there, so no composer collision yet; with a tall card it also covers the hero composer).

**Why it's bad:** a floating overlay must never make the primary composer controls unclickable. The earlier reserved-panel layout at 938 (`m47-state.png` shows composer x=288–614, card x=646–926) avoided this; reverting to pure overlay re-introduced the problem.

**Suggested fix:** when Details is open on a narrow window, either
1. inset/reserve the central content on the right (shrink dock + transcript lane by ~296px, like `m47` / T3's inline card when the chat column is below its minimum), or
2. clamp the popover's `max_h` so its bottom stays above the dock/composer top when a transcript is showing (e.g. `composer_top - 8 - top`) and let the card scroll internally, and
3. keep the hero/composer lane left of `viewport - 300` at narrow widths.
Add a screenshot test at 938×1014 with a full-height card and verify Send + Stop are clickable.

### P1-2. Settings edits are silently discarded when the modal is closed, the backdrop/Esc is used, or the page is switched while a field has focus

**Evidence**
- Values are only committed inside `if lost { … }` blocks after each `s_text(...).lost_focus()` (`src/gui_main.rs:3140-3197`, numeric fields `3280-3343`, Project root `3390-3400`).
- Close button: `src/gui_main.rs:3080-3083` sets `show_settings = false` and `return`s **before** the content/ScrollArea is drawn.
- Backdrop click: `src/gui_main.rs:2703-2706` returns before the modal body.
- Esc: `src/gui_main.rs:5252-5261` clears `show_settings` before `settings_modal` is drawn at all.
- Nav click / search-result click (`src/gui_main.rs:3015`, `2933-2934`) changes `settings_tab` in `settings_nav` before `settings_content` runs, so the old page's focused `TextEdit` is never drawn that frame and `lost_focus()` never fires.

**Why it's bad:** the page says "Changes save as you leave a field", but the common sequence *type Base URL/Temperature → click X, press Esc, click backdrop, or click Projects* produces no toast and the value reverts on reopen. This is silent input loss in the primary settings flow.

**Suggested fix:** decouple commit from `lost_focus` being observed: either save on `changed()` (debounced or on Enter), or keep dirty flags and call `commit_pending_settings_fields()` before any close path, backdrop close, Esc, and before changing `settings_tab` (and in `open_settings` / `Drop`). Simpler egui pattern: render the body first and handle close after, or handle `TextEdit::lost_focus` from previous-frame memory. Add a regression test for "type → Esc → reopen".

---

## P2 — Should fix

### P2-1. Details popover doesn't dismiss like a popover
**Evidence:** Esc chain (`src/gui_main.rs:5252-5261`) handles add-project, new-widget, settings, file view — never `show_details`. No outside-click handling in `details_popover` (`src/gui_main.rs:3942-3988`); outside clicks fall through to the chat/transcript. The header toggle (active only when `open_file.is_none()`, `src/gui_main.rs:1747-1767`) is the only way to close, and it still looks enabled while a file is open even though the popover is not shown.
**Why bad:** users expect Esc/outside-click to dismiss a floating popover (T3 does), and the toggle is a dead control in file view.
**Fix:** add `show_details` to the Esc chain (after higher modals, before file view), close on a click outside the card + toggle rect, and either hide/disable the details toggle in file-view mode or document it as sticky.

### P2-2. Settings auto-save has no validation feedback and cannot report failure; Reasoning effort is a raw text field
**Evidence:**
- Invalid numbers (`"abc"`, `0`) silently snap the field back to the old value with no message (`src/gui_main.rs:3277-3340`).
- Base URL is accepted as any non-empty string and saved (`src/gui_main.rs:3138-3146`) before the async probe later shows "Unreachable".
- `save_settings` ignores `create_dir_all`/`write` errors (`src/gui_util.rs:554-589`), yet the UI always toasts "Saved".
- Reasoning effort is `s_text(..., "server default")` (`src/gui_main.rs:3177-3199`) even though the allowed values (`none/low/high/xhigh`) and the server-reported efforts are known (`apply_probe`, `src/gui_main.rs:2276-2349`). `m12-settings-projects.png` / `w4-settings-wide.png` show it as a text input.
**Fix:** use a dropdown/segmented control for reasoning effort (options from probe + "Server default"); validate numbers/URLs on blur and show a red inline/toast error while reverting only on invalid input; have `save_settings -> Result<()>` and toast "Could not save settings: …" instead of "Saved" when the write fails. Consider silent success + error-only toast to match T3.

### P2-3. Settings rows use one fixed 280px control column for every row; Presets overlap at mid widths; rows overflow on small windows
**Evidence:**
- `cw = 280.0_f32.min((col * 0.5).max(150.0))` (`src/gui_main.rs:3113`, `3363`, `3572`) is passed even to rows with an 80–130px control: Detect (`3241-3247`), Connection (`3222-3230`, 110px cell), Add project (`3433-3441`), About rows (`3585-3648`), Keyboard (`180` at `3548`). `s_row` (`src/gui_main.rs:2400-2434`) reserves `cw + 32` and clamps `left_w` to 60.
- At 938 (`m23-added-project.png`), the Add-project description wraps at ≈265px ("…You can start / a thread in it right away.") while the button sits at x≈762–868 — ~165px of blank space between text and control. Connection's dot/text box is 110px wide with the dot at the cell's left edge and "Connected"/"Unreachable" right-aligned (`src/gui_main.rs:3222-3230`; `m22-detect-toast.png` shows the dot ≈x765 and label starting ≈x805, a ~37px gap).
- Presets buttons total ≈256–266px (`s_preset_control`, `src/gui_main.rs:2621-2665`) but are placed in a cell that shrinks below that when `col*0.5 < 280`: at a 752px-wide modal (≈800px window) `col=463`, `cw=231.5`, so the preset row overflows its cell by ~25–35px; at ≈760px window it overlaps the left description column. With the 56px nav rail the same overflow happens below ≈670px window width.
- Below ≈420px window width, `left_w` clamps to 60 while `cw` clamps to 150, so `60 + 32 + 150 = 242 > inner width` and row controls paint outside the card. `NativeOptions` sets no minimum inner size (`src/gui_main.rs:5582-5585`).
**Why bad:** descriptions wrap for no reason at the common 938px width, small controls float far from their labels, and mid/small window widths visibly overlap or spill out of the card.
**Fix:** size the control column per row (or lay out RTL so the control takes only its natural width and the text takes `available_width`); cap text inputs at ~224–240px on narrow cols; let Presets wrap to two rows or shrink; give `settings_modal` a minimum content width / horizontal handling and set `min_inner_size` (e.g. 720×520). Make the Connection control `dot + gap + label` as one RTL group instead of a fixed 110px box.

### P2-4. Settings search doesn't jump to the matched setting; same-page results look like no-ops; scroll offset is shared across pages
**Evidence:**
- Result click only sets `settings_tab = page` and clears the query (`src/gui_main.rs:2933-2934`); nothing scrolls to or highlights the matched row. On the default 1180×780 window, searching "Temperature" while already on Model & server clears the search and leaves you at the top of "Server" with Generation off-screen.
- `ScrollArea` id is a constant `"settings-scroll"` (`src/gui_main.rs:3084`), so offsets persist across page switches (and search jumps), and there is no scroll reset.
- All results belonging to the current page get the active fill (`active = self.settings_tab == page`, `src/gui_main.rs:2896-2902`), so e.g. several "Model & server" matches are all highlighted as if they were active nav items.
- (The `/` shortcut was just fixed at 10:46 via `settings_focus_search`, `src/gui_main.rs:2676-2683`, `2823-2826` — do not regress this.)
**Fix:** keep the target row id per result; on click set tab + target, reset scroll, and after drawing call `scroll_to_rect` on the target row with a 1s highlight; use a per-tab scroll id or explicit offset reset; don't apply active-page fill to search result rows (only hover/focus).

### P2-5. Sidebar search: clear button shifts the New-thread pencil and is an 18px target; Esc only works while the field has focus
**Evidence:**
- `src/gui_main.rs:849-880`: `te_w = available - clear_w` but the clear widget adds `item_spacing.x = 8` before it inside a fixed 196px content width, so the frame grows by 8px and pushes the 28px pencil button right. Measured in `m26-sidebar-search.png` vs `m29-start.png`: pencil icon x=233–244 vs 227–238 (6px shift at the older 6px spacing; now 8px).
- Clear control is 18×18 (`src/gui_main.rs:869-880`) with an 11px glyph. Esc clears only when `resp.has_focus() && esc` (same block) — after clicking a result/tab focus moves, so Esc no longer clears the active filter.
- Search matches only thread title/project name (`src/gui_main.rs:1119-1126`), not message text (T3 searches messages + excerpts), and the same `find_text` box remains visible/editable in the Files tab where it filters nothing.
**Fix:** account for spacing or put the clear button in a fixed-width right slot with `ui.put` so the pencil never moves; make clear ≥24×24; handle Esc in `app.ui` whenever `find_text` is non-empty and no overlay is open (clear, keep focus); add ↑/↓/Enter result navigation; disable/clear search in Files or filter files; note full-text search as a known gap (or search transcript lines).

### P2-6. Context ≥80% warning state is dead code
**Evidence:** `val_col` returns `C_SOFT` for both `ratio >= 0.8` and the else branch (`src/gui_main.rs:4153-4157`), and the bar is red only at ≥0.9 else `C_LINK` (`src/gui_main.rs:4187`). The checklist/T3 require warning at ≥80% and error at ≥90%; there is no amber token in the `C_*` list.
**Why bad:** no visual warning before the error threshold; users hit red with no prior escalation.
**Fix:** add a warning token (e.g. derived from T3 `--warning-foreground #fbb900` / amber-400) and apply it to fill + value at ≥80% (<90%); default fill could be ink/80 per T3 or keep teal; unit-test thresholds.

### P2-7. Tasks section deviates from T3 and doesn't handle longer plans
**Evidence:** `details_plan_section` (`src/gui_main.rs:4222-4320`): completed check is gray `C_MUTED` (`4277`), completed text is the dimmest `C_FAINT` plus a hand-drawn strikethrough (`4305-4311`); pending ring is `C_FAINT`; rows are 26px; the list has no `max_height`/own scroll; empty plan renders "No tasks yet" (`4255-4265`); no collapse chevron/compact mode. `w2-details.png`/`m49-scrolled.png` show the struck-through completed steps.
**Why bad:** T3 uses a success-green check and muted (not struck/not faintest) text; strikethrough plus low contrast hurts scanning, and 10+ steps push Widgets/Context context far down while the whole card scrolls. "No tasks yet" adds a dead row instead of collapsing.
**Fix:** add `C_SUCCESS` (green) for completed check and "all done" count; completed text = muted/60 without strike; running = teal ring-dot + ink; pending = muted ~40%; add a collapse chevron (collapsed shows current step or "All done"); cap list at ~192px with its own scroll; collapse the section body when empty (keep heading optional) instead of "No tasks yet".

### P2-8. Widget text/list bodies render raw, truncated file tails — the Notes widget reads as broken Markdown
**Evidence:** `widget_text_body` (`src/gui_main.rs:4718-4746`) shows the **last 40 lines** of the file, each ellipsized to card width in mono with only a hover tooltip; `w2-details.png`, `w3-card.png`, `w3-details-scroll.png` show `## Parity subcommands`, fenced ```sh, and half-cut commands like `minag snapshot checkpoint|list|rest…`, `~~Arch/CachyOS system package (person…`. `widget_list_body` (`4751-4809`) takes first 40 lines and renders nothing when the command succeeds with empty stdout (stale=false, cached empty → empty loop); `details_widgets_section` also has no per-section header (it's a tail of README.md with no filename).
**Fix:** render `.md` through the existing Markdown/prose renderer (`gui_render::render_blocks` / `render_final`) or show wrapped selectable text / a proper code block with horizontal scroll; show a small header ("README.md · last 40 of N lines") or show the head; for list widgets display timeout/exit/empty-output states explicitly; align body content with the +10px label inset.

### P2-9. Small hit targets, mouse-only folder "+", no focus rings, and no modal focus trap
**Evidence:**
- Sub-24px targets: sidebar search clear 18×18 (`src/gui_main.rs:869`), settings search clear 20×20 (`2829-2836`), widget remove X and refresh 20×20 (`4388-4399`, `4411-4422`), New-widget close 18×18 (`5044` + `icon_button` `4824-4839`), file tree "+N more" rows 22px high and styled as plain 12px mono text (`4921-4938`, `4999-5016`), not a 36px T3 reveal row.
- Folder "+" exists only while the header is hovered: `has_plus = hovered && cwd.is_some()` (`src/gui_main.rs:1266`), and the `interact` is inside `if has_plus` (`1317-1342`). Keyboard users can never focus or invoke it; Enter on the folder header only toggles collapse.
- Custom-painted controls decide visuals from `ui.rect_contains_pointer`/hover, never `resp.has_focus()`. Only text fields get a focus ring (`s_text`, `src/gui_main.rs:2499-2506`); sidebar search only changes fill. In egui 0.38 `Sense::click()` is focusable, so Tab lands on these controls with no visible cue.
- Scrims and the modal background are `Sense::click()` (`src/gui_main.rs:2690-2702`, `2713-2717`, `3671-3683`, `5358-5377`), so the full-screen scrim and modal background enter the focus chain; there is no focus lock or disabling of underlying UI while modals are open. Tab/Enter can activate background sidebar/header/composer behind the scrim, and Enter on a focused scrim "clicks" it and closes the modal.
**Fix:** give every icon action a ≥24px (prefer 28px) hit rect with a smaller painted glyph; keep the folder "+" widget always allocated and show it on `hovered || has_focus()`, participating in Tab order; add a 1–2px `C_LINK` focus ring to every `interact` response that checks `has_focus()`; for modals install a focus trap/`set_enabled(false)` on the underlying UI and make scrims non-focusable (e.g. `Sense::click()` + `surrender_focus`/dedicated backdrop handling, or use `egui::Modal`-style focus blocking).

### P2-10. File viewer: scroll offset carries between files; binary files render garbage; no highlighting/Markdown/wrap toggle; copy gives no confirmation
**Evidence:**
- `ScrollArea::vertical().id_salt("file-view")` (`src/gui_main.rs:4606-4609`) is constant for every file, and `open_file_view` (`1641-1644`) only swaps `self.open_file`. Scrolling README then opening `src/http.rs` opens mid-file at the previous offset.
- `load_file_view` decodes all bytes with `String::from_utf8_lossy` (`src/gui_main.rs:189-243`); `.png` files are listed in Files (`m2-files.png`: assets/logo-mark.png), so clicking one previews replacement-character garbage (up to 300KB/6000 lines).
- Code body is one selectable, `.wrap()` mono label (`src/gui_main.rs:4662-4669`); `m3-fileview.png` shows README.md as raw `##`/backticks, `m5-fileview-breadcrumb.png` shows Rust wrapping at column 0 with no line numbers or color. Existing `gui_render::hl_segments_raw` (`src/gui_render.rs:1021`) and prose/Markdown rendering (`render_blocks` at 629) are unused here.
- Copy button (`fv-copy`, `src/gui_main.rs:4491-4510`) sets `self.status` (`4680`) which is shown only in the dock — hidden while the file viewer is open (`app.ui`, `src/gui_main.rs:5343-5345`); no toast/icon change, so clicking Copy has zero visible feedback.
**Fix:** key the scroll area by path (`id_salt(("file-view", &rel))`) or reset state on open; detect binary files (NUL byte / invalid UTF-8 share) and show a "Binary file · N KB" notice (or render images); use `hl_segments_raw` with a per-extension language map + line numbers, a wrap/nowrap toggle, and `render_blocks` for `.md`; route copy feedback through `toast` and/or a 1s Check-icon swap.

### P2-11. Details/File-view actions give no feedback when the dock is hidden
**Evidence:** `details_project_section` "Open project folder" / "Copy workspace path" only set `self.status` (`src/gui_main.rs:4103-4115`); the dock (the only consumer of `status`, `src/gui_main.rs:1854-1938`) is not rendered on an empty "New conversation" hero (dock returns early, `1854-1857`) nor in file view (`5343-5345`). Same for file-view copy. `xdg-open` spawn failure is ignored.
**Fix:** use `self.toast(...)` for these actions (as Settings already does), or draw the status line in the hero too; report spawn errors.

### P2-12. Switching threads silently cancels a running turn and composer text follows you across threads/projects
**Evidence:** `open_session` calls `detach_running()` (`src/gui_main.rs:1484-1486`; `546-557` drops the event receiver and cancels the flag), as do `new_conversation` (`583-584`), folder "+" (`668`), and Settings "Use" (`3528-3538`). `session_row` has no running/busy indicator (`1403-1481`). `self.input` (the composer draft, field at line 92) is never cleared/saved in `new_conversation` (`583-608`) or `open_session` (`1484-1521`), so text typed in one thread moves into another project's thread and can be submitted there.
**Why bad:** T3 threads run independently and show Working state; losing an in-flight run or sending a draft to the wrong project is surprising and risky.
**Fix:** at minimum, confirm before switching/creating while `running` (or keep the run attached to its session dir/thread); show running status in the sidebar row + header; store `input` per session dir (clear on switch if no per-thread draft is kept).

### P2-13. Toasts collide with the Settings modal corner and disappear too quickly for long messages
**Evidence:** `toast_overlay` is anchored to viewport `RIGHT_BOTTOM(-16,-16)` in `Order::Tooltip` (`src/gui_main.rs:3903-3940`), auto-dismiss 2.2s. At 938×1014 the Settings modal spans x=24–914, y=24–990; a toast sits at x≈727–914/y≈966–1000 (m23-added-project.png, m24, m25) or x≈601–914/y≈943–990 for long probe results (m22-detect-toast.png), crossing the modal's bottom-right border and covering its corner. Long "Detect — Server unreachable …" text wraps to 2–3 lines and is unreadable in 2.2s; no pause/dismiss.
**Fix:** when a modal is open, anchor the toast inside the modal content (bottom-centre or bottom-right inset 16px, above the footer) or reserve space; keep global bottom-right otherwise. Extend duration to ~4s, pause on hover, allow click/× dismiss; keep the `Saved` success toast shorter-lived than errors.

### P2-14. About and Keyboard pages contain misleading affordances/copy
**Evidence:** About says "Where the desktop app keeps its state. **Click a row to copy the path.**" (`src/gui_main.rs:3625`) but only the trailing Copy button is interactive (`3636-3644`); clicking the row/description does nothing (`m14-settings-about.png`). Keyboard page includes ("Open file", "Click a file…", **"Click"**) rendered inside a keyboard-key badge (`src/gui_main.rs:3554-3566`, `m13-settings-keyboard.png`), and the section subtitle "Shortcuts available anywhere in minag" is inaccurate (Send/New line are composer-only; "Open file" isn't a shortcut at all).
**Fix:** either make the whole About row clickable (row interact → copy + toast) or change the copy to "Use Copy to copy the path"; remove the "Open file / Click" row from the keyboard table, and retitle the page "Shortcuts" (or make it a real Keybindings page with tooltips/hints only for shortcuts that actually work globally).

---

## P3 — Nice-to-have / polish / code hygiene

1. **Sidebar fidelity/state** — Sidebar is fixed 256px, `resizable(false)` (`src/gui_main.rs:740-744`), while T3 is drag-resizable 208px–viewport−640 and persists width; `sidebar_open` is not persisted; no Ctrl+B / Ctrl+Shift+B handlers (only N/Esc, `5252-5279`), no shortcut hints in the details/sidebar toggle tooltips. Collapsed folder expansion is in-memory only (`expanded_projects`, `show_all_projects`, `sidebar_open`, lines 139-141, 152) — lost on restart. Collapsed empty folders hide the count entirely (`show_count` requires `!members.is_empty()`, `1267`), leaving only a chevron. Folder "+" switches the active workspace and creates a draft (`new_thread_in_project`, `665-676`), and repeated new-thread clicks on an already-empty draft create orphan empty session directories that `load_sessions` later filters (`gui_util.rs:829-831`). The dead "No projects yet"/unreachable-picker branches (`src/gui_main.rs:1176`, `3443-3458`, `890-918`) can never trigger because `MinagApp::new` always ensures the active workdir (`293`) and the current project has no Remove button.
2. **Header / popover geometry** — Header is 62px tall (inner margins 10+10 + content 42, `1654-1658`, `1844-1848`) vs T3's 52px, and the popover's `top = 62.0` (`3945`) hardcodes that duplicate. `ctx_label` disappears whenever `show_details` is true (`1681`) even when the popover is suppressed by an open file, so the context numbers vanish in file view if Details was toggled on. No tooltip on the truncated header title; project crumb lacks the T3 favicon/monogram. Stale comments still reference the removed widget rail/FreeHand 1:1 rendering (`2-3`, `25`, `1662`, `1850`, `2062`), `settings_tab` doc comment still lists old pages (`121`), `settings_msg`/`last_elapsed` are write-only leftovers (`98`, `151`).
3. **File tree** — `more:` cap is shared between dirs and files (`more_key = format!("more:{}", cache_key)`, `src/gui_main.rs:4875-4879`, used at `4933` and `5010`), so expanding "+N more dirs" also expands files; the `_cap` parameter of `dir_rows` is ignored (`4839`, callers pass 40 for widget roots at `4708`), so custom filetree widgets also cap at 10/200. "+N more" rows are 22px mono text with no chevron/row hover (`4921-4938`, `4999-5016`) — restyle like the sidebar's 36px reveal row. Duplicate widget IDs occur if a custom filetree root overlaps the main tree (same `scope_id().with(("file", full_path))`, `4985-4993`). Every file gets the generic `FileText` icon; dirs have only a chevron; depth >6 truncates silently. Path in Files header is ellipsized with no tooltip (`1580-1586`).
4. **File viewer chrome** — The old thread header (`minag / <thread>` + model chip + toggles) remains above the file's own 40px subheader (`m3-fileview.png`), duplicating navigation for a project-level file; consider project/path crumb instead. (`open_settings` no longer clears `open_file` — `613-623` — so Settings overlay keeps the file behind it; good, don't regress.) Breadcrumb separators use hard-coded `0x55,0x55,0x5c` (`4576`, `4598`) and context track/tick use `0x3d3d45`/`0xb4b4ba` (`4178`, `4199`) instead of tokens.
5. **Modal consistency** — Settings modal fill is `C_BG` (`2719`), Add-project is `C_RAISED` (`3702`), New-widget is `C_SIDE` (`5030`); scrim alphas are 150/150/110 (`2698`, `3679`, `5371`). New-widget dialog (`5018-5103`) has an 18px close target, no initial focus on Name, and uses stock `egui::Button` styling for Kind/Add/Cancel (different typography/metrics from the rest); Autofocus on the Name field would make Enter-to-submit work immediately. Add-project dialog has hard-coded height 168 (`3665`) leaving ~35–40px dead space at the bottom (`m30-addfocus.png`), no title, and error text only in the 12px preview subline (field border stays neutral). Consider an "Undo" toast for project removal instead of immediate hide.
6. **Details visual nits** — Section heading rows are 28px (`4007`) vs T3's 32px; context row is 26px vs 24; row height/icon spacing otherwise good. Widget body is flush with the card padding while the title is at +10px (`4372-4386` vs `4726-4745`). Context row is hover-only (tooltip) — fine. List widget with empty stdout renders nothing (`4751-4809`). Widget X removes immediately from `widgets.json` with no undo (`4685-4692`); 20px X/refresh are noted in P2-9.
7. **About visual nits** — "Active model" value is painted `C_RED` whenever the probe fails (`src/gui_main.rs:3616`), turning informational text red (`m14-settings-about.png`); use a red dot/"offline" suffix and keep the model name normal ink. Connection row repeats "Unreachable" in both description and trailing status (`3198-3240`).
8. **Performance / per-frame work** — Settings > Projects recomputes per-project thread counts by calling `session_cwd()` (a `meta.json` file read) for every project × every session on every frame (`src/gui_main.rs:3460-3467`; sidebar caches this, Projects doesn't). The file viewer clones the entire file text (up to 300KB) every frame (`4465`) and transcript clones all lines each frame (`2083`). Cache counts and borrow strings instead of cloning.
9. **Keyboard page scope** — Beyond the bogus "Click" row (P2-14), there are no shortcuts/hints for toggling sidebar or details, and the page is read-only; consider listing only real shortcuts and adding Ctrl+B / Ctrl+Shift+B handlers + tooltips.

---

## What is already solid (don't regress)

- **Tokens & contrast:** palette matches the approved `C_*` values; every token is used; `C_FAINT` was deliberately lightened for WCAG AA metadata contrast (`30-35` in `gui_main.rs`); teal-on-dark and red-on-raised are legible; no glass/blur hacks.
- **Medium/Bold fonts now wired:** `fm()` is used across folder names, tabs, thread rows (current thread medium), header title, section labels, row titles, buttons and nav labels; `fb()` for section headings/brand; real Noto Medium/Bold faces resolve here (`fc-match sans-serif:medium` → NotoSans-Medium).
- **Scrollbars:** global `ScrollStyle::floating()` + `VisibleWhenNeeded` for settings, details and file viewer (just added); sidebar keeps hidden scrollbars like T3.
- **Sidebar geometry:** 256px fill/hairline, 32px search + 28px new-thread, 28px Conversations/Files pill with 24px tabs, 32px folder headers (monogram tile, medium name, collapsed count, 12px chevron, 24px hover "+" tooltip, count hidden on hover), 36px thread rows with 36px text inset, active/hover fills, 12px faint time, 6-thread preview + active thread + 36px "Show N more/less" with +36px label alignment (new), footer Settings row fits exactly inside the 8px bottom margin at 938 and 1896 (verified pixel rows), empty/no-results states, search replaces folders.
- **Sidebar behavior:** projects persisted + seeded from sessions, active workdir ensured, add-project semantics (adds without switching when a loaded thread exists; moves an empty draft), remove hides sessions but keeps files, "+" starts a draft in that project, show more/less and preview+active logic match T3.
- **Files tab & viewer basics:** project header (folder, 12px path, 24px refresh, divider), 24px tree rows (dirs first, hidden dot/target/node_modules, selected file fill/ink, hover fill, tooltip "Open rel"), 40px file subheader with bottom hairline, 12px breadcrumb (ancestors muted, current medium ink, ellipsis prefix), 28px copy/close hover-filled actions with tooltips, meta line, truncated-preview notice, raised bordered code surface, selectable text, error state, Esc closes when no text field owns keyboard, scrolling now visible.
- **Add-project dialog:** command-palette placement at 18% height, autofocus, live preview (monogram/name/path), inline error in red, clear-on-typing, Add + Enter keycap, Esc/backdrop dismiss, focused/blurred visual; `m30-addfocus.png` reads well apart from bottom space (P3).
- **Details:** 280px, 12px right inset, 16px radius, raised fill + hairline + soft shadow, internal scroll with floating scrollbar, hidden while settings/add-project/new-widget are open (`5350-5356`), header context suffix removed while open (`1681`), 32px action rows with 16px icons and hover fill, context bar/tick/value/tooltip, task count and glyphs present, widgets empty state, "+" 24px target; stable persistent IDs; new-widget scrim/z-order issue from earlier version is fixed.
- **Settings shell:** 1280×960 max, 16px radius, dimmed click-away backdrop, 240px `C_SIDE` nav (56px rail under 680px modal width), 32px search row with working `/` focus shortcut (new), 32px nav items with 16px icons/medium labels, grouped Agent/Code/More, active fill, row-level search with "No settings found" and Group › Section sublines, 48px header crumb + 28px close, centred 896px content column, 16px bold section titles + 12px descriptions, 12px-radius raised cards with divided rows, 32px gap, 14px medium titles, 30px inputs with teal focus ring, outline/primary 30px buttons, 28px icon buttons, presets, kbd badges, Current chip; scrollbar visible when needed.
- **Settings data flows:** project root set/validation toast, Add project over modal, "Use" switches and keeps modal open with Current chip, remove works, copy path toast, About copy buttons toast, presets apply + probe + toast, Detect/Connection/About use background probe state; auto-save on blur works when focus moves within a page (P1-2 only affects exiting/switching while focused).
- **Keyboard baseline:** Esc layering add-project → new-widget → settings → file-view works; Ctrl+N gated by modals; composer owns Enter/Shift+Enter only when focused; slash-in-settings works; no persistent ID collisions found in main sidebar/settings/detail paths (only custom-tree-root overlap noted in P3).


---

## Resolution addendum (same day, after the audit)

Status of findings against the final build (all verified by re-running the GUI,
`cargo test --offline`: 45 lib + 13 gui = 58 passing):

### Fixed (P1)
- **P1-1 Details covers composer**: `composer_card` records `composer_top` every
  frame; `details_popover` clamps its max height above `composer_top − 8px` and
  scrolls internally. At 938px the card now stops above the composer, so Send /
  Stop stay visible and clickable. (Wide layout unchanged; verified 1896px and
  by geometry at 938px.)
- **P1-2 Settings edits lost on close/tab switch**: new `commit_settings_fields()`
  validates + applies all field strings and the project root, saves once, toasts
  success/error and probes on Base URL change. Called on field blur, before
  Esc/X/backdrop close, before nav/search page switches, and before Add
  project / Use. Verified: type Temperature `0.255` → Esc → settings.json updated;
  invalid Max tokens `0` → Esc → red toast, value reverted, file unchanged.

### Fixed (P2)
- **P2-1**: Details closes on Esc and on pointer press outside the card; opening
  a file clears details so the header toggle is never dead in file view.
- **P2-2**: `save_settings` returns `Result<(), String>` and commit surfaces
  write failures; invalid numbers/URL/model/project root revert with red toasts;
  Reasoning effort is a T3-style chip group (Default/none/low/high/xhigh) driven
  by the same commit/validation path; About "Active model" shows "· offline"
  instead of turning informational text red.
- **P2-3**: per-row control widths (Detect 120, Connection natural inline
  dot+label, Add project 140, Projects 92, Copy 104, Keyboard 110, Actions 232);
  Presets/effort use a wrapping `s_chip_flow` so they never overflow at mid or
  narrow widths; text inputs cap at `(col*0.52).max(140)`; `min_inner_size`
  (720×560) prevents impossible row math.
- **P2-4**: settings search result click commits + jumps; matched `s_row` gets a
  teal highlight and `scroll_to_rect(Align::Center)` for 1.6s; scroll id is
  keyed by a generation counter so page switches/jumps reset scroll; search
  result rows only fill on hover (no active-page fill).
- **P2-5**: sidebar search clear sits in a fixed 24px slot (pencil never
  shifts, 24px target); Esc clears a non-empty search even when the field is
  not focused; Files tab search now filters workspace file paths recursively
  (clickable results replacing the tree).
- **P2-6**: added `C_WARN #fbb900` and `C_OK #34d399`; context value + bar are
  amber ≥80%, red ≥90%; all-done Tasks count is green.
- **P2-7**: Tasks uses green check + muted (not struck/faint) text, caps lists
  at 192px with inner scroll, collapses empty plans (no "No tasks yet" row, no
  dangling divider), "all done" green count.
- **P2-8**: text widgets render `.md` via `render_blocks` (first 14 lines + "…
  N more lines"); other text is selectable wrapped mono (first 30 lines); list
  widgets inset/align and show "no output" for empty results.
- **P2-9 (partial)**: folder "+" is always allocated/focusable and revealed on
  focus with a focus ring; folder headers, session rows, search clears, chips,
  file-view actions and widget icons get focus rings/hover feedback; widget
  X/refresh targets 24px; New-widget close 24px + name autofocus; scrims and
  modal backgrounds surrender focus so they never sit in the Tab chain. Full
  modal focus trap and focus rings on literally every custom row remain
  follow-ups.
- **P2-10 (partial)**: file viewer scroll id is per-path; binary/non-UTF-8 files
  show "Binary or non-UTF-8 file — preview unavailable (size)"; copy shows a
  toast; code column capped at 1100px and centred; breadcrumbs use tokens.
  Syntax highlighting/line numbers/wrap toggle and Markdown source preview
  remain follow-ups.
- **P2-11**: Details Open folder/Copy path and file viewer Copy use toasts and
  report spawn errors (no longer silent when the dock is hidden).
- **P2-12 (partial)**: composer drafts are stored per session dir (`drafts`), so
  text no longer leaks across threads/projects; switching still cancels an
  in-flight run (single event loop) — background runs remain a follow-up.
- **P2-13**: toasts moved bottom-centre inside modals (no longer collide with
  the modal corner), errors stay 4.2s / successes 2.4s, hover pauses the timer,
  click dismisses.
- **P2-14**: About Data copy says "Use Copy to copy a path."; Keyboard page lists
  only real shortcuts (Send/Enter, New line, New thread/Ctrl+N, Toggle
  sidebar/Ctrl+B, Toggle details/Ctrl+Shift+B, Close/Esc); Ctrl+B and
  Ctrl+Shift+B handlers added, header tooltips updated.

### P3 / small polish also applied
- Header is exactly T3's 52px (8 + 36 + 8) and the details popover sits 12px
  below it (`top = 64`).
- Directory/file "+N more" caps use separate keys and the custom-root cap hint
  is honoured; Add-project dialog height tightened to 148px; New-widget frame
  radius/fill/scrim aligned; markdown Notes widget compacted; file search and
  settings results counts fixed; `/` shortcut works when a button/chip has
  focus (uses `text_edit_focused()`), file-view Esc likewise.

### Known follow-ups (not blocking)
- Modal focus trap / full keyboard-row focus rings (partial above).
- File viewer syntax highlighting, line numbers, wrap toggle, Markdown preview.
- Background turns when switching threads (currently stops on switch).
- Resizable/persisted sidebar width and persisted folder expansion; undo for
  remove-project/remove-widget.
- `meta.json` per-frame counts in Settings > Projects and transcript/file clones
  could be cached for very large workspaces.
