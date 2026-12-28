// Persistence for GUI settings, presets, drafts, session metadata, turn summaries, and search cache.
use super::theme::{collapse_ws, rel_time, truncate};
use folk::agent;
use folk::json::{self, Value};
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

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
    pub(crate) oracle_mode: String,
    pub(crate) oracle_model: String,
    pub(crate) oracle_agent: String,
    pub(crate) oracle_max_calls: usize,
    pub(crate) loop_mode: String,
    pub(crate) loop_max_passes: usize,
    pub(crate) loop_verify_cmd: String,
    pub(crate) project_settings: HashMap<String, agent::ProjectConfig>,
    pub(crate) stashed_prompts: Vec<String>,
}

pub(crate) fn folk_dir() -> PathBuf {
    #[cfg(test)]
    {
        std::env::temp_dir().join(format!("folk-gui-test-home-{}", std::process::id()))
    }
    #[cfg(not(test))]
    {
        agent::folk_home_dir()
    }
}

pub(crate) fn settings_file() -> PathBuf {
    folk_dir().join("settings.json")
}

pub(crate) fn pi_models_file() -> PathBuf {
    let home = env::var("HOME").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home).join(".pi").join("agent").join("models.json")
}

/// Optional one-click import from `~/.pi/agent/models.json`.
fn atomic_write(path: &Path, data: &[u8], restricted_perms: bool) -> Result<(), String> {
    let dir = path
        .parent()
        .ok_or_else(|| format!("no parent dir for {}", path.display()))?;
    fs::create_dir_all(dir).map_err(|e| format!("{}: {}", dir.display(), e))?;
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("file");
    let tmp = dir.join(format!(".{name}.tmp.{}", std::process::id()));
    fs::write(&tmp, data).map_err(|e| format!("{}: {}", tmp.display(), e))?;
    #[cfg(unix)]
    if restricted_perms {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = restricted_perms;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("{}: {}", path.display(), e)
    })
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
        max_turns: 50,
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
        chat_max_w: 880.0,
        density_compact: false,
        theme_id: super::theme::DEFAULT_THEME_ID.to_string(),
        appearance: "dark".to_string(),
        sidebar_open: true,
        sidebar_w: 320.0,
        right_panel_open: true,
        right_panel_w: 0.0,
        oracle_mode: "off".to_string(),
        oracle_model: String::new(),
        oracle_agent: "plan".to_string(),
        oracle_max_calls: 3,
        loop_mode: "auto".to_string(),
        loop_max_passes: 2,
        loop_verify_cmd: String::new(),
        project_settings: HashMap::new(),
        stashed_prompts: Vec::new(),
    };
    let primary_path = settings_file();
    let raw_opt = fs::read_to_string(&primary_path).ok().or_else(|| {
        #[cfg(not(test))]
        {
            if !primary_path.exists() {
                return agent::legacy_minag_dir()
                    .and_then(|d| fs::read_to_string(d.join("settings.json")).ok());
            }
        }
        None
    });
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
                                s.loop_max_passes = (n as usize).clamp(2, 5);
                            }
                        }
                    }
                    "loop_verify_cmd" => {
                        if let Value::Str(sv) = v {
                            s.loop_verify_cmd = sv;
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
            Value::Num(s.loop_max_passes.clamp(2, 5) as f64),
        ),
        (
            "loop_verify_cmd".to_string(),
            Value::Str(s.loop_verify_cmd.clone()),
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
    ];
    let path = settings_file();
    let preserve_from = if path.exists() {
        Some(path.clone())
    } else {
        agent::legacy_minag_dir().map(|d| d.join("settings.json"))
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

pub(crate) fn drafts_file() -> PathBuf {
    folk_dir().join("drafts.json")
}

pub(crate) fn load_saved_drafts() -> Vec<(String, String)> {
    let raw = fs::read_to_string(drafts_file()).unwrap_or_default();
    let Ok(v) = json::parse(&raw) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(Value::Arr(items)) = v.get("drafts") {
        for item in items {
            let p = item.get_str("project").unwrap_or("").trim().to_string();
            let t = item.get_str("text").unwrap_or("").to_string();
            if !p.is_empty() && !t.trim().is_empty() {
                out.push((p, t));
            }
        }
    }
    out
}

pub(crate) fn save_saved_drafts(drafts: &[(String, String)]) -> Result<(), String> {
    let path = drafts_file();
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let items: Vec<Value> = drafts
        .iter()
        .filter(|(p, t)| !p.trim().is_empty() && !t.trim().is_empty())
        .map(|(p, t)| {
            Value::obj(vec![
                ("project".into(), Value::str(p.clone())),
                ("text".into(), Value::str(t.clone())),
            ])
        })
        .collect();
    let doc = Value::obj(vec![("drafts".into(), Value::arr(items))]);
    atomic_write(&path, doc.to_json().as_bytes(), false)
}

pub(crate) fn expand_tilde(raw: &str) -> String {
    let raw = raw.trim();
    let home = env::var("HOME").unwrap_or_default();
    if !home.is_empty() {
        if let Some(rest) = raw.strip_prefix("~/") {
            return format!("{}/{}", home.trim_end_matches('/'), rest);
        } else if raw == "~" {
            return home;
        }
    }
    raw.to_string()
}

pub(crate) fn normalize_project(path: &Path) -> Result<String, String> {
    let canon = fs::canonicalize(path).map_err(|e| format!("{}: {}", path.display(), e))?;
    if !canon.is_dir() {
        return Err(format!("{} is not a directory", canon.display()));
    }
    Ok(canon.display().to_string())
}

pub(crate) fn ensure_project(list: &mut Vec<String>, path: &str) {
    let raw = path.trim();
    if raw.is_empty() {
        return;
    }
    let key = fs::canonicalize(raw)
        .map(|c| c.display().to_string())
        .unwrap_or_else(|_| raw.to_string());
    if !list.iter().any(|x| {
        if x == &key || x == raw {
            return true;
        }
        fs::canonicalize(x)
            .map(|c| c.display().to_string() == key)
            .unwrap_or(false)
    }) {
        list.push(key);
    }
}

pub(crate) fn field_str<'a>(fields: &'a [(String, Value)], key: &str) -> Option<&'a str> {
    fields.iter().find(|(k, _)| k == key).and_then(|(_, v)| match v {
        Value::Str(s) => Some(s.as_str()),
        _ => None,
    })
}

