# Phase 1 — Rust CLI + agent loop (done)

Decisions (from user, 2025-12-23):
- Milestone: Phase 1 headless CLI first; GPUI desktop in Phase 2.
- Backend: Basalt OpenAI-compatible `/v1` (8082 Qwen4-35B / 8083 Muse Glimmer).
- Extra over FreeHand's minimal design: context/compaction only.
- Test model: already-running Muse Glimmer llama-server on 8083.

## What was built (`~/ssd2/test/minag/`)

- `src/main.rs` — CLI flags, env overrides, interactive stdin mode, `--resume`.
- `src/agent.rs` — agent loop, bash tool, session persistence, compaction.
- `src/http.rs` — std-only HTTP/1.1 client (no TLS in Phase 1; local only).
- `src/json.rs` — minimal JSON parser/serializer (no serde dependency).

FreeHand's `prompt.md` was ported nearly verbatim as the system prompt.

## E2E evidence (real server, no mocks)

1. Normal task (default 262k window): found `f15c-docs/research/phase-0/search-log.md`,
   387,390 bytes, heading `# Phase 0 public-source search log` — 5 turns, ~12s.
2. Forced compaction (`--context-window 3000 --compact-threshold 1200 --compact-keep 400`):
   summary produced, duplicate-system and orphaned-tool-call bugs fixed,
   task completed in 10 turns with correct answer (source-register.md, 263,658 bytes).

## Known limits

- HTTP only (`http://`); HTTPS providers need a later crate or `curl` backend.
- No streaming; requests are non-streaming.
- Compaction under tiny windows can make the model re-verify — expected,
  since tool results are summarized away. Default 262k window avoids this.
