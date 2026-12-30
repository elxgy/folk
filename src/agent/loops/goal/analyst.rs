//! Phase 0 acceptance-criteria freezing, tool-using Implementation Analyst,
//! and strategic Oracle consultations for `/goal`.
use super::super::critic::run_single_shot_text;
use super::super::git::{content_fingerprint, git_dirty_fingerprint};
use super::{CriterionStatus, GoalCriterion, GoalState};
use crate::agent::oracle::{run_oracle, OracleRequest};
use crate::agent::repomap::build_repo_map;
use crate::agent::subagent::worker_slot_ids;
use crate::agent::{run_agent_with_hooks, AgentEvent, AgentHooks, Config};
use crate::json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Clone, Debug, Default)]
pub struct ContractDraft {
    pub criteria: Vec<GoalCriterion>,
    pub steps: Vec<String>,
    pub used_oracle: bool,
}

#[derive(Clone, Debug)]
pub struct AnalystVerdict {
    pub passed: bool,
    pub updated_criteria: Vec<GoalCriterion>,
    pub gaps: Vec<String>,
    pub raw_report: String,
}

fn canonical_workspace_path(workdir: &Path, path: &str) -> Option<PathBuf> {
    let path = Path::new(path.trim());
    if path.as_os_str().is_empty() {
        return None;
    }
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        workdir.join(path)
    };
    path.canonicalize().ok()
}

fn read_matches_changed_file(
    workdir: &Path,
    changed_files: &[String],
    command: &str,
    output: &str,
) -> bool {
    let Some(read_target) = command
        .strip_prefix("read ")
        .and_then(|rest| rest.rsplit_once(':'))
        .and_then(|(path, line)| line.parse::<usize>().ok().map(|_| path.trim()))
    else {
        return false;
    };
    let Some(read_path) = canonical_workspace_path(workdir, read_target) else {
        return false;
    };
    let inspected_lines = output
        .lines()
        .skip(1)
        .filter(|line| line.starts_with("L"))
        .count();
    if inspected_lines == 0 {
        return false;
    }
    changed_files.iter().any(|changed| {
        canonical_workspace_path(workdir, changed)
            .is_some_and(|changed_path| changed_path == read_path)
    })
}

/// Ask Oracle if allowed (`mode == "auto"`, or user approves via `confirm_oracle`
/// when `mode == "confirm"`). Emits `AgentEvent::Oracle` on success.
pub fn maybe_consult_oracle(
    cfg: &Config,
    use_oracle: bool,
    kind: &str,
    question: String,
    files: Vec<String>,
    include_diff: bool,
    cancel: &Option<Arc<AtomicBool>>,
    confirm_oracle: &Option<Arc<dyn Fn(OracleRequest) -> bool + Send + Sync>>,
    on_event: &(dyn Fn(&AgentEvent) + Sync),
) -> Option<String> {
    if !use_oracle || !cfg.oracle.is_enabled() {
        return None;
    }
    if cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed)) {
        return None;
    }
    let model_label = cfg.oracle.model_display();
    let req = OracleRequest {
        kind: kind.to_string(),
        question,
        files,
        include_diff,
        model_label: model_label.clone(),
    };
    if cfg.oracle.mode.eq_ignore_ascii_case("confirm") {
        let approved = confirm_oracle
            .as_ref()
            .map(|cb| cb(req.clone()))
            .unwrap_or(false);
        if !approved {
            return None;
        }
    }
    let t0 = Instant::now();
    match run_oracle(cfg, &req, cancel.as_deref()) {
        Ok(reply) if !reply.trim().is_empty() => {
            on_event(&AgentEvent::Oracle {
                kind: kind.to_string(),
                model: model_label,
                summary: reply.clone(),
                elapsed_secs: t0.elapsed().as_secs(),
            });
            Some(reply)
        }
        _ => None,
    }
}

