//! Pure-Rust HTML-to-Markdown readability extractor and query-focused section ranker.
use std::collections::HashSet;

// ---------------------------------------------------------------------------
// HTML -> Clean Markdown readability extractor (std-only)
// ---------------------------------------------------------------------------

pub fn decode_html_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'&' {
            if let Some(semi) = bytes[i + 1..].iter().take(12).position(|&b| b == b';') {
                let ent = &input[i + 1..i + 1 + semi];
                if let Some(decoded) = decode_one_entity(ent) {
                    out.push_str(&decoded);
                    i += semi + 2;
                    continue;
                }
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn decode_one_entity(ent: &str) -> Option<String> {
    if let Some(hex) = ent.strip_prefix("#x").or_else(|| ent.strip_prefix("#X")) {
        let code = u32::from_str_radix(hex, 16).ok()?;
        return char::from_u32(code).map(|c| c.to_string());
    }
    if let Some(dec) = ent.strip_prefix('#') {
        let code = dec.parse::<u32>().ok()?;
        return char::from_u32(code).map(|c| c.to_string());
    }
    let s = match ent {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => " ",
        "mdash" => "—",
        "ndash" => "–",
        "hellip" => "…",
        "lsquo" => "‘",
        "rsquo" => "’",
        "ldquo" => "“",
        "rdquo" => "”",
        "bull" => "•",
        "middot" => "·",
        "copy" => "©",
        "reg" => "®",
        "trade" => "™",
        "laquo" => "«",
        "raquo" => "»",
        "rarr" => "→",
        "larr" => "←",
        "times" => "×",
        "divide" => "÷",
        _ => return None,
    };
    Some(s.to_string())
}

fn resolve_href(base_url: &str, raw_href: &str) -> Option<String> {
    let href = decode_html_entities(raw_href.trim());
    let href = href.trim();
    if href.is_empty()
        || href.starts_with('#')
        || href.to_ascii_lowercase().starts_with("javascript:")
        || href.to_ascii_lowercase().starts_with("mailto:")
        || href.to_ascii_lowercase().starts_with("tel:")
        || href.to_ascii_lowercase().starts_with("data:")
    {
        return None;
    }
    if href.starts_with("http://") || href.starts_with("https://") {
        return Some(href.to_string());
    }
    let (scheme, after_scheme) = base_url.split_once("://")?;
    if href.starts_with("//") {
        return Some(format!("{scheme}:{href}"));
    }
    let origin_end = after_scheme.find('/').unwrap_or(after_scheme.len());
    let origin = format!("{scheme}://{}", &after_scheme[..origin_end]);
    if href.starts_with('/') {
        return Some(format!("{origin}{href}"));
    }
    let path_only = after_scheme[origin_end..]
        .split(['?', '#'])
        .next()
        .unwrap_or("/");
    let dir = match path_only.rfind('/') {
        Some(idx) => &path_only[..=idx],
        None => "/",
    };
    let combined = format!("{dir}{href}");
    let (raw_path, suffix) = match combined.find(['?', '#']) {
        Some(i) => (&combined[..i], &combined[i..]),
        None => (combined.as_str(), ""),
    };
    let trailing_slash = raw_path.ends_with('/');
    let mut segs: Vec<&str> = Vec::new();
    for seg in raw_path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                segs.pop();
            }
            other => segs.push(other),
        }
    }
    let mut norm = format!("/{}", segs.join("/"));
    if trailing_slash && norm.len() > 1 {
        norm.push('/');
    }
    Some(format!("{origin}{norm}{suffix}"))
}

fn find_attr(attrs: &str, name: &str) -> Option<String> {
    let bytes = attrs.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
            && bytes[i] != b'>'
        {
            i += 1;
        }
        if start == i {
            i += 1;
            continue;
        }
        let key = &attrs[start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut val = String::new();
        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let q = bytes[i];
                i += 1;
                let vs = i;
                while i < bytes.len() && bytes[i] != q {
                    i += 1;
                }
                val = attrs[vs..i].to_string();
                if i < bytes.len() {
                    i += 1;
                }
            } else {
                let vs = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
                    i += 1;
                }
                val = attrs[vs..i].to_string();
            }
        }
        if key.eq_ignore_ascii_case(name) {
            return Some(decode_html_entities(&val));
        }
    }
    None
}

