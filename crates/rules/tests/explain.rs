//! test_frame and explain agree with the engine and say why a rule missed.
use image::{Rgba, RgbaImage};
use std::time::Duration;
use unibot_core::{GameModule, Observation, Point};
use unibot_rules::{Explain, RuleEngine, RuleProfile, find_colour, test_frame};

const PROFILE: &str = r#"{
  "name": "t",
  "screens": [
    { "id": "popup", "name": "Popup",
      "check": { "pixel": { "point": { "x": 0.105, "y": 0.105 }, "rgb": [255, 200, 23] } } }
  ],
  "rules": [
    { "id": "collect", "name": "Collect", "screen": "popup",
      "when": { "pixel": { "point": { "x": 0.505, "y": 0.805 }, "rgb": [30, 240, 90], "tolerance": 10 } },
      "do": { "click": { "target": { "fixed": { "x": 0.505, "y": 0.805 } } } } },
    { "id": "gem", "name": "Gem",
      "when": { "all": [ { "region": { "rect": { "x": 0.5, "y": 0.1, "width": 0.5, "height": 0.4 },
                                      "rgb": [200, 0, 200], "tolerance": 8, "minPixels": 30 } } ] },
      "do": { "click": { "target": { "found": { "offset": { "x": 0, "y": 0.01 } } } } } },
    { "id": "half", "name": "Half made", "when": { "all": [] },
      "do": { "click": { "target": { "fixed": { "x": 0.5, "y": 0.5 } } } } }
  ]
}"#;

fn paint(img: &mut RgbaImage, x0: u32, y0: u32, w: u32, h: u32, rgb: [u8; 3]) {
    for y in y0..y0 + h {
        for x in x0..x0 + w {
            img.put_pixel(x, y, Rgba([rgb[0], rgb[1], rgb[2], 255]));
        }
    }
}

fn engine_pick(profile: &RuleProfile, frame: &RgbaImage) -> Option<(String, Point)> {
    let mut engine = RuleEngine::new(profile.runnable().unwrap().0).unwrap();
    engine
        .decide(&Observation {
            frame,
            text: &[],
            elapsed: Duration::ZERO,
        })
        .action
        .map(|a| (a.id, a.target))
}

#[test]
fn picks_the_same_rule_and_point_as_the_engine() {
    let profile: RuleProfile = serde_json::from_str(PROFILE).unwrap();
    let mut frame = RgbaImage::from_pixel(100, 200, Rgba([20, 20, 30, 255]));
    let test = |frame: &RgbaImage| {
        let t = test_frame(frame, &profile, None, false).unwrap();
        (t.fires.clone().zip(t.click), t)
    };

    // Nothing yet.
    let (pick, t) = test(&frame);
    assert_eq!(pick, engine_pick(&profile, &frame));
    assert_eq!(pick, None);
    assert!(matches!(t.rules[0].why, Some(Explain::All { .. })));
    let half = &t.rules[2];
    assert!(half.skipped.as_deref().unwrap().contains("no checks yet"));

    // A gem with too few pixels: says how many matched.
    paint(&mut frame, 70, 40, 5, 5, [204, 2, 198]);
    let (pick, t) = test(&frame);
    assert_eq!(pick, engine_pick(&profile, &frame));
    let Some(Explain::All { checks, .. }) = &t.rules[1].why else {
        panic!("{:?}", t.rules[1]);
    };
    assert!(
        matches!(
            checks[0],
            Explain::Region {
                matching: 25,
                min_pixels: 30,
                passed: false,
                ..
            }
        ),
        "{checks:?}"
    );

    // A bigger gem: clicks where found, moved by the offset.
    paint(&mut frame, 70, 40, 10, 10, [204, 2, 198]);
    let (pick, t) = test(&frame);
    assert_eq!(pick, engine_pick(&profile, &frame));
    assert_eq!(t.fires.as_deref(), Some("gem"));
    assert!(t.rules[1].why.is_none(), "passing rules stay short");

    // The popup with its button: the first rule wins.
    paint(&mut frame, 5, 15, 10, 10, [255, 200, 23]);
    paint(&mut frame, 45, 155, 10, 10, [30, 240, 90]);
    let (pick, t) = test(&frame);
    assert_eq!(pick, engine_pick(&profile, &frame));
    assert_eq!(t.fires.as_deref(), Some("collect"));

    // Only some rules listed; verbose keeps passing trees.
    let only = vec!["collect".to_string()];
    let t = test_frame(&frame, &profile, Some(&only), true).unwrap();
    assert_eq!(t.rules.len(), 1);
    assert!(t.rules[0].why.is_some());
}

