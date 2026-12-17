//! "Connect AI": how to start `unibot mcp` from each popular MCP client,
//! with this copy of Unibot's real path filled in. Unibot only shows the
//! steps; it never writes to an AI client's settings. It reads them, to say
//! when a client already starts this Unibot.
use anyhow::{Context, Result};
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
    pub clients: Vec<AiClient>,
}

#[derive(Debug, Serialize, PartialEq, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub enum StepKind {
    /// A line to run in a terminal.
    Terminal,
    /// JSON or TOML to paste into the settings file at `path`.
    File,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AiClient {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: StepKind,
    /// The terminal line, or the text to paste.
    pub text: String,
    /// The settings file to paste `text` into (for `File` steps).
    pub path: Option<String>,
    /// Where `text` goes, or what to do after.
    pub hint: String,
    /// The client's settings already start this Unibot.
    pub added: bool,
    /// The client seems to be installed (its settings folder exists).
    pub found: bool,
}

/// Folders the client paths are built from.
struct Dirs {
    home: PathBuf,
    /// `%APPDATA%` on Windows, `~/Library/Application Support` on a Mac.
    app_data: PathBuf,
    /// `%APPDATA%` on Windows, `~/.config` (or `$XDG_CONFIG_HOME`) elsewhere.
    config: PathBuf,
}

impl Dirs {
    fn current() -> Result<Self> {
        #[cfg(windows)]
        {
            let home = std::env::var_os("USERPROFILE").context("USERPROFILE is not set")?;
            let app_data =
                PathBuf::from(std::env::var_os("APPDATA").context("APPDATA is not set")?);
            Ok(Self {
                home: home.into(),
                config: app_data.clone(),
                app_data,
            })
        }
        #[cfg(not(windows))]
        {
            let home = PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?);
            let config = std::env::var_os("XDG_CONFIG_HOME")
                .filter(|dir| !dir.is_empty())
                .map_or_else(|| home.join(".config"), PathBuf::from);
            Ok(Self {
                app_data: home.join("Library/Application Support"),
                config,
                home,
            })
        }
    }
}

/// Quote a path for the user's shell when it has spaces.
fn shell_quote(path: &str) -> String {
    if path.contains([' ', '\'', '"', '(', ')', '&']) {
        if cfg!(windows) {
            format!("\"{path}\"")
        } else {
            format!("'{}'", path.replace('\'', r"'\''"))
        }
    } else {
        path.to_string()
    }
}

/// `{ "<key>": { "unibot": <entry> } }`, pretty printed.
fn json_block(key: &str, entry: Value) -> String {
    serde_json::to_string_pretty(&json!({ key: { SERVER: entry } })).unwrap_or_default()
}

/// Whether a client's settings text already names this Unibot. A text
/// search, so it also works for JSON with comments and for TOML.
fn mentions(text: &str, command: &str) -> bool {
    let escaped = serde_json::to_string(command).unwrap_or_default();
    let escaped = escaped.trim_matches('"');
    text.contains(SERVER) && (text.contains(command) || text.contains(escaped))
}

struct Spec {
    id: &'static str,
    name: &'static str,
    kind: StepKind,
    text: String,
    /// The settings file the step changes; read to fill `added`.
    file: PathBuf,
    /// A folder whose presence means the client is installed.
    marker: PathBuf,
    hint: String,
}

