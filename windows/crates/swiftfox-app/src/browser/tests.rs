use super::*;
use crate::ui_dispatch::UiDispatch;
use std::cell::RefCell;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::rc::Rc;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use tao::event::Event;
use tao::event_loop::EventLoopBuilder;
use tao::platform::{run_return::EventLoopExtRunReturn, windows::EventLoopBuilderExtWindows};
use tao::window::WindowBuilder;
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_3;
use windows::core::Interface;
use windows::Win32::Foundation::RECT;

/// Click the native toolbar at a logical offset from the right edge (caption buttons).
fn click_caption_button(browser: &Browser, right_offset: f64) {
    let size = frame::client_size(browser.window()).unwrap();
    let scale = browser.window().scale_factor();
    let x = f64::from(size.width) - right_offset * scale;
    browser.toolbar.click(x as i32, (20.0 * scale) as i32);
}

fn command(browser: &mut Browser, command: Command, flow: &mut ControlFlow) {
    browser.handle_user_event(UserEvent::Command(command), flow);
}

fn assert_webview_layout(browser: &Browser, maximized: bool) {
    use windows::Win32::Foundation::{HWND, POINT};
    use windows::Win32::Graphics::Gdi::{
        ClientToScreen, GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;

    let size = frame::client_size(browser.window()).unwrap();
    let root = frame::hwnd(browser.window());
    let mut origin = POINT::default();
    assert!(unsafe { ClientToScreen(root, &mut origin) }.as_bool());
    if maximized {
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        unsafe {
            assert!(
                GetMonitorInfoW(MonitorFromWindow(root, MONITOR_DEFAULTTONEAREST), &mut info)
                    .as_bool()
            );
        }
        let mut outer = RECT::default();
        unsafe { GetWindowRect(root, &mut outer).unwrap() };
        assert_eq!(
            outer, info.rcWork,
            "maximized outer HWND must leave the taskbar visible"
        );
        assert_eq!(origin.x, info.rcWork.left);
        assert_eq!(origin.y, info.rcWork.top);
        assert_eq!(size.width as i32, info.rcWork.right - info.rcWork.left);
        assert_eq!(size.height as i32, info.rcWork.bottom - info.rcWork.top);
    }
    let top = browser.toolbar_height() as i32;
    let active = &browser.tabs[&browser.active.unwrap()];
    // The native toolbar covers the whole client area on the New Tab page.
    let toolbar_height = if active.webview.is_some() {
        top
    } else {
        assert_eq!(active.tab.url, START_PAGE);
        size.height as i32
    };
    let mut bounds = RECT::default();
    unsafe { GetWindowRect(browser.toolbar.hwnd(), &mut bounds).unwrap() };
    assert_eq!((bounds.left, bounds.top), (origin.x, origin.y));
    assert_eq!(
        (bounds.right - bounds.left, bounds.bottom - bounds.top),
        (size.width as i32, toolbar_height)
    );
    if let Some(page) = &active.webview {
        let height = size.height as i32 - top;
        let mut host = HWND::default();
        let mut renderer = RECT::default();
        unsafe {
            page.controller().ParentWindow(&mut host).unwrap();
            GetWindowRect(host, &mut bounds).unwrap();
            page.controller().Bounds(&mut renderer).unwrap();
        }
        assert_eq!((bounds.left, bounds.top), (origin.x, origin.y + top));
        assert_eq!(
            (bounds.right - bounds.left, bounds.bottom - bounds.top),
            (size.width as i32, height)
        );
        assert_eq!(
            (renderer.right, renderer.bottom),
            (size.width as i32, height)
        );
    }
}

fn suspended(tab: &TabSurface) -> bool {
    let Some(page) = &tab.webview else {
        return false;
    };
    let core = webview_core(page)
        .unwrap()
        .cast::<ICoreWebView2_3>()
        .unwrap();
    let mut suspended = Default::default();
    unsafe { core.IsSuspended(&mut suspended).unwrap() };
    suspended.as_bool()
}

#[test]
#[ignore = "requires a Windows desktop session and an isolated WebView2 user data folder"]
fn private_toolbar_navigation_resize_and_background_suspend() {
    let profile = std::env::var_os("WEBVIEW2_USER_DATA_FOLDER").expect("isolated test profile");
    let profile = std::path::PathBuf::from(profile);
    std::fs::create_dir_all(&profile).unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let page_a = format!("http://{address}/page-a");
    let page_b = format!("http://{address}/page-b");
    let unload_page = format!("http://{address}/unload");
    let ui = Rc::new(UiDispatch::new());
    let message_ui = Rc::clone(&ui);
    let mut event_loop = EventLoopBuilder::<UserEvent>::with_user_event()
        .with_any_thread(true)
        .with_msg_hook(move |message| unsafe { message_ui.handle_message(message) })
        .build();
    let window = WindowBuilder::new()
        .with_inner_size(tao::dpi::LogicalSize::new(800.0, 600.0))
        .build(&event_loop)
        .unwrap();
    frame::install(&window);
    let proxy = event_loop.create_proxy();
    let mut browser = Browser::new(&window, proxy.clone(), true).unwrap();
    browser.open_initial_tab(None);
    let first = browser.active.unwrap();
    assert_eq!(browser.tabs[&first].tab.url, START_PAGE);
    assert!(browser.tabs[&first].webview.is_none());
    let original_size = frame::client_size(&window).unwrap();
    ui.start(browser, proxy.clone());
    // Simulate a native modal loop consuming the thread wakeup.
    let recovered = Rc::new(Cell::new(false));
    let marker = Rc::clone(&recovered);
    ui.enqueue(move |_, _| marker.set(true));
    unsafe {
        use crate::ui_dispatch::DISPATCH_MESSAGE;
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{PeekMessageW, MSG, PM_REMOVE};
        let mut message = MSG::default();
        assert!(PeekMessageW(
            &mut message,
            HWND::default(),
            DISPATCH_MESSAGE,
            DISPATCH_MESSAGE,
            PM_REMOVE
        )
        .as_bool());
    }
    let timeout = Instant::now() + Duration::from_secs(30);
    let done = Arc::new(AtomicBool::new(false));
    let stop_server = Arc::clone(&done);
    let server = std::thread::spawn(move || {
        while !stop_server.load(Ordering::Relaxed) {
            let Ok((mut stream, _)) = listener.accept() else {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            };
            let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
            let mut request = [0; 4096];
            let Ok(size) = stream.read(&mut request) else {
                continue;
            };
            let unload = request[..size].starts_with(b"GET /unload ");
            let body = if unload {
                "<!doctype html><title>Unload fixture</title><body style='height:3000px'>Unload fixture</body>"
            } else {
                "<!doctype html><title>Navigation fixture</title><p>Navigation fixture</p>"
            };
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    let stop = Arc::clone(&done);
    let pulse = std::thread::spawn(move || {
        while !stop.load(Ordering::Relaxed) && Instant::now() < timeout + Duration::from_secs(1) {
            if proxy.send_event(UserEvent::TestPulse).is_err() {
                break;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
    });

    #[derive(Debug)]
    enum Step {
        Toolbar,
        StartPageMaximized,
        StartPageRestored,
        NewTab,
        ThirdTab,
        FirstPage,
        SecondPage,
        Back,
        Forward,
        DuplicateMenu,
        DuplicateOpened(Uuid),
        Suspend,
        PrepareUnload,
        ScrollSet,
        Unload,
        Reloaded,
        Bookmarks,
        BookmarkButton,
        Maximized,
        Restored,
        Minimized,
        Reopened,
        TabAfterRestore(Uuid),
        Closing,
        Done,
    }
    let state = Rc::new(RefCell::new((Step::Toolbar, true, None)));
    let rendered = Arc::new(AtomicBool::new(false));
    let scroll_restored = Arc::new(AtomicBool::new(false));

    event_loop.run_return(|event, _, flow| {
        *flow = ui.control_flow();
        let event = match event {
            Event::WindowEvent { event: tao::event::WindowEvent::CloseRequested, .. } => {
                assert!(matches!(state.borrow().0, Step::Closing));
                state.borrow_mut().0 = Step::Done;
                *flow = ControlFlow::Exit;
                return;
            }
            Event::WindowEvent {
                event: tao::event::WindowEvent::Resized(_) | tao::event::WindowEvent::ScaleFactorChanged { .. },
                ..
            } => {
                ui.enqueue(|browser, _| browser.resize());
                return;
            }
            Event::UserEvent(event) => event,
            _ => return,
        };
        if matches!(event, UserEvent::DispatchWake) {
            return;
        }
        let test_pulse = matches!(event, UserEvent::TestPulse);
        let state = Rc::clone(&state);
        let recovered = Rc::clone(&recovered);
        let rendered = Arc::clone(&rendered);
        let scroll_restored = Arc::clone(&scroll_restored);
        let page_a = page_a.clone();
        let page_b = page_b.clone();
        let unload_page = unload_page.clone();
        ui.enqueue(move |browser, flow| {
            let mut state = state.borrow_mut();
            let (step, ready, second) = &mut *state;
            browser.handle_user_event(event, flow);
            let id = browser.active.unwrap();
            let tab = &browser.tabs[&id];
            if !tab.tab.is_loading {
                match *step {
                    Step::Toolbar if *ready => {
                        assert!(recovered.get(), "the window timer must recover a dropped dispatch message");
                        assert!(Browser::is_new_tab_page(&tab.tab.url));
                        assert!(tab.webview.is_none());
                        click_caption_button(browser, 69.0);
                        *step = Step::StartPageMaximized;
                    }
                    Step::StartPageMaximized if frame::is_maximized(browser.window()) => {
                        browser.resize();
                        assert_webview_layout(browser, true);
                        click_caption_button(browser, 69.0);
                        *step = Step::StartPageRestored;
                    }
                    Step::StartPageRestored if !frame::is_maximized(browser.window()) &&
                        frame::client_size(browser.window()) == Some(original_size) => {
                        browser.resize();
                        assert_webview_layout(browser, false);
                        browser.set_zoom(1.2);
                        command(browser, Command::NewTab, flow);

                        *step = Step::NewTab;
                    }
                    Step::NewTab if id != first => {
                        assert!(Browser::is_new_tab_page(&tab.tab.url));
                        assert!(tab.webview.is_none());
                        browser.new_tab(None);
                        let third = browser.active.unwrap();
                        assert_ne!(third, id);
                        assert!(browser.tabs.values().all(|tab| tab.webview.is_none()));
                        let cached = Rc::clone(&browser.toolbar_bookmarks);
                        command(browser, Command::Hotkey(Hotkey::SelectTab(1)), flow);
                        assert_eq!(browser.active, Some(first));
                        command(browser, Command::Hotkey(Hotkey::SelectTab(8)), flow);
                        assert_eq!(browser.active, Some(first));
                        command(browser, Command::Hotkey(Hotkey::SelectTab(9)), flow);
                        assert_eq!(browser.active, Some(third));
                        browser.pump(flow);
                        assert!(Rc::ptr_eq(&cached, &browser.toolbar_bookmarks));
                        *step = Step::ThirdTab;
                    }
                    Step::ThirdTab => {
                        let page = browser.build_page_webview(id, None, tab.active_downloads.clone()).unwrap();
                        let settings = unsafe { webview_core(&page).unwrap().Settings().unwrap() };
                        let mut enabled = Default::default();
                        unsafe { settings.IsWebMessageEnabled(&mut enabled).unwrap() };
                        assert!(!enabled.as_bool());
                        page.load_url(&page_a).unwrap();
                        let surface = browser.tabs.get_mut(&id).unwrap();
                        surface.webview = Some(page);
                        surface.tab.is_loading = true;
                        browser.show_selected_tab();
                        *step = Step::FirstPage;
                    }
                    Step::FirstPage if tab.tab.url == page_a => {
                        tab.webview.as_ref().unwrap().load_url(&page_b).unwrap();
                        browser.tabs.get_mut(&id).unwrap().tab.is_loading = true;
                        *step = Step::SecondPage;
                    }
                    Step::SecondPage
                        if tab.tab.url == page_b && history_availability(tab.webview.as_ref().unwrap()).0 =>
                    {
                        browser.go_back();

                        *step = Step::Back;
                    }
                    Step::Back if tab.tab.url == page_a && history_availability(tab.webview.as_ref().unwrap()).1 => {
                        browser.go_forward();

                        *step = Step::Forward;
                    }
                    Step::Forward if tab.tab.url == page_b => {
                        *step = Step::DuplicateMenu;
                    }
                    Step::DuplicateMenu => {
                        command(browser, Command::DuplicateTab(first), flow);
                        *step = Step::DuplicateOpened(id);
                    }
                    Step::DuplicateOpened(previous) if browser.order.len() == 4 => {
                        assert_eq!(id, previous);
                        let duplicate = browser.order[1];
                        assert_ne!(duplicate, first);
                        let copied = &browser.tabs[&duplicate];
                        assert!(Browser::is_new_tab_page(&copied.tab.url));
                        assert_eq!(copied.zoom, 1.2);
                        assert!(copied.webview.is_none());
                        browser.select_tab(first);
                        command(browser, Command::Menu(MenuAction::SleepBackgroundTabs), flow);
                        *second = Some(previous);
                        *step = Step::Suspend;
                    },
                    Step::Suspend if browser.tabs[&second.unwrap()].sleeping => {
                        let suspended_tab = second.unwrap();
                        assert!(suspended(&browser.tabs[&suspended_tab]));
                        assert!(browser.tabs[&suspended_tab].sleep_position.is_none());
                        browser.select_tab(suspended_tab);
                        assert!(!suspended(&browser.tabs[&suspended_tab]));
                        browser.new_tab(Some(unload_page.clone()));
                        *step = Step::PrepareUnload;
                    }
                    Step::PrepareUnload if tab.tab.url == unload_page => {
                        tab.webview.as_ref().unwrap().evaluate_script_with_callback(
                            "window.scrollTo(0, 800); scrollY",
                            move |result| rendered.store(result == "800", Ordering::Relaxed),
                        ).unwrap();
                        *step = Step::ScrollSet;
                    }
                    Step::ScrollSet if rendered.swap(false, Ordering::Relaxed) => {
                        *second = Some(id);
                        browser.select_tab(first);
                        command(browser, Command::Menu(MenuAction::SleepBackgroundTabs), flow);
                        *step = Step::Unload;
                    }
                    Step::Unload if browser.tabs[&second.unwrap()].sleeping => {
                        let unloaded = second.unwrap();
                        browser.scan_background_tabs(Instant::now() + Duration::from_secs(360));
                        let tab = &browser.tabs[&unloaded];
                        assert!(tab.webview.is_none());
                        assert_eq!(tab.tab.title, "Unload fixture");
                        assert_eq!(tab.tab.url, unload_page);
                        assert_eq!(tab.restore_scroll, Some((unload_page.clone(), (0.0, 800.0))));
                        browser.select_tab(unloaded);
                        assert!(browser.tabs[&unloaded].webview.is_some());
                        *step = Step::Reloaded;
                    }
                    Step::Reloaded if tab.tab.url == unload_page && scroll_restored.load(Ordering::Relaxed) => {
                        let rows = r#"<div class="row"><button type="button" data-url="https://example.test">Delete</button></div>"#;
                        browser.open_tab(BOOKMARKS_PAGE.to_owned(), TabLoad::Bookmarks(bookmarks_document(rows)));
                        *step = Step::Bookmarks;
                    }
                    Step::Reloaded if tab.tab.url == unload_page && test_pulse => {
                        tab.webview.as_ref().unwrap().evaluate_script_with_callback(
                            "scrollY",
                            move |result| {
                                if result == "800" {
                                    scroll_restored.store(true, Ordering::Relaxed);
                                }
                            },
                        ).unwrap();
                    }
                    Step::Bookmarks if tab.tab.url == BOOKMARKS_PAGE => {
                        tab.webview.as_ref().unwrap().evaluate_script_with_callback(
                            "document.querySelector('button[data-url]').textContent === 'Delete' && typeof window.chrome?.webview?.postMessage === 'function'",
                            move |result| rendered.store(result == "true", Ordering::Relaxed),
                        ).unwrap();
                        *step = Step::BookmarkButton;
                    }
                    Step::BookmarkButton if rendered.load(Ordering::Relaxed) => {
                        assert_webview_layout(browser, false);
                        click_caption_button(browser, 69.0);
                        *step = Step::Maximized;
                    }
                    Step::Maximized if frame::is_maximized(browser.window()) &&
                        browser.applied_toolbar.map(|(width, _)| width) ==
                            frame::client_size(browser.window()).map(|size| size.width) => {
                        assert_webview_layout(browser, true);
                        click_caption_button(browser, 115.0);
                        *step = Step::Minimized;
                    }
                    Step::Minimized if frame::client_size(browser.window()).is_none() => {
                        use windows::Win32::UI::WindowsAndMessaging::{IsIconic, ShowWindowAsync, SW_RESTORE};
                        let hwnd = frame::hwnd(browser.window());
                        assert!(unsafe { IsIconic(hwnd) }.as_bool());
                        assert!(unsafe { ShowWindowAsync(hwnd, SW_RESTORE) }.as_bool());
                        *step = Step::Reopened;
                    }
                    Step::Reopened if frame::is_maximized(browser.window()) &&
                        frame::client_size(browser.window()).is_some() => {
                        assert_webview_layout(browser, true);
                        click_caption_button(browser, 69.0);
                        *step = Step::Restored;
                    }
                    Step::Restored if !frame::is_maximized(browser.window()) &&
                        frame::client_size(browser.window()) == Some(original_size) &&
                        browser.applied_toolbar.map(|(width, _)| width) == Some(original_size.width) => {
                        assert_webview_layout(browser, false);
                        let new_tab = browser.toolbar.new_tab_point();
                        browser.toolbar.click(new_tab.0, new_tab.1);
                        *step = Step::TabAfterRestore(id);
                    }
                    Step::TabAfterRestore(previous) if id != previous => {
                        assert_webview_layout(browser, false);
                        click_caption_button(browser, 23.0);
                        *step = Step::Closing;
                    }
                    _ => {}
                }
            }
            if matches!(*step, Step::Done) || Instant::now() >= timeout {
                *flow = ControlFlow::Exit;
            }
        });
    });
    done.store(true, Ordering::Relaxed);
    pulse.join().unwrap();
    server.join().unwrap();
    let state = state.borrow();
    assert!(
        matches!(state.0, Step::Done),
        "desktop test stopped at {:?}",
        state.0
    );
}

#[test]
fn google_home_is_distinct_from_search_results() {
    assert!(Browser::is_new_tab_page(START_PAGE));
    assert!(!Browser::is_new_tab_page(HOME_URL));
    assert!(!Browser::is_new_tab_page("https://google.com/"));
    assert!(!Browser::is_new_tab_page(
        "https://www.google.com/search?q=swiftfox"
    ));
    assert!(!Browser::is_new_tab_page(
        "https://www.google.com.example.test/"
    ));
}

#[test]
fn routes_local_password_actions_only_from_the_passwords_view() {
    let tab = Uuid::new_v4();
    let action = r#"{"action":"show","id":"test"}"#;
    assert!(matches!(
        route_message(tab, Some(AppPage::Passwords), PASSWORDS_WEBVIEW_URL, action),
        Some(UserEvent::PasswordPageAction { tab: id, .. }) if id == tab
    ));
    assert!(route_message(tab, None, PASSWORDS_WEBVIEW_URL, action).is_none());
    assert!(route_message(
        tab,
        Some(AppPage::Passwords),
        "https://example.com/",
        action
    )
    .is_none());
}

#[test]
fn rejects_unbounded_and_insecure_password_submissions() {
    let tab = Uuid::new_v4();
    let data = json!({ "type": "pw-save", "username": "test", "password": "dummy" });
    assert!(matches!(
        route_message(tab, None, "https://example.com/login", &data.to_string()),
        Some(UserEvent::PasswordSubmitted { password, .. }) if password == "dummy"
    ));
    assert!(route_message(tab, None, "http://example.com/login", &data.to_string()).is_none());
    let oversized = json!({ "type": "pw-save", "password": "x".repeat(16_385) });
    assert!(route_message(
        tab,
        None,
        "https://example.com/login",
        &oversized.to_string()
    )
    .is_none());
}
