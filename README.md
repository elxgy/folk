# folk — Local-Model Agent Harness

A Rust agent harness aimed at **local small models (~30–40B parameters)** on
OpenAI-compatible local servers (e.g. Basalt / `llama-server`). The single local
endpoint, `/props` context detection, `AGENTS.md` loading, real prompt-token
accounting, middle-truncated tool outputs with spill-to-disk pointers,
self-healing `context_prune`, and compaction tuning are deliberate for that
target: `bash`/`plan`/`delegate`/`widget`/`context_prune` tools, inspectable
JSONL `transcript.json` persisted after every turn, and context compaction for
local windows.

## Build

```sh
cargo build --release --offline   # agent core is std-only; only folk-gui pulls eframe/egui/image
```

## Run

```sh
./target/release/folk --workdir ~/Projects/F-15C \
  "Find the largest Markdown file under f15c-docs/research and report its path, size, and first heading."
```

Defaults: `http://127.0.0.1:8082/v1`, model `Qwen4-35B-A3B`, `max_tokens=16384`
(reasoning models routinely burn >4k thinking tokens before answering). Env
`FOLK_BASE_URL`, `FOLK_MODEL`, `FOLK_API_KEY`, `FOLK_REASONING_EFFORT`,
`FOLK_MAX_TOKENS`, `FOLK_MAX_TURNS`, `FOLK_TEMPERATURE`, `FOLK_COMPACT`,
`FOLK_COMPACT_THRESHOLD`, `FOLK_THEME`, `FOLK_APPEARANCE`, `FOLK_HOME`,
`FOLK_ORACLE_MODE`, `FOLK_ORACLE_MODEL`, `FOLK_ORACLE_AGENT`,
`FOLK_ORACLE_MAX_CALLS`, `FOLK_LOOP_MODE`, `FOLK_LOOP_PASSES`,
`FOLK_LOOP_VERIFY_CMD`, `FOLK_STREAM_IDLE_SECS`, and `FOLK_WORKDIR` override
saved settings (legacy `MINAG_*` env vars remain accepted as fallback), and
explicit CLI flags override env vars. State lives in `~/.folk/` with a
non-destructive read-only fallback to `~/.minag/` when `~/.folk/` does not yet
have a file and no explicit home override is set. Every surface — CLI, GUI,
ACP, MCP, web, daemon — starts from the same `Config::default()`. Context
window is auto-detected from `/props`
(top-level `n_ctx` on llama.cpp, nested `default_generation_settings.n_ctx` on
Basalt/Qwen4) and falls back to `/v1/models` (`meta.n_ctx` / `context_length`).
Basalt ignores the requested model id and serves whatever is loaded;
`agent::detect_model` / `agent::fetch_models_with_key` read `/v1/models` (with
optional Bearer auth) to map a base URL to the loaded model, its context
length, and reasoning efforts.

Local-model harness guards:
- **KV-cache stability:** `messages[0]` (system prompt) is never mutated on
  `plan` updates; plan state rides in the `[harness: ...]` trailer instead.
  Localhost requests send `"cache_prompt": true` (and optional `"id_slot"`)
  plus `"stream_options": {"include_usage": true}` and parse llama.cpp
  `timings` / OpenAI `cached_tokens`.
- **Stream & loop safety:** post-first-chunk idle SSE timeout
  (`FOLK_STREAM_IDLE_SECS`, default 120s), repetition-tail loop abort,
  malformed tool-call JSON feedback, doom-loop detection, ANSI/`\r` spinner
  sanitization before truncation, and mid-run user steering (`steer_tx`).

Qwen4-specific knobs: `--reasoning-effort none|low|high|xhigh` (env
`FOLK_REASONING_EFFORT`) sends `reasoning_effort`; omitted by default so the
server default applies. Prior-turn `reasoning_content`/`reasoning` is stripped
on the wire before sending follow-up turns. Reasoning deltas are streamed to
the `Reasoning` event and shown in the GUI's Thinking chip. If a reply ends
empty with `finish_reason: length`, the loop reports an explicit error.

## Tools (8, dynamically gated)

