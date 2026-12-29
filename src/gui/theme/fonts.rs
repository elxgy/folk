// Font loading, cached ellipsize/text measurement, and compact formatters.
use super::theme;
use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::sync::Arc;

const SANS: &str = "/usr/share/fonts/noto/NotoSans-Regular.ttf";
const MONO: &str = "/usr/share/fonts/noto/NotoSansMono-Regular.ttf";

pub(crate) fn measure_text_w(ui: &egui::Ui, text: &str, font: FontId) -> f32 {
    ui.fonts_mut(|fv| {
        fv.layout(text.to_string(), font, theme().ink, f32::INFINITY)
            .size()
            .x
    })
}

pub(crate) fn f(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}
pub(crate) fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}
pub(crate) fn fb(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("Bold".into()))
}
pub(crate) fn fm(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("Medium".into()))
}
pub(crate) fn fi(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("Italic".into()))
}
pub(crate) fn fbi(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("BoldItalic".into()))
}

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

thread_local! {
    static ELLIPSIZE_CACHE: RefCell<HashMap<(String, u8, u32, i32, u32), String>> =
        RefCell::new(HashMap::new());
}

fn font_family_tag(f: &FontFamily) -> u8 {
    match f {
        FontFamily::Proportional => 0,
        FontFamily::Monospace => 1,
        FontFamily::Name(n) => match n.as_ref() {
            "Medium" => 2,
            "Bold" => 3,
            "Italic" => 4,
            "BoldItalic" => 5,
            _ => 6,
        },
    }
}

pub(crate) fn ellipsize(ctx: &egui::Context, text: &str, font: FontId, max_px: f32) -> String {
    if max_px <= 0.0 || text.is_empty() {
        return String::new();
    }
    let key = (
        text.to_string(),
        font_family_tag(&font.family),
        (font.size * 10.0).round() as u32,
        (max_px * 2.0).round() as i32,
        (ctx.pixels_per_point() * 100.0).round() as u32,
    );
    if let Some(hit) = ELLIPSIZE_CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return hit;
    }
    let width = |s: &str| -> f32 {
        ctx.fonts_mut(|f| {
            f.layout(s.to_string(), font.clone(), Color32::WHITE, f32::INFINITY)
                .size()
                .x
        })
    };
    let out = if width(text) <= max_px {
        text.to_string()
    } else {
        let chars: Vec<char> = text.chars().collect();
        let mut lo = 0usize;
        let mut hi = chars.len();
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            let candidate: String = chars[..mid.min(chars.len())].iter().collect();
            if width(&format!("{}…", candidate)) <= max_px {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        let kept: String = chars[..lo].iter().collect();
        format!("{}…", kept.trim_end())
    };
    ELLIPSIZE_CACHE.with(|c| {
        let mut map = c.borrow_mut();
        if map.len() > 2048 {
            map.clear();
        }
        map.insert(key, out.clone());
    });
    out
}

pub(crate) fn system_font_path(family: &str) -> Option<String> {
    let out = std::process::Command::new("fc-match")
        .args(["-f", "%{file}", family])
        .output()
        .ok()?;
    let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if p.is_empty() {
        None
    } else {
        Some(p)
    }
}

pub(crate) fn ensure_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let sans_path = system_font_path("sans-serif").unwrap_or_else(|| SANS.to_string());
    let mono_path = system_font_path("monospace").unwrap_or_else(|| MONO.to_string());
    if let Ok(bytes) = fs::read(&sans_path) {
        fonts
            .font_data
            .insert("noto".to_owned(), Arc::new(FontData::from_owned(bytes)));
        fonts
            .families
            .get_mut(&FontFamily::Proportional)
            .unwrap()
            .insert(0, "noto".to_owned());
    }
    if let Ok(bytes) = fs::read(&mono_path) {
        fonts.font_data.insert(
            "noto-mono".to_owned(),
            Arc::new(FontData::from_owned(bytes)),
        );
        fonts
            .families
            .get_mut(&FontFamily::Monospace)
            .unwrap()
            .insert(0, "noto-mono".to_owned());
    }
    let prop_fallback = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let faces: [(&str, &str, &str, &str); 4] = [
        ("Medium", "NotoSans-Medium.ttf", "sans-serif:medium", "noto-medium"),
        ("Bold", "NotoSans-Bold.ttf", "sans-serif:bold", "noto-bold"),
        ("Italic", "NotoSans-Italic.ttf", "sans-serif:italic", "noto-italic"),
        (
            "BoldItalic",
            "NotoSans-BoldItalic.ttf",
            "sans-serif:bold:italic",
            "noto-bold-italic",
        ),
    ];
    for (family, fallback_file, pattern, key) in faces {
        let candidates = [
            format!("/usr/share/fonts/noto/{}", fallback_file),
            format!("/usr/share/fonts/truetype/noto/{}", fallback_file),
            format!("/usr/share/fonts/google-noto/{}", fallback_file),
        ];
        let path = system_font_path(pattern)
            .filter(|p| fs::metadata(p).map(|m| m.len() > 0).unwrap_or(false))
            .or_else(|| {
                candidates
                    .into_iter()
                    .find(|p| fs::metadata(p).map(|m| m.len() > 0).unwrap_or(false))
            })
            .unwrap_or_else(|| format!("/usr/share/fonts/noto/{}", fallback_file));
        let mut chain: Vec<String> = Vec::new();
        if let Ok(bytes) = fs::read(&path) {
            fonts
                .font_data
                .insert(key.to_owned(), Arc::new(FontData::from_owned(bytes)));
            chain.push(key.to_owned());
        }
        chain.extend(prop_fallback.iter().cloned());
        fonts.families.insert(FontFamily::Name(family.into()), chain);
    }
    ctx.set_fonts(fonts);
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
    format!("{}…", kept)
}

pub(crate) fn fmt_size(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{} B", bytes)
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
    fn fmt_k_scales() {
        assert_eq!(fmt_k(999), "999");
        assert_eq!(fmt_k(1500), "1,500");
        assert_eq!(fmt_k(1_200_000), "1,200,000");
    }

    #[test]
    fn fmt_tokens_compact_formats_cleanly() {
        assert_eq!(fmt_tokens_compact(0), "0");
        assert_eq!(fmt_tokens_compact(850), "850");
        assert_eq!(fmt_tokens_compact(1_200), "1.2k");
        assert_eq!(fmt_tokens_compact(44_800), "44.8k");
        assert_eq!(fmt_tokens_compact(45_000), "45k");
        assert_eq!(fmt_tokens_compact(99_990), "100k");
        assert_eq!(fmt_tokens_compact(262_144), "262k");
        assert_eq!(fmt_tokens_compact(1_000_000), "1.0m");
    }

    #[test]
    fn truncate_counts_chars_not_bytes() {
        assert_eq!(truncate("abc", 5), "abc");
        assert!(truncate("abcdef", 3).starts_with("abc"));
        assert_eq!(truncate("日本語のタイトルです", 4), "日本語の…");
        assert_eq!(truncate("🚀 Deploy pipeline", 6), "🚀 Depl…");
        assert_eq!(collapse_ws("a\n  b\tc"), "a b c");
        assert_eq!(monogram("🚀 Deploy"), "D");
        assert_eq!(monogram("fix bug"), "F");
        assert_eq!(monogram("über"), "Ü");
        assert_eq!(monogram("日本語"), "日");
        assert_eq!(monogram("---"), "·");
    }
}
