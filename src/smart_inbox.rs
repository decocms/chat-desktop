//! The new Inbox (Pamela, Dec 2026; the web's smart Inbox: decocms/chat#1238, #1254, #1267, #1270): your own room,
//! where you and your agents go through what waits for you. The rail's cube opens it: `POST /api/smart-inbox` as the
//! person answers its id (made the first time; the server also asks your agents for the day's review there, at most
//! once a day: `Book.smartReview`), so every opening sends it, as the web's does. A server that refuses (403: the
//! server still gates it) or can't be reached with no room known yet: the cube opens the old home, as before. No
//! flag here: the server decides.
//!
//! In that room (`is_id`: "si" + 20 hex, shared/dm.ts isSmartInboxId):
//! - the sidebar is version B (web SmartSidebar, decocms/chat#1564): the top bar (the search, always open, and +),
//!   then the pills Pra você, DMs, Não lidas N, Esperando você N and Abertas (list_pills.rs; the three last filter Pra
//!   você, no ⇅): Pra você one flat
//!   list, newest first, of the threads you follow (`/api/inbox/threads`, the home's read, kept while the list shows;
//!   no rooms: being in one is not following its threads) and your DMs and groups, newest first (a red number or bold moves nothing: thread 000df478, df22340d msg 4594,
//!   decocms/chat#1556);
//!   DMs the same rows in one list by time, "Você" among them once written in (`dm_tab`, DmNav without its header), with the + of a
//!   new DM. A thread's row has the face
//!   of who opened it with its room's icon in the corner, and its unsent draft ("Rascunho: …") over the last line. A
//!   row opens beside the list (the sidebar stays: `beside`), and keeps its place while open (`hold_open`). The list
//!   slides in from the side of the pill you went to (200 ms, fading; still with reduced motion). The pill picked is kept
//!   for the next launch (`TAB_KEY`, web AppShell `SMART_SIDEBAR_KEY`).
//! - no Equipe (a room of one person); the Inbox is the conversation "chat" (inbox_chat.rs, decocms/chat#1379): its
//!   top bar, "chat" pinned on top of both tabs (not a row of either), chat's pills in the chat and the composer
//!   without an agent.
//! - chat's summary of the day in the chat (brief.rs, decocms/chat#1355): what needs you, what looks done, what is
//!   stuck, and its triage. The doc "Hoje" opens beside the chat with "Uso da semana" (your plans' week: bars, the pace
//!   as quiet text, red only when the week runs out first) over the doc your agent keeps; no "Precisa de você" there
//!   and no agent hint (the summary needs no agent).
//! - the "Seu agent" box over your name opens "Seus agents": Agents (the app's own list, agents.rs `picker_body`, with
//!   each agent's logo and switch, then "Ligar como @nome" for an agent installed on an open computer that never
//!   joined) and "Uso e ritmo" (one card per plan: the week, the mark of what the pace would have used by now, what is
//!   left at the week's end, the 5-hour window).
//!
//! The pure parts (`usage_pace`, `usage_lines`, `pace_text`, `ligar`, `todas`, `hold_open`) port the web's
//! smart-inbox/groups.ts, shared/usagePace.ts, smart-inbox/usage.ts and agents.ts, and are unit-tested here.
//! `DECO_SMART=1|dms|agents|usage` opens it on launch (screenshots: scripts/screenshots.sh `smart*`).

use crate::api::{RoomRef, Wait};
use crate::ds::radius;
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::inbox::InboxThread;
use crate::list_pills::{self, InboxPill, ListFilter};
use crate::jobs::{self, Job};
use crate::theme::{self, Palette};
use crate::{App, Cmd, Item, LastWho, Signal, View};
use chrono::{Datelike, Local, TimeZone, Timelike};
use egui::{Align2, Rect, Sense, Stroke, Vec2, pos2, vec2};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// The web's isSmartInboxId: "si" + 20 hex.
pub fn is_id(id: &str) -> bool {
    id.len() == 22 && id.starts_with("si") && id[2..].bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub const WEEK_MS: f64 = 7.0 * 24.0 * 3_600_000.0;
/// Before this part of the week has passed a projection says too little (usagePace.ts EARLY).
const EARLY: f64 = 0.03;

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

    /// Its time with your send over it (`sent`, by key): the newer of the two, so a read without the send yet cannot
    /// move it back down (web threadInbox.ts threadInboxRows `activity`, max only).
    pub fn at_sent(&self, sent: &HashMap<String, i64>) -> i64 {
        sent.get(&self.key()).map_or(self.at(), |&s| s.max(self.at()))
    }

    /// The row's key: "room/thread" for a thread, "dm:room" for a DM or group (web ThreadInbox's keys).
    pub fn key(&self) -> String {
        match self {
            Conv::Thread(t) => format!("{}/{}", t.book_id, t.thread),
            Conv::Convo(c) => format!("dm:{}", c.room().room_id),
        }
    }
}

/// web home/personal.ts ACTIVITY_MS: how long your send's time stays drawn over the server's (by then the Inbox's
/// read has it).
pub const SENT_SECS: u64 = 30;

/// web personal.ts `bump`: when you sent in a thread, newer than every row drawn (`rows`, ms) and every other send,
/// so it goes to the top of the read rows at once, even when this clock is behind the server's.
pub fn sent_at(now: i64, rows: impl IntoIterator<Item = i64>, sent: impl IntoIterator<Item = i64>) -> i64 {
    rows.into_iter().chain(sent).map(|t| t + 1).fold(now, i64::max)
}

/// The DMs of Todas and the DMs tab (web roomRows "dms", decocms/chat#1517): your own ("Você") only once something is
/// written there.
fn inbox_dms(talked: &[(RoomRef, String)], own: Option<&RoomRef>, me: &str) -> Vec<(RoomRef, String)> {
    with_own_dm(talked, own.filter(|r| !r.last_text.is_empty()), me)
}

/// The DMs tab's conversations (Pamela, Dec 2026: Pra você's pattern, one list): the DMs you talked in and your own
/// ("Você") once something is written there, as every list has it (web DmNav `flat` on roomRows "dms", decocms/chat#1517:
/// no stand-in before), each placed by its time with the groups (groups.rs `conversations`).
pub fn dm_tab(talked: &[(RoomRef, String)], own_ref: Option<&RoomRef>, me: &str) -> Vec<(RoomRef, String)> {
    // the Inbox is the pinned "chat" on top (inbox_chat.rs, web DmNav isOwnerOnlyId), not a DM row
    let talked: Vec<(RoomRef, String)> = talked.iter().filter(|(r, _)| !crate::inbox_chat::is_owner_only(&r.room_id)).cloned().collect();
    inbox_dms(&talked, own_ref, me)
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

/// The DM lists' rows (groups.rs `conversations`, by time) with your sends over the server's times (`sent`, by row key
/// "dm:room"): a conversation you just wrote in goes to the top at once, as Todas' (web intents.ts `sent` moves the
/// room's `updated_at`, which orders the DM list).
pub fn by_sent<'a>(mut convos: Vec<crate::groups::Convo<'a>>, sent: &HashMap<String, i64>) -> Vec<crate::groups::Convo<'a>> {
    convos.sort_by_cached_key(|c| std::cmp::Reverse(Conv::Convo(*c).at_sent(sent)));
    convos
}

