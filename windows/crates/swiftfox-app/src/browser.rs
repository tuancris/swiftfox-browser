use crate::frame;
pub use crate::hotkeys::Hotkey;
use crate::toolbar::gdi::Icon;
use crate::toolbar::{Command, MenuAction, Model, TabView, Toolbar};
use chrono::Local;
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};
use swiftfox_core::constants::HOME_URL;
use swiftfox_core::search::resolve_input;
use swiftfox_core::tab::Tab;
use swiftfox_storage::{Store, Suggestion};
use tao::dpi::{PhysicalPosition, PhysicalSize};
use tao::event_loop::{ControlFlow, EventLoopProxy};
use tao::window::Window;
use uuid::Uuid;
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;
use wry::dpi::{Position, Size};
use wry::WebViewExtWindows;
use wry::{Rect, WebView, WebViewBuilder};

const BOOKMARKS_PAGE: &str = "swiftfox://bookmarks";
const BOOKMARKS_PROTOCOL: &str = "swiftfox-bookmarks";
const BOOKMARKS_URL: &str = "swiftfox-bookmarks://local/";
const BOOKMARKS_WEBVIEW_URL: &str = "http://swiftfox-bookmarks.local/";
const START_PAGE: &str = "swiftfox://newtab";

#[derive(Debug, Clone)]
pub enum UserEvent {
    /// A click or key in the native toolbar.
    Command(Command),
    DispatchWake,
    #[cfg(test)]
    TestPulse,
    TitleChanged {
        id: Uuid,
        title: String,
    },
    UrlChanged {
        id: Uuid,
        url: String,
    },
    LoadingChanged {
        id: Uuid,
        loading: bool,
    },
    HistoryChanged,
    RemoveBookmark {
        tab: Uuid,
        url: String,
    },
    NavigationFinished {
        id: Uuid,
        page: Option<(String, String)>,
    },
    NewWindow {
        url: String,
    },
    Hotkey(Hotkey),
    FaviconChanged {
        id: Uuid,
        url: String,
        png: Vec<u8>,
    },
    Suggestions {
        request: u64,
        query: String,
        rows: Vec<Suggestion>,
    },
    SleepChecked {
        id: Uuid,
        generation: u64,
        allowed: bool,
    },
    Suspended {
        id: Uuid,
        generation: u64,
        success: bool,
    },
    /// Drop closed webviews after the tab strip has painted.
    Reap,
}

struct TabSurface {
    tab: Tab,
    webview: Option<WebView>,
    icon: Option<Rc<Icon>>,
    zoom: f64,
    internal: Option<(String, String)>,
    bookmarks_html: Option<Rc<RefCell<String>>>,
    left_at: Option<Instant>,
    keep_awake: bool,
    sleeping: bool,
    sleep_pending: bool,
    active_downloads: Rc<Cell<usize>>,
    activity_generation: u64,
    skip_restore_history: bool,
}

impl TabSurface {
    fn load(&self) -> Option<TabLoad> {
        let url = &self.tab.url;
        if url == START_PAGE {
            Some(TabLoad::Start)
        } else if let Some(html) = &self.bookmarks_html {
            Some(TabLoad::Bookmarks(html.borrow().clone()))
        } else if let Some((_, html)) = self.internal.as_ref().filter(|(name, _)| name == url) {
            Some(TabLoad::Html(html.clone()))
        } else if url == "about:blank" || valid_web_url(url) {
            Some(TabLoad::Url(url.clone()))
        } else {
            None
        }
    }
}

struct ClosedTab {
    url: String,
    load: TabLoad,
    title: String,
    zoom: f64,
    index: usize,
    keep_awake: bool,
}

pub struct Browser {
    window: *const Window,
    proxy: EventLoopProxy<UserEvent>,
    toolbar: Toolbar,
    tabs: HashMap<Uuid, TabSurface>,
    order: Vec<Uuid>,
    active: Option<Uuid>,
    closed_tabs: Vec<ClosedTab>,
    next_sleep_scan: Option<Instant>,
    system_sleep: crate::power::SleepMonitor,
    store: Store,
    suggestions: Option<crate::suggestions::Suggestions>,
    suggestion_request: u64,
    /// Chrome-like: bookmarks bar auto-shows on New Tab only.
    /// When true (Ctrl+Shift+B), force-show on every page.
    bookmarks_pinned: bool,
    applied_toolbar: Option<(u32, u32)>,
    applied_content: Option<(Uuid, u32, u32, u32)>,
    incognito: bool,
    /// Closed webviews, destroyed on the next turn so the click itself does not stall.
    graveyard: Vec<WebView>,
    reap_armed: bool,
    chrome_dirty: Cell<bool>,
    chrome_focus: Cell<bool>,
}

/// One folder means one WebView2 browser process, so Task Manager shows a single task.
fn shared_web_context(incognito: bool) -> wry::WebContext {
    let dir = dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("SwiftFox")
        .join(if incognito {
            "WebView2-Incognito"
        } else {
            "WebView2"
        });
    let _ = std::fs::create_dir_all(&dir);
    wry::WebContext::new(Some(dir))
}

impl Browser {
    pub fn new(
        window: &Window,
        proxy: EventLoopProxy<UserEvent>,
        incognito: bool,
    ) -> wry::Result<Self> {
        let toolbar = Toolbar::create(frame::hwnd(window), proxy.clone(), incognito)?;
        Ok(Self {
            window: window as *const Window,
            proxy,
            toolbar,
            tabs: HashMap::new(),
            order: Vec::new(),
            active: None,
            closed_tabs: Vec::new(),
            next_sleep_scan: None,
            system_sleep: crate::power::SleepMonitor::new(),
            store: Store::open(incognito),
            suggestions: None,
            suggestion_request: 0,
            bookmarks_pinned: false,
            applied_toolbar: None,
            applied_content: None,
            incognito,
            graveyard: Vec::new(),
            reap_armed: false,
            chrome_dirty: Cell::new(false),
            chrome_focus: Cell::new(false),
        })
    }

    pub(crate) fn window(&self) -> &Window {
        unsafe { &*self.window }
    }

    pub fn open_initial_tab(&mut self) {
        self.new_tab(None);
    }

    pub fn pump(&mut self, control_flow: &mut ControlFlow) {
        let now = Instant::now();
        if self.next_sleep_scan.is_some_and(|scan| scan <= now) {
            self.scan_background_tabs(now);
        }
        if self.chrome_dirty.replace(false) {
            self.flush_chrome_state(self.chrome_focus.replace(false));
        }
        if !matches!(control_flow, ControlFlow::ExitWithCode(_)) {
            *control_flow = self
                .next_sleep_scan
                .map_or(ControlFlow::Wait, ControlFlow::WaitUntil);
        }
    }

    fn is_new_tab_page(url: &str) -> bool {
        url == START_PAGE
    }

    fn active_url(&self) -> String {
        self.active
            .and_then(|id| self.tabs.get(&id))
            .map(|s| s.tab.url.clone())
            .unwrap_or_default()
    }

    /// Auto: show on NTP only. Pin (Ctrl+Shift+B): show everywhere.
    fn bookmarks_bar_visible(&self) -> bool {
        self.bookmarks_pinned || Self::is_new_tab_page(&self.active_url())
    }

    fn toolbar_height(&self) -> u32 {
        self.toolbar
            .chrome_height(self.bookmarks_bar_visible())
            .max(0) as u32
    }

    pub fn resize(&mut self) {
        self.toolbar.dismiss();
        // Re-measure even if the size is unchanged: the DPI may have changed.
        self.applied_toolbar = None;
        self.apply_layout();
        self.push_chrome_state();
    }

    /// The window moved or lost focus: close the omnibox dropdown.
    pub fn dismiss_popups(&mut self) {
        self.toolbar.dismiss();
    }

