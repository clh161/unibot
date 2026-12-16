//! `unibot bench-capture`: how long a window screenshot takes by its size.
//! Read-only: it takes screenshots and never clicks.
use crate::watch::select_app_window;
use anyhow::{Context, Result, ensure};
use std::time::{Duration, Instant};
use unibot_core::{Point, Rect};
use unibot_platform_macos::{Desktop, WindowInfo, screenshot_area};
use unibot_rules::{Check, RuleStore};

/// The smallest box, as window fractions, holding every pixel and region
/// that the profile's screens and enabled rules check.
fn rule_area(store: &RuleStore, key: &str) -> Result<Option<Rect>> {
    let profile = store.profile(key, r#"{"name":"","screens":[],"rules":[]}"#)?;
    let mut bounds: Option<(f64, f64, f64, f64)> = None;
    let mut add = |x0: f64, y0: f64, x1: f64, y1: f64| {
        bounds = Some(match bounds {
            None => (x0, y0, x1, y1),
            Some((a, b, c, d)) => (a.min(x0), b.min(y0), c.max(x1), d.max(y1)),
        });
    };
    fn walk(check: &Check, add: &mut impl FnMut(f64, f64, f64, f64)) {
        match check {
            Check::Pixel { point, .. } => add(point.x, point.y, point.x, point.y),
            Check::Region { rect, .. } => {
                add(rect.x, rect.y, rect.x + rect.width, rect.y + rect.height)
            }
            Check::Screen { .. } => {}
            Check::All(checks) | Check::Any(checks) => {
                checks.iter().for_each(|check| walk(check, add))
            }
            Check::Not(check) => walk(check, add),
        }
    }
    for screen in &profile.screens {
        walk(&screen.check, &mut add);
    }
    for rule in profile.rules.iter().filter(|rule| rule.enabled) {
        walk(&rule.when, &mut add);
    }
    Ok(bounds.map(|(x0, y0, x1, y1)| Rect::new(x0, y0, x1 - x0, y1 - y0)))
}

struct Case {
    name: String,
    /// (x, y, width, height) in window points; `None` is the bot loop's
    /// whole capture, window checks included.
    area: Option<(f64, f64, f64, f64)>,
    times: Vec<Duration>,
    pixels: (u32, u32),
}

fn centred(window: &WindowInfo, size: f64) -> (f64, f64, f64, f64) {
    let g = window.geometry;
    let (w, h) = (f64::from(g.width), f64::from(g.height));
    let side = size.min(w).min(h);
    ((w - side) / 2.0, (h - side) / 2.0, side, side)
}

fn stats(times: &[Duration]) -> (f64, f64, f64) {
    let mut ms: Vec<f64> = times.iter().map(|t| t.as_secs_f64() * 1000.0).collect();
    ms.sort_by(f64::total_cmp);
    let mean = ms.iter().sum::<f64>() / ms.len() as f64;
    let at = |q: f64| ms[((ms.len() as f64 - 1.0) * q).round() as usize];
    (mean, at(0.5), at(0.95))
}

pub fn run(profile: &str, samples: usize) -> Result<()> {
    ensure!(samples > 0, "Use at least one sample");
    let store = RuleStore::default_location()?;
    let app = store
        .custom_profiles()?
        .into_iter()
        .find(|entry| entry.key == profile)
        .with_context(|| format!("No profile `{profile}`"))?
        .window_app;
    let id = select_app_window(None, &app, profile)?;
    let window = Desktop::capture(id)?.window;
    let g = window.geometry;
    let mut cases = vec![
        Case {
            name: "Bot loop capture (full window + window checks)".into(),
            area: None,
            times: vec![],
            pixels: (0, 0),
        },
        Case {
            name: "Full window".into(),
            area: Some((0.0, 0.0, f64::from(g.width), f64::from(g.height))),
            times: vec![],
            pixels: (0, 0),
        },
    ];
    if let Some(rect) = rule_area(&store, profile)? {
        let (w, h) = (f64::from(g.width), f64::from(g.height));
        let corner = Point::new(rect.x, rect.y);
        cases.push(Case {
            name: "Union of the rule areas".into(),
            area: Some((
                (corner.x * w).floor(),
                (corner.y * h).floor(),
                (rect.width * w).ceil().max(1.0),
                (rect.height * h).ceil().max(1.0),
            )),
            times: vec![],
            pixels: (0, 0),
        });
    }
    for (name, size) in [("100 × 100 points", 100.0), ("2 × 2 points", 2.0)] {
        cases.push(Case {
            name: name.into(),
            area: Some(centred(&window, size)),
            times: vec![],
            pixels: (0, 0),
        });
    }
    // Warm up, then take the cases in turn, starting with a different one
    // each round, so a busy moment or the order itself favours none of them.
    let count = cases.len();
    for round in 0..samples + 3 {
        for index in 0..count {
            let case = &mut cases[(round + index) % count];
            let start = Instant::now();
            let image = match case.area {
                None => Desktop::capture(id)?.image,
                Some(area) => screenshot_area(&window, area)?,
            };
            let elapsed = start.elapsed();
            case.pixels = image.dimensions();
            if round >= 3 {
                case.times.push(elapsed);
            }
        }
    }
    println!(
        "{} window {}×{} points, {samples} samples each\n",
        window.app, g.width, g.height
    );
    println!("| Capture | Pixels | Mean ms | Median ms | p95 ms |");
    println!("|---|---|---|---|---|");
    for case in &cases {
        let (mean, median, p95) = stats(&case.times);
        println!(
            "| {} | {}×{} | {mean:.1} | {median:.1} | {p95:.1} |",
            case.name, case.pixels.0, case.pixels.1
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_give_mean_median_and_p95() {
        let times: Vec<_> = (1..=100).map(Duration::from_millis).collect();
        let (mean, median, p95) = stats(&times);
        assert!((mean - 50.5).abs() < 1e-9);
        assert_eq!(median, 51.0);
        assert_eq!(p95, 95.0);
    }
}
