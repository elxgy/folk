use crate::gui::theme::*;
use crate::gui::ui_kit::{button, choice_menu, modal_dialog, modal_header, text_input_frame};
use crate::gui::{FolkApp, RpTab};
use eframe::egui::{self, Frame, RichText, Vec2};
use folk::agent;
use folk::json::Value;

const REQUEST_PREFIX: &str = "Folk widget request\n";
const DESIGN_SHEET_OPEN: &str = "\n\n<widget_design_sheet>\n";
const DESIGN_SHEET_CLOSE: &str = "\n</widget_design_sheet>";
const TARGET_MARKER: &str = "\n\nTarget widget ID: ";
const ACTION_MARKER: &str = "\n\nAction: ";
const USAGE: &str =
    "Use /widget to pick a widget, /widget new <request>, or /widget edit <widget-id> <request>.";

pub(crate) struct WidgetAgentRequest {
    target: Option<String>,
    instructions: String,
    focus: bool,
    error: Option<String>,
}

pub(crate) fn is_widget_agent_request(task: &str) -> bool {
    task.starts_with(REQUEST_PREFIX)
}

/// Format a widget agent prompt cleanly for the visible chat bubble and thread title,
/// hiding the injected Widget Design Sheet and tool boilerplate.
pub(crate) fn format_widget_request_display(raw: &str) -> Option<String> {
    let rest = raw.strip_prefix(REQUEST_PREFIX)?;
    let body = rest.trim_start_matches('\n');
    let mut target: Option<String> = None;
    let cut_at = [TARGET_MARKER, ACTION_MARKER, DESIGN_SHEET_OPEN]
        .iter()
        .filter_map(|m| body.find(m))
        .min()
        .unwrap_or(body.len());
    let instructions = body[..cut_at].trim();
    if let Some(ti) = body.find(TARGET_MARKER) {
        let after = &body[ti + TARGET_MARKER.len()..];
        let line = after.lines().next().unwrap_or("").trim();
        let unquoted = line.trim_matches('"');
        if !unquoted.is_empty() {
            target = Some(unquoted.to_string());
        }
    }
    if instructions.is_empty() {
        return Some("Widget request".to_string());
    }
    Some(match target {
        Some(id) => format!("Edit widget \"{id}\": {instructions}"),
        None => format!("Build widget: {instructions}"),
    })
}

#[derive(Debug, PartialEq, Eq)]
enum WidgetCommand<'a> {
    Open,
    New(&'a str),
    Edit {
        target: &'a str,
        instructions: &'a str,
    },
}