    /// The window was activated: give the keyboard to the page, or to the
    /// omnibox on the New Tab page.
    pub fn restore_focus(&mut self) {
        if self.toolbar.omnibox_focused() {
            return;
        }
        match self.active_page() {
            Some(page) => {
                let _ = page.focus();
            }
            None => self.toolbar.focus_omnibox(),
        }
    }

    fn active_page(&self) -> Option<&WebView> {
        self.active
            .and_then(|id| self.tabs.get(&id))
            .and_then(|tab| tab.webview.as_ref())
    }

    fn apply_layout(&mut self) {
        let Some(size) = frame::client_size(self.window()) else {
            return;
        };
        let page_top = self.toolbar_height().min(size.height);
        // The New Tab page is drawn by the toolbar, so it covers the whole client area.
        let toolbar_height = if Self::is_new_tab_page(&self.active_url()) {
            size.height
        } else {
            page_top
        };
        let toolbar = (size.width, toolbar_height);
        if self.applied_toolbar != Some(toolbar) {
            self.toolbar
                .set_bounds(size.width as i32, toolbar_height as i32);
            self.applied_toolbar = Some(toolbar);
        }

        if let Some(id) = self.active {
            let layout = (id, size.width, size.height, page_top);
            if self.applied_content != Some(layout)
                && self
                    .tabs
                    .get(&id)
                    .and_then(|tab| tab.webview.as_ref())
                    .is_some_and(|page| page.set_bounds(Self::content_rect(size, page_top)).is_ok())
            {
                self.applied_content = Some(layout);
            }
        }
    }

    fn content_rect(size: PhysicalSize<u32>, top: u32) -> Rect {
        Rect {
            position: Position::Physical(PhysicalPosition::new(0, top as i32)),
            size: Size::Physical(PhysicalSize::new(
                size.width,
                size.height.saturating_sub(top).max(1),
            )),
        }
    }

    pub fn handle_user_event(&mut self, event: UserEvent, control_flow: &mut ControlFlow) {
        match event {
            UserEvent::DispatchWake => {}
            #[cfg(test)]
            UserEvent::TestPulse => {}
            UserEvent::Command(command) => self.handle_command(command, control_flow),
            UserEvent::TitleChanged { id, title } => {
                if let Some(s) = self.tabs.get_mut(&id) {
                    s.tab.title = title;
                }
                self.push_chrome_state();
            }
            UserEvent::UrlChanged { id, url } => {
                self.note_url(id, url);
                if self.active == Some(id) {
                    // Enter/leave New Tab → show/hide bookmarks bar automatically
                    self.apply_layout();
                }
                self.push_chrome_state();
            }
            UserEvent::HistoryChanged => self.push_chrome_state(),
            UserEvent::RemoveBookmark { tab, url } => {
                if self.active == Some(tab)
                    && self
                        .tabs
                        .get(&tab)
                        .is_some_and(|page| page.bookmarks_html.is_some())
                {
                    if self.store.remove_bookmark(&url).is_ok() {
                        self.refresh_bookmarks_pages();
                    } else if let Some(page) =
                        self.tabs.get(&tab).and_then(|tab| tab.webview.as_ref())
                    {
                        let _ = page.evaluate_script(
                            "document.getElementById('bookmark-error').hidden = false",
                        );
                    }
                }
            }
            UserEvent::LoadingChanged { id, loading } => {
                if let Some(s) = self.tabs.get_mut(&id) {
                    s.tab.is_loading = loading;
                    if loading {
                        s.activity_generation = s.activity_generation.wrapping_add(1);
                        s.sleep_pending = false;
                    }
                }
                self.push_chrome_state();
            }
            UserEvent::NavigationFinished { id, page } => {
                if let Some(s) = self.tabs.get_mut(&id) {
                    s.tab.is_loading = false;
                    let is_restore = std::mem::take(&mut s.skip_restore_history);
                    if let Some((url, title)) = page {
                        if s.tab.url == url {
                            s.tab.title = title.clone();
                        }
                        if !s.tab.is_incognito
                            && !is_restore
                            && url != BOOKMARKS_WEBVIEW_URL
                            && valid_web_url(&url)
                        {
                            self.store.add_history(&title, &url);
                        }
                    }
                }
                if self.active == Some(id) {
                    self.apply_layout();
                }
                self.push_chrome_state();
            }
            UserEvent::NewWindow { url } => {
                self.new_tab(Some(url));
            }
            UserEvent::Hotkey(key) => self.handle_hotkey(key, control_flow),
            UserEvent::FaviconChanged { id, url, png } => {
                if let Some(s) = self.tabs.get_mut(&id) {
                    let fingerprint = favicon_fingerprint(&png);
                    if s.tab.url == url && s.tab.favicon != fingerprint {
                        s.tab.favicon = fingerprint;
                        s.icon = Icon::from_png(&png).map(Rc::new);
                        self.push_chrome_state();
                    }
                }
            }
            UserEvent::Suggestions {
                request,
                query,
                rows,
            } => {
                if request == self.suggestion_request {
                    self.send_suggestions(&query, rows);
                }
            }
            UserEvent::SleepChecked {
                id,
                generation,
                allowed,
            } => self.finish_sleep_check(id, generation, allowed),
            UserEvent::Suspended {
                id,
                generation,
                success,
            } => {
                if let Some(tab) = self.tabs.get_mut(&id) {
                    if tab.activity_generation == generation && self.active != Some(id) {
                        tab.sleeping = success;
                        tab.sleep_pending = false;
                        if success {
                            self.push_chrome_state();
                        }
                    } else if success {
                        if let Some(page) = &tab.webview {
                            wake_webview(page);
                        }
                    }
                }
            }
            UserEvent::Reap => {
                self.reap_armed = false;
                self.graveyard.clear();
            }
        }
    }

    fn handle_hotkey(&mut self, key: Hotkey, control_flow: &mut ControlFlow) {
        match key {
            Hotkey::NewTab => self.new_tab(None),
            Hotkey::NewWindow => self.handle_menu(MenuAction::NewWindow, control_flow),
            Hotkey::ToggleBookmarks => {
                self.handle_menu(MenuAction::ToggleBookmarksBar, control_flow)
            }
            Hotkey::CloseTab => self.close_active_tab(control_flow),
            Hotkey::ReopenTab => self.reopen_tab(),
            Hotkey::NextTab => self.cycle_tab(1),
            Hotkey::PrevTab => self.cycle_tab(-1),
            Hotkey::FocusOmnibox => self.focus_omnibox(),
            Hotkey::Reload => self.reload_active(),
            Hotkey::Back => self.go_back(),
            Hotkey::Forward => self.go_forward(),
            Hotkey::History => self.show_history_page(),
            Hotkey::Bookmarks => self.show_bookmarks_page(),
            Hotkey::Incognito => {
                if let Ok(exe) = std::env::current_exe() {
                    let _ = std::process::Command::new(exe).arg("--incognito").spawn();
                }
            }
        }
    }

    pub fn cycle_tab(&mut self, delta: isize) {
        if self.order.len() < 2 {
            return;
        }
        let current = self
            .active
            .and_then(|id| self.order.iter().position(|x| *x == id))
            .unwrap_or(0);
        let len = self.order.len() as isize;
        let next = (current as isize + delta).rem_euclid(len) as usize;
        let id = self.order[next];
        self.select_tab(id);
    }

