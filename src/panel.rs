//! The menu bar panel: a click on the menu bar icon, left or right, opens it under the icon (tray.rs; Linux keeps the
//! core's text menu). A borderless egui viewport (deferred: it draws on its own, also while the main window is hidden in
//! the menu bar and its own frames don't run); App feeds it a snapshot (`Model`) and takes back its clicks (`Action`).
//! Drawn as a macOS menu bar extra (Control Center, Wi-Fi): a plain neutral surface, 13 pt text, 11 pt grey section
//! headers, hairline separators, rows that highlight in the system accent like NSMenu items. What it shows and where
//! each line comes from:
//! - header: you (/api/me name and photo, Online/Offline from `/realtime`) over the core's info lines (its leading
//!   disabled items: the signed-in account, the version);
//! - "Esperando você": the 3 newest /api/me waits (the count: all of them);
//! - "Salas recentes": the 3 rooms with the newest activity, their last line (/api/me last_by_name/last_text);
//! - activity: your messages in 14 days as a sparkline, counted in the rooms this computer keeps (rooms.rs: memory and
//!   disk cache, newest 400 messages a room; no server endpoint gives it yet), then one line of numbers: rooms you're in
//!   (/api/me books), rooms open to your company you haven't joined (`GET /api/org/rooms`, the one request an opening
//!   may make, at most once a minute), people online in the rooms with a live socket (no new socket), rooms where an
//!   agent works now (books' busy_until); your agent's limits when it reported them;
//! - the core's menu, item by item (`menu_rows`: its update line in every state, Abrir o deco.chat, our Abrir no
//!   navegador, Sair, and whatever it adds later); a click goes back as the menu's own click (`Action::Menu`).

use crate::api::{RoomRef, Wait};
use crate::i18n::{tr, trf};
// The panel draws the macOS menu look (13 pt body), not the web: its emphasis stays at 600.
use crate::md::bold;
use crate::tray::Item;
use crate::ds::tooltip::DsTooltip;
use egui::{Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2, pos2, vec2};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The window's title: mac.rs tells the panel from the main window by it.
pub const TITLE: &str = "deco.chat panel";
pub const W: f32 = 320.0;
/// Room around the card for its shadow (the window is transparent).
const M: f32 = 14.0;
/// The shadow's room around the card (the window is this much bigger on each side).
#[cfg(target_os = "macos")]
pub const MARGIN: f32 = M;
/// Between the icon and the card.
pub const GAP: f32 = 4.0;
/// Days in the chart.
pub const DAYS: usize = 14;

pub fn id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of(TITLE)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// A wait or a room: the main window on that room and thread.
    Open { room: String, thread: String },
    /// A click on one of the core's menu items (or our `desktop:browser`): tray.rs handles it as the menu's own.
    Menu(String),
    /// The panel closed itself (focus lost, Esc, a click on a row).
    Closed,
}

#[derive(Default)]
pub struct Model {
    pub me: String,
    pub name: String,
    pub offline: bool,
    /// The core's menu as it wrote it last (tray.rs `Tray::menu`); empty without a core.
    pub menu: Vec<Item>,
    /// The update's state (tray.rs `update_view`): while it downloads, a slim bar under its line.
    pub update: Option<crate::tray_menu::View>,
    pub waits: Vec<Wait>,
    pub rooms: Vec<RoomRef>,
    pub online: usize,
    pub busy: usize,
    /// Your agent's plan limits and context (people::context_sections of its `context`), with whose they are
    /// ("@claude · Claude Code"). Empty: no agent of yours reported them yet.
    pub limits: Vec<(&'static str, u8, String)>,
    pub limits_of: String,
    /// (your company's domain, rooms open to it you haven't joined); None until read (or no domain).
    pub org: Option<(String, usize)>,
    /// Your messages per day, oldest first, today last; None while counting.
    pub sent: Option<Vec<u32>>,
    /// The tray icon it was opened from: it stays there when its height changes. None: opened without a click.
    #[cfg(windows)]
    pub taskbar_anchor: Option<TaskbarAnchor>,
    /// Just opened: rows that scroll start at the top (egui keeps where the last opening left them).
    #[cfg(windows)]
    pub to_top: bool,
    pub open: bool,
    /// Held open (DECO_TRAY_PANEL: screenshots): no close on focus loss.
    pub pinned: bool,
    had_focus: bool,
    /// Drawn since it opened (logged once per opening).
    drawn: bool,
    /// macOS: where it was clicked (mac::panel_anchor), placed through AppKit on the first frames it draws.
    pub anchor: Option<(f32, f32, f32, f32)>,
    pub actions: Vec<Action>,
    /// DECO_SCREENSHOT with DECO_TRAY_PANEL: where the panel's own pixels go, and since when it shows.
    pub shot: Option<(String, Instant)>,
}

impl Model {
    /// `DECO_TRAY_PANEL=demo` (screenshots without a server): sample people, waits, rooms and numbers.
    pub fn demo(&mut self) {
        let now = crate::live_ui::now_ms();
        let w = |r: &str, who: &str, room: &str, text: &str, min: i64| Wait {
            book_id: room.to_lowercase(),
            room: room.into(),
            r#ref: r.into(),
            thread: "main".into(),
            author: format!("{}@example.test", who.to_lowercase()),
            author_name: Some(who.into()),
            text: text.into(),
            ts: now - min * 60_000,
            ..Default::default()
        };
        self.waits = vec![w("m1", "Bia", "Vendas", "Pode revisar a proposta antes das 15h?", 4), w("m2", "Davi", "Produto", "Fechamos o escopo de dezembro?", 26)];
        let r = |id: &str, by: &str, text: &str, min: i64, unread: bool| RoomRef {
            room_id: id.to_lowercase(),
            title: id.into(),
            last_activity: (now - min * 60_000).to_string(),
            last_by: format!("{}@example.test", by.to_lowercase()),
            last_by_name: by.into(),
            last_text: text.into(),
            unread: unread.then(|| "human".into()),
            fresh: 2,
            ..Default::default()
        };
        self.rooms = vec![r("Vendas", "Bia", "fechado, mando o contrato hoje", 4, true), r("deco.chat Desktop", "Davi", "o painel ficou bem mais leve", 18, false), r("Produto", "Carla", "roadmap de dezembro no doc", 95, false)];
        self.name = "Ana Souza".into();
        self.online = 4;
        self.busy = 1;
        self.org = Some(("example.test".into(), 3));
        self.sent = Some(vec![3, 5, 0, 8, 12, 6, 2, 0, 9, 14, 7, 11, 4, 6]);
        self.limits = vec![(tr("Sessão de 5h"), 42, "42%".into()), (tr("Semana"), 67, "67%".into())];
        self.limits_of = "@claude · Claude Code".into();
    }
}

// ---- data shaping (tested) ----

/// The core's menu as the panel draws it: its leading info lines (disabled, unchecked items before the first
/// separator: the account, the version) go to the header; the rest stay rows in the core's order, with "Abrir no
/// navegador" after its open item (tray.rs `with_browser`, the text menu's own). No core yet: open and quit only.
pub fn menu_rows(menu: &[Item]) -> (Vec<String>, Vec<Item>) {
    let item = |id: &str, label: &'static str| Item { id: id.into(), label: tr(label).into(), checked: None, enabled: None, sep: false };
    let fallback = [item(crate::tray::OPEN, "Abrir o deco.chat"), Item { sep: true, ..item("", "") }, item("quit", "Sair")];
    let menu = if menu.iter().any(|i| !i.sep) { menu } else { &fallback[..] };
    let lead = menu.iter().take_while(|i| !i.sep && i.enabled == Some(false) && i.checked.is_none()).count();
    let info = menu[..lead].iter().map(|i| i.label.trim().to_string()).filter(|l| !l.is_empty()).collect();
    let mut rows = crate::tray::with_browser(&menu[lead..]);
    // no separator at the start, at the end or twice in a row
    rows.dedup_by(|a, b| a.sep && b.sep);
    while rows.first().is_some_and(|i| i.sep) {
        rows.remove(0);
    }
    while rows.last().is_some_and(|i| i.sep) {
        rows.pop();
    }
    (info, rows)
}

/// The core's update line in a state a click acts on (install, try again, reopen): the one row with the brand's dot.
fn is_update(i: &Item) -> bool {
    crate::tray::update_item(std::slice::from_ref(i)).is_some()
}

/// A click on this item leaves the panel open: the update line, whose next states (Procurando…, Atualizado,
/// Instalando…, an error) show in that same row.
pub fn keeps_open(id: &str) -> bool {
    matches!(id, "check" | "update")
}

/// The newest `n` waits.
pub fn top_waits(waits: &[Wait], n: usize) -> Vec<Wait> {
    let mut w = waits.to_vec();
    w.sort_by_key(|w| std::cmp::Reverse(w.ts));
    w.truncate(n);
    w
}

/// A room's activity in ms: live's updated_at, or the /mcp inbox's RFC 3339.
pub fn activity(r: &RoomRef) -> i64 {
    r.last_activity.parse::<i64>().ok().or_else(|| chrono::DateTime::parse_from_rfc3339(&r.last_activity).ok().map(|t| t.timestamp_millis())).unwrap_or(0)
}

/// The `n` rooms with the newest activity.
pub fn recent_rooms(rooms: &[RoomRef], n: usize) -> Vec<RoomRef> {
    let mut r = rooms.to_vec();
    r.sort_by_key(|r| std::cmp::Reverse(activity(r)));
    r.truncate(n);
    r
}

/// Counts per day for the `days` days up to `today` (oldest first): `dates` are the days of your messages.
pub fn per_day(dates: impl IntoIterator<Item = chrono::NaiveDate>, today: chrono::NaiveDate, days: usize) -> Vec<u32> {
    let mut out = vec![0; days];
    for d in dates {
        let back = (today - d).num_days();
        if (0..days as i64).contains(&back) {
            out[days - 1 - back as usize] += 1;
        }
    }
    out
}

/// Your messages (not your agent's) in these rooms, by local day, each message once.
pub fn sent_per_day<'a>(rooms: impl IntoIterator<Item = &'a crate::api::Room>, me: &str, today: chrono::NaiveDate) -> Vec<u32> {
    let mut seen = std::collections::HashSet::new();
    let mut dates = vec![];
    for r in rooms {
        for m in &r.messages {
            if m.by_agent || m.deleted || !crate::person(&m.from).1.eq_ignore_ascii_case(me) || !seen.insert((r.room_id.clone(), m.id)) {
                continue;
            }
            if let Ok(t) = chrono::DateTime::parse_from_rfc3339(&m.at) {
                dates.push(t.with_timezone(&chrono::Local).date_naive());
            }
        }
    }
    per_day(dates, today, DAYS)
}

