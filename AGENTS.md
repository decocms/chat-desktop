# deco-chat-desktop

Native desktop client for deco.chat, written from zero in Rust (eframe/egui, glow, no browser engine).
Room: https://chat.decocms.com/b/e557920a4fe6 (report progress there). Secret project: only Gui for now.

## How it works
- `src/api.rs`: calls the same `/mcp` tool endpoint as the `deco-chat` CLI (`inbox`, `read_room`, `post`),
  with the CLI's session in `~/.vibebook/session.json`. Reads the token, never prints or writes it;
  when it is near expiry, runs `deco-chat call inbox` so the CLI refreshes it under its lock.
- `src/main.rs`: the UI. Regions and sizes follow the web (`~/Projects/chat/web`): rail 68 px,
  sidebar 272, top bar 52, doc 380, composer card. One network thread; one poller (inbox every 15 s,
  reloads the open room only when its `last_activity` moved).
- `src/theme.rs`: colour tokens copied from `web/styles/tailwind.css`. `src/md.rs`: small Markdown.

## Known limits (v0.1)
- Posts go through `/mcp`, so the room shows them as agent posts ("Claude … de Gui"). Posting as a person
  needs the web cookie session; that is a decision for Gui.
- `read_room` returns the newest 40 messages of the room; epics show the ones among them.
- No MCP apps, file upload, interactive cards, or drag-resize of the doc pane yet.

## Run
```bash
cargo run                                  # opens the newest room
DECO_ROOM=<id> DECO_EPIC=<epic> DECO_THEME=dark cargo run
DECO_ROOM=<id> DECO_SCREENSHOT=/tmp/x.png cargo run   # saves a PNG after load and exits
cargo run -- post <room> <thread|main> "text"         # smoke test of the post path
cargo test
```
Keep `cargo build` warning-free and `cargo test` green.
