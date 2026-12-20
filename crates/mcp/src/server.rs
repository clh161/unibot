//! The MCP tools. Every write takes the `expectedRevision` the agent read, so
//! an agent working from stale rules gets "reload and retry" instead of
//! overwriting a change made in the panel meanwhile.
use crate::link;
use crate::vision::{DEFAULT_MAX_SIZE, View, sample};
use anyhow::{Context, Result, bail, ensure};
use image::RgbaImage;
use rmcp::{
    ErrorData as McpError, ServerHandler,
    handler::server::wrapper::Parameters,
    model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig},
    schemars::{self, JsonSchema},
    tool, tool_handler, tool_router,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use unibot_core::{Point, Rect};
use unibot_rules::{Rule, RuleProfile, RuleStore, SavedRules, Screen, SnapshotMeta};

const INSTRUCTIONS: &str = "Unibot clicks app windows by colour rules. These tools read and edit \
profiles and rules; they never click. Coordinates are fractions (0-1) of the window. Read a \
profile with get_profile first and pass its revision as expectedRevision to each write; every \
write returns the next revision. A stale revision means the rules changed elsewhere: read again \
and retry. Edits to a running profile take effect within a second, so add new rules with \
enabled false, check them, then enable them. Every change is backed up (list_backups, \
restore_backup).";

/// How long a delete_profile confirmation token stays valid.
const CONFIRM_FOR: Duration = Duration::from_secs(120);

#[derive(Clone)]
pub struct UnibotServer {
    store: RuleStore,
    /// Confirmation tokens for profile deletes: token -> (key, issued).
    pending: Arc<Mutex<HashMap<String, (String, Instant)>>>,
}

impl UnibotServer {
    pub fn new(store: RuleStore) -> Self {
        Self {
            store,
            pending: Arc::default(),
        }
    }

    pub fn store(&self) -> &RuleStore {
        &self.store
    }

    fn known(&self, key: &str) -> Result<()> {
        ensure!(
            self.store.custom_profiles()?.iter().any(|p| p.key == key),
            "Unknown profile `{key}`. Call list_profiles for the keys."
        );
        Ok(())
    }

