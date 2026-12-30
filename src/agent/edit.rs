use crate::json::Value;
use std::borrow::Cow;
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::UNIX_EPOCH;

static EDIT_SEQ: AtomicU64 = AtomicU64::new(1);
const MAX_DIFF_LINES: usize = 60;
const MAX_EDIT_FILE_BYTES: usize = 8 * 1024 * 1024;

fn path_write_lock(path: &Path) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    let map = LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
    if guard.len() > 256 {
        guard.retain(|_, lock| Arc::strong_count(lock) > 1);
    }
    guard
        .entry(path.to_path_buf())
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

/// Lightweight revision token (`rev:<len>:<mtime_ns>`) for optimistic
/// stale-edit detection without re-reading the file.
pub fn file_revision_token(path: &Path) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    Some(format!("rev:{}:{mtime}", meta.len()))
}

pub fn edit_file_tool_def() -> Value {
    Value::obj(vec![
        ("type".into(), Value::str("function")),
        (
            "function".into(),
            Value::obj(vec![
                ("name".into(), Value::str("edit_file")),
                (
                    "description".into(),
                    Value::str(
                        "Replace an exact snippet in a workspace file (empty old_str creates a new file; existing files require overwrite: true) and return a unified diff. Falls back to unique whitespace-tolerant line matching if exact match misses.",
                    ),
                ),
                (
                    "parameters".into(),
                    Value::obj(vec![
                        ("type".into(), Value::str("object")),
                        (
                            "properties".into(),
                            Value::obj(vec![
                                (
                                    "path".into(),
                                    Value::obj(vec![
                                        ("type".into(), Value::str("string")),
                                        (
                                            "description".into(),
                                            Value::str("Workspace-relative file path."),
                                        ),
                                    ]),
                                ),
                                (
                                    "old_str".into(),
                                    Value::obj(vec![
                                        ("type".into(), Value::str("string")),
                                        (
                                            "description".into(),
                                            Value::str(
                                                "Snippet to replace (empty string creates a new file; requires overwrite: true to replace an existing file).",
                                            ),
                                        ),
                                    ]),
                                ),
                                (
                                    "new_str".into(),
                                    Value::obj(vec![
                                        ("type".into(), Value::str("string")),
                                        (
                                            "description".into(),
                                            Value::str("Replacement text (or full content when creating)."),
                                        ),
                                    ]),
                                ),
                                (
                                    "replace_all".into(),
                                    Value::obj(vec![
                                        ("type".into(), Value::str("boolean")),
                                        (
                                            "description".into(),
                                            Value::str("Replace all exact occurrences (default false)."),
                                        ),
                                    ]),
                                ),
                                (
                                    "overwrite".into(),
                                    Value::obj(vec![
                                        ("type".into(), Value::str("boolean")),
                                        (
                                            "description".into(),
                                            Value::str("Allow replacing an entire existing file when old_str is empty (default false)."),
                                        ),
                                    ]),
                                ),
                                (
                                    "expected_rev".into(),
                                    Value::obj(vec![
                                        ("type".into(), Value::str("string")),
                                        (
                                            "description".into(),
                                            Value::str("Optional revision token from repo_map read to reject stale edits."),
                                        ),
                                    ]),
                                ),
                            ]),
                        ),
                        (
                            "required".into(),
                            Value::arr(vec![
                                Value::str("path"),
                                Value::str("old_str"),
                                Value::str("new_str"),
                            ]),
                        ),
                    ]),
                ),
            ]),
        ),
    ])
}

