use crate::cli::PanelGame;
use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use unibot_core::{ActivityLog, ActivitySummary};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameToken(u64);

struct State {
    running: bool,
    generation: u64,
    accumulated: Duration,
    resumed_at: Instant,
    detail: String,
    profile: PanelGame,
}

pub struct PanelSnapshot {
    pub running: bool,
    pub detail: String,
    pub profile: PanelGame,
}

pub struct RunControl {
    stop: AtomicBool,
    state: Mutex<State>,
    /// Lock order: `state` before `log`, never the other way round.
    log: Mutex<ActivityLog>,
}

fn wall_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

impl RunControl {
    pub fn new(running: bool) -> Self {
        Self::new_at(running, Instant::now())
    }

    fn new_at(running: bool, now: Instant) -> Self {
        Self {
            stop: AtomicBool::new(false),
            state: Mutex::new(State {
                running,
                generation: 0,
                accumulated: Duration::ZERO,
                resumed_at: now,
                detail: PanelGame::default().ready_message(),
                profile: PanelGame::default(),
            }),
            log: Mutex::new(ActivityLog::default()),
        }
    }

    pub fn snapshot(&self) -> PanelSnapshot {
        let state = self.state.lock().unwrap();
        PanelSnapshot {
            running: state.running && !self.is_stopped(),
            detail: state.detail.clone(),
            profile: state.profile,
        }
    }

    pub fn profile(&self) -> PanelGame {
        self.state.lock().unwrap().profile
    }

    /// Switch profile. Only allowed while paused, and it invalidates every
    /// earlier frame, so an observation from the old game can never click.
    pub fn select(&self, profile: PanelGame) -> bool {
        let mut state = self.state.lock().unwrap();
        if self.is_stopped() || state.running {
            return false;
        }
        if state.profile != profile {
            state.profile = profile;
            state.generation = state.generation.wrapping_add(1);
            // Metrics and log belong to one profile.
            *self.log.lock().unwrap() = ActivityLog::default();
            state.detail = profile.ready_message();
        }
        true
    }

    pub fn resume(&self) {
        self.set_running_at(true, Instant::now(), "");
    }
    #[cfg(test)]
    pub fn pause(&self) {
        self.pause_because("Pause pressed");
    }

    /// Pause and say why in the status line and the log.
    pub fn pause_because(&self, reason: &str) {
        self.set_running_at(false, Instant::now(), reason);
    }

    fn set_running_at(&self, running: bool, now: Instant, reason: &str) {
        let mut state = self.state.lock().unwrap();
        if self.is_stopped() || state.running == running {
            return;
        }
        if state.running {
            let active = now.saturating_duration_since(state.resumed_at);
            state.accumulated += active;
        }
        state.resumed_at = now;
        state.running = running;
        state.generation = state.generation.wrapping_add(1);
        let mut log = self.log.lock().unwrap();
        if running {
            log.started(state.accumulated, wall_ms());
        } else {
            log.paused(reason, wall_ms());
        }
        drop(log);
        state.detail = if running {
            "Reading a fresh game screenshot…".into()
        } else {
            format!("Paused: {reason}. No new clicks will be sent.")
        };
    }

    pub fn frame(&self) -> Option<FrameToken> {
        let state = self.state.lock().unwrap();
        (state.running && !self.is_stopped()).then_some(FrameToken(state.generation))
    }

    pub fn permits(&self, token: FrameToken) -> bool {
        let state = self.state.lock().unwrap();
        !self.is_stopped() && state.running && state.generation == token.0
    }

    pub fn dispatch(&self, token: FrameToken, down: impl FnOnce()) -> bool {
        let state = self.state.lock().unwrap();
        if self.is_stopped() || !state.running || state.generation != token.0 {
            return false;
        }
        // Only token validation and the actual down post hold this lock.
        // Native preparation, the press delay and mouse-up remain outside it.
        down();
        drop(state);
        true
    }

    pub fn elapsed(&self) -> Duration {
        self.elapsed_at(Instant::now())
    }

    fn elapsed_at(&self, now: Instant) -> Duration {
        let state = self.state.lock().unwrap();
        state.accumulated
            + if state.running {
                now.saturating_duration_since(state.resumed_at)
            } else {
                Duration::ZERO
            }
    }

    /// A click was sent for `rule` at `point` (window points).
    pub fn log_click(&self, rule: &str, point: (i32, i32)) {
        let now = self.elapsed();
        self.log.lock().unwrap().click(rule, point, now, wall_ms());
    }

    /// Preview mode would have clicked.
    pub fn log_preview(&self, rule: &str, point: (i32, i32)) {
        let now = self.elapsed();
        self.log
            .lock()
            .unwrap()
            .preview(rule, point, now, wall_ms());
    }

    pub fn log_info(&self, text: &str) {
        self.log.lock().unwrap().note(text, wall_ms());
    }

