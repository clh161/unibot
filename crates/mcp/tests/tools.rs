//! Every tool called through a real MCP client against a temporary store.
use rmcp::{
    ClientHandler, ServiceExt,
    model::{CallToolRequestParams, ClientConfig},
    service::{RoleClient, RunningService},
};
use serde_json::{Value, json};
use std::path::PathBuf;
use unibot_mcp::UnibotServer;
use unibot_rules::RuleStore;

#[derive(Clone, Default)]
struct Client;
impl ClientHandler for Client {
    fn get_info(&self) -> ClientConfig {
        ClientConfig::default()
    }
}

struct Harness {
    client: RunningService<RoleClient, Client>,
    store: RuleStore,
    dir: PathBuf,
}

impl Harness {
    async fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("unibot-mcp-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = RuleStore::new(&dir);
        let (server_io, client_io) = tokio::io::duplex(1 << 20);
        let server = UnibotServer::new(store.clone());
        tokio::spawn(async move {
            if let Ok(service) = server.serve(server_io).await {
                let _ = service.waiting().await;
            }
        });
        let client = Client.serve(client_io).await.expect("client connects");
        Self { client, store, dir }
    }

    /// Call a tool; Ok with its JSON answer, Err with its error text.
    async fn call(&self, name: &str, args: Value) -> Result<Value, String> {
        let result = self
            .client
            .call_tool(
                CallToolRequestParams::new(name.to_string())
                    .with_arguments(args.as_object().cloned().unwrap_or_default()),
            )
            .await
            .map_err(|e| format!("protocol error: {e}"))?;
        let text = result
            .content
            .first()
            .and_then(|c| c.as_text())
            .map(|t| t.text.clone())
            .unwrap_or_default();
        if result.is_error == Some(true) {
            Err(text)
        } else {
            Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
        }
    }

    async fn ok(&self, name: &str, args: Value) -> Value {
        self.call(name, args)
            .await
            .unwrap_or_else(|e| panic!("{name} failed: {e}"))
    }

    async fn revision(&self, key: &str) -> String {
        self.ok("get_profile", json!({"key": key})).await["revision"]
            .as_str()
            .unwrap()
            .to_string()
    }

