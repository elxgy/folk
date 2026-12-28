// folk-gui state, per-thread concurrent runs, slash commands, @file cache, live theme engine, settings precedence, and eframe::App loop.
pub(crate) mod chat;
pub(crate) mod file_viewer;
pub(crate) mod modals;
pub(crate) mod persistence;
pub(crate) mod render;
pub(crate) mod right_panel;
pub(crate) mod settings;
pub(crate) mod sidebar;
pub(crate) mod theme;

use eframe::egui::{self, CornerRadius, Sense, Stroke};
use file_viewer::{load_diff_view, load_file_view, FileView};
use folk::agent::{
    self, AgentEvent, AgentHooks, Config, OracleRequest, TurnTimings, UserQuestionOption,
    UserQuestionRequest,
};
use folk::http::parse_base_url;
use folk::json::{self, Value};
use folk::snapshots;
use persistence::*;
use right_panel::{fetch_git_status, ChangedFile, GitStatusSnapshot};
use std::collections::{HashMap, HashSet, VecDeque};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};
use theme::*;

pub(crate) struct ProbeDone {
    pub(crate) base: String,
    pub(crate) map_model: bool,
    pub(crate) previous: String,
    pub(crate) label: String,
    pub(crate) health: Option<agent::ServerHealth>,
    pub(crate) result: Result<(Vec<agent::ModelInfo>, usize), String>,
}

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
    ToggleSidebar,
    ToggleRightPanel,
    ToggleChangesView,
    FindInThread,
    BranchThread,
    ToggleStash,
    CompactContext,
    PlanWithOracle,
    Checkpoint,
    OpenSettings(u8),
    OpenProjectSettings(String),
    ToggleAppearance,
    SelectTheme(String),
    AttachFile,
    CycleLoopMode,
    AddProject,
    NewWidget,
    OpenSession(PathBuf),
    SwitchProject(String),
}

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
    Compacted(Result<(String, usize), String>),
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
    Running,
    Done,
    Error,
}

#[derive(Clone, Debug)]
pub(crate) struct LiveSubagent {
    pub(crate) role: String,
    pub(crate) task: String,
    pub(crate) worktree: bool,
    pub(crate) status: SubagentState,
    pub(crate) detail: String,
    pub(crate) steps: usize,
    pub(crate) started: Instant,
    pub(crate) finished_secs: Option<u64>,
}

pub(crate) fn apply_subagent_progress(list: &mut Vec<LiveSubagent>, role: &str, detail: &str) {
    if let Some(rest) = detail.strip_prefix("started") {
        let (worktree, task) = if let Some(after_wt) = rest.strip_prefix(" [worktree]: ") {
            (true, after_wt.trim().to_string())
        } else if let Some(after_colon) = rest.strip_prefix(": ") {
            (false, after_colon.trim().to_string())
        } else {
            (false, rest.trim().to_string())
        };
        list.push(LiveSubagent {
            role: role.to_string(),
            task: task.clone(),
            worktree,
            status: SubagentState::Running,
            detail: task,
            steps: 0,
            started: Instant::now(),
            finished_secs: None,
        });
        return;
    }
    let idx = list
        .iter()
        .rposition(|s| s.role == role && s.status == SubagentState::Running)
        .or_else(|| list.iter().rposition(|s| s.role == role));
    let Some(i) = idx else {
        let status = if detail == "done" {
            SubagentState::Done
        } else if detail.starts_with("error:") {
            SubagentState::Error
        } else {
            SubagentState::Running
        };
        list.push(LiveSubagent {
            role: role.to_string(),
            task: String::new(),
            worktree: false,
            status,
            detail: detail.to_string(),
            steps: usize::from(status == SubagentState::Running),
            started: Instant::now(),
            finished_secs: if status == SubagentState::Running { None } else { Some(0) },
        });
        return;
    };
    let s = &mut list[i];
    if detail == "done" {
        s.status = SubagentState::Done;
        s.finished_secs = Some(s.started.elapsed().as_secs());
    } else if let Some(err) = detail.strip_prefix("error:") {
        s.status = SubagentState::Error;
        s.detail = err.trim().to_string();
        s.finished_secs = Some(s.started.elapsed().as_secs());
    } else {
        s.steps += 1;
        s.detail = detail.to_string();
    }
}

pub(crate) struct ActiveRun {
    pub(crate) rx: Receiver<GuiEvent>,
    pub(crate) steer_tx: Sender<String>,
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
    pub(crate) lines_cache: Vec<String>,
    pub(crate) queued: Vec<(String, Vec<agent::Attachment>)>,
    pub(crate) last_prompt: String,
    pub(crate) pending_question: Option<PendingQuestion>,
    pub(crate) pending_oracle: Option<(OracleRequest, SyncSender<bool>)>,
    pub(crate) pending_bash: Option<(agent::DestructiveCommand, SyncSender<bool>)>,
}

const PROBE_RETRY_OFFLINE: Duration = Duration::from_secs(2);
const PROBE_REFRESH_ONLINE: Duration = Duration::from_secs(20);
const FILE_INDEX_CAP: usize = 2000;
const FILE_INDEX_TTL: Duration = Duration::from_secs(5);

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

fn walk_files(root: &Path, dir: &Path, out: &mut Vec<String>, cap: usize) {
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

pub(crate) fn load_png_texture(
    ctx: &egui::Context,
    cache: &mut HashMap<PathBuf, Option<(egui::TextureHandle, [usize; 2])>>,
    path: &Path,
    max_dim: u32,
) -> Option<(egui::TextureId, [usize; 2])> {
    if let Some(entry) = cache.get(path) {
        return entry.as_ref().map(|(h, sz)| (h.id(), *sz));
    }
    let loaded = (|| {
        let meta = fs::metadata(path).ok()?;
        if !meta.is_file() || meta.len() > 32 * 1024 * 1024 {
            return None;
        }
        let bytes = fs::read(path).ok()?;
        if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            return None;
        }
        let img = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).ok()?;
        let (orig_w, orig_h) = (img.width(), img.height());
        if orig_w == 0 || orig_h == 0 {
            return None;
        }
        let scaled = if orig_w > max_dim || orig_h > max_dim {
            img.resize(max_dim, max_dim, image::imageops::FilterType::Triangle)
        } else {
            img
        };
        let rgba = scaled.to_rgba8();
        let ci = egui::ColorImage::from_rgba_unmultiplied(
            [rgba.width() as usize, rgba.height() as usize],
            rgba.as_raw(),
        );
        let handle = ctx.load_texture(
            format!("img:{}:{}", path.display(), max_dim),
            ci,
            egui::TextureOptions::LINEAR,
        );
        Some((handle, [orig_w as usize, orig_h as usize]))
    })();
    let ret = loaded.as_ref().map(|(h, sz)| (h.id(), *sz));
    cache.insert(path.to_path_buf(), loaded);
    ret
}

/// Pure settings/env/CLI precedence resolver:
/// `defaults → settings.json → FOLK_* / MINAG_* env vars → CLI flags`.
pub(crate) fn resolve_gui_config(
    args: &[String],
    settings: &GuiSettings,
    cwd: &Path,
    env_get: impl Fn(&str) -> Option<String>,
) -> Config {
    let env_fm = |suffix: &str| -> Option<String> {
        env_get(&format!("FOLK_{suffix}")).or_else(|| env_get(&format!("MINAG_{suffix}")))
    };
    let default_workdir = if !settings.workdir.trim().is_empty()
        && PathBuf::from(settings.workdir.trim()).is_dir()
    {
        PathBuf::from(settings.workdir.trim())
    } else {
        cwd.to_path_buf()
    };
    let mut cfg = Config {
        base_url: settings.base_url.clone(),
        model: settings.model.clone(),
        api_key: settings.api_key.clone(),
        workdir: default_workdir,
        max_turns: settings.max_turns,
        temperature: settings.temperature,
        reasoning_effort: settings.reasoning_effort.clone(),
        max_tokens: if settings.max_tokens > 0 {
            settings.max_tokens
        } else {
            agent::DEFAULT_MAX_TOKENS
        },
        compact: settings.compact,
        compact_threshold: settings.compact_threshold,
        oracle: agent::OracleConfig {
            mode: settings.oracle_mode.clone(),
            model: settings.oracle_model.clone(),
            agent: settings.oracle_agent.clone(),
            max_calls: settings.oracle_max_calls.max(1),
            timeout_secs: 180,
        },
        loop_cfg: agent::LoopConfig {
            mode: agent::LoopMode::parse_opt(&settings.loop_mode).unwrap_or(agent::LoopMode::Auto),
            max_passes: settings.loop_max_passes.clamp(2, 5),
            verify_cmd: settings.loop_verify_cmd.clone(),
        },
        ..Config::default()
    };
    // Layer 3: FOLK_* (fallback MINAG_*) env overrides
    if let Some(v) = env_fm("LOOP_MODE") {
        if let Some(m) = agent::LoopMode::parse_opt(&v) {
            cfg.loop_cfg.mode = m;
        }
    }
    if let Some(v) = env_fm("LOOP_PASSES").and_then(|s| s.parse::<usize>().ok()) {
        cfg.loop_cfg.max_passes = v.clamp(2, 5);
    }
    if let Some(v) = env_fm("LOOP_VERIFY_CMD") {
        cfg.loop_cfg.verify_cmd = v.trim().to_string();
    }
    if let Some(v) = env_fm("ORACLE_MODE") {
        let m = v.trim().to_ascii_lowercase();
        if matches!(m.as_str(), "off" | "confirm" | "auto") {
            cfg.oracle.mode = m;
        }
    }
    if let Some(v) = env_fm("ORACLE_MODEL") {
        cfg.oracle.model = v.trim().to_string();
    }
    if let Some(v) = env_fm("ORACLE_AGENT") {
        cfg.oracle.agent = v.trim().to_string();
    }
    if let Some(v) = env_fm("ORACLE_MAX_CALLS").and_then(|s| s.parse::<usize>().ok()) {
        cfg.oracle.max_calls = v.clamp(1, 20);
    }
    if let Some(v) = env_fm("BASE_URL").filter(|s| !s.trim().is_empty()) {
        cfg.base_url = v;
    }
    if let Some(v) = env_fm("MODEL").filter(|s| !s.trim().is_empty()) {
        cfg.model = v;
    }
    if let Some(v) = env_fm("API_KEY") {
        cfg.api_key = v.trim().to_string();
    }
    if let Some(v) = env_fm("REASONING_EFFORT") {
        cfg.reasoning_effort = v.trim().to_string();
    }
    if let Some(v) = env_fm("MAX_TURNS").and_then(|s| s.parse().ok()) {
        if v > 0 {
            cfg.max_turns = v;
        }
    }
    if let Some(v) = env_fm("TEMPERATURE").and_then(|s| s.parse::<f64>().ok()) {
        if v.is_finite() && (0.0..=2.0).contains(&v) {
            cfg.temperature = v;
        }
    }
    if let Some(v) = env_fm("MAX_TOKENS").and_then(|s| s.parse().ok()) {
        if v > 0 {
            cfg.max_tokens = v;
        }
    }
    if let Some(v) = env_fm("COMPACT") {
        let low = v.trim().to_ascii_lowercase();
        if matches!(low.as_str(), "0" | "false" | "off" | "no") {
            cfg.compact = false;
        } else if matches!(low.as_str(), "1" | "true" | "on" | "yes") {
            cfg.compact = true;
        }
    }
    if let Some(v) = env_fm("COMPACT_THRESHOLD").and_then(|s| s.parse().ok()) {
        cfg.compact_threshold = v;
    }
    if let Some(v) = env_fm("WORKDIR").filter(|s| !s.trim().is_empty()) {
        cfg.workdir = PathBuf::from(v);
    }
    // Layer 4: explicit CLI flags
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--base-url" => {
                if let Some(v) = args.get(i + 1) {
                    cfg.base_url = v.clone();
                }
                i += 2;
            }
            "--model" => {
                if let Some(v) = args.get(i + 1) {
                    cfg.model = v.clone();
                }
                i += 2;
            }
            "--api-key" => {
                if let Some(v) = args.get(i + 1) {
                    cfg.api_key = v.clone();
                }
                i += 2;
            }
            "--reasoning-effort" => {
                if let Some(v) = args.get(i + 1) {
                    cfg.reasoning_effort = v.clone();
                }
                i += 2;
            }
            "--workdir" => {
                if let Some(v) = args.get(i + 1) {
                    cfg.workdir = PathBuf::from(v);
                }
                i += 2;
            }
            "--session" => {
                if let Some(v) = args.get(i + 1) {
                    cfg.session_dir = Some(PathBuf::from(v));
                }
                i += 2;
            }
            "--max-turns" => {
                if let Some(v) = args.get(i + 1).and_then(|s| s.parse().ok()) {
                    cfg.max_turns = v;
                }
                i += 2;
            }
            "--temperature" => {
                if let Some(v) = args.get(i + 1).and_then(|s| s.parse().ok()) {
                    cfg.temperature = v;
                }
                i += 2;
            }
            "--max-tokens" => {
                if let Some(v) = args.get(i + 1).and_then(|s| s.parse().ok()) {
                    cfg.max_tokens = v;
                }
                i += 2;
            }
            _ => i += 1,
        }
    }
    if let Ok(c) = fs::canonicalize(&cfg.workdir) {
        cfg.workdir = c;
    }
    cfg
}

pub(crate) struct FolkApp {
    pub(crate) cfg: Config,
    pub(crate) lines: Vec<String>,
    pub(crate) follow: bool,
    pub(crate) scroll_to_bottom_now: bool,
    pub(crate) live_thinking_open: bool,
    pub(crate) open_thoughts: HashSet<usize>,
    pub(crate) expanded_tools: HashSet<usize>,
    pub(crate) auto_expanded_tools: HashSet<usize>,
    pub(crate) input: String,
    pub(crate) show_settings: bool,
    pub(crate) model_field: String,
    pub(crate) base_url_field: String,
    pub(crate) api_key_field: String,
    pub(crate) reasoning_effort_field: String,
    pub(crate) max_turns_field: String,
    pub(crate) temperature_field: String,
    pub(crate) max_tokens_field: String,
    pub(crate) compact_threshold_field: String,
    pub(crate) oracle_model_field: String,
    pub(crate) oracle_agent_field: String,
    pub(crate) oracle_max_calls_field: String,
    pub(crate) oracle_probe_tx: Sender<Result<agent::OpenCodeCatalog, String>>,
    pub(crate) oracle_probe_rx: Receiver<Result<agent::OpenCodeCatalog, String>>,
    pub(crate) oracle_probe_pending: bool,
    pub(crate) oracle_probe_toast: bool,
    pub(crate) oracle_probed_once: bool,
    pub(crate) oracle_catalog: Option<agent::OpenCodeCatalog>,
    pub(crate) oracle_probe_error: Option<String>,
    pub(crate) oracle_model_picker_open: bool,
    pub(crate) oracle_model_picker_anchor: Option<egui::Rect>,
    pub(crate) oracle_model_filter: String,
    pub(crate) oracle_model_focus_search: bool,
    pub(crate) loop_menu_open: bool,
    pub(crate) loop_menu_anchor: Option<egui::Rect>,
    pub(crate) loop_menu_card_top: Option<f32>,
    pub(crate) pending_attachments: Vec<agent::Attachment>,
    pub(crate) attach_tx: Sender<Vec<PathBuf>>,
    pub(crate) attach_rx: Receiver<Vec<PathBuf>>,
    pub(crate) attach_ready_tx: Sender<Result<agent::Attachment, String>>,
    pub(crate) attach_ready_rx: Receiver<Result<agent::Attachment, String>>,
    pub(crate) stashed_prompts: Vec<String>,
    pub(crate) stash_popup_open: bool,
    pub(crate) presets: Vec<PresetEntry>,
    pub(crate) sessions: Vec<(PathBuf, String, String)>,
    pub(crate) unread_sessions: HashSet<PathBuf>,
    pub(crate) runs: HashMap<PathBuf, ActiveRun>,
    pub(crate) last_timings: TurnTimings,
    pub(crate) git_tx: Sender<GitStatusSnapshot>,
    pub(crate) git_rx: Receiver<GitStatusSnapshot>,
    pub(crate) git_pending: bool,
    pub(crate) git_status: Option<GitStatusSnapshot>,
    pub(crate) next_git_refresh: Instant,
    pub(crate) rp_show_changes: bool,
    pub(crate) thread_find_open: bool,
    pub(crate) thread_find_query: String,
    pub(crate) thread_find_focus: bool,
    pub(crate) thread_find_idx: usize,
    pub(crate) thread_find_scroll_to: bool,
    pub(crate) scroll_to_line_idx: Option<usize>,
    pub(crate) demo_question: Option<(UserQuestionRequest, Vec<bool>, String)>,
    pub(crate) demo_oracle_confirm: Option<OracleRequest>,
    pub(crate) demo_bash_confirm: Option<agent::DestructiveCommand>,
    pub(crate) demo_minimap_hover: Option<usize>,
    pub(crate) demo_live_preview: bool,
    pub(crate) commit_modal_open: bool,
    pub(crate) commit_message: String,
    pub(crate) commit_unsigned: bool,
    pub(crate) commit_selected: HashSet<String>,
    pub(crate) commit_focus: bool,
    pub(crate) commit_draft_pending: bool,
    pub(crate) commit_draft_tx: Sender<Result<String, String>>,
    pub(crate) commit_draft_rx: Receiver<Result<String, String>>,
    pub(crate) custom_commands_cache: Option<(PathBuf, Instant, Vec<agent::CustomCommand>)>,
    pub(crate) probe_tx: Sender<ProbeDone>,
    pub(crate) probe_rx: Receiver<ProbeDone>,
    pub(crate) probe_pending: bool,
    pub(crate) next_auto_probe: Instant,
    pub(crate) server_health: Option<agent::ServerHealth>,
    pub(crate) basalt_action_pending: bool,
    pub(crate) basalt_action_tx: Sender<Result<String, String>>,
    pub(crate) basalt_action_rx: Receiver<Result<String, String>>,
    pub(crate) basalt_bin_present: bool,
    pub(crate) thumb_cache: HashMap<PathBuf, Option<(egui::TextureHandle, [usize; 2])>>,
    pub(crate) lightbox_cache: HashMap<PathBuf, Option<(egui::TextureHandle, [usize; 2])>>,
    pub(crate) lightbox_image: Option<(PathBuf, String)>,
    pub(crate) confirm_revert: Option<(String, String)>,
    pub(crate) session_artifacts_cache: Option<(
        PathBuf,
        Instant,
        Vec<right_panel::WorktreeItem>,
        Vec<right_panel::RaceCandidateItem>,
    )>,
    pub(crate) list_tx: Sender<(String, bool, String)>,
    pub(crate) list_rx: Receiver<(String, bool, String)>,
    pub(crate) list_pending: HashSet<String>,
    pub(crate) nw_test_tx: Sender<(bool, String)>,
    pub(crate) nw_test_rx: Receiver<(bool, String)>,
    pub(crate) nw_test_pending: bool,
    pub(crate) nw_test_output: Option<(bool, String)>,
    pub(crate) want_focus: bool,
    pub(crate) fonts_ready: bool,
    pub(crate) demo_task: Option<String>,
    pub(crate) script: Vec<String>,
    pub(crate) next_run_at: Option<Instant>,
    pub(crate) settings_tab: u8,
    pub(crate) project_settings: HashMap<String, agent::ProjectConfig>,
    pub(crate) settings_project: Option<String>,
    pub(crate) settings_project_verify_field: String,
    pub(crate) settings_project_custom_verify: bool,
    pub(crate) settings_advanced_open: HashSet<String>,
    pub(crate) project_file_cache: HashMap<String, (Instant, Option<agent::ProjectConfig>)>,
    pub(crate) project_check_cache: HashMap<String, (Instant, Option<String>)>,
    pub(crate) workdir_field: String,
    pub(crate) default_project: String,
    pub(crate) projects: Vec<String>,
    pub(crate) pending_drafts: Vec<ProjectDraft>,
    pub(crate) next_draft_id: u64,
    pub(crate) active_draft: Option<u64>,
    pub(crate) project_picker_open: bool,
    pub(crate) picker_anchor: Option<egui::Rect>,
    pub(crate) scroll_to_project: Option<String>,
    pub(crate) model_menu_open: bool,
    pub(crate) model_menu_anchor: Option<egui::Rect>,
    pub(crate) settings_search: String,
    pub(crate) settings_focus_search: bool,
    pub(crate) toasts: VecDeque<ToastEntry>,
    pub(crate) composer_popup_dismissed_for: Option<String>,
    pub(crate) demo_mode: bool,
    pub(crate) last_window_title: String,
    pub(crate) last_widgets_poll: Instant,
    pub(crate) egui_ctx: Option<egui::Context>,
    pub(crate) add_project_open: bool,
    pub(crate) add_project_origin: AddProjectOrigin,
    pub(crate) add_project_field: String,
    pub(crate) add_project_error: String,
    pub(crate) add_project_focus: bool,
    pub(crate) add_project_sel: Option<usize>,
    pub(crate) add_project_tried_submit: bool,
    pub(crate) add_project_suggest_key: String,
    pub(crate) add_project_suggestions: Vec<ProjectSuggestion>,
    pub(crate) expanded_projects: HashSet<String>,
    pub(crate) show_all_projects: HashSet<String>,
    pub(crate) right_panel_open: bool,
    pub(crate) right_panel_w: Option<f32>,
    pub(crate) rp_dirty: bool,
    pub(crate) side_dirty: bool,
    pub(crate) ui_scale: f32,
    pub(crate) chat_max_w: f32,
    pub(crate) density_compact: bool,
    pub(crate) themes: Vec<ThemeInfo>,
    pub(crate) theme_id: String,
    pub(crate) appearance: Appearance,
    pub(crate) active_theme: Theme,
    pub(crate) sidebar_w: f32,
    pub(crate) tasks_collapsed: bool,
    pub(crate) plan_completed_at: HashMap<PathBuf, Instant>,
    pub(crate) right_panel_left: f32,
    pub(crate) open_file: Option<FileView>,
    pub(crate) files_filter: String,
    pub(crate) file_index: Vec<String>,
    pub(crate) file_index_root: Option<PathBuf>,
    pub(crate) file_index_at: Option<Instant>,
    pub(crate) find_text: String,
    pub(crate) search_cache: HashMap<PathBuf, (Option<SystemTime>, String)>,
    pub(crate) io_cache: HashMap<String, (Instant, String)>,
    pub(crate) styles_done: bool,
    pub(crate) dir_cache: HashMap<String, (Instant, Vec<String>, Vec<String>)>,
    pub(crate) sidebar_open: bool,
    pub(crate) ctx_tokens: usize,
    pub(crate) ctx_measured: bool,
    pub(crate) ctx_breakdown: agent::ContextBreakdown,
    pub(crate) ctx_expanded: bool,
    pub(crate) ctx_window: usize,
    pub(crate) server_model: String,
    pub(crate) probed_models: Vec<agent::ModelInfo>,
    pub(crate) probed_efforts: Vec<String>,
    pub(crate) server_ok: bool,
    pub(crate) probed_once: bool,
    pub(crate) custom: Vec<Value>,
    pub(crate) widgets_mtime: Option<SystemTime>,
    pub(crate) new_widget: bool,
    pub(crate) nw_edit_id: Option<String>,
    pub(crate) nw_name: String,
    pub(crate) nw_kind: String,
    pub(crate) nw_scope: String,
    pub(crate) nw_spec: String,
    pub(crate) nw_error: String,
    pub(crate) list_cache: HashMap<String, (Instant, bool, String)>,
    pub(crate) expanded: HashSet<String>,
    pub(crate) show_all: HashSet<String>,
    pub(crate) settings_jump: Option<(String, Instant)>,
    pub(crate) settings_scroll_gen: u32,
    pub(crate) drafts: HashMap<String, String>,
    pub(crate) nw_focus: bool,
    pub(crate) last_prompt: Option<String>,
    pub(crate) rename_target: Option<PathBuf>,
    pub(crate) rename_text: String,
    pub(crate) rename_focus: bool,
    pub(crate) confirm_delete: Option<PathBuf>,
    pub(crate) confirm_undo: Option<(PathBuf, snapshots::Snapshot)>,
    pub(crate) widgets_collapsed: HashSet<String>,
    pub(crate) drafts_dirty: bool,
    pub(crate) drafts_dirty_at: Option<Instant>,
    pub(crate) palette_open: bool,
    pub(crate) palette_query: String,
    pub(crate) palette_sel: usize,
    pub(crate) palette_focus: bool,
    pub(crate) picker_query: String,
    pub(crate) picker_sel: usize,
    pub(crate) picker_focus: bool,
    pub(crate) slash_sel: usize,
    pub(crate) mention_sel: usize,
    pub(crate) was_focused: bool,
}