    fn handle_command(&mut self, command: Command, control_flow: &mut ControlFlow) {
        match command {
            Command::Navigate(input) => self.navigate_active(&input),
            Command::Home => self.navigate_active(HOME_URL),
            Command::NewTab => self.new_tab(None),
            Command::DuplicateTab(id) => self.duplicate_tab(id),
            Command::CloseTab(id) => self.close_tab(id, control_flow),
            Command::SelectTab(id) => self.select_tab(id),
            Command::SleepTab(id) => self.check_sleep(id),
            Command::KeepAwake(id) => self.toggle_keep_awake(id),
            Command::Back => self.go_back(),
            Command::Forward => self.go_forward(),
            Command::Reload => self.reload_active(),
            Command::ToggleBookmark => self.toggle_bookmark(),
            Command::Suggest(query) => self.show_suggestions(&query),
            Command::ZoomIn => self.change_zoom(0.1),
            Command::ZoomOut => self.change_zoom(-0.1),
            Command::ZoomReset => self.set_zoom(1.0),
            Command::Menu(action) => self.handle_menu(action, control_flow),
            Command::Hotkey(key) => self.handle_hotkey(key, control_flow),
            Command::FocusPage => {
                if let Some(page) = self.active_page() {
                    let _ = page.focus();
                }
            }
        }
    }

    fn change_zoom(&mut self, delta: f64) {
        let current = self
            .active
            .and_then(|id| self.tabs.get(&id))
            .map_or(1.0, |s| s.zoom);
        self.set_zoom(((current + delta) * 10.0).round() / 10.0);
    }

    fn handle_menu(&mut self, action: MenuAction, control_flow: &mut ControlFlow) {
        match action {
            MenuAction::NewTab => self.new_tab(None),
            MenuAction::ReopenTab => self.reopen_tab(),
            MenuAction::NewWindow => {
                if let Ok(exe) = std::env::current_exe() {
                    let mut command = std::process::Command::new(exe);
                    if self.incognito {
                        command.arg("--incognito");
                    }
                    let _ = command.spawn();
                }
            }
            MenuAction::Incognito => {
                if let Ok(exe) = std::env::current_exe() {
                    let _ = std::process::Command::new(exe).arg("--incognito").spawn();
                }
            }
            MenuAction::History => self.show_history_page(),
            MenuAction::Bookmarks => self.show_bookmarks_page(),
            MenuAction::Print => {
                if let Some(page) = self.active_page() {
                    let _ = page.evaluate_script("window.print()");
                }
            }
            MenuAction::ClearHistory => {
                if !self
                    .toolbar
                    .confirm("Clear all SwiftFox browsing history on this PC?")
                {
                    return;
                }
                if self.store.clear_history().is_err() {
                    self.toolbar.alert("Could not clear SwiftFox history.");
                } else {
                    self.closed_tabs.clear();
                    self.cancel_suggestions();
                    self.suggestions = None;
                    self.send_suggestions("", Vec::new());
                    if self.active_url() == "swiftfox://history" {
                        self.show_history_page();
                    }
                }
            }
            MenuAction::ToggleBookmarksBar => {
                // Pin = always show (Chrome "Show bookmarks bar").
                // Unpin = auto mode (only on New Tab page).
                self.bookmarks_pinned = !self.bookmarks_pinned;
                self.apply_layout();
                self.push_chrome_state();
            }
            MenuAction::About => self.new_tab(Some("about:swiftfox".to_string())),
            MenuAction::Exit => {
                *control_flow = ControlFlow::Exit;
            }
        }
    }

    fn set_zoom(&mut self, zoom: f64) {
        let zoom = zoom.clamp(0.25, 5.0);
        let Some(id) = self.active else { return };
        if let Some(s) = self.tabs.get_mut(&id) {
            if s.webview
                .as_ref()
                .is_none_or(|page| page.zoom(zoom).is_ok())
            {
                s.zoom = zoom;
            }
        }
        self.push_chrome_state();
    }

    pub fn new_tab(&mut self, url: Option<String>) {
        let Some(raw) = url.as_deref() else {
            self.open_tab(START_PAGE.to_owned(), TabLoad::Start);
            return;
        };
        if raw == "about:swiftfox" || raw == "swiftfox://about" {
            self.open_html_tab("swiftfox://about", ABOUT_HTML);
            return;
        }
        let target = resolve_input(raw);
        if !target.is_empty() {
            self.open_tab(target.clone(), TabLoad::Url(target));
        }
    }

    fn open_html_tab(&mut self, display_url: &str, html: &str) {
        self.open_tab(display_url.to_owned(), TabLoad::Html(html.to_owned()));
    }

    fn duplicate_tab(&mut self, id: Uuid) {
        let Some(source) = self.tabs.get(&id) else {
            return;
        };
        let Some(index) = self.order.iter().position(|tab| *tab == id) else {
            return;
        };
        let Some(load) = source.load() else {
            return;
        };
        let url = source.tab.url.clone();
        let title = source.tab.title.clone();
        let favicon = source.tab.favicon.clone();
        let icon = source.icon.clone();
        let zoom = source.zoom;
        let copy = self.insert_tab(url, load, index + 1, zoom);
        if let Some(copy_tab) = self.tabs.get_mut(&copy) {
            copy_tab.tab.title = title;
            copy_tab.tab.favicon = favicon;
            copy_tab.icon = icon;
        }
        self.push_chrome_state();
    }

    fn open_tab(&mut self, display_url: String, load: TabLoad) {
        let id = self.insert_tab(display_url, load, self.order.len(), 1.0);
        self.select_tab(id);
    }

    fn insert_tab(&mut self, url: String, load: TabLoad, index: usize, zoom: f64) -> Uuid {
        let tab = Tab::new(url.clone(), self.incognito);
        let id = tab.id;
        let (internal, bookmarks_html) = match load {
            TabLoad::Html(html) => (Some((url, html)), None),
            TabLoad::Bookmarks(html) => (None, Some(Rc::new(RefCell::new(html)))),
            _ => (None, None),
        };
        self.order.insert(index, id);
        self.tabs.insert(
            id,
            TabSurface {
                tab,
                webview: None,
                icon: None,
                zoom,
                internal,
                bookmarks_html,
                left_at: None,
                keep_awake: false,
                sleeping: false,
                sleep_pending: false,
                active_downloads: Rc::new(Cell::new(0)),
                activity_generation: 0,
                skip_restore_history: false,
            },
        );
        id
    }

    fn ensure_page(&mut self, id: Uuid) -> bool {
        let Some(tab) = self.tabs.get(&id) else {
            return false;
        };
        if tab.webview.is_some() || tab.tab.url == START_PAGE {
            return true;
        }
        let Some(load) = tab.load() else {
            return false;
        };
        let page = match self.build_page_webview(
            id,
            tab.bookmarks_html.clone(),
            tab.active_downloads.clone(),
        ) {
            Ok(page) => page,
            Err(error) => {
                eprintln!("SwiftFox tab creation failed: {error}");
                self.toolbar
                    .alert("Could not open a tab. Check that the WebView2 Runtime is installed.");
                return false;
            }
        };
        let tab = self.tabs.get_mut(&id).expect("tab still exists");
        if tab.zoom != 1.0 {
            let _ = page.zoom(tab.zoom);
        }
        let result = match load {
            TabLoad::Url(url) => page.load_url(&url),
            TabLoad::Html(html) => page.load_html(&html),
            TabLoad::Bookmarks(_) => page.load_url(BOOKMARKS_WEBVIEW_URL),
            TabLoad::Start => return true,
        };
        if let Err(error) = result {
            eprintln!("SwiftFox tab navigation failed: {error}");
            return false;
        }
        tab.tab.is_loading = true;
        tab.webview = Some(page);
        true
    }

