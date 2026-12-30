use crate::agent::{self, AgentEvent, Config};
use crate::json::Value;
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};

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

fn notification(method: &str, params: Value) -> Value {
    obj(vec![
        ("jsonrpc", Value::Str("2.0".into())),
        ("method", Value::Str(method.into())),
        ("params", params),
    ])
}

fn update_params(session_id: &str, update: Value) -> Value {
    obj(vec![
        ("sessionId", Value::Str(session_id.into())),
        ("update", update),
    ])
}

#[derive(Clone)]
struct Session {
    id: String,
    cwd: PathBuf,
    session_dir: PathBuf,
}

struct Agent {
    sessions: HashMap<String, Session>,
    initialized: bool,
    active_cancels: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
}

impl Agent {
    #[cfg(test)]
    fn new() -> Self {
        Self::with_cancels(Arc::new(Mutex::new(HashMap::new())))
    }

    fn with_cancels(active_cancels: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>) -> Self {
        Self {
            sessions: HashMap::new(),
            initialized: false,
            active_cancels,
        }
    }

    fn handle(&mut self, req: Value, out: &mut (dyn Write + Send)) -> Result<(), String> {
        let has_id = req.get("id").is_some();
        let id = req.get("id").cloned().unwrap_or(Value::Null);
        let method = req.get_str("method").unwrap_or("");
        let params = req.get("params").cloned().unwrap_or(Value::Null);
        match method {
            "initialize" => {
                let protocol_version = params.get_num("protocolVersion");
                let protocol_ok = matches!(
                    protocol_version,
                    Some(v) if v > 0.0 && v.fract() == 0.0
                );
                let caps_ok = params.get("clientCapabilities").is_some();
                if !protocol_ok || !caps_ok {
                    return write_response(
                        out,
                        error_response(&id, -32600, "invalid initialize params"),
                    );
                }
                self.initialized = true;
                write_response(
                    out,
                    result_response(
                        &id,
                        obj(vec![
                            ("protocolVersion", Value::Num(1.0)),
                            (
                                "agentInfo",
                                obj(vec![
                                    ("name", Value::Str("folk".into())),
                                    ("version", Value::Str(env!("CARGO_PKG_VERSION").into())),
                                ]),
                            ),
                            (
                                "agentCapabilities",
                                obj(vec![
                                    ("loadSession", Value::Bool(true)),
                                    (
                                        "promptCapabilities",
                                        obj(vec![
                                            ("image", Value::Bool(false)),
                                            ("embeddedContext", Value::Bool(false)),
                                        ]),
                                    ),
                                    (
                                        "mcpCapabilities",
                                        obj(vec![
                                            ("http", Value::Bool(false)),
                                            ("sse", Value::Bool(false)),
                                        ]),
                                    ),
                                ]),
                            ),
                            ("authMethods", Value::Arr(vec![])),
                        ]),
                    ),
                )
            }
            "session/new" => {
                if !self.initialized {
                    return write_response(
                        out,
                        error_response(&id, -32600, "initialize first"),
                    );
                }
                let cwd = params
                    .get_str("cwd")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from("."));
                let session_dir = agent::new_session_dir(None);
                let session_id = session_dir
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "session".into());
                self.sessions.insert(
                    session_id.clone(),
                    Session {
                        id: session_id.clone(),
                        cwd: cwd.clone(),
                        session_dir: session_dir.clone(),
                    },
                );
                write_response(
                    out,
                    result_response(
                        &id,
                        obj(vec![("sessionId", Value::Str(session_id))]),
                    ),
                )
            }
            "session/load" => {
                if !self.initialized {
                    return write_response(
                        out,
                        error_response(&id, -32600, "initialize first"),
                    );
                }
                let session_id = params.get_str("sessionId").unwrap_or("");
                if !self.sessions.contains_key(session_id) {
                    match load_persisted_session(session_id) {
                        Some(session_dir) => {
                            let cwd = load_session_cwd(&session_dir);
                            self.sessions.insert(
                                session_id.to_string(),
                                Session {
                                    id: session_id.to_string(),
                                    cwd,
                                    session_dir,
                                },
                            );
                        }
                        None => {
                            return write_response(
                                out,
                                error_response(&id, -32602, "unknown session"),
                            );
                        }
                    }
                }
                write_response(out, result_response(&id, obj(vec![])))
            }
            "session/prompt" => {
                if !self.initialized {
                    return write_response(
                        out,
                        error_response(&id, -32600, "initialize first"),
                    );
                }
                let session_id = params.get_str("sessionId").unwrap_or("").to_string();
                let session = match self.sessions.get(&session_id) {
                    Some(s) => s.clone(),
                    None => {
                        return write_response(
                            out,
                            error_response(&id, -32602, "unknown session"),
                        );
                    }
                };
                let cancel = Arc::new(AtomicBool::new(false));
                self.active_cancels
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(session_id.clone(), Arc::clone(&cancel));
                let prompt_text = extract_text(params.get("prompt").unwrap_or(&Value::Null));
                let prompt_res = run_prompt(&session, prompt_text, Arc::clone(&cancel), out);
                self.active_cancels
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&session_id);
                let stop_reason = match prompt_res {
                    Ok(reason) => reason,
                    Err(e) => {
                        return write_response(
                            out,
                            error_response(&id, -32603, &format!("prompt failed: {}", e)),
                        );
                    }
                };
                // Final result after streamed updates.
                write_response(
                    out,
                    result_response(
                        &id,
                        obj(vec![("stopReason", Value::Str(stop_reason.into()))]),
                    ),
                )
            }
            "session/cancel" => {
                let session_id = params.get_str("sessionId").unwrap_or("");
                if let Some(flag) = self
                    .active_cancels
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(session_id)
                {
                    flag.store(true, Ordering::SeqCst);
                }
                Ok(())
            }
            _ if method.starts_with("session/") => {
                if !has_id {
                    return Ok(());
                }
                write_response(
                    out,
                    error_response(&id, -32601, &format!("method not found: {}", method)),
                )
            }
            _ => {
                if !has_id {
                    return Ok(());
                }
                write_response(
                    out,
                    error_response(&id, -32601, &format!("method not found: {}", method)),
                )
            }
        }
    }
}

