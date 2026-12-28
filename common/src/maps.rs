use std::borrow::Cow;

use rdev::Button;
use rdev::Key;

macro_rules! borrowed {
    ($s:expr) => {
        Some(Cow::Borrowed($s))
    };
}

pub fn key_to_string(key: &Key) -> Option<Cow<'static, str>> {
    match key {
        Key::Alt => borrowed!("alt_l"),
        Key::AltGr => borrowed!("alt_r"),
        Key::Backspace => borrowed!("backspace"),
        Key::CapsLock => borrowed!("caps_lock"),
        Key::ControlLeft => borrowed!("ctrl_l"),
        Key::ControlRight => borrowed!("ctrl_r"),
        Key::Delete => borrowed!("delete"),
        Key::DownArrow => borrowed!("down"),
        Key::End => borrowed!("end"),
        Key::Escape => borrowed!("esc"),
        Key::F1 => borrowed!("f1"),
        Key::F2 => borrowed!("f2"),
        Key::F3 => borrowed!("f3"),
        Key::F4 => borrowed!("f4"),
        Key::F5 => borrowed!("f5"),
        Key::F6 => borrowed!("f6"),
        Key::F7 => borrowed!("f7"),
        Key::F8 => borrowed!("f8"),
        Key::F9 => borrowed!("f9"),
        Key::F10 => borrowed!("f10"),
        Key::F11 => borrowed!("f11"),
        Key::F12 => borrowed!("f12"),
        Key::Home => borrowed!("home"),
        Key::Insert => borrowed!("insert"),
        Key::LeftArrow => borrowed!("left"),
        Key::MetaLeft => borrowed!("meta"),
        Key::MetaRight => borrowed!("meta_r"),
        Key::NumLock => borrowed!("numpad_lock"),
        Key::PageDown => borrowed!("page_down"),
        Key::PageUp => borrowed!("page_up"),
        Key::Pause => borrowed!("pause"),
        Key::PrintScreen => borrowed!("print_screen"),
        Key::Return => borrowed!("enter"),
        Key::RightArrow => borrowed!("right"),
        Key::ScrollLock => borrowed!("scroll_lock"),
        Key::ShiftLeft => borrowed!("shift_l"),
        Key::ShiftRight => borrowed!("shift_r"),
        Key::Space => borrowed!("space"),
        Key::Tab => borrowed!("tab"),
        Key::UpArrow => borrowed!("up"),

        Key::KeyA => borrowed!("a"),
        Key::KeyB => borrowed!("b"),
        Key::KeyC => borrowed!("c"),
        Key::KeyD => borrowed!("d"),
        Key::KeyE => borrowed!("e"),
        Key::KeyF => borrowed!("f"),
        Key::KeyG => borrowed!("g"),
        Key::KeyH => borrowed!("h"),
        Key::KeyI => borrowed!("i"),
        Key::KeyJ => borrowed!("j"),
        Key::KeyK => borrowed!("k"),
        Key::KeyL => borrowed!("l"),
        Key::KeyM => borrowed!("m"),
        Key::KeyN => borrowed!("n"),
        Key::KeyO => borrowed!("o"),
        Key::KeyP => borrowed!("p"),
        Key::KeyQ => borrowed!("q"),
        Key::KeyR => borrowed!("r"),
        Key::KeyS => borrowed!("s"),
        Key::KeyT => borrowed!("t"),
        Key::KeyU => borrowed!("u"),
        Key::KeyV => borrowed!("v"),
        Key::KeyW => borrowed!("w"),
        Key::KeyX => borrowed!("x"),
        Key::KeyY => borrowed!("y"),
        Key::KeyZ => borrowed!("z"),

        Key::Num0 => borrowed!("0"),
        Key::Num1 => borrowed!("1"),
        Key::Num2 => borrowed!("2"),
        Key::Num3 => borrowed!("3"),
        Key::Num4 => borrowed!("4"),
        Key::Num5 => borrowed!("5"),
        Key::Num6 => borrowed!("6"),
        Key::Num7 => borrowed!("7"),
        Key::Num8 => borrowed!("8"),
        Key::Num9 => borrowed!("9"),

        Key::BackQuote => borrowed!("`"),
        Key::Minus => borrowed!("-"),
        Key::Equal => borrowed!("="),
        Key::LeftBracket => borrowed!("["),
        Key::RightBracket => borrowed!("]"),
        Key::SemiColon => borrowed!(";"),
        Key::Quote => borrowed!("'"),
        Key::BackSlash => borrowed!("backslash"),
        Key::IntlBackslash => borrowed!("intl_backslash"),
        Key::Comma => borrowed!(","),
        Key::Dot => borrowed!("."),
        Key::Slash => borrowed!("/"),

        Key::Kp0 => borrowed!("numpad0"),
        Key::Kp1 => borrowed!("numpad1"),
        Key::Kp2 => borrowed!("numpad2"),
        Key::Kp3 => borrowed!("numpad3"),
        Key::Kp4 => borrowed!("numpad4"),
        Key::Kp5 => borrowed!("numpad5"),
        Key::Kp6 => borrowed!("numpad6"),
        Key::Kp7 => borrowed!("numpad7"),
        Key::Kp8 => borrowed!("numpad8"),
        Key::Kp9 => borrowed!("numpad9"),
        Key::KpReturn => borrowed!("numpad_enter"),
        Key::KpMinus => borrowed!("numpad_subtract"),
        Key::KpPlus => borrowed!("numpad_add"),
        Key::KpMultiply => borrowed!("numpad_multiply"),
        Key::KpDivide => borrowed!("numpad_divide"),
        Key::KpDelete => borrowed!("numpad_decimal"),

        Key::Function => borrowed!("fn"),

        Key::Unknown(vk) => vk_to_string(*vk)
            .map(Cow::Borrowed)
            .or_else(|| Some(Cow::Owned(format!("unknown_{}", vk)))),
    }
}

