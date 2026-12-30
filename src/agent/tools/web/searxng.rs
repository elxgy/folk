//! Folk-managed local SearXNG runtime (rootless `~/.folk/searxng`, zero Docker/sudo).
//! Automatically downloads SearXNG, creates an isolated Python 3.12 venv via `uv` (or `python3`),
//! writes `settings.yml` with JSON format enabled on `127.0.0.1`, and manages start/stop/health.
use super::curl_request;
use crate::agent::folk_home_dir;
use crate::json::{self, Value};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

extern "C" {
    fn kill(pid: i32, sig: i32) -> i32;
}
const SIGTERM: i32 = 15;
const SIGKILL: i32 = 9;

pub const DEFAULT_SEARXNG_URL: &str = "http://127.0.0.1:8888";
pub const DEFAULT_SEARXNG_PORT: u16 = 8888;
mod install;
pub use install::install_searxng;
use install::install_searxng_locked;

static SEARXNG_OP_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static OWNED_PID: AtomicU32 = AtomicU32::new(0);

fn op_lock() -> &'static Mutex<()> {
    SEARXNG_OP_LOCK.get_or_init(|| Mutex::new(()))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearxngStatus {
    pub installed: bool,
    pub running: bool,
    pub managed_pid: Option<u32>,
    pub url: String,
}

pub fn searxng_dir() -> PathBuf {
    folk_home_dir().join("searxng")
}

pub fn searxng_src_dir() -> PathBuf {
    searxng_dir().join("src")
}

pub fn searxng_venv_dir() -> PathBuf {
    searxng_dir().join("venv")
}

pub fn searxng_python_bin() -> PathBuf {
    searxng_venv_dir().join("bin").join("python")
}

pub fn searxng_settings_path() -> PathBuf {
    searxng_dir().join("settings.yml")
}

pub fn searxng_pid_path() -> PathBuf {
    searxng_dir().join("searxng.pid")
}

pub fn searxng_log_path() -> PathBuf {
    searxng_dir().join("searxng.log")
}

pub fn is_local_searxng_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return true;
    }
    let rest = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))
        .unwrap_or(trimmed);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = authority
        .rsplit_once('@')
        .map(|(_, hp)| hp)
        .unwrap_or(authority);
    let host = if let Some(after) = host_port.strip_prefix('[') {
        after.split(']').next().unwrap_or("")
    } else {
        host_port
            .rsplit_once(':')
            .map(|(h, _)| h)
            .unwrap_or(host_port)
    }
    .trim()
    .to_ascii_lowercase();
    matches!(host.as_str(), "127.0.0.1" | "localhost" | "::1")
}

pub fn parse_local_port(raw: &str) -> u16 {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return DEFAULT_SEARXNG_PORT;
    }
    let rest = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))
        .unwrap_or(trimmed);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = authority
        .rsplit_once('@')
        .map(|(_, hp)| hp)
        .unwrap_or(authority);
    let port_str = if let Some(after) = host_port.strip_prefix('[') {
        after.split("]:").nth(1)
    } else {
        host_port.rsplit_once(':').map(|(_, p)| p)
    };
    port_str
        .and_then(|p| p.parse::<u16>().ok())
        .filter(|&p| p > 0)
        .unwrap_or(DEFAULT_SEARXNG_PORT)
}

