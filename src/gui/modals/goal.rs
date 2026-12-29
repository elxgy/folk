// Compact `/goal` launcher state & dispatch helpers (GPUI view rendered in modals).
use crate::gui::app::FolkApp;
use folk::agent::GoalRunMode;

pub(crate) struct GoalModalRequest {
    pub(crate) objective: String,
    pub(crate) check_cmd: String,
    pub(crate) use_oracle: bool,
    pub(crate) error: Option<String>,
}

impl FolkApp {
    pub(crate) fn open_goal_modal(&mut self, initial_objective: Option<String>) {
        self.close_all_popups();
        let default_check = self.cfg.loop_cfg.verify_cmd.clone();
        self.dialogs.goal_modal = Some(GoalModalRequest {
            objective: initial_objective.unwrap_or_default(),
            check_cmd: default_check,
            use_oracle: self.cfg.oracle.is_enabled(),
            error: None,
        });
        self.any_modal_open = true;
        self.wake.notify();
    }

    pub(crate) fn close_goal_modal(&mut self) {
        self.dialogs.goal_modal = None;
        self.composer.want_focus = true;
    }

    pub(crate) fn submit_goal_modal(&mut self) -> bool {
        let Some(mut req) = self.dialogs.goal_modal.take() else {
            return false;
        };
        let objective = req.objective.trim().to_string();
        let check_cmd = req.check_cmd.trim().to_string();
        let use_oracle = req.use_oracle && self.cfg.oracle.is_enabled();
        if objective.is_empty() {
            req.error = Some("Enter a goal objective first.".to_string());
            self.dialogs.goal_modal = Some(req);
            return false;
        }
        self.close_goal_modal();
        self.start_goal_run(GoalRunMode::Start {
            objective,
            check_cmd,
            use_oracle,
        });
        true
    }
}
