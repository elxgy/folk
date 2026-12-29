// Widget editor state transitions, templates, live command tester, and persistence (GPUI view in modals).
use crate::gui::app::{mtime_of, FolkApp};
use crate::gui::right_panel::{run_list_command, widget_ui};
use folk::agent;
use folk::json::{self, Value};
use std::thread;

pub(crate) const START_LAYOUT: &str = r#"{
  "version": 1,
  "type": "column",
  "children": [
    { "type": "text", "text": "Hello, workspace", "size": "title" }
  ]
}"#;

pub(crate) const SYSTEM_LAYOUT: &str = r#"{
  "version": 1,
  "type": "column",
  "gap": 8,
  "children": [
    {
      "type": "progress",
      "label": "Memory",
      "value": "{{memory}}",
      "value_text": "{{memory}}%",
      "warn_at": 75,
      "danger_at": 90
    },
    { "type": "kv", "label": "Load average", "value": "{{load}}" }
  ]
}"#;

pub(crate) const GPU_VRAM_LAYOUT: &str = r#"{
  "version": 1,
  "type": "column",
  "gap": 8,
  "children": [
    {
      "type": "row",
      "gap": 12,
      "align": "center",
      "weights": [1.0, 1.35],
      "children": [
        {
          "type": "gauge",
          "value": "{{used_gb}}",
          "max": "{{total_gb}}",
          "style": "arc",
          "size": 112,
          "thickness": 8,
          "label": "VRAM",
          "value_text": "{{used_gb}} GB",
          "sublabel": "{{pct}}% of {{total_gb}}",
          "warn_at": 75,
          "danger_at": 90,
          "ticks": true
        },
        {
          "type": "column",
          "gap": 5,
          "children": [
            { "type": "badge", "text": "{{name}}", "tone": "neutral" },
            { "type": "kv", "label": "GPU load", "value": "{{util}}%" },
            { "type": "kv", "label": "Temp", "value": "{{temp}}°C", "dot": "{{temp_tone}}" },
            { "type": "kv", "label": "Power", "value": "{{power}} W" }
          ]
        }
      ]
    }
  ]
}"#;

pub(crate) const GPU_VRAM_COMMAND: &str = r#"python3 -c 'import json,glob,shutil,subprocess
def nvidia():
 r=subprocess.run(["nvidia-smi","--query-gpu=name,memory.used,memory.total,utilization.gpu,temperature.gpu,power.draw","--format=csv,noheader,nounits"],capture_output=True,text=True,timeout=3)
 if r.returncode!=0 or not r.stdout.strip(): return None
 p=[x.strip() for x in r.stdout.splitlines()[0].split(",")]
 u,t=float(p[1])/1024,float(p[2])/1024
 return {"name":p[0].replace("NVIDIA GeForce ",""),"used_gb":round(u,1),"total_gb":round(t,1),"pct":round(u*100/max(t,0.1)),"util":int(float(p[3])),"temp":int(float(p[4])),"power":round(float(p[5]))}
def amd():
 for dev in sorted(glob.glob("/sys/class/drm/card*/device")):
  try:
   u=int(open(dev+"/mem_info_vram_used").read())/1073741824; t=int(open(dev+"/mem_info_vram_total").read())/1073741824
   util=int(open(dev+"/gpu_busy_percent").read()) if glob.glob(dev+"/gpu_busy_percent") else 0
   temps=glob.glob(dev+"/hwmon/hwmon*/temp1_input"); temp=int(open(temps[0]).read())//1000 if temps else 0
   return {"name":"AMD GPU","used_gb":round(u,1),"total_gb":round(t,1),"pct":round(u*100/max(t,0.1)),"util":util,"temp":temp,"power":0}
  except Exception: pass
 return None
d=(nvidia() if shutil.which("nvidia-smi") else None) or amd() or {"name":"No GPU","used_gb":0,"total_gb":1,"pct":0,"util":0,"temp":0,"power":0}
d["temp_tone"]="danger" if d["temp"]>=85 else ("warn" if d["temp"]>=75 else "ok")
print(json.dumps(d))'"#;

