//! chat's summary of the day in the smart Inbox (decocms/chat#1355, v5 in #1674: shared/inboxBrief.ts,
//! web/features/smart-inbox/SmartBrief.svelte and brief.ts; approved mock v5, Pamela m7690, deco.chat thread 2ab5c1c0).
//! When you open your Inbox the server posts it there as chat (author "ai", shown as @vibe here), once a day, and edits
//! the same message when its data changes. The message carries a plain native card (one link per row) for clients that
//! don't know it, and the summary itself in the card's state (`inbox_brief`): this module reads that state and draws it
//! as the web does, in place of the card and the message's text.
//!
//! - The greeting with the counts ("Bom dia, Ana. **4 precisam de você**, 2 parecem concluídas e 1 está parada.").
//! - "Triar agora" (T) on top, in its own box, with "N itens · uns X min · opcional": the triage's focus mode over the
//!   room (triage_focus.rs).
//! - Every box at once, each one short, with its own "+N mais": "Precisa de você" (3 rows), "Parecem concluídas" (2,
//!   with "Concluir todas") and "Paradas" (2, with "Lembrar"). Each row is the room's icon, the title, and "verbo · há X"
//!   under it; a click opens the thread. A thread you dismissed that came back says why ("voltou: seu agent pede ok",
//!   `back`).
//! - Hover (or J/K focus) on a row of "Precisa de você" shows Concluir (E), Adiar até amanhã 9h (S) and Dispensar até
//!   precisar de você (D), each with its key in the tooltip; on "Parecem concluídas", ✓ (E) and Não fechar (M). Every
//!   action goes to the server at once, with no "Desfazer"; the row leaves now, and a refusal brings it back with its
//!   error. "Feito aqui: …" counts what you did here.
//! - Dispensar is yours only (the room command `thread.dismiss` with `private: true`, no line in the room); it comes
//!   back when someone needs you there. A room's main has no dismissal: its waits are cleared instead
//!   (`resolve-many`), and the next ask brings it back.
//! - "Dispensar N paradas…" at the foot of "Precisa de você", only when the server offers rows (`sweep`), opens a list
//!   in place: each row checked, with why ("você leu e seguiu em frente"…); uncheck what stays and "Dispensar N".
//! - The triage's end in place: "Tudo em dia" (Dex, "X de Y triados em M min", the counts, "O que vem agora" and
//!   "Voltar ao resumo"), one line once it was seen; stopped midway, "X de Y · faltam N", the rows still left, "Feito:
//!   …" and "Continuar (N)" (T).
//!
//! The routes are the web's (no new endpoint): Concluir = `POST /api/books/<id>/threads/<epic>/done` for each thread
//! (404: done already) and `POST /api/waits/resolve-many` for its waits; Adiar = `POST /api/smart-inbox/snooze
//! {book_id, thread, until}` (tomorrow 9:00 here); Não fechar / Manter aberta = `POST /api/smart-inbox/keep {book_id,
//! thread}`; Dispensar = the room command `thread.dismiss {id, private: true, via, client_id}` (a main: resolve-many);
//! Lembrar = the room command `msg` in that thread, as the person.
//!
//! The text is in this module's own table (`COPY`, as the web's inboxBrief.ts `T`), not in i18n.rs: the count phrases
//! ("{n} precisam de você") are also keys of the asks' foot line in another open PR (#232), and one key twice in
//! i18n.rs' table fails its test once both land.
//!
//! `DECO_BRIEF=triage|triage-top|triage-done|triage-back|triage-dismiss|triage-snooze|triage-reply|end|end-all|
//! end-line|sweep|remind|gap` opens the newest summary in that state, the triage's in its focus mode (screenshots:
//! scripts/screenshots.sh `brief*`).

use crate::App;
use crate::ds::button::{Button, Size, Variant};
use crate::ds::radius;
use crate::ds::tooltip::DsTooltip;
use crate::icons::{self, Icon};
use crate::theme::{self, Palette};
use chrono::{TimeZone, Timelike};
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Color32, FontId, Rect, Sense, Stroke, Vec2, pos2, vec2};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

/// The key of the summary in its message's card state (inboxBrief.ts BRIEF_STATE_KEY).
pub const STATE_KEY: &str = "inbox_brief";
/// How many rows each box shows before its "+N mais" (web brief.ts BOX_ROWS; mock v5: every box at once, each short).
pub const NEEDS_ROWS: usize = 3;
pub const DONE_ROWS: usize = 2;
pub const STUCK_ROWS: usize = 2;
/// The widest the summary gets (web max-w-[40rem]).
const MAX_W: f32 = 640.0;
/// A box's head (web min-h-9), a row (min-h-11 with two lines), "+N mais" (py-2.5).
const HEAD_H: f32 = 36.0;
const ROW_H: f32 = 50.0;
const MORE_H: f32 = 38.0;

// ---- the summary, as the server keeps it ----

/// What a row asks of you. do and confirm: a broadcast to mark done or read. An unknown one (a newer server) reads as
/// "responder", so the summary still shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verb {
    Decide,
    Approve,
    Review,
    Do,
    Confirm,
    Reply,
    #[serde(other)]
    Other,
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
    /// You dismissed it and it came back: why (inboxBrief.ts BriefBack: mention, agent, review, task, reminder,
    /// broadcast), for "voltou: …".
    #[serde(default)]
    pub back: Option<String>,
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

/// A row "Dispensar N paradas…" offers (inboxBrief.ts BriefSweep): why (read, moved, resolved) and the waits it clears
/// on a room's main.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Sweep {
    pub key: String,
    pub book: String,
    pub room: String,
    pub thread: String,
    pub title: String,
    #[serde(deserialize_with = "ms")]
    pub since: i64,
    pub verb: Verb,
    #[serde(default)]
    pub why: String,
    #[serde(default)]
    pub refs: Vec<String>,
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
    /// "Dispensar N paradas…": the rows the server's rule offers (also past the card's 12), oldest first. Absent on a
    /// summary from before it.
    #[serde(default)]
    pub sweep: Vec<Sweep>,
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
    /// The waits a row clears (only what needs you has them).
    pub fn refs(self) -> Vec<String> {
        if let Row::Need(n) = self { n.refs.clone() } else { vec![] }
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
    // "Dispensar N paradas…" also reaches rows past the card's 12: they leave the count too
    let beyond = b.sweep.iter().filter(|s| out(&s.key) && !b.needs.iter().any(|n| n.key == s.key)).count();
    let total = Total {
        needs: left(b.total.needs, needs.len(), b.needs.len()).saturating_sub(beyond),
        done: left(b.total.done, done.len(), b.done.len()),
        stuck: left(b.total.stuck, stuck.len(), b.stuck.len()),
    };
    Groups { needs, done, stuck, total }
}

/// "Dispensar N paradas…": the rows the summary offers that are still here (brief.ts sweepRows).
pub fn sweep_rows<'a>(b: &'a Brief, gone: &[String]) -> Vec<&'a Sweep> {
    b.sweep.iter().filter(|s| !gone.contains(&s.key)).collect()
}

/// The triage's rows, most urgent first: what needs you, then what looks done (E concluir, M manter aberta), then what
/// is stuck.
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
    /// "Dispensar até precisar de você": out of your Inbox, yours only, until someone needs you there.
    Dismissed,
}

/// A row that left: its receipt line, and what the end counts.
#[derive(Clone, Debug, PartialEq)]
pub struct Receipt {
    pub key: String,
    pub title: String,
    pub did: Did,
    /// "Concluir N" / "Dispensar N": how many.
    pub n: Option<usize>,
    /// Whom "Lembrar" called.
    pub who: Option<String>,
    /// "Adiar" in the triage: until when (ms).
    pub until: Option<i64>,
}

impl Receipt {
    pub(crate) fn new(key: &str, title: &str, did: Did) -> Self {
        Receipt { key: key.into(), title: title.into(), did, n: None, who: None, until: None }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub done: usize,
    pub snoozed: usize,
    /// A reminder counts as a reply.
    pub replied: usize,
    pub dismissed: usize,
    pub kept: usize,
}

pub fn receipt_counts(receipts: &[Receipt]) -> Counts {
    let sum = |dids: &[Did]| receipts.iter().filter(|r| dids.contains(&r.did)).map(|r| r.n.unwrap_or(1)).sum();
    Counts {
        done: sum(&[Did::Done]),
        snoozed: sum(&[Did::Snoozed]),
        replied: sum(&[Did::Replied, Did::Reminded]),
        dismissed: sum(&[Did::Dismissed]),
        kept: sum(&[Did::Kept]),
    }
}

/// The last triage (brief.ts `local.last`): its keys when it first started (for "X de Y"), when (ms) and how long it
/// took (minutes, at its exit).
#[derive(Clone, Debug, PartialEq)]
pub struct Last {
    pub keys: Vec<String>,
    pub started: i64,
    pub took: Option<i64>,
}

/// What a summary keeps on this device while the app runs (per message): what left, the receipts, whether it shows the
/// triage's end, the last triage, and whether "Tudo em dia" was seen (one line from then on).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Local {
    pub gone: Vec<String>,
    pub receipts: Vec<Receipt>,
    pub end: bool,
    pub last: Option<Last>,
    pub end_seen: bool,
}

/// A thread to mark done (or dismiss), with the waits it clears.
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
    /// The triage's reply: the room composer's `msg` (outbox.rs `Item::command`, its client_id), as the person.
    Reply { book: String, cmd: Value },
    /// "Não fechar": not offered as done again until a newer line.
    Keep { book: String, thread: String },
    /// "Dispensar até precisar de você": `thread.dismiss` with `private: true` on a thread; on a room's main, its waits
    /// cleared. `via`: row, triage or sweep (the server's analytics only).
    Dismiss { rows: Vec<DoneRow>, via: &'static str },
    /// A done thread open again (the room command `epic.status doing`, as the sidebar's "Reabrir thread"): the triage's
    /// other action on an item it concluded (triage_focus.rs).
    Reopen { book: String, thread: String },
    /// One after the other: what the triage takes back, then its new action.
    Many(Vec<Op>),
}

/// An action on the summary's rows: its rows left already (with their receipts), and its requests go now; a refusal
/// brings them back with `failed`.
#[derive(Clone, Debug, PartialEq)]
pub struct Act {
    pub keys: Vec<String>,
    pub receipts: Vec<Receipt>,
    pub op: Op,
    pub failed: &'static str,
}

/// A key the summary takes: T opens the triage (or "Continuar"; triage_focus.rs has its own keys); over the rows of
/// "Precisa de você" and "Parecem concluídas" J and K move, E concludes, S snoozes and D dismisses what needs you, M
/// keeps open what looks done, Enter opens, Esc lets go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    T,
    E,
    S,
    D,
    M,
    J,
    K,
    Enter,
    Esc,
}

/// One summary on screen: its local state and what is open.
#[derive(Debug, Default)]
pub struct View {
    pub local: Local,
    /// "+N mais" opened: needs, done, stuck.
    pub more: [bool; 3],
    /// The row the keys act on (J/K), by key.
    pub focus: Option<String>,
    /// The stuck row whose "Lembrar" asks to confirm.
    pub asking: Option<String>,
    /// "Enviar" on its way.
    pub sending: bool,
    /// The action that failed ("Não deu para concluir."…), under the summary.
    pub error: Option<&'static str>,
    /// "Dispensar N paradas…" open, and the rows checked there.
    pub sweeping: bool,
    pub picked: Vec<String>,
    /// "Tudo em dia" was drawn as its card: once you leave the Inbox it is one line.
    pub end_shown: bool,
    /// `DECO_BRIEF` ran.
    preset: bool,
}

impl View {
    /// The rows leave now with their receipts; the request goes at once (no undo, mock v5).
    fn act(&mut self, keys: Vec<String>, receipts: Vec<Receipt>, op: Op, failed: &'static str) -> Act {
        self.error = None;
        self.local.gone.extend(keys.iter().cloned());
        self.local.receipts.extend(receipts.iter().cloned());
        Act { keys, receipts, op, failed }
    }

    /// The server refused: the rows and their receipts come back.
    pub fn put_back(&mut self, keys: &[String], receipts: &[Receipt]) {
        self.local.gone.retain(|k| !keys.contains(k));
        self.local.receipts.retain(|r| !receipts.iter().any(|x| x.key == r.key));
    }

