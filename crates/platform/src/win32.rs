//! Windows window listing, capture and guarded mouse input.
//!
//! - Windows are listed with `EnumWindows` and identified by their `HWND`.
//! - `WindowGeometry` is the window's **client area** in physical screen
//!   pixels. The process is per-monitor DPI aware, so screenshots, geometry
//!   and click coordinates all use the same pixels on every monitor.
//! - Capture uses `PrintWindow` with `PW_RENDERFULLCONTENT`, which asks the
//!   desktop compositor for the window's own picture, so it works while the
//!   window is covered by other windows. Minimized windows have no picture.
//! - Background clicks post `WM_MOUSEMOVE`, `WM_LBUTTONDOWN` and
//!   `WM_LBUTTONUP` to the window (or the child control under the target)
//!   with client coordinates. The pointer never moves and the window is not
//!   brought forward. Apps that read raw input or the real cursor (most
//!   DirectX games) ignore posted messages, and so do WinUI and Store apps
//!   such as Windows 11 Paint (detected by window class, so the run stops
//!   with a clear message instead of clicking nothing); for those, set
//!   `UNIBOT_CLICK_MODE=foreground` to click through `SendInput` instead.
use crate::{
    WindowInfo, dispatch_click_with_permit, validate_background_click, validate_click,
    win32_logic::{
        ClickMode, absolute_input, app_name, bgra_to_rgba, client_offset, client_point,
        ignores_posted_clicks, mouse_lparam,
    },
};
use anyhow::{Context, Result, bail, ensure};
use image::RgbaImage;
use std::{
    ffi::c_void,
    sync::{Once, atomic::AtomicBool},
    thread,
    time::{Duration, Instant},
};
use unibot_core::{Point, WindowGeometry};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, ERROR_ACCESS_DENIED, GetLastError, HWND, LPARAM, POINT, RECT, WPARAM,
    },
    Graphics::{
        Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
        Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, ClientToScreen, CreateCompatibleDC,
            CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HBITMAP, HDC, HGDIOBJ,
            MapWindowPoints, ReleaseDC, SelectObject,
        },
    },
    Storage::Xps::PrintWindow,
    System::Threading::{
        AttachThreadInput, GetCurrentThreadId, OpenProcess, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    },
    UI::{
        HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, INPUT, INPUT_0, INPUT_MOUSE, IsWindowEnabled, MOUSEEVENTF_ABSOLUTE,
            MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_VIRTUALDESK,
            MOUSEINPUT, SendInput, VK_ESCAPE,
        },
        WindowsAndMessaging::{
            CWP_SKIPDISABLED, CWP_SKIPINVISIBLE, CWP_SKIPTRANSPARENT, ChildWindowFromPointEx,
            EnumWindows, GA_ROOT, GWL_EXSTYLE, GetAncestor, GetClassNameW, GetClientRect,
            GetCursorPos, GetForegroundWindow, GetSystemMetrics, GetWindowLongPtrW, GetWindowRect,
            GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow,
            IsWindowVisible, PW_RENDERFULLCONTENT, PostMessageW, SM_CXVIRTUALSCREEN,
            SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SetCursorPos,
            SetForegroundWindow, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WS_EX_TOOLWINDOW,
            WindowFromPoint,
        },
    },
};

/// `wParam` of a mouse message while the left button is down.
const MK_LBUTTON: WPARAM = 0x0001;

/// Windows has no Screen Recording permission: any app can capture windows.
pub fn screen_recording_allowed() -> bool {
    true
}
/// Windows has no Accessibility permission for input. (Windows of apps
/// running as administrator still refuse input from a normal app; the click
/// reports that.)
pub fn accessibility_allowed() -> bool {
    true
}
pub fn request_accessibility() -> bool {
    true
}
pub fn request_screen_recording() -> bool {
    true
}