fn read_manifest_context(workdir: &Path) -> String {
    let mut out = String::new();
    for fname in [
        "Cargo.toml",
        "package.json",
        "pyproject.toml",
        "go.mod",
        "Makefile",
        "justfile",
    ] {
        let p = workdir.join(fname);
        if let Ok(raw) = fs::read_to_string(&p) {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            let snippet: String = trimmed.chars().take(650).collect();
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&format!("--- {fname} ---\n{snippet}\n"));
            if out.chars().count() >= 1400 {
                break;
            }
        }
    }
    out
}

/// Phase 0: Turn the user's free-form objective into frozen, verifiable Acceptance Criteria
/// (`C1..Cn`) and ordered implementation milestones. Grounded in the real repo map and project
/// manifests; uses Oracle when enabled and falls back seamlessly to the local model.
pub fn draft_goal_contract(
    work_cfg: &Config,
    objective: &str,
    check_cmd: &str,
    use_oracle: bool,
    cancel: &Option<Arc<AtomicBool>>,
    confirm_oracle: &Option<Arc<dyn Fn(OracleRequest) -> bool + Send + Sync>>,
    on_event: &(dyn Fn(&AgentEvent) + Sync),
) -> ContractDraft {
    let repo_outline = build_repo_map(&work_cfg.workdir, None, None, 60);
    let manifests = read_manifest_context(&work_cfg.workdir);
    let manifest_block = if manifests.is_empty() {
        String::new()
    } else {
        format!("\nProject manifests:\n{manifests}\n")
    };
    let check_note = if check_cmd.trim().is_empty() {
        "Auto-detected tests / static checks (plus real implementation verification)".to_string()
    } else {
        check_cmd.trim().to_string()
    };
    let prompt = format!(
        "You are defining the frozen verification contract and execution milestones for an autonomous coding goal.\n\n\
         Goal:\n{objective}\n\n\
         Check command: {check_note}\n\n\
         Workspace map (real files and symbols — ground every criterion in this codebase):\n{repo_outline}\n\
         {manifest_block}\n\
         Produce TWO concise sections in this EXACT plain-text format (no markdown code fences):\n\n\
         CRITERIA:\n\
         C1: <specific, observable behavioral/architectural acceptance criterion>\n\
         C2: <...>\n\
         (3 to 6 concrete criteria; cover end-to-end wiring, edge cases, tests/verification, and zero stubs — NOT just 'code compiles')\n\n\
         STEPS:\n\
         1. <concrete implementation milestone>\n\
         2. <...>\n\
         (3 to 8 ordered milestones)"
    );

    if let Some(reply) = maybe_consult_oracle(
        work_cfg,
        use_oracle,
        "goal-plan",
        prompt.clone(),
        Vec::new(),
        false,
        cancel,
        confirm_oracle,
        on_event,
    ) {
        let mut draft = parse_contract_output(&reply, objective);
        draft.used_oracle = true;
        return draft;
    }

    let sys = Value::obj(vec![
        ("role".into(), Value::str("system")),
        (
            "content".into(),
            Value::str(
                "You are a precise staff engineer defining clear, observable acceptance criteria and milestones before coding begins.",
            ),
        ),
    ]);
    let user = Value::obj(vec![
        ("role".into(), Value::str("user")),
        ("content".into(), Value::str(prompt)),
    ]);
    let reply = run_single_shot_text(work_cfg, &[sys, user], 0.2, 2048, cancel.as_deref())
        .unwrap_or_default();
    parse_contract_output(&reply, objective)
}

