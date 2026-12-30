// Drafts persistence, scratch ("No project") workspace, and project path normalization helpers.
use super::{atomic_write, drafts_file, folk_dir};
use folk::json::{self, Value};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

/// Sentinel project key for standalone ("No project") threads and drafts.
pub(crate) const NO_PROJECT_KEY: &str = "";

pub(crate) fn scratch_workdir() -> PathBuf {
    folk_dir().join("scratch")
}

pub(crate) fn ensure_scratch_workdir() -> PathBuf {
    let dir = scratch_workdir();
    let _ = fs::create_dir_all(&dir);
    fs::canonicalize(&dir).unwrap_or(dir)
}

pub(crate) fn is_scratch_workdir(path: &Path) -> bool {
    let raw = scratch_workdir();
    if path == raw {
        return true;
    }
    let canon_scratch = fs::canonicalize(&raw).unwrap_or(raw);
    let canon_path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    canon_path == canon_scratch
}

pub(crate) fn load_saved_drafts() -> Vec<(String, String)> {
    let raw = fs::read_to_string(drafts_file()).unwrap_or_default();
    let Ok(v) = json::parse(&raw) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(Value::Arr(items)) = v.get("drafts") {
        for item in items {
            let no_proj = matches!(item.get("no_project"), Some(Value::Bool(true)));
            let p = if no_proj {
                String::new()
            } else {
                item.get_str("project").unwrap_or("").trim().to_string()
            };
            let t = item.get_str("text").unwrap_or("").to_string();
            if !t.trim().is_empty() && (no_proj || !p.is_empty()) {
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
        .filter(|(_, t)| !t.trim().is_empty())
        .map(|(p, t)| {
            let mut fields = vec![
                ("project".into(), Value::str(p.clone())),
                ("text".into(), Value::str(t.clone())),
            ];
            if p.trim().is_empty() {
                fields.push(("no_project".into(), Value::Bool(true)));
            }
            Value::obj(fields)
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
    if raw.is_empty() || is_scratch_workdir(Path::new(raw)) {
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
