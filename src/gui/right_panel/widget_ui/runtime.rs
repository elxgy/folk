use super::render::{self, Action};
use crate::gui::right_panel::widgets::WidgetAction;
use crate::gui::theme::*;
use eframe::egui::{self, RichText};
use folk::agent::{
    self, is_global_widget, resolve_widget_asset_file, validate_widget_view,
};
use folk::json::{self, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

const MAX_WIDGET_BYTES: usize = 96 * 1024;
const MAX_RUNNING_PROVIDERS: usize = 4;
const LAYOUT_CHECK_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Clone, PartialEq, Eq, Hash)]
struct ProviderKey {
    id: String,
    /// `Some(workdir)` for project-scoped widgets; `None` for global widgets so live data and
    /// user enablement persist seamlessly across project switches.
    scope_dir: Option<PathBuf>,
    command: String,
}

impl ProviderKey {
    fn new(workdir: &Path, widget: &Value) -> Option<Self> {
        let command = widget.get_str("cmd")?.trim();
        if command.is_empty() {
            return None;
        }
        let scope_dir = (!is_global_widget(widget)).then(|| workdir.to_path_buf());
        Some(Self {
            id: widget.get_str("id")?.to_string(),
            scope_dir,
            command: command.to_string(),
        })
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct AssetKey {
    workdir: PathBuf,
    is_global: bool,
    file: String,
}

impl AssetKey {
    fn new(workdir: &Path, is_global: bool, file: &str) -> Self {
        Self {
            workdir: workdir.to_path_buf(),
            is_global,
            file: file.to_string(),
        }
    }
}

struct Provider {
    enabled: bool,
    refresh_requested: bool,
    updated: Option<Instant>,
    data: Value,
    error: Option<String>,
}

struct LayoutFile {
    checked: Instant,
    modified: Option<SystemTime>,
    length: u64,
    path: PathBuf,
    view: Result<Value, String>,
}

struct SvgAsset {
    checked: Instant,
    modified: Option<SystemTime>,
    length: u64,
    path: PathBuf,
    content: Option<String>,
}

type ProviderResult = (ProviderKey, Result<Value, String>);

pub(crate) struct NativeWidgets {
    providers: HashMap<ProviderKey, Provider>,
    running: HashSet<ProviderKey>,
    layout_files: HashMap<AssetKey, LayoutFile>,
    svg_files: HashMap<AssetKey, SvgAsset>,
    tx: Sender<ProviderResult>,
    rx: Receiver<ProviderResult>,
}

impl Default for NativeWidgets {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            providers: HashMap::new(),
            running: HashSet::new(),
            layout_files: HashMap::new(),
            svg_files: HashMap::new(),
            tx,
            rx,
        }
    }
}

impl NativeWidgets {
    pub(in crate::gui::right_panel) fn drain(&mut self, widgets: &[Value]) {
        self.providers.retain(|key, _| {
            widgets.iter().any(|widget| {
                widget.get_str("kind") == Some("ui")
                    && widget.get_str("id") == Some(key.id.as_str())
                    && widget.get_str("cmd").map(str::trim) == Some(key.command.as_str())
                    && is_global_widget(widget) == key.scope_dir.is_none()
            })
        });
        while let Ok((key, result)) = self.rx.try_recv() {
            self.running.remove(&key);
            if let Some(provider) = self
                .providers
                .get_mut(&key)
                .filter(|provider| provider.enabled)
            {
                provider.updated = Some(Instant::now());
                match result {
                    Ok(data) => {
                        provider.data = data;
                        provider.error = None;
                    }
                    Err(error) => provider.error = Some(error),
                }
            }
        }
    }

    pub(in crate::gui::right_panel) fn enabled(&self, workdir: &Path, widget: &Value) -> bool {
        ProviderKey::new(workdir, widget)
            .and_then(|key| self.providers.get(&key))
            .is_some_and(|provider| provider.enabled)
    }

    pub(in crate::gui::right_panel) fn pause(&mut self, workdir: &Path, widget: &Value) {
        if let Some(provider) =
            ProviderKey::new(workdir, widget).and_then(|key| self.providers.get_mut(&key))
        {
            provider.enabled = false;
            provider.refresh_requested = false;
        }
    }

