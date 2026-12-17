//! Safe writes for rule files shared by two writers: the panel's Rules tab
//! and an AI client through `unibot mcp`.
//!
//! - Every rule file has a revision (a hash of its bytes). A writer passes the
//!   revision it started from, and a write over someone else's newer change is
//!   refused with [`StaleRevision`] instead of silently losing that change.
//! - Writes from both processes take one lock file, so a read-check-write is
//!   never interleaved with another.
//! - The old file is copied to `backups/<key>/` before each change, keeping the
//!   newest [`RuleStore::BACKUPS_KEPT`], so any edit can be undone.
use crate::store::{CustomProfile, check_name, profile_key, write_atomic};
use crate::{RuleProfile, RuleStore};
use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// The revision of a rule file that has not been saved yet.
pub const NO_REVISION: &str = "none";

/// A short, stable fingerprint of a rule file's bytes (FNV-1a, 64 bits).
pub fn revision_of(bytes: Option<&[u8]>) -> String {
    let Some(bytes) = bytes else {
        return NO_REVISION.into();
    };
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// A write refused because the file changed since the writer read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaleRevision {
    pub expected: String,
    pub current: String,
}

impl std::fmt::Display for StaleRevision {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "The rules changed since they were read (revision {} is now {}). Reload them and try again.",
            self.expected, self.current
        )
    }
}

impl std::error::Error for StaleRevision {}

/// The result of a rule write.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedRules {
    /// The file's revision after the write; pass it to the next write.
    pub revision: String,
    /// Rules kept in the file that the bot will skip, and why.
    pub skipped: Vec<String>,
}

/// A copy of a rule file taken just before it was changed.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupInfo {
    pub id: String,
    /// When the change that replaced it was made, ms since the Unix epoch.
    pub saved_at_ms: u64,
    pub rules: usize,
    pub screens: usize,
}

/// Held while one process reads, checks and writes the store.
pub struct StoreLock {
    _file: fs::File,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

impl RuleStore {
    /// Backups kept per profile; older ones are removed.
    pub const BACKUPS_KEPT: usize = 50;

    /// Wait for, then hold, the store's write lock. Other processes and other
    /// threads of this one wait until the returned guard is dropped.
    pub fn lock(&self) -> Result<StoreLock> {
        fs::create_dir_all(self.root())
            .with_context(|| format!("Cannot create {}", self.root().display()))?;
        let file = fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.root().join(".store.lock"))
            .context("Cannot open the store lock")?;
        file.lock().context("Cannot lock the store")?;
        Ok(StoreLock { _file: file })
    }

    /// The saved rule file with its revision ([`NO_REVISION`] when unsaved).
    pub fn load_with_revision(&self, key: &str) -> Result<(Option<String>, String)> {
        let text = self.load_text(key)?;
        let revision = revision_of(text.as_deref().map(str::as_bytes));
        Ok((text, revision))
    }

    /// The current revision of a profile's rule file.
    pub fn revision(&self, key: &str) -> Result<String> {
        Ok(self.load_with_revision(key)?.1)
    }

    /// Save a whole profile. With `expected`, the write is refused with
    /// [`StaleRevision`] unless the file is still at that revision. Invalid
    /// JSON or a profile that cannot run safely is refused and changes nothing.
    pub fn save_rules(&self, key: &str, json: &str, expected: Option<&str>) -> Result<SavedRules> {
        let profile: RuleProfile =
            serde_json::from_str(json).context("The rule file is not valid JSON")?;
        let (_, skipped) = profile.runnable()?;
        let text = profile.to_json()?;
        let _lock = self.lock()?;
        let (old, current) = self.load_with_revision(key)?;
        if let Some(expected) = expected
            && expected != current
        {
            return Err(StaleRevision {
                expected: expected.into(),
                current,
            }
            .into());
        }
        if old.as_deref() != Some(text.as_str()) {
            if let Some(old) = &old {
                self.back_up(key, old)?;
            }
            write_atomic(&self.rule_path(key)?, text.as_bytes())?;
        }
        Ok(SavedRules {
            revision: revision_of(Some(text.as_bytes())),
            skipped,
        })
    }

