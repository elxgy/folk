use super::widget_view::{validate_widget_file, validate_widget_view};
use crate::json::Value;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub fn widgets_path() -> PathBuf {
    crate::agent::folk_home_dir().join("widgets.json")
}

/// Directory storing global widget layouts, SVGs, and provider scripts (`~/.folk/widgets`).
pub fn global_widgets_dir() -> PathBuf {
    crate::agent::folk_home_dir().join("widgets")
}

/// True when `widget` is globally scoped (visible across all projects).
pub fn is_global_widget(widget: &Value) -> bool {
    widget.get_str("project").unwrap_or("").trim().is_empty()
}

fn is_safe_relative(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && !path.is_absolute()
        && !path.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
}

fn checked_file_under(base: &Path, rel: &Path) -> Option<PathBuf> {
    if !is_safe_relative(rel) {
        return None;
    }
    let root = base.canonicalize().ok()?;
    let full = root.join(rel).canonicalize().ok()?;
    (full.starts_with(&root) && full.is_file()).then_some(full)
}

/// Normalize user/agent-supplied file paths for global widgets so `~/.folk/widgets/x.json`,
/// `$HOME/.folk/widgets/x.json`, or `<folk_home>/widgets/x.json` store portably as `.folk/widgets/x.json`.
pub fn normalize_widget_file_spec(file: &str, is_global: bool) -> String {
    let trimmed = file.trim();
    if !is_global || trimmed.is_empty() {
        return trimmed.to_string();
    }
    if let Some(rest) = trimmed
        .strip_prefix("~/.folk/")
        .or_else(|| trimmed.strip_prefix("$HOME/.folk/"))
    {
        return format!(".folk/{rest}");
    }
    let p = Path::new(trimmed);
    if p.is_absolute() {
        let home = crate::agent::folk_home_dir();
        if let Ok(rel) = p.strip_prefix(&home) {
            return format!(".folk/{}", rel.to_string_lossy());
        }
        if let (Ok(hc), Ok(pc)) = (home.canonicalize(), p.canonicalize()) {
            if let Ok(rel) = pc.strip_prefix(&hc) {
                return format!(".folk/{}", rel.to_string_lossy());
            }
        }
    }
    trimmed.to_string()
}

fn resolve_in_folk_home(file: &str) -> Option<PathBuf> {
    let trimmed = file.trim();
    if trimmed.is_empty() {
        return None;
    }
    let home = crate::agent::folk_home_dir();
    if let Some(rest) = trimmed
        .strip_prefix("~/.folk/")
        .or_else(|| trimmed.strip_prefix("$HOME/.folk/"))
        .or_else(|| trimmed.strip_prefix(".folk/"))
    {
        let rel = Path::new(rest);
        if let Some(found) = checked_file_under(&home, rel) {
            return Some(found);
        }
        if !rest.starts_with("widgets/") {
            if let Some(found) = checked_file_under(&home.join("widgets"), rel) {
                return Some(found);
            }
        }
        return None;
    }
    let p = Path::new(trimmed);
    if p.is_absolute() {
        let root = home.canonicalize().ok()?;
        let full = p.canonicalize().ok()?;
        return (full.starts_with(&root) && full.is_file()).then_some(full);
    }
    if let Some(found) = checked_file_under(&home, p) {
        return Some(found);
    }
    if !trimmed.starts_with("widgets/") {
        if let Some(found) = checked_file_under(&home.join("widgets"), p) {
            return Some(found);
        }
    }
    None
}