/// Release builds are GUI programs with no console of their own. When one is
/// started from a terminal for a command such as `doctor`, print to that
/// terminal.
pub fn attach_parent_console() {
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    // SAFETY: Fails harmlessly when there is no parent console or one is
    // already attached.
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

pub fn escape_pressed() -> bool {
    // SAFETY: Reads the asynchronous state of one virtual key.
    unsafe { GetAsyncKeyState(i32::from(VK_ESCAPE)) < 0 }
}

pub struct Capture {
    pub window: WindowInfo,
    pub image: RgbaImage,
    pub captured_at: Instant,
}

/// Construction is inert; nothing is sent until a click method is called.
#[derive(Default)]
pub struct Desktop {
    _private: (),
}

/// Use physical pixels everywhere, whatever the display scaling. The Tauri
/// app's manifest already does this; the command line needs the call. A
/// second call (when the manifest set it) fails harmlessly.
fn dpi_aware() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // SAFETY: Process-wide setting with a documented constant.
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    });
}

/// Window handles fit in 32 bits (they are shared with 32-bit processes) and
/// are sign-extended back to pointer size.
fn handle(id: u32) -> HWND {
    id as i32 as isize as HWND
}
fn window_id(hwnd: HWND) -> u32 {
    hwnd as isize as u32
}

fn not_visible(id: u32) -> anyhow::Error {
    anyhow::anyhow!("Window {id} is not visible; reopen it and run `windows` again")
}

/// Every top-level window, front to back.
fn top_level_windows() -> Vec<HWND> {
    unsafe extern "system" fn push(hwnd: HWND, list: LPARAM) -> i32 {
        // SAFETY: `list` is the `Vec` passed below, alive for the whole call.
        unsafe { (*(list as *mut Vec<HWND>)).push(hwnd) };
        1
    }
    let mut windows: Vec<HWND> = Vec::new();
    // SAFETY: The callback only appends to `windows`, which outlives the call.
    unsafe { EnumWindows(Some(push), &mut windows as *mut Vec<HWND> as LPARAM) };
    windows
}

fn cloaked(hwnd: HWND) -> bool {
    let mut value: u32 = 0;
    // SAFETY: DWMWA_CLOAKED writes one u32.
    let result = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED as u32,
            (&mut value as *mut u32).cast::<c_void>(),
            size_of::<u32>() as u32,
        )
    };
    result == 0 && value != 0
}

fn title(hwnd: HWND) -> String {
    // SAFETY: The buffer is sized from GetWindowTextLengthW plus the NUL.
    unsafe {
        let length = GetWindowTextLengthW(hwnd);
        if length <= 0 {
            return String::new();
        }
        let mut buffer = vec![0u16; length as usize + 1];
        let copied = GetWindowTextW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32);
        String::from_utf16_lossy(&buffer[..copied.max(0) as usize])
    }
}

fn process_id(hwnd: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: Writes the owning process ID into `pid`.
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    pid
}

fn executable(pid: u32) -> Option<String> {
    // SAFETY: The handle is closed before returning; the buffer length is
    // passed in and updated to the copied length.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut buffer = vec![0u16; 1024];
        let mut length = buffer.len() as u32;
        let ok = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            buffer.as_mut_ptr(),
            &mut length,
        );
        CloseHandle(process);
        (ok != 0).then(|| String::from_utf16_lossy(&buffer[..length as usize]))
    }
}

/// The client area in screen pixels.
fn client_geometry(hwnd: HWND) -> Option<WindowGeometry> {
    let mut rect = RECT::default();
    let mut origin = POINT { x: 0, y: 0 };
    // SAFETY: Both calls write into the local structs.
    let ok =
        unsafe { GetClientRect(hwnd, &mut rect) != 0 && ClientToScreen(hwnd, &mut origin) != 0 };
    let width = u32::try_from(rect.right - rect.left).ok()?;
    let height = u32::try_from(rect.bottom - rect.top).ok()?;
    (ok && width > 0 && height > 0).then_some(WindowGeometry {
        x: origin.x,
        y: origin.y,
        width,
        height,
    })
}