impl FolkApp {
    pub(crate) fn new(mut cfg: Config) -> Self {
        let launch_workdir = fs::canonicalize(&cfg.workdir).unwrap_or_else(|_| cfg.workdir.clone());
        if let Some(d) = &cfg.session_dir {
            if let Some(cwd) = session_cwd(d) {
                if let Ok(c) = fs::canonicalize(&cwd) {
                    if c.is_dir() {
                        cfg.workdir = c;
                    }
                }
            }
        }
        let (probe_tx, probe_rx) = std::sync::mpsc::channel();
        let (oracle_probe_tx, oracle_probe_rx) = std::sync::mpsc::channel();
        let (list_tx, list_rx) = std::sync::mpsc::channel();
        let (nw_test_tx, nw_test_rx) = std::sync::mpsc::channel();
        let (git_tx, git_rx) = std::sync::mpsc::channel();
        let (attach_tx, attach_rx) = std::sync::mpsc::channel();
        let (attach_ready_tx, attach_ready_rx) = std::sync::mpsc::channel();
        let (basalt_action_tx, basalt_action_rx) = std::sync::mpsc::channel();
        let (commit_draft_tx, commit_draft_rx) = std::sync::mpsc::channel();
        let basalt_bin_present = agent::find_basalt_bin().is_some();
        let sessions = load_sessions(cfg.session_dir.as_deref());
        let ctx_window = cfg.context_window;
        let server_model = cfg.model.clone();
        let gui_settings = load_settings();
        let wd_key = fs::canonicalize(&cfg.workdir)
            .unwrap_or_else(|_| cfg.workdir.clone())
            .display()
            .to_string();
        let mut projects = if gui_settings.projects_known {
            gui_settings.projects.clone()
        } else {
            let mut seeded = Vec::new();
            ensure_project(&mut seeded, &wd_key);
            for (d, _, _) in &sessions {
                if let Some(c) = session_cwd(d) {
                    ensure_project(&mut seeded, &c);
                }
            }
            seeded
        };
        ensure_project(&mut projects, &wd_key);
        let mut default_project = launch_workdir.display().to_string();
        if !Path::new(&default_project).is_dir() {
            default_project = wd_key.clone();
        }
        ensure_project(&mut projects, &default_project);
        let demo_env = |suffix: &str| -> Option<String> {
            env::var(format!("FOLK_UI_DEMO_{suffix}"))
                .ok()
                .or_else(|| env::var(format!("MINAG_UI_DEMO_{suffix}")).ok())
        };
        let ui_scale = gui_settings.ui_scale.clamp(0.85, 1.5);
        let chat_max_w = gui_settings.chat_max_w.clamp(680.0, 1200.0);
        let density_compact = gui_settings.density_compact;
        let themes = all_themes();
        let raw_theme_id = demo_env("THEME")
            .or_else(|| agent::env_var("THEME"))
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| gui_settings.theme_id.clone());
        let raw_appearance = demo_env("APPEARANCE")
            .or_else(|| agent::env_var("APPEARANCE"))
            .and_then(|s| Appearance::parse_opt(&s))
            .unwrap_or_else(|| {
                Appearance::parse_opt(&gui_settings.appearance).unwrap_or(Appearance::Dark)
            });
        let (theme_id, active_theme) = resolve_theme(&themes, &raw_theme_id, raw_appearance);
        set_active_theme(active_theme);
        let sidebar_open = gui_settings.sidebar_open;
        let sidebar_w = gui_settings.sidebar_w.clamp(240.0, 420.0);
        let right_panel_open = demo_env("RIGHT")
            .map(|v| v != "0")
            .unwrap_or(gui_settings.right_panel_open);
        let right_panel_w = if gui_settings.right_panel_w >= 260.0 {
            Some(gui_settings.right_panel_w.clamp(260.0, 600.0))
        } else {
            None
        };
        let demo_mode = demo_env("THEME").is_some()
            || demo_env("APPEARANCE").is_some()
            || demo_env("RIGHT").is_some()
            || demo_env("ATTACH").is_some()
            || demo_env("LOOP_MENU").is_some()
            || demo_env("MODEL_MENU").is_some()
            || demo_env("SETTINGS").is_some()
            || demo_env("SETTINGS_TAB").is_some()
            || demo_env("SETTINGS_PROJECT").is_some()
            || demo_env("SETTINGS_ADV").is_some()
            || demo_env("PALETTE").is_some()
            || demo_env("ADD_PROJECT").is_some()
            || demo_env("NEWWIDGET").is_some()
            || demo_env("ASK_USER").is_some()
            || demo_env("ORACLE_CONFIRM").is_some()
            || demo_env("BASH_CONFIRM").is_some()
            || demo_env("MINIMAP_HOVER").is_some()
            || demo_env("LIVE_PREVIEW").is_some()
            || demo_env("COMMIT").is_some()
            || demo_env("TOAST").is_some()
            || demo_env("CONFIRM_DELETE").is_some()
            || demo_env("PICKER").is_some();
        let has_session = cfg.session_dir.is_some();
        let mut pending_drafts = if has_session {
            Vec::new()
        } else {
            vec![ProjectDraft {
                id: 0,
                project: wd_key.clone(),
                text: String::new(),
                created_seq: 0,
            }]
        };
        let mut next_draft_id = 1u64;
        for (p, t) in load_saved_drafts() {
            ensure_project(&mut projects, &p);
            pending_drafts.push(ProjectDraft {
                id: next_draft_id,
                project: p,
                text: t,
                created_seq: next_draft_id,
            });
            next_draft_id += 1;
        }
        let active_draft = if has_session { None } else { Some(0) };
        let initial_lines = cfg
            .session_dir
            .as_ref()
            .map(|d| session_lines(d))
            .unwrap_or_default();
        let (initial_ctx_tokens, initial_breakdown) = cfg
            .session_dir
            .as_deref()
            .map(Self::read_session_breakdown)
            .unwrap_or_default();
        let demo_settings_tab = demo_env("SETTINGS_TAB")
            .and_then(|s| s.parse::<u8>().ok())
            .map(|t| t.min(4));
        let mut app = FolkApp {
            lines: initial_lines,
            follow: demo_env("NOSCROLL").is_none(),
            scroll_to_bottom_now: demo_env("NOSCROLL").is_none(),
            live_thinking_open: demo_env("THINKING_OPEN").map(|v| v == "1").unwrap_or(false),
            open_thoughts: HashSet::new(),
            expanded_tools: HashSet::new(),
            auto_expanded_tools: HashSet::new(),
            input: String::new(),
            show_settings: demo_env("SETTINGS").is_some()
                || demo_settings_tab.is_some(),
            model_field: cfg.model.clone(),
            base_url_field: cfg.base_url.clone(),
            api_key_field: cfg.api_key.clone(),
            reasoning_effort_field: cfg.reasoning_effort.clone(),
            max_turns_field: cfg.max_turns.to_string(),
            temperature_field: cfg.temperature.to_string(),
            max_tokens_field: cfg.max_tokens.to_string(),
            compact_threshold_field: cfg.compact_threshold.to_string(),
            oracle_model_field: cfg.oracle.model.clone(),
            oracle_agent_field: cfg.oracle.agent.clone(),
            oracle_max_calls_field: cfg.oracle.max_calls.to_string(),
            oracle_probe_tx,
            oracle_probe_rx,
            oracle_probe_pending: false,
            oracle_probe_toast: false,
            oracle_probed_once: false,
            oracle_catalog: None,
            oracle_probe_error: None,
            oracle_model_picker_open: false,
            oracle_model_picker_anchor: None,
            oracle_model_filter: String::new(),
            oracle_model_focus_search: false,
            loop_menu_open: false,
            loop_menu_anchor: None,
            loop_menu_card_top: None,
            pending_attachments: Vec::new(),
            attach_tx,
            attach_rx,
            attach_ready_tx,
            attach_ready_rx,
            stashed_prompts: gui_settings.stashed_prompts,
            stash_popup_open: false,
            presets: gui_settings.presets,
            sessions,
            unread_sessions: HashSet::new(),
            runs: HashMap::new(),
            last_timings: TurnTimings::default(),
            git_tx,
            git_rx,
            git_pending: false,
            git_status: None,
            next_git_refresh: Instant::now(),
            rp_show_changes: false,
            thread_find_open: false,
            thread_find_query: String::new(),
            thread_find_focus: false,
            thread_find_idx: 0,
            thread_find_scroll_to: false,
            scroll_to_line_idx: None,
            demo_question: None,
            demo_oracle_confirm: None,
            demo_bash_confirm: None,
            demo_minimap_hover: demo_env("MINIMAP_HOVER").and_then(|v| v.parse::<usize>().ok()),
            demo_live_preview: demo_env("LIVE_PREVIEW").map(|v| v == "1").unwrap_or(false),
            commit_modal_open: false,
            commit_message: String::new(),
            commit_unsigned: true,
            commit_selected: HashSet::new(),
            commit_focus: false,
            commit_draft_pending: false,
            commit_draft_tx,
            commit_draft_rx,
            custom_commands_cache: None,
            probe_tx,
            probe_rx,
            probe_pending: false,
            next_auto_probe: Instant::now() + Duration::from_secs(1),
            server_health: None,
            basalt_action_pending: false,
            basalt_action_tx,
            basalt_action_rx,
            basalt_bin_present,
            thumb_cache: HashMap::new(),
            lightbox_cache: HashMap::new(),
            lightbox_image: None,
            confirm_revert: None,
            session_artifacts_cache: None,
            list_tx,
            list_rx,
            list_pending: HashSet::new(),
            nw_test_tx,
            nw_test_rx,
            nw_test_pending: false,
            nw_test_output: None,
            want_focus: false,
            fonts_ready: false,
            demo_task: None,
            script: Vec::new(),
            next_run_at: None,
            settings_tab: demo_settings_tab.unwrap_or(0),
            project_settings: gui_settings.project_settings,
            settings_project: None,
            settings_project_verify_field: String::new(),
            settings_project_custom_verify: false,
            settings_advanced_open: HashSet::new(),
            project_file_cache: HashMap::new(),
            project_check_cache: HashMap::new(),
            workdir_field: default_project.clone(),
            default_project,
            projects,
            pending_drafts,
            next_draft_id,
            active_draft,
            project_picker_open: false,
            picker_anchor: None,
            scroll_to_project: None,
            model_menu_open: false,
            model_menu_anchor: None,
            settings_search: String::new(),
            settings_focus_search: false,
            toasts: VecDeque::new(),
            composer_popup_dismissed_for: None,
            demo_mode,
            last_window_title: String::new(),
            last_widgets_poll: Instant::now(),
            egui_ctx: None,
            add_project_open: false,
            add_project_origin: AddProjectOrigin::Sidebar,
            add_project_field: String::new(),
            add_project_error: String::new(),
            add_project_focus: false,
            add_project_sel: None,
            add_project_tried_submit: false,
            add_project_suggest_key: String::new(),
            add_project_suggestions: Vec::new(),
            expanded_projects: HashSet::new(),
            show_all_projects: HashSet::new(),
            right_panel_open,
            right_panel_w,
            rp_dirty: false,
            side_dirty: false,
            ui_scale,
            chat_max_w,
            density_compact,
            themes,
            theme_id,
            appearance: raw_appearance,
            active_theme,
            sidebar_w,
            tasks_collapsed: false,
            plan_completed_at: HashMap::new(),
            right_panel_left: f32::INFINITY,
            open_file: None,
            files_filter: String::new(),
            file_index: Vec::new(),
            file_index_root: None,
            file_index_at: None,
            find_text: demo_env("FIND").unwrap_or_default(),
            search_cache: HashMap::new(),
            io_cache: HashMap::new(),
            styles_done: false,
            dir_cache: HashMap::new(),
            sidebar_open,
            ctx_tokens: initial_ctx_tokens,
            ctx_measured: false,
            ctx_breakdown: initial_breakdown,
            ctx_expanded: demo_env("CTX_OPEN").map(|v| v == "1").unwrap_or(false),
            ctx_window,
            server_model,
            probed_models: Vec::new(),
            probed_efforts: Vec::new(),
            server_ok: false,
            probed_once: false,
            custom: agent::load_custom_widgets(),
            widgets_mtime: mtime_of(&agent::widgets_path()),
            new_widget: demo_env("NEWWIDGET").is_some(),
            nw_edit_id: None,
            nw_name: String::new(),
            nw_kind: "text".to_string(),
            nw_scope: "project".to_string(),
            nw_spec: String::new(),
            nw_error: String::new(),
            list_cache: HashMap::new(),
            expanded: {
                let mut e = HashSet::new();
                e.insert(cfg.workdir.to_string_lossy().to_string());
                if let Some(extra) = demo_env("EXPAND") {
                    for p in extra.split(',') {
                        if !p.is_empty() {
                            e.insert(p.to_string());
                        }
                    }
                }
                e
            },
            show_all: HashSet::new(),
            settings_jump: demo_env("SETTINGS_JUMP")
                .filter(|s| !s.trim().is_empty())
                .map(|s| (s, Instant::now())),
            settings_scroll_gen: 0,
            drafts: HashMap::new(),
            nw_focus: false,
            last_prompt: None,
            rename_target: None,
            rename_text: String::new(),
            rename_focus: false,
            confirm_delete: None,
            confirm_undo: None,
            widgets_collapsed: HashSet::new(),
            drafts_dirty: false,
            drafts_dirty_at: None,
            palette_open: false,
            palette_query: String::new(),
            palette_sel: 0,
            palette_focus: false,
            picker_query: String::new(),
            picker_sel: 0,
            picker_focus: false,
            slash_sel: 0,
            mention_sel: 0,
            was_focused: true,
            cfg,
        };
        app.expanded_projects
            .insert(app.cfg.workdir.display().to_string());
        app.expanded_projects.insert(app.default_project.clone());
        if app.active_draft.is_some() {
            app.want_focus = true;
        }
        if let Some(d) = &app.cfg.session_dir {
            if let Some(cwd) = session_cwd(d) {
                app.expanded_projects.insert(cwd);
            }
        }
        // Env-only visual audit hooks (no effect when unset).
        if let Some(rel) = demo_env("FILE") {
            let trimmed = rel.trim();
            if !trimmed.is_empty() {
                let full = app.cfg.workdir.join(trimmed);
                app.open_file_view(&full, trimmed);
                if let Some(fv) = app.open_file.as_mut() {
                    if demo_env("FILE_WRAP")
                        .map(|v| v == "1")
                        .unwrap_or(false)
                    {
                        fv.wrap = true;
                    }
                    if let Some(q) = demo_env("FILE_SEARCH") {
                        if !q.trim().is_empty() {
                            fv.search_open = true;
                            fv.search_query = q;
                            fv.search_scroll_to = true;
                        }
                    }
                }
            }
        }
        if demo_env("PALETTE").map(|v| v == "1").unwrap_or(false) {
            app.palette_open = true;
            app.palette_focus = true;
        }
        if app.new_widget {
            app.nw_focus = true;
        }
        if demo_env("ADD_PROJECT").map(|v| v == "1").unwrap_or(false) {
            app.open_add_project(AddProjectOrigin::Sidebar);
        }
        if demo_env("MODEL_MENU").map(|v| v == "1").unwrap_or(false) {
            app.model_menu_open = true;
        }
        if demo_env("LOOP_MENU").map(|v| v == "1").unwrap_or(false) {
            app.loop_menu_open = true;
        }
        if demo_env("ORACLE_PICKER").map(|v| v == "1").unwrap_or(false) {
            app.oracle_model_picker_open = true;
            app.oracle_model_focus_search = true;
        }
        if demo_env("PICKER").map(|v| v == "1").unwrap_or(false) {
            app.project_picker_open = true;
            app.picker_focus = true;
        }
        if let Some(proj_demo) = demo_env("SETTINGS_PROJECT") {
            let trimmed = proj_demo.trim();
            if !trimmed.is_empty() && trimmed != "0" {
                let target = if trimmed == "1" {
                    wd_key.clone()
                } else {
                    Self::canonical_project_key(Path::new(trimmed))
                };
                app.show_settings = true;
                app.settings_tab = 1;
                app.select_settings_project(Some(target));
            }
        }
        if demo_env("SETTINGS_ADV").map(|v| v == "1").unwrap_or(false) {
            app.settings_advanced_open.insert("server-adv".to_string());
        }
        if let Some((ref jt, _)) = app.settings_jump.clone() {
            if matches!(
                jt.as_str(),
                "API key"
                    | "Max tokens"
                    | "Max turns"
                    | "Temperature"
                    | "Auto-compact"
                    | "Compact threshold"
            ) {
                app.settings_advanced_open.insert("server-adv".to_string());
            } else if app.settings_tab == 1
                && matches!(
                    jt.as_str(),
                    "Static check"
                        | "Pass mode"
                        | "Reasoning effort"
                        | "AGENTS.md"
                        | "folk.json"
                )
                && app.settings_project.is_none()
            {
                app.select_settings_project(Some(wd_key.clone()));
            }
        }
        if demo_env("ATTACH").map(|v| v == "1").unwrap_or(false) {
            app.pending_attachments.push(agent::Attachment {
                name: "layout-bug.png".to_string(),
                saved_path: PathBuf::from("/tmp/demo-layout-bug.png"),
                bytes: 48_200,
                kind: agent::AttachmentKind::Image {
                    mime: "image/png".to_string(),
                    width: Some(1280),
                    height: Some(720),
                },
                inline_text: None,
            });
            app.pending_attachments.push(agent::Attachment {
                name: "design-spec.pdf".to_string(),
                saved_path: PathBuf::from("/tmp/demo-design-spec.pdf"),
                bytes: 184_000,
                kind: agent::AttachmentKind::Document {
                    format: "pdf".to_string(),
                    pages: Some(4),
                },
                inline_text: Some("demo".to_string()),
            });
        }
        if demo_env("LOOP_LOG").map(|v| v == "1").unwrap_or(false) {
            app.lines
                .push("@loop auto · 2/2 — critic approved (LGTM)".to_string());
        }
        if let Some(inp) = demo_env("INPUT") {
            app.input = inp;
            app.sync_active_draft_text();
        }
        if demo_env("CHANGES").map(|v| v == "1").unwrap_or(false) {
            app.rp_show_changes = true;
            let cur_git = fetch_git_status(&app.cfg.workdir);
            if !cur_git.changed.is_empty() {
                app.git_status = Some(cur_git);
            } else {
                app.git_status = Some(GitStatusSnapshot {
                    workdir: app.cfg.workdir.clone(),
                    branch: if cur_git.branch.is_empty() {
                        "main".to_string()
                    } else {
                        cur_git.branch
                    },
                    changed: vec![
                        ChangedFile {
                            rel: "src/agent/mod.rs".into(),
                            status: "M".into(),
                            added: 84,
                            removed: 19,
                        },
                        ChangedFile {
                            rel: "src/agent/oracle.rs".into(),
                            status: "?".into(),
                            added: 295,
                            removed: 0,
                        },
                        ChangedFile {
                            rel: "src/gui/file_viewer.rs".into(),
                            status: "M".into(),
                            added: 112,
                            removed: 14,
                        },
                    ],
                });
            }
            app.next_git_refresh = Instant::now() + Duration::from_secs(3600);
        }
        if let Some(rel) = demo_env("DIFF") {
            let trimmed = rel.trim();
            if !trimmed.is_empty() {
                let mut fv = load_diff_view(&app.cfg.workdir, trimmed);
                if !fv.is_diff {
                    fv.diff_text = Some(
                        "@@ -1,6 +1,8 @@\n fn main() {\n-    let old = 1;\n+    let fast = true;\n+    let kv_hit = 0.94;\n     println!(\"ok\");\n }"
                            .to_string(),
                    );
                    fv.is_diff = true;
                    fv.error = None;
                }
                if let Some(q) = demo_env("FILE_SEARCH") {
                    if !q.trim().is_empty() {
                        fv.search_open = true;
                        fv.search_query = q;
                        fv.search_scroll_to = true;
                    }
                }
                fv.sel_start = Some(2);
                fv.sel_end = Some(5);
                app.open_file = Some(fv);
            }
        }
        if let Some(q) = demo_env("THREAD_FIND") {
            if !q.trim().is_empty() {
                app.thread_find_open = true;
                app.thread_find_query = q;
                app.thread_find_scroll_to = true;
            }
        }
        if demo_env("TELEMETRY").map(|v| v == "1").unwrap_or(false) {
            app.ctx_window = 262_144;
            app.ctx_tokens = 44_800;
            app.ctx_measured = true;
            app.ctx_breakdown = agent::ContextBreakdown {
                system_tokens: 2_600,
                chat_tokens: 16_400,
                tool_tokens: 25_800,
                prunable_count: 2,
                prunable_tokens: 14_200,
            };
            app.server_ok = true;
            app.probed_once = true;
            app.last_timings = TurnTimings {
                cache_n: 42_000,
                prompt_n: 2_800,
                predicted_n: 312,
                prompt_per_second: 418.0,
                predicted_per_second: 56.2,
            };
            if app.git_status.is_none() {
                app.git_status = Some(GitStatusSnapshot {
                    workdir: app.cfg.workdir.clone(),
                    branch: "main".to_string(),
                    changed: vec![],
                });
                app.next_git_refresh = Instant::now() + Duration::from_secs(3600);
            }
        }
        if demo_env("ASK_USER").map(|v| v == "1").unwrap_or(false) {
            app.demo_question = Some((
                UserQuestionRequest {
                    header: "Strategy".to_string(),
                    question: "Should parallel workers run in isolated git worktrees?".to_string(),
                    options: vec![
                        UserQuestionOption {
                            label: "Yes, detached worktrees".to_string(),
                            description: "Prevents concurrent write conflicts; auto-cleans if unchanged.".to_string(),
                        },
                        UserQuestionOption {
                            label: "No, shared checkout".to_string(),
                            description: "Faster startup; best for read-only scouts.".to_string(),
                        },
                    ],
                    multi_select: false,
                },
                vec![true, false],
                String::new(),
            ));
        }
        if demo_env("ORACLE_CONFIRM").map(|v| v == "1").unwrap_or(false) {
            app.demo_oracle_confirm = Some(OracleRequest {
                kind: "debug".to_string(),
                question: "After 3 local retries, SSE framing still drops the final usage chunk when Transfer-Encoding is chunked. Any bug in SseSplitter::finish?".to_string(),
                files: vec!["src/http.rs".to_string(), "src/agent/chat.rs".to_string()],
                include_diff: true,
                model_label: app.cfg.oracle.model_display(),
            });
        }
        if demo_env("BASH_CONFIRM").map(|v| v == "1").unwrap_or(false) {
            app.demo_bash_confirm = Some(agent::DestructiveCommand {
                command: "git reset --hard HEAD~2".to_string(),
                reason: "destructive git reset --hard".to_string(),
            });
        }
        if demo_env("COMMIT").map(|v| v == "1").unwrap_or(false) {
            app.open_commit_modal();
        }
        if let Some(msg) = demo_env("TOAST") {
            let is_err = demo_env("TOAST_ERR").map(|v| v == "1").unwrap_or(false);
            app.toast(&msg, is_err);
        }
        if demo_env("CONFIRM_DELETE").map(|v| v == "1").unwrap_or(false) {
            app.confirm_delete = app.cfg.session_dir.clone().or_else(|| {
                app.sessions.first().map(|(d, _, _)| d.clone())
            });
        }
        app.start_probe(&app.cfg.base_url.clone(), false, "");
        if app.show_settings
            && app.cfg.oracle.mode != "off"
            && std::env::var("FOLK_NO_ORACLE_PROBE")
                .map(|v| v != "1")
                .unwrap_or(true)
        {
            app.start_oracle_probe(false);
        }
        app
    }

    pub(crate) fn read_session_breakdown(dir: &Path) -> (usize, agent::ContextBreakdown) {
        fs::read_to_string(dir.join("transcript.json"))
            .ok()
            .map(|raw| {
                let msgs: Vec<Value> = raw.lines().filter_map(|l| json::parse(l).ok()).collect();
                (agent::estimate_tokens(&msgs), agent::context_breakdown(&msgs))
            })
            .unwrap_or_default()
    }

    pub(crate) fn request_git_refresh(&mut self, force: bool) {
        if self.git_pending {
            return;
        }
        if !force && Instant::now() < self.next_git_refresh {
            return;
        }
        self.git_pending = true;
        let wd = self.cfg.workdir.clone();
        let tx = self.git_tx.clone();
        let ctx_opt = self.egui_ctx.clone();
        thread::spawn(move || {
            let snap = fetch_git_status(&wd);
            let _ = tx.send(snap);
            if let Some(c) = ctx_opt {
                c.request_repaint();
            }
        });
    }

    pub(crate) fn open_diff_view(&mut self, rel: &str) {
        self.close_all_popups();
        self.open_file = Some(load_diff_view(&self.cfg.workdir, rel));
        self.show_settings = false;
    }

    pub(crate) fn steer_active_run(&mut self, text: String) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Some(sd) = &self.cfg.session_dir {
            if let Some(run) = self.runs.get(sd) {
                if run.steer_tx.send(trimmed.to_string()).is_ok() {
                    self.toast("Steering injected for next turn", false);
                }
            }
        }
    }

    pub(crate) fn queue_followup(&mut self, task: String) {
        if task.trim().is_empty() && self.pending_attachments.is_empty() {
            return;
        }
        let Some(sd) = self.cfg.session_dir.clone() else {
            return;
        };
        if !self.runs.contains_key(&sd) {
            return;
        }
        if !self.pending_attachments.is_empty() {
            self.migrate_pending_attachments(&sd);
        }
        let atts = std::mem::take(&mut self.pending_attachments);
        if let Some(run) = self.runs.get_mut(&sd) {
            run.queued.push((task, atts));
            self.toast("Queued follow-up", false);
        }
    }

    pub(crate) fn branch_current_session(&mut self, up_to_final_ordinal: Option<usize>) {
        let Some(src) = self.cfg.session_dir.clone() else {
            self.toast("Nothing to branch yet.", true);
            return;
        };
        if self.runs.contains_key(&src) {
            self.toast("Wait for the current turn to finish before branching.", true);
            return;
        }
        match branch_session(&src, up_to_final_ordinal, &self.cfg.workdir) {
            Ok(new_dir) => {
                self.sessions = load_sessions(Some(&new_dir));
                self.open_session(&new_dir);
                self.toast("Branched into a new thread", false);
            }
            Err(e) => self.toast(&e, true),
        }
    }

    pub(crate) fn active_is_running(&self) -> bool {
        self.cfg
            .session_dir
            .as_ref()
            .map(|sd| self.runs.contains_key(sd))
            .unwrap_or(false)
    }

    pub(crate) fn stop_active_run(&self) {
        if let Some(sd) = &self.cfg.session_dir {
            if let Some(run) = self.runs.get(sd) {
                run.cancel.store(true, Ordering::Relaxed);
            }
        }
    }

    pub(crate) fn clear_project_caches(&mut self) {
        self.dir_cache.clear();
        self.io_cache.clear();
        self.list_cache.clear();
        self.expanded.clear();
        self.file_index_at = None;
        self.next_git_refresh = Instant::now();
    }

    pub(crate) fn ensure_file_index(&mut self) {
        let root = &self.cfg.workdir;
        let fresh = self.file_index_root.as_deref() == Some(root.as_path())
            && self
                .file_index_at
                .map(|t| t.elapsed() < FILE_INDEX_TTL)
                .unwrap_or(false);
        if fresh {
            return;
        }
        let mut out = Vec::new();
        walk_files(root, root, &mut out, FILE_INDEX_CAP);
        self.file_index = out;
        self.file_index_root = Some(root.clone());
        self.file_index_at = Some(Instant::now());
    }

    fn drain_events(&mut self) -> bool {
        let mut any = false;
        let mut finished: Vec<(PathBuf, bool, Option<(String, Vec<agent::Attachment>)>)> = Vec::new();
        let active_sd = self.cfg.session_dir.clone();
        let mut widgets_dirty = false;
        let mut server_error = false;
        let mut toast_msg: Option<(String, bool)> = None;

        let keys: Vec<PathBuf> = self.runs.keys().cloned().collect();
        for sd in keys {
            let is_active = active_sd.as_deref() == Some(sd.as_path());
            let Some(run) = self.runs.get_mut(&sd) else {
                continue;
            };
            while let Ok(ev) = run.rx.try_recv() {
                any = true;
                match ev {
                    GuiEvent::Agent(AgentEvent::Turn {
                        context_tokens,
                        prompt_tokens,
                        completion_tokens,
                        elapsed_secs,
                        timings,
                        ..
                    }) => {
                        run.ctx_tokens = context_tokens;
                        run.ctx_measured = prompt_tokens > 0;
                        if timings.predicted_per_second.is_finite()
                            && timings.predicted_per_second > 0.1
                        {
                            run.last_tok_s = Some(timings.predicted_per_second as f32);
                        } else if run.last_tok_s.is_none()
                            && completion_tokens > 0
                            && elapsed_secs > 0
                        {
                            run.last_tok_s = Some(completion_tokens as f32 / elapsed_secs as f32);
                        }
                        if is_active {
                            self.ctx_tokens = context_tokens;
                            self.ctx_measured = run.ctx_measured;
                            self.ctx_breakdown = Self::read_session_breakdown(&sd).1;
                            if timings.has_data() {
                                self.last_timings = timings;
                            }
                        }
                    }
                    GuiEvent::Agent(AgentEvent::Steer { text }) => {
                        let line = format!("@steer {text}");
                        run.lines_cache.push(line.clone());
                        if is_active {
                            self.lines.push(line);
                        }
                    }
                    GuiEvent::Agent(AgentEvent::Oracle {
                        kind,
                        model,
                        summary,
                        elapsed_secs,
                    }) => {
                        let line = format!("@oracle {kind} · {model} · {elapsed_secs}s\n{summary}");
                        run.lines_cache.push(line.clone());
                        if is_active {
                            self.lines.push(line);
                        }
                    }
                    GuiEvent::Agent(AgentEvent::LoopProgress {
                        mode,
                        pass,
                        total,
                        detail,
                    }) => {
                        run.partial.clear();
                        run.live_status =
                            Some(format!("Background pass {pass}/{total} ({mode}): {detail}"));
                        let line = format!("@loop {mode} · {pass}/{total} — {detail}");
                        run.lines_cache.push(line.clone());
                        if is_active {
                            self.lines.push(line);
                        }
                    }
                    GuiEvent::AskUser { req, reply } => {
                        let len = req.options.len();
                        run.pending_question = Some((req, reply, vec![false; len], String::new()));
                        if !is_active {
                            self.unread_sessions.insert(sd.clone());
                            let title = session_title(&sd).unwrap_or_else(|| "background thread".to_string());
                            toast_msg = Some((format!("Input needed in {}", truncate(&title, 36)), false));
                        }
                    }
                    GuiEvent::ConfirmOracle { req, reply } => {
                        run.pending_oracle = Some((req, reply));
                        if !is_active {
                            self.unread_sessions.insert(sd.clone());
                            let title = session_title(&sd).unwrap_or_else(|| "background thread".to_string());
                            toast_msg = Some((format!("Approval needed in {}", truncate(&title, 36)), false));
                        }
                    }
                    GuiEvent::ConfirmBash { req, reply } => {
                        run.pending_bash = Some((req, reply));
                        if !is_active {
                            self.unread_sessions.insert(sd.clone());
                            let title = session_title(&sd).unwrap_or_else(|| "background thread".to_string());
                            toast_msg = Some((format!("Command approval in {}", truncate(&title, 36)), false));
                        }
                    }
                    GuiEvent::OracleDirect {
                        kind,
                        model,
                        result,
                        elapsed_secs,
                    } => {
                        match result {
                            Ok(reply) => {
                                let line = format!("@oracle {kind} · {model} · {elapsed_secs}s\n{reply}");
                                run.lines_cache.push(line.clone());
                                if is_active {
                                    self.lines.push(line);
                                    self.follow = true;
                                }
                            }
                            Err(e) => {
                                let line = format!("ERROR: Oracle failed: {e}");
                                run.lines_cache.push(line.clone());
                                if is_active {
                                    self.lines.push(line);
                                }
                            }
                        }
                        run.live_status = None;
                    }
                    GuiEvent::OraclePlanReady {
                        model,
                        task,
                        result,
                        elapsed_secs,
                    } => {
                        match result {
                            Ok((reply, step_count)) => {
                                let note = if step_count > 0 {
                                    format!(" · {step_count} steps")
                                } else {
                                    String::new()
                                };
                                let line = format!(
                                    "@oracle plan · {model} · {elapsed_secs}s{note}\n{reply}"
                                );
                                run.lines_cache.push(line.clone());
                                if is_active {
                                    self.lines.push(line);
                                    self.io_cache.clear();
                                    self.follow = true;
                                }
                                let exec_prompt = format!(
                                    "Execute the Oracle plan above step by step for: {task}. Update each step with the plan tool (in_progress / completed) and verify your changes."
                                );
                                run.queued.push((exec_prompt, Vec::new()));
                            }
                            Err(e) => {
                                let line = format!("ERROR: Oracle plan failed: {e}");
                                run.lines_cache.push(line.clone());
                                if is_active {
                                    self.lines.push(line);
                                }
                            }
                        }
                        run.live_status = None;
                    }
                    GuiEvent::Agent(AgentEvent::Compaction { ok: _, detail }) => {
                        let line = format!("[compacted: {detail}]");
                        run.lines_cache.push(line.clone());
                        if is_active {
                            self.lines.push(line);
                        }
                    }
                    GuiEvent::Agent(AgentEvent::ToolCall { name, command, .. }) => {
                        if name == "widget" {
                            widgets_dirty = true;
                        }
                        if !run.reasoning.trim().is_empty() {
                            let line = format!("thinking: {}", run.reasoning.trim());
                            run.lines_cache.push(line.clone());
                            if is_active {
                                self.lines.push(line);
                            }
                            run.reasoning.clear();
                        }
                        run.turn_count += 1;
                        run.first_tok_at = None;
                        run.partial.clear();
                        if name == "delegate" {
                            run.live_tool_cmd = None;
                            run.live_tool_out.clear();
                            run.live_subagents.clear();
                            run.active_delegate_header = Some(command.clone());
                        } else {
                            run.live_tool_cmd = Some(command.clone());
                            run.live_tool_out.clear();
                            let line = format!("$ {command}");
                            run.lines_cache.push(line.clone());
                            if is_active {
                                self.lines.push(line);
                            }
                        }
                    }
                    GuiEvent::Agent(AgentEvent::ToolOutputChunk { chunk, .. }) => {
                        run.live_tool_out.push_str(&chunk);
                        if run.live_tool_out.len() > 8000 {
                            let mut start = run.live_tool_out.len() - 6000;
                            while start < run.live_tool_out.len()
                                && !run.live_tool_out.is_char_boundary(start)
                            {
                                start += 1;
                            }
                            run.live_tool_out.drain(..start);
                        }
                    }
                    GuiEvent::Agent(AgentEvent::ToolResult { output, .. }) => {
                        run.live_tool_cmd = None;
                        run.live_tool_out.clear();
                        run.live_status = None;
                        let line = if let Some(hdr) = run.active_delegate_header.take() {
                            run.live_subagents.clear();
                            format!("@subagent {hdr}\n{}", truncate(&output, 6000))
                        } else {
                            format!("> {}", truncate(&output, 2000))
                        };
                        run.lines_cache.push(line.clone());
                        if is_active {
                            self.lines.push(line);
                        }
                    }
                    GuiEvent::Agent(AgentEvent::SubagentProgress { role, detail }) => {
                        apply_subagent_progress(&mut run.live_subagents, &role, &detail);
                    }
                    GuiEvent::Agent(AgentEvent::Final { text }) => {
                        if !run.reasoning.trim().is_empty() {
                            let line = format!("thinking: {}", run.reasoning.trim());
                            run.lines_cache.push(line.clone());
                            if is_active {
                                self.lines.push(line);
                            }
                            run.reasoning.clear();
                        }
                        let secs = run.started.elapsed().as_secs();
                        let tok_s = run.last_tok_s.or_else(|| {
                            let decode_secs = run
                                .first_tok_at
                                .map(|t| t.elapsed().as_secs_f32())
                                .filter(|s| *s >= 0.1)
                                .unwrap_or(secs as f32);
                            if decode_secs >= 0.1 && run.tok_chars >= 12 {
                                Some((run.tok_chars as f32 / 4.0) / decode_secs)
                            } else {
                                None
                            }
                        });
                        let tools = run.turn_count;
                        let ans = format!("--- final ---\n{text}");
                        let summary_line = format_turn_summary(tools, secs, tok_s);
                        run.lines_cache.push(ans.clone());
                        run.lines_cache.push(summary_line.clone());
                        if is_active {
                            self.lines.push(ans);
                            self.lines.push(summary_line);
                            self.follow = true;
                        }
                        append_session_turn_summary(&sd, &TurnSummary { tools, secs, tok_s });
                        run.started = Instant::now();
                        run.turn_count = 0;
                        run.tok_chars = 0;
                        run.first_tok_at = None;
                        run.last_tok_s = None;
                        run.partial.clear();
                        run.live_tool_cmd = None;
                        run.live_tool_out.clear();
                        run.live_status = None;
                        run.live_subagents.clear();
                        run.active_delegate_header = None;
                    }
                    GuiEvent::Agent(AgentEvent::Delta { text }) => {
                        run.first_tok_at.get_or_insert_with(Instant::now);
                        run.tok_chars += text.len();
                        run.partial.push_str(&text);
                    }
                    GuiEvent::Agent(AgentEvent::Reasoning { text }) => {
                        run.first_tok_at.get_or_insert_with(Instant::now);
                        run.tok_chars += text.len();
                        run.reasoning.push_str(&text);
                    }
                    GuiEvent::Agent(AgentEvent::Error { message }) => {
                        let line = format!("ERROR: {message}");
                        run.lines_cache.push(line.clone());
                        if is_active {
                            self.lines.push(line);
                        }
                        server_error = true;
                    }
                    GuiEvent::Compacted(res) => match res {
                        Ok((detail, new_tokens)) => {
                            let line = format!("[compacted: {detail}]");
                            run.lines_cache.push(line.clone());
                            run.ctx_tokens = new_tokens;
                            run.ctx_measured = false;
                            if is_active {
                                self.lines.push(line);
                                self.ctx_tokens = new_tokens;
                                self.ctx_measured = false;
                                self.ctx_breakdown = Self::read_session_breakdown(&sd).1;
                            }
                            toast_msg = Some((format!("Compacted: {detail}"), false));
                        }
                        Err(e) => {
                            toast_msg = Some((format!("Compact failed: {e}"), true));
                        }
                    },
                    GuiEvent::Done => {
                        let was_stopped = run.cancel.load(Ordering::Relaxed);
                        if was_stopped {
                            if !run.reasoning.trim().is_empty() {
                                let line = format!("thinking: {}", run.reasoning.trim());
                                run.lines_cache.push(line.clone());
                                if is_active {
                                    self.lines.push(line);
                                }
                                run.reasoning.clear();
                            }
                            if !run.partial.trim().is_empty() {
                                let tail = format!("--- final ---\n{}", run.partial.trim_end());
                                run.lines_cache.push(tail.clone());
                                if is_active {
                                    self.lines.push(tail);
                                }
                                run.partial.clear();
                            }
                            run.lines_cache.push("@note Stopped.".to_string());
                            if is_active {
                                self.lines.push("@note Stopped.".to_string());
                            }
                        }
                        let next_queued = if !was_stopped && !run.queued.is_empty() {
                            Some(run.queued.remove(0))
                        } else {
                            None
                        };
                        finished.push((sd.clone(), was_stopped, next_queued));
                        break;
                    }
                }
            }
        }
        if widgets_dirty {
            self.custom = agent::load_custom_widgets();
            self.widgets_mtime = mtime_of(&agent::widgets_path());
            self.list_cache.clear();
            self.io_cache.clear();
            self.dir_cache.clear();
        }
        if server_error {
            self.next_auto_probe = Instant::now();
        }
        if let Some((msg, is_err)) = toast_msg {
            self.toast(&msg, is_err);
        }
        if !finished.is_empty() {
            for (sd, _stopped, next_prompt) in finished {
                let is_active = self.cfg.session_dir.as_deref() == Some(sd.as_path());
                let remaining_queue = self
                    .runs
                    .remove(&sd)
                    .map(|r| r.queued)
                    .unwrap_or_default();
                if let Some((prompt, q_atts)) = next_prompt {
                    self.start_run_for_session(&sd, prompt, true, is_active, q_atts);
                    if let Some(r) = self.runs.get_mut(&sd) {
                        r.queued = remaining_queue;
                    }
                } else if !is_active {
                    self.unread_sessions.insert(sd.clone());
                }
            }
            self.sessions = load_sessions(self.cfg.session_dir.as_deref());
            self.session_artifacts_cache = None;
            self.next_git_refresh = Instant::now();
        }
        any
    }

    fn start_run_for_session(
        &mut self,
        sd: &Path,
        task: String,
        echo_user: bool,
        sync_active_ui: bool,
        queued_attachments: Vec<agent::Attachment>,
    ) {
        let mut cfg = self.cfg.clone();
        cfg.session_dir = Some(sd.to_path_buf());
        if let Some(cwd) = session_cwd(sd) {
            if let Ok(c) = fs::canonicalize(&cwd) {
                if c.is_dir() {
                    cfg.workdir = c;
                }
            }
        }
        cfg.loop_cfg.mode = self.effective_loop_mode_for(&cfg.workdir).0;
        cfg.reasoning_effort = self.effective_reasoning_effort_for(&cfg.workdir).0;
        if cfg.loop_cfg.verify_cmd.trim().is_empty() {
            let key = Self::canonical_project_key(&cfg.workdir);
            if let Some(vc) = self
                .project_settings
                .get(&key)
                .and_then(|p| p.verify_cmd.clone())
            {
                cfg.loop_cfg.verify_cmd = vc;
            }
        }
        let mut lines_cache = if sync_active_ui {
            self.lines.clone()
        } else {
            session_lines(sd)
        };
        // Drain pending composer attachments ONLY for interactive foreground sends
        // so background queued follow-ups never steal attachments from another thread.
        let mut attachments = queued_attachments;
        if sync_active_ui && echo_user {
            self.migrate_pending_attachments(sd);
            for a in std::mem::take(&mut self.pending_attachments) {
                if !attachments.iter().any(|x| x.saved_path == a.saved_path) {
                    attachments.push(a);
                }
            }
        }
        if echo_user {
            let (_, mentions) =
                agent::expand_file_mentions(&cfg.workdir, Some(sd), &task);
            for m in mentions {
                if !attachments.iter().any(|a| a.saved_path == m.saved_path) {
                    attachments.push(m);
                }
            }
        }
        if echo_user {
            let user_msg_val = agent::build_user_message(&task, &attachments);
            let line = format!("You: {}", agent::message_display_line(&user_msg_val));
            lines_cache.push(line.clone());
            if sync_active_ui {
                self.lines.push(line);
                self.last_prompt = Some(task.clone());
            }
        } else if sync_active_ui {
            self.last_prompt = Some(task.clone());
        }
        // Ensure CLI / `--demo --session` runs always persist canonical `cwd` and
        // a clean title in meta.json so the sidebar groups them under their project.
        let need_cwd = session_cwd(sd).is_none();
        let need_title = session_title(sd).is_none();
        if need_cwd || need_title {
            let canon_wd = fs::canonicalize(&cfg.workdir).unwrap_or_else(|_| cfg.workdir.clone());
            let wd_str = canon_wd.display().to_string();
            let title_seed = if need_title {
                let first_line = task
                    .lines()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("");
                let cleaned = clean_thread_title(first_line);
                if cleaned == "New thread" && !attachments.is_empty() {
                    format!("Attached {}", attachments[0].name)
                } else {
                    cleaned
                }
            } else {
                session_title(sd).unwrap_or_else(|| "New thread".to_string())
            };
            write_session_meta_title(sd, &canon_wd, &title_seed);
            ensure_project(&mut self.projects, &wd_str);
            self.expanded_projects.insert(wd_str);
            self.sessions = load_sessions(self.cfg.session_dir.as_deref());
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let (steer_tx, steer_rx) = std::sync::mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let run = ActiveRun {
            rx,
            steer_tx,
            cancel: cancel.clone(),
            started: Instant::now(),
            partial: String::new(),
            reasoning: String::new(),
            live_tool_cmd: None,
            live_tool_out: String::new(),
            live_status: None,
            live_subagents: Vec::new(),
            active_delegate_header: None,
            turn_count: 0,
            tok_chars: 0,
            first_tok_at: None,
            last_tok_s: None,
            ctx_tokens: if sync_active_ui { self.ctx_tokens } else { 0 },
            ctx_measured: if sync_active_ui {
                self.ctx_measured
            } else {
                false
            },
            lines_cache,
            queued: Vec::new(),
            last_prompt: task.clone(),
            pending_question: None,
            pending_oracle: None,
            pending_bash: None,
        };
        self.runs.insert(sd.to_path_buf(), run);
        let transcript_path = sd.join("transcript.json");
        let initial = agent::load_or_init_messages_with_attachments(
            &transcript_path,
            &cfg.workdir,
            task,
            &attachments,
            !echo_user,
            cfg.oracle.is_enabled(),
            true,
        );
        let tx_sync = Arc::new(Mutex::new(tx));
        let tx_ask = tx_sync.clone();
        let cancel_ask = cancel.clone();
        let ask_user_hook: Arc<dyn Fn(UserQuestionRequest) -> Result<String, String> + Send + Sync> =
            Arc::new(move |req| {
                let (rtx, rrx) = std::sync::mpsc::sync_channel(1);
                let _ = tx_ask
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .send(GuiEvent::AskUser { req, reply: rtx });
                loop {
                    if cancel_ask.load(Ordering::Relaxed) {
                        return Err("Question cancelled by user.".to_string());
                    }
                    match rrx.recv_timeout(Duration::from_millis(100)) {
                        Ok(res) => return res,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                            return Err("Question channel closed.".to_string());
                        }
                    }
                }
            });
        let tx_oracle = tx_sync.clone();
        let cancel_oracle = cancel.clone();
        let confirm_oracle_hook: Arc<dyn Fn(OracleRequest) -> bool + Send + Sync> =
            Arc::new(move |req| {
                let (rtx, rrx) = std::sync::mpsc::sync_channel(1);
                let _ = tx_oracle
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .send(GuiEvent::ConfirmOracle { req, reply: rtx });
                loop {
                    if cancel_oracle.load(Ordering::Relaxed) {
                        return false;
                    }
                    match rrx.recv_timeout(Duration::from_millis(100)) {
                        Ok(ok) => return ok,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return false,
                    }
                }
            });
        let tx_bash = tx_sync.clone();
        let cancel_bash = cancel.clone();
        let confirm_bash_hook: Arc<dyn Fn(agent::DestructiveCommand) -> bool + Send + Sync> =
            Arc::new(move |req| {
                let (rtx, rrx) = std::sync::mpsc::sync_channel(1);
                let _ = tx_bash
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .send(GuiEvent::ConfirmBash { req, reply: rtx });
                loop {
                    if cancel_bash.load(Ordering::Relaxed) {
                        return false;
                    }
                    match rrx.recv_timeout(Duration::from_millis(100)) {
                        Ok(ok) => return ok,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return false,
                    }
                }
            });
        let ctx_bg = self.egui_ctx.clone();
        thread::spawn(move || {
            let _ = agent::run_agent_with_loop(
                &cfg,
                initial,
                &|e: &AgentEvent| {
                    let _ = tx_sync
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .send(GuiEvent::Agent(e.clone()));
                    if let Some(ref c) = ctx_bg {
                        c.request_repaint();
                    }
                },
                AgentHooks {
                    cancel: Some(cancel),
                    steer_rx: Some(steer_rx),
                    confirm_oracle: Some(confirm_oracle_hook),
                    confirm_bash: Some(confirm_bash_hook),
                    ask_user: Some(ask_user_hook),
                },
            );
            let _ = tx_sync
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .send(GuiEvent::Done);
            if let Some(ref c) = ctx_bg {
                c.request_repaint();
            }
        });
    }

    pub(crate) fn run_task(&mut self, task: String) {
        self.run_task_inner(task, true);
    }

    pub(crate) fn retry_last_prompt(&mut self) {
        if self.active_is_running() {
            return;
        }
        let Some(prompt) = self.last_prompt.clone() else {
            return;
        };
        while self
            .lines
            .last()
            .map(|l| l.starts_with("ERROR: "))
            .unwrap_or(false)
        {
            self.lines.pop();
        }
        self.run_task_inner(prompt, false);
        self.follow = true;
        self.scroll_to_bottom_now = true;
    }

    pub(crate) fn regenerate_last(&mut self) {
        if self.active_is_running() {
            return;
        }
        let Some(sd) = self.cfg.session_dir.clone() else {
            return;
        };
        let Some(prompt) = rewind_transcript_to_last_user(&sd) else {
            self.toast("Nothing to regenerate yet.", true);
            return;
        };
        self.lines = session_lines(&sd);
        self.follow = true;
        self.scroll_to_bottom_now = true;
        self.start_run_for_session(&sd, prompt, false, true, Vec::new());
    }

    fn run_task_inner(&mut self, task: String, echo_user: bool) {
        if task.trim().is_empty() && self.pending_attachments.is_empty() {
            return;
        }
        if self.cfg.session_dir.is_none() {
            let fallback_title = if task.trim().is_empty() && !self.pending_attachments.is_empty() {
                format!("Attached {}", self.pending_attachments[0].name)
            } else {
                task.clone()
            };
            if let Err(e) = self.materialize_active_draft(Some(&fallback_title)) {
                self.toast(&e, true);
                return;
            }
        }
        let Some(sd) = self.cfg.session_dir.clone() else {
            return;
        };
        if self.runs.contains_key(&sd) {
            if !self.pending_attachments.is_empty() {
                self.migrate_pending_attachments(&sd);
            }
            let atts = std::mem::take(&mut self.pending_attachments);
            if let Some(run) = self.runs.get_mut(&sd) {
                run.queued.push((task, atts));
            }
            return;
        }
        self.start_run_for_session(&sd, task, echo_user, true, Vec::new());
    }

    pub(crate) fn run_slash_command(&mut self, raw: &str) -> bool {
        let trimmed = raw.trim();
        let (cmd, rest) = match trimmed.split_once(char::is_whitespace) {
            Some((c, r)) => (c, r.trim()),
            None => (trimmed, ""),
        };
        match cmd {
            "/help" => {
                self.lines.push(
                    "@note Commands: /passes [single|auto|critique|parallel] · /refine · /verify [cmd] · /compact [focus] · /effort low|high|xhigh|default · /oracle <question> · /oracle-plan <task> · /branch · /stash · /checkpoint [label] · /undo · /clear"
                        .to_string(),
                );
                true
            }
            "/branch" => {
                self.branch_current_session(None);
                true
            }
            "/stash" => {
                let to_stash = if !rest.is_empty() {
                    rest.to_string()
                } else {
                    self.input.trim().to_string()
                };
                if to_stash.is_empty() || to_stash.starts_with('/') {
                    self.stash_popup_open = !self.stash_popup_open;
                } else {
                    self.stashed_prompts.insert(0, to_stash);
                    self.stashed_prompts.truncate(10);
                    self.input.clear();
                    self.sync_active_draft_text();
                    let _ = save_settings(&self.settings_snapshot());
                    self.toast("Draft stashed", false);
                }
                true
            }
            "/oracle" => {
                if rest.is_empty() {
                    self.toast("Usage: /oracle <question>", true);
                    return true;
                }
                if self.cfg.session_dir.is_none() {
                    if let Err(e) = self.materialize_active_draft(Some(rest)) {
                        self.toast(&e, true);
                        return true;
                    }
                }
                let Some(sd) = self.cfg.session_dir.clone() else {
                    return true;
                };
                if self.runs.contains_key(&sd) {
                    self.toast("Wait for the current run to finish first.", true);
                    return true;
                }
                let (tx, rx) = std::sync::mpsc::channel();
                let (steer_tx, _srx) = std::sync::mpsc::channel();
                let cancel = Arc::new(AtomicBool::new(false));
                let model_label = self.cfg.oracle.model_display();
                self.runs.insert(
                    sd.clone(),
                    ActiveRun {
                        rx,
                        steer_tx,
                        cancel: cancel.clone(),
                        started: Instant::now(),
                        partial: String::new(),
                        reasoning: String::new(),
                        live_tool_cmd: None,
                        live_tool_out: String::new(),
                        live_status: Some(format!("Consulting oracle ({model_label})…")),
                        live_subagents: Vec::new(),
                        active_delegate_header: None,
                        turn_count: 0,
                        tok_chars: 0,
                        first_tok_at: None,
                        last_tok_s: None,
                        ctx_tokens: self.ctx_tokens,
                        ctx_measured: self.ctx_measured,
                        lines_cache: self.lines.clone(),
                        queued: Vec::new(),
                        last_prompt: String::new(),
                        pending_question: None,
                        pending_oracle: None,
                        pending_bash: None,
                    },
                );
                let cfg = self.cfg.clone();
                let sd_bg = sd.clone();
                let question = rest.to_string();
                let req = OracleRequest {
                    kind: "question".to_string(),
                    question: question.clone(),
                    files: Vec::new(),
                    include_diff: false,
                    model_label: model_label.clone(),
                };
                thread::spawn(move || {
                    let t0 = Instant::now();
                    let result = agent::run_oracle(&cfg, &req, Some(&cancel));
                    if let Ok(ref reply) = result {
                        agent::append_oracle_exchange(
                            &cfg,
                            &sd_bg,
                            "question",
                            &model_label,
                            &question,
                            reply,
                        );
                    }
                    let _ = tx.send(GuiEvent::OracleDirect {
                        kind: "question".to_string(),
                        model: model_label,
                        result,
                        elapsed_secs: t0.elapsed().as_secs(),
                    });
                    let _ = tx.send(GuiEvent::Done);
                });
                true
            }
            "/oracle-plan" | "/plan-oracle" => {
                if rest.is_empty() {
                    self.toast("Usage: /oracle-plan <task>", true);
                    return true;
                }
                if self.cfg.session_dir.is_none() {
                    if let Err(e) = self.materialize_active_draft(Some(rest)) {
                        self.toast(&e, true);
                        return true;
                    }
                }
                let Some(sd) = self.cfg.session_dir.clone() else {
                    return true;
                };
                if self.runs.contains_key(&sd) {
                    self.toast("Wait for the current run to finish first.", true);
                    return true;
                }
                let (tx, rx) = std::sync::mpsc::channel();
                let (steer_tx, _srx) = std::sync::mpsc::channel();
                let cancel = Arc::new(AtomicBool::new(false));
                let model_label = self.cfg.oracle.model_display();
                self.runs.insert(
                    sd.clone(),
                    ActiveRun {
                        rx,
                        steer_tx,
                        cancel: cancel.clone(),
                        started: Instant::now(),
                        partial: String::new(),
                        reasoning: String::new(),
                        live_tool_cmd: None,
                        live_tool_out: String::new(),
                        live_status: Some(format!("Planning with oracle ({model_label})…")),
                        live_subagents: Vec::new(),
                        active_delegate_header: None,
                        turn_count: 0,
                        tok_chars: 0,
                        first_tok_at: None,
                        last_tok_s: None,
                        ctx_tokens: self.ctx_tokens,
                        ctx_measured: self.ctx_measured,
                        lines_cache: self.lines.clone(),
                        queued: Vec::new(),
                        last_prompt: rest.to_string(),
                        pending_question: None,
                        pending_oracle: None,
                        pending_bash: None,
                    },
                );
                let mut cfg = self.cfg.clone();
                cfg.session_dir = Some(sd.clone());
                let task = rest.to_string();
                let sd_bg = sd.clone();
                thread::spawn(move || {
                    let t0 = Instant::now();
                    let map = agent::build_repo_map(&cfg.workdir, None, None, 35);
                    let req = OracleRequest {
                        kind: "plan".to_string(),
                        question: agent::build_oracle_plan_question(&task, &map),
                        files: Vec::new(),
                        include_diff: false,
                        model_label: model_label.clone(),
                    };
                    let result = agent::run_oracle(&cfg, &req, Some(&cancel)).map(|reply| {
                        let steps = agent::parse_oracle_plan_steps(&reply);
                        let n_steps = steps.len();
                        if !steps.is_empty() {
                            let arr = Value::arr(
                                steps
                                    .into_iter()
                                    .map(|g| {
                                        Value::obj(vec![
                                            ("goal".into(), Value::str(g)),
                                            ("status".into(), Value::str("pending")),
                                        ])
                                    })
                                    .collect(),
                            );
                            let _ = agent::save_plan(&cfg, &arr);
                        }
                        agent::append_oracle_exchange(
                            &cfg,
                            &sd_bg,
                            "plan",
                            &model_label,
                            &task,
                            &reply,
                        );
                        (reply, n_steps)
                    });
                    let _ = tx.send(GuiEvent::OraclePlanReady {
                        model: model_label,
                        task,
                        result,
                        elapsed_secs: t0.elapsed().as_secs(),
                    });
                    let _ = tx.send(GuiEvent::Done);
                });
                true
            }
            "/clear" => {
                let p = fs::canonicalize(&self.cfg.workdir)
                    .unwrap_or_else(|_| self.cfg.workdir.clone())
                    .display()
                    .to_string();
                let _ = self.open_new_thread(&p);
                true
            }
            "/passes" | "/loop" => {
                let mut parts = rest.split_whitespace();
                let Some(mode_str) = parts.next() else {
                    let wd_cur = self.cfg.workdir.clone();
                    let (cur, _) = self.effective_loop_mode_for(&wd_cur);
                    let next = cur.next();
                    self.set_active_loop_mode(next);
                    self.toast(&format!("Multi-pass: {}", next.label()), false);
                    return true;
                };
                let Some(m) = agent::LoopMode::parse_opt(mode_str) else {
                    self.toast(
                        "Pass mode must be single, auto, critique, or parallel",
                        true,
                    );
                    return true;
                };
                self.set_active_loop_mode(m);
                if let Some(p) = parts.next().and_then(|s| s.parse::<usize>().ok()) {
                    self.cfg.loop_cfg.max_passes = p.clamp(2, 4);
                    self.save_settings_live();
                }
                self.toast(&format!("Multi-pass: {}", m.label()), false);
                true
            }
            "/refine" => {
                self.set_active_loop_mode(agent::LoopMode::Auto);
                self.toast("Multi-pass: Auto (static checks + second look)", false);
                true
            }
            "/verify" => {
                self.set_active_loop_mode(agent::LoopMode::Auto);
                if !rest.is_empty() {
                    self.set_active_verify_cmd(Some(rest.to_string()));
                    self.toast(&format!("Project static check: {rest}"), false);
                } else {
                    let wd = self.cfg.workdir.clone();
                    let has_file_override = self
                        .cached_project_file(&wd)
                        .and_then(|p| p.verify_cmd)
                        .map(|v| !v.trim().is_empty())
                        .unwrap_or(false);
                    if has_file_override {
                        self.set_active_verify_cmd(Some("auto".to_string()));
                    } else {
                        self.set_active_verify_cmd(None);
                    }
                    let lbl = agent::detect_project_check_label(&wd)
                        .unwrap_or_else(|| "auto-detect".to_string());
                    self.toast(&format!("Multi-pass: Auto ({lbl})"), false);
                }
                true
            }
            "/effort" => {
                let val = if rest.eq_ignore_ascii_case("default") || rest.is_empty() {
                    ""
                } else {
                    rest
                };
                if val.eq_ignore_ascii_case("none") {
                    self.toast(
                        "Thinking effort 'none' is disabled — use low, high, xhigh, or default",
                        true,
                    );
                    return true;
                }
                if !val.is_empty() && !matches!(val, "low" | "high" | "xhigh") {
                    self.toast("Effort must be low, high, xhigh, or default", true);
                    return true;
                }
                self.set_active_reasoning_effort(val.to_string());
                self.toast(
                    &format!(
                        "Reasoning effort: {}",
                        if val.is_empty() { "server default" } else { val }
                    ),
                    false,
                );
                true
            }
            "/checkpoint" => {
                if self.cfg.session_dir.is_none() {
                    if let Err(e) = self.materialize_active_draft(None) {
                        self.toast(&e, true);
                        return true;
                    }
                }
                let Some(sd) = self.cfg.session_dir.clone() else {
                    return true;
                };
                let label = if rest.is_empty() { "manual" } else { rest };
                match snapshots::checkpoint(&self.cfg.workdir, &sd, label) {
                    Ok(snap) => {
                        let msg = format!(
                            "Saved checkpoint {} ({})",
                            &snap.commit[..snap.commit.len().min(8)],
                            snap.label
                        );
                        self.lines.push(format!("@note {msg}"));
                        self.toast(&msg, false);
                    }
                    Err(e) => self.toast(&e, true),
                }
                true
            }
            "/undo" => {
                let Some(sd) = self.cfg.session_dir.clone() else {
                    self.toast("No session checkpoints yet.", true);
                    return true;
                };
                let snaps = snapshots::list(&sd);
                if let Some(latest) = snaps.last().cloned() {
                    self.confirm_undo = Some((sd, latest));
                } else {
                    self.toast("No checkpoints saved for this thread.", true);
                }
                true
            }
            "/compact" => {
                let Some(sd) = self.cfg.session_dir.clone() else {
                    self.toast("Nothing to compact yet.", true);
                    return true;
                };
                if self.runs.contains_key(&sd) {
                    self.toast("Wait for the current run to finish before compacting.", true);
                    return true;
                }
                let tx_path = sd.join("transcript.json");
                let mut msgs = agent::load_transcript_file(&tx_path);
                if msgs.len() <= 2 {
                    self.toast("Nothing older to compact yet.", false);
                    return true;
                }
                let (tx, rx) = std::sync::mpsc::channel();
                let (steer_tx, _srx) = std::sync::mpsc::channel();
                let cancel = Arc::new(AtomicBool::new(false));
                let run = ActiveRun {
                    rx,
                    steer_tx,
                    cancel: cancel.clone(),
                    started: Instant::now(),
                    partial: String::new(),
                    reasoning: String::new(),
                    live_tool_cmd: None,
                    live_tool_out: String::new(),
                    live_status: Some("Compacting context…".to_string()),
                    live_subagents: Vec::new(),
                    active_delegate_header: None,
                    turn_count: 0,
                    tok_chars: 0,
                    first_tok_at: None,
                    last_tok_s: None,
                    ctx_tokens: self.ctx_tokens,
                    ctx_measured: self.ctx_measured,
                    lines_cache: self.lines.clone(),
                    queued: Vec::new(),
                    last_prompt: String::new(),
                    pending_question: None,
                    pending_oracle: None,
                    pending_bash: None,
                };
                self.runs.insert(sd.clone(), run);
                let cfg = self.cfg.clone();
                let window = if self.ctx_window > 0 {
                    self.ctx_window
                } else {
                    131_072
                };
                let focus = if rest.is_empty() {
                    None
                } else {
                    Some(rest.to_string())
                };
                thread::spawn(move || {
                    let res = match parse_base_url(&cfg.base_url) {
                        Ok(mut client) => {
                            if !cfg.api_key.is_empty() {
                                client = client.with_api_key(Some(cfg.api_key.clone()));
                            }
                            match agent::compact_messages(
                                &cfg,
                                &client,
                                &mut msgs,
                                window,
                                focus.as_deref(),
                                Some(&cancel),
                            ) {
                                Ok(detail) => {
                                    let tmp = sd.join("transcript.json.tmp");
                                    let body = msgs
                                        .iter()
                                        .map(|m| m.to_json())
                                        .collect::<Vec<_>>()
                                        .join("\n");
                                    let _ = fs::write(&tmp, body)
                                        .and_then(|_| fs::rename(&tmp, &tx_path));
                                    Ok((detail, agent::estimate_tokens(&msgs)))
                                }
                                Err(e) => Err(e),
                            }
                        }
                        Err(e) => Err(e),
                    };
                    let _ = tx.send(GuiEvent::Compacted(res));
                    let _ = tx.send(GuiEvent::Done);
                });
                true
            }
            _ => {
                let low = cmd.to_lowercase();
                if let Some(custom) = agent::load_custom_commands(&self.cfg.workdir)
                    .into_iter()
                    .find(|c| c.name == low)
                {
                    let expanded = agent::expand_custom_command(&custom, rest);
                    self.run_task(expanded);
                    true
                } else {
                    false
                }
            }
        }
    }

    pub(crate) fn close_all_popups(&mut self) {
        self.project_picker_open = false;
        self.model_menu_open = false;
        self.loop_menu_open = false;
        self.stash_popup_open = false;
        self.oracle_model_picker_open = false;
        self.oracle_model_filter.clear();
    }

    pub(crate) fn close_settings(&mut self) {
        self.commit_settings_fields();
        self.oracle_model_picker_open = false;
        self.oracle_model_filter.clear();
        self.show_settings = false;
    }

    pub(crate) fn save_settings_live(&self) {
        if !self.demo_mode {
            let _ = save_settings(&self.settings_snapshot());
        }
    }

    pub(crate) fn show_workspace_panel(&mut self, vw: f32) {
        if !self.right_panel_open {
            self.toggle_workspace_panel(vw);
        } else {
            let (shown, _, _, _) = self.rp_layout(vw);
            if !shown {
                self.sidebar_open = false;
                self.side_dirty = true;
            }
        }
    }

    fn reset_view_state(&mut self) {
        self.close_all_popups();
        self.auto_expanded_tools.clear();
        self.thread_find_open = false;
        self.thread_find_query.clear();
        self.last_prompt = None;
        self.last_timings = TurnTimings::default();
        self.scroll_to_line_idx = None;
        self.pending_attachments.clear();
        self.composer_popup_dismissed_for = None;
    }

    pub(crate) fn submit(&mut self) {
        if self.input.trim().is_empty() && self.pending_attachments.is_empty() {
            return;
        }
        let task = self.input.trim_end().to_string();
        if task.trim_start().starts_with('/') && self.run_slash_command(&task) {
            self.input.clear();
            self.sync_active_draft_text();
            self.save_current_input();
            self.want_focus = true;
            return;
        }
        self.sync_active_draft_text();
        if self.cfg.session_dir.is_none() {
            let fallback_title = if task.trim().is_empty() && !self.pending_attachments.is_empty() {
                format!("Attached {}", self.pending_attachments[0].name)
            } else {
                task.clone()
            };
            if let Err(e) = self.materialize_active_draft(Some(&fallback_title)) {
                self.toast(&e, true);
                return;
            }
        }
        self.input.clear();
        self.save_current_input();
        if task.trim().is_empty() && self.pending_attachments.is_empty() {
            return;
        }
        self.follow = true;
        self.scroll_to_bottom_now = true;
        self.run_task(task);
        self.want_focus = true;
    }

    pub(crate) fn init_ctx(&mut self, ctx: &egui::Context) {
        self.egui_ctx = Some(ctx.clone());
        if !self.fonts_ready {
            ensure_fonts(ctx);
            self.fonts_ready = true;
        }
        self.style(ctx);
        ctx.set_zoom_factor(self.ui_scale);
        self.styles_done = true;
    }

    pub(crate) fn apply_theme(
        &mut self,
        ctx: &egui::Context,
        id: &str,
        appearance: Appearance,
        persist: bool,
    ) {
        let (resolved_id, resolved_theme) = resolve_theme(&self.themes, id, appearance);
        self.theme_id = resolved_id;
        self.appearance = appearance;
        self.active_theme = resolved_theme;
        set_active_theme(resolved_theme);
        if let Some(fv) = self.open_file.as_mut() {
            fv.wrapped_cache = None;
        }
        self.style(ctx);
        if persist {
            self.save_settings_live();
        }
        ctx.request_repaint();
    }

    fn style(&self, ctx: &egui::Context) {
        let t = self.active_theme;
        set_active_theme(t);
        ctx.set_theme(if t.is_light {
            egui::ThemePreference::Light
        } else {
            egui::ThemePreference::Dark
        });
        let mut v = if t.is_light {
            egui::Visuals::light()
        } else {
            egui::Visuals::dark()
        };
        v.override_text_color = None;
        v.panel_fill = t.bg;
        v.window_fill = t.raised;
        v.window_stroke = Stroke::new(1.0, t.hair);
        v.window_corner_radius = CornerRadius::same(t.r_modal);
        v.menu_corner_radius = CornerRadius::same(t.r_ctrl);
        v.popup_shadow = egui::epaint::Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: t.shadow,
        };
        v.window_shadow = egui::epaint::Shadow {
            offset: [0, 16],
            blur: 40,
            spread: 0,
            color: t.shadow,
        };
        v.faint_bg_color = t.side;
        v.extreme_bg_color = t.code_bg;
        v.text_edit_bg_color = Some(t.bg);
        v.code.bg_color = t.code_bg;
        v.code.stroke = Stroke::new(1.0, t.code_border);
        v.selection.bg_fill = t.select;
        v.selection.stroke = Stroke::new(1.0, t.ink);
        v.text_cursor.stroke = Stroke::new(2.0, t.link);
        v.hyperlink_color = t.link;
        v.warn_fg_color = t.warn;
        v.error_fg_color = t.red;
        v.weak_text_color = Some(t.faint);
        v.interact_cursor = Some(egui::CursorIcon::PointingHand);
        let rc = CornerRadius::same(t.r_ctrl);
        v.widgets.noninteractive.bg_fill = t.raised;
        v.widgets.noninteractive.weak_bg_fill = t.raised;
        v.widgets.noninteractive.bg_stroke = Stroke::NONE;
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, t.ink);
        v.widgets.noninteractive.corner_radius = rc;
        v.widgets.inactive.bg_fill = t.surface_ctrl;
        v.widgets.inactive.weak_bg_fill = t.raised;
        v.widgets.inactive.bg_stroke = Stroke::NONE;
        v.widgets.inactive.fg_stroke = Stroke::new(1.0, t.soft);
        v.widgets.inactive.corner_radius = rc;
        v.widgets.hovered.bg_fill = t.hover_side;
        v.widgets.hovered.weak_bg_fill = t.hover_side;
        v.widgets.hovered.bg_stroke = Stroke::NONE;
        v.widgets.hovered.fg_stroke = Stroke::new(1.0, t.ink);
        v.widgets.hovered.corner_radius = rc;
        v.widgets.active.bg_fill = t.press_side;
        v.widgets.active.weak_bg_fill = t.press_side;
        v.widgets.active.bg_stroke = Stroke::NONE;
        v.widgets.active.fg_stroke = Stroke::new(1.0, t.ink);
        v.widgets.active.corner_radius = rc;
        v.widgets.open.bg_fill = t.sel_side;
        v.widgets.open.weak_bg_fill = t.sel_side;
        v.widgets.open.bg_stroke = Stroke::NONE;
        v.widgets.open.fg_stroke = Stroke::new(1.0, t.ink);
        v.widgets.open.corner_radius = rc;
        ctx.all_styles_mut(|s| {
            s.visuals = v.clone();
            let mut scroll = egui::style::ScrollStyle::floating();
            scroll.bar_width = 6.0;
            scroll.floating_width = 4.0;
            scroll.bar_outer_margin = 4.0;
            scroll.handle_min_length = 28.0;
            s.spacing.scroll = scroll;
            s.text_styles.insert(egui::TextStyle::Small, f(T_CAPTION));
            s.text_styles.insert(egui::TextStyle::Body, f(T_MICRO));
            s.text_styles.insert(egui::TextStyle::Monospace, mono(T_MONO));
            s.text_styles.insert(egui::TextStyle::Button, fm(T_SMALL));
            s.text_styles.insert(egui::TextStyle::Heading, fb(T_TITLE));
            s.spacing.tooltip_width = 320.0;
            s.spacing.menu_margin = egui::Margin::symmetric(10, 6);
            s.interaction.tooltip_delay = 0.30;
            s.interaction.tooltip_grace_time = 0.35;
            let mut sc = egui::style::ScrollStyle::floating();
            sc.bar_width = 6.0;
            sc.floating_width = 4.0;
            sc.bar_inner_margin = 3.0;
            sc.handle_min_length = 28.0;
            sc.active_background_opacity = 0.0;
            sc.interact_background_opacity = 0.0;
            sc.active_handle_opacity = 0.36;
            sc.interact_handle_opacity = 0.58;
            s.spacing.scroll = sc;
        });
    }

    pub(crate) fn mark_drafts_dirty(&mut self) {
        self.drafts_dirty = true;
        if self.drafts_dirty_at.is_none() {
            self.drafts_dirty_at = Some(Instant::now());
        }
    }

    fn persist_drafts(&mut self) {
        if !self.demo_mode {
            let list: Vec<(String, String)> = self
                .pending_drafts
                .iter()
                .filter(|d| !d.text.trim().is_empty())
                .map(|d| (d.project.clone(), d.text.clone()))
                .collect();
            let _ = save_saved_drafts(&list);
        }
        self.drafts_dirty = false;
        self.drafts_dirty_at = None;
    }

    pub(crate) fn save_current_input(&mut self) {
        if let Some(id) = self.active_draft {
            let text = self.input.clone();
            let mut changed = false;
            if let Some(d) = self.pending_drafts.iter_mut().find(|d| d.id == id) {
                if d.text != text {
                    d.text = text;
                    changed = true;
                }
            }
            if changed {
                self.mark_drafts_dirty();
            }
        } else if let Some(sd) = &self.cfg.session_dir {
            let k = sd.display().to_string();
            if self.input.is_empty() {
                self.drafts.remove(&k);
            } else {
                self.drafts.insert(k, self.input.clone());
            }
        }
    }

    pub(crate) fn sync_active_draft_text(&mut self) {
        if let Some(id) = self.active_draft {
            let text = self.input.clone();
            let mut changed = false;
            if let Some(d) = self.pending_drafts.iter_mut().find(|d| d.id == id) {
                if d.text != text {
                    d.text = text;
                    changed = true;
                }
            }
            if changed {
                self.mark_drafts_dirty();
            }
        }
    }

    fn load_session_draft(&mut self) {
        let k = self
            .cfg
            .session_dir
            .as_ref()
            .map(|d| d.display().to_string())
            .unwrap_or_else(|| "none".into());
        self.input = self.drafts.get(&k).cloned().unwrap_or_default();
    }

    fn activate_draft_inner(&mut self, id: u64) {
        let Some((project, text)) = self
            .pending_drafts
            .iter()
            .find(|d| d.id == id)
            .map(|d| (d.project.clone(), d.text.clone()))
        else {
            return;
        };
        self.active_draft = Some(id);
        self.cfg.session_dir = None;
        self.cfg.workdir = PathBuf::from(&project);
        self.default_project = project.clone();
        ensure_project(&mut self.projects, &project);
        self.clear_project_caches();
        self.open_file = None;
        self.show_settings = false;
        self.reset_view_state();
        self.lines.clear();
        self.open_thoughts.clear();
        self.expanded_tools.clear();
        self.thumb_cache.clear();
        self.lightbox_cache.clear();
        self.lightbox_image = None;
        self.session_artifacts_cache = None;
        self.ctx_tokens = 0;
        self.ctx_measured = false;
        self.ctx_breakdown = agent::ContextBreakdown::default();
        self.follow = true;
        self.input = text;
        self.find_text.clear();
        self.expanded_projects.insert(project.clone());
        self.expanded_projects
            .insert(self.default_project.clone());
        self.scroll_to_project = Some(project);
        self.want_focus = true;
        self.save_settings_live();
    }

    pub(crate) fn activate_draft(&mut self, id: u64) -> bool {
        self.save_current_input();
        self.activate_draft_inner(id);
        true
    }

    pub(crate) fn open_new_thread(&mut self, project: &str) -> bool {
        let path = match normalize_project(Path::new(project)) {
            Ok(p) => p,
            Err(e) => {
                self.toast(&format!("Cannot open project: {e}"), true);
                return false;
            }
        };
        self.save_current_input();
        if let Some(id) = self.active_draft {
            if let Some(d) = self.pending_drafts.iter().find(|d| d.id == id) {
                if d.project == path && d.text.trim().is_empty() && self.lines.is_empty() {
                    self.want_focus = true;
                    self.find_text.clear();
                    self.expanded_projects.insert(path);
                    return true;
                }
            }
        }
        if let Some(id) = self
            .pending_drafts
            .iter()
            .find(|d| d.project == path && d.text.trim().is_empty())
            .map(|d| d.id)
        {
            self.activate_draft_inner(id);
            return true;
        }
        let id = self.next_draft_id;
        self.next_draft_id += 1;
        let seq = self.next_draft_id;
        self.pending_drafts.push(ProjectDraft {
            id,
            project: path.clone(),
            text: String::new(),
            created_seq: seq,
        });
        self.activate_draft_inner(id);
        true
    }

    pub(crate) fn discard_draft(&mut self, id: u64) {
        let Some(pos) = self.pending_drafts.iter().position(|d| d.id == id) else {
            return;
        };
        let draft = self.pending_drafts.remove(pos);
        self.mark_drafts_dirty();
        if self.active_draft == Some(id) {
            self.active_draft = None;
            let latest = self.sessions.iter().find_map(|(d, _, _)| {
                if session_cwd(d).as_deref() == Some(draft.project.as_str()) {
                    Some(d.clone())
                } else {
                    None
                }
            });
            if let Some(dir) = latest {
                self.open_session(&dir);
            } else {
                self.cfg.workdir = PathBuf::from(&draft.project);
                let _ = self.open_new_thread(&draft.project);
            }
        }
    }

    fn materialize_active_draft(&mut self, fallback_title: Option<&str>) -> Result<(), String> {
        let Some(id) = self.active_draft else {
            return Err("No active draft".to_string());
        };
        self.sync_active_draft_text();
        let Some(project) = self
            .pending_drafts
            .iter()
            .find(|d| d.id == id)
            .map(|d| d.project.clone())
        else {
            return Err("No active draft".to_string());
        };
        let canon = normalize_project(Path::new(&project))
            .map_err(|_| format!("Project folder missing — choose another project: {project}"))?;
        let sd = agent::new_session_dir(None);
        let draft_title = self
            .pending_drafts
            .iter()
            .find(|d| d.id == id)
            .and_then(|d| {
                d.text
                    .lines()
                    .find(|l| !l.trim().is_empty())
                    .map(clean_thread_title)
            })
            .or_else(|| {
                fallback_title.and_then(|t| {
                    t.lines()
                        .find(|l| !l.trim().is_empty())
                        .map(clean_thread_title)
                })
            })
            .unwrap_or_else(|| "New thread".to_string());
        write_session_meta_title(&sd, Path::new(&canon), &draft_title);
        if !sd.join("meta.json").exists() {
            return Err("Could not create the session folder".to_string());
        }
        self.migrate_pending_attachments(&sd);
        self.cfg.workdir = PathBuf::from(&canon);
        self.default_project = canon;
        self.cfg.session_dir = Some(sd);
        self.pending_drafts.retain(|d| d.id != id);
        self.mark_drafts_dirty();
        self.active_draft = None;
        self.sessions = load_sessions(self.cfg.session_dir.as_deref());
        self.expanded_projects
            .insert(self.cfg.workdir.display().to_string());
        let _ = save_settings(&self.settings_snapshot());
        Ok(())
    }

    pub(crate) fn open_session(&mut self, dir: &Path) {
        self.save_current_input();
        self.active_draft = None;
        self.open_file = None;
        self.show_settings = false;
        self.reset_view_state();
        if let Some(run) = self.runs.get(dir) {
            self.lines = run.lines_cache.clone();
            self.ctx_tokens = run.ctx_tokens;
            self.ctx_measured = run.ctx_measured;
            self.ctx_breakdown = Self::read_session_breakdown(dir).1;
            self.last_prompt = Some(run.last_prompt.clone());
        } else {
            self.lines = session_lines(dir);
            if session_title(dir).is_none() {
                if let Some(first) = self
                    .lines
                    .iter()
                    .find_map(|l| l.strip_prefix("You: ").map(clean_thread_title))
                {
                    let cwd = session_cwd(dir)
                        .map(PathBuf::from)
                        .unwrap_or_else(|| self.cfg.workdir.clone());
                    write_session_meta_title(dir, &cwd, &first);
                }
            }
            let (est, bd) = Self::read_session_breakdown(dir);
            self.ctx_tokens = est;
            self.ctx_measured = false;
            self.ctx_breakdown = bd;
            self.last_prompt = self
                .lines
                .iter()
                .rev()
                .find_map(|l| l.strip_prefix("You: ").map(|s| s.to_string()));
        }
        self.open_thoughts.clear();
        self.follow = true;
        self.scroll_to_bottom_now = true;
        self.expanded_tools.clear();
        self.thumb_cache.clear();
        self.lightbox_cache.clear();
        self.lightbox_image = None;
        self.session_artifacts_cache = None;
        self.unread_sessions.remove(dir);
        self.cfg.session_dir = Some(dir.to_path_buf());
        self.load_session_draft();
        if let Some(cwd) = session_cwd(dir) {
            if let Ok(canon) = fs::canonicalize(&cwd) {
                if canon.is_dir() {
                    let key = canon.display().to_string();
                    self.cfg.workdir = canon;
                    self.default_project = key.clone();
                    ensure_project(&mut self.projects, &key);
                    self.clear_project_caches();
                    self.expanded_projects.insert(key);
                    self.save_settings_live();
                }
            }
        }
        self.expanded_projects
            .insert(self.cfg.workdir.display().to_string());
        self.want_focus = false;
    }

    pub(crate) fn open_file_view(&mut self, full: &Path, rel: &str) {
        self.close_all_popups();
        self.open_file = Some(load_file_view(full, rel));
        self.show_settings = false;
    }

    pub(crate) fn canonical_project_key(path: &Path) -> String {
        fs::canonicalize(path)
            .unwrap_or_else(|_| path.to_path_buf())
            .display()
            .to_string()
    }

    pub(crate) fn cached_project_file(&mut self, path: &Path) -> Option<agent::ProjectConfig> {
        let key = Self::canonical_project_key(path);
        let ttl = Duration::from_millis(2000);
        if let Some((t, v)) = self.project_file_cache.get(&key) {
            if t.elapsed() < ttl {
                return v.clone();
            }
        }
        let v = agent::load_project_config(Path::new(&key));
        self.project_file_cache.insert(key, (Instant::now(), v.clone()));
        v
    }

    pub(crate) fn cached_auto_check_label(&mut self, path: &Path) -> Option<String> {
        let key = Self::canonical_project_key(path);
        let ttl = Duration::from_millis(2000);
        if let Some((t, v)) = self.project_check_cache.get(&key) {
            if t.elapsed() < ttl {
                return v.clone();
            }
        }
        let v = agent::detect_project_check_label(Path::new(&key));
        self.project_check_cache.insert(key, (Instant::now(), v.clone()));
        v
    }

    pub(crate) fn invalidate_project_caches(&mut self) {
        self.project_file_cache.clear();
        self.project_check_cache.clear();
    }

    pub(crate) fn effective_loop_mode_for(&mut self, workdir: &Path) -> (agent::LoopMode, &'static str) {
        let key = Self::canonical_project_key(workdir);
        if let Some(m) = self.project_settings.get(&key).and_then(|p| p.loop_mode) {
            return (m, "override");
        }
        if let Some(m) = self.cached_project_file(workdir).and_then(|p| p.loop_mode) {
            return (m, "folk.json");
        }
        (self.cfg.loop_cfg.mode, "global")
    }

    pub(crate) fn effective_reasoning_effort_for(&mut self, workdir: &Path) -> (String, &'static str) {
        let key = Self::canonical_project_key(workdir);
        if let Some(e) = self
            .project_settings
            .get(&key)
            .and_then(|p| p.reasoning_effort.clone())
        {
            return (e, "override");
        }
        if let Some(e) = self
            .cached_project_file(workdir)
            .and_then(|p| p.reasoning_effort)
        {
            return (e, "folk.json");
        }
        (self.cfg.reasoning_effort.clone(), "global")
    }

    pub(crate) fn effective_verify_for(&mut self, workdir: &Path) -> (Option<String>, &'static str) {
        let key = Self::canonical_project_key(workdir);
        let local = self
            .project_settings
            .get(&key)
            .and_then(|p| p.verify_cmd.clone());
        let pf = self.cached_project_file(workdir);
        let auto_lbl = self.cached_auto_check_label(workdir);
        agent::effective_verify_summary(
            workdir,
            local.as_deref(),
            pf.as_ref(),
            auto_lbl.as_deref(),
        )
    }

    pub(crate) fn set_active_loop_mode(&mut self, mode: agent::LoopMode) {
        let wd = self.cfg.workdir.clone();
        let key = Self::canonical_project_key(&wd);
        let has_local = self
            .project_settings
            .get(&key)
            .and_then(|p| p.loop_mode)
            .is_some();
        let has_file = self
            .cached_project_file(&wd)
            .and_then(|p| p.loop_mode)
            .is_some();
        if has_local || has_file {
            self.project_settings.entry(key).or_default().loop_mode = Some(mode);
        } else {
            self.cfg.loop_cfg.mode = mode;
        }
        self.save_settings_live();
    }

    pub(crate) fn set_active_verify_cmd(&mut self, cmd: Option<String>) {
        let wd = self.cfg.workdir.clone();
        let key = Self::canonical_project_key(&wd);
        let entry = self.project_settings.entry(key).or_default();
        entry.verify_cmd = cmd.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        self.invalidate_project_caches();
        self.save_settings_live();
    }

    pub(crate) fn set_active_reasoning_effort(&mut self, effort: String) {
        let wd = self.cfg.workdir.clone();
        let key = Self::canonical_project_key(&wd);
        let norm = agent::normalize_reasoning_effort(&effort);
        let has_local = self
            .project_settings
            .get(&key)
            .and_then(|p| p.reasoning_effort.as_ref())
            .is_some();
        let has_file = self
            .cached_project_file(&wd)
            .and_then(|p| p.reasoning_effort)
            .is_some();
        if has_local || has_file {
            self.project_settings
                .entry(key)
                .or_default()
                .reasoning_effort = Some(norm);
        } else {
            self.cfg.reasoning_effort = norm.clone();
            self.reasoning_effort_field = norm;
        }
        self.save_settings_live();
    }

    pub(crate) fn select_settings_project(&mut self, path: Option<String>) {
        self.settings_project = path.clone();
        if let Some(p) = path {
            let vc = self
                .project_settings
                .get(&p)
                .and_then(|c| c.verify_cmd.clone())
                .unwrap_or_default();
            let is_custom = !vc.is_empty() && vc != "auto" && vc != "off";
            self.settings_project_verify_field = if is_custom { vc } else { String::new() };
            self.settings_project_custom_verify = is_custom;
        } else {
            self.settings_project_verify_field.clear();
            self.settings_project_custom_verify = false;
        }
        self.settings_scroll_gen = self.settings_scroll_gen.wrapping_add(1);
    }

    pub(crate) fn open_project_settings(&mut self, project_path: &str) {
        let canon = Self::canonical_project_key(Path::new(project_path));
        self.open_settings();
        self.settings_tab = 1;
        self.select_settings_project(Some(canon));
    }

    pub(crate) fn open_settings(&mut self) {
        self.close_all_popups();
        self.invalidate_project_caches();
        self.settings_project = None;
        self.settings_project_verify_field.clear();
        self.settings_project_custom_verify = false;
        self.model_field = self.cfg.model.clone();
        self.base_url_field = self.cfg.base_url.clone();
        self.api_key_field = self.cfg.api_key.clone();
        self.reasoning_effort_field = self.cfg.reasoning_effort.clone();
        self.max_tokens_field = self.cfg.max_tokens.to_string();
        self.max_turns_field = self.cfg.max_turns.to_string();
        self.temperature_field = self.cfg.temperature.to_string();
        self.compact_threshold_field = self.cfg.compact_threshold.to_string();
        self.oracle_model_field = self.cfg.oracle.model.clone();
        self.oracle_agent_field = self.cfg.oracle.agent.clone();
        self.oracle_max_calls_field = self.cfg.oracle.max_calls.to_string();
        self.workdir_field = self.default_project.clone();
        self.settings_search.clear();
        self.settings_jump = None;
        self.settings_scroll_gen = self.settings_scroll_gen.wrapping_add(1);
        self.oracle_model_picker_open = false;
        self.oracle_model_filter.clear();
        self.show_settings = true;
        if self.cfg.oracle.mode != "off" && !self.oracle_probed_once && !self.oracle_probe_pending {
            self.start_oracle_probe(false);
        }
    }

    pub(crate) fn start_oracle_probe(&mut self, toast_on_finish: bool) {
        if self.oracle_probe_pending {
            return;
        }
        self.oracle_probe_pending = true;
        self.oracle_probe_toast = toast_on_finish;
        let tx = self.oracle_probe_tx.clone();
        let workdir = self.cfg.workdir.clone();
        thread::spawn(move || {
            let res = agent::probe_opencode(&workdir);
            let _ = tx.send(res);
        });
    }

    pub(crate) fn apply_oracle_probe(&mut self, res: Result<agent::OpenCodeCatalog, String>) {
        self.oracle_probe_pending = false;
        self.oracle_probed_once = true;
        let toast = std::mem::take(&mut self.oracle_probe_toast);
        match res {
            Ok(cat) => {
                let ver = cat.version.clone();
                let n = cat.models.len();
                self.oracle_catalog = Some(cat);
                self.oracle_probe_error = None;
                if toast {
                    self.toast(
                        &format!(
                            "OpenCode {} · {} model{}",
                            if ver.is_empty() { "ready" } else { ver.as_str() },
                            n,
                            if n == 1 { "" } else { "s" }
                        ),
                        false,
                    );
                }
            }
            Err(err) => {
                self.oracle_catalog = None;
                self.oracle_probe_error = Some(err.clone());
                if toast {
                    let first = err.lines().next().unwrap_or("OpenCode probe failed");
                    self.toast(first, true);
                }
            }
        }
    }

    pub(crate) fn toast(&mut self, msg: &str, is_error: bool) {
        if let Some(pos) = self.toasts.iter().position(|t| t.msg == msg && t.is_error == is_error) {
            self.toasts.remove(pos);
        }
        if self.toasts.len() >= 3 {
            if let Some(non_err) = self.toasts.iter().position(|t| !t.is_error) {
                self.toasts.remove(non_err);
            } else {
                self.toasts.pop_front();
            }
        }
        self.toasts.push_back(ToastEntry {
            msg: msg.to_string(),
            is_error,
            at: Instant::now(),
        });
    }

    pub(crate) fn open_add_project(&mut self, origin: AddProjectOrigin) {
        self.close_all_popups();
        self.add_project_origin = origin;
        self.add_project_open = true;
        self.add_project_field.clear();
        self.add_project_error.clear();
        self.add_project_focus = true;
        self.add_project_sel = None;
        self.add_project_tried_submit = false;
        self.add_project_suggest_key.clear();
        self.add_project_suggestions.clear();
    }

    fn resolve_project_input(raw: &str, default_project: &str) -> String {
        let raw = raw.trim();
        let expanded = expand_tilde(raw);
        if expanded.is_empty() {
            return String::new();
        }
        if Path::new(&expanded).is_absolute() {
            expanded
        } else {
            format!(
                "{}/{}",
                default_project.trim_end_matches('/'),
                expanded.trim_start_matches("./")
            )
        }
    }

    pub(crate) fn check_project_path(
        raw: &str,
        projects: &[String],
        default_project: &str,
    ) -> ProjectPathState {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return ProjectPathState::Empty;
        }
        let resolved = Self::resolve_project_input(trimmed, default_project);
        let path = Path::new(&resolved);
        match fs::metadata(path) {
            Ok(md) if md.is_dir() => match fs::canonicalize(path) {
                Ok(c) => {
                    let p = c.display().to_string();
                    if projects.iter().any(|x| x == &p) {
                        ProjectPathState::Existing { path: p }
                    } else {
                        ProjectPathState::New { path: p }
                    }
                }
                Err(e) => ProjectPathState::Error {
                    msg: format!("Can't open that folder: {e}"),
                },
            },
            Ok(_) => ProjectPathState::File {
                raw: trimmed.to_string(),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => ProjectPathState::NotFound {
                raw: trimmed.to_string(),
            },
            Err(e) => ProjectPathState::Error {
                msg: format!("Can't open that folder: {e}"),
            },
        }
    }

    pub(crate) fn compute_project_suggestions(
        raw: &str,
        default_project: &str,
        projects: &[String],
    ) -> Vec<ProjectSuggestion> {
        let expanded = expand_tilde(raw.trim());
        let (dir, leaf, show_parent) = if expanded.is_empty() {
            let base = Path::new(default_project);
            (
                base.parent()
                    .map(|p| p.to_path_buf())
                    .unwrap_or_else(|| PathBuf::from("/")),
                String::new(),
                false,
            )
        } else if expanded.ends_with('/') || Path::new(&expanded).is_dir() {
            (PathBuf::from(&expanded), String::new(), true)
        } else {
            let p = Path::new(&expanded);
            (
                p.parent()
                    .map(|x| x.to_path_buf())
                    .unwrap_or_else(|| PathBuf::from("/")),
                p.file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default(),
                true,
            )
        };
        let mut out = Vec::new();
        if show_parent {
            if let Some(parent) = dir.parent() {
                let complete = format!("{}/", parent.display().to_string().trim_end_matches('/'));
                out.push(ProjectSuggestion {
                    is_parent: true,
                    label: "Parent folder".to_string(),
                    complete,
                    existing: false,
                });
            }
        }
        let needle = leaf.to_lowercase();
        let mut dirs = Vec::new();
        if let Ok(rd) = fs::read_dir(&dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with('.') && !needle.starts_with('.') {
                    continue;
                }
                let path = e.path();
                if !path.is_dir() {
                    continue;
                }
                if !needle.is_empty() && !name.to_lowercase().starts_with(&needle) {
                    continue;
                }
                let complete = format!("{}/", path.display().to_string().trim_end_matches('/'));
                dirs.push((name, complete));
            }
        }
        dirs.sort_by_key(|(n, _)| n.to_lowercase());
        for (name, complete) in dirs.into_iter().take(6usize.saturating_sub(out.len())) {
            let existing = fs::canonicalize(&complete)
                .map(|c| {
                    let s = c.display().to_string();
                    projects.iter().any(|p| p == &s)
                })
                .unwrap_or(false);
            out.push(ProjectSuggestion {
                is_parent: false,
                label: name,
                complete,
                existing,
            });
        }
        out
    }

    pub(crate) fn refresh_add_project_suggestions(&mut self) {
        let key = format!("{}\u{1}{}", self.add_project_field, self.default_project);
        if key == self.add_project_suggest_key {
            return;
        }
        self.add_project_suggest_key = key;
        self.add_project_suggestions = Self::compute_project_suggestions(
            &self.add_project_field,
            &self.default_project,
            &self.projects,
        );
        if self
            .add_project_sel
            .map(|i| i >= self.add_project_suggestions.len())
            .unwrap_or(false)
        {
            self.add_project_sel = None;
        }
    }

    pub(crate) fn complete_add_project_path(&mut self, complete: &str) {
        self.add_project_field = complete.to_string();
        self.add_project_error.clear();
        self.add_project_tried_submit = false;
        self.add_project_sel = None;
        self.add_project_focus = true;
        self.add_project_suggest_key.clear();
    }

    pub(crate) fn set_default_project(&mut self, raw: &str) -> Result<String, String> {
        let state = Self::check_project_path(raw, &self.projects, &self.default_project);
        let path = match state {
            ProjectPathState::Existing { path } | ProjectPathState::New { path } => path,
            ProjectPathState::Empty => return Err("Default project cannot be empty".into()),
            ProjectPathState::NotFound { raw } => return Err(format!("Folder not found: {raw}")),
            ProjectPathState::File { raw } => {
                return Err(format!("That's a file, not a folder: {raw}"))
            }
            ProjectPathState::Error { msg } => return Err(msg),
        };
        ensure_project(&mut self.projects, &path);
        self.default_project = path.clone();
        self.workdir_field = path.clone();
        if self.active_draft.is_some() && self.lines.is_empty() {
            if let Some(id) = self.active_draft {
                if let Some(d) = self.pending_drafts.iter_mut().find(|d| d.id == id) {
                    d.project = path.clone();
                    self.mark_drafts_dirty();
                }
            }
            self.cfg.workdir = PathBuf::from(&path);
            self.clear_project_caches();
            self.expanded_projects.insert(path.clone());
        }
        let _ = save_settings(&self.settings_snapshot());
        Ok(project_name(Some(&path)))
    }

    pub(crate) fn finish_added_project(
        &mut self,
        path: &str,
        existed: bool,
        origin: AddProjectOrigin,
    ) {
        if !existed {
            ensure_project(&mut self.projects, path);
        }
        match origin {
            AddProjectOrigin::Settings => {
                let _ = save_settings(&self.settings_snapshot());
                self.add_project_open = false;
                self.add_project_field.clear();
                self.add_project_error.clear();
                self.show_settings = true;
            }
            AddProjectOrigin::ProjectPicker => {
                if let Some(id) = self.active_draft {
                    if let Some(d) = self.pending_drafts.iter_mut().find(|d| d.id == id) {
                        d.project = path.to_string();
                    }
                    self.mark_drafts_dirty();
                    self.cfg.workdir = PathBuf::from(path);
                    self.default_project = path.to_string();
                    self.cfg.session_dir = None;
                    self.lines.clear();
                    self.clear_project_caches();
                    self.expanded_projects.insert(path.to_string());
                    self.scroll_to_project = Some(path.to_string());
                    self.project_picker_open = false;
                    self.want_focus = true;
                }
                self.save_settings_live();
                self.add_project_open = false;
                self.add_project_field.clear();
                self.add_project_error.clear();
            }
            AddProjectOrigin::Sidebar => {
                self.add_project_open = false;
                self.add_project_field.clear();
                self.add_project_error.clear();
                if !existed {
                    self.save_settings_live();
                }
                if !existed {
                    if self.active_draft.is_some() && self.lines.is_empty() {
                        if let Some(id) = self.active_draft {
                            if let Some(d) = self.pending_drafts.iter_mut().find(|d| d.id == id) {
                                d.project = path.to_string();
                            }
                            self.mark_drafts_dirty();
                        }
                        self.cfg.workdir = PathBuf::from(path);
                        self.default_project = path.to_string();
                        self.clear_project_caches();
                        self.expanded_projects.insert(path.to_string());
                        self.scroll_to_project = Some(path.to_string());
                        self.find_text.clear();
                        self.open_file = None;
                        self.want_focus = true;
                        self.save_settings_live();
                    } else {
                        let _ = self.open_new_thread(path);
                    }
                } else {
                    let same_draft = self.active_draft.is_some()
                        && self.lines.is_empty()
                        && self.cfg.workdir == Path::new(path);
                    if same_draft {
                        self.want_focus = true;
                        self.expanded_projects.insert(path.to_string());
                        self.scroll_to_project = Some(path.to_string());
                    } else {
                        let latest = self.sessions.iter().find_map(|(d, _, _)| {
                            if session_cwd(d).as_deref() == Some(path) {
                                Some(d.clone())
                            } else {
                                None
                            }
                        });
                        if let Some(dir) = latest {
                            self.open_session(&dir);
                        } else {
                            let _ = self.open_new_thread(path);
                        }
                        self.expanded_projects.insert(path.to_string());
                        self.scroll_to_project = Some(path.to_string());
                    }
                }
            }
        }
    }

    pub(crate) fn submit_add_project(&mut self) {
        let raw = self.add_project_field.trim().to_string();
        let state = Self::check_project_path(&raw, &self.projects, &self.default_project);
        let (path, existed) = match state {
            ProjectPathState::Existing { path } => (path, true),
            ProjectPathState::New { path } => (path, false),
            ProjectPathState::Empty => {
                self.add_project_tried_submit = true;
                self.add_project_error = "Enter a folder path to add.".to_string();
                self.add_project_focus = true;
                return;
            }
            ProjectPathState::NotFound { raw } => {
                self.add_project_tried_submit = true;
                self.add_project_error = format!("Folder not found: {raw}");
                self.add_project_focus = true;
                return;
            }
            ProjectPathState::File { raw } => {
                self.add_project_tried_submit = true;
                self.add_project_error = format!("That's a file, not a folder: {raw}");
                self.add_project_focus = true;
                return;
            }
            ProjectPathState::Error { msg } => {
                self.add_project_tried_submit = true;
                self.add_project_error = msg;
                self.add_project_focus = true;
                return;
            }
        };
        let origin = self.add_project_origin;
        self.finish_added_project(&path, existed, origin);
    }

    pub(crate) fn remove_project(&mut self, path: &str) {
        if path == self.default_project {
            self.toast("Can't remove the default project", true);
            return;
        }
        if self.cfg.workdir == Path::new(path) {
            self.toast("Can't remove the project you're viewing", true);
            return;
        }
        self.projects.retain(|p| p != path);
        self.project_settings.remove(path);
        if self.settings_project.as_deref() == Some(path) {
            self.select_settings_project(None);
        }
        let prev_len = self.pending_drafts.len();
        self.pending_drafts.retain(|d| d.project != path);
        if self.pending_drafts.len() != prev_len {
            self.mark_drafts_dirty();
        }
        self.expanded_projects.remove(path);
        self.show_all_projects.remove(path);
        self.save_settings_live();
    }

    pub(crate) fn settings_snapshot(&self) -> GuiSettings {
        GuiSettings {
            base_url: self.cfg.base_url.clone(),
            model: self.cfg.model.clone(),
            api_key: self.cfg.api_key.clone(),
            max_turns: self.cfg.max_turns,
            temperature: self.cfg.temperature,
            reasoning_effort: self.cfg.reasoning_effort.clone(),
            max_tokens: self.cfg.max_tokens,
            compact: self.cfg.compact,
            compact_threshold: self.cfg.compact_threshold,
            workdir: self.default_project.clone(),
            projects: self.projects.clone(),
            projects_known: true,
            presets: self.presets.clone(),
            presets_known: true,
            ui_scale: self.ui_scale,
            chat_max_w: self.chat_max_w,
            density_compact: self.density_compact,
            theme_id: self.theme_id.clone(),
            appearance: self.appearance.as_str().to_string(),
            sidebar_open: self.sidebar_open,
            sidebar_w: self.sidebar_w,
            right_panel_open: self.right_panel_open,
            right_panel_w: self.right_panel_w.unwrap_or(0.0),
            oracle_mode: self.cfg.oracle.mode.clone(),
            oracle_model: self.cfg.oracle.model.clone(),
            oracle_agent: self.cfg.oracle.agent.clone(),
            oracle_max_calls: self.cfg.oracle.max_calls.max(1),
            loop_mode: self.cfg.loop_cfg.mode.as_str().to_string(),
            loop_max_passes: self.cfg.loop_cfg.max_passes.clamp(2, 4),
            loop_verify_cmd: self.cfg.loop_cfg.verify_cmd.clone(),
            project_settings: self.project_settings.clone(),
            stashed_prompts: self.stashed_prompts.clone(),
        }
    }

    pub(crate) fn commit_settings_fields(&mut self) {
        let mut changed = false;
        let mut base_changed = false;
        let mut errors: Vec<String> = Vec::new();
        let v = self.base_url_field.trim().to_string();
        if v.is_empty() {
            if self.base_url_field != self.cfg.base_url {
                errors.push("Base URL cannot be empty".into());
                self.base_url_field = self.cfg.base_url.clone();
            }
        } else if parse_base_url(&v).is_err() {
            errors.push("Base URL must be a valid http:// or https:// URL".into());
            self.base_url_field = self.cfg.base_url.clone();
        } else if v != self.cfg.base_url {
            self.cfg.base_url = v;
            changed = true;
            base_changed = true;
        }
        let v = self.model_field.trim().to_string();
        if v.is_empty() {
            if self.model_field != self.cfg.model {
                errors.push("Model cannot be empty".into());
                self.model_field = self.cfg.model.clone();
            }
        } else if v != self.cfg.model {
            self.cfg.model = v;
            changed = true;
        }
        let v = self.api_key_field.trim().to_string();
        if v != self.cfg.api_key {
            self.cfg.api_key = v;
            changed = true;
            base_changed = true;
        }
        let v = self.reasoning_effort_field.trim().to_string();
        if v != self.cfg.reasoning_effort {
            self.cfg.reasoning_effort = v;
            changed = true;
        }
        let raw = self.max_tokens_field.trim().to_string();
        match raw.parse::<usize>() {
            Ok(n) if n > 0 => {
                if n != self.cfg.max_tokens {
                    self.cfg.max_tokens = n;
                    changed = true;
                }
                self.max_tokens_field = n.to_string();
            }
            _ => {
                if raw != self.cfg.max_tokens.to_string() {
                    errors.push("Max tokens must be a positive integer".into());
                    self.max_tokens_field = self.cfg.max_tokens.to_string();
                }
            }
        }
        let raw = self.max_turns_field.trim().to_string();
        match raw.parse::<usize>() {
            Ok(n) if n > 0 => {
                if n != self.cfg.max_turns {
                    self.cfg.max_turns = n;
                    changed = true;
                }
                self.max_turns_field = n.to_string();
            }
            _ => {
                if raw != self.cfg.max_turns.to_string() {
                    errors.push("Max turns must be a positive integer".into());
                    self.max_turns_field = self.cfg.max_turns.to_string();
                }
            }
        }
        let raw = self.temperature_field.trim().to_string();
        match raw.parse::<f64>() {
            Ok(n) if n.is_finite() && (0.0..=2.0).contains(&n) => {
                if n != self.cfg.temperature {
                    self.cfg.temperature = n;
                    changed = true;
                }
                self.temperature_field = format!("{n}");
            }
            _ => {
                if raw != format!("{}", self.cfg.temperature) {
                    errors.push("Temperature must be a number between 0 and 2".into());
                    self.temperature_field = format!("{}", self.cfg.temperature);
                }
            }
        }
        let raw = self.compact_threshold_field.trim().to_string();
        match raw.parse::<usize>() {
            Ok(n) => {
                if n != self.cfg.compact_threshold {
                    self.cfg.compact_threshold = n;
                    changed = true;
                }
                self.compact_threshold_field = n.to_string();
            }
            _ => {
                if raw != self.cfg.compact_threshold.to_string() {
                    errors.push("Compact threshold must be 0 or a positive integer".into());
                    self.compact_threshold_field = self.cfg.compact_threshold.to_string();
                }
            }
        }
        let v = self.oracle_model_field.trim().to_string();
        if v != self.cfg.oracle.model {
            self.cfg.oracle.model = v;
            changed = true;
        }
        let v = self.oracle_agent_field.trim().to_string();
        if v != self.cfg.oracle.agent {
            self.cfg.oracle.agent = v;
            changed = true;
        }
        let raw = self.oracle_max_calls_field.trim().to_string();
        match raw.parse::<usize>() {
            Ok(n) if (1..=20).contains(&n) => {
                if n != self.cfg.oracle.max_calls {
                    self.cfg.oracle.max_calls = n;
                    changed = true;
                }
                self.oracle_max_calls_field = n.to_string();
            }
            _ => {
                if raw != self.cfg.oracle.max_calls.to_string() {
                    errors.push("Oracle max calls must be between 1 and 20".into());
                    self.oracle_max_calls_field = self.cfg.oracle.max_calls.to_string();
                }
            }
        }
        let raw = self.workdir_field.trim().to_string();
        let current = self.default_project.clone();
        let expanded = expand_tilde(&raw);
        let points_here = !raw.is_empty()
            && fs::canonicalize(Path::new(&expanded))
                .map(|c| c.display().to_string() == current)
                .unwrap_or(false);
        let mut workdir_saved = false;
        if raw.is_empty() {
            if self.workdir_field != current {
                self.workdir_field = current;
                errors.push("Default project cannot be empty".into());
            }
        } else if !points_here {
            match self.set_default_project(&raw) {
                Ok(_) => workdir_saved = true,
                Err(e) => {
                    self.workdir_field = current;
                    errors.push(format!("Cannot set default project: {e}"));
                }
            }
        } else if raw != current {
            self.workdir_field = current;
        }
        if changed && !self.demo_mode {
            match save_settings(&self.settings_snapshot()) {
                Ok(()) => {
                    if errors.is_empty() {
                        self.toast("Saved", false);
                    }
                }
                Err(e) => self.toast(&format!("Could not save settings: {e}"), true),
            }
            if base_changed {
                self.start_probe(&self.cfg.base_url.clone(), false, "");
            }
        } else if workdir_saved && errors.is_empty() {
            self.toast("Saved", false);
        }
        for err in errors {
            self.toast(&err, true);
        }
    }

    pub(crate) fn apply_preset_entry(&mut self, p: &PresetEntry) {
        self.cfg.base_url = p.base_url.clone();
        self.cfg.model = p.model.clone();
        self.base_url_field = self.cfg.base_url.clone();
        self.model_field = self.cfg.model.clone();
        if let Err(e) = save_settings(&self.settings_snapshot()) {
            self.toast(&format!("Could not save settings: {e}"), true);
        }
        self.start_probe(
            &self.cfg.base_url.clone(),
            true,
            &format!("Preset {}", p.label),
        );
    }

    pub(crate) fn start_probe(&mut self, base_url: &str, map_model: bool, label: &str) {
        self.probe_pending = true;
        let base = base_url.trim().to_string();
        let previous = self.cfg.model.clone();
        let mut cfg = self.cfg.clone();
        cfg.base_url = base.clone();
        let api_key = if cfg.api_key.is_empty() {
            None
        } else {
            Some(cfg.api_key.clone())
        };
        let tx = self.probe_tx.clone();
        let label = label.to_string();
        thread::spawn(move || {
            let health = agent::fetch_health_timeout(
                &base,
                Duration::from_millis(1200),
                api_key.as_deref(),
            );
            let result = agent::fetch_models_with_key(&base, api_key.as_deref()).map(|models| {
                let m = models
                    .iter()
                    .find(|x| x.loaded)
                    .or_else(|| models.first())
                    .cloned();
                let ctx = match &m {
                    Some(info) if info.context_length > 0 => info.context_length,
                    _ => match parse_base_url(&base) {
                        Ok(mut c) => {
                            if let Some(k) = api_key.as_deref() {
                                c = c.with_api_key(Some(k.to_string()));
                            }
                            agent::resolve_window(&c, &cfg)
                        }
                        Err(_) => 0,
                    },
                };
                (models, ctx)
            });
            let _ = tx.send(ProbeDone {
                base,
                map_model,
                previous,
                label,
                health,
                result,
            });
        });
    }

    pub(crate) fn trigger_basalt_action(&mut self, action: &'static str) {
        if self.basalt_action_pending {
            return;
        }
        self.basalt_action_pending = true;
        if matches!(action, "start" | "load" | "wake") {
            self.next_auto_probe = Instant::now() + Duration::from_millis(800);
        }
        let base = self.cfg.base_url.clone();
        let api_key = (!self.cfg.api_key.is_empty()).then(|| self.cfg.api_key.clone());
        let tx = self.basalt_action_tx.clone();
        let ctx_opt = self.egui_ctx.clone();
        thread::spawn(move || {
            let res = match action {
                "start" => agent::start_local_basalt().map(|pid| format!("Starting Basalt (PID {pid})…")),
                "stop" => agent::stop_local_basalt().map(|n| {
                    if n > 0 {
                        "Basalt stopping…".to_string()
                    } else {
                        "Basalt was not running".to_string()
                    }
                }),
                other => agent::basalt_control(&base, other, api_key.as_deref())
                    .map(|st| format!("Basalt: {st}")),
            };
            let _ = tx.send(res);
            if let Some(c) = ctx_opt {
                c.request_repaint();
            }
        });
    }

    pub(crate) fn open_patch_view(&mut self, title: &str, diff_text: String) {
        self.close_all_popups();
        let lines = diff_text.lines().count();
        let bytes = diff_text.len();
        self.open_file = Some(FileView {
            path: PathBuf::from(title),
            rel: title.to_string(),
            text: diff_text.clone(),
            lines,
            bytes,
            truncated: false,
            error: None,
            wrap: false,
            is_diff: true,
            diff_text: Some(diff_text),
            sel_start: None,
            sel_end: None,
            wrapped_cache: None,
            search_open: false,
            search_query: String::new(),
            search_focus: false,
            search_idx: 0,
            search_scroll_to: false,
        });
        self.show_settings = false;
    }

    pub(crate) fn cached_custom_commands(&mut self) -> Vec<agent::CustomCommand> {
        let wd = self.cfg.workdir.clone();
        let stale = match &self.custom_commands_cache {
            Some((cached_wd, at, _)) => {
                cached_wd != &wd || at.elapsed() >= Duration::from_secs(2)
            }
            None => true,
        };
        if stale {
            let cmds = agent::load_custom_commands(&wd);
            self.custom_commands_cache = Some((wd, Instant::now(), cmds));
        }
        self.custom_commands_cache
            .as_ref()
            .map(|(_, _, c)| c.clone())
            .unwrap_or_default()
    }

    pub(crate) fn open_commit_modal(&mut self) {
        self.commit_selected = self
            .git_status
            .as_ref()
            .filter(|g| g.workdir == self.cfg.workdir)
            .map(|g| g.changed.iter().map(|cf| cf.rel.clone()).collect())
            .unwrap_or_default();
        self.commit_modal_open = true;
        self.commit_focus = true;
    }

    pub(crate) fn draft_commit_message(&mut self) {
        if self.commit_draft_pending {
            return;
        }
        let wd = self.cfg.workdir.clone();
        let files: Vec<String> = self.commit_selected.iter().cloned().collect();
        if files.is_empty() {
            return;
        }
        let base_url = self.cfg.base_url.clone();
        let model = self.cfg.model.clone();
        let api_key = (!self.cfg.api_key.trim().is_empty()).then(|| self.cfg.api_key.trim().to_string());
        let tx = self.commit_draft_tx.clone();
        self.commit_draft_pending = true;
        thread::spawn(move || {
            let res = (|| -> Result<String, String> {
                let mut cmd = std::process::Command::new("git");
                cmd.arg("-C").arg(&wd).args(["diff", "HEAD", "--"]);
                for f in &files {
                    cmd.arg(f);
                }
                let out = cmd
                    .stdin(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .output()
                    .map_err(|e| format!("git diff failed: {e}"))?;
                let mut diff = String::from_utf8_lossy(&out.stdout).to_string();
                if diff.trim().is_empty() {
                    diff = format!("Changed files: {}", files.join(", "));
                } else if diff.chars().count() > 8000 {
                    diff = diff.chars().take(8000).collect();
                }
                let client = folk::http::parse_base_url(&base_url)?.with_api_key(api_key);
                let body = folk::json::Value::obj(vec![
                    ("model".into(), folk::json::Value::str(model)),
                    ("temperature".into(), folk::json::Value::num(0.2)),
                    ("max_tokens".into(), folk::json::Value::num(128.0)),
                    ("reasoning_effort".into(), folk::json::Value::str("low")),
                    (
                        "messages".into(),
                        folk::json::Value::arr(vec![
                            folk::json::Value::obj(vec![
                                ("role".into(), folk::json::Value::str("system")),
                                (
                                    "content".into(),
                                    folk::json::Value::str(
                                        "Write one concise imperative git commit subject line (max 72 chars). Output only the subject line.",
                                    ),
                                ),
                            ]),
                            folk::json::Value::obj(vec![
                                ("role".into(), folk::json::Value::str("user")),
                                ("content".into(), folk::json::Value::str(diff)),
                            ]),
                        ]),
                    ),
                ]);
                let (status, bytes) =
                    client.post_timeout("/chat/completions", &body, Duration::from_secs(30))?;
                if status != 200 {
                    return Err(format!("HTTP {status}"));
                }
                let text = String::from_utf8_lossy(&bytes);
                let v = folk::json::parse(&text)?;
                let raw = v
                    .get("choices")
                    .and_then(|c| c.as_arr())
                    .and_then(|a| a.first())
                    .and_then(|c| c.get("message"))
                    .and_then(|m| m.get_str("content"))
                    .unwrap_or("")
                    .trim();
                let cleaned = raw
                    .lines()
                    .find(|l| !l.trim().is_empty() && !l.trim().starts_with("```"))
                    .unwrap_or("")
                    .trim()
                    .trim_matches('"')
                    .trim_matches('`')
                    .to_string();
                if cleaned.is_empty() {
                    Err("Model returned an empty commit message".to_string())
                } else {
                    Ok(cleaned)
                }
            })();
            let _ = tx.send(res);
        });
    }

    pub(crate) fn execute_git_commit(&mut self) {
        let msg = self.commit_message.trim().to_string();
        if msg.is_empty() {
            self.toast("Enter a commit message", true);
            return;
        }
        let files: Vec<String> = self.commit_selected.iter().cloned().collect();
        if files.is_empty() {
            self.toast("Select at least one file to commit", true);
            return;
        }
        let mut add = std::process::Command::new("git");
        add.arg("-C").arg(&self.cfg.workdir).args(["add", "-A", "--"]);
        for f in &files {
            add.arg(f);
        }
        let add_ok = add
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !add_ok {
            self.toast("git add failed", true);
            return;
        }
        let mut commit = std::process::Command::new("git");
        commit.arg("-C").arg(&self.cfg.workdir);
        if self.commit_unsigned {
            commit.args(["-c", "commit.gpgsign=false", "commit", "--no-gpg-sign"]);
        } else {
            commit.arg("commit");
        }
        commit.args(["--only", "-m", &msg, "--"]);
        for f in &files {
            commit.arg(f);
        }
        match commit.stdin(std::process::Stdio::null()).output() {
            Ok(out) if out.status.success() => {
                let hash = std::process::Command::new("git")
                    .arg("-C")
                    .arg(&self.cfg.workdir)
                    .args(["rev-parse", "--short", "HEAD"])
                    .stdin(std::process::Stdio::null())
                    .output()
                    .ok()
                    .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                    .unwrap_or_default();
                self.commit_modal_open = false;
                self.commit_message.clear();
                self.commit_selected.clear();
                self.session_artifacts_cache = None;
                self.request_git_refresh(true);
                let note = if hash.is_empty() {
                    "Committed changes".to_string()
                } else {
                    format!("Committed {hash}")
                };
                self.toast(&note, false);
            }
            Ok(out) => {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                self.toast(
                    &format!("Commit failed: {}", truncate(&collapse_ws(&err), 120)),
                    true,
                );
            }
            Err(e) => self.toast(&format!("Commit failed: {e}"), true),
        }
    }

    pub(crate) fn revert_changed_file(&mut self, rel: &str, status: &str) {
        let rel_trim = rel.trim();
        let p = Path::new(rel_trim);
        if rel_trim.is_empty() || p.is_absolute() || rel_trim.contains("..") {
            self.toast("Refusing to revert invalid path", true);
            return;
        }
        let mut snap_note = "";
        if let Some(sd) = self.cfg.session_dir.clone() {
            if snapshots::checkpoint(&self.cfg.workdir, &sd, &format!("before revert {rel_trim}")).is_ok() {
                snap_note = " (checkpoint saved)";
            }
        }
        let ok = if status == "?" {
            let root = fs::canonicalize(&self.cfg.workdir).unwrap_or_else(|_| self.cfg.workdir.clone());
            let target = root.join(p);
            match fs::canonicalize(&target) {
                Ok(c) if c.starts_with(&root) && c.is_file() => fs::remove_file(c).is_ok(),
                Ok(c) if c.starts_with(&root) && c.is_dir() => fs::remove_dir_all(c).is_ok(),
                _ => false,
            }
        } else {
            let _ = std::process::Command::new("git")
                .arg("-C")
                .arg(&self.cfg.workdir)
                .args(["reset", "HEAD", "--", rel_trim])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
            let checkout = std::process::Command::new("git")
                .arg("-C")
                .arg(&self.cfg.workdir)
                .args(["checkout", "HEAD", "--", rel_trim])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if checkout {
                true
            } else if status == "A" {
                let target = self.cfg.workdir.join(p);
                !target.exists() || fs::remove_file(target).is_ok()
            } else {
                false
            }
        };
        if ok {
            if self.open_file.as_ref().map(|fv| fv.rel == rel_trim).unwrap_or(false) {
                self.open_file = None;
            }
            self.request_git_refresh(true);
            self.toast(&format!("Reverted {rel_trim}{snap_note}"), false);
        } else {
            self.toast(&format!("Failed to revert {rel_trim}"), true);
        }
    }

    pub(crate) fn apply_probe(&mut self, d: ProbeDone) {
        self.probe_pending = false;
        self.probed_once = true;
        let now = Instant::now();
        let prefix = if d.label.is_empty() {
            String::new()
        } else {
            format!("{} — ", d.label)
        };
        let is_loading_or_starting = d
            .health
            .as_ref()
            .map(|h| h.loading || h.starting)
            .unwrap_or(false);
        self.server_health = d.health.clone();
        if is_loading_or_starting {
            if let Some(h) = &d.health {
                if let Some(ref m) = h.model {
                    self.server_model = m.clone();
                }
            }
            self.server_ok = false;
            self.next_auto_probe = now + Duration::from_millis(1500);
            return;
        }
        match d.result {
            Ok((models, ctx)) => {
                self.server_ok = true;
                self.next_auto_probe = now + PROBE_REFRESH_ONLINE;
                self.probed_models = models.clone();
                let Some(m) = models
                    .iter()
                    .find(|x| x.loaded)
                    .or_else(|| models.first())
                    .cloned()
                else {
                    if !d.label.is_empty() {
                        self.toast(&format!("{prefix}Server at {} lists no models", d.base), true);
                    }
                    return;
                };
                let mapped = d.map_model && !m.id.is_empty() && d.previous != m.id;
                if d.map_model && !m.id.is_empty() {
                    self.cfg.model = m.id.clone();
                    self.model_field = m.id.clone();
                }
                self.server_model = m.id.clone();
                self.probed_efforts = m.reasoning_efforts.clone();
                if let Some(h) = self.server_health.as_mut() {
                    if m.asleep {
                        h.asleep = true;
                    }
                    if h.is_basalt && m.loaded {
                        h.loaded = true;
                    }
                }
                if ctx > 0 {
                    self.ctx_window = ctx;
                }
                let efforts = if m.reasoning_efforts.is_empty() {
                    String::new()
                } else {
                    format!(
                        " · effort: {} (default {})",
                        m.reasoning_efforts.join("/"),
                        m.default_effort.as_deref().unwrap_or("?")
                    )
                };
                let core = if mapped {
                    format!(
                        "Mapped {} → {} · {} tok{efforts}",
                        d.previous,
                        m.id,
                        fmt_k(self.ctx_window)
                    )
                } else {
                    format!("{} · {} tok{efforts}", m.id, fmt_k(self.ctx_window))
                };
                if !d.label.is_empty() {
                    self.toast(&format!("{prefix}{core}"), false);
                }
                if d.map_model {
                    let _ = save_settings(&self.settings_snapshot());
                }
            }
            Err(e) => {
                self.server_ok = false;
                self.next_auto_probe = now + PROBE_RETRY_OFFLINE;
                self.server_model = self.cfg.model.clone();
                if !d.label.is_empty() {
                    self.toast(
                        &format!("{prefix}Server unreachable at {} — {e}", d.base),
                        true,
                    );
                }
            }
        }
    }

    fn migrate_pending_attachments(&mut self, sd: &Path) {
        let pending_root = std::env::temp_dir().join(format!("folk-pending-{}", std::process::id()));
        if self.pending_attachments.is_empty() {
            return;
        }
        let dest_dir = sd.join("attachments");
        for att in &mut self.pending_attachments {
            if !att.saved_path.starts_with(&pending_root) {
                continue;
            }
            let Some(fname) = att.saved_path.file_name().map(|s| s.to_os_string()) else {
                continue;
            };
            if fs::create_dir_all(&dest_dir).is_err() {
                continue;
            }
            let dest = dest_dir.join(fname);
            if fs::copy(&att.saved_path, &dest).is_ok() {
                let _ = fs::remove_file(&att.saved_path);
                att.saved_path = dest;
            }
        }
    }

    pub(crate) fn open_attach_picker(&mut self) {
        let picker = if agent::command_exists("zenity") {
            "zenity"
        } else if agent::command_exists("kdialog") {
            "kdialog"
        } else if agent::command_exists("yad") {
            "yad"
        } else {
            self.toast(
                "Install zenity, kdialog, or yad to pick files (or drag & drop / Ctrl+V)",
                true,
            );
            return;
        };
        let tx = self.attach_tx.clone();
        let cwd = self.cfg.workdir.clone();
        let ctx_opt = self.egui_ctx.clone();
        thread::spawn(move || {
            let mut cmd = std::process::Command::new(picker);
            match picker {
                "kdialog" => {
                    cmd.args(["--getopenfilename"])
                        .arg(&cwd)
                        .args(["--multiple", "--separate-output"]);
                }
                "yad" => {
                    cmd.args([
                        "--file",
                        "--multiple",
                        "--separator=\n",
                        "--title=Attach files or images",
                    ])
                    .current_dir(&cwd);
                }
                _ => {
                    cmd.args([
                        "--file-selection",
                        "--multiple",
                        "--separator=\n",
                        "--title=Attach files or images",
                    ])
                    .current_dir(&cwd);
                }
            }
            let out = cmd
                .stdin(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .output();
            if let Ok(o) = out {
                if o.status.success() {
                    let paths: Vec<PathBuf> = String::from_utf8_lossy(&o.stdout)
                        .lines()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(PathBuf::from)
                        .collect();
                    if !paths.is_empty() {
                        let _ = tx.send(paths);
                        if let Some(c) = ctx_opt {
                            c.request_repaint();
                        }
                    }
                }
            }
        });
    }

    pub(crate) fn attach_path(&mut self, path: &Path) {
        let target_dir = self
            .cfg
            .session_dir
            .clone()
            .unwrap_or_else(|| std::env::temp_dir().join(format!("folk-pending-{}", std::process::id())));
        let path_owned = path.to_path_buf();
        let tx = self.attach_ready_tx.clone();
        let ctx_opt = self.egui_ctx.clone();
        thread::spawn(move || {
            let res = agent::prepare_file_attachment(&target_dir, &path_owned);
            let _ = tx.send(res);
            if let Some(c) = ctx_opt {
                c.request_repaint();
            }
        });
    }

    fn run_clip_cmd_timeout(bin: &str, args: &[&str], timeout: Duration) -> Option<Vec<u8>> {
        use std::io::Read;
        #[cfg(unix)]
        use std::os::unix::process::CommandExt;
        #[cfg(unix)]
        extern "C" {
            fn kill(pid: i32, sig: i32) -> i32;
        }
        let mut cmd = std::process::Command::new(bin);
        cmd.args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());
        #[cfg(unix)]
        cmd.process_group(0);
        let mut child = cmd.spawn().ok()?;
        let buf = Arc::new(Mutex::new(Vec::new()));
        let b = buf.clone();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        if let Some(mut out) = child.stdout.take() {
            thread::spawn(move || {
                let mut chunk = [0u8; 8192];
                loop {
                    match out.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if let Ok(mut g) = b.lock() {
                                g.extend_from_slice(&chunk[..n]);
                            }
                        }
                    }
                }
                let _ = done_tx.send(());
            });
        }
        let start = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(st)) => break st,
                Ok(None) => {
                    if start.elapsed() >= timeout {
                        #[cfg(unix)]
                        unsafe {
                            kill(-(child.id() as i32), 9);
                        }
                        let _ = child.kill();
                        let _ = child.wait();
                        return None;
                    }
                    thread::sleep(Duration::from_millis(20));
                }
                Err(_) => return None,
            }
        };
        let _ = done_rx.recv_timeout(Duration::from_millis(500));
        if !status.success() {
            return None;
        }
        buf.lock().ok().map(|g| g.clone()).filter(|v| !v.is_empty())
    }

    pub(crate) fn paste_clipboard_image(&mut self) {
        let target_dir = self
            .cfg
            .session_dir
            .clone()
            .unwrap_or_else(|| std::env::temp_dir().join(format!("folk-pending-{}", std::process::id())));
        let next_idx = self.pending_attachments.len() + 1;
        let tx = self.attach_ready_tx.clone();
        let ctx_opt = self.egui_ctx.clone();
        thread::spawn(move || {
            const MIMES: [(&str, &str); 3] = [
                ("image/png", "png"),
                ("image/jpeg", "jpg"),
                ("image/webp", "webp"),
            ];
            let timeout = Duration::from_secs(3);
            let mut read_img: Option<(&'static str, Vec<u8>)> = None;
            if let Some(t_bytes) = Self::run_clip_cmd_timeout("wl-paste", &["--list-types"], timeout) {
                let mime_list = String::from_utf8_lossy(&t_bytes);
                if let Some((mime, ext)) = MIMES
                    .iter()
                    .copied()
                    .find(|(m, _)| mime_list.lines().any(|l| l.trim() == *m))
                {
                    if let Some(data) =
                        Self::run_clip_cmd_timeout("wl-paste", &["--no-newline", "--type", mime], timeout)
                    {
                        read_img = Some((ext, data));
                    }
                }
            }
            if read_img.is_none() {
                if let Some(t_bytes) = Self::run_clip_cmd_timeout(
                    "xclip",
                    &["-selection", "clipboard", "-t", "TARGETS", "-o"],
                    timeout,
                ) {
                    let mime_list = String::from_utf8_lossy(&t_bytes);
                    if let Some((mime, ext)) = MIMES
                        .iter()
                        .copied()
                        .find(|(m, _)| mime_list.lines().any(|l| l.trim() == *m))
                    {
                        if let Some(data) = Self::run_clip_cmd_timeout(
                            "xclip",
                            &["-selection", "clipboard", "-t", mime, "-o"],
                            timeout,
                        ) {
                            read_img = Some((ext, data));
                        }
                    }
                }
            }
            let Some((ext, bytes)) = read_img else { return };
            let name = format!("clipboard-{next_idx}.{ext}");
            let res = agent::save_image_bytes(&target_dir, &name, &bytes);
            let _ = tx.send(res);
            if let Some(c) = ctx_opt {
                c.request_repaint();
            }
        });
    }

    pub(crate) fn cached(&mut self, key: String, read: impl FnOnce() -> String) -> String {
        let ttl = Duration::from_millis(2000);
        if let Some((t, v)) = self.io_cache.get(&key) {
            if t.elapsed() < ttl {
                return v.clone();
            }
        }
        let v = read();
        self.io_cache.insert(key, (Instant::now(), v.clone()));
        v
    }
}

