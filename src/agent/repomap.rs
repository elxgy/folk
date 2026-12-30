// Fast std-only workspace symbol outline for local models (locate code in 1 turn).
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

const MAX_MAP_BYTES: usize = 6000;
const MAX_SOURCE_FILE_BYTES: usize = 4 * 1024 * 1024;
const MAX_DIRECTORY_ENTRIES: usize = 512;
const MAX_TRAVERSED_ENTRIES: usize = 12_000;
const MAX_SEARCH_FILES: usize = 256;
const MAX_SEARCH_BYTES: usize = 24 * 1024 * 1024;
const MAX_TOOL_RESULT_BYTES: usize = 10_000;
const MAX_TOOL_RESULT_LINES: usize = 120;
const MAX_STREAM_LINE_BYTES: usize = 64 * 1024;
const SKIP_DIRS: [&str; 7] = [
    ".git",
    "target",
    "node_modules",
    "dist",
    "build",
    "__pycache__",
    ".venv",
];

fn is_source_ext(ext: &str) -> bool {
    matches!(
        ext,
        "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "go" | "c" | "h" | "cpp" | "hpp" | "zig"
    )
}

fn is_doc_ext(ext: &str) -> bool {
    matches!(ext, "md" | "markdown")
}

fn is_searchable_file(path: &Path) -> bool {
    let fname = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(
        fname.as_str(),
        "cargo.lock" | "package-lock.json" | "yarn.lock" | "pnpm-lock.yaml" | "bun.lock"
    ) {
        return false;
    }
    if matches!(
        fname.as_str(),
        "makefile"
            | "dockerfile"
            | "containerfile"
            | "justfile"
            | "pkgbuild"
            | "cmakelists.txt"
            | "readme"
            | "license"
    ) {
        return true;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    is_source_ext(&ext)
        || is_doc_ext(&ext)
        || matches!(
            ext.as_str(),
            "mjs"
                | "cjs"
                | "java"
                | "kt"
                | "rb"
                | "php"
                | "swift"
                | "cs"
                | "lua"
                | "sh"
                | "bash"
                | "zsh"
                | "fish"
                | "sql"
                | "html"
                | "htm"
                | "css"
                | "scss"
                | "vue"
                | "svelte"
                | "json"
                | "jsonc"
                | "toml"
                | "yaml"
                | "yml"
                | "xml"
                | "ini"
                | "cfg"
                | "conf"
                | "txt"
                | "rst"
                | "nix"
                | "tf"
                | "proto"
                | "graphql"
                | "gql"
                | "glsl"
                | "wgsl"
                | "cmake"
        )
}

fn read_text_capped(path: &Path) -> Result<String, String> {
    let file = fs::File::open(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let mut bytes = Vec::new();
    file.take((MAX_SOURCE_FILE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    if bytes.len() > MAX_SOURCE_FILE_BYTES {
        return Err(format!(
            "{} exceeds the {} MiB read limit",
            path.display(),
            MAX_SOURCE_FILE_BYTES / (1024 * 1024)
        ));
    }
    String::from_utf8(bytes).map_err(|_| format!("{} is not UTF-8 text", path.display()))
}

fn resolve_read_path(
    workdir: &Path,
    session_dir: Option<&Path>,
    path: &str,
) -> Result<(PathBuf, String), String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("error: path is empty".into());
    }
    let raw = Path::new(trimmed);
    if raw
        .components()
        .any(|c| c == std::path::Component::ParentDir)
    {
        return Err("error: path must not contain '..'".into());
    }
    // Allow reading saved/pruned session outputs under `<session_dir>/outputs/`.
    let mut expired_output_label: Option<String> = None;
    if let Some(sd) = session_dir {
        let outputs_dir = sd.join("outputs");
        let canon_out = fs::canonicalize(&outputs_dir).ok();
        let candidate = if raw.is_absolute() {
            raw.to_path_buf()
        } else if let Some(rest) = trimmed.strip_prefix("outputs/") {
            canon_out.as_deref().unwrap_or(&outputs_dir).join(rest)
        } else {
            PathBuf::new()
        };
        if !candidate.as_os_str().is_empty() {
            if let Some(ref canon_out) = canon_out {
                if let Ok(resolved) = fs::canonicalize(&candidate) {
                    if resolved.starts_with(canon_out) {
                        let label = resolved
                            .strip_prefix(canon_out)
                            .map(|p| format!("outputs/{}", p.display()))
                            .unwrap_or_else(|_| trimmed.to_string());
                        return Ok((resolved, label));
                    }
                }
            }
            let missing = matches!(
                fs::symlink_metadata(&candidate),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound
            );
            if missing {
                let rel_in_outputs = if let Some(rest) = trimmed.strip_prefix("outputs/") {
                    Some(PathBuf::from(rest))
                } else if let Some(ref canon_out) = canon_out {
                    candidate
                        .strip_prefix(canon_out)
                        .ok()
                        .map(Path::to_path_buf)
                        .or_else(|| {
                            candidate
                                .strip_prefix(&outputs_dir)
                                .ok()
                                .map(Path::to_path_buf)
                        })
                        .or_else(|| {
                            let parent = candidate.parent()?;
                            let name = candidate.file_name()?;
                            let canon_parent = fs::canonicalize(parent).ok()?;
                            let rel_parent = canon_parent.strip_prefix(canon_out).ok()?;
                            Some(rel_parent.join(name))
                        })
                } else {
                    candidate
                        .strip_prefix(&outputs_dir)
                        .ok()
                        .map(Path::to_path_buf)
                };
                if let Some(rel) = rel_in_outputs {
                    if raw.is_absolute()
                        || crate::agent::transcript::is_managed_output_file(&candidate)
                    {
                        expired_output_label = Some(format!("outputs/{}", rel.display()));
                    }
                }
            }
        }
    }
    let root = fs::canonicalize(workdir)
        .map_err(|e| format!("error: invalid workdir {}: {e}", workdir.display()))?;
    if raw.is_absolute() {
        if let Some(label) = expired_output_label {
            return Err(format!(
                "error: saved session output expired (removed by output retention): {label}"
            ));
        }
        return Err(
            "error: path must be a workspace-relative path (or a saved session output path)".into(),
        );
    }
    let resolved = match fs::canonicalize(root.join(raw)) {
        Ok(p) => p,
        Err(e) => {
            if let Some(label) = expired_output_label {
                return Err(format!(
                    "error: saved session output expired (removed by output retention): {label}"
                ));
            }
            return Err(format!("error: path not found in workdir: {path}: {e}"));
        }
    };
    if !resolved.starts_with(&root) {
        return Err("error: path escapes workdir".into());
    }
    let rel = resolved
        .strip_prefix(&root)
        .unwrap_or(&resolved)
        .display()
        .to_string();
    Ok((resolved, rel))
}

fn read_line_capped<R: BufRead>(
    reader: &mut R,
    buf: &mut Vec<u8>,
) -> Result<(usize, bool), String> {
    buf.clear();
    let mut total = 0usize;
    let mut clipped = false;
    loop {
        let avail = reader.fill_buf().map_err(|e| e.to_string())?;
        if avail.is_empty() {
            break;
        }
        if let Some(nl) = avail.iter().position(|&b| b == b'\n') {
            let take = nl + 1;
            let keep = take.min(MAX_STREAM_LINE_BYTES.saturating_sub(buf.len()));
            buf.extend_from_slice(&avail[..keep]);
            if keep < take {
                clipped = true;
            }
            reader.consume(take);
            total += take;
            break;
        }
        let len = avail.len();
        let keep = len.min(MAX_STREAM_LINE_BYTES.saturating_sub(buf.len()));
        buf.extend_from_slice(&avail[..keep]);
        if keep < len {
            clipped = true;
        }
        reader.consume(len);
        total += len;
    }
    Ok((total, clipped))
}

fn file_looks_binary(path: &Path) -> Result<bool, String> {
    let mut f = fs::File::open(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let mut probe = [0u8; 8192];
    let n = f
        .read(&mut probe)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    Ok(probe[..n].contains(&0))
}

fn append_bounded_line(out: &mut String, line: usize, text: &str, already_clipped: bool) -> bool {
    let clipped: String = text.chars().take(1200).collect();
    let suffix = if already_clipped || clipped.len() < text.len() {
        " … [line clipped]"
    } else {
        ""
    };
    let row = format!("L{line}: {clipped}{suffix}\n");
    if out.len() + row.len() > MAX_TOOL_RESULT_BYTES {
        return false;
    }
    out.push_str(&row);
    true
}

fn search_line_excerpt(line: &str, literal: &str) -> String {
    let line_chars = line.chars().count();
    if line_chars <= 1200 {
        return line.to_string();
    }
    let match_start = line.find(literal).unwrap_or(0);
    let chars_before = line[..match_start].chars().count();
    let start = chars_before.saturating_sub(300);
    let excerpt: String = line.chars().skip(start).take(900).collect();
    format!("{}{}{}", if start > 0 { "…" } else { "" }, excerpt, " …")
}

pub fn read_workspace_range(
    workdir: &Path,
    path: &str,
    start_line: usize,
    max_lines: usize,
) -> String {
    read_workspace_range_with_session(workdir, None, path, start_line, max_lines)
}

pub fn read_workspace_range_with_session(
    workdir: &Path,
    session_dir: Option<&Path>,
    path: &str,
    start_line: usize,
    max_lines: usize,
) -> String {
    let (file, rel) = match resolve_read_path(workdir, session_dir, path) {
        Ok(paths) => paths,
        Err(err) => return err,
    };
    if !file.is_file() {
        return format!("error: path is not a file: {path}");
    }
    match file_looks_binary(&file) {
        Ok(true) => return format!("error: {rel} appears to be a binary file"),
        Err(err) => return format!("error: {err}"),
        Ok(false) => {}
    }
    let f = match fs::File::open(&file) {
        Ok(f) => f,
        Err(e) => return format!("error: cannot read {rel}: {e}"),
    };
    let mut reader = BufReader::new(f);
    let start_line = start_line.max(1);
    let max_lines = max_lines.clamp(1, MAX_TOOL_RESULT_LINES);
    let rev_note = crate::agent::edit::file_revision_token(&file)
        .map(|r| format!(", {r}"))
        .unwrap_or_default();
    let mut out = format!("{rel} (line {start_line}{rev_note})\n");
    let mut buf = Vec::new();
    let mut line_no = 0usize;
    let mut emitted = 0usize;
    let mut next_line: Option<usize> = None;

    loop {
        let (n, clipped) = match read_line_capped(&mut reader, &mut buf) {
            Ok(v) => v,
            Err(e) => return format!("error: cannot read {rel}: {e}"),
        };
        if n == 0 {
            break;
        }
        line_no += 1;
        if line_no < start_line {
            continue;
        }
        if emitted >= max_lines {
            next_line = Some(line_no);
            break;
        }
        let mut slice = buf.as_slice();
        if slice.ends_with(b"\n") {
            slice = &slice[..slice.len() - 1];
        }
        if slice.ends_with(b"\r") {
            slice = &slice[..slice.len() - 1];
        }
        let text = String::from_utf8_lossy(slice);
        if !append_bounded_line(&mut out, line_no, &text, clipped) {
            next_line = Some(line_no);
            break;
        }
        emitted += 1;
    }
    if emitted == 0 && next_line.is_none() {
        return format!("error: start_line {start_line} is past the end of {rel}");
    }
    if let Some(next) = next_line {
        out.push_str(&format!("next_cursor: {next}\n"));
    }
    out.trim_end().to_string()
}

fn list_git_searchable_files(root: &Path, start: &Path) -> Option<Vec<PathBuf>> {
    if !root.join(".git").exists() {
        return None;
    }
    let mut cmd = Command::new("git");
    cmd.env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-C")
        .arg(start)
        .args([
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "-z",
        ]);
    let out =
        crate::agent::bounded_output(&mut cmd, Duration::from_secs(3), 2 * 1024 * 1024).ok()?;
    if !out.status.success() {
        return None;
    }
    let mut files = Vec::new();
    for entry in out.stdout.split(|&b| b == 0) {
        if entry.is_empty() {
            continue;
        }
        let Ok(rel_str) = std::str::from_utf8(entry) else {
            continue;
        };
        let p = start.join(rel_str);
        if !is_searchable_file(&p) {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&p) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }
        if p.starts_with(root) {
            files.push(p);
        }
    }
    files.sort();
    Some(files)
}

fn collect_search_files(
    root: &Path,
    dir: &Path,
    files: &mut Vec<PathBuf>,
    entry_budget: &mut usize,
    depth: usize,
    truncated: &mut bool,
) {
    if *entry_budget == 0 || depth > 24 {
        *truncated = true;
        return;
    }
    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };
    let mut sorted_entries = Vec::new();
    for entry in read_dir.flatten().take(MAX_DIRECTORY_ENTRIES) {
        if *entry_budget == 0 {
            *truncated = true;
            break;
        }
        *entry_budget -= 1;
        sorted_entries.push(entry);
    }
    sorted_entries.sort_by_key(|entry| entry.file_name().to_string_lossy().to_lowercase());
    for entry in sorted_entries {
        if *entry_budget == 0 {
            *truncated = true;
            return;
        }
        let name = entry.file_name();
        let name_s = name.to_string_lossy();
        if name_s.starts_with('.') {
            continue;
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_symlink() {
            continue;
        }
        let path = entry.path();
        if kind.is_dir() {
            if SKIP_DIRS.contains(&name_s.as_ref()) {
                continue;
            }
            collect_search_files(root, &path, files, entry_budget, depth + 1, truncated);
        } else if is_searchable_file(&path) && path.starts_with(root) {
            files.push(path);
        }
    }
}

pub fn search_workspace_literal(
    workdir: &Path,
    path_filter: Option<&str>,
    literal: &str,
    cursor: Option<&str>,
    max_files: usize,
) -> String {
    if literal.is_empty() {
        return "error: literal query is empty".into();
    }
    if literal.len() > 512 {
        return "error: literal query exceeds the 512-byte limit".into();
    }
    let Ok(root) = fs::canonicalize(workdir) else {
        return format!("error: invalid workdir {}", workdir.display());
    };
    let start = match path_filter.map(str::trim).filter(|path| !path.is_empty()) {
        Some(path) => {
            if Path::new(path)
                .components()
                .any(|c| c == std::path::Component::ParentDir)
            {
                return "error: path filter must stay inside workdir".into();
            }
            match fs::canonicalize(root.join(path)) {
                Ok(path) if path.starts_with(&root) => path,
                _ => return format!("error: path not found in workdir: {path}"),
            }
        }
        None => root.clone(),
    };
    let cursor = cursor.and_then(|value| {
        let (path, line) = value.rsplit_once(':')?;
        Some((path.to_string(), line.parse::<usize>().ok()?.max(1)))
    });
    let mut truncated = false;
    let files = if start.is_file() {
        vec![start]
    } else if let Some(git_files) = list_git_searchable_files(&root, &start) {
        git_files
    } else {
        let mut collected = Vec::new();
        let mut entry_budget = MAX_TRAVERSED_ENTRIES;
        collect_search_files(
            &root,
            &start,
            &mut collected,
            &mut entry_budget,
            0,
            &mut truncated,
        );
        collected.sort();
        collected
    };
    let file_limit = max_files.clamp(1, MAX_SEARCH_FILES);
    let mut scanned_files = 0usize;
    let mut scanned_bytes = 0usize;
    let mut out = String::new();
    let mut next_cursor = None;
    let mut emitted = 0usize;
    let mut line_buf = Vec::new();

    for file in files {
        let rel = file
            .strip_prefix(&root)
            .unwrap_or(&file)
            .display()
            .to_string();
        let first_line = match cursor.as_ref() {
            Some((cursor_path, line)) if &rel == cursor_path => *line,
            Some((cursor_path, _)) if rel < *cursor_path => continue,
            _ => 1,
        };
        if scanned_files >= file_limit {
            next_cursor = Some(format!("{rel}:1"));
            break;
        }
        let Ok(metadata) = fs::metadata(&file) else {
            continue;
        };
        let flen = metadata.len().min(usize::MAX as u64) as usize;
        if flen > MAX_SOURCE_FILE_BYTES {
            continue;
        }
        if scanned_files > 0 && scanned_bytes.saturating_add(flen) > MAX_SEARCH_BYTES {
            next_cursor = Some(format!("{rel}:1"));
            break;
        }
        if file_looks_binary(&file).unwrap_or(true) {
            continue;
        }
        let Ok(f) = fs::File::open(&file) else {
            continue;
        };
        scanned_files += 1;
        scanned_bytes = scanned_bytes.saturating_add(flen);
        let mut reader = BufReader::new(f);
        let mut line_no = 0usize;
        loop {
            let Ok((n, clipped)) = read_line_capped(&mut reader, &mut line_buf) else {
                break;
            };
            if n == 0 {
                break;
            }
            line_no += 1;
            if line_no < first_line {
                continue;
            }
            let mut slice = line_buf.as_slice();
            if slice.ends_with(b"\n") {
                slice = &slice[..slice.len() - 1];
            }
            if slice.ends_with(b"\r") {
                slice = &slice[..slice.len() - 1];
            }
            let line = String::from_utf8_lossy(slice);
            if !line.contains(literal) {
                continue;
            }
            let excerpt = search_line_excerpt(&line, literal);
            if emitted >= MAX_TOOL_RESULT_LINES
                || !append_bounded_line(&mut out, line_no, &format!("{rel}: {excerpt}"), clipped)
            {
                next_cursor = Some(format!("{rel}:{line_no}"));
                break;
            }
            emitted += 1;
        }
        if next_cursor.is_some() {
            break;
        }
    }
    if out.is_empty() {
        out.push_str("No literal matches found.");
    }
    if let Some(cursor) = next_cursor {
        out.push_str(&format!("\nnext_cursor: {cursor}"));
    } else if truncated {
        out.push_str("\nSearch stopped at the directory scan limit. Narrow path to continue.");
    }
    out.trim_end().to_string()
}

fn extract_symbols(ext: &str, text: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    if is_doc_ext(ext) {
        let mut in_fence = false;
        for (idx, line) in text.lines().enumerate() {
            let t = line.trim();
            if t.starts_with("```") || t.starts_with("~~~") {
                in_fence = !in_fence;
                continue;
            }
            if in_fence {
                continue;
            }
            if t.starts_with("# ") || t.starts_with("## ") || t.starts_with("### ") {
                let heading: String = t.trim().chars().take(88).collect();
                out.push((idx + 1, heading));
            }
        }
        return out;
    }
    for (idx, line) in text.lines().enumerate() {
        let t = line.trim();
        if t.is_empty() || t.starts_with("//") || t.starts_with('#') || t.starts_with("/*") {
            continue;
        }
        let matched = match ext {
            "rs" => {
                let mut rest = t;
                if let Some(after) = rest
                    .strip_prefix("pub(crate) ")
                    .or_else(|| rest.strip_prefix("pub(super) "))
                    .or_else(|| rest.strip_prefix("pub "))
                {
                    rest = after;
                }
                while let Some(after) = rest
                    .strip_prefix("async ")
                    .or_else(|| rest.strip_prefix("const "))
                    .or_else(|| rest.strip_prefix("unsafe "))
                {
                    rest = after;
                }
                rest.starts_with("fn ")
                    || rest.starts_with("struct ")
                    || rest.starts_with("enum ")
                    || rest.starts_with("trait ")
                    || rest.starts_with("type ")
                    || t.starts_with("impl ")
            }
            "zig" => {
                t.starts_with("pub fn ")
                    || t.starts_with("fn ")
                    || ((t.starts_with("pub const ") || t.starts_with("const "))
                        && (t.contains("struct") || t.contains("enum") || t.contains("union")))
            }
            "ts" | "tsx" | "js" | "jsx" => {
                t.starts_with("export function ")
                    || t.starts_with("export default function ")
                    || t.starts_with("export async function ")
                    || t.starts_with("function ")
                    || t.starts_with("export class ")
                    || t.starts_with("class ")
                    || t.starts_with("export interface ")
                    || t.starts_with("interface ")
                    || t.starts_with("export type ")
                    || t.starts_with("export const ")
            }
            "py" => t.starts_with("def ") || t.starts_with("async def ") || t.starts_with("class "),
            "go" => t.starts_with("func ") || t.starts_with("type "),
            "c" | "h" | "cpp" | "hpp" => {
                (t.starts_with("struct ")
                    || t.starts_with("enum ")
                    || t.starts_with("class ")
                    || t.starts_with("typedef ")
                    || t.starts_with("void ")
                    || t.starts_with("int ")
                    || t.starts_with("static "))
                    && (t.contains('(') || t.contains('{'))
            }
            _ => false,
        };
        if matched {
            let sig: String = t.trim_end_matches('{').trim().chars().take(88).collect();
            out.push((idx + 1, sig));
        }
    }
    out
}

fn walk_sources(
    root: &Path,
    dir: &Path,
    code_files: &mut Vec<(String, Vec<(usize, String)>)>,
    doc_files: &mut Vec<(String, Vec<(usize, String)>)>,
    query_lc: Option<&str>,
    cap: usize,
    entry_budget: &mut usize,
) {
    if (code_files.len() >= cap && doc_files.len() >= cap) || *entry_budget == 0 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let mut entries = Vec::new();
    for entry in rd.flatten().take(MAX_DIRECTORY_ENTRIES) {
        if *entry_budget == 0 {
            return;
        }
        *entry_budget -= 1;
        entries.push(entry);
    }
    entries.sort_by_key(|e| e.file_name().to_string_lossy().to_lowercase());
    for e in entries {
        if code_files.len() >= cap && doc_files.len() >= cap {
            return;
        }
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || SKIP_DIRS.contains(&name.as_str()) {
            continue;
        }
        let Ok(ft) = e.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let p = e.path();
        if ft.is_dir() {
            walk_sources(root, &p, code_files, doc_files, query_lc, cap, entry_budget);
        } else {
            let ext = p
                .extension()
                .and_then(|x| x.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            let is_code = is_source_ext(&ext);
            let is_doc = is_doc_ext(&ext);
            if !is_code && !is_doc {
                continue;
            }
            if (is_code && code_files.len() >= cap) || (is_doc && doc_files.len() >= cap) {
                continue;
            }
            let Ok(rel) = p.strip_prefix(root) else {
                continue;
            };
            let rel_s = rel.display().to_string();
            let Ok(text) = read_text_capped(&p) else {
                continue;
            };
            let mut syms = extract_symbols(&ext, &text);
            if let Some(q) = query_lc {
                let path_hit = rel_s.to_lowercase().contains(q);
                let sym_hits: Vec<_> = syms
                    .iter()
                    .filter(|(_, s)| s.to_lowercase().contains(q))
                    .cloned()
                    .collect();
                if !path_hit && sym_hits.is_empty() {
                    continue;
                }
                if !sym_hits.is_empty() {
                    syms = sym_hits;
                }
                syms.truncate(40);
            } else {
                syms.truncate(20);
            }
            if is_code {
                code_files.push((rel_s, syms));
            } else {
                doc_files.push((rel_s, syms));
            }
        }
    }
}

pub fn build_repo_map(
    workdir: &Path,
    path_filter: Option<&str>,
    query: Option<&str>,
    max_files: usize,
) -> String {
    let Ok(root) = fs::canonicalize(workdir) else {
        return format!("error: invalid workdir {}", workdir.display());
    };
    let start = match path_filter.map(str::trim).filter(|s| !s.is_empty()) {
        Some(sub) => {
            if sub.contains("..") {
                return "error: path filter must stay inside workdir".to_string();
            }
            match fs::canonicalize(root.join(sub)) {
                Ok(c) if c.starts_with(&root) => c,
                _ => return format!("error: path not found in workdir: {sub}"),
            }
        }
        None => root.clone(),
    };
    let q_owned = query
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_lowercase());
    let cap = max_files.clamp(1, 80);
    let mut entries = Vec::new();
    let mut entry_budget = MAX_TRAVERSED_ENTRIES;
    if start.is_file() {
        let ext = start
            .extension()
            .and_then(|x| x.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if is_source_ext(&ext) || is_doc_ext(&ext) {
            if let (Ok(rel), Ok(text)) = (start.strip_prefix(&root), read_text_capped(&start)) {
                let mut syms = extract_symbols(&ext, &text);
                if let Some(ref q) = q_owned {
                    syms.retain(|(_, s)| s.to_lowercase().contains(q.as_str()));
                    syms.truncate(40);
                } else {
                    syms.truncate(20);
                }
                entries.push((rel.display().to_string(), syms));
            }
        }
    } else {
        let mut code_files = Vec::new();
        let mut doc_files = Vec::new();
        walk_sources(
            &root,
            &start,
            &mut code_files,
            &mut doc_files,
            q_owned.as_deref(),
            cap,
            &mut entry_budget,
        );
        let include_docs = q_owned.is_some() || code_files.len() < 5;
        entries = code_files;
        if include_docs {
            entries.extend(doc_files);
        }
        entries.truncate(cap);
    }
    if entries.is_empty() {
        return "No matching source or markdown files found.".to_string();
    }
    let mut out = String::new();
    for (rel, syms) in entries {
        let mut block = format!("{rel}\n");
        for (ln, sig) in syms {
            block.push_str(&format!("  L{ln}: {sig}\n"));
        }
        if out.len() + block.len() > MAX_MAP_BYTES {
            out.push_str("... [repo_map truncated at 6 KB; pass path or query to narrow]\n");
            break;
        }
        out.push_str(&block);
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_repo_map_extracts_rust_ts_python_and_filters() {
        let dir = std::env::temp_dir().join(format!("folk-repomap-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(
            dir.join("src/lib.rs"),
            "pub struct Engine {}\npub fn start_engine() {}\n",
        )
        .unwrap();
        fs::write(
            dir.join("src/app.ts"),
            "export function renderApp() {}\nexport interface Theme {}\n",
        )
        .unwrap();
        fs::write(
            dir.join("src/tool.py"),
            "class Runner:\n    pass\ndef run_all():\n    pass\n",
        )
        .unwrap();
        let all = build_repo_map(&dir, None, None, 40);
        assert!(all.contains("src/lib.rs"));
        assert!(all.contains("L2: pub fn start_engine()"));
        assert!(all.contains("export function renderApp()"));
        assert!(all.contains("class Runner:"));

        let hit = build_repo_map(&dir, Some("src"), Some("engine"), 40);
        assert!(hit.contains("src/lib.rs"));
        assert!(!hit.contains("src/tool.py"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn repo_map_query_finds_symbols_past_18_definitions() {
        let dir = std::env::temp_dir().join(format!("folk-repomap-large-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut src = String::new();
        for i in 0..25 {
            src.push_str(&format!("pub fn helper_{i}() {{}}\n"));
        }
        src.push_str("pub(super) const fn needle_late_symbol() -> u32 { 42 }\n");
        fs::write(dir.join("big.rs"), &src).unwrap();
        fs::write(
            dir.join("mod.zig"),
            "pub const Widget = struct { x: u32 };\npub fn draw() void {}\n",
        )
        .unwrap();

        let hit = build_repo_map(&dir, None, Some("needle_late_symbol"), 40);
        assert!(hit.contains("needle_late_symbol"), "got: {hit}");
        let zig = build_repo_map(&dir, None, Some("Widget"), 40);
        assert!(
            zig.contains("mod.zig") && zig.contains("Widget"),
            "got: {zig}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn repo_map_skips_directory_symlink_loops() {
        let dir = std::env::temp_dir().join(format!("folk-repomap-sym-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("sub/ok.rs"), "pub fn ok() {}\n").unwrap();
        #[cfg(unix)]
        let _ = std::os::unix::fs::symlink(&dir, dir.join("sub/loop"));

        let out = build_repo_map(&dir, None, None, 40);
        assert!(out.contains("sub/ok.rs"));
        assert!(!out.contains("loop/"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn repo_map_indexes_markdown_headings_in_docs_and_queries() {
        let dir = std::env::temp_dir().join(format!("folk-repomap-md-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("DEC-0008.md"),
            "# DEC-0008: Bleed Scope\n## Decision\n```bash\n# ignored shell comment\n```\n### Limits\n",
        )
        .unwrap();

        let docs_only = build_repo_map(&dir, None, None, 40);
        assert!(docs_only.contains("DEC-0008.md"));
        assert!(docs_only.contains("L1: # DEC-0008: Bleed Scope"));
        assert!(docs_only.contains("L2: ## Decision"));
        assert!(docs_only.contains("L6: ### Limits"));
        assert!(!docs_only.contains("ignored shell comment"));

        for i in 0..5 {
            fs::write(dir.join(format!("m{i}.rs")), "pub fn f() {}\n").unwrap();
        }
        let code_heavy = build_repo_map(&dir, None, None, 40);
        assert!(
            !code_heavy.contains("DEC-0008.md"),
            "docs omitted on unfiltered code repo"
        );
        let queried = build_repo_map(&dir, None, Some("Bleed"), 40);
        assert!(queried.contains("DEC-0008.md") && queried.contains("Bleed Scope"));
        let targeted = build_repo_map(&dir, Some("DEC-0008.md"), None, 40);
        assert!(targeted.contains("L2: ## Decision"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bounded_read_returns_line_numbers_and_a_next_line_cursor() {
        let dir = std::env::temp_dir().join(format!("folk-repomap-read-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(dir.join("src/lib.rs"), "one\ntwo\nthree\nfour\n").unwrap();

        let output = read_workspace_range(&dir, "src/lib.rs", 2, 2);
        assert!(output.contains("L2: two"), "{output}");
        assert!(output.contains("L3: three"), "{output}");
        assert!(output.contains("next_cursor: 4"), "{output}");
        assert!(read_workspace_range(&dir, "../outside.rs", 1, 10).starts_with("error:"));
        assert!(read_workspace_range(&dir, "src/lib.rs", 5, 2)
            .starts_with("error: start_line 5 is past the end"));
        fs::write(dir.join("src/empty.rs"), "").unwrap();
        assert!(read_workspace_range(&dir, "src/empty.rs", 1, 2)
            .starts_with("error: start_line 1 is past the end"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn literal_search_returns_a_cursor_for_the_next_unreturned_match() {
        let dir = std::env::temp_dir().join(format!("folk-repomap-search-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        let text = (1..=121)
            .map(|line| format!("pub fn hit_{line}() {{}} // NEEDLE\n"))
            .collect::<String>();
        fs::write(dir.join("src/lib.rs"), text).unwrap();

        let first = search_workspace_literal(&dir, Some("src"), "NEEDLE", None, 256);
        assert!(
            first.contains("L1: src/lib.rs"),
            "{}",
            &first[..first.len().min(200)]
        );
        assert!(
            first.contains("next_cursor: src/lib.rs:121"),
            "{}",
            first.lines().last().unwrap()
        );
        let second =
            search_workspace_literal(&dir, Some("src"), "NEEDLE", Some("src/lib.rs:121"), 256);
        assert!(second.contains("L121: src/lib.rs"), "{second}");
        assert!(!second.contains("L120: src/lib.rs"), "{second}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn literal_search_paginates_past_40_files_and_searches_config_files() {
        let dir = std::env::temp_dir().join(format!("folk-repomap-page40-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        for i in 0..45 {
            fs::write(
                dir.join(format!("src/f_{i:02}.rs")),
                if i == 44 {
                    "pub const FOUND_44: &str = \"TARGET_44\";\n"
                } else {
                    "pub fn x() {}\n"
                },
            )
            .unwrap();
        }
        fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"TARGET_TOML\"\n",
        )
        .unwrap();

        let toml_hit = search_workspace_literal(&dir, None, "TARGET_TOML", None, 256);
        assert!(toml_hit.contains("Cargo.toml"), "got: {toml_hit}");

        // Paginate with max_files = 10 to reach file #44 cleanly.
        let mut cursor: Option<String> = None;
        let mut found = false;
        for _ in 0..8 {
            let page =
                search_workspace_literal(&dir, Some("src"), "TARGET_44", cursor.as_deref(), 10);
            if page.contains("f_44.rs") {
                found = true;
                break;
            }
            cursor = page.lines().find_map(|l| {
                l.strip_prefix("next_cursor: ")
                    .map(|s| s.trim().to_string())
            });
            if cursor.is_none() {
                break;
            }
        }
        assert!(found, "cursor pagination failed to reach file #44");

        // read_workspace_range_with_session reads <session_dir>/outputs/* and includes rev token.
        let sd = dir.join("sess");
        fs::create_dir_all(sd.join("outputs")).unwrap();
        let spilled = sd.join("outputs/pruned_1.txt");
        fs::write(&spilled, "line1\nline2\nline3\n").unwrap();
        let read_out = read_workspace_range_with_session(
            &dir,
            Some(&sd),
            &spilled.display().to_string(),
            2,
            2,
        );
        assert!(read_out.contains("rev:"), "missing rev token: {read_out}");
        assert!(read_out.contains("L2: line2"), "{read_out}");

        // Expired/evicted session outputs report explicit expiration instead of a generic error.
        let expired_abs = sd.join("outputs/t001_c01_999_12345_1.txt");
        let expired_abs_err = read_workspace_range_with_session(
            &dir,
            Some(&sd),
            &expired_abs.display().to_string(),
            1,
            10,
        );
        assert!(
            expired_abs_err.contains("saved session output expired"),
            "expected explicit expired error for absolute output path, got: {expired_abs_err}"
        );
        let expired_rel_err = read_workspace_range_with_session(
            &dir,
            Some(&sd),
            "outputs/t001_c01_999_12345_1.txt",
            1,
            10,
        );
        assert!(
            expired_rel_err.contains("saved session output expired"),
            "expected explicit expired error for relative output path, got: {expired_rel_err}"
        );
        let outside_abs_err =
            read_workspace_range_with_session(&dir, Some(&sd), "/tmp/not-a-session-output.txt", 1, 10);
        assert!(
            outside_abs_err.contains("workspace-relative path"),
            "outside absolute path must still be rejected as non-session path: {outside_abs_err}"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
