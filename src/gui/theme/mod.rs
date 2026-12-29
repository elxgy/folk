// Visual tokens, live multi-theme engine, type ramp, and re-exports.
pub(crate) mod fonts;
pub(crate) mod icons;
pub(crate) mod loader;
pub(crate) mod palettes;

pub(crate) use fonts::*;
pub(crate) use icons::*;
pub(crate) use loader::*;
pub(crate) use palettes::*;
// Re-export UI paint/state primitives moved to `ui_kit` so `use super::theme::*` keeps working cleanly.
pub(crate) use super::ui_kit::{
    focus_ring, focus_ring_color, modal_shadow, paint_checkbox, paint_context_ring,
    paint_monogram_tile, paint_radio, popup_shadow, reset_text_edit_state,
    set_text_edit_cursor_end, sync_area_size_discard, text_input_frame, toast_shadow,
};

use eframe::egui::Color32;
pub(crate) use eframe::egui::FontId;
use std::cell::Cell;

pub(crate) const DEFAULT_THEME_ID: &str = "storm-slate";

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Appearance {
    Dark,
    Light,
}

impl Appearance {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Appearance::Dark => "dark",
            Appearance::Light => "light",
        }
    }

    pub(crate) fn parse_opt(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "dark" => Some(Appearance::Dark),
            "light" => Some(Appearance::Light),
            _ => None,
        }
    }

    pub(crate) fn toggle(self) -> Self {
        match self {
            Appearance::Dark => Appearance::Light,
            Appearance::Light => Appearance::Dark,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Theme {
    // Surfaces
    pub(crate) bg: Color32,
    pub(crate) side: Color32,
    pub(crate) raised: Color32,
    pub(crate) message: Color32,
    pub(crate) surface_ctrl: Color32,
    pub(crate) code_bg: Color32,
    pub(crate) code_header: Color32,
    pub(crate) code_border: Color32,
    pub(crate) err_bg: Color32,
    pub(crate) err_border: Color32,
    // Ink
    pub(crate) ink: Color32,
    pub(crate) soft: Color32,
    pub(crate) muted: Color32,
    pub(crate) faint: Color32,
    // Hairlines & interaction
    pub(crate) hair: Color32,
    pub(crate) input_border: Color32,
    pub(crate) hover_side: Color32,
    pub(crate) press_side: Color32,
    pub(crate) sel_side: Color32,
    pub(crate) hover_strong: Color32,
    pub(crate) hover_bg: Color32,
    pub(crate) select: Color32,
    pub(crate) guide_line: Color32,
    pub(crate) draft_tint: Color32,
    pub(crate) hover_tint: Color32,
    pub(crate) chip_subtle: Color32,
    // Brand & accents
    pub(crate) link: Color32,
    pub(crate) send_hover: Color32,
    pub(crate) primary_fg: Color32,
    pub(crate) link_prose: Color32,
    pub(crate) badge_accent: Color32,
    // Semantics
    pub(crate) ok: Color32,
    pub(crate) warn: Color32,
    pub(crate) red: Color32,
    pub(crate) destructive: Color32,
    pub(crate) destructive_hover: Color32,
    pub(crate) destructive_fg: Color32,
    pub(crate) diff_mod: Color32,
    // Diff & find tints
    pub(crate) diff_add_bg: Color32,
    pub(crate) diff_add_gutter: Color32,
    pub(crate) diff_del_bg: Color32,
    pub(crate) diff_del_gutter: Color32,
    pub(crate) diff_hunk_bg: Color32,
    pub(crate) find_bg: Color32,
    pub(crate) find_active: Color32,
    pub(crate) find_row_bg: Color32,
    pub(crate) sel_line_bg: Color32,
    // Chrome & overlays
    pub(crate) top_sheen: Color32,
    pub(crate) track: Color32,
    pub(crate) tick: Color32,
    pub(crate) scrim: Color32,
    pub(crate) shadow: Color32,
    // Syntax tokens
    pub(crate) syn_k: Color32,
    pub(crate) syn_s: Color32,
    pub(crate) syn_n: Color32,
    pub(crate) syn_f: Color32,
    // Silver Stamp vector mark
    pub(crate) mark_bg: Color32,
    pub(crate) mark_border: Color32,
    pub(crate) mark_fg: Color32,
    pub(crate) mark_accent: Color32,
    // Mode & radii
    pub(crate) is_light: bool,
    pub(crate) r_chip: u8,
    pub(crate) r_ctrl: u8,
    pub(crate) r_card: u8,
    pub(crate) r_modal: u8,
}

impl Theme {
    pub(crate) fn pill_fill(self, alpha: u8) -> Color32 {
        with_alpha(self.ink, alpha)
    }
}

pub(crate) fn with_alpha(c: Color32, alpha: u8) -> Color32 {
    let [r, g, b, _] = c.to_srgba_unmultiplied();
    Color32::from_rgba_unmultiplied(r, g, b, alpha)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SynTok {
    Plain,
    Comment,
    String,
    Number,
    Keyword,
    Func,
    DiffAdd,
    DiffDel,
    DiffHunk,
}

impl SynTok {
    pub(crate) fn color(self, t: Theme) -> Color32 {
        match self {
            SynTok::Plain => t.soft,
            SynTok::Comment => t.faint,
            SynTok::String => t.syn_s,
            SynTok::Number => t.syn_n,
            SynTok::Keyword => t.syn_k,
            SynTok::Func => t.syn_f,
            SynTok::DiffAdd => t.ok,
            SynTok::DiffDel => t.red,
            SynTok::DiffHunk => t.diff_mod,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ThemeInfo {
    pub(crate) id: String,
    pub(crate) dark_name: String,
    pub(crate) light_name: String,
    pub(crate) subtitle: String,
    pub(crate) is_custom: bool,
    pub(crate) dark: Theme,
    pub(crate) light: Theme,
}

impl ThemeInfo {
    pub(crate) fn display_name(&self, appearance: Appearance) -> &str {
        match appearance {
            Appearance::Dark => &self.dark_name,
            Appearance::Light => &self.light_name,
        }
    }

    pub(crate) fn for_appearance(&self, appearance: Appearance) -> Theme {
        match appearance {
            Appearance::Dark => self.dark,
            Appearance::Light => self.light,
        }
    }
}


thread_local! {
    static ACTIVE_THEME: Cell<Theme> = Cell::new(theme_storm_slate_dark());
}

pub(crate) fn theme() -> Theme {
    ACTIVE_THEME.with(|t| t.get())
}

pub(crate) fn set_active_theme(t: Theme) {
    ACTIVE_THEME.with(|slot| slot.set(t));
}

// --- Type ramp (crisp desktop density inspired by T3 Code) ---
pub(crate) const T_CAPTION: f32 = 12.0;
pub(crate) const T_MONO_CAPTION: f32 = 12.0;
pub(crate) const T_MONOGRAM: f32 = 13.0;
pub(crate) const T_MICRO: f32 = 13.5;
pub(crate) const T_SMALL: f32 = 14.5;
pub(crate) const T_UI: f32 = 15.5;
pub(crate) const T_PROSE: f32 = 16.0;
pub(crate) const T_MONO: f32 = 14.0;
pub(crate) const T_MONO_MICRO: f32 = 13.0;
pub(crate) const T_MONO_INLINE: f32 = 14.5;
pub(crate) const T_TITLE: f32 = 20.0;
