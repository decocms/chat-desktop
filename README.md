# deco.chat desktop

[![deco.chat: sala do projeto](https://chat.decocms.com/badge.svg)](https://chat.decocms.com/b/e557920a4fe6)

deco.chat as a native desktop app for macOS, Windows and Linux, written in Rust (egui, no browser engine). It is the
deco.chat app of decocms/chat's `tray-v` releases: your rooms in a window, and the menu bar / tray icon that keeps your
agents running. Prototype: tell us what breaks in the deco.chat room https://chat.decocms.com/b/e557920a4fe6.

## Install
**macOS and Linux (x86_64):**
```bash
curl -fsSL https://chat.decocms.com/setup.sh | sh
```
**Windows (x64):** download and run
[deco.chat-windows-x86_64.msi](https://github.com/decocms/chat/releases/latest/download/deco.chat-windows-x86_64.msi).
The installer isn't signed yet, so SmartScreen will warn: choose "More info" → "Run anyway". Room apps need the Edge
WebView2 runtime, which Windows 11 already includes.

Then sign in with your deco account. Every system's files (and their SHA256SUMS) are on the
[releases page](https://github.com/decocms/chat/releases). What works where: AGENTS.md, "Known limits".

## Build from source
```bash
cargo run              # macOS: scripts/bundle.sh → target/deco.chat Desktop.app
```
Windows/Linux packages (.msi, AppImage, .deb): `scripts/package.sh`, which takes the version, target, CLI and hc as
`APP_*` variables (see AGENTS.md, "Windows and Linux").
How it works, the parity bench and the known limits: [AGENTS.md](AGENTS.md).