/// Conversas (web SmartSidebar `chats`): the open threads for you (the Inbox's own too) and your rooms (not DMs, not
/// group conversations) in one list was Conversas. Todas now (web InboxNav, Gimenes #12773, #12814): the open threads
/// you follow and your DMs and group conversations, the newest first. No rooms: being in a room is not following its
/// threads. `sent`: your sends of the last SENT_SECS by row key (`sent_at`), over the server's times.
pub fn todas<'a>(threads: &'a [InboxThread], waits: &[Wait], convos: Vec<crate::groups::Convo<'a>>, sent: &HashMap<String, i64>) -> Vec<Conv<'a>> {
    // the Inbox's rule for its threads (inbox.rs `followed_threads`): no done thread, none you dismissed
    let mut out: Vec<Conv> = crate::inbox::followed_threads(threads, waits).into_iter().map(Conv::Thread).collect();
    // the Inbox is the pinned "chat" on top (inbox_chat.rs), not a row here
    out.extend(convos.into_iter().filter(|c| !crate::inbox_chat::is_owner_only(&c.room().room_id)).map(Conv::Convo));
    out.sort_by_key(|c| std::cmp::Reverse(c.at_sent(sent)));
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

/// Match the room sidebar: counts cover every unread thread, while waits can be capped and include other actions.
fn thread_unread(counts: &crate::live::ThreadCounts, t: &InboxThread) -> u64 {
    counts.get(&t.book_id).and_then(|room| room.get(&t.thread)).copied().unwrap_or(0).into()
}

/// The order drawn last, kept while the list's page is on its way (web ThreadInbox `holding`, decocms/chat#1516): the
/// rows in `drawn` (key → place) keep their order among themselves; a row that was not drawn goes to its sorted place.
/// The list moves once, when the page comes, not by /api/me first and by the page a moment later.
pub fn hold_order<T>(rows: &mut Vec<T>, key_of: impl Fn(&T) -> String, drawn: &HashMap<String, usize>) {
    let mut held: Vec<(usize, usize)> = rows.iter().enumerate().filter_map(|(i, r)| drawn.get(&key_of(r)).map(|at| (i, *at))).collect();
    let slots: Vec<usize> = held.iter().map(|(i, _)| *i).collect();
    held.sort_by_key(|(_, at)| *at);
    let mut taken: Vec<Option<T>> = std::mem::take(rows).into_iter().map(Some).collect();
    let moved: Vec<T> = held.iter().map(|(i, _)| taken[*i].take().expect("each row once")).collect();
    for (slot, row) in slots.into_iter().zip(moved) {
        taken[slot] = Some(row);
    }
    *rows = taken.into_iter().flatten().collect();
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

/// The row open beside the list and the place it had when it opened (web threadInbox.ts `openPlace`): kept while it
/// stays open; another opens: its place in `drawn` (the list as last drawn, key → index). Nothing open, or a row not
/// drawn yet: none.
pub fn open_place(held: Option<(String, usize)>, open: Option<&str>, drawn: &HashMap<String, usize>) -> Option<(String, usize)> {
    let open = open?;
    if held.as_ref().is_some_and(|(key, _)| key == open) {
        return held;
    }
    drawn.get(open).map(|&index| (open.to_string(), index))
}

pub fn hold_dm<T>(rows: &mut Vec<T>, key: impl Fn(&T) -> String, current: Option<&str>, anchor: &mut Option<(String, usize)>) {
    if let Some((id, _)) = anchor.as_ref() {
        if Some(id.as_str()) != current || !rows.iter().any(|r| key(r) == *id) {
            *anchor = None;
        }
    }
    hold_open(rows, key, anchor.as_ref());
}

/// The row to open once `key` left the list drawn as `rows` (`thread_menu::thread_after_done`: the next thread under
/// it, else above, so ⌘⇧E again marks that one done: DMs are skipped, they have no done; `here`: still in the list) and
/// its place there once `key` is out: the one under it takes the place of the one that left (as the room's list,
/// main.rs `hold_place`).
pub fn next_in_place<'a>(rows: &[&'a str], key: &str, here: impl Fn(&str) -> bool) -> Option<Option<(&'a str, usize)>> {
    let thread = |k: &str| here(k) && !k.starts_with("dm:") && !k.ends_with("/main");
    let next = crate::thread_menu::thread_after_done(rows, key, thread)?;
    Some(next.map(|n| (n, rows.iter().take_while(|r| **r != n).filter(|r| **r != key && here(r)).count())))
}

/// The modal's tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Agents,
    Usage,
}

/// An item of a Pra você thread row's menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuPick {
    Link,
    Dismiss,
    Done,
}

/// A Pra você row's "Não tenho interesse" (web inbox.ts `ThreadDismissal`): pending until the room answers
/// `thread.dismiss`, then confirmed at the server's `dismiss_revision` (None: the server named none).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dismissal {
    pub confirmed: bool,
    pub revision: Option<i64>,
}

/// eframe storage: the sidebar's pill last picked (list_pills.rs `InboxPill::value`; web AppShell.svelte
/// `SMART_SIDEBAR_KEY` "vb:smart-sidebar", localStorage: this device's, every account, kept through a sign-out). Read
/// back with `list_pills::inbox_pill`: an unknown value is Pra você.
pub const TAB_KEY: &str = "smart_sidebar";

/// The rows dismissed here ("room/thread"), as the web's `dismissals` (inbox.ts `dismiss`, `confirmFollowing`): out of
/// the list while pending or confirmed; a failed dismissal lets its row back at once; a confirmed one lets it back
/// when a later read shows the row with `follow_revision` above the dismissal's revision.
#[derive(Default)]
pub struct Dismissals(HashMap<String, Dismissal>);

impl Dismissals {
    pub fn hides(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }

    /// The rows dismissed here, pending or confirmed ("room/thread"): in no number (App::hidden_threads).
    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.0.keys()
    }

    /// The menu's choice: pending now. False when that row has one already (nothing is sent again).
    pub fn start(&mut self, key: &str) -> bool {
        if self.0.contains_key(key) {
            return false;
        }
        self.0.insert(key.into(), Dismissal { confirmed: false, revision: None });
        true
    }

    /// The room's answer for a pending one: `Ok(revision)` confirms it at the server's `dismiss_revision`, `Err` drops
    /// it (the row comes back). A confirmed one stays as it is.
    pub fn answered(&mut self, key: &str, answer: Result<Option<i64>, ()>) {
        if self.0.get(key).is_none_or(|d| d.confirmed) {
            return;
        }
        match answer {
            Ok(revision) => {
                self.0.insert(key.into(), Dismissal { confirmed: true, revision });
            }
            Err(()) => {
                self.0.remove(key);
            }
        }
    }

    /// web `confirmFollowing`: an Inbox read's rows; a confirmed dismissal whose row came back with a newer
    /// `follow_revision` is dropped (the row shows again).
    pub fn following(&mut self, rows: &[InboxThread]) {
        for row in rows {
            let key = format!("{}/{}", row.book_id, row.thread);
            if self.0.get(&key).is_some_and(|d| d.confirmed && d.revision.is_some_and(|r| row.follow_revision.unwrap_or(0) > r)) {
                self.0.remove(&key);
            }
        }
    }
}

/// The Inbox not open yet (no id kept), in its own frame (panels.rs `home`: its sidebar, nothing beside it): opening,
/// no connection (the empty Inbox under the "Sem conexão" chip), or the server failed (web smartLandingView's
/// "Não deu para abrir o Inbox.", Tentar de novo).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Landing {
    Opening,
    Offline,
    Failed,
}

/// How `POST /api/smart-inbox` went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// 200 with the room's id.
    Room(String),
    /// No answer at all: no connection.
    Unreachable,
    /// The server answered something else (403, 404, 500…).
    Refused(u64),
}

/// What the Inbox shows after an answer (Pamela m7440, the old home gone): `cached` is the id kept from an earlier
/// answer, which always opens, whatever the server says now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum After {
    /// The Inbox room, fresh.
    Open(String),
    /// The kept Inbox room under the notice "Sem conexão · atualizado às HH:MM" with Tentar de novo.
    Stale(String),
    /// Never opened here and no connection: the empty Inbox under the same notice.
    Offline,
    /// Never opened here and the server failed: the empty Inbox with "Não deu para abrir o Inbox.", Tentar de novo.
    Failed,
}

pub fn after(cached: Option<&str>, answer: Answer) -> After {
    match (answer, cached) {
        (Answer::Room(id), _) => After::Open(id),
        (_, Some(id)) => After::Stale(id.to_string()),
        (Answer::Unreachable, None) => After::Offline,
        (Answer::Refused(_), None) => After::Failed,
    }
}

/// The notice over a kept or empty Inbox (the connection chip's words, snackbar.rs): when the account's copy was last
/// read (ms, local time), when there is one.
pub fn stale_label(at_ms: i64, en: bool) -> String {
    let off = crate::i18n::tr_in(en, "Sem conexão");
    let Some(t) = chrono::DateTime::from_timestamp_millis(at_ms).filter(|_| at_ms > 0) else {
        return off.to_string();
    };
    let hm = t.with_timezone(&chrono::Local).format("%H:%M").to_string();
    crate::i18n::trf_in(en, "Sem conexão · atualizado às {t}", &[("t", &hm)])
}

/// The rail cube's name and tooltip (web AppNavigation's RailButton `label`/`name`): "Inbox" where it opens the Inbox
/// room (a person session, or the room known), else the home's "Início" ("Home"). It said "Caixa de entrada" (m7359).
pub fn cube_name(smart: bool) -> &'static str {
    if smart { "Inbox" } else { crate::i18n::tr("Início") }
}

