//! Process/window-targeted events. This module never posts global input.
use crate::WindowInfo;
use anyhow::{Context, Result, ensure};
use objc2::{rc::Retained, rc::autoreleasepool};
use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType};
use objc2_core_foundation::CGPoint;
use objc2_core_graphics::{CGEvent, CGEventField, CGEventFlags};
use objc2_foundation::{NSPoint, NSProcessInfo};
use std::sync::atomic::{AtomicI32, Ordering};
use std::{thread, time::Duration};
use unibot_core::Point;

type SetWindowLocation = unsafe extern "C" fn(*const CGEvent, CGPoint);
pub(crate) type ClickEvents = (Retained<CGEvent>, Retained<CGEvent>);
static EVENT_NUMBER: AtomicI32 = AtomicI32::new(1);

#[cfg(test)]
fn dispatch_click(
    stop: &std::sync::atomic::AtomicBool,
    down: impl Fn(),
    up: impl FnOnce(),
) -> Result<()> {
    dispatch_click_with_permit(
        |post| {
            if stop.load(Ordering::Relaxed) {
                return false;
            }
            post();
            true
        },
        down,
        up,
    )
}

pub(crate) fn dispatch_click_with_permit(
    permit: impl FnOnce(&dyn Fn()) -> bool,
    down: impl Fn(),
    up: impl FnOnce(),
) -> Result<()> {
    ensure!(permit(&down), "Background click cancelled before dispatch");
    thread::sleep(Duration::from_millis(50));
    up();
    Ok(())
}

fn window_location_setter() -> Result<SetWindowLocation> {
    // SAFETY: Lookup is read-only, the symbol is in CoreGraphics, and this
    // signature was verified on this Mac. Private API availability is checked;
    // absence stops dispatch instead of falling back to global mouse input.
    let symbol = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"CGEventSetWindowLocation".as_ptr()) };
    ensure!(
        !symbol.is_null(),
        "This macOS version has no background window-location API; background clicks are unavailable"
    );
    Ok(unsafe { std::mem::transmute::<*mut libc::c_void, SetWindowLocation>(symbol) })
}

