use image::{Rgba, RgbaImage};
use std::time::Duration;
use unibot_core::{Action, GameModule, Observation, Point};
use unibot_rules::{RuleEngine, RuleProfile};

const W: u32 = 100;
const H: u32 = 200;
const GREEN: [u8; 3] = [30, 240, 90];
const GOLD: [u8; 3] = [255, 200, 23];

fn frame() -> RgbaImage {
    RgbaImage::from_pixel(W, H, Rgba([20, 20, 30, 255]))
}

fn paint(img: &mut RgbaImage, x0: u32, y0: u32, w: u32, h: u32, rgb: [u8; 3]) {
    for y in y0..y0 + h {
        for x in x0..x0 + w {
            img.put_pixel(x, y, Rgba([rgb[0], rgb[1], rgb[2], 255]));
        }
    }
}

fn decide(engine: &mut RuleEngine, img: &RgbaImage, ms: u64) -> Option<Action> {
    engine
        .decide(&Observation {
            frame: img,
            text: &[],
            elapsed: Duration::from_millis(ms),
        })
        .action
}

fn engine(json: &str) -> RuleEngine {
    RuleEngine::new(RuleProfile::from_json(json).unwrap()).unwrap()
}

/// `if (gold at A) click B when it is green` as a rule.
const POPUP: &str = r#"{
  "name": "test",
  "screens": [
    { "id": "popup", "name": "Reward popup",
      "check": { "pixel": { "point": { "x": 0.105, "y": 0.105 }, "rgb": [255, 200, 23] } } }
  ],
  "rules": [
    { "id": "collect", "name": "Collect reward", "screen": "popup",
      "when": { "pixel": { "point": { "x": 0.505, "y": 0.805 }, "rgb": [30, 240, 90], "tolerance": 10 } },
      "do": { "click": { "target": { "fixed": { "x": 0.505, "y": 0.805 } } } },
      "then": { "wait": { "ms": 1000 } } }
  ]
}"#;

#[test]
fn clicks_only_when_screen_and_button_match() {
    let mut engine = engine(POPUP);
    let mut img = frame();
    paint(&mut img, 45, 155, 10, 10, GREEN);
    assert_eq!(
        decide(&mut engine, &img, 0),
        None,
        "button alone is not enough"
    );

    paint(&mut img, 5, 15, 10, 10, GOLD);
    let action = decide(&mut engine, &img, 0).expect("popup + button");
    assert_eq!(action.id, "collect");
    assert_eq!(action.target, Point::new(0.505, 0.805));
}

#[test]
fn tolerance_is_per_channel() {
    let mut engine = engine(POPUP);
    let mut img = frame();
    paint(&mut img, 5, 15, 10, 10, GOLD);
    paint(&mut img, 45, 155, 10, 10, [40, 230, 100]); // diff 10 on each channel
    assert!(decide(&mut engine, &img, 0).is_some());
    paint(&mut img, 45, 155, 10, 10, [41, 240, 90]); // red off by 11
    assert!(decide(&mut engine, &img, 0).is_none());
}

#[test]
fn wait_after_click_pauses_every_rule() {
    let mut engine = engine(POPUP);
    let mut img = frame();
    paint(&mut img, 5, 15, 10, 10, GOLD);
    paint(&mut img, 45, 155, 10, 10, GREEN);
    let action = decide(&mut engine, &img, 0).unwrap();
    engine.action_completed(&action, Duration::from_millis(100));
    assert!(decide(&mut engine, &img, 600).is_none());
    assert!(decide(&mut engine, &img, 1100).is_some());
}

#[test]
fn region_search_clicks_where_colour_was_found() {
    let mut engine = engine(
        r#"{ "name": "market", "rules": [
          { "id": "sale", "name": "Collect sale",
            "when": { "region": { "rect": { "x": 0.0, "y": 0.5, "width": 1.0, "height": 0.5 },
                                   "rgb": [30, 240, 90], "minPixels": 20 } },
            "do": { "click": { "target": { "found": { "offset": { "x": 0.05, "y": 0.01 } } } } } }
        ] }"#,
    );
    let mut img = frame();
    paint(&mut img, 60, 140, 4, 4, GREEN); // 16 pixels: below minPixels
    assert!(decide(&mut engine, &img, 0).is_none());
    paint(&mut img, 60, 140, 11, 11, GREEN);
    let action = decide(&mut engine, &img, 0).unwrap();
    assert!(
        (action.target.x - (0.655 + 0.05)).abs() < 1e-9,
        "{:?}",
        action.target
    );
    assert!(
        (action.target.y - (145.5 / 200.0 + 0.01)).abs() < 1e-9,
        "{:?}",
        action.target
    );
}

