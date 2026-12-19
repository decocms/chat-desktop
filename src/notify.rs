//! Native notifications, fed by what the rail already knows (no count of its own): the Dock badge, banners and the
//! chime. The outputs are AppKit / UserNotifications calls in mac.rs; this file decides.
//!
//! - Badge: the cube's red number, the conversations unread for you (the sum of /api/me `counts`, `tray_count`: the
//!   web's appBadge.ts / totalNeedsYou, the same number as the window's title `deco.chat (N)`, `window_title`); at
//!   0, nothing (no "•" for news without a number, as the web's appBadge.ts). Set only when it changes. Nada rooms are out of the number (mute.rs `apply`).
//! - What alerts you is the web's (notifications/policy.ts `notificationPolicy`) and the server's pushes (src/book.ts
//!   `notify`): never your own lines, quiet lines, or an agent's line that is not for you; in a thread, no line at all
//!   that is not for you. A line is for you when it names you or your agent (by @name or by link; a person's @todos in a
//!   thread names everyone), answers you or your agent, or is your agent's (shared/threadForYou.ts `newsFor`).
//!   - The open room's lines: a banner while the window is not focused; focused, the chime when the line is in
//!     another thread or names you (the web's chime).
//!   - A conversation that becomes unread for you (the server's push, src/book.ts `pingUnread`: a new `u<thread>`
//!     wait in /api/me, or `/realtime` `alert {book, thread, unread: 1}`, whichever comes first): one banner, unless
//!     you look at that very thread (then the chime), and not again while it stays unread (`unread`, the web push's
//!     tag `vb-<room>-<thread>`); read, the next line that makes it unread banners again. Asks, tasks and your agent's
//!     questions banner through the conversation they make unread, never on their own (the server pushes no ask). An
//!     alert takes its words from the new `u` wait or from the room's warm state (live.rs warm rooms), else it says
//!     "Nova mensagem pra você". A banner's id is its conversation (room + thread), so a newer one replaces it in
//!     Notification Center, as the tag does on the web.
//!   - Each message once (room + id). A room's notification level (mute.rs) filters it: Só @menções lets only what
//!     is for you through (a mention, a DM, a wait, the server's alert), Nada nothing at all.
//! - A click on a banner brings the app forward on that room and thread.
//!
//! Off in scripted runs (bench, screenshots, probes); `DECO_NOTIFY_DEMO=1` runs it there on sample waits.

use crate::api::{Message, Room, RoomRef, Wait, display_text};
use crate::ds::radius;
use crate::i18n::{tr, trf};
use crate::mention::{Entity, entity_of};
use crate::mute::{Level, Levels};
use crate::probe::Hits;
use crate::theme::Palette;
use egui::{RichText, Sense, pos2, vec2};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

/// eframe storage key of the preferences.
pub const KEY: &str = "notify";
/// The chime: a system sound near the web's (two soft sine notes, notifications/audio.ts). macOS's Glass; Windows
/// plays its Asterisk sound (win.rs `chime`), Linux the sound theme's "message-new-instant" (canberra-gtk-play).
#[cfg(target_os = "macos")]
#[cfg_attr(test, allow(dead_code))]
const CHIME: &str = "Glass";
/// How long an `alert {book}` waits for its words (a new wait, the warm room's line) before a plain banner.
const ALERT_WAIT: Duration = Duration::from_millis(2500);
/// A room that just bannered takes no plain alert banner for this long (the server alerts ≤1 per room every 20 s).
const ROOM_QUIET: Duration = Duration::from_secs(20);
/// A warm room's line older than this is no alert's words.
const WORDS_FOR: Duration = Duration::from_secs(60);
/// Lines older than this when they arrive are a reconnect's catch-up, not news.
const FRESH_MS: i64 = 2 * 60_000;
/// Notified messages remembered (each is notified once).
const KEEP: usize = 512;
/// A conversation told by an `alert` whose `u` wait never showed in /api/me is told again after this long (a lost
/// wait must not keep it quiet for good).
const UNREAD_HOLD: Duration = Duration::from_secs(60);

/// The web push's tag of a conversation (src/book.ts `notify`): one notification per conversation.
pub fn tag(room: &str, thread: &str) -> String {
    format!("vb-{room}-{}", if thread.is_empty() { "main" } else { thread })
}

/// The tray's number (web appBadge.ts `appBadgeCount`, waits/model.ts totalNeedsYou): the conversations unread for
/// you, the sum of each room's /api/me `counts` (RoomRef.waits, after its level: mute.rs `apply`), each room once. The
/// Dock, the cube and the window's title show it; never the length of the waits list (t, a, b, e, m and a cap).
pub fn tray_count<'a>(rooms: impl IntoIterator<Item = &'a RoomRef>) -> u32 {
    let mut seen = HashSet::new();
    rooms.into_iter().filter(|r| seen.insert(r.room_id.as_str())).map(|r| r.waits).sum()
}

