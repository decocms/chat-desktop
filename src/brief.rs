//! chat's summary of the day in the smart Inbox (decocms/chat#1355: shared/inboxBrief.ts, web/features/smart-inbox/
//! SmartBrief.svelte and brief.ts). When you open your Inbox the server posts it there as chat (author "ai", shown as
//! @vibe here), once a day, and edits the same message when its data changes. The message carries a plain native card
//! (one link per row) for clients that don't know it, and the summary itself in the card's state (`inbox_brief`): this
//! module reads that state and draws it as the web does, in place of the card and the message's text.
//!
//! - The greeting with the counts ("Bom dia, Ana. **4 precisam de você**, 2 parecem concluídas e 1 está parada.").
//! - "Precisa de você": one row per conversation (room icon, title, "decidir · há 6 min"); a click opens the thread.
//! - "Parecem concluídas", one row per thread (decocms/chat#1379, mock chat-inbox-v3): the room's icon, the title, why it
//!   looks done. A click (or Enter) opens the thread; on hover or focus ✓ ("Concluir") and × ("Não fechar"). A row
//!   handled there becomes "Concluída · Desfazer" (or "Mantida aberta · Desfazer") in its place for 5 s. "Concluir
//!   todas (N)" stays as a second button. Keys: J/K move the focus over the rows, E concludes, M keeps open, Enter
//!   opens; a quiet hint line under the box says so.
//! - Each stuck thread ("X · parada há 3 d", whom you wait on and your last line) with "Lembrar {nome}": it shows the
//!   line it would send ("@bia consegue dar uma olhada aqui?") and sends it only after "Enviar".
//! - "Triar agora" (T): one row at a time ("3 de 5"), E concluir, S adiar até amanhã, R responder, J próxima, Esc sair;
//!   what looks done is in it too (after what needs you, before what is stuck) with E concluir, M manter aberta, Enter
//!   abrir.
//!   Each row that leaves folds into a one-line receipt; the end is one muted line ("Fim da triagem · …").
//! - Concluir and Adiar wait 5 s with "Desfazer" before they reach the server; a newer action, or leaving, sends the
//!   waiting one at once. A failure puts the rows back with "Não deu para atualizar as threads." ("Não deu para
//!   lembrar." for a reminder).
//!
//! The routes are the web's (no new endpoint): Concluir = `POST /api/books/<id>/threads/<epic>/done` for each thread
//! (404: done already) and `POST /api/waits/resolve-many` for its waits; Adiar = `POST /api/smart-inbox/snooze
//! {book_id, thread, until}` (tomorrow 9:00 here); Não fechar / Manter aberta = `POST /api/smart-inbox/keep {book_id,
//! thread}` (decocms/chat#1379: not offered as done again until a newer line); Lembrar = the room command `msg` in that
//! thread, as the person.
//!
//! The text is in this module's own table (`COPY`, as the web's inboxBrief.ts `T`), not in i18n.rs: the count phrases
//! ("{n} precisam de você") are also keys of the asks' foot line in another open PR (#232), and one key twice in
//! i18n.rs' table fails its test once both land.
//!
//! The pure parts (`of`, `groups`, `triage_rows`, `View`'s transitions, `headline`, `end_line`, the receipts) are
//! unit-tested below. `DECO_BRIEF=triage|triage-top|triage-done|end|remind|done|gap` opens the newest summary in that state (screenshots:
//! scripts/screenshots.sh `brief*`).

use crate::App;
use crate::ds::button::{Button, Size, Variant};
use crate::ds::radius;
use crate::icons::{self, Icon};
use crate::theme::{self, Palette};
use chrono::{TimeZone, Timelike};
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, Vec2, pos2, vec2};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

/// The key of the summary in its message's card state (inboxBrief.ts BRIEF_STATE_KEY).
pub const STATE_KEY: &str = "inbox_brief";
/// "Precisa de você" shows five rows; the others open with "+N mais".
pub const SHOWN: usize = 5;
/// Concluir and Adiar wait this long with "Desfazer" before they go to the server.
pub const UNDO: Duration = Duration::from_secs(5);
/// The widest the summary gets (web max-w-[40rem]).
const MAX_W: f32 = 640.0;

// ---- the summary, as the server keeps it ----

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verb {
    Decide,
    Approve,
    Review,
    Reply,
}

/// What says a thread is done: an agent's delivery, all its tasks done, or its last line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Proof {
    Delivered,
    Tasks,
    Said,
}

/// A JSON number of ms (Date.now()), whole or not.
fn ms<'de, D: serde::Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
    Ok(f64::deserialize(d)? as i64)
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Need {
    pub key: String,
    pub book: String,
    pub room: String,
    pub thread: String,
    pub title: String,
    #[serde(deserialize_with = "ms")]
    pub since: i64,
    pub verb: Verb,
    #[serde(default)]
    pub who: Option<String>,
    #[serde(default)]
    pub line: Option<String>,
    /// The waits it clears when you conclude it.
    #[serde(default)]
    pub refs: Vec<String>,
    #[serde(default)]
    pub msg: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Done {
    pub key: String,
    pub book: String,
    pub room: String,
    pub thread: String,
    pub title: String,
    #[serde(deserialize_with = "ms")]
    pub since: i64,
    pub proof: Proof,
    #[serde(default)]
    pub quote: Option<String>,
}

/// The person a stuck thread waits on.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Who {
    pub email: String,
    pub name: String,
    #[serde(default)]
    pub handle: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Stuck {
    pub key: String,
    pub book: String,
    pub room: String,
    pub thread: String,
    pub title: String,
    #[serde(deserialize_with = "ms")]
    pub since: i64,
    #[serde(default)]
    pub who: Option<Who>,
    /// Your last line there.
    #[serde(default)]
    pub line: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Total {
    pub needs: usize,
    pub done: usize,
    pub stuck: usize,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Brief {
    pub day: String,
    #[serde(deserialize_with = "ms")]
    pub at: i64,
    /// The owner's first name, for the greeting.
    #[serde(default)]
    pub name: Option<String>,
    pub needs: Vec<Need>,
    pub done: Vec<Done>,
    pub stuck: Vec<Stuck>,
    /// How many there are in all (the lists are capped).
    pub total: Total,
}

/// The summary of a message's card (inboxBrief.ts briefOf), or None: not a summary.
pub fn of(card: &Value) -> Option<Brief> {
    let parsed;
    let card = match card {
        Value::String(s) if s.contains(STATE_KEY) => {
            parsed = serde_json::from_str::<Value>(s).ok()?;
            &parsed
        }
        v => v,
    };
    let b = card.get("state")?.get(STATE_KEY)?;
    if b["v"].as_f64() != Some(1.0) || !b["needs"].is_array() || !b["done"].is_array() || !b["stuck"].is_array() {
        return None;
    }
    serde_json::from_value(b.clone()).ok()
}

/// One row of the summary, whatever its group.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Row<'a> {
    Need(&'a Need),
    Done(&'a Done),
    Stuck(&'a Stuck),
}

macro_rules! field {
    ($self:ident, $f:ident) => {
        match $self {
            Row::Need(r) => &r.$f,
            Row::Done(r) => &r.$f,
            Row::Stuck(r) => &r.$f,
        }
    };
}

impl<'a> Row<'a> {
    pub fn key(self) -> &'a str {
        field!(self, key)
    }
    pub fn title(self) -> &'a str {
        field!(self, title)
    }
    pub fn book(self) -> &'a str {
        field!(self, book)
    }
    pub fn room(self) -> &'a str {
        field!(self, room)
    }
    pub fn thread(self) -> &'a str {
        field!(self, thread)
    }
    pub fn since(self) -> i64 {
        *field!(self, since)
    }
}

/// The groups minus what left here, with what is left in all (brief.ts briefGroups).
#[derive(Debug, PartialEq)]
pub struct Groups<'a> {
    pub needs: Vec<&'a Need>,
    pub done: Vec<&'a Done>,
    pub stuck: Vec<&'a Stuck>,
    pub total: Total,
}

pub fn groups<'a>(b: &'a Brief, gone: &[String]) -> Groups<'a> {
    let out = |k: &String| gone.contains(k);
    let needs: Vec<&Need> = b.needs.iter().filter(|r| !out(&r.key)).collect();
    let done: Vec<&Done> = b.done.iter().filter(|r| !out(&r.key)).collect();
    let stuck: Vec<&Stuck> = b.stuck.iter().filter(|r| !out(&r.key)).collect();
    let left = |total: usize, shown: usize, all: usize| total.saturating_sub(all - shown);
    let total = Total {
        needs: left(b.total.needs, needs.len(), b.needs.len()),
        done: left(b.total.done, done.len(), b.done.len()),
        stuck: left(b.total.stuck, stuck.len(), b.stuck.len()),
    };
    Groups { needs, done, stuck, total }
}

/// The triage's rows, most urgent first: what needs you, then what looks done (E concluir, M manter aberta; mock
/// chat-inbox-v3, item 3), then what is stuck.
pub fn triage_rows<'a>(b: &'a Brief, gone: &[String]) -> Vec<Row<'a>> {
    let g = groups(b, gone);
    g.needs.into_iter().map(Row::Need).chain(g.done.into_iter().map(Row::Done)).chain(g.stuck.into_iter().map(Row::Stuck)).collect()
}

/// About half a minute a row.
pub fn triage_minutes(n: usize) -> usize {
    ((n as f64 / 2.0).round() as usize).max(1)
}

/// The row of a key.
pub fn row<'a>(b: &'a Brief, key: &str) -> Option<Row<'a>> {
    b.needs
        .iter()
        .find(|r| r.key == key)
        .map(Row::Need)
        .or_else(|| b.stuck.iter().find(|r| r.key == key).map(Row::Stuck))
        .or_else(|| b.done.iter().find(|r| r.key == key).map(Row::Done))
}

/// "Adiar" goes to tomorrow, 9:00 on this computer.
pub fn tomorrow_at9<Tz: TimeZone>(now: chrono::DateTime<Tz>) -> i64 {
    let day = now.date_naive() + chrono::Duration::days(1);
    let at = day.and_hms_opt(9, 0, 0).expect("9:00 exists");
    now.timezone().from_local_datetime(&at).earliest().map_or(now.timestamp_millis() + 86_400_000, |t| t.timestamp_millis())
}

