use folk::agent::{self, Config};
use std::env;
use std::fs;
use std::io::{self, BufRead};
use std::path::PathBuf;

fn usage() -> String {
    r#"folk — local-model coding agent harness (Rust)

Usage: folk [OPTIONS] [TASK...]
       folk [OPTIONS]          (interactive: read tasks from stdin)

Tools: bash, edit_file, repo_map, web_search, web_fetch, plan, delegate (single or parallel tasks[]), widget, context_prune, ask_user, ask_oracle

Options:
  --base-url URL     OpenAI-compatible base, e.g. http://127.0.0.1:8082/v1 (env FOLK_BASE_URL)
  --model NAME       Model id (env FOLK_MODEL, default: Qwen4-35B-A3B)
  --reasoning-effort LEVEL  Thinking effort: low|high|xhigh (env FOLK_REASONING_EFFORT)
                     default: omit (server default, low on Basalt 8082)
  --allow-destructive  Bypass confirmation gate for destructive bash commands
  --workdir DIR      Working directory for bash (env FOLK_WORKDIR, default: .)
  --context-window N Auto-detects from the server's /props or /v1/models when omitted
  --slots N          Concurrent server slots (auto-detects from Basalt/llama.cpp when omitted; env FOLK_SLOTS)
  --tool-timeout S   Default bash timeout in seconds (default 120)
  --max-turns N      Main agent turn limit (default 100, subagents capped at 50)
  --temperature F    (default 0.2)
  --max-tokens N     (default 16384; env FOLK_MAX_TOKENS)
  --compact-threshold N  Compact above this estimated token count (auto)
  --compact-keep N       Keep this many tokens of recent history (auto)
  --no-compact           Disable context compaction
  --loop MODE            Background multi-pass mode: single|auto|critique|parallel (legacy off|deep|race; env FOLK_LOOP_MODE)
  --loop-passes N        Max background passes for auto/parallel (default 2; env FOLK_LOOP_PASSES)
  --verify-cmd CMD       Static check command override (env FOLK_LOOP_VERIFY_CMD)
  --goal                 Run in unbounded fresh-context Goal mode (isolated worktree + implementation analyst)
  --no-oracle            Disable Oracle consultations during --goal runs
  --max-output CHARS     Middle-truncate tool output and spill full file (default 20000)
  --session DIR          Write transcript.json here
  --resume DIR           Load an existing transcript.json and continue
  -h, --help             This help

Env: FOLK_API_KEY sends Authorization: Bearer <key> on local/gateway servers.
     FOLK_HOME sets the state directory (default ~/.folk).

Subcommands:
  folk snapshot checkpoint [--label TEXT] [--session DIR] [--workdir DIR]
  folk snapshot list [--session DIR]
  folk snapshot restore <id> [--session DIR] [--workdir DIR]
  folk daemon start|status|stop
  folk searxng install|start|stop|restart|status|remove [--url URL]
  folk uninstall [--yes|-y] [--dry-run] [--keep-sessions]
  folk mcp
  folk acp
  folk web [--port 8080] [--workdir DIR]

State: ~/.folk/sessions/<id>/transcript.json (written after every turn; editable live)
"#.into()
}