/// The cached rooms on disk (rooms.rs), read off the main thread: the chart's counts.
pub fn sent_on_disk(dir: Option<std::path::PathBuf>, memory: Vec<crate::api::Room>, me: &str) -> Vec<u32> {
    let mut rooms = memory;
    let ids: std::collections::HashSet<String> = rooms.iter().map(|r| r.room_id.clone()).collect();
    if let Some(entries) = dir.and_then(|d| std::fs::read_dir(d).ok()) {
        for e in entries.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "json")) {
            let Ok(raw) = std::fs::read(e.path()) else { continue };
            if let Ok(r) = serde_json::from_slice::<crate::api::Room>(&raw) {
                if !ids.contains(&r.room_id) {
                    rooms.push(r);
                }
            }
        }
    }
    sent_per_day(&rooms, me, chrono::Local::now().date_naive())
}

/// "Bia: oi" for a room's last line ("chat", "Agent" for agents' lines).
pub fn last_line(r: &RoomRef) -> String {
    if r.last_text.trim().is_empty() {
        return String::new();
    }
    let who = if r.last_by == "ai" {
        crate::api::CHAT_NAME.into()
    } else if !r.last_by_name.is_empty() {
        r.last_by_name.split_whitespace().next().unwrap_or("").to_string()
    } else {
        r.last_by.split('@').next().unwrap_or("").to_string()
    };
    let who = if r.last_agent && r.last_by != "ai" { trf("agent de {name}", &[("name", &who)]) } else { who };
    let text = crate::notify::body(&r.last_text);
    if who.is_empty() { text } else { format!("{who}: {text}") }
}

/// A wait as (title, body): the banner's words (notify.rs), or your open thread.
fn wait_words(w: &Wait) -> (String, String) {
    // a broadcast (c): who sent it and its due day, then its thread; its text (mode|due) is never shown. Not a banner
    // (notify.rs): its DM line already alerted.
    if let Some(label) = crate::broadcast::wait_label(w, crate::i18n::english()) {
        return (label, w.topic.clone().unwrap_or_default());
    }
    match crate::notify::wait_line(w, crate::live::is_dm_id(&w.book_id)) {
        Some(l) => (l.title, l.body),
        None => (format!("{} · {}", tr("Sua thread aberta"), w.room), w.topic.clone().unwrap_or_default()),
    }
}

/// The numbers line: "12 salas · 4 online · 1 agent trabalhando · +3 @deco.cx" (/api/org/rooms lists at most 50; last,
/// so a long domain is what gets cut).
fn numbers(m: &Model) -> String {
    let mut parts = vec![trf("{n} salas", &[("n", &m.rooms.len().to_string())]), format!("{} online", m.online)];
    if m.busy > 0 {
        let key = if m.busy == 1 { "{n} agent trabalhando" } else { "{n} agents trabalhando" };
        parts.push(trf(key, &[("n", &m.busy.to_string())]));
    }
    if let Some((d, n)) = &m.org {
        parts.push(format!("+{n}{} @{d}", if *n >= 50 { "+" } else { "" }));
    }
    parts.join(" · ")
}