pub fn normalized_searxng_url(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        DEFAULT_SEARXNG_URL.to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn searxng_installed() -> bool {
    fs::read_to_string(searxng_dir().join("installed")).is_ok_and(|v| v == install::ARCHIVE_SHA256)
        && searxng_python_bin().is_file()
        && searxng_src_dir().join("searx").join("webapp.py").is_file()
}

fn searxng_pid_alive(pid: u32) -> bool {
    if !(2..=i32::MAX as u32).contains(&pid) {
        return false;
    }
    let Ok(cmdline) = fs::read(format!("/proc/{pid}/cmdline")) else {
        return false;
    };
    let mut args = cmdline.split(|&b| b == 0);
    args.next() == Some(searxng_python_bin().as_os_str().as_bytes())
        && args.next() == Some(b"-m".as_slice())
        && args.next() == Some(b"searx.webapp".as_slice())
}

fn read_pid_meta() -> Option<(u32, String)> {
    let raw = fs::read_to_string(searxng_pid_path()).ok()?;
    let v = json::parse(&raw).ok()?;
    let pid = v.get_num("pid")? as u32;
    Some((
        pid,
        v.get_str("url").unwrap_or(DEFAULT_SEARXNG_URL).to_string(),
    ))
}

pub fn managed_searxng_pid() -> Option<u32> {
    let (pid, _) = read_pid_meta()?;
    if searxng_pid_alive(pid) {
        Some(pid)
    } else {
        None
    }
}

pub(super) fn get(
    base: &str,
    path: &str,
    timeout_secs: u64,
    cancel: Option<&AtomicBool>,
) -> Result<(u16, Vec<u8>), String> {
    if let Ok(client) = crate::http::parse_base_url(base) {
        if matches!(client.host.as_str(), "127.0.0.1" | "localhost" | "::1")
            && client.prefix.is_empty()
        {
            return client
                .get_loopback(
                    path,
                    Duration::from_secs(timeout_secs),
                    cancel,
                    super::MAX_DOWNLOAD_BYTES,
                )
                .map_err(|e| {
                    if e == crate::http::CANCELLED_ERR {
                        "[stopped by user]".to_owned()
                    } else {
                        e
                    }
                });
        }
    }
    let response = curl_request(
        "GET",
        &format!("{base}{path}"),
        &[("Accept", "application/json")],
        None,
        timeout_secs,
        cancel,
    )?;
    Ok((response.status, response.body))
}

pub fn probe_searxng_health(base_url: &str, timeout_secs: u64) -> bool {
    let base = normalized_searxng_url(base_url);
    let Ok((200, body)) = get(&base, "/config", timeout_secs.max(1), None) else {
        return false;
    };
    json::parse(&String::from_utf8_lossy(&body))
        .is_ok_and(|v| v.get("engines").and_then(Value::as_arr).is_some())
}

fn managed_ready(base: &str) -> bool {
    get(base, "/healthz", 1, None).is_ok_and(|(code, body)| code == 200 && body == b"OK")
}

pub fn searxng_status(base_url: &str) -> SearxngStatus {
    let url = normalized_searxng_url(base_url);
    let installed = searxng_installed();
    let managed_pid = read_pid_meta()
        .filter(|(pid, base)| *base == url && searxng_pid_alive(*pid))
        .map(|(pid, _)| pid);
    let running = if managed_pid.is_some() {
        managed_ready(&url)
    } else {
        probe_searxng_health(&url, 1)
    };
    SearxngStatus {
        installed,
        running,
        managed_pid,
        url,
    }
}

fn secret_from_reader(mut reader: impl Read) -> std::io::Result<String> {
    use std::fmt::Write;
    let mut buf = [0u8; 32];
    reader.read_exact(&mut buf)?;
    let mut key = String::with_capacity(64);
    for b in buf {
        write!(&mut key, "{b:02x}").unwrap();
    }
    Ok(key)
}

fn generate_secret_key() -> Result<String, String> {
    fs::File::open("/dev/urandom")
        .and_then(secret_from_reader)
        .map_err(|e| format!("cannot generate SearXNG secret: {e}"))
}

fn read_existing_secret_key(path: &Path) -> Option<String> {
    let raw = fs::read_to_string(path).ok()?;
    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("secret_key:") {
            let key = rest.trim().trim_matches('"').trim_matches('\'');
            if key.len() >= 16 {
                return Some(key.to_string());
            }
        }
    }
    None
}