/// The window's name with the tray's number (web notifications/title.ts `tabTitle`, the installed app's form: the app
/// name first): "deco.chat", "deco.chat (3)", "deco.chat (3) · Produto". macOS shows it in the Window menu, Mission
/// Control and the Dock's menu; Windows and Linux in the taskbar.
pub fn window_title(page: &str, n: u32) -> String {
    let n = match n {
        0 => String::new(),
        1..=99 => format!("({n})"),
        _ => "(99+)".into(),
    };
    let page = (!page.trim().is_empty()).then(|| format!("· {}", page.trim()));
    ["deco.chat".to_string()].into_iter().chain((!n.is_empty()).then_some(n)).chain(page).collect::<Vec<_>>().join(" ")
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Prefs {
    /// macOS banners.
    pub banners: bool,
    /// The banners' sound and the in-app chime.
    pub sound: bool,
    /// The number on the Dock icon.
    pub badge: bool,
    /// The notification levels per room and rail folder, and "Silenciar tudo" (mute.rs).
    pub levels: Levels,
    /// The old Silenciar notificações (rooms that never bannered): read once as Só @menções, never written again.
    #[serde(skip_serializing)]
    pub muted: Vec<String>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self { banners: true, sound: true, badge: true, levels: Levels::default(), muted: vec![] }
    }
}

impl Prefs {
    /// The old muted rooms become Só @menções (what they did: no banner for news, their number kept).
    fn migrate(mut self) -> Self {
        for room in std::mem::take(&mut self.muted) {
            self.levels.rooms.entry(room).or_insert(Level::Mentions);
        }
        self
    }
}

/// Where the person is: the window has focus, the open room and thread, and whether that thread is on screen (Home
/// is not over it).
#[derive(Clone, Debug, Default)]
pub struct Here {
    pub focused: bool,
    pub looking: bool,
    pub room: Option<String>,
    pub thread: String,
}

impl Here {
    fn sees(&self, room: &str, thread: &str) -> bool {
        self.focused && self.looking && self.room.as_deref() == Some(room) && self.thread == thread
    }
}

/// What went out (the tests read it; the demo prints it).
#[derive(Debug, PartialEq, Clone)]
pub enum Sent {
    Banner { id: String, title: String, body: String, sound: bool },
    Chime,
}

/// A line to notify: `key` is its room + message (each once), `thread` where a click goes.
#[derive(Clone, Debug)]
pub(crate) struct Line {
    key: String,
    pub(crate) thread: String,
    pub(crate) title: String,
    pub(crate) body: String,
}

pub struct Notifier {
    pub prefs: Prefs,
    /// A normal launch (or the demo); scripted runs never notify.
    on: bool,
    /// Inside a .app with a bundle id (banners need one); `cargo run` chimes instead.
    can_banner: bool,
    demo: Option<(Instant, u8)>,
    /// What the Dock shows.
    badge: Option<String>,
    /// Per room, the newest message id looked at; a room's first state is only its baseline.
    newest: HashMap<String, i64>,
    /// The open room whose state came since it opened: the state a room opens with is what you are about to read.
    opened: Option<String>,
    /// Keys already notified, oldest first.
    done: VecDeque<String>,
    /// Per room, its warm state's newest line for you not notified yet (and whether it names you): an alert's words.
    words: HashMap<String, (Line, bool, Instant)>,
    /// `alert {book}`s waiting for their words: (book, title, when, thread, unread).
    alerts: Vec<(String, String, Instant, String, bool)>,
    /// The conversations told as unread and still unread (their `tag`): whether /api/me's `u` wait confirmed it, and
    /// when it was told. None until the first /api/me (what was unread at launch is not news).
    unread: Option<HashMap<String, (bool, Instant)>>,
    /// When each room last bannered.
    recent: HashMap<String, Instant>,
    chimed: Option<Instant>,
    /// The last few things sent.
    pub sent: Vec<Sent>,
    /// Each rail room's folder, for the levels a room inherits (`rooms`).
    folders: HashMap<String, String>,
    /// The DMs: every line there is for you.
    dms: HashSet<String>,
    /// Your agents' ids in the open room (`my_agents`): a mention link to one (`/a/<id>`) is for you.
    pub agents: HashSet<String>,
}

impl Notifier {
    pub fn new(storage: Option<&dyn eframe::Storage>, ctx: &egui::Context) -> Self {
        let demo = std::env::var_os("DECO_NOTIFY_DEMO").is_some();
        let on = crate::cache_on() || demo;
        let mut prefs = storage.filter(|_| crate::cache_on()).and_then(|s| eframe::get_value::<Prefs>(s, KEY)).unwrap_or_default().migrate();
        // scripted runs (screenshots): `DECO_MUTE=<room>=mentions,folder:<id>=nothing,all=on`
        if let Some(spec) = std::env::var("DECO_MUTE").ok().filter(|_| !crate::cache_on()) {
            prefs.levels = crate::mute::parse(&spec);
        }
        #[cfg(target_os = "macos")]
        let can_banner = on && crate::mac::banners_supported();
        #[cfg(not(target_os = "macos"))]
        let can_banner = false;
        if can_banner {
            #[cfg(target_os = "macos")]
            crate::mac::notifications_start(ctx);
        }
        let _ = ctx;
        Self::with(prefs, on, can_banner, demo.then(|| (Instant::now(), 0)))
    }

    fn with(prefs: Prefs, on: bool, can_banner: bool, demo: Option<(Instant, u8)>) -> Self {
        Self {
            prefs,
            on,
            can_banner,
            demo,
            badge: None,
            newest: HashMap::new(),
            opened: None,
            done: VecDeque::new(),
            words: HashMap::new(),
            alerts: vec![],
            unread: None,
            recent: HashMap::new(),
            chimed: None,
            sent: vec![],
            folders: HashMap::new(),
            dms: HashSet::new(),
            agents: HashSet::new(),
        }
    }

