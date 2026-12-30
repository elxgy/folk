// Integrated per-thread terminal drawer subsystem:
// - One lazy-started POSIX PTY session per thread (keyed by session or draft)
// - Stays alive in the background when hidden; kills cleanly on explicit close or exit
// - Bounded to `MAX_LIVE_TERMINALS` concurrent background shells to keep RAM flat
// - T3-inspired borderless bottom drawer with floating top-right toolbar & GPU canvas rendering.
pub(crate) mod keymap;
pub(crate) mod pty;
pub(crate) mod view;

pub(crate) use pty::{TerminalSession, TerminalStatus};

use crate::gui::app::RepaintWake;
use std::collections::HashMap;
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;
use std::time::Instant;

pub(crate) const DEFAULT_TERMINAL_HEIGHT: f32 = 260.0;
pub(crate) const MIN_TERMINAL_HEIGHT: f32 = 160.0;
const MAX_LIVE_TERMINALS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TerminalSelection {
    pub(crate) anchor: (u16, u16),
    pub(crate) head: (u16, u16),
}

pub(crate) struct ThreadTerminalEntry {
    pub(crate) open: bool,
    pub(crate) session: Option<TerminalSession>,
    pub(crate) last_error: Option<String>,
    pub(crate) last_used: Instant,
}

pub(crate) struct TerminalManager {
    pub(crate) height: f32,
    pub(crate) dirty: bool,
    pub(crate) want_focus: bool,
    pub(crate) selection: Option<TerminalSelection>,
    pub(crate) selecting: bool,
    entries: HashMap<String, ThreadTerminalEntry>,
}

impl TerminalManager {
    pub(crate) fn new(height: f32) -> Self {
        Self {
            height: height.clamp(MIN_TERMINAL_HEIGHT, 720.0),
            dirty: false,
            want_focus: false,
            selection: None,
            selecting: false,
            entries: HashMap::new(),
        }
    }

    pub(crate) fn clamp_height(&self, vh: f32) -> f32 {
        let max_h = (vh * 0.65).min((vh - 280.0).max(MIN_TERMINAL_HEIGHT));
        self.height.clamp(MIN_TERMINAL_HEIGHT, max_h.max(MIN_TERMINAL_HEIGHT))
    }

    pub(crate) fn is_open(&self, key: &str) -> bool {
        self.entries.get(key).map(|e| e.open).unwrap_or(false)
    }

    pub(crate) fn has_live_session(&self, key: &str) -> bool {
        self.entries
            .get(key)
            .and_then(|e| e.session.as_ref())
            .is_some_and(TerminalSession::is_running)
    }

    pub(crate) fn entry(&self, key: &str) -> Option<&ThreadTerminalEntry> {
        self.entries.get(key)
    }

    pub(crate) fn entry_mut(&mut self, key: &str) -> Option<&mut ThreadTerminalEntry> {
        self.entries.get_mut(key)
    }

    pub(crate) fn open_or_toggle(
        &mut self,
        key: &str,
        cwd: &Path,
        wake: &RepaintWake,
    ) -> Result<bool, String> {
        if self.is_open(key) {
            self.hide(key);
            return Ok(false);
        }
        self.open(key, cwd, wake)?;
        Ok(true)
    }

    pub(crate) fn open(
        &mut self,
        key: &str,
        cwd: &Path,
        wake: &RepaintWake,
    ) -> Result<(), String> {
        self.selection = None;
        self.selecting = false;
        self.evict_excess_hidden(key);

        let needs_spawn = self
            .entries
            .get(key)
            .and_then(|e| e.session.as_ref())
            .is_none();

        if needs_spawn {
            match TerminalSession::spawn(cwd, 13, 96, wake.clone()) {
                Ok(session) => {
                    self.entries.insert(
                        key.to_string(),
                        ThreadTerminalEntry {
                            open: true,
                            session: Some(session),
                            last_error: None,
                            last_used: Instant::now(),
                        },
                    );
                    self.want_focus = true;
                    Ok(())
                }
                Err(err) => {
                    self.entries.insert(
                        key.to_string(),
                        ThreadTerminalEntry {
                            open: true,
                            session: None,
                            last_error: Some(err.clone()),
                            last_used: Instant::now(),
                        },
                    );
                    Err(err)
                }
            }
        } else {
            if let Some(entry) = self.entries.get_mut(key) {
                entry.open = true;
                entry.last_used = Instant::now();
            }
            self.want_focus = true;
            Ok(())
        }
    }

