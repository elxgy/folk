# minag GUI — second-round visual + functional audit

**Date:** 2026-12-24 (02:14–02:52 -03)
**Target:** `/mnt/secondary/datasets/test/minag/target/debug/minag-gui` (binary mtime 02:10; current sources `gui_main.rs` 02:08, `gui_render.rs` 02:10, `gui_util.rs` 01:57). Not rebuilt, no repo source edited; only this file was added. First-round baseline: `docs/UI-AUDIT.md` (40 findings, build D). Contract: `docs/DESIGN-SHEET.md` (02:08).
**Method:** isolated `HOME`s (`/tmp/opencode/r2-home` with 24 seeded sessions incl. CJK/emoji/long/multi-line/no-meta, custom widgets incl. a 3 s `list` command; `/tmp/opencode/r2-home-dead`), `--workdir /mnt/secondary/datasets/test/minag`, live Basalt/Qwen4 at `http://127.0.0.1:8082/v1`, dead port `:59999`. Captures: `grim -g "1920,0 1920x1080"` to `/tmp/opencode/r2/*.png`; input via `ydotool` (capture/2); pixel probes with ImageMagick raw RGB. Narrow test: dummy `ghostty -e sleep` split on workspace 7 → minag **938×1014** (`66-narrow.png`, `68-narrow-modal.png`). Screenshots referenced below are under `/tmp/opencode/r2/` (crops prefixed `c-`).
**Process note:** the app launches 1896×1014 at [1932,54]; an earlier 01-hero capture was taken before the first tile settled (UI shifted ~20px), so layout coordinates were always derived from each latest screenshot. No binary/source mismatch suspected — every claimed build-D fix probed was present.

## Summary

| Result | Count |
|---|---|
| Fixed (verified by pixels/behaviour) | 36 |
| Partially fixed | 4 (`UI-023`, `UI-026`, `UI-027`, `UI-040`) |
| Not fixed | 0 |
| Regression | 0 |
| **Total** | **40** |

New findings this round: **P0 0 · P1 0 · P2 0 · P3 6** (+ nitpicks listed separately). No blocker/major regressions found; the round-1 P1/P2 set is visually and behaviourally resolved. Top remaining items are all P3 (tool-adjacent reasoning chip, New-widget Enter-to-add, narrow table columns, rail body/toggle ordering, nested code-in-bold, search clear focus).

## 1. Status table — all 40 first-round items