fn specs(command: &str, dirs: &Dirs) -> Vec<Spec> {
    let quoted = shell_quote(command);
    let stdio = json!({ "command": command, "args": ["mcp"] });
    let mcp_servers = json_block("mcpServers", stdio.clone());
    let paste = "Paste the \"unibot\" entry into the file's \"mcpServers\" (create the file if it is missing), then restart";
    let home = &dirs.home;
    let vscode_user = dirs.app_data.join("Code").join("User");
    let cline_dir = vscode_user
        .join("globalStorage")
        .join("saoudrizwan.claude-dev")
        .join("settings");
    vec![
        Spec {
            id: "claude-code",
            name: "Claude Code",
            kind: StepKind::Terminal,
            text: format!("claude mcp add --scope user {SERVER} -- {quoted} mcp"),
            file: home.join(".claude.json"),
            marker: home.join(".claude"),
            hint: "Run this once in a terminal, then start a new Claude Code session.".into(),
        },
        Spec {
            id: "claude-desktop",
            name: "Claude Desktop",
            kind: StepKind::File,
            text: mcp_servers.clone(),
            file: dirs.app_data.join("Claude").join("claude_desktop_config.json"),
            marker: dirs.app_data.join("Claude"),
            hint: format!(
                "{paste} Claude Desktop. Its Settings > Developer > Edit Config opens this file."
            ),
        },
        Spec {
            id: "codex",
            name: "Codex CLI",
            kind: StepKind::Terminal,
            text: format!("codex mcp add {SERVER} -- {quoted} mcp"),
            file: home.join(".codex").join("config.toml"),
            marker: home.join(".codex"),
            hint: "Run this once in a terminal. It adds Unibot to ~/.codex/config.toml; start Codex again to use it.".into(),
        },
        Spec {
            id: "gemini",
            name: "Gemini CLI",
            kind: StepKind::Terminal,
            text: format!("gemini mcp add --scope user {SERVER} {quoted} mcp"),
            file: home.join(".gemini").join("settings.json"),
            marker: home.join(".gemini"),
            hint: "Run this once in a terminal, then start Gemini CLI again. Check with /mcp.".into(),
        },
        Spec {
            id: "vscode",
            name: "VS Code",
            kind: StepKind::File,
            text: json_block(
                "servers",
                json!({ "type": "stdio", "command": command, "args": ["mcp"] }),
            ),
            file: vscode_user.join("mcp.json"),
            marker: vscode_user.clone(),
            hint: "Paste the \"unibot\" entry into \"servers\". The command \"MCP: Open User Configuration\" opens this file. Then use Copilot Chat in Agent mode.".into(),
        },
        Spec {
            id: "cursor",
            name: "Grok Build (Cursor)",
            kind: StepKind::File,
            text: mcp_servers.clone(),
            file: home.join(".cursor").join("mcp.json"),
            marker: home.join(".cursor"),
            hint: format!("{paste} Grok Build. Or open Settings > MCP and add a new global server."),
        },
        Spec {
            id: "devin",
            name: "Devin Desktop (Windsurf)",
            kind: StepKind::File,
            text: mcp_servers.clone(),
            file: dirs.config.join("devin").join("mcp_config.json"),
            marker: dirs.config.join("devin"),
            hint: format!(
                "{paste} Devin Desktop. If Cascade's \"Open MCP config file\" opens another file, use that one."
            ),
        },
        Spec {
            id: "cline",
            name: "Cline",
            kind: StepKind::File,
            text: mcp_servers.clone(),
            file: cline_dir.join("cline_mcp_settings.json"),
            marker: cline_dir,
            hint: "Paste the \"unibot\" entry into \"mcpServers\". In VS Code, Cline's MCP Servers > Configure opens this file; Cline reloads it by itself.".into(),
        },
        Spec {
            id: "zed",
            name: "Zed",
            kind: StepKind::File,
            text: json_block("context_servers", stdio.clone()),
            file: dirs.config.join("zed").join("settings.json"),
            marker: dirs.config.join("zed"),
            hint: "Paste the \"unibot\" entry into \"context_servers\" (add that key if it is missing). The action \"zed: open settings file\" opens this file.".into(),
        },
        Spec {
            id: "lm-studio",
            name: "LM Studio",
            kind: StepKind::File,
            text: mcp_servers.clone(),
            file: home.join(".lmstudio").join("mcp.json"),
            marker: home.join(".lmstudio"),
            hint: "Paste the \"unibot\" entry into \"mcpServers\". In LM Studio, Program > Install > Edit mcp.json opens this file. Use a model that supports tools.".into(),
        },
        Spec {
            id: "other",
            name: "Other",
            kind: StepKind::File,
            text: mcp_servers,
            file: PathBuf::new(),
            marker: PathBuf::new(),
            hint: format!(
                "Most MCP clients take this JSON. Unibot is a local (stdio) server: the command is {quoted} and the only argument is mcp. There is no URL or port."
            ),
        },
    ]
}

/// The steps for every client, with `read` giving a settings file's text
/// (or `None`) and `exists` whether a folder exists.
fn setup_for(
    command: &str,
    dirs: &Dirs,
    read: impl Fn(&Path) -> Option<String>,
    exists: impl Fn(&Path) -> bool,
) -> AiSetup {
    let clients = specs(command, dirs)
        .into_iter()
        .map(|spec| {
            let has_file = !spec.file.as_os_str().is_empty();
            AiClient {
                id: spec.id,
                name: spec.name,
                kind: spec.kind,
                text: spec.text,
                path: (has_file && spec.kind == StepKind::File)
                    .then(|| spec.file.display().to_string()),
                hint: spec.hint,
                added: has_file && read(&spec.file).is_some_and(|text| mentions(&text, command)),
                found: has_file && exists(&spec.marker),
            }
        })
        .collect();
    AiSetup {
        command: command.into(),
        clients,
    }
}

