//! Unbounded, fresh-context, implementation-verified `/goal` engine.
//! Runs in an isolated git worktree (`<session_dir>/wt-goal`), freezes acceptance
//! criteria upfront (optionally via Oracle), rolls fresh contexts to prevent rot,
//! verifies real implementation quality via a read-only tool-using Implementation
//! Analyst (plus optional Oracle audit & deadlock unblock), and persists progress
//! atomically to `<session_dir>/goal.json`.
pub mod analyst;
pub mod worktree;

use super::critic::{is_cancelled, run_pass_with_stats_opts};
use super::git::{changed_files_between_maps, git_dirty_fingerprint, DirtyMap};
use super::race::parse_exit_code;
use super::verify::resolve_verify_specs;
use super::LoopMode;
use crate::agent::bash::{run_bash_streaming, truncate_middle};
use crate::agent::plan::{load_plan, save_plan};
use crate::agent::prompt::system_message_with_options;
use crate::agent::session::resolve_server_caps;
use crate::agent::transcript::write_transcript;
use crate::agent::{one_line, user_message, AgentEvent, AgentHooks, Config};
use crate::http::parse_base_url;
use crate::json::{self, Value};
use analyst::{
    draft_goal_contract, maybe_consult_oracle, run_implementation_analyst, run_oracle_final_audit,
};
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use worktree::{prepare_goal_worktree, worktree_change_summary};

pub use worktree::{
    apply_goal_worktree, read_goal_worktree_patch, remove_goal_worktree, GOAL_WORKTREE_NAME,
};

const GOAL_PASS_TURNS: usize = 25;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CriterionStatus {
    Pending,
    Pass,
    Fail,
}

impl CriterionStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            CriterionStatus::Pending => "pending",
            CriterionStatus::Pass => "pass",
            CriterionStatus::Fail => "fail",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "pass" | "passed" | "done" | "ok" => CriterionStatus::Pass,
            "fail" | "failed" => CriterionStatus::Fail,
            _ => CriterionStatus::Pending,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoalCriterion {
    pub id: String,
    pub text: String,
    pub status: CriterionStatus,
    pub evidence: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoalStatus {
    Running,
    Achieved,
    Paused,
    Blocked,
    Applied,
}

impl GoalStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            GoalStatus::Running => "running",
            GoalStatus::Achieved => "achieved",
            GoalStatus::Paused => "paused",
            GoalStatus::Blocked => "blocked",
            GoalStatus::Applied => "applied",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "running" => GoalStatus::Running,
            "achieved" => GoalStatus::Achieved,
            "blocked" => GoalStatus::Blocked,
            "applied" => GoalStatus::Applied,
            _ => GoalStatus::Paused,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoalLedgerEntry {
    pub iteration: usize,
    pub summary: String,
}

#[derive(Clone, Debug)]
pub struct GoalState {
    pub objective: String,
    pub check_cmd: String,
    pub use_oracle: bool,
    pub status: GoalStatus,
    pub phase: String,
    pub iteration: usize,
    pub worktree_path: Option<String>,
    pub isolated: bool,
    pub checkpoint_id: Option<String>,
    pub started_epoch_secs: u64,
    pub elapsed_secs: u64,
    pub criteria: Vec<GoalCriterion>,
    pub ledger: Vec<GoalLedgerEntry>,
    pub last_check_summary: String,
    pub last_gaps: Vec<String>,
    pub oracle_advice: Option<String>,
    pub oracle_calls: usize,
    pub stall_streak: usize,
}

impl GoalState {
    pub fn new(objective: String, check_cmd: String, use_oracle: bool) -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        Self {
            objective,
            check_cmd,
            use_oracle,
            status: GoalStatus::Running,
            phase: "planning".to_string(),
            iteration: 0,
            worktree_path: None,
            isolated: false,
            checkpoint_id: None,
            started_epoch_secs: now,
            elapsed_secs: 0,
            criteria: Vec::new(),
            ledger: Vec::new(),
            last_check_summary: String::new(),
            last_gaps: Vec::new(),
            oracle_advice: None,
            oracle_calls: 0,
            stall_streak: 0,
        }
    }

    pub fn passed_criteria_count(&self) -> usize {
        self.criteria
            .iter()
            .filter(|c| c.status == CriterionStatus::Pass)
            .count()
    }

    pub fn to_value(&self) -> Value {
        let criteria_arr = Value::arr(
            self.criteria
                .iter()
                .map(|c| {
                    Value::obj(vec![
                        ("id".into(), Value::str(&c.id)),
                        ("text".into(), Value::str(&c.text)),
                        ("status".into(), Value::str(c.status.as_str())),
                        ("evidence".into(), Value::str(&c.evidence)),
                    ])
                })
                .collect(),
        );
        let ledger_arr = Value::arr(
            self.ledger
                .iter()
                .map(|e| {
                    Value::obj(vec![
                        ("iteration".into(), Value::num(e.iteration as f64)),
                        ("summary".into(), Value::str(&e.summary)),
                    ])
                })
                .collect(),
        );
        let gaps_arr = Value::arr(self.last_gaps.iter().map(Value::str).collect());
        let mut pairs = vec![
            ("objective".into(), Value::str(&self.objective)),
            ("check_cmd".into(), Value::str(&self.check_cmd)),
            ("use_oracle".into(), Value::Bool(self.use_oracle)),
            ("status".into(), Value::str(self.status.as_str())),
            ("phase".into(), Value::str(&self.phase)),
            ("iteration".into(), Value::num(self.iteration as f64)),
            ("isolated".into(), Value::Bool(self.isolated)),
            (
                "started_epoch_secs".into(),
                Value::num(self.started_epoch_secs as f64),
            ),
            ("elapsed_secs".into(), Value::num(self.elapsed_secs as f64)),
            ("criteria".into(), criteria_arr),
            ("ledger".into(), ledger_arr),
            (
                "last_check_summary".into(),
                Value::str(&self.last_check_summary),
            ),
            ("last_gaps".into(), gaps_arr),
            ("oracle_calls".into(), Value::num(self.oracle_calls as f64)),
            ("stall_streak".into(), Value::num(self.stall_streak as f64)),
        ];
        if let Some(ref wt) = self.worktree_path {
            pairs.push(("worktree_path".into(), Value::str(wt)));
        }
        if let Some(ref cp) = self.checkpoint_id {
            pairs.push(("checkpoint_id".into(), Value::str(cp)));
        }
        if let Some(ref adv) = self.oracle_advice {
            pairs.push(("oracle_advice".into(), Value::str(adv)));
        }
        Value::obj(pairs)
    }

    pub fn from_value(v: &Value) -> Option<Self> {
        let objective = v.get_str("objective")?.trim().to_string();
        if objective.is_empty() {
            return None;
        }
        let criteria = v
            .get("criteria")
            .and_then(Value::as_arr)
            .unwrap_or(&[])
            .iter()
            .filter_map(|item| {
                let id = item.get_str("id")?.trim().to_string();
                let text = item.get_str("text")?.trim().to_string();
                let status = CriterionStatus::parse(item.get_str("status").unwrap_or("pending"));
                let evidence = item.get_str("evidence").unwrap_or("").to_string();
                Some(GoalCriterion {
                    id,
                    text,
                    status,
                    evidence,
                })
            })
            .collect();
        let ledger = v
            .get("ledger")
            .and_then(Value::as_arr)
            .unwrap_or(&[])
            .iter()
            .filter_map(|item| {
                let iteration = item.get_num("iteration").unwrap_or(0.0) as usize;
                let summary = item.get_str("summary")?.to_string();
                Some(GoalLedgerEntry { iteration, summary })
            })
            .collect();
        let last_gaps = v
            .get("last_gaps")
            .and_then(Value::as_arr)
            .unwrap_or(&[])
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect();
        Some(Self {
            objective,
            check_cmd: v.get_str("check_cmd").unwrap_or("").to_string(),
            use_oracle: matches!(v.get("use_oracle"), Some(Value::Bool(true)) | None),
            status: GoalStatus::parse(v.get_str("status").unwrap_or("paused")),
            phase: v.get_str("phase").unwrap_or("paused").to_string(),
            iteration: v.get_num("iteration").unwrap_or(0.0) as usize,
            worktree_path: v
                .get_str("worktree_path")
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            isolated: matches!(v.get("isolated"), Some(Value::Bool(true))),
            checkpoint_id: v
                .get_str("checkpoint_id")
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            started_epoch_secs: v.get_num("started_epoch_secs").unwrap_or(0.0) as u64,
            elapsed_secs: v.get_num("elapsed_secs").unwrap_or(0.0) as u64,
            criteria,
            ledger,
            last_check_summary: v.get_str("last_check_summary").unwrap_or("").to_string(),
            last_gaps,
            oracle_advice: v
                .get_str("oracle_advice")
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string),
            oracle_calls: v.get_num("oracle_calls").unwrap_or(0.0) as usize,
            stall_streak: v.get_num("stall_streak").unwrap_or(0.0) as usize,
        })
    }
}

