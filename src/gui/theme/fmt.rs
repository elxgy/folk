// Compact string, token, file-size, and relative-time formatters.
pub(crate) fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn monogram(title: &str) -> String {
    title
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().collect::<String>())
        .unwrap_or_else(|| "·".to_string())
}

pub(crate) fn fmt_k(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.insert(0, ',');
        }
        out.insert(0, c);
    }
    out
}

pub(crate) fn fmt_tokens_compact(n: usize) -> String {
    if n < 1_000 {
        n.to_string()
    } else if n < 100_000 {
        let tenths = (n + 50) / 100;
        if tenths >= 1000 {
            "100k".to_string()
        } else if tenths % 10 == 0 {
            format!("{}k", tenths / 10)
        } else {
            format!("{}.{}k", tenths / 10, tenths % 10)
        }
    } else if n < 999_500 {
        format!("{}k", (n + 500) / 1_000)
    } else {
        let tenths = (n + 50_000) / 100_000;
        format!("{}.{}m", tenths / 10, tenths % 10)
    }
}

pub(crate) fn truncate(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let kept: String = s.chars().take(max_chars).collect();
    format!("{kept}…")
}

pub(crate) fn fmt_size(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

pub(crate) fn rel_time(t: std::time::SystemTime) -> String {
    let dur = std::time::SystemTime::now()
        .duration_since(t)
        .unwrap_or_default();
    let m = dur.as_secs() / 60;
    if m < 1 {
        "now".to_string()
    } else if m < 60 {
        format!("{m}m")
    } else if m < 60 * 24 {
        format!("{}h", m / 60)
    } else {
        format!("{}d", m / 60 / 24)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fmt_k_and_tokens_scale() {
        assert_eq!(fmt_k(999), "999");
        assert_eq!(fmt_k(1500), "1,500");
        assert_eq!(fmt_k(1_200_000), "1,200,000");
        assert_eq!(fmt_tokens_compact(0), "0");
        assert_eq!(fmt_tokens_compact(850), "850");
        assert_eq!(fmt_tokens_compact(1_200), "1.2k");
        assert_eq!(fmt_tokens_compact(44_800), "44.8k");
        assert_eq!(fmt_tokens_compact(262_144), "262k");
        assert_eq!(fmt_tokens_compact(1_000_000), "1.0m");
    }

    #[test]
    fn truncate_and_monogram_handle_unicode() {
        assert_eq!(truncate("abc", 5), "abc");
        assert_eq!(truncate("日本語のタイトルです", 4), "日本語の…");
        assert_eq!(collapse_ws("a\n  b\tc"), "a b c");
        assert_eq!(monogram("🚀 Deploy"), "D");
        assert_eq!(monogram("über"), "Ü");
        assert_eq!(monogram("---"), "·");
    }
}