#[derive(Clone, Debug)]
pub(crate) struct TurnSummary {
    pub(crate) tools: usize,
    pub(crate) secs: u64,
    pub(crate) tok_s: Option<f32>,
}

pub(crate) fn format_turn_summary(tools: usize, secs: u64, tok_s: Option<f32>) -> String {
    let mut parts = vec!["Done".to_string()];
    if tools > 0 {
        parts.push(format!("{} tool{}", tools, if tools == 1 { "" } else { "s" }));
    }
    parts.push(format!("{secs}s"));
    if let Some(tps) = tok_s.filter(|v| v.is_finite() && *v > 0.1) {
        parts.push(format!("{tps:.1} tok/s"));
    }
    format!("@turn {}", parts.join(" · "))
}

pub(crate) fn session_turn_summaries(dir: &Path) -> Vec<TurnSummary> {
    let Ok(raw) = fs::read_to_string(dir.join("meta.json")) else {
        return Vec::new();
    };
    let Ok(v) = json::parse(&raw) else {
        return Vec::new();
    };
    v.get("turns")
        .and_then(|t| t.as_arr())
        .map(|arr| {
            arr.iter()
                .map(|item| TurnSummary {
                    tools: item.get_num("tools").unwrap_or(0.0) as usize,
                    secs: item.get_num("secs").unwrap_or(0.0) as u64,
                    tok_s: item.get_num("tok_s").map(|x| x as f32),
                })
                .collect()
        })
        .unwrap_or_default()
}

fn read_meta_obj(dir: &Path) -> Vec<(String, Value)> {
    let Ok(raw) = fs::read_to_string(dir.join("meta.json")) else {
        return Vec::new();
    };
    match json::parse(&raw) {
        Ok(Value::Obj(pairs)) => pairs,
        _ => Vec::new(),
    }
}

fn write_meta_obj(dir: &Path, pairs: Vec<(String, Value)>) {
    let _ = atomic_write(&dir.join("meta.json"), Value::Obj(pairs).to_json().as_bytes(), false);
}

pub(crate) fn append_session_turn_summary(dir: &Path, summary: &TurnSummary) {
    let mut pairs = read_meta_obj(dir);
    let mut turns = pairs
        .iter()
        .find(|(k, _)| k == "turns")
        .and_then(|(_, v)| v.as_arr().map(|a| a.to_vec()))
        .unwrap_or_default();
    let mut entry = vec![
        ("tools".into(), Value::Num(summary.tools as f64)),
        ("secs".into(), Value::Num(summary.secs as f64)),
    ];
    if let Some(tps) = summary.tok_s.filter(|v| v.is_finite() && *v > 0.1) {
        entry.push(("tok_s".into(), Value::Num(tps as f64)));
    }
    turns.push(Value::obj(entry));
    if let Some((_, v)) = pairs.iter_mut().find(|(k, _)| k == "turns") {
        *v = Value::Arr(turns);
    } else {
        pairs.push(("turns".into(), Value::Arr(turns)));
    }
    write_meta_obj(dir, pairs);
}

pub(crate) fn clean_thread_title(raw: &str) -> String {
    let mut scan = raw.trim();
    let mut first_att_name: Option<String> = None;
    loop {
        let trimmed = scan.trim_start();
        let Some(after) = trimmed.strip_prefix('[') else {
            scan = trimmed;
            break;
        };
        let Some(end) = after.find(']') else {
            scan = trimmed;
            break;
        };
        let inner = &after[..end];
        if let Some((k, name)) = inner.split_once(' ') {
            if matches!(k, "IMG" | "PDF" | "DOC" | "FILE") && !name.trim().is_empty() {
                if first_att_name.is_none() {
                    let clean_name = name.trim();
                    let base = Path::new(clean_name)
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| clean_name.to_string());
                    first_att_name = Some(base);
                }
                scan = &after[end + 1..];
                continue;
            }
        }
        scan = trimmed;
        break;
    }
    let body = collapse_ws(scan);
    if !body.is_empty() {
        body
    } else if let Some(name) = first_att_name {
        format!("Attached {name}")
    } else {
        "New thread".to_string()
    }
}

