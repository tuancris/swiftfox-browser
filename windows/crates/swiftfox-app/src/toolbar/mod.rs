//! Native Win32 toolbar: tab strip, navigation row, omnibox, bookmarks bar and
//! the New Tab page. Drawn with GDI, so it costs no extra WebView2 process.
//!
//! Re-entrancy rule: window procedures borrow `STATE` only for short, non-pumping
//! work. Anything that can run a nested message loop (menus, focus changes,
//! SetWindowText, SetWindowPos, message boxes) happens after the borrow ends.
//! The toolbar never touches `Browser` directly: it sends `Command`s through the
//! event loop proxy.

pub mod gdi;
pub mod layout;
pub mod model;
mod paint;

use crate::browser::UserEvent;
use crate::hotkeys::{self, Hotkey};
use gdi::{Fonts, Icon, Palette};
use layout::{Hit, Layout};
pub use model::{Command, MenuAction, Model, TabView};
use model::{Row, RowKind};
use std::cell::{Cell, RefCell};
use tao::event_loop::EventLoopProxy;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, ClientToScreen, CreateCompatibleBitmap, CreateCompatibleDC,
    CreateSolidBrush, DeleteDC, DeleteObject, EndPaint, GetDC, GetTextMetricsW, InvalidateRect,
    ReleaseDC, SelectObject, SetBkColor, SetTextColor, SetViewportOrgEx, HBRUSH, HDC, PAINTSTRUCT,
    SRCCOPY, TEXTMETRICW,
};
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE,
    TRACKMOUSEEVENT, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_MENU, VK_RETURN, VK_SHIFT, VK_UP,
};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
    GetWindowTextLengthW, GetWindowTextW, IsWindowVisible, IsZoomed, KillTimer, LoadCursorW,
    MessageBoxW, PostMessageW, RegisterClassExW, SendMessageW, SetTimer, SetWindowPos,
    SetWindowTextW, ShowWindow, TrackPopupMenuEx, CS_DBLCLKS, CS_DROPSHADOW, HMENU, HTCAPTION,
    HWND_TOP, IDC_ARROW, IDYES, MB_ICONQUESTION, MB_ICONWARNING, MB_OK, MB_YESNO, MENU_ITEM_FLAGS,
    MF_CHECKED, MF_GRAYED, MF_SEPARATOR, MF_STRING, SC_CLOSE, SC_MAXIMIZE, SC_MINIMIZE, SC_RESTORE,
    SWP_NOACTIVATE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, TPM_RETURNCMD, TPM_RIGHTALIGN,
    TPM_TOPALIGN, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CHAR, WM_COMMAND, WM_CTLCOLOREDIT,
    WM_ERASEBKGND, WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_NCLBUTTONDOWN, WM_PAINT, WM_RBUTTONUP,
    WM_SETFOCUS, WM_SYSCHAR, WM_SYSCOMMAND, WM_SYSKEYDOWN, WM_TIMER, WNDCLASSEXW, WS_CHILD,
    WS_CLIPCHILDREN, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE,
};

const TOOLBAR_CLASS: PCWSTR = w!("SwiftFoxToolbar");
const POPUP_CLASS: PCWSTR = w!("SwiftFoxSuggestions");
const EDIT_ID: usize = 0x5346;
const ANIMATION_TIMER: usize = 1;
const START_PAGE_HINT: PCWSTR = w!("Search Google or type a URL");

// Edit-control messages, kept as plain numbers (stable since Windows 95/XP).
const EM_GETSEL: u32 = 0x00B0;
const EM_SETSEL: u32 = 0x00B1;
const EM_REPLACESEL: u32 = 0x00C2;
const EM_SETCUEBANNER: u32 = 0x1501;
const EN_CHANGE: u32 = 0x0300;
const ES_AUTOHSCROLL: u32 = 0x0080;
const WM_SETFONT: u32 = 0x0030;
const WM_COPY: u32 = 0x0301;
const WM_MOUSELEAVE: u32 = 0x02A3;
const MA_NOACTIVATE: isize = 3;

struct State {
    hwnd: HWND,
    parent: HWND,
    edit: HWND,
    popup: HWND,
    proxy: EventLoopProxy<UserEvent>,
    model: Model,
    layout: Layout,
    palette: Palette,
    fonts: Fonts,
    scale: f64,
    width: i32,
    height: i32,
    edit_brush: HBRUSH,
    edit_brush_focus: HBRUSH,
    app_icon: Option<Icon>,
    hover: Hit,
    pressed: Hit,
    tracking: bool,
    popup_tracking: bool,
    focused: bool,
    /// The user has typed into the omnibox; state updates must not overwrite it.
    editing: bool,
    typed: String,
    rows: Vec<Row>,
    selected: Option<usize>,
    popup_hover: Option<usize>,
    step: u32,
    animating: bool,
}

impl Drop for State {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.edit_brush);
            let _ = DeleteObject(self.edit_brush_focus);
        }
    }
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    /// Set while the toolbar itself changes the omnibox text.
    static QUIET: Cell<bool> = const { Cell::new(false) };
    /// A WM_PAINT arrived while the state was borrowed.
    static MISSED_PAINT: Cell<bool> = const { Cell::new(false) };
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    let mut repaint = None;
    let result = STATE.with(|cell| {
        let mut guard = cell.try_borrow_mut().ok()?;
        let state = guard.as_mut()?;
        let result = f(state);
        if MISSED_PAINT.replace(false) {
            repaint = Some((state.hwnd, state.popup));
        }
        Some(result)
    });
    if let Some((toolbar, popup)) = repaint {
        invalidate(toolbar);
        invalidate(popup);
    }
    result
}

