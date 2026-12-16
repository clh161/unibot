use crate::{
    WindowInfo, WindowOrderEntry, background, foremost_normal_window, validate_background_click,
    validate_background_window_order, validate_click, validate_hit_window,
};
use anyhow::{Context, Result, bail, ensure};
use enigo::{Button, Coordinate, Direction, Enigo, Mouse, Settings};
use image::RgbaImage;
use objc2_app_kit::NSWorkspace;
use objc2_core_foundation::{
    CFDictionary, CFNumber, CFNumberType, CFString, CGPoint, CGRect, CGSize,
};
#[allow(deprecated)]
use objc2_core_graphics::CGWindowListCreateImage;
use objc2_core_graphics::{
    CGDataProvider, CGEvent, CGImage, CGRectMakeWithDictionaryRepresentation, CGWindowImageOption,
    CGWindowListCopyWindowInfo, CGWindowListOption,
};
use objc2_foundation::{NSNumber, NSString};
use std::ffi::c_void;
use std::{sync::atomic::AtomicBool, time::Instant};
use unibot_core::{Point, WindowGeometry};

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
    fn CGEventSourceKeyState(state: i32, key: u16) -> bool;
}
#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: *const c_void) -> bool;
    static kAXTrustedCheckOptionPrompt: *const c_void;
    fn AXUIElementCreateSystemWide() -> *const c_void;
    fn AXUIElementCreateApplication(pid: i32) -> *const c_void;
    fn AXUIElementSetAttributeValue(
        element: *const c_void,
        attribute: *const c_void,
        value: *const c_void,
    ) -> i32;
    fn AXUIElementCopyElementAtPosition(
        element: *const c_void,
        x: f32,
        y: f32,
        result: *mut *const c_void,
    ) -> i32;
    fn AXUIElementGetPid(element: *const c_void, pid: *mut i32) -> i32;
    fn AXUIElementCopyAttributeValue(
        element: *const c_void,
        attribute: *const c_void,
        value: *mut *const c_void,
    ) -> i32;
    fn AXValueGetValue(value: *const c_void, kind: i32, output: *mut c_void) -> bool;
}
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(value: *const c_void);
    static kCFBooleanTrue: *const c_void;
    fn CFDictionaryCreate(
        allocator: *const c_void,
        keys: *const *const c_void,
        values: *const *const c_void,
        count: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> *const c_void;
    static kCFTypeDictionaryKeyCallBacks: u8;
    static kCFTypeDictionaryValueCallBacks: u8;
}

struct OwnedCf(*const c_void);
impl OwnedCf {
    fn checked(value: *const c_void) -> Result<Self> {
        ensure!(!value.is_null(), "Accessibility returned no element");
        Ok(Self(value))
    }
}
impl Drop for OwnedCf {
    fn drop(&mut self) {
        // SAFETY: Each instance owns exactly one non-null Create/Copy result.
        unsafe { CFRelease(self.0) }
    }
}

fn attribute(element: &OwnedCf, name: &str) -> Result<OwnedCf> {
    let key = CFString::from_str(name);
    let mut result = std::ptr::null();
    // SAFETY: Valid retained AX element and CFString; result is a +1 Copy.
    let error = unsafe {
        AXUIElementCopyAttributeValue(
            element.0,
            (key.as_ref() as *const CFString).cast(),
            &mut result,
        )
    };
    ensure!(
        error == 0,
        "Could not resolve Accessibility {name} ({error}); refusing click"
    );
    OwnedCf::checked(result)
}

fn focused_pid() -> Option<u32> {
    // SAFETY: Parameterless Create returns an owned AX object; copied focused
    // application is retained for the read. This avoids AppKit focus caching
    // in command-line processes without an application run loop.
    unsafe {
        let system = OwnedCf::checked(AXUIElementCreateSystemWide()).ok()?;
        let application = attribute(&system, "AXFocusedApplication").ok()?;
        let mut pid: i32 = 0;
        (AXUIElementGetPid(application.0, &mut pid) == 0 && pid > 0).then_some(pid as u32)
    }
}

#[repr(C)]
#[derive(Default)]
struct Pair {
    first: f64,
    second: f64,
}

