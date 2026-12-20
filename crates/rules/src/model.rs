//! The rule file format. A profile is plain JSON so it can be built in the
//! panel, backed up and diffed. Every coordinate is a fraction (0–1) of the
//! game window, so rules survive window resizes.
use anyhow::{Result, bail, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use unibot_core::{Point, Rect};

pub(crate) const MAX_TEMPLATE_SIDE: u32 = 1024;

/// A profile's rule file. Rules are checked top to bottom on every frame and
/// the first rule whose checks pass is clicked, so order is priority.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RuleProfile {
    pub name: String,
    /// The window size, in points, the rules were drawn on. Only used to show
    /// familiar X/Y values in the editor; matching uses fractions.
    #[serde(default)]
    pub reference_size: Option<[u32; 2]>,
    #[serde(default)]
    pub screens: Vec<Screen>,
    #[serde(default)]
    pub rules: Vec<Rule>,
}

/// A named page or popup, such as a game's city screen, reusable by many rules.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Screen {
    pub id: String,
    pub name: String,
    pub check: Check,
}

/// A test on the current frame. Colours are `[r, g, b]` and pass when every
/// channel is within `tolerance` of the frame's pixel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Check {
    /// One pixel must be within `tolerance` of `rgb` on every channel.
    Pixel {
        point: Point,
        rgb: [u8; 3],
        #[serde(default = "default_tolerance")]
        tolerance: u8,
        /// Names this check so "click where found" can point at it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    /// Somewhere in `rect`, at least `min_pixels` pixels match. The rule's
    /// "found" point is a matching pixel: the one nearest the centre of the
    /// biggest touching patch of matches, so it always lands on the colour.
    #[serde(rename_all = "camelCase")]
    Region {
        rect: Rect,
        rgb: [u8; 3],
        #[serde(default = "default_tolerance")]
        tolerance: u8,
        #[serde(default = "default_min_pixels")]
        min_pixels: u32,
        /// Names this check so "click where found" can point at it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    /// A row-major RGB crop, searched at native capture resolution.
    Template {
        width: u32,
        height: u32,
        rgb: Vec<u8>,
        #[serde(default = "default_tolerance")]
        tolerance: u8,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    /// Another named screen must be showing.
    Screen { id: String },
    /// Every check passes.
    All(Vec<Check>),
    /// At least one check passes.
    Any(Vec<Check>),
    /// The check fails.
    Not(Box<Check>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    /// Unique within the profile; lowercase letters, digits and dashes are safest.
    pub id: String,
    pub name: String,
    /// Disabled rules are kept but never fire.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Only consider this rule while this screen is showing.
    #[serde(default)]
    pub screen: Option<String>,
    /// The checks that must pass for the rule to fire. Usually `{"all": [...]}`.
    pub when: Check,
    /// What to do when it fires.
    #[serde(rename = "do")]
    pub action: RuleAction,
    /// What to do after the click.
    #[serde(default)]
    pub then: After,
    /// The rule does not fire again for this long after it fired.
    #[serde(default)]
    pub cooldown_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum RuleAction {
    Click { target: Target },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Target {
    /// Always click this point.
    Fixed(Point),
    /// Click where a check found its colour, moved by `offset`: the pixel or
    /// region check whose `id` is `from`, or, when `from` is missing or names
    /// no such check, the first region check.
    Found {
        #[serde(default = "origin")]
        offset: Point,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<String>,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum After {
    /// Go straight back to watching.
    #[default]
    Nothing,
    /// Pause all rules for a fixed time after the click.
    Wait { ms: u64 },
    /// Pause all rules until `check` passes or `timeout_ms` runs out.
    #[serde(rename_all = "camelCase")]
    WaitUntil { check: Check, timeout_ms: u64 },
}

fn default_tolerance() -> u8 {
    12
}
fn default_min_pixels() -> u32 {
    1
}
fn yes() -> bool {
    true
}
fn origin() -> Point {
    Point::new(0.0, 0.0)
}

impl RuleProfile {
    pub fn from_json(json: &str) -> Result<Self> {
        let profile: Self = serde_json::from_str(json)?;
        profile.validate()?;
        Ok(profile)
    }

    pub fn to_json(&self) -> Result<String> {
        // Pretty-printing millions of channels puts every byte on a separate
        // indented line, including in every backup. Keep large profiles compact.
        let compact = serde_json::to_string(self)?;
        if compact.len() > 64 * 1024 {
            return Ok(compact);
        }
        Ok(serde_json::to_string_pretty(self)?)
    }

    /// The part of this profile the engine can run while the user is still
    /// editing: screens and rules with no checks yet, and rules that fail
    /// validation on their own, are left out. Returns why each rule was skipped.
    pub fn runnable(&self) -> Result<(Self, Vec<String>)> {
        let mut base = Self {
            rules: Vec::new(),
            ..self.clone()
        };
        base.screens.retain(|screen| !is_empty_group(&screen.check));
        base.validate()?;
        let mut skipped = Vec::new();
        let mut rules = Vec::new();
        for rule in &self.rules {
            let alone = Self {
                rules: vec![rule.clone()],
                ..base.clone()
            };
            if is_empty_group(&rule.when) {
                skipped.push(format!("{}: no checks yet", rule.name));
            } else if let Err(error) = alone.validate() {
                skipped.push(format!("{}: {error}", rule.name));
            } else if rules.iter().any(|r: &Rule| r.id == rule.id) {
                skipped.push(format!(
                    "{}: rule id `{}` is used twice",
                    rule.name, rule.id
                ));
            } else {
                rules.push(rule.clone());
            }
        }
        base.rules = rules;
        base.validate()?;
        Ok((base, skipped))
    }

    /// Reject files the engine could not run safely: duplicate ids, unknown
    /// screens, screens that refer to themselves, and points outside the window.
    pub fn validate(&self) -> Result<()> {
        let mut screens = HashMap::new();
        for screen in &self.screens {
            ensure!(
                screens.insert(screen.id.as_str(), &screen.check).is_none(),
                "screen id `{}` is used twice",
                screen.id
            );
        }
        for screen in &self.screens {
            validate_check(&screen.check, &screens)?;
            let mut path = vec![screen.id.as_str()];
            no_cycle(&screen.check, &screens, &mut path)?;
        }
        let mut ids = HashSet::new();
        for rule in &self.rules {
            ensure!(
                ids.insert(rule.id.as_str()),
                "rule id `{}` is used twice",
                rule.id
            );
            if let Some(id) = &rule.screen {
                ensure!(
                    screens.contains_key(id.as_str()),
                    "rule `{}` uses unknown screen `{id}`",
                    rule.id
                );
            }
            validate_check(&rule.when, &screens)?;
            match &rule.action {
                RuleAction::Click {
                    target: Target::Fixed(point),
                } => point.validate()?,
                RuleAction::Click {
                    target: Target::Found { .. },
                } => ensure!(
                    rule.click_source().is_some() || has_search(&rule.when),
                    "rule `{}` clicks the found point but has no region or image check",
                    rule.id
                ),
            }
            if let After::WaitUntil { check, .. } = &rule.then {
                validate_check(check, &screens)?;
            }
        }
        Ok(())
    }
}

impl Rule {
    /// The check a "click where found" rule clicks: the pixel or region check
    /// named by the target's `from`. `None` means the default, the first
    /// region check, as when `from` is unset or its check was removed.
    pub fn click_source(&self) -> Option<&Check> {
        let RuleAction::Click {
            target: Target::Found { from: Some(id), .. },
        } = &self.action
        else {
            return None;
        };
        positional(&self.when, id)
    }
}

/// The pixel, template or region check called `id`, outside any `not`.
fn positional<'a>(check: &'a Check, id: &str) -> Option<&'a Check> {
    match check {
        Check::Pixel { id: Some(own), .. }
        | Check::Region { id: Some(own), .. }
        | Check::Template { id: Some(own), .. }
            if own == id =>
        {
            Some(check)
        }
        Check::All(checks) | Check::Any(checks) => checks.iter().find_map(|c| positional(c, id)),
        _ => None,
    }
}

fn validate_check(check: &Check, screens: &HashMap<&str, &Check>) -> Result<()> {
    match check {
        Check::Pixel { point, .. } => point.validate(),
        Check::Region { rect, .. } => rect.validate(),
        Check::Template {
            width, height, rgb, ..
        } => {
            ensure!(
                (1..=MAX_TEMPLATE_SIDE).contains(width)
                    && (1..=MAX_TEMPLATE_SIDE).contains(height)
                    && rgb.len() == (width * height * 3) as usize,
                "image check requires RGB data for a crop up to {MAX_TEMPLATE_SIDE} × {MAX_TEMPLATE_SIDE} pixels"
            );
            Ok(())
        }
        Check::Screen { id } => {
            ensure!(screens.contains_key(id.as_str()), "unknown screen `{id}`");
            Ok(())
        }
        Check::All(checks) | Check::Any(checks) => {
            ensure!(
                !checks.is_empty(),
                "an all/any group needs at least one check"
            );
            checks.iter().try_for_each(|c| validate_check(c, screens))
        }
        Check::Not(inner) => validate_check(inner, screens),
    }
}

fn no_cycle<'a>(
    check: &'a Check,
    screens: &HashMap<&'a str, &'a Check>,
    path: &mut Vec<&'a str>,
) -> Result<()> {
    match check {
        Check::Screen { id } => {
            if path.contains(&id.as_str()) {
                bail!("screen `{}` refers back to itself", path[0]);
            }
            path.push(id);
            no_cycle(screens[id.as_str()], screens, path)?;
            path.pop();
            Ok(())
        }
        Check::All(checks) | Check::Any(checks) => {
            checks.iter().try_for_each(|c| no_cycle(c, screens, path))
        }
        Check::Not(inner) => no_cycle(inner, screens, path),
        Check::Pixel { .. } | Check::Region { .. } | Check::Template { .. } => Ok(()),
    }
}

fn is_empty_group(check: &Check) -> bool {
    matches!(check, Check::All(checks) | Check::Any(checks) if checks.is_empty())
}

fn has_search(check: &Check) -> bool {
    match check {
        Check::Region { .. } | Check::Template { .. } => true,
        Check::All(checks) | Check::Any(checks) => checks.iter().any(has_search),
        Check::Pixel { .. } | Check::Screen { .. } | Check::Not(_) => false,
    }
}
