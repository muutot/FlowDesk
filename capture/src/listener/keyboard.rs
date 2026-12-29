//! Keyboard code mapping. The pure mapping functions live in
//! `flowdesk_common::maps` so tools share the exact same VK/scan-code
//! interpretation as the app; re-export them for existing callers.

pub use flowdesk_common::maps::key_from_raw;

#[cfg(test)]
mod tests {
    use super::*;
    use flowdesk_common::maps;
    use flowdesk_common::maps::{key_from_code, vk_to_key_with_ext};
    #[test]
    fn raw_modifiers_numpad_and_menu_are_distinct() {
        for (vk, scan, ext, label) in [
            (0x10, 0x2a, false, "shift_l"),
            (0x10, 0x36, false, "shift_r"),
            (0x11, 0x1d, true, "ctrl_r"),
            (0x11, 0x1d, false, "ctrl_l"),
            (0x12, 0x38, true, "alt_r"),
            (0x12, 0x38, false, "alt_l"),
            (0x0d, 0x1c, true, "numpad_enter"),
            (0x0d, 0x1c, false, "enter"),
            (0x24, 0x47, false, "numpad7"),
            (0x24, 0x47, true, "home"),
            (93, 0x5d, true, "menu"),
        ] {
            assert_eq!(
                maps::key_to_string(&key_from_raw(vk, scan, ext)).unwrap(),
                label
            );
        }
    }

    #[test]
    fn reexports_match_shared_maps() {
        assert_eq!(maps::key_to_string(&key_from_code(37)).unwrap(), "left");
        assert_eq!(
            maps::key_to_string(&vk_to_key_with_ext(0x0d, true)).unwrap(),
            "numpad_enter"
        );
    }
}
