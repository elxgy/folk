// Visual tokens, live multi-theme engine, Silver Stamp mark, unified radii, type ramp, and icon helpers.
use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId};
use folk::json::{self, Value};
use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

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
    #[allow(dead_code)]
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

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb(
        ((hex >> 16) & 0xff) as u8,
        ((hex >> 8) & 0xff) as u8,
        (hex & 0xff) as u8,
    )
}

fn rgba_hex(hex: u32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(
        ((hex >> 16) & 0xff) as u8,
        ((hex >> 8) & 0xff) as u8,
        (hex & 0xff) as u8,
        a,
    )
}

pub(crate) fn theme_storm_slate_dark() -> Theme {
    Theme {
        side: rgb(0x131b24),
        bg: rgb(0x17202b),
        raised: rgb(0x1f2a37),
        message: rgb(0x243140),
        surface_ctrl: rgb(0x1c2633),
        code_bg: rgb(0x141c26),
        code_header: rgb(0x1d2734),
        code_border: rgb(0x2c3a4c),
        err_bg: rgb(0x2b181d),
        err_border: rgba_hex(0xe07878, 120),
        ink: rgb(0xedf2f7),
        soft: rgb(0xd0dae5),
        muted: rgb(0x95a5b8),
        faint: rgb(0x728499),
        hair: rgb(0x283546),
        input_border: rgb(0x344559),
        hover_side: rgb(0x202c3a),
        sel_side: rgb(0x29394c),
        press_side: rgb(0x314358),
        hover_strong: rgb(0x3e526b),
        hover_bg: rgb(0x1d2836),
        select: rgb(0x2b445e),
        guide_line: rgba_hex(0x5a6f87, 130),
        draft_tint: rgb(0x1c2630),
        hover_tint: Color32::from_rgba_unmultiplied(255, 255, 255, 14),
        chip_subtle: Color32::from_rgba_unmultiplied(255, 255, 255, 26),
        link: rgb(0x5cc5db),
        send_hover: rgb(0x72d1e5),
        primary_fg: rgb(0x0c1720),
        link_prose: rgb(0x74d0e4),
        badge_accent: rgb(0xc5d4b8),
        ok: rgb(0x78c2a4),
        warn: rgb(0xe3c578),
        red: rgb(0xe67c7c),
        destructive: rgb(0xb93838),
        destructive_hover: rgb(0xc73f3f),
        destructive_fg: rgb(0xf7fafc),
        diff_mod: rgb(0x76b2d6),
        diff_add_bg: rgb(0x162d2a),
        diff_add_gutter: rgb(0x1c3c37),
        diff_del_bg: rgb(0x2e1a20),
        diff_del_gutter: rgb(0x3d2129),
        diff_hunk_bg: rgb(0x1a2838),
        find_bg: rgba_hex(0xe3c578, 92),
        find_active: rgb(0xe3c578),
        find_row_bg: rgba_hex(0xe3c578, 38),
        sel_line_bg: rgba_hex(0x5cc5db, 40),
        top_sheen: Color32::from_rgba_unmultiplied(255, 255, 255, 14),
        track: rgb(0x263344),
        tick: rgb(0xd0dae5),
        scrim: Color32::from_black_alpha(150),
        shadow: Color32::from_black_alpha(155),
        syn_k: rgb(0xc4aee0),
        syn_s: rgb(0x8dd0b4),
        syn_n: rgb(0xe3c578),
        syn_f: rgb(0x8ec0e6),
        mark_bg: rgb(0xd8e2ec),
        mark_border: rgb(0xf0f4f8),
        mark_fg: rgb(0x0d1520),
        mark_accent: rgb(0x3f7b92),
        is_light: false,
        r_chip: 6,
        r_ctrl: 8,
        r_card: 12,
        r_modal: 16,
    }
}

pub(crate) fn theme_storm_slate_light() -> Theme {
    Theme {
        side: rgb(0xe7edf2),
        bg: rgb(0xf2f5f7),
        raised: rgb(0xffffff),
        message: rgb(0xe5ecf2),
        surface_ctrl: rgb(0xedf2f6),
        code_bg: rgb(0xeaf0f4),
        code_header: rgb(0xe0e8ef),
        code_border: rgb(0xcdd8e2),
        err_bg: rgb(0xfaeaea),
        err_border: rgba_hex(0xbf3636, 110),
        ink: rgb(0x141c26),
        soft: rgb(0x334150),
        muted: rgb(0x5c6c7d),
        faint: rgb(0x637384),
        hair: rgb(0xd3dde6),
        input_border: rgb(0xbcc9d6),
        hover_side: rgb(0xdce5ed),
        sel_side: rgb(0xd2dee9),
        press_side: rgb(0xc6d5e3),
        hover_strong: rgb(0xb6c7d7),
        hover_bg: rgb(0xe8eff4),
        select: rgb(0xc9dfef),
        guide_line: rgba_hex(0x6e8296, 95),
        draft_tint: rgb(0xf7f4ea),
        hover_tint: Color32::from_black_alpha(10),
        chip_subtle: Color32::from_black_alpha(16),
        link: rgb(0x385a73),
        send_hover: rgb(0x2d4b61),
        primary_fg: rgb(0xffffff),
        link_prose: rgb(0x27587d),
        badge_accent: rgb(0x64735a),
        ok: rgb(0x257357),
        warn: rgb(0x825a0c),
        red: rgb(0xbf3636),
        destructive: rgb(0xb82e2e),
        destructive_hover: rgb(0x9f2525),
        destructive_fg: rgb(0xffffff),
        diff_mod: rgb(0x356085),
        diff_add_bg: rgb(0xdff1ea),
        diff_add_gutter: rgb(0xc7e6da),
        diff_del_bg: rgb(0xfae5e7),
        diff_del_gutter: rgb(0xf2cfd3),
        diff_hunk_bg: rgb(0xe3edf6),
        find_bg: rgba_hex(0xc48b20, 82),
        find_active: rgb(0xb87614),
        find_row_bg: rgba_hex(0xc48b20, 32),
        sel_line_bg: rgba_hex(0x385a73, 30),
        top_sheen: Color32::from_rgba_unmultiplied(255, 255, 255, 28),
        track: rgb(0xc3d0dc),
        tick: rgb(0x141c26),
        scrim: Color32::from_black_alpha(64),
        shadow: Color32::from_black_alpha(36),
        syn_k: rgb(0x7a4aa6),
        syn_s: rgb(0x236e50),
        syn_n: rgb(0x82520b),
        syn_f: rgb(0x2a5d8a),
        mark_bg: rgb(0x151d28),
        mark_border: rgb(0x2c3a4c),
        mark_fg: rgb(0xe8ecef),
        mark_accent: rgb(0xc5ccae),
        is_light: true,
        r_chip: 6,
        r_ctrl: 8,
        r_card: 12,
        r_modal: 16,
    }
}