/// A window that appears on the taskbar or Alt-Tab: visible, not hidden by
/// the compositor (other virtual desktops, suspended Store apps), not a tool
/// palette, and titled.
fn listable(hwnd: HWND) -> bool {
    // SAFETY: Read-only queries on a window handle from EnumWindows.
    unsafe {
        IsWindowVisible(hwnd) != 0
            && !cloaked(hwnd)
            && (GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW) == 0
            && GetWindowTextLengthW(hwnd) > 0
    }
}

fn minimized(hwnd: HWND) -> bool {
    // SAFETY: Read-only query.
    unsafe { IsIconic(hwnd) != 0 }
}

fn describe(hwnd: HWND, foreground: HWND) -> Option<WindowInfo> {
    let pid = process_id(hwnd);
    let title = title(hwnd);
    Some(WindowInfo {
        id: window_id(hwnd),
        pid,
        layer: 0,
        app: app_name(executable(pid).as_deref(), &title),
        title,
        geometry: client_geometry(hwnd)?,
        focused: hwnd == foreground,
    })
}

fn foreground() -> HWND {
    // SAFETY: Parameterless query.
    unsafe { GetForegroundWindow() }
}

/// The window `id` as it is now.
fn info(id: u32) -> Result<WindowInfo> {
    dpi_aware();
    let hwnd = handle(id);
    // SAFETY: IsWindow accepts any value and says whether it is a window.
    ensure!(unsafe { IsWindow(hwnd) } != 0, not_visible(id));
    ensure!(listable(hwnd), not_visible(id));
    ensure!(
        !minimized(hwnd),
        "The window is minimized. Restore it; it can stay behind other windows"
    );
    describe(hwnd, foreground()).ok_or_else(|| not_visible(id))
}

/// RAII owner of the GDI objects one screenshot needs.
struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u8,
    width: usize,
    height: usize,
}

impl Canvas {
    fn new(width: i32, height: i32) -> Result<Self> {
        ensure!(width > 0 && height > 0, "the window has no size");
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // Negative height: rows run top to bottom.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: Each object is checked and released by Drop on every path.
        unsafe {
            let screen = GetDC(std::ptr::null_mut());
            let dc = CreateCompatibleDC(screen);
            ReleaseDC(std::ptr::null_mut(), screen);
            ensure!(!dc.is_null(), "Could not prepare a screenshot");
            let mut bits: *mut c_void = std::ptr::null_mut();
            let bitmap = CreateDIBSection(
                dc,
                &info,
                DIB_RGB_COLORS,
                &mut bits,
                std::ptr::null_mut(),
                0,
            );
            if bitmap.is_null() || bits.is_null() {
                DeleteDC(dc);
                bail!("Could not prepare a {width}×{height} screenshot");
            }
            let previous = SelectObject(dc, bitmap);
            Ok(Self {
                dc,
                bitmap,
                previous,
                bits: bits.cast(),
                width: width as usize,
                height: height as usize,
            })
        }
    }

