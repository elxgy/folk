// Xterm / VT100 keyboard & mouse encoder for GPUI Keystroke -> PTY byte sequences.
use gpui::{Keystroke, Modifiers};
use vt100::{MouseProtocolEncoding, MouseProtocolMode};

fn xterm_mod_param(m: Modifiers) -> Option<u8> {
    let mut code = 1u8;
    if m.shift {
        code += 1;
    }
    if m.alt {
        code += 2;
    }
    if m.control {
        code += 4;
    }
    (code > 1).then_some(code)
}

fn csi_cursor_key(letter: u8, mods: Modifiers, app_cursor: bool) -> Vec<u8> {
    if let Some(m) = xterm_mod_param(mods) {
        format!("\x1b[1;{m}{}", letter as char).into_bytes()
    } else if app_cursor {
        vec![0x1b, b'O', letter]
    } else {
        vec![0x1b, b'[', letter]
    }
}

fn csi_tilde_key(num: u8, mods: Modifiers) -> Vec<u8> {
    if let Some(m) = xterm_mod_param(mods) {
        format!("\x1b[{num};{m}~").into_bytes()
    } else {
        format!("\x1b[{num}~").into_bytes()
    }
}

fn csi_fn_key(f_num: u8, mods: Modifiers) -> Vec<u8> {
    match f_num {
        1..=4 => {
            let letter = match f_num {
                1 => 'P',
                2 => 'Q',
                3 => 'R',
                _ => 'S',
            };
            if let Some(m) = xterm_mod_param(mods) {
                format!("\x1b[1;{m}{letter}").into_bytes()
            } else {
                format!("\x1bO{letter}").into_bytes()
            }
        }
        5 => csi_tilde_key(15, mods),
        6 => csi_tilde_key(17, mods),
        7 => csi_tilde_key(18, mods),
        8 => csi_tilde_key(19, mods),
        9 => csi_tilde_key(20, mods),
        10 => csi_tilde_key(21, mods),
        11 => csi_tilde_key(23, mods),
        12 => csi_tilde_key(24, mods),
        _ => Vec::new(),
    }
}