fn extract_tag_inner<'a>(html: &'a str, tag: &str) -> Option<&'a str> {
    let lower = html.to_ascii_lowercase();
    let open_pat = format!("<{tag}");
    let close_pat = format!("</{tag}");
    let mut search_from = 0;
    while let Some(rel) = lower[search_from..].find(&open_pat) {
        let pos = search_from + rel;
        let after = lower.as_bytes().get(pos + open_pat.len()).copied();
        if !matches!(after, Some(b'>' | b' ' | b'\t' | b'\n' | b'\r' | b'/')) {
            search_from = pos + open_pat.len();
            continue;
        }
        let gt = lower[pos..].find('>')? + pos;
        let content_start = gt + 1;
        // Match nested same-named tags properly.
        let mut depth = 1usize;
        let mut scan = content_start;
        while scan < lower.len() {
            let next_open = lower[scan..].find(&open_pat).map(|o| scan + o);
            let next_close = lower[scan..].find(&close_pat).map(|c| scan + c);
            match (next_open, next_close) {
                (_, None) => return None,
                (Some(o), Some(c)) if o < c => {
                    let ch = lower.as_bytes().get(o + open_pat.len()).copied();
                    if matches!(ch, Some(b'>' | b' ' | b'\t' | b'\n' | b'\r')) {
                        depth += 1;
                    }
                    scan = o + open_pat.len();
                }
                (_, Some(c)) => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(&html[content_start..c]);
                    }
                    scan = c + close_pat.len();
                }
            }
        }
        return None;
    }
    None
}

fn extract_meta_description(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let mut i = 0;
    while let Some(rel) = lower[i..].find("<meta") {
        let pos = i + rel;
        let Some(gt) = html[pos..].find('>') else {
            break;
        };
        let attrs = &html[pos + 5..pos + gt];
        let name = find_attr(attrs, "name")
            .or_else(|| find_attr(attrs, "property"))
            .unwrap_or_default()
            .to_ascii_lowercase();
        if matches!(name.as_str(), "description" | "og:description") {
            if let Some(content) = find_attr(attrs, "content") {
                let clean = collapse_ws(&content);
                if !clean.is_empty() {
                    return Some(clean);
                }
            }
        }
        i = pos + gt + 1;
    }
    None
}

fn rough_text_len(html: &str) -> usize {
    let mut in_tag = false;
    let mut count = 0usize;
    for b in html.bytes() {
        match b {
            b'<' => in_tag = true,
            b'>' => in_tag = false,
            _ if !in_tag && !b.is_ascii_whitespace() => count += 1,
            _ => {}
        }
    }
    count
}

fn detect_code_lang(attrs: &str) -> Option<String> {
    let cls = find_attr(attrs, "class")?;
    for tok in cls.split_whitespace() {
        let low = tok.to_ascii_lowercase();
        let lang = low
            .strip_prefix("language-")
            .or_else(|| low.strip_prefix("lang-"))
            .or_else(|| low.strip_prefix("highlight-source-"));
        if let Some(l) = lang {
            let clean: String = l
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '#' | '-' | '_'))
                .collect();
            if !clean.is_empty() && clean.len() <= 24 {
                return Some(clean);
            }
        }
    }
    None
}

fn is_skip_tag(tag: &str) -> bool {
    matches!(
        tag,
        "script"
            | "style"
            | "noscript"
            | "template"
            | "svg"
            | "canvas"
            | "iframe"
            | "nav"
            | "aside"
            | "footer"
            | "form"
            | "head"
    )
}