pub(crate) fn theme_elbe_nocturne_dark() -> Theme {
    let mut t = theme_storm_slate_dark();
    t.side = rgb(0x0a1011);
    t.bg = rgb(0x0e1516);
    t.raised = rgb(0x141d1f);
    t.message = rgb(0x182326);
    t.surface_ctrl = rgb(0x121a1c);
    t.code_bg = rgb(0x11191a);
    t.code_header = rgb(0x172224);
    t.code_border = rgb(0x243336);
    t.hair = rgb(0x1e2b2d);
    t.input_border = rgb(0x2b3b3d);
    t.hover_side = rgb(0x152022);
    t.sel_side = rgb(0x1d2b2d);
    t.press_side = rgb(0x243638);
    t.hover_strong = rgb(0x304548);
    t.hover_bg = rgb(0x131c1e);
    t.select = rgb(0x293b37);
    t.guide_line = rgba_hex(0x526966, 110);
    t.draft_tint = rgb(0x1d231c);
    t.ink = rgb(0xecebe3);
    t.soft = rgb(0xc8cdc4);
    t.muted = rgb(0x8b9485);
    t.faint = rgb(0x636c63);
    t.link = rgb(0xdad6a7);
    t.send_hover = rgb(0xe6e2b9);
    t.primary_fg = rgb(0x0e1516);
    t.link_prose = rgb(0xdad6a7);
    t.badge_accent = rgb(0x91977f);
    t.diff_mod = rgb(0x88b0a6);
    t.diff_hunk_bg = rgb(0x142224);
    t.find_bg = rgba_hex(0xdad6a7, 82);
    t.find_active = rgb(0xdad6a7);
    t.find_row_bg = rgba_hex(0xdad6a7, 32);
    t.sel_line_bg = rgba_hex(0xdad6a7, 28);
    t.track = rgb(0x2b3b3d);
    t.tick = rgb(0xc8cdc4);
    t.syn_k = rgb(0xc9b5d4);
    t.syn_s = rgb(0x92bfa4);
    t.syn_n = rgb(0xdad6a7);
    t.syn_f = rgb(0x8cb8b2);
    t.mark_bg = rgb(0xdce0d2);
    t.mark_border = rgb(0xeef1e8);
    t.mark_fg = rgb(0x0e1516);
    t.mark_accent = rgb(0x394545);
    t
}

pub(crate) fn theme_elbe_nocturne_light() -> Theme {
    let mut t = theme_storm_slate_light();
    t.side = rgb(0xe7eae2);
    t.bg = rgb(0xf2f3ec);
    t.raised = rgb(0xfafbf7);
    t.message = rgb(0xe6eae1);
    t.surface_ctrl = rgb(0xecf0e8);
    t.code_bg = rgb(0xe8ece4);
    t.code_header = rgb(0xdee3d9);
    t.code_border = rgb(0xcbd2c5);
    t.hair = rgb(0xd2d7cc);
    t.input_border = rgb(0xbec6b7);
    t.hover_side = rgb(0xdce1d6);
    t.sel_side = rgb(0xd1d8cb);
    t.press_side = rgb(0xc4cdbf);
    t.hover_strong = rgb(0xb3bea9);
    t.hover_bg = rgb(0xe8ece4);
    t.select = rgb(0xcddad3);
    t.guide_line = rgba_hex(0x6c7a72, 95);
    t.draft_tint = rgb(0xf5f4e6);
    t.ink = rgb(0x172122);
    t.soft = rgb(0x364546);
    t.muted = rgb(0x5f6c66);
    t.faint = rgb(0x65726c);
    t.link = rgb(0x365752);
    t.send_hover = rgb(0x2a4642);
    t.primary_fg = rgb(0xffffff);
    t.link_prose = rgb(0x2c524d);
    t.badge_accent = rgb(0x635d2e);
    t.diff_hunk_bg = rgb(0xe2ebe8);
    t.sel_line_bg = rgba_hex(0x365752, 28);
    t.track = rgb(0xbec6b7);
    t.tick = rgb(0x172122);
    t.mark_bg = rgb(0x141f20);
    t.mark_border = rgb(0x2d3f40);
    t.mark_fg = rgb(0xecebe3);
    t.mark_accent = rgb(0xdad6a7);
    t
}

pub(crate) fn theme_dresden_lantern_dark() -> Theme {
    let mut t = theme_storm_slate_dark();
    t.side = rgb(0x0b0a09);
    t.bg = rgb(0x100f0e);
    t.raised = rgb(0x171513);
    t.message = rgb(0x1e1b18);
    t.surface_ctrl = rgb(0x141210);
    t.code_bg = rgb(0x131110);
    t.code_header = rgb(0x1c1916);
    t.code_border = rgb(0x2d2823);
    t.err_bg = rgb(0x261614);
    t.hair = rgb(0x27231f);
    t.input_border = rgb(0x36302b);
    t.hover_side = rgb(0x191714);
    t.sel_side = rgb(0x23201c);
    t.press_side = rgb(0x2c2823);
    t.hover_strong = rgb(0x3a342e);
    t.hover_bg = rgb(0x151311);
    t.select = rgb(0x3b2c1e);
    t.guide_line = rgba_hex(0x75685a, 110);
    t.draft_tint = rgb(0x211d16);
    t.ink = rgb(0xf1ece2);
    t.soft = rgb(0xd0c8bc);
    t.muted = rgb(0x968c7f);
    t.faint = rgb(0x6e655b);
    t.link = rgb(0xbd732e);
    t.send_hover = rgb(0xd18238);
    t.primary_fg = rgb(0x14110f);
    t.link_prose = rgb(0xe09b52);
    t.badge_accent = rgb(0xdad6a7);
    t.warn = rgb(0xe0b462);
    t.diff_mod = rgb(0xc99c6d);
    t.diff_add_bg = rgb(0x18251c);
    t.diff_add_gutter = rgb(0x1e3024);
    t.diff_del_bg = rgb(0x2a1816);
    t.diff_del_gutter = rgb(0x381f1c);
    t.diff_hunk_bg = rgb(0x221d18);
    t.find_bg = rgba_hex(0xd18238, 88);
    t.find_active = rgb(0xe09b52);
    t.find_row_bg = rgba_hex(0xd18238, 34);
    t.sel_line_bg = rgba_hex(0xbd732e, 38);
    t.track = rgb(0x36302b);
    t.tick = rgb(0xd0c8bc);
    t.syn_k = rgb(0xd99e8f);
    t.syn_s = rgb(0x9ec092);
    t.syn_n = rgb(0xe0b462);
    t.syn_f = rgb(0xccb894);
    t.mark_bg = rgb(0xdfd9cc);
    t.mark_border = rgb(0xf0ece2);
    t.mark_fg = rgb(0x14110f);
    t.mark_accent = rgb(0x9c591d);
    t
}