    pub(in crate::gui::right_panel) fn refresh(
        &mut self,
        ctx: &egui::Context,
        workdir: &Path,
        widget: &Value,
    ) {
        if let Some(key) = ProviderKey::new(workdir, widget) {
            if let Some(provider) = self
                .providers
                .get_mut(&key)
                .filter(|provider| provider.enabled)
            {
                if !self.running.contains(&key) {
                    provider.refresh_requested = true;
                    self.tick(ctx, workdir, &key, interval(widget));
                }
            }
        }
    }

    pub(in crate::gui::right_panel) fn show(
        &mut self,
        ui: &mut egui::Ui,
        workdir: &Path,
        widget: &Value,
    ) -> Option<WidgetAction> {
        let is_global = is_global_widget(widget);
        let file = widget.get_str("file").filter(|file| !file.is_empty());
        if let Some(file) = file {
            self.check_layout_file(ui.ctx(), workdir, is_global, file);
        }
        let lookup = file.map(|file| AssetKey::new(workdir, is_global, file));
        let view = match lookup.as_ref().and_then(|key| self.layout_files.get(key)) {
            Some(entry) => match &entry.view {
                Ok(view) => view.clone(),
                Err(error) => {
                    status(ui, error, true);
                    return None;
                }
            },
            None => widget.get("view")?.clone(),
        };
        if lookup.is_none() {
            if let Err(error) = validate_widget_view(&view) {
                status(ui, &error, true);
                return None;
            }
        }

        let key = ProviderKey::new(workdir, widget);
        let data = key
            .as_ref()
            .and_then(|key| self.providers.get(key))
            .map(|provider| provider.data.clone())
            .unwrap_or(Value::Null);
        let ctx = ui.ctx().clone();
        let mut load_svg = |svg_rel: &str| self.load_svg_file(&ctx, workdir, is_global, svg_rel);
        let action = render::render(ui, &view, &data, true, &mut load_svg);
        let provider = key.as_ref().and_then(|key| self.providers.get(key));
        if let Some(key) = key {
            ui.add_space(6.0);
            let enabled = provider.is_some_and(|provider| provider.enabled);
            let running = self.running.contains(&key);
            if enabled {
                if let Some(error) = provider.and_then(|provider| provider.error.as_deref()) {
                    status(ui, error, true);
                } else if provider.is_some_and(|provider| provider.updated.is_none()) {
                    status(
                        ui,
                        if running {
                            "Loading data…"
                        } else {
                            "Waiting for data…"
                        },
                        false,
                    );
                }
                if matches!(action, Some(Action::Refresh)) && !running {
                    if let Some(provider) = self.providers.get_mut(&key) {
                        provider.refresh_requested = true;
                    }
                }
            } else {
                let label = if provider.is_some() {
                    "Resume data"
                } else {
                    "Run data command"
                };
                if render::ghost_button(ui, label, Some(&key.command)) {
                    let provider = self
                        .providers
                        .entry(key.clone())
                        .or_insert_with(empty_provider);
                    provider.enabled = true;
                    provider.refresh_requested = true;
                    provider.error = None;
                }
            }
            self.tick(ui.ctx(), workdir, &key, interval(widget));
        }

        match action? {
            Action::Refresh => None,
            Action::Url(url) if web_url(&url) => Some(WidgetAction::OpenUrl(url)),
            Action::Url(_) => Some(WidgetAction::Error("Use an HTTP or HTTPS link".into())),
            Action::File(file, line) => match workspace_file(workdir, is_global, &file) {
                Ok(path) => Some(WidgetAction::OpenFile(path, file, line)),
                Err(error) => Some(WidgetAction::Error(error)),
            },
            Action::Compose(text) => Some(WidgetAction::Compose(text)),
        }
    }