pub fn setup() -> Result<AiSetup> {
    let command = std::env::current_exe()
        .context("Cannot locate the Unibot executable")?
        .display()
        .to_string();
    Ok(setup_for(
        &command,
        &Dirs::current()?,
        |path| std::fs::read_to_string(path).ok(),
        Path::is_dir,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dirs() -> Dirs {
        Dirs {
            home: "/home/me".into(),
            app_data: "/home/me/Library/Application Support".into(),
            config: "/home/me/.config".into(),
        }
    }

    fn client<'a>(setup: &'a AiSetup, id: &str) -> &'a AiClient {
        setup.clients.iter().find(|c| c.id == id).unwrap()
    }

    #[test]
    fn terminal_lines_quote_paths_with_spaces() {
        let setup = setup_for(
            "/Users/me/Unibot Dev.app/Contents/MacOS/unibot",
            &dirs(),
            |_| None,
            |_| false,
        );
        let code = client(&setup, "claude-code");
        assert_eq!(code.kind, StepKind::Terminal);
        assert!(code.path.is_none());
        if cfg!(windows) {
            assert!(code.text.contains("\"/Users/me/Unibot Dev.app"));
        } else {
            assert_eq!(
                code.text,
                "claude mcp add --scope user unibot -- '/Users/me/Unibot Dev.app/Contents/MacOS/unibot' mcp"
            );
            assert_eq!(
                client(&setup, "codex").text,
                "codex mcp add unibot -- '/Users/me/Unibot Dev.app/Contents/MacOS/unibot' mcp"
            );
            assert_eq!(
                client(&setup, "gemini").text,
                "gemini mcp add --scope user unibot '/Users/me/Unibot Dev.app/Contents/MacOS/unibot' mcp"
            );
        }
        assert!(setup.clients.iter().all(|c| !c.added && !c.found));
    }

    #[test]
    fn file_steps_use_each_clients_key_and_path() {
        let setup = setup_for("/bin/unibot", &dirs(), |_| None, |_| true);
        let entry = json!({"command": "/bin/unibot", "args": ["mcp"]});
        for (id, key, file) in [
            (
                "claude-desktop",
                "mcpServers",
                "Claude/claude_desktop_config.json",
            ),
            ("cursor", "mcpServers", ".cursor/mcp.json"),
            ("devin", "mcpServers", ".config/devin/mcp_config.json"),
            ("lm-studio", "mcpServers", ".lmstudio/mcp.json"),
            ("zed", "context_servers", ".config/zed/settings.json"),
            ("cline", "mcpServers", "cline_mcp_settings.json"),
        ] {
            let c = client(&setup, id);
            let json: Value = serde_json::from_str(&c.text).unwrap();
            assert_eq!(json[key]["unibot"], entry, "{id}");
            let path = c.path.as_deref().unwrap().replace('\\', "/");
            assert!(path.ends_with(file), "{id}: {path}");
            assert!(c.found, "{id}");
        }
        let vscode: Value = serde_json::from_str(&client(&setup, "vscode").text).unwrap();
        assert_eq!(vscode["servers"]["unibot"]["type"], "stdio");
        let other = client(&setup, "other");
        assert!(other.path.is_none() && !other.found);
    }

    #[test]
    fn added_means_the_settings_already_start_this_unibot() {
        let windows = r"C:\Program Files\Unibot\unibot.exe";
        let desktop = with(windows, "mcpServers");
        let setup = setup_for(
            windows,
            &dirs(),
            |path| {
                path.ends_with("claude_desktop_config.json")
                    .then(|| desktop.clone())
            },
            |_| false,
        );
        assert!(client(&setup, "claude-desktop").added);
        assert!(!client(&setup, "cursor").added);
        // Another Unibot copy, or a file without Unibot, is not "added".
        let setup = setup_for(
            r"D:\other\unibot.exe",
            &dirs(),
            |_| Some(desktop.clone()),
            |_| false,
        );
        assert!(setup.clients.iter().all(|c| !c.added));
        // Zed's settings may have comments; Codex uses TOML.
        let zed = format!("// my settings\n{}", with("/bin/unibot", "context_servers"));
        assert!(mentions(&zed, "/bin/unibot"));
        assert!(mentions(
            "[mcp_servers.unibot]\ncommand = \"/bin/unibot\"\n",
            "/bin/unibot"
        ));
    }

    fn with(command: &str, key: &str) -> String {
        json!({ "other": 1, key: { "unibot": { "command": command, "args": ["mcp"] } } })
            .to_string()
    }
}
