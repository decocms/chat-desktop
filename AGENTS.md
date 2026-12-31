# deco-chat-desktop

Native desktop client for deco.chat, written from zero in Rust (eframe/egui, glow, no browser engine).
Runs on macOS (the reference), Windows (x86_64-pc-windows-msvc) and Linux (x86_64-unknown-linux-gnu, X11 or Wayland):
it is the deco.chat app (window + menu bar icon in one), released from this repo on all four runners (the Tauri `tray/` is gone). macOS-only
code sits behind `cfg(target_os = "macos")` (`src/mac.rs`, objc2/AppKit); what Windows and Linux do instead is in
"Known limits" → "Windows and Linux". CI (`.github/workflows/ci.yml`) builds on all three on every PR (no unit tests in CI);
on main it packages Windows and Linux with a stand-in CLI (and hc on Windows) and draws the Linux window once under Xvfb (`linux.png`
in the run's artifacts). Prints: CI on main runs `scripts/screenshots.sh` on Linux under Xvfb (room, cards, inbox,
group, notifications, the menu bar panel; light and dark; sample data from `bench/session-mock.py`, no account;
artifacts `screenshots` and `screenshots.png`). Locally: `cargo build && scripts/screenshots.sh [out] [state,…]`
(PNGs in `bench/out/screenshots`; Linux without a display: `xvfb-run -a scripts/screenshots.sh`). CI's step stops at 900 s (ci.yml), so on
GitHub Actions the script draws every state light, then dark until `SHOTS_BUDGET` (780 s) is spent; the sheet shrinks
its prints to stay under ImageMagick's 16K-pixel limit.
Room: https://chat.decocms.com/b/e557920a4fe6 (report progress there). Repo: decocms/chat-desktop (public, MIT).

## Release / deploy (read this before shipping)

Each repo deploys itself (Dex, Dec 2026): decocms/chat = the web (its Worker), the `deco-chat` CLI on npm and the
plugins; **this repo = the deco.chat app** (the window and the menu bar icon, macOS / Windows / Linux). The old
standalone "deco.chat Desktop.app" (`v0.x` releases, `release.sh`, its self-updater) is retired: one app, deco.chat.

`.github/workflows/release.yml`:
- A merge to `main` whose `Cargo.toml` version has no tag `v<version>` yet **is the release**: four builds (macOS arm64
  and x86_64 `deco.chat-macos-<arch>.app.tar.gz` + `.dmg`, Windows `deco.chat-windows-x86_64.msi`, Linux
  `deco.chat-linux-x86_64.AppImage` + `.deb`, the names setup.sh and the download page use), then the GitHub release
  `v<version>` here (marked latest) with `SHA256SUMS.txt` and `release.json` (`{version, cli, commit}`: the CLI inside),
  in one `gh release create`. Other pushes build nothing.
- The version is `Cargo.toml`'s, and it is the deco.chat version people see (Info.plist's CFBundleShortVersionString,
  `DECO_CHAT_APP_VERSION` on Windows/Linux; the core compares it). It must be above the newest deco.chat
  (`https://chat.decocms.com/api/tray/latest`), or the run fails: installed apps would never update to it. The line
  goes on from deco.chat 1.10.59 (the last one built by decocms/chat as `tray-v1.10.59`).
- Beside the executable: the `deco-chat` CLI (decocms/chat's npm package `@decocms/chat`, its `cli.mjs` checked
  against the registry's sha512 and compiled with `bun build --compile` for the target) and, on Windows only, herdr-core `hc`
  (pinned version + SHA-256), from `scripts/bins.ts` (`bun scripts/bins.ts [<triple>] [<CLI version>]` → `target/bins/`).
  The CLI is npm's `latest` when the run starts (input `cli_version` picks another), the same for the four builds; the
  release notes name it and the commit. A new CLI reaches the app's users only with an app release (on macOS the app's
  `deco-chat` is the person's CLI), so:
- **The agents' terminals** (Gimenes, 2026-12-22: the app no longer ships hc). On macOS and Linux the CLI hosts them
  itself: `bun build --compile` puts Bun in it, and Bun has the PTY, so nothing must be installed. An `hc` on PATH is
  the person's, and the CLI takes it first (decocms/chat#1691). `scripts/bins.ts` refuses a CLI older than 1.10.221, which
  needs hc. An update from a version that shipped hc: the agents in it stay there until they end, and `src/old_hc.rs`
  keeps an `hc` for the CLI while a herdr-core runs (Linux: a link to the running program; macOS: a copy of the replaced
  bundle's), because with none the runner opens no agent. Not covered: on macOS the app replaced by hand from the .dmg
  while agents run in its hc (the runner waits until they end). Windows still ships hc: when an update takes hc away
  while agents run in it, nothing there can tell which processes they are, and each agent would run twice. Agents in
  native terminals end with the core (an update of the app, "Sair") and
  open again with their conversation.
- **A new CLI on npm is a patch release by itself** (Dex, Dec 2026, "B + A"). Every 15 minutes (schedule; also a
  `repository_dispatch` `deco-chat-cli`, and by hand with `mode` cli-patch) `scripts/plan.ts` compares npm's latest
  `@decocms/chat` with the newest release's `release.json` `cli`. Newer: it builds the next patch (1.11.0 → 1.11.1)
  with that CLI, commits `chore(release): <version> with deco-chat CLI <cli> (automatic)` (Cargo.toml + Cargo.lock) to
  `main` as github-actions (GITHUB_TOKEN: that push starts no workflow) and publishes `v<version>` at that commit.
  Guards (`scripts/plan.ts`): nothing when the CLIs match (so no loop) or before the first release with
  a `release.json`; a `Cargo.toml` version raised by hand and not released yet wins (its release takes npm's CLI
  anyway; when that version is the bot's own commit whose release failed, a `cli-patch` run by hand releases it as it
  is); a patch number already tagged is skipped; a blip (npm, the site) skips without failing; an automatic run that
  failed holds the schedule for 6 h (then it tries again; a `cli-patch` by hand runs at once); when `main` moved during
  the build, the commit is refused and nothing is released (the next run builds again). A merge to `main` in the
  minute between the bot's commit and its `gh release create` starts a push run that builds that version again and
  fails at `gh release create` (the release exists): a red run, never a second release. Automatic runs queue apart from
  releases by version (two concurrency groups), so a schedule never cancels a pending release by version. The other
  half (A) is decocms/chat's: the CLI inside the app sends `x-deco-chat-app`, and the server's update hint compares it
  with `/api/tray/latest`'s `cli` (this `release.json`), so app users are never told to update before such an app
  exists. decocms/chat's `publish-cli.yml` can send the `repository_dispatch` to cut the wait from 15 minutes to
  one; it needs a token there that may dispatch on this repo (not set up: the schedule alone is enough).
  `main` has no branch protection; if it gets one, the bot's commit needs a bypass (or the run fails at the push).
- **macOS signing** (Gui, Dec 2026): until the company has its own Apple Developer account, the Mac builds are signed
  with Gui's personal Developer ID (team `V8H62PWVV9`; Gatekeeper shows his legal name). The repository's secrets, set
  by Gui from his own terminal (`gh secret set NAME -R decocms/chat-desktop < file`), never pasted anywhere:
  `APPLE_CERTIFICATE` (base64 of the "Developer ID Application" .p12) + `APPLE_CERTIFICATE_PASSWORD`, and for
  notarization either a **team** App Store Connect API key (`APPLE_API_KEY_P8` = the .p8's text, `APPLE_API_KEY` = key
  id, `APPLE_API_ISSUER`; individual keys cannot notarize) or `APPLE_ID` + `APPLE_PASSWORD` (app-specific) +
  `APPLE_TEAM_ID`. With them, the macOS builds import the certificate into a temporary keychain, `scripts/sign-mac.sh`
  signs inside out with the hardened runtime and a timestamp (`deco-chat`: `scripts/macos/deco-chat.entitlements`,
  allow-jit for Bun; the app: `scripts/macos/app.entitlements`, audio-input for calls), and
  `scripts/notarize-mac.sh` notarizes and staples the .app (before the .app.tar.gz and the .dmg are made from it), then
  the signed .dmg. Without the certificate's secrets (forks, or before they exist) the builds are ad hoc as before.
  Moving to the company's team later changes the Team ID in the designated requirement: macOS asks again for the
  permissions it granted (notifications are kept by bundle id; microphone etc. are asked again) and Keychain items
  made by the old signature would ask for access: so keep the session in its 0600 file (person.rs) until then.
- By hand: Actions → Release → Run workflow. `dry_run` (default on) only builds: the files are in the run's artifacts
  (`app-<system>`); every build has calls (`--features calls`, release.yml `CALLS`). Off, on `main`, it publishes the version if it is new. A pull request that changes the release
  files (release.yml, `scripts/bins.ts`, `scripts/plan.ts`, bundle.sh, package.sh, the .wxs) or
  `Cargo.toml` (a version bump) runs it as a dry run; its plan also prints what the schedule would do now.
- How people get it: decocms/chat's `/api/tray/latest` (5-minute edge cache) answers the newest of this repo's
  releases (those with `SHA256SUMS.txt`) and decocms/chat's old `tray-v*` ones, with each file's link. The core's
  update line (the sidebar foot's "Nova versão", the menu's "Instalar atualização") reads it and runs decocms/chat's
  `setup.sh`, which downloads from those links; new installs: `curl -fsSL https://chat.decocms.com/setup.sh | sh`
  or chat.decocms.com/download. Those live in decocms/chat (core): changing them is a PR there.
- **What is new (every version bump needs it).** Gui, Dec 2026: "every update should have like 1-3 bullet points,
  short, describing new features", a reason to update. A version bump adds `release-notes/<version>.json`:
  `{"pt": ["..."], "en": ["..."]}`, 1 to 3 lines for people (not a changelog: "Resumo do dia no Inbox, com triagem"),
  each at most 56 characters (one line of the card, cut with "…"; the pointer or the focus on the card grows it upward and shows them whole), English the same lines (optional; the card falls back to pt).
  Write them from the PRs since the last release (`git log v<last>..main`). `scripts/plan.ts` checks the file: a
  pull request that bumps the version, and the release, fail without it (a dry run by hand only warns); a CLI patch
  (automatic) has none. The release's notes open with them ("## Novidades", "## What's new"), and its `release.json`
  carries `notes`, the notes of the newest 20 versions up to it, newest first. decocms/chat's `/api/tray/latest`
  passes them on; the app's update card ("Nova versão" and "Pronto · Reiniciar agora", src/update_ui.rs) shows those of
  every version above the installed one, newest first, at most 3 (updater.rs `notes_between`). No notes (an older
  server, offline): the card as before. Prints: screenshots.sh `update-ready`, `update-ready-en`, `update-offer`, `update-ready-hover`, `update-offer-hover`.

The first release from here (1.11.0) waits for decocms/chat's side (the PR that makes `/api/tray/latest` read this
repo and `setup.sh` download from its links, and the CLI 1.10.60 it publishes): merge and deploy that first, then
the version bump here. Published before it, the release reaches nobody (the server still reads only decocms/chat)
and carries the older CLI.

Does a release carry a fix? Its notes name `decocms/chat-desktop@<sha>`: check the fix is in that SHA's history. On a
downloaded app: `strings deco.chat.app/Contents/MacOS/deco-chat-desktop | grep '<a string the fix added>'`.
Never test the release on your installed app: build with `dry_run`, or locally with `scripts/bundle.sh` and a fake CLI
(`APP_CLI` = a script running bench/fake-core.sh).

## How changes land (merge policy)

Gui, 2026-12-02. The same section is in decocms/chat, chat-ux, chat-desktop, chat-ios and chat-android. Only "In this
repo" changes from repo to repo. The goal: fast evolution with little review deadlock. Good tests let everyone on the
team ship; a senior review is kept for the parts that are expensive to get wrong.

Two tiers:

- **Surfaces**: decocms/chat-desktop, chat-ios, chat-android and chat-ux. A green PR may be merged by its author.
  Green = every CI check passes, and each finding of the PR's review in the deco.chat room decentralized code review
  (https://chat.decocms.com/b/27bb021889d1: a thread per PR, where a Reviewer agent reviews it with the deco-pr-review
  skill) is fixed or answered. Most reviews there come after the merge, so do not wait for one: fix forward when it
  comes. cubic is no longer used (Gui, Dec 27 2026).
  Everyone on the team is invited to open PRs here and ship them to production. No human
  approval is needed; ask for one when you want a second opinion.
- **Core**: decocms/chat, the whole repo: the web app, the Workers and the server, the CLI and the plugins, the data
  model (D1 and Durable Object schemas, migrations, stored formats), the protocols and APIs that the clients depend on
  (`/api`, `/ws`, `/realtime`, `/api/rpc`, `/mcp`, OAuth) and the architecture. A PR here also needs an approving review
  from one senior engineer before it merges: Gimenes (`tlgimenes`), Dex (`vibe-dex`), Tavano (`guitavano`), Guilherme
  (Gui, `vibegui`), Camudo or França (`pedrofrxncx`). The author is not the approver. In an incident (production
  broken, `main` red) a fix may merge on green, and a senior reviews it after the merge, in the same PR.

What makes green worth trusting:

1. Tests cover the change. New behavior gets a test that fails without it; a bug fix gets a test that reproduces the
   bug. A test that still passes with the feature removed does not count. Use the repo's end-to-end tools too ("In this
   repo").
2. CI runs on every PR. Never merge red. Never skip, weaken or turn off a check to get green.
3. `main` is always shippable: a merge to `main` is a release, or goes out with the next one. If `main` breaks, fix
   forward at once before other work ("After your PR merges").
4. Risky, large or half-done work goes in behind a feature flag, off by default, so it merges early and in small PRs.
   Remove the flag when the feature is done.
5. Small PRs: one feature or one epic per PR.

After your PR merges (Gimenes, 2026-12-18). PR CI is fast (lint, compile, quick checks); the long e2e, device and
loopback tests run only on `main`, so `main` is where a change is verified:

- Watch `main`'s CI run for your merge commit until it completes (`gh run list --branch main --commit <sha>`, then
  `gh run watch <id>`). Each merge commit gets its own run on `main`; only PR runs cancel each other.
- If `main` goes red, open a follow-up fix PR at once: fix forward; revert only when a fix is not quick. Link the PR
  that broke `main` in the fix PR, and say so in the deco.chat thread.
- Never leave `main` red, and merge nothing on a red `main` except the fix.

Across repos:

- A surface change that needs a core change waits: the core PR merges and deploys first, then the surface PR.
- Core keeps protocols backward compatible: add fields and routes; do not change or remove what a released client
  reads until no supported client reads it (write the compatibility window in the PR). So each surface ships on its own.
- When what a person sees changes, update decocms/chat-ux (status, `where`, CHANGELOG) in the same delivery.
  Open that chat-ux PR with this one (steps: `skills/chat-ux-sync/SKILL.md` in decocms/chat-ux) and link it in this
  PR's body, or write a line `chat-ux: n/a — <reason>`: the `chat-ux sync` check (`.github/chat-ux-sync/`) fails a
  feature PR without one. Flip the status to `ok` when this PR merges.

In this repo:

