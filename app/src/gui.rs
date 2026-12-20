use crate::{
    cli::{PanelGame, WatchArgs},
    control::RunControl,
    custom, hotkey, identity, watch,
    window::window_apps,
};
use anyhow::{Context, Result};
use serde::Serialize;
use std::fs;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};
#[cfg(target_os = "macos")]
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{Manager, RunEvent, State, WindowEvent};
use unibot_core::ActivitySummary;
use unibot_platform::{accessibility_allowed, screen_recording_allowed};
#[cfg(target_os = "macos")]
use unibot_platform::{request_accessibility, request_screen_recording};
use unibot_rules::{
    LiveRules, PanelSettings, RuleStore, SavedRules, SnapshotMeta, StaleRevision, rules_status,
    start_profile,
};
/// The profile picked last time, from `settings.json` beside the profiles
/// (or, once, from the old macOS preferences key).
fn saved_profile_key() -> Option<String> {
    let saved = store().ok().and_then(|store| store.settings().last_profile);
    saved.or_else(legacy_profile_key)
}

#[cfg(target_os = "macos")]
fn legacy_profile_key() -> Option<String> {
    use objc2_foundation::{NSString, NSUserDefaults};
    /// Where builds before `settings.json` remembered the last profile.
    const LEGACY_PROFILE_DEFAULTS_KEY: &str = "UnibotProfile";
    let defaults = NSUserDefaults::standardUserDefaults();
    let key = defaults.stringForKey(&NSString::from_str(LEGACY_PROFILE_DEFAULTS_KEY))?;
    Some(key.to_string())
}

/// Builds before `settings.json` only ever ran on macOS.
#[cfg(not(target_os = "macos"))]
fn legacy_profile_key() -> Option<String> {
    None
}

/// Remember the selected profile so the next launch opens on it.
fn save_profile(game: PanelGame) {
    let saved = store().and_then(|store| {
        store
            .save_last_profile(Some(game.key()))
            .map_err(|error| format!("{error:#}"))
    });
    if let Err(error) = saved {
        eprintln!("Cannot remember the selected profile: {error}");
    }
}

/// The profile to open on launch: `--profile`, else the last one selected,
/// else the first. A deleted profile falls back to the first one.
fn launch_profile(requested: Option<&str>, saved: Option<&str>) -> PanelGame {
    let keys: Vec<&'static str> = PanelGame::all().iter().map(|game| game.key()).collect();
    start_profile(requested, saved, &keys)
        .and_then(PanelGame::from_key)
        .unwrap_or_default()
}

#[cfg(target_os = "macos")]
fn enter_app_bundle() -> Result<()> {
    use std::{os::unix::process::CommandExt, process::Command};
    let executable = std::env::current_exe().context("Cannot locate Unibot executable")?;
    let directory = executable
        .parent()
        .context("Unibot executable has no directory")?;
    if directory.file_name().is_some_and(|name| name == "MacOS")
        && directory
            .parent()
            .and_then(|path| path.file_name())
            .is_some_and(|name| name == "Contents")
    {
        return Ok(());
    }
    // A proper bundle gives an unbundled Cargo executable a stable native app
    // identity. Replace this process (same PID/stdout), so IDE Stop still owns
    // the GUI and worker; never launch an orphaned child application.
    // Every profile shares one app identity, so macOS permissions and the
    // panel layout apply whichever game is selected. Dev builds are
    // "Unibot Dev.app" with their own identifier (see `identity`).
    let app = directory.join(format!("{}.app", identity::NAME));
    let bundled = app.join("Contents/MacOS/unibot");
    if !identity::RELEASE
        && let Some(cert) = option_env!("UNIBOT_DEV_CERT")
    {
        install_signed_dev(&executable, &app, cert)?;
    } else {
        let contents = app.join("Contents");
        prepare_bundle(&contents)?;
        let binaries = contents.join("MacOS");
        let staging = binaries.join(format!(".unibot-{}.tmp", std::process::id()));
        fs::copy(&executable, &staging).context("Cannot prepare control-panel executable")?;
        fs::rename(&staging, &bundled).context("Cannot update control-panel executable")?;
    }
    let error = Command::new(&bundled)
        .args(std::env::args_os().skip(1))
        .exec();
    Err(error).context("Cannot start Unibot.app")
}

