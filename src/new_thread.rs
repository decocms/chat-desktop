//! "Nova thread" (decocms/chat#1572, web app-navigation/NewThreadLauncher.svelte, newThreadLauncher.ts, newThread.ts;
//! approved mock v2, Viktor, deco.chat 9b945d22): one dialog for the whole app, in the middle of the window
//! (decocms/chat#1580).
//!
//! - Where it opens: the Inbox's + ("Nova mensagem", its first row "Nova thread" with ⌘N on its right), a room's +
//!   (the top bar of the room's list) and ⌘N (Ctrl+N off a Mac) from anywhere; on a Mac the web's ⌥⌘N works too.
//! - Room: from the Inbox and ⌘N, a picker at the header's right ("em [sala ⌄]"), starting on the room on screen,
//!   else the room you opened last; search, Recentes (the nine opened last, ⌘1…⌘9), Outras salas (by name), "atual".
//!   ⌘↑ / ⌘↓ step through the rooms from the field ("Agora em X"). From a room's +, the room is fixed: "Nova thread em
//!   X", no picker.
//! - Enter makes the thread with the text as its first message (`epic`, then `msg`) and opens it: beside the Inbox's
//!   list from the Inbox, in the room from a room. ⌘Enter makes it, closes, keeps you where you are, with "Thread
//!   criada em X · Abrir". Esc closes and keeps the draft (one per room, the Inbox's with its room) while the app runs.
//! - Its composer is the room's own (composer.rs `composer`, drawn here with `App::launching`), fed with the picked
//!   room: @ and # suggestions (its members, read from the room's copy; a room not read yet is read as you pick it),
//!   attachments up its upload route, emoji, Markdown, Enter / Shift+Enter. Not a poll: it needs a thread that is there.
//! - The @ list opens above the dialog, over the scrim, so it never covers the header; on a window under 720 px tall
//!   (no room above for its 256 px) it goes under the field, in the dialog (decocms/chat#1580, `Suggestions`).
//! - No ✻ (your agent) in the picker: the web has none either (/api/me does not say which rooms have your agent).

use crate::api::RoomRef;
use crate::ds::button::{Button, Size as BtnSize, Variant};
use crate::ds::dialog::Dialog;
use crate::ds::float::Align;
use crate::ds::radius;
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::jobs::{self, Job};
use crate::theme::Palette;
use crate::{App, View};
use egui::{Color32, Frame, Key, Margin, Modifiers, Rect, RichText, Sense, Stroke, Vec2, pos2, vec2};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// The recent rooms that ⌘1…⌘9 pick, in the picker's order (web RECENT_SLOTS).
pub const RECENT_SLOTS: usize = 9;

/// Where the launcher opens (web NewThreadTarget). `Room`: a room's + (the room is fixed; its own socket makes it).
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Inbox,
    Room { room: String, title: String },
}

impl Target {
    /// The draft's key (web draftKey): one per room, and the Inbox's.
    pub fn draft_key(&self) -> String {
        match self {
            Target::Room { room, .. } => format!("room:{room}"),
            Target::Inbox => "inbox".into(),
        }
    }
}

/// A room's "last news" (web `updated_at`): `last_activity` in ms.
fn updated(r: &RoomRef) -> i64 {
    r.last_activity.parse().unwrap_or(0)
}

/// The rooms a new thread can go to (web newThread.ts threadRooms): your rooms (`skip` leaves out DMs, group
/// conversations and the chat channel; never the smart Inbox), the one you opened last first, then by last news.
pub fn thread_rooms(rooms: &[RoomRef], skip: impl Fn(&str) -> bool) -> Vec<RoomRef> {
    let mut out: Vec<RoomRef> = rooms.iter().filter(|r| !r.room_id.is_empty() && !crate::inbox_chat::is_owner_only(&r.room_id) && !skip(&r.room_id)).cloned().collect();
    out.sort_by(|a, b| b.opened_at.unwrap_or(0).cmp(&a.opened_at.unwrap_or(0)).then(updated(b).cmp(&updated(a))));
    out
}

/// The picker's two groups (web pickerGroups): Recentes (the first nine of `rooms`, in thread_rooms' order) and Outras
/// salas (the others, by name).
pub fn picker_groups(rooms: &[RoomRef]) -> (Vec<RoomRef>, Vec<RoomRef>) {
    let recent = rooms.iter().take(RECENT_SLOTS).cloned().collect();
    let mut others: Vec<RoomRef> = rooms.iter().skip(RECENT_SLOTS).cloned().collect();
    others.sort_by(|a, b| crate::composer::fold(&a.title).cmp(&crate::composer::fold(&b.title)));
    (recent, others)
}

/// The room the launcher starts on (web defaultRoom): the room on screen when it is one you can post a thread in,
/// else the one you opened last.
pub fn default_room(rooms: &[RoomRef], on_screen: Option<&str>) -> Option<String> {
    on_screen.and_then(|id| rooms.iter().find(|r| r.room_id == id)).or_else(|| rooms.first()).map(|r| r.room_id.clone())
}

/// ⌘↑ / ⌘↓ (web cycleRoom): the room before (-1) or after (1) `current` among `order`, around the ends.
pub fn cycle_room(order: &[String], current: Option<&str>, step: i32) -> Option<String> {
    if order.is_empty() {
        return None;
    }
    let n = order.len() as i32;
    let at = current.and_then(|c| order.iter().position(|o| o == c));
    Some(match at {
        None => order[if step == 1 { 0 } else { order.len() - 1 }].clone(),
        Some(i) => order[((i as i32 + step + n) % n) as usize].clone(),
    })
}

/// The new thread's first message: the whole text and its files, as the room composer sends one (outbox.rs
/// `Item::command`: the files by their ids, which the room's `msg` takes; their upload answers would be refused, and
/// the thread would stay with only its title, thread f102795b).
pub fn first_message(thread: &str, text: &str, files: Vec<Value>) -> Value {
    crate::outbox::Item::new(thread, text, files, None).command()
}