fn write_response(out: &mut dyn Write, resp: Value) -> Result<(), String> {
    out.write_all(resp.to_json().as_bytes()).map_err(|e| e.to_string())?;
    out.write_all(b"\n").map_err(|e| e.to_string())?;
    out.flush().map_err(|e| e.to_string())
}

fn extract_text(prompt: &Value) -> String {
    match prompt {
        Value::Arr(blocks) => blocks
            .iter()
            .filter_map(|b| {
                if b.get_str("type").map(|t| t == "text").unwrap_or(false) {
                    b.get_str("text").map(|s| s.to_string())
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Str(s) => s.clone(),
        _ => String::new(),
    }
}

fn load_persisted_session(session_id: &str) -> Option<PathBuf> {
    if session_id.is_empty()
        || session_id == "."
        || session_id == ".."
        || session_id.contains('/')
        || session_id.contains('\\')
        || session_id.contains('\0')
    {
        return None;
    }
    let dir = crate::agent::folk_home_dir()
        .join("sessions")
        .join(session_id);
    if dir.join("transcript.json").is_file() {
        return Some(dir);
    }
    None
}

fn load_session_cwd(session_dir: &std::path::Path) -> PathBuf {
    let raw = match std::fs::read_to_string(session_dir.join("meta.json")) {
        Ok(r) => r,
        Err(_) => return PathBuf::from("."),
    };
    match crate::json::parse(&raw) {
        Ok(v) => v
            .get_str("cwd")
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(".")),
        Err(_) => PathBuf::from("."),
    }
}

fn run_prompt(
    session: &Session,
    prompt_text: String,
    cancel: Arc<AtomicBool>,
    out: &mut (dyn Write + Send),
) -> Result<&'static str, String> {
    let mut cfg = Config::from_env();
    cfg.workdir = session.cwd.clone();
    cfg.session_dir = Some(session.session_dir.clone());
    agent::apply_project_config(
        &mut cfg,
        agent::env_var("LOOP_MODE").is_some(),
        agent::env_var("REASONING_EFFORT").is_some(),
    );
    let transcript_path = session.session_dir.join("transcript.json");
    // Continue the session: reload prior turns persisted by earlier prompts.
    let _writer = agent::session_writer(&cfg)?;
    let initial = agent::load_or_init_messages_for_config(
        &transcript_path,
        &cfg,
        prompt_text,
        false,
        false,
    );
    let out = std::sync::Mutex::new(out);
    let streamed = std::sync::atomic::AtomicBool::new(false);
    let next_call_id = std::sync::atomic::AtomicUsize::new(0);
    let pending_calls: std::sync::Mutex<std::collections::VecDeque<String>> =
        std::sync::Mutex::new(std::collections::VecDeque::new());
    let result = agent::run_agent_with_loop(&cfg, initial, &|ev: &AgentEvent| {
        match ev {
            AgentEvent::ToolCall { n, name, command } => {
                let k = next_call_id.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                let call_id = format!("tc-{}-{}", n, k);
                pending_calls
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push_back(call_id.clone());
                let kind = if name == "bash" { "execute" } else { "other" };
                let _ = write_response(
                    &mut **out.lock().unwrap_or_else(|e| e.into_inner()),
                    notification(
                        "session/update",
                        update_params(
                            &session.id,
                            obj(vec![
                                ("sessionUpdate", Value::Str("tool_call".into())),
                                ("toolCallId", Value::Str(call_id)),
                                ("title", Value::Str(name.clone())),
                                ("kind", Value::Str(kind.into())),
                                ("status", Value::Str("pending".into())),
                                (
                                    "content",
                                    Value::Arr(vec![obj(vec![
                                        ("type", Value::Str("text".into())),
                                        ("text", Value::Str(command.clone())),
                                    ])]),
                                ),
                            ]),
                        ),
                    ),
                );
            }
            AgentEvent::ToolResult { n, output } => {
                let call_id = pending_calls
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .pop_front()
                    .unwrap_or_else(|| format!("tc-{}", n));
                let _ = write_response(
                    &mut **out.lock().unwrap_or_else(|e| e.into_inner()),
                    notification(
                        "session/update",
                        update_params(
                            &session.id,
                            obj(vec![
                                ("sessionUpdate", Value::Str("tool_call_update".into())),
                                ("toolCallId", Value::Str(call_id)),
                                ("status", Value::Str("completed".into())),
                                (
                                    "content",
                                    Value::Arr(vec![obj(vec![
                                        ("type", Value::Str("text".into())),
                                        ("text", Value::Str(output.clone())),
                                    ])]),
                                ),
                            ]),
                        ),
                    ),
                );
            }
            AgentEvent::Delta { text } => {
                streamed.store(true, std::sync::atomic::Ordering::Relaxed);
                let _ = write_response(
                    &mut **out.lock().unwrap_or_else(|e| e.into_inner()),
                    notification(
                        "session/update",
                        update_params(
                            &session.id,
                            obj(vec![
                                ("sessionUpdate", Value::Str("agent_message_chunk".into())),
                                (
                                    "content",
                                    obj(vec![
                                        ("type", Value::Str("text".into())),
                                        ("text", Value::Str(text.clone())),
                                    ]),
                                ),
                            ]),
                        ),
                    ),
                );
            }
            AgentEvent::Reasoning { text } => {
                let _ = write_response(
                    &mut **out.lock().unwrap_or_else(|e| e.into_inner()),
                    notification(
                        "session/update",
                        update_params(
                            &session.id,
                            obj(vec![
                                ("sessionUpdate", Value::Str("agent_thought_chunk".into())),
                                (
                                    "content",
                                    obj(vec![
                                        ("type", Value::Str("text".into())),
                                        ("text", Value::Str(text.clone())),
                                    ]),
                                ),
                            ]),
                        ),
                    ),
                );
            }
            AgentEvent::Final { text } => {
                if !streamed.load(std::sync::atomic::Ordering::Relaxed) {
                    let _ = write_response(
                        &mut **out.lock().unwrap_or_else(|e| e.into_inner()),
                        notification(
                            "session/update",
                            update_params(
                                &session.id,
                                obj(vec![
                                    (
                                        "sessionUpdate",
                                        Value::Str("agent_message_chunk".into()),
                                    ),
                                    (
                                        "content",
                                        obj(vec![
                                            ("type", Value::Str("text".into())),
                                            ("text", Value::Str(text.clone())),
                                        ]),
                                    ),
                                ]),
                            ),
                        ),
                    );
                }
            }
            _ => {}
        }
    }, agent::AgentHooks {
        cancel: Some(Arc::clone(&cancel)),
        ..agent::AgentHooks::default()
    });
    match result {
        Ok(()) => Ok(if cancel.load(Ordering::SeqCst) {
            "cancelled"
        } else {
            "end_turn"
        }),
        Err(e) if e == crate::http::CANCELLED_ERR => Ok("cancelled"),
        Err(e) => Err(e),
    }
}

struct SharedStdout(Arc<Mutex<std::io::Stdout>>);

impl Write for SharedStdout {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).flush()
    }
}

