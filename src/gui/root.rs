// Top-level GPUI window entity `FolkRoot`: owns `FolkApp`, GPUI `TextInput` entities,
// scroll handles, resize-drag state, global keybindings, and zero-CPU async wake pump.
use crate::gui::app::{AddProjectOrigin, FolkApp};
use crate::gui::theme::{set_active_theme, UI_FONT};
use crate::gui::ui_kit::{
    register_text_input_keybindings, TextInput, TextInputEvent,
};
use folk::agent::Config;
use gpui::{
    actions, div, prelude::*, px, App, Context, Entity, FocusHandle, Focusable, KeyBinding,
    MouseMoveEvent, MouseUpEvent, ScrollHandle, Subscription, Window,
};
use std::time::{Duration, Instant};

actions!(
    folk_app,
    [
        OpenPalette,
        NewThread,
        ToggleSidebar,
        ToggleRightPanel,
        OpenSettings,
        FindInView,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        EscapeKey,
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
        KeyBinding::new("ctrl-,", OpenSettings, None),
        KeyBinding::new("cmd-,", OpenSettings, None),
        KeyBinding::new("ctrl-f", FindInView, None),
        KeyBinding::new("cmd-f", FindInView, None),
        KeyBinding::new("ctrl-=", ZoomIn, None),
        KeyBinding::new("ctrl-+", ZoomIn, None),
        KeyBinding::new("ctrl--", ZoomOut, None),
        KeyBinding::new("ctrl-0", ZoomReset, None),
        KeyBinding::new("escape", EscapeKey, None),
    ]);
}

pub(crate) struct FolkRoot {
    pub(crate) app: FolkApp,
    pub(crate) focus_handle: FocusHandle,
    pub(crate) started_at: Instant,
    pub(crate) dragging_sidebar: bool,
    pub(crate) dragging_rp: bool,

    // Scroll handles
    pub(crate) scroll_sidebar: ScrollHandle,
    pub(crate) scroll_transcript: ScrollHandle,
    pub(crate) scroll_rp: ScrollHandle,
    pub(crate) scroll_file: ScrollHandle,
    pub(crate) scroll_settings: ScrollHandle,

    // Synchronized GPUI text inputs
    pub(crate) composer_input: Entity<TextInput>,
    pub(crate) sidebar_search: Entity<TextInput>,
    pub(crate) thread_find_input: Entity<TextInput>,
    pub(crate) picker_input: Entity<TextInput>,
    pub(crate) ask_other_input: Entity<TextInput>,
    pub(crate) rp_files_filter: Entity<TextInput>,
    pub(crate) file_search_input: Entity<TextInput>,
    pub(crate) palette_input: Entity<TextInput>,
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
    pub(crate) set_oracle_model: Entity<TextInput>,
    pub(crate) set_oracle_agent: Entity<TextInput>,
    pub(crate) set_oracle_max_calls: Entity<TextInput>,
    pub(crate) set_oracle_filter: Entity<TextInput>,
    pub(crate) set_search_url: Entity<TextInput>,
    pub(crate) set_search_key: Entity<TextInput>,
    pub(crate) set_project_verify: Entity<TextInput>,

    _subs: Vec<Subscription>,
}

impl FolkRoot {
    pub(crate) fn new(cfg: Config, cx: &mut Context<Self>) -> Self {
        let app = FolkApp::new(cfg);
        Self::from_app(app, cx)
    }