    fn load_svg_file(
        &mut self,
        ctx: &egui::Context,
        workdir: &Path,
        is_global: bool,
        file: &str,
    ) -> Option<String> {
        let lookup = AssetKey::new(workdir, is_global, file);
        if let Some(entry) = self.svg_files.get(&lookup) {
            if let Some(wait) = LAYOUT_CHECK_INTERVAL
                .checked_sub(entry.checked.elapsed())
                .filter(|w| !w.is_zero())
            {
                ctx.request_repaint_after(wait);
                return entry.content.clone();
            }
        }
        let checked = Instant::now();
        let loaded = workspace_file(workdir, is_global, file)
            .ok()
            .and_then(|path| {
                let meta = fs::metadata(&path).ok()?;
                Some((path, meta.modified().ok(), meta.len()))
            });
        let next = match loaded {
            Some((path, modified, length)) => {
                if let Some(prev) = self.svg_files.get_mut(&lookup) {
                    if prev.path == path && prev.modified == modified && modified.is_some() && prev.length == length {
                        prev.checked = checked;
                        return prev.content.clone();
                    }
                }
                let content = fs::File::open(&path).ok().and_then(|f| {
                    let mut raw = String::new();
                    f.take((24 * 1024 + 1) as u64).read_to_string(&mut raw).ok()?;
                    (raw.len() <= 24 * 1024).then_some(raw)
                });
                SvgAsset {
                    checked,
                    modified,
                    length,
                    path,
                    content,
                }
            }
            None => SvgAsset {
                checked,
                modified: None,
                length: 0,
                path: workdir.join(file),
                content: None,
            },
        };
        let ret = next.content.clone();
        if self.svg_files.len() >= 64 && !self.svg_files.contains_key(&lookup) {
            self.svg_files.clear();
        }
        self.svg_files.insert(lookup, next);
        ret
    }

    fn tick(
        &mut self,
        ctx: &egui::Context,
        workdir: &Path,
        key: &ProviderKey,
        interval: Duration,
    ) {
        let Some(provider) = self
            .providers
            .get_mut(key)
            .filter(|provider| provider.enabled)
        else {
            return;
        };
        if self.running.contains(key) {
            return;
        }
        if !provider.refresh_requested {
            if interval.is_zero() {
                return;
            }
            if let Some(updated) = provider.updated {
                if let Some(wait) = interval
                    .checked_sub(updated.elapsed())
                    .filter(|wait| !wait.is_zero())
                {
                    ctx.request_repaint_after(wait);
                    return;
                }
            }
        }
        if self.running.len() >= MAX_RUNNING_PROVIDERS {
            return;
        }
        provider.refresh_requested = false;
        self.running.insert(key.clone());
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        let run_dir = command_workdir(workdir, key.scope_dir.is_none(), &key.command);
        let workspace = workdir.to_path_buf();
        let key = key.clone();
        thread::spawn(move || {
            let data = run_data_command(&run_dir, &workspace, &key.command);
            let _ = tx.send((key, data));
            ctx.request_repaint();
        });
    }

    pub(in crate::gui) fn file_preview(
        &mut self,
        ctx: &egui::Context,
        workdir: &Path,
        is_global: bool,
        file: &str,
    ) -> Option<&Value> {
        if !file.ends_with(".json") {
            return None;
        }
        self.check_layout_file(ctx, workdir, is_global, file);
        self.layout_files
            .get(&AssetKey::new(workdir, is_global, file))?
            .view
            .as_ref()
            .ok()
    }

    fn check_layout_file(
        &mut self,
        ctx: &egui::Context,
        workdir: &Path,
        is_global: bool,
        file: &str,
    ) {
        let lookup = AssetKey::new(workdir, is_global, file);
        if let Some(wait) = self
            .layout_files
            .get(&lookup)
            .and_then(|entry| LAYOUT_CHECK_INTERVAL.checked_sub(entry.checked.elapsed()))
            .filter(|wait| !wait.is_zero())
        {
            ctx.request_repaint_after(wait);
            return;
        }
        ctx.request_repaint_after(LAYOUT_CHECK_INTERVAL);
        let checked = Instant::now();
        let result = workspace_file(workdir, is_global, file).and_then(|path| {
            let meta = fs::metadata(&path).map_err(|err| err.to_string())?;
            Ok((path, meta.modified().ok(), meta.len()))
        });
        let next = match result {
            Ok((path, modified, length)) => {
                if let Some(previous) = self.layout_files.get_mut(&lookup) {
                    if previous.path == path
                        && previous.modified == modified
                        && modified.is_some()
                        && previous.length == length
                    {
                        previous.checked = checked;
                        return;
                    }
                }
                let view = read_layout(&path);
                LayoutFile {
                    path,
                    checked,
                    modified,
                    length,
                    view,
                }
            }
            Err(error) => LayoutFile {
                checked,
                view: Err(error),
                modified: None,
                path: workdir.join(file),
                length: 0,
            },
        };
        if self.layout_files.len() >= 128 && !self.layout_files.contains_key(&lookup) {
            if let Some(oldest) = self
                .layout_files
                .iter()
                .min_by_key(|(_, entry)| entry.checked)
                .map(|(path, _)| path.clone())
            {
                self.layout_files.remove(&oldest);
            }
        }
        self.layout_files.insert(lookup, next);
    }
}

