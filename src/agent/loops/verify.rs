use super::critic::{
    clone_hooks_without_steer, emit_loop, load_latest_messages, run_pass_with_stats_opts,
};
use super::race::parse_exit_code;
use super::LoopMode;
use crate::agent::bash::run_bash_streaming;
use crate::agent::{AgentEvent, Config};
use crate::json::{self, Value};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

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
        Some(
            "md" | "txt"
                | "rst"
                | "png"
                | "jpg"
                | "jpeg"
                | "webp"
                | "svg"
                | "gif"
                | "pdf"
                | "ico"
        )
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
    detect_verify_specs(workdir, changed_files)
        .into_iter()
        .next()
}

pub fn detect_verify_cmd(workdir: &Path) -> Option<String> {
    detect_verify_spec(workdir, &[]).map(|s| s.cmd)
}

pub fn detect_project_check_label(workdir: &Path) -> Option<String> {
    format_check_labels(&detect_verify_specs(workdir, &[]))
}

fn interpret_verify_override(
    raw: &str,
    workdir: &Path,
    changed: &[String],
) -> Option<Vec<VerifySpec>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else if matches!(
        trimmed.to_ascii_lowercase().as_str(),
        "off" | "none" | "false"
    ) {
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

pub(super) fn is_custom_verify_override(raw: &str) -> bool {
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
        } else if matches!(
            trimmed.to_ascii_lowercase().as_str(),
            "off" | "none" | "false"
        ) {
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

pub(super) fn resolve_verify_specs(cfg: &Config, changed: &[String]) -> Vec<VerifySpec> {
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

fn dir_has_python_tests(dir: &Path) -> bool {
    if dir.join("tests").is_dir() || dir.join("pytest.ini").is_file() {
        return true;
    }
    if let Ok(raw) = fs::read_to_string(dir.join("pyproject.toml")) {
        if raw.contains("[tool.pytest") {
            return true;
        }
    }
    if let Ok(rd) = fs::read_dir(dir) {
        for entry in rd.flatten().take(64) {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.ends_with("_test.py") || (name.starts_with("test_") && name.ends_with(".py")) {
                return true;
            }
        }
    }
    false
}

fn dir_has_go_tests(dir: &Path) -> bool {
    if let Ok(rd) = fs::read_dir(dir) {
        for entry in rd.flatten().take(64) {
            if entry.file_name().to_string_lossy().ends_with("_test.go") {
                return true;
            }
        }
    }
    false
}

fn detect_test_spec_in_dir(dir: &Path, workdir: &Path, lang: Lang) -> Option<VerifySpec> {
    match lang {
        Lang::Rust if dir.join("Cargo.toml").is_file() => {
            let offline = std::env::var("CARGO_NET_OFFLINE")
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                .unwrap_or(false);
            Some(VerifySpec {
                cmd: if offline {
                    "cargo test --offline".to_string()
                } else {
                    "cargo test".to_string()
                },
                label: "cargo test".to_string(),
                cwd: dir.to_path_buf(),
            })
        }
        Lang::JsTs if dir.join("package.json").is_file() => {
            let raw = fs::read_to_string(dir.join("package.json")).ok()?;
            let val = json::parse(&raw).ok()?;
            let Value::Obj(scripts) = val.get("scripts")? else {
                return None;
            };
            let (_, Value::Str(body)) = scripts.iter().find(|(k, _)| k == "test")? else {
                return None;
            };
            let b = body.trim();
            if b.is_empty() || b.contains("no test specified") {
                return None;
            }
            let (pm, pm_short) = if dir.join("bun.lock").is_file()
                || dir.join("bun.lockb").is_file()
                || workdir.join("bun.lock").is_file()
                || workdir.join("bun.lockb").is_file()
            {
                ("bun run", "bun")
            } else if dir.join("pnpm-lock.yaml").is_file()
                || workdir.join("pnpm-lock.yaml").is_file()
            {
                ("pnpm", "pnpm")
            } else if dir.join("yarn.lock").is_file() || workdir.join("yarn.lock").is_file() {
                ("yarn", "yarn")
            } else {
                ("npm", "npm")
            };
            Some(VerifySpec {
                cmd: format!("{pm} test"),
                label: format!("{pm_short} test"),
                cwd: dir.to_path_buf(),
            })
        }
        Lang::Python if dir_has_python_tests(dir) => {
            let cmd = if dir.join(".venv/bin/pytest").is_file() {
                Some(".venv/bin/pytest -q")
            } else if command_exists("pytest") {
                Some("pytest -q")
            } else {
                None
            }?;
            Some(VerifySpec {
                cmd: cmd.to_string(),
                label: "pytest".to_string(),
                cwd: dir.to_path_buf(),
            })
        }
        Lang::Go if dir.join("go.mod").is_file() && dir_has_go_tests(dir) => Some(VerifySpec {
            cmd: "go test ./...".to_string(),
            label: "go test".to_string(),
            cwd: dir.to_path_buf(),
        }),
        _ => None,
    }
}

/// Resolve mechanical verification specs for autonomous `/goal` runs when no explicit
/// `--check` command was supplied: honors `verify_cmd` overrides (`off`, custom, `folk.json`),
/// and otherwise upgrades touched languages to real test runners (`cargo test`, `pytest`,
/// `npm/pnpm/bun test`, `go test`) when present, falling back to static checks.
pub(super) fn resolve_goal_verify_specs(cfg: &Config, changed: &[String]) -> Vec<VerifySpec> {
    if let Some(res) = interpret_verify_override(&cfg.loop_cfg.verify_cmd, &cfg.workdir, changed) {
        if !cfg.loop_cfg.verify_cmd.trim().eq_ignore_ascii_case("auto") {
            return res;
        }
    } else if let Some(pf) = crate::agent::load_project_config(&cfg.workdir) {
        if let Some(ref vc) = pf.verify_cmd {
            if let Some(res) = interpret_verify_override(vc, &cfg.workdir, changed) {
                if !vc.trim().eq_ignore_ascii_case("auto") {
                    return res;
                }
            }
        }
    }

    let mut specs: Vec<VerifySpec> = Vec::new();
    let mut seen: HashSet<(PathBuf, String)> = HashSet::new();
    let mut push_unique = |spec: VerifySpec| {
        let key = (spec.cwd.clone(), spec.cmd.clone());
        if seen.insert(key) {
            specs.push(spec);
        }
    };

    let mut fallback_files: Vec<String> = Vec::new();
    for rel in changed {
        let Some(lang) = lang_for_path(rel) else {
            continue;
        };
        let full = cfg.workdir.join(rel);
        let start_dir = full
            .parent()
            .filter(|p| p.starts_with(&cfg.workdir))
            .unwrap_or(&cfg.workdir);
        let mut cur = Some(start_dir.to_path_buf());
        let mut found_test = false;
        while let Some(d) = cur {
            if !d.starts_with(&cfg.workdir) {
                break;
            }
            if let Some(tspec) = detect_test_spec_in_dir(&d, &cfg.workdir, lang) {
                push_unique(tspec);
                found_test = true;
                break;
            }
            if d == cfg.workdir {
                break;
            }
            cur = d.parent().map(Path::to_path_buf);
        }
        if !found_test {
            fallback_files.push(rel.clone());
        }
    }

    if !fallback_files.is_empty() {
        for s in detect_verify_specs(&cfg.workdir, &fallback_files) {
            push_unique(s);
        }
    }
    drop(push_unique);
    if specs.is_empty() && !changed.is_empty() {
        for s in detect_verify_specs(&cfg.workdir, changed) {
            let key = (s.cwd.clone(), s.cmd.clone());
            if seen.insert(key) {
                specs.push(s);
            }
        }
    }
    specs
}

#[cfg(test)]
pub(super) fn resolve_verify_spec(cfg: &Config, changed: &[String]) -> Option<VerifySpec> {
    resolve_verify_specs(cfg, changed).into_iter().next()
}

pub(super) fn run_verify_step(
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