    /// `DECO_NOTIFY_DEMO=1`: its sample numbers show with no account.
    pub fn demo(&self) -> bool {
        self.demo.is_some()
    }

    /// Another account signed in: what it has now is its baseline, not news.
    pub fn forget(&mut self) {
        let (prefs, badge) = (std::mem::take(&mut self.prefs), self.badge.take());
        let (folders, dms) = (std::mem::take(&mut self.folders), std::mem::take(&mut self.dms));
        *self = Self { badge, folders, dms, ..Self::with(prefs, self.on, self.can_banner, self.demo) }; // the Dock still shows it
    }

    pub fn save(&self, storage: &mut dyn eframe::Storage) {
        if crate::cache_on() {
            eframe::set_value(storage, KEY, &self.prefs);
        }
    }

    /// Which folder each rail room is in and which rooms are DMs (main.rs `apply_levels`, when the rooms change).
    pub fn rooms(&mut self, folders: HashMap<String, String>, dms: HashSet<String>) {
        (self.folders, self.dms) = (folders, dms);
    }

    /// A room's level: its own, else its folder's, else the default (mute.rs).
    pub fn level(&self, room: &str) -> Level {
        self.prefs.levels.of(room, self.folders.get(room).map(String::as_str))
    }

    pub fn set_level(&mut self, room: &str, level: Level) {
        let folder = self.folders.get(room).cloned();
        self.prefs.levels.set_room(room, folder.as_deref(), level);
    }

    pub fn folder_level(&self, folder: &str) -> Level {
        self.prefs.levels.of_folder(folder)
    }

    pub fn set_folder_level(&mut self, folder: &str, level: Level) {
        self.prefs.levels.set_folder(folder, level);
    }

    /// A line in `room` alerts at its level: any at Tudo; at Só @menções only one for you (`for_you`, or any in a DM).
    fn lets(&self, room: &str, for_you: bool) -> bool {
        let level = self.level(room);
        level.alerts_all() || (level.alerts_for_you() && (for_you || self.dms.contains(room)))
    }

    /// A room's live state: the open room's or a warm one's. New lines since the last state alert you.
    pub fn room(&mut self, room: &Room, here: &Here) {
        let Some(me) = room.live.as_ref().map(|l| l.me.clone()).filter(|_| self.on) else { return };
        let newest = room.messages.iter().map(|m| m.id).max().unwrap_or(0);
        let prev = self.newest.get(&room.room_id).copied();
        self.newest.insert(room.room_id.clone(), prev.unwrap_or(0).max(newest));
        let open = here.room.as_deref() == Some(room.room_id.as_str());
        if open && self.opened.as_deref() != Some(room.room_id.as_str()) {
            self.opened = Some(room.room_id.clone());
            return; // just opened: its lines are on screen now, not news
        }
        let Some(prev) = prev else { return };
        let now = crate::live_ui::now_ms();
        for m in room.messages.iter().filter(|m| m.id > prev && now - ts(m) < FRESH_MS) {
            let Some(names_you) = alerts(m, room, &me, &self.agents) else { continue };
            let line = Line { key: format!("{} m{}", room.room_id, m.id), thread: m.epic_id.clone().unwrap_or_else(|| "main".into()), title: title(m, room), body: body(&m.text) };
            if open {
                self.open_line(&room.room_id, line, names_you, here);
            } else if !self.words.get(&room.room_id).is_some_and(|(_, named, _)| *named && !names_you) {
                // a warm room: the server's alert says whether this is for you; keep the line as its words
                self.words.insert(room.room_id.clone(), (line, names_you, Instant::now()));
            }
        }
    }

    /// A line in the open room (the web's in-app policy).
    fn open_line(&mut self, room: &str, line: Line, names_you: bool, here: &Here) {
        if !self.lets(room, names_you) || !self.first(&line.key) {
            return;
        }
        if !here.focused {
            self.banner(room, line);
        } else if names_you || !here.sees(room, &line.thread) {
            self.chime();
        }
    }