/// Resolve a widget asset file (layout JSON, SVG, pinned text file, or open_file target).
/// For global widgets, checks `~/.folk/` (and `~/.folk/widgets/`) first, then falls back to `workdir`.
/// For project widgets, stays strictly inside `workdir`. Symlink escapes are always rejected.
pub fn resolve_widget_asset_file(
    workdir: &Path,
    is_global: bool,
    file: &str,
) -> Result<PathBuf, String> {
    let trimmed = file.trim();
    if trimmed.is_empty() {
        return Err("Widget file path is empty".to_string());
    }
    if is_global {
        if let Some(found) = resolve_in_folk_home(trimmed) {
            return Ok(found);
        }
        if !trimmed.starts_with("~/") && !trimmed.starts_with("$HOME/") {
            if let Some(found) = checked_file_under(workdir, Path::new(trimmed)) {
                return Ok(found);
            }
        }
        let home = crate::agent::folk_home_dir();
        if Path::new(trimmed).is_absolute() || trimmed.contains("..") {
            return Err(format!(
                "{trimmed} is outside {} and the active workspace",
                home.display()
            ));
        }
        return Err(format!(
            "Cannot open {trimmed}: not found in {} or workspace",
            home.join("widgets").display()
        ));
    }
    let root = workdir
        .canonicalize()
        .map_err(|err| format!("Cannot open workspace: {err}"))?;
    let rel = Path::new(trimmed);
    if !is_safe_relative(rel) {
        return Err(format!("{trimmed} is not a workspace file"));
    }
    let full = root
        .join(rel)
        .canonicalize()
        .map_err(|err| format!("Cannot open {trimmed}: {err}"))?;
    if full.starts_with(&root) && full.is_file() {
        Ok(full)
    } else {
        Err(format!("{trimmed} is not a workspace file"))
    }
}

/// When saving a global file-backed `ui` widget whose layout currently lives only inside
/// `active_project`, copy it into `~/.folk/widgets/` so it works across every project.
fn maybe_copy_global_ui_file(widget: &Value, active_project: Option<&str>) {
    if widget.get_str("kind") != Some("ui") || !is_global_widget(widget) {
        return;
    }
    let Some(file) = widget
        .get_str("file")
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return;
    };
    if resolve_in_folk_home(file).is_some() {
        return;
    }
    let Some(proj) = active_project.filter(|p| !p.trim().is_empty()) else {
        return;
    };
    let Some(src) = checked_file_under(Path::new(proj), Path::new(file)) else {
        return;
    };
    let rel_str = file.strip_prefix(".folk/").unwrap_or(file);
    let rel_path = Path::new(rel_str);
    if !is_safe_relative(rel_path) {
        return;
    }
    let home = crate::agent::folk_home_dir();
    let dest = if rel_str.starts_with("widgets/") {
        home.join(rel_path)
    } else {
        home.join("widgets").join(rel_path)
    };
    if let Some(parent) = dest.parent() {
        if fs::create_dir_all(parent).is_err() {
            return;
        }
    }
    if !dest.exists() {
        let _ = fs::copy(&src, &dest);
    }
}

pub fn load_custom_widgets() -> Vec<Value> {
    read_custom_widgets(&widgets_path()).unwrap_or_default()
}

fn read_custom_widgets(path: &Path) -> Result<Vec<Value>, String> {
    let raw = match fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("read widget registry: {error}")),
    };
    let decoded =
        crate::json::parse(&raw).map_err(|error| format!("invalid widget registry: {error}"))?;
    decoded
        .get("custom")
        .and_then(Value::as_arr)
        .map(<[Value]>::to_vec)
        .ok_or_else(|| "widget registry is missing its custom array".to_string())
}

pub fn save_custom_widgets(list: &[Value]) -> Result<(), String> {
    static NEXT_FILE: AtomicU64 = AtomicU64::new(0);
    let path = widgets_path();
    let temp = path.with_extension(format!(
        "{}.{}.tmp",
        std::process::id(),
        NEXT_FILE.fetch_add(1, Ordering::Relaxed)
    ));
    let doc = Value::obj(vec![("custom".into(), Value::arr(list.to_vec()))]);
    let write = || -> io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp)?;
        let result = file.write_all(doc.to_json().as_bytes());
        drop(file);
        let result = result.and_then(|()| fs::rename(&temp, &path));
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result
    };
    write().map_err(|error| format!("save widget registry: {error}"))
}

/// Filter widgets visible in `project`: includes global widgets (`project`
/// missing or empty) plus widgets scoped specifically to `project`.
pub fn widgets_for_project(all: &[Value], project: &str) -> Vec<Value> {
    let cur = project.trim();
    all.iter()
        .filter(|w| {
            let wp = w.get_str("project").unwrap_or("").trim();
            wp.is_empty() || wp == cur
        })
        .cloned()
        .collect()
}

