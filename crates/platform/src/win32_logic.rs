//! The arithmetic behind the Windows backend, kept free of Win32 calls so it
//! is unit tested on every OS.
use anyhow::{Result, ensure};
use std::path::Path;
use unibot_core::{Point, WindowGeometry};

/// How the Windows backend delivers a click to the profile's window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClickMode {
    /// Post mouse messages straight to the window (the default). The pointer
    /// does not move and the window stays where it is in the stack.
    Background,
    /// For apps that ignore posted messages (most DirectX and raw-input
    /// games): bring the window to the front for one real click, then put
    /// the previous window and the pointer back.
    Foreground,
}

impl ClickMode {
    /// Reads `UNIBOT_CLICK_MODE` (`background` or `foreground`). Anything
    /// else, or nothing, is the background default.
    pub fn from_env_value(value: Option<&str>) -> Self {
        match value.map(str::trim) {
            Some(mode) if mode.eq_ignore_ascii_case("foreground") => Self::Foreground,
            _ => Self::Background,
        }
    }

    pub fn from_env() -> Self {
        Self::from_env_value(std::env::var("UNIBOT_CLICK_MODE").ok().as_deref())
    }
}

/// `MAKELPARAM(x, y)` for mouse messages: client x in the low word, client
/// y in the high word, each as a signed 16-bit value.
pub fn mouse_lparam(x: i32, y: i32) -> isize {
    let low = (x as u32) & 0xffff;
    let high = (y as u32) & 0xffff;
    ((high << 16) | low) as i32 as isize
}

/// A normalized target as pixels inside the window's client area, which is
/// what `geometry` describes on Windows.
pub fn client_point(geometry: WindowGeometry, target: Point) -> Result<(i32, i32)> {
    let (x, y) = geometry.map(target)?;
    Ok((x - geometry.x, y - geometry.y))
}

/// Where the client area starts inside a `PrintWindow` picture of the whole
/// window, whose origin is the window rectangle's top-left corner.
pub fn client_offset(
    window_left: i32,
    window_top: i32,
    client: WindowGeometry,
) -> Result<(u32, u32)> {
    let dx = client.x - window_left;
    let dy = client.y - window_top;
    ensure!(
        dx >= 0 && dy >= 0,
        "the window's client area lies outside its frame"
    );
    Ok((dx as u32, dy as u32))
}

/// Converts a top-down 32-bit BGRX/BGRA bitmap to opaque RGBA.
/// `PrintWindow` leaves alpha undefined (usually 0), so alpha is set to 255.
pub fn bgra_to_rgba(bgra: &[u8]) -> Vec<u8> {
    bgra.as_chunks::<4>()
        .0
        .iter()
        .flat_map(|pixel| [pixel[2], pixel[1], pixel[0], 255])
        .collect()
}

/// The name a profile matches windows by: the program's file name without
/// `.exe` (for example `notepad`). Store apps run inside
/// `ApplicationFrameHost`, so for those the window title is used instead.
pub fn app_name(executable: Option<&str>, title: &str) -> String {
    let stem = executable
        .map(|path| path.rsplit(['\\', '/']).next().unwrap_or(path))
        .and_then(|name| Path::new(name).file_stem()?.to_str().map(str::to_owned));
    match stem {
        Some(stem) if stem.eq_ignore_ascii_case("ApplicationFrameHost") => title.to_owned(),
        Some(stem) if !stem.is_empty() => stem,
        _ => title.to_owned(),
    }
}

/// Window classes that host WinUI or UWP content. Those controls read real
/// pointer input only, so posted mouse messages are silently dropped (the
/// Windows 11 Paint canvas, for example). Clicking them needs foreground mode.
const POINTER_ONLY_CLASSES: [&str; 4] = [
    "Microsoft.UI.Content.DesktopChildSiteBridge",
    "Windows.UI.Composition.DesktopWindowContentBridge",
    "Windows.UI.Core.CoreWindow",
    "ApplicationFrameInputSinkWindow",
];

/// Whether a control of this window class ignores posted clicks.
pub fn ignores_posted_clicks(class: &str) -> bool {
    POINTER_ONLY_CLASSES
        .iter()
        .any(|known| class.eq_ignore_ascii_case(known))
}

