// Widget agent request parsing, display formatting, Design Sheet prompt assembly, and command dispatch.
use crate::gui::app::{FolkApp, RpTab};
use folk::agent;
use folk::json::Value;

const REQUEST_PREFIX: &str = "Folk widget request\n";
const DESIGN_SHEET_OPEN: &str = "\n\n<widget_design_sheet>\n";
const DESIGN_SHEET_CLOSE: &str = "\n</widget_design_sheet>";
const TARGET_MARKER: &str = "\n\nTarget widget ID: ";
const ACTION_MARKER: &str = "\n\nAction: ";
const USAGE: &str =
    "Use /widget to pick a widget, /widget new <request>, or /widget edit <widget-id> <request>.";

#[derive(Clone, Debug)]
pub(crate) struct WidgetAgentRequest {
    pub(crate) target: Option<String>,
    pub(crate) instructions: String,
    pub(crate) error: Option<String>,
}

pub(crate) fn is_widget_agent_request(task: &str) -> bool {
    task.starts_with(REQUEST_PREFIX)
}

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
pub(crate) enum WidgetCommand<'a> {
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

pub(crate) fn parse_widget_command(args: &str) -> Result<WidgetCommand<'_>, &'static str> {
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

pub(crate) fn widget_agent_prompt_for(
    target: Option<&str>,
    is_global: bool,
    instructions: &str,
) -> String {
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
            error: None,
        });
        self.any_modal_open = true;
        self.wake.notify();
    }

    pub(crate) fn close_widget_agent_request(&mut self) {
        self.dialogs.widget_agent_request = None;
        self.composer.want_focus = true;
    }

    pub(crate) fn widget_agent_choices(&self) -> Vec<Value> {
        let project = Self::canonical_project_key(&self.cfg.workdir);
        agent::widgets_for_project(&self.rp.custom, &project)
    }

    pub(crate) fn resolve_widget_target(&self, name: &str) -> Result<String, String> {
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

    pub(crate) fn send_widget_agent_request(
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
        self.rp.open = true;
        self.follow = true;
        self.scroll_to_bottom_now = true;
        self.run_task(task);
        Ok(())
    }

    pub(crate) fn submit_widget_agent_request(&mut self) -> bool {
        let Some(mut req) = self.dialogs.widget_agent_request.take() else {
            return false;
        };
        let target = req.target.clone();
        let instructions = req.instructions.clone();
        match self.send_widget_agent_request(target.as_deref(), &instructions) {
            Ok(()) => {
                self.close_widget_agent_request();
                true
            }
            Err(err) => {
                req.error = Some(err);
                self.dialogs.widget_agent_request = Some(req);
                false
            }
        }
    }
}

#[cfg(test)]
#[path = "widget_agent_tests.rs"]
mod tests;
