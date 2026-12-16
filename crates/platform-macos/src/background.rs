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

type PostEventRecord = unsafe extern "C" fn(*const ProcessSerialNumber, *const u8) -> i32;
type ProcessForPid = unsafe extern "C" fn(i32, *mut ProcessSerialNumber) -> i32;

#[repr(C)]
#[derive(Default)]
struct ProcessSerialNumber {
    high: u32,
    low: u32,
}

fn symbol(library: &std::ffi::CStr, name: &std::ffi::CStr) -> Result<*mut libc::c_void> {
    // SAFETY: Both strings are NUL-terminated; system frameworks stay loaded.
    let handle = unsafe { libc::dlopen(library.as_ptr(), libc::RTLD_NOW) };
    ensure!(!handle.is_null(), "Could not load {library:?}");
    let symbol = unsafe { libc::dlsym(handle, name.as_ptr()) };
    ensure!(
        !symbol.is_null(),
        "This macOS version has no {name:?}; background clicks are unavailable"
    );
    Ok(symbol)
}

/// Many apps (iPhone Mirroring, Safari, web views) drop mouse input unless
/// their window believes it has focus. Tell that one window it is focused,
/// the way WindowServer does when you click it, but without activating the app or raising the window: the
/// app you are using stays in front and keeps the keyboard.
pub(crate) fn focus_without_raise(pid: i32, window_id: u32) -> Result<()> {
    let post = symbol(
        c"/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight",
        c"SLPSPostEventRecordTo",
    )?;
    let process_for_pid = symbol(
        c"/System/Library/Frameworks/ApplicationServices.framework/ApplicationServices",
        c"GetProcessForPID",
    )?;
    // SAFETY: Signatures match the system declarations (GetProcessForPID is
    // public API; SLPSPostEventRecordTo takes a PSN and a 0xf8-byte record).
    let (post, process_for_pid) = unsafe {
        (
            std::mem::transmute::<*mut libc::c_void, PostEventRecord>(post),
            std::mem::transmute::<*mut libc::c_void, ProcessForPid>(process_for_pid),
        )
    };
    let mut psn = ProcessSerialNumber::default();
    let status = unsafe { process_for_pid(pid, &mut psn) };
    ensure!(
        status == 0,
        "Could not find the target app's process ({status})"
    );
    // Window focus record: length 0xf8, kind 0x0d, window id at 0x3c,
    // 0x01 at 0x8a means "gained focus".
    let mut record = [0u8; 0xf8];
    record[0x04] = 0xf8;
    record[0x08] = 0x0d;
    record[0x3c..0x40].copy_from_slice(&window_id.to_ne_bytes());
    record[0x8a] = 0x01;
    let status = unsafe { post(&psn, record.as_ptr()) };
    ensure!(status == 0, "Could not focus the target window ({status})");
    Ok(())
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
                // Required by the window-targeted path (verified with iPhone Mirroring).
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
            // No modifiers: the window is told it has focus first (see
            // `focus_without_raise`), so a plain click lands as a real tap.
            CGEvent::set_flags(Some(&event), CGEventFlags::empty());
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
    fn native_events_carry_window_identity_coordinates_and_no_modifier() {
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
            assert_eq!(CGEvent::flags(Some(event)), CGEventFlags::empty());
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
