//! The menu bar panel: a left click on the menu bar icon opens it under the icon (a right click keeps the core's text
//! menu, tray.rs). A borderless egui viewport (deferred: it draws on its own, also while the main window is hidden in
//! the menu bar and its own frames don't run); App feeds it a snapshot (`Model`) and takes back its clicks (`Action`).
//! What it shows and where each number comes from:
//! - header: you (/api/me name and photo), Online/Offline (`/ws-me`), the core's update line (the foot's UpdateRow);
//! - "Você enviou": your messages per day, last 14 days, counted in the rooms this computer keeps (rooms.rs: memory
//!   and disk cache, newest 400 messages a room). No server endpoint gives it yet; the label says so;
//! - numbers: rooms you're in (/api/me books), rooms open to your company you haven't joined (`GET /api/org/rooms`,
//!   the one request an opening may make, at most once a minute), people online in the rooms with a live socket
//!   (the open one and the warm peeks: no new socket), rooms where an agent works now (books' busy_until);
//! - "Esperando você": the 3 newest /api/me waits (the cube's red number is the badge);
//! - "Salas recentes": the 3 rooms with the newest activity, their last line (/api/me last_by_name/last_text).

use crate::api::{RoomRef, Wait};
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::md::semibold;
use crate::theme::{self, DARK, LIGHT, Palette};
use egui::{Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2, pos2, vec2};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The window's title: mac.rs tells the panel from the main window by it.
pub const TITLE: &str = "deco.chat panel";
pub const W: f32 = 360.0;
/// Room around the card for its shadow (the window is transparent).
const M: f32 = 14.0;
/// The shadow's room around the card (the window is this much bigger on each side).
#[cfg(target_os = "macos")]
pub const MARGIN: f32 = M;
/// Days in the chart.
pub const DAYS: usize = 14;

pub fn id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of(TITLE)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// A wait or a room: the main window on that room and thread.
    Open { room: String, thread: String },
    Show,
    Browser,
    Theme,
    /// The core's update line (its id).
    Update(String),
    Quit,
    /// The panel closed itself (focus lost, Esc, a click on a row).
    Closed,
}