fn hit_test(expected: &WindowInfo, x: i32, y: i32) -> Result<()> {
    // SAFETY: All AX/CF references are retained by OwnedCf and released on
    // every exit. AXValueGetValue validates the requested CGPoint/CGSize type
    // before copying into ABI-compatible pairs of CGFloat (f64 on macOS).
    unsafe {
        let system = OwnedCf::checked(AXUIElementCreateSystemWide())?;
        let mut element = std::ptr::null();
        let error = AXUIElementCopyElementAtPosition(system.0, x as f32, y as f32, &mut element);
        ensure!(
            error == 0,
            "Accessibility hit test failed ({error}); refusing click"
        );
        let element = OwnedCf::checked(element)?;
        let mut pid: i32 = 0;
        ensure!(
            AXUIElementGetPid(element.0, &mut pid) == 0 && pid > 0,
            "Could not identify the click target"
        );
        // AXWindow may be absent when the hit element is already the window;
        // its own full geometry must still match the captured window.
        let containing_window = attribute(&element, "AXWindow").ok();
        let window = containing_window.as_ref().unwrap_or(&element);
        let position = attribute(window, "AXPosition")?;
        let size = attribute(window, "AXSize")?;
        let mut origin = Pair::default();
        let mut dimensions = Pair::default();
        ensure!(
            AXValueGetValue(position.0, 1, (&mut origin as *mut Pair).cast()),
            "Invalid Accessibility window position"
        );
        ensure!(
            AXValueGetValue(size.0, 2, (&mut dimensions as *mut Pair).cast()),
            "Invalid Accessibility window size"
        );
        ensure!(
            [
                origin.first,
                origin.second,
                dimensions.first,
                dimensions.second
            ]
            .iter()
            .all(|value| value.is_finite()),
            "Invalid Accessibility window geometry"
        );
        ensure!(
            dimensions.first > 0.0 && dimensions.second > 0.0,
            "Empty Accessibility window geometry"
        );
        validate_hit_window(
            expected,
            pid as u32,
            WindowGeometry {
                x: origin.first.round() as i32,
                y: origin.second.round() as i32,
                width: dimensions.first.round() as u32,
                height: dimensions.second.round() as u32,
            },
        )
    }
}

pub fn screen_recording_allowed() -> bool {
    // SAFETY: Apple's parameterless, read-only permission query.
    unsafe { CGPreflightScreenCaptureAccess() }
}
pub fn accessibility_allowed() -> bool {
    // SAFETY: Queries trust without prompting or changing any permission.
    unsafe { AXIsProcessTrusted() }
}
/// Ask macOS to list this app under Accessibility and show its "allow"
/// prompt. Returns whether access is already granted. Changes nothing itself:
/// the user still switches it on in System Settings.
pub fn request_accessibility() -> bool {
    // SAFETY: Builds a +1 CFDictionary {kAXTrustedCheckOptionPrompt: true}
    // with the standard CFType callbacks, passes it to AX, then releases it.
    unsafe {
        let keys = [kAXTrustedCheckOptionPrompt];
        let values = [kCFBooleanTrue];
        let options = CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            1,
            (&raw const kCFTypeDictionaryKeyCallBacks).cast(),
            (&raw const kCFTypeDictionaryValueCallBacks).cast(),
        );
        if options.is_null() {
            return AXIsProcessTrusted();
        }
        let trusted = AXIsProcessTrustedWithOptions(options);
        CFRelease(options);
        trusted
    }
}

/// Ask macOS to list this app under Screen & System Audio Recording. Returns
/// whether access is already granted; a new grant needs an app restart.
pub fn request_screen_recording() -> bool {
    // SAFETY: Apple's parameterless permission request.
    unsafe { CGRequestScreenCaptureAccess() }
}

pub fn escape_pressed() -> bool {
    // SAFETY: Query the HID system's physical Escape key (macOS keycode 53).
    unsafe { CGEventSourceKeyState(1, 53) }
}

pub struct Capture {
    pub window: WindowInfo,
    pub image: RgbaImage,
    pub captured_at: Instant,
}

/// Construction is inert. Enigo is created lazily only inside `click`.
#[derive(Default)]
pub struct Desktop {
    input: Option<Enigo>,
}

