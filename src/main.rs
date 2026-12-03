// Windows release builds open no console window (the Tauri tray did the same); debug builds keep it for the logs.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod actions;
mod agents;
mod api;
mod apps;
mod avatar;
mod board;
mod chart;
mod cube;
mod composer;
mod doc_edit;
mod ds;
mod emoji;
mod folders;
mod i18n;
mod icons;
mod inbox;
mod jobs;
mod jump;
mod update;
mod selfupdate;
#[cfg(target_os = "macos")]
#[cfg_attr(test, allow(dead_code))] // notify.rs leaves its outputs out of tests
mod mac;
#[cfg(windows)]
mod win;
// The open dialog and the paste watch, one name on both systems that have them (composer.rs).
#[cfg(target_os = "macos")]
use mac as os;
#[cfg(windows)]
use win as os;
mod live;
mod login;
mod live_ui;
mod md;
mod native_app;
mod notify;
mod palette;
mod blur;
mod bridge;
mod switcher;
mod panel;
mod panels;
mod people;
mod person;
mod probe;
mod rail;
mod rooms;
mod skeleton;
mod theme;
mod tray;

use api::{Client, Epic, Message, Room, RoomRef, display_text, split_from};
use chrono::{DateTime, Local};
use egui::{
    Align, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Key,
    Layout, Margin, RichText, Sense, Stroke, Vec2, pos2, vec2,
};
use ds::radius;
use ds::tooltip::{DsTooltip, Side, Tip};
use icons::Icon;
use md::{bold, semibold};
use native_app::NativeApp;
use person::Person;
use probe::{Hits, Probe};
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use theme::{DARK, LIGHT, Palette};

// ---- network: one worker thread, one bounded poller ----

enum Cmd {
    Inbox,
    Room(String),
    /// `files`: ids of files the composer uploaded first.
    Post { room: String, thread: String, text: String, files: Vec<String> },
    /// A room app (conn None) or a connection's MCP app: its HTML and tool.
    App { room: String, name: String, conn: Option<String> },
    /// A room app for the doc (`[[app:room/<name>]]` with no `.json`): its HTML and tool, or why not.
    DocWeb { room: String, name: String },
    /// Key: None = the native pane's app, Some(name) = the doc's inline app `name`.
    Tool(native_app::Call, Option<String>),
    /// A room's `apps/<name>.json` spec.
    Spec { room: String, name: String, key: Option<String> },
    /// A `$file` state (`data/<name>.json`).
    File { room: String, file: String, key: Option<String> },
    /// Live only: the open room's page of `thread` before message `before` (scrolled to the top).
    Older { thread: String, before: Option<i64> },
    /// Live only: the thread on screen (the server reads it for you).
    Thread(String),
    /// A room command as the person (`{"t": …}`: doc, doc.versions, decision.del, reminder.*): over the live
    /// socket, else a one-off socket.
    RoomCmd { room: String, cmd: serde_json::Value },
    /// A task write through /mcp (set_task_status, add_task, update_thread): only with no person session.
    Write { room: String, tool: &'static str, args: serde_json::Value },
    /// The "Entrar" button: log the person in (browser), then go live without a relaunch.
    Login,
    /// Live only: keep these rooms' sockets warm (peeks), newest first.
    Warm(Vec<String>),
    /// Live only: read /api/me again (the window came forward: the rail may have changed elsewhere, e.g. reordered).
    Me,
    /// Live only: the home opened (read its Inbox now and on each change) or closed.
    Home(bool),
}

enum Ev {
    Me(String),
    /// Your full name (/api/me).
    Name(String),
    Inbox(Vec<RoomRef>),
    /// The home sidebar's DMs (live.rs `Out::Dms`): your own DM's id, the ones you have talked in.
    Dms(String, Vec<(RoomRef, String)>),
    Room(Room),
    Posted(String),
    App { name: String, html: String, tool: serde_json::Value },
    DocWeb { room: String, name: String, r: Result<(String, serde_json::Value), String> },
    Tool(native_app::Call, Option<String>, Result<serde_json::Value, String>),
    Spec { name: String, key: Option<String>, r: Result<serde_json::Value, String> },
    File { key: Option<String>, r: Result<String, String> },
    Error(String),
    /// A command the live room took (its method).
    Done(String),
    /// A room's agents changed ("*" = any): People reads them again.
    Agents(String),
    /// Reading live as the person (true) or polling /mcp as the agent (false).
    Live(bool),
    /// The live channel is up (true) or can't connect (false: offline).
    Online(bool),
    /// The person's session can't be renewed (true) or is back after "Entrar de novo" (false).
    Expired(bool),
    /// "Entrar de novo" did not log in (why).
    LoginFailed(String),
    /// What waits on you in all rooms (/api/me waits): the cube's red number is how many.
    Waiting(Vec<api::Wait>),
    /// Something in a room you don't have open is for you (`/ws-me` alert): notify.rs.
    Alert { book: String, title: String },
    /// The home's Inbox (`GET /api/inbox` as the person), and why it could not be read.
    HomeInbox(inbox::InboxResult),
    HomeInboxFailed(String),
    /// Who you can DM at once (/api/me people + friends): the new-message search.
    Contacts(Vec<(String, String)>),
    /// Your folders on the rail (/api/me `folders`), just before its rooms (`Inbox`).
    Folders(Vec<rail::Folder>),
}

fn spawn_worker(ctx: egui::Context) -> (Sender<Cmd>, Receiver<Ev>) {
    let (cmd_tx, cmd_rx) = channel::<Cmd>();
    let (ev_tx, ev_rx) = channel::<Ev>();
    let poll_tx = cmd_tx.clone();
    std::thread::spawn(move || {
        let send = |e: Ev| {
            let _ = ev_tx.send(e);
            ctx.request_repaint();
        };
        // The CLI session is optional: without it the app logs in as the person and reads live; only the /mcp
        // paths (polling, room apps' files, tools) need it, and they say so.
        let client = Arc::new(Client::from_cli_session().unwrap_or_else(|_| Client::without_session()));
        if !client.email.is_empty() {
            send(Ev::Me(client.email.clone()));
        }
        let origin = person_origin(&client.origin);
        // Room apps, their files and tools go over /mcp and take seconds: they get their own thread, so a room with
        // doc apps no longer holds up the next room's open behind its fetches (~5 s seen on Windows).
        let (fetch_tx, fetch_rx) = channel::<Cmd>();
        {
            let (client, origin, ev_tx, ctx) = (client.clone(), origin.clone(), ev_tx.clone(), ctx.clone());
            std::thread::spawn(move || {
                for cmd in fetch_rx {
                    let r = match cmd {
                        Cmd::App { room, name, conn } => apps::fetch_app(&client, &origin, &room, conn.as_deref(), &name).map(|(html, tool)| Ev::App { name, html, tool }),
                        Cmd::DocWeb { room, name } => {
                            let r = apps::fetch_app(&client, &origin, &room, None, &name).map_err(|e| format!("{e:#}"));
                            Ok(Ev::DocWeb { room, name, r })
                        }
                        Cmd::Tool(c, key) => {
                            let r = client.call(&c.name, c.args.clone()).map_err(|e| format!("{e:#}"));
                            Ok(Ev::Tool(c, key, r))
                        }
                        Cmd::Spec { room, name, key } => {
                            let r = room_file(&client, &origin, &room, &format!("apps/{name}.json"))
                                .and_then(|t| Ok(serde_json::from_str(&t)?))
                                .map_err(|e| format!("{e:#}"));
                            Ok(Ev::Spec { name, key, r })
                        }
                        Cmd::File { room, file, key } => {
                            let r = room_file(&client, &origin, &room, &file).map_err(|e| format!("{e:#}"));
                            Ok(Ev::File { key, r })
                        }
                        Cmd::Write { room, tool, args } => client.call(tool, args).map(|_| Ev::Posted(room)),
                        _ => continue, // only the fetches come here
                    };
                    let _ = ev_tx.send(r.unwrap_or_else(|e| Ev::Error(format!("{e:#}"))));
                    ctx.request_repaint();
                }
            });
        }
        // With a person session the open room and the rail come live over the sockets (src/live.rs); else /mcp polls.
        let start_live = |p: Person| {
            let (tx, ctx) = (ev_tx.clone(), ctx.clone());
            live::spawn(p, move |o| {
                let _ = tx.send(match o {
                    live::Out::Me(e) => Ev::Me(e),
                    live::Out::Name(n) => Ev::Name(n),
                    live::Out::Room(r) => Ev::Room(r),
                    live::Out::Rooms(r) => Ev::Inbox(r),
                    live::Out::Dms { own, talked } => Ev::Dms(own, talked),
                    live::Out::Folders(f) => Ev::Folders(f),
                    live::Out::Error(e) => Ev::Error(e),
                    live::Out::Done(m) => Ev::Done(m),
                    live::Out::Agents(b) => Ev::Agents(b),
                    live::Out::Online(on) => Ev::Online(on),
                    live::Out::Expired(on) => Ev::Expired(on),
                    live::Out::Waiting(w) => Ev::Waiting(w),
                    live::Out::Alert { book, title } => Ev::Alert { book, title },
                    live::Out::HomeInbox(Ok(r)) => Ev::HomeInbox(r),
                    live::Out::HomeInbox(Err(e)) => Ev::HomeInboxFailed(e),
                    live::Out::Contacts(c) => Ev::Contacts(c),
                });
                ctx.request_repaint();
            })
        };
        let mut live = live_person(&origin).map(start_live);
        send(Ev::Live(live.is_some()));
        for cmd in cmd_rx {
            let r = match (cmd, &live) {
                (Cmd::Inbox, Some(_)) => continue,
                (Cmd::Inbox, None) if client.email.is_empty() => continue,
                (Cmd::Room(id), Some(l)) => {
                    l.open(&id);
                    continue;
                }
                (Cmd::Older { thread, before }, l) => {
                    if let Some(l) = l {
                        l.older(&thread, before);
                    }
                    continue;
                }
                (Cmd::Thread(t), l) => {
                    if let Some(l) = l {
                        l.thread(&t);
                    }
                    continue;
                }
                // live: every write (posts too) goes on the room socket, as the web's
                (Cmd::Post { thread, text, files, .. }, Some(l)) => {
                    l.send(json!({"t": "msg", "thread": thread, "text": text, "files": files, "client_id": actions::client_id()}));
                    continue;
                }
                (Cmd::RoomCmd { cmd, .. }, Some(l)) => {
                    l.send(cmd);
                    continue;
                }
                (Cmd::Warm(ids), l) => {
                    if let Some(l) = l {
                        l.warm(ids);
                    }
                    continue;
                }
                (Cmd::Me, l) => {
                    if let Some(l) = l {
                        l.me();
                    }
                    continue;
                }
                (Cmd::Home(open), l) => {
                    if let Some(l) = l {
                        l.home(open);
                    }
                    continue;
                }
                (cmd @ (Cmd::App { .. } | Cmd::DocWeb { .. } | Cmd::Tool(..) | Cmd::Spec { .. } | Cmd::File { .. } | Cmd::Write { .. }), _) => {
                    let _ = fetch_tx.send(cmd);
                    continue;
                }
                (cmd, _) => cmd,
            };
            let r = match r {
                Cmd::Inbox => client
                    .call("inbox", json!({}))
                    .and_then(|v| Ok(serde_json::from_value(v["rooms"].clone())?))
                    .map(Ev::Inbox),
                Cmd::Room(id) => client
                    .call("read_room", json!({"room_id": id, "all": true}))
                    .and_then(|v| Ok(serde_json::from_value(v)?))
                    .map(Ev::Room),
                // Posts go as the person (room decision); the first one opens the login in the browser.
                // ponytail: login blocks this thread (up to 5 min); move it off when reads must keep flowing.
                Cmd::Post { room, thread, text, files } => {
                    let r = post_as_person(&origin, &room, &thread, &text, &files).map(|_| Ev::Posted(room));
                    // that post may have logged the person in: go live now
                    if r.is_ok() && live.is_none() {
                        live = live_person(&origin).map(start_live);
                        send(Ev::Live(live.is_some()));
                    }
                    r
                }
                // live with an expired session ("Entrar de novo"): the login on a thread of its own (it waits up to 5 min
                // on the browser); the live worker sees the new session and connects again (person::Store::install)
                Cmd::Login if live.is_some() => {
                    let (origin, tx, ctx) = (origin.clone(), ev_tx.clone(), ctx.clone());
                    std::thread::spawn(move || {
                        let _ = tx.send(match Person::login(&origin) {
                            Ok(_) => Ev::Expired(false),
                            Err(e) => Ev::LoginFailed(format!("{e:#}")),
                        });
                        ctx.request_repaint();
                    });
                    continue;
                }
                Cmd::Login => Person::login(&origin).map(|p| {
                    live = Some(start_live(p));
                    Ev::Live(true)
                }),
                // ponytail: not live, the command opens its own socket on this thread (up to 15 s)
                Cmd::RoomCmd { room, cmd } => person::with(&origin, |p| p.command(&room, "main", cmd)).map(|_| Ev::Posted(room)),
                // handled above (the fetches on their own thread)
                Cmd::Older { .. } | Cmd::Thread(_) | Cmd::Warm(_) | Cmd::Me | Cmd::Home(_) => continue,
                Cmd::App { .. } | Cmd::DocWeb { .. } | Cmd::Tool(..) | Cmd::Spec { .. } | Cmd::File { .. } | Cmd::Write { .. } => continue,
            };
            send(r.unwrap_or_else(|e| Ev::Error(format!("{e:#}"))));
        }
    });
    // ponytail: inbox poll every 15 s (4 calls/min, flat); upgrade to the wss hub
    // (`/mcp?wire=jsonrpc`) when instant delivery matters.
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_secs(15));
            if poll_tx.send(Cmd::Inbox).is_err() {
                break;
            }
            #[cfg(target_os = "macos")]
            mac::release_free_memory();
        }
    });
    (cmd_tx, ev_rx)
}

/// A room file for a native app; `DECO_LOCAL_FILES=<dir>` reads `<dir>/<file>` instead (spec work before upload).
fn room_file(c: &Client, origin: &str, room: &str, file: &str) -> anyhow::Result<String> {
    match std::env::var_os("DECO_LOCAL_FILES") {
        Some(dir) => Ok(std::fs::read_to_string(std::path::Path::new(&dir).join(file))?),
        None => apps::room_text(c, origin, room, file, native_app::MAX_FILE),
    }
}

/// The server the person token belongs to: `DECO_ORIGIN` (local dev) or the CLI session's.
fn person_origin(cli: &str) -> String {
    std::env::var("DECO_ORIGIN").unwrap_or_else(|_| cli.to_string()).trim_end_matches('/').to_string()
}

/// The person's session is shared with uploads and the other writes (person::with); a refused refresh logs in again.
fn post_as_person(origin: &str, room: &str, thread: &str, text: &str, files: &[String]) -> anyhow::Result<()> {
    person::with(origin, |p| p.post(room, thread, text, files))
}

/// The person session that makes the app live. A normal launch reads its session file; scripted runs (the
/// bench, screenshots, probes) only use `DECO_PERSON_FILE`, else they stay on /mcp. `DECO_LIVE=0` forces /mcp.
fn live_person(origin: &str) -> Option<Person> {
    let file = std::env::var_os("DECO_PERSON_FILE").is_some();
    if std::env::var("DECO_LIVE").as_deref() == Ok("0") || !(file || cache_on()) {
        return None;
    }
    Person::load(origin)
}

// ---- app state ----

const CACHE_KEY: &str = "cache";
/// eframe storage: the thread last open per room (`App::room_views`).
const ROOM_VIEWS_KEY: &str = "room_views";

/// What the next launch draws before the network answers: the rail and which room was open, for the account they
/// belong to (the rooms themselves are in rooms.rs's disk cache).
#[derive(serde::Serialize, serde::Deserialize, Default)]
#[serde(default)]
struct Cache {
    me: String,
    rooms: Vec<RoomRef>,
    room_id: Option<String>,
    /// Your full name (/api/me), for the sidebar foot.
    name: String,
    /// Your folders on the rail (/api/me); the rooms carry which one they are in.
    folders: Vec<rail::Folder>,
}

const THEME_KEY: &str = "theme";

/// "auto" (the system's), "light" or "dark": the web's Tema (Settings → Dispositivo).
fn set_theme(ctx: &egui::Context, theme: &str) {
    ctx.set_theme(match theme {
        "light" => egui::ThemePreference::Light,
        "dark" => egui::ThemePreference::Dark,
        _ => egui::ThemePreference::System,
    });
}

/// Not for the bench or scripted runs: their test rooms must not replace the person's.
fn cache_on() -> bool {
    ["VIBEBOOK_HOME", "DECO_PROBE", "DECO_SCREENSHOT", "DECO_ORIGIN", "DECO_INBOX_DEMO"].iter().all(|k| std::env::var_os(k).is_none())
}

#[derive(Clone, PartialEq, Debug)]
enum View {
    Main,
    Epic(String),
}

/// The view of a thread id ("main" is the main room).
fn view_of(thread: String) -> View {
    if thread == "main" { View::Main } else { View::Epic(thread) }
}

struct App {
    tx: Sender<Cmd>,
    rx: Receiver<Ev>,
    me: String,
    /// Your full name (/api/me); the email until it is known.
    my_name: String,
    /// Reading live as the person. A normal launch without it shows only the login screen (login.rs).
    live: bool,
    login: login::State,
    /// The rail's rooms, in its order (a folder's rooms where the folder is: rail.rs `flat`).
    rooms: Vec<RoomRef>,
    /// The home sidebar's DMs (live): your own DM's id ("Você"), and the ones you have talked in, newest first, each
    /// titled with the other person's name, with their email.
    own_dm: String,
    dms: Vec<(RoomRef, String)>,
    /// Your folders on the rail (/api/me `folders`).
    folders: Vec<rail::Folder>,
    /// The rail's folders on screen: open ones, a drag, a change not yet saved (folders.rs).
    rail_ui: folders::RailUi,
    room_id: Option<String>,
    room: Option<Room>,
    /// Every visited room (memory LRU + disk), drawn on the click's frame while the socket refreshes it (rooms.rs).
    cache: rooms::Rooms,
    /// The live channel can't connect (no network): the foot says "Offline" and the rest is the cache.
    offline: bool,
    /// The person's session can't be renewed (person::expired): the composer's bar offers "Entrar de novo", the rest
    /// is the cache. Not the network (`offline`).
    expired: bool,
    /// The text of the message on its way (`sending`): back in the composer if the session expires before it lands.
    unsent: Option<String>,
    /// What waits on you in all rooms (live): the red number on the rail's cube.
    waiting: u32,
    /// Those waits (/api/me): the menu bar panel's "Esperando você".
    waits: Vec<api::Wait>,
    /// Who you can DM at once, from all your rooms and connections (/api/me): the new-message search.
    contacts: Vec<(String, String)>,
    /// The rail cube's turn (while an agent works in one of your rooms).
    spin: cube::Spin,
    /// The Tema control's choice ("auto", "light", "dark"), kept in eframe storage.
    theme: String,
    view: View,
    draft: String,
    search: String,
    show_doc: bool,
    error: Option<String>,
    sending: bool,
    screenshot: Option<(String, Instant)>,
    /// The room app open over the doc pane; its webview lives only while this is Some.
    app: Option<OpenApp>,
    /// `DECO_OPEN_APP=<name>`: open that room app once the room loads (screenshot hook).
    auto_app: Option<String>,
    /// A native app (JSON spec drawn by egui) in the doc pane; exclusive with `app`.
    native: Option<NativeApp>,
    /// (frames, total) of the native app's render time; printed once at 100 frames.
    bench: (u32, Duration),
    /// The doc's inline apps (`[[app:room/<name>]]` with an `apps/<name>.json`), by name, for the open room.
    doc_apps: HashMap<String, DocApp>,
    /// Message cards by message id, with the card they were built from (a rewritten card starts over): each keeps
    /// this viewer's own state (inputs, setState), like the web's CardView. Key `m:<id>` for their `$file` read.
    cards: HashMap<i64, (serde_json::Value, NativeApp)>,
    /// Other rooms' cards and doc apps, kept while you're away so going back draws them at once (no rebuild, no reload).
    // ponytail: unbounded (one entry per visited room this run); cap with the room LRU if it ever matters.
    stash: HashMap<String, (HashMap<String, DocApp>, HashMap<i64, (serde_json::Value, NativeApp)>)>,
    /// (frames, total) of the doc pane's render time once its apps are loaded.
    doc_bench: (u32, Duration),
    /// Where back goes: (room, view) before each navigation. Back = ⌘[, the mouse back button, a two-finger swipe right.
    history: Vec<(String, View)>,
    /// Where forward goes: what back left (⌘], the mouse forward button, a two-finger swipe left); any new navigation
    /// clears it, as a browser does.
    forward: Vec<(String, View)>,
    /// A message to bring into view and highlight (a clicked banner, a `#m<id>` link, a quote), and the search for it.
    jump: Option<jump::Jump>,
    /// The row highlighted after a jump (jump.rs Flash: in, hold, out).
    flash: Option<jump::Flash>,
    /// The message list's first message and its offset last frame: older pages come in above without moving you.
    anchor: Option<jump::Anchor>,
    /// The thread you just started from a main-room message: its origin card offers "Desfazer" for 5 s.
    pub(crate) started: Option<jump::Started>,
    /// A "Desfazer" sent: once the room takes the `epic.del` (in a few seconds, with no error first), back to main on
    /// this message.
    undo_to: Option<(i64, Instant)>,
    /// The chat's notice over the composer ("Buscando a mensagem…"), until when.
    notice: Option<(String, Instant)>,
    /// The thread last open in each room ("main" or an epic id), as the web's: a room opens where you left it.
    room_views: HashMap<String, String>,
    /// A room just opened: its message list goes to the bottom once drawn.
    to_bottom: bool,
    /// Horizontal travel of the current trackpad scroll gesture (NaN once it turned vertical).
    swipe: f32,
    /// The doc pane's width, dragged by its left edge; kept while the app runs (the web keeps it per browser).
    doc_w: f32,
    /// (pointer x, width) when the drag started: the edge follows the pointer, as on the web.
    resize_from: Option<(f32, f32)>,
    /// Message list scroll offset, for the bench's scroll check.
    msg_scroll: f32,
    /// The list was scrolled up since this room/thread opened: the "Carregando…" line may load (live_ui::wants_older).
    older_armed: bool,
    /// An offset for the message list's next pass (older messages came in above: the place you read, kept).
    msg_offset: Option<f32>,
    /// The message list's content height last frame (V1: a short conversation is padded down to the composer).
    msg_content_h: f32,
    /// Named rects of this frame (bench targets) and the bench's input script, when DECO_PROBE is set.
    hits: Hits,
    probe: Option<Probe>,
    frames_loaded: u32,
    /// `DECO_SWITCH_BENCH=1`: the room switch being timed (room, clicked at), the step, and when the next one is due.
    switch: Option<(String, Instant)>,
    switch_step: u8,
    switch_due: Option<Instant>,
    /// The doc's "nova task" field.
    new_task: String,
    /// The message whose hover toolbar is up, and the toolbar's rect (the pointer may move onto it, above the row).
    toolbar: Option<(i64, egui::Rect)>,
    /// The sidebar's thread filter: "mine", "open" or "done".
    filter: &'static str,
    /// DECO_FRAMES: the UI's time per frame.
    frame_times: Vec<Duration>,
    born: Instant,
    /// The thread bar's search, unfolded from its icon in a narrow window.
    search_open: bool,
    /// Room writes in flight and their UI state (reply, edit, popups, confirms): src/actions.rs.
    acts: actions::Acts,
    /// The composer's files, suggestions, emoji picker and per-thread drafts (composer.rs).
    comp: composer::Composer,
    /// Home, ⌘K, the right pane's panels, the dialogs and their background jobs (panels.rs, palette.rs).
    nav: panels::Nav,
    /// The doc bar's editing, versions and expand (doc_edit.rs); the Decisões and Lembretes panes (board.rs).
    doc: doc_edit::DocEdit,
    board: board::Board,
    /// Ctrl+Tab's room switcher (switcher.rs).
    switcher: switcher::Switcher,
    /// The foot's agent picker (agents.rs).
    picker: agents::Picker,
    /// The Dock badge, banners and sound (notify.rs).
    notify: notify::Notifier,
    /// The menu bar icon and its core (tray.rs), None when no core runs.
    tray: Option<tray::Tray>,
    /// Started from the menu bar (`--menu-bar`): the window is hidden from the first frames.
    start_hidden: bool,
    /// DECO_TRAY_CLICK (tray_test): steps done, and a click on the update row to inject.
    tray_steps: usize,
    tray_row_click: bool,
    /// This app's own update (selfupdate.rs): None when off (the deco.chat app, `cargo run`, scripted runs).
    selfupdate: Option<selfupdate::Updater>,
    /// The menu bar icon's panel (panel.rs): a left click on the icon.
    panel: panel::Panel,
    /// The home's Inbox: the last /api/inbox, its tab, the open item, ✓'s Undo window (inbox.rs, drawn in panels.rs).
    inbox: inbox::Inbox,
    /// Whether the live worker was last told the home is open (it reads the Inbox while it is).
    home_told: bool,
}

enum DocApp {
    Loading,
    /// No `apps/<name>.json` and its `apps/<name>.html` failed to embed: the line stays a button that opens it.
    Missing,
    App(NativeApp),
    /// `apps/<name>.html` embedded in the doc (web DocumentApp), with its HTML to rebuild it after a teardown.
    Web(Box<OpenApp>, String),
}

impl DocApp {
    /// Out of sight (another room, the pane closed): its webview goes, the HTML stays for the next time it shows.
    fn park(self) -> Self {
        match self {
            DocApp::Web(a, html) if a.view.is_some() => {
                let tool = a.tool.clone();
                DocApp::Web(Box::new(OpenApp::new(None, &a.name).inline(html.clone(), tool)), html)
            }
            d => d,
        }
    }
}

/// The pane's app or a doc's inline one, by its opening (generation).
fn web_app<'a>(pane: &'a mut Option<OpenApp>, docs: &'a mut HashMap<String, DocApp>, g: u64) -> Option<&'a mut OpenApp> {
    pane.as_mut().filter(|a| a.generation == g).or_else(|| {
        docs.values_mut().find_map(|d| match d {
            DocApp::Web(a, _) if a.generation == g => Some(&mut **a),
            _ => None,
        })
    })
}

const DOC_MIN: f32 = 260.0;
const DOC_DEFAULT: f32 = 380.0;
const CHAT_MIN: f32 = 320.0;

struct OpenApp {
    name: String,
    html: Option<String>,
    /// The host context's `toolInfo.tool` (fetch_app).
    tool: serde_json::Value,
    view: Option<apps::WebView>,
    rect: egui::Rect,
    since: Instant,
    /// The MCP Apps host (bridge.rs) and the sender its webview's IPC writes to (taken when the view is built).
    bridge: bridge::Bridge,
    ipc: Option<Sender<String>>,
    /// Which opening this is: answers of an app closed since are dropped (Job::App).
    generation: u64,
    /// DECO_SCREENSHOT: the webview's own pixels (apps::snapshot), pasted into egui's screenshot.
    snap: Option<Arc<std::sync::Mutex<Option<Vec<u8>>>>>,
    /// DECO_PROBE: the page's state (`bench/apps/bridge-test.html`), read every ~20 frames.
    page: serde_json::Value,
    page_eval: Option<Arc<std::sync::Mutex<Option<String>>>>,
    /// DECO_PROBE=write_app_post: the page's post button was pressed.
    poked: bool,
    /// In the doc (web DocumentApp, displayMode inline) rather than the pane.
    inline: bool,
    /// The part of `rect` on screen (NOTHING: hidden); a doc app's clipping view, dropped after `view`.
    visible: egui::Rect,
    clip: Option<apps::Clip>,
    /// The frame that last laid it out in the doc: one that wasn't is torn down (App::sweep_doc_apps).
    shown: u64,
}

impl OpenApp {
    fn new(conn: Option<String>, name: &str) -> Self {
        static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let (bridge, ipc) = bridge::Bridge::new(conn, name.into());
        OpenApp {
            name: name.into(),
            html: None,
            tool: serde_json::Value::Null,
            view: None,
            rect: egui::Rect::NOTHING,
            since: Instant::now(),
            bridge,
            ipc: Some(ipc),
            generation: GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            snap: None,
            page: serde_json::Value::Null,
            page_eval: None,
            poked: false,
            inline: false,
            visible: egui::Rect::NOTHING,
            clip: None,
            shown: 0,
        }
    }

    fn inline(mut self, html: String, tool: serde_json::Value) -> Self {
        (self.html, self.tool, self.inline) = (Some(html), tool, true);
        self
    }
}