    /// /api/me's waits: a conversation that became unread for you (a new `u<thread>` wait) is told once, as the
    /// server's push (src/book.ts pingUnread); the other waits (asks, tasks, your agent's questions) are not news on
    /// their own: they make their conversation unread, and that is the banner.
    pub fn waits(&mut self, list: &[Wait], here: &Here) {
        if !self.on {
            return;
        }
        let unread: Vec<&Wait> = list.iter().filter(|w| w.r#ref.starts_with('u')).collect();
        let now: HashSet<String> = unread.iter().map(|w| tag(&w.book_id, &w.thread)).collect();
        let Some(told) = self.unread.as_mut() else {
            // the first answer is the baseline: what was unread at launch is not news
            self.unread = Some(now.into_iter().map(|t| (t, (true, Instant::now()))).collect());
            return;
        };
        // read since: told again on the next line that makes it unread (an alert's conversation waits for its wait)
        told.retain(|t, (seen, at)| now.contains(t) || (!*seen && at.elapsed() < UNREAD_HOLD));
        let mut new: Vec<&Wait> = vec![];
        for w in unread {
            match told.get_mut(&tag(&w.book_id, &w.thread)) {
                Some((seen, _)) => *seen = true,
                None => {
                    told.insert(tag(&w.book_id, &w.thread), (true, Instant::now()));
                    new.push(w);
                }
            }
        }
        for w in new {
            if let Some(line) = wait_line(w, self.dms.contains(&w.book_id)) {
                self.for_you(&w.book_id, line, here);
            }
        }
    }

    /// `/realtime` `alert {book, thread, unread}`: something there is for you; its words come from a wait or the warm
    /// room, else plain. `unread`: the conversation became unread for you (pingUnread): not when it was told already.
    pub fn alert(&mut self, book: String, title: String, thread: String, unread: bool, here: &Here) {
        let thread = if thread.is_empty() { "main".to_string() } else { thread };
        let busy = self.recent.get(&book).is_some_and(|t| t.elapsed() < ROOM_QUIET);
        let told = unread && self.unread.as_ref().is_some_and(|u| u.contains_key(&tag(&book, &thread)));
        if !self.on || busy || told || !self.lets(&book, true) || here.room.as_deref() == Some(book.as_str()) || self.alerts.iter().any(|a| a.0 == book) {
            return;
        }
        self.alerts.push((book, title, Instant::now(), thread, unread));
    }

    /// A DM's call rings you (call_ui.rs): a banner while the window isn't focused (focused, its card says it). The
    /// server's own `alert` for that ring (src/book.ts ringStart notifies too) says nothing more: one waiting is dropped
    /// and the room is quiet for ROOM_QUIET. Not muted rooms' rule: a call rings like a phone (the web's card).
    pub fn ring(&mut self, book: &str, name: &str, here: &Here) {
        if !self.on {
            return;
        }
        self.alerts.retain(|a| a.0 != book);
        self.recent.insert(book.to_string(), Instant::now());
        if !here.focused {
            self.banner(book, Line { key: format!("{book} ring"), thread: "main".into(), title: name.to_string(), body: tr("Ligando para você…").into() });
        }
    }

    /// The ring's chime (call_ui.rs, again every RING_REPEAT while it rings): the Sound switch's.
    pub fn ring_chime(&mut self) {
        if self.on {
            self.chime();
        }
    }

    /// Something for you elsewhere (a wait, an alert): a banner unless you look at that thread.
    fn for_you(&mut self, room: &str, line: Line, here: &Here) {
        self.alerts.retain(|a| a.0 != room); // its words are here
        if !self.lets(room, true) || !self.first(&line.key) {
            return;
        }
        if here.sees(room, &line.thread) {
            self.chime();
        } else {
            self.banner(room, line);
        }
    }

    /// Once a frame: the badge, the alerts whose wait is over, a clicked banner's (room, thread).
    pub fn tick(&mut self, ctx: &egui::Context, here: &Here, live: bool, waiting: u32) -> Option<(String, String, Option<i64>)> {
        if !self.on {
            return None;
        }
        let shown = (live || self.demo.is_some()) && self.prefs.badge;
        if let Some(label) = badge_change(self.badge.as_deref(), waiting, shown) {
            #[cfg(all(target_os = "macos", not(test)))]
            crate::mac::dock_badge(label.as_deref());
            #[cfg(all(windows, not(test)))]
            crate::win::taskbar_badge(label.as_deref());
            #[cfg(all(target_os = "linux", not(test)))]
            crate::linux::launcher_badge(label.as_deref());
            self.badge = label;
        }
        let due: Vec<(String, String, Instant, String, bool)> = self.alerts.extract_if(.., |a| a.2.elapsed() >= ALERT_WAIT).collect();
        for (book, title, _, thread, unread) in due {
            if unread {
                let told = self.unread.get_or_insert_with(HashMap::new);
                // its `u` wait came in the meantime and was told
                if told.contains_key(&tag(&book, &thread)) {
                    continue;
                }
                told.insert(tag(&book, &thread), (false, Instant::now()));
            }
            let line = match self.words.remove(&book) {
                Some((l, _, at)) if at.elapsed() < WORDS_FOR && !self.done.contains(&l.key) => l,
                _ => Line {
                    key: format!("{book} alert {}", crate::live_ui::now_ms()),
                    thread,
                    title: if title.is_empty() { "deco.chat".into() } else { title },
                    body: tr("Nova mensagem pra você").into(),
                },
            };
            self.for_you(&book, line, here);
        }
        if !self.alerts.is_empty() {
            ctx.request_repaint_after(ALERT_WAIT);
        }
        if self.demo.is_some_and(|(_, step)| step < 3) {
            ctx.request_repaint_after(Duration::from_millis(500)); // its steps are timed
        }
        #[cfg(all(target_os = "macos", not(test)))]
        let clicked = crate::mac::take_clicks().pop();
        #[cfg(any(not(target_os = "macos"), test))]
        let clicked: Option<String> = None;
        clicked.and_then(|id| {
            let mut parts = id.split('\t');
            let (room, thread) = (parts.next()?, parts.next()?);
            Some((room.to_string(), thread.to_string(), parts.next().and_then(|m| m.parse().ok())))
        })
    }

    /// Records `key` as notified; false when it already was.
    fn first(&mut self, key: &str) -> bool {
        if self.done.iter().any(|k| k == key) {
            return false;
        }
        if self.done.len() >= KEEP {
            self.done.pop_front();
        }
        self.done.push_back(key.to_string());
        true
    }

    fn banner(&mut self, room: &str, line: Line) {
        self.recent.insert(room.to_string(), Instant::now());
        if !self.prefs.banners || !self.can_banner {
            return self.chime(); // no banner: the sound still says something came
        }
        // room and thread (a click opens that conversation): one banner per conversation, a newer one replaces it in
        // Notification Center (the web push's tag vb-<room>-<thread>)
        let id = format!("{room}\t{}\t", line.thread);
        self.record(Sent::Banner { id: id.clone(), title: line.title.clone(), body: line.body.clone(), sound: self.prefs.sound });
        #[cfg(all(target_os = "macos", not(test)))]
        crate::mac::banner(crate::mac::Banner { id, group: room.to_string(), title: line.title, body: line.body, sound: self.prefs.sound });
    }

    fn chime(&mut self) {
        if !self.prefs.sound || self.chimed.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return;
        }
        self.chimed = Some(Instant::now());
        self.record(Sent::Chime);
        #[cfg(all(target_os = "macos", not(test)))]
        crate::mac::play_sound(CHIME);
        #[cfg(all(windows, not(test)))]
        crate::win::chime();
        // the sound theme's through libcanberra's player, when the system has one (else silent, as before)
        #[cfg(all(target_os = "linux", not(test)))]
        let _ = std::thread::spawn(|| std::process::Command::new("canberra-gtk-play").args(["-i", "message-new-instant"]).status());
    }

