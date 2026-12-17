//! Profiles the user creates in the panel. Each is a name, the app whose
//! window it watches, and colour rules in `rules/<key>.json`.
//!
//! The panel and workers pass profiles around as a `Copy` `PanelGame`, so a
//! custom profile's strings are kept for the life of the process (a few bytes
//! per create or rename) and looked up here by key.
use anyhow::{Result, anyhow};
use std::sync::RwLock;
use unibot_rules::{CustomProfile, RuleStore};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub key: &'static str,
    pub title: &'static str,
    pub window_app: &'static str,
    pub subtitle: &'static str,
}

static PROFILES: RwLock<Vec<Entry>> = RwLock::new(Vec::new());

fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

fn entry(profile: &CustomProfile) -> Entry {
    Entry {
        key: leak(profile.key.clone()),
        title: leak(profile.title.clone()),
        window_app: leak(profile.window_app.clone()),
        subtitle: leak(format!("Colour rules · {}", profile.window_app)),
    }
}

fn to_profile(entry: &Entry) -> CustomProfile {
    CustomProfile {
        key: entry.key.into(),
        title: entry.title.into(),
        window_app: entry.window_app.into(),
    }
}

/// Read the saved profiles at startup.
pub fn load(store: &RuleStore) -> Result<()> {
    reload(store, &mut PROFILES.write().unwrap())
}

pub fn list() -> Vec<Entry> {
    PROFILES.read().unwrap().clone()
}

pub fn get(key: &str) -> Option<Entry> {
    PROFILES
        .read()
        .unwrap()
        .iter()
        .find(|e| e.key == key)
        .copied()
}

/// Make the registry match the saved list, reusing the leaked strings of
/// unchanged entries so repeated reloads do not grow memory.
fn reload(store: &RuleStore, list: &mut Vec<Entry>) -> Result<()> {
    let saved = store.custom_profiles()?;
    *list = saved
        .iter()
        .map(|profile| {
            list.iter()
                .find(|e| to_profile(e) == *profile)
                .copied()
                .unwrap_or_else(|| entry(profile))
        })
        .collect();
    Ok(())
}

/// Pick up profiles made, renamed or deleted by another process (an AI
/// client through `unibot mcp`). Cheap when nothing changed.
pub fn refresh_if_changed(store: &RuleStore) {
    static SEEN: RwLock<Option<std::time::SystemTime>> = RwLock::new(None);
    let stamp = store.profiles_modified();
    if stamp.is_none() || *SEEN.read().unwrap() == stamp {
        return;
    }
    *SEEN.write().unwrap() = stamp;
    if let Err(error) = reload(store, &mut PROFILES.write().unwrap()) {
        eprintln!("Cannot reload profiles: {error:#}");
    }
}

/// Add a profile and its empty rule file; returns its key.
pub fn create(store: &RuleStore, title: &str, window_app: &str) -> Result<&'static str> {
    let profile = store.create_profile(title, window_app)?;
    let mut list = PROFILES.write().unwrap();
    reload(store, &mut list)?;
    list.iter()
        .find(|e| e.key == profile.key)
        .map(|e| e.key)
        .ok_or_else(|| anyhow!("The new profile was not saved"))
}

/// Rename a profile or point it at another app's window. Its key, rules and
/// snapshots stay the same.
pub fn update(store: &RuleStore, key: &str, title: &str, window_app: &str) -> Result<()> {
    store.update_profile(key, title, window_app)?;
    reload(store, &mut PROFILES.write().unwrap())
}

/// Remove a profile; its rules and snapshots move to the trash.
pub fn delete(store: &RuleStore, key: &str) -> Result<()> {
    store.delete_profile(key)?;
    reload(store, &mut PROFILES.write().unwrap())
}

/// Tests that change the process-wide profile list, or read it more than
/// once, hold this so they do not see each other's profiles.
#[cfg(test)]
pub static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::PanelGame;

    /// The registry is process-wide, so the whole create → rename → delete
    /// story runs in one test against one temporary store.
    #[test]
    fn create_rename_and_delete_profiles() {
        let _lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("unibot-custom-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = RuleStore::new(&dir);

        // First start: an empty "My game" is the only profile.
        load(&store).unwrap();
        assert_eq!(
            list().iter().map(|e| e.key).collect::<Vec<_>>(),
            ["my-game"]
        );
        assert_eq!(
            PanelGame::from_key("my-game"),
            Some(PanelGame::Custom("my-game"))
        );

        // Create: trimmed, unique key, empty rule file, saved to profiles.json.
        let key = create(&store, "  Test Game ", " Safari ").unwrap();
        assert_eq!(key, "test-game");
        let test = get(key).unwrap();
        assert_eq!(
            (test.title, test.window_app, test.subtitle),
            ("Test Game", "Safari", "Colour rules · Safari")
        );
        assert!(store.profile(key, "").unwrap().rules.is_empty());
        assert_eq!(
            create(&store, "Test Game", "Safari").unwrap(),
            "test-game-2"
        );
        assert_eq!(create(&store, "My game", "Safari").unwrap(), "my-game-2");

        // Bad input is refused and changes nothing.
        let before = list();
        for (title, app) in [
            ("  ", "Safari"),
            ("Game", " "),
            (&*"x".repeat(61), "Safari"),
        ] {
            assert!(create(&store, title, app).is_err(), "{title:?} {app:?}");
        }
        assert!(update(&store, "missing", "A", "B").is_err());
        assert!(update(&store, key, "", "B").is_err());
        assert!(delete(&store, "missing").is_err());
        assert_eq!(list(), before);

        // Rename keeps the key, rules and snapshots.
        store
            .save_text(key, r#"{"name":"Kept","screens":[],"rules":[]}"#)
            .unwrap();
        update(&store, key, "Renamed game", "Preview").unwrap();
        let renamed = get(key).unwrap();
        assert_eq!(renamed.title, "Renamed game");
        assert_eq!(renamed.subtitle, "Colour rules · Preview");
        assert_eq!(store.profile(key, "").unwrap().name, "Kept");

        // Everything survives a restart, in the same order.
        let saved = list();
        load(&store).unwrap();
        assert_eq!(list(), saved);
        assert_eq!(
            store
                .custom_profiles()
                .unwrap()
                .iter()
                .map(|p| p.key.as_str())
                .collect::<Vec<_>>(),
            ["my-game", "test-game", "test-game-2", "my-game-2"]
        );

        // Delete removes the profile with its rule file; a new profile of the
        // same name can take the key again.
        delete(&store, key).unwrap();
        assert!(get(key).is_none());
        assert!(PanelGame::from_key(key).is_none());
        assert!(store.load_text(key).unwrap().is_none());
        assert_eq!(create(&store, "Test Game", "Safari").unwrap(), "test-game");

        // Leave the list as other tests expect it: no user profiles.
        PROFILES.write().unwrap().clear();
        std::fs::remove_dir_all(dir).unwrap();
    }
}