impl App {
    fn new(cc: &eframe::CreationContext) -> Self {
        install_fonts(&cc.egui_ctx);
        emoji::install(&cc.egui_ctx);
        #[cfg(windows)]
        win::on_wake(cc.egui_ctx.clone());
        let (tx, rx) = spawn_worker(cc.egui_ctx.clone());
        tx.send(Cmd::Inbox).ok();
        // The last rail and room, drawn on the first frame while the network refreshes them (herdr's snapshot).
        let cache: Cache = cc.storage.filter(|_| cache_on()).and_then(|s| eframe::get_value(s, CACHE_KEY)).unwrap_or_default();
        let saved = cc.storage.filter(|_| cache_on()).and_then(|s| s.get_string(THEME_KEY)).unwrap_or_else(|| "auto".into());
        let theme = std::env::var("DECO_THEME").ok().filter(|t| t == "light" || t == "dark").unwrap_or(saved);
        set_theme(&cc.egui_ctx, &theme);
        let room_id = std::env::var("DECO_ROOM").ok().or(cache.room_id);
        if let Some(id) = &room_id {
            tx.send(Cmd::Room(id.clone())).ok();
        }
        let mut rooms_cache = rooms::Rooms::new(&cache.me, cache_on());
        let room = room_id.as_deref().and_then(|id| rooms_cache.take(id));
        let warm: Vec<String> = cc.storage.filter(|_| cache_on()).and_then(|s| eframe::get_value::<Vec<String>>(s, switcher::MRU_KEY)).unwrap_or_default();
        let warm: Vec<String> = warm.into_iter().filter(|r| Some(r) != room_id.as_ref()).take(live::PEEKS).collect();
        if !warm.is_empty() {
            tx.send(Cmd::Warm(warm)).ok();
        }
        let view = std::env::var("DECO_EPIC").map(View::Epic).unwrap_or(View::Main);
        let mut app = Self {
            tx,
            rx,
            me: cache.me,
            my_name: cache.name,
            live: false,
            login: login::State::default(),
            rooms: cache.rooms,
            own_dm: String::new(),
            dms: vec![],
            folders: cache.folders,
            rail_ui: folders::RailUi::new(cc.storage.filter(|_| cache_on()).and_then(|s| eframe::get_value(s, folders::OPEN_KEY)).unwrap_or_default()),
            room_id,
            room,
            cache: rooms_cache,
            offline: false,
            expired: false,
            unsent: None,
            waiting: 0,
            waits: vec![],
            contacts: vec![],
            spin: Default::default(),
            theme,
            view,
            draft: String::new(),
            search: String::new(),
            show_doc: std::env::var("DECO_DOC").as_deref() != Ok("0"),
            error: None,
            sending: false,
            screenshot: std::env::var("DECO_SCREENSHOT").ok().map(|p| (p, Instant::now())),
            app: None,
            auto_app: std::env::var("DECO_OPEN_APP").ok(),
            native: None,
            bench: (0, Duration::ZERO),
            doc_apps: HashMap::new(),
            cards: HashMap::new(),
            stash: HashMap::new(),
            doc_bench: (0, Duration::ZERO),
            history: vec![],
            forward: vec![],
            jump: None,
            flash: None,
            anchor: None,
            started: None,
            undo_to: None,
            notice: None,
            older_armed: false,
            msg_offset: None,
            room_views: cc.storage.filter(|_| cache_on()).and_then(|s| eframe::get_value(s, ROOM_VIEWS_KEY)).unwrap_or_default(),
            to_bottom: true,
            swipe: f32::NAN,
            doc_w: DOC_DEFAULT,
            resize_from: None,
            msg_scroll: 0.0,
            msg_content_h: 0.0,
            hits: Hits::new(),
            probe: Probe::from_env(),
            frames_loaded: 0,
            switch: None,
            switch_step: 0,
            switch_due: None,
            new_task: String::new(),
            toolbar: None,
            filter: "open",
            frame_times: vec![],
            born: Instant::now(),
            search_open: false,
            acts: actions::Acts::default(),
            comp: composer::Composer::load(cc.storage),
            nav: panels::Nav::new(&cc.egui_ctx),
            doc: Default::default(),
            board: Default::default(),
            switcher: switcher::Switcher {
                mru: cc.storage.filter(|_| cache_on()).and_then(|s| eframe::get_value(s, switcher::MRU_KEY)).unwrap_or_default(),
                pinned: std::env::var_os("DECO_SWITCHER").is_some(),
                ..Default::default()
            },
            picker: Default::default(),
            notify: notify::Notifier::new(cc.storage, &cc.egui_ctx),
            // Scripted runs start a core only when DECO_CHAT_TRAY_CORE names one (a fake core): never the real one.
            tray: {
                if cache_on() {
                    tray::install_herdr_look(); // the deco look for the Herdr app, when Herdr is set up here
                }
                (cache_on() || std::env::var_os("DECO_CHAT_TRAY_CORE").is_some()).then(|| tray::Tray::start(&cc.egui_ctx)).flatten()
            },
            start_hidden: start_hidden(),
            tray_steps: 0,
            tray_row_click: false,
            selfupdate: selfupdate::Updater::start(&cc.egui_ctx, !cache_on()),
            panel: panel::Panel::new(),
            inbox: Default::default(),
            home_told: false,
        };
        #[cfg(target_os = "macos")]
        mac::watch_reopen(&cc.egui_ctx);
        if app.start_hidden && !app.tray.as_ref().is_some_and(|t| t.has_icon()) {
            eprintln!("tray: no menu bar icon, so the window opens");
            app.start_hidden = false;
            tray::show_window(&cc.egui_ctx, false);
        }
        // `DECO_HOME=1`: open on the home (the bench's home states); `DECO_INBOX_DEMO=1`: with sample Inbox data and no
        // account (screenshots, the ✓/Desfazer probe): nothing is read or sent.
        if std::env::var_os("DECO_HOME").is_some() || std::env::var_os("DECO_INBOX_DEMO").is_some() {
            app.nav.home = true;
        }
        if std::env::var_os("DECO_INBOX_DEMO").is_some() {
            app.inbox.demo = true;
            app.inbox.data = Some(inbox::demo(live_ui::now_ms() as f64));
        }
        if let Ok(name) = std::env::var("DECO_NATIVE_APP") {
            app.open_native(&name);
        }
        if std::env::var("DECO_SIDE").as_deref() == Ok("people") {
            app.nav.side = Some(panels::Side::People); // the web's remembered pane (vb.restingPane), for the bench
        }
        app
    }

    /// A built-in app, else the room's `apps/<name>.json`.
    fn open_native(&mut self, name: &str) {
        self.app = None;
        self.show_doc = true;
        match NativeApp::open(name) {
            Some((a, calls)) => self.start_native(a, calls, None),
            None => match self.room_id.clone() {
                Some(room) => {
                    self.tx.send(Cmd::Spec { room, name: name.into(), key: None }).ok();
                }
                None => self.error = Some(format!("app nativo desconhecido: {name}")),
            },
        }
    }

    /// Puts an app in place (pane or doc) and sends its first calls and its `$file` read.
    fn start_native(&mut self, a: NativeApp, calls: Vec<native_app::Call>, key: Option<String>) {
        for c in calls {
            self.tx.send(Cmd::Tool(c, key.clone())).ok();
        }
        if let (Some(file), Some(room)) = (a.file_request(), self.room_id.clone()) {
            self.tx.send(Cmd::File { room, file: file.into(), key: key.clone() }).ok();
        }
        match key {
            None => self.native = Some(a),
            Some(k) => {
                self.doc_apps.insert(k, DocApp::App(a));
            }
        }
    }

    fn app_for(&mut self, key: &Option<String>) -> Option<&mut NativeApp> {
        match key {
            None => self.native.as_mut(),
            Some(k) if k.starts_with("m:") => self.cards.get_mut(&k[2..].parse::<i64>().ok()?).map(|(_, a)| a),
            Some(k) => match self.doc_apps.get_mut(k) {
                Some(DocApp::App(a)) => Some(a),
                _ => None,
            },
        }
    }

    fn open_room(&mut self, id: &str) {
        self.nav.home = false;
        if self.room_id.as_deref() != Some(id) {
            self.jump = None;
            if let Some(old) = self.room_id.take() {
                self.room_views.insert(old.clone(), match &self.view { View::Main => "main".into(), View::Epic(e) => e.clone() });
                self.history.push((old.clone(), self.view.clone()));
                self.forward.clear();
                let docs = std::mem::take(&mut self.doc_apps).into_iter().map(|(k, d)| (k, d.park())).collect();
                let parked = (docs, std::mem::take(&mut self.cards));
                self.stash.insert(old, parked);
            }
            self.room_id = Some(id.to_string());
            self.swap_room(id);
            self.view = match self.room_views.get(id).map(String::as_str) {
                Some(e) if e != "main" => View::Epic(e.to_string()),
                _ => View::Main,
            };
            self.to_bottom = true;
            self.app = None;
            (self.doc_apps, self.cards) = self.stash.remove(id).unwrap_or_default();
        }
        self.tx.send(Cmd::Room(id.to_string())).ok();
    }

    /// The open room goes to the cache and `id` comes out of it as it was last seen (None: never seen, the skeleton).
    fn swap_room(&mut self, id: &str) {
        if let Some(old) = self.room.take() {
            self.cache.put(old, true);
        }
        self.room = self.cache.take(id);
        // a snapshot, not a connection: nothing is sent on it until the room's socket hands the room back
        if let Some(l) = self.room.as_mut().and_then(|r| r.live.as_mut()) {
            l.connected = false;
        }
    }

    /// A message's card (web CardView), drawn by the native app engine with this viewer's own state; its `$file` is
    /// read once, when the card is first drawn.
    fn card_ui(&mut self, ui: &mut egui::Ui, id: i64, card: &serde_json::Value, cx: native_app::CardCx, p: &Palette) -> native_app::CardOut {
        if self.cards.get(&id).is_none_or(|(c, _)| c != card) {
            let a = NativeApp::from_card(card);
            if let (Some(file), Some(room)) = (a.file_request(), self.room_id.clone()) {
                self.tx.send(Cmd::File { room, file: file.into(), key: Some(format!("m:{id}")) }).ok();
            }
            self.cards.insert(id, (card.clone(), a));
        }
        let (_, a) = self.cards.get_mut(&id).expect("just inserted");
        a.card_ui(ui, p, cx)
    }

    /// A card's LinkButton to a room place: `#app:room/<name>` opens that app, `#e<id>` that thread, `#doc` the doc;
    /// an http(s) URL opens in the browser (the web's safeOpenLink).
    /// `#m<id>` and a link to this app's rooms (`/b/<room>?t=…#m<id>`) go to that message (jump.rs).
    fn card_link(&mut self, url: &str) {
        if let Some(id) = jump::message_ref(url) {
            self.jump_to(id, None);
        } else if let Some(l) = jump::app_link(url, &jobs::origin()) {
            // a link to a room, a thread or a message of this app: go there in the app (the web's AppLinkChip)
            if self.room_id.as_deref() != Some(&l.room) {
                self.open_room(&l.room);
            }
            match (&l.thread, l.message) {
                (_, Some(id)) => self.jump_to(id, l.thread.clone()),
                (Some(t), None) => self.go(View::Epic(t.clone())),
                (None, None) => self.go(View::Main),
            }
        } else if let Some(web) = bridge::safe_link(url) {
            let _ = open_url(&web);
        } else if let Some(name) = apps::card_link(url) {
            self.open_app(name);
        } else if let Some(e) = url.strip_prefix("#e") {
            self.go(View::Epic(e.to_string()));
        } else if let Some(e) = url.strip_prefix("#doc:") {
            self.go(View::Epic(e.to_string()));
            self.show_doc = true;
        } else if url == "#doc" {
            self.show_doc = true;
        }
    }

    /// A view change inside the room that back can undo.
    fn go(&mut self, view: View) {
        if self.view != view {
            self.jump = None; // a jump is for where it was asked (its own thread changes go through jump_go)
            if let Some(r) = &self.room_id {
                self.history.push((r.clone(), self.view.clone()));
                self.forward.clear();
            }
            self.view = view;
            self.to_bottom = true;
        }
    }

    /// A jump's own move to the thread its message is in: the jump goes on there.
    fn jump_go(&mut self, view: View) {
        let j = self.jump.take();
        self.go(view);
        self.jump = j;
    }

    /// Go to message `id` of the open room (`thread`: the one a link named): it is brought to the middle of the list
    /// and highlighted. A search hides what it doesn't match, so it is cleared.
    fn jump_to(&mut self, id: i64, thread: Option<String>) {
        self.search.clear();
        self.jump = Some(jump::Jump::new(id, thread).in_room(self.room_id.clone()));
    }

    /// Back: the previous room/view; with no history, a thread goes up to the main room.
    fn back(&mut self) {
        let here = self.room_id.clone().map(|r| (r, self.view.clone()));
        match self.history.pop() {
            Some(to) => {
                self.forward.extend(here);
                self.jump(to);
            }
            None if self.view != View::Main => {
                self.forward.extend(here);
                self.view = View::Main;
                self.jump = None;
            }
            None => {}
        }
    }

    /// Forward: undoes a back.
    fn forward(&mut self) {
        if let Some(to) = self.forward.pop() {
            if let Some(r) = &self.room_id {
                self.history.push((r.clone(), self.view.clone()));
            }
            self.jump(to);
        }
    }

    /// Back's and forward's move: that room (swapped in without touching either stack) and view.
    fn jump(&mut self, (room, view): (String, View)) {
        self.jump = None;
        if self.room_id.as_deref() != Some(&room) {
            self.room_id = Some(room.clone());
            self.swap_room(&room);
            self.app = None;
            self.tx.send(Cmd::Room(room)).ok();
        }
        self.view = view;
        self.to_bottom = true;
    }

    /// Back: ⌘[ , the mouse back button, or a two-finger swipe right (natural scrolling) of 120 pt or more. Forward:
    /// ⌘], the mouse forward button, a swipe left.
    fn back_input(&mut self, ctx: &egui::Context) {
        let (mut back, mut fwd) = (false, false);
        ctx.input(|i| {
            back |= i.pointer.button_pressed(egui::PointerButton::Extra1);
            fwd |= i.pointer.button_pressed(egui::PointerButton::Extra2);
            for e in &i.events {
                match e {
                    egui::Event::Key { key: Key::OpenBracket, pressed: true, modifiers, .. }
                        if modifiers.command && !modifiers.shift => back = true,
                    egui::Event::Key { key: Key::CloseBracket, pressed: true, modifiers, .. }
                        if modifiers.command && !modifiers.shift => fwd = true,
                    // ponytail: any horizontal swipe counts, even over a horizontally scrolling block; scope it when one exists.
                    // One gesture = Start..End; the momentum after the fingers lift comes with no Start and ends again, so
                    // `swipe` is NaN outside a gesture (it counted twice: back went back two places).
                    egui::Event::MouseWheel { delta, phase, .. } => match phase {
                        egui::TouchPhase::Start => self.swipe = 0.0,
                        egui::TouchPhase::Move if delta.y.abs() > delta.x.abs() => self.swipe = f32::NAN,
                        egui::TouchPhase::Move => self.swipe += delta.x,
                        _ => {
                            back |= self.swipe >= 120.0;
                            fwd |= self.swipe <= -120.0;
                            self.swipe = f32::NAN;
                        }
                    },
                    _ => {}
                }
            }
        });
        if back {
            self.back();
        } else if fwd {
            self.forward();
        }
    }

    fn open_app(&mut self, name: &str) {
        self.open_app_in(None, name);
    }

    /// A room app (`conn` None: `apps/<name>.html`) or the MCP app `name` of connection `conn`, in the doc pane.
    fn open_app_in(&mut self, conn: Option<String>, name: &str) {
        let Some(room) = self.room_id.clone() else { return };
        self.show_doc = true;
        self.native = None;
        self.nav.side = None; // the app takes the right pane, as the web's apps panel
        self.app = Some(OpenApp::new(conn.clone(), name));
        self.tx.send(Cmd::App { room, name: name.into(), conn }).ok();
    }

    fn drain(&mut self, here: &notify::Here) {
        // any call as the person may be the one that found the session over (live, a write, an avatar)
        self.expired = person::expired();
        while let Ok(ev) = self.rx.try_recv() {
            if let Ev::Error(e) = &ev {
                eprintln!("error: {e}");
            }
            if let Ev::Room(r) = &ev {
                self.notify.room(r, here); // the open room's lines, a warm room's words for an alert
            }
            match ev {
                Ev::Live(on) => {
                    eprintln!("live: {on}");
                    (self.login.checked, self.login.waiting, self.login.error) = (true, false, None);
                    let was = std::mem::replace(&mut self.live, on);
                    self.home_told = false; // a new live worker: tell it whether the home is open
                    if on && !was {
                        if let Some(id) = self.room_id.clone() {
                            self.tx.send(Cmd::Room(id)).ok();
                        }
                    }
                }
                Ev::Me(e) => {
                    if self.me != e {
                        if !self.me.is_empty() {
                            // another account than the cached one: drop its rooms (its disk cache stays under its email)
                            self.rooms.clear();
                            (self.own_dm, self.dms) = Default::default();
                            self.room = None;
                            self.my_name.clear();
                            self.notify.forget();
                        }
                        self.cache = rooms::Rooms::new(&e, cache_on());
                        if self.room.is_none() {
                            self.room = self.room_id.as_deref().and_then(|id| self.cache.take(id)); // the account is known now
                        }
                    }
                    self.me = e;
                }
                Ev::Online(on) => self.offline = !on,
                Ev::Expired(true) => self.unsent_back(),
                Ev::Expired(false) => (self.login.waiting, self.login.error) = (false, None),
                Ev::LoginFailed(e) => (self.login.waiting, self.login.error) = (false, Some(e)),
                Ev::Waiting(w) => {
                    self.waiting = w.len() as u32;
                    self.notify.waits(&w, here);
                    self.waits = w;
                }
                Ev::Alert { book, title } => self.notify.alert(book, title, here),
                Ev::HomeInbox(r) if !self.inbox.demo => self.inbox.answered(r, Instant::now()),
                Ev::HomeInbox(_) => {}
                Ev::HomeInboxFailed(e) => {
                    eprintln!("error: {e}");
                    self.inbox.error = Some(e);
                }
                Ev::Name(n) => self.my_name = n,
                Ev::Contacts(c) => self.contacts = c,
                Ev::Dms(own, talked) => (self.own_dm, self.dms) = (own, talked),
                Ev::Folders(f) => self.folders_arrived(f),
                Ev::Inbox(mut rooms) => {
                    // the rail's order: rooms and folders by position, a folder's rooms where it is
                    let order = rail::flat(&rail::shape_of(&rooms, &self.folders));
                    rooms.sort_by_key(|r| order.iter().position(|id| *id == r.room_id).unwrap_or(usize::MAX));
                    // Reload the open room only when its activity moved.
                    let changed = |r: &RoomRef| {
                        self.rooms
                            .iter()
                            .find(|o| o.room_id == r.room_id)
                            .is_none_or(|o| o.last_activity != r.last_activity)
                    };
                    let reload = self
                        .room_id
                        .as_ref()
                        .and_then(|id| rooms.iter().find(|r| &r.room_id == id))
                        .is_some_and(|r| !self.rooms.is_empty() && changed(r));
                    if self.room_id.is_none() {
                        if let Some(first) = rooms.first() {
                            self.room_id = Some(first.room_id.clone());
                            self.tx.send(Cmd::Room(first.room_id.clone())).ok();
                        }
                    }
                    self.rooms = rooms;
                    if reload {
                        if let Some(id) = self.room_id.clone() {
                            self.tx.send(Cmd::Room(id)).ok();
                        }
                    }
                }
                // `DECO_SKELETON=1`: never take the room (screenshots of the skeleton)
                Ev::Room(_) if std::env::var_os("DECO_SKELETON").is_some() => {}
                Ev::Room(r) if self.room_id.as_deref() != Some(&r.room_id) => self.cache.put(r, true), // a warm room
                Ev::Room(r) => {
                    self.room = Some(r);
                    self.error = None;
                    if let Some(name) = self.auto_app.take() {
                        self.open_app(&name);
                    }
                }
                Ev::Posted(room) => {
                    (self.sending, self.unsent) = (false, None);
                    self.tx.send(Cmd::Room(room)).ok();
                }
                Ev::App { name, html, tool } => {
                    if let Some(a) = self.app.as_mut().filter(|a| a.name == name && a.view.is_none()) {
                        a.html = Some(html);
                        a.tool = tool;
                    }
                }
                Ev::Tool(c, key, r) => {
                    if let Some(a) = self.app_for(&key) {
                        a.finish(c, r);
                    }
                }
                Ev::Spec { name, key, r } => match r {
                    Ok(spec) => {
                        let (a, calls) = NativeApp::from_spec(&name, spec);
                        self.start_native(a, calls, key);
                    }
                    Err(e) => match (key, self.room_id.clone()) {
                        // no `.json`: its `apps/<name>.html` goes in the doc, as the web's DocumentApp
                        (Some(name), Some(room)) => {
                            self.tx.send(Cmd::DocWeb { room, name }).ok();
                        }
                        (Some(k), None) => {
                            self.doc_apps.insert(k, DocApp::Missing);
                        }
                        (None, _) => self.error = Some(e),
                    },
                },
                Ev::DocWeb { room, name, r } => {
                    let docs = if self.room_id.as_deref() == Some(&room) { Some(&mut self.doc_apps) } else { self.stash.get_mut(&room).map(|s| &mut s.0) };
                    let app = match r {
                        Ok((html, tool)) => DocApp::Web(Box::new(OpenApp::new(None, &name).inline(html.clone(), tool)), html),
                        Err(e) => {
                            eprintln!("doc app {name}: {e}");
                            DocApp::Missing
                        }
                    };
                    if let Some(d) = docs {
                        d.insert(name, app);
                    }
                }
                Ev::File { key, r } => {
                    if let Some(a) = self.app_for(&key) {
                        a.file_loaded(r);
                    }
                }
                Ev::Agents(book) => {
                    if book == "*" || self.nav.agents_for.as_ref() == Some(&book) {
                        self.nav.agents_for = None;
                    }
                }
                Ev::Done(method) => {
                    self.sending = false;
                    if method == "msg" {
                        self.unsent = None; // the post landed (other commands' answers say nothing about it)
                    }
                    // the room writes' answers (the doc side's doc/doc.versions… answers are not theirs)
                    if actions::WRITES.contains(&method.as_str()) {
                        self.acts.done += 1;
                    }
                    if method == "epic.del" {
                        if let Some((id, _)) = self.undo_to.take().filter(|(_, at)| at.elapsed() < jump::UNDO_ANSWER) {
                            self.go(View::Main);
                            self.jump_to(id, None);
                        }
                    }
                }
                // the session is over: the composer's bar says so, not the error of each call that met it
                Ev::Error(e) if person::expired() && e.ends_with(&person::Expired.to_string()) => self.unsent_back(),
                Ev::Error(e) if self.login.waiting => {
                    self.login.waiting = false;
                    self.login.error = Some(e);
                }
                Ev::Error(e) => {
                    self.sending = false;
                    self.undo_to = None; // a "Desfazer" that failed: no later epic.del takes you anywhere
                    if self.app.as_ref().is_some_and(|a| a.html.is_none()) {
                        self.app = None; // the app failed to load: back to the doc
                    }
                    self.error = Some(e);
                }
            }
        }
    }

    fn send_draft(&mut self) {
        if self.expired {
            return; // the draft stays; the bar over the composer asks to log in first
        }
        let text = self.draft.trim().to_string();
        if let Some(p) = self.probe.as_mut().filter(|p| !actions::probe_writes(&p.name)) {
            p.sent = Some(text); // the bench never posts
            self.draft.clear();
            return;
        }
        let Some(room) = self.room_id.clone() else { return };
        let Some(files) = self.comp.ready_files() else { return }; // an upload is still running
        if (text.is_empty() && files.is_empty()) || self.sending {
            return;
        }
        let thread = match &self.view {
            View::Main => "main".to_string(),
            View::Epic(id) => id.clone(),
        };
        self.sending = true;
        self.unsent = Some(text.clone());
        self.draft.clear();
        self.comp.files.clear();
        if self.send_reply(&thread, &text, &files) {
            return;
        }
        self.tx.send(Cmd::Post { room, thread, text, files }).ok();
    }

    /// The session expired with a message on its way: not sending any more, and its text back in an empty composer, so
    /// it goes after "Entrar de novo" (its uploaded files are not: they show again as the message's chips only if sent).
    fn unsent_back(&mut self) {
        self.sending = false;
        if let Some(t) = self.unsent.take().filter(|_| self.draft.trim().is_empty()) {
            self.draft = t;
        }
    }

    /// Applies a tasks-block action: at once on screen, then on the server (src/actions.rs).
    fn task_act(&mut self, act: TaskAct) {
        let View::Epic(epic) = self.view.clone() else { return };
        self.task_write(&epic, act);
    }
}

enum TaskAct {
    Toggle(String, bool),
    Add(String),
    Status(&'static str),
    Rename(String, String),
    /// (task, owner email; "" = nobody)
    Assign(String, String),
}

pub(crate) fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "inter".into(),
        Arc::new(FontData::from_static(include_bytes!("../assets/Inter-Regular.ttf"))),
    );
    // Inter at the weights the web draws (src/ds: font-medium and font-semibold are 500, font-bold 600) and its italic.
    fonts.font_data.insert("inter-medium".into(), Arc::new(FontData::from_static(include_bytes!("../assets/Inter-Medium.ttf"))));
    fonts.font_data.insert(
        "inter-semibold".into(),
        Arc::new(FontData::from_static(include_bytes!("../assets/Inter-SemiBold.ttf"))),
    );
    fonts.font_data.insert("inter-italic".into(), Arc::new(FontData::from_static(include_bytes!("../assets/Inter-Italic.ttf"))));
    // Agent marks (✻ ✦ ◎ ▲ ◉) and arrows: Inter lacks them; the system has them (macOS Menlo, Windows Segoe UI
    // Symbol, Linux DejaVu Sans). ponytail: a Linux without DejaVu draws boxes; bundle a symbols font if that shows up.
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    let symbols = ["/System/Library/Fonts/Menlo.ttc".to_string(), format!(r"{windir}\Fonts\seguisym.ttf"),
                   "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf".into(), "/usr/share/fonts/TTF/DejaVuSans.ttf".into()];
    if let Some(bytes) = symbols.iter().find_map(|f| std::fs::read(f).ok()) {
        fonts.font_data.insert("symbols".into(), Arc::new(FontData::from_owned(bytes)));
        fonts.families.get_mut(&FontFamily::Proportional).unwrap().push("symbols".into());
    }
    // Every emoji (egui's NotoEmoji is an old subset: 🦸 was a box): the full Noto Emoji, monochrome, OFL.
    fonts.font_data.insert("noto-emoji".into(), Arc::new(FontData::from_static(include_bytes!("../assets/NotoEmoji.ttf"))));
    fonts.families.get_mut(&FontFamily::Proportional).unwrap().push("noto-emoji".into());
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    fonts.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, "inter".into());
    for (family, face) in [(ds::MEDIUM_FAMILY, "inter-medium"), (ds::SEMIBOLD_FAMILY, "inter-semibold"), (ds::ITALIC_FAMILY, "inter-italic")] {
        let mut faces = vec![face.to_string()];
        faces.extend(fallback.iter().cloned());
        fonts.families.insert(FontFamily::Name(family.into()), faces);
    }
    ctx.set_fonts(fonts);
}

fn palette(ctx: &egui::Context) -> Palette {
    if ctx.theme() == egui::Theme::Dark { DARK } else { LIGHT }
}

fn apply_visuals(ctx: &egui::Context, p: &Palette) {
    let mut v = if ctx.theme() == egui::Theme::Dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = p.background;
    v.window_fill = p.card;
    v.extreme_bg_color = p.muted;
    v.override_text_color = Some(p.foreground);
    v.hyperlink_color = p.link;
    v.selection.bg_fill = p.input;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
        w.corner_radius = CornerRadius::same(10);
    }
    v.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    // translucent, so a hover reads on any surface (herdr): foreground at ~5% and ~9%
    let fg = |a: u8| Color32::from_rgba_unmultiplied(p.foreground.r(), p.foreground.g(), p.foreground.b(), a);
    v.widgets.hovered.weak_bg_fill = fg(13);
    v.widgets.active.weak_bg_fill = fg(23);
    v.widgets.hovered.bg_stroke = Stroke::NONE;
    ctx.set_visuals(v);
    ctx.all_styles_mut(|s| {
        s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(14.0));
        s.text_styles.insert(egui::TextStyle::Button, FontId::proportional(14.0));
        s.text_styles.insert(egui::TextStyle::Small, FontId::proportional(12.0));
        s.spacing.scroll = egui::style::ScrollStyle::floating(); // thin overlay bars, like the web's and macOS'
        // egui's own fades and folds (collapsing parts, scroll-to) take the web's 150 ms (tw-animate-css's default
        // duration), and none with reduced motion (ds/motion.md)
        s.animation_time = if ds::motion::reduce_motion() { 0.0 } else { ds::motion::FLOAT_SECS as f32 };
    });
    ds::tooltip::install(ctx); // no tooltip delay, the web's TooltipProvider
}

