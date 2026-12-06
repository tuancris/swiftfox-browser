//! Small GDI helpers: colours, fonts, shapes, text and alpha-blended icons.
//! GDI is part of every Windows install and costs almost nothing in memory.

use std::cell::RefCell;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HANDLE, RECT};
use windows::Win32::Graphics::Gdi::{
    AlphaBlend, Arc, CreateCompatibleDC, CreateDIBSection, CreateFontW, CreatePen,
    CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, FillRect, GetStockObject, LineTo,
    MoveToEx, RoundRect, SelectObject, SetBkMode, SetTextColor, AC_SRC_ALPHA, AC_SRC_OVER,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, CLEARTYPE_QUALITY, DIB_RGB_COLORS,
    DRAW_TEXT_FORMAT, DT_CALCRECT, DT_CENTER, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, HBITMAP, HDC,
    HFONT, HGDIOBJ, NULL_PEN, PS_SOLID, TRANSPARENT,
};

pub fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(u32::from(r) | (u32::from(g) << 8) | (u32::from(b) << 16))
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub strip: COLORREF,
    pub strip_hover: COLORREF,
    pub strip_button_hover: COLORREF,
    pub tab_active: COLORREF,
    pub toolbar: COLORREF,
    pub text: COLORREF,
    pub muted: COLORREF,
    pub disabled: COLORREF,
    pub omnibox: COLORREF,
    pub omnibox_focus: COLORREF,
    pub border: COLORREF,
    pub accent: COLORREF,
    pub separator: COLORREF,
    pub hover: COLORREF,
    pub pressed: COLORREF,
    pub close_hover: COLORREF,
    pub secure: COLORREF,
    pub page: COLORREF,
    pub popup: COLORREF,
    pub popup_selected: COLORREF,
}

impl Palette {
    pub fn new(incognito: bool) -> Self {
        if incognito {
            Self {
                strip: rgb(32, 33, 36),
                strip_hover: rgb(45, 46, 49),
                strip_button_hover: rgb(60, 61, 65),
                tab_active: rgb(53, 54, 58),
                toolbar: rgb(53, 54, 58),
                text: rgb(232, 234, 237),
                muted: rgb(154, 160, 166),
                disabled: rgb(95, 99, 104),
                omnibox: rgb(32, 33, 36),
                omnibox_focus: rgb(32, 33, 36),
                border: rgb(95, 99, 104),
                accent: rgb(138, 180, 248),
                separator: rgb(95, 99, 104),
                hover: rgb(68, 69, 73),
                pressed: rgb(80, 81, 85),
                close_hover: rgb(196, 43, 28),
                secure: rgb(129, 201, 149),
                page: rgb(32, 33, 36),
                popup: rgb(41, 42, 45),
                popup_selected: rgb(60, 61, 65),
            }
        } else {
            Self {
                strip: rgb(223, 227, 231),
                strip_hover: rgb(235, 238, 241),
                strip_button_hover: rgb(206, 210, 214),
                tab_active: rgb(255, 255, 255),
                toolbar: rgb(255, 255, 255),
                text: rgb(32, 33, 36),
                muted: rgb(95, 99, 104),
                disabled: rgb(189, 193, 198),
                omnibox: rgb(241, 243, 244),
                omnibox_focus: rgb(255, 255, 255),
                border: rgb(218, 220, 224),
                accent: rgb(26, 115, 232),
                separator: rgb(168, 172, 176),
                hover: rgb(234, 236, 238),
                pressed: rgb(218, 220, 224),
                close_hover: rgb(196, 43, 28),
                secure: rgb(24, 128, 56),
                page: rgb(255, 255, 255),
                popup: rgb(255, 255, 255),
                popup_selected: rgb(232, 240, 254),
            }
        }
    }
}

/// Glyphs from "Segoe MDL2 Assets", shipped with Windows 10 and 11.
pub mod glyph {
    pub const BACK: char = '\u{E72B}';
    pub const FORWARD: char = '\u{E72A}';
    pub const RELOAD: char = '\u{E72C}';
    pub const STOP: char = '\u{E711}';
    pub const HOME: char = '\u{E80F}';
    pub const STAR: char = '\u{E734}';
    pub const STAR_FILLED: char = '\u{E735}';
    pub const MORE: char = '\u{E712}';
    pub const ADD: char = '\u{E710}';
    pub const CLOSE: char = '\u{E8BB}';
    pub const MINIMIZE: char = '\u{E921}';
    pub const MAXIMIZE: char = '\u{E922}';
    pub const RESTORE: char = '\u{E923}';
    pub const LOCK: char = '\u{E72E}';
    pub const INFO: char = '\u{E946}';
    pub const SEARCH: char = '\u{E721}';
    pub const GLOBE: char = '\u{E774}';
    pub const HISTORY: char = '\u{E81C}';
}