#[test]
fn first_rule_wins_and_disabled_or_cooling_rules_are_skipped() {
    let json = |first_enabled: bool| {
        format!(
            r#"{{ "name": "order", "rules": [
              {{ "id": "a", "name": "A", "enabled": {first_enabled}, "cooldownMs": 5000,
                 "when": {{ "pixel": {{ "point": {{ "x": 0.505, "y": 0.805 }}, "rgb": [30, 240, 90] }} }},
                 "do": {{ "click": {{ "target": {{ "fixed": {{ "x": 0.1, "y": 0.1 }} }} }} }} }},
              {{ "id": "b", "name": "B",
                 "when": {{ "pixel": {{ "point": {{ "x": 0.505, "y": 0.805 }}, "rgb": [30, 240, 90] }} }},
                 "do": {{ "click": {{ "target": {{ "fixed": {{ "x": 0.2, "y": 0.2 }} }} }} }} }}
            ] }}"#
        )
    };
    let mut img = frame();
    paint(&mut img, 45, 155, 10, 10, GREEN);

    let mut on = engine(&json(true));
    let a = decide(&mut on, &img, 0).unwrap();
    assert_eq!(a.id, "a");
    on.action_completed(&a, Duration::ZERO);
    assert_eq!(
        decide(&mut on, &img, 1000).unwrap().id,
        "b",
        "a is cooling down"
    );
    assert_eq!(
        decide(&mut on, &img, 5000).unwrap().id,
        "a",
        "cooldown over"
    );

    let mut off = engine(&json(false));
    assert_eq!(decide(&mut off, &img, 0).unwrap().id, "b");
}

#[test]
fn wait_until_ends_when_next_screen_appears_or_times_out() {
    let mut engine = engine(
        r#"{ "name": "flow",
          "screens": [ { "id": "open", "name": "Menu open",
            "check": { "all": [
              { "pixel": { "point": { "x": 0.105, "y": 0.105 }, "rgb": [255, 200, 23] } },
              { "not": { "pixel": { "point": { "x": 0.905, "y": 0.105 }, "rgb": [255, 200, 23] } } }
            ] } } ],
          "rules": [ { "id": "open-menu", "name": "Open menu",
            "when": { "pixel": { "point": { "x": 0.505, "y": 0.805 }, "rgb": [30, 240, 90] } },
            "do": { "click": { "target": { "fixed": { "x": 0.505, "y": 0.805 } } } },
            "then": { "waitUntil": { "check": { "screen": { "id": "open" } }, "timeoutMs": 3000 } } } ] }"#,
    );
    let mut img = frame();
    paint(&mut img, 45, 155, 10, 10, GREEN);
    let action = decide(&mut engine, &img, 0).unwrap();
    engine.action_completed(&action, Duration::ZERO);
    assert!(
        decide(&mut engine, &img, 1000).is_none(),
        "menu not open yet"
    );
    assert!(decide(&mut engine, &img, 3000).is_some(), "timed out");

    let action = decide(&mut engine, &img, 3000).unwrap();
    engine.action_completed(&action, Duration::from_millis(3000));
    paint(&mut img, 5, 15, 10, 10, GOLD);
    assert!(decide(&mut engine, &img, 3100).is_some(), "menu opened");
}

#[test]
fn rejects_unsafe_files() {
    let bad = [
        r#"{ "name": "x", "rules": [ { "id": "a", "name": "A", "screen": "nope",
            "when": { "all": [ { "pixel": { "point": { "x": 0.5, "y": 0.5 }, "rgb": [0,0,0] } } ] },
            "do": { "click": { "target": { "fixed": { "x": 0.5, "y": 0.5 } } } } } ] }"#,
        r#"{ "name": "x", "screens": [
            { "id": "a", "name": "A", "check": { "screen": { "id": "b" } } },
            { "id": "b", "name": "B", "check": { "screen": { "id": "a" } } } ] }"#,
        r#"{ "name": "x", "rules": [ { "id": "a", "name": "A",
            "when": { "pixel": { "point": { "x": 0.5, "y": 0.5 }, "rgb": [0,0,0] } },
            "do": { "click": { "target": { "found": {} } } } } ] }"#,
        r#"{ "name": "x", "rules": [ { "id": "a", "name": "A",
            "when": { "pixel": { "point": { "x": 1.5, "y": 0.5 }, "rgb": [0,0,0] } },
            "do": { "click": { "target": { "fixed": { "x": 0.5, "y": 0.5 } } } } } ] }"#,
    ];
    for json in bad {
        assert!(RuleProfile::from_json(json).is_err(), "{json}");
    }
}

