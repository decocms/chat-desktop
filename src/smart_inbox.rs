//! The new Inbox (Pamela, Dec 2026; the web's smart Inbox: decocms/chat#1238, #1254, #1267, #1270): your own room,
//! where you and your agents go through what waits for you. The rail's cube opens it: `POST /api/smart-inbox` as the
//! person answers its id (made the first time; the server also asks your agents for the day's review there, at most
//! once a day: `Book.smartReview`), so every opening sends it, as the web's does. A server that refuses (403: the
//! server still gates it) or can't be reached with no room known yet: the cube opens the old home, as before. No
//! flag here: the server decides.
//!
//! In that room (`is_id`: "si" + 20 hex, shared/dm.ts isSmartInboxId):
//! - the sidebar is "Pra você | DMs" (web SmartSidebar, web d38765e6), as a room sidebar's chips (`smart_tabs`, no
//!   number on them: Pamela, Dec 2026): Pra você one flat
//!   list, newest first, of the threads you follow (`/api/inbox/threads`, the home's read, kept while the list shows;
//!   no rooms: being in one is not following its threads) and your DMs and groups, unread conversations first;
//!   DMs the same rows in one list by time, "Você" among them (`dm_tab`, DmNav without its header), with the + of a
//!   new DM. A thread's row has the face
//!   of who opened it with its room's icon in the corner, and its unsent draft ("Rascunho: …") over the last line. A
//!   row opens beside the list (the sidebar stays: `beside`), and keeps its place while open (`hold_open`). The list
//!   slides in from the side of the tab you went to (200 ms, fading; still with reduced motion).
//! - no Equipe (a room of one person); the top bar says "Inbox · Só você e seus agents veem".
//! - the doc "Hoje" opens beside the chat with "Uso da semana" (your plans' week: bars, the pace as quiet text, red
//!   only when the week runs out first) and "Precisa de você" (what waits for you in your other rooms, from /api/me's
//!   waits, by what you do: Responder, Aprovar, Revisar, Decidir) over the doc your agent keeps.
//! - the "Seu agent" box over your name opens "Seus agents": Agents (the app's own list, agents.rs `picker_body`, with
//!   each agent's logo and switch, then "Ligar como @nome" for an agent installed on an open computer that never
//!   joined) and "Uso e ritmo" (one card per plan: the week, the mark of what the pace would have used by now, what is
//!   left at the week's end, the 5-hour window).
//!
//! The pure parts (`waits_by_action`, `usage_pace`, `usage_lines`, `pace_text`, `ligar`, `todas`, `unread_on_top`, `hold_open`) port the web's
//! smart-inbox/groups.ts, shared/usagePace.ts, smart-inbox/usage.ts and agents.ts, and are unit-tested here.
//! `DECO_SMART=1|dms|agents|usage` opens it on launch (screenshots: scripts/screenshots.sh `smart*`).

use crate::api::{RoomRef, Wait};
use crate::ds::radius;
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::inbox::InboxThread;
use crate::jobs::{self, Job};
use crate::theme::{self, Palette};
use crate::{App, Cmd, Item, LastWho, Signal, View};
use chrono::{Datelike, Local, TimeZone, Timelike};
use egui::{Align2, Rect, Sense, Stroke, Vec2, pos2, vec2};
use serde_json::{Value, json};
use std::collections::HashSet;

/// The web's isSmartInboxId: "si" + 20 hex.
pub fn is_id(id: &str) -> bool {
    id.len() == 22 && id.starts_with("si") && id[2..].bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// What you do about a wait (groups.ts ACTIONS), in the approved mock's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// m/r/u: asks, answers to what you asked, unread conversations.
    Reply,
    /// a/b: your agent asks.
    Approve,
    /// t: a task in review.
    Review,
    /// e: a thread ready to close or that stood still.
    Decide,
}

const ACTIONS: [Action; 4] = [Action::Reply, Action::Approve, Action::Review, Action::Decide];

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Action::Reply => tr("Responder"),
            Action::Approve => tr("Aprovar"),
            Action::Review => tr("Revisar"),
            Action::Decide => tr("Decidir"),
        }
    }

    fn has(self, w: &Wait) -> bool {
        let r = w.r#ref.as_str();
        match self {
            Action::Reply => r.starts_with(['m', 'r', 'u']),
            Action::Approve => r.starts_with(['a', 'b']),
            Action::Review => r.starts_with('t'),
            Action::Decide => r.starts_with('e'),
        }
    }
}

