// Right panel Overview tab: Context & Slots (expanded by default), /goal live card,
// Tasks, Subagents (with slot badges), and rich/GPU Widgets with single `…` menus.
use crate::gui::app::mtime_of;
use crate::gui::modals::new_widget::{
    GPU_VRAM_COMMAND, GPU_VRAM_LAYOUT, SYSTEM_COMMAND, SYSTEM_LAYOUT,
};
use crate::gui::right_panel::git_data::run_list_command;
use crate::gui::right_panel::widget_render::{render_list_output, render_text_widget};
use crate::gui::right_panel::widget_ui::{render_native_view, web_url, workspace_file, NativeAction};
use crate::gui::root::FolkRoot;
use crate::gui::theme::{
    fmt_tokens_compact, icon, spx as px, truncate, with_alpha, Ico, Theme, T_CAPTION,
    T_MICRO, T_SMALL,
};
use crate::gui::ui_kit::{
    btn_compact, folk_tooltip, hairline_h, icon_btn, popover_card, ScrollbarTarget,
};
use folk::agent;
use folk::json::{self, Value};
use gpui::{div, point, prelude::*, AnyElement, Context, FontWeight, SharedString};
use std::thread;

impl FolkRoot {
    pub(crate) fn dispatch_native_widget_action(&mut self, action: NativeAction) {
        match action {
            NativeAction::Refresh => {
                let wd = self.app.cfg.workdir.clone();
                let wake = self.app.wake.clone();
                let widgets = self.app.rp.custom.clone();
                for w in &widgets {
                    if w.get_str("kind") == Some("ui") {
                        self.app.rp.native_widgets.refresh(&wake, &wd, w);
                    }
                }
            }
            NativeAction::Url(url) => {
                if web_url(&url) {
                    let _ = std::process::Command::new("xdg-open").arg(&url).spawn();
                } else {
                    self.app.toast("Use an HTTP or HTTPS link", true);
                }
            }
            NativeAction::File(rel, line) => {
                let wd = self.app.cfg.workdir.clone();
                match workspace_file(&wd, false, &rel).or_else(|_| workspace_file(&wd, true, &rel))
                {
                    Ok(full) => {
                        if let Some(ln) = line {
                            self.app.open_file_view_at_line(&full, &rel, ln);
                        } else {
                            self.app.open_file_view(&full, &rel);
                        }
                    }
                    Err(e) => self.app.toast(&e, true),
                }
            }
            NativeAction::Compose(text) => {
                self.app.composer.input = text;
                self.app.composer.cursor_end = true;
                self.app.composer.want_focus = true;
                self.app.open_file = None;
            }
        }
    }

    pub(crate) fn render_rp_overview(&mut self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        if self.app.rp.overview_scroll_to_top {
            self.app.rp.overview_scroll_to_top = false;
            self.cancel_smooth_scroll(ScrollbarTarget::RightPanel);
            self.scroll_rp.set_offset(point(gpui::px(0.0), gpui::px(0.0)));
        }
        let compact = self.app.theme_ui.density_compact;
        let mut col = div()
            .w_full()
            .pl(px(12.0))
            .pr(px(16.0))
            .pt(px(8.0))
            .pb(px(16.0))
            .flex()
            .flex_col()
            .gap(px(if compact { 10.0 } else { 12.0 }));

        // 1. Context & Slots (expanded by default)
        col = col.child(self.render_rp_context(t, cx));

        // 2. Active `/goal` live progress & criteria section (0px when absent)
        if let Some(goal) = self.app.current_session_goal() {
            col = col.child(hairline_h(t)).child(self.render_rp_goal(&goal, t, cx));
        }

        // 3. Active Tasks plan (0px when absent)
        if let Some(tasks_el) = self.render_rp_tasks(t, cx) {
            col = col.child(hairline_h(t)).child(tasks_el);
        }

        // 4. Live Subagents & slot utilization (0px when absent)
        if let Some(sub_el) = self.render_rp_subagents(t, cx) {
            col = col.child(hairline_h(t)).child(sub_el);
        }

        // 5. Widgets (custom native GPU widgets + list/text widgets)
        col = col.child(hairline_h(t)).child(self.render_rp_widgets(t, cx));

        col.into_any_element()
    }

