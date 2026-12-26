# Local-model extras (done)

> **Historical document.** The app has moved on since this milestone (T3-style UI pass, Qwen-first defaults, threaded widgets, markdown/table rewrite, modal scrim, etc.). For the current contract see `docs/DESIGN-SHEET.md`, `docs/UI-AUDIT.md` and `docs/T3-REFERENCE.md`; the source is authoritative.


Scope: make minag better for local models beyond the minimal bash-only
design, while keeping the one-tool, one-loop architecture.

## What changed

- **Live reasoning display** (`src/agent.rs`, `src/gui_main.rs`):
  `delta.reasoning_content` and non-streaming `message.reasoning_content`
  are surfaced as `AgentEvent::Reasoning`. The GUI accumulates it and shows
  it in muted text under the transcript, cleared on each ToolCall/Final.
  The CLI ignores it.
- **Server presets** (`src/gui_main.rs`): the settings panel now has
  one-click preset buttons — `Qwen4-35B · 8082` and `Muse Glimmer · 8083` —
  which set base URL + model, sync the field editors, persist, and update
  the status line.
- **Settings persistence**: effective settings are written to
  `~/.minag/settings.json` (base_url, model, max_turns, temperature) and
  loaded on start; precedence is defaults → file → env → CLI flags.
  `--print-config` prints the effective config for verification.

## E2E evidence (real server, no mocks)

- Persistence: seeded `~/.minag/settings.json` with `max_turns=99`,
  `temperature=0.7` → `--print-config` reported them; a `--model`
  override won and rewrote the file.
- `minag-gui --selftest` on `~/Projects/F-15C` against 8083 — correct
  answer (largest file under `f15c-docs/evidence/`), exit 0.
- Polished window launched, stayed alive, killed cleanly.

## Known limits

- Presets only cover the two local servers; adding a preset means editing
  the `PRESETS` const.
- Reasoning is shown only while streaming; it is not stored in the
  transcript.

## Chat UX beyond parity — Claude/GPT class (2026-12-23)

FreeHand parity was the floor; this pass targets the structural patterns of Claude and ChatGPT
desktop chat, cross-checked against open-source T3 Code (MIT, pingdotgg/t3code):
`apps/web/src/components/chat/useTimelineFollow.ts` (follow-unless-user-scrolls + jump control),
`copySnapshot.ts` (copy as clean markdown, not internal markers), `TimelineWorkGroupRows.tsx`
("Thought" chip for reasoning).

Shipped in `src/gui_main.rs`:
- User messages: right-aligned bubble, `--raised` fill, radius 14, 85% column cap (ChatGPT bubble
  geometry), ghost `copy` under it.
- Reasoning: collapsed `▸ Thinking` chip (default closed), expands to muted block with hair bar.
  FreeHand hides reasoning entirely; T3 Code labels it "Thought"; ours persists it (GUI-depth goal).
- Assistant finish bodies: ghost `copy` of the clean markdown source.
- Jump-to-bottom: floating 28px circle above the dock; `stick_to_bottom` releases on wheel-up,
  the button restores follow. `MINAG_UI_DEMO_NOSCROLL=1` forces released state for captures.
- Welcome: three suggestion chips prefill the composer.
- Task lists: `- [ ]` / `- [x]` render ☐/☑ glyphs instead of bullets.

Deliberately not copied (documented so they don't look like oversights):
- Text selection inside messages (egui labels are not selectable; per-message copy covers the need).
- Avatars / model badges (Claude and ChatGPT both ship without them).
- Regenerate/edit-on-resend (needs agent-loop history surgery; revisit with session history browser).
- Serif prose option (Claude's serif is a brand choice; Noto Sans keeps us neutral).

## Persistent plan, basalt subagents, widget rail (2026-12-23)

- `plan` tool: persistent todo for the task, stored at `<session>/plan.json`. Context-bloat guard:
  the model only ever sees one compact injected line (`[x] goal · [~] goal …`, ≤12 steps, goals
  truncated to 60 chars); the full plan lives on disk and in the UI rail. Refreshed into the system
  message every turn.
- `delegate` tool: role-based subagents on the same basalt server. Roles load from
  `~/.minag/agents.json` (`{"roles":[{"name","purpose"}]}`), structure-only, mirroring the user's Pi
  agent set (scout/researcher/reviewer/planner/worker/oracle); built-in fallback when absent. Each
  subagent is a fresh `run_agent_with_cancel` loop with its own session subdir; depth capped at 1;
  its final reply returns as the tool result. Renders as a normal step box (`delegate: role: task`).
- Widget rail (right, 240px): customizable via the `panels` header toggle and per-widget chips —
  `filetree` (bounded walk of the workdir, dirs first, hidden/target/node_modules skipped, 40-entry
  cap), `plan` (live statuses from plan.json), `context` (tokens vs window bar, red past 85%).
  Persisted in `~/.minag/settings.json` under `widgets`. UI-only: never touches agent context.
  Rail content scrolls; transcript column centers in the space left of the rail.

## Conversation verification + file-tree rework (2026-12-23, round 2)

- Drove real multi-turn conversations via `--script` (queued user turns) against basalt and
  captured each settled state on the live Wayland desktop: plan turn, bash+code turn,
  delegate turn, failed-command turn, thinking chip, streaming stop glyph.
- File tree rebuilt: was level-order (children after all siblings) which read as a flat
  soup of repeated names. Now depth-first: root row, `▸` dirs bold C_SOFT, files muted,
  10 per kind per level with `+N more dirs/files` hints, depth cap 3, global cap 120,
  and width-aware `…` truncation measured after indent/glyph so nothing clips mid-glyph.
- Step titles (bash cmd / delegate task) truncate to column width; previously long
  delegate tasks overflowed into the widget rail.
