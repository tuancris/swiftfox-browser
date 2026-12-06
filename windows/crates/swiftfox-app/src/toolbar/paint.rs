//! Drawing the toolbar with GDI. Called from WM_PAINT into an off-screen bitmap.

use super::gdi::{self, glyph, Fonts, Icon, Palette};
use super::layout::{Hit, Layout};
use super::model::{Model, Row, RowKind};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{DT_END_ELLIPSIS, DT_LEFT, DT_SINGLELINE, DT_VCENTER, HDC};

pub struct Visual<'a> {
    pub hover: Hit,
    pub pressed: Hit,
    pub omnibox_focused: bool,
    pub step: u32,
    pub app_icon: Option<&'a Icon>,
}

const LABEL: windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT =
    windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(
        DT_LEFT.0 | DT_VCENTER.0 | DT_SINGLELINE.0 | DT_END_ELLIPSIS.0,
    );

fn inset(r: RECT, dx: i32, dy: i32) -> RECT {
    RECT {
        left: r.left + dx,
        top: r.top + dy,
        right: r.right - dx,
        bottom: r.bottom - dy,
    }
}

pub fn chrome(dc: HDC, l: &Layout, m: &Model, p: &Palette, f: &Fonts, v: &Visual) {
    let px = |x: f64| (x * l.scale).round() as i32;

    // Tab strip background.
    gdi::fill(dc, l.strip, p.strip);
    let active_index = m.tabs.iter().position(|t| Some(t.id) == m.active);
    for (index, (tab, r)) in m.tabs.iter().zip(&l.tabs).enumerate() {
        let active = Some(index) == active_index;
        let hovered = matches!(v.hover, Hit::Tab(i) | Hit::TabClose(i) if i == index);
        if active {
            // Extend past the strip so the rounded bottom hides under the toolbar row.
            let shape = RECT {
                bottom: r.tab.bottom + px(10.0),
                ..r.tab
            };
            gdi::round(dc, shape, px(8.0), p.tab_active, None);
        } else if hovered {
            let shape = RECT {
                left: r.tab.left + px(2.0),
                right: r.tab.right - px(2.0),
                top: r.tab.top + px(1.0),
                bottom: r.tab.bottom - px(4.0),
            };
            gdi::round(dc, shape, px(8.0), p.strip_hover, None);
        } else {
            let next_active = Some(index + 1) == active_index;
            let next_hovered = matches!(v.hover, Hit::Tab(i) | Hit::TabClose(i) if i == index + 1);
            if index + 1 < m.tabs.len() && !next_active && !next_hovered {
                let x = r.tab.right;
                gdi::line(
                    dc,
                    (x, r.tab.top + px(9.0)),
                    (x, r.tab.bottom - px(9.0)),
                    p.separator,
                    1,
                );
            }
        }

        // Favicon, spinner or fallback glyph.
        let alpha = if tab.sleeping { 120 } else { 255 };
        if tab.loading {
            gdi::spinner(
                dc,
                inset(r.icon, px(1.0), px(1.0)),
                v.step,
                p.accent,
                px(2.0).max(1),
            );
        } else if let Some(icon) = tab.icon.as_deref() {
            icon.draw(
                dc,
                r.icon.left,
                r.icon.top,
                r.icon.right - r.icon.left,
                alpha,
            );
        } else if tab.url.starts_with("swiftfox:") || tab.url.is_empty() {
            if let Some(icon) = v.app_icon {
                icon.draw(
                    dc,
                    r.icon.left,
                    r.icon.top,
                    r.icon.right - r.icon.left,
                    alpha,
                );
            }
        } else {
            gdi::icon(dc, glyph::GLOBE, r.icon, f.icons_small, p.muted);
        }

        if r.title.right - r.title.left > px(12.0) {
            let title = tab_title(tab.title.as_str(), &tab.url, tab.loading);
            let color = if tab.sleeping { p.muted } else { p.text };
            gdi::text(dc, &title, r.title, f.tab, color, LABEL);
        }

        if let Some(close) = r.close {
            if v.hover == Hit::TabClose(index) {
                let fill = if v.pressed == Hit::TabClose(index) {
                    p.pressed
                } else {
                    p.strip_button_hover
                };
                gdi::round(dc, close, (close.right - close.left) / 2, fill, None);
            }
            if active || hovered {
                gdi::icon(dc, glyph::CLOSE, close, f.icons_small, p.text);
            }
        }
    }

    // New tab "+".
    if v.hover == Hit::NewTab {
        let r = l.new_tab;
        gdi::round(dc, r, (r.right - r.left) / 2, p.strip_button_hover, None);
    }
    gdi::icon(dc, glyph::ADD, l.new_tab, f.icons_small, p.text);

    // Caption buttons.
    for (r, hit, ch) in [
        (l.minimize, Hit::Minimize, glyph::MINIMIZE),
        (
            l.maximize,
            Hit::Maximize,
            if m.maximized {
                glyph::RESTORE
            } else {
                glyph::MAXIMIZE
            },
        ),
        (l.close, Hit::Close, glyph::CLOSE),
    ] {
        let mut color = p.text;
        if v.hover == hit {
            if hit == Hit::Close {
                gdi::fill(dc, r, p.close_hover);
                color = gdi::rgb(255, 255, 255);
            } else {
                gdi::fill(dc, r, p.strip_button_hover);
            }
        }
        gdi::icon(dc, ch, r, f.icons_small, color);
    }

    // Navigation row.
    gdi::fill(dc, l.row, p.toolbar);
    let button = |r: RECT, hit: Hit, ch: char, enabled: bool| {
        if enabled && v.hover == hit {
            let fill = if v.pressed == hit { p.pressed } else { p.hover };
            gdi::round(dc, r, (r.right - r.left) / 2, fill, None);
        }
        let color = if enabled { p.text } else { p.disabled };
        gdi::icon(dc, ch, r, f.icons, color);
    };
    button(l.back, Hit::Back, glyph::BACK, m.can_back);
    button(l.forward, Hit::Forward, glyph::FORWARD, m.can_forward);
    button(
        l.reload,
        Hit::Reload,
        if m.loading {
            glyph::STOP
        } else {
            glyph::RELOAD
        },
        !m.start_page,
    );
    button(l.home, Hit::Home, glyph::HOME, true);
    button(l.menu, Hit::Menu, glyph::MORE, true);

    // Omnibox pill. The edit control paints the text on top.
    let radius = (l.omnibox.bottom - l.omnibox.top) / 2;
    if v.omnibox_focused {
        gdi::round(dc, l.omnibox, radius, p.omnibox_focus, Some(p.accent));
    } else {
        // No hover tint: the edit control inside would not match it.
        gdi::round(dc, l.omnibox, radius, p.omnibox, None);
    }
    if v.hover == Hit::Site && !v.omnibox_focused {
        gdi::round(
            dc,
            l.site,
            (l.site.right - l.site.left) / 2,
            p.pressed,
            None,
        );
    }
    let site_glyph = site_glyph(m, v.omnibox_focused);
    match site_glyph {
        Some((ch, secure)) => {
            let color = if secure { p.secure } else { p.muted };
            gdi::icon(dc, ch, l.site, f.icons_small, color);
        }
        None => {
            if let Some(icon) = v.app_icon {
                let size = px(16.0);
                let x = (l.site.left + l.site.right - size) / 2;
                let y = (l.site.top + l.site.bottom - size) / 2;
                icon.draw(dc, x, y, size, 255);
            }
        }
    }
    if let Some(star) = l.star {
        if v.hover == Hit::Star {
            gdi::round(dc, star, (star.right - star.left) / 2, p.pressed, None);
        }
        let (ch, color) = if m.bookmarked {
            (glyph::STAR_FILLED, p.accent)
        } else {
            (glyph::STAR, p.muted)
        };
        gdi::icon(dc, ch, star, f.icons, color);
    }

    // Page load progress along the bottom of the row.
    if m.loading && !m.start_page {
        let t = f64::from(v.step) / 30.0;
        let fraction = 0.15 + 0.75 * (1.0 - (-t).exp());
        let h = px(2.0).max(2);
        let bar = RECT {
            left: 0,
            top: l.row.bottom - h,
            right: (f64::from(l.width) * fraction) as i32,
            bottom: l.row.bottom,
        };
        gdi::fill(dc, bar, p.accent);
    }

    // Bookmarks bar.
    if let Some(bar) = l.bookmarks {
        gdi::fill(dc, bar, p.toolbar);
        if m.bookmarks.is_empty() {
            let hint = RECT {
                left: bar.left + px(14.0),
                ..bar
            };
            gdi::text(
                dc,
                "For quick access, add bookmarks with the star in the address bar.",
                hint,
                f.small,
                p.muted,
                LABEL,
            );
        }
        for (index, (r, (title, url))) in
            l.bookmark_items.iter().zip(m.bookmarks.iter()).enumerate()
        {
            if v.hover == Hit::Bookmark(index) {
                let fill = if v.pressed == Hit::Bookmark(index) {
                    p.pressed
                } else {
                    p.hover
                };
                gdi::round(dc, *r, px(12.0), fill, None);
            }
            let label = if title.trim().is_empty() { url } else { title };
            let text_rect = inset(*r, px(10.0), 0);
            gdi::text(dc, label, text_rect, f.small, p.text, LABEL);
        }
    }

    // Divider between the toolbar and the page.
    let y = l.chrome_bottom - 1;
    gdi::line(dc, (0, y), (l.width, y), p.border, 1);
}