#[cfg(target_os = "macos")]
fn prepare_bundle(contents: &std::path::Path) -> Result<()> {
    fs::create_dir_all(contents.join("MacOS"))?;
    fs::create_dir_all(contents.join("Resources"))?;
    fs::write(contents.join("Resources/icon.icns"), identity::BUNDLE_ICON)?;
    fs::write(contents.join("Info.plist"), identity::info_plist())?;
    Ok(())
}

/// Sign a complete sibling bundle before swapping it into place. A missing
/// key or cancelled Keychain prompt must leave the last signed build usable.
#[cfg(target_os = "macos")]
fn install_signed_dev(
    executable: &std::path::Path,
    app: &std::path::Path,
    cert: &str,
) -> Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    use std::process::Command;

    let stage = app.with_file_name(format!(".unibot-{}.app", std::process::id()));
    fs::create_dir(&stage).context("Cannot stage Unibot Dev")?;
    let result = (|| -> Result<()> {
        let contents = stage.join("Contents");
        prepare_bundle(&contents)?;
        fs::copy(executable, contents.join("MacOS/unibot"))?;
        for args in [
            &["--force", "--sign", cert, "--timestamp=none"][..],
            &["--verify", "--strict"][..],
        ] {
            let output = Command::new("/usr/bin/codesign")
                .args(args)
                .arg(&stage)
                .output()
                .context("Cannot run macOS codesign")?;
            anyhow::ensure!(
                output.status.success(),
                "Cannot sign or verify Unibot Dev. Check .tools/unibot-dev-signing and Keychain. {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        if app.try_exists()? {
            anyhow::ensure!(
                app.join("Contents/MacOS/unibot").is_file(),
                "Unexpected bundle at {}",
                app.display()
            );
            renameat_with(CWD, &stage, CWD, app, RenameFlags::EXCHANGE)
                .context("Cannot replace Unibot Dev")?;
        } else {
            fs::rename(&stage, app)?;
        }
        Ok(())
    })();
    // After an exchange this is the previous generated bundle.
    if stage.exists() {
        fs::remove_dir_all(&stage).context("Cannot clean up the Unibot Dev staging bundle")?;
    }
    result
}

/// Windows needs no bundle: the executable carries its own icon and name.
#[cfg(not(target_os = "macos"))]
fn enter_app_bundle() -> Result<()> {
    Ok(())
}

/// Everything the React panel needs to draw one frame, polled every 100 ms.
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct PanelView {
    /// "Unibot", or "Unibot Dev" for a local build.
    app_name: &'static str,
    profiles: Vec<ProfileView>,
    profile: &'static str,
    preview: bool,
    show_click_indicators: bool,
    state: RunState,
    detail: String,
    run_seconds: u64,
    can_run: bool,
    can_pause: bool,
    can_switch: bool,
    permissions: PermissionsView,
    activity: ActivitySummary,
}

