mod attachments;
mod bash;
mod chat;
mod edit;
mod loops;
mod models;
mod oracle;
mod plan;
mod project;
mod prompt;
mod repomap;
mod session;
mod tools;
mod transcript;

pub use attachments::{
    base64_encode, build_user_message, content_text_only, count_message_images, detect_image_mime,
    expand_file_mentions, extract_display_parts, message_display_line, png_dimensions,
    prepare_file_attachment, save_image_bytes, Attachment, AttachmentKind,
};
pub use bash::{detect_destructive_bash, run_bash_streaming, run_bash_with_code, DestructiveCommand};
pub use chat::{is_local_url, TurnTimings};
pub use edit::{apply_edit_file, edit_file_tool_def};
pub use loops::{
    command_exists, detect_project_check_label, detect_verify_cmd, detect_verify_spec,
    detect_verify_specs, effective_verify_summary, format_check_labels, run_agent_with_loop,
    LoopConfig, LoopMode, VerifySpec,
};
pub use project::{
    apply_project_config, expand_custom_command, load_custom_commands, load_custom_commands_from,
    load_project_config, normalize_reasoning_effort, parse_verify_cmd_value, short_verify_label,
    CustomCommand, ProjectConfig, PROJECT_CONFIG_FILE,
};
pub use models::{
    basalt_control, detect_model, fetch_health_timeout, fetch_models, fetch_models_timeout,
    fetch_models_with_key, find_basalt_bin, parse_health, parse_models, start_local_basalt,
    stop_local_basalt, ModelInfo, ServerHealth,
};
pub use oracle::{
    append_oracle_exchange, build_oracle_plan_question, format_oracle_model_variant,
    parse_oracle_plan_steps, probe_opencode, run_oracle, split_oracle_model_variant,
    OpenCodeAgentInfo, OpenCodeCatalog, OpenCodeModelInfo, OracleConfig, OracleRequest,
};
pub use plan::{
    clear_completed_plan, load_plan, load_roles, plan_path, plan_summary_line, save_plan,
};
pub use prompt::{
    estimate_tokens, estimate_wire_tokens, initial_messages, load_or_init_messages,
    load_or_init_messages_for_config, load_or_init_messages_with_attachments,
    load_project_instructions, load_transcript_file, system_message, system_message_for_workdir,
    system_message_with_options, system_prompt, system_prompt_with_options, user_message,
    COMPACTION_BRIDGE_ACK,
};
pub use repomap::build_repo_map;
pub use session::{
    append_run_metric, append_run_metric_to, env_var, folk_home_dir, legacy_minag_dir,
    new_session_dir, resolve_window, RunMetric,
};
pub use tools::{
    context_breakdown, handle_widget_tool, handle_widget_tool_for_project, load_custom_widgets,
    parse_tool_args_lenient, parse_tool_args_lenient_tracked, save_custom_widgets, widget_slug,
    widgets_for_project, widgets_path, ContextBreakdown,
};
pub use transcript::compact_messages;

/// Qwen4 on the local Basalt endpoint (8082) is the default target; every
/// surface starts from `Config::default()` / `Config::from_env()` so the
/// defaults can never drift between CLI, GUI, ACP, MCP, web and daemon.
pub const DEFAULT_BASE_URL: &str = "http://127.0.0.1:8082/v1";
pub const DEFAULT_MODEL: &str = "Qwen4-35B-A3B";
/// Reasoning models (e.g. Qwen4-35B) routinely burn >4k tokens
/// thinking on non-trivial tasks, so default to 16,384.
pub const DEFAULT_MAX_TOKENS: usize = 16_384;
const MAX_PARALLEL_SUBAGENTS: usize = 3;

use crate::agent::bash::run_bash_streaming as run_bash_streaming_inner;
use crate::agent::chat::{active_tool_schema_tokens, chat_with_tools};
use crate::agent::plan::load_roles as load_roles_inner;
use crate::agent::plan::plan_summary_line as plan_summary_line_inner;
use crate::agent::prompt::subagent_system_prompt;
use crate::agent::session::resolve_window as resolve_window_inner;
use crate::agent::tools::{
    handle_context_prune, handle_widget_tool_for_project as handle_widget_tool_inner,
    prunable_stats,
};
use crate::agent::transcript::{compact, fnv1a64, write_transcript};
use crate::http::{parse_base_url, CANCELLED_ERR};
use crate::json::Value;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone)]
pub struct Config {
    pub base_url: String,
    pub model: String,
    pub api_key: String,
    pub workdir: PathBuf,
    pub context_window: usize, // 0 = auto-detect
    pub tool_timeout_secs: u64,
    pub max_turns: usize,
    pub temperature: f64,
    /// Sent as `reasoning_effort` when non-empty (Qwen4: none/low/high/xhigh).
    /// Empty means "omit the field" so servers without the knob keep their own
    /// default.
    pub reasoning_effort: String,
    pub max_tokens: usize,
    pub compact: bool,
    pub compact_threshold: usize, // 0 = auto
    pub compact_keep: usize,      // 0 = auto
    pub max_output_chars: usize,
    pub session_dir: Option<PathBuf>,
    pub stream: bool,
    /// Optional llama.cpp/Basalt slot id (`>= 0` sends `id_slot` for KV affinity).
    pub slot_id: i32,
    /// Sparse frontier advisor configuration (OpenCode CLI).
    pub oracle: OracleConfig,
    /// Optional iterative loop mode (`Off | Auto | Refine | Deep | Verify | Race`).
    pub loop_cfg: LoopConfig,
    /// When true, bypasses the narrow destructive-bash confirmation gate.
    pub allow_destructive: bool,
    /// delegate-tool nesting depth; subagents stop delegating at 1
    pub depth: usize,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            base_url: DEFAULT_BASE_URL.to_string(),
            model: DEFAULT_MODEL.to_string(),
            api_key: String::new(),
            workdir: PathBuf::from("."),
            context_window: 0,
            tool_timeout_secs: 120,
            max_turns: 50,
            temperature: 0.2,
            reasoning_effort: String::new(),
            max_tokens: DEFAULT_MAX_TOKENS,
            compact: true,
            compact_threshold: 0,
            compact_keep: 0,
            max_output_chars: 20_000,
            session_dir: None,
            stream: true,
            slot_id: -1,
            oracle: OracleConfig::default(),
            loop_cfg: LoopConfig::default(),
            allow_destructive: false,
            depth: 0,
        }
    }
}

impl Config {
    /// Defaults + `FOLK_*` environment overrides (falling back to `MINAG_*`).
    pub fn from_env() -> Self {
        let mut c = Config::default();
        if let Some(v) = env_var("BASE_URL") {
            if !v.trim().is_empty() {
                c.base_url = v;
            }
        }
        if let Some(v) = env_var("MODEL") {
            if !v.trim().is_empty() {
                c.model = v;
            }
        }
        if let Some(v) = env_var("API_KEY") {
            c.api_key = v.trim().to_string();
        }
        if let Some(v) = env_var("REASONING_EFFORT") {
            c.reasoning_effort = v.trim().to_string();
        }
        if let Some(v) = env_var("WORKDIR") {
            if !v.trim().is_empty() {
                c.workdir = PathBuf::from(v);
            }
        }
        if let Some(v) = env_var("MAX_TURNS") {
            match v.trim().parse::<usize>() {
                Ok(n) => c.max_turns = n.max(1),
                Err(_) => eprintln!("folk: ignoring invalid MAX_TURNS={v:?}"),
            }
        }
        if let Some(v) = env_var("TEMPERATURE") {
            match v.trim().parse::<f64>() {
                Ok(n) if n.is_finite() && (0.0..=2.0).contains(&n) => c.temperature = n,
                _ => eprintln!("folk: ignoring invalid TEMPERATURE={v:?}"),
            }
        }
        if let Some(v) = env_var("MAX_TOKENS") {
            match v.trim().parse::<usize>() {
                Ok(n) if n > 0 => c.max_tokens = n,
                _ => eprintln!("folk: ignoring invalid MAX_TOKENS={v:?}"),
            }
        }
        if let Some(v) = env_var("TOOL_TIMEOUT") {
            match v.trim().parse::<u64>() {
                Ok(n) if n > 0 => c.tool_timeout_secs = n,
                _ => eprintln!("folk: ignoring invalid TOOL_TIMEOUT={v:?}"),
            }
        }
        if let Some(v) = env_var("MAX_OUTPUT") {
            match v.trim().parse::<usize>() {
                Ok(n) if n > 0 => c.max_output_chars = n,
                _ => eprintln!("folk: ignoring invalid MAX_OUTPUT={v:?}"),
            }
        }
        if let Some(v) = env_var("NO_COMPACT") {
            c.compact = !(v == "1" || v.eq_ignore_ascii_case("true"));
        }
        if let Some(v) = env_var("SLOT_ID") {
            if let Ok(n) = v.trim().parse::<i32>() {
                c.slot_id = n;
            }
        }
        if let Some(v) = env_var("ORACLE_MODE") {
            let m = v.trim().to_ascii_lowercase();
            if matches!(m.as_str(), "off" | "confirm" | "auto") {
                c.oracle.mode = m;
            }
        }
        if let Some(v) = env_var("ORACLE_MODEL") {
            c.oracle.model = v.trim().to_string();
        }
        if let Some(v) = env_var("ORACLE_AGENT") {
            c.oracle.agent = v.trim().to_string();
        }
        if let Some(v) = env_var("ORACLE_MAX_CALLS") {
            if let Ok(n) = v.trim().parse::<usize>() {
                c.oracle.max_calls = n.clamp(1, 20);
            }
        }
        if let Some(v) = env_var("LOOP_MODE") {
            if let Some(m) = LoopMode::parse_opt(&v) {
                c.loop_cfg.mode = m;
            }
        }
        if let Some(v) = env_var("LOOP_PASSES") {
            if let Ok(n) = v.trim().parse::<usize>() {
                c.loop_cfg.max_passes = n.clamp(2, 5);
            }
        }
        if let Some(v) = env_var("LOOP_VERIFY_CMD") {
            c.loop_cfg.verify_cmd = v.trim().to_string();
        }
        c
    }
}

#[derive(Clone, Debug)]
pub struct UserQuestionOption {
    pub label: String,
    pub description: String,
}

#[derive(Clone, Debug)]
pub struct UserQuestionRequest {
    pub header: String,
    pub question: String,
    pub options: Vec<UserQuestionOption>,
    pub multi_select: bool,
}

#[derive(Default)]
pub struct AgentHooks {
    pub cancel: Option<Arc<AtomicBool>>,
    pub steer_rx: Option<Receiver<String>>,
    pub confirm_oracle: Option<Arc<dyn Fn(OracleRequest) -> bool + Send + Sync>>,
    pub confirm_bash: Option<Arc<dyn Fn(DestructiveCommand) -> bool + Send + Sync>>,
    pub ask_user: Option<Arc<dyn Fn(UserQuestionRequest) -> Result<String, String> + Send + Sync>>,
}

#[derive(Clone)]
pub enum AgentEvent {
    Delta { text: String },
    Reasoning { text: String },
    Compaction { ok: bool, detail: String },
    Turn {
        n: usize,
        context_tokens: usize,
        prompt_tokens: usize,
        completion_tokens: usize,
        elapsed_secs: u64,
        timings: TurnTimings,
    },
    ToolCall { n: usize, name: String, command: String },
    ToolOutputChunk { n: usize, chunk: String },
    ToolResult { n: usize, output: String },
    SubagentProgress { role: String, detail: String },
    Steer { text: String },
    Oracle { kind: String, model: String, summary: String, elapsed_secs: u64 },
    LoopProgress { mode: String, pass: usize, total: usize, detail: String },
    Final { text: String },
    Error { message: String },
}

fn one_line(s: &str, max_chars: usize) -> String {
    let flat = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max_chars {
        flat
    } else {
        let kept: String = flat.chars().take(max_chars).collect();
        format!("{kept}…")
    }
}