pub(crate) fn session_lines(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(raw) = fs::read_to_string(dir.join("transcript.json")) else {
        return out;
    };
    let parsed: Vec<Vec<(String, Value)>> = raw
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| match json::parse(l) {
            Ok(Value::Obj(fields)) => Some(fields),
            _ => None,
        })
        .collect();
    let turns = session_turn_summaries(dir);
    let mut turn_idx = 0usize;
    let mut oracle_calls: HashMap<String, String> = HashMap::new();
    let mut delegate_calls: HashMap<String, String> = HashMap::new();
    for (msg_i, fields) in parsed.iter().enumerate() {
        let role = field_str(fields, "role").unwrap_or("");
        let content = field_str(fields, "content").unwrap_or("");
        match role {
            "user" => {
                let msg_val = Value::Obj(fields.clone());
                let raw_text = agent::content_text_only(&msg_val);
                if raw_text.starts_with("<context_summary>") {
                    out.push("[compacted: prior context summarized]".to_string());
                } else if let Some(steer) = raw_text.strip_prefix("[User steering]: ") {
                    out.push(format!("@steer {steer}"));
                } else if is_internal_loop_message(&raw_text) {
                    let first = raw_text.lines().next().unwrap_or(raw_text.as_str()).trim();
                    out.push(format!("@loop {}", truncate(first, 140)));
                } else {
                    out.push(format!("You: {}", agent::message_display_line(&msg_val)));
                }
            }
            "assistant" => {
                if content == agent::COMPACTION_BRIDGE_ACK {
                    continue;
                }
                let has_tool_calls = fields
                    .iter()
                    .find(|(k, _)| k == "tool_calls")
                    .and_then(|(_, v)| v.as_arr())
                    .map(|a| !a.is_empty())
                    .unwrap_or(false);
                // If an internal loop pass ([Second look], [Static check], ...) immediately follows
                // this assistant message (before the next real user message), it was an intermediate
                // draft superseded by the loop — keep it collapsed inside the work group instead of
                // showing two separate agent replies.
                let followed_by_loop = !has_tool_calls
                    && parsed
                        .get(msg_i + 1)
                        .and_then(|next| {
                            if field_str(next, "role") != Some("user") {
                                return None;
                            }
                            let txt = agent::content_text_only(&Value::Obj(next.clone()));
                            Some(is_internal_loop_message(&txt))
                        })
                        .unwrap_or(false);
                if let Some(r) = field_str(fields, "reasoning_content")
                    .or_else(|| field_str(fields, "reasoning"))
                {
                    if !r.trim().is_empty() {
                        out.push(format!("thinking: {}", r));
                    }
                }
                if !content.trim().is_empty() {
                    if has_tool_calls || followed_by_loop {
                        out.push(format!("thinking: {}", content.trim()));
                    } else {
                        out.push(format!("--- final ---\n{}", content));
                        if let Some(ts) = turns.get(turn_idx) {
                            out.push(format_turn_summary(ts.tools, ts.secs, ts.tok_s));
                        }
                        turn_idx += 1;
                    }
                }
            }
            "tool" => {
                let cleaned = match content.rfind("\n[harness: ") {
                    Some(i) => &content[..i],
                    None => content,
                };
                if let Some(kind) = field_str(fields, "tool_call_id")
                    .and_then(|cid| oracle_calls.remove(cid))
                {
                    out.push(format!("@oracle {kind} · Oracle\n{cleaned}"));
                } else if let Some(hdr) = field_str(fields, "tool_call_id")
                    .and_then(|cid| delegate_calls.remove(cid))
                {
                    out.push(format!("@subagent {hdr}\n{}", truncate(cleaned, 6000)));
                } else {
                    out.push(format!("> {}", truncate(cleaned, 2000)));
                }
            }
            _ => {}
        }
        if let Some((_, Value::Arr(calls))) = fields.iter().find(|(k, _)| k == "tool_calls") {
            for call in calls {
                let name = call
                    .get("function")
                    .and_then(|f| f.get_str("name"))
                    .unwrap_or("");
                let args = call
                    .get("function")
                    .and_then(|f| f.get_str("arguments"))
                    .unwrap_or("");
                if name == "ask_oracle" {
                    let kind = match json::parse(args) {
                        Ok(Value::Obj(fs)) => field_str(&fs, "kind")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("question")
                            .to_string(),
                        _ => "question".to_string(),
                    };
                    if let Some(cid) = call.get_str("id").filter(|s| !s.is_empty()) {
                        oracle_calls.insert(cid.to_string(), kind);
                    }
                } else if name == "delegate" {
                    let hdr = match json::parse(args) {
                        Ok(Value::Obj(fs)) => {
                            if let Some((_, Value::Arr(tasks))) =
                                fs.iter().find(|(k, _)| k == "tasks")
                            {
                                let roles: Vec<&str> = tasks
                                    .iter()
                                    .map(|item| item.get_str("role").unwrap_or("worker"))
                                    .collect();
                                format!("parallel ({}): {}", roles.len(), roles.join(", "))
                            } else {
                                let role = field_str(&fs, "role")
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or("worker");
                                let task = field_str(&fs, "task").unwrap_or("");
                                format!("{role}: {}", truncate(&collapse_ws(task), 100))
                            }
                        }
                        _ => "worker".to_string(),
                    };
                    if let Some(cid) = call.get_str("id").filter(|s| !s.is_empty()) {
                        delegate_calls.insert(cid.to_string(), hdr);
                    } else {
                        out.push(format!("@subagent {hdr}"));
                    }
                } else if name == "edit_file" {
                    let path = match json::parse(args) {
                        Ok(Value::Obj(fs)) => field_str(&fs, "path")
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("file")
                            .to_string(),
                        _ => "file".to_string(),
                    };
                    out.push(format!("$ edit_file {path}"));
                } else if name == "bash" {
                    let cmd = match json::parse(args) {
                        Ok(Value::Obj(fs)) => fs
                            .iter()
                            .find(|(k, _)| k == "command")
                            .and_then(|(_, v)| v.as_str())
                            .map(|s| s.to_string()),
                        _ => None,
                    };
                    out.push(format!(
                        "$ {}",
                        truncate(&cmd.unwrap_or_else(|| args.to_string()), 300)
                    ));
                } else if !name.is_empty() {
                    out.push(format!("$ {} {}", name, truncate(args, 160)));
                }
            }
        }
    }
    out
}