fn parse_args() -> Result<(Config, Vec<String>, Option<PathBuf>, bool, bool, bool, bool), String> {
    let mut cfg = Config::from_env();
    let mut task: Vec<String> = Vec::new();
    let mut resume: Option<PathBuf> = None;
    let mut explicit_loop = agent::env_var("LOOP_MODE").is_some();
    let mut explicit_effort = agent::env_var("REASONING_EFFORT").is_some();
    let mut goal_mode = false;
    let mut goal_no_oracle = false;
    let args: Vec<String> = env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        let mut next = || -> Result<String, String> {
            i += 1;
            args.get(i).cloned().ok_or_else(|| format!("{} needs a value", a))
        };
        match a.as_str() {
            "-h" | "--help" => { print!("{}", usage()); std::process::exit(0); }
            "--base-url" => cfg.base_url = next()?,
            "--model" => cfg.model = next()?,
            "--workdir" => cfg.workdir = PathBuf::from(next()?),
            "--context-window" => cfg.context_window = next()?.parse().map_err(|_| "bad --context-window")?,
            "--slots" => cfg.server_slots = next()?.parse().map_err(|_| "bad --slots")?,
            "--tool-timeout" => cfg.tool_timeout_secs = next()?.parse().map_err(|_| "bad --tool-timeout")?,
            "--max-turns" => cfg.max_turns = next()?.parse().map_err(|_| "bad --max-turns")?,
            "--temperature" => cfg.temperature = next()?.parse().map_err(|_| "bad --temperature")?,
            "--max-tokens" => cfg.max_tokens = next()?.parse().map_err(|_| "bad --max-tokens")?,
            "--reasoning-effort" => {
                cfg.reasoning_effort = next()?;
                explicit_effort = true;
            }
            "--compact-threshold" => cfg.compact_threshold = next()?.parse().map_err(|_| "bad --compact-threshold")?,
            "--compact-keep" => cfg.compact_keep = next()?.parse().map_err(|_| "bad --compact-keep")?,
            "--no-compact" => cfg.compact = false,
            "--allow-destructive" => cfg.allow_destructive = true,
            "--loop" => {
                let raw = next()?;
                cfg.loop_cfg.mode = agent::LoopMode::parse_opt(&raw)
                    .ok_or_else(|| format!("unknown --loop mode: {raw}"))?;
                explicit_loop = true;
            }
            "--loop-passes" => {
                cfg.loop_cfg.max_passes = next()?
                    .parse::<usize>()
                    .map_err(|_| "bad --loop-passes")?
                    .clamp(2, 5);
            }
            "--verify-cmd" => cfg.loop_cfg.verify_cmd = next()?,
            "--goal" => goal_mode = true,
            "--no-oracle" => goal_no_oracle = true,
            "--max-output" => cfg.max_output_chars = next()?.parse().map_err(|_| "bad --max-output")?,
            "--session" => cfg.session_dir = Some(PathBuf::from(next()?)),
            "--resume" => resume = Some(PathBuf::from(next()?)),
            _ if a.starts_with('-') => return Err(format!("unknown option: {}", a)),
            _ => task.push(a.clone()),
        }
        i += 1;
    }
    cfg.workdir = fs::canonicalize(&cfg.workdir).unwrap_or(cfg.workdir);
    Ok((cfg, task, resume, explicit_loop, explicit_effort, goal_mode, goal_no_oracle))
}

fn cli_events(ev: &agent::AgentEvent) {
    match ev {
        agent::AgentEvent::Notice { detail } | agent::AgentEvent::Pruned { detail } => {
            eprintln!("folk: {detail}");
        }
        agent::AgentEvent::Compaction { ok, detail } => {
            if !*ok { eprintln!("folk: {}", detail); }
        }
        agent::AgentEvent::Turn { n, context_tokens, context_measured, prompt_tokens, completion_tokens, elapsed_secs, timings, .. } => {
            let kv = timings
                .cache_hit_ratio()
                .map(|r| format!(", kv {:.0}%", r * 100.0))
                .unwrap_or_default();
            let source = if *context_measured { "measured" } else { "est." };
            eprintln!("[folk turn {}: context {} tokens ({}), in {} out {}, {}s{}]", n, context_tokens, source, prompt_tokens, completion_tokens, elapsed_secs, kv);
        }
        agent::AgentEvent::ToolCall { n, name, command } => eprintln!("folk: {} (turn {}): {}", name, n, command),
        agent::AgentEvent::ToolOutputChunk { .. } => {}
        agent::AgentEvent::ToolResult { .. } => {}
        agent::AgentEvent::SubagentProgress { role, detail } => {
            eprintln!("folk: [{role}] {detail}");
        }
        agent::AgentEvent::Steer { text } => eprintln!("folk: [steer] {text}"),
        agent::AgentEvent::Oracle { kind, model, elapsed_secs, .. } => {
            eprintln!("folk: [oracle {kind} · {model} · {elapsed_secs}s]");
        }
        agent::AgentEvent::LoopProgress { mode, pass, total, detail } => {
            if *total == 0 {
                eprintln!("folk: [{mode} pass {pass}] {detail}");
            } else {
                eprintln!("folk: [pass {mode} {pass}/{total}] {detail}");
            }
        }
        agent::AgentEvent::Delta { .. } => {}
        agent::AgentEvent::Reasoning { .. } => {}
        agent::AgentEvent::Final { text } => println!("{}", text),
        agent::AgentEvent::Warning { message } => eprintln!("folk: warning: {}", message),
        agent::AgentEvent::Error { .. } => {}
    }
}

