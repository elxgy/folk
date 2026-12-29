// Bottom dock container, stashed draft tray, interactive approval / question banners, and queued follow-up chips.
use super::centered_lane;
use crate::gui::theme::*;
use crate::gui::ui_kit;
use crate::gui::FolkApp;
use eframe::egui::{
    self, Align, Align2, CornerRadius, Frame, Layout, Margin, RichText, Sense, Vec2,
};

impl FolkApp {
    pub(crate) fn dock(&mut self, ui: &mut egui::Ui) {
        if self.lines.is_empty() && !self.active_is_running() && !self.demo.live_preview {
            self.composer.last_dock_h = None;
            return;
        }
        let lane_w = self.theme_ui.chat_max_w;
        let side_pad = if ui.ctx().viewport_rect().width() < 640.0 {
            16
        } else {
            32
        };
        let resp = egui::Panel::bottom("dock")
            .show_separator_line(false)
            .frame(Frame::new().fill(theme().bg).inner_margin(Margin {
                left: side_pad,
                right: side_pad,
                top: 0,
                bottom: if self.theme_ui.density_compact { 8 } else { 10 },
            }))
            .show(ui, |ui| {
                centered_lane(ui, lane_w, |ui, col, _| {
                    self.interactive_banners(ui, col);
                    self.stash_strip(ui);
                    self.queued_chips(ui);
                    self.composer_card(ui);
                });
            });
        let actual_h = resp.response.rect.height();
        let changed = self
            .composer.last_dock_h
            .map(|prev| (prev - actual_h).abs() > 0.5)
            .unwrap_or(true);
        self.composer.last_dock_h = Some(actual_h);
        if changed {
            ui.ctx().request_discard("dock-height");
        }
    }

