// Std-only multimodal attachments, PDF/document extraction, and @file auto-inlining.
use crate::json::Value;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use super::resources::bounded_output;
use std::time::Duration;

static ATTACH_SEQ: AtomicU64 = AtomicU64::new(1);

const MAX_INLINE_TEXT_BYTES: usize = 24 * 1024;
const MAX_PDF_INLINE_BYTES: usize = 16 * 1024;
const MAX_MENTION_FILES: usize = 4;
const MAX_MENTION_BUDGET_BYTES: usize = 40 * 1024;
pub(super) const MAX_IMAGE_BYTES: usize = 20 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttachmentKind {
    Image {
        mime: String,
        width: Option<u32>,
        height: Option<u32>,
    },
    Document {
        format: String,
        pages: Option<usize>,
    },
    File,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attachment {
    pub name: String,
    pub saved_path: PathBuf,
    pub bytes: usize,
    pub kind: AttachmentKind,
    pub inline_text: Option<String>,
}

impl Attachment {
    pub fn is_image(&self) -> bool {
        matches!(self.kind, AttachmentKind::Image { .. })
    }

    pub fn badge_kind(&self) -> &'static str {
        match &self.kind {
            AttachmentKind::Image { .. } => "IMG",
            AttachmentKind::Document { format, .. } if format == "pdf" => "PDF",
            AttachmentKind::Document { .. } => "DOC",
            AttachmentKind::File => "FILE",
        }
    }

    pub fn meta_label(&self) -> String {
        match &self.kind {
            AttachmentKind::Image {
                width: Some(w),
                height: Some(h),
                ..
            } => format!("{w}×{h}"),
            AttachmentKind::Document { pages: Some(p), .. } => {
                format!("{p}p")
            }
            _ => fmt_bytes(self.bytes),
        }
    }
}

fn fmt_bytes(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes}B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1}KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1}MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

/// RFC 4648 base64 encoder (std-only).
pub fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Detect image MIME type from magic bytes with extension fallback.
pub fn detect_image_mime(bytes: &[u8], path: Option<&Path>) -> Option<&'static str> {
    if bytes.len() >= 8 && &bytes[..8] == b"\x89PNG\r\n\x1a\n" {
        return Some("image/png");
    }
    if bytes.len() >= 3 && &bytes[..3] == b"\xff\xd8\xff" {
        return Some("image/jpeg");
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if bytes.len() >= 6 && (&bytes[..6] == b"GIF87a" || &bytes[..6] == b"GIF89a") {
        return Some("image/gif");
    }
    let ext = path
        .and_then(|p| p.extension())
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())?;
    match ext.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        _ => None,
    }
}

/// Read width/height from a PNG IHDR chunk (std-only).
pub fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() >= 24 && &bytes[..8] == b"\x89PNG\r\n\x1a\n" && &bytes[12..16] == b"IHDR" {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        if w > 0 && h > 0 {
            return Some((w, h));
        }
    }
    None
}

fn safe_filename(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
            out.push(c);
        } else {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_');
    if trimmed.is_empty() {
        "attachment".to_string()
    } else {
        trimmed.chars().take(64).collect()
    }
}

fn clip_middle_utf8(text: &str, max_bytes: usize, saved_path: &Path) -> String {
    if text.len() <= max_bytes {
        return text.to_string();
    }
    let keep = max_bytes * 45 / 100;
    let head_end = text
        .char_indices()
        .take_while(|(i, _)| *i < keep)
        .last()
        .map(|(i, c)| i + c.len_utf8())
        .unwrap_or(0);
    let tail_start_target = text.len().saturating_sub(keep);
    let tail_start = text
        .char_indices()
        .find(|(i, _)| *i >= tail_start_target)
        .map(|(i, _)| i)
        .unwrap_or(text.len());
    if tail_start <= head_end {
        return text.to_string();
    }
    let omitted = text.len() - head_end - (text.len() - tail_start);
    format!(
        "{}\n... [truncated ~{} bytes; full text at {}] ...\n{}",
        &text[..head_end],
        omitted,
        saved_path.display(),
        &text[tail_start..]
    )
}