pub fn parse_contract_output(raw: &str, objective: &str) -> ContractDraft {
    let mut criteria: Vec<GoalCriterion> = Vec::new();
    let mut steps: Vec<String> = Vec::new();
    #[derive(PartialEq)]
    enum Sec {
        None,
        Criteria,
        Steps,
    }
    let mut sec = Sec::None;
    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        let up = t
            .trim_start_matches('#')
            .trim()
            .trim_matches('*')
            .to_ascii_uppercase();
        if up.starts_with("CRITERIA") || up.starts_with("ACCEPTANCE CRITERIA") {
            sec = Sec::Criteria;
            continue;
        }
        if up.starts_with("STEPS") || up.starts_with("MILESTONES") || up.starts_with("PLAN") {
            sec = Sec::Steps;
            continue;
        }
        let cleaned = t
            .trim_start_matches(|c: char| matches!(c, '-' | '*' | '•'))
            .trim();
        if cleaned.is_empty() {
            continue;
        }
        match sec {
            Sec::Criteria => {
                let body = strip_criterion_prefix(cleaned);
                if !body.is_empty() && criteria.len() < 8 {
                    let id = format!("C{}", criteria.len() + 1);
                    criteria.push(GoalCriterion {
                        id,
                        text: body.to_string(),
                        status: CriterionStatus::Pending,
                        evidence: String::new(),
                    });
                }
            }
            Sec::Steps => {
                let body = strip_number_prefix(cleaned);
                if !body.is_empty() && steps.len() < 10 {
                    steps.push(body.to_string());
                }
            }
            Sec::None => {
                // Opportunistically capture explicit `C1: ...` lines even without header.
                if let Some((cid, rest)) = cleaned.split_once(':') {
                    let cid_t = cid.trim().trim_matches(['[', ']']);
                    if cid_t.starts_with('C')
                        && cid_t.len() <= 3
                        && cid_t[1..].chars().all(|c| c.is_ascii_digit())
                        && !rest.trim().is_empty()
                        && criteria.len() < 8
                    {
                        let id = format!("C{}", criteria.len() + 1);
                        criteria.push(GoalCriterion {
                            id,
                            text: rest.trim().to_string(),
                            status: CriterionStatus::Pending,
                            evidence: String::new(),
                        });
                    }
                }
            }
        }
    }
    if criteria.is_empty() {
        criteria.push(GoalCriterion {
            id: "C1".to_string(),
            text: objective.trim().to_string(),
            status: CriterionStatus::Pending,
            evidence: String::new(),
        });
    }
    if steps.is_empty() {
        steps = criteria
            .iter()
            .map(|c| format!("Implement and verify: {}", c.text))
            .collect();
    }
    ContractDraft {
        criteria,
        steps,
        used_oracle: false,
    }
}

fn strip_criterion_prefix(s: &str) -> &str {
    let s = s.trim();
    if let Some((head, rest)) = s.split_once(':') {
        let h = head.trim().trim_matches(['[', ']', '*']);
        if (h.starts_with('C') || h.starts_with('c'))
            && h.len() <= 4
            && h[1..].chars().all(|c| c.is_ascii_digit())
        {
            return rest.trim();
        }
    }
    strip_number_prefix(s)
}

fn strip_number_prefix(s: &str) -> &str {
    let s = s.trim();
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i > 0 && i < bytes.len() && matches!(bytes[i], b'.' | b')' | b':') {
        s[i + 1..].trim()
    } else {
        s
    }
}