    pub(crate) fn from_app(app: FolkApp, cx: &mut Context<Self>) -> Self {
        set_active_theme(app.theme_ui.active_theme);
        let focus_handle = cx.focus_handle();

        let composer_input = cx.new(|cx| TextInput::multi_line("Ask anything…", 1, 6, cx));
        let sidebar_search = cx.new(|cx| TextInput::single_line("Search threads…", cx));
        let thread_find_input = cx.new(|cx| TextInput::single_line("Find in thread…", cx));
        let picker_input = cx.new(|cx| TextInput::single_line("Filter projects…", cx));
        let ask_other_input = cx.new(|cx| TextInput::single_line("Or type another answer…", cx));
        let rp_files_filter = cx.new(|cx| TextInput::single_line("Filter files…", cx));
        let file_search_input = cx.new(|cx| TextInput::single_line("Find in file…", cx));
        let palette_input = cx.new(|cx| TextInput::single_line("Type a command or thread…", cx));
        let add_project_input = cx.new(|cx| TextInput::single_line("/path/to/project", cx));
        let rename_input = cx.new(|cx| TextInput::single_line("Thread title", cx));
        let commit_msg_input = cx.new(|cx| TextInput::multi_line("Commit message…", 3, 6, cx));
        let goal_obj_input = cx.new(|cx| {
            TextInput::multi_line("What should Folk build, refactor, or fix and verify?", 4, 8, cx)
        });
        let goal_check_input = cx.new(|cx| {
            TextInput::single_line("Optional check command (e.g. cargo test)", cx)
                .with_monospace(true)
        });
        let widget_agent_input =
            cx.new(|cx| TextInput::multi_line("Describe the widget to build or edit…", 4, 8, cx));
        let we_name_input = cx.new(|cx| TextInput::single_line("Widget name", cx));
        let we_spec_input = cx.new(|cx| {
            TextInput::multi_line("Layout JSON or path…", 6, 10, cx).with_monospace(true)
        });
        let we_cmd_input =
            cx.new(|cx| TextInput::single_line("Live data JSON command…", cx).with_monospace(true));
        let settings_search_input = cx.new(|cx| TextInput::single_line("Search settings…", cx));
        let set_base_url = cx.new(|cx| TextInput::single_line("http://127.0.0.1:8082/v1", cx));
        let set_model = cx.new(|cx| TextInput::single_line("Model ID", cx));
        let set_api_key = cx.new(|cx| TextInput::single_line("Optional API key", cx));
        let set_max_tokens = cx.new(|cx| TextInput::single_line("16384", cx));
        let set_max_turns = cx.new(|cx| TextInput::single_line("40", cx));
        let set_temperature = cx.new(|cx| TextInput::single_line("0.2", cx));
        let set_compact_threshold = cx.new(|cx| TextInput::single_line("0.75", cx));
        let set_oracle_model = cx.new(|cx| TextInput::single_line("provider/model", cx));
        let set_oracle_agent = cx.new(|cx| TextInput::single_line("Agent name (optional)", cx));
        let set_oracle_max_calls = cx.new(|cx| TextInput::single_line("6", cx));
        let set_oracle_filter = cx.new(|cx| TextInput::single_line("Filter models…", cx));
        let set_search_url = cx.new(|cx| TextInput::single_line("http://127.0.0.1:8888", cx));
        let set_search_key = cx.new(|cx| TextInput::single_line("API key", cx));
        let set_project_verify = cx.new(|cx| TextInput::single_line("cargo test", cx));

        let mut subs = Vec::new();

        // Composer events
        subs.push(cx.subscribe(&composer_input, |this, _, ev: &TextInputEvent, cx| {
            match ev {
                TextInputEvent::Change(txt) => {
                    this.app.composer.input = txt.clone();
                    this.app.composer.popup_dismissed_for = None;
                    this.app.sync_active_draft_text();
                    cx.notify();
                }
                TextInputEvent::Submit => {
                    this.handle_composer_submit(false);
                    cx.notify();
                }
                TextInputEvent::SubmitSecondary => {
                    this.handle_composer_submit(true);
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

        // Wire search/filter/modal text inputs to FolkApp fields
        macro_rules! bind_text {
            ($ent:expr, |$this:ident, $s:ident| $body:expr) => {
                subs.push(cx.subscribe(&$ent, |$this, _, ev: &TextInputEvent, cx| {
                    if let TextInputEvent::Change($s) = ev {
                        $body;
                        cx.notify();
                    }
                }));
            };
        }
        bind_text!(sidebar_search, |this, s| this.app.side.find_text = s.clone());
        bind_text!(thread_find_input, |this, s| this.app.thread_find.query = s.clone());
        bind_text!(picker_input, |this, s| {
            this.app.picker.query = s.clone();
            this.app.picker.sel = 0;
        });
        bind_text!(rp_files_filter, |this, s| this.app.rp.files_filter = s.clone());
        bind_text!(file_search_input, |this, s| {
            if let Some(fv) = this.app.open_file.as_mut() {
                fv.search_query = s.clone();
                fv.search_idx = 0;
                fv.search_cache = None;
            }
        });
        bind_text!(palette_input, |this, s| {
            this.app.palette.query = s.clone();
            this.app.palette.sel = 0;
        });
        bind_text!(add_project_input, |this, s| {
            this.app.add_project.field = s.clone();
            this.app.add_project.error.clear();
            this.app.add_project.tried_submit = false;
        });
        bind_text!(rename_input, |this, s| this.app.dialogs.rename_text = s.clone());
        bind_text!(commit_msg_input, |this, s| this.app.commit.message = s.clone());
        bind_text!(goal_obj_input, |this, s| {
            if let Some(g) = this.app.dialogs.goal_modal.as_mut() {
                g.objective = s.clone();
                g.error = None;
            }
        });
        bind_text!(goal_check_input, |this, s| {
            if let Some(g) = this.app.dialogs.goal_modal.as_mut() {
                g.check_cmd = s.clone();
            }
        });
        bind_text!(widget_agent_input, |this, s| {
            if let Some(w) = this.app.dialogs.widget_agent_request.as_mut() {
                w.instructions = s.clone();
                w.error = None;
            }
        });
        bind_text!(we_name_input, |this, s| {
            this.app.widget_editor.name = s.clone();
            this.app.widget_editor.error.clear();
        });
        bind_text!(we_spec_input, |this, s| {
            this.app.widget_editor.spec = s.clone();
            this.app.widget_editor.error.clear();
        });
        bind_text!(we_cmd_input, |this, s| {
            this.app.widget_editor.command = s.clone();
            this.app.widget_editor.error.clear();
        });
        bind_text!(settings_search_input, |this, s| this.app.settings.search = s.clone());
        bind_text!(set_base_url, |this, s| this.app.settings.base_url_field = s.clone());
        bind_text!(set_model, |this, s| this.app.settings.model_field = s.clone());
        bind_text!(set_api_key, |this, s| this.app.settings.api_key_field = s.clone());
        bind_text!(set_max_tokens, |this, s| this.app.settings.max_tokens_field = s.clone());
        bind_text!(set_max_turns, |this, s| this.app.settings.max_turns_field = s.clone());
        bind_text!(set_temperature, |this, s| this.app.settings.temperature_field = s.clone());
        bind_text!(set_compact_threshold, |this, s| {
            this.app.settings.compact_threshold_field = s.clone();
        });
        bind_text!(set_oracle_model, |this, s| this.app.oracle.model_field = s.clone());
        bind_text!(set_oracle_agent, |this, s| this.app.oracle.agent_field = s.clone());
        bind_text!(set_oracle_max_calls, |this, s| this.app.oracle.max_calls_field = s.clone());
        bind_text!(set_oracle_filter, |this, s| this.app.oracle.filter = s.clone());
        bind_text!(set_search_url, |this, s| this.app.settings.search_url_field = s.clone());
        bind_text!(set_search_key, |this, s| this.app.settings.search_api_key_field = s.clone());
        bind_text!(set_project_verify, |this, s| {
            this.app.settings.project_verify_field = s.clone();
        });

        // Zero-idle-CPU background wakeup loop bridged from std::thread workers via RepaintWake.
        let wake = app.wake.clone();
        cx.spawn(async move |weak, cx| {
            loop {
                wake.wait().await;
                let keep = weak
                    .update(cx, |this, cx| {
                        this.app.poll_background();
                        cx.notify();
                    })
                    .is_ok();
                if !keep {
                    break;
                }
            }
        })
        .detach();

        // Adaptive low-frequency heartbeat: 33ms ONLY while a spinner/animation is live;
        // 1500ms while completely idle (for git/widgets mtime checks without burning CPU).
        cx.spawn(async move |weak, cx| {
            loop {
                let fast = weak
                    .read_with(cx, |this, _| {
                        this.app.has_active_spinner()
                            || !this.app.toasts.is_empty()
                            || this.app.composer.drafts_dirty
                            || this.app.demo.next_run_at.is_some()
                    })
                    .unwrap_or(false);
                cx.background_executor()
                    .timer(Duration::from_millis(if fast { 33 } else { 1500 }))
                    .await;
                let keep = weak
                    .update(cx, |this, cx| {
                        let changed = this.app.poll_background();
                        if changed || this.app.has_active_spinner() {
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
            scroll_sidebar: ScrollHandle::new(),
            scroll_transcript: ScrollHandle::new(),
            scroll_rp: ScrollHandle::new(),
            scroll_file: ScrollHandle::new(),
            scroll_settings: ScrollHandle::new(),
            composer_input,
            sidebar_search,
            thread_find_input,
            picker_input,
            ask_other_input,
            rp_files_filter,
            file_search_input,
            palette_input,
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
            set_oracle_model,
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

    fn sync_text_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sync_one = |ent: &Entity<TextInput>, desired: &str, cx: &mut Context<Self>| {
            if ent.read(cx).text() != desired {
                let s = desired.to_string();
                ent.update(cx, |inp, cx| inp.set_text(s, cx));
            }
        };
        sync_one(&self.composer_input, &self.app.composer.input, cx);
        let intercept = self.app.composer_popup_active();
        self.composer_input.update(cx, |inp, _| inp.set_intercept_nav(intercept));
        if self.app.composer.cursor_end {
            self.app.composer.cursor_end = false;
            self.composer_input.update(cx, |inp, cx| inp.set_cursor_end(cx));
        }
        if self.app.composer.want_focus && !self.app.has_any_modal() && self.app.open_file.is_none()
        {
            self.app.composer.want_focus = false;
            let fh = self.composer_input.read(cx).focus_handle(cx);
            window.focus(&fh, cx);
        }
        sync_one(&self.sidebar_search, &self.app.side.find_text, cx);
        sync_one(&self.thread_find_input, &self.app.thread_find.query, cx);
        sync_one(&self.picker_input, &self.app.picker.query, cx);
        sync_one(&self.rp_files_filter, &self.app.rp.files_filter, cx);
        if let Some(fv) = self.app.open_file.as_ref() {
            sync_one(&self.file_search_input, &fv.search_query, cx);
        }
        sync_one(&self.palette_input, &self.app.palette.query, cx);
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
        sync_one(&self.set_oracle_model, &self.app.oracle.model_field, cx);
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
    }
}

impl Render for FolkRoot {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.app.poll_background();
        let t = self.app.theme_ui.active_theme;
        set_active_theme(t);
        self.sync_text_inputs(window, cx);

        if let Some(title) = self.app.desired_window_title() {
            window.set_window_title(&title);
        }

        let vp = window.viewport_size();
        let vw: f32 = vp.width.into();
        let (rp_shown, rp_lo, rp_hi, rp_want) = self.app.rp_layout(vw);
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

        if self.app.open_file.is_some() {
            center = center.child(self.render_file_viewer(t, cx));
        } else if show_empty {
            center = center.child(self.render_empty_state(vw, t, cx));
        } else {
            center = center
                .child(self.render_transcript(vw, t, cx))
                .child(self.render_dock(vw, t, cx));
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
                if !this.app.settings.open {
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
            .on_action(cx.listener(|this, _: &NewThread, _, cx| {
                if !this.app.has_any_modal() {
                    if this.app.projects.is_empty() {
                        this.app.open_add_project(AddProjectOrigin::Sidebar);
                    } else {
                        let p = FolkApp::canonical_project_key(&this.app.cfg.workdir);
                        let _ = this.app.open_new_thread(&p);
                    }
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| {
                if !this.app.has_any_modal() {
                    this.app.side.open = !this.app.side.open;
                    this.app.side.dirty = true;
                    cx.notify();
                }
            }))
            .on_action(cx.listener(move |this, _: &ToggleRightPanel, _, cx| {
                if !this.app.has_any_modal() {
                    this.app.toggle_workspace_panel(vw);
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
            .on_action(cx.listener(|this, _: &EscapeKey, _, cx| {
                if this.app.handle_escape() {
                    cx.notify();
                }
            }))
            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                let x: f32 = ev.position.x.into();
                if this.dragging_sidebar {
                    this.app.side.width = x.clamp(240.0, 420.0);
                    this.app.side.dirty = true;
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
                    if this.dragging_sidebar || this.dragging_rp {
                        this.dragging_sidebar = false;
                        this.dragging_rp = false;
                        this.app.save_settings_live();
                        this.app.side.dirty = false;
                        this.app.rp.dirty = false;
                        cx.notify();
                    }
                }),
            );

        if self.app.side.open {
            root = root.child(self.render_sidebar(t, cx)).child(
                div()
                    .id("sb-resize-grip")
                    .w(px(3.0))
                    .h_full()
                    .flex_shrink_0()
                    .cursor_col_resize()
                    .bg(gpui::transparent_black())
                    .hover(|s| s.bg(t.hair))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.dragging_sidebar = true;
                            cx.notify();
                        }),
                    ),
            );
        }

        root = root.child(center);

        if rp_shown {
            root = root
                .child(
                    div()
                        .id("rp-resize-grip")
                        .w(px(3.0))
                        .h_full()
                        .flex_shrink_0()
                        .cursor_col_resize()
                        .bg(gpui::transparent_black())
                        .hover(|s| s.bg(t.hair))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.dragging_rp = true;
                                cx.notify();
                            }),
                        ),
                )
                .child(self.render_right_panel(rp_want, t, cx));
        }

        if let Some(pop) = self.render_floating_popovers(t, cx) {
            root = root.child(pop);
        }

        if let Some(modal) = self.render_modals(vw, t, cx) {
            root = root.child(modal);
        }

        if let Some(toasts) = self.render_toasts(rp_shown, rp_want, t, cx) {
            root = root.child(toasts);
        }

        root
    }
}