fn attach_dir(session_dir: &Path) -> Result<PathBuf, String> {
    let dir = session_dir.join("attachments");
    fs::create_dir_all(&dir).map_err(|e| format!("cannot create attachments dir: {e}"))?;
    Ok(dir)
}

/// Save raw image bytes (e.g. clipboard paste) under `<session_dir>/attachments/`.
pub fn save_image_bytes(session_dir: &Path, name: &str, bytes: &[u8]) -> Result<Attachment, String> {
    if bytes.is_empty() {
        return Err("image data is empty".to_string());
    }
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err(format!(
            "image too large ({}, max 20MB)",
            fmt_bytes(bytes.len())
        ));
    }
    let mime = detect_image_mime(bytes, Some(Path::new(name)))
        .ok_or_else(|| "unsupported image format (use PNG, JPEG, WebP, or GIF)".to_string())?;
    let dims = if mime == "image/png" {
        png_dimensions(bytes)
    } else {
        None
    };
    let dir = attach_dir(session_dir)?;
    let seq = ATTACH_SEQ.fetch_add(1, Ordering::Relaxed);
    let safe = safe_filename(name);
    let dest = dir.join(format!("{seq}-{safe}"));
    fs::write(&dest, bytes).map_err(|e| format!("cannot save image: {e}"))?;
    Ok(Attachment {
        name: name.to_string(),
        saved_path: dest,
        bytes: bytes.len(),
        kind: AttachmentKind::Image {
            mime: mime.to_string(),
            width: dims.map(|d| d.0),
            height: dims.map(|d| d.1),
        },
        inline_text: None,
    })
}