    fn pixels(&self) -> &[u8] {
        // SAFETY: The DIB section holds width × height 32-bit pixels and
        // lives as long as `self`.
        unsafe { std::slice::from_raw_parts(self.bits, self.width * self.height * 4) }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: Restores the DC's original bitmap, then frees both objects.
        unsafe {
            SelectObject(self.dc, self.previous);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

/// One picture of the window's client area, even while it is covered.
fn screenshot(window: &WindowInfo) -> Result<RgbaImage> {
    let hwnd = handle(window.id);
    let mut frame = RECT::default();
    // SAFETY: Writes the window rectangle into `frame`.
    ensure!(
        unsafe { GetWindowRect(hwnd, &mut frame) } != 0,
        not_visible(window.id)
    );
    let canvas = Canvas::new(frame.right - frame.left, frame.bottom - frame.top)?;
    // SAFETY: Draws the window into our own memory DC.
    let printed = unsafe { PrintWindow(hwnd, canvas.dc, PW_RENDERFULLCONTENT) } != 0;
    ensure!(printed, "Could not capture the window");
    let client = window.geometry;
    let (left, top) = client_offset(frame.left, frame.top, client)?;
    let (left, top) = (left as usize, top as usize);
    let (width, height) = (client.width as usize, client.height as usize);
    ensure!(
        left + width <= canvas.width && top + height <= canvas.height,
        "window moved during capture; try again"
    );
    let pixels = canvas.pixels();
    let row_bytes = canvas.width * 4;
    let mut bgra = Vec::with_capacity(width * height * 4);
    for row in top..top + height {
        let start = row * row_bytes + left * 4;
        bgra.extend_from_slice(&pixels[start..start + width * 4]);
    }
    RgbaImage::from_raw(client.width, client.height, bgra_to_rgba(&bgra))
        .context("Invalid window picture")
}

/// The deepest visible, enabled child control under a client point, and the
/// point in that control's own client coordinates. Posted mouse messages go
/// to the control the real pointer would hit (buttons, web views, canvases).
fn receiver(top: HWND, x: i32, y: i32) -> (HWND, i32, i32) {
    let mut hwnd = top;
    let mut point = POINT { x, y };
    for _ in 0..32 {
        // SAFETY: Read-only hit test; `point` is in `hwnd`'s client space.
        let child = unsafe {
            ChildWindowFromPointEx(
                hwnd,
                point,
                CWP_SKIPINVISIBLE | CWP_SKIPDISABLED | CWP_SKIPTRANSPARENT,
            )
        };
        if child.is_null() || child == hwnd {
            break;
        }
        // SAFETY: Converts one point from parent to child client space.
        unsafe { MapWindowPoints(hwnd, child, &mut point, 1) };
        hwnd = child;
    }
    (hwnd, point.x, point.y)
}

/// The window class of `hwnd`, or an empty string if it has none.
fn class_name(hwnd: HWND) -> String {
    let mut buffer = [0u16; 256];
    // SAFETY: Writes at most `buffer.len()` UTF-16 units into `buffer`.
    let len = unsafe { GetClassNameW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32) };
    String::from_utf16_lossy(&buffer[..len.max(0) as usize])
}

fn post(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> Result<()> {
    // SAFETY: Posting a standard mouse message with by-value parameters.
    if unsafe { PostMessageW(hwnd, message, wparam, lparam) } != 0 {
        return Ok(());
    }
    // SAFETY: Reads this thread's last error right after the failed call.
    let error = unsafe { GetLastError() };
    if error == ERROR_ACCESS_DENIED {
        bail!(
            "Windows blocked the click because the target app runs as administrator. Run Unibot as administrator too"
        );
    }
    bail!("Could not send the click to the window (error {error})")
}

fn virtual_desktop() -> WindowGeometry {
    // SAFETY: Parameterless metric queries.
    unsafe {
        WindowGeometry {
            x: GetSystemMetrics(SM_XVIRTUALSCREEN),
            y: GetSystemMetrics(SM_YVIRTUALSCREEN),
            width: GetSystemMetrics(SM_CXVIRTUALSCREEN).max(0) as u32,
            height: GetSystemMetrics(SM_CYVIRTUALSCREEN).max(0) as u32,
        }
    }
}

fn mouse_input(flags: u32, x: i32, y: i32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: x,
                dy: y,
                mouseData: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn send(inputs: &[INPUT]) {
    // SAFETY: A slice of fully initialized INPUT structs and its length.
    unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<INPUT>() as i32,
        )
    };
}

/// The top-level window the real pointer would hit at a screen point.
fn root_at(x: i32, y: i32) -> HWND {
    // SAFETY: Read-only hit tests.
    unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) }
}