// ---- small painters ----

/// A dashed rounded rectangle (the web's `border-dashed`).
fn dashed_round_rect(painter: &egui::Painter, rect: egui::Rect, r: f32, stroke: Stroke) {
    let mut pts = vec![];
    for (c, a0) in [(rect.right_top() + vec2(-r, r), -90.0f32), (rect.right_bottom() + vec2(-r, -r), 0.0), (rect.left_bottom() + vec2(r, -r), 90.0), (rect.left_top() + vec2(r, r), 180.0)] {
        for i in 0..=6 {
            let a = (a0 + 15.0 * i as f32).to_radians();
            pts.push(c + r * vec2(a.cos(), a.sin()));
        }
    }
    pts.push(pts[0]);
    painter.extend(egui::Shape::dashed_line(&pts, stroke, 4.0, 3.0));
}

/// A person (the web's PersonAvatar: their photo, else the generated face of their email). Its rect, and whether the
/// photo was drawn.
fn face(ui: &mut egui::Ui, email: &str, size: f32) -> (egui::Rect, bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    (rect, avatar::paint(ui.ctx(), ui.painter(), rect, email))
}

/// (name, email) of a `from` ("Name <email>" or a bare email): the room's name for them, else the email's local part,
/// as the web's roomName.
fn person(from: &str) -> (String, String) {
    let (n, e) = split_from(from);
    if e.is_empty() { (n.split('@').next().unwrap_or(n).to_string(), n.to_string()) } else { (n.to_string(), e.to_string()) }
}

/// Whether `email` is in the room now (`members` rows are "email @handle").
fn is_member(members: &[String], email: &str) -> bool {
    members.iter().any(|m| m.split(' ').next() == Some(email))
}

/// An agent's @name family from its model or client (read_room has no agent_name): "claude", "codex", …
fn agent_base(via: &str) -> &'static str {
    match theme::agent_glyph(via).0 {
        "◎" => "codex",
        "✦" => "gemini",
        "▲" => "cursor",
        "◉" => "copilot",
        _ => "claude",
    }
}

/// The time zone after a message's time, as the web's chatZone ("GMT-3").
fn zone(t: &DateTime<Local>) -> String {
    use chrono::Offset;
    let secs = t.offset().fix().local_minus_utc();
    let (h, m) = (secs / 3600, (secs.abs() % 3600) / 60);
    match (secs, m) {
        (0, _) => "GMT".into(),
        (_, 0) => format!("GMT{h:+}"),
        _ => format!("GMT{h:+}:{m:02}"),
    }
}

/// The agent's 40 px tile with the person it speaks for at its corner (20 px, ringed in the background colour).
fn agent_tile(ui: &mut egui::Ui, via: &str, email: &str, p: &Palette) -> egui::Rect {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
    let (glyph, bg, fg) = theme::agent_glyph(via);
    ui.painter().rect_filled(rect, radius::XL, bg);
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, glyph, FontId::proportional(18.0), fg);
    let c = rect.right_bottom() + vec2(-4.0, -4.0);
    ui.painter().circle_filled(c, 12.0, p.background);
    avatar::paint(ui.ctx(), ui.painter(), egui::Rect::from_center_size(c, Vec2::splat(20.0)), email);
    rect
}

fn local_time(at: &str) -> Option<DateTime<Local>> {
    DateTime::parse_from_rfc3339(at).ok().map(|t| t.with_timezone(&Local))
}

/// The web's IconButton as the room bar and composer use it (`size="icon"` 32, `text-muted-foreground`): a circle,
/// hover `accent` with the glyph in `foreground`, the label as tooltip and accessible name.
fn icon_button(ui: &mut egui::Ui, icon: Icon, p: &Palette, tip: &str) -> egui::Response {
    ui.add(ds::button::Button::icon(icon, tip).size(ds::button::Size::Icon).color(p.muted_fg).hover(p.accent, p.foreground))
}

/// A 24 px rounded-full chip (the web's ghost xs button): icon, semibold 12 px label, optional trailing chevron.
fn pill(ui: &mut egui::Ui, icon: Option<Icon>, label: &str, trail: Option<Icon>, fg: Color32, bg: Color32, p: &Palette) -> egui::Response {
    let r = Frame::new()
        .fill(bg)
        .corner_radius(radius::BUTTON)
        .inner_margin(Margin::symmetric(8, 0))
        .show(ui, |ui| {
            ui.set_height(24.0);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if let Some(i) = icon {
                    icons::icon(ui, i, 14.0, fg);
                }
                ui.label(RichText::new(label).font(semibold(12.0)).color(fg));
                if let Some(i) = trail {
                    icons::icon(ui, i, 14.0, fg.gamma_multiply(0.7));
                }
            });
        })
        .response
        .interact(Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if r.hovered() && bg == Color32::TRANSPARENT {
        ui.painter().rect_filled(r.rect, radius::BUTTON, fg.gamma_multiply(0.12));
    }
    let _ = p;
    r
}

/// The thread's status pill (web room-sidebar/model.ts epicStatusLooks); a click opens the four states.
fn status_pill(ui: &mut egui::Ui, e: &Epic, hits: &mut Hits, p: &Palette) -> Option<TaskAct> {
    const STATES: [(&str, &str); 4] = [("todo", "A fazer"), ("doing", "Fazendo"), ("review", "Requer ação"), ("done", "Feito")];
    let current = if e.status == "dismissed" { "done" } else { e.status.as_str() };
    let label = i18n::tr(STATES.iter().find(|s| s.0 == current).map_or("A fazer", |s| s.1));
    let (icon, fg, bg) = match current {
        "doing" => (Icon::Circle, p.series[3], theme::mix(p.background, p.series[3], 0.15)),
        "review" => (Icon::Circle, p.series[6], theme::mix(p.background, p.series[6], 0.15)),
        "done" => (Icon::CircleCheck, p.success, theme::mix(p.background, p.success, 0.15)),
        _ => (Icon::Circle, p.muted_fg, p.muted),
    };
    let r = pill(ui, Some(icon), label, Some(Icon::ChevronDown), fg, bg, p).ds_tooltip("Status");
    hits.insert("status_pill".into(), r.rect);
    let mut act = None;
    ds::menu::Dropdown::new(&r).show(|m| {
        m.label("Status");
        for (value, name) in STATES {
            let b = m.item(ds::menu::Item::new(i18n::tr(name)).current(value == current));
            hits.insert(format!("status_{value}"), b.rect);
            if b.clicked() && value != current {
                act = Some(TaskAct::Status(value));
            }
        }
    });
    act
}

/// Empty chrome drags the window (the title bar is hidden); a double-click zooms, as macOS title bars do.
/// Call before the area's widgets: those drawn after it win the pointer.
pub(crate) fn window_drag(ui: &mut egui::Ui, rect: egui::Rect, id: &str) {
    let r = ui.interact(rect, egui::Id::new(id), Sense::click_and_drag());
    if r.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
    if r.double_clicked() {
        let max = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!max));
    }
}

// ---- the frame ----

impl eframe::App for App {
    /// Before each frame, and also while the window is minimized or covered (eframe runs no `ui` then): the network's
    /// events keep coming in and the Dock badge and banners keep up (notify.rs).
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let here = self.here(ctx);
        // The web reads /api/me again when its tab comes back (personal-channel onVisible); a rail reorder or a folder
        // change pushes no `me` notice, so without this the rail kept the old order until a restart.
        let was = ctx.data_mut(|d| std::mem::replace(d.get_temp_mut_or(egui::Id::new("was_focused"), false), here.focused));
        if here.focused && !was {
            self.tx.send(Cmd::Me).ok();
        }
        self.drain(&here);
        self.notify_frame(ctx, &here);
        self.tray_frame(ctx);
        self.panel_frame(ctx);
        self.inbox_frame(ctx);
        // in `logic`, which eframe calls even while the window is minimized or covered (`ui` is skipped then): an
        // update that finishes then still reopens on the new app
        if let Some(u) = &self.selfupdate {
            u.frame(ctx);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let t0 = Instant::now();
        update::tick(ui.ctx(), cache_on());
        // the menu bar panel's window, registered on every pass (hidden until a click): only with a menu bar icon whose
        // left click is ours (not Linux: there it opens the menu)
        if (cfg!(not(target_os = "linux")) && self.tray.as_ref().is_some_and(|t| t.has_icon())) || self.panel.lock().pinned {
            panel::register(ui.ctx(), &self.panel.model);
        }
        ds::elevation::track_keyboard_focus(ui.ctx()); // :focus-visible, read by every DS button this pass
        self.frame(ui, frame);
        ds::motion::paint_exits(ui.ctx()); // menus, popovers and dialogs closed this pass leave in their own time
        self.sweep_doc_apps(ui.ctx().cumulative_frame_nr());
        self.time_frames(ui.ctx(), t0.elapsed());
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.resolve_on_exit();
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if cache_on() && !self.me.is_empty() {
            let room_id = self.room_id.clone();
            eframe::set_value(storage, CACHE_KEY, &Cache { me: self.me.clone(), rooms: self.rooms.clone(), room_id, name: self.my_name.clone(), folders: self.folders.clone() });
            eframe::set_value(storage, folders::OPEN_KEY, &self.rail_ui.open);
        }
        if cache_on() && std::env::var_os("DECO_THEME").is_none() {
            storage.set_string(THEME_KEY, self.theme.clone());
        }
        self.cache.save(self.room.as_ref());
        self.comp.save(storage, &self.draft);
        if cache_on() {
            eframe::set_value(storage, switcher::MRU_KEY, &self.switcher.mru);
            let mut views = self.room_views.clone();
            if let Some(r) = &self.room_id {
                views.insert(r.clone(), match &self.view { View::Main => "main".into(), View::Epic(e) => e.clone() });
            }
            eframe::set_value(storage, ROOM_VIEWS_KEY, &views);
        }
        self.notify.save(storage);
    }

    /// Transparent, for the menu bar panel's rounded corners (panel.rs); the main window paints all of itself.
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        if let (Some(_), Some(m)) = (std::env::var_os("DECO_FRAMES"), self.hits.get("messages")) {
            // scroll the message list back and forth: the layout work a real scroll does
            let dy = if (self.frame_times.len() / 20) % 2 == 0 { 40.0 } else { -40.0 };
            raw.events.push(egui::Event::PointerMoved(m.center()));
            raw.events.push(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, dy), phase: egui::TouchPhase::Move, modifiers: egui::Modifiers::NONE });
        }
        if let Some(p) = self.probe.as_mut().filter(|p| p.started()) {
            if let Some(path) = p.drop.take() {
                raw.dropped_files.push(Arc::new(probe::PathDrop(path)));
            }
            match p.next(&self.hits) {
                Some(events) => raw.events.extend(events),
                None => p.left = p.left.saturating_sub(1),
            }
        }
        self.switcher_input(raw);
        // DECO_TRAY_CLICK's `row` (tray_test): a click on the foot's update row
        if let Some(r) = self.hits.get("update_row").filter(|_| self.tray_row_click) {
            self.tray_row_click = false;
            let b = |pressed| egui::Event::PointerButton { pos: r.center(), button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
            raw.events.extend([egui::Event::PointerMoved(r.center()), b(true), b(false)]);
        }
    }
}

impl App {
    /// `DECO_FRAMES=<n>`: once the room is drawn, time n frames of the UI (repainting, scrolling the messages up and
    /// down by 40 pt a frame), print the median, p90 and max, and exit.
    fn time_frames(&mut self, ctx: &egui::Context, took: Duration) {
        let Some(n) = std::env::var("DECO_FRAMES").ok().and_then(|v| v.parse::<usize>().ok()) else { return };
        ctx.request_repaint();
        if self.room.is_none() || self.born.elapsed() > Duration::from_secs(60) {
            return;
        }
        if self.frame_times.is_empty() {
            println!("first frame with the room: {:?} after start", self.born.elapsed());
        }
        self.frame_times.push(took);
        if self.frame_times.len() == n + 30 {
            let mut t: Vec<Duration> = self.frame_times[30..].to_vec(); // past the first layouts and textures
            t.sort();
            let at = |q: f32| t[((t.len() - 1) as f32 * q) as usize];
            println!("frames: {} · median {:?} · p90 {:?} · max {:?}", t.len(), at(0.5), at(0.9), t[t.len() - 1]);
            tray::quit(ctx); // a normal close: eframe saves the cache
        }
    }

    /// The menu bar (tray.rs): its core's menu and clicks; closing the window hides it while the core runs; opening
    /// the app again (the reopen event) shows it.
    fn tray_frame(&mut self, ctx: &egui::Context) {
        let focus = cache_on();
        // started hidden: the first frame (which eframe shows once painted) at alpha 0, then hide the app
        if self.start_hidden {
            if ctx.cumulative_frame_nr() == 0 {
                #[cfg(target_os = "macos")]
                mac::window_alpha(0.0);
                #[cfg(not(target_os = "macos"))]
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                ctx.request_repaint();
            } else {
                self.start_hidden = false;
                tray::hide(ctx);
            }
        }
        #[cfg(target_os = "macos")]
        if mac::take_reopen() {
            tray::show(ctx, focus);
        }
        self.tray_test(ctx);
        let Some(t) = self.tray.as_mut() else { return };
        match t.tick() {
            Some(tray::Act::Show) => tray::show(ctx, focus),
            Some(tray::Act::Quit) => tray::quit(ctx),
            None => {}
        }
        // ⌘W closes the window like any Mac app (winit's default menu has no Close item, so nothing did): with the menu
        // bar icon that hides it, as the red button does
        if t.has_icon() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::W)) {
            tray::hide(ctx);
        }
        // without an icon (the core runs but the menu bar refused it) a hidden window could not come back: close quits
        if ctx.input(|i| i.viewport().close_requested()) && !tray::quitting() && t.has_icon() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            tray::hide(ctx);
        }
    }

    /// `DECO_TRAY_CLICK=<step>,<step>…` (tests, with a fake core): one step every 3 s from 3 s in. `close` = the
    /// window's close button, `row` = a click on the foot's update row, `reopen` = the reopen message (as AppKit sends
    /// it), else a click on that menu item (`open`, `desktop:browser`, `quit`…).
    fn tray_test(&mut self, ctx: &egui::Context) {
        let Ok(steps) = std::env::var("DECO_TRAY_CLICK") else { return };
        // a hidden app (window in the menu bar, panel closed) has no frames until something wakes it, as a real click
        // on the icon does: wake it every 500 ms so the steps keep their time
        static WAKE: std::sync::Once = std::sync::Once::new();
        WAKE.call_once(|| {
            let wake = ctx.clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_millis(500));
                wake.request_repaint();
            });
        });
        let due = (ctx.input(|i| i.time) / 3.0) as usize;
        ctx.request_repaint_after(Duration::from_millis(500));
        let Some(step) = steps.split(',').nth(self.tray_steps).filter(|_| self.tray_steps < due) else { return };
        self.tray_steps += 1;
        #[cfg(target_os = "macos")]
        eprintln!("tray test: {step} (main window {})", if mac::main_visible() { "on screen" } else { "hidden" });
        #[cfg(not(target_os = "macos"))]
        eprintln!("tray test: {step}");
        match step {
            "close" => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            "row" => self.tray_row_click = true,
            // a click on the icon: the panel opens or closes
            "panel" => {
                let screen = ctx.input(|i| i.viewport().monitor_size.unwrap_or(vec2(1440.0, 900.0)));
                if !self.panel.close(ctx) {
                    self.open_panel(ctx, Some(egui::Rect::from_min_size(pos2(screen.x - 240.0, 0.0), vec2(24.0, 24.0))), screen);
                }
            }
            // a left / right click as the menu bar sends it (tray.rs `panel_click`): next frame's panel_frame acts on it
            "left" | "right" => {
                if let Some(t) = &self.tray {
                    let button = if step == "left" { tray_icon::MouseButton::Left } else { tray_icon::MouseButton::Right };
                    let ppp = ctx.pixels_per_point();
                    let x = ctx.input(|i| i.viewport().monitor_size.map_or(1200.0, |s| s.x - 240.0)) * ppp;
                    t.icon_event(&tray::click_event(button, tray_icon::MouseButtonState::Up, [x, 0.0, 24.0 * ppp, 24.0 * ppp]));
                }
            }
            // a click on that row of the open panel (one of the core's items): goes back as the menu's own click
            s if s.starts_with("panel:") => {
                self.panel.lock().actions.push(panel::Action::Menu(s["panel:".len()..].to_string()));
                eprintln!("tray test: panel open {}", self.panel.is_open());
            }
            #[cfg(target_os = "macos")]
            "reopen" => mac::simulate_reopen(),
            id => {
                if let Some(t) = &self.tray {
                    t.menu_click(id);
                }
            }
        }
    }

    fn frame(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.back_input(&ctx);
        self.hits.clear();
        self.nav_frame(&ctx);
        let p = palette(&ctx);
        apply_visuals(&ctx, &p);
        if ds::gallery::enabled() {
            ds::gallery::show(ui, &p, ctx.theme() == egui::Theme::Dark);
            self.maybe_screenshot(&ctx);
            return;
        }
        // No half-working app: a normal launch reads and writes as the person or shows the login (scripted runs keep /mcp).
        // `DECO_LOGIN_SCREEN=1`: show it in a scripted run too (screenshots of the screen itself).
        let gate = cache_on() || std::env::var_os("DECO_LOGIN_SCREEN").is_some();
        if gate && !self.live && (self.login.checked || self.rooms.is_empty()) {
            if login::screen(ui, &p, &mut self.login) {
                self.login.waiting = true;
                self.login.error = None;
                self.tx.send(Cmd::Login).ok();
            }
            return;
        }
        self.rail(ui, &p);
        // The room is a rounded card on the chrome colour, 7 px from the top and 6 from the right and bottom (web).
        let full = ui.available_rect_before_wrap();
        let surface = egui::Rect::from_min_max(full.min + vec2(0.0, 7.0), full.max - vec2(6.0, 6.0));
        window_drag(ui, egui::Rect::from_min_max(full.min, pos2(full.max.x, surface.min.y)), "surface_drag");
        ui.painter().rect_filled(full, 0.0, p.sidebar); // nothing else paints the window's corners
        ui.painter().rect_filled(surface, radius::SURFACE, p.background);
        let ui = &mut ui.new_child(egui::UiBuilder::new().id_salt("room").max_rect(surface.shrink(1.0)));
        self.sidebar(ui, &p);
        self.top_bar(ui, &p);
        let mut rest = ui.available_rect_before_wrap();
        let mut handle = None;
        if self.show_doc {
            // Web sizes (web/features/room-layout/model.ts): 260 ≤ doc ≤ room − sidebar − 320 of chat, 380 by default.
            // A doc with dashboards in it starts at half the room (up to 720 pt) until the edge is dragged.
            let wide = self.native.is_some() || self.doc_apps.values().any(|a| matches!(a, DocApp::App(_) | DocApp::Web(..)));
            if wide && self.doc_w == DOC_DEFAULT && self.resize_from.is_none() {
                self.doc_w = (rest.width() * 0.5).clamp(DOC_DEFAULT, 720.0);
            }
            let max = (rest.width() - CHAT_MIN).max(DOC_MIN);
            // ⤢ (doc_edit.rs): the doc takes the room, the chat waits behind it
            let mut w = if self.doc.expanded && self.nav.side.is_none() { rest.width() } else { self.doc_w.clamp(DOC_MIN, max) };
            if self.nav.side == Some(panels::Side::People) {
                w = w.min(330.0); // a member list never needs more, whatever the doc was dragged to (web max-w-[330px])
            }
            let doc = egui::Rect::from_min_max(egui::pos2(rest.max.x - w, rest.min.y), rest.max);
            rest.max.x = doc.min.x;
            self.hits.insert("doc".into(), doc);
            let mut doc_ui = ui.new_child(egui::UiBuilder::new().id_salt("doc_ui").max_rect(doc));
            doc_ui.set_clip_rect(doc);
            if self.side_pane(&mut doc_ui, &p) {
                self.app = None; // another pane took the right side: its webview would float over it
            } else {
                self.doc_pane(&mut doc_ui, &p, frame);
            }
            handle = Some((doc, max)).filter(|_| doc.min.x > rest.min.x);
        } else {
            self.app = None; // hiding the doc pane closes its app (the webview would float over the chat)
        }
        if rest.width() > 1.0 {
            let mut chat = ui.new_child(egui::UiBuilder::new().id_salt("chat_ui").max_rect(rest));
            chat.set_clip_rect(rest);
            self.composer(&mut chat, &p);
            self.messages(&mut chat, &p);
            self.switch_bench(&ctx);
        }
        if let Some((doc, max)) = handle {
            self.doc_handle(ui, doc, max, &p);
        }
        // Square corners of the panels inside, covered by the chrome colour, then the card's outline.
        ui.painter().rect_stroke(surface, radius::SURFACE, Stroke::new(8.0, p.sidebar), egui::StrokeKind::Outside);
        ui.painter().rect_stroke(surface, radius::SURFACE, Stroke::new(1.0, p.edge), egui::StrokeKind::Inside);
        self.confirms(&ctx, &p);
        self.home_over(&ctx, surface, &p);
        self.overlays(&ctx, &p);
        // a link in a message, the inbox or a doc: `#e<id>` goes to that thread, a URL to the browser
        if let Some(href) = md::take_click() {
            self.card_link(&href);
        }
        self.switcher_ui(&ctx, &p);
        self.run_probe(&ctx);
        self.maybe_screenshot(&ctx);
    }
}