    pub(crate) fn hide(&mut self, key: &str) {
        if let Some(entry) = self.entries.get_mut(key) {
            entry.open = false;
            entry.last_used = Instant::now();
        }
        self.selection = None;
        self.selecting = false;
        self.want_focus = false;
    }

    /// Kill the thread's PTY process asynchronously and close its drawer cleanly.
    pub(crate) fn close_and_kill(&mut self, key: &str) {
        if let Some(mut entry) = self.entries.remove(key) {
            if let Some(mut s) = entry.session.take() {
                s.kill_async();
            }
        }
        self.selection = None;
        self.selecting = false;
        self.want_focus = false;
    }

    /// Restart a thread's terminal (kills any old process and spawns a fresh shell in `cwd`).
    pub(crate) fn restart(
        &mut self,
        key: &str,
        cwd: &Path,
        wake: &RepaintWake,
    ) -> Result<(), String> {
        let (rows, cols) = self
            .entries
            .get(key)
            .and_then(|e| e.session.as_ref())
            .map(TerminalSession::size)
            .unwrap_or((13, 96));
        if let Some(mut old) = self.entries.remove(key) {
            if let Some(mut s) = old.session.take() {
                s.kill_async();
            }
        }
        self.selection = None;
        self.selecting = false;
        match TerminalSession::spawn(cwd, rows, cols, wake.clone()) {
            Ok(session) => {
                self.entries.insert(
                    key.to_string(),
                    ThreadTerminalEntry {
                        open: true,
                        session: Some(session),
                        last_error: None,
                        last_used: Instant::now(),
                    },
                );
                self.want_focus = true;
                Ok(())
            }
            Err(err) => {
                self.entries.insert(
                    key.to_string(),
                    ThreadTerminalEntry {
                        open: true,
                        session: None,
                        last_error: Some(err.clone()),
                        last_used: Instant::now(),
                    },
                );
                Err(err)
            }
        }
    }

    /// Migrate a live terminal when a draft thread creates its first persisted `session_dir`.
    pub(crate) fn migrate_key(&mut self, from_key: &str, to_key: &str) {
        if from_key == to_key || self.entries.contains_key(to_key) {
            return;
        }
        if let Some(entry) = self.entries.remove(from_key) {
            self.entries.insert(to_key.to_string(), entry);
        }
    }

    /// Evict the oldest hidden terminal if live sessions exceed `MAX_LIVE_TERMINALS`,
    /// preferring already-exited sessions before terminating live background shells.
    fn evict_excess_hidden(&mut self, keep_key: &str) {
        while self.entries.len() >= MAX_LIVE_TERMINALS {
            let victim = self
                .entries
                .iter()
                .filter(|(k, e)| k.as_str() != keep_key && !e.open)
                .min_by_key(|(_, e)| {
                    let is_live = e.session.as_ref().is_some_and(TerminalSession::is_running);
                    (is_live, e.last_used)
                })
                .map(|(k, _)| k.clone());
            let Some(k) = victim else {
                break;
            };
            if let Some(mut old) = self.entries.remove(&k) {
                if let Some(mut s) = old.session.take() {
                    s.kill_async();
                }
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn insert_synthetic(
        &mut self,
        key: &str,
        cwd: PathBuf,
        shell_name: &str,
        rows: u16,
        cols: u16,
        bytes: &[u8],
    ) {
        let session = TerminalSession::synthetic(cwd, shell_name, rows, cols, bytes);
        self.entries.insert(
            key.to_string(),
            ThreadTerminalEntry {
                open: true,
                session: Some(session),
                last_error: None,
                last_used: Instant::now(),
            },
        );
    }
}