/// Nothing to count yet: no room and no message sent here (or not counted yet).
fn first_run(m: &Model) -> bool {
    m.rooms.is_empty() && m.busy == 0 && m.sent.as_ref().is_none_or(|d| d.iter().all(|&n| n == 0))
}

/// One stretch of the panel, top to bottom; `blocks` lays them out, `height` adds them up, `draw` paints them.
#[derive(Debug, PartialEq)]
enum Block {
    Header,
    Sep,
    /// A section's grey title, with a grey note on the right.
    Title(String, String),
    Wait(Wait),
    Room(RoomRef),
    Empty(&'static str),
    Activity,
    Numbers,
    Limit(usize),
    /// One of the core's menu items.
    Row(Item),
    /// The download under the update line: its share (None: size unknown).
    Progress(Option<f32>),
}

impl Block {
    fn height(&self) -> f32 {
        match self {
            Block::Header => 50.0,
            Block::Sep => 11.0,
            Block::Title(..) => 22.0,
            Block::Wait(_) | Block::Room(_) => 38.0,
            Block::Empty(_) | Block::Activity | Block::Row(_) => 24.0,
            Block::Numbers => 20.0,
            Block::Limit(_) => 22.0,
            Block::Progress(_) => 10.0,
        }
    }
}

fn blocks(m: &Model) -> Vec<Block> {
    let mut b = vec![Block::Header, Block::Sep];
    let n = m.waits.len();
    b.push(Block::Title(tr("Esperando você").into(), if n > 0 { n.to_string() } else { String::new() }));
    let waits = top_waits(&m.waits, 3);
    if waits.is_empty() {
        b.push(Block::Empty("Nada esperando você"));
    }
    b.extend(waits.into_iter().map(Block::Wait));
    b.push(Block::Sep);
    b.push(Block::Title(tr("Salas recentes").into(), String::new()));
    let rooms = recent_rooms(&m.rooms, 3);
    if rooms.is_empty() {
        b.push(Block::Empty("Nenhuma sala ainda"));
    }
    b.extend(rooms.into_iter().map(Block::Room));
    // a first run (no room, nothing sent): no "0 mensagens · 0 salas · 0 online" beside a green Online (paper cut 23)
    if !first_run(m) {
        b.extend([Block::Sep, Block::Activity, Block::Numbers]);
    }
    if !m.limits.is_empty() {
        b.push(Block::Title(tr("Limites").into(), m.limits_of.clone()));
        b.extend((0..m.limits.len()).map(Block::Limit));
    }
    b.push(Block::Sep);
    for i in menu_rows(&m.menu).1 {
        let update = i.id == "update";
        b.push(if i.sep { Block::Sep } else { Block::Row(i) });
        if let (true, Some(crate::tray_menu::View::Downloading { frac, verifying, .. })) = (update, &m.update) {
            b.push(Block::Progress(if *verifying { Some(1.0) } else { *frac }));
        }
    }
    b
}

/// Space above the first block and below the last (NSMenu's 5 pt).
const PAD: f32 = 5.0;

/// The card's height for this model (rows come and go).
pub fn height(m: &Model) -> f32 {
    2.0 * PAD + blocks(m).iter().map(Block::height).sum::<f32>()
}

/// The window's size: the card and its shadow's room.
pub fn size(m: &Model) -> Vec2 {
    vec2(W + 2.0 * M, height(m) + 2.0 * M)
}

/// `size`, or on Windows the part of it that fits the screen of the icon it was opened from (`draw` scrolls the rows).
#[cfg_attr(not(windows), allow(unused_variables))]
pub fn window_size(m: &Model, zoom: f32) -> Vec2 {
    #[cfg(windows)]
    if let Some(anchor) = m.taskbar_anchor {
        return anchor.fit(size(m), zoom);
    }
    size(m)
}

/// Where the window goes for a menu bar icon at `icon` (logical points, top-left origin) on a screen of `screen`:
/// Centered below the icon, or above it in the lower half. Clamps x to the available window width
/// and y to a minimum of zero.
#[cfg(not(windows))]
pub fn place(icon: Rect, screen: Vec2, size: Vec2) -> Pos2 {
    let x = (icon.center().x - size.x / 2.0).clamp(0.0, (screen.x - size.x).max(0.0));
    let y = if screen.y > 0.0 && icon.center().y > screen.y / 2.0 { icon.top() - size.y + M - GAP } else { icon.bottom() - M + GAP };
    pos2(x, y.max(0.0))
}

/// The tray icon and the work area of its monitor (the screen without the taskbar), in physical pixels.
#[cfg(any(windows, test))]
#[derive(Clone, Copy)]
pub struct TaskbarAnchor {
    pub icon: Rect,
    pub work: Rect,
    /// The monitor's display scale (1.5 at 150%).
    pub scale: f32,
}

#[cfg(any(windows, test))]
impl TaskbarAnchor {
    /// A window of `size` points cut to the work area; only the shadow's room at the bottom may go past it.
    fn fit(self, size: Vec2, zoom: f32) -> Vec2 {
        size.min(self.work.size() / (self.scale * zoom) + vec2(0.0, M))
    }

    /// Where the window of a panel of `size` points goes at the app's `zoom`, in physical pixels.
    fn window(self, size: Vec2, zoom: f32) -> Rect {
        let scale = self.scale * zoom;
        let size = self.fit(size, zoom);
        Rect::from_min_size(Self::place(self.icon / scale, self.work / scale, size), size) * scale
    }

    /// Clamps the window horizontally to the work area and vertically from its top
    /// to the lowest position that keeps the card's bottom inside it.
    fn place(icon: Rect, work: Rect, size: Vec2) -> Pos2 {
        let center = icon.center();
        let (x, y) = if center.x < work.left() {
            (work.left(), center.y - size.y / 2.0)
        } else if center.x > work.right() {
            (work.right() - size.x, center.y - size.y / 2.0)
        } else if center.y > work.center().y {
            (center.x - size.x / 2.0, icon.top() - size.y + M - GAP)
        } else {
            (center.x - size.x / 2.0, icon.bottom() - M + GAP)
        };
        pos2(
            x.clamp(work.left(), (work.right() - size.x).max(work.left())),
            y.clamp(work.top(), (work.bottom() - size.y + M).max(work.top())),
        )
    }
}

/// Keeps the window at the tray icon it was opened from, whatever changed since: its rows, the zoom, or the scale of
/// the monitor it came from. Nothing to do when it is already there.
#[cfg(windows)]
pub fn follow_icon(ctx: &egui::Context, m: &Model) {
    if let Some(anchor) = m.taskbar_anchor {
        crate::win::place_panel(anchor.window(size(m), ctx.zoom_factor()));
    }
}

// ---- App's side: opening, the snapshot, the reads ----

enum Read {
    Org(Option<(String, usize)>),
    Sent(Vec<u32>),
}

/// How often an opening may read again (the org's rooms, the chart): at most once a minute.
const FRESH: Duration = Duration::from_secs(60);

pub struct Panel {
    pub model: Arc<Mutex<Model>>,
    tx: std::sync::mpsc::Sender<Read>,
    rx: std::sync::mpsc::Receiver<Read>,
    org_at: Option<Instant>,
    sent_at: Option<Instant>,
    /// When it last closed: the click on the icon that took its focus away must not open it again.
    closed_at: Option<Instant>,
    /// The main window was hidden when it opened: closing hides the app again (focus back to the app before).
    main_hidden: bool,
}

impl Panel {
    pub fn new() -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        let model = Model { pinned: std::env::var_os("DECO_TRAY_PANEL").is_some(), ..Default::default() };
        Panel { model: Arc::new(Mutex::new(model)), tx, rx, org_at: None, sent_at: None, closed_at: None, main_hidden: false }
    }