    /// Read the profile, change it, and save it, refusing if it changed since
    /// `expected`. `edit` can refuse the change by returning an error.
    pub fn edit_rules(
        &self,
        key: &str,
        expected: Option<&str>,
        edit: impl FnOnce(&mut RuleProfile) -> Result<()>,
    ) -> Result<SavedRules> {
        let (text, current) = self.load_with_revision(key)?;
        if let Some(expected) = expected
            && expected != current
        {
            return Err(StaleRevision {
                expected: expected.into(),
                current,
            }
            .into());
        }
        let mut profile: RuleProfile = match text {
            Some(text) => serde_json::from_str(&text)
                .with_context(|| format!("The saved {key} rule file is not valid"))?,
            None => serde_json::from_str(r#"{"name":""}"#)?,
        };
        edit(&mut profile)?;
        // The lock is taken inside save_rules; passing `current` refuses a
        // change made between this read and that write.
        self.save_rules(key, &profile.to_json()?, Some(&current))
    }

    fn backup_dir(&self, key: &str) -> Result<PathBuf> {
        check_name(key)?;
        Ok(self.root().join("backups").join(key))
    }

    pub(crate) fn trash_dir(&self, key: &str) -> PathBuf {
        self.root()
            .join("trash")
            .join(format!("{key}-{}", now_ms()))
    }

    fn back_up(&self, key: &str, text: &str) -> Result<()> {
        let dir = self.backup_dir(key)?;
        fs::create_dir_all(&dir)?;
        let stamp = format!("{:013}", now_ms());
        let mut id = stamp.clone();
        let mut n = 2;
        while dir.join(format!("{id}.json")).exists() {
            id = format!("{stamp}-{n}");
            n += 1;
        }
        write_atomic(&dir.join(format!("{id}.json")), text.as_bytes())?;
        let ids = self.backup_ids(key)?;
        for old in ids
            .iter()
            .take(ids.len().saturating_sub(Self::BACKUPS_KEPT))
        {
            let _ = fs::remove_file(dir.join(format!("{old}.json")));
        }
        Ok(())
    }

    /// Backup ids, oldest first.
    fn backup_ids(&self, key: &str) -> Result<Vec<String>> {
        let Ok(entries) = fs::read_dir(self.backup_dir(key)?) else {
            return Ok(Vec::new());
        };
        let mut ids: Vec<String> = entries
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                let id = name.strip_suffix(".json")?.to_string();
                check_name(&id).is_ok().then_some(id)
            })
            .collect();
        // Zero-padded times sort as text; "-2" suffixes sort after their time.
        ids.sort_by(|a, b| {
            let split = |s: &str| {
                let (t, n) = s.split_once('-').unwrap_or((s, "1"));
                (t.to_string(), n.parse::<u32>().unwrap_or(0))
            };
            split(a).cmp(&split(b))
        });
        Ok(ids)
    }

    /// A profile's backups, newest first.
    pub fn backups(&self, key: &str) -> Result<Vec<BackupInfo>> {
        let dir = self.backup_dir(key)?;
        let mut list = Vec::new();
        for id in self.backup_ids(key)?.into_iter().rev() {
            let Ok(text) = fs::read_to_string(dir.join(format!("{id}.json"))) else {
                continue;
            };
            let profile = serde_json::from_str::<RuleProfile>(&text).ok();
            list.push(BackupInfo {
                saved_at_ms: id
                    .split('-')
                    .next()
                    .and_then(|t| t.parse().ok())
                    .unwrap_or(0),
                rules: profile.as_ref().map_or(0, |p| p.rules.len()),
                screens: profile.as_ref().map_or(0, |p| p.screens.len()),
                id,
            });
        }
        Ok(list)
    }

    /// The text of one backup.
    pub fn backup_text(&self, key: &str, id: &str) -> Result<String> {
        check_name(id)?;
        let path = self.backup_dir(key)?.join(format!("{id}.json"));
        fs::read_to_string(&path).with_context(|| format!("No backup `{id}` for `{key}`"))
    }

    /// Put a backup back. This is a normal write, so the file it replaces is
    /// backed up too and the restore can itself be undone.
    pub fn restore_backup(
        &self,
        key: &str,
        id: &str,
        expected: Option<&str>,
    ) -> Result<SavedRules> {
        let text = self.backup_text(key, id)?;
        self.save_rules(key, &text, expected)
    }

    /// Add a profile with an empty rule file; returns it with its new key.
    pub fn create_profile(&self, title: &str, window_app: &str) -> Result<CustomProfile> {
        let (title, window_app) = clean_profile(title, window_app)?;
        let profile = {
            let _lock = self.lock()?;
            let mut list = self.custom_profiles()?;
            let taken: Vec<&str> = list.iter().map(|p| p.key.as_str()).collect();
            let profile = CustomProfile {
                key: profile_key(&title, &taken),
                title,
                window_app,
            };
            list.push(profile.clone());
            self.save_custom_profiles(&list)?;
            profile
        };
        // A leftover rule file from a deleted profile of the same name is reused.
        if self.load_text(&profile.key)?.is_none() {
            self.save_rules(&profile.key, &profile.starter_rules(), Some(NO_REVISION))?;
        }
        Ok(profile)
    }

    /// Rename a profile or point it at another app's window. Its key, rules
    /// and snapshots stay the same.
    pub fn update_profile(
        &self,
        key: &str,
        title: &str,
        window_app: &str,
    ) -> Result<CustomProfile> {
        let (title, window_app) = clean_profile(title, window_app)?;
        let _lock = self.lock()?;
        let mut list = self.custom_profiles()?;
        let Some(found) = list.iter_mut().find(|p| p.key == key) else {
            bail!("Unknown profile `{key}`");
        };
        found.title = title;
        found.window_app = window_app;
        let updated = found.clone();
        self.save_custom_profiles(&list)?;
        Ok(updated)
    }

    /// Remove a profile from the list and move its files to the trash.
    pub fn delete_profile(&self, key: &str) -> Result<()> {
        {
            let _lock = self.lock()?;
            let mut list = self.custom_profiles()?;
            let before = list.len();
            list.retain(|p| p.key != key);
            ensure!(list.len() < before, "Unknown profile `{key}`");
            self.save_custom_profiles(&list)?;
        }
        self.delete_profile_files(key)?;
        self.forget_profile(key)
    }

    /// When `profiles.json` last changed, so the panel can pick up profiles
    /// made or renamed by another process.
    pub fn profiles_modified(&self) -> Option<SystemTime> {
        fs::metadata(self.profiles_path()).ok()?.modified().ok()
    }
}

fn clean_profile(title: &str, window_app: &str) -> Result<(String, String)> {
    let title = title.trim();
    let window_app = window_app.trim();
    ensure!(!title.is_empty(), "Give the profile a name.");
    ensure!(title.chars().count() <= 60, "Use a shorter name.");
    ensure!(!window_app.is_empty(), "Pick the game window's app.");
    Ok((title.into(), window_app.into()))
}