    async fn finish(self) {
        let _ = self.client.cancel().await;
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn pixel_rule(id: &str, enabled: bool) -> Value {
    json!({
        "id": id, "name": id, "enabled": enabled,
        "when": {"all": [{"pixel": {"point": {"x": 0.5, "y": 0.5}, "rgb": [10, 20, 30], "tolerance": 5}}]},
        "do": {"click": {"target": {"fixed": {"x": 0.5, "y": 0.5}}}}
    })
}

#[tokio::test]
async fn lists_the_tools_with_safety_hints() {
    let h = Harness::new("list").await;
    let tools = h.client.list_all_tools().await.unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_ref()).collect();
    for name in [
        "list_profiles",
        "get_profile",
        "get_schema",
        "create_profile",
        "update_profile",
        "delete_profile",
        "save_profile",
        "upsert_rule",
        "delete_rule",
        "set_rules_enabled",
        "reorder_rules",
        "upsert_screen",
        "delete_screen",
        "validate_profile",
        "list_backups",
        "restore_backup",
        "list_snapshots",
        "get_snapshot",
        "sample_pixels",
        "find_colour",
        "test_rules",
        "capture_window",
        "bot_status",
        "list_windows",
        "dry_run_live",
    ] {
        assert!(names.contains(&name), "missing {name}: {names:?}");
    }
    assert!(!names.iter().any(|n| n.contains("click")), "{names:?}");
    let hint = |name: &str| {
        tools
            .iter()
            .find(|t| t.name == name)
            .and_then(|t| t.annotations.clone())
            .unwrap_or_default()
    };
    assert_eq!(hint("get_profile").read_only_hint, Some(true));
    assert_eq!(hint("delete_profile").destructive_hint, Some(true));
    // The rule tool's input describes the rule format itself.
    let upsert = tools.iter().find(|t| t.name == "upsert_rule").unwrap();
    let schema = serde_json::to_string(&upsert.input_schema).unwrap();
    assert!(
        schema.contains("minPixels") && schema.contains("expectedRevision"),
        "{schema}"
    );
    let info = h.client.peer_info().unwrap();
    assert!(
        info.instructions
            .as_deref()
            .unwrap_or("")
            .contains("never click")
    );
    h.finish().await;
}

#[tokio::test]
async fn creates_a_profile_adds_rules_and_deletes_one() {
    let h = Harness::new("crud").await;
    let made = h
        .ok(
            "create_profile",
            json!({"title": "Tower Game", "windowApp": "Safari"}),
        )
        .await;
    assert_eq!(made["key"], "tower-game");
    let mut rev = made["revision"].as_str().unwrap().to_string();

    for id in ["a", "b", "c"] {
        let saved = h
            .ok(
                "upsert_rule",
                json!({"key": "tower-game", "rule": pixel_rule(id, true), "expectedRevision": rev}),
            )
            .await;
        rev = saved["revision"].as_str().unwrap().to_string();
    }
    // Insert before, and replace in place.
    let saved = h
        .ok(
            "upsert_rule",
            json!({"key": "tower-game", "rule": pixel_rule("first", false), "before": "a", "expectedRevision": rev}),
        )
        .await;
    rev = saved["revision"].as_str().unwrap().to_string();
    let ids = |profile: &Value| {
        profile["profile"]["rules"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    let got = h.ok("get_profile", json!({"key": "tower-game"})).await;
    assert_eq!(ids(&got), ["first", "a", "b", "c"]);

    let saved = h
        .ok(
            "delete_rule",
            json!({"key": "tower-game", "id": "b", "expectedRevision": rev}),
        )
        .await;
    rev = saved["revision"].as_str().unwrap().to_string();
    let saved = h
        .ok(
            "reorder_rules",
            json!({"key": "tower-game", "ids": ["c", "a", "first"], "expectedRevision": rev}),
        )
        .await;
    rev = saved["revision"].as_str().unwrap().to_string();
    assert!(
        h.call(
            "reorder_rules",
            json!({"key": "tower-game", "ids": ["c"], "expectedRevision": rev})
        )
        .await
        .unwrap_err()
        .contains("every rule id")
    );
    h.ok(
        "set_rules_enabled",
        json!({"key": "tower-game", "ids": ["first"], "enabled": true, "expectedRevision": rev}),
    )
    .await;

    // The panel's store sees exactly what the agent made.
    let profile = h.store.profile("tower-game", "").unwrap();
    let ids: Vec<&str> = profile.rules.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["c", "a", "first"]);
    assert!(profile.rules.iter().all(|r| r.enabled));
    let list = h.ok("list_profiles", json!({})).await;
    let tower = list
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["key"] == "tower-game")
        .unwrap();
    assert_eq!(
        (tower["rules"].as_u64(), tower["windowApp"].as_str()),
        (Some(3), Some("Safari"))
    );
    h.finish().await;
}

#[tokio::test]
async fn a_stale_revision_is_refused_with_reload_advice() {
    let h = Harness::new("stale").await;
    let rev = h.revision("my-game").await;
    h.ok(
        "upsert_rule",
        json!({"key": "my-game", "rule": pixel_rule("a", true), "expectedRevision": rev}),
    )
    .await;
    // The panel (or another agent) changed it meanwhile; the old revision fails.
    let error = h
        .call(
            "upsert_rule",
            json!({"key": "my-game", "rule": pixel_rule("b", true), "expectedRevision": rev}),
        )
        .await
        .unwrap_err();
    assert!(error.contains("Reload"), "{error}");
    assert_eq!(h.store.profile("my-game", "").unwrap().rules.len(), 1);
    h.finish().await;
}

#[tokio::test]
async fn bad_rules_and_unknown_profiles_are_refused() {
    let h = Harness::new("bad").await;
    let rev = h.revision("my-game").await;
    let mut outside = pixel_rule("off", true);
    outside["when"]["all"][0]["pixel"]["point"]["x"] = json!(1.5);
    let error = h
        .call(
            "upsert_rule",
            json!({"key": "my-game", "rule": outside, "expectedRevision": rev}),
        )
        .await
        .unwrap_err();
    assert!(error.contains("inside the window"), "{error}");
    let error = h
        .call("get_profile", json!({"key": "../etc"}))
        .await
        .unwrap_err();
    assert!(error.contains("Unknown profile"), "{error}");
    let valid = h
        .ok("validate_profile", json!({"profile": {"name": "x", "rules": [pixel_rule("a", true), pixel_rule("a", true)]}}))
        .await;
    assert_eq!(valid["valid"], true);
    assert!(valid["skipped"][0].as_str().unwrap().contains("used twice"));
    h.finish().await;
}

#[tokio::test]
async fn screens_in_use_cannot_be_deleted() {
    let h = Harness::new("screens").await;
    let mut rev = h.revision("my-game").await;
    let screen = json!({"id": "home", "name": "Home", "check": {"pixel": {"point": {"x": 0.1, "y": 0.1}, "rgb": [1, 2, 3]}}});
    rev = h
        .ok(
            "upsert_screen",
            json!({"key": "my-game", "screen": screen, "expectedRevision": rev}),
        )
        .await["revision"]
        .as_str()
        .unwrap()
        .into();
    let mut rule = pixel_rule("a", true);
    rule["screen"] = json!("home");
    rev = h
        .ok(
            "upsert_rule",
            json!({"key": "my-game", "rule": rule, "expectedRevision": rev}),
        )
        .await["revision"]
        .as_str()
        .unwrap()
        .into();
    let error = h
        .call(
            "delete_screen",
            json!({"key": "my-game", "id": "home", "expectedRevision": rev}),
        )
        .await
        .unwrap_err();
    assert!(error.contains("still used by a"), "{error}");
    rev = h
        .ok(
            "delete_rule",
            json!({"key": "my-game", "id": "a", "expectedRevision": rev}),
        )
        .await["revision"]
        .as_str()
        .unwrap()
        .into();
    h.ok(
        "delete_screen",
        json!({"key": "my-game", "id": "home", "expectedRevision": rev}),
    )
    .await;
    assert!(h.store.profile("my-game", "").unwrap().screens.is_empty());
    h.finish().await;
}

#[tokio::test]
async fn deleting_a_profile_needs_the_confirmation_token() {
    let h = Harness::new("delete").await;
    h.ok(
        "create_profile",
        json!({"title": "Gone", "windowApp": "Safari"}),
    )
    .await;
    let preview = h.ok("delete_profile", json!({"key": "gone"})).await;
    assert_eq!(preview["wouldDelete"]["key"], "gone");
    let token = preview["confirm"].as_str().unwrap().to_string();
    assert!(
        h.call(
            "delete_profile",
            json!({"key": "gone", "confirm": "del-wrong"})
        )
        .await
        .is_err()
    );
    // A token for one profile cannot delete another.
    assert!(
        h.call(
            "delete_profile",
            json!({"key": "my-game", "confirm": token})
        )
        .await
        .is_err()
    );
    let preview = h.ok("delete_profile", json!({"key": "gone"})).await;
    let token = preview["confirm"].as_str().unwrap().to_string();
    h.ok("delete_profile", json!({"key": "gone", "confirm": token}))
        .await;
    let keys: Vec<String> = h
        .store
        .custom_profiles()
        .unwrap()
        .into_iter()
        .map(|p| p.key)
        .collect();
    assert_eq!(keys, ["my-game"]);
    assert!(h.dir.join("trash").exists());
    h.finish().await;
}

#[tokio::test]
async fn every_change_can_be_undone_from_a_backup() {
    let h = Harness::new("undo").await;
    let rev = h.revision("my-game").await;
    let rev = h
        .ok(
            "upsert_rule",
            json!({"key": "my-game", "rule": pixel_rule("a", true), "expectedRevision": rev}),
        )
        .await["revision"]
        .as_str()
        .unwrap()
        .to_string();
    let rev = h
        .ok(
            "delete_rule",
            json!({"key": "my-game", "id": "a", "expectedRevision": rev}),
        )
        .await["revision"]
        .as_str()
        .unwrap()
        .to_string();
    let backups = h.ok("list_backups", json!({"key": "my-game"})).await;
    let newest = &backups[0];
    assert_eq!(newest["rules"], 1);
    h.ok(
        "restore_backup",
        json!({"key": "my-game", "backupId": newest["id"], "expectedRevision": rev}),
    )
    .await;
    assert_eq!(h.store.profile("my-game", "").unwrap().rules[0].id, "a");
    h.finish().await;
}

#[tokio::test]
async fn schema_and_rename() {
    let h = Harness::new("schema").await;
    let schema = h.ok("get_schema", json!({})).await;
    let text = schema.to_string();
    assert!(
        text.contains("minPixels") && text.contains("waitUntil"),
        "{text}"
    );
    assert!(schema["example"]["rules"].is_array());
    unibot_rules::RuleProfile::from_json(&schema["example"].to_string()).unwrap();
    h.ok(
        "update_profile",
        json!({"key": "my-game", "title": "Renamed"}),
    )
    .await;
    let profile = &h.store.custom_profiles().unwrap()[0];
    assert_eq!(
        (profile.title.as_str(), profile.window_app.as_str()),
        ("Renamed", "iPhone Mirroring")
    );
    h.finish().await;
}

/// A 200x400 snapshot (a 100x200 window on Retina): dark, with a green
/// button at the bottom and a gold badge top left.
fn save_snapshot(store: &RuleStore) {
    use image::{Rgba, RgbaImage};
    let mut img = RgbaImage::from_pixel(200, 400, Rgba([20, 20, 30, 255]));
    for y in 300..340 {
        for x in 60..140 {
            img.put_pixel(x, y, Rgba([30, 240, 90, 255]));
        }
    }
    for y in 20..40 {
        for x in 20..40 {
            img.put_pixel(x, y, Rgba([255, 200, 23, 255]));
        }
    }
    store
        .save_snapshot("my-game", &img, 100, 200, "snap-1", "Home")
        .unwrap();
}

#[tokio::test]
async fn reads_colours_and_finds_them_like_the_engine() {
    let h = Harness::new("vision").await;
    save_snapshot(&h.store);
    let list = h.ok("list_snapshots", json!({"key": "my-game"})).await;
    assert_eq!(list[0]["id"], "snap-1");
    assert_eq!(
        (list[0]["width"].as_u64(), list[0]["height"].as_u64()),
        (Some(100), Some(200))
    );

    let samples = h
        .ok(
            "sample_pixels",
            json!({"key": "my-game", "snapshotId": "snap-1", "points": [{"x": 0.5, "y": 0.8}, {"x": 0.15, "y": 0.075}], "radius": 2}),
        )
        .await;
    assert_eq!(samples[0]["rgb"], json!([30, 240, 90]));
    assert_eq!(samples[0]["hex"], "#1EF05A");
    assert_eq!(samples[1]["rgb"], json!([255, 200, 23]));

    let found = h
        .ok(
            "find_colour",
            json!({"key": "my-game", "snapshotId": "snap-1", "rgb": [30, 238, 92], "tolerance": 4}),
        )
        .await;
    assert_eq!(found["count"], 3200);
    let centre = &found["centre"];
    assert!(
        (centre["x"].as_f64().unwrap() - 0.5).abs() < 0.01,
        "{found}"
    );
    assert!(
        (centre["y"].as_f64().unwrap() - 0.8).abs() < 0.01,
        "{found}"
    );
    let none = h
        .ok(
            "find_colour",
            json!({"key": "my-game", "snapshotId": "snap-1", "rgb": [0, 0, 255], "tolerance": 4}),
        )
        .await;
    assert_eq!(none["count"], 0);
    assert!(none["nearest"].is_array());
    assert!(
        h.call(
            "sample_pixels",
            json!({"key": "my-game", "snapshotId": "nope", "points": []})
        )
        .await
        .unwrap_err()
        .contains("list_snapshots")
    );
    h.finish().await;
}

#[tokio::test]
async fn shows_a_snapshot_as_a_small_picture() {
    let h = Harness::new("picture").await;
    save_snapshot(&h.store);
    let result = h
        .client
        .call_tool(
            CallToolRequestParams::new("get_snapshot").with_arguments(
                json!({"key": "my-game", "snapshotId": "snap-1", "grid": true, "annotate": true, "maxSize": 100})
                    .as_object()
                    .cloned()
                    .unwrap(),
            ),
        )
        .await
        .unwrap();
    assert_ne!(result.is_error, Some(true));
    let info: Value = serde_json::from_str(&result.content[0].as_text().unwrap().text).unwrap();
    assert_eq!(info["picture"], json!([50, 100]));
    let image = result.content[1].as_image().expect("an image");
    assert_eq!(image.mime_type, "image/png");
    h.finish().await;
}

#[tokio::test]
async fn tests_a_draft_rule_and_explains_a_miss() {
    let h = Harness::new("test-rules").await;
    save_snapshot(&h.store);
    let rule = |rgb: [u8; 3]| {
        json!({"id": "go", "name": "Go", "when": {"all": [{"region": {"rect": {"x": 0.2, "y": 0.7, "width": 0.6, "height": 0.2}, "rgb": rgb, "tolerance": 6, "minPixels": 100}}]},
               "do": {"click": {"target": {"found": {"offset": {"x": 0, "y": 0}}}}}})
    };
    // A wrong colour: nothing fires, and the miss says what is nearest.
    let draft = json!({"name": "d", "rules": [rule([30, 200, 90])]});
    let tested = h
        .ok(
            "test_rules",
            json!({"key": "my-game", "draftProfile": draft}),
        )
        .await;
    let result = &tested[0]["result"];
    assert_eq!(result["fires"], Value::Null);
    let why = &result["rules"][0]["why"]["checks"][0];
    assert_eq!(
        (why["check"].as_str(), why["matching"].as_u64()),
        (Some("region"), Some(0))
    );
    assert_eq!(why["nearest"], json!([30, 240, 90]));

    // The right colour fires and clicks the button's centre.
    let draft = json!({"name": "d", "rules": [rule([30, 240, 90])]});
    let tested = h
        .ok(
            "test_rules",
            json!({"key": "my-game", "draftProfile": draft}),
        )
        .await;
    let result = &tested[0]["result"];
    assert_eq!(result["fires"], "go");
    assert!((result["click"]["y"].as_f64().unwrap() - 0.8).abs() < 0.01);
    // Nothing was saved.
    assert!(
        h.store
            .profile("my-game", r#"{"name":""}"#)
            .unwrap()
            .rules
            .is_empty()
    );
    h.finish().await;
}

#[tokio::test]
async fn live_tools_need_the_panel_and_say_when_an_edit_is_live() {
    let h = Harness::new("panel").await;
    let error = h.call("bot_status", json!({})).await.unwrap_err();
    assert!(error.contains("not open"), "{error}");
    let rev = h.revision("my-game").await;
    let saved = h
        .ok(
            "upsert_rule",
            json!({"key": "my-game", "rule": pixel_rule("a", true), "expectedRevision": rev}),
        )
        .await;
    assert!(saved.get("live").is_none());

    // A stand-in panel that is running my-game.
    unibot_mcp::link::serve(h.store.root(), |request| match request["op"].as_str() {
        Some("status") => Ok(json!({"running": true, "profile": "my-game"})),
        Some("windows") => Ok(json!(["Safari"])),
        _ => anyhow::bail!("Unknown request"),
    })
    .unwrap();
    let status = h.ok("bot_status", json!({})).await;
    assert_eq!(status["running"], true);
    assert_eq!(h.ok("list_windows", json!({})).await, json!(["Safari"]));
    let saved = h
        .ok(
            "set_rules_enabled",
            json!({"key": "my-game", "ids": ["a"], "enabled": false, "expectedRevision": saved["revision"]}),
        )
        .await;
    assert!(
        saved["live"].as_str().unwrap().contains("live now"),
        "{saved}"
    );
    h.finish().await;
}
