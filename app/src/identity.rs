//! Which Unibot this is: the released app, or a local dev build.
//!
//! Local builds (`cargo run`, an IDE) are "Unibot Dev" with an amber icon and
//! their own bundle identifier, so they are easy to tell apart from an
//! installed release in the Dock, and macOS keeps their permissions and window
//! layout separate. Release builds set `UNIBOT_RELEASE=1` at compile time
//! (see `.github/workflows/nightly.yml`). Profiles and rules are shared.

/// True when this binary was built for a release.
pub const RELEASE: bool = option_env!("UNIBOT_RELEASE").is_some();

/// The released app's bundle identifier, as in `tauri.conf.json`.
pub const RELEASE_BUNDLE_ID: &str = "dev.unibot.control-panel";

/// The name shown in the Dock, menu bar and System Settings.
pub const NAME: &str = if RELEASE { "Unibot" } else { "Unibot Dev" };

/// The bundle identifier macOS files permissions and preferences under.
pub const BUNDLE_ID: &str = if RELEASE {
    RELEASE_BUNDLE_ID
} else {
    "dev.unibot.control-panel.dev"
};

/// The 1024 px icon shown in the Dock while the app runs.
pub const DOCK_ICON: &[u8] = if RELEASE {
    include_bytes!("../icons/icon-1024.png")
} else {
    include_bytes!("../icons/icon-dev-1024.png")
};

/// Finder and the Dock read this resource even when the app is closed.
#[cfg(target_os = "macos")]
pub const BUNDLE_ICON: &[u8] = if RELEASE {
    include_bytes!("../icons/icon.icns")
} else {
    include_bytes!("../icons/icon-dev.icns")
};

#[cfg(any(target_os = "macos", test))]
/// `app/Info.plist` (the released app's) with this build's name and identifier.
pub fn info_plist() -> String {
    include_str!("../Info.plist")
        .replace(
            &format!("<string>{RELEASE_BUNDLE_ID}</string>"),
            &format!("<string>{BUNDLE_ID}</string>"),
        )
        .replace(
            "<string>Unibot</string>",
            &format!("<string>{NAME}</string>"),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn info_plist_carries_this_builds_identity() {
        let plist = info_plist();
        assert!(plist.contains(&format!(
            "<key>CFBundleIdentifier</key><string>{BUNDLE_ID}</string>"
        )));
        assert!(plist.contains(&format!("<key>CFBundleName</key><string>{NAME}</string>")));
        assert!(plist.contains(&format!(
            "<key>CFBundleDisplayName</key><string>{NAME}</string>"
        )));
        // The executable inside the bundle keeps its name.
        assert!(plist.contains("<key>CFBundleExecutable</key><string>unibot</string>"));
    }

    #[test]
    fn dev_builds_never_share_the_release_identity() {
        if !RELEASE {
            assert_ne!(BUNDLE_ID, RELEASE_BUNDLE_ID);
            assert_ne!(NAME, "Unibot");
        }
    }

    #[test]
    fn release_identity_matches_the_tauri_config() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(config["identifier"], RELEASE_BUNDLE_ID);
        assert_eq!(config["productName"], "Unibot");
    }
}
