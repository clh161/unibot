## What this changes

<!-- A short summary. Link the issue it fixes, e.g. "Fixes #12". -->

## Why

<!-- The problem it solves, or the behaviour it adds. -->

## How I tested it

<!-- Commands you ran, and anything you checked by hand in the panel. Screenshots help for UI changes. -->

## Checklist

- [ ] `cargo fmt --all --check` and the Rust tests pass
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` passes (macOS), or I couldn't run it and CI will check
- [ ] If I changed `app/ui/src`: `npm test` passes and I committed the rebuilt `app/ui/dist/`
- [ ] No rules, names or code for a specific game or app (see [CONTRIBUTING.md](../CONTRIBUTING.md#ground-rules-))
- [ ] Docs (README) updated if behaviour changed
