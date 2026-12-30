//! Isolated git worktree management for `/goal` (`<session_dir>/wt-goal`).
//! Snapshots the user's pre-existing dirty files into the worktree's detached HEAD
//! and anchors base/candidate trees under private `refs/folk/goal/...` refs so
//! `git diff` captures all goal changes (committed, staged, unstaged, binary).
use super::super::git::is_git_repo;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

pub const GOAL_WORKTREE_NAME: &str = "wt-goal";
const GOAL_BASE_FILE: &str = "wt-goal.base";
const GIT_META_CAP: usize = 2 * 1024 * 1024;
const GIT_PATCH_CAP: usize = 32 * 1024 * 1024;
static WORKTREE_SEQ: AtomicU64 = AtomicU64::new(1);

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
    let mut cmd = Command::new("git");
    cmd.env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-C")
        .arg(dir)
        .args(args);
    let out = crate::agent::bounded_output(&mut cmd, Duration::from_secs(10), GIT_META_CAP).ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).to_string())
}

fn git_output_capped(dir: &Path, args: &[&str], cap: usize) -> Result<Vec<u8>, String> {
    let mut cmd = Command::new("git");
    cmd.env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-C")
        .arg(dir)
        .args(args);
    let out = crate::agent::bounded_output(&mut cmd, Duration::from_secs(20), cap)
        .map_err(|e| format!("git {} failed: {e}", args.join(" ")))?;
    if !out.status.success() {
        return Err(format!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(out.stdout)
}

fn git_output(dir: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    git_output_capped(dir, args, GIT_META_CAP)
}

fn goal_ref_tag(wt_root: &Path) -> String {
    let seed = wt_root
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("goal");
    let clean: String = seed
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        .take(36)
        .collect();
    let hash = crate::agent::transcript::fnv1a64(wt_root.to_string_lossy().as_bytes());
    if clean.is_empty() {
        format!("{hash:016x}")
    } else {
        format!("{clean}-{hash:08x}")
    }
}

fn update_goal_ref(repo_or_wt: &Path, wt_root: &Path, kind: &str, oid: &str) {
    let refname = format!("refs/folk/goal/{}/{kind}", goal_ref_tag(wt_root));
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(repo_or_wt)
        .args(["update-ref", &refname, oid.trim()]);
    let _ = crate::agent::bounded_output(&mut cmd, Duration::from_secs(5), 64 * 1024);
}

fn delete_goal_refs(repo_root: &Path, wt_root: &Path) {
    let tag = goal_ref_tag(wt_root);
    for kind in ["base", "candidate"] {
        let refname = format!("refs/folk/goal/{tag}/{kind}");
        let mut cmd = Command::new("git");
        cmd.arg("-C")
            .arg(repo_root)
            .args(["update-ref", "-d", &refname]);
        let _ = crate::agent::bounded_output(&mut cmd, Duration::from_secs(5), 64 * 1024);
    }
}

fn worktree_base_path(wt_root: &Path) -> Option<PathBuf> {
    wt_root.parent().map(|parent| parent.join(GOAL_BASE_FILE))
}

fn git_path(dir: &Path, arg: &str) -> Option<PathBuf> {
    let path = PathBuf::from(git_stdout(dir, &["rev-parse", arg])?.trim());
    let path = if path.is_absolute() {
        path
    } else {
        dir.join(path)
    };
    fs::canonicalize(path).ok()
}

fn is_linked_worktree(repo_root: &Path, wt_root: &Path) -> bool {
    let Some(repo_common) = git_path(repo_root, "--git-common-dir") else {
        return false;
    };
    let Some(wt_common) = git_path(wt_root, "--git-common-dir") else {
        return false;
    };
    let Some(wt_git_dir) = git_path(wt_root, "--git-dir") else {
        return false;
    };
    repo_common == wt_common && wt_git_dir != wt_common
}

fn write_worktree_base(wt_root: &Path, base: &str) -> Result<(), String> {
    let path = worktree_base_path(wt_root)
        .ok_or_else(|| "goal worktree has no session directory".to_string())?;
    let tmp = path.with_extension(format!("base.tmp.{}", std::process::id()));
    fs::write(&tmp, format!("{}\n", base.trim()))
        .map_err(|e| format!("cannot save goal worktree base: {e}"))?;
    fs::rename(&tmp, &path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("cannot save goal worktree base: {e}")
    })
}

fn read_worktree_base(wt_root: &Path) -> Result<String, String> {
    let path = worktree_base_path(wt_root)
        .ok_or_else(|| "goal worktree has no session directory".to_string())?;
    if !path.exists() {
        let base = infer_legacy_worktree_base(wt_root)?;
        write_worktree_base(wt_root, &base)?;
        return Ok(base);
    }
    let base = fs::read_to_string(&path)
        .map_err(|e| format!("cannot read goal worktree base {}: {e}", path.display()))?;
    let base = base.trim();
    if base.len() < 40 || !base.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("goal worktree base is invalid; worktree preserved for recovery".to_string());
    }
    Ok(base.to_string())
}

