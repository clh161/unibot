use crate::cli::PanelGame;
use anyhow::{Result, bail};
use unibot_platform_macos::{Desktop, WindowInfo};

/// The profile's only game window.
pub fn game_window(game: PanelGame) -> Result<WindowInfo> {
    let windows = Desktop::windows()?;
    let candidates: Vec<_> = windows
        .iter()
        .filter(|w| game.matches_window_app(&w.app))
        .collect();
    match candidates.as_slice() {
        [window] => Ok((*window).clone()),
        [] => bail!("Open the {} game window.", game.title()),
        _ => bail!(
            "Multiple {} windows found; leave one game window open.",
            game.title()
        ),
    }
}

/// Apps with a visible window, for the New profile window picker.
pub fn window_apps() -> Result<Vec<String>> {
    let mut apps: Vec<String> = Desktop::windows()?
        .into_iter()
        .map(|w| w.app)
        .filter(|app| !app.is_empty() && !app.eq_ignore_ascii_case("unibot"))
        .collect();
    apps.sort_by_key(|a| a.to_lowercase());
    apps.dedup();
    Ok(apps)
}