    fn record(&mut self, s: Sent) {
        if self.sent.len() >= 16 {
            self.sent.remove(0);
        }
        self.sent.push(s);
    }

    /// `DECO_NOTIFY_DEMO=1`: sample waits through the real path: one at once (the baseline, no banner), two more
    /// conversations unread after 2 s (two banners, the Dock's 3); at 5 s it prints what the Dock shows and what was sent.
    pub fn demo_waits(&mut self) -> Option<Vec<Wait>> {
        let (born, step) = self.demo?;
        let w = |r: &str, author: &str, text: &str| Wait {
            book_id: "demo".into(),
            room: "deco.chat Desktop".into(),
            r#ref: r.into(),
            thread: "main".into(),
            author: format!("{author}@example.test"),
            author_name: Some(author.into()),
            text: text.into(),
            ..Default::default()
        };
        let base = w("umain", "Ana", "primeira");
        let t = born.elapsed();
        let out = match step {
            0 => Some(vec![base]),
            // two conversations become unread (Bia's thread, your agent's question), each told once; the ask (m) of
            // the same thread is no banner of its own
            1 if t > Duration::from_secs(2) => Some(vec![
                base,
                Wait { thread: "e2".into(), topic: Some("Notificações".into()), ..w("ue2", "Bia", "Pode revisar o PR das notificações?") },
                Wait { thread: "e2".into(), ..w("m2", "Bia", "Pode revisar o PR das notificações?") },
                Wait { thread: "e1".into(), author: String::new(), author_name: None, ..w("ue1", "Claude", "Seu agent espera você: posso rodar os testes?") },
            ]),
            2 if t > Duration::from_secs(5) => {
                #[cfg(target_os = "macos")]
                eprintln!("notify demo: dock badge {:?}, sent {:?}", crate::mac::dock_badge_label(), self.sent);
                None
            }
            _ => return None,
        };
        self.demo = Some((born, step + 1));
        out
    }

    /// The account menu's rows under Tema: banners, sound, the Dock's number and Silenciar tudo, each a switch (the
    /// web's Settings → Dispositivo has Notificações and Som). True when Silenciar tudo changed (the rail's marks follow).
    pub fn prefs_ui(&mut self, ui: &mut egui::Ui, p: &Palette, hits: &mut Hits) -> bool {
        ui.add_space(6.0);
        ui.label(RichText::new(tr("Notificações")).size(12.0).color(p.muted_fg));
        let quiet_was = self.prefs.levels.quiet_all;
        let rows: [(&str, &str, &mut bool); 4] = [
            ("banners", "Banners", &mut self.prefs.banners),
            ("sound", "Som", &mut self.prefs.sound),
            ("badge", "Número no ícone do app", &mut self.prefs.badge),
            ("quiet_all", "Silenciar tudo", &mut self.prefs.levels.quiet_all),
        ];
        for (key, label, on) in rows {
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(r, radius::SM, p.sidebar_accent);
            }
            ui.painter().text(pos2(r.left() + 4.0, r.center().y), egui::Align2::LEFT_CENTER, tr(label), egui::FontId::proportional(14.0), p.foreground);
            let sw = egui::Rect::from_min_size(pos2(r.right() - 36.0, r.center().y - 9.0), vec2(32.0, 18.0));
            crate::people::switch(ui.painter(), sw, *on, true, p);
            hits.insert(format!("notify_{key}"), r);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                *on = !*on;
            }
        }
        // macOS refused the banners (web NotifyOffer / pwa copy `denied` + `howAllow`): say so and where to allow them
        if self.prefs.banners && refused() {
            ui.add_space(4.0);
            ui.label(RichText::new(tr("Bloqueadas no macOS. Permita as notificações do deco.chat nos Ajustes do Sistema.")).size(12.0).color(p.destructive));
            let how = ui.add(egui::Button::new(RichText::new(tr("Como permitir")).size(12.0).color(p.foreground)).small());
            hits.insert("notify_how_allow".into(), how.rect);
            if how.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                #[cfg(target_os = "macos")]
                crate::mac::open_notification_settings();
            }
            ui.add_space(2.0);
        }
        ui.label(RichText::new(tr("Silenciar tudo: só @menções em toda sala. Pra uma sala ou pasta, clique nela com o botão direito no trilho.")).size(11.0).color(p.muted_fg));
        self.prefs.levels.quiet_all != quiet_was
    }

    /// The account menu opened: read the permission again (System Settings may have changed it since).
    pub fn recheck(&self) {
        #[cfg(target_os = "macos")]
        if self.can_banner {
            crate::mac::read_permission();
        }
    }
}

