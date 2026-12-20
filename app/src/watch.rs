use crate::{
    cli::WatchArgs,
    control::{FrameToken, RunControl},
    report::print_json,
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::json;
use std::{
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};
use unibot_core::{ActionGate, Decision, GameModule, Observation};
use unibot_platform::{Desktop, Ripple, accessibility_allowed};

/// The window `id`, or the only iPhone Mirroring window.
pub fn select_window(id: Option<u32>) -> Result<u32> {
    select_app_window(id, MIRRORING, "the game")
}

const MIRRORING: &str = "iPhone Mirroring";

/// The only visible window of `app`, or the window the user chose by id.
fn select_app_window(id: Option<u32>, app: &str, game: &str) -> Result<u32> {
    let windows = Desktop::windows()?;
    if let Some(id) = id {
        ensure!(
            windows.iter().any(|window| window.id == id),
            "window {id} was not found; run `windows`"
        );
        return Ok(id);
    }
    let candidates: Vec<_> = windows
        .iter()
        .filter(|window| window.app.eq_ignore_ascii_case(app))
        .collect();
    match candidates.as_slice() {
        [window] => Ok(window.id),
        [] => bail!("Open {app} and {game}, then try again"),
        _ => bail!("Multiple {app} windows found; leave only one open"),
    }
}

fn ensure_live_allowed(id: u32, app: &str) -> Result<()> {
    ensure!(
        accessibility_allowed(),
        "Live mode needs computer-control permission for the launching app as listed in System Settings (Unibot, your IDE or Terminal). Enable that app in Privacy & Security > Device Control and Data Access (Accessibility on older macOS)"
    );
    let window = Desktop::windows()?
        .into_iter()
        .find(|window| window.id == id)
        .context("selected window disappeared")?;
    ensure!(
        window.app.eq_ignore_ascii_case(app),
        "the selected window does not belong to {app}"
    );
    Ok(())
}

/// Run a colour-rule profile on its app's window, clicking it in the
/// background. Colour rules need no text, so this loop skips OCR and checks every frame quickly.
pub fn rules_session(
    args: &WatchArgs,
    control: &RunControl,
    title: &str,
    app: &str,
    mut game: impl GameModule,
) -> Result<()> {
    let id = select_app_window(args.window, app, title)?;
    if args.live {
        ensure_live_allowed(id, app)?;
    }
    let mut desktop = Desktop::default();
    let mut gate = action_gate();
    // A window the user picked by id stays pinned; otherwise follow the app
    // when it is reopened and its window gets a new id.
    watch_loop(
        args,
        id,
        &mut game,
        &mut desktop,
        &mut gate,
        control,
        |current| {
            if args.window.is_some() {
                return Ok(None);
            }
            let windows = Desktop::windows()?;
            let listed: Vec<_> = windows.iter().map(|w| (w.id, w.app.as_str())).collect();
            let Some(next) = reopened_window(current, &listed, app) else {
                return Ok(None);
            };
            if args.live {
                ensure_live_allowed(next, app)?;
            }
            Ok(Some(next))
        },
    )
}

/// When window `current` is gone and `app` now has exactly one window, that
/// window: the game was quit and reopened, so it has a new id.
fn reopened_window(current: u32, windows: &[(u32, &str)], app: &str) -> Option<u32> {
    if windows.iter().any(|(id, _)| *id == current) {
        return None;
    }
    match windows
        .iter()
        .filter(|(_, owner)| owner.eq_ignore_ascii_case(app))
        .collect::<Vec<_>>()
        .as_slice()
    {
        [(id, _)] => Some(*id),
        _ => None,
    }
}

fn watch_loop(
    args: &WatchArgs,
    mut id: u32,
    game: &mut impl GameModule,
    desktop: &mut Desktop,
    gate: &mut ActionGate,
    control: &RunControl,
    reopened: impl Fn(u32) -> Result<Option<u32>>,
) -> Result<()> {
    let stop = control.stop_flag();
    let start = Instant::now();
    let active_start = control.elapsed();
    let duration = (!args.forever).then(|| Duration::from_secs(args.seconds));
    print_json(
        &json!({"event": "started", "mode": if args.live { "live" } else { "preview" }, "background": args.background, "game": game.name(), "window": id, "seconds": duration.map(|limit| limit.as_secs()), "forever": args.forever}),
    )?;
    let mut failures: u64 = 0;
    let mut previous_frame = None;
    // The panel can switch profile while paused; end this game's session then.
    let profile = control.profile();
    while should_continue(duration, start.elapsed(), stop) && control.profile() == profile {
        let Some(frame) = next_frame(control, gate, &mut previous_frame) else {
            thread::sleep(Duration::from_millis(20));
            continue;
        };
        let tick = Instant::now();
        let result = unibot_platform::autoreleasepool(|| -> Result<()> {
            let capture = Desktop::capture(id)?;
            if !control.permits(frame) {
                gate.reset();
                return Ok(());
            }
            if std::env::var_os("UNIBOT_TIMINGS").is_some() {
                eprintln!("Capture completed: {:?}", tick.elapsed());
            }
            let elapsed = control.elapsed().saturating_sub(active_start);
            if !control.permits(frame) || !should_continue(duration, start.elapsed(), stop) {
                gate.reset();
                return Ok(());
            }
            let evaluation = evaluate(
                game,
                gate,
                &Observation {
                    frame: &capture.image,
                    text: &[],
                    elapsed,
                },
                args.live,
                capture.window.focused,
                args.background,
            );
            let decision = evaluation.decision;
            let ready = evaluation.ready;
            control.activity(frame, &decision.status);
            let report = json!({"event": "observation", "elapsed_seconds": elapsed.as_secs_f64(), "focused": capture.window.focused, "decision": decision, "stable": ready, "input_blocked": evaluation.blocked, "executed": false});
            print_json(&report)?;
            // Preview never clicks; log what it would have clicked instead.
            if !args.live
                && ready
                && let Some(action) = &decision.action
            {
                control.log_preview(&decision.status, window_point(&capture, action.target));
                if let Some(ripple) = Ripple::new(&capture.window, action.target, true) {
                    control.indicate(frame, ripple, Instant::now());
                }
            }
            if args.live
                && ready
                && control.permits(frame)
                && should_continue(duration, start.elapsed(), stop)
                && let Some(action) = &decision.action
            {
                if args.background {
                    desktop.click_background_with_permit(&capture, action.target, |post| {
                        control.dispatch(frame, post)
                    })?;
                } else {
                    desktop.click(&capture, action.target)?;
                }
                control.log_click(&decision.status, window_point(&capture, action.target));
                if let Some(ripple) = Ripple::new(&capture.window, action.target, false) {
                    control.indicate(frame, ripple, Instant::now());
                }
                let now = control.elapsed().saturating_sub(active_start);
                game.action_completed(action, now);
                gate.committed(now);
                print_json(
                    &json!({"event": "action", "id": action.id, "executed": true, "target": action.target}),
                )?;
            }
            Ok(())
        });
        match result {
            Ok(()) => failures = 0,
            Err(error) => {
                if !control.permits(frame) {
                    gate.reset();
                    continue;
                }
                gate.reset();
                game.interrupted();
                // The game was quit and reopened: carry on with its new window.
                if let Ok(Some(next)) = unibot_platform::autoreleasepool(|| reopened(id)) {
                    control.log_info(&format!(
                        "The game was reopened; following its new window ({id} → {next})"
                    ));
                    print_json(&json!({"event": "window_changed", "from": id, "to": next}))?;
                    id = next;
                    continue;
                }
                failures = failures.saturating_add(1);
                control.activity(frame, &format!("Waiting: {error:#}"));
                control.log_error(&format!("{error:#}"));
                print_json(
                    &json!({"event": "paused", "reason": format!("{error:#}"), "consecutive_failures": failures}),
                )?;
                ensure!(
                    args.forever || failures < 10,
                    "Stopped after 10 consecutive errors; resolve the last reported cause and restart"
                );
            }
        }
        while tick.elapsed() < Duration::from_millis(args.interval_ms)
            && should_continue(duration, start.elapsed(), stop)
        {
            let remaining = Duration::from_millis(args.interval_ms).saturating_sub(tick.elapsed());
            thread::sleep(remaining.min(Duration::from_millis(20)));
        }
    }
    print_json(&json!({"event": "stopped", "elapsed_seconds": start.elapsed().as_secs_f64()}))?;
    Ok(())
}

/// A click target as window points, for the panel's log.
fn window_point(capture: &unibot_platform::Capture, target: unibot_core::Point) -> (i32, i32) {
    let g = capture.window.geometry;
    (
        (target.x * f64::from(g.width)).floor() as i32,
        (target.y * f64::from(g.height)).floor() as i32,
    )
}

fn should_continue(limit: Option<Duration>, elapsed: Duration, stop: &AtomicBool) -> bool {
    !stop.load(Ordering::Relaxed) && limit.is_none_or(|limit| elapsed < limit)
}

fn next_frame(
    control: &RunControl,
    gate: &mut ActionGate,
    previous: &mut Option<FrameToken>,
) -> Option<FrameToken> {
    let frame = control.frame();
    if frame != *previous {
        gate.reset();
        *previous = frame;
    }
    frame
}

/// Every click needs two fresh matching screenshots taken after the last
/// click, which already takes about 40 ms. The cooldown is only a floor in
/// case screenshots ever get much faster.
const CLICK_COOLDOWN: Duration = Duration::from_millis(30);

fn action_gate() -> ActionGate {
    ActionGate::new(2, CLICK_COOLDOWN)
}

struct Evaluation {
    decision: Decision,
    ready: bool,
    blocked: Option<&'static str>,
}

fn evaluate(
    game: &mut impl GameModule,
    gate: &mut ActionGate,
    observation: &Observation<'_>,
    live: bool,
    focused: bool,
    background: bool,
) -> Evaluation {
    let blocked = if live && !focused && !background {
        game.interrupted();
        gate.reset();
        Some("Watching in the background; bring the game window to the front to allow clicks")
    } else {
        None
    };
    let decision = game.decide(observation);
    let ready = blocked.is_none() && gate.consider(decision.action.as_ref(), observation.elapsed);
    Evaluation {
        decision,
        ready,
        blocked,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    #[test]
    fn follows_the_app_to_its_new_window_only_when_the_old_one_is_gone() {
        let game = "Some Game";
        // Still open: keep it.
        assert_eq!(
            reopened_window(8114, &[(8114, game), (5, "Chrome")], game),
            None
        );
        // Reopened with a new id.
        assert_eq!(
            reopened_window(8114, &[(10803, "some game"), (5, "Chrome")], game),
            Some(10803)
        );
        // Not open again yet, or two windows to choose from: wait.
        assert_eq!(reopened_window(8114, &[(5, "Chrome")], game), None);
        assert_eq!(reopened_window(8114, &[(1, game), (2, game)], game), None);
    }

    #[test]
    fn quick_pause_resume_discards_two_frame_click_authorization() {
        let control = RunControl::new(true);
        let mut gate = action_gate();
        let mut previous = None;
        let action = unibot_core::Action {
            id: "button:1".into(),
            target: unibot_core::Point::new(0.8, 0.6),
        };
        next_frame(&control, &mut gate, &mut previous).unwrap();
        assert!(!gate.consider(Some(&action), Duration::ZERO));
        assert!(gate.consider(Some(&action), Duration::from_millis(50)));
        control.pause();
        control.resume();
        next_frame(&control, &mut gate, &mut previous).unwrap();
        assert!(!gate.consider(Some(&action), Duration::from_millis(100)));
        assert!(gate.consider(Some(&action), Duration::from_millis(150)));
        control.pause();
        assert!(next_frame(&control, &mut gate, &mut previous).is_none());
    }

    #[test]
    fn clicks_can_repeat_after_30ms_with_two_fresh_matching_frames() {
        let mut gate = action_gate();
        let action = unibot_core::Action {
            id: "button".into(),
            target: unibot_core::Point { x: 0.8, y: 0.6 },
        };
        assert!(!gate.consider(Some(&action), Duration::ZERO));
        assert!(gate.consider(Some(&action), Duration::from_millis(50)));
        gate.committed(Duration::from_millis(50));
        // One fresh frame is never enough, however late.
        assert!(!gate.consider(Some(&action), Duration::from_millis(200)));
        gate.committed(Duration::from_millis(50));
        assert!(!gate.consider(Some(&action), Duration::from_millis(60)));
        assert!(!gate.consider(Some(&action), Duration::from_millis(79)));
        assert!(gate.consider(Some(&action), Duration::from_millis(80)));
    }

    #[test]
    fn continuous_watch_has_no_deadline_but_still_obeys_stop() {
        let stop = AtomicBool::new(false);
        assert!(should_continue(None, Duration::from_secs(u64::MAX), &stop));
        stop.store(true, Ordering::Relaxed);
        assert!(!should_continue(None, Duration::ZERO, &stop));
    }

    #[test]
    fn timed_watch_stops_at_its_deadline() {
        let stop = AtomicBool::new(false);
        let limit = Some(Duration::from_secs(60));
        assert!(should_continue(limit, Duration::from_secs(59), &stop));
        assert!(!should_continue(limit, Duration::from_secs(60), &stop));
        assert!(!should_continue(limit, Duration::from_secs(61), &stop));
    }

    /// Proposes the same click on every frame, like a matching colour rule.
    struct AlwaysClick;

    impl GameModule for AlwaysClick {
        fn name(&self) -> &'static str {
            "Always click"
        }

        fn decide(&mut self, _observation: &Observation<'_>) -> Decision {
            Decision::click("Button found", "button", unibot_core::Point::new(0.5, 0.5))
        }

        fn action_completed(&mut self, _action: &unibot_core::Action, _elapsed: Duration) {}
        fn interrupted(&mut self) {}
    }

    fn observe(
        game: &mut AlwaysClick,
        gate: &mut ActionGate,
        frame: &RgbaImage,
        ms: u64,
        focused: bool,
        background: bool,
    ) -> Evaluation {
        evaluate(
            game,
            gate,
            &Observation {
                frame,
                text: &[],
                elapsed: Duration::from_millis(ms),
            },
            true,
            focused,
            background,
        )
    }

    #[test]
    fn unfocused_live_mode_cannot_accumulate_click_authorization() {
        let frame = RgbaImage::from_pixel(10, 10, Rgba([90, 230, 235, 255]));
        let mut game = AlwaysClick;
        let mut gate = action_gate();
        for ms in [0, 50] {
            let evaluation = observe(&mut game, &mut gate, &frame, ms, false, false);
            assert!(evaluation.decision.action.is_some());
            assert!(!evaluation.ready);
            assert!(evaluation.blocked.is_some());
        }
        assert!(!observe(&mut game, &mut gate, &frame, 100, true, false).ready);
        let second = observe(&mut game, &mut gate, &frame, 150, true, false);
        assert!(second.ready && second.blocked.is_none());
    }

    #[test]
    fn explicit_background_mode_allows_stable_actions_while_unfocused() {
        let frame = RgbaImage::from_pixel(10, 10, Rgba([90, 230, 235, 255]));
        let mut game = AlwaysClick;
        let mut gate = action_gate();
        for (ms, ready) in [(0, false), (50, true)] {
            let evaluation = observe(&mut game, &mut gate, &frame, ms, false, true);
            assert_eq!(evaluation.ready, ready);
            assert!(evaluation.blocked.is_none());
            assert_eq!(evaluation.decision.action.as_ref().unwrap().id, "button");
        }
    }
}