    fn build_page_webview(
        &self,
        tab_id: Uuid,
        bookmarks_html: Option<Rc<RefCell<String>>>,
        active_downloads: Rc<Cell<usize>>,
    ) -> wry::Result<WebView> {
        let size = frame::client_size(self.window()).unwrap_or_else(|| self.window().inner_size());
        let proxy = self.proxy.clone();
        let proxy3 = self.proxy.clone();

        let mut web_context = shared_web_context(self.incognito);
        let builder = WebViewBuilder::with_web_context(&mut web_context)
            .with_bounds(Self::content_rect(
                size,
                self.toolbar_height().min(size.height),
            ))
            .with_visible(false)
            .with_initialization_script_for_main_only(
                include_str!("../assets/tab-activity.js"),
                false,
            )
            .with_incognito(self.incognito)
            .with_background_color((255, 255, 255, 255))
            .with_devtools(cfg!(debug_assertions))
            .with_document_title_changed_handler(move |title| {
                let _ = proxy.send_event(UserEvent::TitleChanged { id: tab_id, title });
            })
            .with_new_window_req_handler(move |url| {
                if url::Url::parse(&url).is_ok_and(|url| matches!(url.scheme(), "http" | "https")) {
                    let _ = proxy3.send_event(UserEvent::NewWindow { url });
                }
                false
            });
        let is_bookmarks = bookmarks_html.is_some();
        let builder = if let Some(html) = bookmarks_html {
            let ipc = self.proxy.clone();
            let navigation = self.proxy.clone();
            builder
                .with_custom_protocol(BOOKMARKS_PROTOCOL.into(), move |_, request| {
                    let response = wry::http::Response::builder();
                    if request.uri() == BOOKMARKS_URL {
                        response
                            .header("Content-Type", "text/html; charset=utf-8")
                            .header("Content-Security-Policy", "default-src 'none'; img-src data:; script-src 'unsafe-inline'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'")
                            .header("Cache-Control", "no-store")
                            .body(std::borrow::Cow::Owned(html.borrow().as_bytes().to_vec()))
                            .expect("valid bookmarks response")
                    } else {
                        response.status(404).body(std::borrow::Cow::Borrowed(b"" as &[u8]))
                            .expect("valid bookmarks error response")
                    }
                })
                .with_navigation_handler(move |url| {
                    if url == BOOKMARKS_WEBVIEW_URL {
                        return true;
                    }
                    if valid_web_url(&url) {
                        let _ = navigation.send_event(UserEvent::NewWindow { url });
                    }
                    false
                })
                .with_ipc_handler(move |request| {
                    if request.uri() == BOOKMARKS_WEBVIEW_URL {
                        if let Ok(url) = serde_json::from_str::<String>(request.body()) {
                            if valid_web_url(&url) {
                                let _ = ipc.send_event(UserEvent::RemoveBookmark { tab: tab_id, url });
                            }
                        }
                    }
                })
        } else {
            builder
        };
        let webview = builder.build_as_child(self.window())?;
        verify_private_profile(&webview, self.incognito)?;
        let mut host = windows::Win32::Foundation::HWND::default();
        unsafe { webview.controller().ParentWindow(&mut host)? };
        crate::frame::install_page_background(host);
        let settings = unsafe { webview.controller().CoreWebView2()?.Settings()? };
        unsafe { settings.SetIsWebMessageEnabled(is_bookmarks)? };
        attach_shortcuts(&webview, self.proxy.clone());
        attach_favicon(&webview, tab_id, self.proxy.clone());
        attach_navigation(&webview, tab_id, self.proxy.clone());
        track_downloads(&webview, active_downloads);
        Ok(webview)
    }

    pub fn select_tab(&mut self, id: Uuid) {
        if self.active == Some(id) || !self.ensure_page(id) {
            return;
        }
        let previous = self.active.replace(id);
        if let Some(prev) = previous {
            if let Some(page) = self.tabs.get(&prev).and_then(|tab| tab.webview.as_ref()) {
                let _ = page.set_visible(false);
            }
            self.schedule_park(prev);
        }
        self.show_selected_tab();
    }

    fn show_selected_tab(&mut self) {
        self.chrome_focus.set(false);
        self.dismiss_overlay();
        // Entering or leaving the New Tab page changes the toolbar height.
        self.applied_toolbar = None;
        self.applied_content = None;
        self.apply_layout();
        let Some(tab) = self.active.and_then(|id| self.tabs.get_mut(&id)) else {
            return;
        };
        tab.activity_generation = tab.activity_generation.wrapping_add(1);
        tab.left_at = None;
        tab.sleeping = false;
        tab.sleep_pending = false;
        if let Some(page) = &tab.webview {
            wake_webview(page);
            show_page(page);
            let _ = page.focus();
        }
        let focus_address = tab.tab.url == START_PAGE;
        self.push_chrome_state_with_focus(focus_address);
    }

    fn dismiss_overlay(&mut self) {
        self.cancel_suggestions();
        self.toolbar.dismiss();
    }

    /// Chrome: closing the active tab lands on the tab to its right, otherwise the one on the left.
    fn neighbor_after_close(&self, pos: usize) -> Option<Uuid> {
        self.order
            .get(pos + 1)
            .copied()
            .or_else(|| pos.checked_sub(1).and_then(|i| self.order.get(i).copied()))
    }