fn snapshot_cli(args: &[String]) -> Result<(), String> {
    let sub = args.get(1).map(|s| s.as_str()).unwrap_or("");
    let mut label: Option<String> = None;
    let mut session: Option<PathBuf> = None;
    let mut workdir: PathBuf = PathBuf::from(".");
    let mut positional: Vec<String> = Vec::new();
    let mut i = 2;
    while i < args.len() {
        let a = &args[i];
        let mut next = || -> Result<String, String> {
            i += 1;
            args.get(i).cloned().ok_or_else(|| format!("{} needs a value", a))
        };
        match a.as_str() {
            "--label" => label = Some(next()?),
            "--session" => session = Some(PathBuf::from(next()?)),
            "--workdir" => workdir = PathBuf::from(next()?),
            other => positional.push(other.to_string()),
        }
        i += 1;
    }
    workdir = fs::canonicalize(&workdir).unwrap_or(workdir);
    let session_dir = match session {
        Some(d) => d,
        None => folk::snapshots::latest_session_dir()?,
    };
    match sub {
        "checkpoint" => {
            let label = label.unwrap_or_else(|| "checkpoint".to_string());
            let snap = folk::snapshots::checkpoint(&workdir, &session_dir, &label)?;
            println!(
                "snapshot {}: {} (commit {})",
                snap.id, snap.label, snap.commit
            );
        }
        "list" => {
            for snap in folk::snapshots::list(&session_dir) {
                println!("{}  {}  {}  {}", snap.id, snap.label, snap.created, snap.commit);
            }
        }
        "restore" => {
            let id = positional
                .first()
                .ok_or_else(|| "restore needs a snapshot id".to_string())?;
            println!(
                "{}",
                folk::snapshots::restore(&workdir, &session_dir, id)?
            );
        }
        _ => return Err(format!(
            "unknown snapshot subcommand: {}",
            sub
        )),
    }
    Ok(())
}

