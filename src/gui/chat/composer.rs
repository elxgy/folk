// Scrollable zero-flicker composer card with attachment strip, multi-pass trigger,
// circular Send/Stop controls, T3 top sheen, and slim project/git diffstat context strip.
use super::{active_mention_prefix, replace_mention_token, SLASH_COMMANDS};
use crate::gui::persistence::project_name;
use crate::gui::theme::*;
use crate::gui::ui_kit;
use crate::gui::{FolkApp, RpTab};
use eframe::egui::{self, Align2, CornerRadius, Frame, Layout, Margin, RichText, Sense, Vec2};

pub(crate) fn composer_text_height(ui: &egui::Ui, text: &str, te_w: f32) -> f32 {
    let font = f(T_PROSE);
    let row_h = ui.fonts_mut(|fv| fv.row_height(&font));
    let line_h = row_h + ui.spacing().extra_text_line_spacing;
    let wrap_w = (te_w - 4.0).max(40.0);
    let sample = if text.is_empty() {
        "M".to_string()
    } else if text.ends_with('\n') {
        format!("{text} ")
    } else {
        text.to_string()
    };
    let mut job = egui::text::LayoutJob::simple(sample, font, theme().ink, wrap_w);
    job.wrap.max_width = wrap_w;
    job.keep_trailing_whitespace = true;
    for sec in &mut job.sections {
        sec.format.line_height = Some(line_h);
    }
    let galley_h = ui.fonts_mut(|fv| fv.layout_job(job).size().y);
    (galley_h + 10.0).clamp(32.0, 200.0)
}

fn consume_exact_key(
    i: &mut egui::InputState,
    modifiers: egui::Modifiers,
    logical_key: egui::Key,
) -> bool {
    let mut hit = false;
    i.events.retain(|e| {
        if let egui::Event::Key {
            key,
            pressed: true,
            modifiers: m,
            ..
        } = e
        {
            if *key == logical_key && m.matches_exact(modifiers) {
                hit = true;
                return false;
            }
        }
        true
    });
    hit
}

