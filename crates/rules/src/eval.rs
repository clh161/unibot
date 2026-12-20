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
    last_template: Option<(&'a Check, Outcome)>,
    frame: &'a RgbaImage,
    screens: HashMap<&'a str, &'a Check>,
    cache: HashMap<&'a str, bool>,
}

impl<'a> FrameEvaluator<'a> {
    pub fn new(frame: &'a RgbaImage, profile: &'a RuleProfile) -> Self {
        Self {
            last_template: None,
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
            Check::Region { .. } | Check::Template { .. } => self.check(check).found,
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
            Check::Template {
                width,
                height,
                rgb,
                tolerance,
                ..
            } => {
                // A named click target often looks up the crop again on this frame.
                if let Some((previous, outcome)) = self.last_template
                    && std::ptr::eq(previous, check)
                {
                    outcome
                } else {
                    let outcome = template(self.frame, *width, *height, rgb, *tolerance);
                    self.last_template = Some((check, outcome));
                    outcome
                }
            }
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
    let (rw, rh) = ((right - left) as usize, (bottom - top) as usize);
    let mut mask = vec![false; rw * rh];
    let mut count = 0u64;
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
                mask[(y - top) as usize * rw + (x - left) as usize] = true;
            }
        }
    }
    if count == 0 || count < min_pixels.max(1) as u64 {
        return Outcome::FAIL;
    }
    let (ax, ay) = aim(&mask, rw, rh).expect("count > 0");
    Outcome {
        passed: true,
        found: Some(Point::new(
            (f64::from(left) + ax as f64 + 0.5) / f64::from(frame.width()),
            (f64::from(top) + ay as f64 + 0.5) / f64::from(frame.height()),
        )),
    }
}

/// Where to click among the matching pixels of a `w`×`h` area (row-major
/// `mask`): in the biggest touching patch of matches, the matching pixel
/// nearest that patch's centre. Unlike the centre of every match, this always
/// lands on the colour, even when matches sit in separate rows or buttons.
/// Ties go to the patch, then the pixel, found first reading top to bottom.
/// Mirrored by `aim` in app/ui/src/rules/model.ts.
pub(crate) fn aim(mask: &[bool], w: usize, h: usize) -> Option<(usize, usize)> {
    let mut label = vec![0u32; mask.len()];
    let mut best: Option<Vec<usize>> = None;
    let mut next = 0u32;
    let mut stack = Vec::new();
    for start in 0..mask.len() {
        if !mask[start] || label[start] != 0 {
            continue;
        }
        next += 1;
        label[start] = next;
        stack.push(start);
        let mut patch = Vec::new();
        while let Some(i) = stack.pop() {
            patch.push(i);
            let (x, y) = (i % w, i / w);
            for (dx, dy) in [
                (-1, 0),
                (1, 0),
                (0, -1),
                (0, 1),
                (-1, -1),
                (1, -1),
                (-1, 1),
                (1, 1),
            ] {
                let (nx, ny) = (x as isize + dx, y as isize + dy);
                if nx < 0 || ny < 0 || nx >= w as isize || ny >= h as isize {
                    continue;
                }
                let j = ny as usize * w + nx as usize;
                if mask[j] && label[j] == 0 {
                    label[j] = next;
                    stack.push(j);
                }
            }
        }
        if best.as_ref().is_none_or(|b| patch.len() > b.len()) {
            best = Some(patch);
        }
    }
    let mut patch = best?;
    patch.sort_unstable();
    let n = patch.len() as f64;
    let cx = patch.iter().map(|&i| (i % w) as f64).sum::<f64>() / n;
    let cy = patch.iter().map(|&i| (i / w) as f64).sum::<f64>() / n;
    let mut pick = patch[0];
    let mut pick_d = f64::INFINITY;
    for &i in &patch {
        let (dx, dy) = ((i % w) as f64 - cx, (i / w) as f64 - cy);
        let d = dx * dx + dy * dy;
        if d < pick_d {
            pick_d = d;
            pick = i;
        }
    }
    Some((pick % w, pick / w))
}

// Reject candidates using two contrasting pixels before checking the whole crop.
// Scan in reading order so repeated icons have a deterministic winner.
pub(crate) fn template(frame: &RgbaImage, w: u32, h: u32, rgb: &[u8], tol: u8) -> Outcome {
    if w == 0
        || h == 0
        || w > crate::model::MAX_TEMPLATE_SIDE
        || h > crate::model::MAX_TEMPLATE_SIDE
        || w > frame.width()
        || h > frame.height()
        || rgb.len() != (w * h * 3) as usize
    {
        return Outcome::FAIL;
    }
    let anchor = (0..w * h)
        .max_by_key(|&i| {
            (0..3)
                .map(|c| rgb[i as usize * 3 + c].abs_diff(rgb[c]))
                .max()
        })
        .unwrap();
    for y in 0..=frame.height() - h {
        for x in 0..=frame.width() - w {
            let matches = |i: u32| {
                let p = frame.get_pixel(x + i % w, y + i / w).0;
                p[3] > 0 && (0..3).all(|c| p[c].abs_diff(rgb[i as usize * 3 + c]) <= tol)
            };
            if matches(anchor) && (0..w * h).all(matches) {
                return Outcome {
                    passed: true,
                    found: Some(Point::new(
                        (x as f64 + w as f64 / 2.) / frame.width() as f64,
                        (y as f64 + h as f64 / 2.) / frame.height() as f64,
                    )),
                };
            }
        }
    }
    Outcome::FAIL
}
