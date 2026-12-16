use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "unibot",
    version,
    about = "Click macOS app windows by colour rules you build in a control panel."
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,
}

/// The profile selected in the control panel: a colour-rule profile the user
/// made in the panel (see `custom`), or none before the first one is made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PanelGame {
    /// No profile yet (all were deleted): make one with New profile.
    #[default]
    None,
    /// Key of a user profile.
    Custom(&'static str),
}

impl PanelGame {
    /// Every profile, in the order shown in the panel's profile picker.
    pub fn all() -> Vec<Self> {
        crate::custom::list()
            .into_iter()
            .map(|e| Self::Custom(e.key))
            .collect()
    }

    /// Stable name used on the command line and in saved preferences.
    pub fn key(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Custom(key) => key,
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        crate::custom::get(key).map(|e| Self::Custom(e.key))
    }

    fn entry(self) -> Option<crate::custom::Entry> {
        match self {
            Self::Custom(key) => crate::custom::get(key),
            Self::None => None,
        }
    }

    pub fn subtitle(self) -> &'static str {
        self.entry().map_or("Colour rules", |e| e.subtitle)
    }

    /// The macOS app whose window this profile watches.
    pub fn window_app(self) -> Option<&'static str> {
        self.entry().map(|e| e.window_app)
    }

    pub fn matches_window_app(self, app: &str) -> bool {
        self.window_app()
            .is_some_and(|want| app.eq_ignore_ascii_case(want))
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::None => "No profile",
            Self::Custom(_) => self.entry().map_or("Deleted profile", |e| e.title),
        }
    }

    /// The empty rule file the Rules tab starts from before any are saved.
    pub fn starter_rules(self) -> String {
        unibot_rules::CustomProfile {
            key: self.key().into(),
            title: self.title().into(),
            window_app: self.window_app().unwrap_or_default().into(),
        }
        .starter_rules()
    }

    pub fn ready_message(self) -> String {
        match self {
            Self::None => "Make a profile with New profile to start.".into(),
            Self::Custom(_) => format!(
                "Ready. Open {} in {}.",
                self.title(),
                self.window_app().unwrap_or("its app")
            ),
        }
    }
}

#[derive(Subcommand)]
pub enum Command {
    /// Open the native control panel to pick a profile and Run/Pause it
    /// (also the default without arguments).
    Gui {
        /// Profile key selected when the panel opens; defaults to the last
        /// one used.
        #[arg(long, alias = "game")]
        profile: Option<String>,
        /// Check rules and log what would be clicked, without clicking.
        #[arg(long)]
        preview: bool,
    },
    /// Check macOS permissions without requesting or changing them.
    Doctor,
    /// List visible application windows and their IDs.
    Windows,
    /// Save one window screenshot; never clicks.
    Capture {
        /// Window ID from `windows`.
        #[arg(long)]
        window: u32,
        #[arg(long, default_value = "outputs/capture.png")]
        output: PathBuf,
    },
    /// Time window screenshots of different sizes for a profile's window
    /// (full window, the area its rules check, 100×100, 2×2); never clicks.
    BenchCapture {
        /// Profile key, as in `rules/<key>.json`.
        #[arg(long)]
        profile: String,
        /// Screenshots per size.
        #[arg(long, default_value_t = 100)]
        samples: usize,
    },
}

/// The default floor between screen checks. A check itself takes about
/// 20 ms, so this rarely binds; it stops a runaway loop.
pub const DEFAULT_INTERVAL_MS: u64 = 10;

/// How the panel's worker watches a profile's window.
#[derive(Clone)]
pub struct WatchArgs {
    pub window: Option<u32>,
    /// Execute clicks; preview only logs them.
    pub live: bool,
    /// Send clicks directly to the target window without moving the pointer or focusing it.
    pub background: bool,
    /// Keep watching until stopped, retrying capture errors without a time limit.
    pub forever: bool,
    /// Automatically stop after this many seconds unless `forever`.
    pub seconds: u64,
    /// Shortest time between two screen checks; a check can take longer.
    pub interval_ms: u64,
}

impl WatchArgs {
    pub fn for_panel(preview: bool) -> Self {
        Self {
            window: None,
            live: !preview,
            background: true,
            forever: true,
            seconds: 60,
            interval_ms: DEFAULT_INTERVAL_MS,
        }
    }
}