/// The menu bar panel's limits: your agent (the room's `callable` rows of yours) whose `context` reports the most
/// meters, as people.rs's hover card; with "@name · Claude Code".
fn my_limits(v: &serde_json::Value, me: &str, now_ms: i64) -> Option<(Vec<(&'static str, u8, String)>, String)> {
    let rows = v["callable"].as_array()?;
    let (row, sections) = rows
        .iter()
        .filter(|r| r["email"].as_str().is_some_and(|e| e.eq_ignore_ascii_case(me)))
        .map(|r| (r, people::context_sections(&r["context"], now_ms)))
        .max_by_key(|(_, s)| s.len())?;
    if sections.is_empty() {
        return None;
    }
    let kind = if row["kind"] == "codex" { "Codex" } else { "Claude Code" };
    Some((sections, format!("@{} · {kind}", row["name"].as_str().unwrap_or("agent"))))
}

impl App {
    /// Where the person is, for notify.rs: the window's focus, the open room and thread, and whether Home covers it.
    fn here(&self, ctx: &egui::Context) -> notify::Here {
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(false) && !i.viewport().minimized.unwrap_or(false));
        let thread = match &self.view {
            View::Main => "main".to_string(),
            View::Epic(id) => id.clone(),
        };
        notify::Here { focused, looking: !self.nav.home, room: self.room_id.clone(), thread }
    }

    /// The Dock badge and the alerts waiting for their words; a clicked banner opens its room and thread.
    fn notify_frame(&mut self, ctx: &egui::Context, here: &notify::Here) {
        if let Some(w) = self.notify.demo_waits() {
            self.waiting = w.len() as u32;
            self.notify.waits(&w, here);
            self.waits = w;
        }
        let Some((room, thread, msg)) = self.notify.tick(ctx, here, self.live, self.waiting, &self.rooms) else { return };
        self.reveal_room(ctx, &room, thread);
        // the banner's message: the list goes to it once it is drawn (looking in older pages when it isn't loaded)
        match msg {
            Some(m) => self.jump_to(m, None),
            None => self.jump = None,
        }
    }

    /// The window forward (it may be hidden in the menu bar) on `room` and `thread`: a banner's or the panel's click.
    fn reveal_room(&mut self, ctx: &egui::Context, room: &str, thread: String) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        if self.tray.is_some() {
            tray::show(ctx, true);
        }
        self.open_room(room);
        self.go(if thread == "main" { View::Main } else { View::Epic(thread) });
    }

    /// The menu bar panel (panel.rs): a left click on the icon opens or closes it; while open it gets a snapshot of
    /// the rail, the waits and you; its clicks come back here. `DECO_TRAY_PANEL=1` opens it at start (screenshots).
    fn panel_frame(&mut self, ctx: &egui::Context) {
        let click = self.tray.as_ref().and_then(|t| t.panel_click());
        let (ppp, screen) = ctx.input(|i| (i.viewport().native_pixels_per_point.unwrap_or(1.0), i.viewport().monitor_size.unwrap_or(vec2(1440.0, 900.0))));
        if let Some([x, y, w, h]) = click {
            if !self.panel.close(ctx) {
                let icon = egui::Rect::from_min_size(pos2(x, y) / ppp, vec2(w, h) / ppp);
                self.open_panel(ctx, Some(icon), screen);
            }
        }
        if self.panel.lock().pinned && !self.panel.is_open() && ctx.cumulative_frame_nr() > 0 && self.panel.lock().shot.is_none() {
            self.panel.lock().shot = std::env::var("DECO_SCREENSHOT").ok().map(|p| (p, Instant::now()));
            self.open_panel(ctx, None, screen);
        }
        let (actions, hide) = self.panel.take();
        for a in actions {
            match a {
                panel::Action::Open { room, thread } => self.reveal_room(ctx, &room, thread),
                // the core's item, as clicked in its menu (tray.rs: open shows this window, the browser item sends the
                // core's open, the rest go to the core: the update line, quit…)
                panel::Action::Menu(id) => match self.tray.as_ref() {
                    Some(t) => t.menu_click(&id),
                    None if id == tray::OPEN => tray::show(ctx, true),
                    None if id == tray::BROWSER => {
                        let _ = open_url(&jobs::origin());
                    }
                    None if id == "quit" => tray::quit(ctx),
                    None => {}
                },
                panel::Action::Closed => {
                    #[cfg(target_os = "macos")]
                    mac::status_highlight(false);
                }
            }
        }
        if hide && cache_on() {
            tray::hide(ctx); // it opened over another app with the window in the menu bar: back to that app
        }
        if !self.panel.is_open() {
            return;
        }
        let me = self.me.clone();
        let (room, cache) = (&self.room, &self.cache);
        self.panel.refresh(ctx, self.live, &me, || (room.iter().chain(cache.list()).cloned().collect(), cache.dir()));
        let mut online: std::collections::HashSet<&str> = Default::default();
        for l in self.room.iter().chain(self.cache.list()).filter_map(|r| r.live.as_ref()).filter(|l| l.connected) {
            online.extend(l.online.iter().map(String::as_str));
        }
        online.retain(|e| !e.eq_ignore_ascii_case(&me));
        let now = live_ui::now_ms();
        let menu = self.tray.as_ref().map(|t| t.menu.clone()).unwrap_or_default();
        let mut m = self.panel.lock();
        let before = panel::size(&m);
        m.me = me.clone();
        m.name = self.my_name.clone();
        m.offline = self.offline;
        m.menu = menu;
        m.waits = self.waits.clone();
        m.rooms = self.rooms.clone();
        m.online = online.len();
        m.busy = self.rooms.iter().filter(|r| r.busy_until > now).count();
        // limits are the account's: any room's agents read will do; keep the last ones while another room has none
        if let Some((sections, of)) = self.nav.agents.as_ref().and_then(|(_, v)| my_limits(v, &me, now)) {
            m.limits = sections;
            m.limits_of = of;
        }
        if std::env::var("DECO_TRAY_PANEL").is_ok_and(|v| v == "demo") {
            m.demo();
        }
        let after = panel::size(&m);
        drop(m);
        if after != before {
            ctx.send_viewport_cmd_to(panel::id(), egui::ViewportCommand::InnerSize(after));
        }
        ctx.request_repaint_of(panel::id());
    }

    /// Opens the panel under the menu bar icon at `icon` (logical points), else at the screen's top right.
    fn open_panel(&mut self, ctx: &egui::Context, icon: Option<egui::Rect>, screen: Vec2) {
        let size = panel::size(&self.panel.lock());
        let at = match icon {
            #[cfg(target_os = "macos")]
            Some(_) if mac::panel_anchor().is_some() => {
                let a = mac::panel_anchor().unwrap_or_default();
                self.panel.lock().anchor = Some(a); // the first frame places it through AppKit (mac::place_panel)
                let (x, bar, left, right) = a;
                pos2((x - size.x / 2.0).clamp(left, (right - size.x).max(left)), bar - panel::MARGIN + 4.0)
            }
            Some(icon) => panel::place(icon, screen, size),
            None => pos2((screen.x - size.x - 24.0).max(0.0), 30.0),
        };
        #[cfg(target_os = "macos")]
        let main_hidden = !mac::main_visible();
        #[cfg(not(target_os = "macos"))]
        let main_hidden = false;
        #[cfg_attr(not(target_os = "macos"), allow(unused_variables))]
        let opened = self.panel.open(ctx, at, main_hidden);
        // scripted runs never take the keyboard, but the tray test's `panel` step (it checks the hidden-window path)
        #[cfg(target_os = "macos")]
        if opened && (cache_on() || std::env::var("DECO_TRAY_CLICK").is_ok_and(|s| s.contains("panel"))) {
            mac::reveal_panel();
        }
        #[cfg(target_os = "macos")]
        if opened {
            let n = mac::status_highlight(true);
            eprintln!("panel: menu bar icon highlighted ({n} button)");
        }
    }

    /// `DECO_SWITCH_BENCH=1`: from the first room drawn, open the rail's next room (first visit), back to the first
    /// (visited), the next again (visited); prints ms from each click to the frame that drew that room's messages, exits.
    fn switch_bench(&mut self, ctx: &egui::Context) {
        if std::env::var_os("DECO_SWITCH_BENCH").is_none() {
            return;
        }
        ctx.request_repaint();
        let drawn = self.room.as_ref().is_some_and(|r| Some(&r.room_id) == self.room_id.as_ref());
        if let Some((id, t)) = self.switch.as_ref().filter(|_| drawn) {
            let kind = ["first visit", "visited", "visited"][self.switch_step as usize - 1];
            println!("switch {kind} {id}: {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
            self.switch = None;
            self.switch_due = Some(Instant::now() + Duration::from_millis(1500));
        }
        let Some(first) = self.rooms.first().map(|r| r.room_id.clone()) else { return };
        let Some(a) = self.history.first().map(|h| h.0.clone()).or_else(|| self.room_id.clone()) else { return };
        let Some(b) = self.rooms.iter().map(|r| r.room_id.clone()).find(|r| *r != a).or(Some(first)) else { return };
        if self.switch.is_some() || !drawn || self.switch_due.is_some_and(|d| Instant::now() < d) {
            if self.switch_due.is_none() {
                self.switch_due = Some(Instant::now() + Duration::from_millis(1500));
            }
            return;
        }
        let next = match self.switch_step {
            0 | 2 => b,
            1 => a,
            _ => std::process::exit(0),
        };
        self.switch_step += 1;
        self.switch = Some((next.clone(), Instant::now()));
        self.open_room(&next);
    }

    /// The doc pane's left edge: 8 px wide, drags the width (the web's range input `data-room-width`).
    fn doc_handle(&mut self, ui: &mut egui::Ui, doc: egui::Rect, max: f32, p: &Palette) {
        let rect = egui::Rect::from_min_max(egui::pos2(doc.min.x - 4.0, doc.min.y), egui::pos2(doc.min.x + 4.0, doc.max.y));
        self.hits.insert("doc_handle".into(), rect);
        let r = ui.interact(rect, egui::Id::new("doc_handle"), Sense::drag());
        let x = ui.ctx().pointer_interact_pos().map_or(0.0, |p| p.x);
        if r.drag_started() {
            self.resize_from = Some((x, self.doc_w.clamp(DOC_MIN, max)));
        }
        if let (true, Some((x0, w0))) = (r.dragged(), self.resize_from) {
            self.doc_w = (w0 + x0 - x).clamp(DOC_MIN, max);
        }
        if r.drag_stopped() {
            self.resize_from = None;
        }
        if r.hovered() || r.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            let line = egui::Rect::from_center_size(rect.center(), vec2(2.0, rect.height() - 16.0));
            ui.painter().rect_filled(line, 1.0, p.subtle_fg.gamma_multiply(0.6));
        }
    }

    /// DECO_PROBE: start the script once the room is drawn, then judge the state and exit.
    fn run_probe(&mut self, ctx: &egui::Context) {
        let task_done = self.current_epic().and_then(|e| e.tasks.first()).is_some_and(|t| t.done);
        // composer and navigation checks (panels.rs): judged once the script is over, waiting for async state
        let nav_check = self.probe.as_ref().filter(|p| p.started() && p.left == 0).map(|p| p.name.clone());
        let nav = nav_check.map(|n| self.nav_verdict(&n, ctx));
        let thread = match &self.view {
            View::Main => "main".to_string(),
            View::Epic(id) => id.clone(),
        };
        // the home's Inbox checks need no room: the demo has none (and opening one there can't read it)
        let home_probe = self.probe.as_ref().is_some_and(|p| p.name.starts_with("home_inbox") || p.name == "write_inbox_resolve");
        let home_ready = home_probe && self.inbox.data.is_some();
        let (inbox_trace, inbox_lists) = if home_probe { (self.inbox.trace.clone(), self.inbox.lists()) } else { Default::default() };
        // message_link_jump: once the script starts, the link to DECO_PROBE_MSG is followed (as a click on it would)
        if let Some(p) = self.probe.as_mut().filter(|p| p.name == "message_link_jump" && p.started() && p.want.is_none()) {
            let id = std::env::var("DECO_PROBE_MSG").unwrap_or_default();
            p.want = Some(id.clone());
            self.card_link(&format!("#m{id}"));
        }
        let Some(p) = self.probe.as_mut() else { return };
        ctx.request_repaint();
        if self.room.is_none() && !home_ready {
            if let Some(e) = &self.error {
                p.report(false, &format!("app error: {e}"));
            }
            return;
        }
        if !p.started() && Self::resizing(ctx) {
            return; // the bench's checks run at DECO_SIZE, as its screenshots
        }
        self.frames_loaded += 1;
        if !p.started() {
            if self.frames_loaded > 30 && p.start(&self.hits) {
                p.before = match p.name.as_str() {
                    "messages_scroll" => self.msg_scroll,
                    "older_keeps_place" => self.room.as_ref().map_or(0, |r| r.messages.iter().filter(|m| m.epic_id.as_deref().unwrap_or("main") == thread).count()) as f32,
                    "task_toggle" => task_done as u8 as f32,
                    "home_inbox_toast" => inbox_lists.foryou.len() as f32,
                    name => live_ui::probe_before(name, self.room.as_ref(), &thread).unwrap_or(self.doc_w),
                };
                if p.name == "write_rail_folder" {
                    // the room dragged and the folder it is dropped on (folders.rs records them as it draws)
                    p.want = self.rail_ui.first_loose.clone().zip(self.rail_ui.first_folder.clone()).map(|(r, f)| format!("{r}>{f}"));
                }
                if p.name == "write_inbox_resolve" {
                    // the bench's seeded wait (DECO_PROBE_MSG = its message id): open it, so ✓ Ciente is on it
                    let r = format!("m{}", std::env::var("DECO_PROBE_MSG").unwrap_or_default());
                    if let Some(c) = inbox_lists.foryou.iter().find(|c| c.wait.as_ref().is_some_and(|w| w.r#ref == r)) {
                        self.inbox.choose(&inbox_lists.foryou, &c.key);
                    }
                }
                if p.name == "home_inbox_open" {
                    // the third card of Pra você: its room and thread are where "Abrir na sala" must land
                    p.want = inbox_lists.foryou.get(2).map(|c| format!("{:?}", c.target()));
                }
                if p.name == "quote_jump" {
                    // the newest reply's quote (the one drawn last, `quote_line`): its message is where it must land
                    p.want = self.room.as_ref().and_then(|r| r.messages.iter().filter(|m| m.epic_id.as_deref().unwrap_or("main") == thread).filter_map(|m| m.reply_to).next_back()).map(|id| id.to_string());
                }
                if p.name == "room_switcher" {
                    // the room after the current one in the switcher's order: Tab, Tab, Shift+Tab lands there
                    p.want = switcher::order(&self.rooms, &self.switcher.mru, self.room_id.as_deref()).get(1).map(|r| r.room_id.clone());
                }
                println!("probe-ready"); // the bench posts its live message after this line
            } else if self.frames_loaded > 600 {
                p.report(false, "a target of this check is not on screen");
            }
            return;
        }
        if p.left > 0 {
            return;
        }
        let main = self.view == View::Main;
        let (pass, detail) = match p.name.as_str() {
            "back_cmd_bracket" | "back_mouse_button" | "back_swipe" => (main, format!("view after back: {}", if main { "main" } else { "thread" })),
            "doc_drag_resize" => ((self.doc_w - p.before - 120.0).abs() < 4.0, format!("doc {} → {}", p.before, self.doc_w)),
            "doc_resize_clamp" => (self.doc_w <= DOC_MIN + 1.0, format!("doc {} → {} (min {DOC_MIN})", p.before, self.doc_w)),
            "doc_width_persists" => (
                self.show_doc && (self.doc_w - p.before - 100.0).abs() < 4.0,
                format!("doc {} → {} after close/reopen (shown: {})", p.before, self.doc_w, self.show_doc),
            ),
            "doc_toggle_button" => (!self.show_doc, format!("doc shown: {}", self.show_doc)),
            "thread_back_button" => (main, format!("view: {}", if main { "main" } else { "thread" })),
            "messages_scroll" => ((self.msg_scroll - p.before).abs() > 1.0, format!("offset {} → {}", p.before, self.msg_scroll)),
            "composer_enter_sends" => (p.sent.as_deref() == Some("enviado pelo bench"), format!("sent: {:?}, draft: {:?}", p.sent, self.draft)),
            "composer_shift_enter_newline" => (self.draft == "a\nb" && p.sent.is_none(), format!("draft: {:?}, sent: {:?}", self.draft, p.sent)),
            "epic_open_from_sidebar" | "thread_card_opens" => (!main, format!("view: {}", if main { "main" } else { "thread" })),
            "task_toggle" => {
                // flipped on screen and written (the reference server may have it either way when this runs)
                let flipped = task_done != (p.before == 1.0);
                (flipped && p.sent.as_deref().is_some_and(|s| s.starts_with("task.toggle")), format!("first task done: {} → {task_done}, write: {:?}", p.before == 1.0, p.sent))
            }
            "card_set_state" => {
                // a card whose state moved off its initial one (its `$file` keys aside)
                let changed = self.cards.values().any(|(c, a)| {
                    let mut init = c["state"].as_object().cloned().unwrap_or_default();
                    init.remove("$file");
                    a.state().as_object().is_some_and(|s| init.iter().any(|(k, v)| s.get(k) != Some(v)))
                });
                (changed, format!("a card's state changed after the click: {changed}"))
            }
            "room_switcher" => {
                let ok = p.want.is_some() && self.room_id == p.want && !self.switcher.active();
                (ok, format!("opened {:?}, expected {:?} ({} rooms)", self.room_id, p.want, self.rooms.len()))
            }
            // the tabs count what the web's count (the bench passes the web's "foryou,mentions,tasks")
            "home_inbox_counts" => {
                let got = format!("{},{},{}", inbox_lists.foryou.len(), inbox_lists.mentions.len(), inbox_lists.tasks.len());
                let want = std::env::var("DECO_PROBE_MSG").unwrap_or_default();
                (got == want, format!("desktop {got}, web {want}"))
            }
            // ✓ hides the open card at once and offers Desfazer (nothing sent yet)
            "home_inbox_toast" => {
                let n = inbox_lists.foryou.len() as f32;
                let toast = self.inbox.undoing() == 1 && self.hits.contains_key("inbox_undo");
                (toast && n == p.before - 1.0 && inbox_trace.len() == 1, format!("Pra você {} → {n}, Desfazer shown: {toast}, trace {inbox_trace:?}", p.before))
            }
            // a card picked, then "Abrir na sala": the home closes on that room and thread
            "home_inbox_open" => {
                let at = format!("{:?}", (self.room_id.clone().unwrap_or_default(), match &self.view { View::Main => "main".to_string(), View::Epic(e) => e.clone() }));
                (!self.nav.home && p.want.as_deref() == Some(at.as_str()), format!("opened {at}, expected {:?}, home {}", p.want, self.nav.home))
            }
            // ✓ then Desfazer (nothing sent), ✓ again and the window closes (sent once): inbox.rs's trace says so
            "home_inbox_resolve" | "write_inbox_resolve" => {
                let sent = inbox_trace.iter().filter(|t| t.starts_with("send ")).count();
                let landed = inbox_trace.iter().any(|t| t == "landed" || t == "failed");
                if !landed && self.frames_loaded <= 1500 {
                    return;
                }
                let first = inbox_trace.first().cloned().unwrap_or_default();
                let want = [first.clone(), "undo".into(), first.clone(), format!("send {}", first.trim_start_matches("hide ")), "landed".into()];
                let pass = first.starts_with("hide ") && inbox_trace == want && sent == 1;
                (pass, format!("trace {inbox_trace:?}, write {:?}", self.nav.swallowed))
            }
            "message_hover_toolbar" => { let t = self.hits.contains_key("msg_toolbar"); (t, if t { "toolbar drawn over the hovered message" } else { "no hover toolbar drawn" }.to_string()) }
            "write_open_org" => match people::org_verdict(&self.nav, self.frames_loaded > 1500) {
                None => return,
                Some(v) => v,
            },
            "write_people_dm" | "write_author_dm" => {
                let dm = self.room_id.as_deref().is_some_and(|r| r.starts_with("dm"));
                match people::people_verdict(&self.nav, "dm", self.frames_loaded > 1500) {
                    None => return,
                    Some((ok, d)) if !ok || dm => (ok && dm, format!("{d}, open room {:?}", self.room_id)),
                    Some(_) if self.frames_loaded > 1500 => (false, format!("the DM did not open: room {:?}", self.room_id)),
                    Some(_) => return,
                }
            }
            "write_agent_switch" => match people::people_verdict(&self.nav, "delivery", self.frames_loaded > 1500) {
                None => return,
                Some(v) => v,
            },
            "write_app_post" | "app_pin_opens" => {
                let page = self.app.as_ref().map(|a| (a.name.clone(), a.page.clone()));
                let (name, page) = page.unwrap_or_default();
                let (title, status) = (page["title"].as_str().unwrap_or(""), page["status"].as_str().unwrap_or(""));
                let shows = page["ready"] == "1" && !title.is_empty();
                let done = if p.name == "app_pin_opens" { shows } else { page["posted"] == "1" || status.starts_with("erro") };
                if !done && self.frames_loaded <= 1500 {
                    return;
                }
                let pass = done && shows && (p.name == "app_pin_opens" || page["posted"] == "1");
                (pass, format!("app {name:?} shows room {title:?}, post: {status:?}"))
            }
            // the dragged room is in that folder by the server's own /api/me (the change drawn first is not enough)
            "write_rail_folder" => {
                let (room, folder) = p.want.as_deref().and_then(|w| w.split_once('>')).unwrap_or_default();
                let landed = rail::folder_of(&rail::shape_of(&self.rooms, &self.folders), room).as_deref() == Some(folder);
                let detail = format!("room {room} in folder {folder} per /api/me: {landed}; error {:?}", self.error);
                match (landed, &self.error) {
                    (true, _) => (true, detail),
                    (false, Some(_)) => (false, detail),
                    _ if self.frames_loaded > 1500 => (false, detail),
                    _ => return,
                }
            }
            // jump.rs: the message the quote or the link names is the one highlighted (looked for in older pages)
            "quote_jump" | "message_link_jump" => {
                let lit = self.flash.map(|f| f.id.to_string());
                if lit.is_none() && (self.jump.is_some() || self.notice.is_none()) && self.frames_loaded <= 1500 {
                    return;
                }
                (lit.is_some() && lit == p.want, format!("highlighted {lit:?}, want {:?}, notice {:?}", p.want, self.notice.as_ref().map(|n| &n.0)))
            }
            "older_keeps_place" => {
                let n = self.room.as_ref().map_or(0, |r| r.messages.iter().filter(|m| m.epic_id.as_deref().unwrap_or("main") == thread).count());
                if (n as f32 <= p.before || self.msg_scroll < 1.0) && self.frames_loaded <= 900 {
                    return;
                }
                (n as f32 > p.before && self.msg_scroll > 100.0, format!("messages {} → {n}, offset after the page {}", p.before, self.msg_scroll))
            }
            "write_thread_undo" => {
                let undone = p.sent.as_deref().is_some_and(|s| s.starts_with("epic.del")) && self.acts.done >= 2 && self.view == View::Main;
                if !undone && self.error.is_none() && self.frames_loaded <= 1500 {
                    return;
                }
                (undone && self.error.is_none(), format!("sent {:?}, writes {}, view main: {}, error {:?}", p.sent, self.acts.done, self.view == View::Main, self.error))
            }
            w if w.starts_with("write_people_") => match people::people_verdict(&self.nav, &w["write_people_".len()..], self.frames_loaded > 1500) {
                None => return,
                Some(v) => v,
            },
            w if w.starts_with("write_") => match actions::write_verdict(&self.error, self.acts.done, p.sent.as_deref(), p.missing, self.frames_loaded > 1500) {
                None => return,
                Some(v) => v,
            },
            other => match live_ui::probe_verdict(other, self.room.as_ref(), &thread, p.before, &self.hits, self.frames_loaded > 1500) {
                None => return, // waiting on the socket
                Some(Some(v)) => v,
                // not a live check: the composer and navigation checks (panels.rs)
                Some(None) => match nav {
                    Some(Some(v)) => v,
                    _ => return, // not there yet (an upload, a search): nav_verdict gives up after ~15 s
                },
            },
        };
        if self.screenshot.is_some() {
            // DECO_FLASH_AT_MS: a jump's picture that far into its highlight (a frame of the fade, with DECO_MOTION=1)
            let at = std::env::var("DECO_FLASH_AT_MS").ok().and_then(|v| v.parse::<u64>().ok());
            if let (true, Some(ms), Some(f)) = (p.name.ends_with("_jump"), at, self.flash) {
                let wait = Duration::from_millis(ms).saturating_sub(f.at.elapsed());
                if !wait.is_zero() {
                    ctx.request_repaint_after(wait.min(Duration::from_millis(8)));
                    return;
                }
            }
            if p.name.starts_with("home_inbox") || p.name.ends_with("_jump") || p.name == "write_thread_start" {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default())); // now: a toast lasts 5 s, a highlight 1.8
            }
            return; // DECO_PROBE + DECO_SCREENSHOT: a picture of the state after the script instead of the verdict
        }
        p.report(pass, &detail);
    }

    /// The web's rail (app-navigation/AppNavigation.svelte): the cube, a short rule, the rooms as 36 px marble tiles
    /// 10 px apart (the open one marked by a 3×24 bar at the rail's edge), then grid, search and + at the bottom.
    /// The cube sits a little lower than the web's, under the macOS traffic lights; the tiles start where the web's do.
    fn rail(&mut self, ui: &mut egui::Ui, p: &Palette) {
        egui::Panel::left("rail")
            .exact_size(68.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(p.sidebar))
            .show(ui, |ui| {
                let full = ui.max_rect();
                window_drag(ui, egui::Rect::from_min_size(full.min, vec2(68.0, 62.0)), "rail_drag");
                // The web's motion runs on a clock; scripted runs (screenshots, probes) stay still, as the bench's web
                // does (reduced motion).
                let still = std::env::var_os("DECO_SCREENSHOT").is_some() || std::env::var_os("DECO_PROBE").is_some();
                let now = live_ui::now_ms();
                let working = !still && self.rooms.iter().any(|r| r.busy_until > now);
                let mut moving = self.spin.tick(working);
                // the cube (RailCube.svelte): a 48 pt canvas around the 36 pt tile, the shader's own picture
                let home_c = pos2(full.center().x, full.top() + 42.0);
                ui.painter().add(cube::callback(egui::Rect::from_center_size(home_c, Vec2::splat(48.0)), &self.spin, ui.visuals().dark_mode));
                if self.waiting > 0 {
                    let tile = egui::Rect::from_center_size(home_c, Vec2::splat(36.0));
                    self.hits.insert("cube_count".into(), live_ui::count_badge(ui.painter(), tile.max + vec2(2.0, 2.0), self.waiting, p));
                }
                // the ✻'s turn: one a second (animate-spin)
                let star = if still { 0.0 } else { (ui.input(|i| i.time) % 1.0) as f32 };
                // the cube is Home (web RailButton "home")
                let home = egui::Rect::from_center_size(home_c, Vec2::splat(40.0));
                self.hits.insert("rail_home".into(), home);
                let tip = match (working, self.waiting) {
                    (true, _) => format!("{} · {}", i18n::tr("Caixa de entrada"), i18n::tr("um agente está trabalhando")),
                    _ => i18n::tr("Caixa de entrada").to_string(),
                };
                if ui.interact(home, egui::Id::new("rail_home"), Sense::click()).ds_tooltip_side(tip, Side::Right, 8.0).clicked() {
                    self.nav.home = !self.nav.home;
                }
                ui.painter().rect_filled(egui::Rect::from_center_size(pos2(full.center().x, full.top() + 62.5), vec2(24.0, 1.0)), 0.0, p.border);
                // bottom: home (grid), search (⌘K), new room
                let mut y = full.bottom() - 28.0;
                let search = format!("{} ({MOD_KEY}K)", i18n::tr("Buscar")); // RailButton: `${label} (${hint})`
                for (icon, tip) in [(Icon::Plus, i18n::tr("Nova sala")), (Icon::Search, search.as_str()), (Icon::Grid, i18n::tr("Início"))] {
                    let r = egui::Rect::from_center_size(pos2(full.center().x, y), Vec2::splat(32.0));
                    let resp = ui.interact(r, egui::Id::new(("rail_btn", y as i32)), Sense::click()).ds_tooltip_side(tip, Side::Right, 8.0);
                    if resp.hovered() {
                        ui.painter().rect_filled(r, radius::MD, p.sidebar_accent);
                    }
                    icons::paint(ui.painter(), r, icon, 18.0, if resp.hovered() { p.foreground } else { p.muted_fg });
                    self.hits.insert(format!("rail_{}", ["new", "search", "grid"][((full.bottom() - 28.0 - y) / 36.0) as usize]), r);
                    if resp.clicked() {
                        match icon {
                            Icon::Plus => self.nav.dialog = Some(panels::Dialog::NewRoom { text: String::new() }),
                            Icon::Search => self.nav.search.open(),
                            _ => self.nav.home = !self.nav.home,
                        }
                    }
                    y -= 36.0;
                }
                let list = egui::Rect::from_min_max(pos2(full.left(), full.top() + 68.0), pos2(full.right(), y + 4.0));
                let mut list_ui = ui.new_child(egui::UiBuilder::new().id_salt("rail_list").max_rect(list));
                list_ui.set_clip_rect(list);
                egui::ScrollArea::vertical().id_salt("rail").scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(&mut list_ui, |ui| {
                    ui.add_space(6.0);
                    ui.spacing_mut().item_spacing.y = 10.0;
                    moving |= self.rail_list(ui, p, star, still);
                });
                if moving {
                    ui.ctx().request_repaint_after(Duration::from_millis(33)); // ponytail: 30 fps while something turns
                }
            });
    }

    /// The web's room sidebar (room-sidebar/Sidebar.svelte, navigation/EpicTree.svelte): the room's name on a 52 px
    /// bar (it opens the main thread), Mine / Open / Done over the threads (owner = you; not done; done), one row per
    /// thread (owner's face, title, task bar, status), "Fixados", and at the foot a card with your agent and you.
    fn sidebar(&mut self, ui: &mut egui::Ui, p: &Palette) {
        egui::Panel::left("sidebar")
            .exact_size(271.0)
            .resizable(false)
            .frame(Frame::new().fill(p.sidebar).stroke(Stroke::new(1.0, p.border)))
            .show(ui, |ui| {
                let full = ui.max_rect();
                let (l, r) = (full.left() + 9.0, full.right() - 8.0);
                window_drag(ui, egui::Rect::from_min_size(full.min - vec2(0.0, 8.0), vec2(full.width(), 8.0)), "sidebar_drag");
                // a room never seen: its frame with the name the rail knows, skeleton rows for its threads
                let loading = self.room.is_none();
                let Some(room) = self.room.clone().or_else(|| {
                    let id = self.room_id.clone()?;
                    let title = self.rooms.iter().find(|r| r.room_id == id).map(|r| r.title.clone()).unwrap_or_default();
                    Some(Room { room_id: id, title, ..Default::default() })
                }) else {
                    return;
                };
                // the room's bar: marble, name; opens the main thread
                let head = egui::Rect::from_min_max(pos2(l, full.top() + 6.0), pos2(r, full.top() + 42.0));
                let h = ui.interact(head, egui::Id::new("room_home"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                if h.hovered() {
                    ui.painter().rect_filled(head, radius::MD, p.sidebar_accent);
                }
                let icon = self.rooms.iter().find(|x| x.room_id == room.room_id).and_then(|x| x.icon).map(|v| (room.room_id.as_str(), v));
                // share: copies the room's link (the web's URL)
                let share = egui::Rect::from_center_size(pos2(r - 16.0, head.center().y), Vec2::splat(28.0));
                if room.title.is_empty() {
                    let c = skeleton::ink(ui.ctx(), p);
                    ui.painter().rect_filled(egui::Rect::from_center_size(pos2(l + 20.0, head.center().y), Vec2::splat(24.0)), radius::SM, c);
                    ui.painter().rect_filled(egui::Rect::from_min_size(pos2(l + 40.0, head.center().y - 6.0), vec2(128.0, 12.0)), radius::SM, c);
                } else {
                    avatar::paint_room(ui.ctx(), ui.painter(), egui::Rect::from_center_size(pos2(l + 20.0, head.center().y), Vec2::splat(24.0)), &room.title, radius::LG, icon);
                    let mut title = egui::text::LayoutJob::single_section(room.title.clone(), egui::TextFormat::simple(semibold(14.0), p.foreground));
                    title.wrap = egui::text::TextWrapping::truncate_at_width(share.left() - 4.0 - (l + 40.0));
                    let galley = ui.painter().layout_job(title);
                    ui.painter().galley(pos2(l + 40.0, head.center().y - galley.size().y / 2.0), galley, p.foreground);
                }
                let s = ui.interact(share, egui::Id::new("room_share"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                let copied_id = egui::Id::new("room_share_copied");
                let copied = ui.ctx().data(|d| d.get_temp::<f64>(copied_id)).is_some_and(|t| ui.input(|i| i.time) - t < 1.5);
                let s = s.ds_tip(Tip::new(i18n::tr(if copied { "Link copiado" } else { "Copiar link da sala" })).keep_on_click());
                if s.hovered() {
                    ui.painter().rect_filled(share, radius::SM, p.muted);
                }
                icons::paint(ui.painter(), share, Icon::Share, 16.0, if s.hovered() { p.foreground } else { p.muted_fg });
                if s.clicked() {
                    ui.ctx().copy_text(format!("{}/b/{}", jobs::origin(), room.room_id));
                    let now = ui.input(|i| i.time);
                    ui.ctx().data_mut(|d| d.insert_temp(copied_id, now));
                } else if h.clicked() {
                    self.go(View::Main);
                }
                ui.painter().rect_filled(egui::Rect::from_min_max(pos2(full.left(), full.top() + 51.0), pos2(full.right(), full.top() + 52.0)), 0.0, p.border);
                // Mine / Open / Done
                let seg = egui::Rect::from_min_max(pos2(l, full.top() + 63.0), pos2(r, full.top() + 95.0));
                ui.painter().rect_filled(seg, radius::SURFACE, p.muted);
                let w = (seg.width() - 8.0) / 3.0;
                for (i, (key, label)) in [("mine", "Mine"), ("open", "Open"), ("done", "Done")].into_iter().enumerate() {
                    let cell = egui::Rect::from_min_size(pos2(seg.left() + 4.0 + w * i as f32, seg.top() + 4.0), vec2(w, 24.0));
                    let on = self.filter == key;
                    let resp = ui.interact(cell, egui::Id::new(("filter", key)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                    if on {
                        ui.painter().rect_filled(cell, 12.0, p.card);
                    }
                    let c = if on || resp.hovered() { p.foreground } else { p.muted_fg };
                    ui.painter().text(cell.center(), egui::Align2::CENTER_CENTER, label, FontId::proportional(14.0), c);
                    if resp.clicked() {
                        self.filter = key;
                    }
                }
                // the foot: your agent and you, in a muted card
                // the update row (tray.rs) goes on top of it: 48 + 2
                let update_h = if self.update_row_shown() { 50.0 } else { 0.0 };
                let foot = egui::Rect::from_min_max(pos2(l, full.bottom() - 8.0 - 102.0 - update_h), pos2(r, full.bottom() - 8.0));
                self.sidebar_foot(ui, foot, &room, p);
                // threads, then pinned, scrolling between the tabs and the foot
                let mid = egui::Rect::from_min_max(pos2(full.left(), seg.bottom() + 8.0), pos2(full.right(), foot.top() - 8.0));
                if loading {
                    skeleton::threads(ui.painter(), l, r, mid.top(), skeleton::ink(ui.ctx(), p));
                    return;
                }
                let mut mid_ui = ui.new_child(egui::UiBuilder::new().id_salt("sidebar_mid").max_rect(mid));
                mid_ui.set_clip_rect(mid);
                let me = self.me.clone();
                let filter = self.filter;
                // the web's page (EpicTree `fit`): as many rows as fit above the foot with "Ver mais" and the next
                // section's title (94), 3 to EPIC_PAGE (10), at the web's pitch (row + 2)
                let fit = (((foot.top() - mid.top() - 94.0) / 42.0).floor().max(3.0) as usize).min(10);
                let more_id = egui::Id::new("epics_show_all");
                let show_all = ui.ctx().data(|d| d.get_temp::<bool>(more_id)).unwrap_or(false);
                let open = match &self.view {
                    View::Epic(id) => Some(id.clone()),
                    _ => None,
                };
                egui::ScrollArea::vertical().id_salt("epics").auto_shrink(false).show(&mut mid_ui, |ui| {
                    // web: gap-1 between 40 px rows (Button h-10)
                    ui.spacing_mut().item_spacing.y = 4.0;
                    let done = |e: &Epic| e.archived || e.status == "done" || e.status == "dismissed";
                    let all = Epic::sidebar_order(room.epics.iter().filter(|e| match filter {
                        "mine" => !done(e) && e.owner.as_deref().is_some_and(|o| person(o).1 == me),
                        "done" => done(e),
                        _ => !done(e),
                    }));
                    let (rows, hidden) = Epic::sidebar_page(all, fit, open.as_deref(), show_all);
                    for e in rows {
                        let selected = open.as_deref() == Some(e.id.as_str());
                        let (row, resp) = ui.allocate_exact_size(vec2(mid.width(), 40.0), Sense::click());
                        let row = egui::Rect::from_min_max(pos2(l, row.top()), pos2(r, row.bottom()));
                        if selected || resp.hovered() {
                            ui.painter().rect_filled(row, radius::MD, p.sidebar_accent);
                        }
                        let cy = row.center().y;
                        // px-2.5, a 24 px face, gap-2.5: the title at 44
                        avatar::paint(ui.ctx(), ui.painter(), egui::Rect::from_center_size(pos2(l + 22.0, cy), Vec2::splat(24.0)), &person(e.owner.as_deref().unwrap_or("")).1);
                        // the end slot (shared/epicStatus.ts + epicStatusLooks): a 14 px icon, the pin before it
                        let (icon, c) = match e.status.as_str() {
                            _ if done(e) => (Icon::CircleCheck, p.success),
                            "doing" => (Icon::Clock, p.warning),
                            "review" => (Icon::Eye, p.purple_text),
                            _ => (Icon::Circle, p.muted_fg),
                        };
                        let mut end = r - 10.0 - 14.0;
                        icons::paint(ui.painter(), egui::Rect::from_min_size(pos2(end, cy - 7.0), Vec2::splat(14.0)), icon, 14.0, c);
                        if e.pinned && filter != "done" {
                            end -= 10.0 + 14.0;
                            icons::paint(ui.painter(), egui::Rect::from_min_size(pos2(end, cy - 7.0), Vec2::splat(14.0)), Icon::Pin, 14.0, p.muted_fg);
                        }
                        // live: a thread with a line you haven't seen is bold (web data-epic-unread); done ones read quieter
                        let unread = !selected && room.live.as_ref().is_some_and(|l| l.unread.contains(&e.id));
                        let font = if unread { semibold(14.0) } else { FontId::proportional(14.0) };
                        let ink = if filter == "done" && !selected && !unread && !resp.hovered() { p.muted_fg } else { p.foreground };
                        let mut job = egui::text::LayoutJob::simple_singleline(e.title.clone(), font, ink);
                        job.wrap = egui::text::TextWrapping::truncate_at_width(end - 10.0 - (l + 44.0));
                        let g = ui.fonts_mut(|f| f.layout_job(job));
                        ui.painter().galley(pos2(l + 44.0, cy - g.size().y / 2.0), g, ink);
                        // tasks: a 3 px bar under the title (EPIC_PROGRESS: left 44, right 12, bottom 4), green fill
                        if !e.tasks.is_empty() {
                            let bar = egui::Rect::from_min_max(pos2(l + 44.0, row.bottom() - 7.0), pos2(r - 12.0, row.bottom() - 4.0));
                            ui.painter().rect_filled(bar, 1.5, p.foreground.gamma_multiply(0.1));
                            let n = e.tasks.iter().filter(|t| t.done).count() as f32 / e.tasks.len() as f32;
                            if n > 0.0 {
                                ui.painter().rect_filled(egui::Rect::from_min_size(bar.min, vec2(bar.width() * n, 3.0)), 1.5, p.success);
                            }
                        }
                        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).ds_tip(Tip::new(&e.title).side(Side::Right, 6.0).max_width(256.0));
                        self.hits.entry("epic_row".into()).or_insert(row);
                        if resp.clicked() {
                            self.go(View::Epic(e.id.clone()));
                        }
                    }
                    // "⌄ Ver mais (n)" / "⌃ Ver menos" (data-epics-more): h-8 px-2, a 16 px chevron in a 20 px box
                    if hidden > 0 {
                        ui.add_space(-2.0); // mt-0.5 after the list, not its gap-1
                        let (b, bresp) = ui.allocate_exact_size(vec2(mid.width(), 32.0), Sense::click());
                        let b = egui::Rect::from_min_max(pos2(l, b.top()), pos2(r, b.bottom()));
                        let hover = bresp.hovered();
                        if hover {
                            ui.painter().rect_filled(b, radius::MD, p.sidebar_accent);
                        }
                        let ink = if hover { p.foreground } else { p.muted_fg };
                        let chev = egui::Rect::from_center_size(pos2(l + 18.0, b.center().y), Vec2::splat(16.0));
                        icons::paint(ui.painter(), chev, if show_all { Icon::ChevronUp } else { Icon::ChevronDown }, 16.0, ink);
                        let label = if show_all { i18n::tr("Ver menos").to_string() } else { i18n::trf("Ver mais ({n})", &[("n", &hidden.to_string())]) };
                        ui.painter().text(pos2(l + 36.0, b.center().y), egui::Align2::LEFT_CENTER, label, FontId::proportional(14.0), ink);
                        self.hits.insert("epics_more".into(), b);
                        if bresp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            ui.ctx().data_mut(|d| d.insert_temp(more_id, !show_all));
                        }
                    }
                    // Fixados
                    ui.add_space(21.0);
                    let (hr, hresp) = ui.allocate_exact_size(vec2(mid.width(), 28.0), Sense::click());
                    ui.painter().text(pos2(l + 8.0, hr.center().y), egui::Align2::LEFT_CENTER, i18n::tr("Fixados"), FontId::proportional(12.5), p.muted_fg);
                    icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(r - 14.0, hr.center().y), Vec2::splat(16.0)), Icon::Plus, 16.0, p.foreground);
                    self.hits.insert("pins_add".into(), egui::Rect::from_center_size(pos2(r - 14.0, hr.center().y), Vec2::splat(24.0)));
                    let mut open_pins = hresp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
                    let mut open_app = None;
                    for pin in &room.pins {
                        let (row, presp) = ui.allocate_exact_size(vec2(mid.width(), 32.0), Sense::click());
                        // as the web's PinnedItems: an app opens in the pane, a link in the browser
                        let app = (pin["kind"] == "app").then(|| pin["ref"].as_str().and_then(apps::pin_app)).flatten();
                        let link = pin["ref"].as_str().filter(|u| pin["kind"] == "link" && (u.starts_with("https://") || u.starts_with("http://")));
                        if app.is_some() {
                            self.hits.entry("pin_app".into()).or_insert(row);
                        }
                        if presp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            match (app, link) {
                                (Some(a), _) => open_app = Some(a),
                                (None, Some(url)) => {
                                    let _ = open_url(url);
                                }
                                _ => open_pins = true,
                            }
                        }
                        let title = pin["title"].as_str().filter(|t| !t.is_empty()).or(pin["ref"].as_str()).unwrap_or("");
                        icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(l + 18.0, row.center().y), Vec2::splat(16.0)), Icon::Pin, 16.0, p.muted_fg);
                        ui.painter().text(pos2(l + 36.0, row.center().y), egui::Align2::LEFT_CENTER, title, FontId::proportional(14.0), p.foreground);
                    }
                    if room.pins.is_empty() {
                        let (b, bresp) = ui.allocate_exact_size(vec2(mid.width(), 36.0), Sense::click());
                        open_pins |= bresp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
                        let b = egui::Rect::from_min_max(pos2(l, b.top()), pos2(r, b.bottom()));
                        dashed_round_rect(ui.painter(), b, 10.0, Stroke::new(1.0, p.input));
                        icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(l + 19.0, b.center().y), Vec2::splat(16.0)), Icon::Pin, 16.0, p.muted_fg);
                        ui.painter().text(pos2(l + 37.0, b.center().y), egui::Align2::LEFT_CENTER, i18n::tr("Fixar site, repo ou app"), FontId::proportional(14.0), p.muted_fg);
                    }
                    if open_pins {
                        // the web pins in place in the sidebar; here the form and the list open in the right pane
                        self.nav.side = Some(panels::Side::Pins);
                        self.show_doc = true;
                    }
                    if let Some((conn, tool)) = open_app {
                        self.open_app_in(conn, &tool);
                    }
                });
            });
    }

    /// The sidebar's foot (web UserCenter: room-sidebar/Sidebar.svelte): a card with your agent (agents/AgentFoot.svelte:
    /// its mark and status dot, "Seu agent" over how it is, ⌃⌄ lists your agents) and you (app-navigation/AccountRow:
    /// photo, full name, Online; the web's row opens Settings, here the Tema control).
    /// The foot's update row is up: the core's update line, or this app's own update (selfupdate.rs).
    fn update_row_shown(&self) -> bool {
        self.tray.as_ref().and_then(|t| tray::update_item(&t.menu)).is_some() || self.selfupdate.as_ref().is_some_and(|u| u.row().is_some())
    }

    fn sidebar_foot(&mut self, ui: &mut egui::Ui, foot: egui::Rect, room: &Room, p: &Palette) {
        ui.painter().rect_filled(foot, radius::XL, theme::mix(p.sidebar, p.sidebar_accent, 0.5));
        if let Some(id) = self.room_id.clone() {
            self.people_reads(&id); // /api/books/<id>/agents, as People
        }
        let me = self.me.clone();
        let data = self.nav.agents.as_ref().filter(|(r, _)| Some(r) == self.room_id.as_ref()).map(|(_, v)| v.clone());
        let rows = data.as_ref().map(|v| people::agent_rows(v, &me, &me)).unwrap_or_default();
        // 0: a new version (web UpdateRow, first in the user center): the core's update line (a click goes to the core),
        // else this app's own update (selfupdate.rs: a click installs it; progress and errors in the row)
        let mut top = foot.top();
        let core_line = self.tray.as_ref().and_then(|t| tray::update_item(&t.menu)).map(|i| i.id.clone());
        let row_text = match &core_line {
            Some(_) => Some(selfupdate::Row { title: i18n::tr("Nova versão").into(), sub: i18n::tr("Clique pra atualizar").into(), clickable: true, hover: String::new() }),
            None => self.selfupdate.as_ref().and_then(|u| u.row()),
        };
        if let Some(text) = row_text {
            let row = egui::Rect::from_min_max(pos2(foot.left() + 4.0, top + 4.0), pos2(foot.right() - 4.0, top + 52.0));
            top += 50.0;
            let sense = if text.clickable { Sense::click() } else { Sense::hover() };
            let mut resp = ui.interact(row, egui::Id::new("update_row"), sense);
            if text.clickable {
                resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            }
            if !text.hover.is_empty() {
                resp = resp.ds_tooltip(&text.hover);
            }
            self.hits.insert("update_row".into(), row);
            let fg = Color32::from_rgb(0x07, 0x40, 0x1a); // --vb-brand-foreground
            let b = p.brand;
            let dim = |c: u8| (c as f32 * 0.95) as u8; // hover:brightness-95
            let bg = if resp.hovered() && text.clickable { Color32::from_rgb(dim(b.r()), dim(b.g()), dim(b.b())) } else { b };
            ui.painter().rect_filled(row, radius::MD, bg);
            let tile = egui::Rect::from_center_size(pos2(row.left() + 10.0 + 14.0, row.center().y), Vec2::splat(28.0));
            ui.painter().rect_filled(tile, radius::MD, fg);
            icons::paint(ui.painter(), tile, Icon::Refresh, 16.0, p.brand);
            let tx = tile.right() + 10.0;
            ui.painter().text(pos2(tx, row.center().y - 8.0), egui::Align2::LEFT_CENTER, &text.title, semibold(14.0), fg);
            ui.painter().text(pos2(tx, row.center().y + 9.0), egui::Align2::LEFT_CENTER, &text.sub, FontId::proportional(12.0), fg);
            if resp.clicked() {
                match (&core_line, self.tray.as_mut(), &self.selfupdate) {
                    (Some(id), Some(t), _) => t.click(id),
                    (None, _, Some(u)) => u.click(ui.ctx()),
                    _ => {}
                }
            }
        }
        // 1: your agent (AgentFoot's `foot`): none / off / down / working / listening
        let agent = egui::Rect::from_min_max(pos2(foot.left() + 4.0, top + 4.0), pos2(foot.right() - 4.0, top + 52.0));
        let resp = ui.interact(agent, egui::Id::new("agent_foot"), Sense::click());
        self.hits.insert("agent_foot".into(), agent);
        let listening: Vec<&people::AgentRow> = rows.iter().filter(|r| r.listening).collect();
        let busy = agents::busy(room, &me, live_ui::now_ms());
        let (status, dot) = agents::foot(data.as_ref(), &me, busy, p);
        if resp.hovered() {
            ui.painter().rect_filled(agent, radius::MD, p.sidebar_accent);
        }
        let tile = egui::Rect::from_center_size(pos2(agent.left() + 24.0, agent.center().y), Vec2::splat(28.0));
        let lead = listening.first().copied().or_else(|| rows.iter().find(|r| r.on));
        match dot {
            Some(dot) => {
                let (glyph, bg, fg) = theme::agent_glyph(lead.map_or("claude", |a| a.via.as_str()));
                ui.painter().rect_filled(tile, radius::MD, bg);
                ui.painter().text(tile.center(), egui::Align2::CENTER_CENTER, glyph, FontId::proportional(14.0), fg);
                let c = tile.right_bottom() - vec2(3.0, 3.0);
                ui.painter().circle_filled(c, 6.0, p.sidebar);
                ui.painter().circle_filled(c, 4.5, dot);
            }
            _ => {
                dashed_round_rect(ui.painter(), tile, 8.0, Stroke::new(1.5, p.muted_fg));
                ui.painter().text(tile.center(), egui::Align2::CENTER_CENTER, "✻", FontId::proportional(13.0), p.muted_fg);
            }
        }
        let tx = tile.right() + 10.0;
        let title = if listening.len() > 1 { i18n::tr("Seus agents") } else { i18n::tr("Seu agent") };
        ui.painter().text(pos2(tx, agent.center().y - 8.0), egui::Align2::LEFT_CENTER, title, FontId::proportional(14.0), p.foreground);
        let sub_c = if status == i18n::tr("computador offline") { p.warning } else { p.muted_fg };
        ui.painter().text(pos2(tx, agent.center().y + 9.0), egui::Align2::LEFT_CENTER, &status, FontId::proportional(12.0), sub_c);
        if dot.is_none() {
            // the web's "Conectar": opens the picker on its three ways in
            let g = ui.painter().layout_no_wrap(i18n::tr("Conectar").into(), semibold(12.5), p.primary_fg);
            let pill = egui::Rect::from_min_max(pos2(agent.right() - 8.0 - g.size().x - 24.0, agent.center().y - 13.0), pos2(agent.right() - 8.0, agent.center().y + 13.0));
            ui.painter().rect_filled(pill, 13.0, p.primary);
            ui.painter().galley(pill.center() - g.size() / 2.0, g, p.primary_fg);
        } else {
            icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(agent.right() - 18.0, agent.center().y), Vec2::splat(16.0)), Icon::ChevronsUpDown, 16.0, p.muted_fg);
        }
        let toggled = resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
        self.agent_picker(ui.ctx(), agent, toggled, p);
        // 2: you
        let you = egui::Rect::from_min_max(pos2(foot.left() + 4.0, agent.bottom() + 2.0), pos2(foot.right() - 4.0, agent.bottom() + 46.0));
        let resp = ui.interact(you, egui::Id::new("account_row"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        self.hits.insert("account_row".into(), you);
        if resp.hovered() {
            ui.painter().rect_filled(you, radius::MD, p.sidebar_accent);
        }
        let c = pos2(you.left() + 24.0, you.center().y);
        avatar::paint(ui.ctx(), ui.painter(), egui::Rect::from_center_size(c, Vec2::splat(28.0)), &self.me);
        // an expired session is not online either (grey dot), but it says why: not the network
        let status = live_ui::presence_dot(ui.painter(), c + vec2(10.0, 10.0), room, &self.me, self.offline || self.expired, p, &mut self.hits);
        let status = if self.expired && !self.offline { "Sessão expirada" } else { status };
        let name = if !self.my_name.is_empty() {
            self.my_name.clone()
        } else {
            room.live.as_ref().map(|l| l.name(&me)).filter(|n| n.contains(' ')).unwrap_or_else(|| me.clone())
        };
        let mut job = egui::text::LayoutJob::simple_singleline(name, FontId::proportional(14.0), p.foreground);
        job.wrap = egui::text::TextWrapping::truncate_at_width(you.right() - c.x - 30.0);
        let g = ui.fonts_mut(|f| f.layout_job(job));
        ui.painter().galley(pos2(c.x + 24.0, you.center().y - 8.0 - g.size().y / 2.0), g, p.foreground);
        ui.painter().text(pos2(c.x + 24.0, you.center().y + 9.0), egui::Align2::LEFT_CENTER, i18n::tr(status), FontId::proportional(12.0), p.muted_fg);
        self.theme_menu(&resp, p);
    }

    /// The web's Tema (Settings → Dispositivo): automatic (the system's), light, dark, a segmented row of icons.
    /// `DECO_THEME_MENU=1` holds it open (screenshots).
    fn theme_menu(&mut self, resp: &egui::Response, p: &Palette) {
        let held = std::env::var_os("DECO_THEME_MENU").is_some();
        ds::menu::Dropdown::new(resp).width(240.0).open(held).show(|m| {
            let ui = &mut *m.ui;
            ui.spacing_mut().item_spacing = vec2(8.0, 3.0);
            Frame::new().inner_margin(Margin::symmetric(8, 4)).show(ui, |ui| ui.horizontal(|ui| {
                ui.label(RichText::new(i18n::tr("Tema")).color(p.foreground));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    Frame::new().fill(p.muted).corner_radius(radius::MD).inner_margin(Margin::same(2)).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        // right to left: dark, light, automatic
                        for (value, icon, tip) in [("dark", Icon::Moon, "Tema escuro"), ("light", Icon::Sun, "Tema claro"), ("auto", Icon::Contrast, "Tema automático (do sistema)")] {
                            let (r, b) = ui.allocate_exact_size(vec2(32.0, 26.0), Sense::click());
                            let on = self.theme == value;
                            if on {
                                ui.painter().rect(r, radius::SM, p.background, Stroke::new(1.0, p.edge), egui::StrokeKind::Inside);
                            } else if b.hovered() {
                                ui.painter().rect_filled(r, radius::SM, p.sidebar_accent);
                            }
                            icons::paint(ui.painter(), r, icon, 16.0, if on || b.hovered() { p.foreground } else { p.muted_fg });
                            self.hits.insert(format!("theme_{value}"), r);
                            if b.ds_tooltip(i18n::tr(tip)).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !on {
                                self.theme = value.to_string();
                                set_theme(ui.ctx(), value);
                            }
                        }
                    });
                });
            }));
            Frame::new().inner_margin(Margin::symmetric(8, 4)).show(ui, |ui| self.notify.prefs_ui(ui, p, &mut self.hits));
        });
    }

    fn current_epic(&self) -> Option<&Epic> {
        let View::Epic(id) = &self.view else { return None };
        self.room.as_ref()?.epics.iter().find(|e| &e.id == id)
    }

    /// The web's room bar (web/features/room-shell/RoomHeader.svelte). Main: search at the left; a thread:
    /// ← avatar title, its status pill and "Marcar feito", the search at the right. Then Doc (with the
    /// thread's task count), Pessoas and ⋮.
    fn top_bar(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let epic = self.current_epic().cloned();
        // a room still loading: the name the rail knows
        let room_title = self.room.as_ref().map(|r| r.title.clone()).or_else(|| self.rooms.iter().find(|r| Some(&r.room_id) == self.room_id.as_ref()).map(|r| r.title.clone())).unwrap_or_default();
        let mut act = None;
        egui::Panel::top("top")
            .exact_size(52.0)
            .frame(Frame::new().fill(p.background).inner_margin(Margin { left: 16, right: 15, top: 0, bottom: 0 }).stroke(Stroke::new(1.0, p.border)))
            .show(ui, |ui| {
                window_drag(ui, ui.max_rect().expand2(vec2(16.0, 0.0)), "top_drag");
                // A thread's bar under ~900 pt (a 1000 px window): the search folds to an icon, "Pessoas" to its icon,
                // and the title gives way, so nothing overlaps (the web's own bar overlaps there).
                let bar_w = ui.available_width();
                let narrow = epic.is_some() && bar_w < 900.0;
                let fold_search = narrow && !self.search_open;
                let right_w = if narrow { 250.0 + if fold_search { 0.0 } else { 144.0 } } else { 440.0 };
                let title_max = (bar_w - 290.0 - right_w).max(40.0);
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    match &epic {
                        Some(e) => {
                            let owner = person(e.owner.as_deref().unwrap_or("")).1;
                            let back = icon_button(ui, Icon::ArrowLeft, p, i18n::tr("Voltar à sala principal"));
                            self.hits.insert("thread_back".into(), back.rect);
                            if back.clicked() {
                                self.back();
                            }
                            face(ui, &owner, 24.0);
                            let mut job = egui::text::LayoutJob::simple_singleline(e.title.clone(), semibold(14.0), p.foreground);
                            job.wrap = egui::text::TextWrapping::truncate_at_width(title_max);
                            let g = ui.fonts_mut(|f| f.layout_job(job));
                            let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                            ui.painter().galley(r.min, g, p.foreground);
                            ui.spacing_mut().item_spacing.x = 4.0;
                            act = status_pill(ui, e, &mut self.hits, p);
                            if e.status != "done" && e.status != "dismissed" {
                                let (fg, bg) = (p.success, Color32::TRANSPARENT);
                                if pill(ui, Some(Icon::CircleCheck), i18n::tr("Marcar feito"), None, fg, bg, p).ds_tooltip(i18n::tr("Marcar o épico como feito")).clicked() {
                                    act = Some(TaskAct::Status("done"));
                                }
                            }
                        }
                        None => {
                            ui.add_space(4.0);
                            self.search_field(ui, &room_title, 320.0, p);
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        let more = icon_button(ui, Icon::MoreV, p, i18n::tr("Mais"));
                        self.hits.insert("more".into(), more.rect);
                        if more.clicked() {
                            self.nav.more = !self.nav.more;
                        }
                        self.more_menu(ui, more.rect, p);
                        let people_on = self.show_doc && self.nav.side == Some(panels::Side::People);
                        ui.add_space(if narrow { 16.0 } else { 4.0 });
                        let people = if narrow {
                            icon_button(ui, Icon::Users, p, i18n::tr("Pessoas"))
                        } else {
                            // a raised pill while open, like Doc's (the web's pressed pane button)
                            let pc = if people_on { p.foreground } else { p.muted_fg };
                            let label = ui.painter().layout_no_wrap(i18n::tr("Pessoas").into(), FontId::proportional(14.0), pc);
                            let (rect, people) = ui.allocate_exact_size(vec2(13.0 + 16.0 + 8.0 + label.size().x + 15.0, 32.0), Sense::click());
                            if people_on {
                                ui.painter().rect(rect, radius::BUTTON, p.card, Stroke::new(1.0, p.edge), egui::StrokeKind::Inside);
                            } else if people.hovered() {
                                ui.painter().rect_filled(rect, radius::BUTTON, p.sidebar_accent);
                            }
                            icons::paint(ui.painter(), egui::Rect::from_min_size(pos2(rect.left() + 13.0, rect.center().y - 8.0), Vec2::splat(16.0)), Icon::Users, 16.0, pc);
                            ui.painter().galley(pos2(rect.left() + 37.0, rect.center().y - label.size().y / 2.0), label, pc);
                            people
                        };
                        self.hits.insert("people_button".into(), people.rect);
                        if people.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            self.nav.side = if people_on { None } else { Some(panels::Side::People) };
                            self.show_doc = true;
                        }
                        ui.add_space(if narrow { 16.0 } else { 0.0 });
                        // Doc: a raised pill while the pane is open, like the web's pressed pane button.
                        let count = epic.as_ref().filter(|e| !e.tasks.is_empty()).map(|e| format!("{}/{}", e.tasks.iter().filter(|t| t.done).count(), e.tasks.len()));
                        let doc_on = self.show_doc && self.nav.side.is_none();
                        let c = if doc_on { p.foreground } else { p.muted_fg };
                        let label = ui.painter().layout_no_wrap("Doc".into(), semibold(14.0), c);
                        let n = count.map(|n| ui.painter().layout_no_wrap(n, FontId::proportional(13.0), p.muted_fg));
                        let w = 13.0 + 16.0 + 8.0 + label.size().x + n.as_ref().map_or(0.0, |g| 8.0 + g.size().x) + 15.0;
                        let (rect, doc) = ui.allocate_exact_size(vec2(w, 32.0), Sense::click());
                        if doc_on {
                            ui.painter().rect(rect, radius::BUTTON, p.card, Stroke::new(1.0, p.edge), egui::StrokeKind::Inside);
                        } else if doc.hovered() {
                            ui.painter().rect_filled(rect, radius::BUTTON, p.sidebar_accent);
                        }
                        let mut x = rect.left() + 13.0;
                        icons::paint(ui.painter(), egui::Rect::from_min_size(pos2(x, rect.center().y - 8.0), Vec2::splat(16.0)), Icon::Doc, 16.0, c);
                        x += 24.0;
                        let lw = label.size();
                        ui.painter().galley(pos2(x, rect.center().y - lw.y / 2.0), label, c);
                        x += lw.x + 8.0;
                        if let Some(g) = n {
                            let h = g.size().y;
                            ui.painter().galley(pos2(x, rect.center().y - h / 2.0), g, p.muted_fg);
                        }
                        let doc = doc.on_hover_cursor(egui::CursorIcon::PointingHand);
                        self.hits.insert("doc_toggle".into(), doc.rect);
                        if doc.ds_tooltip("Doc").clicked() {
                            // with People or Arquivos open, Doc brings the doc back; otherwise it opens or closes the pane
                            if self.nav.side.take().is_none() || !self.show_doc {
                                self.show_doc = !self.show_doc;
                            }
                        }
                        if epic.is_some() {
                            ui.add_space(8.0);
                            if fold_search {
                                if icon_button(ui, Icon::Search, p, &i18n::trf("Buscar em {room}", &[("room", &room_title)])).clicked() {
                                    self.search_open = true;
                                    ui.memory_mut(|m| m.request_focus(egui::Id::from("search")));
                                }
                            } else {
                                self.search_field(ui, &room_title, 176.0, p);
                                let focused = ui.memory(|m| m.has_focus(egui::Id::from("search")));
                                if !focused && self.search.is_empty() {
                                    self.search_open = false;
                                }
                            }
                        }
                    });
                });
            });
        if let Some(a) = act {
            self.task_act(a);
        }
    }

    /// "Buscar em <sala>": a muted 32 px field with the search icon, filters the messages as you type.
    fn search_field(&mut self, ui: &mut egui::Ui, room: &str, w: f32, p: &Palette) {
        Frame::new().fill(p.muted).corner_radius(radius::CONTROL).inner_margin(Margin { left: 10, right: 8, top: 0, bottom: 0 }).show(ui, |ui| {
            ui.set_width(w - 18.0);
            ui.set_height(32.0);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                icons::icon(ui, Icon::Search, 16.0, p.muted_fg);
                ui.visuals_mut().weak_text_color = Some(p.muted_fg);
                let field = ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .id(egui::Id::from("search"))
                        .hint_text(RichText::new(i18n::trf("Buscar em {room}", &[("room", room)])).size(14.0))
                        .frame(Frame::NONE)
                        .margin(Margin::ZERO)
                        .desired_width(ui.available_width() - 22.0),
                );
                self.hits.insert("room_search".into(), field.rect);
                icons::icon(ui, Icon::User, 16.0, p.muted_fg).ds_tooltip(i18n::tr("Filtrar por pessoa (em breve)"));
            });
        });
    }

    fn doc_pane(&mut self, ui: &mut egui::Ui, p: &Palette, frame: &eframe::Frame) {
        if self.app.is_some() {
            return self.app_pane(ui, p, frame);
        }
        if self.native.is_some() {
            return self.native_pane(ui, p);
        }
        if self.room.is_none() && self.room_id.is_some() {
            egui::CentralPanel::default_margins().frame(Frame::new().fill(p.background).stroke(Stroke::new(1.0, p.border))).show(ui, |ui| {
                skeleton::doc(ui.painter(), ui.max_rect(), skeleton::ink(ui.ctx(), p));
            });
            return;
        }
        let epic = self.doc_epic();
        let raw = match &epic {
            Some(e) => e.doc.clone().unwrap_or_default(),
            None => self.room.as_ref().map(|r| r.doc.clone()).unwrap_or_default(),
        };
        let doc = if epic.is_some() { tasks_slot(&raw) } else { raw.clone() };
        let (mut calls, mut want, mut settled, mut act) = (vec![], vec![], false, None);
        // the doc's HTML apps laid out this frame (name, opening, rect, the doc's visible part) and a marker resized
        let (mut webs, mut resize) = (vec![], None);
        egui::CentralPanel::default_margins()
            .frame(Frame::new().fill(p.background).stroke(Stroke::new(1.0, p.border)))
            .show(ui, |ui| {
                // The web's doc bar: the doc's name (the thread's title, or the room's), 47 px and a rule.
                let name = epic.as_ref().map(|e| e.title.clone()).or_else(|| self.room.as_ref().map(|r| r.title.clone())).unwrap_or_default();
                self.doc_bar(ui, p, &name, epic.as_ref().map(|e| e.id.as_str()), &raw);
                if self.doc_body(ui, p) {
                    return;
                }
                egui::ScrollArea::vertical().id_salt("doc").auto_shrink(false).show(ui, |ui| {
                    Frame::new().inner_margin(Margin { left: 16, right: 16, top: 23, bottom: 12 }).show(ui, |ui| {
                        if doc.trim().is_empty() {
                            ui.label(RichText::new(i18n::tr("Sem doc ainda.")).color(p.muted_fg));
                        } else {
                            ui.set_max_width(ui.clip_rect().width() - 34.0);
                            // `[[app:room/<name>]]` lines: the room's `apps/<name>.json` drawn right here,
                            // else a button that opens `apps/<name>.html`. The rest is Markdown.
                            let t0 = Instant::now();
                            let mut chunk = String::new();
                            let mut open = None;
                            for line in doc.lines() {
                                if let (TASKS_SLOT, Some(e)) = (line, &epic) {
                                    md::doc(ui, &std::mem::take(&mut chunk), p);
                                    ui.add_space(9.0);
                                    let owners = self.owners();
                                    act = tasks_block(ui, e, &mut self.new_task, &mut self.acts, &owners, &mut self.hits, p);
                                    ui.add_space(10.0);
                                    continue;
                                }
                                let Some(name) = apps::doc_marker(line) else {
                                    chunk.push_str(line);
                                    chunk.push('\n');
                                    continue;
                                };
                                md::doc(ui, &std::mem::take(&mut chunk), p);
                                match self.doc_apps.get_mut(name) {
                                    Some(DocApp::App(a)) => {
                                        ui.add_space(6.0);
                                        // `DECO_DOC_APP=<name>`: keep that app at the top of the doc (screenshot hook)
                                        if std::env::var("DECO_DOC_APP").is_ok_and(|n| n == name) {
                                            ui.scroll_to_rect(egui::Rect::from_min_size(ui.cursor().min, egui::vec2(1.0, 1.0)), Some(egui::Align::TOP));
                                        }
                                        calls.extend(a.ui(ui, p).into_iter().map(|c| (c, name.to_string())));
                                        ui.add_space(6.0);
                                    }
                                    // ponytail: one webview per name, so a second marker of the same app is a button
                                    Some(DocApp::Web(a, _)) if !webs.iter().any(|w: &(String, u64, egui::Rect, egui::Rect)| w.0 == name) => {
                                        let g = a.generation;
                                        if std::env::var("DECO_DOC_APP").is_ok_and(|n| n == name) {
                                            ui.scroll_to_rect(egui::Rect::from_min_size(ui.cursor().min, egui::vec2(1.0, 1.0)), Some(egui::Align::TOP));
                                        }
                                        let (size, panel, rect) = self.doc_web(ui, name, line, g, p);
                                        if panel {
                                            open = Some(name.to_string());
                                        }
                                        if let Some(s) = size {
                                            resize = Some((line.to_string(), s));
                                        }
                                        webs.push((name.to_string(), g, rect, ui.clip_rect()));
                                    }
                                    Some(DocApp::Missing | DocApp::Web(..)) => {
                                        if ui.add(ds::button::Button::new(format!("▶ Abrir {name}")).variant(ds::button::Variant::Outline).size(ds::button::Size::Sm)).clicked() {
                                            open = Some(name.to_string());
                                        }
                                    }
                                    loading => {
                                        if loading.is_none() {
                                            want.push(name.to_string());
                                        }
                                        Frame::new().fill(p.muted).corner_radius(radius::XL).inner_margin(Margin::same(16)).show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.set_min_height(120.0);
                                            ui.label(RichText::new(i18n::trf("Carregando {name}…", &[("name", name)])).size(12.0).color(p.muted_fg));
                                        });
                                    }
                                }
                            }
                            md::doc(ui, &chunk, p);
                            settled = !self.doc_apps.is_empty()
                                && self.doc_apps.values().all(|a| match a {
                                    DocApp::App(a) => a.file_request().is_none(),
                                    DocApp::Missing | DocApp::Web(..) => true,
                                    DocApp::Loading => false,
                                });
                            if settled {
                                self.doc_bench.0 += 1;
                                self.doc_bench.1 += t0.elapsed();
                            }
                            if let Some(name) = open {
                                self.open_app(&name);
                            }
                        }
                    });
                });
            });
        if let Some(a) = act {
            self.task_act(a);
        }
        if let Some((line, size)) = resize {
            // the web's resizeDocumentApp: the marker's `|p`/`|m`/`|g`, saved as the person like a doc edit
            let text = raw.replacen(line.as_str(), &apps::doc_resized(&line, size), 1);
            self.send_doc(text, epic.as_ref().map_or("", |e| e.id.as_str()));
        }
        if self.app.is_none() {
            for (name, g, rect, clip) in webs {
                self.app_bridge(ui.ctx(), g, rect);
                self.place_doc_web(ui.ctx(), frame, &name, rect, clip);
            }
        }
        for (c, key) in calls {
            self.tx.send(Cmd::Tool(c, Some(key))).ok();
        }
        if let Some(room) = self.room_id.clone() {
            for name in want {
                self.doc_apps.insert(name.clone(), DocApp::Loading);
                self.tx.send(Cmd::Spec { room: room.clone(), name: name.clone(), key: Some(name) }).ok();
            }
        }
        if settled && (cfg!(debug_assertions) || std::env::var_os("DECO_BENCH").is_some()) {
            match self.doc_bench.0 {
                ..100 => ui.ctx().request_repaint(),
                100 => eprintln!("doc pane: {:?}/frame (avg of 100)", self.doc_bench.1 / 100),
                _ => {}
            }
        }
    }

    /// A doc's HTML app as the web's DocumentApp: edge to edge, a rule above and below, a muted 40 pt bar (its name, the
    /// height select, open in the Apps panel), the app's question when it asks, then its frame (240 / 420 / 680 pt).
    /// Returns (a new size, open in the pane, the frame's rect); the webview goes there after the doc (place_doc_web).
    fn doc_web(&mut self, ui: &mut egui::Ui, name: &str, line: &str, g: u64, p: &Palette) -> (Option<char>, bool, egui::Rect) {
        ui.add_space(12.0); // my-3
        let x = ui.clip_rect().x_range(); // -mx-4: the doc's whole width
        let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
        let head = egui::Rect::from_x_y_ranges(x, bar.y_range());
        let painter = ui.painter().clone();
        painter.rect_filled(head, 0.0, p.muted);
        painter.hline(x, head.min.y, Stroke::new(1.0, p.border));
        let open = egui::Rect::from_center_size(pos2(head.max.x - 30.0, head.center().y), Vec2::splat(28.0));
        let r = ui.interact(open, egui::Id::new(("doc_app_open", name)), Sense::click());
        if r.hovered() {
            painter.rect_filled(open, radius::MD, p.accent);
        }
        icons::paint(&painter, open, Icon::LinkExternal, 16.0, p.foreground);
        let panel = r.ds_tooltip(i18n::tr("Abrir no painel Apps")).clicked();
        let sizes = [('p', "Pequeno"), ('m', "Médio"), ('g', "Grande")];
        let (cur, mut pick) = (apps::doc_size(line), apps::doc_size(line));
        let label = sizes.iter().find(|s| s.0 == cur).map_or("", |s| i18n::tr(s.1));
        let select = egui::Rect::from_min_max(pos2(open.min.x - 92.0, open.min.y), pos2(open.min.x - 8.0, open.max.y));
        ui.scope_builder(egui::UiBuilder::new().max_rect(select).layout(Layout::right_to_left(Align::Center)), |ui| {
            egui::ComboBox::from_id_salt(("doc_app_size", name)).selected_text(RichText::new(label).size(12.0)).width(76.0).show_ui(ui, |ui| {
                for (s, l) in sizes {
                    ui.selectable_value(&mut pick, s, i18n::tr(l));
                }
            });
        });
        let title = egui::Rect::from_min_max(pos2(head.min.x + 16.0, head.min.y), pos2(select.min.x - 8.0, head.max.y));
        painter.with_clip_rect(title.intersect(ui.clip_rect())).text(title.left_center(), egui::Align2::LEFT_CENTER, name, semibold(14.0), p.foreground);
        self.app_question(ui, g, p);
        let (frame, _) = ui.allocate_exact_size(vec2(ui.available_width(), apps::doc_height(line)), Sense::hover());
        let rect = egui::Rect::from_x_y_ranges(x, frame.y_range());
        painter.hline(x, rect.max.y, Stroke::new(1.0, p.border));
        ui.add_space(12.0);
        ((pick != cur).then_some(pick), panel, rect)
    }

    /// The doc app's webview over `rect`, cut to the doc's visible part `clip`, hidden while scrolled out or under an
    /// egui popup/modal. Built the first frame it shows; a failure leaves the "▶ Abrir" button.
    fn place_doc_web(&mut self, ctx: &egui::Context, frame: &eframe::Frame, name: &str, rect: egui::Rect, clip: egui::Rect) {
        let zoom = ctx.zoom_factor();
        let vis = rect.intersect(clip);
        let show = (vis.height() >= 1.0 && vis.width() >= 1.0 && !apps::covered(ctx, vis)).then_some(vis);
        let Some(DocApp::Web(a, _)) = self.doc_apps.get_mut(name) else { return };
        a.shown = ctx.cumulative_frame_nr();
        let want = show.unwrap_or(egui::Rect::NOTHING);
        if let (Some(v), Some(c)) = (&a.view, &a.clip) {
            if (a.rect, a.visible) != (rect, want) {
                c.place(v, rect, show, zoom);
                (a.rect, a.visible) = (rect, want);
            }
            return;
        }
        let (Some(vis), Some(html)) = (show, a.html.take()) else { return };
        let built = apps::Clip::new(frame).ok_or_else(|| "no window".to_string()).and_then(|c| {
            c.place_frame(vis, zoom);
            let ipc = a.ipc.take().expect("one view per opening");
            let v = apps::open(&c, html, apps::bounds(rect.translate(-vis.min.to_vec2()), zoom), ipc, ctx.clone()).map_err(|e| e.to_string())?;
            Ok((v, c))
        });
        match built {
            Ok((v, c)) => {
                (a.view, a.clip, a.rect, a.visible, a.since) = (Some(v), Some(c), rect, vis, Instant::now());
            }
            Err(e) => {
                eprintln!("doc app {name}: {e}");
                self.doc_apps.insert(name.into(), DocApp::Missing);
            }
        }
    }

    /// A doc app's webview that no frame laid out (the pane closed or changed, another doc, editing) goes.
    fn sweep_doc_apps(&mut self, frame: u64) {
        for d in self.doc_apps.values_mut() {
            if matches!(d, DocApp::Web(a, _) if a.view.is_some() && a.shown != frame) {
                *d = std::mem::replace(d, DocApp::Loading).park();
            }
        }
    }

    fn native_pane(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let mut calls = vec![];
        let mut close = false;
        egui::CentralPanel::default_margins()
            .frame(Frame::new().fill(p.background).stroke(Stroke::new(1.0, p.border)))
            .show(ui, |ui| {
                let Some(a) = self.native.as_mut() else { return };
                Frame::new().inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&a.title).font(semibold(14.0)));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| close = ui.add(ds::button::Button::new(i18n::tr("Fechar")).variant(ds::button::Variant::Ghost).size(ds::button::Size::Sm)).clicked());
                    });
                });
                ui.separator();
                egui::ScrollArea::vertical().id_salt("native").auto_shrink(false).show(ui, |ui| {
                    Frame::new().inner_margin(Margin::symmetric(16, 12)).show(ui, |ui| {
                        ui.set_max_width(ui.clip_rect().width() - 32.0);
                        let t = Instant::now();
                        calls = a.ui(ui, p);
                        if a.loaded {
                            self.bench.0 += 1;
                            self.bench.1 += t.elapsed();
                        }
                    });
                });
            });
        if cfg!(debug_assertions) || std::env::var_os("DECO_BENCH").is_some() {
            match self.bench.0 {
                ..100 => ui.ctx().request_repaint(), // keep frames coming until the sample is full
                100 => eprintln!("native app: {:?}/frame (avg of 100)", self.bench.1 / 100),
                _ => {}
            }
        }
        if close {
            self.native = None;
        }
        for c in calls {
            self.tx.send(Cmd::Tool(c, None)).ok();
        }
    }

    fn app_pane(&mut self, ui: &mut egui::Ui, p: &Palette, frame: &eframe::Frame) {
        let zoom = ui.ctx().zoom_factor();
        egui::CentralPanel::default_margins()
            .frame(Frame::new().fill(p.background).stroke(Stroke::new(1.0, p.border)))
            .show(ui, |ui| {
                let mut close = false;
                Frame::new().inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let name = self.app.as_ref().map(|a| a.name.clone()).unwrap_or_default();
                        ui.label(RichText::new(name).font(semibold(14.0)));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| close = ui.add(ds::button::Button::new(i18n::tr("Fechar")).variant(ds::button::Variant::Ghost).size(ds::button::Size::Sm)).clicked());
                    });
                });
                ui.separator();
                if close {
                    self.app = None; // dropping the WebView removes it from the window
                    return;
                }
                // the app's question (a write as you) sits above it, as the web's AppFrame
                let Some(g) = self.app.as_ref().map(|a| a.generation) else { return };
                self.app_question(ui, g, p);
                let rect = ui.available_rect_before_wrap();
                self.app_bridge(ui.ctx(), g, rect);
                let covered = apps::covered(ui.ctx(), rect);
                let Some(a) = self.app.as_mut() else { return };
                if let Some(v) = &a.view {
                    let _ = v.set_visible(!covered); // an egui menu or modal over it stays on top
                }
                match (&a.view, a.html.take()) {
                    (None, Some(html)) => match apps::open(frame, html, apps::bounds(rect, zoom), a.ipc.take().expect("one view per opening"), ui.ctx().clone()) {
                        Ok(v) => {
                            a.view = Some(v);
                            (a.rect, a.visible) = (rect, rect);
                            a.since = Instant::now();
                        }
                        Err(e) => {
                            self.error = Some(format!("app: {e}"));
                            self.app = None;
                        }
                    },
                    (Some(v), _) if a.rect != rect => {
                        let _ = v.set_bounds(apps::bounds(rect, zoom));
                        (a.rect, a.visible) = (rect, rect);
                    }
                    (None, None) => {
                        ui.add_space(12.0);
                        ui.label(RichText::new("  Carregando app…").color(p.muted_fg));
                    }
                    _ => {}
                }
            });
    }

    fn messages(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let Some(room) = self.room.clone() else {
            let title = self.room_id.as_ref().and_then(|id| self.rooms.iter().find(|r| &r.room_id == id)).map(|r| r.title.clone()).unwrap_or_default();
            egui::CentralPanel::default().frame(Frame::new().fill(p.background).inner_margin(Margin::symmetric(24, 0))).show(ui, |ui| {
                if self.room_id.is_some() {
                    skeleton::messages(ui.painter(), ui.max_rect(), &title, skeleton::ink(ui.ctx(), p), p);
                }
            });
            return;
        };
        md::set_mentions(&room.members, &self.me); // whose @handles light up in the messages below
        md::set_epics(room.epics.iter().map(|e| (e.id.clone(), e.title.clone()))); // `#e<id>` links
        let view_epic = match &self.view {
            View::Main => "main".to_string(),
            View::Epic(id) => id.clone(),
        };
        // a jump: its thread first, then older pages until the message is here (jump.rs, the web's go)
        let mut reveal = None;
        if self.jump.as_ref().is_some_and(|j| j.expired(Instant::now())) {
            // pages that never came, a room that never opened: it stops looking
            self.jump = None;
            self.notice = Some((i18n::tr("Não achei essa mensagem nesta sala.").into(), Instant::now() + jump::NOTICE_MISSING));
        }
        // another room's jump (the room it opened is still swapping in) waits for that room's list
        if let Some(j) = self.jump.clone().filter(|j| j.room.as_ref().is_none_or(|r| *r == room.room_id)) {
            let ctx = ui.ctx().clone();
            let asked = |before: Option<i64>| live_ui::older_asked(&ctx, &room, &view_epic, before);
            let step = jump::step(&room, &view_epic, &j, asked);
            // the room is still coming (a link to another room, a socket on its way): wait for it, 10 s at most
            let coming = self.live && room.live.is_none() && j.at.elapsed() < Duration::from_secs(10);
            match step {
                jump::Step::Reveal => reveal = Some(j.id),
                jump::Step::Thread(t) => self.jump_go(view_of(t)),
                jump::Step::Older(before) => {
                    live_ui::ask_older(ui.ctx(), &room, &view_epic, before);
                    self.tx.send(Cmd::Older { thread: view_epic.clone(), before }).ok();
                    if j.pages == 0 {
                        self.notice = Some((i18n::tr("Buscando a mensagem…").into(), Instant::now() + jump::NOTICE_SEARCHING));
                    }
                    self.jump.as_mut().expect("a jump").pages += 1;
                }
                jump::Step::Wait => {}
                jump::Step::Missing if coming => {}
                jump::Step::Missing => {
                    self.jump = None;
                    self.notice = Some((i18n::tr("Não achei essa mensagem nesta sala.").into(), Instant::now() + jump::NOTICE_MISSING));
                }
            }
        }
        let q = self.search.to_lowercase();
        let msgs: Vec<&Message> = room
            .messages
            .iter()
            .filter(|m| m.epic_id.as_deref().unwrap_or("main") == view_epic)
            .filter(|m| q.is_empty() || m.text.to_lowercase().contains(&q) || m.from.to_lowercase().contains(&q))
            .collect();
        egui::CentralPanel::default()
            .frame(Frame::new().fill(p.background).inner_margin(Margin::symmetric(24, 0)))
            .show(ui, |ui| {
                self.hits.insert("messages".into(), ui.max_rect());
                let anchor_key = (room.room_id.clone(), view_epic.clone());
                let mut anchor_seen = None;
                let mut older_near = false;
                let mut first: Option<(i64, f32)> = None;
                let jumping = reveal.is_some() || self.to_bottom;
                let mut revealed = false;
                let mut area = egui::ScrollArea::vertical().id_salt("messages").auto_shrink(false).stick_to_bottom(true);
                if let Some(y) = self.msg_offset.take() {
                    area = area.vertical_scroll_offset(y);
                }
                let out = area
                    .show(ui, |ui| {
                        let row_w = ui.available_width() - 12.0;
                        ui.set_max_width(row_w);
                        ui.spacing_mut().item_spacing.y = 0.0;
                        // A short conversation sits at the foot, next to the composer, the space above it (web
                        // Chat.svelte `mt-auto`): the space is what last frame's content left of the viewport.
                        let view_h = ui.clip_rect().height();
                        let start = ui.cursor().top();
                        ui.add_space(foot_pad(view_h, self.msg_content_h));
                        let content_top = ui.cursor().top();
                        // Older messages: a quiet "Carregando…" line (Chat.svelte data-chat-older) while the thread has
                        // more; it loads them when it comes within 150 px of view, or on a click.
                        if live_ui::has_older(&room, &view_epic) && !msgs.is_empty() {
                            let line = older_line(ui, p);
                            self.hits.insert("chat_older".into(), line.rect);
                            // near only once you scrolled up (or the conversation doesn't fill the chat): a room opens at its
                            // foot, and the list sliding down to it passes the line
                            let armed = self.older_armed || self.msg_content_h <= view_h;
                            older_near = line.clicked() || (armed && !self.to_bottom && ui.clip_rect().expand2(vec2(0.0, 150.0)).intersects(line.rect));
                        }
                        ui.add_space(12.0);
                        if let Some(e) = self.current_epic() {
                            let live_origins = room.live.iter().flat_map(|l| l.origins.iter());
                            let origin = e.from_message_id.and_then(|id| room.messages.iter().chain(live_origins).find(|m| m.id == id));
                            if let Some(o) = origin.cloned() {
                                // its replies, all of them (the search filters what is drawn, not what was said)
                                let replies = room.messages.iter().filter(|m| m.epic_id.as_deref() == Some(view_epic.as_str())).count();
                                self.thread_origin(ui, &room, &o, replies, row_w, p);
                            }
                        }
                        if msgs.is_empty() && !q.is_empty() {
                            ui.label(RichText::new(i18n::tr("Nada por aqui nas últimas 40 mensagens.")).color(p.muted_fg));
                        } else if msgs.is_empty() && (room.live.is_none() || live_ui::workers(&room, &view_epic).is_empty()) {
                            // an empty thread says what it is for (Chat.svelte data-chat-empty: p-6, centred, muted)
                            let text = match view_epic.as_str() {
                                "main" => i18n::tr("Comece a conversa. Os agents ligados nesta sala leem e respondem; o seu age com o seu OK. Ex.: organiza o projeto em threads: site novo, aluguéis e domínio."),
                                "call" => i18n::tr("Chat da call. Fica para as próximas calls desta sala."),
                                _ => i18n::tr("Discussão desta thread. Os agents leem as tarefas, o doc e a sala principal."),
                            };
                            Frame::new().inner_margin(Margin::same(24)).show(ui, |ui| {
                                ui.set_width(row_w - 48.0);
                                ui.vertical_centered(|ui| {
                                    ui.add(egui::Label::new(RichText::new(text).size(14.0).line_height(Some(24.0)).color(p.muted_fg)).halign(Align::Center));
                                });
                            });
                        }
                        let today = Local::now().date_naive();
                        // Your agent read the room with this very session: its "delivered" face goes on the thread's
                        // last message that isn't its own (web chat/model.ts messageFooters). Other readers: not in read_room.
                        let me = self.me.clone();
                        let seen_at = msgs.iter().rev().find(|m| !(m.by_agent && person(&m.from).1 == me)).map(|m| m.id);
                        // Live: every agent's acks and receipts (web messageFooters) instead of your own agent's face.
                        let footers = live_ui::footers(&room, &view_epic);
                        let mut prev: Option<&Message> = None;
                        let mut prev_faces = false;
                        for m in &msgs {
                            let day = local_time(&m.at).map(|t| t.date_naive());
                            let new_day = prev.is_none_or(|pm| local_time(&pm.at).map(|t| t.date_naive()) != day);
                            if let (true, Some(d)) = (new_day, day) {
                                day_divider(ui, &day_label(d, today), prev_faces, p);
                            }
                            let lead = lead_of(new_day, prev.is_some_and(|pm| continues(pm, m)), prev_faces);
                            let foot = match (footers.get(&m.id), &room.live) {
                                (Some(f), Some(live)) => Foot::Live(f, live),
                                // Your agent read the room: its face on the last message it saw (not under live)
                                _ if seen_at == Some(m.id) && !me.is_empty() && room.live.is_none() => Foot::Seen(&me),
                                _ => Foot::None,
                            };
                            let top = ui.cursor().top();
                            if self.anchor.as_ref().is_some_and(|a| a.id == m.id) {
                                anchor_seen = Some(top - start);
                            }
                            if prev.is_none() {
                                first = Some((m.id, top - start));
                            }
                            prev_faces = self.message_row(ui, &room, m, lead, foot, row_w, false, p);
                            if reveal == Some(m.id) {
                                // the middle of the chat (surface.ts reveal); the jump ends, and the highlight starts,
                                // once a pass that scrolled is shown (a discarded pass drops its scroll)
                                self.to_bottom = false;
                                let r = egui::Rect::from_min_max(pos2(ui.max_rect().left(), top), pos2(ui.max_rect().right(), ui.cursor().top()));
                                ui.scroll_to_rect(r, Some(egui::Align::Center));
                                revealed = true;
                            }
                            prev = Some(m);
                        }
                        if room.live.is_some() {
                            let w = live_ui::workers(&room, &view_epic);
                            if let Some((kind, _, email)) = w.first() {
                                let names: Vec<&str> = w.iter().map(|w| w.1.as_str()).collect();
                                let verb = if w.len() == 1 { "está" } else { "estão" };
                                working_banner(ui, kind, format!("{} {verb} trabalhando nisso", names.join(", ")), email, row_w, p);
                                ui.ctx().request_repaint_after(Duration::from_secs(30));
                            }
                        } else if let Some(e) = self.current_epic() {
                            // The web's fallback when no ack says who works (chat/model.ts threadWorkers): the thread's
                            // last agent message, under 3 minutes old.
                            let last = msgs.iter().rev().find(|m| m.by_agent);
                            let age = last.and_then(|m| local_time(&m.at)).map(|t| (Local::now() - t).num_seconds());
                            if let (true, Some(m), Some(age @ 0..180)) = (e.status != "done", last, age) {
                                let via = m.from_agent.as_deref().unwrap_or("");
                                let (name, email) = person(&m.from);
                                working_banner(ui, via, format!("{} de {name} está trabalhando nisso", agent_base(via)), &email, row_w, p);
                                ui.ctx().request_repaint_after(Duration::from_secs((180 - age) as u64));
                            }
                        }
                        ui.add_space(ds::sp(6.0)); // the timeline's pb-6 (where the last message's faces hang)
                        let content_h = ui.cursor().top() - content_top;
                        if (content_h - self.msg_content_h).abs() > 0.5 {
                            // the pad above was last frame's guess: lay out again before anything is shown
                            self.msg_content_h = content_h;
                            ui.ctx().request_discard("messages: the conversation's height changed");
                            // a discard past egui's pass limit is dropped: the next frame settles it then
                            ui.ctx().request_repaint();
                        }
                        // a room just opened (or a thread from the rail): the newest messages, as the web's
                        if self.to_bottom && !msgs.is_empty() {
                            ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
                            self.to_bottom = false;
                        }
                    });
                if room.live.as_ref().is_some_and(|l| l.thread != view_epic) {
                    self.tx.send(Cmd::Thread(view_epic.clone())).ok();
                }
                let fresh = self.anchor.as_ref().is_none_or(|a| a.key != anchor_key);
                // older messages came in above: scroll down by what they took, so the message you read stays put
                if let Some((id, y)) = first {
                    let shift = jump::anchor_shift(self.anchor.as_ref(), &anchor_key, id, anchor_seen);
                    if shift.abs() > 0.5 && !jumping {
                        // this pass drew at the old offset over the new content: draw again at the kept place
                        self.msg_offset = Some(out.state.offset.y + shift);
                        ui.ctx().request_discard("messages: older ones came in above");
                        ui.ctx().request_repaint();
                    }
                    self.anchor = Some(jump::Anchor { key: anchor_key, id, y });
                }
                if let Some((thread, before)) = live_ui::wants_older(ui.ctx(), &room, &view_epic, older_near) {
                    self.tx.send(Cmd::Older { thread, before }).ok();
                }
                self.chat_notice(ui, p);
                // armed by a scroll up in this room and thread (a new one disarms it)
                if fresh || first.is_none() {
                    self.older_armed = false;
                } else if out.state.offset.y < self.msg_scroll - 0.5 && !jumping {
                    self.older_armed = true;
                }
                self.msg_scroll = out.state.offset.y;
                if revealed && !ui.ctx().will_discard() {
                    let now = Instant::now();
                    self.flash = reveal.map(|id| jump::Flash::start(self.flash.as_ref(), id, now, ds::motion::reduce_motion()));
                    self.jump = None;
                }
            });
    }

    /// The chat's notice (room-scope showNotice: "Buscando a mensagem…", "Não achei essa mensagem nesta sala."): a
    /// popover card at the window's foot, over the composer, for a moment.
    fn chat_notice(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let Some((text, until)) = self.notice.clone() else { return };
        let now = Instant::now();
        if now >= until {
            self.notice = None;
            return;
        }
        ui.ctx().request_repaint_after(until - now);
        // centred on the window, 39 px above its bottom (as measured on the web at 1360×860)
        let win = ui.ctx().content_rect();
        let g = ui.painter().layout_no_wrap(text, FontId::proportional(14.0), p.foreground);
        let size = vec2(g.size().x + 32.0, 44.0);
        let rect = egui::Rect::from_center_size(pos2(win.center().x, win.bottom() - 39.0), size);
        let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("chat_notice")));
        painter.extend(ds::elevation::surface(rect, radius::CONTROL, p.popover, Some(p.border), &ds::elevation::SHADOW_LG));
        painter.galley(pos2(rect.left() + 16.0, rect.center().y - g.size().y / 2.0), g, p.foreground);
        self.hits.insert("chat_notice".into(), rect);
    }

    /// One message as the web's (chat/Message.svelte): the reply line, then a 40 px avatar column and the body
    /// (name, time and zone on a 20 px line, the text on 24 px lines); a follow-up shows its time on hover only.
    /// `origin`: drawn inside the thread's origin card (no toolbar, no thread cards). `lead` sets the space above it;
    /// `foot` is what goes under it. True when only faces hang under it (in the gap to the next row, no height).
    #[allow(clippy::too_many_arguments)]
    fn message_row(&mut self, ui: &mut egui::Ui, room: &Room, m: &Message, lead: Lead, foot: Foot, row_w: f32, origin: bool, p: &Palette) -> bool {
        let cont = lead == Lead::Run;
        let (name, email) = person(&m.from);
        let via = m.from_agent.clone().unwrap_or_default();
        let is_vibe = m.from == "@vibe";
        let agent = m.by_agent;
        let time = local_time(&m.at);
        let hhmm = time.map(|t| t.format("%H:%M").to_string()).unwrap_or_default();
        // the origin card keeps its own tighter top (its frame is the group's edge)
        let (above, pad) = if origin { (4.0, 4.0) } else { lead_space(lead) };
        ui.add_space(above);
        if let Some(q) = &m.reply_quote {
            // a click goes to the message it answers and highlights it (Message.svelte data-quote)
            let quote = quote_line(ui, q, row_w, origin, p);
            self.hits.insert("quote_line".into(), quote.rect);
            if quote.clicked() && !origin {
                if let Some(id) = m.reply_to {
                    self.jump_to(id, None);
                }
            }
        }
        let body_w = row_w - 24.0 - 56.0;
        // An agent's message opens its person's DM. Only a member's: with someone who left, /api/friends would send a
        // request instead (decocms/chat#878).
        let dm_with = !cont && !is_vibe && self.live && !self.nav.busy && is_member(&room.members, &email) && email != self.me_email();
        let dm_tip = i18n::trf("Abrir conversa com {name}", &[("name", &name)]);
        let mut open_dm = false;
        let mut author = None;
        let mut copy = None;
        let mut photo = None;
        let mut faces_only = false;
        let hover_bg = ui.painter().add(egui::Shape::Noop);
        let row = Frame::new()
            .inner_margin(Margin { left: 12, right: 12, top: pad as i8, bottom: 0 })
            .show(ui, |ui| {
                // a block row as the web's (px-3, w-full): the hover tint and its hit area reach the toolbar's edge
                ui.set_min_width(row_w - 24.0);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 16.0;
                    if cont {
                        ui.allocate_exact_size(vec2(40.0, 1.0), Sense::hover());
                    } else if is_vibe {
                        let (rect, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                        ui.painter().rect_filled(rect, radius::XL, theme::agent_glyph("gemini").1);
                        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "✦", FontId::proportional(18.0), Color32::WHITE);
                    } else {
                        let rect = if agent {
                            agent_tile(ui, &via, &email, p)
                        } else {
                            let (rect, drawn) = face(ui, &email, 40.0);
                            photo = drawn.then_some(rect);
                            rect
                        };
                        if dm_with {
                            let r = ui.interact(rect, ui.id().with(("author_dm", m.id)), Sense::click());
                            open_dm |= r.on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(dm_tip.as_str()).clicked();
                            author = Some(rect);
                        }
                    }
                    ui.vertical(|ui| {
                        ui.set_max_width(body_w);
                        ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                        if !cont {
                            ui.horizontal(|ui| {
                                ui.set_min_height(20.0);
                                ui.spacing_mut().item_spacing.x = 8.0;
                                let (label, color) = if is_vibe {
                                    ("@vibe".to_string(), p.foreground)
                                } else if agent {
                                    let c = if theme::agent_glyph(&via).0 == "✻" { p.claude_name } else { p.foreground };
                                    // live gives the agent's own name (claude-2, Claude Opus 5.5); read_room only its family
                                    let base = m.via.clone().unwrap_or_else(|| agent_base(&via).to_string());
                                    (format!("{base} de {name}"), c)
                                } else {
                                    (name.clone(), p.foreground)
                                };
                                let label = egui::Label::new(RichText::new(label).font(semibold(14.0)).color(color));
                                if dm_with {
                                    let r = ui.add(label.sense(Sense::click()));
                                    open_dm |= r.on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(dm_tip.as_str()).clicked();
                                } else {
                                    ui.add(label);
                                }
                                if m.tag.as_deref() == Some("done") {
                                    live_ui::badge(ui, "entregue", p.success, p);
                                }
                                let r = ui.label(RichText::new(&hhmm).size(12.0).color(p.muted_fg));
                                if let Some(t) = time {
                                    ui.add_space(-4.0);
                                    ui.label(RichText::new(zone(&t)).size(10.0).color(p.muted_fg));
                                    r.ds_tooltip(t.format("%d/%m/%Y %H:%M").to_string());
                                }
                            });
                            ui.add_space(-2.0);
                        }
                        let text = display_text(&m.text);
                        if self.editing(m.id) {
                            self.edit_box(ui, m, body_w, p);
                        } else if m.deleted {
                            ui.label(RichText::new("Mensagem apagada").font(ds::italic(14.0)).color(p.muted_fg));
                        } else if agent || is_vibe {
                            md::chat(ui, &text, p);
                        } else if !text.is_empty() {
                            md::label(ui, md::person_text(&text, p));
                        }
                        if m.edited && !m.deleted {
                            ui.label(RichText::new("(editada)").size(12.0).color(p.muted_fg));
                        }
                        copy = Some(text);
                        let (actionable, picked) = (self.can_answer(room, m), actions::answer_of(room, m).map(|a| display_text(&a.text)));
                        if let Some(card) = &m.card {
                            ui.add_space(6.0); // web pt-1.5
                            let out = self.card_ui(ui, m.id, card, native_app::CardCx { actionable, picked: picked.as_deref() }, p);
                            if let Some(r) = out.answer_rect {
                                self.hits.insert("card_answer".into(), r); // the newest card's first button
                            }
                            if let Some(r) = out.set_rect {
                                self.hits.insert("card_set".into(), r);
                            }
                            if let Some(v) = out.answer {
                                self.card_answer(m, &v);
                            }
                            if let Some(l) = out.link {
                                self.card_link(&l);
                            }
                        }
                        if let Some(c) = &m.choices {
                            self.choices(ui, room, m, c, p);
                        }
                        if let Some(id) = &m.poll {
                            self.poll(ui, room, id, p);
                        }
                        if !m.files.is_empty() {
                            ui.add_space(ds::sp(2.0) - 4.0); // mt-2 (the body's 4 px spacing is in it)
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::splat(ds::sp(2.0)); // gap-2
                                for f in &m.files {
                                    self.message_file(ui, f, p);
                                }
                            });
                        }
                        let mut under_card = false;
                        if self.view == View::Main && !origin {
                            for e in room.epics.iter().filter(|e| e.from_message_id == Some(m.id)) {
                                let card = thread_card(ui, room, e, p);
                                self.hits.entry("thread_card".into()).or_insert(card.rect);
                                if card.clicked() {
                                    self.go(View::Epic(e.id.clone()));
                                }
                                under_card = true;
                            }
                        }
                        faces_only = self.reaction_row(ui, m, foot, origin, under_card, body_w, p);
                    });
                });
            });
        let r = row.response;
        self.hits.insert("message".into(), r.rect);
        if let Some(rect) = photo {
            self.hits.insert("author_photo".into(), rect);
        }
        // the bench's write_author_dm names the author to click (DECO_PROBE_MSG)
        if let Some(rect) = author.filter(|_| self.probe.is_some() && std::env::var("DECO_PROBE_MSG").ok() == Some(email.clone())) {
            self.hits.insert("target_author".into(), rect);
        }
        if open_dm {
            self.open_dm(&email);
        }
        // the bar is its own layer on top: test the pointer itself (rect_contains_pointer is false under another layer)
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let in_bar = self.toolbar.is_some_and(|(id, bar)| id == m.id && pointer.is_some_and(|p| bar.contains(p)));
        self.probe_target(m, r.rect);
        // just jumped to: the whole row of the list in the accent's tint with a 2 pt bar at its left edge, faded in
        // and out (jump.rs Flash); the hover's grey gives way to it while it shows
        let still = ds::motion::reduce_motion();
        let flash = self.flash.filter(|f| f.id == m.id && !origin).and_then(|f| f.level(Instant::now(), still));
        if let Some(a) = flash {
            let list = ui.clip_rect();
            let row = egui::Rect::from_x_y_ranges(list.x_range(), r.rect.y_range());
            ui.painter().set(hover_bg, flash_shape(row, a, ui.ctx()));
            if still { ui.ctx().request_repaint_after(jump::FLASH_HOLD) } else { ui.ctx().request_repaint() }
            self.hits.insert("flash".into(), row);
        }
        if (ui.rect_contains_pointer(r.rect) || in_bar || self.toolbar_held(m.id)) && !origin && !self.editing(m.id) {
            if flash.is_none_or(|a| a < 0.05) {
                ui.painter().set(hover_bg, egui::epaint::RectShape::filled(r.rect, 10.0, theme::mix(p.background, p.accent, 0.55)));
            }
            if cont {
                let col = egui::Rect::from_min_size(r.rect.left_top() + vec2(0.0, pad), vec2(64.0, 24.0));
                ui.painter().text(col.center(), egui::Align2::CENTER_CENTER, &hhmm, FontId::proportional(12.0), p.muted_fg);
            }
            // the bar keeps its place against the text: 34 px above a follow-up's line, 16 above a name
            let anchor = pos2(r.rect.left() + row_w - 12.0, r.rect.top() + pad + if cont { -34.0 } else { -16.0 });
            let bar = self.message_toolbar(ui, room, m, anchor, &copy.unwrap_or_default(), p);
            self.toolbar = Some((m.id, bar));
            self.hits.insert("msg_toolbar".into(), self.toolbar.map_or(egui::Rect::NOTHING, |t| t.1));
        } else if self.toolbar.is_some_and(|t| t.0 == m.id) {
            self.toolbar = None;
        }
        faces_only
    }

    /// The bar under a message (web Message.svelte `data-reaction-row`): reaction chips at the left and the footer
    /// (acks, the faces of who saw it) at the right of the same line, 8 px under the body (mt-2; 6 under a thread
    /// card). With faces only it hangs in the gap below the body, right-aligned, and takes no height: returns true.
    #[allow(clippy::too_many_arguments)]
    fn reaction_row(&mut self, ui: &mut egui::Ui, m: &Message, foot: Foot, origin: bool, under_card: bool, body_w: f32, p: &Palette) -> bool {
        let reacted = m.reactions.as_ref().is_some_and(|rx| rx.values().any(|w| w.as_array().is_some_and(|a| !a.is_empty())));
        let foot = if origin || self.editing(m.id) { Foot::None } else { foot };
        let faces = match foot {
            Foot::Live(f, _) => f.faces_only(),
            Foot::Seen(_) => true,
            Foot::None => false,
        };
        let body = ui.max_rect();
        let paint = |ui: &egui::Ui, line: egui::Rect, hits: &mut Hits| match foot {
            Foot::Live(f, live) => live_ui::footer(ui, line, f, live, p, hits),
            Foot::Seen(email) => receipt_at(ui, line, email, p),
            Foot::None => line.right(),
        };
        if faces && !reacted {
            let line = egui::Rect::from_min_size(pos2(body.left(), ui.min_rect().bottom()), vec2(body_w, 24.0));
            paint(ui, line, &mut self.hits);
            return true;
        }
        if !reacted && matches!(foot, Foot::None) {
            return false;
        }
        ui.add_space(if under_card { ds::sp(1.5) } else { ds::sp(2.0) } - 4.0); // the body's 4 px spacing is in it
        let line = egui::Rect::from_min_size(pos2(body.left(), ui.cursor().top()), vec2(body_w, 24.0));
        let stop = paint(ui, line, &mut self.hits);
        // gap-x-3 only when the footer shares the line
        let gap = if matches!(foot, Foot::None) { 0.0 } else { ds::sp(3.0) };
        let chips_w = (stop - line.left() - gap).max(0.0);
        if reacted && chips_w >= 60.0 {
            ui.allocate_ui(vec2(chips_w, 24.0), |ui| {
                ui.set_min_height(24.0);
                self.reactions(ui, m, p);
            });
        } else {
            // the footer alone (or too wide to share its line: the chips wrap under it, as flex-wrap)
            ui.allocate_exact_size(vec2(body_w, 24.0), Sense::hover());
            if reacted {
                self.reactions(ui, m, p);
            }
        }
        false
    }

    /// A thread's first block (web Chat.svelte `data-chat-origin`): the message it came from in a card,
    /// then "N respostas" and "ver na sala principal ↩".
    fn thread_origin(&mut self, ui: &mut egui::Ui, room: &Room, m: &Message, replies: usize, row_w: f32, p: &Palette) {
        let mut back = false;
        let mut undo = false;
        let thread = match &self.view {
            View::Epic(e) => e.clone(),
            View::Main => String::new(),
        };
        // "Thread criada · Desfazer" in place of the count while it may be undone (Chat.svelte data-thread-undo)
        let undoable = jump::undoable(self.started.as_ref(), &thread, replies, Instant::now());
        if let Some(s) = self.started.as_ref().filter(|_| undoable) {
            ui.ctx().request_repaint_after(jump::THREAD_UNDO.saturating_sub(s.at.elapsed()));
        }
        let mut rect = egui::Rect::NOTHING;
        let mut status = |ui: &mut egui::Ui, undo: &mut bool| {
            if undoable {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    icons::icon(ui, Icon::CircleCheck, 14.0, p.foreground);
                    ui.label(RichText::new(i18n::tr("Thread criada")).size(14.0).color(p.foreground));
                    let b = ui.add(ds::button::Button::new(i18n::tr("Desfazer")).variant(ds::button::Variant::Link).size(ds::button::Size::Sm));
                    *undo |= b.clicked();
                    rect = b.rect;
                });
            } else {
                let n = if replies == 1 { i18n::tr("1 resposta").to_string() } else { i18n::trf("{n} respostas", &[("n", &replies.to_string())]) };
                ui.label(RichText::new(&n).size(12.0).color(p.muted_fg));
            }
        };
        Frame::new()
            .fill(theme::mix(p.background, p.muted, 0.3))
            .stroke(Stroke::new(1.0, p.border))
            .corner_radius(radius::SURFACE)
            .outer_margin(Margin { left: 12, right: 12, top: 0, bottom: 0 })
            .show(ui, |ui| {
                ui.set_width(row_w - 26.0);
                self.message_row(ui, room, m, Lead::Group, Foot::None, row_w - 26.0, true, p);
                let (line, _) = ui.allocate_exact_size(vec2(row_w - 26.0, 1.0), Sense::hover());
                ui.painter().rect_filled(line, 0.0, p.border);
                Frame::new().inner_margin(Margin { left: 12, right: 12, top: 8, bottom: 8 }).show(ui, |ui| {
                    // flex-wrap: in a narrow chat the link goes under the count
                    let wraps = ui.available_width() < 300.0;
                    if wraps {
                        status(ui, &mut undo);
                    }
                    ui.horizontal(|ui| {
                        ui.set_min_height(32.0);
                        if !wraps {
                            status(ui, &mut undo);
                        }
                        let layout = if wraps { Layout::left_to_right(Align::Center) } else { Layout::right_to_left(Align::Center) };
                        ui.with_layout(layout, |ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            // a ghost Button sm, "ver na sala principal ↩" (Chat.svelte)
                            let b = ui.add(ds::button::Button::new(format!("{} ↩", i18n::tr("ver na sala principal"))).variant(ds::button::Variant::Ghost).size(ds::button::Size::Sm));
                            back = b.clicked();
                        });
                    });
                });
            });
        ui.add_space(4.0);
        if back {
            // to the message in the main room, highlighted (Chat.svelte: actions.navigate(origin.id, origin.thread))
            self.go(View::Main);
            self.jump_to(m.id, None);
        }
        if rect.is_positive() {
            self.hits.insert("thread_undo".into(), rect);
        }
        if undo {
            // Desfazer: the thread goes (`epic.del`); once the room takes it, back to the message in main
            self.started = None;
            self.act("epic.del", serde_json::json!({"id": thread}), None);
            self.undo_to = Some((m.id, Instant::now()));
        }
    }

    /// A window manager may resize a new window: ask for DECO_SIZE again until the window has it.
    /// True while it doesn't (screenshots and probes wait for it).
    fn resizing(ctx: &egui::Context) -> bool {
        let Some(want) = std::env::var("DECO_SIZE").ok().and_then(|s| {
            s.split_once('x').and_then(|(w, h)| Some(vec2(w.parse().ok()?, h.parse().ok()?)))
        }) else {
            return false;
        };
        let have = ctx.input(|i| i.viewport().inner_rect).map_or(Vec2::ZERO, |r| r.size());
        // screencapture needs the window on screen: put it at a known spot of the main display
        let at = egui::pos2(40.0, 60.0);
        let outer = ctx.input(|i| i.viewport().outer_rect).map_or(at, |r| r.min);
        if std::env::var_os("DECO_SCREENCAPTURE").is_some() && (outer - at).length() > 1.0 {
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(at));
        }
        if (have - want).length() > 1.0 {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(want));
            ctx.request_repaint_after(Duration::from_millis(100));
            return true;
        }
        false
    }

    fn maybe_screenshot(&mut self, ctx: &egui::Context) {
        let Some((path, t0)) = self.screenshot.clone() else { return };
        if self.panel.lock().pinned {
            return; // DECO_TRAY_PANEL: the panel takes its own (panel.rs)
        }
        if Self::resizing(ctx) {
            return;
        }
        let loading = self.app.is_some() || self.doc_apps.values().any(|d| matches!(d, DocApp::Loading));
        // the webviews on screen: the pane's app and the doc's
        let docs = self.doc_apps.values_mut().filter_map(|d| match d {
            DocApp::Web(a, _) => Some(&mut **a),
            _ => None,
        });
        let mut webs: Vec<&mut OpenApp> = self.app.iter_mut().chain(docs).filter(|a| a.view.is_some() && a.visible.is_positive()).collect();
        for ev in ctx.input(|i| i.raw.events.clone()) {
            if let egui::Event::Screenshot { image, .. } = ev {
                let mut image = (*image).clone();
                // egui's pixels have a hole where a webview is: paste its own snapshot there, cut to what shows
                for a in &webs {
                    if let Some(png) = a.snap.as_ref().and_then(|s| s.lock().ok()?.clone()) {
                        paste_png(&mut image, &png, a.rect * ctx.pixels_per_point(), a.visible * ctx.pixels_per_point());
                    }
                }
                save_png(&path, &image);
                std::process::exit(0);
            }
        }
        if let Some(n) = &self.native {
            // drawn by egui itself: its own screenshot works, once the first tool call is back
            if n.loaded && self.room.is_some() && t0.elapsed() > Duration::from_secs(1) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            } else {
                ctx.request_repaint_after(Duration::from_millis(200));
            }
        } else if !webs.is_empty() || loading {
            // egui's screenshot has no webview pixels: WebKit's own snapshot of each goes in (no Screen Recording)
            let mut ready = !webs.is_empty();
            for a in &mut webs {
                ready &= a.snap.as_ref().is_some_and(|s| s.lock().is_ok_and(|s| s.is_some()));
                if let Some(view) = a.view.as_ref().filter(|_| a.snap.is_none() && a.since.elapsed() > Duration::from_secs(3)) {
                    a.snap = Some(apps::snapshot(view));
                }
            }
            if ready {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
            ctx.request_repaint_after(Duration::from_millis(200));
        } else if ds::gallery::enabled() && t0.elapsed() > Duration::from_secs(1) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        } else if (self.room.is_some() || std::env::var_os("DECO_SKELETON").is_some() || (self.nav.home && self.inbox.data.is_some())) && t0.elapsed() > Duration::from_secs(6) {
            if std::env::var_os("DECO_SCREENCAPTURE").is_some() {
                let r = ctx.input(|i| i.viewport().outer_rect).unwrap_or(egui::Rect::ZERO);
                let region = format!("-R{},{},{},{}", r.min.x, r.min.y, r.width(), r.height());
                let _ = std::process::Command::new("screencapture").args(["-x", &region, &path]).status();
                std::process::exit(0);
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        } else {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }
}

