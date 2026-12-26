# deco.chat desktop

[![deco.chat: sala do projeto](https://chat.decocms.com/badge.svg)](https://chat.decocms.com/b/e557920a4fe6)

deco.chat as a native desktop app for macOS, Windows and Linux, written in Rust (egui, no browser engine). It is the
deco.chat app: your rooms in a window, and the menu bar / tray icon that keeps your
agents running. Prototype: tell us what breaks in the deco.chat room https://chat.decocms.com/b/e557920a4fe6.

## Release / deploy
This repo releases the deco.chat app itself (`.github/workflows/release.yml`): a merge to `main` that raises the
version in `Cargo.toml` builds macOS, Windows and Linux and publishes the GitHub release `v<version>` here. Installed
apps offer it from their update line within minutes. A new `deco-chat` CLI on npm releases the next patch on its own
(checked every 15 minutes). decocms/chat deploys the web, the CLI and `setup.sh`. Details:
[AGENTS.md](AGENTS.md), "Release / deploy". The old standalone "deco.chat Desktop" app (the `v0.x` releases) is
retired: install deco.chat instead.

## Install
**macOS and Linux (x86_64):**
```bash
curl -fsSL https://chat.decocms.com/setup.sh | sh
```
**Windows (x64):** download and run
the `.msi` from [chat.decocms.com/download](https://chat.decocms.com/download).
The installer isn't signed yet, so SmartScreen will warn: choose "More info" → "Run anyway". Room apps need the Edge
WebView2 runtime, which Windows 11 already includes.

Then sign in with your deco account. Every system's files (and their SHA256SUMS) are on the
[releases page](https://github.com/decocms/chat-desktop/releases) (up to 1.10.59: [decocms/chat's](https://github.com/decocms/chat/releases)). What works where: AGENTS.md, "Known limits".

## Build from source
```bash
cargo run              # run the app from the checkout
scripts/bundle.sh      # macOS: build target/deco.chat.app (no CLI inside, so no menu bar icon)
scripts/dev-install.sh # macOS: put this checkout's binary into your installed deco.chat.app
```
Windows/Linux packages (.msi, AppImage, .deb): `scripts/package.sh`, which takes the version, target and CLI (and hc on Windows) as
`APP_*` variables (see AGENTS.md, "Windows and Linux").

## CI, or a local signoff
Every PR needs the `ci-ok` commit status. GitHub Actions posts it when `.github/workflows/ci.yml` passes. You can post
it from your machine instead ([decocms/gh-ci-ok](https://github.com/decocms/gh-ci-ok)):
```bash
gh extension install decocms/gh-ci-ok   # once
git push && gh ci-ok                    # cargo build + cargo test, warnings as errors (.github/ci-ok.yml)
```
It refuses uncommitted changes and an unpushed HEAD, cancels the `CI` runs for the commit, and posts `ci-ok` = success
or failure. While it runs, or after it passed, a new `CI` run skips the build matrix. A local run compiles your own
system only, so a change to macOS-, Windows- or Linux-only code goes through Actions. Anyone with write access can post
a status, so `ci-ok` is a statement by a named person ("local signoff by <login>") or by Actions (with a link to the
run).

How it works, the parity bench and the known limits: [AGENTS.md](AGENTS.md).