fn is_internal_loop_message(text: &str) -> bool {
    text.starts_with("[Static check]:")
        || text.starts_with("[Second look]:")
        || text.starts_with("[Loop verify]:")
        || text.starts_with("[Loop review]:")
        || text.starts_with("[Fresh-context review")
        || text.starts_with("[Verify gate failed")
}

/// Remove the last assistant answer (and any tool calls following the last
/// user message) from `transcript.json` so Regenerate can re-run cleanly.
pub(crate) fn rewind_transcript_to_last_user(dir: &Path) -> Option<String> {
    let tx = dir.join("transcript.json");
    let mut msgs = agent::load_transcript_file(&tx);
    let last_user_idx = msgs.iter().rposition(|m| {
        if m.get_str("role") != Some("user") {
            return false;
        }
        let text = agent::content_text_only(m);
        !text.starts_with("<context_summary>")
            && !text.starts_with("[User steering]: ")
            && !is_internal_loop_message(&text)
    })?;
    let prompt = agent::content_text_only(&msgs[last_user_idx]);
    let removed_had_final = msgs[last_user_idx + 1..].iter().any(|m| {
        if m.get_str("role") != Some("assistant") {
            return false;
        }
        let has_tools = m
            .get("tool_calls")
            .and_then(|v| v.as_arr())
            .map(|a| !a.is_empty())
            .unwrap_or(false);
        let c = m.get_str("content").unwrap_or("");
        !has_tools && !c.trim().is_empty() && c != agent::COMPACTION_BRIDGE_ACK
    });
    msgs.truncate(last_user_idx + 1);
    let body = msgs
        .iter()
        .map(|m| m.to_json())
        .collect::<Vec<_>>()
        .join("\n");
    let _ = atomic_write(&tx, body.as_bytes(), false);
    if removed_had_final {
        let mut pairs = read_meta_obj(dir);
        if let Some((_, Value::Arr(ref mut turns))) = pairs.iter_mut().find(|(k, _)| k == "turns")
        {
            if !turns.is_empty() {
                turns.pop();
            }
            write_meta_obj(dir, pairs);
        }
    }
    Some(prompt)
}

/// Fork a session's `transcript.json` into a new sibling session dir without
/// modifying the original. When `up_to_final_ordinal` is `Some(k)`, stops right
/// after the `k`-th visible assistant final message (0-based).
pub(crate) fn branch_session(
    src_dir: &Path,
    up_to_final_ordinal: Option<usize>,
    workdir: &Path,
) -> Result<PathBuf, String> {
    let tx_path = src_dir.join("transcript.json");
    let msgs = agent::load_transcript_file(&tx_path);
    if msgs.is_empty() {
        return Err("Cannot branch an empty session".to_string());
    }
    let is_final = |m: &Value| -> bool {
        if m.get_str("role") != Some("assistant") {
            return false;
        }
        let has_tools = m
            .get("tool_calls")
            .and_then(|v| v.as_arr())
            .map(|a| !a.is_empty())
            .unwrap_or(false);
        let c = m.get_str("content").unwrap_or("");
        !has_tools && !c.trim().is_empty() && c != agent::COMPACTION_BRIDGE_ACK
    };
    let slice: &[Value] = if let Some(target_ord) = up_to_final_ordinal {
        let mut ord = 0usize;
        let mut cut = msgs.len();
        for (i, m) in msgs.iter().enumerate() {
            if is_final(m) {
                if ord == target_ord {
                    cut = i + 1;
                    break;
                }
                ord += 1;
            }
        }
        &msgs[..cut]
    } else {
        &msgs
    };
    let kept_finals = slice.iter().filter(|m| is_final(m)).count();
    let dst = agent::new_session_dir(None);
    fs::create_dir_all(&dst).map_err(|e| format!("cannot create branch dir: {e}"))?;
    let body = slice
        .iter()
        .map(|m| m.to_json())
        .collect::<Vec<_>>()
        .join("\n");
    atomic_write(&dst.join("transcript.json"), body.as_bytes(), false)
        .map_err(|e| format!("cannot write branch transcript: {e}"))?;
    let src_attach = src_dir.join("attachments");
    if src_attach.is_dir() {
        let dst_attach = dst.join("attachments");
        let _ = fs::create_dir_all(&dst_attach);
        if let Ok(rd) = fs::read_dir(&src_attach) {
            for e in rd.flatten() {
                if e.path().is_file() {
                    let _ = fs::copy(e.path(), dst_attach.join(e.file_name()));
                }
            }
        }
    }
    let orig_title = session_title(src_dir).unwrap_or_else(|| "Thread".to_string());
    let branch_title = if orig_title.starts_with("Branch · ") {
        orig_title
    } else {
        format!("Branch · {orig_title}")
    };
    let effective_cwd = session_cwd(src_dir)
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| workdir.to_path_buf());
    let src_turns = session_turn_summaries(src_dir);
    let kept_turns: Vec<Value> = src_turns
        .into_iter()
        .take(kept_finals)
        .map(|ts| {
            let mut entry = vec![
                ("tools".into(), Value::Num(ts.tools as f64)),
                ("secs".into(), Value::Num(ts.secs as f64)),
            ];
            if let Some(tps) = ts.tok_s.filter(|v| v.is_finite() && *v > 0.1) {
                entry.push(("tok_s".into(), Value::Num(tps as f64)));
            }
            Value::obj(entry)
        })
        .collect();
    write_meta_obj(
        &dst,
        vec![
            ("title".into(), Value::str(branch_title)),
            ("cwd".into(), Value::str(effective_cwd.display().to_string())),
            ("turns".into(), Value::Arr(kept_turns)),
        ],
    );
    Ok(dst)
}

