use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const GIT_STATUS_CAP: usize = 2 * 1024 * 1024;
const GIT_DIFF_SUMMARY_CAP: usize = 512 * 1024;

static RACE_SEQ: AtomicU64 = AtomicU64::new(1);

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

pub(super) type DirtyMap = HashMap<String, (String, u64, u128, u64)>;

pub(super) fn git_dirty_fingerprint(workdir: &Path) -> DirtyMap {
    let mut map = HashMap::new();
    let mut cmd = Command::new("git");
    cmd.env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-C")
        .arg(workdir)
        .args(["status", "--porcelain", "-uall"]);
    let Ok(out) = crate::agent::bounded_output(&mut cmd, Duration::from_secs(10), GIT_STATUS_CAP)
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

pub(super) fn changed_files_between_maps(before: &DirtyMap, after: &DirtyMap) -> Vec<String> {
    let mut out = Vec::new();
    for (path, fp) in after {
        if before.get(path) != Some(fp) {
            out.push(path.clone());
        }
    }
    out.sort();
    out
}

/// Content-only workspace fingerprint ignoring `mtime_ns`, so formatter or build
/// touches that do not change file bytes cannot mask stalls or oscillations.
pub(super) type ContentFingerprint = Vec<(String, String, u64, u64)>;

pub(super) fn content_fingerprint(dirty: &DirtyMap) -> ContentFingerprint {
    let mut entries: ContentFingerprint = dirty
        .iter()
        .map(|(path, (xy, len, _mtime, hash))| (path.clone(), xy.clone(), *len, *hash))
        .collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    entries
}

pub(super) fn is_git_repo(workdir: &Path) -> bool {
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

pub(super) fn git_diff_summary(workdir: &Path, max_chars: usize) -> String {
    let mut stat_cmd = Command::new("git");
    stat_cmd
        .env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-C")
        .arg(workdir)
        .args(["diff", "--stat", "HEAD"]);
    let diff = crate::agent::bounded_output(&mut stat_cmd, Duration::from_secs(10), GIT_DIFF_SUMMARY_CAP)
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();
    let mut patch_cmd = Command::new("git");
    patch_cmd
        .env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-C")
        .arg(workdir)
        .args(["diff", "HEAD"]);
    let patch = crate::agent::bounded_output(
        &mut patch_cmd,
        Duration::from_secs(10),
        GIT_DIFF_SUMMARY_CAP,
    )
    .ok()
    .filter(|o| o.status.success())
    .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
    .unwrap_or_default();
    let mut unt_cmd = Command::new("git");
    unt_cmd
        .env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-C")
        .arg(workdir)
        .args(["ls-files", "--others", "--exclude-standard"]);
    let untracked = crate::agent::bounded_output(&mut unt_cmd, Duration::from_secs(10), GIT_STATUS_CAP)
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let mut combined = if diff.trim().is_empty() {
        patch
    } else {
        format!("{diff}\n{patch}")
    };

    if !untracked.is_empty() {
        let mut new_sec = String::from("\nNew untracked files:\n");
        for rel in untracked.iter().take(12) {
            let full = workdir.join(rel);
            let preview = fs::read(&full)
                .ok()
                .and_then(|b| {
                    if b.len() > 128 * 1024 || b.contains(&0) {
                        None
                    } else {
                        String::from_utf8(b).ok()
                    }
                })
                .map(|txt| {
                    let snippet: String = txt.chars().take(1200).collect();
                    if txt.chars().count() > 1200 {
                        format!("{snippet}\n… [file truncated]")
                    } else {
                        snippet
                    }
                });
            match preview {
                Some(body) => new_sec.push_str(&format!("+++ {rel} (new)\n{body}\n")),
                None => new_sec.push_str(&format!("+++ {rel} (new/binary)\n")),
            }
        }
        if untracked.len() > 12 {
            new_sec.push_str(&format!("… (+{} more new files)\n", untracked.len() - 12));
        }
        combined.push_str(&new_sec);
    }

    if combined.chars().count() <= max_chars {
        combined
    } else {
        let kept: String = combined.chars().take(max_chars).collect();
        format!("{kept}\n... [diff truncated]")
    }
}

pub(super) struct TempWorktree {
    repo: PathBuf,
    pub(super) path: PathBuf,
}

impl TempWorktree {
    pub(super) fn create(repo: &Path, base_dir: &Path, tag: &str) -> Result<Self, String> {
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
