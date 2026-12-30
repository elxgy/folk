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
        let changed_files = if name == folk::agent::GOAL_WORKTREE_NAME {
            folk::agent::worktree_changed_files(&p)
                .map(|files| files.len())
                .unwrap_or(0)
        } else {
            let mut cmd = Command::new("git");
            cmd.env("GIT_OPTIONAL_LOCKS", "0")
                .arg("-C")
                .arg(&p)
                .args(["status", "--porcelain=v1"]);
            folk::agent::bounded_output_truncated(
                &mut cmd,
                std::time::Duration::from_secs(3),
                512 * 1024,
            )
            .ok()
            .filter(|(o, _)| o.status.success())
            .map(|(o, _)| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .count()
            })
            .unwrap_or(0)
        };
        out.push(WorktreeItem {
            name,
            path: p,
            changed_files,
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

pub(crate) fn read_worktree_diff(wt_path: &Path) -> Result<String, String> {
    if wt_path.file_name().and_then(|name| name.to_str())
        == Some(folk::agent::GOAL_WORKTREE_NAME)
    {
        return folk::agent::try_read_goal_worktree_patch(wt_path)
            .map(|patch| String::from_utf8_lossy(&patch).into_owned());
    }
    let mut cmd = Command::new("git");
    cmd.env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-C")
        .arg(wt_path)
        .args(["diff", "HEAD"]);
    let (out, truncated) = folk::agent::bounded_output_truncated(
        &mut cmd,
        std::time::Duration::from_secs(10),
        2 * 1024 * 1024,
    )
    .map_err(|e| format!("cannot read worktree diff: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "cannot read worktree diff: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    if truncated {
        text.push_str("\n... [diff truncated at 2 MiB]\n");
    }
    Ok(text)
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
    let run = |args: &[&str]| -> Option<Vec<u8>> {
        let mut cmd = Command::new("git");
        cmd.env("GIT_OPTIONAL_LOCKS", "0")
            .arg("-C")
            .arg(workdir)
            .args(args);
        let (out, _) = folk::agent::bounded_output_truncated(
            &mut cmd,
            std::time::Duration::from_secs(5),
            2 * 1024 * 1024,
        )
        .ok()?;
        out.status.success().then_some(out.stdout)
    };
    let branch = run(&["symbolic-ref", "--quiet", "--short", "HEAD"])
        .or_else(|| run(&["rev-parse", "--abbrev-ref", "HEAD"]))
        .map(|bytes| String::from_utf8_lossy(&bytes).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_default();
    if branch.is_empty() {
        return GitStatusSnapshot {
            workdir: workdir.to_path_buf(),
            branch: String::new(),
            changed: Vec::new(),
        };
    }
    let prefix = run(&["rev-parse", "--show-prefix"]).unwrap_or_default();
    let prefix = prefix.strip_suffix(b"\n").unwrap_or(&prefix);
    let workspace_path = |path: &[u8]| {
        let path = path.strip_prefix(prefix)?;
        if path.is_empty() {
            return None;
        }
        std::str::from_utf8(path).ok().map(str::to_owned)
    };
    let mut stats: HashMap<String, (usize, usize)> = HashMap::new();
    // Changes actions operate on one path, so each side of a rename needs its own row.
    for args in [
        &["diff", "--no-renames", "--no-relative", "--numstat", "-z", "--", "."][..],
        &["diff", "--cached", "--no-renames", "--no-relative", "--numstat", "-z", "--", "."][..],
    ] {
        if let Some(numstat) = run(args) {
            for record in numstat.split(|&byte| byte == 0) {
                let mut parts = record.splitn(3, |&byte| byte == b'\t');
                let count = |field: Option<&[u8]>| {
                    field
                        .and_then(|bytes| std::str::from_utf8(bytes).ok()?.parse::<usize>().ok())
                        .unwrap_or(0)
                };
                let a = count(parts.next());
                let r = count(parts.next());
                if let Some(path) = parts.next().and_then(workspace_path) {
                    let e = stats.entry(path).or_insert((0, 0));
                    e.0 += a;
                    e.1 += r;
                }
            }
        }
    }
    let mut changed = Vec::new();
    if let Some(porcelain) = run(&[
        "status",
        "--porcelain=v1",
        "--no-renames",
        "-z",
        "--untracked-files=all",
        "--",
        ".",
    ]) {
        for record in porcelain.split(|&byte| byte == 0) {
            if changed.len() >= 200 {
                break;
            }
            let (Some(code), Some(raw_path)) = (record.get(..2), record.get(3..)) else {
                continue;
            };
            let Some(rel) = workspace_path(raw_path) else { continue };
            let badge = if code == b"??" {
                "?"
            } else if code.contains(&b'D') {
                "D"
            } else if code.contains(&b'A') {
                "A"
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_status_resolves_exact_names_inside_a_project_subdirectory() {
        let root = std::env::temp_dir().join(format!("folk-git-status-{}", std::process::id()));
        let project = root.join("project");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&project).unwrap();
        let git = |args: &[&str]| {
            let output = Command::new("git")
                .current_dir(&root)
                .args(args)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        };
        git(&["init", "-q"]);
        git(&["config", "diff.relative", "true"]);
        let literal = " space -> 名字\t\".txt ";
        fs::write(project.join(literal), "old\n").unwrap();
        fs::write(project.join("before.txt"), "rename me\n").unwrap();
        fs::write(project.join("moving.txt"), "moving out of the project\n").unwrap();
        fs::write(root.join("outside.txt"), "no\n").unwrap();
        git(&["add", "."]);
        let unborn = fetch_git_status(&project);
        assert_eq!(unborn.changed.len(), 3);
        assert!(!unborn.branch.is_empty());
        git(&[
            "-c",
            "user.name=Folk Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
            "commit",
            "-qm",
            "Initial",
        ]);

        fs::write(project.join(literal), "new\nsecond line\n").unwrap();
        git(&["mv", "project/before.txt", "project/renamed.txt"]);
        git(&["mv", "project/moving.txt", "moved-outside.txt"]);
        fs::write(root.join("outside.txt"), "outside edit\n").unwrap();
        fs::create_dir(project.join("untracked")).unwrap();
        fs::write(project.join("untracked/file.txt"), "new\n").unwrap();
        let changed = fetch_git_status(&project).changed;
        assert_eq!(changed.len(), 5);
        assert!(changed.iter().any(|file| {
            file.rel == literal && file.added == 2 && file.removed == 1
        }));
        assert!(changed.iter().any(|file| file.rel == "before.txt" && file.status == "D"));
        assert!(changed.iter().any(|file| file.rel == "renamed.txt" && file.status == "A"));
        assert!(changed.iter().any(|file| {
            file.rel == "moving.txt" && file.status == "D" && file.removed == 1
        }));
        assert!(changed.iter().any(|file| file.rel == "untracked/file.txt" && file.status == "?"));
        fs::remove_dir_all(root).unwrap();
    }
}

/// Run a `list` widget command bounded by 2s timeout, capturing both stdout and stderr.
pub(crate) fn run_list_command(workdir: &Path, spec: &str) -> (bool, String) {
    let mut cmd = match folk::agent::widget_shell() {
        Ok(cmd) => cmd,
        Err(err) => return (false, err),
    };
    match folk::agent::bounded_output(
        cmd.args(["-c", spec]).current_dir(workdir),
        std::time::Duration::from_secs(2),
        64 * 1024,
    )
    {
        Ok(o) => {
            let code = o.status.code().unwrap_or(-1);
            let stdout = String::from_utf8_lossy(&o.stdout).to_string();
            let stderr = String::from_utf8_lossy(&o.stderr).to_string();
            if code != 0 {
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
