use crate::agent::{self, AgentEvent, Config};
use crate::json::Value;
use std::fs;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

fn state_dir() -> PathBuf {
    crate::agent::folk_home_dir()
}

fn daemon_file() -> PathBuf {
    state_dir().join("daemon.json")
}

fn status_file() -> PathBuf {
    state_dir().join("daemon-status.json")
}

fn log_file() -> PathBuf {
    state_dir().join("daemon.log")
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    let cmdline = match fs::read(format!("/proc/{}/cmdline", pid)) {
        Ok(b) => b,
        Err(_) => return false,
    };
    let text = String::from_utf8_lossy(&cmdline);
    let parts: Vec<&str> = text.split('\0').filter(|s| !s.is_empty()).collect();
    let exe_ok = parts
        .first()
        .and_then(|p| Path::new(p).file_name())
        .and_then(|n| n.to_str())
        .map(|n| n.contains("folk"))
        .unwrap_or(false);
    exe_ok && parts.iter().any(|a| *a == "--daemon-child")
}

fn pid_start_ticks(pid: u32) -> Option<u64> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    parse_proc_start_ticks(&stat)
}

fn parse_proc_start_ticks(stat: &str) -> Option<u64> {
    stat.rsplit_once(')')?.1.split_whitespace().nth(19)?.parse().ok()
}

fn pid_alive_for_state(pid: u32, state: &Value) -> bool {
    pid_alive(pid)
        && state
            .get_num("start_ticks")
            .map(|ticks| pid_start_ticks(pid) == Some(ticks as u64))
            .unwrap_or(true)
}

fn write_json(path: &Path, value: &Value) -> Result<(), String> {
    fs::create_dir_all(path.parent().unwrap_or(Path::new("."))).map_err(|e| e.to_string())?;
    fs::write(path, value.to_json()).map_err(|e| e.to_string())
}

fn read_json(path: &Path) -> Result<Value, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    crate::json::parse(&raw).map_err(|e| format!("bad JSON in {}: {}", path.display(), e))
}

