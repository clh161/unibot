use crate::Action;
use std::time::Duration;

pub struct ActionGate {
    required: usize,
    cooldown: Duration,
    candidate: Option<Action>,
    frames: usize,
    last_action: Option<Duration>,
}

impl ActionGate {
    pub fn new(stable_frames: usize, cooldown: Duration) -> Self {
        Self {
            required: stable_frames.max(2),
            cooldown,
            candidate: None,
            frames: 0,
            last_action: None,
        }
    }
    pub fn consider(&mut self, action: Option<&Action>, now: Duration) -> bool {
        let Some(action) = action.filter(|action| action.target.validate().is_ok()) else {
            self.reset();
            return false;
        };
        if self.candidate.as_ref() == Some(action) {
            self.frames = self.frames.saturating_add(1);
        } else {
            self.candidate = Some(action.clone());
            self.frames = 1;
        }
        self.frames >= self.required
            && self
                .last_action
                .is_none_or(|last| now.saturating_sub(last) >= self.cooldown)
    }
    pub fn committed(&mut self, now: Duration) {
        self.last_action = Some(now);
        self.reset();
    }
    pub fn reset(&mut self) {
        self.candidate = None;
        self.frames = 0;
    }
}
