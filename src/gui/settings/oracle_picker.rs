// Settings: Floating Oracle model picker popover with search bar and keyboard navigation.
use crate::gui::theme::*;
use crate::gui::ui_kit;
use crate::gui::FolkApp;
use eframe::egui::{self, Align, Align2, CornerRadius, Frame, Layout, Margin, RichText, Sense, Vec2};
use folk::agent;

impl FolkApp {
    pub(crate) fn oracle_model_picker_popup(&mut self, ctx: &egui::Context) {
        if !self.oracle.picker_open || !self.settings.open {
            return;
        }
        let screen = ctx.viewport_rect();
        let w = 380.0_f32.min((screen.width() - 32.0).max(240.0));
        let anchor = self.oracle.picker_anchor;
        let (pos, pivot, avail_h) = if let Some(a) = anchor {
            let x = (a.max.x - w).clamp(
                screen.min.x + 12.0,
                (screen.max.x - w - 12.0).max(screen.min.x + 12.0),
            );
            let space_below = (screen.max.y - 12.0) - (a.max.y + 6.0);
            let space_above = (a.min.y - 6.0) - (screen.min.y + 12.0);
            if space_below >= 360.0 || space_below >= space_above {
                (egui::pos2(x, a.max.y + 6.0), Align2::LEFT_TOP, space_below)
            } else {
                (egui::pos2(x, a.min.y - 6.0), Align2::LEFT_BOTTOM, space_above)
            }
        } else {
            (
                egui::pos2(
                    (screen.center().x - w * 0.5).max(screen.min.x + 12.0),
                    (screen.center().y - 190.0).max(screen.min.y + 20.0),
                ),
                Align2::LEFT_TOP,
                screen.height() - 40.0,
            )
        };
        let list_max_h = (avail_h - 68.0).clamp(110.0, 290.0);

        let pending = self.oracle.probe_pending;
        let probe_err = self.oracle.probe_error.clone();
        let default_slug = self
            .oracle.catalog
            .as_ref()
            .and_then(|c| c.default_model.clone());
        let all_models: Vec<agent::OpenCodeModelInfo> = self
            .oracle.catalog
            .as_ref()
            .map(|c| c.models.clone())
            .unwrap_or_default();
        let current_full = self.cfg.oracle.model.clone();
        let (cur_base, cur_variant) = agent::split_oracle_model_variant(&current_full);
        let cur_base_owned = cur_base.to_string();
        let cur_var_owned = cur_variant.map(str::to_string);

        let mut pick_model: Option<Option<agent::OpenCodeModelInfo>> = None;
        let mut pick_custom: Option<String> = None;
        let mut retry_probe = false;

        ui_kit::popover_card(
            ctx,
            "oracle-model-picker",
            pos,
            pivot,
            w,
            8,
            true,
            true,
            |ui, inner_w| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;

                // Precompute filtered groups so keyboard navigation can consume Up/Down/Enter BEFORE TextEdit.
                let query_raw = self.oracle.filter.trim().to_string();
                let query_low = query_raw.to_lowercase();
                let terms: Vec<&str> = query_low.split_whitespace().collect();

                let default_info = default_slug
                    .as_deref()
                    .and_then(|ds| all_models.iter().find(|m| m.slug == ds));
                let show_default = terms.is_empty() || {
                    let hay = format!(
                        "opencode default {} {}",
                        default_slug.as_deref().unwrap_or(""),
                        default_info.map(|m| m.name.as_str()).unwrap_or("")
                    )
                    .to_lowercase();
                    terms.iter().all(|t| hay.contains(t))
                };

                let filtered: Vec<&agent::OpenCodeModelInfo> = all_models
                    .iter()
                    .filter(|m| {
                        if terms.is_empty() {
                            return true;
                        }
                        let hay = format!("{} {} {}", m.name, m.slug, m.provider).to_lowercase();
                        terms.iter().all(|t| hay.contains(t))
                    })
                    .collect();

                let mut groups: Vec<(String, Vec<&agent::OpenCodeModelInfo>)> = Vec::new();
                let mut group_idx: std::collections::HashMap<&str, usize> =
                    std::collections::HashMap::new();
                for m in filtered {
                    if let Some(&idx) = group_idx.get(m.provider.as_str()) {
                        groups[idx].1.push(m);
                    } else {
                        let idx = groups.len();
                        group_idx.insert(m.provider.as_str(), idx);
                        groups.push((m.provider.clone(), vec![m]));
                    }
                }
                groups.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
                for (_, list) in &mut groups {
                    list.sort_by(|a, b| {
                        a.deprecated
                            .cmp(&b.deprecated)
                            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                    });
                }

                let show_custom = !query_raw.is_empty()
                    && query_raw.contains('/')
                    && !query_raw.chars().any(char::is_whitespace)
                    && !all_models.iter().any(|m| m.slug == query_raw);

                let total_choices = usize::from(show_default)
                    + groups.iter().map(|(_, l)| l.len()).sum::<usize>()
                    + usize::from(show_custom);
                let sel_key = egui::Id::unique("oracle-picker-sel");
                let mut kb_sel = ui
                    .data(|d| d.get_temp::<usize>(sel_key))
                    .unwrap_or(0)
                    .min(total_choices.saturating_sub(1));
                let mut kb_moved = false;
                if total_choices > 0 {
                    let (up, down, enter) = ui.input_mut(|i| {
                        (
                            i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                            i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                            i.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
                        )
                    });
                    if up {
                        kb_sel = if kb_sel == 0 {
                            total_choices - 1
                        } else {
                            kb_sel - 1
                        };
                        kb_moved = true;
                    }
                    if down {
                        kb_sel = (kb_sel + 1) % total_choices;
                        kb_moved = true;
                    }
                    if enter {
                        let mut flat_i = 0usize;
                        let mut matched = false;
                        if show_default {
                            if kb_sel == flat_i {
                                pick_model = Some(None);
                                matched = true;
                            }
                            flat_i += 1;
                        }
                        if !matched {
                            'outer: for (_, list) in &groups {
                                for m in list {
                                    if kb_sel == flat_i {
                                        pick_model = Some(Some((*m).clone()));
                                        matched = true;
                                        break 'outer;
                                    }
                                    flat_i += 1;
                                }
                            }
                        }
                        if !matched && show_custom && kb_sel == flat_i {
                            pick_custom = Some(query_raw.clone());
                        }
                    }
                }

                let sb = ui_kit::search_bar(
                    ui,
                    "oracle-model-search",
                    &mut self.oracle.filter,
                    "Search models or type provider/model…",
                    inner_w,
                    34.0,
                    &mut self.oracle.focus_search,
                    None,
                    true,
                );
                if sb.response.changed() || sb.cleared {
                    kb_sel = 0;
                }

                ui.add_space(6.0);
                ui_kit::hairline(ui, 0.0);
                ui.add_space(4.0);

                let pointer_moved = ui.input(|i| i.pointer.delta().length_sq() > 0.25);
                let mut choice_idx = 0usize;
                let est_list_h = total_choices as f32 * 44.0 + groups.len() as f32 * 28.0;
                let scroll_h = est_list_h.clamp(44.0, list_max_h);

                egui::ScrollArea::vertical()
                    .id_salt("oracle-model-picker-scroll")
                    .min_scrolled_height(scroll_h)
                    .max_height(list_max_h)
                    .auto_shrink([false, est_list_h <= list_max_h])
                    .scroll_bar_visibility(
                        egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                    )
                    .show(ui, |ui| {
                        let row_w = if est_list_h > list_max_h {
                            (inner_w - 10.0).max(160.0)
                        } else {
                            inner_w
                        };
                        ui.set_width(row_w);
                        ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);

                        if pending && all_models.is_empty() {
                            let (rr, _) =
                                ui.allocate_exact_size(Vec2::new(inner_w, 40.0), Sense::hover());
                            ui.painter().text(
                                egui::pos2(rr.min.x + 10.0, rr.center().y),
                                Align2::LEFT_CENTER,
                                "Probing OpenCode models…",
                                f(T_SMALL),
                                theme().muted,
                            );
                        } else if let Some(ref err) = probe_err {
                            if all_models.is_empty() {
                                let first = err
                                    .lines()
                                    .next()
                                    .unwrap_or("Failed to probe OpenCode");
                                Frame::new()
                                    .inner_margin(Margin::symmetric(8, 6))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.vertical(|ui| {
                                                ui.set_width((inner_w - 92.0).max(80.0));
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(first)
                                                            .font(f(T_MICRO))
                                                            .color(theme().red),
                                                    )
                                                    .wrap(),
                                                );
                                            });
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    if ui_kit::button(
                                                        ui,
                                                        "oracle-picker-retry",
                                                        "Retry",
                                                        None,
                                                        false,
                                                    ) {
                                                        retry_probe = true;
                                                    }
                                                },
                                            );
                                        });
                                    });
                            }
                        }

                        if show_default {
                            let my_i = choice_idx;
                            choice_idx += 1;
                            let selected = cur_base_owned.is_empty();
                            let (r, _) =
                                ui.allocate_exact_size(Vec2::new(inner_w, 42.0), Sense::hover());
                            let resp = ui
                                .interact(
                                    r,
                                    ui.make_persistent_id("omp-default"),
                                    Sense::click(),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            if resp.hovered() && pointer_moved {
                                kb_sel = my_i;
                            }
                            let is_kb = kb_sel == my_i;
                            if kb_moved && is_kb {
                                ui.scroll_to_rect(r, None);
                            }
                            let hovered = resp.hovered() || resp.has_focus() || is_kb;
                            if selected || hovered {
                                ui.painter().rect_filled(
                                    r,
                                    CornerRadius::same(theme().r_ctrl),
                                    if selected || is_kb {
                                        theme().sel_side
                                    } else {
                                        theme().hover_side
                                    },
                                );
                            }
                            ui.painter().text(
                                egui::pos2(r.min.x + 10.0, r.min.y + 14.0),
                                Align2::LEFT_CENTER,
                                "OpenCode default",
                                fm(T_SMALL),
                                if selected || hovered {
                                    theme().ink
                                } else {
                                    theme().soft
                                },
                            );
                            let sub = default_slug
                                .as_deref()
                                .unwrap_or("Let OpenCode pick its default model");
                            ui.painter().text(
                                egui::pos2(r.min.x + 10.0, r.min.y + 30.0),
                                Align2::LEFT_CENTER,
                                ellipsize(
                                    ui.ctx(),
                                    sub,
                                    f(T_CAPTION),
                                    (inner_w - 40.0).max(60.0),
                                ),
                                f(T_CAPTION),
                                theme().faint,
                            );
                            if selected {
                                stroke_icon(
                                    ui.painter(),
                                    egui::pos2(r.max.x - 16.0, r.center().y),
                                    15.0,
                                    Ico::Check,
                                    theme().link_prose,
                                );
                            }
                            if resp.has_focus() {
                                ui_kit::focus_ring(ui, r, theme().r_ctrl);
                            }
                            if resp.clicked() {
                                pick_model = Some(None);
                            }
                        }

                        let has_groups = !groups.is_empty();
                        for (gi, (prov, list)) in groups.into_iter().enumerate() {
                            if gi > 0 || show_default {
                                ui.add_space(6.0);
                            }
                            let (hr, _) =
                                ui.allocate_exact_size(Vec2::new(inner_w, 20.0), Sense::hover());
                            ui.painter().text(
                                egui::pos2(hr.min.x + 10.0, hr.center().y),
                                Align2::LEFT_CENTER,
                                &prov,
                                fm(T_CAPTION),
                                theme().faint,
                            );
                            for m in list {
                                let my_i = choice_idx;
                                choice_idx += 1;
                                let selected = cur_base_owned == m.slug;
                                let (r, _) = ui.allocate_exact_size(
                                    Vec2::new(inner_w, 42.0),
                                    Sense::hover(),
                                );
                                let resp = ui
                                    .interact(
                                        r,
                                        ui.make_persistent_id(("omp-m", &m.slug)),
                                        Sense::click(),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                if resp.hovered() && pointer_moved {
                                    kb_sel = my_i;
                                }
                                let is_kb = kb_sel == my_i;
                                if kb_moved && is_kb {
                                    ui.scroll_to_rect(r, None);
                                }
                                let hovered = resp.hovered() || resp.has_focus() || is_kb;
                                if selected || hovered {
                                    ui.painter().rect_filled(
                                        r,
                                        CornerRadius::same(theme().r_ctrl),
                                        if selected || is_kb {
                                            theme().sel_side
                                        } else {
                                            theme().hover_side
                                        },
                                    );
                                }
                                let tag = if m.deprecated {
                                    Some("deprecated")
                                } else if m.is_default {
                                    Some("default")
                                } else {
                                    None
                                };
                                let tag_reserve = if let Some(t) = tag {
                                    measure_text_w(ui, t, f(T_CAPTION)) + 16.0
                                } else {
                                    0.0
                                };
                                let name_max = (inner_w - 42.0 - tag_reserve).max(40.0);
                                let name_disp =
                                    ellipsize(ui.ctx(), &m.name, fm(T_SMALL), name_max);
                                let name_w = measure_text_w(ui, &name_disp, fm(T_SMALL));
                                ui.painter().text(
                                    egui::pos2(r.min.x + 10.0, r.min.y + 14.0),
                                    Align2::LEFT_CENTER,
                                    &name_disp,
                                    fm(T_SMALL),
                                    if m.deprecated && !selected && !hovered {
                                        theme().muted
                                    } else if selected || hovered {
                                        theme().ink
                                    } else {
                                        theme().soft
                                    },
                                );
                                if let Some(t) = tag {
                                    ui.painter().text(
                                        egui::pos2(
                                            r.min.x + 10.0 + name_w + 8.0,
                                            r.min.y + 14.0,
                                        ),
                                        Align2::LEFT_CENTER,
                                        t,
                                        f(T_CAPTION),
                                        if m.deprecated {
                                            theme().red
                                        } else {
                                            theme().faint
                                        },
                                    );
                                }
                                ui.painter().text(
                                    egui::pos2(r.min.x + 10.0, r.min.y + 30.0),
                                    Align2::LEFT_CENTER,
                                    ellipsize(
                                        ui.ctx(),
                                        &m.slug,
                                        f(T_CAPTION),
                                        (inner_w - 40.0).max(60.0),
                                    ),
                                    f(T_CAPTION),
                                    theme().faint,
                                );
                                if selected {
                                    stroke_icon(
                                        ui.painter(),
                                        egui::pos2(r.max.x - 16.0, r.center().y),
                                        15.0,
                                        Ico::Check,
                                        theme().link_prose,
                                    );
                                }
                                if resp.has_focus() {
                                    ui_kit::focus_ring(ui, r, theme().r_ctrl);
                                }
                                if resp.clicked() {
                                    pick_model = Some(Some(m.clone()));
                                }
                            }
                        }

                        if !show_default && !has_groups && !show_custom && !pending {
                            let (rr, _) =
                                ui.allocate_exact_size(Vec2::new(inner_w, 40.0), Sense::hover());
                            ui.painter().text(
                                egui::pos2(rr.min.x + 10.0, rr.center().y),
                                Align2::LEFT_CENTER,
                                "No matching models",
                                f(T_SMALL),
                                theme().muted,
                            );
                        }

                        if show_custom {
                            let my_i = choice_idx;
                            ui.add_space(4.0);
                            ui_kit::hairline(ui, 0.0);
                            ui.add_space(4.0);
                            let (r, _) =
                                ui.allocate_exact_size(Vec2::new(inner_w, 42.0), Sense::hover());
                            let resp = ui
                                .interact(
                                    r,
                                    ui.make_persistent_id("omp-custom"),
                                    Sense::click(),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            if resp.hovered() && pointer_moved {
                                kb_sel = my_i;
                            }
                            let is_kb = kb_sel == my_i;
                            if kb_moved && is_kb {
                                ui.scroll_to_rect(r, None);
                            }
                            let hovered = resp.hovered() || resp.has_focus() || is_kb;
                            if hovered {
                                ui.painter().rect_filled(
                                    r,
                                    CornerRadius::same(theme().r_ctrl),
                                    if is_kb {
                                        theme().sel_side
                                    } else {
                                        theme().hover_side
                                    },
                                );
                            }
                            let lbl = format!("Use \"{query_raw}\"");
                            ui.painter().text(
                                egui::pos2(r.min.x + 10.0, r.min.y + 14.0),
                                Align2::LEFT_CENTER,
                                ellipsize(
                                    ui.ctx(),
                                    &lbl,
                                    fm(T_SMALL),
                                    (inner_w - 24.0).max(60.0),
                                ),
                                fm(T_SMALL),
                                if hovered { theme().ink } else { theme().soft },
                            );
                            ui.painter().text(
                                egui::pos2(r.min.x + 10.0, r.min.y + 30.0),
                                Align2::LEFT_CENTER,
                                "Custom OpenCode model slug",
                                f(T_MICRO),
                                theme().faint,
                            );
                            if resp.has_focus() {
                                ui_kit::focus_ring(ui, r, theme().r_ctrl);
                            }
                            if resp.clicked() {
                                pick_custom = Some(query_raw.clone());
                            }
                        }
                    });
                ui.data_mut(|d| {
                    d.insert_temp(sel_key, kb_sel);
                });
            },
        );

        if retry_probe {
            self.start_oracle_probe(true);
        }
        if let Some(choice) = pick_model {
            self.cfg.oracle.model = match choice {
                None => String::new(),
                Some(m) => {
                    let keep_var = cur_var_owned
                        .as_deref()
                        .filter(|v| m.variants.iter().any(|x| x == v));
                    agent::format_oracle_model_variant(&m.slug, keep_var)
                }
            };
            self.oracle.model_field = self.cfg.oracle.model.clone();
            self.save_settings_live();
            self.oracle.picker_open = false;
            self.oracle.filter.clear();
        } else if let Some(slug) = pick_custom {
            self.cfg.oracle.model = slug.clone();
            self.oracle.model_field = slug;
            self.save_settings_live();
            self.oracle.picker_open = false;
            self.oracle.filter.clear();
        }
    }
}
