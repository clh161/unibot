//! The system-wide Run / Pause shortcut: it works while the game window,
//! not the panel, has the keyboard.

use crate::{cli::PanelGame, control::RunControl};
use serde::Serialize;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};
use tauri::{AppHandle, Runtime, State};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutEvent, ShortcutState};
use unibot_platform::{accessibility_allowed, screen_recording_allowed};
use unibot_rules::RuleStore;

/// Used until the user picks another. F16 types nothing and no macOS or
/// Windows feature claims it.
pub const DEFAULT: &str = "F16";

/// The shortcut in use. `held` turns it off while the panel records a new one,
/// so pressing the old keys there does not run the bot.
#[derive(Default)]
pub struct HotkeyState {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    /// Saved text, "" when off.
    text: String,
    registered: Option<Shortcut>,
    held: bool,
    /// Why the saved shortcut could not be turned on at launch.
    error: Option<String>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HotkeyView {
    /// "" when off.
    shortcut: String,
    default: &'static str,
    error: Option<String>,
}

/// The saved setting: absent means the default, empty means off.
pub fn saved_text(saved: Option<&str>) -> String {
    saved.unwrap_or(DEFAULT).trim().to_string()
}

/// Parses a shortcut the panel may save. A single key would fire while
/// typing anywhere, so it needs a modifier other than Shift, unless it is a
/// function key.
pub fn parse(text: &str) -> Result<Shortcut, String> {
    let shortcut: Shortcut = text
        .parse()
        .map_err(|_| format!("`{text}` is not a shortcut Unibot can use"))?;
    let function_key = text
        .rsplit('+')
        .next()
        .and_then(|key| key.trim().strip_prefix(['F', 'f']))
        .is_some_and(|n| n.parse::<u8>().is_ok());
    let mods = text.split('+').count() > 1
        && text
            .split('+')
            .rev()
            .skip(1)
            .any(|m| !m.trim().eq_ignore_ascii_case("shift"));
    if !mods && !function_key {
        return Err("Add Ctrl, Option/Alt or Cmd, so typing that key does not run the bot".into());
    }
    Ok(shortcut)
}

fn friendly(error: impl std::fmt::Display, text: &str) -> String {
    format!("Cannot use {text}: another app may already use it ({error})")
}

/// Turns the saved shortcut on at launch. A failure is shown in the panel
/// rather than stopping it opening.
pub fn start<R: Runtime>(app: &AppHandle<R>, state: &HotkeyState) {
    let text = RuleStore::default_location()
        .map(|store| saved_text(store.settings().run_hotkey.as_deref()))
        .unwrap_or_else(|_| DEFAULT.into());
    let mut inner = state.inner.lock().unwrap();
    inner.text = text.clone();
    if text.is_empty() {
        return;
    }
    match parse(&text).and_then(|shortcut| {
        app.global_shortcut()
            .register(shortcut)
            .map(|()| shortcut)
            .map_err(|error| friendly(error, &text))
    }) {
        Ok(shortcut) => inner.registered = Some(shortcut),
        Err(error) => inner.error = Some(error),
    }
}

/// What the shortcut does: pause a running bot, else run it when the panel's
/// Run button would.
pub fn on_shortcut(control: &RunControl, preview: bool, event: ShortcutEvent) {
    // Holding the key sends Pressed again on every key repeat; only the
    // first one of a hold toggles, or the bot would flip on and off.
    static HELD: AtomicBool = AtomicBool::new(false);
    if event.state == ShortcutState::Released {
        HELD.store(false, Ordering::Release);
        return;
    }
    if HELD.swap(true, Ordering::AcqRel) || control.is_stopped() {
        return;
    }
    if control.snapshot().running {
        control.pause_because("Hotkey pressed");
        return;
    }
    if control.profile() == PanelGame::None {
        return;
    }
    if !screen_recording_allowed() || (!preview && !accessibility_allowed()) {
        control.log_error("Hotkey ignored: allow the missing permission on the Control tab first");
        return;
    }
    control.resume();
}

fn view(inner: &Inner) -> HotkeyView {
    HotkeyView {
        shortcut: inner.text.clone(),
        default: DEFAULT,
        error: inner.error.clone(),
    }
}

#[tauri::command]
pub fn hotkey_view(state: State<'_, HotkeyState>) -> HotkeyView {
    view(&state.inner.lock().unwrap())
}

/// Saves and turns on a new shortcut ("" turns it off). If the new one
/// cannot be registered the old one stays on and nothing is saved.
#[tauri::command]
pub fn hotkey_set(
    app: AppHandle,
    state: State<'_, HotkeyState>,
    shortcut: String,
) -> Result<HotkeyView, String> {
    let text = shortcut.trim().to_string();
    let next = if text.is_empty() {
        None
    } else {
        Some(parse(&text)?)
    };
    let manager = app.global_shortcut();
    let mut inner = state.inner.lock().unwrap();
    if let Some(old) = inner.registered.take() {
        let _ = manager.unregister(old);
    }
    // Saving ends any recording, so the new shortcut goes on at once.
    inner.held = false;
    if let Some(new) = next
        && let Err(error) = manager.register(new)
    {
        // Put the old one back so a failed change loses nothing.
        if let Ok(old) = parse(&inner.text)
            && !inner.text.is_empty()
            && manager.register(old).is_ok()
        {
            inner.registered = Some(old);
        }
        return Err(friendly(error, &text));
    }
    inner.registered = next;
    inner.text = text.clone();
    inner.error = None;
    RuleStore::default_location()
        .and_then(|store| store.update_settings(|s| s.run_hotkey = Some(text)))
        .map_err(|error| format!("{error:#}"))?;
    Ok(view(&inner))
}

/// Turns the shortcut off while the panel records a new one, and back on.
#[tauri::command]
pub fn hotkey_hold(app: AppHandle, state: State<'_, HotkeyState>, hold: bool) {
    let manager = app.global_shortcut();
    let mut inner = state.inner.lock().unwrap();
    inner.held = hold;
    if hold {
        if let Some(old) = inner.registered.take() {
            let _ = manager.unregister(old);
        }
    } else if inner.registered.is_none()
        && !inner.text.is_empty()
        && let Ok(shortcut) = parse(&inner.text)
        && manager.register(shortcut).is_ok()
    {
        inner.registered = Some(shortcut);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_setting_means_the_default_and_empty_means_off() {
        assert_eq!(saved_text(None), DEFAULT);
        assert_eq!(saved_text(Some("")), "");
        assert_eq!(saved_text(Some("Ctrl+KeyR")), "Ctrl+KeyR");
        assert!(parse(DEFAULT).is_ok());
    }

    #[test]
    fn a_shortcut_needs_a_real_modifier_unless_it_is_a_function_key() {
        assert!(parse("KeyR").is_err());
        assert!(parse("Shift+KeyR").is_err());
        assert!(parse("Alt+Shift+KeyR").is_ok());
        assert!(parse("Super+Digit1").is_ok());
        assert!(parse("F8").is_ok());
        assert!(parse("Shift+F8").is_ok());
        assert!(parse("Ctrl+NotAKey").is_err());
    }
}