/// macOS permissions the selected profile needs, read live so the panel can
/// tell the user what to switch on instead of failing quietly on Run.
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct PermissionsView {
    screen_recording: bool,
    accessibility: bool,
    /// Live clicks need Accessibility; Preview never clicks.
    accessibility_needed: bool,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct ProfileView {
    key: &'static str,
    title: &'static str,
    subtitle: &'static str,
    window_app: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum RunState {
    Paused,
    Running,
    Stopping,
}

/// Shared between Tauri commands (any thread) and the native workers.
struct PanelState {
    control: Arc<RunControl>,
    finished: Arc<AtomicBool>,
    preview: bool,
}

impl PanelState {
    fn view(&self) -> PanelView {
        let control = &self.control;
        let stopped = control.is_stopped();
        let finished = self.finished.load(Ordering::Acquire);
        let snapshot = control.snapshot();
        let game = snapshot.profile;
        let idle = !stopped && !finished;
        PanelView {
            app_name: identity::NAME,
            profiles: PanelGame::all()
                .into_iter()
                .map(|option| ProfileView {
                    key: option.key(),
                    title: option.title(),
                    subtitle: option.subtitle(),
                    window_app: option.window_app(),
                })
                .collect(),
            profile: game.key(),
            preview: self.preview,
            show_click_indicators: snapshot.show_click_indicators,
            state: if stopped {
                RunState::Stopping
            } else if snapshot.running {
                RunState::Running
            } else {
                RunState::Paused
            },
            detail: if stopped {
                "Stopping the bot…".into()
            } else {
                snapshot.detail
            },
            run_seconds: control.elapsed().as_secs(),
            can_run: !snapshot.running && idle && game != PanelGame::None,
            can_pause: snapshot.running && idle,
            // A profile can only change while paused, so a running game can
            // never be swapped for another underneath its clicks.
            can_switch: !snapshot.running && idle,
            activity: control.activity_summary(),
            permissions: PermissionsView {
                screen_recording: screen_recording_allowed(),
                accessibility: accessibility_allowed(),
                accessibility_needed: !self.preview,
            },
        }
    }
}

#[tauri::command]
fn panel_view(state: State<'_, PanelState>) -> PanelView {
    if let Ok(store) = RuleStore::default_location() {
        custom::refresh_if_changed(&store);
    }
    state.view()
}

#[tauri::command]
fn set_click_indicators(state: State<'_, PanelState>, enabled: bool) -> Result<(), String> {
    store()?
        .update_settings(|s| s.show_click_indicators = Some(enabled))
        .map_err(|error| format!("{error:#}"))?;
    state.control.set_click_indicators(enabled);
    Ok(())
}

#[tauri::command]
fn run_bot(state: State<'_, PanelState>) {
    if state.control.profile() != PanelGame::None {
        state.control.resume();
    }
}

#[tauri::command]
fn pause_bot(state: State<'_, PanelState>) {
    state.control.pause_because("Pause pressed");
}

/// Returns false when refused (running, stopping or unknown profile).
#[tauri::command]
fn select_profile(state: State<'_, PanelState>, key: String) -> bool {
    let Some(game) = PanelGame::from_key(&key) else {
        return false;
    };
    let selected = state.control.select(game);
    if selected {
        save_profile(game);
    }
    selected
}

/// Puts Unibot in the permission's list (with macOS's own prompt) and opens
/// that exact System Settings page, so the user only has to flip the switch.
#[cfg(target_os = "macos")]
#[tauri::command]
fn open_permission(kind: String) -> Result<(), String> {
    let pane = match kind.as_str() {
        "accessibility" => {
            request_accessibility();
            "Privacy_Accessibility"
        }
        "screen-recording" => {
            request_screen_recording();
            "Privacy_ScreenCapture"
        }
        _ => return Err(format!("Unknown permission `{kind}`")),
    };
    std::process::Command::new("open")
        .arg(format!(
            "x-apple.systempreferences:com.apple.preference.security?{pane}"
        ))
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("Cannot open System Settings: {error}"))
}

/// Windows asks for no capture or input permission, so the panel never
/// shows a permission card there.
#[cfg(not(target_os = "macos"))]
#[tauri::command]
fn open_permission(kind: String) -> Result<(), String> {
    match kind.as_str() {
        "accessibility" | "screen-recording" => Ok(()),
        _ => Err(format!("Unknown permission `{kind}`")),
    }
}

/// Restart Unibot so a new Screen Recording grant takes effect.
#[tauri::command]
fn relaunch(app: tauri::AppHandle, state: State<'_, PanelState>) -> Result<(), String> {
    if state.control.snapshot().running {
        return Err("Pause the bot before restarting Unibot.".into());
    }
    state.control.stop();
    {
        use tauri_plugin_window_state::{AppHandleExt, StateFlags};
        let _ = app.save_window_state(StateFlags::all());
    }
    app.restart()
}

/// Runs slow work (window lists, screenshots, file I/O) on a background thread.
/// Sync Tauri commands run on the main thread, so the panel could not redraw
/// until they finished and looked frozen.
async fn off_main<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| format!("Background task failed: {error}"))?
}

/// Apps with a visible window, for the New profile window picker.
#[tauri::command]
async fn list_windows() -> Result<Vec<String>, String> {
    off_main(|| unibot_platform::autoreleasepool(window_apps).map_err(|error| format!("{error:#}")))
        .await
}

