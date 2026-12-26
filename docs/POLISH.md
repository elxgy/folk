# GUI polish (done)

> **Historical document.** The app has moved on since this milestone (T3-style UI pass, Qwen-first defaults, threaded widgets, markdown/table rewrite, modal scrim, etc.). For the current contract see `docs/DESIGN-SHEET.md`, `docs/UI-AUDIT.md` and `docs/T3-REFERENCE.md`; the source is authoritative.


Scope (from user): multiline input, auto-scrolling transcript, settings
panel, streaming responses, proper focus/keyboard model.

## What changed

- **Streaming** (`src/http.rs`, `src/agent.rs`): `Client::post_stream` reads
  chunked or content-length SSE incrementally, splitting events on blank
  lines and invoking a callback per `data:` payload. `chat_stream`
  accumulates `content` and `tool_calls` deltas (by `index`), emits
  `AgentEvent::Delta` per content fragment, and falls back to a
  non-streaming request if streaming fails. `Config.stream` defaults true.
- **Multiline input** (`src/gui_main.rs`): Enter inserts a newline;
  Ctrl+Enter / Cmd+Enter submits; Tab inserts two spaces; Backspace pops.
  Input is `track_focus`-ed and auto-focused once on open.
- **Auto-scroll**: transcript div is `.id("transcript").track_scroll(&scroll)`;
  every polled event calls `scroll_to_bottom()`. Streaming partial text
  renders under a `--- streaming ---` marker and clears on Final/ToolCall.
- **Settings panel**: `⚙ Settings` toggle in the header; fields for model,
  base URL, max turns, temperature (single-line editors), plus an Apply
  button. Apply goes through the poll task and updates `cfg`; the next
  submission uses the new settings.

## E2E evidence (real server, no mocks)

- `minag-gui --selftest` on `~/Projects/F-15C` — correct answer
  (`source-register.md`, 263,658 bytes), exit 0.
- `minag` CLI on F-15C — top-level directories listed, exit 0.
- Polished `minag-gui` window launched, stayed alive, killed cleanly.
- Server confirmed streaming SSE (`curl` probe: `data:` chunks with
  `delta.content` / `reasoning_content`).

## Known limits

- Input is still cursor-at-end (no caret positioning/selection).
- Settings panel has no persistence (applies to the running session only).
- Streaming `reasoning_content` is ignored (not displayed).