fn is_void_tag(tag: &str) -> bool {
    matches!(
        tag,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

fn is_skip_attrs(attrs: &str) -> bool {
    if attrs.trim().is_empty() {
        return false;
    }
    if let Some(role) = find_attr(attrs, "role") {
        let r = role.trim().to_ascii_lowercase();
        if matches!(
            r.as_str(),
            "navigation" | "banner" | "complementary" | "search" | "contentinfo"
        ) {
            return true;
        }
    }
    if let Some(hidden) = find_attr(attrs, "aria-hidden") {
        if hidden.trim().eq_ignore_ascii_case("true") {
            return true;
        }
    }
    false
}

fn extract_json_ld_summary(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let mut pos = 0usize;
    let mut parts: Vec<String> = Vec::new();
    while let Some(rel) = lower[pos..].find("<script") {
        let start = pos + rel;
        let Some(gt_rel) = html[start..].find('>') else {
            break;
        };
        let attrs = &html[start + 7..start + gt_rel];
        let body_start = start + gt_rel + 1;
        let Some(end_rel) = lower[body_start..].find("</script>") else {
            break;
        };
        pos = body_start + end_rel + 9;
        let is_ld = find_attr(attrs, "type")
            .map(|t| t.to_ascii_lowercase().contains("ld+json"))
            .unwrap_or(false);
        if !is_ld {
            continue;
        }
        let raw = html[body_start..body_start + end_rel].trim();
        let Ok(val) = crate::json::parse(raw) else {
            continue;
        };
        for key in ["headline", "name", "description", "articleBody", "text"] {
            if let Some(s) = val.get_str(key) {
                let clean = collapse_ws(&decode_html_entities(&strip_all_tags(s)));
                if clean.len() >= 12 && !parts.iter().any(|p| p == &clean) {
                    parts.push(clean);
                }
            }
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("\n\n"))
    }
}

pub fn html_to_markdown(html: &str, base_url: &str) -> String {
    let title = extract_tag_inner(html, "title")
        .map(|t| collapse_ws(&decode_html_entities(&strip_all_tags(t))))
        .filter(|t| !t.is_empty());
    let description = extract_meta_description(html);

    // Prefer <main> or <article> when substantial; otherwise <body> or full doc.
    let region = extract_tag_inner(html, "main")
        .filter(|s| rough_text_len(s) >= 180)
        .or_else(|| extract_tag_inner(html, "article").filter(|s| rough_text_len(s) >= 180))
        .or_else(|| extract_tag_inner(html, "body"))
        .unwrap_or(html);

    let mut body = render_html_region(region, base_url);
    // SPA shell fallback: when the visible HTML body is nearly empty, extract JSON-LD metadata.
    if body.split_whitespace().collect::<String>().len() < 160 {
        if let Some(ld) = extract_json_ld_summary(html) {
            if !body.trim().is_empty() {
                body.push_str("\n\n");
            }
            body.push_str(&ld);
        }
    }
    let mut out = String::new();
    if let Some(t) = title {
        let already_titled = body
            .lines()
            .find(|l| !l.trim().is_empty())
            .is_some_and(|l| {
                l.trim()
                    .trim_start_matches('#')
                    .trim()
                    .eq_ignore_ascii_case(&t)
            });
        if !already_titled {
            out.push_str("# ");
            out.push_str(&t);
            out.push('\n');
        }
    }
    if let Some(desc) = description {
        if !body.contains(&desc) && desc.len() <= 320 {
            out.push_str("> ");
            out.push_str(&desc);
            out.push_str("\n\n");
        } else if !out.is_empty() {
            out.push('\n');
        }
    } else if !out.is_empty() {
        out.push('\n');
    }
    out.push_str(&body);
    normalize_markdown(&out)
}

fn render_html_region(html: &str, base_url: &str) -> String {
    let mut out = String::with_capacity(html.len() / 2);
    let bytes = html.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    let mut skip_stack: Vec<String> = Vec::new();
    let mut pre_depth = 0usize;
    let mut inline_code = false;
    let mut list_stack: Vec<(bool, usize)> = Vec::new(); // (ordered, counter)
    let mut blockquote_depth = 0usize;
    let mut link_href: Option<String> = None;
    let mut link_buf = String::new();
    let mut in_table = false;
    let mut table_row: Vec<String> = Vec::new();
    let mut table_header_row = false;
    let mut table_wrote_sep = false;
    let mut cell_buf: Option<String> = None;

    let push_text = |text: &str,
                     out: &mut String,
                     link_href: &Option<String>,
                     link_buf: &mut String,
                     cell_buf: &mut Option<String>| {
        if let Some(cb) = cell_buf.as_mut() {
            cb.push_str(text);
        } else if link_href.is_some() {
            link_buf.push_str(text);
        } else {
            out.push_str(text);
        }
    };

    while i < len {
        if bytes[i] == b'<' {
            // HTML comment
            if html[i..].starts_with("<!--") {
                if let Some(end) = html[i + 4..].find("-->") {
                    i += 4 + end + 3;
                    continue;
                }
                break;
            }
            // Find end of tag (respecting quotes)
            let mut j = i + 1;
            let mut quote: u8 = 0;
            while j < len {
                let b = bytes[j];
                if quote != 0 {
                    if b == quote {
                        quote = 0;
                    }
                } else if b == b'"' || b == b'\'' {
                    quote = b;
                } else if b == b'>' {
                    break;
                }
                j += 1;
            }
            if j >= len {
                break;
            }
            let raw_tag = html[i + 1..j].trim();
            i = j + 1;
            if raw_tag.is_empty() || raw_tag.starts_with('!') || raw_tag.starts_with('?') {
                continue;
            }
            let closing = raw_tag.starts_with('/');
            let self_closing = raw_tag.ends_with('/');
            let inner = raw_tag.trim_start_matches('/').trim_end_matches('/').trim();
            let (tag_raw, attrs) = match inner.find(|c: char| c.is_ascii_whitespace()) {
                Some(sp) => (&inner[..sp], &inner[sp..]),
                None => (inner, ""),
            };
            let tag = tag_raw.to_ascii_lowercase();

            if !skip_stack.is_empty() {
                if closing {
                    if let Some(pos) = skip_stack.iter().rposition(|t| t == &tag) {
                        skip_stack.truncate(pos);
                    }
                } else if !self_closing
                    && !is_void_tag(&tag)
                    && (is_skip_tag(&tag) || skip_stack.last().is_some_and(|top| top == &tag))
                {
                    skip_stack.push(tag);
                }
                continue;
            }

            if !closing
                && !self_closing
                && !is_void_tag(&tag)
                && (is_skip_tag(&tag) || is_skip_attrs(attrs))
            {
                skip_stack.push(tag);
                continue;
            }

            match tag.as_str() {
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                    if !closing {
                        let lvl = tag.as_bytes()[1].saturating_sub(b'0').clamp(1, 6) as usize;
                        ensure_blank_line(&mut out);
                        for _ in 0..lvl {
                            out.push('#');
                        }
                        out.push(' ');
                    } else {
                        ensure_blank_line(&mut out);
                    }
                }
                "p" | "section" | "article" | "header" | "div" | "dl" => {
                    if cell_buf.is_none() && pre_depth == 0 {
                        if tag == "p" {
                            ensure_blank_line(&mut out);
                        } else {
                            ensure_newline(&mut out);
                        }
                    }
                }
                "strong" | "b" if pre_depth == 0 && !inline_code => {
                    push_text("**", &mut out, &link_href, &mut link_buf, &mut cell_buf);
                }
                "em" | "i" if pre_depth == 0 && !inline_code => {
                    push_text("*", &mut out, &link_href, &mut link_buf, &mut cell_buf);
                }
                "del" | "s" if pre_depth == 0 && !inline_code => {
                    push_text("~~", &mut out, &link_href, &mut link_buf, &mut cell_buf);
                }
                "img" if !closing && pre_depth == 0 => {
                    if let Some(alt) = find_attr(attrs, "alt") {
                        let clean = collapse_ws(&alt);
                        if clean.len() >= 3 && clean.len() <= 140 {
                            push_text(
                                &format!("[image: {clean}]"),
                                &mut out,
                                &link_href,
                                &mut link_buf,
                                &mut cell_buf,
                            );
                        }
                    }
                }
                "br" => {
                    push_text("\n", &mut out, &link_href, &mut link_buf, &mut cell_buf);
                }
                "hr" => {
                    ensure_blank_line(&mut out);
                    out.push_str("---\n\n");
                }
                "blockquote" => {
                    if !closing {
                        blockquote_depth += 1;
                        ensure_blank_line(&mut out);
                        out.push_str("> ");
                    } else {
                        blockquote_depth = blockquote_depth.saturating_sub(1);
                        ensure_blank_line(&mut out);
                    }
                }
                "pre" => {
                    if !closing {
                        pre_depth += 1;
                        if pre_depth == 1 {
                            ensure_blank_line(&mut out);
                            let lang = detect_code_lang(attrs).unwrap_or_default();
                            out.push_str("```");
                            out.push_str(&lang);
                            out.push('\n');
                        }
                    } else if pre_depth > 0 {
                        pre_depth -= 1;
                        if pre_depth == 0 {
                            if !out.ends_with('\n') {
                                out.push('\n');
                            }
                            out.push_str("```\n\n");
                        }
                    }
                }
                "code" => {
                    if pre_depth > 0 {
                        // Attach language hint if <pre><code class="language-rust">
                        if !closing && out.ends_with("```\n") {
                            if let Some(lang) = detect_code_lang(attrs) {
                                out.truncate(out.len() - 1);
                                out.push_str(&lang);
                                out.push('\n');
                            }
                        }
                    } else if !closing && !inline_code {
                        inline_code = true;
                        push_text("`", &mut out, &link_href, &mut link_buf, &mut cell_buf);
                    } else if closing && inline_code {
                        inline_code = false;
                        push_text("`", &mut out, &link_href, &mut link_buf, &mut cell_buf);
                    }
                }
                "ul" => {
                    if !closing {
                        if list_stack.is_empty() {
                            ensure_blank_line(&mut out);
                        }
                        list_stack.push((false, 0));
                    } else {
                        list_stack.pop();
                        if list_stack.is_empty() {
                            ensure_blank_line(&mut out);
                        }
                    }
                }
                "ol" => {
                    if !closing {
                        if list_stack.is_empty() {
                            ensure_blank_line(&mut out);
                        }
                        list_stack.push((true, 0));
                    } else {
                        list_stack.pop();
                        if list_stack.is_empty() {
                            ensure_blank_line(&mut out);
                        }
                    }
                }
                "li" => {
                    if !closing {
                        ensure_newline(&mut out);
                        let indent = "  ".repeat(list_stack.len().saturating_sub(1));
                        out.push_str(&indent);
                        if let Some((ordered, cnt)) = list_stack.last_mut() {
                            if *ordered {
                                *cnt += 1;
                                out.push_str(&format!("{cnt}. "));
                            } else {
                                out.push_str("- ");
                            }
                        } else {
                            out.push_str("- ");
                        }
                    } else {
                        ensure_newline(&mut out);
                    }
                }
                "dt" => {
                    if !closing {
                        ensure_newline(&mut out);
                        out.push_str("- **");
                    } else {
                        out.push_str("**: ");
                    }
                }
                "dd" => {
                    if closing {
                        ensure_newline(&mut out);
                    }
                }
                "a" => {
                    if !closing {
                        if let Some(href) = find_attr(attrs, "href") {
                            if let Some(resolved) = resolve_href(base_url, &href) {
                                link_href = Some(resolved);
                                link_buf.clear();
                            }
                        }
                    } else if let Some(href) = link_href.take() {
                        let label = collapse_ws(&link_buf);
                        link_buf.clear();
                        if !label.is_empty() {
                            let formatted = if label == href {
                                href
                            } else {
                                format!("[{label}]({href})")
                            };
                            if let Some(cb) = cell_buf.as_mut() {
                                cb.push_str(&formatted);
                            } else {
                                out.push_str(&formatted);
                            }
                        }
                    }
                }
                "table" => {
                    if !closing {
                        in_table = true;
                        table_wrote_sep = false;
                        table_row.clear();
                        ensure_blank_line(&mut out);
                    } else {
                        in_table = false;
                        cell_buf = None;
                        ensure_blank_line(&mut out);
                    }
                }
                "tr" if in_table => {
                    if !closing {
                        table_row.clear();
                        table_header_row = false;
                    } else if !table_row.is_empty() {
                        let cols = table_row.len();
                        out.push_str("| ");
                        out.push_str(&table_row.join(" | "));
                        out.push_str(" |\n");
                        if (table_header_row || !table_wrote_sep) && cols > 0 {
                            if !table_wrote_sep {
                                out.push('|');
                                for _ in 0..cols {
                                    out.push_str(" --- |");
                                }
                                out.push('\n');
                                table_wrote_sep = true;
                            }
                        }
                        table_row.clear();
                    }
                }
                "th" | "td" if in_table => {
                    if !closing {
                        if tag == "th" {
                            table_header_row = true;
                        }
                        cell_buf = Some(String::new());
                    } else if let Some(raw_cell) = cell_buf.take() {
                        let clean = collapse_ws(&raw_cell).replace('|', "\\|");
                        table_row.push(clean);
                    }
                }
                _ => {}
            }
        } else {
            let start = i;
            while i < len && bytes[i] != b'<' {
                i += 1;
            }
            if !skip_stack.is_empty() {
                continue;
            }
            let decoded = decode_html_entities(&html[start..i]);
            if pre_depth > 0 {
                out.push_str(&decoded);
            } else {
                // Collapse whitespace runs to a single space while preserving word boundaries.
                let mut collapsed = String::with_capacity(decoded.len());
                let mut prev_ws = out.ends_with(|c: char| c.is_whitespace())
                    && cell_buf.is_none()
                    && link_href.is_none();
                for ch in decoded.chars() {
                    if ch.is_whitespace() {
                        if !prev_ws {
                            collapsed.push(' ');
                            prev_ws = true;
                        }
                    } else {
                        if blockquote_depth > 0 && out.ends_with('\n') && cell_buf.is_none() {
                            out.push_str("> ");
                        }
                        collapsed.push(ch);
                        prev_ws = false;
                    }
                }
                if !collapsed.is_empty() {
                    push_text(
                        &collapsed,
                        &mut out,
                        &link_href,
                        &mut link_buf,
                        &mut cell_buf,
                    );
                }
            }
        }
    }
    out
}

fn ensure_newline(out: &mut String) {
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
}

fn ensure_blank_line(out: &mut String) {
    if out.is_empty() {
        return;
    }
    if !out.ends_with('\n') {
        out.push_str("\n\n");
    } else if !out.ends_with("\n\n") {
        out.push('\n');
    }
}

pub(super) fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(super) fn strip_all_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

fn normalize_markdown(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut blank_run = 0usize;
    let mut in_fence = false;
    for line in raw.lines() {
        let trimmed_start = line.trim_start();
        if trimmed_start.starts_with("```") {
            in_fence = !in_fence;
            blank_run = 0;
            out.push_str(line.trim_end());
            out.push('\n');
            continue;
        }
        if in_fence {
            out.push_str(line.trim_end());
            out.push('\n');
            continue;
        }
        let cleaned = line.trim_end();
        if cleaned.trim().is_empty() {
            blank_run += 1;
            if blank_run <= 1 && !out.is_empty() {
                out.push('\n');
            }
        } else {
            blank_run = 0;
            out.push_str(cleaned);
            out.push('\n');
        }
    }
    out.trim().to_string()
}

// ---------------------------------------------------------------------------
// Query-focused section extraction & context-safe truncation
// ---------------------------------------------------------------------------

fn query_terms(query: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for tok in query
        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
        .map(|s| s.to_ascii_lowercase())
    {
        if tok.len() >= 2 && seen.insert(tok.clone()) {
            out.push(tok);
        }
    }
    out
}

fn split_markdown_chunks(doc: &str) -> Vec<String> {
    let mut sections: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_fence = false;
    for line in doc.lines() {
        if line.trim_start().starts_with("```") {
            in_fence = !in_fence;
        }
        let is_heading = !in_fence && line.starts_with('#') && line.contains(' ');
        if is_heading && !cur.trim().is_empty() {
            sections.push(cur.trim().to_string());
            cur.clear();
        }
        cur.push_str(line);
        cur.push('\n');
    }
    if !cur.trim().is_empty() {
        sections.push(cur.trim().to_string());
    }
    // Sub-split very large sections at paragraph boundaries so focused extraction stays crisp.
    let mut chunks = Vec::new();
    for sec in sections {
        if sec.len() <= 2400 {
            chunks.push(sec);
            continue;
        }
        let mut buf = String::new();
        for para in sec.split("\n\n") {
            if !buf.is_empty() && buf.len() + para.len() + 2 > 2200 {
                chunks.push(buf.trim().to_string());
                buf.clear();
            }
            if !buf.is_empty() {
                buf.push_str("\n\n");
            }
            buf.push_str(para);
        }
        if !buf.trim().is_empty() {
            chunks.push(buf.trim().to_string());
        }
    }
    chunks
}

pub fn extract_relevant_sections(doc: &str, query: &str, max_chars: usize) -> (String, bool) {
    if doc.chars().count() <= max_chars {
        return (doc.to_string(), false);
    }
    let terms = query_terms(query);
    if terms.is_empty() {
        return (truncate_chars(doc, max_chars), true);
    }
    let chunks = split_markdown_chunks(doc);
    if chunks.len() <= 1 {
        return (truncate_chars(doc, max_chars), true);
    }
    let mut scored: Vec<(usize, usize)> = Vec::new(); // (idx, score)
    for (idx, chunk) in chunks.iter().enumerate() {
        let low = chunk.to_ascii_lowercase();
        let first_line = low.lines().next().unwrap_or("");
        let mut distinct = 0usize;
        let mut score = 0usize;
        for t in &terms {
            let hits = low.matches(t.as_str()).count();
            if hits > 0 {
                distinct += 1;
                score += hits.min(6);
                if first_line.contains(t.as_str()) {
                    score += 5;
                }
            }
        }
        score += distinct * 8;
        if score > 0 {
            scored.push((idx, score));
        }
    }
    if scored.is_empty() {
        let head = truncate_chars(doc, max_chars.saturating_sub(90));
        return (
            format!("{head}\n\n[note: query terms did not match directly; showing document start]"),
            true,
        );
    }
    scored.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let mut chosen: Vec<usize> = Vec::new();
    let mut used = 0usize;
    // Always keep chunk 0 (page title/lead) if short enough.
    if let Some(first) = chunks.first() {
        let flen = first.chars().count();
        if flen <= max_chars / 4 {
            chosen.push(0);
            used += flen + 6;
        }
    }
    for (idx, _) in scored {
        if chosen.contains(&idx) {
            continue;
        }
        let clen = chunks[idx].chars().count();
        if used + clen + 8 <= max_chars {
            chosen.push(idx);
            used += clen + 8;
        } else if chosen.is_empty() {
            chosen.push(idx);
            break;
        }
    }
    chosen.sort_unstable();
    let mut out = String::new();
    let mut prev: Option<usize> = None;
    for idx in &chosen {
        if let Some(p) = prev {
            if *idx > p + 1 {
                out.push_str("\n\n…\n\n");
            } else {
                out.push_str("\n\n");
            }
        }
        out.push_str(&chunks[*idx]);
        prev = Some(*idx);
    }
    if out.chars().count() > max_chars {
        out = truncate_chars(&out, max_chars);
    }
    out.push_str(&format!(
        "\n\n[focused on \"{}\": {} of {} sections shown]",
        query.trim(),
        chosen.len(),
        chunks.len()
    ));
    (out, true)
}

pub(super) fn truncate_chars(s: &str, max_chars: usize) -> String {
    let total = s.chars().count();
    if total <= max_chars {
        return s.to_string();
    }
    let keep: String = s.chars().take(max_chars).collect();
    format!("{keep}\n\n[truncated at {max_chars} of {total} chars]")
}