pub(crate) fn session_cwd(dir: &Path) -> Option<String> {
    let raw = fs::read_to_string(dir.join("meta.json")).ok()?;
    let Value::Obj(fields) = json::parse(&raw).ok()? else {
        return None;
    };
    fields
        .iter()
        .find(|(k, _)| k == "cwd")
        .and_then(|(_, v)| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(|s| {
            fs::canonicalize(&s)
                .map(|p| p.display().to_string())
                .unwrap_or(s)
        })
}

pub(crate) fn project_name(cwd: Option<&str>) -> String {
    match cwd {
        Some(c) if !c.is_empty() => Path::new(c)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| c.to_string()),
        _ => "No project".to_string(),
    }
}

pub(crate) fn session_activity(dir: &Path) -> std::time::SystemTime {
    let dir_t = fs::metadata(dir)
        .and_then(|m| m.modified())
        .unwrap_or(std::time::UNIX_EPOCH);
    let tx_t = fs::metadata(dir.join("transcript.json"))
        .and_then(|m| m.modified())
        .unwrap_or(std::time::UNIX_EPOCH);
    if tx_t > dir_t {
        tx_t
    } else {
        dir_t
    }
}

pub(crate) fn session_title(dir: &Path) -> Option<String> {
    let raw = fs::read_to_string(dir.join("meta.json")).ok()?;
    let Value::Obj(fields) = json::parse(&raw).ok()? else {
        return None;
    };
    fields
        .iter()
        .find(|(k, _)| k == "title")
        .and_then(|(_, v)| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub(crate) fn write_session_meta_title(dir: &Path, cwd: &Path, title: &str) {
    let mut pairs = read_meta_obj(dir);
    let set = |pairs: &mut Vec<(String, Value)>, key: &str, val: Value| {
        if let Some((_, existing)) = pairs.iter_mut().find(|(k, _)| k == key) {
            *existing = val;
        } else {
            pairs.push((key.to_string(), val));
        }
    };
    set(
        &mut pairs,
        "cwd",
        Value::str(cwd.to_string_lossy().as_ref()),
    );
    set(&mut pairs, "title", Value::str(title.trim().to_string()));
    write_meta_obj(dir, pairs);
}

pub(crate) fn load_sessions(active: Option<&Path>) -> Vec<(PathBuf, String, String)> {
    let root = folk_dir().join("sessions");
    let mut entries: Vec<(PathBuf, std::time::SystemTime)> = Vec::new();
    let mut seen_names: std::collections::HashSet<std::ffi::OsString> =
        std::collections::HashSet::new();
    if let Ok(rd) = fs::read_dir(&root) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if let Some(name) = p.file_name() {
                    seen_names.insert(name.to_os_string());
                }
                entries.push((p.clone(), session_activity(&p)));
            }
        }
    }
    #[cfg(not(test))]
    if let Some(legacy) = agent::legacy_minag_dir() {
        if let Ok(rd) = fs::read_dir(legacy.join("sessions")) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    let is_new = p
                        .file_name()
                        .map(|n| seen_names.insert(n.to_os_string()))
                        .unwrap_or(false);
                    if is_new {
                        entries.push((p.clone(), session_activity(&p)));
                    }
                }
            }
        }
    }
    entries.retain(|(p, _)| p.join("transcript.json").exists() || Some(p.as_path()) == active);
    entries.sort_by(|a, b| b.1.cmp(&a.1));
    entries
        .into_iter()
        .map(|(p, t)| {
            let label = session_title(&p).unwrap_or_else(|| {
                session_lines(&p)
                    .into_iter()
                    .find_map(|l| l.strip_prefix("You: ").map(clean_thread_title))
                    .unwrap_or_else(|| {
                        let name = p
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| p.display().to_string());
                        if !name.is_empty() && name.chars().all(|c| c.is_ascii_digit() || c == '-')
                        {
                            "New thread".to_string()
                        } else {
                            name
                        }
                    })
            });
            (p, truncate(&label, 80), rel_time(t))
        })
        .collect()
}

