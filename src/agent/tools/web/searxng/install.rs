use super::{
    kill, lock_runtime, managed_searxng_pid, op_lock, searxng_dir, searxng_python_bin,
    searxng_src_dir, searxng_venv_dir, write_searxng_settings, DEFAULT_SEARXNG_PORT, SIGKILL,
};
use std::fs;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

const REVISION: &str = "66aa12c6f5fa1a76d4be1918c6c1cd296f18a749";
const RELEASE_DATE: &str = "2026.12.29";
pub(super) const ARCHIVE_SHA256: &str =
    "6cb1407a76e1e05b6925beb2eaf35d72bf5bde331360947282b720fd9dff1411";

fn has_command(name: &str) -> bool {
    Command::new(name)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn read_capped_stream<R: std::io::Read>(mut pipe: R, cap: usize) -> String {
    let mut out = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match pipe.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if out.len() < cap {
                    let take = n.min(cap - out.len());
                    out.extend_from_slice(&buf[..take]);
                }
            }
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn run_cancelable_cmd(
    mut cmd: Command,
    timeout_secs: u64,
    cancel: Option<&AtomicBool>,
    label: &str,
) -> Result<String, String> {
    if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
        return Err("[stopped by user]".to_string());
    }
    cmd.env("UV_CONCURRENT_BUILDS", "1")
        .env("UV_CONCURRENT_INSTALLS", "2")
        .env("UV_CONCURRENT_DOWNLOADS", "3")
        .env("UV_PYTHON_INSTALL_DIR", searxng_dir().join("python"))
        .env("UV_CACHE_DIR", searxng_dir().join("cache"))
        .env("PIP_CACHE_DIR", searxng_dir().join("cache"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd.process_group(0);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("{label}: failed to spawn: {e}"))?;
    let pid = child.id() as i32;
    let out_pipe = child.stdout.take();
    let err_pipe = child.stderr.take();
    let out_h = thread::spawn(move || {
        out_pipe
            .map(|p| read_capped_stream(p, 256 * 1024))
            .unwrap_or_default()
    });
    let err_h = thread::spawn(move || {
        err_pipe
            .map(|p| read_capped_stream(p, 256 * 1024))
            .unwrap_or_default()
    });

    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    let status = loop {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            unsafe {
                kill(-pid, SIGKILL);
            }
            let _ = child.wait();
            return Err("[stopped by user]".to_string());
        }
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if Instant::now() >= deadline {
                    unsafe {
                        kill(-pid, SIGKILL);
                    }
                    let _ = child.wait();
                    return Err(format!("{label}: timed out after {timeout_secs}s"));
                }
                thread::sleep(Duration::from_millis(80));
            }
            Err(e) => {
                unsafe {
                    kill(-pid, SIGKILL);
                }
                let _ = child.wait();
                return Err(format!("{label}: wait failed: {e}"));
            }
        }
    };

    let stdout = out_h.join().unwrap_or_default();
    let stderr = err_h.join().unwrap_or_default();
    if status.success() {
        Ok(stdout)
    } else {
        let tail: String = stderr
            .lines()
            .chain(stdout.lines())
            .rev()
            .take(6)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n");
        Err(format!(
            "{label} failed ({status}){}",
            if tail.trim().is_empty() {
                String::new()
            } else {
                format!(":\n{tail}")
            }
        ))
    }
}

fn find_fallback_python() -> Option<&'static str> {
    for cand in [
        "python3.12",
        "python3.13",
        "python3.11",
        "python3.10",
        "python3",
    ] {
        if has_command(cand) {
            return Some(cand);
        }
    }
    None
}

/// Install SearXNG rootlessly into `~/.folk/searxng` (using `uv` with Python 3.12,
/// or falling back to a local `python3` venv).
pub fn install_searxng(cancel: Option<&AtomicBool>) -> Result<String, String> {
    let _g = op_lock().lock().unwrap_or_else(|e| e.into_inner());
    let _lock = lock_runtime()?;
    install_searxng_locked(cancel)
}

