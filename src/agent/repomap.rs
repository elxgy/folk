// Fast std-only workspace symbol outline for local models (locate code in 1 turn).
use std::fs;
use std::path::Path;

const MAX_MAP_BYTES: usize = 6000;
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
            "py" => {
                t.starts_with("def ")
                    || t.starts_with("async def ")
                    || t.starts_with("class ")
            }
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
            let sig: String = t
                .trim_end_matches('{')
                .trim()
                .chars()
                .take(88)
                .collect();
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
) {
    if code_files.len() >= cap && doc_files.len() >= cap {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = rd.flatten().collect();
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
            walk_sources(root, &p, code_files, doc_files, query_lc, cap);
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
            let Ok(text) = fs::read_to_string(&p) else {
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
    if start.is_file() {
        let ext = start
            .extension()
            .and_then(|x| x.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if is_source_ext(&ext) || is_doc_ext(&ext) {
            if let (Ok(rel), Ok(text)) = (start.strip_prefix(&root), fs::read_to_string(&start)) {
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
        fs::write(dir.join("src/tool.py"), "class Runner:\n    pass\ndef run_all():\n    pass\n")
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
        fs::write(dir.join("mod.zig"), "pub const Widget = struct { x: u32 };\npub fn draw() void {}\n").unwrap();

        let hit = build_repo_map(&dir, None, Some("needle_late_symbol"), 40);
        assert!(hit.contains("needle_late_symbol"), "got: {hit}");
        let zig = build_repo_map(&dir, None, Some("Widget"), 40);
        assert!(zig.contains("mod.zig") && zig.contains("Widget"), "got: {zig}");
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
        assert!(!code_heavy.contains("DEC-0008.md"), "docs omitted on unfiltered code repo");
        let queried = build_repo_map(&dir, None, Some("Bleed"), 40);
        assert!(queried.contains("DEC-0008.md") && queried.contains("Bleed Scope"));
        let targeted = build_repo_map(&dir, Some("DEC-0008.md"), None, 40);
        assert!(targeted.contains("L2: ## Decision"));
        let _ = fs::remove_dir_all(&dir);
    }
}