fn daemon_cli(args: &[String]) -> Result<(), String> {
    let sub = args.get(1).map(|s| s.as_str()).unwrap_or("");
    match sub {
        "status" => {
            println!("{}", folk::daemon::status()?);
            Ok(())
        }
        "stop" => {
            println!("{}", folk::daemon::stop()?);
            Ok(())
        }
        "start" => {
            let rest: Vec<String> = args[2..].to_vec();
            let mut cfg = Config::from_env();
            let mut task_parts: Vec<String> = Vec::new();
            let mut explicit_loop = agent::env_var("LOOP_MODE").is_some();
            let mut explicit_effort = agent::env_var("REASONING_EFFORT").is_some();
            let mut i = 0;
            while i < rest.len() {
                let a = &rest[i];
                let mut next = || -> Result<String, String> {
                    i += 1;
                    rest.get(i).cloned().ok_or_else(|| format!("{} needs a value", a))
                };
                match a.as_str() {
                    "--base-url" => cfg.base_url = next()?,
                    "--model" => cfg.model = next()?,
                    "--workdir" => cfg.workdir = PathBuf::from(next()?),
                    "--context-window" => cfg.context_window = next()?.parse().map_err(|_| "bad --context-window")?,
            "--slots" => cfg.server_slots = next()?.parse().map_err(|_| "bad --slots")?,
                    "--tool-timeout" => cfg.tool_timeout_secs = next()?.parse().map_err(|_| "bad --tool-timeout")?,
                    "--max-turns" => cfg.max_turns = next()?.parse().map_err(|_| "bad --max-turns")?,
                    "--temperature" => cfg.temperature = next()?.parse().map_err(|_| "bad --temperature")?,
                    "--max-tokens" => cfg.max_tokens = next()?.parse().map_err(|_| "bad --max-tokens")?,
                    "--reasoning-effort" => {
                        cfg.reasoning_effort = next()?;
                        explicit_effort = true;
                    }
                    "--compact-threshold" => cfg.compact_threshold = next()?.parse().map_err(|_| "bad --compact-threshold")?,
                    "--compact-keep" => cfg.compact_keep = next()?.parse().map_err(|_| "bad --compact-keep")?,
                    "--max-output" => cfg.max_output_chars = next()?.parse().map_err(|_| "bad --max-output")?,
                    "--no-compact" => cfg.compact = false,
            "--allow-destructive" => cfg.allow_destructive = true,
                    "--loop" => {
                        let raw = next()?;
                        cfg.loop_cfg.mode = agent::LoopMode::parse_opt(&raw)
                            .ok_or_else(|| format!("unknown --loop mode: {raw}"))?;
                        explicit_loop = true;
                    }
                    "--loop-passes" => {
                        cfg.loop_cfg.max_passes = next()?
                            .parse::<usize>()
                            .map_err(|_| "bad --loop-passes")?
                            .clamp(2, 5);
                    }
                    "--verify-cmd" => cfg.loop_cfg.verify_cmd = next()?,
                    "--session" => cfg.session_dir = Some(PathBuf::from(next()?)),
                    _ if a.starts_with('-') => return Err(format!("unknown option: {}", a)),
                    _ => task_parts.push(a.clone()),
                }
                i += 1;
            }
            let task = task_parts.join(" ");
            if task.is_empty() {
                return Err("daemon start needs a task".to_string());
            }
            cfg.workdir = fs::canonicalize(&cfg.workdir).unwrap_or(cfg.workdir);
            agent::apply_project_config(&mut cfg, explicit_loop, explicit_effort);
            let session_dir = cfg
                .session_dir
                .clone()
                .unwrap_or_else(|| agent::new_session_dir(None));
            let workdir = cfg.workdir.clone();
            folk::daemon::start(cfg, task, session_dir, workdir)
        }
        _ => Err(format!("unknown daemon subcommand: {}", sub)),
    }
}

fn searxng_cli(args: &[String]) -> Result<(), String> {
    let sub = args.get(1).map(|s| s.as_str()).unwrap_or("status");
    let mut url = agent::normalized_searxng_url(&agent::env_var("SEARCH_URL").unwrap_or_default());
    let mut i = 2usize;
    while i < args.len() {
        match args[i].as_str() {
            "--url" => {
                i += 1;
                url = args
                    .get(i)
                    .cloned()
                    .ok_or_else(|| "--url needs a value".to_string())?;
            }
            "-h" | "--help" => {
                println!("Usage: folk searxng <install|start|stop|restart|status|remove> [--url URL]");
                return Ok(());
            }
            other => return Err(format!("unknown searxng option: {other}")),
        }
        i += 1;
    }
    match sub {
        "-h" | "--help" => {
            println!("Usage: folk searxng <install|start|stop|restart|status|remove> [--url URL]");
            Ok(())
        }
        "status" => {
            let st = agent::searxng_status(&url);
            println!("url:       {}", st.url);
            println!("installed: {}", if st.installed { "yes" } else { "no" });
            println!("running:   {}", if st.running { "yes" } else { "no" });
            if let Some(pid) = st.managed_pid {
                println!("pid:       {pid}");
            }
            println!("dir:       {}", agent::searxng_dir().display());
            Ok(())
        }
        "install" => {
            let msg = agent::install_searxng(None)?;
            println!("{msg}");
            Ok(())
        }
        "start" => {
            let msg = agent::start_searxng(&url, true, None)?;
            println!("{msg}");
            Ok(())
        }
        "stop" => {
            let msg = agent::stop_searxng()?;
            println!("{msg}");
            Ok(())
        }
        "restart" => {
            let _ = agent::stop_searxng();
            let msg = agent::start_searxng(&url, true, None)?;
            println!("{msg}");
            Ok(())
        }
        "remove" => {
            let msg = agent::remove_searxng_data()?;
            println!("{msg}");
            Ok(())
        }
        other => Err(format!(
            "unknown searxng subcommand: {other} (expected install|start|stop|restart|status|remove)"
        )),
    }
}

