//! A local link between `unibot mcp` and the running panel, for what only
//! the panel can do: capture the game window (Screen Recording belongs to
//! Unibot), report the bot's state, and run rules on live frames without
//! clicking. A Unix socket in the data folder on macOS, a named pipe on
//! Windows; nothing on the network. One JSON line each way per request.
use anyhow::{Context, Result, anyhow};
use interprocess::local_socket::{ListenerOptions, Name, Stream, prelude::*};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;

/// What `unibot mcp` says when the panel is not running.
pub const PANEL_CLOSED: &str =
    "Unibot is not open. Open the Unibot app and try again (saved snapshots still work).";

fn name(root: &Path) -> Result<Name<'static>> {
    #[cfg(windows)]
    {
        use interprocess::local_socket::GenericNamespaced;
        let id = unibot_rules::revision_of(Some(root.to_string_lossy().as_bytes()));
        Ok(format!("unibot-control-{id}").to_ns_name::<GenericNamespaced>()?)
    }
    #[cfg(not(windows))]
    {
        use interprocess::local_socket::GenericFilePath;
        Ok(root
            .join("control.sock")
            .into_os_string()
            .to_fs_name::<GenericFilePath>()?
            .into_owned())
    }
}

/// Ask the panel; its answer, or an error saying it is not open.
pub fn request(root: &Path, message: &Value) -> Result<Value> {
    let stream = Stream::connect(name(root)?).map_err(|_| anyhow!(PANEL_CLOSED))?;
    let mut stream = BufReader::new(stream);
    let mut line = serde_json::to_string(message)?;
    line.push('\n');
    stream.get_mut().write_all(line.as_bytes())?;
    let mut answer = String::new();
    stream
        .read_line(&mut answer)
        .context("The Unibot app did not answer")?;
    let answer: Value = serde_json::from_str(&answer).context("The Unibot app answered badly")?;
    match answer.get("error").and_then(Value::as_str) {
        Some(error) => Err(anyhow!("{error}")),
        None => Ok(answer.get("ok").cloned().unwrap_or(Value::Null)),
    }
}

/// Serve requests on a background thread until the process exits. Each
/// connection gets its own thread, so a long dry run does not hold up a
/// status request. Does nothing (and says so) when another panel already
/// serves this data folder.
pub fn serve<F>(root: &Path, handler: F) -> Result<()>
where
    F: Fn(&Value) -> Result<Value> + Send + Sync + 'static,
{
    std::fs::create_dir_all(root)?;
    if Stream::connect(name(root)?).is_ok() {
        anyhow::bail!("another Unibot panel is already serving AI clients");
    }
    let listener = ListenerOptions::new()
        .name(name(root)?)
        // A socket file left by a panel that crashed would block the link.
        .try_overwrite(true)
        .create_sync()
        .context("Cannot open the link for AI clients")?;
    let handler = std::sync::Arc::new(handler);
    std::thread::Builder::new()
        .name("unibot-link".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let handler = std::sync::Arc::clone(&handler);
                std::thread::spawn(move || {
                    let mut stream = BufReader::new(stream);
                    let mut line = String::new();
                    if stream.read_line(&mut line).is_err() {
                        return;
                    }
                    let answer = match serde_json::from_str::<Value>(&line)
                        .map_err(anyhow::Error::from)
                        .and_then(|request| handler(&request))
                    {
                        Ok(value) => json!({ "ok": value }),
                        Err(error) => json!({ "error": format!("{error:#}") }),
                    };
                    let mut text = answer.to_string();
                    text.push('\n');
                    let _ = stream.get_mut().write_all(text.as_bytes());
                });
            }
        })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_reach_the_panel_and_errors_come_back() {
        let root = std::env::temp_dir().join(format!("unibot-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let closed = request(&root, &json!({"op": "status"})).unwrap_err();
        assert_eq!(closed.to_string(), PANEL_CLOSED);

        serve(&root, |req| match req["op"].as_str() {
            Some("status") => Ok(json!({"running": false})),
            _ => Err(anyhow!("Unknown request")),
        })
        .unwrap();
        assert_eq!(
            request(&root, &json!({"op": "status"})).unwrap(),
            json!({"running": false})
        );
        let error = request(&root, &json!({"op": "click"})).unwrap_err();
        assert_eq!(error.to_string(), "Unknown request");
        // A second panel on the same folder does not take the link over.
        assert!(serve(&root, |_| Ok(Value::Null)).is_err());
        assert_eq!(
            request(&root, &json!({"op": "status"})).unwrap(),
            json!({"running": false})
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
