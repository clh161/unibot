use crate::{Point, Rect};
use anyhow::Result;
use image::RgbaImage;

/// Match one normalized screenshot pixel, allowing a per-channel RGB tolerance.
pub fn pixel_matches(frame: &RgbaImage, point: Point, rgb: [u8; 3], tolerance: u8) -> bool {
    if frame.is_empty() || point.validate().is_err() {
        return false;
    }
    let x = (point.x * frame.width() as f64).floor() as u32;
    let y = (point.y * frame.height() as f64).floor() as u32;
    let pixel = frame.get_pixel(x, y).0;
    pixel[3] == 255
        && pixel[..3]
            .iter()
            .zip(rgb)
            .all(|(actual, expected)| actual.abs_diff(expected) <= tolerance)
}

#[derive(Clone, Copy, Debug)]
pub struct ColorRange {
    pub hue_min: f32,
    pub hue_max: f32,
    pub min_saturation: f32,
    pub min_value: f32,
}

impl ColorRange {
    pub fn matches(self, rgb: [u8; 3]) -> bool {
        let [r, g, b] = rgb.map(|v| v as f32 / 255.0);
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let delta = max - min;
        let saturation = if max == 0.0 { 0.0 } else { delta / max };
        if saturation < self.min_saturation || max < self.min_value {
            return false;
        }
        let hue = if delta == 0.0 {
            0.0
        } else if max == r {
            60.0 * ((g - b) / delta).rem_euclid(6.0)
        } else if max == g {
            60.0 * ((b - r) / delta + 2.0)
        } else {
            60.0 * ((r - g) / delta + 4.0)
        };
        if self.hue_min <= self.hue_max {
            hue >= self.hue_min && hue <= self.hue_max
        } else {
            hue >= self.hue_min || hue <= self.hue_max
        }
    }
}

pub fn color_coverage(frame: &RgbaImage, region: Rect, range: ColorRange) -> Result<f32> {
    let (left, top, right, bottom) = region.pixels(frame.width(), frame.height())?;
    let mut matched: u64 = 0;
    for y in top..bottom {
        for x in left..right {
            let pixel = frame.get_pixel(x, y).0;
            if pixel[3] > 0 && range.matches([pixel[0], pixel[1], pixel[2]]) {
                matched += 1;
            }
        }
    }
    Ok(matched as f32 / ((right - left) as u64 * (bottom - top) as u64) as f32)
}