fn web_cli(args: &[String]) -> Result<(), String> {
    let mut port: u16 = 8080;
    let mut cfg = Config::from_env();
    let mut explicit_loop = agent::env_var("LOOP_MODE").is_some();
    let mut explicit_effort = agent::env_var("REASONING_EFFORT").is_some();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        let mut next = || -> Result<String, String> {
            i += 1;
            args.get(i).cloned().ok_or_else(|| format!("{} needs a value", a))
        };
        match a.as_str() {
            "--port" => port = next()?.parse().map_err(|_| "bad --port".to_string())?,
            "--base-url" => cfg.base_url = next()?,
            "--model" => cfg.model = next()?,
            "--workdir" => cfg.workdir = PathBuf::from(next()?),
            "--context-window" => cfg.context_window = next()?.parse().map_err(|_| "bad --context-window")?,
            "--slots" => cfg.server_slots = next()?.parse().map_err(|_| "bad --slots")?,
            "--tool-timeout" => cfg.tool_timeout_secs = next()?.parse().map_err(|_| "bad --tool-timeout")?,
            "--max-turns" => cfg.max_turns = next()?.parse().map_err(|_| "bad --max-turns")?,
            "--temperature" => cfg.temperature = next()?.parse().map_err(|_| "bad --temperature")?,
            "--max-tokens" => cfg.max_tokens = next()?.parse().map_err(|_| "bad --max-tokens")?,
            "--reasoning-effort" => {
                cfg.reasoning_effort = next()?;
                explicit_effort = true;
            }
            "--compact-threshold" => cfg.compact_threshold = next()?.parse().map_err(|_| "bad --compact-threshold")?,
            "--compact-keep" => cfg.compact_keep = next()?.parse().map_err(|_| "bad --compact-keep")?,
            "--max-output" => cfg.max_output_chars = next()?.parse().map_err(|_| "bad --max-output")?,
            "--no-compact" => cfg.compact = false,
            "--allow-destructive" => cfg.allow_destructive = true,
            "--loop" => {
                let raw = next()?;
                cfg.loop_cfg.mode = agent::LoopMode::parse_opt(&raw)
                    .ok_or_else(|| format!("unknown --loop mode: {raw}"))?;
                explicit_loop = true;
            }
            "--loop-passes" => {
                cfg.loop_cfg.max_passes = next()?
                    .parse::<usize>()
                    .map_err(|_| "bad --loop-passes")?
                    .clamp(2, 5);
            }
            "--verify-cmd" => cfg.loop_cfg.verify_cmd = next()?,
            "--session" => cfg.session_dir = Some(PathBuf::from(next()?)),
            _ => return Err(format!("unknown option: {}", a)),
        }
        i += 1;
    }
    cfg.workdir = fs::canonicalize(&cfg.workdir).unwrap_or(cfg.workdir);
    agent::apply_project_config(&mut cfg, explicit_loop, explicit_effort);
    let session_dir = cfg
        .session_dir
        .clone()
        .unwrap_or_else(|| agent::new_session_dir(None));
    folk::web::run(port, cfg, session_dir)
}

