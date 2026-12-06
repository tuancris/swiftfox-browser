//! Where everything sits in the toolbar, and what a point hits.
//! Pure geometry so it can be unit-tested without a window.

use super::model::Model;
use windows::Win32::Foundation::RECT;

/// Logical (96 DPI) sizes. The bookmarks bar height comes from swiftfox-core.
pub const STRIP_HEIGHT: f64 = 38.0;
pub const ROW_HEIGHT: f64 = swiftfox_core::constants::CHROME_HEIGHT_BASE - STRIP_HEIGHT;
pub const BOOKMARKS_HEIGHT: f64 = swiftfox_core::constants::BOOKMARK_BAR_HEIGHT;
const CAPTION_BUTTON: f64 = 46.0;
const NAV_BUTTON: f64 = 32.0;
const TAB_MAX: f64 = 240.0;
const TAB_MIN: f64 = 44.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Tab(usize),
    TabClose(usize),
    NewTab,
    Minimize,
    Maximize,
    Close,
    Back,
    Forward,
    Reload,
    Home,
    Site,
    Star,
    Menu,
    /// The omnibox pill outside the edit control.
    Omnibox,
    Bookmark(usize),
    StartSearch,
    /// Empty tab strip: drags the window, double-click maximizes.
    Drag,
    Nothing,
}

#[derive(Debug, Clone, Default)]
pub struct TabRects {
    pub tab: RECT,
    pub icon: RECT,
    pub title: RECT,
    pub close: Option<RECT>,
}

#[derive(Debug, Clone, Default)]
pub struct Layout {
    pub scale: f64,
    pub width: i32,
    pub height: i32,
    pub strip: RECT,
    pub row: RECT,
    pub bookmarks: Option<RECT>,
    /// Bottom edge of the toolbar. The page starts here.
    pub chrome_bottom: i32,
    pub tabs: Vec<TabRects>,
    pub new_tab: RECT,
    pub minimize: RECT,
    pub maximize: RECT,
    pub close: RECT,
    pub back: RECT,
    pub forward: RECT,
    pub reload: RECT,
    pub home: RECT,
    pub menu: RECT,
    pub omnibox: RECT,
    pub site: RECT,
    pub star: Option<RECT>,
    pub edit: RECT,
    pub bookmark_items: Vec<RECT>,
    pub start_logo: Option<RECT>,
    pub start_search: Option<RECT>,
}

pub fn chrome_height(scale: f64, bookmarks: bool) -> i32 {
    let logical = STRIP_HEIGHT + ROW_HEIGHT + if bookmarks { BOOKMARKS_HEIGHT } else { 0.0 };
    (logical * scale).round() as i32
}

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

