// Windows release builds open no console window (the Tauri tray did the same); debug builds keep it for the logs.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod access;
mod room_memo;
mod welcome_prompt;
mod agent_queue;
mod runner;
mod setup;
mod focus_peek;
mod tweets;
mod fold;
mod room_start;
mod landing;
mod actions;
mod agent_browser;
mod agents;
mod api;
mod app_share;
mod app_update;
mod applinks;
mod archived;
mod arrive;
mod askbar;
mod asks;
mod apps;
mod audio;
mod avatar;
mod board;
mod brief;
mod triage_focus;
mod triage_thread;
mod broadcast;
mod chart;
mod chat_channel;
mod company;
mod cube;
mod place;
mod dayline;
mod composer;
mod convo_search;
mod digits;
mod doc_edit;
mod doc_text;
mod ds;
mod emoji;
#[cfg(target_os = "macos")]
mod emoji_apple;
mod feedback;
mod files;
mod files_pane;
mod fileview;
mod flip;
mod folders;
mod forward;
mod forward_ui;
mod groups;
mod github;
mod i18n;
mod icons;
mod inbox;
mod inbox_chat;
mod invite_dialog;
mod invites;
mod jobs;
mod jump;
mod bots;
mod pick;
#[cfg(target_os = "macos")]
#[cfg_attr(test, allow(dead_code))] // notify.rs leaves its outputs out of tests
mod mac;
#[cfg(windows)]
mod win;
#[cfg(target_os = "linux")]
mod linux;
// The open dialog and the paste watch, one name on both systems that have them (composer.rs).
#[cfg(target_os = "macos")]
use mac as os;
#[cfg(windows)]
use win as os;
mod live;
mod local_agents;
mod login;
mod doctor;
mod onboarding;
mod welcome;
mod history;
mod links;
mod list_pills;
mod new_thread;
mod live_ui;
mod md;
mod mermaid;
mod suggestion;
mod profile;
mod cloud;
mod connections;
mod device_lock;
mod live_frame;
mod mention;
mod mute;
mod mdkeys;
mod native_app;
mod notices;
mod snackbar;
mod notify;
mod old_hc;
mod outbox;
mod pane;
mod poll_card;
mod palette;
mod blur;
mod bridge;
mod broadcast_track;
mod broadcast_compose;
mod call;
mod call_ui;
mod switcher;
mod convos;
mod panel;
mod panels;
mod parity;
mod people;
mod person;
mod probe;
mod rail;
mod threads_peek;
mod reaction_chips;
mod room_for_you;
mod recent;
mod room_archived;
mod resume;
mod room_menu;
mod room_icon;
mod room_tint;
mod rooms;
mod rows;
mod settings;
mod skeleton;
mod system_line;
mod theme;
mod thread_actions;
mod thread_files;
mod thread_menu;
mod inbox_ask;
mod tray;
mod tray_menu;
mod typing;
mod unread;
mod update_ui;
mod unconfirmed;
mod updater;
mod smart_inbox;
mod viewer;
mod waitbar;

use api::{Client, Epic, Message, Room, RoomRef, display_text, split_from};
use chrono::{DateTime, Datelike, Local};
use egui::{
    Align, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Key,
    Layout, Margin, Rect, RichText, Sense, Stroke, Vec2, pos2, vec2,
};
use ds::radius;
use ds::tooltip::{DsTooltip, Side, Tip};
use icons::Icon;
use md::{bold, semibold};
use mute::Level;
use native_app::NativeApp;
use person::Person;

use probe::{Hits, Probe};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use theme::{DARK, LIGHT, Palette};

/// The rail's width: the web's 68 px, plus 4 on macOS for the traffic lights over it (mac::place_traffic_lights puts
/// them at x 8, 21 apart: the green one ends at 64, 8 pt before the room card).
pub(crate) const RAIL_W: f32 = if cfg!(target_os = "macos") { 72.0 } else { 68.0 };
/// How far the rail's top (the cube, the Conversas ativas block around it, the rule and everything under them) moves
/// down on macOS so the block's rounded top starts 8 pt under the traffic lights (they end 23 pt from the window's top,
/// LIGHTS_BOTTOM), not against them (Thales' screenshot: the block's grey top touched the three buttons). The
/// lights are AppKit points and don't follow egui's zoom, so the gap is kept at any zoom. 0 elsewhere (no lights).
pub(crate) fn rail_lift(zoom: f32) -> f32 {
    if !cfg!(target_os = "macos") {
        return 0.0;
    }
    // the block's top is 18 pt from the rail's top (cube centre 42, block 24 above it)
    ((LIGHTS_BOTTOM + 8.0) / zoom.max(0.1) - 18.0).max(0.0)
}
/// Where the macOS traffic lights end, in points from the window's top (AppKit: 14 pt buttons, 9 pt down).
const LIGHTS_BOTTOM: f32 = 23.0;
/// The rail's gap between tiles (gap-2.5), and after the last one, above the bottom buttons.
const RAIL_GAP: f32 = 10.0;
/// The least the rail keeps for its rooms (py-1.5, one 36 pt tile, gap-2.5) under the unread DMs' faces.
const RAIL_MIN_LIST: f32 = 52.0;

/// The sidebars' "more below" fade: a little taller and stronger than egui's (20 pt at 50 %), Rafael's ask.
const SIDEBAR_FADE: egui::style::ScrollFadeStyle = egui::style::ScrollFadeStyle { strength: 0.8, size: 32.0 };

// ---- network: one worker thread, one bounded poller ----

/// A cached room's server state with its resume point (`Room::state`, rooms.rs) to the live worker (`Cmd::Saved`).
fn send_saved(tx: &std::sync::mpsc::Sender<Cmd>, room: &Room) {
    if let Some(state) = &room.state {
        tx.send(Cmd::Saved(room.room_id.clone(), state.clone())).ok();
    }
}

enum Cmd {
    Inbox,
    Room(String),
    /// Live only, before its `Room`: the room's copy from disk (`Room::state`), so its first read resumes from it.
    Saved(String, std::sync::Arc<serde_json::Value>),
    /// A composer send (outbox.rs): the `msg` command with its client_id; its answer comes back as `Ev::Sent`.
    Post { room: String, cmd: serde_json::Value },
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
    /// Live only: the snackbar's "Tentar de novo" on "Sem conexão": the socket now (no backoff) and /api/me.
    Reconnect,
    /// A room command as the person (`{"t": …}`: doc, doc.versions, decision.del, reminder.*): over the live
    /// socket, else a one-off socket.
    RoomCmd { room: String, cmd: serde_json::Value },
    /// A task write through /mcp (set_task_status, add_task, update_thread): only with no person session.
    Write { room: String, tool: &'static str, args: serde_json::Value },
    /// The "Entrar" button: log the person in (browser), then go live without a relaunch. Its number is
    /// `person::login_begin`'s: a cancelled or replaced login ends quietly.
    Login(u64),
    /// Live only: keep these rooms' sockets warm (peeks), newest first.
    Warm(Vec<String>),
    /// Live only: read /api/me again (the window came forward: the rail may have changed elsewhere, e.g. reordered).
    Me,
    /// Live only: the home opened (read its Inbox now and on each change) or closed.
    Home(bool),
    /// Live only: the window is seen (focused, not minimized) or not: `room.here`'s `visible` (live.rs).
    Visible(bool),
    /// The pinned rooms' hover list opened (convos.rs): your threads of every room.
    /// `via`: "pins" (a hover list) or "folder" (the star opened the folder), counted apart by the server.
    Pins(&'static str),
    /// A room's Pra você: a page of `/api/inbox/threads?room=` (room_for_you.rs).
    RoomForYou(room_for_you::Read),
    /// "Sair da conta": the live thread drops its open, warm and home rooms (live.rs `In::Forget`).
    Forget,
    /// Live only: the room of the call this app is in (its `call.get`), None when in none.
    CallRoom(Option<String>),
    /// Live only: your `typing.start` / `typing.end` in a room (typing.rs), quiet.
    Typing { room: String, cmd: serde_json::Value },
}

impl Cmd {
    /// What it does, as its failure says it: "Não deu para <ação>." (an i18n.rs key; snackbar.rs is the translator).
    fn action(&self) -> &'static str {
        match self {
            Cmd::Inbox | Cmd::Home(_) | Cmd::Pins(_) | Cmd::RoomForYou(_) => "Não deu para carregar as salas.",
            Cmd::Room(_) | Cmd::Saved(..) | Cmd::Older { .. } | Cmd::Thread(_) | Cmd::Warm(_) => "Não deu para carregar a sala.",
            Cmd::Post { .. } => "Não deu para enviar a mensagem.",
            Cmd::App { .. } | Cmd::DocWeb { .. } | Cmd::Tool(..) | Cmd::Spec { .. } => "Não deu para abrir o app.",
            Cmd::File { .. } => "Não deu para carregar o arquivo.",
            Cmd::RoomCmd { cmd, .. } => snackbar::action_of(cmd["t"].as_str().unwrap_or("")),
            Cmd::Write { .. } => "Não deu para salvar a tarefa.",
            Cmd::Login(_) => "Não deu para entrar.",
            Cmd::Reconnect | Cmd::Me | Cmd::Visible(_) | Cmd::Forget | Cmd::CallRoom(_) | Cmd::Typing { .. } => "Não deu para conectar.",
        }
    }
}

enum Ev {
    Me(String),
    /// Your full name (/api/me).
    Name(String),
    Inbox(Vec<RoomRef>),
    /// The home sidebar's DMs (live.rs `Out::Dms`): your own DM's id, the ones you have talked in.
    /// Then your group conversations and how many DMs and groups you archived.
    Dms(String, Option<RoomRef>, Vec<(RoomRef, String)>, Vec<groups::Group>, u32),
    /// Who of your contacts is online (live.rs `Out::Presence`).
    Presence(Vec<(String, bool)>, bool),
    Room(Room),
    Posted(String),
    /// A composer send's call left (its client_id): its deadline starts now (outbox.rs `left`).
    Left(String),
    /// The room's answer to a composer send, by its client_id ("offline": it never left).
    Sent(String, Result<(), String>),
    App { name: String, html: String, tool: serde_json::Value },
    /// The app's server answered its `ui` with 401 `sign_in`: "Entre pra abrir este app" (web AppFrame `signin`).
    AppSignIn { name: String },
    /// The app's HTML didn't come (web AppFrame `error`): "Não deu para abrir o app." with "Tentar de novo".
    AppFailed { name: String },
    DocWeb { room: String, name: String, r: Result<(String, serde_json::Value), String> },
    Tool(native_app::Call, Option<String>, Result<serde_json::Value, String>),
    Spec { name: String, key: Option<String>, r: Result<serde_json::Value, String> },
    File { key: Option<String>, r: Result<String, String> },
    /// A call that failed: the action it was ("Não deu para <ação>.", the snackbar's line) and its raw words (the log's).
    Error(&'static str, String),
    /// The open room refused you (live.rs `Out::NoAccess`): the room's screen says so instead of its skeleton.
    NoAccess(String),
    /// A command the live room took (its room, its method).
    Done(String, String),
    /// A command or post that didn't go (its room, its method, why): that room's composer stops "sending".
    Failed(String, String, String),
    /// The answer to a thread's delete, restore or rename (live.rs `Out::Epic`).
    Epic { room: String, method: String, id: String, failed: Option<thread_actions::Failure>, revision: Option<i64>, error: String },
    /// A room's agents changed ("*" = any): People reads them again.
    Agents(String),
    /// Reading live as the person (true) or polling /mcp as the agent (false).
    Live(bool),
    /// The live channel is up (true) or can't connect (false: offline).
    Online(bool),
    /// The person's session can't be renewed (true) or is back after "Entrar de novo" (false).
    Expired(bool),
    /// /api/me can't be read for a while (live.rs Retry), or can again.
    Unreachable(bool),
    /// "Entrar de novo" did not log in (why).
    LoginFailed(String),
    /// What waits on you in all rooms (/api/me waits): the cube's red number is how many.
    Waiting(Vec<api::Wait>),
    Counts(live::ThreadCounts),
    /// Room invites and message requests waiting for your yes (/api/me invites, requests): invites.rs, in the foot.
    Invites(Vec<invites::Invite>, Vec<invites::Request>, Vec<String>),
    /// Something in a room you don't have open is for you (`/realtime` alert): notify.rs.
    Alert { book: String, title: String, thread: String, unread: bool },
    /// The home's Inbox (`GET /api/inbox` as the person), and why it could not be read.
    HomeInbox(inbox::InboxResult),
    /// Your open threads of every room, for the pinned rooms' hover list (convos.rs).
    Pins(Result<Vec<inbox::InboxThread>, String>),
    /// A room's Pra você page (room_for_you.rs), or why it could not be read.
    RoomForYou(room_for_you::Read, Result<inbox::ThreadsPage, String>),
    HomeInboxFailed(String),
    /// The Inbox's page is read again at once (live.rs `Out::HomeInboxLoading`): Todas keeps its order until it comes.
    HomeInboxLoading,
    /// Who you can DM at once (/api/me people + friends): the new-message search.
    Contacts(Vec<(String, String)>),
    /// Your folders on the rail (/api/me `folders`), just before its rooms (`Inbox`).
    Folders(Vec<rail::Folder>),
    /// A room's call (live.rs `Out::Call`).
    Call { book: String, call: call::RoomCall },
    /// A DM's call rings you, or that ring stopped (live.rs `Out::Ring`).
    Ring(serde_json::Value),
    /// An /api/me answer as it came (live.rs `Out::MeCopy`): the account's copy on this device (`Cache`).
    MeCopy(serde_json::Value),
    /// Someone types in a room's thread, stopped, or wrote there (live.rs `Out::Typing`).
    Typing { book: String, by: String, thread: String, start: bool, message: bool },
    /// The app's call engine, made with the person session (cargo feature `calls`).
    #[cfg(feature = "calls")]
    CallHub(call::hub::Handle),
}

/// An event about the account that was on screen when "Sair da conta" ran (signed out, the session over): dropped, so a
/// read already on its way (/api/me, a room, the Inbox) doesn't draw the old account again. A new login (the session
/// live again) lets them through.
fn stale_after_sign_out(ev: &Ev, signed_out: bool, expired: bool) -> bool {
    signed_out
        && expired
        && matches!(
            ev,
            Ev::Me(_) | Ev::Name(_) | Ev::Inbox(_) | Ev::Dms(..) | Ev::Presence(..) | Ev::Room(_) | Ev::Waiting(_) | Ev::Counts(_) | Ev::Invites(..)
                | Ev::Alert { .. } | Ev::HomeInbox(_) | Ev::Pins(_) | Ev::RoomForYou(..) | Ev::Contacts(_) | Ev::Folders(_) | Ev::Agents(_) | Ev::Ring(_) | Ev::MeCopy(_)
        )
}

/// A live.rs event as the window takes it (the network's, and the account's saved copy drawn at launch: `copy_outs`).
fn ev_of(o: live::Out) -> Ev {
    match o {
        live::Out::Me(e) => Ev::Me(e),
        live::Out::Name(n) => Ev::Name(n),
        live::Out::Room(r) => Ev::Room(r),
        live::Out::Rooms(r) => Ev::Inbox(r),
        live::Out::MeCopy(v) => Ev::MeCopy(v),
        live::Out::Dms { own, own_ref, talked, groups, archived } => Ev::Dms(own, own_ref, talked, groups, archived),
        live::Out::Presence { people, all } => Ev::Presence(people, all),
        live::Out::Folders(f) => Ev::Folders(f),
        live::Out::Error(e) => Ev::Error("Não deu para carregar a sala.", e),
        live::Out::NoAccess(r) => Ev::NoAccess(r),
        live::Out::Done(room, m) => Ev::Done(room, m),
        live::Out::Failed(room, method, e) => Ev::Failed(room, method, e),
        live::Out::Epic { room, method, id, failed, revision, error } => Ev::Epic { room, method, id, failed, revision, error },
        live::Out::Left(c) => Ev::Left(c),
        live::Out::Sent(c, r) => Ev::Sent(c, r),
        live::Out::Agents(b) => Ev::Agents(b),
        live::Out::Online(on) => Ev::Online(on),
        live::Out::Expired(on) => Ev::Expired(on),
        live::Out::Unreachable(on) => Ev::Unreachable(on),
        live::Out::Waiting(w) => Ev::Waiting(w),
        live::Out::Counts(c) => Ev::Counts(c),
        live::Out::Invites(l, q, s) => Ev::Invites(l, q, s),
        live::Out::Alert { book, title, thread, unread } => Ev::Alert { book, title, thread, unread },
        live::Out::HomeInbox(Ok(r)) => Ev::HomeInbox(r),
        live::Out::HomeInbox(Err(e)) => Ev::HomeInboxFailed(e),
        live::Out::HomeInboxLoading => Ev::HomeInboxLoading,
        live::Out::Pins(r) => Ev::Pins(r),
        live::Out::RoomForYou(read, r) => Ev::RoomForYou(read, r),
        live::Out::Contacts(c) => Ev::Contacts(c),
        live::Out::Call { book, call } => Ev::Call { book, call },
        live::Out::Ring(v) => Ev::Ring(v),
        live::Out::Typing { book, by, thread, start, message } => Ev::Typing { book, by, thread, start, message },
    }
}

fn spawn_worker(ctx: egui::Context) -> (Sender<Cmd>, Sender<Ev>, Receiver<Ev>) {
    let (cmd_tx, cmd_rx) = channel::<Cmd>();
    let (ev_tx, ev_rx) = channel::<Ev>();
    let poll_tx = cmd_tx.clone();
    let copy_tx = ev_tx.clone();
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
                    let action = cmd.action();
                    let r = match cmd {
                        Cmd::App { room, name, conn } => match apps::fetch_app(&client, &origin, &room, conn.as_deref(), &name) {
                            Ok((html, tool)) => Ok(Ev::App { name, html, tool }),
                            // the app's own server wants you signed in there: not an error, and not the session's
                            Err(e) if person::is_sign_in(&e) => Ok(Ev::AppSignIn { name }),
                            // said in the pane with a way forward, not a snackbar that closes it
                            Err(e) => {
                                eprintln!("error: app {name}: {e:#}");
                                Ok(Ev::AppFailed { name })
                            }
                        },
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
                    let _ = ev_tx.send(r.unwrap_or_else(|e| Ev::Error(action, format!("{e:#}"))));
                    ctx.request_repaint();
                }
            });
        }
        // With a person session the open room and the rail come live over the sockets (src/live.rs); else /mcp polls.
        let start_live = |p: Person| {
            // the app's call, on the same person session (one per process: a later login reuses it)
            #[cfg(feature = "calls")]
            {
                static HUB: std::sync::Once = std::sync::Once::new();
                let (tx, ctx, p) = (ev_tx.clone(), ctx.clone(), p.clone());
                HUB.call_once(move || {
                    let wake = ctx.clone();
                    let h = call::hub::spawn(call::api::Http { person: p }, call::media::new_media(!cache_on()), Default::default(), move || wake.request_repaint());
                    let _ = tx.send(Ev::CallHub(h));
                    ctx.request_repaint();
                });
            }
            let (tx, ctx) = (ev_tx.clone(), ctx.clone());
            live::spawn(p, move |o| {
                let _ = tx.send(ev_of(o));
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
                (Cmd::Post { room, cmd }, Some(l)) => {
                    l.send(&room, cmd);
                    continue;
                }
                (Cmd::RoomCmd { room, cmd }, Some(l)) => {
                    l.send(&room, cmd);
                    continue;
                }
                (Cmd::Saved(id, state), l) => {
                    if let Some(l) = l {
                        l.saved(&id, state);
                    }
                    continue;
                }
                (Cmd::Warm(ids), l) => {
                    if let Some(l) = l {
                        l.warm(ids);
                    }
                    continue;
                }
                (Cmd::Forget, l) => {
                    if let Some(l) = l {
                        l.forget();
                    }
                    continue;
                }
                (Cmd::Me, l) => {
                    if let Some(l) = l {
                        l.me();
                    }
                    continue;
                }
                (Cmd::Reconnect, l) => {
                    if let Some(l) = l {
                        l.reconnect();
                    }
                    continue;
                }
                (Cmd::Home(open), l) => {
                    if let Some(l) = l {
                        l.home(open);
                    }
                    continue;
                }
                (Cmd::Visible(seen), l) => {
                    if let Some(l) = l {
                        l.visible(seen);
                    }
                    continue;
                }
                (Cmd::Pins(via), l) => {
                    match l {
                        Some(l) => l.pins(via),
                        // no person session: nothing reads it (the list says it could not)
                        None => send(Ev::Pins(Err("no person session".into()))),
                    }
                    continue;
                }
                (Cmd::RoomForYou(read), l) => {
                    match l {
                        Some(l) => l.room_for_you(read),
                        // no person session: the room's own copy draws Pra você (its preview)
                        None => send(Ev::RoomForYou(read, Err("no person session".into()))),
                    }
                    continue;
                }
                (Cmd::CallRoom(room), l) => {
                    if let Some(l) = l {
                        l.call_room(room);
                    }
                    continue;
                }
                (Cmd::Typing { room, cmd }, l) => {
                    if let Some(l) = l {
                        l.typing(&room, cmd);
                    }
                    continue;
                }
                (cmd @ (Cmd::App { .. } | Cmd::DocWeb { .. } | Cmd::Tool(..) | Cmd::Spec { .. } | Cmd::File { .. } | Cmd::Write { .. }), _) => {
                    let _ = fetch_tx.send(cmd);
                    continue;
                }
                (cmd, _) => cmd,
            };
            let action = r.action();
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
                Cmd::Post { room, cmd } => {
                    let client = cmd["client_id"].as_str().unwrap_or_default().to_string();
                    send(Ev::Left(client.clone()));
                    let t = Instant::now();
                    let r = person::with(&origin, |p| p.command(&room, cmd)).map(|_| ());
                    if let Err(e) = &r {
                        eprintln!("send: {room} {client}: failed after {} ms: {e:#}", t.elapsed().as_millis());
                    }
                    let ok = r.is_ok();
                    // the room's refusal by its words (an RPC error); anything else may have run: lost
                    let r = r.map_err(|e| person::rpc_error(&e).map_or_else(|| "failed".to_string(), |r| r.message.clone()));
                    send(Ev::Sent(client, r));
                    let r = Ok(Ev::Posted(room));
                    // that post may have logged the person in: go live now
                    if ok && live.is_none() {
                        live = live_person(&origin).map(start_live);
                        send(Ev::Live(live.is_some()));
                    }
                    r
                }
                // live with an expired session ("Entrar de novo"): the login on a thread of its own (it waits up to 5 min
                // on the browser); the live worker sees the new session and connects again (person::Store::install)
                Cmd::Login(n) if live.is_some() => {
                    let (origin, tx, ctx) = (origin.clone(), ev_tx.clone(), ctx.clone());
                    std::thread::spawn(move || {
                        let _ = tx.send(match Person::login(&origin, n) {
                            Ok(_) => Ev::Expired(false),
                            // cancelled or replaced: the app already moved on
                            Err(e) if e.is::<person::Superseded>() => return,
                            Err(e) => Ev::LoginFailed(format!("{e:#}")),
                        });
                        ctx.request_repaint();
                    });
                    continue;
                }
                Cmd::Login(n) => match Person::login(&origin, n) {
                    Ok(p) => {
                        live = Some(start_live(p));
                        Ok(Ev::Live(true))
                    }
                    Err(e) if e.is::<person::Superseded>() => continue,
                    Err(e) => Err(e),
                },
                // not live: `room.command` over /api/rpc on this thread
                Cmd::RoomCmd { room, cmd } => {
                    let method = cmd["t"].as_str().unwrap_or("").to_string();
                    let epic = live::epic_answer(&cmd).map(|id| (cmd["t"].as_str().unwrap_or("").to_string(), id));
                    let out = person::with(&origin, |p| p.command_revision(&room, cmd));
                    // a thread's delete, restore or rename: its own answer, never the "Failed" banner
                    if let Some((method, id)) = epic {
                        let failed = out.as_ref().err().map(thread_actions::failure);
                        let revision = out.as_ref().ok().and_then(|(_, r)| *r);
                        let error = out.as_ref().err().map(thread_actions::error_text).unwrap_or_default();
                        send(Ev::Epic { room: room.clone(), method, id, failed, revision, error });
                        if out.is_err() {
                            continue;
                        }
                    }
                    Ok(match out {
                        Ok(_) => Ev::Posted(room),
                        // a delete or edit the room refused (not yours, gone): the server's words, which the snackbar
                        // says in the person's (snackbar.rs REFUSALS), else the action that failed (by its method)
                        Err(e) => Ev::Failed(room, method, person::rpc_error(&e).map_or_else(|| format!("{e:#}"), |r| r.message.clone())),
                    })
                }
                // handled above (the fetches on their own thread)
                Cmd::Older { .. } | Cmd::Thread(_) | Cmd::Warm(_) | Cmd::Saved(..) | Cmd::Me | Cmd::Reconnect | Cmd::Home(_) | Cmd::Visible(_) | Cmd::Pins(_) | Cmd::RoomForYou(_) | Cmd::Forget | Cmd::CallRoom(_) | Cmd::Typing { .. } => continue,
                Cmd::App { .. } | Cmd::DocWeb { .. } | Cmd::Tool(..) | Cmd::Spec { .. } | Cmd::File { .. } | Cmd::Write { .. } => continue,
            };
            send(r.unwrap_or_else(|e| Ev::Error(action, format!("{e:#}"))));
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
    (cmd_tx, copy_tx, ev_rx)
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
/// eframe storage: the unsent messages (outbox.rs), as the web's localStorage `vb:outbox:*`.
const OUTBOX_KEY: &str = "outbox";
/// The unsent message `DECO_COMPOSER_DEMO` puts in the thread.
const DEMO_TEXT: &str = "Mensagem de teste do envio";
/// eframe storage: the thread last open per room (`App::room_views`, resume.rs).
const ROOM_VIEWS_KEY: &str = resume::VIEWS_KEY;
/// eframe storage: the deploy cards dismissed with their × (`App::prod_dismissed`, live_ui.rs `prod_dismiss_key`), as
/// the web's localStorage `vb.prod.dismissed.<email>`.
const PROD_DISMISSED_KEY: &str = "prod_dismissed";
/// eframe storage: the rooms where you opened or closed the "Fixados" block (`App::room_pins`), as the web's localStorage
/// `vb:room-pins-open`.
const ROOM_PINS_KEY: &str = "room_pins_open";
/// What eframe storage keeps of one account: its recent places, rail, folders open, Ctrl+Tab order, rooms' views, unsent messages,
/// dismissed deploy cards and closed Fixados blocks (removed on a sign-out).
const ACCOUNT_KEYS: [&str; 11] = [recent::KEY, CACHE_KEY, folders::OPEN_KEY, switcher::MRU_KEY, ROOM_VIEWS_KEY, resume::CONVO_KEY, OUTBOX_KEY, convos::KEY, convos::SLOTS_KEY, PROD_DISMISSED_KEY, ROOM_PINS_KEY];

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
    /// Your Inbox room (smart_inbox.rs), once the server named it: the cube opens it at once.
    smart_id: Option<String>,
    /// The account's copy (web state/accountCache.ts, decocms/chat#1538): this shape's version (`ACCOUNT_COPY_VERSION`),
    /// when /api/me last answered (ms), /api/me as it came (JSON) and the Inbox's threads in its pages' order (None:
    /// not read yet). Server copies only, never what this app did a moment ago. `usable` drops another version, a copy
    /// older than 7 days or another account's; a sign-out and a refused session delete it (`save`).
    v: u32,
    saved_at: i64,
    me_copy: String,
    threads: Option<Vec<inbox::InboxThread>>,
}

/// The account copy's shape (web ACCOUNT_COPY_VERSION): a copy of another one is not read.
const ACCOUNT_COPY_VERSION: u32 = 1;
/// The newest threads the copy keeps (web ACCOUNT_COPY_THREADS).
const ACCOUNT_COPY_THREADS: usize = 200;
/// A copy older than this is not read (the replica's 7 days, rooms.rs `EXPIRY`).
const ACCOUNT_COPY_MAX_AGE_MS: i64 = 7 * 24 * 3600 * 1000;

impl Cache {
    /// The copy as a launch may draw it: this version and younger than 7 days, else nothing (the next save replaces it).
    fn usable(self, now_ms: i64) -> Self {
        let fresh = self.v == ACCOUNT_COPY_VERSION && self.saved_at <= now_ms && now_ms - self.saved_at < ACCOUNT_COPY_MAX_AGE_MS;
        if fresh { self } else { Self::default() }
    }

    /// The saved /api/me, when it is this account's (`me`): another account's is never drawn.
    fn me_copy(&self) -> Option<serde_json::Value> {
        let me: serde_json::Value = serde_json::from_str(&self.me_copy).ok()?;
        (!self.me.is_empty() && me["email"].as_str() == Some(self.me.as_str())).then_some(me)
    }
}

const THEME_KEY: &str = "theme";
/// Configurações → Idioma: "pt", "en", or "" for the system's (i18n::chosen).
const LANG_KEY: &str = "lang";
/// "1" while the room sidebar is closed (the top bar's ◧ or ⌘\): a choice of this computer, like the theme.
const SIDEBAR_KEY: &str = "sidebar_closed";
/// The sidebar foot's card with your agent's row (48) alone, 4 in: you are on the rail's foot (decocms/chat#1632).
const FOOT_AGENT_H: f32 = 56.0;
/// The doc pane's dragged width (web `vb.docW`): every room and the next launch open at it.
const DOC_W_KEY: &str = "doc_w";
/// "1" while the side pane is closed (web `vb.docClosed`): a room opens it as you left it.
const DOC_CLOSED_KEY: &str = "doc_closed";
/// "doc" or "people": the pane a room opens on (web `vb.restingPane`). Only these two are remembered; Arquivos, Apps,
/// Lembretes and a file are things you open for a moment.
const RESTING_PANE_KEY: &str = "resting_pane";
/// The room sidebar's toggle keys as this computer writes them (⌘\ on macOS, Ctrl+\ elsewhere).
fn sidebar_keys() -> [&'static str; 2] {
    [if cfg!(target_os = "macos") { "⌘" } else { "Ctrl" }, "\\"]
}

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
    ["VIBEBOOK_HOME", "DECO_PROBE", "DECO_SCREENSHOT", "DECO_ORIGIN"].iter().all(|k| std::env::var_os(k).is_none())
}

/// Where the window is, for back and forward: a room's view, or the home (None), like the web's history entries.
type Place = Option<(String, View)>;

/// The rooms in the back and forward stacks that are not yours any more. Your Inbox's room (`inbox`) is a place like the
/// others though /api/me never lists it: without it ⌘[ and ⌘] skipped the Inbox.
fn gone_rooms(history: &history::Stack<Place>, inbox: Option<&str>, listed: impl Fn(&str) -> bool) -> Vec<String> {
    history.places().flatten().map(|(r, _)| r).filter(|r| inbox != Some(r.as_str()) && !listed(r)).cloned().collect()
}

/// A step back (`back`) or forward that landed on `thread` of `room`; `fresh` once an answer for that room came after it.
#[derive(Clone)]
struct Stepped {
    room: String,
    thread: String,
    back: bool,
    fresh: bool,
}

#[derive(Clone, PartialEq, Debug, Default)]
enum View {
    #[default]
    Main,
    Epic(String),
}

/// A message card's key (`m:<room>:<id>`, App::card_ui): its room and message id.
fn card_key(key: &str) -> Option<(&str, i64)> {
    let (room, id) = key.strip_prefix("m:")?.rsplit_once(':')?;
    Some((room, id.parse().ok()?))
}

/// A doc card's key in `App::cards`: negative (message ids are not), from its thread and its index in the doc.
fn doc_card_id(thread: &str, n: usize) -> i64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (thread, n).hash(&mut h);
    -((h.finish() >> 1) as i64) - 1
}

/// The view of a thread id ("main" is the main room).
fn view_of(thread: String) -> View {
    if thread == "main" { View::Main } else { View::Epic(thread) }
}

struct App {
    tx: Sender<Cmd>,
    rx: Receiver<Ev>,
    me: String,
    /// The last /api/me answer as it came and when (ms): the account's copy `save` writes (`Cache`).
    me_copy: serde_json::Value,
    copy_at: i64,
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
    /// Your private group conversations (groups.rs): with the DMs in "Conversas", never on the rail; one opens with a
    /// DM's layout.
    groups: Vec<groups::Group>,
    /// /api/me `archived_dms`: the DMs and groups you archived (DmNav's "Arquivadas" row).
    archived_dms: u32,
    /// /api/me's DMs came at least once this run (a scripted shot of a live room waits for them: the rail's DM faces).
    dms_known: bool,
    /// Your own DM's row (its last line, time, unread), for DmNav's "Você".
    own_dm_ref: Option<RoomRef>,
    /// The sidebar inbox's search field is open (closed again on a room switch).
    inbox_search: bool,
    /// Your contacts online now (`/realtime` presence): the DM rows' dots.
    online: std::collections::HashSet<String>,
    /// Your folders on the rail (/api/me `folders`).
    folders: Vec<rail::Folder>,
    /// The rail's folders on screen: open ones, a drag, a change not yet saved (folders.rs).
    rail_ui: folders::RailUi,
    /// `logout` ran (rooms::signed_out): nothing of the rail or rooms is written until an account comes back (/api/me).
    signed_out: bool,
    /// The rail's Salas da empresa (company.rs).
    company: company::Company,
    /// Room invites and message requests waiting for your yes, in the foot (invites.rs).
    invites: invites::Invites,
    /// A refused room's access page (access.rs, web AccessPage).
    access: access::Access,
    /// The agents' login dialog (panels.rs `relogin_dialog`): "Agora não" was clicked / this refusal was seen.
    relogin_hidden: bool,
    relogin_seen: bool,
    /// The guided onboarding after a login (onboarding.rs).
    onb: onboarding::Onboarding,
    /// Claude Code / Codex on this computer: installed, logged in (local_agents.rs).
    local: local_agents::Check,
    /// A room's first moments (room_start.rs): "Começando a sala" and the welcome.
    room_start: room_start::RoomStart,
    /// The welcome's end over the room it landed in (landing.rs): "Sua sala está pronta", once.
    welcome_landing: Option<landing::Landing>,
    room_menu: room_menu::RoomMenuUi,
    /// "Deletar thread" and "Renomear thread" (thread_actions.rs): what is drawn before the room takes it, the
    /// notice's Desfazer, the title being edited.
    thread_acts: thread_actions::ThreadActs,
    /// Picking messages to copy or forward, and a forward on its way to a composer (forward.rs).
    forward: forward::Forward,
    room_id: Option<String>,
    room: Option<std::sync::Arc<Room>>,
    /// The sidebar's thread lines, the acks' work and a thread's footers, kept while the room and their inputs stay
    /// the same (room_memo.rs): worked out on every frame they took most of it in a room of ~2,000 threads.
    lines_memo: Option<room_memo::RoomMemo<LinesKey, Vec<InboxLine>>>,
    works_memo: Option<room_memo::RoomMemo<i64, Vec<(live::Ack, live_ui::Work, Vec<String>)>>>,
    footers_memo: Option<room_memo::RoomMemo<(String, i64), HashMap<i64, live_ui::Footer>>>,
    /// Whether each room's live connection was up when last seen (outbox.live_again fires on false → true).
    room_connected: HashMap<String, bool>,
    /// Every visited room (memory LRU + disk), drawn on the click's frame while the socket refreshes it (rooms.rs).
    cache: rooms::Rooms,
    /// The live channel can't connect (no network): the chip says "Sem conexão" (snackbar.rs) and the rest is the cache.
    offline: bool,
    /// /api/me has failed for a while though the socket is not down: the snackbar's "Sem conexão. Reconectando…".
    unreachable: bool,
    /// The person's session can't be renewed (person::expired): the composer's bar offers "Entrar de novo", the rest
    /// is the cache. Not the network (`offline`).
    expired: bool,
    /// Your messages the room did not echo yet, every room's (outbox.rs): drawn at the end of their thread.
    outbox: outbox::Outbox,
    /// Your Claude's questions in the composer's place, by thread (askbar.rs).
    asks: askbar::Asks,
    /// The chat's rows popping in (arrive.rs: a live append, your send).
    arrivals: arrive::Arrivals,
    /// Each chat row's height the last time it was drawn, at its width, for the thread on screen (room:thread): a row
    /// far off screen takes its space without being laid out (a long thread laid out all its rows every frame).
    row_heights: (String, HashMap<String, (f32, f32)>),
    /// The conversations unread for you in all rooms (room_menu.rs `recount`, web `badge(facts, "all")`): the Dock
    /// and the window's title.
    waiting: u32,
    /// The threads unread for you that the Inbox lists (`recount`, web `badge(facts, "threads")`): the rail's cube and
    /// the Caixa de entrada row.
    cube: u32,
    /// /api/me `counts` per room and thread: the red number on a thread's row in the room (inbox.wait-badges).
    thread_counts: live::ThreadCounts,
    /// The threads read here ("room/thread" → the newest message id read, `read_open`, and each line read on screen):
    /// your read point in the room until /api/me has it (`read_point`, decocms/chat#1537), and plain at once in every list,
    /// over the Inbox page's `read_id` until it catches up (`App::thread_bold`, web intents.ts `read`, decocms/chat#1535).
    thread_reads: HashMap<String, i64>,
    /// The window's title as last set (notify::window_title: "deco.chat (3) · Produto").
    window_title: String,
    /// Those waits (/api/me): the menu bar panel's "Esperando você".
    waits: Vec<api::Wait>,
    /// The open thread's wait over the composer (waitbar.rs): folded, open, done here, ✓ Feito's Desfazer.
    wbar: waitbar::WaitBar,
    /// Who you can DM at once, from all your rooms and connections (/api/me): the new-message search.
    contacts: Vec<(String, String)>,
    /// The rail cube's turn (while an agent works in one of your rooms).
    spin: cube::Spin,
    /// The Inbox (smart_inbox.rs): its room, the sidebar's tab, "Seus agents".
    smart: smart_inbox::Smart,
    /// The Tema control's choice ("auto", "light", "dark"), kept in eframe storage.
    theme: String,
    /// The threads' box is open, in the rooms and the Inbox alike (false: closed with its ◧ or ⌘\, kept in eframe storage).
    /// `DECO_SIDEBAR=closed` closes it for a scripted run.
    sidebar_open: bool,
    /// Closed, the sidebar shows over the chat while the pointer rests on ◧, the room's name or the chat's left edge
    /// (threads_peek.rs).
    threads_peek: threads_peek::Peek,
    /// The sidebar is being drawn in the peek (no window drag, no hairline of its own: the peek's card has them).
    peeking: bool,
    view: View,
    draft: String,
    /// The room sidebar's search (InboxList): filters the inbox's threads only, never the chat's messages.
    inbox_query: String,
    /// A DM's or a group's search (convo_search.rs): the top bar's field and the Search pane.
    csearch: convo_search::Search,
    show_doc: bool,
    /// The last background error, raw (the log and the bench's checks): never drawn. The screen has the snackbar.
    error: Option<String>,
    /// Connection and background errors in the catalogue's words (snackbar.rs), over the composer.
    snack: snackbar::Snackbar,
    /// The composer's card this frame (rect, pass): where the snackbar sits.
    snack_anchor: Option<(egui::Rect, u64)>,
    /// A card's or a permission's answer on its way, by client_id (actions.rs `answer`): "Enviando…" under its card.
    answers: HashMap<String, (String, serde_json::Value)>,
    /// One that the room refused, by the message it answers (room, command, the room's words): "Não enviada · Tentar
    /// de novo" under the card (snackbar.rs `inline_line`), the same command again.
    answers_failed: HashMap<i64, (String, serde_json::Value, String)>,
    /// The room that refused you (`Ev::NoAccess`), until it opens or another room does.
    no_access: Option<String>,
    /// That room was yours until it refused you (web RoomStatus `removed`): "Você foi removido desta sala.", not the
    /// "Sem acesso" of a link to a room you never had.
    no_access_removed: bool,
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
    /// A message's app markers (`[[app:…]]` lines): the chat's newest that load live (apps::live_embeds), the older
    /// ones loaded with "Carregar app" (room, message, line), and the webviews laid out this frame (placed in `ui`).
    live_embeds: HashSet<(i64, usize)>,
    embeds_memo: Option<room_memo::RoomMemo<String, HashSet<(i64, usize)>>>,
    loaded_embeds: HashSet<(String, i64, usize)>,
    msg_webs: Vec<(String, u64, egui::Rect, egui::Rect)>,
    /// The doc's and the messages' webview apps laid out this pass, by name: one webview each, a second is a button.
    laid_out: HashSet<String>,
    /// (room, app name) → the id of the room's newest `apps/<name>.json|html` when that app was loaded (pane or doc):
    /// a live state with another id (a re-upload) loads it again (`reload_changed_apps`).
    app_files: HashMap<(String, String), Option<String>>,
    /// The file beside the chat: (its id, the newest id of its name then), for `viewer::follow_upload`.
    side_seen: Option<(String, String)>,
    /// The last `openSide` shown (live.rs `open_side`'s number).
    open_side_done: u64,
    /// Message cards by message id, with the card they were built from (a rewritten card starts over): each keeps
    /// this viewer's own state (inputs, setState), like the web's CardView. Key `m:<id>` for their `$file` read.
    cards: HashMap<i64, (serde_json::Value, NativeApp)>,
    /// Other rooms' cards and doc apps, kept while you're away so going back draws them at once (no rebuild, no reload).
    // ponytail: unbounded (one entry per visited room this run); cap with the room LRU if it ever matters.
    stash: HashMap<String, (HashMap<String, DocApp>, HashMap<i64, (serde_json::Value, NativeApp)>)>,
    /// (frames, total) of the doc pane's render time once its apps are loaded.
    doc_bench: (u32, Duration),
    /// Where back goes: the place before each navigation (None: the home). Back = ⌘[, the mouse back button, a
    /// two-finger swipe right.
    /// Forward: ⌘], the mouse forward button, a two-finger swipe left; a new navigation clears it, as a browser does.
    history: history::Stack<Place>,
    /// The thread a step back or forward landed on, until its room says whether it still exists (stepped_frame).
    stepped: Option<Stepped>,
    /// A `#f<id>` link's file, opened in the viewer once the room's messages show it (given up after 10 s).
    link_file: Option<(String, Instant)>,
    /// The web's `pre:<n>` open: a suggested thread's preview in the chat's place (suggestion.rs).
    suggestion: Option<suggestion::Open>,
    /// A person's profile page open (profile.rs, the web's /u/<who>).
    profile_page: Option<profile::Page>,
    /// The one `files.get` a missing file chip or `link_file` sends per partial read of the room (links.rs FileIndex).
    file_index: links::FileIndex,
    /// A message to bring into view and highlight (a clicked banner, a `#m<id>` link, a quote), and the search for it.
    jump: Option<jump::Jump>,
    /// The row highlighted after a jump (jump.rs Flash: in, hold, out).
    flash: Option<jump::Flash>,
    /// A jump that found its message, while the list settles around it (jump.rs Landing).
    landing: Option<jump::Landing>,
    /// The message list's first message and its offset last frame: older pages come in above without moving you.
    anchor: Option<jump::Anchor>,
    /// The thread you just started from a main-room message: its origin card offers "Desfazer" for 5 s.
    pub(crate) started: Option<jump::Started>,
    /// A "Desfazer" sent: once the room takes the `epic.del` (in a few seconds, with no error first), back to main on
    /// this message.
    undo_to: Option<(i64, Instant)>,
    /// The chat's notice over the composer ("Buscando a mensagem…"), until when.
    notice: Option<(String, Instant)>,
    /// The places you had on screen last, for ⌘K (recent.rs).
    places: recent::Places,
    /// The thread last open in each room ("main" or a thread id): a room opened by itself comes back to it (resume.rs).
    room_views: HashMap<String, String>,
    /// The DM, group or Inbox on screen last: the rail's cube comes back to it out of your DMs (resume.rs).
    last_convo: Option<String>,
    /// A thread that open_room reopened by itself, until its room answers: gone or done there, the room shows main.
    resumed: Option<(String, String)>,
    /// The deploy cards at a thread's end dismissed on this device, oldest first (live_ui.rs `prod_dismiss_key`).
    prod_dismissed: Vec<String>,
    /// The rooms where you opened (true) or closed the "Fixados" block on top of the thread list on this device, oldest
    /// first; without one it is open when the room has pins (web InboxList `pinsChoice`).
    room_pins: Vec<(String, bool)>,
    /// The "Dê uma cara pra esta sala" banners closed on this computer (room_icon.rs `hide_hint`; outlives a sign-out,
    /// as the web's localStorage `vb.roomIconHint`).
    icon_hints: Vec<String>,
    /// chat's summaries of the day in the smart Inbox: their triage, receipts and actions held for "Desfazer" (brief.rs).
    brief: brief::Briefs,
    /// The tracking cards of your broadcasts in the smart Inbox (broadcast_track.rs).
    tracks: broadcast_track::Tracks,
    /// "Novo comunicado" (broadcast_compose.rs): its dialog and the draft, kept until sent.
    compose: broadcast_compose::Compose,
    /// "Nova thread" (new_thread.rs): the launcher, its drafts and the toast after ⌘Enter.
    new_thread: new_thread::Launcher,
    /// "Mandar feedback" and "Novidades", from the rail's ? menu (feedback.rs).
    feedback: feedback::State,
    /// The composer is being drawn as Nova thread's (new_thread.rs `new_thread_composer`).
    launching: bool,
    /// The room composer is drawn as the triage's reply (triage_focus.rs `triage_composer`): its field id, its send.
    triage_composing: bool,
    /// A room just opened: its message list goes to the bottom once drawn.
    to_bottom: bool,
    /// A room was just opened: the composer takes the keyboard once it is drawn, so you can type right away.
    focus_composer: bool,
    /// The panel was shut from the keyboard (Enter on its ✕): the focus goes to the top bar's ◫, else to the composer
    /// (web #1442).
    focus_after_close: bool,
    /// The last tab was closed from the keyboard where the card shows: its first row takes the focus once drawn, the
    /// way to open the panel again (web #1433 `closePanel(…, card)`).
    focus_card_first: bool,
    /// Probe `last_tab_keys`: the last chip's × takes the keyboard focus once it is the only chip.
    probe_focus_last_x: bool,
    /// The card of panes shows beside the chat while the panel is closed (`card_fits`): the top bar has no ◫ then.
    card_beside: bool,
    /// The message list ended last frame at its newest line: a line that comes in keeps it there.
    msg_at_bottom: bool,
    /// The list's new messages (unread.rs): the "N mensagens não lidas" line it opened at, the ↓ and @ over the composer.
    unread: unread::State,
    /// Horizontal travel of the current trackpad scroll gesture (NaN once it turned vertical).
    swipe: history::Swipe,
    /// The doc pane's width: half the room beside the sidebar until its left edge is dragged, then what was dragged,
    /// kept while the app runs (the web keeps it per browser).
    doc_w: f32,
    /// The doc's edge was dragged: `doc_w` no longer follows half the room (and is saved, web `vb.docW`).
    doc_dragged: bool,
    /// The pane a room opens on is People, not the doc (web restingPane): the last of the two you chose.
    resting_people: bool,
    /// The open panes, as chips in the top bar (Rafael's mockups, Dec 2026): the pane opened from the card and Equipe,
    /// then the ones added with +; each closes with its ×. Kept in memory while you switch rooms (`pane_chips`), one
    /// list per kind of place: a DM's or the Inbox's chips never take a room's Equipe away.
    pane_tabs: HashMap<PaneSet, Vec<Pane>>,
    /// The side panel is open with no tab (web #1367/#1370, state 3): its column shows the colored launcher, centered.
    launcher: bool,
    /// Enter on the bar's ◫ opened the launcher: its first item takes the focus (web SidePanelLauncher, #1455).
    launcher_focus_first: bool,
    /// A launcher item had the focus last frame: Esc (which egui turns into no focus before the launcher draws)
    /// closes the panel and gives the focus back to ◫, else to the composer (web #1455).
    launcher_had_focus: bool,
    /// The bar's ◫ had the focus this frame (`narrow_panel_keys`).
    toggle_focused: bool,
    /// The column's last open width: it slides shut from there.
    col_last: f32,
    /// (pointer x, width) when the drag started: the edge follows the pointer, as on the web.
    resize_from: Option<(f32, f32)>,
    /// Message list scroll offset, for the bench's scroll check.
    msg_scroll: f32,
    /// The list was scrolled up since this room/thread opened: the "Carregando…" line may load (live_ui::wants_older).
    older_armed: bool,
    /// An offset for the message list's next pass (older messages came in above: the place you read, kept).
    msg_offset: Option<f32>,
    /// The wheel left over last pass with the pointer on the message list (`wheel_left`): the list takes it this pass.
    wheel_left: f32,
    /// The message list's content height last frame (V1: a short conversation is padded down to the composer).
    msg_content_h: f32,
    /// The floating day pill over the message list while it scrolls (dayline.rs).
    day_pill: dayline::Pill,
    /// The small lines (reminders, issues, deploys) opened by a click: (room, their row's first message).
    open_notices: HashSet<(String, i64)>,
    /// Named rects of this frame (bench targets) and the bench's input script, when DECO_PROBE is set.
    hits: Hits,
    probe: Option<Probe>,
    frames_loaded: u32,
    /// `DECO_SWITCH_BENCH=1`: the room switch being timed (room, clicked at), the step, and when the next one is due.
    switch: Option<(String, Instant)>,
    switch_step: u8,
    switch_due: Option<Instant>,
    /// The message whose hover toolbar is up, and the toolbar's rect (the pointer may move onto it, above the row).
    toolbar: Option<(i64, egui::Rect)>,
    /// The sidebar inbox's chip: "you" (Pra você), "all" (Todas) or "done".
    filter: &'static str,
    /// The room list's open row and the place it had when it opened ("room/thread", index): it stays there while it is
    /// open, read or not, and in Pra você even when it no longer waits on you (Gui, thread 000df478: a clicked thread
    /// never leaves the list). Another thread or the main conversation lets it go to its place.
    thread_hold: Option<(String, usize)>,
    /// The room list's rows as last drawn ("room/thread"), where `thread_hold` takes the place from.
    thread_drawn: Vec<String>,
    /// The chip you last picked and the room whose landing chip is decided (ChipLanding).
    chip_landing: ChipLanding,
    /// The open room's Pra você from the server (room_for_you.rs, web RoomScene `scopedForYou`).
    room_for_you: room_for_you::Scope,
    /// DECO_FRAMES: the UI's time per frame.
    frame_times: Vec<Duration>,
    born: Instant,
    /// Room writes in flight and their UI state (reply, edit, popups, confirms): src/actions.rs.
    acts: actions::Acts,
    /// Your reactions drawn before the room has them, every room's (web optimisticReactions.ts): unconfirmed.rs.
    reacts: unconfirmed::Reactions,
    /// The composer's files, suggestions, emoji picker and per-thread drafts (composer.rs).
    comp: composer::Composer,
    /// The line over the composer while a pane is expanded (focus_peek.rs).
    peek: focus_peek::Peek,
    /// Queue rows taken out with × (agent_queue.rs), until the room's ack drops them.
    queue_dismissed: HashSet<i64>,
    /// Who types in the open room (the line over the composer) and your own typing: typing.rs.
    typers: typing::Typers,
    typing: typing::Sender,
    /// The room and thread your typing was last for, and the draft then (an edit is a change of it).
    typing_at: (String, String, String),
    /// Home, ⌘K, the right pane's panels, the dialogs and their background jobs (panels.rs, palette.rs).
    nav: panels::Nav,
    /// The doc bar's editing, versions and expand (doc_edit.rs); the Decisões and Lembretes panes (board.rs).
    doc: doc_edit::DocEdit,
    board: board::Board,
    /// Ctrl+Tab's room switcher (switcher.rs).
    switcher: switcher::Switcher,
    /// The rooms you starred, pinned under the cube, and their hover list (convos.rs).
    convos: convos::Convos,
    /// The foot's agent picker (agents.rs).
    picker: agents::Picker,
    /// The Dock badge, banners and sound (notify.rs).
    notify: notify::Notifier,
    /// The menu bar icon and its core (tray.rs), None when no core runs.
    tray: Option<tray::Tray>,
    /// Started from the menu bar (`--menu-bar`): the window is hidden from the first frames.
    start_hidden: bool,
    /// Opened by an update (`--updated`, updater.rs): the window fades in once its first frame is drawn.
    fade_in: Option<Instant>,
    /// DECO_TRAY_CLICK (tray_test): steps done, and a click on the update row to inject.
    tray_steps: usize,
    tray_row_click: bool,
    /// The menu bar icon's panel (panel.rs): a left click on the icon.
    panel: panel::Panel,
    /// The home's Inbox: the last /api/inbox, its tab, the open item, ✓'s Undo window (inbox.rs, drawn in panels.rs).
    inbox: inbox::Inbox,
    /// Whether the live worker was last told the home is open (it reads the Inbox while it is).
    home_told: bool,
    /// The agent browser's live view (agent_browser.rs): the hub's state and frames, the pane "Browser do agent".
    browser: agent_browser::Live,
    /// The pane opened itself when an agent started to drive the browser in this room (it closes itself again).
    browser_auto: Option<bool>,
    /// The hub said "active" on the last frame: an agent drives the browser.
    browser_was_active: bool,
    /// Rooms' calls and the app's own (call_ui.rs, call/).
    calls: call_ui::Calls,
    /// Configurações, opened from your row at a sidebar's foot (settings.rs).
    settings: settings::Settings,
    /// "Exigir Touch ID ao abrir" and its lock screen (device_lock.rs).
    device_lock: device_lock::DeviceLock,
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

/// A doc app's HTML for its first webview, only once it shows: off screen (below the fold, under a popup) the HTML
/// stays for the frame it scrolls in. Taking it first lost it, and that embed stayed blank for good.
fn take_when_shown(show: Option<egui::Rect>, html: &mut Option<String>) -> Option<(egui::Rect, String)> {
    let vis = show?;
    Some((vis, html.take()?))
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

/// The apps among `names` whose newest file in `files` is another than the one stamped in `stamps` when they loaded;
/// the stamps take the current ids. A name never stamped (loaded before the room's files were known) is not reloaded,
/// nor one the list doesn't show (the state lists the newest 12 files: an older one is not a change).
fn changed_apps(stamps: &mut HashMap<(String, String), Option<String>>, room: &str, files: &[serde_json::Value], names: impl Iterator<Item = String>) -> Vec<String> {
    names
        .filter(|name| {
            let Some(now) = apps::app_file(files, name) else { return false };
            stamps.insert((room.into(), name.clone()), Some(now.clone())).is_some_and(|was| was.as_ref() != Some(&now))
        })
        .collect()
}

/// An `openSide` older than this when its room's state is read is not shown (it came while that room was not open).
const OPEN_SIDE_FRESH: Duration = Duration::from_secs(30);
const DOC_MIN: f32 = 260.0;
const CHAT_MIN: f32 = 320.0;
/// The conversation's side gutters: inside its ScrollArea (a content margin), so the wheel scrolls it over them too.
const CHAT_GUTTER: f32 = 24.0;

/// The doc's width before its edge is dragged: half the room right of the sidebar (`room`), never under DOC_MIN; the
/// layout's clamp keeps CHAT_MIN for the chat.
fn doc_default(room: f32) -> f32 {
    (room * 0.5).max(DOC_MIN)
}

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
    /// Its server wants you signed in there (a 401 `sign_in` to its `ui` or a call): "Entre pra abrir este app".
    signin: bool,
    /// "Entrar" was clicked: back in the window, the app opens again.
    signin_sent: bool,
    /// It failed to load (its HTML or its webview): "Tentar de novo" in place of "Carregando app…".
    failed: bool,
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
            signin: false,
            signin_sent: false,
            failed: false,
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
        cc.egui_ctx.add_plugin(doc_edit::Grab::default());
        #[cfg(windows)]
        win::on_wake(cc.egui_ctx.clone());
        let (tx, copy_tx, rx) = spawn_worker(cc.egui_ctx.clone());
        tx.send(Cmd::Inbox).ok();
        // The last rail and room, drawn on the first frame while the network refreshes them (herdr's snapshot).
        // `logout` ran: the signed-out account's rail, room and order are not read (the first save removes them)
        let signed_out = rooms::signed_out().is_some();
        let kept = || cc.storage.filter(|_| cache_on() && !signed_out);
        let mut cache: Cache = kept().and_then(|s| eframe::get_value::<Cache>(s, CACHE_KEY)).unwrap_or_default().usable(live_ui::now_ms());
        // no read point from the copy (web `openedReadPoint`): the unread line waits for a real /api/me
        cache.rooms.iter_mut().for_each(|r| r.read_id = None);
        let me_copy = cache.me_copy();
        // the account's copy, drawn on the first frame (as an /api/me and the Inbox's first page), until the network's
        if let Some(me) = &me_copy {
            for o in live::copy_outs(me, cache.threads.as_deref()) {
                copy_tx.send(ev_of(o)).ok();
            }
        }
        let saved = cc.storage.filter(|_| cache_on()).and_then(|s| s.get_string(THEME_KEY)).unwrap_or_else(|| "auto".into());
        // Configurações → Idioma, this device's like the theme (none: the system's)
        i18n::choose(cc.storage.filter(|_| cache_on()).and_then(|s| s.get_string(LANG_KEY)).as_deref());
        let sidebar_closed = std::env::var("DECO_SIDEBAR").map(|v| v == "closed").unwrap_or_else(|_| cc.storage.filter(|_| cache_on()).and_then(|s| s.get_string(SIDEBAR_KEY)).is_some_and(|v| v == "1"));
        let theme = std::env::var("DECO_THEME").ok().filter(|t| t == "light" || t == "dark").unwrap_or(saved);
        // the side pane as you left it: its width, open or closed, Doc or Pessoas (this computer's, like the theme)
        let stored = |k: &str| cc.storage.filter(|_| cache_on()).and_then(|s| s.get_string(k));
        let saved_doc_w = stored(DOC_W_KEY).and_then(|v| stored_doc_w(&v));
        let doc_closed = stored(DOC_CLOSED_KEY).is_some_and(|v| v == "1");
        let resting_people = stored(RESTING_PANE_KEY).is_some_and(|v| v == "people");
        set_theme(&cc.egui_ctx, &theme);
        let room_id = std::env::var("DECO_ROOM").ok().or(cache.room_id);
        let mut rooms_cache = rooms::Rooms::new(&cache.me, cache_on());
        let me_before = cache.me.clone();
        let room = room_id.as_deref().and_then(|id| rooms_cache.take(id)).map(Arc::new);
        // its copy from disk first: the first read resumes from it (only what changed comes)
        if let Some(r) = &room {
            send_saved(&tx, r);
        }
        if let Some(id) = &room_id {
            tx.send(Cmd::Room(id.clone())).ok();
        }
        let warm: Vec<String> = kept().and_then(|s| eframe::get_value::<Vec<String>>(s, switcher::MRU_KEY)).unwrap_or_default();
        let warm: Vec<String> = warm.into_iter().filter(|r| Some(r) != room_id.as_ref()).take(live::PEEKS).collect();
        if !warm.is_empty() {
            // their copies from disk after them: each one's first read resumes too (only what changed comes)
            let saved: Vec<_> = warm.iter().filter_map(|id| Some(Cmd::Saved(id.clone(), rooms_cache.state(id)?))).collect();
            tx.send(Cmd::Warm(warm)).ok();
            for c in saved {
                tx.send(c).ok();
            }
        }
        let view = std::env::var("DECO_EPIC").map(View::Epic).unwrap_or(View::Main);
        let mut app = Self {
            tx,
            rx,
            places: kept().and_then(|s| eframe::get_value::<recent::Places>(s, recent::KEY)).unwrap_or_default().kept(&cache.me),
            me: cache.me,
            me_copy: me_copy.unwrap_or_default(),
            copy_at: cache.saved_at,
            my_name: cache.name,
            live: false,
            login: login::State::default(),
            rooms: cache.rooms,
            own_dm: String::new(),
            dms: vec![],
            groups: vec![],
            archived_dms: 0,
            dms_known: false,
            own_dm_ref: None,
            inbox_search: false,
            online: Default::default(),
            folders: cache.folders,
            room_menu: room_menu::RoomMenuUi::new(),
            thread_acts: Default::default(),
            forward: Default::default(),
            company: Default::default(),
            invites: invites::Invites::demo().unwrap_or_default(),
            access: access::Access::default(),
            relogin_hidden: false,
            relogin_seen: false,
            local: local_agents::Check::default(),
            onb: onboarding::Onboarding::new(
                cc.storage.filter(|_| cache_on()).and_then(|s| eframe::get_value(s, onboarding::KEY)).unwrap_or_default(),
                cc.storage.filter(|_| cache_on()).and_then(|s| eframe::get_value(s, welcome::DM_KEY)).unwrap_or_default(),
            ),
            room_start: room_start::RoomStart { seen: room_start::seen_on_start(cc.storage.filter(|_| cache_on()).and_then(|s| eframe::get_value(s, room_start::KEY)), &me_before), ..Default::default() },
            welcome_landing: None,
            signed_out,
            rail_ui: folders::RailUi::new(
                kept().and_then(|s| eframe::get_value(s, folders::OPEN_KEY)).unwrap_or_default(),
                cc.storage.filter(|_| cache_on()).and_then(|s| s.get_string(folders::WIDE_KEY)).is_some_and(|v| v == "1"),
            ),
            room_id,
            room,
            room_connected: HashMap::new(),
            lines_memo: None,
            works_memo: None,
            footers_memo: None,
            cache: rooms_cache,
            offline: false,
            unreachable: false,
            expired: false,
            arrivals: Default::default(),
            row_heights: Default::default(),
            outbox: cc.storage.filter(|_| cache_on()).and_then(|s| eframe::get_value::<outbox::Outbox>(s, OUTBOX_KEY)).unwrap_or_default().loaded(),
            asks: Default::default(),
            waiting: 0,
            cube: 0,
            window_title: String::new(),
            thread_counts: Default::default(),
            thread_reads: Default::default(),
            waits: vec![],
            wbar: Default::default(),
            contacts: vec![],
            spin: Default::default(),
            smart: smart_inbox::Smart {
                id: cache.smart_id.clone().filter(|id| smart_inbox::is_id(id)),
                // the tab last picked, this computer's (web AppShell `smartPick`)
                pill: list_pills::inbox_pill(stored(smart_inbox::TAB_KEY).as_deref()),
                ..Default::default()
            },
            theme,
            sidebar_open: !sidebar_closed,
            threads_peek: threads_peek::Peek::default(),
            peeking: false,
            view,
            draft: String::new(),
            inbox_query: String::new(),
            csearch: Default::default(),
            show_doc: std::env::var("DECO_DOC").as_deref() != Ok("0") && !doc_closed,
            error: None,
            snack: snackbar::Snackbar::default(),
            snack_anchor: None,
            answers: HashMap::new(),
            answers_failed: HashMap::new(),
            no_access: None,
            no_access_removed: false,
            sending: false,
            screenshot: std::env::var("DECO_SCREENSHOT").ok().map(|p| (p, Instant::now())),
            app: None,
            auto_app: std::env::var("DECO_OPEN_APP").ok(),
            native: None,
            bench: (0, Duration::ZERO),
            doc_apps: HashMap::new(),
            live_embeds: HashSet::new(),
            embeds_memo: None,
            loaded_embeds: HashSet::new(),
            msg_webs: vec![],
            laid_out: HashSet::new(),
            app_files: HashMap::new(),
            side_seen: None,
            open_side_done: 0,
            cards: HashMap::new(),
            stash: HashMap::new(),
            doc_bench: (0, Duration::ZERO),
            history: Default::default(),
            stepped: None,
            link_file: None,
            suggestion: None,
            profile_page: None,
            file_index: Default::default(),
            jump: None,
            flash: None,
            landing: None,
            anchor: None,
            started: None,
            undo_to: None,
            notice: None,
            older_armed: false,
            msg_offset: None,
            wheel_left: 0.0,
            prod_dismissed: kept().and_then(|s| eframe::get_value(s, PROD_DISMISSED_KEY)).unwrap_or_default(),
            room_pins: std::env::var("DECO_ROOM_PINS")
                .ok()
                .filter(|v| v == "closed")
                .map(|_| vec![("*".to_string(), false)])
                .unwrap_or_else(|| kept().and_then(|s| eframe::get_value(s, ROOM_PINS_KEY)).unwrap_or_default()),
            icon_hints: cc.storage.filter(|_| cache_on()).and_then(|s| eframe::get_value(s, room_icon::HINT_KEY)).unwrap_or_default(),
            room_views: kept().and_then(|s| eframe::get_value(s, ROOM_VIEWS_KEY)).unwrap_or_default(),
            last_convo: kept().and_then(|s| eframe::get_value(s, resume::CONVO_KEY)).unwrap_or_default(),
            resumed: None,
            brief: Default::default(),
            tracks: Default::default(),
            compose: Default::default(),
            new_thread: Default::default(),
            feedback: Default::default(),
            launching: false,
            triage_composing: false,
            to_bottom: true,
            focus_composer: cache_on(), // as the web: the caret is in the composer of the room it opens on (not in a scripted run)
            focus_after_close: false,
            focus_card_first: false,
            probe_focus_last_x: false,
            card_beside: false,
            msg_at_bottom: true,
            unread: Default::default(),
            swipe: Default::default(),
            doc_w: saved_doc_w.unwrap_or(0.0),
            doc_dragged: saved_doc_w.is_some(),
            resting_people,
            pane_tabs: HashMap::new(),
            launcher: false,
            launcher_focus_first: false,
            launcher_had_focus: false,
            toggle_focused: false,
            col_last: 0.0,
            resize_from: None,
            msg_scroll: 0.0,
            msg_content_h: 0.0,
            day_pill: Default::default(),
            open_notices: HashSet::new(),
            hits: Hits::new(),
            // traffic_lights (mac.rs `lights_probe`) runs on its own: the probe loop repaints every frame
            probe: Probe::from_env().filter(|p| p.name != "traffic_lights"),
            frames_loaded: 0,
            switch: None,
            switch_step: 0,
            switch_due: None,
            toolbar: None,
            filter: "you",
            thread_hold: None,
            thread_drawn: Vec::new(),
            chip_landing: ChipLanding::default(),
            room_for_you: room_for_you::Scope::default(),
            frame_times: vec![],
            born: Instant::now(),
            acts: actions::Acts::default(),
            reacts: Default::default(),
            comp: composer::Composer::load(cc.storage),
            peek: Default::default(),
            queue_dismissed: HashSet::new(),
            typers: Default::default(),
            typing: Default::default(),
            typing_at: Default::default(),
            nav: panels::Nav::new(&cc.egui_ctx),
            doc: Default::default(),
            board: Default::default(),
            switcher: switcher::Switcher {
                mru: kept().and_then(|s| eframe::get_value(s, switcher::MRU_KEY)).unwrap_or_default(),
                pinned: std::env::var_os("DECO_SWITCHER").is_some(),
                ..Default::default()
            },
            convos: {
                let mut c = convos::Convos::default();
                c.closed = std::env::var("DECO_PINS").map(|v| v == "closed").unwrap_or_else(|_| kept().and_then(|s| s.get_string(convos::PINS_CLOSED_KEY)).is_some_and(|v| v == "1"));
                c
            },
            picker: Default::default(),
            notify: notify::Notifier::new(cc.storage, &cc.egui_ctx),
            // Scripted runs start a core only when DECO_CHAT_TRAY_CORE or DECO_CHAT_TRAY_CLI names one (a fake): never the real one.
            tray: {
                if cache_on() {
                    tray::install_herdr_look(); // the deco look for the Herdr app, when Herdr is set up here
                }
                (cache_on() || std::env::var_os("DECO_CHAT_TRAY_CORE").is_some() || std::env::var_os("DECO_CHAT_TRAY_CLI").is_some()).then(|| tray::Tray::start(&cc.egui_ctx)).flatten()
            },
            start_hidden: start_hidden(),
            fade_in: None,
            tray_steps: 0,
            tray_row_click: false,
            panel: panel::Panel::new(),
            inbox: Default::default(),
            home_told: false,
            browser: agent_browser::Live::new(&cc.egui_ctx),
            browser_auto: None,
            browser_was_active: false,
            calls: call_ui::Calls::new(),
            settings: Default::default(),
            device_lock: device_lock::DeviceLock::load(),
        };
        #[cfg(target_os = "macos")]
        mac::watch_reopen(&cc.egui_ctx);
        #[cfg(target_os = "macos")]
        mac::edit_menu_start();
        if app.start_hidden && !app.tray.as_ref().is_some_and(|t| t.has_icon()) {
            eprintln!("tray: no menu bar icon, so the window opens");
            app.start_hidden = false;
            tray::show_window(&cc.egui_ctx, false);
        }
        app.apply_levels(); // the cached rail draws with its levels too
        // `DECO_HOME=1`: open in the Inbox's frame with no room in it (smart_inbox.rs `Landing`: the screenshots of what
        // sits under Configurações and the dialogs)
        if std::env::var_os("DECO_HOME").is_some() {
            app.nav.home = true;
        }
        // `DECO_SMART_ID=<id>`: an Inbox kept from an earlier run (its screenshots offline)
        if let Some(id) = std::env::var("DECO_SMART_ID").ok().filter(|id| smart_inbox::is_id(id)) {
            app.smart.id = Some(id);
        }
        if std::env::var_os("DECO_SETTINGS").is_some() {
            app.open_settings();
        }
        if let Ok(name) = std::env::var("DECO_NATIVE_APP") {
            app.open_native(&name);
        }
        if app.resting_people {
            app.nav.side = Some(panels::Side::People); // the pane you left open (web vb.restingPane)
        }
        if std::env::var("DECO_SIDE").as_deref() == Ok("browser") {
            app.nav.side = Some(panels::Side::Browser); // the agent browser's pane, for screenshots
        }
        if std::env::var("DECO_SIDE").as_deref() == Ok("people") {
            app.nav.side = Some(panels::Side::People); // the web's remembered pane (vb.restingPane), for the bench
            app.resting_people = true;
            app.pane_tabs.insert(PaneSet::Room, vec![Pane::Doc, Pane::People]); // as after a card's Doc row, then the Equipe chip
        }
        // DECO_EXPAND=1: the doc expanded with the column's ⤢ (screenshots)
        if std::env::var("DECO_EXPAND").as_deref() == Ok("1") {
            app.doc.expanded = true;
        }
        // DECO_OPEN_FILE=<file id>: the room's file opens beside the chat once its messages show it (screenshots)
        if let Ok(id) = std::env::var("DECO_OPEN_FILE") {
            app.link_file = Some((id, Instant::now()));
        }
        if std::env::var("DECO_SIDE").as_deref() == Ok("apps") {
            app.nav.side = Some(panels::Side::Apps); // the Apps pane, for screenshots
        }
        if std::env::var("DECO_SIDE").as_deref() == Ok("files") {
            app.nav.side = Some(panels::Side::Files);
        }
        if std::env::var("DECO_SIDE").as_deref() == Ok("reminders") {
            app.nav.side = Some(panels::Side::Reminders);
        }
        if std::env::var("DECO_SIDE").as_deref() == Ok("decisions") {
            app.doc.decisions = true; // the doc's ⋯ → Decisões, for screenshots
        }
        // DECO_PROFILE=<who>: a person's profile page (the web's /u/<who>), for screenshots
        if let Ok(who) = std::env::var("DECO_PROFILE") {
            app.open_profile(&who, Some("ana@example.test".into()).filter(|_| who == "ana"));
        }
        // DECO_AGENT_PAGE=<id>: an agent's page (the web's /a/<id>), for screenshots
        if let Ok(id) = std::env::var("DECO_AGENT_PAGE") {
            app.open_agent_page(&id);
        }
        // DECO_LOCK=1: the lock screen (the switch on), for screenshots
        if std::env::var_os("DECO_LOCK").is_some() {
            app.device_lock = device_lock::DeviceLock::locked_now();
        }
        // DECO_LIVE=<url>: a live pin's window open on that site, for screenshots
        if let Ok(url) = std::env::var("DECO_LIVE") {
            app.nav.live_frame = Some(live_frame::LiveFrame::new(url.clone(), live_frame::host_of(&url), "Ana".into()));
        }
        // DECO_SUGGESTION=<n>: the open room's suggested thread n (the web's `?t=pre:<n>`), for screenshots: the mock's
        // room ids are not link-shaped
        if let (Some(index), Some(room)) = (std::env::var("DECO_SUGGESTION").ok().and_then(|n| n.parse().ok()), app.room_id.clone()) {
            app.suggestion = Some(suggestion::Open { room, index, shown: None, answered: false });
        }
        // DECO_LINK=<a deco.chat link>: open at it (a room's message, thread, doc, file or app), as a click would
        if let Some(links::Route::Room(t)) = std::env::var("DECO_LINK").ok().and_then(|l| links::route(&l, &jobs::origin(), None)) {
            app.follow(t);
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
                None => self.warn("Não deu para abrir o app.", format!("app nativo desconhecido: {name}")),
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
            // a message card: `m:<room>:<id>` (ids restart in each room), the open room's or the home's item's
            Some(k) if k.starts_with("m:") => {
                let (room, id) = card_key(k)?;
                if self.room_id.as_deref() != Some(room) {
                    return None;
                }
                self.cards.get_mut(&id).map(|(_, a)| a)
            }
            Some(k) => match self.doc_apps.get_mut(k) {
                Some(DocApp::App(a)) => Some(a),
                _ => None,
            },
        }
    }

    fn open_room(&mut self, id: &str) {
        // a room opened by itself (the rail, the lists, the switcher, search) reopens the thread you left there (Viktor,
        // 2026-12-21, resume.rs; web #1514 and #1522 opened main); the room on screen goes to its main thread (a step
        // back can undo). A DM, a group and the Inbox open on main, as a link to a room does (open_at).
        let shown = !self.nav.home && self.room_id.as_deref() == Some(id);
        // its own sidebar, the room open beside the Inbox's list too (a DM, a group and the Inbox keep the Inbox's)
        self.smart.room_picked();
        // the room under the home keeps the thread it showed (enter_room keeps the others' as they leave)
        if let Some(r) = self.room_id.clone() {
            self.room_views.insert(r, view_key(&self.view));
        }
        self.enter_room(id);
        self.resumed = None;
        if shown {
            self.go(View::Main);
        } else if let Some(thread) = self.resume_thread(id) {
            self.resumed = Some((id.to_string(), thread.clone()));
            self.view = View::Epic(thread);
        } else {
            self.view = View::Main;
        }
        self.read_open();
    }

    /// The thread a room opened by itself comes back to (resume.rs): never in a DM, a group, the Inbox or @chat.
    fn resume_thread(&self, id: &str) -> Option<String> {
        if self.is_conversation(id) || smart_inbox::is_id(id) || id == welcome::DM_ID {
            return None;
        }
        let epics = self.room.as_ref().filter(|r| r.room_id == id).map(|r| r.epics.as_slice());
        resume::room_thread(&self.room_views, id, epics).map(String::from)
    }

    /// Once a frame: a thread open_room reopened that the room's answer no longer has (killed), or has done, gives way
    /// to the room's main, with no notice (you did not ask for that thread).
    pub(crate) fn resume_frame(&mut self) {
        let Some((room, thread)) = self.resumed.clone() else { return };
        if self.room_id.as_deref() != Some(room.as_str()) || self.view != View::Epic(thread.clone()) {
            self.resumed = None;
            return;
        }
        let Some(r) = self.room.as_ref().filter(|r| r.room_id == room && r.live.as_ref().is_some_and(|l| l.threads_known)) else { return };
        self.resumed = None;
        if !r.epics.iter().any(|e| e.id == thread && resume::open(e)) {
            self.view = View::Main;
            self.read_open();
        }
    }

    /// The rail's cube out of your DMs (resume.rs): the DM or group on screen last, at its thread. None: the cube opens
    /// the Inbox as before (in a DM, a group, the Inbox or beside its list, or when the Inbox or @chat was the last one).
    pub(crate) fn resume_convo(&self) -> Option<(String, String)> {
        let here = self.room_id.as_deref().filter(|_| !self.nav.home);
        if here.is_some_and(|id| self.is_conversation(id) || smart_inbox::is_id(id) || self.smart.beside.as_deref() == Some(id)) {
            return None;
        }
        let last = self.last_convo.clone()?;
        if last == welcome::DM_ID || chat_channel::is_id(&last) || !self.is_conversation(&last) {
            return None;
        }
        let thread = resume::resumable(self.room_views.get(&last).map(String::as_str)).unwrap_or("main").to_string();
        Some((last, thread))
    }

    /// The room `id` on screen at its main thread; open_room or open_at then picks a thread. What it shows is not read
    /// here (open_room, open_at).
    fn enter_room(&mut self, id: &str) {
        self.access.forget(); // a refused room's page reads again when it comes back
        let from = self.place();
        if self.nav.home || self.room_id.as_deref() != Some(id) {
            self.visit(from);
        }
        self.drop_landing();
        self.nav.home = false;
        self.settings.open = false; // a room or a DM from the rail: off the settings page, as a web link
        self.profile_page = None;
        // the DM, group or Inbox on screen last, for the rail's cube (resume_convo)
        if self.is_conversation(id) || smart_inbox::is_id(id) || id == welcome::DM_ID {
            self.last_convo = Some(id.to_string());
        }
        if self.room_id.as_deref() != Some(id) {
            if let Some(old) = self.room_id.take() {
                self.room_views.insert(old.clone(), view_key(&self.view));
                let docs = std::mem::take(&mut self.doc_apps).into_iter().map(|(k, d)| (k, d.park())).collect();
                let parked = (docs, std::mem::take(&mut self.cards));
                self.stash.insert(old, parked);
            }
            self.room_id = Some(id.to_string());
            // its read point before this open reads it: the room opens at its first unread line (unread.rs)
            self.unread.open_room(id, self.read_point(id));
            self.swap_room(id);
            // a new room opens on the pane you rest on (Doc or Pessoas); Arquivos, Apps, Lembretes or a file stay behind
            self.nav.side = resting_side(self.nav.side.take(), self.resting_people);
            self.view = View::Main;
            self.to_bottom = true;
            self.app = None;
            (self.doc_apps, self.cards) = self.stash.remove(id).unwrap_or_default();
        }
        self.focus_composer = true;
        // your DM with @chat (welcome.rs) lives here: no request goes out with its id
        if id == welcome::DM_ID {
            self.room = self.welcome_dm_room().map(Arc::new);
            return;
        }
        self.tx.send(Cmd::Room(id.to_string())).ok();
    }

    /// `room` at `thread` ("main": its chat) as one step back can undo.
    pub(crate) fn open_at(&mut self, room: &str, thread: &str) {
        let view = if thread == "main" || chat_channel::is_id(room) { View::Main } else { View::Epic(thread.to_string()) };
        if self.nav.home || self.room_id.as_deref() != Some(room) {
            self.enter_room(room);
            self.view = view;
            self.read_open();
        } else {
            self.go(view);
        }
    }

    /// The open room's socket reads the conversation on screen (its thread, or "main"), as opening it or picking a
    /// thread in it does: its number goes at once (web session.ts `readNow`, decocms/chat#1504), so the list draws it
    /// read in its place and does not sort itself when /api/me comes back.
    fn read_open(&mut self) {
        let Some(room) = self.room_id.clone() else { return };
        let thread = match &self.view {
            View::Main => "main",
            View::Epic(e) => e.as_str(),
        };
        live::read_now(&mut self.thread_counts, &mut self.waits, &room, thread);
        // decocms/chat#1535: up to the thread's newest line, so it is plain in every list at once
        let newest = self.room.as_ref().filter(|r| r.room_id == room).into_iter().flat_map(|r| &r.messages);
        let newest = newest.filter(|m| m.epic_id.as_deref().unwrap_or("main") == thread).map(|m| m.id).max().unwrap_or(0);
        let read = self.thread_reads.entry(format!("{room}/{thread}")).or_default();
        *read = (*read).max(newest);
        self.recount();
    }

    /// Whether a key belongs to something else this frame: a focused text field, a dialog or confirm, a menu or popover
    /// (ds::float), an egui popup or modal, ⌘K's search, the room switcher or the home over the room.
    pub(crate) fn keys_elsewhere(&self, ctx: &egui::Context) -> bool {
        self.keys_taken(ctx) || self.nav.home
    }

    /// The same, the home apart: for a request drawn on the home (askbar.rs), whose keys the home leaves to it.
    pub(crate) fn keys_taken(&self, ctx: &egui::Context) -> bool {
        ctx.egui_wants_keyboard_input()
            || self.nav.dialog.is_some()
            || self.acts.confirm.is_some()
            || self.acts.history.is_some()
            || self.nav.search.open
            || !self.switcher.items.is_empty()
            || ds::float::any_open(ctx)
            || egui::Popup::is_any_open(ctx)
            || ctx.memory(|m| m.top_modal_layer()).is_some()
    }

    /// A dialog or a confirm is up (⌘K and the room switcher too), over the room.
    fn dialog_up(&self, ctx: &egui::Context) -> bool {
        self.nav.dialog.is_some()
            || self.acts.confirm.is_some()
            || self.nav.search.open
            || self.switcher.active()
            || ctx.memory(|m| m.top_modal_layer()).is_some()
    }

    /// The open room goes to the cache and `id` comes out of it as it was last seen (None: never seen, the skeleton).
    fn swap_room(&mut self, id: &str) {
        // a post on its way belongs to the room left (its answer lands there, `in_room`): this room's composer is free
        self.sending = false;
        // the Inbox's search stays while the sidebar stays the Inbox's: a hit opened beside it, or a jump into the
        // Inbox room (web #1429); otherwise the inbox's search is this room's: another room or a DM starts without it
        let inbox_kept = self.inbox_search
            && self.csearch.room == self.smart.id.clone().unwrap_or_default()
            && (self.smart.id.as_deref() == Some(id) || self.smart.beside.as_deref() == Some(id));
        if !inbox_kept {
            self.inbox_query.clear();
            self.inbox_search = false;
            // and a conversation's search, with its pane
            self.convo_search_end();
        }
        self.forget_room_messages();
        self.forget_room_files();
        // and a jump or its highlight: ids restart in each room, so either would land on another message there
        (self.jump, self.flash, self.landing, self.anchor) = (None, None, None, None);
        if let Some(old) = self.room.take() {
            self.cache.put(Arc::unwrap_or_clone(old), true);
        }
        self.room = self.cache.take(id).map(Arc::new);
        // its copy from memory or disk goes first (open_room sends the `Room` after): the first read resumes from it
        if let Some(r) = &self.room {
            send_saved(&self.tx, r);
        }
        // a snapshot, not a connection: nothing is sent on it until the room's socket hands the room back
        if let Some(l) = self.room.as_mut().map(Arc::make_mut).and_then(|r| r.live.as_mut()) {
            l.connected = false;
        }
    }

    /// A message's card (web CardView), drawn by the native app engine with this viewer's own state; its `$file` is
    /// read once, when the card is first drawn.
    fn card_ui(&mut self, ui: &mut egui::Ui, id: i64, card: &serde_json::Value, cx: native_app::CardCx, p: &Palette) -> native_app::CardOut {
        if self.cards.get(&id).is_none_or(|(c, _)| c != card) {
            let a = NativeApp::from_card(card);
            if let (Some(file), Some(room)) = (a.file_request(), self.room_id.clone()) {
                let key = Some(format!("m:{room}:{id}"));
                self.tx.send(Cmd::File { room, file: file.into(), key }).ok();
            }
            self.cards.insert(id, (card.clone(), a));
        }
        let (_, a) = self.cards.get_mut(&id).expect("just inserted");
        let mut out = a.card_ui(ui, p, cx);
        // a LinkButton's place (`#e…`, `#doc`, `#app:room/…`), here for every card: a doc's ```card dropped it
        if let Some(r) = out.link_rect {
            self.hits.insert("card_link".into(), r);
        }
        if let Some(l) = out.link.take() {
            self.card_link(&l);
        }
        out
    }

    /// A link clicked in a message, a card or a doc of the open room: a link to this app (its chip's href, or the
    /// plain URL, on chat.decocms.com or this server: applinks.rs) or another path of this server (links.rs) opens in
    /// the app; another web link in the browser (the web's safeOpenLink).
    fn card_link(&mut self, url: &str) {
        let here = if self.nav.home { None } else { self.room_id.clone().map(|r| (r, None)) };
        self.card_link_in(url, here);
    }

    /// `card_link` with the room a bare hash (`#e…`, `#doc`, `#app:room/…`) belongs to: the open room's, or on the
    /// home the inbox row's, with its thread (None: the one the room shows).
    pub(crate) fn card_link_in(&mut self, url: &str, here: Option<(String, Option<String>)>) {
        // a link to this app (its chip, or the plain URL while the chip's answer is on its way or failed): its room,
        // thread or message here, not the browser; a room that refuses you says so here (no_access_ui)
        if let Some(place) = applinks::parse(url.strip_prefix(applinks::HREF).unwrap_or(url)) {
            let thread = Some(place.thread.unwrap_or_else(|| "main".into()));
            self.follow(links::Target { room: place.room, thread, message: place.message, ..Default::default() });
            return;
        }
        let origin = jobs::origin();
        match links::route(url, &origin, here.as_ref().map(|h| h.0.as_str())) {
            Some(links::Route::Room(mut t)) => {
                if let (None, Some((room, Some(thread)))) = (&t.thread, &here) {
                    if *room == t.room {
                        t.thread = Some(thread.clone());
                    }
                }
                self.follow(t);
            }
            Some(links::Route::Home { .. }) => self.home_route(),
            // the Archive is the app's own page (archived.rs), as the web's /archived
            Some(links::Route::Archived) => self.open_archived(),
            // a person's profile is the app's own page too (profile.rs, as the web's /u/<who>)
            Some(links::Route::Profile(who)) => self.open_profile(&who, None),
            Some(links::Route::Agent(id)) => self.open_agent_page(&id),
            Some(links::Route::Web(web)) => {
                let _ = open_url(&web);
            }
            None => {
                // a path of this server links.rs doesn't open in the app (/login, …): the browser, on that server
                let abs = if url.starts_with('/') && !url.starts_with("//") { format!("{}{url}", origin.trim_end_matches('/')) } else { url.to_string() };
                if let Some(web) = bridge::safe_link(&abs) {
                    let _ = open_url(&web);
                }
            }
        }
    }

    /// Opens a room target (the web's RoomTarget): its room, thread, then the message (a jump: found, centred and
    /// lit, jump.rs), the file in the viewer, the doc or the app.
    pub(crate) fn follow(&mut self, t: links::Target) {
        let app = links::app_to_open(&t);
        self.suggestion = None;
        match &t.thread {
            // the web's `pre:<n>`: the room's main, its suggestion's preview in the chat's place (suggestion.rs)
            Some(th) if suggestion::index_of(th).is_some() => {
                self.open_at(&t.room, "main");
                self.suggestion = suggestion::index_of(th).map(|index| suggestion::Open { room: t.room.clone(), index, shown: None, answered: false });
            }
            Some(th) => self.open_at(&t.room, th),
            // a link names the room: its main, not the thread you left (open_room)
            None => self.open_at(&t.room, "main"),
        }
        if let Some(m) = t.message {
            self.jump_to(m, t.thread.clone().filter(|th| th != "main"));
        }
        if let Some(f) = t.file {
            self.link_file = Some((f, Instant::now()));
        }
        if t.doc {
            // a bare `#doc` in a message or card (no thread) is the room's doc (the web's card LinkButton contract)
            self.show_linked_doc(t.thread.is_none());
        }
        if let Some((conn, tool)) = app {
            self.open_app_in(conn, &tool);
        }
    }

    /// A doc link: the pane shows the doc it names (the room's, else the open thread's own), whatever it showed
    /// (another pane, an app, Decisões or the other doc). Only `show_doc` left any of them up, so the click did nothing.
    fn show_linked_doc(&mut self, room_doc: bool) {
        self.show_doc = true;
        (self.nav.side, self.app, self.native) = (None, None, None);
        self.doc.room_doc_in = if room_doc { self.current_epic().map(|e| e.id.clone()) } else { None };
        self.doc.decisions = false;
    }

    /// A `#f<id>` link's file in the viewer, once the open room's messages show it.
    fn open_link_file(&mut self) {
        let Some((id, at)) = self.link_file.clone() else { return };
        let room = self.room.as_ref().filter(|r| self.room_id.as_deref() == Some(r.room_id.as_str()));
        // the messages' files, else the room's list (a file chip names either: web roomFiles.ts `collectRoomFiles`)
        let listed = || self.live_files().and_then(|l| l.iter().find(|f| f["id"].as_str() == Some(id.as_str())).cloned());
        if let Some(f) = room.and_then(|r| panels::room_files(r).into_iter().find(|f| f["id"].as_str() == Some(id.as_str()))).or_else(listed) {
            self.nav.side = Some(panels::Side::File(f));
            self.show_doc = true;
            self.link_file = None;
        } else if at.elapsed() > Duration::from_secs(10) {
            self.link_file = None;
        } else {
            // not in the newest files the room sent: the whole list may have it (web file-viewer/session.ts `loadIndex`)
            self.ask_file_index();
        }
    }

    /// A file chip or a `#f<id>` link names a file the open room's partial list lacks: `files.get` once for this read
    /// (web rich-text/fileIndex.ts `load`); its answer re-reads the chips' names (`md::set_files`'s key).
    fn ask_file_index(&mut self) {
        let Some(room) = self.room.as_ref().filter(|r| self.room_id.as_deref() == Some(r.room_id.as_str())) else { return };
        let Some(live) = room.live.as_ref().filter(|l| l.connected) else { return };
        if self.file_index.wants(&room.room_id, live.state_no, live.files_all) {
            self.room_cmd(serde_json::json!({"t": "files.get"}));
        }
    }

    /// A room on your rail, a DM or your own.
    fn knows_room(&self, id: &str) -> bool {
        self.rooms.iter().any(|r| r.room_id == id) || self.dms.iter().any(|(r, _)| r.room_id == id) || self.own_dm == id || self.is_group(id)
    }

    /// `id` is one of your group conversations (web isGroupRoom).
    pub(crate) fn is_group(&self, id: &str) -> bool {
        !id.is_empty() && self.groups.iter().any(|g| g.room.room_id == id)
    }

    /// `id` is drawn as a conversation, a DM's layout (web isConversationRoom): a DM, or one of your groups. What only
    /// a DM has (its person, presence, "Ligar para") keys on `is_dm` / `dm_peer` instead.
    pub(crate) fn is_conversation(&self, id: &str) -> bool {
        chat_channel::is_id(id) || self.is_dm(id) || self.is_group(id)
    }

    /// The open room is a group conversation: its row.
    pub(crate) fn open_group(&self) -> Option<&groups::Group> {
        let id = self.room_id.as_deref()?;
        self.groups.iter().find(|g| g.room.room_id == id)
    }

    /// `id` is a DM (yours, one you talked in, or any DM id: web AppNavigation `dmIds(me).has(id) || isDmId(id)`), so
    /// it opens as one even before its first message puts it in /api/me's books.
    pub(crate) fn is_dm(&self, id: &str) -> bool {
        !id.is_empty() && !inbox_chat::is_owner_only(id) && (id == self.own_dm || id == welcome::DM_ID || live::is_dm_id(id) || self.dms.iter().any(|(r, _)| r.room_id == id))
    }

    /// Where the window is now (None: the home, or no room yet).
    fn place(&self) -> Place {
        if self.nav.home { None } else { self.room_id.clone().map(|r| (r, self.view.clone())) }
    }

    /// A navigation away from `from`: back returns there. Nothing before the first room or the home (a launch link
    /// before /api/me) is a place to go back to.
    fn visit(&mut self, from: Place) {
        if from.is_some() || self.nav.home {
            self.history.visit(from);
        }
    }

    /// The Inbox's frame with no room in it yet (panels.rs `home`: its sidebar, and beside it "Abrindo o Inbox…", the
    /// empty Inbox offline, or why it could not open), only from `home_route` while no Inbox id is kept. Back returns
    /// to the room it covered.
    pub(crate) fn go_home(&mut self) {
        if !self.nav.home {
            self.visit(self.place());
        }
        self.nav.home = true;
        self.settings.open = false;
        self.profile_page = None;
        self.tx.send(Cmd::Home(true)).ok();
    }

    /// A room archived or left: back and forward don't return to it.
    pub(crate) fn forget_room(&mut self, id: &str) {
        self.history.retain(|p| p.as_ref().is_none_or(|(r, _)| r != id));
    }

    /// Before a step back or forward: the rooms no longer on your rail (archived or left elsewhere) leave the stacks.
    fn forget_gone(&mut self) {
        if self.rooms.is_empty() {
            return; // /api/me not here yet: nothing to tell them by
        }
        for r in gone_rooms(&self.history, self.smart.id.as_deref(), |r| self.knows_room(r)) {
            self.forget_room(&r);
        }
    }

    /// `f` on the open room's conversation when an answer is about it.
    fn in_room(&mut self, room: &str, f: impl FnOnce(&mut Self)) {
        if self.room_id.as_deref() == Some(room) {
            f(self);
        }
    }

    /// A view change inside the room that back can undo.
    fn go(&mut self, view: View) {
        if self.view != view {
            self.jump = None; // a jump is for where it was asked (its own thread changes go through jump_go)
            if self.room_id.is_some() {
                self.visit(self.place());
            }
            self.view = view;
            self.to_bottom = true;
            self.read_open();
        }
    }

    /// A jump's own move to the thread its message is in: the jump goes on there.
    fn jump_go(&mut self, view: View) {
        let j = self.jump.take();
        self.go(view);
        self.jump = j;
    }

    /// Go to message `id` of the open room (`thread`: the one a link named): it is brought to the middle of the list
    /// and highlighted (the sidebar's search filters threads, never the chat's messages: nothing hides it).
    pub(crate) fn jump_to(&mut self, id: i64, thread: Option<String>) {
        self.jump = Some(jump::Jump::new(id, thread).in_room(self.room_id.clone()));
    }

    /// Your read point in the room (unread::room_read_point, decocms/chat#1537): /api/me's (the rail's rooms, the DMs,
    /// the groups), or a read here a moment ago (`thread_reads`) when further. None when not known.
    fn read_point(&self, room: &str) -> Option<i64> {
        let rooms = self.rooms.iter().chain(self.dms.iter().map(|(r, _)| r)).chain(self.groups.iter().map(|g| &g.room));
        let server = rooms.into_iter().find(|r| r.room_id == room).and_then(|r| r.read_id);
        unread::room_read_point(server, &self.thread_reads, room)
    }

    /// Back: the previous place; with no history, a thread goes up to the main room.
    fn back(&mut self) {
        self.forget_gone();
        match self.history.back(self.place()) {
            Some(to) => self.step(to, true),
            None if !self.nav.home && self.view != View::Main => {
                self.history.left(self.place());
                self.view = View::Main;
                self.jump = None;
            }
            None => {}
        }
    }

    /// Forward: undoes a back.
    fn forward(&mut self) {
        self.forget_gone();
        if let Some(to) = self.history.forward(self.place()) {
            self.step(to, false);
        }
    }

    /// Back's (`back`) or forward's move to `to`; a thread is checked once its room is read (stepped_frame).
    fn step(&mut self, to: Place, back: bool) {
        self.stepped = match &to {
            Some((room, View::Epic(t))) => Some(Stepped { room: room.clone(), thread: t.clone(), back, fresh: false }),
            _ => None,
        };
        // a thread of the open room: the worker answers with its live copy at once (another room's open does already)
        if let Some(s) = self.stepped.as_ref().filter(|s| !self.nav.home && self.room_id.as_deref() == Some(s.room.as_str())) {
            self.tx.send(Cmd::Room(s.room.clone())).ok();
        }
        self.jump(to);
    }

    /// The top bar's ← has somewhere to go (a thread with nothing behind goes up to its room, as `back` does).
    fn can_back(&self) -> bool {
        self.history.can_back(&self.place()) || (!self.nav.home && self.view != View::Main)
    }

    /// Once a frame after a step back or forward landed on a thread: when an answer for its room came after the step
    /// (`fresh`: a saved copy can predate the thread) with its threads known and it is not among them (deleted), it
    /// leaves both ways and the step goes on past it.
    // ponytail: a thread made here a moment ago is judged by the room's next answer; skipped only if that answer still lacks it.
    pub(crate) fn stepped_frame(&mut self) {
        let Some(Stepped { room, thread, back, fresh }) = self.stepped.clone() else { return };
        let gone = Some((room.clone(), View::Epic(thread.clone())));
        if self.place() != gone {
            self.stepped = None;
            return;
        }
        let Some(r) = self.room.as_ref().filter(|r| fresh && r.room_id == room && r.live.as_ref().is_some_and(|l| l.threads_known)) else { return };
        self.stepped = None;
        if r.epics.iter().any(|e| e.id == thread) {
            return;
        }
        if back { self.back() } else { self.forward() }
        self.history.retain(|p| p != &gone);
        if self.place() == gone {
            self.view = View::Main; // nothing past it: its room's main chat
        }
    }

    /// Back's and forward's move: the home, or that room (swapped in without touching either stack) and view.
    fn jump(&mut self, to: Place) {
        self.jump = None;
        let Some((room, view)) = to else {
            self.nav.home = true;
            return;
        };
        self.drop_landing();
        self.nav.home = false;
        if self.is_conversation(&room) || smart_inbox::is_id(&room) || room == welcome::DM_ID {
            self.last_convo = Some(room.clone());
        }
        if self.room_id.as_deref() != Some(&room) {
            if let Some(old) = &self.room_id {
                self.room_views.insert(old.clone(), view_key(&self.view));
            }
            self.room_id = Some(room.clone());
            self.unread.open_room(&room, self.read_point(&room));
            self.swap_room(&room);
            self.app = None;
            self.tx.send(Cmd::Room(room)).ok();
        }
        self.view = view;
        self.to_bottom = true;
    }

    /// Back: ⌘[ (Ctrl+[ and Alt+← on Windows and Linux), the mouse back button, or a two-finger swipe right (natural
    /// scrolling) of 120 pt or more. Forward: ⌘] (Ctrl+] and Alt+→), the mouse forward button, a swipe left. Runs before
    /// any widget: Alt+←/→ is taken from the frame's events, so a text field doesn't also jump a word with it (egui's
    /// macOS habit; on macOS ⌥←/→ stays the field's).
    fn back_input(&mut self, ctx: &egui::Context) {
        let (mut back, mut fwd) = (false, false);
        let alt_arrows = !cfg!(target_os = "macos");
        ctx.input_mut(|i| {
            back |= i.pointer.button_pressed(egui::PointerButton::Extra1);
            fwd |= i.pointer.button_pressed(egui::PointerButton::Extra2);
            let now = i.time;
            i.events.retain(|e| {
                match e {
                    egui::Event::Key { key: Key::OpenBracket, pressed: true, modifiers, .. }
                        if modifiers.command && !modifiers.shift => back = true,
                    egui::Event::Key { key: Key::CloseBracket, pressed: true, modifiers, .. }
                        if modifiers.command && !modifiers.shift => fwd = true,
                    egui::Event::Key { key: key @ (Key::ArrowLeft | Key::ArrowRight), pressed, modifiers, .. }
                        if alt_arrows && modifiers.alt && !modifiers.shift && !modifiers.command =>
                    {
                        if *pressed {
                            back |= *key == Key::ArrowLeft;
                            fwd |= *key == Key::ArrowRight;
                        }
                        return false;
                    }
                    // ponytail: any horizontal swipe counts, even over a horizontally scrolling block; scope it when one exists.
                    egui::Event::MouseWheel { delta, phase, .. } => match self.swipe.feed(*phase, *delta, now) {
                        Some(true) => back = true,
                        Some(false) => fwd = true,
                        None => {}
                    },
                    _ => {}
                }
                true
            });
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
        if chat_channel::is_id(&room) && conn.is_some() {
            return;
        }
        self.show_doc = true;
        self.native = None;
        self.nav.side = None; // the app takes the right pane, as the web's apps panel
        // it opens beside the chat: a file left full screen or a doc left expanded would take the room, chat and composer
        // gone (the card's "Expandir" sets full again right after)
        self.nav.full = false;
        self.doc.expanded = false;
        self.app = Some(OpenApp::new(conn.clone(), name));
        if conn.is_none() {
            self.stamp_app(name);
        }
        self.tx.send(Cmd::App { room, name: name.into(), conn }).ok();
    }

    /// The open room's live file list (None: not live or not connected yet: what files it has is unknown).
    fn live_files(&self) -> Option<&[serde_json::Value]> {
        let r = self.room.as_ref().filter(|r| self.room_id.as_deref() == Some(r.room_id.as_str()))?;
        r.live.as_ref().filter(|l| l.connected).map(|l| l.files.as_slice())
    }

    /// Notes which file of the room app `name` is being loaded, when the room's files are known.
    fn stamp_app(&mut self, name: &str) {
        if let (Some(room), Some(files)) = (self.room_id.clone(), self.live_files()) {
            let id = apps::app_file(files, name);
            self.app_files.insert((room, name.into()), id);
        }
    }

    /// Room apps whose file was re-uploaded since they loaded load again: a doc's inline app is dropped (the doc asks
    /// for it anew, its webview rebuilt), the pane's room app reopens (expanded, it stays expanded). The file beside
    /// the chat goes to its new version (`viewer::follow_upload`), and an agent's `open_file` (`openSide`) opens there.
    /// Runs on each room state, no request of its own.
    fn reload_changed_apps(&mut self) {
        let (Some(room), Some(files)) = (self.room_id.clone(), self.live_files().map(<[_]>::to_vec)) else { return };
        let open_side = self.room.as_ref().and_then(|r| r.live.as_ref()).and_then(|l| l.open_side.clone());
        if let Some((seq, at, f)) = open_side
            && seq > self.open_side_done
        {
            self.open_side_done = seq;
            // one that waited (a room not shown when it came) is old news
            if at.elapsed() < OPEN_SIDE_FRESH {
                eprintln!("openSide {}: beside the chat", f["name"].as_str().unwrap_or(""));
                self.view_file(&f, false);
            }
        }
        if let Some(panels::Side::File(f)) = &self.nav.side
            && let Some(next) = viewer::follow_upload(&mut self.side_seen, f, &files)
        {
            eprintln!("file {}: new version, showing it", next["name"].as_str().unwrap_or(""));
            self.nav.side = Some(panels::Side::File(next));
        }
        let pane = self.app.as_ref().filter(|a| a.bridge.conn.is_none()).map(|a| a.name.clone());
        let names: Vec<String> = self.doc_apps.keys().cloned().chain(pane.clone()).collect();
        for name in changed_apps(&mut self.app_files, &room, &files, names.into_iter()) {
            eprintln!("app {name}: new file, loading it again");
            self.doc_apps.remove(&name);
            if pane.as_ref() == Some(&name) {
                let full = self.nav.full;
                self.open_app(&name);
                self.nav.full = full;
            }
        }
    }

    fn drain(&mut self, here: &notify::Here) {
        // any call as the person may be the one that found the session over (live, a write, an avatar)
        self.expired = person::expired();
        let mut any = false;
        while let Ok(mut ev) = self.rx.try_recv() {
            any = true;
            // after "Sair da conta", until a login: what was on its way for the old account doesn't bring it back
            if stale_after_sign_out(&ev, self.signed_out, person::expired()) {
                continue;
            }
            // a room's copy: the threads deleted here stay gone, the titles renamed here stay new, until it shows them
            if let Ev::Room(r) = &mut ev {
                self.thread_acts.apply(r, Instant::now());
            }
            if let Ev::Error(_, e) = &ev {
                eprintln!("error: {e}");
            }
            if let Ev::Room(r) = &ev {
                self.notify.room(r, here); // the open room's lines, a warm room's words for an alert
            }
            match ev {
                Ev::Live(on) => {
                    eprintln!("live: {on}");
                    // the login screen's own login: this account's onboarding may start (once /api/me says who it is)
                    if on && self.login.waiting && onboarding::Onboarding::allowed(cache_on()) {
                        self.onb.pending = true;
                    }
                    // one login for both (paper cut 10): the window's session is the person's (scope person) and the
                    // CLI's is its own grant, so the CLI's login follows at once, not later from the menu bar panel
                    if on && self.login.waiting {
                        self.chain_cli_login();
                    }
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
                    self.onb.me_seen = true;
                    // signed in again (/api/me answered a session): the cache is this account's again
                    if std::mem::take(&mut self.signed_out) && self.me == e {
                        self.cache = rooms::Rooms::new(&e, cache_on());
                    }
                    if self.me != e {
                        if !self.me.is_empty() {
                            // another account than the cached one: drop its rooms (its disk cache stays under its email)
                            self.forget_account();
                        }
                        self.cache = rooms::Rooms::new(&e, cache_on());
                        if self.room.is_none() {
                            self.room = self.room_id.as_deref().and_then(|id| self.cache.take(id)).map(Arc::new); // the account is known now
                            if let Some(r) = &self.room {
                                send_saved(&self.tx, r);
                            }
                        }
                    }
                    if let Some(h) = &self.calls.hub {
                        h.me(&e);
                    }
                    self.me = e;
                }
                Ev::Online(on) => {
                    self.offline = !on;
                    // the socket went down: every room's next connected copy is a reconnect (its one retry)
                    if !on {
                        self.room_connected.values_mut().for_each(|c| *c = false);
                    }
                }
                Ev::Unreachable(on) => self.unreachable = on,
                Ev::Expired(true) => self.outbox.offline(),
                Ev::Expired(false) => (self.login.waiting, self.login.error) = (false, None),
                Ev::LoginFailed(e) => {
                    eprintln!("login: {e}"); // the bar says "Não deu para entrar.", never these words
                    (self.login.waiting, self.login.error) = (false, Some(e));
                }
                Ev::Waiting(w) => {
                    self.notify.waits(&w, here);
                    self.wbar.keep_listed(&w);
                    self.waits = self.wbar.without_done(w);
                    self.recount();
                }
                Ev::Counts(c) => self.thread_counts = c,
                Ev::Invites(l, q, s) => self.invites.set(l, q, s),
                Ev::Alert { book, title, thread, unread } => self.notify.alert(book, title, thread, unread, here),
                Ev::HomeInbox(r) => {
                    self.smart.holding = false;
                    // web inbox.ts `confirmFollowing`: a dismissed row back with a newer follow_revision shows again
                    if let Some(rows) = &r.for_you {
                        self.smart.dismissals.following(rows);
                    }
                    self.inbox.answered(r);
                }
                Ev::Pins(r) => self.convos.answered(r),
                Ev::RoomForYou(read, r) => self.room_for_you.landed(&read, r),
                Ev::HomeInboxLoading => self.smart.holding = true,
                Ev::HomeInboxFailed(e) => {
                    self.smart.holding = false;
                    self.inbox.error = Some(outbox::readable(e, "Não deu para carregar a caixa de entrada."));
                }
                Ev::Name(n) => self.my_name = n,
                Ev::MeCopy(me) => (self.me_copy, self.copy_at) = (me, live_ui::now_ms()),
                Ev::Contacts(c) => self.contacts = c,
                Ev::Dms(own, own_ref, talked, mut groups, archived) => {
                    // a group just made stays listed until /api/me has it (its row is made from the chips)
                    let made = self.nav.made_group.as_deref();
                    let keep: Vec<groups::Group> =
                        self.groups.iter().filter(|g| made == Some(g.room.room_id.as_str()) && !groups.iter().any(|n| n.room.room_id == g.room.room_id)).cloned().collect();
                    if keep.is_empty() {
                        self.nav.made_group = None;
                    }
                    groups.splice(0..0, keep);
                    (self.own_dm, self.own_dm_ref, self.dms, self.groups, self.archived_dms) = (own, own_ref, talked, groups, archived);
                    self.dms_known = true;
                    self.apply_levels();
                }
                Ev::Presence(people, all) => {
                    if all {
                        self.online.clear();
                    }
                    for (email, on) in people {
                        if on {
                            self.online.insert(email);
                        } else {
                            self.online.remove(&email);
                        }
                    }
                }
                Ev::Folders(f) => self.folders_arrived(f),
                Ev::Call { book, call } => self.call_event(book, call),
                Ev::Ring(v) => self.ring_event(&v, here),
                Ev::Typing { book, by, thread, start, message } => {
                    let e = match (start, message) {
                        (true, _) => typing::Event::Start { by: &by, thread: &thread },
                        (false, true) => typing::Event::Message { by: &by, thread: &thread },
                        (false, false) => typing::Event::End { by: &by, thread: &thread },
                    };
                    self.typers.apply(&book, e, typing::now_ms());
                }
                #[cfg(feature = "calls")]
                Ev::CallHub(h) => {
                    if !self.me.is_empty() {
                        h.me(&self.me);
                    }
                    h.use_devices(&self.calls.prefs.mic, &self.calls.prefs.speaker);
                    self.calls.hub = Some(h);
                }
                Ev::Inbox(mut rooms) => {
                    // the rail's order: rooms and folders by position, a folder's rooms where it is
                    let order = rail::flat(&rail::shape_of(&rooms, &self.folders));
                    rooms.sort_by_key(|r| order.iter().position(|id| *id == r.room_id).unwrap_or(usize::MAX));
                    // a group conversation is never a room (its row is the DM list's, groups.rs)
                    rooms.retain(|r| !r.group);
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
                    self.onb.rooms_seen = true;
                    room_menu::settle_stars(&mut self.room_menu.stars, &self.rooms, &self.groups);
                    self.apply_levels();
                    if reload {
                        if let Some(id) = self.room_id.clone() {
                            self.tx.send(Cmd::Room(id)).ok();
                        }
                    }
                }
                // `DECO_SKELETON=1`: never take the room (screenshots of the skeleton)
                Ev::Room(_) if std::env::var_os("DECO_SKELETON").is_some() => {}
                // a room you deleted ("Apagar sala"): a read already on its way doesn't bring it back (screen, disk cache)
                Ev::Room(r) if self.room_menu.deleted.contains(&r.room_id) => {}
                Ev::Room(r) if self.room_id.as_deref() != Some(&r.room_id) => self.cache.put(r, true), // a warm room
                Ev::Room(r) => {
                    // the room's copies take the unsent rows' place; live again (a reconnect, a relaunch): what was
                    // sending or failed on the connection goes once more (outbox.rs)
                    // this room's own `me` (self.room is still the one before it)
                    let me = r.live.as_ref().map(|l| l.me.clone()).filter(|m| !m.is_empty()).unwrap_or_else(|| self.me.clone());
                    self.outbox.settle(&r.room_id, &r.messages, &me);
                    // the one automatic retry: when this room's connection comes (back) up, not on a switch between
                    // rooms that were connected all along
                    let connected = r.live.as_ref().is_some_and(|l| l.connected);
                    let was = self.room_connected.insert(r.room_id.clone(), connected).unwrap_or(false);
                    if connected && !was {
                        for cmd in self.outbox.live_again(&r.room_id) {
                            self.post(r.room_id.clone(), cmd);
                        }
                    }
                    if let Some(s) = self.stepped.as_mut().filter(|s| s.room == r.room_id) {
                        s.fresh = true;
                    }
                    self.room = Some(Arc::new(r));
                    self.error = None;
                    self.reload_changed_apps();
                    self.composer_demo();
                    if let Some(name) = self.auto_app.take() {
                        self.open_app(&name);
                    }
                }
                // polling /mcp: read the room again to see the copy (live pushes it)
                Ev::Posted(room) => {
                    if self.room.as_ref().is_none_or(|r| r.live.is_none()) {
                        self.tx.send(Cmd::Room(room)).ok();
                    }
                }
                Ev::Left(client) => self.outbox.left(&client, Instant::now()),
                // an edit's or a delete's answer, by its message: the box or the dialog that asked hears it
                Ev::Epic { room, method, id, failed, error, .. } if actions::WAITED.contains(&method.as_str()) => {
                    let id = id.parse().unwrap_or_default();
                    // a room you left meanwhile keeps no box: the failure is said all the same, on the snackbar, from
                    // the room's words (a known refusal in its own sentence, else the action that failed)
                    let mut said = actions::Acts::default().answered(&method, id, failed, &error);
                    self.in_room(&room, |a| said = a.acts.answered(&method, id, failed, &error));
                    if said.is_some() {
                        self.warn(snackbar::action_of(&method), if error.is_empty() { method.clone() } else { error.clone() });
                    }
                }
                // a reaction's answer, by its chip: refused rolls back (and shakes), ok / lost wait for the room's copy
                Ev::Epic { room, method, id, failed, .. } if method == "react" => self.react_answered(&room, &id, failed),
                // a vote's or a poll close's answer, by the poll: its card's phase (unconfirmed.rs Action)
                Ev::Epic { room, method, id, failed, .. } if actions::POLL_WRITES.contains(&method.as_str()) => self.poll_answered(&room, &id, failed),
                // a new poll's answer: its dialog's phase (composer.rs PollForm, web PollCreateDialog)
                Ev::Epic { room, method, failed, error, .. } if method == "poll.create" => self.poll_create_answered(&room, failed, &error),
                Ev::Epic { room, method, id, failed, revision, error } => {
                    // a Pra você row's "Não tenho interesse" (web inbox.ts `dismiss`): confirmed, or the row back
                    if method == thread_actions::DISMISS {
                        self.room_for_you.dismissed(&room, failed.is_none(), Instant::now());
                        self.inbox_dismiss_answered(&room, &id, if failed.is_none() { Ok(revision) } else { Err(()) });
                    }
                    let open = self.room.as_mut().map(Arc::make_mut);
                    if let Some(text) = self.thread_acts.answered(&room, &method, &id, failed, &error, open, Instant::now()) {
                        self.say(i18n::tr(text));
                    }
                }
                Ev::Sent(client, r) => self.sent(&client, r),
                Ev::App { name, html, tool } => {
                    if let Some(a) = self.app.as_mut().filter(|a| a.name == name && a.view.is_none()) {
                        a.html = Some(html);
                        a.tool = tool;
                    }
                }
                Ev::AppSignIn { name } => {
                    if let Some(a) = self.app.as_mut().filter(|a| a.name == name && a.view.is_none()) {
                        a.signin = true;
                    }
                }
                Ev::AppFailed { name } => {
                    if let Some(a) = self.app.as_mut().filter(|a| a.name == name && a.view.is_none()) {
                        a.failed = true;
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
                        (None, _) => self.warn("Não deu para abrir o app.", e),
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
                // web personal-channel.ts onAgents: read after 600 ms (people.rs people_reads), a burst is one read
                Ev::Agents(book) => {
                    if self.nav.agents_reads.notice(&book, self.nav.agents_for.as_deref(), std::time::Instant::now()) {
                        self.nav.jobs.repaint_after(people::AGENTS_NOTICE_WAIT);
                    }
                }
                Ev::Done(room, method) => {
                    self.in_room(&room, |a| {
                        a.sending = false;
                        // the room writes' answers (the doc side's doc/doc.versions… answers are not theirs)
                        if actions::WRITES.contains(&method.as_str()) {
                            a.acts.done += 1;
                        }
                    });
                    if method == "epic.del" {
                        if let Some((id, _)) = self.undo_to.take().filter(|(_, at)| at.elapsed() < jump::UNDO_ANSWER) {
                            self.go(View::Main);
                            self.jump_to(id, None);
                        }
                    }
                }
                // the session is over: that conversation's text comes back, the composer's bar says so
                Ev::Failed(room, _, e) if person::expired() && e.ends_with(&person::Expired.to_string()) => {
                    self.in_room(&room, |a| a.sending = false);
                    self.outbox.offline();
                }
                Ev::Failed(room, method, e) => {
                    self.in_room(&room, |a| a.sending = false);
                    self.warn(snackbar::action_of(&method), e);
                }
                // the session is over: the composer's bar says so, not the error of each call that met it
                Ev::Error(_, e) if person::expired() && e.ends_with(&person::Expired.to_string()) => self.outbox.offline(),
                Ev::Error(_, e) if self.login.waiting => {
                    self.login.waiting = false;
                    self.login.error = Some(e);
                }
                Ev::NoAccess(r) => {
                    // removed from the open room: its last state goes, so the screen says so instead of a composer
                    // that can't post; a later read that works brings the room back (Ev::Room)
                    let had = self.room.as_ref().is_some_and(|o| o.room_id == r);
                    self.no_access_removed = removed_from(had, self.no_access.as_deref() == Some(r.as_str()) && self.no_access_removed);
                    if had {
                        self.room = None;
                    }
                    self.no_access = Some(r);
                }
                Ev::Error(action, e) => {
                    self.sending = false;
                    self.undo_to = None; // a "Desfazer" that failed: no later epic.del takes you anywhere
                    self.warn(action, e);
                }
            }
        }
        // what came may change a number: the counts, a thread done or dismissed (the Inbox, the open room)
        if any {
            self.recount();
        }
    }

    fn send_draft(&mut self) {
        if self.chat_channel_open() {
            return;
        }
        if self.expired {
            return; // the draft stays; the bar over the composer asks to log in first
        }
        // each passage an app quoted, then what was typed (web model.ts composedText)
        let text = self.comp.composed(&self.draft);
        if let Some(p) = self.probe.as_mut().filter(|p| !actions::probe_writes(&p.name)) {
            p.sent = Some(text); // the bench never posts
            self.draft.clear();
            self.comp.quotes.clear();
            return;
        }
        let Some(mut room) = self.room_id.clone() else { return };
        // @chat does not read: what you write in its DM goes to your Inbox, where your agent answers (welcome.rs)
        if room == welcome::DM_ID {
            let Some(inbox) = self.smart.id.clone() else { return };
            self.open_room(&inbox);
            room = inbox;
        }
        // a typed reply to your Claude's permission is a deny: "ok, …" would approve it (asks.rs)
        let asked = self.acts.reply.and_then(|id| self.room.as_ref()?.messages.iter().find(|m| m.id == id));
        let text = asks::reply_text(asked, &self.me_email(), &text);
        // the web's submit checks (drafts.ts): uploads first, then the reply, then the length
        let Some(files) = self.comp.ready_files() else {
            self.comp.error = Some(outbox::error_text("attachments-pending"));
            return;
        };
        if text.is_empty() && files.is_empty() {
            return;
        }
        let thread = self.composer_thread();
        let reply = self.acts.reply;
        // the reply's message where reply_bar looks (the thread's messages and the live origins): gone only when the
        // room says it was deleted; one not loaded here (after a relaunch, an older page) is the server's to judge
        let replied = |id: i64| self.room.as_ref().and_then(|r| r.messages.iter().chain(r.live.iter().flat_map(|l| l.origins.iter())).find(|m| m.id == id));
        if reply.and_then(replied).is_some_and(|m| m.deleted) {
            self.comp.error = Some(outbox::error_text("reply-missing"));
            return;
        }
        // over the limit: the text goes as a file (Discord's message.txt), uploaded as any attachment; the message
        // (no text, that file) goes when the upload is ready (panels.rs Job::Upload → composer auto_send)
        if let Some((name, bytes)) = composer::long_text_file(&text) {
            if self.comp.attach_text(&self.nav.jobs, &room, name, bytes) {
                self.draft.clear();
                self.comp.quotes.clear();
            }
            return;
        }
        // Optimistic (outbox.rs): the message is in the thread at once and the box is empty for the next one.
        let item = outbox::Item::new(&thread, &text, files, reply);
        let mut cmd = item.command();
        if self.doc_hides_chat() {
            cmd["from_doc"] = true.into(); // web composerRequestFor: written from under the doc
        }
        self.outbox.push(&room, item);
        self.sent_to(&room, &thread); // Pra você's row to the top at once (smart_inbox.rs, web personal.ts `sent`)
        self.draft.clear();
        self.comp.quotes.clear();
        self.comp.files.retain(|f| matches!(f.state, composer::Up::Failed(_))); // a failed upload stays to retry or remove
        self.comp.error = None;
        self.acts.reply = None;
        self.to_bottom = true;
        self.unread.latest(); // your own message: to the newest, and the list follows again
        self.post(room, cmd);
    }

    /// The doc expanded (⤢) hides the chat (web docHidesChat): the room's composer floats at the doc's foot.
    pub(crate) fn doc_hides_chat(&self) -> bool {
        self.doc.expanded && self.nav.side.is_none() && self.app.is_none() && !self.launcher && !self.nav.home
    }

    /// The thread the composer writes to (web room-scope composerThread): the chat on screen, or the main thread while
    /// the room's doc hides the chat, also when you opened it from a thread (the room's doc is the main thread's).
    pub(crate) fn composer_thread(&self) -> String {
        // the thread's own doc (`doc_epic`) is that thread's; the room's doc, opened from a thread too, is main's
        composer_thread(&self.view, self.doc_hides_chat() && self.doc_epic().is_none())
    }

    fn post(&mut self, room: String, cmd: serde_json::Value) {
        if let Some(p) = self.probe.as_mut() {
            p.sent = Some(format!("msg {cmd}"));
        }
        self.tx.send(Cmd::Post { room, cmd }).ok();
    }

    /// The room answered a send (outbox.rs `answer`): a refusal for good goes back to an empty box with its reason.
    fn sent(&mut self, client: &str, r: Result<(), String>) {
        // the bench's write checks count the room's answers (actions.rs write_verdict)
        if r.is_ok() {
            self.acts.done += 1;
        }
        // a `msg` that is not the composer's (a card's answer, a permission's): "Não enviada · Tentar de novo" under its
        // card (that same answer again), never under the composer nor on the snackbar (ds.aviso)
        if !self.outbox.has(client) {
            self.sending = false;
            let sent = self.answers.remove(client);
            let to = sent.as_ref().and_then(|(_, cmd)| cmd["reply_to"].as_i64());
            match r {
                Ok(()) => {
                    if let Some(m) = to {
                        self.answers_failed.remove(&m);
                    }
                }
                Err(e) => {
                    eprintln!("answer {client}: {e}");
                    self.error = Some(e.clone());
                    // an expired session already says so in the composer's bar ("Entrar de novo")
                    if e == "offline" && self.expired {
                        return;
                    }
                    match (sent, to) {
                        (Some((room, cmd)), Some(m)) => {
                            self.answers_failed.insert(m, (room, cmd, e));
                        }
                        (sent, _) => {
                            let retry = sent.map(|(room, cmd)| snackbar::Retry::Command { room, cmd });
                            self.snack.failure(&e, None, true, retry, Instant::now());
                        }
                    }
                }
            }
            return;
        }
        if let (Err(e), true) = (&r, self.probe.is_some()) {
            self.error = Some(e.clone());
        }
        // a refusal stays in its thread as "Não enviada · Tentar de novo · Apagar", whatever the reason and even with
        // the composer empty: never back in the composer, which stays as it is (the warnings standard, Pamela #4624)
        if let Err(e) = &r {
            eprintln!("send {client} refused: {e}");
        }
        // without the live channel (DECO_LIVE=0, or before it is up) the re-read has no client_id to settle on: the
        // room's ok is the settle
        let live = |room: &str| self.room.as_ref().filter(|x| x.room_id == room).is_some_and(|x| x.live.is_some());
        let unlive = r.is_ok() && self.outbox.room_of(client).is_some_and(|room| !live(&room));
        if unlive {
            self.outbox.discard_sent(client);
            return;
        }
        self.outbox.answer(client, r, Instant::now());
    }

    /// The thread's unsent messages as chat rows (outbox.ts outboxMessage): yours, with a negative id.
    fn unsent_rows(&self, room: &Room, thread: &str) -> Vec<(Message, outbox::Item)> {
        let me = self.me_email();
        let name = crate::panels::names(room).get(&me).cloned().unwrap_or_else(|| self.my_name.clone());
        let from = if name.is_empty() { me.clone() } else { format!("{name} <{me}>") };
        self.outbox
            .thread(&room.room_id, thread)
            .enumerate()
            .map(|(i, item)| {
                let quote = item.reply_to.and_then(|r| room.messages.iter().find(|m| m.id == r));
                let m = Message {
                    id: -(i as i64 + 1),
                    at: item.at.clone(),
                    epic_id: (thread != "main").then(|| thread.to_string()),
                    from: from.clone(),
                    text: item.text.clone(),
                    reply_to: item.reply_to,
                    reply_quote: quote.map(|q| {
                        let from = if q.bot.is_some() { api::bot_from(q.via.as_deref(), &person(&q.from).1) } else { q.from.clone() };
                        rows::quote_of(q, &from)
                    }),
                    files: item.files.clone(),
                    client_id: Some(item.client_id.clone()),
                    ..Default::default()
                };
                (m, item.clone())
            })
            .collect()
    }

    /// Under a card's or choices' buttons: "Enviando…" while your answer goes, "Não enviada · Tentar de novo" when the
    /// room refused it (ds.aviso), until it lands or the card is answered some other way.
    fn answer_line(&mut self, ui: &mut egui::Ui, m: &Message, actionable: bool) {
        if !actionable {
            self.answers_failed.remove(&m.id);
            return;
        }
        let busy = self.answers.values().any(|(_, c)| c["reply_to"].as_i64() == Some(m.id));
        let failed = self.answers_failed.get(&m.id).map(|(_, _, e)| (i18n::tr("Não enviada"), snackbar::refusal_text(e).map(i18n::tr)));
        if !busy && failed.is_none() {
            return;
        }
        let p = palette(ui.ctx());
        ui.add_space(4.0);
        let (retry, hit) = snackbar::inline_line(ui, egui::Id::new(("answer_retry", m.id)), busy, failed, &p);
        if let Some(r) = hit {
            self.hits.insert("answer_retry".into(), r);
        }
        if retry && let Some((room, cmd, _)) = self.answers_failed.remove(&m.id) {
            if let Some(c) = cmd["client_id"].as_str() {
                self.answers.insert(c.to_string(), (room.clone(), cmd.clone()));
            }
            self.tx.send(Cmd::RoomCmd { room, cmd }).ok();
        }
    }

    /// Under an unsent row (web Message.svelte `data-outgoing-status`): "enviando…" hangs in the gap under it,
    /// right-aligned (text-xs muted, no height), so the room's copy moves nothing when it takes its place; a failed one
    /// gets the line "⚠ Não enviada  Tentar de novo  Apagar" (min-h-6, 14 px, under the text column).
    fn unsent_status(&mut self, ui: &mut egui::Ui, item: &outbox::Item, row_w: f32, p: &Palette) {
        // while it goes the row is only faded (arrive::SENDING_OPACITY), no words
        if item.status == outbox::Status::Sending {
            return;
        }
        let (line, _) = ui.allocate_exact_size(vec2(row_w, 24.0), Sense::hover());
        // the app's text size (14 px; the web's is text-xs), the icon with it
        let font = crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::REGULAR);
        // the text column: the row's px-3 + the 40 px face + gap-4
        let mut x = line.left() + 12.0 + 40.0 + 16.0;
        let cy = line.center().y;
        icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(x + 7.0, cy), Vec2::splat(14.0)), icons::Icon::CircleAlert, 14.0, p.destructive_text);
        x += 14.0 + 4.0;
        let g = ui.painter().layout_no_wrap(i18n::tr("Não enviada").into(), font.clone(), p.destructive_text);
        x += g.size().x;
        let at = egui::Rect::from_min_size(pos2(x - g.size().x, cy - g.size().y / 2.0), g.size());
        ui.painter().galley(at.min, g, p.destructive_text);
        x += 4.0;
        // the row says only "Não enviada" (web Message.svelte); a known refusal's sentence is its hint (snackbar.rs
        // REFUSALS), never the room's words
        let error = item.error.as_deref().unwrap_or("failed");
        if let Some(why) = crate::snackbar::refusal_text(error) {
            ui.interact(at, egui::Id::new(("outbox_reason", &item.client_id)), Sense::hover()).on_hover_text(i18n::tr(why));
        }
        // Button variant link, size sm, h-auto px-1, at 14 px: foreground/80, hover foreground; Apagar muted
        let mut link = |ui: &mut egui::Ui, x: &mut f32, text: &str, color: Color32, key: &str| {
            let g = ui.painter().layout_no_wrap(text.into(), font.clone(), color);
            let r = egui::Rect::from_min_size(pos2(*x, line.top()), vec2(g.size().x + 8.0, 24.0));
            let resp = ui.interact(r, egui::Id::new((key, &item.client_id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            ds::name(&resp, text);
            let c = if resp.hovered() { p.foreground } else { color };
            ui.painter().galley(pos2(r.left() + 4.0, cy - g.size().y / 2.0), g, c);
            self.hits.insert(key.into(), r);
            *x = r.right() + 4.0;
            resp.clicked()
        };
        // always "Tentar de novo" and "Apagar" (the warnings standard: the same row for every failed send)
        let retry = link(ui, &mut x, i18n::tr("Tentar de novo"), p.foreground.gamma_multiply(0.8), "outbox_retry");
        let discard = link(ui, &mut x, i18n::tr("Apagar"), p.muted_fg, "outbox_discard");
        if retry {
            self.outbox_retry(&item.client_id);
        }
        if discard {
            self.outbox.discard(&item.client_id);
        }
    }

    /// `DECO_COMPOSER_DEMO` (scripted runs, screenshots): `sending` / `failed` put an unsent message in the open thread,
    /// `limit` puts a 4001-character draft in the box (the hint that it goes as a .md file), `emoji` opens the emoji picker. Once, after the room loaded.
    fn composer_demo(&mut self) {
        static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let Some(demo) = std::env::var("DECO_COMPOSER_DEMO").ok().filter(|_| !cache_on()) else { return };
        let Some(room) = self.room_id.clone() else { return };
        if DONE.swap(true, std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        if self.draft.is_empty() && demo == "limit" {
            self.draft = "a".repeat(outbox::TEXT_LIMIT + 1); // over the limit: the ".md" hint under the box
        }
        let thread = match &self.view {
            View::Main => "main".to_string(),
            View::Epic(id) => id.clone(),
        };
        // a draft of a thread that no longer exists: the orphan strip (and, `orphan-review`, its dialog)
        if demo.starts_with("orphan") {
            self.comp.seed(&format!("{room}:5e0000ff"), "rascunho da thread que sumiu");
            if demo == "orphan-review" {
                self.comp.review = Some(("5e0000ff".into(), String::new()));
            }
        }
        // the composer's emoji picker open (pictures of the emoji)
        if demo == "emoji" {
            self.comp.picker = Some(String::new());
        }
        if demo == "attach-failed" {
            self.comp.seed_failed(&room, "notas.txt", "Failed to fetch"); // the web's words for a dropped upload
        }
        if demo == "sending" || demo == "failed" {
            let item = outbox::Item::new(&thread, DEMO_TEXT, vec![], None);
            let id = item.client_id.clone();
            self.outbox.push(&room, item);
            if demo == "failed" {
                self.outbox.answer(&id, Err("offline".into()), Instant::now());
            }
            self.to_bottom = true; // as a real send: the new row in view
        }
    }

    /// "Tentar de novo" on an unsent message.
    pub(crate) fn outbox_retry(&mut self, client: &str) {
        if let Some((room, cmd)) = self.outbox.retry(client) {
            // the triage's reply, on its item's thread: again the triage's way (triage_focus.rs `triage_reply_retry`)
            if self.brief.reply_scope.as_ref().is_some_and(|(b, t)| *b == room && cmd["thread"].as_str() == Some(t.as_str())) {
                self.brief.reply_retry = Some((room, cmd));
                return;
            }
            // a retry moves the row up again (web drafts.ts `retry` → `sent`)
            if let Some(thread) = cmd["thread"].as_str() {
                self.sent_to(&room, thread);
            }
            self.post(room, cmd);
        }
    }

    /// A sidebar row's ✓ / reopen: the thread's status at once on screen (the row leaves Pra você for Done, or back),
    /// then `epic.status` on the server, as the status pill sends it; the web's notice after it (no Desfazer: the web's
    /// thread menu has none, and Done's reopen undoes it).
    fn row_status(&mut self, epic: &str, action: RowAction) {
        self.thread_status(epic, action.status(), Some(action.refused()));
        self.say(i18n::tr(action.notice()));
    }

    /// Applies a tasks-block action: at once on screen, then on the server (src/actions.rs).
    fn task_act(&mut self, act: TaskAct) {
        let View::Epic(epic) = self.view.clone() else { return };
        self.task_write(&epic, act);
    }
}

enum TaskAct {
    Toggle(String, bool),
    Status(&'static str),
    Rename(String, String),
    /// (task, owner email; "" = nobody)
    Assign(String, String),
    /// (task, due as typed; "" = none): web TaskList's Prazo dialog, `task.assign {due}`.
    Due(String, String),
    /// "Apagar task" (`task.del`).
    Del(String),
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
    // Agent marks (✻ ✦ ◎ ▲ ◉ ▣) and arrows: Inter lacks them; the system has them (macOS Menlo, Windows Segoe UI
    // Symbol, Linux DejaVu Sans). ponytail: a Linux without DejaVu draws boxes; bundle a symbols font if that shows up.
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    let symbols = ["/System/Library/Fonts/Menlo.ttc".to_string(), format!(r"{windir}\Fonts\seguisym.ttf"),
                   "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf".into(), "/usr/share/fonts/TTF/DejaVuSans.ttf".into()];
    if let Some(bytes) = symbols.iter().find_map(|f| std::fs::read(f).ok()) {
        fonts.font_data.insert("symbols".into(), Arc::new(FontData::from_owned(bytes)));
        fonts.families.get_mut(&FontFamily::Proportional).unwrap().push("symbols".into());
        // in code too, after CommitMono (as a browser falls back): egui's own ☐ ☑ are nearly twice as wide
        fonts.families.get_mut(&FontFamily::Monospace).unwrap().insert(0, "symbols".into());
    }
    // Every emoji (egui's NotoEmoji is an old subset: 🦸 was a box): the full Noto Emoji, monochrome, OFL.
    fonts.font_data.insert("noto-emoji".into(), Arc::new(FontData::from_static(include_bytes!("../assets/NotoEmoji.ttf"))));
    fonts.families.get_mut(&FontFamily::Proportional).unwrap().push("noto-emoji".into());
    // Code: CommitMono, the web's font-mono (Latin, Greek, Cyrillic, arrows and box drawing: assets/CommitMono.md);
    // the system's symbols, then egui's Hack, draw what it lacks. Also the last resort for the marks it has (▣) where the system has no symbols font.
    fonts.font_data.insert("commit-mono".into(), Arc::new(FontData::from_static(include_bytes!("../assets/CommitMono-Regular.ttf"))));
    fonts.families.get_mut(&FontFamily::Monospace).unwrap().insert(0, "commit-mono".into());
    fonts.families.get_mut(&FontFamily::Proportional).unwrap().push("commit-mono".into());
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
        w.corner_radius = CornerRadius::same(radius::CONTROL as u8);
    }
    v.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    // translucent, so a hover reads on any surface (herdr): foreground at ~5% and ~9%
    let fg = |a: u8| Color32::from_rgba_unmultiplied(p.foreground.r(), p.foreground.g(), p.foreground.b(), a);
    v.widgets.hovered.weak_bg_fill = fg(13);
    v.widgets.active.weak_bg_fill = fg(23);
    v.widgets.hovered.bg_stroke = Stroke::NONE;
    ctx.set_visuals(v);
    ctx.all_styles_mut(|s| {
        s.text_styles.insert(egui::TextStyle::Body, crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::REGULAR));
        s.text_styles.insert(egui::TextStyle::Button, crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::REGULAR));
        s.text_styles.insert(egui::TextStyle::Small, crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR));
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

/// The web's `<Button variant="tab">` (h-8, px-3 with its icon, gap-2, 14/500, rounded-full): muted, `accent` on
/// hover, `card` + the edge shadow while its pane is open; a muted count after the label (Doc's d/n). No tooltip:
/// it shows its text.
/// An empty label: icon only, 32 square (the caller adds the tooltip).
fn tab_button(ui: &mut egui::Ui, icon: Icon, label: &str, count: Option<String>, on: bool, p: &Palette) -> egui::Response {
    let n = count.clone().map(|n| ui.painter().layout_no_wrap(n, ds::meta(), p.muted_fg));
    let w = tab_width(ui, label, count);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 32.0), Sense::click());
    ds::name(&resp, label);
    let c = ds::colors(ui.ctx());
    let look = ds::button::look(ds::button::Variant::Tab, resp.hovered(), on, c, ds::is_dark(ui.ctx()));
    // the label in the look's ink (web variant tab: muted at rest, foreground on hover or pressed)
    let g = ui.painter().layout_no_wrap(label.to_string(), ds::body(ds::weight::MEDIUM), look.fg);
    if look.edge {
        ds::elevation::paint_outer(ui.painter(), rect, 16.0, &ds::elevation::edge(ds::is_dark(ui.ctx()), c));
    }
    ui.painter().rect_filled(rect, radius::SURFACE, look.fill);
    let mut x = if label.is_empty() { rect.center().x - 8.0 } else { rect.left() + 12.0 };
    icons::paint(ui.painter(), egui::Rect::from_min_size(pos2(x, rect.center().y - 8.0), Vec2::splat(16.0)), icon, 16.0, look.fg);
    x += 24.0;
    let gw = g.size().x;
    ui.painter().galley(pos2(x, rect.center().y - g.size().y / 2.0), g, look.fg);
    if let Some(n) = n {
        ui.painter().galley(pos2(x + gw + 8.0, rect.center().y - n.size().y / 2.0), n, p.muted_fg);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn tab_width(ui: &egui::Ui, label: &str, count: Option<String>) -> f32 {
    if label.is_empty() {
        return 32.0;
    }
    let g = ui.painter().layout_no_wrap(label.to_string(), ds::body(ds::weight::MEDIUM), Color32::WHITE);
    let n = count.map(|n| ui.painter().layout_no_wrap(n, ds::meta(), Color32::WHITE));
    12.0 + 16.0 + 8.0 + g.size().x + n.as_ref().map_or(0.0, |n| 8.0 + n.size().x) + 12.0
}

/// A pane of the room side panel (Rafael, Dec 2026, web counterpart decocms/chat feat/room-side-panel): what the card
/// beside the chat lists when no pane is open, and what the panel's tabs and its + show when one is. The web's icons
/// (documents/paneIcons.ts). Not Fixados (the sidebar's Fixados has them) nor Decisões (the doc bar's ⋯, Gui, Dec 2026).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pane {
    Doc,
    People,
    Files,
    Apps,
    Reminders,
}

/// Whose card a message's avatar and name open (web Message.svelte): a person's agent's (its person and its @name
/// here: `via_name`, else the room's tag in `via`, else its family), else the person's. Bots have their own (bot_card).
fn author_card(email: &str, agent: bool, via_name: Option<&str>, via: &str) -> Option<mention::Who> {
    if email.is_empty() {
        return None;
    }
    Some(if agent {
        let tag = || if !via.is_empty() && via.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') { via.to_string() } else { agent_base(via).to_string() };
        mention::Who::Agent { owner: email.to_string(), name: via_name.filter(|n| !n.is_empty()).map_or_else(tag, String::from) }
    } else {
        mention::Who::Person(email.to_string())
    })
}

/// The pencil after a title that renames (web `size-5`, after the title's `gap-1`): its place is always kept.
const PENCIL_W: f32 = 24.0;

impl Pane {
    /// The card's tile ink: the web's `--vb-project-*` for each pane (SidePanelLauncher `launcherTint`), the same in light
    /// and dark; the tile is this at 15 %.
    fn tint(self) -> Color32 {
        match self {
            Pane::Doc => crate::ds::tokens::LIGHT.project_purple,
            Pane::Files => crate::ds::tokens::LIGHT.project_blue,
            Pane::Apps => crate::ds::tokens::LIGHT.project_green,
            Pane::Reminders => crate::ds::tokens::LIGHT.project_amber,
            Pane::People => crate::ds::tokens::LIGHT.project_red,
        }
    }

    /// Every pane, in the card's order: the web's (sidePanelItems: Doc, Arquivos, Apps, Lembretes, Equipe).
    const ALL: [Pane; 5] = [Pane::Doc, Pane::Files, Pane::Apps, Pane::Reminders, Pane::People];

    /// The side pane it opens; None = the Doc.
    fn side(self) -> Option<panels::Side> {
        match self {
            Pane::Doc => None,
            Pane::People => Some(panels::Side::People),
            Pane::Files => Some(panels::Side::Files),
            Pane::Apps => Some(panels::Side::Apps),
            Pane::Reminders => Some(panels::Side::Reminders),
        }
    }

    /// The pane a side shows, if it is one of these (a file, the browser or the search is not).
    fn of(side: &Option<panels::Side>) -> Option<Pane> {
        match side {
            None => Some(Pane::Doc),
            Some(panels::Side::People) => Some(Pane::People),
            Some(panels::Side::Files) => Some(Pane::Files),
            Some(panels::Side::Apps) => Some(Pane::Apps),
            Some(panels::Side::Reminders) => Some(Pane::Reminders),
            Some(panels::Side::File(_) | panels::Side::Browser | panels::Side::Search | panels::Side::Screen) => None,
        }
    }

    fn icon(self) -> Icon {
        match self {
            Pane::Doc => Icon::Doc,
            Pane::People => Icon::Users,
            Pane::Files => Icon::Paperclip,
            Pane::Apps => Icon::Poll,
            Pane::Reminders => Icon::Clock,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Pane::Doc => "Doc",
            Pane::People => i18n::tr("Equipe"),
            Pane::Files => i18n::tr("Arquivos"),
            Pane::Apps => "Apps",
            Pane::Reminders => i18n::tr("Lembretes"),
        }
    }

    /// What it is, the second line of its tab's tooltip (web SidePanelHeader `kind`).
    fn kind(self) -> &'static str {
        match self {
            Pane::Doc => i18n::tr("Documento da sala"),
            Pane::People => i18n::tr("Pessoas e agents da sala"),
            Pane::Files => i18n::tr("Arquivos da sala"),
            Pane::Apps => i18n::tr("Apps da sala"),
            Pane::Reminders => i18n::tr("Lembretes da sala"),
        }
    }

    /// Its hit (probes): the same name on the card's row and on its tab.
    fn hit(self) -> &'static str {
        match self {
            Pane::Doc => "doc_button",
            Pane::People => "people_button",
            Pane::Files => "files_button",
            Pane::Apps => "apps_button",
            Pane::Reminders => "reminders_button",
        }
    }

    /// The panes a place has: a DM or a group has no Doc and no Equipe; the Inbox (a room of one person,
    /// smart_inbox.rs) has no Equipe.
    fn available(place: PaneSet) -> Vec<Pane> {
        Pane::ALL
            .into_iter()
            .filter(|p| match place {
                PaneSet::Room => true,
                PaneSet::Inbox => *p != Pane::People,
                PaneSet::Conversation => !matches!(p, Pane::Doc | Pane::People),
            })
            .collect()
    }
}

/// Where the side panel is: its panes differ (`Pane::available`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum PaneSet {
    Room,
    /// The smart Inbox's room (one person: no Equipe).
    Inbox,
    /// A DM or a group conversation (no Doc, no Equipe).
    Conversation,
}

impl PaneSet {
    /// The card's heading: a DM or a group is a conversation, not a room (Valls, DMs on the side panel; web RoomScene).
    fn heading(self) -> &'static str {
        match self {
            PaneSet::Room | PaneSet::Inbox => "Abrir nesta sala",
            PaneSet::Conversation => "Abrir nesta conversa",
        }
    }
}

/// The top bar's chips of open panes (Rafael's mockups, Dec 2026): the ones kept, in order, with the pane on screen
/// added when it is missing. None kept yet (a launch on an open panel): the pane on screen, then Equipe in a room, as a
/// card row opens them. Nothing twice, nothing the conversation lacks.
fn pane_chips(chips: &[Pane], open: Option<Pane>, place: PaneSet) -> Vec<Pane> {
    let can = Pane::available(place);
    let mut out: Vec<Pane> = chips.iter().copied().filter(|c| can.contains(c)).collect();
    out.dedup();
    if out.is_empty() {
        return open.map(|o| opened_from_card(o, place)).unwrap_or_default();
    }
    if let Some(o) = open.filter(|o| can.contains(o) && !out.contains(o)) {
        out.push(o);
    }
    out
}

/// A card row opens its pane and adds Equipe as the second chip (unless it is Equipe, or a DM has none).
fn opened_from_card(pane: Pane, place: PaneSet) -> Vec<Pane> {
    if Pane::available(place).contains(&Pane::People) && pane != Pane::People { vec![pane, Pane::People] } else { vec![pane] }
}

/// What the top bar's + offers: every pane of the conversation that is not a chip yet.
fn panel_more(chips: &[Pane], place: PaneSet) -> Vec<Pane> {
    Pane::available(place).into_iter().filter(|p| !chips.contains(p)).collect()
}

/// After a chip's ×.
#[derive(Debug, PartialEq)]
enum AfterClose {
    /// Another chip closed: the pane on screen stays.
    Keep,
    /// The one on screen closed: show its left neighbour (else the first left).
    Show(Pane),
    /// The last chip closed: the panel closes (the card beside the chat comes back).
    Closed,
}

/// The side panel's three states (web #1370): closed (the floating card beside the chat), open on a tab, open with no
/// tab (the colored launcher centered in the column).
#[derive(Clone, Copy, Debug, PartialEq)]
enum PanelState {
    Closed,
    Open,
    Launcher,
}

/// ◫ and ⌥⌘B: open closes; closed opens on its tabs, or on the launcher when there are none; the launcher closes.
fn toggled(now: PanelState, has_tabs: bool) -> PanelState {
    match now {
        PanelState::Open | PanelState::Launcher => PanelState::Closed,
        PanelState::Closed if has_tabs => PanelState::Open,
        PanelState::Closed => PanelState::Launcher,
    }
}

/// The launcher's columns: two when two buttons fit side by side, else one (web #1370: never cut a name).
fn launcher_columns(room: f32, cell: f32, gap: f32) -> usize {
    if room >= cell * 2.0 + gap { 2 } else { 1 }
}

/// Takes chip `i` out of `chips`.
fn close_chip(chips: &mut Vec<Pane>, i: usize, open: Option<Pane>) -> AfterClose {
    if i >= chips.len() {
        return AfterClose::Keep;
    }
    let gone = chips.remove(i);
    if chips.is_empty() {
        return AfterClose::Closed;
    }
    if open != Some(gone) {
        return AfterClose::Keep;
    }
    AfterClose::Show(chips[i.saturating_sub(1).min(chips.len() - 1)])
}

/// One tab of the side panel column's header (web SidePanelHeader's chip).
struct PanelTab<'a> {
    /// Its probe name, for the ×'s id.
    id: &'a str,
    label: &'a str,
    icon: Icon,
    /// The Doc's "2/4" (web SidePanelItem `count`), after the name.
    count: Option<&'a str>,
    /// What it is: the tooltip's second line (web `kind`).
    kind: &'a str,
    /// The name's widest (its count included): a long file name never pushes the others out.
    max: f32,
    /// Its width when the row is crowded (`squeeze_chips`); never wider than it needs.
    width: Option<f32>,
    /// On screen.
    on: bool,
}

/// A tab of the side panel column's header, as the web draws it (SidePanelHeader + shape.ts `HEADER_PANEL_TAB*`):
/// h-8 rounded-lg with a 1 px border; `pl-2.5` the 14 px icon, `gap-1.5` the name (14/500, its count after it at
/// 12 px muted), `pr-7` the ×'s slot. On screen: `bg-card`, `border-border`, `text-card-foreground`, the icon in
/// `foreground`. The others: no fill and a clear border, muted; hover `accent` and the name in `foreground` (the icon
/// stays muted). The × (IconButton icon-xs: a 24 px circle, 14 px glyph, `right-1`) shows on the tab on screen, on
/// hover and on keyboard focus. A name that does not fit fades out over its last 12 px (its mask-image); squeezed
/// (narrower than its name needs, `data-squeezed`) the right padding tightens to `pr-2.5` and, while the × shows, the
/// name fades out under it. (body clicked, × clicked, its rect).
fn open_chip(ui: &mut egui::Ui, tab: PanelTab<'_>, p: &Palette) -> (bool, bool, egui::Rect) {
    let c = ds::colors(ui.ctx());
    let title = chip_title(ui, tab.label, tab.count, p.muted_fg);
    let need = CHIP_CHROME + title.size().x;
    let natural = CHIP_CHROME + title.size().x.min(tab.max);
    let w = tab.width.unwrap_or(natural).min(natural);
    // web markSqueezed: `room + 1 < need`
    let squeezed = w + 1.0 < need;
    let (rect, body) = ui.allocate_exact_size(vec2(w, CHIP_H), Sense::click());
    let x = chip_x(rect);
    let close = ui.interact(x, ui.id().with(("open_chip_x", tab.id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    ds::name(&close, i18n::tr("Fechar"));
    let hovered = body.hovered() || close.hovered();
    let focused = body.has_focus() || close.has_focus();
    let show_x = tab.on || hovered || focused;
    let fill = if tab.on {
        c.card
    } else if hovered {
        c.accent
    } else {
        p.background
    };
    if tab.on || hovered {
        ui.painter().rect_filled(rect, radius::LG, fill);
    }
    if tab.on {
        ui.painter().rect_stroke(rect, radius::LG, Stroke::new(CHIP_BORDER, c.border), egui::StrokeKind::Inside);
    }
    let ink = if tab.on {
        c.card_foreground
    } else if hovered {
        p.foreground
    } else {
        p.muted_fg
    };
    let left = rect.left() + CHIP_BORDER + CHIP_PL;
    let glyph = egui::Rect::from_min_size(pos2(left, rect.center().y - CHIP_ICON / 2.0), Vec2::splat(CHIP_ICON));
    icons::paint(ui.painter(), glyph, tab.icon, CHIP_ICON, if tab.on { p.foreground } else { p.muted_fg });
    let pr = if squeezed { CHIP_PL } else { CHIP_PR };
    let span = egui::Rect::from_min_max(pos2(glyph.right() + CHIP_GAP, rect.top() + CHIP_BORDER), pos2(rect.right() - CHIP_BORDER - pr, rect.bottom() - CHIP_BORDER));
    let title_w = title.size().x;
    ui.painter().with_clip_rect(span.intersect(ui.clip_rect())).galley(pos2(span.left(), rect.center().y - title.size().y / 2.0), title, ink);
    // the name's mask: under the × (`--tab-hover-mask`: clear from 26 to 14 pt before its end), else its own end
    // when it overflows (`--tab-overflow-mask`: the last 12 pt)
    if show_x && squeezed {
        fade_right(ui.painter(), egui::Rect::from_min_max(pos2(span.right() - 26.0, span.top()), pos2(span.right() - 14.0, span.bottom())), fill);
        ui.painter().rect_filled(egui::Rect::from_min_max(pos2(span.right() - 14.0, span.top()), span.max), 0.0, fill);
    } else if title_w > span.width() + 0.5 {
        fade_right(ui.painter(), egui::Rect::from_min_max(pos2(span.right() - 12.0, span.top()), span.max), fill);
    }
    if show_x {
        if close.hovered() {
            ui.painter().rect_filled(x, radius::FULL, c.accent);
        }
        icons::paint(ui.painter(), egui::Rect::from_center_size(x.center(), Vec2::splat(CHIP_ICON)), Icon::X, CHIP_ICON, if close.hovered() { p.foreground } else { p.muted_fg });
    }
    // Tab reaches the chip and its ×: each shows where the keyboard is
    if body.has_focus() {
        ds::elevation::focus_ring(ui.painter(), rect, radius::LG, c.ring);
    }
    if close.has_focus() {
        ds::elevation::focus_ring(ui.painter(), x, radius::FULL, c.ring);
    }
    let close = close.ds_tooltip_side(i18n::tr("Fechar {pane}").replace("{pane}", tab.label), Side::Bottom, 0.0);
    let body = body.on_hover_cursor(egui::CursorIcon::PointingHand);
    // only a tab not on screen explains itself, after a short rest (web: `delayDuration={400}`, `disabled={active}`)
    let body = if tab.on { body } else { body.ds_tip(Tip::new(tab.label).meta(tab.kind).max_width(288.0).side(Side::Bottom, 0.0).delay(400)) };
    (body.clicked() && !close.clicked(), close.clicked(), rect)
}

/// The chips' height: the default button's, as every control of the bars (Rafael, msg 1530: 32 px; web `h-8`).
const CHIP_H: f32 = 32.0;
/// A tab's narrowest width (web sidePanel TAB_MIN_WIDTH); the open one never shrinks.
const CHIP_MIN: f32 = 80.0;
/// A tab's widest (web `max-w-40`).
const CHIP_MAX: f32 = 160.0;
/// The tab's border (web `border`), its left padding (`pl-2.5`), icon (14), the gap after it (`gap-1.5`) and the
/// right padding that holds the × (`pr-7`).
const CHIP_BORDER: f32 = 1.0;
const CHIP_PL: f32 = 10.0;
const CHIP_ICON: f32 = 14.0;
const CHIP_GAP: f32 = 6.0;
const CHIP_PR: f32 = 28.0;
/// Everything but the name (web sidePanel `TAB_ROOMY_EXTRA`: 14 + 6 + 10 + 28 + 2).
const CHIP_CHROME: f32 = 2.0 * CHIP_BORDER + CHIP_PL + CHIP_ICON + CHIP_GAP + CHIP_PR;
/// A name's widest in a tab of `CHIP_MAX`.
const CHIP_LABEL_MAX: f32 = CHIP_MAX - CHIP_CHROME;

/// A chip's × target (web `absolute inset-y-0 right-1 size-6`, inside the 1 px border): 24 square, 5 from the right edge.
fn chip_x(rect: egui::Rect) -> egui::Rect {
    egui::Rect::from_center_size(pos2(rect.right() - CHIP_BORDER - 4.0 - 12.0, rect.center().y), Vec2::splat(24.0))
}

/// A fade from clear to `ink` across `rect`, left to right: a name that goes on under it fades out (web mask-image).
fn fade_right(painter: &egui::Painter, rect: egui::Rect, ink: Color32) {
    let mut mesh = egui::Mesh::default();
    let clear = Color32::from_rgba_unmultiplied(ink.r(), ink.g(), ink.b(), 0);
    mesh.colored_vertex(rect.left_top(), clear);
    mesh.colored_vertex(rect.right_top(), ink);
    mesh.colored_vertex(rect.right_bottom(), ink);
    mesh.colored_vertex(rect.left_bottom(), clear);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(mesh);
}

/// The shown tabs' widths when crowded (web: the open tab does not shrink; the others shrink toward 80 pt, evenly, each
/// no wider than its name needs). `room` is what the row has for them, gaps of 4 pt included.
fn squeeze_chips(natural: &[f32], on: Option<usize>, room: f32) -> Vec<f32> {
    let gaps = 4.0 * natural.len().saturating_sub(1) as f32;
    if natural.iter().sum::<f32>() + gaps <= room {
        return natural.to_vec();
    }
    let mut out = natural.to_vec();
    let mut left = room - gaps - on.map_or(0.0, |i| natural[i]);
    let mut rest: Vec<usize> = (0..natural.len()).filter(|&i| Some(i) != on).collect();
    rest.sort_by(|a, b| natural[*a].total_cmp(&natural[*b]));
    let mut n = rest.len();
    for i in rest {
        let share = (left / n as f32).max(CHIP_MIN.min(natural[i]));
        out[i] = natural[i].min(share);
        left -= out[i];
        n -= 1;
    }
    out
}

/// A tab's title, whole (the web masks it, it never cuts it with …): the name at 14/500 in the painter's ink, then
/// its count (`ml-1 text-xs text-muted-foreground`).
fn chip_title(ui: &egui::Ui, label: &str, count: Option<&str>, muted: Color32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    job.append(label, 0.0, egui::TextFormat::simple(ds::body(ds::weight::MEDIUM), Color32::PLACEHOLDER));
    if let Some(n) = count {
        job.append(n, 4.0, egui::TextFormat { valign: Align::Center, ..egui::TextFormat::simple(ds::meta(), muted) });
    }
    job.wrap.max_rows = 1;
    job.break_on_newline = false;
    ui.painter().layout_job(job)
}

/// A tab's width with room: its chrome and its title, the title no wider than `max`.
fn chip_w(ui: &egui::Ui, label: &str, count: Option<&str>, max: f32) -> f32 {
    CHIP_CHROME + chip_title(ui, label, count, Color32::WHITE).size().x.min(max)
}

/// The chips that fit in `room` (pt), in order, the one on screen always among them; the rest go to ⌄ (web
/// splitTabs). `widths[i]` is chip i's width; each chip after the first takes a 4 pt gap.
fn fit_chips(widths: &[f32], on: Option<usize>, room: f32) -> (Vec<usize>, Vec<usize>) {
    let need = |set: &[usize]| set.iter().map(|&i| widths[i]).sum::<f32>() + 4.0 * set.len().saturating_sub(1) as f32;
    let all: Vec<usize> = (0..widths.len()).collect();
    if need(&all) <= room {
        return (all, Vec::new());
    }
    let mut shown: Vec<usize> = on.into_iter().collect();
    for i in 0..widths.len() {
        if Some(i) == on {
            continue;
        }
        let mut next = shown.clone();
        next.push(i);
        if need(&next) > room {
            break;
        }
        shown = next;
    }
    shown.sort_unstable();
    let hidden = all.into_iter().filter(|i| !shown.contains(i)).collect();
    (shown, hidden)
}

/// The full-screen header's way back to the chat (web SidePanelHeader `data-side-panel-back`): a ghost 32 px button
/// with 💬 and the chat's name in muted ink, cut at 240 px; hover fills it, keyboard focus rings it, its tooltip says
/// where it goes. Enter on it clicks (egui's focused-widget activation).
fn back_crumb(ui: &mut egui::Ui, label: &str, p: &Palette) -> egui::Response {
    let c = ds::colors(ui.ctx());
    let painter = ui.painter().clone();
    let cut = |ink| {
        let mut job = egui::text::LayoutJob::simple_singleline(label.to_string(), ds::body(ds::weight::REGULAR), ink);
        job.wrap = egui::text::TextWrapping::truncate_at_width(240.0 - 8.0 - 16.0 - 6.0 - 8.0);
        painter.layout_job(job)
    };
    let w = 8.0 + 16.0 + 6.0 + cut(p.muted_fg).size().x + 8.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 32.0), Sense::click());
    ds::name(&resp, label);
    let on = resp.hovered() || resp.has_focus();
    if on {
        painter.rect_filled(rect, radius::LG, c.accent);
    }
    let ink = if on { p.foreground } else { p.muted_fg };
    icons::paint(&painter, egui::Rect::from_min_size(pos2(rect.left() + 8.0, rect.center().y - 8.0), Vec2::splat(16.0)), Icon::MessageCircle, 16.0, ink);
    let g = cut(ink);
    painter.galley(pos2(rect.left() + 30.0, rect.center().y - g.size().y / 2.0), g, ink);
    if resp.has_focus() {
        ds::elevation::focus_ring(&painter, rect, radius::LG, c.ring);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(i18n::tr("Voltar para o chat"))
}

/// The room side card's room: the card (web RoomLayoutFrame `w-60`) and its right margin (`mr-6`); under `CHAT_MIN`
/// of chat beside it the card folds into the top bar's panel button.
const SIDE_CARD_W: f32 = SIDE_CARD + SIDE_CARD_MARGIN;
const SIDE_CARD: f32 = 240.0;
const SIDE_CARD_MARGIN: f32 = 24.0;

/// Whether the card of panes fits beside a chat `w` wide (`CHAT_MIN` of chat left). Where it does, the card opens the
/// panel and the top bar has no ◫ (web #1442: ◫ only in a narrow room, or beside a call, which the desktop has not).
fn card_fits(w: f32) -> bool {
    w >= CHAT_MIN + SIDE_CARD_W
}

/// The top bar's panel button (layout-right, "Painel", the bar's 32 px ghost IconButton, web `data-room-panel-toggle`):
/// where the card can't show (a narrow room) it opens the side panel on its list of items, no menu (web #1455); its
/// tooltip names the keys (⌥⌘B, Ctrl+Alt+B). The open panel shuts with its header's ✕.
fn panel_toggle(ui: &mut egui::Ui, p: &Palette) -> egui::Response {
    let label = i18n::tr("Painel");
    let keys: [&str; 3] = if cfg!(target_os = "macos") { ["⌥", "⌘", "B"] } else { ["Ctrl", "Alt", "B"] };
    ui.add(
        ds::button::Button::icon(Icon::LayoutRight, label)
            .size(ds::button::Size::Icon)
            .glyph(18.0)
            .tip(Tip::new(label).keys(keys))
            .color(p.muted_fg)
            .hover(p.accent, p.foreground),
    )
}

/// The status pill's width (web #1474, room-shell/shape.ts HEADER_STATUS_WIDTH): one width whatever its status, 128 px
/// (the widest label, "Em revisão", fits), 32 px with only its icon in a narrow bar. The loading bar reserves this slot
/// before the room says the status, so nothing on the bar moves when it lands (Gimenes, msg 3287).
fn status_pill_w(compact: bool) -> f32 {
    if compact { 32.0 } else { 128.0 }
}

/// A room action at the top bar's end (room_actions).
#[derive(Clone, Copy, Debug, PartialEq)]
enum BarAction {
    Favorite,
    Share,
    Hooks,
    Invite,
}

impl BarAction {
    /// Its hit (probes, screenshots).
    fn key(self) -> &'static str {
        match self {
            BarAction::Favorite => "room_favorite",
            BarAction::Share => "room_share",
            BarAction::Hooks => "room_hooks",
            BarAction::Invite => "room_invite",
        }
    }
}

/// Which room actions go into the bar's "…" first when they don't fit, least used first: ⚡ Webhooks (set up once,
/// owners; also in the room's right-click menu), 🔗 the link (also in the thread's and the room's menus), ☆ (also in the
/// room's menu), then the invite (also the Equipe pane's "Convidar pessoas"; the web keeps it in the bar). The call, the
/// status and ◫ never go: the call is a main action, visible by rule (decocms/chat AGENTS.md rule 14, web RoomHeader
/// "Visible with its name, not in ⋮"), and ◫ is how Doc and Equipe open where the card doesn't show.
const BAR_OVERFLOW: [BarAction; 4] = [BarAction::Hooks, BarAction::Share, BarAction::Favorite, BarAction::Invite];

/// One of the bar's icon buttons with the gap before it.
const BAR_BUTTON_W: f32 = 32.0 + 4.0;

/// The room actions of `present` that go into "…" when `room` px is all they may take: none when they all fit, else
/// the least used (BAR_OVERFLOW) until the rest fit beside "…".
fn bar_overflow(present: &[BarAction], room: f32) -> Vec<BarAction> {
    let n = present.len();
    if n as f32 * BAR_BUTTON_W <= room {
        return vec![];
    }
    let kept = ((room - BAR_BUTTON_W) / BAR_BUTTON_W).floor().clamp(0.0, n.saturating_sub(1) as f32) as usize;
    BAR_OVERFLOW.into_iter().filter(|a| present.contains(a)).take(n - kept).collect()
}

/// The narrowest the open thread's title gets before the room's name, then the actions give way: its first 12
/// characters and "…" (or all of it, when shorter). Pamela, deco.chat 56a6e498 m5869: the "…" only when even the room's
/// tile alone leaves the title under ~12 characters.
fn title_min_w(ui: &egui::Ui, title: &str) -> f32 {
    const CHARS: usize = 12;
    let short: String = title.chars().take(CHARS).collect();
    let text = if title.chars().count() > CHARS { format!("{}…", short.trim_end()) } else { short };
    ui.painter().layout_no_wrap(text, ds::body(ds::weight::MEDIUM), Color32::WHITE).size().x
}

/// Under this the room's name in a thread's bar is not drawn: only its tile, the name in its tooltip.
const CRUMB_NAME_MIN: f32 = 48.0;

/// The most of the bar's width the room's name takes in a thread (with the web's 224 px cap, `max-w-56`): a long name
/// truncates before it reaches the thread's title (m5868).
const CRUMB_SHARE: f32 = 0.35;

/// A pin's tile in the sidebar (web PinnedItems `data-pin-icon`).
#[derive(Debug, PartialEq)]
enum PinTile {
    Globe,
    Repo,
    Live,
    File,
    App,
}

/// A pin as the web's sidebar shows it (web pins/model.ts resolvePin): its tile, name and the line under it.
#[derive(Debug, PartialEq)]
struct PinView {
    tile: PinTile,
    label: String,
    detail: String,
}

fn pin_view(pin: &serde_json::Value) -> PinView {
    let r = pin["ref"].as_str().unwrap_or("");
    let title = pin["title"].as_str().filter(|t| !t.is_empty());
    let view = |tile, label: &str, detail: String| PinView { tile, label: title.unwrap_or(label).to_string(), detail };
    match pin["kind"].as_str().unwrap_or("") {
        kind @ ("link" | "live") => {
            let rest = r.split_once("://").map_or(r, |(_, rest)| rest);
            let end = rest.find(['?', '#']).unwrap_or(rest.len());
            let (host, path) = rest[..end].split_once('/').map_or((&rest[..end], ""), |(h, p)| (h, p));
            let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
            let host = host.strip_prefix("www.").unwrap_or(host);
            if kind == "live" {
                return view(PinTile::Live, host, format!("{} · {host}", i18n::tr("Ao vivo")));
            }
            let name = host.split(':').next().unwrap_or(host);
            let path = path.trim_end_matches('/');
            let detail = if path.is_empty() { name.to_string() } else { format!("{name}/{path}") };
            let github = name == "github.com" || name.ends_with(".github.com");
            view(if github { PinTile::Repo } else { PinTile::Globe }, name, detail)
        }
        "app" => {
            let tool = apps::pin_app(r).map_or_else(|| r.to_string(), |(_, tool)| tool);
            view(PinTile::App, &tool, "App".into())
        }
        "file" => view(PinTile::File, r, i18n::tr("Arquivo").into()),
        _ => view(PinTile::Globe, r, String::new()),
    }
}

/// What a click on a pin opens (web pins/model.ts `pinTarget`): an app in the pane, a file in the viewer (one of the
/// room's files), a link in the browser, a live site in its window (live_frame.rs); nothing for anything else.
#[derive(Debug, PartialEq)]
enum PinTarget {
    App(Option<String>, String),
    File(serde_json::Value),
    Link(String),
    Live(String),
    None,
}

fn pin_target(pin: &serde_json::Value, room: &Room) -> PinTarget {
    let r = pin["ref"].as_str().unwrap_or("");
    match pin["kind"].as_str().unwrap_or("") {
        "app" => apps::pin_app(r).map_or(PinTarget::None, |(conn, tool)| PinTarget::App(conn, tool)),
        "file" => panels::room_files(room).into_iter().find(|f| f["id"] == pin["ref"]).map_or(PinTarget::None, PinTarget::File),
        "link" if r.starts_with("https://") || r.starts_with("http://") => PinTarget::Link(r.to_string()),
        "live" if r.starts_with("https://") || r.starts_with("http://") => PinTarget::Live(r.to_string()),
        _ => PinTarget::None,
    }
}

/// One thread's row in the room's inbox (web room-sidebar/inbox.ts `inboxRows`), worked out from the loaded messages.
#[derive(Clone)]
struct InboxLine {
    id: String,
    title: String,
    /// Whose face the row shows: the owner, else whoever wrote first.
    face: String,
    status: String,
    done: bool,
    /// Something waits on you there.
    need: bool,
    /// It @s you and you haven't read it.
    mention: bool,
    unread: bool,
    for_you: bool,
    /// The last interaction (ms): the row's time and the order.
    at: i64,
    /// The last message: who ("Você", the agent or the person) and its line.
    last: Option<(LastWho, String)>,
    /// Its tasks: (done, total). The row shows "done/total" under its time, a ✓ to mark the thread done once all are.
    tasks: (usize, usize),
    /// None of its messages loaded: how many it has (state `counts`), said "N respostas" (inbox.ts `unloaded`).
    unloaded: u64,
    /// Unread for you there (/api/me `counts`, 1 per conversation): the row's red number (web StateBadge `count`).
    needs_you: u32,
}

impl InboxLine {
    /// The row's bold: `inbox::thread_bold`, as every list of threads (web room-scope `boldIn`, decocms/chat#1535). The
    /// room knows whether you saw the thread's newest line (`unread`, already plain when dismissed), so its read point
    /// is just before or at that line (web shared/state/facts.ts).
    fn bold(&self) -> bool {
        inbox::thread_bold(self.needs_you.into(), 1, i64::from(!self.unread), false)
    }
}

#[derive(Clone)]
enum LastWho {
    You,
    Name(String),
    /// An unsent draft of the row's thread on this device (web InboxRow `draft`): a pencil and "Rascunho:" in the
    /// warning color take the preview's place, WhatsApp style.
    Draft,
    /// Why a Pra você row waits on you (web InboxRow `ask.reason`, inbox_ask.rs): in the preview's place, medium, in
    /// the foreground at 80%.
    Reason(String),
}

fn msg_ms(m: &Message) -> i64 {
    chrono::DateTime::parse_from_rfc3339(&m.at).map_or(0, |t| t.timestamp_millis())
}

/// A thread row's time: the newest of its last loaded message, the server's `last`, when it was made and your send the
/// room has not echoed yet (`sending`, outbox.rs), as the web's inboxRows `at` (#961): the loaded messages can be an
/// older window than the server's `last`, and your own send moves the row on Enter.
fn row_at(last_loaded: Option<i64>, last: Option<f64>, created: Option<f64>, sending: Option<i64>) -> i64 {
    // ms: `created` / `last` may come in seconds from an older server
    let ms = |c: f64| if c < 1e12 { (c * 1000.0) as i64 } else { c as i64 };
    [last_loaded, last.map(ms), created.map(ms), sending].into_iter().flatten().max().unwrap_or(0)
}

/// The room's list order (web shared/state/select.ts `conversationOrder`): the latest interaction first, like
/// WhatsApp; unread or not plays no part (Gui and Gimenes, thread 000df478: an unread part on top made a read row
/// jump out of sight). In Todas the open and the done threads are mixed in that one order; the server keeps no time of
/// completion, so a done thread goes by its last interaction (mostly the message that closed it). Nothing pins a row
/// (what waits on you shows in its badge and bold). Stable: equal times keep the room's order.
fn inbox_order(a: &InboxLine, b: &InboxLine) -> std::cmp::Ordering {
    b.at.cmp(&a.at)
}

/// A view as a room's last thread in `room_views` ("main" or the thread's id).
fn view_key(view: &View) -> String {
    match view {
        View::Main => "main".into(),
        View::Epic(e) => e.clone(),
    }
}

/// The open row's place in the room list (`thread_hold`): kept while that row stays open; when another opens, the
/// place it had in the list as last drawn (None: nothing open, or it was not in the list), counting only the rows that
/// are still in it (`still`): the thread marked done just above leaves, and the next one takes its place, not the one
/// after (Gui, msg 5227: ⌘⇧E skipped a row).
fn hold_place(hold: &mut Option<(String, usize)>, open: Option<String>, drawn: &[String], still: impl Fn(&str) -> bool) {
    if hold.as_ref().map(|h| &h.0) != open.as_ref() {
        *hold = open.and_then(|k| drawn.iter().filter(|d| still(d)).position(|d| *d == k).map(|i| (k, i)));
    }
}

#[cfg(test)]
mod account_copy_tests {
    use super::*;

    fn saved(me: &str, email: &str, v: u32, saved_at: i64) -> Cache {
        let thread = inbox::InboxThread { book_id: "aaaaaaaaaaaa".into(), thread: "t1".into(), ts: 1.0, read_id: Some(9), ..Default::default() };
        let me_copy = json!({"email": email, "books": [{"id": "aaaaaaaaaaaa", "title": "Produto", "read_id": 7}], "waits": []}).to_string();
        Cache { me: me.into(), v, saved_at, me_copy, threads: Some(vec![thread]), ..Default::default() }
    }

    /// decocms/chat#1538 (scripts/account-cache.test.ts): the copy is drawn only by its account, at its version, under
    /// 7 days old; anything else is dropped.
    #[test]
    fn the_same_account_and_version_draw_anything_else_is_dropped() {
        let now = 10 * ACCOUNT_COPY_MAX_AGE_MS;
        let ok = saved("ana@x.test", "ana@x.test", ACCOUNT_COPY_VERSION, now - 1000).usable(now);
        assert_eq!(ok.me_copy().and_then(|m| m["email"].as_str().map(str::to_string)).as_deref(), Some("ana@x.test"));
        assert_eq!(ok.threads.as_ref().map(Vec::len), Some(1));
        // another account's /api/me under this account's key
        assert!(saved("ana@x.test", "bruno@x.test", ACCOUNT_COPY_VERSION, now).usable(now).me_copy().is_none());
        // another version, too old, from the future, a copy from before versions
        for c in [
            saved("ana@x.test", "ana@x.test", ACCOUNT_COPY_VERSION + 1, now),
            saved("ana@x.test", "ana@x.test", ACCOUNT_COPY_VERSION, now - ACCOUNT_COPY_MAX_AGE_MS),
            saved("ana@x.test", "ana@x.test", ACCOUNT_COPY_VERSION, now + 1),
            saved("ana@x.test", "ana@x.test", 0, now),
        ] {
            let c = c.usable(now);
            assert!(c.me.is_empty() && c.me_copy().is_none() && c.threads.is_none());
        }
    }

    /// The copy goes through eframe's storage (RON) as it was saved, and a sign-out's ACCOUNT_KEYS remove it.
    #[test]
    fn the_copy_round_trips_and_a_sign_out_removes_it() {
        #[derive(Default)]
        struct Mem(HashMap<String, String>);
        impl eframe::Storage for Mem {
            fn get_string(&self, key: &str) -> Option<String> {
                self.0.get(key).cloned()
            }
            fn set_string(&mut self, key: &str, value: String) {
                self.0.insert(key.into(), value);
            }
            fn remove_string(&mut self, key: &str) {
                self.0.remove(key);
            }
            fn flush(&mut self) {}
        }
        let mut storage = Mem::default();
        let c = saved("ana@x.test", "ana@x.test", ACCOUNT_COPY_VERSION, 5);
        eframe::set_value(&mut storage, CACHE_KEY, &c);
        let back: Cache = eframe::get_value(&storage, CACHE_KEY).unwrap();
        assert_eq!((back.v, back.saved_at, back.me_copy.as_str()), (c.v, c.saved_at, c.me_copy.as_str()));
        assert_eq!(back.threads, c.threads);
        for k in ACCOUNT_KEYS {
            eframe::Storage::remove_string(&mut storage, k);
        }
        assert!(eframe::get_value::<Cache>(&storage, CACHE_KEY).is_none());
    }

    /// The copy draws the rail, the DMs and the Inbox's threads held in their order, and no read point (web
    /// `openedReadPoint`): a saved /api/me has older read points than the room.
    #[test]
    fn the_copy_draws_the_lists_held_and_no_read_point() {
        let c = saved("ana@x.test", "ana@x.test", ACCOUNT_COPY_VERSION, 1);
        let outs = live::copy_outs(&c.me_copy().unwrap(), c.threads.as_deref());
        let rooms = outs.iter().find_map(|o| if let live::Out::Rooms(r) = o { Some(r) } else { None }).unwrap();
        assert_eq!(rooms.len(), 1);
        assert_eq!(rooms[0].read_id, None);
        assert!(matches!(outs.iter().rev().nth(1), Some(live::Out::HomeInbox(Ok(r))) if r.for_you.as_ref().map(Vec::len) == Some(1)));
        assert!(matches!(outs.last(), Some(live::Out::HomeInboxLoading)));
        // an Inbox not read yet stays unknown: no empty list drawn as loaded
        assert!(!live::copy_outs(&c.me_copy().unwrap(), None).iter().any(|o| matches!(o, live::Out::HomeInbox(_))));
    }
}

#[cfg(test)]
mod under_block_tests {
    use super::add_under_block_pad;

    /// Pamela (deco.chat thread 0f346c0a): an agent's choices with no row under them keep 8 px to its next message,
    /// which has no space of its own; with the row, or under text, the body's height does not change at all (not even
    /// by its trailing 4 px item spacing, which any `add_space` would take in).
    #[test]
    fn eight_px_under_a_block_with_no_row() {
        let ctx = egui::Context::default();
        // the frame's font atlas is never uploaded here: clear it, or dropping it panics (epaint TexturesDelta)
        ctx.run_ui(egui::RawInput::default(), |ui| {
            for (block_last, row, gap) in [(true, false, 8.0), (true, true, 0.0), (false, false, 0.0), (false, true, 0.0)] {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
                    let (_, last) = ui.allocate_space(egui::vec2(24.0, 12.0));
                    add_under_block_pad(ui, block_last, row);
                    assert_eq!(ui.min_rect().bottom() - last.bottom(), gap, "block_last={block_last}, row={row}");
                });
            }
        })
        .textures_delta
        .clear();
    }
}

#[cfg(test)]
mod chip_landing_tests {
    use super::ChipLanding;

    /// Pamela (deco.chat c0078524, m6025): a room opens on "Pra você", also when it has nothing for you.
    #[test]
    fn a_room_opens_on_for_you_even_when_empty() {
        let (mut chips, mut filter) = (ChipLanding::default(), "all");
        chips.land("a", false, &mut filter);
        assert_eq!(filter, "you");
    }

    /// A chip you click follows you to the next room.
    #[test]
    fn the_last_pick_follows_you() {
        let (mut chips, mut filter) = (ChipLanding::default(), "you");
        chips.land("a", false, &mut filter);
        chips.pick("a", "all", &mut filter);
        chips.land("b", false, &mut filter);
        assert_eq!(filter, "all");
    }
}

#[cfg(test)]
mod composer_thread_tests {
    use super::{View, composer_thread};

    /// decocms/chat#1199 composerThread: under the room's doc the message box writes to main, even from a thread.
    #[test]
    fn under_the_rooms_doc_the_box_writes_to_main() {
        assert_eq!(composer_thread(&View::Epic("e1".into()), false), "e1");
        assert_eq!(composer_thread(&View::Epic("e1".into()), true), "main");
        assert_eq!(composer_thread(&View::Main, true), "main");
    }
}

#[cfg(test)]
mod inbox_order_tests {
    use super::hold_place;

    /// Gui, thread 000df478: a clicked unread thread used to drop under every unread one (out of sight in a long list).
    #[test]
    fn a_clicked_row_stays_where_it_was_until_another_opens() {
        // (id, in the list (Pra você: it waits on you), at); the list keeps the rows that pass, newest first
        let draw = |rows: &mut Vec<(&'static str, bool, i64)>, hold: &Option<(String, usize)>| -> Vec<String> {
            rows.sort_by(|a, b| b.2.cmp(&a.2));
            let mut rows: Vec<_> = rows.iter().filter(|r| r.1 || hold.as_ref().is_some_and(|h| h.0 == r.0)).copied().collect();
            crate::smart_inbox::hold_open(&mut rows, |r| r.0.to_string(), hold.as_ref());
            rows.iter().map(|r| r.0.to_string()).collect()
        };
        let mut rows = vec![("e1", true, 50), ("e2", true, 40), ("e3", true, 30), ("e4", true, 20)];
        let mut hold = None;
        let drawn = draw(&mut rows, &hold);
        assert_eq!(drawn, ["e1", "e2", "e3", "e4"]);
        // e3 clicked: reading it, it no longer waits on you; it stays, at its place
        hold_place(&mut hold, Some("e3".into()), &drawn, |_| true);
        rows.iter_mut().find(|r| r.0 == "e3").unwrap().1 = false;
        let drawn = draw(&mut rows, &hold);
        assert_eq!(drawn, ["e1", "e2", "e3", "e4"]);
        // and frame after frame, even when you answer in it (newest now): it does not jump while open
        hold_place(&mut hold, Some("e3".into()), &drawn, |_| true);
        rows.iter_mut().find(|r| r.0 == "e3").unwrap().2 = 60;
        assert_eq!(draw(&mut rows, &hold), drawn);
        // e1 opens: e3 leaves Pra você now, e1 keeps the place it was drawn at
        hold_place(&mut hold, Some("e1".into()), &drawn, |_| true);
        assert_eq!(draw(&mut rows, &hold), ["e1", "e2", "e4"]);
        // the main conversation: no hold, the plain order
        hold_place(&mut hold, None, &drawn, |_| true);
        assert_eq!(draw(&mut rows, &hold), ["e1", "e2", "e4"]);
    }

    /// Gui, msg 5227: ⌘⇧E on B in A, B, C, D (Pra você) opened C but drew it two rows down (A, D, C): its place was
    /// counted with B, which leaves the list. Now C takes B's place; the last one opens the one above; none left: main.
    #[test]
    fn done_opens_the_next_row_at_the_place_of_the_one_that_left() {
        use crate::thread_menu::thread_after_done;
        // one frame as the sidebar draws it: the rows still open (Pra você), the open one kept, at its place
        let frame = |open_rows: &[&str], open: &str, hold: &mut Option<(String, usize)>, drawn: &[String]| -> Vec<String> {
            let held = hold.as_ref().is_some_and(|h| h.0 == open) || drawn.iter().any(|d| d == open);
            let mut rows: Vec<&str> = ["a", "b", "c", "d"].into_iter().filter(|r| open_rows.contains(r) || (held && *r == open)).collect();
            hold_place(hold, Some(open.into()), drawn, |k| rows.contains(&k));
            crate::smart_inbox::hold_open(&mut rows, |r| r.to_string(), hold.as_ref());
            rows.iter().map(|r| r.to_string()).collect()
        };
        let mut hold = None;
        let drawn = frame(&["a", "b", "c", "d"], "b", &mut hold, &["a", "b", "c", "d"].map(String::from));
        assert_eq!(drawn, ["a", "b", "c", "d"]);
        // B done: the next one under it opens, and sits where B was
        let ids: Vec<&str> = drawn.iter().map(String::as_str).collect();
        assert_eq!(thread_after_done(&ids, "b", |id| id != "b"), Some(Some("c")));
        let drawn = frame(&["a", "c", "d"], "c", &mut hold, &drawn);
        assert_eq!(drawn, ["a", "c", "d"]);
        // D, the last, done: the one above opens
        let drawn = frame(&["a", "c", "d"], "d", &mut hold, &drawn);
        let ids: Vec<&str> = drawn.iter().map(String::as_str).collect();
        assert_eq!(thread_after_done(&ids, "d", |id| id != "d"), Some(Some("c")));
        assert_eq!(frame(&["a", "c"], "c", &mut hold, &drawn), ["a", "c"]);
        // the only one left, done: the main conversation
        assert_eq!(thread_after_done(&["c"], "c", |_| false), Some(None));
    }

    /// web scripts/state-facts.test.ts "a u wait is the row's number at every level; an m wait is the @" (decocms/chat#1545).
    #[test]
    fn a_u_wait_is_the_rows_number_at_every_level_and_an_m_wait_the_at() {
        use crate::{Signal, mute::Level, state_badge};
        for level in [Level::All, Level::Mentions] {
            assert!(matches!(state_badge(false, 1, level), Signal::Unread(1)));
            assert!(matches!(state_badge(true, 1, level), Signal::Mention));
            assert!(matches!(state_badge(false, 0, level), Signal::None));
        }
        // Nada (this device's mute): nothing, as its room's tile
        assert!(matches!(state_badge(true, 1, Level::Nothing), Signal::None));
    }

    /// web "a list is newest first: a red number or bold moves nothing" (decocms/chat#1556, df22340d msg 4594).
    #[test]
    fn a_list_is_newest_first_a_red_number_moves_nothing() {
        // (key, at, red); bold is not an input
        let mut lines = vec![("new", 90, 0), ("reply", 10, 1), ("agent", 80, 0), ("mention", 30, 1)];
        lines.sort_by_key(|a| std::cmp::Reverse(a.1));
        let keys: Vec<_> = lines.into_iter().map(|l| l.0).collect();
        assert_eq!(keys, ["new", "agent", "mention", "reply"]);
    }

    /// web "the open row keeps its place while you read it, until another opens" (threadInbox.ts openPlace/keepOpen).
    #[test]
    fn the_open_row_keeps_its_place_until_another_opens() {
        use crate::smart_inbox::{hold_open, open_place};
        use std::collections::HashMap;
        let order = |lines: &[(&'static str, i64)], held: Option<&(String, usize)>| -> Vec<&'static str> {
            let mut rows = lines.to_vec();
            rows.sort_by_key(|a| std::cmp::Reverse(a.1));
            hold_open(&mut rows, |l| l.0.to_string(), held);
            rows.into_iter().map(|l| l.0).collect()
        };
        let drawn_at = |keys: &[&str]| -> HashMap<String, usize> { keys.iter().enumerate().map(|(i, k)| (k.to_string(), i)).collect() };
        let mut lines = vec![("b", 50), ("a", 90), ("c", 40)];
        let first = order(&lines, None);
        assert_eq!(first, ["a", "b", "c"]);
        let mut held = open_place(None, Some("c"), &drawn_at(&first));
        // a new message in c while you read it: by time it would go to the top
        lines[2].1 = 99;
        assert_eq!(order(&lines, held.as_ref()), ["a", "b", "c"]);
        assert_eq!(open_place(held.clone(), Some("c"), &HashMap::new()), held);
        // another opens: c goes to its place
        held = open_place(held, Some("b"), &drawn_at(&["a", "b", "c"]));
        assert_eq!(order(&lines, held.as_ref()), ["c", "b", "a"]);
        assert_eq!(open_place(held, None, &drawn_at(&["a"])), None);
    }
}

impl App {
    /// The search field of a list's top bar (web ListTopBar's RoomSearchField, version B, decocms/chat#1564): always
    /// open, the DS Input, 🔍 in front, "Buscar" with the "/" key hint at its end while empty, the clear × once it has
    /// words. `/` anywhere but a field focuses it; Esc or × clears it. The same field in a room's sidebar, the Inbox's
    /// and a DM's. True while it has words (the results take the list's place).
    pub(crate) fn sidebar_search_field(&mut self, ui: &mut egui::Ui, field: egui::Rect, label: &str, p: &Palette) -> bool {
        let ptr = egui::CursorIcon::PointingHand;
        let id = egui::Id::from("search");
        // "/" focuses it (InboxList onwindowkey): not while typing somewhere or with a dialog, menu or overlay up; taken,
        // so the field does not get the "/"
        let slash = !self.keys_elsewhere(ui.ctx()) && ui.input_mut(|i| {
            let at = i.events.iter().position(|e| matches!(e, egui::Event::Text(t) if t == "/"));
            at.map(|n| i.events.remove(n)).is_some()
        });
        if slash {
            ui.memory_mut(|m| m.request_focus(id));
        }
        // the DS Input (ds/input.rs): radius 10, the input fill with the edge shadow, 14 px text, the focus ring
        let (dc, dark) = (ds::colors(ui.ctx()), ds::is_dark(ui.ctx()));
        let hovered = ui.rect_contains_pointer(field);
        ui.painter().extend(ds::elevation::surface(field, radius::CONTROL, ds::input::fill(dc, dark, hovered, false), None, &ds::elevation::edge(dark, dc)));
        icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(field.left() + 16.0, field.center().y), Vec2::splat(16.0)), Icon::Search, 16.0, p.muted_fg);
        let end = egui::Rect::from_center_size(pos2(field.right() - 14.0, field.center().y), Vec2::splat(20.0));
        let text_r = egui::Rect::from_min_max(pos2(field.left() + 30.0, field.top()), pos2(end.left() - 4.0, field.bottom()));
        let mut field_ui = ui.new_child(egui::UiBuilder::new().id_salt("inbox_search").max_rect(text_r).layout(Layout::left_to_right(Align::Center)));
        field_ui.visuals_mut().weak_text_color = Some(p.subtle_fg);
        let edit = field_ui.add(
            egui::TextEdit::singleline(&mut self.inbox_query)
                .id(id)
                .hint_text(RichText::new(i18n::tr("Buscar")).font(ds::body(ds::weight::REGULAR)).color(p.subtle_fg))
                .font(ds::body(ds::weight::REGULAR))
                .frame(Frame::NONE)
                .margin(Margin::ZERO)
                .desired_width(text_r.width()),
        );
        ds::name(&edit, label);
        self.hits.insert("room_search".into(), edit.rect);
        if edit.has_focus() {
            ds::elevation::focus_ring(ui.painter(), field, radius::CONTROL, dc.ring);
        }
        if self.inbox_query.is_empty() {
            // the "/" key hint (web `hint="/"`): a small key, muted
            let key = egui::Rect::from_center_size(end.center(), vec2(18.0, 18.0));
            ui.painter().rect_stroke(key, radius::SM, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
            ui.painter().text(key.center(), egui::Align2::CENTER_CENTER, "/", ds::font(11.0, ds::weight::REGULAR), p.muted_fg);
        } else {
            let x = ui.interact(end, egui::Id::new("inbox_search_close"), Sense::click()).on_hover_cursor(ptr).ds_tooltip(i18n::tr("Limpar busca"));
            if x.hovered() {
                ui.painter().circle_filled(end.center(), 10.0, p.sidebar_accent);
            }
            icons::paint(ui.painter(), egui::Rect::from_center_size(end.center(), Vec2::splat(14.0)), Icon::X, 14.0, p.muted_fg);
            if x.clicked() {
                self.inbox_query.clear();
            }
        }
        if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.inbox_query.clear();
        }
        !self.inbox_query.trim().is_empty()
    }

    /// The first row of the threads' box (web list-pills/ListTopBar, decocms/chat#1784): the search field
    /// (`sidebar_search_field`), then + (when `plus`) and ◧, 32 px each, muted until hover; no hairline under it. `bar`: the
    /// row, inside the box's padding. Answers whether the search has words and +'s response.
    pub(crate) fn list_top_bar(&mut self, ui: &mut egui::Ui, bar: egui::Rect, label: &str, plus: Option<(&str, &str)>, p: &Palette) -> (bool, Option<egui::Response>) {
        let h = 32.0;
        let button = |ui: &mut egui::Ui, right: f32, id: egui::Id, icon: Icon| {
            let r = egui::Rect::from_center_size(pos2(right - h / 2.0, bar.center().y), Vec2::splat(h));
            let resp = ui.interact(r, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.hovered() {
                ui.painter().rect_filled(r, radius::LG, p.sidebar_accent);
            }
            if resp.has_focus() {
                ds::elevation::focus_ring(ui.painter(), r, radius::LG, ds::colors(ui.ctx()).ring);
            }
            icons::paint(ui.painter(), egui::Rect::from_center_size(r.center(), Vec2::splat(16.0)), icon, 16.0, if resp.hovered() { p.foreground } else { p.muted_fg });
            resp
        };
        // ◧ closes the box; in the peek (threads_peek.rs) it pins it open
        let tip = i18n::tr(if self.peeking { "Fixar a barra aberta" } else { "Recolher threads" });
        let toggle = button(ui, bar.right(), egui::Id::new("box_toggle"), Icon::LayoutLeft);
        ds::name(&toggle, tip);
        self.hits.insert("sidebar_toggle".into(), toggle.rect);
        let mut right = toggle.rect.left();
        if toggle.ds_tip(Tip::new(tip).keys(sidebar_keys())).clicked() {
            self.sidebar_open = self.peeking;
        }
        let plus = plus.map(|(hit, tip)| {
            let r = button(ui, right, egui::Id::new(("list_new", hit)), Icon::Plus);
            right = r.rect.left();
            self.hits.insert(hit.into(), r.rect);
            r.ds_tooltip(tip)
        });
        let field = egui::Rect::from_min_max(pos2(bar.left(), bar.center().y - h / 2.0), pos2(right - 6.0, bar.center().y + h / 2.0));
        (self.sidebar_search_field(ui, field, label, p), plus)
    }
}

/// Which pill shows a row (web InboxList, version B): Pra você its rows, Todas every thread, done ones too, Não lidas
/// the threads with something new for you (list_pills.rs).
fn inbox_passes(r: &InboxLine, room: &Room, filter: &str) -> bool {
    match filter {
        "you" => r.for_you,
        _ => list_pills::shows(list_pills::room_filter(filter), &line_facts(r, room)),
    }
}

/// A room thread's facts for the pills (web InboxList `facts`): bold or a red number, needs you (not done, not
/// dismissed), not done.
fn line_facts(r: &InboxLine, room: &Room) -> list_pills::Facts {
    list_pills::room_facts(r.at, r.unread, r.needs_you, r.need, r.done, room.dismissed(&r.id))
}

/// Which room's chip is decided and the chip you last picked (web InboxList `picked`). A room opens on "Pra você", also
/// when it has nothing for you: its empty state points to Todas (Pamela, deco.chat b1e9be13fb69 thread c0078524,
/// m6025). One pick follows you from room to room while the app runs; a new launch opens on "Pra você".
struct ChipLanding {
    picked: &'static str,
    room: String,
}

impl Default for ChipLanding {
    fn default() -> Self {
        ChipLanding { picked: "you", room: String::new() }
    }
}

impl ChipLanding {
    /// Once per room, when its threads are there (`loading` false): `filter` becomes the chip you last picked.
    fn land(&mut self, room: &str, loading: bool, filter: &mut &'static str) {
        if self.room == room {
            return;
        }
        if loading {
            *filter = self.picked;
            return;
        }
        self.room = room.to_string();
        *filter = self.picked;
    }

    /// A chip (or the open-threads pill) picked in `room`.
    fn pick(&mut self, room: &str, key: &'static str, filter: &mut &'static str) {
        self.room = room.to_string();
        self.picked = key;
        *filter = key;
    }
}

/// One face of the empty "Pra você" pill (web inbox.ts `InboxFace`): a person, an agent (its person and its name) or a
/// bot.
#[derive(Clone, Debug, PartialEq)]
enum OpenFace {
    Person(String),
    Agent { email: String, name: String },
    Bot { author: String, bot: api::Bot },
}

impl OpenFace {
    fn of(m: &Message) -> OpenFace {
        let email = person(&m.from).1;
        if let Some(bot) = &m.bot {
            OpenFace::Bot { author: email, bot: bot.clone() }
        } else if m.by_agent {
            OpenFace::Agent { email, name: m.from_agent.clone().unwrap_or_default() }
        } else {
            OpenFace::Person(email)
        }
    }
}

/// The empty "Pra você" pill (web inbox.ts `openThreads`): how many of the room's threads are open (not done: the rows
/// "Todas" shows above "Done"), and the last `max` distinct people, agents and bots who posted in them, newest first.
/// It reads only the loaded messages; an open thread with none loaded gives its row's face (its creator).
fn open_threads(lines: &[InboxLine], messages: &[Message], max: usize) -> (usize, Vec<OpenFace>) {
    let open: Vec<&InboxLine> = lines.iter().filter(|r| !r.done).collect();
    let ids: HashSet<&str> = open.iter().map(|r| r.id.as_str()).collect();
    let mut posts: Vec<&Message> = messages.iter().filter(|m| !m.deleted && m.epic_id.as_deref().is_some_and(|t| ids.contains(t))).collect();
    posts.sort_by(|a, b| msg_ms(b).cmp(&msg_ms(a)).then(b.id.cmp(&a.id)));
    let mut faces: Vec<OpenFace> = vec![];
    let mut add = |f: OpenFace| {
        if faces.len() < max && !faces.contains(&f) {
            faces.push(f);
        }
    };
    for m in &posts {
        if !person(&m.from).1.is_empty() {
            add(OpenFace::of(m));
        }
    }
    let loaded: HashSet<&str> = posts.iter().filter_map(|m| m.epic_id.as_deref()).collect();
    let mut rest: Vec<&&InboxLine> = open.iter().filter(|r| !loaded.contains(r.id.as_str()) && !r.face.is_empty()).collect();
    rest.sort_by(|a, b| b.at.cmp(&a.at));
    for r in rest {
        add(OpenFace::Person(r.face.clone()));
    }
    (open.len(), faces)
}

/// "Nada esperando você" of the empty "Pra você" in English, as the web's copy.ts: "Nothing waiting on you". The same
/// pt-BR key is the home Inbox's and the menu bar panel's "Nothing waiting for you" (i18n.rs), which stays theirs.
fn nothing_waiting(en: bool) -> &'static str {
    if en { "Nothing waiting on you" } else { "Nada esperando você" }
}

/// "N threads abertas" (web InboxList `openLabel`).
fn open_threads_label(n: usize) -> String {
    if n == 1 { i18n::tr("1 thread aberta").to_string() } else { i18n::trf("{n} threads abertas", &[("n", &n.to_string())]) }
}

/// The empty "Pra você" (web InboxList `data-inbox-empty="you"`, mock v3 "linha viva"), centred in `area`: "Nada
/// esperando você" (13 px, muted, no icon) and, with open threads, a pill (h-7 rounded-full, pl 6 pr 10, gap 8, 12 px):
/// up to three 18 px faces 5 apart, each ringed 2 in the pill's colour, and "N threads abertas". The pill rests on the
/// row accent at 70% (frame 2's hover look is the default) and takes the full accent on hover; it takes the keyboard
/// focus (Tab, then Enter or Space) with the ring. Returns the pill's rect and whether it was clicked (→ "Todas").
fn for_you_empty(ui: &mut egui::Ui, area: egui::Rect, room: &str, count: usize, faces: &[OpenFace], p: &Palette) -> (Option<egui::Rect>, bool) {
    let painter = ui.painter().clone();
    let phrase = painter.layout_no_wrap(nothing_waiting(i18n::english()).to_string(), ds::font(13.0, ds::weight::REGULAR), p.muted_fg);
    let line_h = 20.0;
    let (pill_h, gap) = (28.0, 10.0);
    let label = open_threads_label(count);
    let text = painter.layout_no_wrap(label.clone(), ds::font(12.0, ds::weight::REGULAR), p.foreground);
    let (face, step) = (18.0, 13.0);
    let faces_w = if faces.is_empty() { 0.0 } else { face + step * (faces.len() - 1) as f32 + 8.0 };
    let block_h = if count > 0 { line_h + gap + pill_h } else { line_h };
    let top = area.center().y - block_h / 2.0;
    painter.galley(pos2(area.center().x - phrase.size().x / 2.0, top + (line_h - phrase.size().y) / 2.0), phrase, p.muted_fg);
    if count == 0 {
        return (None, false);
    }
    let w = 6.0 + faces_w + text.size().x + 10.0;
    let pill = egui::Rect::from_min_size(pos2(area.center().x - w / 2.0, top + line_h + gap), vec2(w, pill_h));
    let resp = ui.interact(pill, egui::Id::new(("for_you_open_threads", room)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let aria = i18n::trf("Ver {label} em Todas", &[("label", &label)]);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &aria));
    let t = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), if ds::motion::reduce_motion() { 0.0 } else { 0.15 });
    let fill = theme::mix(p.sidebar, p.sidebar_accent, 0.7).lerp_to_gamma(p.sidebar_accent, t);
    painter.rect_filled(pill, radius::FULL, fill);
    if resp.has_focus() {
        ds::elevation::focus_ring(&painter, pill, pill_h / 2.0, ds::colors(ui.ctx()).ring);
    }
    let mut x = pill.left() + 6.0;
    for f in faces {
        let r = egui::Rect::from_min_size(pos2(x, pill.center().y - face / 2.0), Vec2::splat(face));
        painter.circle_filled(r.center(), face / 2.0 + 2.0, fill);
        match f {
            OpenFace::Person(email) => {
                avatar::paint(ui.ctx(), &painter, r, email);
            }
            OpenFace::Agent { name, .. } => {
                // AgentMark `tint`: its provider's mark on its colour, round at this size
                let (glyph, bg, fg) = theme::agent_glyph(name, p);
                painter.circle_filled(r.center(), face / 2.0, bg);
                painter.text(r.center(), egui::Align2::CENTER_CENTER, glyph, FontId::proportional(face / 2.0), fg);
            }
            OpenFace::Bot { bot, .. } => paint_bot(ui, r, room, bot, p),
        }
        x += step;
    }
    let tx = pill.left() + 6.0 + faces_w;
    painter.galley(ds::text_pos(tx, pill.center().y, &text), text, p.foreground);
    (Some(pill), resp.clicked())
}

/// When you last sent in each of `room`'s threads, from the sends it has not echoed yet (the web's
/// ComposerDrafts.sending): thread → ms.
fn sending_at(outbox: &outbox::Outbox, room: &str) -> HashMap<String, i64> {
    let mut at = HashMap::new();
    for i in outbox.items(room) {
        let t = chrono::DateTime::parse_from_rfc3339(&i.at).map_or(0, |t| t.timestamp_millis());
        let e = at.entry(i.thread.clone()).or_insert(0);
        *e = (*e).max(t);
    }
    at
}

/// What a thread's row reads of each of its lines, kept per message while its text stays the same. The sidebar builds
/// every thread's row on every frame: the code review room (27bb021889d1, ~2,000 threads, a few ~800-character reviews
/// each) parsed every line for @mentions and every last line's Markdown on each frame (41 ms frames).
#[derive(Default)]
struct Lines {
    /// The handles `mentions` matched; others start over.
    handles: Vec<String>,
    /// message id → its text, whether it @s you, its preview
    seen: HashMap<i64, (String, Option<bool>, Option<String>)>,
}

thread_local! {
    static LINES: std::cell::RefCell<Lines> = Default::default();
}

fn with_line<T>(m: &Message, handles: &[String], f: impl FnOnce(&mut Option<bool>, &mut Option<String>) -> T) -> T {
    LINES.with_borrow_mut(|l| {
        // ponytail: all or nothing past 20,000 lines (a few big rooms); an LRU if a session holds many more
        if l.handles != handles || l.seen.len() >= 20_000 {
            *l = Lines { handles: handles.to_vec(), ..Default::default() };
        }
        // ids are per room: the text decides (an edit, another room's line with the same id)
        let e = l.seen.entry(m.id).or_default();
        if e.0 != m.text {
            *e = (m.text.clone(), None, None);
        }
        f(&mut e.1, &mut e.2)
    })
}

/// `inbox::ats` of a line, once per text.
fn line_mentions(m: &Message, handles: &[String]) -> bool {
    with_line(m, handles, |at, _| {
        *at.get_or_insert_with(|| {
            #[cfg(test)]
            PARSED.with(|n| n.set(n.get() + 1));
            inbox::ats(&m.text, handles)
        })
    })
}

/// A thread's last line as its row shows it (`inbox::preview` of `display_text`), once per text.
fn line_preview(m: &Message, handles: &[String]) -> String {
    with_line(m, handles, |_, line| {
        line.get_or_insert_with(|| {
            #[cfg(test)]
            PARSED.with(|n| n.set(n.get() + 1));
            inbox::preview(&display_text(&m.text))
        })
        .clone()
    })
}

#[cfg(test)]
thread_local! {
    /// How many times `line_mentions` and `line_preview` parsed a text (the regression test of their memo).
    static PARSED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What `inbox_lines` reads besides the room: you, your handles, the threads waiting on you, the ones you are sending to.
type LinesKey = (String, Vec<String>, Vec<String>, Vec<(String, i64)>);

fn inbox_lines(room: &Room, me: &str, handles: &[String], waiting: &std::collections::HashSet<&str>, sending: &HashMap<String, i64>) -> Vec<InboxLine> {
    let unread = room.live.as_ref().map(|l| &l.unread);
    // each thread's lines in one pass: a filter of every message per thread ran every frame, threads × messages (the
    // code review room, 1,400 threads and ~3,000 lines: 20 ms of each frame)
    let mut by_thread: HashMap<&str, Vec<&Message>> = HashMap::new();
    for m in &room.messages {
        if let Some(t) = m.epic_id.as_deref() {
            by_thread.entry(t).or_default().push(m);
        }
    }
    room.epics
        .iter()
        .map(|e| {
            let msgs = by_thread.remove(e.id.as_str()).unwrap_or_default();
            let (mut wrote, mut agent_wrote, mut mentioned) = (false, false, false);
            for m in &msgs {
                let author = person(&m.from).1;
                if author == me && !m.by_agent {
                    wrote = true;
                } else if author == me && m.by_agent {
                    agent_wrote = true;
                } else if line_mentions(m, handles) {
                    mentioned = true;
                }
            }
            // the room open read every message of the thread (web #962, state `forYou`): an older line of yours, your
            // agent's or a mention of you is only there, the room holding just the newest few of a thread not open
            let told = room.live.as_ref().and_then(|l| l.for_you.get(&e.id)).map(Vec::as_slice).unwrap_or_default();
            let said = |why: &str| told.iter().any(|t| t == why);
            (wrote, mentioned, agent_wrote) = (wrote || said("wrote"), mentioned || said("mentioned"), agent_wrote || said("agent"));
            // a thread whose notifications you dismissed is not unread (web inbox.ts `isUnread`: !dismissed): no bold
            // title and no place on top
            let is_unread = !room.dismissed(&e.id) && unread.is_some_and(|u| u.contains(&e.id));
            let done = e.archived || e.status == "done" || e.status == "dismissed";
            let need = waiting.contains(e.id.as_str());
            let last = msgs.last().map(|m| {
                let author = person(&m.from);
                let who = if author.1 == me && !m.by_agent {
                    LastWho::You
                } else if m.by_agent {
                    LastWho::Name(m.from_agent.clone().filter(|a| !a.is_empty()).unwrap_or_else(|| "agent".into()))
                } else {
                    LastWho::Name(author.0)
                };
                (who, line_preview(m, handles))
            });
            let total = e.tasks.len();
            let tasks = (e.tasks.iter().filter(|t| t.done).count(), total);
            InboxLine {
                id: e.id.clone(),
                title: e.title.clone(),
                // whose face the row shows: its owner, else whoever wrote first in it
                face: e.owner.as_deref().map(|o| person(o).1).or_else(|| msgs.first().map(|m| person(&m.from).1)).unwrap_or_default(),
                status: e.status.clone(),
                done,
                need,
                // a mention I already read no longer shows its @ (web inbox.ts mentionedNow: mentioned, the state's
                // forYou too, while the thread is unread)
                mention: mentioned && is_unread,
                unread: is_unread,
                for_you: !done && !room.dismissed(&e.id) && (wrote || mentioned || agent_wrote || need),
                at: row_at(msgs.last().map(|m| msg_ms(m)), e.last, e.created, sending.get(&e.id).copied()),
                unloaded: if last.is_some() { 0 } else { room.live.as_ref().and_then(|l| l.counts.get(&e.id).copied()).unwrap_or(0) },
                needs_you: 0,
                last,
                tasks,
            }
        })
        .collect()
}

/// The one signal at the end of an inbox row's second line (inbox.ts `InboxSignal`).
#[derive(Clone, Copy, PartialEq)]
enum Signal {
    None,
    /// Something waits on you: an amber dot.
    Need,
    /// An unread @ of you: the red "@" badge.
    Mention,
    /// Unread: the red count badge. Unread without a number (only an agent wrote) is no signal: the row's title is bold,
    /// as the web (waits/badge.ts: a red number, bold, or nothing).
    Unread(u64),
}

/// A thread row's tasks under its time (Rafael, 2026-12-07: in place of the web's progress bar).
#[derive(Clone, Debug, PartialEq)]
enum Count {
    None,
    /// "3/7", small and muted.
    Text(String),
    /// Every task done on an open thread: "7/7" in the success green, a click (row_count_rect) marks it done.
    Complete(String),
}

/// What a thread row shows under its time: nothing without tasks; "done/total"; a ✓ once all are done on a thread
/// still open (a done thread keeps its "7/7": it has nothing left to mark).
fn row_count(e: &InboxLine) -> Count {
    let (done, total) = e.tasks;
    if total == 0 {
        Count::None
    } else if done >= total && !e.done {
        Count::Complete(format!("{done}/{total}"))
    } else {
        Count::Text(format!("{done}/{total}"))
    }
}

/// What an inbox row (web room-sidebar/InboxRow.svelte) shows.
struct Item<'a> {
    title: &'a str,
    time: Option<String>,
    strong: bool,
    muted: bool,
    /// A done thread: the ✓ on the last line, and the face at 45% (`DONE_FACE_OPACITY`).
    done: bool,
    /// The last line: who (None: the other person of a DM, the text alone) and its text.
    preview: Option<(Option<&'a LastWho>, &'a str)>,
    signal: Signal,
    /// Under the time, at the end of the last line: the tasks ("3/7") or, all done, the ✓ that marks the thread done.
    count: Count,
    selected: bool,
    /// The row has a hover action (a thread's ✓ / reopen): under the pointer its time gives way to it.
    action: bool,
    /// A DM whose notifications are quiet (mute.rs): the crossed-out bell after its name (and `muted`).
    quiet: bool,
}

/// A done thread's face in its inbox row (web InboxRow.svelte `opacity-45`).
const DONE_FACE_OPACITY: f32 = 0.45;

/// A filter pill's height (web FilterChip `h-[26px]`, its desktop size; 36 with a 44 hit area is the phone's, max-md).
pub(crate) const PILL_H: f32 = 26.0;
/// A filter pill's label and number: web FilterChip `text-[11px] leading-none` (the DS `text-2xs`).
fn pill_font() -> egui::FontId {
    ds::font(ds::text::XS2.size, ds::weight::REGULAR)
}
/// A filter pill's padding either side (web `px-2`), inside its 1 px border.
const PILL_PX: f32 = 8.0;

/// One of a sidebar's filter pills (web FilterChip, list-pills/ListPills): a pill `h` high from `at` (`PILL_H`), its
/// label at 11 px with 8 either side, and its number after it (Não lidas, Esperando você; none or 0: no number), muted
/// (80% on the chosen one); the chosen one inverted (foreground fill), the others muted, accent on hover. The Inbox's
/// pills and a room's (`list_pills`) draw with it. It was 28 high at 13 px (desktop#392), wider than the web's: the
/// Inbox's five pills ran past the sidebar's edge (Pamela, deco.chat df22340d m5114).
pub(crate) fn filter_chip(ui: &mut egui::Ui, at: egui::Pos2, h: f32, label: &str, count: Option<usize>, on: bool, id: egui::Id, p: &Palette) -> egui::Response {
    let font = pill_font();
    let cell = egui::Rect::from_min_size(at, vec2(filter_chip_w(ui, label, count), h));
    let resp = ui.interact(cell, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let (fill, ink) = if on {
        (p.foreground, p.background)
    } else if resp.hovered() {
        (p.accent, p.foreground)
    } else {
        (p.muted, p.foreground)
    };
    ui.painter().rect(cell, h / 2.0, fill, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    let g = ui.painter().layout_no_wrap(label.to_string(), font.clone(), ink);
    let x = cell.left() + 1.0 + PILL_PX;
    let lw = g.size().x;
    ui.painter().galley(ds::text_pos(x, cell.center().y, &g), g, ink);
    if let Some(n) = count.filter(|n| *n > 0) {
        // ml-1 tabular-nums; muted on the others, 80% on the chosen one
        let ink = if on { ink.gamma_multiply(0.8) } else { p.muted_fg };
        let g = ds::tabular(ui.painter(), n.to_string(), font, ink);
        ui.painter().galley(ds::text_pos(x + lw + 4.0, cell.center().y, &g), g, ink);
    }
    resp
}

/// A filter pill's width: its border, its label, its number (ml-1) and 8 either side.
fn filter_chip_w(ui: &egui::Ui, label: &str, count: Option<usize>) -> f32 {
    let font = pill_font();
    let n = count.filter(|n| *n > 0).map_or(0.0, |n| 4.0 + ds::tabular(ui.painter(), n.to_string(), font.clone(), Color32::WHITE).size().x);
    ui.painter().layout_no_wrap(label.to_string(), font, Color32::WHITE).size().x + n + 2.0 * (PILL_PX + 1.0)
}

/// One pill of `list_pills`: its key (the probes' `filter_{key}`), label, tooltip and number.
pub(crate) struct Pill<'a> {
    pub key: &'a str,
    pub label: &'a str,
    pub tip: &'a str,
    pub count: Option<usize>,
}

/// The row of pills under a list's top bar (web list-pills/ListPills, version B): `filter_chip`s 4 apart from `row`'s
/// left, each as wide as its label and its number, never squeezed: the row scrolls sideways when it does not fit, with
/// no scrollbar (a trackpad's swipe, or a mouse's wheel: the row has one direction). Where pills go on past an edge,
/// that edge fades into the sidebar over `PILL_FADE`, so no pill ends in a hard cut (Pamela, deco.chat df22340d
/// m5114). Answers the pill clicked (never the chosen one).
/// The pills are `PILL_H` high at `row`'s top; the scroll and its clip reach `PILL_ROW_AIR` past it above and below, so
/// a pill's border and its anti-aliased edge are never cut. They were (Pamela, deco.chat df22340d m5120): the pills went
/// in a `ui.horizontal`, an `interact_size.y` (18) high frame centred in the 26 px row, 4 below its top, and egui moves
/// a taller item down to that frame's top (layout.rs `next_frame_ignore_wrap`): each pill sat 4 px low and the row's
/// clip, exactly `PILL_H`, cut its bottom.
pub(crate) fn list_pills(ui: &mut egui::Ui, row: egui::Rect, pills: &[Pill<'_>], chosen: &str, salt: &str, hits: &mut HashMap<String, egui::Rect>, p: &Palette) -> Option<usize> {
    let mut hit = None;
    let row = egui::Rect::from_min_size(row.min, vec2(row.width(), PILL_H)).expand2(vec2(0.0, PILL_ROW_AIR));
    let mut pui = ui.new_child(egui::UiBuilder::new().id_salt(("list_pills", salt)).max_rect(row).layout(Layout::left_to_right(Align::Center)));
    pui.set_clip_rect(row.intersect(ui.clip_rect()));
    // a mouse's vertical wheel scrolls the row too (it only scrolls sideways), as long as it has somewhere to go
    pui.style_mut().always_scroll_the_only_direction = true;
    let out = egui::ScrollArea::horizontal()
        .id_salt(("list_pills_scroll", salt))
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .auto_shrink(false)
        .show(&mut pui, |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            // the row's own height, not `ui.horizontal`'s 18: the pills sit centred in it, `PILL_ROW_AIR` from each edge
            ui.allocate_ui_with_layout(vec2(ui.available_width(), row.height()), Layout::left_to_right(Align::Center), |ui| {
                for (i, pill) in pills.iter().enumerate() {
                    let (cell, _) = ui.allocate_exact_size(vec2(filter_chip_w(ui, pill.label, pill.count), PILL_H), Sense::hover());
                    let on = pill.key == chosen;
                    let resp = filter_chip(ui, cell.min, PILL_H, pill.label, pill.count, on, egui::Id::new(("list_pill", salt, pill.key)), p).ds_tooltip(pill.tip);
                    hits.insert(format!("filter_{}", pill.key), resp.rect.intersect(row)); // probes: filter_you, filter_unread, filter_pins…
                    if on && ui.ctx().data(|d| d.get_temp::<String>(egui::Id::new(("list_pill_seen", salt)))).as_deref() != Some(pill.key) {
                        // the chosen pill scrolls into view when it changes (a stored pick past the row's edge)
                        resp.scroll_to_me(None);
                        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new(("list_pill_seen", salt)), pill.key.to_string()));
                    }
                    if resp.clicked() && !on {
                        hit = Some(i);
                    }
                }
            });
        });
    // the fades: over the pills, in the sidebar's own colour, on each side that has more pills past it
    let (x, seen, whole) = (out.state.offset.x, out.inner_rect.width(), out.content_size.x);
    let painter = ui.painter().with_clip_rect(row.intersect(ui.clip_rect()));
    if x > 0.5 {
        let r = egui::Rect::from_min_max(row.left_top(), pos2(row.left() + PILL_FADE, row.bottom()));
        fade_left(&painter, r, p.sidebar);
    }
    if x + seen < whole - 0.5 {
        let r = egui::Rect::from_min_max(pos2(row.right() - PILL_FADE, row.top()), row.right_bottom());
        fade_right(&painter, r, p.sidebar);
    }
    hit
}

/// How wide the pill row's fade is at an edge with more pills past it.
const PILL_FADE: f32 = 24.0;
/// The room the pill row's scroll and clip keep above and below its pills (within the 8 px gap either side of it).
const PILL_ROW_AIR: f32 = 3.0;

/// `fade_right` the other way: from `ink` at the left to clear.
fn fade_left(painter: &egui::Painter, rect: egui::Rect, ink: Color32) {
    let mut mesh = egui::Mesh::default();
    let clear = Color32::from_rgba_unmultiplied(ink.r(), ink.g(), ink.b(), 0);
    mesh.colored_vertex(rect.left_top(), ink);
    mesh.colored_vertex(rect.right_top(), clear);
    mesh.colored_vertex(rect.right_bottom(), clear);
    mesh.colored_vertex(rect.left_bottom(), ink);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(mesh);
}

/// InboxRow: `px-3 py-2.5 gap-2.5`, a 32 px face (`face` paints it), the title (14/20, 500; 600 when strong) and its
/// time (12), the last line (14, muted, "Name:" and "✓✓ Você:" at 500 in the same muted ink, as WhatsApp), the signal at its end
/// and an optional 2 px bar. 14 px where the web has 13/12 (Rafael, desktop's call: the web's read small here). The highlight sits inset 4 × 2, rounded-lg (selected `sidebar-accent`, hover at 70%).
fn inbox_item(ui: &mut egui::Ui, it: &Item, face: impl FnOnce(&place::RowFace), p: &Palette) -> egui::Response {
    inbox_item_at(ui, it, "", face, p)
}

fn inbox_item_at(ui: &mut egui::Ui, it: &Item, place: &str, face: impl FnOnce(&place::RowFace), p: &Palette) -> egui::Response {
    let w = ui.available_width();
    // 14 px text (Rafael: the web's 13/12 read small here): two 20 pt lines 2 apart, py 10; the bar 6 under
    let h = 62.0;
    let (row, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    ds::name(&resp, &it.title);
    // the pointer on the row or on its hover action (drawn over it after, so the row itself is no longer hovered)
    let hovered = resp.hovered() || (it.action && ui.rect_contains_pointer(row));
    // the row's own fill, which the rings of its face take too
    let bg = if it.selected { p.sidebar_accent } else if hovered { theme::mix(p.sidebar, p.sidebar_accent, 0.7) } else { p.sidebar };
    if it.selected || hovered {
        ui.painter().rect_filled(row.shrink2(vec2(4.0, 2.0)), radius::LG, bg);
    }
    let (x0, x1, top) = (row.left() + 12.0, row.right() - 12.0, row.top() + 10.0);
    // the parity check's regions (bench/parity.checks.ts): the row (web [data-inbox-row]), its face, time, title, preview
    parity::mark(ui, "sidebar.row", row);
    parity::mark(ui, "sidebar.row.face", egui::Rect::from_min_size(pos2(x0, top), Vec2::splat(32.0)));
    // a done thread: the face of whoever opened it at 45% (web `opacity-45`, room f94aedb83899); only the face
    let mut face_painter = ui.painter().clone();
    if it.done {
        face_painter.multiply_opacity(DONE_FACE_OPACITY);
    }
    face(&place::RowFace { painter: &face_painter, solid: ui.painter(), rect: egui::Rect::from_min_size(pos2(x0, top), Vec2::splat(32.0)), bg });
    let tx = x0 + 42.0;
    // the title line: h-5, the time at its end
    let mut tend = x1;
    if let Some(time) = &it.time {
        let t = ds::tabular(ui.painter(), time.clone(), ds::meta(), if it.strong { p.foreground } else { p.muted_fg });
        tend = x1 - t.size().x - 6.0;
        let at = pos2(x1 - t.size().x, top + 10.0 - t.size().y / 2.0);
        parity::mark(ui, "sidebar.row.time", egui::Rect::from_min_size(at, t.size()));
        ui.painter().galley(at, t, p.foreground);
    }
    let ink = if it.muted { p.muted_fg } else { p.foreground };
    let font = ds::body(if it.strong { ds::weight::BOLD } else { ds::weight::MEDIUM });
    let mut job = egui::text::LayoutJob::simple_singleline(it.title.to_string(), font, ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width(tend - tx - if it.quiet { 18.0 } else { 0.0 });
    let g = ui.painter().layout_job(job);
    parity::mark(ui, "sidebar.row.title", egui::Rect::from_min_size(pos2(tx, top + 10.0 - g.size().y / 2.0), g.size()));
    let title_end = tx + g.size().x;
    ui.painter().galley(pos2(tx, top + 10.0 - g.size().y / 2.0), g, ink);
    if it.quiet {
        icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(title_end + 10.0, top + 10.0), Vec2::splat(12.0)), Icon::BellOff, 12.0, p.muted_fg);
    }
    // the preview line: 20 pt, the signal at its end
    let cy = top + 22.0 + 10.0;
    let mut pend = x1;
    // the count under the time; on the row's hover its action's ✓ takes the count's place (inbox_row draws it, the time
    // stays)
    let check = it.action && hovered;
    match &it.count {
        Count::None => {}
        Count::Text(t) | Count::Complete(t) if !check => {
            let ink = if matches!(it.count, Count::Complete(_)) { p.success } else { p.muted_fg };
            let r = row_count_rect(ui.painter(), row, t);
            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, t, ds::meta(), ink);
            pend = r.left() - 6.0;
        }
        Count::Text(_) | Count::Complete(_) => {}
    }
    if check {
        pend = row_check_rect(ui.painter(), row, &it.count).left() - 6.0;
    }
    let badge = |painter: &egui::Painter, right: f32, text: String| {
        let w = ds::badge::measure(painter, &text, ds::badge::SIZE);
        ds::badge::paint(painter, pos2(right - w / 2.0, cy), &text, ds::badge::SIZE, None, p).left() - 6.0
    };
    match it.signal {
        Signal::None => {}
        Signal::Need => {
            ui.painter().circle_filled(pos2(pend - 4.0, cy), 4.0, p.warning);
            pend -= 14.0;
        }
        Signal::Mention => pend = badge(ui.painter(), pend, "@".into()),
        Signal::Unread(n) => pend = badge(ui.painter(), pend, ds::badge::label(n)),
    }
    if it.done {
        let g = ui.painter().layout_no_wrap("✓".into(), ds::body(ds::weight::REGULAR), p.muted_fg);
        pend -= g.size().x;
        ui.painter().galley(pos2(pend, cy - g.size().y / 2.0), g, p.muted_fg);
        pend -= 6.0;
    }
    if let Some((who, text)) = &it.preview {
        let mut job = egui::text::LayoutJob::default();
        let small = ds::body(ds::weight::REGULAR);
        let fmt = |f: FontId, c: Color32| egui::TextFormat::simple(f, c);
        let mut px = tx;
        if !place.is_empty() {
            // Keep the room visible before a speaker, draft pencil or receipt.
            // An empty thread has no speaker or message competing for space.
            let share = if who.is_none() && text.is_empty() { 1.0 } else { 0.55 };
            let limit = ((pend - tx) * share).max(0.0);
            let mut prefix = egui::text::LayoutJob::default();
            prefix.append(&format!("{place} · "), 0.0, fmt(ds::body(ds::weight::MEDIUM), p.muted_fg));
            prefix.wrap = egui::text::TextWrapping::truncate_at_width(limit);
            let label = ui.painter().layout_job(prefix);
            px += label.size().x;
            ui.painter().galley(pos2(tx, cy - label.size().y / 2.0), label, p.muted_fg);
        }
        match who {
            Some(LastWho::You) => {
                // ✓✓ as WhatsApp draws it (Rafael): the two ticks almost on top of each other, then "Você:"
                icons::paint(ui.painter(), egui::Rect::from_min_size(pos2(px, cy - 8.0), Vec2::splat(16.0)), Icon::CheckCheck, 16.0, p.muted_fg);
                px += 20.0;
                job.append(&format!("{}: ", i18n::tr("Você")), 0.0, fmt(ds::body(ds::weight::MEDIUM), p.muted_fg));
            }
            // the author as WhatsApp's (Rafael, 2026-12-09): the preview's muted ink, a step heavier, never the title's
            Some(LastWho::Name(n)) => job.append(&format!("{n}: "), 0.0, fmt(ds::body(ds::weight::MEDIUM), p.muted_fg)),
            Some(LastWho::Draft) => {
                icons::paint(ui.painter(), egui::Rect::from_min_size(pos2(px, cy - 6.0), Vec2::splat(12.0)), Icon::Pencil, 12.0, p.warning);
                px += 16.0;
                job.append(&format!("{}: ", i18n::tr("Rascunho")), 0.0, fmt(ds::body(ds::weight::MEDIUM), p.warning));
            }
            Some(LastWho::Reason(r)) => job.append(r, 0.0, fmt(ds::body(ds::weight::MEDIUM), p.foreground.gamma_multiply(0.8))),
            None => {}
        }
        // one plain line, no Markdown marks (web dmInbox's plainWaitText): a broadcast's line starts "**Comunicado: …**"
        job.append(&inbox::preview(text).split_whitespace().collect::<Vec<_>>().join(" "), 0.0, fmt(small, p.muted_fg));
        job.wrap = egui::text::TextWrapping::truncate_at_width(pend - px);
        let g = ui.painter().layout_job(job);
        parity::mark(ui, "sidebar.row.preview", egui::Rect::from_min_size(pos2(tx, cy - g.size().y / 2.0), g.size() + vec2(px - tx, 0.0)));
        ui.painter().galley(pos2(px, cy - g.size().y / 2.0), g, p.muted_fg);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// What a click on a thread's row asks for.
#[derive(Clone, Debug, PartialEq)]
enum RowHit {
    None,
    /// The row: open its thread.
    Open(String),
    /// The row's hover action: the thread to this status (`epic.status`, as the status pill and the web's thread menu).
    Status(String, RowAction),
}

/// The hover action of a thread's row (web ThreadMenu.svelte's status item, `threadMenuStatus`): an open thread is
/// marked done; a done one (status done or dismissed) opens again as "doing". None for an archived thread: it is in Done
/// by being archived, and a status does not bring it back.
fn row_action(e: &InboxLine) -> Option<RowAction> {
    status_action(e.done, &e.status)
}

/// The same for the open thread (its title's menu): done as the row says it (archived, or status done or dismissed).
fn epic_action(e: &Epic) -> Option<RowAction> {
    status_action(e.archived || matches!(e.status.as_str(), "done" | "dismissed"), &e.status)
}

fn status_action(done: bool, status: &str) -> Option<RowAction> {
    if !done {
        Some(RowAction::Done)
    } else if matches!(status, "done" | "dismissed") {
        Some(RowAction::Reopen)
    } else {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum RowAction {
    Done,
    Reopen,
}

impl RowAction {
    /// The status it sets, its icon, its tooltip and the notice after it (the web's copy).
    fn status(self) -> &'static str {
        match self {
            RowAction::Done => "done",
            RowAction::Reopen => "doing",
        }
    }
    fn icon(self) -> Icon {
        match self {
            RowAction::Done => Icon::CircleCheck,
            RowAction::Reopen => Icon::Refresh,
        }
    }
    fn label(self) -> &'static str {
        match self {
            RowAction::Done => "Marcar como done",
            RowAction::Reopen => "Reabrir thread",
        }
    }
    /// Its item in the thread's menu (ThreadMenu.svelte: "Marcar como feita", the row's tooltip says "done").
    fn menu_label(self) -> &'static str {
        match self {
            RowAction::Done => "Marcar como feita",
            RowAction::Reopen => "Reabrir thread",
        }
    }
    fn notice(self) -> &'static str {
        match self {
            RowAction::Done => "Thread marcada como feita",
            RowAction::Reopen => "Thread reaberta",
        }
    }
    /// The notice when the room refuses it (web threadActions.ts toggleThreadDone).
    pub(crate) fn refused(self) -> &'static str {
        match self {
            RowAction::Done => "Não deu para marcar como feita.",
            RowAction::Reopen => "Não deu para reabrir a thread.",
        }
    }
}

/// Where a row's task count sits: its text right-aligned at the end of the last line, under the time (the hit rect of
/// the green "7/7").
fn row_count_rect(painter: &egui::Painter, row: egui::Rect, text: &str) -> egui::Rect {
    let size = painter.layout_no_wrap(text.to_string(), ds::meta(), Color32::PLACEHOLDER).size();
    egui::Rect::from_min_size(pos2(row.right() - 12.0 - size.x, row.top() + 42.0 - size.y / 2.0), size)
}

/// A row's hover ✓: all tasks done, the green of its "7/7" (Rafael), pointer on it or not; else muted, foreground under
/// the pointer.
fn row_check_ink(complete: bool, pointed: bool, p: &Palette) -> Color32 {
    match (complete, pointed) {
        (true, _) => p.success,
        (false, true) => p.foreground,
        (false, false) => p.muted_fg,
    }
}

/// Where a row's ✓ sits, always the same spot: the count's place at the end of the last line, under the time (a 20 pt
/// square right-aligned there, spanning the count's text when it is wider). Also the green "7/7"'s click target.
fn row_check_rect(painter: &egui::Painter, row: egui::Rect, count: &Count) -> egui::Rect {
    let square = egui::Rect::from_center_size(pos2(row.right() - 12.0 - 10.0, row.top() + 42.0), Vec2::splat(20.0));
    match count {
        Count::None => square,
        Count::Text(t) | Count::Complete(t) => square.union(row_count_rect(painter, row, t)),
    }
}

/// The one signal at the end of a thread's row (web waits/badge.ts `stateBadge` with `level`, decocms/chat#1545): an
/// unread @ of you (an m wait) is the red "@" in the count's badge, in place of the number; else the red number (/api/me
/// counts for the thread, 1 per conversation unread for you), at every level: a row never hides a number its room's
/// tile counts. At Nada (mute.rs, this device's) nothing, as its tile. Without either, the amber dot of what waits on
/// you (`row_signal`). News that is not for you has no mark: its title is bold (`inbox_row`).
pub(crate) fn state_badge(mention: bool, count: u64, level: mute::Level) -> Signal {
    if level == mute::Level::Nothing {
        Signal::None
    } else if mention {
        Signal::Mention
    } else if count > 0 {
        Signal::Unread(count)
    } else {
        Signal::None
    }
}

/// A room thread's row: `state_badge`, else the amber dot of what waits on you. A done thread: none.
fn row_signal(e: &InboxLine, level: mute::Level) -> Signal {
    if e.done {
        return Signal::None;
    }
    match state_badge(e.mention, e.needs_you.into(), level) {
        Signal::None if e.need && level != mute::Level::Nothing => Signal::Need,
        signal => signal,
    }
}

/// A room's or a DM's row by who wrote since you last looked (/api/me): the signal at its end and whether its title is
/// bold. People: their new messages' red number. Only agents: bold, with no mark (web waits/badge.ts).
/// A conversation row's mark (DM, group, and the Inbox's pinned "chat", web ConversationRow): its @ or ask of you,
/// else its unread number; the open one is being read (`here`: none).
pub(crate) fn conversation_signal(waits_here: &[&api::Wait], r: Option<&RoomRef>, here: bool) -> (Signal, bool) {
    // bold is the row's unread (live::row_unread, web roomRows, decocms/chat#1517): a wait alone is only its mark
    let strong = r.is_some_and(|r| live::row_unread(r, here));
    if waits_here.iter().any(|w| w.r#ref.starts_with('m')) {
        (Signal::Mention, strong)
    } else if !waits_here.is_empty() {
        (Signal::Need, strong)
    } else {
        (r.filter(|_| !here).map_or(Signal::None, |r| news_signal(r).0), strong)
    }
}

fn news_signal(r: &RoomRef) -> (Signal, bool) {
    match r.unread.as_deref() {
        Some("human") => (Signal::Unread(r.new_messages.max(1)), true),
        Some(_) => (Signal::None, true),
        None => (Signal::None, false),
    }
}

/// A thread's row in the room's inbox. Its tooltip (the title, then the keys of `digit`, its place among the first
/// rows, which show on its face while the pointer is on it: digits.rs) waits 400 ms. On hover its task count (or, without one,
/// that spot) gives way to ✓ (mark done) or, in Done, to reopen; a click there does not open the thread.
fn inbox_row(ui: &mut egui::Ui, e: &InboxLine, room: (&str, &str, Option<u64>), selected: bool, digit: Option<usize>, level: mute::Level, hits: &mut HashMap<String, egui::Rect>, p: &Palette) -> (RowHit, egui::Response) {
    let strong = e.bold() && !selected;
    let count = row_count(e);
    let signal = row_signal(e, level);
    // none of its lines loaded: how many it has, as the web says it (inbox.ts `unloaded`)
    let replies = match e.unloaded {
        0 => String::new(),
        1 => i18n::tr("1 resposta").to_string(),
        n => i18n::trf("{n} respostas", &[("n", &n.to_string())]),
    };
    let it = Item {
        title: &e.title,
        time: (e.at > 0).then(|| inbox::since(e.at as f64, live_ui::now_ms() as f64)),
        strong,
        muted: e.done,
        done: e.done,
        preview: e.last.as_ref().map(|(w, t)| (Some(w), t.as_str())).or((!replies.is_empty()).then_some((None, replies.as_str()))),
        signal,
        count: count.clone(),
        selected,
        action: row_action(e).is_some(),
        quiet: false,
    };
    let resp = inbox_item(ui, &it, |f| place::paint_row_icon(f, room, &e.face), p);
    hits.entry("epic_row".into()).or_insert(resp.rect);
    hits.insert(format!("epic_row_{}", e.id), resp.rect); // each row by its thread (probe steps: rclick:epic_row_<id>)
    let row = resp.rect;
    // the ✓ always in the count's place, under the time (the time stays): on the row's hover, in place of "3/7" (muted)
    // or of the green "7/7" (green); also on a thread without tasks. The green "7/7" takes the click at rest too. A
    // click marks the thread done (in Done: reopens it) and stays off the row.
    let complete = matches!(count, Count::Complete(_));
    let pointed = ui.rect_contains_pointer(row);
    if let Some(n) = digit.filter(|_| pointed) {
        let face = egui::Rect::from_min_size(row.min + vec2(12.0, 10.0), Vec2::splat(32.0));
        hits.insert("epic_row_digit".into(), digits::paint_hint(ui.painter(), face, n, p));
    }
    if let Some(action) = row_action(e).filter(|_| pointed || complete) {
        let b = row_check_rect(ui.painter(), row, &count);
        let br = ui
            .interact(b, egui::Id::new(("epic_row_action", &e.id)), Sense::click())
            // the open thread's: its keys too in gray (⌘⇧E acts on the open thread only; Gui, msg 8844)
            .ds_tip(Tip::new(i18n::tr(action.label())).side(Side::Bottom, 0.0).keys(if selected { thread_menu::done_key_list().to_vec() } else { vec![] }))
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if pointed {
            let tick = egui::Rect::from_center_size(pos2(b.right() - 10.0, b.center().y), Vec2::splat(20.0));
            if br.hovered() && !complete {
                ui.painter().rect_filled(tick, radius::SM, p.background);
            }
            icons::paint(ui.painter(), tick, action.icon(), 16.0, row_check_ink(complete, br.hovered(), p));
        }
        hits.entry(if complete { "epic_row_check" } else { "epic_row_action" }.into()).or_insert(b);
        if br.clicked() {
            return (RowHit::Status(e.id.clone(), action), resp);
        }
    }
    let mut tip = Tip::new(&e.title).side(Side::Right, 6.0).max_width(256.0).delay(400);
    if let Some(n) = digit {
        tip = tip.note(digits::tip(n));
    }
    let resp = resp.ds_tip(tip);
    (if resp.clicked() { RowHit::Open(e.id.clone()) } else { RowHit::None }, resp)
}

/// The web's shortAgo (room-sidebar/inbox.ts): agora, 5 min, 2 h, ontem, 3 d; seconds or ms.
fn short_ago(ts: i64, now: i64) -> String {
    let ms = if ts < 1_000_000_000_000 { ts * 1000 } else { ts };
    let min = ((now - ms) as f64 / 60000.0).round().max(0.0) as i64;
    match min {
        ..1 => i18n::tr("agora").into(),
        1..60 => format!("{min} min"),
        60..1440 => format!("{} h", (min as f64 / 60.0).round()),
        1440..2880 => i18n::tr("ontem").into(),
        _ => format!("{} d", (min as f64 / 1440.0).round()),
    }
}

/// (name, email) of a `from` ("Name <email>" or a bare email): the room's name for them, else the email's local part,
/// as the web's roomName.
fn person(from: &str) -> (String, String) {
    if from == "@vibe" {
        return (crate::api::CHAT_NAME.into(), from.into());
    }
    let (n, e) = split_from(from);
    if e.is_empty() { (n.split('@').next().unwrap_or(n).to_string(), n.to_string()) } else { (n.to_string(), e.to_string()) }
}

/// Whether `email` is in the room now (`members` rows are "email @handle").
fn is_member(members: &[String], email: &str) -> bool {
    members.iter().any(|m| m.split(' ').next() == Some(email))
}

/// An agent's @name family from its model or client (read_room has no agent_name): "claude", "codex", …
fn agent_base(via: &str) -> &'static str {
    match theme::agent_mark(via) {
        "◎" => "codex",
        "✦" => "gemini",
        "▲" => "cursor",
        "◉" => "copilot",
        "▣" => "opencode",
        _ => "claude",
    }
}

/// The agent's 40 px tile with the person it speaks for at its corner (20 px, ringed in the background colour). Its own
/// picture (`picture`, a path under the server: api::agent_picture) in the tile's place when it has one (web Message
/// Avatar kind "agent" `picture`); its kind's mark until it loads or without one.
fn agent_tile(ui: &mut egui::Ui, via: &str, email: &str, picture: Option<&str>, p: &Palette) -> egui::Rect {
    use ds::avatar::{Shape, Size};
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(Size::Base.side()), Sense::hover());
    let r = ds::avatar::radius(Shape::Square, Size::Base);
    if !picture.is_some_and(|pic| avatar::paint_picture(ui.ctx(), ui.painter(), rect, pic, r)) {
        let (glyph, bg, fg) = theme::agent_glyph(via, p);
        ui.painter().rect_filled(rect, r, bg);
        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, glyph, FontId::proportional(18.0), fg);
    }
    let c = rect.right_bottom() + vec2(-4.0, -4.0);
    ui.painter().circle_filled(c, 12.0, p.background);
    avatar::paint(ui.ctx(), ui.painter(), egui::Rect::from_center_size(c, Vec2::splat(20.0)), email);
    rect
}

/// A webhook's or a channel bot's face (web HookAvatar.svelte, `size-10 rounded-lg`): its picture under the room, else
/// the one default tile (⚡ on the primary colour). A system, not a person's agent: no person in the corner.
fn bot_tile(ui: &mut egui::Ui, room: &str, bot: &api::Bot, size: f32, p: &Palette) -> egui::Rect {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint_bot(ui, rect, room, bot, p);
    rect
}

fn paint_bot(ui: &egui::Ui, rect: egui::Rect, room: &str, bot: &api::Bot, p: &Palette) {
    let r = if rect.width() >= 40.0 { 8.0 } else { 4.0 };
    let pic = bot.picture.as_ref().is_some_and(|pic| avatar::paint_picture(ui.ctx(), ui.painter(), rect, &format!("/api/books/{room}/{pic}"), r));
    if !pic {
        ui.painter().rect_filled(rect, r, p.primary);
        icons::paint(ui.painter(), egui::Rect::from_center_size(rect.center(), Vec2::splat(rect.width() / 2.0)), Icon::Zap, rect.width() / 2.0, p.primary_fg);
    }
}

/// The tag next to a bot's name (web BotTag.svelte): "BOT", semibold 10 px in the background colour on a purple pill;
/// its tooltip says what it means.
fn bot_tag(ui: &mut egui::Ui, p: &Palette) {
    let g = ui.painter().layout_no_wrap("BOT".into(), semibold(10.0), p.background);
    let (rect, r) = ui.allocate_exact_size(vec2(g.size().x + 12.0, 14.0), Sense::hover());
    ui.painter().rect_filled(rect, rect.height() / 2.0, p.purple_text);
    ui.painter().galley(pos2(rect.left() + 6.0, rect.center().y - g.size().y / 2.0), g, p.background);
    r.ds_tooltip(i18n::tr("Mensagem enviada por um bot"));
}

fn local_time(at: &str) -> Option<DateTime<Local>> {
    DateTime::parse_from_rfc3339(at).ok().map(|t| t.with_timezone(&Local))
}

/// The web's IconButton as the room bar and composer use it (`size="icon"` 32, `text-muted-foreground`): a circle,
/// hover `accent` with the glyph in `foreground`, the label as tooltip and accessible name.
fn icon_button(ui: &mut egui::Ui, icon: Icon, p: &Palette, tip: &str) -> egui::Response {
    ui.add(ds::button::Button::icon(icon, tip).size(ds::button::Size::Icon).color(p.muted_fg).hover(p.accent, p.foreground))
}

/// The side panel header's IconButtons (web SidePanelHeader: ⌄, +, expand; `size="icon"`, `<Icon size={18}>`, the
/// tooltip below): the bar's button with the web's 18 px glyph.
fn header_icon_button(ui: &mut egui::Ui, icon: Icon, p: &Palette, tip: &str) -> egui::Response {
    ui.add(
        ds::button::Button::icon(icon, tip)
            .size(ds::button::Size::Icon)
            .glyph(18.0)
            .tooltip_side(Side::Bottom, 0.0)
            .color(p.muted_fg)
            .hover(p.accent, p.foreground),
    )
}

/// The top bar's ◧ while the threads' box is closed (open, it is in the box's first row): the bar's IconButton (32,
/// ghost), quiet until hovered; the tooltip names what it does and its keys (⌘\).
fn sidebar_toggle(ui: &mut egui::Ui, tip: bool, p: &Palette) -> egui::Response {
    let label = i18n::tr("Mostrar threads");
    let button = ds::button::Button::icon(Icon::LayoutLeft, label).size(ds::button::Size::Icon).color(p.muted_fg).hover(p.accent, p.foreground);
    ui.add(if tip { button.tip(Tip::new(label).keys(sidebar_keys())) } else { button.no_tip() })
}

/// The top bar's › between two places (chevron-right 14, subtle), and the room it takes with the gap after it.
const CHEVRON_W: f32 = 14.0 + 4.0;

fn chevron(ui: &mut egui::Ui, p: &Palette) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
    icons::paint(ui.painter(), r, Icon::ChevronRight, 14.0, p.subtle_fg);
}

/// The top bar's ← and → after ◧: their width with the bar's gaps.
const HISTORY_W: f32 = 2.0 * (32.0 + 4.0);

/// The top bar's ← (`back`) or →: the bar's quiet IconButton, greyed out with nowhere to go; the tooltip names its keys
/// (⌘[ ⌘] on macOS, Alt+← → elsewhere; Ctrl+[ ] and the mouse's buttons work too).
fn history_button(ui: &mut egui::Ui, back: bool, can: bool, p: &Palette) -> egui::Response {
    let (icon, label) = if back { (Icon::ArrowLeft, i18n::tr("Voltar")) } else { (Icon::ArrowRight, i18n::tr("Avançar")) };
    let keys = match (cfg!(target_os = "macos"), back) {
        (true, true) => ["⌘", "["],
        (true, false) => ["⌘", "]"],
        (false, true) => ["Alt", "←"],
        (false, false) => ["Alt", "→"],
    };
    ui.add(ds::button::Button::icon(icon, label).size(ds::button::Size::Icon).tip(Tip::new(label).keys(keys)).enabled(can).color(p.muted_fg).hover(p.accent, p.foreground))
}

/// How a thread state looks (web room-sidebar/model.ts epicStatusLooks): its icon, ink and the pill's tint.
fn status_look(status: &str, p: &Palette) -> (Icon, Color32, Color32) {
    match status {
        "doing" => (Icon::Clock, p.series[3], theme::mix(p.background, p.series[3], 0.15)),
        "review" => (Icon::Eye, p.series[6], theme::mix(p.background, p.series[6], 0.15)),
        "done" | "dismissed" => (Icon::CircleCheck, p.success, theme::mix(p.background, p.success, 0.15)),
        _ => (Icon::Circle, p.muted_fg, p.muted),
    }
}

/// The thread's status pill (web room-sidebar/model.ts epicStatusLooks); a click opens the four states, each with its
/// icon in its color (the web's status menu). "Feito" is one of them: no separate "Marcar feito" beside it.
/// The room bar is narrow (web #1368: `@xl` on the bar, 36rem): its labelled controls show their icon alone.
fn bar_compact(width: f32) -> bool {
    width < 576.0
}

fn status_pill(ui: &mut egui::Ui, e: &Epic, compact: bool, hits: &mut Hits, p: &Palette) -> Option<TaskAct> {
    const STATES: [(&str, &str); 4] = [("todo", "A fazer"), ("doing", "Fazendo"), ("review", "Em revisão"), ("done", "Feito")];
    let current = if e.status == "dismissed" { "done" } else { e.status.as_str() };
    let label = i18n::tr(STATES.iter().find(|s| s.0 == current).map_or("A fazer", |s| s.1));
    let (icon, fg, bg) = status_look(current, p);
    // the tooltip names ⌘⇧E (thread_menu.rs) in gray keys after its words, as the web's EpicActions
    let tip = i18n::tr(if current == "done" { "Reabrir thread" } else { "Marcar como feita" });
    // its slot's width whatever the label (status_pill_w), the icon, label and chevron centred in it
    let (r, resp) = ui.allocate_exact_size(vec2(status_pill_w(compact), 24.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let pt = ui.painter();
    pt.rect_filled(r, radius::BUTTON, bg);
    if resp.hovered() && bg == Color32::TRANSPARENT {
        pt.rect_filled(r, radius::BUTTON, fg.gamma_multiply(0.12));
    }
    if compact {
        icons::paint(pt, Rect::from_center_size(r.center(), Vec2::splat(14.0)), icon, 14.0, fg);
    } else {
        let g = pt.layout_no_wrap(label.to_string(), ds::body(ds::weight::MEDIUM), fg);
        let x = r.center().x - (14.0 + 4.0 + g.size().x + 4.0 + 14.0) / 2.0;
        icons::paint(pt, Rect::from_center_size(pos2(x + 7.0, r.center().y), Vec2::splat(14.0)), icon, 14.0, fg);
        let gx = x + 18.0;
        let chev = gx + g.size().x + 4.0;
        pt.galley(ds::text_pos(gx, r.center().y, &g), g, fg);
        icons::paint(pt, Rect::from_center_size(pos2(chev + 7.0, r.center().y), Vec2::splat(14.0)), Icon::ChevronDown, 14.0, fg.gamma_multiply(0.7));
    }
    let tip = if compact { format!("{label} · {tip}") } else { tip.to_string() };
    let r = resp.ds_tip(Tip::new(tip).keys(thread_menu::done_key_list()));
    let _ = p;
    hits.insert("status_pill".into(), r.rect);
    let mut act = None;
    // EpicActions: align="end", w-52, the "Status" heading text-xs muted
    ds::menu::Dropdown::new(&r).align(ds::float::Align::End).width(208.0).show(|m| {
        m.label_muted("Status");
        for (value, name) in STATES {
            let (icon, ink, _) = status_look(value, p);
            let b = m.item(ds::menu::Item::new(i18n::tr(name)).icon(icon).icon_color(ink).current(value == current).strong(value == current));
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
pub(crate) fn window_drag(ui: &mut egui::Ui, rect: egui::Rect, id: &str) -> egui::Response {
    let r = ui.interact(rect, egui::Id::new(id), Sense::click_and_drag());
    if r.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
    if r.double_clicked() {
        let max = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!max));
    }
    r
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
        // what comes while the window is in the background gets the unread line when you come back (unread.rs; web
        // controller.ts `visibility`, the tab hidden and shown)
        if here.focused != was {
            self.unread.visibility(here.focused);
        }
        // not seen, the rooms read nothing for you; seen again, they read at once (web #1502, room.here `visible`).
        // Its own mark: a launch in the background says so too (`was_focused` starts false).
        let told = ctx.data_mut(|d| d.get_temp_mut_or(egui::Id::new("visible_told"), None::<bool>).replace(here.focused));
        if told != Some(here.focused) {
            self.tx.send(Cmd::Visible(here.focused)).ok();
        }
        self.drain(&here);
        // an answered send whose copy never came: "Não enviada" (unconfirmed) after CONFIRM
        self.outbox.expire(Instant::now());
        if self.outbox.waiting() {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        self.wait_frame(ctx);
        self.notify_frame(ctx, &here);
        // a `decochat://` link the OS opened (this launch, a later one, an Apple Event): the window forward on it
        if let Some(l) = applinks::take_opened() {
            self.reveal_room(ctx, &l.room, l.thread.clone().unwrap_or_else(|| "main".into()));
            // a message: a jump (found, centred, lit), as the other links (jump.rs)
            if let Some(m) = l.message {
                self.jump_to(m, l.thread);
            }
        }
        self.call_frame(ctx);
        self.ring_frame(ctx);
        self.tray_frame(ctx);
        self.relogin_frame(ctx);
        self.updated_fade_in(ctx);
        self.panel_frame(ctx);
        self.inbox_frame(ctx);
        self.brief_tick(ctx);
        // The live stream of the agent browser stops while the window is minimized, covered or hidden: `ui`, which keeps
        // it on while its pane is drawn, is not called then.
        #[cfg(target_os = "macos")]
        let hidden = !mac::main_visible();
        #[cfg(not(target_os = "macos"))]
        let hidden = false;
        if hidden || ctx.input(|i| i.viewport().visible()) == Some(false) {
            self.browser.watch(false);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let t0 = Instant::now();
        // the menu bar panel's window, registered on every pass (hidden until a click): only with a menu bar icon whose
        // left click is ours (not Linux: there it opens the menu)
        if (cfg!(not(target_os = "linux")) && self.tray.as_ref().is_some_and(|t| t.has_icon())) || self.panel.lock().pinned {
            panel::register(ui.ctx(), &self.panel.model);
        }
        ds::elevation::track_keyboard_focus(ui.ctx()); // :focus-visible, read by every DS button this pass
        self.laid_out.clear();
        md::clear_on_click(ui.ctx()); // a click clears the text selected in messages, as on any desktop app
        #[cfg(windows)]
        win::remember_window(frame); // the taskbar's number goes on this window (notify.rs → win.rs `taskbar_badge`)
        self.frame(ui, frame);
        self.wheel_left = wheel_left(ui.ctx(), self.hits.get("messages").map(|r| r.expand2(vec2(CHAT_GUTTER, 0.0))));
        ds::motion::paint_exits(ui.ctx()); // menus, popovers and dialogs closed this pass leave in their own time
        ds::elevation::paint_focus_fallback(ui.ctx()); // the ring on a hand-drawn control reached with the keyboard
        self.place_msg_webs(ui.ctx(), frame);
        self.sweep_doc_apps(ui.ctx().cumulative_frame_nr());
        self.time_frames(ui.ctx(), t0.elapsed());
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.resolve_on_exit();
        // a version staged and not restarted into ("Depois"): it goes in once this app has ended (updater.rs)
        if let Some(t) = self.tray.as_mut() {
            t.on_quit();
        }
        // in a call: hang up before the process goes (the room would count you in for up to 150 s)
        if let Some(h) = &self.calls.hub
            && !h.quit(Duration::from_secs(3))
        {
            eprintln!("call: TIMEOUT: quit before the hang-up was sent");
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        // the onboarding is per account and outlives a sign-out (it is not an account key)
        if cache_on() {
            eframe::set_value(storage, onboarding::KEY, &self.onb.seen);
            eframe::set_value(storage, welcome::DM_KEY, &self.onb.dm);
            eframe::set_value(storage, room_start::KEY, &self.room_start.seen);
            eframe::set_value(storage, room_icon::HINT_KEY, &self.icon_hints);
            // the device's, not the account's (a sign-out keeps it, as the theme)
            storage.set_string(folders::WIDE_KEY, if self.rail_ui.wide { "1" } else { "0" }.into());
            storage.set_string(LANG_KEY, i18n::chosen().into());
            storage.set_string(smart_inbox::TAB_KEY, self.smart.pill.value().into());
        }
        // `logout` ran (now, or before this launch): its account's rail, order and rooms go and aren't written back
        if let Some(who) = rooms::signed_out() {
            for k in ACCOUNT_KEYS {
                storage.remove_string(k);
            }
            rooms::signed_out_done(&[who.as_str(), self.me.as_str()]);
            self.cache = rooms::Rooms::at(None);
            // this process's own copy of the session goes too: the app is signed out, not only the command
            Person::forget(&jobs::origin());
            self.signed_out = true;
        }
        if self.signed_out {
            // the account's rail, order, views and unsent messages go (a next launch must not read them); what isn't the
            // account's still saves: the theme, drafts, notification state
            for k in ACCOUNT_KEYS {
                storage.remove_string(k);
            }
            if cache_on() && std::env::var_os("DECO_THEME").is_none() {
                storage.set_string(THEME_KEY, self.theme.clone());
            }
            if cache_on() {
                storage.set_string(SIDEBAR_KEY, if self.sidebar_open { "0" } else { "1" }.into());
            }
            self.comp.save(storage, &self.draft, self.acts.reply);
            self.notify.save(storage);
            return;
        }
        if cache_on() && person::expired() {
            // a refused session: the account's copy leaves this device (web `denySession`)
            storage.remove_string(CACHE_KEY);
        } else if cache_on() && !self.me.is_empty() {
            let room_id = self.room_id.clone();
            let me_copy = if self.me_copy["email"].as_str() == Some(self.me.as_str()) { self.me_copy.to_string() } else { String::new() };
            let threads = self.inbox.data.as_ref().and_then(|d| d.for_you.as_ref()).map(|t| t.iter().take(ACCOUNT_COPY_THREADS).cloned().collect());
            eframe::set_value(storage, CACHE_KEY, &Cache { me: self.me.clone(), rooms: self.rooms.clone(), room_id, name: self.my_name.clone(), folders: self.folders.clone(), smart_id: self.smart.id.clone(), v: ACCOUNT_COPY_VERSION, saved_at: self.copy_at, me_copy, threads });
            eframe::set_value(storage, folders::OPEN_KEY, &self.rail_ui.open);
        }
        if cache_on() && std::env::var_os("DECO_THEME").is_none() {
            storage.set_string(THEME_KEY, self.theme.clone());
        }
        if cache_on() {
            storage.set_string(SIDEBAR_KEY, if self.sidebar_open { "0" } else { "1" }.into());
            save_pane(self, storage);
        }
        self.cache.save(self.room.as_deref());
        self.comp.save(storage, &self.draft, self.acts.reply);
        if cache_on() {
            eframe::set_value(storage, OUTBOX_KEY, &self.outbox);
        }
        if cache_on() {
            eframe::set_value(storage, switcher::MRU_KEY, &self.switcher.mru);
            eframe::set_value(storage, recent::KEY, &self.places);
            let mut views = self.room_views.clone();
            if let Some(r) = &self.room_id {
                views.insert(r.clone(), view_key(&self.view));
            }
            eframe::set_value(storage, ROOM_VIEWS_KEY, &views);
            eframe::set_value(storage, resume::CONVO_KEY, &self.last_convo);
            eframe::set_value(storage, PROD_DISMISSED_KEY, &self.prod_dismissed);
            eframe::set_value(storage, ROOM_PINS_KEY, &self.room_pins);
            storage.set_string(convos::PINS_CLOSED_KEY, if self.convos.closed { "1" } else { "0" }.into());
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
            // a scripted run in the background has no OS focus, and egui drops typed text and the focus without it
            raw.focused = true;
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

    /// Opened by an update with its window (`--updated` without `--menu-bar`): the first frame at alpha 0, then 180 ms
    /// to 1, so the window comes back already on its room (restored from eframe storage), with no blank frame.
    fn updated_fade_in(&mut self, ctx: &egui::Context) {
        #[cfg(target_os = "macos")]
        {
            const FADE: f32 = 0.18;
            if ctx.cumulative_frame_nr() == 0 && !self.start_hidden && std::env::args().any(|a| a == "--updated") {
                mac::window_alpha(0.0);
                self.fade_in = Some(Instant::now() + Duration::from_millis(60));
                ctx.request_repaint();
                return;
            }
            let Some(at) = self.fade_in else { return };
            let t = Instant::now().saturating_duration_since(at).as_secs_f32() / FADE;
            let a = if ds::motion::reduce_motion() { 1.0 } else { t.clamp(0.0, 1.0) };
            mac::window_alpha(f64::from(a * a * (3.0 - 2.0 * a)));
            if a >= 1.0 {
                self.fade_in = None;
            } else {
                ctx.request_repaint();
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (ctx, &mut self.fade_in);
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
        // the menu built here (the default) shows the person signed in in this window (DECO_TRAY_PANEL=demo: a sample)
        let person = if std::env::var("DECO_TRAY_PANEL").is_ok_and(|v| v == "demo") {
            Some("ana@example.test".to_string())
        } else {
            (self.live && !self.expired).then(|| self.me.clone())
        };
        let Some(t) = self.tray.as_mut() else { return };
        t.set_person(person);
        match t.tick() {
            Some(tray::Act::Show) => tray::show(ctx, focus),
            Some(tray::Act::Quit) => tray::quit(ctx),
            Some(tray::Act::SignedOut) => return self.signed_out_here(),
            // the window comes back with why (panels.rs `core_failed_dialog`), never a silent quit
            Some(tray::Act::CoreFailed) => tray::show(ctx, true),
            None => {}
        }
        // ⌘W closes the window like any Mac app (winit's default menu has no Close item, so nothing did): with the menu
        // bar icon that hides it, as the red button does
        if t.has_icon() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::W)) {
            tray::hide(ctx);
        }
        // without an icon (the core runs but the menu bar refused it) a hidden window could not come back: close quits
        if ctx.input(|i| i.viewport().close_requested()) && !tray::quitting() {
            if t.has_icon() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                tray::hide(ctx);
            } else if cfg!(target_os = "macos") {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                tray::quit(ctx); // as ⌘Q (mac.rs `terminate_later`)
            }
        }
    }

    /// What the login screen or the session bar asked for (login.rs `Act`). Never stuck on the browser: the login can
    /// be opened again or cancelled at any time, and only the latest one signs in (person.rs `login_begin`).
    pub(crate) fn login_act(&mut self, act: login::Act) {
        match act {
            login::Act::None => {}
            login::Act::Login => {
                (self.login.waiting, self.login.error) = (true, None);
                self.tx.send(Cmd::Login(person::login_begin())).ok();
            }
            // the same login's page again (and its 5 minutes start over); before it has one, a new login
            login::Act::Reopen => {
                if !person::login_reopen() {
                    self.login_act(login::Act::Login);
                }
            }
            login::Act::Cancel => {
                person::login_cancel();
                (self.login.waiting, self.login.error) = (false, None);
            }
        }
    }

    /// Right after the window's login: the bundled CLI's login too, when this computer's CLI has no session. Its
    /// browser page follows the one just used (already signed in there, it is one click). The tokens are not shared:
    /// the window's is a person session, the CLI's an agents' grant the server gives to `deco-chat login` only.
    fn chain_cli_login(&mut self) {
        let Some(t) = self.tray.as_mut() else { return };
        if t.cli_signed_in() || t.cli_logging_in() {
            return;
        }
        eprintln!("login: the window signed in; the CLI's login follows");
        t.click("login");
    }

    /// What the last account showed: its rail, DMs, rooms (open, cached in memory, their cards and apps), waits and home
    /// Inbox, as when another account signs in (Ev::Me). The next account's /api/me fills them again.
    fn forget_account(&mut self) {
        // its copy is never saved as the next account's (web `resetIdentity`)
        (self.me_copy, self.copy_at) = Default::default();
        self.smart = Default::default();
        self.rooms.clear();
        (self.own_dm, self.own_dm_ref, self.dms, self.groups, self.archived_dms) = Default::default();
        self.room = None;
        self.my_name.clear();
        self.notify.forget();
        self.invites.forget();
        // its unsent messages never go as the next account (a live room would resend them), nor its composer's reply,
        // its Ctrl+Tab order, rooms' last views and DM, back/forward
        self.outbox = Default::default();
        (self.draft, self.acts.reply) = (String::new(), None);
        (self.switcher.mru, self.room_views, self.last_convo, self.resumed, self.history) = Default::default();
        self.places = Default::default(); // they keep titles
        self.convos = Default::default();
    }

    /// The menu bar's "Sair da conta" (person.rs `Person::logout` ends the session and revokes it on the server): the
    /// account leaves the window now, not only the session, as for another account: `forget_account`, plus the open
    /// room, the rooms kept in memory and on disk (rooms::sign_out: the next save drops its rail and order too), the
    /// folders, waits, contacts and the home's Inbox. Nothing is written back until an account signs in (/api/me).
    fn signed_out_here(&mut self) {
        eprintln!("signed out: the account's rooms leave the window");
        rooms::forget_rooms(&self.me, cache_on());
        self.tx.send(Cmd::Forget).ok(); // the live thread lets its open and warm rooms go (no read for the next login)
        self.forget_account();
        self.cache = rooms::Rooms::at(None);
        (self.room_id, self.folders, self.waits, self.waiting) = (None, vec![], vec![], 0);
        (self.contacts, self.online, self.room_connected) = Default::default();
        (self.cards, self.stash, self.doc_apps, self.app, self.app_files) = Default::default();
        self.inbox.forget();
        self.me.clear();
        self.settings = Default::default(); // Configurações showed the account that left
        self.signed_out = true;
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
        // Windows places the panel for the click itself (panel_frame), so the step is one
        let step = if cfg!(windows) && step == "panel" { "left" } else { step };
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
        parity::clear(&ctx);
        self.note_place();
        self.nav_frame(&ctx);
        let p = palette(&ctx);
        apply_visuals(&ctx, &p);
        if ds::gallery::enabled() {
            self.nav.viewer.drop_webs();
            ds::gallery::show(ui, &p, ctx.theme() == egui::Theme::Dark);
            self.maybe_screenshot(&ctx);
            return;
        }
        // No half-working app: a normal launch reads and writes as the person or shows the login (scripted runs keep /mcp).
        // `DECO_LOGIN_SCREEN=1`: show it in a scripted run too (screenshots of the screen itself).
        let gate = cache_on() || std::env::var_os("DECO_LOGIN_SCREEN").is_some();
        if gate && !self.live && (self.login.checked || self.rooms.is_empty()) {
            // the session ended: the login takes the window, and no file page or PDF stays on top of its form
            self.nav.viewer.drop_webs();
            let act = login::screen(ui, &p, &mut self.login);
            self.login_act(act);
            self.core_failed_dialog(&ctx, &p);
            self.maybe_screenshot(&ctx);
            return;
        }
        self.browser_frame();
        #[cfg(target_os = "macos")]
        {
            mac::place_traffic_lights();
            if std::env::var("DECO_PROBE").is_ok_and(|p| p == "traffic_lights") {
                mac::lights_probe();
            }
        }
        // Esc with a file (or the doc) expanded closes it before anything else drawn this frame sees the key
        self.esc_expanded(&ctx);
        self.forward_frame(&ctx);
        // the first run's chat (welcome.rs): only the conversation, the app comes in around it
        if self.welcome_frame(ui, &p) {
            self.onboarding_frame(&ctx, &p);
            self.run_probe(&ctx); // DECO_PROBE_STEPS taps the welcome's cards too (bench/onboarding.sh doctor-fixed)
            self.maybe_screenshot(&ctx);
            return;
        }
        // the DM with @chat just took the window: its sidebar and chat come in (welcome.rs DM_IN)
        let dm_in = self.onb.dm_at.map_or(1.0, |t| if ds::motion::reduce_motion() { 1.0 } else { (t.elapsed().as_secs_f32() / welcome::DM_IN.as_secs_f32()).clamp(0.0, 1.0) });
        if dm_in < 1.0 {
            ctx.request_repaint();
        } else {
            self.onb.dm_at = None;
        }
        let welcome_dm = self.room_id.as_deref() == Some(welcome::DM_ID);
        self.rail(ui, &p);
        // The room is a rounded card on the chrome colour, 7 px from the top and 6 from the right and bottom (web).
        let full = ui.available_rect_before_wrap();
        let surface = egui::Rect::from_min_max(full.min + vec2(0.0, 7.0), full.max - vec2(6.0, 6.0));
        window_drag(ui, egui::Rect::from_min_max(full.min, pos2(full.max.x, surface.min.y)), "surface_drag");
        ui.painter().rect_filled(full, 0.0, p.sidebar); // nothing else paints the window's corners
        ui.painter().rect_filled(surface, radius::SURFACE, p.background);
        // "Triar agora": its focus mode over the room and its sidebar, the rail beside it; first, so its keys are its own
        self.triage_focus(ui.ctx(), surface, &p);
        // its 5 s "Desfazer" (brief.rs), over the triage too
        self.brief_undo(ui.ctx(), surface, &p);
        let ui = &mut ui.new_child(egui::UiBuilder::new().id_salt("room").max_rect(surface.shrink(1.0)));
        // a file expanded (web paneFocus) takes the whole room, its sidebar and bar too
        let file_full = self.nav.full && self.show_doc && matches!(self.nav.side, Some(panels::Side::File(_))) && !self.nav.home;
        // an app expanded too (web RoomLayoutFrame `focus`: sidebar and header hidden, the composer at the pane's foot)
        let app_full = self.nav.full && self.show_doc && self.nav.side.is_none() && self.app.is_some() && !self.nav.home;
        // the call's stage in full screen (call_ui.rs, CallStage `full`): the stage alone, no sidebar, bar or chat
        let stage = self.show_doc && self.nav.side == Some(panels::Side::Screen) && !self.nav.home;
        let stage_full = stage && self.calls.full;
        // ⌥⌘B (Ctrl+Alt+B): closes or opens the side pane, from anywhere in a room (web isPanelToggleKey)
        if !self.nav.home && ctx.memory(|m| m.top_modal_layer()).is_none() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::ALT, Key::B)) {
            self.toggle_panel();
        }
        // ⌘\ (Ctrl+\): closes or opens the threads' box, a room's or the Inbox's (a text field has no use for it)
        if ctx.memory(|m| m.top_modal_layer()).is_none() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::Backslash)) {
            self.sidebar_open = !self.sidebar_open;
        }
        let mut handle = None;
        // a DM has no doc (web RoomHeader: no Doc or Pessoas there): its pane shows only what ⋮ opens (People left
        // open in a room doesn't follow you into a DM, whose bar has no button to close it)
        let dm_doc = (welcome_dm || self.dm_peer().is_some() || self.open_group().is_some()) && matches!(self.nav.side, None | Some(panels::Side::People)) && self.app.is_none() && self.native.is_none();
        // the official chat channel (chat_channel.rs) has no doc: its column shows only a file, an app or search
        let channel_pane = !self.chat_channel_open() || self.app.is_some() || matches!(self.nav.side, Some(panels::Side::File(_) | panels::Side::Search));
        let panel = (self.show_doc && !dm_doc && channel_pane) || self.launcher;
        // what is right of the threads' box: the chat, and the side panel's column. The top bar runs over the box and the
        // chat. What takes the whole room (web paneFocus: a file, an app, the stage or the doc expanded) hides the box.
        let mut area = ui.available_rect_before_wrap();
        let inner = area;
        if !file_full && !app_full && !stage_full && !(panel && self.doc_hides_chat()) {
            let o = ui.opacity();
            ui.set_opacity(o * dm_in);
            area.min.x += self.sidebar(ui, inner, &p);
            ui.set_opacity(o);
        }
        // the column fades and moves 24 px open and shut (web #1435: translate and opacity only, 200 ms, ease-out; at
        // once with reduced motion, and not on the first frame). Its width is taken at once on open and kept until it
        // is gone on close, so the chat changes its width once per toggle, not on each frame.
        let slide = ctx.animate_bool_with_time_and_easing(egui::Id::new("column_slide"), panel, if ds::motion::reduce_motion() { 0.0 } else { 0.2 }, ds::motion::ease_out_cubic);
        // the column's width: 260 ≤ doc ≤ room − sidebar − 320 of chat (web/features/room-layout/model.ts); until its
        // edge is dragged the doc is half of what is right of the sidebar (chat and doc 50/50, dashboards and apps too).
        let max = (area.width() - CHAT_MIN).max(DOC_MIN);
        let mut col_w = 0.0;
        if panel {
            if !self.doc_dragged {
                self.doc_w = doc_default(area.width());
            }
            // ⤢ (the column header): the doc takes the room, the chat waits behind it
            // a file viewer or an app opened full screen (panels.rs `full`) too
            let full = self.nav.full && (matches!(self.nav.side, Some(panels::Side::File(_))) || (self.nav.side.is_none() && self.app.is_some()));
            if self.nav.full && !full {
                self.nav.full = false; // what was full closed: the next viewer opens beside again
            }
            // one width for every pane: the Doc, Equipe, the apps, a file (web #1455, Gimenes msg 3035); it changes
            // only with a drag of the column's border or the room's width
            // the call's stage with its chat hidden ("Ocultar o chat", RoomLayout `stageOnly`) or in full screen too
            let stage_only = stage && (self.calls.chat_hidden || self.calls.full);
            col_w = if !self.launcher && ((self.doc.expanded && self.nav.side.is_none()) || full || stage_only) { area.width() } else { self.doc_w.clamp(DOC_MIN, max) };
        }
        // the open width, or the last one while it slides shut; what shows of it now
        let full_w = if panel { col_w } else { self.col_last.min(max) };
        if panel {
            self.col_last = col_w;
        }
        let col_w = if slide > 0.0 { full_w } else { 0.0 };
        // shutting: the column stays drawn while it fades (no app or native pane: their views can't fade)
        let closing = !panel && slide > 0.0 && !dm_doc && channel_pane && !self.launcher && self.native.is_none();
        if closing {
            self.app = None; // hiding the doc pane closes its app (the webview would float over the chat)
        }
        // The room's top bar ends at the column's left border (Rafael, Dec 2026: the panel is a full-height column)
        let left = egui::Rect::from_min_max(area.min, pos2(area.max.x - col_w, area.max.y));
        let mut rest = left;
        self.card_beside = !file_full && !app_full && !stage_full && self.room_in_view() && self.room_id.is_some() && card_fits(area.width());
        if !file_full && !app_full && !stage_full && left.width() > 1.0 {
            let over = egui::Rect::from_min_max(inner.min, left.max);
            let mut bar_ui = ui.new_child(egui::UiBuilder::new().id_salt("room_bar").max_rect(over));
            if welcome_dm {
                self.welcome_dm_bar(&mut bar_ui, &p);
            } else {
                self.top_bar(&mut bar_ui, &p);
            }
            rest.min.y = bar_ui.available_rect_before_wrap().top();
        } else if area.left() > inner.left() + 1.0 {
            // the call's stage with the chat hidden: the box stays, and the bar over it only says where you are
            self.box_bar(ui, egui::Rect::from_min_max(inner.min, pos2(area.left(), inner.top() + place::BAR_H)), &p);
        }
        // the box's peek (threads_peek.rs), a room's only (web: the Inbox has none): closed with ◧ or ⌘\, it shows over the
        // chat (no push), under the top bar, while the pointer rests on ◧, on the room's name or on the chat's left edge
        let peek_here = !self.sidebar_open && !file_full && !app_full && !stage_full && !welcome_dm && !self.inbox_place() && self.room_id.is_some() && left.width() > place::BOX_COLUMN && !self.dialog_up(&ctx);
        if peek_here {
            let shown = place::box_rect(inner, 1.0);
            let edge = egui::Rect::from_min_max(pos2(left.left(), rest.top()), pos2(left.left() + threads_peek::EDGE, left.bottom()));
            let at = ctx.input(|i| i.pointer.hover_pos());
            let on = |r: Option<&egui::Rect>| at.is_some_and(|q| r.is_some_and(|r| r.contains(q)));
            let trigger = on(self.hits.get("sidebar_toggle")) || on(self.hits.get("room_home")) || on(self.hits.get("room_heading")) || on(Some(&edge));
            // on it, or on what it opened (the agents' popover, a row's menu)
            let inside = self.threads_peek.is_open() && (on(Some(&shown.expand(place::BOX_GAP))) || self.picker.open || egui::Popup::is_any_open(&ctx));
            if let Some(wait) = self.threads_peek.tick(Instant::now(), trigger, inside) {
                ctx.request_repaint_after(wait);
            }
            if self.threads_peek.is_open() && ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.threads_peek.close();
            }
            self.threads_peek.follow(self.room_id.as_deref(), &view_key(&self.view));
            if self.threads_peek.is_open() {
                self.sidebar_peek(&ctx, shown, &p);
            }
        } else {
            self.threads_peek.close();
        }
        if panel || closing {
            // while it moves, the column keeps its full width, 24 px to the right at most, cut at the window's edge
            let shift = 24.0 * (1.0 - slide);
            let mut doc = egui::Rect::from_min_size(pos2(area.max.x - col_w + shift, area.min.y), vec2(full_w, area.height()));
            let ui = &mut ui.new_child(egui::UiBuilder::new().id_salt("column_clip").max_rect(doc));
            ui.set_clip_rect(doc.intersect(area));
            if slide < 1.0 {
                ui.multiply_opacity(slide);
                ctx.request_repaint();
            }
            // the column's own header (52, aligned with the room's top bar): chips, +, ⤢ and ◫; also over a file or an
            // app in full screen, where its ⤢ is the way back (and Esc)
            let head = egui::Rect::from_min_size(doc.min, vec2(doc.width(), 52.0));
            self.column_header(ui, head, &p);
            doc.min.y = head.max.y;
            // a file, an app or the doc expanded keeps the conversation's composer floating at its foot, centered (web paneFocus:
            // max-w-3xl): a card with a border and a shadow; the pane ends above it (a webview can't be drawn over)
            // the doc expanded (⤢) hides the chat too: the same composer at its foot (decocms/chat#1199, web paneFocus)
            let doc_full = self.doc_hides_chat();
            if (file_full || app_full || doc_full) && (self.expired || !(self.no_access.is_some() && self.no_access == self.room_id)) {
                let cw = (doc.width() - 64.0).min(768.0);
                let slot = egui::Rect::from_min_max(pos2(doc.center().x - cw / 2.0, doc.min.y), pos2(doc.center().x + cw / 2.0, doc.max.y));
                let mut under = ui.new_child(egui::UiBuilder::new().id_salt("full_composer").max_rect(slot));
                self.comp.floating = true;
                self.composer(&mut under, &p);
                self.comp.floating = false;
                let mut above = under.available_rect_before_wrap();
                // what came back while the chat is hidden (focus_peek.rs, web FocusPeek), over the composer
                if let Some(r) = self.focus_peek(&mut under, above) {
                    above.max.y = r.min.y - 8.0;
                }
                doc.max.y = above.max.y;
            } else {
                self.peek.key = None; // the next expand counts from then
            }
            self.hits.insert("doc".into(), doc);
            let mut doc_ui = ui.new_child(egui::UiBuilder::new().id_salt("doc_ui").max_rect(doc));
            doc_ui.set_clip_rect(doc.intersect(area));
            if self.launcher {
                self.app = None; // no tab: no app's webview over the launcher
                self.column_launcher(&mut doc_ui, doc, &p);
            } else if self.side_pane(&mut doc_ui, &p) {
                self.app = None; // another pane took the right side: its webview would float over it
            } else {
                self.doc_pane(&mut doc_ui, &p, frame);
            }
            handle = (doc.min.x > area.min.x && slide >= 1.0 && !self.launcher).then_some((doc, max));
            // one hairline between the chat and the column, the whole height (web border-l)
            if doc.min.x > area.min.x {
                ui.painter().vline(doc.min.x + 0.5, area.y_range(), Stroke::new(1.0, p.border));
            }
        } else {
            self.app = None; // hiding the doc pane closes its app (the webview would float over the chat)
            if col_w > 0.5 {
                // shutting with nothing to fade (an app's or a native pane's view): the column's empty frame, its
                // hairline fading, until the chat takes the width back at once
                let gone = egui::Rect::from_min_max(pos2(area.max.x - col_w, area.min.y), area.max);
                ui.painter().rect_filled(gone, 0.0, p.background);
                ui.painter().vline(gone.min.x + 0.5, area.y_range(), Stroke::new(1.0, p.border.gamma_multiply(slide)));
            }
        }
        // no pane open: the card of panes beside the chat (crossfades in as the column goes)
        if !panel && !file_full && !app_full && !welcome_dm && self.room_in_view() && self.room_id.is_some() {
            rest = self.side_card(ui, rest, &p);
        }
        // under the home (an Area over the room), the room's conversation is not drawn: the home's workspace draws
        // the same composer and messages for its item (one "composer", one message list on screen)
        if rest.width() > 1.0 && self.room_in_view() {
            self.hits.insert("chat_panel".into(), rest);
            let mut chat = ui.new_child(egui::UiBuilder::new().id_salt("chat_ui").max_rect(rest));
            chat.set_clip_rect(rest);
            // a room that refuses you takes no messages: no_access_ui instead of a composer that can't post; an expired
            // session still gets its "Entrar de novo" bar, which the composer draws
            chat.set_opacity(dm_in);
            if self.expired || !(self.no_access.is_some() && self.no_access == self.room_id) {
                self.composer(&mut chat, &p);
            }
            if welcome_dm {
                self.welcome_dm_foot(&mut chat, &p);
            }
            self.messages(&mut chat, &p);
            self.switch_bench(&ctx);
        }
        if let Some((doc, max)) = handle {
            self.doc_handle(ui, doc, max, &p);
        }
        // the live stream runs only while its pane is on screen
        let watching = self.show_doc && self.nav.side == Some(panels::Side::Browser) && self.room_in_view();
        self.browser.watch(watching);
        // Square corners of the panels inside, covered by the chrome colour, then the card's outline.
        ui.painter().rect_stroke(surface, radius::SURFACE, Stroke::new(8.0, p.sidebar), egui::StrokeKind::Outside);
        ui.painter().rect_stroke(surface, radius::SURFACE, Stroke::new(1.0, p.edge), egui::StrokeKind::Inside);
        self.confirms(&ctx, &p);
        self.history_dialog(&ctx, &p);
        self.connection_remove_confirm(&ctx);
        self.bots_dialogs(&ctx, &p);
        self.home_over(&ctx, surface, &p);
        self.settings_over(&ctx, surface, &p);
        self.profile_over(&ctx, surface, &p);
        self.live_frame_over(&ctx, surface, &p);
        self.device_lock_over(&ctx, &p);
        self.overlays(&ctx, &p);
        self.ring_card(&ctx, &p);
        // the large file viewer / image stage, then every file webview where this frame drew it
        self.file_dialog(&ctx, &p);
        self.place_file_webs(&ctx, frame);
        self.place_live_web(&ctx, frame);
        // the onboarding over all of it (its tour reads the areas' rects drawn above)
        self.onboarding_frame(&ctx, &p);
        // a link in a message, the inbox or a doc: `#e<id>` goes to that thread, a URL to the browser
        for (email, rect) in md::take_drawn() {
            self.hits.entry(format!("mention:{email}")).or_insert(rect); // a probe's hover target
        }
        if let Some(href) = md::take_click() {
            if href == md::MANAGE_BOT_HREF {
                // a channel bot's "Gerenciar": the room's People pane (web agentLive.ts manageBot)
                self.nav.side = Some(panels::Side::People);
                self.show_doc = true;
            } else { match href.strip_prefix(md::DM_HREF) {
                // a mention card's "Mandar mensagem": your DM with them (not with yourself)
                Some(email) => {
                    if email != self.me_email() {
                        self.open_dm(email);
                    }
                }
                None => self.card_link(&href),
            } }
        }
        if md::take_missing_file() {
            self.ask_file_index();
        }
        self.open_link_file();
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
    /// The open room is on screen: neither the home nor Configurações covers it (notifications, the ring, the chat).
    pub(crate) fn room_in_view(&self) -> bool {
        !self.nav.home && !self.settings.open
    }

    /// Where the person is, for notify.rs: the window's focus, the open room and thread, and whether Home covers it.
    fn here(&self, ctx: &egui::Context) -> notify::Here {
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(false) && !i.viewport().minimized.unwrap_or(false));
        let thread = match &self.view {
            View::Main => "main".to_string(),
            View::Epic(id) => id.clone(),
        };
        notify::Here { focused, looking: self.room_in_view(), room: self.room_id.clone(), thread }
    }

    /// The Dock badge and the alerts waiting for their words; a clicked banner opens its room and thread.
    fn notify_frame(&mut self, ctx: &egui::Context, here: &notify::Here) {
        if let Some(w) = self.notify.demo_waits() {
            self.notify.waits(&w, here);
            self.waits = w;
            self.recount();
        }
        // the window's title carries the tray's number (web notifications/title.ts, the installed app's form)
        let page = if self.nav.home {
            String::new()
        } else {
            let open = self.room_id.as_ref();
            self.room
                .as_ref()
                .filter(|r| Some(&r.room_id) == open && !r.title.is_empty())
                .map(|r| r.title.clone())
                .or_else(|| self.dms.iter().find(|(r, _)| Some(&r.room_id) == open).map(|(r, _)| r.title.clone()))
                .unwrap_or_default()
        };
        let title = notify::window_title(&page, if self.live || self.notify.demo() { self.waiting } else { 0 });
        if title != self.window_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }
        let Some((room, thread, _msg)) = self.notify.tick(ctx, here, self.live, self.waiting) else { return };
        self.reveal_room(ctx, &room, thread);
        // not at the banner's message: a room opens at what you last read, under "N mensagens não lidas", as every
        // open does (unread.rs; web service-worker/payload.ts drops the push's #m<id>, Gimenes df22340d msg 3648). The
        // @ over the composer goes to a mention.
        self.jump = None;
    }

    /// The window forward (it may be hidden in the menu bar) on `room` and `thread`: a banner's or the panel's click.
    fn reveal_room(&mut self, ctx: &egui::Context, room: &str, thread: String) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        if self.tray.is_some() {
            tray::show(ctx, true);
        }
        self.open_at(room, &thread);
    }

    /// The menu bar panel (panel.rs): a left click on the icon opens or closes it; while open it gets a snapshot of
    /// the rail, the waits and you; its clicks come back here. `DECO_TRAY_PANEL=1` opens it at start (screenshots).
    fn panel_frame(&mut self, ctx: &egui::Context) {
        let click = self.tray.as_ref().and_then(|t| t.panel_click());
        let (ppp, screen) = ctx.input(|i| (i.viewport().native_pixels_per_point.unwrap_or(1.0), i.viewport().monitor_size.unwrap_or(vec2(1440.0, 900.0))));
        // Windows: opened below, once the panel has its rows (over a bottom taskbar its place depends on its height)
        #[cfg_attr(not(windows), allow(unused_mut))]
        let mut opening = false;
        if let Some([x, y, w, h]) = click {
            if !self.panel.close(ctx) {
                #[cfg(windows)]
                {
                    let icon = egui::Rect::from_min_size(pos2(x, y), vec2(w, h));
                    self.panel.lock().taskbar_anchor = Some(win::taskbar_anchor(icon).unwrap_or_else(|| panel::TaskbarAnchor {
                        icon,
                        // egui's monitor size is the physical one divided by both
                        work: egui::Rect::from_min_size(egui::Pos2::ZERO, screen * ppp * ctx.zoom_factor()),
                        scale: ppp,
                    }));
                    opening = true;
                }
                #[cfg(not(windows))]
                self.open_panel(ctx, Some(egui::Rect::from_min_size(pos2(x, y) / ppp, vec2(w, h) / ppp)), screen);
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
        let opening = opening && !self.panel.just_closed();
        if !opening && !self.panel.is_open() {
            return;
        }
        let me = self.me.clone();
        let (room, cache) = (&self.room, &self.cache);
        self.panel.refresh(ctx, self.live, &me, || (room.as_deref().into_iter().chain(cache.list()).cloned().collect(), cache.dir()));
        let mut online: std::collections::HashSet<&str> = Default::default();
        for l in self.room.as_deref().into_iter().chain(self.cache.list()).filter_map(|r| r.live.as_ref()).filter(|l| l.connected) {
            online.extend(l.online.iter().map(String::as_str));
        }
        online.retain(|e| !e.eq_ignore_ascii_case(&me));
        let now = live_ui::now_ms();
        let menu = self.tray.as_ref().map(|t| t.menu.clone()).unwrap_or_default();
        let mut m = self.panel.lock();
        let before = panel::window_size(&m, ctx.zoom_factor());
        m.me = me.clone();
        m.name = self.my_name.clone();
        m.offline = self.offline;
        m.menu = menu;
        m.update = self.tray.as_ref().and_then(|t| t.update_view());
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
        let after = panel::window_size(&m, ctx.zoom_factor());
        drop(m);
        if after != before {
            ctx.send_viewport_cmd_to(panel::id(), egui::ViewportCommand::InnerSize(after));
        }
        #[cfg(windows)]
        {
            if opening {
                self.panel.open(ctx, None, false);
            }
            panel::follow_icon(ctx, &self.panel.lock());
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
                pos2((x - size.x / 2.0).clamp(left, (right - size.x).max(left)), bar - panel::MARGIN + panel::GAP)
            }
            #[cfg(not(windows))]
            Some(icon) => panel::place(icon, screen, size),
            // on Windows a click is placed by panel_frame, once the panel has its rows
            _ => pos2((screen.x - size.x - 24.0).max(0.0), 30.0),
        };
        #[cfg(target_os = "macos")]
        let main_hidden = !mac::main_visible();
        #[cfg(not(target_os = "macos"))]
        let main_hidden = false;
        #[cfg(windows)]
        {
            self.panel.lock().taskbar_anchor = None;
        }
        #[cfg_attr(not(target_os = "macos"), allow(unused_variables))]
        let opened = self.panel.open(ctx, Some(at), main_hidden);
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
        let Some(a) = self.history.oldest().cloned().flatten().map(|h| h.0).or_else(|| self.room_id.clone()) else { return };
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
            self.doc_dragged = true;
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
            ui.painter().rect_filled(line, radius::FULL, p.subtle_fg.gamma_multiply(0.6));
        }
    }

    /// DECO_PROBE: start the script once the room is drawn, then judge the state and exit.
    fn run_probe(&mut self, ctx: &egui::Context) {
        let task_done = self.current_epic().and_then(|e| e.tasks.first()).is_some_and(|t| t.done);
        // composer and navigation checks (panels.rs): judged once the script is over, waiting for async state
        let nav_check = self.probe.as_ref().filter(|p| p.started() && p.left == 0).map(|p| p.name.clone());
        let nav = nav_check.map(|n| self.nav_verdict(&n, ctx));
        // the call check (call_ui.rs) drives the call itself once its click is done
        let call_verdict = self.probe.as_ref().is_some_and(|p| p.name == "write_call_audio" && p.started() && p.left == 0).then(|| self.call_probe()).flatten();
        // the waits bar's checks (waitbar.rs): judged the same way, None while a write or Desfazer's window is open
        let late = self.frames_loaded > 1500;
        let wait_check = self.probe.as_ref().filter(|p| p.started() && p.left == 0 && p.name.contains("waitbar")).map(|p| p.name.clone());
        let waited = wait_check.map(|n| self.wait_verdict(&n, late));
        let thread = match &self.view {
            View::Main => "main".to_string(),
            View::Epic(id) => id.clone(),
        };
        // a scripted state in the Inbox's frame with no room in it (smart_inbox.rs `Landing`) needs no room
        let home_ready = self.probe.as_ref().is_some_and(|p| p.name.ends_with("steps") && self.nav.home);
        // the first run's chat (welcome.rs) has no room: its steps run on its cards
        let welcome_ready = self.onb.chat.is_some() && self.probe.as_ref().is_some_and(|p| p.name.ends_with("steps"));
        // message_link_jump: once the script starts, the link to DECO_PROBE_MSG is followed (as a click on it would)
        if let Some(p) = self.probe.as_mut().filter(|p| p.name == "message_link_jump" && p.started() && p.want.is_none()) {
            let id = std::env::var("DECO_PROBE_MSG").unwrap_or_default();
            p.want = Some(id.clone());
            self.card_link(&format!("#m{id}"));
        }
        self.nav.was_inbox |= self.in_smart() && self.hits.contains_key("smart_tabs");
        let panel_tabs = self.pane_tabs.get(&self.pane_set()).map_or(0, Vec::len);
        let panel_shut = self.panel_state() == PanelState::Closed;
        let Some(p) = self.probe.as_mut() else { return };
        ctx.request_repaint();
        if self.room.is_none() && !home_ready && !welcome_ready {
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
                    "messages_scroll" | "messages_scroll_left" | "messages_scroll_right" => self.msg_scroll,
                    "older_keeps_place" => self.room.as_ref().map_or(0, |r| r.messages.iter().filter(|m| m.epic_id.as_deref().unwrap_or("main") == thread).count()) as f32,
                    "task_toggle" => task_done as u8 as f32,
                    name => live_ui::probe_before(name, self.room.as_deref(), &thread).unwrap_or(self.doc_w),
                };
                if p.name == "thread_back_button" {
                    // a thread of another room before this one (the bug: ← went there, not to this room's main chat)
                    let other = self.rooms.iter().map(|r| r.room_id.clone()).find(|r| Some(r) != self.room_id.as_ref());
                    let other = other.or_else(|| self.room_id.clone()).map(|r| (r, View::Epic("probe-elsewhere".into())));
                    self.history.visit(other);
                    p.want = self.room_id.clone();
                }
                if p.name == "narrow_panel_keys" {
                    self.focus_after_close = true; // ◫ takes the focus, as after Enter on the panel's ✕
                }
                if p.name == "last_tab_keys" {
                    self.probe_focus_last_x = true;
                }
                if p.name == "write_rail_folder" {
                    // the room dragged and the folder it is dropped on (folders.rs records them as it draws)
                    p.want = self.rail_ui.first_loose.clone().zip(self.rail_ui.first_folder.clone()).map(|(r, f)| format!("{r}>{f}"));
                }
                if p.name.starts_with("esc_") && p.name.ends_with("_keeps_reply") {
                    // a draft and a reply in the composer: Esc on the expanded file must leave both
                    self.draft = "rascunho".into();
                    self.acts.reply = self.room.as_ref().and_then(|r| r.messages.last()).map(|m| m.id);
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
        if p.name == "doc_toggle_resizes_once"
            && let Some(r) = self.hits.get("chat_panel")
        {
            p.seen.push(r.width().round());
        }
        // room_switch_frees_images: the most image texture held while the script ran (before the switch)
        if p.name == "room_switch_frees_images" {
            p.before = p.before.max(panels::image_mb(&self.nav.files));
        }
        // last_tab_keys: the card's first row had the focus at some point (after Enter on the last tab's ×)
        if p.name == "last_tab_keys" && self.hits.contains_key("side_card_focused") {
            p.seen.push(1.0);
        }
        // narrow_panel_keys: the list's first item had the focus at some point (after Enter on ◫)
        if p.name == "narrow_panel_keys" && self.hits.contains_key("launcher_first_focused") {
            p.seen.push(1.0);
        }
        // dock_same_width: the column's width while the Doc is on screen
        if p.name == "dock_same_width"
            && self.show_doc
            && self.nav.side.is_none()
            && let Some(r) = self.hits.get("doc")
        {
            p.before = r.width().round();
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
            // web #1435 (screens.ts --dock-video): the chat column changes its width once per toggle, not on each frame
            // of the column's motion. Two toggles: two changes.
            "doc_toggle_resizes_once" => {
                let mut widths: Vec<f32> = p.seen.clone();
                widths.dedup();
                let changes = widths.len().saturating_sub(1);
                (changes == 2, format!("chat widths {} ({changes} changes over 2 toggles)", widths.iter().map(|w| w.to_string()).collect::<Vec<_>>().join(" → ")))
            }
            // web #1455: ◫ in a narrow room opens the panel on its list, with no tabs
            "narrow_panel_list" => {
                let list = self.launcher && self.hits.contains_key("side_panel_launcher");
                (list && panel_tabs == 0, format!("launcher {}, list drawn {list}, tabs {panel_tabs}", self.launcher))
            }
            // web #1433: Enter on the last tab's × shuts the panel and puts the focus on the card's first row
            "last_tab_keys" => {
                let card = !p.seen.is_empty();
                (card && panel_shut, format!("shut {panel_shut}, card's first row focused {card}"))
            }
            "narrow_panel_keys" => {
                let first = !p.seen.is_empty();
                (first && panel_shut && self.toggle_focused, format!("first item focused after Enter {first}, shut after Esc {panel_shut}, ◫ focused {}", self.toggle_focused))
            }
            // one dock width: Equipe has the Doc's width
            "dock_same_width" => {
                let people = self.hits.get("doc").filter(|_| self.nav.side == Some(panels::Side::People)).map_or(0.0, |r| r.width().round());
                (p.before > 0.0 && (people - p.before).abs() <= 1.0, format!("dock {} px for the Doc, {people} px for Equipe", p.before))
            }
            // closed: the panel is gone (no `sidebar` hit) and the ◧ that opens it again is still in the bar
            "team_connect_sidebar_closed" => (
                !self.sidebar_open && self.hits.contains_key("add_agent"),
                format!("sidebar open: {}, dialog drawn: {}", self.sidebar_open, self.hits.contains_key("add_agent")),
            ),
            "sidebar_shortcut" | "sidebar_toggle_button" => (
                !self.sidebar_open && !self.hits.contains_key("sidebar") && self.hits.contains_key("sidebar_toggle"),
                format!("sidebar open: {}, drawn: {}", self.sidebar_open, self.hits.contains_key("sidebar")),
            ),
            "thread_back_button" => {
                let here = self.room_id == p.want && !self.nav.home;
                (main && here, format!("view: {}, room kept: {here}", if main { "main" } else { "thread" }))
            }
            "messages_scroll" | "messages_scroll_left" | "messages_scroll_right" => ((self.msg_scroll - p.before).abs() > 1.0, format!("offset {} → {}", p.before, self.msg_scroll)),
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
            "room_switch_frees_images" => {
                let (now, left) = (panels::image_mb(&self.nav.files), self.room_id != std::env::var("DECO_ROOM").ok());
                (left && p.before > 0.0 && now == 0.0, format!("left the room: {left}; image textures {:.1} MB before, {:.1} MB after", p.before, now.abs()))
            }
            "room_switcher" => {
                let ok = p.want.is_some() && self.room_id == p.want && !self.switcher.active();
                (ok, format!("opened {:?}, expected {:?} ({} rooms)", self.room_id, p.want, self.rooms.len()))
            }
            "message_click_no_pin" => { let t = self.hits.contains_key("msg_toolbar"); (!t, if t { "the clicked message kept its toolbar" } else { "nothing held after the click" }.to_string()) }
            n if n.contains("waitbar") => match waited.flatten() {
                Some(v) => v,
                None => return,
            },
            "message_hover_toolbar" => { let t = self.hits.contains_key("msg_toolbar"); (t, if t { "toolbar drawn over the hovered message" } else { "no hover toolbar drawn" }.to_string()) }
            "write_open_org" => match people::org_verdict(&self.nav, self.frames_loaded > 1500) {
                None => return,
                Some(v) => v,
            },
            "write_people_dm" | "write_author_dm" => {
                let dm = self.room_id.as_deref().is_some_and(live::is_dm_id);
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
            "write_app_post" | "app_pin_opens" | "apps_panel" => {
                let page = self.app.as_ref().map(|a| (a.name.clone(), a.page.clone()));
                let (name, page) = page.unwrap_or_default();
                let (title, status) = (page["title"].as_str().unwrap_or(""), page["status"].as_str().unwrap_or(""));
                let shows = page["ready"] == "1" && !title.is_empty();
                let done = if p.name != "write_app_post" { shows } else { page["posted"] == "1" || status.starts_with("erro") };
                if !done && self.frames_loaded <= 1500 {
                    return;
                }
                let pass = done && shows && (p.name != "write_app_post" || page["posted"] == "1");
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
            // Enter in the composer: the row shows at once, the room's copy takes its place, exactly once
            // `write_composer_retry` (with DECO_COMPOSER_DEMO=failed): "Tentar de novo" on a failed row sends it once
            "write_composer_send" | "write_composer_retry" => {
                let room = self.room.as_ref();
                let text = if p.name == "write_composer_send" { actions::PROBE_SEND } else { DEMO_TEXT };
                let copies = room.map_or(0, |r| r.messages.iter().filter(|m| m.text == text).count());
                let unsent = room.map_or(0, |r| self.outbox.items(&r.room_id).len());
                if (copies == 0 || unsent > 0 || p.sent.is_none()) && self.error.is_none() && self.frames_loaded <= 1500 {
                    return;
                }
                let rows: Vec<_> = room.map(|r| self.outbox.items(&r.room_id).iter().map(|i| (i.status, i.error.clone())).collect()).unwrap_or_default();
                // the retry's room may hold copies of the demo text from earlier runs: its own send left none unsent
                let once = if p.name == "write_composer_send" { copies == 1 } else { copies >= 1 };
                (once && unsent == 0 && p.sent.is_some(), format!("{copies} copies in the room, unsent {rows:?}, missing {:?}, error {:?}, sent {:?}", p.missing, self.error, p.sent))
            }
            // a text over 4000 characters: a message with no text and the text as mensagem.md, none unsent, never as text
            "write_composer_long" => {
                let room = self.room.as_ref();
                let md = i18n::tr("mensagem.md");
                let as_file = |m: &&Message| m.text.trim().is_empty() && m.files.iter().any(|f| f["name"].as_str() == Some(md));
                let copies = room.map_or(0, |r| r.messages.iter().filter(as_file).count());
                let unsent = room.map_or(0, |r| self.outbox.items(&r.room_id).len());
                let long = room.is_some_and(|r| r.messages.iter().any(|m| m.text.contains("Texto longo enviado pelo desktop")));
                if (copies == 0 || unsent > 0 || p.sent.is_none()) && self.error.is_none() && self.comp.error.is_none() && self.frames_loaded <= 1500 {
                    return;
                }
                // the bench's web side may have sent its own before: at least one, and this send left nothing unsent
                (copies >= 1 && unsent == 0 && p.sent.is_some() && !long, format!("{copies} messages with {md}, text in the room {long}, unsent {unsent}, error {:?} {:?}", self.error, self.comp.error))
            }
            // jump.rs: the message the quote or the link names is the one highlighted (looked for in older pages)
            "quote_jump" | "message_link_jump" => {
                let lit = self.flash.map(|f| f.id.to_string());
                if lit.is_none() && (self.jump.is_some() || self.notice.is_none()) && self.frames_loaded <= 1500 {
                    return;
                }
                // and once the list settled, the message is where it landed: in the middle (or as close as the scroll
                // goes), not sent back down to the newest line by the scroll's own animation
                if lit.is_some() && self.landing.is_some() && self.frames_loaded <= 1500 {
                    return;
                }
                let (row, list) = (self.hits.get("flash").copied(), self.hits.get("messages").copied());
                let off = row.zip(list).map(|(r, l)| r.center().y - l.center().y);
                let edge = self.msg_scroll <= 0.5 || self.msg_at_bottom;
                let landed = off.is_some_and(|o| o.abs() <= jump::CENTER_SLACK || edge) && row.zip(list).is_some_and(|(r, l)| l.intersects(r));
                (
                    lit.is_some() && lit == p.want && landed,
                    format!("highlighted {lit:?}, want {:?}, off the middle {off:?}, notice {:?}", p.want, self.notice.as_ref().map(|n| &n.0)),
                )
            }
            // actions.rs: the owner's ⋯ "Ver histórico": the dialog is up and the room sent that message's versions
            "message_history" => {
                let id = actions::probe_msg();
                // only an answer to this ask counts, never one cached from an earlier open
                let after = self.acts.history.map_or(u64::MAX, |a| a.after);
                let n = id.and_then(|id| self.room.as_ref()?.live.as_ref()?.history.get(&id).filter(|(seq, _)| *seq > after).map(|(_, v)| v.len()));
                let open = self.hits.contains_key("history_dialog");
                // and its list laid out (a scroll area learns its height on the frame after it first shows)
                if (n.is_none() || p.running()) && self.frames_loaded <= 1500 {
                    return;
                }
                (open && n.is_some_and(|n| n > 0), format!("message {id:?}: dialog {open}, versions {n:?}"))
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
            // Baixar for real: the file landed and its "Salvo em Downloads: name" notice is up
            "write_file_download" => {
                let notice = self.notice.as_ref().map(|n| n.0.clone()).unwrap_or_default();
                let saved = notice.starts_with(i18n::tr("Salvo em Downloads: {name}").trim_end_matches("{name}"));
                if !saved && self.frames_loaded <= 1500 {
                    return;
                }
                (saved, notice)
            }
            w if w.starts_with("write_people_") => match people::people_verdict(&self.nav, &w["write_people_".len()..], self.frames_loaded > 1500) {
                None => return,
                Some(v) => v,
            },
            "write_call_audio" => match call_verdict {
                None => return,
                Some(v) => v,
            },
            w if w.starts_with("write_") => match actions::write_verdict(&self.error, self.acts.done, p.sent.as_deref(), p.missing, self.frames_loaded > 1500) {
                None => return,
                Some(v) => v,
            },
            other => match live_ui::probe_verdict(other, self.room.as_deref(), &thread, p.before, &self.hits, self.frames_loaded > 1500) {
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
            // now: the Undo toast lasts 5 s, a notice 2.4 s, a highlight 1.8; a scripted state is the one its last
            // step left
            // a doc app on screen: maybe_screenshot waits for its webview's own snapshot (egui's picture has a hole there)
            let web = self.doc_apps.values().any(|d| matches!(d, DocApp::Web(a, _) if a.view.is_some() && a.visible.is_positive()));
            if p.name.ends_with("_jump") || p.name.ends_with("_keeps_reply") || p.name == "write_thread_start" || (p.name.ends_with("steps") && !web) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
            return; // DECO_PROBE + DECO_SCREENSHOT: a picture of the state after the script instead of the verdict
        }
        p.report(pass, &detail);
    }

    /// You at the rail's foot (web AccountRow `rail`, decocms/chat#1632; Pamela's mock "J evoluída", thread 1cc52090):
    /// your face with its online dot on the face's corner and "Nome · Online" as its tooltip; with names (⌘⇧D), a row
    /// with the face, your name, "Online" and ›. A click opens your settings, as your row at the sidebar's foot did (the
    /// app's version is on that page's foot).
    fn rail_me(&mut self, ui: &mut egui::Ui, r: egui::Rect, named: bool, p: &Palette) {
        let resp = ui.interact(r, egui::Id::new("rail_me"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        self.hits.insert("rail_me".into(), r);
        let name = if self.my_name.is_empty() { self.me.clone() } else { self.my_name.clone() };
        // an expired session is not online either, and says why (not the network)
        let online = live_ui::you_online(self.room.as_deref(), &self.me, self.offline || self.expired);
        let status = i18n::tr(if self.expired && !self.offline {
            "Sessão expirada"
        } else if online {
            "Online"
        } else {
            "Offline"
        });
        if named {
            ui.painter().rect_filled(r, radius::MD, if resp.hovered() { p.sidebar_accent } else { theme::mix(p.sidebar, p.sidebar_accent, 0.5) });
        } else if resp.hovered() {
            ui.painter().rect_filled(r, radius::MD, p.sidebar_accent);
        }
        let face = if named { egui::Rect::from_center_size(pos2(r.left() + 20.0, r.center().y), Vec2::splat(28.0)) } else { egui::Rect::from_center_size(r.center(), Vec2::splat(28.0)) };
        avatar::paint(ui.ctx(), ui.painter(), face, &self.me);
        let dot = rail::me_dot(face);
        self.hits.insert("rail_me_dot".into(), egui::Rect::from_center_size(dot, Vec2::splat(9.0)));
        // the probe `presence_drawn`: the open room has you online
        if online && self.room.as_ref().is_some_and(|r| r.live.is_some()) {
            self.hits.insert("presence".into(), egui::Rect::from_center_size(dot, Vec2::splat(9.0)));
        }
        ui.painter().circle_filled(dot, 6.0, if named { theme::mix(p.sidebar, p.sidebar_accent, 0.5) } else { p.sidebar });
        ui.painter().circle_filled(dot, 4.5, if online { p.brand } else { p.subtle_fg });
        if named {
            let x = face.right() + 10.0;
            let chev = egui::Rect::from_center_size(pos2(r.right() - 14.0, r.center().y), Vec2::splat(14.0));
            let mut job = egui::text::LayoutJob::simple_singleline(name.clone(), ds::body(ds::weight::MEDIUM), p.foreground);
            job.wrap = egui::text::TextWrapping::truncate_at_width((chev.left() - 6.0 - x).max(10.0));
            let g = ui.fonts_mut(|f| f.layout_job(job));
            ui.painter().galley(pos2(x, r.center().y - 8.0 - g.size().y / 2.0), g, p.foreground);
            ui.painter().text(pos2(x, r.center().y + 9.0), egui::Align2::LEFT_CENTER, status, ds::meta(), p.muted_fg);
            icons::paint(ui.painter(), chev, Icon::ChevronRight, 14.0, p.muted_fg);
        }
        let resp = if named { resp } else { resp.ds_tooltip_side(format!("{name} · {status}"), Side::Right, 8.0) };
        if resp.clicked() {
            self.open_settings();
        }
    }

    /// Names on the rail, or only its icons (the rail's foot button, ⌘⇧D as Slack's sidebar): flips the person's
    /// choice. Turned on in a window too narrow for them, the window grows to hold them, as far as the screen lets it;
    /// a screen that can't fit them keeps the icons, and the next press turns the choice off again (never stuck on).
    fn toggle_rail_names(&mut self, ctx: &egui::Context) {
        self.rail_ui.wide = !self.rail_ui.wide;
        let size = ctx.content_rect().size();
        if self.rail_ui.wide && size.x < folders::WIDE_MIN_WINDOW {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(folders::WIDE_MIN_WINDOW, size.y)));
        }
    }

    /// The web's rail (app-navigation/AppNavigation.svelte): the cube, a short rule, the rooms as 36 px marble tiles
    /// 10 px apart (the open one marked by a 3×24 bar at the rail's edge), then grid, search and + at the bottom.
    /// On macOS all of it sits `rail_lift` lower than the web's, clear of the traffic lights; elsewhere where the web's does.
    fn rail(&mut self, ui: &mut egui::Ui, p: &Palette) {
        if ui.ctx().input_mut(|i| i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, Key::D)) {
            self.toggle_rail_names(ui.ctx());
        }
        // the icon column (RAIL_W) and, chosen and with room for them, the names beside it (folders.rs rail_width)
        self.rail_ui.width = folders::rail_width(self.rail_ui.wide, ui.ctx().content_rect().width());
        let named = self.rail_ui.named();
        egui::Panel::left("rail")
            .exact_size(self.rail_ui.width)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(p.sidebar))
            .show(ui, |ui| {
                let full = ui.max_rect();
                // the tiles' column: the rail's middle while it is only icons, its left 68/72 with names
                let col = full.left() + RAIL_W / 2.0;
                // a rule across the rail (the web's Separator, `border`): 36 wide under the column (its tiles' width), or
                // the names' width
                let rule = |painter: &egui::Painter, top: f32| {
                    let r = if named { egui::Rect::from_min_max(pos2(full.left() + 16.0, top), pos2(full.right() - 16.0, top + 1.0)) } else { egui::Rect::from_min_size(pos2(col - 18.0, top), vec2(36.0, 1.0)) };
                    painter.rect_filled(r, 0.0, p.border);
                };
                let lift = rail_lift(ui.ctx().zoom_factor());
                window_drag(ui, egui::Rect::from_min_size(full.min, vec2(full.width(), 62.0 + lift)), "rail_drag");
                // The web's motion runs on a clock; scripted runs (screenshots, probes) stay still, as the bench's web
                // does (reduced motion).
                let still = ds::motion::reduce_motion();
                let now = live_ui::now_ms();
                let working = !still && self.rooms.iter().any(|r| r.busy_until > now);
                let mut moving = self.spin.tick(working);
                // the cube (RailCube.svelte): a 48 pt canvas around the 36 pt tile, the shader's own picture
                let home_c = pos2(col, full.top() + lift + 42.0);
                // the rooms you starred (convos.rs): tiles under the cube, in one block with it; 0 when off (DECO_ACTIVE_CONVOS=0)
                let below = self.rail_convos(ui, home_c, full.left(), p);
                // the cube is Home (web RailButton "home"); with names, its row with its name beside it (under the cube:
                // the row's band is painted first): "Inbox" where it opens the Inbox room, else "Início" (web AppNavigation)
                let cube_name = smart_inbox::cube_name(self.live || self.smart.id.is_some());
                let home_row = egui::Rect::from_min_max(pos2(full.left(), home_c.y - 18.0), pos2(full.right(), home_c.y + 18.0));
                let home = if named { home_row } else { egui::Rect::from_center_size(home_c, Vec2::splat(40.0)) };
                let home_resp = ui.interact(home, egui::Id::new("rail_home"), Sense::click());
                if named {
                    let tile = egui::Rect::from_center_size(home_c, Vec2::splat(36.0));
                    live_ui::rail_name(ui.painter(), home_row, tile, cube_name, self.cube > 0, self.inbox_place(), home_resp.hovered(), p);
                }
                ui.painter().add(cube::callback(egui::Rect::from_center_size(home_c, Vec2::splat(48.0)), &self.spin, ui.visuals().dark_mode));
                // the Inbox is the place: the open tile's bar on the edge
                if self.inbox_place() {
                    live_ui::rail_mark(ui.painter(), egui::Rect::from_min_size(pos2(full.left(), home_c.y - 12.0), vec2(3.0, 24.0)), p.foreground);
                }
                if self.cube > 0 {
                    let tile = egui::Rect::from_center_size(home_c, Vec2::splat(36.0));
                    self.hits.insert("cube_count".into(), live_ui::count_badge(ui.painter(), tile.max + vec2(2.0, 2.0), self.cube, p));
                }
                // the ✻'s turn, in steps (ds::motion::loop_frame)
                let star = if still { 0.0 } else { ds::motion::star_turn(ui.input(|i| i.time)) };
                self.hits.insert("rail_home".into(), home);
                let tip = match (working, self.waiting) {
                    (true, _) => format!("{} · {}", cube_name, i18n::tr("um agente está trabalhando")),
                    _ => cube_name.to_string(),
                };
                if home_resp.ds_tooltip_side(tip, Side::Right, 8.0).clicked() {
                    // the Inbox room (smart_inbox.rs); the old home when the server has none for you
                    self.cube_click();
                }
                // 8 under the cube's 40 pt button (or the stars' block, `below`), 8 over the first tile (web gap-2, the
                // list's py-1.5 taken back by the rule's -mb-1.5)
                rule(ui.painter(), full.top() + lift + 70.0 + below);
                // bottom: home (grid), search (⌘K), new room, the names button
                let mut y = full.bottom() - 28.0;
                let search = format!("{} ({MOD_KEY}K)", i18n::tr("Buscar")); // RailButton: `${label} (${hint})`
                let names = format!("{} ({MOD_KEY}{SHIFT_KEY}D)", i18n::tr(if self.rail_ui.wide { "Esconder nomes" } else { "Mostrar nomes" }));
                // the sidebar's ◧ (layout-left, the top bar's ⌘\ and the panels' own toggle), the same in both states as
                // theirs; the tooltip says which (Pamela, thread ed209af5 m6880: » / « did not read as the sidebar)
                let names_icon = Icon::LayoutLeft;
                let corporate = company::corporate_domain(&self.me).is_some();
                // With names (option B, thread ed209af5): one row at the rail's foot, left to right grid, search, guide,
                // new, and the names button at its right end, under a rule; the tooltips above them. Only icons: the
                // column, bottom up, the web's order top down: … search, ? (help-circle, its menu), new, names.
                let row_y = full.bottom() - 28.0;
                let slot = |key: &str| rail::foot_x(key, corporate, col, full.right()).unwrap_or(col);
                let side = if named { Side::Top } else { Side::Right };
                // you (web AccountRow `rail`, decocms/chat#1632): only icons, your face at the very foot, under the
                // buttons; with names, a row (face, name, Online) right over the buttons' row, the rule over it
                let me = rail::me_rect(named, col, full.left(), full.right(), row_y);
                self.rail_me(ui, me, named, p);
                if named {
                    rule(ui.painter(), me.top() - 6.0);
                } else {
                    y = me.center().y - rail::ME_STEP;
                }
                // the grid is Salas da empresa (company.rs), above search, for a company email only; the cube is the home
                for (key, icon, tip) in [("names", names_icon, names.as_str()), ("new", Icon::Plus, i18n::tr("Nova sala")), ("guide", Icon::HelpCircle, i18n::tr("Ajuda e tour")), ("search", Icon::Search, search.as_str()), ("grid", Icon::Grid, "")] {
                    let r = egui::Rect::from_center_size(if named { pos2(slot(key), row_y) } else { pos2(col, y) }, Vec2::splat(32.0));
                    if key == "grid" {
                        if corporate {
                            self.company_button(ui, r, side, p);
                            y -= 36.0;
                        }
                        continue;
                    }
                    let resp = ui.interact(r, egui::Id::new(("rail_btn", key)), Sense::click()).ds_tooltip_side(tip, side, 8.0);
                    // ?: the guide room, the tour or the welcome again (onboarding.rs), what is new and a feedback (feedback.rs)
                    let mut help = None;
                    if key == "guide" {
                        let hits = &mut self.hits;
                        // `w-52`; with names the web opens it from the button's left
                        let align = if named { ds::float::Align::Start } else { ds::float::Align::End };
                        ds::menu::Dropdown::new(&resp).side(side, 8.0).align(align).width(208.0).show(|m| {
                            let en = i18n::english();
                            for (what, icon, label) in [
                                ("open", Icon::BookOpen, i18n::tr("Abrir o guia")),
                                ("tour", Icon::PlayLine, i18n::tr("Ver o tour")),
                                // the web's "Rever onboarding" (`?onboarding=1`): the welcome from the start, for anyone
                                ("onboarding", Icon::Refresh, i18n::tr("Rever onboarding")),
                                ("news", Icon::Stars, feedback::say(en, "Novidades")),
                                ("feedback", Icon::MessageDots, feedback::say(en, "Mandar feedback")),
                            ] {
                                if what == "news" {
                                    m.separator();
                                }
                                let row = m.item(ds::menu::Item::new(label).icon(icon));
                                hits.insert(format!("rail_guide_{what}"), row.rect);
                                if row.clicked() {
                                    help = Some(what);
                                }
                            }
                        });
                    }
                    match help {
                        Some("open") => self.open_guide(),
                        Some("tour") => self.tour_again(),
                        Some("onboarding") => self.onboarding_again(),
                        Some("news") => self.open_news(),
                        Some("feedback") => self.open_feedback(),
                        _ => {}
                    }
                    if resp.hovered() {
                        ui.painter().rect_filled(r, radius::MD, p.sidebar_accent);
                    }
                    icons::paint(ui.painter(), r, icon, 18.0, if resp.hovered() { p.foreground } else { p.muted_fg });
                    self.hits.insert(format!("rail_{key}"), r);
                    if resp.clicked() {
                        match key {
                            "names" => self.toggle_rail_names(ui.ctx()),
                            "new" => self.nav.dialog = Some(panels::Dialog::NewRoom { text: String::new(), icon: None }),
                            "search" => self.nav.search.open(),
                            // its menu above
                            _ => {}
                        }
                    }
                    y -= 36.0;
                }
                if named {
                    // the list ends 8 over the foot's rule: as if the column were one button tall
                    y = me.top() - 6.0 - 8.0 - 20.0;
                }
                // DMs with something new, right under Home (web RailDm, like Discord): the person's face (size-9, round),
                // the new messages as the red number inside its bottom right corner; a click opens the DM, a right
                // click is its menu. The block: py-1.5, faces gap-2.5, then gap-2.5, a 36 × 1 line, and the parent's gap-2
                // (46 pt a face + 21). The web never caps it (its rooms shrink, then its bottom buttons go off-screen);
                // here the faces stop where the rooms would get less than one tile, so nothing lands on ?/🔍/+.
                let mut list_top = full.top() + lift + 73.0 + below;
                let current = if self.nav.home { None } else { self.room_id.clone() };
                // the rooms' list ends at the top bottom button's edge (y is one step above it: its centre 36 up, 16 to its top)
                let list_bottom = y + 36.0 - 16.0;
                let fits = ((list_bottom - RAIL_MIN_LIST - list_top - 21.0) / 46.0).floor().max(0.0) as usize;
                let fresh: Vec<(RoomRef, String)> =
                    live::unread_dms(&self.dms, self.own_dm_ref.as_ref(), &self.me, current.as_deref()).into_iter().take(fits).collect();
                // the home's sidebar lists your DMs too (dm_nav: the home, or a DM open): a held menu (DECO_NAV) opens there
                let side_dms = self.nav.home || current.as_deref().is_some_and(|id| self.is_conversation(id));
                if !fresh.is_empty() {
                    let mut open = None;
                    let mut ty = list_top + 6.0;
                    for (r, email) in &fresh {
                        let tile = egui::Rect::from_min_size(pos2(col - 18.0, ty), Vec2::splat(36.0));
                        // with names, the whole row is the DM's, its name beside the face (new messages: strong)
                        let row = egui::Rect::from_min_max(pos2(full.left(), tile.top()), pos2(full.right(), tile.bottom()));
                        let resp = ui.interact(if named { row } else { tile }, egui::Id::new(("rail_dm", &r.room_id)), Sense::click());
                        ds::name(&resp, &r.title);
                        if named {
                            live_ui::rail_name(ui.painter(), row, tile, &r.title, true, false, resp.hovered(), p);
                        }
                        if inbox_chat::is_owner_only(&r.room_id) {
                            inbox_chat::face(ui.ctx(), ui.painter(), tile, &r.room_id);
                        } else {
                            avatar::paint(ui.ctx(), ui.painter(), tile, email);
                        }
                        // its row's red number (web RailDm `row.red`, decocms/chat#1517: 1 per unread DM), none without one
                        if r.waits > 0 {
                            let count = live_ui::count_badge(ui.painter(), tile.max + vec2(2.0, 2.0), r.waits, p);
                            self.hits.insert(format!("rail_dm_count_{}", r.room_id), count);
                        }
                        self.hits.insert(format!("rail_dm_{}", r.room_id), tile);
                        let resp = resp.ds_tooltip_side(live_ui::rail_tip(r), Side::Right, 8.0).on_hover_cursor(egui::CursorIcon::PointingHand);
                        if resp.clicked() {
                            open = Some(r.room_id.clone());
                        }
                        let held = (!side_dms && self.room_menu.held_menu(&r.room_id)).then(|| tile.center());
                        ds::menu::ContextMenu::new(&resp).kind(ds::menu::Kind::Dropdown).width(room_menu::WIDTH).held(held).show(|m| self.room_menu_items(m, r, true, false, p));
                        ty += 46.0;
                    }
                    rule(ui.painter(), ty);
                    list_top = ty + 1.0 + 6.0 + 8.0;
                    if let Some(id) = open {
                        self.open_room(&id);
                    }
                }
                let list = egui::Rect::from_min_max(pos2(full.left(), list_top), pos2(full.right(), list_bottom));
                // the tour's "Suas salas" (onboarding.rs): the tiles' column, as far as it has tiles
                if !self.rooms.is_empty() {
                    let tiles = (self.rooms.len() as f32 * 46.0 + 6.0).min(list.height());
                    self.hits.insert("rail_rooms".into(), egui::Rect::from_min_size(list.min + vec2(10.0, 0.0), vec2(list.width() - 20.0, tiles)));
                }
                let mut list_ui = ui.new_child(egui::UiBuilder::new().id_salt("rail_list").max_rect(list));
                list_ui.set_clip_rect(list);
                // DECO_RAIL_END=1 (screenshots): the list opens scrolled to its end
                let end = std::env::var_os("DECO_RAIL_END").is_some();
                egui::ScrollArea::vertical().id_salt("rail").stick_to_bottom(end).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(&mut list_ui, |ui| {
                    ui.add_space(6.0);
                    ui.spacing_mut().item_spacing.y = RAIL_GAP;
                    moving |= self.rail_list(ui, p, star, still);
                    // the gap between tiles after the last one too (the cursor already stands one item_spacing past
                    // it; a zero space makes the content take it in): scrolled to the end, the last tile sits as far
                    // from the bottom buttons as from the tile above, and its red number (10 pt past it) stays whole
                    ui.add_space(0.0);
                });
                if moving {
                    ds::motion::loop_frame(ui.ctx());
                }
            });
    }

    /// The threads' box beside the chat (web Sidebar in room-layout/threadsBox, decocms/chat#1784), in the surface's inside
    /// (`inner`): the width its column takes, 0 while it is closed (its ◧, the top bar's, ⌘\).
    fn sidebar(&mut self, ui: &mut egui::Ui, inner: egui::Rect, p: &Palette) -> f32 {
        let t = self.box_shown(ui.ctx());
        if t <= 0.0 {
            return 0.0;
        }
        self.threads_box(ui, inner, t, |app, ui, p| app.sidebar_body(ui, p), p);
        (place::BOX_COLUMN * t).round()
    }

    /// How much of the threads' box shows (0..1), one state for the rooms and the Inbox: it slides for the DS's float time,
    /// or not at all with reduced motion.
    pub(crate) fn box_shown(&self, ctx: &egui::Context) -> f32 {
        ctx.animate_bool_with_easing(egui::Id::new("threads_box"), self.sidebar_open, ds::motion::ease_out_cubic)
    }

    /// The box in the surface's inside (`inner`), with what `body` draws in it.
    pub(crate) fn threads_box(&mut self, ui: &mut egui::Ui, inner: egui::Rect, shown: f32, body: impl FnOnce(&mut Self, &mut egui::Ui, &Palette), p: &Palette) {
        let rect = place::box_rect(inner, shown);
        let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("threads_box").max_rect(rect.shrink(1.0)));
        ui.set_clip_rect(rect.intersect(inner));
        place::paint_box(ui.painter(), rect, p);
        body(self, &mut ui, &place::box_palette(p));
    }

    /// The box over the chat (threads_peek.rs, web decocms/chat#1632 "B · hover"): the same box in the same place, with
    /// shadow-lg; it pushes nothing.
    fn sidebar_peek(&mut self, ctx: &egui::Context, shown: egui::Rect, p: &Palette) {
        egui::Area::new(egui::Id::new("sidebar_peek")).order(egui::Order::Middle).fixed_pos(shown.min).constrain(false).show(ctx, |ui| {
            ui.painter().add(egui::Shape::Vec(ds::elevation::outer(shown, radius::XL, &ds::elevation::SHADOW_LG)));
            place::paint_box(ui.painter(), shown, p);
            ui.allocate_exact_size(shown.size(), Sense::hover());
            let mut body = ui.new_child(egui::UiBuilder::new().id_salt("sidebar_peek_body").max_rect(shown.shrink(1.0)));
            body.set_clip_rect(shown);
            self.peeking = true;
            self.sidebar_body(&mut body, &place::box_palette(p));
            self.peeking = false;
        });
    }

    /// The place is the Inbox (web `inboxPlace`): its landing, its own chat, a thread open beside its list, a DM or a group.
    /// The rail's open mark is on the cube then, and the top bar starts with the Inbox.
    pub(crate) fn inbox_place(&self) -> bool {
        self.nav.home || self.smart_sidebar_here() || self.room_id.as_deref().is_some_and(|id| self.is_conversation(id))
    }

    /// The open room as the rail marks it: none while the place is the Inbox.
    pub(crate) fn rail_open(&self) -> Option<&str> {
        self.room_id.as_deref().filter(|_| !self.inbox_place())
    }

    /// The start of every top bar, left to right in `ui`: ◧ while the threads' box is closed, ← →, and the Inbox's pill
    /// when the place is the Inbox, with › after it when something follows (`more`).
    pub(crate) fn bar_start(&mut self, ui: &mut egui::Ui, more: bool, p: &Palette) {
        ui.spacing_mut().item_spacing.x = 4.0;
        if !self.sidebar_open {
            // no tooltip over the open peek: it would cover the search
            let toggle = sidebar_toggle(ui, !self.threads_peek.is_open(), p);
            self.hits.insert("sidebar_toggle".into(), toggle.rect);
            if toggle.clicked() {
                self.sidebar_open = true;
            }
        }
        // ← → after it: back and forward (as ⌘[ ⌘] / Alt+← →, the mouse's buttons)
        let (can_back, can_fwd) = (self.can_back(), self.history.can_forward(&self.place()));
        if history_button(ui, true, can_back, p).clicked() {
            self.back();
        }
        if history_button(ui, false, can_fwd, p).clicked() {
            self.forward();
        }
        if self.inbox_place() {
            let w = place::pill_width(ui, "Inbox", place::PILL_MAX, p);
            let (r, _) = ui.allocate_exact_size(vec2(w, place::PILL_H), Sense::hover());
            place::paint_pill(ui, r, place::PILL_MAX, &place::Pill { title: "Inbox", tint: Some(place::INBOX_TINT), icon: place::Icon::Cube }, p);
            self.hits.insert("inbox_pill".into(), r);
            if more {
                chevron(ui, p);
            }
        }
    }

    /// The top bar where only the box shows under it: the bar's start and the room's pill.
    fn box_bar(&mut self, ui: &mut egui::Ui, bar: egui::Rect, p: &Palette) {
        ui.painter().hline(bar.x_range(), bar.bottom() - 0.5, Stroke::new(1.0, p.border));
        window_drag(ui, bar, "top_drag");
        let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("box_bar").max_rect(bar.shrink2(vec2(13.0, 0.0))).layout(Layout::left_to_right(Align::Center)));
        ui.set_clip_rect(bar);
        let inbox = self.inbox_place();
        self.bar_start(&mut ui, false, p);
        if !inbox {
            self.room_crumb(&mut ui, true, 0.0, p);
        }
    }

    /// What the sidebar draws in `ui.max_rect()`: in its panel, or over the chat in the peek (threads_peek.rs).
    fn sidebar_body(&mut self, ui: &mut egui::Ui, p: &Palette) {
        // the box inside its hairline (place.rs)
        let full = ui.max_rect();
        self.hits.insert(if self.peeking { "sidebar_peek" } else { "sidebar" }.into(), full);
        let (l, r) = (full.left() + place::BOX_PAD, full.right() - place::BOX_PAD);
        // a room never seen: its frame with the name the rail knows, skeleton rows for its threads
        let loading = self.room.is_none();
        let Some(room) = self.room.clone().or_else(|| {
            let id = self.room_id.clone()?;
            let title = self.rooms.iter().find(|r| r.room_id == id).map(|r| r.title.clone()).unwrap_or_default();
            Some(Arc::new(Room { room_id: id, title, ..Default::default() }))
        }) else {
            // no room open: the home's foot with the update card and the invites when they are up, where a
            // room's foot has them
            let update = self.foot_update();
            if update.is_some() || self.foot_cards_height() > 0.0 {
                let foot = panels::cards_foot_rect(ui.ctx(), l, r, full.bottom(), update.as_ref(), self.foot_cards_height());
                let row = panels::cards_foot(ui, foot, "update_row", update.as_ref(), p);
                self.foot_cards(ui, foot.left(), foot.right(), foot.top() + panels::update_space(ui.ctx(), update.as_ref(), foot.width()), p);
                if let Some((rect, clicked)) = row {
                    self.hits.insert("update_row".into(), rect);
                    if let Some(id) = clicked {
                        self.foot_update_click(&id);
                    }
                }
            }
            return;
        };
        // A DM or a group conversation: the sidebar is the home's (web Sidebar with a DM and appNavigation →
        // DmNav; a group too, decocms/chat#1098: no thread list, no room bar), you at its foot.
        let dm = self.room_id.clone().filter(|id| self.is_conversation(id));
        // the Inbox room, a DM once the Inbox is known and a thread opened from Pra você: Pra você | DMs (smart_inbox.rs,
        // web SmartSidebar)
        let smart = self.smart_sidebar_here();
        if smart || dm.is_some() {
            let id = dm.unwrap_or_default();
            let update_h = panels::update_space(ui.ctx(), self.foot_update().as_ref(), r - l) + self.foot_cards_height();
            // your agent's row (the official chat channel has none); you are on the rail's foot (decocms/chat#1632)
            let account_h = if chat_channel::is_id(&id) { 0.0 } else { FOOT_AGENT_H };
            let foot = egui::Rect::from_min_max(pos2(l, full.bottom() - 8.0 - account_h - update_h), pos2(r, full.bottom() - 8.0));
            self.sidebar_foot(ui, foot, &room, p);
            // the call you are in, over the foot (CallPanel)
            let call_h = self.call_panel_height();
            if call_h > 0.0 {
                self.call_panel(ui, egui::Rect::from_min_max(pos2(l, foot.top() - call_h), pos2(r, foot.top() - 8.0)), p);
            }
            let area = egui::Rect::from_min_max(full.min, pos2(full.right(), foot.top() - call_h - 8.0));
            if smart {
                self.smart_nav(ui, area, p);
            } else {
                self.dm_nav(ui, area, Some(&id), p);
            }
            return;
        }
        // The inbox (web room-sidebar/InboxList + InboxRow): the top bar and its pills (version B), then one
        // two-line row per thread, under the Fixados block; only the rows scroll.
        let me = self.me.clone();
        let handles: Vec<String> = [self.my_name.split(' ').next().unwrap_or(""), me.split('@').next().unwrap_or("")]
            .iter()
            .map(|h| inbox::fold(h))
            .filter(|h| !h.is_empty())
            .collect();
        let waiting: std::collections::HashSet<&str> = self.waits.iter().filter(|w| w.book_id == room.room_id).map(|w| w.thread.as_str()).collect();
        let hidden = self.hidden_threads();
        let sending = sending_at(&self.outbox, &room.room_id);
        let key = {
            let mut waits: Vec<String> = waiting.iter().map(|w| w.to_string()).collect();
            let mut sent: Vec<(String, i64)> = sending.iter().map(|(t, at)| (t.clone(), *at)).collect();
            (waits.sort(), sent.sort());
            (me.clone(), handles.clone(), waits, sent)
        };
        let mut lines = room_memo::get(&mut self.lines_memo, &room, key, || inbox_lines(&room, &me, &handles, &waiting, &sending)).clone();
        if let Some(counts) = self.thread_counts.get(&room.room_id) {
            for l in lines.iter_mut() {
                l.needs_you = counts.get(&l.id).copied().filter(|_| live::counted(&room.room_id, &l.id, &hidden)).unwrap_or(0);
            }
        }
        // an unread m<message> wait of /api/me is a mention too (web badge.ts: who a message @tags)
        for l in lines.iter_mut() {
            l.mention |= !l.done && self.waits.iter().any(|w| w.book_id == room.room_id && w.thread == l.id && w.r#ref.starts_with('m'));
        }
        // Pra você follows the server (room_for_you.rs, web RoomScene `scopedForYou` + InboxList `whole`): a row is
        // in when it is open, not dismissed, and the server lists it, it waits on you, or it is in the room's own
        // bounded preview (while the server's scope is incomplete, before its answer and when it failed)
        let now = Instant::now();
        if let Some(read) = self.room_for_you.open(&room.room_id) {
            self.tx.send(Cmd::RoomForYou(read)).ok();
        }
        self.room_for_you.waits(room_for_you::waits_signature(&self.waits, &room.room_id), now);
        match self.room_for_you.tick(now) {
            (Some(read), _) => _ = self.tx.send(Cmd::RoomForYou(read)),
            (None, Some(wait)) => ui.ctx().request_repaint_after(wait),
            (None, None) => {}
        }
        let (scoped, preview, local_more) = {
            let mut order: Vec<&InboxLine> = lines.iter().collect();
            order.sort_by(|a, b| inbox_order(a, b));
            let rows: Vec<room_for_you::Row> = order
                .iter()
                .map(|l| room_for_you::Row {
                    id: &l.id,
                    local: l.for_you,
                    need: l.need,
                    done: l.done,
                    dismissed: room.dismissed(&l.id) || self.smart.dismissals.hides(&format!("{}/{}", room.room_id, l.id)),
                })
                .collect();
            let scope = &self.room_for_you;
            let preview = room_for_you::preview(&rows, scope.complete, room_for_you::preview_limit(scope));
            let more = room_for_you::local_more(&rows, scope.complete, &preview);
            let scoped: HashSet<String> = rows.iter().filter(|r| room_for_you::in_scope(r, &scope.ids, &preview)).map(|r| r.id.to_string()).collect();
            (scoped, preview, more)
        };
        self.room_for_you.preview_changed(&preview, now);
        for l in lines.iter_mut() {
            l.for_you = scoped.contains(&l.id);
        }
        let n_you = lines.iter().filter(|r| r.for_you).count();
        // the room opens on the chip you last picked, "Pra você" until you pick another (ChipLanding)
        if self.filter == "done" {
            self.filter = "all"; // no Done chip any more (decocms/chat#1402)
        }
        // the landing waits for the server's first answer while nothing is for you yet (web `scopeLoading`), and
        // while that read failed (web InboxList `wait = … || scopedForYou?.retry`)
        let scope_loading = self.room_for_you.loading() && n_you == 0;
        let scope_failed = self.room_for_you.failed();
        self.chip_landing.land(&room.room_id, loading || scope_loading || scope_failed, &mut self.filter);
        let landed_on = self.filter;
        // version B (web list-pills, decocms/chat#1564): the top bar (the search, always open, and + Nova thread
        // in this room when you are in it), then the pills Pra você, Todas and Não lidas N (no pin button, no ⇅);
        // the room's pinned items are the Fixados block on top of the list, under every pill
        let was_searching = self.inbox_search;
        let (bl, br) = (l, r);
        let bar = egui::Rect::from_min_max(pos2(bl, full.top() + place::BOX_PAD), pos2(br, full.top() + place::BOX_PAD + 32.0));
        let member = is_member(&room.members, &me);
        let (searching, plus) = self.list_top_bar(ui, bar, i18n::tr("Buscar na sala"), member.then_some(("room_new_thread", i18n::tr("Nova thread"))), p);
        let bar_end = bar.bottom() + 8.0;
        // the room's + opens Nova thread with the room fixed (web RoomNewThread → NewThreadLauncher)
        if plus.as_ref().is_some_and(|r| r.clicked()) {
            self.open_new_thread(new_thread::Target::Room { room: room.room_id.clone(), title: room.title.clone() });
        }
        if searching || was_searching {
            // the words also search the room's messages: the Search pane beside the chat (convo_search.rs),
            // with its person filter; no words give the column back
            let words = if searching { self.inbox_query.clone() } else { String::new() };
            let f = self.csearch.of(&room.room_id);
            let next = room_search_filter(&f, &words, searching);
            if next != f && !self.is_conversation(&room.room_id) {
                self.convo_search_set(next);
            }
            self.convo_search_frame(ui.ctx());
        }
        self.inbox_search = searching;
        let pills_row = egui::Rect::from_min_max(pos2(bl, bar_end), pos2(br, bar_end + PILL_H));
        let pill_keys = list_pills::ROOM_PILLS;
        if !pill_keys.contains(&self.filter) {
            self.filter = "all";
        }
        if !searching {
            // Não lidas' number: every thread of the room with something new for you (web InboxList `counts`)
            let unread = lines.iter().filter(|l| list_pills::shows(list_pills::ListFilter::Unread, &line_facts(l, &room))).count();
            let pills: Vec<Pill> = pill_keys
                .iter()
                .map(|key| {
                    let (label, tip) = match *key {
                        "you" => ("Pra você", "Threads que esperam por você"),
                        "all" => ("Todas", "Todas as threads da sala, feitas também"),
                        _ => ("Não lidas", "Só as threads com novidade para você"),
                    };
                    Pill { key, label: i18n::tr(label), tip: i18n::tr(tip), count: (*key == "unread").then_some(unread) }
                })
                .collect();
            if let Some(i) = list_pills(ui, pills_row, &pills, self.filter, "room", &mut self.hits, p) {
                self.filter = pill_keys[i];
            }
            parity::mark(ui, "sidebar.chips", pills_row); // web [data-list-pills]
        }
        // a pill clicked above is your pick: the next rooms open on it too (ChipLanding)
        if self.filter != landed_on {
            let key = self.filter;
            self.chip_landing.pick(&room.room_id, key, &mut self.filter);
        }
        // the room's pinned items on top of the list, under every pill (Gui, deco.chat b1e9be13fb69 thread 88ee3af0,
        // m12181: B as Pamela made it, m12117; web InboxList): a "Fixados N" header that opens and closes the block,
        // on the list's own background, a rule 12 px in on each side under it while it is open. Open when the room has
        // pins, closed when it has none (Gui: "se o pinned esta vazio ele pode vir fechado default"); this device keeps
        // the choice you made per room, which wins (`room_pins`; "*" = every room, DECO_ROOM_PINS=closed).
        let pins_open = self
            .room_pins
            .iter()
            .rev()
            .find(|(r, _)| r == &room.room_id || r == "*")
            .map_or(!room.pins.is_empty(), |(_, open)| *open);
        // the foot: your agent, in a muted card (you are on the rail's foot, decocms/chat#1632)
        // the update row (tray.rs) goes on top of it: 48 + 2
        let update_h = panels::update_space(ui.ctx(), self.foot_update().as_ref(), r - l) + self.foot_cards_height();
        let foot = egui::Rect::from_min_max(pos2(l, full.bottom() - 8.0 - FOOT_AGENT_H - update_h), pos2(r, full.bottom() - 8.0));
        self.sidebar_foot(ui, foot, &room, p);
        // the call you are in, over the foot (CallPanel)
        let call_h = self.call_panel_height();
        if call_h > 0.0 {
            self.call_panel(ui, egui::Rect::from_min_max(pos2(l, foot.top() - call_h), pos2(r, foot.top() - 8.0)), p);
        }
        let foot_top = foot.top() - call_h;
        let mut list_top = if searching { bar_end + 4.0 } else { pills_row.bottom() + 8.0 };
        if loading {
            // the rows the list will draw (web InboxList: InboxSkeleton, 7 rows of InboxRow's shape), not the
            // old thread tree's (decocms/chat 88c30e5a: the skeleton showed an older sidebar than the room's)
            let rows = (((foot_top - list_top) / skeleton::INBOX_ROW).floor().max(0.0) as usize).min(7);
            let ink = skeleton::ink(ui.ctx(), p);
            // the list's span, edge to edge as the rows that land (`mid` below), each row with its own 12 px
            let span = egui::Rect::from_min_max(pos2(full.left(), list_top), pos2(full.right(), foot_top));
            skeleton::inbox_rows(&ui.painter().with_clip_rect(span), span.left(), span.right(), list_top, rows, ink);
            return;
        }
        // Fixados (PinnedItems): a header (h-8 px-3: ⌄/› "Fixados N", + "Fixar um link"), the pins, a rule under.
        // ponytail: the pins are not in the list's scroll; 20 open pins push the threads down until you close the block.
        if !searching {
            let hr = egui::Rect::from_min_max(pos2(full.left(), list_top), pos2(full.right(), list_top + 32.0));
            let ptr = egui::CursorIcon::PointingHand;
            let toggle = egui::Rect::from_min_max(hr.min, pos2(br - 30.0, hr.max.y));
            let t = ui.interact(toggle, egui::Id::new("pins_toggle"), Sense::click()).on_hover_cursor(ptr);
            self.hits.insert("pins_toggle".into(), toggle);
            if t.clicked() {
                self.room_pins.retain(|(r, _)| r != &room.room_id && r != "*");
                self.room_pins.push((room.room_id.clone(), !pins_open));
                let n = self.room_pins.len();
                self.room_pins.drain(..n.saturating_sub(300));
            }
            let ink = if t.hovered() { p.foreground } else { p.muted_fg };
            let chevron = egui::Rect::from_center_size(pos2(bl + 7.0, hr.center().y), Vec2::splat(14.0));
            icons::paint(ui.painter(), chevron, if pins_open { Icon::ChevronDown } else { Icon::ChevronRight }, 14.0, ink);
            let label = if room.pins.is_empty() { i18n::tr("Fixados").to_string() } else { format!("{}  {}", i18n::tr("Fixados"), room.pins.len()) };
            ui.painter().text(pos2(chevron.right() + 6.0, hr.center().y), egui::Align2::LEFT_CENTER, label, ds::font(13.0, ds::weight::REGULAR), ink);
            let add = egui::Rect::from_center_size(pos2(br - 13.0, hr.center().y), Vec2::splat(26.0));
            let a = ui.interact(add, egui::Id::new("pins_add"), Sense::click()).on_hover_cursor(ptr).ds_tooltip(i18n::tr("Fixar um link"));
            if a.hovered() {
                ui.painter().rect_filled(add, radius::LG, p.sidebar_accent);
            }
            icons::paint(ui.painter(), egui::Rect::from_center_size(add.center(), Vec2::splat(16.0)), Icon::Plus, 16.0, p.foreground);
            self.hits.insert("pins_add".into(), add);
            // + opens "Fixar um link" (the web's PinnedItems dialog: the link and an optional name)
            if a.clicked() {
                self.nav.dialog = Some(panels::Dialog::Pin { url: String::new(), title: String::new() });
            }
            let (mut open_app, mut open_file, mut unpin) = (None, None, None);
            let mut y = hr.bottom();
            for (i, pin) in room.pins.iter().enumerate().filter(|_| pins_open) {
                // as the web's: a 32 pt tile (globe / repo / the app's marble), the name over its detail, 14 px
                let row = egui::Rect::from_min_max(pos2(full.left(), y), pos2(full.right(), y + 60.0));
                y += 60.0;
                let presp = ui.interact(row, egui::Id::new(("pin_row", i)), Sense::click()).on_hover_cursor(ptr);
                if presp.hovered() {
                    ui.painter().rect_filled(row.shrink2(vec2(4.0, 2.0)), radius::LG, p.sidebar_accent);
                }
                // as the web's PinnedItems: an app opens in the pane, a file in the viewer, a link in the browser
                let target = pin_target(pin, &room);
                if matches!(target, PinTarget::App(..)) {
                    self.hits.entry("pin_app".into()).or_insert(row);
                }
                self.hits.entry("pin_row".into()).or_insert(row);
                let mut open = presp.clicked();
                // a right click: the web's row menu (open, copy the link, Desafixar)
                let open_label = match &target {
                    PinTarget::Link(_) => Some(i18n::tr("Abrir no navegador")),
                    PinTarget::App(..) | PinTarget::File(_) | PinTarget::Live(_) => Some(i18n::tr("Abrir ao lado")),
                    PinTarget::None => None,
                };
                let link = match &target {
                    PinTarget::Link(_) | PinTarget::Live(_) => Some("Copiar link"),
                    PinTarget::App(..) => Some("Copiar link do app"),
                    _ => None,
                };
                let mut copy = false;
                ds::menu::ContextMenu::new(&presp).kind(ds::menu::Kind::Dropdown).width(200.0).show(|m| {
                    if let Some(label) = open_label {
                        open |= m.item(ds::menu::Item::new(label).icon(Icon::Expand)).clicked();
                    }
                    if let Some(label) = link {
                        copy = m.item(ds::menu::Item::new(i18n::tr(label)).icon(Icon::Link)).clicked();
                    }
                    if open_label.is_some() {
                        m.separator();
                    }
                    let un = m.item(ds::menu::Item::new(i18n::tr("Desafixar")).icon(Icon::Pin).destructive());
                    self.hits.insert("pin_unpin".into(), un.rect);
                    if un.clicked() {
                        unpin = pin["id"].as_str().map(String::from);
                    }
                });
                match &target {
                    PinTarget::Link(url) | PinTarget::Live(url) if copy => _ = self.copy_url(url.clone()),
                    PinTarget::App(conn, tool) if copy => _ = self.copy_app_link(&room.room_id, conn.as_deref(), tool),
                    _ => {}
                }
                if open {
                    match target {
                        PinTarget::App(conn, tool) => open_app = Some((conn, tool)),
                        PinTarget::File(f) => open_file = Some(f),
                        PinTarget::Link(url) => {
                            let _ = open_url(&url);
                        }
                        PinTarget::Live(url) => {
                            // who pinned it, by their name in the room (web PinnedItems `by`)
                            let author = pin["author"].as_str().unwrap_or("");
                            let by = panels::names(&room).get(author).cloned().unwrap_or_else(|| author.split('@').next().unwrap_or("").to_string());
                            self.nav.live_frame = Some(live_frame::LiveFrame::new(url.clone(), live_frame::host_of(&url), by));
                        }
                        PinTarget::None => {}
                    }
                }
                let v = pin_view(pin);
                let tile = egui::Rect::from_min_size(pos2(bl, row.center().y - 16.0), Vec2::splat(32.0));
                let icon = |icon: Icon, bg: Color32, ink: Color32| {
                    ui.painter().rect_filled(tile, radius::LG, bg);
                    icons::paint(ui.painter(), egui::Rect::from_center_size(tile.center(), Vec2::splat(16.0)), icon, 16.0, ink);
                };
                match v.tile {
                    PinTile::Globe => icon(Icon::Globe, p.muted, p.muted_fg),
                    PinTile::Repo => icon(Icon::Branch, p.muted, p.muted_fg),
                    PinTile::Live => icon(Icon::Globe, p.warning.gamma_multiply(0.15), p.warning),
                    PinTile::File => icon(Icon::File, p.muted, p.muted_fg),
                    PinTile::App => {
                        avatar::paint_room(ui.ctx(), ui.painter(), tile, &v.label, radius::LG, None);
                    }
                }
                let tx = tile.right() + 10.0;
                for (text, font, ink, cy) in [
                    (v.label.as_str(), ds::body(ds::weight::MEDIUM), p.foreground, row.center().y - 10.0),
                    (v.detail.as_str(), ds::body(ds::weight::REGULAR), p.muted_fg, row.center().y + 10.0),
                ] {
                    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, ink);
                    job.wrap = egui::text::TextWrapping::truncate_at_width(br - tx);
                    let g = ui.painter().layout_job(job);
                    ui.painter().galley(pos2(tx, cy - g.size().y / 2.0), g, ink);
                }
            }
            if room.pins.is_empty() && pins_open {
                let row = egui::Rect::from_min_max(pos2(full.left(), y), pos2(full.right(), y + 24.0));
                y += 24.0;
                ui.painter().text(pos2(bl, row.center().y), egui::Align2::LEFT_CENTER, i18n::tr("Fixar site, repo ou app"), ds::body(ds::weight::REGULAR), p.muted_fg);
            }
            // open: my-1 h-px bg-border mx-3 (the list's own padding, bl..br)
            if pins_open {
                y += 4.0;
                ui.painter().hline(bl..=br, y, Stroke::new(1.0, p.border));
                self.hits.insert("pins_rule".into(), egui::Rect::from_min_max(pos2(bl, y), pos2(br, y + 1.0)));
                y += 5.0;
            }
            list_top = y;
            if let Some((conn, tool)) = open_app {
                self.open_app_in(conn, &tool);
            }
            if let Some(f) = open_file {
                self.nav.side = Some(panels::Side::File(f));
                self.show_doc = true;
            }
            if let (Some(id), Some(room)) = (unpin, self.room_id.clone()) {
                self.person_write("unpin", id.clone(), move |pe| pe.command(&room, json!({"t": "pin.del", "id": id})).map(|_| serde_json::Value::Null).map_err(unconfirmed::pin_error));
            }
        }
        // a call on in this room that you are not in: its row over the threads (CallSidebarRow)
        list_top += self.call_sidebar_row(ui, l, r, list_top, p);
        // a thread kill, rename or status the room refused (web room-sidebar/MutationStatus.svelte, under the threads:
        // `text-sm text-destructive`, the sentence and the room's words), over the foot
        let mut foot_top = foot_top;
        if let Some(text) = self.thread_acts.status(Some(&room.room_id)) {
            let g = ui.painter().layout(text, ds::body(ds::weight::REGULAR), p.destructive, br - bl);
            let top = foot_top - 8.0 - g.size().y;
            self.hits.insert("mutation_status".into(), egui::Rect::from_min_size(pos2(bl, top), g.size()));
            ui.painter().galley(pos2(bl, top), g, p.destructive);
            foot_top = top - 4.0;
        }
        let mid = egui::Rect::from_min_max(pos2(full.left(), list_top), pos2(full.right(), foot_top - 8.0));
        let mut mid_ui = ui.new_child(egui::UiBuilder::new().id_salt("sidebar_mid").max_rect(mid));
        mid_ui.set_clip_rect(mid);
        mid_ui.spacing_mut().scroll.fade = SIDEBAR_FADE;
        let filter = self.filter;
        let query = inbox::fold(self.inbox_query.trim());
        let open = match &self.view {
            View::Epic(id) => Some(id.clone()),
            _ => None,
        };
        // the open row keeps the place it was drawn at when it opened (any way it opened: a click, ⌘1…⌘8, a
        // done that moved on), until another one opens
        let key = |id: &str| format!("{}/{id}", room.room_id);
        let open_key = open.as_deref().map(key);
        // the open row stays in the list when it is held, or about to be (it was drawn: `hold_place` below)
        let held = open.as_deref().filter(|_| open_key.as_ref().is_some_and(|k| self.thread_hold.as_ref().is_some_and(|h| &h.0 == k) || self.thread_drawn.contains(k)));
        let mut rows: Vec<&InboxLine> = lines
            .iter()
            .filter(|r| {
                if searching && !query.is_empty() {
                    return inbox::fold(&r.title).contains(&query);
                }
                inbox_passes(r, &room, filter) || held == Some(r.id.as_str())
            })
            // marked done here: out of the list while it stays done, Todas too (Gui, thread 000df478); the search
            // still finds it
            .filter(|r| (searching && !query.is_empty()) || !(r.done && self.smart.gone.contains(&key(&r.id))))
            .collect();
        let in_list: std::collections::HashSet<String> = rows.iter().map(|r| key(&r.id)).collect();
        hold_place(&mut self.thread_hold, open_key, &self.thread_drawn, |k| in_list.contains(k));
        // inbox_order (web conversationOrder): the latest interaction first; open and done mixed;
        // nothing pins a row (what waits on you shows in its badge). The search's hits go by time alone, as the web's
        // threadHits.
        if searching && !query.is_empty() {
            rows.sort_by(|a, b| b.at.cmp(&a.at));
        } else {
            // newest first, a red number or not (web InboxList conversationOrder, decocms/chat#1556)
            rows.sort_by(|a, b| inbox_order(a, b));
            smart_inbox::hold_open(&mut rows, |r| key(&r.id), self.thread_hold.as_ref());
            self.thread_drawn = rows.iter().map(|r| key(&r.id)).collect();
        }
        // Pra você's read failed (web InboxList `scopedForYou?.retry`): with nothing to show, "Não deu para carregar as
        // threads." instead of the empty state; the foot is "Tentar de novo" instead of the next page
        let you_failed = filter == "you" && !(searching && !query.is_empty()) && scope_failed;
        // "Pra você" with nothing in it: the room's open threads and who posted in them last (open_threads)
        let open_now = (rows.is_empty() && filter == "you" && !(searching && !query.is_empty()) && !you_failed).then(|| open_threads(&lines, &room.messages, 3));
        // Pra você's foot (web InboxList `nextPage`): more of the room's preview, then the server's next page
        let foot_more = filter == "you" && !(searching && !query.is_empty()) && !you_failed && (local_more || self.room_for_you.has_next());
        let mut to_all = false;
        egui::ScrollArea::vertical().id_salt("epics").auto_shrink(false).show(&mut mid_ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if let Some((count, faces)) = &open_now {
                // in the middle of the list's area, both ways
                let (b, _) = ui.allocate_exact_size(vec2(mid.width(), mid.height()), Sense::hover());
                let (pill, clicked) = for_you_empty(ui, b, &room.room_id, *count, faces, p);
                if let Some(pill) = pill {
                    self.hits.insert("for_you_open_threads".into(), pill); // probes: the pill
                }
                to_all = clicked;
            } else if rows.is_empty() && you_failed {
                // px-3 py-6 text-center text-[13px] text-muted-foreground
                let (b, _) = ui.allocate_exact_size(vec2(mid.width(), 68.0), Sense::hover());
                self.hits.insert("for_you_error".into(), b); // probes: the failure line
                ui.painter().text(b.center(), egui::Align2::CENTER_CENTER, i18n::tr("Não deu para carregar as threads."), ds::font(13.0, ds::weight::REGULAR), p.muted_fg);
            } else if rows.is_empty() {
                let (b, _) = ui.allocate_exact_size(vec2(mid.width(), 68.0), Sense::hover());
                let msg = if room.epics.is_empty() {
                    "Nenhuma conversa ainda"
                } else if filter == "unread" {
                    "Nada novo agora."
                } else {
                    "Nenhuma thread aqui."
                };
                ui.painter().text(b.center(), egui::Align2::CENTER_CENTER, i18n::tr(msg), ds::body(ds::weight::REGULAR), p.muted_fg);
            }
            // ⌘1…⌘8: these rows, in this order (digits.rs); the search's results are another list
            if !searching && self.sidebar_open && self.room_in_view() && !self.dialog_up(ui.ctx()) {
                if let Some(e) = ui.input_mut(|i| digits::take(i, rows.len().min(digits::ROWS))).and_then(|n| rows.get(n)) {
                    self.go(View::Epic(e.id.clone()));
                }
            }
            let level = self.notify.level(&room.room_id);
            let room_icon = company::room_icon(&room.room_id, &self.rooms, &self.company.rooms, &self.invites.list);
            // a row whose place changed slides there (web InboxList's flipList); another room, chip or search does not
            let (flip, origin, layer) = (egui::Id::new("sidebar_flip"), ui.min_rect().top(), ui.layer_id());
            flip::Flip::begin(ui.ctx(), flip, &format!("{}\n{filter}\n{searching}\n{query}", room.room_id));
            for (n, e) in rows.into_iter().enumerate() {
                let digit = (!searching && n < digits::ROWS).then_some(n);
                let dy = flip::Flip::row(ui.ctx(), flip, &e.id, ui.cursor().top() - origin);
                let mark = flip::Flip::mark(ui.ctx(), layer);
                let (hit, resp) = inbox_row(ui, e, (&room.room_id, &room.title, room_icon), open.as_deref() == Some(e.id.as_str()), digit, level, &mut self.hits, p);
                flip::Flip::shift(ui.ctx(), layer, mark, dy);
                match hit {
                    RowHit::None => {}
                    RowHit::Open(id) => self.go(View::Epic(id)),
                    RowHit::Status(id, action) => self.row_status(&id, action),
                }
                // a right click: the thread's menu at the pointer (web ThreadMenu); Shift+F10 on the focused row,
                // or on the open one, under it (web roomMenuTrigger)
                let action = row_action(e);
                let selected = open.as_deref() == Some(e.id.as_str());
                ds::menu::ContextMenu::new(&resp).kind(ds::menu::Kind::Dropdown).width(thread_menu::WIDTH).keys(selected).show(|m| self.thread_menu_items(m, &room.room_id, &e.id, action, thread_actions::Via::Menu));
            }
            // a failed read: a ghost "Tentar de novo" (sm, my-2, centred) reads the first page again (web
            // InboxList `scopedForYou.retry` → RoomScene roomInbox.refresh)
            if you_failed {
                ui.add_space(8.0);
                let b = ui
                    .vertical_centered(|ui| ui.add(ds::button::Button::new(i18n::tr("Tentar de novo")).variant(ds::button::Variant::Ghost).size(ds::button::Size::Sm)))
                    .inner;
                self.hits.insert("for_you_retry".into(), b.rect); // probes: the retry
                if b.clicked() {
                    if let Some(read) = self.room_for_you.refresh() {
                        self.tx.send(Cmd::RoomForYou(read)).ok();
                    }
                }
                ui.add_space(8.0);
            }
            // the foot asks when it comes into view (web `data-inbox-more`), a spinner while it reads
            if foot_more && open_now.is_none() {
                let (b, _) = ui.allocate_exact_size(vec2(mid.width(), 32.0), Sense::hover());
                if ui.is_rect_visible(b) {
                    if let Some(read) = self.room_for_you.foot(local_more) {
                        self.tx.send(Cmd::RoomForYou(read)).ok();
                    }
                    ui.put(egui::Rect::from_center_size(b.center(), Vec2::splat(16.0)), crate::ds::spinner::Spinner::new().size(16.0).color(p.muted_fg));
                }
            }
        });
        // the pill opens Todas, as a click on its chip
        if to_all {
            self.chip_landing.pick(&room.room_id, "all", &mut self.filter);
        }
    }

    /// Who is online (lowercased), the one rule the DM rows' dots and People's Online / Offline share, so the two never
    /// disagree: your contacts the person socket's `/realtime` presence says are online (`self.online`, the web's
    /// DmNav `$personal.online`), and whoever has a connected room of yours open (each room's `online`, the web's
    /// PeoplePanel `room.online`). Either alone left someone online in one view and offline in the other: presence
    /// only knows DM contacts, a room's list only who looks at that room.
    pub(crate) fn online_now(&self) -> HashSet<String> {
        let mut on: HashSet<String> = self.online.iter().map(|e| e.to_lowercase()).collect();
        for l in self.room.as_deref().into_iter().chain(self.cache.list()).filter_map(|r| r.live.as_ref()).filter(|l| l.connected) {
            on.extend(l.online.iter().map(|e| e.to_lowercase()));
        }
        on
    }

    /// DmNav (web app-navigation/DmNav.svelte): the sidebar of the home and of a DM. A 52 pt header "Mensagens
    /// diretas" (14, at 16) with + (Nova mensagem) and its rule; then the Caixa de entrada row (selected at home, with
    /// what waits on you), "Você" (your own DM), "Conversas" and one InboxRow per DM you talked in, newest first: the
    /// face with its presence dot (online: brand, else subtle), the name, the time (shortAgo), the last line ("✓✓
    /// Você:", "claude:", or the other person's text alone) and one signal (@, waits on you, unread count). Bold while
    /// it has a signal or is unread. A click opens that DM.
    pub(crate) fn dm_nav(&mut self, ui: &mut egui::Ui, area: egui::Rect, current: Option<&str>, p: &Palette) {
        let bar = egui::Rect::from_min_max(area.min + Vec2::splat(place::BOX_PAD), pos2(area.right() - place::BOX_PAD, area.top() + place::BOX_PAD + 32.0));
        let was_searching = self.inbox_search;
        let (searching, plus) = self.list_top_bar(ui, bar, i18n::tr("Buscar na conversa"), Some(("new_dm", i18n::tr("Nova mensagem"))), p);
        if plus.is_some_and(|r| r.clicked()) {
            self.nav.dialog = Some(panels::Dialog::NewDm { query: String::new(), to: None, text: String::new(), picked: Default::default() });
        }
        if searching || was_searching {
            self.sidebar_search_sync(ui.ctx(), searching);
        }
        self.inbox_search = searching;
        let list = egui::Rect::from_min_max(pos2(area.left(), bar.bottom() + 8.0), area.max);
        let list = self.welcome_dm_row(ui, list, p); // your DM with @chat, first (welcome.rs)
        self.dm_nav_in(ui, list, current, true, "", p);
    }

    /// DmNav's list in `list`: the Caixa de entrada row (`inbox_row`; not in the Inbox's sidebar, where the cube is
    /// the Inbox), "Você", then the conversations. In the Inbox's DMs tab (no `inbox_row`) it is the Pra você list's
    /// pattern instead (Pamela, Dec 2026): one list of the same rows, newest first, "Você" among them by its time, no
    /// "Conversas" header (smart_inbox.rs `dm_tab`). `query` (the sidebar search's words, folded; empty: none) keeps
    /// only the conversations whose name has it (`groups::matches`).
    pub(crate) fn dm_nav_in(&mut self, ui: &mut egui::Ui, list: egui::Rect, current: Option<&str>, inbox_row: bool, query: &str, p: &Palette) {
        let ptr = egui::CursorIcon::PointingHand;
        let mut lui = ui.new_child(egui::UiBuilder::new().id_salt("dm_nav").max_rect(list));
        // inside the sidebar's clip: the Inbox's tab switch slides the list in (smart_nav)
        lui.set_clip_rect(list.intersect(ui.clip_rect()));
        lui.spacing_mut().scroll.fade = SIDEBAR_FADE;
        let me = self.me.clone();
        let now = live_ui::now_ms();
        let mut open: Option<String> = None;
        let mut inbox = false;
        let own = self.own_dm.clone();
        let own_ref = self.own_dm_ref.clone();
        let dms = self.dms.clone();
        let groups = self.groups.clone();
        let archived = self.archived_dms;
        let waits = self.waits.clone();
        let online = self.online_now();
        let waiting = self.cube;
        let levels: HashMap<String, Level> = dms
            .iter()
            .map(|(r, _)| &r.room_id)
            .chain(groups.iter().map(|g| &g.room.room_id))
            .chain(std::iter::once(&own))
            .map(|id| (id.clone(), self.notify.level(id)))
            .collect();
        let mut archive = false;
        egui::ScrollArea::vertical().id_salt("dm_nav_scroll").auto_shrink(false).show(&mut lui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let w = ui.available_width();
            // Caixa de entrada (navRow sidebar: min-h-9 px-2 gap-2 rounded-lg, inset 8 by the list's px-2)
            if inbox_row {
                let (cell, ir) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click());
                ds::name(&ir, i18n::tr("Caixa de entrada"));
                let row = cell.shrink2(vec2(8.0, 0.0));
                let selected = current.is_none();
                if selected || ir.hovered() {
                    ui.painter().rect_filled(row, radius::LG, p.sidebar_accent);
                }
                icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(row.left() + 16.0, row.center().y), Vec2::splat(16.0)), Icon::Inbox, 16.0, p.muted_fg);
                let f = if selected { ds::body(ds::weight::MEDIUM) } else { ds::body(ds::weight::REGULAR) };
                ui.painter().text(pos2(row.left() + 32.0, row.center().y), egui::Align2::LEFT_CENTER, i18n::tr("Caixa de entrada"), f, p.foreground);
                if waiting > 0 {
                    ds::badge::count_at_right(ui.painter(), row.right() - 8.0, row.center().y, waiting as u64, None, p);
                }
                self.hits.insert("home_inbox_row".into(), row);
                inbox |= ir.on_hover_cursor(ptr).clicked();
            }
            // a DM's row: its InboxRow, the face with its presence dot; a group's (`group`: its people's emails): two of
            // their faces (GroupAvatar), no presence, and another person's last line names them ("Bia: …")
            let dm_row = |ui: &mut egui::Ui, id: &str, title: &str, email: &str, r: Option<&RoomRef>, is_self: bool, group: Option<&groups::Group>| {
                let level = levels.get(id).copied().unwrap_or_default();
                // Nada: not even its waits' @ (mute.rs)
                let waits_here: Vec<&api::Wait> = waits.iter().filter(|w| w.book_id == id && level.alerts_for_you()).collect();
                let here = current == Some(id);
                let (signal, strong) = conversation_signal(&waits_here, r, here);
                let who = r.filter(|r| !r.last_text.is_empty() && !inbox_chat::is_owner_only(id)).map(|r| {
                    if r.last_agent {
                        Some(LastWho::Name(if r.last_agent_name.is_empty() { "agent".into() } else { r.last_agent_name.clone() }))
                    } else if r.last_by == "ai" {
                        Some(LastWho::Name(crate::api::CHAT_NAME.into()))
                    } else if r.last_by == me {
                        Some(LastWho::You)
                    } else if group.is_some() {
                        Some(LastWho::Name(if r.last_by_name.is_empty() { r.last_by.split('@').next().unwrap_or("").to_string() } else { r.last_by_name.clone() }))
                    } else {
                        None
                    }
                });
                let time = r.and_then(|r| r.last_activity.parse::<i64>().ok()).filter(|t| *t > 0).map(|t| short_ago(t, now));
                let it = Item {
                    title,
                    time,
                    strong,
                    muted: level.quiet(),
                    done: false,
                    preview: r.filter(|r| !r.last_text.is_empty()).map(|r| (who.as_ref().and_then(|w| w.as_ref()), r.last_text.as_str())),
                    signal,
                    count: Count::None,
                    action: false,
                    selected: here,
                    quiet: level.quiet(),
                };
                let on = is_self || online.contains(&email.to_lowercase()); // live::presence lowercases
                if let Some(g) = group {
                    let resp = inbox_item(ui, &it, |f| avatar::paint_group(f.painter.ctx(), f.painter, f.rect, &g.faces(), f.bg), p);
                    let names = g.names();
                    return if names.is_empty() || names == title { resp } else { resp.ds_tip(Tip::new(title).meta(names).side(Side::Right, 6.0).max_width(256.0).delay(400)) };
                }
                if inbox_chat::is_owner_only(id) {
                    return inbox_item(ui, &it, |f| inbox_chat::face(f.painter.ctx(), f.painter, f.rect, id), p);
                }
                let resp = inbox_item(ui, &it, |f| {
                    let (painter, rect) = (f.painter, f.rect);
                    avatar::paint(painter.ctx(), painter, rect, email);
                    // PresenceDot: size-2 at -0.5 from the corner, a 2 px ring of the row's fill
                    let c = rect.right_bottom() - vec2(2.0, 2.0);
                    painter.circle_filled(c, 6.0, f.bg);
                    painter.circle_filled(c, 4.0, if on { p.brand } else { p.subtle_fg });
                }, p);
                // names and photos can be anyone's (Gui #7256): the row tells whose email it is
                if !is_self && title != email { resp.ds_tip(Tip::new(title).meta(email).side(Side::Right, 6.0).max_width(256.0).delay(400)) } else { resp }
            };
            // the Inbox's DMs tab: "Você" goes into the one list by its time (below), not pinned over a header, once
            // something is written there (web DmNav `flat`, decocms/chat#1517); a DM's own list pins it here
            let flat = !inbox_row;
            if !own.is_empty() && !flat {
                let resp = dm_row(ui, &own, i18n::tr("Você"), &me, own_ref.as_ref(), true, None);
                if resp.clicked() {
                    open = Some(own.clone());
                }
                if let Some(r) = own_ref.as_ref() {
                    ds::menu::ContextMenu::new(&resp).kind(ds::menu::Kind::Dropdown).width(room_menu::WIDTH).show(|m| self.room_menu_items(m, r, true, true, p));
                }
            }
            // "Conversas": the DMs you talked in and your group conversations, newest first (groups.rs)
            // the Inbox is "chat" from its own button, not a DM row (web home/model.ts isOwnerOnlyId)
            let talked = if flat { smart_inbox::dm_tab(&dms, own_ref.as_ref(), &me) } else { dms.iter().filter(|(r, _)| !inbox_chat::is_owner_only(&r.room_id)).cloned().collect() };
            // by time, your send of a moment ago over the server's (web intents.ts `sent`, smart_inbox.rs `by_sent`)
            let sent = self.sent_now();
            let mut convos = smart_inbox::by_sent(groups::conversations(&talked, &groups), &sent);
            if flat {
                // the DMs tab keeps the open row in its place (smart_inbox.rs `hold_dm`)
                smart_inbox::hold_dm(&mut convos, |c| c.room().room_id.clone(), current, &mut self.smart.dm_hold);
            }
            // the search finds by name after the hold, so the open row keeps its place for when the words go
            convos.retain(|c| groups::matches(c, query));
            if convos.is_empty() && !query.is_empty() {
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.add_space(16.0);
                    ui.label(egui::RichText::new(i18n::tr("Nenhuma conversa com esse nome.")).color(p.muted_fg));
                });
            }
            if !convos.is_empty() && !flat {
                // SectionHeader (mt-3, h-7, pl-2 inside the list's inset): "Conversas"
                let (h, _) = ui.allocate_exact_size(vec2(w, 40.0), Sense::hover());
                ui.painter().text(pos2(h.left() + 16.0, h.bottom() - 14.0), egui::Align2::LEFT_CENTER, i18n::tr("Conversas"), ds::body(ds::weight::MEDIUM), p.muted_fg);
            }
            // a row whose place changed slides there (web DmNav's flipList, as Todas' and the room's list: flip.rs)
            let (flip, origin, layer) = (egui::Id::new("dm_nav_flip"), ui.min_rect().top(), ui.layer_id());
            flip::Flip::begin(ui.ctx(), flip, if flat { "dm_tab" } else { "dm_list" });
            for (index, c) in convos.into_iter().enumerate() {
                let dy = flip::Flip::row(ui.ctx(), flip, &c.room().room_id, ui.cursor().top() - origin);
                let mark = flip::Flip::mark(ui.ctx(), layer);
                let own_dm = matches!(c, groups::Convo::Dm(r, _) if r.room_id == own);
                // "Você" with no room yet (never written in): a row to open it, no room behind it for a menu
                let unborn = own_dm && own_ref.is_none();
                let (r, resp, dm) = match c {
                    groups::Convo::Dm(r, email) => (r, dm_row(ui, &r.room_id, &r.title, email, (!unborn).then_some(r), own_dm, None), true),
                    groups::Convo::Group(g) => {
                        let resp = dm_row(ui, &g.room.room_id, &g.title(), "", Some(&g.room), false, Some(g));
                        self.hits.insert(format!("dm_group:{}", g.room.room_id), resp.rect);
                        (&g.room, resp, false)
                    }
                };
                if chat_channel::is_id(&r.room_id) {
                    self.hits.insert("chat_channel_row".into(), resp.rect);
                }
                if resp.clicked() {
                    if !inbox_row {
                        self.smart.dm_hold = Some((r.room_id.clone(), index));
                    }
                    open = Some(r.room_id.clone());
                }
                // a group's menu is a room's (web RoomMenu: it is not a DM), without Mover (it is not on the rail)
                let held = self.room_menu.held_menu(&r.room_id).then(|| resp.rect.center());
                if !unborn {
                    ds::menu::ContextMenu::new(&resp).kind(ds::menu::Kind::Dropdown).width(room_menu::WIDTH).held(held).show(|m| self.room_menu_items(m, r, dm, own_dm, p));
                }
                flip::Flip::shift(ui.ctx(), layer, mark, dy);
            }
            // the DMs and groups you archived stay out of the list: one row says how many (web DmNav data-dm-archived:
            // RoomRow faded, archive icon, the count at its end); it opens the Archive (archived.rs)
            if archived > 0 && query.is_empty() {
                ui.add_space(12.0);
                let (cell, ar) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click());
                let row = cell.shrink2(vec2(8.0, 0.0));
                if ar.hovered() {
                    ui.painter().rect_filled(row, radius::LG, p.sidebar_accent);
                }
                icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(row.left() + 16.0, row.center().y), Vec2::splat(16.0)), Icon::Archive, 16.0, p.muted_fg);
                ui.painter().text(pos2(row.left() + 32.0, row.center().y), egui::Align2::LEFT_CENTER, i18n::tr("Arquivadas"), ds::body(ds::weight::REGULAR), p.muted_fg);
                ui.painter().text(pos2(row.right() - 8.0, row.center().y), egui::Align2::RIGHT_CENTER, archived.to_string(), ds::meta(), p.muted_fg);
                self.hits.insert("dm_archived".into(), row);
                archive |= ar.on_hover_cursor(ptr).clicked();
            }
        });
        if archive {
            self.open_archived();
        }
        if inbox {
            self.home_route();
        }
        if let Some(id) = open {
            self.open_room(&id);
        }
    }

    /// The sidebar's foot (web UserCenter: room-sidebar/Sidebar.svelte): a card with your agent (agents/AgentFoot.svelte:
    /// its mark and status dot, "Seu agent" over how it is, ⌃⌄ lists your agents). You are no longer in it: your face is
    /// at the rail's foot (`rail_me`, web AccountRow `rail`, decocms/chat#1632).
    fn sidebar_foot(&mut self, ui: &mut egui::Ui, foot: egui::Rect, room: &Room, p: &Palette) {
        // nothing in it (the chat channel with no update and no invite): no card (web: an empty user center is not drawn)
        if foot.height() >= 1.0 {
            ui.painter().rect_filled(foot, radius::XL, theme::mix(p.sidebar, p.sidebar_accent, 0.5));
        }
        let channel = chat_channel::is_id(&room.room_id);
        // the DM with @chat has no room on the server: your agents are the Inbox's
        let agents_room = self.room_id.clone().filter(|_| !channel).map(|id| if id == welcome::DM_ID { self.smart.id.clone().unwrap_or_default() } else { id }).filter(|id| !id.is_empty());
        if let Some(id) = agents_room.clone() {
            self.people_reads(&id); // /api/books/<id>/agents, as People
        }
        let me = self.me.clone();
        let data = self.nav.agents.as_ref().filter(|(r, _)| Some(r) == agents_room.as_ref()).map(|(_, v)| v.clone());
        let rows = data.as_ref().map(|v| people::agent_rows(v, &me, &me)).unwrap_or_default();
        // 0: the update (web UpdateRow, first in the user center): "Nova versão", the download's bar,
        // "Pronto · Reiniciar agora" (update_ui.rs; a click goes to the menu's update line)
        let mut top = foot.top();
        if let Some(v) = self.foot_update() {
            let h = update_ui::card_height(ui.ctx(), &v, foot.width() - 8.0);
            let row = egui::Rect::from_min_size(pos2(foot.left() + 4.0, top + 4.0), vec2(foot.width() - 8.0, h));
            top += h + 2.0;
            self.hits.insert("update_row".into(), row);
            if let Some(id) = update_ui::card(ui, row, &v, "update_row", p)
                && let Some(t) = self.tray.as_mut()
            {
                t.click(&id);
            }
        }
        // then the room invites waiting for your yes (web Requests `center`, next in the user center)
        top += self.foot_cards(ui, foot.left(), foot.right(), top, p);
        // the official chat channel has no agents (and you are on the rail's foot, decocms/chat#1632)
        if !channel {
            // 1: your agent (AgentFoot's `foot`): none / off / down / working / listening
            let agent = egui::Rect::from_min_max(pos2(foot.left() + 4.0, top + 4.0), pos2(foot.right() - 4.0, top + 52.0));
            let resp = ui.interact(agent, egui::Id::new("agent_foot"), Sense::click());
            self.hits.insert("agent_foot".into(), agent);
            let listening: Vec<&people::AgentRow> = rows.iter().filter(|r| r.listening).collect();
            let busy = agents::busy(room, &me, live_ui::now_ms());
            let agents::Foot { text: status, dot, strong, opening_claude } = agents::foot(data.as_ref(), &me, busy, p);
            // the agents' login refused (tray.rs): no Claude opens until a new login, whatever the room's list wants
            let out = self.relogin() != crate::tray_menu::Relogin::Fine && opening_claude;
            let status = if out { i18n::tr("desconectado · entre de novo").to_string() } else { status };
            if resp.hovered() {
                ui.painter().rect_filled(agent, radius::MD, p.sidebar_accent);
            }
            let tile = egui::Rect::from_center_size(pos2(agent.left() + 24.0, agent.center().y), Vec2::splat(28.0));
            let lead = listening.first().copied().or_else(|| rows.iter().find(|r| r.on));
            match dot {
                Some(dot) => {
                    let (glyph, bg, fg) = theme::agent_glyph(lead.map_or("claude", |a| a.via.as_str()), p);
                    ui.painter().rect_filled(tile, radius::MD, bg);
                    ui.painter().text(tile.center(), egui::Align2::CENTER_CENTER, glyph, ds::body(ds::weight::REGULAR), fg);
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
            ui.painter().text(pos2(tx, agent.center().y - 8.0), egui::Align2::LEFT_CENTER, title, ds::body(ds::weight::REGULAR), p.foreground);
            // one of your agents needs you (agents.rs foot, decocms/chat#1616): strong words next to the red dot; else
            // muted, the app handles it alone
            let (sub_c, sub_f) = if strong {
                (p.foreground, ds::font(ds::text::XS.size, ds::weight::MEDIUM))
            } else if out {
                (p.warning, ds::meta())
            } else {
                (p.muted_fg, ds::meta())
            };
            let mut job = egui::text::LayoutJob::simple_singleline(status.clone(), sub_f, sub_c);
            job.wrap = egui::text::TextWrapping::truncate_at_width((agent.right() - 30.0 - tx).max(10.0));
            let g = ui.fonts_mut(|f| f.layout_job(job));
            let sub_r = egui::Rect::from_min_size(pos2(tx, agent.center().y + 9.0 - g.size().y / 2.0), g.size());
            ui.painter().galley(sub_r.min, g, sub_c);
            self.hits.insert("agent_foot_sub".into(), sub_r);
            if dot.is_none() {
                // the web's "Conectar" (AgentFoot: Button size xs): opens the picker on its three ways in; the row takes
                // the click, the button is its look
                let b = ds::button::Button::new(i18n::tr("Conectar")).size(ds::button::Size::Xs).passive(true);
                let bs = b.measure(ui);
                ui.put(egui::Rect::from_center_size(pos2(agent.right() - 8.0 - bs.x / 2.0, agent.center().y), bs), b);
            } else {
                icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(agent.right() - 18.0, agent.center().y), Vec2::splat(16.0)), Icon::ChevronsUpDown, 16.0, p.muted_fg);
            }
            let toggled = resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
            // the Inbox: the box opens "Seus agents" (smart_inbox.rs), not the popover
            let smart = self.in_smart();
            if smart && toggled {
                self.smart.modal = Some(smart_inbox::Tab::Agents);
            }
            self.agent_picker(ui.ctx(), agent, toggled && !smart, p);
        }
    }

    /// The open room is a DM: the other person's email (yours in your own DM). Never the Inbox or a chat channel
    /// (`is_owner_only`, as `is_dm`): `/api/me`'s books list the Inbox among your DMs once it has a line, and as a DM
    /// it lost its Doc ("Hoje"), its card's Doc row and its "chat" title.
    fn dm_peer(&self) -> Option<String> {
        let id = self.room_id.as_deref().filter(|id| !id.is_empty() && !inbox_chat::is_owner_only(id))?;
        if id == self.own_dm {
            return Some(self.me.clone());
        }
        if let Some((_, e)) = self.dms.iter().find(|(r, _)| r.room_id == id) {
            return Some(e.clone());
        }
        // a DM not in your list yet (nobody wrote): the other member of the room (you, if you are alone in it)
        let room = self.room.as_ref().filter(|r| r.room_id == id && live::is_dm_id(id))?;
        let me = self.me_email();
        // a member is "email @handle"
        room.members.iter().filter_map(|m| m.split_whitespace().next()).find(|e| !e.eq_ignore_ascii_case(&me)).map(str::to_string).or(Some(me))
    }

    /// The open room's name: the room's title, else the DM's, else the group's (the top bar; the full-screen crumb).
    fn room_title(&self) -> String {
        if self.chat_channel_open() {
            return chat_channel::NAME.to_string();
        }
        let group = if self.dm_peer().is_none() { self.open_group().cloned() } else { None };
        self.room
            .as_ref()
            .filter(|r| Some(&r.room_id) == self.room_id.as_ref())
            .map(|r| r.title.clone())
            .filter(|t| !t.is_empty())
            .or_else(|| self.dms.iter().find(|(r, _)| Some(&r.room_id) == self.room_id.as_ref()).map(|(r, _)| r.title.clone()))
            .or_else(|| group.as_ref().map(|g| g.title()))
            .unwrap_or_default()
    }

    fn current_epic(&self) -> Option<&Epic> {
        let View::Epic(id) = &self.view else { return None };
        self.room.as_ref()?.epics.iter().find(|e| &e.id == id)
    }

    /// The room's top bar (web room-shell/RoomHeader + RoomBarTitle, desktop): the room's tile and name (in a thread,
    /// muted and a link to the main chat, then ›, the thread's face, its title 14/500 and its status pill), then at the
    /// end the view's controls, ☆ 🔗 ⚡, "Convidar pessoas", the call and, in a narrow room, ◫. The room's search is in
    /// the sidebar's inbox (InboxList), not here.
    /// A DM or a group whose panel has nothing to show (they have no Doc and no Equipe).
    fn dm_without_pane(&self) -> bool {
        (self.dm_peer().is_some() || self.open_group().is_some()) && matches!(self.nav.side, None | Some(panels::Side::People)) && self.app.is_none() && self.native.is_none()
    }

    fn in_conversation(&self) -> bool {
        self.dm_peer().is_some() || self.open_group().is_some()
    }

    /// Which panes the side panel offers here.
    fn pane_set(&self) -> PaneSet {
        if self.in_conversation() {
            PaneSet::Conversation
        } else if self.in_smart() {
            PaneSet::Inbox
        } else {
            PaneSet::Room
        }
    }

    /// Where the side panel is now (web #1370's three states).
    fn panel_state(&self) -> PanelState {
        if self.launcher {
            PanelState::Launcher
        } else if self.show_doc && !self.dm_without_pane() {
            PanelState::Open
        } else {
            PanelState::Closed
        }
    }

    /// The top bar's panel button and ⌥⌘B: closes the panel (back to the card), or opens it on the tab it had, or
    /// with no tab, on the colored launcher (web #1370).
    fn toggle_panel(&mut self) {
        let place = self.pane_set();
        let tabs = self.pane_tabs.get(&place).cloned().unwrap_or_default();
        let state = toggled(self.panel_state(), !tabs.is_empty());
        // the official chat channel opens no launcher or pane of its own: ◫ only closes what it shows
        if self.chat_channel_open() && state != PanelState::Closed {
            return;
        }
        match state {
            PanelState::Closed => {
                self.launcher = false;
                self.show_doc = false;
            }
            PanelState::Launcher => {
                self.launcher = true;
                self.show_doc = false;
            }
            PanelState::Open => {
                let on = Pane::of(&self.nav.side).filter(|p| tabs.contains(p));
                match on {
                    Some(_) if !self.dm_without_pane() => self.show_doc = true,
                    _ => self.open_pane(on.unwrap_or(tabs[0])),
                }
            }
        }
    }

    /// ◫ where the card does not show: the panel opens on its list (the launcher), the card's items inside the panel
    /// (web #1455, Gimenes msg 3032). It starts from no tabs, as the card does, so the list is always the panel's home
    /// here; ⌥⌘B keeps its own rule (`toggle_panel`: the tabs it had, Valls msg 217).
    fn open_panel_list(&mut self) {
        if self.panel_state() != PanelState::Closed || self.chat_channel_open() {
            return;
        }
        self.pane_tabs.remove(&self.pane_set());
        self.launcher_had_focus = false;
        self.launcher = true;
        self.show_doc = false;
    }

    /// Opens a pane in the side panel (a card row, a tab, a + item).
    fn open_pane(&mut self, pane: Pane) {
        let conversation = self.in_conversation();
        match pane {
            Pane::Doc => {
                if !conversation {
                    self.resting_people = false;
                }
                self.app = None; // the Doc chip over an open app shows the doc (side None alone would keep the app)
            }
            Pane::People => {
                if !conversation {
                    self.resting_people = true;
                }
            }
            Pane::Apps => self.nav.apps_for = None, // the web's loadFiles on each opening: the list read anew
            Pane::Files | Pane::Reminders => {}
        }
        self.nav.side = pane.side();
        self.show_doc = true;
        self.launcher = false;
    }

    /// The doc's task count for its row and tab ("2/4").
    fn doc_count(&self) -> Option<String> {
        self.current_epic().filter(|e| !e.tasks.is_empty()).map(|e| format!("{}/{}", e.tasks.iter().filter(|t| t.done).count(), e.tasks.len()))
    }

    /// No pane open: a compact card on the right of the chat lists every pane under "Abrir nesta sala" ("Abrir nesta
    /// conversa" in a DM or a group), icon and label,
    /// all visible (Rafael's mockups, Dec 2026; "Obvious before clean": nothing behind a ⋯). A row opens its pane and
    /// makes the chips that pane, then Equipe. Returns the chat's rect;
    /// when the chat would get narrower than `CHAT_MIN` the card folds into the top bar's panel button.
    fn side_card(&mut self, ui: &mut egui::Ui, rest: egui::Rect, p: &Palette) -> egui::Rect {
        let focus_first = std::mem::take(&mut self.focus_card_first);
        if !card_fits(rest.width()) {
            return rest;
        }
        let items = Pane::available(self.pane_set());
        let count = self.doc_count();
        // web SidePanelCard: `flex flex-col gap-0.5 rounded-xl border border-border bg-background p-2`, `mt-4 mr-6
        // w-60` (RoomLayoutFrame); the heading `px-2 pt-1.5 pb-2 text-xs text-muted-foreground`; one Button
        // `variant="menu"` per pane: `h-10 gap-2.5 px-2`, 14/400 in `foreground`, the hover `accent` on the button's
        // pill radius; its tile `size-7 rounded-md` in the pane's tint at 15 % with a 16 px icon; a count `text-xs`
        // muted at its right
        const PAD: f32 = 8.0;
        const GAP: f32 = 2.0;
        const HEAD: f32 = 6.0 + 16.0 + 8.0;
        const ROW: f32 = 40.0;
        const TILE: f32 = 28.0;
        let n = items.len() as f32;
        let height = 2.0 + 2.0 * PAD + HEAD + n * (GAP + ROW);
        let card = egui::Rect::from_min_size(pos2(rest.max.x - SIDE_CARD_MARGIN - SIDE_CARD, rest.min.y + 16.0), vec2(SIDE_CARD, height));
        ui.painter().rect(card, radius::XL, p.background, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
        let inner = card.shrink(1.0 + PAD);
        // the heading ("Abrir nesta sala"; "Abrir nesta conversa" in a DM or a group)
        ui.painter().text(pos2(inner.left() + 8.0, inner.top() + 6.0 + 8.0), egui::Align2::LEFT_CENTER, i18n::tr(self.pane_set().heading()), ds::meta(), p.muted_fg);
        self.hits.insert("side_card".into(), card);
        let mut picked = None;
        for (i, pane) in items.iter().enumerate() {
            let row = egui::Rect::from_min_size(pos2(inner.left(), inner.top() + HEAD + GAP + (ROW + GAP) * i as f32), vec2(inner.width(), ROW));
            let r = ui.interact(row, ui.id().with(("side_card", pane.hit())), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            ds::name(&r, pane.label());
            if i == 0 && focus_first {
                r.request_focus();
            }
            if r.has_focus() {
                self.hits.insert("side_card_focused".into(), row);
            }
            if r.hovered() {
                ui.painter().rect_filled(row, radius::BUTTON, p.accent);
            }
            if r.has_focus() {
                ds::elevation::focus_ring(ui.painter(), row, radius::BUTTON, ds::colors(ui.ctx()).ring);
            }
            let tint = pane.tint();
            let tile = egui::Rect::from_min_size(pos2(row.left() + 8.0, row.center().y - TILE / 2.0), Vec2::splat(TILE));
            ui.painter().rect_filled(tile, radius::MD, tint.gamma_multiply(0.15));
            icons::paint(ui.painter(), egui::Rect::from_center_size(tile.center(), Vec2::splat(16.0)), pane.icon(), 16.0, tint);
            let count_w = match (pane, &count) {
                (Pane::Doc, Some(n)) => {
                    let g = ui.painter().layout_no_wrap(n.clone(), ds::meta(), p.muted_fg);
                    let w = g.size().x;
                    ui.painter().galley(pos2(row.right() - 8.0 - w, row.center().y - g.size().y / 2.0), g, p.muted_fg);
                    w + 10.0
                }
                _ => 0.0,
            };
            let mut job = egui::text::LayoutJob::simple_singleline(pane.label().to_string(), ds::body(ds::weight::REGULAR), p.foreground);
            job.wrap = egui::text::TextWrapping::truncate_at_width(row.right() - 8.0 - count_w - (tile.right() + 10.0));
            let g = ui.painter().layout_job(job);
            ui.painter().galley(pos2(tile.right() + 10.0, row.center().y - g.size().y / 2.0), g, p.foreground);
            self.hits.insert(pane.hit().into(), row);
            if r.clicked() {
                picked = Some(*pane);
            }
        }
        if let Some(pane) = picked {
            let place = self.pane_set();
            self.pane_tabs.insert(place, opened_from_card(pane, place));
            self.open_pane(pane);
        }
        egui::Rect::from_min_max(rest.min, pos2(rest.max.x - SIDE_CARD_W, rest.max.y))
    }

    /// The open panel with no tab (web SidePanelLauncher, #1370): the place's panes as colored buttons, two columns
    /// centered in the column (one when two would cut their names), under the card's heading. A pick opens its pane as
    /// the card's rows do.
    fn column_launcher(&mut self, ui: &mut egui::Ui, area: egui::Rect, p: &Palette) {
        let place = self.pane_set();
        let items = Pane::available(place);
        let count = self.doc_count();
        // web: h-12 buttons, size-8 rounded-lg tiles with a 16 px icon, gap-2
        const ROW: f32 = 48.0;
        const TILE: f32 = 32.0;
        const GAP: f32 = 8.0;
        const HEAD: f32 = 28.0;
        let label_w = items.iter().map(|i| ui.painter().layout_no_wrap(i.label().into(), ds::body(ds::weight::MEDIUM), Color32::WHITE).size().x).fold(0.0, f32::max);
        let count_w = count.as_ref().map_or(0.0, |n| 8.0 + ui.painter().layout_no_wrap(n.clone(), ds::meta(), Color32::WHITE).size().x);
        let cell_w = (8.0 + TILE + 12.0 + label_w + count_w + 12.0).max(160.0);
        let cols = launcher_columns(area.width() - 48.0, cell_w, GAP);
        let rows = items.len().div_ceil(cols);
        let grid_w = cell_w * cols as f32 + GAP * (cols - 1) as f32;
        let grid_h = HEAD + rows as f32 * ROW + rows.saturating_sub(1) as f32 * GAP;
        let origin = pos2((area.center().x - grid_w / 2.0).max(area.left() + 24.0), (area.center().y - grid_h / 2.0).max(area.top() + 24.0));
        self.hits.insert("side_panel_launcher".into(), egui::Rect::from_min_size(origin, vec2(grid_w, grid_h)));
        // Esc with the focus in the list: the panel shuts, the focus goes back to ◫ (else to the composer)
        if std::mem::take(&mut self.launcher_had_focus) && ui.input(|i| i.key_pressed(Key::Escape)) {
            self.launcher = false;
            self.show_doc = false;
            self.focus_after_close = true;
            return;
        }
        let focus_first = std::mem::take(&mut self.launcher_focus_first);
        ui.painter().text(pos2(origin.x + 4.0, origin.y + HEAD / 2.0 - 4.0), egui::Align2::LEFT_CENTER, i18n::tr(place.heading()), ds::meta(), p.muted_fg);
        let mut picked = None;
        for (i, pane) in items.iter().enumerate() {
            let (r, c) = (i / cols, i % cols);
            let cell = egui::Rect::from_min_size(pos2(origin.x + c as f32 * (cell_w + GAP), origin.y + HEAD + r as f32 * (ROW + GAP)), vec2(cell_w, ROW));
            let resp = ui.interact(cell, ui.id().with(("column_launcher", pane.hit())), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            ds::name(&resp, pane.label());
            if focus_first && i == 0 {
                resp.request_focus();
            }
            if resp.has_focus() {
                self.launcher_had_focus = true;
                if i == 0 {
                    self.hits.insert("launcher_first_focused".into(), cell);
                }
            }
            if resp.hovered() {
                ui.painter().rect_filled(cell, radius::LG, p.accent);
            }
            if resp.has_focus() {
                ds::elevation::focus_ring(ui.painter(), cell, radius::LG, ds::colors(ui.ctx()).ring);
            }
            let tint = pane.tint();
            let tile = egui::Rect::from_min_size(pos2(cell.left() + 8.0, cell.center().y - TILE / 2.0), Vec2::splat(TILE));
            ui.painter().rect_filled(tile, radius::LG, tint.gamma_multiply(0.15));
            icons::paint(ui.painter(), egui::Rect::from_center_size(tile.center(), Vec2::splat(16.0)), pane.icon(), 16.0, tint);
            ui.painter().text(pos2(tile.right() + 12.0, cell.center().y), egui::Align2::LEFT_CENTER, pane.label(), ds::body(ds::weight::MEDIUM), p.foreground);
            if let (Pane::Doc, Some(n)) = (pane, &count) {
                ui.painter().text(pos2(cell.right() - 12.0, cell.center().y), egui::Align2::RIGHT_CENTER, n, ds::meta(), p.muted_fg);
            }
            self.hits.insert(format!("launcher_{}", pane.hit()), cell);
            if resp.clicked() {
                picked = Some(*pane);
            }
        }
        if let Some(pane) = picked {
            self.pane_tabs.insert(place, opened_from_card(pane, place));
            self.open_pane(pane);
        }
    }

    /// The side panel column's header (Rafael, Dec 2026: the panel is a full-height column; 52 tall, aligned with
    /// the room's top bar, a hairline under it): the open panes as chips on the left, `[Doc ×] [Equipe ×] [+]` (the one
    /// on screen on accent, each closes with its ×; + adds a pane not open yet), and on the right ⤢ (the doc's expand:
    /// the only one, the doc's own bar has none) and ◫ (closes the panel: the card comes back).
    fn column_header(&mut self, ui: &mut egui::Ui, head: egui::Rect, p: &Palette) {
        let place = self.pane_set();
        // read once: ◫ below may close the launcher this frame, and its chips must not come from the resting pane
        let launcher = self.launcher;
        ui.painter().rect_filled(head, 0.0, p.background);
        ui.painter().hline(head.x_range(), head.bottom() - 0.5, Stroke::new(1.0, p.border));
        window_drag(ui, head, "column_drag");
        self.hits.insert("column_header".into(), head);
        // web: `pr-3 pl-2`, `gap-1` between its parts
        let inner = egui::Rect::from_min_max(pos2(head.left() + 8.0, head.top()), pos2(head.right() - 12.0, head.bottom()));
        // the right side first: ✕, then ⤢ (only for the doc; a file and an app have their own)
        let mut right = ui.new_child(egui::UiBuilder::new().id_salt("column_right").max_rect(inner).layout(Layout::right_to_left(Align::Center)));
        right.spacing_mut().item_spacing.x = 4.0;
        // ✕ "Fechar painel" (web SidePanelHeader `data-side-panel-close`, #1442): the panel shuts and the card comes
        // back. A mouse click moves no focus, and the bar under the pointer takes no hover until it moves (no tooltip
        // left open where ✕ was); Enter on it gives the focus to the bar's ◫, else to the composer.
        let close = right.add(
            ds::button::Button::icon(Icon::X, i18n::tr("Fechar painel"))
                .size(ds::button::Size::Icon)
                .glyph(16.0)
                .tooltip_side(Side::Bottom, 0.0)
                .color(p.muted_fg)
                .hover(p.accent, p.foreground),
        );
        self.hits.insert("side_panel_close".into(), close.rect);
        self.hits.insert("doc_toggle".into(), close.rect);
        if close.clicked() {
            if close.has_focus() && ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Space)) {
                self.focus_after_close = true;
            } else {
                close.surrender_focus();
                let bar = egui::Rect::from_x_y_ranges(ui.ctx().content_rect().x_range(), head.y_range());
                ds::tooltip::quiet(ui.ctx(), bar);
            }
            self.toggle_panel();
        }
        // ⤢: the doc's expand, a file's or an app's full screen (the one expand: their own bars have none)
        let file_open = matches!(self.nav.side, Some(panels::Side::File(_)));
        let app_open = self.nav.side.is_none() && (self.app.is_some() || self.native.is_some());
        let doc_open = self.nav.side.is_none() && !app_open && !launcher;
        let file_open = file_open && !launcher;
        // the launcher has nothing to expand
        if !launcher && (doc_open || file_open || (self.nav.side.is_none() && self.app.is_some())) {
            let big = if doc_open { self.doc.expanded } else { self.nav.full };
            let (icon, tip) = if big { (Icon::Shrink, i18n::tr("Sair da tela cheia")) } else { (Icon::Expand, i18n::tr("Expandir")) };
            let e = header_icon_button(&mut right, icon, p, tip);
            let hit = if doc_open { "doc_expand" } else if file_open { "viewer_full" } else { "app_full" };
            self.hits.insert(hit.into(), e.rect);
            if e.clicked() {
                if doc_open {
                    self.doc.expanded = !self.doc.expanded;
                } else {
                    self.nav.full = !self.nav.full;
                }
            }
        }
        // ↻ "Recarregar" (web AppsPanel `owner.reload()`): the app on screen starts again, its page and its bridge new;
        // full screen stays as it was
        if !launcher && app_open && let Some((conn, name)) = self.app.as_ref().map(|a| (a.bridge.conn.clone(), a.name.clone())) {
            let r = header_icon_button(&mut right, Icon::Refresh, p, i18n::tr("Recarregar"));
            self.hits.insert("app_reload".into(), r.rect);
            if r.clicked() {
                let full = self.nav.full;
                self.open_app_in(conn, &name);
                self.nav.full = full;
            }
        }
        let used = inner.right() - right.min_rect().left();
        let chips_rect = egui::Rect::from_min_max(inner.min, pos2(inner.right() - used - 4.0, inner.bottom()));
        let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("column_chips").max_rect(chips_rect).layout(Layout::left_to_right(Align::Center)));
        ui.set_clip_rect(chips_rect.intersect(head));
        ui.spacing_mut().item_spacing.x = 4.0;
        let ui = &mut ui;
        // full screen: where the chat was first, as a breadcrumb (web SidePanelHeader `data-side-panel-back`, Valls):
        // 💬 the thread's title (else the room's name), muted and cut, then ›, then the chips. A click (or Enter) leaves
        // full screen, back to the chat; ⤡ and Esc still do too
        let expanded = if doc_open { self.doc.expanded } else { (file_open || app_open) && self.nav.full };
        if expanded {
            let label = self.current_epic().map(|e| e.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| self.room_title());
            let back = back_crumb(ui, &label, p);
            self.hits.insert("column_back".into(), back.rect);
            let (chevron, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
            icons::paint(ui.painter(), chevron, Icon::ChevronRight, 16.0, p.muted_fg);
            if back.clicked() {
                if doc_open {
                    self.doc.expanded = false;
                } else {
                    self.nav.full = false;
                }
            }
        }
        // an app on screen (side None) is not the Doc: no chip shows as on screen for it
        let on = if app_open || launcher { None } else { Pane::of(&self.nav.side) };
        // the official chat channel has no panes: no chips and no + (its file, app or search stays)
        let channel = self.chat_channel_open();
        let chips = if channel {
            Vec::new()
        } else {
            let tabs = self.pane_tabs.entry(place).or_default();
            let chips = pane_chips(tabs, on, place);
            tabs.clone_from(&chips);
            chips
        };
        let more = if channel { Vec::new() } else { panel_more(&chips, place) };
        // what doesn't fit (the file's chip and + keep their room) goes to ⌄ at the row's end
        let file_name = match &self.nav.side {
            Some(panels::Side::File(f)) => Some(f["name"].as_str().unwrap_or("").to_string()),
            _ => None,
        };
        // the file's chip keeps its × in a narrow column: its name gives way first (room for ⌄ and + kept)
        let file_max = (ui.available_width() - CHIP_CHROME - 4.0 - if more.is_empty() { 0.0 } else { 36.0 } - if chips.is_empty() { 0.0 } else { 36.0 }).clamp(24.0, CHIP_LABEL_MAX);
        let fixed = file_name.as_deref().map_or(0.0, |n| chip_w(ui, n, None, file_max) + 4.0) + if more.is_empty() { 0.0 } else { 36.0 };
        // the Doc's tasks after its name (web SidePanelItem `count`)
        let doc_count = self.doc_count();
        let count_of = |c: Pane| if c == Pane::Doc { doc_count.as_deref() } else { None };
        let natural: Vec<f32> = chips.iter().map(|c| chip_w(ui, c.label(), count_of(*c), CHIP_LABEL_MAX)).collect();
        let on_at = chips.iter().position(|c| Some(*c) == on);
        // what goes to ⌄ is decided at the tabs' narrowest (web splitTabs), then the shown ones shrink to fit
        let narrowest: Vec<f32> = natural.iter().enumerate().map(|(i, w)| if Some(i) == on_at { *w } else { w.min(CHIP_MIN) }).collect();
        let mut room = ui.available_width() - fixed;
        let (mut shown, mut hidden) = fit_chips(&narrowest, on_at, room);
        if !hidden.is_empty() {
            room -= 36.0;
            (shown, hidden) = fit_chips(&narrowest, on_at, room);
        }
        let shown_natural: Vec<f32> = shown.iter().map(|&i| natural[i]).collect();
        let squeezed = squeeze_chips(&shown_natural, shown.iter().position(|&i| Some(i) == on_at), room);
        let mut picked = None;
        let mut closed = None;
        for (k, &i) in shown.iter().enumerate() {
            let c = &chips[i];
            let tab = PanelTab { id: c.hit(), label: c.label(), icon: c.icon(), count: count_of(*c), kind: c.kind(), max: CHIP_LABEL_MAX, width: Some(squeezed[k]), on: on == Some(*c) };
            if self.probe_focus_last_x && chips.len() == 1 && file_name.is_none() {
                self.probe_focus_last_x = false;
                ui.memory_mut(|m| m.request_focus(ui.id().with(("open_chip_x", c.hit()))));
            }
            let (body, x, rect) = open_chip(ui, tab, p);
            self.hits.insert(c.hit().into(), rect);
            self.hits.insert(format!("{}_close", c.hit()), chip_x(rect));
            if body {
                picked = Some(*c);
            }
            if x {
                closed = Some(i);
            }
        }
        if !hidden.is_empty() {
            let fold = header_icon_button(ui, Icon::ChevronDown, p, i18n::tr("Mais abas"));
            self.hits.insert("panel_more".into(), fold.rect);
            ds::menu::Dropdown::new(&fold).width(200.0).show(|menu| {
                for &i in &hidden {
                    let c = chips[i];
                    let r = menu.item(ds::menu::Item::new(c.label()).icon(c.icon()));
                    self.hits.insert(format!("more_{}", c.hit()), r.rect);
                    if r.clicked() {
                        picked = Some(c);
                    }
                }
            });
        }
        // a file open beside the chat is a chip too, on screen, its × closes it (back to the chip on its left)
        let mut file_closed = false;
        if let Some(name) = &file_name {
            let tab = PanelTab { id: "file", label: name, icon: Icon::FileText, count: None, kind: i18n::tr("Arquivo ao lado do chat"), max: file_max, width: None, on: true };
            let (_, x, rect) = open_chip(ui, tab, p);
            self.hits.insert("file_chip".into(), rect);
            self.hits.insert("viewer_close".into(), chip_x(rect));
            file_closed = x;
        }
        if !more.is_empty() {
            let plus = header_icon_button(ui, Icon::Plus, p, i18n::tr("Adicionar aba"));
            self.hits.insert("panel_add".into(), plus.rect);
            // DECO_PANEL_ADD=1 holds it open (screenshots)
            let held = std::env::var("DECO_PANEL_ADD").is_ok_and(|v| v == "1");
            ds::menu::Dropdown::new(&plus).width(200.0).open(held).show(|menu| {
                for m in &more {
                    let r = menu.item(ds::menu::Item::new(m.label()).icon(m.icon()));
                    self.hits.insert(format!("add_{}", m.hit()), r.rect);
                    if r.clicked() {
                        picked = Some(*m);
                    }
                }
            });
        }
        if file_closed {
            self.nav.full = false;
            match chips.last().copied() {
                Some(t) => self.open_pane(t),
                None => {
                    // the file was the last tab: the panel closes, and the next ◫ must not bring it back
                    self.nav.side = None;
                    self.show_doc = false;
                    self.launcher = false;
                }
            }
        } else if let Some(i) = closed {
            let mut view = chips.clone();
            let after = close_chip(&mut view, i, on);
            self.pane_tabs.insert(place, view.clone());
            match after {
                AfterClose::Keep => {}
                AfterClose::Show(next) => self.open_pane(next),
                AfterClose::Closed => {
                    // the last tab's ×: the panel closes, the card beside the chat comes back (Valls, Dec 18). From
                    // the keyboard (Enter or Space on the ×, which is gone now), the focus goes to what opens the
                    // panel again: the card's first row, or the bar's ◫ in a narrow room (web #1433).
                    if ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Space)) {
                        if self.card_beside {
                            self.focus_card_first = true;
                        } else {
                            self.focus_after_close = true;
                        }
                    }
                    self.show_doc = false;
                    self.launcher = false;
                    self.nav.side = resting_side(None, self.resting_people && !self.in_conversation());
                }
            }
        } else if let Some(t) = picked {
            let tabs = self.pane_tabs.entry(place).or_default();
            if !tabs.contains(&t) {
                tabs.push(t);
            }
            self.open_pane(t);
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let channel = self.chat_channel_open();
        let epic = self.current_epic().cloned().filter(|_| !channel);
        // a click on the open thread's title renames it (web RoomBarTitle); the field closes without saving when the
        // thread changes or can't be renamed any more
        let me = self.me_email();
        let renamable = epic.as_ref().is_some_and(|e| self.room.as_ref().is_some_and(|r| thread_actions::can_rename_thread(r, &e.id, &me)));
        self.thread_acts.keep_edit(self.room.as_ref().map(|r| r.room_id.as_str()), epic.as_ref().map(|e| e.id.as_str()), renamable);
        let peer = self.dm_peer();
        // a group conversation (decocms/chat#1098): a DM's bar with its two faces and its title, no Doc, no Pessoas
        // (#1104), no "Ligar para" (a DM's)
        let group = if peer.is_none() { self.open_group().cloned() } else { None };
        let room_title = self.room_title();
        let conversation = channel || peer.is_some() || group.is_some();
        // a room's thread (beside the Inbox's list too) while the room is not read yet: its status is not known, its
        // slot is (web #1474)
        let inbox = self.inbox_place();
        let loading_thread = self.room.is_none() && matches!(self.view, View::Epic(_)) && !conversation && !self.in_smart();
        let mut act = None;
        egui::Panel::top("top")
            .exact_size(52.0)
            .frame(Frame::new().fill(p.background).inner_margin(Margin { left: 13, right: 13, top: 0, bottom: 0 }))
            .show_separator_line(false)
            .show(ui, |ui| {
                // the whole bar: 13 in on both sides, so ◧ and ◫ sit as far from their edges (Rafael, msg 1530)
                let m = ui.max_rect();
                let bar = egui::Rect::from_min_max(pos2(m.left() - 13.0, m.top()), pos2(m.right() + 13.0, m.bottom()));
                // one hairline under it (web border-b); the card's outline is the other edges
                ui.painter().hline(bar.x_range(), bar.bottom() - 0.5, Stroke::new(1.0, p.border));
                window_drag(ui, bar, "top_drag");
                let browser = self.browser.state().filter(|s| s.open);
                // the title's pieces after it: the status pill and the link
                // the room's search lives only in its sidebar's bar (decocms/chat#1414)
                let room_search = false;
                // a narrow bar (web #1368: under 36rem of the bar itself, a container query) keeps the thread's status
                // as its icon alone, its name in the tooltip
                let compact = bar_compact(bar.width());
                // the status pill is the first of the bar's buttons on the right (web #1459, Gimenes msg 3102): not after the title
                let after_title = if renamable { PENCIL_W } else { 0.0 } + if room_search { 8.0 + self.convo_search_w(ui.ctx()) } else { 0.0 };
                // What the left side needs at least: ◧ (the box closed), ← →, the Inbox's pill and its › (its places), the
                // room's icon alone, › and the title's first 12 characters (a thread), or the room's pill (its main chat).
                // The room's name gives way first (room_crumb), then the room's actions go into "…" (room_actions), so the
                // title is never squeezed to a few letters under the status (Pamela, deco.chat 56a6e498 m5863).
                let left_min = if self.sidebar_open { 0.0 } else { 36.0 }
                    + HISTORY_W
                    + if inbox { place::pill_width(ui, "Inbox", place::PILL_MAX, p) + 4.0 + CHEVRON_W } else { 0.0 }
                    + match &epic {
                        Some(e) => (if inbox { 20.0 } else { place::PILL_ICON_ONLY }) + 4.0 + CHEVRON_W + title_min_w(ui, &e.title) + after_title + 8.0,
                        None => place::PILL_AROUND + title_min_w(ui, &room_title) + 4.0,
                    };
                // the status' slot, drawn after the actions (right to left), and what came between them last frame (the
                // browser, the call's pill)
                let status_w = if epic.is_some() || loading_thread { status_pill_w(compact) + 4.0 } else { 0.0 };
                let tail_id = egui::Id::new("top_bar_tail_w");
                let tail_w = ui.ctx().data(|d| d.get_temp::<f32>(tail_id)).unwrap_or(0.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    // The room side panel: while it is closed, ◫ at the bar's end opens it; while it is open, ✕, the
                    // chips and + are in the column's own header (column_header), and this bar ends at its border.
                    // the official chat channel has no doc and no panes to open (only a file, an app or search)
                    // Where the card shows beside the chat, it opens the panel and the bar has no ◫ (web #1442).
                    if self.panel_state() == PanelState::Closed && !channel && !self.card_beside {
                        let toggle = panel_toggle(ui, p);
                        self.hits.insert("doc_toggle".into(), toggle.rect);
                        if std::mem::take(&mut self.focus_after_close) {
                            toggle.request_focus();
                        }
                        self.toggle_focused = toggle.has_focus();
                        if toggle.clicked() {
                            // Enter (or Space) on it: the list's first item takes the focus
                            self.launcher_focus_first = toggle.has_focus() && ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Space));
                            self.open_panel_list();
                        }
                    }
                    if std::mem::take(&mut self.focus_after_close) {
                        self.focus_composer = true;
                    }
                    // the room's call: "Iniciar chamada", the green phone before it (CallControls)
                    let peer_name = peer.as_ref().map(|_| room_title.split_whitespace().next().unwrap_or("").to_string());
                    if !channel {
                        self.call_start_button(ui, peer_name.as_deref(), compact, p);
                    }
                    // a room's actions, before the call (web RoomHeader, #1385: they left the sidebar's top row):
                    // ☆ (a room of yours), 🔗 "Copiar link da sala", ⚡ "Webhooks", then "Convidar pessoas"
                    if !conversation && !self.in_smart() {
                        let room = ui.available_width() - status_w - tail_w - left_min;
                        self.room_actions(ui, room, p);
                    }
                    let tail_from = ui.available_width();
                    // a DM's or a group's search at the bar's end (web RoomHeader: "a DM (no inbox) keeps it here");
                    // a room's is on the bar's left (below)
                    // a DM's and a group's search is in the sidebar's bar now, not here (decocms/chat#1414)
                    // Browser: only while the agent browser is open on this computer (agent_browser.rs), a green dot
                    // on its globe while an agent drives it.
                    if let Some(st) = browser.filter(|_| !conversation) {
                        let on = self.show_doc && self.nav.side == Some(panels::Side::Browser);
                        let b = tab_button(ui, Icon::Globe, i18n::tr("Browser"), None, on, p);
                        if st.active {
                            let dot = pos2(b.rect.left() + 12.0 + 15.0, b.rect.center().y - 6.0);
                            ui.painter().circle(dot, 3.5, p.success, Stroke::new(1.5, p.card));
                        }
                        self.hits.insert("browser_toggle".into(), b.rect);
                        if b.ds_tooltip(i18n::tr("Ver o browser do agent")).clicked() {
                            self.browser_auto = None;
                            if on {
                                self.nav.side = None;
                            } else {
                                self.nav.side = Some(panels::Side::Browser);
                                self.show_doc = true;
                            }
                        }
                    }
                    if !channel {
                        self.call_controls(ui, p);
                    }
                    let tail = tail_from - ui.available_width();
                    ui.ctx().data_mut(|d| d.insert_temp(tail_id, tail));
                    // the thread's status (A fazer … Feito): the left-most of the bar's buttons on the right (web #1459,
                    // Gimenes msg 3102); right to left, so it is added last
                    if let Some(e) = &epic {
                        act = status_pill(ui, e, compact, &mut self.hits, p);
                    } else if loading_thread {
                        // the room not read yet (web #1474, RoomSkeleton): the pill's slot, its one width, so the title
                        // and the buttons don't move when the status lands
                        let (r, _) = ui.allocate_exact_size(vec2(status_pill_w(compact), 24.0), Sense::hover());
                        ui.painter().rect_filled(r, radius::BUTTON, skeleton::ink(ui.ctx(), p));
                        self.hits.insert("status_slot".into(), r);
                    }
                    // the left side in what the right left: the title cut where its pieces after it start
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        // gap-1 between the bar's pieces, gap-2 inside the title
                        ui.spacing_mut().item_spacing.x = 4.0;
                        // the left side is the room the right side left, nothing past it: the title never runs under
                        // the status or the buttons
                        let left = ui.max_rect().intersect(ui.clip_rect());
                        ui.set_clip_rect(left);
                        self.bar_start(ui, true, p);
                        match &epic {
                            Some(e) => {
                                // web RoomBarTitle `crumb`: the room links back to its main chat, then › (chevron-right 14,
                                // subtle), then the thread, with no face (its row shows who opened it, decocms/chat#1784)
                                // the room's name: at most CRUMB_SHARE of the bar, and only what the title's first 12
                                // characters leave (› 18, the room's icon and what is around its name)
                                let title_min = title_min_w(ui, &e.title) + after_title + 8.0;
                                let around = if inbox { 20.0 + 4.0 + 4.0 } else { place::PILL_AROUND };
                                let name_room = (ui.available_width() - 4.0 - CHEVRON_W - title_min - around - 4.0).min(bar.width() * CRUMB_SHARE);
                                if self.room_crumb(ui, false, name_room, p) {
                                    // always this room's main chat (back() is the browser's history: it went to the place
                                    // before, a thread of another room); a step back can undo. Through open_room, as the
                                    // rail: from a thread beside the Inbox's list it is the room, with its own threads (Gui,
                                    // Dec 30 2026: go(View::Main) kept the Inbox's list beside the room's main)
                                    if let Some(id) = self.room_id.clone() {
                                        self.open_room(&id);
                                    }
                                }
                                chevron(ui, p);
                                ui.add_space(4.0);
                                let room_id = self.room_id.clone();
                                let editing = self.thread_acts.editing.as_ref().is_some_and(|x| x.id == e.id);
                                if editing {
                                    self.thread_title_field(ui, (ui.available_width() - after_title - 8.0).max(40.0), p);
                                } else {
                                    let mut job = egui::text::LayoutJob::simple_singleline(e.title.clone(), ds::body(ds::weight::MEDIUM), p.foreground);
                                    job.wrap = egui::text::TextWrapping::truncate_at_width((ui.available_width() - after_title - 8.0).max(40.0));
                                    let g = ui.fonts_mut(|f| f.layout_job(job));
                                    let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                                    // a right click on the title: the thread's menu; a drag still moves the window; a click
                                    // (no drag) renames
                                    let title = window_drag(ui, r, "thread_title");
                                    self.hits.insert("thread_title".into(), r);
                                    let pencil = renamable.then(|| ui.allocate_exact_size(vec2(PENCIL_W - 4.0, PENCIL_W - 4.0), Sense::click()));
                                    let pencil_hot = pencil.as_ref().is_some_and(|(_, pr)| pr.hovered());
                                    if renamable && (title.hovered() || pencil_hot) {
                                        // hover: the title on `accent`, the pencil after it
                                        ui.painter().rect_filled(r.expand2(vec2(4.0, 2.0)), radius::SM, p.accent);
                                    }
                                    ui.painter().galley(r.min, g, p.foreground);
                                    let mut rename = renamable && title.clicked();
                                    if let Some((pr, presp)) = pencil {
                                        self.hits.insert("thread_title_edit".into(), pr);
                                        if title.hovered() || pencil_hot {
                                            icons::paint(ui.painter(), pr, Icon::Pencil, 14.0, if pencil_hot { p.foreground } else { p.muted_fg });
                                        }
                                        rename |= presp.on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(i18n::tr("Renomear thread")).clicked();
                                    }
                                    if rename && let Some(room) = room_id.as_deref() {
                                        self.thread_acts.start_edit(room, &e.id, &e.title);
                                    }
                                    if let Some(room) = room_id.clone() {
                                        ds::menu::ContextMenu::new(&title).kind(ds::menu::Kind::Dropdown).width(thread_menu::WIDTH).show(|m| self.thread_menu_items(m, &room, &e.id, epic_action(e), thread_actions::Via::Header));
                                    }
                                }
                                // the bar's 🔗 copies this thread's link here (room_actions, web #1464); its status is on
                                // the bar's right
                            }
                            None if channel => {
                                ui.add_space(4.0);
                                let (icon, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                                chat_channel::paint(ui.ctx(), ui.painter(), icon);
                                ui.add_space(4.0);
                                let name = ui.label(RichText::new(chat_channel::NAME).font(ds::body(ds::weight::MEDIUM)).color(p.foreground));
                                self.hits.insert("chat_channel_title".into(), name.rect);
                            }
                            None if peer.is_some() => {
                                // RoomBarTitle in a DM: the person, their face beside the name (14/500)
                                ui.add_space(4.0);
                                face(ui, peer.as_deref().unwrap_or(""), 24.0);
                                ui.add_space(4.0);
                                let own = peer.as_deref() == Some(self.me.as_str());
                                let name = if own { i18n::tr("Você").to_string() } else { room_title.clone() };
                                ui.add(egui::Label::new(RichText::new(name).font(ds::body(ds::weight::MEDIUM)).color(p.foreground)).truncate());
                            }
                            // RoomBarTitle in a group conversation: two of its people's faces (GroupAvatar xs, 24) and its title
                            None if group.is_some() => {
                                ui.add_space(4.0);
                                let (cell, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                                let g = group.as_ref().expect("group");
                                avatar::paint_group(ui.ctx(), ui.painter(), cell, &g.faces(), p.background);
                                self.hits.insert("group_face".into(), cell);
                                ui.add_space(4.0);
                                let mut job = egui::text::LayoutJob::simple_singleline(room_title.clone(), ds::body(ds::weight::MEDIUM), p.foreground);
                                job.wrap = egui::text::TextWrapping::truncate_at_width(ui.available_width().max(40.0));
                                let gl = ui.fonts_mut(|f| f.layout_job(job));
                                let (r, _) = ui.allocate_exact_size(gl.size(), Sense::hover());
                                ui.painter().galley(r.min, gl, p.foreground);
                                self.hits.insert("group_title".into(), r);
                            }
                            // the Inbox's main thread is the conversation "chat" (web RoomHeader data-smart-title, decocms/chat#1379):
                            // chat's picture, "chat", your Inbox with notices, news and a summary only you see
                            None if self.in_smart() => self.chat_title(ui, p),
                            // a room's main thread: its icon and name (web RoomBarTitle `roomHeading`, 14/500); the
                            // sidebar has no room row since web #1385
                            None => {
                                self.room_crumb(ui, true, 0.0, p);
                            }
                        }
                        // a room's search on the bar's left (Rafael's mockups: "Buscar em <sala>"); the same field and
                        // Search pane as a DM's (convo_search.rs)
                        if room_search {
                            ui.add_space(4.0);
                            self.convo_search_field(ui, p);
                        }
                    });
                });
            });
        if let Some(a) = act {
            self.task_act(a);
        }
    }

    /// The room in the top bar, once (web RoomBarTitle, decocms/chat#1784): its pill (place.rs), or, in an Inbox's place
    /// (the pill there is the Inbox's), its icon and its name, muted. In a thread (`main` false) a click goes to the main
    /// chat (true), the warning pencil after it says the main chat has a draft, and `room` is the most its name may take:
    /// it truncates first when the bar is short, and under `CRUMB_NAME_MIN` only the icon is left, the name in its tooltip
    /// (the thread's title keeps its room). In the main chat it is the heading, no link.
    fn room_crumb(&mut self, ui: &mut egui::Ui, main: bool, room: f32, p: &Palette) -> bool {
        let Some(id) = self.room_id.clone() else { return false };
        let title = self.room_title();
        let listed = self.rooms.iter().find(|x| x.room_id == id).cloned();
        let icon = company::room_icon(&id, &self.rooms, &self.company.rooms, &self.invites.list);
        let pill = !self.inbox_place();
        let unread = !main && self.room.as_ref().and_then(|r| r.live.as_ref()).is_some_and(|l| l.unread.contains("main"));
        let draft = !main && self.comp.unsent(&id, "main").is_some();
        let pen_w = if draft { 4.0 + 14.0 } else { 0.0 };
        // the pill's whole width, or the plain name's
        let max = if main { ui.available_width() } else if pill { room + place::PILL_AROUND - pen_w } else { (place::PILL_MAX - 20.0 - 8.0 - pen_w).min(room) };
        let tile_only = !pill && max < CRUMB_NAME_MIN;
        let ink = p.muted_fg;
        let g = (!pill).then(|| {
            let mut job = egui::text::LayoutJob::simple_singleline(if tile_only { String::new() } else { title.clone() }, ds::body(if unread { ds::weight::BOLD } else { ds::weight::REGULAR }), ink);
            job.wrap = egui::text::TextWrapping::truncate_at_width(max);
            ui.fonts_mut(|f| f.layout_job(job))
        });
        let body_w = match &g {
            None => place::pill_width(ui, &title, max, p),
            Some(_) if tile_only => 20.0,
            Some(g) => 20.0 + 4.0 + g.size().x + 4.0,
        };
        let size = vec2(body_w + pen_w, if pill { place::PILL_H } else { 24.0 });
        let (r, resp) = if main {
            // the heading: a drag still moves the window (as the bar around it), a right click opens the room's menu
            let (r, _) = ui.allocate_exact_size(size, Sense::hover());
            (r, window_drag(ui, r, "room_heading"))
        } else {
            ui.allocate_exact_size(size, Sense::click())
        };
        // a right click (Shift+F10 when it has the focus) on the room's name opens the rail's room menu (web
        // RoomBarTitle `onmenu`, Pamela's mock 4, msg 10221): a room of your rail, not a DM, a group or the room beside
        // the Inbox's list
        let beside = self.smart.beside.as_deref() == Some(id.as_str());
        if let Some(listed) = listed.as_ref().filter(|_| !beside) {
            ds::menu::ContextMenu::new(&resp).kind(ds::menu::Kind::Dropdown).width(room_menu::WIDTH).keys(false).show(|m| self.room_menu_items(m, listed, false, false, p));
        }
        let body = egui::Rect::from_min_size(r.min, vec2(body_w, r.height()));
        let named = match g {
            None => {
                let tint = match &listed {
                    Some(x) => room_tint::shown(ui.ctx(), x),
                    // a room not on your list (opened by a link, or from the company's): its icon's, else its marble's
                    None => match icon {
                        Some(v) => avatar::room_icon_tint(ui.ctx(), &id, v),
                        None => room_tint::of_marble(&title),
                    },
                };
                self.hits.insert("place_pill".into(), body);
                place::paint_pill(ui, body, max, &place::Pill { title: &title, tint, icon: place::Icon::Room { id: &id, icon } }, p)
            }
            Some(g) => {
                let tile = egui::Rect::from_min_size(pos2(r.left(), r.center().y - 10.0), Vec2::splat(20.0));
                avatar::paint_room(ui.ctx(), ui.painter(), tile, &title, radius::MD, icon.map(|v| (id.as_str(), v)));
                let ink = if !main && resp.hovered() { p.foreground } else { ink };
                ui.painter().galley_with_override_text_color(pos2(tile.right() + 4.0, r.center().y - g.size().y / 2.0), g, ink);
                !tile_only
            }
        };
        if resp.has_focus() {
            ds::elevation::focus_ring(ui.painter(), body, 10.0, ds::colors(ui.ctx()).ring);
        }
        if draft {
            let pen = egui::Rect::from_center_size(pos2(r.right() - 7.0, r.center().y), Vec2::splat(14.0));
            icons::paint(ui.painter(), pen, Icon::Pencil, 14.0, p.warning);
        }
        if main {
            self.hits.insert("room_heading".into(), r);
            return false;
        }
        self.hits.insert("thread_back".into(), r);
        self.hits.insert("room_home".into(), r);
        let tip = if named { i18n::tr("Voltar pra sala principal").to_string() } else { format!("{title} · {}", i18n::tr("Voltar pra sala principal")) };
        resp.on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(tip).clicked()
    }

    /// The room's actions at the top bar's end (web room-sidebar/RoomActions + the invite): laid right to left, so the
    /// invite comes first here and ☆ last. The default 32 px ghost icon buttons, 16 px glyphs, muted. `room` is the width
    /// they may take: where they don't all fit (a narrow bar, the side panel open), the least used go into a "…" menu at
    /// the group's end, in `BAR_OVERFLOW`'s order, so the thread's title keeps its room (Pamela, deco.chat 56a6e498).
    fn room_actions(&mut self, ui: &mut egui::Ui, room: f32, p: &Palette) {
        let Some(id) = self.room_id.clone() else { return };
        // in a thread the link is the thread's (web #1464, Gimenes msg 3140: thread_link, as the thread menu's item);
        // in the main view, the room's
        // the open thread, its epic read or not yet (web RoomActions takes header.thread)
        let thread = match &self.view {
            View::Epic(t) => Some(t.clone()),
            _ => None,
        };
        let share = if thread.is_some() { "Copiar link da thread" } else { "Copiar link da sala" };
        // ☆ only in a room: not on a thread the Inbox opened beside its list (web #1464, Gimenes msg 3167)
        let beside = self.smart.beside.as_deref() == Some(id.as_str());
        let listed = self.rooms.iter().find(|x| x.room_id == id).filter(|_| !beside);
        let star = listed.map(|x| room_menu::is_favorite(x, self.room_menu.stars.get(&x.room_id).copied()));
        // right to left: the invite, ⚡, 🔗, ☆
        let present: Vec<BarAction> = [BarAction::Invite, BarAction::Hooks, BarAction::Share, BarAction::Favorite].into_iter().filter(|a| *a != BarAction::Favorite || star.is_some()).collect();
        let hidden = bar_overflow(&present, room);
        let mut pick = None;
        if !hidden.is_empty() {
            // "…": what didn't fit, in the bar's order (left to right)
            let more = ui.add(ds::button::Button::icon(Icon::MoreH, i18n::tr("Mais ações")).size(ds::button::Size::Icon).glyph(16.0).tooltip_side(Side::Bottom, 0.0).color(p.muted_fg).hover(p.accent, p.foreground));
            self.hits.insert("room_more".into(), more.rect);
            ds::menu::Dropdown::new(&more).align(ds::float::Align::End).width(224.0).show(|m| {
                for a in present.iter().rev().filter(|a| hidden.contains(a)) {
                    let (glyph, tip, ink) = match a {
                        BarAction::Favorite => {
                            let (g, t) = room_menu::star_look(star.unwrap_or(false));
                            (g, t, star.unwrap_or(false).then_some(p.warning))
                        }
                        BarAction::Share => (Icon::Link, share, None),
                        BarAction::Hooks => (Icon::Zap, "Webhooks", None),
                        BarAction::Invite => (Icon::UserPlus, "Convidar pessoas", None),
                    };
                    let item = ds::menu::Item::new(i18n::tr(tip)).icon(glyph);
                    let item = match ink {
                        Some(c) => item.icon_color(c),
                        None => item,
                    };
                    let b = m.item(item);
                    self.hits.insert(format!("room_more_{}", a.key()), b.rect);
                    if b.clicked() {
                        pick = Some(*a);
                    }
                }
            });
        }
        for a in present.iter().filter(|a| !hidden.contains(a)) {
            let b = match a {
                BarAction::Invite => ui.add(ds::button::Button::icon(Icon::UserPlus, i18n::tr("Convidar pessoas")).size(ds::button::Size::Icon).glyph(18.0).tooltip_side(Side::Bottom, 0.0).color(p.muted_fg).hover(p.accent, p.foreground)),
                BarAction::Hooks | BarAction::Share => {
                    let (glyph, tip) = if *a == BarAction::Hooks { (Icon::Zap, "Webhooks") } else { (Icon::Link, share) };
                    ui.add(ds::button::Button::icon(glyph, i18n::tr(tip)).size(ds::button::Size::Icon).glyph(16.0).tooltip_side(Side::Bottom, 0.0).color(p.muted_fg).hover(p.accent, p.foreground))
                }
                BarAction::Favorite => {
                    let on = star.unwrap_or(false);
                    let (glyph, tip) = room_menu::star_look(on);
                    let ink = if on { p.warning } else { p.muted_fg };
                    ui.add(ds::button::Button::icon(glyph, i18n::tr(tip)).size(ds::button::Size::Icon).glyph(16.0).tooltip_side(Side::Bottom, 0.0).color(ink).hover(p.accent, if on { p.warning } else { p.foreground }))
                }
            };
            self.hits.insert(a.key().into(), b.rect);
            if b.clicked() {
                pick = Some(*a);
            }
        }
        match pick {
            Some(BarAction::Invite) => self.open_invite(),
            Some(BarAction::Hooks) => self.open_thread_hooks(&id, "main"),
            Some(BarAction::Share) => match &thread {
                Some(t) => self.copy_thread_link(&id, t),
                None => self.copy_link(&id),
            },
            Some(BarAction::Favorite) => self.toggle_favorite(&id),
            None => {}
        }
    }

    fn doc_pane(&mut self, ui: &mut egui::Ui, p: &Palette, frame: &eframe::Frame) {
        if self.app.is_some() {
            return self.app_pane(ui, p, frame);
        }
        if self.native.is_some() {
            return self.native_pane(ui, p);
        }
        if self.room.is_none() && self.room_id.is_some() {
            egui::CentralPanel::default_margins().frame(Frame::new().fill(p.background)).show(ui, |ui| {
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
        // a click on the doc's text selects it, as anywhere else (Gui, deco.chat msg 8757): "Editar" opens the editor;
        // what takes its own click (tasks, cards, apps, the Inbox's "Hoje") is kept out of the quote's selection
        let (mut own_click, mut text_area) = (vec![], None::<egui::Rect>);
        // the doc's HTML apps laid out this frame (name, opening, rect, the doc's visible part) and a marker resized
        let (mut webs, mut resize) = (vec![], None);
        egui::CentralPanel::default_margins()
            .frame(Frame::new().fill(p.background))
            .show(ui, |ui| {
                // The web's doc bar: the doc's name (the thread's title, or the room's), 47 px and a rule.
                let name = epic.as_ref().map(|e| e.title.clone()).or_else(|| self.room.as_ref().map(|r| r.title.clone())).unwrap_or_default();
                self.doc_bar(ui, p, &name, epic.as_ref().map(|e| e.id.as_str()), &raw);
                if self.doc.decisions {
                    egui::ScrollArea::vertical().id_salt("doc_decisions").auto_shrink(false).show(ui, |ui| {
                        Frame::new().inner_margin(Margin::same(16)).show(ui, |ui| self.decisions_pane(ui, p));
                    });
                    return;
                }
                if self.doc_body(ui, p) {
                    return;
                }
                let scrolled = egui::ScrollArea::vertical().id_salt("doc").auto_shrink(false).show(ui, |ui| {
                    let framed = Frame::new().inner_margin(Margin { left: 16, right: 16, top: 23, bottom: 12 }).show(ui, |ui| {
                        // a block that takes its own clicks: the rect it took
                        let block = |ui: &egui::Ui, top: f32| egui::Rect::from_x_y_ranges(ui.max_rect().x_range(), top..=ui.cursor().top());
                        // the Inbox's doc "Hoje": the week's usage and what needs you over the doc (smart_inbox.rs)
                        if epic.is_none() && self.in_smart() {
                            ui.set_max_width(ui.clip_rect().width() - 34.0);
                            let top = ui.cursor().top();
                            self.smart_today(ui, p);
                            own_click.push(block(ui, top));
                        }
                        if doc.trim().is_empty() {
                            ui.label(RichText::new(i18n::tr("Sem doc ainda.")).color(p.muted_fg));
                        } else {
                            ui.set_max_width(ui.clip_rect().width() - 34.0);
                            // `[[app:room/<name>]]` lines: the room's `apps/<name>.json` drawn right here,
                            // else a button that opens `apps/<name>.html`. The rest is Markdown.
                            let t0 = Instant::now();
                            let mut chunk = String::new();
                            let mut open = None;
                            // a ```card fence (web DocumentCard): its opening line and source while read, the cards
                            // seen so far (each keeps its state by thread + index), inside another fence
                            let (mut card, mut n_cards, mut fenced) = (None::<(&str, String)>, 0, false);
                            for line in doc.lines() {
                                let fence = line.trim_start().strip_prefix("```");
                                if let Some((_, src)) = card.as_mut() {
                                    if fence.is_none() {
                                        src.push_str(line);
                                        src.push('\n');
                                        continue;
                                    }
                                    let (open_line, src) = card.take().expect("some");
                                    if let Some(spec) = native_app::doc_card(&src) {
                                        md::doc(ui, &std::mem::take(&mut chunk), p);
                                        ui.add_space(6.0);
                                        let id = doc_card_id(epic.as_ref().map_or("main", |e| e.id.as_str()), n_cards);
                                        let top = ui.cursor().top();
                                        self.card_ui(ui, id, &spec, native_app::CardCx { actionable: false, picked: None }, p);
                                        own_click.push(block(ui, top));
                                        ui.add_space(6.0);
                                    } else {
                                        chunk.push_str(&format!("{open_line}\n{src}{line}\n"));
                                    }
                                    n_cards += 1;
                                    continue;
                                }
                                if let Some(lang) = fence {
                                    if !fenced && lang.trim().eq_ignore_ascii_case("card") {
                                        card = Some((line, String::new()));
                                        continue;
                                    }
                                    fenced = !fenced;
                                }
                                if let (TASKS_SLOT, Some(e)) = (line, &epic) {
                                    md::doc(ui, &std::mem::take(&mut chunk), p);
                                    ui.add_space(9.0);
                                    let owners = self.owners();
                                    let top = ui.cursor().top();
                                    // a person's name for the "fazendo agora" line (live.rs `Extra::name`)
                                    let names = self.room.as_ref().and_then(|r| r.live.as_ref()).filter(|_| e.tasks.iter().any(live_ui::is_doing)).map(|l| l.names.clone()).unwrap_or_default();
                                    let name = |email: &str| names.get(email).filter(|n| !n.is_empty()).cloned().unwrap_or_else(|| email.split('@').next().unwrap_or(email).to_string());
                                    act = tasks_block(ui, e, &mut self.acts, &owners, &name, &mut self.hits, p);
                                    own_click.push(block(ui, top));
                                    ui.add_space(10.0);
                                    continue;
                                }
                                let Some(name) = apps::doc_marker(line) else {
                                    chunk.push_str(line);
                                    chunk.push('\n');
                                    continue;
                                };
                                md::doc(ui, &std::mem::take(&mut chunk), p);
                                let top = ui.cursor().top();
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
                                    Some(DocApp::Web(a, _)) if self.laid_out.insert(name.to_string()) => {
                                        let g = a.generation;
                                        if std::env::var("DECO_DOC_APP").is_ok_and(|n| n == name) {
                                            ui.scroll_to_rect(egui::Rect::from_min_size(ui.cursor().min, egui::vec2(1.0, 1.0)), Some(egui::Align::TOP));
                                        }
                                        let (size, panel, rect) = self.doc_web(ui, name, line, g, true, p);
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
                                own_click.push(block(ui, top));
                            }
                            if let Some((open_line, src)) = card {
                                // not closed yet (still being written): the code, as Markdown draws it
                                chunk.push_str(&format!("{open_line}\n{src}"));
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
                    // the doc's text, with the web's `.doc` padding around it (px-2 py-1)
                    let m = framed.response.rect;
                    let text = egui::Rect::from_min_max(m.min + vec2(8.0, 19.0), m.max - vec2(8.0, 8.0));
                    text_area = Some(text);
                });
                if let Some(t) = text_area {
                    let t = t.intersect(scrolled.inner_rect);
                    self.hits.insert("doc_text".into(), t);
                    self.doc_quote(ui.ctx(), t);
                }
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
                self.stamp_app(&name);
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
    /// In a message (`in_doc` false): the message's width, no height select (who posted it changes it by editing).
    fn doc_web(&mut self, ui: &mut egui::Ui, name: &str, line: &str, g: u64, in_doc: bool, p: &Palette) -> (Option<char>, bool, egui::Rect) {
        ui.add_space(if in_doc { 12.0 } else { 6.0 }); // my-3
        let x = if in_doc { ui.clip_rect().x_range() } else { ui.max_rect().x_range() }; // -mx-4: the doc's whole width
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
            if !in_doc {
                return;
            }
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
        ui.add_space(if in_doc { 12.0 } else { 6.0 });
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
            c.cover(apps::scroll_cover(ctx));
            if (a.rect, a.visible) != (rect, want) {
                c.place(v, rect, show, zoom);
                (a.rect, a.visible) = (rect, want);
            }
            return;
        }
        let Some((vis, html)) = take_when_shown(show, &mut a.html) else { return };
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

    /// A message's text around its app markers: an agent's as Markdown, a person's as they wrote it.
    fn message_text(&mut self, ui: &mut egui::Ui, text: &str, agent: bool, p: &Palette) {
        let text = text.trim_matches('\n');
        if text.trim().is_empty() {
        } else if agent {
            md::chat(ui, text, p);
        } else {
            md::person(ui, text, p);
        }
    }

    /// A message's `[[app:…]]` line (line `i` of message `id`), drawn as the doc draws it: a room app's native view
    /// or webview at the marker's height (P/M/G); a connection's app, a room app with no webview (Linux, a failure)
    /// or a second one of the same name: "▶ Abrir". Past the chat's newest LIVE_EMBEDS: "Carregar app" first.
    fn message_app(&mut self, ui: &mut egui::Ui, id: i64, i: usize, line: &str, p: &Palette) {
        let (Some((conn, name)), Some(room)) = (apps::marker(line), self.room_id.clone()) else { return };
        let tool = apps::split_ref(name).0;
        let abrir = |ui: &mut egui::Ui| {
            ui.add_space(4.0);
            let b = ui.add(ds::button::Button::new(format!("▶ Abrir {tool}")).variant(ds::button::Variant::Outline).size(ds::button::Size::Sm));
            ui.add_space(4.0);
            b.clicked()
        };
        // ponytail: no connection webview inline (the doc has none either): it opens in the Apps pane
        if !conn.eq_ignore_ascii_case("room") {
            self.hits.insert("message_app_open".into(), ui.cursor());
            if abrir(ui) {
                self.open_app_in(Some(conn.to_string()), name);
            }
            return;
        }
        let key = (room.clone(), id, i);
        if !self.live_embeds.contains(&(id, i)) && !self.loaded_embeds.contains(&key) {
            let mut load = false;
            Frame::new().fill(p.muted).corner_radius(radius::XL).inner_margin(Margin::same(12)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tool).font(semibold(14.0)).color(p.foreground));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let b = ui.add(ds::button::Button::new(i18n::tr("Carregar app")).variant(ds::button::Variant::Outline).size(ds::button::Size::Sm));
                        self.hits.insert("message_app_load".into(), b.rect);
                        load = b.clicked();
                    });
                });
            });
            if load {
                self.loaded_embeds.insert(key);
            }
            return;
        }
        match self.doc_apps.get_mut(name) {
            Some(DocApp::App(a)) => {
                ui.add_space(6.0);
                let calls = a.ui(ui, p);
                for c in calls {
                    self.tx.send(Cmd::Tool(c, Some(name.to_string()))).ok();
                }
                ui.add_space(6.0);
            }
            // ponytail: one webview per name (as the doc), so a second one on screen is a button
            Some(DocApp::Web(a, _)) if self.laid_out.insert(name.to_string()) => {
                let g = a.generation;
                let (_, panel, rect) = self.doc_web(ui, name, line, g, false, p);
                if panel {
                    self.open_app(name);
                }
                self.hits.insert("message_app".into(), rect);
                self.msg_webs.push((name.to_string(), g, rect, ui.clip_rect()));
            }
            Some(DocApp::Missing | DocApp::Web(..)) => {
                if abrir(ui) {
                    self.open_app(name);
                }
            }
            loading => {
                let idle = loading.is_none();
                let r = Frame::new().fill(p.muted).corner_radius(radius::XL).inner_margin(Margin::same(16)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.set_min_height(120.0);
                    ui.label(RichText::new(i18n::trf("Carregando {name}…", &[("name", tool)])).size(12.0).color(p.muted_fg));
                });
                // a message scrolled out of the chat fetches nothing (and builds no webview: place_doc_web) until seen
                if idle && ui.is_rect_visible(r.response.rect) {
                    self.stamp_app(name);
                    self.doc_apps.insert(name.to_string(), DocApp::Loading);
                    self.tx.send(Cmd::Spec { room, name: name.to_string(), key: Some(name.to_string()) }).ok();
                }
            }
        }
    }

    /// The webviews of the apps messages laid out this frame, over their rects (as the doc's, place_doc_web).
    fn place_msg_webs(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        for (name, g, rect, clip) in std::mem::take(&mut self.msg_webs) {
            self.app_bridge(ctx, g, rect);
            self.place_doc_web(ctx, frame, &name, rect, clip);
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
            .frame(Frame::new().fill(p.background))
            .show(ui, |ui| {
                let Some(a) = self.native.as_mut() else { return };
                Frame::new().inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&a.title).font(semibold(14.0)));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| close = ui.add(ds::button::Button::new(i18n::tr("Fechar")).variant(ds::button::Variant::Ghost).size(ds::button::Size::Sm)).clicked());
                    });
                });
                ds::separator::separator(ui);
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
            .frame(Frame::new().fill(p.background))
            .show(ui, |ui| {
                let mut close = false;
                Frame::new().inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let name = self.app.as_ref().map(|a| a.name.clone()).unwrap_or_default();
                        ui.label(RichText::new(name).font(semibold(14.0)));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            close = ui.add(ds::button::Button::new(i18n::tr("Fechar")).variant(ds::button::Variant::Ghost).size(ds::button::Size::Sm)).clicked();
                            // its full screen is the side panel column's ⤢ (column_header), and Esc
                            // the app's link, for someone in the room (beside the chat and in full screen)
                            let app = self.app.as_ref().map(|a| (a.generation, a.bridge.conn.clone(), a.name.clone()));
                            if let (Some((g, conn, tool)), Some(room)) = (app, self.room_id.clone()) {
                                let share = if conn.is_none() {
                                    self.live_files().and_then(|files| app_share::Target::for_open_app(&room, &self.me_email(), &tool, files))
                                } else {
                                    None
                                };
                                if let Some(target) = share {
                                    self.app_share_button(ui, &target, None);
                                    return;
                                }
                                // The existing internal link for MCP connection apps or an app without live file metadata.
                                // In full screen the app's webview draws over the foot's pill.
                                let (key, now) = (egui::Id::new("app_link_copied"), ui.input(|i| i.time));
                                let copied = ui.data(|d| d.get_temp::<(u64, f64)>(key)).is_some_and(|(of, at)| of == g && now - at < 1.5);
                                let (icon, tip) = if copied { (Icon::Check, "Link copiado") } else { (Icon::Link, "Copiar link do app") };
                                let r = icon_button(ui, icon, p, i18n::tr(tip));
                                self.hits.insert("app_link".into(), r.rect);
                                if r.clicked() && self.copy_app_link(&room, conn.as_deref(), &tool) {
                                    ui.data_mut(|d| d.insert_temp(key, (g, now)));
                                    ui.ctx().request_repaint_after(Duration::from_millis(1550));
                                }
                            }
                        });
                    });
                });
                ds::separator::separator(ui);
                // Esc leaves full screen: App::esc_expanded, at the frame's top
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
                if a.bridge.conn.as_deref().is_some_and(bridge::take_signin) {
                    a.signin = true;
                }
                if let Some(v) = &a.view {
                    let _ = v.set_visible(!covered && !a.signin); // an egui menu or modal over it stays on top
                }
                if a.signin {
                    // signed out of the app's server: one calm empty state with the way in (web AppFrame `signin`)
                    let (conn, name, sent) = (a.bridge.conn.clone().unwrap_or_default(), a.name.clone(), a.signin_sent);
                    let back = sent && ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(true))));
                    match self.app_signin(ui, &conn, p) {
                        _ if back => self.open_app_in(Some(conn), &name),
                        true => {
                            if let Some(room) = self.room_id.clone() {
                                let _ = open_url(&apps::signin_url(&jobs::origin(), &room, &conn));
                            }
                            if let Some(a) = self.app.as_mut() {
                                a.signin_sent = true;
                            }
                        }
                        false => {}
                    }
                    return;
                }
                if a.failed {
                    // web AppFrame's error: the line and "Tentar de novo"; "Fechar" stays in the header
                    let (conn, name) = (a.bridge.conn.clone(), a.name.clone());
                    let mut retry = false;
                    ui.vertical_centered(|ui| {
                        ui.add_space((ui.available_height() / 2.0 - 120.0).max(0.0));
                        let state = ds::empty_state::EmptyState::new(i18n::tr("Não deu para abrir o app.")).icon(Icon::CircleAlert).action(None, i18n::tr("Tentar de novo"));
                        if let Some(r) = state.show(ui, |_| {}) {
                            self.hits.insert("app_retry".into(), r.rect);
                            retry = r.clicked();
                        }
                    });
                    if retry {
                        self.open_app_in(conn, &name);
                    }
                    return;
                }
                match (&a.view, a.html.take()) {
                    (None, Some(html)) => match apps::open(frame, html, apps::bounds(rect, zoom), a.ipc.take().expect("one view per opening"), ui.ctx().clone()) {
                        Ok(v) => {
                            a.view = Some(v);
                            (a.rect, a.visible) = (rect, rect);
                            a.since = Instant::now();
                        }
                        Err(e) => {
                            eprintln!("error: app: {e}");
                            a.failed = true;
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
                match &self.room_id {
                    // a link to a room you never had: the web's access page (missing, invited, ask, asked)
                    Some(id) if self.no_access.as_ref() == Some(id) && !self.no_access_removed => {
                        let id = id.clone();
                        self.access_page(ui, &id, p);
                    }
                    Some(id) if self.no_access.as_ref() == Some(id) => match no_access_ui(ui, self.no_access_removed, p) {
                        Some(AccessAct::Retry) => {
                            self.tx.send(Cmd::Room(id.clone())).ok();
                        }
                        Some(AccessAct::Home) => self.home_route(),
                        Some(AccessAct::Browser) => {
                            let _ = open_url(&thread_menu::in_browser(&thread_menu::thread_link(&jobs::origin(), id, "")));
                        }
                        None => {}
                    },
                    Some(_) => skeleton::messages(ui.painter(), ui.max_rect(), &title, skeleton::ink(ui.ctx(), p), p),
                    None => {}
                }
            });
            return;
        };
        // a suggested thread's preview (the web's `pre:<n>`) is the main's while it stays open: another room or thread
        // closes it
        if self.suggestion.as_ref().is_some_and(|o| o.room != room.room_id || !matches!(self.view, View::Main)) {
            self.suggestion = None;
        }
        if self.suggestion_preview(ui, &room, p) {
            return;
        }
        let names = panels::names(&room);
        md::set_mentions(&room.members, &names, &self.me); // who an @tag in the messages below names
        // whom a mention link names, and whether its card's "Mandar mensagem" can open a DM
        let no_uids = HashMap::new();
        md::set_ids(room.live.as_ref().map_or(&no_uids, |l| &l.uids), self.live && !self.nav.busy);
        // whom a link to an agent (`/a/<id>`) names: the room's agents by id, as People reads them
        md::set_agents(self.nav.agents.as_ref().filter(|(r, _)| *r == room.room_id).map(|(_, v)| v));
        // what an agent's card says of it here (web agentLive): the same read, its acks, the thread of each acked line
        let acks: Vec<mention::AckSeen> = room
            .live
            .as_ref()
            .map(|l| l.acks.iter().map(|a| mention::AckSeen { email: a.email.clone(), name: a.name.clone().or_else(|| a.agent.clone()).unwrap_or_default(), status: a.status.clone(), msg_id: a.msg_id, note: a.note.clone(), ts: a.ts }).collect())
            .unwrap_or_default();
        // one pass over the messages, not one per ack (acks × messages every frame in a big room)
        let acked: HashSet<i64> = acks.iter().map(|a| a.msg_id).collect();
        let threads = room.messages.iter().filter(|m| acked.contains(&m.id)).map(|m| (m.id, m.epic_id.clone().unwrap_or_else(|| "main".into()))).collect();
        mention::set_room_agents(self.nav.agents.as_ref().filter(|(r, _)| *r == room.room_id).map(|(_, v)| v), &self.me_email(), acks, threads);
        md::set_epics(&room.room_id, room.epics.iter().map(|e| (e.id.clone(), e.title.clone()))); // `#e<id>` links
        // a link to one of the room's files is its chip with the file's name (web rich-text/links.ts `fileTarget`, over
        // roomFiles.ts `collectRoomFiles`: the room's list, then the messages'); read again when either changes
        let live_files = room.live.as_ref().filter(|l| l.connected).map(|l| l.files.as_slice()).unwrap_or(&[]);
        let key = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (&room.room_id, room.messages.len(), room.messages.last().map(|m| m.id), live_files.len()).hash(&mut h);
            h.finish() | 1
        };
        md::set_files(key, || {
            let (mut seen, shown) = (HashSet::new(), panels::room_files(&room));
            live_files
                .iter()
                .chain(shown.iter().rev())
                .filter_map(|f| Some((f["id"].as_str()?.to_string(), f["name"].as_str().unwrap_or("").to_string(), f["ts"].as_f64().unwrap_or(0.0) as i64)))
                .filter(|f| seen.insert(f.0.clone()))
                .collect()
        });
        // links to your rooms and this room's threads draw their chip at once (applinks.rs)
        applinks::set_local(
            ui.ctx(),
            self.rooms.iter().map(|r| (r.room_id.clone(), r.title.clone(), r.icon)),
            room.epics.iter().map(|e| {
                let owner = e.owner.as_ref().map(|o| names.get(o).cloned().unwrap_or_else(|| o.split('@').next().unwrap_or(o).to_string()));
                (room.room_id.clone(), e.id.clone(), e.title.clone(), owner)
            }),
        );
        let view_epic = match &self.view {
            View::Main => "main".to_string(),
            View::Epic(id) => id.clone(),
        };
        // a jump: its thread first, then older pages until the message is here (jump.rs, the web's go)
        let mut reveal = None;
        if self.jump.as_ref().is_some_and(|j| j.expired(Instant::now())) {
            // pages that never came, a room that never opened: it stops looking
            self.jump = None;
            self.notice = Some((i18n::tr("Essa mensagem não existe mais.").into(), Instant::now() + jump::NOTICE_MISSING));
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
                    let thread = view_epic.clone();
                    self.tx.send(Cmd::Older { thread, before }).ok();
                    if j.pages == 0 {
                        self.notice = Some((i18n::tr("Buscando a mensagem…").into(), Instant::now() + jump::NOTICE_SEARCHING));
                    }
                    self.jump.as_mut().expect("a jump").pages += 1;
                }
                jump::Step::Wait => {}
                jump::Step::Missing if coming => {}
                jump::Step::Missing => {
                    self.jump = None;
                    self.notice = Some((i18n::tr("Essa mensagem não existe mais.").into(), Instant::now() + jump::NOTICE_MISSING));
                }
            }
        }
        // your Claude's questions (asks.rs): the composer holds the open ones, a line says how the others ended
        let asks = asks::thread(&room, &view_epic, live_ui::now_ms());
        if let Some(line) = reveal.and_then(|id| asks.hidden.get(&id)) {
            reveal = *line; // your answer: its question's line; one that waits: it is under the list
            if line.is_none() {
                (self.jump, self.to_bottom) = (None, true);
            }
        }
        let msgs: Vec<&Message> = room.messages.iter().filter(|m| m.epic_id.as_deref().unwrap_or("main") == view_epic && !asks.hidden.contains_key(&m.id)).collect();
        // the list's new messages (unread.rs, web chat-viewport/controller.ts): the "N mensagens não lidas" line the
        // thread opens at, the ↓ and the @ over the composer. Yours: not your agent's (controller.ts `mine`).
        let me_mark = self.me_email();
        let marks = unread_marks(&room, &msgs, &me_mark);
        // the thread's live copy is here (or none comes: not reading live): the last chance to find the line
        let authoritative = !self.live || room.live.as_ref().is_some_and(|l| l.connected && l.thread == view_epic);
        self.unread.frame(&room.room_id, &view_epic, &marks, authoritative, self.jump.is_some() || reveal.is_some());
        // what the thread on screen read is the room's read point at its next open, until /api/me has it (#1537)
        if let Some((key, id)) = self.unread.read()
            && self.thread_reads.get(&key).is_none_or(|r| *r < id)
        {
            self.thread_reads.insert(key, id);
        }
        let unread_line = unread::line(&marks, self.unread.divider);
        let mention_ids: HashSet<i64> = self.unread.mentions(&marks).into_iter().collect();
        // a room's first moments (room_start.rs, web AgentBanners): the start card over the chat, the welcome dialog;
        // the welcome's end (landing.rs): "Sua sala está pronta"
        // archived for everyone (room_archived.rs, web RoomScene): who and when on top, with Restaurar
        self.archived_banner(ui, p);
        // a room you made a moment ago with no icon (room_icon.rs, web RoomIconHint): "Dê uma cara pra esta sala"
        self.room_icon_hint(ui, &room.room_id, view_epic == "main", p);
        self.room_start_card(ui, &room, view_epic == "main", p);
        self.room_welcome(ui.ctx(), &room, p);
        self.landing_dialog(ui.ctx(), &room, p);
        let files = thread_files::list(&room, &view_epic);
        if !files.is_empty() {
            let strip = Frame::new().fill(p.background).inner_margin(Margin::symmetric(16, 0));
            let open = egui::Panel::top("thread_files").frame(strip).show_separator_line(false).resizable(false).show(ui, |ui| thread_files::show(ui, &files, p, &mut self.hits)).inner;
            if let Some(f) = open {
                if files::kind(&f) == files::Kind::Beside { self.view_file(&f, false) } else { self.open_viewer(&f) }
            }
        }
        // The list's ScrollArea spans the whole panel, its 24 px gutters a content margin, so the wheel scrolls it over
        // the gutters too and its bar sits at the panel's edge; the rows keep their place and width.
        egui::CentralPanel::default()
            .frame(Frame::new().fill(p.background))
            .show(ui, |ui| {
                self.hits.insert("messages".into(), ui.max_rect().shrink2(vec2(CHAT_GUTTER, 0.0)));
                let anchor_key = (room.room_id.clone(), view_epic.clone());
                let mut anchor_seen = None;
                let mut older_near = false;
                let mut first: Option<(i64, f32)> = None;
                // each row's top and day, and the day dividers' boxes, for the floating day pill
                let mut day_rows: Vec<(f32, chrono::NaiveDate)> = Vec::new();
                let mut dividers: Vec<egui::Rect> = Vec::new();
                // a jump that found its message keeps it in the middle while the list settles; a scroll of yours ends it
                let list = ui.max_rect();
                let yours = ui.input(|i| {
                    i.smooth_scroll_delta.y != 0.0
                        || i.events.iter().any(|e| matches!(e, egui::Event::MouseWheel { .. }))
                        || (i.pointer.primary_down() && i.pointer.interact_pos().is_some_and(|q| list.contains(q)))
                });
                if yours || self.to_bottom || self.landing.as_ref().is_some_and(|l| !l.holds(&anchor_key, Instant::now())) {
                    self.landing = None;
                }
                if yours {
                    // your scroll before the unread line landed: the list doesn't fight you (controller.ts)
                    (self.unread.to_divider, self.unread.landed) = (false, None);
                }
                // the ↓'s glide (unread.rs, web controller.ts `glide`): its offset this frame, aimed at the end as it is
                // now; your scroll, a jump or another way to the end takes over
                if yours || reveal.is_some() || self.to_bottom {
                    self.unread.stop_glide();
                }
                let glide = self.unread.glide_step(Instant::now());
                if let Some((_, last)) = glide {
                    // its last frame: at the newest message, and the list sticks there again (controller.ts `bottom`)
                    self.to_bottom |= last;
                    ui.ctx().request_repaint();
                }
                let landing = self.landing.as_ref().map(|l| l.id).filter(|_| reveal.is_none());
                let to_line = self.unread.to_divider || self.unread.settling(Instant::now());
                let jumping = reveal.is_some() || landing.is_some() || self.to_bottom || to_line || glide.is_some();
                let mut revealed = false;
                // the unread line put on screen this pass; the mentions of you whose rows showed
                let mut divided = false;
                let mut line_drawn = false;
                let mut shown_mentions: Vec<i64> = Vec::new();
                let mut area = egui::ScrollArea::vertical()
                    .id_salt("messages")
                    .auto_shrink(false)
                    .stick_to_bottom(true)
                    .content_margin(Margin::symmetric(CHAT_GUTTER as i8, 0));
                let left = std::mem::take(&mut self.wheel_left);
                if let Some(y) = self.msg_offset.take() {
                    area = area.vertical_scroll_offset(y);
                }
                if let Some((y, _)) = glide {
                    area = area.vertical_scroll_offset(y);
                }
                let out = area
                    .show(ui, |ui| {
                        // what the rows paint (a jump's flash spans it) stays between the gutters, as before
                        ui.shrink_clip_rect(ui.clip_rect().shrink2(vec2(CHAT_GUTTER, 0.0)));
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
                        // the rows the chat draws (notices folded, @vibe's routine lines hidden in them): what the origin
                        // card counts, what a jump lands on, where footers go
                        let day_of = |m: &Message| dayline::day_in(&m.at, &Local);
                        let rows = notices::fold(&msgs, |a, b| day_of(a) == day_of(b), notices::standalone(&room), |m| asks.line(m));
                        // the chat's newest app markers (they load live): worked out again only when the room changes
                        self.live_embeds = room_memo::get(&mut self.embeds_memo, &room, view_epic.clone(), || {
                            let marked: Vec<(i64, Vec<usize>)> = msgs.iter().filter(|m| !m.deleted && m.text.contains("[[app:")).map(|m| (m.id, apps::marker_lines(&display_text(&m.text)))).collect();
                            apps::live_embeds(marked.iter().map(|(id, l)| (*id, l.as_slice())))
                        })
                        .clone();
                        // your unsent messages at the end of the thread (outbox.rs, web withOutbox), until the room's copy
                        let unsent = self.unsent_rows(&room, &view_epic);
                        // which rows mention you or wait on you, until you answer (rows.rs)
                        let sending = unsent.iter().any(|(_, i)| i.status == outbox::Status::Sending);
                        let reader = rows::Reader::new(&room, &view_epic, &self.me_email(), &self.waits, sending, self.acts.reacting_in(&room.room_id));
                        if let Some(e) = self.current_epic() {
                            let live_origins = room.live.iter().flat_map(|l| l.origins.iter());
                            let origin = e.from_message_id.and_then(|id| room.messages.iter().chain(live_origins).find(|m| m.id == id));
                            if let Some(o) = origin.cloned() {
                                // its replies, all of them but @vibe's routine lines (hidden in the notices they fold under)
                                let replies = rows.iter().map(|r| r.group.len()).sum();
                                self.thread_origin(ui, &room, &o, reader.origin(&o), replies, row_w, p);
                            }
                        }
                        if rows.is_empty() && unsent.is_empty() && (room.live.is_none() || live_ui::workers(&room, &view_epic).is_empty()) {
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
                        // worked out again when the room changes, or a second later (an agent's "doing" goes stale)
                        let sec = live_ui::now_ms() / 1000;
                        let mut footers = room_memo::get(&mut self.footers_memo, &room, (view_epic.clone(), sec), || live_ui::footers(&room, &view_epic)).clone();
                        // "Pedir de novo" on its way waits; an agent of yours that is off here gets "Ligar <agent>"
                        let agents = self.nav.agents.as_ref().filter(|(r, _)| *r == room.room_id).map(|(_, v)| v);
                        live_ui::mark_resume(
                            &mut footers,
                            |id| self.answers.values().any(|(r, c)| *r == room.room_id && c["reply_to"].as_i64() == Some(id)),
                            |ack| agents.and_then(|v| agents::own_row(v, &me, ack)).is_some_and(|(_, _, on)| !on),
                        );
                        let works = room_memo::get(&mut self.works_memo, &room, sec, || live_ui::works(&room, live_ui::now_ms())).clone();
                        // a jump's message: the row that holds it (a hidden notice's is the row it sits under)
                        let target = reveal.and_then(|id| rows.iter().position(|r| r.holds(id)));
                        // the rows that pop in (arrive.rs): yours by client_id, so the room's copy goes on from the unsent row
                        let row_key = |m: &Message| match &m.client_id {
                            Some(c) if !m.by_agent && person(&m.from).1 == me => format!("c:{c}"),
                            _ => format!("m:{}", m.id),
                        };
                        let keys: Vec<String> = rows.iter().map(|r| row_key(r.m())).chain(unsent.iter().map(|(m, _)| row_key(m))).collect();
                        let newest = rows.iter().map(|r| r.group[0].id).max().unwrap_or(0) as f64;
                        let ids = rows.iter().map(|r| r.group[0].id as f64).chain(unsent.iter().map(|_| newest + 0.5));
                        let seen: Vec<arrive::Seen> = keys.iter().zip(ids).map(|(k, id)| arrive::Seen { key: k, id }).collect();
                        let now = Instant::now();
                        let live_now = room.live.as_ref().is_some_and(|l| l.connected);
                        self.arrivals.see(&format!("{}:{view_epic}", room.room_id), &seen, live_now, !ds::motion::reduce_motion(), now);
                        let scope = format!("{}:{view_epic}", room.room_id);
                        if self.row_heights.0 != scope {
                            self.row_heights = (scope, HashMap::new());
                        }
                        // rows more than a screen away from the visible part are only their space
                        let near = ui.clip_rect().expand2(vec2(0.0, view_h)).y_range();
                        let mut prev: Option<&Message> = None;
                        let mut skip_to = 0;
                        for (i, row) in rows.iter().enumerate() {
                            if i < skip_to {
                                continue;
                            }
                            let m = row.m();
                            // approved permissions of one agent in a row are one line too (web AskRun)
                            let approved = |r: &notices::Row| !r.system && asks.done.get(&r.m().id).is_some_and(asks::Done::approval) && day_of(r.m()) == day_of(m) && r.m().from == m.from && r.m().via == m.via;
                            let approvals = rows[i..].iter().take_while(|r| approved(r)).count();
                            // the rows this one stands for: an approvals run's all, else its own
                            let span = if approvals > 1 { &rows[i..i + approvals] } else { &rows[i..=i] };
                            let holds = |id: i64| span.iter().any(|r| r.holds(id));
                            let day = day_of(row.group[0]);
                            let new_day = prev.is_none_or(|pm| day_of(pm) != day);
                            // "N mensagens não lidas" over the row holding the first unread message (Chat.svelte
                            // `unreadAt`, UnreadDivider.svelte), above its day's line
                            if let Some(l) = unread_line.filter(|l| !line_drawn && span.iter().any(|r| r.group.iter().any(|x| x.id >= l.id))) {
                                line_drawn = true;
                                let r = unread_divider(ui, &unread::line_label(l.count), p);
                                if to_line && reveal.is_none() && landing.is_none() {
                                    // the thread opens with the line near the top (controller.ts UNREAD_TOP), at once
                                    let at = Rect::from_min_size(pos2(r.left(), r.top() - unread::UNREAD_TOP), vec2(r.width(), 1.0));
                                    ui.scroll_to_rect_animation(at, Some(Align::TOP), egui::style::ScrollAnimation::none());
                                    if self.unread.to_divider {
                                        (self.to_bottom, self.msg_at_bottom, divided) = (false, false, true);
                                    }
                                }
                            }
                            if let (true, Some(d)) = (new_day, day) {
                                dividers.push(day_divider(ui, &dayline::divider_label(d, today, i18n::english()), p));
                            }
                            // the row's footer: its newest message's that has one (a folded run's, a hidden notice's)
                            let foot = match (row.newest_first().into_iter().find_map(|x| footers.get(&x.id)), &room.live) {
                                (Some(f), Some(live)) => Foot::Live(f, live),
                                // Your agent read the room: its face on the last message it saw (not under live)
                                _ if seen_at.is_some_and(|id| row.holds(id)) && !me.is_empty() && room.live.is_none() => Foot::Seen(&me),
                                _ => Foot::None,
                            };
                            let top = ui.cursor().top();
                            if let Some(d) = day {
                                day_rows.push((top, d));
                            }
                            if self.anchor.as_ref().is_some_and(|a| span.iter().any(|r| r.m().id == a.id)) {
                                anchor_seen = Some(top - start);
                            }
                            if prev.is_none() {
                                first = Some((m.id, top - start));
                            }
                            let row_kind = if row.system { RowKind::System } else if asks.done.contains_key(&m.id) { RowKind::Ask } else if m.tag.as_deref() == Some("call") { RowKind::Call } else if notices::is_presence(m) { RowKind::Presence } else if notices::kind(m) != notices::Kind::Regular { RowKind::Notice } else { RowKind::Message };
                            // right under another small centred line, none of the 12 px above one
                            let after_small = prev.is_some_and(|pm| notices::is_presence(pm) || notices::is_system(pm) || asks.done.contains_key(&pm.id));
                            // under a call's line or a notice: where a jump's highlight goes
                            let row_bg = ui.painter().add(egui::Shape::Noop);
                            let key = &keys[i];
                            // yours, back from the room: its fade from "sending" ends here (the same tween as the unsent row's)
                            let fade = if key.starts_with("c:") { ds::motion::tween(ui.ctx(), egui::Id::new(("outgoing", key)), 1.0, arrive::FADE_SECS, ds::motion::EASE_TW) } else { 1.0 };
                            let (t, full) = (self.arrivals.progress(key, now), self.arrivals.height(key));
                            let busy = t.is_some() || target.is_some_and(|t| (i..i + span.len()).contains(&t)) || landing.is_some_and(&holds) || self.flash.is_some_and(|f| holds(f.id)) || span.iter().any(|r| self.editing(r.m().id));
                            if let Some(&(w, h)) = self.row_heights.1.get(key).filter(|_| !busy)
                                && w == row_w
                                && !near.intersects(egui::Rangef::new(top, top + h))
                            {
                                ui.add_space(h);
                                skip_to = i + span.len();
                                prev = Some(span[span.len() - 1].m());
                                continue;
                            }
                            let ((), h) = arrive::row(ui, t, full, |ui| {
                                ui.scope(|ui| {
                                    ui.multiply_opacity(fade);
                                    if row_kind == RowKind::Call {
                                        // a call's line (web CallLine.svelte): mt-3
                                        ui.add_space(12.0);
                                        self.call_row(ui, &room, m, row_w, p);
                                        self.row_foot(ui, m.id, foot, Under::Media, row_w, p);
                                    } else if row_kind == RowKind::Ask {
                                        let run: Vec<&asks::Done> = span.iter().filter_map(|r| asks.done.get(&r.m().id)).collect();
                                        self.ask_line(ui, m.id, &run, if new_day { ds::sp(3.0) } else { ds::sp(2.0) }, row_w, p);
                                        self.row_foot(ui, m.id, foot, Under::Text, row_w, p);
                                    } else if row_kind == RowKind::Presence {
                                        // where a message moved to (web `data-presence-line`)
                                        if !m.text.is_empty() {
                                            ui.add_space(small_above(new_day, after_small));
                                            if system_line::moved(ui, m, row_w, p, &mut self.hits) {
                                                self.jump_to(m.reply_to.unwrap_or_default(), None);
                                            }
                                        }
                                    } else if row_kind == RowKind::System {
                                        // who joined, whose agent listens, reminders, deploys, your Claude's answered questions
                                        // (web SystemLine.svelte)
                                        ui.add_space(small_above(new_day, after_small));
                                        let ids: Vec<i64> = row.group.iter().map(|m| m.id).collect();
                                        let line = system_line::Row { lines: &row.group, footer: live_ui::system_footer(&ids, &footers), works: &works, live: room.live.as_ref(), asks: &asks.done };
                                        system_line::show(ui, &line, row_w, p, &mut self.hits);
                                        if row.group.len() == 1 {
                                            // a line alone may have started a thread: its card under it
                                            Frame::new().inner_margin(Margin::symmetric(12, 0)).show(ui, |ui| self.thread_cards(ui, &room, m.id, p));
                                        }
                                    } else if row_kind == RowKind::Notice {
                                        // a reminder, an issue or a deploy: one small line (web Message.svelte `compact`)
                                        ui.add_space(if new_day { ds::sp(3.0) } else { 0.0 });
                                        let lit = reader.lit(&room, m);
                                        self.forward_shift(ui, m, row_w, |a, ui, w| {
                                            a.notice_row(ui, &room, row, notices::kind(m), lit, w, p);
                                            a.row_foot(ui, m.id, foot, Under::Text, w, p);
                                        });
                                    } else {
                                        // a call's line, a presence line or a notice ends a run: the next message starts a
                                        // group (web: only a regular message continues one)
                                        let run = prev.is_some_and(|pm| continues(pm, m) && !asks.done.contains_key(&pm.id) && pm.tag.as_deref() != Some("call") && !notices::is_presence(pm) && notices::kind(pm) == notices::Kind::Regular);
                                        let lead = lead_of(new_day, run);
                                        self.forward_row(ui, &room, m, lead, foot, reader.lit(&room, m), row_w, p);
                                    }
                                })
                                .inner
                            });
                            self.arrivals.set_height(key, h);
                            self.row_heights.1.insert(key.clone(), (row_w, h));
                            // a mention of you on screen is seen: the @ stops counting it (controller.ts passMentions)
                            let clip = ui.clip_rect();
                            if !mention_ids.is_empty() && top >= clip.top() && top < clip.bottom() - unread::SEEN_SLACK {
                                shown_mentions.extend(span.iter().flat_map(|r| r.group.iter().map(|x| x.id)).filter(|id| mention_ids.contains(id)));
                            }
                            // the jump's highlight on the row holding its message, when message_row doesn't draw it (a
                            // call's line, a notice, a hidden notice folded under this row)
                            if let Some(f) = self.flash.filter(|f| holds(f.id) && (row_kind != RowKind::Message || f.id != m.id)) {
                                self.row_flash(ui, row_bg, f.id, top);
                            }
                            let r = egui::Rect::from_min_max(pos2(ui.max_rect().left(), top), pos2(ui.max_rect().right(), ui.cursor().top()));
                            if target.is_some_and(|t| (i..i + span.len()).contains(&t)) {
                                // the middle of the chat (surface.ts reveal); the jump ends, and the highlight starts,
                                // once a pass that scrolled is shown (a discarded pass drops its scroll)
                                self.to_bottom = false;
                                self.msg_at_bottom = false; // a jump to a message: the list stays there
                                // the edit box (↑ from the composer): the whole row with its "esc / enter" line, the
                                // nearest scroll (the web's block "nearest"); anything else centred
                                ui.scroll_to_rect(r, if self.editing(m.id) { None } else { Some(egui::Align::Center) });
                                revealed = true;
                            } else if landing.is_some_and(&holds) {
                                // settling: aimed at the middle again from where the row is this frame (a scroll still
                                // under way goes on to the new place; one that arrived moves only if the row did)
                                ui.scroll_to_rect(r, if self.editing(m.id) { None } else { Some(egui::Align::Center) });
                            }
                            skip_to = i + span.len();
                            prev = Some(span[span.len() - 1].m());
                        }
                        for (j, (m, item)) in unsent.iter().enumerate() {
                            let key = &keys[rows.len() + j];
                            // the day's line before the first one of today, as the room's copy will have it
                            let day = day_of(m);
                            let new_day = prev.is_none_or(|pm| day_of(pm) != day);
                            if let (true, Some(d)) = (new_day, day) {
                                day_rows.push((ui.cursor().top(), d));
                                dividers.push(day_divider(ui, &dayline::divider_label(d, today, i18n::english()), p));
                            }
                            let lead = lead_of(new_day, prev.is_some_and(|pm| continues(pm, m) && !notices::is_system(pm)));
                            // Message.svelte: the row at 55 % while it goes (200 ms to and from), a failed one whole
                            let target = if item.status == outbox::Status::Sending { arrive::SENDING_OPACITY } else { 1.0 };
                            let fade = ds::motion::tween(ui.ctx(), egui::Id::new(("outgoing", key)), target, arrive::FADE_SECS, ds::motion::EASE_TW);
                            let (t, full) = (self.arrivals.progress(key, now), self.arrivals.height(key));
                            let (_, h) = arrive::row(ui, t, full, |ui| {
                                ui.scope(|ui| {
                                    ui.multiply_opacity(fade);
                                    self.message_row(ui, &room, m, lead, Foot::None, rows::Lit::No, row_w, false, p);
                                });
                                self.unsent_status(ui, item, row_w, p);
                            });
                            self.arrivals.set_height(key, h);
                            prev = Some(m);
                        }
                        let mut go_epic = None;
                        if room.live.is_some() {
                            let w = live_ui::workers(&room, &view_epic);
                            if !w.is_empty() {
                                // the thread's tasks (main: the room's own, state roomTasks): the one in doing
                                let tasks = match room.epics.iter().find(|e| e.id == view_epic) {
                                    Some(e) => e.tasks.as_slice(),
                                    None if view_epic == "main" => room.live.as_ref().map_or(&[][..], |l| l.room_tasks.as_slice()),
                                    None => &[],
                                };
                                go_epic = working_banner(ui, &w, live_ui::doing_task(tasks), row_w, p, &mut self.hits);
                                ui.ctx().request_repaint_after(Duration::from_secs(30));
                            }
                        } else if let Some(e) = self.current_epic() {
                            // The web's fallback when no ack says who works (chat/model.ts threadWorkers): the thread's
                            // last agent message, under 3 minutes old.
                            let last = msgs.iter().rev().find(|m| m.by_agent);
                            let age = last.and_then(|m| local_time(&m.at)).map(|t| (Local::now() - t).num_seconds());
                            if let (true, Some(m), Some(age @ 0..180)) = (e.status != "done", last, age) {
                                let via = m.from_agent.clone().unwrap_or_default();
                                let (name, email) = person(&m.from);
                                let label = mention::agent_of_person(agent_base(&via), &email, &name);
                                let doing = live_ui::doing_task(&e.tasks).map(|(t, k, n)| (t.clone(), k, n));
                                working_banner(ui, &[live_ui::Worker { kind: via, label, email, epic: None }], doing.as_ref().map(|(t, k, n)| (t, *k, *n)), row_w, p, &mut self.hits);
                                ui.ctx().request_repaint_after(Duration::from_secs((180 - age) as u64));
                            }
                        }
                        if self.current_epic().is_some_and(|e| e.done) {
                            // the thread's end (web Chat.svelte `data-chat-end`)
                            // a broadcast's names its recipient (web broadcastDoneLine), not the agent
                            let who = self.current_epic().and_then(|e| broadcast::done_line(e, i18n::english())).unwrap_or_else(|| i18n::tr("Agent fez").into());
                            let r = end_card(ui, &format!("✓ {who}"), Some(i18n::tr("Escreva aqui pra continuar: ele reabre.")), 16.0, 0.0, row_w, p);
                            self.hits.insert("chat_end".into(), r);
                        }
                        if let Some((status, prod)) =
                            live_ui::production(&room, &view_epic).filter(|(_, prod)| live_ui::prod_card_shown(&view_epic, prod, &self.prod_dismissed))
                        {
                            // its deploy (web Chat.svelte `data-chat-production`)
                            let (title, note) = match status {
                                live_ui::ProdStatus::Changes => (
                                    format!("🚀↻ {}", i18n::tr("Uma versão está no ar · correções em andamento")),
                                    Some(i18n::tr("Você pediu mudanças depois desse deploy; a próxima versão ainda não subiu.").to_string()),
                                ),
                                live_ui::ProdStatus::Verified => (format!("✓✓ {}", i18n::tr("Verificado em prod")), prod.note.clone().filter(|n| !n.is_empty())),
                                live_ui::ProdStatus::Live => (format!("🚀 {}", i18n::tr("No ar")), Some(i18n::tr("Falta o agent verificar em prod.").to_string())),
                            };
                            let r = end_card(ui, &title, note.as_deref(), 12.0, 28.0, row_w, p);
                            self.hits.insert("chat_production".into(), r);
                            // its × (web `data-chat-production-dismiss`): this deploy's card goes, on this device
                            let x = Rect::from_min_size(pos2(r.right() - 8.0 - 28.0, r.top() + 8.0), Vec2::splat(28.0));
                            let dismiss = ds::button::Button::icon(Icon::X, i18n::tr("Dispensar")).color(p.muted_fg).hover(p.accent, p.foreground);
                            if ui.put(x, dismiss).clicked() {
                                live_ui::dismiss_prod(&mut self.prod_dismissed, &view_epic, prod);
                            }
                            self.hits.insert("chat_production_dismiss".into(), x);
                        }
                        if let Some(id) = go_epic {
                            self.go(View::Epic(id));
                        }
                        ui.add_space(ds::sp(6.0)); // the timeline's pb-6
                        let content_h = ui.cursor().top() - content_top;
                        if (content_h - self.msg_content_h).abs() > 0.5 {
                            // the pad above was last frame's guess: lay out again before anything is shown
                            self.msg_content_h = content_h;
                            ui.ctx().request_discard("messages: the conversation's height changed");
                            // a discard past egui's pass limit is dropped: the next frame settles it then
                            ui.ctx().request_repaint();
                        }
                        // a room just opened (or a thread from the rail): the newest messages, as the web's
                        // (not in a pass about to be discarded: its scroll request goes with it)
                        if self.to_bottom && !msgs.is_empty() && !ui.ctx().will_discard() {
                            // at once with reduced motion (the ↓ too: surface.ts `end`)
                            let still = ds::motion::reduce_motion();
                            let animation = if still { egui::style::ScrollAnimation::none() } else { ui.style().scroll_animation };
                            ui.scroll_to_cursor_animation(Some(egui::Align::BOTTOM), animation);
                            self.to_bottom = false;
                        }
                        take_wheel_left(ui, left);
                    });
                // the home's item's room is its own view in the worker (live.rs `work`), the open room's another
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
                    self.anchor = Some(jump::Anchor { key: anchor_key.clone(), id, y });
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
                // the floating day pill (dayline.rs): shown by the person's own scroll (not a room opening at its foot, a
                // jump, or a new line keeping the list at its end), gone 5 s after it stops
                let now = Instant::now();
                let animate = !ds::motion::reduce_motion();
                let theirs = ui.input(|i| i.smooth_scroll_delta.y != 0.0 || i.events.iter().any(|e| matches!(e, egui::Event::MouseWheel { .. })) || (i.pointer.primary_down() && i.pointer.interact_pos().is_some_and(|q| out.inner_rect.contains(q))));
                let scrolled_by_you = theirs && (out.state.offset.y - self.msg_scroll).abs() > 0.5 && !jumping && !fresh;
                if fresh {
                    self.day_pill = Default::default();
                } else if scrolled_by_you {
                    self.day_pill.scrolled(now, animate);
                }
                self.msg_scroll = out.state.offset.y;
                let view = out.inner_rect.shrink2(vec2(CHAT_GUTTER, 0.0));
                let overflows = out.content_size.y > out.inner_rect.height() + 1.0;
                if overflows && let Some(d) = dayline::top_day(&day_rows, view.top() + dayline::TOP + dayline::H / 2.0) {
                    let label = dayline::pill_label(d, Local::now().date_naive(), i18n::english());
                    // a day divider under the pill already says it: no pill over it
                    let band = egui::Rect::from_x_y_ranges(view.x_range(), view.top()..=view.top() + dayline::TOP * 2.0 + dayline::H);
                    let under = dividers.iter().any(|r| r.intersects(band));
                    let alpha = if under { 0.0 } else { self.day_pill.opacity(now, animate) };
                    dayline::paint(&ui.painter().with_clip_rect(out.inner_rect), view, &label, alpha, ds::is_dark(ui.ctx()), ds::colors(ui.ctx()), p);
                }
                if let Some(after) = self.day_pill.next_frame(now, animate) {
                    ui.ctx().request_repaint_after(after);
                }
                if !ui.ctx().will_discard() {
                    if divided {
                        // landed: it settles there for a moment, and you are away from the newest message
                        (self.unread.to_divider, self.unread.landed) = (false, Some(Instant::now()));
                        self.unread.unpin();
                    }
                    if !jumping {
                        self.unread.passed.extend(shown_mentions);
                    }
                }
                if revealed && !ui.ctx().will_discard() {
                    let now = Instant::now();
                    // the edit box (↑ from the composer) is scrolled to, not lit
                    let lit = reveal.filter(|id| !self.editing(*id));
                    self.flash = lit.map(|id| jump::Flash::start(self.flash.as_ref(), id, now, ds::motion::reduce_motion())).or(self.flash);
                    self.landing = reveal.map(|id| jump::Landing::new(id, anchor_key.clone(), now));
                    self.jump = None;
                }
                // stick_to_bottom follows content that grows, not a viewport that shrinks (the doc pane and the composer
                // taking their place after the first frame) nor a discarded pass (egui keeps its scroll state): a list
                // that was at its newest line and isn't now, with no scroll or jump of the person's, goes back there
                // within AT_BOTTOM (80 px) of it counts as there, the ↓'s rule (web controller.ts `atBottom`)
                let at_end = out.state.offset.y >= out.content_size.y - out.inner_rect.height() - unread::AT_BOTTOM;
                let gap = (out.content_size.y - out.inner_rect.height() - out.state.offset.y).max(0.0);
                self.unread.measure(out.state.offset.y, out.content_size.y - out.inner_rect.height(), out.inner_rect.height());
                if revealed {
                    self.unread.unpin(); // a jump: away from the newest message
                }
                if !self.to_bottom {
                    self.unread.scrolled(gap, out.inner_rect.height(), scrolled_by_you);
                }
                if divided || self.unread.settling(Instant::now()) {
                    // the line's landing: the list stays there (it doesn't go back to the newest line)
                    self.msg_at_bottom = at_end;
                    ui.ctx().request_repaint();
                } else if revealed || self.landing.is_some() || self.unread.gliding() {
                    // a jump's scroll animates from the newest line over the next frames: this frame's offset is still
                    // the old one, and "it was at the end and isn't now" would send the list back down mid-way
                    self.msg_at_bottom = false;
                    if self.landing.is_some() {
                        ui.ctx().request_repaint(); // the settle runs on frames, even with nothing else moving
                    }
                } else if self.msg_at_bottom && !at_end && !theirs {
                    self.to_bottom = true;
                    ui.ctx().request_repaint();
                } else {
                    self.msg_at_bottom = at_end;
                }
                self.below_buttons(ui, out.inner_rect, &marks, p);
            });
    }

    /// The round buttons over the composer (web JumpToLatest.svelte): ↓ while you are away from the newest message,
    /// with the count of messages that came below since you left it; @ over it while a mention of you is unread.
    fn below_buttons(&mut self, ui: &mut egui::Ui, list: Rect, marks: &[unread::Mark], p: &Palette) {
        let (show, count) = self.unread.below(marks);
        let mentions = self.unread.mentions(marks);
        let d = 40.0;
        let mut at = Rect::from_min_size(pos2(list.right() - CHAT_GUTTER - d, list.bottom() - 12.0 - d), Vec2::splat(d));
        if show {
            let label = unread::below_label(count);
            let badge = (count > 0).then(|| unread::badge(count));
            if round_button(ui, at, "chat_latest", Ok(Icon::ArrowDown), &label, badge, p).clicked() {
                // to the newest message, and the list follows it again (controller.ts latest): it glides there, at
                // once with reduced motion (surface.ts `end`)
                (self.jump, self.landing) = (None, None);
                if ds::motion::reduce_motion() {
                    self.to_bottom = true;
                    self.unread.latest();
                } else {
                    self.unread.glide(Instant::now());
                }
                ui.ctx().request_repaint();
            }
            self.hits.insert("chat_latest".into(), at);
            at = at.translate(vec2(0.0, -(d + 8.0)));
        }
        if let Some(&next) = mentions.first() {
            if round_button(ui, at, "chat_mention_next", Err("@"), &unread::mention_label(mentions.len()), None, p).clicked() {
                // the next (oldest) one, centred and lit (jump.rs); it is passed
                self.unread.passed.insert(next);
                self.jump_to(next, None);
            }
            self.hits.insert("chat_mention_next".into(), at);
        }
    }

    /// A call's line (web chat/CallLine.svelte): a 32 px phone disc (green; muted when missed), then the sentence in
    /// 14 px muted with the name in medium foreground, " · Call de N min" when it ended, and the time at 12. px-3 py-1,
    /// gap-3. No "Entrar na call" here: the desktop has no call stage (a line that doesn't parse is its plain text).
    fn call_row(&mut self, ui: &mut egui::Ui, room: &Room, m: &Message, row_w: f32, p: &Palette) {
        let Some(line) = notices::call_line(m.text.trim()) else {
            Frame::new().inner_margin(Margin::symmetric(12, 0)).show(ui, |ui| {
                ui.set_width(row_w - 24.0);
                ui.label(RichText::new(&m.text).size(14.0).color(p.muted_fg));
            });
            return;
        };
        let (author_name, author) = person(&m.from);
        // a DM's call ringing you: its line is the ringing block, Atender and Recusar (call_ui.rs)
        if line == notices::CallLine::On && self.ring_row(ui, &room.room_id, &author, row_w, p) {
            return;
        }
        let me = self.me_email();
        let live = room.live.as_ref();
        let first = |email: &str, fallback: &str| {
            let full = live.map(|l| l.name(email)).filter(|n| !n.is_empty()).unwrap_or_else(|| fallback.to_string());
            full.split_whitespace().next().unwrap_or(&full).to_string()
        };
        let mark = "\u{0}";
        let (text, name) = match line {
            // a DM's call nobody answered (the only "missed" the server writes): who didn't, or that you missed it
            notices::CallLine::Missed => match self.dm_peer() {
                Some(other) if author == me => (i18n::trf("{name} não atendeu.", &[("name", mark)]), first(&other, other.split('@').next().unwrap_or(""))),
                Some(_) => (i18n::trf("Você perdeu uma call de {name}.", &[("name", mark)]), first(&author, &author_name)),
                // a room's: no one person to name
                None => (format!("{mark}{}", i18n::tr("Call não atendida.")), String::new()),
            },
            _ => (
                i18n::trf("{name} iniciou uma call.", &[("name", mark)]),
                if author == me { i18n::tr("Você").to_string() } else { first(&author, &author_name) },
            ),
        };
        let (before, after) = text.split_once(mark).unwrap_or((text.as_str(), ""));
        let hhmm = local_time(&m.at).map(|t| t.format("%H:%M").to_string()).unwrap_or_default();
        let missed = line == notices::CallLine::Missed;
        // CallLine.svelte: while the call is on and you are not in it, "Entrar na call" at the line's end
        let join = (line == notices::CallLine::On && self.call_line_join(&room.room_id)).then(|| ds::button::Button::new(i18n::tr("Entrar na call")).variant(ds::button::Variant::Success).size(ds::button::Size::Sm).leading(icons::Icon::CallPhone).glyph(14.0));
        let mut joined = false;
        Frame::new().inner_margin(Margin::symmetric(12, 4)).show(ui, |ui| {
            ui.set_width(row_w - 24.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let (disc, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                let (bg, fg) = if missed { (p.muted, p.muted_fg) } else { (ds::colors(ui.ctx()).success, ds::colors(ui.ctx()).success_foreground) };
                ui.painter().circle_filled(disc.center(), 16.0, bg);
                icons::paint(ui.painter(), disc, icons::Icon::Phone, 14.0, fg);
                let mut job = egui::text::LayoutJob::default();
                let plain = egui::TextFormat::simple(FontId::proportional(14.0), p.muted_fg);
                job.append(before, 0.0, plain.clone());
                job.append(&name, 0.0, egui::TextFormat::simple(semibold(14.0), p.foreground));
                job.append(after, 0.0, plain.clone());
                if let notices::CallLine::Ended(n) = line {
                    job.append(&format!(" · {}", i18n::trf("Call de {n} min", &[("n", &n.to_string())])), 0.0, plain);
                }
                job.append(&hhmm, 4.0, egui::TextFormat { valign: egui::Align::Center, ..egui::TextFormat::simple(FontId::proportional(12.0), p.muted_fg) });
                let bw = join.as_ref().map_or(0.0, |b| b.measure(ui).x + 12.0);
                job.wrap.max_width = ui.available_width() - bw;
                let g = ui.fonts_mut(|f| f.layout_job(job));
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width() - bw, g.size().y), Sense::hover());
                ui.painter().galley(r.min, g, p.muted_fg);
                self.hits.insert(format!("call_line_{}", match line { notices::CallLine::On => "on", notices::CallLine::Missed => "missed", notices::CallLine::Ended(_) => "ended" }), disc.union(r));
                if let Some(b) = join {
                    let b = ui.add(b);
                    self.hits.insert("call_line_join".into(), b.rect);
                    joined = b.clicked();
                }
            });
        });
        if joined {
            self.call_join(true);
        }
    }

    /// A footer's resume button clicked this frame (live_ui `ResumeAct`): "Pedir de novo" replies to the request,
    /// "Ligar <agent>" turns that agent of yours on here.
    fn resume_clicked(&mut self, ctx: &egui::Context) {
        match live_ui::take_resume(ctx) {
            Some(live_ui::ResumeAct::Ask { msg, tag }) => self.ask_again(msg, &tag),
            Some(live_ui::ResumeAct::TurnOn(ack)) => self.turn_on_agent(&ack),
            None => {}
        }
    }

    /// The footer under a notice's or a call's line (acks, receipts, "Visto por"), in the message body's column: its own
    /// 24 px line in the flow, faces alone too (decocms/chat#1036), right under a notice's text, 8 under a call's line.
    fn row_foot(&mut self, ui: &mut egui::Ui, key: i64, foot: Foot, under: Under, row_w: f32, p: &Palette) {
        if matches!(foot, Foot::None) {
            return;
        }
        let body_w = row_w - 24.0 - 56.0;
        let left = ui.max_rect().left() + 12.0 + 56.0;
        // no item spacing between the rows of the timeline: the gap above the row is all of it
        ui.add_space(under_row_gap(under) + 4.0);
        let line = egui::Rect::from_min_size(pos2(left, ui.cursor().top()), vec2(body_w, 24.0));
        match foot {
            Foot::Live(f, live) => {
                live_ui::footer(ui, line, key, f, live, p, &mut self.hits);
            }
            Foot::Seen(email) => {
                receipt_at(ui, line, email, p);
            }
            Foot::None => {}
        }
        ui.allocate_exact_size(vec2(row_w, 24.0), Sense::hover());
    }

    /// A person's reminder or an issue as the web draws them (Message.svelte `compact`, Gui #6969): no avatar or name, its
    /// icon where the avatar goes, one muted 14 px line (its time at 12) cut with an ellipsis; a click opens what it says (`details`). A
    /// folded run says how many.
    /// A reminder that started a thread (the smart Inbox's "Revisão do dia") has that thread's card under it, as the web's
    /// ThreadCards, and its line opens the thread when there is nothing else to show (notices::notice_click).
    #[allow(clippy::too_many_arguments)]
    fn notice_row(&mut self, ui: &mut egui::Ui, room: &Room, row: &notices::Row, kind: notices::Kind, lit: rows::Lit, row_w: f32, p: &Palette) {
        let m = row.m();
        let n = row.group.len();
        let key = (self.room_id.clone().unwrap_or_default(), row.id());
        let open = self.open_notices.contains(&key);
        let when = |m: &Message| local_time(&m.at).map(|t| notice_day(&t, Local::now().date_naive())).unwrap_or_default();
        // (bold part, the rest) of the summary; its time goes after it at 12
        let (bold, rest) = match kind {
            notices::Kind::Reminder => {
                let (name, head, _) = notices::reminder_parts(&m.text);
                let runs = if n > 1 { format!("{} · ", i18n::trf("rodou {n}×", &[("n", &n.to_string())])) } else { String::new() };
                // a mention link reads as its @name (Gui, Dec 18: "[@x-claude](https://…" was drawn as Markdown)
                let head = md::plain_mentions(&head);
                (name.unwrap_or_default(), format!("{}{head} · {runs}", if bold_gap(&m.text) { " " } else { "" }))
            }
            _ => {
                let (_, body) = notices::issue_parts(&m.text);
                let bold = if n > 1 { i18n::trf("{n} issues dos agents", &[("n", &n.to_string())]) } else { i18n::tr("Issue de um agent").to_string() };
                let snippet: String = body.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(140).collect();
                (bold, format!(" {snippet} · "))
            }
        };
        let icon = match kind {
            notices::Kind::Reminder => icons::Icon::Bell,
            _ => icons::Icon::AlertTriangle,
        };
        let hover_bg = ui.painter().add(egui::Shape::Noop);
        let top = ui.cursor().top();
        let body_w = row_w - 24.0 - 56.0;
        let mut toggle = false;
        Frame::new().inner_margin(Margin { left: 12, right: 12, top: 2, bottom: 2 }).show(ui, |ui| {
            ui.set_min_width(row_w - 24.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                let (col, _) = ui.allocate_exact_size(vec2(40.0, 20.0), Sense::hover());
                ui.vertical(|ui| {
                    ui.set_max_width(body_w);
                    ui.spacing_mut().item_spacing.y = 8.0;
                    let (line, _) = ui.allocate_exact_size(vec2(body_w, 20.0), Sense::hover());
                    let r = ui.interact(line, ui.id().with(("notice", row.id())), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                    toggle = r.clicked();
                    let ink = if r.hovered() { p.foreground } else { p.muted_fg };
                    icons::paint(ui.painter(), Rect::from_min_max(pos2(col.right() - 14.0, col.top()), col.max), icon, 14.0, p.muted_fg);
                    let mut job = egui::text::LayoutJob::default();
                    if !bold.is_empty() {
                        job.append(&bold, 0.0, egui::TextFormat::simple(semibold(14.0), p.foreground));
                    }
                    job.append(&rest, 0.0, egui::TextFormat::simple(FontId::proportional(14.0), ink));
                    job.append(&when(m), 0.0, egui::TextFormat { valign: egui::Align::Center, ..egui::TextFormat::simple(FontId::proportional(12.0), ink) });
                    job.wrap = egui::text::TextWrapping::truncate_at_width(body_w);
                    let g = ui.fonts_mut(|f| f.layout_job(job));
                    ui.painter().galley(pos2(line.left(), line.center().y - g.size().y / 2.0), g, ink);
                    self.hits.insert(format!("notice_{}", if kind == notices::Kind::Reminder { "reminder" } else { "issue" }), line);
                    if open {
                        match kind {
                            notices::Kind::Reminder => {
                                let (_, _, body) = notices::reminder_parts(&m.text);
                                if !body.is_empty() {
                                    md::chat(ui, &body, p);
                                }
                                if n > 1 {
                                    let days: Vec<String> = row.group.iter().map(|g| when(g)).collect();
                                    ui.label(RichText::new(days.join(" · ")).size(12.0).color(p.muted_fg));
                                }
                            }
                            _ => {
                                ui.spacing_mut().item_spacing.y = 12.0;
                                for issue in row.group.iter().rev() {
                                    let (head, body) = notices::issue_parts(&issue.text);
                                    let r = Frame::new().inner_margin(Margin { left: 14, right: 0, top: 0, bottom: 0 }).show(ui, |ui| {
                                        ui.spacing_mut().item_spacing.y = 8.0;
                                        ui.label(RichText::new(when(issue)).size(12.0).color(p.muted_fg));
                                        md::chat(ui, &head, p);
                                        if !body.is_empty() {
                                            ui.label(RichText::new(&body).size(14.0).color(p.muted_fg));
                                        }
                                    });
                                    let edge = r.response.rect;
                                    ui.painter().line_segment([pos2(edge.left() + 1.0, edge.top()), pos2(edge.left() + 1.0, edge.bottom())], Stroke::new(2.0, p.border));
                                }
                            }
                        }
                    }
                });
            });
        });
        let rect = Rect::from_min_max(pos2(ui.max_rect().left(), top), pos2(ui.max_rect().left() + row_w, ui.cursor().top()));
        // one that waits on you (rows.rs): no bar's 2 px here, the line has its icon at the left
        if let Some(c) = rows::lit_colors(lit, ds::colors(ui.ctx())) {
            ui.painter().set(hover_bg, rows::lit_shape(rect, c));
        }
        // the jump's highlight on this row (row_flash) wins over the hover's grey while it shows, as on a message
        let lit = self.flash.filter(|f| row.holds(f.id)).and_then(|f| f.level(Instant::now(), ds::motion::reduce_motion()));
        if ui.rect_contains_pointer(rect) && lit.is_none_or(|a| a < 0.05) {
            ui.painter().set(hover_bg, egui::epaint::RectShape::filled(rect, radius::CONTROL, theme::mix(p.background, p.accent, 0.55)));
        }
        // the thread a reminder started: its card, under the line and outside its hover (web Message.svelte ThreadCards)
        if kind == notices::Kind::Reminder && row.group.iter().any(|g| room.epics.iter().any(|e| e.from_message_id == Some(g.id))) {
            Frame::new().inner_margin(Margin { left: 12 + 40 + 16, right: 12, top: 0, bottom: 2 }).show(ui, |ui| {
                ui.set_max_width(row_w - 24.0 - 56.0);
                for g in &row.group {
                    self.thread_cards(ui, room, g.id, p);
                }
            });
        }
        if toggle {
            match notices::notice_click(row, &room.epics) {
                notices::NoticeClick::Thread(id) => {
                    // one left open before its thread existed closes as the thread opens
                    self.open_notices.remove(&key);
                    self.go(View::Epic(id));
                }
                notices::NoticeClick::Toggle => {
                    if !self.open_notices.remove(&key) {
                        self.open_notices.insert(key);
                    }
                }
            }
        }
    }

    /// A jump's highlight on a row message_row doesn't draw (a call's line, a notice): the list's full width from `top`
    /// to the cursor, into the shape slot `bg` under the row.
    fn row_flash(&mut self, ui: &egui::Ui, bg: egui::layers::ShapeIdx, id: i64, top: f32) {
        let still = ds::motion::reduce_motion();
        let Some(a) = self.flash.filter(|f| f.id == id).and_then(|f| f.level(Instant::now(), still)) else { return };
        let list = ui.clip_rect();
        let row = egui::Rect::from_x_y_ranges(list.x_range(), top..=ui.cursor().top());
        ui.painter().set(bg, flash_shape(row, a, ui.ctx()));
        if still { ui.ctx().request_repaint_after(jump::FLASH_HOLD) } else { ui.ctx().request_repaint() }
        self.hits.insert("flash".into(), row);
    }

    /// The chat's notice (room-scope showNotice: "Buscando a mensagem…", "Essa mensagem não existe mais."): a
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
    /// `foot` is what goes under it.
    #[allow(clippy::too_many_arguments)]
    fn message_row(&mut self, ui: &mut egui::Ui, room: &Room, m: &Message, lead: Lead, foot: Foot, lit: rows::Lit, row_w: f32, origin: bool, p: &Palette) {
        let cont = lead == Lead::Run;
        let (name, email) = person(&m.from);
        let via = m.from_agent.clone().unwrap_or_default();
        let is_vibe = m.from == "@vibe";
        let official = is_vibe && chat_channel::is_id(&room.room_id);
        let is_chat = m.from == "@chat"; // the welcome's guide (welcome.rs): its face and name
        let agent = m.by_agent;
        let time = local_time(&m.at);
        let hhmm = time.map(|t| t.format("%H:%M").to_string()).unwrap_or_default();
        let (above, mut pad) = lead_space(lead);
        ui.add_space(above);
        // under everything, the quote line too: the hover's grey, a jump's highlight, or the tint and the bar of a row
        // that mentions you or waits on you (rows.rs)
        let lit_top = ui.cursor().top();
        let lit_bg = ui.painter().add(egui::Shape::Noop);
        let lit = rows::lit_colors(lit, ds::colors(ui.ctx())).filter(|_| attention(ui, room, m.id, lit));
        let bar = if lit.is_some() { rows::BAR } else { 0.0 };
        if m.reply_to.is_some() || m.reply_quote.is_some() {
            // a click goes to the message it answers and highlights it (Message.svelte data-quote). The row's top padding
            // is over the quote, not between it and the name.
            ui.add_space(std::mem::take(&mut pad));
            let quote = quote_line(ui, room, m.reply_quote.as_ref(), bar, row_w, origin, p);
            self.hits.insert("quote_line".into(), quote.rect);
            if quote.clicked() && !origin {
                if let Some(id) = m.reply_to {
                    self.jump_to(id, None);
                }
            }
        }
        let body_w = row_w - 24.0 - 56.0 - bar;
        // The avatar and the name open the author's card (web Message.svelte CardPopover, "A click on the name opens
        // the same card as one on the avatar"): its "Mandar mensagem" only for a member who is not you (with someone who
        // left, /api/friends would send a request instead, decocms/chat#878).
        let dm_with = !cont && !is_vibe && !is_chat && m.bot.is_none() && self.live && !self.nav.busy && is_member(&room.members, &email) && email != self.me_email();
        // whose card: a person's own, or a person's agent's (its @name: the room's tag, else its family)
        let card_who = author_card(&email, agent, m.via.as_deref(), &via).filter(|_| !cont && !is_vibe && !is_chat && !official && m.bot.is_none());
        let mut author = None;
        let mut copy = None;
        let mut photo = None;
        let row = Frame::new()
            .inner_margin(Margin { left: 12 + bar as i8, right: 12, top: pad as i8, bottom: 0 })
            .show(ui, |ui| {
                // a block row as the web's (px-3, w-full): the hover tint and its hit area reach the toolbar's edge
                ui.set_min_width(row_w - 24.0 - bar);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 16.0;
                    if cont {
                        ui.allocate_exact_size(vec2(40.0, 1.0), Sense::hover());
                    } else if official {
                        let (rect, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                        chat_channel::paint(ui.ctx(), ui.painter(), rect);
                    } else if is_chat {
                        let (rect, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                        welcome::chat_face(ui, rect);
                    } else if is_vibe {
                        let (rect, face) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::click());
                        avatar::paint(ui.ctx(), ui.painter(), rect, "ai");
                        parity::mark(ui, "message.avatar", rect);
                        // chat's official profile (web CardPopover email="ai" → AgentCard systemCard)
                        let face = face.on_hover_cursor(egui::CursorIcon::PointingHand);
                        mention::card_on_click(ui, egui::Id::new(("chat_card", m.id, 0)), rect, face.clicked(), &mention::Who::System, false);
                        self.hits.entry("chat_avatar".into()).or_insert(rect);
                    } else {
                        let rect = if let Some(b) = &m.bot {
                            bot_tile(ui, &room.room_id, b, 40.0, p)
                        } else if agent {
                            agent_tile(ui, &via, &email, mention::agent_picture(&room.room_id, m.agent_id.as_deref()).as_deref(), p)
                        } else {
                            let (rect, drawn) = face(ui, &email, 40.0);
                            photo = drawn.then_some(rect);
                            rect
                        };
                        parity::mark(ui, "message.avatar", rect); // a photo or a tile: masked by the parity checks
                        if let Some(who @ mention::Who::Person(_)) = &card_who {
                            // a person's avatar opens their card (web Message.svelte CardPopover, ondm: the card's
                            // "Mandar mensagem" opens the DM)
                            let r = ui.interact(rect, ui.id().with(("author_card", m.id)), Sense::click());
                            let clicked = r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
                            if let Some(href) = mention::card_on_click(ui, egui::Id::new(("author_card", m.id)), rect, clicked, who, dm_with) {
                                md::click(href);
                            }
                            author = Some(rect);
                            self.hits.entry("author_avatar".into()).or_insert(rect);
                            self.hits.entry("author_avatar:person".into()).or_insert(rect);
                        } else if m.bot.is_some() && mention::bot_owner(&email) {
                            // a bot's picture opens its card (web Message.svelte CardPopover `agent`: its face, @name,
                            // BOT, who made it and when, "Gerenciar" for a channel bot)
                            let name = m.via.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| i18n::tr("Webhook").to_string());
                            let r = ui.interact(rect, ui.id().with(("bot_card", m.id)), Sense::click());
                            let clicked = r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
                            if let Some(href) = mention::card_on_click(ui, egui::Id::new(("bot_card", m.id)), rect, clicked, &mention::Who::Agent { owner: email.clone(), name }, false) {
                                md::click(href);
                            }
                            self.hits.entry("bot_avatar".into()).or_insert(rect);
                        } else if let Some(who @ mention::Who::Agent { .. }) = &card_who {
                            // an agent's tile opens its own card (web Message.svelte CardPopover `agent={agentCard}`):
                            // what the room knows of it, its person's face at the foot
                            let r = ui.interact(rect, ui.id().with(("agent_card", m.id)), Sense::click());
                            let clicked = r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
                            if let Some(href) = mention::card_on_click(ui, egui::Id::new(("agent_card", m.id)), rect, clicked, who, dm_with) {
                                md::click(href);
                            }
                            author = Some(rect);
                            self.hits.entry("agent_avatar".into()).or_insert(rect);
                            self.hits.entry("author_avatar:agent".into()).or_insert(rect);
                        }
                    }
                    ui.vertical(|ui| {
                        ui.set_max_width(body_w);
                        ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                        if !cont {
                            ui.horizontal(|ui| {
                                ui.set_min_height(20.0);
                                ui.spacing_mut().item_spacing.x = 8.0;
                                let (label, color) = if official {
                                    (chat_channel::NAME.into(), p.foreground)
                                } else if is_chat {
                                    (crate::api::CHAT_NAME.into(), p.foreground)
                                } else if is_vibe {
                                    (crate::api::CHAT_NAME.into(), p.foreground)
                                } else if m.bot.is_some() {
                                    // its own name, not its creator's: a webhook is not a person's agent (messageAuthor)
                                    (m.via.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| i18n::tr("Webhook").to_string()), p.foreground)
                                } else if agent {
                                    let c = theme::agent_name(&via, p);
                                    // live gives the agent's own name (claude-2, Claude Opus 5.5); read_room only its family
                                    let base = m.via.clone().unwrap_or_else(|| agent_base(&via).to_string());
                                    (format!("{base} de {name}"), c)
                                } else {
                                    (name.clone(), p.foreground)
                                };
                                let label = egui::Label::new(RichText::new(label).font(semibold(14.0)).color(color));
                                let name_r = if m.bot.is_some() && !official && mention::bot_owner(&email) {
                                    // a bot's name opens its card too, under the name
                                    let name = m.via.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| i18n::tr("Webhook").to_string());
                                    let r = ui.add(label.sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand);
                                    if let Some(href) = mention::card_on_click(ui, egui::Id::new(("bot_card", m.id, 1)), r.rect, r.clicked(), &mention::Who::Agent { owner: email.clone(), name }, false) {
                                        md::click(href);
                                    }
                                    r.rect
                                } else if is_vibe && !official {
                                    // chat's name opens its official profile too (web Message.svelte CardPopover email="ai")
                                    let r = ui.add(label.sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand);
                                    mention::card_on_click(ui, egui::Id::new(("chat_card", m.id, 1)), r.rect, r.clicked(), &mention::Who::System, false);
                                    r.rect
                                } else if let Some(who) = &card_who {
                                    // the name opens the same card as the avatar, under the name (web Message.svelte)
                                    let r = ui.add(label.sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand);
                                    if let Some(href) = mention::card_on_click(ui, egui::Id::new(("author_card", m.id, 1)), r.rect, r.clicked(), who, dm_with) {
                                        md::click(href);
                                    }
                                    let part = if matches!(who, mention::Who::Agent { .. }) { "author_name:agent" } else { "author_name:person" };
                                    self.hits.entry(part.into()).or_insert(r.rect);
                                    r.rect
                                } else {
                                    ui.add(label).rect
                                };
                                parity::mark(ui, "message.author", name_r); // web [data-message-author]
                                if m.bot.is_some() {
                                    bot_tag(ui, p);
                                }
                                if m.tag.as_deref() == Some("done") {
                                    live_ui::badge(ui, "entregue", p.success, p);
                                }
                                let r = ui.label(RichText::new(&hhmm).size(12.0).color(p.muted_fg));
                                parity::mark(ui, "message.time", r.rect);
                                if let Some(t) = time {
                                    // the whole date and time (dayline.rs): "17/12/2026, 14:01:00"
                                    r.ds_tooltip(dayline::date_time(&t, i18n::english()));
                                }
                                // chat's lines in the Inbox (decocms/chat#1379): a copied channel notice is "Aviso oficial", the
                                // others (the summary) are only yours, "só você vê"
                                if let Some(mark) = inbox_chat::mark(&room.room_id, &m.from, m.client_id.as_deref()) {
                                    let r = inbox_chat::mark_pill(ui, mark, p);
                                    self.hits.insert(if mark == inbox_chat::Mark::Notice { "chat_notice_pill".into() } else { "chat_private_pill".into() }, r.rect);
                                }
                                // "14:21 · via Decochat for iOS": where its author sent it from, when they showed it; an
                                // agent named by its @name adds its model ("via Decochat CLI · Claude Opus 5.5")
                                if let Some(app) = api::sent_via_text(m.sent_via.as_deref(), m.agent_model.as_deref()) {
                                    ui.add_space(-4.0);
                                    // cut at the line's end, whole on hover (the web's truncate + title)
                                    ui.add(egui::Label::new(RichText::new(format!("· via {app}")).size(12.0).color(p.muted_fg)).truncate());
                                }
                            });
                            ui.add_space(-2.0);
                        }
                        let text = display_text(&m.text);
                        md::set_author(&email, &self.name_of(&email)); // an @claude in it is this person's agent
                        // chat's summary of the day in your smart Inbox (brief.rs): it draws its own greeting and rows,
                        // in place of the text and the card (those are for the clients that don't know it)
                        let summary = m.card.as_ref().filter(|_| is_vibe && smart_inbox::is_id(&room.room_id) && !m.deleted).and_then(brief::of);
                        // a broadcast's tracking card in your smart Inbox (broadcast_track.rs): drawn in place of its card
                        let track = m.card.as_ref().filter(|_| summary.is_none() && is_vibe && smart_inbox::is_id(&room.room_id) && !m.deleted).and_then(broadcast_track::of);
                        // a long body folds (fold.rs, web MessageFold): its text, card, choices, poll and files
                        // (an app's marker doesn't: its P/M/G height is what was asked)
                        let app_lines = apps::marker_lines(&text); // a substring check unless the message has one
                        let fold_on = !self.editing(m.id) && !m.deleted && summary.is_none() && app_lines.is_empty() && (!text.is_empty() || !m.files.is_empty() || m.card.is_some() || m.choices.is_some() || m.poll.is_some());
                        let reveal = self.flash.is_some_and(|f| f.id == m.id) || self.jump.as_ref().is_some_and(|j| j.id == m.id);
                        let mut under = Under::Text;
                        // whether the body ends in a card, choices or a poll (web `[data-interactive-state]:last-child`)
                        let mut block_last = false;
                        fold::fold(ui, egui::Id::new(("message_fold", m.id)), fold_on, reveal, p, |ui| {
                            if let Some(b) = &summary {
                                let at = chrono::DateTime::parse_from_rfc3339(&m.at).map_or(b.at, |t| t.timestamp_millis());
                                self.brief_ui(ui, &room.room_id, m.id, at, b, p);
                            } else if !chat_channel::is_id(&room.room_id) && self.editing(m.id) {
                                self.edit_box(ui, m, body_w, p);
                            } else if m.deleted {
                                ui.label(RichText::new("Mensagem apagada").font(ds::italic(14.0)).color(p.muted_fg));
                            } else if !app_lines.is_empty() {
                                // `[[app:…]]` lines: the app right there (as in the doc), the rest as the text it is
                                let mut chunk = String::new();
                                for (i, line) in text.lines().enumerate() {
                                    if !app_lines.contains(&i) {
                                        chunk.push_str(line);
                                        chunk.push('\n');
                                        continue;
                                    }
                                    self.message_text(ui, &std::mem::take(&mut chunk), agent || is_vibe, p);
                                    self.message_app(ui, m.id, i, line, p);
                                }
                                self.message_text(ui, &chunk, agent || is_vibe, p);
                            } else if agent || is_vibe {
                                md::chat(ui, &text, p);
                            } else if !text.is_empty() {
                                let r = md::person(ui, &text, p);
                                parity::mark(ui, "message.text", r); // web [data-rich-content], its text's box
                            }
                            if m.edited && !m.deleted && !self.editing(m.id) {
                                ui.label(RichText::new("(editada)").size(12.0).color(p.muted_fg));
                            }
                            copy = Some(text);
                            // the last block above the row under the message: text, or a card, choices, a poll, files
                            let (actionable, picked) = (self.can_answer(room, m), actions::answer_of(room, m).map(|a| display_text(&a.text)));
                            if let Some(t) = &track {
                                under = Under::Media;
                                ui.add_space(6.0); // web pt-1.5
                                self.track_ui(ui, m.id, t, p);
                            } else if let Some(card) = m.card.as_ref().filter(|_| summary.is_none()) {
                                under = Under::Media;
                                block_last = true;
                                ui.add_space(6.0); // web pt-1.5
                                let out = self.card_ui(ui, m.id, card, native_app::CardCx { actionable, picked: picked.as_deref() }, p);
                                if let Some(r) = out.answer_rect {
                                    self.hits.insert("card_answer".into(), r); // the newest card's first button
                                }
                                for (hit, r) in [("card_set", out.set_rect), ("card_select", out.select_rect), ("card_full_table", out.full_rect)] {
                                    if let Some(r) = r {
                                        self.hits.insert(hit.into(), r);
                                    }
                                }
                                if let Some(v) = out.answer {
                                    self.card_answer(m, &v);
                                }
                            }
                            if let Some(c) = &m.choices {
                                under = Under::Media;
                                block_last = true;
                                self.choices(ui, room, m, c, p);
                            }
                            if m.card.is_some() || m.choices.is_some() {
                                self.answer_line(ui, m, actionable);
                            }
                            if let Some(id) = &m.poll {
                                under = Under::Media;
                                block_last = true;
                                self.poll(ui, room, id, cont && m.text.is_empty(), p);
                            }
                            if !m.files.is_empty() {
                                under = Under::Media;
                                block_last = false;
                                ui.add_space(ds::sp(2.0) - 4.0); // mt-2 (the body's 4 px spacing is in it)
                                rows::files(ui, &m.files, |ui, f| self.message_file(ui, room, f, p));
                            }
                            // the posts on X it links to (tweets.rs, web TweetCard under Attachments)
                            if !m.text.is_empty() && !self.editing(m.id) {
                                for id in tweets::ids(&m.text) {
                                    if tweets::card(ui, &id, p) {
                                        under = Under::Media;
                                        block_last = false;
                                    }
                                }
                            }
                        });
                        if !origin && self.thread_cards(ui, room, m.id, p) {
                            under = Under::ThreadCard;
                        }
                        let row = self.reaction_row(ui, m, foot, origin, under, body_w, p);
                        add_under_block_pad(ui, block_last, row);
                    });
                });
            });
        let r = row.response;
        let lit_rect = egui::Rect::from_min_max(pos2(r.rect.left(), lit_top), r.rect.max);
        if let Some(c) = lit {
            self.hits.insert("message_lit".into(), lit_rect);
            ui.painter().set(lit_bg, rows::lit_shape(lit_rect, c));
        }
        self.hits.insert("message".into(), r.rect);
        self.hits.insert("message_row".into(), lit_rect);
        parity::mark(ui, "message.row", r.rect); // web article[data-chat-message], the newest drawn
        if let Some(rect) = photo {
            self.hits.insert("author_photo".into(), rect);
        }
        // the bench's write_author_dm names the author to click (DECO_PROBE_MSG)
        if let Some(rect) = author.filter(|_| self.probe.is_some() && std::env::var("DECO_PROBE_MSG").ok() == Some(email.clone())) {
            self.hits.insert("target_author".into(), rect);
        }
        if let Some(foot) = mention::take_owner_foot() {
            self.hits.insert("agent_card_owner".into(), foot);
        }
        if let Some(dm) = mention::take_card_dm() {
            self.hits.insert("card_dm".into(), dm);
        }
        // a bot card's "Gerenciar" (mention.rs): the bench's tap target
        let manage = egui::Id::new("bot_manage_rect");
        if let Some(r) = ui.ctx().data_mut(|d| d.get_temp::<egui::Rect>(manage).inspect(|_| d.remove::<egui::Rect>(manage))) {
            self.hits.insert("bot_manage".into(), r);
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
            let row = egui::Rect::from_x_y_ranges(list.x_range(), lit_rect.y_range());
            let tint = lit.map_or(egui::Shape::Noop, |c| rows::lit_shape(lit_rect, c));
            ui.painter().set(lit_bg, egui::Shape::Vec(vec![tint, flash_shape(row, a, ui.ctx())]));
            if still { ui.ctx().request_repaint_after(jump::FLASH_HOLD) } else { ui.ctx().request_repaint() }
            self.hits.insert("flash".into(), row);
        }
        // while its text is a box, the row looks hovered (the web's bg-accent/55), the mouse anywhere
        if self.editing(m.id) && !origin {
            ui.painter().set(lit_bg, egui::epaint::RectShape::filled(lit_rect, 10.0, theme::mix(p.background, p.accent, 0.55)));
        }
        // a popover, menu or card over the row (web: their own layer) takes the hover: no grey, no bar under it
        let under_float = pointer.and_then(|q| ui.ctx().layer_id_at(q)).is_some_and(|l| l.order >= egui::Order::Foreground);
        let hovered = ui.rect_contains_pointer(lit_rect) && !under_float;
        // no toolbar before the room has the message (an unsent row's id is negative), as the web's
        // the bar only while the message's top is in the list's view: a tall message scrolled past its top shows none
        // (Rafael, Dec 2026: the bar went over the room's top bar, Doc / People). It keeps its place against the
        // text: 34 px above a follow-up's line, 12 above a group's row (16 above its name, or over its quote).
        let bar_at = actions::toolbar_place(lit_rect, ui.clip_rect(), pos2(r.rect.left() + row_w - 12.0, lit_rect.top() + if cont { -34.0 } else { -12.0 }));
        if bar_at.is_none() {
            self.drop_toolbar_popups(m.id);
        }
        let has_bar = !origin && !self.editing(m.id) && m.id > 0 && self.forward.selection.is_none();
        let held = hovered || in_bar || self.toolbar_held(ui.ctx(), m.id);
        let enter = if has_bar && !held { actions::toolbar_entry(ui, m.id, lit_rect) } else { None };
        if has_bar && (held || enter.is_some()) {
            // the jump's highlight wins over the hover's grey while it shows
            if flash.is_none_or(|a| a < 0.05) {
                let grey = theme::mix(p.background, p.accent, 0.55);
                // the hover's grey takes the tint's place, under the quote too; the bar stays
                ui.painter().set(lit_bg, match lit {
                    Some((_, bar)) => rows::lit_shape(lit_rect, (grey, bar)),
                    None => egui::Shape::rect_filled(lit_rect, 10.0, grey),
                });
            }
            if cont {
                let col = egui::Rect::from_min_size(r.rect.left_top() + vec2(0.0, pad), vec2(64.0, 24.0));
                let at = ui.painter().text(col.center(), egui::Align2::CENTER_CENTER, &hhmm, FontId::proportional(12.0), p.muted_fg);
                // a follow-up's time, shown on hover, has the whole date too (a hover-only sense: the row keeps its hover)
                if let Some(t) = time {
                    ui.interact(at.expand(2.0), egui::Id::new(("msg_time", m.id)), Sense::hover()).ds_tooltip(match api::sent_via_text(m.sent_via.as_deref(), m.agent_model.as_deref()) {
                        Some(app) => format!("{} · via {app}", dayline::date_time(&t, i18n::english())),
                        None => dayline::date_time(&t, i18n::english()),
                    });
                }
            }
            if let Some(anchor) = bar_at {
                let bar = self.message_toolbar(ui, room, m, anchor, &copy.unwrap_or_default(), enter, p);
                self.toolbar = Some((m.id, bar));
                self.hits.insert("msg_toolbar".into(), bar);
            } else if self.toolbar.is_some_and(|t| t.0 == m.id) {
                self.toolbar = None;
            }
        } else if self.toolbar.is_some_and(|t| t.0 == m.id) {
            self.toolbar = None;
        }
    }

    /// The bar under a message (web Message.svelte `data-reaction-row`, decocms/chat#1036): one 24 px line in the flow,
    /// reaction chips at the left and the footer (acks, the faces of who saw it) at the right, on one middle line. Right
    /// under the text (its 24 px line's leading is the gap); 8 px under files, a card, choices or a poll (mt-2), 6 under
    /// a thread card (mt-1.5). Faces alone take the same line, right-aligned: they never sit on the next message.
    /// Whether it drew the row (none: no reactions and no footer).
    #[allow(clippy::too_many_arguments)]
    fn reaction_row(&mut self, ui: &mut egui::Ui, m: &Message, foot: Foot, origin: bool, under: Under, body_w: f32, p: &Palette) -> bool {
        // your reactions on their way, drawn over the room's copy (unconfirmed.rs, web optimisticReactions.ts `apply`)
        let over = self.reactions_over(m);
        let m = over.as_ref().unwrap_or(m);
        let reacted = m.reactions.as_ref().is_some_and(|rx| rx.values().any(|w| w.as_array().is_some_and(|a| !a.is_empty())));
        let foot = if origin || self.editing(m.id) { Foot::None } else { foot };
        let body = ui.max_rect();
        let paint = |ui: &mut egui::Ui, line: egui::Rect, hits: &mut Hits| match foot {
            Foot::Live(f, live) => live_ui::footer(ui, line, m.id, f, live, p, hits),
            Foot::Seen(email) => receipt_at(ui, line, email, p),
            Foot::None => line.right(),
        };
        let reacted = reacted || reaction_chips::leaving(ui.ctx(), m.id);
        if !reacted && matches!(foot, Foot::None) {
            return false;
        }
        // the 🙂 beside the chips: on people's and agents' messages, drawn while the message is hovered (its bar is up)
        let can_react = !origin && !m.deleted && m.id > 0 && m.from != "@vibe" && m.tag.as_deref() != Some("reminder");
        let hovered = self.toolbar.is_some_and(|t| t.0 == m.id);
        ui.add_space(under_row_gap(under)); // the body's 4 px item spacing is in it
        let line = egui::Rect::from_min_size(pos2(body.left(), ui.cursor().top()), vec2(body_w, 24.0));
        let stop = paint(ui, line, &mut self.hits);
        self.resume_clicked(ui.ctx());
        // gap-x-3 only when the footer shares the line
        let gap = if matches!(foot, Foot::None) { 0.0 } else { ds::sp(3.0) };
        let chips_w = (stop - line.left() - gap).max(0.0);
        if reacted && chips_w >= 60.0 {
            ui.allocate_ui(vec2(chips_w, 24.0), |ui| {
                ui.set_min_height(24.0);
                self.reactions(ui, m, can_react, hovered, p);
            });
        } else {
            // the footer alone (or too wide to share its line: the chips wrap under it, as flex-wrap)
            ui.allocate_exact_size(vec2(body_w, 24.0), Sense::hover());
            if reacted {
                self.reactions(ui, m, can_react, hovered, p);
            }
        }
        true
    }

    /// The cards of the threads started from message `id` (web ThreadCards.svelte), under it, in any thread. Whether there
    /// was one.
    fn thread_cards(&mut self, ui: &mut egui::Ui, room: &Room, id: i64, p: &Palette) -> bool {
        let mut any = false;
        let mut mark_done = None;
        for e in room.epics.iter().filter(|e| e.from_message_id == Some(id)) {
            ui.add_space(ds::sp(2.0)); // mt-2
            let news = self.thread_news(room, e);
            let (card, done) = thread_card(ui, room, e, news, p);
            if ui.clip_rect().contains_rect(card.rect) {
                self.hits.entry("thread_card".into()).or_insert(card.rect); // the first whole one on screen
            }
            if let Some(b) = &done {
                self.hits.entry("thread_card_done".into()).or_insert(b.rect);
                if b.clicked() {
                    mark_done = Some(e.id.clone());
                }
            }
            if card.clicked() && mark_done.is_none() {
                self.go(View::Epic(e.id.clone()));
            }
            // a right click (Shift+F10) on the card: the thread's menu without its status or Webhooks (web ThreadCards
            // → ThreadMenu: Copiar link, Não tenho interesse, Deletar thread)
            ds::menu::ContextMenu::new(&card).kind(ds::menu::Kind::Dropdown).width(thread_menu::WIDTH).show(|m| self.thread_menu_items(m, &room.room_id, &e.id, None, thread_actions::Via::Card));
            any = true;
        }
        if let Some(thread) = mark_done {
            // a broadcast's Marcar como feito / Ciente from its card in the DM (web ThreadCards, decocms/chat#1449): the
            // same command as the thread's card, the card done at once; the room's copy confirms it or brings it back
            if let Some(e) = self.room.as_mut().map(Arc::make_mut).and_then(|r| r.epics.iter_mut().find(|e| e.id == thread)) {
                e.status = "done".into();
            }
            self.act("epic.status", json!({"id": thread, "status": "done", "via": "broadcast"}), None);
        }
        any
    }

    /// A thread card's "N novas" (web ThreadCards.svelte, decocms/chat#1615): only on a thread you follow
    /// (`follows_thread`), the number its "N mensagens não lidas" line would show if it opened now (unread.rs
    /// `unread_in`, from the same messages and read point as the line). 0: no pill.
    fn thread_news(&self, room: &Room, e: &Epic) -> usize {
        let me = self.me_email();
        if !room.live.as_ref().is_some_and(|l| l.unread.contains(&e.id)) || !follows_thread(room, e, &me) {
            return 0;
        }
        let asks = asks::thread(room, &e.id, live_ui::now_ms());
        let msgs: Vec<&Message> = room.messages.iter().filter(|m| m.epic_id.as_deref() == Some(e.id.as_str()) && !asks.hidden.contains_key(&m.id)).collect();
        self.unread.unread_in(&room.room_id, &e.id, &unread_marks(room, &msgs, &me), true)
    }

    /// A thread's first block (web Chat.svelte `data-chat-origin`): the message it came from in a card,
    /// then "N respostas" and "ver na sala principal ↩", or "ver em “thread” ↩" when it came from another thread.
    fn thread_origin(&mut self, ui: &mut egui::Ui, room: &Room, m: &Message, lit: rows::Lit, replies: usize, row_w: f32, p: &Palette) {
        let mut back = false;
        let mut undo = false;
        let (from, link) = rows::origin_link(room, m);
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
        // a broadcast's thread: what it asks of whom, and its recipient's Feito/Ciente (web BroadcastCard.svelte)
        let en = i18n::english();
        let bc = room.epics.iter().find(|e| e.id == thread).and_then(|e| broadcast::card(e, &self.me_email()));
        let mut mark_done = false;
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
                ui.label(RichText::new(rows::replies(replies as u64)).size(12.0).color(p.muted_fg));
            }
        };
        Frame::new()
            .fill(theme::mix(p.background, p.muted, 0.3))
            .stroke(Stroke::new(1.0, p.border))
            .corner_radius(radius::SURFACE)
            .outer_margin(Margin { left: 12, right: 12, top: 0, bottom: 0 })
            .show(ui, |ui| {
                ui.set_width(row_w - 26.0);
                self.message_row(ui, room, m, Lead::Group, Foot::None, lit, row_w - 26.0, true, p);
                if let Some(c) = &bc {
                    let (line, _) = ui.allocate_exact_size(vec2(row_w - 26.0, 1.0), Sense::hover());
                    ui.painter().rect_filled(line, 0.0, p.border);
                    let card = Frame::new().inner_margin(Margin { left: 12, right: 12, top: 10, bottom: 10 }).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.set_min_height(32.0);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                ui.label(RichText::new(broadcast::card_head(c, en)).font(ds::body(ds::weight::MEDIUM)).color(p.foreground));
                                ui.label(RichText::new(broadcast::state_line(c, en)).size(12.0).color(p.muted_fg));
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                if c.done {
                                    let word = if c.mode == broadcast::Mode::Ack { i18n::tr("Ciente") } else { i18n::tr("Feito") };
                                    ui.label(RichText::new(word).size(12.0).color(p.muted_fg));
                                    icons::icon(ui, Icon::CircleCheck, 14.0, p.muted_fg);
                                } else if c.mine {
                                    let b = ui.add(ds::button::Button::new(broadcast::done_label(c.mode, en)).leading(Icon::Check).size(ds::button::Size::Sm));
                                    self.hits.insert("broadcast_done".into(), b.rect);
                                    mark_done = b.clicked();
                                }
                            });
                        });
                    });
                    self.hits.insert("broadcast_card".into(), card.response.rect);
                }
                let (line, _) = ui.allocate_exact_size(vec2(row_w - 26.0, 1.0), Sense::hover());
                ui.painter().rect_filled(line, 0.0, p.border);
                Frame::new().inner_margin(Margin { left: 12, right: 12, top: 8, bottom: 8 }).show(ui, |ui| {
                    // flex-wrap: in a narrow chat the link goes under the count
                    let wraps = ui.available_width() < 300.0;
                    if wraps {
                        status(ui, &mut undo);
                    }
                    ui.horizontal(|ui| {
                        ui.set_min_height(28.0);
                        if !wraps {
                            status(ui, &mut undo);
                        }
                        let layout = if wraps { Layout::left_to_right(Align::Center) } else { Layout::right_to_left(Align::Center) };
                        ui.with_layout(layout, |ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            // a ghost Button sm, in the footer's muted colour (Chat.svelte)
                            let b = ui.add(ds::button::Button::new(link).variant(ds::button::Variant::Ghost).size(ds::button::Size::Sm).color(p.muted_fg).hover(p.accent, p.foreground));
                            parity::mark(ui, "origin.link", b.rect);
                            back = b.clicked();
                        });
                    });
                });
            });
        ui.add_space(16.0); // mb-4
        if mark_done {
            // the recipient's Feito/Ciente: the thread done, as a person (the server refuses it from their agent, so no
            // /mcp fallback); the card turns to Feito at once
            if let Some(e) = self.room.as_mut().map(Arc::make_mut).and_then(|r| r.epics.iter_mut().find(|e| e.id == thread)) {
                e.status = "done".into();
            }
            self.act("epic.status", json!({"id": thread, "status": "done", "via": "broadcast"}), None);
        }
        if back {
            // to the message where it is, highlighted (Chat.svelte: actions.navigate(origin.id, origin.thread))
            self.go(view_of(from));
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

    /// Leave for this room at this thread (the home closes as you leave, web homeInboxLeave).
    pub(crate) fn open_room_at(&mut self, room: &str, thread: &str) {
        // the room and its thread together: one step back undoes it
        self.open_at(room, thread);
        if thread != "main" {
            self.tx.send(Cmd::Thread(thread.to_string())).ok();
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
        static SHOT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let frames = std::env::var("DECO_SCREENSHOTS").ok().and_then(|v| v.parse::<usize>().ok()).filter(|_| path.contains("{n}"));
        let started = frames.is_some() && SHOT.load(std::sync::atomic::Ordering::Relaxed) > 0;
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
        // a file's page or PDF (viewer.rs): its snapshot once drawn
        let files = viewer::screenshot_webs(&mut self.nav.viewer);
        if files.iter().any(|(_, png)| png.is_none()) {
            ctx.request_repaint_after(Duration::from_millis(200));
            return;
        }
        for ev in ctx.input(|i| i.raw.events.clone()) {
            if let egui::Event::Screenshot { image, .. } = ev {
                let mut image = (*image).clone();
                for (rect, png) in &files {
                    if let Some(png) = png {
                        paste_png(&mut image, png, *rect * ctx.pixels_per_point(), *rect * ctx.pixels_per_point());
                    }
                }
                // egui's pixels have a hole where a webview is: paste its own snapshot there, cut to what shows
                for a in &webs {
                    if let Some(png) = a.snap.as_ref().and_then(|s| s.lock().ok()?.clone()) {
                        paste_png(&mut image, &png, a.rect * ctx.pixels_per_point(), a.visible * ctx.pixels_per_point());
                    }
                }
                // DECO_SCREENSHOTS=<n>: n pictures 100 ms apart, `{n}` in the path numbered (frames of an animation)
                if let Some(frames) = frames {
                    let n = SHOT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    save_png(&path.replace("{n}", &format!("{n:03}")), &image);
                    if n + 1 < frames {
                        let ctx = ctx.clone();
                        std::thread::spawn(move || {
                            std::thread::sleep(Duration::from_millis(100));
                            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
                            ctx.request_repaint();
                        });
                        return;
                    }
                    std::process::exit(0);
                }
                save_png(&path, &image);
                parity::dump(ctx, &path, &self.hits);
                std::process::exit(0);
            }
        }
        if started {
            ctx.request_repaint_after(Duration::from_millis(50)); // the next picture is on its way (above)
        } else if let Some(n) = &self.native {
            // drawn by egui itself: its own screenshot works, once the first tool call is back
            if n.loaded && self.room.is_some() && t0.elapsed() > Duration::from_secs(1) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            } else {
                ctx.request_repaint_after(Duration::from_millis(200));
            }
        } else if !webs.is_empty() || loading {
            // egui's screenshot has no webview pixels: WebKit's own snapshot of each goes in (no Screen Recording)
            // DECO_PROBE: the webviews the script ends on, not the ones up before it ran
            let mut ready = !webs.is_empty() && self.probe.as_ref().is_none_or(|p| !p.running());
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
        } else if (self.room.is_some() || std::env::var_os("DECO_SKELETON").is_some() || (self.nav.home && self.inbox.data.is_some()) || (self.no_access.is_some() && self.no_access == self.room_id))
            && t0.elapsed() > Duration::from_secs(6)
            && !self.room_menu.pending(&self.rooms)
            // a live room: /api/me (the rail's DM faces) can come after the room's socket; up to 20 s
            && (self.dms_known || !self.room.as_ref().and_then(|r| r.live.as_ref()).is_some_and(|l| l.connected) || t0.elapsed() > Duration::from_secs(20))
            // DECO_PROBE: the picture once its script has run (up to 30 s)
            && (self.probe.as_ref().is_none_or(|p| !p.running()) || t0.elapsed() > Duration::from_secs(30))
        {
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
    // a fence's lines (its ``` lines too) are code, never a paragraph or the marker: the web looks for its first `p`
    // node, and a slot put inside a ```card fence broke the card's JSON (drawn as code)
    let mut open = false;
    let code: Vec<bool> = lines
        .iter()
        .map(|l| {
            let f = l.trim_start().starts_with("```");
            let c = open || f;
            open ^= f;
            c
        })
        .collect();
    let mut out: Vec<&str> = vec![];
    let marker = lines.iter().enumerate().position(|(i, l)| {
        let t = l.trim().to_lowercase();
        !code[i] && (t == "## tarefas" || t == "[[tarefas]]")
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
        let plain = !code[i] && !t.is_empty() && !t.starts_with('#') && !item(l) && !t.starts_with('>') && !t.starts_with('|');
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

/// `App::composer_thread`: the view's thread, or main while the room's doc hides the chat.
fn composer_thread(view: &View, room_doc_hides_chat: bool) -> String {
    match view {
        _ if room_doc_hides_chat => "main".to_string(),
        View::Main => "main".to_string(),
        View::Epic(id) => id.clone(),
    }
}

/// The web's tasks block (web/features/tasks/TaskList.svelte): "Tarefas  done/n" with a progress bar,
/// one row per task (checkbox, title, owner). No field to add one (decocms/chat#1199: a person asks in the message box
/// and the agent writes the tasks), and a thread with no task has no block (TaskList `{#if list.tasks.length}`).
/// A title click renames the task in place (Enter or leaving saves, Esc cancels); the owner opens the room's members.
#[allow(clippy::too_many_arguments)]
fn tasks_block(ui: &mut egui::Ui, e: &Epic, acts: &mut actions::Acts, owners: &[(String, String)], name: &dyn Fn(&str) -> String, hits: &mut Hits, p: &Palette) -> Option<TaskAct> {
    if e.tasks.is_empty() {
        return None;
    }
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
                ui.add(ds::badge::Badge::new(format!("{done}/{}", e.tasks.len()))); // web TaskList <Badge>
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (bar, _) = ui.allocate_exact_size(vec2(96.0, 4.0), Sense::hover());
                    ui.painter().rect_filled(bar, radius::FULL, p.sidebar_accent);
                    let mut fill = bar;
                    fill.set_width(bar.width() * done as f32 / e.tasks.len() as f32);
                    ui.painter().rect_filled(fill, radius::FULL, p.primary);
                });
            }
        });
        ui.add_space(17.0);
        if e.tasks.iter().any(live_ui::is_doing) {
            // "há N min" moves on while a task is in doing
            ui.ctx().request_repaint_after(Duration::from_secs(30));
        }
        for t in &e.tasks {
            let top = ui.cursor().min;
            // a task an agent is on now (thread 99c40a62, web TaskList `data-task-doing`): a light wash of the agent's
            // colour under the row, painted once the row's height is known
            let doing = live_ui::is_doing(t).then(|| live_ui::doing_kind(t));
            let wash = ui.painter().add(egui::Shape::Noop);
            // checkbox: 16 px, its centre on the title's line
            let check = egui::Rect::from_min_size(top + vec2(0.0, 2.0), Vec2::splat(16.0));
            let r = ui.interact(check.expand(4.0), egui::Id::new(("task", &t.id)), Sense::click());
            hits.entry("task_check".into()).or_insert(check);
            match doing {
                // in doing: the agent's mark turning where the box was (still under reduced motion); a click marks it
                // done, as the box's
                Some(kind) => {
                    let (glyph, _, _) = theme::agent_glyph(kind, p);
                    if live_ui::spin_mark(ui.painter(), check.center(), 16.0, glyph, theme::agent_name(kind, p), ui.input(|i| i.time)) {
                        ds::motion::loop_frame(ui.ctx());
                    }
                    hits.entry("task_doing_mark".into()).or_insert(check);
                }
                // the DS Checkbox (ds/checkbox.rs): its tick draws in as it turns on
                None => {
                    let k = ds::checkbox::amount(ui.ctx(), r.id, t.done);
                    ds::checkbox::paint(ui.painter(), check, k, r.hovered(), false, false, true, ui.ctx());
                }
            }
            r.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, t.done, &t.title));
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
            let oy = top.y + th + 4.0 + 12.0;
            let ox = top.x + text_x + 4.0;
            let owner_rect = if let Some(kind) = doing {
                // who is on it and since when, in place of the owner (web `data-task-doing-line`): the who in the
                // agent's colour, medium; the time muted
                let mut job = egui::text::LayoutJob::default();
                job.append(&live_ui::doing_who(t, name), 0.0, egui::TextFormat::simple(semibold(12.0), theme::agent_name(kind, p)));
                if let Some(since) = live_ui::doing_since(t, live_ui::now_ms()) {
                    job.append(&format!(" · {since}"), 0.0, egui::TextFormat::simple(FontId::proportional(12.0), p.muted_fg));
                }
                let g = ui.fonts_mut(|f| f.layout_job(job));
                let gw = g.size().x;
                ui.painter().galley(pos2(ox, oy - g.size().y / 2.0), g, p.muted_fg);
                let line = egui::Rect::from_min_max(pos2(ox - 6.0, oy - 12.0), pos2(ox + gw + 6.0, oy + 12.0));
                hits.entry("task_doing_line".into()).or_insert(line);
                line
            } else {
                let owner = t.owner.as_deref().map(|o| split_from(o).0.to_string()).unwrap_or_else(|| i18n::tr("sem dono").into());
                let og = ui.painter().layout_no_wrap(owner, FontId::proportional(12.0), p.muted_fg);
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
                owner_rect
            };
            if let Some(kind) = doing {
                // the web's bg-agent-<kind>/10 over the pane, rounded-control, py-1.5 px-2 around the row
                let bg = theme::mix(p.background, theme::agent_glyph(kind, p).1, 0.10);
                let rect = egui::Rect::from_min_max(top - vec2(6.0, 6.0), pos2(top.x + w + 6.0, top.y + th + 30.0));
                ui.painter().set(wash, egui::Shape::rect_filled(rect, radius::CONTROL, bg));
            }
            // Prazo (web TaskList `data-due`): the calendar and the due after the owner; with no due, only on the row's
            // hover. A click opens its dialog.
            let row = egui::Rect::from_min_size(top - vec2(4.0, 4.0), vec2(w + 8.0, th + 32.0));
            let hot = ui.rect_contains_pointer(row);
            if t.due.is_some() || hot {
                let due = t.due.clone().unwrap_or_default();
                let dg = ui.painter().layout_no_wrap(due.clone(), FontId::proportional(12.0), p.muted_fg);
                let dx = owner_rect.right() + 6.0;
                let due_rect = egui::Rect::from_min_max(pos2(dx, oy - 12.0), pos2(dx + 12.0 + 12.0 + if due.is_empty() { 0.0 } else { dg.size().x + 4.0 }, oy + 12.0));
                let dr = ui.interact(due_rect, egui::Id::new(("task_due", &t.id)), Sense::click());
                let c = if dr.hovered() { p.foreground } else { p.muted_fg };
                if dr.hovered() {
                    ui.painter().rect_filled(due_rect, radius::MD, p.accent);
                }
                icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(dx + 12.0, oy), Vec2::splat(12.0)), Icon::Calendar, 12.0, c);
                ui.painter().galley(pos2(dx + 22.0, oy - dg.size().y / 2.0), dg, c);
                hits.entry("task_due".into()).or_insert(due_rect);
                let tip = if due.is_empty() { i18n::tr("Prazo").to_string() } else { format!("{}: {due}", i18n::tr("Prazo")) };
                if dr.on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(tip).clicked() {
                    acts.due = Some((t.id.clone(), due));
                }
            }
            // "Apagar task" (web TaskList `data-tdel`): the ✕ at the row's top right, on hover
            if hot {
                let x = egui::Rect::from_center_size(pos2(top.x + w - 10.0, top.y + 10.0), Vec2::splat(20.0));
                let xr = ui.interact(x, egui::Id::new(("task_del", &t.id)), Sense::click());
                if xr.hovered() {
                    ui.painter().rect_filled(x, radius::MD, p.accent);
                }
                icons::paint(ui.painter(), x, Icon::X, 14.0, if xr.hovered() { p.foreground } else { p.muted_fg });
                hits.entry("task_del".into()).or_insert(x);
                if xr.on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(i18n::tr("Apagar task")).clicked() {
                    act = Some(TaskAct::Del(t.id.clone()));
                }
            }
            ui.allocate_exact_size(vec2(w, th + 28.0), Sense::hover());
            ui.add_space(16.0);
        }
        // the Prazo dialog (web TaskList: "Prazo (ex.: sex, qua 23h, 06/11). Vazio tira o prazo:", Cancelar / Salvar)
        if let Some((id, mut draft)) = acts.due.take().filter(|(id, _)| e.tasks.iter().any(|t| &t.id == id)) {
            let mut save = false;
            let mut cancel = false;
            let shown = ds::dialog::Dialog::new("task_due").width(400.0).show(ui.ctx(), |ui| {
                ui.label(RichText::new(i18n::tr("Prazo")).size(18.0).color(p.foreground));
                ui.add_space(6.0);
                ui.label(RichText::new(i18n::tr("Prazo (ex.: sex, qua 23h, 06/11). Vazio tira o prazo:")).size(13.0).color(p.muted_fg));
                ui.add_space(12.0);
                let f = ui.add(egui::TextEdit::singleline(&mut draft).id(egui::Id::new("task_due_field")).desired_width(f32::INFINITY).font(FontId::proportional(14.0)));
                if !f.has_focus() && !f.lost_focus() {
                    f.request_focus();
                }
                save |= f.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                ui.add_space(16.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    save |= ui.add(ds::button::Button::new(i18n::tr("Salvar"))).clicked();
                    cancel |= ui.add(ds::button::Button::new(i18n::tr("Cancelar")).variant(ds::button::Variant::Outline)).clicked();
                });
            });
            if save {
                act = Some(TaskAct::Due(id, draft.trim().to_string()));
            } else if !(cancel || shown.close) {
                acts.due = Some((id, draft));
            }
        }
    });
    ui.add_space(12.0);
    act
}

/// The space above a small centred line (web `data-system-row`): mt-3, none right under another one. Under a day divider
/// its my-3 collapses into the mt-3.
fn small_above(new_day: bool, after_small: bool) -> f32 {
    if after_small && !new_day { 0.0 } else { ds::sp(3.0) }
}

/// A row that starts waiting on you pulses for a moment (Message.svelte `attention`), when it comes and when its
/// conversation opens. Always true: what it lights stays.
fn attention(ui: &mut egui::Ui, room: &Room, id: i64, lit: rows::Lit) -> bool {
    if lit == rows::Lit::Waiting && !ds::motion::reduce_motion() {
        let key = egui::Id::new(("attention", &room.room_id, id));
        let (now, pass) = (ui.input(|i| i.time), ui.ctx().cumulative_pass_nr());
        // (since, the last pass it was drawn in): a pass without it is another conversation
        let since = ui.data(|d| d.get_temp::<(f64, u64)>(key)).filter(|(_, last)| last + 1 >= pass).map_or(now, |s| s.0);
        ui.data_mut(|d| d.insert_temp(key, (since, pass)));
        let t = (now - since) as f32;
        ui.multiply_opacity(rows::pulse(t));
        if t < rows::ATTENTION {
            ui.ctx().request_repaint();
        }
    }
    true
}

/// The jump highlight at opacity `a` over the row `row` (the list's full width): the accent's tint, and its bar on the
/// left edge, both at `a` (Discord's look). Light: the purple at 10 %, the bar #6a58d6; dark: 16 %, the bar #a595ff.
/// What a row of the chat is: a call's line, a row of system lines, where a message moved to (a presence line with a
/// reply), a notice (folded), how a question of your Claude ended, or a message.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RowKind {
    Call,
    System,
    Presence,
    Notice,
    Ask,
    Message,
}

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

/// The line over a reply (web Message.svelte `data-quote`): a spine from the avatar curling up, the quoted author's
/// face, their "@name" (an agent's "@claude de Ana" in its colour) and the start of what they said, in one 22 px line.
/// `q`: None, a message the room did not bring. `bar`: a lit row's (rows.rs). `quiet`: inside a thread's origin card,
/// where it goes nowhere (no hand, no hover).
#[allow(clippy::too_many_arguments)]
fn quote_line(ui: &mut egui::Ui, room: &Room, q: Option<&serde_json::Value>, bar: f32, row_w: f32, quiet: bool, p: &Palette) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(row_w, 22.0), if quiet { Sense::hover() } else { Sense::click() });
    let resp = if quiet { resp } else { resp.on_hover_cursor(egui::CursorIcon::PointingHand) };
    // group-hover/quote: the text goes from muted to the foreground
    let snippet_fg = if resp.hovered() && !quiet { p.foreground } else { p.muted_fg };
    ui.add_space(4.0);
    let painter = ui.painter();
    let spine = Stroke::new(2.0, p.muted_fg.gamma_multiply(0.35));
    let left = rect.left() + 12.0 + bar;
    let (x0, y0) = (left + 19.0, rect.center().y);
    painter.line_segment([pos2(x0, y0 + 6.0), pos2(x0, rect.bottom() + 4.0)], spine);
    painter.line_segment([pos2(x0 + 6.0, y0), pos2(x0 + 29.0, y0)], spine);
    let corner: Vec<egui::Pos2> = (0..=6).map(|i| {
        let a = std::f32::consts::PI * (1.0 + 0.5 * i as f32 / 6.0);
        pos2(x0 + 6.0 + 6.0 * a.cos(), y0 + 6.0 + 6.0 * a.sin())
    }).collect();
    painter.add(egui::Shape::line(corner, spine));
    let mut x = left + 56.0;
    let cut = |text: String, font: FontId, color: Color32, x: f32| {
        let mut job = egui::text::LayoutJob::simple_singleline(text, font, color);
        job.wrap = egui::text::TextWrapping::truncate_at_width((rect.right() - x - 12.0).max(10.0));
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let Some(q) = q.map(rows::Quote::read) else {
        let g = cut(i18n::tr("mensagem anterior").into(), ds::italic(14.0), p.muted_fg, x);
        painter.galley(pos2(x, y0 - g.size().y / 2.0), g, p.muted_fg);
        return resp;
    };
    let tile = egui::Rect::from_min_size(pos2(x, y0 - 8.0), Vec2::splat(16.0));
    match q.face() {
        rows::Face::Call => {
            painter.circle_filled(tile.center(), 8.0, p.muted);
            icons::paint(painter, tile, Icon::Phone, 10.0, p.muted_fg);
        }
        rows::Face::Vibe => {
            painter.rect_filled(tile, radius::XS, theme::agent_glyph("gemini", p).1);
            painter.text(tile.center(), egui::Align2::CENTER_CENTER, "✦", FontId::proportional(8.0), Color32::WHITE);
        }
        rows::Face::Bot(b) => paint_bot(ui, tile, &room.room_id, &b, p),
        rows::Face::Agent(kind) => {
            // the agent's own picture when it has one, else its tile (web Avatar kind "agent", 2xs), as its row's:
            // never its person's face
            let pic = mention::agent_picture(&room.room_id, q.agent_id());
            if !pic.is_some_and(|pic| avatar::paint_picture(ui.ctx(), painter, tile, &pic, 4.0)) {
                let (glyph, bg, fg) = theme::agent_glyph(&kind, p);
                painter.rect_filled(tile, 4.0, bg);
                painter.text(tile.center(), egui::Align2::CENTER_CENTER, glyph, FontId::proportional(9.0), fg);
            }
        }
        rows::Face::Person(email) => {
            avatar::paint(ui.ctx(), painter, tile, &email);
        }
    }
    x += 20.0;
    let (name, agent) = q.author();
    let ink = agent.map_or(p.foreground.gamma_multiply(0.8), |kind| theme::agent_name(&kind, p));
    let n = painter.layout_no_wrap(name, semibold(14.0), ink);
    let nw = n.size().x;
    painter.galley(pos2(x, y0 - n.size().y / 2.0), n, ink);
    x += nw + 4.0;
    let g = cut(q.snippet(), FontId::proportional(14.0), snippet_fg, x);
    painter.galley(pos2(x, y0 - g.size().y / 2.0), g, snippet_fg);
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
    painter.circle_filled(mc, 5.0, theme::agent_glyph("claude", p).1);
    painter.text(mc, egui::Align2::CENTER_CENTER, "✻", FontId::proportional(6.0), Color32::WHITE);
    painter.circle_filled(check.center(), 9.0, p.background);
    painter.circle_filled(check.center(), 7.0, p.muted);
    painter.text(check.center(), egui::Align2::CENTER_CENTER, "✓", bold(8.0), p.muted_fg);
    fc.x - 12.0
}

/// Who is working here (web Chat.svelte `data-chat-working`), in the first agent's colour, a full block like its tile:
/// one squircle per kind of agent (two Claudes are one ✻) with the people they work for on its corner, the names, "está
/// trabalhando nisso" (or "em <thread>", a link, when the work moved to a thread; or "está fazendo: <task> · k de n"
/// when a task of the thread is in doing, `doing`: thread 99c40a62), and the mark turning at the end.
/// The thread to open when its link was clicked.
fn working_banner(ui: &mut egui::Ui, w: &[live_ui::Worker], doing: Option<(&api::Task, usize, usize)>, row_w: f32, p: &Palette, hits: &mut probe::Hits) -> Option<String> {
    let first = w.first()?;
    let (glyph, bg, fg) = theme::agent_glyph(&first.kind, p);
    let mut marks: Vec<&'static str> = vec![];
    for x in w {
        let g = theme::agent_mark(&x.kind);
        if !marks.contains(&g) {
            marks.push(g);
        }
    }
    marks.truncate(3);
    let mut people: Vec<&str> = vec![];
    for x in w {
        if !people.contains(&x.email.as_str()) {
            people.push(&x.email);
        }
    }
    people.truncate(4);
    // the work moved to one thread (all of them there): its title, a link
    let moved = first.epic.clone().filter(|e| w.iter().all(|x| x.epic.as_ref() == Some(e)));
    let names = w.iter().map(|x| x.label.as_str()).collect::<Vec<_>>().join(", ");
    let doing = doing.filter(|_| moved.is_none());
    let verb = match (&moved, doing.is_some(), w.len()) {
        (Some(_), _, 1) => i18n::tr("está trabalhando em"),
        (Some(_), _, _) => i18n::tr("estão trabalhando em"),
        (None, true, 1) => i18n::tr("está fazendo:"),
        (None, true, _) => i18n::tr("estão fazendo:"),
        (None, false, 1) => i18n::tr("está trabalhando nisso"),
        (None, false, _) => i18n::tr("estão trabalhando nisso"),
    };
    ui.add_space(16.0);
    let stack_w = 32.0 + 26.0 * (marks.len() - 1) as f32;
    // the people's faces push the text right (10 per face after the first, as `text_at`): its width gives that back
    let shift = if people.len() > 1 { 10.0 * (people.len() - 1) as f32 } else { 0.0 };
    let text_w = (row_w - 24.0 - 16.0 - stack_w - 12.0 - shift - 12.0 - 14.0 - 16.0).max(40.0);
    let font = semibold(14.0);
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = text_w;
    job.append(&format!("{names} {verb}"), 0.0, egui::TextFormat::simple(font.clone(), fg));
    let link_from = job.text.len();
    if let Some((_, title)) = &moved {
        job.append(" ", 0.0, egui::TextFormat::simple(font.clone(), fg));
        let mut f = egui::TextFormat::simple(md::bold(14.0), fg);
        f.underline = Stroke::new(1.0, fg.gamma_multiply(0.4));
        job.append(title, 0.0, f);
    }
    if let Some((task, k, n)) = doing {
        // the task semibold, its place in the list normal and a little faded (web ChatWorking `data-working-task`)
        job.append(" ", 0.0, egui::TextFormat::simple(font.clone(), fg));
        job.append(&task.title, 0.0, egui::TextFormat::simple(md::bold(14.0), fg));
        let place = i18n::trf("{n} de {total}", &[("n", &k.to_string()), ("total", &n.to_string())]);
        job.append(&format!(" · {place}"), 0.0, egui::TextFormat::simple(FontId::proportional(14.0), fg.gamma_multiply(0.8)));
    }
    let g = ui.fonts_mut(|f| f.layout_job(job));
    let (rect, _) = ui.allocate_exact_size(vec2(row_w, (g.size().y + 24.0).max(56.0)), Sense::hover());
    let rect = rect.shrink2(vec2(12.0, 0.0));
    let painter = ui.painter().clone();
    painter.rect_filled(rect, radius::SURFACE, bg);
    let tile0 = pos2(rect.left() + 16.0, rect.center().y - 16.0);
    for (i, g) in marks.iter().enumerate() {
        // -space-x-1.5
        let tile = egui::Rect::from_min_size(tile0 + vec2(26.0 * i as f32, 0.0), Vec2::splat(32.0));
        painter.rect_filled(tile, radius::CONTROL, bg);
        painter.rect_filled(tile, radius::CONTROL, fg.gamma_multiply(0.15));
        painter.text(tile.center(), egui::Align2::CENTER_CENTER, *g, FontId::proportional(16.0), fg);
    }
    // the people (2xs, ringed in the block's colour) on the last tile's corner: -mb-1 -ml-2.5, -space-x-1.5
    let stack_right = tile0.x + stack_w;
    for (i, email) in people.iter().enumerate() {
        let c = pos2(stack_right - 10.0 + 8.0 + 10.0 * i as f32, tile0.y + 32.0 + 4.0 - 8.0);
        painter.circle_filled(c, 10.0, fg);
        avatar::paint(ui.ctx(), &painter, egui::Rect::from_center_size(c, Vec2::splat(16.0)), email);
    }
    let text_at = pos2(stack_right + 12.0 + if people.len() > 1 { 10.0 * (people.len() - 1) as f32 } else { 0.0 }, rect.center().y - g.size().y / 2.0);
    let mut go = None;
    if let Some((id, _)) = &moved {
        // the link's rows of glyphs: its hit area
        let mut link = egui::Rect::NOTHING;
        let mut at = 0;
        for row in &g.rows {
            for glyph in &row.glyphs {
                if at > link_from {
                    link = link.union(glyph.logical_rect().translate(row.pos.to_vec2() + text_at.to_vec2()));
                }
                at += glyph.chr.len_utf8();
            }
            if row.ends_with_newline {
                at += 1;
            }
        }
        if link.is_positive() {
            let r = ui.interact(link, ui.id().with(("working_epic", id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            hits.insert("working_epic".into(), link);
            if r.clicked() {
                go = Some(id.clone());
            }
        }
    }
    painter.galley(text_at, g, fg);
    let t = ui.input(|i| i.time);
    if live_ui::spin_mark(&painter, pos2(rect.right() - 16.0 - 7.0, rect.center().y), 14.0, glyph, fg, t) {
        ds::motion::loop_frame(ui.ctx());
    }
    hits.insert("chat_working".into(), rect);
    go
}

/// A box at the thread's end (web Chat.svelte `data-chat-end`, `data-chat-production`): mx-3, `top` above it, rounded
/// surface with an edge, p-4: the line in medium 14, then a note in 14 muted (space-y-1; the app's text is 14).
fn end_card(ui: &mut egui::Ui, title: &str, note: Option<&str>, top: f32, title_end: f32, row_w: f32, p: &Palette) -> egui::Rect {
    ui.add_space(top);
    let inner = row_w - 24.0 - 32.0 - 2.0;
    // `title_end`: room kept right of the title for a button in the corner (the web's `pr-8`)
    let t = ui.fonts_mut(|f| f.layout(title.to_string(), semibold(14.0), p.foreground, inner - title_end));
    let n = note.map(|n| ui.fonts_mut(|f| f.layout(n.to_string(), FontId::proportional(14.0), p.muted_fg, inner)));
    let h = 32.0 + 2.0 + t.size().y.max(20.0) + n.as_ref().map_or(0.0, |n| 4.0 + n.size().y.max(20.0));
    let (rect, _) = ui.allocate_exact_size(vec2(row_w, h), Sense::hover());
    let rect = rect.shrink2(vec2(12.0, 0.0));
    let painter = ui.painter();
    painter.rect_filled(rect, radius::SURFACE, p.background);
    painter.rect_stroke(rect, radius::SURFACE, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    let mut y = rect.top() + 17.0;
    let th = t.size().y.max(20.0);
    painter.galley(pos2(rect.left() + 17.0, y + (th - t.size().y) / 2.0), t, p.foreground);
    y += th + 4.0;
    if let Some(n) = n {
        let nh = n.size().y.max(20.0);
        painter.galley(pos2(rect.left() + 17.0, y + (nh - n.size().y) / 2.0), n, p.muted_fg);
    }
    rect
}

/// A small line's time (web Message.svelte `day`): the time today, else "3 de dez. 17:48" ("Dec 3, 17:48").
fn notice_day(t: &DateTime<Local>, today: chrono::NaiveDate) -> String {
    notice_day_in(t, today, i18n::english())
}

fn notice_day_in(t: &DateTime<Local>, today: chrono::NaiveDate, en: bool) -> String {
    let hhmm = t.format("%H:%M");
    if t.date_naive() == today {
        return hhmm.to_string();
    }
    let i = t.month0() as usize;
    if en {
        const EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        format!("{} {}, {hhmm}", EN[i], t.day())
    } else {
        const PT: [&str; 12] = ["jan.", "fev.", "mar.", "abr.", "mai.", "jun.", "jul.", "ago.", "set.", "out.", "nov.", "dez."];
        format!("{} de {} {hhmm}", t.day(), PT[i])
    }
}

/// A reminder's name is bold and followed by a space ("**daily** Bom dia"): the summary keeps it.
fn bold_gap(text: &str) -> bool {
    notices::reminder_parts(text).0.is_some()
}

/// The web's day divider (Chat.svelte `data-day-divider`): a rule, the day in 12 px medium muted, a rule. Nothing
/// under it: its my-3 collapses into the next message's mt-5 (`lead_space`).
fn day_divider(ui: &mut egui::Ui, label: &str, p: &Palette) -> egui::Rect {
    ui.add_space(divider_above());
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
    rect
}

/// "N mensagens não lidas" (web UnreadDivider.svelte): my-3, a brand line each side of a card pill (px-3 py-1, 12 px
/// semibold, shadow-edge). Its box: where a thread opens.
fn unread_divider(ui: &mut egui::Ui, label: &str, p: &Palette) -> egui::Rect {
    ui.add_space(12.0);
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
    ui.add_space(12.0);
    let text = ui.painter().layout_no_wrap(label.to_string(), semibold(12.0), p.foreground);
    let pill = Rect::from_center_size(rect.center(), vec2(text.size().x + 24.0, 24.0));
    let (x0, x1) = (rect.left() + 12.0, rect.right() - 12.0);
    let y = rect.center().y.round() + 0.5;
    let dark = ds::is_dark(ui.ctx());
    let line = if dark { p.brand } else { p.brand.gamma_multiply(0.45) };
    ui.painter().line_segment([pos2(x0, y), pos2(pill.left() - 12.0, y)], Stroke::new(1.0, line));
    ui.painter().line_segment([pos2(pill.right() + 12.0, y), pos2(x1, y)], Stroke::new(1.0, line));
    for s in ds::elevation::surface(pill, 12.0, p.card, None, &ds::elevation::edge(dark, ds::colors(ui.ctx()))) {
        ui.painter().add(s);
    }
    ui.painter().galley(pill.center() - text.size() / 2.0, text, p.foreground);
    rect
}

/// A round 40 px button over the chat (web JumpToLatest.svelte ROUND: outline, shadow-md) with an icon or a glyph,
/// its label as tooltip and accessible name, and a brand count badge at its top right (COUNT).
fn round_button(ui: &mut egui::Ui, rect: Rect, id: &str, glyph: Result<Icon, &str>, label: &str, badge: Option<String>, p: &Palette) -> egui::Response {
    let resp = ui.interact(rect, ui.id().with(id), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(label);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    let dark = ds::is_dark(ui.ctx());
    let colors = ds::colors(ui.ctx());
    let painter = ui.painter();
    let fill = if resp.hovered() { p.accent } else { p.background };
    for s in ds::elevation::surface(rect, rect.width() / 2.0, fill, Some(p.border), &ds::elevation::edge_raised(dark, colors)) {
        painter.add(s);
    }
    match glyph {
        Ok(icon) => icons::paint(painter, Rect::from_center_size(rect.center(), Vec2::splat(18.0)), icon, 18.0, p.foreground),
        Err(text) => {
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, text, semibold(16.0), p.foreground);
        }
    }
    if let Some(b) = badge {
        let text = painter.layout_no_wrap(b, semibold(11.0), colors.brand_foreground);
        let w = (text.size().x + 8.0).max(18.0);
        let r = Rect::from_min_size(pos2(rect.right() + 6.0 - w, rect.top() - 6.0), vec2(w, 18.0));
        painter.rect_filled(r.expand(2.0), radius::FULL, p.background); // ring-2 ring-background
        painter.rect_filled(r, radius::FULL, p.brand);
        painter.galley(r.center() - text.size() / 2.0, text, colors.brand_foreground);
    }
    resp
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

fn lead_of(new_day: bool, continues: bool) -> Lead {
    if new_day {
        Lead::Day
    } else if continues {
        Lead::Run
    } else {
        Lead::Group
    }
}

/// The last block above the row under a message (web Message.svelte: text, `data-message-attachments` or
/// `data-interactive-state`, `data-thread-card`).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Under {
    Text,
    Media,
    ThreadCard,
}

/// The space added above the row under a message, after the body's 4 px item spacing (decocms/chat#1036): none under
/// text (the body drops its space-y margin: the chips and faces hug the text), mt-2 under files, a card, choices or a
/// poll, mt-1.5 under a thread card.
fn under_row_gap(under: Under) -> f32 {
    match under {
        Under::Text => -4.0,
        Under::Media => ds::sp(2.0) - 4.0,
        Under::ThreadCard => ds::sp(1.5) - 4.0,
    }
}

/// The space under a message's body that ends in a card, choices or a poll (`block_last`) when no row is under it
/// (`row`): pb-2 (web Message.svelte, deco.chat thread 0f346c0a). The same author's next message has no space of its
/// own (pt-0), so without it its first line touched the buttons. With the row, the row's mt-2 is that space; under text
/// nothing changes: no `add_space` at all there, since even `add_space(0.0)` takes the body's trailing 4 px item
/// spacing into its height (egui `Layout::advance_cursor`).
fn add_under_block_pad(ui: &mut egui::Ui, block_last: bool, row: bool) {
    if block_last && !row {
        ui.add_space(ds::sp(2.0) - 4.0); // the body's 4 px item spacing is already in the cursor
    }
}

/// (space above the row, the row's own top padding): a group starts 24 px below the previous message (mt-5 + pt-1),
/// a follow-up right under it (pt-0: its first line one 24 px line after the last one before it, decocms/chat#1036); under a day divider its my-3 collapses into the message's mt-5, so the name is 24 px
/// under the rule's line too.
fn lead_space(lead: Lead) -> (f32, f32) {
    match lead {
        Lead::Day | Lead::Group => (ds::sp(5.0), ds::sp(1.0)),
        Lead::Run => (0.0, 0.0),
    }
}

/// The space above a day divider: my-3.
fn divider_above() -> f32 {
    ds::sp(3.0)
}

/// The space above a conversation shorter than the viewport, so it sits at the foot (web Chat.svelte `mt-auto`).
/// Nothing until its height is known.
fn foot_pad(view_h: f32, content_h: f32) -> f32 {
    if content_h <= 0.0 { 0.0 } else { (view_h - content_h).max(0.0) }
}

/// The wheel no scroll area took this pass, with the pointer on the message list `list`: something over the list held
/// the pointer (a row's hover bar, the "Visto por" popover that opens on the faces, a menu), its layer on top, so the
/// list's ScrollArea let the wheel go and the scroll stopped dead under it (Gui, Dec 2026). The list takes it next pass,
/// as a page scrolls on under a popover; a popover that scrolls itself keeps its wheel. Never under a dialog.
fn wheel_left(ctx: &egui::Context, list: Option<egui::Rect>) -> f32 {
    let over = ctx.pointer_hover_pos().is_some_and(|q| list.is_some_and(|r| r.contains(q)));
    if !over || ctx.memory(|m| m.top_modal_layer()).is_some() { 0.0 } else { ctx.input(|i| i.smooth_scroll_delta.y) }
}

/// The list (its content's `ui`, after its rows) takes `wheel_left`'s wheel. Last: a scroll area drawn in a row (the
/// "Visto por" popover's list) would take it first; and as a scroll delta, so a list stuck to its end lets go.
fn take_wheel_left(ui: &egui::Ui, left: f32) {
    if left != 0.0 {
        ui.scroll_with_delta_animation(vec2(0.0, left), egui::style::ScrollAnimation::none());
    }
}

/// Same rule as web/features/chat/model.ts: same author, kind and tag, < 5 min, not a reply.
fn continues(a: &Message, b: &Message) -> bool {
    let close = match (local_time(&a.at), local_time(&b.at)) {
        (Some(x), Some(y)) => (y - x).num_seconds() < 300,
        _ => false,
    };
    a.from == b.from
        && a.by_agent == b.by_agent
        && a.tag == b.tag
        && close
        && b.reply_to.is_none()
        && b.card.is_none()
        // in the Inbox, chat's official notice and chat's summary are two lines, each with its own pill (decocms/chat#1379)
        && inbox_chat::is_notice(&a.from, a.client_id.as_deref()) == inbox_chat::is_notice(&b.from, b.client_id.as_deref())
}

/// The messages of a thread as unread.rs reads them (web chat-viewport/controller.ts): yours is what you wrote, not
/// your agent (controller.ts `mine`).
fn unread_marks(room: &Room, msgs: &[&Message], me: &str) -> Vec<unread::Mark> {
    msgs.iter()
        .map(|m| unread::Mark {
            id: m.id,
            mine: !m.by_agent && person(&m.from).1 == me,
            mention: notices::kind(m) == notices::Kind::Regular && rows::mentions_me(m, room, me),
        })
        .collect()
}

/// You follow a thread (its card's "N novas"; web room-sidebar/inbox.ts `followsThread`, decocms/chat#1615): it is
/// open, you did not dismiss it, and you made it, you wrote there, your agent wrote there or you were @mentioned there
/// (its first message too). The room sidebar's "Pra você" rule without the waits, from the lines the app has and the
/// live room's `forYou` (the room open read every message of the thread).
fn follows_thread(room: &Room, e: &Epic, me: &str) -> bool {
    if me.is_empty() || e.archived || e.done || e.status == "done" || e.status == "dismissed" || room.dismissed(&e.id) {
        return false;
    }
    if e.owner.as_deref().is_some_and(|o| person(o).1 == me) || room.live.as_ref().and_then(|l| l.for_you.get(&e.id)).is_some_and(|w| !w.is_empty()) {
        return true;
    }
    let origin = e.from_message_id.and_then(|id| room.messages.iter().find(|m| m.id == id)).filter(|m| m.epic_id.as_deref() != Some(e.id.as_str()));
    room.messages.iter().filter(|m| m.epic_id.as_deref() == Some(e.id.as_str())).chain(origin).filter(|m| !m.deleted).any(|m| {
        let author = person(&m.from).1;
        author == me || rows::mentions_me(m, room, me)
    })
}

/// The card of a thread under the message it came from (web ThreadCards.svelte: a Button variant="outline", the body's
/// width, p-3 gap-3 rounded-xl): its owner, its title, what `rows::card_line` says and an arrow. A pending broadcast's
/// card for its recipient also has "Marcar como feito" (or "Ciente") at its foot (pb-12, the button bottom-3 left-14,
/// decocms/chat#1449): its response is the second one. The sender has none.
fn thread_card(ui: &mut egui::Ui, room: &Room, e: &Epic, news: usize, p: &Palette) -> (egui::Response, Option<egui::Response>) {
    let w = ui.available_width();
    let text_w = w - 2.0 * 12.0 - 32.0 - 16.0 - 2.0 * 12.0;
    let line = |text: String, font: FontId, height: f32, color: Color32, wrap: f32| {
        let mut job = egui::text::LayoutJob::simple(text, font, color, wrap);
        job.sections[0].format.line_height = Some(height);
        ui.fonts_mut(|f| f.layout_job(job))
    };
    // "N novas" at the end of the title's line, for a thread you follow (web ThreadCards.svelte, decocms/chat#1615:
    // the DS Badge `lime` `sm`, its text `brand-lime-text`; the title takes the rest, gap-2)
    let pill = (news > 0).then(|| {
        ds::badge::Badge::new(unread::news_label(news)).variant(ds::badge::Variant::Brand).size(ds::badge::Size::Sm).text_color(ds::colors(ui.ctx()).brand_lime_text)
    });
    let pill_w = pill.as_ref().map_or(0.0, |b| b.size_in(ui.painter()).x + 8.0);
    let title = line(e.title.clone(), semibold(14.0), 20.0, p.foreground, (text_w - pill_w).max(40.0));
    let line = |text: String, font: FontId, height: f32, color: Color32| line(text, font, height, color, text_w);
    // a broadcast's thread (in a DM, this card is the way into it): "Comunicado · prazo … · pendente" on a line of its
    // own, and the sender's face (the thread has no owner), as the web's ThreadCards
    let me = room.live.as_ref().map(|l| l.me.as_str()).unwrap_or("");
    let bc = broadcast::card(e, me);
    let bc_line = bc.as_ref().map(|c| line(broadcast::thread_card_line(c, i18n::english()), ds::meta(), 16.0, p.muted_fg));
    let small = line(if bc.is_some() { rows::replies_line(room, e) } else { rows::card_line(room, e) }, ds::meta(), 16.0, p.muted_fg);
    let bc_h = bc_line.as_ref().map_or(0.0, |g| g.size().y);
    let text_h = title.size().y + bc_h + small.size().y;
    let done_button = bc.as_ref().filter(|c| c.mine && !c.done);
    let (full, resp) = ui.allocate_exact_size(vec2(w, text_h.max(32.0) + 24.0 + if done_button.is_some() { 36.0 } else { 0.0 }), Sense::click());
    ds::name(&resp, &e.title);
    // the card's lines, face and arrow sit in its top part; the button takes the 36 added at its foot
    let r = egui::Rect::from_min_size(full.min, vec2(w, text_h.max(32.0) + 24.0));
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let (c, dark) = (ds::colors(ui.ctx()), ds::is_dark(ui.ctx()));
    let look = ds::button::look(ds::button::Variant::Outline, resp.hovered(), false, c, dark);
    // the hover's fill is see-through in the dark: over the room, as a browser paints it
    ui.painter().extend(ds::elevation::surface(full, radius::XL, look.fill, None, &ds::elevation::edge(dark, c)));
    let owner = egui::Rect::from_center_size(pos2(r.left() + 12.0 + 16.0, r.center().y), Vec2::splat(32.0));
    let face = bc.as_ref().map(|c| c.sender.clone()).unwrap_or_else(|| person(e.owner.as_deref().unwrap_or("")).1);
    avatar::paint(ui.ctx(), ui.painter(), owner, &face);
    let (x, y) = (owner.right() + 12.0, r.center().y - text_h / 2.0);
    let mut below = y + title.size().y;
    ui.painter().galley(pos2(x, y + ds::half_leading(&title)), title, p.foreground);
    if let Some(b) = pill {
        // items-start mt-px: its top 1 px under the title's line top (20 px line, 18 px pill: centred on it)
        let size = b.size_in(ui.painter());
        let at = egui::Rect::from_min_size(pos2(x + text_w - size.x, y + 1.0), size);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(at).layout(Layout::left_to_right(Align::Min)));
        let r = child.add(b);
        parity::mark(ui, "thread.card.news", r.rect);
    }
    if let Some(g) = bc_line {
        let h = g.size().y;
        ui.painter().galley(pos2(x, below + ds::half_leading(&g)), g, p.muted_fg);
        below += h;
    }
    ui.painter().galley(pos2(x, below + ds::half_leading(&small)), small, p.muted_fg);
    let arrow = egui::Rect::from_center_size(pos2(r.right() - 12.0 - 8.0, r.center().y), Vec2::splat(16.0));
    icons::paint(ui.painter(), arrow, Icon::ArrowRight, 16.0, p.muted_fg);
    parity::mark(ui, "thread.card", full);
    // beside the card's button, not in it (added after it, so it takes the click over the card)
    let done = done_button.map(|c| {
        let at = egui::Rect::from_min_max(pos2(full.left() + 56.0, full.bottom() - 12.0 - 32.0), pos2(full.right() - 12.0, full.bottom() - 12.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(at).layout(Layout::left_to_right(Align::Center)));
        let b = child.add(ds::button::Button::new(broadcast::done_label(c.mode, i18n::english())).leading(Icon::Check).size(ds::button::Size::Sm));
        parity::mark(ui, "thread.card.done", b.rect);
        b
    });
    (resp, done)
}

/// The side pane as you left it, for the next launch: its dragged width, open or closed, Doc or Pessoas.
fn save_pane(app: &App, storage: &mut dyn eframe::Storage) {
    if app.doc_dragged && app.doc_w >= DOC_MIN {
        storage.set_string(DOC_W_KEY, format!("{}", app.doc_w.round()));
    }
    storage.set_string(DOC_CLOSED_KEY, if app.show_doc { "0" } else { "1" }.into());
    storage.set_string(RESTING_PANE_KEY, if app.resting_people { "people" } else { "doc" }.into());
}

/// The pane a newly opened room shows (web controller.ts: `restingPane`): Pessoas or the doc, the two remembered; a
/// search, the agent browser or an app keeps its own rule. Arquivos, Apps, Lembretes and a file are left behind.
fn resting_side(side: Option<panels::Side>, people: bool) -> Option<panels::Side> {
    use panels::Side;
    match side {
        Some(Side::Files | Side::Apps | Side::Reminders | Side::File(_)) | None | Some(Side::People) => people.then_some(Side::People),
        other => other,
    }
}

/// A saved doc width (web storedDocumentWidth): a number, rounded; anything else is none.
fn stored_doc_w(v: &str) -> Option<f32> {
    v.trim().parse::<f32>().ok().filter(|w| w.is_finite() && *w > 0.0).map(f32::round)
}

/// A room's search after its sidebar field (the words) changed: the person picked in the Search pane stays while the
/// field is open; closing the field ends the whole search.
fn room_search_filter(f: &convo_search::Filter, words: &str, open: bool) -> convo_search::Filter {
    if !open {
        return convo_search::Filter::default();
    }
    convo_search::Filter { text: words.to_string(), person: f.person.clone() }
}

/// What the access page's buttons ask (web RoomStatus).
#[derive(Clone, Copy, Debug, PartialEq)]
enum AccessAct {
    /// "Verificar acesso de novo": read the room again, now.
    Retry,
    /// "suas salas": the home.
    Home,
    /// Asking to join stays on the web (its page has the invite and request flows).
    Browser,
}

/// Whether a refusal means you were removed (web root-room `removed`): the room was open here and is no more, or it
/// already said so and refused again. A link to a room you never had is `unavailable` ("Sem acesso").
fn removed_from(had_room: bool, said_removed: bool) -> bool {
    had_room || said_removed
}

/// A room that refused you: the web's RoomStatus. Removed: "Você foi removido desta sala." and "suas salas". No
/// access: "Sem acesso a esta sala. Peça para alguém de dentro te convidar.", "Verificar acesso de novo" (reads the
/// room again, no relaunch) and "suas salas"; the desktop adds "Pedir acesso no navegador", since asking to join is the
/// web's page.
fn no_access_ui(ui: &mut egui::Ui, removed: bool, p: &Palette) -> Option<AccessAct> {
    let mut act = None;
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() / 2.0 - 90.0).max(24.0));
        let (r, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
        icons::paint(ui.painter(), r, Icon::Lock, 28.0, p.muted_fg);
        ui.add_space(12.0);
        let title = if removed { "Você foi removido desta sala." } else { "Sem acesso a esta sala. Peça para alguém de dentro te convidar." };
        ui.label(RichText::new(i18n::tr(title)).size(16.0).color(p.foreground).strong());
        ui.add_space(16.0);
        if !removed {
            if ui.add(ds::button::Button::new(i18n::tr("Verificar acesso de novo")).variant(ds::button::Variant::Outline)).clicked() {
                act = Some(AccessAct::Retry);
            }
            ui.add_space(8.0);
            if ui.add(ds::button::Button::new(i18n::tr("Pedir acesso no navegador")).variant(ds::button::Variant::Ghost)).clicked() {
                act = Some(AccessAct::Browser);
            }
            ui.add_space(8.0);
        }
        if ui.add(ds::button::Button::new(i18n::tr("suas salas")).variant(ds::button::Variant::Ghost)).clicked() {
            act = Some(AccessAct::Home);
        }
    });
    act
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
    let args: Vec<String> = std::env::args().collect();
    // `deco-chat-desktop --apply-update …`: the update's helper (updater.rs), started by the app it replaces; no window
    if args.get(1).is_some_and(|a| a == "--apply-update") {
        std::process::exit(updater::run_helper(&args[2..]));
    }
    #[cfg(unix)]
    log_to_file();
    // `deco-chat-desktop post <room> <thread> <text>`: smoke test of the post path, no window.
    // `deco-chat-desktop post-me <room> <thread> <text>`: the same, as the person (logs in on first use).
    if args.len() == 5 && args[1] == "post-me" {
        let origin = person_origin(&Client::from_cli_session().map(|c| c.origin).unwrap_or_else(|_| "https://chat.decocms.com".into()));
        let r = person::with(&origin, |p| p.post(&args[2], &args[3], &args[4], &[]));
        println!("{}", r.map(|_| "ok".to_string()).unwrap_or_else(|e| format!("erro: {e:#}")));
        return Ok(());
    }
    // `deco-chat-desktop logout`: forget the person session of this server (its file).
    if args.len() == 2 && args[1] == "logout" {
        let origin = person_origin(&Client::from_cli_session().map(|c| c.origin).unwrap_or_else(|_| "https://chat.decocms.com".into()));
        // whose rooms these are, asked before the session goes (offline: the app clears the account it shows)
        let me = person::with(&origin, |pe| pe.get("/api/me")).ok().and_then(|v| v["email"].as_str().map(String::from));
        // the file goes and the server revokes the session (the app's "Sair da conta" does the same)
        Person::logout(&origin);
        // that account's rooms leave this device (web replica: one per account, cleared on sign-out); the app, open now
        // or started later, drops its rail and doesn't write them back (rooms::signed_out)
        rooms::sign_out(me.as_deref());
        println!("ok");
        return Ok(());
    }
    // `deco-chat-desktop call-engine` (cargo feature `calls` only): builds an SFU-shaped PeerConnection, prints its offer.
    #[cfg(feature = "calls")]
    if args.len() == 2 && args[1] == "call-engine" {
        if let Err(e) = call::media::engine_check() {
            println!("erro: {e:#}");
            std::process::exit(1);
        }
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
    // `decochat://…`: the OS opened a link to a room (the installers register the scheme: deco.chat.wxs)
    let link = args.iter().skip(1).map(String::as_str).find(|a| applinks::from_scheme(a).is_some());
    #[cfg(windows)]
    if !scripted && win::already_running(link) {
        return Ok(());
    }
    if let Some(l) = link.and_then(applinks::from_scheme) {
        applinks::opened(l);
    }
    #[cfg(target_os = "macos")]
    mac::url_events_start();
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
/// Shift in a shortcut's hint, after MOD_KEY: ⌘⇧D, Ctrl+Shift+D.
pub(crate) const SHIFT_KEY: &str = if cfg!(target_os = "macos") { "⇧" } else { "Shift+" };

/// A URL in the default browser: `open` (macOS), `xdg-open` (Linux), Windows' URL handler (not `cmd /c start`,
/// which would read a `&` in the URL as its own).
/// Hands `url` (or a local path) to the system, without waiting on it on this thread (the opener is reaped on its own).
pub(crate) fn open_url(url: &str) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    let mut cmd = std::process::Command::new("open");
    #[cfg(windows)]
    let mut cmd = std::process::Command::new("rundll32");
    #[cfg(windows)]
    cmd.arg("url.dll,FileProtocolHandler");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = std::process::Command::new("xdg-open");
    let mut child = cmd.arg(url).spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// `--menu-bar` or DECO_START_HIDDEN=1: start in the menu bar only (the login LaunchAgent). Any other launch shows
/// the window.
fn start_hidden() -> bool {
    std::env::args().any(|a| a == "--menu-bar") || std::env::var("DECO_START_HIDDEN").as_deref() == Ok("1")
}

/// The window and Dock icon, decoded once at start (256 px PNG embedded in the binary).
pub(crate) fn app_icon() -> egui::IconData {
    let img = image::load_from_memory(include_bytes!("../assets/icon.png")).expect("assets/icon.png").into_rgba8();
    let (width, height) = img.dimensions();
    egui::IconData { rgba: img.into_raw(), width, height }
}

#[cfg(test)]
mod inbox_lines_tests {
    use super::{Epic, HashMap, HashSet, LastWho, Message, Room, inbox_lines};

    /// Each row gets its own thread's lines (grouped once, not filtered per thread): the face of whoever wrote first, the
    /// newest line's preview, and nothing for a thread without lines.
    #[test]
    fn each_row_reads_its_own_threads_lines() {
        let msg = |id, thread: &str, from: &str, text: &str| Message { id, epic_id: Some(thread.into()), from: from.into(), text: text.into(), ..Default::default() };
        let epic = |id: &str| serde_json::from_value::<Epic>(serde_json::json!({"id": id, "title": id})).expect("an epic");
        let room = Room {
            room_id: "r".into(),
            epics: vec![epic("a"), epic("b"), epic("c")],
            messages: vec![msg(1, "a", "bia@x.test", "um"), msg(2, "b", "caio@x.test", "dois"), msg(3, "a", "ana@x.test", "três"), msg(4, "main", "bia@x.test", "oi")],
            ..Default::default()
        };
        let lines = inbox_lines(&room, "ana@x.test", &[], &HashSet::new(), &HashMap::new());
        let got: Vec<(&str, &str, Option<&str>)> = lines.iter().map(|l| (l.id.as_str(), l.face.as_str(), l.last.as_ref().map(|(_, t)| t.as_str()))).collect();
        assert_eq!(got, [("a", "bia@x.test", Some("três")), ("b", "caio@x.test", Some("dois")), ("c", "", None)]);
        assert!(matches!(lines[0].last, Some((LastWho::You, _))));
    }

    /// The sidebar builds every thread's row on every frame: each line is parsed (@mentions, the last one's preview) once,
    /// not once a frame (the code review room, ~2,000 threads, spent most of each frame re-parsing them), and again only
    /// when its text changes.
    #[test]
    fn row_lines_parse_once() {
        let epic = |id: String| serde_json::from_value::<Epic>(serde_json::json!({"id": id, "title": id})).expect("an epic");
        let review = "## Review\n\n- **src/main.rs:120** `fn frame` lê a sala inteira; @bia veja [o PR](https://x.test).\n".repeat(8);
        let mut room = Room {
            room_id: "r".into(),
            epics: (0..2000).map(|i| epic(format!("t{i}"))).collect(),
            messages: (0..2000).map(|i| Message { id: 10_000 + i, epic_id: Some(format!("t{i}")), from: "bia@x.test".into(), text: review.clone(), ..Default::default() }).collect(),
            ..Default::default()
        };
        let parsed = || super::PARSED.with(std::cell::Cell::get);
        let handles = ["ana".to_string()];
        let lines = |room: &Room| inbox_lines(room, "ana@x.test", &handles, &HashSet::new(), &HashMap::new());
        let before = parsed();
        let first = lines(&room);
        assert_eq!(parsed() - before, 4000); // each line's @mentions and its preview (each line is a thread's last)
        for _ in 0..10 {
            lines(&room); // frames
        }
        assert_eq!(parsed() - before, 4000, "a frame parsed the rows' lines again");
        room.messages[7].text = "editada, @ana".into();
        let edited = lines(&room);
        assert_eq!(parsed() - before, 4002);
        assert_eq!(edited[7].last.as_ref().map(|(_, t)| t.as_str()), Some("editada, @ana"));
        assert!(edited[7].for_you && !first[7].for_you);
        assert_eq!(first[8].last.as_ref().map(|(_, t)| t.clone()), edited[8].last.as_ref().map(|(_, t)| t.clone()));
    }
}

#[cfg(test)]
mod doc_app_tests {
    use super::take_when_shown;

    /// An embed laid out off screen first (below the fold) keeps its HTML, and builds when it scrolls in.
    #[test]
    fn offscreen_doc_app_keeps_its_html() {
        let mut html = Some("<h1>Saúde e custos</h1>".to_string());
        assert!(take_when_shown(None, &mut html).is_none());
        assert!(html.is_some(), "off screen must not drop the HTML");
        let vis = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(10.0, 10.0));
        assert_eq!(take_when_shown(Some(vis), &mut html), Some((vis, "<h1>Saúde e custos</h1>".to_string())));
        assert!(html.is_none());
    }
}

#[cfg(test)]
mod wheel_tests {
    use super::{take_wheel_left, vec2, wheel_left};

    /// Gui, Dec 2026: scrolling the chat, the list stopped dead once a popover over it (the "Visto por" faces' popover,
    /// a row's hover bar) came under the pointer. The wheel nothing took goes to the list on the next pass.
    #[test]
    fn the_wheel_over_a_popover_on_the_list_scrolls_the_list() {
        let ctx = egui::Context::default();
        let at = egui::pos2(200.0, 200.0);
        let (mut left, mut list, mut last) = (0.0, egui::Rect::NOTHING, 0.0);
        let mut pass = |events: Vec<egui::Event>| {
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(400.0, 400.0))), events, ..Default::default() };
            let mut full = ctx.run_ui(input, |ui| {
                // the list at its end, as a room opens, as main.rs draws it
                let out = egui::ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
                    ui.allocate_space(vec2(300.0, 2000.0));
                    // a popover drawn from a row, with a list of its own (the "Visto por" faces')
                    egui::Area::new(egui::Id::new("popover")).order(egui::Order::Foreground).fixed_pos(at - vec2(50.0, 50.0)).show(ui.ctx(), |ui| {
                        egui::ScrollArea::vertical().max_height(100.0).show(ui, |ui| ui.allocate_space(vec2(100.0, 100.0)));
                    });
                    take_wheel_left(ui, std::mem::take(&mut left));
                });
                (list, last) = (out.inner_rect, out.state.offset.y);
            });
            full.textures_delta.clear();
            left = wheel_left(&ctx, Some(list));
            last
        };
        pass(vec![egui::Event::PointerMoved(at)]);
        let end = pass(vec![]);
        assert!(end > 1000.0, "the list starts at its end: {end}");
        let wheel = |phase, dy| egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, dy), phase, modifiers: Default::default() };
        pass(vec![wheel(egui::TouchPhase::Start, 0.0)]);
        for _ in 0..5 {
            pass(vec![wheel(egui::TouchPhase::Move, 6.0)]);
        }
        let offset = pass(vec![wheel(egui::TouchPhase::End, 0.0)]);
        assert!(end - offset > 20.0, "the list scrolled up under the popover: {end} → {offset}");
    }
}
