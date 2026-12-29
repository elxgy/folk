use crate::gui::right_panel::{run_list_command, widget_ui};
use crate::gui::theme::*;
use crate::gui::ui_kit::{button, choice_menu, modal_dialog, modal_header, text_input_frame};
use crate::gui::{mtime_of, FolkApp, RpTab};
use eframe::egui::{self, Align2, Frame, Margin, RichText, Vec2};
use folk::agent;
use folk::json::{self, Value};
use std::thread;

const START_LAYOUT: &str = r#"{
  "version": 1,
  "type": "column",
  "children": [
    { "type": "text", "text": "Hello, workspace", "size": "title" }
  ]
}"#;

pub(in crate::gui) const SYSTEM_LAYOUT: &str = r#"{
  "version": 1,
  "type": "column",
  "gap": 8,
  "children": [
    {
      "type": "progress",
      "label": "Memory",
      "value": "{{memory}}",
      "value_text": "{{memory}}%",
      "warn_at": 75,
      "danger_at": 90
    },
    { "type": "kv", "label": "Load average", "value": "{{load}}" }
  ]
}"#;

pub(in crate::gui) const GPU_VRAM_LAYOUT: &str = r#"{
  "version": 1,
  "type": "column",
  "gap": 8,
  "children": [
    {
      "type": "row",
      "gap": 12,
      "align": "center",
      "weights": [1.0, 1.35],
      "children": [
        {
          "type": "gauge",
          "value": "{{used_gb}}",
          "max": "{{total_gb}}",
          "style": "arc",
          "size": 112,
          "thickness": 8,
          "label": "VRAM",
          "value_text": "{{used_gb}} GB",
          "sublabel": "{{pct}}% of {{total_gb}}",
          "warn_at": 75,
          "danger_at": 90,
          "ticks": true
        },
        {
          "type": "column",
          "gap": 5,
          "children": [
            { "type": "badge", "text": "{{name}}", "tone": "neutral" },
            { "type": "kv", "label": "GPU load", "value": "{{util}}%" },
            { "type": "kv", "label": "Temp", "value": "{{temp}}°C", "dot": "{{temp_tone}}" },
            { "type": "kv", "label": "Power", "value": "{{power}} W" }
          ]
        }
      ]
    }
  ]
}"#;

pub(in crate::gui) const GPU_VRAM_COMMAND: &str = r#"python3 -c 'import json,glob,shutil,subprocess
def nvidia():
 r=subprocess.run(["nvidia-smi","--query-gpu=name,memory.used,memory.total,utilization.gpu,temperature.gpu,power.draw","--format=csv,noheader,nounits"],capture_output=True,text=True,timeout=3)
 if r.returncode!=0 or not r.stdout.strip(): return None
 p=[x.strip() for x in r.stdout.splitlines()[0].split(",")]
 u,t=float(p[1])/1024,float(p[2])/1024
 return {"name":p[0].replace("NVIDIA GeForce ",""),"used_gb":round(u,1),"total_gb":round(t,1),"pct":round(u*100/max(t,0.1)),"util":int(float(p[3])),"temp":int(float(p[4])),"power":round(float(p[5]))}
def amd():
 for dev in sorted(glob.glob("/sys/class/drm/card*/device")):
  try:
   u=int(open(dev+"/mem_info_vram_used").read())/1073741824; t=int(open(dev+"/mem_info_vram_total").read())/1073741824
   util=int(open(dev+"/gpu_busy_percent").read()) if glob.glob(dev+"/gpu_busy_percent") else 0
   temps=glob.glob(dev+"/hwmon/hwmon*/temp1_input"); temp=int(open(temps[0]).read())//1000 if temps else 0
   return {"name":"AMD GPU","used_gb":round(u,1),"total_gb":round(t,1),"pct":round(u*100/max(t,0.1)),"util":util,"temp":temp,"power":0}
  except Exception: pass
 return None
d=(nvidia() if shutil.which("nvidia-smi") else None) or amd() or {"name":"No GPU","used_gb":0,"total_gb":1,"pct":0,"util":0,"temp":0,"power":0}
d["temp_tone"]="danger" if d["temp"]>=85 else ("warn" if d["temp"]>=75 else "ok")
print(json.dumps(d))'"#;

