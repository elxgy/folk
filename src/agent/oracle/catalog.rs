use super::{
    classify_oracle_error, opencode_bin, opencode_server_url, spawn_pipe_reader,
    terminate_process_group, OpenCodeAgentInfo, OpenCodeCatalog, OpenCodeModelInfo,
    MAX_ORACLE_CAPTURE_BYTES,
};
use crate::agent::bash::sanitize_terminal_output;
use crate::json::Value;
use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

fn run_opencode_cli(
    bin: &str,
    args: &[&str],
    workdir: &Path,
    timeout: Duration,
) -> Result<String, String> {
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .current_dir(workdir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    crate::agent::configure_child(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == ErrorKind::NotFound {
            "OpenCode CLI (`opencode`) is not installed or not on PATH.".to_string()
        } else {
            format!("failed to launch '{bin}': {e}")
        }
    })?;
    let (stdout, out_done) = match child.stdout.take() {
        Some(h) => {
            let (b, rx) = spawn_pipe_reader(h, MAX_ORACLE_CAPTURE_BYTES);
            (Some(b), Some(rx))
        }
        None => (None, None),
    };
    let (stderr, err_done) = match child.stderr.take() {
        Some(h) => {
            let (b, rx) = spawn_pipe_reader(h, MAX_ORACLE_CAPTURE_BYTES);
            (Some(b), Some(rx))
        }
        None => (None, None),
    };
    let start = Instant::now();
    let (timed_out, code) = loop {
        match child.try_wait() {
            Ok(Some(st)) => break (false, st.code()),
            Ok(None) => {
                if start.elapsed() >= timeout {
                    terminate_process_group(&mut child);
                    break (true, None);
                }
                thread::sleep(Duration::from_millis(25));
            }
            Err(e) => return Err(format!("opencode poll failed: {e}")),
        }
    };
    let stdout_closed = out_done
        .map(|rx| rx.recv_timeout(Duration::from_secs(1)).is_ok())
        .unwrap_or(true);
    let stderr_closed = err_done
        .map(|rx| rx.recv_timeout(Duration::from_secs(1)).is_ok())
        .unwrap_or(true);
    if !stdout_closed || !stderr_closed {
        terminate_process_group(&mut child);
        return Err("OpenCode output pipe did not close".to_string());
    }
    if timed_out {
        return Err(format!("opencode timed out after {}s", timeout.as_secs()));
    }
    let out = stdout
        .as_ref()
        .map(|b| {
            b.lock()
                .map(|g| String::from_utf8_lossy(&g).into_owned())
                .unwrap_or_default()
        })
        .unwrap_or_default();
    let err = stderr
        .as_ref()
        .map(|b| {
            b.lock()
                .map(|g| String::from_utf8_lossy(&g).into_owned())
                .unwrap_or_default()
        })
        .unwrap_or_default();
    if out.len() > MAX_ORACLE_CAPTURE_BYTES || err.len() > MAX_ORACLE_CAPTURE_BYTES {
        return Err(format!(
            "OpenCode output exceeded the {} MiB capture limit",
            MAX_ORACLE_CAPTURE_BYTES / (1024 * 1024)
        ));
    }
    if !matches!(code, Some(0)) {
        let detail = if !err.trim().is_empty() {
            err.trim().to_string()
        } else {
            out.trim().to_string()
        };
        return Err(classify_oracle_error(&detail));
    }
    Ok(out)
}

pub(crate) fn parse_opencode_version(raw: &str) -> String {
    let line = raw
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let rest = line
        .strip_prefix("opencode")
        .or_else(|| line.strip_prefix("OpenCode"))
        .map(str::trim)
        .unwrap_or(line);
    rest.strip_prefix('v')
        .or_else(|| rest.strip_prefix('V'))
        .unwrap_or(rest)
        .trim()
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_string()
}

pub(crate) fn parse_opencode_providers(raw: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Ok(v) = crate::json::parse(raw.trim()) else {
        return map;
    };
    let Some(arr) = v.get("data").and_then(|d| d.as_arr()) else {
        return map;
    };
    for item in arr {
        let Some(id) = item.get_str("id").map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let name = item
            .get_str("name")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(id);
        map.insert(id.to_string(), name.to_string());
    }
    map
}