/// One window as WindowServer lists it.
struct Listed {
    id: u32,
    pid: u32,
    layer: i32,
    app: Option<String>,
    title: Option<String>,
    geometry: Option<WindowGeometry>,
    shared: bool,
}

impl Listed {
    /// Windows the app can see and capture, as `Desktop::windows` lists them.
    fn capturable(&self) -> bool {
        self.shared
            && self.title.is_some()
            && !(self.title.as_deref() == Some("StatusIndicator")
                && self.app.as_deref() == Some("Window Server"))
    }

    fn info(&self, focused: Option<u32>) -> Option<WindowInfo> {
        Some(WindowInfo {
            id: self.id,
            pid: self.pid,
            layer: self.layer,
            app: self.app.clone()?,
            title: self.title.clone()?,
            geometry: self.geometry?,
            focused: focused == Some(self.pid),
        })
    }
}

/// Every on-screen window, front to back, from a single WindowServer query.
/// Reading each property with its own query (as xcap does) cost about 4 ms
/// per window lookup, several times per frame.
fn list_windows() -> Result<Vec<Listed>> {
    // SAFETY: CoreGraphics returns CFDictionary entries with documented
    // CFNumber, CFString and bounds-dictionary values. All references stay
    // within the retained array's lifetime; no pointers are retained.
    unsafe {
        let list = CGWindowListCopyWindowInfo(
            CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements,
            0,
        )
        .context("Could not read the window list")?;
        let keys = [
            "kCGWindowNumber",
            "kCGWindowOwnerPID",
            "kCGWindowLayer",
            "kCGWindowOwnerName",
            "kCGWindowName",
            "kCGWindowBounds",
            "kCGWindowSharingState",
        ]
        .map(CFString::from_str);
        let [
            number_key,
            pid_key,
            layer_key,
            owner_key,
            name_key,
            bounds_key,
            sharing_key,
        ] = keys
            .each_ref()
            .map(|key| (key.as_ref() as *const CFString).cast::<c_void>());
        let mut windows = Vec::with_capacity(list.count() as usize);
        for index in 0..list.count() {
            let dictionary = list.value_at_index(index) as *const CFDictionary;
            if dictionary.is_null() {
                continue;
            }
            let dictionary = &*dictionary;
            let value = |key: *const c_void| dictionary.value(key);
            let number = |name: *const c_void| -> Option<i32> {
                let raw = value(name);
                if raw.is_null() {
                    return None;
                }
                let mut number: i32 = 0;
                (&*(raw as *const CFNumber))
                    .value(CFNumberType::IntType, (&mut number as *mut i32).cast())
                    .then_some(number)
            };
            let text = |name: *const c_void| -> Option<String> {
                let raw = value(name);
                (!raw.is_null()).then(|| (&*(raw as *const CFString)).to_string())
            };
            let geometry = {
                let raw = value(bounds_key);
                let mut rect = CGRect::default();
                (!raw.is_null()
                    && CGRectMakeWithDictionaryRepresentation(
                        Some(&*(raw as *const CFDictionary)),
                        &mut rect,
                    ))
                .then_some(WindowGeometry {
                    x: rect.origin.x as i32,
                    y: rect.origin.y as i32,
                    width: rect.size.width as u32,
                    height: rect.size.height as u32,
                })
            };
            if let (Some(id), Some(pid), Some(layer)) =
                (number(number_key), number(pid_key), number(layer_key))
            {
                windows.push(Listed {
                    id: id as u32,
                    pid: pid as u32,
                    layer,
                    app: text(owner_key),
                    title: text(name_key),
                    geometry,
                    shared: number(sharing_key).is_some_and(|state| state != 0),
                });
            }
        }
        Ok(windows)
    }
}

fn window_order(windows: &[Listed]) -> Vec<WindowOrderEntry> {
    windows
        .iter()
        .map(|window| WindowOrderEntry {
            id: window.id,
            pid: window.pid,
            layer: window.layer,
        })
        .collect()
}