pub(crate) const SYSTEM_COMMAND: &str = r#"awk 'FNR==1 && NR!=1 {load=$1} /^MemTotal:/ {total=$2} /^MemAvailable:/ {available=$2} END {if (!total || load=="") exit 1; printf "{\"memory\":%.0f,\"load\":%.2f}\n", 100*(total-available)/total, load}' /proc/meminfo /proc/loadavg"#;

impl FolkApp {
    pub(crate) fn open_new_widget_modal(&mut self) {
        self.close_all_popups();
        self.widget_editor.open = true;
        self.widget_editor.edit_id = None;
        self.widget_editor.name.clear();
        self.widget_editor.kind = "ui".to_string();
        self.widget_editor.scope = "project".to_string();
        self.widget_editor.spec = START_LAYOUT.to_string();
        self.widget_editor.file_mode = false;
        self.widget_editor.show_source = true;
        self.widget_editor.command.clear();
        self.widget_editor.refresh_secs = 0;
        self.widget_editor.error.clear();
        self.invalidate_widget_preview();
    }

    pub(crate) fn open_edit_widget_modal(&mut self, widget: &Value) {
        self.open_new_widget_modal();
        self.widget_editor.edit_id = widget.get_str("id").map(str::to_string);
        self.widget_editor.name = widget.get_str("name").unwrap_or("").to_string();
        self.widget_editor.kind = widget.get_str("kind").unwrap_or("list").to_string();
        self.widget_editor.show_source = self.widget_editor.kind != "ui";
        if widget.get_str("project").unwrap_or("").is_empty() {
            self.widget_editor.scope = "global".to_string();
        }
        let file = widget.get_str("file").filter(|file| !file.is_empty());
        let content = widget.get_str("content").unwrap_or("");
        self.widget_editor.file_mode = file.is_some();
        self.widget_editor.spec = match self.widget_editor.kind.as_str() {
            "ui" => file.map(str::to_string).unwrap_or_else(|| {
                widget
                    .get("view")
                    .map(|view| format_layout(view, 0))
                    .unwrap_or_default()
            }),
            "text" => file.unwrap_or(content).to_string(),
            "filetree" => widget.get_str("root").unwrap_or("").to_string(),
            _ => widget.get_str("cmd").unwrap_or("").to_string(),
        };
        self.widget_editor.command = widget.get_str("cmd").unwrap_or("").to_string();
        self.widget_editor.refresh_secs = widget.get_num("refresh_secs").unwrap_or(0.0) as u32;
    }

    pub(crate) fn close_widget_modal(&mut self) {
        self.widget_editor.open = false;
        self.widget_editor.edit_id = None;
        self.invalidate_widget_preview();
    }

    pub(crate) fn invalidate_widget_preview(&mut self) {
        self.widget_editor.test_epoch = self.widget_editor.test_epoch.wrapping_add(1);
        self.widget_editor.test_output = None;
        self.widget_editor.test_pending = false;
    }

    pub(crate) fn test_widget_data(&mut self) {
        let native = self.widget_editor.kind == "ui";
        let spec = if native {
            self.widget_editor.command.trim()
        } else {
            self.widget_editor.spec.trim()
        }
        .to_string();
        if spec.is_empty() {
            self.widget_editor.test_output = Some((false, "Command is empty".to_string()));
            return;
        }
        let tx = self.widget_editor.test_tx.clone();
        let wake = self.wake.clone();
        let workdir = self.cfg.workdir.clone();
        let is_global = self.widget_editor.scope == "global";
        self.invalidate_widget_preview();
        self.widget_editor.test_pending = true;
        let epoch = self.widget_editor.test_epoch;
        thread::spawn(move || {
            let (ok, output) = if native {
                widget_ui::test_data_command_for_scope(&workdir, is_global, &spec)
                    .map_or_else(|err| (false, err), |value| (true, value.to_json()))
            } else {
                let run_dir = widget_ui::command_workdir(&workdir, is_global, &spec);
                run_list_command(&run_dir, &spec)
            };
            let _ = tx.send((epoch, ok, output));
            wake.notify();
        });
    }