#[test]
fn sample_profile_loads_and_round_trips() {
    let json = include_str!("../../../profiles/sample-idle-game.json");
    let profile = RuleProfile::from_json(json).unwrap();
    assert!(profile.rules.len() >= 5);
    let again = RuleProfile::from_json(&profile.to_json().unwrap()).unwrap();
    assert_eq!(profile, again);
}

/// A region (check 1) and a pixel (check 2), clicking where `from` points.
fn two_checks(from: &str) -> String {
    format!(
        r#"{{ "name": "pick", "rules": [
          {{ "id": "level", "name": "Level up",
             "when": {{ "all": [
               {{ "region": {{ "rect": {{ "x": 0.0, "y": 0.5, "width": 1.0, "height": 0.5 }},
                              "rgb": [30, 240, 90], "minPixels": 20, "id": "c1" }} }},
               {{ "pixel": {{ "point": {{ "x": 0.105, "y": 0.105 }}, "rgb": [255, 200, 23], "id": "c2" }} }} ] }},
             "do": {{ "click": {{ "target": {{ "found": {{ "offset": {{ "x": 0, "y": 0 }}{from} }} }} }} }} }}
        ] }}"#
    )
}

#[test]
fn click_where_found_uses_the_chosen_check() {
    let mut img = frame();
    paint(&mut img, 60, 140, 11, 11, GREEN);
    paint(&mut img, 5, 15, 10, 10, GOLD);
    let region = Point::new(0.655, 145.5 / 200.0);
    let pixel = Point::new(0.105, 0.105);
    for (from, want) in [
        ("", region),                    // old profiles: the first region
        (r#", "from": "c1""#, region),   // the region, chosen
        (r#", "from": "c2""#, pixel),    // the pixel, chosen
        (r#", "from": "gone""#, region), // a removed check falls back
    ] {
        let action = decide(&mut engine(&two_checks(from)), &img, 0).unwrap();
        assert!(
            (action.target.x - want.x).abs() < 1e-9 && (action.target.y - want.y).abs() < 1e-9,
            "{from}: {:?}",
            action.target
        );
    }
}

#[test]
fn click_where_found_may_point_at_a_pixel_without_any_region() {
    let json = r#"{ "name": "x", "rules": [ { "id": "a", "name": "A",
        "when": { "pixel": { "point": { "x": 0.105, "y": 0.105 }, "rgb": [255, 200, 23], "id": "p" } },
        "do": { "click": { "target": { "found": { "offset": { "x": 0.1, "y": 0 }, "from": "p" } } } } } ] }"#;
    let mut img = frame();
    paint(&mut img, 5, 15, 10, 10, GOLD);
    let action = decide(&mut engine(json), &img, 0).unwrap();
    assert!(
        (action.target.x - 0.205).abs() < 1e-9,
        "{:?}",
        action.target
    );
    // Pointing at a check that does not exist still needs a region.
    assert!(RuleProfile::from_json(&json.replace(r#""from": "p""#, r#""from": "q""#)).is_err());
}

#[test]
fn region_clicks_on_the_colour_not_between_two_patches() {
    // Two green rows with a gap: the centre of all matches falls in the gap.
    let json = r#"{ "name": "rows", "rules": [ { "id": "a", "name": "A",
        "when": { "region": { "rect": { "x": 0.0, "y": 0.0, "width": 1.0, "height": 1.0 },
                              "rgb": [30, 240, 90], "minPixels": 1 } },
        "do": { "click": { "target": { "found": {} } } } } ] }"#;
    let mut img = frame();
    paint(&mut img, 40, 20, 21, 9, GREEN); // row 1: 189 px
    paint(&mut img, 40, 100, 21, 11, GREEN); // row 3: 231 px, the biggest
    let action = decide(&mut engine(json), &img, 0).unwrap();
    assert_eq!(
        (action.target.x, action.target.y),
        (50.5 / 100.0, 105.5 / 200.0),
        "the middle of the biggest row"
    );
    let px = img.get_pixel(
        (action.target.x * 100.0) as u32,
        (action.target.y * 200.0) as u32,
    );
    assert_eq!(px.0[..3], GREEN, "always on the colour");

    // A ring: its centre is not the colour, so the nearest ring pixel wins.
    let mut img = frame();
    paint(&mut img, 40, 90, 21, 21, GREEN);
    paint(&mut img, 43, 93, 15, 15, [20, 20, 30]);
    let action = decide(&mut engine(json), &img, 0).unwrap();
    let px = img.get_pixel(
        (action.target.x * 100.0) as u32,
        (action.target.y * 200.0) as u32,
    );
    assert_eq!(px.0[..3], GREEN, "{:?}", action.target);
}

