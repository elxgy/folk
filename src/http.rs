use crate::json::Value;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const CANCELLED_ERR: &str = "__folk_cancelled__";
pub const STREAM_ABORTED_ERR: &str = "__folk_stream_aborted__";
const MAX_CHUNK: usize = 16 * 1024 * 1024;
const MAX_ERROR_BODY: usize = 256 * 1024;
const MAX_SSE_EVENT_BYTES: usize = 8 * 1024 * 1024;
const CANCEL_POLL_TIMEOUT: Duration = Duration::from_millis(250);
const DEFAULT_READ_TIMEOUT: Duration = Duration::from_secs(300);
const DEFAULT_STREAM_IDLE_SECS: u64 = 120;

pub fn stream_idle_timeout() -> Duration {
    crate::agent::env_var("STREAM_IDLE_SECS")
        .and_then(|s| s.trim().parse::<u64>().ok())
        .filter(|&n| n > 0)
        .map(Duration::from_secs)
        .unwrap_or(Duration::from_secs(DEFAULT_STREAM_IDLE_SECS))
}

enum RequestMode {
    Standard,
    LocalProxy { limit: usize },
}

pub struct Client {
    pub host: String,
    pub port: u16,
    pub prefix: String, // e.g. "/v1"
    pub api_key: Option<String>,
}

pub fn parse_base_url(base: &str) -> Result<Client, String> {
    let rest = base
        .trim_end_matches('/')
        .strip_prefix("http://")
        .ok_or("only http:// base URLs are supported (local servers)")?;
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    let (host, port) = if let Some(after_open) = authority.strip_prefix('[') {
        let Some((ipv6, tail)) = after_open.split_once(']') else {
            return Err("bad IPv6 address".into());
        };
        let port = if tail.is_empty() {
            80
        } else if let Some(p) = tail.strip_prefix(':') {
            p.parse().map_err(|_| "bad port")?
        } else {
            return Err("bad IPv6 authority".into());
        };
        (ipv6, port)
    } else {
        match authority.rfind(':') {
            Some(i) => (
                &authority[..i],
                authority[i + 1..].parse().map_err(|_| "bad port")?,
            ),
            None => (authority, 80),
        }
    };
    Ok(Client {
        host: host.to_string(),
        port,
        prefix: path.to_string(),
        api_key: None,
    })
}

fn format_host_header(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

fn is_cancelled(cancel: Option<&AtomicBool>) -> bool {
    cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false)
}

fn stop_reason(cancel: Option<&AtomicBool>, abort: Option<&AtomicBool>) -> Option<&'static str> {
    if is_cancelled(cancel) {
        Some(CANCELLED_ERR)
    } else if is_cancelled(abort) {
        Some(STREAM_ABORTED_ERR)
    } else {
        None
    }
}

fn is_timeout_err(e: &io::Error) -> bool {
    matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut)
}

const MAX_LINE_BYTES: usize = 4 * 1024 * 1024;
const MAX_BODY_BYTES: usize = 64 * 1024 * 1024;