    fn bury(&mut self, webview: WebView) {
        self.graveyard.push(webview);
        if self.reap_armed {
            return;
        }
        self.reap_armed = true;
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(90));
            let _ = proxy.send_event(UserEvent::Reap);
        });
    }

    fn schedule_park(&mut self, id: Uuid) {
        if let Some(tab) = self.tabs.get_mut(&id).filter(|tab| tab.webview.is_some()) {
            let now = Instant::now();
            tab.left_at = Some(now);
            self.next_sleep_scan
                .get_or_insert(now + Duration::from_secs(15));
        }
    }

    fn scan_background_tabs(&mut self, now: Instant) {
        let mut background: Vec<_> = self
            .tabs
            .iter()
            .filter_map(|(id, tab)| Some((*id, tab.left_at?)))
            .collect();
        background.sort_unstable_by_key(|(_, left)| std::cmp::Reverse(*left));
        let policy = self.system_sleep.policy();
        let mut pending = false;
        for (index, (id, left)) in background.into_iter().enumerate() {
            let tab = &self.tabs[&id];
            pending |= !tab.sleeping && !tab.keep_awake;
            if policy.eligible(index, now.saturating_duration_since(left)) {
                self.check_sleep(id);
            }
        }
        self.next_sleep_scan = pending.then(|| now + Duration::from_secs(30));
    }

    fn toggle_keep_awake(&mut self, id: Uuid) {
        let Some(tab) = self.tabs.get_mut(&id) else {
            return;
        };
        tab.keep_awake = !tab.keep_awake;
        tab.activity_generation = tab.activity_generation.wrapping_add(1);
        tab.sleep_pending = false;
        let wake = tab.keep_awake && tab.sleeping;
        if wake {
            self.select_tab(id);
        } else {
            if !tab.keep_awake && self.active != Some(id) {
                self.schedule_park(id);
            }
            self.push_chrome_state();
        }
    }

    fn may_sleep(&self, id: Uuid) -> bool {
        self.active != Some(id)
            && self.tabs.get(&id).is_some_and(|tab| {
                !tab.tab.is_loading
                    && !tab.keep_awake
                    && !tab.sleeping
                    && tab.active_downloads.get() == 0
                    && tab
                        .webview
                        .as_ref()
                        .is_some_and(|page| !is_playing_audio(page))
            })
    }

    fn check_sleep(&mut self, id: Uuid) {
        if !self.may_sleep(id) {
            return;
        }
        let Some(tab) = self.tabs.get_mut(&id).filter(|tab| !tab.sleep_pending) else {
            return;
        };
        let Some(page) = &tab.webview else {
            return;
        };
        let generation = tab.activity_generation;
        let proxy = self.proxy.clone();
        tab.sleep_pending = page
            .evaluate_script_with_callback(
                "globalThis.__swiftFoxMaySleep?.() === true",
                move |value| {
                    let _ = proxy.send_event(UserEvent::SleepChecked {
                        id,
                        generation,
                        allowed: value == "true",
                    });
                },
            )
            .is_ok();
    }

    fn finish_sleep_check(&mut self, id: Uuid, generation: u64, allowed: bool) {
        let eligible = allowed && self.may_sleep(id);
        let Some(tab) = self
            .tabs
            .get_mut(&id)
            .filter(|tab| tab.activity_generation == generation)
        else {
            return;
        };
        tab.sleep_pending = eligible
            && tab
                .webview
                .as_ref()
                .is_some_and(|page| park_webview(page, id, generation, self.proxy.clone()));
    }

    pub fn close_active_tab(&mut self, control_flow: &mut ControlFlow) {
        if let Some(id) = self.active {
            self.close_tab(id, control_flow);
        }
    }

    pub fn close_tab(&mut self, id: Uuid, control_flow: &mut ControlFlow) {
        let Some(pos) = self.order.iter().position(|x| *x == id) else {
            return;
        };
        let was_active = self.active == Some(id);
        let neighbor = self.neighbor_after_close(pos);
        let Some(closed) = self.tabs.remove(&id) else {
            return;
        };
        self.order.remove(pos);

        if closed.tab.url != START_PAGE {
            if let Some(load) = closed.load() {
                if self.closed_tabs.len() == 12 {
                    self.closed_tabs.remove(0);
                }
                self.closed_tabs.push(ClosedTab {
                    load,
                    index: pos,
                    url: closed.tab.url,
                    title: closed.tab.title,
                    zoom: closed.zoom,
                    keep_awake: closed.keep_awake,
                });
            }
        }
        if let Some(page) = closed.webview {
            let _ = page.set_visible(false);
            self.bury(page);
        }
        if self.order.is_empty() {
            self.active = None;
            *control_flow = ControlFlow::Exit;
            return;
        }
        if was_active {
            self.active = None;
            if let Some(next) = neighbor {
                self.select_tab(next);
            }
            if self.active.is_none() {
                self.new_tab(None);
            }
        }
        self.push_chrome_state();
    }

    fn reopen_tab(&mut self) {
        let Some(closed) = self.closed_tabs.pop() else {
            return;
        };
        let index = closed.index.min(self.order.len());
        let id = self.insert_tab(closed.url, closed.load, index, closed.zoom);
        if let Some(tab) = self.tabs.get_mut(&id) {
            tab.tab.title = closed.title;
            tab.keep_awake = closed.keep_awake;
            tab.skip_restore_history = true;
        }
        self.select_tab(id);
    }

    fn note_url(&mut self, id: Uuid, url: String) {
        let Some(s) = self.tabs.get_mut(&id) else {
            return;
        };
        let url = if s.bookmarks_html.is_some() && url == BOOKMARKS_WEBVIEW_URL {
            BOOKMARKS_PAGE.to_owned()
        } else if url == "about:blank" || url.starts_with("data:text/html;charset=utf-8;base64,") {
            s.internal.as_ref().map_or(url, |(name, _)| name.clone())
        } else {
            url
        };
        if icon_host(&s.tab.url) != icon_host(&url) {
            s.tab.title.clear();
            s.tab.favicon.clear();
            s.icon = None;
        }
        s.tab.url = url;
    }

    pub fn navigate_active(&mut self, input: &str) {
        let input = input.trim();
        match input {
            "" => return,
            START_PAGE => {
                self.new_tab(None);
                return;
            }
            "about:swiftfox" | "swiftfox://about" => {
                self.open_html_tab("swiftfox://about", ABOUT_HTML);
                return;
            }
            "swiftfox://history" => {
                self.show_history_page();
                return;
            }
            BOOKMARKS_PAGE => {
                self.show_bookmarks_page();
                return;
            }
            _ => {}
        }
        let url = resolve_input(input);
        if url.is_empty() {
            self.toolbar.invalid_address();
            return;
        }
        let Some(id) = self.active else {
            self.new_tab(Some(url));
            return;
        };
        self.dismiss_overlay();

        let fresh = self.tabs.get(&id).is_some_and(|tab| tab.webview.is_none());
        if fresh {
            let original_url = self.active_url();
            self.note_url(id, url);
            if !self.ensure_page(id) {
                self.note_url(id, original_url);
            }
            self.show_selected_tab();
        } else if let Some(tab) = self.tabs.get_mut(&id) {
            tab.skip_restore_history = false;
            if tab
                .webview
                .as_ref()
                .is_some_and(|page| page.load_url(&url).is_ok())
            {
                tab.tab.is_loading = true;
                if let Some(page) = &tab.webview {
                    let _ = page.focus();
                }
            }
        }
        self.apply_layout();
        self.push_chrome_state();
    }

    pub fn go_back(&mut self) {
        self.travel(-1);
    }

    pub fn go_forward(&mut self) {
        self.travel(1);
    }

    fn travel(&self, delta: isize) {
        if let Some(core) = self
            .active
            .and_then(|id| self.tabs.get(&id))
            .and_then(|tab| tab.webview.as_ref())
            .and_then(webview_core)
        {
            let _ = unsafe {
                if delta < 0 {
                    core.GoBack()
                } else {
                    core.GoForward()
                }
            };
        }
    }

    pub fn reload_active(&mut self) {
        if let Some(tab) = self.active.and_then(|id| self.tabs.get_mut(&id)) {
            if let Some((page, core)) = tab
                .webview
                .as_ref()
                .and_then(|page| Some((page, webview_core(page)?)))
            {
                if tab.tab.is_loading {
                    let _ = unsafe { core.Stop() };
                    tab.tab.is_loading = false;
                } else if let Some((_, html)) = tab
                    .internal
                    .as_ref()
                    .filter(|(name, _)| name == &tab.tab.url)
                {
                    let _ = page.load_html(html);
                } else {
                    let _ = unsafe { core.Reload() };
                }
            }
        }
        self.push_chrome_state();
    }

    pub fn focus_omnibox(&mut self) {
        self.toolbar.focus_omnibox();
    }

    pub fn show_history_page(&mut self) {
        self.store.refresh_history();
        let items = self.store.history();
        let mut rows = String::new();
        let mut last_day = String::new();
        for h in items
            .iter()
            .filter(|entry| valid_web_url(&entry.url))
            .take(400)
        {
            let local = h.timestamp.with_timezone(&Local);
            let day = local.format("%A, %d %b %Y").to_string();
            if day != last_day {
                rows.push_str(&format!("<h2>{}</h2>", html_escape(&day)));
                last_day = day;
            }
            let title = html_escape(&h.title);
            let url = html_escape(&h.url);
            let when = local.format("%H:%M").to_string();
            let q = html_escape(&format!("{} {}", h.title, h.url).to_lowercase());
            rows.push_str(&format!(
                "<div class='row' data-q=\"{q}\"><span class='when'>{when}</span><div><a href=\"{url}\">{title}</a><div class='u'>{url}</div></div></div>"
            ));
        }
        self.present_page(
            "swiftfox://history",
            "History",
            "Search history",
            &rows,
            "No history yet.",
            "",
        );
    }

    pub fn show_bookmarks_page(&mut self) {
        self.store.refresh_bookmarks();
        if self.active_url() == BOOKMARKS_PAGE {
            self.refresh_bookmarks_pages();
        } else {
            let rows = self.bookmark_rows();
            self.open_tab(
                BOOKMARKS_PAGE.into(),
                TabLoad::Bookmarks(bookmarks_document(&rows)),
            );
        }
    }

    fn bookmark_rows(&self) -> String {
        let mut rows = String::new();
        for b in self
            .store
            .bookmarks()
            .iter()
            .filter(|entry| valid_web_url(&entry.url))
        {
            let title = html_escape(&b.title);
            let url = html_escape(&b.url);
            let q = html_escape(&format!("{} {}", b.title, b.url).to_lowercase());
            rows.push_str(&format!(
                r#"<div class="row" data-q="{q}"><div><a href="{url}">{title}</a><div class="u">{url}</div></div><button type="button" class="remove" data-url="{url}" aria-label="Delete {title}">Delete</button></div>"#
            ));
        }
        rows
    }

    fn refresh_bookmarks_pages(&self) {
        let rows = self.bookmark_rows();
        let html = bookmarks_document(&rows);
        let script = format!("window.updateBookmarkRows?.({})", json!(rows));
        for tab in self.tabs.values() {
            if let Some(cache) = &tab.bookmarks_html {
                *cache.borrow_mut() = html.clone();
                if let Some(page) = &tab.webview {
                    let _ = page.evaluate_script(&script);
                }
            }
        }
        self.push_chrome_state();
    }

    fn present_page(
        &mut self,
        url: &str,
        title: &str,
        search_placeholder: &str,
        rows: &str,
        empty: &str,
        footer: &str,
    ) {
        let html = internal_document(title, search_placeholder, rows, empty, footer);
        if let Some(id) = self.active {
            let same = self.tabs.get(&id).is_some_and(|s| s.tab.url == url);
            if same {
                if let Some(s) = self.tabs.get_mut(&id) {
                    s.internal = Some((url.into(), html.clone()));
                    if let Some(page) = &s.webview {
                        let _ = page.load_html(&html);
                        let _ = page.focus();
                    }
                }
                self.push_chrome_state_with_focus(false);
                return;
            }
        }
        self.open_html_tab(url, &html);
    }

    fn cancel_suggestions(&mut self) {
        self.suggestion_request = self.suggestion_request.wrapping_add(1);
        if let Some(worker) = &self.suggestions {
            worker.cancel(self.suggestion_request);
        }
    }

    fn show_suggestions(&mut self, query: &str) {
        self.cancel_suggestions();
        if self.incognito || query.trim().is_empty() {
            self.send_suggestions(query, Vec::new());
            return;
        }
        if self.suggestions.is_none() {
            self.suggestions = crate::suggestions::Suggestions::new(self.proxy.clone()).ok();
        }
        if let Some(worker) = &mut self.suggestions {
            worker.search(self.suggestion_request, query.to_owned(), &self.store);
        }
    }

    fn send_suggestions(&self, query: &str, rows: Vec<Suggestion>) {
        let rows = rows
            .into_iter()
            .filter(|(_, url, _)| valid_web_url(url))
            .collect();
        self.toolbar.set_suggestions(query, rows);
    }

    fn toggle_bookmark(&mut self) {
        let Some(id) = self.active else { return };
        let Some(s) = self.tabs.get(&id) else { return };
        let title = s.tab.title.clone();
        let url = s.tab.url.clone();
        if valid_web_url(&url) {
            self.store.toggle_bookmark(&title, &url);
            self.refresh_bookmarks_pages();
        }
        self.push_chrome_state();
    }

    fn push_chrome_state(&self) {
        self.push_chrome_state_with_focus(false);
    }

    fn push_chrome_state_with_focus(&self, focus_omnibox: bool) {
        self.chrome_dirty.set(true);
        if focus_omnibox {
            self.chrome_focus.set(true);
        }
    }

    fn flush_chrome_state(&mut self, focus_omnibox: bool) {
        let tabs = self
            .order
            .iter()
            .filter_map(|id| {
                self.tabs.get(id).map(|s| TabView {
                    id: *id,
                    title: s.tab.title.clone(),
                    url: s.tab.url.clone(),
                    loading: s.tab.is_loading,
                    sleeping: s.sleeping,
                    keep_awake: s.keep_awake,
                    icon: s.icon.clone(),
                })
            })
            .collect();
        let active = self.active.and_then(|id| self.tabs.get(&id));
        let (can_back, can_forward) = active
            .and_then(|s| s.webview.as_ref())
            .map(history_availability)
            .unwrap_or_default();
        let url = active.map(|s| s.tab.url.clone()).unwrap_or_default();
        let model = Model {
            tabs,
            active: self.active,
            loading: active.is_some_and(|s| s.tab.is_loading),
            zoom: active.map_or(1.0, |s| s.zoom),
            can_back,
            can_forward,
            can_bookmark: valid_web_url(&url),
            bookmarked: self.store.is_bookmarked(&url),
            bookmarks: self
                .store
                .bookmarks()
                .iter()
                .filter(|bookmark| valid_web_url(&bookmark.url))
                .map(|bookmark| (bookmark.title.clone(), bookmark.url.clone()))
                .collect(),
            bookmarks_visible: self.bookmarks_bar_visible(),
            bookmarks_pinned: self.bookmarks_pinned,
            incognito: self.incognito,
            start_page: Self::is_new_tab_page(&url),
            maximized: frame::is_maximized(self.window()),
            url,
        };
        self.toolbar.update(model);
        if focus_omnibox {
            self.toolbar.focus_omnibox();
        }
    }
}