    fn load(&self, key: &str) -> Result<(RuleProfile, String)> {
        self.known(key)?;
        let (text, revision) = self.store.load_with_revision(key)?;
        let profile = match text {
            Some(text) => serde_json::from_str(&text)
                .with_context(|| format!("The saved {key} rule file is not valid"))?,
            None => serde_json::from_str(r#"{"name":""}"#)?,
        };
        Ok((profile, revision))
    }

    /// A saved snapshot's details and full-resolution pixels.
    fn snapshot(&self, key: &str, id: &str) -> Result<(SnapshotMeta, RgbaImage)> {
        self.known(key)?;
        let (meta, png) = self
            .store
            .snapshots(key)?
            .into_iter()
            .find(|(meta, _)| meta.id == id)
            .with_context(|| format!("No snapshot `{id}` for `{key}`. Call list_snapshots."))?;
        let image = image::open(&png)
            .with_context(|| format!("Cannot read snapshot `{id}`"))?
            .to_rgba8();
        Ok((meta, image))
    }

    fn edit(
        &self,
        key: &str,
        expected: &str,
        edit: impl FnOnce(&mut RuleProfile) -> Result<()>,
    ) -> Result<Value> {
        self.known(key)?;
        let saved = self.store.edit_rules(key, Some(expected), edit)?;
        Ok(self.with_live_note(key, saved))
    }

    fn panel(&self, request: Value) -> Result<Value> {
        link::request(self.store.root(), &request)
    }

    /// A write's result, saying so when the bot is running this profile
    /// right now (the engine picks the change up within a second).
    fn with_live_note(&self, key: &str, saved: SavedRules) -> Value {
        let mut value = json!(saved);
        let running = self.panel(json!({"op": "status"})).is_ok_and(|status| {
            status["running"] == true && status["profile"].as_str() == Some(key)
        });
        if running {
            value["live"] = json!("The bot is running this profile: the change is live now.");
        }
        value
    }
}

/// A tool's answer as compact JSON text, or its error as a tool error the
/// agent can read and act on.
fn reply<T: Serialize>(result: Result<T>) -> Result<CallToolResult, McpError> {
    Ok(match result {
        Ok(value) => CallToolResult::success(vec![ContentBlock::text(
            serde_json::to_string(&value).unwrap_or_else(|e| e.to_string()),
        )]),
        Err(error) => CallToolResult::error(vec![ContentBlock::text(format!("{error:#}"))]),
    })
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct KeyArgs {
    /// Profile key from list_profiles.
    pub key: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreateProfileArgs {
    pub title: String,
    /// The app that owns the window to click, as list_windows names it (e.g. "Safari").
    pub window_app: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProfileArgs {
    pub key: String,
    pub title: Option<String>,
    pub window_app: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeleteProfileArgs {
    pub key: String,
    /// Leave out to get a preview and a token; pass the token to delete.
    pub confirm: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SaveProfileArgs {
    pub key: String,
    /// The whole rule file. Replaces every screen and rule.
    pub profile: RuleProfile,
    pub expected_revision: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpsertRuleArgs {
    pub key: String,
    /// Replaces the rule with the same id, else is added.
    pub rule: Rule,
    /// Place the rule just before this rule id (order is priority). A new rule
    /// without it goes last; a replaced rule keeps its place.
    pub before: Option<String>,
    pub expected_revision: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpsertScreenArgs {
    pub key: String,
    /// Replaces the screen with the same id, else is added.
    pub screen: Screen,
    pub expected_revision: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeleteItemArgs {
    pub key: String,
    pub id: String,
    pub expected_revision: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EnableArgs {
    pub key: String,
    pub ids: Vec<String>,
    pub enabled: bool,
    pub expected_revision: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReorderArgs {
    pub key: String,
    /// Every rule id, in the new order (first = highest priority).
    pub ids: Vec<String>,
    pub expected_revision: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ValidateArgs {
    pub profile: RuleProfile,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RestoreArgs {
    pub key: String,
    /// Id from list_backups.
    pub backup_id: String,
    pub expected_revision: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GetSnapshotArgs {
    pub key: String,
    pub snapshot_id: String,
    /// Zoom into this area (window fractions) instead of the whole window.
    pub crop: Option<Rect>,
    /// Draw lines labelled in percent of the window (35 = 0.35), to read positions off.
    #[serde(default)]
    pub grid: bool,
    /// Draw the profile's checks: rule pixels as crosses and regions as boxes,
    /// numbered by rule position (1 = first); grey = disabled, white = screens.
    #[serde(default)]
    pub annotate: bool,
    /// Longest side of the picture in pixels (default 800). Smaller costs fewer tokens.
    pub max_size: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SampleArgs {
    pub key: String,
    pub snapshot_id: String,
    /// Window fractions to read.
    pub points: Vec<Point>,
    /// Also report each channel's range within this many frame pixels (0-20).
    #[serde(default)]
    pub radius: u32,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FindColourArgs {
    pub key: String,
    pub snapshot_id: String,
    pub rgb: [u8; 3],
    /// Per-channel tolerance, as in a region check (default 12).
    pub tolerance: Option<u8>,
    /// Search only this area (window fractions); default the whole window.
    pub rect: Option<Rect>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TestRulesArgs {
    pub key: String,
    /// Snapshots to test on (default: all, up to 20).
    pub snapshot_ids: Option<Vec<String>>,
    /// Only report these rules (all rules still decide which fires).
    pub rule_ids: Option<Vec<String>>,
    /// Test this rule file instead of the saved one, without saving it.
    pub draft_profile: Option<RuleProfile>,
    /// Include the check tree of passing rules too.
    #[serde(default)]
    pub verbose: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CaptureArgs {
    pub key: String,
    /// A name for the snapshot, e.g. "Shop open".
    pub name: Option<String>,
    /// Also return a small picture of it (costs tokens; get_snapshot can show it later).
    #[serde(default)]
    pub show: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DryRunArgs {
    pub key: String,
    /// How long to watch, 1 to 30 seconds (default 5).
    pub seconds: Option<u64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProfileSummary {
    key: String,
    title: String,
    window_app: String,
    rules: usize,
    enabled_rules: usize,
    screens: usize,
    revision: String,
}

/// Where a check refers to a screen, so deleting a screen in use is refused.
fn uses_screen(check: &unibot_rules::Check, id: &str) -> bool {
    use unibot_rules::Check;
    match check {
        Check::Screen { id: used } => used == id,
        Check::All(checks) | Check::Any(checks) => checks.iter().any(|c| uses_screen(c, id)),
        Check::Not(inner) => uses_screen(inner, id),
        Check::Template { .. } | Check::Pixel { .. } | Check::Region { .. } => false,
    }
}

#[tool_router]
impl UnibotServer {
    #[tool(
        description = "List profiles: key, title, window app, rule counts and revision.",
        annotations(read_only_hint = true)
    )]
    async fn list_profiles(&self) -> Result<CallToolResult, McpError> {
        reply((|| {
            let mut list = Vec::new();
            for p in self.store.custom_profiles()? {
                let (text, revision) = self.store.load_with_revision(&p.key)?;
                let profile = text.and_then(|t| serde_json::from_str::<RuleProfile>(&t).ok());
                let rules = profile.as_ref().map_or(&[][..], |p| &p.rules);
                list.push(ProfileSummary {
                    rules: rules.len(),
                    enabled_rules: rules.iter().filter(|r| r.enabled).count(),
                    screens: profile.as_ref().map_or(0, |p| p.screens.len()),
                    key: p.key,
                    title: p.title,
                    window_app: p.window_app,
                    revision,
                });
            }
            Ok(list)
        })())
    }

    #[tool(
        description = "A profile's whole rule file, its revision, and rules the bot skips (unfinished or invalid) with why.",
        annotations(read_only_hint = true)
    )]
    async fn get_profile(
        &self,
        Parameters(args): Parameters<KeyArgs>,
    ) -> Result<CallToolResult, McpError> {
        reply((|| {
            let (profile, revision) = self.load(&args.key)?;
            let skipped = profile.runnable().map(|(_, s)| s)?;
            Ok(json!({"profile": profile, "revision": revision, "skipped": skipped}))
        })())
    }

    #[tool(
        description = "JSON Schema of the rule file format, with a small example.",
        annotations(read_only_hint = true)
    )]
    async fn get_schema(&self) -> Result<CallToolResult, McpError> {
        reply(Ok(json!({
            "schema": schemars::schema_for!(RuleProfile),
            "example": serde_json::from_str::<Value>(EXAMPLE).unwrap_or_default(),
        })))
    }

    #[tool(description = "Make a profile with no rules. Returns its key.")]
    async fn create_profile(
        &self,
        Parameters(args): Parameters<CreateProfileArgs>,
    ) -> Result<CallToolResult, McpError> {
        reply((|| {
            let profile = self.store.create_profile(&args.title, &args.window_app)?;
            let revision = self.store.revision(&profile.key)?;
            Ok(json!({"key": profile.key, "revision": revision}))
        })())
    }

    #[tool(
        description = "Rename a profile or point it at another app's window. Its key and rules stay.",
        annotations(idempotent_hint = true)
    )]
    async fn update_profile(
        &self,
        Parameters(args): Parameters<UpdateProfileArgs>,
    ) -> Result<CallToolResult, McpError> {
        reply((|| {
            let current = self
                .store
                .custom_profiles()?
                .into_iter()
                .find(|p| p.key == args.key)
                .with_context(|| format!("Unknown profile `{}`", args.key))?;
            let title = args.title.unwrap_or(current.title);
            let app = args.window_app.unwrap_or(current.window_app);
            self.store.update_profile(&args.key, &title, &app)
        })())
    }

    #[tool(
        description = "Delete a profile in two steps: without confirm it returns what would go and a token; call again with confirm set to that token (valid 2 minutes). Files move to the trash.",
        annotations(destructive_hint = true)
    )]
    async fn delete_profile(
        &self,
        Parameters(args): Parameters<DeleteProfileArgs>,
    ) -> Result<CallToolResult, McpError> {
        reply((|| {
            let (profile, _) = self.load(&args.key)?;
            let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            pending.retain(|_, (_, at)| at.elapsed() < CONFIRM_FOR);
            match args.confirm {
                None => {
                    let token = format!(
                        "del-{:x}",
                        std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_nanos()
                            & 0xff_ffff_ffff
                    );
                    pending.insert(token.clone(), (args.key.clone(), Instant::now()));
                    let snapshots = self.store.snapshots(&args.key)?.len();
                    Ok(json!({
                        "wouldDelete": {"key": args.key, "rules": profile.rules.len(),
                            "screens": profile.screens.len(), "snapshots": snapshots},
                        "confirm": token,
                    }))
                }
                Some(token) => {
                    match pending.remove(&token) {
                        Some((key, _)) if key == args.key => {}
                        _ => bail!(
                            "That token is unknown, expired or for another profile. Call delete_profile without confirm first."
                        ),
                    }
                    drop(pending);
                    self.store.delete_profile(&args.key)?;
                    Ok(json!({"deleted": args.key}))
                }
            }
        })())
    }

    #[tool(
        description = "Replace a profile's whole rule file. Prefer upsert_rule and upsert_screen for small changes.",
        annotations(destructive_hint = true, idempotent_hint = true)
    )]
    async fn save_profile(
        &self,
        Parameters(args): Parameters<SaveProfileArgs>,
    ) -> Result<CallToolResult, McpError> {
        reply((|| {
            self.known(&args.key)?;
            let saved = self.store.save_rules(
                &args.key,
                &args.profile.to_json()?,
                Some(&args.expected_revision),
            )?;
            Ok(self.with_live_note(&args.key, saved))
        })())
    }

    #[tool(
        description = "Add a rule, or replace the rule with the same id. Returns the new revision and rules the bot skips.",
        annotations(idempotent_hint = true)
    )]
    async fn upsert_rule(
        &self,
        Parameters(args): Parameters<UpsertRuleArgs>,
    ) -> Result<CallToolResult, McpError> {
        reply(self.edit(&args.key, &args.expected_revision, |profile| {
            let rule = args.rule;
            let id = rule.id.clone();
            let existing = profile.rules.iter().position(|r| r.id == rule.id);
            if let Some(before) = &args.before {
                ensure!(
                    profile.rules.iter().any(|r| &r.id == before),
                    "No rule `{before}` to place it before"
                );
                if let Some(i) = existing {
                    profile.rules.remove(i);
                }
                let at = profile
                    .rules
                    .iter()
                    .position(|r| &r.id == before)
                    .unwrap_or(profile.rules.len());
                profile.rules.insert(at, rule);
            } else if let Some(i) = existing {
                profile.rules[i] = rule;
            } else {
                profile.rules.push(rule);
            }
            // Unlike the panel, which saves half-made rules as the user
            // works, an agent's rule must be complete and valid.
            let (runnable, skipped) = profile.runnable()?;
            ensure!(
                runnable.rules.iter().any(|r| r.id == id),
                "The rule cannot run: {}",
                skipped.join("; ")
            );
            Ok(())
        }))
    }

    #[tool(
        description = "Delete a rule. It stays in the backups.",
        annotations(destructive_hint = true)
    )]
    async fn delete_rule(
        &self,
        Parameters(args): Parameters<DeleteItemArgs>,
    ) -> Result<CallToolResult, McpError> {
        reply(self.edit(&args.key, &args.expected_revision, |profile| {
            let before = profile.rules.len();
            profile.rules.retain(|r| r.id != args.id);
            ensure!(profile.rules.len() < before, "No rule `{}`", args.id);
            Ok(())
        }))
    }

    #[tool(
        description = "Turn rules on or off without changing them.",
        annotations(idempotent_hint = true)
    )]
    async fn set_rules_enabled(
        &self,
        Parameters(args): Parameters<EnableArgs>,
    ) -> Result<CallToolResult, McpError> {
        reply(self.edit(&args.key, &args.expected_revision, |profile| {
            for id in &args.ids {
                let rule = profile
                    .rules
                    .iter_mut()
                    .find(|r| &r.id == id)
                    .with_context(|| format!("No rule `{id}`"))?;
                rule.enabled = args.enabled;
            }
            Ok(())
        }))
    }

    #[tool(
        description = "Put the rules in a new order (first = highest priority). List every rule id once.",
        annotations(idempotent_hint = true)
    )]
    async fn reorder_rules(
        &self,
        Parameters(args): Parameters<ReorderArgs>,
    ) -> Result<CallToolResult, McpError> {
        reply(self.edit(&args.key, &args.expected_revision, |profile| {
            let mut have: Vec<&str> = profile.rules.iter().map(|r| r.id.as_str()).collect();
            let mut want: Vec<&str> = args.ids.iter().map(String::as_str).collect();
            have.sort_unstable();
            want.sort_unstable();
            ensure!(have == want, "List every rule id exactly once");
            let mut rules = std::mem::take(&mut profile.rules);
            for id in &args.ids {
                let i = rules.iter().position(|r| &r.id == id).unwrap_or_default();
                profile.rules.push(rules.remove(i));
            }
            Ok(())
        }))
    }