/// The launcher's own keys while you type in it (web LauncherKey).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LauncherKey {
    /// ⌘Enter: make it and stay.
    Stay,
    /// ⌘↑ (-1) / ⌘↓ (1).
    Cycle(i32),
    /// ⌘1…⌘9: a recent room.
    Slot(usize),
}

/// ⌘ (Ctrl off a Mac) alone: egui's `command`, without ⌥, ⇧ or (on a Mac) Ctrl.
fn command_only(m: Modifiers) -> bool {
    m.command && !m.alt && !m.shift && !(m.mac_cmd && m.ctrl)
}

/// web launcherKey: ⌘Enter, ⌘↑/↓, ⌘1–9 (Ctrl off a Mac).
pub fn launcher_key(key: Key, m: Modifiers) -> Option<LauncherKey> {
    if !command_only(m) {
        return None;
    }
    const DIGITS: [Key; 9] = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
    match key {
        Key::Enter => Some(LauncherKey::Stay),
        Key::ArrowUp => Some(LauncherKey::Cycle(-1)),
        Key::ArrowDown => Some(LauncherKey::Cycle(1)),
        k => DIGITS.iter().position(|d| *d == k).map(LauncherKey::Slot),
    }
}

/// ⌘N (Ctrl+N off a Mac) opens the launcher from anywhere. Divergence (Viktor, Dec 2026): the web takes ⌥⌘N
/// (isLauncherShortcut) because a page cannot have ⌘N, the browser's new window; the app has no ⌘N of its own (its
/// menu bar has only Editar), so it takes ⌘N. On a Mac the web's ⌥⌘N works too, by the physical key as well (web
/// `code`: ⌥N types a dead key on a Mac). Not Ctrl+Alt+N off a Mac: that is AltGr+N, a letter on some layouts (ń).
/// ⌘N goes by the key alone: by the physical key it would take another letter's ⌘ on a layout like Dvorak. Not ⌘⇧N.
pub fn is_launcher_shortcut(key: Key, physical: Option<Key>, m: Modifiers) -> bool {
    if !m.command || m.shift || (m.mac_cmd && m.ctrl) {
        return false;
    }
    if m.alt {
        m.mac_cmd && (key == Key::N || physical == Some(Key::N))
    } else {
        key == Key::N
    }
}

/// The keys that open it, as this computer writes them (web newThreadShortcut).
pub const SHORTCUT: &str = if cfg!(target_os = "macos") { "⌘N" } else { "Ctrl+N" };

/// A launcher's draft (web LauncherDraft): Esc keeps it while the app runs; the Inbox's keeps its room too.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draft {
    pub text: String,
    pub room: Option<String>,
}

/// The drafts Esc kept, by `Target::draft_key` (web readDraft / keepDraft / dropDraft); an empty one is dropped.
#[derive(Default)]
pub struct Drafts(HashMap<String, Draft>);

impl Drafts {
    pub fn read(&self, key: &str) -> Option<&Draft> {
        self.0.get(key)
    }
    pub fn keep(&mut self, key: &str, draft: Draft) {
        if draft.text.trim().is_empty() {
            self.0.remove(key);
        } else {
            self.0.insert(key.to_string(), draft);
        }
    }
    pub fn drop(&mut self, key: &str) {
        self.0.remove(key);
    }
}

/// A thread made with ⌘Enter: the toast's room and "Abrir".
struct Made {
    title: String,
    room: String,
    thread: String,
    /// From the Inbox: Abrir opens it beside the Inbox's list.
    inbox: bool,
    at: Instant,
}

/// The launcher's state (App::new_thread).
#[derive(Default)]
pub struct Launcher {
    pub target: Option<Target>,
    key: String,
    text: String,
    room: Option<String>,
    /// The room it opened on: the picker marks it "atual".
    initial: Option<String>,
    busy: bool,
    failed: bool,
    picking: bool,
    query: String,
    /// The picker's keyboard row.
    sel: usize,
    /// "Agora em X" and the keys that switched it, for 1.6 s.
    switched: Option<(String, Instant)>,
    made: Option<Made>,
    drafts: Drafts,
    /// The room composer's state while it is Nova thread's (its files, suggestions, menu, emoji picker).
    comp: Option<crate::composer::Composer>,
    /// The composer's Enter or send button (composer.rs `composer_send`).
    pub send: bool,
    /// The field takes the keyboard on the next frame.
    focus: bool,
}

const SWITCHED: Duration = Duration::from_millis(1600);
const MADE: Duration = Duration::from_secs(8);
/// `md:max-w-[720px]`.
const WIDTH: f32 = 720.0;

impl App {
    /// The rooms of the picker (thread_rooms over yours).
    fn new_thread_rooms(&self) -> Vec<RoomRef> {
        thread_rooms(&self.rooms, |id| self.is_conversation(id))
    }

    /// Opens "Nova thread" (web openNewThread): the draft Esc kept for it, else an empty one on the room on screen.
    pub(crate) fn open_new_thread(&mut self, target: Target) {
        let rooms = self.new_thread_rooms();
        let on_screen = if self.nav.home { None } else { self.room_id.clone() };
        let l = &mut self.new_thread;
        l.key = target.draft_key();
        let kept = l.drafts.read(&l.key).cloned();
        l.text = kept.as_ref().map(|d| d.text.clone()).unwrap_or_default();
        l.initial = match &target {
            Target::Room { room, .. } => Some(room.clone()),
            Target::Inbox => default_room(&rooms, on_screen.as_deref()),
        };
        l.room = match &target {
            Target::Room { room, .. } => Some(room.clone()),
            Target::Inbox => kept.and_then(|d| d.room).filter(|r| rooms.iter().any(|x| &x.room_id == r)).or_else(|| l.initial.clone()),
        };
        (l.failed, l.busy, l.picking, l.switched, l.send, l.focus) = (false, false, false, None, false, true);
        l.comp = Some(crate::composer::Composer::launcher());
        l.query.clear();
        l.target = Some(target);
    }

