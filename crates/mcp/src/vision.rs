//! Pictures of saved snapshots for the agent: cropped, scaled down to save
//! tokens, with an optional fraction grid and the profile's checks drawn on.
//! Exact colours come from sample_pixels and find_colour instead, because a
//! model reading RGB off a picture is off by tens of units.
use anyhow::{Context, Result, ensure};
use image::{RgbaImage, imageops};
use unibot_core::{Point, Rect};
use unibot_rules::{Check, RuleProfile};

/// The longest side of a picture sent to the agent, unless it asks otherwise.
pub const DEFAULT_MAX_SIZE: u32 = 800;

/// A crop of `frame` (window fractions) scaled to fit `max_size`.
pub struct View {
    pub image: RgbaImage,
    pub crop: Rect,
}

impl View {
    pub fn new(frame: &RgbaImage, crop: Option<Rect>, max_size: u32) -> Result<Self> {
        let crop = crop.unwrap_or(Rect::new(0.0, 0.0, 1.0, 1.0));
        crop.validate().context("crop must be inside the window")?;
        let (left, top, right, bottom) = crop.pixels(frame.width(), frame.height())?;
        ensure!(right > left && bottom > top, "crop is empty");
        let part = imageops::crop_imm(frame, left, top, right - left, bottom - top).to_image();
        let max_size = max_size.clamp(64, 2048);
        let (w, h) = part.dimensions();
        let scale = (f64::from(max_size) / f64::from(w.max(h))).min(1.0);
        let image = if scale < 1.0 {
            imageops::resize(
                &part,
                ((f64::from(w) * scale).round() as u32).max(1),
                ((f64::from(h) * scale).round() as u32).max(1),
                imageops::FilterType::Triangle,
            )
        } else {
            part
        };
        // The crop actually shown, after snapping to whole frame pixels.
        let (fw, fh) = (f64::from(frame.width()), f64::from(frame.height()));
        let crop = Rect::new(
            f64::from(left) / fw,
            f64::from(top) / fh,
            f64::from(right - left) / fw,
            f64::from(bottom - top) / fh,
        );
        Ok(Self { image, crop })
    }

    /// A window fraction as a pixel of this picture, if it is inside it.
    fn to_px(&self, p: Point) -> Option<(i64, i64)> {
        let x = (p.x - self.crop.x) / self.crop.width * f64::from(self.image.width());
        let y = (p.y - self.crop.y) / self.crop.height * f64::from(self.image.height());
        (x >= 0.0
            && y >= 0.0
            && x < f64::from(self.image.width())
            && y < f64::from(self.image.height()))
        .then_some((x as i64, y as i64))
    }

    fn blend(&mut self, x: i64, y: i64, rgb: [u8; 3], alpha: f32) {
        if x < 0
            || y < 0
            || x >= i64::from(self.image.width())
            || y >= i64::from(self.image.height())
        {
            return;
        }
        let p = self.image.get_pixel_mut(x as u32, y as u32);
        for (channel, want) in p.0.iter_mut().zip(rgb) {
            *channel =
                (f32::from(*channel) * (1.0 - alpha) + f32::from(want) * alpha).round() as u8;
        }
    }

    /// Lines every `step` of the window with their value in percent, so the
    /// agent can read positions off the picture.
    pub fn draw_grid(&mut self) {
        let span = self.crop.width.max(self.crop.height);
        let step = [0.01, 0.02, 0.05, 0.1]
            .into_iter()
            .find(|s| span / s <= 12.0)
            .unwrap_or(0.1);
        let (w, h) = (self.image.width() as i64, self.image.height() as i64);
        let first = |start: f64| (start / step).ceil() as i64;
        for n in first(self.crop.x)..=((self.crop.x + self.crop.width) / step) as i64 {
            let frac = n as f64 * step;
            let Some((x, _)) = self.to_px(Point::new(frac, self.crop.y)) else {
                continue;
            };
            for y in 0..h {
                self.blend(x, y, [255, 255, 0], 0.55);
            }
            self.label(x + 2, 2, (frac * 100.0).round() as u32);
        }
        for n in first(self.crop.y)..=((self.crop.y + self.crop.height) / step) as i64 {
            let frac = n as f64 * step;
            let Some((_, y)) = self.to_px(Point::new(self.crop.x, frac)) else {
                continue;
            };
            for x in 0..w {
                self.blend(x, y, [0, 255, 255], 0.55);
            }
            // The top row already holds the vertical lines' labels.
            if y >= 16 {
                self.label(2, y + 2, (frac * 100.0).round() as u32);
            }
        }
    }

