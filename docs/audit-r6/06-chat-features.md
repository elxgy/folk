# UI-R6 · Chat features, interaction elements & timeline UX — minag vs T3 Code

Scope: chat FEATURES / interaction / timeline state (markdown styling is a separate doc). Sources: `minag/src/gui_main.rs`, `gui_render.rs`, `src/agent/mod.rs`; T3 `apps/web/src/components/chat/*`. Screenshots in `shots/`, marked-up copies in `annotated/`.
Caveats: (a) the running binary drifts from source (`t3-reference-rendered.png` shows composer hint "Ask anything, or describe a task" and a "Loaded conversation." status line that exist nowhere in `src/` — that image is a minag capture of a loaded thread, not T3; T3 references below come from source). (b) All minag line refs are current source.

## Annotated screenshots (callouts → findings F#)

**annotated/live-streaming.png** — ① completed answer rendered ABOVE the still-streaming "Thinking" tail (chronology inverted; F1) ② running state lives only in composer footer "Running… 51s" (F3) ③ empty right lane: no actions/timestamp on the streaming answer (F5) ④ no bottom clearance: content butts against composer, no spacer/fade (F9) ⑤ reasoning tail hard-cut at 420 chars + block caret, not collapsible (F4).

**annotated/live-final.png** — ① floating always-visible "Copy" under answer instead of a hover action row w/ timestamp (F5) ② no hover message actions / meta on the final answer (F5) ③ context usage ("887 / 262,144") only in right rail, nothing in-thread (F12) ④ zero-tool run leaves no end-of-turn summary/status line (F11).

**annotated/chat-rich.png** — ① "Thought" chips: collapsed = zero info, no preview, no streaming state (F4) ② "Used 1 tool" group row: no per-tool labels, no failure badge, raw truncated output (F6) ③ only affordance is the floating Copy; no per-message actions/timestamps (F5) ④ context chip shows "—" after session load (tokens reset, F12) ⑤ task list = plain prose checkboxes, no dedicated element/count (F4 note) ⑥ nothing after the answer: no end-of-turn line (F11).

**annotated/live-running.png** — ① ~800px of blank canvas: no working indicator, activity rows, or status line inside the transcript (F3) ② "Running… 18s" + teal stop only in composer footer; no Esc hint (F15) ③ user bubble carries no timestamp/meta/actions (F5).

**annotated/offline-error.png** — ① error card has NO Retry / Open-Settings action; failed prompt is stranded (F2) ② raw connect string dumped, no copy/details toggle (F2) ③ composer + status unchanged on error; no re-send affordance (F2).

## Findings (severity · minag · T3 · design)

**F1 P0 · streaming ordering bug.** minag renders `partial` (live markdown) first, then the live "Thinking" block below it (`gui_main.rs:2838-2840`, `2842-2878`); reasoning is only flushed into `lines` at ToolCall/Final (`gui_main.rs:568-576`, `584-590`), so within a turn the answer (later in time) draws above reasoning (earlier in time) — see live-streaming ①. T3 keeps reasoning as timeline work entries in arrival order, rendered above the assistant text that follows (`TimelineWorkEntryRow.tsx:451-460`; `TimelineWorkGroupRows.tsx:713-780`). Design: minimal fix — in `drain_events`, on the first `Delta` while `reasoning` is non-empty, flush reasoning into `lines` as a collapsed Thought entry before clearing `partial` start; full fix — replace `(lines, partial, reasoning)` triple with one `Vec<TlItem>` model (You/Thought/Tools/Final/Error/Live) so ordering is arrival-true. State: none (minimal) or item enum (full). Edge: multiple reasoning segments per turn, subagent reasoning (`agent/mod.rs:298-299`), stop mid-reasoning. GUI-only.

**F2 P0 · error cards lack retry/actions.** minag `render_error` (`gui_render.rs:607-656`) shows headline + hint only; offline-error ①② shows a raw `connect 127.0.0.1:8082…` string, no Retry, no way to re-send the stranded user prompt (pushed to `lines` before the failure, `gui_main.rs:653`). T3 ships retry affordances everywhere (`ChatComposer.tsx:1046-1049`, `ChatMarkdownMedia.tsx:372`, action-bearing status lines `ThreadStatusLine.tsx:24-27`). Design: add an action row inside the error card: [Retry] re-runs `run_task` with the last user text (store `last_prompt: String` in `run_task`, `gui_main.rs:643`), [Open Settings] sets `show_settings = true`; add `copy_button` on the raw message line. Edge: disable Retry while `running`; clear `last_prompt` on success/new thread. GUI-only.

**F3 P1 · running state invisible in transcript.** minag shows running only as composer-footer "Running… {secs}s" (`gui_main.rs:2584`) + a transient 6s status dock (`gui_main.rs:2589-2596`); live-running ① is blank canvas between bubble and composer. T3 pins an end-of-timeline status line family (icon + label + inline action): `ThreadStatusLine.tsx:10-32`, `ThreadNow.tsx:44-48`. Design: while `self.running`, render a last-timeline line: spinner/pen icon + "Working… {run_started.elapsed().as_secs()}s" + latest activity label (last flushed Thought/tool row); `request_repaint_after(1s)` while running. GUI-only.

