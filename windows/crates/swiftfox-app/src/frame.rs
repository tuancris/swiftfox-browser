//! Drop the native Windows title bar so tabs sit on the top edge, like Chrome.
//! Keep a thin resize border (WS_THICKFRAME) via WM_NCCALCSIZE.

use std::sync::atomic::{AtomicIsize, Ordering};
use tao::window::Window;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    FillRect, GetMonitorInfoW, GetStockObject, MonitorFromRect, HBRUSH, HDC, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, WHITE_BRUSH,
};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, IsIconic, IsZoomed, WM_ERASEBKGND};

static OLD_WNDPROC: AtomicIsize = AtomicIsize::new(0);

const GWL_STYLE: i32 = -16;
const GWLP_WNDPROC: i32 = -4;
const WS_CAPTION: isize = 0x00C0_0000;
const WS_THICKFRAME: isize = 0x0004_0000;
const WS_MINIMIZEBOX: isize = 0x0002_0000;
const WS_MAXIMIZEBOX: isize = 0x0001_0000;
const WS_SYSMENU: isize = 0x0008_0000;
const WS_CLIPCHILDREN: isize = 0x0200_0000;
const WM_NCCALCSIZE: u32 = 0x0083;
const SWP_NOMOVE: u32 = 0x0002;
const SWP_NOSIZE: u32 = 0x0001;
const SWP_NOZORDER: u32 = 0x0004;
const SWP_FRAMECHANGED: u32 = 0x0020;

extern "system" {
    fn GetWindowLongPtrW(hwnd: isize, index: i32) -> isize;
    fn SetWindowLongPtrW(hwnd: isize, index: i32, new: isize) -> isize;
    fn CallWindowProcW(prev: isize, hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
    fn DefWindowProcW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
    fn SetWindowPos(
        hwnd: isize,
        insert_after: isize,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        flags: u32,
    ) -> i32;
}

unsafe extern "system" fn wnd_proc(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize {
    if msg == WM_ERASEBKGND && erase_background(HWND(hwnd as _), WPARAM(wparam)) {
        return 1;
    }

    if msg == WM_NCCALCSIZE && wparam != 0 && lparam != 0 {
        // First field of NCCALCSIZE_PARAMS is rgrc[0] (the proposed client rect).
        // Leave the top flush so there is no caption row. Keep a 1px resize border
        // on the other edges, except when maximized.
        let rect = &mut *(lparam as *mut RECT);
        if !IsZoomed(HWND(hwnd as _)).as_bool() {
            rect.left += 1;
            rect.right -= 1;
            rect.bottom -= 1;
        } else {
            let monitor = MonitorFromRect(rect, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(monitor, &mut info).as_bool() {
                rect.left = rect.left.max(info.rcWork.left);
                rect.top = rect.top.max(info.rcWork.top);
                rect.right = rect.right.min(info.rcWork.right);
                rect.bottom = rect.bottom.min(info.rcWork.bottom);
            }
        }
        return 0;
    }

    let old = OLD_WNDPROC.load(Ordering::Relaxed);
    if old != 0 {
        CallWindowProcW(old, hwnd, msg, wparam, lparam)
    } else {
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

pub(crate) fn hwnd(window: &Window) -> HWND {
    use tao::platform::windows::WindowExtWindows;
    HWND(window.hwnd() as _)
}

pub(crate) fn client_size(window: &Window) -> Option<tao::dpi::PhysicalSize<u32>> {
    let hwnd = hwnd(window);
    let mut rect = RECT::default();
    unsafe {
        if IsIconic(hwnd).as_bool() || GetClientRect(hwnd, &mut rect).is_err() {
            return None;
        }
    }
    let width = u32::try_from(rect.right - rect.left).ok()?;
    let height = u32::try_from(rect.bottom - rect.top).ok()?;
    (width != 0 && height != 0).then_some(tao::dpi::PhysicalSize::new(width, height))
}

pub(crate) fn is_maximized(window: &Window) -> bool {
    unsafe { IsZoomed(hwnd(window)).as_bool() }
}

pub fn install(window: &Window) {
    let hwnd = hwnd(window).0 as isize;

    unsafe {
        let mut style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        style &= !WS_CAPTION;
        // WS_CLIPCHILDREN: erasing the frame must not paint over the native toolbar.
        style |= WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_SYSMENU | WS_CLIPCHILDREN;
        SetWindowLongPtrW(hwnd, GWL_STYLE, style);

        let prev = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, wnd_proc as *const () as isize);
        OLD_WNDPROC.store(prev, Ordering::Relaxed);

        SetWindowPos(
            hwnd,
            0,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED,
        );
    }
}

// A fresh child HWND may be exposed before Chromium submits its first frame.
pub fn install_page_background(host: HWND) {
    let _ = unsafe { SetWindowSubclass(host, Some(page_background_proc), 1, 0) };
}

unsafe extern "system" fn page_background_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if msg == WM_ERASEBKGND && erase_background(hwnd, wparam) {
        return LRESULT(1);
    }
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

fn erase_background(hwnd: HWND, wparam: WPARAM) -> bool {
    let mut rect = RECT::default();
    unsafe {
        GetClientRect(hwnd, &mut rect).is_ok()
            && FillRect(
                HDC(wparam.0 as _),
                &rect,
                HBRUSH(GetStockObject(WHITE_BRUSH).0),
            ) != 0
    }
}