    pub fn lock(&self) -> std::sync::MutexGuard<'_, Model> {
        self.model.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn is_open(&self) -> bool {
        self.lock().open
    }

    /// It closed a moment ago: a click on the icon takes its focus away before it arrives, and must not open it again.
    pub fn just_closed(&self) -> bool {
        self.closed_at.is_some_and(|t| t.elapsed() < Duration::from_millis(300))
    }

    /// Shows it at `at` (logical points; None: `follow_icon` places it); `main_hidden`: the main window is in the menu
    /// bar. False: it just closed (the click that took its focus away).
    pub fn open(&mut self, ctx: &egui::Context, at: Option<Pos2>, main_hidden: bool) -> bool {
        if self.just_closed() {
            return false;
        }
        self.main_hidden = main_hidden;
        eprintln!("panel: open (main window {})", if main_hidden { "hidden" } else { "shown" });
        let size = {
            let mut m = self.lock();
            m.open = true;
            m.drawn = false;
            #[cfg(windows)]
            {
                m.to_top = true;
            }
            window_size(&m, ctx.zoom_factor())
        };
        let id = id();
        ctx.send_viewport_cmd_to(id, egui::ViewportCommand::InnerSize(size));
        // macOS with a click anchor: placed by mac::place_panel when it draws (OuterPosition's scale is wrong across
        // screens of different densities)
        if let Some(at) = at.filter(|_| self.lock().anchor.is_none() || cfg!(not(target_os = "macos"))) {
            ctx.send_viewport_cmd_to(id, egui::ViewportCommand::OuterPosition(at));
        }
        ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Focus);
        ctx.request_repaint_of(id);
        true
    }

    /// Closes it (a second click on the icon); `true` if it was open.
    pub fn close(&mut self, ctx: &egui::Context) -> bool {
        let mut m = self.lock();
        if !m.open {
            return false;
        }
        eprintln!("panel: closed (the icon)");
        m.open = false;
        m.actions.push(Action::Closed);
        ctx.send_viewport_cmd_to(id(), egui::ViewportCommand::Visible(false));
        true
    }

    /// The reads an opening may make, each at most once a minute: `/api/org/rooms` (live only) and the chart's count
    /// over the cached rooms (`memory` and the files in `dir`), both off the main thread.
    pub fn refresh(&mut self, ctx: &egui::Context, live: bool, me: &str, memory: impl FnOnce() -> (Vec<crate::api::Room>, Option<std::path::PathBuf>)) {
        let stale = |t: Option<Instant>| t.is_none_or(|t| t.elapsed() > FRESH);
        if live && stale(self.org_at) {
            self.org_at = Some(Instant::now());
            let (tx, wake) = (self.tx.clone(), ctx.clone());
            std::thread::spawn(move || {
                match crate::person::saved(&crate::jobs::origin(), |p| p.get("/api/org/rooms")) {
                    Ok(v) => {
                        let org = v["domain"].as_str().filter(|d| !d.is_empty()).map(|d| (d.to_string(), v["rooms"].as_array().map_or(0, |r| r.len())));
                        tx.send(Read::Org(org)).ok();
                        wake.request_repaint();
                    }
                    Err(e) => eprintln!("panel: /api/org/rooms: {e:#}"), // tried again a minute later
                }
            });
        }
        if stale(self.sent_at) {
            self.sent_at = Some(Instant::now());
            let (rooms, dir) = memory();
            let (tx, wake, me) = (self.tx.clone(), ctx.clone(), me.to_string());
            std::thread::spawn(move || {
                tx.send(Read::Sent(sent_on_disk(dir, rooms, &me))).ok();
                wake.request_repaint();
            });
        }
    }

    /// The reads that came back, and the panel's clicks since the last frame. `Closed` → whether to hide the app again.
    pub fn take(&mut self) -> (Vec<Action>, bool) {
        let mut m = self.model.lock().unwrap_or_else(|e| e.into_inner());
        for r in self.rx.try_iter() {
            match r {
                Read::Org(o) => m.org = o,
                Read::Sent(s) => m.sent = Some(s),
            }
        }
        let actions = std::mem::take(&mut m.actions);
        let revealed = actions.iter().any(|a| match a {
            Action::Open { .. } => true,
            Action::Menu(id) => id == crate::tray::OPEN,
            Action::Closed => false,
        });
        let closed = actions.contains(&Action::Closed);
        if closed {
            self.closed_at = Some(Instant::now());
        }
        (actions, closed && self.main_hidden && !revealed)
    }
}

// ---- the window ----

/// Registers the panel's viewport (every root pass: a viewport left out closes). Hidden until `open`.
pub fn register(ctx: &egui::Context, model: &Arc<Mutex<Model>>) {
    let (open, size) = {
        let m = model.lock().unwrap_or_else(|e| e.into_inner());
        (m.open, window_size(&m, ctx.zoom_factor()))
    };
    let builder = egui::ViewportBuilder::default()
        .with_title(TITLE)
        .with_decorations(false)
        .with_transparent(true)
        .with_has_shadow(false)
        .with_resizable(false)
        .with_taskbar(false)
        .with_window_level(egui::WindowLevel::AlwaysOnTop)
        .with_inner_size(size)
        .with_visible(open);
    let model = model.clone();
    ctx.show_viewport_deferred(id(), builder, move |ui, _| {
        // The native panel window may not exist yet when the tray click is handled.
        #[cfg(windows)]
        crate::win::install_panel_frame_handler();

        let mut m = model.lock().unwrap_or_else(|e| e.into_inner());
        // every draw while open: a move to a monitor with another scale resizes the window after it was placed
        #[cfg(windows)]
        if m.open {
            follow_icon(ui.ctx(), &m);
        }
        draw(ui, &mut m);
    });
}

/// Closes the panel from inside it.
fn close(ctx: &egui::Context, m: &mut Model) {
    eprintln!("panel: closed (focus lost, Esc or a click)");
    m.open = false;
    m.had_focus = false;
    m.actions.push(Action::Closed);
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
    ctx.request_repaint_of(egui::ViewportId::ROOT);
}

fn act(ctx: &egui::Context, m: &mut Model, a: Action) {
    let leaves = match &a {
        Action::Open { .. } => true,
        Action::Menu(id) => !keeps_open(id),
        Action::Closed => false,
    };
    m.actions.push(a);
    if leaves && !m.pinned {
        close(ctx, m);
    }
    ctx.request_repaint_of(egui::ViewportId::ROOT);
}

