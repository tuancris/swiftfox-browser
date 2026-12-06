//! Browser keyboard shortcuts, shared by the page (WebView2 accelerator keys)
//! and the native address bar (Win32 edit control).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hotkey {
    NewTab,
    NewWindow,
    ToggleBookmarks,
    CloseTab,
    ReopenTab,
    NextTab,
    PrevTab,
    SelectTab(u8),
    FocusOmnibox,
    Reload,
    Back,
    Forward,
    History,
    Bookmarks,
    Incognito,
    Find,
    FindNext,
    FindPrevious,
    Downloads,
    DevTools,
    CopyPageLink,
    Print,
    ZoomIn,
    ZoomOut,
    ZoomReset,
}

const VK_TAB: u32 = 0x09;
const VK_PRIOR: u32 = 0x21;
const VK_NEXT: u32 = 0x22;
const VK_LEFT: u32 = 0x25;
const VK_RIGHT: u32 = 0x27;
const VK_F5: u32 = 0x74;
const VK_F3: u32 = 0x72;
const VK_F6: u32 = 0x75;
const VK_F12: u32 = 0x7B;

/// Map a virtual-key code plus modifier state to a browser shortcut.
pub fn from_key(vkey: u32, ctrl: bool, shift: bool, alt: bool) -> Option<Hotkey> {
    if ctrl && !alt && vkey == VK_TAB {
        return Some(if shift {
            Hotkey::PrevTab
        } else {
            Hotkey::NextTab
        });
    }
    if ctrl && !alt && !shift {
        return match vkey {
            0x31..=0x39 => Some(Hotkey::SelectTab((vkey - 0x30) as u8)),
            0x61..=0x69 => Some(Hotkey::SelectTab((vkey - 0x60) as u8)),
            0x54 => Some(Hotkey::NewTab),           // T
            0x4E => Some(Hotkey::NewWindow),        // N
            0x57 => Some(Hotkey::CloseTab),         // W
            0x4C => Some(Hotkey::FocusOmnibox),     // L
            0x52 => Some(Hotkey::Reload),           // R
            0x59 | 0x48 => Some(Hotkey::History),   // Y, H
            0x46 => Some(Hotkey::Find),             // F
            0x47 => Some(Hotkey::FindNext),         // G
            0x4A => Some(Hotkey::Downloads),        // J
            0x50 => Some(Hotkey::Print),            // P
            0xBB | 0x6B => Some(Hotkey::ZoomIn),    // Equals, numpad plus
            0xBD | 0x6D => Some(Hotkey::ZoomOut),   // Minus, numpad minus
            0x30 | 0x60 => Some(Hotkey::ZoomReset), // 0, numpad 0
            VK_PRIOR => Some(Hotkey::PrevTab),
            VK_NEXT => Some(Hotkey::NextTab),
            _ => None,
        };
    }
    if ctrl && shift && !alt {
        return match vkey {
            0x4E => Some(Hotkey::Incognito),       // N
            0x54 => Some(Hotkey::ReopenTab),       // T
            0x42 => Some(Hotkey::ToggleBookmarks), // B
            0x4F => Some(Hotkey::Bookmarks),       // O
            0x49 => Some(Hotkey::DevTools),        // I
            0x43 => Some(Hotkey::CopyPageLink),    // C
            0xBB => Some(Hotkey::ZoomIn),          // Plus
            0x47 => Some(Hotkey::FindPrevious),    // G
            _ => None,
        };
    }
    if alt && !ctrl && !shift {
        return match vkey {
            VK_LEFT => Some(Hotkey::Back),
            VK_RIGHT => Some(Hotkey::Forward),
            0x44 => Some(Hotkey::FocusOmnibox), // Alt+D
            _ => None,
        };
    }
    if !ctrl && !alt && !shift {
        return match vkey {
            VK_F5 => Some(Hotkey::Reload),
            VK_F6 => Some(Hotkey::FocusOmnibox),
            VK_F3 => Some(Hotkey::FindNext),
            VK_F12 => Some(Hotkey::DevTools),
            _ => None,
        };
    }
    if shift && !ctrl && !alt && vkey == VK_F3 {
        return Some(Hotkey::FindPrevious);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_common_shortcuts() {
        assert_eq!(from_key(0x54, true, false, false), Some(Hotkey::NewTab));
        assert_eq!(from_key(0x54, true, true, false), Some(Hotkey::ReopenTab));
        assert_eq!(from_key(VK_TAB, true, true, false), Some(Hotkey::PrevTab));
        assert_eq!(
            from_key(0x31, true, false, false),
            Some(Hotkey::SelectTab(1))
        );
        assert_eq!(
            from_key(0x69, true, false, false),
            Some(Hotkey::SelectTab(9))
        );
        assert_eq!(from_key(0x31, true, true, false), None);
        assert_eq!(from_key(VK_LEFT, false, false, true), Some(Hotkey::Back));
        assert_eq!(
            from_key(VK_F6, false, false, false),
            Some(Hotkey::FocusOmnibox)
        );
        assert_eq!(from_key(0x46, true, false, false), Some(Hotkey::Find));
        assert_eq!(
            from_key(VK_F3, false, true, false),
            Some(Hotkey::FindPrevious)
        );
        assert_eq!(from_key(0x4A, true, false, false), Some(Hotkey::Downloads));
        assert_eq!(
            from_key(VK_F12, false, false, false),
            Some(Hotkey::DevTools)
        );
        assert_eq!(from_key(0x49, true, true, false), Some(Hotkey::DevTools));
        assert_eq!(
            from_key(0x43, true, true, false),
            Some(Hotkey::CopyPageLink)
        );
        assert_eq!(from_key(0x50, true, false, false), Some(Hotkey::Print));
        assert_eq!(from_key(0xBB, true, true, false), Some(Hotkey::ZoomIn));
        assert_eq!(from_key(0x6D, true, false, false), Some(Hotkey::ZoomOut));
        assert_eq!(from_key(0x30, true, false, false), Some(Hotkey::ZoomReset));
    }

    #[test]
    fn leaves_editing_keys_alone() {
        // Ctrl+C / Ctrl+V / Ctrl+Z / Ctrl+A belong to the address bar.
        for key in [0x43, 0x56, 0x5A, 0x41] {
            assert_eq!(from_key(key, true, false, false), None);
        }
        assert_eq!(from_key(VK_LEFT, false, false, false), None);
    }
}
