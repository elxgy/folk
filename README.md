<p align="center">
  <img src="assets/folk-icon.svg" width="72" height="72" alt="folk logo">
</p>

<h1 align="center">folk</h1>

<p align="center">
  <strong>A local-first coding agent and native desktop workspace tuned for small open-weight models.</strong>
</p>

<p align="center">
  <a href="#the-idea">The idea</a> ·
  <a href="#desktop-workspace">Desktop workspace</a> ·
  <a href="#autonomous-goal-mode">Goal mode</a> ·
  <a href="#tools">Tools</a> ·
  <a href="#build--run">Build &amp; run</a> ·
  <a href="#credits">Credits</a>
</p>

<p align="center">
  <img src="assets/demo.webp" width="960" alt="folk desktop walkthrough: Qwen4-35B-A3B running locally in /goal mode inside an isolated wt-goal worktree, catching a streaming EOF bug via the Implementation Analyst, rolling a fresh Pass 2 context to fix it, and presenting the verified report alongside the context breakdown.">
  <br>
  <sub><code>Qwen4-35B-A3B</code> running locally on Basalt (4 slots): <code>/goal</code> freezes criteria in an isolated <code>wt-goal</code> worktree, catches an EOF bug via the Implementation Analyst after <code>cargo check</code> passes, rolls a fresh Pass 2 context, and verifies every criterion with <code>file:line</code> proof.</sub>
</p>

---

## The idea

Frontier agent harnesses have shown that when a massive cloud model can reason and self-correct reliably, heavyweight prompts and rigid toolchains become a cage. **Running a 30–40B open-weight model locally on your own GPU is a different reality.**

Local inference runs into hard physical constraints that hosted APIs hide:

- **KV-cache eviction is expensive.** Mutating the system prompt mid-session invalidates gigabytes of KV cache and turns every turn into a multi-second prefill stall. Folk keeps `messages[0]` byte-identical for the entire session, rides dynamic state (plan, loop notes) in a trailing harness note, sends `cache_prompt: true`, and pins parallel subagents onto separate Basalt / llama.cpp slots (`slot 0` stays dedicated to the parent thread).
- **Context windows degrade fast under noise.** Dumping 40 KB of build output or raw source files wrecks small-model attention. Folk auto-detects the real context window and slot count from `/props` and `/v1/models`, redirects un-piped whole-file `bash` reads (`>= 300` lines) to targeted `repo_map` slices with an inline symbol outline, middle-truncates noisy tool output with spill-to-disk pointers, enforces adaptive context pressure bands (smart semantic pruning + archiving under `<session_dir>/outputs/`, 8-section structured checkpoint compaction, dynamic `max_tokens` fit, and automatic HTTP 400/413/422 overflow recovery), and gives the model explicit `context_prune` with stable observation IDs (`obs-<call_id>`).
- **Local failure modes are mechanical.** Repetition tails, trailing-comma JSON tool calls, mid-stream stalls, invalid mixed tool batches, and single-pass blind spots happen constantly at 30–40B scale. Folk absorbs them cleanly at the harness layer — repetition-tail abort (on both prose and tool arguments), lenient JSON repair, atomic pre-validated tool batches, stale-edit revision checks, doom-loop guards, bounded process RAM via Linux systemd user scopes, static-check multi-pass verification, and optional read-only escalation (`ask_oracle`, with canonical-path secret/credential filtering) when truly stuck.
- **Long tasks suffer from context rot.** Instead of letting one giant 80-turn session drift, `/goal` freezes acceptance criteria upfront, rolls fresh contexts inside an isolated git worktree (`wt-goal`), and verifies *actual implementation quality* before stopping.
- **Zero dependency bloat.** The entire agent core (`src/agent/`, hand-rolled HTTP/1.1 + cancelable SSE, hand-rolled JSON) is **std-only Rust** — zero serde/reqwest/tokio, builds offline in seconds, and powers every surface: CLI, native GPUI desktop app (`folk-gui`), daemon, localhost web UI, MCP, and ACP.