pub fn button_to_string(button: &Button) -> Option<Cow<'static, str>> {
    match button {
        Button::Left => borrowed!("m_left"),
        Button::Right => borrowed!("m_right"),
        Button::Middle => borrowed!("m_middle"),
        Button::Unknown(1) => borrowed!("m_x1"),
        Button::Unknown(2) => borrowed!("m_x2"),
        Button::Unknown(vk) => Some(Cow::Owned(format!("m_unknown_{}", vk))),
    }
}

pub fn vk_to_string(vk: u32) -> Option<&'static str> {
    match vk {
        48 => Some("0"), 49 => Some("1"), 50 => Some("2"), 51 => Some("3"),
        52 => Some("4"), 53 => Some("5"), 54 => Some("6"), 55 => Some("7"),
        56 => Some("8"), 57 => Some("9"),
        96 => Some("numpad0"), 97 => Some("numpad1"), 98 => Some("numpad2"),
        99 => Some("numpad3"), 100 => Some("numpad4"), 101 => Some("numpad5"),
        102 => Some("numpad6"), 103 => Some("numpad7"), 104 => Some("numpad8"),
        105 => Some("numpad9"),
        106 => Some("numpad_multiply"), 107 => Some("numpad_add"),
        109 => Some("numpad_subtract"), 110 => Some("numpad_decimal"),
        111 => Some("numpad_divide"), 144 => Some("numpad_lock"),
        65 => Some("a"), 66 => Some("b"), 67 => Some("c"), 68 => Some("d"),
        69 => Some("e"), 70 => Some("f"), 71 => Some("g"), 72 => Some("h"),
        73 => Some("i"), 74 => Some("j"), 75 => Some("k"), 76 => Some("l"),
        77 => Some("m"), 78 => Some("n"), 79 => Some("o"), 80 => Some("p"),
        81 => Some("q"), 82 => Some("r"), 83 => Some("s"), 84 => Some("t"),
        85 => Some("u"), 86 => Some("v"), 87 => Some("w"), 88 => Some("x"),
        89 => Some("y"), 90 => Some("z"), 91 => Some("meta"), 92 => Some("meta_r"),
        19 => Some("pause"), 34 => Some("page_down"), 33 => Some("page_up"),
        35 => Some("end"), 36 => Some("home"), 237 => Some("fn"),
        37 => Some("left"), 38 => Some("up"), 39 => Some("right"), 40 => Some("down"),
        44 => Some("print_screen"), 45 => Some("insert"), 46 => Some("delete"),
        145 => Some("scroll_lock"),
        8 => Some("backspace"), 9 => Some("tab"), 13 => Some("enter"),
        20 => Some("caps_lock"), 27 => Some("esc"), 32 => Some("space"),
        // Generic VK_SHIFT/VK_CONTROL/VK_MENU lack left/right information;
        // leave them unmapped so key_to_string falls back to the storable
        // unknown_{vk} label instead of an unstorable "shift"/"ctrl"/"alt".
        160 => Some("shift_l"), 161 => Some("shift_r"),
        162 => Some("ctrl_l"), 163 => Some("ctrl_r"),
        164 => Some("alt_l"), 165 => Some("alt_r"),
        93 => Some("menu"),
        // Media keys arrive as Key::Unknown(vk) (rdev has no Media variants);
        // these labels match slots.rs KEY_MEDIA_LABELS so new sessions write
        // the same c1651.. columns the legacy importer already maps to,
        // instead of fragmenting into unknown_{vk} columns.
        173 => Some("media_volume_mute"),
        174 => Some("media_volume_down"),
        175 => Some("media_volume_up"),
        176 => Some("media_next_track"),
        177 => Some("media_prev_track"),
        178 => Some("media_stop"),
        179 => Some("media_play_pause"),
        186 => Some(";"), 187 => Some("="), 188 => Some(","), 189 => Some("-"),
        190 => Some("."), 191 => Some("/"), 192 => Some("`"),
        219 => Some("["), 220 => Some("backslash"), 221 => Some("]"), 222 => Some("'"),
        226 => Some("intl_backslash"),
        112 => Some("f1"), 113 => Some("f2"), 114 => Some("f3"), 115 => Some("f4"),
        116 => Some("f5"), 117 => Some("f6"), 118 => Some("f7"), 119 => Some("f8"),
        120 => Some("f9"), 121 => Some("f10"), 122 => Some("f11"), 123 => Some("f12"),
        _ => None,
    }
}

