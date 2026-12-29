// Git status, session worktree/race-candidate scanning, list widget execution, and terminal helpers.
#![allow(dead_code)]
use folk::json::{self, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Debug)]
pub(crate) struct ChangedFile {
    pub(crate) rel: String,
    pub(crate) status: String,
    pub(crate) added: usize,
    pub(crate) removed: usize,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct GitStatusSnapshot {
    pub(crate) workdir: PathBuf,
    pub(crate) branch: String,
    pub(crate) changed: Vec<ChangedFile>,
}

#[derive(Clone, Debug)]
pub(crate) struct WorktreeItem {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
    pub(crate) changed_files: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct RaceCandidateItem {
    pub(crate) idx: usize,
    pub(crate) winner: bool,
    pub(crate) check_code: Option<i32>,
    pub(crate) summary: String,
    pub(crate) patch_path: Option<PathBuf>,
}

pub(crate) fn scan_session_worktrees(session_dir: &Path) -> Vec<WorktreeItem> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(session_dir) else {
        return out;
    };
    for e in rd.flatten() {
        let p = e.path();
        if !p.is_dir() {
            continue;
        }
        let name = e.file_name().to_string_lossy().to_string();
        if !name.starts_with("wt-") {
            continue;
        }
        let count = Command::new("git")
            .arg("-C")
            .arg(&p)
            .args(["status", "--porcelain=v1"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .count()
            })
            .unwrap_or(0);
        out.push(WorktreeItem {
            name,
            path: p,
            changed_files: count,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

pub(crate) fn scan_race_candidates(session_dir: &Path) -> Vec<RaceCandidateItem> {
    let cand_dir = session_dir.join("race-candidates");
    let Ok(raw) = fs::read_to_string(cand_dir.join("candidates.json")) else {
        return Vec::new();
    };
    let Ok(Value::Arr(arr)) = json::parse(&raw) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in arr {
        let idx = item.get_num("idx").unwrap_or(0.0) as usize;
        let winner = matches!(item.get("winner"), Some(Value::Bool(true)));
        let check_code = item.get_num("check_code").map(|n| n as i32);
        let summary = item.get_str("summary").unwrap_or("").to_string();
        let patch_path = item
            .get_str("patch_file")
            .map(|pf| cand_dir.join(pf))
            .filter(|p| p.is_file());
        out.push(RaceCandidateItem {
            idx,
            winner,
            check_code,
            summary,
            patch_path,
        });
    }
    out.sort_by_key(|c| c.idx);
    out
}

pub(crate) fn read_worktree_diff(wt_path: &Path) -> String {
    let _ = Command::new("git")
        .arg("-C")
        .arg(wt_path)
        .args(["add", "-N", "."])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    Command::new("git")
        .arg("-C")
        .arg(wt_path)
        .args(["diff", "HEAD"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default()
}

pub(super) fn apply_git_patch_file(workdir: &Path, patch: &Path) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(workdir)
        .args(["apply", "--3way"])
        .arg(patch)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub(super) fn remove_git_worktree(workdir: &Path, wt_path: &Path) {
    let _ = Command::new("git")
        .arg("-C")
        .arg(workdir)
        .args(["worktree", "remove", "--force"])
        .arg(wt_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = Command::new("git")
        .arg("-C")
        .arg(workdir)
        .args(["worktree", "prune"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Fetch branch name, porcelain status, and diffstat off the UI thread.
pub(crate) fn fetch_git_status(workdir: &Path) -> GitStatusSnapshot {
    let run = |args: &[&str]| -> Option<String> {
        let out = Command::new("git")
            .arg("-C")
            .arg(workdir)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).to_string())
    };
    let branch = run(&["rev-parse", "--abbrev-ref", "HEAD"])
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_default();
    if branch.is_empty() {
        return GitStatusSnapshot {
            workdir: workdir.to_path_buf(),
            branch: String::new(),
            changed: Vec::new(),
        };
    }
    let mut stats: HashMap<String, (usize, usize)> = HashMap::new();
    for args in [
        &["diff", "--numstat"][..],
        &["diff", "--cached", "--numstat"][..],
    ] {
        if let Some(numstat) = run(args) {
            for line in numstat.lines() {
                let mut parts = line.split('\t');
                let a = parts.next().and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
                let r = parts.next().and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
                if let Some(path) = parts.next() {
                    let e = stats.entry(path.trim().to_string()).or_insert((0, 0));
                    e.0 += a;
                    e.1 += r;
                }
            }
        }
    }
    let mut changed = Vec::new();
    if let Some(porcelain) = run(&["status", "--porcelain=v1"]) {
        for line in porcelain.lines().take(200) {
            let (Some(code), Some(raw_path)) = (line.get(..2), line.get(3..).map(str::trim)) else {
                continue;
            };
            let rel = raw_path
                .rsplit_once(" -> ")
                .map(|(_, dst)| dst)
                .unwrap_or(raw_path)
                .trim_matches('"')
                .to_string();
            let badge = if code == "??" {
                "?"
            } else if code.contains('D') {
                "D"
            } else if code.contains('A') {
                "A"
            } else if code.contains('R') {
                "R"
            } else {
                "M"
            };
            let (added, removed) = stats.get(&rel).copied().unwrap_or((0, 0));
            changed.push(ChangedFile {
                rel,
                status: badge.to_string(),
                added,
                removed,
            });
        }
    }
    GitStatusSnapshot {
        workdir: workdir.to_path_buf(),
        branch,
        changed,
    }
}

/// Run a `list` widget command bounded by 2s timeout, capturing both stdout and stderr.
pub(crate) fn run_list_command(workdir: &Path, spec: &str) -> (bool, String) {
    match Command::new("timeout")
        .args(["--kill-after=1s", "2s", "sh", "-c", spec])
        .current_dir(workdir)
        .stdin(Stdio::null())
        .output()
    {
        Ok(o) => {
            let code = o.status.code().unwrap_or(-1);
            let stdout = String::from_utf8_lossy(&o.stdout).to_string();
            let stderr = String::from_utf8_lossy(&o.stderr).to_string();
            if code == 124 || code == 137 {
                (false, "timed out after 2s (command killed)".to_string())
            } else if code != 0 {
                let mut msg = String::new();
                if !stdout.trim().is_empty() {
                    msg.push_str(stdout.trim_end());
                    msg.push('\n');
                }
                if !stderr.trim().is_empty() {
                    msg.push_str(stderr.trim_end());
                } else {
                    msg.push_str(&format!("exit code {code}"));
                }
                (false, msg)
            } else if stdout.trim().is_empty() && !stderr.trim().is_empty() {
                (false, stderr.trim_end().to_string())
            } else {
                (true, stdout)
            }
        }
        Err(e) => (false, format!("error: {e}")),
    }
}

pub(crate) fn spawn_terminal_in(dir: &Path) -> Result<(), String> {
    let mut candidates: Vec<String> = Vec::new();
    if let Ok(env_term) = std::env::var("TERMINAL") {
        let t = env_term.trim().to_string();
        if !t.is_empty() {
            candidates.push(t);
        }
    }
    for bin in [
        "kitty",
        "ghostty",
        "foot",
        "alacritty",
        "wezterm",
        "konsole",
        "gnome-terminal",
        "xfce4-terminal",
        "xterm",
    ] {
        candidates.push(bin.to_string());
    }
    for bin in candidates {
        if Command::new(&bin)
            .current_dir(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok()
        {
            return Ok(());
        }
    }
    Err("No terminal emulator found (set $TERMINAL)".to_string())
}
