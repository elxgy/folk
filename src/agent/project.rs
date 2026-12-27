// Optional per-project overrides (checked-in `folk.json` or local settings).
use crate::agent::LoopMode;
use crate::json::{self, Value};
use std::fs;
use std::path::Path;

pub const PROJECT_CONFIG_FILE: &str = "folk.json";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectConfig {
    /// `None` = inherit/auto; `Some("auto")` = explicit auto-detect; `Some("off")` = disabled; else custom command.
    pub verify_cmd: Option<String>,
    pub loop_mode: Option<LoopMode>,
    /// `None` = inherit global; `Some("")` = explicit server default (JSON `"default"`); else `"none"|"low"|"high"|"xhigh"`.
    pub reasoning_effort: Option<String>,
}

impl ProjectConfig {
    pub fn is_empty(&self) -> bool {
        self.verify_cmd.is_none() && self.loop_mode.is_none() && self.reasoning_effort.is_none()
    }

    pub fn from_value(v: &Value) -> Self {
        let verify_cmd = v
            .get_str("verify_cmd")
            .and_then(parse_verify_cmd_value);
        let loop_mode = v
            .get_str("loop_mode")
            .and_then(LoopMode::parse_opt);
        let reasoning_effort = v.get_str("reasoning_effort").and_then(|s| {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                None
            } else {
                let norm = normalize_reasoning_effort(trimmed);
                if matches!(norm.as_str(), "" | "none" | "low" | "high" | "xhigh") {
                    Some(norm)
                } else {
                    None
                }
            }
        });
        Self {
            verify_cmd,
            loop_mode,
            reasoning_effort,
        }
    }

    pub fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        if let Some(ref vc) = self.verify_cmd {
            fields.push(("verify_cmd".to_string(), Value::Str(vc.clone())));
        }
        if let Some(mode) = self.loop_mode {
            fields.push(("loop_mode".to_string(), Value::Str(mode.as_str().to_string())));
        }
        if let Some(ref eff) = self.reasoning_effort {
            let encoded = if eff.is_empty() { "default" } else { eff.as_str() };
            fields.push(("reasoning_effort".to_string(), Value::Str(encoded.to_string())));
        }
        Value::Obj(fields)
    }
}

pub fn normalize_reasoning_effort(raw: &str) -> String {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() || trimmed == "default" {
        String::new()
    } else {
        trimmed
    }
}

pub fn parse_verify_cmd_value(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else if matches!(trimmed.to_ascii_lowercase().as_str(), "off" | "none" | "false") {
        Some("off".to_string())
    } else if trimmed.eq_ignore_ascii_case("auto") {
        Some("auto".to_string())
    } else {
        Some(trimmed.to_string())
    }
}

pub fn short_verify_label(cmd: &str) -> String {
    let mut parts = cmd.split_whitespace();
    let first = match parts.next() {
        Some(p) => p,
        None => return String::new(),
    };
    let mut out = first.to_string();
    if let Some(second) = parts.next() {
        if second == "run" {
            if let Some(third) = parts.next() {
                out.push(' ');
                out.push_str(third);
            } else {
                out.push(' ');
                out.push_str(second);
            }
        } else {
            out.push(' ');
            out.push_str(second);
        }
    }
    if out.chars().count() > 24 {
        let mut s: String = out.chars().take(23).collect();
        s.push('…');
        s
    } else {
        out
    }
}

/// Load `<workdir>/folk.json` if present, valid, and non-empty.
pub fn load_project_config(workdir: &Path) -> Option<ProjectConfig> {
    let path = workdir.join(PROJECT_CONFIG_FILE);
    if !path.is_file() {
        return None;
    }
    let raw = fs::read_to_string(path).ok()?;
    let val = json::parse(&raw).ok()?;
    let cfg = ProjectConfig::from_value(&val);
    (!cfg.is_empty()).then_some(cfg)
}