/// The Inbox's state in the app.
#[derive(Default)]
pub struct Smart {
    /// The Inbox's room, once the server named it (kept in the account's cache).
    pub id: Option<String>,
    /// A cube click waits for the server's answer to know where to go.
    pub want: bool,
    /// The Inbox not open yet (no id kept): opening, offline or failed, drawn in its frame (panels.rs `home`).
    pub landing: Option<Landing>,
    /// The kept Inbox shown while the server can't be read: the notice "Sem conexão · atualizado às HH:MM".
    pub stale: bool,
    /// The connection was down last frame: when it comes back, a stale or offline Inbox is asked for again.
    pub was_down: bool,
    /// `POST /api/smart-inbox` on its way.
    pub asking: bool,
    /// The sidebar's pill (version B, list_pills.rs): Pra você, DMs, Não lidas, Esperando você or Abertas.
    pub pill: InboxPill,
    /// The room of a thread opened from Todas: the list stays beside it (web `?inbox=1`) while it is open.
    pub beside: Option<String>,
    /// The last pill switch (seconds) and whether the list comes in from the right: it slides in, fading.
    pub switched: Option<(f64, bool)>,
    /// The row open beside the list and where it was drawn when it opened (`hold_open`).
    pub hold: Option<(String, usize)>,
    /// DMs has its own order, independent of Todas and its unread-first setting.
    pub dm_hold: Option<(String, usize)>,
    /// "Seus agents" open, on this tab.
    pub modal: Option<Tab>,
    /// "Ligar como" failed: "Não deu para ligar o agent."
    pub ligar_failed: bool,
    /// The home's Inbox read was asked for Todas (live.rs `In::Home`).
    pub told: bool,
    /// `DECO_SMART` ran.
    pub started: bool,
    /// Pra você's thread rows marked done from their menu ("room/thread"): out of the list, as the web's `markDone`.
    pub gone: HashSet<String>,
    /// Pra você's thread rows dismissed from their menu (web inbox.ts `dismissals`).
    pub dismissals: Dismissals,
    /// Your sends ("room/thread" → when, `sent_at`) and when they were made: drawn over the server's order for
    /// SENT_SECS (web personal.ts `activity`).
    pub sent: HashMap<String, (i64, std::time::Instant)>,
    /// The Inbox's page is on its way after the server's waits changed (`Ev::HomeInboxLoading`): Todas keeps `drawn`.
    pub holding: bool,
    /// Todas' rows in the order drawn last ("key" → place), for `hold_order`.
    pub drawn: HashMap<String, usize>,
}

impl Smart {
    /// The sidebar is the Inbox's (Pra você | DMs) with `room` open: in the Inbox room; once the Inbox is known, in a DM
    /// or group (`conversation`) and beside a thread opened from its list (`beside`); never over the home.
    pub fn sidebar_here(&self, room: Option<&str>, conversation: bool, home: bool) -> bool {
        room.is_some_and(is_id) || (self.id.is_some() && !home && room.is_some_and(|id| conversation || self.beside.as_deref() == Some(id)))
    }

    /// A room picked by itself (the rail, a list, the switcher, ⌘K; main.rs `open_room`): its own sidebar, its threads,
    /// the room open beside the list too. The web's rail link carries no `?inbox=1` and router.ts `keepListFlag` drops
    /// it, so the list goes. `smart_frame` only let it go when the open room changed: picking the room already beside
    /// the list kept the Inbox's sidebar over it.
    pub fn room_picked(&mut self) {
        self.beside = None;
    }

    /// Once a frame (`smart_frame`), with `room` open: a thread opened beside the list, then another room (a link, Back)
    /// takes the room's own sidebar back.
    pub fn frame(&mut self, room: Option<&str>) {
        if self.beside.is_some() && self.beside.as_deref() != room {
            self.beside = None;
        }
    }
}