impl eframe::App for FolkApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        set_active_theme(self.active_theme);
        if self.egui_ctx.is_none() {
            self.egui_ctx = Some(ui.ctx().clone());
        }
        let esc_pressed = ui.input(|i| i.key_pressed(egui::Key::Escape));
        if esc_pressed {
            let mut handled = true;
            let composer_popup_active = {
                let dismissed = self.composer_popup_dismissed_for.as_deref() == Some(self.input.as_str());
                let slash_open = self.input.starts_with('/')
                    && !self.input.contains('\n')
                    && !self.input.contains(' ');
                let mention_open = chat::active_mention_prefix(&self.input).is_some();
                !dismissed && (slash_open || mention_open)
            };
            if self.loop_menu_open
                || self.model_menu_open
                || self.project_picker_open
                || self.stash_popup_open
            {
                self.close_all_popups();
            } else if self.add_project_open {
                self.add_project_open = false;
            } else if self.rename_target.is_some() {
                self.rename_target = None;
            } else if self.confirm_delete.is_some() {
                self.confirm_delete = None;
            } else if self.confirm_undo.is_some() {
                self.confirm_undo = None;
            } else if self.confirm_revert.is_some() {
                self.confirm_revert = None;
            } else if self.commit_modal_open {
                self.commit_modal_open = false;
            } else if self.lightbox_image.is_some() {
                self.lightbox_image = None;
            } else if self.new_widget {
                self.new_widget = false;
                self.nw_edit_id = None;
                self.nw_test_output = None;
                self.nw_test_pending = false;
            } else if self.palette_open {
                self.palette_open = false;
                self.want_focus = true;
            } else if self.show_settings {
                if self.oracle_model_picker_open {
                    self.oracle_model_picker_open = false;
                    self.oracle_model_filter.clear();
                } else if !self.settings_search.is_empty() {
                    self.settings_search.clear();
                } else if self.settings_tab == 1 && self.settings_project.is_some() {
                    self.select_settings_project(None);
                } else {
                    self.close_settings();
                }
            } else if self
                .open_file
                .as_ref()
                .map(|fv| fv.search_open)
                .unwrap_or(false)
            {
                if let Some(fv) = self.open_file.as_mut() {
                    fv.search_open = false;
                    fv.search_query.clear();
                }
            } else if self.thread_find_open {
                self.thread_find_open = false;
                self.thread_find_query.clear();
            } else if !self.find_text.is_empty() {
                self.find_text.clear();
            } else if !self.files_filter.is_empty() {
                self.files_filter.clear();
            } else if composer_popup_active {
                self.composer_popup_dismissed_for = Some(self.input.clone());
            } else if ui.ctx().text_edit_focused() {
                if let Some(fid) = ui.ctx().memory(|m| m.focused()) {
                    ui.ctx().memory_mut(|m| m.surrender_focus(fid));
                }
            } else if self.open_file.is_some() {
                self.open_file = None;
            } else if self.active_is_running() {
                self.stop_active_run();
            } else {
                handled = false;
            }
            if handled {
                ui.ctx()
                    .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            }
        }
        let modal_open = self.show_settings
            || self.add_project_open
            || self.new_widget
            || self.rename_target.is_some()
            || self.confirm_delete.is_some()
            || self.confirm_undo.is_some()
            || self.confirm_revert.is_some()
            || self.commit_modal_open
            || self.lightbox_image.is_some();
        let any_modal = modal_open || self.palette_open;
        if !modal_open
            && ui
                .ctx()
                .input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::K))
        {
            self.close_all_popups();
            self.palette_open = !self.palette_open;
            self.palette_query.clear();
            self.palette_sel = 0;
            if self.palette_open {
                self.palette_focus = true;
            } else {
                self.want_focus = true;
            }
        }
        if !modal_open
            && !self.palette_open
            && ui
                .ctx()
                .input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Comma))
        {
            self.open_settings();
        }
        if ui
            .ctx()
            .input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F))
        {
            if self.show_settings && !self.add_project_open {
                self.settings_focus_search = true;
            } else if !any_modal {
                if let Some(fv) = self.open_file.as_mut() {
                    fv.search_open = true;
                    fv.search_focus = true;
                } else if !self.lines.is_empty() {
                    self.thread_find_open = true;
                    self.thread_find_focus = true;
                }
            }
        }
        if !any_modal {
            let mut next_scale: Option<f32> = None;
            if ui
                .ctx()
                .input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Equals))
                || ui
                    .ctx()
                    .input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Plus))
            {
                next_scale = Some((self.ui_scale + 0.05).clamp(0.85, 1.5));
            } else if ui
                .ctx()
                .input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Minus))
            {
                next_scale = Some((self.ui_scale - 0.05).clamp(0.85, 1.5));
            } else if ui
                .ctx()
                .input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Num0))
            {
                next_scale = Some(1.0);
            }
            if let Some(sc) = next_scale {
                self.ui_scale = (sc * 20.0).round() / 20.0;
                ui.ctx().set_zoom_factor(self.ui_scale);
                self.save_settings_live();
            }
        }
        if !any_modal
            && ui
                .ctx()
                .input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::N))
        {
            if self.projects.is_empty() {
                self.open_add_project(AddProjectOrigin::Sidebar);
            } else {
                let p = fs::canonicalize(&self.cfg.workdir)
                    .unwrap_or_else(|_| self.cfg.workdir.clone())
                    .display()
                    .to_string();
                let _ = self.open_new_thread(&p);
            }
        }
        let vw = ui.ctx().viewport_rect().width();
        if !any_modal
            && ui.ctx().input_mut(|i| {
                i.consume_key(
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                    egui::Key::B,
                )
            })
        {
            self.toggle_workspace_panel(vw);
        } else if !any_modal
            && ui
                .ctx()
                .input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::B))
        {
            self.sidebar_open = !self.sidebar_open;
            self.side_dirty = true;
        }

        while let Ok(d) = self.probe_rx.try_recv() {
            self.apply_probe(d);
        }
        while let Ok(res) = self.basalt_action_rx.try_recv() {
            self.basalt_action_pending = false;
            match res {
                Ok(msg) => {
                    self.toast(&msg, false);
                    let base = self.cfg.base_url.clone();
                    self.start_probe(&base, false, "");
                }
                Err(e) => self.toast(&format!("Basalt: {e}"), true),
            }
            ui.ctx().request_repaint();
        }
        while let Ok(res) = self.commit_draft_rx.try_recv() {
            self.commit_draft_pending = false;
            match res {
                Ok(msg) => self.commit_message = msg,
                Err(e) => self.toast(&format!("Draft failed: {e}"), true),
            }
            ui.ctx().request_repaint();
        }
        while let Ok(res) = self.oracle_probe_rx.try_recv() {
            self.apply_oracle_probe(res);
            ui.ctx().request_repaint();
        }
        while let Ok((id, ok, out)) = self.list_rx.try_recv() {
            self.list_pending.remove(&id);
            self.list_cache.insert(id, (Instant::now(), ok, out));
            ui.ctx().request_repaint();
        }
        while let Ok(res) = self.nw_test_rx.try_recv() {
            self.nw_test_pending = false;
            self.nw_test_output = Some(res);
            ui.ctx().request_repaint();
        }
        while let Ok(snap) = self.git_rx.try_recv() {
            self.git_pending = false;
            self.git_status = Some(snap);
            self.next_git_refresh = Instant::now() + Duration::from_secs(4);
            ui.ctx().request_repaint();
        }
        while let Ok(paths) = self.attach_rx.try_recv() {
            for p in paths {
                self.attach_path(&p);
            }
            ui.ctx().request_repaint();
        }
        while let Ok(res) = self.attach_ready_rx.try_recv() {
            match res {
                Ok(att) => {
                    let label = if att.name.starts_with("clipboard-") {
                        format!("Pasted {} ({})", att.name, att.meta_label())
                    } else {
                        format!("Attached {} ({})", att.name, att.meta_label())
                    };
                    if !self
                        .pending_attachments
                        .iter()
                        .any(|a| a.saved_path == att.saved_path)
                    {
                        self.pending_attachments.push(att);
                    }
                    self.toast(&label, false);
                }
                Err(e) => self.toast(&e, true),
            }
            ui.ctx().request_repaint();
        }
        let dropped: Vec<PathBuf> = ui.ctx().input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        for p in dropped {
            self.attach_path(&p);
        }
        let focused = ui.ctx().input(|i| i.viewport().focused.unwrap_or(true));
        if focused && !self.was_focused {
            self.next_git_refresh = Instant::now();
            self.next_auto_probe = Instant::now();
        }
        self.was_focused = focused;
        let poll_bg = focused || !self.runs.is_empty();
        if poll_bg {
            self.request_git_refresh(false);
            if !self.probe_pending && Instant::now() >= self.next_auto_probe {
                let base = self.cfg.base_url.clone();
                self.start_probe(&base, false, "");
            }
        }
        if self.probe_pending || self.oracle_probe_pending {
            ui.ctx().request_repaint_after(Duration::from_millis(120));
        } else if poll_bg {
            if let Some(wait) = self.next_auto_probe.checked_duration_since(Instant::now()) {
                if !wait.is_zero() {
                    ui.ctx().request_repaint_after(wait);
                }
            }
        }
        if self.last_widgets_poll.elapsed() >= Duration::from_millis(1500) {
            self.last_widgets_poll = Instant::now();
            let mt = mtime_of(&agent::widgets_path());
            if mt != self.widgets_mtime {
                self.widgets_mtime = mt;
                self.custom = agent::load_custom_widgets();
            }
        }
        // Update dynamic OS window title only when changed.
        let proj_name = self
            .cfg
            .workdir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "folk".to_string());
        let thr_name = match self.cfg.session_dir.clone() {
            Some(sd) => {
                let t = self.cached(format!("title:{sd:?}"), || {
                    session_title(&sd).unwrap_or_default()
                });
                if t.is_empty() {
                    "New thread".to_string()
                } else {
                    t
                }
            }
            None => "New thread".to_string(),
        };
        let run_prefix = if self.active_is_running() { "● " } else { "" };
        let desired_title = if proj_name.eq_ignore_ascii_case("folk") {
            format!("{run_prefix}{thr_name} — folk")
        } else {
            format!("{run_prefix}{thr_name} · {proj_name} — folk")
        };
        if desired_title != self.last_window_title {
            self.last_window_title = desired_title.clone();
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Title(desired_title));
        }
        if let Some(task) = self.demo_task.take() {
            self.run_task(task);
        }
        if !self.active_is_running() && !self.script.is_empty() {
            let now = Instant::now();
            match self.next_run_at {
                None => self.next_run_at = Some(now + Duration::from_millis(2500)),
                Some(at) if now >= at => {
                    self.next_run_at = None;
                    let task = self.script.remove(0);
                    self.run_task(task);
                }
                _ => {}
            }
        }
        if !self.fonts_ready {
            ensure_fonts(ui.ctx());
            self.fonts_ready = true;
        }
        let had_events = self.drain_events();
        if had_events {
            ui.ctx().request_repaint();
        } else if !self.runs.is_empty() {
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        } else if self.next_run_at.is_some()
            || self.probe_pending
            || self.nw_test_pending
        {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
        if !self.styles_done {
            self.style(ui.ctx());
            ui.ctx().set_zoom_factor(self.ui_scale);
            self.styles_done = true;
        }
        let vw = ui.ctx().viewport_rect().width();
        let (rp_shown, rp_lo, rp_hi, rp_want) = self.rp_layout(vw);
        if self.sidebar_open {
            self.sidebar(ui);
        }
        if rp_shown {
            self.right_panel(ui, rp_lo, rp_hi, rp_want);
        } else {
            self.right_panel_left = f32::INFINITY;
        }
        self.header(ui, rp_shown);
        if self.open_file.is_some() {
            self.file_view_page(ui);
        } else {
            self.dock(ui);
            self.transcript(ui);
        }
        if !any_modal {
            if self.project_picker_open {
                self.project_picker_popup(ui.ctx());
            }
            if self.model_menu_open {
                self.model_menu_popup(ui.ctx());
            }
            if self.loop_menu_open {
                self.loop_menu_popup(ui.ctx());
            }
        }
        // Single centralized modal scrim dismissing only the topmost modal.
        if any_modal {
            let screen = ui.ctx().viewport_rect();
            let clicked_out = egui::Area::new(egui::Id::unique("modal-scrim"))
                .order(egui::Order::Middle)
                .fixed_pos(screen.min)
                .show(ui.ctx(), |ui| {
                    let (rect, resp) =
                        ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
                    ui.painter().rect_filled(rect, CornerRadius::ZERO, theme().scrim);
                    let clicked = resp.clicked();
                    resp.surrender_focus();
                    clicked
                })
                .inner;
            if clicked_out {
                if self.add_project_open {
                    self.add_project_open = false;
                } else if self.confirm_delete.is_some() {
                    self.confirm_delete = None;
                } else if self.confirm_undo.is_some() {
                    self.confirm_undo = None;
                } else if self.confirm_revert.is_some() {
                    self.confirm_revert = None;
                } else if self.commit_modal_open {
                    self.commit_modal_open = false;
                } else if self.lightbox_image.is_some() {
                    self.lightbox_image = None;
                } else if self.rename_target.is_some() {
                    self.rename_target = None;
                } else if self.new_widget {
                    self.new_widget = false;
                    self.nw_edit_id = None;
                    self.nw_test_output = None;
                    self.nw_test_pending = false;
                } else if self.palette_open {
                    self.palette_open = false;
                    self.want_focus = true;
                } else if self.show_settings {
                    self.close_settings();
                }
            }
        }
        self.settings_modal(ui.ctx());
        if self.show_settings && self.oracle_model_picker_open {
            self.oracle_model_picker_popup(ui.ctx());
        }
        // Secondary scrim when Add Project stacks above Settings so Settings stays dimmed and blocked.
        if self.show_settings && self.add_project_open {
            let screen = ui.ctx().viewport_rect();
            let clicked_sub = egui::Area::new(egui::Id::unique("modal-scrim-top"))
                .order(egui::Order::Foreground)
                .fixed_pos(screen.min)
                .show(ui.ctx(), |ui| {
                    let (rect, resp) =
                        ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
                    ui.painter().rect_filled(rect, CornerRadius::ZERO, theme().scrim);
                    let clicked = resp.clicked();
                    resp.surrender_focus();
                    clicked
                })
                .inner;
            if clicked_sub {
                self.add_project_open = false;
            }
        }
        self.add_project_modal(ui.ctx());
        self.palette_window(ui.ctx());
        self.thread_dialogs(ui.ctx());
        self.commit_modal(ui.ctx());
        self.image_lightbox_modal(ui.ctx());
        self.new_widget_window(ui.ctx());
        self.toast_overlay(ui.ctx());
        let pointer_down = ui.ctx().input(|i| i.pointer.primary_down());
        if !pointer_down && (self.rp_dirty || self.side_dirty) {
            self.save_settings_live();
            self.rp_dirty = false;
            self.side_dirty = false;
        }
        if self.drafts_dirty {
            let due = self
                .drafts_dirty_at
                .map(|t| t.elapsed() >= Duration::from_millis(800))
                .unwrap_or(false);
            if due {
                self.persist_drafts();
            } else {
                ui.ctx().request_repaint_after(Duration::from_millis(850));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_state_defaults_when_server_unreachable() {
        let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut cfg = Config::default();
        cfg.base_url = "http://127.0.0.1:1/v1".to_string();
        cfg.workdir = std::env::temp_dir().join("minag-gui-test-workdir");
        let app = FolkApp::new(cfg);
        assert!(!app.server_ok);
        assert_eq!(app.server_model, "Qwen4-35B-A3B");
        assert_eq!(app.ctx_window, 0);
        assert_eq!(app.ctx_tokens, 0);
        assert!(app.right_panel_open);
        assert!(!app.show_settings);
        assert!(app.open_file.is_none());
        assert!(app.sidebar_open);
        assert!(app.lines.is_empty());
        assert!(app.cfg.session_dir.is_none());
        assert!(app.active_draft.is_some());
        assert!(!app.pending_drafts.is_empty());
        assert_eq!(app.base_url_field, "http://127.0.0.1:1/v1");
        assert_eq!(app.model_field, "Qwen4-35B-A3B");
    }

    #[test]
    fn offline_probe_retries_fast_and_success_maps_model_and_context() {
        let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut cfg = Config::default();
        cfg.base_url = "http://127.0.0.1:1/v1".to_string();
        cfg.workdir = std::env::temp_dir().join("minag-gui-test-workdir");
        let mut app = FolkApp::new(cfg);
        let now = Instant::now();
        app.apply_probe(ProbeDone {
            base: "http://127.0.0.1:1/v1".to_string(),
            map_model: false,
            previous: app.cfg.model.clone(),
            label: String::new(),
            health: None,
            result: Err("connection refused".to_string()),
        });
        assert!(!app.server_ok);
        assert!(app.next_auto_probe <= now + PROBE_RETRY_OFFLINE + Duration::from_millis(200));
        let model = agent::ModelInfo {
            id: "Qwen4-35B-A3B".to_string(),
            context_length: 262144,
            loaded: true,
            asleep: false,
            reasoning_efforts: vec!["high".to_string()],
            default_effort: Some("high".to_string()),
        };
        app.apply_probe(ProbeDone {
            base: "http://127.0.0.1:8082/v1".to_string(),
            map_model: false,
            previous: app.cfg.model.clone(),
            label: String::new(),
            health: None,
            result: Ok((vec![model], 262144)),
        });
        assert!(app.server_ok);
        assert_eq!(app.server_model, "Qwen4-35B-A3B");
        assert_eq!(app.ctx_window, 262144);
        assert_eq!(app.probed_models.len(), 1);
        assert!(app.toasts.is_empty());
        assert!(app.next_auto_probe >= now + PROBE_REFRESH_ONLINE);
    }

    #[test]
    fn workspace_panel_responsive_geometry() {
        let mut cfg = Config::default();
        cfg.base_url = "http://127.0.0.1:1/v1".to_string();
        cfg.workdir = std::env::temp_dir().join("minag-gui-test-workdir");
        let mut app = FolkApp::new(cfg);
        app.sidebar_open = true;
        app.sidebar_w = 320.0;
        app.right_panel_open = true;
        app.right_panel_w = None;
        let (shown, lo, hi, want) = app.rp_layout(1896.0);
        assert!(shown);
        assert_eq!((lo, hi), (320.0, 600.0));
        assert_eq!(want, 384.0);
        assert!(!app.rp_layout(938.0).0);
        assert!(!app.rp_layout(800.0).0);
        app.sidebar_open = false;
        let (shown, lo, hi, want) = app.rp_layout(900.0);
        assert!(shown);
        assert_eq!((lo, hi), (320.0, 520.0));
        assert_eq!(want, 384.0);
    }

    #[test]
    fn project_path_validation_states() {
        let base = std::env::temp_dir().join(format!("minag-path-test-{}", std::process::id()));
        let a = base.join("proj-a");
        let b = base.join("proj-b");
        let sub = a.join("sub");
        let file = base.join("note.txt");
        let _ = fs::create_dir_all(&sub);
        let _ = fs::create_dir_all(&b);
        let _ = fs::write(&file, "x");
        let a_canon = fs::canonicalize(&a).unwrap().display().to_string();
        let b_canon = fs::canonicalize(&b).unwrap().display().to_string();
        let sub_canon = fs::canonicalize(&sub).unwrap().display().to_string();
        let projects = vec![a_canon.clone()];
        assert!(matches!(
            FolkApp::check_project_path("", &projects, &a_canon),
            ProjectPathState::Empty
        ));
        assert!(matches!(
            FolkApp::check_project_path(&a_canon, &projects, &a_canon),
            ProjectPathState::Existing { .. }
        ));
        match FolkApp::check_project_path(&b_canon, &projects, &a_canon) {
            ProjectPathState::New { path } => assert_eq!(path, b_canon),
            _ => panic!("expected New"),
        }
        assert!(matches!(
            FolkApp::check_project_path(&format!("{b_canon}/missing"), &projects, &a_canon),
            ProjectPathState::NotFound { .. }
        ));
        assert!(matches!(
            FolkApp::check_project_path(
                &fs::canonicalize(&file).unwrap().display().to_string(),
                &projects,
                &a_canon
            ),
            ProjectPathState::File { .. }
        ));
        match FolkApp::check_project_path("sub", &projects, &a_canon) {
            ProjectPathState::New { path } => assert_eq!(path, sub_canon),
            _ => panic!("expected relative path under default project"),
        }
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn project_suggestions_prefix_and_parent() {
        let base = std::env::temp_dir().join(format!("minag-sug-test-{}", std::process::id()));
        let alpha = base.join("alpha");
        let beta = base.join("beta");
        let hidden = base.join(".hidden");
        let _ = fs::create_dir_all(&alpha);
        let _ = fs::create_dir_all(&beta);
        let _ = fs::create_dir_all(&hidden);
        let _ = fs::write(base.join("afile.txt"), "x");
        let base_canon = fs::canonicalize(&base).unwrap().display().to_string();
        let alpha_canon = fs::canonicalize(&alpha).unwrap().display().to_string();
        let projects = vec![alpha_canon.clone()];
        let sug = FolkApp::compute_project_suggestions(
            &format!("{base_canon}/al"),
            &base_canon,
            &projects,
        );
        assert!(sug[0].is_parent);
        assert_eq!(sug[1].label, "alpha");
        assert!(sug[1].existing);
        assert_eq!(sug[1].complete, format!("{alpha_canon}/"));
        let sug_all = FolkApp::compute_project_suggestions("", &base_canon, &projects);
        assert!(sug_all.iter().all(|s| !s.label.starts_with('.')));
        assert!(sug_all.iter().all(|s| s.label != "afile.txt"));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn minag_env_overrides_settings_and_cli_overrides_env() {
        let s = GuiSettings {
            base_url: "http://settings:8082/v1".into(),
            model: "settings-model".into(),
            api_key: "sk-settings".into(),
            max_turns: 40,
            temperature: 0.2,
            reasoning_effort: "low".into(),
            max_tokens: 8192,
            compact: true,
            compact_threshold: 0,
            workdir: String::new(),
            projects: Vec::new(),
            projects_known: false,
            presets: default_presets(),
            presets_known: false,
            ui_scale: 1.1,
            chat_max_w: 1000.0,
            density_compact: true,
            theme_id: DEFAULT_THEME_ID.into(),
            appearance: "dark".into(),
            sidebar_open: false,
            sidebar_w: 360.0,
            right_panel_open: false,
            right_panel_w: 420.0,
            oracle_mode: "off".into(),
            oracle_model: String::new(),
            oracle_agent: String::new(),
            oracle_max_calls: 3,
            loop_mode: "auto".into(),
            loop_max_passes: 2,
            loop_verify_cmd: String::new(),
            project_settings: HashMap::new(),
            stashed_prompts: Vec::new(),
        };
        let env_map = |k: &str| match k {
            "FOLK_BASE_URL" => Some("http://folk-env:8084/v1".to_string()),
            "MINAG_BASE_URL" => Some("http://env:8083/v1".to_string()),
            "MINAG_MODEL" => Some("env-model".to_string()),
            "MINAG_API_KEY" => Some("sk-env".to_string()),
            "MINAG_COMPACT" => Some("off".to_string()),
            "MINAG_MAX_TOKENS" => Some("12000".to_string()),
            _ => None,
        };
        let args = vec![
            "--model".to_string(),
            "cli-model".to_string(),
            "--max-tokens".to_string(),
            "4096".to_string(),
        ];
        let cfg = resolve_gui_config(&args, &s, Path::new("."), env_map);
        assert_eq!(cfg.base_url, "http://folk-env:8084/v1");
        assert_eq!(cfg.model, "cli-model");
        assert_eq!(cfg.api_key, "sk-env");
        assert!(!cfg.compact);
        assert_eq!(cfg.max_tokens, 4096);
    }

    #[test]
    fn active_run_queues_followups_and_allows_switching() {
        let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut cfg = Config::default();
        cfg.base_url = "http://127.0.0.1:1/v1".to_string();
        cfg.workdir = std::env::temp_dir().join("minag-gui-test-workdir");
        let mut app = FolkApp::new(cfg);
        let sd = std::env::temp_dir().join("minag-fake-run-session");
        let (_tx, rx) = std::sync::mpsc::channel();
        let (stx, _srx) = std::sync::mpsc::channel();
        app.runs.insert(
            sd.clone(),
            ActiveRun {
                rx,
                steer_tx: stx,
                cancel: Arc::new(AtomicBool::new(false)),
                started: Instant::now(),
                partial: String::new(),
                reasoning: String::new(),
                live_tool_cmd: None,
                live_tool_out: String::new(),
                live_status: None,
                live_subagents: Vec::new(),
                active_delegate_header: None,
                turn_count: 0,
                tok_chars: 0,
                first_tok_at: None,
                last_tok_s: None,
                ctx_tokens: 0,
                ctx_measured: false,
                lines_cache: vec!["You: running task".into()],
                queued: Vec::new(),
                last_prompt: "running task".into(),
                pending_question: None,
                pending_oracle: None,
                pending_bash: None,
            },
        );
        app.cfg.session_dir = Some(sd.clone());
        assert!(app.active_is_running());
        // Queuing while running pushes onto queued (capturing pending attachments) instead of starting a second run.
        app.pending_attachments.push(agent::Attachment {
            name: "shot.png".to_string(),
            saved_path: sd.join("shot.png"),
            bytes: 42,
            kind: agent::AttachmentKind::Image {
                mime: "image/png".to_string(),
                width: Some(10),
                height: Some(10),
            },
            inline_text: None,
        });
        app.run_task("follow up".into());
        assert!(app.pending_attachments.is_empty());
        let q = &app.runs.get(&sd).unwrap().queued;
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].0, "follow up");
        assert_eq!(q[0].1.len(), 1);
        assert_eq!(q[0].1[0].name, "shot.png");
        // Switching away to another draft works freely without blocking.
        assert!(app.activate_draft(0));
        assert!(!app.active_is_running());
        assert!(app.runs.contains_key(&sd));
    }

    #[test]
    fn mention_token_detection_and_replacement() {
        use super::chat::{active_mention_prefix, replace_mention_token};
        assert_eq!(active_mention_prefix("check @src/ma"), Some("src/ma"));
        assert_eq!(active_mention_prefix("check @"), Some(""));
        assert_eq!(active_mention_prefix("check @src/main.rs "), None);
        assert_eq!(active_mention_prefix("plain text"), None);
        assert_eq!(
            replace_mention_token("check @src/ma", "src/main.rs"),
            "check @src/main.rs "
        );
    }

    #[test]
    fn slash_help_and_effort_update_state() {
        let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut cfg = Config::default();
        cfg.base_url = "http://127.0.0.1:1/v1".to_string();
        cfg.workdir = std::env::temp_dir().join("minag-gui-test-workdir");
        let mut app = FolkApp::new(cfg);
        assert!(app.run_slash_command("/help"));
        assert!(app.lines.last().unwrap().contains("/compact"));
        assert!(app.run_slash_command("/effort high"));
        assert_eq!(app.cfg.reasoning_effort, "high");
        assert!(app.run_slash_command("/effort default"));
        assert_eq!(app.cfg.reasoning_effort, "");
        assert!(!app.run_slash_command("/not-a-command"));
    }

    #[test]
    fn migrate_pending_attachments_moves_files_into_session_dir() {
        let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut cfg = Config::default();
        cfg.base_url = "http://127.0.0.1:1/v1".to_string();
        cfg.workdir = std::env::temp_dir().join("folk-gui-test-workdir");
        let mut app = FolkApp::new(cfg);

        let pending_dir = std::env::temp_dir()
            .join(format!("folk-pending-{}", std::process::id()))
            .join("attachments");
        fs::create_dir_all(&pending_dir).unwrap();
        let src = pending_dir.join("clip-test.png");
        fs::write(&src, b"fake-png").unwrap();

        app.pending_attachments.push(agent::Attachment {
            name: "clip-test.png".to_string(),
            saved_path: src.clone(),
            bytes: 8,
            kind: agent::AttachmentKind::Image {
                mime: "image/png".to_string(),
                width: Some(1),
                height: Some(1),
            },
            inline_text: None,
        });

        let sess = std::env::temp_dir().join(format!(
            "folk-migrate-sess-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&sess);
        fs::create_dir_all(&sess).unwrap();

        app.migrate_pending_attachments(&sess);
        let moved = &app.pending_attachments[0].saved_path;
        assert!(moved.starts_with(&sess));
        assert!(moved.is_file());
        assert!(!src.exists());
        assert_eq!(fs::read(moved).unwrap(), b"fake-png");

        let _ = fs::remove_dir_all(&sess);
        let _ = fs::remove_dir_all(pending_dir.parent().unwrap());
    }

    #[test]
    fn apply_oracle_probe_updates_catalog_and_clears_error() {
        let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut cfg = Config::default();
        cfg.base_url = "http://127.0.0.1:1/v1".to_string();
        cfg.workdir = std::env::temp_dir().join("folk-gui-test-workdir");
        let mut app = FolkApp::new(cfg);

        app.oracle_probe_pending = true;
        app.apply_oracle_probe(Err("opencode not found".to_string()));
        assert!(!app.oracle_probe_pending);
        assert!(app.oracle_probed_once);
        assert!(app.oracle_catalog.is_none());
        assert_eq!(app.oracle_probe_error.as_deref(), Some("opencode not found"));

        app.oracle_probe_pending = true;
        let cat = agent::OpenCodeCatalog {
            version: "2.6.7".to_string(),
            default_model: Some("opencode-go/glm-5.4".to_string()),
            models: vec![agent::OpenCodeModelInfo {
                slug: "opencode-go/glm-5.4".to_string(),
                name: "GLM-5.4".to_string(),
                provider: "OpenCode Go".to_string(),
                variants: vec!["low".to_string(), "high".to_string()],
                is_default: true,
                deprecated: false,
            }],
            agents: vec![agent::OpenCodeAgentInfo {
                id: "plan".to_string(),
                name: "Plan".to_string(),
                mode: "primary".to_string(),
                read_only: true,
            }],
        };
        app.apply_oracle_probe(Ok(cat.clone()));
        assert!(!app.oracle_probe_pending);
        assert!(app.oracle_probe_error.is_none());
        assert_eq!(app.oracle_catalog, Some(cat));

        app.oracle_probe_pending = true;
        app.apply_oracle_probe(Err("daemon busy".to_string()));
        assert!(app.oracle_catalog.is_none());
        assert_eq!(app.oracle_probe_error.as_deref(), Some("daemon busy"));
    }

    #[test]
    fn verify_slash_command_scopes_to_active_project_only() {
        let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir_a = std::env::temp_dir().join(format!("folk-ver-a-{}", std::process::id()));
        let dir_b = std::env::temp_dir().join(format!("folk-ver-b-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir_a);
        let _ = fs::create_dir_all(&dir_b);
        let mut cfg = Config::default();
        cfg.base_url = "http://127.0.0.1:1/v1".to_string();
        cfg.workdir = dir_a.clone();
        let mut app = FolkApp::new(cfg);
        app.demo_mode = true;

        assert!(app.run_slash_command("/verify cargo clippy --tests"));
        assert!(app.cfg.loop_cfg.verify_cmd.is_empty());
        let key_a = FolkApp::canonical_project_key(&dir_a);
        let key_b = FolkApp::canonical_project_key(&dir_b);
        assert_eq!(
            app.project_settings.get(&key_a).and_then(|p| p.verify_cmd.as_deref()),
            Some("cargo clippy --tests")
        );
        assert!(app.project_settings.get(&key_b).and_then(|p| p.verify_cmd.as_deref()).is_none());

        assert!(app.run_slash_command("/verify"));
        assert!(app.project_settings.get(&key_a).and_then(|p| p.verify_cmd.as_deref()).is_none());
        let _ = fs::remove_dir_all(&dir_a);
        let _ = fs::remove_dir_all(&dir_b);
    }

    #[test]
    fn resolve_attachment_path_prefers_session_attachments_and_blocks_traversal() {
        let base = std::env::temp_dir().join(format!("folk-att-resolve-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let sd = base.join("session");
        let wd = base.join("repo");
        fs::create_dir_all(sd.join("attachments")).unwrap();
        fs::create_dir_all(wd.join("assets")).unwrap();
        let sess_img = sd.join("attachments/1700-icon.png");
        let repo_img = wd.join("assets/icon.png");
        let other = wd.join("assets/other.png");
        fs::write(&sess_img, b"sess").unwrap();
        fs::write(&repo_img, b"repo").unwrap();
        fs::write(&other, b"other").unwrap();

        assert_eq!(
            resolve_attachment_path(Some(&sd), &wd, "assets/icon.png"),
            Some(sess_img)
        );
        assert_eq!(
            resolve_attachment_path(Some(&sd), &wd, "assets/other.png"),
            Some(other)
        );
        assert_eq!(
            resolve_attachment_path(Some(&sd), &wd, "../secret.png"),
            None
        );
        assert_eq!(resolve_attachment_path(Some(&sd), &wd, ""), None);
        assert_eq!(resolve_attachment_path(None, &wd, "/etc/passwd"), None);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn right_panel_resize_persists_after_drag_release() {
        let _g = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut cfg = Config::default();
        cfg.base_url = "http://127.0.0.1:1/v1".to_string();
        cfg.workdir = std::env::temp_dir().join("folk-rp-resize-test");
        let _ = fs::create_dir_all(&cfg.workdir);
        let mut app = FolkApp::new(cfg);
        app.sidebar_open = true;
        app.sidebar_w = 300.0;
        app.right_panel_open = true;
        app.right_panel_w = Some(384.0);

        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1920.0, 1080.0));
        let run_frame = |app: &mut FolkApp, events: Vec<egui::Event>| {
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(screen);
            raw.events = events;
            let mut out = ctx.run_ui(raw, |ui| {
                let (shown, lo, hi, want) = app.rp_layout(1920.0);
                assert!(shown);
                app.sidebar(ui);
                app.right_panel(ui, lo, hi, want);
                egui::CentralPanel::default().show(ui, |_| {});
            });
            out.textures_delta.clear();
        };

        // Frame 0: establish panel at 384px (left edge at 1536.0)
        run_frame(&mut app, vec![]);
        assert!((app.right_panel_left - 1536.0).abs() < 2.0);

        // Press on right panel's left border and drag wider to x = 1400 (width = 520px)
        run_frame(
            &mut app,
            vec![
                egui::Event::PointerMoved(egui::pos2(1536.0, 400.0)),
                egui::Event::PointerButton {
                    pos: egui::pos2(1536.0, 400.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        run_frame(
            &mut app,
            vec![egui::Event::PointerMoved(egui::pos2(1400.0, 400.0))],
        );
        run_frame(
            &mut app,
            vec![egui::Event::PointerMoved(egui::pos2(1400.0, 400.0))],
        );
        // Release mouse button
        run_frame(
            &mut app,
            vec![egui::Event::PointerButton {
                pos: egui::pos2(1400.0, 400.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        // 3 post-release frames with mouse moved away — width MUST NOT snap back!
        for _ in 0..3 {
            run_frame(
                &mut app,
                vec![egui::Event::PointerMoved(egui::pos2(900.0, 400.0))],
            );
        }
        assert!(
            (app.right_panel_w.unwrap_or(0.0) - 520.0).abs() < 2.0,
            "right panel snapped back after release: right_panel_w={:?}, left={}",
            app.right_panel_w,
            app.right_panel_left
        );
        assert!(
            (app.right_panel_left - 1400.0).abs() < 2.0,
            "right panel rect snapped back: left={}",
            app.right_panel_left
        );
        let _ = fs::remove_dir_all(&app.cfg.workdir);
    }

    #[test]
    fn expanding_large_work_group_keeps_chat_visible_and_bounded() {
        let mut cfg = Config::default();
        cfg.workdir = std::env::temp_dir().join(format!(
            "folk-workgroup-test-{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&cfg.workdir);
        let mut app = FolkApp::new(cfg);
        app.sidebar_open = false;
        app.right_panel_open = false;
        let long_thought = "Checking architecture, files, tools, and tests. ".repeat(180);
        let long_out = (0..40)
            .map(|i| format!("src/module_{i}.rs: fn handle_step_{i}() -> Result<(), String>"))
            .collect::<Vec<_>>()
            .join("\n");
        app.lines = vec![
            "You: can u look at this project and tell me what it is?".to_string(),
            format!("thinking: {long_thought}"),
            "$ bash ls -la && cat Cargo.toml".to_string(),
            format!("> exit code: 0\n{long_out}"),
            "--- final ---\nThis is folk, a Rust coding agent for local models.".to_string(),
        ];
        app.expanded_tools.insert(1);

        let ctx = egui::Context::default();
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(1280.0, 900.0),
        ));
        let mut shapes_count = 0usize;
        let mut max_y = 0.0f32;
        for _ in 0..3 {
            let mut out = ctx.run_ui(raw.clone(), |ui| {
                app.transcript(ui);
            });
            shapes_count = out.shapes.len();
            for s in &out.shapes {
                let b = s.shape.visual_bounding_rect();
                if b.max.y.is_finite() {
                    max_y = max_y.max(b.max.y);
                }
            }
            out.textures_delta.clear();
        }
        assert!(shapes_count > 5, "expanded transcript rendered no shapes");
        assert!(
            max_y > 100.0 && max_y < 4000.0,
            "expanded work group exploded vertically: max_y={max_y}"
        );
        let _ = fs::remove_dir_all(&app.cfg.workdir);
    }

    #[test]
    fn timeline_minimap_derives_turns_fisheye_and_pointer_mapping() {
        let lines = vec![
            "You: [IMG shot.png]\nCheck the **header** layout".to_string(),
            "$ bash ls".to_string(),
            "--- final ---\n## Summary\n- Fixed [chat.rs](file:///tmp/chat.rs) and `theme.rs`.\n```rust\nlet x = 1;\n```".to_string(),
            "You: resizing the right sidebar isnt working".to_string(),
            "You: third turn".to_string(),
            "--- final ---\nDone.".to_string(),
        ];
        let turns = chat::derive_minimap_turns(&lines);
        assert_eq!(turns.len(), 3);
        assert_eq!(turns[0].line_idx, 0);
        assert_eq!(turns[0].user_text, "Check the **header** layout");
        assert_eq!(
            turns[0].assistant_text.as_deref(),
            Some("Summary Fixed chat.rs and theme.rs.")
        );
        assert_eq!(turns[1].line_idx, 3);
        assert_eq!(turns[1].assistant_text, None);
        assert_eq!(turns[2].line_idx, 4);
        assert_eq!(turns[2].assistant_text.as_deref(), Some("Done."));

        assert_eq!(chat::minimap_fisheye_width(Some(0)), 24.0);
        assert_eq!(chat::minimap_fisheye_width(Some(1)), 16.0);
        assert_eq!(chat::minimap_fisheye_width(Some(2)), 10.0);
        assert_eq!(chat::minimap_fisheye_width(Some(3)), 8.0);
        assert_eq!(chat::minimap_fisheye_width(None), 8.0);

        assert_eq!(chat::minimap_mark_count(10, 200.0), 10);
        assert_eq!(chat::minimap_mark_count(100, 100.0), 21);
        assert_eq!(chat::minimap_mark_index(0, 100, 21), 0);
        assert_eq!(chat::minimap_mark_index(99, 100, 21), 20);
        assert_eq!(chat::minimap_index_from_pointer(5, 100.0, 40.0, 100.0), Some(0));
        assert_eq!(chat::minimap_index_from_pointer(5, 100.0, 40.0, 120.0), Some(2));
        assert_eq!(chat::minimap_index_from_pointer(5, 100.0, 40.0, 140.0), Some(4));
        assert!(theme::T_PROSE < 18.0 && theme::T_PROSE >= 16.0);
    }

    #[test]
    fn timeline_minimap_click_jumps_to_user_turn() {
        let mut cfg = Config::default();
        cfg.workdir = std::env::temp_dir().join(format!(
            "folk-minimap-test-{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&cfg.workdir);
        let mut app = FolkApp::new(cfg);
        app.sidebar_open = false;
        app.right_panel_open = false;
        app.lines = (0..8)
            .flat_map(|i| {
                vec![
                    format!("You: user prompt number {i}"),
                    format!("--- final ---\nAssistant response for turn {i}."),
                ]
            })
            .collect();

        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1280.0, 800.0));
        // Warm up layout so the minimap area registers its rect.
        for _ in 0..2 {
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(screen);
            let mut out = ctx.run_ui(raw, |ui| {
                app.transcript(ui);
            });
            out.textures_delta.clear();
        }
        // CentralPanel margins (top 16, bottom 24) center the 56px rail at y=396 -> y0=368..424.
        let click_pos = egui::pos2(20.0, 368.0);
        for (pressed, moved) in [(false, true), (true, false), (false, false)] {
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(screen);
            if moved {
                raw.events.push(egui::Event::PointerMoved(click_pos));
            } else {
                raw.events.push(egui::Event::PointerMoved(click_pos));
                raw.events.push(egui::Event::PointerButton {
                    pos: click_pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let mut out = ctx.run_ui(raw, |ui| {
                app.transcript(ui);
            });
            out.textures_delta.clear();
        }
        assert_eq!(app.scroll_to_line_idx, Some(0));
        assert!(!app.follow);
        let _ = fs::remove_dir_all(&app.cfg.workdir);
    }

    #[test]
    fn composer_and_transcript_share_exact_center_on_wide_screens() {
        let mut cfg = Config::default();
        cfg.workdir = std::env::temp_dir().join(format!(
            "folk-center-test-{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&cfg.workdir);
        let mut app = FolkApp::new(cfg);
        app.sidebar_open = true;
        app.sidebar_w = 272.0;
        app.right_panel_open = true;
        app.right_panel_w = Some(360.0);
        app.chat_max_w = 820.0;
        app.lines = vec![
            "You: check horizontal alignment".to_string(),
            "--- final ---\nParagraph aligned to the left edge of the chat lane.".to_string(),
        ];

        for screen_w in [1920.0_f32, 2560.0_f32] {
            let ctx = egui::Context::default();
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(screen_w, 1080.0),
            ));
            let mut composer_rect: Option<egui::Rect> = None;
            let mut chat_text_min_x = f32::INFINITY;
            let mut user_bubble_max_x = f32::NEG_INFINITY;
            let center_left = app.sidebar_w;
            let center_right = screen_w - 360.0;
            let expected_center = (center_left + center_right) * 0.5;
            let expected_left = expected_center - app.chat_max_w * 0.5;
            let expected_right = expected_center + app.chat_max_w * 0.5;

            for _ in 0..3 {
                let mut out = ctx.run_ui(raw.clone(), |ui| {
                    app.sidebar(ui);
                    app.right_panel(ui, 320.0, 600.0, 360.0);
                    app.header(ui, true);
                    app.dock(ui);
                    app.transcript(ui);
                });
                composer_rect = None;
                chat_text_min_x = f32::INFINITY;
                user_bubble_max_x = f32::NEG_INFINITY;
                for s in &out.shapes {
                    let b = s.shape.visual_bounding_rect();
                    if b.min.x >= center_left && b.max.x <= center_right {
                        if let egui::Shape::Rect(ref r) = s.shape {
                            if b.min.y > 900.0
                                && b.width() > 600.0
                                && r.corner_radius != egui::CornerRadius::ZERO
                            {
                                composer_rect = Some(match composer_rect {
                                    Some(prev) if prev.width() >= b.width() => prev,
                                    _ => b,
                                });
                            }
                        }
                        if b.min.y > 60.0 && b.max.y < 880.0 {
                            if matches!(s.shape, egui::Shape::Text(_)) && b.min.x > center_left + 80.0 {
                                chat_text_min_x = chat_text_min_x.min(b.min.x);
                            }
                            if let egui::Shape::Rect(ref r) = s.shape {
                                if r.corner_radius != egui::CornerRadius::ZERO
                                    && b.width() > 140.0
                                    && b.height() > 24.0
                                    && b.height() < 90.0
                                {
                                    user_bubble_max_x = user_bubble_max_x.max(b.max.x);
                                }
                            }
                        }
                    }
                }
                out.textures_delta.clear();
            }
            let cr = composer_rect.expect("composer card not found");
            assert!(
                (cr.center().x - expected_center).abs() <= 2.0,
                "screen_w={screen_w}: composer center {} != expected {}",
                cr.center().x,
                expected_center
            );
            assert!(
                (cr.min.x - expected_left).abs() <= 2.0,
                "screen_w={screen_w}: composer left {} != expected {}",
                cr.min.x,
                expected_left
            );
            assert!(
                (chat_text_min_x - expected_left).abs() <= 2.0,
                "screen_w={screen_w}: chat text left {} != expected {}",
                chat_text_min_x,
                expected_left
            );
            assert!(
                (user_bubble_max_x - expected_right).abs() <= 2.0,
                "screen_w={screen_w}: user bubble right {} != expected {}",
                user_bubble_max_x,
                expected_right
            );
        }
        let _ = fs::remove_dir_all(&app.cfg.workdir);
    }

    #[test]
    fn scroll_to_end_button_actually_scrolls_to_bottom() {
        let mut cfg = Config::default();
        cfg.workdir = std::env::temp_dir().join(format!("folk-scroll-end-{}", std::process::id()));
        let _ = fs::create_dir_all(&cfg.workdir);
        let mut app = FolkApp::new(cfg);
        app.sidebar_open = false;
        app.right_panel_open = false;
        app.lines = (0..25)
            .flat_map(|i| {
                vec![
                    format!("You: question number {i}"),
                    format!("--- final ---\nLong assistant answer {i}.\n\n{}", "Line of detail.\n".repeat(4)),
                ]
            })
            .collect();
        app.follow = false;
        app.scroll_to_bottom_now = false;
        app.scroll_to_line_idx = Some(0);

        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1280.0, 720.0));
        let mut pill_center: Option<egui::Pos2> = None;
        for _ in 0..4 {
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(screen);
            let mut out = ctx.run_ui(raw, |ui| {
                app.dock(ui);
                app.transcript(ui);
            });
            for s in &out.shapes {
                if let egui::Shape::Text(ref t) = s.shape {
                    if t.galley.text() == "Scroll to end" {
                        pill_center = Some(s.shape.visual_bounding_rect().center());
                    }
                }
            }
            out.textures_delta.clear();
        }
        let pos = pill_center.expect("Scroll to end button should be visible when scrolled up");
        // Click the Scroll to end pill
        for pressed in [true, false] {
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(screen);
            raw.events.push(egui::Event::PointerMoved(pos));
            raw.events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            let mut out = ctx.run_ui(raw, |ui| {
                app.dock(ui);
                app.transcript(ui);
            });
            out.textures_delta.clear();
        }
        assert!(app.follow, "clicking Scroll to end must re-enable follow");
        // Run follow-up frames so scroll_to_rect commits and the pill disappears.
        let mut pill_still_shown = false;
        for _ in 0..3 {
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(screen);
            let mut out = ctx.run_ui(raw, |ui| {
                app.dock(ui);
                app.transcript(ui);
            });
            pill_still_shown = out.shapes.iter().any(|s| {
                matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == "Scroll to end")
            });
            out.textures_delta.clear();
        }
        assert!(
            !pill_still_shown,
            "Scroll to end pill should vanish after jumping to the bottom"
        );
        let _ = fs::remove_dir_all(&app.cfg.workdir);
    }

    #[test]
    fn slash_popup_bounds_highlight_strictly_inside_card() {
        let mut cfg = Config::default();
        cfg.workdir = std::env::temp_dir().join(format!("folk-slash-bounds-{}", std::process::id()));
        let _ = fs::create_dir_all(&cfg.workdir);
        let mut app = FolkApp::new(cfg);
        app.sidebar_open = false;
        app.right_panel_open = false;
        app.lines = vec!["You: hi".into(), "--- final ---\nhello".into()];
        app.input = "/".into();
        app.slash_sel = 0;

        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1280.0, 720.0));
        let mut card_rect: Option<egui::Rect> = None;
        let mut sel_rect: Option<egui::Rect> = None;
        let mut saw_passes = false;
        let sel_col = theme::theme().sel_side;
        fn walk_shape(
            sh: &egui::Shape,
            raised: egui::Color32,
            sel_col: egui::Color32,
            card_rect: &mut Option<egui::Rect>,
            sel_rect: &mut Option<egui::Rect>,
            saw_passes: &mut bool,
        ) {
            match sh {
                egui::Shape::Vec(v) => {
                    for c in v {
                        walk_shape(c, raised, sel_col, card_rect, sel_rect, saw_passes);
                    }
                }
                egui::Shape::Rect(r) => {
                    let b = r.rect;
                    if r.fill == raised && b.height() > 140.0 && b.width() > 300.0 {
                        *card_rect = Some(b);
                    }
                    if r.fill == sel_col && (b.height() - 32.0).abs() <= 2.0 {
                        *sel_rect = Some(b);
                    }
                }
                egui::Shape::Text(t) => {
                    if t.galley.text() == "/passes" {
                        *saw_passes = true;
                    }
                }
                _ => {}
            }
        }
        for _ in 0..3 {
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(screen);
            let mut out = ctx.run_ui(raw, |ui| {
                app.dock(ui);
                app.transcript(ui);
            });
            card_rect = None;
            sel_rect = None;
            saw_passes = false;
            for s in &out.shapes {
                walk_shape(
                    &s.shape,
                    theme::theme().raised,
                    sel_col,
                    &mut card_rect,
                    &mut sel_rect,
                    &mut saw_passes,
                );
            }
            out.textures_delta.clear();
        }
        assert!(saw_passes, "slash popup should render commands");
        let card = card_rect.expect("slash popup card should render");
        let sel = sel_rect.expect("selected slash command row should render");
        assert!(
            card.min.y >= 0.0 && card.max.y <= screen.max.y,
            "slash popup card out of viewport: {card:?}"
        );
        assert!(
            sel.min.x >= card.min.x
                && sel.max.x <= card.max.x + 0.5
                && sel.min.y >= card.min.y
                && sel.max.y <= card.max.y + 0.5,
            "slash highlight out of card bounds: sel={sel:?} card={card:?}"
        );
        let _ = fs::remove_dir_all(&app.cfg.workdir);
    }

    #[test]
    fn thinking_tail_snaps_cleanly_and_subagent_progress_tracks_parallel_roles() {
        let long = (0..80)
            .map(|i| format!("Step {i}: analyzing module layout and checking invariants."))
            .collect::<Vec<_>>()
            .join("\n");
        let tail = chat::stable_thinking_tail(&long, 500);
        assert!(
            tail.starts_with("Step "),
            "tail should snap to a clean newline boundary, got: {:?}",
            &tail[..tail.len().min(30)]
        );
        assert_eq!(
            chat::latest_thinking_headline("First line\n\n- **Checking** `chat.rs` bounds\n"),
            "Checking chat.rs bounds"
        );

        let mut subs = Vec::new();
        apply_subagent_progress(&mut subs, "scout", "started: inspect gui");
        apply_subagent_progress(&mut subs, "reviewer", "started [worktree]: check diffs");
        apply_subagent_progress(&mut subs, "scout", "bash: rg -n slash src/gui/");
        apply_subagent_progress(&mut subs, "reviewer", "edit_file: src/gui/chat.rs");
        apply_subagent_progress(&mut subs, "scout", "done");
        assert_eq!(subs.len(), 2);
        assert_eq!(subs[0].role, "scout");
        assert_eq!(subs[0].status, SubagentState::Done);
        assert_eq!(subs[0].steps, 1);
        assert!(!subs[0].worktree);
        assert_eq!(subs[1].role, "reviewer");
        assert_eq!(subs[1].status, SubagentState::Running);
        assert_eq!(subs[1].steps, 1);
        assert!(subs[1].worktree);

        let sections = render::parse_subagent_sections(
            "parallel (2): scout, reviewer",
            "=== [1] scout ===\nFound 3 issues.\n\n=== [2] reviewer ===\nsubagent failed: timeout",
        );
        assert_eq!(sections.len(), 2);
        assert_eq!(sections[0], ("scout".into(), "Found 3 issues.".into(), false));
        assert_eq!(
            sections[1],
            ("reviewer".into(), "subagent failed: timeout".into(), true)
        );
    }

    #[test]
    fn confirm_command_banner_stays_compact_and_shift_enter_adds_newline() {
        let mut cfg = Config::default();
        cfg.workdir = std::env::temp_dir().join(format!("folk-banner-se-{}", std::process::id()));
        let _ = fs::create_dir_all(&cfg.workdir);
        let mut app = FolkApp::new(cfg);
        app.sidebar_open = false;
        app.right_panel_open = false;
        app.lines = vec!["You: push repo".into(), "--- final ---\nReady.".into()];
        app.demo_bash_confirm = Some(agent::DestructiveCommand {
            command: "git push -u origin main".into(),
            reason: "remote git push".into(),
        });

        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1280.0, 800.0));
        let mut confirm_y: Option<f32> = None;
        let mut run_btn_y: Option<f32> = None;
        for _ in 0..3 {
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(screen);
            let mut out = ctx.run_ui(raw, |ui| {
                app.dock(ui);
                app.transcript(ui);
            });
            confirm_y = None;
            run_btn_y = None;
            for s in &out.shapes {
                if let egui::Shape::Text(ref t) = s.shape {
                    let txt = t.galley.text();
                    if txt == "Confirm command" {
                        confirm_y = Some(s.shape.visual_bounding_rect().min.y);
                    } else if txt == "Run command" {
                        run_btn_y = Some(s.shape.visual_bounding_rect().max.y);
                    }
                }
            }
            out.textures_delta.clear();
        }
        let cy = confirm_y.expect("Confirm command heading must be visible");
        let by = run_btn_y.expect("Run command button must be visible");
        assert!(
            cy >= 0.0 && by <= screen.max.y && (by - cy) < 220.0,
            "Confirm command card blew up vertically: head_y={cy}, btn_y={by}"
        );

        // Shift+Enter in focused composer inserts a newline without submitting.
        app.demo_bash_confirm = None;
        app.input = "line one".into();
        app.want_focus = true;
        for _ in 0..2 {
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(screen);
            let mut out = ctx.run_ui(raw, |ui| {
                app.dock(ui);
                app.transcript(ui);
            });
            out.textures_delta.clear();
        }
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(screen);
        raw.events.push(egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::SHIFT,
        });
        let mut out = ctx.run_ui(raw, |ui| {
            app.dock(ui);
            app.transcript(ui);
        });
        out.textures_delta.clear();
        assert!(
            app.input.contains('\n'),
            "Shift+Enter should insert newline in composer, got {:?}",
            app.input
        );
        let _ = fs::remove_dir_all(&app.cfg.workdir);
    }

    #[test]
    fn completed_plan_clears_automatically_on_new_turn() {
        let sd = std::env::temp_dir().join(format!("folk-plan-clear-{}", std::process::id()));
        let _ = fs::remove_dir_all(&sd);
        fs::create_dir_all(&sd).unwrap();
        let mut cfg = Config::default();
        cfg.session_dir = Some(sd.clone());
        let done_steps = Value::arr(vec![
            Value::obj(vec![
                ("id".into(), Value::str("1")),
                ("goal".into(), Value::str("Finish audit")),
                ("status".into(), Value::str("completed")),
            ]),
        ]);
        agent::save_plan(&cfg, &done_steps).unwrap();
        assert!(sd.join("plan.json").is_file());
        assert!(agent::clear_completed_plan(&cfg));
        assert!(!sd.join("plan.json").exists());

        // Incomplete plans must NOT be cleared.
        let active_steps = Value::arr(vec![
            Value::obj(vec![
                ("id".into(), Value::str("1")),
                ("goal".into(), Value::str("Still running")),
                ("status".into(), Value::str("in_progress")),
            ]),
        ]);
        agent::save_plan(&cfg, &active_steps).unwrap();
        assert!(!agent::clear_completed_plan(&cfg));
        assert!(sd.join("plan.json").is_file());
        let _ = fs::remove_dir_all(&sd);
    }
}
