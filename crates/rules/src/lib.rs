//! Colour rules built in the panel instead of code.
//!
//! A [`RuleProfile`] holds named screens and an ordered list of rules. Each
//! frame, [`RuleEngine`] walks the rules from top to bottom and proposes the
//! first one whose checks pass. The usual two-frame [`unibot_core::ActionGate`]
//! still confirms every click before it is sent.
mod eval;
mod explain;
mod live;
mod model;
mod store;
mod versions;

pub use eval::{FrameEvaluator, Outcome};
pub use explain::{
    ColourSearch, Explain, FrameTest, RuleTest, explain, find_colour, pixel_at, test_frame,
};
pub use live::{LiveRules, rules_status, runnable};
pub use model::{After, Check, Rule, RuleAction, RuleProfile, Screen, Target};
pub use store::{
    CustomProfile, PanelSettings, RuleStore, SnapshotMeta, profile_key, start_profile,
};
pub use versions::{BackupInfo, NO_REVISION, SavedRules, StaleRevision, StoreLock, revision_of};

use std::collections::HashMap;
use std::time::Duration;
use unibot_core::{Action, Decision, GameModule, Observation, Point};

enum Hold {
    Until(Duration),
    Check { check: Check, deadline: Duration },
}

pub struct RuleEngine {
    profile: RuleProfile,
    last_fired: HashMap<String, Duration>,
    hold: Option<(String, Hold)>,
}

impl RuleEngine {
    pub fn new(profile: RuleProfile) -> anyhow::Result<Self> {
        profile.validate()?;
        Ok(Self {
            profile,
            last_fired: HashMap::new(),
            hold: None,
        })
    }

    pub fn profile(&self) -> &RuleProfile {
        &self.profile
    }

    fn cooling(&self, rule: &Rule, now: Duration) -> bool {
        self.last_fired
            .get(&rule.id)
            .is_some_and(|&at| now.saturating_sub(at) < Duration::from_millis(rule.cooldown_ms))
    }
}

impl GameModule for RuleEngine {
    fn name(&self) -> &'static str {
        "Custom rules"
    }

    fn decide(&mut self, observation: &Observation<'_>) -> Decision {
        let now = observation.elapsed;
        if let Some((name, hold)) = &self.hold {
            let done = match hold {
                Hold::Until(until) => now >= *until,
                Hold::Check { check, deadline } => {
                    now >= *deadline
                        || FrameEvaluator::new(observation.frame, &self.profile)
                            .check(check)
                            .passed
                }
            };
            if !done {
                return Decision::wait(format!("Waiting after {name}"));
            }
            self.hold = None;
        }

        let mut eval = FrameEvaluator::new(observation.frame, &self.profile);

        let enabled = self.profile.rules.iter().filter(|r| r.enabled).count();
        for rule in self.profile.rules.iter().filter(|r| r.enabled) {
            if self.cooling(rule, now) {
                continue;
            }
            if let Some(id) = rule.screen.as_deref()
                && !eval.screen(id)
            {
                continue;
            }
            let outcome = eval.check(&rule.when);
            if !outcome.passed {
                continue;
            }
            let RuleAction::Click { target } = &rule.action;
            let point = match target {
                Target::Fixed(point) => Some(*point),
                Target::Found { offset, .. } => rule
                    .click_source()
                    .map_or(outcome.found, |source| eval.position(source))
                    .map(|found| Point::new(found.x + offset.x, found.y + offset.y)),
            };
            if let Some(point) = point.filter(|p| p.validate().is_ok()) {
                return Decision::click(rule.name.clone(), rule.id.clone(), point);
            }
        }
        Decision::wait(format!("Watching {enabled} rules · nothing matches"))
    }

    fn action_completed(&mut self, action: &Action, elapsed: Duration) {
        let Some(rule) = self.profile.rules.iter().find(|r| r.id == action.id) else {
            return;
        };
        self.last_fired.insert(rule.id.clone(), elapsed);
        self.hold = match &rule.then {
            After::Nothing => None,
            After::Wait { ms } => Some((
                rule.name.clone(),
                Hold::Until(elapsed + Duration::from_millis(*ms)),
            )),
            After::WaitUntil { check, timeout_ms } => Some((
                rule.name.clone(),
                Hold::Check {
                    check: check.clone(),
                    deadline: elapsed + Duration::from_millis(*timeout_ms),
                },
            )),
        };
    }

    fn interrupted(&mut self) {}
}