fn resolve_workspace_path(workdir: &Path, raw: &str) -> Result<(PathBuf, String), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("error: path is empty".to_string());
    }
    let rel = Path::new(trimmed);
    if rel
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return Err(format!("error: path '{trimmed}' escapes workspace ('..' not allowed)"));
    }
    let canon_wd = fs::canonicalize(workdir).unwrap_or_else(|_| workdir.to_path_buf());
    let candidate = if rel.is_relative() {
        canon_wd.join(rel)
    } else {
        rel.to_path_buf()
    };
    let mut anc = candidate.as_path();
    while !anc.exists() {
        let Some(parent) = anc.parent() else {
            return Err(format!("error: path '{trimmed}' has no existing ancestor"));
        };
        anc = parent;
    }
    let canon_anc = fs::canonicalize(anc)
        .map_err(|e| format!("error: cannot resolve '{trimmed}': {e}"))?;
    if !canon_anc.starts_with(&canon_wd) {
        return Err(format!("error: path '{trimmed}' escapes workspace"));
    }
    let full = if candidate.exists() {
        fs::canonicalize(&candidate)
            .map_err(|e| format!("error: cannot resolve '{trimmed}': {e}"))?
    } else {
        let tail = candidate
            .strip_prefix(anc)
            .unwrap_or_else(|_| Path::new(""));
        canon_anc.join(tail)
    };
    if !full.starts_with(&canon_wd) {
        return Err(format!("error: path '{trimmed}' escapes workspace"));
    }
    let display_rel = full
        .strip_prefix(&canon_wd)
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| trimmed.to_string());
    Ok((full, display_rel))
}

fn atomic_write_file(path: &Path, content: &str) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("error: no parent directory for {}", path.display()))?;
    fs::create_dir_all(parent).map_err(|e| format!("error: mkdir {}: {e}", parent.display()))?;
    let permissions = match fs::metadata(path) {
        Ok(metadata) => Some(metadata.permissions()),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => {
            return Err(format!(
                "error: cannot inspect permissions for {}: {e}",
                path.display()
            ))
        }
    };
    let seq = EDIT_SEQ.fetch_add(1, Ordering::Relaxed);
    let fname = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("file");
    let tmp = parent.join(format!(".folk-edit-{fname}.{}.{}", std::process::id(), seq));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|e| format!("error: create temp file failed: {e}"))?;
    if let Some(permissions) = permissions {
        if let Err(e) = file.set_permissions(permissions) {
            drop(file);
            let _ = fs::remove_file(&tmp);
            return Err(format!(
                "error: cannot preserve permissions for {}: {e}",
                path.display()
            ));
        }
    }
    if let Err(e) = file.write_all(content.as_bytes()).and_then(|_| file.sync_data()) {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(format!("error: write failed: {e}"));
    }
    drop(file);
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("error: rename failed: {e}")
    })
}

fn line_number_at(haystack: &str, byte_idx: usize) -> usize {
    haystack[..byte_idx].bytes().filter(|&b| b == b'\n').count() + 1
}

fn split_lines_keep_lf(s: &str) -> Vec<&str> {
    if s.is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<&str> = s.split('\n').collect();
    if s.ends_with('\n') {
        lines.pop();
    }
    lines
}

fn build_unified_diff(rel: &str, before: &str, after: &str) -> String {
    let b_norm: Cow<'_, str> = if before.contains("\r\n") {
        Cow::Owned(before.replace("\r\n", "\n"))
    } else {
        Cow::Borrowed(before)
    };
    let a_norm: Cow<'_, str> = if after.contains("\r\n") {
        Cow::Owned(after.replace("\r\n", "\n"))
    } else {
        Cow::Borrowed(after)
    };
    let bl = split_lines_keep_lf(&b_norm);
    let al = split_lines_keep_lf(&a_norm);
    let min_len = bl.len().min(al.len());
    let mut prefix = 0;
    while prefix < min_len && bl[prefix] == al[prefix] {
        prefix += 1;
    }
    let mut b_end = bl.len();
    let mut a_end = al.len();
    while b_end > prefix && a_end > prefix && bl[b_end - 1] == al[a_end - 1] {
        b_end -= 1;
        a_end -= 1;
    }
    let ctx = 2usize;
    let b_start = prefix.saturating_sub(ctx);
    let a_start = prefix.saturating_sub(ctx);
    let b_hunk_end = (b_end + ctx).min(bl.len());
    let a_hunk_end = (a_end + ctx).min(al.len());
    let b_count = b_hunk_end.saturating_sub(b_start);
    let a_count = a_hunk_end.saturating_sub(a_start);

    let mut out = String::new();
    out.push_str(&format!(
        "--- a/{rel}\n+++ b/{rel}\n@@ -{},{} +{},{} @@\n",
        b_start + 1,
        b_count,
        a_start + 1,
        a_count
    ));
    let mut emitted = 0usize;
    let mut truncated = false;
    let mut push_line = |sign: char, text: &str| {
        if emitted >= MAX_DIFF_LINES {
            truncated = true;
            return;
        }
        out.push(sign);
        out.push_str(text);
        out.push('\n');
        emitted += 1;
    };
    for line in &bl[b_start..prefix] {
        push_line(' ', line);
    }
    for line in &bl[prefix..b_end] {
        push_line('-', line);
    }
    for line in &al[prefix..a_end] {
        push_line('+', line);
    }
    for line in &bl[b_end..b_hunk_end] {
        push_line(' ', line);
    }
    if truncated {
        out.push_str("... (diff truncated)\n");
    }
    out.trim_end_matches('\n').to_string()
}

