//! SwiftFox for Windows
//! Architecture: native Win32 toolbar (GDI) + system WebView2 for pages only.
//! The toolbar costs no browser process; pages render with the Edge Chromium engine.

// GUI app — no black CMD console window when double-clicking the .exe
#![windows_subsystem = "windows"]

mod browser;
mod content_blocker;
mod findbar;
mod frame;
mod hotkeys;
mod passwords;
mod power;
mod suggestions;
mod toolbar;
mod ui_dispatch;

use browser::{Browser, UserEvent};
use std::rc::Rc;
use swiftfox_core::constants;
use tao::platform::windows::EventLoopBuilderExtWindows;
use tao::{
    event::{Event, StartCause, WindowEvent},
    event_loop::EventLoopBuilder,
    window::WindowBuilder,
};
use ui_dispatch::UiDispatch;

fn set_app_user_model_id() {
    use windows::core::w;
    use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(w!("SwiftFox.Browser"));
    }
}

fn load_window_icon() -> Option<tao::window::Icon> {
    // Embedded PNG (same mark as the .ico used for the .exe)
    let bytes = include_bytes!("../assets/swiftfox-icon.png");
    let img = image::load_from_memory(bytes).ok()?.into_rgba8();
    let (w, h) = (img.width(), img.height());
    tao::window::Icon::from_rgba(img.into_raw(), w, h).ok()
}

fn main() {
    // Task Manager groups every WebView2 process under this id.
    // It has to be set before the window and the first WebView exist.
    set_app_user_model_id();

    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let incognito = args.iter().any(|arg| arg == "--incognito");
    let restore = if incognito || args.iter().any(|arg| arg == "--new-window") {
        Vec::new()
    } else if args.first().is_some_and(|arg| arg == "--restore-window") {
        args.get(1)
            .map(std::path::PathBuf::from)
            .into_iter()
            .collect()
    } else {
        browser::plan_session_restore()
    };

    let ui = Rc::new(UiDispatch::new());
    let message_ui = Rc::clone(&ui);
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event()
        .with_msg_hook(move |message| unsafe { message_ui.handle_message(message) })
        .build();
    let proxy = event_loop.create_proxy();

    let title = if incognito {
        format!("{} (Incognito)", constants::APP_NAME)
    } else {
        constants::APP_NAME.to_string()
    };

    let mut window_builder = WindowBuilder::new()
        .with_title(title)
        .with_inner_size(tao::dpi::LogicalSize::new(1280.0, 860.0))
        .with_min_inner_size(tao::dpi::LogicalSize::new(640.0, 480.0));

    if let Some(icon) = load_window_icon() {
        window_builder = window_builder.with_window_icon(Some(icon));
    }

    let window = window_builder
        .build(&event_loop)
        .expect("failed to create window");

    // Remove the native "SwiftFox" caption row. Tabs become the top edge, like Chrome.
    frame::install(&window);

    let mut browser = Browser::new(&window, proxy.clone(), incognito)
        .expect("failed to create SwiftFox browser (is WebView2 Runtime installed?)");
    let mut restore = restore.into_iter();
    browser.open_initial_tab(restore.next());
    if let Ok(exe) = std::env::current_exe() {
        for path in restore {
            let _ = std::process::Command::new(&exe)
                .arg("--restore-window")
                .arg(path)
                .spawn();
        }
    }
    ui.start(browser, proxy);

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ui.control_flow();
        match event {
            Event::NewEvents(StartCause::Init | StartCause::ResumeTimeReached { .. }) => {
                ui.enqueue(|_, _| {});
            }
            Event::UserEvent(UserEvent::DispatchWake) => {}
            Event::UserEvent(event) => {
                ui.enqueue(move |browser, flow| browser.handle_user_event(event, flow));
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                ui.enqueue(|browser, flow| browser.close_window(flow));
            }
            Event::WindowEvent {
                event: WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. },
                ..
            } => {
                ui.enqueue(|browser, _| browser.resize());
            }
            Event::WindowEvent {
                event: WindowEvent::Moved(_),
                ..
            } => {
                ui.enqueue(|browser, _| browser.dismiss_popups());
            }
            Event::WindowEvent {
                event: WindowEvent::Focused(focused),
                ..
            } => {
                ui.enqueue(move |browser, _| {
                    if focused {
                        browser.restore_focus();
                    } else {
                        browser.dismiss_popups();
                    }
                });
            }
            _ => {}
        }
    });
}