/// The mention "Lembrar" writes: the person's @handle, or the first part of their e-mail.
pub fn remind_tag(who: &Who) -> String {
    let h = who.handle.as_deref().filter(|h| !h.is_empty()).unwrap_or_else(|| who.email.split('@').next().unwrap_or(""));
    format!("@{h}")
}

pub fn remind_text(who: &Who, en: bool) -> String {
    sayf(en, "{tag} consegue dar uma olhada aqui?", &[("tag", &remind_tag(who))])
}

// ---- what you did here ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Did {
    Done,
    Snoozed,
    Replied,
    Reminded,
    /// "Não fechar" / "Manter aberta" on a row that looks done.
    Kept,
}

/// A row that left: its receipt line, and what the end counts.
#[derive(Clone, Debug, PartialEq)]
pub struct Receipt {
    pub key: String,
    pub title: String,
    pub did: Did,
    /// "Concluir N": how many.
    pub n: Option<usize>,
    /// Whom "Lembrar" called.
    pub who: Option<String>,
}

impl Receipt {
    fn new(key: &str, title: &str, did: Did) -> Self {
        Receipt { key: key.into(), title: title.into(), did, n: None, who: None }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub done: usize,
    pub snoozed: usize,
    /// A reminder counts as a reply.
    pub replied: usize,
}

pub fn receipt_counts(receipts: &[Receipt]) -> Counts {
    let sum = |dids: &[Did]| receipts.iter().filter(|r| dids.contains(&r.did)).map(|r| r.n.unwrap_or(1)).sum();
    Counts { done: sum(&[Did::Done]), snoozed: sum(&[Did::Snoozed]), replied: sum(&[Did::Replied, Did::Reminded]) }
}

/// The triage: the keys in order when it started, and where it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Triage {
    pub keys: Vec<String>,
    pub at: usize,
}

/// What a summary keeps on this device while the app runs (per message): what left, the receipts, the triage.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Local {
    pub gone: Vec<String>,
    pub receipts: Vec<Receipt>,
    pub triage: Option<Triage>,
}

/// The triage's row on screen and its place in the queue: the first from `at` that is still there.
pub fn current<'a>(b: &'a Brief, local: &Local) -> Option<(Row<'a>, usize)> {
    let t = local.triage.as_ref()?;
    (t.at..t.keys.len()).find_map(|i| {
        let k = &t.keys[i];
        if local.gone.contains(k) {
            return None;
        }
        row(b, k).map(|r| (r, i))
    })
}

/// A thread to mark done, with the waits it clears.
#[derive(Clone, Debug, PartialEq)]
pub struct DoneRow {
    pub book: String,
    pub thread: String,
    pub refs: Vec<String>,
}

/// What goes to the server.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Done(Vec<DoneRow>),
    Snooze { book: String, thread: String, until: i64 },
    Remind { book: String, thread: String, text: String },
    /// "Não fechar": not offered as done again until a newer line.
    Keep { book: String, thread: String },
}

/// An action held for its "Desfazer".
#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    pub label: String,
    pub keys: Vec<String>,
    pub receipts: Vec<Receipt>,
    pub op: Op,
    pub due: Instant,
    /// A "parece concluída" handled in its list: its receipt ("Concluída · Desfazer") takes the row's place there.
    pub inline: bool,
}

/// A key the summary takes: T starts the triage; in it E, S, R, M, J, Enter and Esc (on a "parece concluída": E, M and
/// Enter). Outside it, in the "Parecem concluídas" list: J and K move, E, M and Enter act on the focused row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    T,
    E,
    S,
    R,
    M,
    J,
    K,
    Enter,
    Esc,
}

/// One summary on screen: its local state, the action waiting for its "Desfazer", and what is open.
#[derive(Debug, Default)]
pub struct View {
    pub local: Local,
    pub pending: Option<Pending>,
    /// "+N mais" opened.
    pub all_needs: bool,
    /// The "Parecem concluídas" row the keys act on (J/K), by key.
    pub focus: Option<String>,
    /// The stuck row whose "Lembrar" asks to confirm.
    pub asking: Option<String>,
    /// "Enviar" on its way.
    pub sending: bool,
    /// The action that failed ("Não deu para atualizar as threads.", "Não deu para lembrar."), under the rows.
    pub error: Option<&'static str>,
    /// `DECO_BRIEF` ran.
    preset: bool,
}

impl View {
    /// Hides `keys` with their receipts now and holds `op` for 5 s; the action that was waiting comes back, to send now.
    pub fn later(&mut self, label: String, keys: Vec<String>, receipts: Vec<Receipt>, op: Op, now: Instant) -> Option<Pending> {
        self.later_at(label, keys, receipts, op, now, false)
    }

    fn later_at(&mut self, label: String, keys: Vec<String>, receipts: Vec<Receipt>, op: Op, now: Instant, inline: bool) -> Option<Pending> {
        let flushed = self.pending.take();
        self.error = None;
        self.local.gone.extend(keys.iter().cloned());
        self.local.receipts.extend(receipts.iter().cloned());
        self.pending = Some(Pending { label, keys, receipts, op, due: now + UNDO, inline });
        flushed
    }

    /// The rows and receipts of an action back (Desfazer, or the server refused it).
    pub fn put_back(&mut self, keys: &[String], receipts: &[Receipt]) {
        self.local.gone.retain(|k| !keys.contains(k));
        self.local.receipts.retain(|r| !receipts.contains(r));
    }

    /// "Desfazer": nothing is sent; in the triage, a row comes back as the current one.
    pub fn undo(&mut self) {
        let Some(p) = self.pending.take() else { return };
        self.put_back(&p.keys, &p.receipts);
        if let (Some(t), [key]) = (self.local.triage.as_mut(), p.keys.as_slice())
            && let Some(at) = t.keys.iter().position(|k| k == key)
        {
            t.at = at;
        }
    }

    /// The waiting action, once its 5 s are over.
    pub fn due(&mut self, now: Instant) -> Option<Pending> {
        self.pending.take_if(|p| p.due <= now)
    }

    pub fn conclude_all(&mut self, b: &Brief, en: bool, now: Instant, batch: u64) -> Option<Pending> {
        let rows: Vec<&Done> = groups(b, &self.local.gone).done;
        if rows.is_empty() {
            return None;
        }
        let n = rows.len();
        let label = sayf(en, "{n} concluídas", &[("n", &n.to_string())]);
        let receipt = Receipt { key: format!("batch:{n}:{batch}"), title: label.clone(), did: Did::Done, n: Some(n), who: None };
        let op = Op::Done(rows.iter().map(|r| DoneRow { book: r.book.clone(), thread: r.thread.clone(), refs: vec![] }).collect());
        self.later(label, rows.iter().map(|r| r.key.clone()).collect(), vec![receipt], op, now)
    }

    pub fn conclude(&mut self, row: Row, en: bool, now: Instant) -> Option<Pending> {
        self.conclude_at(row, en, now, false)
    }

    /// `inline`: from the "Parecem concluídas" list, whose row turns into its receipt.
    pub fn conclude_at(&mut self, row: Row, en: bool, now: Instant, inline: bool) -> Option<Pending> {
        let refs = if let Row::Need(n) = row { n.refs.clone() } else { vec![] };
        let op = Op::Done(vec![DoneRow { book: row.book().into(), thread: row.thread().into(), refs }]);
        self.later_at(say(en, "Concluída").into(), vec![row.key().into()], vec![Receipt::new(row.key(), row.title(), Did::Done)], op, now, inline)
    }

    /// "Não fechar" / "Manter aberta": that thread is not offered as done again until a newer line.
    pub fn keep(&mut self, row: Row, en: bool, now: Instant, inline: bool) -> Option<Pending> {
        let op = Op::Keep { book: row.book().into(), thread: row.thread().into() };
        self.later_at(say(en, "Mantida aberta").into(), vec![row.key().into()], vec![Receipt::new(row.key(), row.title(), Did::Kept)], op, now, inline)
    }

    /// "Concluir todas (N)" goes after the one handled in its list, which leaves its place first.
    pub fn conclude_all_now(&mut self, b: &Brief, en: bool, now: Instant, batch: u64) -> Vec<Pending> {
        let flushed = self.pending.take();
        let held = self.conclude_all(b, en, now, batch);
        flushed.into_iter().chain(held).collect()
    }

