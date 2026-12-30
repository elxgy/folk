use crate::json::Value;
use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

static SNAP_SEQ: AtomicU64 = AtomicU64::new(1);
const SNAP_GIT_CAP: usize = 8 * 1024 * 1024;

#[derive(Clone)]
pub struct Snapshot {
    pub id: String,
    pub label: String,
    pub created: u64,
    pub commit: String,
}

fn run_git(workdir: &Path, args: &[&str]) -> Result<String, String> {
    run_git_env(workdir, args, &[])
}

fn run_git_env(workdir: &Path, args: &[&str], envs: &[(&str, &Path)]) -> Result<String, String> {
    let mut cmd = Command::new("git");
    cmd.env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-C")
        .arg(workdir)
        .args(args);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let out = crate::agent::bounded_output(&mut cmd, Duration::from_secs(20), SNAP_GIT_CAP)
        .map_err(|e| format!("cannot run git: {}", e))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("git {} failed: {}", args.join(" "), stderr.trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn run_git_bytes(workdir: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let mut cmd = Command::new("git");
    cmd.env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-C")
        .arg(workdir)
        .args(args);
    let out = crate::agent::bounded_output(&mut cmd, Duration::from_secs(20), SNAP_GIT_CAP)
        .map_err(|e| format!("cannot run git: {}", e))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("git {} failed: {}", args.join(" "), stderr.trim()));
    }
    Ok(out.stdout)
}

fn ensure_repo(workdir: &Path) -> Result<(), String> {
    if run_git(workdir, &["rev-parse", "--is-inside-work-tree"]).is_err() {
        return Err(
            "checkpoints require a git repository (run `git init` in this project first)"
                .to_string(),
        );
    }
    Ok(())
}

/// Best-effort deletion of private `refs/folk/snapshots/<id>` refs belonging to a deleted session.
pub fn delete_session_refs(workdir: &Path, session_dir: &Path) {
    let path = snapshots_file(session_dir);
    let Ok(raw) = fs::read_to_string(&path) else {
        return;
    };
    let Ok(Value::Arr(items)) = crate::json::parse(&raw) else {
        return;
    };
    for v in items {
        if let Some(id) = v.get_str("id").filter(|s| !s.is_empty()) {
            let ref_name = format!("refs/folk/snapshots/{id}");
            let _ = run_git(workdir, &["update-ref", "-d", &ref_name]);
        }
    }
}

fn snapshots_file(session_dir: &Path) -> PathBuf {
    session_dir.join("snapshots.json")
}

fn load_snapshots(session_dir: &Path) -> Vec<Snapshot> {
    let path = snapshots_file(session_dir);
    let raw = match fs::read_to_string(&path) {
        Ok(r) => r,
        Err(_) => return Vec::new(),
    };
    match crate::json::parse(&raw) {
        Ok(Value::Arr(items)) => items
            .into_iter()
            .filter_map(|v| {
                let id = v.get_str("id")?;
                let label = v.get_str("label")?;
                let commit = v.get_str("commit")?;
                let created = v.get_num("created").map(|n| n as u64).unwrap_or(0);
                Some(Snapshot {
                    id: id.to_string(),
                    label: label.to_string(),
                    created,
                    commit: commit.to_string(),
                })
            })
            .collect(),
        _ => {
            let bak = session_dir.join("snapshots.json.bak");
            eprintln!(
                "folk: corrupt snapshots list {}; moving to {}",
                path.display(),
                bak.display()
            );
            if let Err(e) = fs::rename(&path, &bak) {
                eprintln!("folk: could not move corrupt snapshots list: {}", e);
            }
            Vec::new()
        }
    }
}