pub(crate) fn theme_dresden_lantern_light() -> Theme {
    let mut t = theme_storm_slate_light();
    t.side = rgb(0xebe5da);
    t.bg = rgb(0xf5f0e6);
    t.raised = rgb(0xfcf9f2);
    t.message = rgb(0xebe4d7);
    t.surface_ctrl = rgb(0xf0eadd);
    t.code_bg = rgb(0xeee8dc);
    t.code_header = rgb(0xe5ddd0);
    t.code_border = rgb(0xd3c8b7);
    t.hair = rgb(0xdbd2c4);
    t.input_border = rgb(0xc7bba9);
    t.hover_side = rgb(0xe1d9cb);
    t.sel_side = rgb(0xd6ccbc);
    t.press_side = rgb(0xcac0ae);
    t.hover_strong = rgb(0xb9ae9c);
    t.hover_bg = rgb(0xede7db);
    t.select = rgb(0xe8d5bf);
    t.guide_line = rgba_hex(0x887b6b, 95);
    t.draft_tint = rgb(0xfaf3e3);
    t.ink = rgb(0x1d1915);
    t.soft = rgb(0x413930);
    t.muted = rgb(0x6e6459);
    t.faint = rgb(0x73685c);
    t.link = rgb(0x8c4d15);
    t.send_hover = rgb(0x753f0f);
    t.primary_fg = rgb(0xffffff);
    t.link_prose = rgb(0x7f4412);
    t.badge_accent = rgb(0x6c5b3e);
    t.red = rgb(0xb02d2d);
    t.diff_mod = rgb(0x7c5a2c);
    t.diff_hunk_bg = rgb(0xefe6d8);
    t.sel_line_bg = rgba_hex(0x8c4d15, 28);
    t.track = rgb(0xc7bba9);
    t.tick = rgb(0x1d1915);
    t.mark_bg = rgb(0x1c1814);
    t.mark_border = rgb(0x362f28);
    t.mark_fg = rgb(0xf1ece2);
    t.mark_accent = rgb(0xd18238);
    t
}

pub(crate) fn theme_obsidian_dark() -> Theme {
    Theme {
        side: rgb(0x060607),
        bg: rgb(0x0a0a0b),
        raised: rgb(0x111113),
        message: rgb(0x161619),
        surface_ctrl: rgb(0x141417),
        code_bg: rgb(0x111113),
        code_header: rgb(0x23232a),
        code_border: rgb(0x232327),
        err_bg: rgb(0x1f1113),
        err_border: rgba_hex(0xf87171, 110),
        ink: rgb(0xf5f5f5),
        soft: rgb(0xc8c8ce),
        muted: rgb(0x8a8a92),
        faint: rgb(0x63636b),
        hair: rgb(0x1f1f23),
        input_border: rgb(0x2a2a30),
        hover_side: rgb(0x151518),
        press_side: rgb(0x242429),
        sel_side: rgb(0x1d1d21),
        hover_strong: rgb(0x2d2d33),
        hover_bg: rgb(0x131316),
        select: rgb(0x24334f),
        guide_line: rgba_hex(0x3d3d45, 110),
        draft_tint: rgb(0x1c1b17),
        hover_tint: Color32::from_rgba_unmultiplied(255, 255, 255, 8),
        chip_subtle: Color32::from_rgba_unmultiplied(255, 255, 255, 20),
        link: rgb(0x346bf1),
        send_hover: rgb(0x2b5cd6),
        primary_fg: rgb(0xffffff),
        link_prose: rgb(0x60a5fa),
        badge_accent: rgb(0x8a97b8),
        ok: rgb(0x4ade80),
        warn: rgb(0xfbbf24),
        red: rgb(0xf87171),
        destructive: rgb(0xb93838),
        destructive_hover: rgb(0xc94040),
        destructive_fg: rgb(0xffffff),
        diff_mod: rgb(0x7aa2d4),
        diff_add_bg: rgb(0x102017),
        diff_add_gutter: rgb(0x14281d),
        diff_del_bg: rgb(0x231315),
        diff_del_gutter: rgb(0x2d1619),
        diff_hunk_bg: rgb(0x121722),
        find_bg: rgba_hex(0x8c6c1f, 92),
        find_active: rgb(0xeea52b),
        find_row_bg: rgba_hex(0xeea52b, 34),
        sel_line_bg: rgba_hex(0x346bf1, 32),
        top_sheen: Color32::from_rgba_unmultiplied(255, 255, 255, 10),
        track: rgb(0x2a2a30),
        tick: rgb(0xc8c8ce),
        scrim: Color32::from_black_alpha(150),
        shadow: Color32::from_black_alpha(145),
        syn_k: rgb(0xe5a0cb),
        syn_s: rgb(0x8bc7a3),
        syn_n: rgb(0xd7b87a),
        syn_f: rgb(0xbaa7ed),
        mark_bg: rgb(0xe2e4e8),
        mark_border: rgb(0xf5f5f7),
        mark_fg: rgb(0x0a0a0b),
        mark_accent: rgb(0x346bf1),
        is_light: false,
        r_chip: 6,
        r_ctrl: 8,
        r_card: 12,
        r_modal: 16,
    }
}