pub(crate) fn click_events(window: &WindowInfo, target: Point) -> Result<ClickEvents> {
    let (x, y) = window.geometry.map(target)?;
    let position = CGPoint::new(f64::from(x), f64::from(y));
    let local = CGPoint::new(
        position.x - f64::from(window.geometry.x),
        position.y - f64::from(window.geometry.y),
    );
    let set_window_location = window_location_setter()?;
    let number = EVENT_NUMBER.fetch_add(1, Ordering::Relaxed) & i32::MAX;
    autoreleasepool(|_| {
        let event = |kind, pressure| -> Result<Retained<CGEvent>> {
            let native = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                kind, NSPoint::new(position.x, position.y), NSEventModifierFlags::empty(),
                NSProcessInfo::processInfo().systemUptime(), window.id as isize, None,
                number as isize, 1, pressure,
            ).context("Could not construct a background mouse event")?;
            let event = native
                .CGEvent()
                .context("Could not obtain background Quartz event")?;
            CGEvent::set_location(Some(&event), position);
            // SAFETY: Both event and coordinates are valid; this sets only the
            // event's window-local metadata and never moves the hardware cursor.
            unsafe { set_window_location(&*event, local) };
            for (field, value) in [
                (CGEventField::MouseEventButtonNumber, 0),
                // Required by the verified Mirroring window-targeted path.
                (CGEventField::MouseEventSubtype, 3),
                (
                    CGEventField::MouseEventWindowUnderMousePointer,
                    i64::from(window.id),
                ),
                (
                    CGEventField::MouseEventWindowUnderMousePointerThatCanHandleThisEvent,
                    i64::from(window.id),
                ),
                (
                    CGEventField::EventTargetUnixProcessID,
                    i64::from(window.pid),
                ),
            ] {
                CGEvent::set_integer_value_field(Some(&event), field, value);
            }
            // Command is the nonactivating background-dispatch modifier on this
            // path; it is not the unrelated NonCoalesced flag. It does not press
            // a physical modifier key or send a shortcut to the foreground app.
            CGEvent::set_flags(
                Some(&event),
                if window.focused {
                    CGEventFlags::empty()
                } else {
                    CGEventFlags::MaskCommand
                },
            );
            Ok(event)
        };
        // Construct both before posting either so a construction failure cannot
        // leave the target with a mouse-down and no matching release.
        Ok((
            event(NSEventType::LeftMouseDown, 1.0)?,
            event(NSEventType::LeftMouseUp, 0.0)?,
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_core_graphics::CGEventType;
    use std::cell::RefCell;
    use std::sync::atomic::AtomicBool;
    use unibot_core::WindowGeometry;

    #[test]
    fn cancellation_before_dispatch_sends_neither_mouse_event() {
        let stop = AtomicBool::new(true);
        let sent = RefCell::new(Vec::new());
        assert!(
            dispatch_click(
                &stop,
                || sent.borrow_mut().push("down"),
                || sent.borrow_mut().push("up")
            )
            .is_err()
        );
        assert!(sent.borrow().is_empty());
    }

    #[test]
    fn cancellation_during_press_always_releases_without_another_down() {
        let stop = AtomicBool::new(false);
        let sent = RefCell::new(Vec::new());
        dispatch_click(
            &stop,
            || {
                sent.borrow_mut().push("down");
                stop.store(true, Ordering::Relaxed);
            },
            || sent.borrow_mut().push("up"),
        )
        .unwrap();
        assert_eq!(*sent.borrow(), vec!["down", "up"]);
        assert!(
            dispatch_click(
                &stop,
                || sent.borrow_mut().push("down"),
                || sent.borrow_mut().push("up")
            )
            .is_err()
        );
        assert_eq!(*sent.borrow(), vec!["down", "up"]);
    }

    #[test]
    fn native_events_carry_window_identity_coordinates_and_background_modifier() {
        let mut window = WindowInfo {
            id: 42,
            pid: 100,
            layer: 0,
            app: "iPhone Mirroring".into(),
            title: "iPhone Mirroring".into(),
            geometry: WindowGeometry {
                x: -400,
                y: 50,
                width: 370,
                height: 816,
            },
            focused: false,
        };
        let target = Point { x: 0.5, y: 0.25 };
        let (down, up) = click_events(&window, target).unwrap();
        for event in [&down, &up] {
            assert_eq!(CGEvent::location(Some(event)), CGPoint::new(-215.0, 254.0));
            assert_eq!(
                CGEvent::integer_value_field(
                    Some(event),
                    CGEventField::MouseEventWindowUnderMousePointer
                ),
                42
            );
            assert_eq!(
                CGEvent::integer_value_field(
                    Some(event),
                    CGEventField::MouseEventWindowUnderMousePointerThatCanHandleThisEvent
                ),
                42
            );
            assert_eq!(NSEvent::eventWithCGEvent(event).unwrap().windowNumber(), 42);
            assert_eq!(CGEvent::flags(Some(event)), CGEventFlags::MaskCommand);
        }
        assert_eq!(CGEvent::r#type(Some(&down)), CGEventType::LeftMouseDown);
        assert_eq!(CGEvent::r#type(Some(&up)), CGEventType::LeftMouseUp);
        assert_eq!(
            CGEvent::integer_value_field(Some(&down), CGEventField::MouseEventNumber),
            CGEvent::integer_value_field(Some(&up), CGEventField::MouseEventNumber)
        );
        window.focused = true;
        let (down, _) = click_events(&window, target).unwrap();
        assert_eq!(CGEvent::flags(Some(&down)), CGEventFlags::empty());
        assert!(
            click_events(
                &window,
                Point {
                    x: f64::NAN,
                    y: 0.5
                }
            )
            .is_err()
        );
    }
}