fn leading_ws(s: &str) -> &str {
    let end = s.len() - s.trim_start_matches([' ', '\t']).len();
    &s[..end]
}

fn reindent_replacement(old_first: &str, matched_first: &str, new_norm: &str) -> String {
    let old_ws = leading_ws(old_first);
    let mat_ws = leading_ws(matched_first);
    let mut out = Vec::new();
    for line in new_norm.split('\n') {
        if line.trim().is_empty() {
            out.push(String::new());
            continue;
        }
        let line_ws = leading_ws(line);
        let rest = &line[line_ws.len()..];
        let adjusted = if !old_ws.is_empty() && line_ws.starts_with(old_ws) {
            format!("{mat_ws}{}{rest}", &line_ws[old_ws.len()..])
        } else if old_ws.is_empty() && !mat_ws.is_empty() {
            format!("{mat_ws}{line_ws}{rest}")
        } else {
            line.to_string()
        };
        out.push(adjusted);
    }
    out.join("\n")
}

fn nearest_line_hints(content: &str, old_str: &str) -> String {
    let needle = old_str
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    if needle.is_empty() {
        return String::new();
    }
    let needle_low = needle.to_ascii_lowercase();
    let tokens: Vec<&str> = needle_low
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|t| t.len() >= 2)
        .collect();
    let mut scored: Vec<(usize, usize, &str)> = Vec::new();
    for (idx, line) in content.lines().enumerate() {
        let low = line.to_ascii_lowercase();
        let mut score = 0usize;
        if low.trim().contains(&needle_low) || needle_low.contains(low.trim()) && !low.trim().is_empty() {
            score += 10;
        }
        for tok in &tokens {
            if low.contains(tok) {
                score += 2;
            }
        }
        if score >= 2 {
            scored.push((score, idx + 1, line));
        }
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.truncate(2);
    if scored.is_empty() {
        return String::new();
    }
    let mut hint = String::from("\nClosest lines:");
    for (_, lno, text) in scored {
        let snippet: String = text.chars().take(120).collect();
        hint.push_str(&format!("\n  {lno}: {snippet}"));
    }
    hint
}

pub fn apply_edit_file(
    workdir: &Path,
    path: &str,
    old_str: &str,
    new_str: &str,
    replace_all: bool,
) -> Result<String, String> {
    apply_edit_file_checked(workdir, path, old_str, new_str, replace_all, false, None)
}

