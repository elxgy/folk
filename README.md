# folk

A coding-agent harness for **small local models** (~30–40B parameters) served by
OpenAI-compatible local servers (llama.cpp, Basalt). One agent loop, every
surface: CLI, egui desktop app, ACP, MCP, web UI, daemon.

The core is **std-only Rust** — hand-rolled JSON and HTTP, no serde/reqwest/
tokio, builds offline with zero dependency risk. GUI dependencies (egui/eframe)
sit behind the default-on `gui` feature, so `cargo build --no-default-features`
stays dependency-free.

Everything is tuned for the constraints local inference actually has:

- **KV-cache stability** — the system prompt is never mutated mid-session
  (plan/loop state rides in a harness trailer instead); localhost requests send
  `cache_prompt: true` and parse llama.cpp `timings` for real token accounting.
- **Small context windows** — context length auto-detected from `/props` /
  `/v1/models`; tool outputs are middle-truncated with spill-to-disk pointers;
  `context_prune` summarizes old observations; automatic compaction keeps
  assistant+tool groups atomic.
- **Local-model failure guards** — loop-level retries with backoff on transient
  server errors, SSE idle timeout, repetition-tail abort (content *and*
  tool-call arguments), malformed tool-call JSON repair, doom-loop detection,
  mid-run user steering.
- **Small-model tool ergonomics** — lenient tool-argument repair (fence
  stripping, prose extraction, trailing commas), a fast `repo_map` symbol
  outline so models locate code in one turn, and an optional escalation to a
  bigger advisor model (`ask_oracle`).

## Build

```sh
cargo build --release --offline          # CLI only (no deps)
cargo build --release                    # + desktop app (folk-gui)
cargo test                               # 249 tests
```

## Run

```sh
./target/release/folk --workdir ~/Projects/myproj \
  "Find the largest Markdown file and report its path and size."
./target/release/folk-gui --workdir ~/Projects/myproj
```

Defaults: `http://127.0.0.1:8082/v1`, model `Qwen4-35B-A3B`, `max_tokens=16384`.
State lives in `~/.folk/` (sessions, settings, themes, metrics).

The desktop workspace panel opens to **Overview**, which brings together context
usage, active tasks, and widgets. Use **+ → Build with agent** or type
`/widget` to build a custom view, and choose **Edit with agent** from a widget’s menu
to change it in plain language. Native widgets support
live data, charts, and actions that can add text to the composer.
See the [widget authoring guide](docs/widgets.md).

### Configuration

Precedence: `defaults → ~/.folk/settings.json → FOLK_* env → CLI flags`.

| Env | Purpose |
| --- | --- |
| `FOLK_BASE_URL` / `FOLK_MODEL` / `FOLK_API_KEY` | server, model id, Bearer key |
| `FOLK_WORKDIR` / `FOLK_HOME` | working dir, state directory |
| `FOLK_MAX_TOKENS` / `FOLK_MAX_TURNS` / `FOLK_TEMPERATURE` | generation limits |
| `FOLK_SLOTS` | concurrent server slots (auto-detected from Basalt/llama.cpp when omitted) |
| `FOLK_REASONING_EFFORT` | `none\|low\|high\|xhigh` (omitted by default) |
| `FOLK_COMPACT` / `FOLK_COMPACT_THRESHOLD` | compaction on/off, threshold |
| `FOLK_LOOP_MODE` / `FOLK_LOOP_PASSES` / `FOLK_LOOP_VERIFY_CMD` | multi-pass modes |
| `FOLK_ORACLE_MODE` / `FOLK_ORACLE_MODEL` | advisor escalation |
| `FOLK_SEARCH_PROVIDER` / `FOLK_SEARCH_URL` / `FOLK_SEARCH_API_KEY` | web search backend (also `BRAVE_API_KEY`, `TAVILY_API_KEY`, `EXA_API_KEY`) |
| `FOLK_THEME` / `FOLK_APPEARANCE` | GUI theme, dark/light |

Per-project overrides: a checked-in `folk.json` (`verify_cmd`, `loop_mode`,
`reasoning_effort`) or Settings → Projects in the GUI.