fn empty_provider() -> Provider {
    Provider {
        enabled: false,
        refresh_requested: false,
        updated: None,
        data: Value::Null,
        error: None,
    }
}

fn interval(widget: &Value) -> Duration {
    Duration::from_secs(
        widget
            .get_num("refresh_secs")
            .unwrap_or(0.0)
            .clamp(0.0, 3600.0) as u64,
    )
}

fn status(ui: &mut egui::Ui, text: &str, error: bool) {
    let shown = truncate(text, 200);
    ui.add(
        egui::Label::new(RichText::new(shown).font(f(T_CAPTION)).color(if error {
            theme().red
        } else {
            theme().muted
        }))
        .wrap(),
    )
    .on_hover_text(text);
}

pub(in crate::gui::right_panel) fn workspace_file(
    workdir: &Path,
    is_global: bool,
    file: &str,
) -> Result<PathBuf, String> {
    resolve_widget_asset_file(workdir, is_global, file)
}

fn read_layout(path: &Path) -> Result<Value, String> {
    let file = fs::File::open(path).map_err(|err| err.to_string())?;
    let mut raw = String::new();
    file.take((MAX_WIDGET_BYTES + 1) as u64)
        .read_to_string(&mut raw)
        .map_err(|err| err.to_string())?;
    if raw.len() > MAX_WIDGET_BYTES {
        return Err("Widget layout exceeds 96 KiB".to_string());
    }
    let view = json::parse(&raw).map_err(|err| format!("Layout JSON: {err}"))?;
    validate_widget_view(&view)?;
    Ok(view)
}

pub(in crate::gui) fn workspace_layout(
    workdir: &Path,
    is_global: bool,
    file: &str,
) -> Result<Value, String> {
    read_layout(&workspace_file(workdir, is_global, file)?)
}

/// Resolve the working directory for running a widget's shell command.
/// Global commands referencing `.folk/widgets/...` run from the parent of `~/.folk`
/// (typically `$HOME`) when the active workspace does not have its own `.folk/widgets`.
pub(in crate::gui) fn command_workdir(
    workdir: &Path,
    is_global: bool,
    command: &str,
) -> PathBuf {
    if !is_global {
        return workdir.to_path_buf();
    }
    if command.contains(".folk/widgets") && !workdir.join(".folk/widgets").exists() {
        let home = agent::folk_home_dir();
        if home.file_name().and_then(|n| n.to_str()) == Some(".folk") {
            if let Some(parent) = home.parent() {
                if parent.is_dir() {
                    return parent.to_path_buf();
                }
            }
        }
        if home.is_dir() {
            return home;
        }
    }
    workdir.to_path_buf()
}

fn web_url(url: &str) -> bool {
    url.strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .is_some_and(|rest| {
            !rest.is_empty() && !rest.starts_with('/') && !url.chars().any(char::is_whitespace)
        })
}

#[cfg(test)]
fn test_data_command(workdir: &Path, command: &str) -> Result<Value, String> {
    run_data_command(workdir, workdir, command)
}

pub(in crate::gui) fn test_data_command_for_scope(
    workdir: &Path,
    is_global: bool,
    command: &str,
) -> Result<Value, String> {
    let run_dir = command_workdir(workdir, is_global, command);
    run_data_command(&run_dir, workdir, command)
}

