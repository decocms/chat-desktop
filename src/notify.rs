//! Native notifications, fed by what the rail already knows (no count of its own): the Dock badge, banners and the
//! chime. The outputs are AppKit / UserNotifications calls in mac.rs; this file decides.
//!
//! - Badge: the cube's red number, every /api/me wait (the web's Inbox count, its tab title's `(N)`); with none, "•"
//!   while a rail room has news from people (the rail's foreground pill; not the open room, not one a level quiets);
//!   else nothing. Set only when it changes. Nada rooms' waits are out of the number (main.rs `recount`).
//! - What alerts you is the web's (notifications/policy.ts `notificationPolicy`) and the server's pushes (src/book.ts
//!   `notify`): never your own lines, quiet lines, or an agent's line that is not for you.
//!   - The open room's lines: a banner while the window is not focused; focused, the chime when the line is in
//!     another thread or names you (the web's chime).
//!   - What waits on you (a new /api/me wait: an ask, your agent waiting on you, an answer to your Home ask, a task
//!     to review) and `/realtime` `alert {book}` (a mention or a DM in a room you don't have open): a banner, unless you
//!     look at that very thread (then the chime). An alert takes its words from a new wait or from the room's warm
//!     state (live.rs warm rooms), else it says "Nova mensagem pra você".
//!   - Each message once (room + id). A room's notification level (mute.rs) filters it: Só @menções lets only what
//!     is for you through (a mention, a DM, a wait, the server's alert), Nada nothing at all.
//! - A click on a banner brings the app forward on that room and thread.
//!
//! Off in scripted runs (bench, screenshots, probes); `DECO_NOTIFY_DEMO=1` runs it there on sample waits.