    pub(crate) fn save_widget_definition(&mut self) -> Result<(), String> {
        let name = self.widget_editor.name.trim();
        let id = agent::widget_slug(name);
        if id.is_empty() {
            return Err("Name needs at least one letter or digit".to_string());
        }
        if self.rp.custom.iter().any(|widget| {
            widget.get_str("id") == Some(id.as_str())
                && self.widget_editor.edit_id.as_deref() != Some(id.as_str())
        }) {
            return Err("A widget with this name already exists".to_string());
        }
        let mut args = vec![
            (
                "action".into(),
                Value::str(if self.widget_editor.edit_id.is_some() {
                    "update"
                } else {
                    "create"
                }),
            ),
            (
                "name".into(),
                Value::str(self.widget_editor.edit_id.as_deref().unwrap_or(name)),
            ),
            ("new_name".into(), Value::str(name)),
            ("kind".into(), Value::str(&self.widget_editor.kind)),
            ("scope".into(), Value::str(&self.widget_editor.scope)),
        ];
        let spec = self.widget_editor.spec.trim();
        let is_global = self.widget_editor.scope == "global";
        match self.widget_editor.kind.as_str() {
            "ui" => {
                if self.widget_editor.file_mode {
                    let normalized = agent::normalize_widget_file_spec(spec, is_global);
                    widget_ui::workspace_layout(&self.cfg.workdir, is_global, &normalized)?;
                    args.push(("file".into(), Value::str(normalized)));
                } else {
                    args.push((
                        "view".into(),
                        json::parse(spec).map_err(|err| format!("Layout JSON: {err}"))?,
                    ));
                }
                args.push(("cmd".into(), Value::str(self.widget_editor.command.trim())));
                args.push((
                    "refresh_secs".into(),
                    Value::num(f64::from(self.widget_editor.refresh_secs)),
                ));
            }
            "text" => {
                args.push((
                    "file".into(),
                    Value::str(if self.widget_editor.file_mode { spec } else { "" }),
                ));
                args.push((
                    "content".into(),
                    Value::str(if self.widget_editor.file_mode { "" } else { spec }),
                ));
            }
            "filetree" => args.push(("root".into(), Value::str(spec))),
            _ => args.push(("cmd".into(), Value::str(spec))),
        }
        let active_project = Self::canonical_project_key(&self.cfg.workdir);
        let result =
            agent::handle_widget_tool_for_project(&Value::obj(args), Some(&active_project));
        if let Some(error) = result.strip_prefix("error: ") {
            return Err(error.to_string());
        }
        self.rp.custom = agent::load_custom_widgets();
        self.rp.widgets_mtime = mtime_of(&agent::widgets_path());
        self.rp.list_cache.clear();
        self.caches.io.clear();
        self.caches.dir.clear();
        Ok(())
    }
}

pub(crate) fn format_layout(value: &Value, depth: usize) -> String {
    let group = |open, close, parts: Vec<String>| {
        if parts.is_empty() {
            return format!("{open}{close}");
        }
        let pad = "  ".repeat(depth + 1);
        let closing_pad = "  ".repeat(depth);
        format!(
            "{open}\n{pad}{}\n{closing_pad}{close}",
            parts.join(&format!(",\n{pad}"))
        )
    };
    match value {
        Value::Obj(fields) => group(
            "{",
            "}",
            fields
                .iter()
                .map(|(key, value)| {
                    format!(
                        "{}: {}",
                        Value::str(key).to_json(),
                        format_layout(value, depth + 1)
                    )
                })
                .collect(),
        ),
        Value::Arr(items)
            if items
                .iter()
                .any(|item| matches!(item, Value::Arr(_) | Value::Obj(_))) =>
        {
            group(
                "[",
                "]",
                items
                    .iter()
                    .map(|value| format_layout(value, depth + 1))
                    .collect(),
            )
        }
        _ => value.to_json(),
    }
}
