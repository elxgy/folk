use crate::agent::{build_repo_map, run_bash_with_code, Config};
use crate::json::Value;
use std::io::{BufRead, Write};
use std::path::PathBuf;

fn obj(pairs: Vec<(&str, Value)>) -> Value {
    Value::Obj(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

fn result_response(id: &Value, result: Value) -> Value {
    obj(vec![
        ("jsonrpc", Value::Str("2.0".into())),
        ("id", id.clone()),
        ("result", result),
    ])
}

fn error_response(id: &Value, code: i64, message: &str) -> Value {
    obj(vec![
        ("jsonrpc", Value::Str("2.0".into())),
        ("id", id.clone()),
        (
            "error",
            obj(vec![
                ("code", Value::Num(code as f64)),
                ("message", Value::Str(message.into())),
            ]),
        ),
    ])
}

fn tools_list() -> Value {
    obj(vec![(
        "tools",
        Value::Arr(vec![
            obj(vec![
                ("name", Value::Str("bash".into())),
                (
                    "description",
                    Value::Str(
                        "Run a command in bash inside the working directory. \
                         Returns combined stdout/stderr and the exit code."
                            .into(),
                    ),
                ),
                (
                    "inputSchema",
                    obj(vec![
                        ("type", Value::Str("object".into())),
                        (
                            "properties",
                            obj(vec![
                                (
                                    "command",
                                    obj(vec![
                                        ("type", Value::Str("string".into())),
                                        ("description", Value::Str("The command to run".into())),
                                    ]),
                                ),
                                (
                                    "timeout",
                                    obj(vec![
                                        ("type", Value::Str("integer".into())),
                                        ("description", Value::Str("Timeout in seconds (1-600)".into())),
                                    ]),
                                ),
                            ]),
                        ),
                        ("required", Value::Arr(vec![Value::Str("command".into())])),
                    ]),
                ),
            ]),
            obj(vec![
                ("name", Value::Str("repo_map".into())),
                (
                    "description",
                    Value::Str(
                        "Fast workspace symbol outline (files, functions, structs, classes, line numbers)."
                            .into(),
                    ),
                ),
                (
                    "inputSchema",
                    obj(vec![
                        ("type", Value::Str("object".into())),
                        (
                            "properties",
                            obj(vec![
                                (
                                    "path",
                                    obj(vec![
                                        ("type", Value::Str("string".into())),
                                        ("description", Value::Str("Optional workspace-relative path filter".into())),
                                    ]),
                                ),
                                (
                                    "query",
                                    obj(vec![
                                        ("type", Value::Str("string".into())),
                                        ("description", Value::Str("Optional symbol/path substring filter".into())),
                                    ]),
                                ),
                                (
                                    "max_files",
                                    obj(vec![
                                        ("type", Value::Str("integer".into())),
                                        ("description", Value::Str("Max files to include (1-80)".into())),
                                    ]),
                                ),
                            ]),
                        ),
                    ]),
                ),
            ]),
        ]),
    )])
}

fn handle_request(cfg: &Config, req: Value) -> Option<Value> {
    if req.get("id").is_none() {
        // JSON-RPC notification: never send a response, known or unknown method.
        return None;
    }
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let method = req.get_str("method").unwrap_or("");
    let params = req.get("params").cloned().unwrap_or(Value::Null);
    match method {
        "initialize" => Some(result_response(
            &id,
            obj(vec![
                ("protocolVersion", Value::Str("2024-11-05".into())),
                (
                    "capabilities",
                    obj(vec![("tools", obj(vec![]))]),
                ),
                (
                    "serverInfo",
                    obj(vec![
                        ("name", Value::Str("folk".into())),
                        ("version", Value::Str(env!("CARGO_PKG_VERSION").into())),
                    ]),
                ),
            ]),
        )),
        "notifications/initialized" => None,
        "ping" => Some(result_response(&id, obj(vec![]))),
        "tools/list" => Some(result_response(&id, tools_list())),
        "tools/call" => {
            let name = params.get_str("name").unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(Value::Null);
            match name {
                "bash" => {
                    let command = args.get_str("command").unwrap_or("");
                    if command.is_empty() {
                        return Some(error_response(&id, -32602, "missing 'command' argument"));
                    }
                    if !cfg.allow_destructive {
                        if let Some(reason) = crate::agent::detect_destructive_bash(command, &cfg.workdir) {
                            return Some(result_response(
                                &id,
                                obj(vec![
                                    (
                                        "content",
                                        Value::Arr(vec![obj(vec![
                                            ("type", Value::Str("text".into())),
                                            (
                                                "text",
                                                Value::Str(format!(
                                                    "blocked destructive command over MCP ({reason}); start with --allow-destructive to permit"
                                                )),
                                            ),
                                        ])]),
                                    ),
                                    ("isError", Value::Bool(true)),
                                ]),
                            ));
                        }
                    }
                    let timeout = args
                        .get_num("timeout")
                        .map(|n| (n as u64).clamp(1, 600))
                        .unwrap_or(cfg.tool_timeout_secs);
                    let (output, is_error) = run_bash_with_code(cfg, command, timeout);
                    Some(result_response(
                        &id,
                        obj(vec![
                            (
                                "content",
                                Value::Arr(vec![obj(vec![
                                    ("type", Value::Str("text".into())),
                                    ("text", Value::Str(output)),
                                ])]),
                            ),
                            ("isError", Value::Bool(is_error)),
                        ]),
                    ))
                }
                "repo_map" => {
                    let path_f = args.get_str("path");
                    let query_f = args.get_str("query");
                    let max_f = args
                        .get_num("max_files")
                        .map(|n| n as usize)
                        .unwrap_or(40);
                    let output = build_repo_map(&cfg.workdir, path_f, query_f, max_f);
                    Some(result_response(
                        &id,
                        obj(vec![
                            (
                                "content",
                                Value::Arr(vec![obj(vec![
                                    ("type", Value::Str("text".into())),
                                    ("text", Value::Str(output)),
                                ])]),
                            ),
                            ("isError", Value::Bool(false)),
                        ]),
                    ))
                }
                _ => Some(error_response(&id, -32602, &format!("unknown tool: {}", name))),
            }
        }
        _ if method.starts_with("notifications/") => None,
        _ => Some(error_response(&id, -32601, &format!("method not found: {}", method))),
    }
}

pub fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut cfg = Config::from_env();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--workdir" => {
                if let Some(v) = args.get(i + 1) {
                    cfg.workdir = PathBuf::from(v);
                }
                i += 1;
            }
            "--tool-timeout" => {
                if let Some(v) = args.get(i + 1) {
                    cfg.tool_timeout_secs = v.parse().unwrap_or(cfg.tool_timeout_secs);
                }
                i += 1;
            }
            "--max-output" => {
                if let Some(v) = args.get(i + 1) {
                    cfg.max_output_chars = v.parse().unwrap_or(cfg.max_output_chars);
                }
                i += 1;
            }
            "--allow-destructive" => {
                cfg.allow_destructive = true;
            }
            _ => {}
        }
        i += 1;
    }
    cfg.workdir = std::fs::canonicalize(&cfg.workdir).unwrap_or(cfg.workdir);

    const MAX_MCP_LINE_BYTES: usize = 4 * 1024 * 1024;
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let mut reader = stdin.lock();
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let mut oversized = false;
        let mut read_any = false;
        loop {
            let avail = reader.fill_buf().map_err(|e| e.to_string())?;
            if avail.is_empty() {
                break;
            }
            read_any = true;
            if let Some(nl) = avail.iter().position(|&b| b == b'\n') {
                let take = nl + 1;
                if buf.len().saturating_add(take) <= MAX_MCP_LINE_BYTES {
                    buf.extend_from_slice(&avail[..take]);
                } else {
                    oversized = true;
                }
                reader.consume(take);
                break;
            }
            let len = avail.len();
            if buf.len().saturating_add(len) <= MAX_MCP_LINE_BYTES {
                buf.extend_from_slice(avail);
            } else {
                oversized = true;
            }
            reader.consume(len);
        }
        if !read_any {
            break;
        }
        if oversized {
            let resp = error_response(&Value::Null, -32600, "request exceeds 4 MiB limit");
            out.write_all(resp.to_json().as_bytes()).map_err(|e| e.to_string())?;
            out.write_all(b"\n").map_err(|e| e.to_string())?;
            out.flush().map_err(|e| e.to_string())?;
            continue;
        }
        let line = String::from_utf8_lossy(&buf);
        if line.trim().is_empty() {
            continue;
        }
        let req = match crate::json::parse(&line) {
            Ok(v) => v,
            Err(e) => {
                let resp = error_response(&Value::Null, -32700, &format!("parse error: {e}"));
                out.write_all(resp.to_json().as_bytes()).map_err(|e| e.to_string())?;
                out.write_all(b"\n").map_err(|e| e.to_string())?;
                out.flush().map_err(|e| e.to_string())?;
                continue;
            }
        };
        if let Some(resp) = handle_request(&cfg, req) {
            out.write_all(resp.to_json().as_bytes()).map_err(|e| e.to_string())?;
            out.write_all(b"\n").map_err(|e| e.to_string())?;
            out.flush().map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(json: &str) -> Value {
        crate::json::parse(json).unwrap()
    }

    #[test]
    fn notification_gets_no_response() {
        let cfg = Config::default();
        assert!(handle_request(&cfg, req(r#"{"jsonrpc":"2.0","method":"foo/bar"}"#)).is_none());
        assert!(handle_request(&cfg, req(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)).is_none());
    }

    #[test]
    fn unknown_request_gets_error_response() {
        let cfg = Config::default();
        let resp = handle_request(
            &cfg,
            req(r#"{"jsonrpc":"2.0","id":7,"method":"foo/bar"}"#),
        )
        .unwrap();
        assert_eq!(resp.get_num("id"), Some(7.0));
        assert!(resp.get("error").is_some());
    }

    #[test]
    fn requests_still_answer() {
        let cfg = Config::default();
        let resp = handle_request(&cfg, req(r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#)).unwrap();
        assert!(resp.get("result").is_some());
        let resp =
            handle_request(&cfg, req(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#)).unwrap();
        let tools = resp
            .get("result")
            .and_then(|r| r.get("tools"))
            .and_then(|t| t.as_arr())
            .unwrap();
        assert_eq!(tools.len(), 2);
        assert_eq!(tools[0].get_str("name"), Some("bash"));
        assert_eq!(tools[1].get_str("name"), Some("repo_map"));
    }

    #[test]
    fn repo_map_tool_and_parse_error_shape() {
        let dir = std::env::temp_dir().join(format!("folk-mcp-rm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("lib.rs"), "pub fn mcp_marker() {}\n").unwrap();
        let cfg = Config {
            workdir: dir.clone(),
            ..Config::default()
        };
        let resp = handle_request(
            &cfg,
            req(r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"repo_map","arguments":{"query":"mcp_marker"}}}"#),
        )
        .unwrap();
        let text = resp
            .get("result")
            .and_then(|r| r.get("content"))
            .and_then(|c| c.as_arr())
            .and_then(|a| a.first())
            .and_then(|x| x.get_str("text"))
            .unwrap_or("");
        assert!(text.contains("mcp_marker"));
        let pe = error_response(&Value::Null, -32700, "parse error: bad");
        assert_eq!(pe.get("error").and_then(|e| e.get_num("code")), Some(-32700.0));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
