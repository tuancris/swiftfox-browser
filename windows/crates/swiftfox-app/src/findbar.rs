//! Native "Find in page" bar (Ctrl+F). A thin Win32 strip between the toolbar
//! and the page: an edit box, a match counter and previous/next/close buttons.
//! It only sends events; the browser runs the search in the page.

use crate::browser::UserEvent;
use crate::hotkeys::{self, Hotkey};
use crate::toolbar::Command;
use std::cell::RefCell;
use tao::event_loop::EventLoopProxy;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, GetStockObject, SetBkMode,
    SetTextColor, DC_BRUSH, HBRUSH, HDC, HFONT, PAINTSTRUCT, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SetFocus, VK_CONTROL, VK_ESCAPE, VK_MENU, VK_RETURN, VK_SHIFT,
};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetClientRect, GetWindowTextLengthW, GetWindowTextW,
    LoadCursorW, RegisterClassExW, SendMessageW, SetWindowPos, SetWindowTextW, ShowWindow, HMENU,
    HWND_TOP, IDC_ARROW, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_CHAR, WM_COMMAND, WM_CTLCOLORSTATIC, WM_ERASEBKGND, WM_KEYDOWN, WM_PAINT, WM_SYSKEYDOWN,
    WNDCLASSEXW, WS_BORDER, WS_CHILD, WS_CLIPCHILDREN, WS_TABSTOP, WS_VISIBLE,
};

const CLASS: PCWSTR = w!("SwiftFoxFindBar");
const EDIT_ID: usize = 1;
const COUNT_ID: usize = 2;
const PREV_ID: usize = 3;
const NEXT_ID: usize = 4;
const CLOSE_ID: usize = 5;
const EN_CHANGE: u32 = 0x0300;
const BN_CLICKED: u32 = 0;
const ES_AUTOHSCROLL: u32 = 0x0080;
const SS_RIGHT: u32 = 0x0002;
const SS_CENTERIMAGE: u32 = 0x0200;
const BS_FLAT: u32 = 0x8000;
const EM_SETSEL: u32 = 0x00B1;
const EM_SETCUEBANNER: u32 = 0x1501;
const WM_SETFONT: u32 = 0x0030;
const BAR_HEIGHT: f64 = 38.0;