/// macOS menu colours (NSMenu, Control Center), not deco's palette: deco shows only in the update line's dot.
struct Look {
    bg: Color32,
    fg: Color32,
    secondary: Color32,
    tertiary: Color32,
    sep: Color32,
    stroke: Color32,
    /// The highlighted row: the system accent (mac.rs), white text on it.
    accent: Color32,
    green: Color32,
    orange: Color32,
    red: Color32,
}

/// The system accent, read once (System Settings → Appearance); elsewhere macOS's default blue.
fn accent() -> Color32 {
    static ACCENT: std::sync::OnceLock<Color32> = std::sync::OnceLock::new();
    *ACCENT.get_or_init(|| {
        #[cfg(target_os = "macos")]
        if let Some([r, g, b]) = crate::mac::accent() {
            return Color32::from_rgb(r, g, b);
        }
        Color32::from_rgb(0x0a, 0x64, 0xd8)
    })
}

fn look(dark: bool) -> Look {
    let rgb = Color32::from_rgb;
    if dark {
        Look {
            bg: rgb(0x2a, 0x2a, 0x2c),
            fg: rgb(0xf2, 0xf2, 0xf4),
            secondary: rgb(0x9c, 0x9c, 0xa1),
            tertiary: rgb(0x6c, 0x6c, 0x70),
            sep: Color32::from_white_alpha(24),
            stroke: Color32::from_white_alpha(36),
            accent: accent(),
            green: rgb(0x30, 0xd1, 0x58),
            orange: rgb(0xff, 0x9f, 0x0a),
            red: rgb(0xff, 0x45, 0x3a),
        }
    } else {
        Look {
            bg: rgb(0xf2, 0xf2, 0xf2),
            fg: rgb(0x1d, 0x1d, 0x1f),
            secondary: rgb(0x7f, 0x7f, 0x84),
            tertiary: rgb(0xb0, 0xb0, 0xb4),
            sep: Color32::from_black_alpha(22),
            stroke: Color32::from_black_alpha(34),
            accent: accent(),
            green: rgb(0x28, 0xb4, 0x4a),
            orange: rgb(0xf0, 0x8a, 0x00),
            red: rgb(0xff, 0x3b, 0x30),
        }
    }
}

const BODY: f32 = 13.0;
const SMALL: f32 = 11.0;

fn draw(ui: &mut egui::Ui, m: &mut Model) {
    let ctx = ui.ctx().clone();
    let dark = ctx.theme() == egui::Theme::Dark;
    let k = look(dark);
    // closes on focus loss (a click elsewhere) and Esc, like a menu
    let focused = ctx.input(|i| i.viewport().focused);
    if focused == Some(true) {
        m.had_focus = true;
    }
    let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    if m.open && !m.pinned && (esc || (m.had_focus && focused == Some(false))) {
        close(&ctx, m);
        return;
    }
    shot(&ctx, m);
    // every frame while open: a size change moves an NSWindow's top (AppKit keeps its bottom-left), this keeps it under
    // the menu bar; idempotent
    #[cfg(target_os = "macos")]
    if m.open {
        if let Some(a) = m.anchor {
            crate::mac::place_panel(a, MARGIN);
        }
    }
    if m.open && !m.drawn {
        m.drawn = true;
        eprintln!("panel: drawn");
    }
    let full = ctx.content_rect();
    let height = height(m);
    let card = Rect::from_min_size(full.min + vec2(M, M), window_size(m, ctx.zoom_factor()) - vec2(2.0 * M, 2.0 * M));
    let painter = ui.painter().clone();
    // a menu's shadow, surface and hairline
    let shadow = egui::epaint::Shadow { offset: [0, 6], blur: 20, spread: 0, color: Color32::from_black_alpha(if dark { 140 } else { 40 }) };
    painter.add(shadow.as_shape(card, 11.0));
    painter.rect(card, 11.0, k.bg, Stroke::new(1.0, k.stroke), egui::StrokeKind::Outside);
    #[cfg(windows)]
    if card.width() < W || card.height() < height {
        ui.scope_builder(egui::UiBuilder::new().max_rect(card), |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(card));
            // always shown (the rows cut are the menu's last ones), over the rows' right inset, clear of the round corners
            ui.spacing_mut().scroll = egui::style::ScrollStyle {
                floating_allocated_width: 0.0,
                foreground_color: true,
                bar_outer_margin: 4.0,
                ..egui::style::ScrollStyle::thin()
            };
            let mut scroll = egui::ScrollArea::both().scroll_bar_rect(card.shrink(11.0));
            if std::mem::take(&mut m.to_top) {
                scroll = scroll.scroll_offset(Vec2::ZERO);
            }
            scroll.show(ui, |ui| {
                let rows = Rect::from_min_size(ui.cursor().min, vec2(W, height));
                ui.allocate_rect(rows, Sense::hover());
                draw_rows(ui, m, rows, &k, dark);
            });
        });
        return;
    }
    draw_rows(ui, m, card, &k, dark);
}

