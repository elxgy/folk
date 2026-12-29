use crate::gui::theme::*;
use crate::gui::ui_kit;
use crate::gui::FolkApp;
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, Frame, Layout, Margin, Sense, Stroke, Vec2,
};
use folk::agent;
use folk::json::Value;
use std::fs;

const PRUNE_MIN_CHARS: usize = 1500;
const PRUNED_PREFIX: &str = "[Pruned earlier tool output]";

fn extract_spill_hint(content: &str) -> Option<String> {
    let needle = "full output saved to ";
    let idx = content.find(needle)?;
    let rest = &content[idx + needle.len()..];
    let path = rest[..rest.find(']').unwrap_or(rest.len())].trim();
    (!path.is_empty()).then(|| format!("(full output saved to {path})"))
}

impl FolkApp {
    pub(super) fn rp_context_meter(&mut self, ui: &mut egui::Ui) {
        let w = ui.available_width();
        let win = self.server.ctx_window;
        let ratio = if win > 0 {
            (self.rp.ctx_tokens as f32 / win as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let pct_round = (ratio * 100.0).round() as u32;

        // T3-Code calm palette: neutral muted <80%, warn >=80%, red >=90%.
        let (bar_col, val_col) = if win == 0 {
            (
                theme().track,
                if self.rp.ctx_tokens > 0 {
                    theme().soft
                } else {
                    theme().faint
                },
            )
        } else if ratio >= 0.90 {
            (theme().red, theme().red)
        } else if ratio >= 0.80 {
            (theme().warn, theme().warn)
        } else {
            (theme().muted, theme().soft)
        };

        let (sys_t, chat_t, tool_t) = self.rp.ctx_breakdown.scaled_to(self.rp.ctx_tokens);
        let compact_at = (self.cfg.compact && win > 16_384).then(|| {
            if self.cfg.compact_threshold > 0 {
                self.cfg.compact_threshold.min(win)
            } else {
                win - 16_384
            }
        });
        let compact_target = match compact_at {
            None => "off".to_string(),
            Some(at) => format!(
                "{} ({}%)",
                fmt_tokens_compact(at),
                ((at as f32 / win as f32) * 100.0).round() as u32
            ),
        };

        // Single 24px row: [> Context] [--- 3px hairline bar ---] [42k / 200k]
        let (row_r, row_resp) = ui.allocate_exact_size(Vec2::new(w, 24.0), Sense::click());
        let row_resp = row_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        let active = row_resp.hovered() || row_resp.has_focus();
        if active {
            ui.painter().rect_filled(
                row_r,
                CornerRadius::same(theme().r_chip),
                theme().hover_side,
            );
        }
        if row_resp.has_focus() {
            ui_kit::focus_ring(ui, row_r, theme().r_chip);
        }

        let cy = row_r.center().y;
        stroke_icon(
            ui.painter(),
            egui::pos2(row_r.min.x + 8.0, cy),
            11.0,
            if self.rp.ctx_expanded {
                Ico::ChevDown
            } else {
                Ico::ChevRight
            },
            if active { theme().soft } else { theme().faint },
        );
        let lbl_x = row_r.min.x + 17.0;
        let lbl_w = measure_text_w(ui, "Context", f(T_CAPTION));
        ui.painter().text(
            egui::pos2(lbl_x, cy),
            Align2::LEFT_CENTER,
            "Context",
            f(T_CAPTION),
            if active { theme().ink } else { theme().muted },
        );

        let val_txt = if win == 0 {
            if self.rp.ctx_tokens > 0 {
                format!(
                    "{}{}",
                    if self.rp.ctx_measured { "" } else { "~" },
                    fmt_tokens_compact(self.rp.ctx_tokens),
                )
            } else {
                "Unavailable".to_string()
            }
        } else if self.rp.ctx_tokens == 0 {
            format!("0 / {}", fmt_tokens_compact(win))
        } else {
            format!(
                "{}{} / {}",
                if self.rp.ctx_measured { "" } else { "~" },
                fmt_tokens_compact(self.rp.ctx_tokens),
                fmt_tokens_compact(win)
            )
        };
        let val_font = f(T_CAPTION);
        let val_w = measure_text_w(ui, &val_txt, val_font.clone());
        ui.painter().text(
            egui::pos2(row_r.max.x - 4.0, cy),
            Align2::RIGHT_CENTER,
            &val_txt,
            val_font,
            val_col,
        );

        let bar_x0 = lbl_x + lbl_w + 10.0;
        let bar_w = row_r.max.x - 4.0 - val_w - 10.0 - bar_x0;
        if bar_w >= 24.0 {
            let track =
                egui::Rect::from_min_size(egui::pos2(bar_x0, cy - 1.5), Vec2::new(bar_w, 3.0));
            ui.painter().rect_filled(
                track,
                CornerRadius::same(2),
                if win == 0 {
                    with_alpha(theme().track, 120)
                } else {
                    theme().track
                },
            );
            if win > 0 && self.rp.ctx_tokens > 0 {
                let fill_w = (track.width() * ratio).clamp(3.0, track.width());
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(track.min, Vec2::new(fill_w, 3.0)),
                    CornerRadius::same(2),
                    bar_col,
                );
            }
            if let Some(at) = compact_at {
                let tx = track.min.x + track.width() * (at as f32 / win as f32).clamp(0.0, 1.0);
                ui.painter().line_segment(
                    [egui::pos2(tx, cy - 4.0), egui::pos2(tx, cy + 4.0)],
                    Stroke::new(1.0, with_alpha(theme().tick, 185)),
                );
            }
        }

        let tip = if win > 0 {
            let mut lines = vec![format!(
                "Context: {}{} / {} tokens ({pct_round}%)",
                if self.rp.ctx_measured { "" } else { "~" },
                fmt_k(self.rp.ctx_tokens),
                fmt_k(win)
            )];
            if self.rp.ctx_tokens > 0 {
                lines.push(format!(
                    "System {} · Chat {} · Tools {}",
                    fmt_tokens_compact(sys_t),
                    fmt_tokens_compact(chat_t),
                    fmt_tokens_compact(tool_t)
                ));
            }
            if let Some(r) = self.last_timings.cache_hit_ratio() {
                lines.push(format!(
                    "KV cache: {}% · {:.0} / {:.1} tok/s",
                    (r * 100.0).round() as usize,
                    self.last_timings.prompt_per_second,
                    self.last_timings.predicted_per_second
                ));
            }
            if self.rp.ctx_breakdown.prunable_count > 0 {
                lines.push(format!(
                    "{} prunable tool output{} (~{})",
                    self.rp.ctx_breakdown.prunable_count,
                    if self.rp.ctx_breakdown.prunable_count == 1 {
                        ""
                    } else {
                        "s"
                    },
                    fmt_tokens_compact(self.rp.ctx_breakdown.prunable_tokens)
                ));
            }
            lines.push(format!("Auto-compact: {compact_target}"));
            lines.push(
                if self.rp.ctx_expanded {
                    "Click to hide breakdown"
                } else {
                    "Click to inspect breakdown"
                }
                .to_string(),
            );
            lines.join("\n")
        } else if self.rp.ctx_tokens > 0 {
            format!(
                "Context: {}{} tokens (server context window unknown until connected)",
                if self.rp.ctx_measured { "" } else { "~" },
                fmt_k(self.rp.ctx_tokens)
            )
        } else {
            "Context window unknown until the server answers".to_string()
        };
        if row_resp.on_hover_text(tip).clicked() {
            self.rp.ctx_expanded = !self.rp.ctx_expanded;
        }
        if !self.rp.ctx_expanded {
            return;
        }

        ui.add_space(6.0);
        let mut do_compact = false;
        let mut do_prune = false;

        Frame::new()
            .inner_margin(Margin::symmetric(4, 2))
            .show(ui, |ui| {
                let inner_w = (w - 8.0).max(120.0);
                ui.set_width(inner_w);
                ui.spacing_mut().item_spacing = Vec2::new(0.0, 6.0);

                let denom = win.max(self.rp.ctx_tokens).max(1) as f32;
                let cat_row = |ui: &mut egui::Ui,
                               label: &str,
                               tokens: usize,
                               extra: Option<&str>,
                               col: Color32,
                               vc: Color32| {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(inner_w, 24.0), Sense::hover());
                    let top_y = r.min.y + 7.5;
                    let val_s = match extra {
                        Some(ex) => format!("{} ({ex})", fmt_tokens_compact(tokens)),
                        None => fmt_tokens_compact(tokens),
                    };
                    let vw = measure_text_w(ui, &val_s, f(T_CAPTION));
                    ui.painter().text(
                        egui::pos2(r.min.x, top_y),
                        Align2::LEFT_CENTER,
                        ellipsize(
                            ui.ctx(),
                            label,
                            f(T_CAPTION),
                            (r.width() - vw - 10.0).max(40.0),
                        ),
                        f(T_CAPTION),
                        theme().muted,
                    );
                    ui.painter().text(
                        egui::pos2(r.max.x, top_y),
                        Align2::RIGHT_CENTER,
                        &val_s,
                        f(T_CAPTION),
                        vc,
                    );
                    let bar_r = egui::Rect::from_min_size(
                        egui::pos2(r.min.x, r.max.y - 4.0),
                        Vec2::new(r.width(), 3.0),
                    );
                    ui.painter()
                        .rect_filled(bar_r, CornerRadius::same(2), theme().track);
                    if tokens > 0 {
                        let fw = (bar_r.width() * (tokens as f32 / denom).clamp(0.0, 1.0))
                            .clamp(2.5, bar_r.width());
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(bar_r.min, Vec2::new(fw, 3.0)),
                            CornerRadius::same(2),
                            col,
                        );
                    }
                };

                cat_row(
                    ui,
                    "System & prompt",
                    sys_t,
                    None,
                    theme().muted,
                    theme().soft,
                );
                cat_row(ui, "Conversation", chat_t, None, theme().link, theme().soft);
                let prunable_note = (self.rp.ctx_breakdown.prunable_count > 0)
                    .then(|| format!("{} prunable", self.rp.ctx_breakdown.prunable_count));
                let has_prunable = self.rp.ctx_breakdown.prunable_count > 0;
                cat_row(
                    ui,
                    "Tool outputs",
                    tool_t,
                    prunable_note.as_deref(),
                    if has_prunable {
                        theme().warn
                    } else {
                        theme().badge_accent
                    },
                    if has_prunable {
                        theme().warn
                    } else {
                        theme().soft
                    },
                );

                ui.add_space(3.0);

                let meta_row = |ui: &mut egui::Ui, k: &str, v: &str, vc: Color32| {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(inner_w, 17.0), Sense::hover());
                    let vw = measure_text_w(ui, v, f(T_CAPTION));
                    ui.painter().text(
                        egui::pos2(r.min.x, r.center().y),
                        Align2::LEFT_CENTER,
                        ellipsize(ui.ctx(), k, f(T_CAPTION), (r.width() - vw - 8.0).max(32.0)),
                        f(T_CAPTION),
                        theme().muted,
                    );
                    ui.painter().text(
                        egui::pos2(r.max.x, r.center().y),
                        Align2::RIGHT_CENTER,
                        v,
                        f(T_CAPTION),
                        vc,
                    );
                };

                if win > 0 {
                    let free = win.saturating_sub(self.rp.ctx_tokens);
                    let free_pct = ((free as f32 / win as f32) * 100.0).round() as u32;
                    meta_row(
                        ui,
                        "Free headroom",
                        &format!("{} ({free_pct}%)", fmt_tokens_compact(free)),
                        theme().soft,
                    );
                }
                meta_row(ui, "Auto-compact", &compact_target, theme().muted);
                if self.server.slots > 0 {
                    let parallel = agent::subagent_concurrency(self.server.slots);
                    let slots_lbl = if self.server.slots >= 2 {
                        format!("{} (up to {} parallel)", self.server.slots, parallel)
                    } else {
                        "1 (sequential)".to_string()
                    };
                    meta_row(ui, "Slots", &slots_lbl, theme().muted);
                }
                if self.last_timings.prompt_per_second > 0.1
                    || self.last_timings.predicted_per_second > 0.1
                {
                    meta_row(
                        ui,
                        "Prompt / generation",
                        &format!(
                            "{:.0} / {:.1} tok/s",
                            self.last_timings.prompt_per_second,
                            self.last_timings.predicted_per_second
                        ),
                        theme().muted,
                    );
                }
                if self.last_timings.has_data() {
                    meta_row(
                        ui,
                        "KV tokens",
                        &format!(
                            "{} hit / {} eval",
                            fmt_tokens_compact(self.last_timings.cache_n),
                            fmt_tokens_compact(self.last_timings.prompt_n)
                        ),
                        theme().muted,
                    );
                }

                if self.cfg.session_dir.is_some()
                    && !self.active_is_running()
                    && self.rp.ctx_tokens > 0
                {
                    ui.add_space(2.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(inner_w, 32.0),
                        Layout::right_to_left(Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                            if ui_kit::button(ui, "rp-ctx-compact", "Compact", None, false) {
                                do_compact = true;
                            }
                            if has_prunable
                                && ui_kit::button(ui, "rp-ctx-prune", "Prune tools", None, false)
                            {
                                do_prune = true;
                            }
                        },
                    );
                }
            });

        if do_prune {
            self.prune_session_tool_outputs();
        }
        if do_compact {
            self.run_slash_command("/compact");
        }
    }

    /// Prune bulky tool outputs in the active session transcript (preserving head/tail + spill hints).
    fn prune_session_tool_outputs(&mut self) {
        let Some(sd) = self.cfg.session_dir.clone() else {
            return;
        };
        if self.active_is_running() {
            self.toast("Wait for the current run to finish first", true);
            return;
        }
        let tx_path = sd.join("transcript.json");
        let mut msgs = agent::load_transcript_file(&tx_path);
        if msgs.is_empty() {
            self.toast("Nothing to prune", false);
            return;
        }
        let mut seen_turns = 0usize;
        let mut cutoff = 0usize;
        for (idx, m) in msgs.iter().enumerate().rev() {
            let role = m.get_str("role").unwrap_or("");
            let is_tool_turn = role == "assistant"
                && m.get("tool_calls")
                    .and_then(|c| c.as_arr())
                    .map(|a| !a.is_empty())
                    .unwrap_or(false);
            if is_tool_turn || role == "user" {
                seen_turns += 1;
                if seen_turns >= 2 {
                    cutoff = idx;
                    break;
                }
            }
        }
        let is_bulky_tool = |m: &Value| {
            m.get_str("role") == Some("tool")
                && !m
                    .get_str("content")
                    .unwrap_or("")
                    .starts_with(PRUNED_PREFIX)
                && m.get_str("content").unwrap_or("").chars().count() >= PRUNE_MIN_CHARS
        };
        let limit = if msgs.iter().take(cutoff).any(is_bulky_tool) {
            cutoff
        } else {
            msgs.len()
        };

        let mut pruned = 0usize;
        let mut saved_chars = 0usize;
        for m in msgs.iter_mut().take(limit) {
            if !is_bulky_tool(m) {
                continue;
            }
            let orig = m.get_str("content").unwrap_or("").to_string();
            let total_chars = orig.chars().count();
            let head: String = orig.chars().take(320).collect();
            let tail: String = orig
                .chars()
                .rev()
                .take(240)
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            let omitted = total_chars.saturating_sub(560);
            let mut replacement =
                format!("{PRUNED_PREFIX}\n{head}\n... [pruned {omitted} chars] ...\n{tail}");
            if let Some(hint) = extract_spill_hint(&orig) {
                if !replacement.contains(&hint) {
                    replacement.push('\n');
                    replacement.push_str(&hint);
                }
            }
            let new_chars = replacement.chars().count();
            if new_chars < total_chars {
                if let Value::Obj(ref mut pairs) = m {
                    if let Some((_, val)) = pairs.iter_mut().find(|(k, _)| k == "content") {
                        *val = Value::str(replacement);
                        pruned += 1;
                        saved_chars += total_chars - new_chars;
                    }
                }
            }
        }
        if pruned == 0 {
            self.toast("No bulky tool outputs to prune", false);
            return;
        }
        let tmp = sd.join("transcript.json.tmp");
        let body = msgs
            .iter()
            .map(|m| m.to_json())
            .collect::<Vec<_>>()
            .join("\n");
        if let Err(e) = fs::write(&tmp, body).and_then(|_| fs::rename(&tmp, &tx_path)) {
            self.toast(&format!("Prune failed: {e}"), true);
            return;
        }
        crate::gui::persistence::clear_session_context(&sd);
        let loaded = self.read_session_context_state(&sd);
        self.rp.ctx_tokens = loaded.tokens;
        self.rp.ctx_measured = loaded.measured;
        self.rp.ctx_breakdown = loaded.breakdown;
        self.last_timings = loaded.timings;
        self.toast(
            &format!(
                "Pruned {pruned} tool output{} (~{} freed)",
                if pruned == 1 { "" } else { "s" },
                fmt_tokens_compact(saved_chars / 4)
            ),
            false,
        );
    }
}
