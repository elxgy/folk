//! Cohesive domain sub-structs owned by `FolkApp` so modals, panels, caches,
//! and background probe state stay grouped and disjointly borrowable.
#![allow(dead_code)]
use super::{AddProjectOrigin, ProbeDone, ProjectDraft, ProjectSuggestion, RpTab};
use crate::gui::modals::goal::GoalModalRequest;
use crate::gui::modals::widget_agent::WidgetAgentRequest;
use crate::gui::right_panel::{self, GitStatusSnapshot};
use crate::gui::theme::{Appearance, Theme, ThemeInfo};
use folk::agent::{self, OracleRequest, UserQuestionRequest};
use folk::json::Value;
use folk::snapshots;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Instant, SystemTime};

pub(crate) struct ComposerState {
    pub(crate) input: String,
    pub(crate) focused: bool,
    pub(crate) want_focus: bool,
    pub(crate) reset_undo: bool,
    pub(crate) cursor_end: bool,
    pub(crate) popup_dismissed_for: Option<String>,
    pub(crate) slash_sel: usize,
    pub(crate) mention_sel: usize,
    pub(crate) pending_attachments: Vec<agent::Attachment>,
    pub(crate) pending_attachment_sources: HashMap<PathBuf, PathBuf>,
    pub(crate) clipboard_paste_seq: usize,
    pub(crate) attach_tx: Sender<Vec<PathBuf>>,
    pub(crate) attach_rx: Receiver<Vec<PathBuf>>,
    pub(crate) attach_ready_tx: Sender<(Option<PathBuf>, Result<agent::Attachment, String>)>,
    pub(crate) attach_ready_rx: Receiver<(Option<PathBuf>, Result<agent::Attachment, String>)>,
    pub(crate) stashed_prompts: Vec<String>,
    pub(crate) stash_popup_open: bool,
    pub(crate) loop_menu_open: bool,
    pub(crate) model_menu_open: bool,
    pub(crate) ask_collapsed: bool,
    pub(crate) ask_auto_submit_seq: u64,
    pub(crate) last_prompt: Option<String>,
    pub(crate) drafts: HashMap<String, String>,
    pub(crate) drafts_dirty: bool,
    pub(crate) drafts_dirty_at: Option<Instant>,
}

pub(crate) struct SidebarState {
    pub(crate) open: bool,
    pub(crate) width: f32,
    pub(crate) dirty: bool,
    pub(crate) find_text: String,
    pub(crate) expanded: HashSet<String>,
    pub(crate) show_all: HashSet<String>,
    pub(crate) expanded_projects: HashSet<String>,
    pub(crate) show_all_projects: HashSet<String>,
    pub(crate) scroll_to_project: Option<String>,
    pub(crate) pending_drafts: Vec<ProjectDraft>,
    pub(crate) next_draft_id: u64,
    pub(crate) active_draft: Option<u64>,
}

pub(crate) struct RightPanelState {
    pub(crate) open: bool,
    pub(crate) width: Option<f32>,
    pub(crate) dirty: bool,
    pub(crate) tab: RpTab,
    pub(crate) add_widget_menu_open: bool,
    pub(crate) open_widget_menu: Option<String>,
    pub(crate) widgets_unseen: bool,
    pub(crate) tasks_collapsed: bool,
    pub(crate) tasks_show_all_for: Option<PathBuf>,
    pub(crate) plan_cache: Option<right_panel::SessionFile<Vec<(gpui::SharedString, String)>>>,
    pub(crate) goal_collapsed: bool,
    pub(crate) goal_cache: Option<right_panel::SessionFile<Option<std::sync::Arc<agent::GoalState>>>>,
    pub(crate) subagents_collapsed: bool,
    pub(crate) expanded_subagent_rows: HashSet<String>,
    pub(crate) ctx_tokens: usize,
    pub(crate) ctx_measured: bool,
    pub(crate) last_prompt_tokens: Option<usize>,
    pub(crate) ctx_breakdown: agent::ContextBreakdown,
    pub(crate) ctx_expanded: bool,
    pub(crate) overview_scroll_to_top: bool,
    pub(crate) files_filter: String,
    pub(crate) file_index: Vec<String>,
    pub(crate) file_index_root: Option<PathBuf>,
    pub(crate) file_index_at: Option<Instant>,
    pub(crate) file_index_tx: Sender<(PathBuf, Vec<String>)>,
    pub(crate) file_index_rx: Receiver<(PathBuf, Vec<String>)>,
    pub(crate) file_index_pending: bool,
    pub(crate) custom: Vec<Value>,
    pub(crate) native_widgets: right_panel::widget_ui::NativeWidgets,
    pub(crate) widgets_mtime: Option<SystemTime>,
    pub(crate) last_widgets_poll: Instant,
    pub(crate) widgets_collapsed: HashSet<String>,
    pub(crate) floating_widgets: HashMap<String, crate::gui::persistence::FloatingWidgetLayout>,
    pub(crate) next_widget_z: u64,
    pub(crate) list_tx: Sender<(String, bool, String)>,
    pub(crate) list_rx: Receiver<(String, bool, String)>,
    pub(crate) list_pending: HashSet<String>,
    pub(crate) list_cache: HashMap<String, (Instant, bool, String)>,
}