| Concern | Typical cloud harness | folk (local-first) |
| --- | --- | --- |
| **Prompt & KV cache** | Rewrites system prompt with dynamic reminders | Immutable `messages[0]` + `cache_prompt: true` + explicit slot pinning (`slot 0` parent, worker slots for subagents) |
| **Context & memory** | Blind truncation or opaque compaction | Adaptive pressure bands, fail-open `bash` large-read guard with inline outline, spill-to-disk archiving, stable-ID `context_prune`, 8-section checkpoint compaction, automatic HTTP overflow recovery |
| **Failure & safety** | Assumes frontier tool accuracy | Atomic tool-batch pre-validation, lenient tool-JSON repair, repetition-tail abort, session write leases & backup recovery, cgroup memory caps, `ask_oracle` secret denylist |
| **Autonomous work** | Fixed turn cap in one degrading thread | Unbounded `/goal` loop rolling fresh contexts in isolated `wt-goal` until a read-only Implementation Analyst verifies `file:line` proof |
| **Footprint** | Node/Electron runtime + heavy dependency tree | Std-only Rust core + native GPUI `0.3.0` desktop shell, compiles offline with zero idle CPU spin |

---

## Desktop workspace

`folk-gui` is a native, borderless GPUI `0.3.0` desktop workspace with four dual-mode dark/light themes (`Storm Slate`, `Elbe Nocturne`, `Dresden Lantern`, `Obsidian`) plus JSON custom themes in `~/.folk/themes/`.

- **Overview and context** — The sidebar shows used, reserved and available tokens. A tilde marks estimates. Hover over Context for the last server prompt count when available and the automatic compaction threshold. Category totals and reclaimable tokens are estimates. **Prune** shortens tool results, while **Compact** replaces older history with a checkpoint. Tasks, subagents and widgets share the overview, with **Files** and **Changes** one click away.
- **Integrated PTY terminal drawer:** Toggle a per-thread bottom shell anytime via `Ctrl+J` (or the header toggle), with `vt100` emulation, theme-matched ANSI colors, scrollback jump pill, clear/restart controls, and resizable height.
- **Detachable native widgets:** Build live GPU-rendered telemetry gauges, sparklines, charts, or SVG cards via `/widget` or **+ › Build with agent**, then detach any card into a draggable, resizable floating block that stays visible even when the right sidebar is collapsed.
- **In-app attachment picker:** Press **+** in the composer to search workspace files or browse folders with quick-jump places, a hidden-file toggle, and multi-select badges (plus clipboard image paste and drag-and-drop for images & PDFs).

<p align="center">
  <img src="assets/workspace-light.png" width="960" alt="folk in Cloudbreak Light showing an everyday coding thread with parallel subagents, a clean Markdown verification table, and the flat borderless Context breakdown with Used, Reserved, Available, measured status, Reclaimable tokens, and Prune/Compact actions.">
  <br>
  <sub><b>Overview &amp; Cloudbreak Light:</b> Context usage (<code>Used / Reserved / Available</code>, 4-part breakdown, reclaimable estimate, and one-click <b>Prune</b> / <b>Compact</b>), Basalt slot &amp; KV hit telemetry, active tasks, and parallel subagents.</sub>
</p>

<p align="center">
  <img src="assets/terminal-drawer.png" width="960" alt="folk in Storm Slate Dark showing the integrated bottom PTY terminal drawer running cargo test and git status alongside a verified /goal report and live Context sidebar.">
  <br>
  <sub><b>Integrated PTY terminal drawer (<code>Ctrl+J</code>):</b> per-thread interactive shell with theme-matched ANSI colors, quick restart/clear controls, and resizable drawer height right beneath the composer.</sub>
</p>

<p align="center">
  <img src="assets/floating-widgets.png" width="960" alt="folk in Storm Slate Dark showing a detached floating Local inference GPU widget with a 240-degree VRAM arc gauge, Basalt slot badge, memory split bar, and tok/s sparkline alongside a docked Workspace checks card.">
  <br>
  <sub><b>Native GPU &amp; detachable floating widgets:</b> ask Folk via <code>/widget</code> to build live telemetry gauges, charts, or status cards, then detach any block to drag, resize, or shade it anywhere over the workspace. See <a href="docs/widgets.md">docs/widgets.md</a>.</sub>