**F4 P1 · Thought vs Thinking presentation.** minag live row = fixed 24px "Thinking" + 420-char tail + "▌", not collapsible (`gui_main.rs:2842-2878`); persisted chip is label-only "Thought" collapsed (`gui_render.rs:183-241`, label at 210); flush truncates reasoning to 1000 chars (`gui_main.rs:570-571`, `586-587`). T3: `inProgress → "Thinking"`, done → `"Thought"` (`TimelineWorkEntryRow.tsx:451-460`), collapsed rows show a preview markdown slice of the thought (`TimelineWorkGroupRows.tsx:713-724`, `756-780`), omitted text flagged `textOmitted` (`TimelineWorkEntryRow.tsx:688`). Design: one `render_reasoning(text, streaming, open)` for both states; collapsed = chevron + label + single-line ellipsized preview (~100 chars); streaming = tail + caret + clickable collapse; stop truncating (persist full, append "…" marker). Note: task-list rows (`chat-rich` ⑤) are prose checkboxes — give them a dedicated render branch with count later. GUI-only.

**F5 P1 · message-level actions + timestamps.** minag: user bubble is plain prose-right (`gui_render.rs:50-69`); final answer gets one always-visible right-aligned floating Copy (`gui_render.rs:302-318`); no timestamps anywhere in the transcript. T3: user row meta line = day-aware timestamp with hover tooltip + copy + revert buttons (`TimelineUserMessageRow.tsx:1087-1140`); assistant copy is hover-gated and hidden while streaming (`MessagesTimeline.logic.ts:812-824`). Design: hover-revealed right-aligned action row under each message block: relative time (tooltip = absolute, reuse `rel_time` `gui_util.rs:768`), copy icon (reuse `copy_button` `gui_render.rs:320-404`), and on user bubbles "Edit & resend" (copy text into `input`). State: per-line index hover; stamp each pushed line with `Instant`/`SystemTime` at push (GUI-side; no agent change). Edge: hide copy during streaming of that message; actions must not shift layout (overlay via `ui.allocate_at_least` + painter).

**F6 P1 · tool run grouping & expanded output.** minag: quiet "Used N tools" row (`gui_render.rs:72-116`); failure inferred only by scanning output for `exit N` (`gui_render.rs:~79-90`); expanded view = raw `$ cmd` + output truncated to 2000 chars (`gui_main.rs:581-583`). T3: per-entry icon + human label rows, failure indicator/destructive tone (`TimelineWorkEntryRow.tsx:688-700`), expandable inspector with full detail (`:680-700`). Design: keep the group row; when expanded render per-tool sub-rows: status dot (ok red/green), tool name + one-line command summary, output in a mono scrollable block with "show all" (raise cap, scroll instead of truncate). Needs `AgentEvent::ToolResult { ok: bool }` (`agent/mod.rs:147`) — **core change**; GUI falls back to output sniffing meanwhile.

**F7 P1 · cancellation ("Stopped.") presentation.** minag: cancel sets transient status "Stopped." for 6s (`gui_main.rs:627-635`); no transcript marker; and `partial` keeps rendering as live markdown after Done regardless of `running` (`gui_main.rs:2838-2840`), so a stopped stream is indistinguishable from a streaming one. T3: interrupted runs settle into end-of-timeline status lines (`ThreadNow.tsx`). Design: on Done with cancel flag: flush `partial` into `lines` as the final (or append a faint "— stopped —" divider), keep a persistent end-of-timeline line "Stopped. · Retry" (links F2 retry). GUI-only (reuses `Done` + cancel atomic).

**F8 P2 · scroll-to-end pill.** minag: 28px icon-only circle (`gui_main.rs:2894-2927`). T3: labeled glass pill "Scroll to end · {summary}" positioned above composer clearance (`TimelineOverlays.tsx:27-56`; `ChatView.tsx:4418-4423`). Design: pill = chevron + "Scroll to end" + count of messages that arrived while `follow == false` (new state `missed: usize`, incremented in `drain_events` when not following, reset on click). GUI-only.

**F9 P2 · top fade + bottom spacer/clearance.** minag: none — transcript frame margins only (`gui_main.rs:2740-2748`), content runs under the top edge and butts the composer (live-streaming ④). T3: `topbar-scroll-fade` gradient (`MessagesTimeline.tsx:1949`, `ChatView.tsx:4411`) + `scrollToEndClearance` reserve (`ChatView.tsx:1010`, `4420`). Design: painter gradient rect (`C_BG`→transparent, ~24px) across transcript top; bottom spacer = composer height + status-line height so the last message never sits under the composer card. GUI-only.