fn split_word(text: &str) -> (&str, &str) {
    let (word, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    (word, rest.trim())
}

fn parse_widget_command(args: &str) -> Result<WidgetCommand<'_>, &'static str> {
    let (action, rest) = split_word(args.trim());
    match action {
        "" => Ok(WidgetCommand::Open),
        "new" => Ok(WidgetCommand::New(rest)),
        "edit" if !rest.is_empty() => {
            let (target, instructions) = if let Some(quoted) = rest.strip_prefix('"') {
                let Some((name, tail)) = quoted.split_once('"') else {
                    return Err("Close the quote around the widget name.");
                };
                if !tail.is_empty() && !tail.starts_with(char::is_whitespace) {
                    return Err("Put a space after the quoted widget name.");
                }
                (name, tail.trim())
            } else {
                split_word(rest)
            };
            Ok(WidgetCommand::Edit {
                target,
                instructions,
            })
        }
        _ => Err(USAGE),
    }
}

#[cfg(test)]
fn widget_agent_prompt(target: Option<&str>, instructions: &str) -> String {
    widget_agent_prompt_for(target, false, instructions)
}

fn widget_agent_prompt_for(target: Option<&str>, is_global: bool, instructions: &str) -> String {
    let action = if let Some(id) = target {
        let id_json = Value::str(id).to_json();
        let storage_hint = if is_global {
            " This widget is global (scope \"global\"): store or edit any file-backed layout JSON, SVG, or provider scripts under ~/.folk/widgets/ (referenced as \".folk/widgets/<name>.json\") so it works across all projects."
        } else {
            " If a file-backed layout or provider script needs changes, edit its file (under .folk/widgets/ in the active workspace for project widgets, or under ~/.folk/widgets/ for global widgets) and test the provider command with bash."
        };
        format!(
            "Target widget ID: {id_json}\n\nAction: Edit the existing widget with ID {id_json} in this workspace. First call widget with action \"inspect\" and name {id_json} to read its saved definition. Then call widget with action \"update\" and name {id_json} to apply your changes.{storage_hint} Preserve widget identity, scope, and unrelated settings unless asked."
        )
    } else {
        "Action: Build a new native \"ui\" widget. First call widget with action \"list\" to choose an unused name. For project widgets (default scope \"project\"), place non-trivial layout/SVG/provider files under .folk/widgets/ in the active workspace. For global widgets (scope \"global\", when requested), place those files under ~/.folk/widgets/ and reference them as \".folk/widgets/<name>.json\" (and use \"$FOLK_WIDGETS_DIR/<name>.py\" or \".folk/widgets/<name>.py\" in cmd) so the widget works in every project. Test any provider command with bash to verify it prints valid JSON. Install it via widget with action \"create\", kind \"ui\", and replace_existing false.".to_string()
    };
    format!(
        "{REQUEST_PREFIX}{instructions}\n\n{action}\nFollow the Widget Design Sheet below carefully (T3 Code × Folk aesthetic: no redundant title headers, crisp gauges/charts/kv/svg, automatic thresholds, verified JSON provider). Apply the changes in Folk and summarize what you built or changed.{DESIGN_SHEET_OPEN}{}{DESIGN_SHEET_CLOSE}",
        agent::widget_design_sheet()
    )
}

impl FolkApp {
    pub(crate) fn open_widget_agent_request(&mut self, target: Option<String>) {
        self.close_all_popups();
        self.dialogs.widget_agent_request = Some(WidgetAgentRequest {
            target,
            instructions: String::new(),
            focus: true,
            error: None,
        });
        self.any_modal_open = true;
        if let Some(ctx) = &self.egui_ctx {
            ctx.request_repaint();
        }
    }

    pub(crate) fn close_widget_agent_request(&mut self) {
        self.dialogs.widget_agent_request = None;
        self.composer.want_focus = true;
    }

    fn widget_agent_choices(&self) -> Vec<Value> {
        let project = Self::canonical_project_key(&self.cfg.workdir);
        agent::widgets_for_project(&self.rp.custom, &project)
    }

    fn resolve_widget_target(&self, name: &str) -> Result<String, String> {
        let id = agent::widget_slug(name);
        if !id.is_empty()
            && self
                .widget_agent_choices()
                .iter()
                .any(|widget| widget.get_str("id") == Some(id.as_str()))
        {
            Ok(id)
        } else {
            Err(format!(
                "No widget named \"{name}\" in this workspace. Use /widget to choose one."
            ))
        }
    }

    pub(crate) fn run_widget_command(&mut self, args: &str) {
        let result = match parse_widget_command(args) {
            Ok(WidgetCommand::Open | WidgetCommand::New("")) => {
                self.open_widget_agent_request(None);
                Ok(())
            }
            Ok(WidgetCommand::New(instructions)) => {
                self.send_widget_agent_request(None, instructions)
            }
            Ok(WidgetCommand::Edit {
                target,
                instructions,
            }) => self.resolve_widget_target(target).and_then(|id| {
                if instructions.is_empty() {
                    self.open_widget_agent_request(Some(id));
                    Ok(())
                } else {
                    self.send_widget_agent_request(Some(&id), instructions)
                }
            }),
            Err(error) => Err(error.to_string()),
        };
        if let Err(error) = result {
            self.toast(&error, true);
        }
    }

    fn send_widget_agent_request(
        &mut self,
        target: Option<&str>,
        instructions: &str,
    ) -> Result<(), String> {
        let instructions = instructions.trim();
        if instructions.is_empty() {
            return Err("Describe the widget you want or the change to make.".to_string());
        }
        let target = target
            .map(|id| self.resolve_widget_target(id))
            .transpose()?;
        let is_global = target.as_deref().is_some_and(|id| {
            self.widget_agent_choices()
                .iter()
                .find(|w| w.get_str("id") == Some(id))
                .is_some_and(agent::is_global_widget)
        });
        let task = widget_agent_prompt_for(target.as_deref(), is_global, instructions);
        if self.cfg.session_dir.is_none() {
            self.materialize_active_draft(Some(instructions))?;
        }
        if self.active_is_running() {
            self.toast("Widget request queued", false);
        }
        self.open_file = None;
        self.set_rp_tab(RpTab::Overview);
        if let Some(ctx) = &self.egui_ctx {
            self.show_workspace_panel(ctx.viewport_rect().width());
        }
        self.follow = true;
        self.scroll_to_bottom_now = true;
        self.run_task(task);
        Ok(())
    }

    pub(crate) fn widget_agent_window(&mut self, ctx: &egui::Context) {
        let Some(mut request) = self.dialogs.widget_agent_request.take() else {
            return;
        };
        let widgets = self.widget_agent_choices();
        let mut choices = vec![("New widget", None)];
        choices.extend(widgets.iter().filter_map(|widget| {
            let id = widget.get_str("id").filter(|id| !id.is_empty())?;
            Some((widget.get_str("name").unwrap_or(id), Some(id)))
        }));
        let width = (ctx.viewport_rect().width() - 32.0).clamp(240.0, 480.0);
        let mut close = false;
        let mut send = false;
        modal_dialog(ctx, "widget-agent", width, 20, false, |ui, inner_w| {
            close = modal_header(ui, "Ask agent", "widget-agent-close");
            ui.add_space(10.0);
            let selected = request.target.as_deref();
            let fallback = selected.unwrap_or("New widget");
            if let Some((_, id)) = choice_menu(
                ui,
                "widget-agent-target",
                fallback,
                Some(selected),
                &choices,
            ) {
                request.target = id.map(str::to_string);
                request.error = None;
            }
            ui.add_space(9.0);
            let field = ui.make_persistent_id("widget-agent-instructions");
            let focused = ui.memory(|memory| memory.has_focus(field));
            let shortcut = focused
                && !request.instructions.trim().is_empty()
                && ui.input_mut(|input| {
                    input.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter)
                });
            let max_height = (ctx.viewport_rect().height() * 0.3).clamp(64.0, 168.0);
            let need_scroll = request.instructions.lines().count() > 5 || request.instructions.len() > 240;
            text_input_frame(focused, false, true).show(ui, |ui| {
                let mut add_input = |ui: &mut egui::Ui| {
                    let response = ui.add(
                        egui::TextEdit::multiline(&mut request.instructions)
                            .id(field)
                            .font(f(T_SMALL))
                            .frame(Frame::NONE)
                            .hint_text(if request.target.is_some() {
                                "What should change?"
                            } else {
                                "What should the widget show or do?"
                            })
                            .desired_rows(4)
                            .desired_width(ui.available_width()),
                    );
                    if request.focus {
                        response.request_focus();
                        request.focus = false;
                    }
                    if response.changed() {
                        request.error = None;
                    }
                };
                if need_scroll {
                    egui::ScrollArea::vertical()
                        .id_salt("widget-agent-input")
                        .max_height(max_height)
                        .auto_shrink([false, true])
                        .scroll_bar_visibility(
                            egui::containers::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                        )
                        .show(ui, |ui| add_input(ui));
                } else {
                    add_input(ui);
                }
            });
            if let Some(error) = &request.error {
                ui.add_space(6.0);
                ui.add(
                    egui::Label::new(RichText::new(error).font(f(T_SMALL)).color(theme().red))
                        .wrap(),
                );
            }
            ui.add_space(10.0);
            let enabled = !request.instructions.trim().is_empty();
            ui.allocate_ui_with_layout(
                Vec2::new(inner_w, 32.0),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    send = ui
                        .add_enabled_ui(enabled, |ui| {
                            button(
                                ui,
                                "widget-agent-send",
                                if self.active_is_running() {
                                    "Queue request"
                                } else {
                                    "Send to agent"
                                },
                                None,
                                true,
                            )
                        })
                        .inner;
                    close |= button(ui, "widget-agent-cancel", "Cancel", None, false);
                },
            );
            send |= shortcut;
        });
        if close {
            self.close_widget_agent_request();
            return;
        }
        if send {
            match self.send_widget_agent_request(request.target.as_deref(), &request.instructions) {
                Ok(()) => {
                    self.close_widget_agent_request();
                    return;
                }
                Err(error) => request.error = Some(error),
            }
        }
        self.dialogs.widget_agent_request = Some(request);
    }
}

#[cfg(test)]
#[path = "widget_agent_tests.rs"]
mod tests;
