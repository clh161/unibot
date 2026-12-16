//! Running a profile's saved rules, and picking up edits made while running.
use crate::{RuleEngine, RuleProfile, RuleStore};
use anyhow::{Result, ensure};
use std::time::{Duration, SystemTime};
use unibot_core::{Action, Decision, GameModule, Observation};

/// The rules the bot will run for `key`: the saved file without rules that are
/// still unfinished. Also returns why rules were skipped.
pub fn runnable(store: &RuleStore, key: &str) -> Result<(RuleProfile, Vec<String>)> {
    let empty = r#"{"name":"","screens":[],"rules":[]}"#;
    let (profile, skipped) = store.profile(key, empty)?.runnable()?;
    ensure!(
        profile.rules.iter().any(|rule| rule.enabled),
        "No rules to run yet. Add a rule in the Rules tab, then press Run."
    );
    Ok((profile, skipped))
}

/// The rule engine for a running bot that picks up edits from the Rules tab
/// while it runs: it checks the saved file about four times a second and
/// swaps in the new rules when it changes. If the new file cannot run (for
/// example every rule was removed), it keeps the previous rules and says why.
pub struct LiveRules {
    store: RuleStore,
    key: String,
    engine: RuleEngine,
    stamp: Option<SystemTime>,
    checked_at: Option<Duration>,
    problem: Option<String>,
}

impl LiveRules {
    const CHECK_EVERY: Duration = Duration::from_millis(250);

    pub fn new(store: RuleStore, key: &str) -> Result<Self> {
        let key = key.to_string();
        let stamp = store.modified(&key);
        let (profile, _) = runnable(&store, &key)?;
        Ok(Self {
            engine: RuleEngine::new(profile)?,
            store,
            key,
            stamp,
            checked_at: None,
            problem: None,
        })
    }

    pub fn profile(&self) -> &RuleProfile {
        self.engine.profile()
    }

    fn refresh(&mut self, now: Duration) {
        if self
            .checked_at
            .is_some_and(|at| now.saturating_sub(at) < Self::CHECK_EVERY)
        {
            return;
        }
        self.checked_at = Some(now);
        let stamp = self.store.modified(&self.key);
        if stamp == self.stamp {
            return;
        }
        self.stamp = stamp;
        match runnable(&self.store, &self.key).and_then(|(profile, _)| RuleEngine::new(profile)) {
            Ok(engine) => {
                self.engine = engine;
                self.problem = None;
            }
            Err(error) => self.problem = Some(format!("{error:#}")),
        }
    }
}

impl GameModule for LiveRules {
    fn name(&self) -> &'static str {
        "Custom rules"
    }

    fn decide(&mut self, observation: &Observation<'_>) -> Decision {
        self.refresh(observation.elapsed);
        let mut decision = self.engine.decide(observation);
        if let Some(problem) = &self.problem {
            decision.status = format!(
                "{} · Still using the previous rules: {problem}",
                decision.status
            );
        }
        decision
    }

    fn action_completed(&mut self, action: &Action, elapsed: Duration) {
        self.engine.action_completed(action, elapsed);
    }

    fn interrupted(&mut self) {
        self.engine.interrupted();
    }
}