- `bash` — shell execution with process-group timeout & mid-run cancel (`SIGKILL`),
  streaming output chunks, ANSI/`\r` spinner sanitization, middle-truncation (45% head
  + 45% tail), and spill-to-disk full output (`<session>/outputs/t{:03}_c{:02}.txt`).
- `repo_map` — fast std-only symbol outline of workspace files (optional `path`/`query`
  filters) so local models locate relevant code in one turn before grepping.
- `plan` — lightweight step tracker persisted in `plan.json` and shown in the
  right panel.
- `delegate` — runs 1–3 parallel subagents (`std::thread::scope`) scoped to
  `bash`, `repo_map`, and `context_prune` only, with per-role `reasoning_effort`,
  optional detached git `worktree: true` isolation, and `SubagentProgress` events.
- `widget` — manages right-panel `text`/`list`/`filetree` widgets with
  `scope` (`project` default | `global`).
- `context_prune` — lists large earlier tool observations (`obs-{idx}`) and
  replaces selected ones with a compact pointer preserving spill-to-disk paths.
- `ask_user` — interactive multiple-choice / free-text clarification card
  (included only when a UI hook is wired).
- `ask_oracle` — optional read-only escalation to a bigger model invoked
  directly through OpenCode CLI (`opencode run --archived --format json`,
  `mode = off|confirm|auto`, default `off`, omitted from tool schemas when off).
  OpenCode runs inject `OPENCODE_CONFIG_CONTENT` disabling background compaction,
  support optional `FOLK_OPENCODE_ATTACH_URL` (`--attach <url>`), terminate
  gracefully with `SIGTERM` → 1s → `SIGKILL` to avoid SQLite lock leftovers,
  redact secrets (`OPENCODE_PASSWORD` / `OPENCODE_API_KEY`), and classify
  `SQLITE_BUSY` errors.

Subagents (`depth >= 1`) receive only `bash`, `repo_map`, and `context_prune`.

## Multi-pass, polyglot static checks & `folk.json`

- **Background multi-pass reasoning** (`Single | Auto | Critique | Parallel`;
  serialized as `"off" | "auto" | "deep" | "race"` for backward compatibility,
  selectable from the composer popover, `/passes` / `/loop`, `--loop`, or
  **Settings → Model & server / Projects**):
  - `Single` — one direct pass.
  - `Auto` — statically checks touched languages, then runs a fresh-context
    second look on substantial work.
  - `Critique` — drafts, challenges adversarially in a background pass,
    synthesizes cleanly, and statically checks edits.
  - `Parallel` — runs independent git worktree attempts at varied temperatures,
    statically checks each, and applies the best passing patch.
- **Strictly static-only auto-verification** — never runs runtime test suites
  (`cargo test`, `npm test`, `pytest`, `go test`, etc.) automatically. Classifies
  each changed file by manifest/extension and runs every matched checker
  (`cargo check --tests`, `package.json` `typecheck`/`check`/`lint` or
  `tsc --noEmit`, `go vet ./...`, `ruff check`/`pyright`, `Makefile`/`justfile`
  `check`/`lint`/`typecheck`, or syntax fallbacks `py_compile`, `bash -n`,
  `node --check`, `zig ast-check`).
- **Per-project overrides** — optional checked-in `<project>/folk.json`
  (`verify_cmd`, `loop_mode`, `reasoning_effort`, with `"auto"` / `"off"` /
  `"default"` sentinels) and local overrides under **Settings → Projects →
  \<project\>**. Precedence: explicit CLI/env → local project override →
  `folk.json` → global default.
- **Attachments** — drag & drop, file picker (`zenity` / `kdialog` / `yad`),
  `Ctrl+V` clipboard image paste (`wl-paste` / `xclip` for PNG/JPEG/WebP), PDF
  text extraction (`pdftotext` with `pdftoppm` page-1 scan fallback), and safe
  workspace-relative `@file` auto-inlining. Images persist as compact
  `folk_image` references and evict past the 2 most recent user turns to keep KV
  caches lean.