/// Background tabs stay in one WebView2 browser process. Edge is told
/// they are idle so the renderer can freeze script and give memory back.
fn icon_host(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_string()))
        .unwrap_or_default()
}

fn attach_favicon(webview: &WebView, tab_id: Uuid, proxy: EventLoopProxy<UserEvent>) {
    #[cfg(target_os = "windows")]
    {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            ICoreWebView2_15, COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG,
        };
        use webview2_com::{FaviconChangedEventHandler, GetFaviconCompletedHandler};
        use windows::core::Interface;
        use windows::Win32::System::WinRT::EventRegistrationToken;
        use wry::WebViewExtWindows;

        let controller = webview.controller();
        let Ok(core) = (unsafe { controller.CoreWebView2() }) else {
            return;
        };
        let Ok(wv) = core.cast::<ICoreWebView2_15>() else {
            return;
        };
        let handler = FaviconChangedEventHandler::create(Box::new(move |sender, _| {
            let Some(sender) = sender else {
                return Ok(());
            };
            let Ok(wv) = sender.cast::<ICoreWebView2_15>() else {
                return Ok(());
            };
            let mut url = windows::core::PWSTR::null();
            unsafe { sender.Source(&mut url)? };
            let url = webview2_com::take_pwstr(url);
            let proxy = proxy.clone();
            let done = GetFaviconCompletedHandler::create(Box::new(move |hr, stream| {
                if hr.is_err() {
                    return Ok(());
                }
                let Some(stream) = stream else {
                    return Ok(());
                };
                let bytes = read_stream_limited(&stream, 48 * 1024);
                if bytes.len() < 8 {
                    return Ok(());
                }
                let _ = proxy.send_event(UserEvent::FaviconChanged {
                    id: tab_id,
                    url,
                    png: bytes,
                });
                Ok(())
            }));
            let _ = unsafe { wv.GetFavicon(COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG, &done) };
            Ok(())
        }));
        let mut token = EventRegistrationToken::default();
        let _ = unsafe { wv.add_FaviconChanged(&handler, &mut token) };
    }
}

fn read_stream_limited(stream: &windows::Win32::System::Com::IStream, cap: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        if out.len() >= cap {
            break;
        }
        let mut read = 0u32;
        let hr = unsafe {
            stream.Read(
                buf.as_mut_ptr() as *mut _,
                buf.len().min(cap - out.len()) as u32,
                Some(&mut read),
            )
        };
        if read == 0 || hr.is_err() {
            break;
        }
        out.extend_from_slice(&buf[..read as usize]);
    }
    out
}

fn favicon_fingerprint(png: &[u8]) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    png.hash(&mut hasher);
    format!("{}:{:x}", png.len(), hasher.finish())
}

