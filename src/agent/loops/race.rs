use super::auto_deep::run_auto_loop;
use super::critic::{
    emit_loop, is_cancelled, last_user_goal, load_latest_messages, run_pass_with_stats,
    run_single_shot_text,
};
use super::git::{is_git_repo, TempWorktree};
use super::verify::resolve_verify_specs;
use super::LoopMode;
use crate::agent::bash::run_bash_streaming;
use crate::agent::transcript::write_transcript;
use crate::agent::{one_line, AgentEvent, AgentHooks, Config};
use crate::json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub(super) fn parse_exit_code(out: &str, is_err: bool) -> i32 {
    for line in out.lines().take(4) {
        if let Some(rest) = line.strip_prefix("exit code:") {
            if let Ok(code) = rest.trim().parse::<i32>() {
                return code;
            }
        }
    }
    if is_err {
        1
    } else {
        0
    }
}

pub(super) fn run_race_loop(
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
    let worker_slots = if crate::agent::is_local_url(&cfg.base_url) && cfg.server_slots >= 2 {
        crate::agent::subagent::worker_slot_ids(cfg.server_slots, cfg.slot_id, n)
    } else {
        vec![-1; n]
    };
    let results: Vec<(usize, String, String, Option<i32>, usize, usize, f64)> =
        std::thread::scope(|s| {
            let mut handles = Vec::new();
            for idx in 0..n {
                let wt_res = TempWorktree::create(&repo_root_canon, &base_dir, &format!("{idx}"));
                let mut wcfg = cfg.clone();
                wcfg.temperature = temps[idx % temps.len()];
                wcfg.loop_cfg.mode = LoopMode::Off;
                wcfg.depth = 1;
                wcfg.slot_id = worker_slots[idx];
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
                        let _verify_guard =
                            verify_lock_ref.lock().unwrap_or_else(|e| e.into_inner());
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
            (
                "content".into(),
                Value::str("You are a strict engineering judge selecting the best patch."),
            ),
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
                .trim_start_matches(|c: char| {
                    matches!(c, ' ' | '\t' | '—' | '–' | '-' | ':' | '.')
                });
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
            let _ = fs::write(
                cand_dir.join("candidates.json"),
                Value::Arr(entries).to_json(),
            );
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
        if let Err(err) = write_transcript(cfg, &saved) {
            on_event(&AgentEvent::Warning { message: err });
        }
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
