// Git status/commit/revert, background worktree scanning, and file/clipboard attachments.
use super::*;
use crate::gui::right_panel::{self, fetch_git_status};
use crate::gui::theme::{collapse_ws, truncate};
use folk::agent;
use folk::snapshots;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

impl FolkApp {
    pub(crate) fn request_git_refresh(&mut self, force: bool) {
        if self.git.pending {
            return;
        }
        if !force && Instant::now() < self.git.next_refresh {
            return;
        }
        self.git.pending = true;
        let wd = self.cfg.workdir.clone();
        let tx = self.git.tx.clone();
        let ctx_opt = self.egui_ctx.clone();
        thread::spawn(move || {
            let snap = fetch_git_status(&wd);
            let _ = tx.send(snap);
            if let Some(c) = ctx_opt {
                c.request_repaint();
            }
        });
    }


    pub(crate) fn open_commit_modal(&mut self) {
        self.commit.selected = self
            .git.status
            .as_ref()
            .filter(|g| g.workdir == self.cfg.workdir)
            .map(|g| g.changed.iter().map(|cf| cf.rel.clone()).collect())
            .unwrap_or_default();
        self.commit.open = true;
        self.commit.focus = true;
    }

    pub(crate) fn draft_commit_message(&mut self) {
        if self.commit.draft_pending {
            return;
        }
        let wd = self.cfg.workdir.clone();
        let files: Vec<String> = self.commit.selected.iter().cloned().collect();
        if files.is_empty() {
            return;
        }
        let base_url = self.cfg.base_url.clone();
        let model = self.cfg.model.clone();
        let api_key = (!self.cfg.api_key.trim().is_empty()).then(|| self.cfg.api_key.trim().to_string());
        let tx = self.commit.draft_tx.clone();
        let ctx_opt = self.egui_ctx.clone();
        self.commit.draft_pending = true;
        thread::spawn(move || {
            let res = (|| -> Result<String, String> {
                let mut cmd = std::process::Command::new("git");
                cmd.arg("-C").arg(&wd).args(["diff", "HEAD", "--"]);
                for f in &files {
                    cmd.arg(f);
                }
                let out = cmd
                    .stdin(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .output()
                    .map_err(|e| format!("git diff failed: {e}"))?;
                let mut diff = String::from_utf8_lossy(&out.stdout).to_string();
                if diff.trim().is_empty() {
                    diff = format!("Changed files: {}", files.join(", "));
                } else if diff.chars().count() > 8000 {
                    diff = diff.chars().take(8000).collect();
                }
                let client = folk::http::parse_base_url(&base_url)?.with_api_key(api_key);
                let body = folk::json::Value::obj(vec![
                    ("model".into(), folk::json::Value::str(model)),
                    ("temperature".into(), folk::json::Value::num(0.2)),
                    ("max_tokens".into(), folk::json::Value::num(128.0)),
                    ("reasoning_effort".into(), folk::json::Value::str("low")),
                    (
                        "messages".into(),
                        folk::json::Value::arr(vec![
                            folk::json::Value::obj(vec![
                                ("role".into(), folk::json::Value::str("system")),
                                (
                                    "content".into(),
                                    folk::json::Value::str(
                                        "Write one concise imperative git commit subject line (max 72 chars). Output only the subject line.",
                                    ),
                                ),
                            ]),
                            folk::json::Value::obj(vec![
                                ("role".into(), folk::json::Value::str("user")),
                                ("content".into(), folk::json::Value::str(diff)),
                            ]),
                        ]),
                    ),
                ]);
                let (status, bytes) =
                    client.post_timeout("/chat/completions", &body, Duration::from_secs(30))?;
                if status != 200 {
                    return Err(format!("HTTP {status}"));
                }
                let text = String::from_utf8_lossy(&bytes);
                let v = folk::json::parse(&text)?;
                let raw = v
                    .get("choices")
                    .and_then(|c| c.as_arr())
                    .and_then(|a| a.first())
                    .and_then(|c| c.get("message"))
                    .and_then(|m| m.get_str("content"))
                    .unwrap_or("")
                    .trim();
                let cleaned = raw
                    .lines()
                    .find(|l| !l.trim().is_empty() && !l.trim().starts_with("```"))
                    .unwrap_or("")
                    .trim()
                    .trim_matches('"')
                    .trim_matches('`')
                    .to_string();
                if cleaned.is_empty() {
                    Err("Model returned an empty commit message".to_string())
                } else {
                    Ok(cleaned)
                }
            })();
            let _ = tx.send(res);
            if let Some(c) = ctx_opt {
                c.request_repaint();
            }
        });
    }

    pub(crate) fn execute_git_commit(&mut self) {
        let msg = self.commit.message.trim().to_string();
        if msg.is_empty() {
            self.toast("Enter a commit message", true);
            return;
        }
        let files: Vec<String> = self.commit.selected.iter().cloned().collect();
        if files.is_empty() {
            self.toast("Select at least one file to commit", true);
            return;
        }
        let mut add = std::process::Command::new("git");
        add.arg("-C").arg(&self.cfg.workdir).args(["add", "-A", "--"]);
        for f in &files {
            add.arg(f);
        }
        let add_ok = add
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !add_ok {
            self.toast("git add failed", true);
            return;
        }
        let mut commit = std::process::Command::new("git");
        commit.arg("-C").arg(&self.cfg.workdir);
        if self.commit.unsigned {
            commit.args(["-c", "commit.gpgsign=false", "commit", "--no-gpg-sign"]);
        } else {
            commit.arg("commit");
        }
        commit.args(["--only", "-m", &msg, "--"]);
        for f in &files {
            commit.arg(f);
        }
        match commit.stdin(std::process::Stdio::null()).output() {
            Ok(out) if out.status.success() => {
                let hash = std::process::Command::new("git")
                    .arg("-C")
                    .arg(&self.cfg.workdir)
                    .args(["rev-parse", "--short", "HEAD"])
                    .stdin(std::process::Stdio::null())
                    .output()
                    .ok()
                    .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                    .unwrap_or_default();
                self.commit.open = false;
                self.commit.message.clear();
                self.commit.selected.clear();
                self.git.session_artifacts_cache = None;
                self.request_git_refresh(true);
                let note = if hash.is_empty() {
                    "Committed changes".to_string()
                } else {
                    format!("Committed {hash}")
                };
                self.toast(&note, false);
            }
            Ok(out) => {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                self.toast(
                    &format!("Commit failed: {}", truncate(&collapse_ws(&err), 120)),
                    true,
                );
            }
            Err(e) => self.toast(&format!("Commit failed: {e}"), true),
        }
    }

    pub(crate) fn revert_changed_file(&mut self, rel: &str, status: &str) {
        let rel_trim = rel.trim();
        let p = Path::new(rel_trim);
        if rel_trim.is_empty() || p.is_absolute() || rel_trim.contains("..") {
            self.toast("Refusing to revert invalid path", true);
            return;
        }
        let mut snap_note = "";
        if let Some(sd) = self.cfg.session_dir.clone() {
            if snapshots::checkpoint(&self.cfg.workdir, &sd, &format!("before revert {rel_trim}")).is_ok() {
                snap_note = " (checkpoint saved)";
            }
        }
        let ok = if status == "?" {
            let root = fs::canonicalize(&self.cfg.workdir).unwrap_or_else(|_| self.cfg.workdir.clone());
            let target = root.join(p);
            match fs::canonicalize(&target) {
                Ok(c) if c.starts_with(&root) && c.is_file() => fs::remove_file(c).is_ok(),
                Ok(c) if c.starts_with(&root) && c.is_dir() => fs::remove_dir_all(c).is_ok(),
                _ => false,
            }
        } else {
            let _ = std::process::Command::new("git")
                .arg("-C")
                .arg(&self.cfg.workdir)
                .args(["reset", "HEAD", "--", rel_trim])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
            let checkout = std::process::Command::new("git")
                .arg("-C")
                .arg(&self.cfg.workdir)
                .args(["checkout", "HEAD", "--", rel_trim])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if checkout {
                true
            } else if status == "A" {
                let target = self.cfg.workdir.join(p);
                !target.exists() || fs::remove_file(target).is_ok()
            } else {
                false
            }
        };
        if ok {
            if self.open_file.as_ref().map(|fv| fv.rel == rel_trim).unwrap_or(false) {
                self.open_file = None;
            }
            self.request_git_refresh(true);
            self.toast(&format!("Reverted {rel_trim}{snap_note}"), false);
        } else {
            self.toast(&format!("Failed to revert {rel_trim}"), true);
        }
    }

    pub(crate) fn migrate_pending_attachments(&mut self, sd: &Path) {
        let pending_root = std::env::temp_dir().join(format!("folk-pending-{}", std::process::id()));
        if self.composer.pending_attachments.is_empty() {
            return;
        }
        let dest_dir = sd.join("attachments");
        for att in &mut self.composer.pending_attachments {
            if !att.saved_path.starts_with(&pending_root) {
                continue;
            }
            let Some(fname) = att.saved_path.file_name().map(|s| s.to_os_string()) else {
                continue;
            };
            if fs::create_dir_all(&dest_dir).is_err() {
                continue;
            }
            let dest = dest_dir.join(fname);
            if fs::copy(&att.saved_path, &dest).is_ok() {
                let _ = fs::remove_file(&att.saved_path);
                att.saved_path = dest;
            }
        }
    }

    pub(crate) fn open_attach_picker(&mut self) {
        let picker = if agent::command_exists("zenity") {
            "zenity"
        } else if agent::command_exists("kdialog") {
            "kdialog"
        } else if agent::command_exists("yad") {
            "yad"
        } else {
            self.toast(
                "Install zenity, kdialog, or yad to pick files (or drag & drop / Ctrl+V)",
                true,
            );
            return;
        };
        let tx = self.composer.attach_tx.clone();
        let cwd = self.cfg.workdir.clone();
        let ctx_opt = self.egui_ctx.clone();
        thread::spawn(move || {
            let mut cmd = std::process::Command::new(picker);
            match picker {
                "kdialog" => {
                    cmd.args(["--getopenfilename"])
                        .arg(&cwd)
                        .args(["--multiple", "--separate-output"]);
                }
                "yad" => {
                    cmd.args([
                        "--file",
                        "--multiple",
                        "--separator=\n",
                        "--title=Attach files or images",
                    ])
                    .current_dir(&cwd);
                }
                _ => {
                    cmd.args([
                        "--file-selection",
                        "--multiple",
                        "--separator=\n",
                        "--title=Attach files or images",
                    ])
                    .current_dir(&cwd);
                }
            }
            let out = cmd
                .stdin(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .output();
            if let Ok(o) = out {
                if o.status.success() {
                    let paths: Vec<PathBuf> = String::from_utf8_lossy(&o.stdout)
                        .lines()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(PathBuf::from)
                        .collect();
                    if !paths.is_empty() {
                        let _ = tx.send(paths);
                        if let Some(c) = ctx_opt {
                            c.request_repaint();
                        }
                    }
                }
            }
        });
    }

    pub(crate) fn attach_path(&mut self, path: &Path) {
        let target_dir = self
            .cfg
            .session_dir
            .clone()
            .unwrap_or_else(|| std::env::temp_dir().join(format!("folk-pending-{}", std::process::id())));
        let path_owned = path.to_path_buf();
        let tx = self.composer.attach_ready_tx.clone();
        let ctx_opt = self.egui_ctx.clone();
        thread::spawn(move || {
            let res = agent::prepare_file_attachment(&target_dir, &path_owned);
            let _ = tx.send(res);
            if let Some(c) = ctx_opt {
                c.request_repaint();
            }
        });
    }

    fn run_clip_cmd_timeout(bin: &str, args: &[&str], timeout: Duration) -> Option<Vec<u8>> {
        use std::io::Read;
        #[cfg(unix)]
        use std::os::unix::process::CommandExt;
        #[cfg(unix)]
        extern "C" {
            fn kill(pid: i32, sig: i32) -> i32;
        }
        let mut cmd = std::process::Command::new(bin);
        cmd.args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());
        #[cfg(unix)]
        cmd.process_group(0);
        let mut child = cmd.spawn().ok()?;
        let buf = Arc::new(Mutex::new(Vec::new()));
        let b = buf.clone();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        if let Some(mut out) = child.stdout.take() {
            thread::spawn(move || {
                let mut chunk = [0u8; 8192];
                loop {
                    match out.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if let Ok(mut g) = b.lock() {
                                g.extend_from_slice(&chunk[..n]);
                            }
                        }
                    }
                }
                let _ = done_tx.send(());
            });
        }
        let start = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(st)) => break st,
                Ok(None) => {
                    if start.elapsed() >= timeout {
                        #[cfg(unix)]
                        unsafe {
                            kill(-(child.id() as i32), 9);
                        }
                        let _ = child.kill();
                        let _ = child.wait();
                        return None;
                    }
                    thread::sleep(Duration::from_millis(20));
                }
                Err(_) => return None,
            }
        };
        let _ = done_rx.recv_timeout(Duration::from_millis(500));
        if !status.success() {
            return None;
        }
        buf.lock().ok().map(|g| g.clone()).filter(|v| !v.is_empty())
    }

    pub(crate) fn paste_color_image(&mut self, img: Arc<egui::ColorImage>) {
        let [w, h] = img.resolution();
        if w == 0 || h == 0 {
            return;
        }
        let target_dir = self
            .cfg
            .session_dir
            .clone()
            .unwrap_or_else(|| {
                std::env::temp_dir().join(format!("folk-pending-{}", std::process::id()))
            });
        self.composer.clipboard_paste_seq += 1;
        let next_idx = self.composer.clipboard_paste_seq;
        let tx = self.composer.attach_ready_tx.clone();
        let ctx_opt = self.egui_ctx.clone();
        thread::spawn(move || {
            let mut rgba = Vec::with_capacity(w.saturating_mul(h).saturating_mul(4));
            for px in img.pixels().iter() {
                rgba.extend_from_slice(&px.to_srgba_unmultiplied());
            }
            let res = match image::RgbaImage::from_raw(w as u32, h as u32, rgba) {
                Some(buf) => {
                    let mut png_bytes = Vec::new();
                    let mut cursor = std::io::Cursor::new(&mut png_bytes);
                    match buf.write_to(&mut cursor, image::ImageFormat::Png) {
                        Ok(()) => {
                            let name = format!("clipboard-{next_idx}.png");
                            agent::save_image_bytes(&target_dir, &name, &png_bytes)
                        }
                        Err(e) => Err(format!("cannot encode pasted image: {e}")),
                    }
                }
                None => Err("invalid pasted image dimensions".to_string()),
            };
            let _ = tx.send(res);
            if let Some(c) = ctx_opt {
                c.request_repaint();
            }
        });
    }

    pub(crate) fn paste_clipboard_image(&mut self) {
        let target_dir = self
            .cfg
            .session_dir
            .clone()
            .unwrap_or_else(|| std::env::temp_dir().join(format!("folk-pending-{}", std::process::id())));
        self.composer.clipboard_paste_seq += 1;
        let next_idx = self.composer.clipboard_paste_seq;
        let tx = self.composer.attach_ready_tx.clone();
        let ctx_opt = self.egui_ctx.clone();
        thread::spawn(move || {
            const MIMES: [(&str, &str); 4] = [
                ("image/png", "png"),
                ("image/jpeg", "jpg"),
                ("image/webp", "webp"),
                ("image/gif", "gif"),
            ];
            let has_mime = |list: &str, wanted: &str| {
                list.lines().any(|l| {
                    l.split(';')
                        .next()
                        .unwrap_or("")
                        .trim()
                        .eq_ignore_ascii_case(wanted)
                })
            };
            let timeout = Duration::from_secs(3);
            let mut read_img: Option<(&'static str, Vec<u8>)> = None;
            if let Some(t_bytes) = Self::run_clip_cmd_timeout("wl-paste", &["--list-types"], timeout) {
                let mime_list = String::from_utf8_lossy(&t_bytes);
                if let Some((mime, ext)) = MIMES
                    .iter()
                    .copied()
                    .find(|(m, _)| has_mime(&mime_list, m))
                {
                    if let Some(data) =
                        Self::run_clip_cmd_timeout("wl-paste", &["--no-newline", "--type", mime], timeout)
                    {
                        read_img = Some((ext, data));
                    }
                }
            }
            if read_img.is_none() {
                if let Some(t_bytes) = Self::run_clip_cmd_timeout(
                    "xclip",
                    &["-selection", "clipboard", "-t", "TARGETS", "-o"],
                    timeout,
                ) {
                    let mime_list = String::from_utf8_lossy(&t_bytes);
                    if let Some((mime, ext)) = MIMES
                        .iter()
                        .copied()
                        .find(|(m, _)| has_mime(&mime_list, m))
                    {
                        if let Some(data) = Self::run_clip_cmd_timeout(
                            "xclip",
                            &["-selection", "clipboard", "-t", mime, "-o"],
                            timeout,
                        ) {
                            read_img = Some((ext, data));
                        }
                    }
                }
            }
            let Some((ext, bytes)) = read_img else { return };
            let name = format!("clipboard-{next_idx}.{ext}");
            let res = agent::save_image_bytes(&target_dir, &name, &bytes);
            let _ = tx.send(res);
            if let Some(c) = ctx_opt {
                c.request_repaint();
            }
        });
    }

    pub(crate) fn request_worktrees_refresh(&mut self, sd: &Path, force: bool) {
        if self.git.worktree_pending {
            return;
        }
        let stale = force
            || match &self.git.session_artifacts_cache {
                Some((cached_sd, at, _, _)) => {
                    cached_sd != sd || at.elapsed() > Duration::from_secs(4)
                }
                None => true,
            };
        if !stale {
            return;
        }
        self.git.worktree_pending = true;
        let sd_owned = sd.to_path_buf();
        let tx = self.git.worktree_tx.clone();
        let ctx_opt = self.egui_ctx.clone();
        thread::spawn(move || {
            let wts = right_panel::scan_session_worktrees(&sd_owned);
            let rcs = right_panel::scan_race_candidates(&sd_owned);
            let _ = tx.send((sd_owned, wts, rcs));
            if let Some(c) = ctx_opt {
                c.request_repaint();
            }
        });
    }
}