    #[tool(
        description = "Add a screen (a named check that rules can require), or replace the one with the same id.",
        annotations(idempotent_hint = true)
    )]
    async fn upsert_screen(
        &self,
        Parameters(args): Parameters<UpsertScreenArgs>,
    ) -> Result<CallToolResult, McpError> {
        reply(self.edit(&args.key, &args.expected_revision, |profile| {
            let screen = args.screen;
            match profile.screens.iter_mut().find(|s| s.id == screen.id) {
                Some(slot) => *slot = screen,
                None => profile.screens.push(screen),
            }
            Ok(())
        }))
    }

    #[tool(
        description = "Delete a screen. Refused while a rule or screen still uses it.",
        annotations(destructive_hint = true)
    )]
    async fn delete_screen(
        &self,
        Parameters(args): Parameters<DeleteItemArgs>,
    ) -> Result<CallToolResult, McpError> {
        reply(self.edit(&args.key, &args.expected_revision, |profile| {
            let id = args.id.as_str();
            let users: Vec<&str> = profile
                .rules
                .iter()
                .filter(|r| {
                    r.screen.as_deref() == Some(id)
                        || uses_screen(&r.when, id)
                        || matches!(&r.then, unibot_rules::After::WaitUntil { check, .. } if uses_screen(check, id))
                })
                .map(|r| r.id.as_str())
                .chain(
                    profile
                        .screens
                        .iter()
                        .filter(|s| s.id != id && uses_screen(&s.check, id))
                        .map(|s| s.id.as_str()),
                )
                .collect();
            ensure!(
                users.is_empty(),
                "Screen `{id}` is still used by {}",
                users.join(", ")
            );
            let before = profile.screens.len();
            profile.screens.retain(|s| s.id != id);
            ensure!(profile.screens.len() < before, "No screen `{id}`");
            Ok(())
        }))
    }

    #[tool(
        description = "Check a rule file without saving it: errors, and rules the bot would skip with why.",
        annotations(read_only_hint = true)
    )]
    async fn validate_profile(
        &self,
        Parameters(args): Parameters<ValidateArgs>,
    ) -> Result<CallToolResult, McpError> {
        reply(Ok(match args.profile.runnable() {
            Ok((_, skipped)) => json!({"valid": true, "skipped": skipped}),
            Err(error) => json!({"valid": false, "error": format!("{error:#}")}),
        }))
    }

    #[tool(
        description = "A profile's backups, newest first: one is taken before every change.",
        annotations(read_only_hint = true)
    )]
    async fn list_backups(
        &self,
        Parameters(args): Parameters<KeyArgs>,
    ) -> Result<CallToolResult, McpError> {
        reply((|| {
            self.known(&args.key)?;
            self.store.backups(&args.key)
        })())
    }

    #[tool(
        description = "Put a backup back as the profile's rules. The rules it replaces are backed up too.",
        annotations(destructive_hint = true)
    )]
    async fn restore_backup(
        &self,
        Parameters(args): Parameters<RestoreArgs>,
    ) -> Result<CallToolResult, McpError> {
        reply((|| {
            self.known(&args.key)?;
            let saved = self.store.restore_backup(
                &args.key,
                &args.backup_id,
                Some(&args.expected_revision),
            )?;
            Ok(self.with_live_note(&args.key, saved))
        })())
    }

    #[tool(
        description = "A profile's saved window snapshots (captures), oldest first. Width and height are window points; the PNG may be 2x on Retina.",
        annotations(read_only_hint = true)
    )]
    async fn list_snapshots(
        &self,
        Parameters(args): Parameters<KeyArgs>,
    ) -> Result<CallToolResult, McpError> {
        reply((|| {
            self.known(&args.key)?;
            Ok(self
                .store
                .snapshots(&args.key)?
                .into_iter()
                .map(|(meta, _)| meta)
                .collect::<Vec<_>>())
        })())
    }

    #[tool(
        description = "Look at a snapshot: a picture, optionally cropped, with a percent grid and the profile's checks drawn on. Read exact colours with sample_pixels, not from the picture.",
        annotations(read_only_hint = true)
    )]
    async fn get_snapshot(
        &self,
        Parameters(args): Parameters<GetSnapshotArgs>,
    ) -> Result<CallToolResult, McpError> {
        use base64::Engine;
        let result = (|| {
            let (meta, frame) = self.snapshot(&args.key, &args.snapshot_id)?;
            let mut view = View::new(&frame, args.crop, args.max_size.unwrap_or(DEFAULT_MAX_SIZE))?;
            let mut legend = Vec::new();
            if args.annotate {
                let (profile, _) = self.load(&args.key)?;
                view.draw_checks(&profile);
                legend = profile
                    .rules
                    .iter()
                    .enumerate()
                    .map(|(i, r)| format!("{}={}", i + 1, r.id))
                    .collect();
            }
            if args.grid {
                view.draw_grid();
            }
            let info = json!({
                "snapshot": meta,
                "crop": view.crop,
                "picture": [view.image.width(), view.image.height()],
                "rules": legend,
            });
            let png = base64::engine::general_purpose::STANDARD.encode(view.png()?);
            Ok(CallToolResult::success(vec![
                ContentBlock::text(info.to_string()),
                ContentBlock::image(png, "image/png"),
            ]))
        })();
        match result {
            Ok(done) => Ok(done),
            Err(error) => reply::<()>(Err(error)),
        }
    }

    #[tool(
        description = "Exact colours at points of a snapshot, read the way the engine reads them, with the colour range around each point when radius is set.",
        annotations(read_only_hint = true)
    )]
    async fn sample_pixels(
        &self,
        Parameters(args): Parameters<SampleArgs>,
    ) -> Result<CallToolResult, McpError> {
        reply((|| {
            ensure!(args.points.len() <= 50, "At most 50 points at a time");
            let (_, frame) = self.snapshot(&args.key, &args.snapshot_id)?;
            args.points
                .iter()
                .map(|p| sample(&frame, *p, args.radius))
                .collect::<Result<Vec<_>>>()
        })())
    }

    #[tool(
        description = "Find a colour in a snapshot the way a region check does: matching pixel count, their bounds and centre (window fractions), or the nearest colour when none match. Use it to set a region's rect and minPixels.",
        annotations(read_only_hint = true)
    )]
    async fn find_colour(
        &self,
        Parameters(args): Parameters<FindColourArgs>,
    ) -> Result<CallToolResult, McpError> {
        reply((|| {
            let (_, frame) = self.snapshot(&args.key, &args.snapshot_id)?;
            if let Some(rect) = args.rect {
                rect.validate()?;
            }
            Ok(unibot_rules::find_colour(
                &frame,
                args.rgb,
                args.tolerance.unwrap_or(12),
                args.rect,
            ))
        })())
    }

    #[tool(
        description = "Test rules on saved snapshots without clicking: per snapshot, the screens showing, which rule would fire first and where, and for each rule that misses why (colour seen vs wanted, pixels matched vs needed). Pass draftProfile to test an edit before saving it.",
        annotations(read_only_hint = true)
    )]
    async fn test_rules(
        &self,
        Parameters(args): Parameters<TestRulesArgs>,
    ) -> Result<CallToolResult, McpError> {
        reply((|| {
            let profile = match args.draft_profile {
                Some(draft) => draft,
                None => self.load(&args.key)?.0,
            };
            self.known(&args.key)?;
            let all = self.store.snapshots(&args.key)?;
            let ids: Vec<String> = match args.snapshot_ids {
                Some(ids) => ids,
                None => all
                    .iter()
                    .rev()
                    .take(20)
                    .rev()
                    .map(|(m, _)| m.id.clone())
                    .collect(),
            };
            ensure!(
                !ids.is_empty(),
                "No snapshots yet. Capture the window first."
            );
            ensure!(ids.len() <= 20, "At most 20 snapshots at a time");
            let mut results = Vec::new();
            for id in &ids {
                let (meta, frame) = self.snapshot(&args.key, id)?;
                let test = unibot_rules::test_frame(
                    &frame,
                    &profile,
                    args.rule_ids.as_deref(),
                    args.verbose,
                )?;
                results.push(json!({"snapshot": meta.id, "name": meta.name, "result": test}));
            }
            Ok(results)
        })())
    }

    #[tool(
        description = "Capture the profile's game window now, through the open Unibot app, and save it as a snapshot. Never clicks.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn capture_window(
        &self,
        Parameters(args): Parameters<CaptureArgs>,
    ) -> Result<CallToolResult, McpError> {
        use base64::Engine;
        let result = (|| {
            self.known(&args.key)?;
            let meta: SnapshotMeta = serde_json::from_value(
                self.panel(json!({"op": "capture", "key": args.key, "name": args.name}))?,
            )?;
            let mut content = vec![ContentBlock::text(json!(meta).to_string())];
            if args.show {
                let (_, frame) = self.snapshot(&args.key, &meta.id)?;
                let view = View::new(&frame, None, 512)?;
                content.push(ContentBlock::image(
                    base64::engine::general_purpose::STANDARD.encode(view.png()?),
                    "image/png",
                ));
            }
            Ok(CallToolResult::success(content))
        })();
        match result {
            Ok(done) => Ok(done),
            Err(error) => reply::<()>(Err(error)),
        }
    }

    #[tool(
        description = "The open Unibot app's state: running or paused, the selected profile, clicks per rule, the last activity and whether it looks stuck.",
        annotations(read_only_hint = true)
    )]
    async fn bot_status(&self) -> Result<CallToolResult, McpError> {
        reply(self.panel(json!({"op": "status"})))
    }

    #[tool(
        description = "Apps with a visible window, for a profile's windowApp.",
        annotations(read_only_hint = true)
    )]
    async fn list_windows(&self) -> Result<CallToolResult, McpError> {
        reply(self.panel(json!({"op": "windows"})))
    }

    #[tool(
        description = "Run the saved rules on the live window for a few seconds without clicking: what the bot would do, frame by frame (changes only). Refused while the bot runs.",
        annotations(read_only_hint = true)
    )]
    async fn dry_run_live(
        &self,
        Parameters(args): Parameters<DryRunArgs>,
    ) -> Result<CallToolResult, McpError> {
        reply((|| {
            self.known(&args.key)?;
            let seconds = args.seconds.unwrap_or(5).clamp(1, 30);
            self.panel(json!({"op": "dry_run", "key": args.key, "seconds": seconds}))
        })())
    }
}

