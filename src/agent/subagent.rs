use crate::agent::plan::load_roles;
use crate::agent::prompt::subagent_system_prompt;
use crate::agent::runner::{one_line, run_agent_with_cancel};
use crate::agent::{AgentEvent, Config};
use crate::json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const SUB_GIT_META_CAP: usize = 512 * 1024;
const SUB_GIT_DIFF_CAP: usize = 512 * 1024;

pub const MAX_DELEGATE_BATCH: usize = 6;

/// Recommended concurrent subagent workers for a server with `slots` total slots.
/// Reserves 1 slot for the parent thread's warm KV cache on multi-slot local servers
/// and caps peak local concurrency so GPU memory bandwidth does not saturate.
pub fn subagent_concurrency(slots: usize) -> usize {
    match slots {
        0 => 2,
        1 => 1,
        2 => 1,
        3 => 2,
        4 => 3,
        n => (n - 1).min(4),
    }
}

/// Assign distinct worker slot IDs avoiding `parent_slot` when the local server
/// exposes multiple slots; falls back to `-1` (unpinned) when unknown or single-slot.
pub(crate) fn worker_slot_ids(
    total_slots: usize,
    parent_slot: i32,
    max_workers: usize,
) -> Vec<i32> {
    let want = max_workers.max(1);
    if total_slots < 2 {
        return vec![-1; want];
    }
    let mut ids: Vec<i32> = (0..total_slots as i32)
        .filter(|&s| s != parent_slot)
        .take(want)
        .collect();
    while ids.len() < want {
        ids.push(-1);
    }
    ids
}

fn create_subagent_worktree(cfg: &Config, seq: u64) -> Result<(PathBuf, PathBuf, String), String> {
    let base_dir = cfg
        .session_dir
        .clone()
        .unwrap_or_else(|| std::env::temp_dir().join(format!("folk-wt-{}", std::process::id())));
    let wt_dir = base_dir.join(format!("wt-{seq}"));
    let mut repo_cmd = Command::new("git");
    repo_cmd
        .env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-C")
        .arg(&cfg.workdir)
        .args(["rev-parse", "--show-toplevel"]);
    let repo =
        crate::agent::bounded_output(&mut repo_cmd, Duration::from_secs(5), SUB_GIT_META_CAP)
            .map_err(|e| format!("cannot locate repository for isolated subagent: {e}"))?;
    if !repo.status.success() {
        return Err("isolated subagent requires a Git repository".to_string());
    }
    let repo_root = PathBuf::from(String::from_utf8_lossy(&repo.stdout).trim());
    let repo_canon = fs::canonicalize(&repo_root).unwrap_or(repo_root.clone());
    let wd_canon = fs::canonicalize(&cfg.workdir).unwrap_or_else(|_| cfg.workdir.clone());
    let rel_subdir = wd_canon
        .strip_prefix(&repo_canon)
        .ok()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf);

    let mut head_cmd = Command::new("git");
    head_cmd
        .env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-C")
        .arg(&repo_canon)
        .args(["rev-parse", "HEAD"]);
    let head =
        crate::agent::bounded_output(&mut head_cmd, Duration::from_secs(5), SUB_GIT_META_CAP)
            .map_err(|e| format!("cannot record subagent base revision: {e}"))?;
    if !head.status.success() {
        return Err(format!(
            "cannot record subagent base revision: {}",
            String::from_utf8_lossy(&head.stderr).trim()
        ));
    }
    let base = String::from_utf8_lossy(&head.stdout).trim().to_string();
    fs::create_dir_all(&base_dir)
        .map_err(|e| format!("cannot create subagent session directory: {e}"))?;
    if wt_dir.exists() {
        return Err(format!(
            "subagent worktree path already exists: {}",
            wt_dir.display()
        ));
    }
    let mut add_cmd = Command::new("git");
    add_cmd
        .arg("-C")
        .arg(&repo_canon)
        .args(["worktree", "add", "--detach"])
        .arg(&wt_dir)
        .arg("HEAD");
    match crate::agent::bounded_output(&mut add_cmd, Duration::from_secs(20), SUB_GIT_META_CAP) {
        Ok(o) if o.status.success() => {
            let effective_wd = match rel_subdir {
                Some(sub) => wt_dir.join(sub),
                None => wt_dir.clone(),
            };
            Ok((wt_dir, effective_wd, base))
        }
        Ok(o) => Err(format!(
            "cannot create isolated subagent worktree: {}",
            String::from_utf8_lossy(&o.stderr).trim()
        )),
        Err(e) => Err(format!("cannot create isolated subagent worktree: {e}")),
    }
}

