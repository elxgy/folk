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
pub const DEFAULT_MAX_TURNS: usize = 100;
const SUBAGENT_MAX_TURNS: usize = 50;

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
    /// Web search backend (`"searxng"` default, or `"brave"`, `"tavily"`, `"exa"`).
    pub search_provider: String,
    /// SearXNG base URL (default `http://127.0.0.1:8888`, locally managed by Folk).
    pub search_url: String,
    /// Optional API key for Brave / Tavily / Exa web search.
    pub search_api_key: String,
    /// When true, bypasses the narrow destructive-bash confirmation gate.
    pub allow_destructive: bool,
    /// delegate-tool nesting depth; subagents stop delegating at 1
    pub depth: usize,
    pub inspection_only: bool,
    /// Disable web_search / web_fetch for local-only roles (e.g. Goal analyst).
    pub no_web: bool,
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
            max_turns: DEFAULT_MAX_TURNS,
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
            search_provider: "searxng".to_string(),
            search_url: crate::agent::DEFAULT_SEARXNG_URL.to_string(),
            search_api_key: String::new(),
            allow_destructive: false,
            depth: 0,
            inspection_only: false,
            no_web: false,
        }
    }
}

impl Config {
    pub(super) fn turn_limit(&self) -> usize {
        if self.depth == 0 {
            self.max_turns.max(1)
        } else {
            self.max_turns.clamp(1, SUBAGENT_MAX_TURNS)
        }
    }

    /// Defaults + `FOLK_*` environment overrides.
    pub fn from_env() -> Self {
        let mut c = Config::default();
        c.apply_env(env_var);
        c
    }

    /// Apply the shared `FOLK_*` overrides to an existing configuration.
    /// GUI settings can use this after loading settings.json to preserve the
    /// same environment semantics as CLI and headless surfaces.
    pub fn apply_env(&mut self, get: impl Fn(&str) -> Option<String>) {
        if let Some(v) = get("BASE_URL") {
            if !v.trim().is_empty() {
                self.base_url = v;
            }
        }
        if let Some(v) = get("MODEL") {
            if !v.trim().is_empty() {
                self.model = v;
            }
        }
        if let Some(v) = get("API_KEY") {
            self.api_key = v.trim().to_string();
        }
        if let Some(v) = get("REASONING_EFFORT") {
            self.reasoning_effort = v.trim().to_string();
        }
        if let Some(v) = get("WORKDIR") {
            if !v.trim().is_empty() {
                self.workdir = PathBuf::from(v);
            }
        }
        if let Some(v) = get("CONTEXT_WINDOW") {
            if let Ok(n) = v.trim().parse::<usize>() {
                self.context_window = n;
            }
        }
        if let Some(v) = get("MAX_TURNS") {
            match v.trim().parse::<usize>() {
                Ok(n) => self.max_turns = n.max(1),
                Err(_) => eprintln!("folk: ignoring invalid MAX_TURNS={v:?}"),
            }
        }
        if let Some(v) = get("TEMPERATURE") {
            match v.trim().parse::<f64>() {
                Ok(n) if n.is_finite() && (0.0..=2.0).contains(&n) => self.temperature = n,
                _ => eprintln!("folk: ignoring invalid TEMPERATURE={v:?}"),
            }
        }
        if let Some(v) = get("MAX_TOKENS") {
            match v.trim().parse::<usize>() {
                Ok(n) if n > 0 => self.max_tokens = n,
                _ => eprintln!("folk: ignoring invalid MAX_TOKENS={v:?}"),
            }
        }
        if let Some(v) = get("TOOL_TIMEOUT") {
            match v.trim().parse::<u64>() {
                Ok(n) if n > 0 => self.tool_timeout_secs = n,
                _ => eprintln!("folk: ignoring invalid TOOL_TIMEOUT={v:?}"),
            }
        }
        if let Some(v) = get("MAX_OUTPUT") {
            match v.trim().parse::<usize>() {
                Ok(n) if n > 0 => self.max_output_chars = n,
                _ => eprintln!("folk: ignoring invalid MAX_OUTPUT={v:?}"),
            }
        }
        if let Some(v) = get("COMPACT") {
            match v.trim().to_ascii_lowercase().as_str() {
                "1" | "true" | "on" | "yes" => self.compact = true,
                "0" | "false" | "off" | "no" => self.compact = false,
                _ => eprintln!("folk: ignoring invalid COMPACT={v:?}"),
            }
        }
        if let Some(v) = get("NO_COMPACT") {
            if matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            ) {
                self.compact = false;
            }
        }
        if let Some(v) = get("COMPACT_THRESHOLD") {
            if let Ok(n) = v.trim().parse::<usize>() {
                self.compact_threshold = n;
            }
        }
        if let Some(v) = get("COMPACT_KEEP") {
            if let Ok(n) = v.trim().parse::<usize>() {
                self.compact_keep = n;
            }
        }
        if let Some(v) = get("SLOT_ID") {
            if let Ok(n) = v.trim().parse::<i32>() {
                self.slot_id = n;
            }
        }
        if let Some(v) = get("SLOTS") {
            if let Ok(n) = v.trim().parse::<usize>() {
                if n > 0 {
                    self.server_slots = n;
                }
            }
        }
        if let Some(v) = get("ORACLE_MODE") {
            let m = v.trim().to_ascii_lowercase();
            if matches!(m.as_str(), "off" | "confirm" | "auto") {
                self.oracle.mode = m;
            }
        }
        if let Some(v) = get("ORACLE_MODEL") {
            self.oracle.model = v.trim().to_string();
        }
        if let Some(v) = get("ORACLE_AGENT") {
            self.oracle.agent = v.trim().to_string();
        }
        if let Some(v) = get("ORACLE_MAX_CALLS") {
            if let Ok(n) = v.trim().parse::<usize>() {
                self.oracle.max_calls = n.clamp(1, 20);
            }
        }
        if let Some(v) = get("LOOP_MODE") {
            if let Some(m) = LoopMode::parse_opt(&v) {
                self.loop_cfg.mode = m;
            }
        }
        if let Some(v) = get("LOOP_PASSES") {
            if let Ok(n) = v.trim().parse::<usize>() {
                self.loop_cfg.max_passes = n.clamp(2, 5);
            }
        }
        if let Some(v) = get("LOOP_VERIFY_CMD") {
            self.loop_cfg.verify_cmd = v.trim().to_string();
        }
        self.apply_search_env(get);
    }

    pub fn apply_search_env(&mut self, get: impl Fn(&str) -> Option<String>) {
        if let Some(provider) = get("SEARCH_PROVIDER") {
            let provider = provider.trim().to_ascii_lowercase();
            let selected = match provider.as_str() {
                "" | "auto" | "searxng" => "searxng",
                "brave" | "tavily" | "exa" => &provider,
                _ => &self.search_provider,
            };
            if selected != self.search_provider {
                self.search_api_key.clear();
                self.search_provider = selected.to_string();
            }
        }
        if let Some(url) = get("SEARCH_URL").filter(|v| !v.trim().is_empty()) {
            self.search_url = url.trim().to_string();
        }
        let key = get("SEARCH_API_KEY").or_else(|| match self.search_provider.as_str() {
            "brave" => get("BRAVE_API_KEY"),
            "tavily" => get("TAVILY_API_KEY"),
            "exa" => get("EXA_API_KEY"),
            _ => None,
        });
        if let Some(key) = key {
            self.search_api_key = key.trim().to_string();
        }
    }
}