/// Prepare a dropped or picked file (image, PDF, or UTF-8 text/code file).
pub fn prepare_file_attachment(session_dir: &Path, path: &Path) -> Result<Attachment, String> {
    if !path.is_file() {
        return Err(format!("not a file: {}", path.display()));
    }
    let meta = fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let file_len = meta.len() as usize;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.display().to_string());
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    // PDF: try pdftotext first, then pdftoppm page-1 image fallback for scans.
    if ext == "pdf" {
        let dir = attach_dir(session_dir)?;
        let seq = ATTACH_SEQ.fetch_add(1, Ordering::Relaxed);
        let mut txt_cmd = Command::new("pdftotext");
        txt_cmd.args(["-layout"]).arg(path).arg("-");
        let txt_out = crate::agent::resources::bounded_output_truncated(
            &mut txt_cmd,
            Duration::from_secs(15),
            4 * 1024 * 1024,
        );
        if let Ok((out, was_truncated)) = txt_out {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !text.is_empty() {
                    let pages = Some(text.matches('\x0c').count() + 1);
                    let mut cleaned = text.replace('\x0c', "\n---\n");
                    if was_truncated {
                        cleaned.push_str("\n\n[PDF text extraction truncated at 4 MiB]");
                    }
                    let dest = dir.join(format!("{seq}-{}.txt", safe_filename(&name)));
                    fs::write(&dest, &cleaned).map_err(|e| e.to_string())?;
                    let inline = clip_middle_utf8(&cleaned, MAX_PDF_INLINE_BYTES, &dest);
                    return Ok(Attachment {
                        name,
                        saved_path: dest,
                        bytes: file_len,
                        kind: AttachmentKind::Document {
                            format: "pdf".to_string(),
                            pages,
                        },
                        inline_text: Some(inline),
                    });
                }
            }
        }
        // Scanned PDF fallback: render page 1 to PNG for vision models.
        // `-singlefile` avoids zero-padded names (-01.png / -001.png) on 10+ page PDFs.
        let prefix = dir.join(format!("{seq}-{}", safe_filename(&name)));
        let mut ppm_cmd = Command::new("pdftoppm");
        ppm_cmd
            .args(["-png", "-scale-to", "2048", "-f", "1", "-l", "1", "-singlefile"])
            .arg(path)
            .arg(&prefix);
        let ppm_out = bounded_output(&mut ppm_cmd, Duration::from_secs(15), 16384);
        let candidate = PathBuf::from(format!("{}.png", prefix.display()));
        if ppm_out.map(|o| o.status.success()).unwrap_or(false) && candidate.is_file() {
            if candidate.metadata().map_err(|e| e.to_string())?.len() > MAX_IMAGE_BYTES as u64 { return Err("PDF preview is too large".into()); }
            let bytes = fs::read(&candidate).map_err(|e| e.to_string())?;
            let dims = png_dimensions(&bytes);
            return Ok(Attachment {
                name: format!("{name} (p1)"),
                saved_path: candidate,
                bytes: bytes.len(),
                kind: AttachmentKind::Image {
                    mime: "image/png".to_string(),
                    width: dims.map(|d| d.0),
                    height: dims.map(|d| d.1),
                },
                inline_text: None,
            });
        }
        return Err("PDF has no extractable text and pdftoppm fallback failed".to_string());
    }

    // Probe magic bytes first so large plain-text files never allocate 20 MiB in RAM
    // just to inline a 24 KiB head/tail excerpt.
    if file_len <= MAX_IMAGE_BYTES {
        use std::io::{Read, Seek, SeekFrom};
        let mut f = fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut probe = [0u8; 4096];
        let probe_n = f
            .read(&mut probe)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if detect_image_mime(&probe[..probe_n], Some(path)).is_some() {
            let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            return save_image_bytes(session_dir, &name, &bytes);
        }
        if probe[..probe_n].contains(&0) {
            return Err(format!("binary file not supported as attachment: {name}"));
        }
        if file_len <= MAX_INLINE_TEXT_BYTES {
            let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            if let Ok(text) = String::from_utf8(bytes) {
                if !text.as_bytes().contains(&0) {
                    return Ok(Attachment {
                        name,
                        saved_path: path.to_path_buf(),
                        bytes: file_len,
                        kind: AttachmentKind::File,
                        inline_text: Some(text),
                    });
                }
            }
            return Err(format!("binary file not supported as attachment: {name}"));
        }
        // Large text file: copy on disk without buffering whole file in RAM, then read head + tail.
        let dir = attach_dir(session_dir)?;
        let seq = ATTACH_SEQ.fetch_add(1, Ordering::Relaxed);
        let dest = dir.join(format!("{seq}-{}", safe_filename(&name)));
        fs::copy(path, &dest).map_err(|e| format!("cannot save attachment copy: {e}"))?;
        let head_cap = (MAX_INLINE_TEXT_BYTES * 2) / 3;
        let tail_cap = MAX_INLINE_TEXT_BYTES.saturating_sub(head_cap);
        let mut head_buf = vec![0u8; head_cap.min(file_len)];
        f.seek(SeekFrom::Start(0))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        f.read_exact(&mut head_buf)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let tail_start = file_len.saturating_sub(tail_cap);
        let mut tail_buf = vec![0u8; file_len.saturating_sub(tail_start)];
        f.seek(SeekFrom::Start(tail_start as u64))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        f.read_exact(&mut tail_buf)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if head_buf.contains(&0) || tail_buf.contains(&0) {
            let _ = fs::remove_file(&dest);
            return Err(format!("binary file not supported as attachment: {name}"));
        }
        let head_str = String::from_utf8_lossy(&head_buf);
        let tail_str = String::from_utf8_lossy(&tail_buf);
        let omitted = file_len.saturating_sub(head_buf.len() + tail_buf.len());
        let inline = format!(
            "{head_str}\n\n... [truncated; omitted ~{omitted} bytes; full file saved to {}] ...\n\n{tail_str}",
            dest.display()
        );
        return Ok(Attachment {
            name,
            saved_path: dest,
            bytes: file_len,
            kind: AttachmentKind::File,
            inline_text: Some(inline),
        });
    }

    Err(format!(
        "file too large ({}, max 20MB): {name}",
        fmt_bytes(file_len)
    ))
}