fn run_data_command(run_dir: &Path, workspace: &Path, command: &str) -> Result<Value, String> {
    let mut process = Command::new("timeout")
        .args(["--kill-after=1s", "8s", "sh", "-c", command])
        .current_dir(run_dir)
        .env("FOLK_HOME", agent::folk_home_dir())
        .env("FOLK_WIDGETS_DIR", agent::global_widgets_dir())
        .env("FOLK_WORKSPACE", workspace)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| format!("Cannot start data command: {err}"))?;
    let mut stdout = Vec::new();
    let read = process
        .stdout
        .take()
        .expect("piped stdout")
        .take((MAX_WIDGET_BYTES + 1) as u64)
        .read_to_end(&mut stdout);
    let exit = process
        .wait()
        .map_err(|err| format!("Cannot wait for data command: {err}"))?;
    read.map_err(|err| format!("Cannot read widget data: {err}"))?;
    if stdout.len() > MAX_WIDGET_BYTES {
        return Err("Data command output exceeds 96 KiB".to_string());
    }
    match exit.code() {
        Some(0) => {}
        Some(124 | 137) => return Err("Data command timed out after 8 seconds".to_string()),
        _ => return Err(format!("Data command failed ({exit})")),
    }
    let raw =
        std::str::from_utf8(&stdout).map_err(|_| "Data command output is not UTF-8".to_string())?;
    let parsed = json::parse(raw).map_err(|err| format!("Data JSON: {err}"))?;
    match parsed {
        Value::Obj(_) => Ok(parsed),
        _ => Err("Data command must return a JSON object".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::modals::new_widget::{SYSTEM_COMMAND, SYSTEM_LAYOUT};
    use std::sync::atomic::{AtomicU64, Ordering};

    #[test]
    #[cfg(target_os = "linux")]
    fn system_monitor_template_produces_the_data_its_layout_binds() {
        let view = json::parse(SYSTEM_LAYOUT).unwrap();
        validate_widget_view(&view).unwrap();
        let data = test_data_command(Path::new("/tmp"), SYSTEM_COMMAND).unwrap();
        assert!((0.0..=100.0).contains(&data.get_num("memory").unwrap()));
        assert!(data.get_num("load").unwrap() >= 0.0);
        assert!(test_data_command(Path::new("/tmp"), "printf '[]'").is_err());

        let gpu_view = json::parse(crate::gui::modals::new_widget::GPU_VRAM_LAYOUT).unwrap();
        validate_widget_view(&gpu_view).unwrap();
        let gpu_data =
            test_data_command(Path::new("/tmp"), crate::gui::modals::new_widget::GPU_VRAM_COMMAND)
                .unwrap();
        assert!(gpu_data.get_str("name").is_some());
        assert!(gpu_data.get_num("used_gb").is_some());
        assert!(gpu_data.get_num("total_gb").is_some());
    }

    #[test]
    fn provider_requires_enablement_and_keeps_projects_and_commands_separate() {
        let project_view = json::parse(
            r#"{"id":"status","kind":"ui","project":"/tmp","cmd":"printf '{\"running\":true}'"}"#,
        )
        .unwrap();
        let workdir = Path::new("/tmp");
        let key = ProviderKey::new(workdir, &project_view).unwrap();
        let mut runtime = NativeWidgets::default();
        let ctx = egui::Context::default();
        runtime.refresh(&ctx, workdir, &project_view);
        assert!(runtime.running.is_empty());

        runtime.providers.insert(
            key.clone(),
            Provider {
                enabled: true,
                ..empty_provider()
            },
        );
        runtime.refresh(&ctx, workdir, &project_view);
        assert!(runtime.running.contains(&key));
        assert!(!runtime.enabled(Path::new("/"), &project_view));
        let next = json::parse(
            r#"{"id":"status","kind":"ui","project":"/tmp","cmd":"printf '{}'"}"#,
        )
        .unwrap();
        assert!(!runtime.enabled(workdir, &next));
        let result = runtime.rx.recv_timeout(Duration::from_secs(3)).unwrap();
        runtime.tx.send(result).unwrap();
        runtime.drain(&[project_view]);
        assert_eq!(
            runtime.providers[&key].data.get("running"),
            Some(&Value::Bool(true))
        );
        assert!(runtime.running.is_empty());

        // Global widget stays enabled across project switches, but still resets if cmd changes.
        let global_view = json::parse(
            r#"{"id":"sys","kind":"ui","project":"","cmd":"printf '{\"ok\":true}'"}"#,
        )
        .unwrap();
        let gkey = ProviderKey::new(workdir, &global_view).unwrap();
        runtime.providers.insert(
            gkey.clone(),
            Provider {
                enabled: true,
                ..empty_provider()
            },
        );
        assert!(runtime.enabled(Path::new("/"), &global_view));
        let changed_cmd =
            json::parse(r#"{"id":"sys","kind":"ui","project":"","cmd":"printf '{}'"}"#).unwrap();
        assert!(!runtime.enabled(Path::new("/"), &changed_cmd));
    }

    #[test]
    fn workspace_layout_reloads_a_changed_file_and_rejects_escape() {
        static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let folder = std::env::temp_dir().join(format!(
            "folk-native-layout-{}-{}",
            std::process::id(),
            TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&folder).unwrap();
        let file = folder.join("view.json");
        fs::write(&file, r#"{"version":1,"type":"text","text":"First"}"#).unwrap();
        let ctx = egui::Context::default();
        let mut runtime = NativeWidgets::default();
        let asset_key = AssetKey::new(&folder, false, "view.json");
        runtime.check_layout_file(&ctx, &folder, false, "view.json");
        assert_eq!(
            runtime.layout_files[&asset_key]
                .view
                .as_ref()
                .unwrap()
                .get_str("text"),
            Some("First")
        );
        fs::write(
            &file,
            r#"{"version":1,"type":"text","text":"Updated layout"}"#,
        )
        .unwrap();
        runtime.layout_files.get_mut(&asset_key).unwrap().checked -= LAYOUT_CHECK_INTERVAL;
        runtime.check_layout_file(&ctx, &folder, false, "view.json");
        assert_eq!(
            runtime.layout_files[&asset_key]
                .view
                .as_ref()
                .unwrap()
                .get_str("text"),
            Some("Updated layout")
        );
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/etc/passwd", folder.join("outside.json")).unwrap();
            assert!(workspace_layout(&folder, false, "outside.json").is_err());
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn global_widget_layout_resolves_from_folk_home_in_any_workspace() {
        static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let seq = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let workspace = std::env::temp_dir().join(format!(
            "folk-global-ws-{}-{}",
            std::process::id(),
            seq
        ));
        fs::create_dir_all(&workspace).unwrap();
        let gdir = agent::global_widgets_dir();
        fs::create_dir_all(&gdir).unwrap();
        let fname = format!("system-gauges-{seq}.json");
        let gfile = gdir.join(&fname);
        fs::write(
            &gfile,
            r#"{"version":1,"type":"text","text":"Global GPU 14.5 GB"}"#,
        )
        .unwrap();

        let spec = format!(".folk/widgets/{fname}");
        let ctx = egui::Context::default();
        let mut runtime = NativeWidgets::default();
        // Project-scoped must NOT find the global ~/.folk/widgets file inside an unrelated workspace.
        assert!(workspace_layout(&workspace, false, &spec).is_err());
        // Global-scoped resolves `.folk/widgets/...`, `widgets/...`, and `~/.folk/widgets/...`.
        for candidate in [
            spec.clone(),
            format!("widgets/{fname}"),
            format!("~/.folk/widgets/{fname}"),
            fname.clone(),
        ] {
            let loaded = workspace_layout(&workspace, true, &candidate).unwrap();
            assert_eq!(loaded.get_str("text"), Some("Global GPU 14.5 GB"));
        }
        let preview = runtime
            .file_preview(&ctx, &workspace, true, &spec)
            .expect("global file preview");
        assert_eq!(preview.get_str("text"), Some("Global GPU 14.5 GB"));

        // Global data command receives FOLK_WIDGETS_DIR and FOLK_WORKSPACE.
        let data = test_data_command_for_scope(
            &workspace,
            true,
            r#"printf '{"wdir":"%s","ws":"%s"}' "$FOLK_WIDGETS_DIR" "$FOLK_WORKSPACE""#,
        )
        .unwrap();
        assert_eq!(data.get_str("wdir"), gdir.to_str());
        assert_eq!(data.get_str("ws"), workspace.to_str());

        let _ = fs::remove_file(&gfile);
        let _ = fs::remove_dir_all(&workspace);
    }
}