fn obj(pairs: Vec<(&str, Value)>) -> Value {
    Value::Obj(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

pub fn start(
    cfg: Config,
    task: String,
    session_dir: PathBuf,
    workdir: PathBuf,
) -> Result<(), String> {
    let state = state_dir();
    fs::create_dir_all(&state).map_err(|e| e.to_string())?;
    let lock_path = state.join("daemon.lock");
    struct LockGuard(PathBuf);
    impl Drop for LockGuard {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }
    let _lock = match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&lock_path)
    {
        Ok(_) => LockGuard(lock_path),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            // Reclaim stale lock older than 15s (e.g. crashed starter).
            let stale = fs::metadata(&lock_path)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .map(|d| d.as_secs() >= 15)
                .unwrap_or(false);
            if stale {
                let _ = fs::remove_file(&lock_path);
                fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&lock_path)
                    .map_err(|_| "another daemon start is in progress".to_string())?;
                LockGuard(lock_path)
            } else {
                return Err("another daemon start is already in progress".to_string());
            }
        }
        Err(e) => return Err(format!("cannot acquire daemon lock: {e}")),
    };
    // Refuse to start a second daemon while one is alive.
    if let Ok(existing) = read_json(&daemon_file()) {
        if let Some(pid) = existing.get_num("pid") {
            if pid_alive(pid as u32) {
                return Err(format!("daemon already running (pid {})", pid as u32));
            }
        }
    }
    let status_path = status_file();
    let _ = fs::remove_file(&status_path);
    let log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_file())
        .map_err(|e| e.to_string())?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut child = Command::new(&exe);
    child
        .arg("--daemon-child")
        .arg("--status-file")
        .arg(&status_path)
        .arg("--workdir")
        .arg(&workdir)
        .arg("--session")
        .arg(&session_dir)
        .arg("--base-url")
        .arg(&cfg.base_url)
        .arg("--model")
        .arg(&cfg.model)
        .arg("--max-turns")
        .arg(cfg.max_turns.to_string())
        .arg("--temperature")
        .arg(cfg.temperature.to_string())
        .arg("--max-tokens")
        .arg(cfg.max_tokens.to_string())
        .arg("--tool-timeout")
        .arg(cfg.tool_timeout_secs.to_string())
        .arg("--max-output")
        .arg(cfg.max_output_chars.to_string())
        .arg("--context-window")
        .arg(cfg.context_window.to_string())
        .arg("--slots")
        .arg(cfg.server_slots.to_string())
        .arg("--compact-threshold")
        .arg(cfg.compact_threshold.to_string())
        .arg("--compact-keep")
        .arg(cfg.compact_keep.to_string())
        .arg("--loop")
        .arg(cfg.loop_cfg.mode.as_str())
        .arg("--loop-passes")
        .arg(cfg.loop_cfg.max_passes.to_string());
    if !cfg.reasoning_effort.trim().is_empty() {
        child.arg("--reasoning-effort").arg(cfg.reasoning_effort.trim());
    }
    if !cfg.loop_cfg.verify_cmd.trim().is_empty() {
        child.arg("--verify-cmd").arg(cfg.loop_cfg.verify_cmd.trim());
    }
    if !cfg.compact {
        child.arg("--no-compact");
    }
    if cfg.allow_destructive {
        child.arg("--allow-destructive");
    }
    if !cfg.api_key.trim().is_empty() {
        child.env("FOLK_API_KEY", cfg.api_key.trim());
    }
    child
        .env("FOLK_ORACLE_MODE", cfg.oracle.mode.trim())
        .env("FOLK_ORACLE_MODEL", cfg.oracle.model.trim())
        .env("FOLK_ORACLE_AGENT", cfg.oracle.agent.trim())
        .env("FOLK_ORACLE_MAX_CALLS", cfg.oracle.max_calls.to_string());
    child.arg("--").arg(&task);
    child.process_group(0);
    child.stdin(Stdio::null());
    child.stdout(Stdio::from(log.try_clone().map_err(|e| e.to_string())?));
    child.stderr(Stdio::from(log));
    let mut child = child.spawn().map_err(|e| e.to_string())?;
    let start_ticks = match pid_start_ticks(child.id()) {
        Some(ticks) => ticks,
        None => {
            let _ = child.kill();
            return Err("cannot read daemon process identity".to_string());
        }
    };
    let state = obj(vec![
        ("pid", Value::Num(child.id() as f64)),
        ("start_ticks", Value::Num(start_ticks as f64)),
        ("session_dir", Value::Str(session_dir.display().to_string())),
        ("workdir", Value::Str(workdir.display().to_string())),
        ("started_at", Value::Num(now_secs() as f64)),
        ("task", Value::Str(task)),
    ]);
    if let Err(e) = write_json(&daemon_file(), &state) {
        let _ = child.kill();
        return Err(format!("failed to write daemon state: {}", e));
    }
    println!(
        "daemon started: pid {} session {}",
        child.id(),
        session_dir.display()
    );
    Ok(())
}

pub fn status() -> Result<String, String> {
    let state = match read_json(&daemon_file()) {
        Ok(v) => v,
        Err(_) => return Ok("no daemon running".to_string()),
    };
    let pid = state.get_num("pid").map(|n| n as u32).unwrap_or(0);
    let alive = pid_alive_for_state(pid, &state);
    let mut out = format!(
        "daemon: pid {} {} session {} started {}",
        pid,
        if alive { "running" } else { "stopped" },
        state
            .get_str("session_dir")
            .unwrap_or("(unknown)"),
        state.get_num("started_at").map(|n| n as u64).unwrap_or(0)
    );
    if let Ok(status) = read_json(&status_file()) {
        if let Some(final_text) = status.get_str("final") {
            if !final_text.is_empty() {
                out.push_str(&format!("\nresult: {}", final_text));
            }
        }
        if let Some(err) = status.get_str("error") {
            if !err.is_empty() {
                out.push_str(&format!("\nerror: {}", err));
            }
        }
        if let Some(st) = status.get_str("state") {
            if !st.is_empty() {
                out.push_str(&format!("\nstate: {}", st));
            }
        }
    } else if !alive {
        out.push_str("\n(no status written)");
    }
    Ok(out)
}

