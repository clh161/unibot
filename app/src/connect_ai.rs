//! "Connect AI": how to start `unibot mcp` from Claude Code or Claude
//! Desktop, with this copy of Unibot's real path filled in, and adding the
//! Claude Desktop entry for the user when they ask.
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// The MCP server's name in AI clients.
const SERVER: &str = "unibot";

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AiSetup {
    /// This Unibot executable, which also serves `unibot mcp`.
    pub command: String,
    /// One line for a terminal: adds Unibot to Claude Code.
    pub claude_code: String,
    /// The Claude Desktop config file.
    pub desktop_config: String,
    /// The entry to put under `mcpServers` in that file.
    pub desktop_entry: String,
    /// Whether that file already starts this Unibot.
    pub desktop_connected: bool,
}

fn desktop_config_path() -> Result<PathBuf> {
    #[cfg(windows)]
    {
        let app_data = std::env::var_os("APPDATA").context("APPDATA is not set")?;
        Ok(Path::new(&app_data).join("Claude/claude_desktop_config.json"))
    }
    #[cfg(not(windows))]
    {
        let home = std::env::var_os("HOME").context("HOME is not set")?;
        Ok(Path::new(&home).join("Library/Application Support/Claude/claude_desktop_config.json"))
    }
}

fn entry(command: &str) -> Value {
    json!({ "command": command, "args": ["mcp"] })
}

/// Quote a path for the user's shell when it has spaces.
fn shell_quote(path: &str) -> String {
    if path.contains([' ', '\'', '"', '(', ')']) {
        if cfg!(windows) {
            format!("\"{path}\"")
        } else {
            format!("'{}'", path.replace('\'', r"'\''"))
        }
    } else {
        path.to_string()
    }
}

pub fn setup_for(command: &str, config_path: &Path, config: Option<&str>) -> AiSetup {
    let connected = config
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
        .is_some_and(|json| json["mcpServers"][SERVER] == entry(command));
    AiSetup {
        command: command.into(),
        claude_code: format!(
            "claude mcp add --scope user {SERVER} -- {} mcp",
            shell_quote(command)
        ),
        desktop_config: config_path.display().to_string(),
        desktop_entry: serde_json::to_string_pretty(&json!({ SERVER: entry(command) }))
            .unwrap_or_default(),
        desktop_connected: connected,
    }
}

/// The Claude Desktop config with Unibot's entry added or updated; every
/// other setting and server is kept.
pub fn with_desktop_entry(config: Option<&str>, command: &str) -> Result<String> {
    let mut json = match config.map(str::trim).filter(|t| !t.is_empty()) {
        Some(text) => serde_json::from_str::<Value>(text)
            .context("The Claude Desktop config is not valid JSON; fix or remove it first")?,
        None => json!({}),
    };
    ensure!(
        json.is_object(),
        "The Claude Desktop config is not a JSON object"
    );
    if !json["mcpServers"].is_object() {
        json["mcpServers"] = json!({});
    }
    json["mcpServers"][SERVER] = entry(command);
    Ok(serde_json::to_string_pretty(&json)? + "\n")
}

fn this_exe() -> Result<String> {
    Ok(std::env::current_exe()
        .context("Cannot locate the Unibot executable")?
        .display()
        .to_string())
}

pub fn setup() -> Result<AiSetup> {
    let path = desktop_config_path()?;
    let config = std::fs::read_to_string(&path).ok();
    Ok(setup_for(&this_exe()?, &path, config.as_deref()))
}

/// Add Unibot to Claude Desktop's config. The old file is kept beside it as
/// `.bak`. Claude Desktop reads it when it next starts.
pub fn connect_desktop() -> Result<AiSetup> {
    let path = desktop_config_path()?;
    let old = std::fs::read_to_string(&path).ok();
    let new = with_desktop_entry(old.as_deref(), &this_exe()?)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if let Some(old) = &old {
        std::fs::write(path.with_extension("json.bak"), old)?;
    }
    std::fs::write(&path, &new).with_context(|| format!("Cannot write {}", path.display()))?;
    setup()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_code_line_quotes_paths_with_spaces() {
        let setup = setup_for(
            "/Users/me/Unibot Dev.app/Contents/MacOS/unibot",
            Path::new("/c.json"),
            None,
        );
        if cfg!(windows) {
            assert!(setup.claude_code.contains("\"/Users/me/Unibot Dev.app"));
        } else {
            assert_eq!(
                setup.claude_code,
                "claude mcp add --scope user unibot -- '/Users/me/Unibot Dev.app/Contents/MacOS/unibot' mcp"
            );
        }
        assert!(!setup.desktop_connected);
        assert!(setup.desktop_entry.contains(r#""args": ["#));
    }

    #[test]
    fn desktop_entry_is_added_without_touching_other_settings() {
        let old = r#"{"theme":"dark","mcpServers":{"other":{"command":"x"}}}"#;
        let new = with_desktop_entry(Some(old), "/bin/unibot").unwrap();
        let json: Value = serde_json::from_str(&new).unwrap();
        assert_eq!(json["theme"], "dark");
        assert_eq!(json["mcpServers"]["other"]["command"], "x");
        assert_eq!(
            json["mcpServers"]["unibot"],
            json!({"command": "/bin/unibot", "args": ["mcp"]})
        );
        assert!(setup_for("/bin/unibot", Path::new("/c.json"), Some(&new)).desktop_connected);
        assert!(!setup_for("/other/unibot", Path::new("/c.json"), Some(&new)).desktop_connected);
        // A missing or empty file starts fresh; a broken one is left alone.
        for empty in [None, Some(""), Some("  \n")] {
            assert!(
                with_desktop_entry(empty, "/bin/unibot")
                    .unwrap()
                    .contains("mcpServers")
            );
        }
        assert!(with_desktop_entry(Some("{oops"), "/bin/unibot").is_err());
        assert!(with_desktop_entry(Some("[1]"), "/bin/unibot").is_err());
    }
}
