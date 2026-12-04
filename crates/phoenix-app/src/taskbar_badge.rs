//! Taskbar badge (personal build): the number of mentions and pending friend requests
//! drawn as a red dot over Phoenix's taskbar button on Windows, the way Discord does.
//! Follows the "unread badge" notification setting. Linux already shows the count
//! through the launcher entry in `tray`.

use gpui::{App, WeakEntity};

/// Text drawn in the badge, or `None` for no badge.
pub fn label(count: u32) -> Option<String> {
    match count {
        0 => None,
        1..=9 => Some(count.to_string()),
        _ => Some("9+".into()),
    }
}

/// Mentions plus pending friend requests, or 0 when the badge setting is off.
pub fn count(a: &crate::app::PhoenixApp) -> u32 {
    if !a.prefs.local.flag("badge", true) {
        return 0;
    }
    let dms = a.channels.values().filter(|c| c.guild.is_none()).map(|c| c.mentions).sum::<u32>();
    a.guilds.iter().map(|g| g.mentions).sum::<u32>() + dms + a.nav.pending_requests()
}

/// BGRA pixels (premultiplied) of a `size`×`size` red disc with white text, where
/// `text` is the coverage (0–255) of the glyphs drawn on black at the same size.
pub fn compose(size: usize, text: &[u8]) -> Vec<u8> {
    let (r0, g0, b0) = (0xF2u32, 0x3Fu32, 0x43u32);
    let c = size as f32 / 2.;
    let radius = c - 0.5;
    let mut out = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            let (dx, dy) = (x as f32 + 0.5 - c, y as f32 + 0.5 - c);
            let alpha = (radius - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0., 1.);
            let a = (alpha * 255.).round() as u32;
            let t = u32::from(text.get(y * size + x).copied().unwrap_or(0));
            // White text over red, then premultiply by the disc's coverage.
            let mix = |base: u32| (base * (255 - t) + 255 * t) / 255 * a / 255;
            let i = (y * size + x) * 4;
            out[i] = mix(b0) as u8;
            out[i + 1] = mix(g0) as u8;
            out[i + 2] = mix(r0) as u8;
            out[i + 3] = a as u8;
        }
    }
    out
}

#[cfg(windows)]
mod imp {
    use std::cell::Cell;

    use windows::{
        Win32::{
            Foundation::{COLORREF, HWND, RECT},
            Graphics::Gdi::{
                ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, CreateFontW, DIB_RGB_COLORS, DT_CENTER, DT_SINGLELINE, DT_VCENTER,
                DeleteDC, DeleteObject, DrawTextW, FW_BOLD, HGDIOBJ, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
            },
            System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            UI::{
                Shell::{ITaskbarList3, TaskbarList},
                WindowsAndMessaging::{CreateIconIndirect, DestroyIcon, HICON, ICONINFO},
            },
        },
        core::{HSTRING, PCWSTR},
    };

    const SIZE: usize = 32;

    thread_local! {
        static HWND_RAW: Cell<isize> = const { Cell::new(0) };
        /// What is on the button now; `None` until the first successful call.
        static SHOWN: Cell<Option<u32>> = const { Cell::new(None) };
    }

    pub fn set_window(hwnd: isize) {
        HWND_RAW.with(|h| h.set(hwnd));
    }

    /// Glyph coverage for `text`, drawn white on black with GDI.
    fn text_mask(text: &str) -> Option<Vec<u8>> {
        unsafe {
            let dc = CreateCompatibleDC(None);
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: SIZE as i32,
                    biHeight: -(SIZE as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let Ok(bmp) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
                let _ = DeleteDC(dc);
                return None;
            };
            let old_bmp = SelectObject(dc, HGDIOBJ(bmp.0));
            let height = if text.len() > 1 { -19 } else { -23 };
            let font = CreateFontW(height, 0, 0, 0, FW_BOLD.0 as i32, 0, 0, 0, Default::default(), Default::default(), Default::default(), ANTIALIASED_QUALITY, 0, &HSTRING::from("Segoe UI"));
            let old_font = SelectObject(dc, HGDIOBJ(font.0));
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, COLORREF(0x00FF_FFFF));
            let mut wide: Vec<u16> = text.encode_utf16().collect();
            let mut rect = RECT { left: 0, top: -1, right: SIZE as i32, bottom: SIZE as i32 - 1 };
            DrawTextW(dc, &mut wide, &mut rect, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            let px = std::slice::from_raw_parts(bits as *const u8, SIZE * SIZE * 4);
            // GDI leaves alpha at 0; grey-antialiased text, so any channel is the coverage.
            let mask = (0..SIZE * SIZE).map(|i| px[i * 4 + 1]).collect();
            SelectObject(dc, old_font);
            SelectObject(dc, old_bmp);
            let _ = DeleteObject(HGDIOBJ(font.0));
            let _ = DeleteObject(HGDIOBJ(bmp.0));
            let _ = DeleteDC(dc);
            Some(mask)
        }
    }