fn main() -> Result<(), String> {
    if std::env::args().any(|a| a == "--widget-selftest") {
        let a = folk::agent::handle_widget_tool(&folk::json::parse(
            r#"{"action":"create","name":"Selftest","kind":"text","file":"README.md"}"#,
        ).unwrap());
        println!("{a}");
        let a = folk::agent::handle_widget_tool(&folk::json::parse(r#"{"action":"list"}"#).unwrap());
        println!("{a}");
        let a = folk::agent::handle_widget_tool(&folk::json::parse(r#"{"action":"remove","name":"Selftest"}"#).unwrap());
        println!("{a}");
        return Ok(());
    }
    let raw_args: Vec<String> = env::args().skip(1).collect();
    if raw_args.first().map(|a| a == "--daemon-child").unwrap_or(false) {
        return folk::daemon::child_run(&raw_args[1..]);
    }
    if raw_args.first().map(|a| a == "snapshot").unwrap_or(false) {
        return snapshot_cli(&raw_args);
    }
    if raw_args.first().map(|a| a == "daemon").unwrap_or(false) {
        return daemon_cli(&raw_args);
    }
    if raw_args.first().map(|a| a == "searxng").unwrap_or(false) {
        return searxng_cli(&raw_args);
    }
    if raw_args.first().map(|a| a == "uninstall").unwrap_or(false) {
        return folk::uninstall::run_uninstall_cli(&raw_args);
    }
    if raw_args.first().map(|a| a == "mcp").unwrap_or(false) {
        return folk::mcp::run();
    }
    if raw_args.first().map(|a| a == "acp").unwrap_or(false) {
        return folk::acp::run();
    }
    if raw_args.first().map(|a| a == "web").unwrap_or(false) {
        return web_cli(&raw_args[1..]);
    }
    let (mut cfg, task, resume, explicit_loop, explicit_effort, goal_mode, goal_no_oracle) = parse_args()?;
    agent::apply_project_config(&mut cfg, explicit_loop, explicit_effort);
    if cfg.session_dir.is_none() {
        cfg.session_dir = Some(agent::new_session_dir(None));
    }

    if let Some(dir) = &resume {
        let file = dir.join("transcript.json");
        if !file.is_file() {
            return Err(format!("cannot resume {}: not found", file.display()));
        }
        cfg.session_dir = Some(dir.clone());
        let count = agent::load_transcript_file(&file).len();
        eprintln!("folk: resumed {} messages from {}", count, file.display());
    }
    let tx_path = cfg.session_dir.as_ref().unwrap().join("transcript.json");

    if goal_mode {
        let joined = task.join(" ");
        let run_mode = if joined.trim().is_empty() || joined.trim().eq_ignore_ascii_case("resume") {
            agent::GoalRunMode::Resume
        } else {
            agent::GoalRunMode::Start {
                objective: joined.clone(),
                check_cmd: cfg.loop_cfg.verify_cmd.clone(),
                use_oracle: !goal_no_oracle,
            }
        };
        let prompt = if joined.trim().is_empty() {
            "Resume goal".to_string()
        } else {
            format!("/goal {}", joined.trim())
        };
        let _writer = agent::session_writer(&cfg)?;
        let msgs = agent::load_or_init_messages_for_config(&tx_path, &cfg, prompt, false, false);
        return agent::run_goal_loop(&cfg, msgs, run_mode, &cli_events, agent::AgentHooks::default());
    }

    if task.is_empty() {
        let stdin = io::stdin();
        for line in stdin.lock().lines() {
            let line = line.map_err(|e| e.to_string())?;
            let line = line.trim();
            if line.is_empty() || line.eq_ignore_ascii_case("exit") || line.eq_ignore_ascii_case("quit") {
                break;
            }
            let _writer = agent::session_writer(&cfg)?;
            let msgs = agent::load_or_init_messages_for_config(&tx_path, &cfg, line.to_string(), false, false);
            if let Err(e) = agent::run_agent_with_loop(&cfg, msgs, &cli_events, agent::AgentHooks::default()) {
                eprintln!("folk: turn failed: {e}");
            }
        }
        return Ok(());
    }

    let _writer = agent::session_writer(&cfg)?;
    let msgs = agent::load_or_init_messages_for_config(&tx_path, &cfg, task.join(" "), false, false);
    agent::run_agent_with_loop(&cfg, msgs, &cli_events, agent::AgentHooks::default())
}