/// Bring `hwnd` to the front. Windows only lets the foreground app do this,
/// so join the foreground thread's input queue for the call.
fn bring_forward(hwnd: HWND) -> bool {
    // SAFETY: Thread input is attached and detached around one call.
    unsafe {
        let current = foreground();
        if current == hwnd {
            return true;
        }
        let mut ignored = 0;
        let theirs = GetWindowThreadProcessId(current, &mut ignored);
        let ours = GetCurrentThreadId();
        let attached = theirs != 0 && theirs != ours && AttachThreadInput(ours, theirs, 1) != 0;
        SetForegroundWindow(hwnd);
        if attached {
            AttachThreadInput(ours, theirs, 0);
        }
    }
    for _ in 0..20 {
        if foreground() == hwnd {
            return true;
        }
        thread::sleep(Duration::from_millis(10));
    }
    false
}

impl Desktop {
    /// Explicit startup convenience, never called automatically or on resume.
    pub fn focus(id: u32) -> Result<()> {
        let window = info(id)?;
        ensure!(
            bring_forward(handle(id)),
            "Could not bring {} forward; focus it manually",
            window.app
        );
        Ok(())
    }

    pub fn windows() -> Result<Vec<WindowInfo>> {
        dpi_aware();
        let foreground = foreground();
        Ok(top_level_windows()
            .into_iter()
            .filter(|&hwnd| listable(hwnd) && !minimized(hwnd))
            .filter_map(|hwnd| describe(hwnd, foreground))
            .filter(|window| window.geometry.width > 80 && window.geometry.height > 80)
            .collect())
    }

    pub fn capture(id: u32) -> Result<Capture> {
        let before = info(id)?;
        let captured_at = Instant::now();
        let image = screenshot(&before)?;
        let after = info(id)?;
        ensure!(
            before.geometry == after.geometry,
            "window moved during capture; try again"
        );
        ensure!(!image.is_empty(), "captured image is empty");
        Ok(Capture {
            window: after,
            image,
            captured_at,
        })
    }

    fn recheck_background(capture: &Capture) -> Result<WindowInfo> {
        let current = info(capture.window.id)?;
        validate_background_click(&capture.window, &current, capture.captured_at.elapsed())?;
        // An open modal dialog disables its owner window.
        // SAFETY: Read-only query on a live window.
        ensure!(
            unsafe { IsWindowEnabled(handle(current.id)) } != 0,
            "A dialog of {} is open over the selected window; close it",
            current.app
        );
        ensure!(!escape_pressed(), "Escape pressed; input stopped");
        Ok(current)
    }

    /// Target the selected window. Never activates it or moves the pointer,
    /// unless `UNIBOT_CLICK_MODE=foreground` asks for a front click.
    pub fn click_background(
        &mut self,
        capture: &Capture,
        target: Point,
        stop: &AtomicBool,
    ) -> Result<()> {
        self.click_background_if(capture, target, || {
            !stop.load(std::sync::atomic::Ordering::Relaxed)
        })
    }

    /// The permit is evaluated after native preparation, immediately before down.
    pub fn click_background_if(
        &mut self,
        capture: &Capture,
        target: Point,
        allowed: impl FnOnce() -> bool,
    ) -> Result<()> {
        self.click_background_with_permit(capture, target, |post| {
            if !allowed() {
                return false;
            }
            post();
            true
        })
    }

