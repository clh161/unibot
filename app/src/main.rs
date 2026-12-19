// Windows release builds open only the panel window, without a console
// window behind it. Commands run from a terminal reattach to it (see main).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod cli;
mod connect_ai;
mod control;
mod custom;
mod gui;
mod hotkey;
mod identity;
mod link;
mod report;
mod watch;
mod window;

use anyhow::Result;
use clap::Parser;
use cli::{Cli, Command};
use report::{print_json, save_image};
use serde_json::json;
use unibot_platform::{Desktop, accessibility_allowed, screen_recording_allowed};

/// What `doctor` says each mode needs on this OS.
#[cfg(target_os = "macos")]
const NEEDS: [&str; 2] = [
    "Screen Recording",
    "Screen Recording + Accessibility; windows are clicked without focus or pointer movement",
];
#[cfg(not(target_os = "macos"))]
const NEEDS: [&str; 2] = [
    "nothing",
    "nothing; windows are clicked with posted mouse messages, without focus or pointer movement (UNIBOT_CLICK_MODE=foreground clicks in front instead). Apps running as administrator need Unibot run as administrator too",
];

fn main() -> Result<()> {
    let command = Cli::parse().command;
    // MCP talks over the pipes its client gave it; a console would only get in the way.
    if command.is_some() && !matches!(command, Some(Command::Mcp)) {
        unibot_platform::attach_parent_console();
    }
    match command.unwrap_or(Command::Gui {
        profile: None,
        preview: false,
    }) {
        Command::Gui { profile, preview } => gui::run(profile, preview)?,
        Command::Mcp => unibot_mcp::serve_stdio(unibot_rules::RuleStore::default_location()?)?,
        Command::Doctor => print_json(&json!({
            "platform": std::env::consts::OS,
            "screen_recording": screen_recording_allowed(),
            "accessibility": accessibility_allowed(),
            "preview_needs": NEEDS[0],
            "live_needs": NEEDS[1],
            "click_mode": format!("{:?}", unibot_platform::win32_logic::ClickMode::from_env()),
        }))?,
        Command::Windows => print_json(&Desktop::windows()?)?,
        Command::Capture { window, output } => {
            let id = watch::select_window(Some(window))?;
            let capture = Desktop::capture(id)?;
            save_image(&capture.image, &output)?;
            print_json(
                &json!({"window": capture.window, "image": output, "width": capture.image.width(), "height": capture.image.height()}),
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn panel_can_open_with_a_profile_preselected_or_restore_the_last_one() {
        for flag in ["--profile", "--game"] {
            let Some(Command::Gui { profile, .. }) =
                Cli::try_parse_from(["unibot", "gui", flag, "my-game"])
                    .unwrap()
                    .command
            else {
                panic!("expected gui");
            };
            assert_eq!(profile.as_deref(), Some("my-game"));
        }
        let Some(Command::Gui { profile, .. }) =
            Cli::try_parse_from(["unibot", "gui"]).unwrap().command
        else {
            panic!("expected gui");
        };
        assert_eq!(profile, None);
    }

    #[test]
    fn unknown_profile_keys_are_not_found() {
        assert_eq!(cli::PanelGame::from_key("unknown"), None);
        assert_eq!(cli::PanelGame::from_key(""), None);
    }

    #[test]
    fn no_arguments_open_the_panel_and_preview_panel_is_explicit() {
        assert!(Cli::try_parse_from(["unibot"]).unwrap().command.is_none());
        let Some(Command::Gui { preview, .. }) =
            Cli::try_parse_from(["unibot", "gui", "--preview"])
                .unwrap()
                .command
        else {
            panic!("expected gui");
        };
        assert!(preview);
    }

    #[test]
    fn panel_profile_runs_continuously_in_background_every_10ms() {
        for preview in [false, true] {
            let args = cli::WatchArgs::for_panel(preview);
            assert_eq!(args.live, !preview);
            assert!(args.background && args.forever);
            assert_eq!(args.interval_ms, 10);
        }
    }

    #[test]
    fn mcp_is_a_subcommand() {
        assert!(matches!(
            Cli::try_parse_from(["unibot", "mcp"]).unwrap().command,
            Some(Command::Mcp)
        ));
    }

    #[test]
    fn removed_game_commands_are_refused() {
        for command in ["watch", "inspect"] {
            assert!(Cli::try_parse_from(["unibot", command]).is_err());
        }
    }
}