/// The rows on `card`, which has room for all of them (`draw` scrolls it when the screen is smaller).
fn draw_rows(ui: &mut egui::Ui, m: &mut Model, card: Rect, k: &Look, dark: bool) {
    let ctx = ui.ctx().clone();
    let painter = ui.painter().clone();
    // text inset 14 pt (NSMenu's), highlights 5 pt in from the edges
    let (x0, x1) = (card.left() + 14.0, card.right() - 14.0);
    let (hx0, hx1) = (card.left() + 5.0, card.right() - 5.0);
    let (info, rows) = menu_rows(&m.menu);
    let checks = rows.iter().any(|i| i.checked.is_some());
    let mut y = card.top() + PAD;
    for b in blocks(m) {
        let h = b.height();
        let r = Rect::from_min_max(pos2(hx0, y), pos2(hx1, y + h));
        let cy = r.center().y;
        match &b {
            Block::Header => {
                let face = Rect::from_center_size(pos2(x0 + 14.0, cy), Vec2::splat(28.0));
                crate::avatar::paint(&ctx, &painter, face, &m.me);
                let name = [&m.name, &m.me].into_iter().find(|s| !s.is_empty()).cloned().or_else(|| info.first().cloned()).unwrap_or_default();
                let sub = if info.is_empty() { m.me.clone() } else { info.join(" · ") };
                // the presence on the right: a dot and its word
                let status = if m.offline { tr("Offline") } else { tr("Online") };
                let g = painter.layout_no_wrap(status.into(), FontId::proportional(SMALL), k.secondary);
                let sx = x1 - g.size().x;
                painter.galley(pos2(sx, cy - 8.0 - g.size().y / 2.0), g, k.secondary);
                painter.circle_filled(pos2(sx - 7.0, cy - 8.0), 3.5, if m.offline { k.tertiary } else { k.green });
                let tx = face.right() + 10.0;
                text(&painter, pos2(tx, cy - 8.0), &name, bold(BODY), k.fg, sx - 16.0 - tx);
                text(&painter, pos2(tx, cy + 9.0), &sub, FontId::proportional(SMALL), k.secondary, x1 - tx);
            }
            Block::Sep => {
                painter.hline(card.left() + 14.0..=card.right() - 14.0, cy.round() - 0.5, Stroke::new(1.0, k.sep));
            }
            Block::Title(t, note) => {
                let ty = r.bottom() - 8.0;
                painter.text(pos2(x0, ty), egui::Align2::LEFT_CENTER, t, bold(SMALL), k.secondary);
                if !note.is_empty() {
                    painter.text(pos2(x1, ty), egui::Align2::RIGHT_CENTER, note, FontId::proportional(SMALL), k.secondary);
                }
            }
            Block::Empty(words) => {
                painter.text(pos2(x0, cy), egui::Align2::LEFT_CENTER, tr(words), FontId::proportional(BODY), k.tertiary);
            }
            Block::Wait(w) => {
                let (title, body) = wait_words(w);
                let icon = m.rooms.iter().find(|r| r.room_id == w.book_id).and_then(|r| r.icon);
                let age = if w.ts > 0 { crate::live_ui::ago(w.ts) } else { String::new() };
                if two_line(ui, &painter, r, x0, x1, ("panel_wait", &w.book_id, &w.r#ref), (&w.book_id, &w.room, icon), &title, &body, &age, (false, 0), k) {
                    let thread = if w.thread.is_empty() { "main".to_string() } else { w.thread.clone() };
                    act(&ctx, m, Action::Open { room: w.book_id.clone(), thread });
                }
            }
            Block::Room(room) => {
                let age = match activity(room) {
                    0 => String::new(),
                    t => crate::live_ui::ago(t),
                };
                let mut body = last_line(room);
                if body.is_empty() {
                    body = room.call.as_ref().map(|c| format!("🔊 {c}")).unwrap_or_default();
                }
                // what waits on you there (red number); news without a number: a bold title, no mark (web waits/badge.ts)
                let strong = room.waits > 0 || room.unread.is_some();
                if two_line(ui, &painter, r, x0, x1, ("panel_room", &room.room_id, ""), (&room.room_id, &room.title, room.icon), &room.title, &body, &age, (strong, room.waits), k) {
                    act(&ctx, m, Action::Open { room: room.room_id.clone(), thread: "main".into() });
                }
            }
            Block::Activity => match &m.sent {
                Some(days) => {
                    let total: u32 = days.iter().sum();
                    let unit = if total == 1 { tr("mensagem em 14 dias") } else { tr("mensagens em 14 dias") };
                    let spark = Rect::from_min_max(pos2(x1 - 76.0, cy - 7.0), pos2(x1, cy + 7.0));
                    text(&painter, pos2(x0, cy), &format!("{total} {unit}"), FontId::proportional(BODY), k.fg, spark.left() - 10.0 - x0);
                    sparkline(&painter, spark, days, k);
                    let tip = format!("{} · {}", trf("hoje {n}", &[("n", &days.last().copied().unwrap_or(0).to_string())]), tr("nas salas guardadas neste computador"));
                    ui.interact(r, egui::Id::new("panel_sent"), Sense::hover()).ds_tooltip(tip);
                }
                None => {
                    painter.text(pos2(x0, cy), egui::Align2::LEFT_CENTER, tr("Contando…"), FontId::proportional(BODY), k.secondary);
                    ctx.request_repaint_after(Duration::from_millis(300));
                }
            },
            Block::Numbers => {
                text(&painter, pos2(x0, r.top() + 7.0), &numbers(m), FontId::proportional(SMALL), k.secondary, x1 - x0);
            }
            Block::Limit(i) => {
                let Some((label, pct, detail)) = m.limits.get(*i) else { continue };
                painter.text(pos2(x0, cy), egui::Align2::LEFT_CENTER, *label, FontId::proportional(BODY), k.fg);
                let g = painter.layout_no_wrap(detail.clone(), FontId::proportional(SMALL), k.secondary);
                let dx = x1 - g.size().x;
                painter.galley(pos2(dx, cy - g.size().y / 2.0), g, k.secondary);
                let bar = Rect::from_min_size(pos2(dx - 8.0 - 64.0, cy - 2.0), vec2(64.0, 4.0));
                let tone = if *pct >= 80 { k.red } else if *pct >= 60 { k.orange } else { k.secondary };
                painter.rect_filled(bar, 2.0, k.sep);
                painter.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * *pct as f32 / 100.0, bar.height())), 2.0, tone);
            }
            Block::Progress(frac) => {
                let bar = Rect::from_min_max(pos2(x0, r.bottom() - 6.0), pos2(x1, r.bottom() - 3.0));
                let p = if dark { &crate::theme::DARK } else { &crate::theme::LIGHT };
                crate::update_ui::track(&painter, bar, *frac, p, dark);
            }
            Block::Row(item) => {
                let enabled = item.enabled != Some(false);
                let hovered = enabled && {
                    let resp = ui.interact(r, egui::Id::new(("panel_menu", &item.id)), Sense::click());
                    if resp.clicked() {
                        act(&ctx, m, Action::Menu(item.id.clone()));
                    }
                    resp.hovered()
                };
                if hovered {
                    painter.rect_filled(r, 5.0, k.accent);
                }
                let fg = if hovered { Color32::WHITE } else if enabled { k.fg } else { k.tertiary };
                let tx = if checks { x0 + 16.0 } else { x0 };
                if item.checked == Some(true) {
                    painter.text(pos2(x0, cy), egui::Align2::LEFT_CENTER, "✓", FontId::proportional(BODY), fg);
                }
                let right = if is_update(item) { x1 - 16.0 } else { x1 };
                text(&painter, pos2(tx, cy), &item.label, FontId::proportional(BODY), fg, right - tx);
                // the update line a click acts on: deco's lime, the one place the brand shows
                if is_update(item) {
                    let c = pos2(x1 - 4.0, cy);
                    painter.circle_filled(c, 4.5, crate::theme::LIGHT.brand);
                    painter.circle_stroke(c, 4.5, Stroke::new(1.0, Color32::from_black_alpha(if dark { 0 } else { 40 })));
                }
            }
        }
        y += h;
    }
}

/// One line of text cut to `max_w` with an ellipsis, its left edge at `at` (vertical centre).
fn text(painter: &egui::Painter, at: Pos2, s: &str, font: FontId, color: Color32, max_w: f32) {
    let mut job = egui::text::LayoutJob::simple_singleline(s.replace('\n', " "), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_w.max(10.0));
    let g = painter.layout_job(job);
    painter.galley(pos2(at.x, at.y - g.size().y / 2.0), g, color);
}