    /// The keys in the "Parecem concluídas" list (outside the triage): J/K move the focus over its rows (the first J
    /// lands on the first), E concludes and M keeps open the focused one (the focus stays at its place, on the next
    /// row), Enter opens it, Esc lets go. Answers the action to send now, the row to open, and whether the key was
    /// the list's.
    pub fn done_key<'a>(&mut self, b: &'a Brief, key: Key, en: bool, now: Instant) -> (Option<Pending>, Option<Row<'a>>, bool) {
        let rows: Vec<&Done> = groups(b, &self.local.gone).done;
        let at = self.focus.as_ref().and_then(|k| rows.iter().position(|r| r.key == *k));
        match key {
            Key::J | Key::K if !rows.is_empty() => {
                let i = match (at, key) {
                    (None, _) => 0,
                    (Some(i), Key::J) => (i + 1).min(rows.len() - 1),
                    (Some(i), _) => i.saturating_sub(1),
                };
                self.focus = Some(rows[i].key.clone());
                (None, None, true)
            }
            Key::E | Key::M => {
                let Some(i) = at else { return (None, None, false) };
                let row = Row::Done(rows[i]);
                let sent = if key == Key::E { self.conclude_at(row, en, now, true) } else { self.keep(row, en, now, true) };
                self.focus = rows.get(i + 1).or(i.checked_sub(1).and_then(|j| rows.get(j))).map(|r| r.key.clone());
                (sent, None, true)
            }
            Key::Enter => match at {
                Some(i) => (None, Some(Row::Done(rows[i])), true),
                None => (None, None, false),
            },
            Key::Esc if self.focus.is_some() => {
                self.focus = None;
                (None, None, true)
            }
            _ => (None, None, false),
        }
    }

    pub fn snooze(&mut self, row: Row, until: i64, en: bool, now: Instant) -> Option<Pending> {
        let op = Op::Snooze { book: row.book().into(), thread: row.thread().into(), until };
        self.later(say(en, "Adiada até amanhã").into(), vec![row.key().into()], vec![Receipt::new(row.key(), row.title(), Did::Snoozed)], op, now)
    }

    /// "Triar agora": the queue as it is now. The action waiting goes first.
    pub fn start_triage(&mut self, b: &Brief) -> Option<Pending> {
        let keys: Vec<String> = triage_rows(b, &self.local.gone).iter().map(|r| r.key().to_string()).collect();
        if keys.is_empty() {
            return None;
        }
        self.local.triage = Some(Triage { keys, at: 0 });
        self.pending.take()
    }

    /// On to the row after `index`.
    fn next(&mut self, index: usize) {
        if let Some(t) = self.local.triage.as_mut() {
            t.at = index + 1;
        }
    }

    /// A key in the triage (`until`: Adiar's tomorrow 9:00): the action to send now, and the row to open (R).
    pub fn act<'a>(&mut self, b: &'a Brief, key: Key, until: i64, en: bool, now: Instant) -> (Option<Pending>, Option<Row<'a>>) {
        if key == Key::Esc {
            self.local.triage = None;
            return (None, None);
        }
        let Some((row, index)) = current(b, &self.local) else { return (None, None) };
        // a "parece concluída": E concluir, M manter aberta, Enter abrir (no S or R); the others: no M
        let done = matches!(row, Row::Done(_));
        if (done && matches!(key, Key::S | Key::R)) || (!done && key == Key::M) || key == Key::K || key == Key::T {
            return (None, None);
        }
        if key == Key::Enter {
            return (None, Some(row));
        }
        let out = match key {
            Key::E => (self.conclude(row, en, now), None),
            Key::M => (self.keep(row, en, now, false), None),
            Key::S => (self.snooze(row, until, en, now), None),
            Key::R => {
                self.local.gone.push(row.key().into());
                self.local.receipts.push(Receipt::new(row.key(), row.title(), Did::Replied));
                (None, Some(row))
            }
            _ => (None, None),
        };
        self.next(index);
        out
    }

    /// The "Parecem concluídas" list: its rows, and in place of the one just handled there, its receipt's word.
    pub fn done_list<'a>(&self, b: &'a Brief) -> Vec<(&'a Done, Option<Did>)> {
        let inline = self.pending.as_ref().filter(|p| p.inline);
        b.done
            .iter()
            .filter_map(|d| {
                if !self.local.gone.contains(&d.key) {
                    return Some((d, None));
                }
                let p = inline.filter(|p| p.keys.first() == Some(&d.key))?;
                Some((d, Some(p.receipts.first().map_or(Did::Done, |r| r.did))))
            })
            .collect()
    }

    /// "Lembrar" went: the row leaves with its receipt, and the triage moves on from it.
    pub fn reminded(&mut self, key: &str, title: &str, who: &str) {
        self.local.gone.push(key.into());
        self.local.receipts.push(Receipt { who: Some(who.into()), ..Receipt::new(key, title, Did::Reminded) });
        let at = self.local.triage.as_ref().and_then(|t| t.keys.iter().position(|k| k == key));
        if let Some(i) = at {
            self.next(i);
        }
    }
}

// ---- the words ----

/// (pt-BR, English): the summary's own copy (the web's SmartBrief `t(…)` and inboxBrief.ts `T`).
const COPY: &[(&str, &str)] = &[
    ("Bom dia", "Good morning"),
    ("Boa tarde", "Good afternoon"),
    ("Boa noite", "Good evening"),
    ("{n} precisa de você", "{n} needs you"),
    ("{n} precisam de você", "{n} need you"),
    ("{n} parece concluída", "{n} looks done"),
    ("{n} parecem concluídas", "{n} look done"),
    ("{n} está parada", "{n} is stuck"),
    ("{n} estão paradas", "{n} are stuck"),
    ("e", "and"),
    ("Nada esperando você agora.", "Nothing is waiting on you now."),
    ("Precisa de você", "Needs you"),
    ("decidir", "decide"),
    ("aprovar", "approve"),
    ("revisar", "review"),
    ("responder", "reply"),
    ("há {t}", "{t} ago"),
    ("+{n} mais", "+{n} more"),
    ("Mostrar menos", "Show less"),
    ("tarefas feitas", "tasks done"),
    ("entregue pelo agent", "delivered by the agent"),
    ("parada há {t}", "stuck for {t}"),
    ("espera {name}", "waiting on {name}"),
    ("você", "you"),
    ("Lembrar {name}", "Remind {name}"),
    ("Enviar na thread:", "Send in the thread:"),
    ("Cancelar", "Cancel"),
    ("Enviar", "Send"),
    ("{tag} consegue dar uma olhada aqui?", "{tag} can you take a look here?"),
    ("Triar agora", "Triage now"),
    ("1 item · uns {m} min", "1 item · about {m} min"),
    ("{n} itens · uns {m} min", "{n} items · about {m} min"),
    ("{i} de {n}", "{i} of {n}"),
    ("Concluir", "Complete"),
    ("Adiar", "Snooze"),
    ("Responder", "Reply"),
    ("Próxima", "Next"),
    ("Parar", "Stop"),
    ("Concluída", "Completed"),
    ("{n} concluídas", "{n} completed"),
    ("Adiada até amanhã", "Snoozed until tomorrow"),
    ("Desfazer", "Undo"),
    ("Não deu para atualizar as threads.", "Couldn't update the threads."),
    ("Não deu para lembrar.", "Couldn't send the reminder."),
    ("em lote", "in a batch"),
    ("concluída", "completed"),
    ("adiada até amanhã", "snoozed until tomorrow"),
    ("respondendo", "replying"),
    ("lembrei {name}", "reminded {name}"),
    ("1 concluída", "1 completed"),
    ("1 adiada", "1 snoozed"),
    ("{n} adiadas", "{n} snoozed"),
    ("1 respondida", "1 replied"),
    ("{n} respondidas", "{n} replied"),
    ("1 para depois", "1 for later"),
    ("{n} para depois", "{n} for later"),
    ("próximo resumo amanhã", "next summary tomorrow"),
    ("Fim da triagem", "End of triage"),
    ("Tudo em dia", "All caught up"),
    ("voltar ao resumo", "back to the summary"),
    // "Parecem concluídas", one by one, and the triage on them (decocms/chat#1379, mock chat-inbox-v3)
    ("Parecem concluídas", "Look done"),
    ("Clique numa para abrir a thread", "Click one to open its thread"),
    ("Concluir todas ({n})", "Complete all ({n})"),
    ("Não fechar", "Keep open"),
    ("Mantida aberta", "Kept open"),
    ("mantida aberta", "kept open"),
    ("Manter aberta", "Keep open"),
    ("parece concluída", "looks done"),
    ("concluir", "complete"),
    ("manter aberta", "keep open"),
    ("abrir", "open"),
    ("andar", "move"),
    ("Abrir", "Open"),
    // the triage's thread panel (triage_thread.rs; decocms/chat#1648)
    ("Thread", "Thread"),
    ("Abrir a thread", "Open the thread"),
    ("Mensagens anteriores estão na thread", "Earlier messages are in the thread"),
    ("Abra a thread para ver as mensagens.", "Open the thread to see the messages."),
];

pub fn say(en: bool, pt: &'static str) -> &'static str {
    if !en {
        return pt;
    }
    COPY.iter().find(|(k, _)| *k == pt).map_or(pt, |(_, e)| e)
}

pub fn sayf(en: bool, pt: &'static str, vars: &[(&str, &str)]) -> String {
    let mut s = say(en, pt).to_string();
    for (k, v) in vars {
        s = s.replace(&format!("{{{k}}}"), v);
    }
    s
}

fn count(en: bool, n: usize, one: &'static str, many: &'static str) -> String {
    sayf(en, if n == 1 { one } else { many }, &[("n", &n.to_string())])
}

/// The greeting with what is left, as pieces (text, bold): "Bom dia, Ana. " "4 precisam de você" ", 2 parecem
/// concluídas e 1 está parada.". The needs are bold, but not in the triage.
pub fn headline(total: Total, name: Option<&str>, hour: u32, en: bool, triage: bool) -> Vec<(String, bool)> {
    let hello = say(en, if hour < 12 { "Bom dia" } else if hour < 18 { "Boa tarde" } else { "Boa noite" });
    let mut out = vec![(format!("{hello}{}. ", name.map(|n| format!(", {n}")).unwrap_or_default()), false)];
    let parts: Vec<(String, bool)> = [
        (total.needs > 0).then(|| (count(en, total.needs, "{n} precisa de você", "{n} precisam de você"), !triage)),
        (total.done > 0).then(|| (count(en, total.done, "{n} parece concluída", "{n} parecem concluídas"), false)),
        (total.stuck > 0).then(|| (count(en, total.stuck, "{n} está parada", "{n} estão paradas"), false)),
    ]
    .into_iter()
    .flatten()
    .collect();
    if parts.is_empty() {
        out.push((say(en, "Nada esperando você agora.").into(), false));
        return out;
    }
    let n = parts.len();
    for (i, part) in parts.into_iter().enumerate() {
        if i > 0 {
            out.push((if i == n - 1 { format!(" {} ", say(en, "e")) } else { ", ".into() }, false));
        }
        out.push(part);
    }
    out.push((".".into(), false));
    out
}

pub fn verb(v: Verb, en: bool) -> &'static str {
    say(
        en,
        match v {
            Verb::Decide => "decidir",
            Verb::Approve => "aprovar",
            Verb::Review => "revisar",
            Verb::Reply => "responder",
        },
    )
}

/// Why a row looks done, in a few words (web SmartBrief proofText).
pub fn proof_text(d: &Done, en: bool) -> String {
    match d.proof {
        Proof::Said => format!("“{}”", d.quote.as_deref().unwrap_or("")),
        Proof::Tasks => say(en, "tarefas feitas").into(),
        Proof::Delivered => say(en, "entregue pelo agent").into(),
    }
}

/// A receipt's word after its title.
pub fn did_text(r: &Receipt, en: bool) -> String {
    match r.did {
        Did::Done if r.n.is_some() => say(en, "em lote").into(),
        Did::Done => say(en, "concluída").into(),
        Did::Snoozed => say(en, "adiada até amanhã").into(),
        Did::Replied => say(en, "respondendo").into(),
        Did::Reminded => sayf(en, "lembrei {name}", &[("name", r.who.as_deref().unwrap_or(""))]),
        Did::Kept => say(en, "mantida aberta").into(),
    }
}