    pub fn conclude(&mut self, row: Row) -> Act {
        let op = Op::Done(vec![DoneRow { book: row.book().into(), thread: row.thread().into(), refs: row.refs() }]);
        self.act(vec![row.key().into()], vec![Receipt::new(row.key(), row.title(), Did::Done)], op, "Não deu para concluir.")
    }

    pub fn snooze(&mut self, row: Row, until: i64) -> Act {
        let op = Op::Snooze { book: row.book().into(), thread: row.thread().into(), until };
        let receipt = Receipt { until: Some(until), ..Receipt::new(row.key(), row.title(), Did::Snoozed) };
        self.act(vec![row.key().into()], vec![receipt], op, "Não deu para adiar.")
    }

    /// "Dispensar até precisar de você" on a row of "Precisa de você".
    pub fn dismiss(&mut self, row: Row) -> Act {
        let op = Op::Dismiss { rows: vec![DoneRow { book: row.book().into(), thread: row.thread().into(), refs: row.refs() }], via: "row" };
        self.act(vec![row.key().into()], vec![Receipt::new(row.key(), row.title(), Did::Dismissed)], op, "Não deu para dispensar.")
    }

    /// "Não fechar": that thread is not offered as done again until a newer line.
    pub fn keep(&mut self, row: Row) -> Act {
        let op = Op::Keep { book: row.book().into(), thread: row.thread().into() };
        self.act(vec![row.key().into()], vec![Receipt::new(row.key(), row.title(), Did::Kept)], op, "Não deu para manter aberta.")
    }

    /// "Concluir todas": every row that looks done, in one receipt.
    pub fn conclude_all(&mut self, b: &Brief, en: bool, batch: u64) -> Option<Act> {
        let rows: Vec<&Done> = groups(b, &self.local.gone).done;
        if rows.is_empty() {
            return None;
        }
        let n = rows.len();
        let receipt = Receipt { key: format!("batch:{n}:{batch}"), title: sayf(en, "{n} concluídas", &[("n", &n.to_string())]), did: Did::Done, n: Some(n), who: None, until: None };
        let op = Op::Done(rows.iter().map(|r| DoneRow { book: r.book.clone(), thread: r.thread.clone(), refs: vec![] }).collect());
        Some(self.act(rows.iter().map(|r| r.key.clone()).collect(), vec![receipt], op, "Não deu para concluir."))
    }

    /// "Dispensar N paradas…": the list opens with every row checked.
    pub fn open_sweep(&mut self, b: &Brief) {
        self.picked = sweep_rows(b, &self.local.gone).iter().map(|s| s.key.clone()).collect();
        self.sweeping = true;
        self.focus = None;
    }

    /// "Dispensar N": the checked rows leave, as one receipt.
    pub fn confirm_sweep(&mut self, b: &Brief, en: bool, batch: u64) -> Option<Act> {
        self.sweeping = false;
        let rows: Vec<&Sweep> = sweep_rows(b, &self.local.gone).into_iter().filter(|s| self.picked.contains(&s.key)).collect();
        if rows.is_empty() {
            return None;
        }
        let n = rows.len();
        let receipt = Receipt { key: format!("sweep:{n}:{batch}"), title: sayf(en, "{n} dispensadas", &[("n", &n.to_string())]), did: Did::Dismissed, n: Some(n), who: None, until: None };
        let op = Op::Dismiss { rows: rows.iter().map(|r| DoneRow { book: r.book.clone(), thread: r.thread.clone(), refs: r.refs.clone() }).collect(), via: "sweep" };
        Some(self.act(rows.iter().map(|r| r.key.clone()).collect(), vec![receipt], op, "Não deu para dispensar."))
    }

    /// "Triar agora", or "Continuar (N)" after a stop (`resume`: it keeps its first start, for "X de Y"). False: nothing
    /// to triage.
    pub fn start_triage(&mut self, b: &Brief, resume: bool, now_ms: i64) -> bool {
        let keys: Vec<String> = triage_rows(b, &self.local.gone).iter().map(|r| r.key().to_string()).collect();
        if keys.is_empty() {
            return false;
        }
        (self.error, self.sweeping, self.focus, self.local.end) = (None, false, None, false);
        self.local.last = match self.local.last.take() {
            Some(l) if resume => Some(Last { took: None, ..l }),
            _ => Some(Last { keys, started: now_ms, took: None }),
        };
        true
    }

    /// The triage's exit (triage_focus.rs `Exit`): its rows leave with their receipts (all sent already), its time is
    /// kept, and the summary shows its end.
    pub fn exit_triage(&mut self, x: crate::triage_focus::Exit, now_ms: i64) {
        self.error = None;
        self.local.end = self.local.end || !x.receipts.is_empty() || x.waiting;
        if let Some(l) = self.local.last.as_mut() {
            l.took = Some((((now_ms - l.started) as f64 / 60_000.0).round() as i64).max(1));
        }
        self.local.gone.extend(x.gone);
        for r in x.receipts {
            self.triage_receipt(r);
        }
    }

    /// One row the triage handled: its receipt, in place of one it had (another action on it).
    pub(crate) fn triage_receipt(&mut self, r: Receipt) {
        if !self.local.gone.contains(&r.key) {
            self.local.gone.push(r.key.clone());
        }
        self.local.receipts.retain(|x| x.key != r.key);
        self.local.receipts.push(r);
    }

    /// The last triage: how many items it had, how many were handled, and the rows still here.
    pub fn last_rest<'a>(&self, b: &'a Brief) -> (usize, usize, Vec<Row<'a>>) {
        let keys = self.local.last.as_ref().map(|l| l.keys.as_slice()).unwrap_or_default();
        let rest: Vec<Row> = keys.iter().filter(|k| !self.local.gone.contains(k)).filter_map(|k| row(b, k)).collect();
        (keys.len(), keys.len() - rest.len(), rest)
    }

    /// "Voltar ao resumo": the boxes again; "Tudo em dia" is one line from now on.
    pub fn back_to_summary(&mut self) {
        self.local.end = false;
        self.local.end_seen = true;
    }

    /// The rows on screen that the keys walk: "Precisa de você", then "Parecem concluídas" (each as far as it shows).
    pub fn shown_rows<'a>(&self, b: &'a Brief) -> Vec<Row<'a>> {
        let g = groups(b, &self.local.gone);
        let needs = g.needs.into_iter().take(if self.more[0] { usize::MAX } else { NEEDS_ROWS }).map(Row::Need);
        let done = g.done.into_iter().take(if self.more[1] { usize::MAX } else { DONE_ROWS }).map(Row::Done);
        needs.chain(done).collect()
    }

    /// A key on the rows (outside the triage): J/K move the focus (the first J lands on the first row), E concludes, S
    /// snoozes and D dismisses what needs you, M keeps open what looks done (the focus stays at its place, on the next
    /// row), Enter opens, Esc lets go. Answers the action to send, the row to open, and whether the key was the rows'.
    pub fn row_key<'a>(&mut self, b: &'a Brief, key: Key, tomorrow: i64) -> (Option<Act>, Option<Row<'a>>, bool) {
        let rows = self.shown_rows(b);
        let at = self.focus.as_ref().and_then(|k| rows.iter().position(|r| r.key() == k));
        match key {
            Key::J | Key::K if !rows.is_empty() => {
                let i = match (at, key) {
                    (None, _) => 0,
                    (Some(i), Key::J) => (i + 1).min(rows.len() - 1),
                    (Some(i), _) => i.saturating_sub(1),
                };
                self.focus = Some(rows[i].key().to_string());
                (None, None, true)
            }
            Key::E | Key::S | Key::D | Key::M => {
                let Some(i) = at else { return (None, None, false) };
                let row = rows[i];
                let sent = match (key, row) {
                    (Key::E, _) => self.conclude(row),
                    (Key::S, Row::Need(_)) => self.snooze(row, tomorrow),
                    (Key::D, Row::Need(_)) => self.dismiss(row),
                    (Key::M, Row::Done(_)) => self.keep(row),
                    _ => return (None, None, false),
                };
                self.focus = rows.get(i + 1).or(i.checked_sub(1).and_then(|j| rows.get(j))).map(|r| r.key().to_string());
                (Some(sent), None, true)
            }
            Key::Enter => match at {
                Some(i) => (None, Some(rows[i]), true),
                None => (None, None, false),
            },
            Key::Esc if self.focus.is_some() => {
                self.focus = None;
                (None, None, true)
            }
            _ => (None, None, false),
        }
    }

    /// "Lembrar" went: the row leaves with its receipt.
    pub fn reminded(&mut self, key: &str, title: &str, who: &str) {
        self.local.gone.push(key.into());
        self.local.receipts.push(Receipt { who: Some(who.into()), ..Receipt::new(key, title, Did::Reminded) });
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
    ("fazer", "do"),
    ("confirmar", "confirm"),
    ("responder", "reply"),
    ("há {t}", "{t} ago"),
    ("+{n} mais", "+{n} more"),
    ("Mostrar menos", "Show less"),
    ("tarefas feitas", "tasks done"),
    ("entregue pelo agent", "delivered by the agent"),
    ("parada há {t}", "stuck for {t}"),
    ("espera {name}", "waiting on {name}"),
    ("você", "you"),
    ("Lembrar", "Remind"),
    ("Enviar na thread:", "Send in the thread:"),
    ("Cancelar", "Cancel"),
    ("Enviar", "Send"),
    ("{tag} consegue dar uma olhada aqui?", "{tag} can you take a look here?"),
    ("Triar agora", "Triage now"),
    ("1 item · uns {m} min · opcional", "1 item · about {m} min · optional"),
    ("{n} itens · uns {m} min · opcional", "{n} items · about {m} min · optional"),
    ("{i} de {n}", "{i} of {n}"),
    ("Concluir", "Complete"),
    ("Adiar", "Snooze"),
    ("Responder", "Reply"),
    ("Dispensar", "Dismiss"),
    ("Concluída", "Completed"),
    ("{n} concluídas", "{n} completed"),
    // the summary v5 (mock triage-flow v5, deco.chat thread 2ab5c1c0): every box at once, row actions, "Dispensar"
    ("Paradas", "Stuck"),
    ("Concluir todas", "Complete all"),
    ("Concluir (E)", "Complete (E)"),
    ("Adiar até amanhã 9h (S)", "Snooze until tomorrow 9am (S)"),
    ("Dispensar até precisar de você (D)", "Dismiss until you're needed (D)"),
    ("Não fechar (M)", "Keep open (M)"),
    ("Não deu para concluir.", "Couldn't mark it as done."),
    ("Não deu para adiar.", "Couldn't snooze it."),
    ("Não deu para manter aberta.", "Couldn't keep it open."),
    ("Não deu para dispensar.", "Couldn't dismiss it."),
    ("voltou", "back"),
    ("seu agent pede ok", "your agent needs an ok"),
    ("mencionaram você", "you were mentioned"),
    ("tarefa sua em revisão", "your task is in review"),
    ("tarefa atribuída a você", "a task was assigned to you"),
    ("lembrete para você", "a reminder for you"),
    ("comunicado para você", "an announcement for you"),
    ("Dispensar 1 parada…", "Dismiss 1 stale…"),
    ("Dispensar {n} paradas…", "Dismiss {n} stale…"),
    ("Dispensar 1 parada", "Dismiss 1 stale"),
    ("Dispensar {n} paradas", "Dismiss {n} stale"),
    ("Dispensar {n}", "Dismiss {n}"),
    (
        "Saem do Inbox só para você e voltam quando alguém precisar de você. Desmarque o que quer manter.",
        "They leave your Inbox only for you and come back when someone needs you. Uncheck what you want to keep.",
    ),
    ("quem pediu já resolveu", "the asker already solved it"),
    ("a conversa seguiu sem você", "the conversation went on without you"),
    ("você leu e seguiu em frente", "you read it and moved on"),
    ("1 concluída", "1 completed"),
    ("1 adiada", "1 snoozed"),
    ("{n} adiadas", "{n} snoozed"),
    ("1 respondida", "1 replied"),
    ("{n} respondidas", "{n} replied"),
    ("1 dispensada", "1 dismissed"),
    ("{n} dispensadas", "{n} dismissed"),
    ("1 mantida aberta", "1 kept open"),
    ("{n} mantidas abertas", "{n} kept open"),
    ("Feito aqui: {list}", "Done here: {list}"),
    ("Feito: {list}", "Done: {list}"),
    ("{x} de {y}", "{x} of {y}"),
    ("faltam {n}", "{n} left"),
    ("Continuar ({n})", "Continue ({n})"),
    ("{x} de {y} triados em {m} min", "{x} of {y} triaged in {m} min"),
    ("O que vem agora.", "What comes next."),
    ("A adiada volta amanhã às 9h, no próximo resumo.", "The snoozed one comes back tomorrow at 9am, in the next summary."),
    ("As adiadas voltam amanhã às 9h, no próximo resumo.", "The snoozed ones come back tomorrow at 9am, in the next summary."),
    ("A dispensada volta quando alguém precisar de você.", "The dismissed one comes back when someone needs you."),
    ("As dispensadas voltam quando alguém precisar de você.", "The dismissed ones come back when someone needs you."),
    ("O próximo resumo chega amanhã às 9h.", "The next summary arrives tomorrow at 9am."),
    ("Voltar ao resumo", "Back to the summary"),
    ("Tudo em dia", "All caught up"),
    ("voltar ao resumo", "back to the summary"),
    ("Não deu para lembrar.", "Couldn't send the reminder."),
    ("Parecem concluídas", "Look done"),
    ("Não fechar", "Keep open"),
    ("Mantida aberta", "Kept open"),
    ("mantida aberta", "kept open"),
    ("Manter aberta", "Keep open"),
    ("parece concluída", "looks done"),
    // the triage's thread panel (triage_thread.rs; decocms/chat#1648)
    ("Thread", "Thread"),
    ("Abrir a thread", "Open the thread"),
    ("Mensagens anteriores estão na thread", "Earlier messages are in the thread"),
    ("Abra a thread para ver as mensagens.", "Open the thread to see the messages."),
    // the focus mode (triage_focus.rs; decocms/chat#1618, #1643, v5 in #1674)
    ("Triagem", "Triage"),
    ("Sair", "Exit"),
    ("Anterior (K)", "Previous (K)"),
    ("Próxima (J)", "Next (J)"),
    ("Resumo da thread", "Thread summary"),
    ("Arquivos", "Files"),
    ("Pull request", "Pull request"),
    ("Amanhã 9h", "Tomorrow 9am"),
    ("Segunda 9h", "Monday 9am"),
    ("Escolher…", "Pick a day…"),
    ("Responder na thread…", "Reply in the thread…"),
    ("enviar e ir pra próxima", "send and go to the next"),
    ("cancelar", "cancel"),
    ("Pode seguir.", "Go ahead."),
    ("Vou olhar e volto aqui.", "I'll take a look and come back here."),
    ("Me explica melhor?", "Can you explain a bit more?"),
    ("Pode fechar.", "You can close it."),
    ("Falta algo?", "Is anything missing?"),
    ("Ainda precisa disso?", "Do you still need this?"),
    ("concluída", "completed"),
    ("adiada", "snoozed"),
    ("respondida", "replied"),
    ("dispensada até precisar de você", "dismissed until you're needed"),
    ("Sai do seu Inbox e volta quando alguém precisar de você", "Leaves your Inbox and comes back when someone needs you"),
    ("M só vale para o que parece concluída", "M is only for what looks done"),
    ("Manter aberta (M)", "Keep open (M)"),
    ("Dá para voltar a um item com K ou ← e escolher outra ação.", "You can go back to an item with K or ← and pick another action."),
    ("Não deu para salvar.", "Couldn't save."),
    ("Não deu para enviar.", "Couldn't send."),
    ("enviando…", "sending…"),
    ("Não dá para ler esta sala agora.", "Can't read this room right now."),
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
/// concluídas e 1 está parada.". The needs are bold, but not at the triage's end.
pub fn headline(total: Total, name: Option<&str>, hour: u32, en: bool, end: bool) -> Vec<(String, bool)> {
    let hello = say(en, if hour < 12 { "Bom dia" } else if hour < 18 { "Boa tarde" } else { "Boa noite" });
    let mut out = vec![(format!("{hello}{}. ", name.map(|n| format!(", {n}")).unwrap_or_default()), false)];
    let parts: Vec<(String, bool)> = [
        (total.needs > 0).then(|| (count(en, total.needs, "{n} precisa de você", "{n} precisam de você"), !end)),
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
            Verb::Do => "fazer",
            Verb::Confirm => "confirmar",
            Verb::Reply | Verb::Other => "responder",
        },
    )
}