    pub(crate) fn stash_strip(&mut self, ui: &mut egui::Ui) {
        if self.composer.stashed_prompts.is_empty() && !self.composer.stash_popup_open {
            return;
        }
        let n = self.composer.stashed_prompts.len();
        let mut restore_idx: Option<usize> = None;
        let mut delete_idx: Option<usize> = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
            let label = if n == 1 {
                "1 stashed".to_string()
            } else {
                format!("{n} stashed")
            };
            let tw = measure_text_w(ui, &label, f(T_MICRO));
            let (br, bresp) = ui.allocate_exact_size(Vec2::new(tw + 32.0, 28.0), Sense::click());
            if self.composer.stash_popup_open || bresp.hovered() || bresp.has_focus() {
                ui.painter().rect_filled(
                    br,
                    CornerRadius::same(theme().r_ctrl),
                    if self.composer.stash_popup_open {
                        theme().sel_side
                    } else {
                        theme().hover_side
                    },
                );
            }
            if bresp.has_focus() {
                focus_ring(ui, br, theme().r_ctrl);
            }
            stroke_icon(
                ui.painter(),
                egui::pos2(br.min.x + 12.0, br.center().y),
                15.0,
                Ico::Bookmark,
                if self.composer.stash_popup_open {
                    theme().ink
                } else {
                    theme().muted
                },
            );
            ui.painter().text(
                egui::pos2(br.min.x + 24.0, br.center().y),
                Align2::LEFT_CENTER,
                &label,
                f(T_MICRO),
                if self.composer.stash_popup_open || bresp.hovered() || bresp.has_focus() {
                    theme().ink
                } else {
                    theme().muted
                },
            );
            if bresp
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                let next_open = !self.composer.stash_popup_open;
                self.close_all_popups();
                self.composer.stash_popup_open = next_open;
            }
        });
        if self.composer.stash_popup_open {
            ui.add_space(6.0);
            let card = Frame::new()
                .fill(theme().raised)
                .corner_radius(CornerRadius::same(theme().r_card))
                .inner_margin(Margin::same(6))
                .shadow(popup_shadow(theme()))
                .show(ui, |ui| {
                    let stash_w = ui.available_width();
                    ui.set_width(stash_w);
                    if self.composer.stashed_prompts.is_empty() {
                        ui.label(
                            RichText::new("No stashed drafts.")
                                .font(f(T_MICRO))
                                .color(theme().muted),
                        );
                    } else {
                        let need_scroll = self.composer.stashed_prompts.len() > 6;
                        let mut draw_stashes = |ui: &mut egui::Ui, rw: f32| {
                            ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                            for (idx, txt) in self.composer.stashed_prompts.iter().enumerate() {
                                let (r, _) =
                                    ui.allocate_exact_size(Vec2::new(rw, 32.0), Sense::hover());
                                let pick_zone = egui::Rect::from_min_max(
                                    r.min,
                                    egui::pos2(r.max.x - 26.0, r.max.y),
                                );
                                let presp = ui
                                    .interact(
                                        pick_zone,
                                        ui.make_persistent_id(("stash-pick", idx)),
                                        Sense::click(),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                let del_zone = egui::Rect::from_center_size(
                                    egui::pos2(r.max.x - 13.0, r.center().y),
                                    Vec2::splat(24.0),
                                );
                                let dresp = ui
                                    .interact(
                                        del_zone,
                                        ui.make_persistent_id(("stash-del", idx)),
                                        Sense::click(),
                                    )
                                    .on_hover_text("Delete stashed draft")
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                if presp.hovered() || presp.has_focus() || dresp.hovered() {
                                    ui.painter().rect_filled(
                                        r,
                                        CornerRadius::same(theme().r_ctrl),
                                        theme().hover_side,
                                    );
                                }
                                if presp.has_focus() {
                                    focus_ring(ui, r, theme().r_ctrl);
                                }
                                ui.painter().text(
                                    egui::pos2(r.min.x + 8.0, r.center().y),
                                    Align2::LEFT_CENTER,
                                    ellipsize(
                                        ui.ctx(),
                                        &collapse_ws(txt),
                                        f(T_SMALL),
                                        (r.width() - 44.0).max(40.0),
                                    ),
                                    f(T_SMALL),
                                    if presp.hovered() || presp.has_focus() {
                                        theme().ink
                                    } else {
                                        theme().soft
                                    },
                                );
                                if presp.clicked() {
                                    restore_idx = Some(idx);
                                }
                                if dresp.hovered() || dresp.has_focus() {
                                    ui.painter().rect_filled(
                                        del_zone,
                                        CornerRadius::same(theme().r_chip),
                                        theme().hover_strong,
                                    );
                                }
                                if dresp.has_focus() {
                                    focus_ring(ui, del_zone, theme().r_chip);
                                }
                                stroke_icon(
                                    ui.painter(),
                                    del_zone.center(),
                                    14.0,
                                    Ico::X,
                                    if dresp.hovered() || dresp.has_focus() {
                                        theme().red
                                    } else {
                                        theme().muted
                                    },
                                );
                                if dresp.clicked() {
                                    delete_idx = Some(idx);
                                }
                            }
                        };
                        if need_scroll {
                            egui::ScrollArea::vertical()
                                .id_salt("stash-scroll")
                                .auto_shrink([false, false])
                                .min_scrolled_height(202.0)
                                .max_height(202.0)
                                .scroll_bar_visibility(
                                    egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                                )
                                .show(ui, |ui| draw_stashes(ui, (stash_w - 10.0).max(120.0)));
                        } else {
                            draw_stashes(ui, stash_w);
                        }
                    }
                });
            ui_kit::paint_top_sheen(ui.painter(), card.response.rect, theme().r_card);
        }
        ui.add_space(6.0);
        if let Some(i) = restore_idx {
            if i < self.composer.stashed_prompts.len() {
                let text = self.composer.stashed_prompts.remove(i);
                self.composer.input = text;
                self.sync_active_draft_text();
                self.composer.stash_popup_open = false;
                self.composer.want_focus = true;
                self.composer.cursor_end = true;
                self.save_settings_live();
            }
        } else if let Some(i) = delete_idx {
            if i < self.composer.stashed_prompts.len() {
                self.composer.stashed_prompts.remove(i);
                if self.composer.stashed_prompts.is_empty() {
                    self.composer.stash_popup_open = false;
                }
                self.save_settings_live();
            }
        }
    }

    pub(crate) fn interactive_banners(&mut self, ui: &mut egui::Ui, col_w: f32) {
        self.oracle_confirm_banner(ui, col_w);
        self.bash_confirm_banner(ui, col_w);
        self.ask_user_banner(ui, col_w);
    }

    fn oracle_confirm_banner(&mut self, ui: &mut egui::Ui, col_w: f32) {
        let active_sd = self.cfg.session_dir.clone();
        let oracle_req = active_sd
            .as_ref()
            .and_then(|sd| {
                self.runs
                    .get(sd)
                    .and_then(|r| r.pending_oracle.as_ref().map(|(req, _)| req.clone()))
            })
            .or_else(|| self.demo.oracle_confirm.clone());
        let Some(req) = oracle_req else {
            return;
        };
        let mut approve = false;
        let mut deny = false;
        let out = Frame::new()
            .fill(theme().raised)
            .corner_radius(CornerRadius::same(theme().r_card))
            .inner_margin(Margin::same(14))
            .show(ui, |ui| {
                let inner_w = (col_w - 28.0).max(160.0);
                ui.set_width(inner_w);
                let meta_txt = format!("{} · {}", req.kind, req.model_label);
                let stack_meta = 18.0
                    + 8.0
                    + measure_text_w(ui, "Oracle approval", fm(T_SMALL))
                    + 16.0
                    + measure_text_w(ui, &meta_txt, f(T_MICRO))
                    > inner_w;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                    stroke_icon(ui.painter(), ir.center(), 17.0, Ico::Shield, theme().warn);
                    ui.label(
                        RichText::new("Oracle approval")
                            .font(fm(T_SMALL))
                            .color(theme().ink),
                    );
                    if !stack_meta {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(&meta_txt)
                                    .font(f(T_MICRO))
                                    .color(theme().muted),
                            );
                        });
                    }
                });
                if stack_meta {
                    ui.add_space(3.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(&meta_txt)
                                .font(f(T_MICRO))
                                .color(theme().muted),
                        )
                        .wrap(),
                    );
                }
                ui.add_space(10.0);
                Frame::new()
                    .fill(theme().bg)
                    .corner_radius(CornerRadius::same(theme().r_ctrl))
                    .inner_margin(Margin::symmetric(12, 9))
                    .show(ui, |ui| {
                        ui.set_width((col_w - 54.0).max(140.0));
                        ui.add(
                            egui::Label::new(
                                RichText::new(truncate(&req.question, 360))
                                    .font(f(T_SMALL))
                                    .color(theme().soft),
                            )
                            .wrap(),
                        );
                    });
                if !req.files.is_empty() || req.include_diff {
                    ui.add_space(7.0);
                    let mut ctx_parts: Vec<&str> = Vec::new();
                    if req.include_diff {
                        ctx_parts.push("git diff");
                    }
                    for file in &req.files {
                        ctx_parts.push(file.as_str());
                    }
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                        let (fr, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                        stroke_icon(ui.painter(), fr.center(), 15.0, Ico::FileText, theme().faint);
                        ui.add(
                            egui::Label::new(
                                RichText::new(ctx_parts.join("  ·  "))
                                    .font(f(T_CAPTION))
                                    .color(theme().muted),
                            )
                            .wrap(),
                        );
                    });
                }
                ui.add_space(10.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(inner_w, 34.0),
                    Layout::right_to_left(Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                        if ui_kit::button(ui, "oracle-approve", "Approve", None, true) {
                            approve = true;
                        }
                        if ui_kit::button(ui, "oracle-deny", "Decline", None, false) {
                            deny = true;
                        }
                    },
                );
            });
        ui_kit::paint_top_sheen(ui.painter(), out.response.rect, theme().r_card);
        ui.add_space(8.0);
        if approve || deny {
            if let Some(sd) = active_sd.as_ref() {
                if let Some(run) = self.runs.get_mut(sd) {
                    if let Some((_, tx)) = run.pending_oracle.take() {
                        let _ = tx.send(approve);
                    }
                }
            }
            self.demo.oracle_confirm = None;
        }
    }

    fn bash_confirm_banner(&mut self, ui: &mut egui::Ui, col_w: f32) {
        let active_sd = self.cfg.session_dir.clone();
        let bash_req = active_sd
            .as_ref()
            .and_then(|sd| {
                self.runs
                    .get(sd)
                    .and_then(|r| r.pending_bash.as_ref().map(|(req, _)| req.clone()))
            })
            .or_else(|| self.demo.bash_confirm.clone());
        let Some(req) = bash_req else {
            return;
        };
        let mut approve = false;
        let mut deny = false;
        let out = Frame::new()
            .fill(theme().raised)
            .corner_radius(CornerRadius::same(theme().r_card))
            .inner_margin(Margin::same(14))
            .show(ui, |ui| {
                let inner_w = (col_w - 28.0).max(160.0);
                ui.set_width(inner_w);
                let stack_reason = 18.0
                    + 8.0
                    + measure_text_w(ui, "Confirm command", fm(T_SMALL))
                    + 16.0
                    + measure_text_w(ui, &req.reason, f(T_MICRO))
                    > inner_w;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                    stroke_icon(ui.painter(), ir.center(), 17.0, Ico::Shield, theme().red);
                    ui.label(
                        RichText::new("Confirm command")
                            .font(fm(T_SMALL))
                            .color(theme().ink),
                    );
                    if !stack_reason {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(&req.reason)
                                    .font(f(T_MICRO))
                                    .color(theme().muted),
                            );
                        });
                    }
                });
                if stack_reason {
                    ui.add_space(3.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(&req.reason)
                                .font(f(T_MICRO))
                                .color(theme().muted),
                        )
                        .wrap(),
                    );
                }
                ui.add_space(10.0);
                Frame::new()
                    .fill(theme().bg)
                    .corner_radius(CornerRadius::same(theme().r_ctrl))
                    .inner_margin(Margin::symmetric(12, 9))
                    .show(ui, |ui| {
                        ui.set_width((col_w - 54.0).max(140.0));
                        ui.add(
                            egui::Label::new(
                                RichText::new(truncate(&req.command, 400))
                                    .font(mono(T_MONO_MICRO))
                                    .color(theme().soft),
                            )
                            .wrap(),
                        );
                    });
                ui.add_space(10.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(inner_w, 34.0),
                    Layout::right_to_left(Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                        if ui_kit::button_destructive(ui, "bash-run", "Run command") {
                            approve = true;
                        }
                        if ui_kit::button(ui, "bash-deny", "Decline", None, false) {
                            deny = true;
                        }
                    },
                );
            });
        ui_kit::paint_top_sheen(ui.painter(), out.response.rect, theme().r_card);
        ui.add_space(8.0);
        if approve || deny {
            if let Some(sd) = active_sd.as_ref() {
                if let Some(run) = self.runs.get_mut(sd) {
                    if let Some((_, tx)) = run.pending_bash.take() {
                        let _ = tx.send(approve);
                    }
                }
            }
            self.demo.bash_confirm = None;
        }
    }

    fn ask_user_banner(&mut self, ui: &mut egui::Ui, col_w: f32) {
        let active_sd = self.cfg.session_dir.clone();
        let mut submit_q: Option<Result<String, String>> = None;
        let is_real_q = active_sd
            .as_ref()
            .and_then(|sd| self.runs.get(sd))
            .map(|r| r.pending_question.is_some())
            .unwrap_or(false);
        let q_view = if is_real_q {
            active_sd.as_ref().and_then(|sd| {
                self.runs.get_mut(sd).and_then(|r| {
                    r.pending_question
                        .as_mut()
                        .map(|(req, _, sel, other)| (req.clone(), sel, other))
                })
            })
        } else {
            self.demo.question
                .as_mut()
                .map(|(req, sel, other)| (req.clone(), sel, other))
        };
        if let Some((req, sel, other)) = q_view {
            if sel.len() != req.options.len() {
                sel.resize(req.options.len(), false);
            }
            let out = Frame::new()
                .fill(theme().raised)
                .corner_radius(CornerRadius::same(theme().r_card))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    let inner_w = (col_w - 28.0).max(160.0);
                    ui.set_width(inner_w);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(&req.header)
                                .font(fm(T_MICRO))
                                .color(theme().muted),
                        );
                        if req.multi_select {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new("Select one or more")
                                        .font(f(T_CAPTION))
                                        .color(theme().muted),
                                );
                            });
                        }
                    });
                    ui.add_space(4.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(&req.question)
                                .font(fm(T_SMALL))
                                .color(theme().ink),
                        )
                        .wrap(),
                    );
                    ui.add_space(8.0);
                    let digit_keys = [
                        egui::Key::Num1,
                        egui::Key::Num2,
                        egui::Key::Num3,
                        egui::Key::Num4,
                        egui::Key::Num5,
                        egui::Key::Num6,
                        egui::Key::Num7,
                        egui::Key::Num8,
                        egui::Key::Num9,
                    ];
                    let text_focused = ui.ctx().text_edit_focused();
                    for (idx, opt) in req.options.iter().enumerate() {
                        let chosen = sel[idx];
                        let row_h = if opt.description.is_empty() { 34.0 } else { 54.0 };
                        let (r, resp) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), row_h),
                            Sense::click(),
                        );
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
                        let ind_center = egui::pos2(r.min.x + 14.0, r.center().y);
                        if req.multi_select {
                            paint_checkbox(ui.painter(), ind_center, chosen, resp.hovered());
                        } else {
                            paint_radio(ui.painter(), ind_center, chosen, resp.hovered());
                        }
                        let tx = r.min.x + 34.0;
                        let text_max = (r.width() - 72.0).max(40.0);
                        if opt.description.is_empty() {
                            ui.painter().text(
                                egui::pos2(tx, r.center().y),
                                Align2::LEFT_CENTER,
                                ellipsize(ui.ctx(), &opt.label, fm(T_SMALL), text_max),
                                fm(T_SMALL),
                                if chosen { theme().ink } else { theme().soft },
                            );
                        } else {
                            ui.painter().text(
                                egui::pos2(tx, r.min.y + 17.0),
                                Align2::LEFT_CENTER,
                                ellipsize(ui.ctx(), &opt.label, fm(T_SMALL), text_max),
                                fm(T_SMALL),
                                if chosen { theme().ink } else { theme().soft },
                            );
                            ui.painter().text(
                                egui::pos2(tx, r.min.y + 38.0),
                                Align2::LEFT_CENTER,
                                ellipsize(ui.ctx(), &opt.description, f(T_MICRO), text_max),
                                f(T_MICRO),
                                theme().muted,
                            );
                        }
                        if idx < digit_keys.len() {
                            let kbd = egui::Rect::from_center_size(
                                egui::pos2(r.max.x - 16.0, r.center().y),
                                Vec2::splat(20.0),
                            );
                            ui.painter().rect_filled(
                                kbd,
                                CornerRadius::same(theme().r_chip),
                                theme().chip_subtle,
                            );
                            ui.painter().text(
                                kbd.center(),
                                Align2::CENTER_CENTER,
                                format!("{}", idx + 1),
                                fm(T_CAPTION),
                                theme().muted,
                            );
                        }
                        let key_hit = !self.any_modal_open
                            && !text_focused
                            && idx < digit_keys.len()
                            && ui.ctx().input_mut(|i| {
                                i.modifiers.is_none()
                                    && i.consume_key(egui::Modifiers::NONE, digit_keys[idx])
                            });
                        if resp
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                            || key_hit
                        {
                            if req.multi_select {
                                sel[idx] = !sel[idx];
                            } else {
                                for s in sel.iter_mut() {
                                    *s = false;
                                }
                                sel[idx] = true;
                            }
                        }
                        ui.add_space(2.0);
                    }
                    ui.add_space(6.0);
                    let oid = ui.make_persistent_id("ask-other-input");
                    let ofoc = ui.memory(|m| m.has_focus(oid));
                    let oresp = ui.add(
                        egui::TextEdit::singleline(other)
                            .id(oid)
                            .hint_text(
                                RichText::new("Other answer (optional)…")
                                    .font(f(T_SMALL))
                                    .color(theme().faint),
                            )
                            .desired_width(ui.available_width().max(80.0))
                            .font(f(T_SMALL))
                            .text_color(theme().ink)
                            .align(Align2::LEFT_CENTER)
                            .frame(text_input_frame(ofoc, false, true)),
                    );
                    ui.add_space(10.0);
                    let mut picked: Vec<String> = req
                        .options
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| sel[*i])
                        .map(|(_, o)| o.label.clone())
                        .collect();
                    if !other.trim().is_empty() {
                        picked.push(other.trim().to_string());
                    }
                    let can_send = !picked.is_empty();
                    if can_send
                        && (oresp.has_focus() || oresp.lost_focus())
                        && ui.ctx().input_mut(|i| {
                            i.modifiers.is_none()
                                && i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                        })
                    {
                        submit_q = Some(Ok(picked.join(", ")));
                    }
                    ui.allocate_ui_with_layout(
                        Vec2::new(inner_w, 34.0),
                        Layout::right_to_left(Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                            ui.add_enabled_ui(can_send, |ui| {
                                if ui_kit::button(ui, "ask-submit", "Submit", None, true)
                                    && can_send
                                {
                                    submit_q = Some(Ok(picked.join(", ")));
                                }
                            });
                            if ui_kit::button(ui, "ask-skip", "Skip", None, false) {
                                submit_q = Some(Err("User skipped the question.".to_string()));
                            }
                        },
                    );
                });
            ui_kit::paint_top_sheen(ui.painter(), out.response.rect, theme().r_card);
            ui.add_space(8.0);
        }
        if let Some(res) = submit_q {
            if is_real_q {
                if let Some(sd) = active_sd.as_ref() {
                    if let Some(run) = self.runs.get_mut(sd) {
                        if let Some((_, tx, _, _)) = run.pending_question.take() {
                            let _ = tx.send(res);
                        }
                    }
                }
            } else {
                self.demo.question = None;
            }
        }
    }

    fn queued_chips(&mut self, ui: &mut egui::Ui) {
        let Some(sd) = self.cfg.session_dir.clone() else {
            return;
        };
        let queued: Vec<(String, Vec<folk::agent::Attachment>)> = self
            .runs
            .get(&sd)
            .map(|r| r.queued.clone())
            .unwrap_or_default();
        if queued.is_empty() {
            return;
        }
        let mut remove_idx: Option<usize> = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            for (idx, (item, atts)) in queued.iter().enumerate() {
                Frame::new()
                    .fill(theme().raised)
                    .corner_radius(CornerRadius::same(theme().r_ctrl))
                    .inner_margin(Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                            ui.label(
                                RichText::new("Queued")
                                    .font(fm(T_CAPTION))
                                    .color(theme().muted),
                            );
                            let disp = if item.trim().is_empty() && !atts.is_empty() {
                                format!(
                                    "{} attachment{}",
                                    atts.len(),
                                    if atts.len() == 1 { "" } else { "s" }
                                )
                            } else if !atts.is_empty() {
                                format!("{} (+{})", truncate(&collapse_ws(item), 38), atts.len())
                            } else {
                                truncate(&collapse_ws(item), 48)
                            };
                            ui.label(RichText::new(disp).font(f(T_MICRO)).color(theme().soft));
                            let (xr, xresp) =
                                ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
                            if xresp.hovered() || xresp.has_focus() {
                                ui.painter().rect_filled(
                                    xr,
                                    CornerRadius::same(theme().r_chip),
                                    theme().hover_side,
                                );
                            }
                            if xresp.has_focus() {
                                focus_ring(ui, xr, theme().r_chip);
                            }
                            stroke_icon(
                                ui.painter(),
                                xr.center(),
                                14.0,
                                Ico::X,
                                if xresp.hovered() || xresp.has_focus() {
                                    theme().red
                                } else {
                                    theme().muted
                                },
                            );
                            if xresp
                                .on_hover_text("Remove queued message")
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .clicked()
                            {
                                remove_idx = Some(idx);
                            }
                        });
                    });
            }
        });
        ui.add_space(6.0);
        if let Some(i) = remove_idx {
            if let Some(run) = self.runs.get_mut(&sd) {
                if i < run.queued.len() {
                    run.queued.remove(i);
                }
            }
        }
    }
}