/// A usage bar (web PaceMeter): a grey track, the used part in ink, a warning mark taller than the track where the
/// same pace each day would be by now.
fn meter(painter: &egui::Painter, r: Rect, value: f64, expected: Option<f64>, p: &Palette) {
    let track = Rect::from_center_size(r.center(), vec2(r.width(), 6.0));
    painter.rect_filled(track, radius::FULL, theme::mix(p.card, p.foreground, 0.1));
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

impl App {
    /// A thread row's bold in a list across rooms (`inbox::thread_bold`, the one rule, decocms/chat#1535): the open room
    /// is newer than the page, and its unread says whether you saw the newest line (web shared/state/facts.ts); else
    /// the page's `read_id`, raised by a read here (`thread_reads`) until the page catches up.
    pub(crate) fn thread_bold(&self, t: &InboxThread) -> bool {
        let red = thread_unread(&self.thread_counts, t);
        if let Some(room) = self.room.as_ref().filter(|r| r.room_id == t.book_id) {
            let unread = room.live.as_ref().is_some_and(|l| l.unread.contains(&t.thread));
            return crate::inbox::thread_bold(red, 1, i64::from(!unread), room.dismissed(&t.thread));
        }
        let read = t.read_point(&self.me).max(self.thread_reads.get(&format!("{}/{}", t.book_id, t.thread)).copied().unwrap_or(0));
        crate::inbox::thread_bold(red, t.last.as_ref().map_or(0, |l| l.id), read, false)
    }

    /// The Inbox is the open room.
    pub(crate) fn in_smart(&self) -> bool {
        self.room_id.as_deref().is_some_and(is_id)
    }

    /// The rail's cube: the Inbox room.
    pub(crate) fn cube_click(&mut self) {
        // out of your DMs: the DM or group you had open last, at its thread (Viktor, 2026-12-21; resume.rs)
        if let Some((room, thread)) = self.resume_convo() {
            self.smart.want = false;
            self.open_at(&room, &thread);
            // a thread gone or done there gives way to the DM's main (main.rs resume_frame)
            self.resumed = (thread != "main").then_some((room, thread));
            return;
        }
        self.home_route();
    }

    /// Every way "home" (the cube, Configurações → Início, a `/` link, the pages' "Início" buttons): the Inbox room,
    /// at once when its id is kept (whatever the server says next: `after`), else its frame with "Abrindo o Inbox…"
    /// while the server names it. No home under it for Back (Pamela m7168); no old home at all (m7440).
    pub(crate) fn home_route(&mut self) {
        self.settings.open = false;
        self.settings.archive.open = false;
        self.profile_page = None;
        match self.smart.id.clone() {
            Some(id) => {
                self.smart.landing = None;
                self.smart.want = false;
                self.open_smart(&id);
            }
            None => {
                self.go_home();
                self.smart.landing = Some(Landing::Opening);
                self.smart.want = true;
            }
        }
        self.smart_ask();
    }

    /// Off the home while the Inbox was opening: its answer takes nobody anywhere.
    pub(crate) fn drop_landing(&mut self) {
        if self.smart.landing.take().is_some() {
            self.smart.want = false;
        }
    }

    /// "Tentar de novo" under "Não deu para abrir o Inbox." or on the "Sem conexão" notice: the server asked again
    /// (and the live connection, when it is down).
    pub(crate) fn landing_retry(&mut self) {
        self.snack.reconnect(std::time::Instant::now());
        self.tx.send(Cmd::Reconnect).ok();
        self.tx.send(Cmd::Me).ok();
        self.landing_again();
    }

    /// The Inbox asked for again: its frame says "Abrindo o Inbox…" meanwhile, a kept one stays as it is.
    fn landing_again(&mut self) {
        if self.smart.landing.is_some() {
            self.smart.landing = Some(Landing::Opening);
            self.smart.want = true;
        }
        self.smart_ask();
    }

    /// The notice over the Inbox now (snackbar.rs draws it in the connection chip's place): the kept Inbox while the
    /// server can't be read, or the empty one offline.
    pub(crate) fn smart_notice(&self) -> Option<String> {
        let on_inbox = (self.nav.home && self.smart.landing == Some(Landing::Offline)) || (!self.nav.home && self.in_smart() && self.smart.stale);
        on_inbox.then(|| stale_label(self.copy_at, crate::i18n::english()))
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
        if !self.live {
            // no person session (a scripted run): nothing to ask, the empty Inbox
            if std::mem::take(&mut self.smart.want) && self.smart.landing.is_some() {
                self.smart.landing = Some(Landing::Offline);
            }
            return;
        }
        if self.smart.asking {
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
        // a landing left behind (another room opened meanwhile) goes nowhere
        let landing = self.smart.landing.take().is_some();
        let want = std::mem::take(&mut self.smart.want) && (!landing || self.nav.home);
        let answer = match &r {
            Ok(v) => match (v["status"].as_u64().unwrap_or(0), v["body"]["id"].as_str().filter(|id| is_id(id))) {
                (200, Some(id)) => Answer::Room(id.to_string()),
                (status, _) => {
                    eprintln!("POST /api/smart-inbox: {status}");
                    Answer::Refused(status)
                }
            },
            Err(e) => {
                eprintln!("POST /api/smart-inbox: {e}");
                Answer::Unreachable
            }
        };
        match after(self.smart.id.as_deref(), answer) {
            After::Open(id) => {
                self.smart.id = Some(id.clone());
                self.smart.stale = false;
                if want {
                    // the landing's frame was only a stand-in: it is not a place Back returns to (the room under it is)
                    if landing {
                        self.nav.home = false;
                    }
                    self.open_smart(&id);
                }
            }
            After::Stale(id) => {
                self.smart.stale = true;
                if want {
                    if landing {
                        self.nav.home = false;
                    }
                    self.open_smart(&id);
                }
            }
            // never opened here: the empty Inbox in its frame, offline or with why (only where the person waits on it)
            After::Offline if want => self.smart.landing = Some(Landing::Offline),
            After::Failed if want => self.smart.landing = Some(Landing::Failed),
            After::Offline | After::Failed => {}
        }
    }

    /// Once a frame (panels.rs inbox_frame): `DECO_SMART` on launch, and the home's Inbox read while Todas shows.
    pub(crate) fn smart_frame(&mut self) {
        self.smart.frame(self.room_id.as_deref());
        if !self.smart.started && self.live {
            if let Ok(v) = std::env::var("DECO_SMART") {
                self.smart.started = true;
                self.smart.pill = list_pills::inbox_pill(Some(v.as_str()));
                self.smart.modal = match v.as_str() {
                    "agents" => Some(Tab::Agents),
                    "usage" => Some(Tab::Usage),
                    _ => None,
                };
                self.cube_click();
            }
        }
        // the connection back: the Inbox kept (or empty) while it was down is asked for again
        let down = self.offline || self.unreachable;
        if std::mem::replace(&mut self.smart.was_down, down) && !down && (self.smart.stale || self.smart.landing == Some(Landing::Offline)) {
            self.landing_again();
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
        !self.nav.home && self.smart_sidebar_here() && self.smart.pill != InboxPill::Dms
    }

    /// The sidebar is the Inbox's (Pra você | DMs): in the Inbox, in a DM or group once the Inbox is known, and beside a
    /// thread opened from Todas.
    pub(crate) fn smart_sidebar_here(&self) -> bool {
        let room = self.room_id.as_deref();
        self.smart.sidebar_here(room, room.is_some_and(|id| self.is_conversation(id)), self.nav.home)
    }

    /// The sidebar's list part (web SmartSidebar, version B, decocms/chat#1564): the top bar (`list_top_bar`: the search,
    /// always open, then the + of a new DM), the pills Pra você, DMs, Não lidas N, Esperando você N and Abertas
    /// (list_pills.rs), then the list picked, sliding in from the side of the pill you went to. Words in the search put
    /// its results in the list's place: the open DM or group's (the Search pane), else the Inbox's.
    pub(crate) fn smart_nav(&mut self, ui: &mut egui::Ui, area: Rect, p: &Palette) {
        let head = Rect::from_min_max(area.min, pos2(area.right(), area.top() + 52.0));
        let current = self.room_id.clone();
        let convo = current.as_deref().is_some_and(|id| self.is_conversation(id));
        let was_searching = self.inbox_search;
        let bar = Rect::from_min_max(pos2(area.left() + 12.0, head.top()), pos2(area.right() - 12.0, head.bottom()));
        let label = if convo { tr("Buscar na conversa") } else { tr("Buscar no Inbox") };
        // "Inbox" on top with the rail's cube, in the Inbox's colour (place.rs); its outline is drawn over the card's
        let place = crate::place::Place { title: "Inbox", color: crate::place::color(None, true), icon: crate::place::Icon::Cube };
        if let Some(c) = place.color.filter(|_| !self.peeking) {
            self.place_edge = Some((Rect::from_min_max(area.min, pos2(area.right(), ui.max_rect().bottom())), c));
        }
        let (searching, plus, bar_end) = self.list_top_bar(ui, bar, label, Some(("smart_new_dm", tr("Nova mensagem"))), Some(&place), p);
        if plus.is_some_and(|r| r.clicked()) {
            self.nav.dialog = Some(crate::panels::Dialog::NewDm { query: String::new(), to: None, text: String::new(), picked: Default::default() });
        }
        self.hits.insert("new_dm".into(), self.hits.get("smart_new_dm").copied().unwrap_or(Rect::NOTHING));
        self.hits.insert("smart_search".into(), self.hits.get("room_search").copied().unwrap_or(Rect::NOTHING));
        if searching || was_searching {
            self.sidebar_search_sync(ui.ctx(), searching);
        }
        self.inbox_search = searching;
        let facts = self.pra_voce_facts();
        let mut top = bar_end + 8.0;
        if !searching {
            let row = Rect::from_min_max(pos2(area.left() + 12.0, top), pos2(area.right() - 12.0, top + crate::PILL_H));
            let counts = list_pills::counts(facts.values());
            let pills: Vec<crate::Pill> = list_pills::INBOX_PILLS
                .iter()
                .map(|pill| {
                    let (label, tip, count) = match pill {
                        InboxPill::All => ("Pra você", "Threads que esperam por você", None),
                        InboxPill::Dms => ("DMs", "Suas mensagens diretas e grupos", None),
                        InboxPill::Unread => ("Não lidas", "Só o que tem novidade para você", Some(counts.unread)),
                        InboxPill::Waiting => ("Esperando você", "Pedem algo a você", Some(counts.waiting)),
                        InboxPill::Open => ("Abertas", "Threads abertas, sem as DMs", None),
                    };
                    crate::Pill { key: pill.value(), label: tr(label), tip: tr(tip), count }
                })
                .collect();
            self.hits.insert("smart_tabs".into(), row);
            if let Some(i) = crate::list_pills(ui, row, &pills, self.smart.pill.value(), "smart", &mut self.hits, p) {
                let (from, to) = (list_pills::INBOX_PILLS.iter().position(|x| *x == self.smart.pill).unwrap_or(0), i);
                self.smart.pill = list_pills::INBOX_PILLS[i];
                let now = ui.input(|i| i.time);
                self.smart.switched = (!crate::ds::motion::reduce_motion()).then_some((now, to > from));
            }
            top = row.bottom() + 8.0;
        }
        // the search's words, case and accents ignored: on the DMs pill, and in a DM or group (whose messages the Search
        // pane beside it searches), they find the list's conversations by name in place (`groups::matches`)
        let query = if searching { crate::inbox::fold(self.inbox_query.trim()) } else { String::new() };
        let by_name = !query.is_empty() && (self.smart.pill == InboxPill::Dms || self.inbox_search_room().is_none());
        // "chat", the Inbox, pinned on top of every pill (while finding by name, only when its name is found)
        let pinned = if by_name && !crate::inbox::fold(crate::inbox_chat::NAME).contains(&query) {
            0.0
        } else {
            self.chat_pinned(ui, Rect::from_min_max(pos2(area.left(), top), area.max), p)
        };
        // one "chat" row (decocms/chat 88c30e5a): the pinned Inbox stands for your DM with @chat too, so the welcome's DM
        // row is not drawn under it (it was, and a new account saw two "chat" rows)
        let mut list = Rect::from_min_max(pos2(area.left(), top + pinned), area.max);
        // the pill switch: 0.75rem from the pill's side to its place in 200 ms, ease-out, fading in (web #12852)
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
        // searching the Inbox: its results in place of the list (web InboxList `searching`)
        if searching
            && !by_name
            && let Some(inbox) = self.inbox_search_room()
        {
            return self.inbox_search_results(&mut lui, list, &inbox, p);
        }
        if self.smart.pill == InboxPill::Dms {
            return self.dm_nav_in(&mut lui, list, current.as_deref(), false, &query, p);
        }
        self.conversas_list(&mut lui, list, list_pills::inbox_filter(self.smart.pill), &facts, &query, p);
    }

    /// Pra você's rows (`todas`) and their facts for the pills (web AppShell `smartCounts`, InboxNav `filter`): a
    /// thread is unread when bold or red, waits on you when it asks you, open (it is not done: `todas` has none); a DM
    /// or group is unread when bold or red, waits on you when red, never open. By row key.
    fn pra_voce_facts(&self) -> HashMap<String, list_pills::Facts> {
        let threads: Vec<InboxThread> = self.inbox.data.as_ref().and_then(|d| d.for_you.clone()).unwrap_or_default();
        let (dms, groups) = (inbox_dms(&self.dms, self.own_dm_ref.as_ref(), &self.me), self.groups.clone());
        let sent = self.smart.sent.iter().map(|(k, (at, _))| (k.clone(), *at)).collect();
        let current = self.room_id.as_deref();
        let mut rows = todas(&threads, &self.waits, crate::groups::conversations(&dms, &groups), &sent);
        rows.retain(|c| !self.smart.gone.contains(&c.key()) && !self.smart.dismissals.hides(&c.key()));
        rows.iter()
            .map(|c| {
                let at = c.at_sent(&sent);
                let f = match c {
                    Conv::Thread(t) => {
                        let ask = crate::inbox_ask::inbox_ask(self.waits.iter().filter(|w| w.book_id == t.book_id && w.thread == t.thread)).is_some();
                        list_pills::thread_facts(at, self.thread_bold(t), thread_unread(&self.thread_counts, t), ask, false)
                    }
                    Conv::Convo(cv) => {
                        let r = cv.room();
                        let here = current == Some(r.room_id.as_str());
                        let red = if r.unread.as_deref() == Some("human") { r.new_messages.max(1) as u64 } else { 0 };
                        list_pills::conversation_facts(at, red, crate::live::row_unread(r, here))
                    }
                };
                (c.key(), f)
            })
            .collect()
    }

    /// The sidebar bar's 🔍 (last button), with its scope's tooltip; a click or "/" opens the field over the bar.
    pub(crate) fn sidebar_search_button(&mut self, ui: &mut egui::Ui, search_r: Rect, convo: bool, p: &Palette) {
        let ptr = egui::CursorIcon::PointingHand;
        let tip = if convo { tr("Buscar na conversa (/)") } else { tr("Buscar no Inbox (/)") };
        let sr = ui.interact(search_r, egui::Id::new("smart_search_btn"), Sense::click()).on_hover_cursor(ptr);
        if sr.hovered() {
            ui.painter().rect_filled(search_r, radius::LG, p.sidebar_accent);
        }
        icons::paint(ui.painter(), Rect::from_center_size(search_r.center(), Vec2::splat(16.0)), Icon::Search, 16.0, if sr.hovered() { p.foreground } else { p.muted_fg });
        self.hits.insert("smart_search".into(), search_r);
        // "/" opens it too, as a room's (not while typing somewhere or under a dialog)
        let slash = !self.keys_elsewhere(ui.ctx()) && ui.input_mut(|i| {
            let at = i.events.iter().position(|e| matches!(e, egui::Event::Text(t) if t == "/"));
            at.map(|n| i.events.remove(n)).is_some()
        });
        if crate::ds::tooltip::DsTooltip::ds_tooltip(sr, tip).clicked() || slash {
            self.inbox_search = true;
            ui.memory_mut(|m| m.request_focus(egui::Id::from("search")));
        }
    }

    /// The open field over the sidebar's bar (`head`): its words search the open DM or group in the Search pane beside
    /// the chat, as a room's (convo_search.rs); anywhere else (the Inbox, a thread it opened) they search the Inbox
    /// room, with the results in the sidebar (`inbox_search_results`, web #1429). Closing it gives the column back.
    pub(crate) fn sidebar_search_open(&mut self, ui: &mut egui::Ui, area: Rect, head: Rect, p: &Palette) {
        let field = Rect::from_min_max(pos2(area.left() + 12.0, head.center().y - 16.0), pos2(area.right() - 12.0, head.center().y + 16.0));
        // open while it has words or the keyboard; Esc (or leaving it empty) gives the bar back
        let words = self.sidebar_search_field(ui, field, tr("Buscar na conversa"), p);
        self.inbox_search = words || ui.memory(|m| m.has_focus(egui::Id::from("search")));
        self.sidebar_search_sync(ui.ctx(), self.inbox_search);
    }

    /// The search's words go to its scope (web AppShell `smartSearchRoom`): the open DM or group's Search pane beside
    /// the chat (convo_search.rs), else the Inbox room's results in the sidebar (`inbox_search_results`, web #1429).
    /// No words: the column back.
    pub(crate) fn sidebar_search_sync(&mut self, ctx: &egui::Context, searching: bool) {
        let inbox = self.inbox_search_room();
        let pane = inbox.is_none();
        let room = inbox.or_else(|| self.room_id.clone()).unwrap_or_default();
        let f = self.csearch.of(&room);
        let next = if searching { crate::convo_search::Filter { text: self.inbox_query.clone(), person: f.person.clone() } } else { Default::default() };
        if next != f && !room.is_empty() {
            self.convo_search_set_in(&room, next, pane);
        }
        self.convo_search_frame(ctx);
    }

    /// The room the sidebar's 🔍 searches when it is the Inbox's (web AppShell `smartSearchRoom`): the Inbox room,
    /// even beside a thread of another room it opened; None in a DM or group (that conversation is searched).
    pub(crate) fn inbox_search_room(&self) -> Option<String> {
        let convo = self.room_id.as_deref().is_some_and(|id| self.is_conversation(id));
        if convo { None } else { self.smart.id.clone().or_else(|| self.room_id.clone().filter(|id| is_id(id))) }
    }

    /// You sent in (room, thread) (web composer/drafts.ts `onsent` → home/personal.ts `sent`): its Pra você row goes
    /// to the top at once, over the server's order for SENT_SECS.
    pub(crate) fn sent_to(&mut self, room: &str, thread: &str) {
        let threads = self.inbox.data.as_ref().and_then(|d| d.for_you.as_deref()).unwrap_or(&[]);
        let dms = inbox_dms(&self.dms, self.own_dm_ref.as_ref(), &self.me);
        let rows = threads.iter().map(|t| Conv::Thread(t).at()).chain(crate::groups::conversations(&dms, &self.groups).into_iter().map(|c| Conv::Convo(c).at()));
        let at = sent_at(crate::live_ui::now_ms(), rows, self.smart.sent.values().map(|s| s.0));
        // the thread's row, and its room's for the DM lists (web intents.ts `activity`: the room's `updated_at` too)
        self.smart.sent.insert(format!("{room}/{thread}"), (at, std::time::Instant::now()));
        self.smart.sent.insert(format!("dm:{room}"), (at, std::time::Instant::now()));
    }

    /// Your sends of the last SENT_SECS by row key, as `sent_at` made them (older ones dropped).
    pub(crate) fn sent_now(&mut self) -> HashMap<String, i64> {
        self.smart.sent.retain(|_, (_, made)| made.elapsed().as_secs() < SENT_SECS);
        self.smart.sent.iter().map(|(k, (at, _))| (k.clone(), *at)).collect()
    }

    /// Pra você's list (web InboxNav), through the pill's `filter` (Não lidas, Esperando você, Abertas; `facts` by row
    /// key, `pra_voce_facts`), newest first; the open row is never left out.
    /// `query` (folded; empty: no search) keeps the rows whose name has it: a thread by its title, a DM or group as
    /// `groups::matches`.
    fn conversas_list(&mut self, ui: &mut egui::Ui, list: Rect, filter: ListFilter, facts: &HashMap<String, list_pills::Facts>, query: &str, p: &Palette) {
        let mut lui = ui.new_child(egui::UiBuilder::new().id_salt("smart_conversas").max_rect(list));
        lui.set_clip_rect(list.intersect(ui.clip_rect()));
        let threads: Vec<InboxThread> = self.inbox.data.as_ref().and_then(|d| d.for_you.clone()).unwrap_or_default();
        let rooms = self.rooms.clone();
        let now = crate::live_ui::now_ms();
        let me = self.me.clone();
        let current = (self.room_id.clone(), self.view.clone());
        let mut open: Option<(String, String, String, usize)> = None;
        // a task of yours in review: the row opens at the agent's ask (inbox_ask.rs `open_at`)
        let mut open_msg: Option<i64> = None;
        let mut menu_pick: Option<(MenuPick, String, String, i64)> = None;
        let en = crate::i18n::english();
        let (dms, groups) = (inbox_dms(&self.dms, self.own_dm_ref.as_ref(), &me), self.groups.clone());
        let sent = self.sent_now();
        let mut rows = todas(&threads, &self.waits, crate::groups::conversations(&dms, &groups), &sent);
        rows.retain(|c| !self.smart.gone.contains(&c.key()) && !self.smart.dismissals.hides(&c.key()));
        // the row open beside the list keeps the place it was drawn at when it opened, however it opened, until
        // another opens (web threadInbox.ts openPlace / keepOpen): a new message in it would move it while you read it
        let open_key = match (&current.0, &current.1) {
            (Some(r), View::Epic(t)) => Some(format!("{r}/{t}")),
            (Some(r), _) => Some(format!("dm:{r}")),
            _ => None,
        };
        // the pill's filter, newest first (web arrangeList): the open row is never left out
        let mut rows = list_pills::arrange(rows, filter, |c| facts.get(&c.key()).copied().unwrap_or(list_pills::Facts { at: c.at_sent(&sent), ..Default::default() }), |c| open_key.as_deref() == Some(c.key().as_str()));
        // no row before the Inbox's first page (web ThreadInbox `loading`, decocms/chat#1516): the DMs alone would draw
        // rows that the page then moves; while a page is on its way, the order drawn last stays (`hold_order`)
        let loading = self.inbox.data.is_none() && self.inbox.error.is_none();
        if loading {
            rows.clear();
        }
        if self.smart.holding {
            hold_order(&mut rows, Conv::key, &self.smart.drawn);
        }
        self.smart.hold = open_place(self.smart.hold.take(), open_key.as_deref(), &self.smart.drawn);
        hold_open(&mut rows, Conv::key, self.smart.hold.as_ref());
        self.smart.drawn = rows.iter().enumerate().map(|(i, c)| (c.key(), i)).collect();
        // the search finds by name after the order is held, so the open row keeps its place for when the words go
        if !query.is_empty() {
            rows.retain(|c| match c {
                Conv::Thread(t) => crate::inbox::fold(&t.title).contains(query),
                Conv::Convo(cv) => crate::groups::matches(cv, query),
            });
        }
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
            if loading {
                crate::panels::loading_rows(ui, list.width(), p);
            } else if rows.is_empty() {
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.add_space(16.0);
                    let empty = if !query.is_empty() { "Nenhuma conversa com esse nome." } else { match filter {
                        ListFilter::Unread => "Nada novo agora.",
                        ListFilter::Waiting => "Nada esperando você agora.",
                        ListFilter::Open => "Nenhuma thread aberta.",
                        ListFilter::All => "Nada por aqui ainda.",
                    } };
                    ui.label(egui::RichText::new(tr(empty)).color(p.muted_fg));
                });
            }
            // a row whose place changed slides there (web InboxList's flipList, as the room's list: flip.rs)
            let (flip, origin, layer) = (egui::Id::new("smart_conversas_flip"), ui.min_rect().top(), ui.layer_id());
            crate::flip::Flip::begin(ui.ctx(), flip, "todas");
            for (i, c) in rows.iter().enumerate() {
                let dy = crate::flip::Flip::row(ui.ctx(), flip, &c.key(), ui.cursor().top() - origin);
                let mark = crate::flip::Flip::mark(ui.ctx(), layer);
                match c {
                    Conv::Thread(t) => {
                        let n = thread_unread(&self.thread_counts, t);
                        // web badge.ts stateBadge (decocms/chat#1545): an unread m<message> wait is the red @, in place
                        // of the number; else the number, at every level; at Nada nothing (mute.rs)
                        let level = self.notify.level(&t.book_id);
                        let mention = self.waits.iter().any(|w| w.book_id == t.book_id && w.thread == t.thread && w.r#ref.starts_with('m'));
                        let signal = crate::state_badge(mention, n, level);
                        let last = t.last.as_ref();
                        let (face, who) = thread_speaker(t, &me);
                        let text = last.map(|l| l.text.as_str()).unwrap_or("");
                        let title = if t.title.is_empty() { tr("Thread sem título") } else { t.title.as_str() };
                        // web ThreadInbox: a row that waits on you says why in the preview's place (the draft and the
                        // last message after it), its request and next action in the tooltip; no priority pill
                        let ask = crate::inbox_ask::inbox_ask(self.waits.iter().filter(|w| w.book_id == t.book_id && w.thread == t.thread));
                        let reason = ask.as_ref().map(|a| LastWho::Reason(crate::inbox_ask::view(a, en).0));
                        let it = Item {
                            title,
                            time: Some(crate::inbox::since(c.at_sent(&sent) as f64, now as f64)),
                            strong: self.thread_bold(t),
                            muted: false,
                            done: false,
                            preview: Some(match (&reason, &drafts[i]) {
                                (Some(r), _) => (Some(r), ""),
                                (None, Some(d)) => (Some(&draft_who), d.as_str()),
                                (None, None) => (who.as_ref(), text),
                            }),
                            signal,
                            count: crate::Count::None,
                            selected: current.0.as_deref() == Some(t.book_id.as_str()) && current.1 == View::Epic(t.thread.clone()),
                            action: false,
                            quiet: false,
                        };
                        let icon = rooms.iter().find(|r| r.room_id == t.book_id).and_then(|r| r.icon);
                        let (book, room_title) = (t.book_id.clone(), t.room.clone());
                        let resp = crate::inbox_item_at(
                            ui,
                            &it,
                            &room_title,
                            |painter, rect| {
                                match face {
                                    Speaker::Agent(via) => crate::agents::logo(painter, rect, via, false, p),
                                    Speaker::Person(email) => { crate::avatar::paint(painter.ctx(), painter, rect, email); }
                                }
                                // the room's icon in the face's corner (the web's composite avatar)
                                let small = Rect::from_center_size(rect.right_bottom() - vec2(3.0, 3.0), Vec2::splat(16.0));
                                painter.rect_filled(small.expand(2.0), radius::SM, p.sidebar);
                                crate::avatar::paint_room(painter.ctx(), painter, small, &room_title, 4.0, icon.map(|v| (book.as_str(), v)));
                            },
                            p,
                        );
                        let resp = match &ask {
                            Some(a) => resp.on_hover_text(crate::inbox_ask::tip(title, a, en)),
                            None => resp,
                        };
                        self.hits.insert(format!("smart_row_{i}"), resp.rect);
                        if resp.clicked() {
                            // the one open rule (web #1502 inboxTarget, no `#m`): its read point under the unread
                            // line, else the end, not the asking message; a task of yours in review at the agent's
                            // ask, lit (web inboxTarget's messageId, decocms/chat#1660)
                            open = Some((t.book_id.clone(), t.thread.clone(), c.key(), i));
                            open_msg = crate::inbox_ask::open_at(ask.as_ref());
                        }
                        // a right click: the thread's menu (web ThreadInbox `openMenu` → ThreadMenu): Copiar link da
                        // thread, Não tenho interesse, Marcar como feita
                        let seen = crate::inbox_ask::dismiss_seen(ask.as_ref(), drafts[i].is_some(), last.map(|l| l.id));
                        // Shift+F10 on the focused row, or on the open one (web roomMenuTrigger): the same menu, under it
                        let selected = it.selected;
                        crate::ds::menu::ContextMenu::new(&resp).kind(crate::ds::menu::Kind::Dropdown).width(crate::thread_menu::WIDTH).keys(selected).show(|m| {
                            use crate::ds::menu::Item as MItem;
                            // the open row's done: ⌘⇧E does it (Gui, msg 8844)
                            let done = MItem::new(tr("Marcar como feita")).icon(Icon::CircleCheck);
                            let done = if selected { done.shortcut(crate::thread_menu::done_keys()) } else { done };
                            let picks = [
                                (MenuPick::Link, MItem::new(tr("Copiar link da thread")).icon(Icon::Link), "inbox_menu_link"),
                                (MenuPick::Dismiss, MItem::new(tr("Não tenho interesse")).icon(Icon::BellOff), "inbox_menu_dismiss"),
                                (MenuPick::Done, done, "inbox_menu_status"),
                            ];
                            for (pick, item, hit) in picks {
                                let r = m.item(item);
                                self.hits.insert(hit.into(), r.rect);
                                if r.clicked() {
                                    menu_pick = Some((pick, t.book_id.clone(), t.thread.clone(), seen));
                                }
                            }
                        });
                    }
                    Conv::Convo(cv) => {
                        // the DM list's row (DmNav): the face with its presence dot, or a group's two faces
                        let r = cv.room();
                        let here = current.0.as_deref() == Some(r.room_id.as_str());
                        // no dot without a number (#243): unread with no count is only bold
                        let (signal, strong) = if here { (Signal::None, false) } else { crate::news_signal(r) };
                        // bold is the row's unread, as the DM list's (crate::live::row_unread, decocms/chat#1517)
                        let strong = strong || crate::live::row_unread(r, here);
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
                crate::flip::Flip::shift(ui.ctx(), layer, mark, dy);
            }
        });
        if let Some((room, thread, key, at)) = open {
            // it opens beside the list (web `?inbox=1`): the sidebar stays the Inbox's while it is open
            self.smart.beside = (thread != "main").then(|| room.clone());
            self.smart.hold = Some((key, at));
            self.open_room_at(&room, &thread);
            // then to the ask once its list is there (jump.rs), as a search hit beside the list (convo_search.rs)
            if let Some(id) = open_msg {
                self.jump = Some(crate::jump::Jump::new(id, Some(thread).filter(|t| t != "main")).in_room(Some(room)));
            }
        }
        if let Some((pick, room, thread, seen)) = menu_pick {
            self.inbox_menu(pick, &room, &thread, seen);
        }
    }

    /// An item of a Pra você row's menu (web ThreadInbox's ThreadMenu): the link on the clipboard; the thread's
    /// notifications dismissed in its room (`epic.dismiss`, as the room's own menu) and the row out at once; or the
    /// thread done (`POST /api/books/:id/threads/:epic/done`, web InboxNav `markDone`).
    fn inbox_menu(&mut self, pick: MenuPick, room: &str, thread: &str, seen: i64) {
        match pick {
            MenuPick::Link => self.copy_thread_link(room, thread),
            MenuPick::Dismiss => self.dismiss_thread(room, thread, seen),
            MenuPick::Done => {
                let path = format!("/api/books/{}/threads/{}/done", crate::person::url_encode(room), crate::person::url_encode(thread));
                let back = json!({"room": room, "thread": thread});
                self.person_write("inbox_thread_done", format!("{room} {thread}"), move |pe| {
                    pe.api_post(&path, json!({}))?;
                    Ok(back)
                });
            }
        }
    }

    /// "Não tenho interesse" from any menu (Pra você's, the room's row, the open thread's title; web state/threads.ts
    /// `dismissThread`, decocms/chat#1534): the thread leaves every list and number at once, pending until the room
    /// answers (`inbox_dismiss_answered`); one at a time per thread, as the web's.
    pub(crate) fn dismiss_thread(&mut self, room: &str, thread: &str, seen: i64) {
        if self.smart.dismissals.start(&format!("{room}/{thread}")) {
            self.thread_cmd(room, crate::thread_actions::dismiss(thread, seen));
            self.recount();
        }
    }

    /// `thread.dismiss` answered (web inbox.ts `dismiss`): done, the row's dismissal is confirmed at the server's
    /// `dismiss_revision` and the rows read so far are checked against it (`confirmFollowing`); not done, the row comes
    /// back at once. What the notice says is thread_actions.rs `answered`'s.
    pub(crate) fn inbox_dismiss_answered(&mut self, room: &str, thread: &str, ok: Result<Option<i64>, ()>) {
        let done = ok.is_ok();
        self.smart.dismissals.answered(&format!("{room}/{thread}"), ok);
        self.recount();
        if done && let Some(rows) = self.inbox.data.as_ref().and_then(|d| d.for_you.as_ref()) {
            self.smart.dismissals.following(rows);
        }
    }

    /// The row `key` ("room/thread") open beside the list was marked done and left it: the row under it opens in its
    /// place, else the one above, else the Inbox's chat (Gui, thread 000df478: done moves on, as in a room's list).
    pub(crate) fn smart_after_done(&mut self, key: &str) {
        let mut drawn: Vec<(&String, usize)> = self.smart.drawn.iter().map(|(k, i)| (k, *i)).collect();
        drawn.sort_by_key(|d| d.1);
        let rows: Vec<&str> = drawn.iter().map(|d| d.0.as_str()).collect();
        let here = |k: &str| !self.smart.gone.contains(k) && !self.smart.dismissals.hides(k);
        match next_in_place(&rows, key, here) {
            Some(Some((next, place))) => {
                let (room, thread) = match next.strip_prefix("dm:") {
                    Some(room) => (room.to_string(), "main".to_string()),
                    None => next.split_once('/').map(|(r, t)| (r.to_string(), t.to_string())).unwrap_or_default(),
                };
                self.smart.beside = (thread != "main").then(|| room.clone());
                self.smart.hold = Some((next.to_string(), place));
                self.open_room_at(&room, &thread);
            }
            Some(None) | None => {
                if let Some(id) = self.smart.id.clone() {
                    self.open_smart(&id);
                }
            }
        }
    }

    /// "Marcar como feita" answered: done, the row leaves the list and the thread open beside it closes with it (the
    /// Inbox again, web `navigate("/?inbox")`); else the web's words to try again.
    pub(crate) fn inbox_done_answered(&mut self, r: Result<Value, String>) {
        self.nav.busy = false;
        match r {
            Ok(v) => {
                let (room, thread) = (v["room"].as_str().unwrap_or(""), v["thread"].as_str().unwrap_or(""));
                self.smart.gone.insert(format!("{room}/{thread}"));
                self.recount();
                let open_here = self.room_id.as_deref() == Some(room) && self.view == View::Epic(thread.to_string());
                if open_here && self.smart.beside.as_deref() == Some(room) {
                    self.smart_after_done(&format!("{room}/{thread}"));
                }
                self.say(tr("Thread marcada como feita"));
            }
            Err(e) => {
                eprintln!("POST threads/done: {e}");
                self.say(tr("Não deu para marcar como feita."));
            }
        }
    }

    /// The doc "Hoje"'s top (approved mock v5, item 5): "Uso da semana"; the doc your agent keeps follows. No "Precisa
    /// de você" and no agent hint here (decocms/chat#1355, Pamela "Tira os repetidos"): chat's summary in the chat has
    /// what needs you (brief.rs) and needs no agent; the "Seu agent" box at the sidebar's foot connects one.
    pub(crate) fn smart_today(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let w = ui.available_width();
        let data = self.room_id.as_ref().and_then(|r| self.nav.agents.as_ref().filter(|(x, _)| x == r)).map(|(_, v)| v.clone());
        let en = crate::i18n::english();
        let now = crate::live_ui::now_ms();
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
                        // today's list of your agents in a room (as in Equipe): logo, state, switch, remove, Adicionar agent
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
                            ui.label(egui::RichText::new(tr("Não deu para ligar o agent.")).color(p.destructive));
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
        // "Adicionar agent" opened the wizard: it takes the window
        if shown.close || self.picker.wizard.is_some() {
            self.smart.modal = None;
            self.smart.ligar_failed = false;
        } else {
            self.smart.modal = Some(tab_now);
        }
    }
}

#[cfg(test)]
mod dismissal_tests {
    use super::*;

    fn row(follow: Option<i64>) -> InboxThread {
        InboxThread { book_id: "r1".into(), thread: "e1".into(), follow_revision: follow, ..Default::default() }
    }

    #[test]
    fn a_dismissal_is_the_webs() {
        let mut d = Dismissals::default();
        assert!(d.start("r1/e1") && d.hides("r1/e1"), "pending: out at once");
        assert!(!d.start("r1/e1"), "one at a time");
        d.following(&[row(Some(9))]);
        assert!(d.hides("r1/e1"), "a pending one waits for its answer");
        d.answered("r1/e1", Ok(Some(5)));
        d.following(&[row(Some(5))]);
        assert!(d.hides("r1/e1"), "not newer than the dismissal");
        d.following(&[row(Some(6))]);
        assert!(!d.hides("r1/e1"), "followed again after it: back");
        // a failure lets the row back at once; a confirmed one ignores a late answer
        assert!(d.start("r1/e1"));
        d.answered("r1/e1", Err(()));
        assert!(!d.hides("r1/e1"));
        assert!(d.start("r1/e1"));
        d.answered("r1/e1", Ok(None));
        d.answered("r1/e1", Err(()));
        d.following(&[row(Some(100))]);
        assert!(d.hides("r1/e1"), "no revision from the server: hidden for the session, as the web's");
    }
}

#[cfg(test)]
mod hold_tests {
    use super::*;

    #[test]
    fn a_page_on_its_way_keeps_the_order_drawn() {
        // decocms/chat#1516: /api/me moved 5 up (unread now); its page is on its way, so 1..4 and 5 keep their places;
        // a row that was not drawn (6) goes where it sorts
        let drawn: HashMap<String, usize> = ["1", "2", "3", "4", "5"].iter().enumerate().map(|(i, k)| (k.to_string(), i)).collect();
        let mut rows = vec!["5", "6", "1", "2", "3", "4"];
        hold_order(&mut rows, |r| r.to_string(), &drawn);
        assert_eq!(rows, ["1", "6", "2", "3", "4", "5"]);
        // nothing drawn: the sorted order
        let mut rows = vec!["5", "6"];
        hold_order(&mut rows, |r| r.to_string(), &HashMap::new());
        assert_eq!(rows, ["5", "6"]);
    }

    /// Gui, thread 000df478 and msg 8844: a thread open beside the list archived (⌘⇧E, Marcar como feita) leaves the
    /// list and the next thread under it opens in its place (a DM between is skipped: it has no done); the last one:
    /// the thread above; no thread left: none.
    #[test]
    fn archive_removes_the_open_row_and_opens_the_next_in_its_place() {
        let drawn = ["r/a", "r/b", "dm:x", "r/d", "r/main"];
        let gone = |g: &'static [&'static str]| move |k: &str| !g.contains(&k);
        let next = next_in_place(&drawn, "r/b", gone(&["r/b"]));
        assert_eq!(next, Some(Some(("r/d", 2))));
        // the list drawn next frame: b out, d held where it is drawn under x
        let mut rows: Vec<&str> = drawn.into_iter().filter(|k| *k != "r/b").collect();
        hold_open(&mut rows, |r| r.to_string(), Some(&("r/d".to_string(), 2)));
        assert_eq!(rows, ["r/a", "dm:x", "r/d", "r/main"]);
        // a row already archived is skipped; the last thread archived: the one above
        assert_eq!(next_in_place(&drawn, "r/a", gone(&["r/a", "r/b"])), Some(Some(("r/d", 1))));
        assert_eq!(next_in_place(&drawn, "r/d", gone(&["r/d"])), Some(Some(("r/b", 1))));
        assert_eq!(next_in_place(&["r/a", "dm:x"], "r/a", gone(&["r/a"])), Some(None));
        assert_eq!(next_in_place(&drawn, "r/z", gone(&[])), None);
    }

    /// Gui, msg 8844: ⌘⇧E three times in a row beside the Inbox, one done after another, each the open thread: the
    /// list as each frame draws it (the done ones out), the next thread opens each time and the DM stays.
    #[test]
    fn cmd_shift_e_three_times_in_a_row() {
        let drawn = ["dm:voce", "r1/e1", "dm:duda", "r2/e2", "r3/e3", "r2/e4"];
        let mut gone: Vec<&str> = vec![];
        let mut open = "r1/e1";
        let mut opened = vec![];
        for _ in 0..3 {
            gone.push(open);
            let rows: Vec<&str> = drawn.iter().copied().filter(|k| !gone.contains(k) || *k == open).collect();
            let (next, place) = next_in_place(&rows, open, |k| !gone.contains(&k)).unwrap().unwrap();
            let mut shown: Vec<&str> = rows.iter().copied().filter(|k| !gone.contains(k)).collect();
            hold_open(&mut shown, |r| r.to_string(), Some(&(next.to_string(), place)));
            assert_eq!(shown.iter().position(|k| *k == next), Some(place));
            opened.push(next);
            open = next;
        }
        assert_eq!(opened, ["r2/e2", "r3/e3", "r2/e4"]);
    }
}

#[cfg(test)]
mod sent_tests {
    use super::*;

    fn row(thread: &str, ts: f64) -> InboxThread {
        InboxThread { book_id: "r1".into(), thread: thread.into(), ts, ..Default::default() }
    }

    #[test]
    fn the_pill_is_kept_as_the_webs() {
        // web AppShell `inboxPill(localStorage.getItem(SMART_SIDEBAR_KEY))`: "dms" and the other pills come back, anything
        // else is Pra você
        use crate::list_pills::{INBOX_PILLS, InboxPill, inbox_pill};
        assert_eq!(inbox_pill(None), InboxPill::All);
        assert_eq!(inbox_pill(Some("todas")), InboxPill::All);
        assert_eq!(inbox_pill(Some("dms")), InboxPill::Dms);
        for pill in INBOX_PILLS {
            assert_eq!(inbox_pill(Some(pill.value())), pill);
        }
    }

    #[test]
    fn a_send_is_newer_than_every_row_and_send() {
        // personal.ts bump: past the rows and the other sends even with this clock behind the server's
        assert_eq!(sent_at(1_000, [5_000, 2_000], [7_000]), 7_001);
        assert_eq!(sent_at(9_000, [5_000], []), 9_000);
    }

    #[test]
    fn a_send_puts_its_dm_on_top_of_the_dm_list() {
        let dm = |id: &str, at: &str| RoomRef { room_id: id.into(), last_activity: at.into(), ..Default::default() };
        let talked = vec![(dm("a", "300"), "a@x".to_string()), (dm("b", "200"), "b@x".to_string()), (dm("c", "100"), "c@x".to_string())];
        let ids = |v: Vec<crate::groups::Convo>| v.iter().map(|c| c.room().room_id.clone()).collect::<Vec<_>>();
        let none = HashMap::new();
        assert_eq!(ids(by_sent(crate::groups::conversations(&talked, &[]), &none)), ["a", "b", "c"]);
        let at = sent_at(0, crate::groups::conversations(&talked, &[]).into_iter().map(|c| Conv::Convo(c).at()), []);
        let sent = HashMap::from([("dm:c".to_string(), at)]);
        assert_eq!(ids(by_sent(crate::groups::conversations(&talked, &[]), &sent)), ["c", "a", "b"]);
    }

    #[test]
    fn todas_draws_the_send_over_the_servers_time() {
        let threads = [row("a", 3_000.0), row("b", 2_000.0), row("c", 1_000.0)];
        let keys = |sent: &HashMap<String, i64>| todas(&threads, &[], vec![], sent).iter().map(Conv::key).collect::<Vec<_>>();
        assert_eq!(keys(&HashMap::new()), ["r1/a", "r1/b", "r1/c"]);
        let sent = HashMap::from([("r1/c".to_string(), sent_at(0, threads.iter().map(|t| Conv::Thread(t).at()), []))]);
        assert_eq!(keys(&sent), ["r1/c", "r1/a", "r1/b"]);
        // max only: a read with a newer time keeps it
        let late = HashMap::from([("r1/a".to_string(), 1)]);
        assert_eq!(keys(&late), ["r1/a", "r1/b", "r1/c"]);
    }
}

#[cfg(test)]
mod landing_tests {
    use super::*;

    #[test]
    fn a_kept_inbox_always_opens_whatever_the_server_says() {
        let kept = Some("si0123456789abcdef0123");
        assert_eq!(after(kept, Answer::Unreachable), After::Stale("si0123456789abcdef0123".into()));
        assert_eq!(after(kept, Answer::Refused(403)), After::Stale("si0123456789abcdef0123".into()));
        assert_eq!(after(kept, Answer::Refused(404)), After::Stale("si0123456789abcdef0123".into()));
        assert_eq!(after(kept, Answer::Refused(500)), After::Stale("si0123456789abcdef0123".into()));
        assert_eq!(after(kept, Answer::Room("si1".into())), After::Open("si1".into()));
    }

    #[test]
    fn with_nothing_kept_offline_is_the_empty_inbox_and_a_server_error_says_why() {
        assert_eq!(after(None, Answer::Room("si1".into())), After::Open("si1".into()));
        assert_eq!(after(None, Answer::Unreachable), After::Offline);
        assert_eq!(after(None, Answer::Refused(403)), After::Failed);
        assert_eq!(after(None, Answer::Refused(500)), After::Failed);
    }

    #[test]
    fn the_notice_says_when_the_inbox_was_last_read() {
        assert_eq!(stale_label(0, false), "Sem conexão");
        assert_eq!(stale_label(0, true), "No connection");
        let at = chrono::Local.with_ymd_and_hms(2026, 12, 23, 14, 32, 0).unwrap().timestamp_millis();
        assert_eq!(stale_label(at, false), "Sem conexão · atualizado às 14:32");
        assert_eq!(stale_label(at, true), "Offline · updated at 14:32");
    }

    #[test]
    fn the_cube_is_named_inbox_as_on_the_web() {
        assert_eq!(cube_name(true), "Inbox");
        assert_eq!(crate::i18n::tr_in(false, "Início"), "Início");
        assert_eq!(crate::i18n::tr_in(true, "Início"), "Home");
    }

    /// Every way "home" opens the Inbox room through `home_route`; only its fallbacks here draw the old home
    /// (`go_home`). Configurações → Início called `go_home` and opened the old Caixa de entrada (Pamela m7168).
    #[test]
    fn only_home_route_opens_the_inbox_frame() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut callers = vec![];
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|e| e != "rs") || path.file_name().is_some_and(|n| n == "smart_inbox.rs") {
                continue;
            }
            let src = std::fs::read_to_string(&path).unwrap();
            for (i, line) in src.lines().enumerate() {
                if line.contains("go_home(") && !line.contains("fn go_home(") {
                    callers.push(format!("{}:{}", path.file_name().unwrap().to_string_lossy(), i + 1));
                }
            }
        }
        assert!(callers.is_empty(), "go_home called outside smart_inbox.rs (home is home_route, the Inbox): {callers:?}");
    }
}

