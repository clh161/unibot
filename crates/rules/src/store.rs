//! Where the panel keeps each profile's rule file and captured snapshots, so
//! the Rules tab and the bot loop read the same rules.
//!
//! ```text
//! <root>/settings.json                (last profile, tab, snapshot per profile)
//! <root>/rules/<profile>.json
//! <root>/snapshots/<profile>/<id>.png   (full-resolution window capture)
//! <root>/snapshots/<profile>/<id>.json  (name and window size in points)
//! <root>/backups/<profile>/<id>.json    (the rule file before each change)
//! <root>/trash/<profile>-<time>/        (a deleted profile's files)
//! <root>/.store.lock                    (held while a process writes)
//! ```
//!
//! The panel and `unibot mcp` (an AI client) both write here, so every rule
//! write is checked against the revision the writer started from (see
//! [`RuleStore::save_rules`]) and done under a lock shared by both processes.
use crate::RuleProfile;
use anyhow::{Context, Result, ensure};
use image::RgbaImage;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Clone, Debug)]
pub struct RuleStore {
    root: PathBuf,
}

/// Panel preferences in `<root>/settings.json`. Unknown or missing fields
/// fall back to their defaults, so new preferences can be added freely.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PanelSettings {
    /// Key of the profile selected when the panel last changed profile.
    pub last_profile: Option<String>,
    /// The panel tab open last ("control" or "rules").
    pub last_tab: Option<String>,
    /// The snapshot last shown in the Rules tab, by profile key.
    pub snapshots: BTreeMap<String, String>,
    /// The shortest time between two screen checks while a profile runs, in
    /// milliseconds. A floor so the loop cannot use a whole CPU core.
    pub min_loop_interval_ms: Option<u64>,
    /// The system-wide shortcut that runs or pauses the bot, such as
    /// "F16" or "Alt+Shift+Space". Absent means the default; empty means off.
    pub run_hotkey: Option<String>,
    /// Show a ripple over each visible click target. Defaults to on.
    pub show_click_indicators: Option<bool>,
}

/// The profile to open on launch: the one asked for on the command line,
/// else the one selected last time, else the first listed. Keys that no
/// longer name a profile (it was deleted) are skipped.
pub fn start_profile<'a>(
    requested: Option<&str>,
    saved: Option<&str>,
    keys: &[&'a str],
) -> Option<&'a str> {
    let find = |want: Option<&str>| keys.iter().copied().find(|key| Some(*key) == want);
    find(requested)
        .or_else(|| find(saved))
        .or_else(|| keys.first().copied())
}

/// A profile the user made in the panel: a name, the app whose window it
/// watches, and (in `rules/<key>.json`) its colour rules.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomProfile {
    pub key: String,
    pub title: String,
    /// The macOS app that owns the game window, e.g. "Safari".
    pub window_app: String,
}

impl CustomProfile {
    /// The empty profile a fresh install starts with.
    pub fn starter() -> Self {
        Self {
            key: "my-game".into(),
            title: "My game".into(),
            window_app: "iPhone Mirroring".into(),
        }
    }

    /// The empty rule file a new profile starts from.
    pub fn starter_rules(&self) -> String {
        serde_json::json!({"name": self.title, "referenceSize": [390, 690], "rules": []})
            .to_string()
    }
}

/// A file-name-safe key for a new profile called `title`, unlike any in `taken`.
pub fn profile_key(title: &str, taken: &[&str]) -> String {
    let mut slug = String::new();
    for c in title.trim().chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
    }
    let slug: String = slug.trim_end_matches('-').chars().take(40).collect();
    let base = if slug.is_empty() {
        "profile".to_string()
    } else {
        slug
    };
    let mut key = base.clone();
    let mut n = 2;
    while taken.contains(&key.as_str()) {
        key = format!("{base}-{n}");
        n += 1;
    }
    key
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotMeta {
    pub id: String,
    pub name: String,
    /// Window size in points; the PNG may be larger on Retina screens.
    pub width: u32,
    pub height: u32,
}

