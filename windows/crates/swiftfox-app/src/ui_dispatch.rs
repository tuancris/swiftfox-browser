use crate::browser::{Browser, UserEvent};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use tao::event_loop::{ControlFlow, EventLoopProxy};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    KillTimer, PostThreadMessageW, SetTimer, MSG, WM_APP, WM_TIMER,
};

pub(crate) const DISPATCH_MESSAGE: u32 = WM_APP + 17;
const DISPATCH_TIMER: usize = 0x5346;

type Action = Box<dyn FnOnce(&mut Browser, &mut ControlFlow)>;

/// Wry creates a WebView2 controller by pumping Windows messages. Run that work
/// outside Tao's event callback so any nested events can safely queue more work.
pub(crate) struct UiDispatch {
    browser: RefCell<Option<Browser>>,
    proxy: RefCell<Option<EventLoopProxy<UserEvent>>>,
    actions: RefCell<VecDeque<Action>>,
    draining: Cell<bool>,
    flow: Cell<ControlFlow>,
    thread_id: u32,
    window: Cell<HWND>,
}

impl UiDispatch {
    pub(crate) fn new() -> Self {
        Self {
            browser: RefCell::new(None),
            proxy: RefCell::new(None),
            actions: RefCell::new(VecDeque::new()),
            draining: Cell::new(false),
            flow: Cell::new(ControlFlow::Wait),
            thread_id: unsafe { GetCurrentThreadId() },
            window: Cell::new(HWND::default()),
        }
    }

    pub(crate) fn start(&self, browser: Browser, proxy: EventLoopProxy<UserEvent>) {
        self.window.set(crate::frame::hwnd(browser.window()));
        self.browser.replace(Some(browser));
        self.proxy.replace(Some(proxy));
    }

    pub(crate) fn enqueue(&self, action: impl FnOnce(&mut Browser, &mut ControlFlow) + 'static) {
        let mut actions = self.actions.borrow_mut();
        let wake = actions.is_empty() && !self.draining.get();
        actions.push_back(Box::new(action));
        if wake {
            // Windows move/resize and system-menu loops can consume a thread
            // message without dispatching it. A window timer retries after exit.
            let _ = unsafe { SetTimer(self.window.get(), DISPATCH_TIMER, 16, None) };
            let result = unsafe {
                PostThreadMessageW(self.thread_id, DISPATCH_MESSAGE, WPARAM(0), LPARAM(0))
            };
            if let Err(error) = result {
                eprintln!("SwiftFox could not queue UI dispatch: {error}");
            }
        }
    }

    pub(crate) fn control_flow(&self) -> ControlFlow {
        self.flow.get()
    }

    /// Called with the live MSG pointer supplied by Tao's message hook.
    pub(crate) unsafe fn handle_message(&self, message: *const std::ffi::c_void) -> bool {
        let message = unsafe { &*message.cast::<MSG>() };
        let dispatch = message.message == DISPATCH_MESSAGE && message.hwnd.0.is_null();
        let retry = message.message == WM_TIMER
            && message.hwnd == self.window.get()
            && message.wParam.0 == DISPATCH_TIMER;
        if !dispatch && !retry {
            return false;
        }
        self.drain();
        true
    }

    fn drain(&self) {
        if self.draining.get() {
            return;
        }
        let _ = unsafe { KillTimer(self.window.get(), DISPATCH_TIMER) };
        if self.actions.borrow().is_empty() {
            return;
        }
        self.draining.set(true);
        let mut browser = self.browser.borrow_mut();
        let browser = browser
            .as_mut()
            .expect("browser initialized before the event loop");
        let mut flow = self.flow.get();
        while !matches!(flow, ControlFlow::ExitWithCode(_)) {
            let Some(action) = self.actions.borrow_mut().pop_front() else {
                break;
            };
            action(browser, &mut flow);
        }
        browser.pump(&mut flow);
        self.flow.set(flow);
        self.draining.set(false);
        self.wake();
    }

    fn wake(&self) {
        if let Some(proxy) = self.proxy.borrow().as_ref() {
            let _ = proxy.send_event(UserEvent::DispatchWake);
        }
    }
}