pub fn goal_state_path(session_dir: &Path) -> PathBuf {
    session_dir.join("goal.json")
}

pub fn load_goal_state(session_dir: &Path) -> Option<GoalState> {
    let raw = fs::read_to_string(goal_state_path(session_dir)).ok()?;
    let val = json::parse(&raw).ok()?;
    GoalState::from_value(&val)
}

pub fn save_goal_state(session_dir: &Path, state: &GoalState) -> Result<(), String> {
    fs::create_dir_all(session_dir).map_err(|e| format!("create goal dir: {e}"))?;
    let path = goal_state_path(session_dir);
    let tmp = session_dir.join("goal.json.tmp");
    let body = state.to_value().to_json();
    fs::write(&tmp, body.as_bytes()).map_err(|e| format!("write goal state: {e}"))?;
    if let Err(e) = fs::rename(&tmp, &path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("replace goal state: {e}"));
    }
    Ok(())
}

pub fn remove_goal_state(session_dir: &Path) {
    let _ = fs::remove_file(goal_state_path(session_dir));
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GoalCommand {
    OpenModal,
    Resume,
    Apply,
    Status,
    Start {
        objective: String,
        check_cmd: String,
        use_oracle: bool,
    },
}

/// Parse `/goal` slash arguments:
/// - `""` -> `OpenModal`
/// - `"resume"` -> `Resume`
/// - `"apply"` -> `Apply`
/// - `"status"` -> `Status`
/// - `"<objective> [--check \"cmd\"] [--no-oracle]"` -> `Start`
pub fn parse_goal_command(raw: &str) -> Result<GoalCommand, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(GoalCommand::OpenModal);
    }
    if trimmed.eq_ignore_ascii_case("resume") {
        return Ok(GoalCommand::Resume);
    }
    if trimmed.eq_ignore_ascii_case("apply") {
        return Ok(GoalCommand::Apply);
    }
    if trimmed.eq_ignore_ascii_case("status") {
        return Ok(GoalCommand::Status);
    }

    let tokens = shell_split(trimmed)?;
    let mut objective_parts: Vec<String> = Vec::new();
    let mut check_cmd = String::new();
    let mut use_oracle = true;
    let mut i = 0usize;
    while i < tokens.len() {
        match tokens[i].as_str() {
            "--check" | "--verify" => {
                i += 1;
                let Some(cmd) = tokens.get(i) else {
                    return Err("--check requires a command string".to_string());
                };
                check_cmd = cmd.clone();
            }
            "--no-oracle" => {
                use_oracle = false;
            }
            other => {
                if let Some(val) = other.strip_prefix("--check=") {
                    check_cmd = val.to_string();
                } else {
                    objective_parts.push(other.to_string());
                }
            }
        }
        i += 1;
    }
    let objective = objective_parts.join(" ").trim().to_string();
    if objective.is_empty() {
        return Err("Provide a goal objective, e.g. /goal Refactor auth --check \"cargo test\"".to_string());
    }
    Ok(GoalCommand::Start {
        objective,
        check_cmd,
        use_oracle,
    })
}

