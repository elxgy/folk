use crate::agent::{DestructiveCommand, OracleRequest, TurnTimings};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Receiver;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct UserQuestionOption {
    pub label: String,
    pub description: String,
}

#[derive(Clone, Debug)]
pub struct UserQuestionRequest {
    pub header: String,
    pub question: String,
    pub options: Vec<UserQuestionOption>,
    pub multi_select: bool,
}

#[derive(Default)]
pub struct AgentHooks {
    pub cancel: Option<Arc<AtomicBool>>,
    pub steer_rx: Option<Receiver<String>>,
    pub confirm_oracle: Option<Arc<dyn Fn(OracleRequest) -> bool + Send + Sync>>,
    pub confirm_bash: Option<Arc<dyn Fn(DestructiveCommand) -> bool + Send + Sync>>,
    pub ask_user:
        Option<Arc<dyn Fn(UserQuestionRequest) -> Result<String, String> + Send + Sync>>,
}

#[derive(Clone)]
pub enum AgentEvent {
    Delta {
        text: String,
    },
    Reasoning {
        text: String,
    },
    Notice {
        detail: String,
    },
    Pruned {
        detail: String,
    },
    Compaction {
        ok: bool,
        detail: String,
    },
    Turn {
        n: usize,
        context_tokens: usize,
        context_measured: bool,
        last_prompt_tokens: Option<usize>,
        breakdown: super::ContextBreakdown,
        prompt_tokens: usize,
        completion_tokens: usize,
        elapsed_secs: u64,
        timings: TurnTimings,
    },
    ToolCall {
        n: usize,
        name: String,
        command: String,
    },
    ToolOutputChunk {
        n: usize,
        chunk: String,
    },
    ToolResult {
        n: usize,
        output: String,
    },
    SubagentProgress {
        role: String,
        detail: String,
    },
    Steer {
        text: String,
    },
    Oracle {
        kind: String,
        model: String,
        summary: String,
        elapsed_secs: u64,
    },
    LoopProgress {
        mode: String,
        pass: usize,
        total: usize,
        detail: String,
    },
    Final {
        text: String,
    },
    Warning {
        message: String,
    },
    Error {
        message: String,
    },
}