/// `SendInput` absolute coordinates: 0..=65535 across the virtual desktop.
pub fn absolute_input(x: i32, y: i32, desktop: WindowGeometry) -> Result<(i32, i32)> {
    ensure!(
        desktop.width > 1 && desktop.height > 1,
        "the desktop has no size"
    );
    let scale = |value: i32, origin: i32, size: u32| -> i32 {
        let offset = f64::from(value - origin).clamp(0.0, f64::from(size - 1));
        (offset * 65535.0 / f64::from(size - 1)).round() as i32
    };
    Ok((
        scale(x, desktop.x, desktop.width),
        scale(y, desktop.y, desktop.height),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client() -> WindowGeometry {
        WindowGeometry {
            x: 108,
            y: 151,
            width: 800,
            height: 600,
        }
    }

    #[test]
    fn winui_controls_ignore_posted_clicks() {
        // Windows 11 Paint's canvas, under the point the bot clicks.
        assert!(ignores_posted_clicks(
            "Microsoft.UI.Content.DesktopChildSiteBridge"
        ));
        assert!(ignores_posted_clicks("Windows.UI.Core.CoreWindow"));
        // Classic controls take posted clicks: Character Map's grid,
        // Notepad's text box, an MFC view.
        for class in ["CharGridWClass", "RichEditD2DPT", "AfxWnd140u", "Button"] {
            assert!(!ignores_posted_clicks(class), "{class}");
        }
    }

    #[test]
    fn click_mode_defaults_to_background() {
        assert_eq!(ClickMode::from_env_value(None), ClickMode::Background);
        assert_eq!(ClickMode::from_env_value(Some("")), ClickMode::Background);
        assert_eq!(
            ClickMode::from_env_value(Some("sideways")),
            ClickMode::Background
        );
        assert_eq!(
            ClickMode::from_env_value(Some(" Foreground ")),
            ClickMode::Foreground
        );
    }

    #[test]
    fn lparam_packs_client_coordinates_like_makelparam() {
        assert_eq!(mouse_lparam(0, 0), 0);
        assert_eq!(mouse_lparam(10, 20), (20 << 16) | 10);
        assert_eq!(mouse_lparam(0xffff, 0) & 0xffff, 0xffff);
        // A negative y keeps its sign the way GET_Y_LPARAM reads it back.
        let packed = mouse_lparam(5, -3);
        assert_eq!((packed & 0xffff) as i16, 5);
        assert_eq!(((packed >> 16) & 0xffff) as u16 as i16, -3);
    }

    #[test]
    fn targets_map_into_the_client_area() {
        assert_eq!(
            client_point(client(), Point::new(0.0, 0.0)).unwrap(),
            (0, 0)
        );
        assert_eq!(
            client_point(client(), Point::new(0.5, 0.25)).unwrap(),
            (400, 150)
        );
        assert_eq!(
            client_point(client(), Point::new(0.9999, 0.9999)).unwrap(),
            (799, 599)
        );
        assert!(client_point(client(), Point::new(f64::NAN, 0.5)).is_err());
        assert!(client_point(client(), Point::new(1.0, 0.5)).is_err());
    }

    #[test]
    fn client_area_is_cropped_from_the_window_picture() {
        assert_eq!(client_offset(100, 120, client()).unwrap(), (8, 31));
        assert!(client_offset(200, 120, client()).is_err());
    }

    #[test]
    fn pixels_become_opaque_rgba() {
        assert_eq!(
            bgra_to_rgba(&[1, 2, 3, 0, 10, 20, 30, 7]),
            vec![3, 2, 1, 255, 30, 20, 10, 255]
        );
    }

    #[test]
    fn app_names_come_from_the_program_file() {
        assert_eq!(
            app_name(
                Some(r"C:\Windows\System32\notepad.exe"),
                "Untitled - Notepad"
            ),
            "notepad"
        );
        assert_eq!(
            app_name(Some(r"C:\Program Files\My Game\Game.EXE"), "My Game"),
            "Game"
        );
        assert_eq!(
            app_name(
                Some(r"C:\Windows\System32\ApplicationFrameHost.exe"),
                "Calculator"
            ),
            "Calculator"
        );
        assert_eq!(app_name(None, "Some window"), "Some window");
    }

    #[test]
    fn absolute_input_spans_the_virtual_desktop() {
        let desktop = WindowGeometry {
            x: -1920,
            y: 0,
            width: 3840,
            height: 1080,
        };
        assert_eq!(absolute_input(-1920, 0, desktop).unwrap(), (0, 0));
        assert_eq!(absolute_input(1919, 1079, desktop).unwrap(), (65535, 65535));
        let (x, _) = absolute_input(0, 0, desktop).unwrap();
        assert!((32760..=32780).contains(&x));
    }
}