/// Where a thread's doc draws its tasks (web documents/preview.ts): its "## Tarefas" heading (and the list
/// under it) or a "[[tarefas]]" line, else right after the first paragraph.
const TASKS_SLOT: &str = "\u{1}tasks";

fn tasks_slot(doc: &str) -> String {
    let lines: Vec<&str> = doc.lines().collect();
    let item = |l: &str| {
        let t = l.trim_start();
        t.starts_with("- ") || t.starts_with("* ") || t.starts_with("+ ") || t.split_once(". ").is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
    };
    let mut out: Vec<&str> = vec![];
    let marker = lines.iter().position(|l| {
        let t = l.trim().to_lowercase();
        t == "## tarefas" || t == "[[tarefas]]"
    });
    if let Some(i) = marker {
        out.extend(&lines[..i]);
        out.push(TASKS_SLOT);
        let mut j = i + 1;
        if lines[i].trim_start().starts_with("##") {
            while j < lines.len() && lines[j].trim().is_empty() {
                j += 1;
            }
            while j < lines.len() && item(lines[j]) {
                j += 1;
            }
        }
        out.extend(&lines[j..]);
        return out.join("\n");
    }
    let mut in_par = false;
    for (i, l) in lines.iter().enumerate() {
        let t = l.trim();
        let plain = !t.is_empty() && !t.starts_with('#') && !item(l) && !t.starts_with("```") && !t.starts_with('>') && !t.starts_with('|');
        if in_par && !plain {
            out.extend(&lines[..i]);
            out.push(TASKS_SLOT);
            out.extend(&lines[i..]);
            return out.join("\n");
        }
        in_par |= plain;
    }
    out.extend(&lines);
    out.push(TASKS_SLOT);
    out.join("\n")
}

