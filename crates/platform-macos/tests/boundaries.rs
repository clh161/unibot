use std::time::Duration;
use unibot_core::{Rect, WindowGeometry};
use unibot_platform_macos::{
    WindowInfo, WindowOrderEntry, foremost_normal_window, validate_background_click,
    validate_background_window_order, validate_click, validate_hit_window, vision_bounds,
};

fn window() -> WindowInfo {
    WindowInfo {
        id: 42,
        pid: 100,
        layer: 0,
        app: "iPhone Mirroring".into(),
        title: "iPhone Mirroring".into(),
        geometry: WindowGeometry {
            x: 100,
            y: 50,
            width: 370,
            height: 816,
        },
        focused: true,
    }
}

#[test]
fn frontmost_selection_ignores_dock_and_software_cursor_but_blocks_app_dialogs() {
    let target = window();
    let mut dock = window();
    dock.id = 34;
    dock.layer = 20;
    let mut cursor = window();
    cursor.id = 99;
    cursor.layer = 101;
    assert_eq!(
        foremost_normal_window(&[cursor.clone(), dock.clone(), target.clone()]),
        Some(42)
    );
    let mut dialog = window();
    dialog.id = 43;
    assert_eq!(
        foremost_normal_window(&[cursor, dock, dialog, target]),
        Some(43)
    );
}

#[test]
fn hit_testing_rejects_other_apps_and_same_app_floating_panels() {
    let target = window();
    assert!(validate_hit_window(&target, 100, target.geometry).is_ok());
    assert!(validate_hit_window(&target, 101, target.geometry).is_err());
    let dialog = WindowGeometry {
        x: 150,
        y: 100,
        width: 200,
        height: 150,
    };
    assert!(validate_hit_window(&target, 100, dialog).is_err());
}

#[test]
fn flips_vision_bottom_left_coordinates_to_screen_top_left() {
    let bounds = vision_bounds(0.8, 0.75, 0.1, 0.02).unwrap();
    assert!((bounds.y - 0.23).abs() < 0.00001);
    assert_eq!(bounds.x, 0.8);
    assert!(vision_bounds(f64::NAN, 0.5, 0.1, 0.1).is_err());
    assert_eq!(
        vision_bounds(0.0, 0.0, 1.0, 1.0).unwrap(),
        Rect::new(0.0, 0.0, 1.0, 1.0)
    );
}

#[test]
fn refuses_stale_moved_resized_or_unfocused_window_clicks() {
    let old = window();
    assert!(validate_click(&old, &old, Duration::from_millis(500)).is_ok());
    let mut current = window();
    current.geometry.x += 20;
    assert!(validate_click(&old, &current, Duration::ZERO).is_err());
    current = window();
    current.geometry.width += 1;
    assert!(validate_click(&old, &current, Duration::ZERO).is_err());
    current = window();
    current.focused = false;
    assert!(validate_click(&old, &current, Duration::ZERO).is_err());
    current = window();
    current.pid = 101;
    assert!(validate_click(&old, &current, Duration::ZERO).is_err());
    assert!(validate_click(&old, &old, Duration::from_secs(4)).is_err());
}

#[test]
fn background_clicks_accept_covered_windows_but_still_validate_the_snapshot() {
    let mut old = window();
    old.focused = false;
    assert!(validate_background_click(&old, &old, Duration::from_millis(50)).is_ok());
    assert!(validate_click(&old, &old, Duration::ZERO).is_err());
    let mut current = old.clone();
    current.focused = true;
    assert!(validate_background_click(&old, &current, Duration::ZERO).is_ok());
    current.geometry.y += 1;
    assert!(validate_background_click(&old, &current, Duration::ZERO).is_err());
    current = old.clone();
    current.pid += 1;
    assert!(validate_background_click(&old, &current, Duration::ZERO).is_err());
    current = old.clone();
    current.id += 1;
    assert!(validate_background_click(&old, &current, Duration::ZERO).is_err());
    assert!(validate_background_click(&old, &old, Duration::from_secs(3)).is_err());
    current = old.clone();
    current.app = "Other App".into();
    assert!(validate_background_click(&old, &current, Duration::ZERO).is_err());
    // Any app can be clicked in the background, not only iPhone Mirroring.
    assert!(validate_background_click(&current, &current, Duration::ZERO).is_ok());
    current = old.clone();
    current.layer = 20;
    assert!(validate_background_click(&old, &current, Duration::ZERO).is_err());
    current = old.clone();
    current.pid = 0;
    assert!(validate_background_click(&current, &current, Duration::ZERO).is_err());
}

#[test]
fn background_window_order_ignores_other_apps_but_blocks_same_app_panels_at_any_layer() {
    let target = window();
    let entry = |id, pid, layer| WindowOrderEntry { id, pid, layer };
    assert!(
        validate_background_window_order(&target, &[entry(81, 999, 0), entry(42, 100, 0)]).is_ok()
    );
    for layer in [0, 3, 8, 25] {
        assert!(
            validate_background_window_order(&target, &[entry(43, 100, layer), entry(42, 100, 0)])
                .is_err()
        );
    }
    assert!(validate_background_window_order(&target, &[]).is_err());
    assert!(validate_background_window_order(&target, &[entry(42, 101, 0)]).is_err());
}
