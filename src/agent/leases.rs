use super::{folk_home_dir, is_local_url, Config};
use crate::http::{Client, CANCELLED_ERR};
use std::collections::HashMap;
use std::fs::{self, File};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread::ThreadId;
use std::time::Duration;

static FOREGROUND_WAITING: AtomicUsize = AtomicUsize::new(0);

struct HeldSessionLock {
    owner: ThreadId,
    depth: usize,
    _file: File,
}

fn held_session_locks() -> &'static Mutex<HashMap<PathBuf, HeldSessionLock>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, HeldSessionLock>>> = OnceLock::new();
    LOCKS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub struct SessionWriterGuard {
    key: PathBuf,
}

impl Drop for SessionWriterGuard {
    fn drop(&mut self) {
        if let Ok(mut map) = held_session_locks().lock() {
            if let Some(entry) = map.get_mut(&self.key) {
                entry.depth = entry.depth.saturating_sub(1);
                if entry.depth == 0 {
                    map.remove(&self.key);
                }
            }
        }
    }
}

/// Acquire an exclusive per-session writer lock (cross-process via `flock` +
/// re-entrant on the owning thread so loop wrappers and `run_agent` compose cleanly).
pub fn session_writer(cfg: &Config) -> Result<Option<SessionWriterGuard>, String> {
    let Some(dir) = cfg.session_dir.as_deref() else {
        return Ok(None);
    };
    fs::create_dir_all(dir).map_err(|e| format!("Cannot prepare session for a safe run: {e}"))?;
    let key = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let me = std::thread::current().id();
    let mut map = held_session_locks()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(entry) = map.get_mut(&key) {
        if entry.owner == me {
            entry.depth += 1;
            return Ok(Some(SessionWriterGuard { key }));
        }
        return Err("This session already has an active run.".into());
    }
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(key.join(".run.lock"))
        .map_err(|e| format!("Cannot lock session for a safe run: {e}"))?;
    let transcript = key.join("transcript.json");
    if transcript.exists() && !transcript.is_file() {
        return Err(format!(
            "Cannot safely write session transcript {}",
            transcript.display()
        ));
    }
    let probe = key.join(format!(
        ".write-check.{}.{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let probe_file = File::options()
        .write(true)
        .create_new(true)
        .open(&probe)
        .map_err(|e| format!("Cannot write session transcript safely: {e}"))?;
    drop(probe_file);
    fs::remove_file(probe).map_err(|e| format!("Cannot verify session write access: {e}"))?;
    file.try_lock().map_err(|e| match e {
        fs::TryLockError::WouldBlock => "This session already has an active run.".into(),
        fs::TryLockError::Error(err) => format!("Cannot lock session: {err}"),
    })?;
    map.insert(
        key.clone(),
        HeldSessionLock {
            owner: me,
            depth: 1,
            _file: file,
        },
    );
    drop(map);
    let guard = SessionWriterGuard { key };
    if transcript.metadata().is_ok_and(|m| m.len() > 0)
        && !super::transcript::transcript_file_is_valid(&transcript)
        && !super::transcript::transcript_file_is_valid(&transcript.with_extension("json.bak"))
    {
        return Err(format!(
            "Cannot recover {} safely. The damaged session was left unchanged.",
            transcript.display()
        ));
    }
    Ok(Some(guard))
}

static SEQ: AtomicUsize = AtomicUsize::new(1);

fn sticky_slot_map() -> &'static Mutex<HashMap<(u16, String), i32>> {
    static SLOTS: OnceLock<Mutex<HashMap<(u16, String), i32>>> = OnceLock::new();
    SLOTS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn session_affinity_key(cfg: &Config, port: u16) -> (u16, String) {
    let key = cfg
        .session_dir
        .as_ref()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| format!("pid:{}:d:{}", std::process::id(), cfg.depth));
    (port, key)
}

// Hold the lock only during inference. The kernel frees it even after a crash.
// Remembers the acquired slot per session to avoid KV-cache ping-pong between
// concurrent parents, and gives foreground (depth == 0) turns priority.
pub(super) fn inference_slot(
    cfg: &Config,
    client: &Client,
    cancel: Option<&AtomicBool>,
) -> Result<Option<(File, i32)>, String> {
    if !is_local_url(&cfg.base_url) || !(1..=1024).contains(&cfg.server_slots) {
        return Ok(None);
    }
    let dir = folk_home_dir().join("slots").join(client.port.to_string());
    fs::create_dir_all(&dir).map_err(|e| format!("Cannot create slot directory: {e}"))?;
    let slots = cfg.server_slots as i32;
    let affinity_key = session_affinity_key(cfg, client.port);
    let sticky = sticky_slot_map()
        .lock()
        .ok()
        .and_then(|m| m.get(&affinity_key).copied());
    let first = sticky
        .unwrap_or_else(|| cfg.slot_id.max(0))
        .rem_euclid(slots);

    struct FgWaitGuard(bool);
    impl Drop for FgWaitGuard {
        fn drop(&mut self) {
            if self.0 {
                FOREGROUND_WAITING.fetch_sub(1, Ordering::Release);
            }
        }
    }
    let is_fg = cfg.depth == 0;
    if is_fg {
        FOREGROUND_WAITING.fetch_add(1, Ordering::AcqRel);
    }
    let _fg_guard = FgWaitGuard(is_fg);

    loop {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Err(CANCELLED_ERR.into());
        }
        // Background subagents briefly yield when a foreground parent is waiting
        // on a 1-slot server or tight capacity so interactive turns stay snappy.
        if !is_fg && FOREGROUND_WAITING.load(Ordering::Acquire) > 0 && slots <= 2 {
            std::thread::sleep(Duration::from_millis(25));
            continue;
        }
        for offset in 0..slots {
            let slot = (first + offset) % slots;
            if cfg.depth > 0 && slots > 1 && slot == 0 {
                continue;
            }
            let file = File::options()
                .create(true)
                .truncate(false)
                .write(true)
                .open(dir.join(slot.to_string()))
                .map_err(|e| format!("Cannot open slot lease: {e}"))?;
            match file.try_lock() {
                Ok(()) => {
                    if let Ok(mut m) = sticky_slot_map().lock() {
                        if m.len() > 128 {
                            m.clear();
                        }
                        m.insert(affinity_key, slot);
                    }
                    return Ok(Some((file, slot)));
                }
                Err(fs::TryLockError::WouldBlock) => continue,
                Err(fs::TryLockError::Error(e)) => return Err(format!("Cannot reserve slot: {e}")),
            }
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_history_without_a_good_backup_stops_before_edits() {
        let dir = super::super::new_session_dir(None);
        fs::create_dir_all(&dir).unwrap();
        let cfg = Config {
            session_dir: Some(dir.clone()),
            ..Config::default()
        };
        let primary = dir.join("transcript.json");
        let backup = dir.join("transcript.json.bak");
        fs::write(&primary, "{bad").unwrap();
        assert!(session_writer(&cfg).is_err());
        assert_eq!(fs::read_to_string(&primary).unwrap(), "{bad");
        fs::write(&backup, r#"{"role":"user","content":"recover"}"#).unwrap();
        assert!(session_writer(&cfg).is_ok());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn sessions_and_inference_have_independent_lifetimes() {
        let dir = super::super::new_session_dir(None);
        let cfg = Config {
            session_dir: Some(dir.clone()),
            server_slots: 2,
            base_url: "http://127.0.0.1:44091/v1".into(),
            ..Config::default()
        };
        let client = crate::http::parse_base_url(&cfg.base_url).unwrap();
        let guard = session_writer(&cfg).unwrap();
        // Same-thread re-entry succeeds; another thread is blocked.
        let nested = session_writer(&cfg).unwrap();
        let cfg_other = cfg.clone();
        let other = std::thread::spawn(move || session_writer(&cfg_other).is_err())
            .join()
            .unwrap();
        assert!(other);
        drop(nested);

        let first = inference_slot(&cfg, &client, None).unwrap().unwrap();
        let mut cfg_b = cfg.clone();
        cfg_b.session_dir = Some(dir.join("other-session"));
        let second = inference_slot(&cfg_b, &client, None).unwrap().unwrap();
        assert_ne!(first.1, second.1);
        assert_eq!(
            inference_slot(&cfg, &client, Some(&AtomicBool::new(true))).unwrap_err(),
            CANCELLED_ERR
        );
        // Sticky affinity: after dropping `second`, `cfg_b` re-acquires slot 1 even if slot 0 is free.
        let b_slot = second.1;
        drop(first);
        drop(second);
        let b_again = inference_slot(&cfg_b, &client, None).unwrap().unwrap();
        assert_eq!(b_again.1, b_slot);
        drop(b_again);
        drop(guard);
        assert!(session_writer(&cfg).is_ok());
        let _ = fs::remove_dir_all(dir);
        let _ = fs::remove_dir_all(folk_home_dir().join("slots").join("44091"));
    }
}