#[cfg(test)]
mod pick_tests {
    use super::*;

    const INBOX: &str = "si0123456789abcdef0123";

    /// The sidebar with `room` open (a room, not a DM or group), as `smart_sidebar_here` reads it.
    fn inbox_sidebar(s: &Smart, room: &str) -> bool {
        s.sidebar_here(Some(room), false, false)
    }

    /// A thread opened from the Inbox's list, as its rows do (`smart_nav`, brief.rs, triage_focus.rs…): beside the list.
    fn open_beside(s: &mut Smart, room: &str) {
        s.beside = Some(room.into());
        s.frame(Some(room));
    }

    /// A room picked on the rail or in a list (main.rs `open_room`), then the next frame.
    fn pick(s: &mut Smart, room: &str) {
        s.room_picked();
        s.frame(Some(room));
    }

    /// Dex, Dec 29 2026: a room picked on the rail, then picked again, kept the Inbox in the sidebar. It was the room a
    /// thread had been opened in from the Inbox's list; `smart_frame` only dropped the list when the room changed.
    #[test]
    fn a_room_picked_shows_its_threads_not_the_inbox() {
        let mut s = Smart { id: Some(INBOX.into()), ..Default::default() };
        assert!(inbox_sidebar(&s, INBOX), "the Inbox room: its own sidebar is the Inbox's");
        open_beside(&mut s, "r1");
        assert!(inbox_sidebar(&s, "r1"), "a thread opened from the list stays beside it (web ?inbox=1)");
        pick(&mut s, "r1");
        assert!(!inbox_sidebar(&s, "r1"), "the room beside the list picked on the rail: its threads");
        pick(&mut s, "r1");
        assert!(!inbox_sidebar(&s, "r1"), "picked again: still its threads");
        // another room picked from beside the list (this one already worked)
        open_beside(&mut s, "r2");
        pick(&mut s, "r3");
        assert!(!inbox_sidebar(&s, "r3") && !inbox_sidebar(&s, "r2"));
        // a DM or a group keeps the Inbox's sidebar, and so does the Inbox room picked
        pick(&mut s, "dm0123456789abcdef0123");
        assert!(s.sidebar_here(Some("dm0123456789abcdef0123"), true, false));
        pick(&mut s, INBOX);
        assert!(inbox_sidebar(&s, INBOX));
        // over the home, no room's sidebar is the Inbox's
        open_beside(&mut s, "r1");
        assert!(!s.sidebar_here(Some("r1"), false, true));
    }

    /// Every pick of a room by itself goes through `open_room`, and it lets the list go: no App in a test, so its body
    /// is read (as `only_home_route_opens_the_inbox_frame` reads the callers of go_home).
    #[test]
    fn open_room_lets_the_list_go() {
        let src = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/main.rs")).unwrap();
        let start = src.find("    fn open_room(&mut self, id: &str) {").expect("main.rs open_room");
        let body = &src[start..start + src[start..].find("\n    }\n").expect("its end")];
        assert!(body.contains("self.smart.room_picked();"), "open_room must call smart.room_picked (the room's own sidebar)");
    }
}
