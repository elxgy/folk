// Persistence for GUI settings, presets, drafts, session metadata, turn summaries, and search cache.
#![allow(dead_code)]
pub(crate) mod projects;
pub(crate) mod sessions;
pub(crate) mod settings_io;
#[cfg(test)]
mod tests;

pub(crate) use projects::*;
pub(crate) use sessions::*;
pub(crate) use settings_io::*;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

#[cfg(test)]
pub(crate) static TEST_SETTINGS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(crate) fn folk_dir() -> PathBuf {
    #[cfg(test)]
    {
        std::env::temp_dir().join(format!("folk-gui-test-home-{}", std::process::id()))
    }
    #[cfg(not(test))]
    {
        folk::agent::folk_home_dir()
    }
}

pub(crate) fn settings_file() -> PathBuf {
    folk_dir().join("settings.json")
}

pub(crate) fn pi_models_file() -> PathBuf {
    let home = env::var("HOME").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home).join(".pi").join("agent").join("models.json")
}

/// Optional one-click import from `~/.pi/agent/models.json`.
pub(crate) fn atomic_write(path: &Path, data: &[u8], restricted_perms: bool) -> Result<(), String> {
    use std::io::Write;

    let dir = path
        .parent()
        .ok_or_else(|| format!("no parent dir for {}", path.display()))?;
    fs::create_dir_all(dir).map_err(|e| format!("{}: {}", dir.display(), e))?;
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("file");
    let nonce = TEMP_FILE_NONCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let started = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let tmp = dir.join(format!(
        ".{name}.tmp.{}.{}.{}",
        std::process::id(),
        started,
        nonce
    ));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if restricted_perms {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    #[cfg(not(unix))]
    let _ = restricted_perms;
    let mut file = options
        .open(&tmp)
        .map_err(|err| format!("{}: {}", tmp.display(), err))?;
    if let Err(err) = file.write_all(data) {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(format!("{}: {}", tmp.display(), err));
    }
    drop(file);
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("{}: {}", path.display(), e)
    })
}

static TEMP_FILE_NONCE: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

pub(crate) fn drafts_file() -> PathBuf {
    folk_dir().join("drafts.json")
}