pub(crate) struct ServerProbeState {
    pub(crate) probe_tx: Sender<ProbeDone>,
    pub(crate) probe_rx: Receiver<ProbeDone>,
    pub(crate) probe_pending: bool,
    pub(crate) probe_explicit: bool,
    pub(crate) next_auto_probe: Instant,
    pub(crate) health: Option<agent::ServerHealth>,
    pub(crate) basalt_action_pending: bool,
    pub(crate) basalt_action_tx: Sender<Result<String, String>>,
    pub(crate) basalt_action_rx: Receiver<Result<String, String>>,
    pub(crate) basalt_bin_present: bool,
    pub(crate) ctx_window: usize,
    pub(crate) slots: usize,
    pub(crate) slots_busy: Option<usize>,
    pub(crate) last_ctx_window_base: String,
    pub(crate) last_ctx_window_model: String,
    pub(crate) model: String,
    pub(crate) probed_models: Vec<agent::ModelInfo>,
    pub(crate) probed_efforts: Vec<String>,
    pub(crate) ok: bool,
    pub(crate) probed_once: bool,
}

pub(crate) struct GitWorkspaceState {
    pub(crate) tx: Sender<GitStatusSnapshot>,
    pub(crate) rx: Receiver<GitStatusSnapshot>,
    pub(crate) pending: bool,
    pub(crate) status: Option<GitStatusSnapshot>,
    pub(crate) next_refresh: Instant,
    pub(crate) worktree_tx: Sender<(
        PathBuf,
        Vec<right_panel::WorktreeItem>,
        Vec<right_panel::RaceCandidateItem>,
    )>,
    pub(crate) worktree_rx: Receiver<(
        PathBuf,
        Vec<right_panel::WorktreeItem>,
        Vec<right_panel::RaceCandidateItem>,
    )>,
    pub(crate) worktree_pending: bool,
    pub(crate) session_artifacts_cache: Option<(
        PathBuf,
        Instant,
        Vec<right_panel::WorktreeItem>,
        Vec<right_panel::RaceCandidateItem>,
    )>,
}

pub(crate) struct ThemeUiState {
    pub(crate) ui_scale: f32,
    pub(crate) chat_max_w: f32,
    pub(crate) density_compact: bool,
    pub(crate) themes: Vec<ThemeInfo>,
    pub(crate) theme_id: String,
    pub(crate) appearance: Appearance,
    pub(crate) active_theme: Theme,
}

pub(crate) struct UiCaches {
    pub(crate) session_cwd: HashMap<PathBuf, (Instant, Option<SystemTime>, Option<String>)>,
    pub(crate) canonical_path: HashMap<PathBuf, (Instant, String)>,
    pub(crate) attachments: HashMap<(Option<PathBuf>, String), Option<PathBuf>>,
    pub(crate) custom_commands: Option<(PathBuf, Instant, Vec<agent::CustomCommand>)>,
    pub(crate) project_file: HashMap<String, (Instant, Option<agent::ProjectConfig>)>,
    pub(crate) project_check: HashMap<String, (Instant, Option<String>)>,
    pub(crate) search: HashMap<PathBuf, (Instant, Option<SystemTime>, String, String)>,
    pub(crate) io: HashMap<String, (Instant, String)>,
    pub(crate) dir: HashMap<String, (Instant, Vec<String>, Vec<String>)>,
}

pub(crate) struct SettingsUiState {
    pub(crate) open: bool,
    pub(crate) tab: u8,
    pub(crate) model_field: String,
    pub(crate) base_url_field: String,
    pub(crate) api_key_field: String,
    pub(crate) reasoning_effort_field: String,
    pub(crate) max_turns_field: String,
    pub(crate) temperature_field: String,
    pub(crate) max_tokens_field: String,
    pub(crate) compact_threshold_field: String,
    pub(crate) search_url_field: String,
    pub(crate) search_api_key_field: String,
    pub(crate) workdir_field: String,
    pub(crate) project: Option<String>,
    pub(crate) project_verify_field: String,
    pub(crate) project_custom_verify: bool,
    pub(crate) advanced_open: HashSet<String>,
    pub(crate) search: String,
    pub(crate) oracle_revealed: bool,
    pub(crate) pi_presets_available: bool,
}