/// Make a colour-rule profile and select it (when paused). Returns its key.
#[tauri::command]
fn create_profile(
    state: State<'_, PanelState>,
    title: String,
    window_app: String,
) -> Result<String, String> {
    let key = custom::create(&store()?, &title, &window_app).map_err(|e| format!("{e:#}"))?;
    if let Some(game) = PanelGame::from_key(key)
        && state.control.select(game)
    {
        save_profile(game);
    }
    Ok(key.into())
}

#[tauri::command]
fn update_profile(
    state: State<'_, PanelState>,
    key: String,
    title: String,
    window_app: String,
) -> Result<(), String> {
    let game = panel_game(&key)?;
    if state.control.profile() == game && state.control.snapshot().running {
        return Err("Pause the bot before editing its profile.".into());
    }
    custom::update(&store()?, &key, &title, &window_app).map_err(|e| format!("{e:#}"))?;
    if state.control.profile() == game {
        // Refresh the ready message with the new name or window.
        state.control.fail(game.ready_message());
    }
    Ok(())
}

/// Delete a profile with its rules and snapshots.
#[tauri::command]
fn delete_profile(state: State<'_, PanelState>, key: String) -> Result<(), String> {
    let game = panel_game(&key)?;
    let selected = state.control.profile() == game;
    if selected {
        let next = PanelGame::all()
            .into_iter()
            .find(|other| *other != game)
            .unwrap_or_default();
        if !state.control.select(next) {
            return Err("Pause the bot before deleting its profile.".into());
        }
        save_profile(next);
    }
    custom::delete(&store()?, &key).map_err(|e| format!("{e:#}"))
}

fn panel_game(key: &str) -> Result<PanelGame, String> {
    PanelGame::from_key(key).ok_or_else(|| format!("Unknown profile `{key}`"))
}

fn store() -> Result<RuleStore, String> {
    RuleStore::default_location().map_err(|error| format!("{error:#}"))
}

/// A rule file and the revision it was read at.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RulesText {
    json: String,
    revision: String,
}

/// Import through the same legacy conversion as the engine and MCP.
#[tauri::command]
fn rules_normalize(json: String) -> Result<String, String> {
    let profile: unibot_rules::RuleProfile =
        serde_json::from_str(&json).map_err(|e| e.to_string())?;
    profile.to_json().map_err(|e| e.to_string())
}

/// The profile's saved rule file, or an empty one.
#[tauri::command]
async fn rules_load(key: String) -> Result<RulesText, String> {
    off_main(move || {
        let game = panel_game(&key)?;
        let (text, revision) = store()?
            .load_with_revision(game.key())
            .map_err(|error| format!("{error:#}"))?;
        Ok(RulesText {
            json: rules_normalize(text.unwrap_or_else(|| game.starter_rules()))?,
            revision,
        })
    })
    .await
}

/// The rule file's current revision, polled by the Rules tab so it notices
/// changes made outside it (an AI client, or the file edited by hand).
#[tauri::command]
async fn rules_revision(key: String) -> Result<String, String> {
    off_main(move || {
        let game = panel_game(&key)?;
        store()?
            .revision(game.key())
            .map_err(|error| format!("{error:#}"))
    })
    .await
}

/// Saves the Rules tab's profile unless the file changed since
/// `expected_revision` (then the error starts with `stale:`). Returns the new
/// revision and the rules the bot will skip.
#[tauri::command]
async fn rules_save(
    key: String,
    json: String,
    expected_revision: Option<String>,
) -> Result<SavedRules, String> {
    off_main(move || {
        let game = panel_game(&key)?;
        store()?
            .save_rules(game.key(), &json, expected_revision.as_deref())
            .map_err(|error| match error.downcast_ref::<StaleRevision>() {
                Some(stale) => format!("stale: {stale}"),
                None => format!("{error:#}"),
            })
    })
    .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SnapshotView {
    id: String,
    name: String,
    width: u32,
    height: u32,
    /// The full-resolution PNG as a data URL.
    url: String,
}

fn snapshot_view(meta: SnapshotMeta, png: &std::path::Path) -> Result<SnapshotView, String> {
    use base64::Engine;
    let bytes = fs::read(png).map_err(|error| error.to_string())?;
    Ok(SnapshotView {
        id: meta.id,
        name: meta.name,
        width: meta.width,
        height: meta.height,
        url: format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        ),
    })
}

