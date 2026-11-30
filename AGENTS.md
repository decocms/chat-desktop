# deco-chat-desktop

Native desktop client for deco.chat, written from zero in Rust (eframe/egui, glow, no browser engine).
Room: https://chat.decocms.com/b/e557920a4fe6 (report progress there). Repo: decocms/chat-desktop (private, deco team).

## How it works
- `src/api.rs`: calls the same `/mcp` tool endpoint as the `deco-chat` CLI (`inbox`, `read_room`, `post`),
  with the CLI's session in `~/.vibebook/session.json`. Reads the token, never prints or writes it;
  when it is near expiry, runs `deco-chat call inbox` so the CLI refreshes it under its lock.
- `src/main.rs`: the UI. Regions and sizes follow the web (`~/Projects/chat/web`): rail 68 px,
  sidebar 272, top bar 52, doc 380, composer card. One network thread; one poller (inbox every 15 s,
  reloads the open room only when its `last_activity` moved).
- `src/person.rs`: posts go as the person, not as an agent. First post opens the login in the browser
  (loopback OAuth with PKCE, scope `person`; server side is decocms/chat#656). The session lives in the
  0600 file `~/Library/Application Support/deco-chat-desktop/person-<host>.json` (not the Keychain: the ad hoc signature
  changes every build and the Keychain asked for the password on each update), refreshed an hour at a time; `DECO_PERSON_FILE=<path>`
  picks another file (tests, the bench). Scripted runs (DECO_SCREENSHOT, DECO_PROBE, DECO_ORIGIN,
  VIBEBOOK_HOME) never read the session file at start: they go live only with `DECO_PERSON_FILE`. The post
  goes over the room WebSocket (`/ws/<room>`, JSON-RPC `msg`), like the web app's.
- `src/live.rs`: with a person session the app is live, like the web: the open room's socket (`/ws/<room>`, JSON-RPC
  state + pushed events), the person's channel (`/ws-me` → refetch `/api/me` for the rail's unread), older pages on
  scroll-up; reconnect with capped backoff. It hands main.rs the same `api::Room` read_room fills, plus `Room::live`
  (receipts, acks, presence, paging). Without a person session (or `DECO_LIVE=0`) reads poll `/mcp` as before.
  Protocol: `docs/socket.md`. `src/live_ui.rs` draws what only live gives (ack lines and readers' faces under messages,
  who is working, the rail's unread badges, your online dot).
- `src/avatar.rs`: people as the web's PersonAvatar: the photo (`/api/avatar/<email>?v=<version>`, versions from the room
  state's `avatars` and /api/me) once fetched, else the generated face; room icons the same way. One fetch thread,
  memory + disk cache (`~/Library/Caches/deco-chat-desktop/images/`), 1-minute negative cache. Live only (read_room has no versions).
- `src/native_app.rs`: native apps, a JSON UI spec (the web card catalog + json-render state/bindings/inputs/actions)
  drawn by egui, no webview. Built-in specs in `apps/*.json`; callTool is limited to read-only tools.
  Message cards use the same engine (`NativeApp::from_card` + `card_ui`, web CardView, chat #663/#666): one per message
  in `App::cards` with this viewer's own state; an element's stored `dyn` (props with bindings) draws, else its normalized
  props (charts as `labels`/`series[].values`, Sparkline `values`, Table `headers`/`rows`). Card layout as the web's: title,
  body, each Actions in a muted footer band, Fields in 2 equal columns, bordered table. Buttons: `setState` runs locally,
  `callTool` is shown off, else `reply`/`value`/label is your answer (`card_answer`); LinkButton `#e…`/`#doc`/`#app:room/…`
  go there, http opens the browser. `$file` loads with key `m:<id>` (CLI session, like room apps).
  Fixtures: `bench/cards.json` (raw) and `bench/cards.stored.json` (what the server stores: regenerate with the chat
  checkout's `shared/card.ts` `cardOf` when the catalog changes); unit tests render them headless.
- `src/composer.rs`: the web's composer. `+` menu (native open panel, `src/mac.rs`), drop on the window, ⌘V of an image
  (`mac.rs` watches ⌘V: egui-winit drops it when the clipboard has no text). Files upload at once as the person
  (`POST /api/books/<id>/files`, raw body + `x-filename`) and show as chips; the message carries their ids (`msg.files`).
  `@par` (read_room's members + @room) and `:sho` suggestions, emoji picker, drafts per room/thread in eframe storage.
- `src/emoji.rs`: colour emoji as Twemoji PNGs (CC-BY 4.0, `assets/emoji/LICENSE.txt`) for the web's shortcode set
  (picker, suggestions, reactions); text in messages stays the font's monochrome glyphs.
- `src/palette.rs`: ⌘K (rooms from the inbox at once; threads and messages from the `search` tool, 250 ms debounce).
- `src/panels.rs`: home (cube or grid on the rail), Nova sala (`/api/books/start`) and Nova mensagem (`/api/friends`)
  dialogs, the right pane's Pessoas / Arquivos / Fixados and the file viewer (`get_file`), images under messages.
  `src/jobs.rs`: their background work (one thread per user action). Writes go as the person (`person::with`).
- `src/people.rs`: the right pane's People & agents as the web's member list (PeoplePanel `members`, 330 pt max): a
  card with "Convidar pessoas" (→ email field, `POST /api/books/<id>/members`) and "Aberta pra @<domain>" (a switch;
  `GET`/`POST /api/books/<id>/org {open}` as the person over HTTP, as the web does: not a socket command; the row shows
  when the GET gives a `domain`, never in a DM), then Online — N / Offline — N (dimmed) / Convidados — N (state
  `pending`/`invited`/`declined`), faces with presence dots (`online`), and under each person their agents
  (`GET /api/books/<id>/agents`, refetched on `/ws-me` `agents {book}`; yours from its `callable` list): mark + listening
  dot, model · repo, @name, "ouvindo" or when seen · N%, context bar (green, yellow ≥ 60, red ≥ 80). Live only.
  Row actions as the web's (people/PeoplePanel.svelte + api.ts), as the person over HTTP: a name opens your DM with them
  (`POST /api/friends`, not for yourself or an invite); on hover an invite shows "copiar" (the web's inviteMessage to
  the clipboard) and "reenviar" (`POST /members` again); × removes a member or cancels an invite after the web's confirm
  (`DELETE /api/books/<id>/members/<email>`; not the owner, you, or a declined invite); "Pedindo pra entrar" (state and
  `requests`/`members` events) lists access requests with "liberar" and × (confirm; `POST /requests {email, ok}`).
  Hovering an agent row draws the web's hover card on the left: model · person, repo · status, Contexto / Sessão de 5h /
  Semana meters (`context.limits`, reset ones left out).
- `src/actions.rs`: every write the web makes from a room, as the person, with the web's UI: the hover toolbar (quick
  reactions, emoji picker, reply, edit, thread, ⋯ copy/delete), reaction chips, reply bar over the composer, edit in
  place, delete confirm, answers to choices / card buttons / permission asks, polls, task toggle/add/rename/owner and
  thread status. Live: `Cmd::RoomCmd` → `Live::send` on the room socket; else a socket of its own (`person::with`), or
  the old /mcp tool (`Cmd::Write`) for the task writes that have one.
- `src/doc_edit.rs`: the doc pane's bar as the web's (title, "Atual (ao vivo) ⌄" versions, ✎ edit, ⤢ expand, ⋯ room/thread
  doc). Editing is plain Markdown text; it saves as the person over the room socket (`doc {text, epic}` 400 ms after the
  last key, then `doc.get`), the web's plain-text path. A change from elsewhere over unsent edits is a conflict banner
  (Usar o atual / Manter o meu). Versions: `doc.versions` / `doc.version`; an old one opens read-only with Restaurar.
  Mermaid blocks are their source under a "Diagrama" label.
- `src/board.rs`: the right pane's Decisões (the room's decision log; × → `decision.del`) and Lembretes (on/off →
  `reminder.enable`, `reminder.delete`; Novo lembrete / Editar upload `reminders/<name>.md`). Both open from ⋮. The web
  has no separate board: a thread's tasks and status are it.
- `src/switcher.rs`: Ctrl+Tab, the macOS ⌘Tab for rooms: hold Ctrl, Tab / Shift+Tab / arrows move, releasing Ctrl opens
  (a tap jumps back to the previous room), Esc cancels, click opens. Rooms by recency of use in this app (eframe storage
  `switcher_mru`), then by last activity. Its keys leave the raw input in `raw_input_hook`, before any widget sees them;
  Ctrl's release is egui-winit's `ModifiersChanged`. `src/blur.rs`: the panel's glass, a glow paint callback that copies
  the framebuffer behind it, dual-Kawase blurs it (1/2 → 1/8 → 1/2) and draws it in the rounded rect with a shadow
  (~1.2 ms GPU per frame at 1360×860, `DECO_BLUR_TIME=1` prints it; only while the panel is open).
- `src/rooms.rs`: offline-first rooms. Every visited room stays in memory (LRU of 30, with its live extras) and a switch
  draws it on the click's frame (a cached room is marked not `connected` until its socket answers, so nothing is sent
  on a snapshot); the socket's state replaces it. On disk: `~/Library/Caches/deco-chat-desktop/rooms/<email>/<room>.json`
  (messages, threads, docs; newest 400 messages; newest 30 files per account, older ones deleted), written on eframe's
  save (every 30 s, quit). The rail and which room was open stay in eframe storage (`cache`, with your full name).
  Another account's email = another directory; scripted runs (`cache_on()` false) never read or write it unless
  `DECO_CACHE_DIR=<dir>` (the offline test). `live.rs` keeps the rooms you left (and at launch the switcher's most
  recent) warm on peek sockets (`/ws/<id>?peek=1`, the web Home Inbox's: live, not reading, not online), 3 at most,
  read with a 1 ms wait. Without network `/ws-me` failing makes the foot say "Offline" (no error banner, no /api/me
  polling) and the app runs on the cache; the sockets keep their capped backoff. Click to messages drawn (release,
  local reference): visited room 3–19 ms (one frame), first visit ~105–125 ms (socket), was 64–115 ms for both.
- `src/skeleton.rs`: a room never seen draws the web's RoomSkeleton (room-shell/RoomSkeleton.svelte) while its socket
  connects: thread rows, the room's mark and name over "Carregando…", three message rows, doc lines; bars pulse (2 s).
- Sidebar foot (main.rs `sidebar_foot`, web UserCenter): your agent (AgentFoot: mark + status dot, "Seu agent" over
  não conectado / desligado nesta sala / computador offline / trabalhando / ouvindo · N%, ⌃⌄ lists your agents from
  `/api/books/<id>/agents` `callable`), then you (photo, full name from /api/me, Online / Reconectando… / Offline).
  Clicking you opens Tema (the web's Settings → Dispositivo): automatic / light / dark, kept in eframe storage
  (`theme`); `DECO_THEME` overrides it for the run. The "Salas com novidades" demo is only `DECO_NATIVE_APP=rooms-news`.
- `src/i18n.rs`: UI text, pt-BR key → English, picked by `LC_ALL`/`LC_MESSAGES`/`LANG` (pt or unset → pt-BR).
- `src/theme.rs`: colour tokens copied from `web/styles/tailwind.css`. `src/md.rs`: small Markdown.
- `src/chart.rs`: LineChart, AreaChart, BarChart, Stat, Sparkline drawn with the egui painter; the contract
  (props, formats, `$file` state from a room's `data/<name>.json`) is `docs/card-charts.md`, the same file as in decocms/chat.
- Rich doc: a doc line `[[app:room/<name>]]` with a room file `apps/<name>.json` draws that native app inline in the doc
  (its `$file` data too); without the `.json` it stays a button that opens `apps/<name>.html`. A doc with
  dashboards gets half the window (up to 720 pt). Doc pane frame time: ~0.3 ms in release (`DECO_BENCH=1`).

## GPUI build (branch `gpui`, experimental)
`gpui/` is a second app on GPUI (crate `gpui-kit` 0.12: Metal, Core Text text and colour emoji, the display's own
refresh rate), to compare with the egui app. Its own Cargo workspace and lockfile; Rust 1.100.1 (`gpui/rust-toolchain.toml`).
- Shares the data layer by path (`#[path = "../../src/…"]`): `api.rs` (shapes), `person.rs` (session, same file as the
  egui app's), `live.rs` (room and person sockets), `i18n.rs`. What `live.rs` needs from egui modules is in `gpui/src/shims.rs`.
- `gpui/src/chat.rs`: the window, drawn as the egui app draws it: the rail (cube, 36 px tiles, unread dots, the three
  buttons), then one rounded surface with the sidebar (room bar, Mine / Open / Done, thread rows with owner, task bar
  and status, Fixados, the foot card), the top bar (search, status pill, Doc and Pessoas pills), messages, composer and
  the doc pane (its bar, a thread's tasks at "## Tarefas"). `rows.rs`: a thread's messages as rows (built once per room
  update: day rule, reply line, agent tile, thread card, file chips, ack lines, readers, the working banner) and how
  one is drawn. `images.rs`: photos and room icons, four fetch threads. `theme.rs`: the same tokens as `src/theme.rs`.
  `shot.rs`: `DECO_SCREENSHOT=<png>` saves the app's own window (no Screen Recording permission needed; the display
  must be awake) and quits; `DECO_SHOT_WAIT_MS` (default 4000).
- Every list is virtualized: the rail and the sidebar on GPUI's `list`, the messages on the kit's `MessageScroller`.
- Live only (needs the person session; the login opens the browser). Drawn but not wired yet (each marked `ponytail:`
  in the code): the search field, the status pill and "Marcar feito", Pessoas, ⋮, the rail's three buttons, the
  composer's `+` / emoji / microphone, the doc bar's versions / edit / expand, task checkboxes. Not there yet: cards
  (a placeholder box; a ```card fence shows as code), images and the file viewer, reactions and other writes besides
  posting, older pages on scroll-up, ⌘K, Ctrl+Tab, the offline cache, the generated faces and marbles (a tinted
  initial stands in), your agent's real state in the foot (from acks and receipts only).
- Frame pacing: GPUI's 30 fps Low Power and 60 fps thermal caps are off (`main.rs`); `DECO_FPS=1` redraws every frame
  and prints the frames per second (118–119 on a 120 Hz display, release build).
```bash
cd gpui && cargo run --release                      # or scripts/bundle-gpui.sh → gpui/target/deco.chat GPUI.app
DECO_ROOM=<id> DECO_EPIC=<epic> DECO_THEME=dark cargo run --release
DECO_FIXTURE=<read_room.json> cargo run --release   # one room from a saved read_room answer: no session, no network
```

## Known limits (v0.1)
- Without a person session reads go through `/mcp` with the CLI session (40 newest messages, no receipts/acks/presence).
- Live: waits badges and busy ✻ on rail tiles (from /api/me) are not drawn yet; your agent's @name (read_room `you_are`) is
  not in the socket state, so the foot says "agent".
- Posting as the person needs decocms/chat#656 deployed; until then the login says the server has no `person` scope.
- `read_room` (not live) returns the newest 40 messages of the room; epics show the ones among them.
- Room apps (`apps/<name>.html`, from `[[app:room/<name>]]` doc lines and app_open cards) open in a WKWebView
  over the doc pane (`src/apps.rs`, crate `wry`, child of eframe's window). Untrusted: null origin, no IPC, no token,
  no navigation or new windows. No MCP Apps bridge yet (apps that read/post the room show empty).
- No connection (non-room) MCP apps yet. Not yet: forward, copy link, message history (owner), task delete and due
  date, the emoji picker's search (a fixed grid of 32), a pending/unconfirmed state on interactive answers.
- Uploads, new rooms, DMs, invites and pins need the person session on the server (decocms/chat#656), like posts.
- Arquivos lists the files of the messages read_room gives (newest 40), not the room's whole file list; People without
  a person session has no presence, org switch, agents or row actions (read_room has none). People's writes have no
  "Aguardando confirmação…" / unconfirmed state (the web's 20 s/10 s session timers): an error shows, success is the
  room's next members event. The home's list is the inbox's rooms with news, not the web's "waits".
- Dates ("Hoje", weekdays) stay Portuguese; emoji inside message text are monochrome.
- Message cards: no "Abrir em tela cheia" for tables, no `#m<id>` scroll-to-message; a `$file` card needs the CLI session.
  The web collapses "🚀 No ar" deploy cards into a quiet line; the desktop draws them as cards.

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
DECO_SIDE=people DECO_ROOM=<id> cargo run              # opens on the People pane
DECO_SWITCHER=1 DECO_SCREENSHOT=/tmp/x.png cargo run           # the Ctrl+Tab panel held open (DECO_PROBE=room_switcher checks keys)
DECO_SKELETON=1 DECO_THEME_MENU=1 DECO_SCREENSHOT=/tmp/x.png cargo run  # the loading skeleton (room never taken), Tema held open
DECO_SWITCH_BENCH=1 <live env> cargo run --release     # prints ms from click to messages drawn: first visit, visited, visited
DECO_CACHE_DIR=<dir> <live env> DECO_FRAMES=20 cargo run  # writes the room cache there; then a dead DECO_ORIGIN = the offline launch
cargo run -- post <room> <thread|main> "text"         # smoke test of the agent post path (/mcp)
cargo run -- post-me <room> <thread|main> "text"      # the same as the person (logs in on first use)
cargo run -- logout                                   # forget the person session (deletes its file)
DECO_PERSON_FILE=bench/out/.home/person.json cargo run  # the person session in that 0600 file (tests)
LANG=en_US.UTF-8 cargo run                            # English UI (pt-BR when the locale is Portuguese or unset)
DECO_ORIGIN=http://127.0.0.1:8797 DECO_NO_BROWSER=1 cargo run -- post-me …  # against a local chat Worker
DECO_PERSON_FILE=/tmp/p.json DECO_ORIGIN=… cargo run   # live as the person from that file session
DECO_LIVE=0 cargo run                                  # force /mcp polling
cargo test
```
Keep `cargo build` warning-free and `cargo test` green.

## Package (macOS)
```bash
scripts/bundle.sh          # cargo build --release → target/deco.chat Desktop.app (Info.plist, assets/AppIcon.icns)
scripts/release.sh         # bundle + zip + `gh release create v<Cargo version>` on decocms/chat-desktop (bump Cargo.toml first)
scripts/dev-install.sh     # bundle → /Applications on this Mac; the running app reopens itself on the new build (src/update.rs)
scripts/install.sh         # a teammate's install: newest release → /Applications (needs `gh auth login`, Apple Silicon)
```
Bundle id `com.decocms.chat.desktop`, the icon of decocms/chat's tray app. No bun, no cargo-bundle. Not signed with a
certificate and not notarized (the linker's ad hoc signature only), so macOS would block a browser download of it; nothing is
installed by bundle.sh; `install.sh` copies the release to /Applications and drops the download quarantine.
The `deco-chat` CLI is optional: without its session the app logs in as the person and runs live; only room apps'
files, native app tools and the /mcp fallback need the CLI.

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
- Visual: 8 states (main/epic × light/dark, doc closed, narrow, People pane light/dark) captured from both at the same
  size (`DECO_SIZE`, `DECO_DOC=0`, `DECO_SIDE=people` ↔ the web's `vb.restingPane`). Per region (boxes from the web's DOM) and per state: of the 4×4 px blocks with ink,
  the share with a desktop block within 8 px of the same ink and colour (YIQ 0.1, parity's threshold).
- Interactions: each check is run live on the web (inconclusive if the web fails it) and on the desktop with
  `DECO_PROBE=<check>` (src/probe.rs feeds egui scripted input, prints a verdict; posts are swallowed).
- Score: overall = mean(visual, interactions) (critical checks weigh 3), capped at 79 while a critical check fails
  (parity's cap). Output: `bench/out/<label>/{report.md,report.json,<state>.png}` (web | desktop | diff).
- `DECO_BENCH_PORT=<port>` runs the reference on another port (two benches at once); `--keep` leaves it up.
  The person session for writes is a placeholder in `bench/out/.home/person.json` (0600): the local Worker takes the
  person from DEV_EMAIL on loopback.
- Writes: `write_*` checks run in a room of their own; each seeds a target, does the write on the web and on the
  desktop (`DECO_PROBE=write_…`, `DECO_PROBE_MSG=<id>`; only these probes really send, and only to a loopback origin),
  then reads the room's state as ana to check it landed. `write_open_org` toggles "Aberta pra @example.test" and reads
  `GET /api/books/<id>/org` back. Other test people act through the local Worker's `dev_as` cookie: in the bench room
  bia joins (her agent reads it with model, repo and the CLI's `x-deco-chat-context`/`-limits` headers: the agent row
  under a person in the people-* states), davi stays invited, carla asks to come in. People checks: `people_copy_invite`,
  `agent_hover_card`, `write_people_dm` (bench room; target via `DECO_PROBE_MSG=<email>`) and, in the write room on a
  fresh person each, `write_people_remove` / `_resend` / `_approve` / `_deny` (verified on the room state's
  members/pending/requests; a resend leaves no trace, so it checks the 200 and that the invite stays).
- Cards: a "Sala de cards" room with one thread per card of `bench/cards.json` (states `card-<name>`; `data/demo.json`
  uploaded with `upload_file`), the check `card_set_state` and the write `write_card_reply`.
- `bench/GAPS.md`: the prioritized gap list, one subagent task per item.
- `bench/ref.ts`: the reference Worker (export, start, stop) and the seeding helpers; `bench/mem.ts` uses them too.

## Memory bench (desktop vs Tauri-equivalent vs Chrome)
```bash
DECO_BENCH_WEB=<decocms/chat checkout with node_modules> bun bench/mem.ts [--runs 3] [--label x] [--only desktop,webview,chrome]
bun bench/mem.ts --render <label>          # re-render a report from its report.json
```
- Builds `target/deco.chat.app` (scripts/bundle.sh) and `examples/webview.rs` (wry WKWebView + winit, what Tauri runs on
  macOS), runs its own reference export (`bench/out/web-ref-mem`) on 127.0.0.1:8815 (`DECO_MEM_PORT`) and seeds one room:
  a doc, 60 messages, a thread, 4 PNGs 2880×1800 (drawn by the script) in the last message. Window 1360×860.
- Per run, one client after the other (desktop, webview, Chrome headless (the new headless, page 1360×860 at scale 2) with a temp profile and fake media
  devices): launch, 40 s to load and settle, 30 s idle sampled every 3 s with `footprint` + `ps`; then it is stopped and
  its processes waited out. The desktop gets a temp `HOME` (no app state or image cache shared with yours).
- Nothing takes the keyboard: scripted desktop runs (`!cache_on()`: VIBEBOOK_HOME, DECO_PROBE, DECO_SCREENSHOT,
  DECO_ORIGIN) and the webview open as accessory apps (no Dock icon, never frontmost, window not key).
- WebKit's helpers (children of launchd) are attributed by responsible pid: the webview example runs its shell as a
  child that is its own responsible process (`responsibility_spawnattrs_setdisclaim`), so other apps' WebKit never counts.
- Output: `bench/out/mem/<label>/{report.html,report.json}`: medians (min–max) of footprint, renderer-only, peak, idle CPU,
  threads, processes, disk; the desktop's footprint categories (MALLOC / IOSurface / IOAccelerator); one line per run
  appended to `bench/mem-history.jsonl` (committed: the report's history chart).