/// groups.ts waitsByAction, flattened: what waits for you in your other rooms, by what you do about it, the newest
/// first inside each kind. A thread wait only when it is for you now (ready to close, or stood still); an unread
/// conversation that already has a wait is listed once, under that wait.
pub fn waits_by_action(waits: &[Wait]) -> Vec<(Action, &Wait)> {
    let here: Vec<&Wait> = waits
        .iter()
        .filter(|w| !is_id(&w.book_id) && (!w.r#ref.starts_with('e') || crate::inbox::thread_wait(w).is_some_and(|t| t.ready || t.stale)))
        .collect();
    let asked: HashSet<(&str, &str)> = here.iter().filter(|w| !w.r#ref.starts_with('u')).map(|w| (w.book_id.as_str(), w.thread.as_str())).collect();
    let mut out = Vec::new();
    for a in ACTIONS {
        let mut group: Vec<&Wait> = here.iter().copied().filter(|w| a.has(w) && !(w.r#ref.starts_with('u') && asked.contains(&(w.book_id.as_str(), w.thread.as_str())))).collect();
        group.sort_by(|x, y| y.ts.cmp(&x.ts));
        out.extend(group.into_iter().map(|w| (a, w)));
    }
    out
}

pub const WEEK_MS: f64 = 7.0 * 24.0 * 3_600_000.0;
/// Before this part of the week has passed a projection says too little (usagePace.ts EARLY).
const EARLY: f64 = 0.03;
/// Older than a day: its word shows in red (WaitsForYou LATE_MS).
const LATE_MS: i64 = 86_400_000;

/// shared/usagePace.ts UsagePace: % of the week used, what the same pace would have used by now, what is left at the
/// week's end at this pace (0 when it runs out first), when it runs out (before the reset), the reset, the 5-hour window.
#[derive(Clone, Debug, PartialEq)]
pub struct Pace {
    pub week: f64,
    pub expected: Option<f64>,
    pub left: Option<f64>,
    pub out_at: Option<i64>,
    pub resets_at: i64,
    pub five: Option<(f64, i64)>,
}

fn window(w: &Value) -> Option<(f64, i64)> {
    let pct = w.get("pct")?.as_f64()?;
    let at = w["resets_at"].as_f64().filter(|r| *r > 0.0).map_or(0, |r| (r * 1000.0).round() as i64);
    Some((pct, at))
}

/// usagePace: one account's week, or None without a weekly reading (or when its week already reset).
pub fn usage_pace(usage: &Value, now: i64) -> Option<Pace> {
    let (week, resets_at) = window(usage.get("seven_day")?)?;
    if resets_at != 0 && resets_at < now {
        return None;
    }
    let five = usage.get("five_hour").and_then(window).filter(|(_, at)| !(*at != 0 && *at < now));
    let base = Pace { week, expected: None, left: None, out_at: None, resets_at, five };
    if resets_at == 0 {
        return Some(base);
    }
    let passed = (1.0 - (resets_at - now) as f64 / WEEK_MS).clamp(0.0, 1.0);
    let expected = Some((passed * 100.0).round());
    if passed < EARLY {
        return Some(Pace { expected, ..base });
    }
    let projected = week / passed;
    let left = Some((100.0 - projected).round().max(0.0));
    let start = resets_at as f64 - WEEK_MS;
    let out_at = (projected > 100.0 && week > 0.0).then(|| (start + (100.0 / week) * (now as f64 - start)).round() as i64);
    Some(Pace { expected, left, out_at, ..base })
}

/// One plan of yours (usage.ts UsageLine): two agents of one client on one computer share the account, so one line.
#[derive(Clone, Debug, PartialEq)]
pub struct UsageLine {
    pub key: String,
    pub name: String,
    pub kind: String,
    pub pace: Option<Pace>,
}

/// usage.ts usageLines, from the room's agents read (`mine`).
pub fn usage_lines(v: &Value, now: i64) -> Vec<UsageLine> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for a in crate::agents::yours(v) {
        let kind = a["kind"].as_str().unwrap_or("").to_string();
        let key = format!("{}:{kind}", a["machine"].as_str().unwrap_or(""));
        if !seen.insert(key.clone()) {
            continue;
        }
        out.push(UsageLine { key, name: a["name"].as_str().unwrap_or("").to_string(), kind, pace: a.get("usage").and_then(|u| usage_pace(u, now)) });
    }
    out
}

/// usage.ts paceTone: "no ritmo, sobra X%" (Ok), "acaba antes" (Tight), nothing to say yet (None).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Ok,
    Tight,
    None,
}

pub fn tone(p: Option<&Pace>) -> Tone {
    match p {
        Some(p) if p.left.is_some() => {
            if p.out_at.is_some() {
                Tone::Tight
            } else {
                Tone::Ok
            }
        }
        _ => Tone::None,
    }
}

/// The weekday of `ms` (local), as the web's `toLocaleDateString(weekday long)` without "-feira".
pub fn weekday(ms: i64, en: bool) -> &'static str {
    let d = Local.timestamp_millis_opt(ms).single().map_or(0, |t| t.weekday().num_days_from_sunday() as usize);
    if en {
        ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"][d]
    } else {
        ["domingo", "segunda", "terça", "quarta", "quinta", "sexta", "sábado"][d]
    }
}

/// SmartUsage's "Renova sábado, 21h".
fn when(ms: i64, en: bool) -> String {
    let h = Local.timestamp_millis_opt(ms).single().map_or(0, |t| t.hour());
    if en {
        let (n, ap) = match h {
            0 => (12, "AM"),
            1..12 => (h, "AM"),
            12 => (12, "PM"),
            _ => (h - 12, "PM"),
        };
        format!("{}, {n} {ap}", weekday(ms, en))
    } else {
        format!("{}, {h}h", weekday(ms, en))
    }
}

/// SmartUsage paceText: the pace line ("no ritmo, sobra 28%", "no ritmo atual, acaba quinta", "sem dado").
pub fn pace_text(p: Option<&Pace>, long: bool, en: bool) -> String {
    let Some(pace) = p else { return crate::i18n::tr_in(en, "sem dado").into() };
    match (tone(p), pace.out_at) {
        (Tone::None, _) => crate::i18n::tr_in(en, "cedo pra saber o ritmo").into(),
        (Tone::Tight, Some(at)) => crate::i18n::trf_in(en, "no ritmo atual, acaba {day}", &[("day", weekday(at, en))]),
        _ => {
            let n = format!("{}", pace.left.unwrap_or(0.0));
            crate::i18n::trf_in(en, if long { "no ritmo atual, sobra {n}%" } else { "no ritmo, sobra {n}%" }, &[("n", &n)])
        }
    }
}

/// An agent installed on an open computer that never joined this room (agents.ts ligarOptions, the ones not here):
/// "Ligar como @nome" adds it in one click with the name it gets.
#[derive(Clone, Debug, PartialEq)]
pub struct Ligar {
    pub machine: String,
    pub machine_name: String,
    pub kind: &'static str,
    pub name: String,
}

pub fn ligar(v: &Value) -> Vec<Ligar> {
    let mine = crate::agents::yours(v);
    let taken: Vec<String> = mine.iter().filter_map(|p| p["name"].as_str().map(String::from)).collect();
    let mut out = Vec::new();
    for card in crate::agents::cards(v).into_iter().filter(|c| c.state == "ready") {
        for a in card.agents.iter().filter(|a| a.ok) {
            let here = mine.iter().any(|p| p["kind"] == a.kind && p["machine"] == card.id.as_str());
            if !here {
                out.push(Ligar { machine: card.id.clone(), machine_name: card.name.clone(), kind: a.kind, name: crate::agents::free_name(a.kind, &taken) });
            }
        }
    }
    out
}

/// One row of Todas: a thread you follow, or one of your DMs and group conversations.
#[derive(Clone, Debug, PartialEq)]
pub enum Conv<'a> {
    Thread(&'a InboxThread),
    Convo(crate::groups::Convo<'a>),
}

/// A time in ms (a server's seconds read as such, as main.rs short_ago).
fn ms(t: i64) -> i64 {
    if t < 1_000_000_000_000 { t * 1000 } else { t }
}

impl Conv<'_> {
    pub fn at(&self) -> i64 {
        match self {
            Conv::Thread(t) => ms(t.ts as i64),
            Conv::Convo(c) => c.room().last_activity.parse::<i64>().map(ms).unwrap_or(0),
        }
    }

    /// The row's key: "room/thread" for a thread, "dm:room" for a DM or group (web ThreadInbox's keys).
    pub fn key(&self) -> String {
        match self {
            Conv::Thread(t) => format!("{}/{}", t.book_id, t.thread),
            Conv::Convo(c) => format!("dm:{}", c.room().room_id),
        }
    }
}

/// Web inboxDms: the dedicated DM tab has a shortcut even before you write to yourself.
/// The mixed list only includes that conversation once it has a preview.
fn inbox_dms(talked: &[(RoomRef, String)], own: Option<&RoomRef>, me: &str) -> Vec<(RoomRef, String)> {
    with_own_dm(talked, own.filter(|r| !r.last_text.is_empty()), me)
}

/// The DMs tab's conversations (Pamela, Dec 2026: Pra você's pattern, one list): the DMs you talked in and your own
/// ("Você", always: the tab is its shortcut), each placed by its time with the groups (groups.rs `conversations`).
/// Before you ever wrote in "Você" it has no room (`own_ref` None) and no time: it goes at the bottom (web DmNav `flat`,
/// decocms/chat#1328: `updated_at ?? 0`).
pub fn dm_tab(talked: &[(RoomRef, String)], own: &str, own_ref: Option<&RoomRef>, me: &str) -> Vec<(RoomRef, String)> {
    let room = own_ref.cloned().or_else(|| (!own.is_empty()).then(|| RoomRef { room_id: own.to_string(), ..Default::default() }));
    with_own_dm(talked, room.as_ref(), me)
}

fn with_own_dm(talked: &[(RoomRef, String)], own: Option<&RoomRef>, me: &str) -> Vec<(RoomRef, String)> {
    let mut entries = talked.to_vec();
    if let Some(room) = own.filter(|r| !r.room_id.is_empty() && !me.is_empty()) {
        entries.retain(|(r, _)| r.room_id != room.room_id);
        let mut row = room.clone();
        row.title = tr("Você").to_string();
        entries.insert(0, (row, me.to_string()));
    }
    entries
}

/// Conversas (web SmartSidebar `chats`): the open threads for you (the Inbox's own too) and your rooms (not DMs, not
/// group conversations) in one list was Conversas. Todas now (web InboxNav, Gimenes #12773, #12814): the open threads
/// you follow and your DMs and group conversations, the newest first. No rooms: being in a room is not following its
/// threads.
pub fn todas<'a>(threads: &'a [InboxThread], convos: Vec<crate::groups::Convo<'a>>) -> Vec<Conv<'a>> {
    let mut out: Vec<Conv> = threads.iter().filter(|t| !crate::inbox::is_done(t)).map(Conv::Thread).collect();
    out.extend(convos.into_iter().map(Conv::Convo));
    out.sort_by_key(|c| std::cmp::Reverse(c.at()));
    out
}

#[derive(Debug, PartialEq)]
enum Speaker<'a> {
    Person(&'a str),
    Agent(&'a str),
}

// ThreadInbox.svelte: the creator is the fallback only until the first message.
fn thread_speaker<'a>(t: &'a InboxThread, me: &str) -> (Speaker<'a>, Option<LastWho>) {
    let Some(last) = &t.last else {
        let face = match &t.creator_agent {
            Some(agent) => Speaker::Agent(agent.via.as_deref().unwrap_or("")),
            None => Speaker::Person(t.creator.as_deref().unwrap_or("")),
        };
        return (face, None);
    };
    let owner = last.author_name.as_deref().filter(|n| !n.is_empty()).unwrap_or_else(|| last.author.split('@').next().unwrap_or(""));
    if last.kind.as_deref() == Some("agent") {
        let agent = last.name.as_deref().filter(|n| !n.is_empty()).unwrap_or("agent");
        let name = if last.author.is_empty() || last.author == me || last.author == "ai" {
            agent.to_owned()
        } else {
            trf("{agent} de {name}", &[("agent", agent), ("name", owner)])
        };
        (Speaker::Agent(last.via.as_deref().unwrap_or("")), Some(LastWho::Name(name)))
    } else {
        let who = if last.author == me { LastWho::You } else { LastWho::Name(owner.to_owned()) };
        (Speaker::Person(&last.author), Some(who))
    }
}

/// Web threadInbox.waitAsk: a question or blocker wins over a newer request or review.
/// Low priority and unread-only rows have no pill.
fn row_request<'a>(waits: &'a [Wait], book: &str, thread: &str) -> Option<(bool, &'a Wait)> {
    waits.iter().filter(|w| w.book_id == book && w.thread == thread)
        .filter_map(|w| match w.r#ref.as_bytes().first()? {
            b'a' | b'b' => Some((true, w)),
            b'm' | b't' => Some((false, w)),
            _ => None,
        })
        .max_by_key(|(high, w)| (*high, w.ts))
}

/// Match the room sidebar: counts cover every unread thread, while waits can be capped and include other actions.
fn thread_unread(counts: &crate::live::ThreadCounts, t: &InboxThread) -> u64 {
    counts.get(&t.book_id).and_then(|room| room.get(&t.thread)).copied().unwrap_or(0).into()
}

/// "Não lidas primeiro" (Gimenes #12837): what is unread on top, each part in its time order (a stable sort).
pub fn unread_on_top<T>(rows: &mut [T], unread: impl Fn(&T) -> bool) {
    rows.sort_by_key(|r| !unread(r));
}

/// The conversation open beside the list keeps its place while it is open (web holdOpen.ts, Gimenes #12846): put the
/// row `key` back at `index`, the others in their order. Once another one opens it takes its normal place.
pub fn hold_open<T>(rows: &mut Vec<T>, key_of: impl Fn(&T) -> String, anchor: Option<&(String, usize)>) {
    let Some((key, index)) = anchor else { return };
    let Some(at) = rows.iter().position(|r| &key_of(r) == key) else { return };
    let open = rows.remove(at);
    let to = (*index).min(rows.len());
    rows.insert(to, open);
}

pub fn hold_dm<T>(rows: &mut Vec<T>, key: impl Fn(&T) -> String, current: Option<&str>, anchor: &mut Option<(String, usize)>) {
    if let Some((id, _)) = anchor.as_ref() {
        if Some(id.as_str()) != current || !rows.iter().any(|r| key(r) == *id) {
            *anchor = None;
        }
    }
    hold_open(rows, key, anchor.as_ref());
}

/// The modal's tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Agents,
    Usage,
}

/// The Inbox's state in the app.
#[derive(Default)]
pub struct Smart {
    /// The Inbox's room, once the server named it (kept in the account's cache).
    pub id: Option<String>,
    /// A cube click waits for the server's answer to know where to go.
    pub want: bool,
    /// `POST /api/smart-inbox` on its way.
    pub asking: bool,
    /// The sidebar shows the DMs (else Todas).
    pub dms: bool,
    /// The room of a thread opened from Todas: the list stays beside it (web `?inbox=1`) while it is open.
    pub beside: Option<String>,
    /// The last tab switch (seconds) and whether the list comes in from the right: it slides in, fading.
    pub switched: Option<(f64, bool)>,
    /// The row open beside the list and where it was drawn when it opened (`hold_open`).
    pub hold: Option<(String, usize)>,
    /// DMs has its own order, independent of Todas and its unread-first setting.
    pub dm_hold: Option<(String, usize)>,
    /// "Seus agents" open, on this tab.
    pub modal: Option<Tab>,
    /// "Ligar como" failed: "Não ligou. Tente de novo."
    pub ligar_failed: bool,
    /// The home's Inbox read was asked for Todas (live.rs `In::Home`).
    pub told: bool,
    /// `DECO_SMART` ran.
    pub started: bool,
}