/// Raw keyboard packets use generic VK_SHIFT/VK_CONTROL/VK_MENU. Resolve
/// left/right using make code and E0; extended navigation is not numpad.
pub fn key_from_raw(vkey: u16, make_code: u16, extended: bool) -> Key {
    let vk = match vkey {
        0x10 => {
            if make_code == 0x36 {
                0xa1
            } else {
                0xa0
            }
        }
        0x11 => {
            if extended {
                0xa3
            } else {
                0xa2
            }
        }
        0x12 => {
            if extended {
                0xa5
            } else {
                0xa4
            }
        }
        _ => vkey,
    };
    if !extended {
        match vk {
            0x2d => return Key::Kp0,
            0x23 => return Key::Kp1,
            0x28 => return Key::Kp2,
            0x22 => return Key::Kp3,
            0x25 => return Key::Kp4,
            0x0c => return Key::Kp5,
            0x27 => return Key::Kp6,
            0x24 => return Key::Kp7,
            0x26 => return Key::Kp8,
            0x21 => return Key::Kp9,
            0x2e => return Key::KpDelete,
            _ => {}
        }
    }
    vk_to_key_with_ext(u32::from(vk), extended)
}

pub fn vk_to_key_with_ext(vk: u32, extended: bool) -> Key {
    match vk {
        0x0D if extended => Key::KpReturn,
        _ => key_from_code(vk as u16),
    }
}