    fn icon(text: &str) -> Option<HICON> {
        let pixels = super::compose(SIZE, &text_mask(text)?);
        unsafe {
            let dc = CreateCompatibleDC(None);
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: SIZE as i32,
                    biHeight: -(SIZE as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let color = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).ok();
            let _ = DeleteDC(dc);
            let color = color?;
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u8, pixels.len());
            // All-zero AND mask: the colour bitmap's alpha decides what shows.
            let zeros = vec![0u8; SIZE.div_ceil(16) * 2 * SIZE];
            let mask = windows::Win32::Graphics::Gdi::CreateBitmap(SIZE as i32, SIZE as i32, 1, 1, Some(zeros.as_ptr().cast()));
            let info = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
            let icon = CreateIconIndirect(&info).ok();
            let _ = DeleteObject(HGDIOBJ(color.0));
            let _ = DeleteObject(HGDIOBJ(mask.0));
            icon
        }
    }

    pub fn show(count: u32) {
        if SHOWN.with(Cell::get) == Some(count) {
            return;
        }
        let raw = HWND_RAW.with(Cell::get);
        if raw == 0 {
            return;
        }
        let hwnd = HWND(raw as *mut _);
        unsafe {
            let Ok(list): windows::core::Result<ITaskbarList3> = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER) else { return };
            if list.HrInit().is_err() {
                return;
            }
            let ok = match super::label(count) {
                None => list.SetOverlayIcon(hwnd, HICON::default(), PCWSTR::null()).is_ok(),
                Some(text) => match icon(&text) {
                    Some(icon) => {
                        let desc = HSTRING::from(format!("{text} mentions"));
                        let ok = list.SetOverlayIcon(hwnd, icon, &desc).is_ok();
                        let _ = DestroyIcon(icon);
                        ok
                    }
                    None => false,
                },
            };
            // Before the taskbar button exists the call fails; retry on the next change.
            if ok {
                SHOWN.with(|s| s.set(Some(count)));
            }
        }
    }
}

/// Remembers the main window and keeps the badge in step with the app.
pub fn watch(window: &gpui::Window, app: WeakEntity<crate::app::PhoenixApp>, cx: &mut App) {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(h) = HasWindowHandle::window_handle(window)
            && let RawWindowHandle::Win32(w) = h.as_raw()
        {
            imp::set_window(w.hwnd.get());
        }
        if let Some(e) = app.upgrade() {
            cx.observe(&e, |e, cx| imp::show(count(e.read(cx)))).detach();
        }
    }
    #[cfg(not(windows))]
    let _ = (window, app, cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_cap_at_nine_plus() {
        assert_eq!(label(0), None);
        assert_eq!(label(1).as_deref(), Some("1"));
        assert_eq!(label(9).as_deref(), Some("9"));
        assert_eq!(label(10).as_deref(), Some("9+"));
        assert_eq!(label(250).as_deref(), Some("9+"));
    }

    #[test]
    fn disc_is_red_with_clear_corners_and_white_text() {
        let size = 32;
        let mut text = vec![0u8; size * size];
        text[16 * size + 16] = 255;
        let px = compose(size, &text);
        let at = |x: usize, y: usize| &px[(y * size + x) * 4..(y * size + x) * 4 + 4];
        assert_eq!(at(0, 0)[3], 0, "corner is transparent");
        assert_eq!(at(8, 16), &[0x43, 0x3F, 0xF2, 255], "inside is opaque red (BGRA)");
        assert_eq!(at(16, 16), &[255, 255, 255, 255], "text is white");
        let edge = at(16, 0)[3];
        assert!(edge > 0 && edge < 255, "edge is antialiased: {edge}");
    }
}