/// Run the fresh-context, read-only, tool-using Implementation Analyst inside `wt-goal`.
#[allow(clippy::too_many_arguments)]
pub fn run_implementation_analyst(
    work_cfg: &Config,
    state: &GoalState,
    changed_files: &[String],
    change_summary: &str,
    check_report: &str,
    window: usize,
    cancel: &Option<Arc<AtomicBool>>,
    on_event: &(dyn Fn(&AgentEvent) + Sync),
) -> Result<AnalystVerdict, String> {
    let mut analyst_cfg = work_cfg.clone();
    analyst_cfg.inspection_only = true;
    analyst_cfg.no_web = true;
    analyst_cfg.depth = 1;
    analyst_cfg.context_window = window;
    analyst_cfg.session_dir = None;
    if crate::agent::is_local_url(&work_cfg.base_url) && work_cfg.server_slots >= 2 {
        analyst_cfg.slot_id = worker_slot_ids(work_cfg.server_slots, work_cfg.slot_id, 1)[0];
    }

    let before_sig = content_fingerprint(&git_dirty_fingerprint(&work_cfg.workdir));
    let criteria_block = state
        .criteria
        .iter()
        .map(|c| format!("- {}: {}", c.id, c.text))
        .collect::<Vec<_>>()
        .join("\n");

    let sys = Value::obj(vec![
        ("role".into(), Value::str("system")),
        (
            "content".into(),
            Value::str(
                "You are a strict, independent Implementation Analyst verifying whether a coding goal is TRULY complete.\n\
                 You have read-only inspection tools (`repo_map`, `context_prune`). NEVER modify, create, or delete workspace files.\n\
                 Static compilation alone is NEVER enough to pass. You MUST actively read the actual changed files and their callers using repo_map mode read:\n\
                 1. Verify EVERY acceptance criterion against the real implementation.\n\
                 2. Hunt for stubs (`todo!`, `unimplemented!`, dummy/hardcoded returns), unwired functions, swallowed errors, missing edge cases, or broken callers.\n\
                 3. Check mechanical results against the implementation. Flag missing behavioral evidence.\n\
                 4. Do NOT trust claims without checking the code yourself. Every PASS must cite real `file:line` or command output evidence.\n\n\
                 When finished, output ONLY your structured audit in this exact format:\n\
                 CRITERION C1: PASS | <exact file:line or command proof>\n\
                 CRITERION C2: FAIL | <concrete bug, missing wiring, or gap with file:line>\n\
                 ...\n\
                 GAPS:\n\
                 - <concrete actionable fix #1 (omit or write 'none' if all pass)>\n\
                 VERDICT: PASS   (or VERDICT: FAIL)",
            ),
        ),
    ]);
    let user = Value::obj(vec![
        ("role".into(), Value::str("user")),
        (
            "content".into(),
            Value::str(format!(
                "Goal objective:\n{}\n\n\
                 Frozen acceptance criteria to grade:\n{criteria_block}\n\n\
                 Workspace changes (`git status` / `git diff --stat HEAD`):\n{}\n\n\
                 Mechanical check output:\n{}\n\n\
                 Inspect the actual implementation in the workspace now and grade every criterion.",
                state.objective,
                if change_summary.trim().is_empty() {
                    "(no modified files detected)"
                } else {
                    change_summary
                },
                if check_report.trim().is_empty() {
                    "(no mechanical check configured)"
                } else {
                    check_report
                }
            )),
        ),
    ]);

    on_event(&AgentEvent::SubagentProgress {
        role: "analyst".to_string(),
        detail: "started: inspecting implementation against acceptance criteria".to_string(),
    });
    let final_text: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));
    let tool_calls: Arc<AtomicUsize> = Arc::new(AtomicUsize::new(0));
    let inspected_changed: Arc<AtomicBool> = Arc::new(AtomicBool::new(false));
    let sink = final_text.clone();
    let tc_ref = tool_calls.clone();
    let ic_ref = inspected_changed.clone();
    let pending_read: Mutex<Option<String>> = Mutex::new(None);
    let on_child = |ev: &AgentEvent| match ev {
        AgentEvent::ToolCall { name, command, .. } => {
            if name == "repo_map" && command.starts_with("read ") {
                if let Ok(mut g) = pending_read.lock() {
                    *g = Some(command.clone());
                }
            } else if let Ok(mut g) = pending_read.lock() {
                *g = None;
            }
            on_event(&AgentEvent::SubagentProgress {
                role: "analyst".to_string(),
                detail: format!("{name}: {}", crate::agent::one_line(command, 90)),
            });
        }
        AgentEvent::ToolResult { output, .. } => {
            let command = pending_read.lock().ok().and_then(|mut g| g.take());
            if let Some(command) = command {
                if output.lines().skip(1).any(|line| line.starts_with("L"))
                    && !output.starts_with("error:")
                {
                    tc_ref.fetch_add(1, Ordering::Relaxed);
                }
                if read_matches_changed_file(&analyst_cfg.workdir, &changed_files, &command, output)
                {
                    ic_ref.store(true, Ordering::Relaxed);
                }
            }
        }
        AgentEvent::Final { text } => {
            if let Ok(mut g) = sink.lock() {
                *g = text.clone();
            }
            on_event(&AgentEvent::SubagentProgress {
                role: "analyst".to_string(),
                detail: "done".to_string(),
            });
        }
        AgentEvent::Error { message } => {
            on_event(&AgentEvent::SubagentProgress {
                role: "analyst".to_string(),
                detail: format!("error: {}", crate::agent::one_line(message, 90)),
            });
        }
        _ => {}
    };
    let hooks = AgentHooks {
        cancel: cancel.clone(),
        ..AgentHooks::default()
    };
    run_agent_with_hooks(&analyst_cfg, vec![sys, user], &on_child, hooks)?;
    let raw = final_text.lock().map(|g| g.clone()).unwrap_or_default();
    let mut verdict = parse_analyst_verdict(&raw, &state.criteria);

    // Anti-rubber-stamp guard #1: analyst must actually inspect changed files before passing
    // whenever workspace edits exist.
    let has_changes = !changed_files.is_empty()
        || (!change_summary.trim().is_empty()
            && !change_summary.contains("no modified files detected"));
    if verdict.passed
        && has_changes
        && (tool_calls.load(Ordering::Relaxed) == 0
            || (!changed_files.is_empty() && !inspected_changed.load(Ordering::Relaxed)))
    {
        verdict.passed = false;
        for c in &mut verdict.updated_criteria {
            c.status = CriterionStatus::Fail;
            c.evidence = "analyst did not inspect changed workspace files".to_string();
        }
        verdict.gaps.push(
            "Implementation analyst marked PASS without inspecting any files or running checks"
                .to_string(),
        );
    }

    // Read-only integrity guard #2: detect if the analyst unexpectedly mutated files in wt-goal.
    let after_sig = content_fingerprint(&git_dirty_fingerprint(&work_cfg.workdir));
    if after_sig != before_sig {
        verdict.passed = false;
        verdict.gaps.push(
            "Implementation analyst modified workspace files during read-only audit; inspect and re-verify"
                .to_string(),
        );
    }

    Ok(verdict)
}

