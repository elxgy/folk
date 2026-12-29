use super::git_data::{
    apply_git_patch_file, read_worktree_diff, remove_git_worktree, ChangedFile, RaceCandidateItem,
    WorktreeItem,
};
use crate::gui::theme::*;
use crate::gui::ui_kit;
use crate::gui::FolkApp;
use eframe::egui::{
    self, Align, Align2, CornerRadius, Layout, Sense, Vec2,
};
use std::fs;
use std::path::{Path, PathBuf};

enum ChangeAction {
    OpenDiff(String),
    Revert(String, String),
    OpenWtDiff(String, PathBuf),
    ApplyWt(String, PathBuf),
    DiscardWt(String, PathBuf),
    OpenCandPatch(usize, PathBuf),
    ApplyCand(usize, PathBuf),
}

fn apply_button(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    salt: impl std::hash::Hash + std::fmt::Debug,
    tip: &str,
) -> egui::Response {
    let resp = ui
        .interact(rect, ui.make_persistent_id(salt), Sense::click())
        .on_hover_text(tip)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let active = resp.hovered() || resp.has_focus();
    if active {
        ui.painter().rect_filled(rect, theme().r_chip, theme().sel_side);
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        "Apply",
        fm(T_CAPTION),
        theme().ink,
    );
    if resp.has_focus() {
        ui_kit::focus_ring(ui, rect, theme().r_chip);
    }
    resp
}

fn artifact_group<R>(
    ui: &mut egui::Ui,
    title: &str,
    body: impl FnOnce(&mut egui::Ui, f32) -> R,
) -> R {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 23.0), Sense::hover());
    ui.painter().text(
        egui::pos2(rect.left() + 4.0, rect.center().y),
        Align2::LEFT_CENTER,
        title,
        fm(T_CAPTION),
        theme().muted,
    );
    body(ui, width)
}