fn save_snapshots(session_dir: &Path, snapshots: &[Snapshot]) -> Result<(), String> {
    let arr: Vec<Value> = snapshots
        .iter()
        .map(|s| {
            Value::Obj(vec![
                ("id".into(), Value::Str(s.id.clone())),
                ("label".into(), Value::Str(s.label.clone())),
                ("created".into(), Value::Num(s.created as f64)),
                ("commit".into(), Value::Str(s.commit.clone())),
            ])
        })
        .collect();
    fs::create_dir_all(session_dir).map_err(|e| e.to_string())?;
    let path = snapshots_file(session_dir);
    let seq = SNAP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = session_dir.join(format!(".snapshots.json.{}.{seq}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&tmp).map_err(|e| e.to_string())?;
    if let Err(e) = file
        .write_all(Value::Arr(arr).to_json().as_bytes())
        .and_then(|_| file.sync_data())
    {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(e.to_string());
    }
    drop(file);
    fs::rename(&tmp, &path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        e.to_string()
    })?;
    Ok(())
}

/// Snapshot the working tree using a temporary `GIT_INDEX_FILE` and a private ref
/// (`refs/folk/snapshots/<id>`) without mutating HEAD, branches, or `.git/index`.
pub fn checkpoint(workdir: &Path, session_dir: &Path, label: &str) -> Result<Snapshot, String> {
    ensure_repo(workdir)?;
    fs::create_dir_all(session_dir).map_err(|e| e.to_string())?;
    let now_dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let id = format!("{}-{}", now_dur.as_millis(), std::process::id());
    let tmp_index = session_dir.join(format!(".snap-index-{}-{}", std::process::id(), now_dur.subsec_nanos()));
    let _ = fs::remove_file(&tmp_index);
    let idx_env = [("GIT_INDEX_FILE", tmp_index.as_path())];

    let head_sha = run_git(workdir, &["rev-parse", "--verify", "HEAD"]).ok();
    let snap_res: Result<String, String> = (|| {
        if head_sha.is_some() {
            run_git_env(workdir, &["read-tree", "HEAD"], &idx_env)?;
        }
        run_git_env(workdir, &["add", "-A"], &idx_env)?;
        let tree_sha = run_git_env(workdir, &["write-tree"], &idx_env)?;
        let msg = format!("folk snapshot: {}", label);
        let mut commit_args = vec![
            "-c",
            "user.name=folk",
            "-c",
            "user.email=folk@localhost",
            "-c",
            "commit.gpgsign=false",
            "commit-tree",
            tree_sha.as_str(),
        ];
        if let Some(ref h) = head_sha {
            commit_args.push("-p");
            commit_args.push(h.as_str());
        }
        commit_args.push("-m");
        commit_args.push(msg.as_str());
        let commit_sha = run_git(workdir, &commit_args)?;
        let ref_name = format!("refs/folk/snapshots/{id}");
        run_git(workdir, &["update-ref", &ref_name, &commit_sha])?;
        Ok(commit_sha)
    })();
    let _ = fs::remove_file(&tmp_index);
    let commit = snap_res?;

    let snapshot = Snapshot {
        id,
        label: label.to_string(),
        created: now_dur.as_secs(),
        commit,
    };
    let mut existing = load_snapshots(session_dir);
    existing.push(snapshot.clone());
    save_snapshots(session_dir, &existing)?;
    Ok(snapshot)
}

pub fn list(session_dir: &Path) -> Vec<Snapshot> {
    load_snapshots(session_dir)
}

fn parse_nul_paths(bytes: &[u8]) -> Vec<String> {
    bytes
        .split(|b| *b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect()
}

fn prune_empty_parents(root: &Path, file_path: &Path) {
    let mut cur = file_path.parent();
    while let Some(dir) = cur {
        if dir == root || !dir.starts_with(root) {
            break;
        }
        match fs::read_dir(dir) {
            Ok(mut rd) => {
                if rd.next().is_none() {
                    if fs::remove_dir(dir).is_err() {
                        break;
                    }
                } else {
                    break;
                }
            }
            Err(_) => break,
        }
        cur = dir.parent();
    }
}

/// Restore working-tree files from a snapshot commit without detaching HEAD,
/// moving branches, altering commits, or deleting gitignored files.
pub fn restore(workdir: &Path, session_dir: &Path, id: &str) -> Result<String, String> {
    let matches: Vec<Snapshot> = load_snapshots(session_dir)
        .into_iter()
        .filter(|s| s.id == id || s.commit.starts_with(id))
        .collect();
    let snapshot = match matches.len() {
        0 => return Err(format!("no snapshot with id {}", id)),
        1 => matches.into_iter().next().unwrap(),
        _ => {
            let ids: Vec<String> = matches.into_iter().map(|s| s.id).collect();
            return Err(format!(
                "ambiguous snapshot id {} matches: {}",
                id,
                ids.join(", ")
            ));
        }
    };
    let repo_root_raw = run_git(workdir, &["rev-parse", "--show-toplevel"])?;
    let repo_root =
        fs::canonicalize(PathBuf::from(&repo_root_raw)).unwrap_or_else(|_| PathBuf::from(repo_root_raw));
    let root = fs::canonicalize(workdir).unwrap_or_else(|_| workdir.to_path_buf());
    let rel_prefix = root
        .strip_prefix(&repo_root)
        .ok()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.to_string_lossy().replace('\\', "/"));

    let tree_files: HashSet<String> = if let Some(ref pfx) = rel_prefix {
        let tree_bytes = run_git_bytes(
            &repo_root,
            &["ls-tree", "-r", "--name-only", "-z", &snapshot.commit, "--", pfx],
        )?;
        let strip = format!("{pfx}/");
        parse_nul_paths(&tree_bytes)
            .into_iter()
            .filter_map(|p| p.strip_prefix(&strip).map(str::to_string))
            .collect()
    } else {
        let tree_bytes =
            run_git_bytes(workdir, &["ls-tree", "-r", "--name-only", "-z", &snapshot.commit])?;
        parse_nul_paths(&tree_bytes).into_iter().collect()
    };

    let cur_bytes = run_git_bytes(
        workdir,
        &["ls-files", "--cached", "--others", "--exclude-standard", "-z"],
    )?;
    for rel in parse_nul_paths(&cur_bytes) {
        if !tree_files.contains(&rel) {
            let target = root.join(&rel);
            if target.is_file() || target.is_symlink() {
                let _ = fs::remove_file(&target);
                prune_empty_parents(&root, &target);
            }
        }
    }
    if !tree_files.is_empty() {
        let source_arg = format!("--source={}", snapshot.commit);
        if run_git(workdir, &["restore", &source_arg, "--worktree", "--", "."]).is_err() {
            run_git(workdir, &["checkout", &snapshot.commit, "--", "."])?;
        }
    }
    Ok(format!(
        "restored snapshot {} ({}): commit {}",
        snapshot.id, snapshot.label, snapshot.commit
    ))
}

pub fn latest_session_dir() -> Result<PathBuf, String> {
    let root = crate::agent::folk_home_dir().join("sessions");
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for entry in fs::read_dir(&root).map_err(|e| format!("no sessions yet: {}", e))? {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let mtime = fs::metadata(path.join("transcript.json"))
            .or_else(|_| fs::metadata(&path))
            .and_then(|m| m.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        if best.as_ref().map(|(t, _)| mtime > *t).unwrap_or(true) {
            best = Some((mtime, path));
        }
    }
    best.map(|(_, p)| p).ok_or_else(|| "no sessions found".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkpoint_and_restore_preserve_branch_head_index_and_ignored_files() {
        let base = std::env::temp_dir().join(format!(
            "folk-snap-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = base.join("repo");
        let sess = base.join("sess");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&repo).unwrap();
        fs::create_dir_all(&sess).unwrap();

        run_git(&repo, &["init", "-b", "main"]).unwrap();
        fs::write(repo.join(".gitignore"), "ignored.log\n").unwrap();
        fs::write(repo.join("a.txt"), "v1\n").unwrap();
        run_git(&repo, &["add", ".gitignore", "a.txt"]).unwrap();
        run_git(
            &repo,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@localhost",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-m",
                "init",
            ],
        )
        .unwrap();
        let head_before = run_git(&repo, &["rev-parse", "HEAD"]).unwrap();
        fs::write(repo.join("ignored.log"), "keep-me\n").unwrap();

        // Modify working tree and stage a different change in real index.
        fs::write(repo.join("a.txt"), "v2\n").unwrap();
        fs::write(repo.join("staged.txt"), "staged-content\n").unwrap();
        run_git(&repo, &["add", "staged.txt"]).unwrap();
        let index_before = run_git(&repo, &["diff", "--cached", "--name-only"]).unwrap();

        let snap = checkpoint(&repo, &sess, "before-edit").unwrap();
        assert_eq!(run_git(&repo, &["rev-parse", "HEAD"]).unwrap(), head_before);
        assert_eq!(
            run_git(&repo, &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap(),
            "main"
        );
        assert_eq!(
            run_git(&repo, &["diff", "--cached", "--name-only"]).unwrap(),
            index_before
        );

        // Mutate tracked, add untracked nested file, and modify gitignored file.
        fs::write(repo.join("a.txt"), "v3\n").unwrap();
        fs::create_dir_all(repo.join("nested")).unwrap();
        fs::write(repo.join("nested/extra.txt"), "remove-me\n").unwrap();
        fs::write(repo.join("ignored.log"), "updated-ignored\n").unwrap();

        restore(&repo, &sess, &snap.id).unwrap();
        assert_eq!(run_git(&repo, &["rev-parse", "HEAD"]).unwrap(), head_before);
        assert_eq!(
            run_git(&repo, &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap(),
            "main"
        );
        assert_eq!(fs::read_to_string(repo.join("a.txt")).unwrap(), "v2\n");
        assert_eq!(
            fs::read_to_string(repo.join("staged.txt")).unwrap(),
            "staged-content\n"
        );
        assert!(!repo.join("nested/extra.txt").exists());
        assert!(!repo.join("nested").exists());
        assert_eq!(
            fs::read_to_string(repo.join("ignored.log")).unwrap(),
            "updated-ignored\n"
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn checkpoint_and_restore_work_inside_git_subdirectory() {
        let base = std::env::temp_dir().join(format!(
            "folk-snap-sub-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = base.join("repo");
        let sub = repo.join("packages/app");
        let sess = base.join("sess");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&sub).unwrap();
        fs::create_dir_all(&sess).unwrap();

        run_git(&repo, &["init", "-b", "main"]).unwrap();
        fs::write(repo.join("root.txt"), "root-v1\n").unwrap();
        fs::write(sub.join("app.rs"), "fn main() {}\n").unwrap();
        run_git(&repo, &["add", "."]).unwrap();
        run_git(
            &repo,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@localhost",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-m",
                "init",
            ],
        )
        .unwrap();

        let snap = checkpoint(&sub, &sess, "sub-snap").unwrap();
        let ref_name = format!("refs/folk/snapshots/{}", snap.id);
        assert!(run_git(&repo, &["rev-parse", "--verify", &ref_name]).is_ok());

        fs::write(sub.join("app.rs"), "fn broken() {}\n").unwrap();
        fs::write(sub.join("extra.rs"), "// delete\n").unwrap();
        restore(&sub, &sess, &snap.id).unwrap();
        assert_eq!(fs::read_to_string(sub.join("app.rs")).unwrap(), "fn main() {}\n");
        assert!(!sub.join("extra.rs").exists());
        assert_eq!(fs::read_to_string(repo.join("root.txt")).unwrap(), "root-v1\n");

        delete_session_refs(&sub, &sess);
        assert!(run_git(&repo, &["rev-parse", "--verify", &ref_name]).is_err());

        let non_git = base.join("plain");
        fs::create_dir_all(&non_git).unwrap();
        assert!(checkpoint(&non_git, &sess, "nope").is_err());
        assert!(!non_git.join(".git").exists());
        let _ = fs::remove_dir_all(&base);
    }
}
