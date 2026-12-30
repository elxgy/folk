use std::io::Read;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(unix)]
extern "C" {
    fn kill(pid: i32, sig: i32) -> i32;
}

struct Semaphore {
    state: Mutex<usize>,
    cv: Condvar,
}

impl Semaphore {
    const fn new() -> Self {
        Self {
            state: Mutex::new(0),
            cv: Condvar::new(),
        }
    }

    fn acquire(&'static self, limit: usize, cancel: Option<&AtomicBool>) -> Option<SemPermit> {
        let mut active = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                return None;
            }
            if *active < limit {
                *active += 1;
                return Some(SemPermit { sem: self });
            }
            let (guard, _) = self
                .cv
                .wait_timeout(active, Duration::from_millis(40))
                .unwrap_or_else(|e| e.into_inner());
            active = guard;
        }
    }

    fn release(&self) {
        let mut active = self.state.lock().unwrap_or_else(|e| e.into_inner());
        *active = active.saturating_sub(1);
        self.cv.notify_one();
    }
}

pub(super) struct SemPermit {
    sem: &'static Semaphore,
}

impl Drop for SemPermit {
    fn drop(&mut self) {
        self.sem.release();
    }
}

static PROCESS_SEM: Semaphore = Semaphore::new();
static WEB_FETCH_SEM: Semaphore = Semaphore::new();

pub(super) fn acquire(cancel: Option<&AtomicBool>) -> Option<SemPermit> {
    let limit = std::env::var("FOLK_MAX_PROCESSES")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(2)
        .clamp(1, 16);
    PROCESS_SEM.acquire(limit, cancel)
}

pub(super) fn acquire_web_fetch(cancel: Option<&AtomicBool>) -> Option<SemPermit> {
    let limit = std::env::var("FOLK_MAX_WEB_FETCH")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(2)
        .clamp(1, 8);
    WEB_FETCH_SEM.acquire(limit, cancel)
}

pub fn configure_child(cmd: &mut Command) {
    for (name, value) in [
        ("CARGO_BUILD_JOBS", "1"),
        ("CMAKE_BUILD_PARALLEL_LEVEL", "1"),
        ("RAYON_NUM_THREADS", "2"),
        ("OMP_NUM_THREADS", "2"),
        ("OPENBLAS_NUM_THREADS", "2"),
        ("MKL_NUM_THREADS", "2"),
        ("GOMAXPROCS", "2"),
        ("UV_THREADPOOL_SIZE", "2"),
        ("TOKIO_WORKER_THREADS", "2"),
    ] {
        if std::env::var_os(name).is_none() {
            cmd.env(name, value);
        }
    }
}

fn default_limit_mib(total_mib: u64, available_mib: u64) -> u64 {
    (total_mib / 8).min(available_mib / 3).clamp(512, 3072)
}

fn host_budget_mib() -> u64 {
    let info = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let mib = |key| {
        info.lines()
            .find_map(|l| l.strip_prefix(key))
            .and_then(|s| s.split_whitespace().next()?.parse::<u64>().ok())
            .map(|kb| kb / 1024)
            .unwrap_or(8192)
    };
    default_limit_mib(mib("MemTotal:"), mib("MemAvailable:"))
}

fn scope(mib: u64) -> Command {
    let mut cmd = Command::new("systemd-run");
    cmd.args([
        "--quiet",
        "--user",
        "--scope",
        "-p",
        &format!("MemoryHigh={}M", mib * 4 / 5),
        "-p",
        &format!("MemoryMax={mib}M"),
        "-p",
        "MemorySwapMax=0",
        "--",
    ]);
    cmd
}

fn systemd_user_scope_available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        cfg!(target_os = "linux") &&
        bounded_output(scope(128).args(["sh", "-c",
            r#"read -r group < /proc/self/cgroup && test "$(cat "/sys/fs/cgroup${group#0::}/memory.max")" = 134217728"#]),
            Duration::from_secs(2), 4096)
            .is_ok_and(|o| o.status.success())
    })
}

fn inherited_limit_bytes() -> Option<u64> {
    let membership = std::fs::read_to_string("/proc/self/cgroup").ok()?;
    let group = membership
        .lines()
        .find_map(|line| line.strip_prefix("0::/"))?;
    let root = std::path::Path::new("/sys/fs/cgroup");
    root.join(group)
        .ancestors()
        .take_while(|path| *path != root)
        .filter_map(|path| {
            std::fs::read_to_string(path.join("memory.max"))
                .ok()?
                .trim()
                .parse()
                .ok()
        })
        .min()
}