impl FolkApp {
    pub(crate) fn composer_card(&mut self, ui: &mut egui::Ui) {
        let is_running = self.active_is_running();
        let has_text = !self.composer.input.trim().is_empty();
        let has_payload = has_text || !self.composer.pending_attachments.is_empty();

        // Slash-command / @file mention popups (dismissible via Esc without clearing input)
        let popup_dismissed =
            self.composer.popup_dismissed_for.as_deref() == Some(self.composer.input.as_str());
        let custom_cmds = if !popup_dismissed
            && self.composer.input.starts_with('/')
            && !self.composer.input.contains('\n')
            && !self.composer.input.contains(' ')
        {
            self.cached_custom_commands()
        } else {
            Vec::new()
        };
        let slash_matches: Vec<(String, String)> = if !popup_dismissed
            && self.composer.input.starts_with('/')
            && !self.composer.input.contains('\n')
            && !self.composer.input.contains(' ')
        {
            let q = self.composer.input.to_lowercase();
            let mut list: Vec<(String, String)> = SLASH_COMMANDS
                .iter()
                .filter(|(cmd, _)| cmd.starts_with(&q))
                .map(|(cmd, desc)| (cmd.to_string(), desc.to_string()))
                .collect();
            for cc in custom_cmds {
                if cc.name.starts_with(&q) && !list.iter().any(|(c, _)| c == &cc.name) {
                    let desc = if cc.scope == "project" {
                        format!("[project] {}", cc.description)
                    } else {
                        cc.description
                    };
                    list.push((cc.name, desc));
                }
            }
            list
        } else {
            Vec::new()
        };
        let mention_matches: Vec<String> = if !popup_dismissed && slash_matches.is_empty() {
            if let Some(prefix) = active_mention_prefix(&self.composer.input) {
                let p = prefix.to_lowercase();
                self.ensure_file_index();
                self.rp.file_index
                    .iter()
                    .filter(|rel| p.is_empty() || rel.to_lowercase().contains(&p))
                    .take(8)
                    .cloned()
                    .collect()
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };

        let composer_id = ui.make_persistent_id("composer-input");
        let was_focused = ui.memory(|m| m.has_focus(composer_id));
        let mut picked_slash: Option<String> = None;
        let mut slash_via_enter = false;
        let mut slash_nav_moved = false;
        let mut picked_mention: Option<String> = None;
        let mut mention_nav_moved = false;
        let mut popup_consumed_enter = false;
        let mut enter_submit = false;
        let mut queue_submit = false;

        if was_focused && !self.any_modal_open {
            if !slash_matches.is_empty() {
                let sel = self.composer.slash_sel.min(slash_matches.len() - 1);
                ui.ctx().input_mut(|i| {
                    if consume_exact_key(i, egui::Modifiers::NONE, egui::Key::ArrowUp) {
                        self.composer.slash_sel = if sel == 0 {
                            slash_matches.len() - 1
                        } else {
                            sel - 1
                        };
                        slash_nav_moved = true;
                    }
                    if consume_exact_key(i, egui::Modifiers::NONE, egui::Key::ArrowDown) {
                        self.composer.slash_sel = (sel + 1) % slash_matches.len();
                        slash_nav_moved = true;
                    }
                    let sel = self.composer.slash_sel.min(slash_matches.len() - 1);
                    if consume_exact_key(i, egui::Modifiers::NONE, egui::Key::Tab) {
                        picked_slash = Some(slash_matches[sel].0.clone());
                        popup_consumed_enter = true;
                    } else if consume_exact_key(i, egui::Modifiers::NONE, egui::Key::Enter) {
                        picked_slash = Some(slash_matches[sel].0.clone());
                        slash_via_enter = true;
                        popup_consumed_enter = true;
                    }
                });
            } else if !mention_matches.is_empty() {
                let sel = self.composer.mention_sel.min(mention_matches.len() - 1);
                ui.ctx().input_mut(|i| {
                    if consume_exact_key(i, egui::Modifiers::NONE, egui::Key::ArrowUp) {
                        self.composer.mention_sel = if sel == 0 {
                            mention_matches.len() - 1
                        } else {
                            sel - 1
                        };
                        mention_nav_moved = true;
                    }
                    if consume_exact_key(i, egui::Modifiers::NONE, egui::Key::ArrowDown) {
                        self.composer.mention_sel = (sel + 1) % mention_matches.len();
                        mention_nav_moved = true;
                    }
                    let sel = self.composer.mention_sel.min(mention_matches.len() - 1);
                    if consume_exact_key(i, egui::Modifiers::NONE, egui::Key::Tab)
                        || consume_exact_key(i, egui::Modifiers::NONE, egui::Key::Enter)
                    {
                        picked_mention = Some(mention_matches[sel].clone());
                        popup_consumed_enter = true;
                    }
                });
            } else if has_payload {
                ui.ctx().input_mut(|i| {
                    if is_running && consume_exact_key(i, egui::Modifiers::COMMAND, egui::Key::Enter)
                    {
                        queue_submit = true;
                    } else if consume_exact_key(i, egui::Modifiers::NONE, egui::Key::Enter) {
                        enter_submit = true;
                    }
                });
            }
        }

        let mut send_clicked = false;
        let mut stop_clicked = false;
        let mut remove_attach_idx: Option<usize> = None;
        let mut open_lightbox: Option<(std::path::PathBuf, String)> = None;
        let mut open_attach = false;
        let mut toggle_loop_menu = false;
        let mut loop_anchor: Option<egui::Rect> = None;
        let is_hovering_drop = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
        let _ = was_focused;
        let out = Frame::new()
            .fill(theme().raised)
            .corner_radius(CornerRadius::same(theme().r_modal))
            .inner_margin(Margin {
                left: 16,
                right: 12,
                top: 12,
                bottom: 10,
            })
            .show(ui, |ui| {
                ui.set_width((ui.available_width()).max(80.0));
                // Conditional attachment strip (0px when empty)
                if !self.composer.pending_attachments.is_empty() {
                    let ctx_clone = ui.ctx().clone();
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                        for (idx, att) in self.composer.pending_attachments.iter().enumerate() {
                            let thumb = if att.is_image() {
                                crate::gui::load_png_texture(
                                    &ctx_clone,
                                    &mut self.caches.thumb,
                                    &att.saved_path,
                                    160,
                                )
                            } else {
                                None
                            };
                            let shown_name =
                                ellipsize(ui.ctx(), &att.name, f(T_MICRO), 180.0);
                            if let Some((tid, sz)) = thumb {
                                let aspect = (sz[0].max(1) as f32) / (sz[1].max(1) as f32);
                                let thumb_h = 34.0_f32;
                                let thumb_w = (thumb_h * aspect).clamp(26.0, 58.0);
                                Frame::new()
                                    .fill(theme().bg)
                                    .corner_radius(CornerRadius::same(theme().r_ctrl))
                                    .inner_margin(Margin::symmetric(6, 5))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
                                            let (tr, tresp) = ui.allocate_exact_size(
                                                Vec2::new(thumb_w, thumb_h),
                                                Sense::click(),
                                            );
                                            egui::Image::from_texture((
                                                tid,
                                                Vec2::new(thumb_w, thumb_h),
                                            ))
                                            .corner_radius(CornerRadius::same(theme().r_chip))
                                            .paint_at(ui, tr);
                                            if tresp
                                                .on_hover_text("Click to preview")
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .clicked()
                                            {
                                                open_lightbox = Some((
                                                    att.saved_path.clone(),
                                                    att.name.clone(),
                                                ));
                                            }
                                            ui.vertical(|ui| {
                                                ui.spacing_mut().item_spacing = Vec2::new(0.0, 1.0);
                                                ui.label(
                                                    RichText::new(&shown_name)
                                                        .font(fm(T_MICRO))
                                                        .color(theme().ink),
                                                )
                                                .on_hover_text(att.name.as_str());
                                                ui.label(
                                                    RichText::new(att.meta_label())
                                                        .font(f(T_CAPTION))
                                                        .color(theme().muted),
                                                );
                                            });
                                            let (xr, xresp) = ui.allocate_exact_size(
                                                Vec2::splat(20.0),
                                                Sense::click(),
                                            );
                                            let xresp = xresp
                                                .on_hover_text("Remove attachment")
                                                .on_hover_cursor(egui::CursorIcon::PointingHand);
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
                                            if xresp.clicked() {
                                                remove_attach_idx = Some(idx);
                                            }
                                        });
                                    });
                            } else {
                                Frame::new()
                                    .fill(theme().bg)
                                    .corner_radius(CornerRadius::same(theme().r_chip))
                                    .inner_margin(Margin::symmetric(8, 4))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing = Vec2::new(5.0, 0.0);
                                            ui.label(
                                                RichText::new(att.badge_kind())
                                                    .font(fm(T_CAPTION))
                                                    .color(if att.is_image() {
                                                        theme().link_prose
                                                    } else {
                                                        theme().badge_accent
                                                    }),
                                            );
                                            ui.label(
                                                RichText::new(&shown_name)
                                                    .font(f(T_CAPTION))
                                                    .color(theme().soft),
                                            )
                                            .on_hover_text(att.name.as_str());
                                            ui.label(
                                                RichText::new(att.meta_label())
                                                    .font(f(T_CAPTION))
                                                    .color(theme().muted),
                                            );
                                            let (xr, xresp) = ui.allocate_exact_size(
                                                Vec2::splat(20.0),
                                                Sense::click(),
                                            );
                                            let xresp = xresp
                                                .on_hover_text("Remove attachment")
                                                .on_hover_cursor(egui::CursorIcon::PointingHand);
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
                                            if xresp.clicked() {
                                                remove_attach_idx = Some(idx);
                                            }
                                        });
                                    });
                            }
                        }
                    });
                    ui.add_space(6.0);
                }

                if self.composer.reset_undo {
                    reset_text_edit_state(ui.ctx(), composer_id, &self.composer.input);
                    self.composer.reset_undo = false;
                    self.composer.cursor_end = false;
                } else if self.composer.cursor_end {
                    set_text_edit_cursor_end(ui.ctx(), composer_id, &self.composer.input);
                    self.composer.cursor_end = false;
                }

                let avail = ui.available_width();
                let te_w = avail.max(80.0);
                let hint_str = if is_hovering_drop {
                    "Drop files to attach"
                } else if is_running {
                    "Steer now (Enter) · Ctrl+Enter to queue"
                } else {
                    "Ask anything"
                };
                let hint = RichText::new(hint_str)
                    .font(f(T_PROSE))
                    .color(if is_hovering_drop {
                        theme().link
                    } else {
                        theme().faint
                    });
                let want_h = composer_text_height(ui, &self.composer.input, te_w);
                let scrollable = want_h >= 199.5;
                let te = egui::TextEdit::multiline(&mut self.composer.input)
                    .id(composer_id)
                    .return_key(egui::KeyboardShortcut::new(
                        egui::Modifiers::SHIFT,
                        egui::Key::Enter,
                    ))
                    .desired_rows(1)
                    .desired_width(te_w)
                    .min_size(Vec2::new(te_w, 32.0))
                    .hint_text(hint)
                    .font(f(T_PROSE))
                    .text_color(theme().ink)
                    .frame(Frame::new().inner_margin(Margin {
                        left: 2,
                        right: 2,
                        top: 3,
                        bottom: 3,
                    }));
                // Below the 200px cap, render TextEdit directly (no ScrollArea) so Shift+Enter
                // expands its exact height immediately on Pass 0 with zero clipping or scrollbar flash.
                let resp = if scrollable {
                    ui.allocate_ui_with_layout(
                        Vec2::new(te_w, 200.0),
                        Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("composer-scroll")
                                .animated(false)
                                .min_scrolled_height(200.0)
                                .max_height(200.0)
                                .auto_shrink([false, false])
                                .scroll_bar_visibility(
                                    egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                                )
                                .show(ui, |ui| ui.add(te))
                                .inner
                        },
                    )
                    .inner
                } else {
                    ui.add(te)
                };
                let after_h = composer_text_height(ui, &self.composer.input, te_w);
                if (after_h >= 199.5) != scrollable {
                    ui.ctx().request_discard("composer-scroll-mode");
                }
                let composer_focused = resp.has_focus();
                self.composer.focused = composer_focused;
                if self.composer.want_focus && !self.any_modal_open {
                    resp.request_focus();
                    self.composer.want_focus = false;
                }

                ui.add_space(8.0);
                // Quiet T3 utility footer bar (bounded height — never stretches)
                let (foot_r, _) = ui.allocate_exact_size(Vec2::new(avail, 36.0), Sense::hover());
                // Left: `+` attach icon button (32px, aligned to foot_r center)
                let plus_r = egui::Rect::from_min_size(
                    egui::pos2(foot_r.min.x, foot_r.min.y + 2.0),
                    Vec2::splat(32.0),
                );
                if ui_kit::icon_button_at(
                    ui,
                    plus_r,
                    "comp-attach",
                    Ico::Plus,
                    19.0,
                    false,
                    false,
                    true,
                    "Attach image, PDF, or file (Ctrl+V to paste image)",
                ) {
                    open_attach = true;
                }

                // Quiet T3 ghost Multi-pass trigger (32px, borderless at rest)
                let wd_lp = self.cfg.workdir.clone();
                let (lmode, _) = self.effective_loop_mode_for(&wd_lp);
                let loop_label = lmode.label();
                let right_buttons_w = if is_running && has_payload { 86.0 } else { 44.0 };
                let max_pill_w = (avail - 38.0 - right_buttons_w - 8.0).max(0.0);
                if max_pill_w >= 64.0 {
                    let lshown = ellipsize(
                        ui.ctx(),
                        loop_label,
                        fm(T_MICRO),
                        (max_pill_w - 46.0).max(20.0),
                    );
                    let ltw = measure_text_w(ui, &lshown, fm(T_MICRO));
                    let lw = (ltw + 46.0).min(max_pill_w);
                    let lr = egui::Rect::from_min_size(
                        egui::pos2(plus_r.max.x + 6.0, foot_r.min.y + 2.0),
                        Vec2::new(lw, 32.0),
                    );
                    let lresp = ui
                        .interact(lr, ui.make_persistent_id("comp-loop-pill"), Sense::click())
                        .on_hover_text(
                            "Background multi-pass reasoning (Single / Auto / Critique / Parallel)",
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    let l_active = self.composer.loop_menu_open || lresp.hovered() || lresp.has_focus();
                    if l_active {
                        ui.painter().rect_filled(
                            lr,
                            CornerRadius::same(theme().r_ctrl),
                            if self.composer.loop_menu_open {
                                theme().sel_side
                            } else {
                                theme().hover_side
                            },
                        );
                    }
                    if lresp.has_focus() {
                        focus_ring(ui, lr, theme().r_ctrl);
                    }
                    let l_on = lmode != folk::agent::LoopMode::Off;
                    stroke_icon(
                        ui.painter(),
                        egui::pos2(lr.min.x + 14.0, lr.center().y),
                        16.0,
                        Ico::Refresh,
                        if l_on {
                            theme().link_prose
                        } else if l_active {
                            theme().ink
                        } else {
                            theme().muted
                        },
                    );
                    ui.painter().text(
                        egui::pos2(lr.min.x + 28.0, lr.center().y),
                        Align2::LEFT_CENTER,
                        &lshown,
                        fm(T_MICRO),
                        if l_active {
                            theme().ink
                        } else if l_on {
                            theme().soft
                        } else {
                            theme().muted
                        },
                    );
                    stroke_icon(
                        ui.painter(),
                        egui::pos2(lr.max.x - 11.0, lr.center().y),
                        14.0,
                        Ico::ChevDown,
                        if l_active {
                            theme().soft
                        } else {
                            theme().muted
                        },
                    );
                    loop_anchor = Some(lr);
                    if lresp.clicked() {
                        toggle_loop_menu = true;
                    }
                }

                // Right: Send / Stop button cluster (36px T3 circular send button)
                let srect = egui::Rect::from_min_size(
                    egui::pos2(foot_r.max.x - 36.0, foot_r.min.y),
                    Vec2::splat(36.0),
                );
                if is_running && has_payload {
                    let st_r = egui::Rect::from_min_size(
                        egui::pos2(srect.min.x - 42.0, foot_r.min.y),
                        Vec2::splat(36.0),
                    );
                    let st_resp = ui
                        .interact(
                            st_r,
                            ui.make_persistent_id("comp-stop-inline"),
                            Sense::click(),
                        )
                        .on_hover_text("Stop (Esc)")
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    let fill = if st_resp.hovered() || st_resp.has_focus() {
                        theme().destructive_hover
                    } else {
                        theme().destructive
                    };
                    ui.painter().circle_filled(st_r.center(), 18.0, fill);
                    stroke_icon(
                        ui.painter(),
                        st_r.center(),
                        16.0,
                        Ico::Square,
                        theme().destructive_fg,
                    );
                    if st_resp.has_focus() {
                        focus_ring_color(ui, st_r, 18, theme().destructive_fg);
                    }
                    if st_resp.clicked() {
                        stop_clicked = true;
                    }
                }
                let stop_only = is_running && !has_payload;
                let empty = !is_running && !has_payload;
                let tip = if stop_only {
                    "Stop (Esc)"
                } else if is_running && has_payload {
                    "Click to steer now (Enter) · Ctrl+click to queue"
                } else if empty {
                    "Write a message or attach a file"
                } else {
                    "Send (Enter)"
                };
                let sresp = ui
                    .interact(
                        srect,
                        ui.make_persistent_id("comp-send-btn"),
                        if empty { Sense::hover() } else { Sense::click() },
                    )
                    .on_hover_text(tip)
                    .on_hover_cursor(if empty {
                        egui::CursorIcon::Default
                    } else {
                        egui::CursorIcon::PointingHand
                    });
                let (fill, glyph) = if empty {
                    (theme().track, theme().muted)
                } else if stop_only {
                    (
                        if sresp.hovered() || sresp.has_focus() {
                            theme().destructive_hover
                        } else {
                            theme().destructive
                        },
                        theme().destructive_fg,
                    )
                } else if sresp.hovered() || sresp.has_focus() {
                    (theme().send_hover, theme().primary_fg)
                } else {
                    (theme().link, theme().primary_fg)
                };
                ui.painter().circle_filled(srect.center(), 18.0, fill);
                stroke_icon(
                    ui.painter(),
                    srect.center(),
                    if stop_only { 16.0 } else { 18.0 },
                    if stop_only {
                        Ico::Square
                    } else {
                        Ico::ArrowUp
                    },
                    glyph,
                );
                if !empty && sresp.has_focus() {
                    focus_ring_color(
                        ui,
                        srect,
                        18,
                        if stop_only {
                            theme().destructive_fg
                        } else {
                            theme().primary_fg
                        },
                    );
                }
                if !empty && sresp.clicked() {
                    if stop_only {
                        stop_clicked = true;
                    } else if has_payload {
                        if is_running && ui.input(|i| i.modifiers.command) {
                            queue_submit = true;
                        } else {
                            send_clicked = true;
                        }
                    }
                }
            });

        let rect = out.response.rect;
        if is_hovering_drop {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(theme().r_modal),
                with_alpha(theme().link, 24),
            );
        }

        // Slim 22px T3 context strip bare on theme().bg directly below the composer card.
        self.composer_context_strip(ui, rect.width());

        if let Some(idx) = remove_attach_idx {
            if idx < self.composer.pending_attachments.len() {
                self.composer.pending_attachments.remove(idx);
            }
        }
        if let Some(lb) = open_lightbox {
            self.lightbox_image = Some(lb);
        }
        if open_attach {
            self.open_attach_picker();
        }
        if let Some(a) = loop_anchor {
            self.composer.loop_menu_anchor = Some(a);
        }
        if toggle_loop_menu {
            let next_open = !self.composer.loop_menu_open;
            self.close_all_popups();
            self.composer.loop_menu_open = next_open;
        }
        if loop_anchor.is_some() {
            self.composer.loop_menu_card_top = Some(rect.min.y);
        }
        if is_hovering_drop {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(theme().r_modal),
                with_alpha(theme().link, 24),
            );
        }

        // Re-check popup eligibility after TextEdit mutated `self.composer.input` (so Shift+Enter
        // immediately hides the slash popup on the exact same frame) and gate on `!any_modal_open`.
        let show_slash_now = !self.any_modal_open
            && !slash_matches.is_empty()
            && self.composer.input.starts_with('/')
            && !self.composer.input.contains('\n')
            && !self.composer.input.contains(' ');
        let show_mention_now = !self.any_modal_open
            && !show_slash_now
            && !mention_matches.is_empty()
            && active_mention_prefix(&self.composer.input).is_some();

        if show_slash_now || show_mention_now {
            let popup_res = self.render_composer_popups(
                ui,
                rect,
                if show_slash_now { &slash_matches } else { &[] },
                if show_mention_now {
                    &mention_matches
                } else {
                    &[]
                },
                slash_nav_moved,
                mention_nav_moved,
            );
            if let Some(cmd) = popup_res.picked_slash {
                picked_slash = Some(cmd);
            }
            if let Some(rel) = popup_res.picked_mention {
                picked_mention = Some(rel);
            }
        }

        if let Some(cmd) = picked_slash {
            if slash_via_enter && self.composer.input.trim() == cmd {
                self.composer.input.clear();
                self.run_slash_command(&cmd);
            } else if matches!(
                cmd.as_str(),
                "/compact"
                    | "/effort"
                    | "/checkpoint"
                    | "/oracle"
                    | "/oracle-plan"
                    | "/plan-oracle"
                    | "/passes"
                    | "/loop"
                    | "/verify"
            ) || !SLASH_COMMANDS.iter().any(|(name, _)| *name == cmd.as_str())
            {
                self.composer.input = format!("{cmd} ");
                set_text_edit_cursor_end(ui.ctx(), composer_id, &self.composer.input);
                self.composer.cursor_end = true;
            } else {
                self.composer.input.clear();
                self.run_slash_command(&cmd);
            }
            self.composer.want_focus = true;
            popup_consumed_enter = true;
        } else if let Some(rel) = picked_mention {
            self.composer.input = replace_mention_token(&self.composer.input, &rel);
            set_text_edit_cursor_end(ui.ctx(), composer_id, &self.composer.input);
            self.composer.cursor_end = true;
            self.composer.mention_sel = 0;
            self.composer.want_focus = true;
            popup_consumed_enter = true;
        }

        if stop_clicked {
            self.stop_active_run();
        } else if queue_submit && has_payload {
            if self.composer.input.split_whitespace().next() == Some("/widget") {
                self.submit();
            } else {
                let task = self.composer.input.trim_end().to_string();
                self.composer.input.clear();
                self.queue_followup(task);
                self.composer.want_focus = true;
            }
        } else if (send_clicked || (enter_submit && !popup_consumed_enter)) && has_payload {
            if is_running && !self.composer.input.trim_start().starts_with('/') {
                let text = self.composer.input.trim_end().to_string();
                self.composer.input.clear();
                self.steer_active_run(text);
                self.composer.want_focus = true;
            } else {
                self.submit();
            }
        }
    }

    /// Slim 22px project/branch & clickable git diffstat context strip bare on `theme().bg`
    /// directly beneath the composer card (fixed height keeps Shift+Enter dock tracking exact).
    fn composer_context_strip(&mut self, ui: &mut egui::Ui, strip_w: f32) {
        ui.add_space(4.0);
        let w = strip_w.max(120.0);
        let (sr, _) = ui.allocate_exact_size(Vec2::new(w, 22.0), Sense::hover());
        let cy = sr.center().y;
        let wd_str = self.cfg.workdir.display().to_string();
        let proj_raw = project_name(Some(&wd_str));

        let git_info = self
            .git.status
            .as_ref()
            .filter(|gs| gs.workdir == self.cfg.workdir)
            .map(|gs| {
                let added: usize = gs.changed.iter().map(|c| c.added).sum();
                let removed: usize = gs.changed.iter().map(|c| c.removed).sum();
                (gs.branch.clone(), gs.changed.len(), added, removed)
            });

        let mut open_changes = false;
        let mut right_reserve = 8.0f32;
        if let Some((_, file_cnt, added, removed)) = git_info.as_ref() {
            if *file_cnt > 0 {
                let font = f(T_CAPTION);
                let has_lines = *added > 0 || *removed > 0;
                let add_s = format!("+{added}");
                let rem_s = format!("-{removed}");
                let fallback_s = format!(
                    "{file_cnt} file{}",
                    if *file_cnt == 1 { "" } else { "s" }
                );
                let add_w = if has_lines {
                    measure_text_w(ui, &add_s, font.clone())
                } else {
                    0.0
                };
                let rem_w = if has_lines {
                    measure_text_w(ui, &rem_s, font.clone())
                } else {
                    0.0
                };
                let chip_w = if has_lines {
                    add_w + 6.0 + rem_w + 14.0
                } else {
                    measure_text_w(ui, &fallback_s, font.clone()) + 14.0
                };
                let chip_r = egui::Rect::from_min_size(
                    egui::pos2((sr.max.x - 4.0 - chip_w).max(sr.min.x + 80.0), sr.min.y + 1.0),
                    Vec2::new(chip_w, 20.0),
                );
                let tip = format!(
                    "{file_cnt} changed file{} (+{added} -{removed}) — click to view Changes",
                    if *file_cnt == 1 { "" } else { "s" }
                );
                let resp = ui
                    .interact(
                        chip_r,
                        ui.make_persistent_id("comp-ctx-diffstat"),
                        Sense::click(),
                    )
                    .on_hover_text(tip)
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let active = resp.hovered() || resp.has_focus();
                if active {
                    ui.painter().rect_filled(
                        chip_r,
                        CornerRadius::same(theme().r_chip),
                        theme().hover_side,
                    );
                }
                if resp.has_focus() {
                    focus_ring(ui, chip_r, theme().r_chip);
                }
                if has_lines {
                    let x0 = chip_r.min.x + 7.0;
                    ui.painter().text(
                        egui::pos2(x0, cy),
                        Align2::LEFT_CENTER,
                        &add_s,
                        font.clone(),
                        theme().ok,
                    );
                    ui.painter().text(
                        egui::pos2(x0 + add_w + 6.0, cy),
                        Align2::LEFT_CENTER,
                        &rem_s,
                        font,
                        theme().red,
                    );
                } else {
                    ui.painter().text(
                        chip_r.center(),
                        Align2::CENTER_CENTER,
                        &fallback_s,
                        font,
                        if active { theme().ink } else { theme().muted },
                    );
                }
                if resp.clicked() {
                    open_changes = true;
                }
                right_reserve = chip_w + 16.0;
            }
        }

        // Left: Folder + project name (and GitBranch + branch when in a git repo)
        let mut x = sr.min.x + 6.0;
        let max_x = (sr.max.x - right_reserve).max(x + 40.0);
        let branch = git_info
            .as_ref()
            .map(|(b, _, _, _)| b.as_str())
            .filter(|b| !b.is_empty());

        stroke_icon(
            ui.painter(),
            egui::pos2(x + 6.0, cy),
            12.5,
            Ico::Folder,
            theme().faint,
        );
        x += 17.0;
        let proj_cap = if branch.is_some() {
            ((max_x - x) * 0.45).clamp(40.0, 180.0)
        } else {
            (max_x - x).max(40.0)
        };
        let proj_shown = ellipsize(ui.ctx(), &proj_raw, f(T_CAPTION), proj_cap);
        let proj_w = measure_text_w(ui, &proj_shown, f(T_CAPTION));
        ui.painter().text(
            egui::pos2(x, cy),
            Align2::LEFT_CENTER,
            &proj_shown,
            f(T_CAPTION),
            theme().muted,
        );
        x += proj_w;

        if let Some(br) = branch {
            let rem = max_x - x;
            if rem >= 56.0 {
                ui.painter().text(
                    egui::pos2(x + 6.0, cy),
                    Align2::LEFT_CENTER,
                    "·",
                    f(T_CAPTION),
                    theme().faint,
                );
                x += 15.0;
                stroke_icon(
                    ui.painter(),
                    egui::pos2(x + 6.0, cy),
                    12.5,
                    Ico::GitBranch,
                    theme().faint,
                );
                x += 16.0;
                let br_max = (max_x - x).max(24.0);
                let br_shown = ellipsize(ui.ctx(), br, f(T_CAPTION), br_max);
                ui.painter().text(
                    egui::pos2(x, cy),
                    Align2::LEFT_CENTER,
                    &br_shown,
                    f(T_CAPTION),
                    theme().muted,
                );
            }
        }

        if open_changes {
            let vw = ui.ctx().viewport_rect().width();
            self.show_workspace_panel(vw);
            self.set_rp_tab(RpTab::Changes);
        }
    }
}