/// Auto-inline up to 4 safe workspace-relative `@file` mentions in a user prompt.
/// Rejects path traversal outside `workdir`.
pub fn expand_file_mentions(
    workdir: &Path,
    session_dir: Option<&Path>,
    prompt: &str,
) -> (String, Vec<Attachment>) {
    let Ok(root) = fs::canonicalize(workdir) else {
        return (prompt.to_string(), Vec::new());
    };
    let mut out = Vec::new();
    let mut budget = MAX_MENTION_BUDGET_BYTES;
    let mut seen = Vec::<PathBuf>::new();
    for raw_tok in prompt.split_whitespace() {
        if out.len() >= MAX_MENTION_FILES {
            break;
        }
        let tok = raw_tok
            .trim_matches(|c: char| matches!(c, ',' | ';' | ')' | '(' | ']' | '[' | '"' | '\''));
        let Some(rel) = tok.strip_prefix('@') else {
            continue;
        };
        let rel = rel.trim_end_matches(|c: char| matches!(c, '.' | ':' | '!' | '?'));
        if rel.is_empty() || rel.starts_with('/') || rel.contains("..") {
            continue;
        }
        let candidate = root.join(rel);
        let Ok(canon) = fs::canonicalize(&candidate) else {
            continue;
        };
        if !canon.starts_with(&root) || !canon.is_file() || seen.contains(&canon) {
            continue;
        }
        seen.push(canon.clone());
        if let Some(sd) = session_dir {
            if let Ok(mut att) = prepare_file_attachment(sd, &canon) {
                att.name = rel.to_string();
                if let Some(txt) = &att.inline_text {
                    if txt.len() > budget {
                        continue;
                    }
                    budget -= txt.len();
                }
                out.push(att);
            }
        } else {
            // Lightweight path-only mode (no session dir to write copies into).
            let Ok(meta) = fs::metadata(&canon) else {
                continue;
            };
            let len = meta.len() as usize;
            if len > MAX_IMAGE_BYTES {
                continue;
            }
            let mut hdr = [0u8; 16];
            let hdr_n = fs::File::open(&canon)
                .and_then(|mut f| f.read(&mut hdr))
                .unwrap_or(0);
            if let Some(mime) = detect_image_mime(&hdr[..hdr_n], Some(&canon)) {
                let dims = if mime == "image/png" {
                    let mut ph = [0u8; 24];
                    fs::File::open(&canon)
                        .and_then(|mut f| f.read_exact(&mut ph))
                        .ok()
                        .and_then(|_| png_dimensions(&ph))
                } else {
                    None
                };
                out.push(Attachment {
                    name: rel.to_string(),
                    saved_path: canon,
                    bytes: len,
                    kind: AttachmentKind::Image {
                        mime: mime.to_string(),
                        width: dims.map(|d| d.0),
                        height: dims.map(|d| d.1),
                    },
                    inline_text: None,
                });
            } else if len <= budget {
                let Ok(bytes) = fs::read(&canon) else {
                    continue;
                };
                if let Ok(text) = String::from_utf8(bytes) {
                    if !text.as_bytes().contains(&0) {
                        budget -= text.len();
                        out.push(Attachment {
                            name: rel.to_string(),
                            saved_path: canon,
                            bytes: len,
                            kind: AttachmentKind::File,
                            inline_text: Some(text),
                        });
                    }
                }
            }
        }
    }
    (prompt.to_string(), out)
}

fn escape_xml_attr(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace(['\r', '\n'], " ")
}