/// Optional Oracle final verification audit (read-only) once the local analyst passes.
pub fn run_oracle_final_audit(
    work_cfg: &Config,
    state: &GoalState,
    local_verdict: &AnalystVerdict,
    change_summary: &str,
    check_report: &str,
    use_oracle: bool,
    cancel: &Option<Arc<AtomicBool>>,
    confirm_oracle: &Option<Arc<dyn Fn(OracleRequest) -> bool + Send + Sync>>,
    on_event: &(dyn Fn(&AgentEvent) + Sync),
) -> Option<AnalystVerdict> {
    let criteria_block = state
        .criteria
        .iter()
        .map(|c| format!("- {}: {}", c.id, c.text))
        .collect::<Vec<_>>()
        .join("\n");
    let question = format!(
        "Perform a strict, independent read-only final implementation audit for this coding goal.\n\n\
         Goal:\n{}\n\n\
         Frozen acceptance criteria:\n{criteria_block}\n\n\
         Changed files summary:\n{change_summary}\n\n\
         Mechanical checks:\n{check_report}\n\n\
         Local analyst report:\n{}\n\n\
         Inspect the real code and diff carefully for subtle bugs, missing edge cases, unwired paths, or regressions.\n\
         Respond in this exact format:\n\
         CRITERION C1: PASS | <file:line evidence>\n\
         ...\n\
         GAPS:\n\
         - <only concrete defects; write 'none' if truly complete>\n\
         VERDICT: PASS  (or VERDICT: FAIL)",
        state.objective, local_verdict.raw_report
    );
    let reply = maybe_consult_oracle(
        work_cfg,
        use_oracle,
        "goal-audit",
        question,
        Vec::new(),
        true,
        cancel,
        confirm_oracle,
        on_event,
    )?;
    Some(parse_analyst_verdict(&reply, &state.criteria))
}

