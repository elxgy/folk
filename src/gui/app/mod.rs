// Core FolkApp state, event/domain types, and shared filesystem helpers.
pub(crate) mod commands;
mod context_ops;
pub(crate) mod events;
pub(crate) mod init;
pub(crate) mod probes;
pub(crate) mod projects;
pub(crate) mod runner;
pub(crate) mod sessions;
pub(crate) mod state;
pub(crate) mod update;
pub(crate) mod wake;
pub(crate) mod workspace_ops;

#[allow(unused_imports)]
pub(crate) use events::apply_subagent_progress;
#[allow(unused_imports)]
pub(crate) use init::resolve_gui_config;
pub(crate) use state::*;
pub(crate) use wake::RepaintWake;

use crate::gui::file_viewer::FileView;
use crate::gui::persistence::PresetEntry;
#[allow(unused_imports)]
use crate::gui::right_panel::{self, GitStatusSnapshot};
#[allow(unused_imports)]
use crate::gui::theme::{Appearance, Theme, ThemeInfo};
use folk::agent::{
    self, AgentEvent, Config, OracleRequest, TurnTimings, UserQuestionRequest,
};
#[allow(unused_imports)]
use folk::json::Value;
#[allow(unused_imports)]
use folk::snapshots;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, Sender, SyncSender};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum RpTab {
    Overview,
    Files,
    Changes,
}

#[allow(dead_code)]
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ThoughtKey {
    Top(usize),
    Work(usize, usize),
    Subagent(usize, usize),
}

pub(crate) struct ProbeDone {
    pub(crate) base: String,
    pub(crate) map_model: bool,
    pub(crate) previous: String,
    pub(crate) label: String,
    pub(crate) health: Option<agent::ServerHealth>,
    pub(crate) slot_status: Option<agent::SlotStatus>,
    pub(crate) result: Result<(Vec<agent::ModelInfo>, usize), String>,
}

#[allow(dead_code)]
#[derive(Clone)]
pub(crate) struct ProjectDraft {
    pub(crate) id: u64,
    pub(crate) project: String,
    pub(crate) text: String,
    pub(crate) created_seq: u64,
}

#[derive(Copy, Clone, PartialEq)]
pub(crate) enum AddProjectOrigin {
    Sidebar,
    Settings,
    ProjectPicker,
}

#[derive(Clone)]
pub(crate) struct ToastEntry {
    pub(crate) msg: String,
    pub(crate) is_error: bool,
    pub(crate) at: Instant,
}

#[derive(Clone)]
pub(crate) enum PaletteAction {
    NewThread,
    NewThreadNoProject,
    ToggleSidebar,
    ToggleRightPanel,
    ToggleChangesView,
    ToggleTerminal,
    OpenTerminal,
    FindInThread,
    BranchThread,
    ToggleStash,
    CompactContext,
    OpenGoal,
    PlanWithOracle,
    Checkpoint,
    OpenSettings(u8),
    OpenProjectSettings(String),
    ToggleAppearance,
    SelectTheme(String),
    AttachFile,
    CycleLoopMode,
    AddProject,
    WidgetWithAgent,
    NewWidget,
    OpenSession(PathBuf),
    SwitchProject(String),
}

#[allow(dead_code)]
#[derive(Clone)]
pub(crate) struct ProjectSuggestion {
    pub(crate) is_parent: bool,
    pub(crate) label: String,
    pub(crate) complete: String,
    pub(crate) existing: bool,
}

#[derive(Clone)]
pub(crate) enum ProjectPathState {
    Empty,
    Existing { path: String },
    New { path: String },
    NotFound { raw: String },
    File { raw: String },
    Error { msg: String },
}

pub(crate) enum GuiEvent {
    Agent(AgentEvent),
    InitialContext(agent::ContextBreakdown),
    TranscriptRewound {
        lines: Vec<String>,
        reply_ids: Vec<String>,
    },
    ContextUpdated {
        detail: String,
        breakdown: agent::ContextBreakdown,
        lines: Option<Vec<String>>,
        reply_ids: Option<Vec<String>>,
    },
    AskUser {
        req: UserQuestionRequest,
        reply: SyncSender<Result<String, String>>,
    },
    ConfirmOracle {
        req: OracleRequest,
        reply: SyncSender<bool>,
    },
    ConfirmBash {
        req: agent::DestructiveCommand,
        reply: SyncSender<bool>,
    },
    OracleDirect {
        kind: String,
        model: String,
        result: Result<String, String>,
        elapsed_secs: u64,
    },
    OraclePlanReady {
        model: String,
        task: String,
        result: Result<(String, usize), String>,
        elapsed_secs: u64,
    },
    Failed(String),
    Done,
}

