use super::git_data::run_list_command;
use super::widget_render::{render_widget_list, render_widget_text, WidgetRenderEvent};
use crate::gui::mtime_of;
use crate::gui::theme::*;
use crate::gui::ui_kit;
use crate::gui::FolkApp;
use eframe::egui::{self, Align2, CornerRadius, Frame, Margin, RichText, Sense, Vec2};
use folk::agent;
use folk::json::Value;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

pub(super) enum WidgetAction {
    Remove(String),
    Refresh(String, String, bool),
    Edit(Value),
    EditWithAgent(String),
    OpenFile(PathBuf, String, Option<usize>),
    OpenCommit(String),
    CopyText(String, String),
    OpenUrl(String),
    Compose(String),
    Error(String),
}

impl FolkApp {
    pub(super) fn rp_widgets(&mut self, ui: &mut egui::Ui, active_project: &str) {
        let (header, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::hover());
        ui.painter().text(
            egui::pos2(header.left() + 5.0, header.center().y),
            Align2::LEFT_CENTER,
            "Widgets",
            fm(T_CAPTION),
            theme().ink,
        );
        let add_button = egui::Rect::from_center_size(
            egui::pos2(header.right() - 12.0, header.center().y),
            Vec2::splat(24.0),
        );
        let with_agent = ui_kit::popup_menu_at(
            ui,
            add_button,
            "rp-new-widget",
            "Add widget",
            Some(Ico::Plus),
            true,
            !self.any_modal_open,
            |ui| {
                ui.set_min_width(152.0);
                if ui.button("Build with agent…").clicked() {
                    Some(true)
                } else if ui.button("New manually…").clicked() {
                    Some(false)
                } else {
                    None
                }
            },
        )
        .flatten();
        match with_agent {
            Some(true) => self.open_widget_agent_request(None),
            Some(false) => self.open_new_widget_modal(),
            None => {}
        }
        ui.add_space(3.0);

        self.rp.native_widgets.drain(&self.rp.custom);
        let visible = agent::widgets_for_project(&self.rp.custom, active_project);
        if visible.is_empty() {
            ui.add(
                egui::Label::new(
                    RichText::new("Ask Folk for a widget or choose a template.")
                        .font(f(T_SMALL))
                        .color(theme().muted),
                )
                .wrap(),
            );
            return;
        }

        let mut action = None;
        for (index, widget) in visible.iter().enumerate() {
            if index > 0 {
                ui.add_space(13.0);
            }
            action = self.widget_section(ui, widget).or(action);
        }

        match action {
            Some(WidgetAction::Refresh(id, spec, is_global)) => {
                self.spawn_list_widget_refresh(ui.ctx(), &id, &spec, is_global)
            }
            Some(WidgetAction::CopyText(text, what)) => {
                if text.trim().is_empty() {
                    self.toast(&format!("No {what} to copy"), false);
                } else {
                    ui.ctx().copy_text(text);
                    self.toast(&format!("Copied {what}"), false);
                }
            }
            Some(WidgetAction::OpenFile(path, rel, Some(line))) => {
                self.open_file_view_at_line(&path, &rel, line);
            }
            Some(WidgetAction::OpenFile(path, rel, None)) => self.open_file_view(&path, &rel),
            Some(WidgetAction::OpenCommit(sha)) => self.open_commit_diff(&sha),
            Some(WidgetAction::Edit(widget)) => self.open_edit_widget_modal(&widget),
            Some(WidgetAction::EditWithAgent(id)) => self.open_widget_agent_request(Some(id)),
            Some(WidgetAction::Remove(id)) => self.remove_custom_widget(id),
            Some(WidgetAction::OpenUrl(url)) => ui.ctx().open_url(egui::OpenUrl::new_tab(url)),
            Some(WidgetAction::Compose(text)) => {
                if !self.composer.input.is_empty() && !self.composer.input.ends_with('\n') {
                    self.composer.input.push('\n');
                }
                self.composer.input.push_str(&text);
                self.sync_active_draft_text();
                self.composer.want_focus = true;
                self.composer.cursor_end = true;
            }
            Some(WidgetAction::Error(error)) => self.toast(&error, true),
            None => {}
        }
    }