struct State {
    proxy: EventLoopProxy<UserEvent>,
    font: HFONT,
    background: HBRUSH,
    no_match: bool,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn send(event: UserEvent) {
    let proxy = STATE.with(|s| s.borrow().as_ref().map(|s| s.proxy.clone()));
    if let Some(proxy) = proxy {
        let _ = proxy.send_event(event);
    }
}

fn key_down(vk: u16) -> bool {
    unsafe { GetKeyState(i32::from(vk)) < 0 }
}

pub struct FindBar {
    hwnd: HWND,
    edit: HWND,
    count: HWND,
    buttons: [HWND; 3],
    parent: HWND,
}

impl FindBar {
    pub fn create(parent: HWND, proxy: EventLoopProxy<UserEvent>) -> windows::core::Result<Self> {
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let class = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(bar_proc),
                hInstance: instance.into(),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: CLASS,
                ..Default::default()
            };
            RegisterClassExW(&class);
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                CLASS,
                w!(""),
                WS_CHILD | WS_CLIPCHILDREN,
                0,
                0,
                10,
                10,
                parent,
                HMENU::default(),
                instance,
                None,
            )?;
            let child = |class: PCWSTR, text: PCWSTR, style: u32, id: usize| {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    class,
                    text,
                    WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style),
                    0,
                    0,
                    10,
                    10,
                    hwnd,
                    HMENU(id as _),
                    instance,
                    None,
                )
            };
            let edit = child(
                w!("EDIT"),
                w!(""),
                ES_AUTOHSCROLL | WS_BORDER.0 | WS_TABSTOP.0,
                EDIT_ID,
            )?;
            let count = child(w!("STATIC"), w!(""), SS_RIGHT | SS_CENTERIMAGE, COUNT_ID)?;
            let prev = child(w!("BUTTON"), w!("\u{2191}"), BS_FLAT, PREV_ID)?;
            let next = child(w!("BUTTON"), w!("\u{2193}"), BS_FLAT, NEXT_ID)?;
            let close = child(w!("BUTTON"), w!("\u{00D7}"), BS_FLAT, CLOSE_ID)?;
            let _ = SetWindowSubclass(edit, Some(edit_proc), 1, 0);
            SendMessageW(
                edit,
                EM_SETCUEBANNER,
                WPARAM(1),
                LPARAM(w!("Find in page").as_ptr() as isize),
            );
            STATE.with(|s| {
                *s.borrow_mut() = Some(State {
                    proxy,
                    font: HFONT::default(),
                    background: CreateSolidBrush(COLORREF(0x00FFFFFF)),
                    no_match: false,
                })
            });
            let bar = Self {
                hwnd,
                edit,
                count,
                buttons: [prev, next, close],
                parent,
            };
            bar.apply_font();
            Ok(bar)
        }
    }

    fn scale(&self) -> f64 {
        f64::from(unsafe { GetDpiForWindow(self.parent) }.max(96)) / 96.0
    }

    fn apply_font(&self) {
        let scale = self.scale();
        let font = crate::toolbar::gdi::font(-((13.0 * scale).round() as i32), 400, w!("Segoe UI"));
        let old = STATE.with(|s| {
            s.borrow_mut()
                .as_mut()
                .map(|s| std::mem::replace(&mut s.font, font))
        });
        for control in [
            self.edit,
            self.count,
            self.buttons[0],
            self.buttons[1],
            self.buttons[2],
        ] {
            unsafe { SendMessageW(control, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1)) };
        }
        if let Some(old) = old.filter(|f| !f.is_invalid()) {
            unsafe {
                let _ = DeleteObject(old);
            }
        }
    }

    /// Height in physical pixels for the current DPI.
    pub fn height(&self) -> u32 {
        (BAR_HEIGHT * self.scale()).round() as u32
    }

    /// Place the bar at `top` across the full client width and lay out its controls.
    pub fn place(&self, top: i32, width: i32) {
        let s = self.scale();
        let px = |v: f64| (v * s).round() as i32;
        let height = self.height() as i32;
        self.apply_font();
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOP,
                0,
                top,
                width,
                height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let button = px(28.0);
            let control_height = px(26.0);
            let y = (height - control_height) / 2;
            let mut x = width - px(10.0) - button;
            for (index, b) in self.buttons.iter().enumerate().rev() {
                let _ = SetWindowPos(*b, None, x, y, button, control_height, SWP_NOACTIVATE);
                x -= button + if index == 2 { px(8.0) } else { px(2.0) };
            }
            let count_width = px(76.0);
            x += button - count_width - px(4.0);
            let _ = SetWindowPos(
                self.count,
                None,
                x,
                y,
                count_width,
                control_height,
                SWP_NOACTIVATE,
            );
            let edit_width = px(260.0).min(x - px(16.0)).max(px(60.0));
            let _ = SetWindowPos(
                self.edit,
                None,
                x - px(8.0) - edit_width,
                y,
                edit_width,
                control_height,
                SWP_NOACTIVATE,
            );
        }
    }

    pub fn hide(&self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    pub fn focus(&self) {
        unsafe {
            let _ = SetFocus(self.edit);
            SendMessageW(self.edit, EM_SETSEL, WPARAM(0), LPARAM(-1));
        }
    }

    pub fn query(&self) -> String {
        unsafe {
            let len = GetWindowTextLengthW(self.edit).max(0) as usize;
            let mut buffer = vec![0u16; len + 1];
            let copied = GetWindowTextW(self.edit, &mut buffer).max(0) as usize;
            String::from_utf16_lossy(&buffer[..copied])
        }
    }

    /// `current`/`total` matches; `None` clears the counter.
    pub fn set_result(&self, result: Option<(u32, u32)>) {
        let (text, no_match) = match result {
            None => (String::new(), false),
            Some((0, _)) => ("No results".to_owned(), true),
            Some((current, total)) => (format!("{current}/{}", total.max(current)), false),
        };
        STATE.with(|s| {
            if let Some(s) = s.borrow_mut().as_mut() {
                s.no_match = no_match;
            }
        });
        unsafe {
            let _ = SetWindowTextW(self.count, &HSTRING::from(text));
        }
    }
}

