// Hex/JSON custom theme parsing, discovery, and resolution.
use super::{
    built_in_themes, rgba_u8, theme_storm_slate_dark, theme_storm_slate_light, Appearance, Theme,
    ThemeInfo, DEFAULT_THEME_ID,
};
use folk::json::{self, Value};
use gpui::Hsla;
use std::fs;
use std::path::{Path, PathBuf};

pub(crate) fn parse_hex_color(s: &str) -> Option<Hsla> {
    let hex = s.trim().strip_prefix('#').unwrap_or(s.trim());
    if hex.len() == 6 {
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        Some(rgba_u8(r, g, b, 255))
    } else if hex.len() == 8 {
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
        Some(rgba_u8(r, g, b, a))
    } else {
        None
    }
}

fn apply_color_overrides(t: &mut Theme, obj: &Value) {
    let Value::Obj(fields) = obj else {
        return;
    };
    let mut explicit_send_hover = false;
    let mut set_link: Option<Hsla> = None;
    for (k, v) in fields {
        if let Value::Num(n) = v {
            let rv = n.round().clamp(0.0, 24.0) as f32;
            match k.as_str() {
                "r_chip" => t.r_chip = rv,
                "r_ctrl" => t.r_ctrl = rv,
                "r_card" => t.r_card = rv,
                "r_modal" => t.r_modal = rv,
                _ => {}
            }
            continue;
        }
        let Value::Str(sv) = v else { continue };
        let Some(c) = parse_hex_color(sv) else { continue };
        match k.as_str() {
            "bg" => t.bg = c,
            "side" => t.side = c,
            "raised" => t.raised = c,
            "message" => t.message = c,
            "surface_ctrl" => t.surface_ctrl = c,
            "ink" => t.ink = c,
            "soft" => t.soft = c,
            "muted" => t.muted = c,
            "faint" => t.faint = c,
            "hair" => t.hair = c,
            "input_border" => t.input_border = c,
            "hover_side" => t.hover_side = c,
            "sel_side" => t.sel_side = c,
            "press_side" => t.press_side = c,
            "hover_strong" => t.hover_strong = c,
            "hover_bg" => t.hover_bg = c,
            "select" => t.select = c,
            "guide_line" => t.guide_line = c,
            "draft_tint" => t.draft_tint = c,
            "hover_tint" => t.hover_tint = c,
            "chip_subtle" => t.chip_subtle = c,
            "scrim" => t.scrim = c,
            "shadow" => t.shadow = c,
            "top_sheen" => t.top_sheen = c,
            "code_bg" => t.code_bg = c,
            "code_header" => t.code_header = c,
            "code_border" => t.code_border = c,
            "err_bg" => t.err_bg = c,
            "err_border" => t.err_border = c,
            "accent" | "link" => {
                t.link = c;
                set_link = Some(c);
            }
            "send_hover" => {
                t.send_hover = c;
                explicit_send_hover = true;
            }
            "primary_fg" => t.primary_fg = c,
            "link_prose" => t.link_prose = c,
            "badge_accent" => t.badge_accent = c,
            "ok" => t.ok = c,
            "warn" => t.warn = c,
            "red" => t.red = c,
            "destructive" => t.destructive = c,
            "destructive_hover" => t.destructive_hover = c,
            "destructive_fg" => t.destructive_fg = c,
            "diff_mod" => t.diff_mod = c,
            "diff_add_bg" => t.diff_add_bg = c,
            "diff_add_gutter" => t.diff_add_gutter = c,
            "diff_del_bg" => t.diff_del_bg = c,
            "diff_del_gutter" => t.diff_del_gutter = c,
            "diff_hunk_bg" => t.diff_hunk_bg = c,
            "find_bg" => t.find_bg = c,
            "find_active" => t.find_active = c,
            "find_row_bg" => t.find_row_bg = c,
            "sel_line_bg" => t.sel_line_bg = c,
            "track" => t.track = c,
            "tick" => t.tick = c,
            "syn_k" => t.syn_k = c,
            "syn_s" => t.syn_s = c,
            "syn_n" => t.syn_n = c,
            "syn_f" => t.syn_f = c,
            "mark_bg" => t.mark_bg = c,
            "mark_border" => t.mark_border = c,
            "mark_fg" => t.mark_fg = c,
            "mark_accent" => t.mark_accent = c,
            _ => {}
        }
    }
    if !explicit_send_hover {
        if let Some(c) = set_link {
            t.send_hover = c;
        }
    }
}

