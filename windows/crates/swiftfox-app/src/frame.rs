//! Drop the native Windows title bar so tabs sit on the top edge, like Chrome.
//! Keep a thin resize border (WS_THICKFRAME) via WM_NCCALCSIZE.

use tao::window::Window;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    FillRect, GetMonitorInfoW, GetStockObject, MonitorFromWindow, HBRUSH, HDC, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, WHITE_BRUSH,
};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, IsIconic, IsZoomed, MINMAXINFO, WM_ERASEBKGND, WM_GETMINMAXINFO, WM_NCCALCSIZE,
};

const GWL_STYLE: i32 = -16;
const WS_CAPTION: isize = 0x00C0_0000;
const WS_THICKFRAME: isize = 0x0004_0000;
const WS_MINIMIZEBOX: isize = 0x0002_0000;
const WS_MAXIMIZEBOX: isize = 0x0001_0000;
const WS_SYSMENU: isize = 0x0008_0000;
const WS_CLIPCHILDREN: isize = 0x0200_0000;
const SWP_NOMOVE: u32 = 0x0002;
const SWP_NOSIZE: u32 = 0x0001;
const SWP_NOZORDER: u32 = 0x0004;
const SWP_FRAMECHANGED: u32 = 0x0020;

extern "system" {
    fn GetWindowLongPtrW(hwnd: isize, index: i32) -> isize;
    fn SetWindowLongPtrW(hwnd: isize, index: i32, new: isize) -> isize;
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

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND if erase_background(hwnd, wparam) => return LRESULT(1),
        WM_GETMINMAXINFO if lparam.0 != 0 => {
            // Let tao set the normal resize constraints first.
            let result = DefSubclassProc(hwnd, msg, wparam, lparam);
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(monitor, &mut info).as_bool() {
                // Keep the outer window out of the taskbar area as well as its client.
                // A screen-sized outer HWND can make the shell hide the taskbar.
                let limits = &mut *(lparam.0 as *mut MINMAXINFO);
                limits.ptMaxPosition.x = info.rcWork.left - info.rcMonitor.left;
                limits.ptMaxPosition.y = info.rcWork.top - info.rcMonitor.top;
                limits.ptMaxSize.x = info.rcWork.right - info.rcWork.left;
                limits.ptMaxSize.y = info.rcWork.bottom - info.rcWork.top;
            }
            return result;
        }
        WM_NCCALCSIZE if wparam.0 != 0 && lparam.0 != 0 => {
            let rect = &mut *(lparam.0 as *mut RECT);
            if !IsZoomed(hwnd).as_bool() {
                rect.left += 1;
                rect.right -= 1;
                rect.bottom -= 1;
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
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

        let _ = SetWindowSubclass(HWND(hwnd as _), Some(wnd_proc), 1, 0);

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