- Tier: surface. Merge your own PR when it is green.
- Green: `CI` (`cargo build --all-targets` with warnings as errors on macOS, Windows and Linux; the Windows and Linux
  packages and the Linux window under Xvfb run on main only). Review: the PR's thread in the room above. Before the PR,
  also run the parity bench states and checks of the area (`bun bench/bench.ts --only …`) and look at a
  `DECO_SCREENSHOT` of a visible change; put both in the PR. A parity PR (desktop ≈ web) also runs the pixel parity check (`bun bench/parity.ts`, "Pixel parity
  check" below) with a check for each region it touches, and puts its report table in the PR.
- Shipping: this repo releases itself (`.github/workflows/release.yml`): a merge that raises `Cargo.toml`'s version
  publishes deco.chat `v<version>` here, and installed apps offer it within minutes. A merge without a bump ships with
  the next one, so `main` must always be releasable. How to release: "Release / deploy" above.
- Flags: none at run time. `DECO_TRAY_MENU=0` is an escape hatch (the CLI's menu instead of the one built in Rust,
  `src/tray_menu.rs`, which is the default). For an app the LaunchAgent or Finder opens: `launchctl setenv
  DECO_TRAY_MENU 0`, then quit and reopen it (`launchctl unsetenv DECO_TRAY_MENU` undoes it). Other `DECO_*` variables are for scripted runs only. For a per-person flag, read the
  server's `flags` from `/api/me` (decocms/chat `src/flags.ts`; adding a flag there is a core change).
  No local flags: the pinned rooms (`src/convos.rs`) are on for everyone; `DECO_ACTIVE_CONVOS=0` turns them off for a
  scripted run (the parity benches set it), `=hover` holds the first tile's panel open.
- Local signoff (`gh ci-ok`, [decocms/gh-ci-ok](https://github.com/decocms/gh-ci-ok)): the `ci-ok` commit status is
  green when either Actions or your machine ran the checks. Push, then `gh ci-ok` runs `.github/ci-ok.yml` (`cargo
  build --all-targets` and `cargo test --all-targets` with warnings as errors). It refuses a dirty tree or an unpushed
  HEAD, cancels the `CI` runs for the commit at start, and posts `ci-ok` = success or failure at the end (`gh ci-ok
  rerun` hands a failed commit back to Actions). In `ci.yml`, the `gate` job skips the `build` matrix when `ci-ok` is
  already success or a local run is alive, and the `ci-ok-post` job posts success when the jobs passed. A local run builds
  only your own system: the other systems' `cfg(target_os)` code is not compiled. After a change to that code, let
  Actions run (do not sign off locally). `ci-ok` is the check that branch protection will require. Trust: anyone with
  write access can post a status; the description says who signed off.
- Gaps: the parity bench, the probes and the memory bench are not in CI (they need a decocms/chat checkout). `main` has
  no branch protection, so nothing stops a red merge.

## How it works
- `src/api.rs`: calls the same `/mcp` tool endpoint as the `deco-chat` CLI (`inbox`, `read_room`, `post`),
  with the CLI's session in `~/.vibebook/session.json`. Reads the token, never prints or writes it;
  when it is near expiry, runs `deco-chat call inbox` so the CLI refreshes it under its lock.
- `src/main.rs`: the UI. Regions and sizes follow the web (`~/Projects/chat/web`): rail 68 px (72 on macOS: the
  traffic lights sit over it, moved to x 8 / 29 / 50 by mac.rs, 8 pt clear of the card, and put back there whenever AppKit lays them out again: `DECO_PROBE=traffic_lights`; the rail's top, the cube with its pinned rooms' block and all under it, sits `rail_lift` lower, 13 pt at zoom 1, so the block's rounded top starts 8 pt under the lights at any zoom), the threads' box 272 (8 from the surface, the top bar and the chat; place.rs), the top bar 52 over the box and the chat, one 1 px `border` line per
  edge (the card's outline is drawn once; panels draw no strokes of their own), doc half of the room right of the sidebar (chat 50/50 doc, ≥ 260 doc, ≥ 320 chat) until its edge is dragged, composer card. One network thread; one poller (inbox every 15 s,
  reloads the open room only when its `last_activity` moved).
- `src/person.rs`: posts go as the person, not as an agent. First post opens the login in the browser
  (loopback OAuth with PKCE, scope `person`; server side is decocms/chat#656). The session lives in the
  0600 file `~/Library/Application Support/deco-chat-desktop/person-<host>.json` (not the Keychain: the ad hoc signature
  changes every build and the Keychain asked for the password on each update), refreshed an hour at a time; `DECO_PERSON_FILE=<path>`
  picks another file (tests, the bench). Scripted runs (DECO_SCREENSHOT, DECO_PROBE, DECO_ORIGIN,
  VIBEBOOK_HOME) never read the session file at start: they go live only with `DECO_PERSON_FILE`. The post
  and every room command go as `room.command` over `POST /api/rpc` (the content API), like the web app's.
  One session per process (`Store`): `/realtime`, `/api/rpc`, /api/me, writes, uploads and avatars all take their token from
  it (`Person` is a handle), because the server (workers-oauth-provider) rotates the refresh token on each refresh and
  keeps only the one just used as a spare: two copies refreshing on their own killed each other's token (the bug where
  the login "expired" after a while and only a relaunch helped). Renewed 5 min before the access token ends (the live
  thread looks every 60 s) and after any 401 (HTTP or a socket's upgrade): one refresh at a time under the lock, the
  callers that waited take its token, the call is retried once. Before spending the refresh token it takes the file's
  lock (`person-<host>.json.lock`, across processes) and re-reads the file: a pair another process saved is taken instead. A refresh refused with 400/401 = `Expired` (the file is forgotten
  while it still holds that pair); no answer or a 5xx = a plain error, retried 5 s later, never expired. Every 401 goes
  through one gate (person.rs `Gate`, web's `checkSession`, decocms/chat#1495): one refresh at most every 30 s; a 401
  again within that time (or `/realtime` closed with 4401) reads `/api/me` (at most once in 30 s) and only its 401
  expires the session; its 200, a 5xx or no network fail that call alone. Expired, every
  call fails at once with `Expired` (no browser pops up from a write); `Person::login` installs the new session and
  bumps `logins`. The UI (login.rs `session_bar`): over the composer "Sua sessão expirou · Entre de novo pra enviar e
  receber mensagens" with "Entrar de novo" (the same browser login, on a thread of its own), Enter keeps the draft,
  a message on its way comes back to the composer, your face at the rail's foot says "Sessão expirada" (grey dot, its tooltip), the room stays on its
  cache; no raw error banner (a failed login says "Não deu pra entrar. Tente de novo.", the why on hover).
- `src/live.rs`: with a person session the app is live, like the web's data flow (web/features/ws-me-dataflow): one
  socket, `/realtime` (content-free `room` notices with message ids, the shown rooms' `live` events, and `me` → refetch
  `/api/me` for the rail's unread, and `/api/inbox` while the home is open: on open, then after each such /api/me, 3 s
  apart at most), and the content API (`POST /api/rpc`): the open room read with `room.get` on the thread on screen,
  `room.here` every 30 s (online, it reads for you, its live events come; the first marks the room read), changed
  messages read by id (`messages.getMany`, applied whole), a `state` notice with no live event before it reads the room
  again (500 ms, once a burst), every command by `room.command` and every beat by `room.here` (each on a sender thread of its own, in order; `older`
  pages on scroll-up are a command too; a replay's notices are one `getMany` per room). `/realtime?since=<seq>` after a drop, `resync` reads again; every (re)connect reads
  the shown rooms again (live events are not logged). Reconnect with capped backoff (each call takes the token from
  person.rs's `Store`, so a renewed one; a 401 renews and retries once). An expired session (`Out::Expired`) stops every
  connect, read and beat (not counted as failures: the foot doesn't turn "Offline"); a new login (`Person::logins`
  moves) opens `/realtime` again at once with the new token, reads every shown room and /api/me. It hands main.rs the
  same `api::Room` read_room fills, plus `Room::live` (receipts, acks, presence, paging). Without a person session (or
  `DECO_LIVE=0`) reads poll `/mcp` as before. No code opens the deprecated `/ws/<room>` (`?peek=1`, `?call=1`) or
  `/ws-me` (decocms/chat#794): a test scans src/ and examples/ for them, and person.rs `socket` refuses any path but
  `/realtime`. Protocol: `docs/realtime.md`. `src/live_ui.rs` draws what only live gives (ack lines and readers' faces under messages,
  who is working, your online dot; "Pedir de novo", web model.ts resumeStatuses, Pamela thread 3a2c316c: under a request
  of yours that an agent took and went quiet on, no message of it since, a "– claude de Caio parou · 25 min" line with
  an outline xs button that replies "@<full form> retoma isto?" (`resumed`; your replies that mention it are tries,
  their acks count for the request, a fresh try reads "está fazendo isso" for 5 min, two tries say "sem resposta"), or
  "Ligar <agent>" for an agent of yours that is off here (agents.rs `own_row`, the "Seus agents" switch); others still
  see its face. Print: screenshots.sh `resume`, session-mock.py midia r-pedir) and the rail's badges as the web's RailRoom (from /api/me: the news pill on the rail's
  edge, the turning ✻ while an agent works, the green call speaker, the red number of what waits on you there; the
  cube carries every wait). Under the cube, the DMs with something new (web RailDm, home/model.ts unreadDms: live.rs
  `unread_dms`, not "Você", not the open one, newest first): the person's round face, the new messages (the id gap since
  you read it, at least 1) as ds::badge's red number in its corner, a line, then the rooms; a click opens the DM, a right
  click is its menu. nav.ts state `rail-dm`. The rooms' list scrolls between that line and the bottom buttons, the tiles'
  10 pt gap after the last one too (its red number whole at the end); `DECO_RAIL_END=1` opens it scrolled to the end
  (screenshots: bench/session-mock.py `rail` at `DECO_SIZE=1000x560`).
- `src/icons.rs`: the icons are the web's own Untitled UI SVGs (`assets/icons/<name>.svg`, from decocms/chat
  `web/lib/studio/icons.ts`, @untitledui/icons 0.0.23; how to add one: `assets/icons/README.md`), built in and rasterized
  with resvg once per (icon, pixels), tinted with the caller's colour. Never draw an icon by hand: only the three Untitled UI
  lacks (double tick, quote, pause) are. `DECO_DS_GALLERY=icons` shows them all.
- `src/cube.rs`: the rail's home cube, the web's own shader (`assets/cube.frag`, verbatim from cubeShader.ts) in a glow
  paint callback at the window's pixel density; still at rest, one turn every 6 s while an agent works in any of your
  rooms (it finishes the turn when that stops). While the cube or a ✻ turns the app repaints in steps of 150 ms (`ds::motion::loop_frame`); scripted runs
  stay still (the bench's web runs with reduced motion).
- `src/avatar.rs`: people as the web's PersonAvatar: the photo (`/api/avatar/<email>?v=<version>`, versions from the room
  state's `avatars` and /api/me) once fetched, else the generated face; room icons the same way. One fetch thread,
  memory + disk cache (`~/Library/Caches/deco-chat-desktop/images/`), a 403 or 404 is never asked again for that version, any other failure after a minute or when `/realtime` reconnects. Live only (read_room has no versions).
- `src/native_app.rs`: native apps, a JSON UI spec (the web card catalog + json-render state/bindings/inputs/actions)
  drawn by egui, no webview. Built-in specs in `apps/*.json`; callTool is limited to read-only tools.
  Message cards use the same engine (`NativeApp::from_card` + `card_ui`, web CardView, chat #663/#666): one per message
  in `App::cards` with this viewer's own state; an element's stored `dyn` (props with bindings) draws, else its normalized
  props (charts as `labels`/`series[].values`, Sparkline `values`, Table `headers`/`rows`). Card layout as the web's: title,
  body, each Actions in a muted footer band, Fields in 2 equal columns, bordered table. Buttons: `setState` runs locally,
  `callTool` is shown off, else `reply`/`value`/label is your answer (`card_answer`); LinkButton `#e…`/`#doc`/`#app:room/…`
  go there, http opens the browser. `$file` loads with key `m:<id>` (as the person, like room apps).
  A doc's ```card fence draws the same way (`native_app::doc_card`, the web's DocumentCard → cardOf; state per thread +
  block index): the `{root, elements}` spec, or one component given flat (`{"type":"table","title","columns","rows"}`,
  which the web's cardOf refuses and shows as code); anything else stays a code block. Its LinkButtons go there as a
  message card's do (main.rs `card_ui` routes every card's link; `#app:room/<name>` opens that app beside the doc;
  `bench/session-mock.py doc-apps` has one: `DECO_PROBE_STEPS=wait:120,tap:card_link,wait:400`).
  Fixtures: `bench/cards.json` (raw) and `bench/cards.stored.json` (what the server stores: regenerate with the chat
  checkout's `shared/card.ts` `cardOf` when the catalog changes); unit tests render them headless.
- `src/composer.rs`: the web's composer. `+` menu (native open panel, `src/mac.rs`), drop on the window, ⌘V of an image
  (`mac.rs` watches ⌘V: egui-winit drops it when the clipboard has no text). Files upload at once as the person
  (`POST /api/books/<id>/files`, raw body + `x-filename`) and show as chips; the message carries their ids (`msg.files`).
  The field is body text (14) on the web's 20 px lines, its buttons stay on the last line (`field_row`), the ring shows only with
  the focus. `@par`, `#sal` and `:sho` suggestions, emoji picker. `#` lists your rooms and groups, last opened first
  (`mention_rooms`), then threads of all your rooms (the web: only the open room's). `@` lists as the web's mentionPicks: the room's people, then every agent
  by its full form `@<handle>-<agent>` (yours "seu agent nesta sala" / "no sandbox", another person's "Ana · claude";
  from People's `/api/books/<id>/agents` read: `callable` rows that are on + the `roster`'s agents of others with an
  id, no webhook), then @room, ranked as the web's mentionRank (`mention_rank`: exact handle, handle start, a name
  word's start, the email's start, then anywhere from 2 typed characters; ties keep that order, your agents above
  other people's); a pick inserts the web's mentionInsert (`[@valls-claude](…/a/<id>)`, a person with a
  uid `[@ana](…/u/<uid>)`, else `@handle`), and the field shows a mention link as its purple @name (no mark). Typed
  agent full forms of the roster draw as mentions; a bare `@claude` names no agent (as the server).
  `DECO_AGENTS_FILE=<json>` (scripted runs) gives the open room's agents read from a file (screenshots offline). Drafts per room/thread (text + the reply,
  64 at most, the oldest go: the web's draftStore) in eframe storage `composer_drafts`; a draft whose thread is gone
  shows under the composer as "Rascunhos de conversas removidas: N" → "Revisar rascunho" (Copiar / Descartar rascunho).
  Checks before a send as the web's submit: uploads done, the reply still there, ≤ 4000 characters; errors in the web's
  words (`outbox::error_text` = composer/model.ts composerError). A failed upload's card has "Tentar novamente" (the
  bytes are kept until the room has the file); ⌘V of files copied in Finder attaches them (arboard `file_list`).
- `src/dictation.rs`: "Ditar texto" (chat-ux `composer.dictation`; the web's composer/dictation.ts + speech.ts audio
  path, decocms/chat#1730). From the + menu's "Ditar texto", the mic in the field (the web's mic records a voice message,
  which the desktop does not have; Android's mic dictates too), or a hold of the space bar in the focused field (350 ms;
  a tap types its space at once, a hold takes it back and dictates until the bar goes up). Listening, the + is "Descartar
  ditado" (trash, puts the draft back), then a red dot and the time, no emoji, the mic is the red "Parar de ditar", and
  "Ouvindo… Escape para parar." under the box; stopped, "Refinando transcrição…" over it while the WAV (16 kHz mono)
  goes to the server's `POST /api/books/<id>/stt?lang=&prompt=` (Whisper; the prompt is drafts.ts `speechPrompt`: the
  room, its people, its open threads) as the person (saved session only), and the text lands after the draft as it was
  (a space between). Never sent by itself; Enter while it listens stops it and sends once the text is in. Esc, typing,
  another thread or the composer leaving the screen stop it and drop the audio. No microphone: "Sem acesso ao
  microfone." (the draft kept); else "Não deu para ditar." (snackbar). Timeouts as the web's (20 s to open, 5 s to
  stop, 20 s to transcribe; past 4 MB it fails). Live words, macOS only (Dex, deco.chat thread d24a3b50, "Mac ao vivo
  + Whisper no fim"): as the web's browser recognizer, `src/speech_mac.rs` runs SFSpeechRecognizer on this Mac only
  (`requiresOnDeviceRecognition`; never Apple's servers) on the dictation's own audio (`dictation_capture`'s `hear`,
  AVAudioPCMBuffers: one microphone); its words land after the draft as they come (`Event::Partial`, dictation.rs
  `Heard` joins utterances when the recognizer starts over after a pause), freeze at the stop, and Whisper's text
  replaces them; Whisper failing, timing out or saying nothing keeps them (no snackbar; Enter's send goes with them).
  Esc and Descartar take them out. The permission (Info.plist's NSSpeechRecognitionUsageDescription, bundle.sh with
  the microphone's) is asked on the first dictation, after the microphone's, its audio waiting for the answer; refused,
  restricted, no on-device model for the language (`dictation::locale`: pt-BR / en-US), no usage text (`cargo run`:
  asking would abort) or a scripted run = Whisper alone, nothing said (`live_plan`). macOS 26's SpeechAnalyzer is
  Swift-only (no objc2 bindings), so not used. Windows and Linux: the text comes once, at the end. The microphone is the calls' (call/media.rs `dictation_capture`: the platform ADM
  with AEC/NS/AGC and the macOS permission, through two in-process PeerConnections, the received track off so
  nothing plays), so it needs `--features calls` (every release); without it "Não deu para ditar.". Scripted runs:
  `DECO_CALL_AUDIO` or silence, never the real mic; `deco-chat-desktop dictation-engine` checks that path headless;
  `bench/dictation.sh` drives the app against session-mock.py's `/stt`. `DECO_DICTATION_DEMO=listening|refining|live|
  live-refining` draws a state (screenshots.sh `composer-menu`, `dictation`, `dictation-refining`, `dictation-live`,
  `dictation-live-refining`). Tests: `cargo test dictation` (the live words with a fake recognizer). Not checked by any
  test: the recognizer itself (it needs the person's permission; never on CI).
- `src/new_thread.rs`: "Nova thread" (decocms/chat#1572/#1577/#1580), one dialog from the Inbox's + menu, a room's +
  and ⌘N (Ctrl+N off a Mac). The Inbox and ⌘N open it with a room picker in the header (Recentes ⌘1–9, Outras salas,
  ⌘↑/⌘↓); a room's + fixes the room. Its field is the room's own composer (composer.rs `composer` with `App::launching`).
  Enter = `epic` + `msg`, then open; ⌘Enter = make and stay ("Thread criada em X · Abrir"); Esc keeps a draft per room.
  `DECO_NEW_THREAD_DEMO=inbox|picker|room` draws it; screenshots.sh `new-thread-mention*`. Divergence (Viktor, Dec
  2026): the web opens it with ⌥⌘N because a page cannot take ⌘N; the app takes ⌘N, and on a Mac ⌥⌘N works too (not
  Ctrl+Alt+N off a Mac: AltGr+N types a letter on some layouts).
- `src/thread_menu.rs`: also ⌘⇧E (Ctrl+Shift+E off a Mac), the web's RoomHeader key: the open thread is done, or open again
  (the same `row_status` as the menu, its notice). Nothing in the main thread; from the composer too (Gui, thread
  000df478: it no longer makes a code block there). Done here, the thread leaves the list on screen while it stays done
  (`smart.gone`: the room's, Todas too, or the Inbox's beside it) and the next row opens in its place (`next_after_done`,
  `smart_after_done`; beside the Inbox the next *thread*: a DM between is skipped, it has no done, so ⌘⇧E again goes
  on: Gui, msg 8844); `bench/thread-stays.sh` (the room) and `bench/inbox-done.sh` (Pra você, ⌘⇧E three times) show it.
  The keys in gray `kbd`s after the words (`done_key_list`, `ds::tooltip::Tip::keys`) on the status pill's tooltip and
  the open row's ✓; at the right of the thread menu's status item and of the open Inbox row's Marcar como feita.
- The thread menu's order (web ThreadMenu): Copiar link da thread, Renomear thread (`can_rename_thread`; the open
  thread's title becomes its field, another thread opens first), one read item never disabled (Pamela, deco.chat
  04b8d09e: "Marcar como lida" while the row is bold, `inbox::thread_bold`, else "Marcar como não lida"; `POST
  /api/books/<id>/threads/<thread>/read {read}`, decocms/chat; drawn at once, a refusal reads /api/me again; the open
  thread marked unread gives way to the room's main), Não tenho interesse, the status item, Webhooks, then Deletar thread.
- "Não tenho interesse" (the web's words for dismissing a thread's notifications; `src/thread_actions.rs`, web ThreadMenu, decocms/chat#1363): in the thread menu after Copiar
  link, for an open thread you have not dismissed. `thread.dismiss {id, seen_id}`, `seen_id` the last message the menu
  showed when it opened; the thread leaves Pra você and stops counting until someone takes part again (`room.get`
  `dismissedThreads`, the `threadFollow` event). "Notificações dispensadas"; the server's `thread changed` says "A thread
  tem mensagens novas. Abra a thread e tente de novo.".
- `src/broadcast.rs`: broadcasts ("Comunicados", decocms/chat#1380/#1381), the recipient's side. Each recipient gets a
  thread in the DM with the sender, with one task they own and no thread owner; the thread carries `broadcast {mode,
  due, sender}` (api.rs `Epic`). Its card under the DM's line says "Comunicado · prazo … · <state>" with the sender's
  face; the thread's origin box has "Para você" and "Marcar como feito" (or "Ciente"): `epic.status` done with `via:
  "broadcast"`, live only (the server refuses the agent's /mcp write). Done, the chat ends with "✓ <recipient> fez
  isso" / "está ciente". The `c<task>` wait (text `mode|due`) is a person's ask in the Inbox, its line "Comunicado de
  <name> · prazo <day>", its verb "Marcar como feito" (before an @mention of the same
  thread), and ✓ resolves it (the server marks the thread done). It is never a banner (its DM line already alerted).
  Screens: `scripts/screenshots.sh broadcast-*` (mock mode `broadcast`).
- `src/broadcast_compose.rs`: the sender's "Novo comunicado" (web BroadcastComposer.svelte, composer.ts, model.ts):
  from the + (Nova mensagem's top row) or a room's menu ("Comunicado para a sala", adds its chip). Para: domains
  (`GET /api/broadcasts/domains[?from=room]`), rooms, people (`GET /api/broadcasts/people?q=`, 250 ms), the server's
  live list (`POST /api/broadcasts/preview`, 300 ms) with via, Tirar / Desfazer and Excluídos; Mensagem: Título 200,
  Mensagem 4000, Feito/Ciente, a due day (its own month calendar); "Enviar para N pessoas" waits 5 s with Desfazer,
  then `POST /api/broadcasts` with the draft's client_id, and opens the tracker thread (`GET /api/broadcasts/<id>`).
  The draft lives in memory per account until sent. Screens: `broadcast-new`, `broadcast-new-write`,
  `broadcast-new-undo` (mock mode `smart`, `DECO_BROADCAST=pick|write|undo`).
- `src/thread_actions.rs`: "Deletar thread" and "Renomear thread" (web threadActions.ts, session.ts, shared/threadKill.ts;
  contract decocms/chat-ux `room-sidebar.kill-thread`, `room-shell.rename-thread`). Deletar: the thread menu's last
  item, after a separator, red, only for who may (`can_kill_thread`: your email in the epic's `can_kill`, or without it
  its owner); no confirmation, the row leaves at once (a room copy that still has it is drawn without it), `epic.kill
  {id, via}` (`menu` from the row, `header` from the title's right click), the open thread goes back to main, and the
  room's notice says "Thread deletada" with "Desfazer" for 5 s (`epic.restore`; "Thread de volta" or "Não deu pra
  desfazer…"; the thread comes back with the room's copy). A refusal puts the row back in its place and says "Não deu
  pra deletar a thread…". Renomear: a click on the open thread's title (any member, not main/call; `can_rename_thread`)
  makes it a frameless field, all selected, ≤ 200 characters; on hover the title is on `accent` with a pencil after
  it (its place always kept). Enter or a click away saves the trimmed title when it is new (`renamed_title`), drawn at
  once; Esc cancels; a refusal puts the old title back with "Não deu pra renomear a thread…". These answers come back
  by thread (live.rs `Out::Epic`), never as the error banner; a lost answer (timeout, network) keeps what is drawn.
  Someone else's delete or rename arrives as `epicsPatch` (no notice). Prints: screenshots.sh `thread-*` (session-mock.py
  `threads`; `THREADS_REFUSE=kill|rename` makes the mock refuse them).
- `src/flip.rs`: the room sidebar's rows slide to their new places when the order changes (web lib/components/flipList.ts,
  220 ms): a thread that goes to the top on a new message is seen moving there; not on another room, chip or search,
  nor with reduced motion. The Inbox's Pra você list slides the same way (smart_inbox.rs `conversas_list`), and your
  send puts its thread row on top of the read ones at once for 30 s (`App::sent_to`/`sent_at`, web home/personal.ts
  `sent`/`bump`, ACTIVITY_MS; max only).
- `src/room_for_you.rs` (state, no egui): the room's "Pra você" chip follows the server, as the web's (RoomScene
  `scopedForYou`, room-sidebar/inbox.ts `scopedForYou` / `scopedForYouPreview`): `GET /api/inbox/threads?room=`
  (paged, `scope_complete`); a row is in when open, not dismissed, and the server lists it, it waits on you, or it is in
  the room's own 10-row preview while the scope is incomplete. Read again 2 s after the room's waits change, a dismiss
  the room took or a new preview thread; the list's foot grows the preview a page, then reads the next page.
- `src/forward.rs` (rules, no egui) and `src/forward_ui.rs` (drawing, files): picking messages to copy or forward (web
  features/forward). "Encaminhar" in a message's bar (after Editar on yours, after Responder on others') starts it with
  that message picked: rows step 32 px aside for a checkbox, a click anywhere on a row toggles it, Shift+click gives the
  range the last click's state, and what is inside a row does nothing. `pickable`: a message with text or files; not a
  notice, reminder, deploy, presence or call line, deleted or unsent message, or your Claude's question once answered.
  The bar has the composer's place (its draft kept): Cancelar, Copiar, Encaminhar; with no room for the count it is the
  web's phone bar (✕, "Copiar" as its icon). Esc closes the picker first, then ends it; so does another conversation.
  The server has no forward command: the messages become one quote block (`package`: "Encaminhado de <room> › <thread>",
  author and time, text, files' names). Copiar puts it on the clipboard. "Encaminhar para…" lists this room, your rooms
  and DMs, and from 2 characters the threads of other rooms (`/api/search`); a choice reads each file, goes there, and
  that composer takes the package once (`Forward::take`: same account, room and thread, within 60 s) after its draft and
  uploads the files as any attachment. Nothing is sent before Enter. A file that fails keeps the picker open and is
  named. `POST /api/books/<id>/forwarded` gets counts only, and its failure is ignored. A scripted run never touches the
  clipboard. Checks: `bench/forward.sh`; prints: screenshots.sh `forward-*` (session-mock.py `forward`).
- `src/mdkeys.rs`: the web's markdownShortcuts.ts: ⌘B/⌘I/⌘U/⌘E/⌘⇧X/⌘⇧9/⌘⇧K in the composer (the code block only from the bar: ⌘⇧E is the thread's done), a URL pasted over a
  selection makes a link, a formatting bar (DS popover + icon buttons, each tip shows its keys) over the selection
  while text is selected (the selection is mapped through the field's chip view; the web has only a hints strip). The
  field styles the marks as you type (`md::field_marks`: markers muted, the text bold/italic/…; not on the web). A person's message renders the marks (`md::person`: inlineMarks.ts + project.ts `human`: bold, italic,
  `__underline__`, strikethrough, `code`, quotes and ``` blocks).
- `src/outbox.rs`: the web's optimistic send (composer/outbox.ts + drafts.ts deliver). Enter empties the box and the
  message pops in at once at the end of its thread (arrive.rs, the web's `row-arrive`: 360 ms ease-out-quint, height
  from 0, fade, 96 % → 100 %), faded to 55 % while it goes (no words), until the room's copy with the same `client_id`
  takes its place and fades back to whole (200 ms). Any live append of up to 3 rows pops in the same way. The room answers by that id (live.rs: the `msg` command's room.command answer, `Out::Sent`); no
  copy 10 s after an ok = "unconfirmed". The no-answer deadline counts from when its call leaves (live.rs `Out::Left`),
  not from Enter, and while that HTTP call is in flight it stays "enviando…" up to 35 s (`IN_FLIGHT_MAX`, past the
  client's 30 s timeout): a slow server is not "Não enviada"; a call that never leaves fails after 60 s (`QUEUED_MAX`).
  Sends have a lane of their own in live.rs (never behind `thread.open` / `doc.get` / `older`), and a failed or slow
  (≥ 10 s) send, and each one shown as "Não enviada", goes to the log (`send: …`). A failure that may not have landed (offline, lost answer, conflict) stays as
  "Não enviada · Tentar de novo · Apagar" (retry = same client_id: never a duplicate; a new one after an idempotency
  conflict), retried once by itself when the room is live again; a refusal for good (blocked, invalid, any reason) stays
  there too, even with the composer empty: never back in the composer, which stays as it is (Pamela #4624); a known
  refusal's sentence (`snackbar::REFUSALS`) is the hover of "Não enviada". Kept across launches (eframe storage `outbox`). A text over 4000 characters
  (`TEXT_LIMIT`, the server's MESSAGE_TEXT_LIMIT, which cuts longer texts) is never sent as text: as Discord's
  message.txt, Enviar uploads it as `mensagem.md` / `message.md` (`composer::long_text_file`, the attachment path) and
  the message goes with that file and no text once the upload is ready (`Composer::auto_send`; a failed upload stays a
  card to retry and send by hand). Over the limit the box says "Vai como arquivo .md" (muted), not an error.
  `DECO_COMPOSER_DEMO=sending|failed|limit|orphan|orphan-review|attach-failed` seeds those states for screenshots
  (`limit`: a 4001-character draft, the hint); `DECO_PROBE=write_composer_send` / `write_composer_retry` (with
  `DECO_COMPOSER_DEMO=failed`) send for real to a loopback bench and check one copy; `write_composer_long` sends a long
  text and checks one message with `mensagem.md` and no text.
- `src/emoji.rs`: every emoji in colour, as an image. On macOS Apple's, as a Mac browser shows the web
  (`src/emoji_apple.rs`): CoreText draws the system's Apple Color Emoji (sbix bitmaps) into an RGBA texture at run
  time, nothing of Apple's in the repo or the binary; one texture per emoji and size bucket (32/40/48/64/96/160 px, the
  font's own strikes: the drawn width × pixels per point, mipmapped below), made on first paint (~0.2 ms each at 32 px;
  the picker paints only its visible cells). A sequence the font doesn't draw as one glyph (the newest emoji on an older
  macOS) or no font: Twemoji, as on Windows and Linux. Twemoji 72×72 PNGs (CC-BY 4.0, `assets/emoji/LICENSE.txt`): all
  4009 of Twemoji 17.0.3 unmodified in `assets/emoji/twemoji.bin` (4.3 MB; `scripts/twemoji.sh [tag]` repacks it),
  decoded on first use into a mipmapped texture; their names are also the sequences an emoji can be.
  `DECO_COMPOSER_DEMO=emoji` opens the composer's picker (screenshots). The pickers (the composer's, the edit box's, the toolbar's reaction 🙂 and the one
  beside a message's reactions, all `composer::emoji_popover`) list the web's catalog (`catalog`: `assets/emoji/emojiData.json`, a copy of decocms/chat
  web/features/composer/emojiData.json; copy it again when the web's changes) by category, with the web's search
  (`picks`: Portuguese/English names, words, :shortcodes:), its jump bar, sticky titles and Recentes (`recent`: your last
  16, per account, in eframe storage `emoji_recent`; the edit box has none, as the web's). Enter in the search picks the
  first listed; ↓ goes into the grid. The picker, suggestions and reactions paint them
  (`paint`); all other text goes
  through `install`'s end-of-pass hook: each painted text shape with emoji is taken out of its layer, its emoji glyphs
  collapsed and the images drawn in their place (font size × 1.1, on the text's baseline), same layer, order and clip;
  swapped galleys cached by address (~16 µs/frame median on an emoji room, release). Sequences (ZWJ, skin tones, flags,
  keycaps) match longest-first against Twemoji's names; a lone text-style symbol (↗ ▶ ☑ ©, the UI's glyphs) stays text
  unless U+FE0F follows, as in a browser. Layout stays the font's: the glyphs underneath are the full Noto Emoji
  (`assets/NotoEmoji.ttf`, OFL, after Inter and Menlo), also the fallback for an emoji Twemoji lacks.
- `src/jump.rs`: going to a message as the web's chat viewport (chat-viewport/controller.ts): a `#m<id>` link, a link
  to this app (`<origin>/b/<room>?t=…#m<id>`, appLinks.ts), a reply's quote, "ver na sala principal", the @ over the
  composer, the review chip over it and a Pra você row of a task of yours in review (both "Pedido de ok", decocms/chat#1660: the `t` wait's `about.msg`; the chip goes to each ask
  in turn, the oldest first, src/waitbar.rs `review_jumps`; the row, src/inbox_ask.rs `open_at`) put the message in the middle and highlight it 1.8 s (`bg-accent`); not loaded, its thread's older pages are read for it (15 at
  most, "Buscando a mensagem…", then "Não achei essa mensagem nesta sala."). The "Carregando…" line over a thread with
  older messages loads the page before (once you scrolled up, within 150 px, or a click) and the list keeps your place
  (`Anchor`). "Criar thread" on a main-room message offers "Thread criada · Desfazer" for 5 s (`epic.del`, then back to
  the message). Probes: `quote_jump`, `message_link_jump` (DECO_PROBE_MSG), `older_keeps_place`, `write_thread_undo`.
- `src/unread.rs`: new messages as in WhatsApp (decocms/chat#1498, chat-viewport/controller.ts, JumpToLatest.svelte,
  UnreadDivider.svelte; decision `wa-new-messages`). A room or thread opens at its first unread message under "N
  mensagens não lidas", 48 px from the top (read point: /api/me `read_id` when the room opened, `RoomRef::read_id`,
  raised by what you saw of the thread in this run); all read or not known: at the newest, as before. A banner or an
  Inbox row, a "Pra você" row, the home's item and a brief's "needs" row open the same way, never at their message
  (Gimenes df22340d msgs 3648 and 3748, decocms/chat#1502 `one-open-rule`); quotes, search hits and `#m` links still
  go to theirs. ↓ over the composer while you are away
  (your scroll, a jump, the line) and new lines came (not yours; "99+") or you are a chat height above the newest; @
  over it while a mention of you after the read point is not seen: a tap jumps to the next (jump.rs). A tap on ↓ glides
  to the newest (300 ms, CSS ease; chat#1500): from more than two chat heights up it jumps at once to one chat height
  above the end first; a list that grows meanwhile is aimed at its new end; with reduced motion it jumps. Within 80 px
  of the newest counts as there (the list follows new lines; controller.ts `atBottom`). What came while the window was
  in the background (unfocused, minimized) gets the line when you come back, where the list is (web `visibility`).
  A thread card under its message (main.rs `thread_card`) shows "N novas" ("1 nova"; en "N new") at the end of its title
  line, only on a thread you follow (main.rs `follows_thread`, web inbox.ts `followsThread`: open, not dismissed, and you
  made it, wrote there, your agent wrote there or you were @mentioned there, its first message too) that the live room
  lists as unread; N is `State::unread_in`, the number its line would show if it opened now (decocms/chat#1615,
  chat-ux `room-sidebar.thread-card-news`). The DS Badge (`Brand` = the web's `lime`, `sm`) with its text in the token
  `brand_lime_text` (`--vb-brand-lime-text`: `#4a6b00` light, `#d0ec1a` dark). The same limit as the line: an open of the
  room reads it, so a thread you did not open shows no pill at the room's next open. Prints: screenshots.sh
  `thread-card-news*` (session-mock.py `linhas`, room `r-novas`).
- `src/palette.rs`: ⌘K and the rail's 🔍, the web's SearchPalette: Salas and Mensagens diretas from /api/me at once (the
  query inside a title or folder, lower case, accents off, punctuation as spaces, every word in any order or the query
  without separators, so "deco chat", "decochat" and "desktop deco" find "deco.chat desktop"; 12 at most, the same name
  first, then names that start with it, then rail order; then "Você" and your DMs with their faces; a query not found
  whole marks each of its words),
  Threads (· feita) and Nas conversas (the snippet in two lines, room › topic) from `GET /api/search?q=` as the person
  (the CLI's `search` tool without a person session), 250 ms after typing stops, 2+ characters; the query marked in
  brand/30; a spinner in the field while it searches; the web's empty lines, partial-results and error rows with
  Tentar novamente; ↑↓ (the row kept in view), ↵, Esc. A message opens its thread at it (a jump). With nothing typed,
  Recentes is first: the last 3 places on screen but this one (`src/recent.rs`: room + thread, main included, 10 kept
  per account in eframe storage, gone at sign-out, the call's chat never). A link to a room of this app pasted there is
  the one row (`links::pasted`), never searched; an invite or another site's link is text. A room's row has its star.
  Prints: screenshots.sh `palette-*` (session-mock.py mode `busca`).
- `src/digits.rs`: ⌘1 to ⌘8 (and ⌃1 to ⌃8; Ctrl elsewhere) open the first rows of the room's list as drawn, also while you
  type; not in its search, under a dialog or with the sidebar closed. The hovered row shows its keys (`digits-hover`).
- `src/links.rs`: deco.chat links read like the web's router (`applicationRoute`): a link to the person's server opens
  in the app, `/b/<id>` with `?t=`/`#e<id>` (thread), `#m<id>` (a jump, `src/jump.rs`), `#f<id>` (the file in the viewer once a loaded message shows it), `#doc[:thread]`,
  `#app:<conn>[/<tool>]`; `/` and `/?inbox` the Inbox room (`home_route`); `/settings`, `/archived` (a link's, not the app's own pages) and other servers in the browser. A bare
  hash in a message is the open room's and keeps its thread. `DECO_LINK=<link>` opens at one on launch. A link to this app
  (its chip, or the plain URL on chat.decocms.com or this server) is `src/applinks.rs`'s first, as is `decochat://`.
  `src/history.rs`: back/forward (⌘[ ⌘]; Ctrl+[ ] and Alt+← → on Windows and Linux, taken before a text field sees
  them; the mouse's buttons, a two-finger swipe, the top bar's ← →) over rooms, threads and the home, like the
  browser's; a room + thread opened together is one step. Back keeps 50 places; a thread a step lands on that its room
  no longer has (deleted) is skipped once the room's threads are known (main.rs `stepped_frame`).
- `src/company.rs`: the rail's grid is "Salas da empresa" (web CompanyRooms.svelte), not the home (the cube is): for a
  company email only (shared/dm.ts corporateDomain), a popover beside it with the rooms open to your domain that you
  did not join (`GET /api/org/rooms`), new ones first with a "Nova" pill and a red dot on the button, Entrar
  (`POST /api/books/<id>/request`, lets you in, the room opens); opening it marks them seen (`POST /api/org/rooms/seen`).
- The rail's 📖 (room_menu.rs `open_guide`, web RailButton book-open-01): `GET /guide` as the person, which makes or
  updates your "deco.chat docs" room and redirects to it; the landing `/b/<id>` opens like a link. Room cache
  (rooms.rs): every visited room on disk for 7 days (the web replica's expiry, 300 at most), `logout` deletes that account's and leaves `signed_out`, so the app (open or next launch) drops its rail, order
  and rooms and doesn't write them back;
  each file keeps the server's state with its resume point (`Room::state`), so a room opened from it resumes too.
- `src/inbox.rs`: what the Inbox reads, no egui: `GET /api/inbox/threads` as the person (`parse_threads`; the older
  `/api/inbox` by `parse`, the parity bench) read leniently (`#[serde(default)]`, unknown fields ignored, a row that
  doesn't read is dropped) with the /api/me it came after (`Who`: names, DMs, groups). `followed_threads` is the one
  list of open threads for you (not done, not dismissed, each once) that Pra você and Todas draw from (smart_inbox.rs);
  `is_done`, `thread_bold`, `fold`, `preview`, `since`, `mention_spans`, `choices_in` and `thread_wait` are read across
  the app. `Inbox` holds the last answer (live.rs `Worker::home`, `Cmd::Home` while the Inbox's lists show). The old
  home's model (its three tabs, the one list, ✓ and its Undo window, the filter, the briefing, the item's workspace)
  is gone with the old home (Pamela m7440).
- The new Inbox (`src/smart_inbox.rs`; Pamela, Dec 2026; the web's smart Inbox, decocms/chat#1238/#1254/#1267/#1270,
  with no client flag: the server decides). Out of your DMs, the rail's cube first reopens the DM or group you had open
  last, at its thread (`src/resume.rs`, eframe `last_convo`; Viktor, 2026-12-21, decocms/chat#1573); in a DM, a group, the
  Inbox or beside its list, or when the Inbox or @chat was the last one, it opens the Inbox. A room opened by itself
  (the rail, the lists, the switcher, search) reopens the thread you left there (`room_views`; a link, a DM, a group
  and the room on screen open on main; a thread gone or done gives way to main once the room answers). This overrides
  web #1514/#1522 (this app's #328) on the computer only. The rail's cube sends `POST /api/smart-inbox` as the person (saved session
  only) on every click, as the web's open does: it answers your Inbox room's id (`si` + 20 hex) and asks your agents for
  the day's review there (server side, at most once a day). With the id known (kept in the account's `cache`) the room
  opens at once and the POST still goes, whatever it answers (see "No Inbox to open" below). The place is named once, in the
  top bar (`src/place.rs`, web PlacePill, decocms/chat#1784, Pamela, deco.chat thread a2bc8406; it replaced the
  sidebar's "C · topo" header of #1770): a pill (32 high, radius 10, its 20 px icon with a 2 px ring at 50 %, a 14 % wash;
  no colour: the muted fill, no ring), and on the rail only the open tile's bar on the edge (`rail_mark`: no ring, Pamela). The Inbox's places (`App::inbox_place`: the Inbox, a thread beside its list, a DM, a
  group, the landing) put that bar on the cube and none on a room, and their bar starts "Inbox › sala ›
  thread" with only Inbox in a pill (`bar_start`). A room's colour (`src/room_tint.rs`, a port of the web's
  shared/roomTint.ts tested against values the web's function gave, fixtures/room_tint.json): the member's pick, else
  `icon_tint` of /api/me (optional: an older server has none), else the colour nearest to the icon's, worked out here
  when the icon is fetched, else its marble's; an uploaded icon sends its own in `x-icon-tint` (`api_post_icon`). Prints:
  screenshots.sh `place-room`, `place-plain`, `place-icon`, `place-grey`, `place-folder`, `place-thread`, `smart`, `inbox-closed`; `cargo test place::
  room_tint::`. In that room: the sidebar's pills are Pra você, DMs, Não lidas N, Esperando você N and Abertas
  (`smart_nav`, also in a DM or group once the Inbox is known; version B, list_pills.rs). Each is main.rs `filter_chip`,
  the web's FilterChip at its desktop size: 26 high (`PILL_H`), 11 px, 8 either side, the chosen one inverted, 4 apart;
  the row scrolls sideways when they do not fit (trackpad or wheel), each edge with more pills past it fading into the
  sidebar (desktop#392 drew them 28 high at 13 px: they ran past the sidebar's edge, cut mid-pill; Pamela, df22340d). Pra você one
  list, newest first, of your open threads (`/api/inbox/threads`, the home's
  read, asked while it shows: `smart_reads`) and your rooms (thread rows: the room's icon and the opener's face 50/50, "Sala · Nome: texto", time, the red number of its waits; a thread that waits on you says why in the
  preview's place, "Sala · Ana pede algo a você", with “the request” and "Próxima ação: …" in its tooltip and a click
  that opens the thread by the one open rule (its read point under the unread line, else the end; not the asking
  message, decocms/chat#1502; a task of yours in review is the exception: it opens at the agent's ask, the `t` wait's
  `about.msg`, lit, and its dismissal's seen point is not that ask, decocms/chat#1660): `src/inbox_ask.rs`, the web's threadInbox.ts waitAsk/inboxAsk and askView, no
  priority pill; a right click (or Shift+F10 on the focused row, else the open one, under it: ds/menu.rs `ContextMenu::keys`, web roomMenuTrigger.ts) opens the thread's menu, Copiar link da thread, Não tenho interesse (`thread.dismiss`; the row
  is out while it is pending, a failure brings it back with "Não deu pra dispensar as notificações. Tente de novo.", and a
  dismissal confirmed at the server's `dismiss_revision` lets the row back when a later read has it with a higher
  `follow_revision`: `Dismissals`, web inbox.ts `dismiss`/`confirmFollowing`) and
  Marcar como feita (`POST /api/books/:id/threads/:epic/done`; the row leaves, the row under it opens beside the list), web
  InboxNav `markDone`; room rows: its icon); DMs is in Pra você's pattern: one
  list of DmNav's rows by time, "Você" among them by its time (always there: the tab is its shortcut; at the bottom before you ever wrote there, as
  the web DmNav `flat`), no "Conversas"
  header and no Caixa de entrada row (`dm_tab`, `dm_nav_in`; the home's DmNav keeps "Você" pinned and the header). No Equipe. The Inbox is the conversation "chat" (next item). The
  doc opens beside the chat with "Uso da semana" (from the room's agents read: `mine[].usage`, one line per computer +
  client, the bar with the warning mark of what the pace would have used by now, the pace as muted text, red only when
  the week runs out first) over the doc; no "Precisa de você" and no agent hint there (decocms/chat#1355: chat's
  summary in the chat has what needs you, and needs no agent). The foot's "Seu agent" box opens "Seus agents" (a DS Dialog): Agents (agents.rs
  `picker_body` with `team`: logos, switches, remove, Adicionar agent; then "Ligar como @nome" for an agent installed on
  an open computer that never joined, `POST /room-agents`) and Uso e ritmo (a card per plan: % of the week, the bar,
  Esperado hoje, Renova, the pace line, the 5-hour window). Pure parts unit-tested (the web's groups.ts, usagePace.ts,
  usage.ts, agents.ts). `DECO_SMART=1|dms|agents|usage` opens it on launch; screenshots `smart*` (session-mock.py
  `smart`). Since Gimenes's web changes of Dec 15 (#12773 to #12860) the sidebar is "Pra você | DMs" (chips, no number:
  #210), and what is said above of Conversas is Pra você': one list of the threads you follow and your DMs and groups (`todas`; no rooms: being
  in one is not following its threads; an agent's reaction is not following either, server side), newest first (no unread part on top, thread 000df478); unread counts are on the rows; DMs is always by time. Both tabs show +. A row opens beside the list (`Smart.beside`: the
  sidebar stays while that room is open; the room picked by itself, on the rail, a list, the switcher or ⌘K, takes its own
  sidebar back, the room already beside the list too: `Smart::room_picked` in main.rs `open_room`, as the web's rail link
  drops `?inbox=1`; the room's name in the top bar of such a thread too, through `open_room`; prints: screenshots.sh `inbox-room-beside`, `inbox-room-picked`, `inbox-room-picked-again`, `inbox-room-crumb`) and keeps its place while open (`hold_open`, web holdOpen.ts); a thread's
  unsent draft takes its last line ("Rascunho: …", `LastWho::Draft`, composer.rs `unsent`). Switching tabs slides the
  list in from the tab's side, 12 pt, 200 ms, fading (none with reduced motion). Not here yet: the phone's foot bar
  (no phone), the review's action buttons (the web has none either).
- chat's summary of the day in the smart Inbox (`src/brief.rs`; decocms/chat#1355, v5 in #1673/#1674, mock v5 approved
  by Pamela in m7690, deco.chat thread 2ab5c1c0). The server posts it there as `ai` (drawn as @vibe) once a day, edited in
  place; its card's state `inbox_brief` holds the summary, which `brief::of` reads and `brief_ui` draws in place of the
  card and the text: the greeting with the counts of what is left, then "Triar agora" (T) on top in its own box ("N
  itens · uns X min · opcional"), "Feito aqui: …" once a row was handled here, and every box at once, each short with its
  own "+N mais" (`NEEDS_ROWS` 3, `DONE_ROWS` 2, `STUCK_ROWS` 2): "Precisa de você · N", "Parecem concluídas · N" (with
  "Concluir todas") and "Paradas · N" (with "Lembrar": shows the line, sends only on "Enviar", the room command `msg` as
  the person). Each row is the room's icon, the title (cut with "…", whole in its tooltip) and "verbo · há X" under it
  (red past a day for decidir); a row that came back after a dismissal adds "↶ voltou: <motivo>" (`Need.back`: mention,
  agent, review, task, reminder, broadcast). A click opens the thread beside the Inbox's list. On hover, or on the row
  J/K focused: Concluir (E), Adiar até amanhã 9h (S) and Dispensar até precisar de você (D) on what needs you, ✓ (E) and
  Não fechar (M) on what looks done, each with its key in the tooltip. Every action goes to the server at once (`View::act`):
  the row leaves now, a refusal brings it back with "Não deu para concluir./adiar./dispensar./manter aberta.". One
  row's Concluir, Adiar, Dispensar or Manter aberta (here and in the triage) has 5 s of "Desfazer" (decocms/chat#1763,
  chat-ux inbox.brief-undo; `brief_undo`, web UndoBar: bg muted, hairline, shadow-lg at the card's foot, centred on the
  item over the triage, not on its thread; drawn apart from the snackbar because the web's is apart too): "Concluída ·
  <título>" and "Desfazer Z"; Z, ⌘Z or Ctrl+Z when no field has the keys (Shift and Alt never). Only the last action;
  none for a reply, a reminder, a batch or a room's main. Its way back (`undo_step`/`undo_op`): Concluir → `epic.status
  doing` (the waits it cleared stay cleared, as on the web), Dispensar → `thread.undismiss {via: "undo"}`, Adiar →
  snooze `{until: now, undo: true}`, Manter → keep `{undo: true}`; the item is open again (on screen in the triage). A
  refusal: "Não deu para desfazer." with "Tentar de novo" and ✕ for 10 s. "N dispensadas · ver" (chat-ux
  inbox.brief-dismissed; eye-off) at the foot of "Precisa de você" (alone, no box, when it is empty) and "Ver as
  dispensadas" after "O que vem agora" in "Tudo em dia" open "Dispensadas hoje" in place: the summary's `dismissed`
  plus what you dismissed here, minus what came back (`dismissed_list`), each row "Sala · dispensada há X" and "Trazer
  de volta" (`thread.undismiss {via: "list"}`; the row comes back as "voltou: você trouxe de volta", back `restored`;
  then the summary is built again). Dispensar is the room command `thread.dismiss {id, private: true, via: row|triage|sweep, client_id}`
  (yours only, no line in the room; the server brings it back when someone needs you there); a room's main has no
  dismissal, so its waits are cleared (`resolve-many` with the row's refs). "Dispensar N paradas…" at the foot of
  "Precisa de você", only when the summary has `sweep` rows, opens a list in place: each row checked, with why ("você
  leu e seguiu em frente", "a conversa seguiu sem você", "quem pediu já resolveu"); Cancelar, or "Dispensar N" (one
  receipt; rows past the card's 12 leave the count too). The triage is a focus mode (`src/triage_focus.rs`;
  decocms/chat#1618, #1643, #1648, chat-ux inbox.triage-focus): an `egui::Area` over the room's card (sidebar and chat;
  the rail stays), drawn right after the rail so its keys come first. Top: "Triagem" · ‹ "Feito hoje: N · N esperando" › ·
  "esc Sair" (a continuous queue, decocms/chat#1763, chat-ux inbox.triage-continuous: no dots, no "k de n"). While it
  is open the summary is built again (`POST /api/smart-inbox/brief`: on open, each minute, 1.5 s after each action;
  brief_tick also reads the open Inbox's copy of the card, so it works with the message off screen): a thread with a new
  ask, or a newer line, after you acted on it (`came_back`) is open again, next (`grow_queue`), with "voltou: nova
  resposta"; a batch's receipt keeps what each of its rows needed (`Receipt.rows`), so each comes back on its own, and a
  thread settled again counts once (decocms/chat#1798); new rows join next too; rows that left the summary still show with their stamp (`Focus.rows`). "Feito
  hoje" counts the summary's receipts (`done_today`), which the triage's actions join at once; the newest summary's
  local state is kept on this device (`store`, data dir `deco-chat-desktop/inbox-brief.json`, like the web's
  localStorage), so another device starts at 0. Left: room · what to do (and "voltou: …"
  while open) and the stamp of what you did there ("concluída", "adiada", "mantida aberta", "respondida", "dispensada até
  precisar de você"), the title (a click opens the thread), "Resumo da thread" (the thread doc's **Agora:** paragraph,
  else the row's line) and "Arquivos" (its pull requests repo#n and files, 2 columns); under it E Concluir, S Adiar
  (menu: Amanhã 9h 1, Segunda 9h 2, Escolher… 3 = broadcast_compose's calendar, at 9:00), R Responder, D Dispensar, M
  Manter aberta (always there; off, with "M só vale para o que parece concluída", unless the row looks done) and the quiet
  line "Dá para voltar a um item com K ou ← e escolher outra ação." (the error in its place); too narrow, the keys wrap
  and the foot grows. Right (460 px): the row's thread (`src/triage_thread.rs`: "THREAD" and "Abrir a thread", the newest
  messages drawn with the chat's own rows, `message_row` in its `origin` mode, read-only: a click opens the thread;
  opened at the newest, scrolling up to "Mensagens anteriores estão na thread"), then R Responder: the room's own composer (composer.rs `composer` drawn by triage_focus.rs
  `triage_composer` for the item's room and thread, as Nova thread binds it; decocms/chat#1677, Pamela m7815/m7825):
  its @ list (the room's members, named from the thread as read), # rooms, emoji and files (`TRIAGE_UPLOADS`); 2-3
  answers by kind while you reply; Enter sends and goes on, Shift+Enter breaks the line, Esc cancels. The send is the
  room's optimistic one (outbox.rs, by `room.command msg` as the person): the reply is at the end of the thread at
  once, faded with "enviando…", and the item's other actions wait; on the server's yes the thread is read again and its
  copy (same client_id) takes the row's place, the item gets "respondida" and after `REPLY_BEAT` (900 ms) the triage
  goes on; a refusal stays as "Não enviada · Tentar de novo · Apagar", with no stamp. Keys: E S R D M, J/K and ← → (bounded; K goes back without undoing), ↵ opens the
  thread (leaving), Esc closes the reply or the menu first, then leaves; after the last open item it leaves by itself
  (450 ms). E, S, D and M go to the server at once; the stamp shows once it took them ("Não deu para salvar." if not).
  Another action on a handled item first takes back what the routes let go of (a done thread opens again with
  `epic.status doing`, a snooze ends now); after D only E is left. Leaving: when nothing waits, "Tudo em dia" in place, no
  snackbar (Dex, `assets/inbox/dex-relax.webp` from decocms/chat, "Feito hoje: N", the counts, "O que vem agora." and
  "Voltar ao resumo"), one line once seen (`Local.end_seen`: after leaving the Inbox or "Voltar ao resumo"); a row that
  arrives since takes the summary back. Esc, "Sair" or opening the thread midway: the summary as it is, whose button is
  "Continuar triagem" (T) with "Feito hoje: N · N esperando" (no "X de Y · faltam N" card any more). Routes: `POST /api/smart-inbox/triage/thread {book_id, thread}` (the item on
  screen and the next one, once per triage; the messages as the room sends them, read by live.rs `preview_room`, ids
  moved by `ID_SHIFT` so egui's per-message state never meets the Inbox's own rows) and `POST /api/smart-inbox/triage`
  (≤ 20 items: `summary`, `prs`, `files`). The phone's sheet, long press and swipe are the web's only.
  The keys belong to the newest summary on screen and never fire while a text field has focus ("Triar agora" takes the
  focus off the composer). Routes, the web's: `POST /api/books/<id>/threads/<epic>/done` (404 = done already) +
  `/api/waits/resolve-many`, `POST /api/smart-inbox/snooze`, `POST /api/smart-inbox/keep {book_id, thread}` (Não
  fechar / M: not offered as done again until a newer line), `room.command thread.dismiss` (private).
  Local state is per message and per run (the web's is per tab). Its words are in brief.rs `COPY` (not i18n.rs: the
  count phrases are also keys of #232's foot line). `DECO_BRIEF=triage|triage-top|triage-done|triage-back|triage-dismiss|
  triage-snooze|triage-reply|triage-undo|triage-answered|end|end-all|end-line|sweep|focus|remind|gap|undo|undo-fail|
  dismissed` opens it in that state; screenshots `brief*`
  (session-mock.py `smart`, whose room ends with the summary).
- The Inbox is one conversation, "chat" (`src/inbox_chat.rs`; Pamela, Dec 2026; decocms/chat#1379, mock chat-inbox-v3).
  chat's notices are written in the Inbox itself (decocms/chat#1460, one Inbox; the legacy channels `ch` + 20 hex stay
  read-only and out of /api/me), as `ai` lines with `client_id` `chat-notice-<key or id>`. Here: the top bar is chat's
  picture (assets/chat-avatar.png, the same file as #228), "chat" and
  "Seu Inbox · avisos, novidades e resumo · (lock) resumo só seu"; "chat" is pinned on top of both tabs (`chat_pinned`:
  the pin, the Inbox's own /api/me row's last line (`inbox_row`: a DM with chat once it has a line) and a bold title
  while it is unread, no dot (#243); it is the DM rows' row, the same `inbox_item`, width, height and mark
  (`conversation_signal`: its @, ask or unread number; web #1463, ConversationRow), with no gap under it; a click is
  the cube's) and the Inbox is not a DM row anywhere (`is_owner_only`:
  `conversas`, `dm_tab`, the home's DMs; inbox.rs `Who` keeps it out of the DMs, so its threads stay threads); chat's
  lines in the Inbox carry "Aviso oficial" (a notice) or "só você vê"
  (the rest: the summary) beside the time, and a notice and a summary never share a header (main.rs `continues`); the
  composer (`composer_mode`, from the room's agents read: your `callable` rows with `on`) is a bar "Ligue seu agent para
  conversar aqui · Ligar" (opens the add-agent dialog) with no agent on, else the box with "Fale com @nome…"; until the
  agents are read, the plain composer. Its words are in its own `COPY`. Screenshots `chat`, `chat-dms`
  (session-mock.py `smart` has the Inbox's row and a notice). Not here: the author is still @vibe until #228 lands
  ("chat" with the mark), and the rail still shows the channel as a room until #230 lists it with the DMs.
- No Inbox to open (Pamela m7440, m7443; the old home and its Caixa de entrada are gone): every way "home" (the cube,
  Configurações → Início, the DM list's Caixa de entrada row, `/` and `/?inbox`, Ir pro Inbox, the refused room's and
  the Archive's way out, a room archived while open) is `smart_inbox.rs` `home_route`. An Inbox id kept from before
  (the account's `cache`) always opens, offline or whatever the server answers, 403/404 included (no home left in
  Back's history). With none kept, `go_home` draws the Inbox's frame (panels.rs `home`: its sidebar, `smart_nav`, and
  beside it `landing_view`) while `POST /api/smart-inbox` answers: "Abrindo o Inbox…", then the room. What the answer
  leaves is `smart_inbox::after` (tested): no answer and nothing kept, the empty Inbox (`Landing::Offline`); an HTTP
  error and nothing kept, the web's ErrorState "Não deu para abrir o Inbox." with Tentar de novo (`Landing::Failed`);
  something kept, it stays open (`Smart::stale`). Offline or stale, the connection chip (snackbar.rs `paint_chip`,
  the same pill) says "Sem conexão · atualizado às HH:MM" (`stale_label`: when /api/me last answered, `copy_at`;
  EN "Offline · updated at HH:MM") and its Tentar de novo reconnects and asks for the Inbox again (`landing_retry`);
  the connection coming back asks again by itself. Screenshots `inbox-opening`, `inbox-failed`, `inbox-offline`,
  `inbox-offline-cache` (mock mode `smart` with `SMART_SLOW` / `SMART_FAIL` / `SMART_DOWN`, `DECO_SMART_ID` a kept id),
  `settings-home`, `settings-home-back`; `pins*` draw over the Inbox (mode `inbox` answers the Inbox room too).
- `src/panels.rs`: the Inbox's frame with no room in it (`home`, above), Nova sala (`/api/books/start`) and Nova
  mensagem (`/api/friends`)
  dialogs, the right pane's Equipe / Arquivos and the file viewer (`get_file`), images under messages.
  `src/jobs.rs`: their background work (one thread per user action). Writes go as the person (`person::with`).
- `src/people.rs`: the right pane's Equipe ("Team"; the web's People pane renamed, decocms/chat#1089) as the web's
  member list (PeoplePanel `members`, 330 pt max), in Pamela's v3 (Dec 2026, one row per person). You are first in
  Online ("você" after your name); under your row only "+ Adicionar agent" (a dashed box; opens the dialog,
  agents.rs `open_wizard`). No switch in the list. Your row is a button (mock v4): its hover shows a small muted "Seus
  agents ›" left of the marks, and a click opens "Seus agents" in a popover beside the row (`team_agents`, 300 wide,
  hits `team_you` / `team_agents`): the compact title, "#sala · só muda aqui", then the sidebar foot's own list
  (agents.rs `picker_body`, one code path: mark, @name, status, client · machine and the switch for this room; with
  `team` each row also carries its usage as #227 made it: the context bar and, on hover, `agent_card` with Contexto /
  Sessão de 5h / Semana) and
  "+ Adicionar agent"; Esc or a click outside closes it. The foot keeps its switches too. Then: a
  card with "Convidar pessoas" (→ the web's InviteDialog, `src/invite_dialog.rs`: emails as chips, typed, pasted as a list or picked from the people you share rooms with (`contacts`), "Ou mande o link da sala" + Copiar link, "Aberta pra @domain" with its explanation, Convites pendentes with copiar / reenviar / Cancelar convite (confirmed in the row), "N pessoas selecionadas", Cancelar / Enviar convites; one `POST /api/books/<id>/members` per email; all sent: it closes and the web's pill says "Convite enviado para {name}" / "{n} convites enviados"; the failed stay as chips with why in a red box. A line under the card is red only for a refusal: `people::notice_tone`) and "Aberta pra @<domain>" (a switch;
  `GET`/`POST /api/books/<id>/org {open}` as the person over HTTP, as the web does: not a socket command; the row shows
  when the GET gives a `domain`, never in a DM), then Online — N / Offline — N (dimmed) / Convidados — N (state
  `pending`/`invited`/`declined`), 40 pt rows: face (28) with its presence dot, the name (the email only in the row's
  hover tooltip), and on the right one chip of the person's agents (Pamela's design "B", mock `equipe-marcas-v3`,
  decocms/chat#1374): the lead agent's 20 pt mark with its status dot and a muted "+N" when there are more (bordered
  then, and on hover; no chip without agents; hits `team_chip_<email>`, also `team_mark_<email>_0`)
  (`GET /api/books/<id>/agents`, refetched on `/realtime` `agents {book}`; yours from its `callable` list, on or off;
  another person's the processes the room sees, `agent_rows`), each with a status dot (`team_row`, `mark_state`): green
  listening, amber working (an ack `doing` from that person's agent on a line of the last 48 h, agents.rs `working`),
  gray off. The lead is the most active (`by_activity`: working, listening, off, else the room's order). No progress
  bar, no @chip, no model text in the row. Live only.
  Row actions as the web's (people/PeoplePanel.svelte + api.ts), as the person over HTTP: a name opens your DM with them
  (`POST /api/friends`, not for yourself or an invite); on hover an invite shows "copiar" (the web's inviteMessage to
  the clipboard) and "reenviar" (`POST /members` again) and × cancels it; a member's row keeps a 24 pt slot at its
  right end (so nothing moves on hover) where the row's hover shows a direct user-minus icon, tooltip "Remover da sala"
  (hit `team_remove_<email>`; no ⋮ menu), both after the web's confirm
  (`DELETE /api/books/<id>/members/<email>`; not the owner, you, or a declined invite); "Pedindo pra entrar" (state and
  `requests`/`members` events) lists access requests with "liberar" and × (confirm; `POST /requests {email, ok}`).
  Hovering the chip opens "Agents de <Nome> · N" on its left (`agents_card`, 320 wide, hits `team_agents_card` /
  `agent_card`; it stays open while the pointer is on it), as the web's TeamAgentsCard: the lead expanded on a muted
  block (tile, @name, client · machine, the status at the right: a dot and ouvindo / trabalhando / desligado / offline;
  then email · plan · model, "Uso" with 5h and Semana bars, the pace tick and the projection sentence, Contexto, and
  machine · visto), the others compact (head, then one line of 5h / Semana mini bars, or "Sem uso informado" (yours
  only) · visto). Plan usage (`AgentRow.usage`, the room's `mine[].usage`) shows only on your own agents; the pace is
  the web's planPace (`plan_pace`, `usage_meters`). No "Fazendo agora": working is the amber dot and "trabalhando".
- `src/actions.rs`: every write the web makes from a room, as the person, with the web's UI: the hover toolbar (quick
  reactions, emoji picker, reply, edit, forward, thread on yours and on what your agent wrote, reply, forward, copy on
  anyone else's, the rest in ⋯: `places`; only while the message's top is inside the list's view,
  never over the top bar: `toolbar_place`, Rafael, Dec 2026), reaction chips, reply bar over the composer, edit in
  place, delete confirm, answers to choices / card buttons / permission asks, polls, task toggle/add/rename/owner and
  thread status. Live: `Cmd::RoomCmd` → `Live::send` (`room.command`); else `room.command` on its own (`person::with`), or
  the old /mcp tool (`Cmd::Write`) for the task writes that have one.
  An edit and a delete wait for the room's own answer (`WAITED`, by the message's id, the same `Out::Epic` route as
  thread_actions.rs; `Acts::answered`): the box and the dialog stay, with what was typed, and say why it failed.
  The keyboard: one stop after each message (`toolbar_entry`, nothing drawn) brings its bar up with the focus on the first
  button (the last one with Shift+Tab); the bar stays while the focus is in it, and ⋯ and 🙂 give it back when they close.
  `src/reaction_chips.rs` draws the chips under a message, in the order the reactions were given (the keys' order in the
  room's JSON: serde_json's `preserve_order`), with the web's motion and the 🙂 that shows on hover; `src/poll_card.rs`
  the poll: options that fill the card, the voters' faces and names, the trophy of a closed one. Prints: screenshots.sh
  `actions-*` (session-mock.py `acoes`).
- Your Claude's questions and permission asks (web ComposerAsk, PermissionAsk, AskLine; chat#718, #1130, #1293):
  `src/asks.rs` is the rules with no drawing (which messages are an ask of YOUR agents that still waits: choices, member,
  not answered, not `closed`, younger than 15 min; what it says before you approve: `view`, `parts`, a command as code or
  an object's fields; the rule "Aprovar sempre" proposes; `reply_text`), `src/askbar.rs` the state, drawing and sending.
  The ask takes the composer's place in its thread (`ask_bar`, called by `composer()`; the draft stays) and its message
  leaves the thread until it is answered; then it is a compact line ("Aprovado · Bash", a run of approvals "Aprovado 5").
  One click (or 1–9, Enter) ANSWERS, with no dialog: this approves a command on someone's computer, so a request that
  just appeared takes no click for 400 ms and no key until the keyboard rested 400 ms (`GUARD`), and a held key or a
  shortcut answers nothing. x / Esc is `ask.dismiss` (closed, not denied). Several: tabs, answers kept, Revisar,
  "Enviar tudo". "Outra coisa…" gives the composer back (`ask_pill` over it); what is typed to a permission goes as
  "Negar: …", because the server reads a reply starting with "ok" or "sim" as a yes. "Aprovar sempre para <host>" is
  `approveRule.add` and only then the Aprovar (`Plan::Always`: no rule, no approval); your rules are in Equipe's
  "Seus agents" (a click on your row; `approve_rules`, `approveRule.del`). A plan is one job (`Job::Ask(scope)`), a retry repeats its client_id. The foot's
  "2 precisam de você · Abrir Inbox" counts `a` waits in every room and answers nothing. `bench/asks.sh` runs the app
  against the mock (`session-mock.py asks`) and compares every command it sends; never try this on a real account.
- `src/doc_edit.rs`: the doc pane's bar as the web's (title, "Ao vivo ⌄" / "v3 ⌄" versions, whose menu says each one whole, ✎ edit (⤢ is the side panel column header's), ⋯ room/thread
  doc and Decisões). Editing is plain Markdown text; it saves as the person by `room.command` (`doc {text, epic}` 400 ms after the
  last key, then `doc.get`), the web's plain-text path. A change from elsewhere over unsent edits is a conflict banner
  (Usar o atual / Manter o meu). A click on the preview's text opens the editor with the caret on the clicked
  character, its line kept under the pointer (the web's; Pamela's mock "doc-copiar", Dec 2026): md.rs records the
  preview's labels while the pane draws (`record_doc`), doc_edit.rs `click_offset` maps the label's character back to
  the Markdown line (`shown_chars`, `source_at`, `line_in`; unit-tested). Links, tasks, cards, apps and the Inbox's
  "Hoje" keep their own click; no edit for a non-member, an old version or Decisões (`doc_editable`). The hover shows
  a text cursor and a light outline. ⌘A in the editor is egui's TextEdit select all (the doc only). The bar's copy
  button (left of ✎, shown while the pointer is over the pane; hit `doc_copy`) copies the whole doc as Markdown, ✓
  "Copiado" for 1.5 s; not in ⋯. The desktop has no "agent is writing the doc" state, so that guard is the web's only. Versions: `doc.versions` / `doc.version`; an old one opens read-only with Ver na conversa
  (its moment in the doc's own conversation: `version_message`), Restaurar (after a confirm) and Voltar ao atual.
  `src/doc_text.rs`: the editor's Markdown as the web's CodeMirror draws it (marks dimmed, headings bold and
  underlined, links…), laid out from `md::field_marks` line by line; CommitMono has no bold, so bold is drawn twice.
  Mermaid blocks are their source under a "Diagrama" label.
- `src/board.rs`: Decisões (the room's decision log; × → `decision.del`) and the right pane's Lembretes (on/off →
  `reminder.enable`, `reminder.delete`; Novo lembrete / Editar upload `reminders/<name>.md`). A write waits for the
  room's own list (`Writes`: "Aguardando confirmação…", 10 s, then "Ainda não recebi a confirmação…"); the form closes
  only when the upload's answer says the schedule was read (`Board::uploaded`). `src/pane.rs`: what the panes' lists
  share, the count's pill and the empty tab with "Peça pro seu Claude". Lembretes opens from the top
  bar; Decisões from the doc bar's ⋯ (in the room's main thread too), drawn inside the Doc pane in place of the doc
  (`DocEdit::decisions`, kept across the room's threads), the bar showing ← and the doc's name to go back (hits
  `doc_more`, `doc_decisions`, `decisions_back`; `DECO_SIDE=decisions` opens it for screenshots). Divergence: the web keeps a Decisões pane in its top bar; Gui (Dec 2026) wants it with the doc.
  The web has no separate board: a thread's tasks and status are it.
  A task in doing (not done; Pamela, thread 99c40a62, web tasks/doing.ts) shows the agent's mark turning in place of
  its box (`live_ui::spin_mark`, still under reduced motion; a click marks it done), a 10 % wash of the agent's colour,
  and "claude de Ana fazendo agora · há N min" in place of the owner (from the task's optional `doing {at, by, name,
  kind}`, decocms/chat feat/task-doing-now; without it, "Fazendo agora" and no time). The chat's working block then
  says "está fazendo: <task> · k de n" (`live_ui::doing_task`; main reads state `roomTasks`). Prints: screenshots.sh
  `task-doing` (session-mock.py `threads-doing`).
- Arquivos (`src/files_pane.rs`, web features/files): the room's own file index, not the files under the messages loaded:
  the state's newest 12 and `filesN`, then `files.get` (asked on opening the pane or a file, once per room state; 10 s
  without it = "Ainda não recebi a confirmação…" and "Tentar novamente"), `fileAdd` and `filesPatch` (live.rs). That is
  where a reminder's `reminders/<name>.md` is: no message carries it. Kinds as pills, folders from the names' slashes
  (inside one, a name shows once, with "{n} versões"), tiles with the picture whole, who sent it and when, the pin
  (`pin.add`/`pin.del`, a spinner until `pins` has it). A click opens the large viewer, whose bar has the versions of the
  name. "Enviar" (macOS and Windows) gives the picked files to the open thread's composer (`Composer::add_path`: its
  limits, progress and errors); the tile comes with the room's `fileAdd`. Pictures are read for the tiles on screen only
  (`thumb/<id>`, 480 px). `src/pane.rs`: the count pill and the empty tab. `DECO_SIDE=files` opens it, `DECO_PICK=<path>`
  is what a scripted run picks; screenshots `files*` (session-mock.py `files`).
- Apps (panels.rs `apps_pane`, web apps/AppsPanel): the top bar's Apps button (after Arquivos). "Esta sala": the room's
  `apps/<name>.html` files (`apps::room_apps`, the web's roomApps: `text/html` only, each name once, newest first), from
  the whole file list (`files.get` on the room socket each time the pane opens; the state has only the newest 12);
  without live, the files of read_room's messages. Then each connection (`GET /api/books/<id>/connections` as the
  person) with its apps (screens when it has any). Rows: tile, name, author · when (a connection app: its description).
  A click opens the app in the pane as a pin does (`open_app_in`). "Copiar link do app" (`links::app_link`, the web's
  `/b/<room>#app:<connection>/<tool>`): the open app's header, a right click on a row here or on an app's pin. Empty: "Nenhum app ainda". `DECO_SIDE=apps` opens it;
  `DECO_PROBE=apps_panel` (bench check) opens bridge-test from it.
- The first run is a chat (Rafael, Dec 2026; the web's welcome, decocms/chat#1312): `src/welcome.rs`. After a login the
  window shows only the conversation; @chat (its face and name) says line by line who it is, asks "Qual IA você usa?"
  (decocms/chat#1541: Claude, "Claude Code ou app do Claude", or ChatGPT, "Codex ou app do ChatGPT"; "Nenhuma / pular
  por agora"; "Copiar prompt" copies the web's per-AI prompt, `src/welcome_prompt.rs`, a word-for-word port of
  web/features/welcome/prompt.ts: keep them in step), then a waiting card moves on its own ("Esperando…" → "Conectando…" → "Online ✓":
  the app adds this computer's agent itself, onboarding.rs `agent_tick`; not installed / not logged in / not connected
  are said in the card; "Não apareceu?" after 60 s), your rooms and the company's (only when there are some), "Como
  funciona", then the web's last step (decocms/chat 68ec3c2): make a room, or open one of yours ("Abrir"). @chat says
  "Pronto. Te levo pra sala." and the welcome turns into that room (`welcome_land`): with your agent online it gets a
  seat there that is on (yours, or added on this computer) and your request, posted as you (the web's kickoffMade /
  kickoffPicked). Without a room, "Ver o deco.chat todo" widens and settles the column and the conversation becomes your
  DM with @chat (`welcome::DM_ID`, kept per account, never sent to the server) in the regular timeline and composer;
  what you write there goes to your Inbox. Either way the conversation is kept as that DM.
  Who sees it is the web's rule (`onboardingEligible`/`welcomeEligible`): signed in, no room yet (the Inbox and the
  official chat channel don't count; DMs and groups do), and its first run not ended here (`onboarding::eligible`,
  read once the live rooms list and the DMs came). "Rever onboarding" in the rail's 📖 menu, `--onboarding` or
  `DECO_ONBOARDING=1` run it from the start for anyone (the web's `?onboarding=1`), keeping nothing it ends with.
  What this computer is missing comes from `deco-chat doctor --json` (decocms/chat#1420; `src/doctor.rs`), read through
  the bundled CLI when it has `doctor` (`help doctor` names it: feature-detected once, then every 30 s or on "Verificar
  de novo"), else from the app's own file checks: Claude Code not installed → "Instalar o Claude Code" runs `doctor
  --fix` (no sudo: Anthropic's installer, the plugin, Node.js) and the card says "Instalando…", then checks again;
  installed but not logged in → "Entre no Claude Code" with the doctor's `claude auth login` (no stuck terminal);
  "Não apareceu?" adds what `--fix` can still do ("Consertar") and the web's "Copiar prompt". Codex has no fixer (npm,
  brew or its installer): "Como instalar". The rail comes in with the rooms, the header with "Como funciona", the
  sidebar at the end. No dialogs, no step counter; the tour no longer runs after it (the rail's 📖 still has it).
  `src/local_agents.rs` checks this computer itself (installed on PATH or the CLI's agentDirs; logged in by Claude
  Code's / Codex's own files, the Keychain item's name on macOS in a normal launch only): "Entre no Claude Code" instead
  of "Abrindo…" for good, and "Verificar de novo" starts the core again when the CLI's hour-long list missed a new
  install. A computer whose CLI never had a session (no `session.json`) says "Conecte seus agents a este computador",
  never "desconectados… expirou"; the CLI's login follows the window's at once. A core that ends within 20 s of its start
  keeps the window with why and "Tentar de novo" (tray.rs `core_end`); later it still quits the app, as before.
- `src/agents.rs`: the sidebar foot's agent picker, as the web's AgentFoot/AgentPersonas: ⌃⌄ on "Seu agent" opens a
  popover above the row (288 wide, rounded 16, shadow). "Seus agents nesta sala": each agent (persona) and hand-opened
  session with its logo + status dot, @name, one status line under it (below), and a switch → `POST /api/books/<id>/delivery
  {on, persona|agent|machine}` as the person (optimistic, then `/agents` read again). "Adicionar agent" (and "Adicionar
  outro", the foot's "Conectar" with no agent and no computer, and Equipe's "+ Adicionar agent") opens its dialog
  as an egui Modal (`add_wizard`, drawn from `overlays` so it opens with the sidebar closed too, probe
  `team_connect_sidebar_closed`; 464 wide, ×; 1B, Pamela, deco.chat thread 0d4fa0f9). One box: this computer
  (`local_agents::machine_name`) when it can open an agent, else the first computer that can (`cards`, the web's
  wizardCards: no sandboxes, usable first), its agent's logo, the next free @name, "Claude Code · neste computador ·
  online" and Trazer → `POST /api/books/<id>/room-agents {machine, kind, name}` as the person, at once (no name step:
  the pencil renames it). Trazendo while it is in flight; a refusal turns the button into "Tentar de novo" with the
  web's words under the box; success → "@nome está chegando" (the card, "Ver onde ele roda" folded, Fechar reopens the
  popover). Under the box, "Usar o Codex" (the computer's other agent) and "Outro computador" (‹; the computers that
  are on, each with Trazer or "sem agent"; the off ones folded under "N desligados"). With no computer that can: Falta
  a IA (Verificar de novo), the app closed on it (waits), or Conecte este computador (the CLI's login). "Outras
  formas": "Em outro computador" (‹; the onboarding's prompt with Copiar prompt, three steps, the wait, "Windows:
  baixar .msi") and "Na nuvem" (‹; the cost, then Configurar a nuvem: `/settings?room=<id>#cloud` in the browser).
  `DECO_ADD_AGENT=1|list|off|sheet|cloud|bringing|failed|arrived|edit` holds it open at that state. The popover has no "Outras formas de conectar" and no tiles: the dialog
  is the one way in. Computers are never listed in the
  popover (AgentFoot since chat #587; they are the wizard's step 1 cards): only your agents and the room's sandboxes, with
  their switches; no agent and no sandbox = the foot's "Conectar", which opens the wizard. The foot's line is AgentFoot's (ouvindo · N%, trabalhando only while one of your messages is `doing`,
  Abrindo o {client}… (Abrindo seu agent… when the kinds are mixed or unknown, web `openingClient`), computador offline, desligado nesta sala)
  read through AgentFoot's `rowSub` (decocms/chat#1616): one agent says its own status line, more their counts with
  what needs you first ("1 precisa de você · 1 ouvindo · 1 reconectando", `status_summary`; "desligados nesta sala"
  only when you turned them all off); one that needs you makes the dot red and the line strong (foreground, medium).
  The status line (Pamela, deco.chat thread 7320b629; `agent_stage` / `agent_status` / `status_text`, ported from
  decocms/chat shared/agentStage.ts, agentStatus.ts, agentStageText.ts; tests in agents.rs from scripts/agent-status.test.ts):
  the switch is only the person's intent (a drop never turns it off), the line says ouvindo / trabalhando (then
  "· Claude Code", "· sessão" when opened by hand), abrindo o {agent}… and reconectando sozinho… (amber, a spinner),
  esperando a sessão do {agent}…, computador dormindo · volta sozinho (grey), and, red with a strong line and at most one
  outline xs button under it: não conseguiu reconectar (`retries` > RELAUNCH_MAX 8: "Tentar de novo" = off then on, one
  write), deco.chat desatualizado ("Atualizar" copies `npm i -g @decocms/chat@latest`), {agent} não instalado
  (`fail_reason` missing with `retries`: "Instalar" copies the installer for `fail_detail`'s platform; the tooltip
  "Copia o comando: …"), sessão fechada · reabra no terminal (no switch, its pencil and trash stay). `retries`,
  `fail_reason`, `fail_detail` are optional (`mine` rows of a runner's agent that is on and failed; older servers send
  none). The computer is named only when your agents here are on more than one (`names_machines`). No help block under
  a row, no "desligou", no `deco-chat watch` text. Mock: `session-mock.py status`, print `agents-status`.
  `DECO_AGENTS_OPEN=1` holds it open.
- `src/convos.rs`: the rooms you starred, pinned on the rail (Gui, 2026-12-15, in place of "Conversas ativas", its 3
  recent rooms). A star right under the home cube (Gui, 2026-12-16) opens and closes their folder; it stays as you
  left it (eframe storage `pins_closed`, open when never set, `DECO_PINS=closed|open` for a run; opening it reads the
  threads ahead with `via=folder`). Open: the star and the tiles in one rounded block (an open folder's look: 48 wide,
  rounded 17, sidebar-accent, tiles 6 apart); closed: only the star (the selected bar on it when the room on screen is starred). One
  tile per starred room, as many as you star (tiles past the window's height are not drawn; the
  room stays in its rail place), in the order of the stars (/api/me `favorite_at`; a star clicked and not confirmed yet,
  `room_menu.stars`, wins). The star: the room's name (`toggle_favorite`) or the room's menu. Never a DM. Each tile
  carries its room's marks as the room's rail tile (`live_ui::rail_badges`). The tiles are extra: their rooms stay in
  their rail places. The pointer on a tile opens a panel on that frame (no delay, no fade; it closes 150 ms after the
  pointer leaves the block, the panel and the gap between them; another tile shows its own room): ⌘K's surface
  (`palette::frame`, the dialog's shadow plus shadow-lg) over the sidebar, its left edge 10 into the rail (`OVERLAP`),
  level with the tile, as tall as its rows, at most down to as far from the window's foot as its top is from the
  window's top. Its rows: your open threads of that room only (newest first), each with the room's icon, who opened it
  at the icon's bottom right, the ✻ on a busy room's `doing` thread, the title, the time, "who: line". A click opens
  the thread; "Abrir sala" at the foot opens the room. Loading, failed ("Tentar de novo" on the line) and "Nenhuma
  thread sua nesta sala." are three lines. Data: `GET /api/inbox/threads?via=pins` (the whole list; one D1 read on the
  server, no room wakes up; `via` counts its use), shared by every tile, at most once per 30 s, failed reads included
  (the web's `PinnedRooms.svelte` is the same). The web has the same block (decocms/chat `PinnedRooms`).
- The sidebar foot's own row ends with the app's version, small and muted (`tray::shown_version`: the bundle's
  CFBundleShortVersionString, else the build's), the name truncated before it; the home's foot too.
- `src/switcher.rs`: Ctrl+Tab, the macOS ⌘Tab for rooms: hold Ctrl, Tab / Shift+Tab / arrows move, releasing Ctrl opens
  (a tap jumps back to the previous room), Esc cancels, click opens. Rooms by recency of use in this app (eframe storage
  `switcher_mru`), then by last activity. Its keys leave the raw input in `raw_input_hook`, before any widget sees them;
  Ctrl's release is egui-winit's `ModifiersChanged`. `src/blur.rs`: the panel's glass, a glow paint callback that copies
  the framebuffer behind it, dual-Kawase blurs it (1/2 → 1/8 → 1/2) and draws it in the rounded rect with a shadow
  (~1.2 ms GPU per frame at 1360×860, `DECO_BLUR_TIME=1` prints it; only while the panel is open).
- `src/rooms.rs`: offline-first rooms. Every visited room stays in memory (LRU of 30, with its live extras) and a switch
  draws it on the click's frame (a cached room is marked not `connected` until the server's state is read, so nothing is
  sent on a snapshot); that state (`room.get`) replaces it. A room read again with its copy in live.rs (a reconnect, a
  resync, a warm room reopened) resumes (`resume: {since, at, eh, rev}`, only what changed, merged as the web's
  shared/replica/reduce.ts: live.rs `Wire::resumed`); so does one opened from disk (its file keeps the server's state
  with at/eh/rev, `Room::state` = live.rs `Wire::saved`, as shared/replica/storage.ts savedRoom; main.rs sends it as
  `Cmd::Saved` before the room's `Cmd::Room`, and the launch's warm rooms' after their `Cmd::Warm`, `Rooms::state`; a file from before reads whole). On disk: `~/Library/Caches/deco-chat-desktop/rooms/<email>/<room>.json`
  (messages, threads, docs; newest 400 messages; newest 30 files per account, older ones deleted), written on eframe's
  save (every 30 s, quit). The rail and which room was open stay in eframe storage (`cache`, with your full name).
  Another account's email = another directory; scripted runs (`cache_on()` false) never read or write it unless
  `DECO_CACHE_DIR=<dir>` (the offline test). `live.rs` keeps the rooms you left (and at launch the switcher's most
  recent) warm, 3 at most: read with `room.get`, kept current by their `room` notices and `room.here {peek: true}` (the
  web Home Inbox's look: live events, not reading, not online); a room you leave keeps its state as a warm room, and
  opening a warm room draws it at once (and reads it again). Without network `/realtime` failing makes the foot say "Offline" (no error
  banner, no /api/me polling) and the app runs on the cache; the socket and the reads keep their capped backoff. Click
  to messages drawn (release, local reference, measured on the old room sockets): visited room 3–19 ms (one frame),
  first visit ~105–125 ms, was 64–115 ms for both.
- `src/rail.rs` + `src/folders.rs`: the rail's folders, as the web's (app-navigation/railFolders.ts, RailFolder, FolderMenu,
  RoomMenu's "Mover para pasta"; Pamela's mocks "pastas" and "pastas-descoberta", Dec 2026). rail.rs is the web's model ported line by line (pure, unit-tested): /api/me
  `folders` + each book's `position`/`rail_folder` → a shape (rooms and folders by position; a room whose folder is gone
  stands alone, an empty folder is not drawn), the moves (combine, place, take out, new folder, step), `drop_intent`
  (a tile's middle half = together, its quarters = before/after; inside an open folder's box = among its rooms) and the
  `POST /api/rail` body (the whole rail), `drop_folder` (Excluir: its rooms in its place and order), `next_tint`, `label`
  (a folder's one name: its own, else its first room's). folders.rs draws it: closed, a 36 pt tile (radius 11, as a room's) in sidebar-accent with the first four
  rooms 2×2 (13 pt marks, radius 4, padding 4, gap 2) and their signals summed (news pill, red number, call); open, a 48 pt block (rounded 17 = 11 + its 6 of padding,
  sidebar-accent, rooms 6 apart) with the folder icon in its tint over its rooms, 200 ms open/close; open, the head shows no signals and
  each room its own, as a loose room's (its pill on the rail's edge, outside the block: the block clips only above and
  below, `folder_clip`, as the web's list is `overflow-visible`). Click toggles (open ids per device:
  eframe storage `rail_open`, the web's localStorage); double click or F2 over it: its name field beside it
  (an egui Area, the name selected, Enter or a click outside saves, Esc cancels, 40 characters); right click (each item with its icon): Renomear
  pasta (F2), Cor da pasta ▸ (no colour + 6, a click saves: `POST /api/rail/folders/<id>`), Marcar pasta como lida
  (`POST /api/books/<id>/read` each), Notificações ▸, Reordenar ▸ up/down, Fechar todas as pastas, Excluir pasta (red, no
  confirm: the rooms back in its place, the window's notice "<Nome> excluída · N salas voltaram pro rail · Desfazer" for
  5 s; Desfazer = the old rail, then the folder's name and colour, in one write: no delete route). A room's right click
  (room_menu.rs) has Mover para pasta ▸ (always: "Pastas" or "Você ainda não tem pastas", each folder with its colour and
  rooms, the current one checked; Nova pasta…; in a folder Remover da pasta) and Reordenar ▸ up/down. A folder made by a
  drop or Nova pasta… gets its first room's name and the first free colour in the same write as the rail
  (`change_rail`), opens, and its name field opens empty: Enter keeps the room's name, Esc puts the rail back. Drag any
  tile: it follows the pointer, its list previews the place, a folder or room it would go into gets the 2 pt outline,
  and a dark label beside the pointer says what a drop does ("Solte para criar uma pasta", "Solte para mover para
  <Nome>", "Solte para tirar de <Nome>"); Esc cancels. Writes as the person (`person_write`), drawn at once (`RailUi::local`, cleared when /api/me agrees or after
  10 s), a failure rolls back with the error. Sync: every non-GET `/api/*` of the server pokes your `/realtime`
  (src/index.ts), so a change on the web or another device re-reads /api/me here, and vice versa. `App::rooms` is kept
  in the rail's flat order (folder rooms included: the switcher, the menu bar panel), the folders go in the `cache`
  (`folders`, serde default: an older cache or server without folders = the rail as before). `DECO_RAIL_OPEN=all` opens
  every folder (screenshots); `bun bench/folders.ts` seeds a folder on the reference (a person's line in its second room: news,
  the pill on the closed folder and on that room when open), captures web | desktop and runs
  `DECO_PROBE=write_rail_folder` (drag the first lone room onto the first folder, checked on the server's /api/me).
  A room with a colour (`tint`) sits on a block of it (22 %, 6 pt around the tile, rounded 18); neighbours of one colour
  share one block (`rail::runs`).
- The rail's active rooms (decocms/chat#1592, Gui: the rail is the rooms where your agent is on; on Pamela's "+N" of
  Dec 2026): the rail shows the rooms with something going on for you and folds the rest. Active (rail.rs
  `is_active_room`, web railActivity.ts `isActiveRoom`, unit-tested): your agent is on there (/api/me `agent_on`, 1 = one
  of your agents has a live seat switched on, decocms/chat room_agents.on_), starred (a click not confirmed yet wins),
  news or a red number (also in a muted room: its level stops the alerts, not the news, Pamela Dec 2026 as the web; the
  tile then shows the edge pill and the bold name, its red number stays hidden; mute.rs `Hidden::news`), or the room
  open, or you opened it in the last 24 h (/api/me `opened_at` newer than `now - rail::RECENT_OPEN_MS`; the server writes
  it on each open of the room on any of your devices, and writing there opens it first: Pamela, deco.chat m7666, thread
  ee29f46e, a room you came to by a link and left stays; folders.rs reads the clock each frame). No separate "you wrote
  here" (`posted_at` is gone). A server without `agent_on`: it reads as no. Inside an open
  folder its active rooms keep their order and a chip "+N" (36 × 28, dashed, the count; tooltip "N salas sem
  atividade") ends it; a click shows every room in its place and the chip becomes a muted chevron-up ("Recolher salas
  sem atividade") that folds them again (`rail::split_quiet`, per run, in memory: `RailUi::more`). The quiet loose rooms
  are one "Outras salas (N)" chip at the end of the rail (`rail::visible_roots`): it opens ⌘K with only them
  (palette.rs `Search::open_only`, web search.ts `only`: no recents or server search, one group "Outras salas (N)"),
  each row with "Ligar agent" (`POST /api/books/<id>/claude {on: true}`, room_menu.rs `agent_on`) or "✓ Ligado"; once
  on, the room joins the rail. A closed folder's tile still draws its first four rooms and sums the signals of all of
  them. Only the drawing hides: the shape (drags, Reordenar, `POST /api/rail`) keeps every room. Hits `rail_more`,
  `rail_more_<folder>`, `palette_agent_switch_<i>`; prints: screenshots.sh `rail-more`, `rail-more-open`, `rail-others`
  (session-mock.py `rail`: Lab and Eventos loose, Eventos opened 2 h ago and Lab 3 days ago, Globex in Clientes).
- The rail with names (Slack's sidebar, Hugo Dec 2026; the web has it too): the rail's foot button (align-left, not the sidebar's layout-left; under +,
  hit `rail_names`) or ⌘⇧D / Ctrl+Shift+D widens it to 232 pt (`folders::WIDE_W`) with each room's, folder's and new
  DM's name beside its tile (`live_ui::rail_name`: news from people semibold, the open one on the inbox rows' highlight,
  the rest muted; a tooltip only when it says more than the name). The tiles stay in the 68/72 icon column
  (`folders::column`), so the badges, the edge marks, drag and drop and the pinned rooms' block don't move. Per
  device (eframe storage `rail_wide`, kept across sign-outs, as the theme). The sidebar never closes for it: under
  `WIDE_MIN_WINDOW` (rail + the box's column 288 + chat 320 + doc 260) the rail draws its icons and the choice waits for a wider
  window; turning names on in such a window asks it to grow to that width. `DECO_PROBE=rail_names` clicks the button
  (+ DECO_SCREENSHOT for the picture). Without names: the cube, the pinned rooms' tiles and the foot buttons.
- `src/snackbar.rs`: the warnings standard (chat-ux `guia-texto-de-erro.md`, web = desktop): connection and background
  errors in the catalogue's words, one at a time, over the composer (16 above it, centred; the window's foot without one),
  the web's call toast to the pixel (CallStage.svelte `data-call-toast`: 40 high, ≤ 420, rounded-xl, bg foreground, 16 px
  wifi-off / info-circle, 14/500, "Tentar de novo" rounded-full bg muted, ✕ 28). The socket down or /api/me failing
  (`offline || unreachable`) for 2 s: "Sem conexão. Reconectando…" until back (its "Tentar de novo" = `Cmd::Reconnect`, the
  socket without its backoff), then "Conectado." 2 s; a card's or a permission's answer that failed: "Resposta não
  enviada." 8 s, "Tentar de novo" sends that answer again (same client_id, `App::answers`); a 429 (`person::RATE_LIMITED`):
  "Muitas tentativas. Aguarde um pouco." 4 s, no button; a refusal the room gives for a known reason (`REFUSALS`, the
  web's `features/snackbar/refusals.ts`, chat-ux guide §6: "Você só pode apagar…"): its own sentence 8 s, no button, and
  the same sentence in the delete dialog, the edit box and the sidebar's line (`failure_text`); anything else
  (`App::warn(action, raw)`): the action that failed, "Não deu para <ação>." 8 s (`action_of` by a room command's
  method, `write_action` by a person write's kind, `Cmd::action`; "Não deu certo." is gone, chat-ux warnings pass 2).
  `failure_text` is the app's one error translator: every place that shows a failure (dialogs, the login, the
  sidebar, Apps, Lembretes, the composer) goes through it, never the raw text. The raw error
  (`sala: …`, reqwest's words) goes to the log (`warn: …`) and `App::error` (the bench's checks), never on screen; nothing
  red under the composer but the composer's own line (`comp.error`). Not the room menu's pill. `DECO_SNACK_DEMO=conn|back|
  answer|rate|generic` draws one (screenshots). Tests: the reason → copy mapping and the timing.
- `src/room_menu.rs`: a room's menu and dialogs as the web's (RoomMenu.svelte, AppNavigationDialogs.svelte,
  TintPicker): right click on a rail room → Marcar como lida (with news or a wait; `POST /api/books/<id>/read`, the
  dot goes at once), else Marcar como não lida (never a disabled item: the room's main unread for you, `POST
  /api/books/<id>/threads/main/read {read:false}`, its red 1 at once), Editar sala…, Mover para pasta ▸ and Reordenar ▸ (folders.rs), Favoritar sala / Tirar dos favoritos (`POST /favorite`, not a DM), Copiar link da sala (`<origin>/b/<id>`, then the web's
  "Copiado" pill at the window's foot, 2.5 s), Webhooks (the room's, as its header's button; not a DM), the desktop's Notificações ▸ Tudo / Só @menções / Nada (src/mute.rs, Discord's levels: per room and per rail folder, kept on this device since the server has no mute; also in a folder's menu; `DECO_MUTE=<room>=mentions,folder:<id>=nothing,all=on` and `DECO_NAV=menu-notify:<room>` for screenshots), Arquivar and, when someone else
  made the room (/api/me `owner`), Sair da sala, and when you made it (not a DM or a group), Apagar sala (all red, solid
  on hover, each behind the web's confirm: `POST /archive {archived:true}`, `POST /leave`, `DELETE /api/books/<id>`
  (decocms/chat#1147: 400 a DM/group, 403 not the owner, 404 gone; a server without the route, 404/405, says "Este
  servidor ainda não apaga salas." in the confirm and nothing changes); leaving or deleting the open room goes home, a
  deleted room also leaves the room cache on disk and the switcher). A DM row: Marcar como lida, Copiar
  link da conversa, Arquivar conversa (not "Você"). Editar sala (on another room it opens that room first, as the
  web): the icon's row (the icon, "Ícone" and a line, then "Trocar ícone" / "Escolher ícone", which opens "Ícone da sala",
  room_icon.rs, in the edit dialog's place until it closes), Cor (Sem cor + six, applied on click: `POST /tint`), Nome da sala (≤ 120) and Salvar over the
  room socket (`title`). Right after the room's name in the sidebar, the web's RoomActions (room-sidebar/RoomActions):
  the star (web app-navigation/FavoriteStar, untitled-ui star-01, `warning` and filled when on;
  "Favoritar sala" / "Tirar dos favoritos"; probe hit `room_favorite`): `POST /api/books/<id>/favorite {favorite}`,
  the same Favoritos as the web's (/api/me `favorite_at`, per person), then 🔗 "Copiar link da sala" (copies
  `<origin>/b/<room>`, "Copiado" pill; hit `room_share`; in a thread it is "Copiar link da thread" and copies
  `thread_link`, `<origin>/b/<room>?t=<thread>`, web #1464, Gimenes msg 3140; screenshots `thread-link`, `room-link`; no ☆ on a thread the Inbox opened beside its list, `smart.beside`, Gimenes msg 3167) and ⚡ "Webhooks" (the room in the browser, whose ⚡ opens the
  web's HooksDialog: no dialog here; hit `room_hooks`). The desktop has no Favoritos list of its own
  yet: the star is the only place it shows. A click shows at once (`RoomMenuUi::stars`, until /api/me agrees; a
  refusal puts it back).
  `DECO_NAV=menu|edit|icon|archive|leave|delete|copied:<room>` holds a state for screenshots;
  `bun bench/nav.ts [--only …] [--theme light,dark]` captures web | desktop pairs into `shots/` (`DECO_BIN`: a copy of
  this branch's binary, since a shared CARGO_TARGET_DIR's may be another branch's).
- `src/room_icon.rs`: "Ícone da sala" as the web's (decocms/chat#1759: rooms/RoomIconDialog.svelte, RoomIconHint.svelte,
  iconIdeas.ts, images.ts; Pamela's mock 4, thread 13af137f; chat-ux navigation.room-icon-picker, room-shell.icon-hint,
  home.new-room-icon, room-shell.title-menu). The dialog (448 wide): the icon now or the one picked (64, a click picks a
  file) with the room's name and "Prévia · salve para usar" / "Todos da sala veem este ícone" / "Sem ícone por enquanto";
  "Criar com o seu agent" (a row like AppOffer: stars-01, one line, "Pedir opções", or "Ligar agent" outline when
  /api/me `agent_on` is off; `GET /api/books/<id>/agents`, then a message of yours in the main thread that @mentions
  your agent that is on, a listening one first, by the roster's `handle` (`request_agent_tag`, `request_text`: 3 square
  256 px options drawn on your machine, then `set_room_icon` with `file_id`); sent: "Pedido enviado ao seu agent" and it
  closes); "Ideias pra esta sala": three ideas (emoji, initials, emoji on the room colours, `icon_ideas`, word for word
  the web's: `src/fixtures/room_icon_ideas.json` is what the web's function answered) and "Gerar outras"; "Enviar
  imagem" (fitted as roomIconPng, room_menu.rs `icon_png`) and "Tirar ícone" (`{}`, at once); Cancelar / Salvar. A pick
  is a preview until Salvar, which uploads it (`POST /api/books/<id>/icon`, an idea as its 256 px PNG: `idea_png`,
  Inter 600 through resvg, the emoji Apple's or Twemoji's) and closes once saved. Text on a room colour is dark but on
  purple (`tint_ink`, the web's `tintInk`, decocms/chat#1769; its two colours are constants there until tokens.rs has
  them). "Nova sala" has "Escolher ícone · opcional" (panels.rs, a 40 pt row: a dashed tile or the picked image), which
  opens the dialog with no room (no agent row, no "Tirar ícone", "Usar este ícone"); the image uploads right after
  `/api/books/start` answers (`room_made_icon`; a failure says "A sala foi criada sem ícone. Escolha um em Editar
  sala."). "Dê uma cara pra esta sala" (`room_icon_hint`, `shows_hint`): over the main conversation of a rail room you
  made (/api/me `owner`, `created_at`) less than 7 days ago with no icon, not archived, not beside the Inbox's list;
  three tiles, "Ver opções", ✕ (hidden for you in that room on this computer: eframe storage `room_icon_hint`, the newest
  200; a room made with a picked icon never shows it). The top bar's room name (main.rs `room_crumb`, the heading and a
  thread's crumb): a right click (Shift+F10 with the focus) opens the rail's room menu, not for a DM, a group or the room
  beside the Inbox's list; the sidebar's name keeps none (decocms/chat#1065). No `track()` event (the web has none).
  Screenshots: `new-room`, `new-room-icon`, `new-room-icon-picked`, `room-icon`, `room-icon-picked`, `room-icon-hint`,
  `room-icon-edit`, `room-title-menu` (session-mock modes `menus` and `menus-new`).
- `src/skeleton.rs`: a room never seen draws the web's RoomSkeleton (room-shell/RoomSkeleton.svelte) while its socket
  connects: thread rows, the room's mark and name over "Carregando…", three message rows, doc lines; bars pulse (2 s).
- The threads' box (main.rs `sidebar`, `threads_box`, `list_top_bar`; place.rs `box_rect`; web decocms/chat#1784, "sidebar-box"): a
  room's sidebar and the Inbox's are one box on the page's own fill (272 wide, 8 from the surface, the top bar and the chat,
  rounded-xl, a hairline, 8 of padding), under the top bar, which runs over it. Its first row is the search, + and ◧. ◧
  (layout-left) or ⌘\ (Ctrl+\) closes it; closed, ◧ is the top bar's first button (`sidebar_toggle`, 32 px ghost). One
  state for the rooms, the Inbox and its landing, kept in eframe storage (`sidebar_closed`, this computer's choice like
  the theme). It slides out to the left (`box_shown`, the DS float time, none with reduced motion) and the chat and doc
  take its column. A file, an app, the stage or the doc expanded hides it. `DECO_SIDEBAR=closed` starts closed
  (screenshots); probes `sidebar_shortcut`, `sidebar_toggle_button`, `shot_sidebar_tip`.
- The sidebar's peek (`src/threads_peek.rs`, main.rs `sidebar_peek`; web decocms/chat#1632 + #1645, Pamela's mock "J evoluída",
  deco.chat thread 1cc52090): closed, the pointer resting 150 ms on ◧, on the room's name in the top bar (hits
  `room_home` / `room_heading`) or on the chat's left 8 pt shows the same box (`sidebar_body`), where it is when open, over
  the chat (an `Order::Middle` area, shadow-lg; it pushes nothing; hit `sidebar_peek`). A room's only: the Inbox has none. Leaving it closes it
  after 300 ms of grace (an open popover or menu of its own keeps it); Esc or picking a thread closes it; a click on ◧ or
  ⌘\ pins the sidebar open. Nothing on ◧ says what is new while it is closed (Pamela, m6849). Prints: screenshots.sh
  `threads-closed`, `threads-peek`.
- You at the rail's foot (main.rs `rail_me`, `rail::me_rect` / `me_dot`; web AccountRow `rail`, decocms/chat#1632):
  your face under the rail's buttons, its online dot on the face's corner (`live_ui::you_online`: the open room has you
  online; grey offline or with the session expired), "Nome · Online" as its tooltip; with names (⌘⇧D) a row (face, name,
  Online, ›) right over the buttons' row, the rule over it. A click opens Configurações (its foot still shows your row
  and the app's version). The sidebar's foot no longer has you: a room's, a DM's and the Inbox's have your agent's row
  (`FOOT_AGENT_H`), the chat channel's and the home's only the update card and invites, and no card when empty
  (`panels::cards_foot`). "Seus agents nesta sala" stays its own popover over "Seu agent" (agents.rs), each status
  dot drawn from its tile's corner. Hits `rail_me`, `rail_me_dot`; print `rail-me`.
- Sidebar inbox (main.rs `sidebar`, `inbox_lines`, `inbox_row`; web room-sidebar/InboxList + InboxRow + inbox.ts): a
  bar of 30 pt chips "Pra você" / "Todas" (always the two, in this order, no count, each with its tooltip: `INBOX_CHIPS`;
  the selected one inverted; Pamela, 2026-12-16, web decocms/chat#1322; no "Done" since Gimenes, 2026-12-18, web
  decocms/chat#1402: a done thread stays in Todas, muted, and a saved `done` pick falls back to Todas). A room opens on the chip you last picked, but on
  Todas when Pra você has nothing (`inbox_landing`, `ChipLanding`): once per room, when its threads are there, so
  closing your last thread there keeps you on Pra você. Its empty state (`for_you_empty`), centred in the list: "Nada
  esperando você" (muted) and, with open threads, a pill (row accent at 70%, full on hover, focusable) with up to 3
  faces of the last people / agents / bots who wrote in them (the creator when none of a thread is loaded;
  `open_threads`) and "N threads abertas"; a click (or Enter) opens Todas. Probe hit `for_you_open_threads`; shots
  `for-you-*` (session-mock.py `foryou`). Then, always last, 🔍 ("Buscar na sala (/)"; "/" opens it too)
  that opens "Buscar threads e mensagens" over the bar (`sidebar_search_field`, shared with the Inbox's and a DM's bar:
  🔍 and only the close ×, no "Limpar busca" ×, web decocms/chat#1415; it filters the rows by title and the chat's
  messages; Esc or × closes). The room's pins are the Fixados block on top of the list, under every pill (no Fixados
  pill; Gui, deco.chat b1e9be13fb69 thread 88ee3af0, m12181: B as Pamela made it, m12117; web InboxList): a header
  "⌄ Fixados N" with + on its right, the pins, and a rule 12 px in on each side, on the list's own background. A click
  on the header closes it to "› Fixados N" and opens it again; it starts open and this device keeps the rooms where you
  closed it (eframe storage `room_pins_closed`, an account key; `DECO_ROOM_PINS=closed` closes it everywhere for a run;
  hit `pins_toggle`). The pins are not in the list's scroll: many open pins push the threads down until you close it.
  `bench/pins-top.sh [theme]` fails when the probe `pins_top` does not see the first pin over the first thread, or sees a
  Fixados pill (mock `threads` with `THREADS_PINS=1`). Fixados is all there is of pins
  (no top bar pane): + opens the "Fixar um link" dialog (link and optional name, `panels::Dialog::Pin`), a click opens
  the pin (an app or file beside the chat, a link in the browser), a right click its menu (open, Copiar link,
  Desafixar; probes `pins_panel`, `pins_unpin`).
  Rows: 66 pt, a 32 pt icon (place.rs `paint_row_icon`, here and in the Inbox: the room top left and who opened the thread
  bottom right, 21 each, the person ringed in the row's fill; an agent's thread shows its person), the title 13/500 (600 when unread) with its time, the last line ("Você:" with ✓✓, or
  "Name:"), at its end an amber dot when something waits on you, a red @ badge for an unread mention, nothing more
  when it is only unread (the bold title says it, no dot: web waits/badge.ts), ✓ when done; a 2 pt bar in the status color (full without tasks). Pra você = not done and you wrote, were
  @ed, your agent wrote, or something waits on you there; Todas = every thread, done ones too (the web's inboxView);
  Order: open threads first, then done ones, each by the latest interaction first
  (inboxOrder; Pamela, Dec 2026: no time of completion on the server, so a done thread goes by its last interaction);
  the search's hits by time alone (web threadHits); no paging, every row (the web has no
  "Ver mais"). The row's
  tooltip (its title) waits 400 ms (`Tip::delay`). Search lives only in the sidebar's top bar (web decocms/chat#1402,
  #1414, #1429): the room's here, a DM's or group's in its sidebar (below), the Inbox's in `smart_nav`; no top bar has
  a search field.
- DM sidebar (main.rs `dm_nav`, web app-navigation/DmNav; only while the server has no Inbox for you, else `smart_nav`): the
  box's first row (`list_top_bar`: search, + Nova mensagem, ◧), Caixa de entrada (selected at home, its count), "Você" (your own DM), then
  "Conversas": one InboxRow per DM you talked in, newest first (/api/me books): 32 pt face with a presence dot (brand
  online, subtle offline, from `/ws-me` `presence`), name, shortAgo time, last line ("✓✓ Você:", "<agent>:", or the
  other person's text alone), one signal (@ badge, amber dot when it waits on you, red unread count), bold with a
  signal or unread (only an agent wrote: bold, no mark). In a DM the top bar shows the person (face + name) and the pane buttons but Doc and Equipe; no Doc pane. A right click on a row is the
  room menu's DM form (room_menu.rs). Under the list "Arquivadas" with /api/me `archived_dms` (DMs and groups; a
  click opens the Archive, `src/archived.rs`).
- Group conversations (`src/groups.rs`, decocms/chat#1094, #1098, #1104): an ordinary room whose /api/me row has
  `group: 1` (its `dm` 0; `RoomRef::group`, read leniently). Never with the rooms (live.rs `rooms`, Ev::Inbox: not on
  the rail, the switcher, the home's rooms, favorites); in "Conversas" mixed with the DMs by the newest line
  (`groups::conversations`), titled with the room's title (the members' first names), the last line with its author
  ("Bia: …", "✓✓ Você: …"), the unread badge, the group face (avatar.rs `paint_group`: two of the other members on the
  diagonal of the DM face's square, the second ringed in the surface's colour). Opened, it has a DM's layout
  (`App::is_conversation`): DmNav as its sidebar with its row selected, no thread list or room bar, the bar's face and
  title (24 pt group face), Arquivos / Apps / Decisões / Lembretes, no Doc, no Equipe (the web dropped it in
  #1104), no doc column, no invite. No DM-only behaviour: no presence dot, no "Ligar para" (the call button is the
  room's "Iniciar chamada"), no ring (the server rings only DMs). Its menu is a room's without Mover. ⌘K finds it with
  the DMs. "Nova mensagem": a click or Enter on a person still opens the DM; the `+` at a row's end adds a chip (x;
  Backspace in the empty field takes the last; the picked leave the list; no request to an unknown email while
  picking; 20 at most); one chip: "Criar grupo" disabled with "Adicione mais uma pessoa para criar o grupo privado.";
  two or more: "Criar grupo com N pessoas" (or Enter in the empty field) → `POST /api/groups {emails}` as the person,
  the new group listed from its chips until /api/me has it (`made_group`) and opened. `bench/groups.sh [light|dark]`
  (session-mock.py `groups`): shots of the list, an open group, one and two chips, and a real POST checked in the log.
- Conversation search (`src/convo_search.rs`, web chat/RoomSearch + roomSearch.ts): the search is the
  field in the box's first row (`list_top_bar`, `sidebar_search_field`), "Buscar na conversa" with a DM or group open, else
  "Buscar no Inbox"; "/" focuses it, Esc or × clears it and ends the search. The person filter ("Filtrar por pessoa": the members, you first) is on the Search pane's top row (the
  person as a chip with ×; `room_person_row`), for rooms and conversations alike. No top bar has a search field
  (`convo_search_field` is no longer drawn). Two letters or a person open the
  right pane's `Side::Search` (clearing gives back the pane open before, `pane_step` = web searchPaneStep): "N
  resultados" / "N+ resultados", the loaded matches merged with `GET /api/books/<id>/search?q=&from=&before=` (as the
  person, saved session only, 300 ms after typing; `mergeHits`), words marked (brand/30), "Mostrar mais", and when
  nothing comes back "Nada encontrado para “<words>”" (the trimmed words of the search that came back, `came_back`, not
  the field's; typed text stays literal; two lines then …) or, with a person alone (no word of two letters or more,
  `words`: a person and "a b" too), "Nada encontrado nesta sala" (`empty_label`; screenshots.sh
  `search-empty*`, session-mock.py's QUIET member); a click jumps (jump.rs). The search is its conversation's:
  `swap_room` ends it and its pane.
  Not live: loaded matches only. A room's words come from its sidebar inbox's field (it still filters the threads): two
  letters open the same Search pane; closing the field ends the search and gives the pane back. Divergences: the
  person list has no search field and no faces (ds::menu rows); the web's desktop room lists the message hits inline
  under the threads, the desktop beside the chat (chat-ux room-shell.room-search). The Inbox's scope (web #1429,
  room-sidebar/InboxSearchResults; `inbox_search_results`) searches the Inbox room, even beside a thread it opened, and
  draws in the sidebar in place of the list, no Search pane: THREADS (titles, newest first), MENSAGENS in the web's
  compact row (`inbox_hit_row`: a muted tile with message-circle, "author: text" on one line with its time, "mensagem
  em <thread>"), words marked warning/20; while the first page is asked with nothing to show, three rows of the Inbox
  skeleton (`skeleton::inbox_rows`, web InboxSkeleton); a failed ask (`Search::failure`, the first page or Mostrar mais)
  shows "Não foi possível buscar no histórico." and an outline "Tentar de novo" (`Search::retry`) in place of Mostrar
  mais. Screenshot states `smart-search`, `smart-search-loading` (the mock holds q=demora) and `smart-search-error`
  (q=falhou answers 500). The Search pane has no error row yet. `bench/dm-search.sh [light|dark]`
  (session-mock.py `groups` answers the search): shots of the bar, results, Mostrar mais, the people list, a person,
  nothing found, a jump and Esc; the searches checked in the mock's log (its `wait:60` after typing can beat the 300 ms
  debounce on a fast, idle machine). `bench/room-search.sh [light|dark]`: a room's search (results, the people list, a
  person) and the access page of a room that refuses you (session-mock.py's `r-fechada`).
- Side pane memory (web room-layout restingPane / vb.docClosed / vb.docW): a new room opens on Doc or Equipe, the last
  of the two you picked in a room's bar (`resting_people`); Arquivos, Apps, Lembretes or a file stay behind
  (`resting_side`). ⌥⌘B (Ctrl+Alt+B) opens or closes the pane, from anywhere in a room. The pane's open/closed state, the
  resting pane and the dragged width (`doc_w`, once its edge was dragged) are kept in eframe storage (`doc_closed`,
  `resting_pane`, `doc_w`), so the next launch opens as you left it.
- Access page (main.rs `no_access_ui`, web RoomStatus): a room that refuses you (`room.get` -32001) shows "Você foi
  removido desta sala." when it was open here (`removed_from`), else "Sem acesso a esta sala. Peça para alguém de
  dentro te convidar." with "Verificar acesso novamente" (live.rs reads a refused room again at once on its re-open),
  plus the desktop's "Pedir acesso no navegador"; both have "suas salas" (the home).
- Top bar (main.rs `top_bar`, web RoomHeader + RoomBarTitle): it runs over the threads' box; ◧ while the box is closed, ← →, then the place's pill (place.rs), alone in the room's main thread; a thread
  then has › and its title, with no face (the pill goes to the room's main chat, a step ⌘[ can undo; beside the Inbox's list the pill is the Inbox's and the room is its icon and muted name): the title 14/500 (the status pill is the left-most of the bar's buttons on the right, web #1459, Gimenes msg 3102; a box of its own width, `status_pill_w`), 🔗 "Copiar link da thread" (the desktop's own: the web has it only in the thread menu; `<origin>/b/<room>?t=<thread>`, "Link copiado"; hit `thread_link`) and "Marcar feito". At the end
  (no search field: search lives in the sidebar's top bar, web decocms/chat#1414) the browser tab (while the agent browser is open), the call and a file's chip. A short bar (the side panel open, a long room name; Pamela, deco.chat 56a6e498): the room's name
  takes at most 35 % of the bar (`CRUMB_SHARE`, and the web's 224 px) and truncates first, down to its tile alone (the name in
  the tooltip) so the title keeps 12 characters (`title_min_w`); only then do ☆ 🔗 ⚡ and the invite go into "…" (`room_more`),
  ⚡ first, then 🔗, ☆, the invite (`BAR_OVERFLOW`); the call, the status and ◫ always stay (decocms/chat rule 14). The left
  side is clipped to what the right side left, so the title never runs under the status. Prints: screenshots.sh `header`
  (with DECO_SIZE and the mock's PRODUTO_TITLE / E1_TITLE / E1_STATUS). No row
  of pane buttons (Rafael, Dec 2026; web counterpart decocms/chat feat/room-side-panel). While the side panel is open
  the bar ends at its column's left border (the column fades and moves 24 px, web #1435; the chat changes its width
  once per toggle: `DECO_PROBE=doc_toggle_resizes_once` shuts it with ✕ and opens it with ⌥⌘B, samples the chat's width
  on every frame and wants two changes, as web screens.ts --dock-video); while it is closed ◫ (layout-right, hit `doc_toggle`, "Painel", ⌥⌘B
  in its tooltip) is at the bar's end only where the card can't show (`card_fits`: a narrow room; web #1442, where a
  call beside the chat keeps it too, which the desktop has not). Where the card shows, the card opens the panel. ◫ has
  no menu (web #1455, Gimenes msg 3032): a click opens the panel on its list (the launcher, the card's items with their
  tiles and counts, `open_panel_list`), starting from no tabs as the card does; a pick shows that pane. ⌥⌘B keeps its
  rule (the tabs it had). Enter on ◫ puts the focus on the list's first item; Esc in the list shuts the panel and gives
  the focus back to ◫. Probes: `narrow_panel_list`, `narrow_panel_keys`; prints: screenshots.sh `panel-narrow-list`.
- Room side panel (main.rs `side_card`, `column_header`, `Pane`, `PaneSet`, `pane_chips`, `close_chip`, `open_chip`):
  the panel is a full-height column (Rafael, Dec 2026), from the card's top to its bottom, with a left border the whole
  height. Its header (52, aligned with the room's top bar, a hairline under it) has the open panes as chips on the
  left, `[Doc ×] [Equipe ×] [+]` (the one on screen on `accent`, the others plain, accent on hover), and on the right
  ⤢ (the doc's expand: the only one, the doc's own bar has none; a file and an app keep theirs) and ✕ ("Fechar
  painel", hit `side_panel_close`, also `doc_toggle` while open; web #1442). A mouse click on ✕ moves no focus, and
  the strip of the bar under the pointer takes no hover until it moves (`ds::tooltip::quiet`): no tooltip left open
  where ✕ was. Enter on ✕ gives the focus to the bar's ◫, else to the composer (`focus_after_close`). The pane's own header (the doc's title, ✎, ⋯) is under it. A chip's click shows its pane; its × closes only
  that chip (the one on screen gives way to its left neighbour, else the first; the last one closes the panel and the
  card comes back; from the keyboard the focus goes to the card's first row, or to the bar's ◫ in a narrow room: web
  #1433, `DECO_PROBE=last_tab_keys`). + lists
  the panes not yet chips; a pick adds that one and shows it. With no pane open, a card on the chat's right
  (web SidePanelCard: 240 wide, 24 from the chat's right edge, 16 under the bar; `bun bench/parity.ts --only side.card`) has a muted heading "Abrir nesta sala" ("Open in this room") and every pane, icon + label: Doc
  (d/n), Equipe, Arquivos, Apps, Lembretes (`PaneSet`: a DM or a group has no Doc and no Equipe, the Inbox no Equipe).
  A row opens its pane and makes the chips that pane, then Equipe (`opened_from_card`). The chips stay in memory while
  you switch rooms. When the chat would get narrower than `CHAT_MIN` the card is not drawn (the bar's ◫ opens the panel).
  Obvious before clean (decocms/chat rule 14): Doc and Equipe are always visible on the card or as chips, never only
  inside a menu. A row and its chip share a hit (`doc_button`, `people_button`, `files_button`, `apps_button`,
  `reminders_button`; the × `<hit>_close`, + `panel_add`, its rows `add_<hit>`, ⤢ `doc_expand`). Screenshots:
  `DECO_DOC=0` (the card), `DECO_PANEL_ADD=1` (+ held open), `DECO_SIDE=people` (Equipe on screen, chips Doc and
  Equipe), `DECO_EXPAND=1` (the doc expanded), `DECO_OPEN_FILE=<file id>` (a room file beside the chat). A file open
  beside the chat is a chip too (its name, on screen; its × goes back to the last pane chip, else closes the panel), and
  the column's ⤢ is its full screen and an app's (`nav.full`), the doc's expand otherwise: the file viewer's and the
  app's own bars have no ⤢ and the file viewer no ×. The header stays over a file or an app in full screen (its ⤢ and
  Esc come back). The column has one width for every pane, the Doc, Equipe, an app, a file (web #1455, Gimenes msg
  3035: no 330 limit and no option A for Equipe; `DECO_PROBE=dock_same_width`). `DECO_TEAM_WIDE=b` draws Equipe's people
  as cards in a grid on a wide column (`people.rs` `people_cards`, `grid_columns`: two or more columns of 200+), your card
  opening "Seus agents" as your row does; unset, the list. Tests: `the_open_panes_are_chips`, `closing_a_chip`, `the_side_card_lists_every_pane`.
- Sidebar foot (main.rs `sidebar_foot`, web UserCenter): your agent (AgentFoot: mark + status dot, "Seu agent" over
  não conectado / desligado nesta sala / computador offline / trabalhando / ouvindo · N%, ⌃⌄ lists your agents from
  `/api/books/<id>/agents` `callable`), then you (photo, full name from /api/me, Online / Reconectando… / Offline).
  Clicking you (here, a DM's foot or the home's: panels.rs `home_foot`) opens Configurações (`src/settings.rs`, the
  web's /settings: AccountPanel + SettingsNav) over the window as the home is: Perfil (photo, name, @, public profile),
  Como você entra, Agents (connected grants, check to remove), Agents na nuvem (in the browser, as the picker's
  "Nuvem"), Este aparelho (Notificações, Tema automatic / light / dark kept in eframe storage `theme`, Idioma PT / EN
  kept in `lang`; `DECO_THEME` overrides the theme for the run) and Conta (Aprovar tudo, Avisos de
  threads paradas (off unless /api/me says `true`), Salas arquivadas, Sair, Sair de tudo). It opens at its top, you at its
  sidebar's foot. The web's Face ID lock has no desktop counterpart. `DECO_SETTINGS=1` opens it (`account`: at Conta).
  Salas arquivadas is `src/archived.rs` (web ArchivedPanel): `GET /api/archived`, rooms then Conversas, each with Abrir and
  Restaurar (`POST /api/books/<id>/archive {archived: false}`, one at a time; the room leaves when a list no longer has it,
  read at 0, 1, 3 and 6 s, unconfirmed after 10 s). `DECO_SETTINGS=archived` opens it. The "Salas com novidades" demo is only `DECO_NATIVE_APP=rooms-news`.
  The update card (web UpdateRow, "Nova versão · Clique pra atualizar") sits first in the foot everywhere: a room's, a
  DM's, the home's (panels.rs `home_foot`: the card over you, 50 pt more) and the sidebar with no room open (the home's
  foot); same look and same click (the core's update line, tray.rs `update_item`).
- `src/notify.rs`: native notifications (macOS), fed by what the rail already has, no count of its own. Dock badge
  (NSDockTile, set only when it changes): the one count's total (room_menu.rs `recount`, web `badge(facts, "all")`, the
  web tab title's `(N)`: the rooms' and DMs' mains plus the threads the Inbox lists; a done or dismissed thread is in no
  number, not even its room's, decocms/chat#1509; the cube and the Caixa de entrada row show the threads part), nothing
  at 0 (no "•" for news without a number, as the web's appBadge.ts). What alerts is the web's
  (notifications/policy.ts) and the server's pushes (src/book.ts `notify`): never your own lines, quiet lines or an agent's
  line not for you; in a thread, no line at all that is not for you (it names you or your agent, answers one of you, or
  is your agent's: decocms/chat `shared/threadForYou.ts` `newsFor`; `alerts`). The open room's lines → a banner while the window is not focused; focused, the chime ("Glass" via AudioServicesPlaySystemSound, played out of process: NSSound made macOS ask for the microphone;
  Windows MessageBeep's Asterisk, Linux `canberra-gtk-play -i message-new-instant` when installed) when the line is in another thread or names you. A new /api/me wait (m ask, a/b your agent, r answer to your Home ask,
  t task to review; e… open threads are not news) and `/realtime` `alert {book}` (a mention or DM in a room you don't have
  open) → a banner unless you look at that very thread (then the chime); an alert takes its words from a new wait or the
  room's warm state, else "Nova mensagem pra você" after 2.5 s. Each message once (room + id); what was there at launch,
  the state a room opens with and lines older than 2 min are baselines, not news. Banners: UNUserNotificationCenter
  (`src/mac.rs`; crate objc2-user-notifications, needs the .app's bundle id: `cargo run` chimes instead), permission asked
  on the first banner, a newer banner of the same room+thread replaces the older; a click brings the app forward on that
  room and thread. Preferences in Configurações → Este aparelho (Banners / Som / Número no Dock) and per room on the rail's
  right click (Silenciar notificações: no banner, no sound; its waits still count), in eframe storage `notify`. Runs in
  `App::logic`, which eframe also calls while the window is minimized or covered (no `ui` pass then). Off in scripted runs.
- `src/tray.rs`: the menu bar icon; this app IS the deco.chat app (`.github/workflows/release.yml` builds it into
  `deco.chat.app` with `scripts/bundle.sh`, and the Windows/Linux packages with `scripts/package.sh`; the Tauri tray is
  gone). The menu's logic is the CLI's `watch --menu` (decocms/chat `cli/menu.ts`, the update line included): it
  ships inside the app but is changed and released in decocms/chat (npm), then reaches the app with its next release. No logic of
  its own: it runs the core as a child (`core_command`, the tray's: `DECO_CHAT_TRAY_CORE`, else the `deco-chat` next to
  the executable as `watch --menu` with `DECO_CHAT_HERDR_DIR` (`old_hc.rs`; on Windows its folder, with its `hc`) and `DECO_CHAT_TRAY_VERSION` = the bundle's
  CFBundleShortVersionString (the release's version, which the core compares); never `deco-chat tray` from PATH: a build without a
  bundled CLI has no icon, so a dev build beside the installed app is not a second one), draws each JSON line it writes (`{"menu":[{id,label,checked?,enabled?}|{"sep":true}],
  "icon":"on"|"off"}`) with `tray-icon`/`muda` (the crates Tauri uses; the tray's icons `assets/tray-{on,off}.png`, MIT, as
  template images) and writes `{"click":id}` per click. Two changes: the core's `open` (Abrir o deco.chat) shows this
  window instead of the browser, and "Abrir no navegador" under it sends the core that `open`. The core's stdout ending
  (Sair, a crash) quits the app. No core (spawn fails): no icon, one log line, the app as before. Scripted runs start a
  core only when `DECO_CHAT_TRAY_CORE` names one (never the real one). With a core, closing the window hides the app
  (⌘H's hide, activation policy Accessory: no Dock icon) instead of quitting; opening it (the menu, or the app opened again:
  Finder, Dock, Spotlight, a second `open`, which sends the reopen event that `mac.rs` adds to winit's delegate) shows
  it with its Dock icon. `--menu-bar` / `DECO_START_HIDDEN=1` (what a login LaunchAgent passes) starts in the menu bar
  only (first frame at alpha 0, then hidden); any other launch shows the window. ⌘Q still quits (`tray::quit`). The
  app's only updates are the core's (setup.sh stops the app and opens the new one; "Reabrir para concluir" = the core
  opens the bundle and exits, so the app quits). A click on the icon opens the panel (panel.rs), which holds every item of the core's menu. The sidebar foot's first row is the web's UpdateRow ("Nova versão · Clique pra atualizar", brand lime)
  while the core's menu has an update line a click acts on (`update` enabled: install or try again; `relaunch`); a click
  sends that id to the core. Hide/show go through the app's hide/unhide, not the window's order: for an app that is not
  active, ordering the window alone did not match the window server's list (mac.rs).
  By default (`DECO_TRAY_MENU=0`: the core's menu, as described above) the menu is built here (`Tray::own`, tray_menu.rs + app_update.rs) and the core is only the
  agents' supervisor: it runs as `watch --app` (decocms/chat#909: no menu, nothing on stdout, it ends when our stdin
  closes or on `{"click":"quit"}`) when the bundled CLI's `deco-chat help watch` names `--app` on watch's usage line
  (exit 0, 3 s at most: `supports_app`), else as `watch --menu` (an older CLI) with its menu lines read and ignored.
  The probe never holds the start (`bundled_mode`): its answer is kept per binary (path, size, mtime) in
  `<cache dir>/deco-chat-desktop/watch-app.txt`; a binary not seen yet (the first launch after an update) starts
  `--menu` at once (every CLI has it; from decocms/chat#911 on it is `--app`'s old name) while the probe runs on a
  thread for the next launch (only an answer is kept: a probe that timed out probes again next time; a scripted run
  without `DECO_CACHE_DIR` probes at start, as before); `DECO_TRAY_MENU=0` always runs `--menu` and probes nothing. Either way its end still quits the app (so the agents' supervisor never stops unseen), and the clicks are ours: open shows the window, "Abrir no
  navegador" opens the origin, `check`/`update`/`relaunch` are app_update.rs's, `login` runs the CLI's `login` (the
  bundled `deco-chat login`, or `DECO_CHAT_TRAY_CORE`'s words + `login`), `logout` is the person's
  (`Person::end_now` at once, then `Person::logout` on a thread: the session file goes and the refresh token is revoked
  on the server, RFC 7009 at `/oauth/token`, which revokes the grant; offline it ends here only) and `Act::SignedOut`:
  the window drops the account as for another one (main.rs `signed_out_here`: rail, DMs, open and cached rooms in memory
  and on disk (`rooms::forget_rooms`), folders, waits, the home's Inbox, the outbox, Ctrl+Tab order, views, history; the
  live thread lets its rooms go (`In::Forget`); events still on their way for it are dropped (`stale_after_sign_out`)
  and save() removes the account's storage keys (`ACCOUNT_KEYS`) until an account signs in), `quit` tells the core and quits (`route`, unit-tested, maps an id to its action in
  each mode). Before the core starts it reads (and deletes) `app-updated.json`
  (an older core deletes it first) and on macOS links `~/.local/bin/deco-chat` and `vibebook` to the installed app's
  CLI (the CLI's linkCli, owner apps only). The menu is redrawn when it changes (a frame every 15 s while hidden, as the
  core's lines did) and each change is logged (`tray: menu [...]`). `Tray::set_person` (each frame) gives it the
  window's signed-in person.
- `src/tray_menu.rs`: the menu as the CLI's `menuCore` writes it (`tray::Item`s: panel.rs, Linux's text menu and
  the foot's Nova versão row take it unchanged), pure and unit-tested: the person's account (the window's login) and
  `deco.chat X` (information), "Entrar no deco.chat…" while the CLI (agents) has no `session.json` (the icon is lit
  only with one), the update line, Abrir o deco.chat, "Sair da conta" with a person session, Sair. Update line:
  Procurar atualizações → Procurando atualizações… → Instalar atualização · deco.chat X / Atualizado (30 s, then
  Procurar again) / Não deu para ler a versão nova. Tentar de novo; Instalando atualização…; A instalação do app parou.
  Tentar de novo (setup.sh ended without replacing the app); Reabrir para concluir a atualização · deco.chat X (macOS:
  a newer Info.plist on disk). Where the app stages updates (updater.rs) the install line instead goes Baixando
  atualização… N% → Verificando atualização… → Pronto · Reiniciar agora · deco.chat X (`restart`; stays until clicked,
  or the next quit applies it; "Depois" = `later` hides the foot's card only) → Reiniciando…, or Não deu para baixar a
  atualização. Tentar de novo. `Menu::view` (`View`) is what the foot's card and the panel draw. A check without a click at start and every hour only lights the install line; 5 min
  after setup.sh started with this app still running, it checks again. No CLI steps: on macOS the app's binary is the
  CLI, on Linux the person's npm CLI is theirs, the agents' login stays the CLI's. `DECO_TRAY_MENU=0` turns it off (the CLI's menu).
  The agents' login refused (Gui's Mac, 2026-12-08: the server revoked the CLI's grant, the window's person login still
  worked, every agent went "machine off" and the runner died in a loop; only `deco-chat login` in a terminal fixed it):
  tray.rs `read_relogin` (each 15 s read) sees the CLI's `needs-login.json` (decocms/chat's CLI writes it, `login`
  deletes it), or, for an older CLI, a failed `deco-chat call` whose output says "Could not refresh the session" / "Not
  logged in" / "Session expired" (`tray_menu::needs_login`, unit-tested; api.rs `cli_call_said` reads the app's own
  calls; a session.json still expired a minute after `expires_at` is asked with `call inbox` once a minute at most).
  Then the menu and the panel say "Os agents desta máquina estão desconectados" with "Reconectar", the icon is off,
  the foot of every sidebar has the same card over your agent's row (update_ui.rs `relogin_card`), and one banner per
  run (macOS). "Reconectar" runs the bundled `deco-chat login` (it opens the browser and waits on its loopback; its
  output goes nowhere): "Abrindo o navegador…", exit 0 clears it (the CLI's watch restarts the runner on the new
  session.json), else "Não deu para reconectar" and the button again. The browser never opens without that click.
  `DECO_RELOGIN_DEMO=needed|opening|failed` draws the card (screenshots). The card alone went unseen (Hugo's Windows,
  2026-12-15: inside a room the agent popover covers it and the row said "Abrindo o Claude Code…" for good), so a
  dialog says it too (panels.rs `relogin_dialog`: "Entrar" = the card's click, "Agora não" hides it until the login is
  fine and refused again), the first refusal of a run brings the window back unfocused with a taskbar/Dock attention
  request (not in scripted runs), and the agent row reads "desconectado · entre de novo".
- `src/updater.rs`: the update in place (Thales, Dec 2026: "Nova versão" flashed, closed and reopened the app: setup.sh
  killed it at once, replaced the bundle, ran its other steps and `open`ed a fresh one). Now "Instalar atualização"
  downloads the release file of `/api/tray/latest`'s `assets` (macOS `.app.tar.gz`, Linux AppImage, Windows .msi; GitHub
  https only, or loopback for a loopback origin) on a worker thread with its bytes counted (`Step`), checks it against
  the release's `SHA256SUMS.txt`, unpacks it and checks the app (Info.plist version, both executables, `codesign --verify
  --deep --strict`) into `.deco.chat-update/` beside the running app (same volume; `staged.json` keeps the version
  across launches; a failure clears the folder, the running app is never touched). "Reiniciar agora": `apply` starts
  this executable as a detached helper (`--apply-update <pid> <app> <staged> <previous> <window|menu-bar|no>`, main.rs
  runs it before anything else), the app quits the normal way (eframe saves room, thread, window frame); the helper
  waits for it and its core (`leftovers`: the app's Contents/MacOS programs except an `hc` that a version before this one
  shipped; TERM, then KILL after 13 s), swaps the bundles in one `renamex_np(RENAME_SWAP)` (else two renames, undone on
  failure; on Windows the script then runs `hc server restart` when the app's hc still runs, 20 s at most: herdr-core
  tells builds apart by the file), and opens the app with `--updated` (main.rs `updated_fade_in`: first frame at alpha 0, 180 ms fade in; `--menu-bar`
  when the window was hidden). The old bundle waits as `previous.app` until nothing runs from it. A normal quit with a
  version staged applies it without reopening (App::on_exit → `Tray::on_quit`; not on Windows: its .msi asks for an
  administrator, so only on the click). Linux: rename over the AppImage, then it runs again; Windows: PowerShell waits
  for the app, `msiexec /passive`, opens it. No place to stage (a dev build, an unwritable folder, a .deb): app_update.rs
  as before. Scripted runs stage only with `DECO_UPDATE_APP=<a test bundle>` (`DECO_UPDATE_OPEN` replaces `open`).
  Unit tests stage from a loopback release (progress, bad sum, Linux apply) and, on macOS, a real ad hoc signed tarball
  into a temp "installed" app, then run the helper (waits, swaps, fake open).
- `src/update_ui.rs`: the update's card at the sidebar's foot (room, DM and home feet: `panels::home_foot`,
  `update_space`) and the panel's bar under its update line. Pam, decocms/chat thread 1497d9bb (the web's UpdateRow,
  decocms/chat#1762): one neutral 44 pt row (`card` + `shadow-edge`, a lime tile with the icon, the title, a line
  under it, a Button xs on the right): "Nova versão" · "Atualizar"; "Baixando · 38%" with the slim lime bar at its foot
  (54 pt; size unknown: the MB counting); "Pronto" · "Reiniciar"; "Reiniciando…"; "Não deu para baixar" · "Atualizar".
  The line under the title is "O que há de novo" when the release has notes (updater.rs `notes_between`: line and
  sentence, at most 12), else the version: the link opens the dialog (Dex's launch art
  `assets/whats-new/dex-launch.webp` as its title, the items, only the list scrolls, "Depois" and "Atualizar agora" /
  "Reiniciar agora"); `DECO_WHATS_NEW=1` opens it. "Depois" on the ready card is gone (the dialog's "Depois" only
  closes it; the menu bar's line still has it). Calm: no sprite, nothing animates on its own, no frames of its own
  (only the download's progress wakes the app; a test checks no state asks for a repaint). `DECO_UPDATE_DEMO=offer|downloading[:0.42]|verifying|ready|later|failed|applying|flow`
  draws a state with nothing downloaded (`flow`: a 10 s loop); `DECO_SCREENSHOTS=<n>` with `{n}` in DECO_SCREENSHOT
  takes n pictures 100 ms apart (frames of an animation).
- `src/app_update.rs`: `fetch_release` (`GET <origin>/api/tray/latest` straight over HTTPS, 15 s, `{version, assets}`
  x.y.z), the install where nothing is staged (`how`): macOS = the server's setup.sh as the CLI runs it (`setup_command`, downloaded to
  a file first, plus curl time limits so "Instalando…" can't hang), detached with `setsid` (setup.sh kills every process under the app's Contents/MacOS), the PATH of
  `agent_path` (the CLI's agentDirs), `DECO_CHAT_APP` = the installed app (`owner_app`, else empty), output in
  `<cli home>/app-update.log` (emptied, then `== <time> app X -> Y: <command>` … `exit N`), `app-updated.json` {to, at}
  for the new app's "Atualizado"; Linux = the same setup.sh only from an AppImage (`APPIMAGE`), else (a .deb, a dev
  build) and on Windows `<origin>/download` in the browser. setup.sh runs only from an https origin (`trusted`; loopback
  for local dev), and scripted runs only from a loopback one; one at a time (no recheck or second install while it
  runs). It may run 15 min (`SETUP_LIMIT`, `wait_setup`): still running then, it is killed by its pid (its process
  group: setsid made it the leader) and the line says "A instalação do app parou. Tentar de novo".
  `relaunch` (macOS Reabrir: `open <bundle>` once this pid ended, 30 s at most, detached), `link_cli`, `cli_home` (DECO_CHAT_HOME, VIBEBOOK_HOME,
  ~/.deco-chat or an old ~/.vibebook) and `cli_account` (the CLI session's email, read locally). Unit tests run setup.sh
  from a loopback fake origin (temp homes; checks the PATH, DECO_CHAT_APP, the log, the exit code and its own process
  group). `bench/tray-menu.sh` runs it all end to end with bench/fake-core.sh (also as the bundled CLI: `watch --app` / `--menu`) and the panel PNGs.
- Herdr look (`herdr/`, `tray.rs` `install_herdr_look`): `scripts/bundle.sh` ships `herdr/` in Contents/Resources/herdr (Inter in
  Resources/assets); at launch (not scripted runs) its `install.sh` runs in the background into `~/.config/herdr-app` (or
  `$HERDR_APP_HOME`) when that folder exists (checked every 5 minutes until it does: Herdr installed later) and
  `mods/deco/.installed` is not this app version. The first install on a computer (no stamp yet) posts a banner, "Tema
  deco.chat no Herdr" (mac.rs HERDR_LOOK); its click runs `herdr-app do layout.switch --name deco`. It never switches the
  shown layout or theme and never touches settings.json/keys.json. Not on Windows or without the bundle (`cargo run`).
- `src/panel.rs`: the menu bar panel, the icon's one click surface: a left or a right click (tray.rs `panel_click`, on
  release; macOS, Windows; Linux keeps the core's text menu) opens it under the icon; there is no separate text menu
  (`with_menu_on_right_click(false)`). A deferred egui viewport (borderless, transparent, always on top, no taskbar;
  `clear_color` is transparent for its rounded corners), registered on every root pass while there is an icon, hidden
  until opened: it draws on its own, so it works while the main window is hidden in the menu bar (mac.rs `reveal_panel`
  orders the main window out before unhiding the app and activates it, so the panel takes the keyboard; closing it then
  hides the app again). Closes on focus loss, Esc, a row's click, a second click on the icon (300 ms guard); the icon
  stays highlighted while it is open (mac.rs `status_highlight`). Drawn as a macOS menu bar extra, not deco's look: 320 pt,
  a neutral surface (`look`: light #f2f2f2 / dark #2a2a2c, hairline stroke, menu shadow, radius 11), 13 pt body, 11 pt grey
  semibold section titles, hairline separators, 5 pt NSMenu insets, rows that highlight in the system accent
  (`mac::accent`, NSColor.controlAccentColor) with white text. The brand shows once: the lime dot on an update line a
  click acts on. Top to bottom (`blocks`, one height per block): you (photo, /api/me name, Online/Offline) over the core's
  info lines (`menu_rows`: its leading disabled items, the account and the version, joined by ` · `); Esperando você (the
  3 newest /api/me waits, the count of all); Salas recentes (the 3 most active rooms, their last line, red count, bold
  title with news); "N mensagens em 14 dias" with a 14-bar sparkline (your messages counted off the main thread in the rooms
  this computer keeps: rooms.rs memory + disk; no server endpoint gives it); one grey line of numbers (rooms you're in,
  online in the rooms shown live (open or warm), agents at work, `+N @<domain>` from `GET /api/org/rooms`, ≤50); Limites when
  your agent reported them; then the menu (the one built here; with `DECO_TRAY_MENU=0` the core's) item by item (`menu_rows`: the core's order, our "Abrir no navegador"
  after its open, separators kept, a disabled item grey, `checked` as ✓, anything the core adds later drawn the same).
  A row's click is `Action::Menu(id)` → `Tray::menu_click`, the text menu's own path (open shows this window, the
  browser item sends the core's open, the rest go to the core as `{"click":id}`). The update line is one row in every
  state the core writes (Procurar atualizações → Procurando… → Instalar atualização · vX / Atualizado / an error, Reabrir…);
  a click on `check` or `update` leaves the panel open so the next state shows there (`keeps_open`). Cost of an opening:
  at most one HTTP request (`/api/org/rooms`, live only, at most once a minute, failures retried a minute later) and one
  disk read of the room cache (at most once a minute). `DECO_TRAY_PANEL=1` opens it at start, held open (with
  DECO_SCREENSHOT: the panel's own PNG); `DECO_TRAY_PANEL=demo` also fills it with sample waits, rooms and numbers (no
  server needed). The tray test's steps: `panel` toggles it, `left` / `right` send the icon's click events through
  `panel_click`, `panel:<id>` clicks that row.
- `src/agent_browser.rs`: "Browser do agent", the live view of the Chrome tab an agent of this computer drives (decocms/chat
  `docs/agent-browser.md`, "Live view"), view-only, in the right pane (`Side::Browser`). Read only from this computer's
  deco-chat hub, never from deco.chat: `$DECO_CHAT_HOME/hub.json` or `~/.deco-chat/hub.json` (`~/.vibebook/hub.json`)
  gives the port and token (`x-deco-chat-hub`, no Origin); a hub.json without `browser_live` is an older hub and gets
  no request. One thread polls `GET /browser/live/state` every 1.5 s (5 s while no hub has it); while the pane is on
  screen a second thread reads `GET /browser/live` (MJPEG, plain HTTP/1.1 on a TcpStream with a 500 ms read timeout,
  chunked or not) and decodes each JPEG into one texture. The top bar's Browser pill shows only while the browser is
  open (a green dot while an agent drives it); the pane opens by itself over the doc when an agent starts in the open
  room and closes again when it stops (30 s after its last call); a click keeps it open until the browser closes.
  `DECO_BROWSER_LIVE=0` turns it off; `DECO_SIDE=browser` opens on the pane (screenshots).
- `src/i18n.rs`: UI text, pt-BR key → English. Idioma's choice wins; "do sistema" is `pick`: the first of
  `LC_ALL`/`LC_MESSAGES`/`LANG` that is set (pt → pt-BR, anything else → English), else (opened from Finder: no `LANG`)
  the OS's preferred languages in order (macOS `NSLocale.preferredLanguages`, Windows `GetUserPreferredUILanguages`;
  none on Linux), the first that is pt or en; English when nothing says. Every `tr("…")`/`trf("…")` literal in src/ needs its English row in `TABLE` (a test checks).
- `src/ds/`: the design system's foundations. `tokens.rs` is generated (`bun scripts/gen-tokens.ts`) from vendored
  copies of decocms/chat `scripts/data/studio-tokens.json` and `web/styles/tailwind.css` (`assets/ds/`, README there;
  `source.json` = the web commit they are from; `bun scripts/web-tokens.ts pull` refreshes them, `check` names the tokens
  the web changed since, and `.github/workflows/design-tokens.yml` runs it daily and keeps one issue with the list):
  77 colour tokens light/dark, the web's own scales (radius `xl` 14, `control` 10, `surface` 16, `button` pill; text
  2xs 11/16 … base 15/23; `font-semibold` = 500, `font-bold` = 600) and the 4 px spacing unit. `bun scripts/gen-tokens.ts --check`
  fails when it drifts from its sources. `ds::font(size, weight)` picks Inter 400/500/600 (`md::semibold` = 500, `md::bold` = 600
  only where the web says `font-bold`), `ds::italic` the real italic; radii come from `ds::radius`.
  Text laid out at a `line_height` is placed with `ds::text_pos` (or `ds::half_leading`): egui puts the baseline at the
  font's ascent and all of the leading below it, a browser splits it in half; without it a 14/20 label sat 1.5 px high.
  Code is CommitMono (`FontId::monospace`; `assets/CommitMono-Regular.ttf`, a 58 KB subset: `assets/CommitMono.md`),
  egui's Hack for what it lacks.
  `src/theme.rs`: the palette the UI uses, read from those tokens, and the agents' marks (`agent_glyph(via, p)` = mark,
  tile and mark colours in the theme of `p`; `agent_name(via, p)` = its name's colour), as web/lib/components/agent.ts.
  `src/md.rs`: small Markdown.
  **Type size (Rafael's rule, the whole app): text is 14 px.** Names, row titles, previews, list and section labels,
  menu items, button labels, empty states, notices, dialog descriptions (`ds::dialog`), message text: `ds::body(weight)` (`ds::BODY` = `text::SM`, 14/20),
  even where the web has 13 or 12. Never a bare number for these. Other sizes only with a reason, from this list:
  timestamps and metadata (a time, "Online"/status lines, an email or count beside a name, a shortcut hint):
  `ds::meta()` (`ds::META` = `text::XS`, 12); quotes; Markdown headings; jumbo emoji; count badges and status chips
  (`ds::badge`, 11); glyphs drawn inside an icon or tile (the agent's mark, ✻); the DS tooltip (`text::XS`, as the
  web's); the sidebar's filter chips "Pra você" / "Todas" (13, Rafael's call); a card's Stat number (22/28, the web's CardStat: the
  tile exists to show that number). A new exception goes into this list with its reason.
  The chat's rows follow the web's rules (`web/features/chat/model.ts`, `Message.svelte`): `src/rows.rs` (pure) says which
  row is lit (purple: it mentions you; orange: an `m<id>` wait of /api/me; neither once you reacted to it or wrote later in
  its thread; `@room` or a reply alone lights nothing), what a quote shows and a thread card's small line;
  `src/notices.rs` folds system lines (who joined, whose agent listens, @vibe's reminders, deploys) and
  `src/system_line.rs` draws the row and its popover, at the body's 14 px in the muted text at 80 % (Rafael's;
  the web's are 12); `src/thread_files.rs` is the strip of a thread's files. Prints:
  screenshots.sh `rows`, `rows-system`, `thread-files` (session-mock.py `linhas`).
  `ds::tooltip` is the web's Tooltip (chat-ux `areas/ds/tooltip.md`): `resp.ds_tooltip(text)` (top, offset 0, the
  web's IconButton), `.ds_tooltip_side(text, Side::Right, 8.0)` (the rail), `.ds_tip(Tip::stack(..)/Tip::new(..).lead(e))`
  for the rail tile's and the reaction's richer content. Inverted box, arrow, no delay, opens on hover or keyboard focus,
  150 ms entrance (none with the system's reduced motion on macOS and Windows, or in scripted runs on any platform; Linux has no reduced-motion check, so outside scripted runs it always animates), closes at once; the text is also the trigger's accessible description. Use it instead of egui's
  `on_hover_text`; where the web has a HoverCard the app draws its own (a poll's voters, an agent's row). `DECO_PROBE=rail_search_tooltip`
  hovers the rail's search.
  The primitives (each file's header has the web's values and its chat-ux spec; build new UI from these, not by hand):
  `ds::button::Button` (`Button::new(label).variant(..).size(..)`, `Button::icon(icon, label)` = IconButton: pill /
  circle, 150 ms colour, −1 px press, 40 % disabled, keyboard focus ring), `ds::menu` (`Dropdown::new(&trigger)`,
  `ContextMenu::new(&resp)`, `Menu::new(id, anchor)` when the caller holds the open state; `MenuUi::item(Item::new(..)
  .icon().shortcut().destructive().checked().current())`, `separator`, `label`, `submenu`; ↑/↓/Enter/Esc/→/←),
  `ds::popover::Popover` (default and glass), `ds::input::Input` (`Input::new`, `Input::area` = Textarea, `input::label`),
  `ds::select::select` and `ds::switch::switch` (the web's Select and Switch, with its label)
  and `ds::dialog::Dialog` (overlay `scrim`, glass card over `blur.rs`, title/description, ✕, `.alert()`,
  `dialog::footer`; a question's buttons are `dialog::confirm_footer`: Cancelar takes the focus, so Enter cancels and Tab
  reaches the action; never listen to Enter for a destructive one). Menus, popovers and dialogs share `ds::float` (placement, flip, shift) and `ds::motion` (curves,
  reduced motion, and the exit: an open surface records its layer's shapes each frame and `motion::paint_exits`, run
  once at the end of `App::ui`, replays the last picture fading out after its owner stops drawing it). Shadows and the
  focus ring: `ds::elevation`. `DECO_DS_GALLERY=components` shows them all in their states (live, plus pinned hover,
  pressed, focus). Not on them yet: the ⌘K palette and the emoji picker (egui `Modal`), the composer's suggestion list,
  the people pane's invite field, the doc editor and composer fields (their own shapes), card buttons
  (`native_app.rs`, the card catalog's own look).
- `src/chart.rs`: LineChart, AreaChart, BarChart, Stat, Sparkline drawn with the egui painter; the contract
  (props, formats, `$file` state from a room's `data/<name>.json`) is `docs/card-charts.md`, the same file as in decocms/chat.
- Apps (`src/apps.rs`, `src/bridge.rs`): room apps (`apps/<name>.html`, from `[[app:room/<name>]]` doc lines, app_open
  cards and pins) and a room connection's MCP apps (pins `<cid>/<tool>`) open in a WKWebView over the doc pane (crate
  `wry`, child of eframe's window). Their files load as the person over HTTP like the web (`files.get` by
  `room.command`, then `GET /api/books/<id>/files/<fid>`; a connection app's `GET …/connections/<cid>/ui?tool=`), the CLI's /mcp
  only as fallback; native `apps/*.json` and `data/*.json` the same way. Untrusted: an origin of its own per opening
  (`decoapp://<random>.localhost/`, `http://decoapp.<random>.localhost/` on WebView2; the scheme serves that page and
  nothing else, so two apps never share storage; not an HTML string, which WebView2 refuses over 2 MB), no token, no
  navigation off its page or new windows, IPC only from its origin. The only way out is the MCP Apps host (SEP-1865, as web/features/apps): an init script
  sends the page's `parent.postMessage` JSON-RPC over wry IPC and answers come back as `message` events from `parent`.
  ui/initialize (host context: theme, locale, time zone, user, room, toolInfo, compose; changes as
  host-context-changed), tool-input/tool-result after `initialized`, tools/list + tools/call (`deco_chat_*` and old
  `vibebook_*`: read answers from the room at once; post / add_task / task_status / call_connection ask "Este app quer
  …, como você:" in egui above the webview, then go as the person by `room.command` or /api; metrics as GETs, `metric_path`: growth's `segment`/`since` and `deco_chat_external_people` as the web's, names and e-mails that are never logged or cached),
  ui/message (a draft into the composer, or a post, asked), ui/open-link (http(s), asked, browser),
  ui/update-model-context (connection apps), ui/request-display-mode, ping, the old `{vbEmbed}` send. A connection app's
  tools/call goes to its own connection (as the web). 16 pending calls, 16 questions. An app whose HTML or webview
  fails stays in the pane as "Não deu para abrir o app." with "Tentar de novo" (web AppFrame `error`; "Fechar" in the
  header as always). "Conectar app" on a server that wants its own login (`needs_sign_in` in the answer) opens
  `apps::signin_url` in the browser, as the web's AppsPanel `connect`; back in the window the pane reads its apps again. Screenshots paste WebKit's own
  snapshot (`takeSnapshot`) into egui's: no Screen Recording permission. ⌘C/⌘V/⌘X/⌘A/⌘Z/⇧⌘Z inside them (macOS):
  WebKit edits only on the Edit menu's actions and winit's default menu has none, so mac.rs `edit_menu_start` adds
  Editar; its items send `copy:`, `paste:`… to a focused AppKit view (the webview) and hand the key itself to eframe's
  view, since a matching menu item takes the key before keyDown:, even disabled (bound straight to `copy:` it would
  take ⌘C from egui's text fields).
- Rich doc: a doc line `[[app:room/<name>]]` with a room file `apps/<name>.json` draws that native app inline in the doc
  (its `$file` data too); without the `.json`, `apps/<name>.html` is embedded as the web's DocumentApp (main.rs
  `doc_web` / `place_doc_web`): edge to edge with a rule above and below, a muted 40 pt bar (name, Pequeno/Médio/Grande
  select that rewrites the marker's `|p`/`|m`/`|g` with `send_doc`, ↗ opens it in the pane), the app's question, then
  a WKWebView 240/420/680 pt tall. The webview is the child of a clipping NSView (`apps::Clip`) sized to the doc's
  visible part, so it follows the scroll and never draws over the doc bar; it hides when scrolled out or when an egui
  Area (menu, popover, modal, switcher: `apps::covered`) overlaps it (the pane app hides the same way). Same untrusted
  setup and MCP Apps bridge as the pane (displayMode `inline`); bridge calls find their app by opening (`web_app`).
  One webview per name (a second marker of the same app is a button); a frame that doesn't lay it out (room or thread
  changed, pane closed, editing, an app in the pane) drops the webview and keeps the HTML (`sweep_doc_apps`, `park`).
  Kept apps (doc's, the pane's room app; the room `stash` too) are stamped with the id of the room's newest
  `apps/<name>.json|html` when they load (`App::app_files`, from the live state's `files` + `fileAdd`: `Extra::files`);
  a room state with another id (a re-upload) drops the doc's one (it loads anew, webview rebuilt) and reopens the pane's,
  expanded if it was (`reload_changed_apps`, no request of its own). The file beside the chat (`Side::File`, an HTML
  page or any file) follows a newer upload of its name the same way (`viewer::follow_upload`, the web's
  file-viewer/side.ts `follow`; an older version opened on purpose stays until the next upload). An agent's HTML upload
  and its `open_file` send this person `openSide` (decocms/chat src/agent.ts `openMade`): the open room shows that file
  beside the chat, once, if it came in the last 30 s (live.rs `open_side`). `filesPatch` (a deleted message's files)
  takes them out of the list. Not live (/mcp polling): no file list, so no reload until reopened.
  "▶ Abrir" stays only when fetching or building the embed fails. Bench states `docapp-light`/`docapp-dark`. Every doc, with
  dashboards or embedded apps too, opens at half the room. Doc pane frame time: ~0.3 ms in release (`DECO_BENCH=1`).
- App in a message (decocms/chat#1687, chat-ux `chat.message-app-embed`): a message line that is only a marker,
  `[[app:room/<name>|p|m|g]]` or `[[app:<cid>/<tool>?a=b]]`, outside a ``` fence (`apps::marker_lines`; inside a
  sentence it stays text) draws the doc's renderer in place (`message_app` → `doc_web` with no size select, the
  message's width; a native `.json` app the same). Only the chat's 3 newest markers load (`apps::live_embeds`, kept
  in `embeds_memo` until the room changes); older ones show "Carregar app". A marker's message doesn't fold. A
  connection's marker, Linux, a failure or a second one of a name already on screen: "▶ Abrir <tool>". A marker
  scrolled out of the chat fetches nothing and builds no webview until seen. Previews (Inbox, sidebar, notifications:
  `inbox::preview`, `notify::body`) say "App: <tool>" (`apps::marker_text`), as the server's previewText.
  Prints: screenshots.sh `message-embed` (mock room `r-embed`); test `apps::tests::message_app_marker_alone_on_its_line`.
- Calls (join and leave a room's call, two-way audio, mute, shared screens: the others' and mine), as the web's web/features/call against the same
  server: decocms/chat's `/api/books/<id>/call/{join,tracks,answer,close,leave}` as the person (src/calls.ts: the Worker
  holds the Cloudflare Realtime SFU's secret), the room's `call` event (`/realtime` live, for the rooms shown and the
  call you are in), `call.get` (every 30 s and after a reconnect/resync while in a call) and the commands `call.mute`,
  `call.beat` (every 30 s: the room drops a session silent for 150 s), `call.usage`, `call.leave`. Who: everyone, as
  the web (RoomScene `callReady`: the room's state has a `call`, i.e. the server has calls on); /api/me `flags.calls`
  is no longer read.
  `src/call/mod.rs` (always built): the event read leniently, the view, session.ts's `planTracks` and `withDtx`.
  `src/call/api.rs`: the routes (`Api` trait; `Http` over person.rs). `src/call/hub.rs`: the app's one call (it outlives
  the room on screen; joining another room's call leaves the first) and session.ts's state machine (join: mic, room
  session, PeerConnection, push the mic with DTX asked and 32 kbps, then in: mute + beat said, sync pulls the others'
  `mic`, `screenaudio` and the one `screen` watched; a pulled track the SFU didn't give is asked again in 3 s; the room no longer listing your
  session = dropped; an epoch drops late steps; leave = the route, else `call.leave`), on a thread of its own, with
  the commands on an ordered sender thread; libwebrtc's callbacks only send it a message. Its tests run it against a
  loopback stand-in of the routes in every CI build. `src/call/media.rs` (cargo feature `calls`): LiveKit's `libwebrtc`
  crate (Google libwebrtc; no LiveKit server): STUN `stun.cloudflare.com:3478`, the default microphone and output
  through the platform ADM with AEC/NS/AGC on; macOS asks the microphone permission (AVCaptureDevice; Info.plist's
  NSMicrophoneUsageDescription, written by bundle.sh only when APP_FEATURES has calls), refused or no input device = the "Não consegui usar o microfone." card with
  "Libere o acesso em Ajustes do Sistema" (Windows: Configurações). Scripted runs never open a device: the voice is
  `DECO_CALL_AUDIO=<16-bit WAV>` (looped) or silence, nothing is played. Shared screens (session.ts's one-screen rule):
  the room's right pane `Side::Screen` ("Tela de {name}", a pick of whose when several share, the picture fitted on
  black) opens by itself when a share starts while you look at the call's room with nothing beside the chat, from the
  panel's monitor or the green phone, and closes when nobody shares; the `screen` track is pulled only while the pane was
  drawn in the last second (else none, as the web's hidden tab: every `screenaudio` still comes; drawn, only the one
  shown's), and `hub::Handle::watch` says whose ("" = the first). media.rs decodes it on the engine's runtime
  (`NativeVideoStream`, one-frame queue, I420 → RGBA) into the hub's one-frame slot; the pane takes the newest at 30 fps
  (frames dropped, never queued). `call.usage` counts video bytes too. My screen (session.ts `share`/`stopShare`): the
  panel's share button; macOS uses the system's picker (ScreenCaptureKit; the Screen Recording permission is asked
  first, `CGRequestScreenCaptureAccess`), Windows/Linux a list of screens and windows (`DesktopCapturer`, read on a
  thread; Wayland lists nothing: libwebrtc's portal needs its `glib-main-loop` feature, not on). Alone in the call there is no share ("Só você está na call…"); the capture
  thread (30 fps, BGRA → I420, down to 1080p) feeds a screencast `NativeVideoSource` pushed as `screen` with DTX'd
  answer, 2.5 Mbps, 30 fps, `MaintainResolution`; the route's 409 = "O limite de tela deste mês acabou…" with "Abrir
  Google Meet" (the local offer rolled back); stopped by the button, when nobody else is left, after 20 reports in a row
  under 50 KB sent (10 minutes: "Sua tela parou…"), or when the capture ends; stopping closes its mid with the names
  `screen`/`screenaudio`. A capture that fails = "Não consegui compartilhar a tela." (macOS: "Libere o acesso em Ajustes
  do Sistema", Privacy_ScreenCapture). No screen sound is sent (the web excludes system audio too). Scripted runs never
  capture a real screen: a moving test picture. `src/call_ui.rs`: the top bar's "Call"
  (RoomHeader: phone + "Call", the label hidden on a narrow bar, after the tabs while the call is empty; where the room's
  calls are recorded, `callRecorded`, a menu: "Iniciar chamada" / "Ligar para {name}" and "Call sem gravar", `norec=1`);
  a call line of a call on that you are not in has "Entrar na call" (CallLine.svelte); the green phone with the count before
  them, "Entrar na call: …" / "Voltar para a call"), the sidebar's "Na call · n" row with faces and "Entrar na call"
  above the threads (not in a DM), and the panel over the foot (Na call / Conectando… / Reconectando…, where, Sair da
  call, the microphone, my share, the monitor while someone shares, who is in it; why a share stopped under them), or
  what ended the call. Built without the feature, a join opens the room in the browser. Quitting hangs up (3 s at most). Ringing (web ring.ts,
  IncomingCall.svelte, CallLine.svelte): the server rings the
  other person of a DM by itself when its call starts (src/book.ts ringStart, 30 s); `/realtime` `ring {book, from?,
  until?, name?}` (no `from` = that room stopped ringing) for any room → `call::ring_notice`: one ring at a time, the
  newest wins, gone at `until`, on its stop notice, or on Atender/Recusar. A card in the window's top-right corner
  (bg-foreground: the face, the name, "Ligando…", Recusar red and Atender green), over everything, Home too; in that DM
  (open, not under Home) its call line is the ringing block instead ("Ligando para você…", bg-muted). The chime at once
  and every 3 s while it rings (the Som switch's; a muted room rings too, as the web), a banner while the window isn't
  focused (notify.rs `ring`; the server's own `alert` for the ring is dropped). Atender joins the DM's call through the
  hub (without the feature: the room in the browser, where it still rings) and opens the DM; Recusar is
  `POST /api/books/<id>/call/decline` (`Api::decline`; a failure only logged, as the web ignores it).
  `DECO_CALL_DEMO=joining|in|muted|reconnecting|mic|failed|dropped|screen|sharing|limit|ring|start|start-menu` draws a
  call with no call (screenshots; `screen`: ana's screen, a still slide, in the pane of the room open; `sharing`: yours
  shared; `limit`: the share's budget spent; `ring`: ana ringing; `start`/`start-menu`: the room's call empty, the top
  bar's Call and its menu).
  `deco-chat-desktop call-engine` builds an SFU-shaped PeerConnection and prints its
  offer; `examples/call_loopback.rs` connects two in one process (tone or `--wav`; the real mic only with `--mic`; `--apm`).
  Build: `scripts/webrtc.sh <target>` fetches the prebuilt libwebrtc of the locked crate (livekit/rust-sdks
  `webrtc-a545de4`) and checks its pinned SHA-256; give its path as `LK_CUSTOM_WEBRTC` (else webrtc-sys downloads it
  unchecked). `build.rs` adds `-ObjC` on macOS; Windows needs `RUSTFLAGS=-C target-feature=+crt-static`; Linux clang ≥ 21
  (`CC`/`CXX`) and glib headers (and links GLib/GIO for screen capture: build.rs). `.github/workflows/calls.yml` tests and builds it on the three systems; release.yml
  has the same steps behind `CALLS: "true"` (releases ship with calls since 2026-12-21; `APP_FEATURES=calls` for
  bundle.sh / package.sh; the binary grows ~14 MB on macOS, ~20 MB on Windows and Linux, calls.yml's SIZE line). `bun bench/call.ts` (needs `DECO_BENCH_SFU_APP_ID` / `DECO_BENCH_SFU_TOKEN`, else it says
  SKIP): the web (ana, a WAV for a mic) and this app (bia, `DECO_PROBE=write_call_audio`) in one call, each must hear the
  other; mute and Sair checked on `call.get`.

## Known limits (v0.1)
- Update in place (updater.rs): verified end to end on macOS with two local bundles (1.11.31 → 1.11.99 from a loopback
  release: download, sum, codesign, staged, restart, swap, reopened on the new version saying "Atualizado"), never
  between two published releases; the first release that has it still updates into it the old way (setup.sh). The
  Windows .msi and Linux AppImage apply paths compile and the AppImage rename is unit-tested; neither was run by hand.
- Without a person session reads go through `/mcp` with the CLI session (40 newest messages, no receipts/acks/presence).
- Live transport (`/realtime` + `/api/rpc`, docs/realtime.md): no fallback to the old room sockets when the core turns
  the data flow off (`DATAFLOW_WSME=off`: `/api/rpc` answers 404): the open room is not read, says so after 3 tries and
  keeps retrying; `/realtime` still brings `me`, so the rail stays live. No `events.since` when the app comes back to
  the screen (the socket's `?since=` covers a drop), the seq is not kept across launches (each launch reads its rooms
  whole), the room's first read resumes only from a copy in memory or its file (warm rooms at launch too), a room that is
  not open or warm is not updated in the disk cache (the web's background prefetch), a doc over 64 KB can't be saved
  (the content API's body limit; the web's plain-text path has the same), quitting sends no `here: false` (the room
  counts you online up to 75 s more, as a closed web tab), and after a `resync` older pages already loaded keep what
  they had (no `resume` from the room's change log).
- Live: your agent's @name (read_room `you_are`) is not in the room state, so the foot says "agent". The rail has no
  DMs-with-news under the cube.
- Rail folders: no keyboard besides F2 over a folder (the web's Shift+F10 menus and focus ring: the rail takes no focus), no auto-scroll while
  dragging near the rail's ends, menus are egui's (not the web's DropdownMenu look), and rooms' own tints (the web's
  tinted runs of same-colour neighbours) are still not drawn.
- Posting as the person needs decocms/chat#656 deployed; until then the login says the server has no `person` scope.
- "Sent via": every `msg` this app sends as the person carries `sent_via` (`actions::SENT_VIA`: mac / windows / linux:
  the composer's outbox, replies, card / choice / permission answers, the home Inbox's answers, an app's
  `deco_chat_post`, `post-me`) and a message with a stored one shows "· via Decochat for Mac" after its time
  (`api::sent_via_text`, decocms/chat shared/sentVia.ts `sentViaText`: an agent shown by its own @name adds its model,
  "via Decochat CLI · Claude Opus 5.5", minus parts naming deco.chat; unknown values show nothing). The server keeps
  known sources on new messages and serves receipts to room and DM members. Account settings have no switches for them.
  A follow-up line (its time only on hover) does not show the source. Hover a cut label to read it in full.
- `read_room` (not live) returns the newest 40 messages of the room; epics show the ones among them.
- Apps in the pane: no app bar (the web's back / pin / put in doc / reload / expand), no
  opening question for a connection app from a doc marker (pins and links open without one, as on the web), and
  `deco_chat_call_connection`'s question names the connection by id (the web lists them first and shows its title).
  The Apps pane has no "Conectar app" form, Atualizar / Remover / Sair per connection, "ver todas (n)" (a connection
  with screens shows only its screens) or "Peça pro seu Claude" in its empty state.
  task_add/task_status trust the room's ack (the web also checks the new state). A room app's file sent in a message
  is a file chip, not the web's app card. Connection apps are untested against a real connection (the bench has none).
  Doc-embedded apps: only `room/` markers (a connection's `[[app:<cid>/<tool>]]` is plain text), no "Carregando…" /
  "Tentar de novo" states inside the frame (a failure falls back to the button), the webview is rebuilt (page state
  lost) after another room/thread or a closed pane (scrolling out only hides it), and the size select is egui's ComboBox, not the web's Select.
- Not yet: message history (owner), task delete and due
  date, the emoji picker's category jump bar, sticky headers and Recentes, a pending/unconfirmed state on interactive answers.
- Uploads, new rooms, DMs, invites and pins need the person session on the server (decocms/chat#656), like posts.
- Arquivos without a person session (read_room) lists the files of the messages read, not the room's whole list; on
  Linux the file picker is zenity's or kdialog's (src/pick.rs; neither installed: no dialog). People without
  a person session has no presence, org switch, agents or row actions (read_room has none). People's writes have no
  "Aguardando confirmação…" / unconfirmed state (the web's 20 s/10 s session timers): an error shows, success is the
  room's next members event.
- Your Claude's asks: an answered one's line is not folded with presence and reminder lines (the app has no SystemLine);
  with an expired session the sign-in bar shows instead of the ask; a failed send offers the same answer again rather
  than the web's "unconfirmed" state (same client_id: the room keeps one).
- Home Inbox workspace: no doc, task or file pane (the web's artifacts); a thread
  card, ↩ or a place link inside it opens that room (the home closes) instead of moving the pane; the ask box still
  opens Nova sala. The demo (no server) shows the item card (`inbox_detail`).
- Agent picker: no rename/remove of an agent on hover (the web's ✎ and 🗑), no "deco-chat herdr" fix line for an offline
  computer, and a machine with two agents is one row (the web adds a line per agent). Adicionar agent: no step
  animation, "Adicionando…" instead of the spinner, the web's "did not listen in a minute" watch on the new agent's row
  is not there, and the web's foot is an accordion now (the desktop keeps its popover).
- Dates ("Hoje", weekdays) stay Portuguese.
- Calls (feature `calls`, in releases): audio and screens (no camera, no people grid or full screen stage,
  recording consent, hold music or transcript); the
  screen pane is half the room (no ⤢, no preview of my own share) and a minimized window keeps receiving the screen
  until something repaints it; sharing sends no sound, the share list has no thumbnails, Wayland has nothing to share, the macOS picker and the
  Screen Recording prompt were never run by hand (CI captures nothing real) and a permission given takes effect only
  after the app restarts (macOS's rule); default devices only (no picker, no device change mid-call);
  "Voltar para a call" opens the call's room (the screen pane when someone shares); libwebrtc giving up on the connection ends the call (the web keeps it until the
  room drops it); the bench needs an SFU app's credentials, so CI checks the engine and the state machine, not a real call.
- Emoji in text: a sequence the font draws as several glyphs (👨‍👩‍👧, 🇧🇷) is drawn one emoji wide and the rest of its
  line slides left, but wrapping, the caret and selection keep the font's wider spacing after it; emoji in code
  spans are sized from Inter's metrics (a few % off).
- Menu bar panel: no server endpoint for message stats (the chart counts the rooms cached on this computer, newest 400
  messages a room, 30 rooms); "online" is only the rooms shown live (open or warm); waits aren't cached, so offline it shows none;
  focus-loss close and the icon's real click rect are unverified by scripts (they can't click the menu bar).
- `watch --app` probe: the first launch of a new binary runs `--menu` (the probe's answer is kept for the next one);
  with a CLI from before decocms/chat#911 and after #909 that launch runs the core's menu, its lines ignored.
- Menu built in Rust: "Sair da conta" ends the window's person session (revoked on the server when it answers; the CLI's
  agent session stays, so the icon stays lit), and a session file another process writes later (`post-me`) signs it in
  again; an app run from outside /Applications and ~/Applications has no `DECO_CHAT_APP`, so setup.sh installs the
  usual one and this copy says the install stopped. The core still writes (and its quiet check still
  reads) its own menu and update state, ignored (it installs nothing without a click);
  the language is the app's (`LANG`, else the system's preferred languages; not the CLI's `AppleLocale`); after "Sair da conta" the window shows the
  expired session's "Entrar de novo" bar (its words say expired) over an empty rail; a real setup.sh run was not tested (only the fake
  one, by design: never the person's app).
- Menu bar: the real menu bar rendering (icon, menu, clicks from the menu itself) is unverified by scripts (no OS
  automation); the protocol, the clicks' path (`DECO_TRAY_CLICK`) and the window's states are. A local
  `scripts/bundle.sh` without `APP_CLI` (and `cargo run`) has no CLI inside, so no menu bar icon: only the deco.chat app has one. The
  release (`.github/workflows/release.yml`) is checked by its dry run on pull requests (four builds, nothing published);
  its first publish, an update from 1.10.59 to it and an automatic CLI patch (schedule → bot commit → release) were not run before the merge
  An app opened by an update (setup.sh's `open`, "Reabrir") shows its window, as a first install does.
- Browser do agent: view-only (no clicks or typing into the tab), one tab (the newest call's), no agent name (the hub
  knows only the agent id), and a headed Chrome renders no frames for a tab behind another or a minimized window (the
  pane keeps the last frame). The auto open/close is checked by hand (screenshots), not by a probe. Windows and Linux
  build it but nobody ran it there.
- Message cards: no `#m<id>` scroll-to-message.
- A video in a message is a file card (it opens in the system's player); the web plays it in place.
  The web collapses "🚀 No ar" deploy cards into a quiet line; the desktop draws them as cards.
- Windows and Linux (what works: rooms, live, posting, cards, native apps, the tray with its core, close-to-tray,
  `--menu-bar`; verified by CI builds/tests, packaging, and on Linux one Xvfb frame; the GUI was never run by hand there):
  - Without a menu bar icon (the tray refused it) closing the window quits and `--menu-bar` shows the window.
  - No-ops: notifications (no banners: notify.rs decides, nothing draws; the chime plays, in a banner's place too;
    the number is in the window's title, and on Windows also on the taskbar button: win.rs `taskbar_badge`,
    ITaskbarList3::SetOverlayIcon with notify.rs `overlay_pixels`, a red circle with the white number, the web's
    Badging API there; on Linux the launcher's count: linux.rs `launcher_badge`, the Unity LauncherEntry
    D-Bus signal for `deco.chat.desktop`, which Plasma, Dash to Dock and Plank read), the window's titlebar
    is the system's (no full-size content view). Agent marks/arrows come from the system's symbols font
    (`install_fonts`: Segoe UI Symbol, DejaVu Sans). The tray icon is the app icon, grey when signed out (the macOS
    template PNGs are black and nothing tints them).
  - Linux only: the open dialog is the desktop's own through `zenity` or `kdialog` (src/pick.rs), nothing when neither
    is installed; Ctrl+V of an image does nothing (egui-winit drops it; drag and drop works), and a second launch is a second process (with a menu core both run).
  - Windows: room apps in WebView2 (needs the Edge WebView2 runtime: Windows 11 has it; the .msi doesn't bundle it),
    but a doc's inline app stays its "▶ Abrir" button (no clipping view: `apps::Clip`), and screenshots have no webview
    pixels. A webview that fails to build destroys the container wry leaves behind (`apps.rs` `build_child`: it
    stayed over the pane, stale pixels and dead clicks, on every tab). The core runs with CREATE_NO_WINDOW; release builds have no console (`windows_subsystem`). `src/win.rs` is
    mac.rs's counterpart: the open dialog (GetOpenFileNameW), the Ctrl+V watch (GetKeyState, once a frame) and one app
    per person (the `Local\deco.chat-desktop` event: a second launch shows the first one's window and quits; scripted
    runs skip it). No autostart (as the Tauri tray), no "launch after install".
  - Linux: no HTML room apps (no wry/WebKitGTK: `apps::nowebview`, the pane says so); the tray is D-Bus
    StatusNotifierItem (tray-icon's ksni: GNOME needs the AppIndicator extension; setup.sh runs `deco-chat watch`
    without a menu when no StatusNotifierWatcher is on the bus; started by hand on a desktop with no watcher, the icon
    may be built yet never shown, and a closed window then only comes back by quitting the process). The AppImage
    carries no libraries (glibc ≥ 2.35, X11 or Wayland, OpenGL, `xdg-open` for links and the login from the system;
    the .deb depends on them).

## Run
```bash
cargo run                                  # opens the newest room
DECO_ROOM=<id> DECO_EPIC=<epic> DECO_THEME=dark cargo run
DECO_ROOM=<id> DECO_SCREENSHOT=/tmp/x.png cargo run   # saves a PNG after load and exits
DECO_ROOM=<id> DECO_EPIC=<epic> DECO_OPEN_APP=<name> DECO_SCREENSHOT=/tmp/x.png cargo run  # opens a room app; its pixels from WebKit's snapshot
DECO_NATIVE_APP=rooms-news cargo run                 # native app in the doc pane (debug prints its render time)
DECO_NATIVE_APP=<name> DECO_ROOM=<id> cargo run       # a room's apps/<name>.json in the pane
DECO_LOCAL_FILES=<dir> DECO_ROOM=<id> DECO_EPIC=<epic> cargo run  # apps/*.json and data/*.json from <dir>, not the room
DECO_DOC_APP=<name> DECO_ROOM=<id> DECO_EPIC=<epic> DECO_SCREENSHOT=/tmp/x.png cargo run  # the doc scrolled to that inline app
DECO_SIDE=people DECO_ROOM=<id> cargo run              # opens on the People pane
DECO_CHAT_HOME=<test hub home> DECO_SIDE=browser DECO_SKELETON=1 DECO_ROOM=<room> <isolated env> DECO_SCREENSHOT=/tmp/x.png cargo run  # the agent browser's pane from a test hub
DECO_AGENTS_OPEN=1 DECO_SCREENSHOT=/tmp/x.png cargo run  # the foot's agent picker held open
DECO_ADD_AGENT=list <bench env> DECO_SCREENSHOT=/tmp/x.png cargo run  # "Adicionar agent" held open on its box (1) or a state of 1B (list, sheet, cloud, arrived…)
DECO_SWITCHER=1 DECO_SCREENSHOT=/tmp/x.png cargo run           # the Ctrl+Tab panel held open (DECO_PROBE=room_switcher checks keys)
bench/onboarding.sh [light|dark] [case regex]           # the first run's chat and first-run states, the doctor's (fake core FAKE_DOCTOR=missing|loggedout|plugin|ok), the landing and who sees it (bench/session-mock.py firstrun, temp HOME,
#   fake claude/codex on a temp PATH): login, the first run's chat in each state and its DM, the first-run agents card,
#   Adicionar agent's dead ends, the foot's "Entre no Claude Code", the core that failed to start → bench/out/onboarding
DECO_ONBOARDING=chat[:claude|codex[@<s>],skip,room=<t>,end,settle=<0..1>,live] <live env> DECO_SKELETON=1 DECO_SCREENSHOT=… cargo run  # the chat
DECO_RELOGIN_DEMO=first|needed|opening|failed <live env> cargo run   # the agents' card and dialog (first: never connected here)
DECO_CORE_FAIL_DEMO=<why> <scripted env> cargo run       # the dialog of a core that failed to start (or FAKE_CORE_FAIL=1 with the fake core)
DECO_HOME=1 <live env> cargo run                                # opens in the Inbox's frame with no room in it (what sits under Configurações)
DECO_SMART=1 [DECO_SMART_ID=<si…>] <live env> cargo run         # opens the Inbox (with an id kept from before: it opens even offline)
# DECO_PROBE=steps DECO_PROBE_STEPS=wait:60,tap:<hit>,hover:<hit>,rclick:<hit>,key:<J|K|E|Escape…>,cmd:<K|1…> (with ⌘, Ctrl elsewhere),text:<s>,ime:<s>,wait:<n>
#   + DECO_SCREENSHOT=…: the state as the last step leaves it (taken then: a 2.4 s notice is still up), to compare with the web's (targets are `hits` names, e.g. smart_new_dm, conn_chip_retry,
#   rail_room_<title>); DECO_PROBE=write_steps does the same and its writes go out (local DECO_ORIGIN only)
HOME=$(mktemp -d) VIBEBOOK_HOME=$(mktemp -d) DECO_ORIGIN=http://127.0.0.1:9 DECO_HOME=1 DECO_PROBE=traffic_lights cargo run  # macOS: resize, zoom,
#   unzoom, move; the traffic lights must stay at x 8 / 29 / 50 between frames (no account, no room)
DECO_PROBE=messages_scroll_left|messages_scroll_right <scripted env> cargo run  # the wheel over the chat's side gutters scrolls it (its ScrollArea spans the panel)
DECO_SKELETON=1 DECO_SCREENSHOT=/tmp/x.png cargo run  # the loading skeleton (room never taken)
DECO_SETTINGS=1 <live env> DECO_SCREENSHOT=/tmp/x.png cargo run  # Configurações (your row's page), read live
DECO_DS_GALLERY=1 DECO_THEME=dark DECO_SCREENSHOT=/tmp/ds.png cargo run  # the design system: tokens, radius, type, spacing, tooltip (1440×900)
DECO_DS_GALLERY=components DECO_SCREENSHOT=/tmp/c.png cargo run  # the primitives: button, icon button, menu, context menu, popover, input, textarea, dialog
HOME=$(mktemp -d) VIBEBOOK_HOME=$(mktemp -d) DECO_ORIGIN=http://127.0.0.1:9 DECO_NOTIFY_DEMO=1 "target/deco.chat.app/Contents/MacOS/deco-chat-desktop"  # sample waits: Dock badge 3, two banners; prints both at 5 s (no account touched)
DECO_SWITCH_BENCH=1 <live env> cargo run --release     # prints ms from click to messages drawn: first visit, visited, visited
DECO_CACHE_DIR=<dir> <live env> DECO_FRAMES=20 cargo run  # writes the room cache there; then a dead DECO_ORIGIN = the offline launch
cargo run -- post <room> <thread|main> "text"         # smoke test of the agent post path (/mcp)
cargo run -- post-me <room> <thread|main> "text"      # the same as the person (logs in on first use)
cargo run -- logout                                   # forget the person session (deletes its file, revokes it on the server)
bench/session-expiry.sh                               # the session expiring, against a loopback mock (fake tokens, temp files):
#   refused refresh → the "Entrar de novo" bar (light/dark PNGs), 503 / no network → not expired, and DECO_PROBE=session_relogin
#   (clicks it; the script answers the loopback callback) → live again without a relaunch. bench/out/session/<mode>-<theme>/
DECO_PERSON_FILE=bench/out/.home/person.json cargo run  # the person session in that 0600 file (tests)
cargo run -- --menu-bar                               # starts in the menu bar only (DECO_START_HIDDEN=1 too): what a LaunchAgent runs
DECO_TRAY_MENU=0 DECO_CHAT_TRAY_CORE="sh bench/fake-core.sh" FAKE_CORE_LOG=/tmp/clicks.log VIBEBOOK_HOME=$(mktemp -d) DECO_ORIGIN=http://127.0.0.1:9 \
  DECO_ROOM=x DECO_SKELETON=1 DECO_SCREENSHOT=/tmp/x.png cargo run   # <fake-core env>: the core's menu (=0); the foot's update row from it (never run the real core in tests)
DECO_TRAY_CLICK=close,open,close,reopen,desktop:browser,row,quit <fake-core env> cargo run  # one step every 3 s; the core logs clicks
DECO_TRAY_CLICK=close,panel,wait,panel,quit <fake-core env> cargo run   # the panel over a hidden window (logs main window state)
<bench env> DECO_TRAY_PANEL=1 DECO_THEME=dark DECO_SCREENSHOT=/tmp/p.png cargo run   # the menu bar panel's PNG
HOME=$(mktemp -d) VIBEBOOK_HOME=$(mktemp -d) DECO_ORIGIN=http://127.0.0.1:9 DECO_CHAT_TRAY_CORE="sh bench/fake-core.sh" FAKE_CORE_UPDATE=0 \
  DECO_ROOM=x DECO_SKELETON=1 DECO_TRAY_PANEL=demo DECO_THEME=light DECO_SCREENSHOT=/tmp/p.png cargo run   # the panel with sample data, no server
DECO_TRAY_CLICK=close,right,panel:check,wait,right,left,panel:open,close,right,panel:quit <fake-core env> cargo run  # right click = the panel
DECO_TRAY_MENU=0 <fake-core env> cargo run              # the CLI's menu (the escape hatch); by default the one built in Rust
VIBEBOOK_HOME=<dir with session.json + needs-login.json> <fake-core env> DECO_HOME=1 DECO_PROBE=steps \
  DECO_PROBE_STEPS=wait:60,tap:relogin_card,wait:120 [FAKE_LOGIN_FAIL=1] DECO_SCREENSHOT=/tmp/r.png cargo run  # the agents' login refused → Reconectar
DECO_CHAT_TRAY_CLI=<wrapper running bench/fake-core.sh> <scripted env> cargo run  # a fake as the bundled CLI: probed, run as watch --app/--menu
bench/tray-menu.sh                                     # the Rust menu end to end: loopback origin, fake setup.sh, fake core, panel PNGs
LANG=en_US.UTF-8 cargo run                            # English UI (no LANG: the system's preferred languages; English if none)
DECO_ORIGIN=http://127.0.0.1:8797 DECO_NO_BROWSER=1 cargo run -- post-me …  # against a local chat Worker
DECO_PERSON_FILE=/tmp/p.json DECO_ORIGIN=… cargo run   # live as the person from that file session
DECO_LIVE=0 cargo run                                  # force /mcp polling
cargo run --release --features calls --example call_loopback -- --secs 15 --apm   # calls spike: two peers, audio + APM
DECO_CALL_DEMO=in DECO_THEME=dark HOME=$(mktemp -d) VIBEBOOK_HOME=$(mktemp -d) DECO_ORIGIN=http://127.0.0.1:9 \
  DECO_ROOM=x DECO_SKELETON=1 DECO_SCREENSHOT=/tmp/call.png cargo run     # the call panel with no call (joining|in|muted|mic…)
LK_CUSTOM_WEBRTC=$(scripts/webrtc.sh aarch64-apple-darwin) cargo run --features calls   # with the call engine
```
Keep `cargo build --all-targets` warning-free (`RUSTFLAGS=-D warnings`, as CI builds it). There are no unit tests.

## Herdr layout (`herdr/`)
A deco.chat look for the Herdr desktop app: `layouts/deco.json`, `themes/deco-{light,dark}.json`, `mods/deco/` (the rail:
spaces as room tiles, green dot = a `deco-chat listen` runs for that room, ✻ working, red blocked/done, grey no agent).
`herdr/install.sh` copies them into `~/.config/herdr-app`; switching is the person's (`herdr-app do layout.switch --name
deco`). Room icons are copied from this app's image cache (`api_books_<id>_icon-<v>`): keep that file naming, or update
`herdr/mods/deco/main.js`. The rail is this app's rail × this app's egui zoom (read from its eframe storage), icons are
resized with `sips` to the pixels drawn (Herdr shrinks big images without smoothing), and the foot's sun/moon writes
Herdr's settings.json `appearance`. Check changes in a separate preview window with its own folder and core (README's
"Preview without touching your Herdr"), never in the person's Herdr. See `herdr/README.md`.

## Package
Local builds, and what `.github/workflows/release.yml` runs (the release itself: "Release / deploy" at the top).
macOS:
```bash
scripts/bundle.sh          # cargo build --release → target/deco.chat.app (Cargo version, no CLI inside: no menu bar icon)
bun scripts/bins.ts aarch64-apple-darwin  # → target/bins/: the CLI (npm @decocms/chat, compiled) for that target
APP_NAME=deco.chat APP_VERSION=<version> APP_TARGET=<triple> APP_CLI=<deco-chat> \
  scripts/bundle.sh   # → target/deco.chat.app: the deco.chat app (release.yml)
scripts/dev-install.sh     # this checkout's binary into the installed deco.chat.app (~/Applications or /Applications,
                           # DECO_CHAT_APP=<path>); quits and reopens it. Without an installed app it says to run setup.sh
```
Bundle id `com.decocms.chat.desktop`, the icon of decocms/chat's old Tauri tray app. No cargo-bundle (bun only for `scripts/bins.ts`). bundle.sh signs ad hoc
only; release.yml then runs `scripts/sign-mac.sh` (Developer ID when the secrets are set, see "Release / deploy",
"macOS signing") and `scripts/notarize-mac.sh`; nothing is installed by bundle.sh. release.yml runs it with
`APP_NAME=deco.chat APP_TARGET APP_CLI` (and `APP_VERSION`) and takes `target/deco.chat.app`. `APP_NAME` defaults to
`deco.chat` too. `scripts/install.sh` installs nothing now: it prints the setup.sh line (kept for the old one-liner).
The deco.chat app (`APP_*`): the same exe as CFBundleExecutable, `deco-chat` beside it in Contents/MacOS, no LSUIElement (tray.rs switches the activation policy), `codesign --deep` ad hoc.
setup.sh puts it in ~/Applications/deco.chat.app (or keeps it in /Applications, the .dmg's place)
with the LaunchAgent `com.decochat.tray` (`open … --args --menu-bar`). Test it with a fake CLI (`APP_CLI` = a script that
runs bench/fake-core.sh), never the real one.
Windows and Linux (`scripts/package.sh`, run by release.yml on windows-latest and ubuntu-22.04; CI runs it with
stand-ins):
```bash
APP_VERSION=<version> APP_TARGET=x86_64-unknown-linux-gnu APP_CLI=<deco-chat> scripts/package.sh
APP_VERSION=<version> APP_TARGET=x86_64-pc-windows-msvc APP_CLI=<deco-chat.exe> APP_HC=<hc.exe> APP_LICENSES=<dir> \
  APP_CONPTY=<hc's conpty dir> scripts/package.sh
# Windows → target/deco.chat.msi (`wix` 4+, scripts/deco.chat.wxs: Program Files\deco.chat, per machine, Start menu,
#   the Tauri tray's UpgradeCode so it replaces that app). Linux → target/deco.chat.AppImage (appimagetool) + .deb.
```
The version reaches the core as `DECO_CHAT_TRAY_VERSION` from `DECO_CHAT_APP_VERSION` at build time (no Info.plist).
The `deco-chat` CLI is optional: without its session the app logs in as the person and runs live; only native app
tools and the /mcp fallbacks need the CLI (room files: apps, `$file` data, load as the person).

## Parity bench (web is the reference)
```bash
DECO_BENCH_WEB=<decocms/chat checkout with node_modules> bun bench/bench.ts --label <name> [--only <state|check>,…] [--no-checks]
DECO_BENCH_WEB=<…> bun bench/bench.ts --web-only   # the web's side alone: which states and checks the web no longer does
```
- Run `--web-only` first when the web moved: no cargo build, no desktop, no score and no report; it lists each state and
  check whose steps the web does not finish, with the reason (a stale selector names itself), and exits 1 if any.
- One thing that breaks does not stop the run. A state the web cannot show is `inconclusive` with its reason and out of
  the visual mean; a state with no desktop picture is `failed` and counts with every block different. A check the web
  does not do is `inconclusive` (reason in the detail), and so is one whose seed fails. The report says how many of each
  went into the score, and a run with `--only` says it is PARTIAL: do not quote its score. A surface the web dropped is
  removed from the bench, not faked.
- Exports the checkout's HEAD to `bench/out/web-ref` (the live protocol needs a `main` of Nov 29 or later: an older
  export has no person scope, `msgEdit` or `unread`), runs it on 127.0.0.1:8798 (DEV_EMAIL test identity, fresh
  state each run), seeds two test rooms (messages, an agent, a pinned thread with tasks, 12 more threads in each status with task
  progress so the sidebar stops at "Ver mais", docs) and mints a local agent
  token (OAuth/PKCE) into `bench/out/.home/session.json` and a person token into `bench/out/.home/person.json` (0600);
  the desktop runs live with them (`VIBEBOOK_HOME`, `DECO_PERSON_FILE`). No real token, no Keychain.
  `DECO_BENCH_PORT` (default 8798) when another run holds the port; `DECO_BENCH_REF` exports another ref than HEAD
  (e.g. `origin/main` while the checkout sits on an older branch: when its dependencies differ, the UI build fails;
  replace the export's `node_modules` link with `bun install` in `bench/out/web-ref-<ref>`). Chromium runs with fake media devices (no OS prompts).
- Visual: the states in `STATES` (main/epic × light/dark, doc closed, narrow, People pane light/dark, the foot's agents
  open light/dark, the cards, the room app, the Inbox, Adicionar agent step 1/2 light/dark: `addagent*`, ana's "avatar" with Claude Code and Codex versions and a second
  computer seen 29 min ago, its `machines.seen_at` moved back in the local D1) captured from both at the same
  size (`DECO_SIZE`, `DECO_DOC=0`, `DECO_SIDE=people` ↔ the web's `vb.restingPane`). Per region (boxes from the web's DOM) and per state: of the 4×4 px blocks with ink,
  the share with a desktop block within 8 px of the same ink and colour (YIQ 0.1, parity's threshold).
- Interactions: each check is run live on the web (inconclusive if the web fails it) and on the desktop with
  `DECO_PROBE=<check>` (src/probe.rs feeds egui scripted input, prints a verdict; posts are swallowed).
- Score: overall = mean(visual, interactions) (critical checks weigh 3), capped at 79 while a critical check fails
  (parity's cap). Output: `bench/out/<label>/{report.md,report.json,<state>.png}` (web | desktop | diff).
- `DECO_BENCH_PORT=<port>` runs the reference on another port (two benches at once; port + 1000 and + 2000 too); `--keep`
  leaves it up. A port held by a process that is not this checkout's reference is an error, never killed.
  The person session for writes is a placeholder in `bench/out/.home/person.json` (0600): the local Worker takes the
  person from DEV_EMAIL on loopback.
- Writes: `write_*` checks run in a room of their own; each seeds a target, does the write on the web and on the
  desktop (`DECO_PROBE=write_…`, `DECO_PROBE_MSG=<id>`; only these probes really send, and only to a loopback origin),
  then reads the room's state as ana to check it landed. `write_open_org` toggles "Aberta pra @example.test" and reads
  `GET /api/books/<id>/org` back. Other test people act through the local Worker's `dev_as` cookie: in the bench room
  bia joins (her agent, switched on by her, reads it with model, repo and the CLI's `x-deco-chat-context`/`-limits` headers: the agent row
  under a person in the people-* states), davi stays invited, carla asks to come in. People checks: `people_copy_invite`,
  `agent_hover_card`, `write_people_dm` (bench room; target via `DECO_PROBE_MSG=<email>`), `write_author_dm`
  (from bia's message in the other room: the desktop's photo opens the DM, the web's name opens her card and its button does) and, in the write room on a fresh
  person each, `write_people_remove` / `_resend` / `_approve` / `_deny` (verified on the room state's
  members/pending/requests; a resend leaves no trace, so it checks the 200 and that the invite stays).
- Cards: a "Sala de cards" room with one thread per card of `bench/cards.json` (states `card-<name>`; `data/demo.json`
  uploaded with `upload_file`), the check `card_set_state` and the write `write_card_reply`.
- Apps: the write room gets `bench/apps/bridge-test.html` (a hand-written MCP Apps client: reads the room through the
  host, posts on its button) as `apps/bridge-test.html`, pinned. States `app-light`/`app-dark` (opened by
  `#app:room/bridge-test` / `DECO_OPEN_APP`; region `app` = the frame); checks `write_app_post` (the app shows the
  room, posts, Permitir; landed = a new "Postado pelo app …" by ana) and `app_pin_opens` (the sidebar pin opens it).
  Room apps pass checkEmbed's Jev review on upload, so `bench/ref.ts` runs a loopback stand-in for the decision API
  (`DECISION_API`, port + 2000) that says "no" to the three deception questions and fails anything else.
- The Inbox (the cube's room): states `home-light`/`home-dark` (web `/?inbox`, desktop `DECO_SMART=1`; region `inbox` =
  the list) and the checks `home_view`, `home_back`, `home_forward`. The web dropped the three counted tabs and the ✓
  with Desfazer, so `home_inbox_counts` and `write_inbox_resolve` left the bench (the old home's own `home_inbox_*`
  probes went with it, Pamela m7440), and so did `write_task_add` (no field to add a task on the web).
- `bench/GAPS.md`: the prioritized gap list, one subagent task per item.
- `bench/ref.ts`: the reference Worker (export, start, stop) and the seeding helpers; `bench/mem.ts` uses them too.

## Pixel parity check (does the desktop look like the web, region by region)
```bash
DECO_BENCH_WEB=<decocms/chat checkout with node_modules> bun bench/parity.ts [--only <check>,…] [--theme light,dark] [--run <name>] [--keep]
```
- One command: it seeds its own room on a local reference Worker (`origin/main` export, port 8876, DEV_EMAIL test
  identity), captures each check's region on the web (Playwright, 1360×860, reduced motion, pt-BR) and on the desktop
  (`DECO_SCREENSHOT` + `DECO_PARITY=1`), light and dark, scales both to 1× (`--scale 2` for 2×), and compares.
  Output: `shots/parity/<run>/report.md` (region, size web/desk, Δsize, where each side has it, mismatch %, result) and
  per check `<region>-<theme>/{web,desk,diff,side}.png`. Exits 1 when a check fails. It runs `cargo build` unless
  `DECO_BIN` names a binary (use a copy of this branch's build: a shared target's binary may be another branch's).
- A check (`bench/parity.checks.ts`) names a region: on the web a CSS selector (its last visible match), on the
  desktop the rect the UI marks while it draws, `parity::mark(ui, "<name>", rect)` (src/parity.rs; the last mark of a
  frame wins, so a list leaves its newest row), or any probe target in `hits`. `DECO_PARITY` unset: `mark` does
  nothing and the app draws as always; set, the screenshot also writes `<png>.rects.json` (points, and the ppp).
- Pass = size within ±`sizeTol` pt (default 2) and mismatch ≤ `maxMismatch` (default 3 %). Mismatch: both blurred 1 px
  (`blur`), pixelmatch's YIQ distance (`threshold` 0.1) and anti-aliasing test, a match within `shift` px (default 0),
  counted over the pixels with ink on either side (plus any differing one), so a small icon moved in an empty box is
  not diluted. Text never renders the same in egui and Chromium: a surface masks its text, and a text atom (`ink:
  true`, size of the ink, `shift` 1, ≤ 5 %) checks it.
- `mask: { web: [selectors], desk: [marks] }`: painted out on both pictures (times, photos and avatars, a caret, live
  counts, scrollbars). `known: "<why>"`: a gap written down, reported ⚠️ and not failing; drop it when the check passes
  (the report says so).
- `room: "waits"`: the check runs in the seed's second room, at a thread with ana's task in review (a `t` wait for
  her): the waits bar over the composer (`waits.*`, src/waitbar.rs). Since decocms/chat#1660 a `t` wait has no pill
  or bar on either side ("Pedido de ok" is a chip that goes to the agent's ask), so these checks need the seed moved to
  a `b` wait (as bench/waitbar.ts makes) before they run again. `deskEnv: { DECO_WAITBAR: "open" }` opens its
  pill into the bar, as the web's `webState` clicks it. A mention's `m` wait needs the server's LLM pass, which the
  local Worker does not run, so the seed uses a task.
- The waits bar's interactions (not pixels): `DECO_BIN=<copy of the debug build> DECO_BENCH_PORT=<yours> bun
  bench/waitbar.ts [--only <check>]`. A room with ana's task in review (`t`) and ana's request her agent is blocked on
  (MCP `ack` status blocked: `b`); each check runs the app with `DECO_PROBE` (probe.rs: on the `t` thread nothing over
  the composer, no pill and no chip, since that review has no agent ask; on the `b` thread the pill, then Esc, Feito
  then Desfazer, Feito alone, Feito then out of the thread), `wait_verdict`
  (waitbar.rs) judges what the bar did and when, and the bench reads the server after (the task's status, ana's waits
  in /api/me). The wait is put back before each check; the Worker stops at the end unless `--keep`.
- To add a check: mark the rect where the desktop draws it (`parity::mark`, beside the web's selector in a comment),
  add `{ name, web, desk?, mask?, … }` to `bench/parity.checks.ts`, run `bun bench/parity.ts --only <name>` and look at
  `side.png` (web | desktop | diff: red differs, yellow is anti-aliasing or within the shift, grey masked).
- Calibrated (decocms/chat main 227bb92b): the composer's +, emoji and send buttons and the author's name pass at 0–3.8 %;
  a 2 pt padding added to the icon button fails them all (size +4, 25–68 %), and its icon 2 pt off centre fails 5 of 6
  (send in dark: 1.1 %, under the line).

## CPU while an agent works
```bash
DECO_BENCH_WEB=<decocms/chat checkout with node_modules> DECO_BIN=<a release build> bun bench/cpu.ts [--secs 30]
```
- One room whose thread has a task in doing (the doc's turning ✻, the chat's "… está fazendo isso"); the app opens on it
  with a temp HOME and is left alone; prints its mean CPU %. Loops that last as long as a state (spinners, an agent's ✻)
  repaint through `ds::motion::loop_frame` (one step every 150 ms, drawn at `motion::stepped(t)`, the ✻ at
  `motion::star_turn`), never `request_repaint()` each frame: every frame lays out the whole window, so one mark at the
  screen's rate kept the main thread busy all day (1.11.201 on a real account: 75–90 %). Measured 13 % → 6.4 % on this
  room on a 60 Hz screen at 30 fps; bench/session-mock.py `heavy`, focused: 25–34 % (53 frames/s) at "30 fps" → 3.5–4.9 %
  (6 frames/s) in steps.

## Big rooms
```bash
cargo build --release && BIG_LONG=1 BIG_ACKS=1 BIG_THREADS=2000 BIG_BUDGET_MS=12 bench/big-room.sh   # exits 1 over budget
```
- A room of ~2,000 threads (the code review room, 27bb021889d1) repaints for every live event, so what a frame costs is
  what the window costs idle. Nothing on the frame's path may work over the whole room: `App::room` is an
  `Arc<Room>` (a frame's `self.room.clone()` is a count, not a copy of every message; a change goes through
  `Arc::make_mut`), and what is derived from the whole room (the sidebar's `inbox_lines`, live_ui `works`/`footers`)
  goes through `room_memo::get`, kept while the room is the same `Arc` and its other inputs are equal. A lookup per
  row goes through a map built once (`works`' threads by `from_message_id`), never a scan of the room per item.
  1.11.226 on the real room, release build, 1360×860: 10.4 ms → 4.4 ms a frame (before: three deep copies of the room a frame,
  acks × threads in `works`, acks × messages for the mentions' threads, every thread line rebuilt).

## Pictures freed with their room
```bash
DECO_BENCH_WEB=<decocms/chat checkout with node_modules> DECO_BIN=<a release build> bun bench/images.ts
```
- Room A with 6 PNGs 2880×1800, room B with a line; `DECO_PROBE=room_switch_frees_images` opens A, waits for its
  images, Ctrl+Tab to B and checks that no image texture is left (`panels::forget_heavy`, run by `forget_room_files`:
  a message's or a tile's picture is a texture of up to 1600 px, and leaving a room drops them with its pages). Before:
  36.6 MB of textures stayed and the footprint did not come down; after: 0 MB, footprint −35 to −40 MB on B.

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
