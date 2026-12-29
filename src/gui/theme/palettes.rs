// Built-in dual-mode theme palettes.
use super::{Theme, ThemeInfo};
use eframe::egui::Color32;

const DEFAULT_CHIP_RADIUS: u8 = 4;
const DEFAULT_CONTROL_RADIUS: u8 = 6;
const DEFAULT_CARD_RADIUS: u8 = 8;
const DEFAULT_MODAL_RADIUS: u8 = 12;

pub(crate) const fn rgb(hex: u32) -> Color32 {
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
        hair: rgb(0x222d3b),
        input_border: rgb(0x304054),
        hover_side: rgb(0x273547),
        sel_side: rgb(0x314358),
        press_side: rgb(0x3a4f68),
        hover_strong: rgb(0x475e7a),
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
        r_chip: DEFAULT_CHIP_RADIUS,
        r_ctrl: DEFAULT_CONTROL_RADIUS,
        r_card: DEFAULT_CARD_RADIUS,
        r_modal: DEFAULT_MODAL_RADIUS,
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
        r_chip: DEFAULT_CHIP_RADIUS,
        r_ctrl: DEFAULT_CONTROL_RADIUS,
        r_card: DEFAULT_CARD_RADIUS,
        r_modal: DEFAULT_MODAL_RADIUS,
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
    t.hover_side = rgb(0x1e2c2f);
    t.sel_side = rgb(0x27383c);
    t.press_side = rgb(0x31454a);
    t.hover_strong = rgb(0x3d555b);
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
    t.hover_side = rgb(0x24201c);
    t.sel_side = rgb(0x2f2a25);
    t.press_side = rgb(0x3a342e);
    t.hover_strong = rgb(0x494139);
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
        message: rgb(0x1e1e21),
        surface_ctrl: rgb(0x141417),
        code_bg: rgb(0x111113),
        code_header: rgb(0x16161a),
        code_border: rgb(0x222227),
        err_bg: rgb(0x1f1113),
        err_border: rgba_hex(0xf87171, 110),
        ink: rgb(0xf5f5f5),
        soft: rgb(0xc8c8ce),
        muted: rgb(0x8a8a92),
        faint: rgb(0x63636b),
        hair: rgb(0x1f1f23),
        input_border: rgb(0x2a2a30),
        hover_side: rgb(0x1d1d22),
        press_side: rgb(0x2f2f37),
        sel_side: rgb(0x26262d),
        hover_strong: rgb(0x3a3a44),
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
        r_chip: DEFAULT_CHIP_RADIUS,
        r_ctrl: DEFAULT_CONTROL_RADIUS,
        r_card: DEFAULT_CARD_RADIUS,
        r_modal: DEFAULT_MODAL_RADIUS,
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
