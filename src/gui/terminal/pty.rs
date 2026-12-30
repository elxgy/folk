// Linux POSIX PTY + vt100 terminal emulator session:
// - Real controlling TTY (`posix_openpt` / `setsid` / `TIOCSCTTY` / `TIOCSWINSZ`)
// - Blocking background reader thread (0.0% idle CPU, event-driven `RepaintWake`)
// - Bounded scrollback (`2000` lines) so RAM stays flat under massive build output
// - DSR/DA1/DA2 escape replies so interactive shells (`zsh`/`bash`/`fish`) and TUIs
//   (`vim`, `nvim`, `htop`, `btop`, `less`, `fzf`) work cleanly without stalling
// - Deterministic process-group cleanup (`SIGHUP` -> `SIGTERM` -> `SIGKILL`) on close/Drop.
use crate::gui::app::RepaintWake;
use std::ffi::CStr;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub(crate) const SCROLLBACK_LINES: usize = 2000;
const READ_BUF_BYTES: usize = 16 * 1024;

const WRITE_QUEUE_CAP: usize = 128;

#[derive(Clone)]
struct MasterWriter {
    tx: Arc<Mutex<Option<SyncSender<Vec<u8>>>>>,
    ioctl_fd: Arc<Mutex<Option<OwnedFd>>>,
}

impl MasterWriter {
    fn new(write_fd: OwnedFd, ioctl_fd: OwnedFd) -> Result<Self, String> {
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(WRITE_QUEUE_CAP);
        thread::Builder::new()
            .name("folk-pty-writer".to_string())
            .spawn(move || {
                let raw = write_fd.as_raw_fd();
                while let Ok(chunk) = rx.recv() {
                    let mut data = chunk.as_slice();
                    while !data.is_empty() {
                        let written = unsafe {
                            libc::write(raw, data.as_ptr().cast::<libc::c_void>(), data.len())
                        };
                        if written < 0 {
                            let err = io::Error::last_os_error();
                            if err.kind() == io::ErrorKind::Interrupted {
                                continue;
                            }
                            return;
                        }
                        if written == 0 {
                            return;
                        }
                        data = &data[written as usize..];
                    }
                }
                drop(write_fd);
            })
            .map_err(|e| format!("failed to spawn pty writer thread: {e}"))?;
        Ok(Self {
            tx: Arc::new(Mutex::new(Some(tx))),
            ioctl_fd: Arc::new(Mutex::new(Some(ioctl_fd))),
        })
    }