/// macOS refused this app's banners (mac.rs reads the permission at start, on the first banner and when the account
/// menu opens). `DECO_NOTIFY_BLOCKED=1` shows it in a scripted run (a screenshot of the help). Windows and Linux: no
/// permission to refuse (the toast/notification daemon shows or drops it).
fn refused() -> bool {
    let scripted = !crate::cache_on() && std::env::var_os("DECO_NOTIFY_BLOCKED").is_some();
    #[cfg(target_os = "macos")]
    let refused = crate::mac::banners_refused();
    #[cfg(not(target_os = "macos"))]
    let refused = false;
    scripted || refused
}

/// The Dock's label: the conversations unread for you, none at 0 (web notifications/appBadge.ts).
pub fn badge_label(waiting: u32) -> Option<String> {
    match waiting {
        0 => None,
        1..=99 => Some(waiting.to_string()),
        _ => Some("99+".into()),
    }
}

/// The icon's next label when it differs from the one shown (web appBadge.ts `createAppBadge`: set only on change, 0
/// clears); None when nothing is to be done. `shown`: signed in (or the demo) and the "Número no ícone do app" switch on.
pub fn badge_change(current: Option<&str>, waiting: u32, shown: bool) -> Option<Option<String>> {
    let next = badge_label(waiting).filter(|_| shown);
    (next.as_deref() != current).then_some(next)
}

/// 3x5 digits and "+" for the Windows taskbar overlay (`overlay_pixels`): each row's 3 bits, left bit first.
#[cfg_attr(not(windows), allow(dead_code))] // drawn on Windows only (win.rs); tested everywhere
const GLYPHS: [(char, [u8; 5]); 11] = [
    ('0', [0b111, 0b101, 0b101, 0b101, 0b111]),
    ('1', [0b010, 0b110, 0b010, 0b010, 0b111]),
    ('2', [0b111, 0b001, 0b111, 0b100, 0b111]),
    ('3', [0b111, 0b001, 0b111, 0b001, 0b111]),
    ('4', [0b101, 0b101, 0b111, 0b001, 0b001]),
    ('5', [0b111, 0b100, 0b111, 0b001, 0b111]),
    ('6', [0b111, 0b100, 0b111, 0b101, 0b111]),
    ('7', [0b111, 0b001, 0b010, 0b010, 0b010]),
    ('8', [0b111, 0b101, 0b111, 0b101, 0b111]),
    ('9', [0b111, 0b101, 0b111, 0b001, 0b111]),
    ('+', [0b000, 0b010, 0b111, 0b010, 0b000]),
];

/// The Windows taskbar's overlay icon for `label` (badge_label's "1".."99+"): a red circle (the badge's
/// `--vb-destructive`) with the number in white, `size` x `size` (16 per 100 % scale), rows top-down, 0xAARRGGBB with
/// straight alpha (what CreateIconIndirect takes). The Windows form of the web's Badging API (appBadge.ts), whose
/// taskbar badge is this overlay.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn overlay_pixels(label: &str, size: u32) -> Vec<u32> {
    const RED: u32 = 0xdf2225;
    let scale = (size / 16).max(1) as i32;
    let n = size as i32;
    let r = size as f32 / 2.0;
    let mut px: Vec<u32> = (0..n * n)
        .map(|i| {
            let (x, y) = ((i % n) as f32 + 0.5 - r, (i / n) as f32 + 0.5 - r);
            let a = (r - (x * x + y * y).sqrt()).clamp(0.0, 1.0); // a soft edge, one pixel wide
            ((a * 255.0).round() as u32) << 24 | RED
        })
        .collect();
    let glyphs: Vec<[u8; 5]> = label.chars().filter_map(|c| GLYPHS.iter().find(|g| g.0 == c).map(|g| g.1)).collect();
    let cells = glyphs.len() as i32;
    let (w, h) = ((cells * 4 - 1).max(0) * scale, 5 * scale);
    let (left, top) = ((n - w) / 2, (n - h) / 2);
    for (k, rows) in glyphs.iter().enumerate() {
        for (row, bits) in rows.iter().enumerate() {
            for col in 0..3 {
                if bits >> (2 - col) & 1 == 0 {
                    continue;
                }
                for dy in 0..scale {
                    for dx in 0..scale {
                        let x = left + (k as i32 * 4 + col) * scale + dx;
                        let y = top + row as i32 * scale + dy;
                        if (0..n).contains(&x) && (0..n).contains(&y) {
                            px[(y * n + x) as usize] = 0xffffffff;
                        }
                    }
                }
            }
        }
    }
    px
}