/// Apply `<workdir>/folk.json` defaults to `cfg` without overriding explicit CLI/env choices.
/// (`verify_cmd` is resolved lazily by `resolve_verify_specs` when `cfg.loop_cfg.verify_cmd` is empty.)
pub fn apply_project_config(
    cfg: &mut crate::agent::Config,
    explicit_loop_mode: bool,
    explicit_effort: bool,
) {
    let Some(pf) = load_project_config(&cfg.workdir) else {
        return;
    };
    if !explicit_loop_mode {
        if let Some(mode) = pf.loop_mode {
            cfg.loop_cfg.mode = mode;
        }
    }
    if !explicit_effort {
        if let Some(eff) = pf.reasoning_effort {
            cfg.reasoning_effort = eff;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_config_roundtrips_and_encodes_default_effort() {
        let cfg = ProjectConfig {
            verify_cmd: Some("cargo clippy --tests".to_string()),
            loop_mode: Some(LoopMode::Deep),
            reasoning_effort: Some(String::new()),
        };
        let encoded = cfg.to_value().to_json();
        assert!(encoded.contains(r#""reasoning_effort":"default""#));
        let decoded = ProjectConfig::from_value(&json::parse(&encoded).unwrap());
        assert_eq!(decoded, cfg);
        assert!(!decoded.is_empty());
        assert!(ProjectConfig::default().is_empty());
    }

    #[test]
    fn verify_and_effort_normalization_handles_sentinels() {
        assert_eq!(parse_verify_cmd_value("   "), None);
        assert_eq!(parse_verify_cmd_value("OFF").as_deref(), Some("off"));
        assert_eq!(parse_verify_cmd_value("false").as_deref(), Some("off"));
        assert_eq!(parse_verify_cmd_value("none").as_deref(), Some("off"));
        assert_eq!(parse_verify_cmd_value("Auto").as_deref(), Some("auto"));
        assert_eq!(
            parse_verify_cmd_value("  go vet ./...  ").as_deref(),
            Some("go vet ./...")
        );
        assert_eq!(normalize_reasoning_effort("DEFAULT"), "");
        assert_eq!(normalize_reasoning_effort("  Low "), "low");
    }

    #[test]
    fn short_verify_label_is_compact() {
        assert_eq!(short_verify_label("cargo clippy --tests"), "cargo clippy");
        assert_eq!(short_verify_label("pnpm run typecheck"), "pnpm typecheck");
        assert_eq!(
            short_verify_label("very-long-checker-binary-name-here --strict"),
            "very-long-checker-binar…"
        );
    }

    #[test]
    fn load_project_config_handles_valid_and_invalid_files() {
        let dir = std::env::temp_dir().join(format!(
            "folk-proj-cfg-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        assert!(load_project_config(&dir).is_none());

        fs::write(dir.join(PROJECT_CONFIG_FILE), "{bad json").unwrap();
        assert!(load_project_config(&dir).is_none());

        fs::write(
            dir.join(PROJECT_CONFIG_FILE),
            r#"{"verify_cmd":"off","loop_mode":"deep","reasoning_effort":"high"}"#,
        )
        .unwrap();
        let cfg = load_project_config(&dir).unwrap();
        assert_eq!(cfg.verify_cmd.as_deref(), Some("off"));
        assert_eq!(cfg.loop_mode, Some(LoopMode::Deep));
        assert_eq!(cfg.reasoning_effort.as_deref(), Some("high"));

        fs::write(dir.join(PROJECT_CONFIG_FILE), "{}").unwrap();
        assert!(load_project_config(&dir).is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn apply_project_config_respects_explicit_overrides() {
        let dir = std::env::temp_dir().join(format!(
            "folk-apply-proj-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(PROJECT_CONFIG_FILE),
            r#"{"loop_mode":"deep","reasoning_effort":"high"}"#,
        )
        .unwrap();

        let mut cfg = crate::agent::Config {
            workdir: dir.clone(),
            ..crate::agent::Config::default()
        };
        apply_project_config(&mut cfg, false, false);
        assert_eq!(cfg.loop_cfg.mode, LoopMode::Deep);
        assert_eq!(cfg.reasoning_effort, "high");

        let mut overridden = crate::agent::Config {
            workdir: dir.clone(),
            reasoning_effort: "low".to_string(),
            ..crate::agent::Config::default()
        };
        overridden.loop_cfg.mode = LoopMode::Off;
        apply_project_config(&mut overridden, true, true);
        assert_eq!(overridden.loop_cfg.mode, LoopMode::Off);
        assert_eq!(overridden.reasoning_effort, "low");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn custom_commands_load_override_and_expand() {
        let base = std::env::temp_dir().join(format!(
            "folk-cmds-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let global = base.join("global");
        let project = base.join("proj/.folk/commands");
        fs::create_dir_all(&global).unwrap();
        fs::create_dir_all(&project).unwrap();
        fs::write(
            global.join("review.md"),
            "description: Global review checklist\nCheck all diffs carefully.",
        )
        .unwrap();
        fs::write(
            global.join("notes.md"),
            "# Quick notes\nSummarize $ARGUMENTS briefly.",
        )
        .unwrap();
        fs::write(
            project.join("review.md"),
            "description: Project-specific review\nRun cargo checks and inspect $ARGUMENTS.",
        )
        .unwrap();

        let cmds = load_custom_commands_from(&global, &project);
        assert_eq!(cmds.len(), 2);
        let review = cmds.iter().find(|c| c.name == "/review").unwrap();
        assert_eq!(review.scope, "project");
        assert_eq!(review.description, "Project-specific review");
        assert_eq!(
            expand_custom_command(review, "src/main.rs"),
            "Run cargo checks and inspect src/main.rs."
        );
        let notes = cmds.iter().find(|c| c.name == "/notes").unwrap();
        assert_eq!(notes.scope, "global");
        assert_eq!(notes.description, "Quick notes");
        let plain = CustomCommand {
            name: "/plain".into(),
            description: String::new(),
            body: "Inspect repo.".into(),
            scope: "project",
        };
        assert_eq!(
            expand_custom_command(&plain, "focus on tests"),
            "Inspect repo.\n\nfocus on tests"
        );
        assert_eq!(expand_custom_command(&plain, ""), "Inspect repo.");

        let _ = fs::remove_dir_all(&base);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomCommand {
    pub name: String,
    pub description: String,
    pub body: String,
    pub scope: &'static str,
}

fn parse_command_markdown(stem: &str, raw: &str, scope: &'static str) -> Option<CustomCommand> {
    let slug: String = stem
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let slug = slug.trim_matches('-').to_string();
    if slug.is_empty() {
        return None;
    }
    let mut lines = raw.lines().peekable();
    let mut description = String::new();
    let mut body_lines: Vec<&str> = Vec::new();
    if let Some(&first) = lines.peek() {
        let trimmed = first.trim();
        if let Some(rest) = trimmed
            .strip_prefix("description:")
            .or_else(|| trimmed.strip_prefix("Description:"))
        {
            description = rest.trim().to_string();
            lines.next();
        } else if let Some(rest) = trimmed.strip_prefix("# ") {
            description = rest.trim().to_string();
            lines.next();
        }
    }
    for line in lines {
        body_lines.push(line);
    }
    let body = body_lines.join("\n").trim().to_string();
    if body.is_empty() {
        return None;
    }
    if description.is_empty() {
        let first_body = body.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
        description = if first_body.chars().count() > 64 {
            let cut: String = first_body.chars().take(63).collect();
            format!("{cut}…")
        } else {
            first_body.trim().to_string()
        };
    }
    Some(CustomCommand {
        name: format!("/{slug}"),
        description,
        body,
        scope,
    })
}

fn load_commands_dir(dir: &Path, scope: &'static str, out: &mut Vec<CustomCommand>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|s| s.to_str())
                    .map(|e| e.eq_ignore_ascii_case("md"))
                    .unwrap_or(false)
        })
        .collect();
    files.sort();
    for path in files {
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        if let Some(cmd) = parse_command_markdown(stem, &raw, scope) {
            if let Some(existing) = out.iter_mut().find(|c| c.name == cmd.name) {
                *existing = cmd;
            } else {
                out.push(cmd);
            }
        }
    }
}

use std::path::PathBuf;

pub fn load_custom_commands_from(global_dir: &Path, project_dir: &Path) -> Vec<CustomCommand> {
    let mut out = Vec::new();
    load_commands_dir(global_dir, "global", &mut out);
    load_commands_dir(project_dir, "project", &mut out);
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

pub fn load_custom_commands(workdir: &Path) -> Vec<CustomCommand> {
    let global_dir = crate::agent::folk_home_dir().join("commands");
    let project_dir = workdir.join(".folk").join("commands");
    load_custom_commands_from(&global_dir, &project_dir)
}

pub fn expand_custom_command(cmd: &CustomCommand, args: &str) -> String {
    let trimmed = args.trim();
    if cmd.body.contains("$ARGUMENTS") {
        cmd.body.replace("$ARGUMENTS", trimmed)
    } else if trimmed.is_empty() {
        cmd.body.clone()
    } else {
        format!("{}\n\n{trimmed}", cmd.body)
    }
}