/// A usage bar (web PaceMeter): a grey track, the used part in ink, a warning mark taller than the track where the
/// same pace each day would be by now.
fn meter(painter: &egui::Painter, r: Rect, value: f64, expected: Option<f64>, p: &Palette) {
    let track = Rect::from_center_size(r.center(), vec2(r.width(), 6.0));
    painter.rect_filled(track, 3.0, theme::mix(p.card, p.foreground, 0.1));
    let w = (value.clamp(0.0, 100.0) / 100.0) as f32 * track.width();
    if w > 0.0 {
        painter.rect_filled(Rect::from_min_size(track.min, vec2(w.max(6.0), track.height())), 3.0, p.primary);
    }
    if let Some(e) = expected {
        let x = track.left() + (e.clamp(0.0, 100.0) / 100.0) as f32 * track.width();
        painter.rect_filled(Rect::from_center_size(pos2(x - 1.0, r.center().y), vec2(2.0, 12.0)), 1.0, p.warning);
    }
}

/// A segmented control (web ToggleGroup `segmented`): a muted track, the chosen one on a card. Answers the index
/// clicked. Only the "Seus agents" dialog's tabs; the sidebar's are chips (`smart_tabs`).
fn segmented(ui: &mut egui::Ui, r: Rect, labels: &[&str], chosen: usize, salt: &str, p: &Palette) -> Option<usize> {
    ui.painter().rect_filled(r, radius::LG, p.muted);
    let w = (r.width() - 4.0) / labels.len() as f32;
    let mut hit = None;
    for (i, label) in labels.iter().enumerate() {
        let cell = Rect::from_min_size(pos2(r.left() + 2.0 + i as f32 * w, r.top() + 2.0), vec2(w, r.height() - 4.0));
        let resp = ui.interact(cell, egui::Id::new((salt, i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if i == chosen {
            ui.painter().rect_filled(cell, radius::MD, p.card);
            ui.painter().rect_stroke(cell, radius::MD, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
        }
        let ink = if i == chosen || resp.hovered() { p.foreground } else { p.muted_fg };
        ui.painter().text(cell.center(), Align2::CENTER_CENTER, *label, crate::ds::body(crate::ds::weight::MEDIUM), ink);
        if resp.clicked() && i != chosen {
            hit = Some(i);
        }
    }
    hit
}

/// The sidebar's tabs, "Pra você" and "DMs" (Pamela, Dec 2026: the pattern of a room's sidebar, not a segmented
/// control): the room's filter chips (main.rs `filter_chip`), two separate pills from `at`, the chosen one inverted.
/// No number on them: what is unread is on its row. Answers the tab clicked (never the one chosen) and the bar's rect.
pub(crate) fn smart_tabs(ui: &mut egui::Ui, at: egui::Pos2, h: f32, dms: bool, p: &Palette) -> (Option<bool>, Rect) {
    let mut x = at.x;
    let mut bar = Rect::NOTHING;
    let mut hit = None;
    for (i, label) in [tr("Pra você"), tr("DMs")].into_iter().enumerate() {
        let on = (i == 1) == dms;
        let resp = crate::filter_chip(ui, pos2(x, at.y), h, label, on, egui::Id::new(("smart_tab", i)), p);
        x = resp.rect.right() + 4.0;
        bar = bar.union(resp.rect);
        if resp.clicked() && !on {
            hit = Some(i == 1);
        }
    }
    (hit, bar)
}

/// A bordered card (rounded-surface border bg-card).
fn card_frame(p: &Palette) -> egui::Frame {
    egui::Frame::new().fill(p.card).stroke(Stroke::new(1.0, p.border)).corner_radius(radius::SURFACE).inner_margin(egui::Margin::same(12))
}

/// A card row's text and what goes at its end (a button, a "Renova …"): one row, or the end under the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RowFit {
    /// Side by side: the text on the left, the end on the right.
    Inline,
    /// The text wraps over the whole width; the end goes under it, aligned left.
    Stacked,
}

/// Side by side only when the text on one line, the gap and the end fit in the row's width (Cecilia, Dec 2026: a
/// narrow window drew "Ligar agent" over "Ligue um agent para receber a revisão do dia").
fn row_fit(row: f32, text: f32, end: f32, gap: f32) -> RowFit {
    if text + gap + end <= row { RowFit::Inline } else { RowFit::Stacked }
}

/// A card's text and its action button: one row with the button on the right when both fit, else the text wraps and
/// the button goes under it, on the left (`row_fit`). Answers the button's response.
fn text_and_button(ui: &mut egui::Ui, text: egui::RichText, button: crate::ds::button::Button) -> egui::Response {
    let row = ui.available_width();
    let gap = ui.spacing().item_spacing.x;
    let one_line = egui::WidgetText::from(text.clone()).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Body).size().x;
    let end = button.measure(ui);
    match row_fit(row, one_line, end.x, gap) {
        RowFit::Inline => {
            ui.horizontal(|ui| {
                ui.add(egui::Label::new(text).extend());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.add(button)).inner
            })
            .inner
        }
        RowFit::Stacked => {
            ui.add(egui::Label::new(text).wrap());
            ui.add_space(8.0);
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| ui.add(button)).inner
        }
    }
}

impl App {
    /// The Inbox is the open room.
    pub(crate) fn in_smart(&self) -> bool {
        self.room_id.as_deref().is_some_and(is_id)
    }

    /// The rail's cube: the Inbox room (the old home when the server has none for you).
    pub(crate) fn cube_click(&mut self) {
        // no person session and no Inbox known: the home, or back to the room under it (as before)
        if !self.live && self.smart.id.is_none() {
            return if self.nav.home { self.leave_home() } else { self.go_home(false) };
        }
        match self.smart.id.clone() {
            Some(id) => {
                self.open_smart(&id);
                self.smart.want = false;
            }
            None => self.smart.want = true,
        }
        self.smart_ask();
    }

    fn open_smart(&mut self, id: &str) {
        if self.room_id.as_deref() != Some(id) || self.nav.home {
            self.open_room(id);
        }
        self.go(View::Main);
        // the doc "Hoje" beside the chat, open (approved mock v5, item 5)
        self.show_doc = true;
        self.nav.side = None;
    }

    /// `POST /api/smart-inbox` as the person (saved session only): the room's id, and the day's review asked there.
    fn smart_ask(&mut self) {
        if self.smart.asking || !self.live {
            if !self.live && self.smart.want {
                self.smart.want = false;
                self.go_home(false);
            }
            return;
        }
        self.smart.asking = true;
        let origin = jobs::origin();
        self.nav.jobs.run(Job::Write("smart_inbox"), move || {
            crate::person::saved(&origin, |pe| {
                let (status, body) = pe.api_post_status("/api/smart-inbox", json!({}))?;
                Ok(json!({"status": status, "body": body}))
            })
        });
    }

    /// The server's answer (panels.rs nav_frame).
    pub(crate) fn smart_answered(&mut self, r: Result<Value, String>) {
        self.smart.asking = false;
        let want = std::mem::take(&mut self.smart.want);
        let (status, id) = match &r {
            Ok(v) => (v["status"].as_u64().unwrap_or(0), v["body"]["id"].as_str().filter(|id| is_id(id)).map(String::from)),
            Err(e) => {
                eprintln!("POST /api/smart-inbox: {e}");
                (0, None)
            }
        };
        match id {
            Some(id) if status == 200 => {
                self.smart.id = Some(id.clone());
                if want {
                    self.open_smart(&id);
                }
            }
            _ => {
                if status == 403 || status == 404 {
                    // no Inbox room for you on this server: the cube is the home again
                    self.smart.id = None;
                } else if status != 0 {
                    eprintln!("POST /api/smart-inbox: {status}");
                }
                if want {
                    self.go_home(false);
                }
            }
        }
    }

    /// Once a frame (panels.rs inbox_frame): `DECO_SMART` on launch, and the home's Inbox read while Todas shows.
    pub(crate) fn smart_frame(&mut self) {
        // a thread opened beside the list: another room (the rail, a link) takes the room's own sidebar back
        if self.smart.beside.is_some() && self.smart.beside != self.room_id {
            self.smart.beside = None;
        }
        if !self.smart.started && self.live {
            if let Ok(v) = std::env::var("DECO_SMART") {
                self.smart.started = true;
                self.smart.dms = v == "dms";
                self.smart.modal = match v.as_str() {
                    "agents" => Some(Tab::Agents),
                    "usage" => Some(Tab::Usage),
                    _ => None,
                };
                self.cube_click();
            }
        }
        // an Inbox room opened another way (a link, back): the cube's from now on
        if let Some(id) = self.room_id.clone().filter(|id| is_id(id) && self.smart.id.as_deref() != Some(id.as_str())) {
            self.smart.id = Some(id);
        }
        let want = self.smart_reads();
        if want != self.smart.told {
            self.smart.told = want;
            self.tx.send(Cmd::Home(self.nav.home || want)).ok();
        }
    }

    /// Todas shows (the home's Inbox read, live.rs `In::Home`, feeds it).
    pub(crate) fn smart_reads(&self) -> bool {
        !self.nav.home && self.smart_sidebar_here() && !self.smart.dms
    }

    /// The sidebar is the Inbox's (Pra você | DMs): in the Inbox, in a DM or group once the Inbox is known, and beside a
    /// thread opened from Todas.
    pub(crate) fn smart_sidebar_here(&self) -> bool {
        self.in_smart()
            || (self.smart.id.is_some() && self.room_id.as_deref().is_some_and(|id| self.is_conversation(id) || self.smart.beside.as_deref() == Some(id)) && !self.nav.home)
    }

