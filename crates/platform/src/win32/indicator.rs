use super::{Canvas, client_geometry, cloaked, handle, minimized, process_id, top_level_windows};
use crate::Ripple;
use std::ptr::{null, null_mut};
use unibot_core::WindowGeometry;
use windows_sys::Win32::{
    Foundation::{HWND, POINT, RECT, SIZE},
    Graphics::Gdi::{AC_SRC_ALPHA, BLENDFUNCTION},
    UI::{
        HiDpi::GetDpiForWindow,
        WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, GetWindowRect, IsWindowVisible, SW_HIDE,
            SW_SHOWNOACTIVATE, ShowWindow, ULW_ALPHA, UpdateLayeredWindow, WS_EX_LAYERED,
            WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
        },
    },
};

pub(crate) struct Indicator(HWND);

impl Indicator {
    pub(crate) fn new() -> Option<Self> {
        // SAFETY: The system STATIC class needs no registration or custom
        // procedure. Layered + transparent makes the entire popup click-through.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE
                    | WS_EX_TOPMOST,
                windows_sys::w!("STATIC"),
                null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            )
        };
        (!hwnd.is_null()).then(|| Self(hwnd))
    }

    pub(crate) fn hide(&self) {
        // SAFETY: This surface lives on the window's creating thread.
        unsafe { ShowWindow(self.0, SW_HIDE) };
    }

    fn visible(&self, ripple: Ripple, side: i32) -> bool {
        for hwnd in top_level_windows() {
            // SAFETY: Read-only queries on enumerated handles.
            if hwnd == self.0
                || unsafe { IsWindowVisible(hwnd) } == 0
                || minimized(hwnd)
                || cloaked(hwnd)
            {
                continue;
            }
            if hwnd == handle(ripple.id) {
                return process_id(hwnd) == ripple.pid
                    && client_geometry(hwnd) == Some(ripple.geometry);
            }
            let mut rect = RECT::default();
            // SAFETY: rect is writable and only read on success.
            if unsafe { GetWindowRect(hwnd, &mut rect) } != 0
                && ripple.overlaps(
                    WindowGeometry {
                        x: rect.left,
                        y: rect.top,
                        width: rect.right.abs_diff(rect.left),
                        height: rect.bottom.abs_diff(rect.top),
                    },
                    side,
                )
            {
                return false;
            }
        }
        false
    }

    pub(crate) fn draw(&self, ripple: Ripple, progress: f32) -> bool {
        // SAFETY: Invalid or stale handles return zero.
        let dpi = unsafe { GetDpiForWindow(handle(ripple.id)) };
        let side = (52 * dpi.clamp(96, 768) / 96) as i32;
        if !self.visible(ripple, side) {
            return false;
        }
        let Ok(canvas) = Canvas::new(side, side) else {
            return false;
        };
        let size = SIZE { cx: side, cy: side };
        let position = POINT {
            x: ripple.x - side / 2,
            y: ripple.y - side / 2,
        };
        let blend = BLENDFUNCTION {
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
            ..Default::default()
        };
        // SAFETY: The fresh top-down 32-bit DIB has side * side pixels and
        // stays selected in the memory DC through UpdateLayeredWindow.
        unsafe {
            let pixels = std::slice::from_raw_parts_mut(canvas.bits, (side * side * 4) as usize);
            ripple.paint(pixels, side as usize, 1., progress);
            if UpdateLayeredWindow(
                self.0,
                null_mut(),
                &position,
                &size,
                canvas.dc,
                &POINT::default(),
                0,
                &blend,
                ULW_ALPHA,
            ) == 0
            {
                return false;
            }
            if IsWindowVisible(self.0) == 0 {
                ShowWindow(self.0, SW_SHOWNOACTIVATE);
            }
        }
        true
    }
}

impl Drop for Indicator {
    fn drop(&mut self) {
        // SAFETY: The thread-local surface owns this handle.
        unsafe { DestroyWindow(self.0) };
    }
}
