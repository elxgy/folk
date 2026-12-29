use crate::json::Value;

/// Parse tool-call JSON arguments, silently repairing common local-model slips
/// (markdown code fences, wrapper prose around `{...}`, and trailing commas
/// before `}` / `]` outside string literals).
pub fn parse_tool_args_lenient(raw: &str) -> Result<Value, String> {
    parse_tool_args_lenient_tracked(raw).map(|(v, _)| v)
}

/// Same as `parse_tool_args_lenient`, also returning `true` when repair was applied.
pub fn parse_tool_args_lenient_tracked(raw: &str) -> Result<(Value, bool), String> {
    if raw.trim().is_empty() {
        return Ok((Value::obj(vec![]), false));
    }
    let strict_err = match crate::json::parse(raw) {
        Ok(v) => return Ok((v, false)),
        Err(e) => e,
    };
    let mut s = raw.trim();
    if let Some(rest) = s.strip_prefix("```") {
        let after_lang = rest
            .split_once('\n')
            .map(|(_, body)| body)
            .unwrap_or(rest);
        if let Some(stripped) = after_lang.trim_end().strip_suffix("```") {
            s = stripped.trim();
        }
    }
    let candidate = extract_balanced_object(s).unwrap_or(s);
    let cleaned = strip_trailing_commas(candidate);
    crate::json::parse(&cleaned)
        .map(|v| (v, true))
        .map_err(|_| strict_err)
}

fn extract_balanced_object(s: &str) -> Option<&str> {
    let start = s.find('{')?;
    let bytes = s.as_bytes();
    let mut depth = 0usize;
    let mut in_str = false;
    let mut escaped = false;
    for (offset, &b) in bytes[start..].iter().enumerate() {
        if in_str {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' => depth += 1,
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(&s[start..=start + offset]);
                }
            }
            _ => {}
        }
    }
    None
}

fn strip_trailing_commas(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut in_str = false;
    let mut escaped = false;
    for i in 0..chars.len() {
        let c = chars[i];
        if in_str {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_str = false;
            }
            continue;
        }
        if c == '"' {
            in_str = true;
            out.push(c);
            continue;
        }
        if c == ',' {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() && matches!(chars[j], '}' | ']') {
                continue;
            }
        }
        out.push(c);
    }
    out
}