pub(crate) struct OracleUiState {
    pub(crate) model_field: String,
    pub(crate) agent_field: String,
    pub(crate) max_calls_field: String,
    pub(crate) probe_tx: Sender<Result<agent::OpenCodeCatalog, String>>,
    pub(crate) probe_rx: Receiver<Result<agent::OpenCodeCatalog, String>>,
    pub(crate) probe_pending: bool,
    pub(crate) probe_toast: bool,
    pub(crate) probed_once: bool,
    pub(crate) catalog: Option<agent::OpenCodeCatalog>,
    pub(crate) probe_error: Option<String>,
    pub(crate) picker_open: bool,
    pub(crate) picker_sel: usize,
    pub(crate) filter: String,
}

pub(crate) struct SearxngUiState {
    pub(crate) probe_tx: Sender<agent::SearxngStatus>,
    pub(crate) probe_rx: Receiver<agent::SearxngStatus>,
    pub(crate) probe_pending: bool,
    pub(crate) probed_once: bool,
    pub(crate) status: Option<agent::SearxngStatus>,
    pub(crate) action_tx: Sender<Result<String, String>>,
    pub(crate) action_rx: Receiver<Result<String, String>>,
    pub(crate) action_pending: Option<&'static str>,
}

pub(crate) struct WidgetEditorState {
    pub(crate) open: bool,
    pub(crate) edit_id: Option<String>,
    pub(crate) name: String,
    pub(crate) kind: String,
    pub(crate) scope: String,
    pub(crate) spec: String,
    pub(crate) file_mode: bool,
    pub(crate) show_source: bool,
    pub(crate) command: String,
    pub(crate) refresh_secs: u32,
    pub(crate) error: String,
    pub(crate) test_tx: Sender<(u64, bool, String)>,
    pub(crate) test_rx: Receiver<(u64, bool, String)>,
    pub(crate) test_pending: bool,
    pub(crate) test_epoch: u64,
    pub(crate) test_output: Option<(bool, String)>,
}

pub(crate) struct CommitModalState {
    pub(crate) open: bool,
    pub(crate) message: String,
    pub(crate) unsigned: bool,
    pub(crate) selected: HashSet<String>,
    pub(crate) draft_pending: bool,
    pub(crate) draft_tx: Sender<Result<String, String>>,
    pub(crate) draft_rx: Receiver<Result<String, String>>,
}

pub(crate) struct AddProjectState {
    pub(crate) open: bool,
    pub(crate) origin: AddProjectOrigin,
    pub(crate) field: String,
    pub(crate) error: String,
    pub(crate) sel: Option<usize>,
    pub(crate) tried_submit: bool,
    pub(crate) suggest_key: String,
    pub(crate) suggestions: Vec<ProjectSuggestion>,
}

pub(crate) struct PaletteState {
    pub(crate) open: bool,
    pub(crate) query: String,
    pub(crate) sel: usize,
}

pub(crate) struct ProjectPickerState {
    pub(crate) open: bool,
    pub(crate) query: String,
    pub(crate) sel: Option<usize>,
}

#[derive(Clone, Debug)]
pub(crate) struct AttachDirEntry {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
    pub(crate) is_dir: bool,
    pub(crate) size: Option<u64>,
}

pub(crate) struct AttachPickerState {
    pub(crate) open: bool,
    pub(crate) query: String,
    pub(crate) browse_mode: bool,
    pub(crate) show_hidden: bool,
    pub(crate) current_dir: PathBuf,
    pub(crate) selected: Vec<PathBuf>,
    pub(crate) sel: usize,
    pub(crate) dir_cache_key: Option<(PathBuf, String, bool)>,
    pub(crate) dir_cache: Vec<AttachDirEntry>,
    pub(crate) dir_cache_truncated: bool,
}

pub(crate) struct ThreadFindState {
    pub(crate) open: bool,
    pub(crate) query: String,
    pub(crate) idx: usize,
    pub(crate) scroll_to: bool,
}

pub(crate) struct DialogsState {
    pub(crate) rename_target: Option<PathBuf>,
    pub(crate) rename_text: String,
    pub(crate) confirm_delete: Option<PathBuf>,
    pub(crate) confirm_undo: Option<(PathBuf, snapshots::Snapshot)>,
    pub(crate) confirm_revert: Option<(String, String)>,
    pub(crate) widget_agent_request: Option<WidgetAgentRequest>,
    pub(crate) goal_modal: Option<GoalModalRequest>,
}

pub(crate) struct DemoState {
    pub(crate) mode: bool,
    pub(crate) task: Option<String>,
    pub(crate) script: Vec<String>,
    pub(crate) next_run_at: Option<Instant>,
    pub(crate) question: Option<(UserQuestionRequest, Vec<bool>, String)>,
    pub(crate) oracle_confirm: Option<OracleRequest>,
    pub(crate) bash_confirm: Option<agent::DestructiveCommand>,
}