/// Why a dismissed thread came back ("seu agent pede ok"); None: a reason this app does not know.
pub fn back_text(back: &str, en: bool) -> Option<&'static str> {
    let pt = match back {
        "agent" => "seu agent pede ok",
        "mention" => "mencionaram você",
        "review" => "tarefa sua em revisão",
        "task" => "tarefa atribuída a você",
        "reminder" => "lembrete para você",
        "broadcast" => "comunicado para você",
        _ => return None,
    };
    Some(say(en, pt))
}

/// Why "Dispensar N paradas…" offers a row.
pub fn why_text(why: &str, en: bool) -> &'static str {
    say(
        en,
        match why {
            "resolved" => "quem pediu já resolveu",
            "moved" => "a conversa seguiu sem você",
            _ => "você leu e seguiu em frente",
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

/// "4 concluídas · 3 adiadas · 1 respondida · 3 dispensadas · 1 mantida aberta" (web SmartBrief countLine).
pub fn count_line(c: Counts, en: bool) -> String {
    let one_many = |n: usize, one: &'static str, many: &'static str| match n {
        0 => String::new(),
        1 => say(en, one).into(),
        k => sayf(en, many, &[("n", &k.to_string())]),
    };
    [
        one_many(c.done, "1 concluída", "{n} concluídas"),
        one_many(c.snoozed, "1 adiada", "{n} adiadas"),
        one_many(c.replied, "1 respondida", "{n} respondidas"),
        one_many(c.dismissed, "1 dispensada", "{n} dispensadas"),
        one_many(c.kept, "1 mantida aberta", "{n} mantidas abertas"),
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" · ")
}

/// "O que vem agora": when what you snoozed and what you dismissed come back (web SmartBrief nextLine).
pub fn next_line(c: Counts, en: bool) -> String {
    let parts: Vec<&str> = [
        match c.snoozed {
            0 => None,
            1 => Some(say(en, "A adiada volta amanhã às 9h, no próximo resumo.")),
            _ => Some(say(en, "As adiadas voltam amanhã às 9h, no próximo resumo.")),
        },
        match c.dismissed {
            0 => None,
            1 => Some(say(en, "A dispensada volta quando alguém precisar de você.")),
            _ => Some(say(en, "As dispensadas voltam quando alguém precisar de você.")),
        },
    ]
    .into_iter()
    .flatten()
    .collect();
    if parts.is_empty() { say(en, "O próximo resumo chega amanhã às 9h.").into() } else { parts.join(" ") }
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
    /// A row action of the summary: its rows come back if it failed.
    Row { view: String, keys: Vec<String>, receipts: Vec<Receipt>, failed: &'static str },
    /// Lembrar: its row leaves once it went.
    Remind { view: String, key: String, title: String, who: String },
    /// The triage's reply (triage_focus.rs): the outbox row's answer; the stamp waits for the thread's copy.
    Reply { client: String },
    /// The triage's E, S, D or M (triage_focus.rs `Save`): its stamp once it went, "Não deu para salvar." if not.
    Triage { view: String, receipt: Receipt },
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
    /// The triage, while it is open (triage_focus.rs).
    pub focus: Option<crate::triage_focus::Focus>,
    /// The triage reply's composer state (the room composer's, bound to the item's room: triage_focus.rs).
    pub reply_comp: Option<crate::composer::Composer>,
    /// Enter or ↑ in the triage reply's composer (composer.rs `composer_send`).
    pub reply_send: bool,
    /// The triage reply on its way: shown in the thread at once (outbox.rs), stamped when the thread's copy came.
    pub reply_wait: Option<ReplyWait>,
    /// "Tentar de novo" on the triage reply's failed row: its room and the same `msg` (main.rs `outbox_retry`).
    pub reply_retry: Option<(String, Value)>,
    /// The triage item's room and thread on screen: a retry there goes the triage's way.
    pub reply_scope: Option<(String, String)>,
    /// Rooms asked for once for the reply's @ list (`Cmd::Warm`).
    pub reply_warm: std::collections::HashSet<String>,
}

/// A triage reply sent and not landed yet (web TriageFocus `replying` + triageReply.ts).
#[derive(Clone, Debug, PartialEq)]
pub struct ReplyWait {
    pub key: String,
    pub book: String,
    pub thread: String,
    pub client: String,
    /// The server took it: the thread is read again for its copy.
    pub acked: Option<Instant>,
    /// The copy is drawn (or the wait for it ran out): "respondida", then on after REPLY_BEAT.
    pub landed: Option<Instant>,
}

/// After a reply's copy shows, the triage stays on the item this long, then goes on (web triageReply.ts REPLY_BEAT_MS).
pub const REPLY_BEAT: Duration = Duration::from_millis(900);
/// A reply the server took whose copy the re-read never shows: it counts as landed after this.
pub const REPLY_COPY_WAIT: Duration = Duration::from_secs(4);

impl Default for Briefs {
    fn default() -> Self {
        let (tx, rx) = channel();
        Briefs { views: HashMap::new(), owner: None, drawn: None, next: 0, sent: HashMap::new(), tx, rx, preview: Default::default(), focus: None, reply_comp: None, reply_send: false, reply_wait: None, reply_retry: None, reply_scope: None, reply_warm: Default::default() }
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

    pub(crate) fn send_act(&mut self, view: &str, a: Act, ctx: &egui::Context) {
        self.send(Sent::Row { view: view.into(), keys: a.keys, receipts: a.receipts, failed: a.failed }, a.op, ctx);
    }

    /// The triage's E, S, D or M: sent now; its answer goes to the triage (or to its summary, once it left).
    pub(crate) fn save(&mut self, view: &str, s: crate::triage_focus::Save, ctx: &egui::Context) {
        self.send(Sent::Triage { view: view.into(), receipt: s.receipt }, s.op, ctx);
    }

    /// The triage's reply: the outbox row's `msg`, sent now as you in the item's room (a retry sends the same one).
    pub(crate) fn reply(&mut self, book: &str, cmd: Value, ctx: &egui::Context) {
        let client = cmd["client_id"].as_str().unwrap_or_default().to_string();
        self.send(Sent::Reply { client }, Op::Reply { book: book.into(), cmd }, ctx);
    }
}

/// One action's requests, as the web's InboxBriefPort: true when all of it went.
fn run(pe: &mut crate::person::Person, op: &Op) -> anyhow::Result<bool> {
    let resolve = |pe: &mut crate::person::Person, items: Vec<Value>| -> anyhow::Result<()> {
        for part in items.chunks(crate::inbox::RESOLVE_MANY_MAX) {
            pe.api_post("/api/waits/resolve-many", json!({"items": part}))?;
        }
        Ok(())
    };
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
            resolve(pe, items)?;
            Ok(ok)
        }
        Op::Dismiss { rows, via } => {
            // a thread: dismissed for you only, no line in the room; a room's main has no dismissal, so its waits go
            let mut ok = true;
            for r in rows.iter().filter(|r| r.thread != "main") {
                let cmd = json!({"t": "thread.dismiss", "id": r.thread, "private": true, "via": via, "client_id": crate::actions::client_id()});
                ok &= pe.command(&r.book, cmd).is_ok();
            }
            let items: Vec<Value> = rows.iter().filter(|r| r.thread == "main").flat_map(|r| r.refs.iter().map(move |rf| json!({"book_id": r.book, "ref": rf}))).collect();
            resolve(pe, items)?;
            Ok(ok)
        }
        Op::Snooze { book, thread, until } => {
            let (status, _) = pe.api_post_status("/api/smart-inbox/snooze", json!({"book_id": book, "thread": thread, "until": until}))?;
            Ok((200..300).contains(&status))
        }
        Op::Remind { book, thread, text } => pe.post(book, thread, text, &[]).map(|_| true),
        Op::Reply { book, cmd } => pe.command(book, cmd.clone()).map(|_| true),
        Op::Keep { book, thread } => {
            let (status, _) = pe.api_post_status("/api/smart-inbox/keep", json!({"book_id": book, "thread": thread}))?;
            Ok((200..300).contains(&status))
        }
        Op::Reopen { book, thread } => {
            pe.command(book, json!({"t": "epic.status", "id": thread, "status": "doing"}))?;
            Ok(true)
        }
        Op::Many(ops) => {
            for op in ops {
                if !run(pe, op)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
    }
}

/// The scripted state a summary opens in (`DECO_BRIEF`), for the screenshots; the triage's states open its focus mode
/// (triage_focus.rs), and `end*` leave it at once (true). Nothing is sent: the server's yes is taken as said.
fn preset(v: &mut View, b: &Brief, how: &str, en: bool, key: &str, now_ms: i64) -> Option<(crate::triage_focus::Focus, bool)> {
    use crate::triage_focus::{FKey, Focus, Snooze};
    let now = Instant::now();
    let local = chrono::Local::now();
    let tomorrow = tomorrow_at9(local);
    let ending = how.starts_with("end");
    let mut f = if (ending || how.starts_with("triage")) && v.start_triage(b, false, now_ms) { Focus::start(key, b, &v.local.gone, local.date_naive()) } else { None };
    if let Some(f) = f.as_mut() {
        if how == "end-all" || how == "end-line" {
            // every item handled, one of each kind: "Tudo em dia" with its counts
            for i in 0..64 {
                let Some(r) = f.row().filter(|_| f.leave_at.is_none()) else { break };
                let (k, done) = (r.key().to_string(), matches!(r, Row::Done(_)));
                match i % 5 {
                    _ if done && i % 2 == 0 => f.key(FKey::M, tomorrow, 0, now_ms),
                    1 => {
                        f.key(FKey::S, tomorrow, 0, now_ms);
                        f.key(FKey::One, tomorrow, 0, now_ms)
                    }
                    2 => f.key(FKey::D, tomorrow, 0, now_ms),
                    3 => {
                        f.replied(&k, now);
                        crate::triage_focus::Effect::None
                    }
                    _ => f.key(FKey::E, tomorrow, 0, now_ms),
                };
                f.all_saved(now);
            }
        } else {
            // the first one done, the second one snoozed till tomorrow (dismissed, for triage-dismiss): the third on
            // screen, "3 de N"
            f.key(FKey::E, tomorrow, 0, now_ms);
            f.all_saved(now);
            if how == "triage-dismiss" {
                f.key(FKey::D, tomorrow, 0, now_ms);
            } else {
                f.key(FKey::S, tomorrow, 0, now_ms);
                f.key(FKey::One, tomorrow, 0, now_ms);
            }
            f.all_saved(now);
            match how {
                "triage-done" => {
                    // on the first row that looks done (M Manter aberta)
                    while f.row().is_some_and(|r| !matches!(r, Row::Done(_))) && f.go(f.at + 1) {}
                }
                // K back to one handled: its stamp; another action can take its place (after D, only E)
                "triage-back" | "triage-dismiss" => {
                    f.key(FKey::K, tomorrow, 0, now_ms);
                }
                "triage-snooze" => f.snooze = Snooze::Menu,
                "triage-reply" => {
                    f.replying = true;
                    f.text = say(en, "Vou olhar e volto aqui.").into();
                }
                _ => {}
            }
        }
    }
    match how {
        "gap" => {
            // no stuck thread left (each one away): "Parecem concluídas" right over the end of the boxes
            v.local.gone.extend(b.stuck.iter().map(|s| s.key.clone()));
        }
        "remind" => v.asking = b.stuck.iter().find(|s| s.who.is_some()).map(|s| s.key.clone()),
        "sweep" => {
            v.open_sweep(b);
            // one unchecked: "Dispensar N" counts what stays checked
            if let Some(s) = b.sweep.last() {
                v.picked.retain(|k| *k != s.key);
            }
        }
        "focus" => v.focus = b.needs.first().map(|n| n.key.clone()),
        "end-line" => v.local.end_seen = true,
        _ => {}
    }
    f.map(|f| (f, ending))
}

/// One line, cut with "…" at `width`.
fn galley(ui: &egui::Ui, text: impl Into<String>, font: FontId, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = LayoutJob::simple_singleline(text.into(), font, color);
    job.wrap = TextWrapping::truncate_at_width(width.max(1.0));
    ui.fonts_mut(|f| f.layout_job(job))
}

/// Text that wraps at `width` (it is what the box is for: the box grows, it is never cut).
fn wrapped(ui: &egui::Ui, text: impl Into<String>, font: FontId, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    ui.fonts_mut(|f| f.layout_job(LayoutJob::simple(text.into(), font, color, width.max(1.0))))
}

/// A widget at `r` inside a box drawn by hand. `Ui::put` would move the layout's cursor to under `r` (back up into the
/// box, so what follows the box was drawn over its foot); a child Ui leaves the cursor where the box's allocation put it.
fn place(ui: &mut egui::Ui, r: Rect, salt: impl std::hash::Hash + std::fmt::Debug, widget: impl egui::Widget) -> egui::Response {
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r).id_salt(("brief_place", salt)));
    child.put(r, widget)
}

/// A box: the card's fill now, its line once what is inside was drawn (`outline`).
fn fill(ui: &egui::Ui, r: Rect, p: &Palette) {
    ui.painter().rect_filled(r, radius::SURFACE, p.card);
}
fn outline(ui: &egui::Ui, r: Rect, p: &Palette) {
    ui.painter().rect_stroke(r, radius::SURFACE, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
}

/// The hover (and focus) fill of a row: `accent/40` over the card.
fn lit(ui: &egui::Ui, r: Rect, p: &Palette) {
    ui.painter().rect_filled(r, 0.0, theme::mix(p.card, p.accent, 0.4));
}

/// Dex resting ("Tudo em dia"; decocms/chat public/inbox/dex-relax.webp, 264 × 193, no background).
fn dex(ctx: &egui::Context) -> egui::TextureHandle {
    let id = egui::Id::new("brief_dex_relax");
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return t;
    }
    let img = image::load_from_memory(include_bytes!("../assets/inbox/dex-relax.webp")).expect("assets/inbox/dex-relax.webp").into_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let t = ctx.load_texture("brief-dex-relax", egui::ColorImage::from_rgba_unmultiplied(size, &img), egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    t
}

/// What the summary's draw asked of the app.
#[derive(Default)]
struct Out {
    preset: Option<(crate::triage_focus::Focus, bool)>,
    open: Option<(String, String)>,
    send: Vec<Act>,
    remind: Option<(String, String, String, Op)>,
    /// "Triar agora" (false) or "Continuar" (true).
    start: Option<bool>,
}

/// A row's actions on hover: its icon, its tooltip, its probe name, its colour, and which.
type RowAct = (Icon, &'static str, &'static str, bool, Key);

/// What a row of a box answered: a click on it, an action.
#[derive(Default)]
struct RowOut {
    open: bool,
    act: Option<Key>,
}

impl App {
    /// The answers of what the summaries sent. Every frame (main.rs `ui`).
    pub(crate) fn brief_tick(&mut self, ctx: &egui::Context) {
        let smart = self.in_smart();
        let b = &mut self.brief;
        b.owner = b.drawn.take().or(b.owner.take()).filter(|_| smart);
        let now = Instant::now();
        // leaving the Inbox: "Tudo em dia", seen, is one line from now on (the web's onDestroy, mock v5 note 6)
        if !smart {
            for v in b.views.values_mut().filter(|v| v.end_shown) {
                (v.end_shown, v.local.end_seen) = (false, true);
            }
        }
        while let Ok((id, ok)) = b.rx.try_recv() {
            match b.sent.remove(&id) {
                Some(Sent::Row { view, keys, receipts, failed }) if !ok => {
                    if let Some(v) = b.views.get_mut(&view) {
                        v.put_back(&keys, &receipts);
                        v.error = Some(failed);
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
                Some(Sent::Triage { view, receipt }) => match b.focus.as_mut().filter(|f| f.view == view) {
                    Some(f) => f.saved(receipt, ok, now),
                    // the triage left before the answer: its summary shows it (or says it failed)
                    None => {
                        if let Some(v) = b.views.get_mut(&view) {
                            if ok {
                                v.local.end = true;
                                v.triage_receipt(receipt);
                            } else {
                                v.error = Some("Não deu para salvar.");
                            }
                        }
                    }
                },
                Some(Sent::Reply { client }) => {
                    // the row in the thread: ok waits for the copy, a refusal stays "Não enviada · Tentar de novo"
                    self.outbox.answer(&client, if ok { Ok(()) } else { Err("failed".into()) }, now);
                    if let Some(w) = b.reply_wait.as_mut().filter(|w| w.client == client) {
                        if ok {
                            w.acked = Some(now);
                            b.preview.reread(&w.book, &w.thread, ctx);
                        } else {
                            b.reply_wait = None;
                            if let Some(f) = b.focus.as_mut() {
                                f.sending = false;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// The summary in a message of the smart Inbox, in place of its card and text (web SmartBrief).
    pub(crate) fn brief_ui(&mut self, ui: &mut egui::Ui, room: &str, msg: i64, sent_at: i64, b: &Brief, p: &Palette) {
        let en = crate::i18n::english();
        let key = format!("{room}:{msg}");
        let now_ms = crate::live_ui::now_ms();
        let tomorrow = tomorrow_at9(chrono::Local::now());
        if self.brief.drawn.as_ref().is_none_or(|(id, _)| msg > *id) {
            self.brief.drawn = Some((msg, key.clone()));
        }
        let owns = self.brief.owner.as_ref().is_some_and(|(_, k)| *k == key);
        let mut v = self.brief.views.remove(&key).unwrap_or_default();
        let mut out = Out::default();
        if !v.preset {
            v.preset = true;
            if let Ok(how) = std::env::var("DECO_BRIEF") {
                out.preset = preset(&mut v, b, &how, en, &key, now_ms);
            }
        }
        let (last_total, last_done, rest) = v.last_rest(b);
        let resume = v.local.end && !rest.is_empty();
        // the keys: T opens the triage (its focus mode has its own; "Continuar" after a stop); over the rows J/K, and E
        // S D M Enter Esc on the focused one; never while typing, under a dialog, or with the triage open
        if owns && self.brief.focus.is_none() && !self.keys_elsewhere(ui.ctx()) {
            let shown = if v.local.end { vec![] } else { v.shown_rows(b) };
            let focused = v.focus.as_ref().is_some_and(|k| shown.iter().any(|r| r.key() == k));
            let queue = !triage_rows(b, &v.local.gone).is_empty();
            let pressed = ui.input_mut(|i| {
                [
                    (egui::Key::T, Key::T),
                    (egui::Key::E, Key::E),
                    (egui::Key::S, Key::S),
                    (egui::Key::D, Key::D),
                    (egui::Key::M, Key::M),
                    (egui::Key::J, Key::J),
                    (egui::Key::K, Key::K),
                    (egui::Key::Enter, Key::Enter),
                    (egui::Key::Escape, Key::Esc),
                ]
                .into_iter()
                .find(|(k, mine)| {
                    let wanted = match mine {
                        Key::T => queue,
                        Key::J | Key::K => !shown.is_empty(),
                        _ => focused,
                    };
                    wanted && i.consume_key(egui::Modifiers::NONE, *k)
                })
                .map(|(_, mine)| mine)
            });
            match pressed {
                Some(Key::T) => out.start = Some(resume),
                Some(k) => {
                    let (send, open, _) = v.row_key(b, k, tomorrow);
                    out.send.extend(send);
                    out.open = open.map(|r| (r.book().to_string(), r.thread().to_string()));
                }
                None => {}
            }
        }
        let w = ui.available_width().min(MAX_W);
        let g = groups(b, &v.local.gone);
        let end = v.local.end;
        // the greeting, with the counts of now
        {
            let hour = chrono::Local.timestamp_millis_opt(sent_at).single().map_or(9, |t| t.hour());
            let mut job = LayoutJob::default();
            let color = if end { p.muted_fg } else { p.foreground };
            for (text, strong) in headline(g.total, b.name.as_deref(), hour, en, end) {
                let font = crate::ds::body(if strong { crate::ds::weight::SEMIBOLD } else { crate::ds::weight::REGULAR });
                job.append(&text, 0.0, TextFormat { line_height: Some(24.0), ..TextFormat::simple(font, color) });
            }
            job.wrap.max_width = w;
            let gal = ui.fonts_mut(|f| f.layout_job(job));
            let (r, _) = ui.allocate_exact_size(vec2(w, gal.size().y), Sense::hover());
            ui.painter().galley(r.min, gal, color);
            self.hits.insert("brief_headline".into(), r);
        }
        ui.add_space(10.0);
        let counts = receipt_counts(&v.local.receipts);
        if end && rest.is_empty() && v.local.end_seen {
            self.brief_end_line(ui, &mut v, counts, w, en, p);
        } else if end && rest.is_empty() {
            v.end_shown = true;
            self.brief_end_card(ui, &mut v, counts, (last_total, last_done), w, en, p);
        } else if end {
            self.brief_partial(ui, &mut v, &rest, counts, (last_total, last_done), w, en, now_ms, &mut out, p);
        } else {
            self.brief_groups(ui, &mut v, b, &g, counts, w, en, now_ms, tomorrow, &mut out, p);
        }
        if let Some(e) = v.error {
            ui.add_space(6.0);
            let gal = wrapped(ui, say(en, e), crate::ds::body(crate::ds::weight::REGULAR), p.destructive_text, w);
            let (r, _) = ui.allocate_exact_size(vec2(w, gal.size().y), Sense::hover());
            ui.painter().galley(r.min, gal, p.destructive_text);
            self.hits.insert("brief_error".into(), r);
        }
        if let Some(resume) = out.start
            && v.start_triage(b, resume, now_ms)
        {
            // the triage opens over the room (triage_focus.rs), the queue as it is now; a new one reads its threads again
            self.brief.focus = crate::triage_focus::Focus::start(&key, b, &v.local.gone, chrono::Local::now().date_naive());
            self.brief.preview.reset();
            // the keys are the triage's now, not the composer's
            ui.ctx().memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
        }
        let ctx = ui.ctx().clone();
        for a in out.send {
            self.brief.send_act(&key, a, &ctx);
        }
        if let Some((rkey, title, who, op)) = out.remind {
            v.sending = true;
            v.error = None;
            self.brief.send(Sent::Remind { view: key.clone(), key: rkey, title, who }, op, &ctx);
        }
        self.brief.views.insert(key, v);
        if let Some((f, end)) = out.preset {
            if end {
                self.triage_exit(&ctx, f, None);
            } else {
                self.brief.focus = Some(f);
            }
        }
        if let Some((book, thread)) = out.open {
            // a thread opens beside the Inbox's list, as its sidebar's rows do (smart_inbox.rs)
            self.smart.beside = (thread != "main").then(|| book.clone());
            self.open_room_at(&book, &thread);
        }
    }

    /// A box's head: its icon and words (muted, 12 px), its line under it.
    fn brief_head(&mut self, ui: &egui::Ui, bx: Rect, icon: Icon, text: String, p: &Palette) -> Rect {
        let head = Rect::from_min_size(bx.min, vec2(bx.width(), HEAD_H));
        icons::paint(ui.painter(), Rect::from_center_size(pos2(head.left() + 19.0, head.center().y), Vec2::splat(14.0)), icon, 14.0, p.muted_fg);
        let g = galley(ui, text, crate::ds::meta(), p.muted_fg, head.width() - 44.0);
        ui.painter().galley(pos2(head.left() + 32.0, head.center().y - g.size().y / 2.0), g, p.muted_fg);
        ui.painter().hline(head.x_range(), head.bottom(), Stroke::new(1.0, p.border));
        head
    }

    /// A row of a box (web SmartBrief ROW): the room's icon, the title (cut with "…", whole in its tooltip), and under it
    /// `sub` (and "voltou: …" when it came back). `acts` show at the right on hover or focus; `fixed` is room kept at the
    /// right for a button that always shows.
    #[allow(clippy::too_many_arguments)]
    fn brief_row(&mut self, ui: &mut egui::Ui, r: Rect, row: Row, sub: &str, sub_color: Color32, back: Option<&str>, acts: &[RowAct], fixed: f32, focused: bool, hit: &str, en: bool, p: &Palette) -> RowOut {
        let mut out = RowOut::default();
        let hovered = ui.rect_contains_pointer(r);
        let show = (hovered || focused) && !acts.is_empty();
        if hovered || focused {
            lit(ui, r, p);
        }
        let n = acts.len() as f32;
        let acts_w = if show { n * 28.0 + (n - 1.0) * 2.0 + 8.0 + 4.0 } else { 0.0 };
        let opener = Rect::from_min_max(r.min, pos2(r.right() - acts_w - fixed, r.bottom()));
        let resp = ui.interact(opener, egui::Id::new(("brief_row", row.key())), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let icon = self.rooms.iter().find(|x| x.room_id == row.book()).and_then(|x| x.icon);
        let tile = Rect::from_center_size(pos2(r.left() + 20.0, r.center().y), Vec2::splat(16.0));
        crate::avatar::paint_room(ui.ctx(), ui.painter(), tile, row.room(), 4.0, icon.map(|ic| (row.book(), ic)));
        let tx = tile.right() + 10.0;
        let tw = opener.right() - 12.0 - tx;
        let t1 = galley(ui, row.title(), crate::ds::body(crate::ds::weight::REGULAR), p.foreground, tw);
        let t2 = galley(ui, sub, crate::ds::meta(), sub_color, tw);
        let top = r.center().y - (t1.size().y + t2.size().y) / 2.0;
        let (cut, sub_w, sub_h) = (t1.elided, t2.size().x, t2.size().y);
        ui.painter().galley(pos2(tx, top), t1.clone(), p.foreground);
        let y2 = top + t1.size().y;
        ui.painter().galley(pos2(tx, y2), t2, sub_color);
        // "· ↶ voltou: seu agent pede ok": a pill in the link colour, cut to what is left (just "voltou" when tight)
        if let Some(reason) = back {
            let mut x = tx + sub_w;
            let dot = ui.painter().layout_no_wrap(" · ".into(), crate::ds::meta(), p.muted_fg);
            let left = tx + tw - x - dot.size().x;
            if left > 40.0 {
                ui.painter().galley(pos2(x, y2 + (sub_h - dot.size().y) / 2.0), dot.clone(), p.muted_fg);
                x += dot.size().x;
                let font = crate::ds::font(11.0, crate::ds::weight::REGULAR);
                let full = format!("{}: {reason}", say(en, "voltou"));
                let fits = ui.painter().layout_no_wrap(full.clone(), font.clone(), p.link).size().x + 21.0 <= left;
                let cg = galley(ui, if fits { full } else { say(en, "voltou").into() }, font, p.link, left - 21.0);
                let pill = Rect::from_min_size(pos2(x, y2 + sub_h / 2.0 - 8.0), vec2(cg.size().x + 21.0, 16.0));
                ui.painter().rect_filled(pill, radius::FULL, p.link.gamma_multiply(0.15));
                icons::paint(ui.painter(), Rect::from_center_size(pos2(pill.left() + 9.5, pill.center().y), Vec2::splat(11.0)), Icon::ReplyBack, 11.0, p.link);
                ui.painter().galley(pos2(pill.left() + 16.0, pill.center().y - cg.size().y / 2.0), cg, p.link);
                self.hits.insert(format!("{hit}_back"), pill);
            }
        }
        self.hits.insert(hit.to_string(), r);
        if focused {
            ui.painter().rect_stroke(r.shrink(1.5), radius::SM, Stroke::new(2.0, p.foreground.gamma_multiply(0.6)), egui::StrokeKind::Inside);
        }
        let resp = if cut { resp.on_hover_text(row.title()) } else { resp };
        out.open = resp.clicked();
        if show {
            let mut x = r.right() - 8.0 - n * 28.0 - (n - 1.0) * 2.0;
            for (icon, tip, name, good, k) in acts.iter() {
                let br = Rect::from_min_size(pos2(x, r.center().y - 14.0), Vec2::splat(28.0));
                x += 30.0;
                let resp = ui.interact(br, egui::Id::new((*name, row.key())), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                if resp.hovered() {
                    ui.painter().rect_filled(br, radius::MD, p.accent);
                }
                icons::paint(ui.painter(), br, *icon, 16.0, if *good { p.success } else { p.muted_fg });
                self.hits.insert(format!("{name}_{}", hit.rsplit('_').next().unwrap_or("0")), br);
                if resp.ds_tooltip(say(en, *tip)).clicked() {
                    out.act = Some(*k);
                }
            }
        }
        out
    }

    /// "+N mais" / "Mostrar menos" (and "Dispensar N paradas…"): a quiet row at a box's foot.
    fn brief_more(&mut self, ui: &mut egui::Ui, r: Rect, icon: Option<Icon>, text: String, hit: &str, p: &Palette) -> bool {
        ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, p.border));
        let resp = ui.interact(r.shrink2(vec2(1.0, 0.0)).with_min_y(r.top() + 1.0), egui::Id::new(("brief_more", hit)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let color = if resp.hovered() { p.foreground } else { p.muted_fg };
        if resp.hovered() {
            lit(ui, r.shrink2(vec2(1.0, 0.0)).with_min_y(r.top() + 1.0), p);
        }
        let mut x = r.left() + 12.0;
        if let Some(ic) = icon {
            icons::paint(ui.painter(), Rect::from_center_size(pos2(x + 7.0, r.center().y), Vec2::splat(14.0)), ic, 14.0, color);
            x += 22.0;
        }
        let g = galley(ui, text, crate::ds::font(13.0, crate::ds::weight::REGULAR), color, r.right() - 12.0 - x);
        ui.painter().galley(pos2(x, r.center().y - g.size().y / 2.0), g, color);
        self.hits.insert(hit.into(), r);
        resp.clicked()
    }

    #[allow(clippy::too_many_arguments)]
    fn brief_groups(&mut self, ui: &mut egui::Ui, v: &mut View, b: &Brief, g: &Groups, counts: Counts, w: f32, en: bool, now_ms: i64, tomorrow: i64, out: &mut Out, p: &Palette) {
        let open = |r: Row| (r.book().to_string(), r.thread().to_string());
        let batch = now_ms as u64;
        // ---- Triar agora (T) · N itens · uns M min · opcional, on top ----
        let queue = triage_rows(b, &v.local.gone).len();
        if queue > 0 {
            let bt = Button::new(say(en, "Triar agora")).size(Size::Lg).leading(Icon::List).kbd("T");
            let bs = bt.measure(ui);
            let m = triage_minutes(queue).to_string();
            let meta = if queue == 1 { sayf(en, "1 item · uns {m} min · opcional", &[("m", &m)]) } else { sayf(en, "{n} itens · uns {m} min · opcional", &[("n", &queue.to_string()), ("m", &m)]) };
            let inner = w - 24.0;
            // flex-wrap: the words beside the button, or under it when they don't fit
            let side = ui.painter().layout_no_wrap(meta.clone(), crate::ds::font(13.0, crate::ds::weight::REGULAR), p.muted_fg).size().x + 12.0 + bs.x <= inner;
            let mg = wrapped(ui, meta, crate::ds::font(13.0, crate::ds::weight::REGULAR), p.muted_fg, inner);
            let h = 24.0 + if side { bs.y } else { bs.y + 8.0 + mg.size().y };
            let (bx, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
            fill(ui, bx, p);
            let br = Rect::from_min_size(pos2(bx.left() + 12.0, bx.top() + 12.0), bs);
            self.hits.insert("brief_triage".into(), br);
            if place(ui, br, ("triage", &b.day), bt).clicked() {
                out.start = Some(false);
            }
            let at = if side { pos2(br.right() + 12.0, br.center().y - mg.size().y / 2.0) } else { pos2(br.left(), br.bottom() + 8.0) };
            ui.painter().galley(at, mg, p.muted_fg);
            outline(ui, bx, p);
            self.hits.insert("brief_cta".into(), bx);
            ui.add_space(10.0);
        }
        // ---- "Feito aqui: …": what the rows' actions did ----
        let did = count_line(counts, en);
        if !v.local.receipts.is_empty() && !did.is_empty() {
            let tg = wrapped(ui, sayf(en, "Feito aqui: {list}", &[("list", &did)]), crate::ds::font(13.0, crate::ds::weight::REGULAR), p.muted_fg, w - 22.0);
            let (r, _) = ui.allocate_exact_size(vec2(w, tg.size().y.max(16.0)), Sense::hover());
            icons::paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 7.0, r.top() + 8.0), Vec2::splat(14.0)), Icon::Check, 14.0, p.success);
            ui.painter().galley(pos2(r.left() + 22.0, r.top()), tg, p.muted_fg);
            self.hits.insert("brief_handled".into(), r);
            ui.add_space(10.0);
        }
        let sweep = sweep_rows(b, &v.local.gone);
        // ---- Precisa de você: 3 rows, "+N mais", "Dispensar N paradas…" ----
        if !g.needs.is_empty() {
            let shown: Vec<&Need> = g.needs.iter().copied().take(if v.more[0] { usize::MAX } else { NEEDS_ROWS }).collect();
            let more = g.needs.len() > NEEDS_ROWS;
            let sweep_line = !sweep.is_empty() && !v.sweeping;
            let h = HEAD_H + ROW_H * shown.len() as f32 + MORE_H * (usize::from(more) + usize::from(sweep_line)) as f32;
            let (bx, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
            fill(ui, bx, p);
            let head = self.brief_head(ui, bx, Icon::CircleAlert, format!("{} · {}", say(en, "Precisa de você"), g.total.needs), p);
            let mut y = head.bottom();
            let acts: [RowAct; 3] = [
                (Icon::Check, "Concluir (E)", "brief_need_conclude", true, Key::E),
                (Icon::Clock, "Adiar até amanhã 9h (S)", "brief_need_snooze", false, Key::S),
                (Icon::BellOff, "Dispensar até precisar de você (D)", "brief_need_dismiss", false, Key::D),
            ];
            for (i, &n) in shown.iter().enumerate() {
                let r = Rect::from_min_size(pos2(bx.left() + 1.0, y), vec2(w - 2.0, ROW_H));
                if i > 0 {
                    ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, p.border));
                }
                y += ROW_H;
                let late = n.verb == Verb::Decide && now_ms - n.since > 86_400_000;
                let sub = format!("{} · {}", verb(n.verb, en), sayf(en, "há {t}", &[("t", &ago_at(n.since, now_ms))]));
                let back = n.back.as_deref().and_then(|x| back_text(x, en));
                let focused = v.focus.as_deref() == Some(n.key.as_str());
                let ro = self.brief_row(ui, r, Row::Need(n), &sub, if late { p.destructive_text } else { p.muted_fg }, back, &acts, 0.0, focused, &format!("brief_need_{i}"), en, p);
                if ro.open {
                    out.open = Some(open(Row::Need(n)));
                }
                match ro.act {
                    Some(Key::E) => out.send.push(v.conclude(Row::Need(n))),
                    Some(Key::S) => out.send.push(v.snooze(Row::Need(n), tomorrow)),
                    Some(Key::D) => out.send.push(v.dismiss(Row::Need(n))),
                    _ => {}
                }
            }
            if more {
                let r = Rect::from_min_size(pos2(bx.left(), y), vec2(w, MORE_H));
                y += MORE_H;
                let text = if v.more[0] { say(en, "Mostrar menos").to_string() } else { sayf(en, "+{n} mais", &[("n", &(g.needs.len() - NEEDS_ROWS).to_string())]) };
                if self.brief_more(ui, r, v.more[0].then_some(Icon::ChevronUp), text, "brief_more_needs", p) {
                    v.more[0] = !v.more[0];
                }
            }
            if sweep_line {
                let r = Rect::from_min_size(pos2(bx.left(), y), vec2(w, MORE_H));
                let text = if sweep.len() == 1 { say(en, "Dispensar 1 parada…").to_string() } else { sayf(en, "Dispensar {n} paradas…", &[("n", &sweep.len().to_string())]) };
                if self.brief_more(ui, r, Some(Icon::BellOff), text, "brief_sweep_open", p) {
                    v.open_sweep(b);
                }
            }
            outline(ui, bx, p);
            ui.add_space(10.0);
        }
        // ---- Dispensar N paradas: the list to review, every row checked ----
        if v.sweeping && !sweep.is_empty() {
            let n = sweep.len();
            let title = if n == 1 { say(en, "Dispensar 1 parada").to_string() } else { sayf(en, "Dispensar {n} paradas", &[("n", &n.to_string())]) };
            let tg = wrapped(ui, title, crate::ds::body(crate::ds::weight::SEMIBOLD), p.foreground, w - 24.0);
            let dg = wrapped(ui, say(en, "Saem do Inbox só para você e voltam quando alguém precisar de você. Desmarque o que quer manter."), crate::ds::font(12.5, crate::ds::weight::REGULAR), p.muted_fg, w - 24.0);
            let top_h = 10.0 + tg.size().y + 2.0 + dg.size().y + 10.0;
            // one line (title, then "verbo · por quê" at the right) when every row fits whole; else two, the title
            // over its why, so a narrow window never cuts the title down to a few letters
            let tx0 = 12.0 + 14.0 + crate::ds::checkbox::SIZE / 2.0 + 18.0 + 8.0 + 10.0;
            let one = sweep.iter().all(|s| {
                let why = format!("{} · {}", verb(s.verb, en), why_text(&s.why, en));
                let tw = galley(ui, s.title.clone(), crate::ds::body(crate::ds::weight::REGULAR), p.foreground, f32::INFINITY).size().x;
                let ww = galley(ui, why, crate::ds::meta(), p.muted_fg, f32::INFINITY).size().x;
                tx0 + tw + 16.0 + ww + 12.0 <= w
            });
            let row_h = if one { 38.0 } else { ROW_H };
            let foot_h = 52.0;
            let (bx, _) = ui.allocate_exact_size(vec2(w, top_h + row_h * n as f32 + foot_h), Sense::hover());
            fill(ui, bx, p);
            let tgh = tg.size().y;
            ui.painter().galley(pos2(bx.left() + 12.0, bx.top() + 10.0), tg, p.foreground);
            ui.painter().galley(pos2(bx.left() + 12.0, bx.top() + 12.0 + tgh), dg, p.muted_fg);
            let mut y = bx.top() + top_h;
            ui.painter().hline(bx.x_range(), y, Stroke::new(1.0, p.border));
            for (i, s) in sweep.iter().enumerate() {
                let r = Rect::from_min_size(pos2(bx.left() + 1.0, y), vec2(w - 2.0, row_h));
                if i > 0 {
                    ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, p.border));
                }
                y += row_h;
                let resp = ui.interact(r, egui::Id::new(("brief_sweep_row", &s.key)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                if resp.hovered() {
                    lit(ui, r, p);
                }
                let on = v.picked.contains(&s.key);
                let cb = Rect::from_center_size(pos2(r.left() + 19.0, r.center().y), Vec2::splat(crate::ds::checkbox::SIZE));
                let t = crate::ds::checkbox::amount(ui.ctx(), egui::Id::new(("brief_sweep_check", &s.key)), on);
                crate::ds::checkbox::paint(ui.painter(), cb, t, resp.hovered(), false, false, true, ui.ctx());
                let icon = self.rooms.iter().find(|x| x.room_id == s.book).and_then(|x| x.icon);
                let tile = Rect::from_center_size(pos2(cb.right() + 18.0, r.center().y), Vec2::splat(16.0));
                crate::avatar::paint_room(ui.ctx(), ui.painter(), tile, &s.room, 4.0, icon.map(|ic| (s.book.as_str(), ic)));
                // "responder · a conversa seguiu sem você" at the right, whole; the title takes what is left
                let why = format!("{} · {}", verb(s.verb, en), why_text(&s.why, en));
                let tx = tile.right() + 10.0;
                let cut = if one {
                    let wg = galley(ui, why, crate::ds::meta(), p.muted_fg, (r.right() - 12.0 - tx) * 0.6);
                    let wx = r.right() - 12.0 - wg.size().x;
                    let ng = galley(ui, s.title.clone(), crate::ds::body(crate::ds::weight::REGULAR), p.foreground, wx - 10.0 - tx);
                    let cut = ng.elided;
                    ui.painter().galley(pos2(tx, r.center().y - ng.size().y / 2.0), ng, p.foreground);
                    ui.painter().galley(pos2(wx, r.center().y - wg.size().y / 2.0), wg, p.muted_fg);
                    cut
                } else {
                    let room = r.right() - 12.0 - tx;
                    let ng = galley(ui, s.title.clone(), crate::ds::body(crate::ds::weight::REGULAR), p.foreground, room);
                    let wg = galley(ui, why, crate::ds::meta(), p.muted_fg, room);
                    let cut = ng.elided;
                    let top = r.center().y - (ng.size().y + 2.0 + wg.size().y) / 2.0;
                    let nh = ng.size().y;
                    ui.painter().galley(pos2(tx, top), ng, p.foreground);
                    ui.painter().galley(pos2(tx, top + nh + 2.0), wg, p.muted_fg);
                    cut
                };
                self.hits.insert(format!("brief_sweep_row_{i}"), r);
                let resp = if cut { resp.on_hover_text(s.title.clone()) } else { resp };
                if resp.clicked() {
                    if on {
                        v.picked.retain(|k| *k != s.key);
                    } else {
                        v.picked.push(s.key.clone());
                    }
                }
            }
            let foot = Rect::from_min_max(pos2(bx.left(), y), bx.max);
            ui.painter().hline(foot.x_range(), foot.top(), Stroke::new(1.0, p.border));
            let picked = sweep.iter().filter(|s| v.picked.contains(&s.key)).count();
            let ok = Button::new(sayf(en, "Dispensar {n}", &[("n", &picked.to_string())])).size(Size::Sm).enabled(picked > 0);
            let cancel = Button::new(say(en, "Cancelar")).variant(Variant::Outline).size(Size::Sm);
            let (ow, cw) = (ok.measure(ui).x, cancel.measure(ui).x);
            let or = Rect::from_center_size(pos2(foot.right() - 12.0 - ow / 2.0, foot.center().y), vec2(ow, Size::Sm.height()));
            let cr = Rect::from_center_size(pos2(or.left() - 8.0 - cw / 2.0, foot.center().y), vec2(cw, Size::Sm.height()));
            self.hits.insert("brief_sweep_confirm".into(), or);
            self.hits.insert("brief_sweep_cancel".into(), cr);
            if place(ui, cr, ("sweep_cancel", &b.day), cancel).clicked() {
                v.sweeping = false;
            }
            if place(ui, or, ("sweep_ok", &b.day), ok).clicked() {
                out.send.extend(v.confirm_sweep(b, en, batch));
            }
            outline(ui, bx, p);
            self.hits.insert("brief_sweep".into(), bx);
            ui.add_space(10.0);
        }
        // ---- Parecem concluídas: 2 rows, ✓ and Não fechar on hover, "Concluir todas" ----
        if !g.done.is_empty() {
            let shown: Vec<&Done> = g.done.iter().copied().take(if v.more[1] { usize::MAX } else { DONE_ROWS }).collect();
            let more = g.done.len() > DONE_ROWS;
            let h = HEAD_H + ROW_H * shown.len() as f32 + if more { MORE_H } else { 0.0 };
            let (bx, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
            fill(ui, bx, p);
            let head = Rect::from_min_size(bx.min, vec2(w, HEAD_H));
            let all = Button::new(say(en, "Concluir todas")).variant(Variant::Outline).size(Size::Xs);
            let aw = all.measure(ui).x;
            icons::paint(ui.painter(), Rect::from_center_size(pos2(head.left() + 19.0, head.center().y), Vec2::splat(14.0)), Icon::Check, 14.0, p.muted_fg);
            let hg = galley(ui, format!("{} · {}", say(en, "Parecem concluídas"), g.total.done), crate::ds::font(13.0, crate::ds::weight::REGULAR), p.foreground, w - 32.0 - aw - 20.0);
            ui.painter().galley(pos2(head.left() + 32.0, head.center().y - hg.size().y / 2.0), hg, p.foreground);
            let ar = Rect::from_center_size(pos2(head.right() - 8.0 - aw / 2.0, head.center().y), vec2(aw, Size::Xs.height()));
            self.hits.insert("brief_conclude".into(), ar);
            if place(ui, ar, ("all", &b.day), all).clicked() {
                out.send.extend(v.conclude_all(b, en, batch));
                v.focus = None;
            }
            ui.painter().hline(head.x_range(), head.bottom(), Stroke::new(1.0, p.border));
            let mut y = head.bottom();
            let acts: [RowAct; 2] = [(Icon::Check, "Concluir (E)", "brief_done_conclude", true, Key::E), (Icon::X, "Não fechar (M)", "brief_done_keep", false, Key::M)];
            for (i, &d) in shown.iter().enumerate() {
                let r = Rect::from_min_size(pos2(bx.left() + 1.0, y), vec2(w - 2.0, ROW_H));
                if i > 0 {
                    ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, p.border));
                }
                y += ROW_H;
                let focused = v.focus.as_deref() == Some(d.key.as_str());
                let ro = self.brief_row(ui, r, Row::Done(d), &proof_text(d, en), p.muted_fg, None, &acts, 0.0, focused, &format!("brief_done_{i}"), en, p);
                if ro.open {
                    out.open = Some(open(Row::Done(d)));
                }
                match ro.act {
                    Some(Key::E) => out.send.push(v.conclude(Row::Done(d))),
                    Some(Key::M) => out.send.push(v.keep(Row::Done(d))),
                    _ => {}
                }
            }
            if more {
                let r = Rect::from_min_size(pos2(bx.left(), y), vec2(w, MORE_H));
                let text = if v.more[1] { say(en, "Mostrar menos").to_string() } else { sayf(en, "+{n} mais", &[("n", &(g.done.len() - DONE_ROWS).to_string())]) };
                if self.brief_more(ui, r, v.more[1].then_some(Icon::ChevronUp), text, "brief_more_done", p) {
                    v.more[1] = !v.more[1];
                }
            }
            outline(ui, bx, p);
            ui.add_space(10.0);
        }
        // ---- Paradas: 2 rows, each with "Lembrar" and its confirm under it ----
        if !g.stuck.is_empty() {
            let shown: Vec<&Stuck> = g.stuck.iter().copied().take(if v.more[2] { usize::MAX } else { STUCK_ROWS }).collect();
            let more = g.stuck.len() > STUCK_ROWS;
            let (cw, sw) = (Button::new(say(en, "Cancelar")).variant(Variant::Ghost).size(Size::Sm).measure(ui).x, Button::new(say(en, "Enviar")).size(Size::Sm).measure(ui).x);
            // the confirm: "Enviar na thread: <line>" wraps before Cancelar / Enviar (the box grows)
            let confirm = v.asking.as_ref().and_then(|k| shown.iter().find(|s| s.key == *k)).and_then(|s| s.who.as_ref()).map(|who| {
                let mut job = LayoutJob::default();
                job.append(&format!("{} ", say(en, "Enviar na thread:")), 0.0, TextFormat::simple(crate::ds::body(crate::ds::weight::REGULAR), p.muted_fg));
                job.append(&remind_text(who, en), 0.0, TextFormat::simple(crate::ds::body(crate::ds::weight::REGULAR), p.foreground));
                job.wrap.max_width = (w - 24.0 - cw - sw - 16.0).max(80.0);
                ui.fonts_mut(|f| f.layout_job(job))
            });
            let confirm_h = confirm.as_ref().map_or(0.0, |g| g.size().y.max(28.0) + 16.0);
            let h = HEAD_H + ROW_H * shown.len() as f32 + confirm_h + if more { MORE_H } else { 0.0 };
            let (bx, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
            fill(ui, bx, p);
            let head = self.brief_head(ui, bx, Icon::Clock, format!("{} · {}", say(en, "Paradas"), g.total.stuck), p);
            let mut y = head.bottom();
            for (i, &s) in shown.iter().enumerate() {
                let r = Rect::from_min_size(pos2(bx.left() + 1.0, y), vec2(w - 2.0, ROW_H));
                if i > 0 {
                    ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, p.border));
                }
                y += ROW_H;
                let asking = v.asking.as_deref() == Some(s.key.as_str());
                let remind = s.who.as_ref().filter(|_| !asking).map(|_| Button::new(say(en, "Lembrar")).variant(Variant::Outline).size(Size::Xs));
                let rw = remind.as_ref().map_or(0.0, |bt| bt.measure(ui).x + 12.0);
                let sub = format!(
                    "{}{}",
                    s.who.as_ref().map(|who| format!("{} · ", sayf(en, "espera {name}", &[("name", &who.name)]))).unwrap_or_default(),
                    sayf(en, "há {t}", &[("t", &ago_at(s.since, now_ms))])
                );
                let ro = self.brief_row(ui, r, Row::Stuck(s), &sub, p.muted_fg, None, &[], rw, false, &format!("brief_stuck_{i}"), en, p);
                if ro.open {
                    out.open = Some(open(Row::Stuck(s)));
                }
                if let Some(bt) = remind {
                    let bw = rw - 12.0;
                    let br = Rect::from_center_size(pos2(r.right() - 12.0 - bw / 2.0, r.center().y), vec2(bw, Size::Xs.height()));
                    self.hits.insert(format!("brief_remind_{i}"), br);
                    if place(ui, br, ("remind", &s.key), bt).clicked() {
                        (v.asking, v.error) = (Some(s.key.clone()), None);
                    }
                }
                if let (true, Some(gal), Some(who)) = (asking, confirm.clone(), s.who.as_ref()) {
                    let c = Rect::from_min_size(pos2(bx.left() + 1.0, y), vec2(w - 2.0, confirm_h));
                    y += confirm_h;
                    ui.painter().rect_filled(c, 0.0, theme::mix(p.card, p.muted, 0.4));
                    ui.painter().hline(c.x_range(), c.top(), Stroke::new(1.0, p.border));
                    ui.painter().galley(pos2(c.left() + 12.0, c.center().y - gal.size().y / 2.0), gal, p.foreground);
                    let sr = Rect::from_center_size(pos2(c.right() - 12.0 - sw / 2.0, c.center().y), vec2(sw, Size::Sm.height()));
                    let cr = Rect::from_center_size(pos2(sr.left() - 4.0 - cw / 2.0, c.center().y), vec2(cw, Size::Sm.height()));
                    self.hits.insert("brief_remind_send".into(), sr);
                    self.hits.insert("brief_remind_cancel".into(), cr);
                    let cancel = Button::new(say(en, "Cancelar")).variant(Variant::Ghost).size(Size::Sm).enabled(!v.sending);
                    if place(ui, cr, ("cancel", &s.key), cancel).clicked() {
                        v.asking = None;
                    }
                    let send = Button::new(say(en, "Enviar")).size(Size::Sm).enabled(!v.sending);
                    if place(ui, sr, ("send", &s.key), send).clicked() && !v.sending {
                        let op = Op::Remind { book: s.book.clone(), thread: s.thread.clone(), text: remind_text(who, en) };
                        out.remind = Some((s.key.clone(), s.title.clone(), who.name.clone(), op));
                    }
                }
            }
            if more {
                let r = Rect::from_min_size(pos2(bx.left(), y), vec2(w, MORE_H));
                let text = if v.more[2] { say(en, "Mostrar menos").to_string() } else { sayf(en, "+{n} mais", &[("n", &(g.stuck.len() - STUCK_ROWS).to_string())]) };
                if self.brief_more(ui, r, v.more[2].then_some(Icon::ChevronUp), text, "brief_more_stuck", p) {
                    v.more[2] = !v.more[2];
                }
            }
            outline(ui, bx, p);
        }
    }

    /// "Tudo em dia", once seen: one line (web SmartBrief `data-brief-end="line"`).
    fn brief_end_line(&mut self, ui: &mut egui::Ui, v: &mut View, counts: Counts, w: f32, en: bool, p: &Palette) {
        let words = count_line(counts, en);
        let r = ui
            .allocate_ui(vec2(w, 0.0), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.set_max_width(w);
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                    icons::paint(ui.painter(), r, Icon::Check, 14.0, p.success);
                    ui.label(egui::RichText::new(say(en, "Tudo em dia")).font(crate::ds::body(crate::ds::weight::MEDIUM)).color(p.foreground));
                    if !words.is_empty() {
                        ui.label(egui::RichText::new(format!("· {words}")).font(crate::ds::body(crate::ds::weight::REGULAR)).color(p.muted_fg));
                    }
                    let back = ui.add(egui::Label::new(egui::RichText::new(say(en, "voltar ao resumo")).underline().color(p.muted_fg)).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand);
                    self.hits.insert("brief_back".into(), back.rect);
                    if back.clicked() {
                        v.back_to_summary();
                    }
                });
            })
            .response
            .rect;
        self.hits.insert("brief_end".into(), r);
    }

    /// "Tudo em dia" (mock v5, note 6): Dex with no background, "X de Y triados em M min", the counts, "O que vem agora"
    /// and "Voltar ao resumo". No confetti.
    #[allow(clippy::too_many_arguments)]
    fn brief_end_card(&mut self, ui: &mut egui::Ui, v: &mut View, counts: Counts, (total, done): (usize, usize), w: f32, en: bool, p: &Palette) {
        let (img_w, img_h) = (132.0, 97.0);
        let tx_w = w - 16.0 - img_w - 14.0 - 16.0;
        let head = wrapped(ui, say(en, "Tudo em dia"), crate::ds::font(16.0, crate::ds::weight::SEMIBOLD), p.foreground, tx_w);
        let took = v.local.last.as_ref().and_then(|l| l.took).unwrap_or(1);
        let line = (total > 0).then(|| wrapped(ui, sayf(en, "{x} de {y} triados em {m} min", &[("x", &done.to_string()), ("y", &total.to_string()), ("m", &took.to_string())]), crate::ds::font(13.0, crate::ds::weight::REGULAR), p.muted_fg, tx_w));
        let words = count_line(counts, en);
        let tally = (!words.is_empty()).then(|| wrapped(ui, words, crate::ds::font(13.0, crate::ds::weight::REGULAR), p.muted_fg, tx_w));
        let text_h = head.size().y + line.as_ref().map_or(0.0, |g| g.size().y) + tally.as_ref().map_or(0.0, |g| g.size().y);
        let top_h = 28.0 + text_h.max(img_h - 12.0);
        // O que vem agora: the bold lead and its sentence, wrapped under the sun
        let mut job = LayoutJob::default();
        job.append(&format!("{} ", say(en, "O que vem agora.")), 0.0, TextFormat::simple(crate::ds::font(13.0, crate::ds::weight::MEDIUM), p.foreground));
        job.append(&next_line(counts, en), 0.0, TextFormat::simple(crate::ds::font(13.0, crate::ds::weight::REGULAR), p.muted_fg));
        job.wrap.max_width = w - 32.0 - 26.0;
        let next = ui.fonts_mut(|f| f.layout_job(job));
        let back = Button::new(say(en, "Voltar ao resumo")).variant(Variant::Outline).size(Size::Sm);
        let bs = back.measure(ui);
        let foot_h = 12.0 + next.size().y + 10.0 + bs.y + 14.0;
        let (bx, _) = ui.allocate_exact_size(vec2(w, top_h + foot_h), Sense::hover());
        fill(ui, bx, p);
        let top = Rect::from_min_size(bx.min, vec2(w, top_h));
        let ir = Rect::from_center_size(pos2(top.left() + 16.0 + img_w / 2.0, top.center().y), vec2(img_w, img_h));
        ui.painter().image(dex(ui.ctx()).id(), ir, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        self.hits.insert("brief_dex".into(), ir);
        let mut y = top.center().y - text_h / 2.0;
        let tx = ir.right() + 14.0;
        let hh = head.size().y;
        ui.painter().galley(pos2(tx, y), head, p.foreground);
        y += hh;
        for g in [line, tally].into_iter().flatten() {
            let gh = g.size().y;
            ui.painter().galley(pos2(tx, y), g, p.muted_fg);
            y += gh;
        }
        ui.painter().hline(bx.x_range(), top.bottom(), Stroke::new(1.0, p.border));
        let ny = top.bottom() + 12.0;
        icons::paint(ui.painter(), Rect::from_center_size(pos2(bx.left() + 24.0, ny + 9.0), Vec2::splat(16.0)), Icon::Sun, 16.0, p.muted_fg);
        let nh = next.size().y;
        ui.painter().galley(pos2(bx.left() + 42.0, ny), next, p.muted_fg);
        let br = Rect::from_min_size(pos2(bx.left() + 16.0, ny + nh + 10.0), bs);
        self.hits.insert("brief_back".into(), br);
        if place(ui, br, "end_back", back).clicked() {
            v.back_to_summary();
        }
        outline(ui, bx, p);
        self.hits.insert("brief_end".into(), bx);
    }

    /// Stopped midway (mock v5, note 8): "X de Y · faltam N", the rows still left (one line each), "Feito: …" and
    /// "Continuar (N)" (T).
    #[allow(clippy::too_many_arguments)]
    fn brief_partial(&mut self, ui: &mut egui::Ui, v: &mut View, rest: &[Row], counts: Counts, (total, done): (usize, usize), w: f32, en: bool, now_ms: i64, out: &mut Out, p: &Palette) {
        let mut job = LayoutJob::default();
        job.append(&sayf(en, "{x} de {y}", &[("x", &done.to_string()), ("y", &total.to_string())]), 0.0, TextFormat::simple(crate::ds::body(crate::ds::weight::SEMIBOLD), p.foreground));
        job.append(&format!(" · {}", sayf(en, "faltam {n}", &[("n", &rest.len().to_string())])), 0.0, TextFormat::simple(crate::ds::body(crate::ds::weight::REGULAR), p.muted_fg));
        job.wrap.max_width = w - 28.0;
        let head = ui.fonts_mut(|f| f.layout_job(job));
        let row_h = 32.0;
        let words = count_line(counts, en);
        let tally = (!words.is_empty()).then(|| wrapped(ui, sayf(en, "Feito: {list}", &[("list", &words)]), crate::ds::font(12.5, crate::ds::weight::REGULAR), p.muted_fg, w - 28.0));
        let go = Button::new(sayf(en, "Continuar ({n})", &[("n", &rest.len().to_string())])).kbd("T");
        let gs = go.measure(ui);
        let head_h = 12.0 + head.size().y + 10.0;
        let foot_h = tally.as_ref().map_or(0.0, |g| 10.0 + g.size().y) + 12.0 + gs.y + 12.0;
        let (bx, _) = ui.allocate_exact_size(vec2(w, head_h + row_h * rest.len() as f32 + foot_h), Sense::hover());
        fill(ui, bx, p);
        ui.painter().galley(pos2(bx.left() + 14.0, bx.top() + 12.0), head, p.foreground);
        let mut y = bx.top() + head_h;
        for (i, r) in rest.iter().enumerate() {
            let rr = Rect::from_min_size(pos2(bx.left() + 1.0, y), vec2(w - 2.0, row_h));
            ui.painter().hline(rr.x_range(), rr.top(), Stroke::new(1.0, p.border));
            y += row_h;
            let icon = self.rooms.iter().find(|x| x.room_id == r.book()).and_then(|x| x.icon);
            let tile = Rect::from_center_size(pos2(rr.left() + 21.0, rr.center().y), Vec2::splat(16.0));
            crate::avatar::paint_room(ui.ctx(), ui.painter(), tile, r.room(), 4.0, icon.map(|ic| (r.book(), ic)));
            let what = match r {
                Row::Need(n) => verb(n.verb, en).to_string(),
                Row::Done(_) => say(en, "parece concluída").into(),
                Row::Stuck(s) => match &s.who {
                    Some(who) => sayf(en, "espera {name}", &[("name", &who.name)]),
                    None => sayf(en, "parada há {t}", &[("t", &ago_at(s.since, now_ms))]),
                },
            };
            let font = crate::ds::font(13.0, crate::ds::weight::REGULAR);
            let wg = ui.painter().layout_no_wrap(what, crate::ds::meta(), p.muted_fg);
            let wx = rr.right() - 13.0 - wg.size().x;
            let mut x = tile.right() + 8.0;
            // the room's name, when there is room for it and for the title
            let room = ui.painter().layout_no_wrap(r.room().to_string(), font.clone(), p.muted_fg);
            if wx - x - room.size().x - 8.0 > 120.0 {
                let rw = room.size().x;
                ui.painter().galley(pos2(x, rr.center().y - room.size().y / 2.0), room, p.muted_fg);
                x += rw + 8.0;
            }
            let tg = galley(ui, r.title(), font, p.foreground, wx - 10.0 - x);
            ui.painter().galley(pos2(x, rr.center().y - tg.size().y / 2.0), tg, p.foreground);
            ui.painter().galley(pos2(wx, rr.center().y - wg.size().y / 2.0), wg, p.muted_fg);
            self.hits.insert(format!("brief_rest_{i}"), rr);
        }
        ui.painter().hline(bx.x_range(), y, Stroke::new(1.0, p.border));
        if let Some(g) = tally {
            y += 10.0;
            let gh = g.size().y;
            ui.painter().galley(pos2(bx.left() + 14.0, y), g, p.muted_fg);
            self.hits.insert("brief_tally".into(), Rect::from_min_size(pos2(bx.left() + 14.0, y), vec2(w - 28.0, gh)));
            y += gh;
        }
        let gr = Rect::from_min_size(pos2(bx.left() + 14.0, y + 12.0), gs);
        self.hits.insert("brief_continue".into(), gr);
        if place(ui, gr, "continue", go).clicked() {
            out.start = Some(true);
        }
        let lg = ui.painter().layout_no_wrap(say(en, "voltar ao resumo").into(), crate::ds::body(crate::ds::weight::REGULAR), p.muted_fg);
        let lr = Rect::from_min_size(pos2(gr.right() + 14.0, gr.center().y - lg.size().y / 2.0), lg.size());
        let resp = ui.interact(lr, egui::Id::new("brief_partial_back"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let c = if resp.hovered() { p.foreground } else { p.muted_fg };
        ui.painter().galley(lr.min, lg, c);
        ui.painter().hline(lr.x_range(), lr.bottom(), Stroke::new(1.0, c));
        self.hits.insert("brief_back".into(), lr);
        if resp.clicked() {
            v.back_to_summary();
        }
        outline(ui, bx, p);
        self.hits.insert("brief_end".into(), bx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brief() -> Brief {
        serde_json::from_value(json!({
            "day": "2026-12-23", "at": 0, "name": "Ana",
            "needs": [
                {"key": "r/e1", "book": "r", "room": "Produto", "thread": "e1", "title": "Plano do Q1", "since": 0, "verb": "decide", "refs": ["a40"]},
                {"key": "r/e2", "book": "r", "room": "Design", "thread": "e2", "title": "Frete", "since": 0, "verb": "approve", "back": "agent"},
                {"key": "r/main", "book": "r", "room": "Produto", "thread": "main", "title": "Produto", "since": 0, "verb": "do", "refs": ["b1", "b2"]},
                {"key": "r/e4", "book": "r", "room": "Design", "thread": "e4", "title": "Copy", "since": 0, "verb": "someday"}
            ],
            "done": [{"key": "r/e5", "book": "r", "room": "Produto", "thread": "e5", "title": "Review", "since": 0, "proof": "delivered"},
                     {"key": "r/e6", "book": "r", "room": "Produto", "thread": "e6", "title": "Deploy", "since": 0, "proof": "tasks"},
                     {"key": "r/e8", "book": "r", "room": "Produto", "thread": "e8", "title": "Login", "since": 0, "proof": "tasks"}],
            "stuck": [],
            "total": {"needs": 20, "done": 3, "stuck": 0},
            "sweep": [
                {"key": "r/e4", "book": "r", "room": "Design", "thread": "e4", "title": "Copy", "since": 0, "verb": "reply", "why": "moved", "refs": []},
                {"key": "r/e30", "book": "r", "room": "Vendas", "thread": "e30", "title": "Old", "since": 0, "verb": "review", "why": "read", "refs": []}
            ]
        }))
        .expect("a brief")
    }

    #[test]
    fn it_reads_v5_and_a_verb_it_does_not_know_still_shows() {
        let b = brief();
        assert_eq!(b.needs[1].back.as_deref(), Some("agent"));
        assert_eq!((b.needs[2].verb, b.needs[3].verb), (Verb::Do, Verb::Other));
        assert_eq!((verb(Verb::Do, false), verb(Verb::Other, true)), ("fazer", "reply"));
        assert_eq!(back_text("agent", false), Some("seu agent pede ok"));
        assert_eq!(back_text("later", false), None);
        assert_eq!(why_text("resolved", true), "the asker already solved it");
        // a summary from before v5: no sweep
        let old: Brief = serde_json::from_value(json!({"day": "d", "at": 0, "needs": [], "done": [], "stuck": [], "total": {"needs": 0, "done": 0, "stuck": 0}})).unwrap();
        assert!(old.sweep.is_empty());
    }

    #[test]
    fn the_rows_leave_at_once_and_a_refusal_brings_them_back() {
        let b = brief();
        let mut v = View::default();
        let a = v.dismiss(Row::Need(&b.needs[0]));
        assert_eq!(a.op, Op::Dismiss { rows: vec![DoneRow { book: "r".into(), thread: "e1".into(), refs: vec!["a40".into()] }], via: "row" });
        assert_eq!((a.failed, groups(&b, &v.local.gone).needs.len()), ("Não deu para dispensar.", 3));
        assert_eq!(receipt_counts(&v.local.receipts).dismissed, 1);
        v.put_back(&a.keys, &a.receipts);
        assert!(v.local.gone.is_empty() && v.local.receipts.is_empty());
        // a main's Dispensar clears its waits (run: resolve-many), it keeps its refs
        let a = v.dismiss(Row::Need(&b.needs[2]));
        assert_eq!(a.op, Op::Dismiss { rows: vec![DoneRow { book: "r".into(), thread: "main".into(), refs: vec!["b1".into(), "b2".into()] }], via: "row" });
    }

    #[test]
    fn the_sweep_starts_all_checked_and_counts_rows_past_the_card() {
        let b = brief();
        let mut v = View::default();
        v.open_sweep(&b);
        assert_eq!(v.picked, ["r/e4", "r/e30"]);
        let a = v.confirm_sweep(&b, false, 7).expect("two rows");
        assert_eq!((a.receipts[0].n, a.receipts[0].did, a.receipts[0].title.as_str()), (Some(2), Did::Dismissed, "2 dispensadas"));
        // e4 left the card; e30 was past it: both leave the count (20 - 2)
        let g = groups(&b, &v.local.gone);
        assert_eq!((g.needs.len(), g.total.needs), (3, 18));
        assert!(sweep_rows(&b, &v.local.gone).is_empty());
    }

    #[test]
    fn the_keys_walk_what_shows_and_act_by_box() {
        let b = brief();
        let mut v = View::default();
        // 3 needs and 2 done show (BOX_ROWS)
        assert_eq!(v.shown_rows(&b).len(), 5);
        v.row_key(&b, Key::J, 9);
        v.row_key(&b, Key::S, 9);
        assert_eq!(v.local.receipts[0].did, Did::Snoozed);
        assert_eq!(v.focus.as_deref(), Some("r/e2"));
        // M is for what looks done only
        assert_eq!(v.row_key(&b, Key::M, 9).2, false);
        // e1 left: e2, main and e4 show, then e5 and e6
        for _ in 0..4 {
            v.row_key(&b, Key::J, 9);
        }
        assert_eq!(v.focus.as_deref(), Some("r/e6"));
        let (a, _, _) = v.row_key(&b, Key::M, 9);
        assert_eq!(a.unwrap().op, Op::Keep { book: "r".into(), thread: "e6".into() });
        assert_eq!(v.row_key(&b, Key::D, 9).2, false, "D is not for what looks done");
    }

    #[test]
    fn the_end_counts_the_last_triage_and_continue_keeps_its_start() {
        let b = brief();
        let mut v = View::default();
        assert!(v.start_triage(&b, false, 0));
        let all = v.local.last.as_ref().unwrap().keys.len();
        v.exit_triage(crate::triage_focus::Exit { gone: vec!["r/e1".into()], receipts: vec![Receipt::new("r/e1", "Plano", Did::Done)], waiting: false }, 150_000);
        let (total, done, rest) = v.last_rest(&b);
        assert_eq!((total, done, rest.len(), v.local.end), (all, 1, all - 1, true));
        assert_eq!(v.local.last.as_ref().unwrap().took, Some(3));
        // Continuar: the same start, "X de Y" over all of it
        assert!(v.start_triage(&b, true, 200_000));
        assert_eq!((v.local.last.as_ref().unwrap().started, v.local.end), (0, false));
        v.back_to_summary();
        assert!(v.local.end_seen);
        let c = Counts { done: 4, snoozed: 3, replied: 1, dismissed: 3, kept: 1 };
        assert_eq!(count_line(c, false), "4 concluídas · 3 adiadas · 1 respondida · 3 dispensadas · 1 mantida aberta");
        assert_eq!(next_line(Counts::default(), false), "O próximo resumo chega amanhã às 9h.");
        assert_eq!(next_line(Counts { dismissed: 1, ..c }, true), "The snoozed ones come back tomorrow at 9am, in the next summary. The dismissed one comes back when someone needs you.");
    }
}