fn valid_web_url(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|url| matches!(url.scheme(), "http" | "https") && url.has_host())
}

fn show_page(webview: &WebView) {
    // Start the renderer before exposing its native host to the compositor.
    let _ = unsafe { webview.controller().SetIsVisible(true) };
    let _ = webview.set_visible(true);
}

fn webview_core(webview: &WebView) -> Option<ICoreWebView2> {
    unsafe { webview.controller().CoreWebView2() }.ok()
}

fn verify_private_profile(webview: &WebView, private: bool) -> wry::Result<()> {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_13;
    use windows::core::Interface;

    if private {
        let mut enabled = Default::default();
        unsafe {
            let core = webview.controller().CoreWebView2()?;
            core.cast::<ICoreWebView2_13>()?
                .Profile()?
                .IsInPrivateModeEnabled(&mut enabled)?;
        }
        if !enabled.as_bool() {
            return Err(std::io::Error::other("WebView2 InPrivate mode is unavailable").into());
        }
    }
    Ok(())
}

fn history_availability(webview: &WebView) -> (bool, bool) {
    let mut back = Default::default();
    let mut forward = Default::default();
    if let Some(core) = webview_core(webview) {
        unsafe {
            let _ = core.CanGoBack(&mut back);
            let _ = core.CanGoForward(&mut forward);
        }
    }
    (back.as_bool(), forward.as_bool())
}

fn is_playing_audio(webview: &WebView) -> bool {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_8;
    use windows::core::Interface;

    let mut playing = Default::default();
    if let Some(core) = webview_core(webview).and_then(|core| core.cast::<ICoreWebView2_8>().ok()) {
        let _ = unsafe { core.IsDocumentPlayingAudio(&mut playing) };
    }
    playing.as_bool()
}

fn track_downloads(webview: &WebView, count: Rc<Cell<usize>>) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_4, COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS,
    };
    use webview2_com::{DownloadStartingEventHandler, StateChangedEventHandler};
    use windows::core::Interface;
    use windows::Win32::System::WinRT::EventRegistrationToken;

    let Some(core) = webview_core(webview).and_then(|core| core.cast::<ICoreWebView2_4>().ok())
    else {
        return;
    };
    let handler = DownloadStartingEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else {
            return Ok(());
        };
        let download = unsafe { args.DownloadOperation()? };
        let state_count = count.clone();
        let in_progress = Cell::new(true);
        let changed = StateChangedEventHandler::create(Box::new(move |download, _| {
            if let Some(download) = download {
                let mut state = Default::default();
                unsafe {
                    download.State(&mut state)?;
                }
                let running = state == COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS;
                if running != in_progress.replace(running) {
                    if running {
                        state_count.set(state_count.get() + 1);
                    } else {
                        state_count.set(state_count.get().saturating_sub(1));
                    }
                }
            }
            Ok(())
        }));
        unsafe {
            download.add_StateChanged(&changed, &mut EventRegistrationToken::default())?;
        }
        // WebView2 serializes these callbacks on the UI thread.
        count.set(count.get() + 1);
        Ok(())
    }));
    let _ = unsafe { core.add_DownloadStarting(&handler, &mut EventRegistrationToken::default()) };
}

fn attach_navigation(webview: &WebView, id: Uuid, proxy: EventLoopProxy<UserEvent>) {
    use std::rc::Rc;
    use webview2_com::{
        take_pwstr, HistoryChangedEventHandler, NavigationCompletedEventHandler,
        NavigationStartingEventHandler, SourceChangedEventHandler,
    };
    use windows::Win32::System::WinRT::EventRegistrationToken;

    let Some(core) = webview_core(webview) else {
        return;
    };
    let latest = Rc::new(Cell::new(0));
    let started = Rc::clone(&latest);
    let loading = proxy.clone();
    let mut token = EventRegistrationToken::default();
    unsafe {
        let _ = core.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let mut navigation_id = 0;
                    args.NavigationId(&mut navigation_id)?;
                    if started.replace(navigation_id) != navigation_id {
                        let _ = loading.send_event(UserEvent::LoadingChanged { id, loading: true });
                    }
                }
                Ok(())
            })),
            &mut token,
        );
        let source = proxy.clone();
        let _ = core.add_SourceChanged(
            &SourceChangedEventHandler::create(Box::new(move |sender, _| {
                if let Some(sender) = sender {
                    let mut uri = windows::core::PWSTR::null();
                    sender.Source(&mut uri)?;
                    let _ = source.send_event(UserEvent::UrlChanged {
                        id,
                        url: take_pwstr(uri),
                    });
                }
                Ok(())
            })),
            &mut token,
        );
        let history = proxy.clone();
        let _ = core.add_HistoryChanged(
            &HistoryChangedEventHandler::create(Box::new(move |_, _| {
                let _ = history.send_event(UserEvent::HistoryChanged);
                Ok(())
            })),
            &mut token,
        );
        let _ = core.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |sender, args| {
                if let Some(args) = args {
                    let mut navigation_id = 0;
                    args.NavigationId(&mut navigation_id)?;
                    if navigation_id == latest.get() {
                        let mut success = Default::default();
                        args.IsSuccess(&mut success)?;
                        let page = sender.filter(|_| success.as_bool()).and_then(|sender| {
                            let mut url = windows::core::PWSTR::null();
                            sender.Source(&mut url).ok()?;
                            let url = take_pwstr(url);
                            let mut title = windows::core::PWSTR::null();
                            let title = sender
                                .DocumentTitle(&mut title)
                                .ok()
                                .map(|_| take_pwstr(title))
                                .unwrap_or_default();
                            Some((url, title))
                        });
                        let _ = proxy.send_event(UserEvent::NavigationFinished { id, page });
                    }
                }
                Ok(())
            })),
            &mut token,
        );
    }
}

fn park_webview(
    webview: &WebView,
    id: Uuid,
    generation: u64,
    proxy: EventLoopProxy<UserEvent>,
) -> bool {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, ICoreWebView2_3, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
    };
    use webview2_com::TrySuspendCompletedHandler;
    use windows::core::Interface;

    let Some(core) = webview_core(webview) else {
        return false;
    };
    let Ok(suspendable) = core.cast::<ICoreWebView2_3>() else {
        return false;
    };
    if let Ok(memory) = core.cast::<ICoreWebView2_19>() {
        let _ =
            unsafe { memory.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW) };
    }
    let handler = TrySuspendCompletedHandler::create(Box::new(move |result, suspended| {
        let _ = proxy.send_event(UserEvent::Suspended {
            id,
            generation,
            success: result.is_ok() && suspended,
        });
        Ok(())
    }));
    unsafe { suspendable.TrySuspend(&handler) }.is_ok()
}

fn wake_webview(webview: &WebView) {
    #[cfg(target_os = "windows")]
    {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            ICoreWebView2_19, ICoreWebView2_3, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
        };
        use windows::core::Interface;
        use wry::WebViewExtWindows;

        let controller = webview.controller();
        let Ok(core) = (unsafe { controller.CoreWebView2() }) else {
            return;
        };
        if let Ok(wv) = core.cast::<ICoreWebView2_3>() {
            let _ = unsafe { wv.Resume() };
        }
        if let Ok(wv) = core.cast::<ICoreWebView2_19>() {
            let _ = unsafe {
                wv.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL)
            };
        }
    }
}