    /// Each rule's pixel points (crosses) and region areas (boxes), numbered
    /// by the rule's position in the profile; screens are drawn unnumbered.
    pub fn draw_checks(&mut self, profile: &RuleProfile) {
        for screen in &profile.screens {
            self.draw_check(&screen.check, None, [255, 255, 255]);
        }
        for (i, rule) in profile.rules.iter().enumerate() {
            let colour = if rule.enabled {
                [255, 0, 255]
            } else {
                [160, 160, 160]
            };
            self.draw_check(&rule.when, Some(i as u32 + 1), colour);
        }
    }

    fn draw_check(&mut self, check: &Check, number: Option<u32>, rgb: [u8; 3]) {
        match check {
            Check::Pixel { point, .. } => {
                if let Some((x, y)) = self.to_px(*point) {
                    for d in -6i64..=6 {
                        if d.abs() > 1 {
                            self.blend(x + d, y, rgb, 1.0);
                            self.blend(x, y + d, rgb, 1.0);
                        }
                    }
                    if let Some(n) = number {
                        self.label(x + 4, y + 4, n);
                    }
                }
            }
            Check::Region { rect, .. } => {
                let a = self.clamp_px(Point::new(rect.x, rect.y));
                let b = self.clamp_px(Point::new(rect.x + rect.width, rect.y + rect.height));
                if let (Some((x0, y0)), Some((x1, y1))) = (a, b) {
                    for x in x0..=x1 {
                        self.blend(x, y0, rgb, 1.0);
                        self.blend(x, y1, rgb, 1.0);
                    }
                    for y in y0..=y1 {
                        self.blend(x0, y, rgb, 1.0);
                        self.blend(x1, y, rgb, 1.0);
                    }
                    if let Some(n) = number {
                        self.label(x0 + 2, y0 + 2, n);
                    }
                }
            }
            Check::All(checks) | Check::Any(checks) => {
                for c in checks {
                    self.draw_check(c, number, rgb);
                }
            }
            Check::Not(inner) => self.draw_check(inner, number, rgb),
            Check::Template { .. } | Check::Screen { .. } => {}
        }
    }

    /// Like `to_px`, but a point outside the picture is moved to its edge, so
    /// a box that is partly outside the crop is still drawn.
    fn clamp_px(&self, p: Point) -> Option<(i64, i64)> {
        let (w, h) = (self.image.width() as i64, self.image.height() as i64);
        let x = ((p.x - self.crop.x) / self.crop.width * w as f64) as i64;
        let y = ((p.y - self.crop.y) / self.crop.height * h as f64) as i64;
        Some((x.clamp(0, w - 1), y.clamp(0, h - 1)))
    }