    /// A controller can validate and post down atomically under its own lock.
    /// The permit must call its argument exactly once when returning true.
    pub fn click_background_with_permit(
        &mut self,
        capture: &Capture,
        target: Point,
        permit: impl FnOnce(&dyn Fn()) -> bool,
    ) -> Result<()> {
        if ClickMode::from_env() == ClickMode::Foreground {
            return Self::click_in_front(capture, target, permit);
        }
        let current = Self::recheck_background(capture)?;
        let (x, y) = client_point(current.geometry, target)?;
        let (control, x, y) = receiver(handle(current.id), x, y);
        ensure!(
            !ignores_posted_clicks(&class_name(control)),
            "{} ignores background clicks (it is a WinUI or Store app). Start Unibot with UNIBOT_CLICK_MODE=foreground to click it",
            current.app
        );
        let position = mouse_lparam(x, y);
        Self::recheck_background(capture)?;
        // The move tells hover-aware controls where the "pointer" is, and
        // fails first (before any press) if Windows refuses input to the app.
        post(control, WM_MOUSEMOVE, 0, position)?;
        // Always release the same control, including when Stop or Escape
        // arrives during the press. Posting cannot fail halfway for one window.
        dispatch_click_with_permit(
            permit,
            || {
                let _ = post(control, WM_LBUTTONDOWN, MK_LBUTTON, position);
            },
            || {
                let _ = post(control, WM_LBUTTONUP, 0, position);
            },
        )
    }

    /// Foreground fallback for apps that ignore posted messages: bring the
    /// window forward, click with real input, then put the previous window
    /// and the pointer back.
    fn click_in_front(
        capture: &Capture,
        target: Point,
        permit: impl FnOnce(&dyn Fn()) -> bool,
    ) -> Result<()> {
        let current = Self::recheck_background(capture)?;
        let hwnd = handle(current.id);
        let (x, y) = current.geometry.map(target)?;
        let (ax, ay) = absolute_input(x, y, virtual_desktop())?;
        let previous = foreground();
        let mut pointer = POINT { x: 0, y: 0 };
        // SAFETY: Writes the pointer position into `pointer`.
        let had_pointer = unsafe { GetCursorPos(&mut pointer) } != 0;
        ensure!(
            bring_forward(hwnd),
            "Windows did not let Unibot bring {} to the front",
            current.app
        );
        let restore = || {
            // SAFETY: Puts the pointer and the previous window back.
            unsafe {
                if had_pointer {
                    SetCursorPos(pointer.x, pointer.y);
                }
                if !previous.is_null() && previous != hwnd {
                    SetForegroundWindow(previous);
                }
            }
        };
        // Something else (a popup, an always-on-top window) may now cover
        // the target; then no real click is sent.
        let checked = Self::recheck_background(capture).and_then(|_| {
            ensure!(
                root_at(x, y) == hwnd,
                "another window covers the click target"
            );
            Ok(())
        });
        if let Err(error) = checked {
            restore();
            return Err(error);
        }
        let flags = MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK;
        let result = dispatch_click_with_permit(
            permit,
            || {
                send(&[
                    mouse_input(flags | MOUSEEVENTF_MOVE, ax, ay),
                    mouse_input(flags | MOUSEEVENTF_LEFTDOWN, ax, ay),
                ])
            },
            || send(&[mouse_input(flags | MOUSEEVENTF_LEFTUP, ax, ay)]),
        );
        // Let the app read the click before it loses focus again.
        thread::sleep(Duration::from_millis(30));
        restore();
        result
    }

    /// A real click on a window that is already in front.
    pub fn click(&mut self, capture: &Capture, target: Point) -> Result<()> {
        let current = info(capture.window.id)?;
        validate_click(&capture.window, &current, capture.captured_at.elapsed())?;
        ensure!(!escape_pressed(), "Escape pressed; input stopped");
        let (x, y) = current.geometry.map(target)?;
        let hit = root_at(x, y);
        ensure!(
            hit == handle(current.id),
            "another window covers the click target"
        );
        let (ax, ay) = absolute_input(x, y, virtual_desktop())?;
        let flags = MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK;
        dispatch_click_with_permit(
            |down| {
                down();
                true
            },
            || {
                send(&[
                    mouse_input(flags | MOUSEEVENTF_MOVE, ax, ay),
                    mouse_input(flags | MOUSEEVENTF_LEFTDOWN, ax, ay),
                ])
            },
            || send(&[mouse_input(flags | MOUSEEVENTF_LEFTUP, ax, ay)]),
        )
    }
}

mod indicator;
pub(crate) use indicator::Indicator;