fn shell_split(s: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut escape = false;
    for ch in s.chars() {
        if escape {
            cur.push(ch);
            escape = false;
            continue;
        }
        if let Some(q) = quote {
            if ch == '\\' && q == '"' {
                escape = true;
            } else if ch == q {
                quote = None;
            } else {
                cur.push(ch);
            }
        } else {
            match ch {
                '\'' | '"' => quote = Some(ch),
                '\\' => escape = true,
                c if c.is_whitespace() => {
                    if !cur.is_empty() {
                        out.push(std::mem::take(&mut cur));
                    }
                }
                c => cur.push(c),
            }
        }
    }
    if quote.is_some() {
        return Err("Unclosed quote in /goal arguments".to_string());
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    Ok(out)
}

#[derive(Clone, Debug)]
pub enum GoalRunMode {
    Start {
        objective: String,
        check_cmd: String,
        use_oracle: bool,
    },
    Resume,
}

fn emit_goal_progress(
    on_event: &(dyn Fn(&AgentEvent) + Sync),
    pass: usize,
    detail: impl Into<String>,
) {
    on_event(&AgentEvent::LoopProgress {
        mode: "goal".to_string(),
        pass,
        total: 0,
        detail: detail.into(),
    });
}

fn persist_goal(
    session_dir: Option<&Path>,
    state: &GoalState,
    on_event: &(dyn Fn(&AgentEvent) + Sync),
) {
    if let Some(sd) = session_dir {
        if let Err(err) = save_goal_state(sd, state) {
            on_event(&AgentEvent::Warning { message: err });
        }
    }
}

fn link_or_copy_plan_in(main_sd: &Path, pass_sd: &Path) {
    let _ = fs::create_dir_all(pass_sd);
    let src = main_sd.join("plan.json");
    let dst = pass_sd.join("plan.json");
    if !src.exists() {
        let _ = fs::write(&src, "[]");
    }
    let _ = fs::remove_file(&dst);
    #[cfg(unix)]
    {
        if std::os::unix::fs::symlink(&src, &dst).is_ok() {
            return;
        }
    }
    let _ = fs::copy(&src, &dst);
}

fn sync_plan_out(main_sd: &Path, pass_sd: &Path) {
    let dst = main_sd.join("plan.json");
    let src = pass_sd.join("plan.json");
    // If symlinked, already live; otherwise copy back.
    if let Ok(meta) = fs::symlink_metadata(&src) {
        if !meta.file_type().is_symlink() && src.is_file() {
            let _ = fs::copy(&src, &dst);
        }
    }
}

fn plan_counts(cfg: &Config) -> (usize, usize) {
    let plan = load_plan(cfg);
    let steps = plan.as_arr().unwrap_or(&[]);
    let done = steps
        .iter()
        .filter(|s| s.get_str("status") == Some("completed"))
        .count();
    (done, steps.len())
}

fn run_mechanical_checks(
    work_cfg: &Config,
    check_cmd: &str,
    changed: &[String],
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> (bool, String) {
    let explicit = check_cmd.trim();
    if !explicit.is_empty() {
        let (out, is_err) = run_bash_streaming(work_cfg, explicit, 180, cancel, None, None);
        let code = parse_exit_code(&out, is_err);
        let summary = if code == 0 {
            format!("`{explicit}`: passed (exit 0)")
        } else {
            format!(
                "`{explicit}`: FAILED (exit {code})\n{}",
                truncate_middle(&out, 3200, None)
            )
        };
        return (code == 0, summary);
    }
    let specs = resolve_verify_specs(work_cfg, changed);
    if specs.is_empty() {
        return (true, "No static check configured for touched files.".to_string());
    }
    let mut parts: Vec<String> = Vec::new();
    let mut all_ok = true;
    for spec in &specs {
        let mut scfg = work_cfg.clone();
        scfg.workdir = spec.cwd.clone();
        let (out, is_err) = run_bash_streaming(&scfg, &spec.cmd, 120, cancel, None, None);
        let code = parse_exit_code(&out, is_err);
        if code == 0 {
            parts.push(format!("{}: passed", spec.label));
        } else {
            all_ok = false;
            parts.push(format!(
                "{} (`{}`): FAILED (exit {code})\n{}",
                spec.label,
                spec.cmd,
                truncate_middle(&out, 2400, None)
            ));
        }
    }
    (all_ok, parts.join("\n\n"))
}

fn build_iteration_briefing(
    state: &GoalState,
    plan_cfg: &Config,
    change_summary: &str,
    pending_steers: &[String],
) -> String {
    let mut out = format!(
        "AUTONOMOUS GOAL — PASS {}\n\nObjective:\n{}\n",
        state.iteration, state.objective
    );
    if !state.check_cmd.trim().is_empty() {
        out.push_str(&format!("\nRequired check command: `{}`\n", state.check_cmd.trim()));
    }
    out.push_str("\nFrozen Acceptance Criteria (ALL must pass real code analysis):\n");
    for c in &state.criteria {
        let tag = match c.status {
            CriterionStatus::Pass => "PASS",
            CriterionStatus::Fail => "FAIL",
            CriterionStatus::Pending => "PENDING",
        };
        out.push_str(&format!("- [{}] {}: {}", tag, c.id, c.text));
        if !c.evidence.trim().is_empty() {
            out.push_str(&format!(" ({})", one_line(&c.evidence, 120)));
        }
        out.push('\n');
    }

    let plan = load_plan(plan_cfg);
    let steps = plan.as_arr().unwrap_or(&[]);
    if !steps.is_empty() {
        out.push_str("\nMilestones (update with the `plan` tool as you finish them):\n");
        for (idx, st) in steps.iter().enumerate() {
            let mark = match st.get_str("status").unwrap_or("pending") {
                "completed" => "x",
                "in_progress" => "~",
                _ => " ",
            };
            let g = st.get_str("goal").unwrap_or("");
            out.push_str(&format!("{}. [{}] {}\n", idx + 1, mark, g));
        }
    }

    if !state.ledger.is_empty() {
        out.push_str("\nCompleted Passes (compact ledger):\n");
        let start = state.ledger.len().saturating_sub(8);
        for entry in &state.ledger[start..] {
            out.push_str(&format!("- Pass {}: {}\n", entry.iteration, entry.summary));
        }
    }

    if !change_summary.trim().is_empty() {
        out.push_str(&format!(
            "\nCurrent Isolated Worktree Diff Summary:\n{}\n",
            truncate_middle(change_summary, 2000, None)
        ));
    }

    if !state.last_check_summary.trim().is_empty() {
        out.push_str(&format!(
            "\nLatest Check Result:\n{}\n",
            truncate_middle(&state.last_check_summary, 2400, None)
        ));
    }

    if !state.last_gaps.is_empty() {
        out.push_str("\nPriority Gaps / Failures To Fix Next:\n");
        for g in &state.last_gaps {
            out.push_str(&format!("- {g}\n"));
        }
    }

    if let Some(ref adv) = state.oracle_advice {
        out.push_str(&format!(
            "\nOracle Diagnosis / Unblock Guidance:\n{}\n",
            truncate_middle(adv, 2500, None)
        ));
    }

    if !pending_steers.is_empty() {
        out.push_str("\nUser Mid-Run Instructions (HIGH PRIORITY):\n");
        for s in pending_steers {
            out.push_str(&format!("- {s}\n"));
        }
    }

    out.push_str(
        "\nInstructions for this fresh pass:\n\
         - You are working inside an isolated workspace; make real, complete, well-tested edits (no stubs, placeholders, or skipped wiring).\n\
         - Focus on closing the failing criteria / next incomplete milestones cleanly, and keep `plan` updated.\n\
         - Use `delegate` for bulky codebase exploration or parallel checks so your working context stays lean.\n\
         - When you complete your milestone(s) or fix all current gaps, stop calling tools and summarize concretely what you changed and verified.",
    );
    out
}

fn format_goal_report(state: &GoalState, heading: &str, detail_note: Option<&str>) -> String {
    let passed = state.passed_criteria_count();
    let total = state.criteria.len();
    let mins = state.elapsed_secs / 60;
    let secs = state.elapsed_secs % 60;
    let dur = if mins > 0 {
        format!("{mins}m {secs:02}s")
    } else {
        format!("{secs}s")
    };
    let mut out = format!(
        "### {heading}\n\n**Objective:** {}\n**Progress:** {passed}/{total} acceptance criteria verified · {} pass{} · {dur}",
        state.objective,
        state.iteration,
        if state.iteration == 1 { "" } else { "es" }
    );
    if state.oracle_calls > 0 {
        out.push_str(&format!(
            " · {} Oracle consultation{}",
            state.oracle_calls,
            if state.oracle_calls == 1 { "" } else { "s" }
        ));
    }
    out.push_str("\n\n**Acceptance Criteria:**\n");
    for c in &state.criteria {
        let icon = match c.status {
            CriterionStatus::Pass => "✓",
            CriterionStatus::Fail => "✗",
            CriterionStatus::Pending => "○",
        };
        out.push_str(&format!("- {icon} **{}** — {}", c.id, c.text));
        if !c.evidence.trim().is_empty() {
            out.push_str(&format!(" — *{}*", one_line(&c.evidence, 180)));
        }
        out.push('\n');
    }
    if !state.last_check_summary.trim().is_empty() {
        out.push_str(&format!(
            "\n**Checks:** {}\n",
            one_line(&state.last_check_summary, 240)
        ));
    }
    if let Some(note) = detail_note {
        out.push_str(&format!("\n{note}\n"));
    }
    if state.isolated {
        out.push_str(
            "\n**Isolated worktree (`wt-goal`):** Review the diff in **Changes → Worktrees** and click **Apply** (or run `/goal apply`) when ready.",
        );
    } else if let Some(ref cp) = state.checkpoint_id {
        out.push_str(&format!(
            "\n**Safety checkpoint:** `{cp}` saved before start (`/undo` to revert)."
        ));
    }
    out
}

fn append_goal_transcript_summary(
    cfg: &Config,
    base_messages: &[Value],
    final_report: &str,
    on_event: &(dyn Fn(&AgentEvent) + Sync),
) {
    let mut msgs = base_messages.to_vec();
    msgs.push(Value::obj(vec![
        ("role".into(), Value::str("assistant")),
        ("content".into(), Value::str(final_report)),
    ]));
    if let Err(err) = write_transcript(cfg, &msgs) {
        on_event(&AgentEvent::Warning { message: err });
    }
}

/// Run an unbounded, fresh-context, implementation-verified `/goal` loop.
pub fn run_goal_loop(
    cfg: &Config,
    base_messages: Vec<Value>,
    mode: GoalRunMode,
    on_event: &(dyn Fn(&AgentEvent) + Sync),
    hooks: AgentHooks,
) -> Result<(), String> {
    let session_dir = cfg.session_dir.clone();
    let run_started = Instant::now();
    let cancel = hooks.cancel.clone();
    let confirm_oracle = hooks.confirm_oracle.clone();
    let confirm_bash = hooks.confirm_bash.clone();
    let ask_user = hooks.ask_user.clone();

    // Forward live user steering messages into a shared queue + active pass channel
    // so mid-run steering works seamlessly across fresh-context iterations.
    let steer_queue: Arc<Mutex<VecDeque<String>>> = Arc::new(Mutex::new(VecDeque::new()));
    let active_steer_tx: Arc<Mutex<Option<mpsc::Sender<String>>>> = Arc::new(Mutex::new(None));
    if let Some(rx) = hooks.steer_rx {
        let q = steer_queue.clone();
        let active_tx = active_steer_tx.clone();
        thread::spawn(move || {
            while let Ok(msg) = rx.recv() {
                let sent = active_tx
                    .lock()
                    .ok()
                    .and_then(|g| g.as_ref().map(|tx| tx.send(msg.clone()).is_ok()))
                    .unwrap_or(false);
                if !sent {
                    if let Ok(mut qg) = q.lock() {
                        qg.push_back(msg);
                    }
                }
            }
        });
    }

    // Load or initialize GoalState.
    let mut state = match mode {
        GoalRunMode::Start {
            objective,
            check_cmd,
            use_oracle,
        } => GoalState::new(objective, check_cmd, use_oracle),
        GoalRunMode::Resume => {
            let sd = session_dir
                .as_ref()
                .ok_or_else(|| "No active session to resume a goal from.".to_string())?;
            let mut loaded = load_goal_state(sd)
                .ok_or_else(|| "No saved goal.json in this thread to resume.".to_string())?;
            loaded.status = GoalStatus::Running;
            loaded.stall_streak = 0;
            loaded
        }
    };
    let base_elapsed = state.elapsed_secs;

    // Resolve server window + slot budget once upfront.
    let api_key = (!cfg.api_key.trim().is_empty()).then(|| cfg.api_key.trim().to_string());
    let (window, server_slots) = match parse_base_url(&cfg.base_url) {
        Ok(c) => {
            let client = c.with_api_key(api_key);
            let (w, s) = resolve_server_caps(&client, cfg);
            (w.max(4096), s)
        }
        Err(_) => (cfg.context_window.max(32768), cfg.server_slots),
    };

    // Phase 0.1: Prepare isolated git worktree (`<session_dir>/wt-goal`) + safety checkpoint.
    state.phase = "setup".to_string();
    persist_goal(session_dir.as_deref(), &state, on_event);
    emit_goal_progress(on_event, state.iteration.max(1), "preparing isolated worktree…");

    let wt = prepare_goal_worktree(&cfg.workdir, session_dir.as_deref())?;
    state.isolated = wt.isolated;
    if wt.isolated {
        state.worktree_path = Some(wt.worktree_root.display().to_string());
    }
    if state.checkpoint_id.is_none() {
        if let Some(sd) = session_dir.as_deref() {
            if let Ok(snap) = crate::snapshots::checkpoint(
                &cfg.workdir,
                sd,
                &format!("before goal: {}", one_line(&state.objective, 48)),
            ) {
                state.checkpoint_id = Some(snap.id);
            }
        }
    }

    let mut work_cfg = cfg.clone();
    work_cfg.workdir = wt.workdir.clone();
    work_cfg.context_window = window;
    work_cfg.server_slots = server_slots;
    if crate::agent::is_local_url(&work_cfg.base_url) && server_slots >= 2 && work_cfg.slot_id < 0 {
        work_cfg.slot_id = 0;
    }

    // Phase 0.2: Freeze Acceptance Criteria + initial milestones if not already created.
    if state.criteria.is_empty() {
        state.phase = "planning".to_string();
        persist_goal(session_dir.as_deref(), &state, on_event);
        let plan_label = if state.use_oracle && work_cfg.oracle.is_enabled() {
            "drafting frozen acceptance criteria (Oracle)…"
        } else {
            "drafting frozen acceptance criteria…"
        };
        emit_goal_progress(on_event, 0, plan_label);

        let draft = draft_goal_contract(
            &work_cfg,
            &state.objective,
            &state.check_cmd,
            state.use_oracle,
            &cancel,
            &confirm_oracle,
            on_event,
        );
        if is_cancelled(&cancel) {
            state.status = GoalStatus::Paused;
            state.phase = "paused".to_string();
            state.elapsed_secs = base_elapsed + run_started.elapsed().as_secs();
            persist_goal(session_dir.as_deref(), &state, on_event);
            return Ok(());
        }
        if draft.used_oracle {
            state.oracle_calls += 1;
        }
        state.criteria = draft.criteria;
        let plan_arr = Value::arr(
            draft
                .steps
                .into_iter()
                .map(|g| {
                    Value::obj(vec![
                        ("goal".into(), Value::str(g)),
                        ("status".into(), Value::str("pending")),
                    ])
                })
                .collect(),
        );
        let _ = save_plan(cfg, &plan_arr);
        persist_goal(session_dir.as_deref(), &state, on_event);
    }

    let mut prev_fp: Option<(DirtyMap, usize, usize)> = None;

    // Unbounded fresh-context outer loop — runs until verified, user-cancelled, or true deadlock.
    loop {
        if is_cancelled(&cancel) {
            state.status = GoalStatus::Paused;
            state.phase = "paused".to_string();
            state.elapsed_secs = base_elapsed + run_started.elapsed().as_secs();
            persist_goal(session_dir.as_deref(), &state, on_event);
            let report = format_goal_report(
                &state,
                "Goal Paused",
                Some("Stopped cleanly by user. Run `/goal resume` to continue from this exact state."),
            );
            append_goal_transcript_summary(cfg, &base_messages, &report, on_event);
            on_event(&AgentEvent::Final { text: report });
            return Ok(());
        }

        state.iteration += 1;
        state.phase = "building".to_string();
        state.elapsed_secs = base_elapsed + run_started.elapsed().as_secs();
        persist_goal(session_dir.as_deref(), &state, on_event);
        emit_goal_progress(
            on_event,
            state.iteration,
            format!(
                "pass {} · building ({}/{} criteria verified)…",
                state.iteration,
                state.passed_criteria_count(),
                state.criteria.len()
            ),
        );

        let before_dirty = git_dirty_fingerprint(&wt.worktree_root);
        let (change_summary, _) = worktree_change_summary(&wt.worktree_root);

        let pending_steers: Vec<String> = steer_queue
            .lock()
            .map(|mut q| q.drain(..).collect())
            .unwrap_or_default();
        let briefing = build_iteration_briefing(&state, cfg, &change_summary, &pending_steers);
        // Clear one-shot Oracle unblock advice once handed to the builder.
        state.oracle_advice = None;

        // Fresh context messages: immutable system prompt (warm KV slot 0) + crisp briefing.
        let mut pass_cfg = work_cfg.clone();
        pass_cfg.max_turns = GOAL_PASS_TURNS;
        pass_cfg.loop_cfg.mode = LoopMode::Off;
        let pass_sd = session_dir
            .as_ref()
            .map(|sd| sd.join(format!("goal-pass-{}", state.iteration)));
        if let (Some(main_sd), Some(psd)) = (session_dir.as_deref(), pass_sd.as_deref()) {
            link_or_copy_plan_in(main_sd, psd);
        }
        pass_cfg.session_dir = pass_sd.clone();

        let sys_msg = system_message_with_options(
            "transcript.json",
            &pass_cfg.workdir,
            pass_cfg.oracle.is_enabled(),
            ask_user.is_some(),
        );
        let pass_initial = vec![sys_msg, user_message(briefing)];

        let (pass_steer_tx, pass_steer_rx) = mpsc::channel();
        if let Ok(mut g) = active_steer_tx.lock() {
            *g = Some(pass_steer_tx);
        }
        let pass_hooks = AgentHooks {
            cancel: cancel.clone(),
            steer_rx: Some(pass_steer_rx),
            confirm_oracle: confirm_oracle.clone(),
            confirm_bash: confirm_bash.clone(),
            ask_user: ask_user.clone(),
        };

        let (pass_res, _pass_tools, pass_answer) =
            run_pass_with_stats_opts(&pass_cfg, pass_initial, on_event, pass_hooks, true);
        if let Ok(mut g) = active_steer_tx.lock() {
            *g = None;
        }
        if let (Some(main_sd), Some(psd)) = (session_dir.as_deref(), pass_sd.as_deref()) {
            sync_plan_out(main_sd, psd);
        }

        let rolled_on_turn_cap = match pass_res {
            Ok(()) => false,
            Err(ref e) if e.contains("max turns") => {
                // Intended fresh-context rollover — NOT an error!
                true
            }
            Err(e) => {
                state.status = GoalStatus::Paused;
                state.phase = "paused".to_string();
                state.elapsed_secs = base_elapsed + run_started.elapsed().as_secs();
                persist_goal(session_dir.as_deref(), &state, on_event);
                return Err(e);
            }
        };

        if is_cancelled(&cancel) {
            continue; // handled cleanly at top of loop
        }

        // Step D1: Mechanical verification floor (necessary, never sufficient).
        state.phase = "checking".to_string();
        state.elapsed_secs = base_elapsed + run_started.elapsed().as_secs();
        persist_goal(session_dir.as_deref(), &state, on_event);
        emit_goal_progress(
            on_event,
            state.iteration,
            format!("pass {} · running checks…", state.iteration),
        );

        let after_dirty = git_dirty_fingerprint(&wt.worktree_root);
        let iter_changed = changed_files_between_maps(&before_dirty, &after_dirty);
        let all_changed: Vec<String> = after_dirty.keys().cloned().collect();
        let check_files = if iter_changed.is_empty() {
            &all_changed
        } else {
            &iter_changed
        };
        let (mech_ok, mech_report) =
            run_mechanical_checks(&work_cfg, &state.check_cmd, check_files, cancel.as_deref());
        state.last_check_summary = mech_report.clone();

        if is_cancelled(&cancel) {
            continue;
        }

        let (done_tasks, total_tasks) = plan_counts(cfg);
        let milestones_remaining = total_tasks > 0 && done_tasks < total_tasks;

        let mut goal_achieved = false;
        if !mech_ok {
            state.last_gaps = vec![format!(
                "Mechanical check failed: {}",
                one_line(&mech_report, 300)
            )];
            state.ledger.push(GoalLedgerEntry {
                iteration: state.iteration,
                summary: format!(
                    "checks failed ({done_tasks}/{total_tasks} milestones); {}",
                    one_line(&pass_answer, 90)
                ),
            });
        } else if rolled_on_turn_cap && milestones_remaining {
            // Builder hit the 25-turn fresh-context rollover with milestones still left
            // and builds cleanly — roll straight into the next fresh pass!
            state.last_gaps.clear();
            state.ledger.push(GoalLedgerEntry {
                iteration: state.iteration,
                summary: format!(
                    "rolled fresh context ({done_tasks}/{total_tasks} milestones done, checks ok)"
                ),
            });
        } else {
            // Step D2: Tool-using Implementation Analyst (decides true goal success!).
            state.phase = "analyzing".to_string();
            state.elapsed_secs = base_elapsed + run_started.elapsed().as_secs();
            persist_goal(session_dir.as_deref(), &state, on_event);
            emit_goal_progress(
                on_event,
                state.iteration,
                format!(
                    "pass {} · analyzing implementation against {} criteria…",
                    state.iteration,
                    state.criteria.len()
                ),
            );

            let (wt_summary, _) = worktree_change_summary(&wt.worktree_root);
            let local_verdict = run_implementation_analyst(
                &work_cfg,
                &state,
                &wt_summary,
                &mech_report,
                window,
                &cancel,
                on_event,
            )?;

            if is_cancelled(&cancel) {
                continue;
            }

            state.criteria = local_verdict.updated_criteria.clone();
            if local_verdict.passed {
                // Step D3: Strategic Oracle Final Audit (when enabled).
                let oracle_verdict = if state.use_oracle && work_cfg.oracle.is_enabled() {
                    state.phase = "oracle_audit".to_string();
                    persist_goal(session_dir.as_deref(), &state, on_event);
                    emit_goal_progress(
                        on_event,
                        state.iteration,
                        format!("pass {} · Oracle final implementation audit…", state.iteration),
                    );
                    let ov = run_oracle_final_audit(
                        &work_cfg,
                        &state,
                        &local_verdict,
                        &wt_summary,
                        &mech_report,
                        state.use_oracle,
                        &cancel,
                        &confirm_oracle,
                        on_event,
                    );
                    if ov.is_some() {
                        state.oracle_calls += 1;
                    }
                    ov
                } else {
                    None
                };

                if is_cancelled(&cancel) {
                    continue;
                }

                match oracle_verdict {
                    Some(ov) if !ov.passed => {
                        state.criteria = ov.updated_criteria;
                        state.last_gaps = ov.gaps;
                        state.ledger.push(GoalLedgerEntry {
                            iteration: state.iteration,
                            summary: format!(
                                "Oracle audit found {} gap(s): {}",
                                state.last_gaps.len(),
                                one_line(
                                    state.last_gaps.first().map(String::as_str).unwrap_or(""),
                                    90
                                )
                            ),
                        });
                    }
                    Some(ov) => {
                        state.criteria = ov.updated_criteria;
                        state.last_gaps.clear();
                        goal_achieved = true;
                    }
                    None => {
                        state.last_gaps.clear();
                        goal_achieved = true;
                    }
                }
            } else {
                state.last_gaps = local_verdict.gaps;
                state.ledger.push(GoalLedgerEntry {
                    iteration: state.iteration,
                    summary: format!(
                        "analyst verified {}/{} criteria; {} gap(s)",
                        state.passed_criteria_count(),
                        state.criteria.len(),
                        state.last_gaps.len()
                    ),
                });
            }
        }

        if goal_achieved {
            // Mark all plan milestones completed cleanly.
            let plan = load_plan(cfg);
            if let Some(steps) = plan.as_arr() {
                if !steps.is_empty() {
                    let completed = Value::arr(
                        steps
                            .iter()
                            .map(|st| {
                                Value::obj(vec![
                                    (
                                        "goal".into(),
                                        Value::str(st.get_str("goal").unwrap_or("")),
                                    ),
                                    ("status".into(), Value::str("completed")),
                                ])
                            })
                            .collect(),
                    );
                    let _ = save_plan(cfg, &completed);
                }
            }
            state.status = GoalStatus::Achieved;
            state.phase = "done".to_string();
            state.elapsed_secs = base_elapsed + run_started.elapsed().as_secs();
            persist_goal(session_dir.as_deref(), &state, on_event);

            let report = format_goal_report(&state, "Goal Verified & Achieved", None);
            append_goal_transcript_summary(cfg, &base_messages, &report, on_event);
            on_event(&AgentEvent::Final { text: report });
            return Ok(());
        }

        // Step C: True Deadlock detection (no arbitrary iteration or time limits!).
        let cur_fp = (
            after_dirty,
            state.passed_criteria_count(),
            plan_counts(cfg).0,
        );
        if prev_fp.as_ref() == Some(&cur_fp) {
            state.stall_streak += 1;
        } else {
            state.stall_streak = 0;
        }
        prev_fp = Some(cur_fp);

        if state.stall_streak == 2 && state.use_oracle && work_cfg.oracle.is_enabled() {
            state.phase = "oracle_unblock".to_string();
            persist_goal(session_dir.as_deref(), &state, on_event);
            emit_goal_progress(
                on_event,
                state.iteration,
                "stalled 2 passes · consulting Oracle to unblock…",
            );
            let q = format!(
                "The local model is stuck on this coding goal after 2 passes with no forward progress.\n\n\
                 Objective:\n{}\n\n\
                 Current gaps / failures:\n{}\n\n\
                 Latest check output:\n{}\n\n\
                 Inspect the relevant files and give a concise, concrete diagnosis and step-by-step fix plan to unblock the next pass.",
                state.objective,
                state.last_gaps.join("\n- "),
                truncate_middle(&state.last_check_summary, 2000, None)
            );
            if let Some(advice) = maybe_consult_oracle(
                &work_cfg,
                state.use_oracle,
                "goal-unblock",
                q,
                Vec::new(),
                true,
                &cancel,
                &confirm_oracle,
                on_event,
            ) {
                state.oracle_calls += 1;
                state.oracle_advice = Some(advice);
            }
        } else if state.stall_streak >= 3 {
            state.status = GoalStatus::Blocked;
            state.phase = "blocked".to_string();
            state.elapsed_secs = base_elapsed + run_started.elapsed().as_secs();
            persist_goal(session_dir.as_deref(), &state, on_event);
            let blockers = if state.last_gaps.is_empty() {
                "No file, plan, or acceptance-criterion progress for 3 consecutive passes."
                    .to_string()
            } else {
                format!(
                    "Paused after 3 consecutive passes without progress. Remaining blockers:\n- {}",
                    state.last_gaps.join("\n- ")
                )
            };
            let report = format_goal_report(&state, "Goal Paused (Blocked)", Some(&blockers));
            append_goal_transcript_summary(cfg, &base_messages, &report, on_event);
            on_event(&AgentEvent::Final { text: report });
            return Ok(());
        }

        persist_goal(session_dir.as_deref(), &state, on_event);
    }
}

#[cfg(test)]
mod tests {
    use super::analyst::{parse_analyst_verdict, parse_contract_output};
    use super::worktree::{apply_goal_worktree, prepare_goal_worktree, read_goal_worktree_patch};
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::process::Command;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn tmp_dir(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "folk-goal-{tag}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    fn init_git_repo(dir: &Path) {
        let run = |args: &[&str]| {
            let st = Command::new("git")
                .arg("-C")
                .arg(dir)
                .args(args)
                .status()
                .unwrap();
            assert!(st.success(), "git {args:?} failed");
        };
        run(&["init", "-q"]);
        run(&["config", "user.name", "Test"]);
        run(&["config", "user.email", "test@example.com"]);
        run(&["config", "commit.gpgsign", "false"]);
        fs::write(dir.join("README.md"), "base\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-q", "-m", "init"]);
    }

    fn spawn_mock_chat(replies: Vec<String>) -> (String, Arc<AtomicUsize>, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let count_srv = count.clone();
        let handle = thread::spawn(move || {
            for body in replies {
                let Ok((mut sock, _)) = listener.accept() else {
                    break;
                };
                let _ = sock.set_read_timeout(Some(std::time::Duration::from_secs(3)));
                let mut raw = Vec::new();
                let mut buf = [0u8; 4096];
                loop {
                    match sock.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            raw.extend_from_slice(&buf[..n]);
                            if let Some(hdr_end) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                                let hdr = String::from_utf8_lossy(&raw[..hdr_end]);
                                let cl = hdr
                                    .lines()
                                    .find_map(|l| {
                                        let (k, v) = l.split_once(':')?;
                                        if k.trim().eq_ignore_ascii_case("content-length") {
                                            v.trim().parse::<usize>().ok()
                                        } else {
                                            None
                                        }
                                    })
                                    .unwrap_or(0);
                                if raw.len() >= hdr_end + 4 + cl {
                                    break;
                                }
                            }
                        }
                        Err(_) => break,
                    }
                }
                count_srv.fetch_add(1, Ordering::Relaxed);
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes());
                let _ = sock.flush();
            }
        });
        (format!("http://127.0.0.1:{}/v1", addr.port()), count, handle)
    }

    fn text_reply(s: &str) -> String {
        let msg = Value::obj(vec![
            ("role".into(), Value::str("assistant")),
            ("content".into(), Value::str(s.to_string())),
        ]);
        Value::obj(vec![
            (
                "choices".into(),
                Value::arr(vec![Value::obj(vec![
                    ("message".into(), msg),
                    ("finish_reason".into(), Value::str("stop")),
                ])]),
            ),
            (
                "usage".into(),
                Value::obj(vec![
                    ("prompt_tokens".into(), Value::Num(120.0)),
                    ("completion_tokens".into(), Value::Num(30.0)),
                ]),
            ),
        ])
        .to_json()
    }

    fn bash_tool_reply(id: &str, cmd: &str) -> String {
        let args_str = Value::obj(vec![("command".into(), Value::str(cmd.to_string()))]).to_json();
        let tc = Value::obj(vec![
            ("id".into(), Value::str(id.to_string())),
            ("type".into(), Value::str("function")),
            (
                "function".into(),
                Value::obj(vec![
                    ("name".into(), Value::str("bash")),
                    ("arguments".into(), Value::str(args_str)),
                ]),
            ),
        ]);
        let msg = Value::obj(vec![
            ("role".into(), Value::str("assistant")),
            ("content".into(), Value::str("")),
            ("tool_calls".into(), Value::arr(vec![tc])),
        ]);
        Value::obj(vec![
            (
                "choices".into(),
                Value::arr(vec![Value::obj(vec![
                    ("message".into(), msg),
                    ("finish_reason".into(), Value::str("tool_calls")),
                ])]),
            ),
            (
                "usage".into(),
                Value::obj(vec![
                    ("prompt_tokens".into(), Value::Num(120.0)),
                    ("completion_tokens".into(), Value::Num(30.0)),
                ]),
            ),
        ])
        .to_json()
    }

    #[test]
    fn parse_goal_command_handles_all_modes_and_flags() {
        assert_eq!(parse_goal_command("").unwrap(), GoalCommand::OpenModal);
        assert_eq!(parse_goal_command("  resume ").unwrap(), GoalCommand::Resume);
        assert_eq!(parse_goal_command("APPLY").unwrap(), GoalCommand::Apply);
        assert_eq!(parse_goal_command("status").unwrap(), GoalCommand::Status);
        assert_eq!(
            parse_goal_command("Refactor auth --check \"cargo test --offline\" --no-oracle")
                .unwrap(),
            GoalCommand::Start {
                objective: "Refactor auth".to_string(),
                check_cmd: "cargo test --offline".to_string(),
                use_oracle: false,
            }
        );
        assert_eq!(
            parse_goal_command("Fix parser --check=pytest").unwrap(),
            GoalCommand::Start {
                objective: "Fix parser".to_string(),
                check_cmd: "pytest".to_string(),
                use_oracle: true,
            }
        );
        assert!(parse_goal_command("--check").is_err());
        assert!(parse_goal_command("Refactor \"unclosed").is_err());
        assert!(parse_goal_command("--no-oracle").is_err());
    }

    #[test]
    fn parse_contract_output_extracts_criteria_and_steps() {
        let raw = "\
CRITERIA:
- C1: Parser handles quoted arguments without dropping spaces
- C2: Unit tests cover both valid and malformed flags
STEPS:
- Implement shell_split helper
- Add parser unit tests
";
        let draft = parse_contract_output(raw, "fallback objective");
        assert_eq!(draft.criteria.len(), 2);
        assert_eq!(draft.criteria[0].id, "C1");
        assert!(draft.criteria[0].text.contains("quoted arguments"));
        assert_eq!(draft.criteria[1].id, "C2");
        assert_eq!(draft.steps.len(), 2);

        let fallback = parse_contract_output("", "Ship feature X");
        assert_eq!(fallback.criteria.len(), 1);
        assert_eq!(fallback.criteria[0].text, "Ship feature X");
        assert_eq!(fallback.steps.len(), 1);
    }

    #[test]
    fn parse_analyst_verdict_enforces_evidence_and_no_rubber_stamping() {
        let criteria = vec![
            GoalCriterion {
                id: "C1".into(),
                text: "First criterion".into(),
                status: CriterionStatus::Pass, // even if previously Pass, must be re-verified!
                evidence: "stale".into(),
            },
            GoalCriterion {
                id: "C2".into(),
                text: "Second criterion".into(),
                status: CriterionStatus::Pending,
                evidence: String::new(),
            },
        ];

        // 1. PASS without cited evidence must be rejected.
        let v1 = parse_analyst_verdict(
            "CRITERION C1: PASS |\nCRITERION C2: PASS | src/lib.rs:42 verified\nVERDICT: PASS",
            &criteria,
        );
        assert!(!v1.passed);
        assert_eq!(v1.updated_criteria[0].status, CriterionStatus::Fail);
        assert_eq!(v1.updated_criteria[1].status, CriterionStatus::Pass);

        // 2. Omitting C1 (even though it passed earlier) must fail the verdict.
        let v2 = parse_analyst_verdict(
            "CRITERION C2: PASS | src/lib.rs:42 verified\nVERDICT: PASS",
            &criteria,
        );
        assert!(!v2.passed);
        assert_eq!(v2.updated_criteria[0].status, CriterionStatus::Fail);

        // 3. Explicit VERDICT: FAIL rejects even if criteria lines said PASS.
        let v3 = parse_analyst_verdict(
            "CRITERION C1: PASS | a.rs:1\nCRITERION C2: PASS | b.rs:2\nVERDICT: FAIL",
            &criteria,
        );
        assert!(!v3.passed);

        // 4. All criteria explicitly PASS with concrete evidence + VERDICT: PASS -> passes!
        let v4 = parse_analyst_verdict(
            "CRITERION C1: PASS | src/a.rs:10 checked\nCRITERION C2: PASS | src/b.rs:24 tested\nGAPS:\n- none\nVERDICT: PASS",
            &criteria,
        );
        assert!(v4.passed);
        assert!(v4.gaps.is_empty());
        assert_eq!(v4.updated_criteria[0].status, CriterionStatus::Pass);
        assert_eq!(v4.updated_criteria[1].status, CriterionStatus::Pass);
    }

    #[test]
    fn goal_state_roundtrip_and_worktree_isolation_apply() {
        let root = tmp_dir("wt-apply");
        let repo = root.join("repo");
        let sd = root.join("session");
        fs::create_dir_all(&repo).unwrap();
        init_git_repo(&repo);

        // Create pre-existing dirty edit & untracked file in the user's repo.
        fs::write(repo.join("README.md"), "base\nuser-dirty\n").unwrap();
        fs::write(repo.join("notes.txt"), "user-untracked\n").unwrap();

        let wt = prepare_goal_worktree(&repo, Some(&sd)).unwrap();
        assert!(wt.isolated);
        assert!(wt.worktree_root.is_dir());
        // Pre-existing dirty files are visible inside wt-goal as the baseline.
        assert_eq!(
            fs::read_to_string(wt.workdir.join("README.md")).unwrap(),
            "base\nuser-dirty\n"
        );
        assert_eq!(
            fs::read_to_string(wt.workdir.join("notes.txt")).unwrap(),
            "user-untracked\n"
        );
        // Baseline diff inside wt-goal is empty before the goal edits anything.
        assert!(read_goal_worktree_patch(&wt.worktree_root).is_empty());

        // Goal creates a new file and updates README inside wt-goal ONLY.
        fs::write(wt.workdir.join("feature.txt"), "implemented\n").unwrap();
        fs::write(
            wt.workdir.join("README.md"),
            "base\nuser-dirty\ngoal-line\n",
        )
        .unwrap();

        // User's main repo is STILL untouched!
        assert!(!repo.join("feature.txt").exists());
        assert_eq!(
            fs::read_to_string(repo.join("README.md")).unwrap(),
            "base\nuser-dirty\n"
        );

        // Save/load GoalState roundtrip.
        let mut st = GoalState::new("Add feature".into(), "true".into(), false);
        st.status = GoalStatus::Achieved;
        st.isolated = true;
        st.worktree_path = Some(wt.worktree_root.display().to_string());
        st.criteria.push(GoalCriterion {
            id: "C1".into(),
            text: "feature.txt created".into(),
            status: CriterionStatus::Pass,
            evidence: "feature.txt:1".into(),
        });
        save_goal_state(&sd, &st).unwrap();
        let loaded = load_goal_state(&sd).unwrap();
        assert_eq!(loaded.objective, "Add feature");
        assert_eq!(loaded.status, GoalStatus::Achieved);
        assert_eq!(loaded.passed_criteria_count(), 1);

        // Apply goal worktree cleanly into the user's repo & verify wt-goal cleanup.
        let msg = apply_goal_worktree(&repo, &sd, &wt.worktree_root).unwrap();
        assert!(msg.contains("Applied"));
        assert!(repo.join("feature.txt").is_file());
        assert_eq!(
            fs::read_to_string(repo.join("README.md")).unwrap(),
            "base\nuser-dirty\ngoal-line\n"
        );
        assert!(!wt.worktree_root.exists());

        remove_goal_state(&sd);
        assert!(load_goal_state(&sd).is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn e2e_goal_loop_requires_implementation_analysis_beyond_static_check() {
        let root = tmp_dir("e2e");
        let repo = root.join("repo");
        let sd = root.join("session");
        fs::create_dir_all(&repo).unwrap();
        init_git_repo(&repo);

        // Scripted LLM replies:
        // 1. Phase 0 contract: freeze 2 criteria (C1, C2).
        // 2. Pass 1 builder: writes partial `impl.txt` (static check `test -f impl.txt` PASSES!).
        // 3. Pass 1 builder final note.
        // 4. Pass 1 Implementation Analyst: inspects and catches C2 gap -> VERDICT: FAIL!
        // 5. Pass 2 builder: appends missing edge-case to `impl.txt`.
        // 6. Pass 2 builder final note.
        // 7. Pass 2 Implementation Analyst: grades C1 PASS & C2 PASS with file:line -> VERDICT: PASS!
        let (url, count, srv) = spawn_mock_chat(vec![
            text_reply(
                "CRITERIA:\n- C1: Create impl.txt with greeting\n- C2: Include edge-case handling in impl.txt\nSTEPS:\n- Create impl.txt\n- Add edge-case handling",
            ),
            bash_tool_reply("call-1", "printf 'hello\\n' > impl.txt"),
            text_reply("Created impl.txt."),
            text_reply(
                "CRITERION C1: PASS | impl.txt:1 contains hello\nCRITERION C2: FAIL | impl.txt lacks edge-case handling\nGAPS:\n- Add edge-case handling to impl.txt\nVERDICT: FAIL",
            ),
            bash_tool_reply("call-2", "printf 'edge-case-ok\\n' >> impl.txt"),
            text_reply("Added edge-case handling."),
            text_reply(
                "CRITERION C1: PASS | impl.txt:1 verified greeting\nCRITERION C2: PASS | impl.txt:2 verified edge-case-ok\nGAPS:\n- none\nVERDICT: PASS",
            ),
        ]);

        let cfg = Config {
            base_url: url,
            workdir: repo.clone(),
            session_dir: Some(sd.clone()),
            stream: false,
            context_window: 32768,
            server_slots: 2,
            ..Config::default()
        };
        let initial = crate::agent::initial_messages("t.json", "/goal build impl".into());
        let deltas = Mutex::new(Vec::<String>::new());
        let finals = Mutex::new(Vec::<String>::new());
        let passes = Mutex::new(Vec::<usize>::new());

        run_goal_loop(
            &cfg,
            initial,
            GoalRunMode::Start {
                objective: "Create impl.txt with greeting and edge-case handling".to_string(),
                check_cmd: "test -f impl.txt".to_string(),
                use_oracle: false,
            },
            &|ev| match ev {
                AgentEvent::Delta { text } => deltas.lock().unwrap().push(text.clone()),
                AgentEvent::Final { text } => finals.lock().unwrap().push(text.clone()),
                AgentEvent::LoopProgress { pass, .. } => passes.lock().unwrap().push(*pass),
                _ => {}
            },
            AgentHooks::default(),
        )
        .unwrap();
        srv.join().unwrap();

        assert_eq!(count.load(Ordering::Relaxed), 7);
        assert!(
            deltas.lock().unwrap().is_empty(),
            "goal passes must not flash premature Delta text"
        );
        assert_eq!(finals.lock().unwrap().len(), 1);
        assert!(finals.lock().unwrap()[0].contains("Goal Verified & Achieved"));
        assert!(passes.lock().unwrap().contains(&2), "must have rolled into pass 2 after analyst caught C2");

        let state = load_goal_state(&sd).unwrap();
        assert_eq!(state.status, GoalStatus::Achieved);
        assert_eq!(state.iteration, 2);
        assert_eq!(state.passed_criteria_count(), 2);
        assert!(state.isolated);

        // User's main repo is still clean; verified changes live in wt-goal.
        assert!(!repo.join("impl.txt").exists());
        let wt_root = PathBuf::from(state.worktree_path.as_deref().unwrap());
        let wt_impl = fs::read_to_string(wt_root.join("impl.txt")).unwrap();
        assert!(wt_impl.contains("hello") && wt_impl.contains("edge-case-ok"));

        // Apply wt-goal cleanly to the user's repo.
        apply_goal_worktree(&repo, &sd, &wt_root).unwrap();
        let applied = fs::read_to_string(repo.join("impl.txt")).unwrap();
        assert!(applied.contains("hello") && applied.contains("edge-case-ok"));
        assert!(!wt_root.exists());

        let _ = fs::remove_dir_all(&root);
    }
}