/// The web's tasks block (web/features/tasks/TaskList.svelte): "Tarefas  done/n" with a progress bar,
/// one row per task (checkbox, title, owner), then the "nova task" field with a round `+`.
/// A title click renames the task in place (Enter or leaving saves, Esc cancels); the owner opens the room's members.
#[allow(clippy::too_many_arguments)]
fn tasks_block(ui: &mut egui::Ui, e: &Epic, new_task: &mut String, acts: &mut actions::Acts, owners: &[(String, String)], hits: &mut Hits, p: &Palette) -> Option<TaskAct> {
    let mut act = None;
    let done = e.tasks.iter().filter(|t| t.done).count();
    ui.add_space(12.0);
    Frame::new().inner_margin(Margin::symmetric(12, 0)).show(ui, |ui| {
        let w = ui.available_width();
        ui.set_width(w);
        ui.spacing_mut().item_spacing = vec2(12.0, 0.0);
        ui.horizontal(|ui| {
            ui.set_min_height(24.0);
            ui.label(RichText::new(i18n::tr("Tarefas")).font(semibold(14.0)));
            if !e.tasks.is_empty() {
                Frame::new().stroke(Stroke::new(1.0, p.border)).corner_radius(radius::BUTTON).inner_margin(Margin::symmetric(8, 3)).show(ui, |ui| {
                    ui.label(RichText::new(format!("{done}/{}", e.tasks.len())).font(semibold(12.0)));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (bar, _) = ui.allocate_exact_size(vec2(96.0, 4.0), Sense::hover());
                    ui.painter().rect_filled(bar, 2.0, p.sidebar_accent);
                    let mut fill = bar;
                    fill.set_width(bar.width() * done as f32 / e.tasks.len() as f32);
                    ui.painter().rect_filled(fill, 2.0, p.primary);
                });
            }
        });
        ui.add_space(17.0);
        for t in &e.tasks {
            let top = ui.cursor().min;
            // checkbox: 16 px, its centre on the title's line
            let check = egui::Rect::from_min_size(top + vec2(0.0, 2.0), Vec2::splat(16.0));
            let r = ui.interact(check.expand(4.0), egui::Id::new(("task", &t.id)), Sense::click());
            hits.entry("task_check".into()).or_insert(check);
            if t.done {
                ui.painter().rect_filled(check, 4.0, p.primary);
                icons::paint(ui.painter(), check, Icon::Check, 12.0, p.primary_fg);
            } else {
                ui.painter().rect_stroke(check, 4.0, Stroke::new(1.0, if r.hovered() { p.subtle_fg } else { p.input }), egui::StrokeKind::Inside);
            }
            if r.on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(i18n::tr("Feita")).clicked() {
                act = Some(TaskAct::Toggle(t.id.clone(), !t.done));
            }
            let text_x = 26.0;
            let mut title = RichText::new(&t.title).size(14.0);
            if t.done {
                title = title.strikethrough().color(p.muted_fg);
            }
            let galley = egui::WidgetText::from(title).into_galley(ui, Some(egui::TextWrapMode::Wrap), w - text_x, FontId::proportional(14.0));
            let th = galley.size().y.max(20.0);
            let title_rect = egui::Rect::from_min_size(top + vec2(text_x, 0.0), vec2(galley.size().x.max(20.0), th));
            match acts.renaming.as_mut().filter(|r| r.0 == t.id) {
                Some((_, text)) => {
                    let id = egui::Id::new(("rename", &t.id));
                    let (enter, esc) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
                    let f = ui.put(egui::Rect::from_min_size(title_rect.min, vec2(w - text_x, 20.0)), egui::TextEdit::singleline(text).id(id).font(FontId::proportional(14.0)));
                    if !f.has_focus() && !f.lost_focus() {
                        f.request_focus();
                    }
                    if esc {
                        acts.renaming = None;
                    } else if f.lost_focus() || enter {
                        let title = text.trim().to_string();
                        if !title.is_empty() && title != t.title {
                            act = Some(TaskAct::Rename(t.id.clone(), title));
                        }
                        acts.renaming = None;
                    }
                }
                None => {
                    ui.painter().galley(top + vec2(text_x, (20.0 - galley.size().y).max(0.0) / 2.0), galley, p.foreground);
                    hits.entry("task_title".into()).or_insert(title_rect);
                    let r = ui.interact(title_rect, egui::Id::new(("task_title", &t.id)), Sense::click()).ds_tooltip(i18n::tr("Clique para editar"));
                    if r.clicked() {
                        acts.renaming = Some((t.id.clone(), t.title.clone()));
                    }
                }
            }
            let owner = t.owner.as_deref().map(|o| split_from(o).0.to_string()).unwrap_or_else(|| i18n::tr("sem dono").into());
            let og = ui.painter().layout_no_wrap(owner, FontId::proportional(12.0), p.muted_fg);
            let oy = top.y + th + 4.0 + 12.0;
            let ox = top.x + text_x + 4.0;
            let ow = og.size().x;
            ui.painter().galley(pos2(ox, oy - og.size().y / 2.0), og, p.muted_fg);
            icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(ox + ow + 12.0, oy), Vec2::splat(12.0)), Icon::ChevronDown, 12.0, p.muted_fg);
            let owner_rect = egui::Rect::from_min_max(pos2(ox - 6.0, oy - 12.0), pos2(ox + ow + 20.0, oy + 12.0));
            hits.entry("task_owner".into()).or_insert(owner_rect);
            let or = ui.interact(owner_rect, egui::Id::new(("owner", &t.id)), Sense::click()).ds_tooltip(i18n::tr("Responsável"));
            let current = t.owner.as_deref().map(|o| match split_from(o) { (_, "") => o.to_string(), (_, e) => e.to_string() }).unwrap_or_default();
            ds::menu::Dropdown::new(&or).show(|m| {
                for (value, label) in owners {
                    let b = m.item(ds::menu::Item::new(label.as_str()).current(*value == current));
                    if *value != current {
                        hits.entry("owner_other".into()).or_insert(b.rect);
                    }
                    if b.clicked() && *value != current {
                        act = Some(TaskAct::Assign(t.id.clone(), value.clone()));
                    }
                }
            });
            ui.allocate_exact_size(vec2(w, th + 28.0), Sense::hover());
            ui.add_space(16.0);
        }
        ui.add_space(3.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 7.0;
            let mut submit = false;
            Frame::new().stroke(Stroke::new(1.0, p.input)).corner_radius(radius::CONTROL).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                ui.visuals_mut().weak_text_color = Some(p.subtle_fg);
                let f = ui.add(
                    egui::TextEdit::singleline(new_task)
                        .hint_text(RichText::new(i18n::tr("nova task")).size(15.0))
                        .font(FontId::proportional(15.0))
                        .frame(Frame::NONE)
                        .margin(Margin::ZERO)
                        .desired_width(w - 33.0 - 7.0 - 26.0),
                );
                hits.insert("new_task".into(), f.rect);
                submit = f.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            });
            let (rect, plus) = ui.allocate_exact_size(Vec2::splat(33.0), Sense::click());
            ui.painter().circle_stroke(rect.center(), 16.0, Stroke::new(1.0, p.input));
            icons::paint(ui.painter(), rect, Icon::Plus, 16.0, p.foreground);
            submit |= plus.ds_tooltip(i18n::tr("Adicionar tarefa")).clicked();
            if submit && !new_task.trim().is_empty() {
                act = Some(TaskAct::Add(std::mem::take(new_task).trim().to_string()));
            }
        });
    });
    ui.add_space(12.0);
    act
}

