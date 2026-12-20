//! Window capture and guarded mouse input for macOS and Windows, plus native
//! Vision OCR on macOS. Each OS has its own module with the same public API
//! (`Desktop`, `Capture`, the permission checks); the checks in this file are
//! shared and run everywhere.
use anyhow::{Result, ensure};
use serde::Serialize;
use std::time::Duration;
use unibot_core::{Rect, WindowGeometry};

#[cfg(target_os = "macos")]
mod background;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
mod vision;
#[cfg(target_os = "macos")]
pub use macos::{
    Capture, Desktop, accessibility_allowed, escape_pressed, request_accessibility,
    request_screen_recording, screen_recording_allowed,
};
#[cfg(target_os = "macos")]
pub use vision::recognize;

#[cfg(any(target_os = "macos", windows, test))]
mod ripple;
#[cfg(windows)]
mod win32;
pub mod win32_logic;
#[cfg(any(target_os = "macos", windows))]
pub use ripple::{Ripple, draw_ripple};
#[cfg(windows)]
pub use win32::{
    Capture, Desktop, accessibility_allowed, attach_parent_console, escape_pressed,
    request_accessibility, request_screen_recording, screen_recording_allowed,
};

/// Only Windows release builds lack a console; elsewhere this does nothing.
#[cfg(not(windows))]
pub fn attach_parent_console() {}

/// Runs `work` inside an Objective-C autorelease pool on macOS, so the
/// system objects a capture makes are freed every frame. Elsewhere it just
/// runs `work`.
pub fn autoreleasepool<T>(work: impl FnOnce() -> T) -> T {
    #[cfg(target_os = "macos")]
    {
        objc2::rc::autoreleasepool(|_| work())
    }
    #[cfg(not(target_os = "macos"))]
    {
        work()
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct WindowInfo {
    pub id: u32,
    pub pid: u32,
    pub layer: i32,
    pub app: String,
    pub title: String,
    pub geometry: WindowGeometry,
    pub focused: bool,
}

/// Front-to-back WindowServer entry, including floating/modal window layers.
pub struct WindowOrderEntry {
    pub id: u32,
    pub pid: u32,
    pub layer: i32,
}

pub fn validate_background_window_order(
    expected: &WindowInfo,
    windows: &[WindowOrderEntry],
) -> Result<()> {
    ensure!(
        windows
            .iter()
            .find(|window| window.pid == expected.pid)
            .map(|window| window.id)
            == Some(expected.id),
        "Another window or dialog of the same app is above the selected window"
    );
    Ok(())
}

pub fn foremost_normal_window(windows: &[WindowInfo]) -> Option<u32> {
    windows
        .iter()
        .find(|window| {
            window.layer == 0 && window.geometry.width > 80 && window.geometry.height > 80
        })
        .map(|window| window.id)
}

pub fn vision_bounds(x: f64, y: f64, width: f64, height: f64) -> Result<Rect> {
    let bounds = Rect::new(x, 1.0 - y - height, width, height);
    bounds.validate()?;
    Ok(bounds)
}

pub fn validate_click(previous: &WindowInfo, current: &WindowInfo, age: Duration) -> Result<()> {
    validate_snapshot(previous, current, age)?;
    ensure!(
        previous.focused && current.focused,
        "target window is not in the foreground"
    );
    Ok(())
}

pub fn validate_background_click(
    previous: &WindowInfo,
    current: &WindowInfo,
    age: Duration,
) -> Result<()> {
    validate_snapshot(previous, current, age)?;
    ensure!(
        previous.app.eq_ignore_ascii_case(&current.app),
        "window now belongs to another app"
    );
    ensure!(
        previous.id > 0 && previous.pid > 0 && previous.layer == 0 && current.layer == 0,
        "Background clicks need a normal app window with a valid identity"
    );
    Ok(())
}

fn validate_snapshot(previous: &WindowInfo, current: &WindowInfo, age: Duration) -> Result<()> {
    ensure!(
        previous.id == current.id && previous.pid == current.pid,
        "window identity changed"
    );
    ensure!(
        previous.geometry == current.geometry,
        "window moved or resized; recapture before clicking"
    );
    ensure!(
        age <= Duration::from_millis(2500),
        "observation is too old to click safely"
    );
    Ok(())
}

pub fn validate_hit_window(
    expected: &WindowInfo,
    hit_pid: u32,
    hit_geometry: WindowGeometry,
) -> Result<()> {
    ensure!(
        expected.pid == hit_pid,
        "another application covers the click target"
    );
    ensure!(
        expected.geometry == hit_geometry,
        "the click target belongs to another window or dialog"
    );
    Ok(())
}

/// Presses, waits 50 ms, then releases. `permit` decides (under the caller's
/// lock) whether the press may start and calls its argument to send it; once
/// the press is sent the release always follows, even if Stop arrives in
/// between, so a target is never left with the button held down.
#[cfg(any(target_os = "macos", windows, test))]
pub(crate) fn dispatch_click_with_permit(
    permit: impl FnOnce(&dyn Fn()) -> bool,
    down: impl Fn(),
    up: impl FnOnce(),
) -> Result<()> {
    ensure!(permit(&down), "Background click cancelled before dispatch");
    std::thread::sleep(Duration::from_millis(50));
    up();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn dispatch_click(stop: &AtomicBool, down: impl Fn(), up: impl FnOnce()) -> Result<()> {
        dispatch_click_with_permit(
            |post| {
                if stop.load(Ordering::Relaxed) {
                    return false;
                }
                post();
                true
            },
            down,
            up,
        )
    }

    #[test]
    fn cancellation_before_dispatch_sends_neither_mouse_event() {
        let stop = AtomicBool::new(true);
        let sent = RefCell::new(Vec::new());
        assert!(
            dispatch_click(
                &stop,
                || sent.borrow_mut().push("down"),
                || sent.borrow_mut().push("up")
            )
            .is_err()
        );
        assert!(sent.borrow().is_empty());
    }

    #[test]
    fn cancellation_during_press_always_releases_without_another_down() {
        let stop = AtomicBool::new(false);
        let sent = RefCell::new(Vec::new());
        dispatch_click(
            &stop,
            || {
                sent.borrow_mut().push("down");
                stop.store(true, Ordering::Relaxed);
            },
            || sent.borrow_mut().push("up"),
        )
        .unwrap();
        assert_eq!(*sent.borrow(), vec!["down", "up"]);
        assert!(
            dispatch_click(
                &stop,
                || sent.borrow_mut().push("down"),
                || sent.borrow_mut().push("up")
            )
            .is_err()
        );
        assert_eq!(*sent.borrow(), vec!["down", "up"]);
    }
}