/// The end's line after "Fim da triagem" / "Tudo em dia": what was done, what is left, the next summary.
pub fn end_line(c: Counts, left: usize, en: bool) -> String {
    let one_many = |n: usize, one: &'static str, many: &'static str| match n {
        0 => String::new(),
        1 => say(en, one).into(),
        k => sayf(en, many, &[("n", &k.to_string())]),
    };
    let did = [
        one_many(c.done, "1 concluída", "{n} concluídas"),
        one_many(c.snoozed, "1 adiada", "{n} adiadas"),
        one_many(c.replied, "1 respondida", "{n} respondidas"),
        one_many(left, "1 para depois", "{n} para depois"),
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(", ");
    [did, say(en, "próximo resumo amanhã").into()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// "6 min", "3 h", "3 d" at `now` (live_ui.rs `ago`).
pub fn ago_at(ts: i64, now: i64) -> String {
    let m = ((now - ts) as f64 / 60000.0).round() as i64;
    match m {
        ..1 => "agora".into(),
        1..60 => format!("{m} min"),
        60..1440 => format!("{} h", (m as f64 / 60.0).round()),
        _ => format!("{} d", (m as f64 / 1440.0).round()),
    }
}

// ---- the app's side ----

/// What an action sent comes back as.
enum Sent {
    /// Concluir or Adiar: its rows come back if it failed.
    Undoable { view: String, keys: Vec<String>, receipts: Vec<Receipt> },
    /// Lembrar: its row leaves once it went.
    Remind { view: String, key: String, title: String, who: String },
}

/// Every summary drawn while the app runs, by message ("room:id"), and the answers of what they sent.
pub struct Briefs {
    pub views: HashMap<String, View>,
    /// The newest summary drawn: it takes the keys (an older day's stays still).
    owner: Option<(i64, String)>,
    drawn: Option<(i64, String)>,
    next: u64,
    sent: HashMap<u64, Sent>,
    tx: Sender<(u64, bool)>,
    rx: Receiver<(u64, bool)>,
    /// The triage's threads and Agora paragraphs (triage_thread.rs).
    pub preview: crate::triage_thread::Previews,
}

impl Default for Briefs {
    fn default() -> Self {
        let (tx, rx) = channel();
        Briefs { views: HashMap::new(), owner: None, drawn: None, next: 0, sent: HashMap::new(), tx, rx, preview: Default::default() }
    }
}

impl Briefs {
    fn id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// Sends `op` as the person on a thread of its own; its answer comes back to `tick`.
    fn send(&mut self, sent: Sent, op: Op, ctx: &egui::Context) {
        let id = self.id();
        self.sent.insert(id, sent);
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        let origin = crate::jobs::origin();
        std::thread::spawn(move || {
            let ok = crate::person::saved(&origin, |pe| run(pe, &op)).unwrap_or_else(|e| {
                eprintln!("error: inbox summary: {e:#}");
                false
            });
            let _ = tx.send((id, ok));
            ctx.request_repaint();
        });
    }

    fn send_pending(&mut self, view: &str, p: Pending, ctx: &egui::Context) {
        self.send(Sent::Undoable { view: view.into(), keys: p.keys, receipts: p.receipts }, p.op, ctx);
    }
}

/// One action's requests, as the web's InboxBriefPort: true when all of it went.
fn run(pe: &mut crate::person::Person, op: &Op) -> anyhow::Result<bool> {
    match op {
        Op::Done(rows) => {
            let mut ok = true;
            for r in rows.iter().filter(|r| r.thread != "main") {
                let path = format!("/api/books/{}/threads/{}/done", crate::person::url_encode(&r.book), crate::person::url_encode(&r.thread));
                let (status, _) = pe.api_post_status(&path, json!({}))?;
                // 404: done already (elsewhere, or by someone else): nothing left to do there
                ok &= (200..300).contains(&status) || status == 404;
            }
            let items: Vec<Value> = rows
                .iter()
                .flat_map(|r| {
                    r.refs.iter().map(move |rf| {
                        let mut v = json!({"book_id": r.book, "ref": rf});
                        if r.thread != "main" {
                            v["thread"] = json!(r.thread);
                        }
                        v
                    })
                })
                .collect();
            for part in items.chunks(crate::inbox::RESOLVE_MANY_MAX) {
                pe.api_post("/api/waits/resolve-many", json!({"items": part}))?;
            }
            Ok(ok)
        }
        Op::Snooze { book, thread, until } => {
            let (status, _) = pe.api_post_status("/api/smart-inbox/snooze", json!({"book_id": book, "thread": thread, "until": until}))?;
            Ok((200..300).contains(&status))
        }
        Op::Remind { book, thread, text } => pe.post(book, thread, text, &[]).map(|_| true),
        Op::Keep { book, thread } => {
            let (status, _) = pe.api_post_status("/api/smart-inbox/keep", json!({"book_id": book, "thread": thread}))?;
            Ok((200..300).contains(&status))
        }
    }
}

/// The scripted state a summary opens in (`DECO_BRIEF`), for the screenshots.
fn preset(v: &mut View, b: &Brief, how: &str, en: bool) {
    let now = Instant::now();
    let hold = |v: &mut View| {
        if let Some(p) = v.pending.as_mut() {
            p.due = now + Duration::from_secs(3600); // its "Desfazer" stays on screen; nothing is sent
        }
    };
    match how {
        "triage" | "triage-top" | "end" => {
            v.start_triage(b);
            let keys: Vec<String> = v.local.triage.as_ref().map(|t| t.keys.clone()).unwrap_or_default();
            v.act(b, Key::E, 0, en, now);
            v.pending = None;
            v.act(b, Key::S, 0, en, now);
            if how == "end" {
                for _ in 2..keys.len() {
                    v.act(b, Key::J, 0, en, now);
                }
            }
            hold(v);
        }
        "triage-done" => {
            // the triage on its first row that looks done (mock chat-inbox-v3, item 3), two done before it
            v.start_triage(b);
            v.act(b, Key::E, 0, en, now);
            v.pending = None;
            v.act(b, Key::S, 0, en, now);
            while current(b, &v.local).is_some_and(|(r, _)| !matches!(r, Row::Done(_))) {
                v.act(b, Key::J, 0, en, now);
            }
            hold(v);
        }
        "gap" => {
            // no stuck thread left (each one away): the "Parecem concluídas" box and its keys sit right over "Triar
            // agora", as in a summary with nothing stuck (Pamela, 2026-12-18: the gap was almost 0)
            v.local.gone.extend(b.stuck.iter().map(|s| s.key.clone()));
        }
        "remind" => v.asking = b.stuck.iter().find(|s| s.who.is_some()).map(|s| s.key.clone()),
        "done" => {
            // the first row handled in its list ("Concluída · Desfazer"), the focus on the next one (its ✓ and ×)
            if let Some(first) = b.done.first() {
                v.conclude_at(Row::Done(first), en, now, true);
                v.focus = b.done.get(1).map(|d| d.key.clone());
            }
            hold(v);
        }
        _ => {}
    }
}

/// A key cap inside a button (the web's KBD_CLASS): bordered, 11 px.
fn kbd(painter: &egui::Painter, r: Rect, k: &str, fg: Color32, border: Color32) {
    painter.rect_stroke(r, radius::SM - 2.0, Stroke::new(1.0, border), egui::StrokeKind::Inside);
    painter.text(r.center(), Align2::CENTER_CENTER, k, crate::ds::font(crate::ds::text::XS2.size, crate::ds::weight::REGULAR), fg);
}

fn galley(ui: &egui::Ui, text: impl Into<String>, font: FontId, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = LayoutJob::simple_singleline(text.into(), font, color);
    job.wrap = TextWrapping::truncate_at_width(width.max(1.0));
    ui.fonts_mut(|f| f.layout_job(job))
}

/// A row that opens something: hover fill, pointer.
fn hot(ui: &mut egui::Ui, r: Rect, id: egui::Id, p: &Palette) -> egui::Response {
    let resp = ui.interact(r, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.hovered() {
        ui.painter().rect_filled(r, 0.0, theme::mix(p.card, p.accent, 0.4));
    }
    resp
}

/// A widget at `r` inside a box drawn by hand. `Ui::put` would move the layout's cursor to under `r` (back up into the
/// box, so what follows the box was drawn over its foot); a child Ui leaves the cursor where the box's allocation put it.
fn place(ui: &mut egui::Ui, r: Rect, salt: impl std::hash::Hash + std::fmt::Debug, widget: impl egui::Widget) -> egui::Response {
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r).id_salt(("brief_place", salt)));
    child.put(r, widget)
}

fn boxed(ui: &egui::Ui, r: Rect, p: &Palette) {
    ui.painter().rect_stroke(r, radius::SURFACE, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
}

/// What the summary's draw asked of the app.
#[derive(Default)]
struct Out {
    open: Option<(String, String)>,
    send: Vec<Pending>,
    remind: Option<(String, String, String, Op)>,
    start: bool,
}

impl App {
    /// The answers of what the summaries sent, and the actions whose "Desfazer" ran out. Every frame (main.rs `ui`).
    pub(crate) fn brief_tick(&mut self, ctx: &egui::Context) {
        let smart = self.in_smart();
        let b = &mut self.brief;
        b.owner = b.drawn.take().or(b.owner.take()).filter(|_| smart);
        let now = Instant::now();
        let due: Vec<(String, Pending)> = b.views.iter_mut().filter_map(|(k, v)| v.due(now).map(|p| (k.clone(), p))).collect();
        for (k, p) in due {
            b.send_pending(&k, p, ctx);
        }
        // leaving the Inbox sends what waits at once (the web's onDestroy)
        if !smart {
            let held: Vec<(String, Pending)> = b.views.iter_mut().filter_map(|(k, v)| v.pending.take().map(|p| (k.clone(), p))).collect();
            for (k, p) in held {
                b.send_pending(&k, p, ctx);
            }
        }
        if let Some(left) = b.views.values().filter_map(|v| v.pending.as_ref()).map(|p| p.due.saturating_duration_since(now)).min() {
            ctx.request_repaint_after(left);
        }
        while let Ok((id, ok)) = b.rx.try_recv() {
            match b.sent.remove(&id) {
                Some(Sent::Undoable { view, keys, receipts }) if !ok => {
                    if let Some(v) = b.views.get_mut(&view) {
                        v.put_back(&keys, &receipts);
                        v.error = Some("Não deu para atualizar as threads.");
                    }
                }
                Some(Sent::Remind { view, key, title, who }) => {
                    if let Some(v) = b.views.get_mut(&view) {
                        (v.sending, v.asking) = (false, None);
                        if ok {
                            v.reminded(&key, &title, &who);
                        } else {
                            v.error = Some("Não deu para lembrar.");
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// Quitting with an action in its "Desfazer": it goes now, before the process ends.
    pub(crate) fn brief_on_exit(&mut self) {
        let origin = crate::jobs::origin();
        for v in self.brief.views.values_mut() {
            if let Some(p) = v.pending.take()
                && let Err(e) = crate::person::saved(&origin, |pe| run(pe, &p.op))
            {
                eprintln!("error: inbox summary on quit: {e:#}");
            }
        }
    }

    /// The summary in a message of the smart Inbox, in place of its card and text (web SmartBrief).
    pub(crate) fn brief_ui(&mut self, ui: &mut egui::Ui, room: &str, msg: i64, sent_at: i64, b: &Brief, p: &Palette) {
        let en = crate::i18n::english();
        let key = format!("{room}:{msg}");
        let now_ms = crate::live_ui::now_ms();
        let now = Instant::now();
        if self.brief.drawn.as_ref().is_none_or(|(id, _)| msg > *id) {
            self.brief.drawn = Some((msg, key.clone()));
        }
        let owns = self.brief.owner.as_ref().is_some_and(|(_, k)| *k == key);
        let mut v = self.brief.views.remove(&key).unwrap_or_default();
        if !v.preset {
            v.preset = true;
            if let Ok(how) = std::env::var("DECO_BRIEF") {
                preset(&mut v, b, &how, en);
            }
        }
        let until = tomorrow_at9(chrono::Local::now());
        let mut out = Out::default();
        // the keys: T, then E S R M J Enter Esc in the triage; outside it J/K over "Parecem concluídas" and E M Enter on
        // the focused row; never while typing or under a dialog
        if owns && !self.keys_elsewhere(ui.ctx()) {
            let triage = v.local.triage.is_some();
            let has_done = !groups(b, &v.local.gone).done.is_empty();
            let focused = v.focus.is_some();
            let pressed = ui.input_mut(|i| {
                let none = egui::Modifiers::NONE;
                [
                    (egui::Key::T, Key::T),
                    (egui::Key::E, Key::E),
                    (egui::Key::S, Key::S),
                    (egui::Key::R, Key::R),
                    (egui::Key::M, Key::M),
                    (egui::Key::J, Key::J),
                    (egui::Key::K, Key::K),
                    (egui::Key::Enter, Key::Enter),
                    (egui::Key::Escape, Key::Esc),
                ]
                .into_iter()
                .find(|(k, mine)| {
                    let wanted = if triage {
                        !matches!(mine, Key::T | Key::K)
                    } else {
                        match mine {
                            Key::T => !triage_rows(b, &v.local.gone).is_empty(),
                            Key::J | Key::K => has_done,
                            Key::E | Key::M | Key::Enter | Key::Esc => focused,
                            _ => false,
                        }
                    };
                    wanted && i.consume_key(none, *k)
                })
                .map(|(_, mine)| mine)
            });
            match pressed {
                Some(Key::T) => out.start = true,
                Some(k) if !triage => {
                    let (send, open, _) = v.done_key(b, k, en, now);
                    out.send.extend(send);
                    out.open = open.map(|r| (r.book().to_string(), r.thread().to_string()));
                }
                Some(k) if current(b, &v.local).is_some() || k == Key::Esc => {
                    let (send, open) = v.act(b, k, until, en, now);
                    out.send.extend(send);
                    out.open = open.map(|r| (r.book().to_string(), r.thread().to_string()));
                }
                _ => {}
            }
        }
        let w = ui.available_width().min(MAX_W);
        let g = groups(b, &v.local.gone);
        let triage = v.local.triage.is_some();
        // the greeting, with the counts of now
        {
            let hour = chrono::Local.timestamp_millis_opt(sent_at).single().map_or(9, |t| t.hour());
            let mut job = LayoutJob::default();
            let color = if triage { p.muted_fg } else { p.foreground };
            for (text, strong) in headline(g.total, b.name.as_deref(), hour, en, triage) {
                let font = crate::ds::body(if strong { crate::ds::weight::SEMIBOLD } else { crate::ds::weight::REGULAR });
                job.append(&text, 0.0, TextFormat { line_height: Some(24.0), ..TextFormat::simple(font, color) });
            }
            job.wrap.max_width = w;
            let gal = ui.fonts_mut(|f| f.layout_job(job));
            let (r, _) = ui.allocate_exact_size(vec2(w, gal.size().y), Sense::hover());
            ui.painter().galley(r.min, gal, color);
            self.hits.insert("brief_headline".into(), r);
        }
        ui.add_space(6.0);
        if triage {
            self.brief_triage(ui, &mut v, b, w, until, en, now, now_ms, &mut out, p);
        } else {
            self.brief_groups(ui, &mut v, b, &g, w, en, now, now_ms, &mut out, p);
        }
        // the action waiting for its 5 s: "✓ Concluída  ↶ Desfazer" (one handled in its list shows there instead)
        if let Some(label) = v.pending.as_ref().filter(|p| !p.inline).map(|p| p.label.clone()) {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                icons::paint(ui.painter(), r, Icon::Check, 14.0, p.success);
                ui.label(egui::RichText::new(label).font(crate::ds::body(crate::ds::weight::REGULAR)).color(p.muted_fg));
                let undo = ui.add(Button::new(say(en, "Desfazer")).variant(Variant::Ghost).size(Size::Xs).leading(Icon::ReplyBack).color(p.muted_fg));
                self.hits.insert("brief_undo".into(), undo.rect);
                if undo.clicked() {
                    v.undo();
                }
            });
        }
        if let Some(e) = v.error {
            ui.label(egui::RichText::new(say(en, e)).color(p.destructive));
        }
        if out.start {
            out.send.extend(v.start_triage(b));
            // a new triage reads its threads again
            self.brief.preview.reset();
            // the keys are the triage's now, not the composer's
            ui.ctx().memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
        }
        let ctx = ui.ctx().clone();
        for pnd in out.send {
            self.brief.send_pending(&key, pnd, &ctx);
        }
        if let Some((rkey, title, who, op)) = out.remind {
            v.sending = true;
            v.error = None;
            self.brief.send(Sent::Remind { view: key.clone(), key: rkey, title, who }, op, &ctx);
        }
        self.brief.views.insert(key, v);
        if let Some((book, thread)) = out.open {
            // a thread opens beside the Inbox's list, as its sidebar's rows do (smart_inbox.rs)
            self.smart.beside = (thread != "main").then(|| book.clone());
            self.open_room_at(&book, &thread);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn brief_groups(&mut self, ui: &mut egui::Ui, v: &mut View, b: &Brief, g: &Groups, w: f32, en: bool, now: Instant, now_ms: i64, out: &mut Out, p: &Palette) {
        let open = |r: Row| (r.book().to_string(), r.thread().to_string());
        // Precisa de você: a box of rows, five at first
        if !g.needs.is_empty() {
            let shown: Vec<&Need> = g.needs.iter().copied().take(if v.all_needs { usize::MAX } else { SHOWN }).collect();
            let more = g.needs.len() > SHOWN;
            let (head_h, row_h) = (34.0, 41.0);
            let h = head_h + row_h * (shown.len() + usize::from(more)) as f32;
            let (bx, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
            ui.painter().rect_filled(bx, radius::SURFACE, p.card);
            let head = Rect::from_min_size(bx.min, vec2(w, head_h));
            icons::paint(ui.painter(), Rect::from_center_size(pos2(head.left() + 19.0, head.center().y), Vec2::splat(14.0)), Icon::CircleAlert, 14.0, p.muted_fg);
            ui.painter().text(pos2(head.left() + 32.0, head.center().y), Align2::LEFT_CENTER, say(en, "Precisa de você"), crate::ds::meta(), p.muted_fg);
            let clip = ui.painter().with_clip_rect(bx.shrink(1.0));
            for (i, &n) in shown.iter().enumerate() {
                let r = Rect::from_min_size(pos2(bx.left(), bx.top() + head_h + i as f32 * row_h), vec2(w, row_h));
                clip.hline(r.x_range(), r.top(), Stroke::new(1.0, p.border));
                let resp = hot(ui, r.shrink2(vec2(1.0, 0.0)).with_min_y(r.top() + 1.0), egui::Id::new(("brief_need", &n.key)), p);
                let icon = self.rooms.iter().find(|x| x.room_id == n.book).and_then(|x| x.icon);
                let tile = Rect::from_center_size(pos2(r.left() + 20.0, r.center().y), Vec2::splat(16.0));
                crate::avatar::paint_room(ui.ctx(), ui.painter(), tile, &n.room, 4.0, icon.map(|ic| (n.book.as_str(), ic)));
                let late = n.verb == Verb::Decide && now_ms - n.since > 86_400_000;
                let tail = format!("{} · {}", verb(n.verb, en), sayf(en, "há {t}", &[("t", &ago_at(n.since, now_ms))]));
                let tg = ui.painter().layout_no_wrap(tail, crate::ds::meta(), if late { p.destructive } else { p.muted_fg });
                let tx = r.right() - 12.0 - tg.size().x;
                ui.painter().galley(pos2(tx, r.center().y - tg.size().y / 2.0), tg, p.muted_fg);
                let title = galley(ui, n.title.clone(), crate::ds::body(crate::ds::weight::REGULAR), p.foreground, tx - 10.0 - (tile.right() + 10.0));
                ui.painter().galley(pos2(tile.right() + 10.0, r.center().y - title.size().y / 2.0), title, p.foreground);
                self.hits.insert(format!("brief_need_{i}"), r);
                let resp = match (&n.who, &n.line) {
                    (who, Some(line)) => resp.on_hover_text(format!("{}{line}", who.as_ref().map(|w| format!("{w}: ")).unwrap_or_default())),
                    _ => resp,
                };
                if resp.clicked() {
                    out.open = Some(open(Row::Need(n)));
                }
            }
            if more {
                let r = Rect::from_min_size(pos2(bx.left(), bx.top() + head_h + shown.len() as f32 * row_h), vec2(w, row_h));
                clip.hline(r.x_range(), r.top(), Stroke::new(1.0, p.border));
                let resp = hot(ui, r.shrink2(vec2(1.0, 0.0)).with_min_y(r.top() + 1.0), egui::Id::new("brief_more"), p);
                icons::paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 19.0, r.center().y), Vec2::splat(14.0)), if v.all_needs { Icon::ChevronUp } else { Icon::ChevronDown }, 14.0, p.muted_fg);
                let label = if v.all_needs { say(en, "Mostrar menos").to_string() } else { sayf(en, "+{n} mais", &[("n", &(g.needs.len() - SHOWN).to_string())]) };
                ui.painter().text(pos2(r.left() + 32.0, r.center().y), Align2::LEFT_CENTER, label, crate::ds::meta(), p.muted_fg);
                if resp.clicked() {
                    v.all_needs = !v.all_needs;
                }
            }
            ui.painter().hline(head.x_range(), head.bottom(), Stroke::new(1.0, p.border));
            boxed(ui, bx, p);
            ui.add_space(10.0);
        }
        // Parecem concluídas (decocms/chat#1379): one row per thread, ✓ and × on hover or focus, "Concluir todas (N)"
        let list = v.done_list(b);
        if !list.is_empty() {
            // the count keeps the row just handled here while its receipt shows ("3 parecem concluídas" over it)
            let n = g.total.done + list.iter().filter(|(_, did)| did.is_some()).count();
            let (head_h, row_h, receipt_h) = (56.0, 52.0, 40.0);
            let full: f32 = list.iter().map(|(_, did)| if did.is_some() { receipt_h } else { row_h }).sum();
            let list_h = full;
            let (bx, _) = ui.allocate_exact_size(vec2(w, head_h + list_h), Sense::hover());
            ui.painter().rect_filled(bx, radius::SURFACE, p.card);
            let top = Rect::from_min_size(bx.min, vec2(w, head_h));
            let mark = Rect::from_center_size(pos2(top.left() + 28.0, top.center().y), Vec2::splat(32.0));
            ui.painter().rect_filled(mark, radius::CONTROL, p.success.gamma_multiply(0.12));
            icons::paint(ui.painter(), mark, Icon::Check, 16.0, p.success);
            let all = (!g.done.is_empty()).then(|| Button::new(sayf(en, "Concluir todas ({n})", &[("n", &g.done.len().to_string())])).variant(Variant::Outline).size(Size::Sm));
            let bw = all.as_ref().map_or(0.0, |bt| bt.measure(ui).x);
            let text_l = mark.right() + 12.0;
            let text_r = top.right() - 12.0 - if bw > 0.0 { bw + 12.0 } else { 0.0 };
            let head = match n {
                0 => say(en, "Parecem concluídas").to_string(),
                n => count(en, n, "{n} parece concluída", "{n} parecem concluídas"),
            };
            let t1 = galley(ui, head, crate::ds::body(crate::ds::weight::MEDIUM), p.foreground, text_r - text_l);
            let t2 = galley(ui, say(en, "Clique numa para abrir a thread"), crate::ds::meta(), p.muted_fg, text_r - text_l);
            ui.painter().galley(pos2(text_l, top.center().y - 17.0), t1, p.foreground);
            ui.painter().galley(pos2(text_l, top.center().y + 2.0), t2, p.muted_fg);
            if let Some(bt) = all {
                let br = Rect::from_center_size(pos2(top.right() - 12.0 - bw / 2.0, top.center().y), vec2(bw, Size::Sm.height()));
                self.hits.insert("brief_conclude".into(), br);
                if place(ui, br, ("all", &b.day), bt).clicked() {
                    out.send.extend(v.conclude_all_now(b, en, now, now_ms as u64));
                    v.focus = None;
                }
            }
            ui.painter().hline(top.x_range(), top.bottom(), Stroke::new(1.0, p.border));
            // the rows, laid out by hand under the head (as "Precisa de você"'s), each one its own rect
            let (mut undo, mut act): (bool, Option<(String, bool)>) = (false, None);
            {
                let lw = w - 2.0;
                let mut y = top.bottom();
                for (i, (d, did)) in list.iter().enumerate() {
                    if let Some(did) = did {
                        // its receipt in its place: "✓ Review #1308  Concluída        ↶ Desfazer"
                        let r = Rect::from_min_size(pos2(bx.left() + 1.0, y), vec2(lw, receipt_h));
                        y += receipt_h;
                        if i > 0 {
                            ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, p.border));
                        }
                        ui.painter().rect_filled(r.shrink2(vec2(0.0, 0.5)), 0.0, p.success.gamma_multiply(0.06));
                        let kept = *did == Did::Kept;
                        icons::paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 19.0, r.center().y), Vec2::splat(14.0)), if kept { Icon::X } else { Icon::Check }, 14.0, if kept { p.muted_fg } else { p.success });
                        let ub = Button::new(say(en, "Desfazer")).variant(Variant::Ghost).size(Size::Xs).leading(Icon::ReplyBack).color(p.muted_fg);
                        let uw = ub.measure(ui).x;
                        let ur = Rect::from_center_size(pos2(r.right() - 8.0 - uw / 2.0, r.center().y), vec2(uw, Size::Xs.height()));
                        let word = ui.painter().layout_no_wrap(say(en, if kept { "Mantida aberta" } else { "Concluída" }).into(), crate::ds::body(crate::ds::weight::REGULAR), p.muted_fg);
                        let tg = galley(ui, d.title.clone(), crate::ds::body(crate::ds::weight::MEDIUM), p.foreground, ur.left() - 16.0 - word.size().x - (r.left() + 32.0));
                        let tw = tg.size().x;
                        ui.painter().galley(pos2(r.left() + 32.0, r.center().y - tg.size().y / 2.0), tg, p.foreground);
                        ui.painter().galley(pos2(r.left() + 32.0 + tw + 8.0, r.center().y - word.size().y / 2.0), word, p.muted_fg);
                        self.hits.insert("brief_done_receipt".into(), r);
                        self.hits.insert("brief_done_undo".into(), ur);
                        if place(ui, ur, ("undo", &d.key), ub).clicked() {
                            undo = true;
                        }
                        continue;
                    }
                    let r = Rect::from_min_size(pos2(bx.left() + 1.0, y), vec2(lw, row_h));
                    y += row_h;
                    if i > 0 {
                        ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, p.border));
                    }
                    let focused = v.focus.as_deref() == Some(d.key.as_str());
                    let hovered = ui.rect_contains_pointer(r);
                    if hovered || focused {
                        ui.painter().rect_filled(r.shrink2(vec2(0.0, 0.5)), 0.0, theme::mix(p.card, p.accent, 0.4));
                    }
                    // ✓ and ×, on hover or focus (web IconButton, 28 px)
                    let check = Rect::from_center_size(pos2(r.right() - 8.0 - 28.0 - 2.0 - 14.0, r.center().y), Vec2::splat(28.0));
                    let keep = Rect::from_center_size(pos2(r.right() - 8.0 - 14.0, r.center().y), Vec2::splat(28.0));
                    let opener = Rect::from_min_max(r.min, pos2(if hovered || focused { check.left() - 4.0 } else { r.right() }, r.bottom()));
                    let resp = ui.interact(opener, egui::Id::new(("brief_done_open", &d.key)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                    let icon = self.rooms.iter().find(|x| x.room_id == d.book).and_then(|x| x.icon);
                    let tile = Rect::from_center_size(pos2(r.left() + 20.0, r.center().y), Vec2::splat(16.0));
                    crate::avatar::paint_room(ui.ctx(), ui.painter(), tile, &d.room, 4.0, icon.map(|ic| (d.book.as_str(), ic)));
                    let tx = tile.right() + 10.0;
                    let tw = (if hovered || focused { check.left() - 8.0 } else { r.right() - 12.0 }) - tx;
                    let t1 = galley(ui, d.title.clone(), crate::ds::body(crate::ds::weight::REGULAR), p.foreground, tw);
                    let t2 = galley(ui, format!("{} · {}", proof_text(d, en), d.room), crate::ds::meta(), p.muted_fg, tw);
                    ui.painter().galley(pos2(tx, r.center().y - 18.0), t1, p.foreground);
                    ui.painter().galley(pos2(tx, r.center().y + 2.0), t2, p.muted_fg);
                    self.hits.insert(format!("brief_done_{i}"), r);
                    if focused {
                        ui.painter().rect_stroke(r.shrink(1.5), radius::SM, Stroke::new(2.0, p.foreground.gamma_multiply(0.6)), egui::StrokeKind::Inside);
                    }
                    if resp.clicked() {
                        out.open = Some(open(Row::Done(d)));
                    }
                    if hovered || focused {
                        for (rect, icon, color, tip, conclude, hit) in [
                            (check, Icon::Check, p.success, say(en, "Concluir"), true, "brief_done_conclude"),
                            (keep, Icon::X, p.muted_fg, say(en, "Não fechar"), false, "brief_done_keep"),
                        ] {
                            let br = ui.interact(rect, egui::Id::new((hit, &d.key)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                            if br.hovered() {
                                ui.painter().rect_filled(rect, radius::MD, p.accent);
                            }
                            icons::paint(ui.painter(), rect, icon, 16.0, color);
                            self.hits.insert(format!("{hit}_{i}"), rect);
                            if crate::ds::tooltip::DsTooltip::ds_tooltip(br, tip).clicked() {
                                act = Some((d.key.clone(), conclude));
                            }
                        }
                    }
                }
            }
            if undo {
                v.undo();
            }
            if let Some((key, conclude)) = act {
                if let Some(d) = b.done.iter().find(|d| d.key == key) {
                    let sent = if conclude { v.conclude_at(Row::Done(d), en, now, true) } else { v.keep(Row::Done(d), en, now, true) };
                    out.send.extend(sent);
                    v.focus = None;
                }
            }
            boxed(ui, bx, p);
            // the keys, in a quiet line under the box: E concluir · M manter aberta · ↵ abrir · J K andar (web: the
            // summary's gap-2.5 less the keys' -mt-1, 6 px)
            ui.add_space(6.0);
            let (hint, _) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
            let mut x = hint.left() + 2.0;
            for (caps, word) in [(&["E"][..], "concluir"), (&["M"][..], "manter aberta"), (&["↵"][..], "abrir"), (&["J", "K"][..], "andar")] {
                for k in caps {
                    let kr = Rect::from_min_size(pos2(x, hint.center().y - 8.0), vec2(16.0, 16.0));
                    kbd(ui.painter(), kr, k, p.muted_fg, p.border);
                    x += 20.0;
                }
                let g = ui.painter().layout_no_wrap(say(en, word).into(), crate::ds::meta(), p.muted_fg);
                let gw = g.size().x;
                ui.painter().galley(pos2(x, hint.center().y - g.size().y / 2.0), g, p.muted_fg);
                x += gw + 12.0;
            }
            self.hits.insert("brief_done_keys".into(), hint);
            ui.add_space(10.0);
        }
        // each stuck thread, with "Lembrar {nome}" and its confirm
        for (i, &s) in g.stuck.iter().enumerate() {
            let asking = v.asking.as_deref() == Some(s.key.as_str());
            let row_h = 56.0;
            let text = s.who.as_ref().map(|who| remind_text(who, en)).unwrap_or_default();
            let lead = say(en, "Enviar na thread:");
            // the confirm: "Enviar na thread: <line>" wraps before Cancelar / Enviar
            let (cancel, send) = (Button::new(say(en, "Cancelar")).variant(Variant::Ghost).size(Size::Sm).enabled(!v.sending), Button::new(say(en, "Enviar")).size(Size::Sm).enabled(!v.sending));
            let (cw, sw) = (cancel.measure(ui).x, send.measure(ui).x);
            let confirm_text = if asking {
                let mut job = LayoutJob::default();
                job.append(&format!("{lead} "), 0.0, TextFormat::simple(crate::ds::body(crate::ds::weight::REGULAR), p.muted_fg));
                job.append(&text, 0.0, TextFormat::simple(crate::ds::body(crate::ds::weight::REGULAR), p.foreground));
                job.wrap.max_width = (w - 24.0 - cw - sw - 16.0).max(80.0);
                Some(ui.fonts_mut(|f| f.layout_job(job)))
            } else {
                None
            };
            let confirm_h = confirm_text.as_ref().map_or(0.0, |g| g.size().y.max(28.0) + 16.0);
            let (bx, _) = ui.allocate_exact_size(vec2(w, row_h + confirm_h), Sense::hover());
            ui.painter().rect_filled(bx, radius::SURFACE, p.card);
            let top = Rect::from_min_size(bx.min, vec2(w, row_h));
            let mark = Rect::from_center_size(pos2(top.left() + 28.0, top.center().y), Vec2::splat(32.0));
            ui.painter().rect_filled(mark, radius::CONTROL, p.warning.gamma_multiply(0.12));
            icons::paint(ui.painter(), mark, Icon::Clock, 16.0, p.warning);
            let remind = s.who.as_ref().filter(|_| !asking).map(|who| Button::new(sayf(en, "Lembrar {name}", &[("name", &who.name)])).variant(Variant::Outline).size(Size::Sm));
            let rw = remind.as_ref().map_or(0.0, |bt| bt.measure(ui).x);
            let text_l = mark.right() + 12.0;
            let text_r = top.right() - 12.0 - if rw > 0.0 { rw + 12.0 } else { 0.0 };
            let tr_ = Rect::from_min_max(pos2(text_l, top.top() + 6.0), pos2(text_r, top.bottom() - 6.0));
            let tresp = ui.interact(tr_, egui::Id::new(("brief_stuck", &s.key)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            let t1 = galley(ui, format!("{} · {}", s.title, sayf(en, "parada há {t}", &[("t", &ago_at(s.since, now_ms))])), crate::ds::body(crate::ds::weight::MEDIUM), p.foreground, text_r - text_l);
            let sub = format!(
                "{}{}",
                s.who.as_ref().map(|who| sayf(en, "espera {name}", &[("name", &who.name)])).unwrap_or_default(),
                s.line.as_ref().map(|l| format!(" · {}: {l}", say(en, "você"))).unwrap_or_default()
            );
            let t2 = galley(ui, sub, crate::ds::meta(), p.muted_fg, text_r - text_l);
            ui.painter().galley(pos2(text_l, top.center().y - 17.0), t1, p.foreground);
            ui.painter().galley(pos2(text_l, top.center().y + 2.0), t2, p.muted_fg);
            self.hits.insert(format!("brief_stuck_{i}"), tr_);
            if tresp.clicked() {
                out.open = Some(open(Row::Stuck(s)));
            }
            if let Some(bt) = remind {
                let br = Rect::from_center_size(pos2(top.right() - 12.0 - rw / 2.0, top.center().y), vec2(rw, Size::Sm.height()));
                self.hits.insert(format!("brief_remind_{i}"), br);
                if place(ui, br, ("remind", &s.key), bt).clicked() {
                    (v.asking, v.error) = (Some(s.key.clone()), None);
                }
            }
            if let (Some(gal), Some(who)) = (confirm_text, s.who.as_ref()) {
                let c = Rect::from_min_max(pos2(bx.left(), top.bottom()), bx.max);
                ui.painter().with_clip_rect(c.shrink2(vec2(1.0, 0.0)).with_max_y(c.bottom() - 1.0)).rect_filled(c, egui::CornerRadius { nw: 0, ne: 0, sw: radius::SURFACE as u8, se: radius::SURFACE as u8 }, theme::mix(p.card, p.muted, 0.4));
                ui.painter().hline(c.x_range(), c.top(), Stroke::new(1.0, p.border));
                ui.painter().galley(pos2(c.left() + 12.0, c.center().y - gal.size().y / 2.0), gal, p.foreground);
                let sr = Rect::from_center_size(pos2(c.right() - 12.0 - sw / 2.0, c.center().y), vec2(sw, Size::Sm.height()));
                let cr = Rect::from_center_size(pos2(sr.left() - 4.0 - cw / 2.0, c.center().y), vec2(cw, Size::Sm.height()));
                self.hits.insert("brief_remind_send".into(), sr);
                self.hits.insert("brief_remind_cancel".into(), cr);
                if place(ui, cr, ("cancel", &s.key), cancel).clicked() {
                    v.asking = None;
                }
                if place(ui, sr, ("send", &s.key), send).clicked() && !v.sending {
                    let op = Op::Remind { book: s.book.clone(), thread: s.thread.clone(), text: text.clone() };
                    out.remind = Some((s.key.clone(), s.title.clone(), who.name.clone(), op));
                }
            }
            boxed(ui, bx, p);
            ui.add_space(10.0);
        }
        // Triar agora (T) · N itens · uns M min
        let queue = triage_rows(b, &v.local.gone).len();
        if queue > 0 {
            // the summary's gap (10, above) and the row's pt-0.5, as the web: never flush against the box over it
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let label = say(en, "Triar agora");
                // web SmartBrief: Button sm, its list icon and a kbd "T"
                let resp = ui.add(crate::ds::button::Button::new(label).size(crate::ds::button::Size::Sm).leading(Icon::List).kbd("T"));
                let r = resp.rect;
                self.hits.insert("brief_triage".into(), r);
                if resp.clicked() {
                    out.start = true;
                }
                let m = triage_minutes(queue).to_string();
                let meta = if queue == 1 { sayf(en, "1 item · uns {m} min", &[("m", &m)]) } else { sayf(en, "{n} itens · uns {m} min", &[("n", &queue.to_string()), ("m", &m)]) };
                ui.label(egui::RichText::new(meta).font(crate::ds::meta()).color(p.muted_fg));
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn brief_triage(&mut self, ui: &mut egui::Ui, v: &mut View, b: &Brief, w: f32, until: i64, en: bool, now: Instant, now_ms: i64, out: &mut Out, p: &Palette) {
        // the receipts: one line per row that left
        for r in v.local.receipts.clone() {
            let (rr, _) = ui.allocate_exact_size(vec2(w, 22.0), Sense::hover());
            let (icon, color) = match r.did {
                Did::Snoozed => (Icon::Clock, p.muted_fg),
                Did::Replied => (Icon::CornerDownRight, p.muted_fg),
                Did::Done => (Icon::Check, p.success),
                Did::Reminded => (Icon::Check, p.muted_fg),
                Did::Kept => (Icon::X, p.muted_fg),
            };
            icons::paint(ui.painter(), Rect::from_center_size(pos2(rr.left() + 7.0, rr.center().y), Vec2::splat(14.0)), icon, 14.0, color);
            let did = ui.painter().layout_no_wrap(did_text(&r, en), crate::ds::body(crate::ds::weight::REGULAR), p.muted_fg);
            let tg = galley(ui, r.title.clone(), crate::ds::body(crate::ds::weight::MEDIUM), p.foreground, w - 22.0 - 8.0 - did.size().x);
            let x = rr.left() + 22.0;
            let tw = tg.size().x;
            ui.painter().galley(pos2(x, rr.center().y - tg.size().y / 2.0), tg, p.foreground);
            ui.painter().galley(pos2(x + tw + 8.0, rr.center().y - did.size().y / 2.0), did, p.muted_fg);
        }
        if !v.local.receipts.is_empty() {
            ui.add_space(4.0);
        }
        let Some((row, index)) = current(b, &v.local) else {
            // the end: one quiet line, as a receipt
            let left = triage_rows(b, &v.local.gone).len();
            let words = end_line(receipt_counts(&v.local.receipts), left, en);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                icons::paint(ui.painter(), r, Icon::Check, 14.0, p.success);
                let head = if left > 0 { say(en, "Fim da triagem") } else { say(en, "Tudo em dia") };
                let hr = ui.label(egui::RichText::new(head).font(crate::ds::body(crate::ds::weight::MEDIUM)).color(p.foreground));
                self.hits.insert("brief_end".into(), hr.rect);
                ui.label(egui::RichText::new(format!("· {words}")).font(crate::ds::body(crate::ds::weight::REGULAR)).color(p.muted_fg));
                let back = ui.add(egui::Label::new(egui::RichText::new(say(en, "voltar ao resumo")).underline().color(p.muted_fg)).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand);
                self.hits.insert("brief_back".into(), back.rect);
                if back.clicked() {
                    v.local.triage = None;
                }
            });
            return;
        };
        let of = v.local.triage.as_ref().map_or(0, |t| t.keys.len());
        let at = index + 1;
        // the thread of the row on screen and of the next one, and every row's Agora paragraph (triage_thread.rs)
        let ctx = ui.ctx().clone();
        let queue: Vec<Row> = v.local.triage.as_ref().map(|t| t.keys.iter().filter_map(|k| self::row(b, k)).collect()).unwrap_or_default();
        self.brief.preview.want_peeks(&queue.iter().map(|r| (r.book().to_string(), r.thread().to_string())).collect::<Vec<_>>(), &ctx);
        self.brief.preview.want(row.book(), row.thread(), row.room(), &ctx);
        let next = v.local.triage.as_ref().and_then(|t| t.keys.iter().skip(index + 1).filter(|k| !v.local.gone.contains(k)).find_map(|k| self::row(b, k)));
        if let Some(n) = next {
            self.brief.preview.want(n.book(), n.thread(), n.room(), &ctx);
        }
        let agora = self.brief.preview.summary(row.book(), row.thread()).map(str::to_string);
        // the row's card: room · what to do, the progress; the title and its line (the thread's Agora paragraph when
        // the server has one); the thread; the keys
        let line = agora.clone().or(match row {
            Row::Need(n) => n.line.as_ref().map(|l| format!("{}{l}", n.who.as_ref().map(|w| format!("{w}: ")).unwrap_or_default())),
            Row::Stuck(s) => Some(format!(
                "{}{}",
                s.who.as_ref().map(|who| sayf(en, "espera {name}", &[("name", &who.name)])).unwrap_or_default(),
                s.line.as_ref().map(|l| format!(" · {}: {l}", say(en, "você"))).unwrap_or_default()
            ))
            .filter(|s| !s.is_empty()),
            // a "parece concluída": why, as a green pill under the title (drawn below)
            Row::Done(_) => None,
        });
        let proof = if let Row::Done(d) = row { Some(proof_text(d, en)) } else { None };
        let line_g = line.map(|l| {
            let mut job = LayoutJob::simple(l, crate::ds::body(crate::ds::weight::REGULAR), if agora.is_some() { p.foreground } else { p.muted_fg }, w - 32.0);
            job.wrap.max_rows = if agora.is_some() { 5 } else { 3 };
            ui.fonts_mut(|f| f.layout_job(job))
        });
        let title_g = {
            let mut job = LayoutJob::simple(row.title().to_string(), crate::ds::font(crate::ds::text::BASE.size, crate::ds::weight::SEMIBOLD), p.foreground, w - 32.0);
            job.wrap.max_rows = 2;
            ui.fonts_mut(|f| f.layout_job(job))
        };
        let head_h = 32.0;
        let body_h = 8.0 + title_g.size().y + line_g.as_ref().map_or(0.0, |g| 4.0 + g.size().y) + if proof.is_some() { 8.0 + 20.0 } else { 0.0 } + 12.0;
        let foot_h = 40.0;
        // the card stays whole on screen: the thread takes at most 40 % of the window
        let most = (ctx.content_rect().height() * 0.4).clamp(200.0, 400.0);
        let thread_h = crate::triage_thread::panel_height(self.brief.preview.shown(row.book(), row.thread()), most);
        let (card, _) = ui.allocate_exact_size(vec2(w, head_h + body_h + thread_h + foot_h), Sense::hover());
        self.hits.insert("brief_card".into(), card);
        // a card: rounded-surface, shadow-edge (web SmartBrief)
        let edge = crate::ds::elevation::edge(crate::ds::is_dark(ui.ctx()), crate::ds::colors(ui.ctx()));
        for s in crate::ds::elevation::surface(card, radius::SURFACE, p.card, None, &edge) {
            ui.painter().add(s);
        }
        let hy = card.top() + 12.0 + 8.0;
        let icon = self.rooms.iter().find(|x| x.room_id == row.book()).and_then(|x| x.icon);
        let tile = Rect::from_center_size(pos2(card.left() + 16.0 + 8.0, hy), Vec2::splat(16.0));
        crate::avatar::paint_room(ui.ctx(), ui.painter(), tile, row.room(), 4.0, icon.map(|ic| (row.book(), ic)));
        let prog = ui.painter().layout_no_wrap(sayf(en, "{i} de {n}", &[("i", &at.to_string()), ("n", &of.to_string())]), crate::ds::meta(), p.muted_fg);
        let px = card.right() - 16.0 - prog.size().x;
        self.hits.insert("brief_progress".into(), Rect::from_min_size(pos2(px, hy - prog.size().y / 2.0), prog.size()));
        ui.painter().galley(pos2(px, hy - prog.size().y / 2.0), prog, p.muted_fg);
        let bar = Rect::from_min_max(pos2(px - 8.0 - 96.0, hy - 2.0), pos2(px - 8.0, hy + 2.0));
        ui.painter().rect_filled(bar, radius::FULL, theme::mix(p.card, p.foreground, 0.1));
        let fill = bar.width() * at as f32 / of.max(1) as f32;
        ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2(fill, bar.height())), 2.0, p.foreground);
        let what = match row {
            Row::Need(n) => verb(n.verb, en).to_string(),
            Row::Done(_) => say(en, "parece concluída").to_string(),
            Row::Stuck(_) => sayf(en, "parada há {t}", &[("t", &ago_at(row.since(), now_ms))]),
        };
        let hg = galley(ui, format!("{} · {what}", row.room()), crate::ds::meta(), p.muted_fg, bar.left() - 8.0 - (tile.right() + 8.0));
        ui.painter().galley(pos2(tile.right() + 8.0, hy - hg.size().y / 2.0), hg, p.muted_fg);
        let mut y = card.top() + head_h + 8.0;
        let th = title_g.size().y;
        ui.painter().galley(pos2(card.left() + 16.0, y), title_g, p.foreground);
        y += th;
        if let Some(g) = line_g {
            let color = if agora.is_some() { p.foreground } else { p.muted_fg };
            ui.painter().galley(pos2(card.left() + 16.0, y + 4.0), g, color);
        }
        if let Some(text) = proof {
            let pg = galley(ui, text, crate::ds::font(crate::ds::META, crate::ds::weight::MEDIUM), p.success, w - 64.0);
            let pr = Rect::from_min_size(pos2(card.left() + 16.0, y + 8.0), vec2(6.0 + 12.0 + 4.0 + pg.size().x + 8.0, 20.0));
            ui.painter().rect_filled(pr, radius::SM, p.success.gamma_multiply(0.12));
            icons::paint(ui.painter(), Rect::from_center_size(pos2(pr.left() + 12.0, pr.center().y), Vec2::splat(12.0)), Icon::Check, 12.0, p.success);
            ui.painter().galley(pos2(pr.left() + 22.0, pr.center().y - pg.size().y / 2.0), pg, p.success);
            self.hits.insert("brief_card_proof".into(), pr);
        }
        let foot = Rect::from_min_max(pos2(card.left(), card.bottom() - foot_h), card.max);
        // the thread, between the row and its keys (web: the panel beside the item)
        let panel = Rect::from_min_max(pos2(card.left() + 1.0, foot.top() - thread_h), pos2(card.right() - 1.0, foot.top()));
        ui.painter().hline(card.x_range(), panel.top(), Stroke::new(1.0, p.border));
        self.hits.insert("triage_thread".into(), panel);
        if self.triage_thread_ui(ui, panel, row.book(), row.thread(), en, p) {
            out.open = Some((row.book().to_string(), row.thread().to_string()));
        }
        ui.painter().with_clip_rect(foot).rect_filled(card.shrink(1.0), radius::SURFACE, theme::mix(p.card, p.muted, 0.4));
        ui.painter().hline(foot.x_range(), foot.top(), Stroke::new(1.0, p.border));
        let mut x = foot.left() + 8.0;
        let mut pressed = None;
        // a "parece concluída": E Concluir, M Manter aberta, ↵ Abrir; the others: E Concluir, S Adiar, R Responder
        let keys: [(&str, &'static str, Key, bool); 4] = if matches!(row, Row::Done(_)) {
            [("E", "Concluir", Key::E, true), ("M", "Manter aberta", Key::M, false), ("↵", "Abrir", Key::Enter, false), ("J", "Próxima", Key::J, false)]
        } else {
            [("E", "Concluir", Key::E, true), ("S", "Adiar", Key::S, false), ("R", "Responder", Key::R, false), ("J", "Próxima", Key::J, false)]
        };
        let c = crate::ds::colors(ui.ctx());
        let mut key_button = |ui: &mut egui::Ui, x: f32, k: &str, label: &str, strong: bool, id: &str| -> (f32, bool) {
            let font = crate::ds::font(crate::ds::META, if strong { crate::ds::weight::SEMIBOLD } else { crate::ds::weight::REGULAR });
            let color = if strong { p.foreground } else { p.muted_fg };
            let lg = ui.painter().layout_no_wrap(label.into(), font, color);
            let kw = (ui.painter().layout_no_wrap(k.into(), crate::ds::font(crate::ds::text::XS2.size, crate::ds::weight::REGULAR), color).size().x + 8.0).max(16.0);
            let r = Rect::from_min_size(pos2(x, foot.center().y - 12.0), vec2(8.0 + kw + 6.0 + lg.size().x + 8.0, 24.0));
            let resp = ui.interact(r, egui::Id::new(("brief_key", id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.hovered() {
                ui.painter().rect_filled(r, radius::FULL, c.accent);
            }
            kbd(ui.painter(), Rect::from_min_size(pos2(r.left() + 8.0, r.center().y - 8.0), vec2(kw, 16.0)), k, p.muted_fg, p.border);
            ui.painter().galley(pos2(r.left() + 8.0 + kw + 6.0, r.center().y - lg.size().y / 2.0), lg, color);
            self.hits.insert(format!("brief_key_{}", id), r);
            (r.width(), resp.clicked())
        };
        for (k, label, key, strong) in keys {
            let (bw, clicked) = key_button(ui, x, k, say(en, label), strong, k);
            x += bw + 4.0;
            if clicked {
                pressed = Some(key);
            }
        }
        // esc Parar, at the end
        {
            let font = crate::ds::meta();
            let lg = ui.painter().layout_no_wrap(say(en, "Parar").into(), font.clone(), p.muted_fg);
            let kg = ui.painter().layout_no_wrap("esc".into(), crate::ds::font(crate::ds::text::XS2.size, crate::ds::weight::REGULAR), p.muted_fg);
            let kw = kg.size().x + 8.0;
            let wdt = 8.0 + kw + 6.0 + lg.size().x + 8.0;
            let ex = foot.right() - 8.0 - wdt;
            if ex > x {
                let (_, clicked) = key_button(ui, ex, "esc", say(en, "Parar"), false, "esc");
                if clicked {
                    pressed = Some(Key::Esc);
                }
            }
        }
        boxed(ui, card, p);
        if let Some(k) = pressed {
            let (send, open) = v.act(b, k, until, en, now);
            out.send.extend(send);
            if let Some(r) = open {
                out.open = Some((r.book().to_string(), r.thread().to_string()));
            }
        }
    }
}