impl FolkApp {
    pub(super) fn rp_changes_tab(&mut self, ui: &mut egui::Ui, h: f32) {
        let w = ui.available_width();
        let top_y = ui.cursor().min.y;

        let (branch, items): (String, Vec<ChangedFile>) = self
            .git.status
            .as_ref()
            .filter(|g| g.workdir == self.cfg.workdir)
            .map(|g| (g.branch.clone(), g.changed.clone()))
            .unwrap_or_default();

        let sd_opt = self.cfg.session_dir.clone();
        let (wt_items, race_items): (Vec<WorktreeItem>, Vec<RaceCandidateItem>) = match &sd_opt {
            Some(sd) => {
                self.request_worktrees_refresh(sd, false);
                self.git.session_artifacts_cache
                    .as_ref()
                    .filter(|(cached_sd, _, _, _)| cached_sd == sd)
                    .map(|(_, _, wt, rc)| (wt.clone(), rc.clone()))
                    .unwrap_or_default()
            }
            None => (Vec::new(), Vec::new()),
        };

        // Contextual sub-bar: aggregate diffstat left; Commit + Refresh right (L->R Tab order).
        self.changes_subbar(ui, w, &branch, &items, wt_items.len() + race_items.len(), sd_opt.as_deref());
        ui.add_space(6.0);

        let body_h = (h - (ui.cursor().min.y - top_y)).max(40.0);
        let open_rel = self.open_file.as_ref().map(|fv| (fv.rel.clone(), fv.is_diff));
        let (rem_col_w, col_gap, stat_slot_w) = Self::diffstat_col_widths(ui, &items);

        let mut action: Option<ChangeAction> = None;

        ui.allocate_ui_with_layout(Vec2::new(w, body_h), Layout::top_down(Align::Min), |ui| {
            ui.set_width(w);
            if items.is_empty() && wt_items.is_empty() && race_items.is_empty() {
                return;
            }
            egui::ScrollArea::vertical()
                .id_salt("rp-changes")
                .auto_shrink([false, false])
                .scroll_bar_visibility(
                    egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                )
                .max_height(body_h)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing = Vec2::ZERO;

                    for cf in &items {
                        let is_open = open_rel
                            .as_ref()
                            .map(|(r, d)| *d && r == &cf.rel)
                            .unwrap_or(false);
                        if let Some(act) =
                            Self::changed_file_row(ui, cf, is_open, rem_col_w, col_gap, stat_slot_w)
                        {
                            action = Some(act);
                        }
                    }

                    if !wt_items.is_empty() {
                        if !items.is_empty() {
                            ui.add_space(10.0);
                        }
                        if let Some(act) = Self::worktree_rows(ui, &wt_items) {
                            action = Some(act);
                        }
                    }

                    if !race_items.is_empty() {
                        if !items.is_empty() || !wt_items.is_empty() {
                            ui.add_space(10.0);
                        }
                        if let Some(act) = Self::race_candidate_rows(ui, &race_items) {
                            action = Some(act);
                        }
                    }
                });
        });

        match action {
            Some(ChangeAction::OpenDiff(rel)) => self.open_diff_view(&rel),
            Some(ChangeAction::Revert(rel, status)) => self.dialogs.confirm_revert = Some((rel, status)),
            Some(ChangeAction::OpenWtDiff(name, path)) => {
                let d = read_worktree_diff(&path);
                if d.trim().is_empty() {
                    self.toast(&format!("{name} has no diff"), false);
                } else {
                    self.open_patch_view(&name, d);
                }
            }
            Some(ChangeAction::ApplyWt(name, path)) => self.apply_worktree(&name, &path),
            Some(ChangeAction::DiscardWt(name, path)) => self.discard_worktree(&name, &path),
            Some(ChangeAction::OpenCandPatch(idx, pf)) => {
                if let Ok(d) = fs::read_to_string(&pf) {
                    self.open_patch_view(&format!("patch: candidate #{idx}"), d);
                }
            }
            Some(ChangeAction::ApplyCand(idx, pf)) => self.apply_race_candidate(idx, &pf),
            None => {}
        }
    }

    fn changes_subbar(
        &mut self,
        ui: &mut egui::Ui,
        w: f32,
        branch: &str,
        items: &[ChangedFile],
        artifact_count: usize,
        sd_opt: Option<&Path>,
    ) {
        let total_add: usize = items.iter().map(|c| c.added).sum();
        let total_rem: usize = items.iter().map(|c| c.removed).sum();
        let (bar_r, _) = ui.allocate_exact_size(Vec2::new(w, 32.0), Sense::hover());
        let cy = bar_r.center().y;
        let show_commit = !items.is_empty();
        let commit_w = if show_commit {
            (measure_text_w(ui, "Commit", fm(T_SMALL)) + 26.0).max(64.0)
        } else {
            0.0
        };
        let refresh_r =
            egui::Rect::from_center_size(egui::pos2(bar_r.max.x - 14.0, cy), Vec2::splat(28.0));
        let commit_r = egui::Rect::from_min_size(
            egui::pos2(refresh_r.min.x - 6.0 - commit_w, bar_r.min.y),
            Vec2::new(commit_w, 32.0),
        );
        let left_max_x = if show_commit {
            commit_r.min.x - 8.0
        } else {
            refresh_r.min.x - 8.0
        };

        let mut lx = bar_r.min.x + 2.0;
        if !items.is_empty() {
            let count_txt = format!("{} file{}", items.len(), if items.len() == 1 { "" } else { "s" });
            let cw = measure_text_w(ui, &count_txt, f(T_CAPTION));
            if lx + cw <= left_max_x {
                ui.painter().text(egui::pos2(lx, cy), Align2::LEFT_CENTER, &count_txt, f(T_CAPTION), theme().muted);
                lx += cw + 8.0;
            }
            if total_add > 0 {
                let s = format!("+{total_add}");
                let sw = measure_text_w(ui, &s, f(T_CAPTION));
                if lx + sw <= left_max_x {
                    ui.painter().text(egui::pos2(lx, cy), Align2::LEFT_CENTER, &s, f(T_CAPTION), theme().ok);
                    lx += sw + 5.0;
                }
            }
            if total_rem > 0 {
                let s = format!("-{total_rem}");
                let sw = measure_text_w(ui, &s, f(T_CAPTION));
                if lx + sw <= left_max_x {
                    ui.painter().text(egui::pos2(lx, cy), Align2::LEFT_CENTER, &s, f(T_CAPTION), theme().red);
                }
            }
        } else if artifact_count == 0 {
            let text = if branch.is_empty() { "No Git repository" } else { "No changes" };
            ui.painter().text(
                egui::pos2(lx, cy), Align2::LEFT_CENTER, text, f(T_SMALL), theme().muted,
            );
        }

        let mut open_commit = false;
        if show_commit {
            let mut btn_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(commit_r)
                    .layout(Layout::left_to_right(Align::Center)),
            );
            open_commit = ui_kit::button(&mut btn_ui, "rp-changes-commit", "Commit", None, false);
        }
        if ui_kit::icon_button_at(
            ui, refresh_r, "rp-changes-refresh", Ico::Refresh, 15.0, false, false, true,
            "Refresh git status & worktrees",
        ) {
            self.git.session_artifacts_cache = None;
            self.request_git_refresh(true);
            if let Some(sd) = sd_opt {
                self.request_worktrees_refresh(sd, true);
            }
        }
        if open_commit {
            self.open_commit_modal();
        }
    }

    fn diffstat_col_widths(ui: &egui::Ui, items: &[ChangedFile]) -> (f32, f32, f32) {
        let mut add_w = 0.0_f32;
        let mut rem_w = 0.0_f32;
        for cf in items {
            if cf.added > 0 {
                add_w = add_w.max(measure_text_w(ui, &format!("+{}", cf.added), f(T_CAPTION)));
            }
            if cf.removed > 0 {
                rem_w = rem_w.max(measure_text_w(ui, &format!("-{}", cf.removed), f(T_CAPTION)));
            }
        }
        if add_w > 0.0 {
            add_w = add_w.max(22.0);
        }
        if rem_w > 0.0 {
            rem_w = rem_w.max(22.0);
        }
        let gap = if add_w > 0.0 && rem_w > 0.0 { 6.0 } else { 0.0 };
        let slot = (add_w + gap + rem_w).max(26.0);
        (rem_w, gap, slot)
    }

    fn changed_file_row(
        ui: &mut egui::Ui,
        cf: &ChangedFile,
        is_open: bool,
        rem_col_w: f32,
        col_gap: f32,
        stat_slot_w: f32,
    ) -> Option<ChangeAction> {
        let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::hover());
        let row_id = ui.make_persistent_id(("rp-chg", &cf.rel));
        let rev_salt = ("rp-chg-rev", cf.rel.as_str());
        let rev_id = ui.make_persistent_id(("uk-ico", rev_salt));
        let rev_zone =
            egui::Rect::from_center_size(egui::pos2(r.max.x - 14.0, r.center().y), Vec2::splat(24.0));
        let show_revert = ui.rect_contains_pointer(r)
            || ui.memory(|m| m.has_focus(row_id) || m.has_focus(rev_id));
        let row_zone = if show_revert {
            egui::Rect::from_min_max(r.min, egui::pos2(rev_zone.min.x - 2.0, r.max.y))
        } else {
            r
        };
        let resp = ui
            .interact(row_zone, row_id, Sense::click())
            .on_hover_text(format!("View diff: {}", cf.rel))
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let active = show_revert || resp.hovered() || resp.has_focus();

        if is_open || active {
            ui.painter().rect_filled(
                r,
                CornerRadius::same(theme().r_ctrl),
                if is_open { theme().sel_side } else { theme().hover_side },
            );
        }

        // Dimmed `M` status letter so `A` / `D` visually lead.
        let scol = match cf.status.as_str() {
            "A" | "?" => theme().ok,
            "D" => theme().red,
            "R" => theme().diff_mod,
            _ => theme().faint,
        };
        ui.painter().text(
            egui::pos2(r.min.x + 10.0, r.center().y),
            Align2::CENTER_CENTER,
            &cf.status,
            fm(T_CAPTION),
            scol,
        );

        // Fixed path width guarantees zero horizontal jitter on hover.
        let path_x = r.min.x + 22.0;
        let path_max = (r.width() - 22.0 - stat_slot_w - 12.0).max(40.0);
        let name_col = if is_open || active { theme().ink } else { theme().soft };
        if let Some((dir, base)) = cf.rel.rsplit_once('/') {
            let base_shown = ellipsize(ui.ctx(), base, f(T_MICRO), path_max);
            let base_w = measure_text_w(ui, &base_shown, f(T_MICRO));
            ui.painter().text(egui::pos2(path_x, r.center().y), Align2::LEFT_CENTER, &base_shown, f(T_MICRO), name_col);
            let dir_avail = path_max - base_w - 6.0;
            if dir_avail >= 24.0 {
                let dir_shown = ellipsize(ui.ctx(), dir, f(T_CAPTION), dir_avail);
                ui.painter().text(
                    egui::pos2(path_x + base_w + 6.0, r.center().y),
                    Align2::LEFT_CENTER,
                    &dir_shown,
                    f(T_CAPTION),
                    theme().faint,
                );
            }
        } else {
            ui.painter().text(
                egui::pos2(path_x, r.center().y),
                Align2::LEFT_CENTER,
                ellipsize(ui.ctx(), &cf.rel, f(T_MICRO), path_max),
                f(T_MICRO),
                name_col,
            );
        }

        let mut revert_clicked = false;
        if show_revert {
            revert_clicked = ui_kit::icon_button_at(
                ui, rev_zone, rev_salt, Ico::Reply, 14.0, false, true, true,
                "Revert file (saves checkpoint)",
            );
        } else {
            let rem_right = r.max.x - 8.0;
            if cf.removed > 0 {
                ui.painter().text(
                    egui::pos2(rem_right, r.center().y),
                    Align2::RIGHT_CENTER,
                    format!("-{}", cf.removed),
                    f(T_CAPTION),
                    theme().red,
                );
            }
            if cf.added > 0 {
                let add_right = if rem_col_w > 0.0 { rem_right - rem_col_w - col_gap } else { rem_right };
                ui.painter().text(
                    egui::pos2(add_right, r.center().y),
                    Align2::RIGHT_CENTER,
                    format!("+{}", cf.added),
                    f(T_CAPTION),
                    theme().ok,
                );
            }
        }

        if resp.has_focus() {
            ui_kit::focus_ring(ui, r, theme().r_ctrl);
        }
        if revert_clicked {
            Some(ChangeAction::Revert(cf.rel.clone(), cf.status.clone()))
        } else if resp.clicked() {
            Some(ChangeAction::OpenDiff(cf.rel.clone()))
        } else {
            None
        }
    }

    fn worktree_rows(ui: &mut egui::Ui, wt_items: &[WorktreeItem]) -> Option<ChangeAction> {
        artifact_group(ui, "Worktrees", |ui, inner_w| {
            let mut out = None;
            let apply_w = measure_text_w(ui, "Apply", fm(T_CAPTION)) + 16.0;
            for wt in wt_items {
                let (r, _) = ui.allocate_exact_size(Vec2::new(inner_w, 30.0), Sense::hover());
                let del_r = egui::Rect::from_center_size(egui::pos2(r.max.x - 12.0, r.center().y), Vec2::splat(24.0));
                let app_r = egui::Rect::from_min_max(
                    egui::pos2(del_r.min.x - apply_w - 4.0, r.min.y + 3.0),
                    egui::pos2(del_r.min.x - 4.0, r.max.y - 3.0),
                );
                let lbl_r = egui::Rect::from_min_max(r.min, egui::pos2(app_r.min.x - 4.0, r.max.y));
                let lresp = ui
                    .interact(lbl_r, ui.make_persistent_id(("wt-open", &wt.name)), Sense::click())
                    .on_hover_text("View worktree diff")
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let aresp = apply_button(ui, app_r, ("wt-apply", &wt.name), "Apply worktree diff (saves checkpoint)");
                if lresp.hovered() || lresp.has_focus() {
                    ui.painter().rect_filled(lbl_r, CornerRadius::same(theme().r_chip), theme().hover_side);
                }
                if lresp.has_focus() {
                    ui_kit::focus_ring(ui, lbl_r, theme().r_chip);
                }
                let txt = format!("{} · {} file{}", wt.name, wt.changed_files, if wt.changed_files == 1 { "" } else { "s" });
                ui.painter().text(
                    egui::pos2(r.min.x + 4.0, r.center().y),
                    Align2::LEFT_CENTER,
                    ellipsize(ui.ctx(), &txt, f(T_MICRO), (lbl_r.width() - 8.0).max(40.0)),
                    f(T_MICRO),
                    theme().soft,
                );
                let del_clicked = ui_kit::icon_button_at(
                    ui, del_r, ("wt-del", wt.name.as_str()), Ico::Trash, 14.0, false, true, true,
                    "Discard worktree",
                );
                if lresp.clicked() {
                    out = Some(ChangeAction::OpenWtDiff(wt.name.clone(), wt.path.clone()));
                } else if aresp.clicked() {
                    out = Some(ChangeAction::ApplyWt(wt.name.clone(), wt.path.clone()));
                } else if del_clicked {
                    out = Some(ChangeAction::DiscardWt(wt.name.clone(), wt.path.clone()));
                }
            }
            out
        })
    }

    fn race_candidate_rows(ui: &mut egui::Ui, race_items: &[RaceCandidateItem]) -> Option<ChangeAction> {
        artifact_group(ui, "Race candidates", |ui, inner_w| {
            let mut out = None;
            let apply_w = measure_text_w(ui, "Apply", fm(T_CAPTION)) + 16.0;
            for (ri, rc) in race_items.iter().enumerate() {
                let (r, _) = ui.allocate_exact_size(Vec2::new(inner_w, 30.0), Sense::hover());
                let has_patch = rc.patch_path.is_some();
                let show_apply = !rc.winner && has_patch;
                let app_r = egui::Rect::from_min_max(
                    egui::pos2(r.max.x - apply_w, r.min.y + 3.0),
                    egui::pos2(r.max.x, r.max.y - 3.0),
                );
                let lbl_max_x = if show_apply { app_r.min.x - 6.0 } else { r.max.x - 2.0 };
                let lbl_r = egui::Rect::from_min_max(r.min, egui::pos2(lbl_max_x, r.max.y));
                let tip = if rc.summary.trim().is_empty() {
                    format!("Candidate #{}", rc.idx)
                } else {
                    rc.summary.clone()
                };
                let mut lresp = ui
                    .interact(
                        lbl_r,
                        ui.make_persistent_id(("rc-open", ri, rc.idx)),
                        if has_patch { Sense::click() } else { Sense::hover() },
                    )
                    .on_hover_text(tip);
                if has_patch {
                    lresp = lresp.on_hover_cursor(egui::CursorIcon::PointingHand);
                }
                let aresp = show_apply.then(|| {
                    apply_button(ui, app_r, ("rc-apply", ri, rc.idx), "Apply this candidate patch")
                });
                if has_patch && (lresp.hovered() || lresp.has_focus()) {
                    ui.painter().rect_filled(lbl_r, CornerRadius::same(theme().r_chip), theme().hover_side);
                }
                if has_patch && lresp.has_focus() {
                    ui_kit::focus_ring(ui, lbl_r, theme().r_chip);
                }
                let (tag, tag_col) = if rc.winner {
                    ("Winner", theme().ok)
                } else if rc.check_code == Some(0) {
                    ("Pass", theme().ok)
                } else if rc.check_code.is_some() {
                    ("Fail", theme().red)
                } else {
                    ("Alt", theme().muted)
                };
                let prefix = format!("#{} {tag}", rc.idx);
                let prefix_w = measure_text_w(ui, &prefix, fm(T_CAPTION));
                ui.painter().text(egui::pos2(r.min.x + 4.0, r.center().y), Align2::LEFT_CENTER, &prefix, fm(T_CAPTION), tag_col);

                let summary_clean = collapse_ws(&rc.summary);
                if !summary_clean.is_empty() {
                    let sx = r.min.x + 4.0 + prefix_w + 8.0;
                    let sw = (lbl_max_x - sx - 4.0).max(0.0);
                    if sw >= 24.0 {
                        ui.painter().text(
                            egui::pos2(sx, r.center().y),
                            Align2::LEFT_CENTER,
                            ellipsize(ui.ctx(), &summary_clean, f(T_CAPTION), sw),
                            f(T_CAPTION),
                            theme().muted,
                        );
                    }
                }
                if aresp.as_ref().map(|a| a.clicked()).unwrap_or(false) {
                    if let Some(ref pf) = rc.patch_path {
                        out = Some(ChangeAction::ApplyCand(rc.idx, pf.clone()));
                    }
                } else if has_patch && lresp.clicked() {
                    if let Some(ref pf) = rc.patch_path {
                        out = Some(ChangeAction::OpenCandPatch(rc.idx, pf.clone()));
                    }
                }
            }
            out
        })
    }

    fn apply_worktree(&mut self, name: &str, path: &Path) {
        if name == folk::agent::GOAL_WORKTREE_NAME {
            self.apply_active_goal_worktree();
            return;
        }
        let d = read_worktree_diff(path);
        if d.trim().is_empty() {
            self.toast(&format!("{name} has no diff to apply"), true);
            return;
        }
        if let Some(sd) = self.cfg.session_dir.clone() {
            let _ = folk::snapshots::checkpoint(&self.cfg.workdir, &sd, &format!("before apply {name}"));
        }
        let patch_tmp = std::env::temp_dir().join(format!("folk-apply-wt-{}.patch", std::process::id()));
        if fs::write(&patch_tmp, &d).is_ok() {
            let ok = apply_git_patch_file(&self.cfg.workdir, &patch_tmp);
            let _ = fs::remove_file(&patch_tmp);
            if ok {
                remove_git_worktree(&self.cfg.workdir, path);
                self.git.session_artifacts_cache = None;
                self.request_git_refresh(true);
                self.toast(&format!("Applied {name} (checkpoint saved)"), false);
            } else {
                self.toast(&format!("Could not apply {name} cleanly"), true);
            }
        }
    }

    fn discard_worktree(&mut self, name: &str, path: &Path) {
        remove_git_worktree(&self.cfg.workdir, path);
        if name == folk::agent::GOAL_WORKTREE_NAME {
            if let Some(sd) = self.cfg.session_dir.as_ref() {
                if let Some(mut g) = folk::agent::load_goal_state(sd) {
                    g.worktree_path = None;
                    let _ = folk::agent::save_goal_state(sd, &g);
                }
            }
            self.rp.goal_cache = None;
        }
        self.git.session_artifacts_cache = None;
        self.toast(&format!("Discarded {name}"), false);
    }

    fn apply_race_candidate(&mut self, idx: usize, pf: &Path) {
        if let Some(sd) = self.cfg.session_dir.clone() {
            let _ = folk::snapshots::checkpoint(
                &self.cfg.workdir,
                &sd,
                &format!("before apply candidate #{idx}"),
            );
        }
        if apply_git_patch_file(&self.cfg.workdir, pf) {
            self.git.session_artifacts_cache = None;
            self.request_git_refresh(true);
            self.toast(&format!("Applied candidate #{idx} (checkpoint saved)"), false);
        } else {
            self.toast(&format!("Could not apply candidate #{idx} cleanly"), true);
        }
    }
}
