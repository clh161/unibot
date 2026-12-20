//! A small transparent window, independent of the captured window. Only the
//! UI thread touches the native surface. The click worker passes coordinates.
use crate::WindowInfo;
use unibot_core::{Point, WindowGeometry};

#[cfg(target_os = "macos")]
use crate::macos::Indicator;
#[cfg(windows)]
use crate::win32::Indicator;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ripple {
    pub(crate) id: u32,
    pub(crate) pid: u32,
    pub(crate) geometry: WindowGeometry,
    pub(crate) x: i32,
    pub(crate) y: i32,
    preview: bool,
}

impl Ripple {
    pub fn new(window: &WindowInfo, target: Point, preview: bool) -> Option<Self> {
        let (x, y) = window.geometry.map(target).ok()?;
        Some(Self {
            id: window.id,
            pid: window.pid,
            geometry: window.geometry,
            x,
            y,
            preview,
        })
    }

    /// Does a window above the target cover any part of the ring?
    pub(crate) fn overlaps(self, rect: WindowGeometry, side: i32) -> bool {
        let half = side / 2;
        rect.x < self.x.saturating_add(half)
            && rect.y < self.y.saturating_add(half)
            && i64::from(rect.x) + i64::from(rect.width) > i64::from(self.x) - i64::from(half)
            && i64::from(rect.y) + i64::from(rect.height) > i64::from(self.y) - i64::from(half)
    }

    /// Premultiplied RGBA (BGRA for a Windows DIB). Draw at the display's
    /// resolution, clipping to the target even for clicks against an edge.
    pub(crate) fn paint(self, pixels: &mut [u8], side: usize, scale: f32, progress: f32) {
        let fade = 1.0 - progress;
        let radius = 6.0 + 16.0 * (1.0 - fade * fade);
        let mut color = if self.preview {
            [255., 178., 32.]
        } else {
            [46., 224., 131.]
        };
        if cfg!(windows) {
            color.swap(0, 2);
        }
        let g = self.geometry;
        let left = (g.x - self.x) as f32;
        let top = (g.y - self.y) as f32;
        let offset = |i: usize| i as f32 + 0.5 - side as f32 / 2.0;
        pixels.fill(0);
        for (i, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let x = offset(i % side);
            let y = offset(i / side);
            if !(left..left + g.width as f32).contains(&(x / scale))
                || !(top..top + g.height as f32).contains(&(y / scale))
            {
                continue;
            }
            let distance = (x * x + y * y).sqrt();
            let edge = (distance - radius * side as f32 / 52.).abs();
            // A thin dark keyline keeps the ring legible over bright content.
            let width = side as f32 / 52.;
            let outline = (2.1 * width + 0.5 - edge).clamp(0., 1.);
            if outline == 0. || (self.preview && (y.atan2(x) * 10.).cos() < -0.25) {
                continue;
            }
            let core = (1.25 * width + 0.5 - edge).clamp(0., 1.);
            let alpha = fade * (core + (outline - core) * 0.52);
            for channel in 0..3 {
                pixel[channel] = (color[channel] * core * fade) as u8;
            }
            pixel[3] = (255. * alpha) as u8;
        }
    }
}

/// Called on the desktop event loop. A failed visibility check or draw
/// always hides the previous frame and never changes click delivery.
#[cfg(any(target_os = "macos", windows))]
pub fn draw_ripple(frame: Option<(Ripple, f32)>) {
    use std::cell::RefCell;
    thread_local! {
        static SURFACE: RefCell<Option<Indicator>> = const { RefCell::new(None) };
    }
    SURFACE.with_borrow_mut(|surface| {
        if let Some((ripple, progress)) = frame {
            if surface.is_none() {
                *surface = Indicator::new();
            }
            if let Some(indicator) = surface
                && indicator.draw(ripple, progress)
            {
                return;
            }
        }
        if let Some(indicator) = surface {
            indicator.hide();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(x: f64, preview: bool) -> Ripple {
        let window = WindowInfo {
            id: 1,
            pid: 2,
            layer: 0,
            app: String::new(),
            title: String::new(),
            focused: false,
            geometry: WindowGeometry {
                x: -500,
                y: 100,
                width: 400,
                height: 200,
            },
        };
        Ripple::new(&window, Point::new(x, 0.5), preview).unwrap()
    }

    #[test]
    fn clips_to_window_and_maps_negative_screen_positions() {
        let ripple = target(0., false);
        assert_eq!((ripple.x, ripple.y), (-500, 200));
        assert!(ripple.overlaps(ripple.geometry, 52));
        assert!(!ripple.overlaps(
            WindowGeometry {
                x: -474,
                ..ripple.geometry
            },
            52
        ));
        for scale in [1, 2] {
            let side = 52 * scale;
            let mut data = vec![255; side * side * 4];
            ripple.paint(&mut data, side, scale as f32, 0.);
            for row in data.chunks_exact(side * 4) {
                assert!(row[..side * 2].iter().all(|&v| v == 0));
            }
            assert!(data.contains(&255));
        }
    }

    #[test]
    fn ring_expands_and_fades_and_only_preview_has_gaps() {
        let render = |preview, progress| {
            let mut data = vec![0; 52 * 52 * 4];
            target(0.5, preview).paint(&mut data, 52, 1., progress);
            data
        };
        let start = render(false, 0.);
        let live = render(false, 0.5);
        let preview = render(true, 0.5);
        let alpha = |data: &[u8], x| data[(26 * 52 + 26 + x) * 4 + 3];
        assert_eq!(alpha(&start, 6usize), 255);
        assert_eq!(alpha(&live, 6), 0);
        assert!((120..=128).contains(&alpha(&live, 18)));
        assert!(
            live.as_chunks::<4>()
                .0
                .iter()
                .zip(preview.as_chunks::<4>().0)
                .any(|(l, p)| l[3] > 100 && p[3] == 0)
        );
        assert!(
            preview
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[3] > 100 && p[if cfg!(windows) { 2 } else { 0 }] > p[1])
        );
        assert!(render(false, 1.).iter().all(|&v| v == 0));
    }
}
