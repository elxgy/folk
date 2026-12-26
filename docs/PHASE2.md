# Phase 2 — desktop app (done; gpui-ce → egui/eframe 0.38)

> **Historical document.** The app has moved on since this milestone (T3-style UI pass, Qwen-first defaults, threaded widgets, markdown/table rewrite, modal scrim, etc.). For the current contract see `docs/DESIGN-SHEET.md`, `docs/UI-AUDIT.md` and `docs/T3-REFERENCE.md`; the source is authoritative.


Decisions (from user, 2025-12-23): proceed to the desktop app
autonomously after Phase 1; run tests myself; keep working until clean.

## What was built

- `src/gui_main.rs` (+ `gui_util.rs`, `gui_render.rs`) — `minag-gui` binary,
  originally gpui-ce 0.2.2, migrated to egui/eframe 0.38 (see PARITY.md).
  Window with:
  - task input (focusable div, `on_key_down`: chars, Backspace, Enter submits),
  - live transcript view (bash commands, truncated tool output, final answer),
  - status/meter line (turn, context estimate, in/out tokens, elapsed),
  - config line (base URL, model, workdir, session).
- `src/lib.rs` — shared `agent`, `http`, `json` modules; `minag` (CLI) and
  `minag-gui` both use the same agent loop.
- `agent::run_agent` now emits `AgentEvent`s (Turn, ToolCall, ToolResult,
  Final, Compaction, Error); the GUI runs the agent on a background thread
  and drains events via a 100 ms poll task. CLI behavior unchanged.
- `minag-gui --selftest` runs the same event path headlessly for E2E tests.

## E2E evidence (real server, no mocks)

1. `minag-gui --selftest --workdir ~/Projects/F-15C` — correct answer:
   `f15c-docs/evidence/source-register.md`, 263,658 bytes (3 turns, exit 0).
2. `minag-gui` window launched on ws 6, stayed alive without crashing;
   killed cleanly. (No screenshot available to the agent in this harness.)

## Known limits

- Input is a single-line text field (no multiline editing, no IME).
- Transcript area does not auto-scroll; use the window's scroll.
- No settings UI — config comes from flags/env, same as the CLI.