/// The app with keyboard focus: from Accessibility when allowed, which also
/// works in processes without an AppKit run loop, else from AppKit.
fn focus_reading() -> Option<u32> {
    if accessibility_allowed() {
        return focused_pid();
    }
    // `activeApplication` is deprecated, but unlike `frontmostApplication` it
    // is current in a process that started before the focus changed.
    #[allow(deprecated)]
    let active = NSWorkspace::sharedWorkspace().activeApplication()?;
    let pid = active.valueForKey(&NSString::from_str("NSApplicationProcessIdentifier"))?;
    Some(pid.downcast::<NSNumber>().ok()?.intValue() as u32)
}

fn not_visible(id: u32) -> anyhow::Error {
    anyhow::anyhow!("Window {id} is not visible; reopen it and run `windows` again")
}

/// Window `id` and the list it was read from, from one query.
fn info_with_order(id: u32) -> Result<(WindowInfo, Vec<Listed>)> {
    let windows = list_windows()?;
    let info = windows
        .iter()
        .find(|window| window.id == id && window.capturable())
        .and_then(|window| window.info(focus_reading()))
        .ok_or_else(|| not_visible(id))?;
    Ok((info, windows))
}

fn info(id: u32) -> Result<WindowInfo> {
    Ok(info_with_order(id)?.0)
}

/// One screenshot of a window. macOS takes about 20 ms for this whatever
/// the size, so the bot loop takes one per check and nothing else slow.
fn screenshot(window: &WindowInfo) -> Result<RgbaImage> {
    let g = window.geometry;
    screenshot_rect(
        window.id,
        CGRect::new(
            CGPoint::new(f64::from(g.x), f64::from(g.y)),
            CGSize::new(f64::from(g.width), f64::from(g.height)),
        ),
    )
}

/// Screenshot only part of a window, for measuring what capture costs by
/// size. `area` is (x, y, width, height) in points from the window's corner.
pub fn screenshot_area(window: &WindowInfo, area: (f64, f64, f64, f64)) -> Result<RgbaImage> {
    let g = window.geometry;
    screenshot_rect(
        window.id,
        CGRect::new(
            CGPoint::new(f64::from(g.x) + area.0, f64::from(g.y) + area.1),
            CGSize::new(area.2, area.3),
        ),
    )
}

fn screenshot_rect(id: u32, rect: CGRect) -> Result<RgbaImage> {
    #[allow(deprecated)]
    let image = CGWindowListCreateImage(
        rect,
        CGWindowListOption::OptionIncludingWindow,
        id,
        CGWindowImageOption::Default,
    )
    .context("Could not capture the window")?;
    let width = CGImage::width(Some(&image));
    let height = CGImage::height(Some(&image));
    let stride = CGImage::bytes_per_row(Some(&image));
    let data = CGDataProvider::data(CGImage::data_provider(Some(&image)).as_deref())
        .context("Could not read the window picture")?;
    let bytes = data.to_vec();
    ensure!(
        width > 0 && stride >= width * 4 && bytes.len() >= stride * height,
        "captured image is empty"
    );
    let mut rgba = Vec::with_capacity(width * height * 4);
    for row in bytes.chunks_exact(stride).take(height) {
        rgba.extend(
            row[..width * 4]
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|bgra| [bgra[2], bgra[1], bgra[0], bgra[3]]),
        );
    }
    RgbaImage::from_raw(width as u32, height as u32, rgba).context("Invalid window picture")
}

impl Desktop {
    /// Explicit startup convenience, never called automatically or on resume.
    pub fn focus(id: u32) -> Result<()> {
        ensure!(
            accessibility_allowed(),
            "--focus requires computer-control permission for the launching app"
        );
        let window = info(id)?;
        let key = CFString::from_str("AXFrontmost");
        // SAFETY: A valid process ID identifies the selected application. AX
        // owns no input refs; the application object is released by OwnedCf.
        unsafe {
            let application =
                OwnedCf::checked(AXUIElementCreateApplication(i32::try_from(window.pid)?))?;
            let error = AXUIElementSetAttributeValue(
                application.0,
                (key.as_ref() as *const CFString).cast(),
                kCFBooleanTrue,
            );
            ensure!(
                error == 0,
                "Could not bring {} forward ({error}); focus it manually",
                window.app
            );
        }
        Ok(())
    }