#[test]
fn a_missed_pixel_reports_the_colour_seen() {
    let profile: RuleProfile = serde_json::from_str(PROFILE).unwrap();
    let mut frame = RgbaImage::from_pixel(100, 200, Rgba([20, 20, 30, 255]));
    paint(&mut frame, 5, 15, 10, 10, [255, 200, 23]);
    paint(&mut frame, 45, 155, 10, 10, [30, 225, 90]);
    let t = test_frame(&frame, &profile, None, false).unwrap();
    let Some(Explain::All { checks, .. }) = &t.rules[0].why else {
        panic!("{:?}", t.rules[0]);
    };
    assert_eq!(checks.len(), 2);
    assert!(checks[1].passed());
    let Explain::Pixel {
        seen,
        off,
        tolerance,
        ..
    } = &checks[0]
    else {
        panic!("{:?}", t.rules[0]);
    };
    assert_eq!((*seen, *off, *tolerance), (Some([30, 225, 90]), 15, 10));
    let json = serde_json::to_string(&t.rules[0]).unwrap();
    assert!(json.contains(r#""check":"pixel""#), "{json}");
}

#[test]
fn colour_search_gives_bounds_centre_or_nearest() {
    let mut frame = RgbaImage::from_pixel(100, 100, Rgba([0, 0, 0, 255]));
    paint(&mut frame, 10, 20, 10, 5, [250, 10, 10]);
    let found = find_colour(&frame, [255, 0, 0], 12, None);
    assert_eq!(found.count, 50);
    let b = found.bounds.unwrap();
    assert!((b.x - 0.1).abs() < 1e-9 && (b.y - 0.2).abs() < 1e-9);
    assert!((b.width - 0.1).abs() < 1e-9 && (b.height - 0.05).abs() < 1e-9);
    let c = found.centre.unwrap();
    assert!((c.x - 0.145).abs() < 1e-9 && (c.y - 0.225).abs() < 1e-9);

    let none = find_colour(&frame, [255, 0, 0], 2, None);
    assert_eq!((none.count, none.nearest), (0, Some([250, 10, 10])));
    let elsewhere = find_colour(
        &frame,
        [255, 0, 0],
        12,
        Some(unibot_core::Rect::new(0.5, 0.5, 0.5, 0.5)),
    );
    assert_eq!(elsewhere.count, 0);
}

#[test]
fn test_frame_clicks_the_chosen_check_like_the_engine() {
    let json = r#"{ "name": "t", "rules": [ { "id": "level", "name": "Level up",
        "when": { "all": [
          { "region": { "rect": { "x": 0.5, "y": 0.1, "width": 0.5, "height": 0.4 },
                        "rgb": [200, 0, 200], "tolerance": 8, "minPixels": 30, "id": "c1" } },
          { "pixel": { "point": { "x": 0.105, "y": 0.105 }, "rgb": [255, 200, 23], "id": "c2" } } ] },
        "do": { "click": { "target": { "found": { "offset": { "x": 0, "y": 0 }, "from": "c2" } } } } } ] }"#;
    let profile: RuleProfile = serde_json::from_str(json).unwrap();
    let mut frame = RgbaImage::from_pixel(100, 200, Rgba([20, 20, 30, 255]));
    paint(&mut frame, 70, 40, 10, 10, [204, 2, 198]);
    paint(&mut frame, 5, 15, 10, 10, [255, 200, 23]);
    let t = test_frame(&frame, &profile, None, false).unwrap();
    let pick = t.fires.clone().zip(t.click);
    assert_eq!(pick, engine_pick(&profile, &frame));
    assert_eq!(pick, Some(("level".to_string(), Point::new(0.105, 0.105))));
}