pub(super) fn install_searxng_locked(cancel: Option<&AtomicBool>) -> Result<String, String> {
    let dir = searxng_dir();

    if managed_searxng_pid().is_some() {
        return Err("Stop managed SearXNG before reinstalling it.".into());
    }
    if !super::is_managed_runtime(&dir) {
        use std::io::Write;
        fs::File::create_new(dir.join(".folk-managed"))
            .and_then(|mut file| file.write_all(super::RUNTIME_MARKER.as_bytes()))
            .map_err(|e| format!("mark managed search directory: {e}"))?;
    }
    let src_dir = searxng_src_dir();
    let venv_dir = searxng_venv_dir();
    let tmp_tar = dir.join("searxng-download.tar.gz");
    let tmp_src = dir.join("src.tmp");

    let _ = fs::remove_file(&tmp_tar);
    let _ = fs::remove_dir_all(&tmp_src);
    fs::create_dir_all(&tmp_src).map_err(|e| format!("create {}: {e}", tmp_src.display()))?;

    let mut dl = Command::new("curl");
    dl.args([
        "-q",
        "-sSLf",
        "--max-filesize",
        "33554432",
        "--proto",
        "=https",
        "--max-time",
        "120",
        "-o",
        &tmp_tar.display().to_string(),
        &format!("https://github.com/searxng/searxng/archive/{REVISION}.tar.gz"),
    ]);
    if let Err(e) = run_cancelable_cmd(dl, 125, cancel, "download SearXNG") {
        let _ = fs::remove_file(&tmp_tar);
        let _ = fs::remove_dir_all(&tmp_src);
        return Err(e);
    }

    let mut checksum = Command::new("sha256sum");
    checksum.arg(&tmp_tar);
    let digest = run_cancelable_cmd(checksum, 15, cancel, "verify SearXNG download")?;
    if digest.split_whitespace().next() != Some(ARCHIVE_SHA256) {
        let _ = fs::remove_file(&tmp_tar);
        let _ = fs::remove_dir_all(&tmp_src);
        return Err("SearXNG archive checksum mismatch. Installation stopped.".into());
    }

    let mut untar = Command::new("tar");
    untar.args([
        "-xzf",
        &tmp_tar.display().to_string(),
        "--strip-components=1",
        "-C",
        &tmp_src.display().to_string(),
    ]);
    let untar_res = run_cancelable_cmd(untar, 60, cancel, "extract SearXNG");
    let _ = fs::remove_file(&tmp_tar);
    if let Err(e) = untar_res {
        let _ = fs::remove_dir_all(&tmp_src);
        return Err(e);
    }
    if !tmp_src.join("searx").join("webapp.py").is_file() {
        let _ = fs::remove_dir_all(&tmp_src);
        return Err("downloaded SearXNG archive is missing searx/webapp.py".to_string());
    }
    // An archive has no .git directory. SearXNG otherwise probes the parent
    // repository on each boot and fails to start on hosts without Git.
    let short = &REVISION[..7];
    let version = format!(
        "VERSION_STRING = VERSION_TAG = '{RELEASE_DATE}+{short}'\n\
         DOCKER_TAG = '{RELEASE_DATE}-{short}'\n\
         GIT_URL = 'https://github.com/searxng/searxng'\n\
         GIT_BRANCH = '{REVISION}'\n"
    );
    fs::write(tmp_src.join("searx/version_frozen.py"), version)
        .map_err(|e| format!("write SearXNG version metadata: {e}"))?;
    let _ = fs::remove_dir_all(&src_dir);
    fs::rename(&tmp_src, &src_dir).map_err(|e| format!("move SearXNG source: {e}"))?;

    let req_file = src_dir.join("requirements.txt");
    let _ = fs::remove_dir_all(&venv_dir);
    let ready = dir.join("installed");
    let _ = fs::remove_file(&ready);
    if has_command("uv") {
        let mut mk = Command::new("uv");
        mk.args(["venv", "--python", "3.12", &venv_dir.display().to_string()]);
        run_cancelable_cmd(mk, 120, cancel, "create Python 3.12 venv (uv)")?;

        let mut pip = Command::new("uv");
        pip.args([
            "pip",
            "install",
            "--python",
            &searxng_python_bin().display().to_string(),
            "--link-mode=copy",
            "-r",
            &req_file.display().to_string(),
        ]);
        run_cancelable_cmd(pip, 300, cancel, "install SearXNG dependencies (uv)")?;
    } else if let Some(py) = find_fallback_python() {
        let mut mk = Command::new(py);
        mk.args(["-m", "venv", &venv_dir.display().to_string()]);
        run_cancelable_cmd(mk, 90, cancel, "create Python venv")?;

        let mut pip = Command::new(searxng_python_bin());
        pip.args([
            "-m",
            "pip",
            "install",
            "-r",
            &req_file.display().to_string(),
        ]);
        run_cancelable_cmd(pip, 300, cancel, "install SearXNG dependencies (pip)")?;
    } else {
        return Err(
            "neither `uv` nor `python3` was found (install `uv` or `python3` for managed SearXNG)"
                .to_string(),
        );
    }

    let _ = fs::remove_dir_all(dir.join("cache"));
    write_searxng_settings(DEFAULT_SEARXNG_PORT)?;
    fs::write(ready, ARCHIVE_SHA256).map_err(|e| format!("mark SearXNG installed: {e}"))?;
    Ok(format!("Installed managed SearXNG in {}", dir.display()))
}