#[test]
fn provider_keys_cannot_redirect_search_or_cross_between_providers() {
    let mut cfg = Config::default();
    cfg.apply_search_env(|name| (name == "BRAVE_API_KEY").then(|| "a".into()));
    assert_eq!(cfg.search_provider, "searxng");
    cfg.apply_search_env(|name| match name {
        "SEARCH_PROVIDER" => Some("exa".into()),
        "BRAVE_API_KEY" => Some("a".into()),
        "EXA_API_KEY" => Some("b".into()),
        _ => None,
    });
    assert_eq!(cfg.search_api_key, "b");
    cfg.apply_search_env(|name| (name == "SEARCH_PROVIDER").then(|| "tavily".into()));
    assert!(cfg.search_api_key.is_empty());
}

#[test]
fn shared_environment_overrides_apply_context_and_compaction_settings() {
    let mut cfg = Config::default();
    cfg.apply_env(|name| match name {
        "CONTEXT_WINDOW" => Some("262144".into()),
        "COMPACT" => Some("off".into()),
        "COMPACT_THRESHOLD" => Some("180000".into()),
        "COMPACT_KEEP" => Some("12000".into()),
        "SLOTS" => Some("4".into()),
        "LOOP_MODE" => Some("auto".into()),
        _ => None,
    });
    assert_eq!(cfg.context_window, 262_144);
    assert!(!cfg.compact);
    assert_eq!(cfg.compact_threshold, 180_000);
    assert_eq!(cfg.compact_keep, 12_000);
    assert_eq!(cfg.server_slots, 4);
    assert_eq!(cfg.loop_cfg.mode, LoopMode::Auto);
}