    /// The sidebar's list part (web SmartSidebar): the chips Pra você | DMs (`smart_tabs`, a room sidebar's look, no
    /// number), the + of a new DM on both tabs; then the list picked, sliding in from the side of the tab you went to.
    pub(crate) fn smart_nav(&mut self, ui: &mut egui::Ui, area: Rect, p: &Palette) {
        let head = Rect::from_min_max(area.min, pos2(area.right(), area.top() + 52.0));
        let plus = Rect::from_center_size(pos2(area.right() - 24.0, head.center().y), Vec2::splat(32.0));
        let current = self.room_id.clone();
        // 12 in from the sidebar's edge and 30 high, as a room's chips (main.rs `sidebar`)
        let (tab, seg) = smart_tabs(ui, pos2(area.left() + 12.0, head.center().y - 15.0), 30.0, self.smart.dms, p);
        self.hits.insert("smart_tabs".into(), seg);
        if let Some(dms) = tab {
            self.smart.dms = dms;
            let now = ui.input(|i| i.time);
            self.smart.switched = (!crate::ds::motion::reduce_motion()).then_some((now, self.smart.dms));
        }
        self.hits.insert("new_dm".into(), plus);
        let pr = ui.interact(plus, egui::Id::new("smart_new_dm"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        self.hits.insert("smart_new_dm".into(), plus);
        if pr.hovered() {
            ui.painter().rect_filled(plus, 12.0, p.accent);
        }
        icons::paint(ui.painter(), plus, Icon::Plus, 16.0, p.foreground);
        if crate::ds::tooltip::DsTooltip::ds_tooltip(pr, tr("Nova mensagem")).clicked() {
            self.nav.dialog = Some(crate::panels::Dialog::NewDm { query: String::new(), to: None, text: String::new(), picked: Default::default() });
        }
        ui.painter().hline(area.x_range(), head.bottom() - 0.5, Stroke::new(1.0, p.border));
        let mut list = Rect::from_min_max(pos2(area.left(), head.bottom() + 8.0), area.max);
        // the tab switch: 0.75rem from the tab's side to its place in 200 ms, ease-out, fading in (web #12852)
        let mut lui = ui.new_child(egui::UiBuilder::new().id_salt("smart_list").max_rect(list));
        lui.set_clip_rect(list.intersect(ui.clip_rect()));
        if let Some((at, right)) = self.smart.switched {
            let t = (((ui.input(|i| i.time) - at) / 0.2) as f32).clamp(0.0, 1.0);
            if t >= 1.0 {
                self.smart.switched = None;
            } else {
                let e = 1.0 - (1.0 - t).powi(3);
                list = list.translate(vec2(if right { 12.0 } else { -12.0 } * (1.0 - e), 0.0));
                lui.multiply_opacity(e);
                ui.ctx().request_repaint();
            }
        }
        if self.smart.dms {
            return self.dm_nav_in(&mut lui, list, current.as_deref(), false, p);
        }
        self.conversas_list(&mut lui, list, p);
    }

    fn conversas_list(&mut self, ui: &mut egui::Ui, list: Rect, p: &Palette) {
        let mut lui = ui.new_child(egui::UiBuilder::new().id_salt("smart_conversas").max_rect(list));
        lui.set_clip_rect(list.intersect(ui.clip_rect()));
        let threads: Vec<InboxThread> = self.inbox.data.as_ref().and_then(|d| d.for_you.clone()).unwrap_or_default();
        let rooms = self.rooms.clone();
        let now = crate::live_ui::now_ms();
        let me = self.me.clone();
        let current = (self.room_id.clone(), self.view.clone());
        let mut open: Option<(String, String, String, usize)> = None;
        let (dms, groups) = (inbox_dms(&self.dms, self.own_dm_ref.as_ref(), &me), self.groups.clone());
        let mut rows = todas(&threads, crate::groups::conversations(&dms, &groups));
        let unread = |c: &Conv| match c {
            Conv::Thread(t) => thread_unread(&self.thread_counts, t) > 0,
            Conv::Convo(c) => c.room().unread.is_some() && current.0.as_deref() != Some(c.room().room_id.as_str()),
        };
        unread_on_top(&mut rows, unread);
        // the row open beside the list keeps its place (none open: the anchor is gone)
        let open_key = match (&current.0, &current.1) {
            (Some(r), View::Epic(t)) => format!("{r}/{t}"),
            (Some(r), _) => format!("dm:{r}"),
            _ => String::new(),
        };
        if self.smart.hold.as_ref().is_some_and(|(k, _)| *k != open_key) {
            self.smart.hold = None;
        }
        hold_open(&mut rows, Conv::key, self.smart.hold.as_ref());
        let drafts: Vec<Option<String>> = rows
            .iter()
            .map(|c| match c {
                Conv::Thread(t) => self.comp.unsent(&t.book_id, &t.thread).map(str::to_string),
                Conv::Convo(_) => None,
            })
            .collect();
        let online = self.online_now();
        let draft_who = LastWho::Draft;
        egui::ScrollArea::vertical().id_salt("smart_conversas_scroll").auto_shrink(false).show(&mut lui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if rows.is_empty() {
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.add_space(16.0);
                    ui.label(egui::RichText::new(tr("Nada por aqui ainda.")).color(p.muted_fg));
                });
            }
            for (i, c) in rows.iter().enumerate() {
                match c {
                    Conv::Thread(t) => {
                        let n = thread_unread(&self.thread_counts, t);
                        let last = t.last.as_ref();
                        let (face, who) = thread_speaker(t, &me);
                        let text = last.map(|l| l.text.as_str()).unwrap_or("");
                        let title = if t.title.is_empty() { tr("Thread sem título") } else { t.title.as_str() };
                        let it = Item {
                            title,
                            time: Some(crate::short_ago(c.at(), now)),
                            strong: n > 0,
                            muted: false,
                            done: false,
                            preview: Some(match &drafts[i] {
                                Some(d) => (Some(&draft_who), d.as_str()),
                                None => (who.as_ref(), text),
                            }),
                            signal: if n > 0 { Signal::Unread(n) } else { Signal::None },
                            count: crate::Count::None,
                            selected: current.0.as_deref() == Some(t.book_id.as_str()) && current.1 == View::Epic(t.thread.clone()),
                            action: false,
                            quiet: false,
                        };
                        let icon = rooms.iter().find(|r| r.room_id == t.book_id).and_then(|r| r.icon);
                        let (book, room_title) = (t.book_id.clone(), t.room.clone());
                        let request = row_request(&self.waits, &t.book_id, &t.thread);
                        let priority = request.map(|(high, _)| {
                            if high { (tr("Alta"), p.destructive) } else { (tr("Média"), p.warning) }
                        });
                        let resp = crate::inbox_item_at(
                            ui,
                            &it,
                            &room_title,
                            priority,
                            |painter, rect| {
                                match face {
                                    Speaker::Agent(via) => crate::agents::logo(painter, rect, via, false, p),
                                    Speaker::Person(email) => { crate::avatar::paint(painter.ctx(), painter, rect, email); }
                                }
                                // the room's icon in the face's corner (the web's composite avatar)
                                let small = Rect::from_center_size(rect.right_bottom() - vec2(3.0, 3.0), Vec2::splat(16.0));
                                painter.rect_filled(small.expand(2.0), 6.0, p.sidebar);
                                crate::avatar::paint_room(painter.ctx(), painter, small, &room_title, 4.0, icon.map(|v| (book.as_str(), v)));
                            },
                            p,
                        );
                        let resp = if let Some((_, w)) = request {
                            let next = if w.r#ref.starts_with('b') { tr("Responder ao agent no terminal") }
                                else if w.r#ref.starts_with('t') { tr("Revisar") }
                                else { tr("Responder") };
                            resp.on_hover_text(format!("{}\n{}", w.text.trim(), next))
                        } else { resp };
                        self.hits.insert(format!("smart_row_{i}"), resp.rect);
                        if resp.clicked() {
                            open = Some((t.book_id.clone(), t.thread.clone(), c.key(), i));
                        }
                    }
                    Conv::Convo(cv) => {
                        // the DM list's row (DmNav): the face with its presence dot, or a group's two faces
                        let r = cv.room();
                        let here = current.0.as_deref() == Some(r.room_id.as_str());
                        // no dot without a number (#243): unread with no count is only bold
                        let (signal, strong) = if here { (Signal::None, false) } else { crate::news_signal(r) };
                        let group = matches!(cv, crate::groups::Convo::Group(_));
                        let who = (!r.last_text.is_empty())
                            .then(|| {
                                if r.last_agent {
                                    Some(LastWho::Name(if r.last_agent_name.is_empty() { "agent".into() } else { r.last_agent_name.clone() }))
                                } else if r.last_by == me {
                                    Some(LastWho::You)
                                } else if group {
                                    Some(LastWho::Name(if r.last_by_name.is_empty() { r.last_by.split('@').next().unwrap_or("").to_string() } else { r.last_by_name.clone() }))
                                } else {
                                    None
                                }
                            })
                            .flatten();
                        let title = match cv {
                            crate::groups::Convo::Group(g) => g.title(),
                            crate::groups::Convo::Dm(r, _) => r.title.clone(),
                        };
                        let at = c.at();
                        let it = Item {
                            title: &title,
                            time: (at > 0).then(|| crate::short_ago(at, now)),
                            strong,
                            muted: false,
                            done: false,
                            preview: (!r.last_text.is_empty()).then(|| (who.as_ref(), r.last_text.as_str())),
                            signal,
                            count: crate::Count::None,
                            selected: here,
                            action: false,
                            quiet: false,
                        };
                        let resp = match cv {
                            crate::groups::Convo::Group(g) => crate::inbox_item(ui, &it, |painter, rect| crate::avatar::paint_group(painter.ctx(), painter, rect, &g.faces(), p.sidebar), p),
                            crate::groups::Convo::Dm(_, email) => {
                                let on = online.contains(&email.to_lowercase());
                                crate::inbox_item(
                                    ui,
                                    &it,
                                    |painter, rect| {
                                        crate::avatar::paint(painter.ctx(), painter, rect, email);
                                        let dot = rect.right_bottom() - vec2(2.0, 2.0);
                                        painter.circle_filled(dot, 6.0, p.sidebar);
                                        painter.circle_filled(dot, 4.0, if on { p.brand } else { p.subtle_fg });
                                    },
                                    p,
                                )
                            }
                        };
                        self.hits.insert(format!("smart_row_{i}"), resp.rect);
                        if resp.clicked() {
                            open = Some((r.room_id.clone(), "main".into(), c.key(), i));
                        }
                    }
                }
            }
        });
        if let Some((room, thread, key, at)) = open {
            // it opens beside the list (web `?inbox=1`): the sidebar stays the Inbox's while it is open
            self.smart.beside = (thread != "main").then(|| room.clone());
            self.smart.hold = Some((key, at));
            self.open_room_at(&room, &thread);
        }
    }

    /// The doc "Hoje"'s top (approved mock v5, item 5): the daily review's hint without an agent, "Uso da semana",
    /// then "Precisa de você"; the doc your agent keeps follows.
    pub(crate) fn smart_today(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let w = ui.available_width();
        let data = self.room_id.as_ref().and_then(|r| self.nav.agents.as_ref().filter(|(x, _)| x == r)).map(|(_, v)| v.clone());
        let en = crate::i18n::english();
        let now = crate::live_ui::now_ms();
        // no agent of yours on here: nothing wakes for the day's review (SmartReviewHint)
        if let Some(v) = &data
            && !crate::agents::yours(v).iter().any(|a| a["on"] == true)
        {
            card_frame(p).show(ui, |ui| {
                ui.set_width(w - 26.0);
                let text = egui::RichText::new(tr("Ligue um agent para receber a revisão do dia")).color(p.foreground);
                let b = text_and_button(ui, text, crate::ds::button::Button::new(tr("Ligar agent")).size(crate::ds::button::Size::Sm));
                self.hits.insert("smart_review_hint_button".into(), b.rect);
                if b.clicked() {
                    self.smart.modal = Some(Tab::Agents);
                }
            });
            ui.add_space(12.0);
        }
        // Uso da semana: one line per plan; a click opens "Seus agents" on Uso e ritmo
        let lines = data.as_ref().map(|v| usage_lines(v, now)).unwrap_or_default();
        let renews = lines.iter().find_map(|l| l.pace.as_ref().map(|p| p.resets_at).filter(|r| *r > 0));
        let lh = 22.0;
        let body_h = if lines.is_empty() { 20.0 } else { lines.iter().map(|l| if l.pace.is_some() { lh + 18.0 } else { lh }).sum::<f32>() + (lines.len() - 1) as f32 * 8.0 };
        // the title and "Renova …" (left of the chevron, 20 from the edge) share the top row when they fit, else
        // "Renova …" goes under the title (row_fit, as the hint's button)
        let title = ui.painter().layout_no_wrap(tr("Uso da semana").into(), crate::ds::body(crate::ds::weight::SEMIBOLD), p.foreground);
        let renew = renews.map(|at| ui.painter().layout_no_wrap(trf("Renova {day}", &[("day", weekday(at, en))]), crate::ds::meta(), p.muted_fg));
        let renew_under = renew.as_ref().is_some_and(|g| row_fit(w - 24.0, title.size().x, g.size().x + 20.0, 8.0) == RowFit::Stacked);
        let under_h = if renew_under { 18.0 } else { 0.0 };
        let (card, resp) = ui.allocate_exact_size(vec2(w, 24.0 + 32.0 + body_h + under_h), Sense::click());
        self.hits.insert("smart_usage_card".into(), card);
        let painter = ui.painter();
        painter.rect_filled(card, radius::SURFACE, if resp.hovered() { theme::mix(p.card, p.accent, 0.4) } else { p.card });
        painter.rect_stroke(card, radius::SURFACE, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
        let (x0, x1) = (card.left() + 12.0, card.right() - 12.0);
        let mut y = card.top() + 12.0 + 10.0;
        painter.galley(pos2(x0, y - title.size().y / 2.0), title, p.foreground);
        icons::paint(painter, Rect::from_center_size(pos2(x1 - 7.0, y), Vec2::splat(14.0)), Icon::ChevronRight, 14.0, p.muted_fg);
        if let Some(g) = renew {
            let at = if renew_under { pos2(x0, y + under_h - g.size().y / 2.0) } else { pos2(x1 - 20.0 - g.size().x, y - g.size().y / 2.0) };
            painter.galley(at, g, p.muted_fg);
        }
        y += 10.0 + 12.0 + under_h;
        if lines.is_empty() {
            painter.text(pos2(x0, y + 10.0), Align2::LEFT_CENTER, tr("Nenhum agent seu com leitura de plano ainda."), crate::ds::meta(), p.muted_fg);
        }
        for l in &lines {
            let cy = y + lh / 2.0;
            crate::agents::logo(painter, Rect::from_center_size(pos2(x0 + 10.0, cy), Vec2::splat(20.0)), &l.kind, false, p);
            painter.text(pos2(x0 + 28.0, cy), Align2::LEFT_CENTER, crate::agents::kind_name(&l.kind), crate::ds::body(crate::ds::weight::REGULAR), p.foreground);
            match &l.pace {
                Some(pace) => {
                    painter.text(pos2(x1, cy), Align2::RIGHT_CENTER, format!("{}%", pace.week), crate::ds::body(crate::ds::weight::REGULAR), p.foreground);
                    meter(painter, Rect::from_min_max(pos2(x0 + 128.0, cy - 6.0), pos2(x1 - 44.0, cy + 6.0)), pace.week, pace.expected, p);
                    let tight = tone(Some(pace)) == Tone::Tight;
                    let font = if tight { crate::ds::font(crate::ds::META, crate::ds::weight::MEDIUM) } else { crate::ds::meta() };
                    painter.text(pos2(x0 + 28.0, cy + lh / 2.0 + 8.0), Align2::LEFT_CENTER, pace_text(Some(pace), false, en), font, if tight { p.destructive } else { p.muted_fg });
                    y += lh + 18.0 + 8.0;
                }
                None => {
                    painter.text(pos2(x0 + 128.0, cy), Align2::LEFT_CENTER, tr("sem dado"), crate::ds::meta(), p.muted_fg);
                    y += lh + 8.0;
                }
            }
        }
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.smart.modal = Some(Tab::Usage);
        }
        ui.add_space(16.0);
        // Precisa de você (WaitsForYou): one line per item, the most urgent kind first
        ui.label(egui::RichText::new(tr("Precisa de você")).font(crate::ds::body(crate::ds::weight::SEMIBOLD)).color(p.foreground));
        ui.add_space(8.0);
        let waits = self.waits.clone();
        let items = waits_by_action(&waits);
        if items.is_empty() {
            ui.label(egui::RichText::new(tr("Nada espera você agora.")).color(p.muted_fg));
        } else {
            let row_h = 40.0;
            let (list, _) = ui.allocate_exact_size(vec2(w, row_h * items.len() as f32), Sense::hover());
            ui.painter().rect_filled(list, radius::SURFACE, p.card);
            let mut open = None;
            for (i, (a, wt)) in items.iter().enumerate() {
                let r = Rect::from_min_size(pos2(list.left(), list.top() + i as f32 * row_h), vec2(w, row_h));
                let resp = ui.interact(r, egui::Id::new(("smart_wait", &wt.book_id, &wt.r#ref)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                if resp.hovered() {
                    ui.painter().rect_filled(r.shrink(1.0), radius::SURFACE, theme::mix(p.card, p.accent, 0.4));
                }
                if i > 0 {
                    ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, p.border));
                }
                let icon = self.rooms.iter().find(|x| x.room_id == wt.book_id).and_then(|x| x.icon);
                let tile = Rect::from_center_size(pos2(r.left() + 22.0, r.center().y), Vec2::splat(20.0));
                crate::avatar::paint_room(ui.ctx(), ui.painter(), tile, &wt.room, radius::SM, icon.map(|v| (wt.book_id.as_str(), v)));
                let late = now - wt.ts > LATE_MS;
                let word = a.label().to_lowercase();
                let wg = ui.painter().layout_no_wrap(word, crate::ds::meta(), if late { p.destructive } else { p.muted_fg });
                let wx = r.right() - 12.0 - wg.size().x;
                ui.painter().galley(pos2(wx, r.center().y - wg.size().y / 2.0), wg, p.muted_fg);
                let title = wt.topic.clone().filter(|t| !t.is_empty()).unwrap_or_else(|| wt.room.clone());
                let mut job = egui::text::LayoutJob::simple_singleline(title, crate::ds::body(crate::ds::weight::REGULAR), p.foreground);
                job.wrap = egui::text::TextWrapping::truncate_at_width(wx - 8.0 - (tile.right() + 10.0));
                let g = ui.painter().layout_job(job);
                ui.painter().galley(pos2(tile.right() + 10.0, r.center().y - g.size().y / 2.0), g, p.foreground);
                self.hits.insert(format!("smart_wait_{i}"), r);
                if resp.clicked() {
                    open = Some((wt.book_id.clone(), if wt.thread.is_empty() { "main".to_string() } else { wt.thread.clone() }));
                }
            }
            ui.painter().rect_stroke(list, radius::SURFACE, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
            if let Some((room, thread)) = open {
                self.open_room_at(&room, &thread);
            }
        }
        ui.add_space(20.0);
    }

    /// "Seus agents" (web SmartAgents): Agents | Uso e ritmo. Drawn over the window while open (panels.rs overlays).
    pub(crate) fn smart_agents_modal(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(tab) = self.smart.modal else { return };
        // only over the Inbox room (asked before it opened, as DECO_SMART=agents does: it shows once the room is open)
        let Some(room) = self.room_id.clone().filter(|r| is_id(r) && !self.nav.home) else { return };
        let me = self.me.clone();
        let data = self.nav.agents.as_ref().filter(|(r, _)| *r == room).map(|(_, v)| v.clone()).unwrap_or(Value::Null);
        let en = crate::i18n::english();
        let now = crate::live_ui::now_ms();
        let width = crate::ds::dialog::width(ctx.content_rect().width(), 480.0);
        let mut tab_now = tab;
        let mut ligar_click: Option<Ligar> = None;
        let shown = crate::ds::dialog::Dialog::new("smart_agents").title(tr("Seus agents")).description(tr("Desligado nesta sala não gasta plano.")).width(width).show(ctx, |ui| {
            let w = ui.available_width();
            let (seg, _) = ui.allocate_exact_size(vec2(w, 36.0), Sense::hover());
            self.hits.insert("smart_modal_tabs".into(), seg);
            if let Some(i) = segmented(ui, seg, &[tr("Agents"), tr("Uso e ritmo")], usize::from(tab == Tab::Usage), "smart_modal_tab", p) {
                tab_now = if i == 1 { Tab::Usage } else { Tab::Agents };
            }
            ui.add_space(12.0);
            egui::ScrollArea::vertical().id_salt("smart_modal_scroll").min_scrolled_height((ctx.content_rect().height() * 0.6).clamp(200.0, 440.0)).max_height((ctx.content_rect().height() * 0.6).max(200.0)).show(ui, |ui| {
                ui.set_width(w);
                match tab {
                    Tab::Agents => {
                        // today's list of your agents in a room (as in Equipe): logo, state, switch, remove, Conectar agent
                        egui::Frame::new().fill(p.card).stroke(Stroke::new(1.0, p.border)).corner_radius(radius::SURFACE).inner_margin(egui::Margin::same(4)).show(ui, |ui| {
                            ui.set_width(w - 10.0);
                            ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
                            self.picker_body(ui, &data, &room, &me, true, p);
                        });
                        let never = ligar(&data);
                        if !never.is_empty() {
                            ui.add_space(12.0);
                            card_frame(p).show(ui, |ui| {
                                ui.set_width(w - 26.0);
                                for (i, o) in never.iter().enumerate() {
                                    if i > 0 {
                                        ui.add_space(8.0);
                                        let (r, _) = ui.allocate_exact_size(vec2(w - 26.0, 1.0), Sense::hover());
                                        ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, p.border));
                                        ui.add_space(8.0);
                                    }
                                    let (r, _) = ui.allocate_exact_size(vec2(w - 26.0, 40.0), Sense::hover());
                                    let tile = Rect::from_center_size(pos2(r.left() + 18.0, r.center().y), Vec2::splat(32.0));
                                    crate::agents::logo(ui.painter(), tile, o.kind, true, p);
                                    let never_g = ui.painter().layout_no_wrap(tr("nunca conectado").into(), crate::ds::meta(), p.muted_fg);
                                    let nx = r.right() - never_g.size().x;
                                    ui.painter().galley(pos2(nx, r.center().y - never_g.size().y / 2.0), never_g, p.muted_fg);
                                    let x = tile.right() + 12.0;
                                    let mut job = egui::text::LayoutJob::default();
                                    job.append(crate::agents::kind_name(o.kind), 0.0, egui::TextFormat::simple(crate::ds::body(crate::ds::weight::MEDIUM), p.foreground));
                                    job.append(&format!("  @{}", o.name), 0.0, egui::TextFormat::simple(crate::ds::body(crate::ds::weight::REGULAR), p.muted_fg));
                                    job.wrap = egui::text::TextWrapping::truncate_at_width(nx - 8.0 - x);
                                    let g = ui.painter().layout_job(job);
                                    ui.painter().galley(pos2(x, r.center().y - 9.0 - g.size().y / 2.0), g, p.foreground);
                                    ui.painter().text(pos2(x, r.center().y + 10.0), Align2::LEFT_CENTER, &o.machine_name, crate::ds::meta(), p.muted_fg);
                                    ui.add_space(6.0);
                                    ui.horizontal(|ui| {
                                        ui.add_space(44.0);
                                        let b = ui.add_enabled(!self.nav.busy, crate::ds::button::Button::new(trf("Ligar como @{name}", &[("name", &o.name)])).size(crate::ds::button::Size::Sm));
                                        self.hits.insert(format!("smart_ligar_{i}"), b.rect);
                                        if b.clicked() {
                                            ligar_click = Some(o.clone());
                                        }
                                        ui.add_space(8.0);
                                        ui.label(egui::RichText::new(tr("o nome que já tem nesta máquina")).font(crate::ds::meta()).color(p.muted_fg));
                                    });
                                }
                            });
                        }
                        if self.smart.ligar_failed {
                            ui.add_space(8.0);
                            ui.label(egui::RichText::new(tr("Não ligou. Tente de novo.")).color(p.destructive));
                        }
                    }
                    Tab::Usage => {
                        let lines = usage_lines(&data, now);
                        if lines.is_empty() {
                            ui.label(egui::RichText::new(tr("Nenhum agent seu com leitura de plano ainda.")).color(p.muted_fg));
                        }
                        for (i, l) in lines.iter().enumerate() {
                            if i > 0 {
                                ui.add_space(12.0);
                            }
                            card_frame(p).show(ui, |ui| {
                                let iw = w - 26.0;
                                ui.set_width(iw);
                                let (r, _) = ui.allocate_exact_size(vec2(iw, 24.0), Sense::hover());
                                crate::agents::logo(ui.painter(), Rect::from_center_size(pos2(r.left() + 10.0, r.center().y), Vec2::splat(20.0)), &l.kind, false, p);
                                let right = match &l.pace {
                                    Some(pace) => trf("{n}% da semana", &[("n", &pace.week.to_string())]),
                                    None => tr("sem dado").into(),
                                };
                                let rg = ui.painter().layout_no_wrap(right, crate::ds::body(crate::ds::weight::REGULAR), p.foreground);
                                let rx = r.right() - rg.size().x;
                                ui.painter().galley(pos2(rx, r.center().y - rg.size().y / 2.0), rg, p.foreground);
                                let mut job = egui::text::LayoutJob::default();
                                job.append(crate::agents::kind_name(&l.kind), 0.0, egui::TextFormat::simple(crate::ds::body(crate::ds::weight::MEDIUM), p.foreground));
                                job.append(&format!("  @{}", l.name), 0.0, egui::TextFormat::simple(crate::ds::body(crate::ds::weight::REGULAR), p.muted_fg));
                                job.wrap = egui::text::TextWrapping::truncate_at_width(rx - 8.0 - (r.left() + 28.0));
                                let g = ui.painter().layout_job(job);
                                ui.painter().galley(pos2(r.left() + 28.0, r.center().y - g.size().y / 2.0), g, p.foreground);
                                let Some(pace) = &l.pace else { return };
                                ui.add_space(8.0);
                                let (m, _) = ui.allocate_exact_size(vec2(iw, 12.0), Sense::hover());
                                meter(ui.painter(), m, pace.week, pace.expected, p);
                                ui.add_space(8.0);
                                let mut info = Vec::new();
                                if let Some(e) = pace.expected {
                                    info.push(trf("Esperado hoje: {n}%.", &[("n", &e.to_string())]));
                                }
                                if pace.resets_at > 0 {
                                    info.push(trf("Renova {when}.", &[("when", &when(pace.resets_at, en))]));
                                }
                                if !info.is_empty() {
                                    ui.label(egui::RichText::new(info.join(" ")).font(crate::ds::meta()).color(p.muted_fg));
                                }
                                let tight = tone(Some(pace)) == Tone::Tight;
                                let font = if tight { crate::ds::font(crate::ds::META, crate::ds::weight::MEDIUM) } else { crate::ds::meta() };
                                ui.label(egui::RichText::new(pace_text(Some(pace), true, en)).font(font).color(if tight { p.destructive } else { p.muted_fg }));
                                // the 5-hour window, when the plan has one
                                if let Some((pct, at)) = pace.five {
                                    ui.add_space(6.0);
                                    let mut five = trf("Janela de 5h: {n}% usado", &[("n", &pct.to_string())]);
                                    if at > 0 {
                                        let t = Local.timestamp_millis_opt(at).single().map(|t| format!("{:02}:{:02}", t.hour(), t.minute())).unwrap_or_default();
                                        five = format!("{five} · {}", trf("Renova às {time}.", &[("time", &t)]));
                                    }
                                    ui.label(egui::RichText::new(five).font(crate::ds::meta()).color(p.muted_fg));
                                }
                            });
                        }
                    }
                }
            });
        });
        self.hits.insert("smart_modal".into(), shown.rect);
        if let Some(o) = ligar_click {
            self.smart.ligar_failed = false;
            let body = json!({"machine": o.machine, "kind": o.kind, "name": o.name});
            self.person_write("persona", format!("{room} {body}"), move |pe| pe.api_post(&format!("/api/books/{room}/room-agents"), body));
        }
        // "Conectar agent" opened the wizard: it takes the window
        if shown.close || self.picker.wizard.is_some() {
            self.smart.modal = None;
            self.smart.ligar_failed = false;
        } else {
            self.smart.modal = Some(tab_now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait(book: &str, r: &str, thread: &str, ts: i64, text: &str, author: &str) -> Wait {
        Wait { book_id: book.into(), r#ref: r.into(), thread: thread.into(), ts, text: text.into(), author: author.into(), room: "Sala".into(), ..Default::default() }
    }

    /// Cecilia (Dec 2026): in a narrow window "Ligar agent" was drawn over "Ligue um agent para receber a revisão do
    /// dia". The button stays on the text's row only when both fit; else it goes under the text.
    #[test]
    fn a_card_button_goes_under_its_text_when_they_do_not_fit() {
        // the hint card in her print: ~330 px of text, an Sm button of ~100 px, an inner width of ~370
        assert_eq!(row_fit(370.0, 330.0, 100.0, 8.0), RowFit::Stacked);
        assert_eq!(row_fit(900.0, 330.0, 100.0, 8.0), RowFit::Inline);
        // exactly enough room is one row; a point less is not
        assert_eq!(row_fit(438.0, 330.0, 100.0, 8.0), RowFit::Inline);
        assert_eq!(row_fit(437.0, 330.0, 100.0, 8.0), RowFit::Stacked);
        // the gap counts
        assert_eq!(row_fit(430.0, 330.0, 100.0, 0.0), RowFit::Inline);
        assert_eq!(row_fit(430.0, 330.0, 100.0, 8.0), RowFit::Stacked);
    }

    /// The helper lays it out that way: with a narrow card the button's left edge is the text's and it sits below it;
    /// in a wide one it is on the same row, at the right edge.
    #[test]
    fn text_and_button_stacks_in_a_narrow_card_and_not_in_a_wide_one() {
        let lay = |width: f32| {
            let ctx = egui::Context::default();
            crate::install_fonts(&ctx);
            let mut out = (Rect::NOTHING, Rect::NOTHING);
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 600.0))), ..Default::default() };
            let mut frame = ctx.run_ui(input, |ui| {
                let (left, top) = (ui.cursor().left(), ui.cursor().top());
                let b = text_and_button(ui, egui::RichText::new("Ligue um agent para receber a revisão do dia"), crate::ds::button::Button::new("Ligar agent").size(crate::ds::button::Size::Sm));
                out = (Rect::from_min_max(pos2(left, top), pos2(width, b.rect.top())), b.rect.translate(vec2(-left, -top)));
            });
            frame.textures_delta.clear();
            out
        };
        let (above, b) = lay(260.0);
        assert!(b.left().abs() <= 0.5, "narrow: the button on the left, {b:?}");
        assert!(above.height() > 30.0, "narrow: the button under the wrapped text, {above:?} {b:?}");
        assert!(b.right() <= 260.0);
        let (above, b) = lay(900.0);
        assert!((b.right() - (900.0 - above.left())).abs() <= 0.5 + above.left(), "wide: the button at the right edge, {b:?}");
        assert!(b.left() > 400.0, "wide: right of the text, {b:?}");
        assert!(b.top() < 8.0, "wide: on the text's row, {b:?}");
    }

    #[test]
    fn inbox_speaker_follows_the_latest_line_and_distinguishes_agents() {
        let mut t = InboxThread { creator: Some("creator@test".into()), ..Default::default() };
        assert!(matches!(thread_speaker(&t, "me"), (Speaker::Person("creator@test"), None)));
        t.creator_agent = Some(crate::inbox::CreatorAgent { via: Some("claude".into()) });
        assert!(matches!(thread_speaker(&t, "me"), (Speaker::Agent("claude"), None)));
        t.last = Some(crate::inbox::ThreadLast { author: "me".into(), ..Default::default() });
        assert!(matches!(thread_speaker(&t, "me"), (Speaker::Person("me"), Some(LastWho::You))));
        t.last = Some(crate::inbox::ThreadLast {
            author: "bia@test".into(), author_name: Some("Bia".into()), name: Some("Dex".into()),
            kind: Some("agent".into()), via: Some("codex".into()), ..Default::default()
        });
        assert!(matches!(thread_speaker(&t, "bia@test"), (Speaker::Agent("codex"), Some(LastWho::Name(n))) if n == "Dex"));
        assert!(matches!(thread_speaker(&t, "me"), (Speaker::Agent("codex"), Some(LastWho::Name(n))) if n.contains("Bia") && n.contains("Dex")));
    }

    #[test]
    fn ids() {
        assert!(is_id("si0123456789abcdef0123"));
        assert!(!is_id("si0123456789abcdef012")); // short
        assert!(!is_id("dm0123456789abcdef0123"));
        assert!(!is_id("si0123456789ABCDEF0123"));
    }

    #[test]
    fn row_request_matches_room_and_thread_then_priority_and_time() {
        let waits = [
            wait("r1", "u1", "e1", 50, "", "bia"),
            wait("r2", "a2", "e1", 60, "", "me"),
            wait("r1", "b3", "e2", 70, "", "me"),
            wait("r1", "m4", "e1", 40, "", "bia"),
            wait("r1", "t5", "e1", 45, "", "bia"),
            wait("r1", "a6", "e1", 20, "", "me"),
            wait("r1", "b7", "e1", 30, "", "me"),
        ];
        assert!(row_request(&waits[..3], "r1", "e1").is_none());
        let pick = |n: usize| row_request(&waits[..n], "r1", "e1").map(|(high, w)| (high, w.r#ref.as_str()));
        assert_eq!(pick(5), Some((false, "t5")));
        assert_eq!(pick(7), Some((true, "b7")));
    }

    /// groups.ts: by kind in the mock's order, newest first; the Inbox's own waits out; a thread wait only when it is
    /// for you now; an unread conversation that already has a wait listed once.
    #[test]
    fn waits_grouped_by_action() {
        let w = vec![
            wait("r1", "u1", "e1", 10, "", "bia"),
            wait("r1", "m5", "e1", 20, "", "bia"),
            wait("r2", "a7", "main", 30, "", "me"),
            wait("r2", "t3", "e2", 40, "", "me"),
            wait("r3", "ee4", "e4", 50, "review|3/3", ""),
            wait("r3", "ee5", "e5", 60, "doing|1/3", ""),
            wait("r3", "ee6", "e6", 70, "todo|0/1", "ai"),
            wait("r4", "u9", "e9", 80, "", "bia"),
            wait("r4", "m6", "e8", 15, "", "bia"),
            wait("si0123456789abcdef0123", "m1", "main", 90, "", "bia"),
        ];
        let got: Vec<(Action, &str)> = waits_by_action(&w).into_iter().map(|(a, w)| (a, w.r#ref.as_str())).collect();
        assert_eq!(
            got,
            vec![
                (Action::Reply, "u9"),
                (Action::Reply, "m5"),
                (Action::Reply, "m6"),
                (Action::Approve, "a7"),
                (Action::Review, "t3"),
                (Action::Decide, "ee6"),
                (Action::Decide, "ee4"),
            ]
        );
    }

    /// usagePace.ts: the week, the pace's mark, what is left, when it runs out; nothing past the reset or too early.
    #[test]
    fn pace_of_a_week() {
        let now = 1_000_000_000_000i64;
        let day = 86_400_000i64;
        // 4 of 7 days passed, 41% used: 72% projected, 28 left
        let u = json!({"seven_day": {"pct": 41, "resets_at": (now + 3 * day) / 1000}, "five_hour": {"pct": 20, "resets_at": (now + 3_600_000) / 1000}, "at": 1});
        let p = usage_pace(&u, now).unwrap();
        assert_eq!((p.week, p.expected, p.left, p.out_at), (41.0, Some(57.0), Some(28.0), None));
        assert_eq!(p.five, Some((20.0, now + 3_600_000)));
        assert_eq!(tone(Some(&p)), Tone::Ok);
        assert_eq!(pace_text(Some(&p), false, false), "no ritmo, sobra 28%");
        assert_eq!(pace_text(Some(&p), true, true), "at this pace, 28% left");
        // 62% in 4 days: it runs out before the reset (in red, the day named)
        let u = json!({"seven_day": {"pct": 62, "resets_at": (now + 3 * day) / 1000}, "at": 1});
        let p = usage_pace(&u, now).unwrap();
        assert_eq!(p.left, Some(0.0));
        let out = p.out_at.unwrap();
        assert!(out > now && out < now + 3 * day);
        assert_eq!(tone(Some(&p)), Tone::Tight);
        assert_eq!(pace_text(Some(&p), true, false), format!("no ritmo atual, acaba {}", weekday(out, false)));
        // the week reset already: no reading; the first hour: too early to say
        assert_eq!(usage_pace(&json!({"seven_day": {"pct": 5, "resets_at": (now - day) / 1000}}), now), None);
        let early = usage_pace(&json!({"seven_day": {"pct": 1, "resets_at": (now + 7 * day - 3_600_000) / 1000}}), now).unwrap();
        assert_eq!((early.left, tone(Some(&early))), (None, Tone::None));
        assert_eq!(pace_text(Some(&early), false, false), "cedo pra saber o ritmo");
        assert_eq!(pace_text(None, false, false), "sem dado");
        assert_eq!(usage_pace(&json!({}), now), None);
    }

    /// usage.ts: one line per computer and client; the agents read's `mine`.
    #[test]
    fn usage_lines_one_per_plan() {
        let v = json!({"mine": [
            {"name": "claude", "kind": "claude", "machine": "m1", "usage": {"seven_day": {"pct": 10, "resets_at": 0}}},
            {"name": "claude-2", "kind": "claude", "machine": "m1"},
            {"name": "codex", "kind": "codex", "machine": "m1"},
        ]});
        let l = usage_lines(&v, 0);
        assert_eq!(l.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["claude", "codex"]);
        assert_eq!(l[0].pace.as_ref().map(|p| p.week), Some(10.0));
        assert_eq!(l[1].pace, None);
    }

    /// agents.ts ligarOptions: each agent installed on an open computer that has no agent of its kind here, with the
    /// next free name; offline computers and agents already here are not offered.
    #[test]
    fn ligar_offers_the_never_connected() {
        let v = json!({
            "mine": [{"id": "a1", "name": "claude", "kind": "claude", "machine": "m1"}],
            "machines": [
                {"id": "m1", "name": "MacBook", "online": true, "kinds": {"claude": "2.1", "codex": "0.5"}},
                {"id": "m2", "name": "Mac mini", "online": true, "kinds": {"claude": "2.1"}},
                {"id": "m3", "name": "Velho", "online": false, "kinds": {"claude": "2.1"}},
                {"id": "s1", "name": "sandbox", "kind": "sandbox", "online": true},
            ]
        });
        let got: Vec<(String, &str, String)> = ligar(&v).into_iter().map(|o| (o.machine, o.kind, o.name)).collect();
        assert_eq!(got, vec![("m1".into(), "codex", "codex".into()), ("m2".into(), "claude", "claude-2".into())]);
    }

    #[test]
    fn own_dm_needs_a_preview_and_sorts_with_the_other_conversations() {
        let room = |id: &str, at: &str| RoomRef { room_id: id.into(), last_activity: at.into(), ..Default::default() };
        let mut own = room("self", "2000");
        let talked = vec![(room("new", "3000"), "bia@x".into()), (room("old", "1000"), "caio@x".into())];
        assert_eq!(inbox_dms(&talked, None, "me@x").len(), 2);
        assert_eq!(inbox_dms(&talked, Some(&own), "me@x").len(), 2);
        own.last_text = "Notas".into();
        let entries = inbox_dms(&talked, Some(&own), "me@x");
        assert_eq!(entries[0].0.title, tr("Você"));
        assert_eq!(entries[0].1, "me@x");
        assert_eq!(inbox_dms(&entries, Some(&own), "me@x").len(), 3);
        let rows = todas(&[], crate::groups::conversations(&entries, &[]));
        assert_eq!(rows.iter().map(Conv::key).collect::<Vec<_>>(), ["dm:new", "dm:self", "dm:old"]);
    }

    /// Conversas: threads (the Inbox's too) and rooms in one list, newest first; done threads, DMs and groups out.
    #[test]
    /// That was Conversas. Todas: the open threads you follow (the Inbox's too) and your DMs and groups, newest first.
    fn todas_newest_first() {
        let t = |book: &str, thread: &str, ts: f64, done: bool| InboxThread { book_id: book.into(), thread: thread.into(), ts, done, status: if done { "done".into() } else { "doing".into() }, ..Default::default() };
        let threads = vec![t("r1", "e1", 3_000_000_000_000.0, false), t("r1", "e2", 5_000_000_000_000.0, true), t("si0123456789abcdef0123", "e3", 9_000_000_000_000.0, false)];
        let room = |id: &str, at: &str| RoomRef { room_id: id.into(), title: id.into(), last_activity: at.into(), ..Default::default() };
        let talked = vec![(room("dm000000000000000000b1", "9500000000000"), "bia@x.test".to_string()), (room("dm000000000000000000c1", "1000000000"), "caio@x.test".to_string())];
        let groups = vec![crate::groups::Group { room: room("g1", "4000000000000"), others: vec![] }];
        let rows = todas(&threads, crate::groups::conversations(&talked, &groups));
        let got: Vec<String> = rows.iter().map(Conv::key).collect();
        assert_eq!(got, ["dm:dm000000000000000000b1", "si0123456789abcdef0123/e3", "dm:g1", "r1/e1", "dm:dm000000000000000000c1"]);
    }

    /// The DMs tab is Pra você's pattern (Pamela, Dec 2026): one list by time, "Você" among the others where its time
    /// puts it (not pinned over a "Conversas" header), even before anything was written there (the tab is its shortcut).
    #[test]
    fn the_dms_tab_is_one_list_by_time_with_you_in_it() {
        let room = |id: &str, at: &str| RoomRef { room_id: id.into(), last_activity: at.into(), ..Default::default() };
        let talked = vec![(room("new", "3000"), "bia@x".into()), (room("old", "1000"), "caio@x".into())];
        let own = room("self", "2000");
        let entries = dm_tab(&talked, "self", Some(&own), "me@x");
        let rows = crate::groups::conversations(&entries, &[]);
        assert_eq!(rows.iter().map(|c| c.room().room_id.as_str()).collect::<Vec<_>>(), ["new", "self", "old"]);
        assert_eq!(rows[1].room().title, tr("Você"));
        assert_eq!(dm_tab(&entries, "self", Some(&own), "me@x").len(), 3, "never twice");
        assert_eq!(dm_tab(&talked, "", None, "me@x").len(), 2, "no own DM known: nothing to add");
    }

    /// Never written in "Você" (no room for it in /api/me yet, live.rs `dms` gives its id and no RoomRef): the DMs tab
    /// is still the one flat list, and "Você" is in it, at the bottom (no time), as the web's DmNav `flat`.
    #[test]
    fn the_dms_tab_has_you_at_the_bottom_before_you_ever_wrote_there() {
        let room = |id: &str, at: &str| RoomRef { room_id: id.into(), last_activity: at.into(), ..Default::default() };
        let talked = vec![(room("new", "3000"), "bia@x".into()), (room("old", "1000"), "caio@x".into())];
        let group = crate::groups::Group { room: room("g1", "2000"), ..Default::default() };
        let entries = dm_tab(&talked, "self", None, "me@x");
        let groups = [group];
        let rows = crate::groups::conversations(&entries, &groups);
        assert_eq!(rows.iter().map(|c| c.room().room_id.as_str()).collect::<Vec<_>>(), ["new", "g1", "old", "self"]);
        assert_eq!(rows[3].room().title, tr("Você"));
        assert!(matches!(rows[3], crate::groups::Convo::Dm(_, "me@x")), "your own DM, with your email");
    }

    /// Pra você lists the server's set as it is (GET /api/inbox/threads, src/forYou.ts: you wrote, you were mentioned,
    /// your agent wrote, or something waits on you), open threads only, plus your DMs and groups: a thread of a room
    /// you are only in, or one the server did not send, never shows (main had every room of yours in it).
    #[test]
    fn pra_voce_is_the_servers_threads_and_your_conversations_only() {
        let t = |thread: &str, why: &[&str], done: bool| InboxThread {
            book_id: "r1".into(),
            thread: thread.into(),
            ts: 1_000_000_000_000.0,
            done,
            status: if done { "done".into() } else { "doing".into() },
            why: why.iter().map(|w| w.to_string()).collect(),
            ..Default::default()
        };
        let threads = vec![t("agent", &["agent"], false), t("mention", &["mentioned"], false), t("closed", &["wrote"], true)];
        let rows = todas(&threads, vec![]);
        assert_eq!(rows.iter().map(Conv::key).collect::<Vec<_>>(), ["r1/agent", "r1/mention"]);
        assert!(rows.iter().all(|c| matches!(c, Conv::Thread(_))), "no room rows");
    }

    /// The Inbox's tabs are a room sidebar's chips (main.rs `filter_chip`): two pills apart, the chosen one inverted,
    /// the other muted, the same shapes as a room's "Todas"; only "Pra você" and "DMs" as text, no number.
    #[test]
    fn the_inbox_tabs_are_the_rooms_chips_with_no_number() {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let p = &theme::LIGHT;
        let draw = |f: &dyn Fn(&mut egui::Ui)| {
            let mut out = ctx.run_ui(Default::default(), |ui| f(ui));
            out.textures_delta.clear();
            let mut pills = vec![];
            let mut texts = vec![];
            for c in out.shapes {
                match c.shape {
                    egui::Shape::Rect(r) => pills.push((r.rect, r.fill, r.corner_radius)),
                    egui::Shape::Text(t) => texts.push(t.galley.job.text.clone()),
                    _ => {}
                }
            }
            (pills, texts)
        };
        let (pills, texts) = draw(&|ui| {
            smart_tabs(ui, pos2(12.0, 11.0), 30.0, false, p);
        });
        assert_eq!(texts, [tr("Pra você"), tr("DMs")], "no count beside the labels");
        assert_eq!(pills.len(), 2);
        assert_eq!((pills[0].1, pills[1].1), (p.foreground, p.muted), "the chosen one inverted, the other muted");
        assert!(pills[1].0.left() > pills[0].0.right(), "two pills apart, not one track");
        assert!(pills.iter().all(|(r, _, c)| r.height() == 30.0 && *c == egui::CornerRadius::same(15)), "round pills");
        let (dms, _) = draw(&|ui| {
            smart_tabs(ui, pos2(12.0, 11.0), 30.0, true, p);
        });
        assert_eq!((dms[0].1, dms[1].1), (p.muted, p.foreground));
        // a room's chip with the same label and state draws the same pill
        let (room, _) = draw(&|ui| {
            crate::filter_chip(ui, pos2(12.0, 11.0), 30.0, tr("Pra você"), true, egui::Id::new("room_chip"), p);
        });
        assert_eq!(room[0], pills[0]);
    }

    /// "Não lidas primeiro": the unread on top, each part by time; the open row keeps its place.
    #[test]
    fn unread_first_and_the_open_row_stays() {
        let mut rows = vec!["a", "B", "c", "D", "e"];
        unread_on_top(&mut rows, |r| r.chars().all(|c| c.is_uppercase()));
        assert_eq!(rows, ["B", "D", "a", "c", "e"]);
        let mut rows = vec!["c", "a", "b"];
        hold_open(&mut rows, |r| r.to_string(), Some(&("a".to_string(), 0)));
        assert_eq!(rows, ["a", "c", "b"]);
        let mut rows = vec!["c", "a", "b"];
        hold_open(&mut rows, |r| r.to_string(), Some(&("z".to_string(), 0)));
        assert_eq!(rows, ["c", "a", "b"], "gone from the list: nothing moves");
        hold_open(&mut rows, |r| r.to_string(), Some(&("c".to_string(), 9)));
        assert_eq!(rows, ["a", "b", "c"], "past the end: last");
    }

    #[test]
    fn conversas_badge_uses_unread_by_room_and_thread() {
        let waits = [
            json!({"book_id":"a", "thread":"e1", "ref":"ue1"}),
            json!({"book_id":"a", "thread":"e1", "ref":"m2"}),
            json!({"book_id":"b", "thread":"e1", "ref":"a3"}),
        ];
        let counts = crate::live::thread_counts(&json!({"a":{"e1":1,"e2":1}}), &waits);
        let row = |book: &str, id: &str| InboxThread { book_id: book.into(), thread: id.into(), ..Default::default() };
        assert_eq!(thread_unread(&counts, &row("a", "e1")), 1, "a mention does not add another unread");
        assert_eq!(thread_unread(&counts, &row("a", "e2")), 1, "an unread outside the waits page");
        assert_eq!(thread_unread(&counts, &row("b", "e1")), 0, "an approval alone is not an unread");
        let legacy = crate::live::thread_counts(&Value::Null, &waits);
        assert_eq!(thread_unread(&legacy, &row("a", "e1")), 1);
        assert_eq!(thread_unread(&legacy, &row("b", "e1")), 0);
    }

    #[test]
    fn dm_keeps_its_slot_only_while_open() {
        let mut anchor = Some(("a".to_string(), 1));
        let mut rows = vec!["a", "b", "c"];
        hold_dm(&mut rows, |r| r.to_string(), Some("a"), &mut anchor);
        assert_eq!(rows, ["b", "a", "c"]);
        rows = vec!["a", "c"];
        hold_dm(&mut rows, |r| r.to_string(), Some("c"), &mut anchor);
        assert_eq!(rows, ["a", "c"]);
        assert_eq!(anchor, None);
    }
}