#[tauri::command]
async fn snapshot_list(key: String) -> Result<Vec<SnapshotView>, String> {
    off_main(move || {
        let game = panel_game(&key)?;
        store()?
            .snapshots(game.key())
            .map_err(|error| format!("{error:#}"))?
            .into_iter()
            .map(|(meta, png)| snapshot_view(meta, &png))
            .collect()
    })
    .await
}

/// Screenshot only the profile's game window (even if covered) and keep it.
#[tauri::command]
async fn snapshot_capture(key: String) -> Result<SnapshotView, String> {
    off_main(move || {
        let game = panel_game(&key)?;
        let (meta, png) = crate::link::capture_snapshot(&store()?, game, None)
            .map_err(|error| format!("{error:#}"))?;
        snapshot_view(meta, &png)
    })
    .await
}

#[tauri::command]
async fn snapshot_delete(key: String, id: String) -> Result<(), String> {
    off_main(move || {
        let game = panel_game(&key)?;
        store()?
            .delete_snapshot(game.key(), &id)
            .map_err(|error| format!("{error:#}"))
    })
    .await
}

/// How to connect each AI client to `unibot mcp`.
#[tauri::command]
async fn ai_setup() -> Result<crate::connect_ai::AiSetup, String> {
    off_main(|| crate::connect_ai::setup().map_err(|error| format!("{error:#}"))).await
}

/// Panel choices kept between launches (last tab, snapshot per profile).
#[tauri::command]
fn panel_settings() -> Result<PanelSettings, String> {
    Ok(store()?.settings())
}

#[tauri::command]
fn save_tab(tab: String) -> Result<(), String> {
    store()?
        .save_last_tab(&tab)
        .map_err(|error| format!("{error:#}"))
}

/// Remember the snapshot shown in a profile's Rules tab (`None` forgets it).
#[tauri::command]
fn save_snapshot_choice(key: String, id: Option<String>) -> Result<(), String> {
    let game = panel_game(&key)?;
    store()?
        .save_snapshot_choice(game.key(), id.as_deref())
        .map_err(|error| format!("{error:#}"))
}

/// The window-state plugin only writes the panel's size and position on a
/// clean exit, so a restart, Ctrl-C or killed process forgot them. Write
/// them shortly after the user stops moving or resizing the window.
fn save_window_soon(app: &tauri::AppHandle) {
    use std::sync::atomic::AtomicU64;
    use tauri_plugin_window_state::{AppHandleExt, StateFlags};
    static LATEST: AtomicU64 = AtomicU64::new(0);
    let mine = LATEST.fetch_add(1, Ordering::AcqRel) + 1;
    let app = app.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(500));
        if LATEST.load(Ordering::Acquire) == mine {
            let _ = app.save_window_state(StateFlags::all());
        }
    });
}

#[cfg(target_os = "macos")]
fn app_menu(app: &tauri::AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let quit = MenuItem::with_id(
        app,
        "quit",
        format!("Quit {}", identity::NAME),
        true,
        Some("CmdOrCtrl+Q"),
    )?;
    Menu::with_items(
        app,
        &[
            &Submenu::with_items(
                app,
                identity::NAME,
                true,
                &[
                    &PredefinedMenuItem::hide(app, None)?,
                    &PredefinedMenuItem::separator(app)?,
                    &quit,
                ],
            )?,
            &Submenu::with_items(
                app,
                "Edit",
                true,
                &[
                    &PredefinedMenuItem::copy(app, None)?,
                    &PredefinedMenuItem::select_all(app, None)?,
                ],
            )?,
            &Submenu::with_items(
                app,
                "Window",
                true,
                &[&PredefinedMenuItem::minimize(app, None)?],
            )?,
        ],
    )
}