fn finalize_subagent_worktree(cfg: &Config, wt_dir: &Path, base: &str, reply: &mut String) {
    let tree = match crate::agent::loops::goal::worktree::capture_worktree_tree(wt_dir, base) {
        Ok(t) => t,
        Err(err) => {
            reply.push_str(&format!(
                "\n\n[worktree kept: {} — unable to capture changes: {err}]",
                wt_dir.display()
            ));
            return;
        }
    };
    let mut stat_cmd = Command::new("git");
    stat_cmd
        .env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-C")
        .arg(wt_dir)
        .args(["diff", "--name-status", base, &tree]);
    let status = match crate::agent::bounded_output(
        &mut stat_cmd,
        Duration::from_secs(10),
        SUB_GIT_META_CAP,
    ) {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim().to_string(),
        _ => {
            reply.push_str(&format!(
                "\n\n[worktree kept: {} — unable to inspect changes]",
                wt_dir.display()
            ));
            return;
        }
    };
    if status.is_empty() {
        let mut rm_cmd = Command::new("git");
        rm_cmd
            .arg("-C")
            .arg(&cfg.workdir)
            .args(["worktree", "remove", "--force"])
            .arg(wt_dir);
        let _ =
            crate::agent::bounded_output(&mut rm_cmd, Duration::from_secs(10), SUB_GIT_META_CAP);
        let mut prune_cmd = Command::new("git");
        prune_cmd
            .arg("-C")
            .arg(&cfg.workdir)
            .args(["worktree", "prune"]);
        let _ =
            crate::agent::bounded_output(&mut prune_cmd, Duration::from_secs(10), SUB_GIT_META_CAP);
        return;
    }
    let mut diff_cmd = Command::new("git");
    diff_cmd
        .env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-C")
        .arg(wt_dir)
        .args(["diff", "--stat", "-p", base, &tree]);
    let diff = match crate::agent::bounded_output(
        &mut diff_cmd,
        Duration::from_secs(15),
        SUB_GIT_DIFF_CAP,
    ) {
        Ok(o) if o.status.success() => {
            crate::agent::bash::truncate_middle(&String::from_utf8_lossy(&o.stdout), 12_000, None)
        }
        Err(_) => "[diff exceeds 512 KiB preview cap; inspect worktree directly]".to_string(),
        Ok(_) => String::new(),
    };
    reply.push_str(&format!(
        "\n\n[worktree kept: {}]\nstatus:\n{}\n{}",
        wt_dir.display(),
        status,
        if diff.trim().is_empty() {
            String::new()
        } else {
            format!("diff:\n{diff}")
        }
    ));
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn run_subagent(
    cfg: &Config,
    role: &str,
    display_role: &str,
    task: &str,
    effort_override: Option<&str>,
    use_worktree: bool,
    window: usize,
    slot_id: i32,
    cancel: Option<Arc<AtomicBool>>,
    parent_event: &(dyn Fn(&AgentEvent) + Sync),
) -> (String, usize, usize) {
    let built_in = [
        "scout",
        "researcher",
        "reviewer",
        "planner",
        "worker",
        "oracle",
    ]
    .iter()
    .any(|known| known.eq_ignore_ascii_case(role.trim()));
    let configured = load_roles()
        .iter()
        .any(|(known, _)| known.eq_ignore_ascii_case(role.trim()));
    if !built_in && !configured {
        return (format!("error: unknown subagent role '{role}'"), 0, 0);
    }
    static SUB_SEQ: AtomicU64 = AtomicU64::new(1);
    let seq = SUB_SEQ.fetch_add(1, Ordering::Relaxed);
    let purpose = load_roles()
        .into_iter()
        .find(|(n, _)| n == role)
        .map(|(_, p)| p)
        .unwrap_or_else(|| "complete the task independently".to_string());
    let mut sub = cfg.clone();
    sub.depth = cfg.depth + 1;
    sub.inspection_only = super::prompt::inspection_role(role);
    // Reuse the parent's resolved context window and pin to an assigned worker slot
    // so the parent's KV cache on slot 0 stays warm in VRAM.
    sub.context_window = window;
    sub.slot_id = slot_id;
    // Per-role reasoning effort: explicit override wins; otherwise downgrade
    // read-only scout/researcher loops from high/xhigh to low for throughput.
    if let Some(eff) = effort_override.map(str::trim).filter(|s| !s.is_empty()) {
        sub.reasoning_effort = if eff.eq_ignore_ascii_case("none") {
            "low".to_string()
        } else {
            eff.to_string()
        };
    } else if matches!(role, "scout" | "researcher")
        && matches!(sub.reasoning_effort.as_str(), "high" | "xhigh")
    {
        sub.reasoning_effort = "low".to_string();
    }
    sub.session_dir = cfg.session_dir.as_ref().map(|d| {
        d.join(format!(
            "sub-{}-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis(),
            seq
        ))
    });
    let created_wt = if use_worktree {
        match create_subagent_worktree(cfg, seq) {
            Ok((wt_dir, effective_wd, base)) => {
                sub.workdir = effective_wd;
                Some((wt_dir, base))
            }
            Err(err) => {
                parent_event(&AgentEvent::SubagentProgress {
                    role: display_role.to_string(),
                    detail: format!("error: {}", one_line(&err, 100)),
                });
                return (format!("subagent failed: {err}"), 0, 0);
            }
        }
    } else {
        None
    };
    let mut sys = subagent_system_prompt(role, &purpose);
    if let Some(instructions) = super::load_project_instructions(&cfg.workdir) {
        sys.push_str("\nProject instructions (AGENTS.md):\n");
        sys.push_str(&instructions);
    }
    let initial = vec![
        Value::obj(vec![
            ("role".into(), Value::str("system")),
            ("content".into(), Value::str(sys)),
        ]),
        Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str(task.to_string())),
        ]),
    ];
    let wt_note = if created_wt.is_some() {
        " [worktree]"
    } else {
        ""
    };
    let slot_note = if slot_id >= 0 {
        format!(" [slot {slot_id}]")
    } else {
        String::new()
    };
    parent_event(&AgentEvent::SubagentProgress {
        role: display_role.to_string(),
        detail: format!("started{slot_note}{wt_note}: {}", one_line(task, 80)),
    });
    let final_text: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));
    let sink = final_text.clone();
    let child_usage: Arc<Mutex<(usize, usize)>> = Arc::new(Mutex::new((0, 0)));
    let usage_sink = child_usage.clone();
    let role_owned = display_role.to_string();
    let on_child = |ev: &AgentEvent| match ev {
        AgentEvent::Turn {
            prompt_tokens,
            completion_tokens,
            ..
        } => {
            *usage_sink.lock().unwrap_or_else(|e| e.into_inner()) =
                (*prompt_tokens, *completion_tokens);
        }
        AgentEvent::ToolCall { name, command, .. } => {
            parent_event(&AgentEvent::SubagentProgress {
                role: role_owned.clone(),
                detail: format!("{name}: {}", one_line(command, 100)),
            });
        }
        AgentEvent::Final { text } => {
            *sink.lock().unwrap_or_else(|e| e.into_inner()) = text.clone();
            parent_event(&AgentEvent::SubagentProgress {
                role: role_owned.clone(),
                detail: "done".to_string(),
            });
        }
        AgentEvent::Error { message } => {
            parent_event(&AgentEvent::SubagentProgress {
                role: role_owned.clone(),
                detail: format!("error: {}", one_line(message, 100)),
            });
        }
        _ => {}
    };
    let mut reply = match run_agent_with_cancel(&sub, initial, &on_child, cancel) {
        Ok(()) => {
            let t = final_text.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if t.trim().is_empty() {
                "(subagent produced no reply)".to_string()
            } else {
                t
            }
        }
        Err(e) => format!("subagent failed: {}", e),
    };
    if let Some((wt_dir, base)) = created_wt {
        finalize_subagent_worktree(cfg, &wt_dir, &base, &mut reply);
    }
    let (cin, cout) = *child_usage.lock().unwrap_or_else(|e| e.into_inner());
    (reply, cin, cout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Stdio;

    fn run_git(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?} failed");
    }

    #[test]
    fn subagent_concurrency_reserves_parent_slot_and_caps_local_parallelism() {
        assert_eq!(subagent_concurrency(0), 2);
        assert_eq!(subagent_concurrency(1), 1);
        assert_eq!(subagent_concurrency(2), 1);
        assert_eq!(subagent_concurrency(3), 2);
        assert_eq!(subagent_concurrency(4), 3);
        assert_eq!(subagent_concurrency(8), 4);
    }

    #[test]
    fn worker_slot_ids_exclude_parent_slot() {
        assert_eq!(worker_slot_ids(4, 0, 3), vec![1, 2, 3]);
        assert_eq!(worker_slot_ids(4, 2, 3), vec![0, 1, 3]);
        assert_eq!(worker_slot_ids(2, 0, 1), vec![1]);
        assert_eq!(worker_slot_ids(1, 0, 1), vec![-1]);
        assert_eq!(worker_slot_ids(0, -1, 2), vec![-1, -1]);
    }

    #[test]
    fn subagent_keeps_and_reports_committed_worktree_changes() {
        let root = std::env::temp_dir().join(format!(
            "folk-subagent-worktree-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = root.join("repo");
        let session = root.join("session");
        fs::create_dir_all(&repo).unwrap();
        run_git(&repo, &["init", "-q"]);
        run_git(&repo, &["config", "user.name", "Test"]);
        run_git(&repo, &["config", "user.email", "test@example.com"]);
        fs::write(repo.join("file.txt"), "base\n").unwrap();
        run_git(&repo, &["add", "file.txt"]);
        run_git(&repo, &["commit", "--no-gpg-sign", "-qm", "base"]);

        let cfg = Config {
            workdir: repo.clone(),
            session_dir: Some(session.clone()),
            ..Config::default()
        };
        let (wt, _eff_wd, base) = create_subagent_worktree(&cfg, 1).unwrap();
        fs::write(wt.join("file.txt"), "base\ncommitted by worker\n").unwrap();
        run_git(&wt, &["add", "file.txt"]);
        run_git(
            &wt,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "--no-gpg-sign",
                "-qm",
                "worker change",
            ],
        );

        let mut reply = "done".to_string();
        finalize_subagent_worktree(&cfg, &wt, &base, &mut reply);
        assert!(wt.exists());
        assert!(reply.contains("committed by worker"));
        assert!(reply.contains("status:"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn requested_subagent_worktree_fails_outside_git_repository() {
        let root = std::env::temp_dir().join(format!(
            "folk-subagent-no-repo-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let cfg = Config {
            workdir: root.clone(),
            session_dir: Some(root.join("session")),
            ..Config::default()
        };
        assert!(create_subagent_worktree(&cfg, 1).is_err());
        let _ = fs::remove_dir_all(&root);
    }
}