pub(in crate::gui) const SYSTEM_COMMAND: &str = r#"awk 'FNR==1 && NR!=1 {load=$1} /^MemTotal:/ {total=$2} /^MemAvailable:/ {available=$2} END {if (!total || load=="") exit 1; printf "{\"memory\":%.0f,\"load\":%.2f}\n", 100*(total-available)/total, load}' /proc/meminfo /proc/loadavg"#;

impl FolkApp {
    pub(crate) fn open_new_widget_modal(&mut self) {
        self.widget_editor.open = true;
        self.widget_editor.edit_id = None;
        self.widget_editor.name.clear();
        self.widget_editor.kind = "ui".to_string();
        self.widget_editor.scope = "project".to_string();
        self.widget_editor.spec = START_LAYOUT.to_string();
        self.widget_editor.file_mode = false;
        self.widget_editor.show_source = true;
        self.widget_editor.command.clear();
        self.widget_editor.refresh_secs = 0;
        self.widget_editor.error.clear();
        self.invalidate_widget_preview();
        self.widget_editor.focus = true;
    }

    pub(crate) fn open_edit_widget_modal(&mut self, widget: &Value) {
        self.open_new_widget_modal();
        self.widget_editor.edit_id = widget.get_str("id").map(str::to_string);
        self.widget_editor.name = widget.get_str("name").unwrap_or("").to_string();
        self.widget_editor.kind = widget.get_str("kind").unwrap_or("list").to_string();
        self.widget_editor.show_source = self.widget_editor.kind != "ui";
        if widget.get_str("project").unwrap_or("").is_empty() {
            self.widget_editor.scope = "global".to_string();
        }
        let file = widget.get_str("file").filter(|file| !file.is_empty());
        let content = widget.get_str("content").unwrap_or("");
        self.widget_editor.file_mode = file.is_some();
        self.widget_editor.spec = match self.widget_editor.kind.as_str() {
            "ui" => file.map(str::to_string).unwrap_or_else(|| {
                widget
                    .get("view")
                    .map(|view| format_layout(view, 0))
                    .unwrap_or_default()
            }),
            "text" => file.unwrap_or(content).to_string(),
            "filetree" => widget.get_str("root").unwrap_or("").to_string(),
            _ => widget.get_str("cmd").unwrap_or("").to_string(),
        };
        self.widget_editor.command = widget.get_str("cmd").unwrap_or("").to_string();
        self.widget_editor.refresh_secs = widget.get_num("refresh_secs").unwrap_or(0.0) as u32;
    }

    pub(crate) fn close_widget_modal(&mut self) {
        self.widget_editor.open = false;
        self.widget_editor.edit_id = None;
        self.invalidate_widget_preview();
    }

    fn invalidate_widget_preview(&mut self) {
        self.widget_editor.test_epoch = self.widget_editor.test_epoch.wrapping_add(1);
        self.widget_editor.test_output = None;
        self.widget_editor.test_pending = false;
    }