pub fn write_searxng_settings(port: u16) -> Result<PathBuf, String> {
    let dir = searxng_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let settings_path = searxng_settings_path();
    let secret = read_existing_secret_key(&settings_path).map_or_else(generate_secret_key, Ok)?;
    let yaml = format!(
        r#"# Managed by Folk (re-generated automatically when port changes).
use_default_settings:
  engines:
    keep_only:
      - duckduckgo
      - google cse
      - wikipedia
      - github
      - stackoverflow
      - mdn
      - pypi
      - arch linux wiki
      - mankier
      - docker hub
      - arxiv
      - europepmc
      - google scholar
      - pubmed
      - semantic scholar
      - bing news
      - duckduckgo news
      - google news
      - reuters
      - wikicommons.files
      - kickass
      - piratebay
      - solidtorrents
      - bt4g

outgoing:
  pool_connections: 12
  max_request_timeout: 5.0

general:
  instance_name: "Folk Local Search"
  contact_url: "mailto:folk@localhost"
  enable_metrics: false

server:
  port: {port}
  bind_address: "127.0.0.1"
  secret_key: "{secret}"
  limiter: false
  image_proxy: false

search:
  autocomplete: ""
  safe_search: 0
  formats:
    - html
    - json
"#
    );
    let mut settings = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&settings_path)
        .map_err(|e| format!("open settings: {e}"))?;
    std::io::Write::write_all(&mut settings, yaml.as_bytes())
        .map_err(|e| format!("write {}: {e}", settings_path.display()))?;
    // Create an empty limiter.toml so SearXNG doesn't log a missing config warning.
    let limiter_path = dir.join("limiter.toml");
    if !limiter_path.exists() {
        let _ = fs::write(
            &limiter_path,
            "# Managed by Folk (localhost limiter disabled)\n",
        );
    }
    Ok(settings_path)
}

const RUNTIME_MARKER: &str = "folk-searxng-v1\n";

fn file_equals(path: &Path, contents: &str) -> bool {
    path.symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.len() == contents.len() as u64)
        && fs::read_to_string(path).is_ok_and(|v| v == contents)
}

pub(crate) fn is_managed_runtime(dir: &Path) -> bool {
    file_equals(&dir.join(".folk-managed"), RUNTIME_MARKER)
}

fn check_runtime_directory(dir: &Path) -> Result<(), String> {
    if is_managed_runtime(dir)
        || fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_none())
    {
        return Ok(());
    }
    // Older Folk builds wrote just "ok" and the generated settings header.
    if !dir.join(".folk-managed").try_exists().unwrap_or(true)
        && file_equals(&dir.join("installed"), "ok")
        && dir
            .join("settings.yml")
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() < 16384)
        && fs::read_to_string(dir.join("settings.yml"))
            .is_ok_and(|text| text.starts_with("# Managed by Folk ("))
        && dir.join("src/searx/webapp.py").is_file()
        && dir.join("venv/bin/python").is_file()
    {
        return Ok(());
    }
    Err(format!(
        "Refusing to modify unrecognized SearXNG directory {}",
        dir.display()
    ))
}

fn lock_runtime() -> Result<fs::File, String> {
    let dir = searxng_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    if dir.is_symlink() {
        return Err("Managed SearXNG cannot use a symlinked runtime directory.".into());
    }
    let handle = fs::File::open(&dir).map_err(|e| format!("open {}: {e}", dir.display()))?;
    handle
        .try_lock()
        .map_err(|e| format!("Cannot lock managed SearXNG directory: {e}"))?;
    check_runtime_directory(&dir)?;
    Ok(handle)
}

/// Start Folk-managed local SearXNG at `base_url` (auto-installing first if `auto_install`).
pub fn start_searxng(
    base_url: &str,
    auto_install: bool,
    cancel: Option<&AtomicBool>,
) -> Result<String, String> {
    let _g = op_lock().lock().unwrap_or_else(|e| e.into_inner());
    let _lock = lock_runtime()?;
    start_searxng_locked(base_url, auto_install, cancel)
}

