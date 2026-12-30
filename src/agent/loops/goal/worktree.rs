//! Isolated git worktree management for `/goal` (`<session_dir>/wt-goal`).
//! Snapshots the user's pre-existing dirty files into the worktree's detached HEAD
//! so `git diff HEAD` inside `wt-goal` captures exclusively the goal's own changes.
use super::super::git::is_git_repo;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const GOAL_WORKTREE_NAME: &str = "wt-goal";

#[derive(Clone, Debug)]
pub struct GoalWorktree {
    /// Path to `<session_dir>/wt-goal` (or `workdir` if non-git fallback).
    pub worktree_root: PathBuf,
    /// Effective working directory inside the worktree (preserves repo subdirectory).
    pub workdir: PathBuf,
    /// True when running in a real isolated git worktree.
    pub isolated: bool,
}

fn git_stdout(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).to_string())
}

/// Prepare or reuse `<session_dir>/wt-goal` for an isolated goal run.
/// Falls back to the active workspace when `workdir` is not inside a git repo.
pub fn prepare_goal_worktree(workdir: &Path, session_dir: Option<&Path>) -> Result<GoalWorktree, String> {
    let wd_canon = fs::canonicalize(workdir).unwrap_or_else(|_| workdir.to_path_buf());
    if !is_git_repo(&wd_canon) {
        return Ok(GoalWorktree {
            worktree_root: wd_canon.clone(),
            workdir: wd_canon,
            isolated: false,
        });
    }
    let Some(sd) = session_dir else {
        return Ok(GoalWorktree {
            worktree_root: wd_canon.clone(),
            workdir: wd_canon,
            isolated: false,
        });
    };

    let repo_root = git_stdout(&wd_canon, &["rev-parse", "--show-toplevel"])
        .map(|s| PathBuf::from(s.trim()))
        .unwrap_or_else(|| wd_canon.clone());
    let repo_root_canon = fs::canonicalize(&repo_root).unwrap_or(repo_root);
    let rel_subdir = wd_canon
        .strip_prefix(&repo_root_canon)
        .ok()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf);

    let wt_path = sd.join(GOAL_WORKTREE_NAME);
    // Reuse existing valid worktree on `/goal resume`.
    if wt_path.is_dir() && is_git_repo(&wt_path) {
        let effective = match &rel_subdir {
            Some(sub) => wt_path.join(sub),
            None => wt_path.clone(),
        };
        return Ok(GoalWorktree {
            worktree_root: wt_path,
            workdir: effective,
            isolated: true,
        });
    }

    if wt_path.exists() {
        let _ = fs::remove_dir_all(&wt_path);
    }
    fs::create_dir_all(sd).map_err(|e| format!("cannot create session dir: {e}"))?;

    // Snapshot dirty tracked diff + untracked files before branching worktree.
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

    let added = Command::new("git")
        .arg("-C")
        .arg(&repo_root_canon)
        .args(["worktree", "add", "--detach"])
        .arg(&wt_path)
        .arg("HEAD")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("git worktree failed: {e}"))?;
    if !added.status.success() {
        let err = String::from_utf8_lossy(&added.stderr).trim().to_string();
        return Err(format!("git worktree add failed: {err}"));
    }

    let has_dirty_base = !base_tracked_diff.is_empty() || !base_untracked.is_empty();
    if has_dirty_base {
        if !base_tracked_diff.is_empty() {
            let tmp_patch = wt_path.join(".folk-goal-base.patch");
            if fs::write(&tmp_patch, &base_tracked_diff).is_ok() {
                let _ = Command::new("git")
                    .arg("-C")
                    .arg(&wt_path)
                    .args(["apply", "--allow-empty"])
                    .arg(&tmp_patch)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
                let _ = fs::remove_file(&tmp_patch);
            }
        }
        for rel in &base_untracked {
            let src = repo_root_canon.join(rel);
            let dst = wt_path.join(rel);
            if src.is_file() {
                if let Some(parent) = dst.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                let _ = fs::copy(&src, &dst);
            }
        }
        let _ = Command::new("git")
            .arg("-C")
            .arg(&wt_path)
            .args(["add", "-A"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = Command::new("git")
            .arg("-C")
            .arg(&wt_path)
            .args([
                "-c",
                "user.name=folk",
                "-c",
                "user.email=folk@localhost",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--no-gpg-sign",
                "--allow-empty",
                "-m",
                "folk goal base snapshot",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    let effective = match &rel_subdir {
        Some(sub) => wt_path.join(sub),
        None => wt_path.clone(),
    };
    Ok(GoalWorktree {
        worktree_root: wt_path,
        workdir: effective,
        isolated: true,
    })
}

/// Short `git status --short` + `git diff --stat HEAD` inside the goal worktree.
pub fn worktree_change_summary(wt_root: &Path) -> (String, usize) {
    let status = git_stdout(wt_root, &["status", "--porcelain=v1"]).unwrap_or_default();
    let count = status.lines().filter(|l| !l.trim().is_empty()).count();
    let stat = git_stdout(wt_root, &["diff", "--stat", "HEAD"]).unwrap_or_default();
    let mut combined = String::new();
    if !status.trim().is_empty() {
        combined.push_str(status.trim());
    }
    if !stat.trim().is_empty() {
        if !combined.is_empty() {
            combined.push_str("\n\n");
        }
        combined.push_str(stat.trim());
    }
    (combined, count)
}

/// Produce a complete patch (including newly created files) relative to the worktree's base HEAD.
pub fn read_goal_worktree_patch(wt_root: &Path) -> Vec<u8> {
    let _ = Command::new("git")
        .arg("-C")
        .arg(wt_root)
        .args(["add", "-N", "."])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    Command::new("git")
        .arg("-C")
        .arg(wt_root)
        .args(["diff", "--binary", "HEAD"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| o.stdout)
        .unwrap_or_default()
}

/// Apply `wt-goal` changes cleanly onto the user's repository (saving a snapshot checkpoint first),
/// then remove the temporary worktree.
pub fn apply_goal_worktree(
    workdir: &Path,
    session_dir: &Path,
    wt_root: &Path,
) -> Result<String, String> {
    if !wt_root.is_dir() {
        return Err("Goal worktree does not exist (already applied or discarded).".to_string());
    }
    let repo_root = git_stdout(workdir, &["rev-parse", "--show-toplevel"])
        .map(|s| PathBuf::from(s.trim()))
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| workdir.to_path_buf());
    let patch = read_goal_worktree_patch(wt_root);
    if patch.is_empty() {
        remove_goal_worktree(&repo_root, wt_root);
        cleanup_goal_pass_dirs(session_dir);
        return Ok("Goal worktree had no file changes to apply.".to_string());
    }
    let _ = crate::snapshots::checkpoint(&repo_root, session_dir, "before apply goal worktree");
    let patch_tmp = session_dir.join("goal-apply.patch");
    fs::write(&patch_tmp, &patch).map_err(|e| format!("cannot write patch: {e}"))?;
    // Try direct working-tree `git apply` first (works seamlessly on top of pre-existing
    // unstaged dirty files that were snapshotted into wt-goal's base commit); fall back to
    // `--3way` if the user made concurrent edits while the goal was running.
    let direct = Command::new("git")
        .arg("-C")
        .arg(&repo_root)
        .arg("apply")
        .arg(&patch_tmp)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("git apply failed: {e}"))?;
    let out = if direct.status.success() {
        direct
    } else {
        Command::new("git")
            .arg("-C")
            .arg(&repo_root)
            .args(["apply", "--3way"])
            .arg(&patch_tmp)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("git apply failed: {e}"))?
    };
    let _ = fs::remove_file(&patch_tmp);
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(format!("git apply failed: {err}"));
    }
    remove_goal_worktree(&repo_root, wt_root);
    cleanup_goal_pass_dirs(session_dir);
    Ok("Applied goal worktree to workspace (checkpoint saved).".to_string())
}

/// Remove leftover `goal-pass-*` scratch directories inside a session folder.
pub fn cleanup_goal_pass_dirs(session_dir: &Path) {
    let Ok(rd) = fs::read_dir(session_dir) else {
        return;
    };
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with("goal-pass-") && entry.path().is_dir() {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

pub fn remove_goal_worktree(repo_root: &Path, wt_root: &Path) {
    let _ = Command::new("git")
        .arg("-C")
        .arg(repo_root)
        .args(["worktree", "remove", "--force"])
        .arg(wt_root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = Command::new("git")
        .arg("-C")
        .arg(repo_root)
        .args(["worktree", "prune"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if wt_root.exists() {
        let _ = fs::remove_dir_all(wt_root);
    }
}
