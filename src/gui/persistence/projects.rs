// Drafts persistence and project path normalization helpers.
use super::{atomic_write, drafts_file};
use folk::json::{self, Value};
use std::env;
use std::fs;
use std::path::Path;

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


pub(crate) fn project_name(cwd: Option<&str>) -> String {
    match cwd {
        Some(c) if !c.is_empty() => Path::new(c)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| c.to_string()),
        _ => "No project".to_string(),
    }
}