/// The web's notificationPolicy: None when this line alerts nobody (yours, quiet, gone, or not for you: an agent's
/// anywhere, anyone's in a thread); else whether it names you. `agents`: your agents' ids here.
pub fn alerts(m: &Message, room: &Room, me: &str, agents: &HashSet<String>) -> Option<bool> {
    let author = crate::person(&m.from).1;
    let bot = m.by_agent || m.from == "@vibe";
    if (author == me && !bot) || m.quiet || m.deleted {
        return None;
    }
    let text = display_text(&m.text);
    let (tags, links) = (tags(&text), links(&text));
    let named = names_you(&text, room, me);
    let for_me = m.for_who.as_deref() == Some(me);
    let to_me = m.reply_to.and_then(|r| room.messages.iter().find(|x| x.id == r)).is_some_and(|x| crate::person(&x.from).1 == me);
    // in a DM the other person's agent is for you only when it names you
    let to_my_agent = !crate::live::is_dm_id(&room.room_id) && links.iter().any(|e| matches!(e, Entity::Agent(id) if agents.contains(id)));
    let thread = m.epic_id.as_deref().is_some_and(|t| t != "main");
    let to_all = thread && !bot && tags.iter().any(|t| matches!(t.as_str(), "room" | "sala" | "todos"));
    let for_you = (bot && author == me) || named || for_me || to_me || to_my_agent || to_all;
    // in main, a person's line alerts whoever it is for
    (for_you || (!bot && !thread)).then_some(named)
}

/// Your agents' ids in a room, from `GET /api/books/<id>/agents`: the roster's, the removed ones too (an old link names
/// one by its id), and the callable rows that are agents.
pub fn my_agents(data: &Value, me: &str) -> HashSet<String> {
    let rows = move |k: &str| data[k].as_array().into_iter().flatten().filter(move |r| r["email"] == me);
    let roster = ["roster", "roster_removed"].into_iter().flat_map(rows).filter_map(|r| r["agent_id"].as_str());
    let callable = rows("callable").filter(|r| r["source"] == "agent").filter_map(|r| r["id"].as_str());
    roster.chain(callable).filter(|id| !id.is_empty()).map(str::to_string).collect()
}

/// The people and agents that `text` names by a mention link (`[@label](…/u/<uid>)`, `(…/a/<id>)`): the id counts, the
/// label does not.
fn links(text: &str) -> Vec<Entity> {
    let url = |(a, b, _): (usize, usize, String)| {
        let link: String = text.chars().skip(a).take(b - a).collect();
        let (_, url) = link.rsplit_once("](")?;
        entity_of(url.strip_suffix(')')?, crate::mention::origin())
    };
    crate::composer::mention_links(text).into_iter().filter_map(url).collect()
}

/// Whether `text` names `me` (web mentionedIn): a mention link to your uid, your @handle or your email's name.
pub(crate) fn names_you(text: &str, room: &Room, me: &str) -> bool {
    let uid = room.live.as_ref().and_then(|l| l.uids.get(me));
    names(&tags(text), room, me) || links(text).iter().any(|e| matches!(e, Entity::Person(id) if Some(id) == uid))
}

/// Whether one of `tags` is `me` (the web's `@handle` match): the handle the room gives them, or their email's name.
fn names(tags: &[String], room: &Room, me: &str) -> bool {
    let fold = crate::composer::fold;
    let mut mine: Vec<String> = room.members.iter().filter_map(|m| m.split_once(" @")).filter(|(e, _)| *e == me).map(|(_, h)| fold(h)).collect();
    mine.push(fold(me.split('@').next().unwrap_or(me)));
    tags.iter().any(|t| mine.contains(t))
}

/// `text` without its code (web shared/refs/parse.ts codeRanges): ``` and ~~~ blocks, and `spans` on one line.
fn without_code(text: &str) -> String {
    let mut out = String::new();
    let mut fence: Option<(char, usize)> = None;
    for line in text.split('\n') {
        let body = line.trim_start_matches(' ');
        let mark = body.chars().next().filter(|c| line.len() - body.len() <= 3 && matches!(c, '`' | '~'));
        let mark = mark.map(|c| (c, body.chars().take_while(|x| *x == c).count())).filter(|m| m.1 >= 3);
        match (fence, mark) {
            (Some((c, n)), Some((c2, n2))) if c == c2 && n2 >= n && body[n2..].trim().is_empty() => fence = None,
            (None, Some(m)) => fence = Some(m),
            (None, None) => {
                let mut rest = line;
                while let Some(i) = rest.find('`') {
                    let n = rest[i..].bytes().take_while(|b| *b == b'`').count();
                    let (open, after) = rest.split_at(i + n);
                    // the next run of as many backticks closes it
                    let mut at = 0;
                    let close = loop {
                        let Some(j) = after[at..].find('`').map(|j| at + j) else { break None };
                        let m = after[j..].bytes().take_while(|b| *b == b'`').count();
                        if m == n {
                            break Some(j + m);
                        }
                        at = j + m;
                    };
                    match close {
                        Some(end) => (out.push_str(&open[..i]), rest = &after[end..]),
                        None => (out.push_str(open), rest = after),
                    };
                }
                out.push_str(rest);
            }
            _ => {}
        }
        out.push('\n');
    }
    out
}