pub(crate) type PendingQuestion = (
    UserQuestionRequest,
    SyncSender<Result<String, String>>,
    Vec<bool>,
    String,
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SubagentState {
    Queued,
    Running,
    Done,
    Error,
}

#[derive(Clone, Debug)]
pub(crate) struct LiveSubagent {
    pub(crate) role: String,
    pub(crate) task: String,
    pub(crate) worktree: bool,
    pub(crate) slot_id: Option<i32>,
    pub(crate) status: SubagentState,
    pub(crate) detail: String,
    pub(crate) steps: usize,
    pub(crate) started: Instant,
    pub(crate) finished_secs: Option<u64>,
}

pub(crate) struct ActiveRun {
    pub(crate) rx: Receiver<GuiEvent>,
    pub(crate) steer_tx: Sender<String>,
    pub(crate) pending_steers: Vec<String>,
    pub(crate) is_goal: bool,
    pub(crate) cancel: Arc<AtomicBool>,
    pub(crate) started: Instant,
    pub(crate) partial: String,
    pub(crate) reasoning: String,
    pub(crate) live_tool_cmd: Option<String>,
    pub(crate) live_tool_out: String,
    pub(crate) live_status: Option<String>,
    pub(crate) live_subagents: Vec<LiveSubagent>,
    pub(crate) active_delegate_header: Option<String>,
    pub(crate) turn_count: usize,
    pub(crate) tok_chars: usize,
    pub(crate) first_tok_at: Option<Instant>,
    pub(crate) last_tok_s: Option<f32>,
    pub(crate) ctx_tokens: usize,
    pub(crate) ctx_measured: bool,
    pub(crate) last_prompt_tokens: Option<usize>,
    pub(crate) ctx_breakdown: agent::ContextBreakdown,
    pub(crate) last_timings: TurnTimings,
    pub(crate) lines_cache: Vec<String>,
    pub(crate) queued: Vec<(String, Vec<agent::Attachment>)>,
    pub(crate) last_prompt: String,
    pub(crate) pending_question: Option<PendingQuestion>,
    pub(crate) pending_oracle: Option<(OracleRequest, SyncSender<bool>)>,
    pub(crate) pending_bash: Option<(agent::DestructiveCommand, SyncSender<bool>)>,
}

pub(crate) const PROBE_RETRY_OFFLINE: Duration = Duration::from_secs(2);
pub(crate) const PROBE_REFRESH_ACTIVE: Duration = Duration::from_secs(2);
pub(crate) const PROBE_REFRESH_ONLINE: Duration = Duration::from_secs(20);
pub(crate) const FILE_INDEX_CAP: usize = 2000;
pub(crate) const FILE_INDEX_TTL: Duration = Duration::from_secs(30);

pub(crate) fn mtime_of(p: &Path) -> Option<SystemTime> {
    fs::metadata(p).and_then(|m| m.modified()).ok()
}

pub(crate) fn dir_usage(dir: &Path) -> (usize, u64) {
    let mut count = 0usize;
    let mut bytes = 0u64;
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            if let Ok(md) = e.metadata() {
                if md.is_dir() {
                    let (c, b) = dir_usage(&e.path());
                    count += c;
                    bytes += b;
                } else {
                    count += 1;
                    bytes += md.len();
                }
            }
        }
    }
    (count, bytes)
}

pub(crate) fn walk_files(root: &Path, dir: &Path, out: &mut Vec<String>, cap: usize) {
    if out.len() >= cap {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name().to_string_lossy().to_lowercase());
    for e in entries {
        if out.len() >= cap {
            return;
        }
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name == "target" || name == "node_modules" {
            continue;
        }
        let p = e.path();
        if p.is_dir() {
            walk_files(root, &p, out, cap);
        } else if let Ok(rel) = p.strip_prefix(root) {
            out.push(rel.display().to_string());
        }
    }
}