pub struct Fonts {
    pub tab: HFONT,
    pub omnibox: HFONT,
    pub small: HFONT,
    pub icons: HFONT,
    pub icons_small: HFONT,
}

impl Fonts {
    pub fn new(dpi: u32) -> Self {
        let scale = f64::from(dpi.max(96)) / 96.0;
        let px = |v: f64| -((v * scale).round() as i32);
        Self {
            tab: font(px(12.0), 400, w!("Segoe UI")),
            omnibox: font(px(14.0), 400, w!("Segoe UI")),
            small: font(px(12.0), 400, w!("Segoe UI")),
            icons: font(px(16.0), 400, w!("Segoe MDL2 Assets")),
            icons_small: font(px(10.0), 400, w!("Segoe MDL2 Assets")),
        }
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        for f in [
            self.tab,
            self.omnibox,
            self.small,
            self.icons,
            self.icons_small,
        ] {
            unsafe {
                let _ = DeleteObject(f);
            }
        }
    }
}

pub fn font(height: i32, weight: i32, face: PCWSTR) -> HFONT {
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            1, // DEFAULT_CHARSET
            0, // OUT_DEFAULT_PRECIS
            0, // CLIP_DEFAULT_PRECIS
            CLEARTYPE_QUALITY.0 as u32,
            0, // DEFAULT_PITCH | FF_DONTCARE
            face,
        )
    }
}

pub fn fill(dc: HDC, rect: RECT, color: COLORREF) {
    unsafe {
        let brush = CreateSolidBrush(color);
        FillRect(dc, &rect, brush);
        let _ = DeleteObject(brush);
    }
}

pub fn round(dc: HDC, rect: RECT, radius: i32, color: COLORREF, border: Option<COLORREF>) {
    unsafe {
        let brush = CreateSolidBrush(color);
        let pen: HGDIOBJ = match border {
            Some(c) => CreatePen(PS_SOLID, 1, c).into(),
            None => GetStockObject(NULL_PEN),
        };
        let old_brush = SelectObject(dc, brush);
        let old_pen = SelectObject(dc, pen);
        // With a NULL pen, GDI fills one pixel short on the right and bottom.
        let grow = i32::from(border.is_none());
        let _ = RoundRect(
            dc,
            rect.left,
            rect.top,
            rect.right + grow,
            rect.bottom + grow,
            radius * 2,
            radius * 2,
        );
        SelectObject(dc, old_pen);
        SelectObject(dc, old_brush);
        let _ = DeleteObject(brush);
        if border.is_some() {
            let _ = DeleteObject(pen);
        }
    }
}

pub fn line(dc: HDC, from: (i32, i32), to: (i32, i32), color: COLORREF, width: i32) {
    unsafe {
        let pen = CreatePen(PS_SOLID, width, color);
        let old = SelectObject(dc, pen);
        let _ = MoveToEx(dc, from.0, from.1, None);
        let _ = LineTo(dc, to.0, to.1);
        SelectObject(dc, old);
        let _ = DeleteObject(pen);
    }
}

/// A loading spinner: a quarter arc rotating with `step`.
pub fn spinner(dc: HDC, rect: RECT, step: u32, color: COLORREF, width: i32) {
    let cx = f64::from(rect.left + rect.right) / 2.0;
    let cy = f64::from(rect.top + rect.bottom) / 2.0;
    let start = f64::from(step % 36) * 10.0_f64.to_radians();
    let end = start + 100.0_f64.to_radians();
    let point = |a: f64| ((cx + a.cos() * 100.0) as i32, (cy - a.sin() * 100.0) as i32);
    let (sx, sy) = point(end);
    let (ex, ey) = point(start);
    unsafe {
        let pen = CreatePen(PS_SOLID, width, color);
        let old = SelectObject(dc, pen);
        let _ = Arc(
            dc,
            rect.left,
            rect.top,
            rect.right,
            rect.bottom,
            sx,
            sy,
            ex,
            ey,
        );
        SelectObject(dc, old);
        let _ = DeleteObject(pen);
    }
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

pub fn text(dc: HDC, s: &str, rect: RECT, font: HFONT, color: COLORREF, flags: DRAW_TEXT_FORMAT) {
    let mut buffer = wide(s);
    if buffer.is_empty() {
        return;
    }
    let mut rect = rect;
    unsafe {
        let old = SelectObject(dc, font);
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, color);
        DrawTextW(dc, &mut buffer, &mut rect, flags | DT_NOPREFIX);
        SelectObject(dc, old);
    }
}