/// One line for the panel's status card describing what the profile will do.
pub fn rules_status(profile: &RuleProfile) -> String {
    let enabled = profile.rules.iter().filter(|rule| rule.enabled).count();
    match enabled {
        0 => "Profile ready · No rules yet · Add them in the Rules tab".into(),
        1 => "Profile ready · 1 rule".into(),
        n => format!("Profile ready · {n} rules"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const KEY: &str = "my-game";
    const SAMPLE: &str = include_str!("../../../profiles/sample-idle-game.json");

    #[test]
    fn running_needs_at_least_one_finished_rule() {
        let dir = std::env::temp_dir().join(format!("unibot-live-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = RuleStore::new(&dir);
        let error = runnable(&store, KEY).unwrap_err().to_string();
        assert!(error.contains("No rules to run yet"), "{error}");

        store.save_text(KEY, SAMPLE).unwrap();
        let (profile, skipped) = runnable(&store, KEY).unwrap();
        assert!(!profile.rules.is_empty());
        assert!(skipped.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn running_bot_picks_up_rules_saved_while_it_runs() {
        use image::{Rgba, RgbaImage};
        let dir = std::env::temp_dir().join(format!("unibot-live-reload-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = RuleStore::new(&dir);
        let rule = |id: &str, rgb: [u8; 3]| {
            format!(
                r#"{{"id":"{id}","name":"{id}","when":{{"pixel":{{"point":{{"x":0.5,"y":0.5}},"rgb":[{},{},{}],"tolerance":0}}}},"do":{{"click":{{"target":{{"fixed":{{"x":0.5,"y":0.5}}}}}}}}}}"#,
                rgb[0], rgb[1], rgb[2]
            )
        };
        let profile = |rules: &[String]| format!(r#"{{"name":"P","rules":[{}]}}"#, rules.join(","));
        store
            .save_text(KEY, &profile(&[rule("red", [255, 0, 0])]))
            .unwrap();
        let mut live = LiveRules::new(store.clone(), KEY).unwrap();

        let blue = RgbaImage::from_pixel(10, 10, Rgba([0, 0, 255, 255]));
        let at = |ms| Observation {
            frame: &blue,
            text: &[],
            elapsed: Duration::from_millis(ms),
        };
        assert!(live.decide(&at(0)).action.is_none());

        // Saved while running: a new rule that matches the blue frame.
        std::thread::sleep(Duration::from_millis(20));
        store
            .save_text(
                KEY,
                &profile(&[rule("red", [255, 0, 0]), rule("blue", [0, 0, 255])]),
            )
            .unwrap();
        // Make sure the timestamp moves even on coarse-mtime file systems.
        let file = dir.join("rules").join(format!("{KEY}.json"));
        let later = SystemTime::now() + Duration::from_secs(5);
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(later)
            .unwrap();

        assert!(
            live.decide(&at(100)).action.is_none(),
            "checks at most every 250 ms"
        );
        assert_eq!(live.decide(&at(300)).action.unwrap().id, "blue");

        // A file the bot cannot run keeps the previous rules.
        store.save_text(KEY, &profile(&[])).unwrap();
        let file_time = SystemTime::now() + Duration::from_secs(10);
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(file_time)
            .unwrap();
        let decision = live.decide(&at(600));
        assert_eq!(decision.action.unwrap().id, "blue");
        assert!(
            decision.status.contains("Still using the previous rules"),
            "{}",
            decision.status
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_problem_clears_once_a_runnable_file_is_saved() {
        use image::{Rgba, RgbaImage};
        let dir = std::env::temp_dir().join(format!("unibot-live-fix-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = RuleStore::new(&dir);
        let rule = |id: &str, enabled: bool| {
            format!(
                r#"{{"name":"P","rules":[{{"id":"{id}","name":"{id}","enabled":{enabled},"when":{{"pixel":{{"point":{{"x":0.5,"y":0.5}},"rgb":[0,255,0],"tolerance":0}}}},"do":{{"click":{{"target":{{"fixed":{{"x":0.5,"y":0.5}}}}}}}}}}]}}"#
            )
        };
        let file = dir.join("rules").join(format!("{KEY}.json"));
        let touch = |secs: u64| {
            std::fs::File::options()
                .write(true)
                .open(&file)
                .unwrap()
                .set_modified(SystemTime::now() + Duration::from_secs(secs))
                .unwrap();
        };
        store.save_text(KEY, &rule("first", true)).unwrap();
        let mut live = LiveRules::new(store.clone(), KEY).unwrap();
        let green = RgbaImage::from_pixel(4, 4, Rgba([0, 255, 0, 255]));
        let at = |ms| Observation {
            frame: &green,
            text: &[],
            elapsed: Duration::from_millis(ms),
        };
        assert_eq!(live.decide(&at(0)).action.unwrap().id, "first");

        // Every rule switched off: keep clicking with the old rules, and say so.
        store.save_text(KEY, &rule("first", false)).unwrap();
        touch(5);
        let decision = live.decide(&at(300));
        assert!(
            decision.status.contains("No rules to run yet"),
            "{}",
            decision.status
        );
        assert_eq!(live.profile().rules[0].id, "first");
        assert!(live.profile().rules[0].enabled);

        // Unchanged file: no reload and the note stays.
        assert!(
            live.decide(&at(600))
                .status
                .contains("Still using the previous rules")
        );

        // A runnable file again: the note goes away and the new rule runs.
        store.save_text(KEY, &rule("second", true)).unwrap();
        touch(10);
        live.interrupted();
        let decision = live.decide(&at(900));
        assert!(
            !decision.status.contains("Still using"),
            "{}",
            decision.status
        );
        assert_eq!(live.profile().rules[0].id, "second");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn status_counts_only_enabled_rules() {
        let mut profile = RuleProfile::from_json(SAMPLE).unwrap();
        let rules = std::mem::take(&mut profile.rules);
        assert!(rules_status(&profile).contains("No rules yet"));
        profile.rules = rules;
        for rule in &mut profile.rules {
            rule.enabled = true;
        }
        let total = profile.rules.len();
        assert!(total >= 2);
        assert!(rules_status(&profile).ends_with(&format!("{total} rules")));
        for rule in profile.rules.iter_mut().skip(1) {
            rule.enabled = false;
        }
        assert!(rules_status(&profile).ends_with("· 1 rule"));
    }
}