fn effective_context_tokens(
    messages: &[Value],
    last_prompt_tokens: usize,
    msgs_at_last_usage: usize,
    tool_schema_tokens: usize,
) -> usize {
    if last_prompt_tokens > 0 && msgs_at_last_usage <= messages.len() {
        last_prompt_tokens + estimate_tokens(&messages[msgs_at_last_usage..])
    } else {
        estimate_wire_tokens(messages, tool_schema_tokens)
    }
}

/// Detect external / model edits to `transcript.json`. Returns
/// `Some(Some(new_msgs))` on valid edit, `Some(None)` on unreadable/invalid edit
/// (updates `last_sig` to avoid repeating errors), or `None` if unchanged.
fn check_transcript_edit(
    cfg: &Config,
    last_sig: &mut Option<(u64, usize)>,
) -> Option<Option<Vec<Value>>> {
    let prev = (*last_sig)?;
    let path = cfg.session_dir.as_ref()?.join("transcript.json");
    let raw = fs::read(&path).ok()?;
    let cur_sig = (fnv1a64(&raw), raw.len());
    if cur_sig == prev {
        return None;
    }
    *last_sig = Some(cur_sig);
    let text = std::str::from_utf8(&raw).ok()?;
    let mut parsed = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let Ok(v) = crate::json::parse(line) else {
            return Some(None);
        };
        let Some(role) = v.get_str("role") else {
            return Some(None);
        };
        if !matches!(role, "system" | "user" | "assistant" | "tool") {
            return Some(None);
        }
        parsed.push(v);
    }
    if parsed.is_empty() {
        return Some(None);
    }
    Some(Some(parsed))
}

fn run_subagent(
    cfg: &Config,
    role: &str,
    task: &str,
    effort_override: Option<&str>,
    use_worktree: bool,
    window: usize,
    cancel: Option<Arc<AtomicBool>>,
    parent_event: &(dyn Fn(&AgentEvent) + Sync),
) -> (String, usize, usize) {
    static SUB_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let seq = SUB_SEQ.fetch_add(1, Ordering::Relaxed);
    let purpose = load_roles_inner()
        .into_iter()
        .find(|(n, _)| n == role)
        .map(|(_, p)| p)
        .unwrap_or_else(|| "complete the task independently".to_string());
    let mut sub = cfg.clone();
    sub.depth = cfg.depth + 1;
    // Cap subagents to a focused turn budget so a runaway child cannot burn
    // 50 turns and die empty-handed; the trailer nudges wrap-up at turn N-2.
    sub.max_turns = cfg.max_turns.clamp(1, 20);
    // reuse the parent's resolved context window instead of probing again
    sub.context_window = window;
    // Per-role reasoning effort: explicit override wins; otherwise downgrade
    // read-only scout/researcher loops from high/xhigh to low for throughput.
    if let Some(eff) = effort_override.map(str::trim).filter(|s| !s.is_empty()) {
        sub.reasoning_effort = if eff.eq_ignore_ascii_case("none") {
            "low".to_string()
        } else {
            eff.to_string()
        };
    } else if matches!(role, "scout" | "researcher")
        && matches!(sub.reasoning_effort.as_str(), "high" | "xhigh")
    {
        sub.reasoning_effort = "low".to_string();
    }
    sub.session_dir = cfg.session_dir.as_ref().map(|d| {
        d.join(format!(
            "sub-{}-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis(),
            seq
        ))
    });
    let created_wt: Option<PathBuf> = if use_worktree {
        let base_dir = cfg
            .session_dir
            .clone()
            .unwrap_or_else(|| std::env::temp_dir().join(format!("folk-wt-{}", std::process::id())));
        let wt_dir = base_dir.join(format!("wt-{seq}"));
        let in_git = Command::new("git")
            .arg("-C")
            .arg(&cfg.workdir)
            .args(["rev-parse", "--is-inside-work-tree"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if in_git {
            let _ = fs::create_dir_all(&base_dir);
            let added = Command::new("git")
                .arg("-C")
                .arg(&cfg.workdir)
                .args(["worktree", "add", "--detach"])
                .arg(&wt_dir)
                .arg("HEAD")
                .stdin(Stdio::null())
                .output();
            match added {
                Ok(o) if o.status.success() => {
                    sub.workdir = wt_dir.clone();
                    Some(wt_dir)
                }
                _ => None,
            }
        } else {
            None
        }
    } else {
        None
    };
    let sys = subagent_system_prompt(role, &purpose);
    let initial = vec![
        Value::obj(vec![
            ("role".into(), Value::str("system")),
            ("content".into(), Value::str(sys)),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str(task.to_string())),
        ]),
    ];
    let wt_note = if created_wt.is_some() { " [worktree]" } else { "" };
    parent_event(&AgentEvent::SubagentProgress {
        role: role.to_string(),
        detail: format!("started{wt_note}: {}", one_line(task, 80)),
    });
    let final_text: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));
    let sink = final_text.clone();
    let child_usage: Arc<Mutex<(usize, usize)>> = Arc::new(Mutex::new((0, 0)));
    let usage_sink = child_usage.clone();
    let role_owned = role.to_string();
    let on_child = |ev: &AgentEvent| match ev {
        AgentEvent::Turn {
            prompt_tokens,
            completion_tokens,
            ..
        } => {
            *usage_sink.lock().unwrap_or_else(|e| e.into_inner()) =
                (*prompt_tokens, *completion_tokens);
        }
        AgentEvent::ToolCall { name, command, .. } => {
            parent_event(&AgentEvent::SubagentProgress {
                role: role_owned.clone(),
                detail: format!("{name}: {}", one_line(command, 100)),
            });
        }
        AgentEvent::Final { text } => {
            *sink.lock().unwrap_or_else(|e| e.into_inner()) = text.clone();
            parent_event(&AgentEvent::SubagentProgress {
                role: role_owned.clone(),
                detail: "done".to_string(),
            });
        }
        AgentEvent::Error { message } => {
            parent_event(&AgentEvent::SubagentProgress {
                role: role_owned.clone(),
                detail: format!("error: {}", one_line(message, 100)),
            });
        }
        _ => {}
    };
    let mut reply = match run_agent_with_cancel(&sub, initial, &on_child, cancel) {
        Ok(()) => {
            let t = final_text.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if t.trim().is_empty() {
                "(subagent produced no reply)".to_string()
            } else {
                t
            }
        }
        Err(e) => format!("subagent failed: {}", e),
    };
    if let Some(wt_dir) = created_wt {
        let status = Command::new("git")
            .arg("-C")
            .arg(&wt_dir)
            .args(["status", "--short"])
            .stdin(Stdio::null())
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        if status.is_empty() {
            let _ = Command::new("git")
                .arg("-C")
                .arg(&cfg.workdir)
                .args(["worktree", "remove", "--force"])
                .arg(&wt_dir)
                .stdin(Stdio::null())
                .output();
            let _ = Command::new("git")
                .arg("-C")
                .arg(&cfg.workdir)
                .args(["worktree", "prune"])
                .stdin(Stdio::null())
                .output();
        } else {
            let _ = Command::new("git")
                .arg("-C")
                .arg(&wt_dir)
                .args(["add", "-N", "."])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            let diff = Command::new("git")
                .arg("-C")
                .arg(&wt_dir)
                .args(["diff", "HEAD"])
                .stdin(Stdio::null())
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
                .unwrap_or_default();
            let capped_diff = crate::agent::bash::truncate_middle(&diff, 12_000, None);
            reply.push_str(&format!(
                "\n\n[worktree kept: {}]\nstatus:\n{}\n{}",
                wt_dir.display(),
                status,
                if capped_diff.trim().is_empty() {
                    String::new()
                } else {
                    format!("diff:\n{capped_diff}")
                }
            ));
        }
    }
    let (cin, cout) = *child_usage.lock().unwrap_or_else(|e| e.into_inner());
    (reply, cin, cout)
}

/// Drop the oldest complete conversation group (everything from index 1 up to
/// the next `user` message) when compaction failed.
fn drop_oldest_turn_group(messages: &mut Vec<Value>) -> bool {
    if messages.len() <= 2 {
        return false;
    }
    let mut end = None;
    for i in 2..messages.len() {
        if messages[i].get_str("role") == Some("user") {
            end = Some(i);
            break;
        }
    }
    let Some(end) = end else { return false };
    messages.drain(1..end);
    true
}

pub fn run_agent(
    cfg: &Config,
    initial: Vec<Value>,
    on_event: &(dyn Fn(&AgentEvent) + Sync),
) -> Result<(), String> {
    run_agent_with_hooks(cfg, initial, on_event, AgentHooks::default())
}

/// Same loop, but polls `cancel` throughout HTTP streams, bash execution,
/// turn boundaries, and before each tool call.
pub fn run_agent_with_cancel(
    cfg: &Config,
    initial: Vec<Value>,
    on_event: &(dyn Fn(&AgentEvent) + Sync),
    cancel: Option<Arc<AtomicBool>>,
) -> Result<(), String> {
    run_agent_with_hooks(
        cfg,
        initial,
        on_event,
        AgentHooks {
            cancel,
            ..AgentHooks::default()
        },
    )
}

/// Returns `true` only for clearly read-only shell inspection commands so
/// high-effort sessions can adaptively downshift to `"low"` (never `"none"`)
/// during routine reconnaissance turns.
fn is_readonly_inspection_cmd(cmd: &str) -> bool {
    let trimmed = cmd.trim();
    if trimmed.is_empty() {
        return false;
    }
    let low = trimmed.to_ascii_lowercase();
    for forbidden in [
        ">",
        "$(",
        "`",
        "-delete",
        "xargs",
        "sed -i",
        "rm ",
        " rm",
        ";rm",
        "|rm",
        "dd ",
        "mv ",
        "cp ",
        "mkdir ",
        "touch ",
        "chmod ",
        "chown ",
        "tee ",
        "python",
        "cargo ",
        "npm ",
        "go ",
        "git commit",
        "git checkout",
        "git reset",
        "git apply",
        "git add",
        "git restore",
    ] {
        if low.contains(forbidden) {
            return false;
        }
    }
    let mut parts = trimmed.split_whitespace();
    let Some(head) = parts.next() else {
        return false;
    };
    if head == "git" {
        return matches!(
            parts.next(),
            Some("status" | "diff" | "log" | "show" | "rev-parse" | "ls-files")
        );
    }
    matches!(
        head,
        "ls" | "cat"
            | "head"
            | "tail"
            | "sed"
            | "grep"
            | "rg"
            | "find"
            | "wc"
            | "stat"
            | "file"
            | "sha256sum"
            | "pdftotext"
            | "pwd"
            | "which"
            | "tree"
    )
}

fn is_transient_chat_err(err: &str) -> bool {
    let low = err.to_ascii_lowercase();
    if low.contains("repetition loop") {
        return false;
    }
    if let Some(rest) = err.strip_prefix("HTTP ") {
        if let Some(code_str) = rest.split(':').next() {
            if let Ok(code) = code_str.trim().parse::<u16>() {
                return code == 429 || (500..600).contains(&code);
            }
        }
    }
    low.contains("connection refused")
        || low.contains("connection reset")
        || low.contains("broken pipe")
        || low.contains("timed out")
        || low.contains("unexpected eof")
        || low.contains("server returned no sse events")
}

fn sleep_cancelable(dur: Duration, cancel: Option<&AtomicBool>) -> bool {
    let deadline = Instant::now() + dur;
    while Instant::now() < deadline {
        if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
            return true;
        }
        let rem = deadline.saturating_duration_since(Instant::now());
        std::thread::sleep(rem.min(Duration::from_millis(100)));
    }
    cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false)
}

/// Adaptive per-turn thinking effort with a hard floor of `"low"` (never `"none"`).
pub(crate) fn effective_turn_effort(
    base_effort: &str,
    turn: usize,
    prev_readonly: bool,
    prev_had_error: bool,
) -> String {
    let eff = base_effort.trim();
    if eff.eq_ignore_ascii_case("none") {
        return "low".to_string();
    }
    if turn >= 2
        && prev_readonly
        && !prev_had_error
        && matches!(eff, "high" | "xhigh")
    {
        return "low".to_string();
    }
    eff.to_string()
}