/// Strict anti-rubber-stamp verdict parser:
/// Every frozen criterion MUST receive an explicit PASS with non-empty evidence;
/// any FAIL, ungraded criterion, or concrete gap forces `passed = false`.
pub fn parse_analyst_verdict(raw: &str, existing: &[GoalCriterion]) -> AnalystVerdict {
    let mut updated: Vec<GoalCriterion> = existing.to_vec();
    let mut graded_ids: Vec<String> = Vec::new();
    let mut gaps: Vec<String> = Vec::new();
    let mut explicit_verdict: Option<bool> = None;
    let mut in_gaps = false;

    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        let up = t.to_ascii_uppercase();
        if up.starts_with("VERDICT:") {
            in_gaps = false;
            let val = up["VERDICT:".len()..].trim();
            if val.starts_with("PASS") || val.starts_with("LGTM") {
                explicit_verdict = Some(true);
            } else if val.starts_with("FAIL") {
                explicit_verdict = Some(false);
            }
            continue;
        }
        if up.starts_with("GAPS:") || up == "GAPS" {
            in_gaps = true;
            let rest = t.split_once(':').map(|(_, r)| r.trim()).unwrap_or("");
            if !rest.is_empty() && !rest.eq_ignore_ascii_case("none") && rest != "-" {
                gaps.push(rest.to_string());
            }
            continue;
        }
        if let Some((cid, status, evidence)) = parse_criterion_line(t) {
            in_gaps = false;
            if let Some(slot) = updated.iter_mut().find(|c| c.id.eq_ignore_ascii_case(&cid)) {
                let has_proof = !is_trivial_evidence(&evidence);
                if status == CriterionStatus::Pass && !has_proof {
                    slot.status = CriterionStatus::Fail;
                    slot.evidence = "missing concrete file:line or command evidence".to_string();
                    gaps.push(format!(
                        "{}: analyst marked PASS without concrete file:line or command evidence",
                        slot.id
                    ));
                } else {
                    slot.status = status;
                    slot.evidence = evidence;
                    if status == CriterionStatus::Fail {
                        gaps.push(format!("{}: {}", slot.id, slot.evidence));
                    }
                }
                if !graded_ids.iter().any(|g| g.eq_ignore_ascii_case(&slot.id)) {
                    graded_ids.push(slot.id.clone());
                }
            }
            continue;
        }
        if in_gaps {
            let item = t
                .trim_start_matches(|c: char| matches!(c, '-' | '*' | '•'))
                .trim();
            if !item.is_empty()
                && !item.eq_ignore_ascii_case("none")
                && !item.eq_ignore_ascii_case("no gaps")
                && !item.eq_ignore_ascii_case("n/a")
            {
                gaps.push(item.to_string());
            }
        }
    }

    // Every frozen criterion MUST be freshly verified in this audit so rubber-stamping
    // or regressions on previously-passing criteria can never slip through.
    for c in &mut updated {
        if !graded_ids.iter().any(|g| g.eq_ignore_ascii_case(&c.id)) {
            c.status = CriterionStatus::Fail;
            c.evidence = "not explicitly verified by analyst".to_string();
            gaps.push(format!("{}: not explicitly verified ({})", c.id, c.text));
        }
    }

    let all_pass = !updated.is_empty() && updated.iter().all(|c| c.status == CriterionStatus::Pass);
    let passed = all_pass && gaps.is_empty() && explicit_verdict != Some(false);
    if !passed && gaps.is_empty() {
        let excerpt = crate::agent::one_line(raw, 220);
        if !excerpt.is_empty() {
            gaps.push(excerpt);
        } else {
            gaps.push(
                "Implementation analyst returned an empty or inconclusive verdict.".to_string(),
            );
        }
    }

    AnalystVerdict {
        passed,
        updated_criteria: updated,
        gaps,
        raw_report: raw.trim().to_string(),
    }
}