pub fn contains(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

/// `measure` returns the pixel width of a bookmark title in the toolbar font.
/// `edit_height` is the line height of the omnibox font.
pub fn compute(
    width: i32,
    height: i32,
    scale: f64,
    model: &Model,
    edit_height: i32,
    measure: impl Fn(&str) -> i32,
) -> Layout {
    let px = |v: f64| (v * scale).round() as i32;
    let strip_h = px(STRIP_HEIGHT);
    let row_h = px(ROW_HEIGHT);
    let strip = rect(0, 0, width, strip_h);
    let row = rect(0, strip_h, width, strip_h + row_h);

    // Caption buttons, flush with the top-right corner.
    let cap = px(CAPTION_BUTTON);
    let close = rect(width - cap, 0, width, strip_h);
    let maximize = rect(close.left - cap, 0, close.left, strip_h);
    let minimize = rect(maximize.left - cap, 0, maximize.left, strip_h);

    // Tabs share what is left, Chrome style: wide when few, narrow when many.
    let tab_top = px(6.0);
    let left = px(8.0);
    let new_tab_w = px(36.0);
    let drag_gap = px(32.0);
    let room = (minimize.left - left - new_tab_w - drag_gap).max(0);
    let count = model.tabs.len().max(1) as i32;
    let tab_w = (room / count).clamp(px(TAB_MIN), px(TAB_MAX));
    let mut tabs = Vec::with_capacity(model.tabs.len());
    for (index, tab) in model.tabs.iter().enumerate() {
        let x = left + index as i32 * tab_w;
        let r = rect(x, tab_top, x + tab_w, strip_h);
        let active = model.active == Some(tab.id);
        let icon_size = px(16.0);
        let narrow = tab_w < px(84.0);
        let icon_left = if narrow && !active {
            x + (tab_w - icon_size) / 2
        } else {
            x + px(12.0)
        };
        let mid = (r.top + r.bottom) / 2;
        let icon = rect(
            icon_left,
            mid - icon_size / 2,
            icon_left + icon_size,
            mid - icon_size / 2 + icon_size,
        );
        let close_size = px(20.0);
        let close = (!narrow || active).then(|| {
            let right = r.right - px(8.0);
            rect(
                right - close_size,
                mid - close_size / 2,
                right,
                mid - close_size / 2 + close_size,
            )
        });
        let title_right = close.map_or(r.right - px(8.0), |c| c.left - px(4.0));
        let title = rect(
            icon.right + px(8.0),
            r.top,
            title_right.max(icon.right),
            r.bottom,
        );
        tabs.push(TabRects {
            tab: r,
            icon,
            title,
            close,
        });
    }
    let after_tabs = left + model.tabs.len() as i32 * tab_w;
    let plus = px(28.0);
    let new_tab_left = (after_tabs + px(4.0)).min(minimize.left - drag_gap - plus);
    let plus_top = tab_top + (strip_h - tab_top - plus) / 2;
    let new_tab = rect(new_tab_left, plus_top, new_tab_left + plus, plus_top + plus);

    // Navigation row.
    let nav = px(NAV_BUTTON);
    let nav_top = row.top + (row_h - nav) / 2;
    let button = |x: i32| rect(x, nav_top, x + nav, nav_top + nav);
    let gap = px(4.0);
    let back = button(px(8.0));
    let forward = button(back.right + gap);
    let reload = button(forward.right + gap);
    let home = button(reload.right + gap);
    let menu = button(width - px(8.0) - nav);
    let pill_h = px(34.0);
    let pill_top = row.top + (row_h - pill_h) / 2;
    let omnibox = rect(
        home.right + px(8.0),
        pill_top,
        (menu.left - px(8.0)).max(home.right + px(8.0)),
        pill_top + pill_h,
    );
    let icon_box = px(28.0);
    let icon_top = pill_top + (pill_h - icon_box) / 2;
    let site = rect(
        omnibox.left + px(4.0),
        icon_top,
        omnibox.left + px(4.0) + icon_box,
        icon_top + icon_box,
    );
    let star = model.can_bookmark.then(|| {
        rect(
            omnibox.right - px(4.0) - icon_box,
            icon_top,
            omnibox.right - px(4.0),
            icon_top + icon_box,
        )
    });
    let edit_right = star.map_or(omnibox.right - px(14.0), |s| s.left - px(4.0));
    let edit_top = pill_top + (pill_h - edit_height) / 2;
    let edit = rect(
        site.right + px(6.0),
        edit_top,
        edit_right.max(site.right + px(6.0)),
        edit_top + edit_height,
    );

    // Bookmarks bar.
    let mut chrome_bottom = row.bottom;
    let mut bookmark_items = Vec::new();
    let bookmarks = model.bookmarks_visible.then(|| {
        let bar = rect(0, row.bottom, width, row.bottom + px(BOOKMARKS_HEIGHT));
        chrome_bottom = bar.bottom;
        let item_h = px(24.0);
        let top = bar.top + (bar.bottom - bar.top - item_h) / 2;
        let mut x = px(8.0);
        for (title, url) in model.bookmarks.iter() {
            let label = if title.trim().is_empty() { url } else { title };
            let w = (measure(label) + px(20.0)).min(px(200.0));
            if x + w > width - px(8.0) {
                break;
            }
            bookmark_items.push(rect(x, top, x + w, top + item_h));
            x += w + px(2.0);
        }
        bar
    });

    // New Tab page: the toolbar window grows over the whole client area.
    let (start_logo, start_search) = if model.start_page {
        let free = (height - chrome_bottom).max(0);
        let logo = px(88.0);
        let top = chrome_bottom + (free as f64 * 0.2).max(px(40.0) as f64) as i32;
        let cx = width / 2;
        let logo_rect = rect(cx - logo / 2, top, cx - logo / 2 + logo, top + logo);
        let search_w = px(584.0).min(width - px(48.0)).max(px(120.0));
        let search_top = logo_rect.bottom + px(32.0);
        let search = rect(
            cx - search_w / 2,
            search_top,
            cx - search_w / 2 + search_w,
            search_top + px(48.0),
        );
        (Some(logo_rect), Some(search))
    } else {
        (None, None)
    };

    Layout {
        scale,
        width,
        height,
        strip,
        row,
        bookmarks,
        chrome_bottom,
        tabs,
        new_tab,
        minimize,
        maximize,
        close,
        back,
        forward,
        reload,
        home,
        menu,
        omnibox,
        site,
        star,
        edit,
        bookmark_items,
        start_logo,
        start_search,
    }
}

impl Layout {
    pub fn hit(&self, x: i32, y: i32) -> Hit {
        if contains(&self.strip, x, y) {
            for (r, hit) in [
                (self.close, Hit::Close),
                (self.maximize, Hit::Maximize),
                (self.minimize, Hit::Minimize),
                (self.new_tab, Hit::NewTab),
            ] {
                if contains(&r, x, y) {
                    return hit;
                }
            }
            for (index, tab) in self.tabs.iter().enumerate() {
                if contains(&tab.tab, x, y) {
                    if tab.close.is_some_and(|c| contains(&c, x, y)) {
                        return Hit::TabClose(index);
                    }
                    return Hit::Tab(index);
                }
            }
            return Hit::Drag;
        }
        if contains(&self.row, x, y) {
            for (r, hit) in [
                (self.back, Hit::Back),
                (self.forward, Hit::Forward),
                (self.reload, Hit::Reload),
                (self.home, Hit::Home),
                (self.menu, Hit::Menu),
                (self.site, Hit::Site),
            ] {
                if contains(&r, x, y) {
                    return hit;
                }
            }
            if self.star.is_some_and(|s| contains(&s, x, y)) {
                return Hit::Star;
            }
            if contains(&self.omnibox, x, y) {
                return Hit::Omnibox;
            }
            return Hit::Nothing;
        }
        if let Some(index) = self.bookmark_items.iter().position(|r| contains(r, x, y)) {
            return Hit::Bookmark(index);
        }
        if self.start_search.is_some_and(|r| contains(&r, x, y)) {
            return Hit::StartSearch;
        }
        Hit::Nothing
    }

    /// The region that changes when tabs load or the hover moves.
    pub fn chrome_rect(&self) -> RECT {
        rect(0, 0, self.width, self.chrome_bottom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::toolbar::model::TabView;
    use uuid::Uuid;

    fn model(tabs: usize) -> Model {
        let tabs: Vec<_> = (0..tabs)
            .map(|i| TabView {
                id: Uuid::new_v4(),
                title: format!("Tab {i}"),
                url: "https://example.com".into(),
                loading: false,
                sleeping: false,
                keep_awake: false,
                icon: None,
            })
            .collect();
        Model {
            active: tabs.first().map(|t| t.id),
            tabs,
            can_bookmark: true,
            ..Default::default()
        }
    }

    fn layout(model: &Model, width: i32, scale: f64) -> Layout {
        compute(width, 800, scale, model, 20, |s| s.len() as i32 * 7)
    }

    #[test]
    fn caption_buttons_sit_in_the_top_right_corner() {
        let l = layout(&model(1), 1200, 1.0);
        assert_eq!(l.hit(1200 - 23, 20), Hit::Close);
        assert_eq!(l.hit(1200 - 69, 20), Hit::Maximize);
        assert_eq!(l.hit(1200 - 115, 20), Hit::Minimize);
    }

    #[test]
    fn tabs_shrink_but_never_cover_the_caption_buttons() {
        let m = model(40);
        let l = layout(&m, 1200, 1.0);
        assert!(l.tabs.windows(2).all(|w| w[0].tab.right <= w[1].tab.left));
        assert!(l.new_tab.right <= l.minimize.left);
        assert_eq!(l.tabs[0].tab.right - l.tabs[0].tab.left, TAB_MIN as i32);
    }

    #[test]
    fn hits_tabs_close_buttons_and_drag_area() {
        let l = layout(&model(2), 1200, 1.0);
        let tab = &l.tabs[1];
        assert_eq!(l.hit(tab.tab.left + 30, 20), Hit::Tab(1));
        let close = tab.close.unwrap();
        assert_eq!(l.hit(close.left + 2, close.top + 2), Hit::TabClose(1));
        assert_eq!(l.hit(l.new_tab.right + 40, 20), Hit::Drag);
        assert_eq!(l.hit(l.back.left + 4, l.back.top + 4), Hit::Back);
        assert_eq!(l.hit(l.site.left + 2, l.site.top + 2), Hit::Site);
        assert_eq!(l.hit(l.edit.left - 1, l.edit.top + 4), Hit::Omnibox);
    }

    #[test]
    fn scales_with_dpi() {
        let m = model(1);
        let normal = layout(&m, 1200, 1.0);
        let big = layout(&m, 2400, 2.0);
        assert_eq!(big.chrome_bottom, normal.chrome_bottom * 2);
        assert_eq!(normal.chrome_bottom, chrome_height(1.0, false));
    }

    #[test]
    fn bookmarks_bar_and_start_page() {
        let mut m = model(1);
        m.bookmarks_visible = true;
        m.start_page = true;
        m.bookmarks = [("Rust".into(), "https://www.rust-lang.org".into())].into();
        let l = layout(&m, 1200, 1.0);
        assert_eq!(l.chrome_bottom, chrome_height(1.0, true));
        let item = l.bookmark_items[0];
        assert_eq!(l.hit(item.left + 2, item.top + 2), Hit::Bookmark(0));
        let search = l.start_search.unwrap();
        assert!(search.top > l.chrome_bottom);
        assert_eq!(l.hit(search.left + 10, search.top + 10), Hit::StartSearch);
    }
}