/// Sleep between animations and keep at most one redraw on the main queue.
/// Even if the UI stalls the next frame uses the current run and wall time.
fn start_indicators(app: tauri::AppHandle, control: Arc<RunControl>) {
    thread::spawn(move || {
        let (done, drawn) = std::sync::mpsc::channel();
        while control.wait_for_ripple() {
            loop {
                let control = Arc::clone(&control);
                let done = done.clone();
                if app
                    .run_on_main_thread(move || {
                        let frame = control.ripple_frame(std::time::Instant::now());
                        unibot_platform::draw_ripple(frame);
                        let _ = done.send(frame.is_some());
                    })
                    .is_err()
                {
                    return;
                }
                if drawn.recv() != Ok(true) {
                    break;
                }
                thread::sleep(Duration::from_millis(16));
            }
        }
    });
}

pub fn run(profile: Option<String>, preview: bool) -> Result<()> {
    enter_app_bundle()?;
    if let Err(error) = RuleStore::default_location().and_then(|store| custom::load(&store)) {
        eprintln!("Cannot load saved profiles: {error:#}");
    }
    let game = launch_profile(profile.as_deref(), saved_profile_key().as_deref());
    // Keep the choice only when there is one: if profiles.json could not be
    // read, the saved profile stays for a launch where it can.
    if game != PanelGame::None {
        save_profile(game);
    }
    let control = Arc::new(RunControl::new(false));
    if let Ok(store) = store() {
        control.set_click_indicators(store.settings().show_click_indicators.unwrap_or(true));
    }
    control.select(game);
    control.fail(game.ready_message());
    let finished = Arc::new(AtomicBool::new(false));
    let signal_control = Arc::clone(&control);
    ctrlc::set_handler(move || signal_control.stop())?;

    let worker_control = Arc::clone(&control);
    let worker_finished = Arc::clone(&finished);
    let worker = thread::spawn(move || {
        let outcome = std::panic::catch_unwind(|| {
            let mut args = WatchArgs::for_panel(preview);
            while !worker_control.is_stopped() {
                let Some(token) = worker_control.frame() else {
                    thread::sleep(Duration::from_millis(20));
                    continue;
                };
                // Read the profile on every pass: the picker may have changed it
                // while paused. Each profile keeps its existing behaviour.
                let game = worker_control.profile();
                match game {
                    PanelGame::None => {
                        worker_control.pause_because("there is no profile yet");
                    }
                    // Runs the rules the Rules tab saved, and picks up edits
                    // made while running.
                    PanelGame::Custom(key) => {
                        // Read on every Run, so an edit to settings.json
                        // applies without restarting the app.
                        if let Ok(store) = RuleStore::default_location() {
                            args.interval_ms = store
                                .settings()
                                .min_loop_interval_ms
                                .unwrap_or(crate::cli::DEFAULT_INTERVAL_MS);
                        }
                        let result = RuleStore::default_location()
                            .and_then(|store| LiveRules::new(store, key))
                            .and_then(|live| {
                                worker_control.activity(token, &rules_status(live.profile()));
                                let app = game
                                    .window_app()
                                    .context("This profile was deleted; pick another")?;
                                watch::rules_session(
                                    &args,
                                    &worker_control,
                                    game.title(),
                                    app,
                                    live,
                                )
                            });
                        match result {
                            Err(error) if worker_control.profile() == game => {
                                worker_control.log_error(&format!("{error:#}"));
                                worker_control.fail(format!("{error:#}"))
                            }
                            Ok(())
                                if !worker_control.is_stopped()
                                    && worker_control.profile() == game =>
                            {
                                worker_control.pause_because("the game session ended")
                            }
                            _ => {}
                        }
                    }
                }
            }
        });
        if outcome.is_err() {
            worker_control.fail("Bot worker stopped unexpectedly. Restart Unibot.".into());
        }
        worker_finished.store(true, Ordering::Release);
    });
    // Lets `unibot mcp` (an AI client) capture the window and see the bot's state.
    crate::link::start(Arc::clone(&control));
    let state = PanelState {
        control: Arc::clone(&control),
        finished: Arc::clone(&finished),
        preview,
    };
    let close_control = Arc::clone(&control);
    let menu_control = Arc::clone(&control);
    let exit_control = Arc::clone(&control);
    let exit_finished = Arc::clone(&finished);
    let hotkey_control = Arc::clone(&control);
    let builder = tauri::Builder::default()
        // Remembers the panel's position and size; every profile, preview and
        // live share the same layout.
        .plugin(tauri_plugin_window_state::Builder::default().build())
        // The Run / Pause hotkey works while another app has the keyboard.
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(move |_, _, event| {
                    hotkey::on_shortcut(&hotkey_control, preview, event)
                })
                .build(),
        )
        .manage(state)
        .manage(hotkey::HotkeyState::default());
    // macOS apps need a menu bar (Quit, Copy). On Windows a menu would be a
    // bar inside the panel window, and the title bar already closes it.
    #[cfg(target_os = "macos")]
    let builder = builder.menu(app_menu);
    let app = builder
        .on_menu_event(move |_, event| {
            if event.id() == "quit" {
                menu_control.stop();
            }
        })
        .on_window_event(move |window, event| match event {
            // Closing stops the bot first; the app exits once the worker has
            // released any mouse press (see the watcher below).
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                close_control.stop();
            }
            WindowEvent::Moved(_) | WindowEvent::Resized(_) => {
                save_window_soon(window.app_handle());
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            panel_view,
            set_click_indicators,
            run_bot,
            pause_bot,
            select_profile,
            open_permission,
            relaunch,
            list_windows,
            create_profile,
            update_profile,
            delete_profile,
            rules_normalize,
            rules_load,
            rules_revision,
            rules_save,
            snapshot_list,
            snapshot_capture,
            snapshot_delete,
            panel_settings,
            save_tab,
            save_snapshot_choice,
            ai_setup,
            hotkey::hotkey_view,
            hotkey::hotkey_set,
            hotkey::hotkey_hold
        ])
        .setup(move |app| {
            start_indicators(app.handle().clone(), Arc::clone(&control));
            let handle = app.handle().clone();
            let control = Arc::clone(&control);
            let finished = Arc::clone(&finished);
            thread::spawn(move || {
                while !(control.is_stopped() && finished.load(Ordering::Acquire)) {
                    thread::sleep(Duration::from_millis(50));
                }
                handle.exit(0);
            });
            hotkey::start(app.handle(), &app.state::<hotkey::HotkeyState>());
            #[cfg(target_os = "macos")]
            set_dock_icon();
            #[cfg(not(target_os = "macos"))]
            set_window_icon(app);
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_focus();
            }
            Ok(())
        })
        .build(context())
        .context("Cannot open the Unibot control panel")?;
    app.run(move |_, event| {
        match event {
            // Cmd-Q, Dock Quit or the last window closing: stop the bot and
            // keep running until the worker has finished its current click.
            RunEvent::ExitRequested { api, .. }
                if !(exit_control.is_stopped() && exit_finished.load(Ordering::Acquire)) =>
            {
                exit_control.stop();
                api.prevent_exit();
            }
            RunEvent::Exit => {
                exit_control.stop();
            }
            _ => {}
        }
    });
    let _ = worker.join();
    Ok(())
}