/// Build a JSON user message. Plain string when there are no images (preserving
/// 100% compatibility); compact `folk_image` references when images are present
/// so `transcript.json` never balloons with inline base64.
pub fn build_user_message(text: &str, attachments: &[Attachment]) -> Value {
    if attachments.is_empty() {
        return Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str(text.to_string())),
        ]);
    }
    let mut full_text = text.to_string();
    let mut has_images = false;
    for att in attachments {
        if att.is_image() {
            has_images = true;
        } else if let Some(body) = &att.inline_text {
            if !full_text.is_empty() {
                full_text.push_str("\n\n");
            }
            full_text.push_str(&format!(
                "<attached_file name=\"{}\" kind=\"{}\" path=\"{}\">\n{}\n</attached_file>",
                escape_xml_attr(&att.name),
                att.badge_kind(),
                escape_xml_attr(&att.saved_path.display().to_string()),
                body
            ));
        }
    }
    if !has_images {
        return Value::obj(vec![
            ("role".into(), Value::str("user")),
            ("content".into(), Value::str(full_text)),
        ]);
    }
    let mut parts: Vec<Value> = vec![Value::obj(vec![
        ("type".into(), Value::str("text")),
        ("text".into(), Value::str(full_text)),
    ])];
    for att in attachments {
        if let AttachmentKind::Image { mime, .. } = &att.kind {
            parts.push(Value::obj(vec![
                ("type".into(), Value::str("folk_image")),
                ("name".into(), Value::str(att.name.clone())),
                ("mime".into(), Value::str(mime.clone())),
                ("path".into(), Value::str(att.saved_path.display().to_string())),
            ]));
        }
    }
    Value::obj(vec![
        ("role".into(), Value::str("user")),
        ("content".into(), Value::arr(parts)),
    ])
}

/// Extract plain text from either a `Value::Str` or multimodal `Value::Arr` content field.
pub fn content_text_only(msg: &Value) -> String {
    match msg.get("content") {
        Some(Value::Str(s)) => s.clone(),
        Some(Value::Arr(parts)) => {
            let mut out = String::new();
            for p in parts {
                if p.get_str("type") == Some("text") {
                    if let Some(t) = p.get_str("text") {
                        if !out.is_empty() {
                            out.push('\n');
                        }
                        out.push_str(t);
                    }
                }
            }
            out
        }
        _ => String::new(),
    }
}

/// Count image parts inside a message (`folk_image` or `image_url`).
pub fn count_message_images(msg: &Value) -> usize {
    match msg.get("content") {
        Some(Value::Arr(parts)) => parts
            .iter()
            .filter(|p| matches!(p.get_str("type"), Some("folk_image") | Some("image_url")))
            .count(),
        _ => 0,
    }
}

/// Strip `<attached_file ...>...</attached_file>` blocks for clean UI display,
/// returning `(badges, visible_text)`.
pub fn extract_display_parts(msg: &Value) -> (Vec<(String, String)>, String) {
    let mut badges: Vec<(String, String)> = Vec::new();
    let raw = content_text_only(msg);
    if let Some(Value::Arr(parts)) = msg.get("content") {
        for p in parts {
            if p.get_str("type") == Some("folk_image") {
                let name = p.get_str("name").unwrap_or("image").to_string();
                badges.push(("IMG".to_string(), name));
            } else if p.get_str("type") == Some("image_url") {
                badges.push(("IMG".to_string(), "image".to_string()));
            }
        }
    }
    let mut cleaned = String::new();
    let mut rest = raw.as_str();
    while let Some(start) = rest.find("<attached_file ") {
        cleaned.push_str(&rest[..start]);
        let after_start = &rest[start..];
        let Some(tag_end) = after_start.find('>') else {
            cleaned.push_str(after_start);
            rest = "";
            break;
        };
        let header = &after_start[..tag_end];
        let name = extract_attr(header, "name").unwrap_or("file").to_string();
        let kind = extract_attr(header, "kind").unwrap_or("FILE").to_string();
        badges.push((kind, name));
        let body = &after_start[tag_end + 1..];
        if let Some(close) = body.find("</attached_file>") {
            rest = &body[close + "</attached_file>".len()..];
        } else {
            rest = "";
            break;
        }
    }
    cleaned.push_str(rest);
    (badges, cleaned.trim().to_string())
}

