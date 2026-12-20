use image::{Rgba, RgbaImage};
use std::path::PathBuf;
use unibot_rules::{PanelSettings, RuleProfile, RuleStore, start_profile};

const SAMPLE: &str = include_str!("../../../profiles/sample-idle-game.json");

fn temp_store(name: &str) -> (RuleStore, PathBuf) {
    let dir = std::env::temp_dir().join(format!("unibot-store-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    (RuleStore::new(&dir), dir)
}

#[test]
fn saved_rules_replace_the_bundled_file() {
    let (store, dir) = temp_store("rules");
    let empty = r#"{"name":"Empty","screens":[],"rules":[]}"#;
    assert!(store.load_text("sample-game").unwrap().is_none());
    assert_eq!(store.profile("sample-game", empty).unwrap().name, "Empty");

    let skipped = store.save_text("sample-game", SAMPLE).unwrap();
    assert!(skipped.is_empty(), "{skipped:?}");
    let saved = store.profile("sample-game", empty).unwrap();
    assert_eq!(saved, RuleProfile::from_json(SAMPLE).unwrap());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn unfinished_rules_are_saved_but_skipped_when_running() {
    let (store, dir) = temp_store("unfinished");
    let mut profile: serde_json::Value = serde_json::from_str(SAMPLE).unwrap();
    profile["rules"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "id": "rule-new", "name": "New rule", "enabled": true, "screen": null,
            "when": {"all": []}, "do": {"click": {"target": {"fixed": {"x": 0.5, "y": 0.5}}}},
            "then": "nothing", "cooldownMs": 0
        }));
    profile["screens"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "id": "screen-new", "name": "New screen", "check": {"all": []}
        }));
    let json = profile.to_string();
    let skipped = store.save_text("sample-game", &json).unwrap();
    assert_eq!(skipped, vec!["New rule: no checks yet".to_string()]);

    let saved = store.profile("sample-game", "{}").unwrap();
    assert_eq!(
        saved.rules.len(),
        RuleProfile::from_json(SAMPLE).unwrap().rules.len() + 1
    );
    let (runnable, _) = saved.runnable().unwrap();
    assert!(runnable.rules.iter().all(|rule| rule.id != "rule-new"));
    assert!(
        runnable
            .screens
            .iter()
            .all(|screen| screen.id != "screen-new")
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn snapshots_round_trip_and_reject_unsafe_names() {
    let (store, dir) = temp_store("snapshots");
    let image = RgbaImage::from_pixel(4, 8, Rgba([1, 2, 3, 255]));
    store
        .save_snapshot("sample-game", &image, 2, 4, "snap-2", "Second")
        .unwrap();
    store
        .save_snapshot("sample-game", &image, 2, 4, "snap-1", "First")
        .unwrap();
    let list = store.snapshots("sample-game").unwrap();
    assert_eq!(
        list.iter()
            .map(|(m, _)| m.name.as_str())
            .collect::<Vec<_>>(),
        ["First", "Second"]
    );
    assert_eq!((list[0].0.width, list[0].0.height), (2, 4));
    assert_eq!(image::open(&list[0].1).unwrap().to_rgba8(), image);

    store.delete_snapshot("sample-game", "snap-1").unwrap();
    assert_eq!(store.snapshots("sample-game").unwrap().len(), 1);

    assert!(store.load_text("../etc").is_err());
    assert!(
        store
            .save_snapshot("sample-game", &image, 2, 4, "../x", "x")
            .is_err()
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn custom_profiles_start_with_an_empty_starter_and_round_trip() {
    use unibot_rules::{CustomProfile, profile_key};
    let (store, dir) = temp_store("profiles");
    assert_eq!(
        store.custom_profiles().unwrap(),
        vec![CustomProfile::starter()]
    );

    let mine = CustomProfile {
        key: "my-game".into(),
        title: "My Game".into(),
        window_app: "Safari".into(),
    };
    store
        .save_custom_profiles(std::slice::from_ref(&mine))
        .unwrap();
    assert_eq!(store.custom_profiles().unwrap(), vec![mine]);
    store.save_custom_profiles(&[]).unwrap();
    assert!(
        store.custom_profiles().unwrap().is_empty(),
        "an emptied list stays empty"
    );

    store.save_text("my-game", SAMPLE).unwrap();
    let image = RgbaImage::from_pixel(2, 2, Rgba([0, 0, 0, 255]));
    store
        .save_snapshot("my-game", &image, 2, 2, "snap-1", "x")
        .unwrap();
    store.delete_profile_files("my-game").unwrap();
    assert!(store.load_text("my-game").unwrap().is_none());
    assert!(store.snapshots("my-game").unwrap().is_empty());

    assert_eq!(profile_key("Test Game!", &[]), "test-game");
    assert_eq!(
        profile_key("  Tower  Defense 2 ", &["tower-defense-2"]),
        "tower-defense-2-2"
    );
    assert_eq!(profile_key("!!!", &[]), "profile");
    let bad = CustomProfile {
        key: "../x".into(),
        title: "x".into(),
        window_app: "x".into(),
    };
    assert!(store.save_custom_profiles(&[bad]).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn profile_keys_are_file_safe_for_any_title() {
    use unibot_rules::profile_key;
    let (store, dir) = temp_store("keys");
    assert_eq!(profile_key("Ünïcode Gäme", &[]), "n-code-g-me");
    assert_eq!(profile_key("", &[]), "profile");
    assert_eq!(
        profile_key("Sample Game", &["sample-game", "sample-game-2"]),
        "sample-game-3"
    );
    assert_eq!(profile_key(&"a".repeat(100), &[]).len(), 40);
    for title in ["../../etc", "A/B\\C", "  ", "Ω", "x.json"] {
        let key = profile_key(title, &[]);
        assert!(store.load_text(&key).is_ok(), "{title:?} -> {key:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn profiles_file_is_camel_case_and_bad_files_are_refused() {
    use unibot_rules::CustomProfile;
    let (store, dir) = temp_store("profiles-file");
    let path = dir.join("profiles.json");
    store
        .save_custom_profiles(&[CustomProfile::starter()])
        .unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        text.contains(r#""windowApp": "iPhone Mirroring""#),
        "{text}"
    );

    // A hand-edited file with an unsafe key, or that is not JSON, is refused.
    std::fs::write(&path, r#"[{"key":"../x","title":"x","windowApp":"y"}]"#).unwrap();
    assert!(store.custom_profiles().is_err());
    std::fs::write(&path, "not json").unwrap();
    let error = store.custom_profiles().unwrap_err().to_string();
    assert!(error.contains("profiles.json is not valid"), "{error}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_new_profile_starts_from_an_empty_rule_file() {
    use unibot_rules::CustomProfile;
    let (store, dir) = temp_store("starter");
    let profile = CustomProfile {
        key: "new-game".into(),
        title: "New game".into(),
        window_app: "Safari".into(),
    };
    assert!(store.modified("new-game").is_none());
    let skipped = store
        .save_text(&profile.key, &profile.starter_rules())
        .unwrap();
    assert!(skipped.is_empty());
    assert!(store.modified("new-game").is_some());
    let saved = store.profile("new-game", "{}").unwrap();
    assert_eq!(saved.name, "New game");
    assert!(saved.rules.is_empty() && saved.screens.is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn invalid_json_keeps_the_saved_rules() {
    let (store, dir) = temp_store("invalid");
    store.save_text("game", SAMPLE).unwrap();
    let error = store.save_text("game", "{").unwrap_err().to_string();
    assert!(error.contains("not valid JSON"), "{error}");
    assert_eq!(
        store.profile("game", "{}").unwrap(),
        RuleProfile::from_json(SAMPLE).unwrap()
    );
    assert!(!dir.join("rules/game.tmp").exists());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn snapshots_are_kept_per_profile_and_need_their_png() {
    let (store, dir) = temp_store("snapshot-edges");
    let image = RgbaImage::from_pixel(2, 2, Rgba([9, 9, 9, 255]));
    for key in ["game", "other"] {
        store
            .save_snapshot(key, &image, 1, 1, "snap-1", "S")
            .unwrap();
    }
    store
        .save_snapshot("game", &image, 1, 1, "snap-2", "T")
        .unwrap();
    assert_eq!(store.snapshots("game").unwrap().len(), 2);
    assert_eq!(store.snapshots("other").unwrap().len(), 1);

    // A capture whose PNG is gone is not listed.
    std::fs::remove_file(dir.join("snapshots/game/snap-1.png")).unwrap();
    assert_eq!(store.snapshots("game").unwrap().len(), 1);

    // Deleting twice is fine; a window with no size is refused.
    store.delete_snapshot("game", "snap-2").unwrap();
    store.delete_snapshot("game", "snap-2").unwrap();
    assert!(
        store
            .save_snapshot("game", &image, 0, 1, "snap-3", "x")
            .is_err()
    );
    assert!(store.delete_snapshot("game", "../x").is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn deleting_a_profile_leaves_other_profiles_alone() {
    let (store, dir) = temp_store("delete-one");
    let image = RgbaImage::from_pixel(1, 1, Rgba([0, 0, 0, 255]));
    for key in ["gone", "kept"] {
        store.save_text(key, SAMPLE).unwrap();
        store
            .save_snapshot(key, &image, 1, 1, "snap-1", "S")
            .unwrap();
    }
    store.delete_profile_files("gone").unwrap();
    assert!(!dir.join("snapshots/gone").exists());
    assert!(store.load_text("kept").unwrap().is_some());
    assert_eq!(store.snapshots("kept").unwrap().len(), 1);
    // Again, or for a profile that never saved anything, is fine.
    store.delete_profile_files("gone").unwrap();
    store.delete_profile_files("never").unwrap();
    assert!(store.delete_profile_files("../kept").is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn data_dir_can_be_moved_with_an_env_var() {
    // The only test in this binary that reads UNIBOT_DATA_DIR.
    let dir = std::env::temp_dir().join("unibot-data-dir-override");
    unsafe { std::env::set_var("UNIBOT_DATA_DIR", &dir) };
    assert_eq!(RuleStore::default_location().unwrap().root(), dir);
    unsafe { std::env::remove_var("UNIBOT_DATA_DIR") };
    #[cfg(windows)]
    if let Some(app_data) = std::env::var_os("APPDATA") {
        assert_eq!(
            RuleStore::default_location().unwrap().root(),
            std::path::Path::new(&app_data).join("Unibot")
        );
    }
    #[cfg(not(windows))]
    if let Some(home) = std::env::var_os("HOME") {
        assert_eq!(
            RuleStore::default_location().unwrap().root(),
            std::path::Path::new(&home).join("Library/Application Support/Unibot")
        );
    }
}

#[test]
fn existing_rule_files_become_profiles_before_profiles_json_is_saved() {
    use unibot_rules::CustomProfile;
    let (store, dir) = temp_store("from-rules");
    store.save_text("tower-game", SAMPLE).unwrap();
    store
        .save_text("blank", r#"{"name":"","screens":[],"rules":[]}"#)
        .unwrap();
    assert_eq!(
        store.custom_profiles().unwrap(),
        vec![
            CustomProfile {
                key: "blank".into(),
                title: "blank".into(),
                window_app: "iPhone Mirroring".into(),
            },
            CustomProfile {
                key: "tower-game".into(),
                title: "Sample idle game".into(),
                window_app: "iPhone Mirroring".into(),
            },
        ]
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn last_profile_is_remembered_between_launches() {
    let (store, dir) = temp_store("settings");
    assert_eq!(store.settings(), PanelSettings::default());

    store.save_last_profile(Some("farm")).unwrap();
    // A new store on the same folder is what the next launch sees.
    let next_launch = RuleStore::new(&dir);
    assert_eq!(next_launch.settings().last_profile.as_deref(), Some("farm"));

    store.save_last_profile(Some("")).unwrap();
    assert_eq!(next_launch.settings().last_profile, None);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn bad_or_partial_settings_files_fall_back_to_defaults() {
    let (store, dir) = temp_store("bad-settings");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("settings.json"), "not json").unwrap();
    assert_eq!(store.settings(), PanelSettings::default());

    // Fields added by a newer version are ignored, missing ones defaulted.
    std::fs::write(dir.join("settings.json"), r#"{"future": 1}"#).unwrap();
    assert_eq!(store.settings(), PanelSettings::default());
    store.save_last_profile(Some("farm")).unwrap();
    assert_eq!(store.settings().last_profile.as_deref(), Some("farm"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn launch_opens_the_last_profile_or_falls_back() {
    let keys = ["my-game", "farm", "mine"];
    // Last selected profile wins.
    assert_eq!(start_profile(None, Some("farm"), &keys), Some("farm"));
    // A command-line choice beats the saved one.
    assert_eq!(
        start_profile(Some("mine"), Some("farm"), &keys),
        Some("mine")
    );
    // A deleted (or unknown) profile falls back to the first one.
    assert_eq!(start_profile(None, Some("deleted"), &keys), Some("my-game"));
    assert_eq!(
        start_profile(Some("typo"), Some("farm"), &keys),
        Some("farm")
    );
    // Nothing saved: the first profile; no profiles at all: none.
    assert_eq!(start_profile(None, None, &keys), Some("my-game"));
    assert_eq!(start_profile(None, Some("farm"), &[]), None);
}

#[test]
fn tab_and_snapshot_choices_are_remembered_and_forgotten_with_the_profile() {
    let (store, dir) = temp_store("prefs");
    store.save_last_profile(Some("farm")).unwrap();
    store.save_last_tab("rules").unwrap();
    assert!(store.save_last_tab("settings").is_err());
    store.save_snapshot_choice("farm", Some("snap-1")).unwrap();
    store.save_snapshot_choice("mine", Some("snap-9")).unwrap();
    assert!(store.save_snapshot_choice("farm", Some("../x")).is_err());

    let next_launch = RuleStore::new(&dir).settings();
    assert_eq!(next_launch.last_profile.as_deref(), Some("farm"));
    assert_eq!(next_launch.last_tab.as_deref(), Some("rules"));
    assert_eq!(
        next_launch.snapshots.get("farm").map(String::as_str),
        Some("snap-1")
    );

    store.save_snapshot_choice("mine", None).unwrap();
    store.forget_profile("farm").unwrap();
    let settings = store.settings();
    assert!(settings.snapshots.is_empty());
    assert_eq!(settings.last_profile, None);
    assert_eq!(settings.last_tab.as_deref(), Some("rules"));
    std::fs::remove_dir_all(dir).unwrap();
}

fn one_rule(id: &str) -> String {
    format!(
        r#"{{"name":"P","rules":[{{"id":"{id}","name":"{id}","when":{{"pixel":{{"point":{{"x":0.5,"y":0.5}},"rgb":[1,2,3]}}}},"do":{{"click":{{"target":{{"fixed":{{"x":0.5,"y":0.5}}}}}}}}}}]}}"#
    )
}

#[test]
fn a_write_from_a_stale_revision_is_refused_and_changes_nothing() {
    use unibot_rules::{NO_REVISION, StaleRevision};
    let (store, dir) = temp_store("stale");
    assert_eq!(store.revision("game").unwrap(), NO_REVISION);
    let first = store
        .save_rules("game", &one_rule("a"), Some(NO_REVISION))
        .unwrap();
    assert_ne!(first.revision, NO_REVISION);
    assert_eq!(store.revision("game").unwrap(), first.revision);

    // Someone else (an AI client) saves on top of the same revision.
    let theirs = store
        .save_rules("game", &one_rule("b"), Some(&first.revision))
        .unwrap();
    // The Rules tab, still on the first revision, is refused.
    let error = store
        .save_rules("game", &one_rule("c"), Some(&first.revision))
        .unwrap_err();
    let stale = error.downcast_ref::<StaleRevision>().expect("stale error");
    assert_eq!(stale.current, theirs.revision);
    assert!(error.to_string().contains("Reload"), "{error}");
    assert_eq!(store.profile("game", "").unwrap().rules[0].id, "b");

    // Without a revision (Keep mine) the write goes through.
    store.save_rules("game", &one_rule("c"), None).unwrap();
    assert_eq!(store.profile("game", "").unwrap().rules[0].id, "c");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_same_profile_saved_twice_keeps_its_revision_and_makes_no_backup() {
    let (store, dir) = temp_store("same");
    let a = store.save_rules("game", &one_rule("a"), None).unwrap();
    // Key order and spacing do not matter: the file is written canonically.
    let spaced = one_rule("a").replace(',', ", ");
    let b = store
        .save_rules("game", &spaced, Some(&a.revision))
        .unwrap();
    assert_eq!(a.revision, b.revision);
    assert!(store.backups("game").unwrap().is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn every_change_is_backed_up_capped_and_restorable() {
    let (store, dir) = temp_store("backups");
    store.save_rules("game", &one_rule("r0"), None).unwrap();
    let total = RuleStore::BACKUPS_KEPT + 5;
    for n in 1..=total {
        store
            .save_rules("game", &one_rule(&format!("r{n}")), None)
            .unwrap();
    }
    let backups = store.backups("game").unwrap();
    assert_eq!(backups.len(), RuleStore::BACKUPS_KEPT);
    // Newest first: the newest backup holds the rules from just before the last save.
    let newest = &backups[0];
    assert_eq!(newest.rules, 1);
    let text = store.backup_text("game", &newest.id).unwrap();
    assert!(text.contains(&format!("r{}", total - 1)), "{text}");
    let oldest = backups.last().unwrap();
    let text = store.backup_text("game", &oldest.id).unwrap();
    assert!(text.contains("\"r5\""), "{text}");

    // Restoring is a normal write, refused when stale and itself backed up.
    assert!(
        store
            .restore_backup("game", &newest.id, Some("not-current"))
            .is_err()
    );
    let current = store.revision("game").unwrap();
    store
        .restore_backup("game", &newest.id, Some(&current))
        .unwrap();
    assert_eq!(
        store.profile("game", "").unwrap().rules[0].id,
        format!("r{}", total - 1)
    );
    let after = store.backups("game").unwrap();
    assert!(
        store
            .backup_text("game", &after[0].id)
            .unwrap()
            .contains(&format!("\"r{total}\""))
    );
    assert!(store.backup_text("game", "../x").is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn edits_from_many_threads_are_never_lost() {
    use unibot_rules::{Rule, StaleRevision};
    let (store, dir) = temp_store("threads");
    store.save_rules("game", &one_rule("seed"), None).unwrap();
    let template: Rule = RuleProfile::from_json(&one_rule("x")).unwrap().rules[0].clone();
    std::thread::scope(|scope| {
        for t in 0..4 {
            let store = store.clone();
            let template = template.clone();
            scope.spawn(move || {
                for n in 0..10 {
                    // Read-modify-write, retrying when someone else got there first.
                    loop {
                        let current = store.revision("game").unwrap();
                        let result = store.edit_rules("game", Some(&current), |profile| {
                            let mut rule = template.clone();
                            rule.id = format!("t{t}-{n}");
                            profile.rules.push(rule);
                            Ok(())
                        });
                        match result {
                            Ok(_) => break,
                            Err(e) if e.downcast_ref::<StaleRevision>().is_some() => continue,
                            Err(e) => panic!("{e:#}"),
                        }
                    }
                }
            });
        }
    });
    assert_eq!(store.profile("game", "").unwrap().rules.len(), 41);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn profiles_are_made_renamed_and_deleted_to_the_trash() {
    let (store, dir) = temp_store("profile-crud");
    let made = store.create_profile("  Tower Game ", " Safari ").unwrap();
    assert_eq!(
        (
            made.key.as_str(),
            made.title.as_str(),
            made.window_app.as_str()
        ),
        ("tower-game", "Tower Game", "Safari")
    );
    // The starter profile is kept alongside the new one.
    let keys = |store: &RuleStore| {
        store
            .custom_profiles()
            .unwrap()
            .into_iter()
            .map(|p| p.key)
            .collect::<Vec<_>>()
    };
    assert_eq!(keys(&store), ["my-game", "tower-game"]);
    assert!(store.profile("tower-game", "").unwrap().rules.is_empty());
    assert!(store.create_profile(" ", "Safari").is_err());
    assert!(store.create_profile("x", " ").is_err());

    let renamed = store
        .update_profile("tower-game", "Renamed", "Preview")
        .unwrap();
    assert_eq!(renamed.title, "Renamed");
    assert!(store.update_profile("missing", "A", "B").is_err());

    store
        .save_rules("tower-game", &one_rule("keep"), None)
        .unwrap();
    let image = RgbaImage::from_pixel(1, 1, Rgba([0, 0, 0, 255]));
    store
        .save_snapshot("tower-game", &image, 1, 1, "snap-1", "S")
        .unwrap();
    store
        .save_snapshot_choice("tower-game", Some("snap-1"))
        .unwrap();
    store.delete_profile("tower-game").unwrap();
    assert_eq!(keys(&store), ["my-game"]);
    assert!(store.load_text("tower-game").unwrap().is_none());
    assert!(store.snapshots("tower-game").unwrap().is_empty());
    assert!(!store.settings().snapshots.contains_key("tower-game"));
    assert!(store.delete_profile("tower-game").is_err());

    // The files are in the trash, not gone.
    let bins: Vec<_> = std::fs::read_dir(dir.join("trash"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    assert_eq!(bins.len(), 1);
    assert!(
        std::fs::read_to_string(bins[0].join("rules.json"))
            .unwrap()
            .contains("keep")
    );
    assert!(bins[0].join("snapshots/snap-1.png").exists());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn large_templates_save_reload_and_match_at_the_size_limit() {
    use unibot_rules::{Check, FrameEvaluator};
    let (store, dir) = temp_store("large-template");
    for (width, height) in [(1024, 32), (32, 1024), (1025, 32), (32, 1025)] {
        let mut profile = RuleProfile::from_json(SAMPLE).unwrap();
        profile.screens[0].check = Check::Template {
            width,
            height,
            rgb: vec![120; (width * height * 3) as usize],
            tolerance: 0,
            id: None,
        };
        let json = profile.to_json().unwrap();
        if width.max(height) > 1024 {
            assert!(store.save_text("icons", &json).is_err());
            continue;
        }
        assert!(store.save_text("icons", &json).unwrap().is_empty());
        let saved = store.profile("icons", "{}").unwrap();
        assert_eq!(saved, profile);
        let frame = RgbaImage::from_pixel(width, height, Rgba([120, 120, 120, 255]));
        let result = FrameEvaluator::new(&frame, &saved).check(&saved.screens[0].check);
        assert_eq!(result.found, Some(unibot_core::Point::new(0.5, 0.5)));
    }
    std::fs::remove_dir_all(dir).unwrap();
}
