//! Why a check passed or failed on one frame, for testing rules against
//! snapshots (`unibot mcp`'s test_rules, the panel's "why no match").
//! It uses the same pixel tests as [`crate::FrameEvaluator`], so a rule
//! explained as passing here passes in the engine on the same frame.
use crate::model::{Check, RuleProfile};
use image::RgbaImage;
use serde::Serialize;
use unibot_core::{Point, Rect};

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "check")]
pub enum Explain {
    /// `seen` is the frame's colour there; `off` the largest channel difference.
    #[serde(rename_all = "camelCase")]
    Pixel {
        passed: bool,
        point: Point,
        want: [u8; 3],
        seen: Option<[u8; 3]>,
        off: u8,
        tolerance: u8,
    },
    /// How many pixels matched against how many were needed, and the
    /// nearest colour in the area when none did.
    #[serde(rename_all = "camelCase")]
    Region {
        passed: bool,
        want: [u8; 3],
        tolerance: u8,
        matching: u64,
        min_pixels: u32,
        #[serde(skip_serializing_if = "Option::is_none")]
        found: Option<Point>,
        #[serde(skip_serializing_if = "Option::is_none")]
        nearest: Option<[u8; 3]>,
        #[serde(skip_serializing_if = "Option::is_none")]
        nearest_off: Option<u8>,
    },
    Template {
        passed: bool,
        found: Option<Point>,
    },
    Screen {
        passed: bool,
        id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        why: Option<Box<Explain>>,
    },
    All {
        passed: bool,
        checks: Vec<Explain>,
    },
    Any {
        passed: bool,
        checks: Vec<Explain>,
    },
    Not {
        passed: bool,
        inner: Box<Explain>,
    },
}

impl Explain {
    pub fn passed(&self) -> bool {
        match self {
            Self::Pixel { passed, .. }
            | Self::Template { passed, .. }
            | Self::Region { passed, .. }
            | Self::Screen { passed, .. }
            | Self::All { passed, .. }
            | Self::Any { passed, .. }
            | Self::Not { passed, .. } => *passed,
        }
    }

    /// Where a region check found its colour: the first found point of a
    /// passing all/any group, as the engine clicks it.
    pub fn found(&self) -> Option<Point> {
        match self {
            Self::Template { found, .. } | Self::Region { found, .. } => *found,
            Self::All {
                passed: true,
                checks,
            } => checks.iter().find_map(Self::found),
            Self::Any {
                passed: true,
                checks,
            } => checks.iter().find(|c| c.passed()).and_then(Self::found),
            _ => None,
        }
    }
}

