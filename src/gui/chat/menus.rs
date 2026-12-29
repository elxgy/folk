// Floating header & composer switcher popovers: multi-pass loop menu and model/effort/preset menu.
use crate::gui::persistence::PresetEntry;
use crate::gui::theme::*;
use crate::gui::ui_kit;
use crate::gui::FolkApp;
use eframe::egui::{self, Align, Align2, CornerRadius, Layout, RichText, Sense, Vec2};

impl FolkApp {
    pub(crate) fn loop_menu_popup(&mut self, ctx: &egui::Context) {
        if !self.composer.loop_menu_open {
            return;
        }
        let screen = ctx.viewport_rect();
        let w = 316.0f32.min((screen.width() - 24.0).max(220.0));
        let wd = self.cfg.workdir.clone();
        let (cur_mode, _) = self.effective_loop_mode_for(&wd);
        let (verify_lbl, verify_src) = self.effective_verify_for(&wd);
        let detected = (cur_mode != folk::agent::LoopMode::Off)
            .then(|| {
                if verify_src == "off" {
                    Some("checks off".to_string())
                } else {
                    verify_lbl
                }
            })
            .flatten();
        let est_h = 196.0;
        let (pos, pivot) = if let Some(a) = self.composer.loop_menu_anchor {
            let x = a.min.x.clamp(
                screen.min.x + 12.0,
                (screen.max.x - w - 12.0).max(screen.min.x + 12.0),
            );
            let top_y = self.composer.loop_menu_card_top.unwrap_or(a.min.y).min(a.min.y);
            if top_y - est_h >= screen.min.y + 12.0 {
                (egui::pos2(x, top_y - 8.0), Align2::LEFT_BOTTOM)
            } else {
                (
                    egui::pos2(x, (a.max.y + 8.0).min(screen.max.y - 12.0)),
                    Align2::LEFT_TOP,
                )
            }
        } else {
            (
                egui::pos2(
                    (screen.center().x - w * 0.5).max(12.0),
                    (screen.max.y - 120.0).max(80.0),
                ),
                Align2::LEFT_BOTTOM,
            )
        };
        let all_modes = folk::agent::LoopMode::all();
        let mut pick_mode: Option<folk::agent::LoopMode> = None;
        let (left_key, right_key) = if !ctx.text_edit_focused() {
            ctx.input_mut(|i| {
                (
                    i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft),
                    i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight),
                )
            })
        } else {
            (false, false)
        };
        if left_key || right_key {
            let idx = all_modes.iter().position(|&m| m == cur_mode).unwrap_or(0) as isize;
            let delta = if right_key { 1 } else { -1 };
            let next_idx = (idx + delta).rem_euclid(all_modes.len() as isize) as usize;
            pick_mode = Some(all_modes[next_idx]);
        }
        let seg_items: Vec<(&str, folk::agent::LoopMode)> =
            all_modes.iter().map(|&m| (m.label(), m)).collect();
        let area = ui_kit::popover_card(
            ctx,
            "loop-switcher",
            pos,
            pivot,
            w,
            12,
            true,
            false,
            |ui, inner_w| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Multi-pass")
                            .font(fm(T_CAPTION))
                            .color(theme().muted),
                    );
                    if let Some(ref lbl) = detected {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(lbl)
                                    .font(f(T_CAPTION))
                                    .color(theme().faint),
                            );
                        });
                    }
                });
                ui.label(
                    RichText::new("Extra background passes from different angles")
                        .font(f(T_CAPTION))
                        .color(theme().faint),
                );
                ui.add_space(8.0);
                let track_origin = ui.cursor().min;
                if let Some(m) = ui_kit::segmented_control(
                    ui,
                    "loop-mode",
                    &seg_items,
                    Some(cur_mode),
                    Some(inner_w),
                    30.0,
                ) {
                    pick_mode = Some(m);
                }
                let track_rect =
                    egui::Rect::from_min_size(track_origin, Vec2::new(inner_w, 30.0));
                let preview_mode = ui.ctx().pointer_hover_pos().and_then(|p| {
                    if track_rect.contains(p) && !all_modes.is_empty() {
                        let frac = ((p.x - (track_rect.min.x + 2.0))
                            / (track_rect.width() - 4.0).max(1.0))
                        .clamp(0.0, 0.999);
                        let i = (frac * all_modes.len() as f32) as usize;
                        all_modes.get(i).copied()
                    } else {
                        None
                    }
                });
                ui.add_space(8.0);
                let shown = preview_mode.unwrap_or(cur_mode);
                ui.label(
                    RichText::new(shown.label()).font(fm(T_SMALL)).color(
                        if shown == cur_mode {
                            theme().ink
                        } else {
                            theme().soft
                        },
                    ),
                );
                ui.add_space(2.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(inner_w, 42.0),
                    Layout::top_down(Align::LEFT),
                    |ui| {
                        ui.set_min_height(42.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(shown.description())
                                    .font(f(T_CAPTION))
                                    .color(theme().muted),
                            )
                            .wrap(),
                        );
                    },
                );
            },
        );
        if let Some(m) = pick_mode {
            self.set_active_loop_mode(m);
            if !(left_key || right_key) {
                self.composer.loop_menu_open = false;
            }
        }
        let clicked_out = ctx.input(|i| {
            i.pointer.any_pressed()
                && i.pointer
                    .interact_pos()
                    .or_else(|| i.pointer.press_origin())
                    .map(|p| {
                        !area.response.rect.contains(p)
                            && !self
                                .composer.loop_menu_anchor
                                .map(|a| a.contains(p))
                                .unwrap_or(false)
                    })
                    .unwrap_or(false)
        });
        if clicked_out {
            self.composer.loop_menu_open = false;
        }
    }

    pub(crate) fn model_menu_popup(&mut self, ctx: &egui::Context) {
        if !self.composer.model_menu_open {
            return;
        }
        let screen = ctx.viewport_rect();
        let w = 348.0f32.min((screen.width() - 24.0).max(220.0));
        let pos = if let Some(a) = self.composer.model_menu_anchor {
            let x = (a.max.x - w).clamp(
                screen.min.x + 12.0,
                (screen.max.x - w - 12.0).max(screen.min.x + 12.0),
            );
            egui::pos2(x, a.max.y + 8.0)
        } else {
            egui::pos2((screen.max.x - w - 24.0).max(12.0), 56.0)
        };
        let mut pick_model: Option<String> = None;
        let mut pick_effort: Option<String> = None;
        let mut pick_preset: Option<PresetEntry> = None;
        let mut basalt_act: Option<&'static str> = None;
        let mut open_settings = false;
        let is_local = folk::agent::is_local_url(&self.cfg.base_url);
        let h_opt = self.server.health.clone();
        let b_loading = h_opt
            .as_ref()
            .map(|h| h.loading || h.starting)
            .unwrap_or(false);
        let b_asleep = h_opt.as_ref().map(|h| h.asleep).unwrap_or(false);
        let b_is_basalt = h_opt.as_ref().map(|h| h.is_basalt).unwrap_or(false);
        let b_loaded = h_opt.as_ref().map(|h| h.loaded).unwrap_or(false);
        let b_unloaded = b_is_basalt && !b_loaded && !b_loading && !b_asleep;
        let b_pending = self.server.basalt_action_pending;
        let b_has_bin = self.server.basalt_bin_present;
        let b_server_ok = self.server.ok;
        let show_basalt = is_local && (b_has_bin || b_is_basalt);
        let probed = self.server.probed_models.clone();
        let presets = self.presets.clone();
        let cur_model = self.cfg.model.clone();
        let cur_base = self.cfg.base_url.clone();
        let wd_mm = self.cfg.workdir.clone();
        let (cur_effort, _) = self.effective_reasoning_effort_for(&wd_mm);
        let effort_items: Vec<(&str, &str)> = if self.server.probed_efforts.is_empty() {
            vec![
                ("Default", ""),
                ("Low", "low"),
                ("High", "high"),
                ("Max", "xhigh"),
            ]
        } else {
            let mut v = vec![("Default", "")];
            for (lbl, key) in [("Low", "low"), ("High", "high"), ("Max", "xhigh")] {
                if self
                    .server.probed_efforts
                    .iter()
                    .any(|x| x.eq_ignore_ascii_case(key))
                {
                    v.push((lbl, key));
                }
            }
            v
        };

        // Compute deterministic section heights so we ONLY instantiate ScrollAreas when
        // content truly overflows — eliminating egui's phantom scrollbars and top-clipping.
        let row_h = 32.0_f32;
        let row_gap = 2.0_f32;
        let list_height = |n: usize| -> f32 {
            if n == 0 {
                0.0
            } else {
                n as f32 * row_h + (n - 1) as f32 * row_gap
            }
        };
        let models_cap = 170.0_f32;
        let presets_cap = 136.0_f32;
        let models_h = list_height(probed.len());
        let presets_h = list_height(presets.len());
        let models_scroll = models_h > models_cap;
        let presets_scroll = presets_h > presets_cap;

        let mut est_content_h = 54.0_f32; // Reasoning effort heading + segmented control
        if !probed.is_empty() {
            est_content_h += 17.0 + 20.0 + models_h.min(models_cap);
        }
        if !presets.is_empty() {
            est_content_h += 17.0 + 20.0 + presets_h.min(presets_cap);
        }
        if show_basalt {
            est_content_h += 17.0 + 20.0 + 6.0 + 32.0;
        }
        est_content_h += 17.0 + 34.0; // divider + Model settings row

        let max_popup_h = (screen.max.y - pos.y - 16.0).max(160.0);
        let pad = 10_i8;
        let max_inner_h = (max_popup_h - (pad as f32) * 2.0).max(140.0);
        let need_outer_scroll = est_content_h > max_inner_h;

        let area = ui_kit::popover_card(
            ctx,
            "model-switcher",
            pos,
            Align2::LEFT_TOP,
            w,
            pad,
            true,
            false,
            |ui, inner_w| {
                let mut draw_body = |ui: &mut egui::Ui, body_w: f32| {
                    ui.set_width(body_w);
                    ui.spacing_mut().item_spacing = Vec2::ZERO;

                    let section_label = |ui: &mut egui::Ui, text: &str| {
                        ui.label(
                            RichText::new(text)
                                .font(fm(T_CAPTION))
                                .color(theme().muted),
                        );
                    };
                    let divider = |ui: &mut egui::Ui| {
                        ui.add_space(8.0);
                        ui_kit::hairline(ui, 0.0);
                        ui.add_space(8.0);
                    };

                    section_label(ui, "Reasoning effort");
                    ui.add_space(6.0);
                    if let Some(val) = ui_kit::segmented_control(
                        ui,
                        "mm-effort",
                        &effort_items,
                        Some(cur_effort.as_str()),
                        Some(body_w),
                        30.0,
                    ) {
                        pick_effort = Some(val.to_string());
                    }

                    if !probed.is_empty() {
                        divider(ui);
                        section_label(ui, "Models on server");
                        ui.add_space(4.0);
                        let mut draw_models = |ui: &mut egui::Ui, rw: f32| {
                            ui.spacing_mut().item_spacing = Vec2::new(0.0, row_gap);
                            for m in &probed {
                                let is_cur = m.id == cur_model;
                                let (r, resp) = ui.allocate_exact_size(
                                    Vec2::new(rw, row_h),
                                    Sense::click(),
                                );
                                if is_cur || resp.hovered() || resp.has_focus() {
                                    ui.painter().rect_filled(
                                        r,
                                        CornerRadius::same(theme().r_ctrl),
                                        if is_cur {
                                            theme().sel_side
                                        } else {
                                            theme().hover_side
                                        },
                                    );
                                }
                                if resp.has_focus() {
                                    focus_ring(ui, r, theme().r_ctrl);
                                }
                                ui.painter().text(
                                    egui::pos2(r.min.x + 8.0, r.center().y),
                                    Align2::LEFT_CENTER,
                                    ellipsize(
                                        ui.ctx(),
                                        &m.id,
                                        f(T_SMALL),
                                        (r.width() - 34.0).max(40.0),
                                    ),
                                    f(T_SMALL),
                                    if is_cur { theme().ink } else { theme().soft },
                                );
                                if is_cur {
                                    stroke_icon(
                                        ui.painter(),
                                        egui::pos2(r.max.x - 14.0, r.center().y),
                                        15.0,
                                        Ico::Check,
                                        theme().link_prose,
                                    );
                                }
                                if resp
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    pick_model = Some(m.id.clone());
                                }
                            }
                        };
                        if models_scroll {
                            egui::ScrollArea::vertical()
                                .id_salt("mm-models-scroll")
                                .auto_shrink([false, false])
                                .min_scrolled_height(models_cap)
                                .max_height(models_cap)
                                .scroll_bar_visibility(
                                    egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                                )
                                .show(ui, |ui| draw_models(ui, (body_w - 10.0).max(120.0)));
                        } else {
                            draw_models(ui, body_w);
                        }
                    }

                    if !presets.is_empty() {
                        divider(ui);
                        section_label(ui, "Presets");
                        ui.add_space(4.0);
                        let mut draw_presets = |ui: &mut egui::Ui, rw: f32| {
                            ui.spacing_mut().item_spacing = Vec2::new(0.0, row_gap);
                            for p in &presets {
                                let is_cur = p.base_url == cur_base && p.model == cur_model;
                                let (r, resp) = ui.allocate_exact_size(
                                    Vec2::new(rw, row_h),
                                    Sense::click(),
                                );
                                if is_cur || resp.hovered() || resp.has_focus() {
                                    ui.painter().rect_filled(
                                        r,
                                        CornerRadius::same(theme().r_ctrl),
                                        if is_cur {
                                            theme().sel_side
                                        } else {
                                            theme().hover_side
                                        },
                                    );
                                }
                                if resp.has_focus() {
                                    focus_ring(ui, r, theme().r_ctrl);
                                }
                                ui.painter().text(
                                    egui::pos2(r.min.x + 8.0, r.center().y),
                                    Align2::LEFT_CENTER,
                                    ellipsize(
                                        ui.ctx(),
                                        &p.label,
                                        f(T_SMALL),
                                        (r.width() - 34.0).max(40.0),
                                    ),
                                    f(T_SMALL),
                                    if is_cur { theme().ink } else { theme().soft },
                                );
                                if is_cur {
                                    stroke_icon(
                                        ui.painter(),
                                        egui::pos2(r.max.x - 14.0, r.center().y),
                                        15.0,
                                        Ico::Check,
                                        theme().link_prose,
                                    );
                                }
                                if resp
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    pick_preset = Some(p.clone());
                                }
                            }
                        };
                        if presets_scroll {
                            egui::ScrollArea::vertical()
                                .id_salt("mm-presets-scroll")
                                .auto_shrink([false, false])
                                .min_scrolled_height(presets_cap)
                                .max_height(presets_cap)
                                .scroll_bar_visibility(
                                    egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                                )
                                .show(ui, |ui| draw_presets(ui, (body_w - 10.0).max(120.0)));
                        } else {
                            draw_presets(ui, body_w);
                        }
                    }

                    if show_basalt {
                        divider(ui);
                        let status_lbl = if b_loading {
                            match h_opt.as_ref().and_then(|h| h.percent) {
                                Some(p) => format!("Basalt · Loading {p}%…"),
                                None => "Basalt · Starting…".to_string(),
                            }
                        } else if b_asleep {
                            "Basalt · Asleep".to_string()
                        } else if b_unloaded {
                            "Basalt · Unloaded".to_string()
                        } else if b_server_ok {
                            "Basalt · Running".to_string()
                        } else {
                            "Basalt · Stopped".to_string()
                        };
                        section_label(ui, &status_lbl);
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                            ui.add_enabled_ui(!b_pending, |ui| {
                                if !b_server_ok && !b_loading && b_has_bin {
                                    if ui_kit::button(ui, "mm-b-start", "Start Basalt", None, true) {
                                        basalt_act = Some("start");
                                    }
                                } else if b_asleep {
                                    if ui_kit::button(ui, "mm-b-wake", "Wake", None, true) {
                                        basalt_act = Some("wake");
                                    }
                                    if ui_kit::button(ui, "mm-b-stop", "Stop", None, false) {
                                        basalt_act = Some("stop");
                                    }
                                } else if b_unloaded {
                                    if ui_kit::button(ui, "mm-b-load", "Load model", None, true) {
                                        basalt_act = Some("load");
                                    }
                                    if ui_kit::button(ui, "mm-b-stop", "Stop", None, false) {
                                        basalt_act = Some("stop");
                                    }
                                } else if b_server_ok && b_is_basalt {
                                    if ui_kit::button(ui, "mm-b-sleep", "Sleep", None, false) {
                                        basalt_act = Some("sleep");
                                    }
                                    if ui_kit::button(ui, "mm-b-unload", "Unload", None, false) {
                                        basalt_act = Some("unload");
                                    }
                                    if ui_kit::button(ui, "mm-b-stop", "Stop", None, false) {
                                        basalt_act = Some("stop");
                                    }
                                } else if b_loading
                                    && ui_kit::button(ui, "mm-b-stop", "Stop", None, false)
                                {
                                    basalt_act = Some("stop");
                                }
                            });
                        });
                    }

                    divider(ui);
                    let (r, resp) =
                        ui.allocate_exact_size(Vec2::new(body_w, 32.0), Sense::click());
                    if resp.hovered() || resp.has_focus() {
                        ui.painter().rect_filled(
                            r,
                            CornerRadius::same(theme().r_ctrl),
                            theme().hover_side,
                        );
                    }
                    if resp.has_focus() {
                        focus_ring(ui, r, theme().r_ctrl);
                    }
                    stroke_icon(
                        ui.painter(),
                        egui::pos2(r.min.x + 14.0, r.center().y),
                        16.0,
                        Ico::Gear,
                        theme().muted,
                    );
                    ui.painter().text(
                        egui::pos2(r.min.x + 30.0, r.center().y),
                        Align2::LEFT_CENTER,
                        "Model settings…",
                        f(T_SMALL),
                        if resp.hovered() || resp.has_focus() {
                            theme().ink
                        } else {
                            theme().soft
                        },
                    );
                    if resp
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        open_settings = true;
                    }
                };

                if need_outer_scroll {
                    egui::ScrollArea::vertical()
                        .id_salt("mm-outer-scroll")
                        .auto_shrink([false, false])
                        .min_scrolled_height(max_inner_h)
                        .max_height(max_inner_h)
                        .scroll_bar_visibility(
                            egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                        )
                        .show(ui, |ui| draw_body(ui, (inner_w - 10.0).max(160.0)));
                } else {
                    draw_body(ui, inner_w);
                }
            },
        );
        if let Some(e) = pick_effort {
            self.set_active_reasoning_effort(e);
            self.composer.model_menu_open = false;
        } else if let Some(m) = pick_model {
            self.cfg.model = m.clone();
            self.settings.model_field = m.clone();
            self.server.model = m;
            self.save_settings_live();
            self.composer.model_menu_open = false;
        } else if let Some(p) = pick_preset {
            self.apply_preset_entry(&p);
            self.composer.model_menu_open = false;
        } else if let Some(act) = basalt_act {
            self.trigger_basalt_action(act);
            self.composer.model_menu_open = false;
        } else if open_settings {
            self.composer.model_menu_open = false;
            self.open_settings();
            self.settings.tab = 0;
        }
        let card_rect = area.response.rect;
        if ctx.input(|i| i.pointer.any_pressed()) {
            if let Some(p) =
                ctx.input(|i| i.pointer.interact_pos().or_else(|| i.pointer.press_origin()))
            {
                let on_anchor = self
                    .composer.model_menu_anchor
                    .map(|a| a.contains(p))
                    .unwrap_or(false);
                if !card_rect.contains(p) && !on_anchor {
                    self.composer.model_menu_open = false;
                }
            }
        }
    }
}