| ID | Status | Evidence (pixels / behaviour) |
|---|---|---|
| UI-001 | Fixed | Clicked label text of Activity, Settings footer, New conversation, and 4 session titles; all reacted (`11-activity`, `18-settings`, `79-newconv`, `03-md-loaded`, `07`). Hover fills work; no blank-sliver click needed. |
| UI-002 | Fixed | Real bold faces loaded: brand/hero "minag", H1–H6, `**bold**`, `__bold__`, table headers, "Model server unreachable", Apply, Settings title, current row title visibly heavier (`c-md-inline`, `c-detect-done`, `c-49`, `64-dead-error`). No `.strong()` no-op remains visually. |
| UI-003 | Fixed | 188-char rust line soft-wraps inside code card (fill x 682..1504, `c-md-inline2`/`03`); later hr at y=324 spans 682..1501 and table borders/rows 682..1501 — column not widened, nothing escapes. |
| UI-004 | Fixed | Table columns aligned header vs rows; wrapped long cell grows row height; alignment markers honoured (Center "mid", Right "42"/"1234567" right edges aligned); borders 682..1501, within 820px lane (`03-md-loaded`, probes y=372/422/453/474). |
| UI-005 | Fixed | Wheel-up shows jump pill at (1092,927) (`04`,`05`); clicking it hides it (`06`); wheel-down at bottom does not show it (`09`, probe C_BG); rail scrolling on an at-bottom transcript never showed it (`25`, `27`, `36`, `37`, `39`, `42` probes C_BG). |
| UI-006 | Fixed | `**b**`, `*i*`, `***bi***`, `_i_`, `__b__`, `~~strike~~`, double-backtick span, bare URL link, `[text](url)`, `![alt](url)` alt-link all render (`05`, `c-md-inline2`); inline-code adjacency hugs punctuation. Nested code inside bold remains literal (new R2-04). |
| UI-007 | Fixed | Quote lines stacked, line 2 wraps inside 820 lane, inline code + bold render, `>no-space` treated as quote, left bar spans block (`04-md-top`). |
| UI-008 | Fixed | Settings fields all left edges 841–843 / right 1180–1182; labels fixed column; New widget Name/Kind/File left-aligned, Add aligned to label column (`18`, `c-45`, probes). |
| UI-009 | Fixed | Custom rows single line: dot+name left, × right (same row), long name ellipsized "Git branches and a very lon…"; Context "0%" stays visible with two long names (`25`, `c-rail-top`, `c-43rail`). |
| UI-010 | Fixed | Header left→right: model chip, sidebar toggle, rail toggle, gear (rightmost) (`c-header`, `c-66hdr`, `c-66hdr`). |
| UI-011 | Fixed | `C_FAINT` now `#8e8e98`: measured 5.90 on BG, 5.67 side, 5.46 raised, 4.89 hover-side, 4.65 press-side; timestamps/hints legible (`c-nometa`). |
| UI-012 | Fixed | Dead-port run wrote `transcript.json`+`meta.json`; sidebar row became "Say hi" (monogram S) matching header (64-dead-error); session dir present on disk (`r2-home-dead/.minag/sessions/1798090655024-80122-1`). |
| UI-013 | Fixed | `truncate` char-based; CJK title truncated by measured width with ellipsis "セッションのタイト…" (not 9 bytes); emoji/`lowercase` titles intact (`01`, `c-mono`). |
| UI-014 | Fixed | `list` runs on worker (`timeout -k 1s 2s`, `current_dir(workdir)`); refresh shows "loading…", Settings opened during load (UI responsive); 3 s command killed at 2 s; lines single-line ellipsized (`c-38`, `c-40a`, `40b`). No "timed out" marker (see nitpicks). |
| UI-015 | Fixed | Rail is root right panel: x 1648..1908 (260), left hairline at 1648, flush to window edge, right border at 1908, spans y 116..1067 below header (`25-rail-open`, probes). |
| UI-016 | Fixed | Docked composer fill 682..1503 vs column 682..1502; narrow 308..659 vs code card 308..657; hero 682..1503 (`05`, `66`, probes). Centered on column in both states. |
| UI-017 | Fixed | Off state = hollow ring (`C_MUTED`) on full-row hover fill; toggle hit row is full width; visually clear at 1.6× (`c-toggle-off`). |
| UI-018 | Fixed | Scrim dims background (bg 15,15,17→9,9,10; sidebar dimmed); click outside landed on a session row → modal closed, header still "Markdown stress test" (no click-through) (`23`, `c-23hdr`). |
| UI-019 | Fixed | No-meta session shows no sub-line (`c-nometa`); no UTC epoch date shown; recency from transcript mtime (live session showed "3m"); sub-line is project basename elsewhere. |
| UI-020 | Fixed | Activity shows "Recent activity" + title with collapsed last-line snippet ("Done.", "ok done", "# H1 Heading ## H2 Heading…"), consistent monograms, >12 rows scrollable (15 of 24 visible), search filters, footer visible (`11`, `c-activity`, `13`). New session appears after Done. |
| UI-021 | Fixed | Detect returned "Detect — Qwen4-35B-A3B · 262,144 tok · effort: xhigh/high/low/none (default…" and the modal did not move its top/inputs (top y=165 both; bottom grew 9px 447→456 only) (`18`, `19-detect-probing/done`, probes). Probes are off-thread; 8083 preset reported "Server unreachable…" quickly without freeze; could not catch the "Probing…" intermediate frame on fast local 8082. |
| UI-022 | Fixed | Single X at top-right; no chevron-down; modal title bold ("Settings") (`18`, `c-detect-done`). |
| UI-023 | Partially fixed | Tabs now outlined + capitalised ("File tree", "Text", "List"), empty-name inline error, duplicate inline error ("a widget with this name already exists — pick anot…"), scrim/X. **Enter-to-add fails**: Enter in Name/File only unfocuses the field (caret gone) and nothing is added; clicking Add works (`c-46`, `c-50`, `53a/53b`, widgets.json unchanged). Stale error also stays while editing (R2-02). |
| UI-024 | Fixed | No `assets/` dir; no `SEND_PNG`/`STOP_PNG`/`LOGO`/`more-48` refs; sidebar toggle teal when sidebar open, rail toggle teal when rail open (`c-header`, `c-66hdr`); gear hover tile + "Settings" tooltip (`c-tip-gear`). |
| UI-025 | Fixed | Status is displayed: "Loaded conversation." in dock status row after load (`03`, `09`), "Running… 0s"/"Running… 3s" (`73`, `74`), Applied/Detect/preset messages in modal (`20`, `21`), error in modal/error card; no longer dead. |
| UI-026 | Partially fixed | Live run shows "1 tool · 10s" (real tool count + wall time, no dead "›") (`75-live-done`). After reload the summary line is **absent** while tools/final/code remain (`77-reloaded`) — confirmed known limitation (a), P3. |
| UI-027 | Partially fixed | `reasoning_content` persisted in `transcript.json` (both tool-call and final assistant messages) and replayed as collapsed "▸ Thinking" chip; live chip shown (`05`, `75`, `77`). **But** `thinking:` lines next to tool groups are absorbed into the tool group: final-turn reasoning "Done." / "I should check the files first…" appear only as plain muted text inside expanded "Used N tools" (`08-tools-expanded`, `76-live-tool-expanded`) → R2-01 (P3). |
| UI-028 | Fixed | New conversation rest #26262a (38,38,42) → hover #303036 (48,48,54), i.e. lighter; session rows rest side → hover (34,34,37) (`01` vs `02`, `82` probes). |
| UI-029 | Fixed | Send/stop glyph is `C_BG` on teal: dark arrow on active (5.45:1), dark square on stop, 7.33:1 on hover token; active send state visibly teal (`c-h2`, `62` crop). |
| UI-030 | Fixed | Model appears only in header chip; hero hint is "Enter sends · Shift+Enter new line" (no model/ctx); dock row "context ~637 / 262,144 tok" (no model); rail Context "N / 262,144 tok" (no model) (`01`, `81`, `75`, `c-44`). |
| UI-031 | Fixed | Focused empty hero composer: caret sits left of placeholder with padding, no glyph overlap (`c-61`); hero block optically centered with sidebar+rail open (`81`). |
| UI-032 | Fixed | Always-visible ghost "copy" under every final and always-visible "copy" inside the code header (inside card, not straddling); clicks verified with `wl-paste`: final → markdown source incl. fences, code copy → `hello-from-minag` (`75`, `77`, clipboard check). |
| UI-033 | Fixed | Dead port: red dot + bold "Model server unreachable" + class hint "Check the Base URL in Settings and that the local server is running." + raw detail (`64-dead-error`). Other classes not triggered. Raw detail duplicates stream+nonstream attempt text (cosmetic). |
| UI-034 | Fixed | Row heights dynamic, long cells wrap inside measured column, alignment markers honoured (`03`, `c-66-table`); cells pass through `prose_segs` via `table_cell` (code-checked; seeded cells were plain). Narrow-column floor missing → R2-05. |
| UI-035 | Fixed | Clicking "+2 more files" revealed `snapshots.rs`/`web.rs` and removed the link (`31`→`34`); `docs` dir expands with chevron rotated (`35`); dir/file names ellipsized (long src names earlier); Context label gap 4px; thin scrollbar appears while scrolling (`c-44`); caps now stateful. Files remain inert (by design). |
| UI-036 | Fixed | Search field has C_RAISED fill + hairline frame + magnifier; typing "mark" filters to one row; × clears; "No sessions match" empty state shown; Enter with focus does nothing (`13`, `14`, `15`, `c-search-mark`, `c-nomatch`, `16` identical to `15`). Nit: × click drops field focus (R2-06). |
| UI-037 | Fixed | Monograms are first ASCII alphanumeric uppercased: `🚀 Deploy…`→D, `セッション…`→·, lowercase→L; Activity uses same title monograms (`c-mono`, `11`). |
| UI-038 | Fixed | DESIGN-SHEET.md rewritten to match observed build (bold/italic faces, 820 lane, root rail below header, composer=column, C_FAINT #8e8e98, copy, error classes, summary); POLISH/EXTRAS marked historical. Minor doc drift: "fixed-height message line" grows 9px. |
| UI-039 | Fixed | Multi-line title collapsed to single line in header ("First line of the prompt second line after newline third line") and sidebar (`c-78-hdr`, `c-mono`); Esc inside focused Settings field keeps modal open (`22`), Esc with no field focus closes; click-outside ok. Labels still unselectable (documented deliberate). |
| UI-040 | Partially fixed | `--print-config` now prints `reasoning_effort=` and `max_tokens=4096` (ran); single sidebar hairline at x=275 (no double at 262, probe `09`); empty `if` gone; dead PNG assets/refs gone. `render_thought_line` fallback remains (likely dead); `prose_line` is now the generic fallback. |

## 2. New findings (this round)

All new items are minor; ordered by severity. No P0/P1/P2 new defects were found.

### UI-R2-01 (P3) — Reasoning tied to tool calls is swallowed by the tool group (no Thinking chip)
- **Where:** `src/gui_main.rs:1256-1265` (`transcript()` tool-group scan includes `lines[j].starts_with("thinking:")` once a `$ ` line starts the group); producers emit reasoning before/after tool lines: `gui_util.rs:531-543` (`session_lines` pushes `thinking:` then `$ name …` then later `thinking:` before `--- final ---`) and `gui_main.rs:284-292`, `315-326` (live `ToolCall`/`Final`).
- **Evidence:** Live 1-tool run (`75-live-done.png`): only one "▸ Thinking" chip appears (the pre-tool reasoning); after expanding "Used 1 tool" (`76-live-tool-expanded.png`) the final reasoning "Done." is shown as a plain muted line next to the command/output. Same on reload (`77-reloaded.png`): final reasoning hidden in the collapsed group. Tools-session reload: "I should check the files first. / Then run ls and plan." renders as plain output inside "Used 3 tools" (`08-tools-expanded.png`); no Thinking chip at all for that turn.
- **Why it's wrong:** DESIGN-SHEET says reasoning is a collapsed chip persisted and replayed; instead tool-call reasoning is invisible when collapsed and reads as command output when expanded. Only reasoning in a final message with no tool call renders as a chip (md session).
- **Suggested fix:** Stop including `thinking:` in the tool-group continuation scan; flush a `thinking:` line as its own chip (or as a chip attached to the group) instead of consuming it. Simplest: restrict the group scan to `$ ` and `> ` only, and emit/emit-order `thinking:` lines outside the run in `session_lines`/`drain_events`.

### UI-R2-02 (P3) — New widget modal: Enter in Name/File field does not add; error stays stale
- **Where:** `src/gui_main.rs:2443-2452` — `ui.input(|i| i.key_pressed(egui::Key::Enter))` is read after the singleline `TextEdit`s have already consumed Enter (and surrendered focus); `nw_error` is only cleared when Add succeeds (`:2498-2520`), not on edit (`:2321-2340`, `:2405-2412`).
- **Evidence:** With valid name "Temp widget" and file "README.md" focused in Name, Enter removed the caret (`53a-nw-focus.png` → `53b-nw-enter.png`, no caret) and `widgets.json` was unchanged twice; clicking Add works. Error "a widget with this name already exists…" remained visible after renaming to "Temp widget" (`c-51.png`).
- **Why it's wrong:** DESIGN-SHEET/UI-023 declared Enter-to-add; users press Enter in a form and nothing happens. Stale red error contradicts the edited valid input.
- **Suggested fix:** Use `name_resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))` (or `spec_resp`) / `ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter))` read before the fields; clear `nw_error` when either field changes (`resp.changed()`).

### UI-R2-03 (P3) — Rail body order does not match the toggle list order
- **Where:** `src/gui_main.rs:1703-1731` (`widget_toggle_row` lists built-ins `["filetree","plan","context"]` then customs) vs `:1840-1894` (`rail_scroll` renders all custom widgets first, then built-in filetree/plan/context).
- **Evidence:** `c-rail-top.png`/`36-rail-top.png`: toggles read filetree, plan, context, Notes tail, Git branches…, Slow listing, src; body directly below starts with "Notes tail" (`c-36.png`), and Files/Plan/Context bodies sit at the bottom after custom widgets (`c-44.png`, `c-43rail.png`). A user toggling "filetree" at top finds its body far below and an unrelated "Notes tail" section first.
- **Why it's wrong:** Toggle order is the only visible index for the rail; body order should match it (or toggles should be reordered to match).
- **Suggested fix:** Render bodies in `widget_list` order: iterate ids, match built-ins vs `self.custom` and call the matching body; or build the toggle list custom-first to match `rail_scroll`.

### UI-R2-04 (P3) — Nested inline code inside bold/emphasis renders literal backticks
- **Where:** `src/gui_render.rs:1055+` (`prose_segs`); emphasis scan consumes its span and recursively-failed/absent code handling leaves backticks in the text.
- **Evidence:** `**bold with \`code\` inside**` on the md session renders as "**bold with `code` inside.**" — the span is bold but the backticks are visible and no code chip/font is applied (`c-md-inline2.png` zoom).
- **Why it's wrong:** CommonMark nests code spans inside strong/em; model output uses this routinely. Cosmetic but visibly broken markdown.
- **Suggested fix:** Inside an emphasis span, run a nested `prose_segs`/code-span pass (or make code spans a higher-priority pre-pass that emphasis spans can embed), splitting the span into emphasis + chip runs.

### UI-R2-05 (P3, narrow widths only) — Table columns collapse to per-character width at ~350px column
- **Where:** `src/gui_render.rs:773-860` table column width allocation (proportional to measured content with no minimum).
- **Evidence:** At 938px window with sidebar+rail open (column ~350px), the 4-column table renders col 1–3 at ~28–40px: header/cells wrap per character — "sho/rt", "ano/the/r/cell", "12/34/56/7" — while the long column takes most width (`66-narrow.png`, `c-66-table.png`). At 820px column the same table is clean (`03-md-loaded.png`).
- **Why it's wrong:** 938px is a plausible half-screen width; tables become unreadable rather than scrolling/wrapping sanely.
- **Suggested fix:** Clamp each table column to a minimum (e.g., 48–64px, or longest-unbreakable-word width) and redistribute the remaining width, letting the table wrap/scroll when min widths don't fit; optionally reduce sidebar/rail widths below a breakpoint.

### UI-R2-06 (P3, nit) — Search clear button drops focus from the field
- **Where:** `src/gui_main.rs:595-613` — clear × is a separate `ui.interact`; `TextEdit` response is not refocused.
- **Evidence:** After clicking × to clear "markzzz", the field emptied and list restored, but subsequent typing did nothing until the field was clicked again (`14-search-cleared.png` → `15-search-nomatch.png` first attempt).
- **Why it's wrong:** Standard clear buttons keep the caret in the input so you can type a replacement query.
- **Suggested fix:** Keep the TextEdit `Response` and call `resp.request_focus()` when clear is clicked.

### Nitpicks / observations (not counted as findings)
- Settings modal bottom grows 9px (447→456) when the Detect/Apply message wraps in; top and fields stay fixed (`18` vs `19-detect-done`, probes). DESIGN-SHEET says fixed-height message line.
- Error card detail is duplicated: "chat request failed after 2 attempts: … (stream: streaming chat request failed after 2 attempts: …)" (`64-dead-error`).
- New-widget error text has a raw "error: " prefix and is ellipsized mid-word ("pick anot…").
- `list` widget that exceeds the 2s timeout just shows a blank body (no "timed out" text); cache refresh is every 15s/5s per code.
- Error/status row does not show "Ready." while idle after error (only context); transient messages observed for "Loaded conversation.", "Running… Ns".

## 3. Known limitations confirmed still present (all ≤ P3)
- **(a) Turn summary is live-only:** "1 tool · 10s" visible after the live run (`75-live-done.png`), absent after switching away and back (`77-reloaded.png`). P3 (part of UI-026).
- **(b) 4-space indented code blocks render as prose:** "indented code block line one indented code block line two" as a normal paragraph (`04-md-top.png`, `09`). P3.
- **(c) Inline images render as alt-text links:** `![alt text for diagram](…)` → teal link text "alt text for diagram" (`c-md-inline2.png`). P3 (documented in DESIGN-SHEET as intended? sheet lists `![alt](url)` among inline; behaviour is alt link).
- **(d) Rail file-tree file rows are display-only:** no hover/cursor/click affordance; dirs are clickable (`35-docs-expanded.png`). P3.
- **(e) Narrow width is now tested, not untested:** 938×1014 with sidebar+rail open and modal; see R2-05 + status table entries (header fits, composer aligns, modal fits).

## 4. Top remaining issues (all P3)
1. **UI-R2-01** — reasoning around tool calls never becomes a Thinking chip; hidden collapsed, appears as plain tool-output text expanded (live + reload).
2. **UI-R2-02** — New-widget Enter-to-add is broken (Enter only blurs the field); error text goes stale while editing.
3. **UI-R2-05** — at 938px with sidebar+rail, tables squeeze 3 columns to ~28–40px and wrap per character.
4. **UI-R2-03** — rail body order (custom first, built-ins last) contradicts the pinned toggle order (built-ins first).
5. **UI-R2-04** — inline code nested inside bold renders literal backticks.
6. **UI-R2-06** — search × clears but drops keyboard focus.

Confirmed known-limited (≤P3): turn summary lost on reload; 4-space indented code as prose; inline images as alt-text links; rail file rows display-only.

## 5. Verified-fixed checklist (round-1 highlights re-probed on the 02:10 binary)
- [x] Sidebar click targets over text (New conversation, Activity, session rows, Settings) + hover lightening.
- [x] Real bold/italic/bold-italic faces everywhere (brand, headings, markdown, table headers, Apply, error headline).
- [x] 820px lane intact: long code wrap inside card; HR/table borders 682..1501; composer card 682..1503 docked and in hero; identical in narrow (308..659).
- [x] Tables aligned, wrapped, dynamic row height, alignment markers; row borders within column.
- [x] Follow-to-bottom: wheel-up pill, click/load hides, wheel-down at bottom no pill, rail wheel does not leak.
- [x] Inline constructs (bold/italic/strike/underscore/double-tick/URL/link/image-alt) + adjacency; stacked blockquotes; copy controls always visible and working (`wl-paste` verified).
- [x] Header order chip→sidebar→rail→gear, teal active toggles, gear tooltip; sidebar toggle hides/restores; Ctrl+N hero; Esc gated by focused fields; click-outside closes scrim without click-through.
- [x] Settings: aligned 3-column form, presets (8083 preset reported unreachable harmlessly, 8082 restored), Detect result, Apply message, no vertical jump, single X; New widget: outlined tabs, capitalised labels, inline empty/duplicate errors, scrim.
- [x] Widget rail as root right panel: flush 260px + left hairline + below header, toggle off ring + row hover, custom × same row, long-name ellipsis, Context "0%" visible, "+2 more files" & dir expansion, list widget async/loading/timeout, Context numbers.
- [x] Live run (8082): Running… Ns + stop button, user bubble right-aligned, "▸ Thinking", "▸ Used 1 tool" + `exit 1` badge, "1 tool · 10s" summary, final with fenced code + copy, sidebar title updated, dock context updated; reload keeps Thinking chip/tool group/code; `transcript.json` stores `reasoning_content`.
- [x] Dead server: red header dot + fallback 131,072 ctx, hero, Run → stop/running → classified "Model server unreachable" + Base-URL hint, session title persisted in sidebar/header/transcript.
- [x] Sidebar search framed + filter + × + "No sessions match"; Activity view snippets/monograms/scroll; 24 sessions with footer Settings visible; no-meta row omits sub-line; CJK/emoji/long/multi-line titles.
- [x] C_FAINT AA on all five surfaces (4.65–5.90:1); send/stop glyph 5.45/7.33:1; off-ring visible.
- [x] `--print-config` prints `reasoning_effort` and `max_tokens`; single sidebar hairline; no dead PNG assets.

## 6. Coverage / caveats
- **Narrow width** was tested at 938×1014 (dummy window tile) — not at 1100–1200 separately; `hyprctl dispatch resizewindowpixel` is rejected on this Lua-dispatch build, so the dummy-window split was used. The dummy took the left half on relaunch and minag moved right; coordinates were re-read per screenshot.
- **Not exercised:** streaming "Stopping…" state (run finished before stop was clicked), non-unreachable error classes (max-tokens/empty/turn-limit), IME/selection, touch/keyboard focus for copy, multi-monitor, `--selftest`, cargo tests/builds (prohibited). `render_tool_group` "… N more lines" verified visually; tool-output collapsing beyond 24 lines not re-measured.
- **Transient frames:** "Probing server…" (Detect on fast local server resolved before capture) and "Slow listing" completion without input (timeout kill at 2 s; blank body is expected) were only partially observable.
- **Seeding artifact:** the seeded widget id `notes` for display name "Notes tail" did not match `slug("Notes tail")`; the duplicate-name check compares slugs/ids, so seeding a second "Notes tail" succeeded once (new id `notes-tail`). Through the UI (id=slug(name)) the duplicate error did fire (`c-50`). Not treated as a defect, but the check is id-based, not name-based — worth noting if legacy widgets can have mismatched ids.
- **Screenshots:** `/tmp/opencode/r2/*.png` (168 files; key frames cited above: `01-hero`, `03-md-loaded`, `04/05-md-top`, `07-tools-bottom`, `08-tools-expanded`, `09-wheeldown-bottom`, `11-activity`, `13/15-search-*`, `18-settings`, `19-detect-*`, `23-click-outside`, `25-rail-open`, `31/34-more*`, `35-docs-expanded`, `36-44-rail-*`, `45-50-new-widget*`, `53a/b`, `60-64-dead-*`, `66-narrow`, `67-narrow-modal`, `68-narrow-modal`, `70-77-live-*`, `81-sidebar-restored`; crops `c-*.png`).
- **Cleanup:** all spawned `minag-gui` instances killed; dummy ghostty/sleep closed; no user `~/.minag` touched (isolated `HOME`s only). `docs/UI-AUDIT.md` untouched.

---

## Addendum — post-audit fixes (same day, after this report)

Applied after the audit above; binary rebuilt and re-verified (`cargo test --offline`: 58 passed; screenshots `/tmp/opencode/shots/fix-*.png`):

- **UI-R2-01**: tool-group scan now only consumes `$ ` / `>` rows; `thinking:` lines between/after tool calls render as their own Thinking chips (verified: two chips around "Used 1 tool" in `fix-full.png`).
- **UI-R2-02**: New-widget Enter-to-add uses `lost_focus() + Enter` on the Name/File fields (works; validation error shown inline without `error: ` prefix when File is empty — `fix-nw-open-crop`, `fix-nw-typed-crop`, `fix-nw-after-crop`, `fix-nw-rail2`); editing either field clears the stale error.
- **UI-R2-03**: rail body order now built-ins (Files, Plan, Context) then custom widgets, matching the toggle list (`fix-nw-rail2.png`).
- **UI-R2-04**: emphasis spans split nested `` `code` `` into code chips (`**bold with `code` inside**` → bold + chip; verified `fix-full.png`, unit test `prose_segs_nested_code_in_emphasis`).
- **UI-R2-05**: table columns get a longest-word floor (capped) before proportional distribution; at 938px with sidebar+rail open columns stay word-readable (`fix-narrow.png`).
- **UI-R2-06**: clicking the search clear × refocuses the field (`fix-search-focus-crop.png` — typed "lis" straight after clearing).
- **Narrow header**: crumb title is now ellipsized by measured pixels against the reserved model chip + icons; verified at 938px (`fix-narrow2-hdr.png`) — no collision with the chip.
- **Known limitations addressed**: 4-space/tab indented code blocks render as code cards; rail file rows hover + click copies workspace-relative path to clipboard + status; `list` widget timeout shows `timed out after 2s (command killed)`; duplicate stream/non-stream error cause deduplicated; Settings message row now guaranteed fixed 18px; dead `render_thought_line` removed.
- **Still documented as limited**: turn summary line remains live-only (not in transcript replay); inline images render as alt-text links; narrow widths below ~900px were not re-shot.