/// The built-in New Tab page below the toolbar.
pub fn start_page(dc: HDC, l: &Layout, p: &Palette, f: &Fonts, v: &Visual, incognito: bool) {
    let page = RECT {
        left: 0,
        top: l.chrome_bottom,
        right: l.width,
        bottom: l.height,
    };
    gdi::fill(dc, page, p.page);
    let px = |x: f64| (x * l.scale).round() as i32;
    if let (Some(logo), Some(icon)) = (l.start_logo, v.app_icon) {
        icon.draw(dc, logo.left, logo.top, logo.right - logo.left, 255);
    }
    if let Some(search) = l.start_search {
        let radius = (search.bottom - search.top) / 2;
        let fill = if v.hover == Hit::StartSearch {
            p.hover
        } else {
            p.omnibox
        };
        gdi::round(dc, search, radius, fill, None);
        let icon = RECT {
            left: search.left + px(14.0),
            right: search.left + px(44.0),
            ..search
        };
        gdi::icon(dc, glyph::SEARCH, icon, f.icons, p.muted);
        let text = RECT {
            left: icon.right + px(4.0),
            right: search.right - px(20.0),
            ..search
        };
        gdi::text(
            dc,
            "Search Google or type a URL",
            text,
            f.omnibox,
            p.muted,
            LABEL,
        );
        if incognito {
            let note = RECT {
                top: search.bottom + px(28.0),
                bottom: search.bottom + px(60.0),
                ..search
            };
            gdi::text(
                dc,
                "Incognito: pages you view here are not saved to history.",
                note,
                f.small,
                p.muted,
                windows::Win32::Graphics::Gdi::DT_CENTER
                    | windows::Win32::Graphics::Gdi::DT_SINGLELINE
                    | windows::Win32::Graphics::Gdi::DT_VCENTER,
            );
        }
    }
}