unsafe extern "system" fn bar_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            let mut rect = RECT::default();
            let _ = GetClientRect(hwnd, &mut rect);
            let white = CreateSolidBrush(COLORREF(0x00FFFFFF));
            FillRect(dc, &rect, white);
            let _ = DeleteObject(white);
            let line = CreateSolidBrush(COLORREF(0x00E0DCDA));
            let bottom = RECT {
                top: rect.bottom - 1,
                ..rect
            };
            FillRect(dc, &bottom, line);
            let _ = DeleteObject(line);
            let _ = EndPaint(hwnd, &ps);
            return LRESULT(0);
        }
        WM_CTLCOLORSTATIC => {
            let dc = HDC(wparam.0 as _);
            let (no_match, brush) = STATE
                .with(|s| s.borrow().as_ref().map(|s| (s.no_match, s.background)))
                .unwrap_or((false, HBRUSH(GetStockObject(DC_BRUSH).0)));
            SetTextColor(dc, COLORREF(if no_match { 0x002F2FC5 } else { 0x00686360 }));
            SetBkMode(dc, TRANSPARENT);
            return LRESULT(brush.0 as isize);
        }
        WM_COMMAND => {
            let id = wparam.0 & 0xFFFF;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
            match (id, code) {
                (EDIT_ID, EN_CHANGE) => send(UserEvent::FindQuery),
                (PREV_ID, BN_CLICKED) => send(UserEvent::FindStep { backwards: true }),
                (NEXT_ID, BN_CLICKED) => send(UserEvent::FindStep { backwards: false }),
                (CLOSE_ID, BN_CLICKED) => send(UserEvent::FindClose),
                _ => {}
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe extern "system" fn edit_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    match msg {
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let vk = wparam.0 as u32;
            let ctrl = key_down(VK_CONTROL.0);
            let shift = key_down(VK_SHIFT.0);
            let alt = key_down(VK_MENU.0);
            if vk == u32::from(VK_RETURN.0) {
                send(UserEvent::FindStep { backwards: shift });
                return LRESULT(0);
            }
            if vk == u32::from(VK_ESCAPE.0) {
                send(UserEvent::FindClose);
                return LRESULT(0);
            }
            if ctrl && !alt && !shift && vk == 0x41 {
                SendMessageW(hwnd, EM_SETSEL, WPARAM(0), LPARAM(-1)); // Ctrl+A
                return LRESULT(0);
            }
            match hotkeys::from_key(vk, ctrl, shift, alt) {
                Some(Hotkey::Find) => {
                    SendMessageW(hwnd, EM_SETSEL, WPARAM(0), LPARAM(-1));
                    return LRESULT(0);
                }
                Some(Hotkey::FindNext) => {
                    send(UserEvent::FindStep { backwards: false });
                    return LRESULT(0);
                }
                Some(Hotkey::FindPrevious) => {
                    send(UserEvent::FindStep { backwards: true });
                    return LRESULT(0);
                }
                Some(hotkey) => {
                    send(UserEvent::Command(Command::Hotkey(hotkey)));
                    return LRESULT(0);
                }
                None => {}
            }
        }
        // Enter, Escape, Ctrl+A: handled above, don't beep.
        WM_CHAR if matches!(wparam.0, 0x0D | 0x1B | 0x01) => return LRESULT(0),
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}