impl RuleStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// `$UNIBOT_DATA_DIR`, else `~/Library/Application Support/Unibot`
    /// (`%APPDATA%\Unibot` on Windows).
    pub fn default_location() -> Result<Self> {
        if let Some(dir) = std::env::var_os("UNIBOT_DATA_DIR") {
            return Ok(Self::new(dir));
        }
        #[cfg(windows)]
        {
            let app_data = std::env::var_os("APPDATA").context("APPDATA is not set")?;
            Ok(Self::new(Path::new(&app_data).join("Unibot")))
        }
        #[cfg(not(windows))]
        {
            let home = std::env::var_os("HOME").context("HOME is not set")?;
            Ok(Self::new(
                Path::new(&home).join("Library/Application Support/Unibot"),
            ))
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn profiles_path(&self) -> PathBuf {
        self.root.join("profiles.json")
    }

    fn settings_path(&self) -> PathBuf {
        self.root.join("settings.json")
    }

    /// Panel preferences kept between launches. A missing or unreadable
    /// file gives the defaults, so a bad file never stops the panel opening.
    pub fn settings(&self) -> PanelSettings {
        fs::read(self.settings_path())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save_settings(&self, settings: &PanelSettings) -> Result<()> {
        write_atomic(&self.settings_path(), &serde_json::to_vec_pretty(settings)?)
    }

    /// Change the saved settings: read, edit, write back. Writes from
    /// different threads of one process do not lose each other's change.
    pub fn update_settings(&self, edit: impl FnOnce(&mut PanelSettings)) -> Result<()> {
        static WRITING: Mutex<()> = Mutex::new(());
        let _guard = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        let before = self.settings();
        let mut after = before.clone();
        edit(&mut after);
        if after == before {
            return Ok(());
        }
        self.save_settings(&after)
    }

    /// Remember the selected profile for the next launch. `None` clears it.
    pub fn save_last_profile(&self, key: Option<&str>) -> Result<()> {
        let key = key.filter(|key| !key.is_empty()).map(str::to_string);
        self.update_settings(|settings| settings.last_profile = key)
    }

    /// Remember the open panel tab for the next launch.
    pub fn save_last_tab(&self, tab: &str) -> Result<()> {
        ensure!(matches!(tab, "control" | "rules"), "Unknown tab `{tab}`");
        self.update_settings(|settings| settings.last_tab = Some(tab.into()))
    }

    /// Remember the snapshot shown in a profile's Rules tab. `None` forgets it.
    pub fn save_snapshot_choice(&self, key: &str, snapshot: Option<&str>) -> Result<()> {
        check_name(key)?;
        if let Some(id) = snapshot {
            check_name(id)?;
        }
        self.update_settings(|settings| match snapshot {
            Some(id) => {
                settings.snapshots.insert(key.into(), id.into());
            }
            None => {
                settings.snapshots.remove(key);
            }
        })
    }

    /// Drop everything remembered about a deleted profile.
    pub fn forget_profile(&self, key: &str) -> Result<()> {
        self.update_settings(|settings| {
            settings.snapshots.remove(key);
            if settings.last_profile.as_deref() == Some(key) {
                settings.last_profile = None;
            }
        })
    }

    /// The user's profiles. Before any are saved, every existing rule file
    /// gets a profile so its rules stay in the panel; with none, a fresh
    /// install starts with one empty "My game".
    pub fn custom_profiles(&self) -> Result<Vec<CustomProfile>> {
        match fs::read(self.profiles_path()) {
            Ok(bytes) => {
                let list: Vec<CustomProfile> =
                    serde_json::from_slice(&bytes).context("profiles.json is not valid")?;
                for profile in &list {
                    check_name(&profile.key)?;
                }
                Ok(list)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let found = self.profiles_from_rule_files();
                Ok(if found.is_empty() {
                    vec![CustomProfile::starter()]
                } else {
                    found
                })
            }
            Err(error) => Err(error).context("Cannot read profiles.json"),
        }
    }

    /// A profile for each `rules/<key>.json`, titled by the rule file's name.
    fn profiles_from_rule_files(&self) -> Vec<CustomProfile> {
        let Ok(entries) = fs::read_dir(self.root.join("rules")) else {
            return Vec::new();
        };
        let mut keys: Vec<String> = entries
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let key = name.strip_suffix(".json")?.to_string();
                check_name(&key).is_ok().then_some(key)
            })
            .collect();
        keys.sort();
        keys.into_iter()
            .map(|key| {
                let title = self
                    .load_text(&key)
                    .ok()
                    .flatten()
                    .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
                    .and_then(|json| json.get("name")?.as_str().map(str::to_string))
                    .filter(|name| !name.trim().is_empty())
                    .unwrap_or_else(|| key.clone());
                CustomProfile {
                    key,
                    title,
                    window_app: CustomProfile::starter().window_app,
                }
            })
            .collect()
    }

    pub fn save_custom_profiles(&self, list: &[CustomProfile]) -> Result<()> {
        for profile in list {
            check_name(&profile.key)?;
        }
        write_atomic(&self.profiles_path(), &serde_json::to_vec_pretty(list)?)
    }

    /// Move a profile's rule file and snapshots to `trash/`, so a deleted
    /// profile can still be recovered by hand. Its backups stay where they are.
    pub fn delete_profile_files(&self, key: &str) -> Result<()> {
        let rules = self.rule_path(key)?;
        let snaps = self.snapshot_dir(key)?;
        let _lock = self.lock()?;
        if !rules.exists() && !snaps.exists() {
            return Ok(());
        }
        let bin = self.trash_dir(key);
        fs::create_dir_all(&bin)?;
        if rules.exists() {
            fs::rename(&rules, bin.join("rules.json"))?;
        }
        if snaps.exists() {
            fs::rename(&snaps, bin.join("snapshots"))?;
        }
        Ok(())
    }

    pub(crate) fn rule_path(&self, key: &str) -> Result<PathBuf> {
        check_name(key)?;
        Ok(self.root.join("rules").join(format!("{key}.json")))
    }

    pub(crate) fn snapshot_dir(&self, key: &str) -> Result<PathBuf> {
        check_name(key)?;
        Ok(self.root.join("snapshots").join(key))
    }

    /// The saved rule file text, if the user has edited this profile.
    pub fn load_text(&self, key: &str) -> Result<Option<String>> {
        let path = self.rule_path(key)?;
        match fs::read_to_string(&path) {
            Ok(text) => Ok(Some(text)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error).with_context(|| format!("Cannot read {}", path.display())),
        }
    }

    /// When the saved rule file last changed, so a running bot can reload it.
    pub fn modified(&self, key: &str) -> Option<std::time::SystemTime> {
        fs::metadata(self.rule_path(key).ok()?)
            .ok()?
            .modified()
            .ok()
    }

    /// Save a profile whatever is on disk now. Unfinished rules are kept in
    /// the file but reported, because the bot will skip them.
    pub fn save_text(&self, key: &str, json: &str) -> Result<Vec<String>> {
        Ok(self.save_rules(key, json, None)?.skipped)
    }

    /// The saved profile, or `bundled` when the user has not edited it yet.
    pub fn profile(&self, key: &str, bundled: &str) -> Result<RuleProfile> {
        let text = self.load_text(key)?;
        let profile: RuleProfile = serde_json::from_str(text.as_deref().unwrap_or(bundled))
            .with_context(|| format!("The saved {key} rule file is not valid"))?;
        Ok(profile)
    }

    pub fn save_snapshot(
        &self,
        key: &str,
        image: &RgbaImage,
        width: u32,
        height: u32,
        id: &str,
        name: &str,
    ) -> Result<SnapshotMeta> {
        check_name(id)?;
        ensure!(width > 0 && height > 0, "The game window has no size");
        let dir = self.snapshot_dir(key)?;
        fs::create_dir_all(&dir)?;
        image
            .save_with_format(dir.join(format!("{id}.png")), image::ImageFormat::Png)
            .context("Cannot save the snapshot")?;
        let meta = SnapshotMeta {
            id: id.into(),
            name: name.into(),
            width,
            height,
        };
        write_atomic(
            &dir.join(format!("{id}.json")),
            &serde_json::to_vec_pretty(&meta)?,
        )?;
        Ok(meta)
    }

    /// Captured snapshots, oldest first, with the path of each PNG.
    pub fn snapshots(&self, key: &str) -> Result<Vec<(SnapshotMeta, PathBuf)>> {
        let dir = self.snapshot_dir(key)?;
        let Ok(entries) = fs::read_dir(&dir) else {
            return Ok(Vec::new());
        };
        let mut list = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|ext| ext != "json") {
                continue;
            }
            let png = path.with_extension("png");
            let Ok(meta) = fs::read(&path)
                .map_err(anyhow::Error::from)
                .and_then(|bytes| Ok(serde_json::from_slice::<SnapshotMeta>(&bytes)?))
            else {
                continue;
            };
            if png.exists() {
                list.push((meta, png));
            }
        }
        list.sort_by(|a, b| a.0.id.cmp(&b.0.id));
        Ok(list)
    }

    pub fn delete_snapshot(&self, key: &str, id: &str) -> Result<()> {
        check_name(id)?;
        let dir = self.snapshot_dir(key)?;
        for ext in ["png", "json"] {
            let path = dir.join(format!("{id}.{ext}"));
            if path.exists() {
                fs::remove_file(path)?;
            }
        }
        Ok(())
    }
}

/// Profile keys and snapshot ids become file names: allow only a safe set.
pub(crate) fn check_name(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty()
            && name.len() <= 64
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
        "invalid name `{name}`"
    );
    Ok(())
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().context("no parent directory")?;
    fs::create_dir_all(dir)?;
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes).with_context(|| format!("Cannot write {}", tmp.display()))?;
    fs::rename(&tmp, path).with_context(|| format!("Cannot write {}", path.display()))?;
    Ok(())
}