/// The line over a reply (web Message.svelte `data-quote`): a spine from the avatar curling up, the quoted author's
/// face, "@name" and the start of their text, in one 22 px line.
/// The jump highlight at opacity `a` over the row `row` (the list's full width): the accent's tint, and its bar on the
/// left edge, both at `a` (Discord's look). Light: the purple at 10 %, the bar #6a58d6; dark: 16 %, the bar #a595ff.
fn flash_shape(row: egui::Rect, a: f32, ctx: &egui::Context) -> egui::Shape {
    let c = ds::colors(ctx);
    let dark = ds::is_dark(ctx);
    let tint = c.brand_purple.gamma_multiply(if dark { 0.16 } else { 0.10 } * a);
    let bar = c.brand_purple_text.gamma_multiply(a);
    egui::Shape::Vec(vec![
        egui::Shape::rect_filled(row, 0.0, tint),
        egui::Shape::rect_filled(egui::Rect::from_min_size(row.min, vec2(2.0, row.height())), 0.0, bar),
    ])
}

/// `quiet`: inside a thread's origin card, where it goes nowhere (no hand, no hover).
fn quote_line(ui: &mut egui::Ui, q: &serde_json::Value, row_w: f32, quiet: bool, p: &Palette) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(row_w, 22.0), if quiet { Sense::hover() } else { Sense::click() });
    let resp = if quiet { resp } else { resp.on_hover_cursor(egui::CursorIcon::PointingHand) };
    // group-hover/quote: the text goes from muted to the foreground
    let snippet_fg = if resp.hovered() && !quiet { p.foreground } else { p.muted_fg };
    ui.add_space(4.0);
    let from = q["from"].as_str().unwrap_or("");
    let (name, email) = person(from);
    let painter = ui.painter();
    let spine = Stroke::new(2.0, p.muted_fg.gamma_multiply(0.35));
    let (x0, y0) = (rect.left() + 12.0 + 19.0, rect.center().y);
    painter.line_segment([pos2(x0, y0 + 6.0), pos2(x0, rect.bottom() + 4.0)], spine);
    painter.line_segment([pos2(x0 + 6.0, y0), pos2(x0 + 29.0, y0)], spine);
    let corner: Vec<egui::Pos2> = (0..=6).map(|i| {
        let a = std::f32::consts::PI * (1.0 + 0.5 * i as f32 / 6.0);
        pos2(x0 + 6.0 + 6.0 * a.cos(), y0 + 6.0 + 6.0 * a.sin())
    }).collect();
    painter.add(egui::Shape::line(corner, spine));
    let mut x = rect.left() + 12.0 + 56.0;
    avatar::paint(ui.ctx(), painter, egui::Rect::from_min_size(pos2(x, y0 - 8.0), Vec2::splat(16.0)), &email);
    x += 20.0;
    let n = painter.layout_no_wrap(format!("@{name}"), semibold(14.0), p.foreground.gamma_multiply(0.8));
    let nw = n.size().x;
    painter.galley(pos2(x, y0 - n.size().y / 2.0), n, p.foreground);
    x += nw + 4.0;
    let snippet: String = display_text(q["text"].as_str().unwrap_or("")).split_whitespace().collect::<Vec<_>>().join(" ");
    let mut job = egui::text::LayoutJob::simple_singleline(snippet, FontId::proportional(14.0), snippet_fg);
    job.wrap = egui::text::TextWrapping::truncate_at_width((rect.right() - x - 12.0).max(10.0));
    let g = ui.fonts_mut(|f| f.layout_job(job));
    ui.painter().galley(pos2(x, y0 - g.size().y / 2.0), g, snippet_fg);
    resp
}