**F10 P2 · follow / jump-to-bottom behavior.** minag: follow releases only on wheel-up with pointer over transcript (`gui_main.rs:2759-2763`), re-arms on pill click (`2920-2926`) and on Final (`607-608`); `open_session` hard-resets `follow = true` (`gui_main.rs:2248`), losing reading position per thread. T3: follow state machine with per-visit memory and navigation release (`useTimelineFollow.ts:60-100`, `timelineViewport.ts`). Design: also release on pointer-drag scrolling and on sidebar row click; remember follow per session dir (`HashMap<PathBuf, bool>`) and restore in `open_session`. GUI-only.

**F11 P1 · turn header/summary/status lines.** minag: "@turn N tools · Xs" summary only when tools ran (`gui_main.rs:592-603`; `gui_render.rs:588-599`); zero-tool runs leave no end-of-turn marker (live-final ④). T3: every run ends in a status-line-family line (`ThreadNow.tsx:44-48`). Design: always push a summary line on Final: "Done · N tools · Xs · ~Y tok" (micro/faint) using existing `Turn`/`Final` fields (`agent/mod.rs:145`, `148`). GUI-only.

**F12 P1 · context usage display.** minag: header chip + right-rail bar (`gui_main.rs:2320-2330`, `2501-2511`), but `ctx_tokens` resets to 0 on `open_session` (`gui_main.rs:2253`) → "—" after reload (chat-rich ④); nothing in-thread. T3: usage lives with the thread footer/status area. Design: persist last `context_tokens` in session meta (agent session write) or recompute with `agent::estimate_tokens` on load (`agent/mod.rs:334` usage); add a micro in-thread line at transcript end after load. **Small agent change** for persistence; GUI-only if recomputing.

**F13 P2 · long user message folding.** minag: `render_you` draws full text unbounded (`gui_render.rs:50-69`). T3: tall/long prompts fold behind a header toggle, expanded body capped `max-h-96` with scroll (`TimelineUserMessageRow.tsx:480-529`, `1496-1507` + `useTallEnoughToFold`). Design: >14 lines or >900 chars → clamp to ~14 lines + "Show more"/"Show less" toggle in the bubble footer (state: `HashSet<usize>` folded, like `open_thoughts`). GUI-only.

**F14 P2 · empty thread state.** minag already has a draft hero (logo + project heading + composer, `gui_main.rs:2777-2805`) matching T3's draft-hero behavior (`ChatView.tsx:4413 hideEmptyPlaceholder={isDraftHeroState…}`); gap is only suggestion content: no example prompts. Design: 3-4 clickable suggestion chips under the hero composer that fill `input`. GUI-only.

**F15 P2 · chat keyboard shortcuts (Esc stop).** minag: Esc only closes overlays/clears search (`gui_main.rs:7146-7161`); stopping requires clicking the teal circle (`gui_main.rs:2705-2715`). Enter-sends / Shift+Enter-newline already correct (`gui_main.rs:2719-2735`). T3: stop button shows its keybinding label and Escape is wired (`ChatComposer.tsx:5025-5036`, `3331`). Design: when `running` and no modal open, Esc → `cancel.store(true)`; add "(Esc)" to the stop button hover tip. GUI-only.

**F16 P2 · queued/steer messages (not feasible today).** minag: `run_task` early-returns while running (`gui_main.rs:641-643`) — typed text just sits in the composer. T3 has send-and-next/queue shortcuts (`ChatComposer.tsx:3113-3120`). Requires an agent-loop queue consumed between turns (`agent/mod.rs` run loop) — **core change, L**; note only, defer.

## Roadmap

| Pri | Item | Size | Deps |
|---|---|---|---|
| P0 | F1 streaming ordering (flush reasoning before first Delta) | M | GUI-only (full model = M+) |
| P0 | F2 error card Retry / Open Settings / copy raw | S | GUI-only (`last_prompt`) |
| P1 | F3 running status line in timeline + 1s repaint | S | GUI-only |
| P1 | F7 stop: flush partial + persistent "Stopped." line | S | GUI-only |
| P1 | F11 always-on end-of-turn summary line | S | GUI-only |
| P1 | F4 unified Thought/Thinking renderer + previews, no 1k truncation | M | GUI-only |
| P1 | F5 hover action rows + timestamps + edit-resend | M | GUI-only (line stamping) |
| P1 | F6 per-tool rows + failure badge + scrollable output | M | **agent**: `ToolResult{ok}` |
| P1 | F12 context tokens survive reload | M | **agent** session meta (or GUI recompute) |
| P2 | F8 labeled pill + missed count | S | GUI-only |
| P2 | F9 top fade + bottom clearance spacer | S | GUI-only |
| P2 | F10 follow memory per thread + drag release | S | GUI-only |
| P2 | F13 long user bubble folding | S | GUI-only |
| P2 | F14 hero suggestion chips | S | GUI-only |
| P2 | F15 Esc-to-stop + stop tip | S | GUI-only |
| P2 | F16 queue/steer while running | L | **agent** run-loop queue |

Order: F1+F2 (P0) → F3/F7/F11 (cheap timeline-state wins) → F4/F5 → F6/F12 (agent-touching) → P2 batch.