    fn render_rp_context(&mut self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let win = self.app.server.ctx_window;
        let used = self.app.rp.ctx_tokens;
        let measured = self.app.rp.ctx_measured;
        let ratio = if win > 0 {
            (used as f32 / win as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let pct = (ratio * 100.0).round() as u32;
        let bar_col = if ratio >= 0.90 {
            t.red
        } else if ratio >= 0.75 {
            t.warn
        } else {
            t.link
        };
        let expanded = self.app.rp.ctx_expanded;
        let est_prefix = if used > 0 && !measured { "~" } else { "" };
        let header_right = if win > 0 {
            if expanded {
                format!("{est_prefix}{pct}%")
            } else {
                format!(
                    "{est_prefix}{} / {} · {pct}%",
                    fmt_tokens_compact(used),
                    fmt_tokens_compact(win)
                )
            }
        } else if used > 0 {
            format!("{est_prefix}{}", fmt_tokens_compact(used))
        } else {
            "0 tokens".to_string()
        };

        let budget = (win > 0).then(|| agent::ContextBudget::new(&self.app.cfg, win));
        let reserved_ratio = budget
            .map(|b| (b.reserved_output as f32 / win as f32).clamp(0.0, 0.5))
            .unwrap_or(0.0);

        let mut card = div()
            .w_full()
            .px(px(2.0))
            .py(px(2.0))
            .flex()
            .flex_col()
            .gap(px(7.0))
            .child(
                div()
                    .id("rp-ctx-toggle")
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .tooltip(folk_tooltip(if used == 0 {
                        "Context budget"
                    } else if measured {
                        "Measured from server prompt usage"
                    } else {
                        "Estimated locally; calibrates to server usage on next turn"
                    }))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.app.rp.ctx_expanded = !this.app.rp.ctx_expanded;
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .child(icon(
                                if expanded { Ico::ChevDown } else { Ico::ChevRight },
                                12.0,
                                t.muted,
                            ))
                            .child(
                                div()
                                    .text_size(px(T_MICRO))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.ink)
                                    .child("Context"),
                            )
                            .when(used > 0, |d| {
                                d.child(
                                    div()
                                        .px(px(5.0))
                                        .py(px(0.5))
                                        .rounded(px(t.r_chip))
                                        .bg(t.chip_subtle)
                                        .text_size(px(10.0))
                                        .text_color(if measured { t.muted } else { t.faint })
                                        .child(if measured { "measured" } else { "est." }),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(T_CAPTION))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if ratio >= 0.75 { bar_col } else { t.muted })
                            .child(SharedString::from(header_right)),
                    ),
            )
            // Hairline context gauge bar with subtle reserved-output tail marker.
            .when(win > 0, |d| {
                d.child(
                    div()
                        .relative()
                        .w_full()
                        .h(px(4.0))
                        .rounded(px(2.0))
                        .bg(t.track)
                        .overflow_hidden()
                        .when(reserved_ratio > 0.005, |bar| {
                            bar.child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .bottom_0()
                                    .right_0()
                                    .w(gpui::relative(reserved_ratio))
                                    .bg(with_alpha(
                                        t.muted,
                                        if t.is_light { 70 } else { 54 },
                                    )),
                            )
                        })
                        .when(ratio > 0.0, |bar| {
                            bar.child(
                                div()
                                    .relative()
                                    .h_full()
                                    .w(gpui::relative(ratio))
                                    .rounded(px(2.0))
                                    .bg(bar_col),
                            )
                        }),
                )
            });

        if expanded {
            let bd = self.app.rp.ctx_breakdown;
            let (sys_t, chat_t, tool_t, reasoning_t) = bd.scaled_to_4(used);
            let reclaimable = bd.scaled_reclaimable(used);
            let slots = self.app.server.slots;
            let h_opt = self.app.server.health.as_ref();
            let is_loading = h_opt.is_some_and(|h| h.loading || h.starting);
            let is_asleep = h_opt.is_some_and(|h| h.asleep);
            let is_unloaded = h_opt
                .is_some_and(|h| h.is_basalt && !h.loaded && !h.loading && !h.starting && !h.asleep);
            let timings = &self.app.last_timings;
            let kv_hit = if used > 0 && timings.cache_n + timings.prompt_n > 0 {
                let pct_kv = (timings.cache_n as f64 * 100.0
                    / (timings.cache_n + timings.prompt_n) as f64)
                    .round() as u32;
                Some(format!("{pct_kv}%"))
            } else {
                None
            };
            let tps = (used > 0 && timings.predicted_per_second > 0.5)
                .then(|| format!("{:.1} tok/s", timings.predicted_per_second));

            // Edge-aligned 3-column summary: Used (left) · Reserved (center) · Available (right)
            let metric_cell = |lbl: &'static str, val: String, val_col: gpui::Hsla, align: u8| {
                let cell = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.0));
                let cell = match align {
                    1 => cell.items_center(),
                    2 => cell.items_end(),
                    _ => cell.items_start(),
                };
                cell.child(
                    div()
                        .text_size(px(10.5))
                        .text_color(t.faint)
                        .truncate()
                        .child(lbl),
                )
                .child(
                    div()
                        .text_size(px(T_CAPTION))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(val_col)
                        .truncate()
                        .child(SharedString::from(val)),
                )
            };
            let mut budget_strip = div()
                .w_full()
                .flex()
                .items_start()
                .gap(px(8.0))
                .child(metric_cell(
                    "Used",
                    format!("{est_prefix}{}", fmt_tokens_compact(used)),
                    if used > 0 { t.ink } else { t.muted },
                    0,
                ));
            if let Some(b) = budget {
                let avail = b.available_for_input(used);
                let avail_col = if avail == 0 {
                    t.red
                } else if avail <= b.safety_margin {
                    t.warn
                } else {
                    t.soft
                };
                budget_strip = budget_strip
                    .child(metric_cell(
                        "Reserved",
                        fmt_tokens_compact(b.reserved_output),
                        t.soft,
                        1,
                    ))
                    .child(metric_cell(
                        "Available",
                        format!("{est_prefix}{}", fmt_tokens_compact(avail)),
                        avail_col,
                        2,
                    ));
            }

            // Unified single-column flat rows so every label and value shares one clean axis.
            let flat_row = |k: &'static str, v: String, val_col: gpui::Hsla| {
                div()
                    .w_full()
                    .h(px(19.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(T_CAPTION))
                            .text_color(t.muted)
                            .flex_shrink_0()
                            .child(k),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(T_CAPTION))
                            .text_color(val_col)
                            .child(SharedString::from(v)),
                    )
            };

            let breakdown_list = div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(1.0))
                .child(flat_row(
                    "Instructions",
                    fmt_tokens_compact(sys_t),
                    if sys_t > 0 { t.soft } else { t.faint },
                ))
                .child(flat_row(
                    "Conversation",
                    fmt_tokens_compact(chat_t),
                    if chat_t > 0 { t.soft } else { t.faint },
                ))
                .child(flat_row(
                    "Tool outputs",
                    fmt_tokens_compact(tool_t),
                    if tool_t > 0 { t.soft } else { t.faint },
                ))
                .child(flat_row(
                    "Reasoning",
                    fmt_tokens_compact(reasoning_t),
                    if reasoning_t > 0 { t.soft } else { t.faint },
                ));

            let reclaim_txt = if reclaimable > 0 {
                format!("~{}", fmt_tokens_compact(reclaimable))
            } else {
                "0".to_string()
            };
            let mut meta_list = div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(1.0))
                .child(flat_row(
                    "Reclaimable",
                    reclaim_txt,
                    if reclaimable > 0 { t.warn } else { t.faint },
                ));

            let show_slots_row = slots > 0
                || is_loading
                || is_asleep
                || is_unloaded
                || (agent::is_local_url(&self.app.cfg.base_url)
                    && !self.app.server.ok
                    && self.app.server.probed_once);
            if show_slots_row || kv_hit.is_some() || tps.is_some() {
                let mut parts: Vec<String> = Vec::new();
                let mut status_col = t.soft;
                if show_slots_row {
                    let (slot_txt, col) = if is_loading {
                        let lbl = match h_opt.and_then(|h| h.percent) {
                            Some(p) => format!("Loading {p}%"),
                            None => "Loading…".to_string(),
                        };
                        (lbl, t.warn)
                    } else if is_asleep {
                        ("Asleep".to_string(), t.warn)
                    } else if is_unloaded {
                        ("Unloaded".to_string(), t.muted)
                    } else if !self.app.server.ok {
                        if self.app.server.probed_once {
                            ("Offline".to_string(), t.red)
                        } else {
                            ("Checking…".to_string(), t.muted)
                        }
                    } else {
                        let (busy, total) = self.app.live_slot_usage();
                        let avail = total.saturating_sub(busy);
                        let col = if avail == 0 {
                            t.warn
                        } else if busy > 0 {
                            t.link_prose
                        } else {
                            t.ok
                        };
                        (format!("{avail}/{total} slots"), col)
                    };
                    status_col = col;
                    parts.push(slot_txt);
                }
                if let Some(hit) = kv_hit {
                    parts.push(format!("KV {hit}"));
                }
                if let Some(speed) = tps {
                    parts.push(speed);
                }
                if !parts.is_empty() {
                    let server_val = parts.join(" · ");
                    meta_list = meta_list.child(
                        div()
                            .id("rp-ctx-server")
                            .w_full()
                            .h(px(19.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .tooltip(folk_tooltip(server_val.clone()))
                            .child(
                                div()
                                    .text_size(px(T_CAPTION))
                                    .text_color(t.muted)
                                    .flex_shrink_0()
                                    .child("Server"),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(T_CAPTION))
                                    .text_color(status_col)
                                    .child(SharedString::from(server_val)),
                            ),
                    );
                }
            }

            let inset_divider = div().w_full().px(px(6.0)).child(
                div()
                    .w_full()
                    .h(gpui::px(1.0))
                    .bg(t.hair),
            );

            let details = div()
                .pt(px(2.0))
                .flex()
                .flex_col()
                .gap(px(7.0))
                .child(budget_strip)
                .child(inset_divider)
                .child(breakdown_list)
                .child(meta_list);

            let can_act = self.app.cfg.session_dir.is_some() && !self.app.active_is_running();
            let has_prune = bd.prunable_count > 0 && can_act;
            let has_compact = can_act && used > 0;
            card = card.child(details);
            if has_prune || has_compact {
                let mut act_row = div()
                    .pt(px(3.0))
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(6.0));
                if has_prune {
                    let tip = format!(
                        "Trim redundant & bulky tool outputs locally (~{} saved, 0 LLM tokens)",
                        fmt_tokens_compact(reclaimable.max(bd.prunable_tokens))
                    );
                    act_row = act_row.child(
                        btn_compact("rp-ctx-prune", "Prune", None, false, t)
                            .tooltip(folk_tooltip(tip))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.app.prune_session_tool_outputs();
                                    cx.notify();
                                }),
                            ),
                    );
                }
                if has_compact {
                    act_row = act_row.child(
                        btn_compact("rp-ctx-compact", "Compact", None, false, t)
                            .tooltip(folk_tooltip(
                                "Summarize older turns into a structured checkpoint",
                            ))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.app.run_slash_command("/compact");
                                    cx.notify();
                                }),
                            ),
                    );
                }
                card = card.child(act_row);
            }
        }

        card.into_any_element()
    }

    fn render_rp_widgets(&mut self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let wd = self.app.cfg.workdir.clone();
        let active_project = self.app.cached_project_key(&wd);
        let visible = agent::widgets_for_project(&self.app.rp.custom, &active_project);
        let add_open = self.app.rp.add_widget_menu_open;

        let mut sec = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .px(px(2.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(T_CAPTION))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.muted)
                            .child("Widgets"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .child(
                                icon_btn("rp-w-add", Ico::Plus, 22.0, 13.0, add_open, false, t)
                                    .tooltip(folk_tooltip("Add widget"))
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.app.rp.add_widget_menu_open =
                                                !this.app.rp.add_widget_menu_open;
                                            this.app.rp.open_widget_menu = None;
                                            cx.notify();
                                        }),
                                    ),
                            ),
                    ),
            );

        if add_open {
            sec = sec.child(
                popover_card(240.0, t)
                    .w_full()
                    .p(px(6.0))
                    .gap(px(2.0))
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(self.add_widget_menu_row(
                        "rp-wa-agent",
                        "Ask agent to build…",
                        Ico::SquarePen,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.app.rp.add_widget_menu_open = false;
                            this.app.open_widget_agent_request(None);
                            cx.notify();
                        }),
                    ))
                    .child(self.add_widget_menu_row(
                        "rp-wa-editor",
                        "Custom widget editor…",
                        Ico::Sliders,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.app.rp.add_widget_menu_open = false;
                            this.app.open_new_widget_modal();
                            cx.notify();
                        }),
                    ))
                    .child(self.add_widget_menu_row(
                        "rp-wa-gpu",
                        "Template: GPU & VRAM",
                        Ico::LayoutGrid,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.app.rp.add_widget_menu_open = false;
                            this.install_quick_widget(
                                "GPU & VRAM",
                                "ui",
                                "global",
                                GPU_VRAM_LAYOUT,
                                GPU_VRAM_COMMAND,
                                5,
                            );
                            cx.notify();
                        }),
                    ))
                    .child(self.add_widget_menu_row(
                        "rp-wa-sys",
                        "Template: System monitor",
                        Ico::Server,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.app.rp.add_widget_menu_open = false;
                            this.install_quick_widget(
                                "System monitor",
                                "ui",
                                "global",
                                SYSTEM_LAYOUT,
                                SYSTEM_COMMAND,
                                5,
                            );
                            cx.notify();
                        }),
                    ))
                    .child(self.add_widget_menu_row(
                        "rp-wa-git",
                        "Template: Recent commits",
                        Ico::GitBranch,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.app.rp.add_widget_menu_open = false;
                            this.install_quick_widget(
                                "Recent commits",
                                "list",
                                "project",
                                "git log -n 8 --oneline --decorate",
                                "",
                                0,
                            );
                            cx.notify();
                        }),
                    )),
            );
        }

        if visible.is_empty() {
            sec = sec.child(
                div()
                    .id("w-empty-ask")
                    .px(px(2.0))
                    .cursor_pointer()
                    .text_size(px(T_MICRO))
                    .text_color(t.muted)
                    .hover(|s| s.text_color(t.ink))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.app.open_widget_agent_request(None);
                            cx.notify();
                        }),
                    )
                    .child("Ask Folk to build a widget"),
            );
            return sec.into_any_element();
        }

        for widget in visible {
            let wid = widget.get_str("id").unwrap_or("w");
            if self.app.rp.floating_widgets.contains_key(wid) {
                sec = sec.child(self.render_detached_widget_placeholder(&widget, t, cx));
            } else {
                sec = sec.child(self.render_single_widget_card(&widget, t, cx));
            }
        }

        sec.into_any_element()
    }

    pub(crate) fn add_widget_menu_row(
        &self,
        id: impl Into<gpui::ElementId>,
        label: &'static str,
        ico: Ico,
        t: Theme,
        on_click: impl Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    ) -> AnyElement {
        div()
            .id(id)
            .h(px(28.0))
            .px(px(8.0))
            .rounded(px(t.r_ctrl))
            .cursor_pointer()
            .hover(|s| s.bg(t.hover_side))
            .flex()
            .items_center()
            .gap(px(7.0))
            .on_mouse_down(gpui::MouseButton::Left, on_click)
            .child(icon(ico, 13.0, t.muted))
            .child(div().text_size(px(T_SMALL)).text_color(t.soft).child(label))
            .into_any_element()
    }

    fn render_detached_widget_placeholder(
        &self,
        widget: &Value,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wid = widget.get_str("id").unwrap_or("w").to_string();
        let name = widget.get_str("name").unwrap_or(&wid).to_string();
        let wid_dock = wid.clone();
        div()
            .id(SharedString::from(format!("w-flt-row-{wid}")))
            .w_full()
            .rounded(px(t.r_ctrl))
            .bg(with_alpha(t.bg, if t.is_light { 160 } else { 145 }))
            .border_1()
            .border_color(with_alpha(t.hair, if t.is_light { 170 } else { 130 }))
            .px(px(9.0))
            .py(px(6.0))
            .cursor_pointer()
            .hover(|s| s.bg(t.hover_side))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .tooltip(folk_tooltip("Dock back to sidebar"))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.app.dock_widget(&wid_dock);
                    cx.notify();
                }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(icon(Ico::Detach, 11.5, t.faint))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(T_MICRO))
                            .text_color(t.soft)
                            .child(SharedString::from(name)),
                    )
                    .child(
                        div()
                            .px(px(4.5))
                            .py(px(0.5))
                            .rounded(px(3.0))
                            .bg(t.side)
                            .text_size(px(9.5))
                            .text_color(t.faint)
                            .child("Floating"),
                    ),
            )
            .child(
                div()
                    .size(px(22.0))
                    .rounded(px(t.r_chip))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(Ico::Dock, 12.5, t.muted)),
            )
            .into_any_element()
    }

    pub(crate) fn install_quick_widget(
        &mut self,
        name: &str,
        kind: &str,
        scope: &str,
        spec: &str,
        cmd: &str,
        refresh_secs: u32,
    ) {
        let mut args = vec![
            ("action".into(), Value::str("create")),
            ("name".into(), Value::str(name)),
            ("kind".into(), Value::str(kind)),
            ("scope".into(), Value::str(scope)),
        ];
        if kind == "ui" {
            if let Ok(view) = json::parse(spec) {
                args.push(("view".into(), view));
            }
            args.push(("cmd".into(), Value::str(cmd)));
            args.push(("refresh_secs".into(), Value::num(f64::from(refresh_secs))));
        } else if kind == "list" {
            args.push(("cmd".into(), Value::str(spec)));
        }
        let proj = crate::gui::app::FolkApp::canonical_project_key(&self.app.cfg.workdir);
        let res = agent::handle_widget_tool_for_project(&Value::obj(args), Some(&proj));
        if let Some(err) = res.strip_prefix("error: ") {
            self.app.toast(err, true);
        } else {
            self.app.rp.custom = agent::load_custom_widgets();
            self.app.rp.widgets_mtime = mtime_of(&agent::widgets_path());
            self.app.toast(&format!("Added {name}"), false);
        }
    }

    fn render_single_widget_card(
        &mut self,
        widget: &Value,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wid = widget.get_str("id").unwrap_or("w").to_string();
        let name = widget.get_str("name").unwrap_or(&wid).to_string();
        let is_global = agent::is_global_widget(widget);
        let collapsed = self.app.rp.widgets_collapsed.contains(&wid);
        let menu_open = self.app.rp.open_widget_menu.as_deref() == Some(wid.as_str());

        let wid_col = wid.clone();
        let wid_det = wid.clone();
        let wid_menu = wid.clone();

        let mut card = div()
            .w_full()
            .rounded(px(t.r_card))
            .bg(t.bg)
            .border_1()
            .border_color(with_alpha(t.hair, if t.is_light { 195 } else { 150 }))
            .px(px(11.0))
            .py(px(9.0))
            .flex()
            .flex_col()
            .gap(px(7.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(4.0))
                    .child(
                        div()
                            .id(SharedString::from(format!("w-hdr-{wid}")))
                            .flex_1()
                            .min_w_0()
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    if this.app.rp.widgets_collapsed.contains(&wid_col) {
                                        this.app.rp.widgets_collapsed.remove(&wid_col);
                                    } else {
                                        this.app.rp.widgets_collapsed.insert(wid_col.clone());
                                    }
                                    cx.notify();
                                }),
                            )
                            .child(icon(
                                if collapsed { Ico::ChevRight } else { Ico::ChevDown },
                                11.5,
                                t.faint,
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(T_MICRO))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.ink)
                                    .child(SharedString::from(name.clone())),
                            )
                            .when(is_global, |d| {
                                d.child(
                                    div()
                                        .px(px(5.0))
                                        .py(px(0.5))
                                        .rounded(px(3.0))
                                        .bg(t.side)
                                        .text_size(px(9.5))
                                        .text_color(t.faint)
                                        .child("Global"),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(1.0))
                            .child(
                                icon_btn(
                                    SharedString::from(format!("w-det-{wid}")),
                                    Ico::Detach,
                                    22.0,
                                    12.0,
                                    false,
                                    false,
                                    t,
                                )
                                .tooltip(folk_tooltip("Detach widget"))
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        let vw = this.last_vw;
                                        let vh = this.last_vh;
                                        this.app.detach_widget(&wid_det, vw, vh);
                                        cx.notify();
                                    }),
                                ),
                            )
                            .child(
                                icon_btn(
                                    SharedString::from(format!("w-more-{wid}")),
                                    Ico::MoreHorizontal,
                                    22.0,
                                    13.0,
                                    menu_open,
                                    false,
                                    t,
                                )
                                .tooltip(folk_tooltip("Widget actions"))
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.app.rp.add_widget_menu_open = false;
                                        if this.app.rp.open_widget_menu.as_deref()
                                            == Some(wid_menu.as_str())
                                        {
                                            this.app.rp.open_widget_menu = None;
                                        } else {
                                            this.app.rp.open_widget_menu = Some(wid_menu.clone());
                                        }
                                        cx.notify();
                                    }),
                                ),
                            ),
                    ),
            );

        if menu_open {
            card = card.child(self.render_widget_menu(widget, false, t, cx));
        }

        if !collapsed {
            card = card.child(self.render_widget_body(widget, t, cx));
        }

        card.into_any_element()
    }

    pub(crate) fn render_widget_menu(
        &self,
        widget: &Value,
        is_floating: bool,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wid = widget.get_str("id").unwrap_or("w").to_string();
        let kind = widget.get_str("kind").unwrap_or("list").to_string();
        let wd = self.app.cfg.workdir.clone();
        let w_ref = widget.clone();
        let w_edit = widget.clone();
        let wid_ask = wid.clone();
        let wid_rm = wid.clone();
        let is_ui = kind == "ui";
        let is_live = is_ui && self.app.rp.native_widgets.enabled(&wd, widget);
        let mut mbox = div()
            .w_full()
            .rounded(px(t.r_ctrl))
            .bg(t.side)
            .border_1()
            .border_color(with_alpha(t.hair, 170))
            .p(px(4.0))
            .flex()
            .flex_col()
            .gap(px(1.0))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation());

        if is_floating {
            let wid_dock = wid.clone();
            let wid_reset = wid.clone();
            mbox = mbox
                .child(self.add_widget_menu_row(
                    SharedString::from(format!("wm-dock-{wid}")),
                    "Dock to sidebar",
                    Ico::Dock,
                    t,
                    cx.listener(move |this, _, _, cx| {
                        this.app.rp.open_widget_menu = None;
                        this.app.dock_widget(&wid_dock);
                        cx.notify();
                    }),
                ))
                .child(self.add_widget_menu_row(
                    SharedString::from(format!("wm-reset-{wid}")),
                    "Reset size",
                    Ico::LayoutGrid,
                    t,
                    cx.listener(move |this, _, _, cx| {
                        this.app.rp.open_widget_menu = None;
                        this.app.reset_floating_widget_size(&wid_reset);
                        cx.notify();
                    }),
                ));
        } else {
            let wid_det = wid.clone();
            mbox = mbox.child(self.add_widget_menu_row(
                SharedString::from(format!("wm-detach-{wid}")),
                "Detach (float)",
                Ico::Detach,
                t,
                cx.listener(move |this, _, _, cx| {
                    this.app.rp.open_widget_menu = None;
                    let vw = this.last_vw;
                    let vh = this.last_vh;
                    this.app.detach_widget(&wid_det, vw, vh);
                    cx.notify();
                }),
            ));
        }

        if is_ui || kind == "list" {
            let w_r = w_ref.clone();
            let wid_r = wid.clone();
            let kind_r = kind.clone();
            mbox = mbox.child(self.add_widget_menu_row(
                SharedString::from(format!("wm-refresh-{wid}")),
                "Refresh",
                Ico::Refresh,
                t,
                cx.listener(move |this, _, _, cx| {
                    this.app.rp.open_widget_menu = None;
                    let wd_now = this.app.cfg.workdir.clone();
                    let wake = this.app.wake.clone();
                    if kind_r == "ui" {
                        this.app.rp.native_widgets.enable(&wake, &wd_now, &w_r);
                    } else {
                        this.app.rp.list_cache.remove(&wid_r);
                    }
                    cx.notify();
                }),
            ));
        }
        if is_live {
            let w_p = widget.clone();
            mbox = mbox.child(self.add_widget_menu_row(
                SharedString::from(format!("wm-pause-{wid}")),
                "Pause live data",
                Ico::Square,
                t,
                cx.listener(move |this, _, _, cx| {
                    this.app.rp.open_widget_menu = None;
                    let wd_now = this.app.cfg.workdir.clone();
                    this.app.rp.native_widgets.pause(&wd_now, &w_p);
                    cx.notify();
                }),
            ));
        }
        mbox = mbox
            .child(self.add_widget_menu_row(
                SharedString::from(format!("wm-ask-{wid}")),
                "Ask agent to edit…",
                Ico::SquarePen,
                t,
                cx.listener(move |this, _, _, cx| {
                    this.app.rp.open_widget_menu = None;
                    this.app.open_widget_agent_request(Some(wid_ask.clone()));
                    cx.notify();
                }),
            ))
            .child(self.add_widget_menu_row(
                SharedString::from(format!("wm-edit-{wid}")),
                "Edit widget…",
                Ico::Pencil,
                t,
                cx.listener(move |this, _, _, cx| {
                    this.app.rp.open_widget_menu = None;
                    this.app.open_edit_widget_modal(&w_edit);
                    cx.notify();
                }),
            ))
            .child(self.add_widget_menu_row(
                SharedString::from(format!("wm-rm-{wid}")),
                "Remove",
                Ico::Trash,
                t,
                cx.listener(move |this, _, _, cx| {
                    this.app.rp.open_widget_menu = None;
                    this.app.remove_widget_by_id(&wid_rm);
                    cx.notify();
                }),
            ));
        mbox.into_any_element()
    }

    pub(crate) fn render_widget_body(
        &mut self,
        widget: &Value,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wid = widget.get_str("id").unwrap_or("w").to_string();
        let kind = widget.get_str("kind").unwrap_or("list").to_string();
        let is_global = agent::is_global_widget(widget);
        let wd = self.app.cfg.workdir.clone();
        let mut body = div().w_full().flex().flex_col().gap(px(7.0));
        match kind.as_str() {
            "ui" => {
                let view_res = self.app.rp.native_widgets.resolve_view(&wd, widget);
                let data = self.app.rp.native_widgets.data_for(&wd, widget);
                let status = self.app.rp.native_widgets.status_for(&wd, widget);
                match view_res {
                    Ok(view) => {
                        let mut svg_cache = Vec::<(String, Option<String>)>::new();
                        let mut loader = |rel: &str| {
                            if let Some((_, cached)) = svg_cache.iter().find(|(k, _)| k == rel) {
                                return cached.clone();
                            }
                            let loaded = self
                                .app
                                .rp
                                .native_widgets
                                .load_svg_file(&wd, is_global, rel);
                            svg_cache.push((rel.to_string(), loaded.clone()));
                            loaded
                        };
                        let rendered = render_native_view(
                            &wid,
                            &view,
                            &data,
                            true,
                            t,
                            &mut loader,
                            cx,
                            &|this, act, _| this.dispatch_native_widget_action(act),
                        );
                        body = body.child(rendered);
                    }
                    Err(err) => {
                        body = body.child(
                            div()
                                .text_size(px(T_CAPTION))
                                .text_color(t.red)
                                .child(SharedString::from(truncate(&err, 180))),
                        );
                    }
                }
                if let Some(st) = status {
                    if !st.enabled {
                        let w_en = widget.clone();
                        let lbl = if st.has_ever_run {
                            "Resume data"
                        } else {
                            "Run data command"
                        };
                        body = body.child(
                            btn_compact(
                                SharedString::from(format!("w-en-{wid}")),
                                lbl,
                                Some(Ico::Refresh),
                                false,
                                t,
                            )
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    let wd_now = this.app.cfg.workdir.clone();
                                    let wake = this.app.wake.clone();
                                    this.app.rp.native_widgets.enable(&wake, &wd_now, &w_en);
                                    cx.notify();
                                }),
                            ),
                        );
                    } else if let Some(err) = st.error {
                        let prefix = if st.stale { "Stale data · " } else { "" };
                        body = body.child(
                            div()
                                .text_size(px(T_CAPTION))
                                .text_color(if st.stale { t.warn } else { t.red })
                                .child(SharedString::from(format!(
                                    "{prefix}{}",
                                    truncate(&err, 150)
                                ))),
                        );
                    } else if !st.updated {
                        body = body.child(
                            div()
                                .text_size(px(T_CAPTION))
                                .text_color(t.faint)
                                .child(if st.running {
                                    "Loading data…"
                                } else {
                                    "Waiting for data…"
                                }),
                        );
                    }
                }
            }
            "list" => {
                let cmd = widget.get_str("cmd").unwrap_or("").trim().to_string();
                let cached = self.app.rp.list_cache.get(&wid).cloned();
                if cached.is_none() && !cmd.is_empty() && !self.app.rp.list_pending.contains(&wid)
                {
                    self.app.rp.list_pending.insert(wid.clone());
                    let tx = self.app.rp.list_tx.clone();
                    let wake = self.app.wake.clone();
                    let id_bg = wid.clone();
                    let run_dir = crate::gui::right_panel::widget_ui::command_workdir(
                        &wd, is_global, &cmd,
                    );
                    thread::spawn(move || {
                        let (ok, out) = run_list_command(&run_dir, &cmd);
                        let _ = tx.send((id_bg, ok, out));
                        wake.notify();
                    });
                }
                if let Some((_, ok, out)) = cached {
                    if ok {
                        body = body.child(render_list_output(&wid, &out, t, cx));
                    } else {
                        body = body.child(
                            div()
                                .text_size(px(T_CAPTION))
                                .text_color(t.red)
                                .child(SharedString::from(truncate(&out, 180))),
                        );
                    }
                } else {
                    body = body.child(
                        div()
                            .text_size(px(T_CAPTION))
                            .text_color(t.faint)
                            .child("Running command…"),
                    );
                }
            }
            "text" => {
                let file = widget.get_str("file").filter(|f| !f.is_empty());
                let text_body = if let Some(frel) = file {
                    let full = wd.join(frel);
                    self.app.cached(format!("wtxt:{}", full.display()), || {
                        std::fs::read_to_string(&full)
                            .unwrap_or_else(|e| format!("Cannot read {frel}: {e}"))
                    })
                } else {
                    widget.get_str("content").unwrap_or("").to_string()
                };
                let sel_ctx = self.text_selection_ctx_scoped(1, t, cx);
                body = body.child(render_text_widget(&wid, file, &text_body, t, &sel_ctx, cx));
            }
            _ => {
                body = body.child(
                    div()
                        .text_size(px(T_CAPTION))
                        .text_color(t.faint)
                        .child("Legacy widget"),
                );
            }
        }
        body.into_any_element()
    }
}