fn parse_custom_theme(raw: &str, stem: &str, builtins: &[ThemeInfo]) -> Option<ThemeInfo> {
    let v = json::parse(raw).ok()?;
    let id = v
        .get_str("id")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(stem)
        .to_string();
    let name = v
        .get_str("name")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&id)
        .to_string();
    let dark_name = v
        .get_str("dark_name")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&name)
        .to_string();
    let light_name = v
        .get_str("light_name")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&name)
        .to_string();
    let subtitle = v
        .get_str("subtitle")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Custom theme")
        .to_string();
    let base_id = v
        .get_str("base")
        .map(str::trim)
        .unwrap_or(DEFAULT_THEME_ID);
    let base = builtins
        .iter()
        .find(|b| b.id.eq_ignore_ascii_case(base_id))
        .unwrap_or(&builtins[0]);
    let mut dark = base.dark;
    let mut light = base.light;
    if let Some(colors) = v.get("colors") {
        match v.get_str("appearance").and_then(Appearance::parse_opt) {
            Some(Appearance::Dark) => apply_color_overrides(&mut dark, colors),
            Some(Appearance::Light) => apply_color_overrides(&mut light, colors),
            None => {
                apply_color_overrides(&mut dark, colors);
                apply_color_overrides(&mut light, colors);
            }
        }
    }
    if let Some(d_obj) = v.get("dark") {
        apply_color_overrides(&mut dark, d_obj);
    }
    if let Some(l_obj) = v.get("light") {
        apply_color_overrides(&mut light, l_obj);
    }
    dark.is_light = false;
    light.is_light = true;
    Some(ThemeInfo {
        id,
        dark_name,
        light_name,
        subtitle,
        is_custom: true,
        dark,
        light,
    })
}

pub(crate) fn load_custom_themes_from_dir(dir: &Path, builtins: &[ThemeInfo]) -> Vec<ThemeInfo> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("json"))
        .collect();
    paths.sort();
    let mut out = Vec::new();
    for p in paths {
        let stem = p
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("custom");
        if let Ok(raw) = fs::read_to_string(&p) {
            if let Some(info) = parse_custom_theme(&raw, stem, builtins) {
                out.push(info);
            }
        }
    }
    out
}

pub(crate) fn themes_dir() -> PathBuf {
    crate::gui::persistence::folk_dir().join("themes")
}

pub(crate) fn all_themes() -> Vec<ThemeInfo> {
    let mut list = built_in_themes();
    let builtins_ref = list.clone();
    let custom = load_custom_themes_from_dir(&themes_dir(), &builtins_ref);
    for c in custom {
        if let Some(existing) = list.iter_mut().find(|x| x.id == c.id) {
            *existing = c;
        } else {
            list.push(c);
        }
    }
    list
}

pub(crate) fn resolve_theme(
    themes: &[ThemeInfo],
    id: &str,
    appearance: Appearance,
) -> (String, Theme) {
    if let Some(info) = themes.iter().find(|t| t.id.eq_ignore_ascii_case(id.trim())) {
        return (info.id.clone(), info.for_appearance(appearance));
    }
    if let Some(def) = themes.iter().find(|t| t.id == DEFAULT_THEME_ID) {
        return (def.id.clone(), def.for_appearance(appearance));
    }
    let fallback = match appearance {
        Appearance::Dark => theme_storm_slate_dark(),
        Appearance::Light => theme_storm_slate_light(),
    };
    (DEFAULT_THEME_ID.to_string(), fallback)
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use gpui::Rgba;
    use std::fs;

    #[test]
    fn destructive_and_primary_keep_wcag_contrast_on_all_themes() {
        let lum = |c: Hsla| {
            let rgba: Rgba = c.into();
            let ch = |s: f32| {
                let s = s as f64;
                if s <= 0.03928 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * ch(rgba.r) + 0.7152 * ch(rgba.g) + 0.0722 * ch(rgba.b)
        };
        let ratio = |a: Hsla, b: Hsla| {
            let (la, lb) = (lum(a), lum(b));
            let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
            (hi + 0.05) / (lo + 0.05)
        };
        for info in built_in_themes() {
            for t in [info.dark, info.light] {
                assert!(ratio(t.destructive_fg, t.destructive) >= 4.5, "{} destructive", info.id);
                assert!(ratio(t.primary_fg, t.link) >= 4.5, "{} primary", info.id);
                assert!(ratio(t.primary_fg, t.send_hover) >= 4.5, "{} send_hover", info.id);
            }
        }
    }

    #[test]
    fn custom_themes_load_and_skip_invalid() {
        let dir = std::env::temp_dir().join(format!("folk-gpui-theme-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("nordic.json"),
            r##"{"name":"Nordic","base":"obsidian","dark":{"accent":"#88c0d0","bg":"#242933"},"light":{"accent":"#5e81ac"}}"##,
        )
        .unwrap();
        fs::write(dir.join("broken.json"), "{not json").unwrap();
        let builtins = built_in_themes();
        let loaded = load_custom_themes_from_dir(&dir, &builtins);
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].dark.link, rgb(0x88c0d0));
        assert_eq!(loaded[0].dark.bg, rgb(0x242933));
        assert_eq!(loaded[0].light.link, rgb(0x5e81ac));
    }
}