pub fn stop() -> Result<String, String> {
    let state = match read_json(&daemon_file()) {
        Ok(v) => v,
        Err(_) => return Ok("no daemon running".to_string()),
    };
    let pid = state.get_num("pid").map(|n| n as u32).unwrap_or(0);
    let Some(start_ticks) = state.get_num("start_ticks").map(|n| n as u64) else {
        if pid_alive(pid) {
            return Err(format!(
                "cannot safely stop legacy daemon pid {pid} without its recorded process identity"
            ));
        }
        let _ = fs::remove_file(daemon_file());
        return Ok("daemon not running (stale state cleared)".to_string());
    };
    if !pid_alive(pid) || pid_start_ticks(pid) != Some(start_ticks) {
        let _ = fs::remove_file(daemon_file());
        return Ok("daemon not running (stale state cleared)".to_string());
    }
    let grp_status = Command::new("kill")
        .args(["-TERM", "--"])
        .arg(format!("-{pid}"))
        .status();
    let ok = grp_status.map(|s| s.success()).unwrap_or(false)
        || Command::new("kill")
            .arg("-TERM")
            .arg(pid.to_string())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
    if !ok {
        return Err(format!("kill -TERM {} failed", pid));
    }
    let _ = fs::remove_file(daemon_file());
    Ok(format!("daemon stopped (pid {})", pid))
}