fn extract_attr<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("{key}=\"");
    let idx = tag.find(&needle)?;
    let val = &tag[idx + needle.len()..];
    let end = val.find('"')?;
    Some(&val[..end])
}

/// Format display text with inline `[IMG foo.png]` / `[FILE bar.rs]` header tags
/// for `session_lines` (parsed back into chips by `render_message`).
pub fn message_display_line(msg: &Value) -> String {
    let (badges, body) = extract_display_parts(msg);
    if badges.is_empty() {
        return body;
    }
    let prefix: Vec<String> = badges
        .into_iter()
        .map(|(k, name)| format!("[{k} {name}]"))
        .collect();
    if body.is_empty() {
        prefix.join(" ")
    } else {
        format!("{}\n{}", prefix.join(" "), body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny_png() -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        b.extend_from_slice(&13u32.to_be_bytes());
        b.extend_from_slice(b"IHDR");
        b.extend_from_slice(&32u32.to_be_bytes());
        b.extend_from_slice(&24u32.to_be_bytes());
        b.extend_from_slice(&[8, 6, 0, 0, 0]);
        b.extend_from_slice(&[0; 4]);
        b
    }

    #[test]
    fn base64_and_image_detection_work() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
        let png = tiny_png();
        assert_eq!(detect_image_mime(&png, None), Some("image/png"));
        assert_eq!(png_dimensions(&png), Some((32, 24)));
        assert_eq!(detect_image_mime(b"\xff\xd8\xff\xe0", None), Some("image/jpeg"));
        assert_eq!(
            detect_image_mime(b"RIFF\x00\x00\x00\x00WEBP", None),
            Some("image/webp")
        );
        assert_eq!(detect_image_mime(b"GIF89a", None), Some("image/gif"));
        assert_eq!(detect_image_mime(b"plain text", Some(Path::new("a.txt"))), None);
    }

    #[test]
    fn prepare_file_and_expand_mentions_reject_traversal() {
        let dir = std::env::temp_dir().join(format!("folk-attach-test-{}", std::process::id()));
        let sess = dir.join("sess");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&sess).unwrap();
        fs::write(dir.join("notes.txt"), "hello world").unwrap();
        fs::write(dir.join("big.txt"), "a".repeat(MAX_INLINE_TEXT_BYTES + 2000)).unwrap();
        let png_path = dir.join("shot.png");
        fs::write(&png_path, tiny_png()).unwrap();

        let att_img = prepare_file_attachment(&sess, &png_path).unwrap();
        assert!(att_img.is_image());
        assert_eq!(att_img.meta_label(), "32×24");

        let att_small = prepare_file_attachment(&sess, &dir.join("notes.txt")).unwrap();
        assert_eq!(att_small.inline_text.as_deref(), Some("hello world"));

        let att_big = prepare_file_attachment(&sess, &dir.join("big.txt")).unwrap();
        assert!(att_big.inline_text.unwrap().contains("truncated"));

        let (_, mentions) =
            expand_file_mentions(&dir, Some(&sess), "check @notes.txt and @../etc/passwd");
        assert_eq!(mentions.len(), 1);
        assert_eq!(mentions[0].name, "notes.txt");

        let msg = build_user_message("look at this", &[att_img, att_small]);
        let (badges, text) = extract_display_parts(&msg);
        assert_eq!(text, "look at this");
        assert_eq!(badges.len(), 2);
        assert_eq!(badges[0].0, "IMG");
        assert_eq!(badges[1].0, "FILE");
        assert_eq!(escape_xml_attr("a\"b<c>&\nd"), "a&quot;b&lt;c&gt;&amp; d");
        let _ = fs::remove_dir_all(&dir);
    }
}
