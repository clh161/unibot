# Contributing to Unibot 🦀

Thanks for helping! Bug reports, fixes, docs and features are all welcome. This page covers how to set up, what the checks are, and how a pull request gets merged.

By taking part you agree to follow the [Code of Conduct](CODE_OF_CONDUCT.md). Security problems go through [SECURITY.md](SECURITY.md), not public issues.

## Ground rules 📏

- **Unibot stays general.** It ships no rules, profiles or code for any specific game or app, and the code, docs and tests stay neutral. Pull requests that add built-in rules for a named game or app, or ways to evade a game's anti-cheat, will be closed. `profiles/sample-idle-game.json` is the one example and is for an imaginary game.
- **Small, focused pull requests** are reviewed fastest. For a large change or a new feature, open an issue first so we can agree on the approach.
- **Safety first.** Changes to the click path (`crates/platform-macos`, the action gate in `crates/core`, the run loop in `app/`) must keep the guards: two matching frames, cooldowns, fresh captures, and Preview mode never clicking.

## Setting up 🛠️

You need the tools in the README's [Requirements](README.md#requirements-) (macOS, Rust 1.92+, Xcode Command Line Tools, and Node.js 20+ if you touch the UI).

```sh
git clone https://github.com/<you>/unibot.git
cd unibot
sh scripts/cargo.sh run          # builds and opens the panel
```

No Mac? You can still work on the rule engine (`crates/core`, `crates/rules`) and the panel UI (`app/ui`) on Linux; the app and macOS platform crates only build on macOS, and CI checks them for you.

## Running the checks ✅

CI runs these on every pull request. Running them locally first saves a round trip.

```sh
# Rust (any OS)
cargo fmt --all --check
cargo test --workspace --exclude unibot --exclude unibot-platform-macos

# Rust (macOS only)
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p unibot

# Panel UI
cd app/ui
npm ci
npm test
npm run build
```

### If you change the panel UI 🧩

The built UI in `app/ui/dist/` is committed and embedded in the binary. After editing anything in `app/ui/src`, run `npm run build` and **commit the updated `app/ui/dist/`** with your change. CI fails if `dist/` is out of date.

`npm run dev` opens a browser preview with a simulated backend at http://localhost:1420; see the README for the preview URL flags. Please add or update Vitest tests (`*.test.ts(x)`) for rule logic and UI flows you change.

## Pull request flow 🔁

1. Fork the repo and create a branch from `main`.
2. Make your change, with tests where it makes sense.
3. Run the checks above.
4. Open a pull request and fill in the template. Link the issue it fixes, if any.
5. A maintainer reviews it. For a first-time contributor, CI starts once a maintainer approves the run, so a short wait is normal.
6. When CI is green and the review is approved, a maintainer squash-merges it.

Commit messages: a short imperative summary ("Fix region search at window edge"), with detail in the body if needed.

## Good first issues 🌱

Look for issues labelled [`good first issue`](https://github.com/clh161/unibot/labels/good%20first%20issue) or [`help wanted`](https://github.com/clh161/unibot/labels/help%20wanted). Comment on one to say you are working on it so nobody duplicates the effort.

## Sharing rule packs 🎨

Since the repo ships no game-specific rules, please don't open pull requests that add profiles for real games or apps. Share your rule JSON (from the panel's **JSON** button) in your own repo or gist instead.

## License 📄

Unibot is [MIT licensed](LICENSE). By submitting a pull request, you agree that your contribution is licensed under the same terms.