fn start_searxng_locked(
    base_url: &str,
    auto_install: bool,
    cancel: Option<&AtomicBool>,
) -> Result<String, String> {
    let url = normalized_searxng_url(base_url);
    if !is_local_searxng_url(&url) {
        return Err(format!(
            "cannot locally start remote SearXNG URL {url} (only localhost/127.0.0.1 is managed)"
        ));
    }
    if probe_searxng_health(&url, 1) {
        return Ok(format!("SearXNG already running at {url}"));
    }
    if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err("[stopped by user]".into());
    }
    let port = parse_local_port(&url);
    if !["127.0.0.1", "localhost"]
        .iter()
        .any(|host| url == format!("http://{host}:{port}"))
    {
        return Err(
            "Managed SearXNG requires http://127.0.0.1:<port> or http://localhost:<port>".into(),
        );
    }
    if port < 1024 {
        return Err(format!(
            "cannot bind managed SearXNG to privileged port {port} (use port >= 1024, e.g. {DEFAULT_SEARXNG_URL})"
        ));
    }
    if std::net::TcpStream::connect_timeout(
        &([127, 0, 0, 1], port).into(),
        Duration::from_millis(150),
    )
    .is_ok()
    {
        return Err(format!(
            "Port {port} is in use by another service. Choose a different SearXNG port."
        ));
    }
    if !searxng_installed() {
        if auto_install {
            install_searxng_locked(cancel)?;
        } else {
            return Err("Managed SearXNG is not installed yet".to_string());
        }
    }

    // Stop any existing managed instance bound to a different port.
    if let Some((old_pid, _)) = read_pid_meta() {
        if searxng_pid_alive(old_pid) {
            terminate_pid_group(old_pid);
        }
        let _ = fs::remove_file(searxng_pid_path());
    }

    let settings_path = write_searxng_settings(port)?;
    let log_path = searxng_log_path();
    let log_file = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&log_path)
        .map_err(|e| format!("open {}: {e}", log_path.display()))?;
    let log_err = log_file
        .try_clone()
        .map_err(|e| format!("clone log fd: {e}"))?;

    let mut cmd = Command::new(searxng_python_bin());
    cmd.args(["-m", "searx.webapp"])
        .current_dir(searxng_dir())
        .env("PYTHONPATH", searxng_src_dir())
        .env("SEARXNG_SETTINGS_PATH", &settings_path)
        .env_remove("PYTHONDONTWRITEBYTECODE")
        .env_remove("SEARXNG_BASE_URL")
        .env("SEARXNG_BIND_ADDRESS", "127.0.0.1")
        .env("SEARXNG_PORT", port.to_string())
        .env("SEARXNG_DEBUG", "false")
        .env("PYTHONNOUSERSITE", "1")
        .env("TMPDIR", searxng_dir())
        .env("XDG_CACHE_HOME", searxng_dir().join("cache"))
        .stdin(Stdio::null())
        .stdout(Stdio::from(log_file))
        .stderr(Stdio::from(log_err));
    cmd.process_group(0);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to start SearXNG: {e}"))?;
    let pid = child.id();
    let pid_doc = Value::obj(vec![
        ("pid".into(), Value::num(pid as f64)),
        ("port".into(), Value::num(port as f64)),
        ("url".into(), Value::str(url.clone())),
    ]);
    if let Err(e) = fs::write(searxng_pid_path(), pid_doc.to_json()) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("write SearXNG PID: {e}"));
    }

    let deadline = Instant::now() + Duration::from_secs(18);
    loop {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            terminate_pid_group(pid);
            let _ = child.wait();
            let _ = fs::remove_file(searxng_pid_path());
            return Err("[stopped by user]".to_string());
        }
        if managed_ready(&url) {
            OWNED_PID.store(pid, Ordering::Relaxed);
            thread::spawn(move || {
                let _ = child.wait();
            });
            return Ok(format!("Started managed SearXNG at {url} (PID {pid})"));
        }
        if let Ok(Some(st)) = child.try_wait() {
            let _ = fs::remove_file(searxng_pid_path());
            let log_tail = read_log_tail(&log_path, 8);
            return Err(format!(
                "SearXNG exited early ({st}){}",
                if log_tail.is_empty() {
                    String::new()
                } else {
                    format!(":\n{log_tail}")
                }
            ));
        }
        if Instant::now() >= deadline {
            terminate_pid_group(pid);
            let _ = child.wait();
            let _ = fs::remove_file(searxng_pid_path());
            let log_tail = read_log_tail(&log_path, 8);
            return Err(format!(
                "SearXNG did not become ready at {url} within 18s{}",
                if log_tail.is_empty() {
                    String::new()
                } else {
                    format!(":\n{log_tail}")
                }
            ));
        }
        thread::sleep(Duration::from_millis(100));
    }
}

fn read_log_tail(path: &Path, lines: usize) -> String {
    let Ok(mut log) = fs::File::open(path) else {
        return String::new();
    };
    let len = log.metadata().map_or(0, |m| m.len());
    let _ = log.seek(SeekFrom::Start(len.saturating_sub(8192)));
    let mut buf = Vec::new();
    let _ = log.take(8192).read_to_end(&mut buf);
    let raw = String::from_utf8_lossy(&buf);
    raw.lines()
        .rev()
        .take(lines)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join("\n")
}

