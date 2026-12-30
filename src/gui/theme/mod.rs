// Visual tokens, live multi-theme engine, GPUI Hsla helpers, and type ramp.
#![allow(dead_code)]
pub(crate) mod fmt;
pub(crate) mod icons;
pub(crate) mod loader;
pub(crate) mod palettes;

pub(crate) use fmt::*;
pub(crate) use icons::*;
pub(crate) use loader::*;
pub(crate) use palettes::*;

use gpui::{Hsla, Rgba};
use std::cell::Cell;

pub(crate) const DEFAULT_THEME_ID: &str = "storm-slate";
pub(crate) const UI_FONT: &str = "Noto Sans";
pub(crate) const MONO_FONT: &str = "Noto Sans Mono";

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
    pub(crate) bg: Hsla,
    pub(crate) side: Hsla,
    pub(crate) raised: Hsla,
    pub(crate) message: Hsla,
    pub(crate) surface_ctrl: Hsla,
    pub(crate) code_bg: Hsla,
    pub(crate) code_header: Hsla,
    pub(crate) code_border: Hsla,
    pub(crate) err_bg: Hsla,
    pub(crate) err_border: Hsla,
    // Ink
    pub(crate) ink: Hsla,
    pub(crate) soft: Hsla,
    pub(crate) muted: Hsla,
    pub(crate) faint: Hsla,
    // Hairlines & interaction
    pub(crate) hair: Hsla,
    pub(crate) input_border: Hsla,
    pub(crate) hover_side: Hsla,
    pub(crate) press_side: Hsla,
    pub(crate) sel_side: Hsla,
    pub(crate) hover_strong: Hsla,
    pub(crate) hover_bg: Hsla,
    pub(crate) select: Hsla,
    pub(crate) guide_line: Hsla,
    pub(crate) draft_tint: Hsla,
    pub(crate) hover_tint: Hsla,
    pub(crate) chip_subtle: Hsla,
    // Brand & accents
    pub(crate) link: Hsla,
    pub(crate) send_hover: Hsla,
    pub(crate) primary_fg: Hsla,
    pub(crate) link_prose: Hsla,
    pub(crate) badge_accent: Hsla,
    // Semantics
    pub(crate) ok: Hsla,
    pub(crate) warn: Hsla,
    pub(crate) red: Hsla,
    pub(crate) destructive: Hsla,
    pub(crate) destructive_hover: Hsla,
    pub(crate) destructive_fg: Hsla,
    pub(crate) diff_mod: Hsla,
    // Diff & find tints
    pub(crate) diff_add_bg: Hsla,
    pub(crate) diff_add_gutter: Hsla,
    pub(crate) diff_del_bg: Hsla,
    pub(crate) diff_del_gutter: Hsla,
    pub(crate) diff_hunk_bg: Hsla,
    pub(crate) find_bg: Hsla,
    pub(crate) find_active: Hsla,
    pub(crate) find_row_bg: Hsla,
    pub(crate) sel_line_bg: Hsla,
    // Chrome & overlays
    pub(crate) top_sheen: Hsla,
    pub(crate) track: Hsla,
    pub(crate) tick: Hsla,
    pub(crate) scrim: Hsla,
    pub(crate) shadow: Hsla,
    // Syntax tokens
    pub(crate) syn_k: Hsla,
    pub(crate) syn_s: Hsla,
    pub(crate) syn_n: Hsla,
    pub(crate) syn_f: Hsla,
    // Silver Stamp vector mark
    pub(crate) mark_bg: Hsla,
    pub(crate) mark_border: Hsla,
    pub(crate) mark_fg: Hsla,
    pub(crate) mark_accent: Hsla,
    // Mode & radii
    pub(crate) is_light: bool,
    pub(crate) r_chip: f32,
    pub(crate) r_ctrl: f32,
    pub(crate) r_card: f32,
    pub(crate) r_modal: f32,
}

impl Theme {
    pub(crate) fn pill_fill(self, alpha: u8) -> Hsla {
        with_alpha(self.ink, alpha)
    }
}

pub(crate) fn rgb(hex: u32) -> Hsla {
    gpui::rgb(hex).into()
}

pub(crate) fn rgba_u8(r: u8, g: u8, b: u8, a: u8) -> Hsla {
    Rgba {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a: a as f32 / 255.0,
    }
    .into()
}

pub(crate) fn rgba_hex(hex: u32, a: u8) -> Hsla {
    rgba_u8(
        ((hex >> 16) & 0xff) as u8,
        ((hex >> 8) & 0xff) as u8,
        (hex & 0xff) as u8,
        a,
    )
}

pub(crate) fn with_alpha(c: Hsla, alpha: u8) -> Hsla {
    Hsla {
        a: alpha as f32 / 255.0,
        ..c
    }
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
    pub(crate) fn color(self, t: Theme) -> Hsla {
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
    static ACTIVE_UI_SCALE: Cell<f32> = const { Cell::new(1.0) };
}

pub(crate) fn theme() -> Theme {
    ACTIVE_THEME.with(|t| t.get())
}

pub(crate) fn set_active_theme(t: Theme) {
    ACTIVE_THEME.with(|slot| slot.set(t));
}

pub(crate) fn ui_scale() -> f32 {
    ACTIVE_UI_SCALE.with(|s| s.get())
}

pub(crate) fn set_ui_scale(scale: f32) {
    let clamped = if scale.is_finite() {
        scale.clamp(0.85, 1.5)
    } else {
        1.0
    };
    ACTIVE_UI_SCALE.with(|slot| slot.set(clamped));
}

/// Scale a design-pixel scalar by the active UI scale (`0.85..=1.5`).
#[inline]
pub(crate) fn sc(v: f32) -> f32 {
    v * ui_scale()
}

/// Scale a design-pixel length into GPUI `Pixels` honoring the active UI scale.
#[inline]
pub(crate) fn spx(v: f32) -> gpui::Pixels {
    gpui::px(v * ui_scale())
}

// Crisp desktop type ramp matching T3 Code density.
pub(crate) const T_CAPTION: f32 = 11.5;
pub(crate) const T_MONO_CAPTION: f32 = 11.5;
pub(crate) const T_MONOGRAM: f32 = 12.0;
pub(crate) const T_MICRO: f32 = 12.5;
pub(crate) const T_SMALL: f32 = 13.5;
pub(crate) const T_UI: f32 = 14.5;
pub(crate) const T_PROSE: f32 = 15.0;
pub(crate) const T_MONO: f32 = 13.0;
pub(crate) const T_MONO_MICRO: f32 = 12.0;
pub(crate) const T_MONO_INLINE: f32 = 13.5;
pub(crate) const T_TITLE: f32 = 18.0;