    /// The picked room's members for the composer's @: a room not read yet is read now (`Cmd::Warm`, its copy).
    fn warm_for_new_thread(&self, room: &str) {
        let read = self.room.as_ref().is_some_and(|r| r.room_id == room) || self.cache.list().iter().any(|r| r.room_id == room);
        if !read {
            self.tx.send(crate::Cmd::Warm(vec![room.to_string()])).ok();
        }
    }

    /// The room composer, as Nova thread's (composer.rs with `launching`): the picked room in the open room's place,
    /// the launcher's draft, files and suggestions in the composer's, for this one drawing; all of it put back after.
    fn new_thread_composer(&mut self, ui: &mut egui::Ui, host: Rect, p: &Palette) {
        let Some(room) = self.new_thread.room.clone() else { return };
        // the room's copy for @ (its members): the open room's, else the one read before; not its messages
        let picked = match &self.room {
            Some(r) if r.room_id == room => None,
            _ => Some(self.cache.list().iter().find(|r| r.room_id == room).map(|r| crate::api::Room { room_id: r.room_id.clone(), title: r.title.clone(), members: r.members.clone(), ..Default::default() })),
        };
        let room_focus = std::mem::take(&mut self.focus_composer);
        if std::mem::take(&mut self.new_thread.focus) {
            ui.memory_mut(|m| m.request_focus(crate::composer::composer_id(true)));
            self.focus_composer = true;
        }
        let mut comp = self.new_thread.comp.take().unwrap_or_else(crate::composer::Composer::launcher);
        // the @ list opens above the dialog (over the scrim, never over its header) when the window has room there for
        // its 256 px, else under the field (web: `suggestions={phone || !roomAbove ? "below" : "panel"}`)
        let room_above = ui.ctx().content_rect().height() >= 720.0;
        comp.suggestions = if room_above { crate::composer::Suggestions::Panel(host) } else { crate::composer::Suggestions::Below };
        std::mem::swap(&mut self.comp, &mut comp);
        let mut draft = std::mem::take(&mut self.new_thread.text);
        std::mem::swap(&mut self.draft, &mut draft);
        let reply = self.acts.reply.take();
        let error = self.error.take();
        let room_id = std::mem::replace(&mut self.room_id, Some(room));
        let open = picked.map(|r| std::mem::replace(&mut self.room, r.map(std::sync::Arc::new)));
        self.launching = true;
        self.composer(ui, p);
        self.launching = false;
        if let Some(open) = open {
            self.room = open;
        }
        self.room_id = room_id;
        (self.error, self.acts.reply, self.focus_composer) = (error, reply, room_focus);
        std::mem::swap(&mut self.draft, &mut draft);
        self.new_thread.text = draft;
        std::mem::swap(&mut self.comp, &mut comp);
        self.new_thread.comp = Some(comp);
        if self.new_thread.text.trim().is_empty() {
            self.new_thread.failed = false;
        }
    }

    /// Esc, the overlay: closes and keeps the draft (web close).
    fn close_new_thread(&mut self) {
        let l = &mut self.new_thread;
        l.drafts.keep(&l.key, Draft { text: l.text.clone(), room: l.room.clone() });
        (l.picking, l.target) = (false, None);
    }

    fn pick_room(&mut self, id: String, keys: String) {
        self.warm_for_new_thread(&id);
        let l = &mut self.new_thread;
        (l.room, l.picking, l.focus) = (Some(id), false, true);
        l.switched = Some((keys, Instant::now()));
    }

    /// Enter (`stay` false) or ⌘Enter: `epic` with a client id and the text's start as its title, then `msg` in it
    /// (web newThread.ts startThread). From a room, on its socket, as its own "Criar thread"; from the Inbox, by
    /// `room.command` (the room need not be open), `via: "inbox"` for the server's count.
    fn create_new_thread(&mut self, stay: bool) {
        let Some(target) = self.new_thread.target.clone() else { return };
        // what an app quoted, then what was typed (the room's send_draft: model.ts composedText)
        let body = self.new_thread.comp.as_ref().map_or_else(|| self.new_thread.text.clone(), |c| c.composed(&self.new_thread.text)).trim().to_string();
        // the composer's files go with the first message once they are up (the room's submit checks: uploads first)
        let Some(files) = self.new_thread.comp.as_ref().map_or(Some(vec![]), |c| c.ready_files()) else {
            if let Some(c) = self.new_thread.comp.as_mut() {
                c.error = Some(crate::outbox::error_text("attachments-pending"));
            }
            return;
        };
        if self.new_thread.busy || (body.is_empty() && files.is_empty()) {
            return;
        }
        let Some(room) = self.new_thread.room.clone() else { return };
        let id = crate::actions::hex_id(8);
        let title = Some(crate::actions::thread_title(&body)).filter(|t| !t.is_empty()).unwrap_or_else(|| tr("Thread").into());
        let msg = first_message(&id, &body, files);
        self.new_thread.failed = false;
        match target {
            Target::Room { room, title: room_title } => {
                let sent = self.room_id.as_deref() == Some(room.as_str()) && self.act("epic", json!({"title": title, "id": id}), None);
                let mut m = msg;
                m.as_object_mut().map(|o| o.remove("t"));
                if !(sent && self.act("msg", m, None)) {
                    self.new_thread.failed = true;
                    return;
                }
                self.new_thread_made(&room, &id, &room_title, false, stay);
            }
            Target::Inbox => {
                let room_title = self.rooms.iter().find(|r| r.room_id == room).map(|r| r.title.clone()).unwrap_or_default();
                self.new_thread.busy = true;
                let epic = json!({"t": "epic", "title": title, "id": id, "via": "inbox"});
                self.nav.jobs.write(Job::Write("new_thread"), jobs::origin(), move |pe| {
                    pe.command(&room, epic)?;
                    pe.command(&room, msg)?;
                    Ok(json!({"room": room, "thread": id, "title": room_title, "stay": stay}))
                });
            }
        }
    }