use crate::api::{Message, Room, RoomRef, Wait, display_text};
use crate::ds::radius;
use crate::i18n::{tr, trf};
use crate::mute::{Level, Levels};
use crate::probe::Hits;
use crate::theme::Palette;
use egui::{RichText, Sense, pos2, vec2};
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

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Prefs {
    /// macOS banners.
    pub banners: bool,
    /// The banners' sound and the in-app chime.
    pub sound: bool,
    /// The number (or •) on the Dock icon.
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
    /// The waits seen ("book ref"); None until the first /api/me (what was there at launch is not news).
    waits: Option<HashSet<String>>,
    /// Per room, the newest message id looked at; a room's first state is only its baseline.
    newest: HashMap<String, i64>,
    /// The open room whose state came since it opened: the state a room opens with is what you are about to read.
    opened: Option<String>,
    /// Keys already notified, oldest first.
    done: VecDeque<String>,
    /// Per room, its warm state's newest line for you not notified yet (and whether it names you): an alert's words.
    words: HashMap<String, (Line, bool, Instant)>,
    /// `alert {book}`s waiting for their words: (book, title, when).
    alerts: Vec<(String, String, Instant)>,
    /// When each room last bannered.
    recent: HashMap<String, Instant>,
    chimed: Option<Instant>,
    /// The last few things sent.
    pub sent: Vec<Sent>,
    /// Each rail room's folder, for the levels a room inherits (`rooms`).
    folders: HashMap<String, String>,
    /// The DMs: every line there is for you.
    dms: HashSet<String>,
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
            waits: None,
            newest: HashMap::new(),
            opened: None,
            done: VecDeque::new(),
            words: HashMap::new(),
            alerts: vec![],
            recent: HashMap::new(),
            chimed: None,
            sent: vec![],
            folders: HashMap::new(),
            dms: HashSet::new(),
        }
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
            let Some(names_you) = alerts(m, room, &me) else { continue };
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

    /// /api/me's waits: the new ones are for you.
    pub fn waits(&mut self, list: &[Wait], here: &Here) {
        if !self.on {
            return;
        }
        let key = |w: &Wait| format!("{} {}", w.book_id, w.r#ref);
        let Some(seen) = self.waits.replace(list.iter().map(key).collect()) else { return };
        for w in list.iter().filter(|w| !seen.contains(&key(w))) {
            if let Some(line) = wait_line(w) {
                self.for_you(&w.book_id, line, here);
            }
        }
    }

    /// `/realtime` `alert {book}`: something there is for you; its words come from a wait or the warm room, else plain.
    pub fn alert(&mut self, book: String, title: String, here: &Here) {
        let busy = self.recent.get(&book).is_some_and(|t| t.elapsed() < ROOM_QUIET);
        if !self.on || busy || !self.lets(&book, true) || here.room.as_deref() == Some(book.as_str()) || self.alerts.iter().any(|a| a.0 == book) {
            return;
        }
        self.alerts.push((book, title, Instant::now()));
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
    pub fn tick(&mut self, ctx: &egui::Context, here: &Here, live: bool, waiting: u32, rooms: &[RoomRef]) -> Option<(String, String, Option<i64>)> {
        if !self.on {
            return None;
        }
        let shown = (live || self.demo.is_some()) && self.prefs.badge;
        let label = badge_label(waiting, rooms, here.room.as_deref()).filter(|_| shown);
        if label != self.badge {
            #[cfg(all(target_os = "macos", not(test)))]
            crate::mac::dock_badge(label.as_deref());
            self.badge = label;
        }
        let due: Vec<(String, String, Instant)> = self.alerts.extract_if(.., |a| a.2.elapsed() >= ALERT_WAIT).collect();
        for (book, title, _) in due {
            let line = match self.words.remove(&book) {
                Some((l, _, at)) if at.elapsed() < WORDS_FOR && !self.done.contains(&l.key) => l,
                _ => Line {
                    key: format!("{book} alert {}", crate::live_ui::now_ms()),
                    thread: "main".into(),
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
        // room, thread, the message (a click scrolls to it): a newer banner of the same thread replaces it in Notification
        // Center only when it is the same message, so the id keeps room+thread first and the message last
        let msg = line.key.rsplit_once(" m").and_then(|(_, id)| id.parse::<i64>().ok()).map(|id| id.to_string()).unwrap_or_default();
        let id = format!("{room}\t{}\t{msg}", line.thread);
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
    /// after 2 s (two banners, the Dock's 3); at 5 s it prints what the Dock shows and what was sent.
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
        let base = w("m1", "Ana", "primeira");
        let t = born.elapsed();
        let out = match step {
            0 => Some(vec![base]),
            1 if t > Duration::from_secs(2) => Some(vec![base, w("m2", "Bia", "Pode revisar o PR das notificações?"), Wait { thread: "e1".into(), ..w("a3", "Claude", "Posso rodar os testes?") }]),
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
            ("badge", "Número no Dock", &mut self.prefs.badge),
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
        ui.label(RichText::new(tr("Silenciar tudo: só @menções em toda sala. Pra uma sala ou pasta, clique nela com o botão direito no trilho.")).size(11.0).color(p.muted_fg));
        self.prefs.levels.quiet_all != quiet_was
    }
}

/// The Dock's label: what waits on you, else "•" for news from people in a room on the rail, else none. `rooms` with
/// their levels applied (mute.rs): a quiet room has no news here.
pub fn badge_label(waiting: u32, rooms: &[RoomRef], open: Option<&str>) -> Option<String> {
    let news = || rooms.iter().any(|r| r.unread.as_deref() == Some("human") && Some(r.room_id.as_str()) != open);
    match waiting {
        0 if news() => Some("•".into()),
        0 => None,
        1..=99 => Some(waiting.to_string()),
        _ => Some("99+".into()),
    }
}

/// The web's notificationPolicy: None when this line alerts nobody (yours, quiet, gone, an agent's not for you);
/// else whether it names you.
pub fn alerts(m: &Message, room: &Room, me: &str) -> Option<bool> {
    let author = crate::person(&m.from).1;
    let bot = m.by_agent || m.from == "@vibe";
    if (author == me && !bot) || m.quiet || m.deleted {
        return None;
    }
    let named = names(&display_text(&m.text), room, me);
    let for_me = m.for_who.as_deref() == Some(me);
    let to_me = m.reply_to.and_then(|r| room.messages.iter().find(|x| x.id == r)).is_some_and(|x| crate::person(&x.from).1 == me);
    if bot && author != me && !named && !for_me && !to_me {
        return None;
    }
    Some(named)
}

/// Whether `text` @-names `me` (the web's `@handle` match): the handle the room gives them, or their email's name.
fn names(text: &str, room: &Room, me: &str) -> bool {
    let fold = crate::composer::fold;
    let mut mine: Vec<String> = room.members.iter().filter_map(|m| m.split_once(" @")).filter(|(e, _)| *e == me).map(|(_, h)| fold(h)).collect();
    mine.push(fold(me.split('@').next().unwrap_or(me)));
    let mut prev = ' ';
    let mut found = false;
    for (i, c) in text.char_indices() {
        if c == '@' && (prev.is_whitespace() || prev == '(') {
            let handle: String = text[i + 1..].chars().take_while(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-')).collect();
            let handle = fold(handle.trim_end_matches(['.', '_', '-']));
            found |= !handle.is_empty() && mine.contains(&handle);
        }
        prev = c;
    }
    found
}

/// The web's notificationTitle: "Ana · Produto", "Agente · Produto", "@vibe · Produto"; a DM only who wrote.
fn title(m: &Message, room: &Room) -> String {
    let who = if m.from == "@vibe" {
        "@vibe".to_string()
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

/// A new wait's banner (the server's push titles, src/book.ts). Open threads of yours (e…) are state, not news.
pub(crate) fn wait_line(w: &Wait) -> Option<Line> {
    let kind = w.r#ref.get(..1)?;
    let id = &w.r#ref[1..];
    let name = match (w.author.as_str(), w.author_name.as_deref().filter(|n| !n.is_empty())) {
        ("ai", _) => "@vibe".to_string(),
        (_, Some(n)) => n.to_string(),
        (a, None) => a.split('@').next().unwrap_or(a).to_string(),
    };
    let (what, key) = match kind {
        "m" => (trf("{name} espera sua resposta", &[("name", &name)]), format!("{} m{id}", w.book_id)),
        "a" | "b" => (tr("Seu agent espera você").to_string(), format!("{} m{id}", w.book_id)),
        "r" => (trf("{name} respondeu", &[("name", &name)]), format!("{} {}", w.book_id, w.r#ref)),
        "t" => (tr("Tarefa pra revisar").to_string(), format!("{} {}", w.book_id, w.r#ref)),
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
    use crate::live::Extra;

    const ME: &str = "ana@x.test";

    fn msg(id: i64, thread: &str, from: &str, text: &str) -> Message {
        Message {
            id,
            at: chrono::Utc::now().to_rfc3339(),
            epic_id: (thread != "main").then(|| thread.to_string()),
            from: from.into(),
            by_agent: false,
            from_agent: None,
            text: text.into(),
            reply_to: None,
            reply_quote: None,
            choices: None,
            files: vec![],
            card: None,
            reactions: None,
            via: None,
            tag: None,
            edited: false,
            deleted: false,
            poll: None,
            quiet: false,
            for_who: None,
            client_id: None,
            sent_via: None,
            agent_model: None,
            bot: None,
        }
    }

    fn room(id: &str, messages: Vec<Message>) -> Room {
        Room {
            room_id: id.into(),
            title: "Produto".into(),
            messages,
            members: vec!["ana@x.test @aninha".into(), "bia@x.test @bia".into()],
            live: Some(Extra { me: ME.into(), ..Default::default() }),
            ..Default::default()
        }
    }

    fn notifier() -> Notifier {
        Notifier::with(Prefs::default(), true, true, None)
    }

    fn here(focused: bool, room: &str, thread: &str) -> Here {
        Here { focused, looking: true, room: Some(room.into()), thread: thread.into() }
    }

    fn banners(n: &Notifier) -> Vec<String> {
        n.sent.iter().filter_map(|s| if let Sent::Banner { title, .. } = s { Some(title.clone()) } else { None }).collect()
    }

    #[test]
    fn policy_as_the_web() {
        let bia = "Bia <bia@x.test>";
        let r = room("r1", vec![msg(1, "main", "Ana <ana@x.test>", "minha"), msg(2, "main", bia, "oi")]);
        assert_eq!(alerts(&r.messages[0], &r, ME), None, "your own line");
        assert_eq!(alerts(&r.messages[1], &r, ME), Some(false), "someone else's");
        assert_eq!(alerts(&msg(3, "main", bia, "fala @aninha!"), &r, ME), Some(true), "the room's handle for you");
        assert_eq!(alerts(&msg(3, "main", bia, "(@ana) olha"), &r, ME), Some(true), "your email's name");
        assert_eq!(alerts(&msg(3, "main", bia, "mail ana@x.test"), &r, ME), Some(false), "an email is no mention");
        let mut agent = msg(4, "main", bia, "feito");
        agent.by_agent = true;
        assert_eq!(alerts(&agent, &r, ME), None, "someone's agent, not for you");
        agent.reply_to = Some(1);
        assert_eq!(alerts(&agent, &r, ME), Some(false), "an agent answering you");
        let mut quiet = msg(5, "main", bia, "shh");
        quiet.quiet = true;
        assert_eq!(alerts(&quiet, &r, ME), None);
        let mut mine = msg(6, "main", "Ana <ana@x.test>", "pronto");
        mine.by_agent = true;
        assert_eq!(alerts(&mine, &r, ME), Some(false), "your own agent's line is for you");
    }

    #[test]
    fn open_room_banners_when_unfocused_and_chimes_elsewhere() {
        let mut n = notifier();
        let bia = "Bia <bia@x.test>";
        let mut r = room("r1", vec![msg(1, "main", bia, "velha")]);
        n.room(&r, &here(false, "r1", "main"));
        assert!(n.sent.is_empty(), "the first state is the baseline");
        r.messages.push(msg(2, "main", bia, "nova"));
        n.room(&r, &here(false, "r1", "main"));
        assert_eq!(banners(&n), ["Bia · Produto"]);
        n.room(&r, &here(false, "r1", "main"));
        assert_eq!(n.sent.len(), 1, "each message once");
        r.messages.push(msg(3, "main", bia, "na mesma thread"));
        n.room(&r, &here(true, "r1", "main"));
        assert_eq!(n.sent.len(), 1, "focused on that thread: nothing");
        r.messages.push(msg(4, "e1", bia, "em outra thread"));
        n.room(&r, &here(true, "r1", "main"));
        assert_eq!(n.sent.last(), Some(&Sent::Chime), "focused, another thread: the chime");
        n.set_level("r1", Level::Mentions);
        r.messages.push(msg(5, "main", bia, "silêncio"));
        n.room(&r, &here(false, "r1", "main"));
        assert_eq!(n.sent.len(), 2, "a muted room");
        n.set_level("r1", Level::All);
        n.room(&room("r2", vec![msg(1, "main", bia, "outra sala")]), &here(true, "r2", "main"));
        r.messages.push(msg(6, "e1", bia, "enquanto você estava em r2"));
        n.room(&r, &here(true, "r1", "main"));
        assert_eq!(n.sent.len(), 2, "the state a room opens with is read, not news");
    }

    #[test]
    fn new_waits_banner_once_and_launch_waits_dont() {
        let mut n = notifier();
        let w = |r: &str, thread: &str| Wait { book_id: "r2".into(), room: "Vendas".into(), r#ref: r.into(), thread: thread.into(), author: "bia@x.test".into(), author_name: Some("Bia".into()), text: "pode olhar?".into(), ..Default::default() };
        let away = here(true, "r1", "main");
        n.waits(&[w("m7", "main")], &away);
        assert!(n.sent.is_empty(), "what waited at launch");
        n.waits(&[w("m7", "main"), w("m8", "e2"), w("e9", "e9")], &away);
        let b = banners(&n);
        assert!(b.len() == 1 && b[0].starts_with("Bia ") && b[0].ends_with(" · Vendas"), "open threads (e…) are not news: {b:?}");
        assert!(matches!(&n.sent[0], Sent::Banner { id, .. } if id == "r2\te2\t8"), "the click goes to its thread and message");
        n.waits(&[w("m8", "e2")], &away);
        n.waits(&[w("m8", "e2"), w("a8", "e2")], &away);
        assert_eq!(n.sent.len(), 1, "the same message as an agent's wait: already told");
        n.waits(&[w("m8", "e2"), w("m10", "main")], &here(true, "r2", "main"));
        assert_eq!(n.sent.last(), Some(&Sent::Chime), "you look at that thread: the chime only");
    }

    #[test]
    fn alerts_take_their_words_from_a_warm_room() {
        let ctx = egui::Context::default();
        let mut n = notifier();
        let away = here(true, "r1", "main");
        let bia = "Bia <bia@x.test>";
        let mut warm = room("r3", vec![msg(1, "main", bia, "velha")]);
        n.room(&warm, &away);
        warm.messages.push(msg(2, "main", bia, "@aninha vem ver"));
        n.room(&warm, &away);
        assert!(n.sent.is_empty(), "a warm room's line waits for the server's alert");
        n.alert("r3".into(), "Produto".into(), &away);
        n.alert("r1".into(), "Aberta".into(), &away);
        n.alerts.iter_mut().for_each(|a| a.2 -= ALERT_WAIT);
        n.tick(&ctx, &away, true, 0, &[]);
        assert_eq!(banners(&n), ["Bia · Produto"], "its words, and no alert for the open room");
        n.alert("r3".into(), "Produto".into(), &away);
        assert!(n.alerts.is_empty(), "≤1 per room every 20 s");
        n.alert("r4".into(), "Suporte".into(), &away);
        n.alerts.iter_mut().for_each(|a| a.2 -= ALERT_WAIT);
        n.tick(&ctx, &away, true, 0, &[]);
        assert_eq!(banners(&n)[1], "Suporte", "no words: the room's name");
    }

    #[test]
    fn a_ring_banners_and_quiets_its_room_s_alert() {
        let mut n = notifier();
        let away = here(false, "r1", "main");
        // the server's alert for the same ring came first: the ring's banner replaces it
        n.alert("dm1".into(), "Bia".into(), &away);
        n.ring("dm1", "Bia", &away);
        assert!(n.alerts.is_empty());
        assert_eq!(banners(&n), ["Bia"]);
        assert!(matches!(&n.sent[0], Sent::Banner { id, body, .. } if id == "dm1\tmain\t" && body == tr("Ligando para você…")));
        n.alert("dm1".into(), "Bia".into(), &away);
        assert!(n.alerts.is_empty(), "and after it: the ring said it");
        n.ring("dm2", "Caio", &here(true, "r1", "main"));
        assert_eq!(n.sent.len(), 1, "focused: the card says it");
        n.ring_chime();
        assert_eq!(n.sent.last(), Some(&Sent::Chime));
        (n.chimed, n.prefs.sound) = (None, false);
        n.ring_chime();
        assert_eq!(n.sent.len(), 2, "the Sound switch off: silent");
        let mut off = Notifier::with(Prefs::default(), false, true, None);
        off.ring("dm1", "Bia", &away);
        off.ring_chime();
        assert!(off.sent.is_empty(), "scripted runs ring nothing");
    }

    #[test]
    fn badge_is_the_rails() {
        let r = |id: &str, unread: Option<&str>| RoomRef { room_id: id.into(), unread: unread.map(Into::into), ..Default::default() };
        let rooms = [r("a", Some("agent")), r("b", None)];
        assert_eq!(badge_label(0, &rooms, None), None);
        assert_eq!(badge_label(3, &rooms, None), Some("3".into()));
        assert_eq!(badge_label(140, &rooms, None), Some("99+".into()));
        let mut rooms = [r("a", Some("human"))];
        assert_eq!(badge_label(0, &rooms, None), Some("•".into()), "people's news");
        assert_eq!(badge_label(0, &rooms, Some("a")), None, "the open room has no pill");
        crate::mute::apply(&mut rooms[0], Level::Mentions, false);
        assert_eq!(badge_label(0, &rooms, None), None, "a muted room");
    }

    #[test]
    fn levels_filter_what_alerts() {
        let bia = "Bia <bia@x.test>";
        let away = here(false, "r0", "main");
        let mut n = notifier();
        n.rooms(HashMap::from([("r1".to_string(), "f".to_string())]), HashSet::from(["dm1".to_string()]));
        n.set_folder_level("f", Level::Mentions);
        assert_eq!(n.level("r1"), Level::Mentions, "r1 follows its folder");
        // the open room, window away: news doesn't banner, a mention does
        let mut r = room("r1", vec![msg(1, "main", bia, "velha")]);
        let open = here(false, "r1", "main");
        n.room(&r, &open);
        r.messages.push(msg(2, "main", bia, "novidade"));
        n.room(&r, &open);
        assert!(n.sent.is_empty(), "Só @menções: plain news is quiet");
        r.messages.push(msg(3, "main", bia, "@aninha olha isso"));
        n.room(&r, &open);
        assert_eq!(banners(&n).len(), 1, "a mention of you still banners");
        // a DM at Só @menções: every line is for you
        n.set_level("dm1", Level::Mentions);
        let mut d = room("dm1", vec![msg(1, "main", bia, "oi")]);
        n.room(&d, &here(false, "dm1", "main"));
        d.messages.push(msg(2, "main", bia, "tudo bem?"));
        n.room(&d, &here(false, "dm1", "main"));
        assert_eq!(banners(&n).len(), 2, "a DM line is a mention");
        // Nada: not even what waits on you, nor the server's alert
        n.set_level("r1", Level::Nothing);
        r.messages.push(msg(4, "main", bia, "@aninha de novo"));
        n.room(&r, &open);
        let w = Wait { book_id: "r1".into(), r#ref: "m9".into(), thread: "main".into(), author: "bia@x.test".into(), text: "?".into(), ..Default::default() };
        n.waits(&[], &away);
        n.waits(&[w], &away);
        n.alert("r1".into(), "Produto".into(), &away);
        assert_eq!(banners(&n).len(), 2, "Nada: nothing at all");
        assert!(n.alerts.is_empty());
        n.set_level("r1", Level::Mentions);
        assert_eq!(n.prefs.levels.rooms.get("r1"), None, "picking the folder's level again follows the folder");
    }

    #[test]
    fn old_muted_rooms_read_as_mentions() {
        let old: Prefs = serde_json::from_str(r#"{"banners":true,"sound":true,"badge":true,"muted":["r1"]}"#).unwrap();
        let p = old.migrate();
        assert_eq!(p.levels.rooms.get("r1"), Some(&Level::Mentions));
        assert!(p.muted.is_empty());
        assert!(serde_json::to_value(&p).unwrap().get("muted").is_none(), "never written again");
    }

    #[test]
    fn bodies_are_one_line() {
        assert_eq!(body("a\n\n  b"), "a b");
        assert_eq!(body(""), "…");
        assert!(body(&"x".repeat(300)).ends_with('…'));
    }
}
