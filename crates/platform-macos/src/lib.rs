//! macOS window capture, native Vision OCR and guarded mouse input.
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
        "Another Mirroring window or dialog is above the selected window"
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
        previous.app.eq_ignore_ascii_case("iPhone Mirroring")
            && current.app.eq_ignore_ascii_case("iPhone Mirroring"),
        "Background input is only verified for iPhone Mirroring"
    );
    ensure!(
        previous.id > 0 && previous.pid > 0 && previous.layer == 0 && current.layer == 0,
        "Background input requires a normal Mirroring window with valid identity"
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