## Tools

Dynamically gated (subagents and depth-limited runs see fewer):

| Tool | Purpose |
| --- | --- |
| `bash` | shell with process-group timeout/cancel, streaming, destructive-command gate |
| `edit_file` | exact/whitespace-tolerant edits with unified diff output |
| `repo_map` | fast symbol outline of the workspace |
| `web_search` | docs/issues/reference search (SearXNG/Brave/Tavily/Exa or zero-config federation) |
| `web_fetch` | fetch a page/JSON as clean Markdown, spill-to-disk on truncation |
| `plan` | persistent step tracker |
| `delegate` | 1–3 parallel subagents, optional git-worktree isolation |
| `widget` | right-panel views: native `ui` layouts, text/list/filetree (GUI) |
| `context_prune` | replace old tool outputs with compact summaries |
| `ask_user` | multiple-choice clarification card (when a UI is wired) |
| `ask_oracle` | read-only escalation to a bigger model via OpenCode CLI |

## Multi-pass modes

`--loop single|auto|critique|parallel` (GUI: composer popover or `/passes`):

- **single** — one direct pass.
- **auto** — static checks on touched languages, fresh-context second look on
  substantial work.
- **critique** — draft, adversarial background critique, clean synthesis.
- **parallel** — independent git-worktree attempts at varied temperatures;
  the best passing patch wins.

Verification is **strictly static** — `cargo check`, `tsc --noEmit`, `go vet`,
`ruff`/`pyright`, Makefile `check` targets, syntax fallbacks. Test suites are
never run automatically.

`/goal <task>` (CLI: `--goal`) runs the unbounded **Goal mode**: acceptance
criteria are frozen upfront (optionally Oracle-drafted), each pass rolls a
fresh context inside an isolated git worktree (`wt-goal`), and a read-only
Implementation Analyst verifies real implementation quality. Progress persists
to `goal.json` — `/goal resume` continues, `/goal apply` lands the patch.

## Surfaces

```sh
folk snapshot checkpoint|list|restore <id>   # non-destructive git snapshots
folk daemon start|status|stop                # background runs
folk mcp                                     # MCP stdio JSON-RPC server
folk acp                                     # ACP stdio agent
folk web --port 8080 --workdir DIR           # localhost web UI
```

Every surface shares the same agent core; transcripts are inspectable JSONL at
`~/.folk/sessions/<id>/transcript.json`, written after every turn and editable
live mid-run.

## Layout

- `src/agent/` — the core, split into focused modules: `config.rs` (`Config`),
  `prompt.rs`, `runner.rs` (agent loop), `chat.rs`, `tool_dispatch.rs`,
  `tools/` (bash, edit, plan, delegate, widget, context_prune, web),
  `loops/` (multi-pass + static checks), `oracle/`, `subagent.rs`,
  `events.rs` (UI hooks), `transcript.rs`, `session.rs`, `models.rs`,
  `attachments.rs`, `repomap.rs`.
- `src/http.rs` / `src/json.rs` — std-only HTTP/1.1 client (cancelable SSE)
  and JSON parser.
- `src/gui/` — egui desktop shell: `app/` (state + update), `chat/`, `sidebar/`,
  `right_panel/`, `settings/`, `modals/`, `theme/`, `ui_kit/`, `tests/`
  (headless layout/interaction regressions).
- `src/main.rs`, `src/acp.rs`, `src/mcp.rs`, `src/web.rs`, `src/daemon.rs`,
  `src/snapshots.rs` — thin surfaces over the same core.

## Install

User-level (no root): `./packaging/install.sh` → `~/.local/bin/{folk,folk-gui}`
+ desktop entry + icons. Remove with `./packaging/uninstall.sh`.

Arch/CachyOS: `cd packaging && makepkg -f && sudo pacman -U folk-*.pkg.tar.zst`.

Design language, themes, and icon system: [`docs/DESIGN-SHEET.md`](docs/DESIGN-SHEET.md).

## License

MIT — see [LICENSE](LICENSE).