/// The omnibox dropdown.
pub struct Dropdown<'a> {
    pub rows: &'a [Row],
    pub selected: Option<usize>,
    pub hover: Option<usize>,
}

pub fn suggestions(dc: HDC, size: (i32, i32), scale: f64, list: &Dropdown, p: &Palette, f: &Fonts) {
    let px = |x: f64| (x * scale).round() as i32;
    let all = RECT {
        left: 0,
        top: 0,
        right: size.0,
        bottom: size.1,
    };
    gdi::fill(dc, all, p.popup);
    let row_h = px(ROW_HEIGHT);
    for (index, row) in list.rows.iter().enumerate() {
        let top = px(4.0) + index as i32 * row_h;
        let r = RECT {
            left: 0,
            top,
            right: size.0,
            bottom: top + row_h,
        };
        if list.selected == Some(index) || list.hover == Some(index) {
            gdi::fill(dc, r, p.popup_selected);
        }
        let ch = match row.kind {
            RowKind::Search => glyph::SEARCH,
            RowKind::Url => glyph::GLOBE,
            RowKind::History => glyph::HISTORY,
            RowKind::Bookmark => glyph::STAR,
        };
        let icon = RECT {
            left: px(12.0),
            right: px(40.0),
            ..r
        };
        gdi::icon(dc, ch, icon, f.icons_small, p.muted);
        let text = RECT {
            left: icon.right + px(4.0),
            right: size.0 - px(16.0),
            ..r
        };
        let (main, detail) = match row.kind {
            RowKind::Search => (row.title.clone(), " – Google Search".to_owned()),
            RowKind::Url => (row.title.clone(), String::new()),
            _ => (row.title.clone(), format!(" – {}", row.target)),
        };
        let main_w = gdi::text_width(dc, &main, f.omnibox).min((text.right - text.left) * 2 / 3);
        let main_rect = RECT {
            right: text.left + main_w,
            ..text
        };
        gdi::text(dc, &main, main_rect, f.omnibox, p.text, LABEL);
        if !detail.is_empty() {
            let detail_rect = RECT {
                left: main_rect.right,
                ..text
            };
            let color = if row.kind == RowKind::Search {
                p.muted
            } else {
                p.accent
            };
            gdi::text(dc, &detail, detail_rect, f.small, color, LABEL);
        }
    }
    // Border.
    let edge = p.border;
    gdi::line(dc, (0, 0), (size.0 - 1, 0), edge, 1);
    gdi::line(dc, (size.0 - 1, 0), (size.0 - 1, size.1 - 1), edge, 1);
    gdi::line(dc, (size.0 - 1, size.1 - 1), (0, size.1 - 1), edge, 1);
    gdi::line(dc, (0, size.1 - 1), (0, 0), edge, 1);
}