#[tool_handler]
impl ServerHandler for UnibotServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("unibot", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }
}

/// A minimal profile shown by get_schema.
const EXAMPLE: &str = r#"{
  "name": "Example",
  "referenceSize": [390, 690],
  "screens": [
    {"id": "home", "name": "Home screen",
     "check": {"pixel": {"point": {"x": 0.09, "y": 0.95}, "rgb": [200, 84, 15], "tolerance": 12}}}
  ],
  "rules": [
    {"id": "collect", "name": "Collect reward", "enabled": true, "screen": "home",
     "when": {"all": [{"region": {"rect": {"x": 0.6, "y": 0.1, "width": 0.3, "height": 0.1},
                                  "rgb": [80, 200, 60], "tolerance": 12, "minPixels": 20, "id": "gem"}}]},
     "do": {"click": {"target": {"found": {"offset": {"x": 0, "y": 0}, "from": "gem"}}}},
     "then": {"wait": {"ms": 500}}, "cooldownMs": 2000},
    {"id": "close", "name": "Close popup", "enabled": true,
     "when": {"all": [{"pixel": {"point": {"x": 0.9, "y": 0.1}, "rgb": [255, 255, 255]}}]},
     "do": {"click": {"target": {"fixed": {"x": 0.9, "y": 0.1}}}}}
  ]
}"#;