#[derive(Default)]
pub struct Model {
    pub me: String,
    pub name: String,
    pub offline: bool,
    /// The core's update line (id, label) when a click on it does something.
    pub update: Option<(String, String)>,
    pub waits: Vec<Wait>,
    pub rooms: Vec<RoomRef>,
    pub online: usize,
    pub busy: usize,
    /// Your agent's plan limits and context (people::context_sections of its `context`), with whose they are
    /// ("@claude · Claude Code"): the hover card's meters. Empty: no agent of yours reported them yet.
    pub limits: Vec<(&'static str, u8, String)>,
    pub limits_of: String,
    /// (your company's domain, rooms open to it you haven't joined); None until read (or no domain).
    pub org: Option<(String, usize)>,
    /// Your messages per day, oldest first, today last; None while counting.
    pub sent: Option<Vec<u32>>,
    pub theme: String,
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

// ---- data shaping (tested) ----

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

/// "Bia: oi" for a room's last line ("@vibe", "Agent" for agents' lines).
pub fn last_line(r: &RoomRef) -> String {
    if r.last_text.trim().is_empty() {
        return String::new();
    }
    let who = if r.last_by == "ai" {
        "@vibe".to_string()
    } else if !r.last_by_name.is_empty() {
        r.last_by_name.split_whitespace().next().unwrap_or("").to_string()
    } else {
        r.last_by.split('@').next().unwrap_or("").to_string()
    };
    let who = if r.last_agent { trf("agent de {name}", &[("name", &who)]) } else { who };
    let text = crate::notify::body(&r.last_text);
    if who.is_empty() { text } else { format!("{who}: {text}") }
}

/// A wait as (title, body): the banner's words (notify.rs), or your open thread.
fn wait_words(w: &Wait) -> (String, String) {
    match crate::notify::wait_line(w) {
        Some(l) => (l.title, l.body),
        None => (format!("{} · {}", tr("Sua thread aberta"), w.room), w.topic.clone().unwrap_or_default()),
    }
}

/// The card's height for this model (rows come and go).
pub fn height(m: &Model) -> f32 {
    let waits = top_waits(&m.waits, 3).len().max(1) as f32;
    let rooms = recent_rooms(&m.rooms, 3).len().max(1) as f32;
    let update = if m.update.is_some() { 56.0 } else { 0.0 };
    let limits = if m.limits.is_empty() { 0.0 } else { SECTION + m.limits.len() as f32 * METER + 10.0 };
    HEADER + update + HERO + 12.0 + STATS + 20.0 + limits + (SECTION + waits * ROW) + 10.0 + (SECTION + rooms * ROW) + 8.0 + FOOT
}

/// The window's size: the card and its shadow's room.
pub fn size(m: &Model) -> Vec2 {
    vec2(W + 2.0 * M, height(m) + 2.0 * M)
}

/// Where the window goes for a menu bar icon at `icon` (logical points, top-left origin) on a screen of `screen`:
/// centred under it (above it when the icon is in the screen's lower half: a Windows taskbar), kept on screen.
pub fn place(icon: Rect, screen: Vec2, size: Vec2) -> Pos2 {
    let x = (icon.center().x - size.x / 2.0).clamp(0.0, (screen.x - size.x).max(0.0));
    let y = if screen.y > 0.0 && icon.center().y > screen.y / 2.0 { icon.top() - size.y + M - 4.0 } else { icon.bottom() - M + 4.0 };
    pos2(x, y.max(0.0))
}

const HEADER: f32 = 72.0;
const HERO: f32 = 132.0;
const STATS: f32 = 58.0;
const SECTION: f32 = 30.0;
const ROW: f32 = 50.0;
const FOOT: f32 = 56.0;
const METER: f32 = 34.0;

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

    /// Shows it at `at` (logical points); `main_hidden`: the main window is in the menu bar. False: it just closed
    /// (the click that took its focus away).
    pub fn open(&mut self, ctx: &egui::Context, at: Pos2, main_hidden: bool) -> bool {
        if self.closed_at.is_some_and(|t| t.elapsed() < Duration::from_millis(300)) {
            return false;
        }
        self.main_hidden = main_hidden;
        eprintln!("panel: open (main window {})", if main_hidden { "hidden" } else { "shown" });
        let size = {
            let mut m = self.lock();
            m.open = true;
            m.drawn = false;
            size(&m)
        };
        let id = id();
        ctx.send_viewport_cmd_to(id, egui::ViewportCommand::InnerSize(size));
        // macOS with a click anchor: placed by mac::place_panel when it draws (OuterPosition's scale is wrong across
        // screens of different densities)
        if self.lock().anchor.is_none() || cfg!(not(target_os = "macos")) {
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
        let revealed = actions.iter().any(|a| matches!(a, Action::Open { .. } | Action::Show));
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
        (m.open, size(&m))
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
        let mut m = model.lock().unwrap_or_else(|e| e.into_inner());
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
    let leaves = matches!(a, Action::Open { .. } | Action::Show | Action::Browser | Action::Quit);
    m.actions.push(a);
    if leaves && !m.pinned {
        close(ctx, m);
    }
    ctx.request_repaint_of(egui::ViewportId::ROOT);
}

fn draw(ui: &mut egui::Ui, m: &mut Model) {
    let ctx = ui.ctx().clone();
    let p = if ctx.theme() == egui::Theme::Dark { DARK } else { LIGHT };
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
    let card = Rect::from_min_size(full.min + vec2(M, M), vec2(W, height(m)));
    let painter = ui.painter().clone();
    // shadow, card, hairline
    let shadow = egui::epaint::Shadow { offset: [0, 6], blur: 22, spread: 0, color: Color32::from_black_alpha(if ctx.theme() == egui::Theme::Dark { 150 } else { 46 }) };
    painter.add(shadow.as_shape(card, 16.0));
    painter.rect(card, 16.0, p.popover, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    let x0 = card.left() + 16.0;
    let x1 = card.right() - 16.0;
    let mut y = card.top();

    // 1. header: you
    let face = Rect::from_center_size(pos2(x0 + 20.0, y + 36.0), Vec2::splat(40.0));
    crate::avatar::paint(&ctx, &painter, face, &m.me);
    let dot = face.right_bottom() - vec2(5.0, 5.0);
    painter.circle_filled(dot, 7.0, p.popover);
    painter.circle_filled(dot, 5.0, if m.offline { p.subtle_fg } else { p.success });
    let name = if m.name.is_empty() { m.me.clone() } else { m.name.clone() };
    text(&painter, pos2(face.right() + 12.0, y + 27.0), &name, semibold(15.0), p.foreground, x1 - 90.0 - face.right());
    let status = if m.offline { tr("Offline") } else { tr("Online") };
    text(&painter, pos2(face.right() + 12.0, y + 46.0), status, FontId::proportional(12.5), p.muted_fg, 200.0);
    // the brand mark: deco.chat on lime
    let g = painter.layout_no_wrap("deco.chat".into(), semibold(11.5), Color32::from_rgb(0x07, 0x40, 0x1a));
    let pill = Rect::from_min_size(pos2(x1 - g.size().x - 20.0, y + 25.0), vec2(g.size().x + 20.0, 22.0));
    painter.rect_filled(pill, 11.0, p.brand);
    painter.galley(pill.center() - g.size() / 2.0, g, Color32::from_rgb(0x07, 0x40, 0x1a));
    y += HEADER;

    // 1b. a new version (the foot's UpdateRow)
    if let Some((uid, label)) = m.update.clone() {
        let row = Rect::from_min_max(pos2(x0, y), pos2(x1, y + 48.0));
        let resp = ui.interact(row, egui::Id::new("panel_update"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let fg = Color32::from_rgb(0x07, 0x40, 0x1a);
        let b = p.brand;
        let dim = |c: u8| (c as f32 * 0.95) as u8;
        painter.rect_filled(row, 10.0, if resp.hovered() { Color32::from_rgb(dim(b.r()), dim(b.g()), dim(b.b())) } else { b });
        let tile = Rect::from_center_size(pos2(row.left() + 24.0, row.center().y), Vec2::splat(28.0));
        painter.rect_filled(tile, 8.0, fg);
        icons::paint(&painter, tile, Icon::Refresh, 16.0, p.brand);
        painter.text(pos2(tile.right() + 10.0, row.center().y - 8.0), egui::Align2::LEFT_CENTER, tr("Nova versão"), semibold(14.0), fg);
        text(&painter, pos2(tile.right() + 10.0, row.center().y + 9.0), &label, FontId::proportional(12.0), fg, row.right() - tile.right() - 20.0);
        if resp.clicked() {
            act(&ctx, m, Action::Update(uid));
        }
        y += 56.0;
    }

    // 2. hero: your messages, 14 days
    let hero = Rect::from_min_max(pos2(x0, y), pos2(x1, y + HERO));
    let dark = ctx.theme() == egui::Theme::Dark;
    painter.rect_filled(hero, 14.0, if dark { theme::mix(p.popover, p.foreground, 0.05) } else { theme::mix(p.popover, p.muted, 0.9) });
    let (hx0, hx1) = (hero.left() + 14.0, hero.right() - 14.0);
    painter.text(pos2(hx0, hero.top() + 18.0), egui::Align2::LEFT_CENTER, tr("Você enviou"), FontId::proportional(12.5), p.muted_fg);
    match &m.sent {
        Some(days) => {
            let total: u32 = days.iter().sum();
            let big = painter.layout_no_wrap(total.to_string(), semibold(30.0), p.foreground);
            let big_w = big.size().x;
            painter.galley(pos2(hx0, hero.top() + 30.0), big, p.foreground);
            let unit = if total == 1 { tr("mensagem em 14 dias") } else { tr("mensagens em 14 dias") };
            painter.text(pos2(hx0 + big_w + 8.0, hero.top() + 51.0), egui::Align2::LEFT_CENTER, unit, FontId::proportional(13.0), p.muted_fg);
            // today, as a chip on the right
            let today = *days.last().unwrap_or(&0);
            let t = trf("hoje {n}", &[("n", &today.to_string())]);
            let g = painter.layout_no_wrap(t, semibold(11.5), p.foreground);
            let chip = Rect::from_min_size(pos2(hx1 - g.size().x - 16.0, hero.top() + 9.0), vec2(g.size().x + 16.0, 20.0));
            painter.rect_filled(chip, 10.0, p.popover);
            painter.galley(chip.center() - g.size() / 2.0, g, p.foreground);
            bars(&painter, Rect::from_min_max(pos2(hx0, hero.top() + 72.0), pos2(hx1, hero.bottom() - 22.0)), days, &p);
            painter.text(pos2(hx0, hero.bottom() - 11.0), egui::Align2::LEFT_CENTER, tr("nas salas guardadas neste computador"), FontId::proportional(10.5), p.subtle_fg);
            painter.text(pos2(hx1, hero.bottom() - 11.0), egui::Align2::RIGHT_CENTER, tr("hoje"), FontId::proportional(10.5), p.subtle_fg);
        }
        None => {
            painter.text(pos2(hx0, hero.top() + 50.0), egui::Align2::LEFT_CENTER, tr("Contando…"), FontId::proportional(13.0), p.muted_fg);
            ctx.request_repaint_after(Duration::from_millis(300));
        }
    }
    y += HERO + 12.0;

    // 3. numbers
    // /api/org/rooms lists at most 50
    let (org_n, org_label) = m.org.as_ref().map_or(("–".to_string(), tr("empresa").to_string()), |(d, n)| (format!("+{n}{}", if *n >= 50 { "+" } else { "" }), format!("@{d}")));
    let tiles: [(String, String, String); 4] = [
        (m.rooms.len().to_string(), tr("salas").into(), tr("Salas em que você está").into()),
        (org_n, org_label, tr("Salas abertas pra sua empresa em que você ainda não entrou").into()),
        (m.online.to_string(), tr("online").into(), tr("Pessoas online nas salas abertas neste app").into()),
        (m.busy.to_string(), tr("agents").into(), tr("Salas com um agent trabalhando agora").into()),
    ];
    let tw = (x1 - x0 - 3.0 * 8.0) / 4.0;
    for (i, (n, label, tip)) in tiles.iter().enumerate() {
        let r = Rect::from_min_size(pos2(x0 + i as f32 * (tw + 8.0), y), vec2(tw, STATS));
        painter.rect(r, 12.0, p.popover, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
        let c = if i == 3 && m.busy > 0 { p.agent_claude } else { p.foreground };
        painter.text(pos2(r.left() + 10.0, r.top() + 21.0), egui::Align2::LEFT_CENTER, n, semibold(18.0), c);
        text(&painter, pos2(r.left() + 10.0, r.top() + 42.0), label, FontId::proportional(11.0), p.muted_fg, tw - 14.0);
        ui.interact(r, egui::Id::new(("panel_tile", i)), Sense::hover()).on_hover_text(tip.as_str());
    }
    y += STATS + 20.0;

    // 3b. your agent's limits (the plan's 5 h and week windows, its context), as the People hover card's meters
    if !m.limits.is_empty() {
        section(&painter, x0, y, tr("Limites"), None, &p);
        painter.text(pos2(x1, y + 9.0), egui::Align2::RIGHT_CENTER, &m.limits_of, FontId::proportional(11.5), p.subtle_fg);
        y += SECTION;
        for (label, pct, detail) in &m.limits {
            painter.text(pos2(x0, y + 8.0), egui::Align2::LEFT_CENTER, *label, semibold(12.5), p.foreground);
            painter.text(pos2(x1, y + 8.0), egui::Align2::RIGHT_CENTER, detail, FontId::proportional(12.0), p.muted_fg);
            let bar = Rect::from_min_size(pos2(x0, y + 19.0), vec2(x1 - x0, 6.0));
            let tone = if *pct >= 80 { p.bad } else if *pct >= 60 { p.series[3] } else { p.brand };
            painter.rect_filled(bar, 3.0, p.muted);
            painter.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * *pct as f32 / 100.0, bar.height())), 3.0, tone);
            y += METER;
        }
        y += 10.0;
    }

    // 4. waiting on you
    let waits = top_waits(&m.waits, 3);
    section(&painter, x0, y, tr("Esperando você"), (m.waits.len() as u32 > 0).then_some(m.waits.len() as u32), &p);
    y += SECTION;
    if waits.is_empty() {
        empty(&painter, x0, y, tr("Nada esperando você"), &p);
        y += ROW;
    }
    for w in &waits {
        let row = Rect::from_min_max(pos2(x0 - 6.0, y), pos2(x1 + 6.0, y + ROW - 4.0));
        let (title, body) = wait_words(w);
        let icon = m.rooms.iter().find(|r| r.room_id == w.book_id).and_then(|r| r.icon);
        let age = if w.ts > 0 { crate::live_ui::ago(w.ts) } else { String::new() };
        if line_row(ui, &painter, row, ("panel_wait", &w.book_id, &w.r#ref), (&w.book_id, &w.room, icon), &title, &body, &age, None, &p) {
            let thread = if w.thread.is_empty() { "main".to_string() } else { w.thread.clone() };
            act(&ctx, m, Action::Open { room: w.book_id.clone(), thread });
        }
        y += ROW;
    }
    y += 10.0;

    // 5. recent rooms
    let rooms = recent_rooms(&m.rooms, 3);
    section(&painter, x0, y, tr("Salas recentes"), None, &p);
    y += SECTION;
    if rooms.is_empty() {
        empty(&painter, x0, y, tr("Nenhuma sala ainda"), &p);
    }
    for r in &rooms {
        let row = Rect::from_min_max(pos2(x0 - 6.0, y), pos2(x1 + 6.0, y + ROW - 4.0));
        let age = match activity(r) {
            0 => String::new(),
            t => crate::live_ui::ago(t),
        };
        let mut body = last_line(r);
        if body.is_empty() {
            body = r.call.as_ref().map(|c| format!("🔊 {c}")).unwrap_or_default();
        }
        let pill = if r.waits > 0 {
            Some((r.waits.to_string(), p.destructive, p.destructive_fg))
        } else if r.unread.as_deref() == Some("human") {
            Some((if r.fresh > 1 { r.fresh.min(99).to_string() } else { "•".into() }, p.brand, Color32::from_rgb(0x07, 0x40, 0x1a)))
        } else if r.unread.is_some() {
            Some(("•".into(), p.muted, p.muted_fg))
        } else {
            None
        };
        if line_row(ui, &painter, row, ("panel_room", &r.room_id, ""), (&r.room_id, &r.title, r.icon), &r.title, &body, &age, pill, &p) {
            act(&ctx, m, Action::Open { room: r.room_id.clone(), thread: "main".into() });
        }
        y += ROW;
    }

    // 6. footer
    let foot = Rect::from_min_max(pos2(card.left(), card.bottom() - FOOT), card.max);
    painter.hline(card.left()..=card.right(), foot.top(), Stroke::new(1.0, p.border));
    let g = painter.layout_no_wrap(tr("Abrir o deco.chat").into(), semibold(13.0), p.primary_fg);
    let open = Rect::from_min_size(pos2(x0, foot.center().y - 16.0), vec2(g.size().x + 26.0, 32.0));
    let resp = ui.interact(open, egui::Id::new("panel_open"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    painter.rect_filled(open, 16.0, if resp.hovered() { theme::mix(p.primary, p.popover, 0.12) } else { p.primary });
    painter.galley(open.center() - g.size() / 2.0, g, p.primary_fg);
    if resp.clicked() {
        act(&ctx, m, Action::Show);
    }
    let theme_icon = match m.theme.as_str() {
        "light" => Icon::Sun,
        "dark" => Icon::Moon,
        _ => Icon::Contrast,
    };
    let buttons = [
        (Icon::Power, tr("Sair"), Action::Quit),
        (theme_icon, tr("Tema"), Action::Theme),
        (Icon::LinkExternal, tr("Abrir no navegador"), Action::Browser),
    ];
    for (i, (icon, tip, a)) in buttons.into_iter().enumerate() {
        let r = Rect::from_center_size(pos2(x1 - 16.0 - i as f32 * 38.0, foot.center().y), Vec2::splat(32.0));
        let resp = ui.interact(r, egui::Id::new(("panel_btn", i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip);
        if resp.hovered() {
            painter.rect_filled(r, 10.0, p.accent);
        }
        icons::paint(&painter, r, icon, 17.0, if resp.hovered() { p.foreground } else { p.muted_fg });
        if resp.clicked() {
            act(&ctx, m, a);
        }
    }
}

/// One line of text cut to `max_w` with an ellipsis, its left edge at `at` (vertical centre).
fn text(painter: &egui::Painter, at: Pos2, s: &str, font: FontId, color: Color32, max_w: f32) {
    let mut job = egui::text::LayoutJob::simple_singleline(s.replace('\n', " "), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_w.max(10.0));
    let g = painter.layout_job(job);
    painter.galley(pos2(at.x, at.y - g.size().y / 2.0), g, color);
}

fn section(painter: &egui::Painter, x: f32, y: f32, title: &str, count: Option<u32>, p: &Palette) {
    let g = painter.layout_no_wrap(title.into(), semibold(13.0), p.foreground);
    let w = g.size().x;
    painter.galley(pos2(x, y + 10.0 - g.size().y / 2.0), g, p.foreground);
    if let Some(n) = count {
        let g = painter.layout_no_wrap(n.to_string(), semibold(11.0), p.destructive_fg);
        let r = Rect::from_min_size(pos2(x + w + 8.0, y + 10.0 - 9.0), vec2((g.size().x + 10.0).max(18.0), 18.0));
        painter.rect_filled(r, 9.0, p.destructive);
        painter.galley(r.center() - g.size() / 2.0, g, p.destructive_fg);
    }
}

fn empty(painter: &egui::Painter, x: f32, y: f32, words: &str, p: &Palette) {
    let tile = Rect::from_min_size(pos2(x, y + 5.0), Vec2::splat(34.0));
    painter.rect_filled(tile, 10.0, p.muted);
    icons::paint(painter, tile, Icon::Check, 16.0, p.success);
    painter.text(pos2(tile.right() + 12.0, tile.center().y), egui::Align2::LEFT_CENTER, words, FontId::proportional(13.0), p.muted_fg);
}

/// A row: the room's tile, a bold first line with its age on the right (and a pill), a muted second line.
/// True when clicked.
#[allow(clippy::too_many_arguments)]
fn line_row(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    row: Rect,
    id: (&str, &str, &str),
    room: (&str, &str, Option<u64>),
    title: &str,
    body: &str,
    age: &str,
    pill: Option<(String, Color32, Color32)>,
    p: &Palette,
) -> bool {
    let resp = ui.interact(row, egui::Id::new(id), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.hovered() {
        painter.rect_filled(row, 10.0, p.accent);
    }
    let ctx = ui.ctx();
    let tile = Rect::from_min_size(pos2(row.left() + 6.0, row.center().y - 17.0), Vec2::splat(34.0));
    crate::avatar::paint_room(ctx, painter, tile, room.1, 10.0, room.2.map(|v| (room.0, v)));
    let tx = tile.right() + 12.0;
    let mut right = row.right() - 8.0;
    if !age.is_empty() {
        let g = painter.layout_no_wrap(age.into(), FontId::proportional(11.0), p.subtle_fg);
        right -= g.size().x;
        painter.galley(pos2(right, row.center().y - 9.0 - g.size().y / 2.0), g, p.subtle_fg);
        right -= 8.0;
    }
    text(painter, pos2(tx, row.center().y - 9.0), title, semibold(13.0), p.foreground, right - tx - 4.0);
    // the pill sits at the second line's end
    let mut body_right = row.right() - 8.0;
    if let Some((label, bg, fg)) = pill {
        let g = painter.layout_no_wrap(label, semibold(10.5), fg);
        let w = (g.size().x + 10.0).max(18.0);
        let r = Rect::from_min_size(pos2(body_right - w, row.center().y + 9.0 - 9.0), vec2(w, 18.0));
        painter.rect_filled(r, 9.0, bg);
        painter.galley(r.center() - g.size() / 2.0, g, fg);
        body_right = r.left() - 8.0;
    }
    text(painter, pos2(tx, row.center().y + 9.0), body, FontId::proportional(12.5), p.muted_fg, body_right - tx);
    resp.clicked()
}

/// The 14 days as rounded bars, today's in the brand's lime; a day without messages is a short stub.
fn bars(painter: &egui::Painter, area: Rect, days: &[u32], p: &Palette) {
    let n = days.len().max(1) as f32;
    let gap = 5.0;
    let bw = ((area.width() - gap * (n - 1.0)) / n).max(2.0);
    let max = days.iter().copied().max().unwrap_or(0).max(1) as f32;
    let dark = p.background == DARK.background;
    let rest = if dark { Color32::from_white_alpha(46) } else { Color32::from_black_alpha(30) };
    for (i, &v) in days.iter().enumerate() {
        let h = if v == 0 { 3.0 } else { (area.height() * v as f32 / max).max(6.0) };
        let x = area.left() + i as f32 * (bw + gap);
        let r = Rect::from_min_max(pos2(x, area.bottom() - h), pos2(x + bw, area.bottom()));
        let today = i + 1 == days.len();
        let c = if today { p.brand } else if v == 0 { if dark { Color32::from_white_alpha(18) } else { Color32::from_black_alpha(12) } } else { rest };
        painter.rect_filled(r, (bw / 2.0).min(4.0), c);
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
    use chrono::NaiveDate;

    fn wait(r: &str, ts: i64) -> Wait {
        Wait { book_id: "b".into(), room: "Vendas".into(), r#ref: r.into(), thread: "main".into(), author: "bia@x.test".into(), author_name: Some("Bia".into()), text: "oi".into(), ts, topic: None, about: None }
    }

    #[test]
    fn waits_newest_three() {
        let w = [wait("m1", 10), wait("m2", 40), wait("t3", 30), wait("m4", 20)];
        let ids: Vec<String> = top_waits(&w, 3).into_iter().map(|w| w.r#ref).collect();
        assert_eq!(ids, ["m2", "t3", "m4"]);
        assert!(top_waits(&[], 3).is_empty());
        let (title, body) = wait_words(&wait("m1", 0));
        assert!(title.starts_with("Bia ") && title.ends_with(" · Vendas"), "{title}");
        assert_eq!(body, "oi");
        let mut e = wait("e7", 0);
        e.topic = Some("Lançamento".into());
        assert_eq!(wait_words(&e), (format!("{} · Vendas", tr("Sua thread aberta")), "Lançamento".into()));
    }

    #[test]
    fn rooms_by_activity() {
        let r = |id: &str, last: &str| RoomRef { room_id: id.into(), title: id.into(), last_activity: last.into(), ..Default::default() };
        let list = [r("a", "1000"), r("b", "2026-12-01T10:00:00Z"), r("c", "3000"), r("d", ""), r("e", "2000")];
        let ids: Vec<String> = recent_rooms(&list, 3).into_iter().map(|r| r.room_id).collect();
        assert_eq!(ids, ["b", "c", "e"], "ms and RFC 3339 both count; no activity last");
    }

    #[test]
    fn last_lines() {
        let mut r = RoomRef { last_by: "bia@x.test".into(), last_by_name: "Bia Souza".into(), last_text: "oi\ntudo   bem?".into(), ..Default::default() };
        assert_eq!(last_line(&r), "Bia: oi tudo bem?");
        r.last_agent = true;
        assert_eq!(last_line(&r), format!("{}: oi tudo bem?", trf("agent de {name}", &[("name", "Bia")])));
        r.last_by = "ai".into();
        r.last_agent = false;
        assert!(last_line(&r).starts_with("@vibe: "));
        r.last_text = " ".into();
        assert_eq!(last_line(&r), "");
    }

    #[test]
    fn days_count() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let d = |m, day| NaiveDate::from_ymd_opt(2026, m, day).unwrap();
        let out = per_day([d(12, 1), d(12, 1), d(11, 30), d(11, 18), d(11, 17), d(12, 2)], today, 14);
        assert_eq!(out.len(), 14);
        assert_eq!(out[13], 2, "today last");
        assert_eq!(out[12], 1);
        assert_eq!(out[0], 1, "13 days ago is the first bar");
        assert_eq!(out.iter().sum::<u32>(), 4, "older and future days left out");
    }

    #[test]
    fn sent_counts_only_yours() {
        let msg = |id: i64, from: &str, agent: bool| serde_json::from_value::<crate::api::Message>(serde_json::json!({"id": id, "at": chrono::Utc::now().to_rfc3339(), "from": from, "by_agent": agent, "text": "x"})).unwrap();
        let room = crate::api::Room { room_id: "r".into(), messages: vec![msg(1, "Ana <ana@x.test>", false), msg(2, "ana@x.test", true), msg(3, "bia@x.test", false), msg(4, "ANA@x.test", false)], ..Default::default() };
        let twice = [room.clone(), room];
        let out = sent_per_day(&twice, "ana@x.test", chrono::Local::now().date_naive());
        assert_eq!(out[DAYS - 1], 2, "yours, not your agent's or bia's, each message once");
    }

    #[test]
    fn placed_under_the_icon() {
        let size = vec2(388.0, 600.0);
        let icon = Rect::from_min_size(pos2(1200.0, 0.0), vec2(24.0, 24.0));
        let at = place(icon, vec2(1440.0, 900.0), size);
        assert_eq!(at.x, 1212.0 - 194.0);
        assert_eq!(at.y, 24.0 - M + 4.0);
        // at the screen's right edge: kept on screen
        assert_eq!(place(Rect::from_min_size(pos2(1420.0, 0.0), vec2(20.0, 24.0)), vec2(1440.0, 900.0), size).x, 1440.0 - 388.0);
        // a taskbar at the bottom: above the icon
        let low = place(Rect::from_min_size(pos2(1200.0, 860.0), vec2(24.0, 40.0)), vec2(1440.0, 900.0), size);
        assert!(low.y + size.y <= 860.0 + M);
    }
}
