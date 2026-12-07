//! egui のキー入力を端末に送るバイト列に変換する。

use egui::{Key, Modifiers};

/// 特殊キーと Ctrl 付きのキーを変換する。普通の文字は `Event::Text` で来るので、ここでは扱わない。
pub fn key_to_bytes(key: Key, mods: Modifiers, app_cursor: bool) -> Option<Vec<u8>> {
    if mods.ctrl
        && !mods.alt
        && let Some(b) = ctrl_byte(key)
    {
        return Some(vec![b]);
    }

    let arrow = |c: u8| -> Vec<u8> {
        if app_cursor {
            vec![0x1b, b'O', c]
        } else {
            vec![0x1b, b'[', c]
        }
    };

    let bytes = match key {
        Key::Enter => b"\r".to_vec(),
        Key::Backspace if mods.alt => b"\x1b\x7f".to_vec(),
        Key::Backspace => b"\x7f".to_vec(),
        Key::Tab if mods.shift => b"\x1b[Z".to_vec(),
        Key::Tab => b"\t".to_vec(),
        Key::Escape => b"\x1b".to_vec(),
        Key::ArrowUp => arrow(b'A'),
        Key::ArrowDown => arrow(b'B'),
        Key::ArrowRight if mods.alt => b"\x1bf".to_vec(),
        Key::ArrowLeft if mods.alt => b"\x1bb".to_vec(),
        Key::ArrowRight => arrow(b'C'),
        Key::ArrowLeft => arrow(b'D'),
        Key::Home => arrow(b'H'),
        Key::End => arrow(b'F'),
        Key::Delete => b"\x1b[3~".to_vec(),
        Key::Insert => b"\x1b[2~".to_vec(),
        Key::PageUp => b"\x1b[5~".to_vec(),
        Key::PageDown => b"\x1b[6~".to_vec(),
        Key::F1 => b"\x1bOP".to_vec(),
        Key::F2 => b"\x1bOQ".to_vec(),
        Key::F3 => b"\x1bOR".to_vec(),
        Key::F4 => b"\x1bOS".to_vec(),
        Key::F5 => b"\x1b[15~".to_vec(),
        Key::F6 => b"\x1b[17~".to_vec(),
        Key::F7 => b"\x1b[18~".to_vec(),
        Key::F8 => b"\x1b[19~".to_vec(),
        Key::F9 => b"\x1b[20~".to_vec(),
        Key::F10 => b"\x1b[21~".to_vec(),
        Key::F11 => b"\x1b[23~".to_vec(),
        Key::F12 => b"\x1b[24~".to_vec(),
        _ => return None,
    };
    Some(bytes)
}

/// Ctrl+英字などを制御コードにする (Ctrl+C → 0x03 など)。
fn ctrl_byte(key: Key) -> Option<u8> {
    let name = key.name();
    let mut chars = name.chars();
    let c = chars.next()?;
    if chars.next().is_some() {
        return match key {
            Key::OpenBracket => Some(0x1b),
            Key::Backslash => Some(0x1c),
            Key::CloseBracket => Some(0x1d),
            Key::Space => Some(0x00),
            _ => None,
        };
    }
    match c.to_ascii_uppercase() {
        c @ 'A'..='Z' => Some(c as u8 - b'A' + 1),
        '[' => Some(0x1b),
        '\\' => Some(0x1c),
        ']' => Some(0x1d),
        _ => None,
    }
}

/// 貼り付けるテキストを変換する。ブラケットペーストが有効なら前後を囲む。
pub fn paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    let body = text.replace("\r\n", "\r").replace('\n', "\r");
    if bracketed {
        format!("\x1b[200~{body}\x1b[201~").into_bytes()
    } else {
        body.into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctrl() -> Modifiers {
        Modifiers {
            ctrl: true,
            ..Default::default()
        }
    }

    #[test]
    fn ctrl_letters_become_control_codes() {
        assert_eq!(key_to_bytes(Key::C, ctrl(), false), Some(vec![0x03]));
        assert_eq!(key_to_bytes(Key::D, ctrl(), false), Some(vec![0x04]));
        assert_eq!(key_to_bytes(Key::A, ctrl(), false), Some(vec![0x01]));
        assert_eq!(key_to_bytes(Key::Z, ctrl(), false), Some(vec![0x1a]));
    }

    #[test]
    fn plain_letters_are_left_to_text_events() {
        assert_eq!(key_to_bytes(Key::C, Modifiers::default(), false), None);
    }

    #[test]
    fn arrows_follow_cursor_mode() {
        let m = Modifiers::default();
        assert_eq!(
            key_to_bytes(Key::ArrowUp, m, false),
            Some(b"\x1b[A".to_vec())
        );
        assert_eq!(
            key_to_bytes(Key::ArrowUp, m, true),
            Some(b"\x1bOA".to_vec())
        );
    }

    #[test]
    fn special_keys() {
        let m = Modifiers::default();
        assert_eq!(key_to_bytes(Key::Enter, m, false), Some(b"\r".to_vec()));
        assert_eq!(key_to_bytes(Key::Backspace, m, false), Some(vec![0x7f]));
        assert_eq!(key_to_bytes(Key::Tab, m, false), Some(b"\t".to_vec()));
        let shift = Modifiers {
            shift: true,
            ..Default::default()
        };
        assert_eq!(
            key_to_bytes(Key::Tab, shift, false),
            Some(b"\x1b[Z".to_vec())
        );
    }

    #[test]
    fn paste_wraps_when_bracketed() {
        assert_eq!(paste_bytes("a\nb", false), b"a\rb".to_vec());
        assert_eq!(paste_bytes("x", true), b"\x1b[200~x\x1b[201~".to_vec());
    }
}
