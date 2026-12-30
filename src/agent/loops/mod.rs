// Iterative "artificial loop" modes for local models: Auto, Deep, Race, and unbounded Goal mode.
mod auto_deep;
mod critic;
mod git;
pub mod goal;
mod race;
#[cfg(test)]
mod tests;
mod verify;

pub use goal::{
    apply_goal_worktree, cleanup_goal_pass_dirs, discard_goal, goal_state_path, load_goal_state,
    parse_goal_command, read_goal_worktree_patch, remove_goal_state, remove_goal_worktree,
    run_goal_loop, save_goal_state, try_read_goal_worktree_patch, worktree_changed_files,
    CriterionStatus, GoalCommand, GoalCriterion, GoalLedgerEntry, GoalRunMode, GoalState,
    GoalStatus, GOAL_WORKTREE_NAME,
};
pub use verify::{
    command_exists, detect_project_check_label, detect_verify_cmd, detect_verify_spec,
    detect_verify_specs, effective_verify_summary, format_check_labels, VerifySpec,
};

use crate::agent::{run_agent_with_hooks, AgentEvent, AgentHooks, Config};
use crate::json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopMode {
    Off,
    Auto,
    Deep,
    Race,
}

impl LoopMode {
    pub fn as_str(self) -> &'static str {
        match self {
            LoopMode::Off => "off",
            LoopMode::Auto => "auto",
            LoopMode::Deep => "deep",
            LoopMode::Race => "race",
        }
    }

    pub fn parse_opt(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" | "none" | "single" => Some(LoopMode::Off),
            "auto" | "smart" | "refine" | "review" | "verify" | "test" => Some(LoopMode::Auto),
            "deep" | "think" | "recurrent" | "critique" | "critic" => Some(LoopMode::Deep),
            "race" | "tournament" | "parallel" => Some(LoopMode::Race),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            LoopMode::Off => "Single",
            LoopMode::Auto => "Auto",
            LoopMode::Deep => "Critique",
            LoopMode::Race => "Parallel",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            LoopMode::Off => "One direct pass — no background re-thinking or checks.",
            LoopMode::Auto => "Statically checks touched languages, then runs a fresh-context second look on substantial work.",
            LoopMode::Deep => "Drafts an approach, challenges it from an adversarial angle in a background pass, then synthesizes and checks edits.",
            LoopMode::Race => "Tries independent git worktree approaches at varied temperatures, statically checks each, and applies the best patch.",
        }
    }

    pub fn all() -> [LoopMode; 4] {
        [LoopMode::Off, LoopMode::Auto, LoopMode::Deep, LoopMode::Race]
    }

    pub fn next(self) -> Self {
        match self {
            LoopMode::Off => LoopMode::Auto,
            LoopMode::Auto => LoopMode::Deep,
            LoopMode::Deep => LoopMode::Race,
            LoopMode::Race => LoopMode::Off,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoopConfig {
    pub mode: LoopMode,
    pub max_passes: usize,
    /// Optional one-off override (e.g. CLI `--verify-cmd` or `/verify <cmd>`); blank uses auto-detect.
    pub verify_cmd: String,
}

impl Default for LoopConfig {
    fn default() -> Self {
        LoopConfig {
            mode: LoopMode::Off,
            max_passes: 2,
            verify_cmd: String::new(),
        }
    }
}

/// Entry point supporting `Off`, `Auto`, `Deep`, and `Race`.
pub fn run_agent_with_loop(
    cfg: &Config,
    initial: Vec<Value>,
    on_event: &(dyn Fn(&AgentEvent) + Sync),
    hooks: AgentHooks,
) -> Result<(), String> {
    let _writer = crate::agent::leases::session_writer(cfg)?;
    if cfg.depth > 0 || cfg.loop_cfg.mode == LoopMode::Off {
        return run_agent_with_hooks(cfg, initial, on_event, hooks);
    }
    match cfg.loop_cfg.mode {
        LoopMode::Off => run_agent_with_hooks(cfg, initial, on_event, hooks),
        LoopMode::Auto => auto_deep::run_auto_loop(cfg, initial, on_event, hooks),
        LoopMode::Deep => auto_deep::run_deep_loop(cfg, initial, on_event, hooks),
        LoopMode::Race => race::run_race_loop(cfg, initial, on_event, hooks),
    }
}
