use crate::agent::{self, AgentEvent, Config};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;

const MAX_BODY_BYTES: usize = 64 * 1024;
const MAX_HEADER_LINE_BYTES: usize = 8 * 1024;
const MAX_HEADERS: usize = 64;
const MAX_WEB_CONNS: usize = 16;
const MAX_RENDERED_TURNS: usize = 200;

static ACTIVE_CONNS: AtomicUsize = AtomicUsize::new(0);

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn csrf_token() -> &'static str {
    static TOKEN: OnceLock<String> = OnceLock::new();
    TOKEN.get_or_init(|| {
        let mut bytes = [0u8; 16];
        let mut f = fs::File::open("/dev/urandom")
            .expect("folk web requires /dev/urandom for CSRF token entropy");
        f.read_exact(&mut bytes)
            .expect("folk web failed reading /dev/urandom for CSRF token");
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    })
}

fn host_allowed(host: Option<&str>, port: u16) -> bool {
    let Some(h) = host else {
        return false;
    };
    let h = h.trim().to_ascii_lowercase();
    h == format!("127.0.0.1:{port}")
        || h == format!("localhost:{port}")
        || h == format!("[::1]:{port}")
        || h == "127.0.0.1"
        || h == "localhost"
        || h == "[::1]"
}

fn origin_allowed(origin: Option<&str>, port: u16) -> bool {
    match origin {
        None => true,
        Some(o) => {
            let trimmed = o.trim().trim_end_matches('/');
            trimmed == format!("http://127.0.0.1:{port}")
                || trimmed == format!("http://localhost:{port}")
        }
    }
}