    pub fn log_error(&self, text: &str) {
        self.log.lock().unwrap().error(text, wall_ms());
    }

    pub fn activity_summary(&self) -> ActivitySummary {
        let now = self.elapsed();
        let running = self.snapshot().running;
        self.log.lock().unwrap().summary(now, running)
    }

    pub fn activity(&self, token: FrameToken, message: &str) {
        let mut state = self.state.lock().unwrap();
        if state.running && state.generation == token.0 && !self.is_stopped() {
            state.detail = message.into();
        }
    }

    /// Pause because of an error; the status line shows the error itself.
    pub fn fail(&self, message: String) {
        self.pause_because("stopped by an error");
        self.state.lock().unwrap().detail = message;
    }

    pub fn stop(&self) {
        let _state = self.state.lock().unwrap();
        self.stop.store(true, Ordering::Relaxed);
    }
    pub fn is_stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
    pub fn stop_flag(&self) -> &AtomicBool {
        &self.stop
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Barrier, mpsc};

    #[test]
    fn starts_paused_and_run_pause_are_idempotent() {
        let control = RunControl::new(false);
        assert!(!control.snapshot().running);
        assert!(control.frame().is_none());
        control.resume();
        let frame = control.frame().unwrap();
        control.resume();
        assert!(control.permits(frame));
        control.pause();
        control.pause();
        assert!(!control.permits(frame));
        assert!(!control.snapshot().running);
    }

    #[test]
    fn quick_pause_resume_never_reauthorizes_an_old_observation() {
        let control = RunControl::new(true);
        let old = control.frame().unwrap();
        control.pause();
        control.resume();
        let fresh = control.frame().unwrap();
        assert!(!control.permits(old));
        assert!(control.permits(fresh));
        assert_ne!(old, fresh);
    }

    #[test]
    fn paused_time_is_excluded_from_game_deadlines() {
        let start = Instant::now();
        let control = RunControl::new_at(false, start);
        control.set_running_at(true, start + Duration::from_secs(10), "");
        control.set_running_at(false, start + Duration::from_secs(15), "test");
        assert_eq!(
            control.elapsed_at(start + Duration::from_secs(50)),
            Duration::from_secs(5)
        );
        control.set_running_at(true, start + Duration::from_secs(60), "");
        assert_eq!(
            control.elapsed_at(start + Duration::from_secs(62)),
            Duration::from_secs(7)
        );
    }

    #[test]
    fn shutdown_is_terminal_and_late_status_cannot_overwrite_a_new_run() {
        let control = RunControl::new(true);
        let old = control.frame().unwrap();
        control.pause();
        control.resume();
        let fresh = control.frame().unwrap();
        control.activity(fresh, "Fresh screenshot");
        control.activity(old, "Old screenshot");
        assert_eq!(control.snapshot().detail, "Fresh screenshot");
        control.stop();
        control.resume();
        assert!(control.is_stopped());
        assert!(!control.permits(fresh));
        assert!(control.frame().is_none());
    }

    #[test]
    fn profile_changes_only_while_paused_and_invalidate_old_frames() {
        let control = RunControl::new(true);
        let other = PanelGame::Custom("other-game");
        assert_eq!(control.profile(), PanelGame::None);
        let old = control.frame().unwrap();
        assert!(!control.select(other));
        assert_eq!(control.profile(), PanelGame::None);
        control.pause();
        assert!(control.select(other));
        assert_eq!(control.snapshot().profile, other);
        assert_eq!(control.snapshot().detail, other.ready_message());
        control.resume();
        let fresh = control.frame().unwrap();
        assert!(!control.permits(old));
        assert!(control.permits(fresh));
        control.pause();
        control.stop();
        assert!(!control.select(PanelGame::None));
        assert_eq!(control.profile(), other);
    }

    #[test]
    fn pause_cannot_return_between_authorization_and_mouse_down() {
        let control = Arc::new(RunControl::new(true));
        let token = control.frame().unwrap();
        let entered = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));
        let click_control = Arc::clone(&control);
        let click_entered = Arc::clone(&entered);
        let click_release = Arc::clone(&release);
        let click = std::thread::spawn(move || {
            click_control.dispatch(token, || {
                click_entered.wait();
                click_release.wait();
            })
        });
        entered.wait();
        let (done_tx, done_rx) = mpsc::channel();
        let pause_control = Arc::clone(&control);
        let pause = std::thread::spawn(move || {
            pause_control.pause();
            done_tx.send(()).unwrap();
        });
        let paused_before_down = done_rx.recv_timeout(Duration::from_millis(100)).is_ok();
        // Release/join before asserting, including on the intentionally failing
        // implementation, so no test thread is stranded at the barrier.
        release.wait();
        assert!(click.join().unwrap());
        pause.join().unwrap();
        assert!(
            !paused_before_down,
            "Pause returned before the already-authorized mouse-down was posted"
        );
        assert!(!control.dispatch(token, || panic!("paused frame must not click")));
    }
}