/// Convert a GPUI `Keystroke` into raw VT100/xterm bytes for the PTY.
/// Returns `None` if the keystroke should not be sent (e.g. standalone modifier keys).
pub(crate) fn encode_keystroke(ks: &Keystroke, app_cursor: bool) -> Option<Vec<u8>> {
    let m = ks.modifiers;
    // Platform/Super shortcuts belong to the desktop/window manager.
    if m.platform {
        return None;
    }

    let key = ks.key.as_str();
    match key {
        "enter" => {
            if m.alt {
                return Some(vec![0x1b, b'\r']);
            }
            return Some(vec![b'\r']);
        }
        "backspace" => {
            if m.control {
                return Some(vec![0x17]); // Ctrl+W word erase
            }
            if m.alt {
                return Some(vec![0x1b, 0x7f]);
            }
            return Some(vec![0x7f]);
        }
        "tab" => {
            if m.shift {
                return Some(b"\x1b[Z".to_vec());
            }
            return Some(vec![b'\t']);
        }
        "escape" => return Some(vec![0x1b]),
        "space" => {
            if m.control {
                return Some(vec![0x00]);
            }
            if m.alt {
                return Some(vec![0x1b, b' ']);
            }
            return Some(vec![b' ']);
        }
        "up" => return Some(csi_cursor_key(b'A', m, app_cursor)),
        "down" => return Some(csi_cursor_key(b'B', m, app_cursor)),
        "right" => return Some(csi_cursor_key(b'C', m, app_cursor)),
        "left" => return Some(csi_cursor_key(b'D', m, app_cursor)),
        "home" => return Some(csi_cursor_key(b'H', m, app_cursor)),
        "end" => return Some(csi_cursor_key(b'F', m, app_cursor)),
        "insert" => return Some(csi_tilde_key(2, m)),
        "delete" => return Some(csi_tilde_key(3, m)),
        "pageup" => return Some(csi_tilde_key(5, m)),
        "pagedown" => return Some(csi_tilde_key(6, m)),
        "f1" => return Some(csi_fn_key(1, m)),
        "f2" => return Some(csi_fn_key(2, m)),
        "f3" => return Some(csi_fn_key(3, m)),
        "f4" => return Some(csi_fn_key(4, m)),
        "f5" => return Some(csi_fn_key(5, m)),
        "f6" => return Some(csi_fn_key(6, m)),
        "f7" => return Some(csi_fn_key(7, m)),
        "f8" => return Some(csi_fn_key(8, m)),
        "f9" => return Some(csi_fn_key(9, m)),
        "f10" => return Some(csi_fn_key(10, m)),
        "f11" => return Some(csi_fn_key(11, m)),
        "f12" => return Some(csi_fn_key(12, m)),
        _ => {}
    }

    // Ctrl + ASCII character -> C0 control codes (Ctrl+A = 0x01 .. Ctrl+Z = 0x1a, etc.)
    if m.control && !m.alt {
        if key.len() == 1 {
            let b = key.as_bytes()[0];
            let ctrl = match b {
                b'a'..=b'z' => Some(b - b'a' + 1),
                b'A'..=b'Z' => Some(b - b'A' + 1),
                b'@' | b'2' => Some(0x00),
                b'[' | b'3' => Some(0x1b),
                b'\\' | b'4' => Some(0x1c),
                b']' | b'5' => Some(0x1d),
                b'^' | b'6' => Some(0x1e),
                b'_' | b'-' | b'/' | b'7' => Some(0x1f),
                b'?' | b'8' => Some(0x7f),
                _ => None,
            };
            if let Some(code) = ctrl {
                return Some(vec![code]);
            }
        }
        return None;
    }

    // Alt + key -> ESC prefix
    if m.alt && !m.control {
        if let Some(ref kc) = ks.key_char {
            if !kc.is_empty() {
                let mut out = Vec::with_capacity(1 + kc.len());
                out.push(0x1b);
                out.extend_from_slice(kc.as_bytes());
                return Some(out);
            }
        }
        if key.len() == 1 {
            return Some(vec![0x1b, key.as_bytes()[0]]);
        }
        return None;
    }

    // Regular printable text (respecting Shift / international layouts via key_char).
    // Intentionally do NOT fall back to `ks.key` when `key_char` is `None`: on dead-key
    // layouts (ABNT2 / US-International), dead keystrokes emit `key` with `key_char: None`
    // while composing, so falling back to `key` would double-emit `~~` or `~ã`.
    if let Some(ref kc) = ks.key_char {
        if !kc.is_empty() && !kc.chars().all(char::is_control) {
            return Some(kc.as_bytes().to_vec());
        }
    }
    None
}

/// Encode mouse wheel scroll when the application inside the PTY has enabled mouse tracking.
pub(crate) fn encode_mouse_wheel(
    scroll_up: bool,
    row: u16,
    col: u16,
    mode: MouseProtocolMode,
    encoding: MouseProtocolEncoding,
) -> Option<Vec<u8>> {
    if matches!(mode, MouseProtocolMode::None) {
        return None;
    }
    let btn: u8 = if scroll_up { 64 } else { 65 };
    let cx = col.saturating_add(1);
    let cy = row.saturating_add(1);
    match encoding {
        MouseProtocolEncoding::Sgr => Some(format!("\x1b[<{btn};{cx};{cy}M").into_bytes()),
        MouseProtocolEncoding::Default | MouseProtocolEncoding::Utf8 => {
            if cx <= 223 && cy <= 223 {
                Some(vec![0x1b, b'[', b'M', btn + 32, (cx as u8) + 32, (cy as u8) + 32])
            } else {
                None
            }
        }
    }
}