#[test]
fn template_tracks_a_moving_crop_and_respects_cooldown() {
    let json = r#"{"name":"icons","rules":[{"id":"icon","name":"Icon","cooldownMs":2000,
    "when":{"all":[{"template":{"id":"button","width":2,"height":1,"rgb":[30,240,90,255,200,22],"tolerance":1}}]},
    "do":{"click":{"target":{"found":{"from":"button"}}}}}]}"#;
    assert!(RuleProfile::from_json(&json.replace("200,22", "200")).is_err());
    assert!(RuleProfile::from_json(&json.replace("width\":2", "width\":1025")).is_err());
    let mut engine = engine(json);
    let mut img = frame();
    assert!(decide(&mut engine, &img, 0).is_none());
    paint(&mut img, 98, 199, 1, 1, GREEN);
    paint(&mut img, 99, 199, 1, 1, GOLD);
    let action = decide(&mut engine, &img, 0).unwrap();
    assert_eq!(action.target, Point::new(0.99, 0.9975));
    engine.action_completed(&action, Duration::ZERO);
    assert!(decide(&mut engine, &img, 500).is_none());
    paint(&mut img, 1, 0, 1, 1, GOLD);
    paint(&mut img, 0, 0, 1, 1, GREEN);
    assert_eq!(
        decide(&mut engine, &img, 2000).unwrap().target,
        Point::new(0.01, 0.0025)
    );
    img.put_pixel(0, 0, Rgba([30, 240, 90, 0]));
    assert_eq!(
        decide(&mut engine, &img, 2100).unwrap().target,
        action.target
    );
}

#[test]
fn legacy_checks_are_independent_after_save_and_do_not_change_click_sources() {
    let mut file: serde_json::Value = serde_json::from_str(POPUP).unwrap();
    let check = serde_json::json!({"region":{"id":"same","rgb":GOLD,"rect":{"x":0.0,"y":0.0,"width":0.3,"height":0.3}}});
    file["screens"][0]["check"] = check;
    let mut rule = file["rules"][0].clone();
    rule["when"]["pixel"]["id"] = "same".into();
    rule["when"] = serde_json::json!({"all":[{"screen":{"id":"popup"}},rule["when"]]});
    rule["do"]["click"]["target"] = serde_json::json!({"found":{"from":"same"}});
    let mut second = rule.clone();
    second["id"] = "other".into();
    second["then"] = serde_json::json!({"waitUntil":{"check":{"not":{"screen":{"id":"popup"}}},"timeoutMs":500}});
    file["rules"] = serde_json::json!([rule, second]);
    let profile = RuleProfile::from_json(&file.to_string()).unwrap();
    let saved = profile.to_json().unwrap();
    assert!(!saved.contains("\"screen"));
    assert_eq!(profile, RuleProfile::from_json(&saved).unwrap());
    let mut img = frame();
    paint(&mut img, 5, 15, 10, 10, GOLD);
    paint(&mut img, 45, 155, 10, 10, GREEN);
    assert_eq!(
        decide(&mut engine(&saved), &img, 0).unwrap().target,
        Point::new(0.505, 0.805)
    );
    // A reference cannot supply a fallback position to an unfinished click.
    file["rules"][0]["do"]["click"]["target"] = serde_json::json!({"found":{}});
    let partial: RuleProfile = serde_json::from_value(file).unwrap();
    let (ready, skipped) = partial.runnable().unwrap();
    assert_eq!(skipped.len(), 1);
    assert_eq!(ready.rules[0].id, "other");
}

#[test]
fn unfinished_legacy_checks_cannot_become_clicks() {
    for path in ["/screens/0/check", "/rules/0/when"] {
        let mut file: serde_json::Value = serde_json::from_str(POPUP).unwrap();
        *file.pointer_mut(path).unwrap() = serde_json::json!({"all":[]});
        let profile: RuleProfile = serde_json::from_value(file).unwrap();
        assert!(profile.runnable().unwrap().0.rules.is_empty());
    }
}
