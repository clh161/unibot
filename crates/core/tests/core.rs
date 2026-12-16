use image::{Rgba, RgbaImage};
use std::time::Duration;
use unibot_core::pixel_matches;
use unibot_core::{Action, ActionGate, ColorRange, Point, Rect, WindowGeometry, color_coverage};

#[test]
fn pixel_matching_checks_the_chosen_location_tolerance_and_alpha() {
    let mut frame = RgbaImage::from_pixel(4, 4, Rgba([0, 0, 0, 255]));
    frame.put_pixel(2, 1, Rgba([140, 230, 232, 255]));
    let point = Point::new(0.625, 0.375);
    assert!(pixel_matches(&frame, point, [140, 230, 232], 0));
    assert!(pixel_matches(&frame, point, [160, 210, 252], 20));
    assert!(!pixel_matches(&frame, point, [161, 230, 232], 20));
    assert!(!pixel_matches(
        &frame,
        Point::new(0.125, 0.125),
        [140, 230, 232],
        20
    ));
    assert!(!pixel_matches(
        &frame,
        Point::new(f64::NAN, 0.0),
        [0, 0, 0],
        0
    ));
    frame.put_pixel(2, 1, Rgba([140, 230, 232, 0]));
    assert!(!pixel_matches(&frame, point, [140, 230, 232], 0));
}

// These tests catch unsafe screen coordinates, colour leakage outside an ROI,
// and actions emitted from a transient frame or before their cooldown expires.
#[test]
fn maps_retina_capture_coordinates_to_logical_window_points() {
    let geometry = WindowGeometry {
        x: -400,
        y: 50,
        width: 200,
        height: 400,
    };
    assert_eq!(geometry.map(Point::new(0.5, 0.25)).unwrap(), (-300, 150));
}

#[test]
fn rejects_invalid_coordinates_instead_of_clicking_screen_edges() {
    let geometry = WindowGeometry {
        x: 0,
        y: 0,
        width: 200,
        height: 400,
    };
    for point in [
        Point::new(-0.1, 0.5),
        Point::new(1.0, 0.5),
        Point::new(f64::NAN, 0.5),
    ] {
        assert!(geometry.map(point).is_err());
    }
    assert!(
        WindowGeometry {
            width: 0,
            ..geometry
        }
        .map(Point::new(0.5, 0.5))
        .is_err()
    );
    assert!(Rect::new(0.9, 0.0, 0.2, 0.5).validate().is_err());
}

#[test]
fn color_detection_uses_only_the_requested_region() {
    let mut image = RgbaImage::from_pixel(10, 10, Rgba([0, 0, 0, 255]));
    for y in 0..10 {
        for x in 0..5 {
            image.put_pixel(x, y, Rgba([0, 255, 255, 255]));
        }
    }
    let cyan = ColorRange {
        hue_min: 170.0,
        hue_max: 190.0,
        min_saturation: 0.5,
        min_value: 0.5,
    };
    assert_eq!(
        color_coverage(&image, Rect::new(0.0, 0.0, 0.5, 1.0), cyan).unwrap(),
        1.0
    );
    assert_eq!(
        color_coverage(&image, Rect::new(0.5, 0.0, 0.5, 1.0), cyan).unwrap(),
        0.0
    );
    assert!(color_coverage(&image, Rect::new(0.0, 0.0, 0.0, 1.0), cyan).is_err());
}

#[test]
fn hue_range_can_cross_red_and_ignores_dim_pixels() {
    let red = ColorRange {
        hue_min: 350.0,
        hue_max: 10.0,
        min_saturation: 0.5,
        min_value: 0.5,
    };
    assert!(red.matches([255, 0, 0]));
    assert!(!red.matches([30, 0, 0]));
    assert!(!red.matches([255, 255, 255]));
}

fn action(id: &str) -> Action {
    Action {
        id: id.into(),
        target: Point::new(0.5, 0.5),
    }
}

#[test]
fn requires_consecutive_matching_frames_and_resets_after_unknown_screen() {
    let mut gate = ActionGate::new(2, Duration::from_secs(3));
    assert!(!gate.consider(Some(&action("open")), Duration::ZERO));
    assert!(!gate.consider(None, Duration::from_secs(1)));
    assert!(!gate.consider(Some(&action("open")), Duration::from_secs(2)));
    assert!(gate.consider(Some(&action("open")), Duration::from_secs(3)));
}

#[test]
fn enforces_cooldown_after_action_and_rechecks_stability() {
    let mut gate = ActionGate::new(2, Duration::from_secs(3));
    assert!(!gate.consider(Some(&action("open")), Duration::ZERO));
    assert!(gate.consider(Some(&action("open")), Duration::from_secs(1)));
    gate.committed(Duration::from_secs(1));
    assert!(!gate.consider(Some(&action("submit")), Duration::from_secs(2)));
    assert!(!gate.consider(Some(&action("submit")), Duration::from_secs(3)));
    assert!(gate.consider(Some(&action("submit")), Duration::from_secs(4)));
    assert!(!gate.consider(Some(&action("different")), Duration::from_secs(5)));
}