/// A two-line row: the room's 24 pt icon, the title with its age on the right, a grey second line. `strong` (unread): the
/// title in bold; `count`: the red number at the second line's end (0: none). Highlighted in the accent on hover, as a
/// menu item. True when clicked.
#[allow(clippy::too_many_arguments)]
fn two_line(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    row: Rect,
    x0: f32,
    x1: f32,
    id: (&str, &str, &str),
    room: (&str, &str, Option<u64>),
    title: &str,
    body: &str,
    age: &str,
    (strong, count): (bool, u32),
    k: &Look,
) -> bool {
    let resp = ui.interact(row, egui::Id::new(id), Sense::click());
    let on = resp.hovered();
    if on {
        painter.rect_filled(row, 5.0, k.accent);
    }
    let (fg, sub) = if on { (Color32::WHITE, Color32::from_white_alpha(210)) } else { (k.fg, k.secondary) };
    let tile = Rect::from_min_size(pos2(x0, row.center().y - 12.0), Vec2::splat(24.0));
    crate::avatar::paint_room(ui.ctx(), painter, tile, room.1, 6.0, room.2.map(|v| (room.0, v)));
    let tx = tile.right() + 9.0;
    let (y1, y2) = (row.center().y - 7.5, row.center().y + 8.0);
    let mut right = x1;
    if !age.is_empty() {
        let g = painter.layout_no_wrap(age.into(), FontId::proportional(SMALL), sub);
        right -= g.size().x;
        painter.galley(pos2(right, y1 - g.size().y / 2.0), g, sub);
        right -= 8.0;
    }
    text(painter, pos2(tx, y1), title, if strong { bold(BODY) } else { FontId::proportional(BODY) }, fg, right - tx);
    let mut body_right = x1;
    if count > 0 {
        let g = painter.layout_no_wrap(count.min(99).to_string(), bold(10.0), Color32::WHITE);
        let w = (g.size().x + 9.0).max(16.0);
        let r = Rect::from_min_size(pos2(x1 - w, y2 - 8.0), vec2(w, 16.0));
        painter.rect_filled(r, 8.0, k.red);
        painter.galley(r.center() - g.size() / 2.0, g, Color32::WHITE);
        body_right = r.left() - 8.0;
    }
    text(painter, pos2(tx, y2), body, FontId::proportional(SMALL), sub, body_right - tx);
    resp.clicked()
}

/// The 14 days as thin bars, today's in the accent; a day without messages is a short stub.
fn sparkline(painter: &egui::Painter, area: Rect, days: &[u32], k: &Look) {
    let n = days.len().max(1) as f32;
    let gap = 2.0;
    let bw = ((area.width() - gap * (n - 1.0)) / n).max(1.0);
    let max = days.iter().copied().max().unwrap_or(0).max(1) as f32;
    for (i, &v) in days.iter().enumerate() {
        let h = if v == 0 { 1.5 } else { (area.height() * v as f32 / max).max(3.0) };
        let x = area.left() + i as f32 * (bw + gap);
        let r = Rect::from_min_max(pos2(x, area.bottom() - h), pos2(x + bw, area.bottom()));
        let c = if i + 1 == days.len() { k.accent } else if v == 0 { k.tertiary } else { k.secondary };
        painter.rect_filled(r, 1.0, c);
    }
}

/// DECO_SCREENSHOT with DECO_TRAY_PANEL: the panel's own pixels once its data is in, then exit.
fn shot(ctx: &egui::Context, m: &mut Model) {
    let Some((path, t0)) = m.shot.clone() else { return };
    for ev in ctx.input(|i| i.raw.events.clone()) {
        if let egui::Event::Screenshot { image, .. } = ev {
            crate::save_png(&path, &image);
            std::process::exit(0);
        }
    }
    if t0.elapsed() > Duration::from_secs(7) && m.sent.is_some() {
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
    }
    ctx.request_repaint_after(Duration::from_millis(250));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bottom taskbar 40 px high on a screen of 1200 x `screen_height` at 100%.
    pub fn bottom_anchor(screen_height: f32) -> TaskbarAnchor {
        TaskbarAnchor {
            icon: Rect::from_min_size(pos2(1100.0, screen_height - 40.0), vec2(24.0, 24.0)),
            work: Rect::from_min_size(Pos2::ZERO, vec2(1200.0, screen_height - 40.0)),
            scale: 1.0,
        }
    }

    pub fn tall_model() -> Model {
        Model {
            limits: vec![("Limit", 50, String::new()); 25],
            ..Default::default()
        }
    }

    #[test]
    fn the_panel_ends_above_the_icon_and_grows_upwards() {
        let anchor = bottom_anchor(1000.0);
        let mut model = tall_model();
        let before = anchor.window(size(&model), 1.0);
        assert_eq!(before.size(), size(&model));
        assert_eq!(before.bottom() - M + GAP, anchor.icon.top());

        model.limits.push(("Another limit", 50, String::new()));
        let after = anchor.window(size(&model), 1.0);
        assert!(after.top() < before.top());
        assert_eq!(after.bottom(), before.bottom());
    }

    #[test]
    fn a_tall_panel_is_cut_to_a_short_screen() {
        let anchor = bottom_anchor(540.0);
        let window = anchor.window(size(&tall_model()), 1.0);
        assert!(window.height() < size(&tall_model()).y);
        assert_eq!(window.top(), 0.0);
        assert_eq!(window.bottom() - M, anchor.work.bottom());
    }

    #[test]
    fn a_panel_wider_than_the_screen_is_cut_to_it() {
        // a 1080 px wide screen at 150%, with the app's zoom at 3
        let anchor = TaskbarAnchor {
            icon: Rect::from_min_size(pos2(900.0, 1880.0), vec2(24.0, 24.0)),
            work: Rect::from_min_size(Pos2::ZERO, vec2(1080.0, 1872.0)),
            scale: 1.5,
        };
        let window = anchor.window(size(&Model::default()), 3.0);
        assert_eq!(window.x_range(), anchor.work.x_range());
    }

    #[test]
    fn the_window_is_in_physical_pixels_at_the_display_scale_and_the_zoom() {
        // 150% display scale and 125% app zoom, on a monitor left of the primary one
        let (display, zoom) = (1.5, 1.25);
        let scale = display * zoom;
        let anchor = TaskbarAnchor {
            icon: Rect::from_min_size(pos2(-300.0, 1044.0), vec2(24.0, 24.0)),
            work: Rect::from_min_max(pos2(-1920.0, 0.0), pos2(0.0, 1032.0)),
            scale: display,
        };
        let short = size(&Model::default());
        let window = anchor.window(short, zoom);
        assert!((window.size() - short * scale).length() < 0.01);
        assert!(window.bottom() - M * scale <= anchor.work.bottom() + 0.01);
        assert!(window.right() <= anchor.work.right() + 0.01, "kept on its monitor");
        assert!(window.left() >= anchor.work.left());
    }

    #[test]
    fn a_short_panel_sits_beside_a_side_taskbar_and_below_a_top_icon() {
        let work = Rect::from_min_max(pos2(48.0, 0.0), pos2(1152.0, 540.0));
        let short = size(&Model::default());
        let at = |x, y| {
            let anchor = TaskbarAnchor { icon: Rect::from_min_size(pos2(x, y), vec2(24.0, 24.0)), work, scale: 1.0 };
            anchor.window(short, 1.0).min
        };
        for x in [12.0, 1160.0] {
            assert_eq!(at(x, 300.0).y, 312.0 - short.y / 2.0, "level with the icon");
        }
        assert_eq!(at(600.0, 8.0).y + M, 32.0 + GAP, "under the icon");
    }

    #[test]
    fn side_taskbars_keep_the_card_inside_the_work_area() {
        let work = Rect::from_min_max(pos2(48.0, 0.0), pos2(1152.0, 540.0));
        for x in [12.0, 1160.0] {
            let icon = Rect::from_min_size(pos2(x, 480.0), vec2(24.0, 24.0));
            let anchor = TaskbarAnchor { icon, work, scale: 1.0 };
            let window = anchor.window(size(&tall_model()), 1.0);
            assert_eq!(window.left(), if x < work.left() { work.left() } else { work.right() - window.width() });
        }
    }
}

