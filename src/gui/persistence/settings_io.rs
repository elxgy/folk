// Settings & preset JSON load/save + Pi models importer.
use super::{atomic_write, ensure_project, pi_models_file, settings_file};
use folk::agent;
use folk::json::{self, Value};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FloatingWidgetLayout {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) w: f32,
    pub(crate) h: f32, // 0.0 = auto-fit content height
    pub(crate) z: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PresetEntry {
    pub(crate) label: String,
    pub(crate) base_url: String,
    pub(crate) model: String,
}

pub(crate) fn default_presets() -> Vec<PresetEntry> {
    vec![PresetEntry {
        label: "Qwen4-35B · 8082".to_string(),
        base_url: "http://127.0.0.1:8082/v1".to_string(),
        model: "Qwen4-35B-A3B".to_string(),
    }]
}

pub(crate) struct GuiSettings {
    pub(crate) base_url: String,
    pub(crate) model: String,
    pub(crate) api_key: String,
    pub(crate) max_turns: usize,
    pub(crate) temperature: f64,
    pub(crate) reasoning_effort: String,
    pub(crate) max_tokens: usize,
    pub(crate) compact: bool,
    pub(crate) compact_threshold: usize,
    pub(crate) workdir: String,
    pub(crate) projects: Vec<String>,
    pub(crate) projects_known: bool,
    pub(crate) presets: Vec<PresetEntry>,
    pub(crate) presets_known: bool,
    pub(crate) ui_scale: f32,
    pub(crate) chat_max_w: f32,
    pub(crate) density_compact: bool,
    pub(crate) theme_id: String,
    pub(crate) appearance: String,
    pub(crate) sidebar_open: bool,
    pub(crate) sidebar_w: f32,
    pub(crate) right_panel_open: bool,
    pub(crate) right_panel_w: f32,
    pub(crate) terminal_height: f32,
    pub(crate) oracle_mode: String,
    pub(crate) oracle_model: String,
    pub(crate) oracle_agent: String,
    pub(crate) oracle_max_calls: usize,
    pub(crate) loop_mode: String,
    pub(crate) loop_max_passes: usize,
    pub(crate) loop_verify_cmd: String,
    pub(crate) search_provider: String,
    pub(crate) search_url: String,
    pub(crate) search_api_key: String,
    pub(crate) project_settings: HashMap<String, agent::ProjectConfig>,
    pub(crate) stashed_prompts: Vec<String>,
    pub(crate) last_ctx_window: usize,
    pub(crate) last_ctx_slots: usize,
    pub(crate) last_ctx_base_url: String,
    pub(crate) last_ctx_model: String,
    pub(crate) floating_widgets: HashMap<String, FloatingWidgetLayout>,
}

pub(crate) fn load_pi_presets() -> Vec<PresetEntry> {
    let path = pi_models_file();
    let Ok(raw) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    let Ok(v) = json::parse(&raw) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(Value::Obj(providers)) = v.get("providers") {
        for (pname, pval) in providers {
            let base_url = pval.get_str("baseUrl").unwrap_or("").trim().to_string();
            if !(base_url.starts_with("http://") || base_url.starts_with("https://")) {
                continue;
            }
            if let Some(models) = pval.get("models").and_then(|m| m.as_arr()) {
                for m in models {
                    let id = m.get_str("id").unwrap_or("").trim();
                    if id.is_empty() {
                        continue;
                    }
                    let port_tag = base_url
                        .rsplit(':')
                        .next()
                        .and_then(|r| r.split('/').next())
                        .unwrap_or("");
                    let label = if !port_tag.is_empty() && port_tag.chars().all(|c| c.is_ascii_digit())
                    {
                        format!("{id} · {port_tag}")
                    } else {
                        format!("{id} · {pname}")
                    };
                    out.push(PresetEntry {
                        label,
                        base_url: base_url.clone(),
                        model: id.to_string(),
                    });
                }
            }
        }
    }
    out
}

