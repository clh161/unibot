//! What the bot has been doing, for the panel's metrics, log and stuck warning.
//!
//! Times are running time (pauses don't count), so "no click for 3 minutes"
//! means 3 minutes of actually running. Log entries also carry wall-clock
//! milliseconds for display.
use serde::Serialize;
use std::collections::VecDeque;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum EventKind {
    /// A click was sent.
    Click,
    /// Preview mode: a rule matched, but no click is ever sent.
    Preview,
    Error,
    Info,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    /// Wall clock, milliseconds since the Unix epoch.
    pub at_ms: u64,
    pub kind: EventKind,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RuleCount {
    pub rule: String,
    pub count: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivitySummary {
    /// Clicks per rule, most first.
    pub rules: Vec<RuleCount>,
    pub total: u32,
    /// Clicks in the last minute of running.
    pub per_minute: u32,
    /// Running seconds since the last click (or preview match), or since
    /// Run was first pressed when nothing has matched yet.
    pub since_last: Option<u64>,
    /// Running with no click for [`ActivityLog::STUCK_AFTER`].
    pub stuck: bool,
    /// Newest first.
    pub log: Vec<Event>,
}

#[derive(Default)]
pub struct ActivityLog {
    events: VecDeque<Event>,
    counts: Vec<RuleCount>,
    recent: VecDeque<Duration>,
    last_click: Option<Duration>,
    started: Option<Duration>,
    /// Text of the last preview or error entry, to skip repeats every frame.
    last_repeat: Option<String>,
}

impl ActivityLog {
    pub const CAPACITY: usize = 50;
    pub const STUCK_AFTER: Duration = Duration::from_secs(180);

    fn push(&mut self, kind: EventKind, text: String, at_ms: u64) {
        if self.events.len() == Self::CAPACITY {
            self.events.pop_front();
        }
        self.events.push_back(Event { at_ms, kind, text });
    }

    /// Run was pressed: the stuck timer counts from the first Run.
    pub fn started(&mut self, now: Duration, at_ms: u64) {
        self.started.get_or_insert(now);
        self.last_repeat = None;
        self.push(EventKind::Info, "Running".into(), at_ms);
    }

    pub fn paused(&mut self, reason: &str, at_ms: u64) {
        self.last_repeat = None;
        let text = if reason.is_empty() {
            "Paused".into()
        } else {
            format!("Paused: {reason}")
        };
        self.push(EventKind::Info, text, at_ms);
    }

    pub fn click(&mut self, rule: &str, point: (i32, i32), now: Duration, at_ms: u64) {
        self.last_click = Some(now);
        self.last_repeat = None;
        self.recent.push_back(now);
        match self.counts.iter_mut().find(|c| c.rule == rule) {
            Some(count) => count.count += 1,
            None => self.counts.push(RuleCount {
                rule: rule.into(),
                count: 1,
            }),
        }
        self.push(
            EventKind::Click,
            format!("{rule} → click ({}, {})", point.0, point.1),
            at_ms,
        );
    }

    /// Preview mode found a click; logged once until something else happens.
    pub fn preview(&mut self, rule: &str, point: (i32, i32), now: Duration, at_ms: u64) {
        self.last_click = Some(now);
        let text = format!("{rule} → would click ({}, {})", point.0, point.1);
        if self.last_repeat.as_deref() != Some(text.as_str()) {
            self.last_repeat = Some(text.clone());
            self.push(EventKind::Preview, text, at_ms);
        }
    }

    /// Something worth knowing that is not an error, such as the game's
    /// window being found again after it was reopened.
    pub fn note(&mut self, text: &str, at_ms: u64) {
        self.last_repeat = None;
        self.push(EventKind::Info, text.into(), at_ms);
    }

    /// An error, logged once until something else happens.
    pub fn error(&mut self, text: &str, at_ms: u64) {
        if self.last_repeat.as_deref() != Some(text) {
            self.last_repeat = Some(text.into());
            self.push(EventKind::Error, text.into(), at_ms);
        }
    }

    pub fn summary(&mut self, now: Duration, running: bool) -> ActivitySummary {
        while self
            .recent
            .front()
            .is_some_and(|&t| now.saturating_sub(t) > Duration::from_secs(60))
        {
            self.recent.pop_front();
        }
        let mut rules = self.counts.clone();
        rules.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.rule.cmp(&b.rule)));
        let since = self
            .last_click
            .or(self.started)
            .map(|t| now.saturating_sub(t));
        ActivitySummary {
            total: rules.iter().map(|r| r.count).sum(),
            rules,
            per_minute: self.recent.len() as u32,
            since_last: since.map(|d| d.as_secs()),
            stuck: running && since.is_some_and(|d| d >= Self::STUCK_AFTER),
            log: self.events.iter().rev().cloned().collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: fn(u64) -> Duration = Duration::from_secs;

    #[test]
    fn counts_clicks_per_rule_and_per_minute() {
        let mut log = ActivityLog::default();
        log.started(S(0), 0);
        log.click("Challenge", (120, 563), S(10), 1);
        log.click("Claim", (200, 600), S(30), 2);
        log.click("Challenge", (120, 563), S(80), 3);
        let s = log.summary(S(85), true);
        assert_eq!(s.total, 3);
        assert_eq!(
            s.rules[0],
            RuleCount {
                rule: "Challenge".into(),
                count: 2
            }
        );
        assert_eq!(s.per_minute, 2, "the click at 10 s is older than a minute");
        assert_eq!(s.since_last, Some(5));
        assert_eq!(s.log[0].text, "Challenge → click (120, 563)");
        assert_eq!(s.log.last().unwrap().text, "Running");
    }

    #[test]
    fn stuck_after_three_minutes_of_running_without_a_click() {
        let mut log = ActivityLog::default();
        assert_eq!(log.summary(S(0), false).since_last, None);
        log.started(S(0), 0);
        assert!(!log.summary(S(179), true).stuck);
        assert!(log.summary(S(180), true).stuck);
        assert!(!log.summary(S(180), false).stuck, "never while paused");
        log.click("Claim", (1, 1), S(181), 0);
        assert!(!log.summary(S(200), true).stuck);
        log.preview("Claim", (1, 1), S(390), 0);
        assert!(
            !log.summary(S(400), true).stuck,
            "a preview match counts too"
        );
    }

    #[test]
    fn repeated_previews_and_errors_are_logged_once_and_the_log_is_capped() {
        let mut log = ActivityLog::default();
        for t in 0..5 {
            log.preview("Claim", (1, 1), S(t), 0);
            log.error("Open the game window.", 0);
            log.error("Open the game window.", 0);
        }
        // preview, error alternate, so each alternation is a new entry; the
        // same error twice in a row is not.
        assert_eq!(log.summary(S(5), true).log.len(), 10);
        let mut log = ActivityLog::default();
        for i in 0..80 {
            log.click("Claim", (i, i), S(i as u64), 0);
        }
        let s = log.summary(S(80), true);
        assert_eq!(s.log.len(), ActivityLog::CAPACITY);
        assert_eq!(s.log[0].text, "Claim → click (79, 79)");
        assert_eq!(s.total, 80, "counts keep every click");
    }
}