pub(crate) fn parse_opencode_default_model(raw: &str) -> Option<String> {
    let v = crate::json::parse(raw.trim()).ok()?;
    let data = v.get("data")?;
    let provider_id = data
        .get_str("providerID")
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let model_id = data
        .get_str("id")
        .or_else(|| data.get_str("modelID"))
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    Some(format!("{provider_id}/{model_id}"))
}

pub(crate) fn parse_opencode_agents(raw: &str) -> Vec<OpenCodeAgentInfo> {
    let Ok(v) = crate::json::parse(raw.trim()) else {
        return Vec::new();
    };
    let Some(arr) = v.get("data").and_then(|d| d.as_arr()) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in arr {
        if matches!(item.get("hidden"), Some(Value::Bool(true))) {
            continue;
        }
        let mode = item.get_str("mode").unwrap_or("").trim();
        if mode != "primary" && mode != "all" {
            continue;
        }
        let Some(id) = item.get_str("id").map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        if !seen.insert(id.to_string()) {
            continue;
        }
        let name = item
            .get_str("name")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(id);
        let read_only = if let Some(perms) = item
            .get("permissions")
            .and_then(|p| p.as_arr())
            .filter(|a| !a.is_empty())
        {
            let mut edit_allowed = true;
            for rule in perms {
                let action = rule.get_str("action").unwrap_or("").trim();
                let resource = rule.get_str("resource").unwrap_or("").trim();
                let effect = rule.get_str("effect").unwrap_or("").trim();
                if (action == "*" || action == "edit") && resource == "*" {
                    edit_allowed = effect == "allow";
                }
            }
            !edit_allowed
        } else {
            id.eq_ignore_ascii_case("plan")
                || item
                    .get_str("description")
                    .map(|d| d.to_ascii_lowercase().contains("read-only"))
                    .unwrap_or(false)
        };
        out.push(OpenCodeAgentInfo {
            id: id.to_string(),
            name: name.to_string(),
            mode: mode.to_string(),
            read_only,
        });
    }
    out.sort_by(|a, b| {
        let ap = if a.id == "plan" { 0 } else { 1 };
        let bp = if b.id == "plan" { 0 } else { 1 };
        ap.cmp(&bp)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    out
}

pub(crate) fn parse_opencode_api_models(
    raw: &str,
    providers: &HashMap<String, String>,
    default_slug: Option<&str>,
) -> Vec<OpenCodeModelInfo> {
    let Ok(v) = crate::json::parse(raw.trim()) else {
        return Vec::new();
    };
    let Some(arr) = v.get("data").and_then(|d| d.as_arr()) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in arr {
        if matches!(item.get("enabled"), Some(Value::Bool(false))) {
            continue;
        }
        let Some(provider_id) = item
            .get_str("providerID")
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let Some(model_id) = item
            .get_str("id")
            .or_else(|| item.get_str("modelID"))
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let slug = format!("{provider_id}/{model_id}");
        if !seen.insert(slug.clone()) {
            continue;
        }
        let name = item
            .get_str("name")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(model_id)
            .to_string();
        let provider = providers
            .get(provider_id)
            .cloned()
            .unwrap_or_else(|| provider_id.to_string());
        let mut variants = Vec::new();
        if let Some(vars) = item.get("variants").and_then(|x| x.as_arr()) {
            for var in vars {
                if let Some(vid) = var.get_str("id").map(str::trim).filter(|s| !s.is_empty()) {
                    if !variants.iter().any(|x: &String| x == vid) {
                        variants.push(vid.to_string());
                    }
                }
            }
        }
        let deprecated = item
            .get_str("status")
            .map(|s| s == "deprecated")
            .unwrap_or(false);
        let is_default = default_slug == Some(slug.as_str());
        out.push(OpenCodeModelInfo {
            slug,
            name,
            provider,
            variants,
            is_default,
            deprecated,
        });
    }
    out.sort_by(|a, b| {
        a.deprecated
            .cmp(&b.deprecated)
            .then_with(|| a.provider.to_lowercase().cmp(&b.provider.to_lowercase()))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    out
}

pub(crate) fn parse_opencode_models_output(raw: &str) -> Vec<OpenCodeModelInfo> {
    let cleaned = sanitize_terminal_output(raw);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for line in cleaned.lines() {
        let s = line.trim();
        if s.is_empty()
            || s.chars().any(char::is_whitespace)
            || s.starts_with('-')
            || s.starts_with('[')
        {
            continue;
        }
        let Some((provider, name)) = s.split_once('/') else {
            continue;
        };
        if provider.is_empty() || name.is_empty() {
            continue;
        }
        if !seen.insert(s.to_string()) {
            continue;
        }
        out.push(OpenCodeModelInfo {
            slug: s.to_string(),
            name: name.to_string(),
            provider: provider.to_string(),
            variants: Vec::new(),
            is_default: false,
            deprecated: false,
        });
    }
    out.sort_by(|a, b| {
        a.provider
            .to_lowercase()
            .cmp(&b.provider.to_lowercase())
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    out
}

/// Probe the installed OpenCode CLI for version, real models, variants, default model,
/// and primary agents. Uses OpenCode v2 `api GET` endpoints with a cold-daemon settle
/// retry and falls back to plain `opencode models`.
pub fn probe_opencode(workdir: &Path) -> Result<OpenCodeCatalog, String> {
    let bin = opencode_bin();
    let server = opencode_server_url();
    let cwd = if workdir.is_dir() {
        workdir
    } else {
        Path::new(".")
    };

    let version_raw = run_opencode_cli(&bin, &["--version"], cwd, Duration::from_secs(8))?;
    let version = parse_opencode_version(&version_raw);

    fn with_prefix<'a>(server: Option<&'a str>, tail: &[&'a str]) -> Vec<&'a str> {
        let mut args = Vec::with_capacity(tail.len() + 2);
        if let Some(u) = server {
            args.push("--server");
            args.push(u);
        }
        args.extend_from_slice(tail);
        args
    }

    let mut raw_models: Option<String> = None;
    let empty_providers = HashMap::new();
    for attempt in 0..3 {
        let args = with_prefix(server.as_deref(), &["api", "GET", "/api/model"]);
        match run_opencode_cli(&bin, &args, cwd, Duration::from_secs(8)) {
            Ok(out) => {
                let parsed = parse_opencode_api_models(&out, &empty_providers, None);
                raw_models = Some(out);
                if !parsed.is_empty() || attempt == 2 {
                    break;
                }
                thread::sleep(Duration::from_millis(350));
            }
            Err(_) => break,
        }
    }

    let (providers_res, default_res, agents_res) = if raw_models.is_some() {
        thread::scope(|s| {
            let bin_ref = bin.as_str();
            let server_ref = server.as_deref();
            let p_handle = s.spawn(move || {
                let mut args = Vec::with_capacity(5);
                if let Some(u) = server_ref {
                    args.push("--server");
                    args.push(u);
                }
                args.extend_from_slice(&["api", "GET", "/api/provider"]);
                run_opencode_cli(bin_ref, &args, cwd, Duration::from_secs(8)).ok()
            });
            let d_handle = s.spawn(move || {
                let mut args = Vec::with_capacity(5);
                if let Some(u) = server_ref {
                    args.push("--server");
                    args.push(u);
                }
                args.extend_from_slice(&["api", "GET", "/api/model/default"]);
                run_opencode_cli(bin_ref, &args, cwd, Duration::from_secs(8)).ok()
            });
            let a_handle = s.spawn(move || {
                let mut args = Vec::with_capacity(5);
                if let Some(u) = server_ref {
                    args.push("--server");
                    args.push(u);
                }
                args.extend_from_slice(&["api", "GET", "/api/agent"]);
                run_opencode_cli(bin_ref, &args, cwd, Duration::from_secs(8)).ok()
            });
            (
                p_handle.join().ok().flatten(),
                d_handle.join().ok().flatten(),
                a_handle.join().ok().flatten(),
            )
        })
    } else {
        (None, None, None)
    };

    let providers = providers_res
        .as_deref()
        .map(parse_opencode_providers)
        .unwrap_or_default();
    let default_model = default_res
        .as_deref()
        .and_then(parse_opencode_default_model);
    let agents = agents_res
        .as_deref()
        .map(parse_opencode_agents)
        .unwrap_or_default();

    let mut models = raw_models
        .as_deref()
        .map(|raw| parse_opencode_api_models(raw, &providers, default_model.as_deref()))
        .unwrap_or_default();

    if models.is_empty() {
        let args = with_prefix(server.as_deref(), &["models"]);
        let out = run_opencode_cli(&bin, &args, cwd, Duration::from_secs(12))?;
        models = parse_opencode_models_output(&out);
        if let Some(ref def) = default_model {
            for m in &mut models {
                m.is_default = m.slug == *def;
            }
        }
    }

    Ok(OpenCodeCatalog {
        version,
        default_model,
        models,
        agents,
    })
}
