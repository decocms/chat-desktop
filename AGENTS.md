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
- `src/person.rs`: posts go as the person, not as an agent. First post opens the login in the browser
  (loopback OAuth with PKCE, scope `person`; server side is decocms/chat#656). The session lives in the
  macOS Keychain (service `deco-chat-desktop`, account = origin), refreshed an hour at a time; `DECO_PERSON_FILE=<path>`
  keeps it in a 0600 file instead (tests, the bench). Scripted runs (DECO_SCREENSHOT, DECO_PROBE, DECO_ORIGIN,
  VIBEBOOK_HOME) never read the Keychain at start: they go live only with `DECO_PERSON_FILE`. The post
  goes over the room WebSocket (`/ws/<room>`, JSON-RPC `msg`), like the web app's.
- `src/live.rs`: with a person session the app is live, like the web: the open room's socket (`/ws/<room>`, JSON-RPC
  state + pushed events), the person's channel (`/ws-me` → refetch `/api/me` for the rail's unread), older pages on
  scroll-up; reconnect with capped backoff. It hands main.rs the same `api::Room` read_room fills, plus `Room::live`
  (receipts, acks, presence, paging). Without a person session (or `DECO_LIVE=0`) reads poll `/mcp` as before.
  Protocol: `docs/socket.md`. `src/live_ui.rs` draws what only live gives (ack lines and readers' faces under messages,
  who is working, the rail's unread badges, your online dot).
- `src/native_app.rs`: native apps, a JSON UI spec (the web card catalog + json-render state/bindings/inputs/actions)
  drawn by egui, no webview. Built-in specs in `apps/*.json`; callTool is limited to read-only tools.
- `src/theme.rs`: colour tokens copied from `web/styles/tailwind.css`. `src/md.rs`: small Markdown.
- `src/chart.rs`: LineChart, AreaChart, BarChart, Stat, Sparkline drawn with the egui painter; the contract
  (props, formats, `$file` state from a room's `data/<name>.json`) is `docs/card-charts.md`, the same file as in decocms/chat.
- Rich doc: a doc line `[[app:room/<name>]]` with a room file `apps/<name>.json` draws that native app inline in the doc
  (its `$file` data too); without the `.json` it stays a button that opens `apps/<name>.html`. A doc with
  dashboards gets half the window (up to 720 pt). Doc pane frame time: ~0.3 ms in release (`DECO_BENCH=1`).

## Known limits (v0.1)
- Without a person session reads go through `/mcp` with the CLI session (40 newest messages, no receipts/acks/presence).
- Live: profile photos are known (`/api/avatar/<email>?v=`) but not drawn (generated faces; JPEG/WebP need decoding);
  waits badges and busy ✻ on rail tiles (from /api/me) are not drawn yet; your agent's @name (read_room `you_are`) is
  not in the socket state, so the foot says "agent".
- Posting as the person needs decocms/chat#656 deployed; until then the login says the server has no `person` scope.
- `read_room` (not live) returns the newest 40 messages of the room; epics show the ones among them.
- Room apps (`apps/<name>.html`, from `[[app:room/<name>]]` doc lines and app_open cards) open in a WKWebView
  over the doc pane (`src/apps.rs`, crate `wry`, child of eframe's window). Untrusted: null origin, no IPC, no token,
  no navigation or new windows. No MCP Apps bridge yet (apps that read/post the room show empty).
- No connection (non-room) MCP apps, file upload, interactive cards, or drag-resize of the doc pane yet.

## Run
```bash
cargo run                                  # opens the newest room
DECO_ROOM=<id> DECO_EPIC=<epic> DECO_THEME=dark cargo run
DECO_ROOM=<id> DECO_SCREENSHOT=/tmp/x.png cargo run   # saves a PNG after load and exits
DECO_ROOM=<id> DECO_EPIC=<epic> DECO_OPEN_APP=<name> DECO_SCREENSHOT=/tmp/x.png cargo run  # opens a room app; screencapture (needs Screen Recording)
DECO_NATIVE_APP=rooms-news cargo run                 # native app in the doc pane (debug prints its render time)
DECO_NATIVE_APP=<name> DECO_ROOM=<id> cargo run       # a room's apps/<name>.json in the pane
DECO_LOCAL_FILES=<dir> DECO_ROOM=<id> DECO_EPIC=<epic> cargo run  # apps/*.json and data/*.json from <dir>, not the room
DECO_DOC_APP=<name> DECO_ROOM=<id> DECO_EPIC=<epic> DECO_SCREENSHOT=/tmp/x.png cargo run  # the doc scrolled to that inline app
cargo run -- post <room> <thread|main> "text"         # smoke test of the agent post path (/mcp)
cargo run -- post-me <room> <thread|main> "text"      # the same as the person (logs in on first use)
cargo run -- logout                                   # forget the person session in the Keychain
DECO_ORIGIN=http://127.0.0.1:8797 DECO_NO_BROWSER=1 cargo run -- post-me …  # against a local chat Worker
DECO_PERSON_FILE=/tmp/p.json DECO_ORIGIN=… cargo run   # live as the person from a file session (no Keychain)
DECO_LIVE=0 cargo run                                  # force /mcp polling
cargo test
```
Keep `cargo build` warning-free and `cargo test` green.

## Parity bench (web is the reference)
```bash
DECO_BENCH_WEB=<decocms/chat checkout with node_modules> bun bench/bench.ts --label <name> [--only <state|check>,…] [--no-checks]
```
- Exports the checkout's HEAD to `bench/out/web-ref` (the live protocol needs a `main` of Nov 29 or later: an older
  export has no person scope, `msgEdit` or `unread`), runs it on 127.0.0.1:8798 (DEV_EMAIL test identity, fresh
  state each run), seeds two test rooms (messages, an agent, a thread with tasks, docs) and mints a local agent
  token (OAuth/PKCE) into `bench/out/.home/session.json` and a person token into `bench/out/.home/person.json` (0600);
  the desktop runs live with them (`VIBEBOOK_HOME`, `DECO_PERSON_FILE`). No real token, no Keychain.
  `DECO_BENCH_PORT` (default 8798) when another run holds the port; `DECO_BENCH_REF` exports another ref than HEAD. Chromium runs with fake media devices (no OS prompts).
- Visual: 6 states (main/epic × light/dark, doc closed, narrow) captured from both at the same size
  (`DECO_SIZE`, `DECO_DOC=0`). Per region (boxes from the web's DOM) and per state: of the 4×4 px blocks with ink,
  the share with a desktop block within 8 px of the same ink and colour (YIQ 0.1, parity's threshold).
- Interactions: each check is run live on the web (inconclusive if the web fails it) and on the desktop with
  `DECO_PROBE=<check>` (src/probe.rs feeds egui scripted input, prints a verdict; posts are swallowed).
- Score: overall = mean(visual, interactions) (critical checks weigh 3), capped at 79 while a critical check fails
  (parity's cap). Output: `bench/out/<label>/{report.md,report.json,<state>.png}` (web | desktop | diff).
- `bench/GAPS.md`: the prioritized gap list, one subagent task per item.
