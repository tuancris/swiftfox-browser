//! What the native toolbar shows, and what it asks the browser to do.

use super::gdi::Icon;
use crate::hotkeys::Hotkey;
use std::rc::Rc;
use uuid::Uuid;

/// A request from the toolbar to the browser. Sent through the event loop, so
/// the toolbar never touches browser state from inside a window procedure.
#[derive(Debug, Clone)]
pub enum Command {
    SelectTab(Uuid),
    CloseTab(Uuid),
    DuplicateTab(Uuid),
    SleepTab(Uuid),
    KeepAwake(Uuid),
    NewTab,
    Back,
    Forward,
    Reload,
    Home,
    ToggleBookmark,
    /// Omnibox input or a bookmark URL. The browser resolves search terms.
    Navigate(String),
    Suggest(String),
    Menu(MenuAction),
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Hotkey(Hotkey),
    /// Escape in the omnibox: hand the keyboard back to the page.
    FocusPage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAction {
    NewTab,
    ReopenTab,
    NewWindow,
    Incognito,
    History,
    Bookmarks,
    Passwords,
    Downloads,
    Find,
    DevTools,
    CopyPageLink,
    CopyCleanLink,
    SleepBackgroundTabs,
    Print,
    ClearHistory,
    ToggleBookmarksBar,
    About,
    Exit,
}

#[derive(Clone)]
pub struct TabView {
    pub id: Uuid,
    pub title: String,
    pub url: String,
    pub loading: bool,
    pub sleeping: bool,
    pub keep_awake: bool,
    pub icon: Option<Rc<Icon>>,
}

#[derive(Clone, Default)]
pub struct Model {
    pub tabs: Vec<TabView>,
    pub active: Option<Uuid>,
    /// Address of the active tab, as typed into the omnibox.
    pub url: String,
    pub loading: bool,
    pub can_back: bool,
    pub can_forward: bool,
    pub can_bookmark: bool,
    pub bookmarked: bool,
    /// (title, url)
    pub bookmarks: Rc<[(String, String)]>,
    pub bookmarks_visible: bool,
    pub bookmarks_pinned: bool,
    pub zoom: f64,
    pub incognito: bool,
    /// The active tab is the built-in New Tab page, drawn by the toolbar itself.
    pub start_page: bool,
    pub maximized: bool,
}

impl Model {
    pub fn any_loading(&self) -> bool {
        self.tabs.iter().any(|tab| tab.loading)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    Search,
    Url,
    History,
    Bookmark,
}

/// One line in the omnibox dropdown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub kind: RowKind,
    pub title: String,
    /// What gets navigated to. For `Search` rows this is the raw query.
    pub target: String,
}

/// The typed text always comes first (search or go to), then history and bookmarks.
pub fn suggestion_rows(query: &str, found: Vec<(String, String, &'static str)>) -> Vec<Row> {
    let query = query.trim();
    if query.is_empty() {
        return Vec::new();
    }
    let resolved = swiftfox_core::search::resolve_input(query);
    let first = if resolved.starts_with("https://www.google.com/search?") || resolved.is_empty() {
        Row {
            kind: RowKind::Search,
            title: query.to_owned(),
            target: query.to_owned(),
        }
    } else {
        Row {
            kind: RowKind::Url,
            title: resolved.clone(),
            target: resolved.clone(),
        }
    };
    let mut rows = vec![first];
    for (title, url, kind) in found {
        if url == resolved || rows.iter().any(|row| row.target == url) {
            continue;
        }
        rows.push(Row {
            kind: if kind == "bookmark" {
                RowKind::Bookmark
            } else {
                RowKind::History
            },
            title: if title.trim().is_empty() {
                url.clone()
            } else {
                title
            },
            target: url,
        });
    }
    rows.truncate(8);
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_text_comes_first() {
        let rows = suggestion_rows(
            "rust",
            vec![(
                "Rust".into(),
                "https://www.rust-lang.org/".into(),
                "history",
            )],
        );
        assert_eq!(rows[0].kind, RowKind::Search);
        assert_eq!(rows[0].target, "rust");
        assert_eq!(rows[1].kind, RowKind::History);
    }

    #[test]
    fn addresses_are_offered_as_go_to() {
        let rows = suggestion_rows(
            "example.com",
            vec![("Example".into(), "https://example.com".into(), "bookmark")],
        );
        assert_eq!(rows.len(), 1, "duplicate of the typed address is dropped");
        assert_eq!(rows[0].kind, RowKind::Url);
        assert_eq!(rows[0].target, "https://example.com");
    }

    #[test]
    fn empty_query_has_no_rows() {
        assert!(suggestion_rows("  ", Vec::new()).is_empty());
    }
}