/// Extract searchable plain text from a session's transcript (user + assistant
/// content only, ignoring system prompt and tool blobs) for sidebar search.
pub(crate) fn load_session_search_text(dir: &Path) -> String {
    let tx = dir.join("transcript.json");
    let Ok(raw) = fs::read_to_string(&tx) else {
        return String::new();
    };
    let mut parts: Vec<String> = Vec::new();
    for line in raw.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let Ok(v) = json::parse(line) else {
            continue;
        };
        let role = v.get_str("role").unwrap_or("");
        if role == "user" || role == "assistant" {
            let c = agent::content_text_only(&v);
            if !c.starts_with("<context_summary>") && c != agent::COMPACTION_BRIDGE_ACK {
                let flat = collapse_ws(&c);
                if !flat.is_empty() {
                    parts.push(flat);
                }
            }
        }
    }
    parts.join(" · ")
}

#[cfg(test)]
pub(crate) static TEST_SETTINGS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_helpers_dedupe_and_expand() {
        let mut list: Vec<String> = Vec::new();
        ensure_project(&mut list, "/a");
        ensure_project(&mut list, "/b");
        ensure_project(&mut list, "/a");
        ensure_project(&mut list, "  ");
        assert_eq!(list, vec!["/a".to_string(), "/b".to_string()]);
        let home = env::var("HOME").unwrap_or_default();
        assert_eq!(
            expand_tilde("~/x/y"),
            format!("{}/x/y", home.trim_end_matches('/'))
        );
        assert_eq!(expand_tilde("~"), home);
        assert_eq!(expand_tilde("/abs/path"), "/abs/path");
        let tmp = std::env::temp_dir();
        assert!(normalize_project(&tmp).is_ok());
        assert!(normalize_project(Path::new("/definitely/not/a/dir-xyz")).is_err());
    }

    #[test]
    fn session_lines_replays_tools_compaction_and_turn_summaries() {
        let dir = std::env::temp_dir().join(format!(
            "minag-session-lines-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _ = fs::create_dir_all(&dir);
        let rows = [
            r#"{"role":"system","content":"sys"}"#.to_string(),
            r#"{"role":"user","content":"<context_summary>\nold\n</context_summary>"}"#.to_string(),
            format!(
                r#"{{"role":"assistant","content":"{}"}}"#,
                agent::COMPACTION_BRIDGE_ACK
            ),
            r#"{"role":"user","content":"list files"}"#.to_string(),
            r#"{"role":"assistant","content":"","tool_calls":[{"id":"c1","type":"function","function":{"name":"bash","arguments":"{\"command\":\"ls -la\"}"}}]}"#.to_string(),
            r#"{"role":"tool","tool_call_id":"c1","content":"exit code: 0\nhello.txt\n[harness: turn 1/50 | ctx ~100/8192 (1%) | 1s]"}"#.to_string(),
            r#"{"role":"assistant","content":"","reasoning_content":"let me plan","tool_calls":[{"id":"c2","type":"function","function":{"name":"plan","arguments":"{\"steps\":[{\"goal\":\"x\",\"status\":\"pending\"}]}"}}]}"#.to_string(),
            r#"{"role":"tool","tool_call_id":"c2","content":"plan saved: 1 steps"}"#.to_string(),
            r#"{"role":"assistant","content":"there is hello.txt"}"#.to_string(),
        ];
        fs::write(dir.join("transcript.json"), rows.join("\n")).unwrap();
        append_session_turn_summary(
            &dir,
            &TurnSummary {
                tools: 2,
                secs: 4,
                tok_s: Some(38.2),
            },
        );
        let lines = session_lines(&dir);
        assert_eq!(lines[0], "[compacted: prior context summarized]");
        assert_eq!(lines[1], "You: list files");
        assert_eq!(lines[2], "$ ls -la");
        assert!(lines[3].starts_with("> exit code: 0\nhello.txt"));
        assert!(!lines[3].contains("[harness:"), "harness meter hidden from UI");
        assert_eq!(lines[4], "thinking: let me plan");
        assert!(lines[5].starts_with("$ plan "));
        assert_eq!(lines[6], "> plan saved: 1 steps");
        assert_eq!(lines[7], "--- final ---\nthere is hello.txt");
        assert_eq!(lines[8], "@turn Done · 2 tools · 4s · 38.2 tok/s");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rewind_transcript_removes_last_answer_only() {
        let dir = std::env::temp_dir().join(format!(
            "minag-rewind-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _ = fs::create_dir_all(&dir);
        let rows = [
            r#"{"role":"system","content":"sys"}"#,
            r#"{"role":"user","content":"first"}"#,
            r#"{"role":"assistant","content":"one"}"#,
            r#"{"role":"user","content":"second"}"#,
            r#"{"role":"assistant","content":"two"}"#,
        ];
        fs::write(dir.join("transcript.json"), rows.join("\n")).unwrap();
        let prompt = rewind_transcript_to_last_user(&dir).unwrap();
        assert_eq!(prompt, "second");
        let after = agent::load_transcript_file(&dir.join("transcript.json"));
        assert_eq!(after.len(), 4);
        assert_eq!(after[3].get_str("content"), Some("second"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rewind_transcript_handles_multimodal_and_skips_steering() {
        let dir = std::env::temp_dir().join(format!(
            "folk-rewind-mm-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _ = fs::create_dir_all(&dir);
        let rows = [
            r#"{"role":"system","content":"sys"}"#,
            r#"{"role":"user","content":[{"type":"text","text":"inspect image"}]}"#,
            r#"{"role":"assistant","content":"draft"}"#,
            r#"{"role":"user","content":"[User steering]: tighten it"}"#,
            r#"{"role":"assistant","content":"final"}"#,
        ];
        fs::write(dir.join("transcript.json"), rows.join("\n")).unwrap();
        let prompt = rewind_transcript_to_last_user(&dir).unwrap();
        assert_eq!(prompt, "inspect image");
        let after = agent::load_transcript_file(&dir.join("transcript.json"));
        assert_eq!(after.len(), 2);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn session_lines_keeps_preamble_before_tool_calls() {
        let dir = std::env::temp_dir().join(format!(
            "folk-preamble-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _ = fs::create_dir_all(&dir);
        let rows = [
            r#"{"role":"system","content":"sys"}"#,
            r#"{"role":"user","content":"go"}"#,
            r#"{"role":"assistant","content":"Checking files now.","tool_calls":[{"id":"c1","type":"function","function":{"name":"bash","arguments":"{\"command\":\"ls\"}"}}]}"#,
            r#"{"role":"tool","tool_call_id":"c1","content":"exit code: 0\na.rs"}"#,
            r#"{"role":"assistant","content":"Done."}"#,
        ];
        fs::write(dir.join("transcript.json"), rows.join("\n")).unwrap();
        let lines = session_lines(&dir);
        assert!(lines.iter().any(|l| l == "thinking: Checking files now."));
        assert!(!lines.iter().any(|l| l == "--- final ---\nChecking files now."));
        assert!(lines.iter().any(|l| l == "--- final ---\nDone."));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn session_lines_and_rewind_filter_internal_loop_messages_and_canonicalize_cwd() {
        let base = std::env::temp_dir().join(format!(
            "folk-loop-persist-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let real_dir = base.join("real");
        let link_dir = base.join("link");
        let sess = base.join("sess");
        let _ = fs::create_dir_all(&real_dir);
        let _ = fs::create_dir_all(&sess);
        let _ = std::os::unix::fs::symlink(&real_dir, &link_dir);
        write_meta_obj(
            &sess,
            vec![("cwd".into(), Value::str(link_dir.display().to_string()))],
        );
        assert_eq!(
            session_cwd(&sess),
            Some(fs::canonicalize(&real_dir).unwrap().display().to_string())
        );
        let rows = [
            r#"{"role":"system","content":"sys"}"#,
            r#"{"role":"user","content":"fix bug"}"#,
            r#"{"role":"assistant","content":"try 1"}"#,
            r#"{"role":"user","content":"[Loop verify]: check `cargo test` failed (exit 101):\nerr"}"#,
            r#"{"role":"assistant","content":"try 2"}"#,
            r#"{"role":"user","content":"[Loop review]:\n- missing edge case"}"#,
            r#"{"role":"assistant","content":"try 3"}"#,
            r#"{"role":"user","content":"[Static check]:\n### cargo check (exit 101)\nerr"}"#,
            r#"{"role":"assistant","content":"try 4"}"#,
            r#"{"role":"user","content":"[Second look]:\n- simplify branch"}"#,
            r#"{"role":"assistant","content":"final"}"#,
        ];
        fs::write(sess.join("transcript.json"), rows.join("\n")).unwrap();
        let lines = session_lines(&sess);
        assert!(lines.iter().any(|l| l.starts_with("@loop [Loop verify]:")));
        assert!(lines.iter().any(|l| l.starts_with("@loop [Loop review]:")));
        assert!(lines.iter().any(|l| l.starts_with("@loop [Static check]:")));
        assert!(lines.iter().any(|l| l.starts_with("@loop [Second look]:")));
        assert!(!lines.iter().any(|l| l.starts_with("You: [Loop")));
        assert!(!lines.iter().any(|l| l.starts_with("You: [Static")));
        let finals: Vec<&String> = lines
            .iter()
            .filter(|l| l.starts_with("--- final ---\n"))
            .collect();
        assert_eq!(finals, vec!["--- final ---\nfinal"]);
        assert!(!lines.iter().any(|l| l.starts_with("You: [Second")));
        assert_eq!(rewind_transcript_to_last_user(&sess).as_deref(), Some("fix bug"));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn ensure_project_dedupes_symlinks_and_branch_session_forks_cleanly() {
        let base = std::env::temp_dir().join(format!(
            "minag-sym-branch-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let real_dir = base.join("real");
        let link_dir = base.join("link");
        let _ = fs::create_dir_all(&real_dir);
        let _ = std::os::unix::fs::symlink(&real_dir, &link_dir);
        let mut projects = Vec::new();
        ensure_project(&mut projects, &real_dir.display().to_string());
        ensure_project(&mut projects, &link_dir.display().to_string());
        assert_eq!(projects.len(), 1, "symlink must dedupe to one project");

        let src = base.join("src-session");
        let _ = fs::create_dir_all(&src);
        let rows = [
            r#"{"role":"system","content":"sys"}"#,
            r#"{"role":"user","content":"one"}"#,
            r#"{"role":"assistant","content":"ans1"}"#,
            r#"{"role":"user","content":"two"}"#,
            r#"{"role":"assistant","content":"ans2"}"#,
        ];
        fs::write(src.join("transcript.json"), rows.join("\n")).unwrap();
        write_session_meta_title(&src, &real_dir, "Orig");
        let forked = branch_session(&src, Some(0), &real_dir).unwrap();
        let fmsgs = agent::load_transcript_file(&forked.join("transcript.json"));
        assert_eq!(fmsgs.len(), 3);
        assert_eq!(fmsgs[2].get_str("content"), Some("ans1"));
        assert_eq!(session_title(&forked).as_deref(), Some("Branch · Orig"));
        let _ = fs::remove_dir_all(&forked);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn oracle_and_stash_settings_roundtrip() {
        let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut s = load_settings();
        s.oracle_mode = "confirm".into();
        s.oracle_model = "opencode-go/deepseek-v4-pro".into();
        s.oracle_agent = "plan".into();
        s.oracle_max_calls = 5;
        s.stashed_prompts = vec!["draft 1".into(), "draft 2".into()];
        save_settings(&s).unwrap();
        let loaded = load_settings();
        assert_eq!(loaded.oracle_mode, "confirm");
        assert_eq!(loaded.oracle_model, "opencode-go/deepseek-v4-pro");
        assert_eq!(loaded.oracle_agent, "plan");
        assert_eq!(loaded.oracle_max_calls, 5);
        assert_eq!(loaded.stashed_prompts, vec!["draft 1".to_string(), "draft 2".to_string()]);
    }

    #[test]
    fn theme_and_appearance_settings_roundtrip() {
        let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut s = load_settings();
        s.theme_id = "elbe-nocturne".into();
        s.appearance = "light".into();
        s.loop_mode = "verify".into();
        s.loop_max_passes = 4;
        s.loop_verify_cmd = "cargo test".into();
        save_settings(&s).unwrap();
        let loaded = load_settings();
        assert_eq!(loaded.theme_id, "elbe-nocturne");
        assert_eq!(loaded.appearance, "light");
        assert_eq!(loaded.loop_mode, "auto");
        assert_eq!(loaded.loop_max_passes, 4);
        assert_eq!(loaded.loop_verify_cmd, "cargo test");
    }

    #[test]
    fn project_settings_roundtrip() {
        let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut s = load_settings();
        let proj = "/tmp/folk-proj-roundtrip-demo".to_string();
        s.project_settings.insert(
            proj.clone(),
            agent::ProjectConfig {
                verify_cmd: Some("go vet ./...".to_string()),
                loop_mode: Some(agent::LoopMode::Deep),
                reasoning_effort: Some(String::new()),
            },
        );
        save_settings(&s).unwrap();
        let loaded = load_settings();
        let entry = loaded.project_settings.get(&proj).expect("saved project entry");
        assert_eq!(entry.verify_cmd.as_deref(), Some("go vet ./..."));
        assert_eq!(entry.loop_mode, Some(agent::LoopMode::Deep));
        assert_eq!(entry.reasoning_effort.as_deref(), Some(""));
    }

    #[test]
    fn clean_thread_title_strips_attachment_header_tags() {
        assert_eq!(
            clean_thread_title("[IMG assets/folk-icon-512.png]\nDescribe this"),
            "Describe this"
        );
        assert_eq!(
            clean_thread_title("[IMG a.png] [FILE src/main.rs]   check both"),
            "check both"
        );
        assert_eq!(
            clean_thread_title("[IMG assets/folk-icon-512.png]"),
            "Attached folk-icon-512.png"
        );
        assert_eq!(clean_thread_title("   "), "New thread");
    }

    #[test]
    fn session_lines_replays_ask_oracle_as_card() {
        let dir = std::env::temp_dir().join(format!("folk-oracle-replay-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let tx = [
            r#"{"role":"user","content":"Review boundaries"}"#,
            r#"{"role":"assistant","content":"","tool_calls":[{"id":"call_o1","type":"function","function":{"name":"ask_oracle","arguments":"{\"kind\":\"review\",\"question\":\"Check DEC-0006\"}"}}]}"#,
            "{\"role\":\"tool\",\"tool_call_id\":\"call_o1\",\"content\":\"## Verdict\\nSound deferral.\\n[harness: turn 1/20 | ctx ~100/8192 (1%) | 2s]\"}",
            r#"{"role":"assistant","content":"Done."}"#,
        ]
        .join("\n");
        fs::write(dir.join("transcript.json"), tx).unwrap();
        let lines = session_lines(&dir);
        assert!(!lines.iter().any(|l| l.starts_with("$ ask_oracle")));
        assert!(lines
            .iter()
            .any(|l| l == "@oracle review · Oracle\n## Verdict\nSound deferral."));
        let _ = fs::remove_dir_all(&dir);
    }
}