    /// A number in a small pixel font, white on black.
    fn label(&mut self, x: i64, y: i64, value: u32) {
        let text = value.to_string();
        let scale = 2;
        let width = text.len() as i64 * 4 * scale + scale;
        for dy in 0..(5 * scale + 2 * scale) {
            for dx in 0..width {
                self.blend(x + dx, y + dy, [0, 0, 0], 0.75);
            }
        }
        for (i, ch) in text.bytes().enumerate() {
            let glyph = DIGITS[usize::from(ch - b'0')];
            for (row, bits) in glyph.iter().enumerate() {
                for col in 0..3 {
                    if bits & (0b100 >> col) != 0 {
                        for sy in 0..scale {
                            for sx in 0..scale {
                                self.blend(
                                    x + scale + i as i64 * 4 * scale + col * scale + sx,
                                    y + scale + row as i64 * scale + sy,
                                    [255, 255, 255],
                                    1.0,
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    pub fn png(&self) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        self.image.write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )?;
        Ok(bytes)
    }
}

/// 3x5 digits, one row per byte (high bit = left column).
const DIGITS: [[u8; 5]; 10] = [
    [0b111, 0b101, 0b101, 0b101, 0b111],
    [0b010, 0b110, 0b010, 0b010, 0b111],
    [0b111, 0b001, 0b111, 0b100, 0b111],
    [0b111, 0b001, 0b111, 0b001, 0b111],
    [0b101, 0b101, 0b111, 0b001, 0b001],
    [0b111, 0b100, 0b111, 0b001, 0b111],
    [0b111, 0b100, 0b111, 0b101, 0b111],
    [0b111, 0b001, 0b010, 0b010, 0b010],
    [0b111, 0b101, 0b111, 0b101, 0b111],
    [0b111, 0b101, 0b111, 0b001, 0b111],
];

/// The colours around one point, so the agent can pick a tolerance.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sample {
    pub point: Point,
    /// The frame pixel read, as the engine reads it.
    pub pixel: [u32; 2],
    pub rgb: [u8; 3],
    pub hex: String,
    /// Per-channel lowest and highest values within `radius` pixels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<[u8; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<[u8; 3]>,
}

pub fn sample(frame: &RgbaImage, point: Point, radius: u32) -> Result<Sample> {
    point.validate()?;
    let rgb = unibot_rules::pixel_at(frame, point).context("empty snapshot")?;
    let x = (point.x * f64::from(frame.width())).floor() as u32;
    let y = (point.y * f64::from(frame.height())).floor() as u32;
    let (mut min, mut max) = (rgb, rgb);
    let r = radius.min(20);
    for py in y.saturating_sub(r)..=(y + r).min(frame.height() - 1) {
        for px in x.saturating_sub(r)..=(x + r).min(frame.width() - 1) {
            let p = frame.get_pixel(px, py).0;
            for i in 0..3 {
                min[i] = min[i].min(p[i]);
                max[i] = max[i].max(p[i]);
            }
        }
    }
    Ok(Sample {
        point,
        pixel: [x, y],
        hex: format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]),
        rgb,
        min: (r > 0).then_some(min),
        max: (r > 0).then_some(max),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn frame() -> RgbaImage {
        let mut img = RgbaImage::from_pixel(400, 800, Rgba([10, 10, 10, 255]));
        for y in 400..800 {
            for x in 0..400 {
                img.put_pixel(x, y, Rgba([200, 30, 40, 255]));
            }
        }
        img
    }

    #[test]
    fn scales_to_the_longest_side_and_keeps_fractions() {
        let view = View::new(&frame(), None, 400).unwrap();
        assert_eq!(view.image.dimensions(), (200, 400));
        let crop = View::new(&frame(), Some(Rect::new(0.5, 0.25, 0.25, 0.5)), 800).unwrap();
        // Small crops are never enlarged.
        assert_eq!(crop.image.dimensions(), (100, 400));
        assert_eq!(crop.to_px(Point::new(0.5, 0.25)), Some((0, 0)));
        assert_eq!(crop.to_px(Point::new(0.625, 0.5)), Some((50, 200)));
        assert_eq!(crop.to_px(Point::new(0.1, 0.1)), None);
        assert!(View::new(&frame(), Some(Rect::new(0.9, 0.9, 0.5, 0.5)), 800).is_err());
    }

    #[test]
    fn grid_and_checks_draw_without_panicking_and_change_pixels() {
        let profile: RuleProfile = serde_json::from_str(
            r#"{"name":"x","rules":[{"id":"a","name":"a","when":{"all":[
                {"pixel":{"point":{"x":0.5,"y":0.75},"rgb":[200,30,40]}},
                {"region":{"rect":{"x":0.1,"y":0.1,"width":0.95,"height":0.2},"rgb":[1,2,3]}}]},
                "do":{"click":{"target":{"fixed":{"x":0.5,"y":0.5}}}}}]}"#,
        )
        .unwrap();
        let mut view = View::new(&frame(), None, 800).unwrap();
        let before = view.image.clone();
        view.draw_grid();
        view.draw_checks(&profile);
        assert_ne!(before, view.image);
        assert!(view.png().unwrap().starts_with(b"\x89PNG"));
        let mut zoomed = View::new(&frame(), Some(Rect::new(0.4, 0.4, 0.05, 0.05)), 800).unwrap();
        zoomed.draw_grid();
    }

    #[test]
    fn samples_exact_colours_and_their_spread() {
        let s = sample(&frame(), Point::new(0.5, 0.4999), 0).unwrap();
        assert_eq!((s.rgb, s.hex.as_str()), ([10, 10, 10], "#0A0A0A"));
        assert!(s.min.is_none());
        let s = sample(&frame(), Point::new(0.5, 0.5), 2).unwrap();
        assert_eq!(s.rgb, [200, 30, 40]);
        assert_eq!((s.min, s.max), (Some([10, 10, 10]), Some([200, 30, 40])));
        assert!(sample(&frame(), Point::new(1.2, 0.5), 0).is_err());
    }
}