fn read_line_cancelable<R: BufRead>(
    reader: &mut R,
    buf: &mut String,
    cancel: Option<&AtomicBool>,
    abort: Option<&AtomicBool>,
    deadline: Instant,
    timeout_msg: &str,
) -> Result<usize, String> {
    let start_len = buf.len();
    loop {
        if let Some(reason) = stop_reason(cancel, abort) {
            return Err(reason.to_string());
        }
        let mut take_reader = reader.take((MAX_LINE_BYTES.saturating_sub(buf.len() - start_len) + 1) as u64);
        match take_reader.read_line(buf) {
            Ok(n) => {
                if buf.len() - start_len > MAX_LINE_BYTES {
                    return Err("HTTP line exceeded 4 MiB limit".to_string());
                }
                return Ok(n);
            }
            Err(e) if is_timeout_err(&e) => {
                if let Some(reason) = stop_reason(cancel, abort) {
                    return Err(reason.to_string());
                }
                if Instant::now() >= deadline {
                    return Err(timeout_msg.to_string());
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
}

fn read_exact_cancelable<R: Read>(
    reader: &mut R,
    buf: &mut [u8],
    cancel: Option<&AtomicBool>,
    abort: Option<&AtomicBool>,
    deadline: Instant,
    timeout_msg: &str,
) -> Result<(), String> {
    let mut filled = 0usize;
    while filled < buf.len() {
        if let Some(reason) = stop_reason(cancel, abort) {
            return Err(reason.to_string());
        }
        match reader.read(&mut buf[filled..]) {
            Ok(0) => return Err("unexpected EOF while reading response".to_string()),
            Ok(n) => filled += n,
            Err(e) if is_timeout_err(&e) => {
                if let Some(reason) = stop_reason(cancel, abort) {
                    return Err(reason.to_string());
                }
                if Instant::now() >= deadline {
                    return Err(timeout_msg.to_string());
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(())
}

fn read_to_end_cancelable<R: Read>(
    reader: &mut R,
    out: &mut Vec<u8>,
    max_bytes: usize,
    cancel: Option<&AtomicBool>,
    abort: Option<&AtomicBool>,
    deadline: Instant,
    timeout_msg: &str,
) -> Result<(), String> {
    let mut chunk = [0u8; 8192];
    loop {
        if let Some(reason) = stop_reason(cancel, abort) {
            return Err(reason.to_string());
        }
        if out.len() > max_bytes {
            return Err(format!("HTTP response exceeded {max_bytes} byte limit"));
        }
        let want = chunk.len().min((max_bytes + 1) - out.len());
        match reader.read(&mut chunk[..want]) {
            Ok(0) => return Ok(()),
            Ok(n) => {
                out.extend_from_slice(&chunk[..n]);
                if out.len() > max_bytes {
                    return Err(format!("HTTP response exceeded {max_bytes} byte limit"));
                }
            }
            Err(e) if is_timeout_err(&e) => {
                if let Some(reason) = stop_reason(cancel, abort) {
                    return Err(reason.to_string());
                }
                if Instant::now() >= deadline {
                    return Err(timeout_msg.to_string());
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
}

impl Client {
    pub fn with_api_key(mut self, key: Option<String>) -> Self {
        self.api_key = key.filter(|k| !k.trim().is_empty());
        self
    }

    fn write_auth_header(&self, req: &mut Vec<u8>) {
        if let Some(ref k) = self.api_key {
            let trimmed = k.trim();
            if !trimmed.is_empty() {
                req.extend_from_slice(format!("Authorization: Bearer {}\r\n", trimmed).as_bytes());
            }
        }
    }

    fn with_timeouts(stream: TcpStream, read: Duration, write: Duration) -> Result<TcpStream, String> {
        stream.set_read_timeout(Some(read)).map_err(|e| e.to_string())?;
        stream.set_write_timeout(Some(write)).map_err(|e| e.to_string())?;
        Ok(stream)
    }

    fn connect_with(
        &self,
        connect: Duration,
        read: Duration,
        write: Duration,
    ) -> Result<TcpStream, String> {
        use std::net::ToSocketAddrs;
        let addrs = (self.host.as_str(), self.port)
            .to_socket_addrs()
            .map_err(|e| format!("connect {}:{}: {}", self.host, self.port, e))?;
        let mut last: Option<std::io::Error> = None;
        for addr in addrs {
            match TcpStream::connect_timeout(&addr, connect) {
                Ok(stream) => return Self::with_timeouts(stream, read, write),
                Err(e) => last = Some(e),
            }
        }
        Err(format!(
            "connect {}:{}: {}",
            self.host,
            self.port,
            last.map(|e| e.to_string())
                .unwrap_or_else(|| "no addresses resolved".to_string())
        ))
    }

    fn connect(&self) -> Result<TcpStream, String> {
        // 10s to connect (a blackholed host must not hang for the OS SYN
        // timeout), then long read/write caps for streaming generations.
        self.connect_with(
            Duration::from_secs(10),
            DEFAULT_READ_TIMEOUT,
            Duration::from_secs(30),
        )
    }

    /// Short-lived connection for capability probes (/props, /models): connect,
    /// read and write are all capped at `timeout` so a stalled server cannot
    /// block the caller.
    fn connect_quick(&self, timeout: Duration) -> Result<TcpStream, String> {
        self.connect_with(timeout, timeout, timeout)
    }

    pub fn post(&self, path: &str, body: &Value) -> Result<(u16, Vec<u8>), String> {
        self.post_cancelable(path, body, None)
    }

    pub fn post_timeout(
        &self,
        path: &str,
        body: &Value,
        timeout: Duration,
    ) -> Result<(u16, Vec<u8>), String> {
        self.request(
            "POST",
            path,
            Some(body.to_json().into_bytes()),
            Some(timeout),
            None,
        )
    }

    pub fn post_timeout_cancelable(
        &self,
        path: &str,
        body: &Value,
        timeout: Duration,
        cancel: Option<&AtomicBool>,
    ) -> Result<(u16, Vec<u8>), String> {
        self.request(
            "POST",
            path,
            Some(body.to_json().into_bytes()),
            Some(timeout),
            cancel,
        )
    }

    pub fn post_cancelable(
        &self,
        path: &str,
        body: &Value,
        cancel: Option<&AtomicBool>,
    ) -> Result<(u16, Vec<u8>), String> {
        self.request("POST", path, Some(body.to_json().into_bytes()), None, cancel)
    }

    pub fn get(&self, path: &str) -> Result<(u16, Vec<u8>), String> {
        self.request("GET", path, None, None, None)
    }

    /// GET with a hard connect/read cap, for probing servers that may be down.
    pub fn get_timeout(&self, path: &str, timeout: Duration) -> Result<(u16, Vec<u8>), String> {
        self.request("GET", path, None, Some(timeout), None)
    }

    /// POST and stream Server-Sent Events: `on_data` is called with the
    /// payload bytes of every `data:` line (including `[DONE]`).
    /// Works with both chunked and content-length bodies.
    pub fn post_stream(
        &self,
        path: &str,
        body: &Value,
        on_data: &mut dyn FnMut(&[u8]),
    ) -> Result<(u16, Vec<u8>), String> {
        self.post_stream_cancelable(path, body, None, on_data)
    }

    pub fn post_stream_cancelable(
        &self,
        path: &str,
        body: &Value,
        cancel: Option<&AtomicBool>,
        on_data: &mut dyn FnMut(&[u8]),
    ) -> Result<(u16, Vec<u8>), String> {
        self.post_stream_with_options(path, body, cancel, None, stream_idle_timeout(), on_data)
    }

    /// Stream SSE with separate user-cancel and internal-abort flags, plus a
    /// post-first-chunk idle timeout so stalled sockets fail promptly without
    /// cutting off long local prefills.
    pub fn post_stream_with_options(
        &self,
        path: &str,
        body: &Value,
        cancel: Option<&AtomicBool>,
        abort: Option<&AtomicBool>,
        idle_timeout: Duration,
        on_data: &mut dyn FnMut(&[u8]),
    ) -> Result<(u16, Vec<u8>), String> {
        if let Some(reason) = stop_reason(cancel, abort) {
            return Err(reason.to_string());
        }
        let full = format!("{}{}", self.prefix, path);
        let mut stream = self.connect()?;
        let b = body.to_json().into_bytes();
        let mut req = Vec::new();
        req.extend_from_slice(
            format!(
                "POST {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n",
                full,
                format_host_header(&self.host, self.port)
            )
            .as_bytes(),
        );
        self.write_auth_header(&mut req);
        req.extend_from_slice(b"Content-Type: application/json\r\n");
        req.extend_from_slice(format!("Content-Length: {}\r\n\r\n", b.len()).as_bytes());
        req.extend_from_slice(&b);
        stream.write_all(&req).map_err(|e| e.to_string())?;
        let poll = CANCEL_POLL_TIMEOUT.min(idle_timeout.max(Duration::from_millis(20)));
        stream
            .set_read_timeout(Some(poll))
            .map_err(|e| e.to_string())?;
        let mut deadline = Instant::now() + DEFAULT_READ_TIMEOUT;
        let mut saw_stream_bytes = false;

        let mut reader = BufReader::new(stream);
        let mut first = String::new();
        read_line_cancelable(&mut reader, &mut first, cancel, abort, deadline, "read timed out")?;
        let status: u16 = first
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .ok_or("bad status line")?;
        let mut headers = String::new();
        loop {
            let mut line = String::new();
            read_line_cancelable(&mut reader, &mut line, cancel, abort, deadline, "read timed out")?;
            if line == "\r\n" || line == "\n" || line.is_empty() {
                break;
            }
            headers.push_str(&line);
        }
        let chunked = header_has_chunked(&headers);
        let mut raw = Vec::new();
        if chunked {
            let mut sse = SseSplitter::new();
            let mut saw_zero_chunk = false;
            loop {
                let msg = if saw_stream_bytes { "stream stalled (idle timeout)" } else { "read timed out" };
                let mut size_line = String::new();
                if read_line_cancelable(&mut reader, &mut size_line, cancel, abort, deadline, msg)? == 0 {
                    break;
                }
                let size = parse_chunk_size(&size_line)?;
                if size == 0 {
                    saw_zero_chunk = true;
                    break;
                }
                if size > MAX_CHUNK {
                    return Err("chunk too large".into());
                }
                let mut chunk = vec![0u8; size];
                read_exact_cancelable(&mut reader, &mut chunk, cancel, abort, deadline, msg)?;
                let mut crlf = [0u8; 2];
                read_exact_cancelable(&mut reader, &mut crlf, cancel, abort, deadline, msg)?;
                if crlf != [b'\r', b'\n'] {
                    return Err("bad chunk framing: missing CRLF".into());
                }
                if status == 200 {
                    saw_stream_bytes = true;
                    deadline = Instant::now() + idle_timeout;
                    sse.feed(&chunk, on_data)?;
                    if let Some(reason) = stop_reason(cancel, abort) {
                        return Err(reason.to_string());
                    }
                } else if raw.len() < MAX_ERROR_BODY {
                    let take = chunk.len().min(MAX_ERROR_BODY - raw.len());
                    raw.extend_from_slice(&chunk[..take]);
                }
            }
            if !saw_zero_chunk {
                return Err("unexpected EOF before end of chunked stream".into());
            }
            if status == 200 {
                sse.finish(on_data);
            }
        } else if status != 200 {
            let cap = content_length_header(&headers)
                .map(|n| n.min(MAX_ERROR_BODY))
                .unwrap_or(MAX_ERROR_BODY);
            read_to_end_cancelable(&mut reader, &mut raw, cap, cancel, abort, deadline, "read timed out")?;
        } else {
            let expected_len = content_length_header(&headers);
            let mut bytes_read = 0usize;
            let mut event: Vec<u8> = Vec::new();
            loop {
                let msg = if saw_stream_bytes { "stream stalled (idle timeout)" } else { "read timed out" };
                let mut line = String::new();
                let n = read_line_cancelable(&mut reader, &mut line, cancel, abort, deadline, msg)?;
                if n == 0 {
                    break;
                }
                bytes_read = bytes_read.saturating_add(n);
                saw_stream_bytes = true;
                deadline = Instant::now() + idle_timeout;
                if line == "\r\n" || line == "\n" {
                    emit_event(&event, on_data);
                    event.clear();
                    if let Some(reason) = stop_reason(cancel, abort) {
                        return Err(reason.to_string());
                    }
                } else {
                    if event.len().saturating_add(line.len()) > MAX_SSE_EVENT_BYTES {
                        return Err("SSE event exceeds 8 MiB limit".into());
                    }
                    event.extend_from_slice(line.as_bytes());
                }
            }
            if let Some(exp) = expected_len {
                if bytes_read < exp {
                    return Err("unexpected EOF before end of stream".into());
                }
            }
            emit_event(&event, on_data);
        }
        Ok((status, raw))
    }

    fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<Vec<u8>>,
        quick: Option<Duration>,
        cancel: Option<&AtomicBool>,
    ) -> Result<(u16, Vec<u8>), String> {
        self.request_bounded(method, path, body, quick, cancel, RequestMode::Standard)
    }

    pub(crate) fn get_loopback(
        &self,
        path: &str,
        timeout: Duration,
        cancel: Option<&AtomicBool>,
        limit: usize,
    ) -> Result<(u16, Vec<u8>), String> {
        self.request_bounded("GET", path, None, Some(timeout), cancel, RequestMode::LocalProxy { limit })
    }

    fn request_bounded(
        &self,
        method: &str,
        path: &str,
        body: Option<Vec<u8>>,
        quick: Option<Duration>,
        cancel: Option<&AtomicBool>,
        mode: RequestMode,
    ) -> Result<(u16, Vec<u8>), String> {
        if is_cancelled(cancel) {
            return Err(CANCELLED_ERR.to_string());
        }
        let full = format!("{}{}", self.prefix, path);
        let mut stream = match quick {
            Some(t) => self.connect_quick(t)?,
            None => self.connect()?,
        };

        let mut req = Vec::new();
        req.extend_from_slice(
            format!(
                "{} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n",
                method,
                full,
                format_host_header(&self.host, self.port)
            )
            .as_bytes(),
        );
        let limit = match mode {
            RequestMode::Standard => MAX_BODY_BYTES,
            RequestMode::LocalProxy { limit } => {
                let addr = stream.local_addr().map_err(|e| e.to_string())?.ip();
                if !addr.is_loopback() {
                    return Err("Local service resolved outside loopback".into());
                }
                write!(req, "X-Real-IP: {addr}\r\n").map_err(|e| e.to_string())?;
                limit
            }
        };
        self.write_auth_header(&mut req);
        if let Some(b) = &body {
            req.extend_from_slice(b"Content-Type: application/json\r\n");
            req.extend_from_slice(format!("Content-Length: {}\r\n", b.len()).as_bytes());
            req.extend_from_slice(b"\r\n");
            req.extend_from_slice(b);
        } else {
            req.extend_from_slice(b"\r\n");
        }
        stream.write_all(&req).map_err(|e| e.to_string())?;

        let mut raw = Vec::new();
        if let Some(c) = cancel {
            stream
                .set_read_timeout(Some(CANCEL_POLL_TIMEOUT))
                .map_err(|e| e.to_string())?;
            let deadline = Instant::now() + quick.unwrap_or(DEFAULT_READ_TIMEOUT);
            read_to_end_cancelable(&mut stream, &mut raw, limit, Some(c), None, deadline, "read timed out")?;
        } else {
            stream
                .take((limit + 1) as u64)
                .read_to_end(&mut raw)
                .map_err(|e| e.to_string())?;
            if raw.len() > limit {
                return Err(format!("HTTP response exceeded {limit} byte limit"));
            }
        }
        parse_response(&raw)
    }
}

fn parse_response(raw: &[u8]) -> Result<(u16, Vec<u8>), String> {
    let header_end = find(&raw, b"\r\n\r\n").ok_or("no header terminator")?;
    let header = std::str::from_utf8(&raw[..header_end]).unwrap_or("");
    let status: u16 = header
        .lines()
        .next()
        .unwrap_or("")
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or("bad status line")?;
    let body = &raw[header_end + 4..];
    if header_has_chunked(header) {
        decode_chunked(body).map(|b| (status, b))
    } else {
        Ok((status, body.to_vec()))
    }
}

/// True when a header block carries `Transfer-Encoding: ... chunked` (token
/// match, case-insensitive, tolerates lists like `gzip, chunked`).
fn header_has_chunked(headers: &str) -> bool {
    headers.lines().any(|l| {
        let mut it = l.splitn(2, ':');
        let name = it.next().unwrap_or("").trim();
        let val = it.next().unwrap_or("");
        name.eq_ignore_ascii_case("transfer-encoding")
            && val
                .split(',')
                .any(|tok| tok.trim().eq_ignore_ascii_case("chunked"))
    })
}

fn content_length_header(headers: &str) -> Option<usize> {
    headers.lines().find_map(|l| {
        let (name, val) = l.split_once(':')?;
        if name.trim().eq_ignore_ascii_case("content-length") {
            val.trim().parse::<usize>().ok()
        } else {
            None
        }
    })
}

fn parse_chunk_size(line: &str) -> Result<usize, String> {
    let hex = line.trim().split(';').next().unwrap_or("").trim();
    if hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("bad chunk size".into());
    }
    usize::from_str_radix(hex, 16).map_err(|_| "bad chunk size".into())
}

/// Incremental Server-Sent Events splitter: emits one payload per blank-line
/// terminated event and accepts LF, CRLF and CRLF+LF boundaries. `finish`
/// flushes a trailing event that was not followed by a blank line.
struct SseSplitter {
    buf: Vec<u8>,
}

impl SseSplitter {
    fn new() -> Self {
        Self { buf: Vec::new() }
    }
    fn feed(&mut self, bytes: &[u8], on_data: &mut dyn FnMut(&[u8])) -> Result<(), String> {
        if self.buf.len().saturating_add(bytes.len()) > MAX_SSE_EVENT_BYTES {
            return Err("SSE event exceeds 8 MiB limit".into());
        }
        self.buf.extend_from_slice(bytes);
        while let Some((pos, sep)) = find_event_boundary(&self.buf) {
            let ev: Vec<u8> = self.buf.drain(..pos).collect();
            self.buf.drain(..sep);
            emit_event(&ev, on_data);
        }
        Ok(())
    }
    fn finish(&mut self, on_data: &mut dyn FnMut(&[u8])) {
        if !self.buf.is_empty() {
            let ev = std::mem::take(&mut self.buf);
            emit_event(&ev, on_data);
        }
    }
}

fn find_event_boundary(buf: &[u8]) -> Option<(usize, usize)> {
    let crlf = find(buf, b"\r\n\r\n").map(|i| (i, 4usize));
    let lf = find(buf, b"\n\n").map(|i| (i, 2usize));
    match (crlf, lf) {
        (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

/// One SSE event may carry several `data:` lines (joined with `\n` per spec);
/// `data:` may be followed by an optional single space. Preserve `[DONE]` so
/// callers can distinguish a completed stream from a connection that just closed.
fn emit_event(event: &[u8], on_data: &mut dyn FnMut(&[u8])) {
    let mut data: Vec<u8> = Vec::new();
    let mut saw_data = false;
    for raw in event.split(|&b| b == b'\n') {
        let line = if raw.ends_with(b"\r") {
            &raw[..raw.len() - 1]
        } else {
            raw
        };
        if let Some(rest) = line.strip_prefix(b"data:") {
            let payload = rest.strip_prefix(b" ").unwrap_or(rest);
            if saw_data {
                data.push(b'\n');
            }
            data.extend_from_slice(payload);
            saw_data = true;
        }
    }
    if saw_data {
        on_data(&data);
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn decode_chunked(body: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    loop {
        let line_end = find(&body[pos..], b"\r\n").ok_or("bad chunk header")?;
        let line = std::str::from_utf8(&body[pos..pos + line_end]).unwrap_or("");
        let size = parse_chunk_size(line)?;
        pos = pos.checked_add(line_end + 2).ok_or("bad chunk header")?;
        if size == 0 {
            break;
        }
        if size > MAX_CHUNK {
            return Err("chunk too large".into());
        }
        let end = pos.checked_add(size).ok_or("truncated chunk")?;
        let crlf_end = end.checked_add(2).ok_or("truncated chunk")?;
        if crlf_end > body.len() || &body[end..crlf_end] != b"\r\n" {
            return Err("truncated chunk".into());
        }
        out.extend_from_slice(&body[pos..end]);
        pos = crlf_end; // trailing CRLF
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::thread;

    #[test]
    fn sse_done_marker_is_forwarded_to_chat_parser() {
        let mut events = Vec::new();
        emit_event(b"data: [DONE]\n\n", &mut |payload| {
            events.push(payload.to_vec());
        });
        assert_eq!(events, vec![b"[DONE]".to_vec()]);
    }

    #[test]
    fn base_url_parses_host_port_prefix() {
        let c = parse_base_url("http://127.0.0.1:8083/v1/").unwrap();
        assert_eq!(
            (c.host.as_str(), c.port, c.prefix.as_str()),
            ("127.0.0.1", 8083, "/v1")
        );
        assert!(parse_base_url("https://example.com/v1").is_err());
    }

    #[test]
    fn base_url_parses_ipv6_with_and_without_port() {
        let a = parse_base_url("http://[::1]/v1").unwrap();
        assert_eq!((a.host.as_str(), a.port, a.prefix.as_str()), ("::1", 80, "/v1"));
        assert_eq!(format_host_header(&a.host, a.port), "[::1]:80");

        let b = parse_base_url("http://[::1]:8082/v1/").unwrap();
        assert_eq!((b.host.as_str(), b.port, b.prefix.as_str()), ("::1", 8082, "/v1"));
        assert_eq!(format_host_header(&b.host, b.port), "[::1]:8082");
        assert!(parse_base_url("http://[::1/v1").is_err());
    }

    #[test]
    fn decode_chunked_requires_crlf() {
        assert_eq!(decode_chunked(b"3\r\nabc\r\n0\r\n").unwrap(), b"abc");
        assert!(decode_chunked(b"3\r\nabcXX0\r\n").is_err());
        assert!(decode_chunked(b"3\r\nab").is_err());
    }

    #[test]
    fn parse_response_chunked_and_plain() {
        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nhi\r\n0\r\n";
        assert_eq!(parse_response(raw).unwrap(), (200, b"hi".to_vec()));
        let raw = b"HTTP/1.1 404 Not Found\r\n\r\nnope";
        assert_eq!(parse_response(raw).unwrap(), (404, b"nope".to_vec()));
    }

    fn collect_sse(chunks: &[&[u8]]) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut sse = SseSplitter::new();
        let mut sink = |p: &[u8]| out.push(String::from_utf8_lossy(p).into_owned());
        for c in chunks {
            sse.feed(c, &mut sink).unwrap();
        }
        sse.finish(&mut sink);
        out
    }

    #[test]
    fn sse_handles_crlf_chunked_events_and_trailing_flush() {
        let events = collect_sse(&[
            b"data: {\"a\":1}\r\n\r",
            b"\ndata: {\"b\":2}\r\n\r\n",
            b"data: [DONE]\r\n\r\n",
            b"data: {\"c\":3}",
        ]);
        assert_eq!(
            events,
            vec!["{\"a\":1}", "{\"b\":2}", "[DONE]", "{\"c\":3}"]
        );
    }

    #[test]
    fn sse_accepts_data_without_space_and_multiline_data() {
        assert_eq!(collect_sse(&[b"data:{}\n\n"]), vec!["{}"]);
        assert_eq!(
            collect_sse(&[b"data: line1\ndata: line2\n\n"]),
            vec!["line1\nline2"]
        );
        assert!(collect_sse(&[b": keepalive\n\n"]).is_empty());
        assert_eq!(collect_sse(&[b"data: [DONE]\n\n"]), vec!["[DONE]"]);
    }

    #[test]
    fn chunk_headers_are_parsed_strictly_and_overflow_safe() {
        assert!(header_has_chunked("Transfer-Encoding: chunked\r\n"));
        assert!(header_has_chunked("transfer-encoding:  gzip, chunked\r\n"));
        assert!(!header_has_chunked("X-Transfer-Encoding: chunked\r\n"));
        assert!(!header_has_chunked("Content-Type: application/json\r\n"));
        assert!(parse_chunk_size("a;ext=1\r\n").unwrap() == 10);
        assert!(parse_chunk_size("zz\r\n").is_err());
        assert!(decode_chunked(b"ffffffffffffffff\r\n").is_err());
        assert!(decode_chunked(b"100000000\r\n").is_err());
        assert!(decode_chunked(b"3\r\nabcXX0\r\n").is_err());
    }

    #[test]
    fn post_stream_non_chunked_error_preserves_body() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut req_buf = [0u8; 4096];
            let _ = s.read(&mut req_buf);
            let body = r#"{"error":"bad_request_detail"}"#;
            let resp = format!(
                "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            s.write_all(resp.as_bytes()).unwrap();
        });
        let client = Client {
            host: "127.0.0.1".into(),
            port: addr.port(),
            prefix: "/v1".into(),
            api_key: Some("secret-key".into()),
        };
        let mut saw_sse = false;
        let (status, raw) = client
            .post_stream("/chat/completions", &Value::obj(vec![]), &mut |_| saw_sse = true)
            .unwrap();
        handle.join().unwrap();
        assert_eq!(status, 400);
        assert!(!saw_sse);
        assert_eq!(
            String::from_utf8_lossy(&raw),
            r#"{"error":"bad_request_detail"}"#
        );
    }

    #[test]
    fn post_stream_sends_bearer_auth_and_cancels_mid_stream() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let saw_auth = Arc::new(std::sync::Mutex::new(String::new()));
        let saw_auth_srv = saw_auth.clone();
        let done = Arc::new(AtomicBool::new(false));
        let done_srv = done.clone();
        let srv = thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            *saw_auth_srv.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).into_owned();
            let _ = s.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {\"a\":1}\n\n",
            );
            let _ = s.flush();
            while !done_srv.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(20));
            }
        });
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = cancel.clone();
        let t0 = Instant::now();
        let mut got_events = 0usize;
        let client = Client {
            host: "127.0.0.1".into(),
            port: addr.port(),
            prefix: "/v1".into(),
            api_key: Some("tok-123".into()),
        };
        let res = client.post_stream_cancelable(
            "/chat/completions",
            &Value::obj(vec![]),
            Some(&cancel),
            &mut |_| {
                got_events += 1;
                cancel_bg.store(true, Ordering::Relaxed);
            },
        );
        done.store(true, Ordering::Relaxed);
        srv.join().unwrap();
        assert_eq!(got_events, 1);
        assert_eq!(res, Err(CANCELLED_ERR.to_string()));
        assert!(t0.elapsed() < Duration::from_secs(2), "took {:?}", t0.elapsed());
        assert!(
            saw_auth
                .lock()
                .unwrap()
                .to_ascii_lowercase()
                .contains("authorization: bearer tok-123"),
            "missing auth header"
        );
    }

    #[test]
    fn post_stream_idle_timeout_aborts_stalled_sse() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let done = Arc::new(AtomicBool::new(false));
        let done_srv = done.clone();
        let srv = thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf);
            let _ = s.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {\"a\":1}\n\n",
            );
            let _ = s.flush();
            while !done_srv.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(20));
            }
        });
        let client = Client {
            host: "127.0.0.1".into(),
            port: addr.port(),
            prefix: "/v1".into(),
            api_key: None,
        };
        let t0 = Instant::now();
        let mut events = 0usize;
        let res = client.post_stream_with_options(
            "/chat/completions",
            &Value::obj(vec![]),
            None,
            None,
            Duration::from_millis(300),
            &mut |_| events += 1,
        );
        done.store(true, Ordering::Relaxed);
        srv.join().unwrap();
        assert_eq!(events, 1);
        assert_eq!(res, Err("stream stalled (idle timeout)".to_string()));
        assert!(t0.elapsed() < Duration::from_secs(2), "took {:?}", t0.elapsed());
    }
}