pub(crate) fn theme_obsidian_light() -> Theme {
    let mut t = theme_storm_slate_light();
    t.side = rgb(0xf2f2f4);
    t.bg = rgb(0xfafafa);
    t.raised = rgb(0xffffff);
    t.message = rgb(0xefefef);
    t.surface_ctrl = rgb(0xf3f3f5);
    t.code_bg = rgb(0xf4f4f6);
    t.code_header = rgb(0xe9e9ed);
    t.code_border = rgb(0xdadadf);
    t.hair = rgb(0xe0e0e4);
    t.input_border = rgb(0xcccdd4);
    t.hover_side = rgb(0xe6e6ea);
    t.sel_side = rgb(0xdddddf);
    t.press_side = rgb(0xd0d0d6);
    t.hover_strong = rgb(0xc2c2ca);
    t.hover_bg = rgb(0xf0f0f3);
    t.select = rgb(0xd3e0fb);
    t.guide_line = rgba_hex(0x7a7a84, 90);
    t.draft_tint = rgb(0xf8f6ee);
    t.ink = rgb(0x111114);
    t.soft = rgb(0x3b3b42);
    t.muted = rgb(0x686872);
    t.faint = rgb(0x6c6c76);
    t.link = rgb(0x1b4ed8);
    t.send_hover = rgb(0x1640b5);
    t.primary_fg = rgb(0xffffff);
    t.link_prose = rgb(0x1b4ed8);
    t.badge_accent = rgb(0x52607a);
    t.diff_hunk_bg = rgb(0xe8eefc);
    t.sel_line_bg = rgba_hex(0x1b4ed8, 28);
    t.track = rgb(0xcccdd4);
    t.tick = rgb(0x111114);
    t.mark_bg = rgb(0x111114);
    t.mark_border = rgb(0x2d2d34);
    t.mark_fg = rgb(0xf5f5f5);
    t.mark_accent = rgb(0x346bf1);
    t.r_chip = 6;
    t.r_ctrl = 8;
    t.r_card = 12;
    t.r_modal = 16;
    t
}

pub(crate) fn built_in_themes() -> Vec<ThemeInfo> {
    vec![
        ThemeInfo {
            id: "storm-slate".to_string(),
            dark_name: "Storm Slate".to_string(),
            light_name: "Cloudbreak".to_string(),
            subtitle: "Moonlit slate · Default".to_string(),
            is_custom: false,
            dark: theme_storm_slate_dark(),
            light: theme_storm_slate_light(),
        },
        ThemeInfo {
            id: "elbe-nocturne".to_string(),
            dark_name: "Elbe Nocturne".to_string(),
            light_name: "Morning Mist".to_string(),
            subtitle: "Moonlit pine & pale gold".to_string(),
            is_custom: false,
            dark: theme_elbe_nocturne_dark(),
            light: theme_elbe_nocturne_light(),
        },
        ThemeInfo {
            id: "dresden-lantern".to_string(),
            dark_name: "Dresden Lantern".to_string(),
            light_name: "Vellum Folio".to_string(),
            subtitle: "Smoked iron & bridge fire".to_string(),
            is_custom: false,
            dark: theme_dresden_lantern_dark(),
            light: theme_dresden_lantern_light(),
        },
        ThemeInfo {
            id: "obsidian".to_string(),
            dark_name: "Obsidian".to_string(),
            light_name: "Paper".to_string(),
            subtitle: "T3 neutral monochrome".to_string(),
            is_custom: false,
            dark: theme_obsidian_dark(),
            light: theme_obsidian_light(),
        },
    ]
}

pub(crate) fn parse_hex_color(s: &str) -> Option<Color32> {
    let hex = s.trim().strip_prefix('#').unwrap_or(s.trim());
    if hex.len() == 6 {
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        Some(Color32::from_rgb(r, g, b))
    } else if hex.len() == 8 {
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
        Some(Color32::from_rgba_unmultiplied(r, g, b, a))
    } else {
        None
    }
}

