// Iterative "artificial loop" modes for local models: Auto, Deep, and Race with zero-config auto-verification.
use crate::agent::attachments::content_text_only;
use crate::agent::bash::run_bash_streaming;
use crate::agent::chat::chat_with_tools;
use crate::agent::transcript::write_transcript;
use crate::agent::{
    one_line, run_agent_with_hooks, AgentEvent, AgentHooks, Config,
};
use crate::http::parse_base_url;
use crate::json::{self, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

static RACE_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopMode {
    Off,
    Auto,
    Deep,
    Race,
}

impl LoopMode {
    pub fn as_str(self) -> &'static str {
        match self {
            LoopMode::Off => "off",
            LoopMode::Auto => "auto",
            LoopMode::Deep => "deep",
            LoopMode::Race => "race",
        }
    }

    pub fn parse_opt(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" | "none" | "single" => Some(LoopMode::Off),
            "auto" | "smart" | "refine" | "review" | "verify" | "test" => Some(LoopMode::Auto),
            "deep" | "think" | "recurrent" | "critique" | "critic" => Some(LoopMode::Deep),
            "race" | "tournament" | "parallel" => Some(LoopMode::Race),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            LoopMode::Off => "Single",
            LoopMode::Auto => "Auto",
            LoopMode::Deep => "Critique",
            LoopMode::Race => "Parallel",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            LoopMode::Off => "One direct pass — no background re-thinking or checks.",
            LoopMode::Auto => "Statically checks touched languages, then runs a fresh-context second look on substantial work.",
            LoopMode::Deep => "Drafts an approach, challenges it from an adversarial angle in a background pass, then synthesizes and checks edits.",
            LoopMode::Race => "Tries independent git worktree approaches at varied temperatures, statically checks each, and applies the best patch.",
        }
    }

    pub fn all() -> [LoopMode; 4] {
        [LoopMode::Off, LoopMode::Auto, LoopMode::Deep, LoopMode::Race]
    }

    pub fn next(self) -> Self {
        match self {
            LoopMode::Off => LoopMode::Auto,
            LoopMode::Auto => LoopMode::Deep,
            LoopMode::Deep => LoopMode::Race,
            LoopMode::Race => LoopMode::Off,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoopConfig {
    pub mode: LoopMode,
    pub max_passes: usize,
    /// Optional one-off override (e.g. CLI `--verify-cmd` or `/verify <cmd>`); blank uses auto-detect.
    pub verify_cmd: String,
}

impl Default for LoopConfig {
    fn default() -> Self {
        LoopConfig {
            mode: LoopMode::Off,
            max_passes: 2,
            verify_cmd: String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifySpec {
    pub cmd: String,
    pub label: String,
    pub cwd: PathBuf,
}

fn is_docs_or_asset(rel: &str) -> bool {
    let fname = Path::new(rel)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(rel);
    let upper = fname.to_ascii_uppercase();
    if upper.starts_with("LICENSE") || upper.starts_with("CHANGELOG") {
        return true;
    }
    let ext = Path::new(rel)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());
    matches!(
        ext.as_deref(),
        Some("md" | "txt" | "rst" | "png" | "jpg" | "jpeg" | "webp" | "svg" | "gif" | "pdf" | "ico")
    )
}

pub fn command_exists(bin: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    for dir in std::env::split_paths(&path_var) {
        let cand = dir.join(bin);
        if cand.is_file() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if fs::metadata(&cand)
                    .map(|m| m.permissions().mode() & 0o111 != 0)
                    .unwrap_or(false)
                {
                    return true;
                }
            }
            #[cfg(not(unix))]
            {
                return true;
            }
        }
    }
    false
}

fn shell_quote(s: &str) -> String {
    let escaped = s.replace('\'', "'\\''");
    format!("'{escaped}'")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lang {
    Rust,
    JsTs,
    Python,
    Go,
    Shell,
    Zig,
    Other,
}

fn lang_for_path(rel: &str) -> Option<Lang> {
    if is_docs_or_asset(rel) {
        return None;
    }
    let name = rel.rsplit('/').next().unwrap_or(rel);
    match name {
        "Cargo.toml" | "Cargo.lock" => return Some(Lang::Rust),
        "package.json" | "tsconfig.json" | "jsconfig.json" => return Some(Lang::JsTs),
        "go.mod" | "go.sum" => return Some(Lang::Go),
        "pyproject.toml" | "pytest.ini" | "setup.py" | "ruff.toml" | "pyrightconfig.json" => {
            return Some(Lang::Python);
        }
        "Makefile" | "justfile" | "Justfile" => return Some(Lang::Other),
        _ => {}
    }
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    Some(match ext.as_str() {
        "rs" => Lang::Rust,
        "ts" | "tsx" | "mts" | "cts" | "js" | "jsx" | "mjs" | "cjs" => Lang::JsTs,
        "py" | "pyi" => Lang::Python,
        "go" => Lang::Go,
        "sh" | "bash" => Lang::Shell,
        "zig" => Lang::Zig,
        _ => Lang::Other,
    })
}

fn detect_rust_in_dir(dir: &Path) -> Option<VerifySpec> {
    if !dir.join("Cargo.toml").is_file() {
        return None;
    }
    let offline = std::env::var("CARGO_NET_OFFLINE")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    Some(VerifySpec {
        cmd: if offline {
            "cargo check --tests --offline".to_string()
        } else {
            "cargo check --tests".to_string()
        },
        label: "cargo check".to_string(),
        cwd: dir.to_path_buf(),
    })
}

fn detect_jsts_in_dir(dir: &Path, workdir: &Path) -> Option<VerifySpec> {
    let pkg_path = dir.join("package.json");
    if !pkg_path.is_file() && !dir.join("tsconfig.json").is_file() {
        return None;
    }
    if pkg_path.is_file() {
        if let Ok(raw) = fs::read_to_string(&pkg_path) {
            if let Ok(val) = json::parse(&raw) {
                if let Some(Value::Obj(scripts)) = val.get("scripts") {
                    let (pm, pm_short) = if dir.join("bun.lock").is_file()
                        || dir.join("bun.lockb").is_file()
                        || workdir.join("bun.lock").is_file()
                        || workdir.join("bun.lockb").is_file()
                    {
                        ("bun run", "bun")
                    } else if dir.join("pnpm-lock.yaml").is_file()
                        || workdir.join("pnpm-lock.yaml").is_file()
                    {
                        ("pnpm run", "pnpm")
                    } else if dir.join("yarn.lock").is_file()
                        || workdir.join("yarn.lock").is_file()
                    {
                        ("yarn", "yarn")
                    } else {
                        ("npm run", "npm")
                    };
                    for script in ["typecheck", "check", "lint"] {
                        if let Some((_, Value::Str(body))) =
                            scripts.iter().find(|(k, _)| k == script)
                        {
                            if !body.trim().is_empty() {
                                return Some(VerifySpec {
                                    cmd: format!("{pm} {script}"),
                                    label: format!("{pm_short} {script}"),
                                    cwd: dir.to_path_buf(),
                                });
                            }
                        }
                    }
                }
            }
        }
    }
    if dir.join("tsconfig.json").is_file() {
        let local_tsc = dir.join("node_modules/.bin/tsc");
        let root_tsc = workdir.join("node_modules/.bin/tsc");
        let cmd = if local_tsc.is_file() {
            Some(format!(
                "{} --noEmit",
                shell_quote(&local_tsc.display().to_string())
            ))
        } else if root_tsc.is_file() {
            Some(format!(
                "{} --noEmit",
                shell_quote(&root_tsc.display().to_string())
            ))
        } else if command_exists("tsc") {
            Some("tsc --noEmit".to_string())
        } else {
            None
        };
        if let Some(cmd) = cmd {
            return Some(VerifySpec {
                cmd,
                label: "tsc".to_string(),
                cwd: dir.to_path_buf(),
            });
        }
    }
    None
}

fn detect_python_in_dir(dir: &Path) -> Option<VerifySpec> {
    let has_manifest = dir.join("pyproject.toml").is_file()
        || dir.join("pytest.ini").is_file()
        || dir.join("setup.py").is_file()
        || dir.join("ruff.toml").is_file()
        || dir.join("pyrightconfig.json").is_file();
    if !has_manifest {
        return None;
    }
    let found = if dir.join(".venv/bin/ruff").is_file() {
        Some((".venv/bin/ruff check", "ruff"))
    } else if command_exists("ruff") {
        Some(("ruff check", "ruff"))
    } else if dir.join(".venv/bin/pyright").is_file() {
        Some((".venv/bin/pyright", "pyright"))
    } else if command_exists("pyright") {
        Some(("pyright", "pyright"))
    } else {
        None
    };
    found.map(|(cmd, label)| VerifySpec {
        cmd: cmd.to_string(),
        label: label.to_string(),
        cwd: dir.to_path_buf(),
    })
}

fn detect_go_in_dir(dir: &Path) -> Option<VerifySpec> {
    dir.join("go.mod").is_file().then(|| VerifySpec {
        cmd: "go vet ./...".to_string(),
        label: "go vet".to_string(),
        cwd: dir.to_path_buf(),
    })
}

fn detect_make_in_dir(dir: &Path) -> Option<VerifySpec> {
    for (fname, runner) in [("Makefile", "make"), ("justfile", "just"), ("Justfile", "just")] {
        let p = dir.join(fname);
        if let Ok(raw) = fs::read_to_string(&p) {
            for target in ["check", "lint", "typecheck"] {
                let prefix = format!("{target}:");
                if raw.lines().any(|l| l.starts_with(&prefix)) {
                    return Some(VerifySpec {
                        cmd: format!("{runner} {target}"),
                        label: format!("{runner} {target}"),
                        cwd: dir.to_path_buf(),
                    });
                }
            }
        }
    }
    None
}

fn detect_lang_in_dir(dir: &Path, workdir: &Path, lang: Lang) -> Option<VerifySpec> {
    match lang {
        Lang::Rust => detect_rust_in_dir(dir),
        Lang::JsTs => detect_jsts_in_dir(dir, workdir),
        Lang::Python => detect_python_in_dir(dir),
        Lang::Go => detect_go_in_dir(dir),
        Lang::Shell | Lang::Zig => None,
        Lang::Other => detect_make_in_dir(dir),
    }
}

fn detect_lang_in_ancestors(start_dir: &Path, workdir: &Path, lang: Lang) -> Option<VerifySpec> {
    let mut cur = Some(if start_dir.starts_with(workdir) {
        start_dir.to_path_buf()
    } else {
        workdir.to_path_buf()
    });
    while let Some(d) = cur {
        if !d.starts_with(workdir) {
            break;
        }
        if let Some(spec) = detect_lang_in_dir(&d, workdir, lang) {
            return Some(spec);
        }
        if d == workdir {
            break;
        }
        cur = d.parent().map(Path::to_path_buf);
    }
    None
}

pub fn format_check_labels(specs: &[VerifySpec]) -> Option<String> {
    let mut labels: Vec<&str> = Vec::new();
    for s in specs {
        let l = s.label.as_str();
        if !labels.contains(&l) {
            labels.push(l);
        }
    }
    match labels.len() {
        0 => None,
        1 => Some(labels[0].to_string()),
        2 => Some(format!("{} · {}", labels[0], labels[1])),
        n => Some(format!("{} · {} +{}", labels[0], labels[1], n - 2)),
    }
}

pub fn detect_verify_specs(workdir: &Path, changed_files: &[String]) -> Vec<VerifySpec> {
    let mut specs: Vec<VerifySpec> = Vec::new();
    let mut seen: HashSet<(PathBuf, String)> = HashSet::new();
    let mut push_unique = |spec: VerifySpec| {
        let key = (spec.cwd.clone(), spec.cmd.clone());
        if seen.insert(key) {
            specs.push(spec);
        }
    };

    if !changed_files.is_empty() {
        let mut py_fallback: Vec<String> = Vec::new();
        let mut sh_fallback: Vec<String> = Vec::new();
        let mut js_fallback: Vec<String> = Vec::new();
        let mut zig_fallback: Vec<String> = Vec::new();

        for rel in changed_files {
            let Some(lang) = lang_for_path(rel) else {
                continue;
            };
            let full = workdir.join(rel);
            let start_dir = full
                .parent()
                .filter(|p| p.starts_with(workdir))
                .unwrap_or(workdir);
            if let Some(spec) = detect_lang_in_ancestors(start_dir, workdir, lang) {
                push_unique(spec);
                continue;
            }
            if !full.is_file() {
                continue;
            }
            let lower = rel.to_ascii_lowercase();
            match lang {
                Lang::Python if lower.ends_with(".py") => py_fallback.push(shell_quote(rel)),
                Lang::Shell if lower.ends_with(".sh") || lower.ends_with(".bash") => {
                    sh_fallback.push(shell_quote(rel));
                }
                Lang::JsTs
                    if lower.ends_with(".js")
                        || lower.ends_with(".mjs")
                        || lower.ends_with(".cjs") =>
                {
                    js_fallback.push(format!("node --check {}", shell_quote(rel)));
                }
                Lang::Zig if lower.ends_with(".zig") => {
                    zig_fallback.push(format!("zig ast-check {}", shell_quote(rel)));
                }
                _ => {}
            }
        }
        if !py_fallback.is_empty() {
            push_unique(VerifySpec {
                cmd: format!("python3 -m py_compile {}", py_fallback.join(" ")),
                label: "py_compile".to_string(),
                cwd: workdir.to_path_buf(),
            });
        }
        if !sh_fallback.is_empty() {
            push_unique(VerifySpec {
                cmd: format!("bash -n {}", sh_fallback.join(" ")),
                label: "bash -n".to_string(),
                cwd: workdir.to_path_buf(),
            });
        }
        if !js_fallback.is_empty() && command_exists("node") {
            push_unique(VerifySpec {
                cmd: js_fallback.join(" && "),
                label: "node --check".to_string(),
                cwd: workdir.to_path_buf(),
            });
        }
        if !zig_fallback.is_empty() && command_exists("zig") {
            push_unique(VerifySpec {
                cmd: zig_fallback.join(" && "),
                label: "zig ast-check".to_string(),
                cwd: workdir.to_path_buf(),
            });
        }
        return specs;
    }

    // Workspace preview (no edited files yet): root + immediate non-hidden subdirs (max 24).
    let mut candidate_dirs: Vec<PathBuf> = vec![workdir.to_path_buf()];
    if let Ok(rd) = fs::read_dir(workdir) {
        let mut children: Vec<PathBuf> = rd
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                if !p.is_dir() {
                    return None;
                }
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with('.')
                    || matches!(
                        name.as_str(),
                        "target" | "node_modules" | "dist" | "build" | "vendor"
                    )
                {
                    return None;
                }
                Some(p)
            })
            .collect();
        children.sort();
        children.truncate(24);
        candidate_dirs.extend(children);
    }

    for lang in [Lang::Rust, Lang::JsTs, Lang::Go, Lang::Python] {
        for d in &candidate_dirs {
            if let Some(spec) = detect_lang_in_dir(d, workdir, lang) {
                push_unique(spec);
                break;
            }
        }
    }
    drop(push_unique);
    if specs.is_empty() {
        if let Some(spec) = detect_make_in_dir(workdir) {
            specs.push(spec);
        }
    }
    specs
}

pub fn detect_verify_spec(workdir: &Path, changed_files: &[String]) -> Option<VerifySpec> {
    detect_verify_specs(workdir, changed_files).into_iter().next()
}

pub fn detect_verify_cmd(workdir: &Path) -> Option<String> {
    detect_verify_spec(workdir, &[]).map(|s| s.cmd)
}

pub fn detect_project_check_label(workdir: &Path) -> Option<String> {
    format_check_labels(&detect_verify_specs(workdir, &[]))
}

fn parse_porcelain_files(status: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in status.lines() {
        if line.len() < 4 {
            continue;
        }
        let raw = line[3..].trim();
        let path = raw.split(" -> ").last().unwrap_or(raw).trim();
        let path = path.trim_matches('"');
        if !path.is_empty() {
            out.push(path.to_string());
        }
    }
    out
}

type DirtyMap = HashMap<String, (String, u64, u128, u64)>;

fn git_dirty_fingerprint(workdir: &Path) -> DirtyMap {
    let mut map = HashMap::new();
    let Ok(out) = Command::new("git")
        .arg("-C")
        .arg(workdir)
        .args(["status", "--porcelain", "-uall"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
    else {
        return map;
    };
    if !out.status.success() {
        return map;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        if line.len() < 4 {
            continue;
        }
        let xy = line[..2].to_string();
        for rel in parse_porcelain_files(line) {
            let full = workdir.join(&rel);
            let (len, mtime_ns, hash) = match fs::metadata(&full) {
                Ok(m) => {
                    let len = m.len();
                    let mtime_ns = m
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map(|d| d.as_nanos())
                        .unwrap_or(0);
                    let hash = if m.is_file() && len <= 512 * 1024 {
                        fs::read(&full)
                            .map(|b| crate::agent::transcript::fnv1a64(&b))
                            .unwrap_or(0)
                    } else {
                        0
                    };
                    (len, mtime_ns, hash)
                }
                Err(_) => (0, 0, 0),
            };
            map.insert(rel, (xy.clone(), len, mtime_ns, hash));
        }
    }
    map
}

fn changed_files_between_maps(before: &DirtyMap, after: &DirtyMap) -> Vec<String> {
    let mut out = Vec::new();
    for (path, fp) in after {
        if before.get(path) != Some(fp) {
            out.push(path.clone());
        }
    }
    out.sort();
    out
}

fn is_cancelled(cancel: &Option<Arc<AtomicBool>>) -> bool {
    cancel
        .as_ref()
        .map(|c| c.load(Ordering::Relaxed))
        .unwrap_or(false)
}

fn is_git_repo(workdir: &Path) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(workdir)
        .args(["rev-parse", "--is-inside-work-tree"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn git_diff_summary(workdir: &Path, max_chars: usize) -> String {
    let diff = Command::new("git")
        .arg("-C")
        .arg(workdir)
        .args(["diff", "--stat", "HEAD"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();
    let patch = Command::new("git")
        .arg("-C")
        .arg(workdir)
        .args(["diff", "HEAD"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();
    let combined = if diff.trim().is_empty() {
        patch
    } else {
        format!("{diff}\n{patch}")
    };
    if combined.chars().count() <= max_chars {
        combined
    } else {
        let kept: String = combined.chars().take(max_chars).collect();
        format!("{kept}\n... [diff truncated]")
    }
}

struct TempWorktree {
    repo: PathBuf,
    path: PathBuf,
}

impl TempWorktree {
    fn create(repo: &Path, base_dir: &Path, tag: &str) -> Result<Self, String> {
        let seq = RACE_SEQ.fetch_add(1, Ordering::Relaxed);
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let path = base_dir.join(format!("race-{tag}-{ts}-{seq}"));
        fs::create_dir_all(base_dir).map_err(|e| format!("cannot create race dir: {e}"))?;
        let status = Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(["worktree", "add", "--detach"])
            .arg(&path)
            .arg("HEAD")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| format!("git worktree failed: {e}"))?;
        if !status.status.success() {
            let err = String::from_utf8_lossy(&status.stderr).trim().to_string();
            return Err(format!("git worktree add failed: {err}"));
        }
        Ok(TempWorktree {
            repo: repo.to_path_buf(),
            path,
        })
    }
}

impl Drop for TempWorktree {
    fn drop(&mut self) {
        let _ = Command::new("git")
            .arg("-C")
            .arg(&self.repo)
            .args(["worktree", "remove", "--force"])
            .arg(&self.path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn last_user_goal(messages: &[Value]) -> String {
    messages
        .iter()
        .rev()
        .find(|m| m.get_str("role") == Some("user"))
        .map(content_text_only)
        .unwrap_or_default()
}

fn load_latest_messages(cfg: &Config, fallback: &[Value]) -> Vec<Value> {
    cfg.session_dir
        .as_ref()
        .map(|d| crate::agent::load_transcript_file(&d.join("transcript.json")))
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| fallback.to_vec())
}

fn run_single_shot_text(
    cfg: &Config,
    messages: &[Value],
    temperature: f64,
    max_tokens: usize,
    cancel: Option<&AtomicBool>,
) -> Result<String, String> {
    let api_key = (!cfg.api_key.trim().is_empty()).then(|| cfg.api_key.trim().to_string());
    let client = parse_base_url(&cfg.base_url)?.with_api_key(api_key);
    let mut sub_cfg = cfg.clone();
    sub_cfg.temperature = temperature;
    sub_cfg.reasoning_effort = if cfg.reasoning_effort.trim().is_empty() {
        String::new()
    } else {
        "low".to_string()
    };
    sub_cfg.max_tokens = cfg.max_tokens.clamp(1024, max_tokens.max(2048));
    sub_cfg.depth = 1;
    let res = chat_with_tools(
        &client,
        &sub_cfg,
        messages,
        false,
        false,
        false,
        cancel,
        &|_| {},
        &|_| {},
    )?;
    Ok(res.message.get_str("content").unwrap_or("").trim().to_string())
}

fn recent_tool_evidence(messages: &[Value], max_chars: usize) -> String {
    let start = messages
        .iter()
        .rposition(|m| {
            m.get_str("role") == Some("user")
                && !content_text_only(m).starts_with("[Static check]:")
                && !content_text_only(m).starts_with("[Second look]:")
        })
        .unwrap_or(0);
    let mut out = String::new();
    for m in &messages[start..] {
        if m.get_str("role") == Some("tool") {
            let txt = content_text_only(m);
            let trimmed = txt.trim();
            if trimmed.is_empty() {
                continue;
            }
            let snippet: String = trimmed.chars().take(900).collect();
            if !out.is_empty() {
                out.push_str("\n---\n");
            }
            out.push_str(&snippet);
            if out.chars().count() >= max_chars {
                break;
            }
        }
    }
    if out.chars().count() > max_chars {
        let kept: String = out.chars().take(max_chars).collect();
        format!("{kept}\n… [truncated]")
    } else {
        out
    }
}

fn run_critic_once(
    cfg: &Config,
    goal: &str,
    last_answer: &str,
    diff: &str,
    tool_evidence: &str,
    verify_status: Option<&str>,
    cancel: Option<&AtomicBool>,
) -> Result<String, String> {
    let sys = Value::obj(vec![
        ("role".into(), Value::str("system")),
        (
            "content".into(),
            Value::str(
                "You are a concise, skeptical reviewer seeing a fresh context without prior trial-and-error. The agent ran workspace tools whose excerpts may appear below; do NOT complain that full files are missing or accuse the agent of fabricating facts just because only excerpts are shown. If the user's goal is accurately and completely answered with no concrete bugs, factual contradictions against the provided evidence, or missed requirements, reply with exactly: LGTM. Otherwise list only concrete, actionable defects (max 6 bullets).",
            ),
        ),
    ]);
    let mut body = format!("User goal:\n{goal}\n\nCandidate answer:\n{last_answer}");
    if let Some(vs) = verify_status {
        body.push_str(&format!("\n\nAuto-verify check status: {vs}"));
    }
    if !tool_evidence.trim().is_empty() {
        body.push_str(&format!("\n\nTool output excerpts from this turn:\n{tool_evidence}"));
    }
    if !diff.trim().is_empty() {
        body.push_str(&format!("\n\nGit diff:\n{diff}"));
    }
    let user = Value::obj(vec![
        ("role".into(), Value::str("user")),
        ("content".into(), Value::str(body)),
    ]);
    run_single_shot_text(cfg, &[sys, user], 0.1, 2048, cancel)
}

fn emit_loop(
    on_event: &(dyn Fn(&AgentEvent) + Sync),
    mode: LoopMode,
    pass: usize,
    total: usize,
    detail: impl Into<String>,
) {
    on_event(&AgentEvent::LoopProgress {
        mode: mode.label().to_ascii_lowercase(),
        pass,
        total,
        detail: detail.into(),
    });
}

fn clone_hooks_without_steer(
    cancel: &Option<Arc<AtomicBool>>,
    confirm_oracle: &Option<Arc<dyn Fn(crate::agent::OracleRequest) -> bool + Send + Sync>>,
    confirm_bash: &Option<Arc<dyn Fn(crate::agent::DestructiveCommand) -> bool + Send + Sync>>,
    ask_user: &Option<
        Arc<dyn Fn(crate::agent::UserQuestionRequest) -> Result<String, String> + Send + Sync>,
    >,
) -> AgentHooks {
    AgentHooks {
        cancel: cancel.clone(),
        steer_rx: None,
        confirm_oracle: confirm_oracle.clone(),
        confirm_bash: confirm_bash.clone(),
        ask_user: ask_user.clone(),
    }
}

fn run_pass_with_stats_opts(
    cfg: &Config,
    messages: Vec<Value>,
    on_event: &(dyn Fn(&AgentEvent) + Sync),
    hooks: AgentHooks,
    defer_final: bool,
) -> (Result<(), String>, usize, String) {
    let tool_calls = std::sync::atomic::AtomicUsize::new(0);
    let last_final = std::sync::Mutex::new(String::new());
    let wrapped = |ev: &AgentEvent| {
        match ev {
            AgentEvent::ToolCall { .. } => {
                tool_calls.fetch_add(1, Ordering::Relaxed);
            }
            AgentEvent::Final { text } => {
                if let Ok(mut g) = last_final.lock() {
                    *g = text.clone();
                }
                if defer_final {
                    return;
                }
            }
            _ => {}
        }
        on_event(ev);
    };
    let res = run_agent_with_hooks(cfg, messages, &wrapped, hooks);
    let tools = tool_calls.load(Ordering::Relaxed);
    let final_txt = last_final.lock().map(|g| g.clone()).unwrap_or_default();
    (res, tools, final_txt)
}

fn run_pass_with_stats(
    cfg: &Config,
    messages: Vec<Value>,
    on_event: &(dyn Fn(&AgentEvent) + Sync),
    hooks: AgentHooks,
) -> (Result<(), String>, usize, String) {
    run_pass_with_stats_opts(cfg, messages, on_event, hooks, false)
}

fn emit_deferred_final(on_event: &(dyn Fn(&AgentEvent) + Sync), text: &str) {
    if !text.trim().is_empty() {
        on_event(&AgentEvent::Final {
            text: text.to_string(),
        });
    }
}

fn interpret_verify_override(
    raw: &str,
    workdir: &Path,
    changed: &[String],
) -> Option<Vec<VerifySpec>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else if matches!(trimmed.to_ascii_lowercase().as_str(), "off" | "none" | "false") {
        Some(Vec::new())
    } else if trimmed.eq_ignore_ascii_case("auto") {
        Some(detect_verify_specs(workdir, changed))
    } else {
        Some(vec![VerifySpec {
            cmd: trimmed.to_string(),
            label: crate::agent::short_verify_label(trimmed),
            cwd: workdir.to_path_buf(),
        }])
    }
}

fn is_custom_verify_override(raw: &str) -> bool {
    let trimmed = raw.trim();
    !trimmed.is_empty()
        && !matches!(
            trimmed.to_ascii_lowercase().as_str(),
            "off" | "none" | "false" | "auto"
        )
}

pub fn effective_verify_summary(
    _workdir: &Path,
    local_override: Option<&str>,
    project_file: Option<&crate::agent::ProjectConfig>,
    auto_label: Option<&str>,
) -> (Option<String>, &'static str) {
    let interpret = |raw: &str, src: &'static str| -> Option<(Option<String>, &'static str)> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            None
        } else if matches!(trimmed.to_ascii_lowercase().as_str(), "off" | "none" | "false") {
            Some((None, "off"))
        } else if trimmed.eq_ignore_ascii_case("auto") {
            Some(match auto_label {
                Some(l) => (Some(l.to_string()), "auto"),
                None => (None, "none"),
            })
        } else {
            Some((Some(crate::agent::short_verify_label(trimmed)), src))
        }
    };
    if let Some(ov) = local_override {
        if let Some(res) = interpret(ov, "override") {
            return res;
        }
    }
    if let Some(pf) = project_file {
        if let Some(ref vc) = pf.verify_cmd {
            if let Some(res) = interpret(vc, "folk.json") {
                return res;
            }
        }
    }
    match auto_label {
        Some(l) => (Some(l.to_string()), "auto"),
        None => (None, "none"),
    }
}

fn resolve_verify_specs(cfg: &Config, changed: &[String]) -> Vec<VerifySpec> {
    if let Some(res) = interpret_verify_override(&cfg.loop_cfg.verify_cmd, &cfg.workdir, changed) {
        return res;
    }
    if let Some(pf) = crate::agent::load_project_config(&cfg.workdir) {
        if let Some(ref vc) = pf.verify_cmd {
            if let Some(res) = interpret_verify_override(vc, &cfg.workdir, changed) {
                return res;
            }
        }
    }
    detect_verify_specs(&cfg.workdir, changed)
}

#[cfg(test)]
fn resolve_verify_spec(cfg: &Config, changed: &[String]) -> Option<VerifySpec> {
    resolve_verify_specs(cfg, changed).into_iter().next()
}

fn run_verify_step(
    cfg: &Config,
    initial: &[Value],
    mode: LoopMode,
    specs: &[VerifySpec],
    max_fix_attempts: usize,
    pass_offset: usize,
    total_passes: usize,
    on_event: &(dyn Fn(&AgentEvent) + Sync),
    cancel: &Option<Arc<AtomicBool>>,
    confirm_oracle: &Option<Arc<dyn Fn(crate::agent::OracleRequest) -> bool + Send + Sync>>,
    confirm_bash: &Option<Arc<dyn Fn(crate::agent::DestructiveCommand) -> bool + Send + Sync>>,
    ask_user: &Option<
        Arc<dyn Fn(crate::agent::UserQuestionRequest) -> Result<String, String> + Send + Sync>,
    >,
    last_answer: &mut String,
) -> Result<Option<&'static str>, String> {
    let all_labels = format_check_labels(specs).unwrap_or_else(|| "static checks".to_string());
    for attempt in 0..=max_fix_attempts {
        if cancel
            .as_ref()
            .map(|c| c.load(Ordering::Relaxed))
            .unwrap_or(false)
        {
            return Ok(None);
        }
        emit_loop(
            on_event,
            mode,
            (pass_offset + attempt).min(total_passes),
            total_passes,
            format!("checking ({all_labels})…"),
        );
        let mut failures: Vec<(String, String, i32, String)> = Vec::new();
        for spec in specs {
            if cancel
                .as_ref()
                .map(|c| c.load(Ordering::Relaxed))
                .unwrap_or(false)
            {
                return Ok(None);
            }
            let mut vcfg = cfg.clone();
            vcfg.workdir = spec.cwd.clone();
            let (out, is_err) = run_bash_streaming(
                &vcfg,
                &spec.cmd,
                cfg.tool_timeout_secs,
                cancel.as_deref(),
                None,
                None,
            );
            if cancel
                .as_ref()
                .map(|c| c.load(Ordering::Relaxed))
                .unwrap_or(false)
            {
                return Ok(None);
            }
            let code = parse_exit_code(&out, is_err);
            if is_err || code != 0 {
                let tail: String = out
                    .chars()
                    .rev()
                    .take(2500)
                    .collect::<String>()
                    .chars()
                    .rev()
                    .collect();
                failures.push((spec.label.clone(), spec.cmd.clone(), code, tail));
            }
        }
        if failures.is_empty() {
            emit_loop(
                on_event,
                mode,
                (pass_offset + attempt).min(total_passes),
                total_passes,
                format!("verified ({all_labels})"),
            );
            return Ok(Some("PASS"));
        }
        let fail_labels = failures
            .iter()
            .map(|(l, _, _, _)| l.as_str())
            .collect::<Vec<_>>()
            .join(" · ");
        if attempt == max_fix_attempts {
            emit_loop(
                on_event,
                mode,
                total_passes,
                total_passes,
                format!("check failed ({fail_labels})"),
            );
            return Ok(Some("FAIL"));
        }
        emit_loop(
            on_event,
            mode,
            (pass_offset + attempt + 1).min(total_passes),
            total_passes,
            format!("check failed ({fail_labels}); fixing…"),
        );
        let mut msg = String::from("[Static check]:\n");
        for (lbl, cmd, code, tail) in &failures {
            msg.push_str(&format!("\n### {lbl} (`{cmd}`, exit {code})\n{tail}\n"));
        }
        msg.push_str(
            "\nFix the failures above cleanly, then write a single, complete, standalone final answer directly to the user without mentioning this check or referencing a prior draft.",
        );
        let mut msgs = load_latest_messages(cfg, initial);
        msgs.push(Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str(msg)),
        ]));
        let (res_n, _, ans_n) = run_pass_with_stats_opts(
            cfg,
            msgs,
            on_event,
            clone_hooks_without_steer(cancel, confirm_oracle, confirm_bash, ask_user),
            true,
        );
        res_n?;
        if !ans_n.trim().is_empty() {
            *last_answer = ans_n;
        }
    }
    Ok(Some("FAIL"))
}

fn run_auto_loop(
    cfg: &Config,
    initial: Vec<Value>,
    on_event: &(dyn Fn(&AgentEvent) + Sync),
    hooks: AgentHooks,
) -> Result<(), String> {
    let max_passes = cfg.loop_cfg.max_passes.clamp(2, 4);
    let max_fix = max_passes.saturating_sub(1);
    let cancel = hooks.cancel.clone();
    let confirm_oracle = hooks.confirm_oracle.clone();
    let confirm_bash = hooks.confirm_bash.clone();
    let ask_user = hooks.ask_user.clone();
    let goal = last_user_goal(&initial);
    let status_before = git_dirty_fingerprint(&cfg.workdir);

    let (res1, tools1, mut last_answer) =
        run_pass_with_stats_opts(cfg, initial.clone(), on_event, hooks, true);
    res1?;
    if is_cancelled(&cancel) {
        return Ok(());
    }

    let status_after = git_dirty_fingerprint(&cfg.workdir);
    let changed = changed_files_between_maps(&status_before, &status_after);
    let has_override = if !cfg.loop_cfg.verify_cmd.trim().is_empty() {
        is_custom_verify_override(&cfg.loop_cfg.verify_cmd)
    } else {
        crate::agent::load_project_config(&cfg.workdir)
            .and_then(|p| p.verify_cmd)
            .map(|v| is_custom_verify_override(&v))
            .unwrap_or(false)
    };
    if changed.is_empty() && !has_override && tools1 < 3 {
        emit_deferred_final(on_event, &last_answer);
        return Ok(());
    }

    let mut verify_status: Option<&'static str> = None;
    if !changed.is_empty() || has_override {
        let specs = resolve_verify_specs(cfg, &changed);
        if !specs.is_empty() {
            verify_status = run_verify_step(
                cfg,
                &initial,
                LoopMode::Auto,
                &specs,
                max_fix,
                2,
                max_passes,
                on_event,
                &cancel,
                &confirm_oracle,
                &confirm_bash,
                &ask_user,
                &mut last_answer,
            )?;
        }
    }

    if is_cancelled(&cancel) {
        return Ok(());
    }

    emit_loop(
        on_event,
        LoopMode::Auto,
        max_passes,
        max_passes,
        "fresh-context review checking result…",
    );
    let diff = if is_git_repo(&cfg.workdir) {
        git_diff_summary(&cfg.workdir, 8000)
    } else {
        String::new()
    };
    let latest_msgs = load_latest_messages(cfg, &initial);
    let evidence = recent_tool_evidence(&latest_msgs, 4000);
    let critique = match run_critic_once(
        cfg,
        &goal,
        &last_answer,
        &diff,
        &evidence,
        verify_status,
        cancel.as_deref(),
    ) {
        Ok(c) => c,
        Err(e) if e == crate::http::CANCELLED_ERR => return Ok(()),
        Err(e) => {
            emit_loop(
                on_event,
                LoopMode::Auto,
                max_passes,
                max_passes,
                format!("review skipped: {e}"),
            );
            emit_deferred_final(on_event, &last_answer);
            return Ok(());
        }
    };
    if critique.trim().is_empty() {
        emit_loop(
            on_event,
            LoopMode::Auto,
            max_passes,
            max_passes,
            "review returned empty; skipping",
        );
        emit_deferred_final(on_event, &last_answer);
        return Ok(());
    }
    if critique.trim().to_ascii_uppercase().starts_with("LGTM") {
        emit_loop(
            on_event,
            LoopMode::Auto,
            max_passes,
            max_passes,
            "review approved (LGTM)",
        );
        emit_deferred_final(on_event, &last_answer);
        return Ok(());
    }
    emit_loop(
        on_event,
        LoopMode::Auto,
        max_passes,
        max_passes,
        format!("refining: {}", one_line(&critique, 72)),
    );
    let pre_refine_status = git_dirty_fingerprint(&cfg.workdir);
    let mut msgs = latest_msgs;
    msgs.push(Value::obj(vec![
        ("role".into(), Value::str("user")),
        (
            "content".into(),
            Value::str(format!(
                "[Second look]:\n{critique}\n\nFix any concrete issues above (verify in the workspace if needed), then write a single, complete, standalone final answer directly to the user. Do not mention this review, say 'Fair points', apologize, or reference an earlier draft."
            )),
        ),
    ]));
    let (res_n, _, ans_n) = run_pass_with_stats_opts(
        cfg,
        msgs,
        on_event,
        clone_hooks_without_steer(&cancel, &confirm_oracle, &confirm_bash, &ask_user),
        true,
    );
    res_n?;
    if !ans_n.trim().is_empty() {
        last_answer = ans_n;
    }
    let post_refine_changed =
        changed_files_between_maps(&pre_refine_status, &git_dirty_fingerprint(&cfg.workdir));
    if !post_refine_changed.is_empty() {
        let specs = resolve_verify_specs(cfg, &post_refine_changed);
        if !specs.is_empty() {
            let _ = run_verify_step(
                cfg,
                &initial,
                LoopMode::Auto,
                &specs,
                0,
                max_passes,
                max_passes,
                on_event,
                &cancel,
                &confirm_oracle,
                &confirm_bash,
                &ask_user,
                &mut last_answer,
            )?;
        }
    }
    emit_deferred_final(on_event, &last_answer);
    Ok(())
}

fn append_to_user_text(msg: &mut Value, suffix: &str) -> Option<String> {
    let Value::Obj(pairs) = msg else {
        return None;
    };
    let (_, content) = pairs.iter_mut().find(|(k, _)| k == "content")?;
    match content {
        Value::Str(s) => {
            let orig = s.clone();
            s.push_str(suffix);
            Some(orig)
        }
        Value::Arr(items) => {
            for item in items.iter_mut() {
                if let Value::Obj(ip) = item {
                    let is_text = ip
                        .iter()
                        .any(|(k, v)| k == "type" && v.as_str() == Some("text"));
                    if is_text {
                        if let Some((_, Value::Str(t))) = ip.iter_mut().find(|(k, _)| k == "text") {
                            let orig = t.clone();
                            t.push_str(suffix);
                            return Some(orig);
                        }
                    }
                }
            }
            None
        }
        _ => None,
    }
}

fn strip_ephemeral_note(msg: &mut Value, orig: &str) -> bool {
    let Value::Obj(pairs) = msg else {
        return false;
    };
    let Some((_, content)) = pairs.iter_mut().find(|(k, _)| k == "content") else {
        return false;
    };
    match content {
        Value::Str(mc) if mc.contains("<recurrent_notes ephemeral=\"true\">") => {
            *mc = orig.to_string();
            true
        }
        Value::Arr(items) => {
            for item in items.iter_mut() {
                if let Value::Obj(ip) = item {
                    let is_text = ip
                        .iter()
                        .any(|(k, v)| k == "type" && v.as_str() == Some("text"));
                    if is_text {
                        if let Some((_, Value::Str(t))) = ip.iter_mut().find(|(k, _)| k == "text") {
                            if t.contains("<recurrent_notes ephemeral=\"true\">") {
                                *t = orig.to_string();
                                return true;
                            }
                        }
                    }
                }
            }
            false
        }
        _ => false,
    }
}

fn run_deep_loop(
    cfg: &Config,
    initial: Vec<Value>,
    on_event: &(dyn Fn(&AgentEvent) + Sync),
    hooks: AgentHooks,
) -> Result<(), String> {
    let total = 3usize;
    let cancel = hooks.cancel.clone();
    let confirm_oracle = hooks.confirm_oracle.clone();
    let confirm_bash = hooks.confirm_bash.clone();
    let ask_user = hooks.ask_user.clone();
    let goal = last_user_goal(&initial);
    let status_before = git_dirty_fingerprint(&cfg.workdir);

    emit_loop(on_event, LoopMode::Deep, 1, total, "drafting initial approach…");
    let mut draft_msgs = initial.clone();
    let draft_suffix =
        "\n\nDraft a concise initial plan or solution hypothesis before acting (no tools yet).";
    let appended = draft_msgs
        .iter_mut()
        .rev()
        .find(|m| m.get_str("role") == Some("user"))
        .and_then(|m| append_to_user_text(m, draft_suffix))
        .is_some();
    if !appended {
        draft_msgs.push(Value::obj(vec![
            ("role".into(), Value::str("user")),
            (
                "content".into(),
                Value::str("Draft a concise initial plan or solution hypothesis before acting (no tools yet)."),
            ),
        ]));
    }
    let draft = match run_single_shot_text(cfg, &draft_msgs, 0.35, 2048, cancel.as_deref()) {
        Ok(d) => d,
        Err(e) if e == crate::http::CANCELLED_ERR => return Ok(()),
        Err(_) => String::new(),
    };
    if is_cancelled(&cancel) {
        return Ok(());
    }

    let critique = if !draft.is_empty() {
        emit_loop(on_event, LoopMode::Deep, 2, total, "adversarial critique…");
        let crit_sys = Value::obj(vec![
            ("role".into(), Value::str("system")),
            (
                "content".into(),
                Value::str(
                    "Challenge the draft approach rigorously: identify hidden assumptions, edge cases, simpler alternatives, and likely failure modes. Be concise.",
                ),
            ),
        ]);
        let crit_user = Value::obj(vec![
            ("role".into(), Value::str("user")),
            (
                "content".into(),
                Value::str(format!("Goal:\n{goal}\n\nDraft:\n{draft}")),
            ),
        ]);
        match run_single_shot_text(cfg, &[crit_sys, crit_user], 0.25, 2048, cancel.as_deref()) {
            Ok(c) => c,
            Err(e) if e == crate::http::CANCELLED_ERR => return Ok(()),
            Err(_) => String::new(),
        }
    } else {
        String::new()
    };
    if is_cancelled(&cancel) {
        return Ok(());
    }

    emit_loop(on_event, LoopMode::Deep, 3, total, "synthesizing & executing…");
    // Ephemeral guidance: injected only for the synthesis run, never polluting saved transcript.
    let mut synth_initial = initial.clone();
    let mut last_answer: String;
    let res = if !draft.is_empty() || !critique.is_empty() {
        let mut note = String::new();
        note.push_str("\n\n<recurrent_notes ephemeral=\"true\">\n");
        if !draft.is_empty() {
            note.push_str(&format!("Initial draft:\n{draft}\n\n"));
        }
        if !critique.is_empty() {
            note.push_str(&format!("Adversarial critique:\n{critique}\n"));
        }
        note.push_str("</recurrent_notes>");
        let orig = synth_initial
            .last_mut()
            .and_then(|m| append_to_user_text(m, &note));
        if let Some(orig) = orig {
            let (r, _, ans) = run_pass_with_stats_opts(cfg, synth_initial, on_event, hooks, true);
            last_answer = ans;
            // Clean ephemeral block out of persisted transcript.json so future KV stays lean.
            if let Some(sd) = cfg.session_dir.as_ref() {
                let mut saved = crate::agent::load_transcript_file(&sd.join("transcript.json"));
                for m in &mut saved {
                    if strip_ephemeral_note(m, &orig) {
                        break;
                    }
                }
                let _ = write_transcript(cfg, &saved);
            }
            r
        } else {
            let (r, _, ans) = run_pass_with_stats_opts(cfg, initial.clone(), on_event, hooks, true);
            last_answer = ans;
            r
        }
    } else {
        let (r, _, ans) = run_pass_with_stats_opts(cfg, initial.clone(), on_event, hooks, true);
        last_answer = ans;
        r
    };
    res?;
    if is_cancelled(&cancel) {
        return Ok(());
    }
    let changed = changed_files_between_maps(&status_before, &git_dirty_fingerprint(&cfg.workdir));
    if !changed.is_empty() {
        let specs = resolve_verify_specs(cfg, &changed);
        if !specs.is_empty() {
            let _ = run_verify_step(
                cfg,
                &initial,
                LoopMode::Deep,
                &specs,
                1,
                total,
                total,
                on_event,
                &cancel,
                &confirm_oracle,
                &confirm_bash,
                &ask_user,
                &mut last_answer,
            )?;
        }
    }
    emit_deferred_final(on_event, &last_answer);
    Ok(())
}

fn parse_exit_code(out: &str, is_err: bool) -> i32 {
    for line in out.lines().take(4) {
        if let Some(rest) = line.strip_prefix("exit code:") {
            if let Ok(code) = rest.trim().parse::<i32>() {
                return code;
            }
        }
    }
    if is_err { 1 } else { 0 }
}

fn run_race_loop(
    cfg: &Config,
    initial: Vec<Value>,
    on_event: &(dyn Fn(&AgentEvent) + Sync),
    hooks: AgentHooks,
) -> Result<(), String> {
    if !is_git_repo(&cfg.workdir) {
        emit_loop(
            on_event,
            LoopMode::Race,
            1,
            2,
            "not a git repo; falling back to Auto",
        );
        return run_auto_loop(cfg, initial, on_event, hooks);
    }
    let race_started = std::time::Instant::now();
    let n = cfg.loop_cfg.max_passes.clamp(2, 4);
    let temps = [0.15_f64, 0.45_f64, 0.70_f64, 0.30_f64];
    let cancel = hooks.cancel.clone();
    let confirm_bash = hooks.confirm_bash.clone();
    let base_dir = cfg
        .session_dir
        .clone()
        .unwrap_or_else(|| std::env::temp_dir().join(format!("folk-race-{}", std::process::id())));
    let goal = last_user_goal(&initial);

    // Snapshot dirty working tree once so each detached worktree starts from the user's exact state.
    let repo_root = Command::new("git")
        .arg("-C")
        .arg(&cfg.workdir)
        .args(["rev-parse", "--show-toplevel"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()))
        .unwrap_or_else(|| cfg.workdir.clone());
    let repo_root_canon = fs::canonicalize(&repo_root).unwrap_or_else(|_| repo_root.clone());
    let wd_canon = fs::canonicalize(&cfg.workdir).unwrap_or_else(|_| cfg.workdir.clone());
    let rel_subdir = wd_canon
        .strip_prefix(&repo_root_canon)
        .ok()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf);
    let base_tracked_diff: Vec<u8> = Command::new("git")
        .arg("-C")
        .arg(&repo_root_canon)
        .args(["diff", "--binary", "HEAD"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| o.stdout)
        .unwrap_or_default();
    let base_untracked: Vec<String> = Command::new("git")
        .arg("-C")
        .arg(&repo_root_canon)
        .args(["ls-files", "--others", "--exclude-standard", "-z"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            o.stdout
                .split(|b| *b == 0)
                .filter(|s| !s.is_empty())
                .map(|s| String::from_utf8_lossy(s).into_owned())
                .collect()
        })
        .unwrap_or_default();
    let has_dirty_base = !base_tracked_diff.is_empty() || !base_untracked.is_empty();

    emit_loop(
        on_event,
        LoopMode::Race,
        1,
        n,
        format!("running {n} parallel worktree attempts…"),
    );

    let verify_lock = std::sync::Mutex::new(());
    let verify_lock_ref = &verify_lock;
    let results: Vec<(usize, String, String, Option<i32>, usize, usize, f64)> =
        std::thread::scope(|s| {
            let mut handles = Vec::new();
            for idx in 0..n {
                let wt_res = TempWorktree::create(&repo_root_canon, &base_dir, &format!("{idx}"));
                let mut wcfg = cfg.clone();
                wcfg.temperature = temps[idx % temps.len()];
                wcfg.loop_cfg.mode = LoopMode::Off;
                wcfg.depth = 1;
                wcfg.session_dir = None;
                let init = initial.clone();
                let c_arc = cancel.clone();
                let cb_arc = confirm_bash.clone();
                let diff_bytes = base_tracked_diff.as_slice();
                let untracked_ref = base_untracked.as_slice();
                let root_ref = repo_root_canon.as_path();
                let sub_ref = rel_subdir.as_deref();
                handles.push(s.spawn(move || {
                    let wt = match wt_res {
                        Ok(w) => w,
                        Err(e) => {
                            return (
                                idx,
                                format!("worktree error: {e}"),
                                String::new(),
                                Some(1),
                                0,
                                0,
                                0.0,
                            )
                        }
                    };
                    if has_dirty_base {
                        if !diff_bytes.is_empty() {
                            let tmp_patch = wt.path.join(".folk-race-base.patch");
                            if fs::write(&tmp_patch, diff_bytes).is_ok() {
                                let _ = Command::new("git")
                                    .arg("-C")
                                    .arg(&wt.path)
                                    .args(["apply", "--allow-empty"])
                                    .arg(&tmp_patch)
                                    .stdin(Stdio::null())
                                    .stdout(Stdio::null())
                                    .stderr(Stdio::null())
                                    .status();
                                let _ = fs::remove_file(&tmp_patch);
                            }
                        }
                        for rel in untracked_ref {
                            let src = root_ref.join(rel);
                            let dst = wt.path.join(rel);
                            if src.is_file() {
                                if let Some(parent) = dst.parent() {
                                    let _ = fs::create_dir_all(parent);
                                }
                                let _ = fs::copy(&src, &dst);
                            }
                        }
                        let _ = Command::new("git")
                            .arg("-C")
                            .arg(&wt.path)
                            .args(["add", "-A"])
                            .stdin(Stdio::null())
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .status();
                        let _ = Command::new("git")
                            .arg("-C")
                            .arg(&wt.path)
                            .args([
                                "-c",
                                "user.name=folk",
                                "-c",
                                "user.email=folk@localhost",
                                "-c",
                                "commit.gpgsign=false",
                                "commit",
                                "--no-verify",
                                "-m",
                                "folk-race-base",
                            ])
                            .stdin(Stdio::null())
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .status();
                    }
                    wcfg.workdir = match sub_ref {
                        Some(sub) => wt.path.join(sub),
                        None => wt.path.clone(),
                    };
                    let cand_role = format!("candidate #{idx}");
                    on_event(&AgentEvent::SubagentProgress {
                        role: cand_role.clone(),
                        detail: "started".to_string(),
                    });
                    let w_stats = std::sync::Mutex::new((0usize, 0usize, 0.0f64));
                    let on_worker = |ev: &AgentEvent| match ev {
                        AgentEvent::ToolCall { name, command, .. } => {
                            on_event(&AgentEvent::SubagentProgress {
                                role: cand_role.clone(),
                                detail: format!("{name}: {}", one_line(command, 80)),
                            });
                        }
                        AgentEvent::Turn {
                            prompt_tokens,
                            completion_tokens,
                            timings,
                            ..
                        } => {
                            if let Ok(mut g) = w_stats.lock() {
                                g.0 = *prompt_tokens;
                                g.1 = *completion_tokens;
                                if timings.predicted_per_second.is_finite()
                                    && timings.predicted_per_second > g.2
                                {
                                    g.2 = timings.predicted_per_second;
                                }
                            }
                        }
                        _ => {}
                    };
                    let (_, _, final_txt) = run_pass_with_stats(
                        &wcfg,
                        init,
                        &on_worker,
                        AgentHooks {
                            cancel: c_arc.clone(),
                            confirm_bash: cb_arc.clone(),
                            ..AgentHooks::default()
                        },
                    );
                    // Mark new untracked files with intent-to-add so git diff HEAD includes them.
                    let _ = Command::new("git")
                        .arg("-C")
                        .arg(&wt.path)
                        .args(["add", "-N", "."])
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                    let diff = Command::new("git")
                        .arg("-C")
                        .arg(&wt.path)
                        .args(["diff", "HEAD"])
                        .stdin(Stdio::null())
                        .stderr(Stdio::null())
                        .output()
                        .ok()
                        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
                        .unwrap_or_default();
                    let wt_changed: Vec<String> = Command::new("git")
                        .arg("-C")
                        .arg(&wt.path)
                        .args(["diff", "--name-only", "HEAD"])
                        .stdin(Stdio::null())
                        .stderr(Stdio::null())
                        .output()
                        .ok()
                        .map(|o| {
                            String::from_utf8_lossy(&o.stdout)
                                .lines()
                                .map(|l| l.trim().to_string())
                                .filter(|l| !l.is_empty())
                                .collect()
                        })
                        .unwrap_or_default();
                    let check_specs = resolve_verify_specs(&wcfg, &wt_changed);
                    let check_code = if check_specs.is_empty() {
                        None
                    } else {
                        on_event(&AgentEvent::SubagentProgress {
                            role: cand_role.clone(),
                            detail: "verifying…".to_string(),
                        });
                        // Serialize static checks across parallel worktrees so multiple
                        // builds don't thrash CPU/RAM page cache or Basalt's mmap experts.
                        let _verify_guard = verify_lock_ref.lock().unwrap_or_else(|e| e.into_inner());
                        let mut first_fail: Option<i32> = None;
                        for spec in check_specs {
                            let mut ccfg = wcfg.clone();
                            ccfg.workdir = spec.cwd;
                            let (out, is_err) = run_bash_streaming(
                                &ccfg,
                                &spec.cmd,
                                wcfg.tool_timeout_secs,
                                c_arc.as_deref(),
                                None,
                                None,
                            );
                            let code = parse_exit_code(&out, is_err);
                            if is_err || code != 0 {
                                first_fail = Some(if code == 0 { 1 } else { code });
                                break;
                            }
                        }
                        Some(first_fail.unwrap_or(0))
                    };
                    let done_detail = match check_code {
                        Some(0) => "verified (pass)".to_string(),
                        Some(c) => format!("check failed (exit {c})"),
                        None => "done".to_string(),
                    };
                    on_event(&AgentEvent::SubagentProgress {
                        role: cand_role,
                        detail: done_detail,
                    });
                    let (w_in, w_out, w_tps) = *w_stats.lock().unwrap_or_else(|e| e.into_inner());
                    (idx, final_txt, diff, check_code, w_in, w_out, w_tps)
                }));
            }
            handles
                .into_iter()
                .filter_map(|h| h.join().ok())
                .collect()
        });

    if is_cancelled(&cancel) {
        return Ok(());
    }
    if results.is_empty() {
        return Err("all parallel race workers failed".to_string());
    }
    let passing: Vec<&(usize, String, String, Option<i32>, usize, usize, f64)> =
        results.iter().filter(|r| r.3 == Some(0)).collect();
    let pool: Vec<&(usize, String, String, Option<i32>, usize, usize, f64)> =
        if !passing.is_empty() {
            passing
        } else {
            results.iter().collect()
        };
    emit_loop(
        on_event,
        LoopMode::Race,
        n,
        n,
        format!(
            "judging {} candidate{}…",
            pool.len(),
            if pool.len() == 1 { "" } else { "s" }
        ),
    );
    let mut judge_prompt = format!("User goal:\n{goal}\n\nPick the best candidate index (use the exact candidate number listed) and briefly explain why. Reply starting with `WINNER: <idx>`.\n\n");
    for (idx, ans, diff, code, _, _, _) in &pool {
        let chk = match code {
            Some(0) => "check=PASS",
            Some(_) => "check=FAIL",
            None => "check=NONE",
        };
        let d_short: String = diff.chars().take(2000).collect();
        judge_prompt.push_str(&format!(
            "--- Candidate {idx} ({chk}) ---\nSummary: {}\nDiff snippet:\n{d_short}\n\n",
            one_line(ans, 400)
        ));
    }
    let judge_msgs = vec![
        Value::obj(vec![
            ("role".into(), Value::str("system")),
            ("content".into(), Value::str("You are a strict engineering judge selecting the best patch.")),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str(judge_prompt)),
        ]),
    ];
    let judge_reply = match run_single_shot_text(cfg, &judge_msgs, 0.1, 2048, cancel.as_deref()) {
        Ok(r) => r,
        Err(e) if e == crate::http::CANCELLED_ERR => return Ok(()),
        Err(_) => String::new(),
    };
    if is_cancelled(&cancel) {
        return Ok(());
    }
    let picked = judge_reply
        .split("WINNER:")
        .nth(1)
        .and_then(|r| r.trim().chars().next())
        .and_then(|c| c.to_digit(10))
        .map(|d| d as usize)
        .and_then(|id| pool.iter().copied().find(|r| r.0 == id))
        .unwrap_or(pool[0]);
    let (winner_idx, win_ans, win_diff, win_code, _, _, _) = picked;
    let judge_rationale = judge_reply
        .split("WINNER:")
        .nth(1)
        .map(|tail| {
            let trimmed = tail.trim();
            let after_idx = trimmed
                .trim_start_matches(|c: char| c.is_ascii_digit())
                .trim_start_matches(|c: char| matches!(c, ' ' | '\t' | '—' | '–' | '-' | ':' | '.'));
            one_line(after_idx, 180)
        })
        .unwrap_or_default();
    let mut apply_err: Option<PathBuf> = None;
    if let Some(ref sd) = cfg.session_dir {
        let cand_dir = sd.join("race-candidates");
        let _ = fs::remove_dir_all(&cand_dir);
        if fs::create_dir_all(&cand_dir).is_ok() {
            let mut entries = Vec::new();
            for (idx, ans, diff, code, _, _, _) in &results {
                let patch_file = if !diff.trim().is_empty() {
                    let pf = format!("candidate-{idx}.patch");
                    let _ = fs::write(cand_dir.join(&pf), diff);
                    Some(pf)
                } else {
                    None
                };
                let mut obj = vec![
                    ("idx".into(), Value::Num(*idx as f64)),
                    ("winner".into(), Value::Bool(*idx == *winner_idx)),
                    ("summary".into(), Value::str(one_line(ans, 240))),
                ];
                if let Some(c) = code {
                    obj.push(("check_code".into(), Value::Num(*c as f64)));
                }
                if let Some(pf) = patch_file {
                    obj.push(("patch_file".into(), Value::str(pf)));
                }
                entries.push(Value::obj(obj));
            }
            let _ = fs::write(cand_dir.join("candidates.json"), Value::Arr(entries).to_json());
        }
    }
    if !win_diff.trim().is_empty() {
        let patch_path = base_dir.join(format!("race-candidate-{winner_idx}.patch"));
        let _ = fs::create_dir_all(&base_dir);
        let _ = fs::write(&patch_path, win_diff);
        let check_ok = Command::new("git")
            .arg("-C")
            .arg(&repo_root_canon)
            .args(["apply", "--check"])
            .arg(&patch_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        let applied = if check_ok {
            Command::new("git")
                .arg("-C")
                .arg(&repo_root_canon)
                .args(["apply"])
                .arg(&patch_path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        } else {
            Command::new("git")
                .arg("-C")
                .arg(&repo_root_canon)
                .args(["apply", "--3way"])
                .arg(&patch_path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        };
        if applied {
            let _ = fs::remove_file(&patch_path);
        } else {
            apply_err = Some(patch_path);
        }
    }
    let mut final_text = if win_ans.trim().is_empty() {
        judge_reply.clone()
    } else {
        win_ans.clone()
    };
    if let Some(ref saved_patch) = apply_err {
        final_text.push_str(&format!(
            "\n\n[warning: winning candidate #{winner_idx} patch could not be applied cleanly to the working tree; saved to {}]",
            saved_patch.display()
        ));
    }
    let chk_note = match win_code {
        Some(0) => " · verified".to_string(),
        Some(c) => format!(" · check exit {c}"),
        None => String::new(),
    };
    let apply_note = if apply_err.is_some() {
        " · patch not applied"
    } else {
        ""
    };
    let race_summary = if judge_rationale.is_empty() {
        format!("Parallel race ({n} candidates, selected #{winner_idx}{chk_note}{apply_note})")
    } else {
        format!(
            "Parallel race ({n} candidates, selected #{winner_idx}{chk_note}{apply_note}): {judge_rationale}"
        )
    };
    let ctx_now = if cfg.session_dir.is_some() {
        let mut saved = load_latest_messages(cfg, &initial);
        saved.push(Value::obj(vec![
            ("role".into(), Value::str("assistant")),
            ("reasoning_content".into(), Value::str(race_summary)),
            ("content".into(), Value::str(final_text.clone())),
        ]));
        let est = crate::agent::estimate_tokens(&saved);
        let _ = write_transcript(cfg, &saved);
        est
    } else {
        crate::agent::estimate_tokens(&initial)
    };
    let total_in: usize = results.iter().map(|r| r.4).sum();
    let total_out: usize = results.iter().map(|r| r.5).sum();
    let best_tps: f64 = results.iter().map(|r| r.6).fold(0.0, f64::max);
    emit_loop(
        on_event,
        LoopMode::Race,
        n,
        n,
        format!("selected candidate #{winner_idx}{chk_note}{apply_note}"),
    );
    on_event(&AgentEvent::Turn {
        n: 1,
        context_tokens: ctx_now,
        prompt_tokens: total_in,
        completion_tokens: total_out,
        elapsed_secs: race_started.elapsed().as_secs(),
        timings: crate::agent::TurnTimings {
            predicted_per_second: best_tps,
            ..Default::default()
        },
    });
    on_event(&AgentEvent::Final { text: final_text });
    Ok(())
}

/// Entry point supporting `Off`, `Auto`, `Deep`, and `Race`.
pub fn run_agent_with_loop(
    cfg: &Config,
    initial: Vec<Value>,
    on_event: &(dyn Fn(&AgentEvent) + Sync),
    hooks: AgentHooks,
) -> Result<(), String> {
    if cfg.depth > 0 || cfg.loop_cfg.mode == LoopMode::Off {
        return run_agent_with_hooks(cfg, initial, on_event, hooks);
    }
    match cfg.loop_cfg.mode {
        LoopMode::Off => run_agent_with_hooks(cfg, initial, on_event, hooks),
        LoopMode::Auto => run_auto_loop(cfg, initial, on_event, hooks),
        LoopMode::Deep => run_deep_loop(cfg, initial, on_event, hooks),
        LoopMode::Race => run_race_loop(cfg, initial, on_event, hooks),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::AtomicUsize;

    fn spawn_mock_replies(replies: Vec<String>) -> (String, Arc<AtomicUsize>, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let count_srv = count.clone();
        let handle = std::thread::spawn(move || {
            for body in replies {
                let Ok((mut sock, _)) = listener.accept() else { break };
                let _ = sock.set_read_timeout(Some(std::time::Duration::from_secs(3)));
                let mut raw = Vec::new();
                let mut buf = [0u8; 4096];
                loop {
                    match sock.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            raw.extend_from_slice(&buf[..n]);
                            if let Some(hdr_end) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                                let hdr = String::from_utf8_lossy(&raw[..hdr_end]);
                                let cl = hdr
                                    .lines()
                                    .find_map(|l| {
                                        let (k, v) = l.split_once(':')?;
                                        if k.trim().eq_ignore_ascii_case("content-length") {
                                            v.trim().parse::<usize>().ok()
                                        } else {
                                            None
                                        }
                                    })
                                    .unwrap_or(0);
                                if raw.len() >= hdr_end + 4 + cl {
                                    break;
                                }
                            }
                        }
                        Err(_) => break,
                    }
                }
                count_srv.fetch_add(1, Ordering::Relaxed);
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes());
                let _ = sock.flush();
            }
        });
        (format!("http://127.0.0.1:{}/v1", addr.port()), count, handle)
    }

    fn text_reply(s: &str) -> String {
        let msg = Value::obj(vec![
            ("role".into(), Value::str("assistant")),
            ("content".into(), Value::str(s.to_string())),
        ]);
        Value::obj(vec![
            (
                "choices".into(),
                Value::arr(vec![Value::obj(vec![
                    ("message".into(), msg),
                    ("finish_reason".into(), Value::str("stop")),
                ])]),
            ),
            (
                "usage".into(),
                Value::obj(vec![
                    ("prompt_tokens".into(), Value::Num(100.0)),
                    ("completion_tokens".into(), Value::Num(20.0)),
                ]),
            ),
        ])
        .to_json()
    }

    #[test]
    fn auto_loop_skips_critic_on_simple_qa() {
        let (url, count, srv) = spawn_mock_replies(vec![text_reply("Simple answer.")]);
        let cfg = Config {
            base_url: url,
            stream: false,
            context_window: 32768,
            loop_cfg: LoopConfig {
                mode: LoopMode::Auto,
                max_passes: 2,
                verify_cmd: String::new(),
            },
            ..Config::default()
        };
        let msgs = crate::agent::initial_messages("t.json", "what is 2+2?".into());
        run_agent_with_loop(&cfg, msgs, &|_| {}, AgentHooks::default()).unwrap();
        srv.join().unwrap();
        assert_eq!(count.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn auto_loop_verifies_and_stops_on_lgtm() {
        let (url, count, srv) = spawn_mock_replies(vec![
            text_reply("Draft solution."),
            text_reply("LGTM"),
        ]);
        let dir = std::env::temp_dir().join(format!("folk-auto-lgtm-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let cfg = Config {
            base_url: url,
            workdir: dir.clone(),
            stream: false,
            context_window: 32768,
            loop_cfg: LoopConfig {
                mode: LoopMode::Auto,
                max_passes: 3,
                verify_cmd: "true".to_string(),
            },
            ..Config::default()
        };
        let msgs = crate::agent::initial_messages("t.json", "write helper".into());
        let events = std::sync::Mutex::new(Vec::<String>::new());
        run_agent_with_loop(
            &cfg,
            msgs,
            &|ev| {
                if let AgentEvent::LoopProgress { detail, .. } = ev {
                    events.lock().unwrap().push(detail.clone());
                }
            },
            AgentHooks::default(),
        )
        .unwrap();
        srv.join().unwrap();
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(count.load(Ordering::Relaxed), 2);
        let evs = events.lock().unwrap();
        assert!(evs.iter().any(|d| d.contains("verified")));
        assert!(evs.iter().any(|d| d.contains("LGTM")));
    }

    #[test]
    fn auto_loop_retries_failed_verify_then_passes() {
        let dir = std::env::temp_dir().join(format!("folk-verify-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let marker = dir.join("ok");
        // Verify cmd creates marker on first run (exiting 1), succeeds on second run (exiting 0).
        let cmd = format!(
            "test -f '{}' || (touch '{}' && echo FAIL_ONCE && exit 1)",
            marker.display(),
            marker.display()
        );
        let (url, count, srv) = spawn_mock_replies(vec![
            text_reply("Attempt 1 done"),
            text_reply("Attempt 2 done"),
            text_reply("LGTM"),
        ]);
        let cfg = Config {
            base_url: url,
            workdir: dir.clone(),
            session_dir: Some(dir.clone()),
            stream: false,
            context_window: 32768,
            loop_cfg: LoopConfig {
                mode: LoopMode::Auto,
                max_passes: 3,
                verify_cmd: cmd,
            },
            ..Config::default()
        };
        let msgs = crate::agent::initial_messages("t.json", "fix test".into());
        run_agent_with_loop(&cfg, msgs, &|_| {}, AgentHooks::default()).unwrap();
        srv.join().unwrap();
        assert_eq!(count.load(Ordering::Relaxed), 3);
        assert!(marker.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn detect_verify_spec_handles_package_json_and_skips_docs_only() {
        let dir = std::env::temp_dir().join(format!("folk-detect-spec-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(
            dir.join("package.json"),
            r#"{"scripts":{"test":"vitest","typecheck":"tsc --noEmit"}}"#,
        )
        .unwrap();
        fs::write(dir.join("pnpm-lock.yaml"), "").unwrap();

        // Docs-only changes skip auto-verify entirely.
        assert!(detect_verify_spec(&dir, &["README.md".to_string(), "docs/shot.png".to_string()]).is_none());

        // Code edit picks pnpm typecheck (never runs test scripts).
        let spec = detect_verify_spec(&dir, &["sub/index.ts".to_string()]).unwrap();
        assert_eq!(spec.cmd, "pnpm run typecheck");
        assert_eq!(spec.label, "pnpm typecheck");

        // package.json with ONLY a test script returns None (strictly static-only).
        fs::write(
            dir.join("package.json"),
            r#"{"scripts":{"test":"vitest"}}"#,
        )
        .unwrap();
        assert!(detect_verify_spec(&dir, &["sub/index.ts".to_string()]).is_none());

        // Cargo.toml uses cargo check --tests (respecting CARGO_NET_OFFLINE).
        let cargo_dir = dir.join("rust");
        fs::create_dir_all(&cargo_dir).unwrap();
        fs::write(cargo_dir.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
        let cspec = detect_verify_spec(&cargo_dir, &[]).unwrap();
        let offline = std::env::var("CARGO_NET_OFFLINE")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        assert_eq!(
            cspec.cmd,
            if offline { "cargo check --tests --offline" } else { "cargo check --tests" }
        );
        assert_eq!(cspec.label, "cargo check");

        // go.mod uses go vet ./....
        let go_dir = dir.join("go");
        fs::create_dir_all(&go_dir).unwrap();
        fs::write(go_dir.join("go.mod"), "module example.com/x\n").unwrap();
        let gspec = detect_verify_spec(&go_dir, &[]).unwrap();
        assert_eq!(gspec.cmd, "go vet ./...");
        assert_eq!(gspec.label, "go vet");

        // Backward-compat parse_opt maps old modes cleanly.
        assert_eq!(LoopMode::parse_opt("refine"), Some(LoopMode::Auto));
        assert_eq!(LoopMode::parse_opt("verify"), Some(LoopMode::Auto));
        assert_eq!(LoopMode::parse_opt("deep"), Some(LoopMode::Deep));
        assert_eq!(LoopMode::parse_opt("race"), Some(LoopMode::Race));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_verify_spec_respects_folk_json_and_off_auto_sentinels() {
        let dir = std::env::temp_dir().join(format!("folk-resolve-spec-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
        fs::write(
            dir.join(crate::agent::PROJECT_CONFIG_FILE),
            r#"{"verify_cmd":"cargo clippy --tests"}"#,
        )
        .unwrap();

        let mut cfg = Config {
            workdir: dir.clone(),
            ..Config::default()
        };
        // folk.json override wins when local override is empty.
        let s1 = resolve_verify_spec(&cfg, &[]).unwrap();
        assert_eq!(s1.cmd, "cargo clippy --tests");
        assert_eq!(s1.label, "cargo clippy");

        // "off" sentinel disables verification cleanly and is not a custom override.
        cfg.loop_cfg.verify_cmd = "off".into();
        assert!(!is_custom_verify_override(&cfg.loop_cfg.verify_cmd));
        assert!(resolve_verify_spec(&cfg, &[]).is_none());

        // "auto" sentinel bypasses folk.json and uses static auto-detection.
        cfg.loop_cfg.verify_cmd = "auto".into();
        assert!(!is_custom_verify_override(&cfg.loop_cfg.verify_cmd));
        let s3 = resolve_verify_spec(&cfg, &[]).unwrap();
        assert_eq!(s3.label, "cargo check");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn detect_verify_specs_matches_each_language_independently() {
        let dir = std::env::temp_dir().join(format!("folk-polyglot-spec-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::create_dir_all(dir.join("web")).unwrap();
        fs::write(dir.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
        fs::write(
            dir.join("package.json"),
            r#"{"scripts":{"typecheck":"tsc --noEmit"}}"#,
        )
        .unwrap();
        fs::write(dir.join("pnpm-lock.yaml"), "").unwrap();

        // Editing only TS runs only pnpm typecheck.
        let ts_only = detect_verify_specs(&dir, &["web/App.tsx".to_string()]);
        assert_eq!(ts_only.len(), 1);
        assert_eq!(ts_only[0].cmd, "pnpm run typecheck");

        // Editing only Rust runs only cargo check.
        let rs_only = detect_verify_specs(&dir, &["src/lib.rs".to_string()]);
        assert_eq!(rs_only.len(), 1);
        assert_eq!(rs_only[0].label, "cargo check");

        // Editing both returns both checkers.
        let both = detect_verify_specs(&dir, &["src/lib.rs".to_string(), "web/App.tsx".to_string()]);
        assert_eq!(both.len(), 2);
        assert_eq!(
            format_check_labels(&both).as_deref(),
            Some("cargo check · pnpm typecheck")
        );

        // Polyglot subdirs: Go + npm + loose Python script.
        let mono = dir.join("mono");
        fs::create_dir_all(mono.join("backend")).unwrap();
        fs::create_dir_all(mono.join("frontend")).unwrap();
        fs::create_dir_all(mono.join("scripts")).unwrap();
        fs::write(mono.join("backend/go.mod"), "module example.com/b\n").unwrap();
        fs::write(
            mono.join("frontend/package.json"),
            r#"{"scripts":{"typecheck":"tsc --noEmit"}}"#,
        )
        .unwrap();
        fs::write(mono.join("scripts/tool.py"), "print(1)\n").unwrap();
        let all = detect_verify_specs(
            &mono,
            &[
                "backend/main.go".to_string(),
                "frontend/index.ts".to_string(),
                "scripts/tool.py".to_string(),
            ],
        );
        assert_eq!(all.len(), 3);
        assert!(all.iter().any(|s| s.cmd == "go vet ./..." && s.cwd == mono.join("backend")));
        assert!(all
            .iter()
            .any(|s| s.cmd == "npm run typecheck" && s.cwd == mono.join("frontend")));
        assert!(all
            .iter()
            .any(|s| s.cmd == "python3 -m py_compile 'scripts/tool.py'" && s.cwd == mono));
        assert_eq!(
            detect_project_check_label(&mono).as_deref(),
            Some("npm typecheck · go vet")
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn deep_loop_discards_ephemeral_notes_from_transcript() {
        let (url, count, srv) = spawn_mock_replies(vec![
            text_reply("INITIAL_DRAFT_MARKER"),
            text_reply("CRITIQUE_MARKER"),
            text_reply("FINAL_SYNTH_ANSWER"),
        ]);
        let dir = std::env::temp_dir().join(format!("folk-deep-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let cfg = Config {
            base_url: url,
            workdir: dir.clone(),
            session_dir: Some(dir.clone()),
            stream: false,
            context_window: 32768,
            loop_cfg: LoopConfig {
                mode: LoopMode::Deep,
                max_passes: 3,
                verify_cmd: String::new(),
            },
            ..Config::default()
        };
        let msgs = crate::agent::initial_messages("t.json", "design cache".into());
        run_agent_with_loop(&cfg, msgs, &|_| {}, AgentHooks::default()).unwrap();
        srv.join().unwrap();
        assert_eq!(count.load(Ordering::Relaxed), 3);
        let saved = fs::read_to_string(dir.join("transcript.json")).unwrap();
        assert!(!saved.contains("INITIAL_DRAFT_MARKER"));
        assert!(!saved.contains("CRITIQUE_MARKER"));
        assert!(saved.contains("FINAL_SYNTH_ANSWER"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn dirty_file_reedit_triggers_auto_verify() {
        let dir = std::env::temp_dir().join(format!("folk-dirty-fp-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Command::new("git").arg("-C").arg(&dir).args(["init", "-b", "main"]).output().unwrap();
        let f = dir.join("lib.rs");
        fs::write(&f, "fn a() {}\n").unwrap();
        Command::new("git").arg("-C").arg(&dir).args(["add", "lib.rs"]).output().unwrap();
        Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@l", "-c", "commit.gpgsign=false", "commit", "-m", "init"])
            .output()
            .unwrap();
        // Make file already dirty before pass 1.
        fs::write(&f, "fn a() { let x = 1; }\n").unwrap();
        let fp_before = git_dirty_fingerprint(&dir);
        // Edit file again (same length class, still porcelain " M lib.rs").
        fs::write(&f, "fn a() { let x = 2; }\n").unwrap();
        let fp_after = git_dirty_fingerprint(&dir);
        assert_eq!(changed_files_between_maps(&fp_before, &fp_after), vec!["lib.rs".to_string()]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn deep_loop_stops_when_cancelled_during_draft() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = hits.clone();
        let srv = std::thread::spawn(move || {
            if let Ok((mut s, _)) = listener.accept() {
                hits_srv.fetch_add(1, Ordering::Relaxed);
                let mut buf = [0u8; 4096];
                let _ = s.read(&mut buf);
                let body = text_reply("draft output");
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = s.write_all(resp.as_bytes());
            }
        });
        let cancel = Arc::new(AtomicBool::new(true));
        let cfg = Config {
            base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
            stream: false,
            context_window: 32768,
            loop_cfg: LoopConfig {
                mode: LoopMode::Deep,
                max_passes: 3,
                verify_cmd: String::new(),
            },
            ..Config::default()
        };
        let msgs = crate::agent::initial_messages("t.json", "plan".into());
        run_agent_with_loop(
            &cfg,
            msgs,
            &|_| {},
            AgentHooks {
                cancel: Some(cancel),
                ..AgentHooks::default()
            },
        )
        .unwrap();
        assert_eq!(hits.load(Ordering::Relaxed), 0);
        drop(srv);
    }

    #[test]
    fn race_loop_preserves_dirty_base_and_surfaces_apply_failure() {
        let dir = std::env::temp_dir().join(format!("folk-race-dirty-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Command::new("git").arg("-C").arg(&dir).args(["init", "-b", "main"]).output().unwrap();
        fs::write(dir.join("base.txt"), "v1\n").unwrap();
        Command::new("git").arg("-C").arg(&dir).args(["add", "base.txt"]).output().unwrap();
        Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@l", "-c", "commit.gpgsign=false", "commit", "-m", "init"])
            .output()
            .unwrap();
        // Dirty tracked file + untracked file before race.
        fs::write(dir.join("base.txt"), "dirty-v2\n").unwrap();
        fs::write(dir.join("note.txt"), "keep-me\n").unwrap();

        let (url, count, srv) = spawn_mock_replies(vec![
            text_reply("cand 0 ok"),
            text_reply("cand 1 ok"),
            text_reply("WINNER: 0 — cleaner patch"),
        ]);
        let cfg = Config {
            base_url: url,
            workdir: dir.clone(),
            session_dir: Some(dir.clone()),
            stream: false,
            context_window: 32768,
            loop_cfg: LoopConfig {
                mode: LoopMode::Race,
                max_passes: 2,
                verify_cmd: String::new(),
            },
            ..Config::default()
        };
        let msgs = crate::agent::initial_messages("t.json", "check state".into());
        let events = std::sync::Mutex::new(Vec::<&'static str>::new());
        let saw_cand_progress = std::sync::Mutex::new(false);
        run_agent_with_loop(
            &cfg,
            msgs,
            &|ev| match ev {
                AgentEvent::SubagentProgress { role, .. } => {
                    if role == "candidate #0" || role == "candidate #1" {
                        *saw_cand_progress.lock().unwrap() = true;
                    }
                }
                AgentEvent::Turn { .. } => events.lock().unwrap().push("turn"),
                AgentEvent::Final { .. } => events.lock().unwrap().push("final"),
                _ => {}
            },
            AgentHooks::default(),
        )
        .unwrap();
        srv.join().unwrap();
        assert_eq!(count.load(Ordering::Relaxed), 3);
        assert!(*saw_cand_progress.lock().unwrap());
        let evs = events.lock().unwrap().clone();
        let turn_pos = evs.iter().position(|e| *e == "turn").expect("Turn emitted");
        let final_pos = evs.iter().position(|e| *e == "final").expect("Final emitted");
        assert!(turn_pos < final_pos, "Turn must precede Final");
        let tx = fs::read_to_string(dir.join("transcript.json")).unwrap();
        let last_msg = crate::json::parse(tx.lines().last().unwrap()).unwrap();
        let rc = last_msg.get_str("reasoning_content").unwrap_or("");
        assert!(rc.contains("selected #0"), "expected selected #0 in {rc}");
        assert!(rc.contains("cleaner patch"), "expected rationale in {rc}");
        assert_eq!(fs::read_to_string(dir.join("base.txt")).unwrap(), "dirty-v2\n");
        assert_eq!(fs::read_to_string(dir.join("note.txt")).unwrap(), "keep-me\n");
        let _ = fs::remove_dir_all(&dir);
    }
}
