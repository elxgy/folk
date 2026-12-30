// Git status/commit/revert, background worktree scanning, and file/clipboard attachments.
use super::*;
use crate::gui::right_panel::{self, fetch_git_status};
use crate::gui::theme::{collapse_ws, truncate};
use folk::agent;
use folk::snapshots;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

impl FolkApp {
    pub(crate) fn request_git_refresh(&mut self, force: bool) {
        if self.no_project_active || crate::gui::persistence::is_scratch_workdir(&self.cfg.workdir) {
            self.git.status = None;
            return;
        }
        if self.git.pending {
            return;
        }
        if !force && Instant::now() < self.git.next_refresh {
            return;
        }
        self.git.pending = true;
        let wd = self.cfg.workdir.clone();
        let tx = self.git.tx.clone();
        let wake = self.wake.clone();
        thread::spawn(move || {
            let snap = fetch_git_status(&wd);
            let _ = tx.send(snap);
            wake.notify();
        });
    }

    pub(crate) fn open_commit_modal(&mut self) {
        self.commit.selected = self
            .git
            .status
            .as_ref()
            .filter(|g| g.workdir == self.cfg.workdir)
            .map(|g| g.changed.iter().map(|cf| cf.rel.clone()).collect())
            .unwrap_or_default();
        self.commit.open = true;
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
        let api_key =
            (!self.cfg.api_key.trim().is_empty()).then(|| self.cfg.api_key.trim().to_string());
        let tx = self.commit.draft_tx.clone();
        let wake = self.wake.clone();
        self.commit.draft_pending = true;
        thread::spawn(move || {
            let res = (|| -> Result<String, String> {
                let mut cmd = std::process::Command::new("git");
                cmd.env("GIT_OPTIONAL_LOCKS", "0")
                    .arg("-C")
                    .arg(&wd)
                    .args(["--literal-pathspecs", "diff", "HEAD", "--"]);
                for f in &files {
                    cmd.arg(f);
                }
                let (out, _) = folk::agent::bounded_output_truncated(
                    &mut cmd,
                    Duration::from_secs(8),
                    256 * 1024,
                )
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
            wake.notify();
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
        add.arg("-C")
            .arg(&self.cfg.workdir)
            .args(["--literal-pathspecs", "add", "-A", "--"]);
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
        commit
            .arg("-C")
            .arg(&self.cfg.workdir)
            .arg("--literal-pathspecs");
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
        let (root, relative, rel) = match validate_revert_path(&self.cfg.workdir, rel) {
            Ok(path) => path,
            Err(error) => {
                self.toast(&format!("Failed to revert file: {error}"), true);
                return;
            }
        };
        let mut snap_note = "";
        if let Some(sd) = self.cfg.session_dir.clone() {
            if snapshots::checkpoint(&self.cfg.workdir, &sd, &format!("before revert {rel}"))
                .is_ok()
            {
                snap_note = " (checkpoint saved)";
            }
        }
        if !revert_git_path(&root, &relative, status) {
            self.toast(&format!("Failed to revert {rel}"), true);
            return;
        }
        if self.open_file.as_ref().is_some_and(|fv| fv.rel == rel) {
            self.open_file = None;
        }
        self.request_git_refresh(true);
        self.toast(&format!("Reverted {rel}{snap_note}"), false);
    }

    pub(crate) fn migrate_pending_attachments(&mut self, sd: &Path) {
        let pending_root =
            std::env::temp_dir().join(format!("folk-pending-{}", std::process::id()));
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
                let old_saved = att.saved_path.clone();
                let _ = fs::remove_file(&old_saved);
                att.saved_path = dest.clone();
                if let Some(src) = self.composer.pending_attachment_sources.remove(&old_saved) {
                    self.composer.pending_attachment_sources.insert(dest, src);
                }
            }
        }
    }

    pub(crate) fn open_system_attach_picker(&mut self) {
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
        let wake = self.wake.clone();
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
                        wake.notify();
                    }
                }
            }
        });
    }

    pub(crate) fn attach_path(&mut self, path: &Path) {
        let target_dir = self.cfg.session_dir.clone().unwrap_or_else(|| {
            std::env::temp_dir().join(format!("folk-pending-{}", std::process::id()))
        });
        let path_owned = path.to_path_buf();
        let src_canon = fs::canonicalize(&path_owned).unwrap_or_else(|_| path_owned.clone());
        let tx = self.composer.attach_ready_tx.clone();
        let wake = self.wake.clone();
        thread::spawn(move || {
            let res = agent::prepare_file_attachment(&target_dir, &path_owned);
            let _ = tx.send((Some(src_canon), res));
            wake.notify();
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
                const CLIP_MAX_BYTES: usize = 20 * 1024 * 1024 + 1;
                let mut chunk = [0u8; 8192];
                loop {
                    match out.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if let Ok(mut g) = b.lock() {
                                let rem = CLIP_MAX_BYTES.saturating_sub(g.len());
                                g.extend_from_slice(&chunk[..n.min(rem)]);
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

    pub(crate) fn paste_image_bytes(&mut self, bytes: Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        let target_dir = self.cfg.session_dir.clone().unwrap_or_else(|| {
            std::env::temp_dir().join(format!("folk-pending-{}", std::process::id()))
        });
        self.composer.clipboard_paste_seq += 1;
        let next_idx = self.composer.clipboard_paste_seq;
        let tx = self.composer.attach_ready_tx.clone();
        let wake = self.wake.clone();
        thread::spawn(move || {
            let name = format!("clipboard-{next_idx}.png");
            let res = agent::save_image_bytes(&target_dir, &name, &bytes);
            let _ = tx.send((None, res));
            wake.notify();
        });
    }

    pub(crate) fn paste_clipboard_image(&mut self) {
        let target_dir = self.cfg.session_dir.clone().unwrap_or_else(|| {
            std::env::temp_dir().join(format!("folk-pending-{}", std::process::id()))
        });
        self.composer.clipboard_paste_seq += 1;
        let next_idx = self.composer.clipboard_paste_seq;
        let tx = self.composer.attach_ready_tx.clone();
        let wake = self.wake.clone();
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
            if let Some(t_bytes) =
                Self::run_clip_cmd_timeout("wl-paste", &["--list-types"], timeout)
            {
                let mime_list = String::from_utf8_lossy(&t_bytes);
                if let Some((mime, ext)) =
                    MIMES.iter().copied().find(|(m, _)| has_mime(&mime_list, m))
                {
                    if let Some(data) = Self::run_clip_cmd_timeout(
                        "wl-paste",
                        &["--no-newline", "--type", mime],
                        timeout,
                    ) {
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
                    if let Some((mime, ext)) =
                        MIMES.iter().copied().find(|(m, _)| has_mime(&mime_list, m))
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
            let _ = tx.send((None, res));
            wake.notify();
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
        let wake = self.wake.clone();
        thread::spawn(move || {
            let wts = right_panel::scan_session_worktrees(&sd_owned);
            let rcs = right_panel::scan_race_candidates(&sd_owned);
            let _ = tx.send((sd_owned, wts, rcs));
            wake.notify();
        });
    }
}

fn validate_revert_path(workdir: &Path, rel: &str) -> Result<(PathBuf, PathBuf, String), String> {
    let path = Path::new(rel);
    let mut relative = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(name) => relative.push(name),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err("Refusing to revert an invalid path".to_string());
            }
        }
    }
    if relative.as_os_str().is_empty() {
        return Err("Refusing to revert an invalid path".to_string());
    }

    let root = fs::canonicalize(workdir).map_err(|err| err.to_string())?;
    let target = root.join(&relative);
    let mut ancestor = target.parent();
    loop {
        let Some(path) = ancestor else {
            return Err("Refusing to revert a path outside the project".to_string());
        };
        match fs::canonicalize(path) {
            Ok(canonical) if canonical.starts_with(&root) => break,
            Ok(_) => return Err("Refusing to revert a path outside the project".to_string()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                ancestor = path.parent();
            }
            Err(err) => return Err(err.to_string()),
        }
    }

    Ok((
        root,
        relative.clone(),
        relative.to_string_lossy().into_owned(),
    ))
}

fn revert_git_path(root: &Path, relative: &Path, status: &str) -> bool {
    let git = || {
        let mut cmd = Command::new("git");
        cmd.arg("-C")
            .arg(root)
            .arg("--literal-pathspecs")
            .stdin(Stdio::null());
        cmd
    };
    let run_git = |args: &[&str]| {
        git()
            .args(args)
            .arg("--")
            .arg(relative)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    };

    match status {
        "?" => {
            let output = git()
                .args(["ls-files", "--others", "--exclude-standard", "-z", "--"])
                .arg(relative)
                .output();
            let relative_bytes = relative.to_string_lossy();
            let still_untracked = output.is_ok_and(|output| {
                output.status.success()
                    && output
                        .stdout
                        .split(|byte| *byte == 0)
                        .any(|record| record == relative_bytes.as_bytes())
            });
            let target = root.join(relative);
            still_untracked
                && fs::symlink_metadata(&target).is_ok_and(|metadata| {
                    metadata.file_type().is_file() || metadata.file_type().is_symlink()
                })
                && fs::remove_file(target).is_ok()
        }
        "A" if git()
            .args(["rev-parse", "--verify", "--quiet", "HEAD"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.code() == Some(1)) =>
        {
            run_git(&["rm", "--force"])
        }
        _ => run_git(&["restore", "--source=HEAD", "--staged", "--worktree"]),
    }
}

#[cfg(test)]
mod revert_tests {
    use super::{revert_git_path, validate_revert_path};
    use crate::gui::app::FolkApp;
    use crate::gui::persistence::TEST_SETTINGS_LOCK;
    use folk::agent::Config;
    use std::fs;
    use std::path::PathBuf;
    use std::process::{Command, Output};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_REPO: AtomicUsize = AtomicUsize::new(0);

    struct TestRepo(PathBuf);

    impl TestRepo {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "folk-revert-test-{}-{}",
                std::process::id(),
                NEXT_REPO.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            let repo = Self(path);
            let init = repo.git(&[
                "-c",
                "init.defaultBranch=main",
                "-c",
                "core.hooksPath=/dev/null",
                "init",
                "-q",
            ]);
            assert!(
                init.status.success(),
                "{}",
                String::from_utf8_lossy(&init.stderr)
            );
            let name = repo.git(&["config", "user.name", "Folk revert test"]);
            assert!(name.status.success());
            let email = repo.git(&["config", "user.email", "folk-revert@example.invalid"]);
            assert!(email.status.success());
            repo
        }

        fn git(&self, args: &[&str]) -> Output {
            Command::new("git")
                .arg("-C")
                .arg(&self.0)
                .args(args)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .output()
                .unwrap()
        }

        fn commit(&self) {
            let add = self.git(&["add", "--all"]);
            assert!(
                add.status.success(),
                "{}",
                String::from_utf8_lossy(&add.stderr)
            );
            let commit = self.git(&[
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--allow-empty",
                "-qm",
                "initial",
            ]);
            assert!(
                commit.status.success(),
                "{}",
                String::from_utf8_lossy(&commit.stderr)
            );
        }
    }

    impl Drop for TestRepo {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn target(repo: &TestRepo, rel: &str) -> (PathBuf, PathBuf) {
        let (root, path, _) = validate_revert_path(&repo.0, rel).unwrap();
        (root, path)
    }

    #[test]
    fn revert_uses_literal_paths_and_keeps_valid_filename_whitespace() {
        let repo = TestRepo::new();
        for (name, body) in [
            ("*.txt", "wildcard original"),
            ("alpha.txt", "adjacent original"),
            (" padded ", "space original"),
            ("version..bak", "dots original"),
        ] {
            fs::write(repo.0.join(name), body).unwrap();
        }
        repo.commit();

        fs::write(repo.0.join("*.txt"), "wildcard changed").unwrap();
        fs::write(repo.0.join("alpha.txt"), "adjacent changed").unwrap();
        fs::write(repo.0.join(" padded "), "space changed").unwrap();
        fs::write(repo.0.join("version..bak"), "dots changed").unwrap();

        let (root, path) = target(&repo, "*.txt");
        assert!(revert_git_path(&root, &path, "M"));
        let (root, path) = target(&repo, " padded ");
        assert!(revert_git_path(&root, &path, "M"));
        let (root, path) = target(&repo, "version..bak");
        assert!(revert_git_path(&root, &path, "M"));

        assert_eq!(
            fs::read_to_string(repo.0.join("*.txt")).unwrap(),
            "wildcard original"
        );
        assert_eq!(
            fs::read_to_string(repo.0.join("alpha.txt")).unwrap(),
            "adjacent changed"
        );
        assert_eq!(
            fs::read_to_string(repo.0.join(" padded ")).unwrap(),
            "space original"
        );
        assert_eq!(
            fs::read_to_string(repo.0.join("version..bak")).unwrap(),
            "dots original"
        );
    }

    #[cfg(unix)]
    #[test]
    fn reverting_untracked_symlink_removes_link_and_preserves_target() {
        use std::os::unix::fs::symlink;

        let repo = TestRepo::new();
        repo.commit();
        let external_dir = repo.0.with_extension("outside");
        fs::create_dir_all(&external_dir).unwrap();
        let external_file = external_dir.join("important.txt");
        fs::write(&external_file, "keep this").unwrap();
        symlink(&external_file, repo.0.join("linked-file")).unwrap();

        let (root, path) = target(&repo, "linked-file");
        assert!(revert_git_path(&root, &path, "?"));

        assert!(!repo.0.join("linked-file").exists());
        assert_eq!(fs::read_to_string(external_file).unwrap(), "keep this");
        fs::remove_dir_all(external_dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn rejects_paths_through_external_symlinked_parent() {
        use std::os::unix::fs::symlink;

        let repo = TestRepo::new();
        repo.commit();
        let external_dir = repo.0.with_extension("outside");
        fs::create_dir_all(&external_dir).unwrap();
        let external_file = external_dir.join("important.txt");
        fs::write(&external_file, "keep this").unwrap();
        symlink(&external_dir, repo.0.join("outside-link")).unwrap();

        assert!(validate_revert_path(&repo.0, "outside-link/important.txt").is_err());
        assert_eq!(fs::read_to_string(external_file).unwrap(), "keep this");
        fs::remove_dir_all(external_dir).unwrap();
    }

    #[test]
    fn reverts_staged_addition_in_repository_without_head() {
        let repo = TestRepo::new();
        let added = repo.0.join("first-file.txt");
        fs::write(&added, "new file").unwrap();
        let stage = repo.git(&["add", "--", "first-file.txt"]);
        assert!(
            stage.status.success(),
            "{}",
            String::from_utf8_lossy(&stage.stderr)
        );

        let (root, path) = target(&repo, "first-file.txt");
        assert!(revert_git_path(&root, &path, "A"));

        assert!(!added.exists());
        let status = repo.git(&["status", "--porcelain"]);
        assert!(status.status.success());
        assert!(String::from_utf8_lossy(&status.stdout).trim().is_empty());
    }

    #[test]
    fn reverting_a_stale_added_row_restores_the_committed_file() {
        let repo = TestRepo::new();
        let file = repo.0.join("added.txt");
        fs::write(&file, "now committed").unwrap();
        repo.commit();
        fs::write(&file, "unstaged after commit").unwrap();

        let (root, path) = target(&repo, "added.txt");
        assert!(revert_git_path(&root, &path, "A"));
        assert_eq!(fs::read_to_string(file).unwrap(), "now committed");
    }

    #[test]
    fn commit_only_stages_the_selected_wildcard_filename() {
        let _g = TEST_SETTINGS_LOCK
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        let repo = TestRepo::new();
        fs::write(repo.0.join("*.txt"), "wildcard original").unwrap();
        fs::write(repo.0.join("alpha.txt"), "adjacent original").unwrap();
        repo.commit();
        fs::write(repo.0.join("*.txt"), "wildcard changed").unwrap();
        fs::write(repo.0.join("alpha.txt"), "adjacent changed").unwrap();

        let mut cfg = Config::default();
        cfg.workdir = repo.0.clone();
        let mut app = FolkApp::new(cfg);
        app.commit.message = "Update literal wildcard file".to_string();
        app.commit.selected.insert("*.txt".to_string());
        app.execute_git_commit();

        let show = Command::new("git")
            .arg("-C")
            .arg(&repo.0)
            .args(["--literal-pathspecs", "show", "HEAD:*.txt"])
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert!(
            show.status.success(),
            "{}",
            String::from_utf8_lossy(&show.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&show.stdout), "wildcard changed");
        assert_eq!(
            fs::read_to_string(repo.0.join("alpha.txt")).unwrap(),
            "adjacent changed"
        );
        let status = repo.git(&["status", "--porcelain"]);
        assert_eq!(
            String::from_utf8_lossy(&status.stdout).trim_end(),
            " M alpha.txt"
        );
    }

    #[test]
    fn untracked_directories_and_paths_staged_after_preview_are_preserved() {
        let repo = TestRepo::new();
        repo.commit();
        let staged = repo.0.join("staged-after-preview.txt");
        fs::write(&staged, "keep staged file").unwrap();
        let stage = repo.git(&["add", "--", "staged-after-preview.txt"]);
        assert!(stage.status.success());

        let (root, path) = target(&repo, "staged-after-preview.txt");
        assert!(!revert_git_path(&root, &path, "?"));
        assert_eq!(fs::read_to_string(staged).unwrap(), "keep staged file");

        fs::create_dir_all(repo.0.join("untracked/subdir")).unwrap();
        fs::write(repo.0.join("untracked/subdir/file"), "keep directory").unwrap();
        let (root, path) = target(&repo, "untracked");
        assert!(!revert_git_path(&root, &path, "?"));
        assert_eq!(
            fs::read_to_string(repo.0.join("untracked/subdir/file")).unwrap(),
            "keep directory"
        );
    }

    #[test]
    fn invalid_relative_paths_are_rejected() {
        let repo = TestRepo::new();
        for path in ["", "../outside", "nested/../../outside", "/etc/passwd", "."] {
            assert!(
                validate_revert_path(&repo.0, path).is_err(),
                "accepted unsafe path {path:?}"
            );
        }
    }
}