- **Non-destructive snapshots** — `/checkpoint` and `folk snapshot checkpoint`
  use a temporary `GIT_INDEX_FILE` + `git commit-tree` pinned under
  `refs/folk/snapshots/<id>`, never mutating your branch, `HEAD`, or real index;
  `restore` updates working-tree files only and leaves gitignored files alone.

## Compaction

When estimated context exceeds the threshold (window − 16,384 by default, or
`compact_threshold` when set), older history is summarized by the same model
with `tool_choice: "none"`, `reasoning_effort` cleared, `temperature=0.1`, and
`max_tokens` clamped to `1024..=4096`. Atomic assistant+tool groups are never
split or duplicated, and an assistant bridge acknowledgment is inserted before
a kept `user` turn for strict Jinja chat templates.

## Desktop app

```sh
cargo build --release --offline
./target/release/folk-gui --workdir ~/Projects/F-15C
# headless E2E check of the same event path:
./target/release/folk-gui --selftest --workdir ~/Projects/F-15C "<task>"
# deterministic UI run (auto-submits a task at startup):
./target/release/folk-gui --demo "<task>" --workdir ~/Projects/F-15C
```

GUI highlights:
- **Folk identity & Silver Stamp mark:** original chamfered `F` Silver Stamp
  vector & app icon (`assets/folk-icon.svg`, `folk-icon-128.png`,
  `folk-icon-512.png`, `folk-icon-light.svg`), quiet sidebar brand header, and
  Folk-native blank draft canvas (`Start a thread in <project>`).
- **Live multi-theme engine (Dark & Light):** default **Storm Slate /
  Cloudbreak** palette (`#0a0d13` / `#0f131a` / `#151c26`, steel-blue `#4f738e`
  primary, silver-sage `#c5ccae` accent, sharp `4/6/8/10` radii) plus 3 more
  built-in dual-mode themes — **Elbe Nocturne / Morning Mist**, **Dresden
  Lantern / Vellum Folio**, and **Obsidian / Paper** — switchable live from
  `Settings › Appearance` swatch cards or the `Ctrl+K` Command Palette. Drop
  partial JSON overrides into `~/.folk/themes/*.json` (std-only loader) to add
  custom dark/light themes without recompiling.
- Per-thread concurrent runs (`ActiveRun`) — switch threads freely while others
  run, with blue running dots, emerald unread-completion dots, and amber
  input-needed dots + toast notifications when background threads request
  `ask_user` or `confirm_oracle`.
- Foreground-aware background polling: periodic git status and server probes
  pause when the window is unfocused and idle, resuming immediately on focus.
- Clickable header model/effort/preset switcher popover and editable presets
  with optional one-click import from `~/.pi/agent/models.json`.
- Scrollable composer, Steer/Queue while running (`Enter` steers immediately,
  `Ctrl+Enter` queues), conditional `N stashed` bookmark strip, `/` slash
  commands (`/passes` / `/loop`, `/refine`, `/verify`, `/compact`, `/effort`,
  `/oracle`, `/branch`, `/stash`, `/checkpoint`, `/undo`, `/clear`, `/help`),
  and `@file` mention autocomplete.
- Quiet collapsed work groups (auto-expanding once on tool failure), inline
  T3-style `ask_user` (`OptionRadio` rows + `<Kbd>` `1..4` badges) and
  `Oracle approval` (`Shield` + inset question box + quiet file line),
  compact left-aligned icon-only message actions (`Copy`, `Branch`, `Reply`,
  `Regenerate`), in-thread `Ctrl+F` find with amber ring directly on user
  bubbles, right-edge turn minimap (3+ user turns), and quiet `KV % · t/s`
  telemetry under the Context bar.
- Right panel `Files | Changes (N)` switcher backed by async background git
  status/diffstat (`4s` TTL), opening a syntax-highlighted unified diff viewer
  with subtle row/gutter tints and clickable line-number gutter (`Cite L2-L5`).
- Settings precedence: `defaults → settings.json → FOLK_* / MINAG_* env → CLI flags`,
  preserving UI scale, chat lane width, density, theme & appearance, panel
  geometry, presets, API key, Oracle config, stashed prompts, and compaction
  options across launches.

## Layout