pub const ROW_HEIGHT: f64 = 32.0;

pub fn suggestions_height(scale: f64, rows: usize) -> i32 {
    ((ROW_HEIGHT * rows as f64 + 8.0) * scale).round() as i32
}

pub fn row_at(scale: f64, y: i32, rows: usize) -> Option<usize> {
    let top = (4.0 * scale).round() as i32;
    let h = (ROW_HEIGHT * scale).round() as i32;
    if y < top || h <= 0 {
        return None;
    }
    let index = ((y - top) / h) as usize;
    (index < rows).then_some(index)
}

fn tab_title(title: &str, url: &str, loading: bool) -> String {
    if !title.trim().is_empty() {
        return title.to_owned();
    }
    if url == "swiftfox://newtab" || url.is_empty() {
        return "New Tab".into();
    }
    if loading {
        return "Loading…".into();
    }
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_else(|| url.to_owned())
}

/// `None` means "draw the SwiftFox mark" (internal pages).
fn site_glyph(m: &Model, focused: bool) -> Option<(char, bool)> {
    if m.start_page || focused {
        return Some((glyph::SEARCH, false));
    }
    if m.url.starts_with("swiftfox:") {
        return None;
    }
    if m.url.starts_with("https://") {
        Some((glyph::LOCK, false))
    } else {
        Some((glyph::INFO, false))
    }
}