/// The plain @tags of `text` outside its code, folded (a mention link's label is not one).
fn tags(text: &str) -> Vec<String> {
    let text = without_code(text);
    let mut prev = ' ';
    let mut out = vec![];
    for (i, c) in text.char_indices() {
        if c == '@' && (prev.is_whitespace() || prev == '(') {
            let handle: String = text[i + 1..].chars().take_while(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-')).collect();
            let handle = crate::composer::fold(handle.trim_end_matches(['.', '_', '-']));
            if !handle.is_empty() {
                out.push(handle);
            }
        }
        prev = c;
    }
    out
}

/// The web's notificationTitle: "Ana · Produto", "Agente · Produto", "chat · Produto"; a DM only who wrote.
fn title(m: &Message, room: &Room) -> String {
    let who = if m.from == "@vibe" {
        crate::api::CHAT_NAME.into()
    } else if m.by_agent {
        tr("Agente").to_string()
    } else {
        crate::person(&m.from).0
    };
    if room.room_id.starts_with("dm") || room.title.is_empty() { who } else { format!("{who} · {}", room.title) }
}

/// One line of the message for the banner's body.
pub(crate) fn body(text: &str) -> String {
    let flat = display_text(text).split_whitespace().collect::<Vec<_>>().join(" ");
    match flat.char_indices().nth(180) {
        Some((i, _)) => format!("{}…", &flat[..i]),
        None if flat.is_empty() => "…".into(),
        None => flat,
    }
}

/// A new wait's banner (the server's push titles, src/book.ts). Open threads of yours (e…) are state, not news. A
/// conversation unread for you (u…): who wrote and where ("Bia · Produto"; a DM: only who), else the place.
pub(crate) fn wait_line(w: &Wait, dm: bool) -> Option<Line> {
    let kind = w.r#ref.get(..1)?;
    let id = &w.r#ref[1..];
    let name = match (w.author.as_str(), w.author_name.as_deref().filter(|n| !n.is_empty())) {
        ("ai", _) => crate::api::CHAT_NAME.into(),
        (_, Some(n)) => n.to_string(),
        (a, None) => a.split('@').next().unwrap_or(a).to_string(),
    };
    let (what, key) = match kind {
        "m" => (trf("{name} espera sua resposta", &[("name", &name)]), format!("{} m{id}", w.book_id)),
        "a" | "b" => (tr("Seu agent espera você").to_string(), format!("{} m{id}", w.book_id)),
        "r" => (trf("{name} respondeu", &[("name", &name)]), format!("{} {}", w.book_id, w.r#ref)),
        "t" => (tr("Tarefa pra revisar").to_string(), format!("{} {}", w.book_id, w.r#ref)),
        "u" => {
            let key = format!("{} {} {}", w.book_id, w.r#ref, w.ts);
            let thread = if w.thread.is_empty() { "main".to_string() } else { w.thread.clone() };
            let place = w.topic.clone().filter(|t| !t.is_empty() && thread != "main").map_or_else(|| w.room.clone(), |t| if w.room.is_empty() { t } else { format!("{t} · {}", w.room) });
            let title = match (w.author.is_empty(), dm || place.is_empty()) {
                (true, _) if place.is_empty() => "deco.chat".to_string(),
                (true, _) => place,
                (false, true) => name,
                (false, false) => format!("{name} · {place}"),
            };
            return Some(Line { key, thread, title, body: body(&w.text) });
        }
        _ => return None,
    };
    let title = if w.room.is_empty() { what } else { format!("{what} · {}", w.room) };
    let thread = if w.thread.is_empty() { "main".to_string() } else { w.thread.clone() };
    Some(Line { key, thread, title, body: body(&w.text) })
}

fn ts(m: &Message) -> i64 {
    chrono::DateTime::parse_from_rfc3339(&m.at).map_or(0, |t| t.timestamp_millis())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badge_label_caps_at_99_and_clears_at_0() {
        assert_eq!(badge_label(0), None);
        assert_eq!(badge_label(7).as_deref(), Some("7"));
        assert_eq!(badge_label(99).as_deref(), Some("99"));
        assert_eq!(badge_label(100).as_deref(), Some("99+"));
    }

    #[test]
    fn badge_changes_only_when_the_label_does() {
        assert_eq!(badge_change(None, 3, true), Some(Some("3".into())));
        assert_eq!(badge_change(Some("3"), 3, true), None);
        assert_eq!(badge_change(Some("99+"), 250, true), None); // 120 → 250: still "99+"
        assert_eq!(badge_change(Some("3"), 0, true), Some(None)); // 0 clears
        assert_eq!(badge_change(None, 0, true), None);
        assert_eq!(badge_change(Some("3"), 3, false), Some(None)); // signed out or the switch off
        assert_eq!(badge_change(None, 3, false), None);
    }

    #[test]
    fn overlay_is_a_red_circle_with_the_number_in_white() {
        for size in [16, 24, 32] {
            for label in ["1", "8", "42", "99+"] {
                let px = overlay_pixels(label, size);
                let n = size as usize;
                assert_eq!(px.len(), n * n);
                assert_eq!(px[0] >> 24, 0, "the corner is clear");
                let white: Vec<usize> = (0..px.len()).filter(|&i| px[i] == 0xffffffff).collect();
                assert!(!white.is_empty(), "{label} draws");
                let r = size as f32 / 2.0;
                for i in white {
                    let (x, y) = ((i % n) as f32 + 0.5 - r, (i / n) as f32 + 0.5 - r);
                    assert!((x * x + y * y).sqrt() < r - 1.0, "{label} at {size} stays inside the circle");
                }
                assert_eq!(px[n / 2 * n + 1] & 0xffffff, 0xdf2225, "red around it");
            }
        }
        // "99+" is three glyphs wide, "9" one
        let ink = |l| overlay_pixels(l, 16).iter().filter(|&&p| p == 0xffffffff).count();
        assert!(ink("99+") > ink("99") && ink("99") > ink("9"));
    }
}
