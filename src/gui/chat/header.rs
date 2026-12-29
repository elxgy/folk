use crate::gui::RpTab;
// Borderless T3-inspired top chat header: clean project/thread breadcrumb on the left,
// quiet ghost utility icon buttons, context gauge, and model switcher trigger on the right.
use crate::gui::persistence::session_title;
use crate::gui::theme::*;
use crate::gui::ui_kit;
use crate::gui::FolkApp;
use eframe::egui::{self, Align, Align2, CornerRadius, Frame, Layout, Margin, RichText, Sense, Vec2};

impl FolkApp {
    pub(crate) fn header(&mut self, ui: &mut egui::Ui, rp_shown: bool) {
        let h_pad = if ui.ctx().viewport_rect().width() < 640.0 {
            14
        } else {
            24
        };
        egui::Panel::top("head")
            .exact_size(56.0)
            .show_separator_line(false)
            .frame(Frame::new().fill(theme().bg).inner_margin(Margin {
                left: h_pad,
                right: h_pad,
                top: 12,
                bottom: 12,
            }))
            .show(ui, |ui| {
                let row_avail = ui.available_width();
                let vw = ui.ctx().viewport_rect().width();
                let wd = self.cfg.workdir.display().to_string();
                let base_raw = std::path::Path::new(&wd)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| wd.clone());
                let show_base_crumb = row_avail >= 520.0;
                let base_max = (row_avail * 0.24).clamp(72.0, 200.0);
                let base = if show_base_crumb {
                    ellipsize(ui.ctx(), &base_raw, f(T_SMALL), base_max)
                } else {
                    String::new()
                };
                let base_w = if show_base_crumb {
                    measure_text_w(ui, &base, f(T_SMALL)) + 18.0
                } else {
                    0.0
                };
                let wd_eff = self.cfg.workdir.clone();
                let (eff_val, _) = self.effective_reasoning_effort_for(&wd_eff);
                let effort_tag = match eff_val.trim().to_ascii_lowercase().as_str() {
                    "" => String::new(),
                    "low" => " · Low".to_string(),
                    "high" => " · High".to_string(),
                    "xhigh" | "max" => " · Max".to_string(),
                    other => format!(" · {other}"),
                };
                let h_opt = self.server.health.as_ref();
                let is_loading = h_opt.map(|h| h.loading || h.starting).unwrap_or(false);
                let is_asleep = h_opt.map(|h| h.asleep).unwrap_or(false);
                let is_unloaded = h_opt
                    .map(|h| h.is_basalt && !h.loaded && !h.loading && !h.starting && !h.asleep)
                    .unwrap_or(false);
                let model_pill_txt = if is_loading {
                    match h_opt.and_then(|h| h.percent) {
                        Some(pct) => format!("Loading {pct}%…"),
                        None => "Starting…".to_string(),
                    }
                } else if is_asleep {
                    format!("{} · asleep", self.server.model)
                } else if is_unloaded {
                    format!("{} · unloaded", self.server.model)
                } else {
                    format!("{}{}", self.server.model, effort_tag)
                };
                let icons_w = if self.side.open { 70.0 } else { 108.0 };
                let ctx_label = if self.server.ctx_window > 0 && !rp_shown && row_avail >= 360.0 {
                    let ratio = (self.rp.ctx_tokens as f32 / self.server.ctx_window as f32).clamp(0.0, 1.0);
                    let pct = (ratio * 100.0).round() as u32;
                    if row_avail >= 920.0 {
                        format!("{pct}% · {}", fmt_tokens_compact(self.rp.ctx_tokens))
                    } else {
                        format!("{pct}%")
                    }
                } else {
                    String::new()
                };
                let ctx_tw = if ctx_label.is_empty() {
                    0.0
                } else {
                    measure_text_w(ui, &ctx_label, f(T_CAPTION))
                };
                let ctx_w = if ctx_label.is_empty() {
                    0.0
                } else {
                    16.0 + ctx_tw + 18.0
                };
                let show_monogram = row_avail >= icons_w + 110.0;
                let left_prefix_w = if show_monogram { 27.0 } else { 0.0 } + base_w;
                let pill_budget = (row_avail
                    - left_prefix_w
                    - icons_w
                    - if ctx_w > 0.0 { ctx_w + 6.0 } else { 0.0 }
                    - 22.0)
                    .max(38.0);
                let model_pill_cap = if row_avail < 460.0 {
                    (pill_budget - 44.0).clamp(0.0, 148.0)
                } else {
                    (pill_budget - 44.0).clamp(0.0, 230.0)
                };
                let shown_pill = if self.server.model.is_empty() || model_pill_cap < 24.0 {
                    String::new()
                } else {
                    ellipsize(ui.ctx(), &model_pill_txt, fm(T_MICRO), model_pill_cap)
                };
                let shown_pill_tw = if shown_pill.is_empty() {
                    0.0
                } else {
                    measure_text_w(ui, &shown_pill, fm(T_MICRO))
                };
                let pill_total_w = if self.server.model.is_empty() {
                    0.0
                } else if shown_pill.is_empty() {
                    38.0
                } else {
                    shown_pill_tw + 44.0
                };
                let model_w = pill_total_w;
                let right_reserve =
                    14.0 + icons_w + model_w + if ctx_w > 0.0 { 8.0 + ctx_w } else { 0.0 } + 16.0;
                let title_max = (row_avail - left_prefix_w - right_reserve).max(0.0);
                let raw_title = self
                    .cfg
                    .session_dir
                    .clone()
                    .and_then(|d| {
                        let t = self.cached(format!("title:{d:?}"), || {
                            session_title(&d).unwrap_or_default()
                        });
                        if t.is_empty() { None } else { Some(t) }
                    })
                    .or_else(|| {
                        self.lines
                            .iter()
                            .find_map(|l| l.strip_prefix("You: ").map(collapse_ws))
                    })
                    .unwrap_or_else(|| "New thread".to_string());
                let title = if title_max >= 28.0 {
                    ellipsize(ui.ctx(), &raw_title, fm(T_UI), title_max)
                } else {
                    String::new()
                };
                ui.allocate_ui_with_layout(
                    Vec2::new(row_avail, 32.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(7.0, 0.0);
                            if show_monogram {
                                let (tr, _) =
                                    ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                                paint_monogram_tile(
                                    ui.painter(),
                                    tr,
                                    &base_raw,
                                    T_CAPTION,
                                    theme().r_chip,
                                );
                            }
                            if show_base_crumb {
                                ui.label(
                                    RichText::new(&base).font(f(T_SMALL)).color(theme().muted),
                                );
                                if !title.is_empty() {
                                    ui.label(
                                        RichText::new("/").font(f(T_SMALL)).color(theme().faint),
                                    );
                                }
                            }
                            if !title.is_empty() {
                                ui.label(RichText::new(title).font(fm(T_UI)).color(theme().ink));
                            }
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                            if !self.side.open {
                                let (grect, _) =
                                    ui.allocate_exact_size(Vec2::splat(32.0), Sense::hover());
                                if ui_kit::icon_button_at(
                                    ui,
                                    grect,
                                    "hdr-settings",
                                    Ico::Gear,
                                    18.0,
                                    self.settings.open,
                                    false,
                                    true,
                                    "Settings (Ctrl+,)",
                                ) {
                                    if self.settings.open {
                                        self.close_settings();
                                    } else {
                                        self.open_settings();
                                    }
                                }
                            }
                            let ptip = if rp_shown {
                                "Hide workspace panel (Ctrl+Shift+B)"
                            } else if self.rp.open {
                                "Workspace panel needs room — click to close the sidebar (Ctrl+B)"
                            } else {
                                "Show workspace panel (Ctrl+Shift+B)"
                            };
                            let (irect0, _) =
                                ui.allocate_exact_size(Vec2::splat(32.0), Sense::hover());
                            if ui_kit::icon_button_at(
                                ui,
                                irect0,
                                "hdr-panel",
                                Ico::Panel,
                                18.0,
                                false,
                                false,
                                true,
                                ptip,
                            ) {
                                self.toggle_workspace_panel(vw);
                            }
                            let (crect0, _) =
                                ui.allocate_exact_size(Vec2::splat(32.0), Sense::hover());
                            if ui_kit::icon_button_at(
                                ui,
                                crect0,
                                "hdr-sidebar",
                                Ico::Sidebar,
                                18.0,
                                false,
                                false,
                                true,
                                "Toggle sidebar (Ctrl+B)",
                            ) {
                                self.side.open = !self.side.open;
                                self.side.dirty = true;
                            }
                            if !self.server.model.is_empty() {
                                ui.add_space(4.0);
                                if !ctx_label.is_empty() {
                                    let ratio = (self.rp.ctx_tokens as f32 / self.server.ctx_window as f32)
                                        .clamp(0.0, 1.0);
                                    let pct = (ratio * 100.0).round() as u32;
                                    let ring_col = if ratio >= 0.9 {
                                        theme().red
                                    } else if ratio >= 0.75 {
                                        theme().warn
                                    } else {
                                        theme().link
                                    };
                                    let fg = if ratio >= 0.75 {
                                        ring_col
                                    } else {
                                        theme().muted
                                    };
                                    let (cr, cresp) = ui.allocate_exact_size(
                                        Vec2::new(16.0 + ctx_tw + 18.0, 32.0),
                                        Sense::click(),
                                    );
                                    let cresp =
                                        cresp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                    let active = cresp.hovered() || cresp.has_focus();
                                    if active {
                                        ui.painter().rect_filled(
                                            cr,
                                            CornerRadius::same(theme().r_ctrl),
                                            theme().hover_side,
                                        );
                                    }
                                    if cresp.has_focus() {
                                        focus_ring(ui, cr, theme().r_ctrl);
                                    }
                                    paint_context_ring(
                                        ui.painter(),
                                        egui::pos2(cr.min.x + 13.0, cr.center().y),
                                        5.5,
                                        ratio,
                                        1.8,
                                        theme().track,
                                        ring_col,
                                    );
                                    ui.painter().text(
                                        egui::pos2(cr.min.x + 25.0, cr.center().y),
                                        Align2::LEFT_CENTER,
                                        &ctx_label,
                                        f(T_CAPTION),
                                        if active { theme().ink } else { fg },
                                    );
                                    let tip = format!(
                                        "Context: {}{} / {} tokens ({pct}%)\nClick to open context breakdown",
                                        if self.rp.ctx_measured { "" } else { "~" },
                                        fmt_k(self.rp.ctx_tokens),
                                        fmt_k(self.server.ctx_window),
                                    );
                                    if cresp.on_hover_text(tip).clicked() {
                                        self.show_workspace_panel(vw);
                                        self.set_rp_tab(RpTab::Overview);
                                        self.rp.ctx_expanded = true;
                                        self.rp.overview_scroll_to_top = true;
                                        ui.ctx().request_repaint();
                                    }
                                }
                                // Quiet ghost model/effort/preset switcher pill
                                let (pr, presp) = ui.allocate_exact_size(
                                    Vec2::new(pill_total_w, 32.0),
                                    Sense::click(),
                                );
                                let hovered = presp.hovered() || presp.has_focus();
                                if self.composer.model_menu_open || hovered {
                                    ui.painter().rect_filled(
                                        pr,
                                        CornerRadius::same(theme().r_ctrl),
                                        if self.composer.model_menu_open {
                                            theme().sel_side
                                        } else {
                                            theme().hover_side
                                        },
                                    );
                                }
                                let dot_col = if is_loading || is_asleep || is_unloaded {
                                    theme().warn
                                } else if !self.server.probed_once {
                                    theme().faint
                                } else if self.server.ok {
                                    theme().ok
                                } else {
                                    theme().red
                                };
                                ui.painter().circle_filled(
                                    egui::pos2(pr.min.x + 12.0, pr.center().y),
                                    3.5,
                                    dot_col,
                                );
                                ui.painter().text(
                                    egui::pos2(pr.min.x + 22.0, pr.center().y),
                                    Align2::LEFT_CENTER,
                                    &shown_pill,
                                    fm(T_MICRO),
                                    if self.composer.model_menu_open || hovered {
                                        theme().ink
                                    } else {
                                        theme().soft
                                    },
                                );
                                stroke_icon(
                                    ui.painter(),
                                    egui::pos2(pr.max.x - 12.0, pr.center().y),
                                    14.0,
                                    Ico::ChevDown,
                                    if self.composer.model_menu_open || hovered {
                                        theme().soft
                                    } else {
                                        theme().muted
                                    },
                                );
                                if presp.has_focus() {
                                    focus_ring(ui, pr, theme().r_ctrl);
                                }
                                let effort_disp = if eff_val.trim().is_empty() {
                                    "server default".to_string()
                                } else {
                                    eff_val.clone()
                                };
                                self.composer.model_menu_anchor = Some(pr);
                                if presp
                                    .on_hover_text(format!(
                                        "Switch model / effort / preset · {} · {} · reasoning: {}",
                                        self.cfg.base_url,
                                        if is_loading {
                                            "loading model"
                                        } else if is_asleep {
                                            "asleep (VRAM freed)"
                                        } else if is_unloaded {
                                            "model unloaded (VRAM free)"
                                        } else if self.server.probe_pending {
                                            "probing…"
                                        } else if self.server.ok {
                                            "reachable"
                                        } else {
                                            "unreachable"
                                        },
                                        effort_disp
                                    ))
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    let next_open = !self.composer.model_menu_open;
                                    self.close_all_popups();
                                    self.composer.model_menu_open = next_open;
                                    self.composer.model_menu_anchor = Some(pr);
                                }
                            }
                        });
                    },
                );
            });
    }
}