/// Public wrapper so the GUI can validate widget names before creating them.
pub fn widget_slug(s: &str) -> String {
    slug(s)
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if c == ' ' || c == '_' || c == '-' {
            out.push('-');
        }
    }
    while out.contains("--") {
        out = out.replace("--", "-");
    }
    out.trim_matches('-').to_string()
}

fn widget_id_of(w: &Value) -> String {
    w.get_str("id").unwrap_or("").to_string()
}

fn widget_spec_of(w: &Value, kind: &str) -> String {
    match kind {
        "filetree" => w.get_str("root").unwrap_or("").trim().to_string(),
        "text" => {
            let f = w.get_str("file").unwrap_or("").trim();
            if !f.is_empty() {
                f.to_string()
            } else {
                w.get_str("content").unwrap_or("").trim().to_string()
            }
        }
        "list" => w.get_str("cmd").unwrap_or("").trim().to_string(),
        "ui" => w
            .get_str("file")
            .filter(|file| !file.trim().is_empty())
            .unwrap_or("inline layout")
            .trim()
            .to_string(),
        _ => String::new(),
    }
}

fn ui_widget_fields(
    args: &Value,
    old: Option<&Value>,
    old_kind: &str,
    is_global: bool,
) -> Result<Vec<(String, Value)>, String> {
    let has_view = args.get("view").is_some();
    let has_file = args.get("file").is_some();
    if has_view && has_file {
        return Err("provide either view or file for a ui widget, not both".to_string());
    }

    let source = if has_view {
        let view = args.get("view").expect("checked above");
        validate_widget_view(view)?;
        ("view".to_string(), view.clone())
    } else if has_file {
        let raw_file = args
            .get_str("file")
            .ok_or_else(|| "ui widget file must be a string".to_string())?;
        let file = normalize_widget_file_spec(raw_file, is_global);
        validate_widget_file(&file)?;
        ("file".to_string(), Value::str(file))
    } else if old_kind == "ui" {
        let old = old.ok_or_else(|| "ui widgets need a view object or file".to_string())?;
        if let Some(view) = old.get("view") {
            validate_widget_view(view)?;
            ("view".to_string(), view.clone())
        } else if let Some(raw_file) = old.get_str("file") {
            let file = normalize_widget_file_spec(raw_file, is_global);
            validate_widget_file(&file)?;
            ("file".to_string(), Value::str(file))
        } else {
            return Err("ui widgets need a view object or file".to_string());
        }
    } else {
        return Err("ui widgets need a view object or file".to_string());
    };

    let cmd = if let Some(value) = args.get("cmd") {
        let Some(cmd) = value.as_str() else {
            return Err("ui widget cmd must be a string".to_string());
        };
        cmd.trim().to_string()
    } else if old_kind == "ui" {
        old.and_then(|widget| widget.get_str("cmd"))
            .unwrap_or("")
            .trim()
            .to_string()
    } else {
        String::new()
    };

    let refresh_secs = if let Some(value) = args.get("refresh_secs") {
        let Some(seconds) = (match value {
            Value::Num(number) => Some(*number),
            _ => None,
        }) else {
            return Err("ui widget refresh_secs must be an integer from 0 to 3600".to_string());
        };
        if seconds.fract() != 0.0 || !(0.0..=3600.0).contains(&seconds) {
            return Err("ui widget refresh_secs must be an integer from 0 to 3600".to_string());
        }
        seconds
    } else if old_kind == "ui" {
        old.and_then(|widget| widget.get_num("refresh_secs"))
            .unwrap_or(0.0)
    } else {
        0.0
    };

    let mut fields = vec![source, ("cmd".into(), Value::str(cmd))];
    fields.push(("refresh_secs".into(), Value::num(refresh_secs)));
    Ok(fields)
}