pub fn run_agent_with_hooks(
    cfg: &Config,
    initial: Vec<Value>,
    on_event: &(dyn Fn(&AgentEvent) + Sync),
    hooks: AgentHooks,
) -> Result<(), String> {
    fn stopped(cancel: &Option<Arc<AtomicBool>>) -> bool {
        cancel
            .as_ref()
            .map(|c| c.load(Ordering::Relaxed))
            .unwrap_or(false)
    }
    let cancel = hooks.cancel;
    let steer_rx = hooks.steer_rx;
    let confirm_oracle = hooks.confirm_oracle;
    let confirm_bash = hooks.confirm_bash;
    let ask_user = hooks.ask_user;
    let include_oracle = cfg.depth == 0 && cfg.oracle.is_enabled();
    let include_ask_user = cfg.depth == 0 && ask_user.is_some();

    let api_key = (!cfg.api_key.trim().is_empty()).then(|| cfg.api_key.trim().to_string());
    let client = parse_base_url(&cfg.base_url)
        .map_err(|e| format!("bad --base-url: {}", e))?
        .with_api_key(api_key);
    if cfg.depth == 0 {
        clear_completed_plan(cfg);
    }
    let max_turns = cfg.max_turns.max(1);
    let window = resolve_window_inner(&client, cfg).max(4096);
    let safe_max_tokens = cfg.max_tokens.clamp(256, (window / 2).max(1024));
    let threshold = if cfg.compact_threshold > 0 {
        cfg.compact_threshold.clamp(1024, window.saturating_sub(1024).max(1024))
    } else if window > 20000 {
        window - safe_max_tokens.min(16384)
    } else {
        (window * 3 / 4).max(1024)
    };
    let tool_schema_tokens = active_tool_schema_tokens(cfg.depth, include_oracle, include_ask_user);

    let mut messages = initial;
    let started = Instant::now();
    let mut total_in = 0usize;
    let mut total_out = 0usize;
    let mut subagent_in = 0usize;
    let mut subagent_out = 0usize;
    let mut last_prompt_tokens = 0usize;
    let mut msgs_at_last_usage = 0usize;
    let mut last_written_sig: Option<(u64, usize)> = None;
    let mut pending_edit_note: Option<String> = None;
    let mut oracle_calls = 0usize;
    let mut edits_count = 0usize;
    let mut edit_fails = 0usize;
    let mut bash_calls = 0usize;
    let mut bash_blocked = 0usize;
    let mut json_repairs = 0usize;
    let mut last_kv_hit_pct: Option<usize> = None;
    let mut last_decode_tps: f64 = 0.0;
    let mut recent_calls: Vec<(String, String, bool)> = Vec::new();
    let mut prev_turn_readonly = false;
    let mut prev_turn_had_error = false;
    let mut retried_repetition = false;
    let emit_metric = |outcome: &str,
                       turns: usize,
                       total_in: usize,
                       total_out: usize,
                       sub_in: usize,
                       sub_out: usize,
                       edits: usize,
                       edit_fails: usize,
                       bash_calls: usize,
                       bash_blocked: usize,
                       json_repairs: usize,
                       oracle_calls: usize,
                       kv_hit_pct: Option<usize>,
                       decode_tps: f64| {
        if cfg.depth == 0 {
            let session_id = cfg
                .session_dir
                .as_ref()
                .and_then(|d| d.file_name())
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string();
            append_run_metric(&RunMetric {
                session_id,
                project: cfg.workdir.to_string_lossy().to_string(),
                outcome: outcome.to_string(),
                model: cfg.model.clone(),
                effort: cfg.reasoning_effort.clone(),
                loop_mode: cfg.loop_cfg.mode.as_str().to_string(),
                turns,
                edits,
                edit_fails,
                bash_calls,
                bash_blocked,
                json_repairs,
                oracle_calls,
                prompt_tokens: total_in,
                completion_tokens: total_out,
                subagent_prompt_tokens: sub_in,
                subagent_completion_tokens: sub_out,
                elapsed_secs: started.elapsed().as_secs(),
                kv_hit_pct,
                decode_tps,
                ok: outcome == "ok",
            });
        }
    };

    for turn in 1..=max_turns {
        if stopped(&cancel) {
            emit_metric(
                "cancelled",
                turn.saturating_sub(1),
                total_in,
                total_out,
                subagent_in,
                subagent_out,
                edits_count,
                edit_fails,
                bash_calls,
                bash_blocked,
                json_repairs,
                oracle_calls,
                last_kv_hit_pct,
                last_decode_tps,
            );
            let _ = write_transcript(cfg, &messages);
            return Ok(());
        }
        // Reload transcript.json if edited externally since our last write.
        if turn > 1 {
            match check_transcript_edit(cfg, &mut last_written_sig) {
                Some(Some(edited)) => {
                    messages = edited;
                    last_prompt_tokens = 0;
                    msgs_at_last_usage = 0;
                    on_event(&AgentEvent::Compaction {
                        ok: true,
                        detail: "adopted edited transcript.json".into(),
                    });
                }
                Some(None) => {
                    pending_edit_note = Some(
                        "[harness: ignored invalid edit to transcript.json; keeping prior history]"
                            .into(),
                    );
                }
                None => {}
            }
        }
        let est_ctx = effective_context_tokens(
            &messages,
            last_prompt_tokens,
            msgs_at_last_usage,
            tool_schema_tokens,
        );
        if cfg.compact && est_ctx > threshold {
            let (auto_n, auto_chars) =
                crate::agent::tools::auto_prune_stale_tool_outputs(&mut messages, 2, 2400);
            if auto_n > 0 {
                last_prompt_tokens = 0;
                msgs_at_last_usage = 0;
                on_event(&AgentEvent::Compaction {
                    ok: true,
                    detail: format!(
                        "auto-pruned {auto_n} stale tool output{} (~{} tok saved)",
                        if auto_n == 1 { "" } else { "s" },
                        auto_chars / 4
                    ),
                });
            }
            let est_after_prune =
                effective_context_tokens(&messages, last_prompt_tokens, msgs_at_last_usage, tool_schema_tokens);
            if est_after_prune > threshold {
                match compact(cfg, &client, &mut messages, window, cancel.as_deref()) {
                    Ok(detail) => {
                        last_prompt_tokens = 0;
                        msgs_at_last_usage = 0;
                        on_event(&AgentEvent::Compaction { ok: true, detail });
                    }
                    Err(e) if e == CANCELLED_ERR => {
                        emit_metric(
                            "cancelled",
                            turn.saturating_sub(1),
                            total_in,
                            total_out,
                            subagent_in,
                            subagent_out,
                            edits_count,
                            edit_fails,
                            bash_calls,
                            bash_blocked,
                            json_repairs,
                            oracle_calls,
                            last_kv_hit_pct,
                            last_decode_tps,
                        );
                        let _ = write_transcript(cfg, &messages);
                        return Ok(());
                    }
                    Err(e) => {
                        on_event(&AgentEvent::Compaction {
                            ok: false,
                            detail: format!("compaction failed: {}; dropping oldest turns", e),
                        });
                        while effective_context_tokens(
                            &messages,
                            last_prompt_tokens,
                            msgs_at_last_usage,
                            tool_schema_tokens,
                        ) > threshold
                            && drop_oldest_turn_group(&mut messages)
                        {
                            last_prompt_tokens = 0;
                            msgs_at_last_usage = 0;
                        }
                    }
                }
            }
        }

        // Keep messages[0] byte-identical across turns so local KV prefix caches
        // stay warm; live plan status rides in the per-turn [harness: ...] trailer.
        let sent_len = messages.len();
        let mut turn_cfg = cfg.clone();
        turn_cfg.max_tokens = safe_max_tokens;
        turn_cfg.reasoning_effort = effective_turn_effort(
            &cfg.reasoning_effort,
            turn,
            prev_turn_readonly,
            prev_turn_had_error,
        );
        let streamed_any = AtomicBool::new(false);
        let on_delta = |t: &str| {
            if !t.is_empty() {
                streamed_any.store(true, Ordering::Relaxed);
            }
            on_event(&AgentEvent::Delta { text: t.to_string() });
        };
        let on_reasoning = |t: &str| {
            if !t.is_empty() {
                streamed_any.store(true, Ordering::Relaxed);
            }
            on_event(&AgentEvent::Reasoning { text: t.to_string() });
        };
        let mut chat_res = None;
        for retry_attempt in 0..=2usize {
            streamed_any.store(false, Ordering::Relaxed);
            let attempt_res = chat_with_tools(
                &client,
                &turn_cfg,
                &messages,
                true,
                include_oracle,
                include_ask_user,
                cancel.as_deref(),
                &on_delta,
                &on_reasoning,
            );
            match attempt_res {
                Err(ref e)
                    if retry_attempt < 2
                        && !streamed_any.load(Ordering::Relaxed)
                        && is_transient_chat_err(e) =>
                {
                    let delay_secs = if retry_attempt == 0 { 1 } else { 3 };
                    on_event(&AgentEvent::Compaction {
                        ok: true,
                        detail: format!(
                            "transient server error ({}); retrying in {delay_secs}s…",
                            one_line(e, 80)
                        ),
                    });
                    if sleep_cancelable(Duration::from_secs(delay_secs), cancel.as_deref()) {
                        chat_res = Some(Err(CANCELLED_ERR.to_string()));
                        break;
                    }
                }
                other => {
                    chat_res = Some(other);
                    break;
                }
            }
        }
        let res = match chat_res.unwrap() {
            Ok(r) => r,
            Err(e) if e == CANCELLED_ERR => {
                emit_metric(
                    "cancelled",
                    turn,
                    total_in,
                    total_out,
                    subagent_in,
                    subagent_out,
                    edits_count,
                    edit_fails,
                    bash_calls,
                    bash_blocked,
                    json_repairs,
                    oracle_calls,
                    last_kv_hit_pct,
                    last_decode_tps,
                );
                let _ = write_transcript(cfg, &messages);
                return Ok(());
            }
            Err(ref e) if e.contains("repetition loop") && !retried_repetition && turn < max_turns => {
                retried_repetition = true;
                on_event(&AgentEvent::Compaction {
                    ok: true,
                    detail: "repetition loop detected; nudging model to recover…".into(),
                });
                messages.push(user_message(
                    "Your previous output started repeating in a loop and was cut short. Stop repeating and either run one specific tool call or write a concise final answer."
                        .to_string(),
                ));
                continue;
            }
            Err(e) => {
                emit_metric(
                    "error",
                    turn,
                    total_in,
                    total_out,
                    subagent_in,
                    subagent_out,
                    edits_count,
                    edit_fails,
                    bash_calls,
                    bash_blocked,
                    json_repairs,
                    oracle_calls,
                    last_kv_hit_pct,
                    last_decode_tps,
                );
                let _ = write_transcript(cfg, &messages);
                on_event(&AgentEvent::Error { message: e.clone() });
                return Err(e);
            }
        };
        total_in += res.prompt_tokens;
        total_out += res.completion_tokens;
        if let Some(r) = res.timings.cache_hit_ratio() {
            last_kv_hit_pct = Some((r * 100.0).round() as usize);
        }
        if res.timings.predicted_per_second > 0.0 {
            last_decode_tps = res.timings.predicted_per_second;
        }
        if res.prompt_tokens > 0 {
            last_prompt_tokens = res.prompt_tokens;
            msgs_at_last_usage = sent_len;
        }
        messages.push(res.message.clone());

        let calls = res
            .message
            .get("tool_calls")
            .and_then(|c| c.as_arr())
            .unwrap_or(&[])
            .to_vec();
        if calls.is_empty() {
            let final_text = res.message.get_str("content").unwrap_or("").to_string();
            if final_text.trim().is_empty() {
                let reasoning_trace = res
                    .message
                    .get_str("reasoning_content")
                    .or_else(|| res.message.get_str("reasoning"))
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if !reasoning_trace.is_empty() || res.finish_reason == "length" {
                    messages.pop();
                    on_event(&AgentEvent::Compaction {
                        ok: true,
                        detail: "model spent turn thinking; requesting final answer…".into(),
                    });
                    let mut finalize_cfg = cfg.clone();
                    finalize_cfg.reasoning_effort = "low".to_string();
                    finalize_cfg.max_tokens = safe_max_tokens.clamp(1024, 6144);
                    let nudge = if reasoning_trace.is_empty() {
                        "Your previous turn hit the token limit before writing a visible reply. Write the concise final answer directly."
                            .to_string()
                    } else {
                        let tail: String = reasoning_trace
                            .chars()
                            .rev()
                            .take(4000)
                            .collect::<String>()
                            .chars()
                            .rev()
                            .collect();
                        format!(
                            "Your previous turn hit the thinking limit before writing a visible reply.\n\nDraft reasoning excerpt:\n{tail}\n\nNow write the concise final answer directly."
                        )
                    };
                    let mut finalize_msgs = messages.clone();
                    finalize_msgs.push(user_message(nudge));
                    match chat_with_tools(
                        &client,
                        &finalize_cfg,
                        &finalize_msgs,
                        false,
                        include_oracle,
                        include_ask_user,
                        cancel.as_deref(),
                        &on_delta,
                        &on_reasoning,
                    ) {
                        Ok(r2) => {
                            let recovered = r2.message.get_str("content").unwrap_or("").to_string();
                            if !recovered.trim().is_empty() {
                                total_in += r2.prompt_tokens;
                                total_out += r2.completion_tokens;
                                if r2.prompt_tokens > 0 {
                                    last_prompt_tokens = r2.prompt_tokens;
                                    msgs_at_last_usage = finalize_msgs.len();
                                }
                                messages.push(r2.message);
                                let ctx_now = effective_context_tokens(
                                    &messages,
                                    last_prompt_tokens,
                                    msgs_at_last_usage,
                                    tool_schema_tokens,
                                );
                                on_event(&AgentEvent::Turn {
                                    n: turn,
                                    context_tokens: ctx_now,
                                    prompt_tokens: total_in,
                                    completion_tokens: total_out,
                                    elapsed_secs: started.elapsed().as_secs(),
                                    timings: r2.timings.clone(),
                                });
                                if let Some(r) = r2.timings.cache_hit_ratio() {
                                    last_kv_hit_pct = Some((r * 100.0).round() as usize);
                                }
                                if r2.timings.predicted_per_second > 0.0 {
                                    last_decode_tps = r2.timings.predicted_per_second;
                                }
                                emit_metric(
                                    "ok",
                                    turn,
                                    total_in,
                                    total_out,
                                    subagent_in,
                                    subagent_out,
                                    edits_count,
                                    edit_fails,
                                    bash_calls,
                                    bash_blocked,
                                    json_repairs,
                                    oracle_calls,
                                    last_kv_hit_pct,
                                    last_decode_tps,
                                );
                                on_event(&AgentEvent::Final { text: recovered });
                                let _ = write_transcript(cfg, &messages);
                                return Ok(());
                            }
                        }
                        Err(e) if e == CANCELLED_ERR => {
                            emit_metric(
                                "cancelled",
                                turn,
                                total_in,
                                total_out,
                                subagent_in,
                                subagent_out,
                                edits_count,
                                edit_fails,
                                bash_calls,
                                bash_blocked,
                                json_repairs,
                                oracle_calls,
                                last_kv_hit_pct,
                                last_decode_tps,
                            );
                            let _ = write_transcript(cfg, &messages);
                            return Ok(());
                        }
                        Err(e) => {
                            emit_metric(
                                "error",
                                turn,
                                total_in,
                                total_out,
                                subagent_in,
                                subagent_out,
                                edits_count,
                                edit_fails,
                                bash_calls,
                                bash_blocked,
                                json_repairs,
                                oracle_calls,
                                last_kv_hit_pct,
                                last_decode_tps,
                            );
                            let _ = write_transcript(cfg, &messages);
                            on_event(&AgentEvent::Error { message: e.clone() });
                            return Err(e);
                        }
                    }
                    messages.push(res.message.clone());
                }
                let msg = if res.finish_reason == "length" {
                    format!(
                        "response hit max_tokens ({}) before finishing — raise max_tokens",
                        safe_max_tokens
                    )
                } else {
                    "model returned an empty reply".to_string()
                };
                emit_metric(
                    "error",
                    turn,
                    total_in,
                    total_out,
                    subagent_in,
                    subagent_out,
                    edits_count,
                    edit_fails,
                    bash_calls,
                    bash_blocked,
                    json_repairs,
                    oracle_calls,
                    last_kv_hit_pct,
                    last_decode_tps,
                );
                on_event(&AgentEvent::Error {
                    message: msg.clone(),
                });
                let _ = write_transcript(cfg, &messages);
                return Err(msg);
            }
            let ctx_now = effective_context_tokens(
                &messages,
                last_prompt_tokens,
                msgs_at_last_usage,
                tool_schema_tokens,
            );
            on_event(&AgentEvent::Turn {
                n: turn,
                context_tokens: ctx_now,
                prompt_tokens: total_in,
                completion_tokens: total_out,
                elapsed_secs: started.elapsed().as_secs(),
                timings: res.timings.clone(),
            });
            emit_metric(
                "ok",
                turn,
                total_in,
                total_out,
                subagent_in,
                subagent_out,
                edits_count,
                edit_fails,
                bash_calls,
                bash_blocked,
                json_repairs,
                oracle_calls,
                last_kv_hit_pct,
                last_decode_tps,
            );
            on_event(&AgentEvent::Final { text: final_text });
            let _ = write_transcript(cfg, &messages);
            return Ok(());
        }

        let eligible_prune_end = sent_len;
        let saved_len_before_turn = sent_len;
        let mut last_tool_msg_idx: Option<usize> = None;
        let mut did_bash = false;
        let mut loop_warning: Option<String> = None;
        let mut turn_all_readonly = !calls.is_empty();
        let mut turn_had_error = false;
        let workdir_str = cfg.workdir.to_string_lossy().to_string();

        for (call_idx, call) in calls.iter().enumerate() {
            if stopped(&cancel) {
                let id = call.get_str("id").unwrap_or("").to_string();
                messages.push(Value::obj(vec![
                    ("role".into(), Value::str("tool")),
                    ("tool_call_id".into(), Value::str(id)),
                    ("content".into(), Value::str("stopped by user")),
                ]));
                last_tool_msg_idx = Some(messages.len() - 1);
                continue;
            }
            let id = call.get_str("id").unwrap_or("").to_string();
            let func = call.get("function");
            let name = func.and_then(|f| f.get_str("name")).unwrap_or("");
            let args_raw = func.and_then(|f| f.get_str("arguments")).unwrap_or("");
            let args = match parse_tool_args_lenient_tracked(args_raw) {
                Ok((v, repaired)) => {
                    if repaired {
                        json_repairs += 1;
                    }
                    v
                }
                Err(e) => {
                        let snippet = one_line(args_raw, 160);
                        let msg = format!(
                            "error: invalid JSON arguments for '{name}': {e} (received: {snippet}). Fix JSON escaping and retry."
                        );
                        on_event(&AgentEvent::ToolCall {
                            n: turn,
                            name: name.to_string(),
                            command: "invalid JSON arguments".into(),
                        });
                        on_event(&AgentEvent::ToolResult {
                            n: turn,
                            output: msg.clone(),
                        });
                        messages.push(Value::obj(vec![
                            ("role".into(), Value::str("tool")),
                            ("tool_call_id".into(), Value::str(id)),
                            ("content".into(), Value::str(msg)),
                        ]));
                        last_tool_msg_idx = Some(messages.len() - 1);
                        recent_calls.push((name.to_string(), snippet, true));
                        continue;
                    }
            };
            let norm_sig = args.to_json();

            if name == "edit_file" {
                let path_arg = args.get_str("path").unwrap_or("");
                let old_arg = args.get_str("old_str").unwrap_or("");
                let new_arg = args.get_str("new_str").unwrap_or("");
                let replace_all = matches!(args.get("replace_all"), Some(Value::Bool(true)));
                turn_all_readonly = false;
                on_event(&AgentEvent::ToolCall {
                    n: turn,
                    name: "edit_file".into(),
                    command: format!("edit_file {}", path_arg.trim()),
                });
                let (out, failed) = match apply_edit_file(&cfg.workdir, path_arg, old_arg, new_arg, replace_all) {
                    Ok(diff) => {
                        edits_count += 1;
                        (diff, false)
                    }
                    Err(err) => {
                        edit_fails += 1;
                        turn_had_error = true;
                        (err, true)
                    }
                };
                on_event(&AgentEvent::ToolResult {
                    n: turn,
                    output: out.clone(),
                });
                messages.push(Value::obj(vec![
                    ("role".into(), Value::str("tool")),
                    ("tool_call_id".into(), Value::str(id)),
                    ("content".into(), Value::str(out)),
                ]));
                recent_calls.push((name.to_string(), norm_sig, failed));
                last_tool_msg_idx = Some(messages.len() - 1);
                continue;
            }

            if name == "repo_map" {
                let path_f = args.get_str("path");
                let query_f = args.get_str("query");
                let max_f = args.get_num("max_files").map(|n| n as usize).unwrap_or(40);
                let label = match (path_f, query_f) {
                    (Some(p), Some(q)) => format!("{p} ({q})"),
                    (Some(p), None) => p.to_string(),
                    (None, Some(q)) => format!("query={q}"),
                    (None, None) => "workspace".to_string(),
                };
                on_event(&AgentEvent::ToolCall {
                    n: turn,
                    name: "repo_map".into(),
                    command: label,
                });
                let out = build_repo_map(&cfg.workdir, path_f, query_f, max_f);
                on_event(&AgentEvent::ToolResult {
                    n: turn,
                    output: out.clone(),
                });
                messages.push(Value::obj(vec![
                    ("role".into(), Value::str("tool")),
                    ("tool_call_id".into(), Value::str(id)),
                    ("content".into(), Value::str(out)),
                ]));
                last_tool_msg_idx = Some(messages.len() - 1);
                continue;
            }

            if name == "plan" {
                let steps = match &args {
                    Value::Obj(_) => args
                        .get("steps")
                        .and_then(|s| s.as_arr())
                        .map(|a| Value::Arr(a.to_vec())),
                    _ => None,
                };
                let failed = match steps {
                    Some(steps) => match save_plan(cfg, &steps) {
                        Ok(()) => {
                            let n = steps.as_arr().map(|a| a.len()).unwrap_or(0);
                            on_event(&AgentEvent::ToolCall {
                                n: turn,
                                name: "plan".into(),
                                command: format!("{} steps", n),
                            });
                            let msg = format!("plan saved: {} steps", n);
                            on_event(&AgentEvent::ToolResult {
                                n: turn,
                                output: msg.clone(),
                            });
                            messages.push(Value::obj(vec![
                                ("role".into(), Value::str("tool")),
                                ("tool_call_id".into(), Value::str(id)),
                                ("content".into(), Value::str(msg)),
                            ]));
                            false
                        }
                        Err(e) => {
                            messages.push(Value::obj(vec![
                                ("role".into(), Value::str("tool")),
                                ("tool_call_id".into(), Value::str(id)),
                                ("content".into(), Value::str(format!("error: {}", e))),
                            ]));
                            true
                        }
                    },
                    None => {
                        let msg = "error: invalid plan arguments: expected a JSON object with a \"steps\" array; existing plan unchanged".to_string();
                        on_event(&AgentEvent::ToolCall {
                            n: turn,
                            name: "plan".into(),
                            command: "invalid arguments".into(),
                        });
                        on_event(&AgentEvent::ToolResult {
                            n: turn,
                            output: msg.clone(),
                        });
                        messages.push(Value::obj(vec![
                            ("role".into(), Value::str("tool")),
                            ("tool_call_id".into(), Value::str(id)),
                            ("content".into(), Value::str(msg)),
                        ]));
                        true
                    }
                };
                recent_calls.push((name.to_string(), norm_sig, failed));
                last_tool_msg_idx = Some(messages.len() - 1);
                continue;
            }

            if name == "context_prune" {
                let is_list = args
                    .get("replacements")
                    .and_then(|r| r.as_arr())
                    .map(|a| a.is_empty())
                    .unwrap_or(true);
                on_event(&AgentEvent::ToolCall {
                    n: turn,
                    name: "context_prune".into(),
                    command: if is_list {
                        "context_prune list".into()
                    } else {
                        "context_prune replace".into()
                    },
                });
                let (out, pruned) = handle_context_prune(&mut messages, &args, eligible_prune_end);
                if pruned {
                    last_prompt_tokens = 0;
                    msgs_at_last_usage = 0;
                    on_event(&AgentEvent::Compaction {
                        ok: true,
                        detail: out.clone(),
                    });
                }
                let failed = out.starts_with("error:");
                on_event(&AgentEvent::ToolResult {
                    n: turn,
                    output: out.clone(),
                });
                messages.push(Value::obj(vec![
                    ("role".into(), Value::str("tool")),
                    ("tool_call_id".into(), Value::str(id)),
                    ("content".into(), Value::str(out)),
                ]));
                recent_calls.push((name.to_string(), norm_sig, failed));
                last_tool_msg_idx = Some(messages.len() - 1);
                continue;
            }

            if name == "ask_oracle" {
                let kind = args.get_str("kind").unwrap_or("question").to_string();
                let question = args.get_str("question").unwrap_or("").trim().to_string();
                let files: Vec<String> = args
                    .get("files")
                    .and_then(|f| f.as_arr())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|x| x.as_str().map(|s| s.to_string()))
                            .collect()
                    })
                    .unwrap_or_default();
                let include_diff = args
                    .get("include_diff")
                    .and_then(|v| match v {
                        Value::Bool(b) => Some(*b),
                        _ => None,
                    })
                    .unwrap_or(false);
                let model_label = cfg.oracle.model_display();
                on_event(&AgentEvent::ToolCall {
                    n: turn,
                    name: "ask_oracle".into(),
                    command: format!("{kind} ({model_label}): {}", one_line(&question, 90)),
                });
                let (out, failed) = if !cfg.oracle.is_enabled() {
                    (
                        "error: ask_oracle is disabled (configure oracle mode in Settings or FOLK_ORACLE_MODE).".to_string(),
                        true,
                    )
                } else if question.is_empty() {
                    ("error: missing oracle question".to_string(), true)
                } else if oracle_calls >= cfg.oracle.max_calls {
                    (
                        format!(
                            "error: oracle call budget reached ({}/{}). Finish locally with what you have.",
                            oracle_calls, cfg.oracle.max_calls
                        ),
                        true,
                    )
                } else {
                    let req = OracleRequest {
                        kind: kind.clone(),
                        question,
                        files,
                        include_diff,
                        model_label: model_label.clone(),
                    };
                    let approved = if cfg.oracle.mode.eq_ignore_ascii_case("confirm") {
                        match confirm_oracle.as_ref() {
                            Some(cb) => cb(req.clone()),
                            None => false,
                        }
                    } else {
                        true
                    };
                    if !approved {
                        (
                            if confirm_oracle.is_none() {
                                "error: oracle consultation requires confirmation (set oracle mode to 'auto' for headless runs).".to_string()
                            } else {
                                "oracle consultation declined by user.".to_string()
                            },
                            true,
                        )
                    } else {
                        let o_start = Instant::now();
                        match run_oracle(cfg, &req, cancel.as_deref()) {
                            Ok(reply) => {
                                oracle_calls += 1;
                                let o_secs = o_start.elapsed().as_secs();
                                on_event(&AgentEvent::Oracle {
                                    kind,
                                    model: model_label,
                                    summary: reply.clone(),
                                    elapsed_secs: o_secs,
                                });
                                (reply, false)
                            }
                            Err(e) if e == CANCELLED_ERR => {
                                ("stopped by user".to_string(), true)
                            }
                            Err(e) => (format!("error: oracle failed: {e}"), true),
                        }
                    }
                };
                on_event(&AgentEvent::ToolResult {
                    n: turn,
                    output: out.clone(),
                });
                messages.push(Value::obj(vec![
                    ("role".into(), Value::str("tool")),
                    ("tool_call_id".into(), Value::str(id)),
                    ("content".into(), Value::str(out)),
                ]));
                recent_calls.push((name.to_string(), norm_sig, failed));
                last_tool_msg_idx = Some(messages.len() - 1);
                continue;
            }

            if name == "ask_user" {
                let header = args.get_str("header").unwrap_or("Question").to_string();
                let question = args.get_str("question").unwrap_or("").trim().to_string();
                let multi_select = matches!(args.get("multi_select"), Some(Value::Bool(true)));
                let options: Vec<UserQuestionOption> = args
                    .get("options")
                    .and_then(|o| o.as_arr())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|item| {
                                let label = item.get_str("label")?.trim().to_string();
                                if label.is_empty() {
                                    return None;
                                }
                                Some(UserQuestionOption {
                                    label,
                                    description: item
                                        .get_str("description")
                                        .unwrap_or("")
                                        .trim()
                                        .to_string(),
                                })
                            })
                            .take(4)
                            .collect()
                    })
                    .unwrap_or_default();
                on_event(&AgentEvent::ToolCall {
                    n: turn,
                    name: "ask_user".into(),
                    command: one_line(&question, 100),
                });
                let (out, failed) = if question.is_empty() {
                    ("error: missing question".to_string(), true)
                } else {
                    match ask_user.as_ref() {
                        Some(cb) => {
                            let req = UserQuestionRequest {
                                header,
                                question,
                                options,
                                multi_select,
                            };
                            match cb(req) {
                                Ok(ans) => (format!("User answered: {ans}"), false),
                                Err(msg) => (msg, false),
                            }
                        }
                        None => (
                            "User input unavailable in non-interactive mode; make a reasonable assumption and note it.".to_string(),
                            true,
                        ),
                    }
                };
                on_event(&AgentEvent::ToolResult {
                    n: turn,
                    output: out.clone(),
                });
                messages.push(Value::obj(vec![
                    ("role".into(), Value::str("tool")),
                    ("tool_call_id".into(), Value::str(id)),
                    ("content".into(), Value::str(out)),
                ]));
                recent_calls.push((name.to_string(), norm_sig, failed));
                last_tool_msg_idx = Some(messages.len() - 1);
                continue;
            }

            if name == "delegate" {
                let (out, failed) = if cfg.depth >= 1 {
                    on_event(&AgentEvent::ToolCall {
                        n: turn,
                        name: "delegate".into(),
                        command: "rejected (depth limit)".into(),
                    });
                    ("error: subagent depth limit reached".to_string(), true)
                } else if let Some(tasks) = args.get("tasks").and_then(|t| t.as_arr()) {
                    if tasks.is_empty() {
                        ("error: tasks array is empty".to_string(), true)
                    } else if tasks.len() > MAX_PARALLEL_SUBAGENTS {
                        (
                            format!(
                                "error: at most {} parallel subagents allowed (got {})",
                                MAX_PARALLEL_SUBAGENTS,
                                tasks.len()
                            ),
                            true,
                        )
                    } else {
                        let specs: Vec<(String, String, Option<String>, bool)> = tasks
                            .iter()
                            .map(|item| {
                                let r = item.get_str("role").unwrap_or("worker").to_string();
                                let t = item.get_str("task").unwrap_or("").to_string();
                                let e = item.get_str("effort").map(|s| s.to_string());
                                let wt = matches!(item.get("worktree"), Some(Value::Bool(true)));
                                (r, t, e, wt)
                            })
                            .collect();
                        let roles_desc: Vec<&str> =
                            specs.iter().map(|(r, _, _, _)| r.as_str()).collect();
                        on_event(&AgentEvent::ToolCall {
                            n: turn,
                            name: "delegate".into(),
                            command: format!("parallel ({}): {}", specs.len(), roles_desc.join(", ")),
                        });
                        let results: Vec<(String, String, usize, usize)> = std::thread::scope(|scope| {
                            let handles: Vec<_> = specs
                                .iter()
                                .map(|(r, t, eff, wt)| {
                                    let cancel_c = cancel.clone();
                                    let r_owned = r.clone();
                                    let eff_ref = eff.as_deref();
                                    let wt_flag = *wt;
                                    scope.spawn(move || {
                                        let (out, cin, cout) = if t.trim().is_empty() {
                                            ("error: missing task".to_string(), 0, 0)
                                        } else {
                                            run_subagent(
                                                cfg,
                                                r,
                                                t,
                                                eff_ref,
                                                wt_flag,
                                                window,
                                                cancel_c,
                                                on_event,
                                            )
                                        };
                                        (r_owned, out, cin, cout)
                                    })
                                })
                                .collect();
                            handles
                                .into_iter()
                                .map(|h| {
                                    h.join().unwrap_or_else(|_| {
                                        ("worker".into(), "subagent thread panicked".into(), 0, 0)
                                    })
                                })
                                .collect()
                        });
                        for (_, _, cin, cout) in &results {
                            subagent_in += cin;
                            subagent_out += cout;
                        }
                        (
                            results
                                .iter()
                                .enumerate()
                                .map(|(i, (r, text, _, _))| format!("=== [{}] {} ===\n{}", i + 1, r, text))
                                .collect::<Vec<_>>()
                                .join("\n\n"),
                            false,
                        )
                    }
                } else {
                    let role = args.get_str("role").unwrap_or("worker").to_string();
                    let task = args.get_str("task").unwrap_or("").to_string();
                    let eff = args.get_str("effort").map(|s| s.to_string());
                    let wt = matches!(args.get("worktree"), Some(Value::Bool(true)));
                    on_event(&AgentEvent::ToolCall {
                        n: turn,
                        name: "delegate".into(),
                        command: format!("{}: {}", role, task),
                    });
                    if task.trim().is_empty() {
                        ("error: missing task".to_string(), true)
                    } else {
                        let (text, cin, cout) = run_subagent(
                            cfg,
                            &role,
                            &task,
                            eff.as_deref(),
                            wt,
                            window,
                            cancel.clone(),
                            on_event,
                        );
                        subagent_in += cin;
                        subagent_out += cout;
                        (text, false)
                    }
                };
                on_event(&AgentEvent::ToolResult {
                    n: turn,
                    output: out.clone(),
                });
                messages.push(Value::obj(vec![
                    ("role".into(), Value::str("tool")),
                    ("tool_call_id".into(), Value::str(id)),
                    ("content".into(), Value::str(out)),
                ]));
                recent_calls.push((name.to_string(), norm_sig, failed));
                last_tool_msg_idx = Some(messages.len() - 1);
                continue;
            }

            if name == "widget" {
                let out = handle_widget_tool_inner(&args, Some(&workdir_str));
                let action = args.get_str("action").unwrap_or("list");
                let target = args
                    .get_str("name")
                    .or_else(|| args.get_str("new_name"))
                    .unwrap_or("");
                let command = if target.is_empty() {
                    format!("widget {}", action)
                } else {
                    format!("widget {} {}", action, target)
                };
                on_event(&AgentEvent::ToolCall {
                    n: turn,
                    name: "widget".into(),
                    command,
                });
                on_event(&AgentEvent::ToolResult {
                    n: turn,
                    output: out.clone(),
                });
                let failed = out.starts_with("error:");
                messages.push(Value::obj(vec![
                    ("role".into(), Value::str("tool")),
                    ("tool_call_id".into(), Value::str(id)),
                    ("content".into(), Value::str(out)),
                ]));
                recent_calls.push((name.to_string(), norm_sig, failed));
                last_tool_msg_idx = Some(messages.len() - 1);
                continue;
            }

            if name != "bash" {
                messages.push(Value::obj(vec![
                    ("role".into(), Value::str("tool")),
                    ("tool_call_id".into(), Value::str(id)),
                    ("content".into(), Value::str(format!("unknown tool: {}", name))),
                ]));
                recent_calls.push((name.to_string(), norm_sig, true));
                last_tool_msg_idx = Some(messages.len() - 1);
                continue;
            }

            let command = args.get_str("command").unwrap_or("").to_string();
            let timeout = args
                .get_num("timeout")
                .map(|t| t as u64)
                .unwrap_or(cfg.tool_timeout_secs);
            if command.is_empty() {
                messages.push(Value::obj(vec![
                    ("role".into(), Value::str("tool")),
                    ("tool_call_id".into(), Value::str(id)),
                    ("content".into(), Value::str("error: missing command")),
                ]));
                recent_calls.push((name.to_string(), norm_sig, true));
                last_tool_msg_idx = Some(messages.len() - 1);
                continue;
            }
            if !cfg.allow_destructive {
                if let Some(reason) = detect_destructive_bash(&command, &cfg.workdir) {
                    let req = DestructiveCommand {
                        command: command.clone(),
                        reason: reason.clone(),
                    };
                    let approved = match confirm_bash.as_ref() {
                        Some(cb) => cb(req),
                        None => false,
                    };
                    if !approved {
                        bash_blocked += 1;
                        let msg = if confirm_bash.is_none() {
                            format!(
                                "error: blocked destructive bash command ({reason}). Re-run with --allow-destructive if intended."
                            )
                        } else {
                            format!("command declined by user ({reason}).")
                        };
                        on_event(&AgentEvent::ToolCall {
                            n: turn,
                            name: name.to_string(),
                            command: command.clone(),
                        });
                        on_event(&AgentEvent::ToolResult {
                            n: turn,
                            output: msg.clone(),
                        });
                        messages.push(Value::obj(vec![
                            ("role".into(), Value::str("tool")),
                            ("tool_call_id".into(), Value::str(id)),
                            ("content".into(), Value::str(msg)),
                        ]));
                        turn_all_readonly = false;
                        turn_had_error = true;
                        recent_calls.push((name.to_string(), norm_sig, true));
                        last_tool_msg_idx = Some(messages.len() - 1);
                        continue;
                    }
                }
            }
            did_bash = true;
            bash_calls += 1;
            on_event(&AgentEvent::ToolCall {
                n: turn,
                name: name.to_string(),
                command: command.clone(),
            });
            let spill_path = cfg
                .session_dir
                .as_ref()
                .map(|d| d.join("outputs").join(format!("t{:03}_c{:02}.txt", turn, call_idx + 1)));
            let on_chunk = |chunk: &str| {
                on_event(&AgentEvent::ToolOutputChunk {
                    n: turn,
                    chunk: chunk.to_string(),
                });
            };
            let (output, is_err) = run_bash_streaming_inner(
                cfg,
                &command,
                timeout,
                cancel.as_deref(),
                spill_path.as_deref(),
                Some(&on_chunk),
            );
            if !is_readonly_inspection_cmd(&command) {
                turn_all_readonly = false;
            }
            if is_err {
                turn_had_error = true;
            }
            on_event(&AgentEvent::ToolResult {
                n: turn,
                output: output.clone(),
            });
            messages.push(Value::obj(vec![
                ("role".into(), Value::str("tool")),
                ("tool_call_id".into(), Value::str(id)),
                ("content".into(), Value::str(output)),
            ]));
            recent_calls.push((name.to_string(), norm_sig, is_err));
            last_tool_msg_idx = Some(messages.len() - 1);
        }

        // Track whether this turn was purely read-only so the next turn can
        // downshift high/xhigh effort to low (never none) during reconnaissance.
        for c in &calls {
            let cname = c
                .get("function")
                .and_then(|f| f.get_str("name"))
                .unwrap_or("");
            if !matches!(cname, "bash" | "repo_map" | "plan") {
                turn_all_readonly = false;
            }
        }
        prev_turn_readonly = turn_all_readonly;
        prev_turn_had_error = turn_had_error;

        // Doom-loop guard: detect 3 consecutive identical failures or 4 identical calls in last 5.
        if recent_calls.len() > 16 {
            let drop_n = recent_calls.len() - 16;
            recent_calls.drain(..drop_n);
        }
        if let Some((last_name, last_sig, _)) = recent_calls.last() {
            let fail_streak = recent_calls
                .iter()
                .rev()
                .take(3)
                .filter(|(n, s, failed)| n == last_name && s == last_sig && *failed)
                .count();
            let recent_repeats = recent_calls
                .iter()
                .rev()
                .take(5)
                .filter(|(n, s, _)| n == last_name && s == last_sig)
                .count();
            if fail_streak >= 3 || recent_repeats >= 4 {
                loop_warning = Some(format!(
                    "[harness: loop detected — '{last_name}' repeated identically; change strategy, inspect a different file, or escalate]"
                ));
            }
        }

        // Mid-turn transcript edit (e.g. model edited transcript.json via bash):
        // keep the newly executed turn tail appended after the edited history.
        if did_bash {
            match check_transcript_edit(cfg, &mut last_written_sig) {
                Some(Some(mut edited)) => {
                    let tail = if saved_len_before_turn <= messages.len() {
                        messages[saved_len_before_turn..].to_vec()
                    } else {
                        Vec::new()
                    };
                    edited.extend(tail);
                    messages = edited;
                    last_tool_msg_idx = messages
                        .iter()
                        .rposition(|m| m.get_str("role") == Some("tool"));
                    last_prompt_tokens = 0;
                    msgs_at_last_usage = 0;
                    on_event(&AgentEvent::Compaction {
                        ok: true,
                        detail: "adopted mid-turn transcript.json edit".into(),
                    });
                }
                Some(None) => {
                    pending_edit_note = Some(
                        "[harness: ignored invalid edit to transcript.json; keeping prior history]"
                            .into(),
                    );
                }
                None => {}
            }
        }

        // Attach compact per-turn meter, prunable nudge, plan summary, loop warning,
        // and any deferred edit note to the final tool result message so messages[0]
        // stays immutable (preserving KV prefix cache) and role alternation holds.
        let ctx_now = effective_context_tokens(
            &messages,
            last_prompt_tokens,
            msgs_at_last_usage,
            tool_schema_tokens,
        );
        let pct = if window > 0 {
            (ctx_now as f64 * 100.0 / window as f64).round() as usize
        } else {
            0
        };
        let elapsed = started.elapsed().as_secs();
        let (prunable_n, prunable_tok) = prunable_stats(&messages, messages.len());
        let prune_part = if prunable_n > 0 && prunable_tok >= 4000 {
            format!(" | {prunable_n} prunable (~{prunable_tok} tok; call context_prune)")
        } else if prunable_n > 0 && prunable_tok >= 1500 {
            format!(" | {prunable_n} prunable (~{prunable_tok} tok)")
        } else {
            String::new()
        };
        let wrap_part = if turn + 1 == max_turns {
            " | FINAL TURN: do not call tools; write your concise final answer now"
        } else if turn + 2 == max_turns {
            " | 2 turns left: finish reading and synthesize your final reply"
        } else {
            ""
        };
        let mut trailer = format!(
            "\n[harness: turn {turn}/{max_turns} | ctx ~{ctx_now}/{window} ({pct}%) | {elapsed}s{prune_part}{wrap_part}]",
        );
        let plan_line = plan_summary_line_inner(cfg);
        if !plan_line.is_empty() {
            trailer.push('\n');
            trailer.push_str(&plan_line);
        }
        if let Some(lw) = loop_warning {
            trailer.push('\n');
            trailer.push_str(&lw);
        }
        if let Some(note) = pending_edit_note.take() {
            trailer.push('\n');
            trailer.push_str(&note);
        }
        if let Some(idx) = last_tool_msg_idx {
            if let Some(Value::Obj(ref mut pairs)) = messages.get_mut(idx) {
                if let Some((_, val)) = pairs.iter_mut().find(|(k, _)| k == "content") {
                    let prev = val.as_str().unwrap_or("").to_string();
                    *val = Value::str(format!("{prev}{trailer}"));
                }
            }
        }

        // Mid-run steering: inject queued user nudges right after tool results.
        if let Some(ref rx) = steer_rx {
            while let Ok(text) = rx.try_recv() {
                let clean = text.trim();
                if clean.is_empty() {
                    continue;
                }
                on_event(&AgentEvent::Steer {
                    text: clean.to_string(),
                });
                messages.push(Value::obj(vec![
                    ("role".into(), Value::str("user")),
                    ("content".into(), Value::str(format!("[User steering]: {clean}"))),
                ]));
            }
        }

        last_written_sig = write_transcript(cfg, &messages);
        on_event(&AgentEvent::Turn {
            n: turn,
            context_tokens: ctx_now,
            prompt_tokens: total_in,
            completion_tokens: total_out,
            elapsed_secs: elapsed,
            timings: res.timings,
        });
    }
    let msg = format!("max turns ({max_turns}) exceeded");
    emit_metric(
        "max_turns",
        max_turns,
        total_in,
        total_out,
        subagent_in,
        subagent_out,
        edits_count,
        edit_fails,
        bash_calls,
        bash_blocked,
        json_repairs,
        oracle_calls,
        last_kv_hit_pct,
        last_decode_tps,
    );
    let _ = write_transcript(cfg, &messages);
    on_event(&AgentEvent::Error {
        message: msg.clone(),
    });
    Err(msg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn config_defaults_to_qwen_on_8082() {
        let c = Config::default();
        assert_eq!(c.base_url, "http://127.0.0.1:8082/v1");
        assert_eq!(c.model, "Qwen4-35B-A3B");
        assert_eq!(c.reasoning_effort, "");
        assert_eq!(c.context_window, 0);
        assert!(c.compact);
        assert!(c.stream);
        assert_eq!(c.max_tokens, 16_384);
    }

    fn msg(role: &str, content: &str) -> Value {
        Value::obj(vec![
            ("role".into(), Value::str(role)),
            ("content".into(), Value::str(content)),
        ])
    }

    #[test]
    fn fallback_drops_whole_turn_groups_and_keeps_valid_roles() {
        let mut msgs = vec![
            msg("system", "sys"),
            msg("user", "task one"),
            Value::obj(vec![
                ("role".into(), Value::str("assistant")),
                ("content".into(), Value::str("")),
                ("tool_calls".into(), Value::arr(vec![Value::str("call")])),
            ]),
            msg("tool", "result one"),
            msg("assistant", "done one"),
            msg("user", "task two"),
            msg("assistant", "done two"),
        ];
        assert!(drop_oldest_turn_group(&mut msgs));
        let roles: Vec<&str> = msgs.iter().filter_map(|m| m.get_str("role")).collect();
        assert_eq!(roles, vec!["system", "user", "assistant"]);
        assert_eq!(msgs[1].get_str("content"), Some("task two"));
        assert!(!drop_oldest_turn_group(&mut msgs));
        assert_eq!(msgs.len(), 3);
    }

    #[test]
    fn fallback_never_orphans_tool_results() {
        let mut msgs = vec![
            msg("system", "sys"),
            msg("user", "task one"),
            Value::obj(vec![
                ("role".into(), Value::str("assistant")),
                ("content".into(), Value::str("call")),
            ]),
            msg("tool", "a"),
            Value::obj(vec![
                ("role".into(), Value::str("assistant")),
                ("content".into(), Value::str("call2")),
            ]),
            msg("tool", "b"),
            msg("user", "task two"),
            msg("assistant", "done"),
        ];
        while drop_oldest_turn_group(&mut msgs) {}
        let roles: Vec<&str> = msgs.iter().filter_map(|m| m.get_str("role")).collect();
        assert_eq!(roles, vec!["system", "user", "assistant"]);
        assert_eq!(msgs[1].get_str("content"), Some("task two"));
        assert!(!msgs.iter().any(|m| m.get_str("role") == Some("tool")));
    }

    fn read_http_body(s: &mut std::net::TcpStream) -> String {
        let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(3)));
        let mut raw = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            match s.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    raw.extend_from_slice(&buf[..n]);
                    if let Some(hdr_end) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        let hdr = String::from_utf8_lossy(&raw[..hdr_end]);
                        let cl = hdr
                            .lines()
                            .find_map(|l| {
                                let (k, v) = l.split_once(':')?;
                                if k.trim().eq_ignore_ascii_case("content-length") {
                                    v.trim().parse::<usize>().ok()
                                } else {
                                    None
                                }
                            })
                            .unwrap_or(0);
                        if raw.len() >= hdr_end + 4 + cl {
                            break;
                        }
                    }
                }
                Err(_) => break,
            }
        }
        String::from_utf8_lossy(&raw)
            .split_once("\r\n\r\n")
            .map(|(_, b)| b.to_string())
            .unwrap_or_default()
    }

    fn write_sse(s: &mut std::net::TcpStream, events: &[String]) {
        let mut body = String::new();
        for ev in events {
            body.push_str("data: ");
            body.push_str(ev);
            body.push_str("\n\n");
        }
        body.push_str("data: [DONE]\n\n");
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = s.write_all(resp.as_bytes());
    }

    #[test]
    fn e2e_meter_spill_and_context_prune_loop() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::<String>::new()));
        let reqs_srv = requests.clone();
        let srv = thread::spawn(move || {
            for turn in 0..4 {
                let (mut s, _) = listener.accept().unwrap();
                let body = read_http_body(&mut s);
                reqs_srv.lock().unwrap().push(body);
                let evs = match turn {
                    0 => vec![
                        r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1","function":{"name":"bash","arguments":"{\"command\":\"printf START_M; printf '%0.sX' {1..3000}; printf END_M\"}"}}]},"finish_reason":"tool_calls"}],"usage":{"prompt_tokens":111,"completion_tokens":10}}"#.to_string(),
                    ],
                    1 => vec![
                        r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c2","function":{"name":"context_prune","arguments":"{}"}}]},"finish_reason":"tool_calls"}]}"#.to_string(),
                    ],
                    2 => vec![
                        r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c3","function":{"name":"context_prune","arguments":"{\"replacements\":[{\"id\":\"obs-3\",\"summary\":\"saw START_M and END_M\"}]}"}}]},"finish_reason":"tool_calls"}]}"#.to_string(),
                    ],
                    _ => vec![
                        r#"{"choices":[{"delta":{"content":"all done"},"finish_reason":"stop"}]}"#.to_string(),
                    ],
                };
                write_sse(&mut s, &evs);
            }
        });
        let session = std::env::temp_dir().join(format!(
            "minag-e2e-harness-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let cfg = Config {
            base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
            workdir: std::env::temp_dir(),
            context_window: 32768,
            max_output_chars: 1800,
            session_dir: Some(session.clone()),
            ..Config::default()
        };
        let tx = session.join("transcript.json");
        let initial = load_or_init_messages(&tx, &cfg.workdir, "go".into(), false);
        let turns = Arc::new(Mutex::new(Vec::<usize>::new()));
        let turns_cb = turns.clone();
        run_agent(&cfg, initial, &|ev| {
            if let AgentEvent::Turn { context_tokens, .. } = ev {
                turns_cb.lock().unwrap().push(*context_tokens);
            }
        })
        .unwrap();
        srv.join().unwrap();
        let reqs = requests.lock().unwrap();
        assert_eq!(reqs.len(), 4);
        assert!(reqs[1].contains("START_M") && reqs[1].contains("END_M"));
        assert!(reqs[1].contains("full output saved to"));
        assert!(reqs[1].contains("[harness: turn 1/"));
        assert!(reqs[3].contains("[Pruned earlier tool output]"));
        assert!(reqs[3].contains("saw START_M and END_M"));
        assert!(session.join("outputs/t001_c01.txt").is_file());
        let _ = fs::remove_dir_all(&session);
    }

    #[test]
    fn e2e_parallel_delegate_scopes_tools_and_emits_progress() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let seen_child_tools = Arc::new(Mutex::new(Vec::<Vec<String>>::new()));
        let child_tools_srv = seen_child_tools.clone();
        let srv = thread::spawn(move || {
            for _ in 0..4 {
                let (mut s, _) = listener.accept().unwrap();
                let body = read_http_body(&mut s);
                let parsed = crate::json::parse(&body).unwrap();
                let tool_names: Vec<String> = parsed
                    .get("tools")
                    .and_then(|t| t.as_arr())
                    .unwrap_or(&[])
                    .iter()
                    .filter_map(|t| {
                        t.get("function")
                            .and_then(|f| f.get_str("name"))
                            .map(|s| s.to_string())
                    })
                    .collect();
                let is_child = tool_names.len() == 3;
                if is_child {
                    child_tools_srv.lock().unwrap().push(tool_names);
                    let reply = if body.contains("TASK_ONE") {
                        "CHILD_RES_1"
                    } else {
                        "CHILD_RES_2"
                    };
                    write_sse(
                        &mut s,
                        &[format!(
                            r#"{{"choices":[{{"delta":{{"content":"{reply}"}},"finish_reason":"stop"}}]}}"#
                        )],
                    );
                } else if body.contains("CHILD_RES_1") && body.contains("CHILD_RES_2") {
                    write_sse(
                        &mut s,
                        &[r#"{"choices":[{"delta":{"content":"parent done"},"finish_reason":"stop"}]}"#.to_string()],
                    );
                } else {
                    write_sse(
                        &mut s,
                        &[r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"d1","function":{"name":"delegate","arguments":"{\"tasks\":[{\"role\":\"scout\",\"task\":\"TASK_ONE\"},{\"role\":\"reviewer\",\"task\":\"TASK_TWO\"}]}"}}]},"finish_reason":"tool_calls"}]}"#.to_string()],
                    );
                }
            }
        });
        let cfg = Config {
            base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
            workdir: std::env::temp_dir(),
            context_window: 32768,
            ..Config::default()
        };
        let progress = Arc::new(Mutex::new(Vec::<String>::new()));
        let progress_cb = progress.clone();
        let initial = initial_messages("t.json", "delegate test".into());
        run_agent(&cfg, initial, &|ev| {
            if let AgentEvent::SubagentProgress { role, detail } = ev {
                progress_cb.lock().unwrap().push(format!("{role}: {detail}"));
            }
        })
        .unwrap();
        srv.join().unwrap();
        let ct = seen_child_tools.lock().unwrap();
        assert_eq!(ct.len(), 2);
        for tools in ct.iter() {
            assert_eq!(
                tools,
                &vec![
                    "bash".to_string(),
                    "repo_map".to_string(),
                    "context_prune".to_string()
                ]
            );
        }
        let prog = progress.lock().unwrap();
        assert!(prog.iter().any(|p| p.starts_with("scout: started")));
        assert!(prog.iter().any(|p| p.starts_with("reviewer: done")));
    }

    #[test]
    fn e2e_mid_stream_cancel_returns_ok_promptly() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let done = Arc::new(AtomicBool::new(false));
        let done_srv = done.clone();
        let srv = thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let _ = read_http_body(&mut s);
            let _ = s.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {\"choices\":[{\"delta\":{\"content\":\"hel\"}}]}\n\n",
            );
            let _ = s.flush();
            while !done_srv.load(Ordering::Relaxed) {
                thread::sleep(std::time::Duration::from_millis(20));
            }
        });
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_cb = cancel.clone();
        let cfg = Config {
            base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
            workdir: std::env::temp_dir(),
            context_window: 32768,
            ..Config::default()
        };
        let t0 = Instant::now();
        let saw_err = Arc::new(AtomicBool::new(false));
        let saw_err_cb = saw_err.clone();
        let res = run_agent_with_cancel(
            &cfg,
            initial_messages("t.json", "hi".into()),
            &|ev| match ev {
                AgentEvent::Delta { .. } => cancel_cb.store(true, Ordering::Relaxed),
                AgentEvent::Error { .. } => saw_err_cb.store(true, Ordering::Relaxed),
                _ => {}
            },
            Some(cancel),
        );
        done.store(true, Ordering::Relaxed);
        srv.join().unwrap();
        assert!(res.is_ok());
        assert!(!saw_err.load(Ordering::Relaxed));
        assert!(t0.elapsed() < std::time::Duration::from_secs(2));
    }

    #[test]
    fn plan_updates_never_mutate_system_message() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::<String>::new()));
        let reqs_srv = requests.clone();
        let srv = thread::spawn(move || {
            for turn in 0..2 {
                let (mut s, _) = listener.accept().unwrap();
                reqs_srv.lock().unwrap().push(read_http_body(&mut s));
                let evs = if turn == 0 {
                    vec![r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"p1","function":{"name":"plan","arguments":"{\"steps\":[{\"id\":\"1\",\"goal\":\"Check KV cache\",\"status\":\"in_progress\"}]}"}}]},"finish_reason":"tool_calls"}]}"#.to_string()]
                } else {
                    vec![r#"{"choices":[{"delta":{"content":"plan done"},"finish_reason":"stop"}]}"#.to_string()]
                };
                write_sse(&mut s, &evs);
            }
        });
        let session = std::env::temp_dir().join(format!("minag-kv-plan-{}", std::process::id()));
        let cfg = Config {
            base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
            workdir: std::env::temp_dir(),
            context_window: 32768,
            session_dir: Some(session.clone()),
            ..Config::default()
        };
        let initial = initial_messages("t.json", "plan".into());
        run_agent(&cfg, initial, &|_| {}).unwrap();
        srv.join().unwrap();
        let reqs = requests.lock().unwrap();
        let r0 = crate::json::parse(&reqs[0]).unwrap();
        let r1 = crate::json::parse(&reqs[1]).unwrap();
        let s0 = r0.get("messages").unwrap().as_arr().unwrap()[0].get_str("content").unwrap();
        let s1 = r1.get("messages").unwrap().as_arr().unwrap()[0].get_str("content").unwrap();
        assert_eq!(s0, s1, "system message must stay byte-identical across plan updates");
        assert!(reqs[1].contains("Check KV cache"), "plan summary must ride in trailer");
        let _ = fs::remove_dir_all(&session);
    }

    #[test]
    fn malformed_tool_json_returns_parse_error() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::<String>::new()));
        let reqs_srv = requests.clone();
        let srv = thread::spawn(move || {
            for turn in 0..2 {
                let (mut s, _) = listener.accept().unwrap();
                reqs_srv.lock().unwrap().push(read_http_body(&mut s));
                let evs = if turn == 0 {
                    vec![r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"j1","function":{"name":"bash","arguments":"{broken json"}}]},"finish_reason":"tool_calls"}]}"#.to_string()]
                } else {
                    vec![r#"{"choices":[{"delta":{"content":"recovered"},"finish_reason":"stop"}]}"#.to_string()]
                };
                write_sse(&mut s, &evs);
            }
        });
        let cfg = Config {
            base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
            workdir: std::env::temp_dir(),
            context_window: 32768,
            ..Config::default()
        };
        run_agent(&cfg, initial_messages("t.json", "hi".into()), &|_| {}).unwrap();
        srv.join().unwrap();
        let reqs = requests.lock().unwrap();
        assert!(reqs[1].contains("invalid JSON arguments for 'bash'"), "got: {}", reqs[1]);
    }

    #[test]
    fn doom_loop_detector_nudges_after_repeated_failures() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::<String>::new()));
        let reqs_srv = requests.clone();
        let srv = thread::spawn(move || {
            for turn in 0..4 {
                let (mut s, _) = listener.accept().unwrap();
                reqs_srv.lock().unwrap().push(read_http_body(&mut s));
                let evs = if turn < 3 {
                    vec![r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"b1","function":{"name":"bash","arguments":"{\"command\":\"false\"}"}}]},"finish_reason":"tool_calls"}]}"#.to_string()]
                } else {
                    vec![r#"{"choices":[{"delta":{"content":"changed approach"},"finish_reason":"stop"}]}"#.to_string()]
                };
                write_sse(&mut s, &evs);
            }
        });
        let cfg = Config {
            base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
            workdir: std::env::temp_dir(),
            context_window: 32768,
            ..Config::default()
        };
        run_agent(&cfg, initial_messages("t.json", "go".into()), &|_| {}).unwrap();
        srv.join().unwrap();
        let reqs = requests.lock().unwrap();
        assert!(reqs[3].contains("loop detected"), "missing loop warning: {}", reqs[3]);
    }

    #[test]
    fn mid_run_steering_injects_user_message_between_turns() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::<String>::new()));
        let reqs_srv = requests.clone();
        let srv = thread::spawn(move || {
            for turn in 0..2 {
                let (mut s, _) = listener.accept().unwrap();
                reqs_srv.lock().unwrap().push(read_http_body(&mut s));
                let evs = if turn == 0 {
                    vec![r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"s1","function":{"name":"bash","arguments":"{\"command\":\"sleep 0.1; echo ok\"}"}}]},"finish_reason":"tool_calls"}]}"#.to_string()]
                } else {
                    vec![r#"{"choices":[{"delta":{"content":"steered ok"},"finish_reason":"stop"}]}"#.to_string()]
                };
                write_sse(&mut s, &evs);
            }
        });
        let (stx, srx) = std::sync::mpsc::channel();
        stx.send("Focus on tests only".to_string()).unwrap();
        let saw_steer = Arc::new(Mutex::new(Vec::<String>::new()));
        let steer_cb = saw_steer.clone();
        let cfg = Config {
            base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
            workdir: std::env::temp_dir(),
            context_window: 32768,
            ..Config::default()
        };
        run_agent_with_hooks(
            &cfg,
            initial_messages("t.json", "go".into()),
            &|ev| {
                if let AgentEvent::Steer { text } = ev {
                    steer_cb.lock().unwrap().push(text.clone());
                }
            },
            AgentHooks {
                steer_rx: Some(srx),
                ..AgentHooks::default()
            },
        )
        .unwrap();
        srv.join().unwrap();
        let reqs = requests.lock().unwrap();
        assert!(reqs[1].contains("[User steering]: Focus on tests only"));
        assert_eq!(*saw_steer.lock().unwrap(), vec!["Focus on tests only".to_string()]);
    }

    #[test]
    fn oracle_tool_respects_budget_and_confirmation() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!(
            "folk-oracle-budget-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let stub = dir.join("fake-opencode.sh");
        fs::write(
            &stub,
            "#!/bin/sh\nprintf '{\"type\":\"text\",\"part\":{\"type\":\"text\",\"text\":\"ORACLE_ADVICE\"}}\\n'\n",
        )
        .unwrap();
        let mut perms = fs::metadata(&stub).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&stub, perms).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::<String>::new()));
        let reqs_srv = requests.clone();
        let srv = thread::spawn(move || {
            for turn in 0..3 {
                let (mut s, _) = listener.accept().unwrap();
                reqs_srv.lock().unwrap().push(read_http_body(&mut s));
                let evs = match turn {
                    0 | 1 => vec![r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"o1","function":{"name":"ask_oracle","arguments":"{\"kind\":\"debug\",\"question\":\"why?\"}"}}]},"finish_reason":"tool_calls"}]}"#.to_string()],
                    _ => vec![r#"{"choices":[{"delta":{"content":"done"},"finish_reason":"stop"}]}"#.to_string()],
                };
                write_sse(&mut s, &evs);
            }
        });
        let mut cfg = Config {
            base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
            workdir: dir.clone(),
            context_window: 32768,
            ..Config::default()
        };
        cfg.oracle.mode = "confirm".into();
        cfg.oracle.max_calls = 1;
        let _env_guard = crate::agent::oracle::tests::OPENCODE_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        std::env::set_var("FOLK_OPENCODE_BIN", &stub);
        let confirms = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let c_cb = confirms.clone();
        let run_res = run_agent_with_hooks(
            &cfg,
            initial_messages("t.json", "debug".into()),
            &|_| {},
            AgentHooks {
                confirm_oracle: Some(Arc::new(move |_| {
                    c_cb.fetch_add(1, Ordering::Relaxed);
                    true
                })),
                ..AgentHooks::default()
            },
        );
        std::env::remove_var("FOLK_OPENCODE_BIN");
        drop(_env_guard);
        run_res.unwrap();
        srv.join().unwrap();
        let reqs = requests.lock().unwrap();
        assert_eq!(confirms.load(Ordering::Relaxed), 1);
        assert!(reqs[1].contains("ORACLE_ADVICE"));
        assert!(reqs[2].contains("oracle call budget reached (1/1)"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ask_user_tool_roundtrips_answer_via_hook() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::<String>::new()));
        let reqs_srv = requests.clone();
        let srv = thread::spawn(move || {
            for turn in 0..2 {
                let (mut s, _) = listener.accept().unwrap();
                reqs_srv.lock().unwrap().push(read_http_body(&mut s));
                let evs = if turn == 0 {
                    vec![r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"u1","function":{"name":"ask_user","arguments":"{\"header\":\"Choice\",\"question\":\"Which mode?\",\"options\":[{\"label\":\"Fast\"},{\"label\":\"Safe\"}]}"}}]},"finish_reason":"tool_calls"}]}"#.to_string()]
                } else {
                    vec![r#"{"choices":[{"delta":{"content":"picked safe"},"finish_reason":"stop"}]}"#.to_string()]
                };
                write_sse(&mut s, &evs);
            }
        });
        let cfg = Config {
            base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
            workdir: std::env::temp_dir(),
            context_window: 32768,
            ..Config::default()
        };
        run_agent_with_hooks(
            &cfg,
            initial_messages("t.json", "choose".into()),
            &|_| {},
            AgentHooks {
                ask_user: Some(Arc::new(|req| {
                    assert_eq!(req.header, "Choice");
                    assert_eq!(req.options.len(), 2);
                    Ok("Safe".to_string())
                })),
                ..AgentHooks::default()
            },
        )
        .unwrap();
        srv.join().unwrap();
        let reqs = requests.lock().unwrap();
        assert!(reqs[0].contains("\"ask_user\""));
        assert!(reqs[1].contains("User answered: Safe"));
    }

    #[test]
    fn thinking_only_length_reply_recovers_with_finalize_pass() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::<String>::new()));
        let reqs_srv = requests.clone();
        let srv = thread::spawn(move || {
            for turn in 0..2 {
                let (mut s, _) = listener.accept().unwrap();
                reqs_srv.lock().unwrap().push(read_http_body(&mut s));
                let body = if turn == 0 {
                    r#"{"choices":[{"message":{"role":"assistant","content":"","reasoning_content":"Step 1: answer is 42."},"finish_reason":"length"}],"usage":{"prompt_tokens":10,"completion_tokens":50}}"#
                } else {
                    r#"{"choices":[{"message":{"role":"assistant","content":"The answer is 42."},"finish_reason":"stop"}],"usage":{"prompt_tokens":20,"completion_tokens":6}}"#
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = s.write_all(resp.as_bytes());
            }
        });
        let cfg = Config {
            base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
            workdir: std::env::temp_dir(),
            context_window: 32768,
            stream: false,
            ..Config::default()
        };
        let finals = Arc::new(Mutex::new(Vec::<String>::new()));
        let finals_ev = finals.clone();
        run_agent(&cfg, initial_messages("t.json", "what is the answer".into()), &|ev| {
            if let AgentEvent::Final { text } = ev {
                finals_ev.lock().unwrap().push(text.clone());
            }
        })
        .unwrap();
        srv.join().unwrap();
        assert_eq!(finals.lock().unwrap().as_slice(), &["The answer is 42."]);
        let reqs = requests.lock().unwrap();
        assert_eq!(reqs.len(), 2);
        assert!(reqs[1].contains(r#""reasoning_effort":"low""#));
        assert!(reqs[1].contains("Step 1: answer is 42."));
    }

    #[test]
    fn adaptive_effort_uses_low_floor_and_never_none() {
        assert_eq!(effective_turn_effort("high", 1, false, false), "high");
        assert_eq!(effective_turn_effort("high", 2, true, false), "low");
        assert_eq!(effective_turn_effort("xhigh", 3, true, false), "low");
        assert_eq!(effective_turn_effort("high", 2, true, true), "high");
        assert_eq!(effective_turn_effort("high", 2, false, false), "high");
        assert_eq!(effective_turn_effort("none", 1, false, false), "low");
        assert_eq!(effective_turn_effort("", 2, true, false), "");

        assert!(is_readonly_inspection_cmd("ls -la"));
        assert!(is_readonly_inspection_cmd("git status --short"));
        assert!(is_readonly_inspection_cmd("sed -n '1,20p' src/lib.rs"));
        assert!(!is_readonly_inspection_cmd("sed -i 's/a/b/' src/lib.rs"));
        assert!(!is_readonly_inspection_cmd("echo x > a.txt"));
        assert!(!is_readonly_inspection_cmd("cargo test"));
    }

    #[test]
    fn destructive_bash_gate_blocks_when_declined_and_runs_when_approved() {
        let dir = std::env::temp_dir().join(format!(
            "folk-bash-gate-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let cmd = "git push --dry-run origin main";
        let run_case = |approve: bool| -> (String, usize) {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let srv = thread::spawn(move || {
                for step in 0..2 {
                    let (mut s, _) = listener.accept().unwrap();
                    let _ = read_http_body(&mut s);
                    let body = if step == 0 {
                        format!(
                            r#"{{"choices":[{{"message":{{"role":"assistant","content":"","tool_calls":[{{"id":"b1","type":"function","function":{{"name":"bash","arguments":"{{\"command\":\"{cmd}\"}}"}}}}]}},"finish_reason":"tool_calls"}}]}}"#
                        )
                    } else {
                        r#"{"choices":[{"message":{"role":"assistant","content":"done"},"finish_reason":"stop"}]}"#.to_string()
                    };
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = s.write_all(resp.as_bytes());
                }
            });
            let cfg = Config {
                base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
                workdir: dir.clone(),
                context_window: 32768,
                stream: false,
                ..Config::default()
            };
            let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let asked_c = asked.clone();
            let seen_out = Arc::new(Mutex::new(String::new()));
            let se_c = seen_out.clone();
            run_agent_with_hooks(
                &cfg,
                initial_messages("t.json", "test".into()),
                &|ev| {
                    if let AgentEvent::ToolResult { output, .. } = ev {
                        *se_c.lock().unwrap() = output.clone();
                    }
                },
                AgentHooks {
                    confirm_bash: Some(Arc::new(move |req| {
                        asked_c.fetch_add(1, Ordering::Relaxed);
                        assert!(req.reason.contains("git push"));
                        approve
                    })),
                    ..AgentHooks::default()
                },
            )
            .unwrap();
            srv.join().unwrap();
            let out = seen_out.lock().unwrap().clone();
            (out, asked.load(Ordering::Relaxed))
        };

        let (out_decline, count_decline) = run_case(false);
        assert!(out_decline.contains("command declined by user"), "got: {out_decline}");
        assert_eq!(count_decline, 1);

        let (out_allow, count_allow) = run_case(true);
        assert!(!out_allow.contains("command declined by user"), "got: {out_allow}");
        assert!(out_allow.contains("not a git repository") || out_allow.contains("exit code:"), "got: {out_allow}");
        assert_eq!(count_allow, 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn readonly_and_transient_error_classifiers_work() {
        assert!(is_readonly_inspection_cmd("ls -la && head -40 README.md"));
        assert!(!is_readonly_inspection_cmd("find . -name '*.tmp' -delete"));
        assert!(!is_readonly_inspection_cmd("rg foo | xargs rm"));
        assert!(!is_readonly_inspection_cmd("echo $(rm -rf tmp)"));
        assert!(is_transient_chat_err("HTTP 503: server loading"));
        assert!(is_transient_chat_err("Connection refused (os error 111)"));
        assert!(!is_transient_chat_err("HTTP 400: invalid request"));
        assert!(!is_transient_chat_err("model entered a degenerate repetition loop"));
    }
}
