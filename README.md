# 🦀 Unibot

🌐 **[clh161.github.io/unibot](https://clh161.github.io/unibot/)**

Unibot clicks app windows on macOS and Windows for you, following **colour rules you build in a control panel**, with no code. It works with any app that has a window, and is made for idle and clicker games.

- 🎨 **No-code rules**: pick colours from screenshots of the window, say where to click, and test every rule on every saved snapshot before running.
- 🪟 **Background clicks**: the profile's app window is clicked without moving your pointer or bringing the window to the front.
- 🛡️ **Guarded input**: every click needs two matching frames, a cooldown and a fresh capture. **Preview** mode marks and logs proposed clicks without sending them.
- ⚡ **Native and fast**: capture and the rule loop are Rust; the panel is [Tauri](https://tauri.app) and React in the system's own WebView (WKWebView on macOS, WebView2 on Windows).

![Unibot building a colour rule and clicking a game](docs/demo.gif)

> ⚠️ Unibot is a general automation tool and ships no rules for any game. Many games forbid automation in their terms of service. Check them before you use Unibot with a game, and use it at your own risk.

## Requirements 📋

| | |
|---|---|
| 🍎 macOS | Tested on macOS 27.3, Apple Silicon; Intel Macs and older macOS versions are untested. |
| 🪟 Windows | Windows 10 or 11, x64. New: built and tested in CI, real-app testing in progress. |
| 🦀 Rust | 1.92 or later ([rustup](https://rustup.rs)) |
| 🛠️ Build tools | macOS: Xcode Command Line Tools (one dependency compiles Objective-C). Windows: Visual Studio Build Tools with **Desktop development with C++**. |
| 🟩 Node.js | 20 or later, **only** if you change the panel UI. |

The Rust, build tools and Node.js rows are only for building from source. To just use Unibot, download the nightly build below.

## Download 📦

Every merge to `main` publishes a fresh build to the rolling **[Nightly pre-release](https://github.com/clh161/unibot/releases/tag/nightly)**, replacing the previous one.

- 🍎 **macOS**: download `Unibot-nightly-arm64.dmg` (Apple Silicon), open it and drag **Unibot** to **Applications**.
- 🪟 **Windows**: download `Unibot-nightly-x64-setup.exe` (or the `.msi`) and install it, or run `Unibot-nightly-x64-portable.exe` without installing. The builds are not code signed yet, so SmartScreen may warn: press **More info**, then **Run anyway**.

> ⚠️ Nightly builds are not notarized yet (no Apple Developer ID), so macOS blocks the first launch:
>
> 1. Open Unibot and press **Done** when macOS says it cannot verify the app.
> 2. In **System Settings > Privacy & Security**, press **Open Anyway** next to the Unibot message. On macOS 14 and older you can instead Control-click (right-click) the app, choose **Open**, then **Open** again.
> 3. If macOS still refuses, run `xattr -dr com.apple.quarantine /Applications/Unibot.app` once.
>
> 🔐 After an update macOS may ask for **Screen Recording** or **Accessibility** again, because each build is a new signature. If so, remove Unibot from that list with **−**, then add it again from the panel. Your profiles and rules are kept.

## Quick start 🚀

```sh
xcode-select --install   # macOS, once, if the Command Line Tools are not installed yet
git clone https://github.com/clh161/unibot.git
cd unibot
sh scripts/cargo.sh run  # on Windows: cargo run
```

The first build downloads and compiles the dependencies, so it takes a few minutes.

🧪 Builds from source run as **Unibot Dev**, with an amber icon with a DEV ribbon and a **Dev** badge in the panel, so you can tell them from an installed release. Unibot Dev has its own bundle identifier, so macOS asks for its permissions separately and it keeps its own window size. It shares your profiles, rules and snapshots with the released app.

**Keep macOS permissions across local builds.** If you have an Apple Development certificate, run `security find-identity -v -p codesigning` and put its 40-character fingerprint alone in `.tools/unibot-dev-signing` in this checkout. The file is ignored by Git and the private key stays in Keychain. If enabling this after building, run `touch app/build.rs` once so Cargo sees the new file.

Launch using `sh scripts/cargo.sh run`. The macOS launcher signs and verifies the whole Dev bundle before replacing the previous one. Copying a bare executable into the bundle breaks its signature. You may need to grant permissions again when first switching to signed builds or changing signing identities. If signing fails, check Keychain and the configured fingerprint. Keep the signed Dev app and its build logs private. They can contain your signing identity and local paths. Nightly builds are unaffected.

1. The panel opens **paused** on an empty profile called **My game**. Use the pencil next to it to rename it and pick the app whose window it should watch. You can also choose **New profile** in the Profile menu.
2. Open the **Rules** tab and press **Capture** to screenshot the window.
3. Build rules on the snapshot (see below), then go back to **Control** and press **Run**.

On Windows there are no permissions to grant. macOS asks for two, granted to the app that launches Unibot (Unibot itself, Terminal or your IDE):

- **Screen Recording** to capture the window.
- **Accessibility** (called **Device Control and Data Access** on newer macOS) to click. Preview mode does not need it.

The panel shows which permission is missing and opens the right System Settings page. `unibot doctor` prints the same check.

## Colour rules 🎨

- Older profiles and backups open with their shared checks copied into each rule. Edit those checks directly under **When all of these match**.
- **Rules** run top to bottom, and the first match wins. Each rule has *When* (colour checks), *Do* (click a fixed point, or where a region found its colour), *Then* (wait or keep watching) and a cooldown.
- **Pick colour** adds a pixel check from the snapshot, **Region** searches an area, and **Click target** sets where to click. The tolerance slider paints every pixel the check would accept, and every check shows ✓/✗ with the colour difference.
- **Match image** searches the whole window for an image you select on a snapshot. Drag around a distinctive icon or label (4–1,024 capture pixels per side, including Retina scaling). The live size readout shows the capture dimensions as you drag (green means the size is valid). Every RGB channel must be within tolerance at the original pixel size. The first match in reading order wins. Use **Click where found** to click its centre. Recapture after zoom or display scale changes. Crop pixels are stored in rule JSON and backups, so avoid sensitive areas when sharing rules.
- **Test on every snapshot** shows what each rule does on all saved snapshots, and the strip shows which rule the bot would click on each.
- Rule edits take effect while running. Rules with no checks yet are kept but skipped.

`profiles/sample-idle-game.json` is an example rule file for an imaginary idle game. Paste it into a profile with the **JSON** button to see how rules fit together.

### Where your data lives

| What | Where |
|---|---|
| Profiles | `~/Library/Application Support/Unibot/profiles.json` (Windows: `%APPDATA%\Unibot\profiles.json`) |
| Preferences (last profile, tab, snapshot per profile) | `~/Library/Application Support/Unibot/settings.json` |
| Window size and position | `~/Library/Application Support/dev.unibot.control-panel/.window-state.json` (`dev.unibot.control-panel.dev` for Unibot Dev) |
| Rules | `…/Unibot/rules/<profile>.json` |
| Snapshots | `…/Unibot/snapshots/<profile>/` |
| Backups (before every rule change) and deleted profiles | `…/Unibot/backups/<profile>/`, `…/Unibot/trash/` |

On Windows every `…/Unibot` path is under `%APPDATA%\Unibot`. Set `UNIBOT_DATA_DIR` to use another folder. Nothing leaves your computer.

## AI rule editing 🤖

`unibot mcp` is a [Model Context Protocol](https://modelcontextprotocol.io) server, so Claude (or another MCP client) can write and test rules with you. The easy way to connect: press the ✳ **Connect AI** button in the panel's header and pick your client: Claude Code, Claude Desktop, Codex CLI, Gemini CLI, VS Code (Copilot), Grok Build (Cursor), Devin Desktop (Windsurf), Cline, Zed, LM Studio, or any other MCP client. It shows the command or JSON for this copy of Unibot, ready to copy. Unibot never edits your AI client's settings for you.

By hand, with the path to your Unibot executable (for a source build, `target/debug/Unibot Dev.app/Contents/MacOS/unibot` on a Mac):

```sh
# Claude Code
claude mcp add --scope user unibot -- /path/to/unibot mcp
```

```sh
# Codex CLI / Gemini CLI
codex mcp add unibot -- /path/to/unibot mcp
gemini mcp add --scope user unibot /path/to/unibot mcp
```

```jsonc
// Most other clients (Claude Desktop, Cursor, Windsurf, Cline, LM Studio): their mcp.json,
// then restart the client. VS Code uses "servers" and Zed uses "context_servers" instead.
{ "mcpServers": { "unibot": { "command": "/path/to/unibot", "args": ["mcp"] } } }
```

What the AI can do:

- 🛠️ **Edit**: list, create, rename and delete profiles; add, change, enable, reorder and delete rules; restore backups.
- 👀 **Look**: capture the game window (through the open panel), view snapshots with a percent grid and the rules drawn on, read exact colours (`sample_pixels`) and find a colour's pixels (`find_colour`).
- 🧪 **Test**: `test_rules` says which rule would fire on each snapshot and why the others missed. `dry_run_live` runs the rules on the live window for a few seconds without clicking.

What it cannot do:

- 🚫 **Click.** There is no click tool. Only Unibot's engine clicks, and only after you press Run.
- 🌐 **Reach the network.** It runs on your computer over stdio. The link to the panel is a local socket (a named pipe on Windows), and it reads and writes only Unibot's data folder.

Your edits and the AI's never overwrite each other. Every write names the revision it started from, and a stale one is refused. If the Rules tab has unsaved edits when the AI saves, the tab asks which copy to keep. Every change is backed up first (the newest 50 per profile, in `…/Unibot/backups/`), and deleted profiles go to `…/Unibot/trash/`. Edits to a running profile take effect within a second, like edits in the Rules tab.

## Running and pausing ⏯️

- **Run** starts the selected profile from fresh screenshots. **Pause** stops new clicks; any click already pressed finishes its release.
- 🎯 **Show click indicators** on the Control tab marks sent clicks with a green ripple and Preview targets with a dashed amber ripple. Each ring fades in 350 ms. Rapid clicks at the same spot share a ring. Covered targets stay in the log. The switch is on by default and saved across profiles and restarts.
- ⌨️ **Hotkey:** press **F16** in any app to run or pause, even while the game window has the keyboard. Click the keyboard button in the panel's header to change it or turn it off; it is saved as `runHotkey` in `settings.json`.
- The profile can only be changed while paused, and switching invalidates every earlier observation, so the old profile can never click after a switch.
- The status line and activity log say what the bot did and why it paused (Pause pressed, an error, or the window going away). If nothing was clicked for 3 minutes, the panel warns that the bot may be stuck.
- The panel remembers the last profile and its own size and position. Closing it stops the bot.
- The profile's app window is clicked in the background, even while you use another app. Tested with iPhone Mirroring, Calculator and Safari.
- A few things to know: an app may light up its window buttons as if it were in front. Safari and other web views can ignore the first click after you have used that app yourself. Games that read the real pointer or raw input may ignore background clicks entirely; if the activity log shows clicks but nothing happens, keep that game's window in front.

## Windows 🪟

The Windows build works like the Mac one, with a few differences:

- 📸 **Capture** uses `PrintWindow` with full-content rendering, so the window can stay behind other windows. Minimized windows have no picture: restore them, they can stay in the background.
- 🖱️ **Background clicks** post `WM_MOUSEMOVE`, `WM_LBUTTONDOWN` and `WM_LBUTTONUP` to the window, or to the child control under the target, in client coordinates. The pointer does not move and the window is not brought forward. This works with most desktop apps, browsers and web views.
- 🎮 **Apps that ignore background clicks**: many DirectX or raw-input games read the real mouse and ignore posted messages, and so do WinUI and Store apps such as Windows 11 Paint. Unibot recognises WinUI and Store windows and stops with a message instead of clicking nothing. If the activity log shows clicks but nothing happens, start Unibot with `UNIBOT_CLICK_MODE=foreground`. Each click then brings the window to the front, clicks with real input, and puts your previous window and pointer back.
- 🛡️ **Administrator apps**: Windows blocks input from a normal app to an app running as administrator. Unibot says so; run Unibot as administrator too.
- 📐 **Display scaling**: Unibot is per-monitor DPI aware, so screenshots, rules and clicks use real pixels on every monitor. A window's rules still assume the same window size.
- Profiles match windows by program name, such as `notepad` for `notepad.exe`. Store apps use their window title.

## Command line 💻

```sh
sh scripts/cargo.sh run                              # open the panel on the last profile
sh scripts/cargo.sh run -- gui --profile my-game     # open it with a profile selected
sh scripts/cargo.sh run -- gui --preview             # mark and log targets without clicking
sh scripts/cargo.sh run -- doctor                    # check permissions
sh scripts/cargo.sh run -- windows                   # list windows and their IDs
sh scripts/cargo.sh run -- mcp                       # MCP server on stdio (AI clients start this)
sh scripts/cargo.sh run -- capture --window ID --output outputs/game.png
sh scripts/cargo.sh run -p unibot --example pixels -- outputs/game.png 27,1114
```

`scripts/cargo.sh` uses a toolchain in `.tools/` when present, otherwise your installed Cargo. The `pixels` example prints the RGBA value and normalized position of pixels in a screenshot. `outputs/` is gitignored.

In RustRover, pick the shared **Unibot** run configuration in `.run/`.

## Editing the panel UI 🧩

The React app lives in `app/ui/`. Its built files in `app/ui/dist/` are committed and embedded in the binary, so `cargo run` needs no Node.js. To change the UI (Node.js 20+):

```sh
cd app/ui
npm install
npm run dev     # browser preview with a simulated backend at http://localhost:1420
npm test        # Vitest tests for the rule logic and profile flows
npm run build   # refresh app/ui/dist, then cargo run as usual
```

Add `?running`, `?preview`, `?stuck`, `?empty` or `?profile=sample-idle-game` to the preview URL to see other states.

## Contributing 🤝

Pull requests are welcome! See [CONTRIBUTING.md](CONTRIBUTING.md) for setup, checks and the PR flow, and [SECURITY.md](SECURITY.md) to report a vulnerability privately.

## Structure

```text
crates/core/              Geometry, colour detection, observations, activity log, action gate
crates/rules/             Rule file format, evaluation, explanations and the on-disk profile store
crates/mcp/               `unibot mcp`: MCP tools for AI clients, and the local link to the panel
crates/platform/          Window capture, permissions and guarded (background) input for macOS and Windows
app/                      Tauri control panel, run loop and CLI
app/ui/                   React panel and rule editor
```

## Limits

- macOS and Windows only. A Linux port needs a new module in `crates/platform`.
- On macOS, background clicks work on any app window. They use native NSEvent/CGEvent window routing, including the private `CGEventSetWindowLocation` symbol. Many apps, iPhone Mirroring included, ignore clicks unless their window thinks it has focus, so before each click Unibot tells that window it is focused with SkyLight's private `SLPSPostEventRecordTo`, without activating the app or raising the window. If either symbol is unavailable, Unibot reports an error instead of clicking globally.
- Minimized or hidden windows and a locked screen are not supported.
- Each screen check takes about 20 ms, because that is how long macOS takes to screenshot a window. A click holds the mouse down for 50 ms and needs two fresh matching checks after the previous click, so one rule that keeps matching clicks about 9 to 10 times a second.
- Checks never run closer than 10 ms apart, so the loop cannot use a whole CPU core. To change that floor, set `"minLoopIntervalMs"` in `settings.json` (in Unibot's Application Support folder); it applies the next time you press Run.

## Roadmap 🗺️

Planned, in no fixed order. Ideas and pull requests are welcome.

**🧩 Rules**
- [x] 🤖 MCP server, so an AI agent can build and fix rules from a snapshot
- [ ] 🔁 Actions beyond a single click: drag and swipe, long-press, key presses and click sequences
- [x] 🖼️ Image matching alongside pixel checks, for buttons that move around
- [ ] 🧠 Counters and simple variables (for example "every 30 minutes")
- [ ] 📦 Import and export a profile as a single file to share

**🚚 Install and updates**
- [ ] 📦 GitHub Releases with a signed and notarized `.dmg`, built by CI from a tag
- [ ] 🍺 Homebrew cask (`brew install --cask unibot`)
- [ ] 🔄 Automatic in-app updates

## Development

```sh
sh scripts/cargo.sh test --workspace
sh scripts/cargo.sh fmt --all -- --check
sh scripts/cargo.sh clippy --workspace --all-targets -- -D warnings
```

CI runs the core tests and UI tests on Linux, and clippy and the app tests on macOS and Windows.

References: [xcap](https://github.com/nashaofu/xcap), [Enigo](https://github.com/enigo-rs/enigo).

## License 📄

Unibot is released under the [MIT License](LICENSE).