fn apply_color_overrides(t: &mut Theme, obj: &Value) {
    let Value::Obj(fields) = obj else {
        return;
    };
    let mut explicit_send_hover = false;
    let mut set_link: Option<Color32> = None;
    for (k, v) in fields {
        if let Value::Num(n) = v {
            let rv = n.round().clamp(0.0, 24.0) as u8;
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
    super::persistence::folk_dir().join("themes")
}

pub(crate) fn all_themes() -> Vec<ThemeInfo> {
    let mut list = built_in_themes();
    let builtins_ref = list.clone();
    let primary_dir = themes_dir();
    #[cfg_attr(test, allow(unused_mut))]
    let mut custom = load_custom_themes_from_dir(&primary_dir, &builtins_ref);
    #[cfg(not(test))]
    if let Some(legacy) = folk::agent::legacy_minag_dir() {
        for c in load_custom_themes_from_dir(&legacy.join("themes"), &builtins_ref) {
            if !custom.iter().any(|x| x.id == c.id) {
                custom.push(c);
            }
        }
    }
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

thread_local! {
    static ACTIVE_THEME: Cell<Theme> = Cell::new(theme_storm_slate_dark());
}

pub(crate) fn theme() -> Theme {
    ACTIVE_THEME.with(|c| c.get())
}

pub(crate) fn set_active_theme(t: Theme) {
    ACTIVE_THEME.with(|c| c.set(t));
}

/// Vector renderer for the locked Option E `Silver Stamp` mark.
/// Decomposes the chamfered `F` into 3 strictly convex shapes so egui triangulates cleanly.
pub(crate) fn paint_folk_mark(painter: &egui::Painter, rect: egui::Rect, t: Theme) {
    let w = rect.width();
    let h = rect.height();
    let sx = |x: f32| rect.min.x + x * w / 64.0;
    let sy = |y: f32| rect.min.y + y * h / 64.0;
    let r = ((w.min(h) * 15.0 / 64.0).round() as u8).max(3);
    let tile = egui::Rect::from_min_max(
        egui::pos2(sx(2.0), sy(2.0)),
        egui::pos2(sx(62.0), sy(62.0)),
    );
    painter.rect_filled(tile, CornerRadius::same(r), t.mark_bg);
    painter.rect_stroke(
        tile,
        CornerRadius::same(r),
        egui::Stroke::new((w / 64.0).clamp(0.75, 1.25), t.mark_border),
        egui::StrokeKind::Inside,
    );
    // 1. Vertical stem
    painter.rect_filled(
        egui::Rect::from_min_max(egui::pos2(sx(18.0), sy(14.0)), egui::pos2(sx(28.0), sy(50.0))),
        CornerRadius::ZERO,
        t.mark_fg,
    );
    // 2. Top chamfered bar (1u overlap into stem prevents AA seam at small sizes)
    painter.add(egui::Shape::convex_polygon(
        vec![
            egui::pos2(sx(27.0), sy(14.0)),
            egui::pos2(sx(47.0), sy(14.0)),
            egui::pos2(sx(42.5), sy(23.0)),
            egui::pos2(sx(27.0), sy(23.0)),
        ],
        t.mark_fg,
        egui::Stroke::NONE,
    ));
    // 3. Middle chamfered bar
    painter.add(egui::Shape::convex_polygon(
        vec![
            egui::pos2(sx(27.0), sy(29.5)),
            egui::pos2(sx(41.5), sy(29.5)),
            egui::pos2(sx(37.5), sy(38.0)),
            egui::pos2(sx(27.0), sy(38.0)),
        ],
        t.mark_fg,
        egui::Stroke::NONE,
    ));
    // Architectural accent block
    painter.rect_filled(
        egui::Rect::from_min_max(egui::pos2(sx(38.0), sy(42.0)), egui::pos2(sx(47.0), sy(50.0))),
        CornerRadius::ZERO,
        t.mark_accent,
    );
}

// --- Type ramp ---
pub(crate) const T_CAPTION: f32 = 13.0;
pub(crate) const T_MONO_CAPTION: f32 = 13.0;
pub(crate) const T_MONOGRAM: f32 = 14.0;
pub(crate) const T_MICRO: f32 = 15.0;
pub(crate) const T_SMALL: f32 = 16.0;
pub(crate) const T_UI: f32 = 18.0;
pub(crate) const T_PROSE: f32 = 20.0;
pub(crate) const T_MONO: f32 = 16.0;
pub(crate) const T_MONO_MICRO: f32 = 15.0;
pub(crate) const T_MONO_INLINE: f32 = 17.0;
pub(crate) const T_TITLE: f32 = 22.0;

const SANS: &str = "/usr/share/fonts/noto/NotoSans-Regular.ttf";
const MONO: &str = "/usr/share/fonts/noto/NotoSansMono-Regular.ttf";

#[derive(Copy, Clone)]
pub(crate) enum Ico {
    ChevLeft,
    ChevRight,
    ChevDown,
    ChevUp,
    Plus,
    X,
    Refresh,
    ArrowUp,
    Square,
    Search,
    Panel,
    Sidebar,
    Gear,
    Sliders,
    Folder,
    FolderOpen,
    Copy,
    Check,
    SquarePen,
    FolderPlus,
    Trash,
    Info,
    Server,
    Keyboard,
    FileText,
    Circle,
    CircleDot,
    Pencil,
    Wrap,
    GitBranch,
    Shield,
    ArrowUpRight,
    Bookmark,
    Reply,
    GitFork,
    Terminal,
}

pub(crate) fn paint_monogram_tile(
    painter: &egui::Painter,
    rect: egui::Rect,
    name: &str,
    font_size: f32,
    radius: u8,
) {
    painter.rect(
        rect,
        CornerRadius::same(radius),
        theme().press_side,
        egui::Stroke::new(1.0, theme().hair),
        egui::StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        monogram(name),
        fm(font_size),
        theme().soft,
    );
}

pub(crate) fn measure_text_w(ui: &egui::Ui, text: &str, font: FontId) -> f32 {
    ui.fonts_mut(|fv| {
        fv.layout(text.to_string(), font, theme().ink, f32::INFINITY)
            .size()
            .x
    })
}

pub(crate) fn paint_checkbox(
    painter: &egui::Painter,
    center: egui::Pos2,
    checked: bool,
    hovered: bool,
) {
    let t = theme();
    let r = egui::Rect::from_center_size(center, egui::Vec2::splat(16.0));
    let cr = CornerRadius::same(4);
    if checked {
        painter.rect_filled(r, cr, t.link);
        stroke_icon(painter, r.center(), 12.0, Ico::Check, t.primary_fg);
    } else {
        painter.rect(
            r,
            cr,
            if hovered { t.hover_side } else { t.bg },
            egui::Stroke::new(1.2, if hovered { t.hover_strong } else { t.input_border }),
            egui::StrokeKind::Inside,
        );
    }
}

pub(crate) fn paint_segmented_track(painter: &egui::Painter, rect: egui::Rect) {
    let t = theme();
    let fill = if t.is_light {
        t.hover_side
    } else {
        t.pill_fill(16)
    };
    painter.rect_filled(rect, CornerRadius::same(t.r_ctrl), fill);
}

pub(crate) fn paint_segmented_pill(
    painter: &egui::Painter,
    rect: egui::Rect,
    selected: bool,
    hovered: bool,
) {
    let t = theme();
    let cr = CornerRadius::same(t.r_chip);
    if selected {
        if t.is_light {
            painter.rect(
                rect,
                cr,
                t.raised,
                egui::Stroke::new(1.0, t.hair),
                egui::StrokeKind::Inside,
            );
        } else {
            painter.rect_filled(rect, cr, t.sel_side);
        }
    } else if hovered {
        painter.rect_filled(rect, cr, t.hover_tint);
    }
}

pub(crate) fn stroke_icon(
    painter: &egui::Painter,
    center: egui::Pos2,
    size: f32,
    kind: Ico,
    color: Color32,
) {
    let stroke = egui::epaint::Stroke::new((size * 0.083).clamp(1.25, 1.75), color);
    let k = size / 24.0;
    let rad = |v: f32| -> CornerRadius { CornerRadius::same(((v * k).round() as u8).max(1)) };
    let pt = |x: f32, y: f32| egui::pos2(center.x + (x - 12.0) * k, center.y + (y - 12.0) * k);
    let seg = |a: (f32, f32), b: (f32, f32)| {
        painter.add(egui::Shape::line_segment([pt(a.0, a.1), pt(b.0, b.1)], stroke));
    };
    match kind {
        Ico::ChevLeft => {
            seg((14.5, 6.5), (9.0, 12.0));
            seg((9.0, 12.0), (14.5, 17.5));
        }
        Ico::ChevRight => {
            seg((9.5, 6.5), (15.0, 12.0));
            seg((15.0, 12.0), (9.5, 17.5));
        }
        Ico::ChevDown => {
            seg((6.5, 9.5), (12.0, 15.0));
            seg((12.0, 15.0), (17.5, 9.5));
        }
        Ico::ChevUp => {
            seg((6.5, 14.5), (12.0, 9.0));
            seg((12.0, 9.0), (17.5, 14.5));
        }
        Ico::Plus => {
            seg((12.0, 5.5), (12.0, 18.5));
            seg((5.5, 12.0), (18.5, 12.0));
        }
        Ico::X => {
            seg((6.5, 6.5), (17.5, 17.5));
            seg((17.5, 6.5), (6.5, 17.5));
        }
        Ico::ArrowUp => {
            seg((12.0, 19.0), (12.0, 5.5));
            seg((12.0, 5.5), (6.5, 11.0));
            seg((12.0, 5.5), (17.5, 11.0));
        }
        Ico::Search => {
            painter.circle_stroke(pt(11.0, 11.0), 7.0 * k, stroke);
            seg((15.95, 15.95), (20.8, 20.8));
        }
        Ico::Panel => {
            let body = egui::Rect::from_min_max(pt(3.5, 4.5), pt(20.5, 19.5));
            painter.rect_stroke(body, rad(2.5), stroke, egui::StrokeKind::Middle);
            seg((15.0, 4.5), (15.0, 19.5));
        }
        Ico::Sidebar => {
            let body = egui::Rect::from_min_max(pt(3.5, 4.5), pt(20.5, 19.5));
            painter.rect_stroke(body, rad(2.5), stroke, egui::StrokeKind::Middle);
            seg((9.0, 4.5), (9.0, 19.5));
        }
        Ico::Folder => {
            let pts = vec![
                pt(3.5, 19.0),
                pt(3.5, 6.5),
                pt(9.0, 6.5),
                pt(11.0, 8.8),
                pt(20.5, 8.8),
                pt(20.5, 19.0),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
        }
        Ico::FolderOpen => {
            let back = vec![
                pt(3.0, 19.0),
                pt(3.0, 6.5),
                pt(9.0, 6.5),
                pt(11.0, 8.5),
                pt(21.0, 8.5),
                pt(21.0, 12.0),
            ];
            painter.add(egui::Shape::line(back, stroke));
            let front = vec![
                pt(3.0, 19.0),
                pt(5.5, 12.0),
                pt(21.0, 12.0),
                pt(18.5, 19.0),
            ];
            painter.add(egui::Shape::closed_line(front, stroke));
        }
        Ico::Copy => {
            let front = egui::Rect::from_min_max(pt(9.0, 9.0), pt(20.0, 20.0));
            painter.rect_stroke(front, rad(2.0), stroke, egui::StrokeKind::Middle);
            let back = vec![pt(15.0, 4.5), pt(6.0, 4.5), pt(4.5, 6.0), pt(4.5, 15.0)];
            painter.add(egui::Shape::line(back, stroke));
        }
        Ico::Check => {
            seg((5.0, 12.5), (10.0, 17.5));
            seg((10.0, 17.5), (19.0, 7.5));
        }
        Ico::Gear => {
            painter.circle_stroke(pt(12.0, 12.0), 5.2 * k, stroke);
            painter.circle_stroke(pt(12.0, 12.0), 2.4 * k, stroke);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                let (sx, sy) = (12.0 + 5.2 * a.cos(), 12.0 + 5.2 * a.sin());
                let (ex, ey) = (12.0 + 7.6 * a.cos(), 12.0 + 7.6 * a.sin());
                seg((sx, sy), (ex, ey));
            }
        }
        Ico::Sliders => {
            seg((4.0, 7.0), (13.0, 7.0));
            seg((17.0, 7.0), (20.0, 7.0));
            painter.circle_stroke(pt(15.0, 7.0), 2.0 * k, stroke);
            seg((4.0, 12.0), (7.0, 12.0));
            seg((11.0, 12.0), (20.0, 12.0));
            painter.circle_stroke(pt(9.0, 12.0), 2.0 * k, stroke);
            seg((4.0, 17.0), (14.0, 17.0));
            seg((18.0, 17.0), (20.0, 17.0));
            painter.circle_stroke(pt(16.0, 17.0), 2.0 * k, stroke);
        }
        Ico::SquarePen => {
            seg((12.0, 4.5), (5.0, 4.5));
            seg((5.0, 4.5), (5.0, 19.0));
            seg((5.0, 19.0), (19.0, 19.0));
            seg((19.0, 19.0), (19.0, 12.0));
            let pen = vec![
                pt(16.8, 4.2),
                pt(19.8, 7.2),
                pt(11.0, 16.0),
                pt(7.5, 16.5),
                pt(8.0, 13.0),
            ];
            painter.add(egui::Shape::closed_line(pen, stroke));
        }
        Ico::FolderPlus => {
            let pts = vec![
                pt(3.0, 19.0),
                pt(3.0, 6.5),
                pt(9.0, 6.5),
                pt(11.0, 8.5),
                pt(21.0, 8.5),
                pt(21.0, 19.0),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
            seg((12.0, 11.5), (12.0, 17.5));
            seg((9.0, 14.5), (15.0, 14.5));
        }
        Ico::Trash => {
            seg((4.0, 7.0), (20.0, 7.0));
            seg((9.5, 7.0), (9.5, 4.5));
            seg((9.5, 4.5), (14.5, 4.5));
            seg((14.5, 4.5), (14.5, 7.0));
            seg((6.0, 7.0), (7.0, 20.0));
            seg((7.0, 20.0), (17.0, 20.0));
            seg((17.0, 20.0), (18.0, 7.0));
            seg((10.0, 11.0), (10.0, 16.5));
            seg((14.0, 11.0), (14.0, 16.5));
        }
        Ico::Circle => {
            painter.circle_stroke(pt(12.0, 12.0), 7.6 * k, stroke);
        }
        Ico::CircleDot => {
            painter.circle_stroke(pt(12.0, 12.0), 7.6 * k, stroke);
            painter.circle_filled(pt(12.0, 12.0), 2.7 * k, color);
        }
        Ico::Info => {
            painter.circle_stroke(pt(12.0, 12.0), 8.5 * k, stroke);
            seg((12.0, 11.0), (12.0, 16.5));
            painter.circle_filled(pt(12.0, 8.0), (1.25 * k).max(1.0), color);
        }
        Ico::Server => {
            let top = egui::Rect::from_min_max(pt(4.0, 4.5), pt(20.0, 10.0));
            let bot = egui::Rect::from_min_max(pt(4.0, 14.0), pt(20.0, 19.5));
            painter.rect_stroke(top, rad(2.4), stroke, egui::StrokeKind::Middle);
            painter.rect_stroke(bot, rad(2.4), stroke, egui::StrokeKind::Middle);
            painter.circle_filled(pt(7.5, 7.25), (1.15 * k).max(1.0), color);
            painter.circle_filled(pt(7.5, 16.75), (1.15 * k).max(1.0), color);
            seg((11.5, 7.25), (16.5, 7.25));
            seg((11.5, 16.75), (16.5, 16.75));
        }
        Ico::Keyboard => {
            let body = egui::Rect::from_min_max(pt(2.5, 6.0), pt(21.5, 18.0));
            painter.rect_stroke(body, rad(2.4), stroke, egui::StrokeKind::Middle);
            for x in [6.5f32, 10.0, 13.5, 17.0] {
                painter.circle_filled(pt(x, 10.0), (1.05 * k).max(1.0), color);
            }
            seg((8.0, 14.5), (16.0, 14.5));
        }
        Ico::FileText => {
            let pts = vec![
                pt(6.0, 3.5),
                pt(14.0, 3.5),
                pt(18.5, 8.0),
                pt(18.5, 20.5),
                pt(6.0, 20.5),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
            seg((14.0, 3.5), (14.0, 8.0));
            seg((14.0, 8.0), (18.5, 8.0));
            seg((9.0, 12.5), (15.5, 12.5));
            seg((9.0, 16.0), (15.5, 16.0));
        }
        Ico::Square => {
            painter.rect_stroke(
                egui::Rect::from_center_size(center, egui::Vec2::splat(size * 0.58)),
                rad(3.0),
                stroke,
                egui::StrokeKind::Middle,
            );
        }
        Ico::Pencil => {
            let body = vec![
                pt(16.5, 3.5),
                pt(20.5, 7.5),
                pt(8.5, 19.5),
                pt(4.0, 20.0),
                pt(4.5, 15.5),
            ];
            painter.add(egui::Shape::closed_line(body, stroke));
            seg((14.5, 5.5), (18.5, 9.5));
        }
        Ico::Wrap => {
            seg((4.0, 7.0), (20.0, 7.0));
            seg((4.0, 12.0), (17.0, 12.0));
            seg((17.0, 12.0), (17.0, 16.5));
            seg((17.0, 16.5), (11.5, 16.5));
            seg((13.8, 14.2), (11.5, 16.5));
            seg((13.8, 18.8), (11.5, 16.5));
            seg((4.0, 16.5), (8.0, 16.5));
        }
        Ico::GitBranch => {
            painter.circle_stroke(pt(6.5, 6.0), 2.2 * k, stroke);
            painter.circle_stroke(pt(6.5, 18.0), 2.2 * k, stroke);
            painter.circle_stroke(pt(17.5, 8.0), 2.2 * k, stroke);
            seg((6.5, 8.2), (6.5, 15.8));
            seg((17.5, 10.2), (17.5, 12.0));
            seg((17.5, 12.0), (14.5, 14.8));
            seg((14.5, 14.8), (8.7, 16.6));
        }
        Ico::Shield => {
            let pts = vec![
                pt(12.0, 3.5),
                pt(19.0, 6.2),
                pt(19.0, 11.8),
                pt(16.8, 16.5),
                pt(12.0, 20.5),
                pt(7.2, 16.5),
                pt(5.0, 11.8),
                pt(5.0, 6.2),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
        }
        Ico::ArrowUpRight => {
            seg((7.0, 17.0), (17.0, 7.0));
            seg((9.5, 7.0), (17.0, 7.0));
            seg((17.0, 7.0), (17.0, 14.5));
        }
        Ico::Bookmark => {
            let pts = vec![
                pt(6.5, 4.5),
                pt(17.5, 4.5),
                pt(17.5, 19.5),
                pt(12.0, 15.5),
                pt(6.5, 19.5),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
        }
        Ico::Reply => {
            seg((9.5, 14.0), (5.0, 9.5));
            seg((5.0, 9.5), (9.5, 5.0));
            let curve = vec![
                pt(5.0, 9.5),
                pt(14.0, 9.5),
                pt(17.2, 10.7),
                pt(18.5, 13.5),
                pt(18.5, 18.5),
            ];
            painter.add(egui::Shape::line(curve, stroke));
        }
        Ico::GitFork => {
            painter.circle_stroke(pt(6.0, 6.0), 2.2 * k, stroke);
            painter.circle_stroke(pt(18.0, 6.0), 2.2 * k, stroke);
            painter.circle_stroke(pt(12.0, 18.0), 2.2 * k, stroke);
            seg((6.0, 8.2), (6.0, 11.2));
            seg((6.0, 11.2), (18.0, 11.2));
            seg((18.0, 11.2), (18.0, 8.2));
            seg((12.0, 11.2), (12.0, 15.8));
        }
        Ico::Terminal => {
            let body = egui::Rect::from_min_max(pt(3.5, 5.0), pt(20.5, 19.0));
            painter.rect_stroke(body, rad(2.5), stroke, egui::StrokeKind::Middle);
            seg((7.5, 9.5), (11.0, 12.0));
            seg((11.0, 12.0), (7.5, 14.5));
            seg((12.5, 14.5), (16.5, 14.5));
        }
        Ico::Refresh => {
            let arc = |a0: f32, a1: f32| {
                let mut pts: Vec<egui::Pos2> = Vec::new();
                for i in 0..=24 {
                    let a = a0 + (a1 - a0) * (i as f32 / 24.0);
                    pts.push(pt(12.0 + 6.8 * a.cos(), 12.0 + 6.8 * a.sin()));
                }
                painter.add(egui::Shape::line(pts, stroke));
                let e = a1;
                let cx = 12.0 + 6.8 * e.cos();
                let cy = 12.0 + 6.8 * e.sin();
                let tx = -e.sin();
                let ty = e.cos();
                let nx = e.cos();
                let ny = e.sin();
                let wing = 2.6;
                let spread = 2.2;
                seg(
                    (cx - tx * wing + nx * spread, cy - ty * wing + ny * spread),
                    (cx, cy),
                );
                seg(
                    (cx - tx * wing - nx * spread, cy - ty * wing - ny * spread),
                    (cx, cy),
                );
            };
            arc(-2.55, -0.58);
            arc(0.58, 2.55);
        }
    }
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

pub(crate) fn ellipsize(ctx: &egui::Context, text: &str, font: FontId, max_px: f32) -> String {
    let width = |s: &str| -> f32 {
        ctx.fonts_mut(|f| {
            f.layout(s.to_string(), font.clone(), Color32::WHITE, f32::INFINITY)
                .size()
                .x
        })
    };
    if max_px <= 0.0 || width(text) <= max_px {
        return text.to_string();
    }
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

pub(crate) fn paint_context_ring(
    painter: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    ratio: f32,
    stroke_w: f32,
    track: Color32,
    fill: Color32,
) {
    painter.circle_stroke(center, radius, egui::Stroke::new(stroke_w, track));
    let clamped = ratio.clamp(0.0, 1.0);
    if clamped > 0.005 {
        let steps = 24usize;
        let start = -std::f32::consts::FRAC_PI_2;
        let end = start + std::f32::consts::TAU * clamped;
        let pts: Vec<egui::Pos2> = (0..=steps)
            .map(|i| {
                let a = start + (end - start) * (i as f32 / steps as f32);
                egui::pos2(center.x + radius * a.cos(), center.y + radius * a.sin())
            })
            .collect();
        painter.add(egui::Shape::line(pts, egui::Stroke::new(stroke_w, fill)));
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

pub(crate) fn focus_ring(ui: &egui::Ui, rect: egui::Rect, radius: u8) {
    focus_ring_color(ui, rect, radius, theme().link);
}

pub(crate) fn focus_ring_color(ui: &egui::Ui, rect: egui::Rect, radius: u8, color: Color32) {
    ui.painter().rect_stroke(
        rect.shrink(1.0),
        CornerRadius::same(radius.saturating_sub(1)),
        egui::Stroke::new(2.0, color),
        egui::StrokeKind::Inside,
    );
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

    #[test]
    fn with_alpha_preserves_unmultiplied_rgb() {
        let base = Color32::from_rgba_unmultiplied(200, 100, 50, 128);
        let out = with_alpha(base, 64);
        assert_eq!(out, Color32::from_rgba_unmultiplied(200, 100, 50, 64));
    }

    #[test]
    fn destructive_fg_keeps_contrast_on_all_themes() {
        let lum = |c: Color32| {
            let ch = |v: u8| {
                let s = v as f64 / 255.0;
                if s <= 0.03928 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
        };
        let ratio = |a: Color32, b: Color32| {
            let (la, lb) = (lum(a), lum(b));
            let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
            (hi + 0.05) / (lo + 0.05)
        };
        for info in built_in_themes() {
            for t in [info.dark, info.light] {
                assert!(
                    ratio(t.destructive_fg, t.destructive) >= 4.5,
                    "{} destructive contrast too low",
                    info.id
                );
                assert!(
                    ratio(t.destructive_fg, t.destructive_hover) >= 4.5,
                    "{} destructive_hover contrast too low",
                    info.id
                );
                assert!(
                    ratio(t.primary_fg, t.link) >= 4.5,
                    "{} primary link contrast too low",
                    info.id
                );
                assert!(
                    ratio(t.primary_fg, t.send_hover) >= 4.5,
                    "{} primary send_hover contrast too low",
                    info.id
                );
            }
        }
    }

    #[test]
    fn parse_hex_color_handles_rgb_rgba_and_invalid() {
        assert_eq!(parse_hex_color("#4f738e"), Some(Color32::from_rgb(0x4f, 0x73, 0x8e)));
        assert_eq!(parse_hex_color("c5ccae"), Some(Color32::from_rgb(0xc5, 0xcc, 0xae)));
        assert_eq!(
            parse_hex_color("#0f131a80"),
            Some(Color32::from_rgba_unmultiplied(0x0f, 0x13, 0x1a, 0x80))
        );
        assert_eq!(parse_hex_color("#fff"), None);
        assert_eq!(parse_hex_color("not-a-color"), None);
    }

    #[test]
    fn built_in_themes_resolve_dark_and_light_modes() {
        let list = built_in_themes();
        assert_eq!(list.len(), 4);
        assert_eq!(list[0].id, "storm-slate");
        for info in &list {
            assert!(!info.dark.is_light, "{} dark should not be light", info.id);
            assert!(info.light.is_light, "{} light should be light", info.id);
        }
        let (id, gold_dark) = resolve_theme(&list, "elbe-nocturne", Appearance::Dark);
        assert_eq!(id, "elbe-nocturne");
        assert_eq!(gold_dark.link, rgb(0xdad6a7));
        assert_eq!(gold_dark.primary_fg, rgb(0x0e1516));
        let (fb_id, fb_light) = resolve_theme(&list, "missing-theme", Appearance::Light);
        assert_eq!(fb_id, "storm-slate");
        assert!(fb_light.is_light);
    }

    #[test]
    fn custom_themes_load_single_and_dual_mode_and_skip_invalid() {
        let dir = std::env::temp_dir().join(format!("folk-theme-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("nordic.json"),
            r##"{"name":"Nordic","base":"obsidian","dark":{"accent":"#88c0d0","bg":"#242933"},"light":{"accent":"#5e81ac"}}"##,
        )
        .unwrap();
        fs::write(
            dir.join("single.json"),
            r##"{"id":"brass","name":"Brass","appearance":"dark","colors":{"accent":"#c9a24b"}}"##,
        )
        .unwrap();
        fs::write(dir.join("broken.json"), "{not json").unwrap();
        let builtins = built_in_themes();
        let loaded = load_custom_themes_from_dir(&dir, &builtins);
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(loaded.len(), 2);
        let nordic = loaded.iter().find(|t| t.id == "nordic").unwrap();
        assert!(nordic.is_custom);
        assert_eq!(nordic.dark.link, rgb(0x88c0d0));
        assert_eq!(nordic.dark.bg, rgb(0x242933));
        assert_eq!(nordic.light.link, rgb(0x5e81ac));
        let brass = loaded.iter().find(|t| t.id == "brass").unwrap();
        assert_eq!(brass.dark.link, rgb(0xc9a24b));
        assert_ne!(brass.light.link, rgb(0xc9a24b));
    }
}