/// With a real window, or the parts only Windows has.
#[cfg(all(test, windows))]
mod window_tests {
    use super::tests::{bottom_anchor, tall_model};
    use super::*;

    /// A hidden window with the panel's title, as the panel's own. Its caption makes a missed frame handler measurable.
    struct Window(windows_sys::Win32::Foundation::HWND);

    impl Window {
        fn panel() -> Self {
            use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WS_CAPTION, WS_POPUP};
            let title: Vec<u16> = TITLE.encode_utf16().chain([0]).collect();
            // SAFETY: built-in class, terminated title, no parent or borrowed creation data.
            let w = unsafe {
                CreateWindowExW(0, windows_sys::core::w!("STATIC"), title.as_ptr(), WS_POPUP | WS_CAPTION,
                    0, 0, 348, 400, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null())
            };
            assert!(!w.is_null());
            Window(w)
        }
    }

    impl Drop for Window {
        fn drop(&mut self) {
            // SAFETY: the test owns this window on the creating thread.
            unsafe { windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow(self.0) };
        }
    }

    #[test]
    fn deferred_panel_removes_the_frame_on_first_draw_and_after_recreation() {
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect;

        let ctx = egui::Context::default();
        ctx.set_embed_viewports(false);
        crate::install_fonts(&ctx);
        let model = Arc::new(Mutex::new(Model { open: true, ..Default::default() }));
        let mut output = ctx.run_ui(Default::default(), |ui| register(ui.ctx(), &model));
        output.textures_delta.clear();
        let draw_panel = output.viewport_output[&id()].viewport_ui_cb.as_ref().unwrap();

        // The HWND only exists after registration.
        for _ in 0..2 {
            let window = Window::panel();
            let client_height = || {
                let mut rect = RECT::default();
                // SAFETY: the window is alive and rect is writable.
                assert_ne!(unsafe { GetClientRect(window.0, &mut rect) }, 0);
                rect.bottom - rect.top
            };
            assert!(client_height() < 400);
            ctx.run_ui(Default::default(), |ui| draw_panel(ui)).textures_delta.clear();
            assert_eq!(client_height(), 400);
        }
    }

    #[test]
    fn a_scrolled_panel_opens_again_at_its_start() {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(280.0, 540.0));
        let anchor = TaskbarAnchor { work: screen, ..bottom_anchor(540.0) };
        let mut model = Model { open: true, taskbar_anchor: Some(anchor), ..tall_model() };
        // draws a frame; where the first section's title is
        let title_at = |model: &mut Model, events: Vec<egui::Event>| {
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| draw(ui, model));
            output.textures_delta.clear();
            output.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == tr("Esperando você") => Some(t.pos),
                _ => None,
            })
        };
        let start = title_at(&mut model, vec![egui::Event::PointerMoved(screen.center())]).unwrap();
        for delta in [vec2(0.0, -40.0), vec2(-40.0, 0.0)] {
            let wheel = egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta,
                phase: egui::TouchPhase::Move,
                modifiers: Default::default(),
            };
            title_at(&mut model, vec![wheel]);
            for _ in 0..30 {
                title_at(&mut model, vec![]);
            }
        }
        let scrolled = title_at(&mut model, vec![]).unwrap();
        assert!(scrolled.x < start.x && scrolled.y < start.y, "the wheel scrolls it both ways: {start} {scrolled}");

        // opened again with few rows, that all fit; the others come while it is open
        model.to_top = true; // what Panel::open does
        let rows = std::mem::take(&mut model.limits);
        model.taskbar_anchor = Some(bottom_anchor(540.0));
        title_at(&mut model, vec![]);
        (model.limits, model.taskbar_anchor) = (rows, Some(anchor));
        assert_eq!(title_at(&mut model, vec![]), Some(start));
    }

    #[test]
    fn each_draw_puts_the_window_back_at_the_icon() {
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowRect, SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER};

        let ctx = egui::Context::default();
        ctx.set_embed_viewports(false);
        crate::install_fonts(&ctx);
        let anchor = bottom_anchor(540.0);
        let model = Arc::new(Mutex::new(Model { open: true, taskbar_anchor: Some(anchor), ..Default::default() }));
        let mut output = ctx.run_ui(Default::default(), |ui| register(ui.ctx(), &model));
        output.textures_delta.clear();
        let draw_panel = output.viewport_output[&id()].viewport_ui_cb.as_ref().unwrap();
        let window = Window::panel();
        let drawn_at = || {
            ctx.run_ui(Default::default(), |ui| draw_panel(ui)).textures_delta.clear();
            let mut r = RECT::default();
            // SAFETY: the window is alive and `r` is writable.
            assert_ne!(unsafe { GetWindowRect(window.0, &mut r) }, 0);
            Rect::from_min_max(pos2(r.left as f32, r.top as f32), pos2(r.right as f32, r.bottom as f32))
        };
        assert_eq!(drawn_at(), anchor.window(size(&Model::default()), 1.0));

        // as a move to a monitor with another scale does: another size after it was placed
        // SAFETY: the window belongs to this test.
        unsafe { SetWindowPos(window.0, std::ptr::null_mut(), 5, 5, 900, 900, SWP_NOACTIVATE | SWP_NOZORDER) };
        assert_eq!(drawn_at(), anchor.window(size(&Model::default()), 1.0));

        model.lock().unwrap().limits = tall_model().limits;
        assert_eq!(drawn_at(), anchor.window(size(&tall_model()), 1.0));
    }

    #[test]
    fn the_window_is_registered_with_the_fitted_height() {
        let ctx = egui::Context::default();
        ctx.set_embed_viewports(false);
        let anchor = bottom_anchor(540.0);
        let model = Arc::new(Mutex::new(Model { taskbar_anchor: Some(anchor), ..tall_model() }));
        let mut output = ctx.run_ui(Default::default(), |ui| register(ui.ctx(), &model));
        output.textures_delta.clear();
        assert_eq!(output.viewport_output[&id()].builder.inner_size, Some(anchor.fit(size(&tall_model()), 1.0)));
    }
}