    /// An upload of Nova thread's composer (its ids from LAUNCHER_UPLOADS).
    pub(crate) fn new_thread_uploaded(&mut self, id: u64, r: Result<Value, String>) {
        if let Some(c) = self.new_thread.comp.as_mut() {
            c.uploaded(id, r);
        }
    }

    /// The Inbox's thread was made, or the room refused (panels.rs job answers).
    pub(crate) fn new_thread_answered(&mut self, r: Result<Value, String>) {
        self.new_thread.busy = false;
        match r {
            Ok(v) => {
                let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
                self.new_thread_made(&s("room"), &s("thread"), &s("title"), true, v["stay"].as_bool().unwrap_or(false));
            }
            Err(_) => self.new_thread.failed = true,
        }
    }

    fn new_thread_made(&mut self, room: &str, thread: &str, title: &str, inbox: bool, stay: bool) {
        let l = &mut self.new_thread;
        l.drafts.drop(&l.key);
        l.text.clear();
        (l.target, l.picking) = (None, false);
        if let Some(c) = l.comp.as_mut() {
            c.sent();
        }
        if stay {
            l.made = Some(Made { title: title.to_string(), room: room.to_string(), thread: thread.to_string(), inbox, at: Instant::now() });
        } else {
            self.open_made(room, thread, inbox);
        }
    }

    /// Opens a new thread: beside the Inbox's list from the Inbox (web `?inbox=1`), in the room from a room.
    fn open_made(&mut self, room: &str, thread: &str, inbox: bool) {
        if inbox {
            self.smart.beside = Some(room.to_string());
            self.open_room_at(room, thread);
        } else if self.room_id.as_deref() == Some(room) {
            self.go(View::Epic(thread.to_string()));
        } else {
            self.open_room_at(room, thread);
        }
    }

    /// ⌘N (or the web's ⌥⌘N) from anywhere (web AppShell's keydown): Nova thread with the picker, unless it is open.
    pub(crate) fn new_thread_key(&mut self, ctx: &egui::Context) {
        let hit = ctx.input_mut(|i| {
            let at = i.events.iter().position(|e| matches!(e, egui::Event::Key { key, physical_key, pressed: true, modifiers, .. } if is_launcher_shortcut(*key, *physical_key, *modifiers)));
            at.map(|n| i.events.remove(n)).is_some()
        });
        if hit && self.new_thread.target.is_none() && !self.rooms.is_empty() {
            self.open_new_thread(Target::Inbox);
        }
        // DECO_NEW_THREAD_DEMO=inbox|room (scripted runs, screenshots): opens it once, with a draft, once rooms are there
        static DEMO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if let Some(demo) = std::env::var("DECO_NEW_THREAD_DEMO").ok() {
            if !DEMO.swap(true, std::sync::atomic::Ordering::Relaxed) {
                // with no account (DECO_INBOX_DEMO), sample rooms for the picker
                if self.rooms.is_empty() {
                    let names = ["Produto", "Lançamento", "Vendas", "Engenharia", "Design", "Marketing", "Financeiro", "Suporte", "Pesquisa", "Jurídico", "Operações"];
                    self.rooms = names.iter().enumerate().map(|(i, t)| RoomRef { room_id: format!("demo{i:02}"), title: t.to_string(), opened_at: Some(1000 - i as i64), ..Default::default() }).collect();
                }
                let first = self.new_thread_rooms().into_iter().next();
                let target = match (demo.as_str(), first) {
                    ("room", Some(r)) => Target::Room { room: r.room_id, title: r.title },
                    _ => Target::Inbox,
                };
                self.open_new_thread(target);
                self.new_thread.text = "Fechar o relatório de custos de novembro por fornecedor".into();
                self.new_thread.picking = demo == "picker";
            }
        }
    }