fn limited_shell(program: &str, widget: bool) -> Result<Command, String> {
    let explicit = std::env::var("FOLK_TOOL_MEMORY_MIB")
        .ok()
        .map(|s| s.parse::<u32>().map(u64::from))
        .transpose()
        .map_err(|_| "Invalid FOLK_TOOL_MEMORY_MIB".to_string())?;
    if explicit == Some(0) {
        return Ok(Command::new(program));
    }
    let mib = explicit.unwrap_or_else(|| if widget { 512 } else { host_budget_mib() });
    // A new user scope is a sibling, so it can loosen a stricter caller limit.
    if inherited_limit_bytes().is_some_and(|limit| limit <= mib * 1024 * 1024) {
        return Ok(Command::new(program));
    }
    if !systemd_user_scope_available() {
        return if explicit.is_some() {
            Err("Cannot enforce FOLK_TOOL_MEMORY_MIB without a working systemd user memory controller".into())
        } else {
            Ok(Command::new(program))
        };
    }
    let mut cmd = scope(mib);
    cmd.arg(program);
    Ok(cmd)
}

pub(super) fn shell() -> Result<Command, String> {
    limited_shell("bash", false)
}

pub fn widget_shell() -> Result<Command, String> {
    limited_shell("sh", true)
}

#[cfg(test)]
#[test]
fn process_limits_leave_headroom_on_small_and_busy_hosts() {
    assert_eq!(default_limit_mib(32_768, 26_000), 3072);
    assert_eq!(default_limit_mib(8_192, 6_000), 1024);
    assert_eq!(default_limit_mib(32_768, 2100), 700);
    assert_eq!(default_limit_mib(4_096, 900), 512);
}

fn kill_process_group(child: &mut std::process::Child) {
    #[cfg(unix)]
    unsafe {
        kill(-(child.id() as i32), 9);
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn run_bounded_inner(
    cmd: &mut Command,
    timeout: Duration,
    cap: usize,
    fail_on_cap: bool,
) -> Result<(Output, bool), String> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    configure_child(cmd);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let read_pipe = |mut r: Box<dyn Read + Send>, limit: usize| {
        let buf = Arc::new(Mutex::new((Vec::new(), false)));
        let b = buf.clone();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut chunk = [0u8; 8192];
            loop {
                match r.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if let Ok(mut g) = b.lock() {
                            let rem = limit.saturating_sub(g.0.len());
                            let keep = n.min(rem);
                            g.0.extend_from_slice(&chunk[..keep]);
                            if keep < n {
                                g.1 = true;
                            }
                        }
                    }
                }
            }
            let _ = tx.send(());
        });
        (buf, rx)
    };
    let out_p = child.stdout.take().map(|h| read_pipe(Box::new(h), cap));
    let err_p = child
        .stderr
        .take()
        .map(|h| read_pipe(Box::new(h), 16 * 1024));
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    kill_process_group(&mut child);
                    return Err(format!("command timed out after {}s", timeout.as_secs()));
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(e) => {
                kill_process_group(&mut child);
                return Err(e.to_string());
            }
        }
    };
    if let Some((_, rx)) = &out_p {
        if rx.recv_timeout(Duration::from_secs(1)).is_err() {
            kill_process_group(&mut child);
            return Err("child pipe did not close".into());
        }
    }
    if let Some((_, rx)) = &err_p {
        if rx.recv_timeout(Duration::from_secs(1)).is_err() {
            kill_process_group(&mut child);
            return Err("child pipe did not close".into());
        }
    }
    let (stdout, truncated) = out_p
        .and_then(|(b, _)| b.lock().ok().map(|mut g| (std::mem::take(&mut g.0), g.1)))
        .unwrap_or_default();
    let stderr = err_p
        .and_then(|(b, _)| b.lock().ok().map(|mut g| std::mem::take(&mut g.0)))
        .unwrap_or_default();
    if fail_on_cap && truncated {
        return Err(format!(
            "{} exceeded the {cap} byte output limit",
            cmd.get_program().to_string_lossy()
        ));
    }
    Ok((
        Output {
            status,
            stdout,
            stderr,
        },
        truncated,
    ))
}

pub fn bounded_output(cmd: &mut Command, timeout: Duration, cap: usize) -> Result<Output, String> {
    run_bounded_inner(cmd, timeout, cap, true).map(|(out, _)| out)
}

pub fn bounded_output_truncated(
    cmd: &mut Command,
    timeout: Duration,
    cap: usize,
) -> Result<(Output, bool), String> {
    run_bounded_inner(cmd, timeout, cap, false)
}