pub(crate) fn load_settings() -> GuiSettings {
    let mut s = GuiSettings {
        base_url: agent::DEFAULT_BASE_URL.to_string(),
        model: agent::DEFAULT_MODEL.to_string(),
        api_key: String::new(),
        max_turns: agent::DEFAULT_MAX_TURNS,
        temperature: 0.2,
        reasoning_effort: String::new(),
        max_tokens: agent::DEFAULT_MAX_TOKENS,
        compact: true,
        compact_threshold: 0,
        workdir: String::new(),
        projects: Vec::new(),
        projects_known: false,
        presets: default_presets(),
        presets_known: false,
        ui_scale: 1.0,
        chat_max_w: 736.0,
        density_compact: false,
        theme_id: crate::gui::theme::DEFAULT_THEME_ID.to_string(),
        appearance: "dark".to_string(),
        sidebar_open: true,
        sidebar_w: 320.0,
        right_panel_open: true,
        right_panel_w: 0.0,
        terminal_height: crate::gui::terminal::DEFAULT_TERMINAL_HEIGHT,
        oracle_mode: "off".to_string(),
        oracle_model: String::new(),
        oracle_agent: "plan".to_string(),
        oracle_max_calls: 3,
        loop_mode: "auto".to_string(),
        loop_max_passes: 2,
        loop_verify_cmd: String::new(),
        search_provider: "searxng".to_string(),
        search_url: agent::DEFAULT_SEARXNG_URL.to_string(),
        search_api_key: String::new(),
        project_settings: HashMap::new(),
        stashed_prompts: Vec::new(),
        last_ctx_window: 0,
        last_ctx_slots: 0,
        last_ctx_base_url: String::new(),
        last_ctx_model: String::new(),
        floating_widgets: HashMap::new(),
    };
    let primary_path = settings_file();
    let raw_opt = fs::read_to_string(&primary_path).ok();
    if let Some(raw) = raw_opt {
        if let Ok(Value::Obj(fields)) = json::parse(&raw) {
            for (k, v) in fields {
                match k.as_str() {
                    "base_url" => {
                        if let Value::Str(sv) = v {
                            if !sv.trim().is_empty() {
                                s.base_url = sv;
                            }
                        }
                    }
                    "model" => {
                        if let Value::Str(sv) = v {
                            if !sv.trim().is_empty() {
                                s.model = sv;
                            }
                        }
                    }
                    "api_key" => {
                        if let Value::Str(sv) = v {
                            s.api_key = sv;
                        }
                    }
                    "max_turns" => {
                        if let Value::Num(n) = v {
                            if n.is_finite() && n >= 1.0 {
                                s.max_turns = (n as usize).clamp(1, 500);
                            }
                        }
                    }
                    "temperature" => {
                        if let Value::Num(n) = v {
                            if n.is_finite() && (0.0..=2.0).contains(&n) {
                                s.temperature = n;
                            }
                        }
                    }
                    "reasoning_effort" => {
                        if let Value::Str(sv) = v {
                            s.reasoning_effort = sv;
                        }
                    }
                    "max_tokens" => {
                        if let Value::Num(n) = v {
                            if n > 0.0 {
                                s.max_tokens = n as usize;
                            }
                        }
                    }
                    "compact" => {
                        if let Value::Bool(b) = v {
                            s.compact = b;
                        }
                    }
                    "compact_threshold" => {
                        if let Value::Num(n) = v {
                            s.compact_threshold = n.max(0.0) as usize;
                        }
                    }
                    "workdir" => {
                        if let Value::Str(sv) = v {
                            s.workdir = sv;
                        }
                    }
                    "projects" => {
                        if let Value::Arr(items) = v {
                            s.projects_known = true;
                            s.projects = items
                                .into_iter()
                                .filter_map(|it| match it {
                                    Value::Str(p) => Some(p),
                                    _ => None,
                                })
                                .filter(|p| !p.trim().is_empty())
                                .collect();
                        }
                    }
                    "presets" => {
                        if let Value::Arr(items) = v {
                            s.presets_known = true;
                            let parsed: Vec<PresetEntry> = items
                                .into_iter()
                                .filter_map(|it| {
                                    let base_url = it.get_str("base_url")?.trim().to_string();
                                    let model = it.get_str("model")?.trim().to_string();
                                    let label = it
                                        .get_str("label")
                                        .map(|x| x.trim().to_string())
                                        .filter(|x| !x.is_empty())
                                        .unwrap_or_else(|| model.clone());
                                    if base_url.is_empty() || model.is_empty() {
                                        None
                                    } else {
                                        Some(PresetEntry {
                                            label,
                                            base_url,
                                            model,
                                        })
                                    }
                                })
                                .collect();
                            s.presets = parsed;
                        }
                    }
                    "ui_scale" => {
                        if let Value::Num(n) = v {
                            s.ui_scale = (n as f32).clamp(0.85, 1.5);
                        }
                    }
                    "chat_max_w" => {
                        if let Value::Num(n) = v {
                            s.chat_max_w = (n as f32).clamp(680.0, 1200.0);
                        }
                    }
                    "density_compact" => {
                        if let Value::Bool(b) = v {
                            s.density_compact = b;
                        }
                    }
                    "theme_id" => {
                        if let Value::Str(sv) = v {
                            let trimmed = sv.trim();
                            if !trimmed.is_empty() {
                                s.theme_id = trimmed.to_string();
                            }
                        }
                    }
                    "appearance" => {
                        if let Value::Str(sv) = v {
                            let a = sv.trim().to_ascii_lowercase();
                            if matches!(a.as_str(), "dark" | "light") {
                                s.appearance = a;
                            }
                        }
                    }
                    "sidebar_open" => {
                        if let Value::Bool(b) = v {
                            s.sidebar_open = b;
                        }
                    }
                    "sidebar_w" => {
                        if let Value::Num(n) = v {
                            s.sidebar_w = (n as f32).clamp(240.0, 420.0);
                        }
                    }
                    "right_panel_open" => {
                        if let Value::Bool(b) = v {
                            s.right_panel_open = b;
                        }
                    }
                    "right_panel_w" => {
                        if let Value::Num(n) = v {
                            let w = n as f32;
                            s.right_panel_w = if w >= 260.0 {
                                w.clamp(260.0, 600.0)
                            } else {
                                0.0
                            };
                        }
                    }
                    "terminal_height" => {
                        if let Value::Num(n) = v {
                            let h = n as f32;
                            if h.is_finite() && h >= 140.0 {
                                s.terminal_height = h.clamp(
                                    crate::gui::terminal::MIN_TERMINAL_HEIGHT,
                                    720.0,
                                );
                            }
                        }
                    }
                    "oracle_mode" => {
                        if let Value::Str(sv) = v {
                            let m = sv.trim().to_ascii_lowercase();
                            if matches!(m.as_str(), "off" | "confirm" | "auto") {
                                s.oracle_mode = m;
                            }
                        }
                    }
                    "oracle_model" => {
                        if let Value::Str(sv) = v {
                            s.oracle_model = sv;
                        }
                    }
                    "oracle_agent" => {
                        if let Value::Str(sv) = v {
                            s.oracle_agent = sv;
                        }
                    }
                    "oracle_max_calls" => {
                        if let Value::Num(n) = v {
                            if n >= 1.0 {
                                s.oracle_max_calls = (n as usize).clamp(1, 20);
                            }
                        }
                    }
                    "loop_mode" => {
                        if let Value::Str(sv) = v {
                            if let Some(m) = agent::LoopMode::parse_opt(&sv) {
                                s.loop_mode = m.as_str().to_string();
                            }
                        }
                    }
                    "loop_max_passes" => {
                        if let Value::Num(n) = v {
                            if n >= 2.0 {
                                s.loop_max_passes = (n as usize).clamp(2, 4);
                            }
                        }
                    }
                    "loop_verify_cmd" => {
                        if let Value::Str(sv) = v {
                            s.loop_verify_cmd = sv;
                        }
                    }
                    "search_provider" => {
                        if let Value::Str(sv) = v {
                            let p = sv.trim().to_ascii_lowercase();
                            if matches!(p.as_str(), "" | "auto" | "searxng") {
                                s.search_provider = "searxng".to_string();
                            } else if matches!(p.as_str(), "brave" | "tavily" | "exa") {
                                s.search_provider = p;
                            }
                        }
                    }
                    "search_url" => {
                        if let Value::Str(sv) = v {
                            let trimmed = sv.trim();
                            if !trimmed.is_empty() {
                                s.search_url = trimmed.to_string();
                            }
                        }
                    }
                    "search_api_key" => {
                        if let Value::Str(sv) = v {
                            s.search_api_key = sv.trim().to_string();
                        }
                    }
                    "project_settings" => {
                        if let Value::Obj(entries) = v {
                            for (k, pv) in entries {
                                let cfg = agent::ProjectConfig::from_value(&pv);
                                if cfg.is_empty() {
                                    continue;
                                }
                                let key = fs::canonicalize(Path::new(&k))
                                    .map(|p| p.display().to_string())
                                    .unwrap_or(k);
                                s.project_settings.insert(key, cfg);
                            }
                        }
                    }
                    "stashed_prompts" => {
                        if let Value::Arr(items) = v {
                            s.stashed_prompts = items
                                .into_iter()
                                .filter_map(|it| match it {
                                    Value::Str(p) => Some(p),
                                    _ => None,
                                })
                                .filter(|p| !p.trim().is_empty())
                                .take(10)
                                .collect();
                        }
                    }
                    "last_ctx_window" => {
                        if let Value::Num(n) = v {
                            if n >= 0.0 {
                                s.last_ctx_window = n.round() as usize;
                            }
                        }
                    }
                    "last_ctx_slots" => {
                        if let Value::Num(n) = v {
                            if n >= 0.0 {
                                s.last_ctx_slots = n.round() as usize;
                            }
                        }
                    }
                    "last_ctx_base_url" => {
                        if let Value::Str(sv) = v {
                            s.last_ctx_base_url = sv;
                        }
                    }
                    "last_ctx_model" => {
                        if let Value::Str(sv) = v {
                            s.last_ctx_model = sv;
                        }
                    }
                    "floating_widgets" => {
                        if let Value::Obj(entries) = v {
                            for (wid, lv) in entries {
                                if wid.trim().is_empty() {
                                    continue;
                                }
                                let x = lv.get_num("x").unwrap_or(24.0) as f32;
                                let y = lv.get_num("y").unwrap_or(64.0) as f32;
                                let w = (lv.get_num("w").unwrap_or(340.0) as f32).clamp(220.0, 960.0);
                                let raw_h = lv.get_num("h").unwrap_or(0.0) as f32;
                                let h = if raw_h <= 1.0 {
                                    0.0
                                } else {
                                    raw_h.clamp(120.0, 860.0)
                                };
                                let z = lv.get_num("z").unwrap_or(1.0).max(0.0).round() as u64;
                                if x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite() {
                                    s.floating_widgets
                                        .insert(wid, FloatingWidgetLayout { x, y, w, h, z });
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    let mut deduped = Vec::new();
    for p in &s.projects {
        ensure_project(&mut deduped, p);
    }
    s.projects = deduped;
    s
}

pub(crate) fn save_settings(s: &GuiSettings) -> Result<(), String> {
    let presets_val = Value::Arr(
        s.presets
            .iter()
            .map(|p| {
                Value::obj(vec![
                    ("label".into(), Value::str(p.label.clone())),
                    ("base_url".into(), Value::str(p.base_url.clone())),
                    ("model".into(), Value::str(p.model.clone())),
                ])
            })
            .collect(),
    );
    let mut merged = vec![
        ("base_url".to_string(), Value::Str(s.base_url.clone())),
        ("model".to_string(), Value::Str(s.model.clone())),
        ("api_key".to_string(), Value::Str(s.api_key.clone())),
        ("max_turns".to_string(), Value::Num(s.max_turns as f64)),
        ("temperature".to_string(), Value::Num(s.temperature)),
        (
            "reasoning_effort".to_string(),
            Value::Str(s.reasoning_effort.clone()),
        ),
        ("max_tokens".to_string(), Value::Num(s.max_tokens as f64)),
        ("compact".to_string(), Value::Bool(s.compact)),
        (
            "compact_threshold".to_string(),
            Value::Num(s.compact_threshold as f64),
        ),
        ("workdir".to_string(), Value::Str(s.workdir.clone())),
        (
            "projects".to_string(),
            Value::Arr(s.projects.iter().map(|p| Value::Str(p.clone())).collect()),
        ),
        ("presets".to_string(), presets_val),
        ("ui_scale".to_string(), Value::Num(s.ui_scale as f64)),
        ("chat_max_w".to_string(), Value::Num(s.chat_max_w as f64)),
        ("density_compact".to_string(), Value::Bool(s.density_compact)),
        ("theme_id".to_string(), Value::Str(s.theme_id.clone())),
        ("appearance".to_string(), Value::Str(s.appearance.clone())),
        ("sidebar_open".to_string(), Value::Bool(s.sidebar_open)),
        ("sidebar_w".to_string(), Value::Num(s.sidebar_w as f64)),
        (
            "right_panel_open".to_string(),
            Value::Bool(s.right_panel_open),
        ),
        (
            "right_panel_w".to_string(),
            Value::Num(s.right_panel_w as f64),
        ),
        (
            "terminal_height".to_string(),
            Value::Num(s.terminal_height.round() as f64),
        ),
        ("oracle_mode".to_string(), Value::Str(s.oracle_mode.clone())),
        (
            "oracle_model".to_string(),
            Value::Str(s.oracle_model.clone()),
        ),
        (
            "oracle_agent".to_string(),
            Value::Str(s.oracle_agent.clone()),
        ),
        (
            "oracle_max_calls".to_string(),
            Value::Num(s.oracle_max_calls.clamp(1, 20) as f64),
        ),
        ("loop_mode".to_string(), Value::Str(s.loop_mode.clone())),
        (
            "loop_max_passes".to_string(),
            Value::Num(s.loop_max_passes.clamp(2, 4) as f64),
        ),
        (
            "loop_verify_cmd".to_string(),
            Value::Str(s.loop_verify_cmd.clone()),
        ),
        (
            "search_provider".to_string(),
            Value::Str(s.search_provider.clone()),
        ),
        ("search_url".to_string(), Value::Str(s.search_url.clone())),
        (
            "search_api_key".to_string(),
            Value::Str(s.search_api_key.clone()),
        ),
        (
            "project_settings".to_string(),
            {
                let mut items: Vec<(&String, &agent::ProjectConfig)> = s
                    .project_settings
                    .iter()
                    .filter(|(_, cfg)| !cfg.is_empty())
                    .collect();
                items.sort_by(|a, b| a.0.cmp(b.0));
                Value::Obj(
                    items
                        .into_iter()
                        .map(|(k, cfg)| (k.clone(), cfg.to_value()))
                        .collect(),
                )
            },
        ),
        (
            "stashed_prompts".to_string(),
            Value::Arr(
                s.stashed_prompts
                    .iter()
                    .filter(|p| !p.trim().is_empty())
                    .take(10)
                    .map(|p| Value::Str(p.clone()))
                    .collect(),
            ),
        ),
        (
            "last_ctx_window".to_string(),
            Value::Num(s.last_ctx_window as f64),
        ),
        (
            "last_ctx_slots".to_string(),
            Value::Num(s.last_ctx_slots as f64),
        ),
        (
            "last_ctx_base_url".to_string(),
            Value::Str(s.last_ctx_base_url.clone()),
        ),
        (
            "last_ctx_model".to_string(),
            Value::Str(s.last_ctx_model.clone()),
        ),
        (
            "floating_widgets".to_string(),
            {
                let mut items: Vec<(&String, &FloatingWidgetLayout)> =
                    s.floating_widgets.iter().collect();
                items.sort_by(|a, b| a.0.cmp(b.0));
                Value::Obj(
                    items
                        .into_iter()
                        .map(|(k, l)| {
                            (
                                k.clone(),
                                Value::obj(vec![
                                    ("x".into(), Value::Num(l.x.round() as f64)),
                                    ("y".into(), Value::Num(l.y.round() as f64)),
                                    ("w".into(), Value::Num(l.w.round() as f64)),
                                    ("h".into(), Value::Num(l.h.round() as f64)),
                                    ("z".into(), Value::Num(l.z as f64)),
                                ]),
                            )
                        })
                        .collect(),
                )
            },
        ),
    ];
    let path = settings_file();
    let preserve_from = if path.exists() {
        Some(path.clone())
    } else {
        None
    };
    if let Some(src) = preserve_from {
        if let Ok(raw) = fs::read_to_string(src) {
            if let Ok(Value::Obj(existing)) = json::parse(&raw) {
                for (k, v) in existing {
                    if !merged.iter().any(|(mk, _)| mk == &k) {
                        merged.push((k, v));
                    }
                }
            }
        }
    }
    atomic_write(&path, Value::Obj(merged).to_json().as_bytes(), true)?;
    Ok(())
}