pub fn child_run(args: &[String]) -> Result<(), String> {
    // Parse the --daemon-child flag set written by start().
    let mut cfg = Config::from_env();
    let mut explicit_loop = agent::env_var("LOOP_MODE").is_some();
    let mut explicit_effort = agent::env_var("REASONING_EFFORT").is_some();
    let mut status_path: Option<PathBuf> = None;
    let mut task: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        let next = |i: &mut usize| -> Option<String> {
            *i += 1;
            args.get(*i).cloned()
        };
        match a.as_str() {
            "--status-file" => status_path = next(&mut i).map(PathBuf::from),
            "--workdir" => {
                if let Some(v) = next(&mut i) {
                    cfg.workdir = PathBuf::from(v);
                }
            }
            "--session" => {
                if let Some(v) = next(&mut i) {
                    cfg.session_dir = Some(PathBuf::from(v));
                }
            }
            "--base-url" => {
                if let Some(v) = next(&mut i) {
                    cfg.base_url = v;
                }
            }
            "--model" => {
                if let Some(v) = next(&mut i) {
                    cfg.model = v;
                }
            }
            "--reasoning-effort" => {
                if let Some(v) = next(&mut i) {
                    cfg.reasoning_effort = v;
                    explicit_effort = true;
                }
            }
            "--max-turns" => {
                if let Some(v) = next(&mut i) {
                    cfg.max_turns = v.parse().unwrap_or(cfg.max_turns);
                }
            }
            "--temperature" => {
                if let Some(v) = next(&mut i) {
                    cfg.temperature = v.parse().unwrap_or(cfg.temperature);
                }
            }
            "--max-tokens" => {
                if let Some(v) = next(&mut i) {
                    cfg.max_tokens = v.parse().unwrap_or(cfg.max_tokens);
                }
            }
            "--tool-timeout" => {
                if let Some(v) = next(&mut i) {
                    cfg.tool_timeout_secs = v.parse().unwrap_or(cfg.tool_timeout_secs);
                }
            }
            "--context-window" => {
                if let Some(v) = next(&mut i) {
                    cfg.context_window = v.parse().unwrap_or(cfg.context_window);
                }
            }
            "--slots" => {
                if let Some(v) = next(&mut i) {
                    cfg.server_slots = v.parse().unwrap_or(cfg.server_slots);
                }
            }
            "--compact-threshold" => {
                if let Some(v) = next(&mut i) {
                    cfg.compact_threshold = v.parse().unwrap_or(cfg.compact_threshold);
                }
            }
            "--compact-keep" => {
                if let Some(v) = next(&mut i) {
                    cfg.compact_keep = v.parse().unwrap_or(cfg.compact_keep);
                }
            }
            "--max-output" => {
                if let Some(v) = next(&mut i) {
                    cfg.max_output_chars = v.parse().unwrap_or(cfg.max_output_chars);
                }
            }
            "--no-compact" => cfg.compact = false,
            "--allow-destructive" => cfg.allow_destructive = true,
            "--loop" => {
                if let Some(v) = next(&mut i) {
                    if let Some(m) = agent::LoopMode::parse_opt(&v) {
                        cfg.loop_cfg.mode = m;
                        explicit_loop = true;
                    }
                }
            }
            "--loop-passes" => {
                if let Some(v) = next(&mut i) {
                    if let Ok(n) = v.parse::<usize>() {
                        cfg.loop_cfg.max_passes = n.clamp(2, 5);
                    }
                }
            }
            "--verify-cmd" => {
                if let Some(v) = next(&mut i) {
                    cfg.loop_cfg.verify_cmd = v;
                }
            }
            "--task" => {
                if let Some(v) = next(&mut i) {
                    task = Some(v);
                }
            }
            "--" => {
                let rest = &args[i + 1..];
                if !rest.is_empty() {
                    task = Some(rest.join(" "));
                }
                break;
            }
            _ if a.starts_with("--") => {}
            _ => match task {
                Some(ref mut prev) => {
                    prev.push(' ');
                    prev.push_str(a);
                }
                None => task = Some(a.clone()),
            },
        }
        i += 1;
    }
    let task = task.ok_or_else(|| "daemon child: no task".to_string())?;
    let session_dir = cfg
        .session_dir
        .clone()
        .unwrap_or_else(|| agent::new_session_dir(None));
    cfg.workdir = fs::canonicalize(&cfg.workdir).unwrap_or(cfg.workdir);
    agent::apply_project_config(&mut cfg, explicit_loop, explicit_effort);
    cfg.session_dir = Some(session_dir.clone());
    let transcript_path = session_dir.join("transcript.json");
    let _writer = agent::session_writer(&cfg)?;
    let initial = agent::load_or_init_messages_for_config(&transcript_path, &cfg, task, false, false);
    let final_text = std::sync::Mutex::new(Option::<String>::None);
    let error = std::sync::Mutex::new(Option::<String>::None);
    let result = agent::run_agent_with_loop(&cfg, initial, &|ev: &AgentEvent| {
        match ev {
            AgentEvent::Final { text } => {
                *final_text.lock().unwrap_or_else(|e| e.into_inner()) = Some(text.clone())
            }
            AgentEvent::Error { message } => {
                *error.lock().unwrap_or_else(|e| e.into_inner()) = Some(message.clone())
            }
            AgentEvent::ToolCall { n, name, command } => {
                eprintln!("daemon: {} (turn {}): {}", name, n, command);
            }
            AgentEvent::SubagentProgress { role, detail } => {
                eprintln!("daemon: [{role}] {detail}");
            }
            AgentEvent::LoopProgress { mode, pass, total, detail } => {
                eprintln!("daemon: [pass {mode} {pass}/{total}] {detail}");
            }
            _ => {}
        }
    }, agent::AgentHooks::default());
    let final_val = final_text.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let error_val = error.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let (state, out) = match result {
        Ok(()) => {
            let text = final_val.clone().unwrap_or_default();
            ("done", format!("result: {}", text))
        }
        Err(e) => {
            let message = error_val.clone().unwrap_or(e);
            ("error", format!("error: {}", message))
        }
    };
    if let Some(path) = status_path {
        let value = obj(vec![
            ("state", Value::Str(state.into())),
            ("final", Value::Str(final_val.unwrap_or_default())),
            ("error", Value::Str(error_val.unwrap_or_default())),
            ("finished_at", Value::Num(now_secs() as f64)),
        ]);
        let _ = write_json(&path, &value);
    }
    println!("{}", out);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::parse_proc_start_ticks;

    #[test]
    fn parses_start_ticks_after_a_command_name_with_parentheses() {
        let mut fields = vec!["S".to_string()];
        fields.extend((4..=21).map(|n| n.to_string()));
        fields.push("987654".to_string());
        let stat = format!("123 (folk command ) detail) {}", fields.join(" "));

        assert_eq!(parse_proc_start_ticks(&stat), Some(987654));
    }
}