pub fn apply_edit_file_checked(
    workdir: &Path,
    path: &str,
    old_str: &str,
    new_str: &str,
    replace_all: bool,
    overwrite: bool,
    expected_rev: Option<&str>,
) -> Result<String, String> {
    let (full, rel) = resolve_workspace_path(workdir, path)?;
    let lock = path_write_lock(&full);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let existed = full.exists();
    if let Some(expected) = expected_rev.map(str::trim).filter(|s| !s.is_empty()) {
        let actual = file_revision_token(&full).unwrap_or_else(|| "missing".to_string());
        if actual != expected {
            return Err(format!(
                "error: {rel} changed on disk (expected {expected}, current {actual}); re-read before editing"
            ));
        }
    }
    if old_str.is_empty() {
        if existed && !overwrite {
            return Err(format!(
                "error: {rel} already exists; pass a non-empty old_str to replace a snippet, or pass overwrite: true (with expected_rev) to replace the whole file"
            ));
        }
        atomic_write_file(&full, new_str)?;
        let line_count = split_lines_keep_lf(new_str).len();
        let rev = file_revision_token(&full)
            .map(|r| format!(" [{r}]"))
            .unwrap_or_default();
        return Ok(if existed {
            format!("wrote {rel} ({line_count} lines){rev}")
        } else {
            format!("created {rel} ({line_count} lines){rev}")
        });
    }
    if !existed {
        return Err(format!("error: file not found: {rel}"));
    }
    let meta = fs::metadata(&full)
        .map_err(|e| format!("error: cannot stat {rel}: {e}"))?;
    if meta.len() as usize > MAX_EDIT_FILE_BYTES {
        return Err(format!(
            "error: {rel} exceeds the {} MiB edit_file limit",
            MAX_EDIT_FILE_BYTES / (1024 * 1024)
        ));
    }
    let before = fs::read_to_string(&full)
        .map_err(|e| format!("error: cannot read {rel} as UTF-8: {e}"))?;

    // Pass 1: exact match.
    let exact_positions: Vec<usize> = before.match_indices(old_str).map(|(i, _)| i).collect();
    if exact_positions.len() == 1 || (replace_all && !exact_positions.is_empty()) {
        let after = if replace_all {
            before.replace(old_str, new_str)
        } else {
            before.replacen(old_str, new_str, 1)
        };
        if after == before {
            return Ok(format!("no change in {rel} (old_str == new_str)"));
        }
        atomic_write_file(&full, &after)?;
        let diff = build_unified_diff(&rel, &before, &after);
        return Ok(if replace_all && exact_positions.len() > 1 {
            format!("replaced {} occurrences in {rel}\n{diff}", exact_positions.len())
        } else {
            diff
        });
    }
    if exact_positions.len() > 1 {
        let lines: Vec<String> = exact_positions
            .iter()
            .take(8)
            .map(|&idx| line_number_at(&before, idx).to_string())
            .collect();
        return Err(format!(
            "error: old_str matches {} locations in {rel} (lines {}). Add surrounding context or pass replace_all: true.",
            exact_positions.len(),
            lines.join(", ")
        ));
    }

    // Pass 2: unique line-trimmed fallback (only when exact match missed and !replace_all).
    if !replace_all {
        let had_crlf = before.contains("\r\n");
        let b_norm = before.replace("\r\n", "\n");
        let o_norm = old_str.replace("\r\n", "\n");
        let n_norm = new_str.replace("\r\n", "\n");
        let b_lines = split_lines_keep_lf(&b_norm);
        let o_lines = split_lines_keep_lf(&o_norm);
        if !o_lines.is_empty() && o_lines.len() <= b_lines.len() {
            let mut hits = Vec::new();
            for start in 0..=(b_lines.len() - o_lines.len()) {
                let matched = o_lines
                    .iter()
                    .enumerate()
                    .all(|(k, ol)| b_lines[start + k].trim() == ol.trim());
                if matched {
                    hits.push(start);
                }
            }
            if hits.len() == 1 {
                let start = hits[0];
                let end = start + o_lines.len();
                let reindented = reindent_replacement(o_lines[0], b_lines[start], &n_norm);
                let new_block_lines = split_lines_keep_lf(&reindented);
                let mut rebuilt: Vec<&str> = Vec::with_capacity(
                    b_lines.len() - o_lines.len() + new_block_lines.len(),
                );
                rebuilt.extend_from_slice(&b_lines[..start]);
                rebuilt.extend_from_slice(&new_block_lines);
                rebuilt.extend_from_slice(&b_lines[end..]);
                let mut after_norm = rebuilt.join("\n");
                if b_norm.ends_with('\n') {
                    after_norm.push('\n');
                }
                let after = if had_crlf {
                    after_norm.replace('\n', "\r\n")
                } else {
                    after_norm
                };
                if after == before {
                    return Ok(format!("no change in {rel}"));
                }
                atomic_write_file(&full, &after)?;
                let diff = build_unified_diff(&rel, &before, &after);
                return Ok(format!("{diff}\n(matched with whitespace tolerance)"));
            }
            if hits.len() > 1 {
                let lines: Vec<String> = hits
                    .iter()
                    .take(8)
                    .map(|i| (i + 1).to_string())
                    .collect();
                return Err(format!(
                    "error: old_str matches {} locations (whitespace-tolerant) in {rel} (lines {}). Add more context.",
                    hits.len(),
                    lines.join(", ")
                ));
            }
        }
    }

    let hints = nearest_line_hints(&before, old_str);
    Err(format!("error: old_str not found in {rel}.{hints}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_repo(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "folk-edit-test-{tag}-{}-{}",
            std::process::id(),
            EDIT_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn exact_edit_returns_unified_diff() {
        let dir = temp_repo("exact");
        let f = dir.join("demo.rs");
        fs::write(&f, "fn main() {\n    let x = 1;\n    println!(\"{x}\");\n}\n").unwrap();
        let res = apply_edit_file(&dir, "demo.rs", "let x = 1;", "let x = 42;", false).unwrap();
        assert!(res.contains("--- a/demo.rs"));
        assert!(res.contains("-    let x = 1;"));
        assert!(res.contains("+    let x = 42;"));
        assert!(fs::read_to_string(&f).unwrap().contains("let x = 42;"));
        let _ = fs::remove_dir_all(&dir);
    }


    #[cfg(unix)]
    #[test]
    fn exact_edit_preserves_executable_mode() {
        use std::fs::Permissions;
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_repo("mode");
        let file = dir.join("run.sh");
        fs::write(&file, "echo old\n").unwrap();
        fs::set_permissions(&file, Permissions::from_mode(0o755)).unwrap();

        apply_edit_file(&dir, "run.sh", "old", "new", false).unwrap();

        assert_eq!(fs::metadata(file).unwrap().permissions().mode() & 0o777, 0o755);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn duplicate_rejected_unless_replace_all() {
        let dir = temp_repo("dup");
        let f = dir.join("a.txt");
        fs::write(&f, "foo\nbar\nfoo\n").unwrap();
        let err = apply_edit_file(&dir, "a.txt", "foo", "baz", false).unwrap_err();
        assert!(err.contains("2 locations"));
        assert!(err.contains("1, 3"));
        let ok = apply_edit_file(&dir, "a.txt", "foo", "baz", true).unwrap();
        assert!(ok.contains("replaced 2 occurrences"));
        assert_eq!(fs::read_to_string(&f).unwrap(), "baz\nbar\nbaz\n");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn whitespace_tolerant_fallback_preserves_indent_and_crlf() {
        let dir = temp_repo("ws");
        let f = dir.join("b.rs");
        fs::write(&f, "fn f() {\r\n        let a = 1;\r\n        let b = 2;\r\n}\r\n").unwrap();
        let res = apply_edit_file(
            &dir,
            "b.rs",
            "    let a = 1;\n    let b = 2;\n",
            "    let a = 10;\n    let b = 20;\n",
            false,
        )
        .unwrap();
        assert!(res.contains("whitespace tolerance"));
        let got = fs::read_to_string(&f).unwrap();
        assert_eq!(got, "fn f() {\r\n        let a = 10;\r\n        let b = 20;\r\n}\r\n");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn mismatch_includes_nearest_lines_hint() {
        let dir = temp_repo("miss");
        fs::write(dir.join("c.rs"), "fn alpha() {}\nfn compute_total(x: i32) -> i32 { x }\n").unwrap();
        let err = apply_edit_file(&dir, "c.rs", "fn compute_total(y: i32)", "fn x()", false).unwrap_err();
        assert!(err.contains("not found"));
        assert!(err.contains("Closest lines:"));
        assert!(err.contains("2: fn compute_total"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_old_str_creates_new_file_and_blocks_traversal() {
        let dir = temp_repo("create");
        let ok = apply_edit_file(&dir, "sub/new.txt", "", "hello\nworld\n", false).unwrap();
        assert!(ok.contains("created sub/new.txt (2 lines)"));
        assert_eq!(fs::read_to_string(dir.join("sub/new.txt")).unwrap(), "hello\nworld\n");
        assert!(apply_edit_file(&dir, "../escape.txt", "", "bad", false).is_err());
        assert!(apply_edit_file(&dir, "/etc/passwd", "root", "x", false).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
