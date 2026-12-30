use crate::agent::Config;
use crate::json::Value;
use std::fs;
use std::path::PathBuf;

pub fn plan_path(cfg: &Config) -> Option<PathBuf> {
    cfg.session_dir.as_ref().map(|d| d.join("plan.json"))
}

pub fn load_plan(cfg: &Config) -> Value {
    let path = match plan_path(cfg) { Some(p) => p, None => return Value::arr(vec![]) };
    match fs::read_to_string(&path) {
        Ok(t) => crate::json::parse(&t).unwrap_or(Value::arr(vec![])),
        Err(_) => Value::arr(vec![]),
    }
}

pub fn save_plan(cfg: &Config, steps: &Value) -> Result<(), String> {
    let path = plan_path(cfg).ok_or("no session dir")?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(&path, steps.to_json()).map_err(|e| e.to_string())
}

/// Remove `plan.json` when every step in it is already `completed`.
pub fn clear_completed_plan(cfg: &Config) -> bool {
    let Some(path) = plan_path(cfg) else {
        return false;
    };
    let plan = load_plan(cfg);
    let steps = plan.as_arr().unwrap_or(&[]);
    if steps.is_empty() {
        return false;
    }
    if steps.iter().all(|s| s.get_str("status") == Some("completed")) {
        let _ = fs::remove_file(&path);
        return true;
    }
    false
}

pub fn plan_summary_line(cfg: &Config) -> String {
    let plan = load_plan(cfg);
    let steps = plan.as_arr().unwrap_or(&[]);
    if steps.is_empty() {
        return String::new();
    }
    let done = steps
        .iter()
        .filter(|s| s.get_str("status") == Some("completed"))
        .count();
    let current = steps
        .iter()
        .find(|s| s.get_str("status") == Some("in_progress"))
        .or_else(|| steps.iter().find(|s| s.get_str("status") != Some("completed")));
    let Some(cur) = current else {
        return format!("Plan {done}/{} complete", steps.len());
    };
    let cur_goal = crate::agent::one_line(cur.get_str("goal").unwrap_or(""), 72);
    let next_goals: Vec<String> = steps
        .iter()
        .filter(|s| {
            !std::ptr::eq(*s, cur) && s.get_str("status") != Some("completed")
        })
        .take(3)
        .filter_map(|s| s.get_str("goal"))
        .map(|g| crate::agent::one_line(g, 38))
        .filter(|g| !g.is_empty())
        .collect();
    if next_goals.is_empty() {
        format!("Plan {done}/{} [{cur_goal}]", steps.len())
    } else {
        let extra = steps.len().saturating_sub(done + 1 + next_goals.len());
        let more = if extra > 0 {
            format!(" (+{extra})")
        } else {
            String::new()
        };
        format!(
            "Plan {done}/{} [{cur_goal} | next: {}{more}]",
            steps.len(),
            next_goals.join("; ")
        )
    }
}

/// Subagent roles, structure-only, configurable via `~/.folk/agents.json`.
pub fn load_roles() -> Vec<(String, String)> {
    let path = crate::agent::folk_home_dir().join("agents.json");
    let raw = fs::read_to_string(&path).ok();
    if let Some(t) = raw {
        if let Ok(v) = crate::json::parse(&t) {
            if let Some(arr) = v.get("roles").and_then(|r| r.as_arr()) {
                let out: Vec<(String, String)> = arr
                    .iter()
                    .filter_map(|r| {
                        Some((
                            r.get_str("name")?.to_string(),
                            r.get_str("purpose").unwrap_or("").to_string(),
                        ))
                    })
                    .collect();
                if !out.is_empty() {
                    return out;
                }
            }
        }
    }
    vec![
        ("scout".into(), "read-only reconnaissance: locate code, files, facts; report paths and findings".into()),
        ("researcher".into(), "gather sources and evidence on a question; cite direct URLs".into()),
        ("reviewer".into(), "read-only review of a change; list findings with file:line".into()),
        ("planner".into(), "design an implementation plan; steps with verification".into()),
        ("worker".into(), "make a bounded set of edits; keep them narrow and reversible".into()),
        ("oracle".into(), "second opinion on a hard decision; weigh tradeoffs".into()),
    ]
}
