use crate::agent::plan::load_roles;
use crate::agent::prompt::subagent_system_prompt;
use crate::agent::runner::{one_line, run_agent_with_cancel};
use crate::agent::{AgentEvent, Config};
use crate::json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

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

fn create_subagent_worktree(cfg: &Config, seq: u64) -> Option<PathBuf> {
    let base_dir = cfg
        .session_dir
        .clone()
        .unwrap_or_else(|| std::env::temp_dir().join(format!("folk-wt-{}", std::process::id())));
    let wt_dir = base_dir.join(format!("wt-{seq}"));
    let in_git = Command::new("git")
        .arg("-C")
        .arg(&cfg.workdir)
        .args(["rev-parse", "--is-inside-work-tree"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !in_git {
        return None;
    }
    let _ = fs::create_dir_all(&base_dir);
    let added = Command::new("git")
        .arg("-C")
        .arg(&cfg.workdir)
        .args(["worktree", "add", "--detach"])
        .arg(&wt_dir)
        .arg("HEAD")
        .stdin(Stdio::null())
        .output();
    match added {
        Ok(o) if o.status.success() => Some(wt_dir),
        _ => None,
    }
}

fn finalize_subagent_worktree(cfg: &Config, wt_dir: &Path, reply: &mut String) {
    let status = Command::new("git")
        .arg("-C")
        .arg(wt_dir)
        .args(["status", "--short"])
        .stdin(Stdio::null())
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    if status.is_empty() {
        let _ = Command::new("git")
            .arg("-C")
            .arg(&cfg.workdir)
            .args(["worktree", "remove", "--force"])
            .arg(wt_dir)
            .stdin(Stdio::null())
            .output();
        let _ = Command::new("git")
            .arg("-C")
            .arg(&cfg.workdir)
            .args(["worktree", "prune"])
            .stdin(Stdio::null())
            .output();
    } else {
        let _ = Command::new("git")
            .arg("-C")
            .arg(wt_dir)
            .args(["add", "-N", "."])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let diff = Command::new("git")
            .arg("-C")
            .arg(wt_dir)
            .args(["diff", "HEAD"])
            .stdin(Stdio::null())
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_default();
        let capped_diff = crate::agent::bash::truncate_middle(&diff, 12_000, None);
        reply.push_str(&format!(
            "\n\n[worktree kept: {}]\nstatus:\n{}\n{}",
            wt_dir.display(),
            status,
            if capped_diff.trim().is_empty() {
                String::new()
            } else {
                format!("diff:\n{capped_diff}")
            }
        ));
    }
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
    static SUB_SEQ: AtomicU64 = AtomicU64::new(1);
    let seq = SUB_SEQ.fetch_add(1, Ordering::Relaxed);
    let purpose = load_roles()
        .into_iter()
        .find(|(n, _)| n == role)
        .map(|(_, p)| p)
        .unwrap_or_else(|| "complete the task independently".to_string());
    let mut sub = cfg.clone();
    sub.depth = cfg.depth + 1;
    // Cap subagents to a focused turn budget so a runaway child cannot burn
    // 50 turns and die empty-handed; the trailer nudges wrap-up at turn N-2.
    sub.max_turns = cfg.max_turns.clamp(1, 20);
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
        create_subagent_worktree(cfg, seq).map(|wt_dir| {
            sub.workdir = wt_dir.clone();
            wt_dir
        })
    } else {
        None
    };
    let sys = subagent_system_prompt(role, &purpose);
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
    if let Some(wt_dir) = created_wt {
        finalize_subagent_worktree(cfg, &wt_dir, &mut reply);
    }
    let (cin, cout) = *child_usage.lock().unwrap_or_else(|e| e.into_inner());
    (reply, cin, cout)
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