    pub(crate) fn new_widget_window(&mut self, ctx: &egui::Context) {
        if !self.widget_editor.open {
            return;
        }
        let editing = self.widget_editor.edit_id.is_some();
        let screen = ctx.viewport_rect();
        let width = 530.0f32.min((screen.width() - 24.0).max(240.0));
        let max_height = (screen.height() - 180.0).clamp(120.0, 620.0);
        let need_scroll = self.widget_editor.show_source || max_height < 380.0;
        let mut save = false;
        let mut cancel = false;
        let mut test = false;
        modal_dialog(ctx, "new-widget", width, 20, false, |ui, inner_w| {
            cancel = modal_header(
                ui,
                if editing { "Edit widget" } else { "New widget" },
                "nw-close",
            );
            ui.add_space(8.0);
            self.widget_options(ui, editing);
            ui.add_space(8.0);
            if need_scroll {
                egui::ScrollArea::vertical()
                    .id_salt("widget-editor-fields")
                    .max_height(max_height)
                    .auto_shrink([false, true])
                    .scroll_bar_visibility(
                        egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                    )
                    .show(ui, |ui| {
                        ui.set_width((inner_w - 8.0).max(160.0));
                        ui.spacing_mut().item_spacing.y = 7.0;
                        self.widget_fields(ui, &mut test);
                    });
            } else {
                ui.vertical(|ui| {
                    ui.set_width(inner_w);
                    ui.spacing_mut().item_spacing.y = 7.0;
                    self.widget_fields(ui, &mut test);
                });
            }
            ui.add_space(8.0);
            if !self.widget_editor.error.is_empty() {
                ui.add(
                    egui::Label::new(
                        RichText::new(&self.widget_editor.error)
                            .font(f(T_SMALL))
                            .color(theme().red),
                    )
                    .wrap(),
                );
            }
            ui.allocate_ui_with_layout(
                Vec2::new(inner_w, 32.0),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    let valid = !self.widget_editor.name.trim().is_empty() && !self.widget_editor.spec.trim().is_empty();
                    save = ui
                        .add_enabled_ui(valid, |ui| {
                            button(
                                ui,
                                "nw-save",
                                if editing { "Save" } else { "Add widget" },
                                None,
                                true,
                            )
                        })
                        .inner;
                    cancel |= button(ui, "nw-cancel", "Cancel", None, false);
                },
            );
        });
        if cancel {
            self.close_widget_modal();
        } else if save {
            match self.save_widget_definition() {
                Ok(()) => {
                    self.set_rp_tab(RpTab::Overview);
                    self.show_workspace_panel(ctx.viewport_rect().width());
                    self.close_widget_modal();
                }
                Err(error) => {
                    self.widget_editor.show_source = true;
                    self.widget_editor.error = error;
                }
            }
        } else if test {
            self.test_widget_data(ctx);
        }
    }

    fn widget_options(&mut self, ui: &mut egui::Ui, editing: bool) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
            if !editing {
                let templates = [
                    ("GPU & VRAM", ("ui", GPU_VRAM_LAYOUT, GPU_VRAM_COMMAND, 3u32)),
                    ("System monitor", ("ui", SYSTEM_LAYOUT, SYSTEM_COMMAND, 5u32)),
                    (
                        "Recent commits",
                        ("list", "git log --oneline --decorate -8", "", 0u32),
                    ),
                    ("Pinned README", ("text", "README.md", "", 0u32)),
                ];
                if let Some((name, (kind, spec, cmd, refresh))) =
                    choice_menu(ui, "nw-template", "Templates", None, &templates)
                {
                    self.widget_editor.name = name.to_string();
                    self.set_widget_kind(kind, spec);
                    if kind == "ui" {
                        self.widget_editor.show_source = false;
                        self.widget_editor.command = cmd.to_string();
                        self.widget_editor.refresh_secs = refresh;
                    }
                }
            }
            let kinds = [
                ("Native UI", "ui"),
                ("Command output", "list"),
                ("File or note", "text"),
                ("Folder tree", "filetree"),
            ];
            let visible_kinds = if self.widget_editor.kind == "filetree" {
                &kinds[..]
            } else {
                &kinds[..3]
            };
            let selected_kind = visible_kinds
                .iter()
                .find(|(_, kind)| self.widget_editor.kind == *kind)
                .map(|(_, kind)| *kind);
            if let Some((_, kind)) =
                choice_menu(ui, "nw-kind", "Native UI", selected_kind, visible_kinds)
            {
                if self.widget_editor.kind != kind {
                    self.set_widget_kind(kind, if kind == "ui" { START_LAYOUT } else { "" });
                }
            }
            if let Some((_, scope)) = choice_menu(
                ui,
                "nw-scope",
                "This project",
                Some(self.widget_editor.scope.as_str()),
                &[("This project", "project"), ("All projects", "global")],
            ) {
                self.widget_editor.scope = scope.to_string();
            }
        });
    }

    fn set_widget_kind(&mut self, kind: &str, spec: &str) {
        self.widget_editor.kind = kind.to_string();
        self.widget_editor.spec = spec.to_string();
        self.widget_editor.file_mode = kind == "text";
        self.widget_editor.show_source = true;
        self.widget_editor.command.clear();
        self.widget_editor.refresh_secs = 0;
        self.widget_editor.error.clear();
        self.invalidate_widget_preview();
    }

    fn widget_fields(&mut self, ui: &mut egui::Ui, test: &mut bool) {
        let mut changed = false;
        let name = self.widget_name_field(ui);
        changed |= name.changed();

        let native = self.widget_editor.kind == "ui";
        if native {
            ui.add_space(5.0);
            self.widget_editor_preview(ui, true);
            let icon = if self.widget_editor.show_source {
                Ico::ChevDown
            } else {
                Ico::ChevRight
            };
            if button(ui, "nw-source-toggle", "Layout and data", Some(icon), false) {
                self.widget_editor.show_source = !self.widget_editor.show_source;
            }
        }
        if !native || self.widget_editor.show_source {
            if native || self.widget_editor.kind == "text" {
                let sources = if native {
                    [("Inline layout", false), ("Layout file", true)]
                } else {
                    [("Markdown note", false), ("Workspace file", true)]
                };
                if let Some((_, file_mode)) = choice_menu(
                    ui,
                    "nw-source",
                    sources[0].0,
                    Some(self.widget_editor.file_mode),
                    &sources,
                ) {
                    if self.widget_editor.file_mode != file_mode {
                        self.widget_editor.file_mode = file_mode;
                        self.widget_editor.spec = if native && !file_mode {
                            START_LAYOUT.to_string()
                        } else {
                            String::new()
                        };
                        changed = true;
                    }
                }
            }
            match self.widget_editor.kind.as_str() {
                "ui" if self.widget_editor.file_mode => {
                    let hint = if self.widget_editor.scope == "global" {
                        ".folk/widgets/monitor.json (resolved in ~/.folk/widgets/)"
                    } else {
                        ".folk/widgets/monitor.json"
                    };
                    changed |= field(ui, "Layout file", hint, &mut self.widget_editor.spec, 1).changed();
                }
                "ui" => {
                    changed |= field(ui, "Layout JSON", "", &mut self.widget_editor.spec, 7).changed();
                }
                "text" if self.widget_editor.file_mode => {
                    let hint = if self.widget_editor.scope == "global" {
                        ".folk/widgets/notes.md (or workspace file)"
                    } else {
                        "README.md"
                    };
                    changed |= field(ui, "File path", hint, &mut self.widget_editor.spec, 1).changed();
                }
                "text" => {
                    changed |= field(
                        ui,
                        "Markdown",
                        "A note to pin in the sidebar",
                        &mut self.widget_editor.spec,
                        5,
                    )
                    .changed();
                }
                "filetree" => {
                    changed |= field(ui, "Folder", "src", &mut self.widget_editor.spec, 1).changed();
                }
                _ => {
                    changed |= field(ui, "Command", "git log --oneline -8", &mut self.widget_editor.spec, 2)
                        .changed();
                }
            }
        }
        if native && self.widget_editor.show_source {
            changed |= field(
                ui,
                "Data command",
                "Optional shell command that prints a JSON object",
                &mut self.widget_editor.command,
                2,
            )
            .changed();
        }
        if changed {
            self.widget_editor.error.clear();
            self.invalidate_widget_preview();
            ui.ctx().request_repaint();
        }
        let can_test = if native {
            !self.widget_editor.command.trim().is_empty()
        } else {
            self.widget_editor.kind == "list" && !self.widget_editor.spec.trim().is_empty()
        };
        ui.horizontal_wrapped(|ui| {
            if native && !self.widget_editor.command.trim().is_empty() {
                ui.label(
                    RichText::new("Refresh")
                        .font(f(T_CAPTION))
                        .color(theme().muted),
                );
                ui.add(
                    egui::DragValue::new(&mut self.widget_editor.refresh_secs)
                        .range(0..=3600)
                        .custom_formatter(|value, _| {
                            if value == 0.0 {
                                "Manual".to_string()
                            } else {
                                format!("{value:.0} s")
                            }
                        })
                        .custom_parser(|text| {
                            text.trim().trim_end_matches('s').trim().parse::<f64>().ok()
                        }),
                )
                .on_hover_text("0 = manual refresh");
            }
            if self.widget_editor.test_pending {
                ui.label(
                    RichText::new("Running data command…")
                        .font(f(T_CAPTION))
                        .color(theme().muted),
                );
            } else if can_test
                && button(
                    ui,
                    "nw-test",
                    if native { "Test data" } else { "Test command" },
                    None,
                    false,
                )
            {
                *test = true;
            }
        });
        if !native {
            self.widget_editor_preview(ui, false);
        }
    }

    fn widget_name_field(&mut self, ui: &mut egui::Ui) -> egui::Response {
        let name = field(ui, "Name", "Widget name", &mut self.widget_editor.name, 1);
        if self.widget_editor.focus {
            name.request_focus();
            self.widget_editor.focus = false;
        }
        name
    }

    fn widget_editor_preview(&mut self, ui: &mut egui::Ui, native: bool) {
        if let Some((false, output)) = &self.widget_editor.test_output {
            ui.add(
                egui::Label::new(
                    RichText::new(truncate(output, 200))
                        .font(f(T_CAPTION))
                        .color(theme().red),
                )
                .wrap(),
            );
        }
        if !native {
            if let Some((true, output)) = &self.widget_editor.test_output {
                ui.add(
                    egui::Label::new(
                        RichText::new(truncate(output, 400))
                            .font(mono(T_MONO_MICRO))
                            .color(theme().muted),
                    )
                    .wrap(),
                );
            }
            return;
        }
        let is_global = self.widget_editor.scope == "global";
        let layout = if self.widget_editor.file_mode {
            self.rp.native_widgets
                .file_preview(ui.ctx(), &self.cfg.workdir, is_global, self.widget_editor.spec.trim())
                .cloned()
        } else {
            json::parse(&self.widget_editor.spec)
                .ok()
                .filter(|view| agent::validate_widget_view(view).is_ok())
        };
        if let Some(view) = layout {
            let data = self
                .widget_editor.test_output
                .as_ref()
                .and_then(|(ok, output)| ok.then(|| json::parse(output).ok()).flatten())
                .unwrap_or(Value::Null);
            ui.label(
                RichText::new("Preview")
                    .font(f(T_CAPTION))
                    .color(theme().muted),
            );
            let width = ui.available_width();
            Frame::new()
                .fill(theme().side)
                .corner_radius(theme().r_ctrl)
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width((width - 24.0).min(crate::gui::right_panel::RP_DEFAULT_W - 36.0));
                    widget_ui::preview(ui, &view, &data);
                });
        }
    }

    fn test_widget_data(&mut self, ctx: &egui::Context) {
        let native = self.widget_editor.kind == "ui";
        let spec = if native {
            self.widget_editor.command.trim()
        } else {
            self.widget_editor.spec.trim()
        }
        .to_string();
        let tx = self.widget_editor.test_tx.clone();
        let ctx = ctx.clone();
        let workdir = self.cfg.workdir.clone();
        let is_global = self.widget_editor.scope == "global";
        self.invalidate_widget_preview();
        self.widget_editor.test_pending = true;
        let epoch = self.widget_editor.test_epoch;
        thread::spawn(move || {
            let (ok, output) = if native {
                widget_ui::test_data_command_for_scope(&workdir, is_global, &spec)
                    .map_or_else(|err| (false, err), |value| (true, value.to_json()))
            } else {
                let run_dir = widget_ui::command_workdir(&workdir, is_global, &spec);
                run_list_command(&run_dir, &spec)
            };
            let _ = tx.send((epoch, ok, output));
            ctx.request_repaint();
        });
    }

    fn save_widget_definition(&mut self) -> Result<(), String> {
        let name = self.widget_editor.name.trim();
        let id = agent::widget_slug(name);
        if id.is_empty() {
            return Err("Name needs at least one letter or digit".to_string());
        }
        if self.rp.custom.iter().any(|widget| {
            widget.get_str("id") == Some(id.as_str())
                && self.widget_editor.edit_id.as_deref() != Some(id.as_str())
        }) {
            return Err("A widget with this name already exists".to_string());
        }
        let mut args = vec![
            (
                "action".into(),
                Value::str(if self.widget_editor.edit_id.is_some() {
                    "update"
                } else {
                    "create"
                }),
            ),
            (
                "name".into(),
                Value::str(self.widget_editor.edit_id.as_deref().unwrap_or(name)),
            ),
            ("new_name".into(), Value::str(name)),
            ("kind".into(), Value::str(&self.widget_editor.kind)),
            ("scope".into(), Value::str(&self.widget_editor.scope)),
        ];
        let spec = self.widget_editor.spec.trim();
        let is_global = self.widget_editor.scope == "global";
        match self.widget_editor.kind.as_str() {
            "ui" => {
                if self.widget_editor.file_mode {
                    let normalized = agent::normalize_widget_file_spec(spec, is_global);
                    widget_ui::workspace_layout(&self.cfg.workdir, is_global, &normalized)?;
                    args.push(("file".into(), Value::str(normalized)));
                } else {
                    args.push((
                        "view".into(),
                        json::parse(spec).map_err(|err| format!("Layout JSON: {err}"))?,
                    ));
                }
                args.push(("cmd".into(), Value::str(self.widget_editor.command.trim())));
                args.push((
                    "refresh_secs".into(),
                    Value::num(f64::from(self.widget_editor.refresh_secs)),
                ));
            }
            "text" => {
                args.push((
                    "file".into(),
                    Value::str(if self.widget_editor.file_mode { spec } else { "" }),
                ));
                args.push((
                    "content".into(),
                    Value::str(if self.widget_editor.file_mode { "" } else { spec }),
                ));
            }
            "filetree" => args.push(("root".into(), Value::str(spec))),
            _ => args.push(("cmd".into(), Value::str(spec))),
        }
        let active_project = Self::canonical_project_key(&self.cfg.workdir);
        let result =
            agent::handle_widget_tool_for_project(&Value::obj(args), Some(&active_project));
        if let Some(error) = result.strip_prefix("error: ") {
            return Err(error.to_string());
        }
        self.rp.custom = agent::load_custom_widgets();
        self.rp.widgets_mtime = mtime_of(&agent::widgets_path());
        self.rp.list_cache.clear();
        self.caches.io.clear();
        self.caches.dir.clear();
        Ok(())
    }
}

