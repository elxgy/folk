// Top-level GPUI window entity `FolkRoot`: owns `FolkApp`, GPUI `TextInput` entities,
// scroll handles, resize-drag state, global keybindings, real UI scaling, and zero-CPU async wake pump.
use crate::gui::app::FolkApp;
use crate::gui::chat::menus::PickerEntry;
use crate::gui::chat::transcript::thread_find_matches;
use crate::gui::chat::MinimapTurn;
use crate::gui::file_viewer::search_match_rows;
use crate::gui::render::markdown::{parse_link_target, MarkdownLinkTarget};
use crate::gui::right_panel::floating::WidgetDrag;
use crate::gui::theme::{set_active_theme, set_ui_scale, spx as px, Theme, T_PROSE, UI_FONT};
use crate::gui::ui_kit::{
    register_text_input_keybindings, ScrollbarTarget, SelectableTextCtx, SmoothScrollState,
    TextInput, TextInputEvent, TextSelectionHandle, TextSelectionState,
};
use gpui::{
    actions, div, prelude::*, App, Bounds, ClipboardItem, Context, Entity, ExternalPaths,
    FocusHandle, Focusable, Hitbox, KeyBinding, MouseMoveEvent, MouseUpEvent, Pixels, ScrollHandle,
    Subscription, UniformListScrollHandle, Window,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

actions!(
    folk_app,
    [
        OpenPalette,
        NewThread,
        ToggleSidebar,
        ToggleRightPanel,
        ToggleTerminal,
        OpenSettings,
        FindInView,
        CopySelection,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        EscapeKey,
        PickAskOpt1,
        PickAskOpt2,
        PickAskOpt3,
        PickAskOpt4,
    ]
);

pub(crate) fn register_folk_keybindings(cx: &mut App) {
    register_text_input_keybindings(cx);
    cx.bind_keys([
        KeyBinding::new("ctrl-k", OpenPalette, None),
        KeyBinding::new("cmd-k", OpenPalette, None),
        KeyBinding::new("ctrl-n", NewThread, None),
        KeyBinding::new("cmd-n", NewThread, None),
        KeyBinding::new("ctrl-b", ToggleSidebar, None),
        KeyBinding::new("cmd-b", ToggleSidebar, None),
        KeyBinding::new("ctrl-shift-b", ToggleRightPanel, None),
        KeyBinding::new("cmd-shift-b", ToggleRightPanel, None),
        KeyBinding::new("ctrl-j", ToggleTerminal, None),
        KeyBinding::new("cmd-j", ToggleTerminal, None),
        KeyBinding::new("ctrl-`", ToggleTerminal, None),
        KeyBinding::new("cmd-`", ToggleTerminal, None),
        KeyBinding::new("ctrl-,", OpenSettings, None),
        KeyBinding::new("cmd-,", OpenSettings, None),
        KeyBinding::new("ctrl-f", FindInView, None),
        KeyBinding::new("cmd-f", FindInView, None),
        KeyBinding::new("ctrl-c", CopySelection, None),
        KeyBinding::new("cmd-c", CopySelection, None),
        KeyBinding::new("ctrl-=", ZoomIn, None),
        KeyBinding::new("ctrl-+", ZoomIn, None),
        KeyBinding::new("ctrl-shift-=", ZoomIn, None),
        KeyBinding::new("cmd-=", ZoomIn, None),
        KeyBinding::new("cmd-+", ZoomIn, None),
        KeyBinding::new("ctrl--", ZoomOut, None),
        KeyBinding::new("cmd--", ZoomOut, None),
        KeyBinding::new("ctrl-0", ZoomReset, None),
        KeyBinding::new("cmd-0", ZoomReset, None),
        KeyBinding::new("escape", EscapeKey, None),
        KeyBinding::new("alt-1", PickAskOpt1, None),
        KeyBinding::new("alt-2", PickAskOpt2, None),
        KeyBinding::new("alt-3", PickAskOpt3, None),
        KeyBinding::new("alt-4", PickAskOpt4, None),
    ]);
}

pub(crate) struct FolkRoot {
    pub(crate) app: FolkApp,
    pub(crate) focus_handle: FocusHandle,
    pub(crate) started_at: Instant,
    pub(crate) dragging_sidebar: bool,
    pub(crate) dragging_rp: bool,
    pub(crate) dragging_terminal: bool,
    pub(crate) dragging_widget: Option<WidgetDrag>,
    pub(crate) dragging_scrollbar: Option<(ScrollbarTarget, f32)>,
    pub(crate) terminal_focus_handle: FocusHandle,
    pub(crate) terminal_focused_flag: bool,
    pub(crate) terminal_pending_size: Rc<Cell<Option<(u16, u16)>>>,
    pub(crate) terminal_grid_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(crate) terminal_cell_metrics: Rc<Cell<(f32, f32)>>,
    pub(crate) floating_widget_bounds: HashMap<String, Rc<Cell<Option<Bounds<Pixels>>>>>,
    pub(crate) floating_widget_scrolls: HashMap<String, ScrollHandle>,
    pub(crate) smooth_scrolls: HashMap<ScrollbarTarget, SmoothScrollState>,
    pub(crate) inline_scroll_regions: Rc<RefCell<Vec<Hitbox>>>,
    pub(crate) text_selection: TextSelectionHandle,
    pub(crate) minimap_hover: Option<usize>,
    pub(crate) minimap_rail_hovered: bool,
    pub(crate) minimap_cache_sig: (usize, usize, u64),
    pub(crate) minimap_cache_turns: Vec<MinimapTurn>,
    pub(crate) last_vw: f32,
    pub(crate) last_vh: f32,
    last_focus_overlay: u8,

    // Exact trigger-button bounds captured on prepaint for anchored popovers
    pub(crate) loop_btn_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(crate) model_btn_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(crate) picker_btn_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(crate) oracle_btn_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,

    // Scroll handles
    pub(crate) scroll_slashes: ScrollHandle,
    pub(crate) scroll_sidebar: ScrollHandle,
    pub(crate) scroll_transcript: ScrollHandle,
    pub(crate) transcript_layout: Option<(Pixels, Pixels, bool, Option<PathBuf>)>,
    pub(crate) transcript_row_keys: Vec<u64>,
    #[cfg(test)]
    pub(crate) transcript_spacers: usize,
    pub(crate) scroll_rp: ScrollHandle,
    pub(crate) scroll_rp_changes: ScrollHandle,
    pub(crate) scroll_rp_files: UniformListScrollHandle,
    pub(crate) scroll_file: UniformListScrollHandle,
    file_scroll_path: Option<PathBuf>,
    pub(crate) scroll_settings: ScrollHandle,
    pub(crate) scroll_oracle_picker: ScrollHandle,
    pub(crate) scroll_palette: ScrollHandle,
    pub(crate) scroll_attach_picker: ScrollHandle,
    pub(crate) scroll_picker: ScrollHandle,
    pub(crate) scroll_model_models: ScrollHandle,
    pub(crate) scroll_model_presets: ScrollHandle,

    // Synchronized GPUI text inputs
    pub(crate) composer_input: Entity<TextInput>,
    pub(crate) sidebar_search: Entity<TextInput>,
    pub(crate) thread_find_input: Entity<TextInput>,
    pub(crate) picker_input: Entity<TextInput>,
    pub(crate) rp_files_filter: Entity<TextInput>,
    pub(crate) file_search_input: Entity<TextInput>,
    pub(crate) palette_input: Entity<TextInput>,
    pub(crate) attach_picker_input: Entity<TextInput>,
    pub(crate) add_project_input: Entity<TextInput>,
    pub(crate) rename_input: Entity<TextInput>,
    pub(crate) commit_msg_input: Entity<TextInput>,
    pub(crate) goal_obj_input: Entity<TextInput>,
    pub(crate) goal_check_input: Entity<TextInput>,
    pub(crate) widget_agent_input: Entity<TextInput>,
    pub(crate) we_name_input: Entity<TextInput>,
    pub(crate) we_spec_input: Entity<TextInput>,
    pub(crate) we_cmd_input: Entity<TextInput>,
    pub(crate) settings_search_input: Entity<TextInput>,
    pub(crate) set_base_url: Entity<TextInput>,
    pub(crate) set_model: Entity<TextInput>,
    pub(crate) set_api_key: Entity<TextInput>,
    pub(crate) set_max_tokens: Entity<TextInput>,
    pub(crate) set_max_turns: Entity<TextInput>,
    pub(crate) set_temperature: Entity<TextInput>,
    pub(crate) set_compact_threshold: Entity<TextInput>,
    pub(crate) set_oracle_agent: Entity<TextInput>,
    pub(crate) set_oracle_max_calls: Entity<TextInput>,
    pub(crate) set_oracle_filter: Entity<TextInput>,
    pub(crate) set_search_url: Entity<TextInput>,
    pub(crate) set_search_key: Entity<TextInput>,
    pub(crate) set_project_verify: Entity<TextInput>,

    _subs: Vec<Subscription>,
}

impl FolkRoot {
    pub(crate) fn from_app(app: FolkApp, cx: &mut Context<Self>) -> Self {
        set_active_theme(app.theme_ui.active_theme);
        set_ui_scale(app.theme_ui.ui_scale);
        let focus_handle = cx.focus_handle();
        let terminal_focus_handle = cx.focus_handle();

        let composer_input = cx.new(|cx| {
            TextInput::multi_line("Ask anything…", 1, 8, cx).with_font_size(T_PROSE)
        });
        let sidebar_search = cx.new(|cx| TextInput::single_line("Search threads…", cx));
        let thread_find_input = cx.new(|cx| TextInput::single_line("Find in thread…", cx));
        let picker_input = cx.new(|cx| TextInput::single_line("Filter projects…", cx));
        let rp_files_filter = cx.new(|cx| TextInput::single_line("Filter files…", cx));
        let file_search_input = cx.new(|cx| TextInput::single_line("Find in file…", cx));
        let palette_input = cx.new(|cx| TextInput::single_line("Type a command or thread…", cx));
        let attach_picker_input = cx.new(|cx| {
            let mut inp = TextInput::single_line("Filter files or paste a path…", cx);
            inp.set_intercept_nav(true);
            inp
        });
        let add_project_input = cx.new(|cx| TextInput::single_line("/path/to/project", cx));
        let rename_input = cx.new(|cx| TextInput::single_line("Thread title", cx));
        let commit_msg_input = cx.new(|cx| {
            TextInput::multi_line("Commit message…", 3, 6, cx).with_enter_submits(false)
        });
        let goal_obj_input = cx.new(|cx| {
            TextInput::multi_line("What should Folk build, refactor, or fix and verify?", 4, 8, cx)
                .with_enter_submits(false)
        });
        let goal_check_input = cx.new(|cx| {
            TextInput::single_line("Optional check command (e.g. cargo test)", cx)
                .with_monospace(true)
        });
        let widget_agent_input = cx.new(|cx| {
            TextInput::multi_line("Describe the widget to build or edit…", 4, 8, cx)
                .with_enter_submits(false)
        });
        let we_name_input = cx.new(|cx| TextInput::single_line("Widget name", cx));
        let we_spec_input = cx.new(|cx| {
            TextInput::multi_line("Layout JSON or path…", 5, 8, cx)
                .with_monospace(true)
                .with_enter_submits(false)
        });
        let we_cmd_input =
            cx.new(|cx| TextInput::single_line("Live data JSON command…", cx).with_monospace(true));
        let settings_search_input = cx.new(|cx| TextInput::single_line("Search settings…", cx));
        let set_base_url = cx.new(|cx| TextInput::single_line("http://127.0.0.1:8082/v1", cx));
        let set_model = cx.new(|cx| TextInput::single_line("Model ID", cx));
        let set_api_key = cx.new(|cx| TextInput::single_line("Optional API key", cx).with_masked(true));
        let set_max_tokens = cx.new(|cx| TextInput::single_line("16384", cx));
        let set_max_turns =
            cx.new(|cx| TextInput::single_line(folk::agent::DEFAULT_MAX_TURNS.to_string(), cx));
        let set_temperature = cx.new(|cx| TextInput::single_line("0.2", cx));
        let set_compact_threshold = cx.new(|cx| TextInput::single_line("0", cx));
        let set_oracle_agent = cx.new(|cx| TextInput::single_line("plan", cx));
        let set_oracle_max_calls = cx.new(|cx| TextInput::single_line("3", cx));
        let set_oracle_filter =
            cx.new(|cx| TextInput::single_line("Filter models or type provider/model…", cx));
        let set_search_url = cx.new(|cx| TextInput::single_line("http://127.0.0.1:8888", cx));
        let set_search_key = cx.new(|cx| TextInput::single_line("API key", cx).with_masked(true));
        let set_project_verify =
            cx.new(|cx| TextInput::single_line("cargo test", cx).with_monospace(true));

        let mut subs = Vec::new();

        // Composer events (doubles as custom-answer input while a structured question is pending)
        subs.push(cx.subscribe(&composer_input, |this, _, ev: &TextInputEvent, cx| {
            match ev {
                TextInputEvent::Change(txt) => {
                    if this.app.has_pending_question() {
                        this.app.set_pending_question_custom_answer(txt.clone());
                    } else {
                        this.app.composer.input = txt.clone();
                        this.app.composer.popup_dismissed_for = None;
                        this.app.sync_active_draft_text();
                    }
                    cx.notify();
                }
                TextInputEvent::Submit => {
                    if this.app.has_pending_question() {
                        let _ = this.app.submit_pending_question();
                    } else {
                        this.handle_composer_submit(false);
                    }
                    cx.notify();
                }
                TextInputEvent::SubmitSecondary => {
                    if this.app.has_pending_question() {
                        let _ = this.app.submit_pending_question();
                    } else {
                        this.handle_composer_submit(true);
                    }
                    cx.notify();
                }
                TextInputEvent::Escape => {
                    if this.app.handle_escape() {
                        cx.notify();
                    }
                }
                TextInputEvent::Up => {
                    let sl = this.active_slash_matches();
                    if !sl.is_empty() {
                        let sel = this.app.composer.slash_sel.min(sl.len() - 1);
                        this.app.composer.slash_sel = if sel == 0 { sl.len() - 1 } else { sel - 1 };
                        this.scroll_slashes.scroll_to_item(this.app.composer.slash_sel);
                        cx.notify();
                    } else {
                        let mn = this.active_mention_matches();
                        if !mn.is_empty() {
                            let sel = this.app.composer.mention_sel.min(mn.len() - 1);
                            this.app.composer.mention_sel =
                                if sel == 0 { mn.len() - 1 } else { sel - 1 };
                            cx.notify();
                        }
                    }
                }
                TextInputEvent::Down => {
                    let sl = this.active_slash_matches();
                    if !sl.is_empty() {
                        let sel = this.app.composer.slash_sel.min(sl.len() - 1);
                        this.app.composer.slash_sel = (sel + 1) % sl.len();
                        this.scroll_slashes.scroll_to_item(this.app.composer.slash_sel);
                        cx.notify();
                    } else {
                        let mn = this.active_mention_matches();
                        if !mn.is_empty() {
                            let sel = this.app.composer.mention_sel.min(mn.len() - 1);
                            this.app.composer.mention_sel = (sel + 1) % mn.len();
                            cx.notify();
                        }
                    }
                }
                TextInputEvent::Tab => {
                    let sl = this.active_slash_matches();
                    if !sl.is_empty() {
                        let sel = this.app.composer.slash_sel.min(sl.len() - 1);
                        let cmd = sl[sel].0.clone();
                        this.apply_picked_slash(&cmd, false);
                        cx.notify();
                    } else {
                        let mn = this.active_mention_matches();
                        if !mn.is_empty() {
                            let sel = this.app.composer.mention_sel.min(mn.len() - 1);
                            let rel = mn[sel].clone();
                            this.apply_picked_mention(&rel);
                            cx.notify();
                        }
                    }
                }
                TextInputEvent::PasteImage(bytes) => {
                    this.app.paste_image_bytes(bytes.clone());
                    cx.notify();
                }
                TextInputEvent::PasteFallback => {
                    this.app.paste_clipboard_image();
                    cx.notify();
                }
            }
        }));

        // Command Palette keyboard navigation (Up/Down/Enter/Escape)
        subs.push(cx.subscribe(&palette_input, |this, _, ev: &TextInputEvent, cx| {
            match ev {
                TextInputEvent::Change(s) => {
                    this.app.palette.query = s.clone();
                    this.app.palette.sel = 0;
                    cx.notify();
                }
                TextInputEvent::Up => {
                    let len = this.filtered_palette_entries().len();
                    if len > 0 {
                        let cur = this.app.palette.sel.min(len - 1);
                        this.app.palette.sel = if cur == 0 { len - 1 } else { cur - 1 };
                        cx.notify();
                    }
                }
                TextInputEvent::Down => {
                    let len = this.filtered_palette_entries().len();
                    if len > 0 {
                        let cur = this.app.palette.sel.min(len - 1);
                        this.app.palette.sel = (cur + 1) % len;
                        cx.notify();
                    }
                }
                TextInputEvent::Submit => {
                    let entries = this.filtered_palette_entries();
                    if !entries.is_empty() {
                        let idx = this.app.palette.sel.min(entries.len() - 1);
                        let act = entries[idx].3.clone();
                        let vw = this.last_vw;
                        this.run_palette_action(act, vw);
                        cx.notify();
                    }
                }
                TextInputEvent::Escape => {
                    if this.app.handle_escape() {
                        cx.notify();
                    }
                }
                _ => {}
            }
        }));

        // Project Picker keyboard navigation (Up/Down/Enter/Escape)
        subs.push(cx.subscribe(&picker_input, |this, _, ev: &TextInputEvent, cx| {
            match ev {
                TextInputEvent::Change(s) => {
                    this.app.picker.query = s.clone();
                    this.app.picker.sel = (!s.trim().is_empty()).then_some(0);
                    cx.notify();
                }
                TextInputEvent::Up => {
                    let len = this.filtered_picker_entries().len();
                    if len > 0 {
                        this.app.picker.sel = Some(match this.app.picker.sel {
                            None | Some(0) => len - 1,
                            Some(cur) => cur.min(len - 1) - 1,
                        });
                        cx.notify();
                    }
                }
                TextInputEvent::Down => {
                    let len = this.filtered_picker_entries().len();
                    if len > 0 {
                        this.app.picker.sel = Some(match this.app.picker.sel {
                            None => 0,
                            Some(cur) => (cur.min(len - 1) + 1) % len,
                        });
                        cx.notify();
                    }
                }
                TextInputEvent::Submit => {
                    let entries = this.filtered_picker_entries();
                    if !entries.is_empty() {
                        let idx = this.app.picker.sel.unwrap_or(0).min(entries.len() - 1);
                        let chosen = entries[idx].clone();
                        this.app.picker.open = false;
                        this.app.picker.sel = None;
                        match chosen {
                            PickerEntry::NoProject => {
                                let _ = this.app.open_new_no_project_thread();
                            }
                            PickerEntry::Project(p) => {
                                let _ = this.app.open_new_thread(&p);
                            }
                        }
                        cx.notify();
                    }
                }
                TextInputEvent::Escape => {
                    if this.app.handle_escape() {
                        cx.notify();
                    }
                }
                _ => {}
            }
        }));

        // Add Project modal keyboard navigation (Up/Down/Tab/Enter/Escape)
        subs.push(cx.subscribe(&add_project_input, |this, _, ev: &TextInputEvent, cx| {
            match ev {
                TextInputEvent::Change(s) => {
                    this.app.add_project.field = s.clone();
                    this.app.add_project.error.clear();
                    this.app.add_project.tried_submit = false;
                    this.app.add_project.sel = None;
                    cx.notify();
                }
                TextInputEvent::Up => {
                    this.app.refresh_add_project_suggestions();
                    let len = this.app.add_project.suggestions.len().min(8);
                    if len > 0 {
                        this.app.add_project.sel = Some(match this.app.add_project.sel {
                            Some(0) | None => len - 1,
                            Some(i) => i - 1,
                        });
                        cx.notify();
                    }
                }
                TextInputEvent::Down => {
                    this.app.refresh_add_project_suggestions();
                    let len = this.app.add_project.suggestions.len().min(8);
                    if len > 0 {
                        this.app.add_project.sel = Some(match this.app.add_project.sel {
                            None => 0,
                            Some(i) => (i + 1) % len,
                        });
                        cx.notify();
                    }
                }
                TextInputEvent::Tab => {
                    this.app.refresh_add_project_suggestions();
                    let idx = this.app.add_project.sel.unwrap_or(0);
                    if let Some(comp) = this
                        .app
                        .add_project
                        .suggestions
                        .get(idx)
                        .map(|s| s.complete.clone())
                    {
                        this.app.complete_add_project_path(&comp);
                        cx.notify();
                    }
                }
                TextInputEvent::Submit => {
                    if let Some(idx) = this.app.add_project.sel {
                        if let Some(comp) = this
                            .app
                            .add_project
                            .suggestions
                            .get(idx)
                            .map(|s| s.complete.clone())
                        {
                            this.app.complete_add_project_path(&comp);
                            cx.notify();
                            return;
                        }
                    }
                    this.app.submit_add_project();
                    cx.notify();
                }
                TextInputEvent::Escape => {
                    if this.app.handle_escape() {
                        cx.notify();
                    }
                }
                _ => {}
            }
        }));

        // In-app multi-select Attachment Picker modal
        subs.push(cx.subscribe(&attach_picker_input, |this, _, ev: &TextInputEvent, cx| {
            match ev {
                TextInputEvent::Change(s) => {
                    this.app.attach_picker.query = s.clone();
                    this.app.attach_picker.sel = 0;
                    cx.notify();
                }
                TextInputEvent::Up => {
                    if this.app.attach_picker.sel > 0 {
                        this.app.attach_picker.sel -= 1;
                        this.scroll_attach_picker_to_sel();
                        cx.notify();
                    }
                }
                TextInputEvent::Down => {
                    let count = this.app.attach_picker_rows().len();
                    if this.app.attach_picker.sel + 1 < count {
                        this.app.attach_picker.sel += 1;
                        this.scroll_attach_picker_to_sel();
                        cx.notify();
                    }
                }
                TextInputEvent::Tab => {
                    this.activate_attach_picker_selection(true);
                    cx.notify();
                }
                TextInputEvent::Submit => {
                    this.activate_attach_picker_selection(false);
                    cx.notify();
                }
                TextInputEvent::Escape => {
                    if this.app.handle_escape() {
                        cx.notify();
                    }
                }
                _ => {}
            }
        }));

        // Rename Thread modal (Enter saves, Escape cancels)
        subs.push(cx.subscribe(&rename_input, |this, _, ev: &TextInputEvent, cx| {
            match ev {
                TextInputEvent::Change(s) => {
                    this.app.dialogs.rename_text = s.clone();
                    cx.notify();
                }
                TextInputEvent::Submit => {
                    this.submit_rename_modal();
                    cx.notify();
                }
                TextInputEvent::Escape => {
                    if this.app.handle_escape() {
                        cx.notify();
                    }
                }
                _ => {}
            }
        }));

        // File Viewer search input (Enter jumps to next match, Escape closes search)
        subs.push(cx.subscribe(&file_search_input, |this, _, ev: &TextInputEvent, cx| {
            match ev {
                TextInputEvent::Change(s) => {
                    if let Some(fv) = this.app.open_file.as_mut() {
                        fv.search_query = s.clone();
                        fv.search_idx = 0;
                        fv.search_cache = None;
                        fv.search_scroll_to = true;
                    }
                    cx.notify();
                }
                TextInputEvent::Submit => {
                    if let Some(fv) = this.app.open_file.as_mut() {
                        if let Some((_, _, _, ref dlines, _, _)) = fv.wrapped_cache {
                            let hits = search_match_rows(dlines, &fv.search_query);
                            if !hits.is_empty() {
                                fv.search_idx = (fv.search_idx + 1) % hits.len();
                                fv.search_scroll_to = true;
                            }
                        }
                    }
                    cx.notify();
                }
                TextInputEvent::Escape => {
                    if this.app.handle_escape() {
                        cx.notify();
                    }
                }
                _ => {}
            }
        }));

        // Goal / Commit / Widget modals (Ctrl+Enter submits, Escape cancels)
        subs.push(cx.subscribe(&commit_msg_input, |this, _, ev: &TextInputEvent, cx| {
            match ev {
                TextInputEvent::Change(s) => {
                    this.app.commit.message = s.clone();
                    cx.notify();
                }
                TextInputEvent::SubmitSecondary => {
                    this.app.execute_git_commit();
                    cx.notify();
                }
                TextInputEvent::Escape => {
                    if this.app.handle_escape() {
                        cx.notify();
                    }
                }
                _ => {}
            }
        }));
        subs.push(cx.subscribe(&goal_obj_input, |this, _, ev: &TextInputEvent, cx| {
            match ev {
                TextInputEvent::Change(s) => {
                    if let Some(g) = this.app.dialogs.goal_modal.as_mut() {
                        g.objective = s.clone();
                        g.error = None;
                    }
                    cx.notify();
                }
                TextInputEvent::SubmitSecondary => {
                    this.app.submit_goal_modal();
                    cx.notify();
                }
                TextInputEvent::Escape => {
                    if this.app.handle_escape() {
                        cx.notify();
                    }
                }
                _ => {}
            }
        }));
        subs.push(cx.subscribe(&goal_check_input, |this, _, ev: &TextInputEvent, cx| {
            match ev {
                TextInputEvent::Change(s) => {
                    if let Some(g) = this.app.dialogs.goal_modal.as_mut() {
                        g.check_cmd = s.clone();
                    }
                    cx.notify();
                }
                TextInputEvent::Submit | TextInputEvent::SubmitSecondary => {
                    this.app.submit_goal_modal();
                    cx.notify();
                }
                TextInputEvent::Escape => {
                    if this.app.handle_escape() {
                        cx.notify();
                    }
                }
                _ => {}
            }
        }));
        subs.push(cx.subscribe(&widget_agent_input, |this, _, ev: &TextInputEvent, cx| {
            match ev {
                TextInputEvent::Change(s) => {
                    if let Some(w) = this.app.dialogs.widget_agent_request.as_mut() {
                        w.instructions = s.clone();
                        w.error = None;
                    }
                    cx.notify();
                }
                TextInputEvent::SubmitSecondary => {
                    this.app.submit_widget_agent_request();
                    cx.notify();
                }
                TextInputEvent::Escape => {
                    if this.app.handle_escape() {
                        cx.notify();
                    }
                }
                _ => {}
            }
        }));

        // Widget Editor fields (Ctrl+Enter saves, Escape cancels)
        macro_rules! bind_we_field {
            ($ent:expr, |$this:ident, $s:ident| $body:expr) => {
                subs.push(cx.subscribe(&$ent, |$this, _, ev: &TextInputEvent, cx| {
                    match ev {
                        TextInputEvent::Change($s) => {
                            $body;
                            cx.notify();
                        }
                        TextInputEvent::SubmitSecondary => {
                            match $this.app.save_widget_definition() {
                                Ok(()) => {
                                    $this.app.close_widget_modal();
                                    $this.app.toast("Widget saved", false);
                                }
                                Err(e) => $this.app.widget_editor.error = e,
                            }
                            cx.notify();
                        }
                        TextInputEvent::Escape => {
                            if $this.app.handle_escape() {
                                cx.notify();
                            }
                        }
                        _ => {}
                    }
                }));
            };
        }
        bind_we_field!(we_name_input, |this, s| {
            this.app.widget_editor.name = s.clone();
            this.app.widget_editor.error.clear();
        });
        bind_we_field!(we_spec_input, |this, s| {
            this.app.widget_editor.spec = s.clone();
            this.app.widget_editor.error.clear();
        });
        bind_we_field!(we_cmd_input, |this, s| {
            this.app.widget_editor.command = s.clone();
            this.app.widget_editor.error.clear();
        });

        // Search / filter fields (Escape always cascades cleanly)
        macro_rules! bind_filter {
            ($ent:expr, |$this:ident, $s:ident| $body:expr) => {
                subs.push(cx.subscribe(&$ent, |$this, _, ev: &TextInputEvent, cx| {
                    match ev {
                        TextInputEvent::Change($s) => {
                            $body;
                            cx.notify();
                        }
                        TextInputEvent::Escape => {
                            if $this.app.handle_escape() {
                                cx.notify();
                            }
                        }
                        _ => {}
                    }
                }));
            };
        }
        bind_filter!(sidebar_search, |this, s| this.app.side.find_text = s.clone());
        bind_filter!(rp_files_filter, |this, s| this.app.rp.files_filter = s.clone());
        bind_filter!(settings_search_input, |this, s| this.app.settings.search = s.clone());

        // Find-in-Thread input (Enter / Down -> next match, Up -> prev match, Escape closes)
        subs.push(cx.subscribe(&thread_find_input, |this, _, ev: &TextInputEvent, cx| {
            match ev {
                TextInputEvent::Change(s) => {
                    this.app.thread_find.query = s.clone();
                    this.app.thread_find.idx = 0;
                    this.app.thread_find.scroll_to = !s.trim().is_empty();
                    cx.notify();
                }
                TextInputEvent::Submit | TextInputEvent::Down => {
                    let count =
                        thread_find_matches(&this.app.lines, &this.app.thread_find.query).len();
                    if count > 0 {
                        this.app.thread_find.idx = (this.app.thread_find.idx + 1) % count;
                        this.app.thread_find.scroll_to = true;
                        cx.notify();
                    }
                }
                TextInputEvent::Up => {
                    let count =
                        thread_find_matches(&this.app.lines, &this.app.thread_find.query).len();
                    if count > 0 {
                        this.app.thread_find.idx = if this.app.thread_find.idx == 0 {
                            count - 1
                        } else {
                            this.app.thread_find.idx - 1
                        };
                        this.app.thread_find.scroll_to = true;
                        cx.notify();
                    }
                }
                TextInputEvent::Escape => {
                    if this.app.handle_escape() {
                        cx.notify();
                    }
                }
                _ => {}
            }
        }));

        // Oracle model picker keyboard navigation (filter + Up/Down/Enter/Escape)
        subs.push(cx.subscribe(&set_oracle_filter, |this, _, ev: &TextInputEvent, cx| {
            match ev {
                TextInputEvent::Change(s) => {
                    this.app.oracle.filter = s.clone();
                    this.app.oracle.picker_sel = 0;
                    cx.notify();
                }
                TextInputEvent::Up => {
                    let (flat, _, _, _) = this.filtered_oracle_picker_entries();
                    if !flat.is_empty() {
                        let cur = this.app.oracle.picker_sel.min(flat.len() - 1);
                        this.app.oracle.picker_sel = if cur == 0 { flat.len() - 1 } else { cur - 1 };
                        cx.notify();
                    }
                }
                TextInputEvent::Down => {
                    let (flat, _, _, _) = this.filtered_oracle_picker_entries();
                    if !flat.is_empty() {
                        let cur = this.app.oracle.picker_sel.min(flat.len() - 1);
                        this.app.oracle.picker_sel = (cur + 1) % flat.len();
                        cx.notify();
                    }
                }
                TextInputEvent::Submit => {
                    let (flat, _, _, _) = this.filtered_oracle_picker_entries();
                    if !flat.is_empty() {
                        let idx = this.app.oracle.picker_sel.min(flat.len() - 1);
                        this.apply_oracle_pick(flat[idx].clone());
                        cx.notify();
                    }
                }
                TextInputEvent::Escape => {
                    if this.app.handle_escape() {
                        cx.notify();
                    }
                }
                _ => {}
            }
        }));

        // Settings form fields (Enter commits immediately, Escape closes/cancels)
        macro_rules! bind_setting {
            ($ent:expr, |$this:ident, $s:ident| $body:expr) => {
                subs.push(cx.subscribe(&$ent, |$this, _, ev: &TextInputEvent, cx| {
                    match ev {
                        TextInputEvent::Change($s) => {
                            $body;
                            cx.notify();
                        }
                        TextInputEvent::Submit => {
                            $this.app.commit_settings_fields();
                            cx.notify();
                        }
                        TextInputEvent::Escape => {
                            if $this.app.handle_escape() {
                                cx.notify();
                            }
                        }
                        _ => {}
                    }
                }));
            };
        }
        bind_setting!(set_base_url, |this, s| this.app.settings.base_url_field = s.clone());
        bind_setting!(set_model, |this, s| this.app.settings.model_field = s.clone());
        bind_setting!(set_api_key, |this, s| this.app.settings.api_key_field = s.clone());
        bind_setting!(set_max_tokens, |this, s| this.app.settings.max_tokens_field = s.clone());
        bind_setting!(set_max_turns, |this, s| this.app.settings.max_turns_field = s.clone());
        bind_setting!(set_temperature, |this, s| this.app.settings.temperature_field = s.clone());
        bind_setting!(set_compact_threshold, |this, s| {
            this.app.settings.compact_threshold_field = s.clone();
        });
        bind_setting!(set_oracle_agent, |this, s| this.app.oracle.agent_field = s.clone());
        bind_setting!(set_oracle_max_calls, |this, s| {
            this.app.oracle.max_calls_field = s.clone();
        });
        bind_setting!(set_search_url, |this, s| this.app.settings.search_url_field = s.clone());
        bind_setting!(set_search_key, |this, s| {
            this.app.settings.search_api_key_field = s.clone();
        });
        bind_setting!(set_project_verify, |this, s| {
            this.app.settings.project_verify_field = s.clone();
        });

        cx.on_release(|this, _| {
            if this.app.composer.drafts_dirty {
                this.app.persist_drafts();
            }
        })
        .detach();

        // Zero-idle-CPU background wakeup loop bridged from std::thread workers via RepaintWake.
        // Coalesces high-frequency streaming token bursts to ~60 Hz (16 ms) while repainting
        // immediately on the first event so interactive latency stays crisp without 200 FPS churn.
        let wake = app.wake.clone();
        cx.spawn(async move |weak, cx| {
            let mut last_paint = Instant::now() - Duration::from_secs(1);
            loop {
                wake.wait().await;
                let since = last_paint.elapsed();
                if since < Duration::from_millis(16) {
                    cx.background_executor()
                        .timer(Duration::from_millis(16) - since)
                        .await;
                }
                let keep = weak
                    .update(cx, |this, cx| {
                        this.app.poll_background();
                        cx.notify();
                    })
                    .is_ok();
                last_paint = Instant::now();
                if !keep {
                    break;
                }
            }
        })
        .detach();

        // Low-frequency housekeeping timer (spinners animate natively on the GPU at display Hz,
        // so this NEVER spins at 30 FPS — only handles elapsed timers, toast expiry, and idle polls).
        cx.spawn(async move |weak, cx| {
            loop {
                let (delay_ms, tick_elapsed) = weak
                    .read_with(cx, |this, _| {
                        let active_run = this.app.active_is_running();
                        let any_run = !this.app.runs.is_empty();
                        if this.app.demo.next_run_at.is_some() {
                            (250u64, true)
                        } else if active_run
                            || !this.app.toasts.is_empty()
                            || this.app.composer.drafts_dirty
                        {
                            (450u64, active_run)
                        } else if any_run {
                            (900u64, false)
                        } else {
                            (1500u64, false)
                        }
                    })
                    .unwrap_or((1500, false));
                cx.background_executor()
                    .timer(Duration::from_millis(delay_ms))
                    .await;
                let keep = weak
                    .update(cx, |this, cx| {
                        let changed = this.app.poll_background();
                        if changed || tick_elapsed {
                            cx.notify();
                        }
                    })
                    .is_ok();
                if !keep {
                    break;
                }
            }
        })
        .detach();

        Self {
            app,
            focus_handle,
            started_at: Instant::now(),
            dragging_sidebar: false,
            dragging_rp: false,
            dragging_terminal: false,
            dragging_widget: None,
            dragging_scrollbar: None,
            terminal_focus_handle,
            terminal_focused_flag: false,
            terminal_pending_size: crate::gui::terminal::view::new_pending_size_cell(),
            terminal_grid_bounds: Rc::new(Cell::new(None)),
            terminal_cell_metrics: Rc::new(Cell::new((8.0, 18.5))),
            floating_widget_bounds: HashMap::new(),
            floating_widget_scrolls: HashMap::new(),
            smooth_scrolls: HashMap::new(),
            inline_scroll_regions: Rc::default(),
            text_selection: Rc::new(RefCell::new(TextSelectionState::default())),
            minimap_hover: None,
            minimap_rail_hovered: false,
            minimap_cache_sig: (0, 0, 0),
            minimap_cache_turns: Vec::new(),
            last_vw: 1400.0,
            last_vh: 900.0,
            last_focus_overlay: 0,
            loop_btn_bounds: Rc::new(Cell::new(None)),
            model_btn_bounds: Rc::new(Cell::new(None)),
            picker_btn_bounds: Rc::new(Cell::new(None)),
            oracle_btn_bounds: Rc::new(Cell::new(None)),
            scroll_slashes: ScrollHandle::new(),
            scroll_sidebar: ScrollHandle::new(),
            scroll_transcript: ScrollHandle::new(),
            transcript_layout: None,
            transcript_row_keys: Vec::new(),
            #[cfg(test)]
            transcript_spacers: 0,
            scroll_rp: ScrollHandle::new(),
            scroll_rp_changes: ScrollHandle::new(),
            scroll_rp_files: UniformListScrollHandle::new(),
            scroll_file: UniformListScrollHandle::new(),
            file_scroll_path: None,
            scroll_settings: ScrollHandle::new(),
            scroll_oracle_picker: ScrollHandle::new(),
            scroll_palette: ScrollHandle::new(),
            scroll_attach_picker: ScrollHandle::new(),
            scroll_picker: ScrollHandle::new(),
            scroll_model_models: ScrollHandle::new(),
            scroll_model_presets: ScrollHandle::new(),
            composer_input,
            sidebar_search,
            thread_find_input,
            picker_input,
            rp_files_filter,
            file_search_input,
            palette_input,
            attach_picker_input,
            add_project_input,
            rename_input,
            commit_msg_input,
            goal_obj_input,
            goal_check_input,
            widget_agent_input,
            we_name_input,
            we_spec_input,
            we_cmd_input,
            settings_search_input,
            set_base_url,
            set_model,
            set_api_key,
            set_max_tokens,
            set_max_turns,
            set_temperature,
            set_compact_threshold,
            set_oracle_agent,
            set_oracle_max_calls,
            set_oracle_filter,
            set_search_url,
            set_search_key,
            set_project_verify,
            _subs: subs,
        }
    }

    pub(crate) fn spinner_phase(&self) -> f32 {
        self.started_at.elapsed().as_secs_f32() * 5.2
    }

    pub(crate) fn text_selection_ctx(&self, t: Theme, cx: &mut Context<Self>) -> SelectableTextCtx {
        self.text_selection_ctx_scoped(0, t, cx)
    }

    pub(crate) fn text_selection_ctx_scoped(
        &self,
        scope: u8,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> SelectableTextCtx {
        let root = cx.entity().clone();
        SelectableTextCtx {
            selection: self.text_selection.clone(),
            focus_handle: self.focus_handle.clone(),
            select_bg: t.select,
            scope,
            on_link: Rc::new(move |url, _window, cx| {
                root.update(cx, |this, cx| {
                    this.open_markdown_link(&url);
                    cx.notify();
                });
            }),
        }
    }

    pub(crate) fn open_markdown_link(&mut self, raw_url: &str) {
        let wd = self.app.cfg.workdir.clone();
        let Some(target) = parse_link_target(raw_url, &wd) else {
            return;
        };
        match target {
            MarkdownLinkTarget::Web(url) => {
                let _ = std::process::Command::new("xdg-open")
                    .arg(&url)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn();
            }
            MarkdownLinkTarget::File { full, rel, line } => {
                if full.is_file() {
                    if let Some(ln) = line {
                        self.app.open_file_view_at_line(&full, &rel, ln);
                    } else {
                        self.app.open_file_view(&full, &rel);
                    }
                } else {
                    self.app.toast(&format!("File not found: {rel}"), true);
                }
            }
        }
    }

    fn active_overlay_focus_kind(&self) -> u8 {
        if self.app.add_project.open {
            1
        } else if self.app.dialogs.rename_target.is_some() {
            2
        } else if self.app.commit.open {
            3
        } else if self.app.dialogs.goal_modal.is_some() {
            4
        } else if self.app.dialogs.widget_agent_request.is_some() {
            5
        } else if self.app.widget_editor.open {
            6
        } else if self.app.palette.open {
            7
        } else if self.app.attach_picker.open {
            11
        } else if self.app.picker.open {
            8
        } else if self.app.thread_find.open {
            9
        } else if self.app.settings.open && self.app.oracle.picker_open {
            10
        } else {
            0
        }
    }

    fn any_inline_text_input_focused(&self, window: &Window, cx: &Context<Self>) -> bool {
        [
            &self.composer_input,
            &self.sidebar_search,
            &self.thread_find_input,
            &self.picker_input,
            &self.rp_files_filter,
            &self.file_search_input,
        ]
        .iter()
        .any(|ent| ent.read(cx).focus_handle(cx).is_focused(window))
    }

    fn sync_text_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sync_one = |ent: &Entity<TextInput>, desired: &str, cx: &mut Context<Self>| {
            if ent.read(cx).text() != desired {
                let s = desired.to_string();
                ent.update(cx, |inp, cx| inp.set_text(s, cx));
            }
        };
        self.app.composer.focused = self.composer_input.read(cx).focus_handle(cx).is_focused(window);
        if let Some((req, _, custom, _)) = self.app.pending_question_snapshot() {
            sync_one(&self.composer_input, &custom, cx);
            let placeholder = if req.options.is_empty() {
                "Type your answer"
            } else {
                "Type your own answer, or leave this blank to use the selected option"
            };
            self.composer_input
                .update(cx, |inp, cx| inp.set_placeholder(placeholder, cx));
        } else {
            sync_one(&self.composer_input, &self.app.composer.input, cx);
            self.composer_input
                .update(cx, |inp, cx| inp.set_placeholder("Ask anything…", cx));
        }
        let intercept = self.app.composer_popup_active();
        self.composer_input
            .update(cx, |inp, _| inp.set_intercept_nav(intercept));
        if self.app.composer.cursor_end {
            self.app.composer.cursor_end = false;
            self.composer_input
                .update(cx, |inp, cx| inp.set_cursor_end(cx));
        }
        sync_one(&self.sidebar_search, &self.app.side.find_text, cx);
        sync_one(&self.thread_find_input, &self.app.thread_find.query, cx);
        sync_one(&self.picker_input, &self.app.picker.query, cx);
        sync_one(&self.rp_files_filter, &self.app.rp.files_filter, cx);
        if let Some(fv) = self.app.open_file.as_ref() {
            sync_one(&self.file_search_input, &fv.search_query, cx);
        }
        sync_one(&self.palette_input, &self.app.palette.query, cx);
        sync_one(&self.attach_picker_input, &self.app.attach_picker.query, cx);
        sync_one(&self.add_project_input, &self.app.add_project.field, cx);
        sync_one(&self.rename_input, &self.app.dialogs.rename_text, cx);
        sync_one(&self.commit_msg_input, &self.app.commit.message, cx);
        if let Some(g) = self.app.dialogs.goal_modal.as_ref() {
            sync_one(&self.goal_obj_input, &g.objective, cx);
            sync_one(&self.goal_check_input, &g.check_cmd, cx);
        }
        if let Some(w) = self.app.dialogs.widget_agent_request.as_ref() {
            sync_one(&self.widget_agent_input, &w.instructions, cx);
        }
        sync_one(&self.we_name_input, &self.app.widget_editor.name, cx);
        sync_one(&self.we_spec_input, &self.app.widget_editor.spec, cx);
        sync_one(&self.we_cmd_input, &self.app.widget_editor.command, cx);
        sync_one(&self.settings_search_input, &self.app.settings.search, cx);
        sync_one(&self.set_base_url, &self.app.settings.base_url_field, cx);
        sync_one(&self.set_model, &self.app.settings.model_field, cx);
        sync_one(&self.set_api_key, &self.app.settings.api_key_field, cx);
        sync_one(&self.set_max_tokens, &self.app.settings.max_tokens_field, cx);
        sync_one(&self.set_max_turns, &self.app.settings.max_turns_field, cx);
        sync_one(&self.set_temperature, &self.app.settings.temperature_field, cx);
        sync_one(
            &self.set_compact_threshold,
            &self.app.settings.compact_threshold_field,
            cx,
        );
        sync_one(&self.set_oracle_agent, &self.app.oracle.agent_field, cx);
        sync_one(&self.set_oracle_max_calls, &self.app.oracle.max_calls_field, cx);
        sync_one(&self.set_oracle_filter, &self.app.oracle.filter, cx);
        sync_one(&self.set_search_url, &self.app.settings.search_url_field, cx);
        sync_one(&self.set_search_key, &self.app.settings.search_api_key_field, cx);
        sync_one(
            &self.set_project_verify,
            &self.app.settings.project_verify_field,
            cx,
        );

        // Auto-focus primary input whenever a modal/popover opens from any trigger (click, palette, slash cmd)
        let cur_overlay = self.active_overlay_focus_kind();
        if cur_overlay != self.last_focus_overlay {
            self.last_focus_overlay = cur_overlay;
            let target = match cur_overlay {
                1 => Some(&self.add_project_input),
                2 => Some(&self.rename_input),
                3 => Some(&self.commit_msg_input),
                4 => Some(&self.goal_obj_input),
                5 => Some(&self.widget_agent_input),
                6 => Some(&self.we_name_input),
                7 => Some(&self.palette_input),
                8 => Some(&self.picker_input),
                9 => Some(&self.thread_find_input),
                10 => Some(&self.set_oracle_filter),
                11 => Some(&self.attach_picker_input),
                _ => None,
            };
            if let Some(ent) = target {
                if cur_overlay == 2 {
                    let txt = self.app.dialogs.rename_text.clone();
                    ent.update(cx, |inp, cx| inp.set_text_and_select_all(txt, cx));
                }
                let fh = ent.read(cx).focus_handle(cx);
                window.focus(&fh, cx);
            }
        }
        self.terminal_focused_flag = self.terminal_focused(window);
        if self.app.terminal.want_focus && !self.app.has_any_modal() && !self.app.picker.open {
            self.app.terminal.want_focus = false;
            window.focus(&self.terminal_focus_handle, cx);
            self.terminal_focused_flag = self.terminal_focused(window);
        }
        if self.app.composer.want_focus
            && !self.app.has_any_modal()
            && !self.app.picker.open
            && self.app.open_file.is_none()
        {
            self.app.composer.want_focus = false;
            let fh = self.composer_input.read(cx).focus_handle(cx);
            window.focus(&fh, cx);
        }
    }

    fn forward_pty_if_focused(&mut self, window: &Window, bytes: &[u8]) -> bool {
        if !self.terminal_focused(window) || self.app.has_any_modal() {
            return false;
        }
        let k = self.app.active_terminal_key();
        let wrote = self
            .app
            .terminal
            .entry(&k)
            .and_then(|e| e.session.as_ref())
            .is_some_and(|s| {
                let _ = s.write_bytes(bytes);
                true
            });
        if wrote {
            self.app.terminal.selection = None;
        }
        wrote
    }
}

impl Render for FolkRoot {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.inline_scroll_regions.borrow_mut().clear();
        self.text_selection.borrow_mut().begin_frame();
        self.app.was_focused = window.is_window_active();
        self.app.poll_background();
        let open_path = self.app.open_file.as_ref().map(|file| &file.path);
        if self.file_scroll_path.as_ref() != open_path {
            self.file_scroll_path = open_path.cloned();
            self.scroll_file = UniformListScrollHandle::new();
            self.cancel_smooth_scroll(ScrollbarTarget::FileViewer);
            if self
                .dragging_scrollbar
                .is_some_and(|(target, _)| target == ScrollbarTarget::FileViewer)
            {
                self.dragging_scrollbar = None;
            }
        }
        self.step_smooth_scrolls(window);
        let t = self.app.theme_ui.active_theme;
        let scale = self.app.theme_ui.ui_scale.clamp(0.85, 1.5);
        set_active_theme(t);
        set_ui_scale(scale);
        window.set_rem_size(gpui::px(16.0 * scale));
        self.sync_text_inputs(window, cx);

        if let Some(title) = self.app.desired_window_title() {
            window.set_window_title(&title);
        }

        // Convert logical window viewport into design-pixel units so responsive breakpoints,
        // panels, popovers, and modals stay proportional at every UI scale (85%..150%).
        let vp = window.viewport_size();
        let vw: f32 = f32::from(vp.width) / scale;
        let vh: f32 = f32::from(vp.height) / scale;
        self.last_vw = vw;
        self.last_vh = vh;
        let (rp_shown, rp_lo, rp_hi, rp_want) = self.app.rp_layout(vw);
        let side_w = self.app.sidebar_width(vw);
        let center_w = (vw - side_w - if rp_shown { rp_want } else { 0.0 }).max(240.0);
        let show_empty = self.app.open_file.is_none()
            && self.app.lines.is_empty()
            && !self.app.active_is_running();

        // Main center column: Header + (FileViewer OR EmptyState OR Transcript + Dock)
        let mut center = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(t.bg)
            .flex()
            .flex_col()
            .child(self.render_header(rp_shown, vw, t, cx));

        if self.app.open_file.is_some() || show_empty {
            self.transcript_layout = None;
        }
        if self.app.open_file.is_some() {
            center = center.child(self.render_file_viewer(t, cx));
        } else if show_empty {
            center = center.child(self.render_empty_state(vw, t, cx));
        } else {
            center = center
                .child(self.render_transcript(vw, center_w, t, cx))
                .child(self.render_dock(vw, center_w, t, cx));
        }
        if let Some(term_drawer) = self.render_terminal_drawer(vh, t, cx) {
            center = center.child(term_drawer);
        }

        let mut root = div()
            .id("folk-root")
            .track_focus(&self.focus_handle)
            .size_full()
            .relative()
            .bg(t.bg)
            .text_color(t.ink)
            .font_family(UI_FONT)
            .flex()
            .flex_row()
            .on_action(cx.listener(|this, _: &OpenPalette, window, cx| {
                if this.forward_pty_if_focused(window, b"\x0b") {
                    cx.notify();
                    return;
                }
                if !this.app.has_any_modal() || this.app.palette.open {
                    this.app.close_all_popups();
                    this.app.palette.open = !this.app.palette.open;
                    this.app.palette.query.clear();
                    this.app.palette.sel = 0;
                    if this.app.palette.open {
                        let fh = this.palette_input.read(cx).focus_handle(cx);
                        window.focus(&fh, cx);
                    } else {
                        this.app.composer.want_focus = true;
                    }
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &NewThread, window, cx| {
                if this.forward_pty_if_focused(window, b"\x0e") {
                    cx.notify();
                    return;
                }
                if !this.app.has_any_modal() {
                    if this.app.no_project_active || this.app.projects.is_empty() {
                        let _ = this.app.open_new_no_project_thread();
                    } else {
                        let p = FolkApp::canonical_project_key(&this.app.cfg.workdir);
                        let _ = this.app.open_new_thread(&p);
                    }
                    cx.notify();
                }
            }))
            .on_action(cx.listener(move |this, _: &ToggleSidebar, window, cx| {
                if this.forward_pty_if_focused(window, b"\x02") {
                    cx.notify();
                    return;
                }
                if !this.app.has_any_modal() {
                    this.app.toggle_project_sidebar(vw);
                    cx.notify();
                }
            }))
            .on_action(cx.listener(move |this, _: &ToggleRightPanel, _, cx| {
                if !this.app.has_any_modal() {
                    this.app.toggle_workspace_panel(vw);
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleTerminal, _, cx| {
                if !this.app.has_any_modal() {
                    this.app.toggle_terminal();
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &OpenSettings, _, cx| {
                if !this.app.has_any_modal() || this.app.settings.open {
                    if this.app.settings.open {
                        this.app.close_settings();
                    } else {
                        this.app.open_settings();
                    }
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &FindInView, window, cx| {
                if this.forward_pty_if_focused(window, b"\x06") {
                    cx.notify();
                    return;
                }
                if this.app.settings.open {
                    let fh = this.settings_search_input.read(cx).focus_handle(cx);
                    window.focus(&fh, cx);
                } else if !this.app.has_any_modal() {
                    if let Some(fv) = this.app.open_file.as_mut() {
                        fv.search_open = true;
                        let fh = this.file_search_input.read(cx).focus_handle(cx);
                        window.focus(&fh, cx);
                    } else if !this.app.lines.is_empty() {
                        this.app.thread_find.open = true;
                        let fh = this.thread_find_input.read(cx).focus_handle(cx);
                        window.focus(&fh, cx);
                    }
                }
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &CopySelection, window, cx| {
                if this.terminal_focused(window) && !this.app.has_any_modal() {
                    let k = this.app.active_terminal_key();
                    if let Some(sel) = this.app.terminal.selection.take() {
                        if sel.anchor != sel.head {
                            if let Some(s) = this
                                .app
                                .terminal
                                .entry(&k)
                                .and_then(|e| e.session.as_ref())
                            {
                                let txt = s.extract_selection(sel.anchor, sel.head);
                                if !txt.is_empty() {
                                    cx.write_to_clipboard(ClipboardItem::new_string(txt));
                                    this.app.toast("Copied terminal selection", false);
                                    cx.notify();
                                    return;
                                }
                            }
                        }
                    }
                    if let Some(s) = this
                        .app
                        .terminal
                        .entry(&k)
                        .and_then(|e| e.session.as_ref())
                    {
                        let _ = s.write_bytes(b"\x03");
                    }
                    cx.notify();
                    return;
                }
                let (selected, sel_scope) = {
                    let st = this.text_selection.borrow();
                    (st.selected_text.clone(), st.scope)
                };
                if !selected.is_empty() && (this.app.open_file.is_none() || sel_scope != 0) {
                    cx.write_to_clipboard(ClipboardItem::new_string(selected));
                    this.app.toast("Copied selection", false);
                    cx.notify();
                } else if let Some(lines_txt) = this
                    .app
                    .open_file
                    .as_ref()
                    .and_then(|fv| fv.selected_lines_text())
                {
                    let n = lines_txt.lines().count();
                    cx.write_to_clipboard(ClipboardItem::new_string(lines_txt));
                    this.app.toast(
                        &format!("Copied {n} line{}", if n == 1 { "" } else { "s" }),
                        false,
                    );
                    cx.notify();
                }
            }))
            .on_drop::<ExternalPaths>(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                for p in paths.paths() {
                    this.app.attach_path(p);
                }
                cx.notify();
            }))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    let mut changed = this.text_selection.borrow_mut().clear();
                    if this.app.rp.add_widget_menu_open || this.app.rp.open_widget_menu.is_some() {
                        this.app.rp.add_widget_menu_open = false;
                        this.app.rp.open_widget_menu = None;
                        changed = true;
                    }
                    if changed {
                        cx.notify();
                    }
                }),
            )
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| {
                this.app.adjust_ui_scale(Some(0.05));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| {
                this.app.adjust_ui_scale(Some(-0.05));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ZoomReset, _, cx| {
                this.app.adjust_ui_scale(None);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &EscapeKey, window, cx| {
                if this.forward_pty_if_focused(window, b"\x1b") {
                    cx.notify();
                    return;
                }
                if this.app.handle_escape() {
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &PickAskOpt1, _, cx| {
                if this.app.has_pending_question()
                    && !this.app.composer.ask_collapsed
                    && !this.app.has_any_modal()
                {
                    this.trigger_ask_option(0, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &PickAskOpt2, _, cx| {
                if this.app.has_pending_question()
                    && !this.app.composer.ask_collapsed
                    && !this.app.has_any_modal()
                {
                    this.trigger_ask_option(1, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &PickAskOpt3, _, cx| {
                if this.app.has_pending_question()
                    && !this.app.composer.ask_collapsed
                    && !this.app.has_any_modal()
                {
                    this.trigger_ask_option(2, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &PickAskOpt4, _, cx| {
                if this.app.has_pending_question()
                    && !this.app.composer.ask_collapsed
                    && !this.app.has_any_modal()
                {
                    this.trigger_ask_option(3, cx);
                }
            }))
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, window, cx| {
                if !this.app.has_pending_question()
                    || this.app.composer.ask_collapsed
                    || this.app.has_any_modal()
                    || this.app.picker.open
                    || ev.keystroke.modifiers.control
                    || ev.keystroke.modifiers.alt
                    || ev.keystroke.modifiers.platform
                    || ev.keystroke.modifiers.shift
                    || this.any_inline_text_input_focused(window, cx)
                    || this.terminal_focused(window)
                {
                    return;
                }
                let opt_idx = match ev.keystroke.key.as_str() {
                    "1" => Some(0),
                    "2" => Some(1),
                    "3" => Some(2),
                    "4" => Some(3),
                    _ => None,
                };
                if let Some(oi) = opt_idx {
                    this.trigger_ask_option(oi, cx);
                }
            }))
            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                let x: f32 = f32::from(ev.position.x) / scale;
                let y_log: f32 = f32::from(ev.position.y) / scale;
                if let Some((target, grab_off)) = this.dragging_scrollbar {
                    let y: f32 = ev.position.y.into();
                    this.apply_scrollbar_drag(target, grab_off, y);
                    cx.notify();
                } else if this.app.terminal.selecting {
                    if this.update_terminal_drag_selection(ev.position) {
                        cx.notify();
                    }
                } else if this.dragging_widget.is_some() {
                    if this.apply_widget_drag(x, y_log, vw, vh) {
                        cx.notify();
                    }
                } else if this.dragging_sidebar {
                    this.app.side.width = x.clamp(240.0, 420.0);
                    this.app.side.dirty = true;
                    cx.notify();
                } else if this.dragging_terminal {
                    let max_h = (vh * 0.65)
                        .min((vh - 280.0).max(crate::gui::terminal::MIN_TERMINAL_HEIGHT));
                    this.app.terminal.height = (vh - y_log)
                        .clamp(crate::gui::terminal::MIN_TERMINAL_HEIGHT, max_h.max(crate::gui::terminal::MIN_TERMINAL_HEIGHT));
                    this.app.terminal.dirty = true;
                    cx.notify();
                } else if this.dragging_rp {
                    let next = (vw - x).clamp(rp_lo, rp_hi.max(rp_lo));
                    this.app.rp.width = Some(next.clamp(FolkApp::RP_FLOOR_W, FolkApp::RP_MAX_W));
                    this.app.rp.dirty = true;
                    cx.notify();
                }
            }))
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    let mut changed = false;
                    if this.dragging_scrollbar.take().is_some() {
                        changed = true;
                    }
                    if this.dragging_widget.take().is_some() {
                        this.app.save_settings_live();
                        changed = true;
                    }
                    if this.app.terminal.selecting {
                        this.app.terminal.selecting = false;
                        if let Some(sel) = this.app.terminal.selection {
                            if sel.anchor == sel.head {
                                this.app.terminal.selection = None;
                            }
                        }
                        changed = true;
                    }
                    if this.dragging_sidebar || this.dragging_rp || this.dragging_terminal {
                        this.dragging_sidebar = false;
                        this.dragging_rp = false;
                        this.dragging_terminal = false;
                        this.app.save_settings_live();
                        this.app.side.dirty = false;
                        this.app.rp.dirty = false;
                        this.app.terminal.dirty = false;
                        changed = true;
                    }
                    if changed {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up_out(
                gpui::MouseButton::Left,
                cx.listener(|this, ev: &MouseUpEvent, _, cx| {
                    let mut changed = false;
                    if this.text_selection.borrow().dragging {
                        let _ = this.text_selection.borrow_mut().finish_drag(ev.position);
                        changed = true;
                    }
                    if this.dragging_scrollbar.take().is_some() {
                        changed = true;
                    }
                    if this.dragging_widget.take().is_some() {
                        this.app.save_settings_live();
                        changed = true;
                    }
                    if this.app.terminal.selecting {
                        this.app.terminal.selecting = false;
                        if let Some(sel) = this.app.terminal.selection {
                            if sel.anchor == sel.head {
                                this.app.terminal.selection = None;
                            }
                        }
                        changed = true;
                    }
                    if this.dragging_sidebar || this.dragging_rp || this.dragging_terminal {
                        this.dragging_sidebar = false;
                        this.dragging_rp = false;
                        this.dragging_terminal = false;
                        this.app.save_settings_live();
                        this.app.side.dirty = false;
                        this.app.rp.dirty = false;
                        this.app.terminal.dirty = false;
                        changed = true;
                    }
                    if changed {
                        cx.notify();
                    }
                }),
            );

        if side_w > 0.0 {
            root = root.child(self.render_sidebar(t, cx));
        }

        root = root.child(center);

        if rp_shown {
            root = root.child(self.render_right_panel(rp_want, t, cx));
        }

        // Zero-gap absolute panel resize handles straddling each 1px structural seam
        // (double-click resets width to default; positioned strictly beneath popovers & modals).
        if side_w > 0.0 {
            let sb_x = self.app.side.width.clamp(240.0, 420.0);
            let dragging = self.dragging_sidebar;
            root = root.child(
                div()
                    .id("sb-resize-grip")
                    .group("sb-grip")
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(sb_x - 3.0))
                    .w(px(6.0))
                    .cursor_col_resize()
                    .flex()
                    .justify_center()
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            if ev.click_count >= 2 {
                                this.dragging_sidebar = false;
                                this.app.side.width = 320.0;
                                this.app.side.dirty = false;
                                this.app.save_settings_live();
                            } else {
                                this.dragging_sidebar = true;
                            }
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .w(gpui::px(2.0))
                            .h_full()
                            .bg(if dragging {
                                t.link
                            } else {
                                gpui::transparent_black()
                            })
                            .group_hover("sb-grip", move |s| {
                                s.bg(if dragging { t.link } else { t.hover_strong })
                            }),
                    ),
            );
        }

        if rp_shown {
            let dragging = self.dragging_rp;
            root = root.child(
                div()
                    .id("rp-resize-grip")
                    .group("rp-grip")
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right(px(rp_want - 3.0))
                    .w(px(6.0))
                    .cursor_col_resize()
                    .flex()
                    .justify_center()
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            if ev.click_count >= 2 {
                                this.dragging_rp = false;
                                this.app.rp.width = Some(FolkApp::RP_DEFAULT_W);
                                this.app.rp.dirty = false;
                                this.app.save_settings_live();
                            } else {
                                this.dragging_rp = true;
                            }
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .w(gpui::px(2.0))
                            .h_full()
                            .bg(if dragging {
                                t.link
                            } else {
                                gpui::transparent_black()
                            })
                            .group_hover("rp-grip", move |s| {
                                s.bg(if dragging { t.link } else { t.hover_strong })
                            }),
                    ),
            );
        }

        for fw in self.render_floating_widgets(vw, vh, t, cx) {
            root = root.child(fw);
        }

        if let Some(pop) = self.render_floating_popovers(rp_shown, rp_want, vw, t, cx) {
            root = root.child(pop);
        }

        if let Some(modal) = self.render_modals(vw, vh, t, cx) {
            root = root.child(modal);
        }

        if let Some(toasts) = self.render_toasts(rp_shown, rp_want, t, cx) {
            root = root.child(toasts);
        }

        root = root.child(self.render_smooth_scroll_capture(cx));

        root
    }
}