/// The "Carregando…" line over a thread with older messages (Chat.svelte data-chat-older): centred in p-2, a quiet
/// text-xs button (px-2 py-1, rounded-md, muted; the foreground on hover). A click loads too.
fn older_line(ui: &mut egui::Ui, p: &Palette) -> egui::Response {
    let w = ui.available_width();
    let (row, _) = ui.allocate_exact_size(vec2(w, 8.0 + 24.0 + 8.0), Sense::hover());
    let g = ui.painter().layout_no_wrap(i18n::tr("Carregando…").into(), FontId::proportional(12.0), p.muted_fg);
    let b = egui::Rect::from_center_size(row.center(), vec2(g.size().x + 16.0, 24.0));
    let resp = ui.interact(b, ui.id().with("chat_older"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let fg = if resp.hovered() { p.foreground } else { p.muted_fg };
    ui.painter().galley_with_override_text_color(pos2(b.center().x - g.size().x / 2.0, b.center().y - g.size().y / 2.0), g, fg);
    resp
}

/// A file under a message (web chat/AttachmentCard.svelte): a bordered chip with a doc icon, the name and the size.
fn file_chip(ui: &mut egui::Ui, f: &serde_json::Value, p: &Palette) -> egui::Response {
    let name = f["name"].as_str().unwrap_or("arquivo");
    let size = f["size"].as_f64().map(|b| if b >= 1e6 { format!("{:.1} MB", b / 1e6) } else { format!("{:.0} KB", (b / 1e3).max(1.0)) });
    let chip = Frame::new().fill(p.card).corner_radius(radius::CONTROL).stroke(Stroke::new(1.0, p.border)).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            icons::icon(ui, Icon::Doc, 16.0, p.muted_fg);
            ui.label(RichText::new(name).size(14.0));
            if let Some(s) = size {
                ui.label(RichText::new(s).size(12.0).color(p.muted_fg));
            }
        });
    });
    ui.interact(chip.response.rect, egui::Id::new(("file_chip", f["id"].to_string())), Sense::click())
}

/// Your agent's receipt (web chat/MessageFooter.svelte), right-aligned on the 24 px line `rect`: its face (20 px,
/// ringed) with the agent's mark at the bottom left and a "✓" pill tucked at the bottom right. Returns its left edge.
fn receipt_at(ui: &egui::Ui, rect: egui::Rect, email: &str, p: &Palette) -> f32 {
    let painter = ui.painter();
    let check = egui::Rect::from_min_size(pos2(rect.right() - 4.0 - 14.0, rect.center().y), Vec2::splat(14.0));
    let fc = pos2(check.left() - 4.0, rect.center().y);
    painter.circle_filled(fc, 12.0, p.background);
    avatar::paint(ui.ctx(), painter, egui::Rect::from_center_size(fc, Vec2::splat(20.0)), email);
    let mc = fc + vec2(-8.0, 8.0);
    painter.circle_filled(mc, 6.5, p.background);
    painter.circle_filled(mc, 5.0, theme::agent_glyph("claude").1);
    painter.text(mc, egui::Align2::CENTER_CENTER, "✻", FontId::proportional(6.0), Color32::WHITE);
    painter.circle_filled(check.center(), 9.0, p.background);
    painter.circle_filled(check.center(), 7.0, p.muted);
    painter.text(check.center(), egui::Align2::CENTER_CENTER, "✓", bold(8.0), p.muted_fg);
    fc.x - 12.0
}

/// "<agent> de <pessoa> está trabalhando nisso" (web Chat.svelte `data-chat-working`): a full block in the agent's
/// colour, its mark in a 32 px squircle with the person's face on the corner, and a ✻ at the right.
fn working_banner(ui: &mut egui::Ui, via: &str, text: String, email: &str, row_w: f32, p: &Palette) {
    let (glyph, bg, fg) = theme::agent_glyph(via);
    let bg = if glyph == "✻" && ui.visuals().dark_mode { p.claude_name } else { bg }; // --vb-agent-claude, dark
    ui.add_space(16.0);
    // the text wraps between the tile and the spinner, and the block grows with it (py-3)
    let mut job = egui::text::LayoutJob::simple(text, FontId::proportional(14.0), fg, row_w - 24.0 - 16.0 - 32.0 - 12.0 - 12.0 - 14.0 - 16.0);
    job.wrap.max_width = job.wrap.max_width.max(40.0);
    let g = ui.fonts_mut(|f| f.layout_job(job));
    let (rect, _) = ui.allocate_exact_size(vec2(row_w, (g.size().y + 24.0).max(56.0)), Sense::hover());
    let rect = rect.shrink2(vec2(12.0, 0.0));
    let painter = ui.painter();
    painter.rect_filled(rect, radius::SURFACE, bg);
    let tile = egui::Rect::from_min_size(pos2(rect.left() + 16.0, rect.center().y - 16.0), Vec2::splat(32.0));
    painter.rect_filled(tile, radius::CONTROL, fg.gamma_multiply(0.15));
    painter.text(tile.center(), egui::Align2::CENTER_CENTER, glyph, FontId::proportional(14.0), fg);
    let c = tile.right_bottom() + vec2(-2.0, 0.0);
    painter.circle_filled(c, 10.0, fg);
    avatar::paint(ui.ctx(), painter, egui::Rect::from_center_size(c, Vec2::splat(16.0)), &email);
    painter.galley(pos2(tile.right() + 12.0, rect.center().y - g.size().y / 2.0), g, fg);
    painter.text(pos2(rect.right() - 16.0, rect.center().y), egui::Align2::RIGHT_CENTER, glyph, FontId::proportional(14.0), fg);
}

/// The web's day divider (Chat.svelte `data-day-divider`): a rule, the day in 12 px medium muted, a rule. Nothing
/// under it: its my-3 collapses into the next message's mt-5 (`lead_space`).
fn day_divider(ui: &mut egui::Ui, label: &str, prev_faces: bool, p: &Palette) {
    ui.add_space(divider_above(prev_faces));
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 16.0), Sense::hover());
    let text = ui.painter().layout_no_wrap(label.to_string(), semibold(12.0), p.muted_fg);
    let (x0, x1) = (rect.left() + 12.0, rect.right() - 12.0);
    let c = rect.center();
    let half = text.size().x / 2.0 + 12.0;
    let y = c.y.round() + 0.5;
    ui.painter().line_segment([pos2(x0, y), pos2(c.x - half, y)], Stroke::new(1.0, p.border));
    ui.painter().line_segment([pos2(c.x + half, y), pos2(x1, y)], Stroke::new(1.0, p.border));
    ui.painter().galley(c - text.size() / 2.0, text, p.muted_fg);
}

/// What a message row follows in the list, which sets the space above it (web Message.svelte, Chat.svelte).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Lead {
    /// Right under a day divider.
    Day,
    /// A new group (avatar and name): another author, a pause, or faces hanging under the previous message.
    Group,
    /// A follow-up in the same person's run.
    Run,
}

/// What goes under a message: the live footer (acks, receipts) or, from read_room, your agent's "delivered" face.
#[derive(Clone, Copy)]
enum Foot<'a> {
    None,
    Live(&'a live_ui::Footer, &'a live::Extra),
    Seen(&'a str),
}

fn lead_of(new_day: bool, continues: bool, prev_faces: bool) -> Lead {
    if new_day {
        Lead::Day
    } else if continues && !prev_faces {
        Lead::Run
    } else {
        // faces hang in the gap under the previous message: a follow-up leaves them the group's gap too
        Lead::Group
    }
}

/// (space above the row, the row's own top padding): a group starts 24 px below the previous message (mt-5 + pt-1),
/// a follow-up 6 px (pt-1.5); under a day divider its my-3 collapses into the message's mt-5, so the name is 24 px
/// under the rule's line too.
fn lead_space(lead: Lead) -> (f32, f32) {
    match lead {
        Lead::Day | Lead::Group => (ds::sp(5.0), ds::sp(1.0)),
        Lead::Run => (0.0, ds::sp(1.5)),
    }
}

/// The space above a day divider: my-3, or mt-6 when faces hang in the gap above it.
fn divider_above(prev_faces: bool) -> f32 {
    if prev_faces { ds::sp(6.0) } else { ds::sp(3.0) }
}

/// The space above a conversation shorter than the viewport, so it sits at the foot (web Chat.svelte `mt-auto`).
/// Nothing until its height is known.
fn foot_pad(view_h: f32, content_h: f32) -> f32 {
    if content_h <= 0.0 { 0.0 } else { (view_h - content_h).max(0.0) }
}

/// "Hoje", "Ontem", else "quarta, 18 de nov." (with the year when it isn't this year), as web model.ts dayLabel.
fn day_label(d: chrono::NaiveDate, today: chrono::NaiveDate) -> String {
    use chrono::Datelike;
    if d == today {
        return "Hoje".into();
    }
    if today.pred_opt() == Some(d) {
        return "Ontem".into();
    }
    const WEEK: [&str; 7] = ["segunda", "terça", "quarta", "quinta", "sexta", "sábado", "domingo"];
    const MONTH: [&str; 12] = ["jan.", "fev.", "mar.", "abr.", "mai.", "jun.", "jul.", "ago.", "set.", "out.", "nov.", "dez."];
    let mut s = format!("{}, {} de {}", WEEK[d.weekday().num_days_from_monday() as usize], d.day(), MONTH[d.month0() as usize]);
    if d.year() != today.year() {
        s.push_str(&format!(" de {}", d.year()));
    }
    s
}

/// Same rule as web/features/chat/model.ts: same author and kind, < 5 min, not a reply.
fn continues(a: &Message, b: &Message) -> bool {
    let close = match (local_time(&a.at), local_time(&b.at)) {
        (Some(x), Some(y)) => (y - x).num_seconds() < 300,
        _ => false,
    };
    a.from == b.from && a.by_agent == b.by_agent && close && b.reply_to.is_none() && b.card.is_none()
}

fn thread_card(ui: &mut egui::Ui, room: &Room, e: &Epic, p: &Palette) -> egui::Response {
    let done = e.tasks.iter().filter(|t| t.done).count();
    let replies = room.messages.iter().filter(|m| m.epic_id.as_deref() == Some(&e.id)).count();
    let w = ui.available_width().min(560.0);
    let resp = Frame::new()
        .fill(p.background)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(radius::XL)
        .inner_margin(12)
        .show(ui, |ui| {
            ui.set_width(w - 26.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                face(ui, &person(e.owner.as_deref().unwrap_or("")).1, 32.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(RichText::new(&e.title).size(14.0));
                    let mut line = String::new();
                    if e.archived {
                        line.push_str("✓ concluído · ");
                    }
                    if !e.tasks.is_empty() {
                        line.push_str(&i18n::trf("{done}/{n} tarefas · ", &[("done", &done.to_string()), ("n", &e.tasks.len().to_string())]));
                    }
                    line.push_str(&if replies == 1 { i18n::tr("1 resposta").to_string() } else { i18n::trf("{n} respostas", &[("n", &replies.to_string())]) });
                    let last = room.messages.iter().filter(|m| m.epic_id.as_deref() == Some(&e.id)).filter_map(|m| local_time(&m.at)).max();
                    if let Some(t) = last {
                        let min = (Local::now() - t).num_minutes();
                        line.push_str(&match min {
                            ..1 => " · agora".to_string(),
                            1..60 => format!(" · última há {min} min"),
                            60..1440 => format!(" · última há {} h", (min as f32 / 60.0).round()),
                            _ => format!(" · última há {} d", (min as f32 / 1440.0).round()),
                        });
                    }
                    ui.label(RichText::new(line).size(12.0).color(p.muted_fg));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    icons::icon(ui, Icon::ArrowRight, 16.0, p.muted_fg);
                });
            });
        })
        .response
        .interact(Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.hovered() {
        ui.painter().rect_filled(resp.rect, radius::XL, p.accent.gamma_multiply(0.5));
    }
    resp
}

/// `png` scaled into `r` (pixels) of `img`, only its part inside `clip`.
fn paste_png(img: &mut egui::ColorImage, png: &[u8], r: egui::Rect, clip: egui::Rect) {
    let Ok(snap) = image::load_from_memory(png) else { return };
    let (w, h) = (r.width().round() as u32, r.height().round() as u32);
    if w == 0 || h == 0 {
        return;
    }
    let clip = clip.intersect(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(img.size[0] as f32, img.size[1] as f32)));
    let snap = image::imageops::resize(&snap.to_rgba8(), w, h, image::imageops::FilterType::Triangle);
    for (x, y, px) in snap.enumerate_pixels() {
        let at = pos2(r.min.x.round() + x as f32, r.min.y.round() + y as f32);
        if clip.contains(at) && (at.x as usize) < img.size[0] && (at.y as usize) < img.size[1] {
            let [r, g, b, a] = px.0;
            img.pixels[at.y as usize * img.size[0] + at.x as usize] = egui::Color32::from_rgba_unmultiplied(r, g, b, a);
        }
    }
}

fn save_png(path: &str, img: &egui::ColorImage) {
    let Ok(f) = std::fs::File::create(path) else { return };
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), img.size[0] as u32, img.size[1] as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    if let Ok(mut w) = enc.write_header() {
        let _ = w.write_image_data(img.as_raw());
    }
}

/// A launched app (Finder, Dock, login: stderr is no terminal) keeps its log in `~/Library/Logs/deco-chat-desktop.log`
/// (Linux: `~/.cache/deco-chat-desktop.log`): its eprintln!s were lost, so "sem conexão com a sala" left nothing to read.
/// Started over past 5 MB. Not in scripted runs, nor from a terminal.
#[cfg(unix)]
fn log_to_file() {
    use std::io::IsTerminal;
    use std::os::fd::AsRawFd;
    if !cache_on() || std::io::stderr().is_terminal() {
        return;
    }
    let Some(home) = std::env::var_os("HOME") else { return };
    let path = std::path::Path::new(&home).join(if cfg!(target_os = "macos") { "Library/Logs/deco-chat-desktop.log" } else { ".cache/deco-chat-desktop.log" });
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 5 << 20) {
        let _ = std::fs::remove_file(&path);
    }
    if let Ok(f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        // SAFETY: dup2 onto fd 2 of a file we hold open; the File may then drop (fd 2 keeps the file).
        unsafe { libc::dup2(f.as_raw_fd(), 2) };
        eprintln!("---- {} deco-chat-desktop {} started", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), env!("CARGO_PKG_VERSION"));
    }
}

fn main() -> eframe::Result {
    #[cfg(unix)]
    log_to_file();
    // `deco-chat-desktop post <room> <thread> <text>`: smoke test of the post path, no window.
    let args: Vec<String> = std::env::args().collect();
    // `deco-chat-desktop post-me <room> <thread> <text>`: the same, as the person (logs in on first use).
    if args.len() == 5 && args[1] == "post-me" {
        let origin = person_origin(&Client::from_cli_session().map(|c| c.origin).unwrap_or_else(|_| "https://chat.decocms.com".into()));
        let r = post_as_person(&origin, &args[2], &args[3], &args[4], &[]);
        println!("{}", r.map(|_| "ok".to_string()).unwrap_or_else(|e| format!("erro: {e:#}")));
        return Ok(());
    }
    // `deco-chat-desktop logout`: forget the person session of this server (its file).
    if args.len() == 2 && args[1] == "logout" {
        let origin = person_origin(&Client::from_cli_session().map(|c| c.origin).unwrap_or_else(|_| "https://chat.decocms.com".into()));
        Person::forget(&origin);
        println!("ok");
        return Ok(());
    }
    if args.len() == 5 && args[1] == "post" {
        let r = Client::from_cli_session()
            .and_then(|c| c.call("post", json!({"room_id": args[2], "thread": args[3], "text": args[4]})));
        println!("{}", r.map(|v| v.to_string()).unwrap_or_else(|e| format!("erro: {e:#}")));
        return Ok(());
    }
    // DECO_SIZE=<w>x<h>: the window size in points (the bench captures web and desktop at the same size).
    let size = std::env::var("DECO_SIZE")
        .ok()
        .and_then(|s| s.split_once('x').and_then(|(w, h)| Some([w.parse().ok()?, h.parse().ok()?])))
        .unwrap_or(if ds::gallery::enabled() { ds::gallery::SIZE } else { [1360.0, 860.0] });
    // Scripted runs (the benches, screenshots, probes) never take the keyboard from the person at the Mac: no Dock icon,
    // never frontmost, the window opens without focus.
    // `DECO_NOTIFY_DEMO=1` keeps the Dock icon (its badge is what it shows), still without taking focus.
    // Started from the menu bar (`--menu-bar`, what a login LaunchAgent passes): no Dock icon until the window opens.
    let scripted = !cache_on();
    // Windows: one app per person. A second launch (the Start menu while the window sits in the tray) shows the
    // first one's window and quits, as a Dock click reopens the app on macOS.
    #[cfg(windows)]
    if !scripted && win::already_running() {
        return Ok(());
    }
    let hidden = start_hidden();
    #[cfg(target_os = "macos")]
    let dock = std::env::var_os("DECO_NOTIFY_DEMO").is_some();
    let opts = eframe::NativeOptions {
        #[cfg(target_os = "macos")]
        event_loop_builder: (scripted || hidden).then(|| -> eframe::EventLoopBuilderHook {
            Box::new(move |b| {
                use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
                let policy = if dock && !hidden { ActivationPolicy::Regular } else { ActivationPolicy::Accessory };
                b.with_activation_policy(policy).with_activate_ignoring_other_apps(false);
            })
        }),
        viewport: egui::ViewportBuilder::default()
            .with_active(!scripted && !hidden)
            .with_title("deco.chat")
            // glow picks one GL config for every window from the root's: transparent, so the menu bar panel's corners
            // (panel.rs) can be; this window paints all of itself
            .with_transparent(true)
            .with_inner_size(size)
            .with_min_inner_size([900.0, 560.0])
            // The deco.chat icon (the tray app's) for the Dock when run as a bare binary; the .app has AppIcon.icns.
            .with_icon(app_icon())
            // The content fills the window, traffic lights over the rail (like Slack/Linear/Arc).
            .with_fullsize_content_view(true)
            .with_titlebar_shown(false)
            .with_title_shown(false),
        // a set size wins over the size eframe restored from the last run; the gallery is laid out for its own size
        persist_window: std::env::var_os("DECO_SIZE").is_none() && !ds::gallery::enabled(),
        ..Default::default()
    };
    eframe::run_native("deco.chat", opts, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}

/// `n` bytes from the system's secure random source (getrandom: /dev/urandom-like on unix, ProcessPrng on Windows,
/// where /dev/urandom does not exist). Never fails in practice; a failure panics rather than return zeros.
pub(crate) fn random_bytes(n: usize) -> Vec<u8> {
    let mut b = vec![0u8; n];
    getrandom::fill(&mut b).expect("system random source");
    b
}

/// The shortcut modifier as menus write it: ⌘ on macOS, Ctrl+ elsewhere (egui's `command` is Ctrl there).
pub(crate) const MOD_KEY: &str = if cfg!(target_os = "macos") { "⌘" } else { "Ctrl+" };

/// A URL in the default browser: `open` (macOS), `xdg-open` (Linux), Windows' URL handler (not `cmd /c start`,
/// which would read a `&` in the URL as its own).
pub(crate) fn open_url(url: &str) -> std::io::Result<std::process::ExitStatus> {
    #[cfg(target_os = "macos")]
    let mut cmd = std::process::Command::new("open");
    #[cfg(windows)]
    let mut cmd = std::process::Command::new("rundll32");
    #[cfg(windows)]
    cmd.arg("url.dll,FileProtocolHandler");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = std::process::Command::new("xdg-open");
    cmd.arg(url).status()
}

/// `--menu-bar` or DECO_START_HIDDEN=1: start in the menu bar only (the login LaunchAgent). Any other launch shows
/// the window.
fn start_hidden() -> bool {
    std::env::args().any(|a| a == "--menu-bar") || std::env::var("DECO_START_HIDDEN").as_deref() == Ok("1")
}

/// The window and Dock icon, decoded once at start (256 px PNG embedded in the binary).
fn app_icon() -> egui::IconData {
    let img = image::load_from_memory(include_bytes!("../assets/icon.png")).expect("assets/icon.png").into_rgba8();
    let (width, height) = img.dimensions();
    egui::IconData { rgba: img.into_raw(), width, height }
}

#[cfg(test)]
mod tests {
    use super::{Lead, TASKS_SLOT, day_label, divider_above, foot_pad, is_member, lead_of, lead_space, tasks_slot};

    #[test]
    fn only_a_member_opens_a_dm() {
        let members = vec!["ana@x.test @ana".to_string(), "bia@x.test".to_string()];
        assert!(is_member(&members, "ana@x.test") && is_member(&members, "bia@x.test"));
        assert!(!is_member(&members, "cau@x.test"), "someone who left is not a link");
        assert!(!is_member(&members, "ana"), "a handle alone is not an email");
    }

    #[test]
    fn rows_keep_the_webs_rhythm() {
        // the space from the previous message's last line to the next row's text (margin + padding)
        let gap = |l: Lead| lead_space(l).0 + lead_space(l).1;
        assert_eq!(gap(lead_of(false, false, false)), 24.0, "a new author: mt-5 + pt-1");
        assert_eq!(gap(lead_of(false, true, false)), 6.0, "a follow-up: pt-1.5");
        assert_eq!(gap(lead_of(false, true, true)), 24.0, "a follow-up under hanging faces leaves them the gap");
        assert_eq!(lead_of(true, true, false), Lead::Day);
        // a day change: 12 above the divider's 16 px line, its my-3 collapsed into the name's 24
        assert_eq!((divider_above(false), gap(Lead::Day)), (12.0, 24.0));
        assert_eq!(divider_above(true), 24.0, "mt-6 under hanging faces");
    }

    #[test]
    fn a_short_conversation_sits_at_the_foot() {
        assert_eq!(foot_pad(600.0, 200.0), 400.0);
        assert_eq!(foot_pad(600.0, 900.0), 0.0, "a long one scrolls from the top as before");
        assert_eq!(foot_pad(600.0, 0.0), 0.0, "nothing before its height is known");
    }

    #[test]
    fn newer_emoji_have_a_glyph() {
        let ctx = egui::Context::default();
        super::install_fonts(&ctx);
        ctx.run_ui(Default::default(), |_| {}).textures_delta.clear();
        let id = egui::FontId::proportional(14.0);
        // Ones egui's own NotoEmoji lacks (has_glyph is a false negative for its face: it owns the replacement ◻).
        for c in ['🦸', '🫠', '🧑'] {
            assert!(ctx.fonts_mut(|f| f.has_glyph(&id, c)), "{c} has no glyph");
        }
    }

    #[test]
    fn tasks_go_where_the_web_puts_them() {
        let s = |d: &str| tasks_slot(d).replace(TASKS_SLOT, "@");
        assert_eq!(s("# T\n\n**Objetivo:** x.\n\n## Contexto\n- a"), "# T\n\n**Objetivo:** x.\n@\n\n## Contexto\n- a");
        assert_eq!(s("# T\n\n## Tarefas\n\n- [ ] a\n- b\n\n## Fim"), "# T\n\n@\n\n## Fim");
        assert_eq!(s("oi\n[[tarefas]]\nfim"), "oi\n@\nfim");
        assert_eq!(s("# só título"), "# só título\n@");
    }
    use chrono::NaiveDate;

    #[test]
    fn day_labels() {
        let d = |y, m, d| NaiveDate::from_ymd_opt(y, m, d).unwrap();
        let today = d(2026, 11, 29);
        assert_eq!(day_label(today, today), "Hoje");
        assert_eq!(day_label(d(2026, 11, 28), today), "Ontem");
        assert_eq!(day_label(d(2026, 11, 18), today), "quarta, 18 de nov.");
        assert_eq!(day_label(d(2025, 1, 6), today), "segunda, 6 de jan. de 2025");
    }
}

#[cfg(test)]
mod limits_tests {
    use serde_json::json;

    #[test]
    fn panel_limits_are_your_agents() {
        let now = 1_800_000_000_000i64;
        let v = json!({"callable": [
            {"name": "outro", "email": "b@x", "kind": "claude", "context": {"tokens": 1, "window": 2, "limits": {"five_hour": {"p": 90, "r": now / 1000 + 60}}}},
            {"name": "claude", "email": "A@x", "kind": "claude", "context": {"tokens": 50000, "window": 200000, "limits": {"five_hour": {"p": 41.6, "r": now / 1000 + 60}, "seven_day": {"p": 12, "r": now / 1000 + 3600}}}},
            {"name": "claude-2", "email": "a@x", "kind": "codex", "context": null}
        ]});
        let (s, of) = super::my_limits(&v, "a@x", now).unwrap();
        assert_eq!(of, "@claude · Claude Code");
        assert_eq!(s.iter().map(|x| x.1).collect::<Vec<_>>(), vec![25, 42, 12]);
        assert!(super::my_limits(&json!({"callable": []}), "a@x", now).is_none());
    }
}