- `src/lib.rs` — shared library; `src/agent/` is the core:
  `mod.rs` (loop + `Config` + events + thinking-only recovery), `prompt.rs`,
  `tools.rs`, `chat.rs`, `bash.rs`, `loops.rs` (multi-pass + polyglot static
  checks), `project.rs` (`folk.json`), `attachments.rs` (images/PDF/`@file`),
  `repomap.rs` (workspace symbol outline), `oracle.rs` (optional OpenCode CLI
  advisor), `transcript.rs` (compaction), `session.rs` (session dirs +
  context-window detection), `models.rs` (`/v1/models` parsing, loaded-model
  detection), `plan.rs`.
- `src/gui_main.rs` — thin desktop entrypoint (`parse_gui_args`, `--selftest`,
  `--print-config`, `main`).
- `src/gui/` — modular egui/eframe shell:
  `mod.rs` (state, `ActiveRun`, slash commands, settings precedence, `App`),
  `theme.rs`, `persistence.rs`, `render.rs`, `sidebar.rs`, `chat.rs`,
  `right_panel.rs`, `file_viewer.rs`, `settings.rs`, `modals.rs`.
- `src/main.rs` (CLI), `src/acp.rs`, `src/daemon.rs`, `src/web.rs`,
  `src/mcp.rs`, `src/snapshots.rs` — thin surfaces over the same core.
- `src/http.rs` / `src/json.rs` — std-only HTTP/1.1 client (with Bearer auth
  and cancelable SSE polling) and JSON parser, no serde/reqwest/tokio.

## Status

- Phase 1: **done** — see `docs/PHASE1.md` for E2E evidence.
- Phase 2: **done** — desktop app, see `docs/PHASE2.md`. Shell migrated from
  gpui-ce to **egui/eframe 0.38** (FreeHand design language; see `docs/PARITY.md`).
- Polish + extras: **done** — streaming, multiline input, settings panel, presets,
  reasoning display; see `docs/POLISH.md` and `docs/EXTRAS.md`.
- Parity + GUI depth: **done** — snapshots, daemon, MCP, ACP, web UI, caret/
  selection editor, session browser, persisted reasoning; see `docs/PARITY.md`.

## Parity subcommands

```sh
folk snapshot checkpoint|list|restore <id>
folk daemon start|status|stop
folk mcp            # MCP stdio JSON-RPC server exposing the bash tool
folk acp            # ACP stdio JSON-RPC agent
folk web --port 8080 --workdir ~/Projects/F-15C
```

## Install as a desktop app

User-level (no root):

    cargo build --release
    ./packaging/install.sh

Installs `~/.local/bin/folk` (CLI), `~/.local/bin/folk-gui` (app),
`~/.local/share/applications/folk.desktop`, and the Silver Stamp icons into
`~/.local/share/icons/hicolor/{128x128,512x512}/apps/folk.png` and
`scalable/apps/folk.svg`. Launch from your app launcher or with `folk-gui`.
Remove with `./packaging/uninstall.sh`.

Arch/CachyOS system package (personal PKGBUILD, packages the local tree):

    cd packaging && makepkg -f
    sudo pacman -U folk-0.2.0-1-x86_64.pkg.tar.zst

(or from the repo root: `makepkg -D packaging -f`; the PKGBUILD resolves the
cargo workspace one level above itself, builds `--release --offline` first
and falls back to a normal release build.)

`packaging/PKGBUILD` installs to `/usr/bin/{folk,folk-gui}`,
`/usr/share/applications/folk.desktop` (Exec `folk-gui`), and the Silver Stamp
icons into `/usr/share/icons/hicolor/{128x128,512x512}/apps/folk.png` and
`scalable/apps/folk.svg`. The user-level `install.sh` rewrites Exec to the
absolute `~/.local/bin/folk-gui` so both launchers work. Note `~/.local/bin`
precedes `/usr/bin` in the default PATH: if you install the pacman package,
remove the user-level copy (`./packaging/uninstall.sh`) or it will shadow the
system binaries. Settings (`~/.folk/settings.json`, with read-only fallback to
`~/.minag/settings.json`) supply the default base URL/model, so the app starts
pointed at your local model server without arguments.