fn render_page(cfg: &Config, session_dir: &PathBuf, transcript: &[String], last_result: &str) -> String {
    let mut lines_html = String::new();
    for line in transcript {
        lines_html.push_str(&format!(
            "<div class=\"entry\">{}</div>\n",
            escape_html(line)
        ));
    }
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>folk</title>\
         <style>body{{font-family:monospace;margin:2rem;max-width:900px}} \
         textarea{{width:100%;height:80px}} .entry{{border-bottom:1px solid #ccc;padding:.4rem 0}} \
         .result{{background:#eef;padding:1rem;margin:1rem 0;white-space:pre-wrap}}</style></head><body>\
         <h1>folk</h1>\
         <p>model: {} · base: {} · workdir: {} · session: {}</p>\
         <form method=\"post\" action=\"/run\">\
         <input type=\"hidden\" name=\"csrf\" value=\"{}\">\
         <textarea name=\"task\" placeholder=\"Task for the agent...\"></textarea><br>\
         <button type=\"submit\">Run</button></form>\
         <h2>Last result</h2><div class=\"result\">{}</div>\
         <h2>Transcript</h2><div>{}</div>\
         </body></html>",
        escape_html(&cfg.model),
        escape_html(&cfg.base_url),
        escape_html(&cfg.workdir.display().to_string()),
        escape_html(&session_dir.display().to_string()),
        escape_html(csrf_token()),
        escape_html(last_result),
        lines_html
    )
}

fn load_transcript(session_dir: &PathBuf) -> Vec<String> {
    let msgs = agent::load_transcript_file(&session_dir.join("transcript.json"));
    let start = msgs.len().saturating_sub(MAX_RENDERED_TURNS);
    let mut out = Vec::with_capacity(msgs.len().saturating_sub(start) + 1);
    if start > 0 {
        out.push(format!("... ({start} earlier messages omitted) ..."));
    }
    for v in &msgs[start..] {
        let role = v.get_str("role").unwrap_or("?");
        let content = agent::message_display_line(v);
        let tool = v
            .get("tool_calls")
            .and_then(|tc| tc.as_arr())
            .and_then(|arr| arr.first())
            .map(|tc| {
                tc.get("function")
                    .and_then(|f| f.get_str("name"))
                    .map(|n| format!("[tool {}]", n))
                    .unwrap_or_else(|| "[tool]".into())
            })
            .unwrap_or_default();
        if tool.is_empty() {
            out.push(format!("{}: {}", role, content));
        } else {
            out.push(format!("{}: {} {}", role, tool, content));
        }
    }
    out
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn decode_component(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                match (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2])) {
                    (Some(hi), Some(lo)) => {
                        out.push((hi << 4) | lo);
                        i += 3;
                    }
                    _ => {
                        // Invalid escape: keep the percent sign literally.
                        out.push(b'%');
                        i += 1;
                    }
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn form_value(body: &str, key: &str) -> String {
    body.split('&')
        .find_map(|kv| {
            let (k, v) = kv.split_once('=')?;
            if k == key {
                Some(decode_component(v))
            } else {
                None
            }
        })
        .unwrap_or_default()
}

struct RequestError {
    status: u16,
    message: String,
}

impl RequestError {
    fn bad(message: impl Into<String>) -> Self {
        Self {
            status: 400,
            message: message.into(),
        }
    }

    fn too_large(message: impl Into<String>) -> Self {
        Self {
            status: 413,
            message: message.into(),
        }
    }
}

fn read_bounded_line(reader: &mut BufReader<&TcpStream>) -> Result<String, RequestError> {
    let mut buf = Vec::new();
    loop {
        let avail = reader
            .fill_buf()
            .map_err(|e| RequestError::bad(format!("cannot read request: {}", e)))?;
        if avail.is_empty() {
            break;
        }
        if let Some(nl) = avail.iter().position(|&b| b == b'\n') {
            let take = nl + 1;
            if buf.len().saturating_add(take) > MAX_HEADER_LINE_BYTES {
                return Err(RequestError::too_large("header line too large"));
            }
            buf.extend_from_slice(&avail[..take]);
            reader.consume(take);
            break;
        }
        let len = avail.len();
        if buf.len().saturating_add(len) > MAX_HEADER_LINE_BYTES {
            return Err(RequestError::too_large("header line too large"));
        }
        buf.extend_from_slice(avail);
        reader.consume(len);
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

fn read_request(
    stream: &TcpStream,
) -> Result<(String, String, Option<String>, Option<String>, String), RequestError> {
    let mut reader = BufReader::new(stream);
    let first = read_bounded_line(&mut reader)?.trim().to_string();
    let parts: Vec<&str> = first.split_whitespace().collect();
    if parts.len() < 3 {
        return Err(RequestError::bad("bad request line"));
    }
    let method = parts[0].to_string();
    let path = parts[1].to_string();
    let mut content_length: Option<usize> = None;
    let mut origin: Option<String> = None;
    let mut host: Option<String> = None;
    let mut chunked = false;
    let mut header_count = 0usize;
    loop {
        let line_raw = read_bounded_line(&mut reader)?;
        let line = line_raw.trim();
        if line.is_empty() {
            break;
        }
        header_count += 1;
        if header_count > MAX_HEADERS {
            return Err(RequestError::bad("too many headers"));
        }
        let (name, value) = match line.split_once(':') {
            Some(pair) => pair,
            None => return Err(RequestError::bad("malformed header")),
        };
        let name = name.trim().to_ascii_lowercase();
        let value = value.trim();
        if name == "content-length" {
            let n = value
                .parse::<usize>()
                .map_err(|_| RequestError::bad("invalid Content-Length"))?;
            if let Some(prev) = content_length {
                if prev != n {
                    return Err(RequestError::bad("conflicting Content-Length"));
                }
            }
            content_length = Some(n);
        } else if name == "origin" {
            origin = Some(value.to_string());
        } else if name == "host" {
            host = Some(value.to_string());
        } else if name == "transfer-encoding" && value.to_ascii_lowercase().contains("chunked") {
            chunked = true;
        }
    }
    if chunked {
        return Err(RequestError::bad(
            "Transfer-Encoding: chunked is not supported",
        ));
    }
    let content_length = content_length.unwrap_or(0);
    if content_length > MAX_BODY_BYTES {
        return Err(RequestError::too_large("request body too large"));
    }
    let mut body = String::new();
    if content_length > 0 {
        let mut buf = vec![0u8; content_length];
        reader
            .read_exact(&mut buf)
            .map_err(|e| RequestError::bad(format!("incomplete request body: {}", e)))?;
        body = String::from_utf8_lossy(&buf).into_owned();
    }
    Ok((method, path, host, origin, body))
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        413 => "Payload Too Large",
        503 => "Service Unavailable",
        _ => "Error",
    }
}

fn respond(stream: &TcpStream, status: u16, body: &str) -> Result<(), String> {
    let mut s = stream;
    let header = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        status,
        reason_phrase(status),
        body.len()
    );
    s.write_all(header.as_bytes()).map_err(|e| e.to_string())?;
    s.write_all(body.as_bytes()).map_err(|e| e.to_string())?;
    s.flush().map_err(|e| e.to_string())
}

fn run_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

fn handle_conn(stream: TcpStream, cfg: Config, session_dir: PathBuf, port: u16) -> Result<(), String> {
    let (method, path, host, origin, body) = match read_request(&stream) {
        Ok(req) => req,
        Err(e) => {
            let page = format!("<html><body>{}</body></html>", escape_html(&e.message));
            return respond(&stream, e.status, &page);
        }
    };
    if !host_allowed(host.as_deref(), port) {
        return respond(&stream, 403, "<html><body>forbidden host</body></html>");
    }
    match (method.as_str(), path.as_str()) {
        ("GET", "/") => {
            let transcript = load_transcript(&session_dir);
            let page = render_page(&cfg, &session_dir, &transcript, "");
            respond(&stream, 200, &page)
        }
        ("POST", "/run") => {
            if !origin_allowed(origin.as_deref(), port) || form_value(&body, "csrf") != csrf_token() {
                return respond(&stream, 403, "<html><body>forbidden</body></html>");
            }
            let task = form_value(&body, "task");
            if task.trim().is_empty() {
                let page = render_page(&cfg, &session_dir, &load_transcript(&session_dir), "");
                return respond(&stream, 400, &page);
            }
            // Long agent runs can exceed the initial 15s socket timeout.
            let _ = stream.set_write_timeout(None);
            // Serialize runs so concurrent POSTs cannot interleave turns or
            // overwrite each other's transcript.
            let guard = run_lock().lock().unwrap_or_else(|e| e.into_inner());
            let transcript_path = session_dir.join("transcript.json");
            let _writer = match agent::session_writer(&cfg) {
                Ok(guard) => guard,
                Err(e) => {
                    let page = render_page(&cfg, &session_dir, &load_transcript(&session_dir), &e);
                    return respond(&stream, 409, &page);
                }
            };
            let initial = agent::load_or_init_messages_for_config(
                &transcript_path,
                &cfg,
                task,
                false,
                false,
            );
            let final_text = std::sync::Mutex::new(Option::<String>::None);
            let result = agent::run_agent_with_loop(
                &cfg,
                initial,
                &|ev: &AgentEvent| {
                    if let AgentEvent::Final { text } = ev {
                        *final_text.lock().unwrap_or_else(|e| e.into_inner()) = Some(text.clone());
                    }
                },
                agent::AgentHooks::default(),
            );
            let last_result = match result {
                Ok(()) => final_text
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone()
                    .unwrap_or_default(),
                Err(e) => format!("error: {}", e),
            };
            let page = render_page(
                &cfg,
                &session_dir,
                &load_transcript(&session_dir),
                &last_result,
            );
            drop(guard);
            respond(&stream, 200, &page)
        }
        _ => respond(&stream, 404, "<html><body>not found</body></html>"),
    }
}

pub fn run(port: u16, mut cfg: Config, session_dir: PathBuf) -> Result<(), String> {
    cfg.session_dir = Some(session_dir.clone());
    let listener = TcpListener::bind(("127.0.0.1", port))
        .map_err(|e| format!("cannot bind 127.0.0.1:{}: {}", port, e))?;
    println!("folk web listening on http://127.0.0.1:{}", port);
    for stream in listener.incoming() {
        match stream {
            Ok(s) => {
                let _ = s.set_read_timeout(Some(Duration::from_secs(15)));
                let _ = s.set_write_timeout(Some(Duration::from_secs(15)));
                if ACTIVE_CONNS.fetch_add(1, Ordering::AcqRel) >= MAX_WEB_CONNS {
                    ACTIVE_CONNS.fetch_sub(1, Ordering::Release);
                    let _ = respond(&s, 503, "<html><body>server busy</body></html>");
                    continue;
                }
                let cfg = cfg.clone();
                let session_dir = session_dir.clone();
                thread::spawn(move || {
                    struct ConnGuard;
                    impl Drop for ConnGuard {
                        fn drop(&mut self) {
                            ACTIVE_CONNS.fetch_sub(1, Ordering::Release);
                        }
                    }
                    let _guard = ConnGuard;
                    if let Err(e) = handle_conn(s, cfg, session_dir, port) {
                        eprintln!("folk web: {}", e);
                    }
                });
            }
            Err(e) => eprintln!("folk web: accept error: {}", e),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn form_task_decodes_utf8_and_markup() {
        let task = form_value("task=caf%C3%A9+%E2%9C%93+%3Cb%3Ex%3C%2Fb%3E", "task");
        assert_eq!(task, "café ✓ <b>x</b>");
    }

    #[test]
    fn invalid_percent_kept_literally() {
        assert_eq!(decode_component("100%"), "100%");
        assert_eq!(decode_component("%zz%2"), "%zz%2");
        assert_eq!(decode_component("a+b"), "a b");
    }

    #[test]
    fn render_page_escapes_paths() {
        let cfg = Config {
            model: "<m>".into(),
            base_url: "&b".into(),
            workdir: PathBuf::from("/tmp/<img src=x>"),
            ..Config::default()
        };
        let page = render_page(&cfg, &PathBuf::from("/tmp/\"s\""), &[], "<r>");
        assert!(page.contains("/tmp/&lt;img src=x&gt;"));
        assert!(page.contains("/tmp/&quot;s&quot;"));
        assert!(!page.contains("<img src=x>"));
        assert!(!page.contains("<r>"));
    }

    #[test]
    fn respond_reason_phrases() {
        assert_eq!(reason_phrase(200), "OK");
        assert_eq!(reason_phrase(400), "Bad Request");
        assert_eq!(reason_phrase(403), "Forbidden");
        assert_eq!(reason_phrase(404), "Not Found");
        assert_eq!(reason_phrase(413), "Payload Too Large");
    }

    #[test]
    fn post_run_enforces_csrf_and_origin_and_loads_multimodal_transcript() {
        let dir = std::env::temp_dir().join(format!("folk-web-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mm = r#"{"role":"user","content":[{"type":"text","text":"look"},{"type":"folk_image","name":"a.png","mime":"image/png","path":"/tmp/a.png"}]}"#;
        fs::write(dir.join("transcript.json"), format!("{mm}\n")).unwrap();
        let lines = load_transcript(&dir);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("[IMG a.png]") && lines[0].contains("look"));

        let send = |raw_req: String, cfg: Config, sd: PathBuf| -> String {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let srv = thread::spawn(move || {
                let (s, _) = listener.accept().unwrap();
                handle_conn(s, cfg, sd, 9999).unwrap();
            });
            let mut client = TcpStream::connect(addr).unwrap();
            client.write_all(raw_req.as_bytes()).unwrap();
            let mut resp = String::new();
            client.read_to_string(&mut resp).unwrap();
            srv.join().unwrap();
            resp
        };

        let cfg = Config::default();
        let r1 = send(
            "POST /run HTTP/1.1\r\nHost: 127.0.0.1:9999\r\nContent-Length: 7\r\n\r\ntask=hi".into(),
            cfg.clone(),
            dir.clone(),
        );
        assert!(r1.starts_with("HTTP/1.1 403"));

        let body = format!("csrf={}&task=", csrf_token());
        let r2 = send(
            format!("POST /run HTTP/1.1\r\nHost: 127.0.0.1:9999\r\nOrigin: https://evil.example\r\nContent-Length: {}\r\n\r\n{body}", body.len()),
            cfg.clone(),
            dir.clone(),
        );
        assert!(r2.starts_with("HTTP/1.1 403"));

        // Valid CSRF + localhost origin passes auth gate (returns 400 only because task is empty).
        let r3 = send(
            format!("POST /run HTTP/1.1\r\nHost: 127.0.0.1:9999\r\nOrigin: http://localhost:9999\r\nContent-Length: {}\r\n\r\n{body}", body.len()),
            cfg.clone(),
            dir.clone(),
        );
        assert!(r3.starts_with("HTTP/1.1 400"));

        // DNS-rebinding Host header is rejected with 403 even on GET /.
        let r4 = send(
            "GET / HTTP/1.1\r\nHost: rebind.attacker.example:9999\r\n\r\n".into(),
            cfg,
            dir.clone(),
        );
        assert!(r4.starts_with("HTTP/1.1 403"));
        let _ = fs::remove_dir_all(&dir);
    }
}
