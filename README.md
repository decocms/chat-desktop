# deco.chat desktop

deco.chat as a native macOS app, written in Rust (egui, no browser engine). Prototype: tell us what breaks in the
deco.chat room https://chat.decocms.com/b/e557920a4fe6.

## Install (Apple Silicon Mac)
Needs the GitHub CLI logged in with access to decocms (`gh auth login`):
```bash
gh api repos/decocms/chat-desktop/contents/scripts/install.sh --jq .content | base64 -d | sh
```
It puts `deco.chat Desktop.app` in /Applications and opens it; sign in with your deco account. Run it again to update.

## Build from source
```bash
cargo run              # or scripts/bundle.sh → target/deco.chat Desktop.app
```
How it works, the parity bench and the known limits: [AGENTS.md](AGENTS.md).