fn terminate_pid_group(pid: u32) {
    let target = -(pid as i32);
    unsafe {
        let _ = kill(target, SIGTERM);
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if !searxng_pid_alive(pid) {
            return;
        }
        thread::sleep(Duration::from_millis(60));
    }
    unsafe {
        let _ = kill(target, SIGKILL);
    }
}

/// Stop Folk-managed SearXNG cleanly if running.
pub fn stop_searxng() -> Result<String, String> {
    let _g = op_lock().lock().unwrap_or_else(|e| e.into_inner());
    let _lock = searxng_dir().exists().then(lock_runtime).transpose()?;
    stop_locked()
}

fn stop_locked() -> Result<String, String> {
    let Some((pid, url)) = read_pid_meta() else {
        OWNED_PID.store(0, Ordering::Relaxed);
        return Ok("Managed SearXNG was not running".to_string());
    };
    let alive = searxng_pid_alive(pid);
    if alive {
        terminate_pid_group(pid);
        if searxng_pid_alive(pid) {
            return Err(format!("Managed SearXNG PID {pid} is still running"));
        }
    }
    let _ = fs::remove_file(searxng_pid_path());
    OWNED_PID.store(0, Ordering::Relaxed);
    if alive {
        Ok(format!("Stopped managed SearXNG ({url}, PID {pid})"))
    } else {
        Ok("Managed SearXNG was not running (cleaned stale PID)".to_string())
    }
}

/// Clean shutdown hook for GUI exit: stops managed SearXNG only if this process started it.
pub fn stop_searxng_if_owned() {
    if OWNED_PID.load(Ordering::Relaxed) == 0 {
        return;
    }
    let _g = op_lock().lock().unwrap_or_else(|e| e.into_inner());
    let pid = OWNED_PID.swap(0, Ordering::Relaxed);
    let Ok(_lock) = lock_runtime() else {
        return;
    };
    if pid != 0 && managed_searxng_pid() == Some(pid) {
        let _ = stop_locked();
    }
}

/// Stop managed SearXNG and completely remove `~/.folk/searxng`.
pub fn remove_searxng_data() -> Result<String, String> {
    let _g = op_lock().lock().unwrap_or_else(|e| e.into_inner());
    let _lock = searxng_dir().exists().then(lock_runtime).transpose()?;
    stop_locked()?;
    let dir = searxng_dir();
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(|e| format!("remove {}: {e}", dir.display()))?;
        Ok(format!("Removed managed SearXNG ({})", dir.display()))
    } else {
        Ok("Managed SearXNG was not installed".to_string())
    }
}

/// Ensure managed local SearXNG is running (auto-installing on first use if needed).
pub fn ensure_searxng_running(base_url: &str, cancel: Option<&AtomicBool>) -> Result<(), String> {
    if std::env::var("FOLK_SEARXNG_NO_AUTO")
        .ok()
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
    {
        return Err(format!(
            "SearXNG is not running at {base_url} (auto-start disabled by FOLK_SEARXNG_NO_AUTO)"
        ));
    }
    start_searxng(base_url, true, cancel).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_reads_only_32_bytes_and_rejects_short_input() {
        let mut bytes = &[0xabu8; 64][..];
        assert_eq!(secret_from_reader(&mut bytes).unwrap(), "ab".repeat(32));
        assert_eq!(bytes.len(), 32);
        assert!(secret_from_reader(&bytes[..31]).is_err());
    }

    #[test]
    fn refuse_to_claim_or_remove_unrelated_search_data() {
        let dir = std::env::temp_dir().join(format!("folk-search-guard-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        assert!(check_runtime_directory(&dir).is_ok());
        fs::write(dir.join("settings.yml"), "personal settings").unwrap();
        assert!(check_runtime_directory(&dir).is_err());
        fs::write(dir.join(".folk-managed"), RUNTIME_MARKER).unwrap();
        assert!(check_runtime_directory(&dir).is_ok());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_different_process_is_never_a_managed_service() {
        assert!(!searxng_pid_alive(std::process::id()));
        assert!(!searxng_pid_alive(1));
        assert!(!searxng_pid_alive(u32::MAX));
    }
}