/// The Tauri context, renamed for dev builds. The identifier also names the
/// folder that keeps the window size and position, so dev and release each
/// remember their own.
fn context() -> tauri::Context<tauri::Wry> {
    let mut context = tauri::generate_context!();
    let config = context.config_mut();
    config.identifier = identity::BUNDLE_ID.into();
    config.product_name = Some(identity::NAME.into());
    for window in &mut config.app.windows {
        window.title = identity::NAME.into();
    }
    context
}

/// Keep the running Dock tile consistent with the icon in the app bundle.
#[cfg(target_os = "macos")]
fn set_dock_icon() {
    use objc2::AllocAnyThread;
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::{MainThreadMarker, NSData};

    // Tauri runs `setup` on the main thread; skip quietly if it ever does not.
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let data = NSData::with_bytes(identity::DOCK_ICON);
    if let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) {
        let app = NSApplication::sharedApplication(mtm);
        unsafe { app.setApplicationIconImage(Some(&image)) };
    }
}

/// The executable's icon is the release one, so give the window (and its
/// taskbar button) the amber DEV icon in dev builds, like the Dock on macOS.
#[cfg(not(target_os = "macos"))]
fn set_window_icon(app: &tauri::App) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    if let Ok(icon) = tauri::image::Image::from_bytes(identity::DOCK_ICON) {
        let _ = window.set_icon(icon);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn bundle_declares_and_installs_the_icon_for_this_build() {
        let root = std::env::temp_dir().join(format!("unibot-icon-test-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let contents = root.join("Contents");
        prepare_bundle(&contents).unwrap();
        let plist = fs::read_to_string(contents.join("Info.plist")).unwrap();
        assert!(plist.contains("<key>CFBundleIconFile</key><string>icon.icns</string>"));
        let icon = fs::read(contents.join("Resources/icon.icns")).unwrap();
        assert!(icon.starts_with(b"icns"));
        let expected: &[u8] = if identity::RELEASE {
            include_bytes!("../icons/icon.icns")
        } else {
            include_bytes!("../icons/icon-dev.icns")
        };
        assert!(icon == expected);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn failed_dev_signing_preserves_the_installed_bundle() {
        let root = std::env::temp_dir().join(format!("unibot-sign-test-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let app = root.join("Unibot Dev.app");
        let binary = app.join("Contents/MacOS/unibot");
        fs::create_dir_all(binary.parent().unwrap()).unwrap();
        fs::write(&binary, "previous build").unwrap();
        let replacement = root.join("new-build");
        fs::write(&replacement, "replacement").unwrap();
        let result = install_signed_dev(
            &replacement,
            &app,
            "0000000000000000000000000000000000000000",
        );
        assert!(result.is_err());
        assert_eq!(fs::read_to_string(&binary).unwrap(), "previous build");
        assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
        fs::remove_dir_all(root).unwrap();
    }

    fn state(preview: bool) -> PanelState {
        PanelState {
            control: Arc::new(RunControl::new(false)),
            finished: Arc::new(AtomicBool::new(false)),
            preview,
        }
    }

    #[test]
    fn launch_reopens_the_last_profile_and_survives_its_deletion() {
        let _lock = crate::custom::TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("unibot-launch-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let store = RuleStore::new(&dir);
        custom::load(&store).unwrap();
        let farm = custom::create(&store, "Farm", "Safari").unwrap();
        let first = PanelGame::Custom("my-game");

        assert_eq!(launch_profile(None, Some(farm)), PanelGame::Custom(farm));
        assert_eq!(launch_profile(Some("my-game"), Some(farm)), first);
        assert_eq!(launch_profile(None, None), first);

        custom::delete(&store, farm).unwrap();
        assert_eq!(launch_profile(None, Some(farm)), first);

        custom::delete(&store, "my-game").unwrap();
        assert_eq!(launch_profile(None, Some("my-game")), PanelGame::None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn view_lists_every_profile_and_only_allows_switching_while_paused() {
        let _lock = crate::custom::TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let state = state(true);
        let view = state.view();
        assert_eq!(view.profiles.len(), PanelGame::all().len());
        // With no profile selected there is nothing to run.
        assert_eq!(view.profile, "");
        assert!(!view.can_run && view.can_switch);
        assert!(!view.permissions.accessibility_needed);

        assert!(state.control.select(PanelGame::Custom("my-game")));
        let view = state.view();
        assert_eq!(view.profile, "my-game");
        assert!(view.preview);
        assert_eq!(view.state, RunState::Paused);
        assert!(view.can_run && view.can_switch && !view.can_pause);

        state.control.resume();
        let view = state.view();
        assert_eq!(view.state, RunState::Running);
        assert!(view.can_pause && !view.can_run && !view.can_switch);

        state.control.stop();
        let view = state.view();
        assert_eq!(view.state, RunState::Stopping);
        assert!(!view.can_run && !view.can_pause && !view.can_switch);
    }

    #[test]
    fn view_serialises_with_the_field_names_the_react_panel_reads() {
        let _lock = crate::custom::TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let json = serde_json::to_value(state(false).view()).unwrap();
        for key in [
            "profiles",
            "profile",
            "preview",
            "state",
            "detail",
            "runSeconds",
            "canRun",
            "canPause",
            "canSwitch",
            "permissions",
            "activity",
        ] {
            assert!(json.get(key).is_some(), "missing {key}");
        }
        assert_eq!(json["state"], "paused");
    }
}