fn infer_legacy_worktree_base(wt_root: &Path) -> Result<String, String> {
    let reflog = git_output(wt_root, &["reflog", "--format=%H", "HEAD"])
        .map_err(|e| format!("cannot recover legacy goal base: {e}"))?;
    let entries = String::from_utf8_lossy(&reflog);
    let entries: Vec<&str> = entries.lines().map(str::trim).filter(|s| !s.is_empty()).collect();
    if entries.is_empty() {
        return Err("legacy goal worktree has no base metadata or HEAD reflog; worktree preserved".into());
    }
    for commit in &entries {
        let subject = git_output(wt_root, &["show", "-s", "--format=%s", commit])?;
        if String::from_utf8_lossy(&subject).trim() == "folk goal base snapshot" {
            return Ok((*commit).to_string());
        }
    }
    entries
        .last()
        .map(|base| (*base).to_string())
        .ok_or_else(|| "cannot recover legacy goal base; worktree preserved".to_string())
}

/// Prepare or reuse `<session_dir>/wt-goal` for an isolated goal run.
/// Falls back to the active workspace when `workdir` is not inside a git repo.
pub fn prepare_goal_worktree(
    workdir: &Path,
    session_dir: Option<&Path>,
) -> Result<GoalWorktree, String> {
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
    if wt_path.is_dir() {
        if !is_git_repo(&wt_path) || !is_linked_worktree(&repo_root_canon, &wt_path) {
            return Err(format!(
                "goal worktree path exists but is not a linked worktree for this repository: {}",
                wt_path.display()
            ));
        }
        read_worktree_base(&wt_path)?;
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
        return Err(format!(
            "goal worktree path already exists and is not a valid worktree: {}",
            wt_path.display()
        ));
    }
    fs::create_dir_all(sd).map_err(|e| format!("cannot create session dir: {e}"))?;

    // Snapshot dirty tracked diff + untracked files before branching worktree.
    let base_tracked_diff = git_output_capped(&repo_root_canon, &["diff", "--binary", "HEAD"], GIT_PATCH_CAP)?;
    let base_untracked = git_output(
        &repo_root_canon,
        &["ls-files", "--others", "--exclude-standard", "-z"],
    )?
    .split(|b| *b == 0)
    .filter(|s| !s.is_empty())
    .map(|s| String::from_utf8_lossy(s).into_owned())
    .collect::<Vec<_>>();

    let mut add_cmd = Command::new("git");
    add_cmd
        .arg("-C")
        .arg(&repo_root_canon)
        .args(["worktree", "add", "--detach"])
        .arg(&wt_path)
        .arg("HEAD");
    let added = crate::agent::bounded_output(&mut add_cmd, Duration::from_secs(20), GIT_META_CAP)
        .map_err(|e| format!("git worktree failed: {e}"))?;
    if !added.status.success() {
        let err = String::from_utf8_lossy(&added.stderr).trim().to_string();
        return Err(format!("git worktree add failed: {err}"));
    }

    let has_dirty_base = !base_tracked_diff.is_empty() || !base_untracked.is_empty();
    let snapshot_result = (|| {
        if has_dirty_base {
            if !base_tracked_diff.is_empty() {
                let tmp_patch = wt_path.join(".folk-goal-base.patch");
                fs::write(&tmp_patch, &base_tracked_diff)
                    .map_err(|e| format!("cannot stage workspace baseline: {e}"))?;
                let mut apply_cmd = Command::new("git");
                apply_cmd
                    .arg("-C")
                    .arg(&wt_path)
                    .args(["apply", "--allow-empty"])
                    .arg(&tmp_patch);
                let applied = crate::agent::bounded_output(
                    &mut apply_cmd,
                    Duration::from_secs(20),
                    GIT_META_CAP,
                )
                .map_err(|e| format!("cannot apply workspace changes to goal worktree: {e}"))?;
                let _ = fs::remove_file(&tmp_patch);
                if !applied.status.success() {
                    return Err(format!(
                        "cannot apply workspace changes to goal worktree: {}",
                        String::from_utf8_lossy(&applied.stderr).trim()
                    ));
                }
            }
            for rel in &base_untracked {
                let src = repo_root_canon.join(rel);
                let dst = wt_path.join(rel);
                if src.is_file() {
                    if let Some(parent) = dst.parent() {
                        fs::create_dir_all(parent)
                            .map_err(|e| format!("cannot copy workspace baseline: {e}"))?;
                    }
                    fs::copy(&src, &dst)
                        .map_err(|e| format!("cannot copy workspace baseline: {e}"))?;
                } else {
                    return Err(format!(
                        "cannot copy workspace baseline file {}",
                        src.display()
                    ));
                }
            }
            git_output(&wt_path, &["add", "-A"])?;
            git_output(
                &wt_path,
                &[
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
                ],
            )?;
        }
        Ok(())
    })();
    if let Err(err) = snapshot_result {
        remove_goal_worktree(&repo_root_canon, &wt_path);
        return Err(err);
    }

    let base = match git_output(&wt_path, &["rev-parse", "HEAD"]) {
        Ok(value) => String::from_utf8_lossy(&value).trim().to_string(),
        Err(err) => {
            remove_goal_worktree(&repo_root_canon, &wt_path);
            return Err(err);
        }
    };
    if let Err(err) = write_worktree_base(&wt_path, &base) {
        remove_goal_worktree(&repo_root_canon, &wt_path);
        return Err(err);
    }
    update_goal_ref(&repo_root_canon, &wt_path, "base", &base);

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

/// Short changed-file summary relative to the preserved goal base tree.
pub fn worktree_change_summary(wt_root: &Path) -> (String, usize) {
    let base = match read_worktree_base(wt_root) {
        Ok(base) => base,
        Err(err) => return (format!("[worktree summary unavailable: {err}]"), 0),
    };
    let tree = match capture_goal_tree(wt_root, &base) {
        Ok(tree) => tree,
        Err(err) => return (format!("[worktree summary unavailable: {err}]"), 0),
    };
    let files = match git_output(wt_root, &["diff", "--name-only", "-z", &base, &tree]) {
        Ok(paths) => paths
            .split(|b| *b == 0)
            .filter(|path| !path.is_empty())
            .map(|path| String::from_utf8_lossy(path).into_owned())
            .collect::<Vec<_>>(),
        Err(err) => return (format!("[worktree summary unavailable: {err}]"), 0),
    };
    let stat = git_stdout(wt_root, &["diff", "--stat", &base, &tree]).unwrap_or_default();
    let mut combined = String::new();
    if !files.is_empty() {
        combined.push_str(&files.join("\n"));
    }
    if !stat.trim().is_empty() {
        if !combined.is_empty() {
            combined.push_str("\n\n");
        }
        combined.push_str(stat.trim());
    }
    (combined, files.len())
}

pub fn worktree_changed_files(wt_root: &Path) -> Result<Vec<String>, String> {
    let base = read_worktree_base(wt_root)?;
    let tree = capture_goal_tree(wt_root, &base)?;
    Ok(
        git_output(wt_root, &["diff", "--name-only", "-z", &base, &tree])?
            .split(|b| *b == 0)
            .filter(|path| !path.is_empty())
            .map(|path| String::from_utf8_lossy(path).into_owned())
            .collect(),
    )
}

pub(crate) fn capture_worktree_tree(wt_root: &Path, base: &str) -> Result<String, String> {
    let seq = WORKTREE_SEQ.fetch_add(1, Ordering::Relaxed);
    let index = std::env::temp_dir().join(format!(
        "folk-wt-index-{}-{}-{seq}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let index_arg = index.to_string_lossy().to_string();
    let result = (|| {
        let mut read_cmd = Command::new("git");
        read_cmd
            .arg("-C")
            .arg(wt_root)
            .args(["read-tree", base])
            .env("GIT_INDEX_FILE", &index_arg);
        let read_tree = crate::agent::bounded_output(&mut read_cmd, Duration::from_secs(15), GIT_META_CAP)
            .map_err(|e| format!("cannot read worktree base tree: {e}"))?;
        if !read_tree.status.success() {
            return Err(format!(
                "cannot read worktree base tree: {}",
                String::from_utf8_lossy(&read_tree.stderr).trim()
            ));
        }
        let mut add_cmd = Command::new("git");
        add_cmd
            .arg("-C")
            .arg(wt_root)
            .args(["add", "-A"])
            .env("GIT_INDEX_FILE", &index_arg);
        let add = crate::agent::bounded_output(&mut add_cmd, Duration::from_secs(20), GIT_META_CAP)
            .map_err(|e| format!("cannot capture worktree files: {e}"))?;
        if !add.status.success() {
            return Err(format!(
                "cannot capture worktree files: {}",
                String::from_utf8_lossy(&add.stderr).trim()
            ));
        }
        let mut write_cmd = Command::new("git");
        write_cmd
            .arg("-C")
            .arg(wt_root)
            .arg("write-tree")
            .env("GIT_INDEX_FILE", &index_arg);
        let tree = crate::agent::bounded_output(&mut write_cmd, Duration::from_secs(15), GIT_META_CAP)
            .map_err(|e| format!("cannot write worktree tree: {e}"))?;
        if !tree.status.success() {
            return Err(format!(
                "cannot write worktree tree: {}",
                String::from_utf8_lossy(&tree.stderr).trim()
            ));
        }
        Ok(String::from_utf8_lossy(&tree.stdout).trim().to_string())
    })();
    let _ = fs::remove_file(&index);
    result
}

fn capture_goal_tree(wt_root: &Path, base: &str) -> Result<String, String> {
    let tree = capture_worktree_tree(wt_root, base)?;
    update_goal_ref(wt_root, wt_root, "candidate", &tree);
    Ok(tree)
}

pub(super) fn worktree_tree_sha(wt_root: &Path) -> Option<String> {
    let base = read_worktree_base(wt_root).ok()?;
    capture_goal_tree(wt_root, &base).ok()
}

/// Produce a complete patch (including newly created files) relative to the worktree's base HEAD.
pub fn try_read_goal_worktree_patch(wt_root: &Path) -> Result<Vec<u8>, String> {
    let base = read_worktree_base(wt_root)?;
    let tree = capture_goal_tree(wt_root, &base)?;
    git_output_capped(wt_root, &["diff", "--binary", &base, &tree], GIT_PATCH_CAP)
}

pub fn read_goal_worktree_patch(wt_root: &Path) -> Vec<u8> {
    try_read_goal_worktree_patch(wt_root).unwrap_or_default()
}

/// Apply `wt-goal` changes cleanly onto the user's repository (saving a snapshot checkpoint first),
/// then remove the temporary worktree. Never dirties the parent repo on conflict.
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
    if !is_linked_worktree(&repo_root, wt_root) {
        return Err(format!(
            "refusing to apply: {} is not a linked worktree for this repository",
            wt_root.display()
        ));
    }
    let patch = try_read_goal_worktree_patch(wt_root)?;
    if patch.is_empty() {
        remove_goal_worktree(&repo_root, wt_root);
        cleanup_goal_pass_dirs(session_dir);
        return Ok("Goal worktree had no file changes to apply.".to_string());
    }
    let ckpt = crate::snapshots::checkpoint(&repo_root, session_dir, "before apply goal worktree")
        .map_err(|e| format!("cannot save pre-apply checkpoint; goal worktree preserved: {e}"))?;
    let seq = WORKTREE_SEQ.fetch_add(1, Ordering::Relaxed);
    let patch_tmp = session_dir.join(format!(".goal-apply.{}.{seq}.patch", std::process::id()));
    fs::write(&patch_tmp, &patch).map_err(|e| format!("cannot write patch: {e}"))?;

    // Validate clean applicability first so conflicts never leave dirty conflict markers
    // in the user's repository; preserve the worktree & report checkpoint id on failure.
    let mut check_cmd = Command::new("git");
    check_cmd
        .arg("-C")
        .arg(&repo_root)
        .args(["apply", "--check"])
        .arg(&patch_tmp);
    let checked = crate::agent::bounded_output(&mut check_cmd, Duration::from_secs(20), GIT_META_CAP)
        .map_err(|e| {
            let _ = fs::remove_file(&patch_tmp);
            format!("git apply --check failed (worktree preserved; checkpoint {}): {e}", ckpt.id)
        })?;
    if !checked.status.success() {
        let err = String::from_utf8_lossy(&checked.stderr).trim().to_string();
        let _ = fs::remove_file(&patch_tmp);
        return Err(format!(
            "goal patch conflicts with current workspace; workspace left unchanged and worktree preserved (checkpoint {}): {err}",
            ckpt.id
        ));
    }

    let mut apply_cmd = Command::new("git");
    apply_cmd
        .arg("-C")
        .arg(&repo_root)
        .arg("apply")
        .arg(&patch_tmp);
    let out = crate::agent::bounded_output(&mut apply_cmd, Duration::from_secs(20), GIT_META_CAP)
        .map_err(|e| {
            let _ = fs::remove_file(&patch_tmp);
            format!("git apply failed (worktree preserved; checkpoint {}): {e}", ckpt.id)
        })?;
    let _ = fs::remove_file(&patch_tmp);
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(format!(
            "git apply failed (worktree preserved; checkpoint {}): {err}",
            ckpt.id
        ));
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
    let safe_linked = is_linked_worktree(repo_root, wt_root)
        || (wt_root.file_name() == Some(OsStr::new(GOAL_WORKTREE_NAME))
            && wt_root.join(".git").is_file());
    delete_goal_refs(repo_root, wt_root);
    if !safe_linked {
        return;
    }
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
    if wt_root.exists() && wt_root.file_name() == Some(OsStr::new(GOAL_WORKTREE_NAME)) {
        let _ = fs::remove_dir_all(wt_root);
    }
    if let Some(base_path) = worktree_base_path(wt_root) {
        let _ = fs::remove_file(base_path);
    }
}
