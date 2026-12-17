//! The panel's side of the link to `unibot mcp`: window captures, the bot's
//! state and dry runs, which need this app's Screen Recording permission or
//! its live state. Nothing here clicks.
use crate::{cli::PanelGame, control::RunControl, custom, window::game_window};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use unibot_core::{GameModule, Observation};
use unibot_platform::{Desktop, autoreleasepool};
use unibot_rules::{RuleEngine, RuleStore, SnapshotMeta, runnable};

/// Start answering AI clients. Failing to start only means `unibot mcp`
/// cannot capture or see the bot's state; editing rules still works.
pub fn start(control: Arc<RunControl>) {
    let result = RuleStore::default_location().and_then(|store| {
        let root = store.root().to_path_buf();
        unibot_mcp::link::serve(&root, move |request| handle(&store, &control, request))
    });
    if let Err(error) = result {
        eprintln!("AI clients cannot reach the panel: {error:#}");
    }
}

fn profile(store: &RuleStore, request: &Value) -> Result<PanelGame> {
    custom::refresh_if_changed(store);
    let key = request["key"].as_str().context("No profile key")?;
    PanelGame::from_key(key).with_context(|| format!("Unknown profile `{key}`"))
}

fn handle(store: &RuleStore, control: &RunControl, request: &Value) -> Result<Value> {
    match request["op"].as_str() {
        Some("status") => Ok(status(control)),
        Some("windows") => Ok(json!(autoreleasepool(crate::window::window_apps)?)),
        Some("capture") => {
            let game = profile(store, request)?;
            let (meta, _) = capture_snapshot(store, game, request["name"].as_str())?;
            Ok(json!(meta))
        }
        Some("dry_run") => {
            let game = profile(store, request)?;
            let seconds = request["seconds"].as_u64().unwrap_or(5).clamp(1, 30);
            dry_run(store, control, game, Duration::from_secs(seconds))
        }
        _ => bail!("Unknown request"),
    }
}

fn status(control: &RunControl) -> Value {
    let snapshot = control.snapshot();
    let mut activity = control.activity_summary();
    activity.log.truncate(20);
    json!({
        "running": snapshot.running,
        "profile": snapshot.profile.key(),
        "title": snapshot.profile.title(),
        "detail": snapshot.detail,
        "runSeconds": control.elapsed().as_secs(),
        "activity": activity,
    })
}

/// Screenshot only the profile's game window (even if covered) and keep it
/// as a snapshot, like the Rules tab's Capture button.
pub fn capture_snapshot(
    store: &RuleStore,
    game: PanelGame,
    name: Option<&str>,
) -> Result<(SnapshotMeta, PathBuf)> {
    autoreleasepool(|| {
        let window = game_window(game)?;
        let capture = Desktop::capture(window.id)?;
        let geometry = capture.window.geometry;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        let id = format!("snap-{}", now.as_millis());
        let name = match name.map(str::trim).filter(|n| !n.is_empty()) {
            Some(name) => name.chars().take(60).collect(),
            None => {
                let count = store.snapshots(game.key()).map(|l| l.len()).unwrap_or(0);
                format!("Capture {}", count + 1)
            }
        };
        let meta = store.save_snapshot(
            game.key(),
            &capture.image,
            geometry.width,
            geometry.height,
            &id,
            &name,
        )?;
        let png = store
            .root()
            .join("snapshots")
            .join(game.key())
            .join(format!("{id}.png"));
        Ok((meta, png))
    })
}

/// Run the saved rules on live frames without clicking. Each would-be click
/// starts its rule's cooldown and "then" wait as if it had clicked, so the
/// log reads like a real run. Only changes are logged.
fn dry_run(
    store: &RuleStore,
    control: &RunControl,
    game: PanelGame,
    length: Duration,
) -> Result<Value> {
    ensure!(
        !control.snapshot().running,
        "The bot is running. Pause it in Unibot first, or read bot_status instead."
    );
    let (profile, skipped) = runnable(store, game.key())?;
    let mut engine = RuleEngine::new(profile)?;
    let window = autoreleasepool(|| game_window(game))?;
    let start = Instant::now();
    let mut frames = 0u32;
    let mut log = Vec::new();
    let mut last = String::new();
    let mut clicks: BTreeMap<String, u32> = BTreeMap::new();
    while start.elapsed() < length {
        let capture = autoreleasepool(|| Desktop::capture(window.id))?;
        let elapsed = start.elapsed();
        let decision = engine.decide(&Observation {
            frame: &capture.image,
            text: &[],
            elapsed,
        });
        frames += 1;
        let line = match &decision.action {
            Some(action) => format!("click {} {:?}", action.id, action.target),
            None => decision.status.clone(),
        };
        if line != last && log.len() < 100 {
            log.push(json!({
                "ms": elapsed.as_millis() as u64,
                "status": decision.status,
                "click": decision.action.as_ref().map(|a| json!({"rule": a.id, "at": a.target})),
            }));
            last = line;
        }
        if let Some(action) = &decision.action {
            *clicks.entry(action.id.clone()).or_default() += 1;
            engine.action_completed(action, elapsed);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(json!({
        "seconds": length.as_secs(),
        "frames": frames,
        "wouldClick": clicks,
        "skipped": skipped,
        "log": log,
    }))
}