</p>

Visual design tokens, themes, and icon specs live in [`docs/DESIGN-SHEET.md`](docs/DESIGN-SHEET.md).

---

## Autonomous Goal Mode

`/goal` is designed for larger tasks you want verified end-to-end without babysitting or context rot:

1. **Isolated worktree (`wt-goal`)** — Runs in `<session_dir>/wt-goal` (snapshotting any pre-existing dirty files into its detached base commit). Your real working tree stays untouched until you inspect **Changes › Worktrees** and apply (which saves a safety checkpoint first so `/undo` can always revert).
2. **Frozen acceptance criteria** — Phase 0 writes concrete criteria (`C1..Cn`) and milestones into `goal.json` + `plan.json` before coding starts, preventing goalpost shifting.
3. **Real implementation analysis, not just static checks** — Static checks (`cargo check`, `tsc`, `--check`) act only as the fast-fail floor. A fresh, read-only, tool-using **Implementation Analyst** inspects real files, callers, edge cases, and tests, grading every criterion `PASS` / `FAIL` with cited `file:line` or command evidence (rubber-stamped `PASS` without reading the exact changed file is automatically rejected).
4. **No arbitrary pass or time caps** — Rolls fresh builder contexts (up to 100 turns per pass by default) until verified, interrupted (`Esc`), or paused on a genuine 3× zero-delta deadlock.
5. **Strategic Oracle checkpoints** — When Oracle is enabled (and `--no-oracle` isn't passed), Folk consults Oracle at three high-leverage moments: drafting the Phase 0 criteria, diagnosing a 2-pass stall, and running an independent read-only final audit before declaring **Goal Achieved**.

```sh
# In folk-gui composer (or Ctrl+K › Start autonomous goal…)
/goal Refactor session persistence to atomic writes --check "cargo test --offline"
/goal resume     # continue a paused or blocked goal from goal.json
/goal apply      # checkpoint + apply wt-goal cleanly to your repo
/goal status     # inspect verified criteria count

# From the CLI
folk --goal --workdir ~/Projects/myproj "Add token-bucket rate limiter with burst tests"
```

Completed goals leave Overview automatically while their reports remain in the thread; review pending edits in **Changes › Worktrees** before applying them. Paused and blocked goals stay visible, and dismissing a goal never discards its worktree.

---

## Multi-pass modes

For everyday tasks, choose a pass mode with `--loop single|auto|critique|parallel` (GUI: composer popover or `/passes`):

- **single** — one direct pass.
- **auto** — static checks on touched languages, plus a fresh-context second look on substantial work.
- **critique** — draft, adversarial background critique, clean synthesis.
- **parallel** — independent git-worktree attempts at varied temperatures; the best passing patch wins.

Static checks cover `cargo check`, `tsc --noEmit`, `go vet`, `ruff`/`pyright`, Makefile `check` targets, and syntax fallbacks — full test suites are never run automatically unless explicitly configured via `folk.json` or `/goal --check`.

---

## Tools

Dynamically gated by role and depth (subagents and the read-only Implementation Analyst only see safe inspection tools, and multi-call turns are pre-validated atomically before any side effects run):

| Tool | Purpose |
| --- | --- |
| `bash` | non-login shell with cached login `PATH`, process-group timeout/cancel, streaming + bounded spill-to-disk, destructive-command gate, automatic Linux cgroup memory caps, and fail-open large-read guard (`>= 300` lines) with inline `repo_map` outline |
| `edit_file` | exact / whitespace-tolerant edits with stale-edit revision checks (`expected_rev`), overwrite guard, and unified diff output |
| `repo_map` | fast symbol outline, bounded `read` slices (`120` lines / `10 KB`, including saved session `outputs/`), and literal workspace `search` |
| `web_search` | search through Folk-managed SearXNG by default, with Brave, Tavily and Exa available in Settings |
| `web_fetch` | read up to four URLs, extract page text, JSON or PDF content, and save long output in the session |
| `plan` | persistent step tracker synced live to **Overview › Tasks** |
| `delegate` | slot-aware parallel subagents with role allowlists and optional git-worktree isolation |
| `widget` | create/inspect/update native `ui` layouts, gauges, charts, SVGs, and detachable floating live command views |
| `context_prune` | replace old tool observations (`obs-<call_id>`) with compact summaries |
| `ask_user` | multiple-choice clarification card when a UI is attached |
| `ask_oracle` | read-only escalation to a bigger advisor model via OpenCode CLI with canonical-path secret/credential denylist and sensitive git-diff redaction |

---

## Build & run

```sh
cargo build --release --no-default-features --offline   # CLI only (std-only Rust, 0 external deps)
cargo build --release                                   # CLI + desktop app (folk-gui)
cargo test
```

```sh
./target/release/folk --workdir ~/Projects/myproj "Explain the retry loop and spot edge cases."
./target/release/folk-gui --workdir ~/Projects/myproj
```

Defaults: `http://127.0.0.1:8082/v1`, model `Qwen4-35B-A3B`, `max_tokens=16384`. State lives in `~/.folk/` (sessions, settings, themes, widgets, metrics).

### Install

- **User-level (no root):** `./packaging/install.sh` installs `folk`, `folk-gui`, desktop entry, and icons into `~/.local/`. Remove with `./packaging/uninstall.sh`.
- **Arch / CachyOS:** `cd packaging && makepkg -f && sudo pacman -U folk-*.pkg.tar.zst`.

### Web research

On the first search, Folk downloads a pinned SearXNG archive, verifies its SHA-256 checksum and installs a private Python environment in `~/.folk/searxng`. It needs `curl`, `tar`, `sha256sum` and either `uv` or Python with venv and pip. The managed endpoint listens on `127.0.0.1:8888`. Searches reach external engines through SearXNG. Folk reads the URLs you select directly with `web_fetch`.

Folk shares matching searches across agent calls for three minutes. The managed instance loads engines for general, IT, science, news and file searches. Set a custom SearXNG endpoint or select a different provider in **Settings › Web research**.

```sh
folk searxng status
folk searxng install
folk searxng start
folk searxng stop
folk searxng remove
```

### Uninstall

Close the app first. Use `folk uninstall --dry-run` to inspect the removal plan. Run `folk uninstall` to stop managed services and remove the default profile, sessions, runtime, caches and user-installed binaries after confirmation. Add `--keep-sessions` to retain conversations. A custom `FOLK_HOME` may contain unrelated files, so Folk preserves that directory and removes only its marked managed search runtime. For a system installation, remove the Arch package separately with `sudo pacman -Rns folk`.

### Other surfaces

```sh
folk snapshot checkpoint|list|restore <id>   # non-destructive git snapshots
folk daemon start|status|stop                # background runs
folk mcp                                     # MCP stdio JSON-RPC server
folk acp                                     # ACP stdio agent
folk web --port 8080 --workdir DIR           # localhost web UI
```

Every surface shares the same core and session write leases; transcripts are inspectable JSONL at `~/.folk/sessions/<id>/transcript.json` with atomic backup recovery, flushed after every turn and editable live mid-run.

### Configuration

Precedence: `defaults → ~/.folk/settings.json → FOLK_* env → CLI flags`. Per-project overrides live in a checked-in `folk.json` (`verify_cmd`, `loop_mode`, `reasoning_effort`) or **Settings › Projects**.

| Env | Purpose |
| --- | --- |
| `FOLK_BASE_URL` / `FOLK_MODEL` / `FOLK_API_KEY` | server URL, model id, Bearer key |
| `FOLK_WORKDIR` / `FOLK_HOME` | working directory, state directory |
| `FOLK_MAX_TOKENS` / `FOLK_MAX_TURNS` / `FOLK_TEMPERATURE` | generation limits. The main agent defaults to 100 turns per run or goal pass. Subagents use the smaller of 50 turns and the configured limit. |
| `FOLK_MAX_PROCESSES` / `FOLK_MAX_WEB_FETCH` | Concurrent shell commands and fetches per Folk process, both default to 2. |
| `FOLK_MAX_SPILL_MIB` | Per-command spill file cap for large `bash` outputs (default `64` MiB, clamped `1..512`). |
| `FOLK_BASH_READ_MAX_LINES` | Fail-open threshold (default `300` lines; `0` disables) for redirecting un-piped whole-file `bash` reads (`cat`/`nl`/`bat`/`sed`/`head`/`tail`) to targeted `repo_map` reads with an inline symbol outline. |
| `FOLK_TOOL_MEMORY_MIB` | Per-command memory limit for shell and widget process trees. On Linux with a working systemd user memory controller, shell commands default to the smaller of one eighth of RAM and one third of available RAM, clamped to 512–3072 MiB. Widgets default to 512 MiB. Folk retains tighter inherited cgroup memory limits. Set a positive MiB value to require a specific limit or 0 to disable it. Without a controller the automatic mode uses only concurrency and thread limits. |
| `FOLK_SLOTS` | concurrent server slots (auto-detected from Basalt / llama.cpp when omitted) |
| `FOLK_REASONING_EFFORT` | `low\|high\|xhigh` (omitted by default) |
| `FOLK_COMPACT` / `FOLK_COMPACT_THRESHOLD` | auto-compaction toggle and threshold |
| `FOLK_LOOP_MODE` / `FOLK_LOOP_PASSES` / `FOLK_LOOP_VERIFY_CMD` | multi-pass defaults |
| `FOLK_ORACLE_MODE` / `FOLK_ORACLE_MODEL` | read-only Oracle escalation |
| `FOLK_SEARCH_PROVIDER` / `FOLK_SEARCH_URL` / `FOLK_SEARCH_API_KEY` | select a provider, endpoint and key. The selected provider can also use `FOLK_BRAVE_API_KEY`, `FOLK_TAVILY_API_KEY` or `FOLK_EXA_API_KEY` |
| `FOLK_SEARXNG_NO_AUTO` | set to `1` to disable automatic installation and startup |
| `FOLK_THEME` / `FOLK_APPEARANCE` | GUI theme id and dark/light appearance |

### Layout

- `src/agent/` — std-only agent core (`config`, `budget`, `leases`, `resources`, `prompt`, `runner`, `chat`, `tool_dispatch`, `bash`, `edit`, `tools/`, `loops/` including `goal/`, `oracle/`, `subagent`, `events`, `transcript`, `session`, `models`, `attachments`, `repomap`).
- `src/http.rs` / `src/json.rs` — zero-dependency HTTP/1.1 client (cancelable SSE) and JSON parser.
- `src/gui/` — native GPUI `0.3.0` desktop shell (`app/`, `chat/`, `sidebar/`, `right_panel/`, `terminal/`, `persistence/`, `render/`, `file_viewer/`, `settings/`, `modals/`, `theme/`, `ui_kit/`, `tests/`).
- `src/main.rs`, `src/acp.rs`, `src/mcp.rs`, `src/web.rs`, `src/daemon.rs`, `src/snapshots.rs` — thin surfaces over the same core.

---

## Credits

Folk was shaped directly by two open-source projects whose ideas and craft pushed this codebase forward:

- **[FreeHand](https://github.com/microsoft/FreeHand)** *(Microsoft Research, AgentOpt series)* — for challenging bloated agent harnesses with a minimalist runtime, transparent context metering, and model-driven memory control. Folk adapts that spirit to the physical constraints of local 30–40B inference.
- **[T3 Code](https://github.com/pingdotgg/t3code)** *(T3 Tools)* — for setting the bar on what a fast, calm, worktree-first coding-agent desktop UI should feel like. Folk's borderless surfaces, compact tab/control rhythm, Overview ergonomics, integrated terminal drawer, and diff/worktree review flow draw heavily from T3 Code's design discipline.

*Folk is an independent open-source project and is not affiliated with or endorsed by Microsoft or T3 Tools.*

## License

MIT — see [LICENSE](LICENSE).
