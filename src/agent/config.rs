use crate::agent::{env_var, LoopConfig, LoopMode, OracleConfig};
use std::path::PathBuf;

/// Qwen4 on the local Basalt endpoint (8082) is the default target; every
/// surface starts from `Config::default()` / `Config::from_env()` so the
/// defaults can never drift between CLI, GUI, ACP, MCP, web and daemon.
pub const DEFAULT_BASE_URL: &str = "http://127.0.0.1:8082/v1";
pub const DEFAULT_MODEL: &str = "Qwen4-35B-A3B";
/// Reasoning models (e.g. Qwen4-35B) routinely burn >4k tokens
/// thinking on non-trivial tasks, so default to 16,384.
pub const DEFAULT_MAX_TOKENS: usize = 16_384;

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
    /// Total inference slots detected on the server (`0` = unknown / auto-detect).
    pub server_slots: usize,
    /// Sparse frontier advisor configuration (OpenCode CLI).
    pub oracle: OracleConfig,
    /// Optional iterative loop mode (`Off | Auto | Refine | Deep | Verify | Race`).
    pub loop_cfg: LoopConfig,
    /// Optional web search backend (`""` / `"auto"` = open sources, `"searxng"`, `"brave"`, `"tavily"`, `"exa"`).
    pub search_provider: String,
    /// Self-hosted SearXNG base URL (e.g. `http://localhost:8080`).
    pub search_url: String,
    /// Optional API key for Brave / Tavily / Exa web search.
    pub search_api_key: String,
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
            server_slots: 0,
            oracle: OracleConfig::default(),
            loop_cfg: LoopConfig::default(),
            search_provider: String::new(),
            search_url: String::new(),
            search_api_key: String::new(),
            allow_destructive: false,
            depth: 0,
        }
    }
}

impl Config {
    /// Defaults + `FOLK_*` environment overrides.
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
        if let Some(v) = env_var("SLOTS") {
            if let Ok(n) = v.trim().parse::<usize>() {
                if n > 0 {
                    c.server_slots = n;
                }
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
        if let Some(v) = env_var("SEARCH_PROVIDER") {
            let p = v.trim().to_ascii_lowercase();
            if matches!(p.as_str(), "" | "auto" | "searxng" | "brave" | "tavily" | "exa") {
                c.search_provider = p;
            }
        }
        if let Some(v) = env_var("SEARCH_URL") {
            let u = v.trim().to_string();
            if !u.is_empty() {
                c.search_url = u;
            }
        }
        if let Some(v) = env_var("SEARCH_API_KEY") {
            c.search_api_key = v.trim().to_string();
        } else if let Some(v) = env_var("BRAVE_API_KEY") {
            if !v.trim().is_empty() {
                c.search_provider = "brave".to_string();
                c.search_api_key = v.trim().to_string();
            }
        } else if let Some(v) = env_var("TAVILY_API_KEY") {
            if !v.trim().is_empty() {
                c.search_provider = "tavily".to_string();
                c.search_api_key = v.trim().to_string();
            }
        } else if let Some(v) = env_var("EXA_API_KEY") {
            if !v.trim().is_empty() {
                c.search_provider = "exa".to_string();
                c.search_api_key = v.trim().to_string();
            }
        }
        c
    }
}