fn parse_error_response(err: &str) -> Value {
    error_response(&Value::Null, -32700, &format!("parse error: {err}"))
}

pub fn run() -> Result<(), String> {
    const MAX_ACP_LINE_BYTES: usize = 4 * 1024 * 1024;
    const MAX_ACP_QUEUE: usize = 16;
    let stdin = std::io::stdin();
    let stdout = Arc::new(Mutex::new(std::io::stdout()));
    let active_cancels: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let queued_cancels: Arc<Mutex<std::collections::HashSet<String>>> =
        Arc::new(Mutex::new(std::collections::HashSet::new()));
    let (tx, rx) = mpsc::sync_channel::<Value>(MAX_ACP_QUEUE);
    let worker_out = Arc::clone(&stdout);
    let worker_cancels = Arc::clone(&active_cancels);
    let worker_queued_cancels = Arc::clone(&queued_cancels);
    let worker = std::thread::spawn(move || -> Result<(), String> {
        let mut agent = Agent::with_cancels(worker_cancels);
        let mut writer = SharedStdout(worker_out);
        while let Ok(req) = rx.recv() {
            if req.get_str("method") == Some("session/prompt") {
                if let Some(sid) = req.get("params").and_then(|p| p.get_str("sessionId")) {
                    let was_cancelled = worker_queued_cancels
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(sid);
                    if was_cancelled {
                        let id = req.get("id").cloned().unwrap_or(Value::Null);
                        write_response(
                            &mut writer,
                            result_response(&id, obj(vec![("stopReason", Value::Str("cancelled".into()))])),
                        )?;
                        continue;
                    }
                }
            }
            agent.handle(req, &mut writer)?;
        }
        Ok(())
    });
    let mut main_writer = SharedStdout(stdout);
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
                if buf.len().saturating_add(take) <= MAX_ACP_LINE_BYTES {
                    buf.extend_from_slice(&avail[..take]);
                } else {
                    oversized = true;
                }
                reader.consume(take);
                break;
            }
            let len = avail.len();
            if buf.len().saturating_add(len) <= MAX_ACP_LINE_BYTES {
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
            write_response(
                &mut main_writer,
                error_response(&Value::Null, -32600, "request exceeds 4 MiB limit"),
            )?;
            continue;
        }
        let line = String::from_utf8_lossy(&buf);
        if line.trim().is_empty() {
            continue;
        }
        let req = match crate::json::parse(&line) {
            Ok(v) => v,
            Err(e) => {
                write_response(&mut main_writer, parse_error_response(&e))?;
                continue;
            }
        };
        if req.get_str("method") == Some("session/cancel") {
            let sid = req
                .get("params")
                .and_then(|p| p.get_str("sessionId"))
                .unwrap_or("");
            if !sid.is_empty() {
                let mut found = false;
                if let Some(flag) = active_cancels
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(sid)
                {
                    flag.store(true, Ordering::SeqCst);
                    found = true;
                }
                if !found {
                    queued_cancels
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .insert(sid.to_string());
                }
            }
            continue;
        }
        match tx.try_send(req) {
            Ok(()) => {}
            Err(mpsc::TrySendError::Full(rejected)) => {
                if let Some(id) = rejected.get("id") {
                    write_response(
                        &mut main_writer,
                        error_response(id, -32000, "server busy: request queue full"),
                    )?;
                }
            }
            Err(mpsc::TrySendError::Disconnected(_)) => break,
        }
    }
    drop(tx);
    worker
        .join()
        .unwrap_or_else(|_| Err("acp worker thread panicked".to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(json: &str) -> Value {
        crate::json::parse(json).unwrap()
    }

    fn handle_str(agent: &mut Agent, json: &str) -> String {
        let mut out: Vec<u8> = Vec::new();
        agent.handle(req(json), &mut out).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn unknown_notification_gets_no_response() {
        let mut agent = Agent::new();
        let out = handle_str(&mut agent, r#"{"jsonrpc":"2.0","method":"foo/bar"}"#);
        assert!(out.is_empty());
        let out = handle_str(&mut agent, r#"{"jsonrpc":"2.0","method":"session/unknown"}"#);
        assert!(out.is_empty());
    }

    #[test]
    fn unknown_request_gets_error_with_id() {
        let mut agent = Agent::new();
        let out = handle_str(&mut agent, r#"{"jsonrpc":"2.0","id":4,"method":"ping"}"#);
        assert!(out.contains("\"id\":4"));
        assert!(out.contains("-32601"));
    }

    #[test]
    fn initialize_advertises_only_implemented_capabilities() {
        let mut agent = Agent::new();
        let out = handle_str(
            &mut agent,
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":1,"clientCapabilities":{}}}"#,
        );
        assert!(out.contains("\"loadSession\":true"));
        assert!(out.contains("\"image\":false"));
        assert!(out.contains("\"embeddedContext\":false"));
        assert!(out.contains("\"http\":false"));
        assert!(out.contains("\"sse\":false"));
    }

    #[test]
    fn session_load_unknown_returns_invalid_params() {
        let mut agent = Agent::new();
        let _ = handle_str(
            &mut agent,
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":1,"clientCapabilities":{}}}"#,
        );
        let out = handle_str(
            &mut agent,
            r#"{"jsonrpc":"2.0","id":2,"method":"session/load","params":{"sessionId":"definitely-missing-session-id"}}"#,
        );
        assert!(out.contains("-32602"));
    }

    #[test]
    fn transcript_messages_reload_from_disk() {
        let mut path = std::env::temp_dir();
        path.push(format!(
            "folk-acp-transcript-{}-{}.jsonl",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::write(
            &path,
            "{\"role\":\"system\",\"content\":\"s\"}\n{\"role\":\"user\",\"content\":\"A\"}\n",
        )
        .unwrap();
        let msgs = agent::load_transcript_file(&path);
        let _ = std::fs::remove_file(&path);
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[1].get_str("content"), Some("A"));
    }

    #[test]
    fn session_cwd_reads_meta_json() {
        let mut dir = std::env::temp_dir();
        dir.push(format!(
            "folk-acp-meta-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("meta.json"), r#"{"cwd":"/tmp/project"}"#).unwrap();
        let cwd = load_session_cwd(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(cwd, PathBuf::from("/tmp/project"));
    }

    #[test]
    fn parse_error_and_preset_cancel_return_cleanly() {
        let err = parse_error_response("bad json");
        assert_eq!(err.get("error").and_then(|e| e.get_num("code")), Some(-32700.0));
        assert!(matches!(err.get("id"), Some(Value::Null)));

        let dir = std::env::temp_dir().join(format!("folk-acp-cancel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sess = Session {
            id: "s1".into(),
            cwd: dir.clone(),
            session_dir: dir.clone(),
        };
        let flag = Arc::new(AtomicBool::new(true));
        let mut out: Vec<u8> = Vec::new();
        let reason = run_prompt(&sess, "hi".into(), flag, &mut out).unwrap();
        assert_eq!(reason, "cancelled");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