    pub fn windows() -> Result<Vec<WindowInfo>> {
        ensure!(
            screen_recording_allowed(),
            "Screen Recording permission is required. Enable the launching app as listed in System Settings (Unibot, your IDE or Terminal) in Privacy & Security > Screen & System Audio Recording, then restart it"
        );
        let focused = focus_reading();
        Ok(list_windows()?
            .iter()
            .filter(|window| window.capturable())
            .filter_map(|window| window.info(focused))
            .filter(|window| {
                window.layer == 0 && window.geometry.width > 80 && window.geometry.height > 80
            })
            .collect())
    }

    pub fn capture(id: u32) -> Result<Capture> {
        ensure!(
            screen_recording_allowed(),
            "Screen Recording permission is missing; enable it for the launching app in System Settings > Privacy & Security"
        );
        let before = info(id)?;
        let captured_at = Instant::now();
        let image = screenshot(&before)?;
        Self::finish_capture(before, image, captured_at)
    }

    fn finish_capture(
        before: WindowInfo,
        image: RgbaImage,
        captured_at: Instant,
    ) -> Result<Capture> {
        let after = info(before.id)?;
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

    fn recheck(capture: &Capture) -> Result<()> {
        let current = info(capture.window.id)?;
        validate_click(&capture.window, &current, capture.captured_at.elapsed())?;
        // xcap focus is process-wide. Also require the selected window to be
        // the first sizeable window in z-order, rejecting app dialogs/overlays.
        ensure!(
            foremost_normal_window(&Self::windows()?) == Some(capture.window.id),
            "another window is in front of the target"
        );
        ensure!(!escape_pressed(), "Escape pressed; input stopped");
        Ok(())
    }

    fn recheck_background(capture: &Capture) -> Result<WindowInfo> {
        let (current, windows) = info_with_order(capture.window.id)?;
        validate_background_click(&capture.window, &current, capture.captured_at.elapsed())?;
        validate_background_window_order(&current, &window_order(&windows))?;
        ensure!(!escape_pressed(), "Escape pressed; input stopped");
        Ok(current)
    }

    /// Target the selected app's process/window. Never activates an app,
    /// moves the pointer, posts a global click, or falls back to `click`.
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
        ensure!(
            accessibility_allowed(),
            "Background clicks need computer-control permission for the launching app"
        );
        let current = Self::recheck_background(capture)?;
        let (down, up) = background::click_events(&current, target)?;
        // Revalidate after constructing both events and immediately before input.
        Self::recheck_background(capture)?;
        let pid = i32::try_from(current.pid).context("Invalid process ID for the target window")?;
        if !current.focused {
            // Without this, many apps silently ignore clicks while another
            // app is in front. It does not bring the app forward.
            background::focus_without_raise(pid, current.id)?;
        }
        // Always release the same targeted window, including when Stop/Escape
        // arrives during the press. No fallible operation occurs between posts.
        background::dispatch_click_with_permit(
            permit,
            || CGEvent::post_to_pid(pid, Some(&down)),
            || CGEvent::post_to_pid(pid, Some(&up)),
        )
    }

    pub fn click(&mut self, capture: &Capture, target: Point) -> Result<()> {
        ensure!(
            accessibility_allowed(),
            "Computer-control permission is required for live clicks; enable the launching app in System Settings > Privacy & Security > Device Control and Data Access (Accessibility on older macOS)"
        );
        Self::recheck(capture)?;
        let (x, y) = capture.window.geometry.map(target)?;
        hit_test(&capture.window, x, y)?;
        if self.input.is_none() {
            self.input = Some(
                Enigo::new(&Settings {
                    open_prompt_to_get_permissions: false,
                    ..Settings::default()
                })
                .context("Could not initialize mouse input")?,
            );
        }
        let Some(input) = self.input.as_mut() else {
            bail!("mouse input is unavailable")
        };
        input
            .move_mouse(x, y, Coordinate::Abs)
            .context("Could not move the pointer")?;
        Self::recheck(capture)?;
        hit_test(&capture.window, x, y)?;
        input
            .button(Button::Left, Direction::Click)
            .context("Could not click")?;
        Ok(())
    }
}
