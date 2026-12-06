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
    FocusOmnibox,
    Reload,
    Back,
    Forward,
    History,
    Bookmarks,
    Incognito,
}

const VK_TAB: u32 = 0x09;
const VK_PRIOR: u32 = 0x21;
const VK_NEXT: u32 = 0x22;
const VK_LEFT: u32 = 0x25;
const VK_RIGHT: u32 = 0x27;
const VK_F5: u32 = 0x74;
const VK_F6: u32 = 0x75;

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
            0x54 => Some(Hotkey::NewTab),         // T
            0x4E => Some(Hotkey::NewWindow),      // N
            0x57 => Some(Hotkey::CloseTab),       // W
            0x4C => Some(Hotkey::FocusOmnibox),   // L
            0x52 => Some(Hotkey::Reload),         // R
            0x59 | 0x48 => Some(Hotkey::History), // Y, H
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
            _ => None,
        };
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
        assert_eq!(from_key(VK_LEFT, false, false, true), Some(Hotkey::Back));
        assert_eq!(
            from_key(VK_F6, false, false, false),
            Some(Hotkey::FocusOmnibox)
        );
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
