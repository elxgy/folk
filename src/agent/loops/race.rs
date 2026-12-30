use super::auto_deep::run_auto_loop;
use super::critic::{
    emit_loop, is_cancelled, last_user_goal, load_latest_messages, run_pass_with_stats,
    run_single_shot_text,
};
use super::git::{is_git_repo, TempWorktree};
use super::goal::worktree::capture_worktree_tree;
use super::verify::resolve_verify_specs;
use super::LoopMode;
use crate::agent::bash::{run_bash_streaming, truncate_middle};
use crate::agent::oracle::{run_oracle, OracleRequest};
use crate::agent::session::resolve_server_caps;
use crate::agent::transcript::write_transcript;
use crate::agent::{one_line, AgentEvent, AgentHooks, Config};
use crate::http::parse_base_url;
use crate::json::Value;
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::Duration;

const RACE_META_CAP: usize = 2 * 1024 * 1024;
const RACE_PATCH_CAP: usize = 16 * 1024 * 1024;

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

struct RaceCandidate {
    idx: usize,
    answer: String,
    diff: String,
    worker_error: Option<String>,
    check_code: Option<i32>,
    check_note: String,
    prompt_tokens: usize,
    completion_tokens: usize,
    best_tps: f64,
}

fn race_candidate_pool(results: &[RaceCandidate]) -> (Vec<&RaceCandidate>, bool) {
    let viable: Vec<&RaceCandidate> = results
        .iter()
        .filter(|candidate| candidate.worker_error.is_none())
        .collect();
    let any_checked = viable.iter().any(|candidate| candidate.check_code.is_some());
    let passing: Vec<&RaceCandidate> = viable
        .iter()
        .copied()
        .filter(|candidate| candidate.check_code == Some(0))
        .collect();
    let all_checks_failed = any_checked && passing.is_empty();
    let pool = if passing.is_empty() { viable } else { passing };
    (pool, all_checks_failed)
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

    // Resolve live server capabilities so worker concurrency & slots respect server_slots.
    let mut cfg_resolved = cfg.clone();
    if cfg_resolved.context_window == 0 || cfg_resolved.server_slots == 0 {
        let api_key = (!cfg.api_key.trim().is_empty()).then(|| cfg.api_key.trim().to_string());
        if let Ok(client) = parse_base_url(&cfg.base_url).map(|c| c.with_api_key(api_key)) {
            let (win, slots) = resolve_server_caps(&client, &cfg_resolved);
            if cfg_resolved.context_window == 0 {
                cfg_resolved.context_window = win;
            }
            if cfg_resolved.server_slots == 0 {
                cfg_resolved.server_slots = slots;
            }
        }
    }
    let cfg = &cfg_resolved;

    // Snapshot dirty working tree once so each detached worktree starts from the user's exact state.
    let mut root_cmd = Command::new("git");
    root_cmd
        .env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-C")
        .arg(&cfg.workdir)
        .args(["rev-parse", "--show-toplevel"]);
    let repo_root = crate::agent::bounded_output(&mut root_cmd, Duration::from_secs(5), RACE_META_CAP)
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
    let mut diff_cmd = Command::new("git");
    diff_cmd
        .env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-C")
        .arg(&repo_root_canon)
        .args(["diff", "--binary", "HEAD"]);
    let base_tracked_diff: Vec<u8> =
        crate::agent::bounded_output(&mut diff_cmd, Duration::from_secs(15), RACE_PATCH_CAP)
            .ok()
            .filter(|o| o.status.success())
            .map(|o| o.stdout)
            .unwrap_or_default();
    let mut untracked_cmd = Command::new("git");
    untracked_cmd
        .env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-C")
        .arg(&repo_root_canon)
        .args(["ls-files", "--others", "--exclude-standard", "-z"]);
    let base_untracked: Vec<String> =
        crate::agent::bounded_output(&mut untracked_cmd, Duration::from_secs(10), RACE_META_CAP)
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

    // Respect local server slot capacity so we never saturate GPU memory bandwidth
    // or thrash slot 0's warm KV cache on 1-4 slot local servers.
    let concurrency = if crate::agent::is_local_url(&cfg.base_url) && cfg.server_slots > 0 {
        crate::agent::subagent::subagent_concurrency(cfg.server_slots)
            .min(n)
            .max(1)
    } else {
        n
    };
    let worker_slots = if crate::agent::is_local_url(&cfg.base_url) && cfg.server_slots >= 2 {
        crate::agent::subagent::worker_slot_ids(cfg.server_slots, cfg.slot_id, concurrency)
    } else {
        vec![-1; concurrency]
    };

    let mode_detail = if concurrency < n {
        format!("running {n} worktree attempts ({concurrency} concurrent)…")
    } else {
        format!("running {n} parallel worktree attempts…")
    };
    emit_loop(on_event, LoopMode::Race, 1, n, mode_detail);

    let queue: Mutex<VecDeque<usize>> = Mutex::new((0..n).collect());
    let collected: Mutex<Vec<RaceCandidate>> = Mutex::new(Vec::new());
    let verify_lock = Mutex::new(());
    let queue_ref = &queue;
    let collected_ref = &collected;
    let verify_lock_ref = &verify_lock;
    let diff_bytes = base_tracked_diff.as_slice();
    let untracked_ref = base_untracked.as_slice();
    let root_ref = repo_root_canon.as_path();
    let sub_ref = rel_subdir.as_deref();

    std::thread::scope(|s| {
        for slot_idx in 0..concurrency {
            let assigned_slot = worker_slots[slot_idx];
            let base_dir_ref = &base_dir;
            let initial_ref = &initial;
            let cancel_ref = &cancel;
            let confirm_bash_ref = &confirm_bash;
            s.spawn(move || {
                loop {
                    if is_cancelled(cancel_ref) {
                        break;
                    }
                    let next_idx = queue_ref
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .pop_front();
                    let Some(idx) = next_idx else {
                        break;
                    };
                    let wt_res = TempWorktree::create(root_ref, base_dir_ref, &format!("{idx}"));
                    let mut wcfg = cfg.clone();
                    wcfg.temperature = temps[idx % temps.len()];
                    wcfg.loop_cfg.mode = LoopMode::Off;
                    wcfg.depth = 1;
                    wcfg.slot_id = assigned_slot;
                    wcfg.session_dir = None;

                    let cand = match wt_res {
                        Err(e) => RaceCandidate {
                            idx,
                            answer: format!("worktree error: {e}"),
                            diff: String::new(),
                            worker_error: Some(format!("worktree error: {e}")),
                            check_code: Some(1),
                            check_note: format!("worktree error: {e}"),
                            prompt_tokens: 0,
                            completion_tokens: 0,
                            best_tps: 0.0,
                        },
                        Ok(wt) => {
                            let base_prep: Result<String, String> = (|| {
                                if has_dirty_base {
                                    if !diff_bytes.is_empty() {
                                        let tmp_patch = wt.path.join(".folk-race-base.patch");
                                        fs::write(&tmp_patch, diff_bytes)
                                            .map_err(|e| format!("cannot stage base diff: {e}"))?;
                                        let mut apply = Command::new("git");
                                        apply
                                            .arg("-C")
                                            .arg(&wt.path)
                                            .args(["apply", "--allow-empty"])
                                            .arg(&tmp_patch);
                                        let applied = crate::agent::bounded_output(
                                            &mut apply,
                                            Duration::from_secs(15),
                                            RACE_META_CAP,
                                        )?;
                                        let _ = fs::remove_file(&tmp_patch);
                                        if !applied.status.success() {
                                            return Err(format!(
                                                "cannot apply dirty base to candidate worktree: {}",
                                                String::from_utf8_lossy(&applied.stderr).trim()
                                            ));
                                        }
                                    }
                                    for rel in untracked_ref {
                                        let src = root_ref.join(rel);
                                        let dst = wt.path.join(rel);
                                        if src.is_file() {
                                            if let Some(parent) = dst.parent() {
                                                fs::create_dir_all(parent)
                                                    .map_err(|e| format!("cannot copy base file: {e}"))?;
                                            }
                                            fs::copy(&src, &dst)
                                                .map_err(|e| format!("cannot copy base file: {e}"))?;
                                        }
                                    }
                                    let mut add_cmd = Command::new("git");
                                    add_cmd.arg("-C").arg(&wt.path).args(["add", "-A"]);
                                    let added = crate::agent::bounded_output(
                                        &mut add_cmd,
                                        Duration::from_secs(15),
                                        RACE_META_CAP,
                                    )?;
                                    if !added.status.success() {
                                        return Err("cannot stage dirty base".into());
                                    }
                                    let mut ci_cmd = Command::new("git");
                                    ci_cmd.arg("-C").arg(&wt.path).args([
                                        "-c",
                                        "user.name=folk",
                                        "-c",
                                        "user.email=folk@localhost",
                                        "-c",
                                        "commit.gpgsign=false",
                                        "commit",
                                        "--no-verify",
                                        "--allow-empty",
                                        "-m",
                                        "folk-race-base",
                                    ]);
                                    let committed = crate::agent::bounded_output(
                                        &mut ci_cmd,
                                        Duration::from_secs(15),
                                        RACE_META_CAP,
                                    )?;
                                    if !committed.status.success() {
                                        return Err("cannot commit dirty base".into());
                                    }
                                }
                                let mut head_cmd = Command::new("git");
                                head_cmd.arg("-C").arg(&wt.path).args(["rev-parse", "HEAD"]);
                                let head = crate::agent::bounded_output(
                                    &mut head_cmd,
                                    Duration::from_secs(5),
                                    RACE_META_CAP,
                                )?;
                                if !head.status.success() {
                                    return Err("cannot read candidate base HEAD".into());
                                }
                                Ok(String::from_utf8_lossy(&head.stdout).trim().to_string())
                            })();
                            let base_sha = match base_prep {
                                Ok(sha) => sha,
                                Err(err) => {
                                    collected_ref
                                        .lock()
                                        .unwrap_or_else(|e| e.into_inner())
                                        .push(RaceCandidate {
                                            idx,
                                            answer: format!("base setup error: {err}"),
                                            diff: String::new(),
                                            worker_error: Some(err.clone()),
                                            check_code: Some(1),
                                            check_note: err,
                                            prompt_tokens: 0,
                                            completion_tokens: 0,
                                            best_tps: 0.0,
                                        });
                                    continue;
                                }
                            };
                            wcfg.workdir = match sub_ref {
                                Some(sub) => wt.path.join(sub),
                                None => wt.path.clone(),
                            };
                            let cand_role = format!("candidate #{idx}");
                            let start_detail = if assigned_slot >= 0 {
                                format!("started [slot {assigned_slot}] [worktree]")
                            } else {
                                "started [worktree]".to_string()
                            };
                            on_event(&AgentEvent::SubagentProgress {
                                role: cand_role.clone(),
                                detail: start_detail,
                            });
                            let w_stats = Mutex::new((0usize, 0usize, 0.0f64));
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
                            let (run_result, _, final_txt) = run_pass_with_stats(
                                &wcfg,
                                initial_ref.clone(),
                                &on_worker,
                                AgentHooks {
                                    cancel: cancel_ref.clone(),
                                    confirm_bash: confirm_bash_ref.clone(),
                                    ..AgentHooks::default()
                                },
                            );
                            // Capture candidate tree via temporary index (includes committed, staged,
                            // unstaged, new, and binary changes without mutating git index).
                            let (diff, wt_changed, capture_err) =
                                match capture_worktree_tree(&wt.path, &base_sha) {
                                    Ok(tree_sha) => {
                                        let mut d_cmd = Command::new("git");
                                        d_cmd
                                            .env("GIT_OPTIONAL_LOCKS", "0")
                                            .arg("-C")
                                            .arg(&wt.path)
                                            .args(["diff", "--binary", &base_sha, &tree_sha]);
                                        let d_res = crate::agent::bounded_output(
                                            &mut d_cmd,
                                            Duration::from_secs(15),
                                            RACE_PATCH_CAP,
                                        );
                                        let mut n_cmd = Command::new("git");
                                        n_cmd
                                            .env("GIT_OPTIONAL_LOCKS", "0")
                                            .arg("-C")
                                            .arg(&wt.path)
                                            .args(["diff", "--name-only", "-z", &base_sha, &tree_sha]);
                                        let n_res = crate::agent::bounded_output(
                                            &mut n_cmd,
                                            Duration::from_secs(10),
                                            RACE_META_CAP,
                                        );
                                        match (d_res, n_res) {
                                            (Ok(d), Ok(n)) if d.status.success() && n.status.success() => (
                                                String::from_utf8_lossy(&d.stdout).to_string(),
                                                n.stdout
                                                    .split(|b| *b == 0)
                                                    .filter(|s| !s.is_empty())
                                                    .map(|s| String::from_utf8_lossy(s).into_owned())
                                                    .collect::<Vec<_>>(),
                                                None,
                                            ),
                                            (Err(e), _) | (_, Err(e)) => {
                                                (String::new(), Vec::new(), Some(e))
                                            }
                                            _ => (
                                                String::new(),
                                                Vec::new(),
                                                Some("cannot capture candidate diff".into()),
                                            ),
                                        }
                                    }
                                    Err(e) => (String::new(), Vec::new(), Some(e)),
                                };
                            let worker_error = run_result.err().or(capture_err);
                            let check_specs = if worker_error.is_none() {
                                resolve_verify_specs(&wcfg, &wt_changed)
                            } else {
                                Vec::new()
                            };
                            let mut check_note = worker_error
                                .as_ref()
                                .map(|err| format!("worker failed: {}", one_line(err, 500)))
                                .unwrap_or_default();
                            let check_code = if worker_error.is_some() || check_specs.is_empty() {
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
                                        cancel_ref.as_deref(),
                                        None,
                                        None,
                                    );
                                    let code = parse_exit_code(&out, is_err);
                                    if is_err || code != 0 {
                                        first_fail = Some(if code == 0 { 1 } else { code });
                                        check_note = format!(
                                            "{} failed (exit {}): {}",
                                            spec.label,
                                            first_fail.unwrap(),
                                            truncate_middle(&out, 1000, None)
                                        );
                                        break;
                                    }
                                }
                                Some(first_fail.unwrap_or(0))
                            };
                            let done_detail = match (&worker_error, check_code) {
                                (Some(err), _) => format!("failed: {}", one_line(err, 80)),
                                (None, Some(0)) => "verified (pass)".to_string(),
                                (None, Some(c)) => format!("check failed (exit {c})"),
                                (None, None) => "done".to_string(),
                            };
                            on_event(&AgentEvent::SubagentProgress {
                                role: cand_role,
                                detail: done_detail,
                            });
                            let (w_in, w_out, w_tps) =
                                *w_stats.lock().unwrap_or_else(|e| e.into_inner());
                            RaceCandidate {
                                idx,
                                answer: final_txt,
                                diff,
                                worker_error,
                                check_code,
                                check_note,
                                prompt_tokens: w_in,
                                completion_tokens: w_out,
                                best_tps: w_tps,
                            }
                        }
                    };
                    collected_ref
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push(cand);
                }
            });
        }
    });

    if is_cancelled(&cancel) {
        return Ok(());
    }
    let mut results = collected.into_inner().unwrap_or_else(|e| e.into_inner());
    results.sort_by_key(|c| c.idx);
    if results.is_empty() {
        return Err("all parallel race workers failed".to_string());
    }

    let (pool, all_checks_failed) = race_candidate_pool(&results);
    if pool.is_empty() {
        return Err("all parallel race workers failed".to_string());
    }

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
    let mut judge_prompt = format!(
        "User goal:\n{goal}\n\nPick the best candidate index (use the exact candidate number listed) based on correctness, completeness, edge cases, and clean diff quality. Reply starting with `WINNER: <idx> — <concise reason>`.\n\n"
    );
    for c in &pool {
        let chk = match c.check_code {
            Some(0) => "check=PASS",
            Some(_) => "check=FAIL",
            None => "check=NONE",
        };
        let d_short = truncate_middle(&c.diff, 6000, None);
        judge_prompt.push_str(&format!(
            "--- Candidate {} ({chk}) ---\nSummary: {}\n",
            c.idx,
            one_line(&c.answer, 800)
        ));
        if !c.check_note.trim().is_empty() {
            judge_prompt.push_str(&format!("Check output:\n{}\n", c.check_note));
        }
        if !d_short.trim().is_empty() {
            judge_prompt.push_str(&format!("Diff:\n{d_short}\n"));
        }
        judge_prompt.push('\n');
    }

    let has_any_diff = pool.iter().any(|c| !c.diff.trim().is_empty());
    let judge_reply = if cfg.oracle.is_enabled()
        && cfg.oracle.mode.eq_ignore_ascii_case("auto")
        && pool.len() >= 2
        && has_any_diff
    {
        let t0 = std::time::Instant::now();
        let req = OracleRequest {
            kind: "race-judge".to_string(),
            question: judge_prompt.clone(),
            files: Vec::new(),
            include_diff: false,
            model_label: cfg.oracle.model_display(),
        };
        match run_oracle(cfg, &req, cancel.as_deref()) {
            Ok(reply) if !reply.trim().is_empty() => {
                on_event(&AgentEvent::Oracle {
                    kind: "race-judge".to_string(),
                    model: req.model_label,
                    summary: reply.clone(),
                    elapsed_secs: t0.elapsed().as_secs(),
                });
                reply
            }
            _ => {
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
                match run_single_shot_text(cfg, &judge_msgs, 0.1, 2048, cancel.as_deref()) {
                    Ok(r) => r,
                    Err(e) if e == crate::http::CANCELLED_ERR => return Ok(()),
                    Err(_) => String::new(),
                }
            }
        }
    } else {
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
        match run_single_shot_text(cfg, &judge_msgs, 0.1, 2048, cancel.as_deref()) {
            Ok(r) => r,
            Err(e) if e == crate::http::CANCELLED_ERR => return Ok(()),
            Err(_) => String::new(),
        }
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
        .and_then(|id| pool.iter().copied().find(|r| r.idx == id))
        .unwrap_or(pool[0]);
    let winner_idx = picked.idx;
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
            for c in &results {
                let patch_file = if !c.diff.trim().is_empty() {
                    let pf = format!("candidate-{}.patch", c.idx);
                    let _ = fs::write(cand_dir.join(&pf), &c.diff);
                    Some(pf)
                } else {
                    None
                };
                let mut obj = vec![
                    ("idx".into(), Value::Num(c.idx as f64)),
                    ("winner".into(), Value::Bool(c.idx == winner_idx)),
                    (
                        "summary".into(),
                        Value::str(one_line(
                            c.worker_error.as_deref().unwrap_or(&c.answer),
                            240,
                        )),
                    ),
                ];
                if let Some(code) = c.check_code {
                    obj.push(("check_code".into(), Value::Num(code as f64)));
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

    // Never auto-apply a broken patch when static checks ran and EVERY candidate failed;
    // keep the user's live working tree clean and let them inspect candidates in Changes.
    let skipped_broken_apply = all_checks_failed && !picked.diff.trim().is_empty();
    if !skipped_broken_apply && !picked.diff.trim().is_empty() {
        let patch_path = base_dir.join(format!("race-candidate-{winner_idx}.patch"));
        let _ = fs::create_dir_all(&base_dir);
        let _ = fs::write(&patch_path, &picked.diff);
        let ckpt_ok = if let Some(sd) = cfg.session_dir.as_deref() {
            crate::snapshots::checkpoint(&repo_root_canon, sd, "before apply parallel winner")
                .is_ok()
        } else {
            true
        };
        let mut check_cmd = Command::new("git");
        check_cmd
            .arg("-C")
            .arg(&repo_root_canon)
            .args(["apply", "--check"])
            .arg(&patch_path);
        let check_ok = ckpt_ok
            && crate::agent::bounded_output(&mut check_cmd, Duration::from_secs(15), RACE_META_CAP)
                .map(|o| o.status.success())
                .unwrap_or(false);
        let applied = if check_ok {
            let mut apply_cmd = Command::new("git");
            apply_cmd
                .arg("-C")
                .arg(&repo_root_canon)
                .arg("apply")
                .arg(&patch_path);
            crate::agent::bounded_output(&mut apply_cmd, Duration::from_secs(15), RACE_META_CAP)
                .map(|o| o.status.success())
                .unwrap_or(false)
        } else {
            false
        };
        if applied {
            let _ = fs::remove_file(&patch_path);
        } else {
            apply_err = Some(patch_path);
        }
    }

    let mut final_text = if picked.answer.trim().is_empty() {
        judge_reply.clone()
    } else {
        picked.answer.clone()
    };
    if skipped_broken_apply {
        final_text.push_str(&format!(
            "\n\n> **Not applied:** all {n} parallel candidates failed static checks (closest was candidate #{winner_idx}). Your working tree was left clean; inspect patches in **Changes › Race candidates**."
        ));
    } else if let Some(ref saved_patch) = apply_err {
        final_text.push_str(&format!(
            "\n\n[warning: winning candidate #{winner_idx} patch could not be applied cleanly to the working tree; saved to {}]",
            saved_patch.display()
        ));
    }
    let chk_note = match picked.check_code {
        Some(0) => " · verified".to_string(),
        Some(c) => format!(" · check exit {c}"),
        None => " · unverified".to_string(),
    };
    let apply_note = if skipped_broken_apply {
        " · not applied (checks failed)"
    } else if apply_err.is_some() {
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
    let (ctx_now, breakdown) = if cfg.session_dir.is_some() {
        let mut saved = load_latest_messages(cfg, &initial);
        saved.push(Value::obj(vec![
            ("role".into(), Value::str("assistant")),
            ("reasoning_content".into(), Value::str(race_summary)),
            ("content".into(), Value::str(final_text.clone())),
        ]));
        let est = crate::agent::estimate_tokens(&saved);
        let bd = crate::agent::wire_context_breakdown(&saved, 0);
        write_transcript(cfg, &saved)?;
        (est, bd)
    } else {
        (
            crate::agent::estimate_tokens(&initial),
            crate::agent::wire_context_breakdown(&initial, 0),
        )
    };
    let total_in: usize = results.iter().map(|r| r.prompt_tokens).sum();
    let total_out: usize = results.iter().map(|r| r.completion_tokens).sum();
    let best_tps: f64 = results.iter().map(|r| r.best_tps).fold(0.0, f64::max);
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
        context_measured: false,
        last_prompt_tokens: None,
        breakdown,
        prompt_tokens: total_in,
        completion_tokens: total_out,
        elapsed_secs: race_started.elapsed().as_secs(),
        timings: crate::agent::TurnTimings {
            predicted_per_second: best_tps,
            ..Default::default()
        },
    });
    on_event(&AgentEvent::Final { text: final_text });
    if skipped_broken_apply {
        return Err("Parallel race failed: all checked candidates failed verification".into());
    }
    if let Some(saved_patch) = apply_err {
        return Err(format!(
            "Parallel race patch could not be applied cleanly (saved to {})",
            saved_patch.display()
        ));
    }
    Ok(())
}