fn off(a: [u8; 3], b: [u8; 3]) -> u8 {
    (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap_or(0)
}

/// Explains `check` on `frame`, looking screens up in `profile`.
pub fn explain(frame: &RgbaImage, profile: &RuleProfile, check: &Check) -> Explain {
    explain_at(frame, profile, check, 0)
}

fn explain_at(frame: &RgbaImage, profile: &RuleProfile, check: &Check, depth: usize) -> Explain {
    match check {
        Check::Pixel {
            point,
            rgb,
            tolerance,
            ..
        } => {
            let seen = pixel_at(frame, *point);
            let passed = unibot_core::pixel_matches(frame, *point, *rgb, *tolerance);
            Explain::Pixel {
                passed,
                point: *point,
                want: *rgb,
                off: seen.map_or(255, |seen| off(seen, *rgb)),
                seen,
                tolerance: *tolerance,
            }
        }
        Check::Template {
            width,
            height,
            rgb,
            tolerance,
            ..
        } => {
            let result = crate::eval::template(frame, *width, *height, rgb, *tolerance);
            Explain::Template {
                passed: result.passed,
                found: result.found,
            }
        }
        Check::Region {
            rect,
            rgb,
            tolerance,
            min_pixels,
            ..
        } => {
            let search = find_colour(frame, *rgb, *tolerance, Some(*rect));
            let passed = search.count > 0 && search.count >= u64::from((*min_pixels).max(1));
            Explain::Region {
                passed,
                want: *rgb,
                tolerance: *tolerance,
                matching: search.count,
                min_pixels: *min_pixels,
                found: passed.then_some(search.centre).flatten(),
                nearest: (search.count == 0).then_some(search.nearest).flatten(),
                nearest_off: (search.count == 0)
                    .then(|| search.nearest.map(|n| off(n, *rgb)))
                    .flatten(),
            }
        }
        Check::Screen { id } => {
            let inner = profile
                .screens
                .iter()
                .find(|s| &s.id == id)
                .filter(|_| depth < 16)
                .map(|s| explain_at(frame, profile, &s.check, depth + 1));
            Explain::Screen {
                passed: inner.as_ref().is_some_and(Explain::passed),
                id: id.clone(),
                why: inner.filter(|e| !e.passed()).map(Box::new),
            }
        }
        Check::All(checks) => {
            let checks: Vec<_> = checks
                .iter()
                .map(|c| explain_at(frame, profile, c, depth))
                .collect();
            Explain::All {
                passed: checks.iter().all(Explain::passed),
                checks,
            }
        }
        Check::Any(checks) => {
            let checks: Vec<_> = checks
                .iter()
                .map(|c| explain_at(frame, profile, c, depth))
                .collect();
            Explain::Any {
                passed: checks.iter().any(Explain::passed),
                checks,
            }
        }
        Check::Not(inner) => {
            let inner = explain_at(frame, profile, inner, depth);
            Explain::Not {
                passed: !inner.passed(),
                inner: Box::new(inner),
            }
        }
    }
}

/// The frame's colour at a window fraction, as the engine reads it.
pub fn pixel_at(frame: &RgbaImage, point: Point) -> Option<[u8; 3]> {
    if frame.is_empty() || point.validate().is_err() {
        return None;
    }
    let x = (point.x * frame.width() as f64).floor() as u32;
    let y = (point.y * frame.height() as f64).floor() as u32;
    let p = frame.get_pixel(x, y).0;
    Some([p[0], p[1], p[2]])
}

/// Pixels of one colour in an area of a frame.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColourSearch {
    /// Matching pixels (frame pixels, so about 4 per point on Retina).
    pub count: u64,
    /// The smallest area holding every match, as window fractions.
    pub bounds: Option<Rect>,
    /// Where a region check would click: in the biggest touching patch of
    /// matches, the matching pixel nearest its centre.
    pub centre: Option<Point>,
    /// The colour closest to the one searched for, when nothing matched.
    pub nearest: Option<[u8; 3]>,
}

/// Search `rect` (the whole frame by default) for `rgb`, matching like a
/// region check does.
pub fn find_colour(
    frame: &RgbaImage,
    rgb: [u8; 3],
    tolerance: u8,
    rect: Option<Rect>,
) -> ColourSearch {
    let rect = rect.unwrap_or(Rect::new(0.0, 0.0, 1.0, 1.0));
    let Ok((left, top, right, bottom)) = rect.pixels(frame.width(), frame.height()) else {
        return ColourSearch::default();
    };
    let rw = (right - left) as usize;
    let mut mask = vec![false; rw * (bottom - top) as usize];
    let mut count = 0u64;
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (u32::MAX, u32::MAX, 0, 0);
    let mut nearest: Option<([u8; 3], u8)> = None;
    for y in top..bottom {
        for x in left..right {
            let p = frame.get_pixel(x, y).0;
            if p[3] == 0 {
                continue;
            }
            let seen = [p[0], p[1], p[2]];
            let d = off(seen, rgb);
            if d <= tolerance {
                count += 1;
                mask[(y - top) as usize * rw + (x - left) as usize] = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            } else if nearest.is_none_or(|(_, best)| d < best) {
                nearest = Some((seen, d));
            }
        }
    }
    let (w, h) = (f64::from(frame.width()), f64::from(frame.height()));
    if count == 0 {
        return ColourSearch {
            nearest: nearest.map(|(c, _)| c),
            ..ColourSearch::default()
        };
    }
    ColourSearch {
        count,
        bounds: Some(Rect::new(
            f64::from(min_x) / w,
            f64::from(min_y) / h,
            f64::from(max_x + 1 - min_x) / w,
            f64::from(max_y + 1 - min_y) / h,
        )),
        centre: crate::eval::aim(&mask, rw, (bottom - top) as usize).map(|(x, y)| {
            Point::new(
                (f64::from(left) + x as f64 + 0.5) / w,
                (f64::from(top) + y as f64 + 0.5) / h,
            )
        }),
        nearest: None,
    }
}