fn invalidate(hwnd: HWND) {
    let _ = unsafe { InvalidateRect(hwnd, None, BOOL(0)) };
}

fn send(proxy: &EventLoopProxy<UserEvent>, command: Command) {
    let _ = proxy.send_event(UserEvent::Command(command));
}

fn scale_for(hwnd: HWND) -> f64 {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    f64::from(if dpi == 0 { 96 } else { dpi }) / 96.0
}

fn point(lparam: LPARAM) -> (i32, i32) {
    let x = (lparam.0 & 0xFFFF) as u16 as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
    (x, y)
}

fn key_down(vk: u16) -> bool {
    unsafe { GetKeyState(i32::from(vk)) < 0 }
}

fn display_text(model: &Model) -> String {
    if model.start_page {
        String::new()
    } else {
        model.url.clone()
    }
}

fn edit_text(edit: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(edit).max(0) as usize;
        let mut buffer = vec![0u16; len + 1];
        let got = GetWindowTextW(edit, &mut buffer).max(0) as usize;
        String::from_utf16_lossy(&buffer[..got.min(len)])
    }
}

fn set_edit_text(edit: HWND, text: &str) {
    if edit_text(edit) == text {
        return;
    }
    QUIET.set(true);
    let _ = unsafe { SetWindowTextW(edit, &HSTRING::from(text)) };
    QUIET.set(false);
}

fn select_all(edit: HWND) {
    unsafe {
        SendMessageW(edit, EM_SETSEL, WPARAM(0), LPARAM(-1));
    }
}

fn hide_popup(popup: HWND) {
    unsafe {
        if IsWindowVisible(popup).as_bool() {
            let _ = ShowWindow(popup, SW_HIDE);
        }
    }
}

impl State {
    fn relayout(&mut self) {
        let edit_height = self.line_height();
        let small = self.fonts.small;
        let dc = unsafe { GetDC(self.hwnd) };
        self.layout = layout::compute(
            self.width,
            self.height,
            self.scale,
            &self.model,
            edit_height,
            |text| gdi::text_width(dc, text, small),
        );
        unsafe {
            ReleaseDC(self.hwnd, dc);
        }
    }

    fn line_height(&self) -> i32 {
        let mut metrics = TEXTMETRICW::default();
        unsafe {
            let dc = GetDC(self.hwnd);
            let old = SelectObject(dc, self.fonts.omnibox);
            let _ = GetTextMetricsW(dc, &mut metrics);
            SelectObject(dc, old);
            ReleaseDC(self.hwnd, dc);
        }
        if metrics.tmHeight > 0 {
            metrics.tmHeight
        } else {
            (20.0 * self.scale) as i32
        }
    }

    fn set_hover(&mut self, hit: Hit) {
        if self.hover != hit {
            self.hover = hit;
            invalidate(self.hwnd);
        }
    }

    fn tab_id(&self, index: usize) -> Option<uuid::Uuid> {
        self.model.tabs.get(index).map(|tab| tab.id)
    }

    fn screen(&self, x: i32, y: i32) -> (i32, i32) {
        let mut p = POINT { x, y };
        unsafe {
            let _ = ClientToScreen(self.hwnd, &mut p);
        }
        (p.x, p.y)
    }

    fn sync_animation(&mut self) {
        let wanted = self.model.any_loading();
        if wanted && !self.animating {
            self.step = 0;
            unsafe {
                SetTimer(self.hwnd, ANIMATION_TIMER, 33, None);
            }
        } else if !wanted && self.animating {
            let _ = unsafe { KillTimer(self.hwnd, ANIMATION_TIMER) };
        }
        self.animating = wanted;
    }
}

/// Handle to the native toolbar. One per window (each window is its own process).
pub struct Toolbar {
    hwnd: HWND,
    edit: HWND,
    popup: HWND,
    parent: HWND,
}