    /// Non-blocking enqueue onto the dedicated PTY writer thread (never blocks GPUI
    /// on large pastes or stalled child processes, and never deadlocks `TermCallbacks`).
    fn write_all(&self, data: &[u8]) -> io::Result<()> {
        if data.is_empty() {
            return Ok(());
        }
        let guard = self.tx.lock().unwrap_or_else(|e| e.into_inner());
        let Some(ref tx) = *guard else {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "terminal closed",
            ));
        };
        // Chunk large pastes so the writer streams smoothly without huge single allocations.
        for chunk in data.chunks(4096) {
            tx.try_send(chunk.to_vec()).map_err(|e| match e {
                mpsc::TrySendError::Full(_) => {
                    io::Error::new(io::ErrorKind::WouldBlock, "pty write queue full")
                }
                mpsc::TrySendError::Disconnected(_) => {
                    io::Error::new(io::ErrorKind::BrokenPipe, "terminal closed")
                }
            })?;
        }
        Ok(())
    }

    fn resize(&self, rows: u16, cols: u16) {
        let guard = self.ioctl_fd.lock().unwrap_or_else(|e| e.into_inner());
        let Some(ref owned) = *guard else {
            return;
        };
        set_winsize(owned.as_raw_fd(), rows, cols);
    }

    fn close(&self) {
        *self.tx.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *self.ioctl_fd.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

fn set_winsize(fd: RawFd, rows: u16, cols: u16) {
    let ws = libc::winsize {
        ws_row: rows.max(2),
        ws_col: cols.max(8),
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    unsafe {
        libc::ioctl(fd, libc::TIOCSWINSZ, &ws);
    }
}

pub(crate) struct TermCallbacks {
    writer: Option<MasterWriter>,
    title: Arc<Mutex<String>>,
}

impl vt100::Callbacks for TermCallbacks {
    fn set_window_title(&mut self, _: &mut vt100::Screen, title: &[u8]) {
        let clean = String::from_utf8_lossy(title)
            .chars()
            .filter(|c| !c.is_control())
            .take(96)
            .collect::<String>()
            .trim()
            .to_string();
        if let Ok(mut g) = self.title.lock() {
            *g = clean;
        }
    }

    fn unhandled_csi(
        &mut self,
        screen: &mut vt100::Screen,
        i1: Option<u8>,
        i2: Option<u8>,
        params: &[&[u16]],
        c: char,
    ) {
        let Some(ref writer) = self.writer else {
            return;
        };
        match (i1, i2, c) {
            // DSR (Device Status Report): cursor position (6) or status ok (5)
            (None, None, 'n') => {
                let code = params.first().and_then(|p| p.first()).copied().unwrap_or(0);
                if code == 6 {
                    let (row, col) = screen.cursor_position();
                    let reply = format!("\x1b[{};{}R", row.saturating_add(1), col.saturating_add(1));
                    let _ = writer.write_all(reply.as_bytes());
                } else if code == 5 {
                    let _ = writer.write_all(b"\x1b[0n");
                }
            }
            // DA1 (Primary Device Attributes)
            (None, None, 'c') => {
                let code = params.first().and_then(|p| p.first()).copied().unwrap_or(0);
                if code == 0 {
                    let _ = writer.write_all(b"\x1b[?62;22c");
                }
            }
            // DA2 (Secondary Device Attributes)
            (Some(b'>'), None, 'c') => {
                let code = params.first().and_then(|p| p.first()).copied().unwrap_or(0);
                if code == 0 {
                    let _ = writer.write_all(b"\x1b[>0;10;1c");
                }
            }
            _ => {}
        }
    }
}

fn open_pty(rows: u16, cols: u16) -> Result<(OwnedFd, OwnedFd), String> {
    let master_raw = unsafe { libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC) };
    if master_raw < 0 {
        return Err(format!("posix_openpt failed: {}", io::Error::last_os_error()));
    }
    let master = unsafe { OwnedFd::from_raw_fd(master_raw) };

    if unsafe { libc::grantpt(master.as_raw_fd()) } != 0 {
        return Err(format!("grantpt failed: {}", io::Error::last_os_error()));
    }
    if unsafe { libc::unlockpt(master.as_raw_fd()) } != 0 {
        return Err(format!("unlockpt failed: {}", io::Error::last_os_error()));
    }

    let mut name_buf = [0 as libc::c_char; 256];
    let rc = unsafe { libc::ptsname_r(master.as_raw_fd(), name_buf.as_mut_ptr(), name_buf.len()) };
    if rc != 0 {
        return Err(format!(
            "ptsname_r failed: {}",
            io::Error::from_raw_os_error(rc)
        ));
    }
    let slave_path = unsafe { CStr::from_ptr(name_buf.as_ptr()) };
    let slave_raw = unsafe {
        libc::open(
            slave_path.as_ptr(),
            libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC,
        )
    };
    if slave_raw < 0 {
        return Err(format!(
            "open slave pty failed: {}",
            io::Error::last_os_error()
        ));
    }
    let slave = unsafe { OwnedFd::from_raw_fd(slave_raw) };
    set_winsize(master.as_raw_fd(), rows, cols);
    Ok((master, slave))
}

fn default_shell_path() -> String {
    if let Ok(sh) = std::env::var("SHELL") {
        let trimmed = sh.trim();
        if !trimmed.is_empty() && Path::new(trimmed).is_file() {
            return trimmed.to_string();
        }
    }
    for candidate in ["/bin/zsh", "/bin/bash", "/usr/bin/bash", "/bin/sh"] {
        if Path::new(candidate).is_file() {
            return candidate.to_string();
        }
    }
    "/bin/sh".to_string()
}

pub(crate) fn shell_basename(path: &str) -> String {
    Path::new(path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("shell")
        .to_string()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TerminalStatus {
    Running,
    Exited(Option<i32>),
}

pub(crate) struct TerminalSession {
    pub(crate) cwd: PathBuf,
    pub(crate) shell_name: String,
    parser: Arc<Mutex<vt100::Parser<TermCallbacks>>>,
    title: Arc<Mutex<String>>,
    writer: Option<MasterWriter>,
    child: Arc<Mutex<Option<Child>>>,
    child_pid: Option<u32>,
    status: Arc<Mutex<TerminalStatus>>,
    revision: Arc<AtomicU64>,
    closed: Arc<AtomicBool>,
    size: (u16, u16),
}

impl TerminalSession {
    pub(crate) fn spawn(
        cwd: &Path,
        rows: u16,
        cols: u16,
        wake: RepaintWake,
    ) -> Result<Self, String> {
        let shell = default_shell_path();
        Self::spawn_program(&shell, &[], cwd, rows, cols, wake)
    }

    pub(crate) fn spawn_program(
        program: &str,
        args: &[&str],
        cwd: &Path,
        rows: u16,
        cols: u16,
        wake: RepaintWake,
    ) -> Result<Self, String> {
        let rows = rows.max(2);
        let cols = cols.max(8);
        let run_cwd = if cwd.is_dir() {
            cwd.to_path_buf()
        } else {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_dir())
                .unwrap_or_else(|| PathBuf::from("/"))
        };

        let (master, slave) = open_pty(rows, cols)?;
        let reader_raw = unsafe { libc::fcntl(master.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 0) };
        if reader_raw < 0 {
            return Err(format!(
                "dup master pty failed: {}",
                io::Error::last_os_error()
            ));
        }
        let reader_fd = unsafe { OwnedFd::from_raw_fd(reader_raw) };
        let ioctl_raw = unsafe { libc::fcntl(master.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 0) };
        if ioctl_raw < 0 {
            return Err(format!(
                "dup ioctl pty failed: {}",
                io::Error::last_os_error()
            ));
        }
        let ioctl_fd = unsafe { OwnedFd::from_raw_fd(ioctl_raw) };
        let slave_raw = slave.as_raw_fd();

        let mut cmd = Command::new(program);
        cmd.args(args)
            .current_dir(&run_cwd)
            .env("TERM", "xterm-256color")
            .env("COLORTERM", "truecolor")
            .env("TERM_PROGRAM", "folk");
        unsafe {
            cmd.pre_exec(move || {
                if libc::setsid() < 0 {
                    return Err(io::Error::last_os_error());
                }
                if libc::ioctl(slave_raw, libc::TIOCSCTTY, 0) < 0 {
                    return Err(io::Error::last_os_error());
                }
                for target in 0..=2 {
                    if libc::dup2(slave_raw, target) < 0 {
                        return Err(io::Error::last_os_error());
                    }
                }
                if slave_raw > 2 {
                    libc::close(slave_raw);
                }
                // Restore default signal dispositions for clean POSIX job control.
                for sig in [
                    libc::SIGPIPE,
                    libc::SIGINT,
                    libc::SIGQUIT,
                    libc::SIGTSTP,
                    libc::SIGTTIN,
                    libc::SIGTTOU,
                ] {
                    libc::signal(sig, libc::SIG_DFL);
                }
                Ok(())
            });
        }

        let child = cmd
            .spawn()
            .map_err(|e| format!("failed to spawn {program}: {e}"))?;
        let child_pid = child.id();
        // Drop parent's copy of slave FD immediately so EOF triggers when child exits.
        drop(slave);

        let writer = MasterWriter::new(master, ioctl_fd)?;
        let title = Arc::new(Mutex::new(String::new()));
        let callbacks = TermCallbacks {
            writer: Some(writer.clone()),
            title: title.clone(),
        };
        let parser = Arc::new(Mutex::new(vt100::Parser::new_with_callbacks(
            rows,
            cols,
            SCROLLBACK_LINES,
            callbacks,
        )));
        let child_arc = Arc::new(Mutex::new(Some(child)));
        let status = Arc::new(Mutex::new(TerminalStatus::Running));
        let revision = Arc::new(AtomicU64::new(1));
        let closed = Arc::new(AtomicBool::new(false));

        let parser_bg = parser.clone();
        let child_bg = child_arc.clone();
        let status_bg = status.clone();
        let rev_bg = revision.clone();
        let closed_bg = closed.clone();

        thread::Builder::new()
            .name("folk-pty-reader".to_string())
            .spawn(move || {
                let raw = reader_fd.as_raw_fd();
                let mut buf = [0u8; READ_BUF_BYTES];
                loop {
                    let n = unsafe { libc::read(raw, buf.as_mut_ptr().cast(), buf.len()) };
                    if n < 0 {
                        let err = io::Error::last_os_error();
                        if err.kind() == io::ErrorKind::Interrupted {
                            continue;
                        }
                        break;
                    }
                    if n == 0 {
                        break;
                    }
                    let slice = &buf[..n as usize];
                    if let Ok(mut p) = parser_bg.lock() {
                        p.process(slice);
                    }
                    rev_bg.fetch_add(1, Ordering::Relaxed);
                    wake.notify();
                }
                drop(reader_fd);

                // Reap child exit code without blocking forever if already killed.
                let mut exit_code = None;
                if let Ok(mut g) = child_bg.lock() {
                    if let Some(ref mut ch) = *g {
                        let deadline = Instant::now() + Duration::from_millis(250);
                        loop {
                            match ch.try_wait() {
                                Ok(Some(st)) => {
                                    exit_code = st.code();
                                    break;
                                }
                                Ok(None) if Instant::now() < deadline && !closed_bg.load(Ordering::Relaxed) => {
                                    thread::sleep(Duration::from_millis(10));
                                }
                                _ => break,
                            }
                        }
                    }
                }
                if let Ok(mut st) = status_bg.lock() {
                    *st = TerminalStatus::Exited(exit_code);
                }
                rev_bg.fetch_add(1, Ordering::Relaxed);
                wake.notify();
            })
            .map_err(|e| format!("failed to spawn pty reader thread: {e}"))?;

        Ok(Self {
            cwd: run_cwd,
            shell_name: shell_basename(program),
            parser,
            title,
            writer: Some(writer),
            child: child_arc,
            child_pid: Some(child_pid),
            status,
            revision,
            closed,
            size: (rows, cols),
        })
    }

    /// Deterministic offline/synthetic terminal session for headless visual audit renders
    /// and unit tests (zero subprocesses spawned).
    #[cfg(test)]
    pub(crate) fn synthetic(
        cwd: PathBuf,
        shell_name: &str,
        rows: u16,
        cols: u16,
        bytes: &[u8],
    ) -> Self {
        let title = Arc::new(Mutex::new(String::new()));
        let mut parser = vt100::Parser::new_with_callbacks(
            rows.max(2),
            cols.max(8),
            SCROLLBACK_LINES,
            TermCallbacks {
                writer: None,
                title: title.clone(),
            },
        );
        parser.process(bytes);
        Self {
            cwd,
            shell_name: shell_name.to_string(),
            parser: Arc::new(Mutex::new(parser)),
            title,
            writer: None,
            child: Arc::new(Mutex::new(None)),
            child_pid: None,
            status: Arc::new(Mutex::new(TerminalStatus::Running)),
            revision: Arc::new(AtomicU64::new(1)),
            closed: Arc::new(AtomicBool::new(false)),
            size: (rows.max(2), cols.max(8)),
        }
    }

    #[cfg(test)]
    pub(crate) fn revision(&self) -> u64 {
        self.revision.load(Ordering::Relaxed)
    }

    pub(crate) fn status(&self) -> TerminalStatus {
        self.status
            .lock()
            .map(|g| g.clone())
            .unwrap_or(TerminalStatus::Exited(None))
    }

    pub(crate) fn is_running(&self) -> bool {
        matches!(self.status(), TerminalStatus::Running)
    }

    pub(crate) fn title(&self) -> String {
        self.title
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub(crate) fn display_label(&self) -> String {
        let t = self.title();
        if !t.is_empty() {
            t
        } else {
            self.shell_name.clone()
        }
    }

    pub(crate) fn size(&self) -> (u16, u16) {
        self.size
    }

    pub(crate) fn write_bytes(&self, bytes: &[u8]) -> bool {
        if bytes.is_empty() {
            return false;
        }
        // Snap back to live prompt when the user types while scrolled into scrollback.
        if let Ok(mut p) = self.parser.lock() {
            if p.screen().scrollback() > 0 {
                p.screen_mut().set_scrollback(0);
            }
        }
        let Some(ref writer) = self.writer else {
            return false;
        };
        writer.write_all(bytes).is_ok()
    }

    pub(crate) fn paste_text(&self, text: &str) -> bool {
        if text.is_empty() {
            return false;
        }
        let bracketed = self.with_screen(|s| s.bracketed_paste());
        let normalized = text.replace("\r\n", "\r").replace('\n', "\r");
        if bracketed {
            let mut payload = Vec::with_capacity(normalized.len() + 12);
            payload.extend_from_slice(b"\x1b[200~");
            payload.extend_from_slice(normalized.as_bytes());
            payload.extend_from_slice(b"\x1b[201~");
            self.write_bytes(&payload)
        } else {
            self.write_bytes(normalized.as_bytes())
        }
    }

    pub(crate) fn resize(&mut self, rows: u16, cols: u16) -> bool {
        let rows = rows.max(2);
        let cols = cols.max(8);
        if self.size == (rows, cols) {
            return false;
        }
        self.size = (rows, cols);
        if let Ok(mut p) = self.parser.lock() {
            p.screen_mut().set_size(rows, cols);
        }
        if let Some(ref writer) = self.writer {
            writer.resize(rows, cols);
        }
        self.revision.fetch_add(1, Ordering::Relaxed);
        true
    }

    /// Scroll scrollback by `delta_lines` (positive = scroll UP into history,
    /// negative = scroll DOWN toward the live prompt). Returns true if offset changed.
    pub(crate) fn scroll_by(&self, delta_lines: isize) -> bool {
        let Ok(mut p) = self.parser.lock() else {
            return false;
        };
        if p.screen().alternate_screen() {
            return false;
        }
        let cur = p.screen().scrollback();
        let next = if delta_lines >= 0 {
            cur.saturating_add(delta_lines as usize)
        } else {
            cur.saturating_sub(delta_lines.unsigned_abs())
        };
        p.screen_mut().set_scrollback(next);
        let actual = p.screen().scrollback();
        if actual != cur {
            self.revision.fetch_add(1, Ordering::Relaxed);
            true
        } else {
            false
        }
    }

    pub(crate) fn scroll_to_bottom(&self) -> bool {
        let Ok(mut p) = self.parser.lock() else {
            return false;
        };
        if p.screen().scrollback() == 0 {
            return false;
        }
        p.screen_mut().set_scrollback(0);
        self.revision.fetch_add(1, Ordering::Relaxed);
        true
    }

    pub(crate) fn scrollback_offset(&self) -> usize {
        self.with_screen(|s| s.scrollback())
    }

    pub(crate) fn clear_screen(&self) {
        // Send Ctrl+L to running shells so the prompt redraws cleanly, and clear scrollback.
        if let Ok(mut p) = self.parser.lock() {
            p.screen_mut().set_scrollback(0);
            p.process(b"\x1b[3J\x1b[2J\x1b[H");
        }
        if self.is_running() {
            let _ = self.write_bytes(b"\x0c");
        }
        self.revision.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn with_screen<R>(&self, f: impl FnOnce(&vt100::Screen) -> R) -> R {
        let guard = self.parser.lock().unwrap_or_else(|e| e.into_inner());
        f(guard.screen())
    }

    /// Extract plain text across cell coordinates `(row, col)` inclusive.
    pub(crate) fn extract_selection(&self, a: (u16, u16), b: (u16, u16)) -> String {
        let ((r0, c0), (r1, c1)) = if a <= b { (a, b) } else { (b, a) };
        self.with_screen(|screen| {
            let (rows, cols) = screen.size();
            if rows == 0 || cols == 0 {
                return String::new();
            }
            let r0 = r0.min(rows - 1);
            let r1 = r1.min(rows - 1);
            let mut out = String::new();
            for row in r0..=r1 {
                let start_c = if row == r0 { c0.min(cols - 1) } else { 0 };
                let end_c = if row == r1 { c1.min(cols - 1) } else { cols - 1 };
                let mut line = String::new();
                for col in start_c..=end_c {
                    let Some(cell) = screen.cell(row, col) else {
                        continue;
                    };
                    if cell.is_wide_continuation() {
                        continue;
                    }
                    let txt = cell.contents();
                    if txt.is_empty() {
                        line.push(' ');
                    } else {
                        line.push_str(txt);
                    }
                }
                let wrapped = screen.row_wrapped(row);
                if !wrapped {
                    while line.ends_with(' ') {
                        line.pop();
                    }
                }
                out.push_str(&line);
                if row < r1 && !wrapped {
                    out.push('\n');
                }
            }
            out
        })
    }

    /// Double-click word bounds `(start_col, end_col)` on `row`.
    pub(crate) fn word_bounds_at(&self, row: u16, col: u16) -> (u16, u16) {
        self.with_screen(|screen| {
            let (rows, cols) = screen.size();
            if rows == 0 || cols == 0 || row >= rows {
                return (col, col);
            }
            let col = col.min(cols - 1);
            let is_word_cell = |c: u16| -> bool {
                let Some(cell) = screen.cell(row, c) else {
                    return false;
                };
                let txt = cell.contents();
                if txt.is_empty() {
                    return false;
                }
                txt.chars().all(|ch| {
                    ch.is_alphanumeric()
                        || matches!(ch, '_' | '-' | '.' | '/' | ':' | '~' | '@' | '+' | '#')
                })
            };
            if !is_word_cell(col) {
                return (col, col);
            }
            let mut left = col;
            while left > 0 && is_word_cell(left - 1) {
                left -= 1;
            }
            let mut right = col;
            while right + 1 < cols && is_word_cell(right + 1) {
                right += 1;
            }
            (left, right)
        })
    }

    fn reap_child_tree(mut ch: Child, child_pid: Option<u32>) {
        let deadline = Instant::now() + Duration::from_millis(80);
        let mut exited = false;
        while Instant::now() < deadline {
            if let Ok(Some(_)) = ch.try_wait() {
                exited = true;
                break;
            }
            thread::sleep(Duration::from_millis(8));
        }
        if !exited {
            if let Some(pid) = child_pid {
                unsafe {
                    libc::kill(-(pid as i32), libc::SIGTERM);
                }
            }
            let term_deadline = Instant::now() + Duration::from_millis(50);
            while Instant::now() < term_deadline {
                if let Ok(Some(_)) = ch.try_wait() {
                    exited = true;
                    break;
                }
                thread::sleep(Duration::from_millis(8));
            }
        }
        if !exited {
            if let Some(pid) = child_pid {
                unsafe {
                    libc::kill(-(pid as i32), libc::SIGKILL);
                }
            }
            let _ = ch.kill();
            let _ = ch.wait();
        }
    }

    /// Non-blocking close for interactive UI actions: immediately sends `SIGHUP`,
    /// closes PTY handles, and hands any slow-exiting child off to a 1-shot reaper thread.
    pub(crate) fn kill_async(&mut self) {
        if self.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        if let Some(pid) = self.child_pid {
            unsafe {
                libc::kill(-(pid as i32), libc::SIGHUP);
            }
        }
        if let Some(ref writer) = self.writer {
            writer.close();
        }
        if let Ok(mut g) = self.child.lock() {
            if let Some(mut ch) = g.take() {
                if !matches!(ch.try_wait(), Ok(Some(_))) {
                    let pid = self.child_pid;
                    let _ = thread::Builder::new()
                        .name("folk-pty-reap".to_string())
                        .spawn(move || Self::reap_child_tree(ch, pid));
                }
            }
        }
        if let Ok(mut st) = self.status.lock() {
            if matches!(*st, TerminalStatus::Running) {
                *st = TerminalStatus::Exited(None);
            }
        }
    }

    pub(crate) fn kill(&mut self) {
        if self.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        if let Some(pid) = self.child_pid {
            unsafe {
                libc::kill(-(pid as i32), libc::SIGHUP);
            }
        }
        if let Some(ref writer) = self.writer {
            writer.close();
        }
        if let Ok(mut g) = self.child.lock() {
            if let Some(ch) = g.take() {
                Self::reap_child_tree(ch, self.child_pid);
            }
        }
        if let Ok(mut st) = self.status.lock() {
            if matches!(*st, TerminalStatus::Running) {
                *st = TerminalStatus::Exited(None);
            }
        }
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        self.kill();
    }
}