    /// The dialog, when open, and the toast after ⌘Enter (overlays).
    pub(crate) fn new_thread_ui(&mut self, ctx: &egui::Context, p: &Palette) {
        self.new_thread_toast(ctx, p);
        let Some(target) = self.new_thread.target.clone() else { return };
        let rooms = self.new_thread_rooms();
        let (recent, others) = picker_groups(&rooms);
        let order: Vec<String> = recent.iter().chain(others.iter()).map(|r| r.room_id.clone()).collect();
        let fixed = matches!(target, Target::Room { .. });
        let room_title = match &target {
            Target::Room { title, .. } => title.clone(),
            Target::Inbox => rooms.iter().find(|r| Some(&r.room_id) == self.new_thread.room.as_ref()).map(|r| r.title.clone()).unwrap_or_default(),
        };
        let room_ref = |id: Option<&String>| rooms.iter().find(|r| Some(&r.room_id) == id).cloned();
        let mod_key = crate::MOD_KEY;
        let field_id = crate::composer::composer_id(true);
        let c = crate::ds::colors(ctx);
        if self.new_thread.switched.as_ref().is_some_and(|(_, at)| at.elapsed() > SWITCHED) {
            self.new_thread.switched = None;
        } else if self.new_thread.switched.is_some() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        // the launcher's keys, before the field sees them (web `keys`)
        let focused = ctx.memory(|m| m.has_focus(field_id));
        let mut action = None;
        if focused && !self.new_thread.picking {
            ctx.input_mut(|i| {
                i.events.retain(|e| match e {
                    egui::Event::Key { key, pressed: true, modifiers, .. } if action.is_none() => match launcher_key(*key, *modifiers) {
                        Some(a) if !(fixed && a != LauncherKey::Stay) => {
                            action = Some(a);
                            false
                        }
                        _ => true,
                    },
                    _ => true,
                });
            });
        }
        match action {
            Some(LauncherKey::Stay) => self.create_new_thread(true),
            Some(LauncherKey::Cycle(step)) => {
                if let Some(next) = cycle_room(&order, self.new_thread.room.as_deref(), step) {
                    self.pick_room(next, format!("{mod_key}{}", if step == 1 { "↓" } else { "↑" }));
                }
            }
            Some(LauncherKey::Slot(i)) => {
                if let Some(r) = recent.get(i) {
                    self.pick_room(r.room_id.clone(), format!("{mod_key}{}", i + 1));
                }
            }
            None => {}
        }
        if self.new_thread.target.is_none() {
            return;
        }
        let mut picked: Option<String> = None;
        // what the composer has open (its menu, emoji, suggestions) takes Esc first, not the dialog
        let inner_open = self.new_thread.picking || self.new_thread.comp.as_ref().is_some_and(|c| c.menu || c.picker.is_some() || c.picks_open);
        let modal = Dialog::new("new_thread_launcher").width(WIDTH).pad(8.0).no_close().busy(inner_open).show(ctx, |ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
            let w = ui.available_width();
            // the dialog's box (its content and the p-2 around it): the @ list's host
            let host = ui.max_rect().expand(8.0);
            // the header: min-h-9 px-2 pb-2, text-sm
            let (head, _) = ui.allocate_exact_size(vec2(w, 36.0 + 8.0), Sense::hover());
            let row = Rect::from_min_max(head.min + vec2(8.0, 0.0), pos2(head.right() - 8.0, head.bottom() - 8.0));
            let medium = crate::ds::body(crate::ds::weight::MEDIUM);
            let regular = crate::ds::body(crate::ds::weight::REGULAR);
            let painter = ui.painter().clone();
            let text_at = |x: f32, s: &str, font: egui::FontId, color: Color32| {
                let g = painter.layout_no_wrap(s.to_string(), font, color);
                let w = g.size().x;
                painter.galley(crate::ds::text_pos(x, row.center().y, &g), g, color);
                w
            };
            if let Target::Room { room, title } = &target {
                // "Nova thread em" + the room's mark and name
                let mut x = row.left();
                x += text_at(x, tr("Nova thread em"), medium.clone(), p.foreground) + 8.0;
                let mark = Rect::from_center_size(pos2(x + 8.0, row.center().y), Vec2::splat(16.0));
                crate::avatar::paint_room(ui.ctx(), &painter, mark, title, 4.0, room_ref(Some(room)).and_then(|r| r.icon).map(|v| (room.as_str(), v)));
                text_at(mark.right() + 8.0, title, medium.clone(), p.foreground);
            } else {
                let mut x = row.left();
                x += text_at(x, tr("Nova thread"), medium.clone(), p.foreground) + 8.0;
                let g = painter.layout_no_wrap(SHORTCUT.into(), crate::ds::font(crate::ds::text::XS2.size, crate::ds::weight::REGULAR), p.muted_fg);
                crate::palette::kbd(ui, Rect::from_center_size(pos2(x + g.size().x / 2.0 + 6.0, row.center().y), vec2(g.size().x + 12.0, 20.0)), SHORTCUT, p);
                // the picker: h-8 rounded-full border, the room's mark, its name (max-w-56), ⌄
                let name = painter.layout_no_wrap(room_title.clone(), regular.clone(), p.foreground);
                let name_w = name.size().x.min(224.0 - 52.0);
                let pw = 6.0 + 16.0 + 6.0 + name_w + 6.0 + 14.0 + 8.0;
                let pick_r = Rect::from_min_max(pos2(row.right() - pw, row.center().y - 16.0), pos2(row.right(), row.center().y + 16.0));
                let resp = ui.interact(pick_r, egui::Id::new("new_thread_room"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                let ring = if self.new_thread.picking { Some(c.ring) } else if self.new_thread.switched.is_some() { Some(c.brand_purple) } else { None };
                painter.rect(pick_r, radius::FULL, if resp.hovered() { p.accent } else { p.background }, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                if let Some(ring) = ring {
                    painter.rect_stroke(pick_r.expand(1.0), radius::FULL, Stroke::new(2.0, ring), egui::StrokeKind::Outside);
                }
                let mark = Rect::from_center_size(pos2(pick_r.left() + 6.0 + 8.0, pick_r.center().y), Vec2::splat(16.0));
                let picked_ref = room_ref(self.new_thread.room.as_ref());
                crate::avatar::paint_room(ui.ctx(), &painter, mark, &room_title, 4.0, picked_ref.as_ref().and_then(|r| r.icon.map(|v| (r.room_id.as_str(), v))));
                let name_r = Rect::from_min_max(pos2(mark.right() + 6.0, pick_r.top()), pos2(mark.right() + 6.0 + name_w, pick_r.bottom()));
                painter.with_clip_rect(name_r).galley(crate::ds::text_pos(name_r.left(), name_r.center().y, &name), name, p.foreground);
                icons::paint(&painter, Rect::from_center_size(pos2(pick_r.right() - 8.0 - 7.0, pick_r.center().y), Vec2::splat(14.0)), Icon::ChevronDown, 14.0, p.muted_fg);
                self.hits.insert("new_thread_room".into(), pick_r);
                let em_g = painter.layout_no_wrap(tr("em").into(), regular.clone(), p.muted_fg);
                let em_x = pick_r.left() - 8.0 - em_g.size().x;
                painter.galley(crate::ds::text_pos(em_x, row.center().y, &em_g), em_g, p.muted_fg);
                // "✓ Agora em X ⌘↓": the switch, said in the header (hidden below md on the web)
                if let Some((keys, _)) = &self.new_thread.switched {
                    let say = format!("✓ {}", trf("Agora em {room}", &[("room", &room_title)]));
                    let g = painter.layout_no_wrap(say, crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::MEDIUM), c.brand_purple_text);
                    let kw = if keys.is_empty() { 0.0 } else { painter.layout_no_wrap(keys.clone(), crate::ds::font(crate::ds::text::XS2.size, crate::ds::weight::REGULAR), p.muted_fg).size().x + 12.0 + 6.0 };
                    let pill_w = 8.0 + g.size().x + kw + 8.0;
                    let pill = Rect::from_min_max(pos2(em_x - 8.0 - pill_w, row.center().y - 11.0), pos2(em_x - 8.0, row.center().y + 11.0));
                    painter.rect_filled(pill, radius::FULL, c.brand_purple.gamma_multiply(0.15));
                    let gw = g.size().x;
                    painter.galley(crate::ds::text_pos(pill.left() + 8.0, pill.center().y, &g), g, c.brand_purple_text);
                    if !keys.is_empty() {
                        let kx = pill.left() + 8.0 + gw + 6.0;
                        crate::palette::kbd(ui, Rect::from_min_max(pos2(kx, pill.center().y - 9.0), pos2(pill.right() - 6.0, pill.center().y + 9.0)), keys, p);
                    }
                }
                if resp.clicked() {
                    self.new_thread.picking = !self.new_thread.picking;
                    self.new_thread.query.clear();
                    self.new_thread.sel = 0;
                }
                if self.new_thread.picking {
                    picked = self.room_picker(ui.ctx(), pick_r, &recent, &others, p);
                }
            }
            // the field: the room's own composer, for the picked room (composer.rs, `launching`)
            self.new_thread_composer(ui, host, p);
            if self.new_thread.failed {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.label(RichText::new(tr("Não deu para criar a thread.")).size(crate::ds::text::XS.size).color(p.destructive));
                });
            }
            // the hints under the field: ↵, ⌘↵, ⌘↑↓ (not from a room), esc
            ui.add_space(10.0);
            let (hints, _) = ui.allocate_exact_size(vec2(w, 22.0), Sense::hover());
            let xs = crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR);
            let mut x = hints.left() + 8.0;
            let hint = |x: f32, keys: &str, label: &str| -> f32 {
                let kg = painter.layout_no_wrap(keys.to_string(), crate::ds::font(crate::ds::text::XS2.size, crate::ds::weight::REGULAR), p.muted_fg);
                let kr = Rect::from_min_size(pos2(x, hints.center().y - 10.0), vec2(kg.size().x + 12.0, 20.0));
                crate::palette::kbd(ui, kr, keys, p);
                let g = painter.layout_no_wrap(label.to_string(), xs.clone(), p.muted_fg);
                let gw = g.size().x;
                painter.galley(crate::ds::text_pos(kr.right() + 6.0, hints.center().y, &g), g, p.muted_fg);
                kr.width() + 6.0 + gw
            };
            x += hint(x, "↵", tr("criar e abrir")) + 16.0;
            x += hint(x, &format!("{mod_key}↵"), tr("criar e ficar aqui")) + 16.0;
            if !fixed {
                hint(x, &format!("{mod_key}↑↓"), tr("trocar sala"));
            }
            let esc_label = tr("fecha e guarda");
            let lw = painter.layout_no_wrap(esc_label.into(), xs.clone(), p.muted_fg).size().x;
            let kw = painter.layout_no_wrap("esc".into(), crate::ds::font(crate::ds::text::XS2.size, crate::ds::weight::REGULAR), p.muted_fg).size().x + 12.0;
            hint(hints.right() - 8.0 - lw - 6.0 - kw, "esc", esc_label);
        });
        self.hits.insert("new_thread_launcher".into(), modal.rect);
        if let Some(id) = picked {
            self.pick_room(id, String::new());
        }
        if std::mem::take(&mut self.new_thread.send) {
            self.create_new_thread(false);
        } else if modal.close && self.new_thread.target.is_some() {
            self.close_new_thread();
        }
    }

    /// The picker (web's Popover + Command): search, Recentes (⌘1…⌘9), Outras salas, "atual" and ✓. The room picked.
    fn room_picker(&mut self, ctx: &egui::Context, anchor: Rect, recent: &[RoomRef], others: &[RoomRef], p: &Palette) -> Option<String> {
        let words: Vec<String> = self.new_thread.query.split_whitespace().map(crate::composer::fold).collect();
        let fits = |r: &RoomRef| {
            let hay = crate::composer::fold(&format!("{} {}", r.title, r.room_id));
            words.iter().all(|w| hay.contains(w.as_str()))
        };
        let groups: [(&str, Vec<&RoomRef>, bool); 2] = [(tr("Recentes"), recent.iter().filter(|r| fits(r)).collect(), true), (tr("Outras salas"), others.iter().filter(|r| fits(r)).collect(), false)];
        let flat: Vec<String> = groups.iter().flat_map(|g| g.1.iter().map(|r| r.room_id.clone())).collect();
        let mut out = None;
        // ↑/↓ move the row, Enter picks it (the Command's keys)
        let (up, down, enter) = ctx.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::ArrowUp), i.consume_key(Modifiers::NONE, Key::ArrowDown), i.consume_key(Modifiers::NONE, Key::Enter)));
        if !flat.is_empty() {
            let l = &mut self.new_thread;
            l.sel = l.sel.min(flat.len() - 1);
            if down {
                l.sel = (l.sel + 1) % flat.len();
            }
            if up {
                l.sel = (l.sel + flat.len() - 1) % flat.len();
            }
            if enter {
                out = flat.get(l.sel).cloned();
            }
        }
        let (current, initial, sel) = (self.new_thread.room.clone(), self.new_thread.initial.clone(), self.new_thread.sel);
        let mod_key = crate::MOD_KEY;
        let shown = crate::ds::popover::Popover::new(egui::Id::new("new_thread_rooms"), anchor).align(Align::End).width(Some(360.0)).pad(Vec2::ZERO).show(ctx, |ui| {
            let w = ui.available_width();
            ui.spacing_mut().item_spacing.y = 0.0;
            let edit = crate::ds::command::input(ui, w, &mut self.new_thread.query, egui::Id::new("new_thread_rooms_query"), tr("Buscar sala…"));
            crate::ds::name(&edit, tr("Buscar sala…"));
            if !edit.has_focus() && !edit.lost_focus() {
                edit.request_focus();
            }
            if edit.changed() {
                self.new_thread.sel = 0;
            }
            egui::ScrollArea::vertical().id_salt("new_thread_rooms_list").max_height(420.0_f32.min(ctx.content_rect().height() * 0.5)).show(ui, |ui| {
                ui.add_space(4.0);
                if flat.is_empty() {
                    crate::ds::command::empty(ui, w, tr("Nenhuma sala com esse nome."));
                }
                let mut n = 0;
                for (heading, list, digits) in &groups {
                    if list.is_empty() {
                        continue;
                    }
                    crate::ds::command::heading(ui, w, heading);
                    for (i, r) in list.iter().enumerate() {
                        let (resp, inner) = crate::ds::command::item(ui, w, 44.0, crate::ds::command::Size::Lg, n == sel, Sense::click());
                        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                        let painter = ui.painter();
                        let mark = Rect::from_center_size(pos2(inner.left() + 12.0, inner.center().y), Vec2::splat(24.0));
                        crate::avatar::paint_room(ui.ctx(), painter, mark, &r.title, 6.0, r.icon.map(|v| (r.room_id.as_str(), v)));
                        let mut right = inner.right();
                        if *digits && i < RECENT_SLOTS {
                            right = crate::ds::command::shortcut(ui, inner, &format!("{mod_key}{}", i + 1)).left() - 8.0;
                        }
                        if current.as_ref() == Some(&r.room_id) {
                            let ck = Rect::from_center_size(pos2(right - 7.0, inner.center().y), Vec2::splat(14.0));
                            icons::paint(painter, ck, Icon::Check, 14.0, p.foreground);
                            right = ck.left() - 8.0;
                        }
                        if initial.as_ref() == Some(&r.room_id) {
                            let g = painter.layout_no_wrap(tr("atual").into(), crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), p.muted_fg);
                            right -= g.size().x;
                            painter.galley(crate::ds::text_pos(right, inner.center().y, &g), g, p.muted_fg);
                            right -= 8.0;
                        }
                        let name_r = Rect::from_min_max(pos2(mark.right() + 12.0, inner.top()), pos2(right, inner.bottom()));
                        let g = painter.layout_no_wrap(r.title.clone(), crate::ds::body(crate::ds::weight::REGULAR), p.foreground);
                        painter.with_clip_rect(name_r).galley(crate::ds::text_pos(name_r.left(), name_r.center().y, &g), g, p.foreground);
                        self.hits.insert(format!("new_thread_room_option:{}", r.room_id), resp.rect);
                        if resp.hovered() {
                            self.new_thread.sel = n;
                        }
                        if resp.clicked() {
                            out = Some(r.room_id.clone());
                        }
                        n += 1;
                    }
                }
                ui.add_space(4.0);
            });
        });
        if shown.dismissed && out.is_none() {
            self.new_thread.picking = false;
            self.new_thread.focus = true;
        }
        out
    }

    /// "Thread criada em X · Abrir" after ⌘Enter: a 40 px bar at the bottom's middle for 8 s (web's own toast, like
    /// #1549's Snackbar).
    fn new_thread_toast(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(made) = &self.new_thread.made else { return };
        if made.at.elapsed() > MADE {
            self.new_thread.made = None;
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(500));
        let say = trf("Thread criada em {room}", &[("room", &made.title)]);
        let screen = ctx.content_rect();
        let mut open = false;
        let mut close = false;
        let r = egui::Area::new(egui::Id::new("new_thread_made")).order(egui::Order::Foreground).pivot(egui::Align2::CENTER_BOTTOM).fixed_pos(pos2(screen.center().x, screen.bottom() - 96.0)).show(ctx, |ui| {
            Frame::new().fill(p.foreground).corner_radius(radius::XL).inner_margin(Margin { left: 14, right: 6, top: 6, bottom: 6 }).show(ui, |ui| {
                ui.set_height(28.0);
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let (ic, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                    icons::paint(ui.painter(), ic, Icon::Check, 16.0, p.background);
                    ui.label(RichText::new(say).font(crate::ds::body(crate::ds::weight::REGULAR)).color(p.background));
                    let b = ui.add(Button::new(tr("Abrir")).variant(Variant::Secondary).size(BtnSize::Sm));
                    self.hits.insert("new_thread_made_open".into(), b.rect);
                    open = b.clicked();
                    close = ui.add(Button::icon(Icon::X, tr("Fechar")).size(BtnSize::IconXs).color(p.background).hover(p.background.gamma_multiply(0.15), p.background)).clicked();
                });
            });
        });
        self.hits.insert("new_thread_made".into(), r.response.rect);
        if open {
            if let Some(m) = self.new_thread.made.take() {
                self.open_made(&m.room, &m.thread, m.inbox);
            }
        } else if close {
            self.new_thread.made = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(id: &str, title: &str, opened: Option<i64>, activity: i64) -> RoomRef {
        RoomRef { room_id: id.into(), title: title.into(), opened_at: opened, last_activity: activity.to_string(), ..Default::default() }
    }

    // thread f102795b: the first message carries the whole text and its files by id (the room's `msg` takes only ids:
    // the upload answers refused the message, and the thread kept only its cut title)
    #[test]
    fn first_message_has_the_whole_text_and_file_ids() {
        let text = "Ajustes básicos na UI. Veja que o espaçamento da sidebar tá diferente do resto do app, e os ícones do topo também.";
        let files = vec![json!({"id": "f1", "name": "a.png", "type": "image/png", "size": 10}), json!({"id": "f2", "name": "b.pdf", "type": "application/pdf", "size": 20})];
        let m = first_message("abcd1234", text, files);
        assert_eq!(m["t"], "msg");
        assert_eq!(m["thread"], "abcd1234");
        assert_eq!(m["text"], text);
        assert_eq!(m["files"], json!(["f1", "f2"]));
        assert!(m["client_id"].as_str().is_some_and(|c| c.len() >= 8));
        assert!(crate::actions::thread_title(text).ends_with('…'), "the title is cut, the message is not");
    }

    // web scripts/new-thread-launcher.test.ts and new-thread.test.ts, the same cases
    #[test]
    fn rooms_opened_last_first_without_conversations() {
        let rooms = vec![room("a", "Alpha", Some(10), 1), room("dm", "Ana", Some(99), 1), room("b", "Beta", Some(30), 1), room("c", "Gama", None, 50), room("d", "Delta", None, 70)];
        let got: Vec<String> = thread_rooms(&rooms, |id| id == "dm").into_iter().map(|r| r.room_id).collect();
        assert_eq!(got, ["b", "a", "d", "c"]);
    }

    #[test]
    fn picker_recent_nine_then_others_by_name() {
        let rooms: Vec<RoomRef> = (0..12).map(|i| room(&format!("r{i}"), ["Zeta", "Beta", "Alpha"][i % 3], Some(100 - i as i64), 0)).collect();
        let (recent, others) = picker_groups(&rooms);
        assert_eq!(recent.len(), RECENT_SLOTS);
        assert_eq!(recent[0].room_id, "r0");
        assert_eq!(others.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(), ["Alpha", "Beta", "Zeta"]);
    }

    #[test]
    fn default_is_the_room_on_screen_else_the_last_opened() {
        let rooms = vec![room("b", "Beta", Some(30), 0), room("a", "Alpha", Some(10), 0)];
        assert_eq!(default_room(&rooms, Some("a")).as_deref(), Some("a"));
        assert_eq!(default_room(&rooms, Some("dm")).as_deref(), Some("b"));
        assert_eq!(default_room(&rooms, None).as_deref(), Some("b"));
        assert_eq!(default_room(&[], Some("a")), None);
    }

    #[test]
    fn cycle_goes_around_the_ends() {
        let order: Vec<String> = ["a", "b", "c"].iter().map(|s| s.to_string()).collect();
        assert_eq!(cycle_room(&order, Some("a"), 1).as_deref(), Some("b"));
        assert_eq!(cycle_room(&order, Some("c"), 1).as_deref(), Some("a"));
        assert_eq!(cycle_room(&order, Some("a"), -1).as_deref(), Some("c"));
        assert_eq!(cycle_room(&order, None, 1).as_deref(), Some("a"));
        assert_eq!(cycle_room(&order, Some("x"), -1).as_deref(), Some("c"));
        assert_eq!(cycle_room(&[], Some("a"), 1), None);
    }

    #[test]
    fn keys() {
        let cmd = Modifiers::COMMAND;
        assert_eq!(launcher_key(Key::Enter, cmd), Some(LauncherKey::Stay));
        assert_eq!(launcher_key(Key::ArrowUp, cmd), Some(LauncherKey::Cycle(-1)));
        assert_eq!(launcher_key(Key::ArrowDown, cmd), Some(LauncherKey::Cycle(1)));
        assert_eq!(launcher_key(Key::Num1, cmd), Some(LauncherKey::Slot(0)));
        assert_eq!(launcher_key(Key::Num9, cmd), Some(LauncherKey::Slot(8)));
        assert_eq!(launcher_key(Key::Enter, Modifiers::NONE), None);
        assert_eq!(launcher_key(Key::Enter, cmd | Modifiers::SHIFT), None);
        assert_eq!(launcher_key(Key::A, cmd), None);
        // ⌘N on a Mac, Ctrl+N elsewhere, by the key
        let mac = Modifiers::MAC_CMD | Modifiers::COMMAND;
        let ctrl = Modifiers::CTRL | Modifiers::COMMAND;
        assert!(is_launcher_shortcut(Key::N, None, mac));
        assert!(is_launcher_shortcut(Key::N, Some(Key::N), ctrl));
        // not by the physical key alone: on Dvorak the N key's place types B, and ⌘B is not ⌘N
        assert!(!is_launcher_shortcut(Key::B, Some(Key::N), mac));
        // the web's ⌥⌘N on a Mac, by the key or the physical key (⌥N is a dead key on a Mac)
        assert!(is_launcher_shortcut(Key::N, None, mac | Modifiers::ALT));
        assert!(is_launcher_shortcut(Key::Quote, Some(Key::N), mac | Modifiers::ALT));
        // not Ctrl+Alt+N off a Mac (AltGr+N types ń on some layouts)
        assert!(!is_launcher_shortcut(Key::N, Some(Key::N), ctrl | Modifiers::ALT));
        // not N alone, ⌥N, ⌘⇧N, ⌥⌘⇧N or ⌃⌘N
        assert!(!is_launcher_shortcut(Key::N, None, Modifiers::NONE));
        assert!(!is_launcher_shortcut(Key::N, None, Modifiers::ALT));
        assert!(!is_launcher_shortcut(Key::N, None, mac | Modifiers::SHIFT));
        assert!(!is_launcher_shortcut(Key::N, None, mac | Modifiers::ALT | Modifiers::SHIFT));
        assert!(!is_launcher_shortcut(Key::N, None, mac | Modifiers::CTRL));
    }

    #[test]
    fn esc_keeps_the_draft_one_per_room() {
        let mut d = Drafts::default();
        let inbox = Target::Inbox.draft_key();
        let room = Target::Room { room: "a".into(), title: "Alpha".into() }.draft_key();
        assert_eq!((inbox.as_str(), room.as_str()), ("inbox", "room:a"));
        d.keep(&inbox, Draft { text: "oi".into(), room: Some("b".into()) });
        d.keep(&room, Draft { text: "  ".into(), room: Some("a".into()) });
        assert_eq!(d.read(&inbox), Some(&Draft { text: "oi".into(), room: Some("b".into()) }));
        assert_eq!(d.read(&room), None);
        d.drop(&inbox);
        assert_eq!(d.read(&inbox), None);
    }
}