/// Apply one widget action to an in-memory widget list.
/// Returns `(message, dirty)` where `dirty` means the list should be saved.
/// Pure so tests can exercise create/update/remove/scoping without touching $HOME.
pub(super) fn apply_widget_action_for_project(
    list: &mut Vec<Value>,
    args: &Value,
    active_project: Option<&str>,
) -> (String, bool) {
    let action = args
        .get_str("action")
        .unwrap_or("list")
        .trim()
        .to_ascii_lowercase();
    let resolve_project = |scope_arg: Option<&str>, fallback: &str| -> String {
        match scope_arg.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("global") => String::new(),
            Some("project") => active_project.unwrap_or("").trim().to_string(),
            _ => fallback.to_string(),
        }
    };
    match action.as_str() {
        "list" => {
            let visible = active_project
                .map(|project| widgets_for_project(list, project))
                .unwrap_or_else(|| list.clone());
            if visible.is_empty() {
                return ("no custom widgets".to_string(), false);
            }
            let parts: Vec<String> = visible
                .iter()
                .map(|w| {
                    let id = widget_id_of(w);
                    let kind = w.get_str("kind").unwrap_or("?");
                    let spec = widget_spec_of(w, kind);
                    let spec_short: String = spec.chars().take(80).collect();
                    let proj = w.get_str("project").unwrap_or("").trim();
                    let scope = if proj.is_empty() { "global" } else { "project" };
                    format!("{id}({kind}, {scope}: {spec_short})")
                })
                .collect();
            (format!("widgets: {}", parts.join(", ")), false)
        }
        "inspect" => {
            let id = slug(args.get_str("name").unwrap_or(""));
            let visible = active_project
                .map(|project| widgets_for_project(list, project))
                .unwrap_or_else(|| list.clone());
            let found = visible
                .iter()
                .find(|widget| widget.get_str("id") == Some(id.as_str()));
            match found {
                Some(widget) => (widget.to_json(), false),
                None => (
                    format!("error: no visible widget named {id} in this workspace"),
                    false,
                ),
            }
        }
        "create" => {
            let name = args.get_str("name").unwrap_or("").trim().to_string();
            let kind = args
                .get_str("kind")
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let reject_existing = matches!(args.get("replace_existing"), Some(Value::Bool(false)));
            if name.is_empty() {
                return ("error: missing name".to_string(), false);
            }
            if kind == "ui" {
                let id = slug(&name);
                if id.is_empty() {
                    return (
                        "error: widget name needs at least one letter or digit".to_string(),
                        false,
                    );
                }
                if reject_existing && list.iter().any(|widget| widget_id_of(widget) == id) {
                    return (format!("error: widget {id} already exists"), false);
                }
                let project =
                    resolve_project(args.get_str("scope"), active_project.unwrap_or("").trim());
                let is_global = project.is_empty();
                let mut fields = vec![
                    ("id".into(), Value::str(id.clone())),
                    ("name".into(), Value::str(name)),
                    ("kind".into(), Value::str(kind.clone())),
                    ("project".into(), Value::str(project)),
                ];
                match ui_widget_fields(args, None, "", is_global) {
                    Ok(ui_fields) => fields.extend(ui_fields),
                    Err(error) => return (format!("error: {error}"), false),
                }
                let widget = Value::obj(fields);
                match list.iter().position(|x| widget_id_of(x) == id) {
                    Some(i) => list[i] = widget,
                    None => list.push(widget),
                }
                return (format!("widget created: {} (ui)", id), true);
            }
            let spec = widget_spec_of(args, &kind);
            let needs = match kind.as_str() {
                "filetree" => "root",
                "text" => "file",
                "list" => "cmd",
                _ => "",
            };
            if needs.is_empty() {
                return (
                    "error: kind must be one of filetree, text, list, ui".to_string(),
                    false,
                );
            }
            if spec.is_empty() {
                return (format!("error: kind {} needs {}", kind, needs), false);
            }
            let id = slug(&name);
            if id.is_empty() {
                return (
                    "error: widget name needs at least one letter or digit".to_string(),
                    false,
                );
            }
            if reject_existing && list.iter().any(|widget| widget_id_of(widget) == id) {
                return (format!("error: widget {id} already exists"), false);
            }
            let project =
                resolve_project(args.get_str("scope"), active_project.unwrap_or("").trim());
            let mut fields = vec![
                ("id".into(), Value::str(id.clone())),
                ("name".into(), Value::str(name)),
                ("kind".into(), Value::str(kind.clone())),
                ("project".into(), Value::str(project)),
                (
                    "root".into(),
                    Value::str(args.get_str("root").unwrap_or("").trim().to_string()),
                ),
                (
                    "file".into(),
                    Value::str(args.get_str("file").unwrap_or("").trim().to_string()),
                ),
                (
                    "cmd".into(),
                    Value::str(args.get_str("cmd").unwrap_or("").trim().to_string()),
                ),
            ];
            let inline_content = args.get_str("content").unwrap_or("").trim();
            if !inline_content.is_empty() {
                fields.push(("content".into(), Value::str(inline_content.to_string())));
            }
            let w = Value::obj(fields);
            let existing = list.iter().position(|x| widget_id_of(x) == id);
            match existing {
                Some(i) => list[i] = w,
                None => list.push(w),
            }
            (format!("widget created: {} ({})", id, kind), true)
        }
        "update" => {
            let id = slug(args.get_str("name").unwrap_or(""));
            let Some(idx) = list.iter().position(|x| widget_id_of(x) == id) else {
                return (format!("error: no widget named {}", id), false);
            };
            let old = list[idx].clone();
            let new_name = {
                let n = args.get_str("new_name").unwrap_or("").trim();
                if n.is_empty() {
                    old.get_str("name").unwrap_or(&id).to_string()
                } else {
                    n.to_string()
                }
            };
            let new_id = slug(&new_name);
            if new_id.is_empty() {
                return (
                    "error: widget name needs at least one letter or digit".to_string(),
                    false,
                );
            }
            if new_id != id
                && list
                    .iter()
                    .enumerate()
                    .any(|(i, x)| i != idx && widget_id_of(x) == new_id)
            {
                return (
                    format!("error: a widget named {} already exists", new_id),
                    false,
                );
            }
            let old_kind = old.get_str("kind").unwrap_or("").to_string();
            let kind = {
                let k = args
                    .get_str("kind")
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                if k.is_empty() {
                    old_kind.clone()
                } else {
                    k
                }
            };
            if kind == "ui" {
                let old_project = old.get_str("project").unwrap_or("").trim().to_string();
                let project = resolve_project(args.get_str("scope"), &old_project);
                let is_global = project.is_empty();
                let mut fields = vec![
                    ("id".into(), Value::str(new_id.clone())),
                    ("name".into(), Value::str(new_name)),
                    ("kind".into(), Value::str(kind.clone())),
                    ("project".into(), Value::str(project)),
                ];
                match ui_widget_fields(args, Some(&old), &old_kind, is_global) {
                    Ok(ui_fields) => fields.extend(ui_fields),
                    Err(error) => return (format!("error: {error}"), false),
                }
                list[idx] = Value::obj(fields);
                let msg = if new_id != id {
                    format!("widget updated: {} → {} (ui)", id, new_id)
                } else {
                    format!("widget updated: {} (ui)", new_id)
                };
                return (msg, true);
            }
            let needs = match kind.as_str() {
                "filetree" => "root",
                "text" => "file",
                "list" => "cmd",
                _ => "",
            };
            if needs.is_empty() {
                return (
                    "error: kind must be one of filetree, text, list, ui".to_string(),
                    false,
                );
            }
            let mut spec = widget_spec_of(args, &kind);
            if spec.is_empty() && kind == old_kind {
                spec = widget_spec_of(&old, &kind);
            }
            if spec.is_empty() {
                return (format!("error: kind {} needs {}", kind, needs), false);
            }
            let keep = |key: &str, kind_key: &str, val: &str| -> Value {
                if kind_key == kind {
                    Value::str(val.to_string())
                } else {
                    Value::str(
                        args.get_str(key)
                            .unwrap_or_else(|| old.get_str(key).unwrap_or(""))
                            .trim()
                            .to_string(),
                    )
                }
            };
            let old_project = old.get_str("project").unwrap_or("").trim().to_string();
            let project = resolve_project(args.get_str("scope"), &old_project);
            let new_file = if kind == "text" {
                args.get_str("file")
                    .map(|s| s.trim().to_string())
                    .unwrap_or_else(|| {
                        if args
                            .get_str("content")
                            .map(|s| !s.trim().is_empty())
                            .unwrap_or(false)
                        {
                            String::new()
                        } else {
                            old.get_str("file").unwrap_or("").trim().to_string()
                        }
                    })
            } else {
                old.get_str("file").unwrap_or("").trim().to_string()
            };
            let new_content = if kind == "text" {
                args.get_str("content")
                    .map(|s| s.trim().to_string())
                    .unwrap_or_else(|| {
                        if !new_file.is_empty() {
                            String::new()
                        } else {
                            old.get_str("content").unwrap_or("").trim().to_string()
                        }
                    })
            } else {
                String::new()
            };
            let mut fields = vec![
                ("id".into(), Value::str(new_id.clone())),
                ("name".into(), Value::str(new_name)),
                ("kind".into(), Value::str(kind.clone())),
                ("project".into(), Value::str(project)),
                ("root".into(), keep("root", "filetree", &spec)),
                ("file".into(), Value::str(new_file)),
                ("cmd".into(), keep("cmd", "list", &spec)),
            ];
            if !new_content.is_empty() {
                fields.push(("content".into(), Value::str(new_content)));
            }
            let w = Value::obj(fields);
            list[idx] = w;
            let msg = if new_id != id {
                format!("widget updated: {} → {} ({})", id, new_id, kind)
            } else {
                format!("widget updated: {} ({})", new_id, kind)
            };
            (msg, true)
        }
        "remove" => {
            let id = slug(args.get_str("name").unwrap_or(""));
            let before = list.len();
            list.retain(|x| widget_id_of(x) != id);
            if list.len() == before {
                return (format!("error: no widget named {}", id), false);
            }
            (format!("widget removed: {}", id), true)
        }
        other => (format!("error: unknown action {}", other), false),
    }
}