pub(crate) fn resolve_attachment_path(
    session_dir: Option<&Path>,
    workdir: &Path,
    name: &str,
) -> Option<PathBuf> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }
    let rel = Path::new(trimmed);
    if rel
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return None;
    }
    let base = rel.file_name().and_then(|s| s.to_str())?;
    let suffix = format!("-{base}");
    if let Some(sd) = session_dir {
        let att_dir = sd.join("attachments");
        if let Ok(rd) = fs::read_dir(&att_dir) {
            let mut matches: Vec<PathBuf> = rd
                .flatten()
                .filter_map(|e| {
                    let p = e.path();
                    if !p.is_file() {
                        return None;
                    }
                    let fname = e.file_name().to_string_lossy().to_string();
                    (fname == base || fname.ends_with(&suffix)).then_some(p)
                })
                .collect();
            matches.sort();
            if let Some(found) = matches.pop() {
                return Some(found);
            }
        }
    }
    if rel.is_relative() {
        let p = workdir.join(rel);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

pub(crate) struct FolkApp {
    // Core conversation & transcript state
    pub(crate) cfg: Config,
    pub(crate) lines: Vec<String>,
    pub(crate) final_reply_ids: Vec<String>,
    pub(crate) follow: bool,
    pub(crate) scroll_to_bottom_now: bool,
    pub(crate) live_thinking_open: bool,
    pub(crate) open_thoughts: HashSet<ThoughtKey>,
    pub(crate) expanded_tools: HashSet<usize>,
    pub(crate) auto_expanded_tools: HashSet<usize>,
    pub(crate) last_timings: TurnTimings,

    // Workspace projects, sessions & background runs
    pub(crate) no_project_active: bool,
    pub(crate) default_project: String,
    pub(crate) projects: Vec<String>,
    pub(crate) project_settings: HashMap<String, agent::ProjectConfig>,
    pub(crate) presets: Vec<PresetEntry>,
    pub(crate) sessions: Vec<(PathBuf, String, String)>,
    pub(crate) unread_sessions: HashSet<PathBuf>,
    pub(crate) runs: HashMap<PathBuf, ActiveRun>,
    pub(crate) run_reply_ids: HashMap<PathBuf, Vec<String>>,

    // Top-level chrome & async wake bridge
    pub(crate) wake: RepaintWake,
    pub(crate) any_modal_open: bool,
    pub(crate) was_focused: bool,
    pub(crate) last_window_title: String,
    pub(crate) toasts: VecDeque<ToastEntry>,
    pub(crate) open_file: Option<FileView>,
    pub(crate) lightbox_image: Option<(PathBuf, String)>,

    // Domain sub-states (disjointly borrowable)
    pub(crate) composer: ComposerState,
    pub(crate) side: SidebarState,
    pub(crate) rp: RightPanelState,
    pub(crate) server: ServerProbeState,
    pub(crate) git: GitWorkspaceState,
    pub(crate) theme_ui: ThemeUiState,
    pub(crate) caches: UiCaches,
    pub(crate) settings: SettingsUiState,
    pub(crate) oracle: OracleUiState,
    pub(crate) searxng: SearxngUiState,
    pub(crate) widget_editor: WidgetEditorState,
    pub(crate) commit: CommitModalState,
    pub(crate) add_project: AddProjectState,
    pub(crate) attach_picker: AttachPickerState,
    pub(crate) palette: PaletteState,
    pub(crate) picker: ProjectPickerState,
    pub(crate) terminal: crate::gui::terminal::TerminalManager,
    pub(crate) thread_find: ThreadFindState,
    pub(crate) dialogs: DialogsState,
    pub(crate) demo: DemoState,
}

impl FolkApp {
    pub(crate) fn set_rp_tab(&mut self, tab: RpTab) {
        self.rp.tab = tab;
        if tab == RpTab::Overview {
            self.rp.widgets_unseen = false;
        } else if tab == RpTab::Changes {
            self.request_git_refresh(true);
        }
    }

    pub(crate) fn cached(&mut self, key: String, read: impl FnOnce() -> String) -> String {
        let ttl = Duration::from_millis(2000);
        if let Some((t, v)) = self.caches.io.get(&key) {
            if t.elapsed() < ttl {
                return v.clone();
            }
        }
        let v = read();
        self.caches.io.insert(key, (Instant::now(), v.clone()));
        v
    }

    pub(crate) fn active_terminal_key(&self) -> String {
        if let Some(ref sd) = self.cfg.session_dir {
            return format!("session:{}", sd.display());
        }
        if let Some(id) = self.side.active_draft {
            return format!("draft:{id}");
        }
        format!("workspace:{}", self.cfg.workdir.display())
    }

    pub(crate) fn toggle_terminal(&mut self) {
        let key = self.active_terminal_key();
        let cwd = self.cfg.workdir.clone();
        let wake = self.wake.clone();
        match self.terminal.open_or_toggle(&key, &cwd, &wake) {
            Ok(false) => {
                self.composer.want_focus = true;
            }
            Ok(true) => {}
            Err(e) => self.toast(&e, true),
        }
    }

    pub(crate) fn has_any_modal(&self) -> bool {
        self.settings.open
            || self.add_project.open
            || self.attach_picker.open
            || self.palette.open
            || self.widget_editor.open
            || self.dialogs.widget_agent_request.is_some()
            || self.dialogs.goal_modal.is_some()
            || self.dialogs.rename_target.is_some()
            || self.dialogs.confirm_delete.is_some()
            || self.dialogs.confirm_undo.is_some()
            || self.dialogs.confirm_revert.is_some()
            || self.commit.open
            || self.lightbox_image.is_some()
    }
}