fn bookmarks_document(rows: &str) -> String {
    internal_document(
        "Bookmarks",
        "Search bookmarks",
        rows,
        "No bookmarks found.",
        r#"<p id="bookmark-error" role="alert" hidden>Unable to delete this bookmark.</p>
<script>
  const list = document.getElementById('list');
  list.addEventListener('click', (event) => {
    const button = event.target.closest('button[data-url]');
    if (!button || !event.isTrusted) return;
    window.ipc.postMessage(JSON.stringify(button.dataset.url));
  });
  window.updateBookmarkRows = (rows) => {
    const previous = document.activeElement;
    const buttons = [...list.querySelectorAll('button')];
    const position = buttons.indexOf(previous);
    list.innerHTML = rows;
    document.getElementById('bookmark-error').hidden = true;
    apply();
    if (position >= 0) {
      const visible = [...list.querySelectorAll('button')].filter(button => button.offsetParent);
      (visible[Math.min(position, visible.length - 1)] || document.getElementById('q')).focus();
    }
  };
</script>"#,
    )
}

fn internal_document(
    title: &str,
    search_placeholder: &str,
    rows: &str,
    empty: &str,
    footer: &str,
) -> String {
    format!(
        r#"<!DOCTYPE html><html><head><meta charset="utf-8"><title>{title}</title>
<style>
  * {{ box-sizing: border-box; }}
  body {{ margin: 0; background: #fff; color: #202124; font-family: "Segoe UI", system-ui, sans-serif; }}
  .wrap {{ max-width: 980px; margin: 0 auto; padding: 28px 32px 64px; }}
  .head {{ display: flex; align-items: center; gap: 20px; margin-bottom: 18px; }}
  h1 {{ font-size: 22px; font-weight: 500; white-space: nowrap; }}
  .search {{
    flex: 1; height: 40px; border: 0; border-radius: 20px; background: #f1f3f4;
    padding: 0 16px 0 42px; font: 14px "Segoe UI", system-ui, sans-serif; outline: none;
    background-image: url("data:image/svg+xml;utf8,<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24' fill='none' stroke='%235f6368' stroke-width='2'><circle cx='11' cy='11' r='6'/><path d='m16 16 4 4' stroke-linecap='round'/></svg>");
    background-repeat: no-repeat; background-position: 14px 50%; background-size: 18px;
  }}
  .search:focus {{ background-color: #fff; box-shadow: 0 1px 6px rgba(32,33,36,.28); }}
  h2 {{ font-size: 13px; font-weight: 500; color: #3c4043; margin: 18px 0 6px; }}
  .row {{ display: flex; align-items: flex-start; gap: 16px; padding: 10px 4px; border-bottom: 1px solid #f1f3f4; }}
  .row .remove {{
    margin-left: auto; flex-shrink: 0; align-self: center; padding: 6px 12px;
    border: 1px solid #dadce0; border-radius: 6px; background: white; color: #3c4043;
    cursor: pointer;
  }}
  .row .remove:hover {{ background: #f1f3f4; }}
  .row .when {{ width: 48px; flex-shrink: 0; color: #5f6368; font-size: 12px; padding-top: 2px; }}
  .row a {{ color: #1a73e8; text-decoration: none; font-size: 14px; }}
  .row a:hover {{ text-decoration: underline; }}
  .row b {{ font-weight: 500; font-size: 14px; }}
  .u {{ color: #5f6368; font-size: 12px; margin-top: 2px; word-break: break-all; }}
  .dots {{ margin-left: auto; color: #80868b; letter-spacing: 1px; padding-top: 2px; }}
  #empty {{ color: #5f6368; padding: 12px 0 4px; }}
  form {{ margin-top: 28px; padding-top: 8px; display: grid; gap: 8px; max-width: 420px; }}
  form h2 {{ margin: 0 0 4px; font-size: 15px; }}
  form input {{
    height: 36px; border: 1px solid #dadce0; border-radius: 8px; padding: 0 12px;
    font: 14px "Segoe UI", system-ui, sans-serif;
  }}
  form input:focus {{ outline: none; border-color: #1a73e8; }}
  form button {{
    height: 36px; border: 0; border-radius: 18px; background: #1a73e8; color: #fff;
    font: 500 14px "Segoe UI", system-ui, sans-serif; cursor: pointer; width: 96px;
  }}
  form button:hover {{ background: #1765cc; }}
</style></head><body>
<div class="wrap">
  <div class="head">
    <h1>{title}</h1>
    <input id="q" class="search" placeholder="{ph}" autofocus>
  </div>
  <div id="list">{rows}</div>
  <p id="empty">{empty}</p>
  {footer}
</div>
<script>
  var q = document.getElementById('q');
  var empty = document.getElementById('empty');
  function apply() {{
    var n = q.value.trim().toLowerCase();
    var shown = 0;
    document.querySelectorAll('.row').forEach(function (r) {{
      var ok = !n || (r.getAttribute('data-q') || '').indexOf(n) !== -1;
      r.style.display = ok ? '' : 'none';
      if (ok) shown++;
    }});
    if (empty) empty.hidden = shown !== 0;
  }}
  q.addEventListener('input', apply);
  apply();
  q.focus();
</script>
</body></html>"#,
        title = html_escape(title),
        ph = html_escape(search_placeholder),
        rows = rows,
        empty = html_escape(empty),
        footer = footer,
    )
}

fn attach_shortcuts(webview: &WebView, proxy: EventLoopProxy<UserEvent>) {
    #[cfg(target_os = "windows")]
    {
        use webview2_com::AcceleratorKeyPressedEventHandler;
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN, COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN,
            COREWEBVIEW2_PHYSICAL_KEY_STATUS,
        };
        use windows::Win32::System::WinRT::EventRegistrationToken;
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            GetAsyncKeyState, VK_CONTROL, VK_MENU, VK_SHIFT,
        };
        use wry::WebViewExtWindows;

        let controller = webview.controller();
        let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_sender, args| {
            let Some(args) = args else {
                return Ok(());
            };
            let mut kind = Default::default();
            if unsafe { args.KeyEventKind(&mut kind) }.is_err() {
                return Ok(());
            }
            if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
            {
                return Ok(());
            }
            let mut vkey = 0u32;
            if unsafe { args.VirtualKey(&mut vkey) }.is_err() {
                return Ok(());
            }
            let down = |vk: u16| unsafe { GetAsyncKeyState(vk as i32) } < 0;
            let ctrl = down(VK_CONTROL.0);
            let alt = down(VK_MENU.0);
            let shift = down(VK_SHIFT.0);
            let mut status = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
            let repeat = unsafe { args.PhysicalKeyStatus(&mut status) }.is_ok()
                && status.WasKeyDown.as_bool();

            let hotkey = crate::hotkeys::from_key(vkey, ctrl, shift, alt);

            if let Some(hotkey) = hotkey {
                let cycling = matches!(hotkey, Hotkey::NextTab | Hotkey::PrevTab);
                if repeat && !cycling {
                    let _ = unsafe { args.SetHandled(true) };
                    return Ok(());
                }
                let _ = unsafe { args.SetHandled(true) };
                let _ = proxy.send_event(UserEvent::Hotkey(hotkey));
            }
            Ok(())
        }));
        let mut token = EventRegistrationToken::default();
        let _ = unsafe { controller.add_AcceleratorKeyPressed(&handler, &mut token) };
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (webview, proxy);
    }
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

enum TabLoad {
    Start,
    Url(String),
    Html(String),
    Bookmarks(String),
}

const ABOUT_HTML: &str = concat!(
    "<!DOCTYPE html><html><head><meta charset=utf-8><title>About SwiftFox</title>",
    "<style>body{font-family:Segoe UI,sans-serif;margin:48px;color:#202124}",
    "h1{font-size:28px}p{color:#5f6368;max-width:560px;line-height:1.5}</style></head><body>",
    "<h1>SwiftFox</h1>",
    "<p>Lightweight Windows browser. Rust shell + WebView2. History suggestions stay on this PC.</p>",
    "</body></html>"
);

#[cfg(test)]
mod tests;
