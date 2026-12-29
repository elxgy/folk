// Goal state loading and worktree apply helpers (GPUI Overview card added in Step 5).
use crate::gui::app::{mtime_of, FolkApp};
use folk::agent::{self, GoalState, GoalStatus, GOAL_WORKTREE_NAME};
use std::path::PathBuf;

impl FolkApp {
    pub(crate) fn current_session_goal(&mut self) -> Option<GoalState> {
        let sd = self.cfg.session_dir.clone()?;
        let mt = mtime_of(&agent::goal_state_path(&sd));
        if let Some((cached_sd, cached_mt, cached_goal)) = &self.rp.goal_cache {
            if cached_sd == &sd && *cached_mt == mt {
                return cached_goal.clone();
            }
        }
        let loaded = agent::load_goal_state(&sd);
        self.rp.goal_cache = Some((sd, mt, loaded.clone()));
        loaded
    }

    pub(crate) fn apply_active_goal_worktree(&mut self) {
        let Some(sd) = self.cfg.session_dir.clone() else {
            self.toast("No active session", true);
            return;
        };
        let wt_path = agent::load_goal_state(&sd)
            .and_then(|g| g.worktree_path.map(PathBuf::from))
            .filter(|p| p.is_dir())
            .unwrap_or_else(|| sd.join(GOAL_WORKTREE_NAME));
        match agent::apply_goal_worktree(&self.cfg.workdir, &sd, &wt_path) {
            Ok(msg) => {
                if let Some(mut g) = agent::load_goal_state(&sd) {
                    g.status = GoalStatus::Applied;
                    g.phase = "applied".to_string();
                    g.worktree_path = None;
                    let _ = agent::save_goal_state(&sd, &g);
                }
                self.rp.goal_cache = None;
                self.git.session_artifacts_cache = None;
                self.request_git_refresh(true);
                self.toast(&msg, false);
            }
            Err(err) => self.toast(&err, true),
        }
    }
}