/// One rule on one frame.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleTest {
    pub id: String,
    pub enabled: bool,
    /// Whether every check passed (and its screen shows, when it has one).
    pub passed: bool,
    /// Where it would click, as window fractions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub click: Option<Point>,
    /// Why the bot skips this rule (unfinished or invalid), if it does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped: Option<String>,
    /// The rule's screen, when it is not showing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screen_missing: Option<String>,
    /// The check tree, for rules that did not pass (or every rule, with `verbose`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<Explain>,
}

/// Every rule of a profile on one frame, as the engine would see it on a
/// fresh run (no cooldowns or waits pending).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FrameTest {
    /// Ids of the screens showing.
    pub screens: Vec<String>,
    /// The rule the bot would click first, if any.
    pub fires: Option<String>,
    pub click: Option<Point>,
    pub rules: Vec<RuleTest>,
}

/// Test `profile`'s rules on `frame`. `only` limits which rules are listed
/// (all are still considered for `fires`); `verbose` keeps the check tree of
/// passing rules too.
pub fn test_frame(
    frame: &RgbaImage,
    profile: &RuleProfile,
    only: Option<&[String]>,
    verbose: bool,
) -> anyhow::Result<FrameTest> {
    use crate::model::{RuleAction, Target};
    let (runnable, skipped) = profile.runnable()?;
    let screens: Vec<String> = runnable
        .screens
        .iter()
        .filter(|s| explain(frame, &runnable, &s.check).passed())
        .map(|s| s.id.clone())
        .collect();
    let mut fires = None;
    let mut click = None;
    let mut rules = Vec::new();
    for rule in &profile.rules {
        let Some(run) = runnable
            .rules
            .iter()
            .find(|r| r.id == rule.id && *r == rule)
        else {
            let why = skipped
                .iter()
                .find(|s| s.starts_with(&format!("{}:", rule.name)))
                .cloned()
                .unwrap_or_else(|| "cannot run".into());
            rules.push(RuleTest {
                id: rule.id.clone(),
                enabled: rule.enabled,
                passed: false,
                click: None,
                skipped: Some(why),
                screen_missing: None,
                why: None,
            });
            continue;
        };
        let screen_missing = run.screen.clone().filter(|id| !screens.contains(id));
        let why = explain(frame, &runnable, &run.when);
        let target = match &run.action {
            RuleAction::Click {
                target: Target::Fixed(point),
            } => Some(*point),
            RuleAction::Click {
                target: Target::Found { offset, .. },
            } => match run.click_source() {
                Some(source) if why.passed() => {
                    crate::FrameEvaluator::new(frame, &runnable).position(source)
                }
                Some(_) => None,
                None => why.found(),
            }
            .map(|f| Point::new(f.x + offset.x, f.y + offset.y)),
        }
        .filter(|p| p.validate().is_ok());
        let passed = screen_missing.is_none() && why.passed() && target.is_some();
        if passed && run.enabled && fires.is_none() {
            fires = Some(run.id.clone());
            click = target;
        }
        rules.push(RuleTest {
            id: run.id.clone(),
            enabled: run.enabled,
            passed,
            click: passed.then_some(target).flatten(),
            skipped: None,
            screen_missing,
            why: (verbose || !why.passed()).then_some(why),
        });
    }
    if let Some(only) = only {
        rules.retain(|r| only.contains(&r.id));
    }
    Ok(FrameTest {
        screens,
        fires,
        click,
        rules,
    })
}