fn is_trivial_evidence(raw: &str) -> bool {
    let trimmed = raw
        .trim()
        .trim_matches(|c: char| matches!(c, '.' | '!' | '-' | '_' | '`' | '\'' | '"'));
    if trimmed.len() < 4 {
        return true;
    }
    let low = trimmed.to_ascii_lowercase();
    matches!(
        low.as_str(),
        "ok" | "done"
            | "yes"
            | "pass"
            | "passed"
            | "lgtm"
            | "good"
            | "looks good"
            | "verified"
            | "checked"
            | "complete"
            | "completed"
            | "implemented"
            | "implemented cleanly"
            | "works"
            | "all good"
            | "n/a"
            | "none"
    )
}

fn parse_criterion_line(line: &str) -> Option<(String, CriterionStatus, String)> {
    let cleaned = line
        .trim_start_matches(|c: char| matches!(c, '-' | '*' | '•' | ' '))
        .trim();
    // Accept:
    //   "CRITERION C1: PASS | evidence"
    //   "C1: PASS | evidence"
    //   "PASS [C1] evidence"
    let after_kw = cleaned
        .strip_prefix("CRITERION ")
        .or_else(|| cleaned.strip_prefix("Criterion "))
        .or_else(|| cleaned.strip_prefix("criterion "))
        .unwrap_or(cleaned)
        .trim();

    if let Some((lhs, rhs)) = after_kw.split_once(':') {
        let cid = lhs.trim().trim_matches(['[', ']', '*']).to_string();
        if (cid.starts_with('C') || cid.starts_with('c'))
            && cid.len() <= 4
            && cid[1..].chars().all(|c| c.is_ascii_digit())
        {
            let rhs_t = rhs.trim();
            let rhs_up = rhs_t.to_ascii_uppercase();
            let (status, rest) = if rhs_up.starts_with("PASS") {
                (CriterionStatus::Pass, rhs_t[4..].trim())
            } else if rhs_up.starts_with("FAIL") {
                (CriterionStatus::Fail, rhs_t[4..].trim())
            } else {
                return None;
            };
            let ev = rest
                .trim_start_matches(|c: char| matches!(c, '|' | '-' | ':' | '—' | '–'))
                .trim()
                .to_string();
            return Some((cid.to_ascii_uppercase(), status, ev));
        }
    }
    None
}

#[cfg(test)]
mod analyst_inspection_tests {
    use super::*;

    #[test]
    fn analyst_requires_a_real_read_of_the_exact_changed_file() {
        let root = std::env::temp_dir().join(format!("folk-analyst-paths-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("src/a")).unwrap();
        fs::create_dir_all(root.join("src/b")).unwrap();
        fs::write(root.join("src/a/main.rs"), "pub fn changed() {}\n").unwrap();
        fs::write(root.join("src/b/main.rs"), "pub fn other() {}\n").unwrap();
        let files = vec!["src/a/main.rs".to_string()];
        let read = "read src/b/main.rs:1";
        assert!(!read_matches_changed_file(
            &root,
            &files,
            read,
            "src/b/main.rs (line 1)\nL1: pub fn other() {}"
        ));
        assert!(!read_matches_changed_file(
            &root,
            &files,
            "read src/a/main.rs:99",
            "src/a/main.rs (line 99)"
        ));
        assert!(read_matches_changed_file(
            &root,
            &files,
            "read src/a/main.rs:1",
            "src/a/main.rs (line 1)\nL1: pub fn changed() {}"
        ));
        let _ = fs::remove_dir_all(root);
    }
}
