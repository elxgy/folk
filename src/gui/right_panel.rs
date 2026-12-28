// Right workspace panel: project details, context bar, tasks, filterable files tree, and project-scoped widgets.
use super::persistence::project_name;
use super::theme::*;
use super::FolkApp;
use eframe::egui::{
    self, Align, Align2, CornerRadius, Frame, Layout, Margin, RichText, Sense, Stroke,
    Vec2,
};
use folk::agent;
use folk::json::{self, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub(crate) struct ChangedFile {
    pub(crate) rel: String,
    pub(crate) status: String,
    pub(crate) added: usize,
    pub(crate) removed: usize,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct GitStatusSnapshot {
    pub(crate) workdir: PathBuf,
    pub(crate) branch: String,
    pub(crate) changed: Vec<ChangedFile>,
}

#[derive(Clone, Debug)]
pub(crate) struct WorktreeItem {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
    pub(crate) changed_files: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct RaceCandidateItem {
    pub(crate) idx: usize,
    pub(crate) winner: bool,
    pub(crate) check_code: Option<i32>,
    pub(crate) summary: String,
    pub(crate) patch_path: Option<PathBuf>,
}

fn scan_session_worktrees(session_dir: &Path) -> Vec<WorktreeItem> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(session_dir) else {
        return out;
    };
    for e in rd.flatten() {
        let p = e.path();
        if !p.is_dir() {
            continue;
        }
        let name = e.file_name().to_string_lossy().to_string();
        if !name.starts_with("wt-") {
            continue;
        }
        let count = std::process::Command::new("git")
            .arg("-C")
            .arg(&p)
            .args(["status", "--porcelain=v1"])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .count()
            })
            .unwrap_or(0);
        out.push(WorktreeItem {
            name,
            path: p,
            changed_files: count,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn scan_race_candidates(session_dir: &Path) -> Vec<RaceCandidateItem> {
    let cand_dir = session_dir.join("race-candidates");
    let Ok(raw) = fs::read_to_string(cand_dir.join("candidates.json")) else {
        return Vec::new();
    };
    let Ok(Value::Arr(arr)) = json::parse(&raw) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in arr {
        let idx = item.get_num("idx").unwrap_or(0.0) as usize;
        let winner = matches!(item.get("winner"), Some(Value::Bool(true)));
        let check_code = item.get_num("check_code").map(|n| n as i32);
        let summary = item.get_str("summary").unwrap_or("").to_string();
        let patch_path = item
            .get_str("patch_file")
            .map(|pf| cand_dir.join(pf))
            .filter(|p| p.is_file());
        out.push(RaceCandidateItem {
            idx,
            winner,
            check_code,
            summary,
            patch_path,
        });
    }
    out.sort_by_key(|c| c.idx);
    out
}

fn read_worktree_diff(wt_path: &Path) -> String {
    let _ = std::process::Command::new("git")
        .arg("-C")
        .arg(wt_path)
        .args(["add", "-N", "."])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    std::process::Command::new("git")
        .arg("-C")
        .arg(wt_path)
        .args(["diff", "HEAD"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default()
}

/// Fetch branch name, porcelain status, and diffstat off the UI thread.
pub(crate) fn fetch_git_status(workdir: &Path) -> GitStatusSnapshot {
    let run = |args: &[&str]| -> Option<String> {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(workdir)
            .args(args)
            .stdin(std::process::Stdio::null())
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        Some(String::from_utf8_lossy(&out.stdout).to_string())
    };
    let branch = run(&["rev-parse", "--abbrev-ref", "HEAD"])
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_default();
    if branch.is_empty() {
        return GitStatusSnapshot {
            workdir: workdir.to_path_buf(),
            branch: String::new(),
            changed: Vec::new(),
        };
    }
    let mut stats: std::collections::HashMap<String, (usize, usize)> =
        std::collections::HashMap::new();
    for args in [&["diff", "--numstat"][..], &["diff", "--cached", "--numstat"][..]] {
        if let Some(numstat) = run(args) {
            for line in numstat.lines() {
                let mut parts = line.split('\t');
                let a = parts.next().and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
                let r = parts.next().and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
                if let Some(path) = parts.next() {
                    let e = stats.entry(path.trim().to_string()).or_insert((0, 0));
                    e.0 += a;
                    e.1 += r;
                }
            }
        }
    }
    let mut changed = Vec::new();
    if let Some(porcelain) = run(&["status", "--porcelain=v1"]) {
        for line in porcelain.lines().take(200) {
            let (Some(code), Some(raw_path)) = (line.get(..2), line.get(3..).map(str::trim)) else {
                continue;
            };
            let rel = raw_path
                .rsplit_once(" -> ")
                .map(|(_, dst)| dst)
                .unwrap_or(raw_path)
                .trim_matches('"')
                .to_string();
            let badge = if code == "??" {
                "?".to_string()
            } else if code.contains('D') {
                "D".to_string()
            } else if code.contains('A') {
                "A".to_string()
            } else if code.contains('R') {
                "R".to_string()
            } else {
                "M".to_string()
            };
            let (added, removed) = stats.get(&rel).copied().unwrap_or((0, 0));
            changed.push(ChangedFile {
                rel,
                status: badge,
                added,
                removed,
            });
        }
    }
    GitStatusSnapshot {
        workdir: workdir.to_path_buf(),
        branch,
        changed,
    }
}

/// Run a `list` widget command bounded by 2s timeout, capturing both stdout and stderr.
pub(crate) fn run_list_command(workdir: &Path, spec: &str) -> (bool, String) {
    match std::process::Command::new("timeout")
        .args(["--kill-after=1s", "2s", "sh", "-c", spec])
        .current_dir(workdir)
        .stdin(std::process::Stdio::null())
        .output()
    {
        Ok(o) => {
            let code = o.status.code().unwrap_or(-1);
            let stdout = String::from_utf8_lossy(&o.stdout).to_string();
            let stderr = String::from_utf8_lossy(&o.stderr).to_string();
            if code == 124 || code == 137 {
                (false, "timed out after 2s (command killed)".to_string())
            } else if code != 0 {
                let mut msg = String::new();
                if !stdout.trim().is_empty() {
                    msg.push_str(stdout.trim_end());
                    msg.push('\n');
                }
                if !stderr.trim().is_empty() {
                    msg.push_str(stderr.trim_end());
                } else {
                    msg.push_str(&format!("exit code {code}"));
                }
                (false, msg)
            } else if stdout.trim().is_empty() && !stderr.trim().is_empty() {
                (false, stderr.trim_end().to_string())
            } else {
                (true, stdout)
            }
        }
        Err(e) => (false, format!("error: {e}")),
    }
}

fn spawn_terminal_in(dir: &Path) -> Result<(), String> {
    let mut candidates: Vec<String> = Vec::new();
    if let Ok(env_term) = std::env::var("TERMINAL") {
        let t = env_term.trim().to_string();
        if !t.is_empty() {
            candidates.push(t);
        }
    }
    for bin in [
        "kitty",
        "ghostty",
        "foot",
        "alacritty",
        "wezterm",
        "konsole",
        "gnome-terminal",
        "xfce4-terminal",
        "xterm",
    ] {
        candidates.push(bin.to_string());
    }
    for bin in candidates {
        if std::process::Command::new(&bin)
            .current_dir(dir)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .is_ok()
        {
            return Ok(());
        }
    }
    Err("No terminal emulator found (set $TERMINAL)".to_string())
}

impl FolkApp {
    pub(crate) const RP_DEFAULT_W: f32 = 384.0;
    pub(crate) const RP_MIN_W: f32 = 320.0;
    pub(crate) const RP_MAX_W: f32 = 600.0;
    pub(crate) const RP_FLOOR_W: f32 = 260.0;
    pub(crate) const MIN_CHAT_W: f32 = 380.0;

    pub(crate) fn rp_layout(&self, vw: f32) -> (bool, f32, f32, f32) {
        let side = if self.sidebar_open {
            self.sidebar_w
        } else {
            0.0
        };
        let avail = vw - side - Self::MIN_CHAT_W;
        let shown = self.right_panel_open && avail >= Self::RP_FLOOR_W;
        let hi = Self::RP_MAX_W.min(avail).max(0.0);
        let lo = Self::RP_MIN_W.min(hi);
        let want = self
            .right_panel_w
            .unwrap_or(Self::RP_DEFAULT_W)
            .clamp(lo, hi.max(lo));
        (shown, lo, hi, want)
    }

    pub(crate) fn toggle_workspace_panel(&mut self, vw: f32) {
        let (shown, _, _, _) = self.rp_layout(vw);
        if shown {
            self.right_panel_open = false;
            self.rp_dirty = true;
            return;
        }
        let side = if self.sidebar_open {
            self.sidebar_w
        } else {
            0.0
        };
        let avail = vw - side - Self::MIN_CHAT_W;
        if avail < Self::RP_FLOOR_W && self.sidebar_open {
            self.sidebar_open = false;
            self.side_dirty = true;
        }
        self.right_panel_open = true;
        self.rp_dirty = true;
    }

    pub(crate) fn right_panel(&mut self, ui: &mut egui::Ui, lo: f32, hi: f32, want: f32) {
        let viewport = ui.ctx().viewport_rect();
        let resize_id = ui.make_persistent_id("workspace-panel-resize");
        let lo_eff = lo.min(hi);
        let hi_eff = hi.max(lo_eff);
        let mut width = want.clamp(lo_eff, hi_eff);
        if let Some(prev) = ui.read_response(resize_id) {
            if prev.double_clicked() {
                width = Self::RP_DEFAULT_W.clamp(lo_eff, hi_eff);
                self.right_panel_w = Some(width);
                self.rp_dirty = true;
            } else if prev.dragged() || prev.drag_stopped() {
                if let Some(pos) = prev
                    .interact_pointer_pos()
                    .or_else(|| ui.ctx().pointer_latest_pos())
                {
                    let next = (viewport.max.x - pos.x).clamp(lo_eff, hi_eff);
                    width = next;
                    self.right_panel_w = Some(next.clamp(Self::RP_FLOOR_W, Self::RP_MAX_W));
                    self.rp_dirty = true;
                }
            }
        }
        let resp = egui::Panel::right("workspace-panel")
            .resizable(false)
            .show_separator_line(false)
            .exact_size(width)
            .frame(
                Frame::new()
                    .fill(theme().side)
                    .inner_margin(Margin {
                        left: 12,
                        right: 12,
                        top: 0,
                        bottom: 10,
                    }),
            )
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                self.rp_body(ui);
            });
        let panel_rect = resp.response.rect;
        self.right_panel_left = panel_rect.min.x;
        let grab_rect = egui::Rect::from_min_max(
            egui::pos2(panel_rect.min.x - 4.0, panel_rect.min.y),
            egui::pos2(panel_rect.min.x + 4.0, panel_rect.max.y),
        );
        let hresp = ui.interact(grab_rect, resize_id, Sense::click_and_drag());
        if hresp.hovered() || hresp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if hresp.double_clicked() {
            let next = Self::RP_DEFAULT_W.clamp(lo_eff, hi_eff);
            self.right_panel_w = Some(next);
            self.rp_dirty = true;
            ui.ctx().request_repaint();
        } else if hresp.dragged() || hresp.drag_stopped() {
            if let Some(pos) = hresp
                .interact_pointer_pos()
                .or_else(|| ui.ctx().pointer_latest_pos())
            {
                let next = (viewport.max.x - pos.x).clamp(lo_eff, hi_eff);
                if (next - width).abs() > 0.25 {
                    self.right_panel_w = Some(next.clamp(Self::RP_FLOOR_W, Self::RP_MAX_W));
                    self.rp_dirty = true;
                    ui.ctx().request_repaint();
                }
            }
        }
        let border_x = panel_rect.min.x + 0.5;
        let (stroke_w, stroke_col) = if hresp.dragged() {
            (2.0, with_alpha(theme().link, 190))
        } else if hresp.hovered() {
            (2.0, theme().hover_strong)
        } else {
            (1.0, theme().hair)
        };
        ui.ctx()
            .layer_painter(egui::LayerId::new(egui::Order::Middle, resize_id))
            .line_segment(
                [
                    egui::pos2(border_x, panel_rect.min.y),
                    egui::pos2(border_x, panel_rect.max.y),
                ],
                Stroke::new(stroke_w, stroke_col),
            );
    }

    fn rp_body(&mut self, ui: &mut egui::Ui) {
        let inner_h = ui.available_height();
        self.rp_details(ui, inner_h);
        Self::rp_hairline(ui);
        let avail = ui.available_height();
        let body = (avail - 21.0).max(80.0);
        let active_proj = self.cfg.workdir.display().to_string();
        let has_widgets = !agent::widgets_for_project(&self.custom, &active_proj).is_empty();
        let (files_h, widgets_h) = if has_widgets {
            let min_files = 170.0f32;
            let min_w = 150.0f32;
            let wh = (body * 0.42).clamp(min_w, (body - min_files).max(min_w));
            ((body - wh).max(40.0), wh)
        } else {
            let wh = 96.0f32.min(body * 0.4);
            ((body - wh).max(40.0), wh)
        };
        self.rp_files(ui, files_h);
        Self::rp_hairline(ui);
        self.rp_widgets(ui, widgets_h, &active_proj);
    }

    pub(crate) fn rp_hairline(ui: &mut egui::Ui) {
        ui.add_space(10.0);
        let w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 1.0), Sense::hover());
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, theme().hair);
        ui.add_space(10.0);
    }

    fn rp_icon_at(
        ui: &mut egui::Ui,
        salt: &str,
        zone: egui::Rect,
        icon: Ico,
        tip: &str,
    ) -> bool {
        let resp = ui
            .interact(
                zone,
                ui.make_persistent_id(("rp-ic", salt)),
                Sense::click(),
            )
            .on_hover_text(tip)
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.hovered() || resp.has_focus() {
            ui.painter().rect(
                zone,
                CornerRadius::same(theme().r_ctrl),
                theme().hover_side,
                Stroke::NONE,
                egui::StrokeKind::Inside,
            );
        }
        stroke_icon(
            ui.painter(),
            zone.center(),
            17.0,
            icon,
            if resp.hovered() || resp.has_focus() {
                theme().ink
            } else {
                theme().muted
            },
        );
        if resp.has_focus() {
            focus_ring(ui, zone, theme().r_ctrl);
        }
        resp.clicked()
    }

    fn rp_details(&mut self, ui: &mut egui::Ui, panel_h: f32) {
        let wd = self.cfg.workdir.display().to_string();
        let name = project_name(Some(&wd));
        let w = ui.available_width();
        // Top 56px header aligned cleanly with Panel::top("head") and left sidebar brand row.
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 56.0), Sense::hover());
        ui.painter().line_segment(
            [
                egui::pos2(rect.min.x - 12.0, rect.max.y - 0.5),
                egui::pos2(rect.max.x + 12.0, rect.max.y - 0.5),
            ],
            Stroke::new(1.0, theme().hair),
        );
        let tile = egui::Rect::from_center_size(
            egui::pos2(rect.min.x + 14.0, rect.center().y),
            Vec2::splat(24.0),
        );
        paint_monogram_tile(ui.painter(), tile, &name, T_MONOGRAM, theme().r_chip);
        let text_w = (w - 34.0 - 98.0).max(60.0);
        let shown_name = ellipsize(ui.ctx(), &name, fm(T_SMALL), text_w);
        ui.painter().text(
            egui::pos2(rect.min.x + 34.0, rect.min.y + 19.0),
            Align2::LEFT_CENTER,
            shown_name,
            fm(T_SMALL),
            theme().ink,
        );
        let wd_rect = egui::Rect::from_min_size(
            egui::pos2(rect.min.x + 34.0, rect.min.y + 29.0),
            Vec2::new(text_w, 20.0),
        );
        ui.painter().text(
            egui::pos2(wd_rect.min.x, rect.min.y + 39.0),
            Align2::LEFT_CENTER,
            ellipsize(ui.ctx(), &wd, f(T_CAPTION), text_w),
            f(T_CAPTION),
            theme().muted,
        );
        ui.interact(wd_rect, ui.make_persistent_id("rp-wd-tip"), Sense::hover())
            .on_hover_text(&wd);
        let folder_zone = egui::Rect::from_center_size(
            egui::pos2(rect.max.x - 15.0, rect.center().y),
            Vec2::splat(30.0),
        );
        let term_zone = egui::Rect::from_center_size(
            egui::pos2(rect.max.x - 47.0, rect.center().y),
            Vec2::splat(30.0),
        );
        let copy_zone = egui::Rect::from_center_size(
            egui::pos2(rect.max.x - 79.0, rect.center().y),
            Vec2::splat(30.0),
        );
        if Self::rp_icon_at(ui, "rp-folder", folder_zone, Ico::FolderOpen, "Open project folder") {
            match std::process::Command::new("xdg-open")
                .arg(&self.cfg.workdir)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
            {
                Ok(_) => {}
                Err(e) => self.toast(&format!("Cannot open folder: {}", e), true),
            }
        }
        if Self::rp_icon_at(ui, "rp-term", term_zone, Ico::Terminal, "Open terminal here") {
            if let Err(e) = spawn_terminal_in(&self.cfg.workdir) {
                self.toast(&e, true);
            }
        }
        if Self::rp_icon_at(ui, "rp-copy", copy_zone, Ico::Copy, "Copy workspace path") {
            ui.ctx().copy_text(wd.clone());
            self.toast("Copied", false);
        }
        ui.add_space(8.0);
        let branch_txt = self
            .git_status
            .as_ref()
            .filter(|g| !g.branch.is_empty() && g.workdir == self.cfg.workdir)
            .map(|g| g.branch.clone())
            .unwrap_or_default();
        if !branch_txt.is_empty() {
            let (br, _) = ui.allocate_exact_size(Vec2::new(w, 24.0), Sense::hover());
            stroke_icon(
                ui.painter(),
                egui::pos2(br.min.x + 9.0, br.center().y),
                14.0,
                Ico::GitBranch,
                theme().muted,
            );
            ui.painter().text(
                egui::pos2(br.min.x + 22.0, br.center().y),
                Align2::LEFT_CENTER,
                ellipsize(ui.ctx(), &branch_txt, mono(T_MONO_CAPTION), (w - 26.0).max(40.0)),
                mono(T_MONO_CAPTION),
                theme().soft,
            );
            ui.interact(br, ui.make_persistent_id("rp-branch-pill"), Sense::hover())
                .on_hover_text(format!("Git branch: {branch_txt}"));
            ui.add_space(4.0);
        }
        // Context meter (full-width segmented gauge + expandable breakdown)
        let win = self.ctx_window;
        let ratio = if win > 0 {
            (self.ctx_tokens as f32 / win as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let pct_round = (ratio * 100.0).round() as u32;
        let (pct_col, primary_col, tool_col) = if win == 0 {
            (theme().faint, theme().track, theme().track)
        } else if ratio >= 0.9 {
            (theme().red, theme().red, with_alpha(theme().red, 175))
        } else if ratio >= 0.75 {
            (theme().warn, theme().warn, with_alpha(theme().warn, 175))
        } else {
            (theme().ink, theme().link, theme().badge_accent)
        };
        let (sys_t, chat_t, tool_t) = self.ctx_breakdown.scaled_to(self.ctx_tokens);
        let compact_at = if self.cfg.compact && win > 16_384 {
            Some(if self.cfg.compact_threshold > 0 {
                self.cfg.compact_threshold.min(win)
            } else {
                win - 16_384
            })
        } else {
            None
        };
        let compact_target = match compact_at {
            None => "off".to_string(),
            Some(at) => {
                let cpct = ((at as f32 / win as f32) * 100.0).round() as u32;
                format!("{} ({cpct}%)", fmt_tokens_compact(at))
            }
        };

        let header_h = 40.0;
        let (crect, cresp) = ui.allocate_exact_size(Vec2::new(w, header_h), Sense::click());
        let cresp = cresp.on_hover_cursor(egui::CursorIcon::PointingHand);
        if cresp.hovered() || cresp.has_focus() {
            ui.painter().rect(
                crect,
                CornerRadius::same(theme().r_ctrl),
                theme().hover_side,
                Stroke::NONE,
                egui::StrokeKind::Inside,
            );
        }
        if cresp.has_focus() {
            focus_ring(ui, crect, theme().r_ctrl);
        }
        let r1_y = crect.min.y + 13.0;
        let bar_cy = crect.min.y + 29.0;
        let lbl = "Context";
        let lbl_w = Self::text_w(ui, lbl, f(T_MICRO));
        ui.painter().text(
            egui::pos2(crect.min.x + 2.0, r1_y),
            Align2::LEFT_CENTER,
            lbl,
            f(T_MICRO),
            theme().muted,
        );
        stroke_icon(
            ui.painter(),
            egui::pos2(crect.min.x + 2.0 + lbl_w + 10.0, r1_y),
            14.0,
            if self.ctx_expanded {
                Ico::ChevDown
            } else {
                Ico::ChevRight
            },
            theme().muted,
        );
        if win > 0 {
            ui.painter().text(
                egui::pos2(crect.min.x + 2.0 + lbl_w + 22.0, r1_y),
                Align2::LEFT_CENTER,
                format!("{pct_round}%"),
                fm(T_MICRO),
                pct_col,
            );
        }
        let val_txt = if win == 0 {
            "Unavailable".to_string()
        } else if self.ctx_tokens == 0 {
            format!("0 / {}", fmt_tokens_compact(win))
        } else {
            format!(
                "{}{} / {}",
                if self.ctx_measured { "" } else { "~" },
                fmt_tokens_compact(self.ctx_tokens),
                fmt_tokens_compact(win)
            )
        };
        let val_col = if win == 0 {
            theme().faint
        } else if ratio >= 0.75 {
            pct_col
        } else {
            theme().soft
        };
        ui.painter().text(
            egui::pos2(crect.max.x - 2.0, r1_y),
            Align2::RIGHT_CENTER,
            &val_txt,
            if win == 0 { f(T_MICRO) } else { mono(T_MONO_CAPTION) },
            val_col,
        );

        let bar_w = (crect.width() - 4.0).max(20.0);
        let track = egui::Rect::from_min_size(
            egui::pos2(crect.min.x + 2.0, bar_cy - 3.0),
            Vec2::new(bar_w, 6.0),
        );
        ui.painter().rect(
            track,
            CornerRadius::same(3),
            if win == 0 {
                with_alpha(theme().track, 120)
            } else {
                theme().track
            },
            Stroke::NONE,
            egui::StrokeKind::Inside,
        );
        if win > 0 && self.ctx_tokens > 0 {
            let total_w = (track.width() * ratio).clamp(5.0, track.width());
            let base_ratio = ((sys_t + chat_t) as f32 / self.ctx_tokens as f32).clamp(0.0, 1.0);
            let base_w = total_w * base_ratio;
            let tool_w = total_w - base_w;
            if base_w >= 1.5 {
                let cr = if tool_w < 2.0 {
                    CornerRadius::same(3)
                } else {
                    CornerRadius {
                        nw: 3,
                        sw: 3,
                        ne: 0,
                        se: 0,
                    }
                };
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(track.min, Vec2::new(base_w, 6.0)),
                    cr,
                    primary_col,
                );
            }
            if tool_w >= 2.0 {
                let gap = if base_w >= 4.0 { 1.0 } else { 0.0 };
                let tx = track.min.x + base_w + gap;
                let tw = (track.max.x - tx).min(tool_w - gap).max(0.0);
                if tw >= 1.0 {
                    let cr = if base_w < 2.0 {
                        CornerRadius::same(3)
                    } else {
                        CornerRadius {
                            nw: 0,
                            sw: 0,
                            ne: 3,
                            se: 3,
                        }
                    };
                    ui.painter().rect_filled(
                        egui::Rect::from_min_size(egui::pos2(tx, track.min.y), Vec2::new(tw, 6.0)),
                        cr,
                        tool_col,
                    );
                }
            }
        }
        if let Some(at) = compact_at {
            let tr = (at as f32 / win as f32).clamp(0.0, 1.0);
            let tx = track.min.x + track.width() * tr;
            ui.painter().line_segment(
                [egui::pos2(tx, bar_cy - 6.0), egui::pos2(tx, bar_cy + 6.0)],
                Stroke::new(1.5, theme().tick),
            );
        }

        let tip = if win > 0 {
            let mut lines = vec![format!(
                "Context: {}{} / {} tokens ({}%)",
                if self.ctx_measured { "" } else { "~" },
                fmt_k(self.ctx_tokens),
                fmt_k(win),
                pct_round
            )];
            if self.ctx_tokens > 0 {
                lines.push(format!(
                    "System {} · Chat {} · Tools {}",
                    fmt_tokens_compact(sys_t),
                    fmt_tokens_compact(chat_t),
                    fmt_tokens_compact(tool_t)
                ));
            }
            if self.ctx_breakdown.prunable_count > 0 {
                lines.push(format!(
                    "{} prunable tool output{} (~{})",
                    self.ctx_breakdown.prunable_count,
                    if self.ctx_breakdown.prunable_count == 1 { "" } else { "s" },
                    fmt_tokens_compact(self.ctx_breakdown.prunable_tokens)
                ));
            }
            lines.push(format!("Auto-compact: {compact_target}"));
            lines.push(
                if self.ctx_expanded {
                    "Click to hide breakdown"
                } else {
                    "Click to show breakdown"
                }
                .to_string(),
            );
            lines.join("\n")
        } else {
            "Context window unknown until the server answers".to_string()
        };
        if cresp.on_hover_text(tip).clicked() {
            self.ctx_expanded = !self.ctx_expanded;
        }

        // Row 3: quiet KV telemetry / headroom micro-line
        let right_hint = if win > 0 {
            if self.ctx_breakdown.prunable_count > 0 && ratio >= 0.45 {
                Some((
                    format!("{} prunable", self.ctx_breakdown.prunable_count),
                    f(T_CAPTION),
                    theme().warn,
                ))
            } else {
                compact_at.map(|at| {
                    (
                        format!("compact {}", fmt_tokens_compact(at)),
                        mono(T_MONO_CAPTION),
                        theme().faint,
                    )
                })
            }
        } else {
            None
        };
        let left_kv = if self.last_timings.has_data() {
            let kv_pct = self
                .last_timings
                .cache_hit_ratio()
                .map(|r| (r * 100.0).round() as usize);
            let kv_col = match kv_pct {
                Some(p) if p < 35 => theme().warn,
                _ => theme().muted,
            };
            let mut parts: Vec<String> = Vec::new();
            if let Some(p) = kv_pct {
                parts.push(format!("KV {p}%"));
            }
            if self.last_timings.prompt_per_second > 0.1
                || self.last_timings.predicted_per_second > 0.1
            {
                parts.push(format!(
                    "{:.0} / {:.1} t/s",
                    self.last_timings.prompt_per_second, self.last_timings.predicted_per_second
                ));
            }
            if !parts.is_empty() {
                Some((parts.join(" · "), mono(T_MONO_CAPTION), kv_col, true))
            } else {
                None
            }
        } else if win > 0 {
            Some((
                format!("{} left", fmt_tokens_compact(win.saturating_sub(self.ctx_tokens))),
                mono(T_MONO_CAPTION),
                theme().faint,
                false,
            ))
        } else {
            None
        };
        if left_kv.is_some() || right_hint.is_some() {
            let (trect, tresp) = ui.allocate_exact_size(Vec2::new(w, 20.0), Sense::hover());
            let mut has_kv_tip = false;
            let right_w = right_hint
                .as_ref()
                .map(|(txt, font, _)| Self::text_w(ui, txt, font.clone()))
                .unwrap_or(0.0);
            let show_right = right_hint.is_some() && trect.width() >= 180.0;
            if let Some((txt, font, col, is_kv)) = left_kv {
                let left_max = (trect.width() - 4.0 - if show_right { right_w + 10.0 } else { 0.0 })
                    .max(40.0);
                let shown = ellipsize(ui.ctx(), &txt, font.clone(), left_max);
                ui.painter().text(
                    egui::pos2(trect.min.x + 2.0, trect.center().y),
                    Align2::LEFT_CENTER,
                    shown,
                    font,
                    col,
                );
                has_kv_tip = is_kv;
            }
            if show_right {
                if let Some((txt, font, col)) = right_hint {
                    ui.painter().text(
                        egui::pos2(trect.max.x - 2.0, trect.center().y),
                        Align2::RIGHT_CENTER,
                        &txt,
                        font,
                        col,
                    );
                }
            }
            if has_kv_tip {
                let kv_tip = format!(
                    "KV cache: {} hit / {} eval tokens\nPrefill: {:.1} tok/s · Decode: {:.1} tok/s",
                    self.last_timings.cache_n,
                    self.last_timings.prompt_n,
                    self.last_timings.prompt_per_second,
                    self.last_timings.predicted_per_second
                );
                tresp.on_hover_text(kv_tip);
            }
        }

        // Expandable breakdown drawer
        if self.ctx_expanded {
            ui.add_space(4.0);
            let mut compact_now = false;
            Frame::new()
                .fill(theme().bg)
                .corner_radius(CornerRadius::same(theme().r_card))
                .inner_margin(Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.set_width((w - 24.0).max(120.0));
                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 4.0);
                    let kv_row = |ui: &mut egui::Ui,
                                  dot: Option<eframe::egui::Color32>,
                                  label: &str,
                                  value: &str,
                                  val_col: eframe::egui::Color32| {
                        let (r, _) =
                            ui.allocate_exact_size(Vec2::new(ui.available_width(), 19.0), Sense::hover());
                        let lx = if let Some(dc) = dot {
                            ui.painter()
                                .circle_filled(egui::pos2(r.min.x + 3.0, r.center().y), 3.0, dc);
                            r.min.x + 12.0
                        } else {
                            r.min.x
                        };
                        let vw = Self::text_w(ui, value, mono(T_MONO_CAPTION));
                        let lmax = (r.max.x - lx - vw - 8.0).max(28.0);
                        ui.painter().text(
                            egui::pos2(lx, r.center().y),
                            Align2::LEFT_CENTER,
                            ellipsize(ui.ctx(), label, f(T_CAPTION), lmax),
                            f(T_CAPTION),
                            theme().muted,
                        );
                        ui.painter().text(
                            egui::pos2(r.max.x, r.center().y),
                            Align2::RIGHT_CENTER,
                            value,
                            mono(T_MONO_CAPTION),
                            val_col,
                        );
                    };
                    kv_row(
                        ui,
                        Some(primary_col),
                        "System & prompt",
                        &fmt_tokens_compact(sys_t),
                        theme().soft,
                    );
                    kv_row(
                        ui,
                        Some(with_alpha(primary_col, 165)),
                        "Conversation",
                        &fmt_tokens_compact(chat_t),
                        theme().soft,
                    );
                    let tool_val = if self.ctx_breakdown.prunable_count > 0 {
                        format!(
                            "{} ({} prunable)",
                            fmt_tokens_compact(tool_t),
                            self.ctx_breakdown.prunable_count
                        )
                    } else {
                        fmt_tokens_compact(tool_t)
                    };
                    kv_row(
                        ui,
                        Some(tool_col),
                        "Tool outputs",
                        &tool_val,
                        if self.ctx_breakdown.prunable_count > 0 {
                            theme().warn
                        } else {
                            theme().soft
                        },
                    );
                    ui.add_space(2.0);
                    let (div, _) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), 1.0),
                        Sense::hover(),
                    );
                    ui.painter().line_segment(
                        [div.left_center(), div.right_center()],
                        Stroke::new(1.0, theme().hair),
                    );
                    ui.add_space(2.0);
                    if win > 0 {
                        let free = win.saturating_sub(self.ctx_tokens);
                        let free_pct = ((free as f32 / win as f32) * 100.0).round() as u32;
                        kv_row(
                            ui,
                            None,
                            "Free headroom",
                            &format!("{} ({free_pct}%)", fmt_tokens_compact(free)),
                            theme().soft,
                        );
                    }
                    kv_row(ui, None, "Auto-compact", &compact_target, theme().muted);
                    if self.last_timings.has_data() {
                        kv_row(
                            ui,
                            None,
                            "KV cache",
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
                        && self.ctx_tokens > 0
                    {
                        ui.add_space(4.0);
                        let (btn_row, _) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 26.0),
                            Sense::hover(),
                        );
                        let label = "Compact now";
                        let tw = Self::text_w(ui, label, fm(T_CAPTION));
                        let bw = tw + 20.0;
                        let br = egui::Rect::from_min_size(
                            egui::pos2(btn_row.max.x - bw, btn_row.min.y),
                            Vec2::new(bw, 26.0),
                        );
                        let bresp = ui
                            .interact(
                                br,
                                ui.make_persistent_id("rp-ctx-compact-now"),
                                Sense::click(),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        let hovered = bresp.hovered() || bresp.has_focus();
                        ui.painter().rect_filled(
                            br,
                            CornerRadius::same(theme().r_ctrl),
                            if hovered {
                                theme().sel_side
                            } else {
                                theme().chip_subtle
                            },
                        );
                        ui.painter().text(
                            br.center(),
                            Align2::CENTER_CENTER,
                            label,
                            fm(T_CAPTION),
                            if hovered { theme().ink } else { theme().soft },
                        );
                        if bresp.has_focus() {
                            focus_ring(ui, br, theme().r_ctrl);
                        }
                        if bresp.clicked() {
                            compact_now = true;
                        }
                    }
                });
            ui.add_space(4.0);
            if compact_now {
                self.run_slash_command("/compact");
            }
        }

        const COMPLETED_PLAN_GRACE_SECS: u64 = 15;
        if !self.has_plan() {
            if let Some(sd) = self.cfg.session_dir.as_ref() {
                self.plan_completed_at.remove(sd);
            }
            return;
        }
        let steps = self.plan_steps();
        let total = steps.len();
        let done = steps
            .iter()
            .filter(|s| s.get_str("status") == Some("completed"))
            .count();
        let all_done = total > 0 && done == total;
        let is_running = self.active_is_running();
        let mut clear_plan_now = false;
        if let Some(sd) = self.cfg.session_dir.clone() {
            if all_done && !is_running {
                let disk_age_expired = fs::metadata(sd.join("plan.json"))
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.elapsed().ok())
                    .map(|d| d.as_secs() >= COMPLETED_PLAN_GRACE_SECS)
                    .unwrap_or(false);
                if disk_age_expired && !self.plan_completed_at.contains_key(&sd) {
                    clear_plan_now = true;
                } else {
                    let first_seen = *self
                        .plan_completed_at
                        .entry(sd.clone())
                        .or_insert_with(Instant::now);
                    let elapsed = first_seen.elapsed();
                    if elapsed.as_secs() >= COMPLETED_PLAN_GRACE_SECS {
                        clear_plan_now = true;
                    } else {
                        let rem = Duration::from_secs(COMPLETED_PLAN_GRACE_SECS)
                            .saturating_sub(elapsed);
                        ui.ctx()
                            .request_repaint_after(rem.min(Duration::from_secs(1)));
                    }
                }
            } else {
                self.plan_completed_at.remove(&sd);
            }
        }
        if clear_plan_now {
            self.clear_active_plan();
            return;
        }
        ui.add_space(4.0);
        let (hrect, _) = ui.allocate_exact_size(Vec2::new(w, 36.0), Sense::hover());
        let hy = hrect.center().y;
        let clear_w = if all_done && !is_running { 28.0 } else { 0.0 };
        let header_hit = egui::Rect::from_min_max(
            hrect.min,
            egui::pos2(hrect.max.x - clear_w, hrect.max.y),
        );
        let hresp = ui
            .interact(header_hit, ui.make_persistent_id("rp-tasks-hdr"), Sense::click())
            .on_hover_text(if self.tasks_collapsed {
                "Expand tasks"
            } else {
                "Collapse tasks"
            })
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let active_th = hresp.hovered() || hresp.has_focus();
        if active_th {
            ui.painter().rect(
                header_hit,
                CornerRadius::same(theme().r_ctrl),
                theme().hover_side,
                Stroke::NONE,
                egui::StrokeKind::Inside,
            );
        }
        ui.painter().text(
            egui::pos2(hrect.min.x + 2.0, hy),
            Align2::LEFT_CENTER,
            "Tasks",
            fm(T_SMALL),
            if active_th { theme().ink } else { theme().muted },
        );
        let chev_x = header_hit.max.x - 16.0;
        stroke_icon(
            ui.painter(),
            egui::pos2(chev_x, hy),
            18.0,
            if self.tasks_collapsed {
                Ico::ChevRight
            } else {
                Ico::ChevDown
            },
            if active_th {
                theme().ink
            } else {
                theme().muted
            },
        );
        if hresp.has_focus() {
            focus_ring(ui, header_hit, theme().r_ctrl);
        }
        ui.painter().text(
            egui::pos2(chev_x - 22.0, hy),
            Align2::RIGHT_CENTER,
            format!("{} / {}", done, total),
            fm(T_MICRO),
            if all_done { theme().ok } else { theme().muted },
        );
        if hresp.clicked() {
            self.tasks_collapsed = !self.tasks_collapsed;
        }
        if all_done && !is_running {
            let clr_r = egui::Rect::from_center_size(
                egui::pos2(hrect.max.x - 13.0, hy),
                Vec2::splat(24.0),
            );
            let clr_resp = ui
                .interact(clr_r, ui.make_persistent_id("rp-tasks-clear"), Sense::click())
                .on_hover_text("Clear completed tasks")
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if clr_resp.hovered() || clr_resp.has_focus() {
                ui.painter().rect_filled(
                    clr_r,
                    CornerRadius::same(theme().r_chip),
                    theme().hover_side,
                );
            }
            if clr_resp.has_focus() {
                focus_ring(ui, clr_r, theme().r_chip);
            }
            stroke_icon(
                ui.painter(),
                clr_r.center(),
                14.0,
                Ico::X,
                if clr_resp.hovered() || clr_resp.has_focus() {
                    theme().ink
                } else {
                    theme().faint
                },
            );
            if clr_resp.clicked() {
                self.clear_active_plan();
                return;
            }
        }
        let draw_task_row = |ui: &mut egui::Ui, idx: usize, goal: &str, status: &str, row_w: f32| {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(row_w, 34.0), Sense::hover());
            let cy = rect.center().y;
            let ix = rect.min.x + 18.0;
            match status {
                "completed" => {
                    stroke_icon(ui.painter(), egui::pos2(ix, cy), 17.0, Ico::Check, theme().ok)
                }
                "in_progress" => {
                    stroke_icon(ui.painter(), egui::pos2(ix, cy), 17.0, Ico::CircleDot, theme().link)
                }
                _ => stroke_icon(ui.painter(), egui::pos2(ix, cy), 17.0, Ico::Circle, theme().faint),
            }
            let col = if status == "in_progress" { theme().ink } else { theme().muted };
            ui.painter().text(
                egui::pos2(rect.min.x + 40.0, cy),
                Align2::LEFT_CENTER,
                ellipsize(ui.ctx(), goal, f(T_SMALL), (row_w - 52.0).max(40.0)),
                f(T_SMALL),
                col,
            );
            ui.interact(
                rect,
                ui.make_persistent_id(("rp-task", idx)),
                Sense::hover(),
            )
            .on_hover_text(goal.to_string());
        };
        if self.tasks_collapsed {
            let cur = steps
                .iter()
                .find(|s| s.get_str("status") == Some("in_progress"))
                .or_else(|| steps.iter().find(|s| s.get_str("status") != Some("completed")));
            if let Some(st) = cur {
                draw_task_row(
                    ui,
                    0,
                    st.get_str("goal").unwrap_or(""),
                    st.get_str("status").unwrap_or("pending"),
                    w,
                );
            } else {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 34.0), Sense::hover());
                stroke_icon(
                    ui.painter(),
                    egui::pos2(rect.min.x + 18.0, rect.center().y),
                    17.0,
                    Ico::Check,
                    theme().ok,
                );
                ui.painter().text(
                    egui::pos2(rect.min.x + 40.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    "All done",
                    f(T_SMALL),
                    theme().ok,
                );
            }
        } else {
            let cap = (panel_h * 0.25).clamp(96.0, 208.0);
            egui::ScrollArea::vertical()
                .id_salt("rp-tasks")
                .scroll_bar_visibility(
                    egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                )
                .auto_shrink([false, true])
                .max_height(cap)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    for (idx, st) in steps.iter().enumerate() {
                        draw_task_row(
                            ui,
                            idx,
                            st.get_str("goal").unwrap_or(""),
                            st.get_str("status").unwrap_or("pending"),
                            ui.available_width(),
                        );
                    }
                });
        }
    }

    fn plan_steps(&mut self) -> Vec<Value> {
        let sd = self.cfg.session_dir.clone();
        let plan_raw = self.cached(format!("plan:{sd:?}"), || {
            sd.as_ref()
                .and_then(|d| fs::read_to_string(d.join("plan.json")).ok())
                .unwrap_or_default()
        });
        match json::parse(&plan_raw) {
            Ok(v) => v.as_arr().unwrap_or(&[]).to_vec(),
            Err(_) => Vec::new(),
        }
    }

    fn has_plan(&mut self) -> bool {
        !self.plan_steps().is_empty()
    }

    fn clear_active_plan(&mut self) {
        if let Some(sd) = self.cfg.session_dir.clone() {
            let _ = fs::remove_file(sd.join("plan.json"));
            self.plan_completed_at.remove(&sd);
            self.io_cache.remove(&format!("plan:{:?}", Some(sd)));
        }
    }

    fn rp_files(&mut self, ui: &mut egui::Ui, h: f32) {
        let w = ui.available_width();
        let changed_count = self
            .git_status
            .as_ref()
            .filter(|g| g.workdir == self.cfg.workdir)
            .map(|g| g.changed.len())
            .unwrap_or(0);
        let (hrect, _) = ui.allocate_exact_size(Vec2::new(w, 36.0), Sense::hover());
        let hy = hrect.center().y;
        // Quiet T3 segmented switcher: [Files | Changes (N)]
        let show_commit_btn = self.rp_show_changes && changed_count > 0;
        let commit_btn_w = if show_commit_btn {
            Self::text_w(ui, "Commit", fm(T_CAPTION)) + 20.0
        } else {
            0.0
        };
        let max_tabs_w =
            (w - 38.0 - if show_commit_btn { commit_btn_w + 6.0 } else { 0.0 }).max(100.0);
        let files_lbl = "Files";
        let files_w = (Self::text_w(ui, files_lbl, fm(T_MICRO)) + 20.0).min(max_tabs_w * 0.42);
        let chg_lbl = if changed_count > 0 {
            format!("Changes ({changed_count})")
        } else {
            "Changes".to_string()
        };
        let chg_max = (max_tabs_w - files_w - 6.0).max(56.0);
        let chg_shown = ellipsize(ui.ctx(), &chg_lbl, fm(T_MICRO), (chg_max - 20.0).max(32.0));
        let chg_w = (Self::text_w(ui, &chg_shown, fm(T_MICRO)) + 20.0).min(chg_max);
        let track_r = egui::Rect::from_min_size(
            egui::pos2(hrect.min.x, hy - 15.0),
            Vec2::new(files_w + chg_w + 6.0, 30.0),
        );
        paint_segmented_track(ui.painter(), track_r);
        let f_rect = egui::Rect::from_min_size(
            egui::pos2(track_r.min.x + 2.0, track_r.min.y + 2.0),
            Vec2::new(files_w, 26.0),
        );
        let c_rect = egui::Rect::from_min_size(
            egui::pos2(f_rect.max.x + 2.0, track_r.min.y + 2.0),
            Vec2::new(chg_w, 26.0),
        );
        let f_resp = ui
            .interact(f_rect, ui.make_persistent_id("rp-tab-files"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let c_resp = ui
            .interact(c_rect, ui.make_persistent_id("rp-tab-changes"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        paint_segmented_pill(
            ui.painter(),
            f_rect,
            !self.rp_show_changes,
            f_resp.hovered() || f_resp.has_focus(),
        );
        ui.painter().text(
            f_rect.center(),
            Align2::CENTER_CENTER,
            files_lbl,
            if !self.rp_show_changes { fm(T_MICRO) } else { f(T_MICRO) },
            if !self.rp_show_changes || f_resp.hovered() || f_resp.has_focus() {
                theme().ink
            } else {
                theme().muted
            },
        );
        if f_resp.has_focus() {
            focus_ring(ui, f_rect, theme().r_chip);
        }
        paint_segmented_pill(
            ui.painter(),
            c_rect,
            self.rp_show_changes,
            c_resp.hovered() || c_resp.has_focus(),
        );
        ui.painter().text(
            c_rect.center(),
            Align2::CENTER_CENTER,
            &chg_shown,
            if self.rp_show_changes { fm(T_MICRO) } else { f(T_MICRO) },
            if self.rp_show_changes || c_resp.hovered() || c_resp.has_focus() {
                theme().ink
            } else if changed_count > 0 {
                theme().soft
            } else {
                theme().muted
            },
        );
        if c_resp.has_focus() {
            focus_ring(ui, c_rect, theme().r_chip);
        }
        if f_resp.clicked() {
            self.rp_show_changes = false;
        }
        if c_resp.clicked() {
            self.rp_show_changes = true;
            self.request_git_refresh(true);
        }
        let mut open_commit = false;
        if show_commit_btn {
            let cb_r = egui::Rect::from_min_max(
                egui::pos2(hrect.max.x - 36.0 - commit_btn_w, hy - 14.0),
                egui::pos2(hrect.max.x - 36.0, hy + 14.0),
            );
            let cb_resp = ui
                .interact(cb_r, ui.make_persistent_id("rp-changes-commit"), Sense::click())
                .on_hover_text("Commit changed files")
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let cb_hov = cb_resp.hovered() || cb_resp.has_focus();
            ui.painter().rect_filled(
                cb_r,
                CornerRadius::same(theme().r_ctrl),
                if cb_hov {
                    theme().sel_side
                } else {
                    theme().chip_subtle
                },
            );
            ui.painter().text(
                cb_r.center(),
                Align2::CENTER_CENTER,
                "Commit",
                fm(T_CAPTION),
                if cb_hov { theme().ink } else { theme().soft },
            );
            if cb_resp.has_focus() {
                focus_ring(ui, cb_r, theme().r_ctrl);
            }
            if cb_resp.clicked() {
                open_commit = true;
            }
        }
        let refresh_zone =
            egui::Rect::from_center_size(egui::pos2(hrect.max.x - 15.0, hy), Vec2::splat(30.0));
        if Self::rp_icon_at(ui, "rp-files-refresh", refresh_zone, Ico::Refresh, "Refresh files & git status") {
            self.dir_cache.clear();
            self.io_cache.clear();
            self.file_index_at = None;
            self.session_artifacts_cache = None;
            self.request_git_refresh(true);
        }
        if open_commit {
            self.open_commit_modal();
        }
        let open_rel = self.open_file.as_ref().map(|fv| (fv.rel.clone(), fv.is_diff));
        if self.rp_show_changes {
            let body_h = (h - 40.0).max(20.0);
            let items: Vec<ChangedFile> = self
                .git_status
                .as_ref()
                .filter(|g| g.workdir == self.cfg.workdir)
                .map(|g| g.changed.clone())
                .unwrap_or_default();
            let sd_opt = self.cfg.session_dir.clone();
            let (wt_items, race_items) = match &sd_opt {
                Some(sd) => {
                    let stale = match &self.session_artifacts_cache {
                        Some((cached_sd, at, _, _)) => {
                            cached_sd != sd || at.elapsed() >= std::time::Duration::from_secs(2)
                        }
                        None => true,
                    };
                    if stale {
                        let wt = scan_session_worktrees(sd);
                        let rc = scan_race_candidates(sd);
                        self.session_artifacts_cache =
                            Some((sd.clone(), std::time::Instant::now(), wt, rc));
                    }
                    self.session_artifacts_cache
                        .as_ref()
                        .map(|(_, _, wt, rc)| (wt.clone(), rc.clone()))
                        .unwrap_or_default()
                }
                None => (Vec::new(), Vec::new()),
            };
            let mut open_diff: Option<String> = None;
            let mut req_revert: Option<(String, String)> = None;
            let mut open_wt_diff: Option<(String, PathBuf)> = None;
            let mut apply_wt: Option<(String, PathBuf)> = None;
            let mut discard_wt: Option<(String, PathBuf)> = None;
            let mut open_cand_patch: Option<(usize, PathBuf)> = None;
            let mut apply_cand: Option<(usize, PathBuf)> = None;
            ui.allocate_ui_with_layout(
                Vec2::new(w, body_h),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_width(w);
                    if items.is_empty() && wt_items.is_empty() && race_items.is_empty() {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("Working tree clean.")
                                .font(f(T_MICRO))
                                .color(theme().faint),
                        );
                        return;
                    }
                    egui::ScrollArea::vertical()
                        .id_salt("rp-changes")
                        .auto_shrink([false, false])
                        .max_height(body_h)
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing = Vec2::ZERO;
                            for cf in &items {
                                let is_open = open_rel
                                    .as_ref()
                                    .map(|(r, d)| *d && r == &cf.rel)
                                    .unwrap_or(false);
                                let (r, _) = ui.allocate_exact_size(
                                    Vec2::new(ui.available_width(), 32.0),
                                    Sense::hover(),
                                );
                                let rev_zone = egui::Rect::from_center_size(
                                    egui::pos2(r.max.x - 14.0, r.center().y),
                                    Vec2::splat(24.0),
                                );
                                let row_zone = egui::Rect::from_min_max(
                                    r.min,
                                    egui::pos2(rev_zone.min.x - 2.0, r.max.y),
                                );
                                let resp = ui
                                    .interact(
                                        row_zone,
                                        ui.make_persistent_id(("rp-chg", &cf.rel)),
                                        Sense::click(),
                                    )
                                    .on_hover_text(format!("View diff: {}", cf.rel))
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                let rev_resp = ui
                                    .interact(
                                        rev_zone,
                                        ui.make_persistent_id(("rp-chg-rev", &cf.rel)),
                                        Sense::click(),
                                    )
                                    .on_hover_text("Revert file (saves checkpoint)")
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                let active = resp.hovered() || resp.has_focus() || rev_resp.hovered();
                                if is_open || active {
                                    ui.painter().rect(
                                        r,
                                        CornerRadius::same(theme().r_ctrl),
                                        if is_open {
                                            theme().sel_side
                                        } else {
                                            theme().hover_side
                                        },
                                        Stroke::NONE,
                                        egui::StrokeKind::Inside,
                                    );
                                }
                                let scol = match cf.status.as_str() {
                                    "A" | "?" => theme().ok,
                                    "D" => theme().red,
                                    _ => theme().diff_mod,
                                };
                                ui.painter().text(
                                    egui::pos2(r.min.x + 10.0, r.center().y),
                                    Align2::CENTER_CENTER,
                                    &cf.status,
                                    mono(T_MONO_CAPTION),
                                    scol,
                                );
                                let add_s = (cf.added > 0).then(|| format!("+{}", cf.added));
                                let rem_s = (cf.removed > 0).then(|| format!("-{}", cf.removed));
                                let add_w = add_s
                                    .as_deref()
                                    .map(|s| Self::text_w(ui, s, mono(T_MONO_CAPTION)))
                                    .unwrap_or(0.0);
                                let rem_w = rem_s
                                    .as_deref()
                                    .map(|s| Self::text_w(ui, s, mono(T_MONO_CAPTION)))
                                    .unwrap_or(0.0);
                                let sw = match (add_s.is_some(), rem_s.is_some()) {
                                    (true, true) => add_w + 6.0 + rem_w + 10.0,
                                    (true, false) => add_w + 10.0,
                                    (false, true) => rem_w + 10.0,
                                    (false, false) => 0.0,
                                };
                                let rev_reserve = if active { 28.0 } else { 8.0 };
                                let path_max = (r.width() - 28.0 - sw - rev_reserve).max(40.0);
                                ui.painter().text(
                                    egui::pos2(r.min.x + 24.0, r.center().y),
                                    Align2::LEFT_CENTER,
                                    ellipsize(ui.ctx(), &cf.rel, f(T_MICRO), path_max),
                                    f(T_MICRO),
                                    if is_open || active { theme().ink } else { theme().soft },
                                );
                                let mut rx = r.max.x - rev_reserve;
                                if let Some(rt) = rem_s {
                                    ui.painter().text(
                                        egui::pos2(rx, r.center().y),
                                        Align2::RIGHT_CENTER,
                                        rt,
                                        mono(T_MONO_CAPTION),
                                        theme().red,
                                    );
                                    rx -= rem_w + 6.0;
                                }
                                if let Some(at) = add_s {
                                    ui.painter().text(
                                        egui::pos2(rx, r.center().y),
                                        Align2::RIGHT_CENTER,
                                        at,
                                        mono(T_MONO_CAPTION),
                                        theme().ok,
                                    );
                                }
                                if active {
                                    stroke_icon(
                                        ui.painter(),
                                        rev_zone.center(),
                                        15.0,
                                        Ico::Reply,
                                        if rev_resp.hovered() { theme().red } else { theme().muted },
                                    );
                                }
                                if resp.has_focus() {
                                    focus_ring(ui, r, theme().r_ctrl);
                                }
                                if rev_resp.clicked() {
                                    req_revert = Some((cf.rel.clone(), cf.status.clone()));
                                } else if resp.clicked() {
                                    open_diff = Some(cf.rel.clone());
                                }
                            }
                            if !wt_items.is_empty() {
                                ui.add_space(12.0);
                                ui.label(
                                    RichText::new(format!("Worktrees ({})", wt_items.len()))
                                        .font(fm(T_CAPTION))
                                        .color(theme().muted),
                                );
                                ui.add_space(4.0);
                                for wt in &wt_items {
                                    let (r, _) = ui.allocate_exact_size(
                                        Vec2::new(ui.available_width(), 32.0),
                                        Sense::hover(),
                                    );
                                    let del_r = egui::Rect::from_center_size(
                                        egui::pos2(r.max.x - 14.0, r.center().y),
                                        Vec2::splat(26.0),
                                    );
                                    let app_r = egui::Rect::from_min_max(
                                        egui::pos2(del_r.min.x - 48.0, r.min.y + 4.0),
                                        egui::pos2(del_r.min.x - 4.0, r.max.y - 4.0),
                                    );
                                    let lbl_r = egui::Rect::from_min_max(
                                        r.min,
                                        egui::pos2(app_r.min.x - 4.0, r.max.y),
                                    );
                                    let lresp = ui
                                        .interact(lbl_r, ui.make_persistent_id(("wt-open", &wt.name)), Sense::click())
                                        .on_hover_text("View worktree diff")
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    let aresp = ui
                                        .interact(app_r, ui.make_persistent_id(("wt-apply", &wt.name)), Sense::click())
                                        .on_hover_text("Apply worktree diff (saves checkpoint)")
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    let dresp = ui
                                        .interact(del_r, ui.make_persistent_id(("wt-del", &wt.name)), Sense::click())
                                        .on_hover_text("Discard worktree")
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    if lresp.hovered() || aresp.hovered() || dresp.hovered() {
                                        ui.painter().rect_filled(r, CornerRadius::same(theme().r_ctrl), theme().hover_side);
                                    }
                                    stroke_icon(ui.painter(), egui::pos2(r.min.x + 11.0, r.center().y), 15.0, Ico::GitFork, theme().muted);
                                    let txt = format!("{} ({} file{})", wt.name, wt.changed_files, if wt.changed_files == 1 { "" } else { "s" });
                                    ui.painter().text(
                                        egui::pos2(r.min.x + 26.0, r.center().y),
                                        Align2::LEFT_CENTER,
                                        ellipsize(ui.ctx(), &txt, f(T_MICRO), (lbl_r.width() - 28.0).max(40.0)),
                                        f(T_MICRO),
                                        theme().soft,
                                    );
                                    ui.painter().rect_filled(
                                        app_r,
                                        CornerRadius::same(theme().r_chip),
                                        if aresp.hovered() { theme().sel_side } else { theme().chip_subtle },
                                    );
                                    ui.painter().text(app_r.center(), Align2::CENTER_CENTER, "Apply", fm(T_CAPTION), theme().ink);
                                    stroke_icon(
                                        ui.painter(),
                                        del_r.center(),
                                        15.0,
                                        Ico::Trash,
                                        if dresp.hovered() { theme().red } else { theme().muted },
                                    );
                                    if lresp.clicked() {
                                        open_wt_diff = Some((wt.name.clone(), wt.path.clone()));
                                    } else if aresp.clicked() {
                                        apply_wt = Some((wt.name.clone(), wt.path.clone()));
                                    } else if dresp.clicked() {
                                        discard_wt = Some((wt.name.clone(), wt.path.clone()));
                                    }
                                }
                            }
                            if !race_items.is_empty() {
                                ui.add_space(12.0);
                                ui.label(
                                    RichText::new(format!("Race candidates ({})", race_items.len()))
                                        .font(fm(T_CAPTION))
                                        .color(theme().muted),
                                );
                                ui.add_space(4.0);
                                for rc in &race_items {
                                    let (r, _) = ui.allocate_exact_size(
                                        Vec2::new(ui.available_width(), 30.0),
                                        Sense::hover(),
                                    );
                                    let show_apply = !rc.winner && rc.patch_path.is_some();
                                    let app_r = egui::Rect::from_min_max(
                                        egui::pos2(r.max.x - 46.0, r.min.y + 4.0),
                                        egui::pos2(r.max.x - 4.0, r.max.y - 4.0),
                                    );
                                    let lbl_max_x = if show_apply { app_r.min.x - 4.0 } else { r.max.x - 4.0 };
                                    let lbl_r = egui::Rect::from_min_max(r.min, egui::pos2(lbl_max_x, r.max.y));
                                    let lresp = ui
                                        .interact(lbl_r, ui.make_persistent_id(("rc-open", rc.idx)), Sense::click())
                                        .on_hover_text(&rc.summary)
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    if lresp.hovered() {
                                        ui.painter().rect_filled(r, CornerRadius::same(theme().r_ctrl), theme().hover_side);
                                    }
                                    let tag = if rc.winner {
                                        "Winner"
                                    } else if rc.check_code == Some(0) {
                                        "Pass"
                                    } else if rc.check_code.is_some() {
                                        "Fail"
                                    } else {
                                        "Alt"
                                    };
                                    let tag_col = if rc.winner || rc.check_code == Some(0) {
                                        theme().ok
                                    } else if rc.check_code.is_some() {
                                        theme().red
                                    } else {
                                        theme().muted
                                    };
                                    ui.painter().text(
                                        egui::pos2(r.min.x + 8.0, r.center().y),
                                        Align2::LEFT_CENTER,
                                        format!("#{} · {tag}", rc.idx),
                                        mono(T_MONO_CAPTION),
                                        tag_col,
                                    );
                                    if show_apply {
                                        let aresp = ui
                                            .interact(app_r, ui.make_persistent_id(("rc-apply", rc.idx)), Sense::click())
                                            .on_hover_text("Apply this candidate patch")
                                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                                        ui.painter().rect_filled(
                                            app_r,
                                            CornerRadius::same(theme().r_chip),
                                            if aresp.hovered() { theme().sel_side } else { theme().chip_subtle },
                                        );
                                        ui.painter().text(app_r.center(), Align2::CENTER_CENTER, "Apply", fm(T_CAPTION), theme().ink);
                                        if aresp.clicked() {
                                            if let Some(ref pf) = rc.patch_path {
                                                apply_cand = Some((rc.idx, pf.clone()));
                                            }
                                        }
                                    }
                                    if lresp.clicked() {
                                        if let Some(ref pf) = rc.patch_path {
                                            open_cand_patch = Some((rc.idx, pf.clone()));
                                        }
                                    }
                                }
                            }
                        });
                },
            );
            if let Some(rel) = open_diff {
                self.open_diff_view(&rel);
            } else if let Some((rel, status)) = req_revert {
                self.confirm_revert = Some((rel, status));
            } else if let Some((name, path)) = open_wt_diff {
                let d = read_worktree_diff(&path);
                if d.trim().is_empty() {
                    self.toast(&format!("{name} has no diff"), false);
                } else {
                    self.open_patch_view(&name, d);
                }
            } else if let Some((name, path)) = apply_wt {
                let d = read_worktree_diff(&path);
                if d.trim().is_empty() {
                    self.toast(&format!("{name} has no diff to apply"), true);
                } else {
                    if let Some(sd) = self.cfg.session_dir.clone() {
                        let _ = folk::snapshots::checkpoint(&self.cfg.workdir, &sd, &format!("before apply {name}"));
                    }
                    let patch_tmp = std::env::temp_dir()
                        .join(format!("folk-apply-wt-{}.patch", std::process::id()));
                    if fs::write(&patch_tmp, &d).is_ok() {
                        let ok = std::process::Command::new("git")
                            .arg("-C")
                            .arg(&self.cfg.workdir)
                            .args(["apply", "--3way"])
                            .arg(&patch_tmp)
                            .stdin(std::process::Stdio::null())
                            .stdout(std::process::Stdio::null())
                            .stderr(std::process::Stdio::null())
                            .status()
                            .map(|s| s.success())
                            .unwrap_or(false);
                        let _ = fs::remove_file(&patch_tmp);
                        if ok {
                            let _ = std::process::Command::new("git")
                                .arg("-C")
                                .arg(&self.cfg.workdir)
                                .args(["worktree", "remove", "--force"])
                                .arg(&path)
                                .stdin(std::process::Stdio::null())
                                .stdout(std::process::Stdio::null())
                                .stderr(std::process::Stdio::null())
                                .status();
                            let _ = std::process::Command::new("git")
                                .arg("-C")
                                .arg(&self.cfg.workdir)
                                .args(["worktree", "prune"])
                                .stdin(std::process::Stdio::null())
                                .stdout(std::process::Stdio::null())
                                .stderr(std::process::Stdio::null())
                                .status();
                            self.session_artifacts_cache = None;
                            self.request_git_refresh(true);
                            self.toast(&format!("Applied {name} (checkpoint saved)"), false);
                        } else {
                            self.toast(&format!("Could not apply {name} cleanly"), true);
                        }
                    }
                }
            } else if let Some((name, path)) = discard_wt {
                let _ = std::process::Command::new("git")
                    .arg("-C")
                    .arg(&self.cfg.workdir)
                    .args(["worktree", "remove", "--force"])
                    .arg(&path)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status();
                let _ = std::process::Command::new("git")
                    .arg("-C")
                    .arg(&self.cfg.workdir)
                    .args(["worktree", "prune"])
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status();
                self.session_artifacts_cache = None;
                self.toast(&format!("Discarded {name}"), false);
            } else if let Some((idx, pf)) = open_cand_patch {
                if let Ok(d) = fs::read_to_string(&pf) {
                    self.open_patch_view(&format!("patch: candidate #{idx}"), d);
                }
            } else if let Some((idx, pf)) = apply_cand {
                if let Some(sd) = self.cfg.session_dir.clone() {
                    let _ = folk::snapshots::checkpoint(&self.cfg.workdir, &sd, &format!("before apply candidate #{idx}"));
                }
                let ok = std::process::Command::new("git")
                    .arg("-C")
                    .arg(&self.cfg.workdir)
                    .args(["apply", "--3way"])
                    .arg(&pf)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false);
                if ok {
                    self.session_artifacts_cache = None;
                    self.request_git_refresh(true);
                    self.toast(&format!("Applied candidate #{idx} (checkpoint saved)"), false);
                } else {
                    self.toast(&format!("Could not apply candidate #{idx} cleanly"), true);
                }
            }
            return;
        }
        // Compact file filter input
        let filter_id = ui.make_persistent_id("rp-files-filter-input");
        let filter_focused = ui.memory(|m| m.has_focus(filter_id));
        let (frect, _) = ui.allocate_exact_size(Vec2::new(w, 32.0), Sense::hover());
        let fhov = ui.rect_contains_pointer(frect);
        let fhas = !self.files_filter.is_empty();
        ui.painter().rect_filled(
            frect,
            CornerRadius::same(theme().r_ctrl),
            if filter_focused {
                theme().sel_side
            } else if fhov || fhas {
                theme().hover_side
            } else {
                theme().pill_fill(12)
            },
        );
        stroke_icon(
            ui.painter(),
            egui::pos2(frect.min.x + 15.0, frect.center().y),
            15.0,
            Ico::Search,
            if filter_focused || fhov {
                theme().soft
            } else {
                theme().muted
            },
        );
        let clear_w = if !fhas { 8.0 } else { 28.0 };
        let te_rect = egui::Rect::from_min_max(
            egui::pos2(frect.min.x + 30.0, frect.min.y),
            egui::pos2(frect.max.x - clear_w, frect.max.y),
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(te_rect)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.files_filter)
                        .id(filter_id)
                        .hint_text(
                            RichText::new("Filter files…")
                                .font(f(T_MICRO))
                                .color(theme().muted),
                        )
                        .font(f(T_MICRO))
                        .text_color(theme().ink)
                        .align(Align2::LEFT_CENTER)
                        .min_size(Vec2::new(te_rect.width(), frect.height()))
                        .desired_width(te_rect.width())
                        .frame(Frame::NONE),
                );
            },
        );
        if fhas {
            let xr = egui::Rect::from_center_size(
                egui::pos2(frect.max.x - 15.0, frect.center().y),
                Vec2::splat(22.0),
            );
            let xresp = ui
                .interact(xr, ui.make_persistent_id("rp-files-filter-clear"), Sense::click())
                .on_hover_text("Clear filter")
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if xresp.hovered() || xresp.has_focus() {
                ui.painter().rect(
                    xr,
                    CornerRadius::same(theme().r_chip),
                    theme().press_side,
                    Stroke::NONE,
                    egui::StrokeKind::Inside,
                );
            }
            stroke_icon(
                ui.painter(),
                xr.center(),
                14.0,
                Ico::X,
                if xresp.hovered() || xresp.has_focus() {
                    theme().ink
                } else {
                    theme().muted
                },
            );
            if xresp.has_focus() {
                focus_ring(ui, xr, theme().r_chip);
            }
            if xresp.clicked() {
                self.files_filter.clear();
            }
        }
        ui.add_space(4.0);
        let used_h = ui.cursor().min.y - hrect.min.y;
        let body_h = (h - used_h).max(20.0);
        let wd = self.cfg.workdir.clone();
        let needle = self.files_filter.trim().to_lowercase();
        if !needle.is_empty() {
            self.ensure_file_index();
            let hits: Vec<String> = self
                .file_index
                .iter()
                .filter(|rel| rel.to_lowercase().contains(&needle))
                .take(80)
                .cloned()
                .collect();
            let mut open_hit: Option<String> = None;
            ui.allocate_ui_with_layout(
                Vec2::new(w, body_h),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_width(w);
                    if hits.is_empty() {
                        ui.label(
                            RichText::new("No matching files")
                                .font(f(T_MICRO))
                                .color(theme().faint),
                        );
                        return;
                    }
                    egui::ScrollArea::vertical()
                        .id_salt("rp-files-filter")
                        .auto_shrink([false, false])
                        .max_height(body_h)
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing = Vec2::ZERO;
                            for rel in &hits {
                                let is_open = open_rel
                                    .as_ref()
                                    .map(|(r, d)| !*d && r == rel)
                                    .unwrap_or(false);
                                let (r, resp) = ui.allocate_exact_size(
                                    Vec2::new(ui.available_width(), 30.0),
                                    Sense::click(),
                                );
                                let active = resp.hovered() || resp.has_focus();
                                if is_open || active {
                                    ui.painter().rect(
                                        r,
                                        CornerRadius::same(theme().r_ctrl),
                                        if is_open {
                                            theme().sel_side
                                        } else {
                                            theme().hover_side
                                        },
                                        Stroke::NONE,
                                        egui::StrokeKind::Inside,
                                    );
                                }
                                stroke_icon(
                                    ui.painter(),
                                    egui::pos2(r.min.x + 12.0, r.center().y),
                                    16.0,
                                    Ico::FileText,
                                    if is_open { theme().ink } else { theme().muted },
                                );
                                ui.painter().text(
                                    egui::pos2(r.min.x + 28.0, r.center().y),
                                    Align2::LEFT_CENTER,
                                    ellipsize(ui.ctx(), rel, f(T_MICRO), (r.width() - 36.0).max(40.0)),
                                    f(T_MICRO),
                                    if is_open || active { theme().ink } else { theme().soft },
                                );
                                if resp.has_focus() {
                                    focus_ring(ui, r, theme().r_ctrl);
                                }
                                if resp
                                    .on_hover_text(rel.as_str())
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    open_hit = Some(rel.clone());
                                }
                            }
                        });
                },
            );
            if let Some(rel) = open_hit {
                let full = wd.join(&rel);
                self.open_file_view(&full, &rel);
            }
            return;
        }
        let empty = self
            .cached(format!("nonempty:{wd:?}"), || {
                if fs::read_dir(&wd)
                    .ok()
                    .and_then(|mut rd| rd.next())
                    .is_some()
                {
                    "1".to_string()
                } else {
                    String::new()
                }
            })
            .is_empty();
        ui.allocate_ui_with_layout(
            Vec2::new(w, body_h),
            Layout::top_down(Align::Min),
            |ui| {
                ui.set_width(w);
                if empty {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("No files in this folder.")
                            .font(f(T_MICRO))
                            .color(theme().faint),
                    );
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("rp-files")
                        .scroll_bar_visibility(
                            egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                        )
                        .auto_shrink([false, false])
                        .max_height(body_h)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.spacing_mut().item_spacing = Vec2::ZERO;
                            self.dir_rows(ui, &wd, 0, 0);
                        });
                }
            },
        );
    }

    fn rp_widgets(&mut self, ui: &mut egui::Ui, h: f32, active_project: &str) {
        let w = ui.available_width();
        let (hrect, _) = ui.allocate_exact_size(Vec2::new(w, 36.0), Sense::hover());
        let hy = hrect.center().y;
        ui.painter().text(
            egui::pos2(hrect.min.x + 2.0, hy),
            Align2::LEFT_CENTER,
            "Widgets",
            fm(T_SMALL),
            theme().muted,
        );
        let plus_zone =
            egui::Rect::from_center_size(egui::pos2(hrect.max.x - 15.0, hy), Vec2::splat(30.0));
        if Self::rp_icon_at(ui, "rp-widgets-add", plus_zone, Ico::Plus, "New widget") {
            self.open_new_widget_modal();
        }
        let body_h = (h - 36.0).max(20.0);
        let visible = agent::widgets_for_project(&self.custom, active_project);
        let mut rm: Option<String> = None;
        let mut refreshed: Option<String> = None;
        let mut edit: Option<(String, String, String, String, String)> = None;
        ui.allocate_ui_with_layout(
            Vec2::new(w, body_h),
            Layout::top_down(Align::Min),
            |ui| {
                ui.set_width(w);
                if visible.is_empty() {
                    ui.add_space(2.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new("No widgets for this project.")
                                .font(f(T_MICRO))
                                .color(theme().faint),
                        )
                        .wrap(),
                    );
                    return;
                }
                egui::ScrollArea::vertical()
                    .id_salt("rp-widgets")
                    .scroll_bar_visibility(
                        egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                    )
                    .auto_shrink([false, false])
                    .max_height(body_h)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        for wj in &visible {
                            let kind = wj.get_str("kind").unwrap_or("").to_string();
                            let id = wj.get_str("id").unwrap_or("").to_string();
                            let name = wj.get_str("name").unwrap_or(&id).to_string();
                            let proj = wj.get_str("project").unwrap_or("").trim().to_string();
                            let scope = if proj.is_empty() { "global" } else { "project" };
                            let badge = if proj.is_empty() {
                                "Global".to_string()
                            } else {
                                project_name(Some(&proj))
                            };
                            let spec = Self::widget_spec(wj);
                            ui.push_id(("widget", &id), |ui| {
                                let (rect, _) = ui.allocate_exact_size(
                                    Vec2::new(ui.available_width(), 40.0),
                                    Sense::hover(),
                                );
                                let cy = rect.center().y;
                                let collapsed = self.widgets_collapsed.contains(&id);
                                let act_w = if kind == "list" { 104.0 } else { 72.0 };
                                let toggle_zone = egui::Rect::from_min_max(
                                    rect.min,
                                    egui::pos2(rect.max.x - act_w, rect.max.y),
                                );
                                let tresp = ui
                                    .interact(
                                        toggle_zone,
                                        ui.make_persistent_id(("rp-wtog", &id)),
                                        Sense::click(),
                                    )
                                    .on_hover_text(if collapsed {
                                        "Expand widget"
                                    } else {
                                        "Collapse widget"
                                    })
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                let thov = tresp.hovered() || tresp.has_focus();
                                if thov {
                                    ui.painter().rect(
                                        toggle_zone,
                                        CornerRadius::same(theme().r_ctrl),
                                        theme().hover_side,
                                        Stroke::NONE,
                                        egui::StrokeKind::Inside,
                                    );
                                }
                                if tresp.has_focus() {
                                    focus_ring(ui, toggle_zone, theme().r_ctrl);
                                }
                                if tresp.clicked() {
                                    if collapsed {
                                        self.widgets_collapsed.remove(&id);
                                    } else {
                                        self.widgets_collapsed.insert(id.clone());
                                    }
                                }
                                stroke_icon(
                                    ui.painter(),
                                    egui::pos2(rect.min.x + 8.0, cy),
                                    15.0,
                                    if collapsed { Ico::ChevRight } else { Ico::ChevDown },
                                    if thov { theme().ink } else { theme().muted },
                                );
                                let badge_w = Self::text_w(ui, &badge, f(T_CAPTION)) + 12.0;
                                let title_max = (rect.width() - act_w - 28.0 - badge_w - 6.0).max(36.0);
                                let shown_name = ellipsize(ui.ctx(), &name, fm(T_SMALL), title_max);
                                let name_w = Self::text_w(ui, &shown_name, fm(T_SMALL));
                                ui.painter().text(
                                    egui::pos2(rect.min.x + 24.0, cy),
                                    Align2::LEFT_CENTER,
                                    shown_name,
                                    fm(T_SMALL),
                                    if thov { theme().ink } else { theme().soft },
                                );
                                if rect.min.x + 24.0 + name_w + 8.0 + badge_w < rect.max.x - act_w {
                                    let br = egui::Rect::from_min_size(
                                        egui::pos2(rect.min.x + 24.0 + name_w + 6.0, cy - 10.0),
                                        Vec2::new(badge_w, 20.0),
                                    );
                                    ui.painter().rect_filled(
                                        br,
                                        CornerRadius::same(theme().r_chip),
                                        theme().chip_subtle,
                                    );
                                    ui.painter().text(
                                        br.center(),
                                        Align2::CENTER_CENTER,
                                        &badge,
                                        f(T_CAPTION),
                                        theme().muted,
                                    );
                                }
                                let x_zone = egui::Rect::from_center_size(
                                    egui::pos2(rect.max.x - 18.0, cy),
                                    Vec2::splat(32.0),
                                );
                                let xresp = ui
                                    .interact(
                                        x_zone,
                                        ui.make_persistent_id(("rp-wx", &id)),
                                        Sense::click(),
                                    )
                                    .on_hover_text("Remove widget")
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                if xresp.hovered() || xresp.has_focus() {
                                    ui.painter().rect(
                                        x_zone,
                                        CornerRadius::same(theme().r_ctrl),
                                        theme().hover_side,
                                        Stroke::NONE,
                                        egui::StrokeKind::Inside,
                                    );
                                }
                                stroke_icon(
                                    ui.painter(),
                                    x_zone.center(),
                                    18.0,
                                    Ico::X,
                                    if xresp.hovered() || xresp.has_focus() {
                                        theme().red
                                    } else {
                                        theme().muted
                                    },
                                );
                                if xresp.has_focus() {
                                    focus_ring(ui, x_zone, theme().r_ctrl);
                                }
                                if xresp.clicked() {
                                    rm = Some(id.clone());
                                }
                                let edit_cx = if kind == "list" {
                                    rect.max.x - 82.0
                                } else {
                                    rect.max.x - 50.0
                                };
                                let e_zone = egui::Rect::from_center_size(
                                    egui::pos2(edit_cx, cy),
                                    Vec2::splat(32.0),
                                );
                                let eresp = ui
                                    .interact(
                                        e_zone,
                                        ui.make_persistent_id(("rp-we", &id)),
                                        Sense::click(),
                                    )
                                    .on_hover_text("Edit widget")
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                if eresp.hovered() || eresp.has_focus() {
                                    ui.painter().rect(
                                        e_zone,
                                        CornerRadius::same(theme().r_ctrl),
                                        theme().hover_side,
                                        Stroke::NONE,
                                        egui::StrokeKind::Inside,
                                    );
                                }
                                stroke_icon(
                                    ui.painter(),
                                    e_zone.center(),
                                    18.0,
                                    Ico::Pencil,
                                    if eresp.hovered() || eresp.has_focus() {
                                        theme().ink
                                    } else {
                                        theme().muted
                                    },
                                );
                                if eresp.has_focus() {
                                    focus_ring(ui, e_zone, theme().r_ctrl);
                                }
                                if eresp.clicked() {
                                    edit = Some((
                                        id.clone(),
                                        name.clone(),
                                        kind.clone(),
                                        scope.to_string(),
                                        spec.clone(),
                                    ));
                                }
                                if kind == "list" {
                                    let r_zone = egui::Rect::from_center_size(
                                        egui::pos2(rect.max.x - 50.0, cy),
                                        Vec2::splat(32.0),
                                    );
                                    let rresp = ui
                                        .interact(
                                            r_zone,
                                            ui.make_persistent_id(("rp-wr", &id)),
                                            Sense::click(),
                                        )
                                        .on_hover_text("Refresh output")
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    if rresp.hovered() || rresp.has_focus() {
                                        ui.painter().rect(
                                            r_zone,
                                            CornerRadius::same(theme().r_ctrl),
                                            theme().hover_side,
                                            Stroke::NONE,
                                            egui::StrokeKind::Inside,
                                        );
                                    }
                                    stroke_icon(
                                        ui.painter(),
                                        r_zone.center(),
                                        18.0,
                                        Ico::Refresh,
                                        if rresp.hovered() || rresp.has_focus() {
                                            theme().ink
                                        } else {
                                            theme().muted
                                        },
                                    );
                                    if rresp.has_focus() {
                                        focus_ring(ui, r_zone, theme().r_ctrl);
                                    }
                                    if rresp.clicked() {
                                        refreshed = Some(id.clone());
                                    }
                                }
                                if !self.widgets_collapsed.contains(&id) {
                                    self.custom_widget_body(ui, &id, &kind, &spec);
                                }
                                ui.add_space(8.0);
                            });
                        }
                    });
            },
        );
        if let Some(id) = refreshed {
            self.list_cache.remove(&id);
        }
        if let Some((id, name, kind, scope, spec)) = edit {
            self.new_widget = true;
            self.nw_edit_id = Some(id);
            self.nw_name = name;
            self.nw_kind = if kind.is_empty() {
                "text".to_string()
            } else {
                kind
            };
            self.nw_scope = scope;
            self.nw_spec = spec;
            self.nw_focus = true;
            self.nw_error.clear();
            self.nw_test_output = None;
            self.nw_test_pending = false;
        }
        if let Some(id) = rm {
            self.remove_custom_widget(id);
        }
    }

    fn remove_custom_widget(&mut self, id: String) {
        let mut list = self.custom.clone();
        list.retain(|x| x.get_str("id").unwrap_or("") != id);
        let _ = agent::save_custom_widgets(&list);
        self.custom = list;
        self.widgets_mtime = super::mtime_of(&agent::widgets_path());
        self.list_cache.remove(&id);
        self.io_cache.clear();
        self.dir_cache.clear();
    }

    fn widget_spec(w: &Value) -> String {
        match w.get_str("kind").unwrap_or("") {
            "filetree" => w.get_str("root").unwrap_or("").to_string(),
            "text" => w.get_str("file").unwrap_or("").to_string(),
            _ => w.get_str("cmd").unwrap_or("").to_string(),
        }
    }

    fn custom_widget_body(&mut self, ui: &mut egui::Ui, id: &str, kind: &str, spec: &str) {
        let path = if Path::new(spec).is_absolute() {
            PathBuf::from(spec)
        } else {
            self.cfg.workdir.join(spec)
        };
        if kind == "filetree" {
            self.dir_rows(ui, &path, 0, 12);
        } else if kind == "text" {
            self.widget_text_body(ui, &path, spec);
        } else {
            self.widget_list_body(ui, id, spec);
        }
    }

    fn widget_text_body(&mut self, ui: &mut egui::Ui, path: &Path, spec: &str) {
        let raw = self.cached(format!("text:{path:?}"), || match fs::read_to_string(path) {
            Ok(s) => format!("OK:{s}"),
            Err(_) => "ERR:".to_string(),
        });
        Frame::new()
            .fill(theme().bg)
            .corner_radius(CornerRadius::same(theme().r_card))
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                if let Some(body) = raw.strip_prefix("OK:") {
                    if body.is_empty() {
                        ui.label(
                            RichText::new("(empty file)")
                                .font(mono(T_MONO_MICRO))
                                .color(theme().muted),
                        );
                        return;
                    }
                    let is_md = path
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| matches!(e.to_ascii_lowercase().as_str(), "md" | "markdown"))
                        .unwrap_or(false);
                    let w = (ui.available_width() - 2.0).max(40.0);
                    let cleaned: Vec<String> = if is_md {
                        body.lines()
                            .map(Self::strip_html_tags)
                            .filter(|l| !l.trim().is_empty())
                            .collect()
                    } else {
                        body.lines().map(|l| l.to_string()).collect()
                    };
                    let total = cleaned.len();
                    let shown = total.min(if is_md { 10 } else { 24 });
                    if is_md {
                        Self::compact_widget_md(ui, &cleaned[..shown], w);
                    } else {
                        let text = cleaned[..shown].join("\n");
                        ui.add(
                            egui::Label::new(
                                RichText::new(text)
                                    .font(mono(T_MONO_MICRO))
                                    .color(theme().muted),
                            )
                            .selectable(true)
                            .wrap(),
                        );
                    }
                    if total > shown {
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new(format!("… {} more lines", total - shown))
                                .font(f(T_MICRO))
                                .color(theme().muted),
                        );
                    }
                } else {
                    ui.label(
                        RichText::new(format!("cannot read {spec}"))
                            .font(mono(T_MONO_MICRO))
                            .color(theme().red),
                    );
                }
            });
    }

    fn widget_list_body(&mut self, ui: &mut egui::Ui, id: &str, spec: &str) {
        let stale = match self.list_cache.get(id) {
            Some((t, _, _)) => t.elapsed() >= std::time::Duration::from_secs(15),
            None => true,
        };
        if stale && !self.list_pending.contains(id) {
            self.list_pending.insert(id.to_string());
            let tx = self.list_tx.clone();
            let id2 = id.to_string();
            let workdir = self.cfg.workdir.clone();
            let spec = spec.to_string();
            let ctx_opt = self.egui_ctx.clone();
            thread::spawn(move || {
                let (ok, out) = run_list_command(&workdir, &spec);
                let _ = tx.send((id2, ok, out));
                if let Some(c) = ctx_opt {
                    c.request_repaint();
                }
            });
        }
        let cached = self
            .list_cache
            .get(id)
            .map(|(_, ok, o)| (*ok, o.clone()));
        Frame::new()
            .fill(theme().bg)
            .corner_radius(CornerRadius::same(theme().r_card))
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                let Some((ok, text)) = cached else {
                    ui.label(
                        RichText::new("loading…")
                            .font(mono(T_MONO_MICRO))
                            .color(theme().muted),
                    );
                    return;
                };
                if text.trim().is_empty() {
                    ui.label(
                        RichText::new("no output")
                            .font(mono(T_MONO_MICRO))
                            .color(theme().muted),
                    );
                    return;
                }
                let col = if ok { theme().muted } else { theme().red };
                let max_w = (ui.available_width() - 2.0).max(40.0);
                for l in text.lines().take(40) {
                    let line = ellipsize(ui.ctx(), l, mono(T_MONO_MICRO), max_w);
                    ui.add(
                        egui::Label::new(
                            RichText::new(line).font(mono(T_MONO_MICRO)).color(col),
                        )
                        .truncate(),
                    )
                    .on_hover_text(l.to_string());
                }
            });
    }

    pub(crate) fn dir_rows(&mut self, ui: &mut egui::Ui, root: &Path, depth: usize, cap_hint: usize) {
        if depth > 6 || ui.cursor().min.y == f32::INFINITY {
            return;
        }
        let mut dirs: Vec<String> = Vec::new();
        let mut files: Vec<String> = Vec::new();
        let cache_key = root.display().to_string();
        let mut have_cache = false;
        if let Some((t, d, f)) = self.dir_cache.get(&cache_key) {
            if t.elapsed() < std::time::Duration::from_millis(2000) {
                dirs = d.clone();
                files = f.clone();
                have_cache = true;
            }
        }
        if !have_cache {
            if let Ok(rd) = fs::read_dir(root) {
                for e in rd.flatten() {
                    let name = e.file_name().to_string_lossy().to_string();
                    if name.starts_with('.') || name == "target" || name == "node_modules" {
                        continue;
                    }
                    if e.path().is_dir() {
                        dirs.push(name);
                    } else {
                        files.push(name);
                    }
                }
            }
            dirs.sort_by_key(|n| n.to_lowercase());
            files.sort_by_key(|n| n.to_lowercase());
            self.dir_cache.insert(
                cache_key.clone(),
                (std::time::Instant::now(), dirs.clone(), files.clone()),
            );
        }
        let more_dirs_key = format!("more-dirs:{}", cache_key);
        let more_files_key = format!("more-files:{}", cache_key);
        let cap = if cap_hint > 10 { cap_hint } else { 10 };
        let n_dirs = dirs.len().min(if self.show_all.contains(&more_dirs_key) {
            200
        } else {
            cap
        });
        let n_files = files.len().min(if self.show_all.contains(&more_files_key) {
            200
        } else {
            cap
        });
        let indent = depth as f32 * 14.0 + 2.0;
        let row_w = ui.available_width();
        let max_name_w = (row_w - indent - 54.0).max(40.0);
        let row_font = f(T_SMALL);
        for name in &dirs[..n_dirs] {
            let path = root.join(name);
            let key = path.to_string_lossy().to_string();
            let open = self.expanded.contains(&key);
            let (rect, resp) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
            let active = resp.hovered() || resp.has_focus();
            if active {
                ui.painter().rect(
                    rect,
                    CornerRadius::same(theme().r_ctrl),
                    theme().hover_side,
                    Stroke::NONE,
                    egui::StrokeKind::Inside,
                );
            }
            let ty = rect.center().y;
            stroke_icon(
                ui.painter(),
                egui::pos2(rect.min.x + indent + 8.0, ty),
                16.0,
                if open { Ico::ChevDown } else { Ico::ChevRight },
                theme().muted,
            );
            stroke_icon(
                ui.painter(),
                egui::pos2(rect.min.x + indent + 26.0, ty),
                18.0,
                if open { Ico::FolderOpen } else { Ico::Folder },
                theme().muted,
            );
            let shown = ellipsize(ui.ctx(), name, row_font.clone(), max_name_w);
            ui.painter().text(
                egui::pos2(rect.min.x + indent + 42.0, ty),
                Align2::LEFT_CENTER,
                shown,
                row_font.clone(),
                if active { theme().ink } else { theme().soft },
            );
            let resp = resp
                .on_hover_text(name.as_str())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.has_focus() {
                focus_ring(ui, rect, theme().r_ctrl);
            }
            if resp.clicked() {
                if open {
                    self.expanded.remove(&key);
                } else {
                    self.expanded.insert(key.clone());
                }
            }
            if open {
                self.dir_rows(ui, &path, depth + 1, 0);
            }
        }
        if dirs.len() > n_dirs {
            let (r, resp) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            let hov = resp.hovered() || resp.has_focus();
            if hov {
                ui.painter().rect(
                    r,
                    CornerRadius::same(theme().r_ctrl),
                    theme().hover_side,
                    Stroke::NONE,
                    egui::StrokeKind::Inside,
                );
            }
            stroke_icon(
                ui.painter(),
                egui::pos2(r.min.x + indent + 8.0, r.center().y),
                16.0,
                Ico::ChevDown,
                theme().muted,
            );
            ui.painter().text(
                egui::pos2(r.min.x + indent + 42.0, r.center().y),
                Align2::LEFT_CENTER,
                format!("+{} more folders", dirs.len() - n_dirs),
                f(T_SMALL),
                if hov { theme().soft } else { theme().muted },
            );
            if resp.has_focus() {
                focus_ring(ui, r, theme().r_ctrl);
            }
            if resp.clicked() {
                self.show_all.insert(more_dirs_key.clone());
            }
        }
        for name in &files[..n_files] {
            let full = root.join(name);
            let rel = full
                .strip_prefix(&self.cfg.workdir)
                .unwrap_or(&full)
                .display()
                .to_string();
            let is_open = self
                .open_file
                .as_ref()
                .map(|f| f.path == full && !f.is_diff)
                .unwrap_or(false);
            let (rect, resp) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
            let active = resp.hovered() || resp.has_focus();
            if is_open || active {
                ui.painter().rect(
                    rect,
                    CornerRadius::same(theme().r_ctrl),
                    if is_open {
                        theme().sel_side
                    } else {
                        theme().hover_side
                    },
                    Stroke::NONE,
                    egui::StrokeKind::Inside,
                );
            }
            let ty = rect.center().y;
            stroke_icon(
                ui.painter(),
                egui::pos2(rect.min.x + indent + 26.0, ty),
                18.0,
                Ico::FileText,
                if is_open { theme().ink } else { theme().muted },
            );
            let shown = ellipsize(ui.ctx(), name, row_font.clone(), max_name_w);
            ui.painter().text(
                egui::pos2(rect.min.x + indent + 42.0, ty),
                Align2::LEFT_CENTER,
                shown,
                row_font.clone(),
                if is_open || active { theme().ink } else { theme().soft },
            );
            let resp = resp
                .on_hover_text(format!("Open {}", rel))
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.has_focus() {
                focus_ring(ui, rect, theme().r_ctrl);
            }
            if resp.clicked() {
                self.open_file_view(&full, &rel);
            }
        }
        if files.len() > n_files {
            let (r, resp) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            let hov = resp.hovered() || resp.has_focus();
            if hov {
                ui.painter().rect(
                    r,
                    CornerRadius::same(theme().r_ctrl),
                    theme().hover_side,
                    Stroke::NONE,
                    egui::StrokeKind::Inside,
                );
            }
            stroke_icon(
                ui.painter(),
                egui::pos2(r.min.x + indent + 8.0, r.center().y),
                16.0,
                Ico::ChevDown,
                theme().muted,
            );
            ui.painter().text(
                egui::pos2(r.min.x + indent + 42.0, r.center().y),
                Align2::LEFT_CENTER,
                format!("+{} more files", files.len() - n_files),
                f(T_SMALL),
                if hov { theme().soft } else { theme().muted },
            );
            if resp.has_focus() {
                focus_ring(ui, r, theme().r_ctrl);
            }
            if resp.clicked() {
                self.show_all.insert(more_files_key.clone());
            }
        }
    }

    fn strip_inline_md(s: &str) -> String {
        let mut out = String::new();
        let mut chars = s.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '`' => {}
                '*' | '_' => {
                    if chars.peek() == Some(&c) {
                        chars.next();
                    }
                }
                '[' => {
                    let mut label = String::new();
                    let mut found = false;
                    for ch in chars.by_ref() {
                        if ch == ']' {
                            found = true;
                            break;
                        }
                        label.push(ch);
                    }
                    if found {
                        if chars.peek() == Some(&'(') {
                            chars.next();
                            for ch in chars.by_ref() {
                                if ch == ')' {
                                    break;
                                }
                            }
                        }
                        out.push_str(&label);
                    } else {
                        out.push('[');
                        out.push_str(&label);
                    }
                }
                _ => out.push(c),
            }
        }
        out
    }

    fn compact_widget_md(ui: &mut egui::Ui, lines: &[String], w: f32) {
        ui.set_max_width(w);
        let mut in_code = false;
        for raw in lines {
            let t = raw.trim_start();
            if t.trim() == "```" || t.starts_with("```") {
                in_code = !in_code;
                continue;
            }
            if in_code {
                ui.add(
                    egui::Label::new(
                        RichText::new(raw)
                            .font(mono(T_MONO_CAPTION))
                            .color(theme().soft),
                    )
                    .selectable(true)
                    .wrap(),
                );
                continue;
            }
            if t.is_empty() {
                continue;
            }
            if t == "---" || t == "***" || t == "___" {
                ui.add_space(4.0);
                let (hr, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
                ui.painter().rect_filled(hr, CornerRadius::ZERO, theme().hair);
                ui.add_space(4.0);
                continue;
            }
            let hashes = t.chars().take_while(|&c| c == '#').count();
            if (1..=6).contains(&hashes) && t[hashes..].starts_with(' ') {
                let body = Self::strip_inline_md(t[hashes..].trim());
                let size = if hashes <= 2 { T_SMALL } else { T_MICRO };
                ui.add(
                    egui::Label::new(RichText::new(body).font(fm(size)).color(theme().ink)).wrap(),
                );
                ui.add_space(2.0);
                continue;
            }
            let stripped = t
                .strip_prefix("> ")
                .or_else(|| t.strip_prefix('>'))
                .map(|q| q.trim_start().to_string())
                .unwrap_or_else(|| t.to_string());
            enum Mark<'a> {
                None,
                Bullet,
                Task(bool),
                Num(&'a str),
            }
            let (mark, body) = if let Some(b) = stripped
                .strip_prefix("- ")
                .or_else(|| stripped.strip_prefix("* "))
            {
                if let Some(rest) = b
                    .strip_prefix("[x] ")
                    .or_else(|| b.strip_prefix("[X] "))
                {
                    (Mark::Task(true), rest)
                } else if let Some(rest) = b.strip_prefix("[ ] ") {
                    (Mark::Task(false), rest)
                } else {
                    (Mark::Bullet, b)
                }
            } else if let Some(pos) = stripped.find(". ") {
                if !stripped[..pos].is_empty()
                    && stripped[..pos].chars().all(|c| c.is_ascii_digit())
                {
                    (Mark::Num(&stripped[..pos + 1]), &stripped[pos + 2..])
                } else {
                    (Mark::None, stripped.as_str())
                }
            } else {
                (Mark::None, stripped.as_str())
            };
            let body = Self::strip_inline_md(body);
            match mark {
                Mark::None => {
                    ui.add(
                        egui::Label::new(
                            RichText::new(body).font(f(T_MICRO)).color(theme().soft),
                        )
                        .wrap(),
                    );
                }
                Mark::Bullet => {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                        let (mr, _) = ui.allocate_exact_size(Vec2::new(12.0, 18.0), Sense::hover());
                        ui.painter()
                            .circle_filled(mr.center(), 2.2, theme().muted);
                        ui.add(
                            egui::Label::new(
                                RichText::new(body).font(f(T_MICRO)).color(theme().soft),
                            )
                            .wrap(),
                        );
                    });
                }
                Mark::Task(done) => {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                        let (mr, _) = ui.allocate_exact_size(Vec2::new(18.0, 18.0), Sense::hover());
                        paint_checkbox(ui.painter(), mr.center(), done, false);
                        ui.add(
                            egui::Label::new(
                                RichText::new(body).font(f(T_MICRO)).color(if done {
                                    theme().muted
                                } else {
                                    theme().soft
                                }),
                            )
                            .wrap(),
                        );
                    });
                }
                Mark::Num(num) => {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                        ui.add(egui::Label::new(
                            RichText::new(num).font(f(T_MICRO)).color(theme().muted),
                        ));
                        ui.add(
                            egui::Label::new(
                                RichText::new(body).font(f(T_MICRO)).color(theme().soft),
                            )
                            .wrap(),
                        );
                    });
                }
            }
        }
    }

    fn strip_html_tags(line: &str) -> String {
        let mut out = String::new();
        let mut in_tag = false;
        for ch in line.chars() {
            if in_tag {
                if ch == '>' {
                    in_tag = false;
                }
                continue;
            }
            if ch == '<' {
                in_tag = true;
                continue;
            }
            out.push(ch);
        }
        out.trim_end().to_string()
    }
}