pub fn widget_design_sheet() -> &'static str {
    include_str!("../../../docs/widgets.md")
}

pub fn handle_widget_tool_for_project(args: &Value, active_project: Option<&str>) -> String {
    let run = || -> Result<String, String> {
        let path = widgets_path();
        let action = args
            .get_str("action")
            .unwrap_or("list")
            .trim()
            .to_ascii_lowercase();
        if action == "schema" {
            return Ok(widget_design_sheet().to_string());
        }
        let _guard = if matches!(action.as_str(), "create" | "update" | "remove") {
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir)
                    .map_err(|error| format!("create widget directory: {error}"))?;
            }
            let lock = OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .open(path.with_extension("lock"))
                .map_err(|error| format!("open widget lock: {error}"))?;
            lock.lock()
                .map_err(|error| format!("lock widget registry: {error}"))?;
            Some(lock)
        } else {
            None
        };
        let canonical_project = active_project
            .filter(|path| !path.trim().is_empty())
            .and_then(|path| Path::new(path).canonicalize().ok())
            .map(|path| path.to_string_lossy().into_owned());
        let mut list = read_custom_widgets(&path)?;
        let effective_project = canonical_project.as_deref().or(active_project);
        let (msg, dirty) = apply_widget_action_for_project(&mut list, args, effective_project);
        if dirty {
            if matches!(action.as_str(), "create" | "update") {
                let target_id = {
                    let renamed = args.get_str("new_name").unwrap_or("").trim();
                    if !renamed.is_empty() {
                        slug(renamed)
                    } else {
                        slug(args.get_str("name").unwrap_or(""))
                    }
                };
                if let Some(saved) = list.iter().find(|w| widget_id_of(w) == target_id) {
                    maybe_copy_global_ui_file(saved, effective_project);
                }
            }
            save_custom_widgets(&list)?;
        }
        Ok(msg)
    };
    run().unwrap_or_else(|error| format!("error: {error}"))
}

pub fn handle_widget_tool(args: &Value) -> String {
    handle_widget_tool_for_project(args, None)
}
