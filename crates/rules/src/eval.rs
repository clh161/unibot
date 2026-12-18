//! Evaluates checks against one captured frame.
use crate::model::{Check, RuleProfile};
use image::RgbaImage;
use std::collections::HashMap;
use unibot_core::{Point, pixel_matches};

/// The result of one check: whether it passed and, for region searches,
/// where the colour was found.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Outcome {
    pub passed: bool,
    pub found: Option<Point>,
}

impl Outcome {
    const FAIL: Self = Self {
        passed: false,
        found: None,
    };
    const PASS: Self = Self {
        passed: true,
        found: None,
    };
}

/// Evaluates checks for one frame and caches each screen's result, so many
/// rules scoped to the same screen cost one check.
pub struct FrameEvaluator<'a> {
    frame: &'a RgbaImage,
    screens: HashMap<&'a str, &'a Check>,
    cache: HashMap<&'a str, bool>,
}

impl<'a> FrameEvaluator<'a> {
    pub fn new(frame: &'a RgbaImage, profile: &'a RuleProfile) -> Self {
        Self {
            frame,
            screens: profile
                .screens
                .iter()
                .map(|s| (s.id.as_str(), &s.check))
                .collect(),
            cache: HashMap::new(),
        }
    }

    pub fn screen(&mut self, id: &'a str) -> bool {
        if let Some(&known) = self.cache.get(id) {
            return known;
        }
        // Validation guarantees the id exists and screens do not loop.
        let passed = match self.screens.get(id).copied() {
            Some(check) => self.check(check).passed,
            None => false,
        };
        self.cache.insert(id, passed);
        passed
    }

    /// Where a pixel or region check would be clicked: the pixel's own point
    /// or the centre of the region's matching colour, if the check passes.
    pub fn position(&mut self, check: &'a Check) -> Option<Point> {
        match check {
            Check::Pixel { point, .. } => self.check(check).passed.then_some(*point),
            Check::Region { .. } => self.check(check).found,
            _ => None,
        }
    }

    pub fn check(&mut self, check: &'a Check) -> Outcome {
        match check {
            Check::Pixel {
                point,
                rgb,
                tolerance,
                ..
            } => {
                if pixel_matches(self.frame, *point, *rgb, *tolerance) {
                    Outcome::PASS
                } else {
                    Outcome::FAIL
                }
            }
            Check::Region {
                rect,
                rgb,
                tolerance,
                min_pixels,
                ..
            } => region(self.frame, rect, *rgb, *tolerance, *min_pixels),
            Check::Screen { id } => {
                if self.screen(id) {
                    Outcome::PASS
                } else {
                    Outcome::FAIL
                }
            }
            Check::All(checks) => {
                let mut found = None;
                for check in checks {
                    let outcome = self.check(check);
                    if !outcome.passed {
                        return Outcome::FAIL;
                    }
                    found = found.or(outcome.found);
                }
                Outcome {
                    passed: true,
                    found,
                }
            }
            Check::Any(checks) => checks
                .iter()
                .map(|check| self.check(check))
                .find(|outcome| outcome.passed)
                .unwrap_or(Outcome::FAIL),
            Check::Not(inner) => Outcome {
                passed: !self.check(inner).passed,
                found: None,
            },
        }
    }
}

fn region(
    frame: &RgbaImage,
    rect: &unibot_core::Rect,
    rgb: [u8; 3],
    tolerance: u8,
    min_pixels: u32,
) -> Outcome {
    let Ok((left, top, right, bottom)) = rect.pixels(frame.width(), frame.height()) else {
        return Outcome::FAIL;
    };
    let (mut count, mut sum_x, mut sum_y) = (0u64, 0u64, 0u64);
    for y in top..bottom {
        for x in left..right {
            let p = frame.get_pixel(x, y).0;
            if p[3] > 0
                && p[..3]
                    .iter()
                    .zip(rgb)
                    .all(|(a, e)| a.abs_diff(e) <= tolerance)
            {
                count += 1;
                sum_x += x as u64;
                sum_y += y as u64;
            }
        }
    }
    if count == 0 || count < min_pixels.max(1) as u64 {
        return Outcome::FAIL;
    }
    let centre = Point::new(
        (sum_x as f64 / count as f64 + 0.5) / frame.width() as f64,
        (sum_y as f64 / count as f64 + 0.5) / frame.height() as f64,
    );
    Outcome {
        passed: true,
        found: Some(centre),
    }
}