impl Toolbar {
    pub fn create(
        parent: HWND,
        proxy: EventLoopProxy<UserEvent>,
        incognito: bool,
    ) -> windows::core::Result<Self> {
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let cursor = LoadCursorW(None, IDC_ARROW)?;
            let mut class = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_DBLCLKS,
                lpfnWndProc: Some(toolbar_proc),
                hInstance: instance.into(),
                hCursor: cursor,
                lpszClassName: TOOLBAR_CLASS,
                ..Default::default()
            };
            // Fails harmlessly if already registered.
            RegisterClassExW(&class);
            class.style = CS_DROPSHADOW;
            class.lpfnWndProc = Some(popup_proc);
            class.lpszClassName = POPUP_CLASS;
            RegisterClassExW(&class);

            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                TOOLBAR_CLASS,
                w!(""),
                WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN,
                0,
                0,
                100,
                100,
                parent,
                HMENU::default(),
                instance,
                None,
            )?;
            let edit = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("EDIT"),
                w!(""),
                WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_AUTOHSCROLL),
                0,
                0,
                10,
                10,
                hwnd,
                HMENU(EDIT_ID as _),
                instance,
                None,
            )?;
            let popup = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                POPUP_CLASS,
                w!(""),
                WS_POPUP,
                0,
                0,
                10,
                10,
                parent,
                HMENU::default(),
                instance,
                None,
            )?;
            let _ = SetWindowSubclass(edit, Some(edit_proc), 1, 0);
            SendMessageW(
                edit,
                EM_SETCUEBANNER,
                WPARAM(1),
                LPARAM(START_PAGE_HINT.as_ptr() as isize),
            );

            let palette = Palette::new(incognito);
            let scale = scale_for(parent);
            let fonts = Fonts::new((scale * 96.0).round() as u32);
            let omnibox_font = fonts.omnibox;
            let state = State {
                hwnd,
                parent,
                edit,
                popup,
                proxy,
                model: Model {
                    incognito,
                    ..Default::default()
                },
                layout: Layout::default(),
                palette,
                fonts,
                scale,
                width: 100,
                height: 100,
                edit_brush: CreateSolidBrush(palette.omnibox),
                edit_brush_focus: CreateSolidBrush(palette.omnibox_focus),
                app_icon: Icon::from_png(include_bytes!("../../assets/swiftfox-icon.png")),
                hover: Hit::Nothing,
                pressed: Hit::Nothing,
                tracking: false,
                popup_tracking: false,
                focused: false,
                editing: false,
                typed: String::new(),
                rows: Vec::new(),
                selected: None,
                popup_hover: None,
                step: 0,
                animating: false,
            };
            STATE.with(|cell| *cell.borrow_mut() = Some(state));
            SendMessageW(edit, WM_SETFONT, WPARAM(omnibox_font.0 as usize), LPARAM(0));
            Ok(Self {
                hwnd,
                edit,
                popup,
                parent,
            })
        }
    }

    /// Height of the toolbar (tab strip + navigation row + optional bookmarks bar).
    pub fn chrome_height(&self, bookmarks: bool) -> i32 {
        layout::chrome_height(scale_for(self.parent), bookmarks)
    }

    /// Size the toolbar window. On the New Tab page it covers the whole client area.
    pub fn set_bounds(&self, width: i32, height: i32) {
        let scale = scale_for(self.parent);
        let mut old_fonts = None;
        let result = with(|s| {
            let resized = s.width != width || s.height != height;
            s.width = width;
            s.height = height;
            let mut new_font = None;
            if (s.scale - scale).abs() > f64::EPSILON {
                s.scale = scale;
                old_fonts = Some(std::mem::replace(
                    &mut s.fonts,
                    Fonts::new((scale * 96.0).round() as u32),
                ));
                new_font = Some(s.fonts.omnibox);
            }
            s.relayout();
            (resized, new_font, s.layout.edit)
        });
        let Some((resized, new_font, edit)) = result else {
            return;
        };
        hide_popup(self.popup);
        unsafe {
            if resized {
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND::default(),
                    0,
                    0,
                    width,
                    height,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            if let Some(font) = new_font {
                SendMessageW(self.edit, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
            }
            self.place_edit(edit);
        }
        drop(old_fonts);
        invalidate(self.hwnd);
    }

    unsafe fn place_edit(&self, r: RECT) {
        let _ = SetWindowPos(
            self.edit,
            HWND::default(),
            r.left,
            r.top,
            (r.right - r.left).max(1),
            (r.bottom - r.top).max(1),
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }

    pub fn update(&self, model: Model) {
        let result = with(|s| {
            let tab_changed = s.model.active != model.active;
            s.model = model;
            s.relayout();
            if tab_changed {
                s.editing = false;
                s.rows.clear();
                s.selected = None;
            }
            s.sync_animation();
            invalidate(s.hwnd);
            let text = (!s.editing || !s.focused).then(|| display_text(&s.model));
            (text, s.layout.edit, tab_changed, s.focused)
        });
        let Some((text, edit, tab_changed, focused)) = result else {
            return;
        };
        unsafe { self.place_edit(edit) };
        if let Some(text) = text {
            let changed = edit_text(self.edit) != text;
            set_edit_text(self.edit, &text);
            if changed && focused {
                select_all(self.edit);
            }
        }
        if tab_changed {
            hide_popup(self.popup);
        }
    }

    pub fn focus_omnibox(&self) {
        unsafe {
            let _ = SetFocus(self.edit);
        }
        select_all(self.edit);
    }

    pub fn omnibox_focused(&self) -> bool {
        unsafe { GetFocus() == self.edit }
    }

    pub fn set_suggestions(&self, query: &str, found: Vec<(String, String, &'static str)>) {
        let rows = model::suggestion_rows(query, found);
        if rows.is_empty() || !self.omnibox_focused() {
            with(|s| {
                s.rows.clear();
                s.selected = None;
            });
            hide_popup(self.popup);
            return;
        }
        let placement = with(|s| {
            if s.typed.trim() != query.trim() {
                return None;
            }
            let count = rows.len();
            s.rows = rows;
            s.selected = None;
            s.popup_hover = None;
            let o = s.layout.omnibox;
            let (x, y) = s.screen(o.left, o.bottom + (2.0 * s.scale) as i32);
            Some((
                x,
                y,
                o.right - o.left,
                paint::suggestions_height(s.scale, count),
            ))
        })
        .flatten();
        if let Some((x, y, width, height)) = placement {
            unsafe {
                let _ = SetWindowPos(
                    self.popup,
                    HWND_TOP,
                    x,
                    y,
                    width,
                    height,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
            invalidate(self.popup);
        }
    }

    /// Close the suggestions dropdown (window moved, tab switched, page clicked).
    pub fn dismiss(&self) {
        with(|s| {
            s.rows.clear();
            s.selected = None;
        });
        hide_popup(self.popup);
    }

    pub fn alert(&self, text: &str) {
        unsafe {
            MessageBoxW(
                self.parent,
                &HSTRING::from(text),
                w!("SwiftFox"),
                MB_OK | MB_ICONWARNING,
            );
        }
    }

    pub fn confirm(&self, text: &str) -> bool {
        unsafe {
            MessageBoxW(
                self.parent,
                &HSTRING::from(text),
                w!("SwiftFox"),
                MB_YESNO | MB_ICONQUESTION,
            ) == IDYES
        }
    }

    /// The omnibox text cannot be opened (e.g. a `javascript:` or `file:` URL).
    pub fn invalid_address(&self) {
        unsafe {
            let _ = MessageBeep(MB_ICONWARNING);
        }
        self.focus_omnibox();
    }

    #[cfg(test)]
    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    /// Centre of the "+" button, in physical client coordinates.
    #[cfg(test)]
    pub fn new_tab_point(&self) -> (i32, i32) {
        with(|s| {
            let r = s.layout.new_tab;
            ((r.left + r.right) / 2, (r.top + r.bottom) / 2)
        })
        .unwrap_or_default()
    }

    /// Simulate a left click at physical client coordinates (desktop tests).
    #[cfg(test)]
    pub fn click(&self, x: i32, y: i32) {
        let coords = LPARAM(((y as u16 as isize) << 16) | (x as u16 as isize));
        unsafe {
            let _ = PostMessageW(self.hwnd, WM_MOUSEMOVE, WPARAM(0), coords);
            let _ = PostMessageW(self.hwnd, WM_LBUTTONDOWN, WPARAM(1), coords);
            let _ = PostMessageW(self.hwnd, WM_LBUTTONUP, WPARAM(0), coords);
        }
    }
}

// ---------------------------------------------------------------------------
// Toolbar window procedure
// ---------------------------------------------------------------------------

unsafe extern "system" fn toolbar_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            paint_toolbar(hwnd);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (x, y) = point(lparam);
            with(|s| {
                if !s.tracking {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    s.tracking = TrackMouseEvent(&mut track).is_ok();
                }
                let hit = s.layout.hit(x, y);
                s.set_hover(hit);
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            with(|s| {
                s.tracking = false;
                s.set_hover(Hit::Nothing);
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let (x, y) = point(lparam);
            mouse_down(hwnd, x, y);
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let (x, y) = point(lparam);
            mouse_up(x, y);
            return LRESULT(0);
        }
        WM_LBUTTONDBLCLK => {
            let (x, y) = point(lparam);
            if let Some((Hit::Drag, parent)) = with(|s| (s.layout.hit(x, y), s.parent)) {
                toggle_maximize(parent);
            } else {
                mouse_down(hwnd, x, y);
            }
            return LRESULT(0);
        }
        WM_MBUTTONUP => {
            let (x, y) = point(lparam);
            let target = with(|s| match s.layout.hit(x, y) {
                Hit::Tab(i) | Hit::TabClose(i) => s.tab_id(i).map(|id| (s.proxy.clone(), id)),
                _ => None,
            })
            .flatten();
            if let Some((proxy, id)) = target {
                send(&proxy, Command::CloseTab(id));
            }
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            let (x, y) = point(lparam);
            let target = with(|s| match s.layout.hit(x, y) {
                Hit::Tab(i) | Hit::TabClose(i) => {
                    Some((s.proxy.clone(), s.model.clone(), i, s.screen(x, y)))
                }
                _ => None,
            })
            .flatten();
            if let Some((proxy, model, index, (sx, sy))) = target {
                if let Some(command) = tab_menu(hwnd, &model, index, sx, sy) {
                    send(&proxy, command);
                }
            }
            return LRESULT(0);
        }
        WM_TIMER if wparam.0 == ANIMATION_TIMER => {
            with(|s| {
                s.step = s.step.wrapping_add(1);
                let r = s.layout.chrome_rect();
                let _ = InvalidateRect(s.hwnd, Some(&r), BOOL(0));
            });
            return LRESULT(0);
        }
        WM_COMMAND => {
            let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
            let id = wparam.0 & 0xFFFF;
            if id == EDIT_ID && code == EN_CHANGE && !QUIET.get() {
                omnibox_changed();
            }
            return LRESULT(0);
        }
        WM_CTLCOLOREDIT => {
            let dc = HDC(wparam.0 as _);
            if let Some(brush) = with(|s| {
                let (bg, brush) = if s.focused {
                    (s.palette.omnibox_focus, s.edit_brush_focus)
                } else {
                    (s.palette.omnibox, s.edit_brush)
                };
                SetTextColor(dc, s.palette.text);
                SetBkColor(dc, bg);
                brush
            }) {
                return LRESULT(brush.0 as isize);
            }
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let vk = wparam.0 as u32;
            let shortcut = hotkeys::from_key(
                vk,
                key_down(VK_CONTROL.0),
                key_down(VK_SHIFT.0),
                key_down(VK_MENU.0),
            );
            if let Some(hotkey) = shortcut {
                if let Some(proxy) = with(|s| s.proxy.clone()) {
                    send(&proxy, Command::Hotkey(hotkey));
                }
                return LRESULT(0);
            }
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe fn paint_toolbar(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(hwnd, &mut ps);
    let painted = with(|s| {
        let r = ps.rcPaint;
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        if w <= 0 || h <= 0 {
            return;
        }
        let mem = CreateCompatibleDC(dc);
        let bitmap = CreateCompatibleBitmap(dc, w, h);
        let old = SelectObject(mem, bitmap);
        let _ = SetViewportOrgEx(mem, -r.left, -r.top, None);
        let visual = paint::Visual {
            hover: s.hover,
            pressed: s.pressed,
            omnibox_focused: s.focused,
            step: s.step,
            app_icon: s.app_icon.as_ref(),
        };
        if s.model.start_page {
            paint::start_page(
                mem,
                &s.layout,
                &s.palette,
                &s.fonts,
                &visual,
                s.model.incognito,
            );
        } else if s.height > s.layout.chrome_bottom {
            let below = RECT {
                left: 0,
                top: s.layout.chrome_bottom,
                right: s.width,
                bottom: s.height,
            };
            gdi::fill(mem, below, s.palette.page);
        }
        paint::chrome(mem, &s.layout, &s.model, &s.palette, &s.fonts, &visual);
        let _ = BitBlt(dc, r.left, r.top, w, h, mem, r.left, r.top, SRCCOPY);
        SelectObject(mem, old);
        let _ = DeleteObject(bitmap);
        let _ = DeleteDC(mem);
    });
    if painted.is_none() {
        MISSED_PAINT.set(true);
    }
    let _ = EndPaint(hwnd, &ps);
}

fn toggle_maximize(parent: HWND) {
    let command = if unsafe { IsZoomed(parent) }.as_bool() {
        SC_RESTORE
    } else {
        SC_MAXIMIZE
    };
    let _ = unsafe { PostMessageW(parent, WM_SYSCOMMAND, WPARAM(command as usize), LPARAM(0)) };
}

unsafe fn mouse_down(hwnd: HWND, x: i32, y: i32) {
    let Some((hit, parent, proxy, edit, tab)) = with(|s| {
        let hit = s.layout.hit(x, y);
        let tab = match hit {
            Hit::Tab(i) => s.tab_id(i),
            _ => None,
        };
        (hit, s.parent, s.proxy.clone(), s.edit, tab)
    }) else {
        return;
    };
    match hit {
        Hit::Drag => {
            // Hand the drag to Windows: moving, Aero Snap and shake all work.
            let (sx, sy) = with(|s| s.screen(x, y)).unwrap_or((x, y));
            let _ = ReleaseCapture();
            let coords = ((sy as u16 as isize) << 16) | (sx as u16 as isize);
            SendMessageW(
                parent,
                WM_NCLBUTTONDOWN,
                WPARAM(HTCAPTION as usize),
                LPARAM(coords),
            );
        }
        Hit::Tab(_) => {
            // Chrome selects on press, not release.
            if let Some(id) = tab {
                send(&proxy, Command::SelectTab(id));
            }
        }
        Hit::Omnibox | Hit::StartSearch => {
            let _ = SetFocus(edit);
            select_all(edit);
        }
        Hit::Nothing => {}
        _ => {
            with(|s| {
                s.pressed = hit;
                invalidate(s.hwnd);
            });
            SetCapture(hwnd);
        }
    }
}

unsafe fn mouse_up(x: i32, y: i32) {
    let Some((pressed, hit, model, layout, parent, proxy, edit, site_pos, menu_pos)) = with(|s| {
        let pressed = std::mem::replace(&mut s.pressed, Hit::Nothing);
        if pressed != Hit::Nothing {
            invalidate(s.hwnd);
        }
        let site = s.screen(s.layout.site.left, s.layout.omnibox.bottom);
        let menu = s.screen(s.layout.menu.right, s.layout.menu.bottom);
        (
            pressed,
            s.layout.hit(x, y),
            s.model.clone(),
            s.layout.clone(),
            s.parent,
            s.proxy.clone(),
            s.edit,
            site,
            menu,
        )
    }) else {
        return;
    };
    let _ = ReleaseCapture();
    if pressed == Hit::Nothing || pressed != hit {
        return;
    }
    let _ = layout;
    let command = match hit {
        Hit::TabClose(i) => model.tabs.get(i).map(|t| Command::CloseTab(t.id)),
        Hit::NewTab => Some(Command::NewTab),
        Hit::Minimize => {
            let _ = PostMessageW(
                parent,
                WM_SYSCOMMAND,
                WPARAM(SC_MINIMIZE as usize),
                LPARAM(0),
            );
            None
        }
        Hit::Maximize => {
            toggle_maximize(parent);
            None
        }
        Hit::Close => {
            let _ = PostMessageW(parent, WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0));
            None
        }
        Hit::Back => model.can_back.then_some(Command::Back),
        Hit::Forward => model.can_forward.then_some(Command::Forward),
        Hit::Reload => (!model.start_page).then_some(Command::Reload),
        Hit::Home => Some(Command::Home),
        Hit::Star => Some(Command::ToggleBookmark),
        Hit::Bookmark(i) => model
            .bookmarks
            .get(i)
            .map(|(_, url)| Command::Navigate(url.clone())),
        Hit::Menu => {
            let toolbar = with(|s| s.hwnd).unwrap_or_default();
            main_menu(toolbar, &model, menu_pos.0, menu_pos.1)
        }
        Hit::Site => {
            let toolbar = with(|s| s.hwnd).unwrap_or_default();
            site_menu(toolbar, &model, edit, site_pos.0, site_pos.1);
            None
        }
        _ => None,
    };
    if let Some(command) = command {
        send(&proxy, command);
    }
}

// ---------------------------------------------------------------------------
// Native popup menus
// ---------------------------------------------------------------------------

struct MenuBuilder {
    menu: HMENU,
}

impl MenuBuilder {
    fn new() -> Option<Self> {
        unsafe { CreatePopupMenu() }.ok().map(|menu| Self { menu })
    }

    fn item(&self, id: usize, text: &str, flags: MENU_ITEM_FLAGS) {
        unsafe {
            let _ = AppendMenuW(self.menu, MF_STRING | flags, id, &HSTRING::from(text));
        }
    }

    fn separator(&self) {
        unsafe {
            let _ = AppendMenuW(self.menu, MF_SEPARATOR, 0, PCWSTR::null());
        }
    }

    /// Shows the menu and returns the chosen item id (0 = dismissed).
    fn show(self, owner: HWND, x: i32, y: i32, right_align: bool) -> usize {
        let mut flags = TPM_RETURNCMD | TPM_TOPALIGN;
        if right_align {
            flags |= TPM_RIGHTALIGN;
        }
        let chosen = unsafe { TrackPopupMenuEx(self.menu, flags.0, x, y, owner, None) };
        unsafe {
            let _ = DestroyMenu(self.menu);
        }
        chosen.0.max(0) as usize
    }
}

fn flag(on: bool, value: MENU_ITEM_FLAGS) -> MENU_ITEM_FLAGS {
    if on {
        value
    } else {
        MENU_ITEM_FLAGS(0)
    }
}

fn main_menu(owner: HWND, model: &Model, x: i32, y: i32) -> Option<Command> {
    let menu = MenuBuilder::new()?;
    let none = MENU_ITEM_FLAGS(0);
    let zoom = (model.zoom * 100.0).round() as i32;
    menu.item(1, "New tab\tCtrl+T", none);
    menu.item(2, "Reopen closed tab\tCtrl+Shift+T", none);
    menu.item(3, "New window\tCtrl+N", none);
    menu.item(4, "New Incognito window\tCtrl+Shift+N", none);
    menu.separator();
    menu.item(5, "History\tCtrl+H", none);
    menu.item(6, "Bookmarks\tCtrl+Shift+O", none);
    menu.item(15, "Passwords", none);
    menu.item(16, "Downloads\tCtrl+J", none);
    menu.separator();
    menu.item(7, "Zoom in\tCtrl++", flag(model.start_page, MF_GRAYED));
    menu.item(8, "Zoom out\tCtrl+-", flag(model.start_page, MF_GRAYED));
    menu.item(
        9,
        &format!("Reset zoom ({zoom}%)\tCtrl+0"),
        flag(model.start_page || zoom == 100, MF_GRAYED),
    );
    menu.separator();
    menu.item(
        17,
        "Find in page…\tCtrl+F",
        flag(model.start_page, MF_GRAYED),
    );
    menu.item(
        19,
        "Copy page link\tCtrl+Shift+C",
        flag(!model.can_bookmark, MF_GRAYED),
    );
    menu.item(21, "Copy clean link", flag(!model.can_bookmark, MF_GRAYED));
    menu.item(10, "Print…\tCtrl+P", flag(model.start_page, MF_GRAYED));
    menu.item(
        18,
        "Developer tools\tF12",
        flag(model.start_page, MF_GRAYED),
    );
    menu.separator();
    menu.item(20, "Sleep background tabs", none);
    if !model.incognito {
        menu.item(11, "Clear history…", none);
    }
    menu.item(
        12,
        "Show bookmarks bar\tCtrl+Shift+B",
        flag(model.bookmarks_pinned, MF_CHECKED),
    );
    menu.separator();
    menu.item(13, "About SwiftFox", none);
    menu.item(14, "Exit", none);
    let action = match menu.show(owner, x, y, true) {
        1 => MenuAction::NewTab,
        2 => MenuAction::ReopenTab,
        3 => MenuAction::NewWindow,
        4 => MenuAction::Incognito,
        5 => MenuAction::History,
        6 => MenuAction::Bookmarks,
        7 => return Some(Command::ZoomIn),
        8 => return Some(Command::ZoomOut),
        9 => return Some(Command::ZoomReset),
        10 => MenuAction::Print,
        11 => MenuAction::ClearHistory,
        12 => MenuAction::ToggleBookmarksBar,
        13 => MenuAction::About,
        14 => MenuAction::Exit,
        15 => MenuAction::Passwords,
        16 => MenuAction::Downloads,
        17 => MenuAction::Find,
        18 => MenuAction::DevTools,
        19 => MenuAction::CopyPageLink,
        20 => MenuAction::SleepBackgroundTabs,
        21 => MenuAction::CopyCleanLink,
        _ => return None,
    };
    Some(Command::Menu(action))
}

fn tab_menu(owner: HWND, model: &Model, index: usize, x: i32, y: i32) -> Option<Command> {
    let tab = model.tabs.get(index)?;
    let menu = MenuBuilder::new()?;
    let active = model.active == Some(tab.id);
    let none = MENU_ITEM_FLAGS(0);
    menu.item(1, "Duplicate tab", none);
    menu.item(
        2,
        "Put tab to sleep",
        flag(active || tab.sleeping || tab.keep_awake, MF_GRAYED),
    );
    menu.item(3, "Keep tab awake", flag(tab.keep_awake, MF_CHECKED));
    menu.separator();
    menu.item(4, "Close tab\tCtrl+W", none);
    match menu.show(owner, x, y, false) {
        1 => Some(Command::DuplicateTab(tab.id)),
        2 => Some(Command::SleepTab(tab.id)),
        3 => Some(Command::KeepAwake(tab.id)),
        4 => Some(Command::CloseTab(tab.id)),
        _ => None,
    }
}

fn site_menu(owner: HWND, model: &Model, edit: HWND, x: i32, y: i32) {
    if model.start_page {
        unsafe {
            let _ = SetFocus(edit);
        }
        return;
    }
    let Some(menu) = MenuBuilder::new() else {
        return;
    };
    let host = url::Url::parse(&model.url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_else(|| model.url.clone());
    let status = if model.url.starts_with("swiftfox:") {
        "This is a built-in SwiftFox page"
    } else if model.url.starts_with("https://") {
        "Connection is secure (HTTPS)"
    } else {
        "Connection is not secure"
    };
    menu.item(0xFFF0, &host, MF_GRAYED);
    menu.item(0xFFF1, status, MF_GRAYED);
    menu.separator();
    menu.item(1, "Copy address", MENU_ITEM_FLAGS(0));
    if menu.show(owner, x, y, false) == 1 {
        unsafe {
            let _ = SetFocus(edit);
            select_all(edit);
            SendMessageW(edit, WM_COPY, WPARAM(0), LPARAM(0));
        }
    }
}

// ---------------------------------------------------------------------------
// Omnibox (Win32 EDIT control, subclassed)
// ---------------------------------------------------------------------------

fn omnibox_changed() {
    let Some((edit, proxy)) = with(|s| (s.edit, s.proxy.clone())) else {
        return;
    };
    let text = edit_text(edit);
    with(|s| {
        s.editing = true;
        s.typed = text.clone();
        s.selected = None;
    });
    send(&proxy, Command::Suggest(text));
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
                omnibox_enter(hwnd);
                return LRESULT(0);
            }
            if vk == u32::from(VK_ESCAPE.0) {
                omnibox_escape(hwnd);
                return LRESULT(0);
            }
            if !alt && (vk == u32::from(VK_UP.0) || vk == u32::from(VK_DOWN.0)) {
                let delta = if vk == u32::from(VK_UP.0) { -1 } else { 1 };
                if move_selection(hwnd, delta) {
                    return LRESULT(0);
                }
            }
            if ctrl && !alt && !shift && vk == 0x41 {
                select_all(hwnd); // Ctrl+A
                return LRESULT(0);
            }
            if let Some(hotkey) = hotkeys::from_key(vk, ctrl, shift, alt) {
                if hotkey == Hotkey::FocusOmnibox {
                    select_all(hwnd);
                } else if let Some(proxy) = with(|s| s.proxy.clone()) {
                    send(&proxy, Command::Hotkey(hotkey));
                }
                return LRESULT(0);
            }
        }
        WM_CHAR => match wparam.0 {
            // Enter, Escape, Ctrl+A, Tab: handled above, don't beep or insert.
            0x0D | 0x1B | 0x01 | 0x09 => return LRESULT(0),
            0x7F => {
                delete_word(hwnd); // Ctrl+Backspace
                return LRESULT(0);
            }
            _ => {}
        },
        WM_SYSCHAR if matches!(wparam.0, 0x44 | 0x64) => return LRESULT(0), // Alt+D
        WM_LBUTTONDOWN if GetFocus() != hwnd => {
            // First click selects the whole address, like every browser.
            let _ = SetFocus(hwnd);
            select_all(hwnd);
            return LRESULT(0);
        }
        WM_SETFOCUS => {
            let result = DefSubclassProc(hwnd, msg, wparam, lparam);
            with(|s| {
                s.focused = true;
                invalidate(s.hwnd);
            });
            invalidate(hwnd);
            return result;
        }
        WM_KILLFOCUS => {
            let result = DefSubclassProc(hwnd, msg, wparam, lparam);
            let state = with(|s| {
                s.focused = false;
                s.editing = false;
                s.rows.clear();
                s.selected = None;
                invalidate(s.hwnd);
                (s.popup, display_text(&s.model))
            });
            if let Some((popup, text)) = state {
                hide_popup(popup);
                set_edit_text(hwnd, &text);
            }
            invalidate(hwnd);
            return result;
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

fn omnibox_enter(edit: HWND) {
    let Some((target, popup, proxy)) = with(|s| {
        let target = s
            .selected
            .and_then(|i| s.rows.get(i))
            .map(|row| row.target.clone());
        s.rows.clear();
        s.selected = None;
        s.editing = false;
        (target, s.popup, s.proxy.clone())
    }) else {
        return;
    };
    hide_popup(popup);
    let target = target.unwrap_or_else(|| edit_text(edit));
    send(&proxy, Command::Navigate(target));
}

fn omnibox_escape(edit: HWND) {
    let Some((popup, open, typed, editing, url, proxy)) = with(|s| {
        let open = !s.rows.is_empty();
        s.rows.clear();
        s.selected = None;
        let editing = s.editing;
        if !open {
            s.editing = false;
        }
        (
            s.popup,
            open,
            s.typed.clone(),
            editing,
            display_text(&s.model),
            s.proxy.clone(),
        )
    }) else {
        return;
    };
    hide_popup(popup);
    if open {
        set_edit_text(edit, &typed);
        let end = typed.encode_utf16().count();
        unsafe {
            SendMessageW(edit, EM_SETSEL, WPARAM(end), LPARAM(end as isize));
        }
    } else if editing {
        set_edit_text(edit, &url);
        select_all(edit);
    } else {
        send(&proxy, Command::FocusPage);
    }
}

fn move_selection(edit: HWND, delta: i32) -> bool {
    let Some(Some((text, popup))) = with(|s| {
        if s.rows.is_empty() {
            return None;
        }
        let n = s.rows.len() as i32;
        let next = match s.selected {
            None if delta > 0 => 0,
            None => n - 1,
            Some(i) => (i as i32 + delta).rem_euclid(n),
        } as usize;
        s.selected = Some(next);
        let row = &s.rows[next];
        let text = if row.kind == RowKind::Search {
            row.title.clone()
        } else {
            row.target.clone()
        };
        Some((text, s.popup))
    }) else {
        return false;
    };
    set_edit_text(edit, &text);
    let end = text.encode_utf16().count();
    unsafe {
        SendMessageW(edit, EM_SETSEL, WPARAM(end), LPARAM(end as isize));
    }
    invalidate(popup);
    true
}

fn delete_word(edit: HWND) {
    unsafe {
        let selection = SendMessageW(edit, EM_GETSEL, WPARAM(0), LPARAM(0)).0 as usize;
        let start = selection & 0xFFFF;
        let end = (selection >> 16) & 0xFFFF;
        if start == end {
            let text: Vec<u16> = edit_text(edit).encode_utf16().collect();
            let mut cut = start.min(text.len());
            let is_word = |c: u16| char::from_u32(u32::from(c)).is_some_and(char::is_alphanumeric);
            while cut > 0 && !is_word(text[cut - 1]) {
                cut -= 1;
            }
            while cut > 0 && is_word(text[cut - 1]) {
                cut -= 1;
            }
            SendMessageW(edit, EM_SETSEL, WPARAM(cut), LPARAM(start as isize));
        }
        SendMessageW(
            edit,
            EM_REPLACESEL,
            WPARAM(1),
            LPARAM(w!("").as_ptr() as isize),
        );
    }
}

// ---------------------------------------------------------------------------
// Suggestions dropdown
// ---------------------------------------------------------------------------

unsafe extern "system" fn popup_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE),
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            let painted = with(|s| {
                let mut client = RECT::default();
                let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut client);
                let (w, h) = (client.right, client.bottom);
                if w <= 0 || h <= 0 {
                    return;
                }
                let mem = CreateCompatibleDC(dc);
                let bitmap = CreateCompatibleBitmap(dc, w, h);
                let old = SelectObject(mem, bitmap);
                let list = paint::Dropdown {
                    rows: &s.rows,
                    selected: s.selected,
                    hover: s.popup_hover,
                };
                paint::suggestions(mem, (w, h), s.scale, &list, &s.palette, &s.fonts);
                let _ = BitBlt(dc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
                SelectObject(mem, old);
                let _ = DeleteObject(bitmap);
                let _ = DeleteDC(mem);
            });
            if painted.is_none() {
                MISSED_PAINT.set(true);
            }
            let _ = EndPaint(hwnd, &ps);
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (_, y) = point(lparam);
            with(|s| {
                if !s.popup_tracking {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    s.popup_tracking = TrackMouseEvent(&mut track).is_ok();
                }
                let hover = paint::row_at(s.scale, y, s.rows.len());
                if hover != s.popup_hover {
                    s.popup_hover = hover;
                    invalidate(hwnd);
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            with(|s| {
                s.popup_tracking = false;
                s.popup_hover = None;
                invalidate(hwnd);
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => return LRESULT(0),
        WM_LBUTTONUP => {
            let (_, y) = point(lparam);
            let chosen = with(|s| {
                let index = paint::row_at(s.scale, y, s.rows.len())?;
                let target = s.rows.get(index)?.target.clone();
                s.rows.clear();
                s.selected = None;
                s.editing = false;
                Some((target, s.proxy.clone()))
            })
            .flatten();
            if let Some((target, proxy)) = chosen {
                hide_popup(hwnd);
                send(&proxy, Command::Navigate(target));
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}