    fn widget_section(&mut self, ui: &mut egui::Ui, widget: &Value) -> Option<WidgetAction> {
        let id = widget.get_str("id").unwrap_or("");
        let name = widget.get_str("name").unwrap_or(id);
        let kind = widget.get_str("kind").unwrap_or("list");
        let is_global = agent::is_global_widget(widget);
        let spec = Self::widget_spec(widget);
        let inline_content = widget
            .get_str("content")
            .filter(|text| !text.trim().is_empty());

        ui.push_id(("widget", id), |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let width = ui.available_width();
            let (header, _) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::hover());
            let menu_rect = egui::Rect::from_min_max(
                egui::pos2(header.right() - 28.0, header.top()),
                header.right_bottom(),
            );
            let title_rect = egui::Rect::from_min_max(header.min, menu_rect.left_bottom());
            let title = ui
                .interact(title_rect, ui.scope_id().with("title"), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let mut collapsed = self.rp.widgets_collapsed.contains(id);
            if title.clicked() {
                collapsed = !collapsed;
                if collapsed {
                    self.rp.widgets_collapsed.insert(id.to_string());
                } else {
                    self.rp.widgets_collapsed.remove(id);
                }
            }
            if title.hovered() || title.has_focus() {
                ui.painter().rect_filled(
                    title_rect,
                    CornerRadius::same(theme().r_chip),
                    theme().hover_side,
                );
            }
            let cy = header.center().y;
            stroke_icon(
                ui.painter(),
                egui::pos2(header.left() + 7.0, cy),
                13.0,
                if collapsed {
                    Ico::ChevRight
                } else {
                    Ico::ChevDown
                },
                theme().muted,
            );
            let font = fm(T_CAPTION);
            let shown = ellipsize(
                ui.ctx(),
                name,
                font.clone(),
                (title_rect.width() - 22.0).max(0.0),
            );
            ui.painter().text(
                egui::pos2(header.left() + 18.0, cy),
                Align2::LEFT_CENTER,
                &shown,
                font,
                theme().ink,
            );
            title.clone().on_hover_text(if shown == name {
                match (is_global, collapsed) {
                    (true, true) => "Global widget · Expand",
                    (true, false) => "Global widget · Collapse",
                    (false, true) => "Expand widget",
                    (false, false) => "Collapse widget",
                }
                .to_string()
            } else if is_global {
                format!("{name}\nGlobal widget")
            } else {
                name.to_string()
            });
            let menu_visible = ui.rect_contains_pointer(header) || title.has_focus();
            let mut action = self.widget_menu(ui, menu_rect, menu_visible, widget, &spec);
            if !collapsed {
                ui.add_space(4.0);
                action = Frame::new()
                    .inner_margin(Margin::symmetric(6, 0))
                    .show(ui, |ui| {
                        ui.set_width((width - 12.0).max(0.0));
                        if kind == "ui" {
                            self.rp.native_widgets.show(ui, &self.cfg.workdir, widget)
                        } else {
                            self.custom_widget_body(ui, id, kind, &spec, inline_content, is_global)
                        }
                    })
                    .inner
                    .or(action);
            }
            action
        })
        .inner
    }

    fn widget_menu(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        visible: bool,
        widget: &Value,
        spec: &str,
    ) -> Option<WidgetAction> {
        let id = widget.get_str("id").unwrap_or("");
        let kind = widget.get_str("kind").unwrap_or("list");
        let is_global = agent::is_global_widget(widget);
        ui_kit::popup_menu_at(
            ui,
            rect,
            "widget-actions",
            "Widget actions",
            None,
            visible,
            !self.any_modal_open,
            |ui| {
                let item = |ui: &mut egui::Ui, label, color| {
                    ui.button(RichText::new(label).font(f(T_SMALL)).color(color))
                        .clicked()
                };
                ui.set_min_width(138.0);
                let file = widget.get_str("file").filter(|file| !file.is_empty());
                if kind == "list" && item(ui, "Refresh", theme().ink) {
                    return Some(WidgetAction::Refresh(
                        id.to_string(),
                        spec.to_string(),
                        is_global,
                    ));
                }
                if kind == "ui" && widget.get_str("cmd").is_some_and(|cmd| !cmd.is_empty()) {
                    if self.rp.native_widgets.enabled(&self.cfg.workdir, widget) {
                        if item(ui, "Refresh data", theme().ink) {
                            self.rp.native_widgets
                                .refresh(ui.ctx(), &self.cfg.workdir, widget);
                        }
                        if item(ui, "Pause data", theme().ink) {
                            self.rp.native_widgets.pause(&self.cfg.workdir, widget);
                        }
                    }
                }
                if let Some(file) = file.filter(|_| kind == "text" || kind == "ui") {
                    if item(
                        ui,
                        if kind == "ui" {
                            "Open layout file"
                        } else {
                            "Open file"
                        },
                        theme().ink,
                    ) {
                        let path = if kind == "ui" {
                            match super::widget_ui::workspace_file(
                                &self.cfg.workdir,
                                is_global,
                                file,
                            ) {
                                Ok(path) => path,
                                Err(error) => return Some(WidgetAction::Error(error)),
                            }
                        } else {
                            self.resolve_widget_path(file, is_global)
                        };
                        return Some(WidgetAction::OpenFile(path, file.to_string(), None));
                    }
                }
                if kind != "filetree" && kind != "ui" && item(ui, "Copy content", theme().ink) {
                    let text = if kind == "list" {
                        self.rp.list_cache
                            .get(id)
                            .map(|(_, _, output)| output.clone())
                            .unwrap_or_default()
                    } else if let Some(file) = file {
                        let path = self.resolve_widget_path(file, is_global);
                        let mut bytes = Vec::new();
                        fs::File::open(path)
                            .and_then(|file| file.take(64 * 1024).read_to_end(&mut bytes))
                            .ok();
                        String::from_utf8_lossy(&bytes).into_owned()
                    } else {
                        spec.to_string()
                    };
                    return Some(WidgetAction::CopyText(text, "content".to_string()));
                }
                if item(ui, "Edit with agent…", theme().ink) {
                    return Some(WidgetAction::EditWithAgent(id.to_string()));
                }
                if item(ui, "Edit manually…", theme().ink) {
                    return Some(WidgetAction::Edit(widget.clone()));
                }
                if item(ui, "Remove widget", theme().red) {
                    return Some(WidgetAction::Remove(id.to_string()));
                }
                None
            },
        )
        .flatten()
    }

    fn resolve_widget_path(&self, spec: &str, is_global: bool) -> PathBuf {
        if is_global {
            if let Ok(found) = agent::resolve_widget_asset_file(&self.cfg.workdir, true, spec) {
                return found;
            }
        }
        if Path::new(spec).is_absolute() {
            PathBuf::from(spec)
        } else {
            self.cfg.workdir.join(spec)
        }
    }

    /// Spawn a background refresh for a `list` widget WITHOUT clearing prior cached output.
    fn spawn_list_widget_refresh(
        &mut self,
        ctx: &egui::Context,
        id: &str,
        spec: &str,
        is_global: bool,
    ) {
        if self.rp.list_pending.contains(id) {
            return;
        }
        self.rp.list_pending.insert(id.to_string());
        let tx = self.rp.list_tx.clone();
        let id2 = id.to_string();
        let workdir = super::widget_ui::command_workdir(&self.cfg.workdir, is_global, spec);
        let spec = spec.to_string();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let (ok, out) = run_list_command(&workdir, &spec);
            let _ = tx.send((id2, ok, out));
            ctx.request_repaint();
        });
    }

    fn remove_custom_widget(&mut self, id: String) {
        let args = Value::obj(vec![
            ("action".into(), Value::str("remove")),
            ("name".into(), Value::str(&id)),
        ]);
        let result = agent::handle_widget_tool_for_project(&args, self.cfg.workdir.to_str());
        if let Some(error) = result.strip_prefix("error: ") {
            self.toast(error, true);
            return;
        }
        self.rp.custom = agent::load_custom_widgets();
        self.rp.widgets_mtime = mtime_of(&agent::widgets_path());
        self.rp.list_cache.remove(&id);
        self.rp.list_pending.remove(&id);
        self.caches.io.clear();
        self.caches.dir.clear();
    }

    fn widget_spec(w: &Value) -> String {
        match w.get_str("kind").unwrap_or("") {
            "filetree" => w.get_str("root").unwrap_or("").to_string(),
            "text" => {
                let f = w.get_str("file").unwrap_or("").trim();
                if !f.is_empty() {
                    f.to_string()
                } else {
                    w.get_str("content").unwrap_or("").to_string()
                }
            }
            _ => w.get_str("cmd").unwrap_or("").to_string(),
        }
    }

    fn map_render_event(ev: WidgetRenderEvent) -> WidgetAction {
        match ev {
            WidgetRenderEvent::OpenFile(p, rel, ln) => WidgetAction::OpenFile(p, rel, ln),
            WidgetRenderEvent::OpenCommit(sha) => WidgetAction::OpenCommit(sha),
            WidgetRenderEvent::CopyText(text, what) => WidgetAction::CopyText(text, what),
        }
    }

    fn custom_widget_body(
        &mut self,
        ui: &mut egui::Ui,
        id: &str,
        kind: &str,
        spec: &str,
        inline_content: Option<&str>,
        is_global: bool,
    ) -> Option<WidgetAction> {
        let w = ui.available_width().max(60.0);
        if kind == "filetree" {
            let path = self.resolve_widget_path(spec, is_global);
            self.dir_rows_scoped(ui, id, &path, 0, 12);
            None
        } else if kind == "text" {
            if let Some(content) = inline_content {
                render_widget_text(ui, id, None, None, content, w).map(Self::map_render_event)
            } else {
                let path = self.resolve_widget_path(spec, is_global);
                self.widget_text_body(ui, id, &path, spec)
            }
        } else {
            self.widget_list_body(ui, id, spec, w, is_global)
        }
    }

    fn widget_text_body(
        &mut self,
        ui: &mut egui::Ui,
        id: &str,
        path: &Path,
        spec: &str,
    ) -> Option<WidgetAction> {
        let raw = self.cached(format!("text:{path:?}"), || {
            use std::io::Read;
            let Ok(f) = fs::File::open(path) else {
                return "ERR:".to_string();
            };
            let mut buf = Vec::new();
            if f.take(64 * 1024).read_to_end(&mut buf).is_err() {
                return "ERR:".to_string();
            }
            format!("OK:{}", String::from_utf8_lossy(&buf))
        });
        let w = ui.available_width().max(60.0);
        let Some(body) = raw.strip_prefix("OK:") else {
            ui.label(
                RichText::new(format!("Cannot read {spec}"))
                    .font(f(T_CAPTION))
                    .color(theme().red),
            );
            return None;
        };
        let rel = path
            .strip_prefix(&self.cfg.workdir)
            .unwrap_or(path)
            .display()
            .to_string();
        let total_lines = body.lines().count();
        let mut ev =
            render_widget_text(ui, id, Some(path), Some(&rel), body, w).map(Self::map_render_event);

        if total_lines > 60 {
            ui.add_space(6.0);
            let more_txt = format!("Open full file ({total_lines} lines)");
            let tw = measure_text_w(ui, &more_txt, fm(T_CAPTION));
            let (mr, _) =
                ui.allocate_exact_size(Vec2::new((tw + 6.0).min(w), 20.0), Sense::hover());
            let mresp = ui
                .interact(mr, ui.make_persistent_id(("rp-w-more", id)), Sense::click())
                .on_hover_text(format!("Open {rel}"))
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let hov = mresp.hovered() || mresp.has_focus();
            ui.painter().text(
                egui::pos2(mr.min.x, mr.center().y),
                Align2::LEFT_CENTER,
                &more_txt,
                fm(T_CAPTION),
                if hov {
                    theme().link_prose
                } else {
                    theme().muted
                },
            );
            if mresp.has_focus() {
                ui_kit::focus_ring(ui, mr, theme().r_chip);
            }
            if mresp.clicked() {
                ev = Some(WidgetAction::OpenFile(path.to_path_buf(), rel, None));
            }
        }
        ev
    }

    fn widget_list_body(
        &mut self,
        ui: &mut egui::Ui,
        id: &str,
        spec: &str,
        w: f32,
        is_global: bool,
    ) -> Option<WidgetAction> {
        let stale = match self.rp.list_cache.get(id) {
            Some((t, _, _)) => t.elapsed() >= Duration::from_secs(15),
            None => true,
        };
        if stale {
            self.spawn_list_widget_refresh(ui.ctx(), id, spec, is_global);
        }
        let Some((ok, text)) = self.rp.list_cache.get(id).map(|(_, ok, o)| (*ok, o.clone())) else {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                let (dr, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                ui.painter().circle_filled(dr.center(), 3.0, theme().link);
                ui.label(
                    RichText::new("Running…")
                        .font(f(T_CAPTION))
                        .color(theme().muted),
                );
            });
            return None;
        };
        let wd = self.cfg.workdir.clone();
        render_widget_list(ui, id, &wd, ok, &text, w).map(Self::map_render_event)
    }
}