pub fn key_from_code(code: u16) -> Key {
    match code {
        164 => Key::Alt,
        165 => Key::AltGr,
        0x08 => Key::Backspace,
        20 => Key::CapsLock,
        162 => Key::ControlLeft,
        163 => Key::ControlRight,
        46 => Key::Delete,
        40 => Key::DownArrow,
        35 => Key::End,
        27 => Key::Escape,
        112 => Key::F1,
        113 => Key::F2,
        114 => Key::F3,
        115 => Key::F4,
        116 => Key::F5,
        117 => Key::F6,
        118 => Key::F7,
        119 => Key::F8,
        120 => Key::F9,
        121 => Key::F10,
        122 => Key::F11,
        123 => Key::F12,
        36 => Key::Home,
        45 => Key::Insert,
        37 => Key::LeftArrow,
        91 => Key::MetaLeft,
        92 => Key::MetaRight,
        144 => Key::NumLock,
        34 => Key::PageDown,
        33 => Key::PageUp,
        19 => Key::Pause,
        44 => Key::PrintScreen,
        0x0D => Key::Return,
        39 => Key::RightArrow,
        145 => Key::ScrollLock,
        160 => Key::ShiftLeft,
        161 => Key::ShiftRight,
        32 => Key::Space,
        0x09 => Key::Tab,
        38 => Key::UpArrow,

        65 => Key::KeyA,
        66 => Key::KeyB,
        67 => Key::KeyC,
        68 => Key::KeyD,
        69 => Key::KeyE,
        70 => Key::KeyF,
        71 => Key::KeyG,
        72 => Key::KeyH,
        73 => Key::KeyI,
        74 => Key::KeyJ,
        75 => Key::KeyK,
        76 => Key::KeyL,
        77 => Key::KeyM,
        78 => Key::KeyN,
        79 => Key::KeyO,
        80 => Key::KeyP,
        81 => Key::KeyQ,
        82 => Key::KeyR,
        83 => Key::KeyS,
        84 => Key::KeyT,
        85 => Key::KeyU,
        86 => Key::KeyV,
        87 => Key::KeyW,
        88 => Key::KeyX,
        89 => Key::KeyY,
        90 => Key::KeyZ,

        49 => Key::Num1,
        50 => Key::Num2,
        51 => Key::Num3,
        52 => Key::Num4,
        53 => Key::Num5,
        54 => Key::Num6,
        55 => Key::Num7,
        56 => Key::Num8,
        57 => Key::Num9,
        48 => Key::Num0,

        192 => Key::BackQuote,
        189 => Key::Minus,
        187 => Key::Equal,
        219 => Key::LeftBracket,
        221 => Key::RightBracket,
        186 => Key::SemiColon,
        222 => Key::Quote,
        220 => Key::BackSlash,
        226 => Key::IntlBackslash,
        188 => Key::Comma,
        190 => Key::Dot,
        191 => Key::Slash,

        109 => Key::KpMinus,
        107 => Key::KpPlus,
        106 => Key::KpMultiply,
        111 => Key::KpDivide,
        96 => Key::Kp0,
        97 => Key::Kp1,
        98 => Key::Kp2,
        99 => Key::Kp3,
        100 => Key::Kp4,
        101 => Key::Kp5,
        102 => Key::Kp6,
        103 => Key::Kp7,
        104 => Key::Kp8,
        105 => Key::Kp9,
        110 => Key::KpDelete,

        _ => Key::Unknown(code.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_modifier_keys() {
        assert_eq!(key_to_string(&Key::Alt), Some("alt_l".into()));
        assert_eq!(key_to_string(&Key::AltGr), Some("alt_r".into()));
        assert_eq!(key_to_string(&Key::ControlLeft), Some("ctrl_l".into()));
        assert_eq!(key_to_string(&Key::ControlRight), Some("ctrl_r".into()));
        assert_eq!(key_to_string(&Key::ShiftLeft), Some("shift_l".into()));
        assert_eq!(key_to_string(&Key::ShiftRight), Some("shift_r".into()));
        assert_eq!(key_to_string(&Key::MetaLeft), Some("meta".into()));
        assert_eq!(key_to_string(&Key::MetaRight), Some("meta_r".into()));
    }

    #[test]
    fn test_navigation_keys() {
        assert_eq!(key_to_string(&Key::UpArrow), Some("up".into()));
        assert_eq!(key_to_string(&Key::DownArrow), Some("down".into()));
        assert_eq!(key_to_string(&Key::LeftArrow), Some("left".into()));
        assert_eq!(key_to_string(&Key::RightArrow), Some("right".into()));
        assert_eq!(key_to_string(&Key::Home), Some("home".into()));
        assert_eq!(key_to_string(&Key::End), Some("end".into()));
        assert_eq!(key_to_string(&Key::PageUp), Some("page_up".into()));
        assert_eq!(key_to_string(&Key::PageDown), Some("page_down".into()));
        assert_eq!(key_to_string(&Key::Insert), Some("insert".into()));
        assert_eq!(key_to_string(&Key::Delete), Some("delete".into()));
    }

    #[test]
    fn test_editing_keys() {
        assert_eq!(key_to_string(&Key::Backspace), Some("backspace".into()));
        assert_eq!(key_to_string(&Key::Return), Some("enter".into()));
        assert_eq!(key_to_string(&Key::Tab), Some("tab".into()));
        assert_eq!(key_to_string(&Key::Space), Some("space".into()));
        assert_eq!(key_to_string(&Key::CapsLock), Some("caps_lock".into()));
        assert_eq!(key_to_string(&Key::Escape), Some("esc".into()));
    }

    #[test]
    fn test_function_keys() {
        assert_eq!(key_to_string(&Key::F1), Some("f1".into()));
        assert_eq!(key_to_string(&Key::F2), Some("f2".into()));
        assert_eq!(key_to_string(&Key::F3), Some("f3".into()));
        assert_eq!(key_to_string(&Key::F4), Some("f4".into()));
        assert_eq!(key_to_string(&Key::F5), Some("f5".into()));
        assert_eq!(key_to_string(&Key::F6), Some("f6".into()));
        assert_eq!(key_to_string(&Key::F7), Some("f7".into()));
        assert_eq!(key_to_string(&Key::F8), Some("f8".into()));
        assert_eq!(key_to_string(&Key::F9), Some("f9".into()));
        assert_eq!(key_to_string(&Key::F10), Some("f10".into()));
        assert_eq!(key_to_string(&Key::F11), Some("f11".into()));
        assert_eq!(key_to_string(&Key::F12), Some("f12".into()));
    }

    #[test]
    fn test_system_keys() {
        assert_eq!(key_to_string(&Key::PrintScreen), Some("print_screen".into()));
        assert_eq!(key_to_string(&Key::ScrollLock), Some("scroll_lock".into()));
        assert_eq!(key_to_string(&Key::Pause), Some("pause".into()));
        assert_eq!(key_to_string(&Key::NumLock), Some("numpad_lock".into()));
        assert_eq!(key_to_string(&Key::Function), Some("fn".into()));
    }

    #[test]
    fn test_letter_keys() {
        assert_eq!(key_to_string(&Key::KeyA), Some("a".into()));
        assert_eq!(key_to_string(&Key::KeyZ), Some("z".into()));
        assert_eq!(key_to_string(&Key::KeyM), Some("m".into()));
    }

    #[test]
    fn test_number_row() {
        assert_eq!(key_to_string(&Key::Num0), Some("0".into()));
        assert_eq!(key_to_string(&Key::Num9), Some("9".into()));
    }

    #[test]
    fn test_symbol_keys() {
        assert_eq!(key_to_string(&Key::BackQuote), Some("`".into()));
        assert_eq!(key_to_string(&Key::Minus), Some("-".into()));
        assert_eq!(key_to_string(&Key::Equal), Some("=".into()));
        assert_eq!(key_to_string(&Key::LeftBracket), Some("[".into()));
        assert_eq!(key_to_string(&Key::RightBracket), Some("]".into()));
        assert_eq!(key_to_string(&Key::SemiColon), Some(";".into()));
        assert_eq!(key_to_string(&Key::Quote), Some("'".into()));
        assert_eq!(key_to_string(&Key::BackSlash), Some("backslash".into()));
        assert_eq!(key_to_string(&Key::IntlBackslash), Some("intl_backslash".into()));
        assert_eq!(key_to_string(&Key::Comma), Some(",".into()));
        assert_eq!(key_to_string(&Key::Dot), Some(".".into()));
        assert_eq!(key_to_string(&Key::Slash), Some("/".into()));
    }

    #[test]
    fn test_numpad_keys() {
        assert_eq!(key_to_string(&Key::Kp0), Some("numpad0".into()));
        assert_eq!(key_to_string(&Key::Kp9), Some("numpad9".into()));
        assert_eq!(key_to_string(&Key::KpReturn), Some("numpad_enter".into()));
        assert_eq!(key_to_string(&Key::KpMinus), Some("numpad_subtract".into()));
        assert_eq!(key_to_string(&Key::KpPlus), Some("numpad_add".into()));
        assert_eq!(key_to_string(&Key::KpMultiply), Some("numpad_multiply".into()));
        assert_eq!(key_to_string(&Key::KpDivide), Some("numpad_divide".into()));
        assert_eq!(key_to_string(&Key::KpDelete), Some("numpad_decimal".into()));
    }

    #[test]
    fn test_unknown_key_with_known_vk() {
        assert_eq!(key_to_string(&Key::Unknown(48)), Some("0".into()));
        assert_eq!(key_to_string(&Key::Unknown(65)), Some("a".into()));
        assert_eq!(key_to_string(&Key::Unknown(112)), Some("f1".into()));
    }

    #[test]
    fn media_vks_map_to_slot_labels() {
        // The listener chain can only produce these via Key::Unknown(vk);
        // the labels must equal slots.rs KEY_MEDIA_LABELS so both write c1651..
        assert_eq!(key_to_string(&Key::Unknown(173)), Some("media_volume_mute".into()));
        assert_eq!(key_to_string(&Key::Unknown(174)), Some("media_volume_down".into()));
        assert_eq!(key_to_string(&Key::Unknown(175)), Some("media_volume_up".into()));
        assert_eq!(key_to_string(&Key::Unknown(176)), Some("media_next_track".into()));
        assert_eq!(key_to_string(&Key::Unknown(177)), Some("media_prev_track".into()));
        assert_eq!(key_to_string(&Key::Unknown(178)), Some("media_stop".into()));
        assert_eq!(key_to_string(&Key::Unknown(179)), Some("media_play_pause".into()));
    }

    #[test]
    fn test_unknown_key_with_unmapped_vk() {
        assert_eq!(key_to_string(&Key::Unknown(999)), Some("unknown_999".into()));
        assert_eq!(key_to_string(&Key::Unknown(0)), Some("unknown_0".into()));
    }

    #[test]
    fn test_standard_mouse_buttons() {
        assert_eq!(button_to_string(&Button::Left), Some("m_left".into()));
        assert_eq!(button_to_string(&Button::Right), Some("m_right".into()));
        assert_eq!(button_to_string(&Button::Middle), Some("m_middle".into()));
    }

    #[test]
    fn test_side_buttons_x1_x2() {
        assert_eq!(button_to_string(&Button::Unknown(1)), Some("m_x1".into()));
        assert_eq!(button_to_string(&Button::Unknown(2)), Some("m_x2".into()));
    }

    #[test]
    fn test_unknown_mouse_buttons() {
        assert_eq!(button_to_string(&Button::Unknown(3)), Some("m_unknown_3".into()));
        assert_eq!(button_to_string(&Button::Unknown(99)), Some("m_unknown_99".into()));
    }

    #[test]
    fn key_from_code_outputs_are_storable() {
        let mut vks: Vec<u16> = vec![
            0x08, 0x09, 0x0D, 19, 20, 27, 32, 33, 34, 35, 36, 37, 38, 39, 40,
            44, 45, 46, 48, 91, 92, 93, 144, 145, 160, 161, 162, 163, 164, 165,
            186, 187, 188, 189, 190, 191, 192, 219, 220, 221, 222, 226,
            106, 107, 109, 110, 111,
        ];
        vks.extend(48..=57);
        vks.extend(65..=90);
        vks.extend(96..=105);
        vks.extend(112..=123);
        for vk in vks {
            let key = key_from_code(vk);
            let label = key_to_string(&key)
                .unwrap_or_else(|| panic!("vk {vk} has no label for {key:?}"));
            assert!(
                crate::slots::label_to_column(&label).is_some(),
                "vk {vk} -> {label:?} is not storable"
            );
        }
    }

    #[test]
    fn generic_modifier_vks_are_not_unstorable() {
        for (vk, forbidden) in [(16u32, "shift"), (17, "ctrl"), (18, "alt")] {
            assert_eq!(
                vk_to_string(vk),
                None,
                "generic vk {vk} must not map to unstorable {forbidden}"
            );
            let label = key_to_string(&Key::Unknown(vk)).unwrap();
            assert_eq!(label.as_ref(), format!("unknown_{vk}").as_str());
            assert!(crate::slots::label_to_column(&label).is_some());
        }
    }

    #[test]
    fn key_from_raw_maps_extended_and_modifier_keys() {
        for (vk, make, ext, label) in [
            (0x10u16, 0x2au16, false, "shift_l"),
            (0x10, 0x36, false, "shift_r"),
            (0x11, 0x1d, false, "ctrl_l"),
            (0x11, 0x1d, true, "ctrl_r"),
            (0x12, 0x38, false, "alt_l"),
            (0x12, 0x38, true, "alt_r"),
            (0x25, 0x4b, true, "left"),
            (0x26, 0x48, true, "up"),
            (0x27, 0x4d, true, "right"),
            (0x28, 0x50, true, "down"),
            (0x2e, 0x53, true, "delete"),
            (0x2c, 0x37, true, "print_screen"),
            (0x5b, 0x5b, true, "meta"),
            (0x5c, 0x5c, true, "meta_r"),
        ] {
            let key = key_from_raw(vk, make, ext);
            assert_eq!(
                key_to_string(&key).unwrap(),
                label,
                "vk={vk:#x} make={make:#x} ext={ext}"
            );
        }
    }
}