pub fn text_width(dc: HDC, s: &str, font: HFONT) -> i32 {
    let mut buffer = wide(s);
    if buffer.is_empty() {
        return 0;
    }
    let mut rect = RECT::default();
    unsafe {
        let old = SelectObject(dc, font);
        DrawTextW(
            dc,
            &mut buffer,
            &mut rect,
            DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX,
        );
        SelectObject(dc, old);
    }
    rect.right - rect.left
}

pub fn icon(dc: HDC, ch: char, rect: RECT, font: HFONT, color: COLORREF) {
    text(
        dc,
        &ch.to_string(),
        rect,
        font,
        color,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );
}

/// A decoded PNG (favicon or app icon), drawn with per-pixel alpha.
pub struct Icon {
    image: image::RgbaImage,
    bitmap: RefCell<Option<(i32, HBITMAP)>>,
}

impl std::fmt::Debug for Icon {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Icon")
            .field("size", &self.image.dimensions())
            .finish()
    }
}

impl Icon {
    pub fn from_png(bytes: &[u8]) -> Option<Self> {
        let image = image::load_from_memory(bytes).ok()?.into_rgba8();
        let (w, h) = image.dimensions();
        if w == 0 || h == 0 {
            return None;
        }
        let side = w.max(h).min(256);
        let image = if (w, h) == (side, side) {
            image
        } else {
            image::imageops::resize(&image, side, side, image::imageops::FilterType::Triangle)
        };
        Some(Self {
            image,
            bitmap: RefCell::new(None),
        })
    }

    pub fn draw(&self, dc: HDC, x: i32, y: i32, size: i32, alpha: u8) {
        if size <= 0 {
            return;
        }
        let mut cache = self.bitmap.borrow_mut();
        if cache.as_ref().map(|(s, _)| *s) != Some(size) {
            if let Some((_, old)) = cache.take() {
                unsafe {
                    let _ = DeleteObject(old);
                }
            }
            *cache = self.render(size).map(|b| (size, b));
        }
        let Some((_, bitmap)) = *cache else {
            return;
        };
        unsafe {
            let mem = CreateCompatibleDC(dc);
            let old = SelectObject(mem, bitmap);
            let _ = AlphaBlend(
                dc,
                x,
                y,
                size,
                size,
                mem,
                0,
                0,
                size,
                size,
                BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: alpha,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                },
            );
            SelectObject(mem, old);
            let _ = DeleteDC(mem);
        }
    }

    fn render(&self, size: i32) -> Option<HBITMAP> {
        let side = size as u32;
        let scaled = if self.image.width() == side {
            self.image.clone()
        } else {
            let filter = if self.image.width() > side {
                image::imageops::FilterType::Lanczos3
            } else {
                image::imageops::FilterType::Triangle
            };
            image::imageops::resize(&self.image, side, side, filter)
        };
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let bitmap = unsafe {
            CreateDIBSection(
                HDC::default(),
                &info,
                DIB_RGB_COLORS,
                &mut bits,
                HANDLE::default(),
                0,
            )
        }
        .ok()?;
        if bits.is_null() {
            unsafe {
                let _ = DeleteObject(bitmap);
            }
            return None;
        }
        let out = unsafe {
            std::slice::from_raw_parts_mut(bits.cast::<u8>(), (side * side * 4) as usize)
        };
        for (dst, px) in out.as_chunks_mut::<4>().0.iter_mut().zip(scaled.pixels()) {
            let [r, g, b, a] = px.0;
            let premultiply = |c: u8| ((u16::from(c) * u16::from(a) + 127) / 255) as u8;
            dst.copy_from_slice(&[premultiply(b), premultiply(g), premultiply(r), a]);
        }
        Some(bitmap)
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        if let Some((_, bitmap)) = self.bitmap.get_mut().take() {
            unsafe {
                let _ = DeleteObject(bitmap);
            }
        }
    }
}