fn field(
    ui: &mut egui::Ui,
    label: &str,
    hint: &str,
    text: &mut String,
    rows: usize,
) -> egui::Response {
    ui.label(RichText::new(label).font(f(T_CAPTION)).color(theme().muted));
    let id = ui.make_persistent_id(("nw-field", label));
    let focus = ui.memory(|memory| memory.has_focus(id));
    let width = ui.available_width();
    let need_scroll = rows > 1 && (text.lines().count().max(1) > rows || text.len() > rows * 60);
    let edit = if rows == 1 {
        egui::TextEdit::singleline(text)
    } else {
        egui::TextEdit::multiline(text).desired_rows(rows)
    };
    let edit = edit
        .id(id)
        .font(if rows == 1 {
            f(T_SMALL)
        } else {
            mono(T_MONO_MICRO)
        })
        .desired_width(width)
        .hint_text(hint)
        .text_color(theme().ink)
        .align(Align2::LEFT_TOP);
    let frame = text_input_frame(focus, false, true).inner_margin(Margin::symmetric(9, 7));
    if rows == 1 {
        ui.add(edit.frame(frame))
    } else {
        let max_h = rows as f32 * 19.0;
        frame
            .show(ui, |ui| {
                if need_scroll {
                    egui::ScrollArea::vertical()
                        .id_salt(("widget-editor-input", label))
                        .max_height(max_h)
                        .auto_shrink([false, true])
                        .scroll_bar_visibility(
                            egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                        )
                        .show(ui, |ui| ui.add(edit.frame(Frame::NONE)))
                        .inner
                } else {
                    ui.add(edit.frame(Frame::NONE))
                }
            })
            .inner
    }
}

fn format_layout(value: &Value, depth: usize) -> String {
    let group = |open, close, parts: Vec<String>| {
        if parts.is_empty() {
            return format!("{open}{close}");
        }
        let pad = "  ".repeat(depth + 1);
        let closing_pad = "  ".repeat(depth);
        format!(
            "{open}\n{pad}{}\n{closing_pad}{close}",
            parts.join(&format!(",\n{pad}"))
        )
    };
    match value {
        Value::Obj(fields) => group(
            "{",
            "}",
            fields
                .iter()
                .map(|(key, value)| {
                    format!(
                        "{}: {}",
                        Value::str(key).to_json(),
                        format_layout(value, depth + 1)
                    )
                })
                .collect(),
        ),
        Value::Arr(items)
            if items
                .iter()
                .any(|item| matches!(item, Value::Arr(_) | Value::Obj(_))) =>
        {
            group(
                "[",
                "]",
                items
                    .iter()
                    .map(|value| format_layout(value, depth + 1))
                    .collect(),
            )
        }
        _ => value.to_json(),
    }
}
