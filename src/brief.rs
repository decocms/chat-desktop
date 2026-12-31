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
//!   action goes to the server at once; the row leaves now, and a refusal brings it back with its error. One row's
//!   action has 5 s of "Desfazer" (Z; `brief_undo`, decocms/chat#1763). "Feito aqui: …" counts what you did here.
//! - "N dispensadas · ver" opens "Dispensadas hoje" in place, each row with "Trazer de volta" (decocms/chat#1763).
//! - Dispensar is yours only (the room command `thread.dismiss` with `private: true`, no line in the room); it comes
//!   back when someone needs you there. A room's main has no dismissal: its waits are cleared instead
//!   (`resolve-many`), and the next ask brings it back.
//! - "Dispensar N paradas…" at the foot of "Precisa de você", only when the server offers rows (`sweep`), opens a list
//!   in place: each row checked, with why ("você leu e seguiu em frente"…); uncheck what stays and "Dispensar N".
//! - The triage is a continuous queue (decocms/chat#1763): while it is open the summary is built again and what came
//!   back joins it. Its end in place, only when nothing waits: "Tudo em dia" (Dex, "Feito hoje: N", the counts, "O que
//!   vem agora" and "Voltar ao resumo"), one line once it was seen; stopped midway, the summary with "Continuar
//!   triagem" (T).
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
use serde::{Deserialize, Serialize};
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

/// A thread you dismissed privately today that did not come back yet (inboxBrief.ts BriefDismissed, decocms/chat#1763):
/// "N dispensadas · ver" lists it with "Trazer de volta". `since`: when you dismissed it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Dismissed {
    pub key: String,
    pub book: String,
    pub room: String,
    pub thread: String,
    pub title: String,
    #[serde(deserialize_with = "ms")]
    pub since: i64,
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
    /// "N dispensadas · ver": what you dismissed privately today and is still out, newest first. Absent on a summary
    /// from before it (decocms/chat#1763).
    #[serde(default)]
    pub dismissed: Vec<Dismissed>,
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

/// A row as the summary had it, kept: the summary built again no longer has a row you settled, and the triage still
/// shows it with its stamp (web BriefLocal.rows), and "N dispensadas" still names it.
#[derive(Clone, Debug, PartialEq)]
pub enum OwnedRow {
    Need(Need),
    Done(Done),
    Stuck(Stuck),
}

impl OwnedRow {
    pub fn row(&self) -> Row<'_> {
        match self {
            OwnedRow::Need(r) => Row::Need(r),
            OwnedRow::Done(r) => Row::Done(r),
            OwnedRow::Stuck(r) => Row::Stuck(r),
        }
    }
}

impl Row<'_> {
    pub fn owned(self) -> OwnedRow {
        match self {
            Row::Need(r) => OwnedRow::Need(r.clone()),
            Row::Done(r) => OwnedRow::Done(r.clone()),
            Row::Stuck(r) => OwnedRow::Stuck(r.clone()),
        }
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

/// A row that left: its receipt line, and what the end counts. Kept on this device with the summary ("Feito hoje").
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
    /// When you did it (ms): a later line of the thread brings it back (`came_back`). None: from before that rule.
    #[serde(default)]
    pub at: Option<i64>,
    /// What needed you then (the row's waits and its "voltou"): a new ask, or a new "voltou", brings it back.
    #[serde(default)]
    pub refs: Vec<String>,
    #[serde(default)]
    pub back: Option<String>,
    /// A batch: what each of its `n` rows needed then, so each comes back on its own (`returned_keys`). Empty on one
    /// saved before this: it only counts.
    #[serde(default)]
    pub rows: Vec<ReceiptRow>,
}

/// One row of a batch's receipt.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReceiptRow {
    pub key: String,
    #[serde(default)]
    pub refs: Vec<String>,
    #[serde(default)]
    pub back: Option<String>,
}

impl Receipt {
    pub(crate) fn new(key: &str, title: &str, did: Did) -> Self {
        Receipt { key: key.into(), title: title.into(), did, n: None, who: None, until: None, at: None, refs: vec![], back: None, rows: vec![] }
    }

    /// One row's receipt, stamped with when (`now`) and what needed you then (web SmartBrief `stampOf`).
    pub(crate) fn of(row: Row, did: Did, now: i64) -> Self {
        let (refs, back) = match row {
            Row::Need(n) => (n.refs.clone(), n.back.clone()),
            _ => (vec![], None),
        };
        Receipt { at: Some(now), refs, back, ..Receipt::new(row.key(), row.title(), did) }
    }

    /// One receipt for a batch ("Concluir todas", "Dispensar N"): it counts each row, and each comes back on its own
    /// (web batchReceipt).
    fn batch(key: &str, title: &str, did: Did, rows: Vec<ReceiptRow>, now: i64) -> Self {
        Receipt { n: Some(rows.len()), at: Some(now), rows, ..Receipt::new(key, title, did) }
    }
}

/// What you did with each of `keys`, one receipt a thread: a batch's row as its own (web receiptsOf).
pub fn receipts_of(receipts: &[Receipt], keys: &[String]) -> Vec<Receipt> {
    let mut out = vec![];
    for r in receipts {
        if r.rows.is_empty() {
            out.extend(keys.contains(&r.key).then(|| r.clone()));
        } else {
            let mine = r.rows.iter().filter(|x| keys.contains(&x.key));
            out.extend(mine.map(|x| Receipt { at: r.at, refs: x.refs.clone(), back: x.back.clone(), ..Receipt::new(&x.key, "", r.did) }));
        }
    }
    out
}

/// The clock receipts are stamped with (ms).
pub fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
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

/// What a summary keeps (per message): what left, the receipts ("Feito hoje"), whether it shows "Tudo em dia" and
/// whether that was seen (one line from then on), what came back with a new answer, what you brought back from "N
/// dispensadas", and the rows you acted on as they were. The newest summary's is also kept on this device (`store`),
/// so "Feito hoje" survives a restart (web localStorage `vb.smartBrief`); another device starts at 0.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Local {
    pub gone: Vec<String>,
    pub receipts: Vec<Receipt>,
    pub end: bool,
    pub end_seen: bool,
    /// Came back after you acted on them (`came_back`): the triage says "voltou: nova resposta".
    pub answered: Vec<String>,
    /// Brought back from "N dispensadas" here, until the summary is built again without them.
    pub restored: Vec<String>,
    /// The rows you acted on, as the summary had them (not kept on disk).
    pub rows: HashMap<String, OwnedRow>,
}

impl Local {
    /// Open again: out of `gone`, its receipt goes (web unsettleLocal).
    pub fn unsettle(&mut self, key: &str) {
        self.gone.retain(|k| k != key);
        self.forget(&[key.to_string()]);
    }

    /// What you did with `keys` goes: a batch keeps, and counts, its other rows (web withoutReceipts).
    fn forget(&mut self, keys: &[String]) {
        self.receipts.retain_mut(|r| {
            if r.rows.is_empty() {
                return !keys.contains(&r.key);
            }
            r.rows.retain(|x| !keys.contains(&x.key));
            r.n = Some(r.rows.len());
            !r.rows.is_empty()
        });
    }

    /// The rows of `keys` leave, with what you did (`receipts`) in place of what you did with them before: a thread
    /// that came back counts once (web leaveLocal).
    fn leave(&mut self, keys: &[String], receipts: &[Receipt]) {
        self.forget(keys);
        for k in keys {
            if !self.gone.contains(k) {
                self.gone.push(k.clone());
            }
        }
        self.receipts.extend(receipts.iter().cloned());
    }

    pub fn remember(&mut self, row: Row) {
        self.rows.insert(row.key().to_string(), row.owned());
    }
}

/// "Feito hoje": what you did with this summary (a batch counts each row; web doneToday).
pub fn done_today(receipts: &[Receipt]) -> usize {
    receipts.iter().map(|r| r.n.unwrap_or(1)).sum()
}

/// A row of the summary as it is now came back after what you did with it (web cameBack): what needs you has an ask
/// you did not have then, or a new "voltou"; what looks done or is stuck has a newer line. A receipt with no `at`
/// never brings one back.
pub fn came_back(row: Row, r: &Receipt) -> bool {
    let Some(at) = r.at else { return false };
    match row {
        Row::Need(n) => n.refs.iter().any(|x| !r.refs.contains(x)) || n.back.as_ref().is_some_and(|b| r.back.as_ref() != Some(b)),
        _ => row.since() > at,
    }
}

/// The keys you acted on (gone) that the summary, built again, has back (web returnedKeys).
pub fn returned_keys(b: &Brief, local: &Local) -> Vec<String> {
    let did = receipts_of(&local.receipts, &local.gone);
    triage_rows(b, &[])
        .into_iter()
        .filter(|row| did.iter().rev().find(|r| r.key == row.key()).is_some_and(|r| came_back(*row, r)))
        .map(|row| row.key().to_string())
        .collect()
}

/// The continuous triage (web growQueue): `fresh` keys go right after the item on screen, so they are next; one already
/// in the queue moves there. The item on screen stays where it is.
pub fn grow_queue(keys: &[String], at: usize, fresh: &[String]) -> (Vec<String>, usize) {
    let cur = keys.get(at);
    let moved: Vec<&String> = fresh.iter().filter(|k| Some(*k) != cur).fold(vec![], |mut v, k| {
        if !v.contains(&k) {
            v.push(k);
        }
        v
    });
    if moved.is_empty() {
        return (keys.to_vec(), at);
    }
    let rest: Vec<String> = keys.iter().filter(|k| !moved.contains(k)).cloned().collect();
    let i = cur.and_then(|c| rest.iter().position(|k| k == c));
    let cut = i.map_or(0, |i| i + 1);
    let mut out = rest[..cut].to_vec();
    out.extend(moved.into_iter().cloned());
    out.extend(rest[cut..].iter().cloned());
    (out, i.unwrap_or(0))
}

/// The 5 s "Desfazer" (web undoStep, mock v9): how an action is taken back, or None. A room's main is never done nor
/// dismissed (its waits were cleared), and a reply or a reminder stays in the thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UndoStep {
    Reopen,
    Undismiss,
    Unsnooze,
    Unkeep,
}

pub fn undo_step(did: Did, thread: &str) -> Option<UndoStep> {
    match did {
        Did::Snoozed => Some(UndoStep::Unsnooze),
        Did::Kept => Some(UndoStep::Unkeep),
        _ if thread == "main" => None,
        Did::Done => Some(UndoStep::Reopen),
        Did::Dismissed => Some(UndoStep::Undismiss),
        Did::Replied | Did::Reminded => None,
    }
}

/// The request of an undo (web sendUndo): a done thread opens again (the waits Concluir cleared stay cleared: no route
/// for that), a private dismissal ends (`thread.undismiss` via undo), a snooze ends now, a keep is forgotten.
pub fn undo_op(book: &str, thread: &str, step: UndoStep, now: i64) -> Op {
    let (book, thread) = (book.to_string(), thread.to_string());
    match step {
        UndoStep::Reopen => Op::Reopen { book, thread },
        UndoStep::Undismiss => Op::Undismiss { book, thread, via: "undo" },
        UndoStep::Unsnooze => Op::Unsnooze { book, thread, now },
        UndoStep::Unkeep => Op::Unkeep { book, thread },
    }
}

/// How long "Desfazer" stays (mock v9: 5 s), and a failed one with "Tentar de novo".
pub const UNDO: Duration = Duration::from_secs(5);
pub const UNDO_FAILED: Duration = Duration::from_secs(10);

/// "N dispensadas · ver" (web dismissedList): what you dismissed here since the summary was built (newest first) and
/// the summary's list, minus what you brought back and what is in the summary again. Never a room's main.
pub fn dismissed_list(b: &Brief, local: &Local) -> Vec<Dismissed> {
    let shown: Vec<String> = triage_rows(b, &local.gone).iter().map(|r| r.key().to_string()).collect();
    let mut here: Vec<&Receipt> = local.receipts.iter().filter(|r| r.did == Did::Dismissed && r.n.is_none()).collect();
    here.sort_by_key(|r| std::cmp::Reverse(r.at.unwrap_or(0)));
    let mine = here.into_iter().filter_map(|r| {
        let owned = local.rows.get(&r.key);
        let row = owned.map(|o| o.row()).or_else(|| row(b, &r.key))?;
        (row.thread() != "main").then(|| Dismissed {
            key: row.key().into(),
            book: row.book().into(),
            room: row.room().into(),
            thread: row.thread().into(),
            title: row.title().into(),
            since: r.at.unwrap_or_else(now),
        })
    });
    let mut seen: Vec<String> = vec![];
    mine.chain(b.dismissed.iter().cloned())
        .filter(|d| {
            let ok = d.thread != "main" && !seen.contains(&d.key) && !local.restored.contains(&d.key) && !shown.contains(&d.key);
            seen.push(d.key.clone());
            ok
        })
        .collect()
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
    /// "Desfazer" of a snooze: it ends now (`POST /api/smart-inbox/snooze` with `undo: true`).
    Unsnooze { book: String, thread: String, now: i64 },
    /// "Desfazer" of "Manter aberta": forgotten (`POST /api/smart-inbox/keep` with `undo: true`).
    Unkeep { book: String, thread: String },
    /// The way back of a private dismissal: the room command `thread.undismiss` (via undo: the 5 s "Desfazer"; via
    /// list: "Trazer de volta", whose row then says "voltou: você trouxe de volta").
    Undismiss { book: String, thread: String, via: &'static str },
    /// The continuous triage: the summary of the day built again now (`POST /api/smart-inbox/brief`); the card changes
    /// in place, through the room.
    Refresh,
}

/// An action on the summary's rows: its rows left already (with their receipts), and its requests go now; a refusal
/// brings them back with `failed`.
#[derive(Clone, Debug, PartialEq)]
pub struct Act {
    pub keys: Vec<String>,
    pub receipts: Vec<Receipt>,
    /// What you had done with these rows before (they came back since): a refusal puts it back.
    pub before: Vec<Receipt>,
    pub op: Op,
    pub failed: &'static str,
    /// One row's action (not a batch): its "Desfazer" once the server took it.
    pub row: Option<OwnedRow>,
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
    /// "Dispensadas hoje" open, and the rows whose "Trazer de volta" is on its way.
    pub show_dismissed: bool,
    pub bringing: Vec<String>,
    /// The summary as this view last merged it (`merge`).
    seen: Option<Brief>,
    /// What was last written to this device (`store`).
    stored: String,
    /// `DECO_BRIEF` ran.
    preset: bool,
}

impl View {
    /// The rows leave now with their receipts; the request goes at once. One row's action gets 5 s of "Desfazer" once
    /// the server took it (decocms/chat#1763).
    fn act(&mut self, keys: Vec<String>, receipts: Vec<Receipt>, op: Op, failed: &'static str) -> Act {
        self.error = None;
        let before = receipts_of(&self.local.receipts, &keys);
        self.local.leave(&keys, &receipts);
        Act { keys, receipts, before, op, failed, row: None }
    }

    /// One row's action: stamped (`Receipt::of`), remembered, with its "Desfazer".
    fn act_one(&mut self, row: Row, did: Did, until: Option<i64>, op: Op, failed: &'static str) -> Act {
        self.local.remember(row);
        let receipt = Receipt { until, ..Receipt::of(row, did, now()) };
        Act { row: Some(row.owned()), ..self.act(vec![row.key().into()], vec![receipt], op, failed) }
    }

    /// The server refused: the rows are open again, with what you did with them `before` (web putBackLocal).
    pub fn put_back(&mut self, keys: &[String], receipts: &[Receipt], before: &[Receipt]) {
        self.local.gone.retain(|k| !keys.contains(k));
        self.local.receipts.retain(|r| !receipts.iter().any(|x| x.key == r.key));
        self.local.receipts.extend(before.iter().cloned());
    }

    pub fn conclude(&mut self, row: Row) -> Act {
        let op = Op::Done(vec![DoneRow { book: row.book().into(), thread: row.thread().into(), refs: row.refs() }]);
        self.act_one(row, Did::Done, None, op, "Não deu para concluir.")
    }

    pub fn snooze(&mut self, row: Row, until: i64) -> Act {
        let op = Op::Snooze { book: row.book().into(), thread: row.thread().into(), until };
        self.act_one(row, Did::Snoozed, Some(until), op, "Não deu para adiar.")
    }

    /// "Dispensar até precisar de você" on a row of "Precisa de você".
    pub fn dismiss(&mut self, row: Row) -> Act {
        let op = Op::Dismiss { rows: vec![DoneRow { book: row.book().into(), thread: row.thread().into(), refs: row.refs() }], via: "row" };
        self.act_one(row, Did::Dismissed, None, op, "Não deu para dispensar.")
    }

    /// "Não fechar": that thread is not offered as done again until a newer line.
    pub fn keep(&mut self, row: Row) -> Act {
        let op = Op::Keep { book: row.book().into(), thread: row.thread().into() };
        self.act_one(row, Did::Kept, None, op, "Não deu para manter aberta.")
    }

    /// "Concluir todas": every row that looks done, in one receipt.
    pub fn conclude_all(&mut self, b: &Brief, en: bool, batch: u64) -> Option<Act> {
        let rows: Vec<&Done> = groups(b, &self.local.gone).done;
        if rows.is_empty() {
            return None;
        }
        let n = rows.len();
        let needed = rows.iter().map(|r| ReceiptRow { key: r.key.clone(), refs: vec![], back: None }).collect();
        let receipt = Receipt::batch(&format!("batch:{n}:{batch}"), &sayf(en, "{n} concluídas", &[("n", &n.to_string())]), Did::Done, needed, now());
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
        // a sweep row does not carry its "voltou": its row in "Precisa de você" does
        let back = |key: &str| b.needs.iter().find(|r| r.key == key).and_then(|r| r.back.clone());
        let needed = rows.iter().map(|r| ReceiptRow { key: r.key.clone(), refs: r.refs.clone(), back: back(&r.key) }).collect();
        let receipt = Receipt::batch(&format!("sweep:{n}:{batch}"), &sayf(en, "{n} dispensadas", &[("n", &n.to_string())]), Did::Dismissed, needed, now());
        let op = Op::Dismiss { rows: rows.iter().map(|r| DoneRow { book: r.book.clone(), thread: r.thread.clone(), refs: r.refs.clone() }).collect(), via: "sweep" };
        Some(self.act(rows.iter().map(|r| r.key.clone()).collect(), vec![receipt], op, "Não deu para dispensar."))
    }

    /// "Triar agora", or "Continuar triagem": the rows still here, in order (the queue then grows as the summary does,
    /// `merge`). False: nothing to triage.
    pub fn start_triage(&mut self, b: &Brief) -> bool {
        let rows = triage_rows(b, &self.local.gone);
        if rows.is_empty() {
            return false;
        }
        for r in &rows {
            self.local.remember(*r);
        }
        (self.error, self.sweeping, self.focus, self.local.end, self.show_dismissed) = (None, false, None, false, false);
        true
    }

    /// The triage's exit (triage_focus.rs `Exit`): its rows leave with their receipts (all sent already). Nothing
    /// waiting: "Tudo em dia"; else the summary as it is, with "Continuar triagem" (web exitTriage).
    pub fn exit_triage(&mut self, b: &Brief, x: crate::triage_focus::Exit) {
        self.error = None;
        let handled = !x.receipts.is_empty() || x.waiting;
        for r in x.receipts {
            self.triage_receipt(r);
        }
        self.local.end = handled && triage_rows(b, &self.local.gone).is_empty();
    }

    /// The summary changed (built again): what came back after you acted on it is open again ("voltou: nova
    /// resposta"); what you brought back and is in it now leaves `restored`. Answers the keys that came back, None when
    /// this summary was merged already (web mergeBrief).
    pub fn merge(&mut self, b: &Brief) -> Option<Vec<String>> {
        if self.seen.as_ref() == Some(b) {
            return None;
        }
        self.seen = Some(b.clone());
        let back = returned_keys(b, &self.local);
        for k in &back {
            self.local.gone.retain(|g| g != k);
            self.local.answered.retain(|a| a != k);
            self.local.answered.push(k.clone());
        }
        // a summary built again with them on: "Tudo em dia" gives way to "Continuar triagem"
        if self.local.end && !triage_rows(b, &self.local.gone).is_empty() {
            self.local.end = false;
        }
        Some(back)
    }

    /// One row the triage handled: its receipt, in place of one it had (another action on it).
    pub(crate) fn triage_receipt(&mut self, r: Receipt) {
        self.local.leave(&[r.key.clone()], &[r]);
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
        let r = Receipt { who: Some(who.into()), at: Some(now()), ..Receipt::new(key, title, Did::Reminded) };
        self.local.leave(&[key.into()], &[r]);
    }

    /// "Trazer de volta" went: out of the list, and back in the summary at once if you dismissed it here.
    pub fn brought_back(&mut self, b: &Brief, key: &str) {
        self.bringing.retain(|k| k != key);
        self.local.restored.push(key.into());
        if self.local.gone.iter().any(|k| k == key) {
            self.local.unsettle(key);
        }
        if dismissed_list(b, &self.local).is_empty() {
            self.show_dismissed = false;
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
    // the continuous triage, "Desfazer" and "N dispensadas" (decocms/chat#1763, deco.chat thread 1bc9d93e)
    ("Feito hoje: {n}", "Done today: {n}"),
    ("{n} esperando", "{n} waiting"),
    ("Feito hoje: {d} · {n} esperando", "Done today: {d} · {n} waiting"),
    ("Continuar triagem", "Continue triage"),
    ("nova resposta", "new answer"),
    ("você trouxe de volta", "you brought it back"),
    ("Adiada", "Snoozed"),
    ("Dispensada", "Dismissed"),
    ("Desfazer", "Undo"),
    ("Não deu para desfazer.", "Couldn't undo it."),
    ("Tentar de novo", "Try again"),
    ("Fechar", "Close"),
    ("1 dispensada · ver", "1 dismissed · view"),
    ("{n} dispensadas · ver", "{n} dismissed · view"),
    ("Ver as dispensadas", "See the dismissed ones"),
    ("Dispensadas hoje", "Dismissed today"),
    (
        "Saíram do Inbox só para você. Voltam sozinhas quando alguém precisar de você, ou agora, se trouxer de volta.",
        "They left the Inbox for you only. They come back by themselves when someone needs you, or now, if you bring them back.",
    ),
    ("dispensada há {t}", "dismissed {t} ago"),
    ("Trazer de volta", "Bring back"),
    ("Não deu para trazer de volta.", "Could not bring it back."),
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
        "restored" => "você trouxe de volta",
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
    /// A row action of the summary: its rows come back if it failed; one row's gets its "Desfazer" if it went.
    Row { view: String, keys: Vec<String>, receipts: Vec<Receipt>, before: Vec<Receipt>, failed: &'static str, row: Option<OwnedRow> },
    /// Lembrar: its row leaves once it went.
    Remind { view: String, key: String, title: String, who: String },
    /// The triage's reply (triage_focus.rs): the outbox row's answer; the stamp waits for the thread's copy.
    Reply { client: String },
    /// The triage's E, S, D or M (triage_focus.rs `Save`): its stamp once it went, "Não deu para salvar." if not.
    Triage { view: String, receipt: Receipt, row: Option<OwnedRow> },
    /// "Desfazer" (its id): open again, or "Não deu para desfazer." with "Tentar de novo".
    Undo { id: u64 },
    /// "Trazer de volta" in "Dispensadas hoje".
    BringBack { view: String, key: String },
    /// The summary built again (the continuous triage): the card changes through the room, nothing to do here.
    Refresh,
}

/// The 5 s "Desfazer" on screen (web UndoBar): the last action of one row, on the server already.
#[derive(Clone, Debug, PartialEq)]
pub struct Undo {
    pub id: u64,
    pub view: String,
    pub row: OwnedRow,
    pub did: Did,
    pub step: UndoStep,
    pub state: UndoState,
    /// When it goes (none while it is on its way).
    pub until: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UndoState {
    Ready,
    Sending,
    Failed,
}

/// While the triage is open the summary is built again each minute, and this long after each action (web
/// REFRESH_MS, SETTLED_REFRESH_MS).
pub const REFRESH_EVERY: Duration = Duration::from_secs(60);
pub const REFRESH_AFTER: Duration = Duration::from_millis(1500);

/// Scripted runs (`DECO_BRIEF`, the screenshots) send nothing and keep nothing on disk.
fn scripted() -> bool {
    std::env::var("DECO_BRIEF").is_ok()
}

/// The newest summary's local state, kept on this device (web localStorage `vb.smartBrief`): what you did today
/// survives a restart ("Feito hoje"); only one summary, the newest (a message id never goes back).
mod store {
    use super::{Local, Receipt};
    use serde::{Deserialize, Serialize};

    #[derive(Default, Serialize, Deserialize)]
    struct Stored {
        id: String,
        gone: Vec<String>,
        receipts: Vec<Receipt>,
        #[serde(default)]
        answered: Vec<String>,
        #[serde(default)]
        restored: Vec<String>,
        #[serde(default)]
        end_seen: bool,
    }

    fn path() -> Option<std::path::PathBuf> {
        if super::scripted() {
            return None;
        }
        std::env::var_os("DECO_BRIEF_STORE").map(Into::into).or_else(|| Some(dirs::data_dir()?.join("deco-chat-desktop").join("inbox-brief.json")))
    }

    /// "room:42" → 42.
    fn msg_of(id: &str) -> i64 {
        id.rsplit(':').next().and_then(|m| m.parse().ok()).unwrap_or(0)
    }

    fn read() -> Option<Stored> {
        serde_json::from_slice(&std::fs::read(path()?).ok()?).ok()
    }

    /// What this device kept for summary `id`, if it is the one kept.
    pub fn load(id: &str) -> Option<Local> {
        let s = read().filter(|s| s.id == id)?;
        Some(Local { gone: s.gone, receipts: s.receipts, answered: s.answered, restored: s.restored, end_seen: s.end_seen, ..Local::default() })
    }

    /// Keeps `local` for summary `id` when it changed since `last` (what was written then), unless a newer summary is
    /// kept already. Answers what is kept now.
    pub fn save(id: &str, local: &Local, last: &str) -> String {
        let s = Stored {
            id: id.into(),
            gone: local.gone.clone(),
            receipts: local.receipts.clone(),
            answered: local.answered.clone(),
            restored: local.restored.clone(),
            end_seen: local.end_seen,
        };
        let text = serde_json::to_string(&s).unwrap_or_default();
        if text == last {
            return text;
        }
        let Some(p) = path() else { return text };
        if read().is_some_and(|old| old.id != id && msg_of(&old.id) > msg_of(id)) {
            return text;
        }
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(e) = std::fs::write(&p, &text) {
            eprintln!("error: inbox summary store: {e}");
        }
        text
    }
}

/// A summary changed: its view merges it, and the triage open on it grows (`Focus::merge`).
fn merge_into(v: &mut View, f: Option<&mut crate::triage_focus::Focus>, b: &Brief, now: Instant) {
    let Some(back) = v.merge(b) else { return };
    if let Some(f) = f {
        f.merge(b, &back, &v.local.gone, now);
    }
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
    /// The 5 s "Desfazer" on screen.
    pub undo: Option<Undo>,
    /// The continuous triage's next refresh (soon after an action), and the last one.
    refresh_at: Option<Instant>,
    refreshed: Option<Instant>,
    /// The open room last read for a newer summary while the triage is open (its Arc's address).
    room_seen: usize,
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
        Briefs {
            views: HashMap::new(),
            owner: None,
            drawn: None,
            next: 0,
            sent: HashMap::new(),
            tx,
            rx,
            preview: Default::default(),
            focus: None,
            reply_comp: None,
            reply_send: false,
            reply_wait: None,
            reply_retry: None,
            reply_scope: None,
            reply_warm: Default::default(),
            undo: None,
            refresh_at: None,
            refreshed: None,
            room_seen: 0,
        }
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
        self.send(Sent::Row { view: view.into(), keys: a.keys, receipts: a.receipts, before: a.before, failed: a.failed, row: a.row }, a.op, ctx);
    }

    /// The triage's E, S, D or M: sent now; its answer goes to the triage (or to its summary, once it left).
    pub(crate) fn save(&mut self, view: &str, s: crate::triage_focus::Save, ctx: &egui::Context) {
        self.send(Sent::Triage { view: view.into(), receipt: s.receipt, row: s.row }, s.op, ctx);
    }

    /// "Desfazer" for the last action of one row, for 5 s; none for what has no way back (undo_step), and the one on
    /// screen goes.
    pub(crate) fn offer_undo(&mut self, view: &str, row: OwnedRow, did: Did, now: Instant) {
        let thread = row.row().thread().to_string();
        self.undo = undo_step(did, &thread).map(|step| {
            self.next += 1;
            Undo { id: self.next, view: view.into(), row, did, step, state: UndoState::Ready, until: now + UNDO }
        });
    }

    /// "Desfazer" (or "Tentar de novo"): its way back goes now.
    pub(crate) fn run_undo(&mut self, ctx: &egui::Context) {
        let Some(u) = self.undo.as_mut().filter(|u| u.state != UndoState::Sending) else { return };
        u.state = UndoState::Sending;
        let (id, r) = (u.id, u.row.row());
        let op = undo_op(r.book(), r.thread(), u.step, now());
        let sid = self.id();
        self.sent.insert(sid, Sent::Undo { id });
        // scripted runs: the server's yes, at once (DECO_UNDO_DEMO=failed: its no)
        if scripted() {
            let _ = self.tx.send((sid, std::env::var("DECO_UNDO_DEMO").as_deref() != Ok("failed")));
            return;
        }
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        let origin = crate::jobs::origin();
        std::thread::spawn(move || {
            let ok = crate::person::saved(&origin, |pe| run(pe, &op)).unwrap_or(false);
            let _ = tx.send((sid, ok));
            ctx.request_repaint();
        });
    }

    /// The summary of the day built again now (the continuous triage; "Trazer de volta").
    fn refresh(&mut self, ctx: &egui::Context, now: Instant) {
        (self.refresh_at, self.refreshed) = (None, Some(now));
        if !scripted() {
            self.send(Sent::Refresh, Op::Refresh, ctx);
        }
    }

    /// The summary built again soon (after an action in the triage).
    pub(crate) fn refresh_soon(&mut self) {
        self.refresh_at = Some(Instant::now() + REFRESH_AFTER);
    }

    /// A summary built again: its view merges it, and the triage on it grows.
    pub(crate) fn merge(&mut self, key: &str, b: &Brief, now: Instant) {
        if let Some(v) = self.views.get_mut(key) {
            merge_into(v, self.focus.as_mut().filter(|f| f.view == key), b, now);
        }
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
        Op::Unsnooze { book, thread, now } => {
            let (status, _) = pe.api_post_status("/api/smart-inbox/snooze", json!({"book_id": book, "thread": thread, "until": now, "undo": true}))?;
            Ok((200..300).contains(&status))
        }
        Op::Unkeep { book, thread } => {
            let (status, _) = pe.api_post_status("/api/smart-inbox/keep", json!({"book_id": book, "thread": thread, "undo": true}))?;
            Ok((200..300).contains(&status))
        }
        // a dismissal that is not on any more (or a public one) answers an error: it did not go
        Op::Undismiss { book, thread, via } => Ok(pe.command(book, json!({"t": "thread.undismiss", "id": thread, "via": via})).is_ok()),
        Op::Refresh => {
            let (status, _) = pe.api_post_status("/api/smart-inbox/brief", json!({}))?;
            Ok((200..300).contains(&status))
        }
    }
}

/// What a scripted state asks of the app: the triage open (and whether it leaves at once), a "Desfazer" on screen.
#[derive(Default)]
struct Preset {
    focus: Option<(crate::triage_focus::Focus, bool)>,
    undo: Option<(OwnedRow, Did, UndoState)>,
}

/// The scripted state a summary opens in (`DECO_BRIEF`), for the screenshots; the triage's states open its focus mode
/// (triage_focus.rs), and `end*` leave it at once (true). Nothing is sent: the server's yes is taken as said.
fn preset(v: &mut View, b: &Brief, how: &str, en: bool, key: &str, now_ms: i64) -> Preset {
    use crate::triage_focus::{FKey, Focus, Snooze};
    let now = Instant::now();
    let local = chrono::Local::now();
    let tomorrow = tomorrow_at9(local);
    let ending = how.starts_with("end");
    let mut out = Preset::default();
    let mut f = if (ending || how.starts_with("triage")) && v.start_triage(b) { Focus::start(key, b, &v.local.gone, local.date_naive()) } else { None };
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
                // the snoozed one's "Desfazer", over the triage
                "triage-undo" => {
                    if let Some(r) = f.keys.get(1).and_then(|k| f.row_of(k)) {
                        out.undo = Some((r.owned(), Did::Snoozed, UndoState::Ready));
                    }
                }
                // the summary built again: the concluded one has a new ask, so it comes back next with "voltou: nova
                // resposta" (on screen here)
                "triage-answered" => {
                    for r in f.receipts().to_vec() {
                        v.triage_receipt(Receipt { at: Some(now_ms - 60_000), ..r });
                    }
                    v.seen = Some(b.clone());
                    let mut again = b.clone();
                    if let Some(n) = again.needs.first_mut() {
                        n.refs.push("a-new".into());
                    }
                    if let Some(back) = v.merge(&again) {
                        f.merge(&again, &back, &v.local.gone, now);
                    }
                    if let Some(i) = back_at(&f, &v.local.answered) {
                        f.go(i);
                    }
                }
                _ => {}
            }
            // what the triage did is the summary's at once ("Feito hoje")
            for r in f.receipts().to_vec() {
                v.triage_receipt(r);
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
        // Concluir on the first row: its "Desfazer" (undo-fail: the way back refused)
        "undo" | "undo-fail" => {
            if let Some(n) = b.needs.first() {
                let a = v.conclude(Row::Need(n));
                let state = if how == "undo" { UndoState::Ready } else { UndoState::Failed };
                out.undo = a.row.map(|r| (r, Did::Done, state));
            }
        }
        "dismissed" => v.show_dismissed = true,
        _ => {}
    }
    out.focus = f.map(|f| (f, ending));
    out
}

/// The item that came back, in the triage's queue.
fn back_at(f: &crate::triage_focus::Focus, answered: &[String]) -> Option<usize> {
    f.keys.iter().position(|k| answered.contains(k))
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
    preset: Preset,
    open: Option<(String, String)>,
    send: Vec<Act>,
    remind: Option<(String, String, String, Op)>,
    /// "Triar agora" / "Continuar triagem".
    start: bool,
    /// "Trazer de volta" on a row of "Dispensadas hoje".
    bring: Option<Dismissed>,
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
        let now = Instant::now();
        // the continuous triage: a newer summary in the open Inbox (the card edited in place) grows its queue, even
        // while the summary's message is not drawn under it
        let newer = self.brief.focus.as_ref().and_then(|f| {
            let (room, msg) = f.view.rsplit_once(':')?;
            let r = self.room.as_ref().filter(|r| r.room_id == room)?;
            let at = std::sync::Arc::as_ptr(r) as usize;
            if at == self.brief.room_seen {
                return None;
            }
            self.brief.room_seen = at;
            let msg: i64 = msg.parse().ok()?;
            r.messages.iter().find(|m| m.id == msg)?.card.as_ref().and_then(of).map(|b| (f.view.clone(), b))
        });
        if let Some((key, nb)) = newer {
            self.brief.merge(&key, &nb, now);
        }
        let b = &mut self.brief;
        // while it is open: on open, each minute, and soon after each action
        if b.focus.is_some() {
            let due = b.refresh_at.is_some_and(|t| now >= t) || b.refreshed.is_none_or(|t| now >= t + REFRESH_EVERY);
            if due {
                b.refresh(ctx, now);
            }
            let next = b.refresh_at.into_iter().chain(b.refreshed.map(|t| t + REFRESH_EVERY)).min();
            if let Some(t) = next {
                ctx.request_repaint_after(t.saturating_duration_since(now));
            }
        } else {
            b.refresh_at = None;
        }
        // "Desfazer" goes after its 5 s (a failed one after 10), never while its way back is on its way
        if let Some(u) = b.undo.as_ref().filter(|u| u.state != UndoState::Sending) {
            if now >= u.until {
                b.undo = None;
            } else {
                ctx.request_repaint_after(u.until - now);
            }
        }
        b.owner = b.drawn.take().or(b.owner.take()).filter(|_| smart);
        // leaving the Inbox: "Tudo em dia", seen, is one line from now on (the web's onDestroy, mock v5 note 6)
        if !smart {
            for v in b.views.values_mut().filter(|v| v.end_shown) {
                (v.end_shown, v.local.end_seen) = (false, true);
            }
        }
        while let Ok((id, ok)) = b.rx.try_recv() {
            match b.sent.remove(&id) {
                Some(Sent::Row { view, keys, receipts, before, failed, row }) => {
                    if !ok {
                        if let Some(v) = b.views.get_mut(&view) {
                            v.put_back(&keys, &receipts, &before);
                            v.error = Some(failed);
                        }
                    } else if let (Some(row), Some(r)) = (row, receipts.first()) {
                        b.offer_undo(&view, row, r.did, now);
                    } else {
                        // a batch has no "Desfazer"; the one of the action before it goes
                        b.undo = None;
                    }
                }
                Some(Sent::Remind { view, key, title, who }) => {
                    if let Some(v) = b.views.get_mut(&view) {
                        (v.sending, v.asking) = (false, None);
                        if ok {
                            v.reminded(&key, &title, &who);
                            b.undo = None;
                        } else {
                            v.error = Some("Não deu para lembrar.");
                        }
                    }
                }
                Some(Sent::Triage { view, receipt, row }) => {
                    let open = b.focus.as_mut().filter(|f| f.view == view);
                    let here = open.is_some();
                    if let Some(f) = open {
                        f.saved(receipt.clone(), ok, now);
                    }
                    if let Some(v) = b.views.get_mut(&view) {
                        if ok {
                            // the summary has it at once ("Feito hoje"); after the triage left, "Tudo em dia" when
                            // nothing is left
                            v.triage_receipt(receipt.clone());
                            if !here {
                                v.local.end = v.seen.as_ref().is_some_and(|s| triage_rows(s, &v.local.gone).is_empty());
                            }
                        } else if !here {
                            v.error = Some("Não deu para salvar.");
                        }
                    }
                    if ok {
                        if let Some(row) = row {
                            b.offer_undo(&view, row, receipt.did, now);
                        }
                        b.refresh_at = Some(now + REFRESH_AFTER);
                    }
                }
                Some(Sent::Undo { id }) => {
                    let Some(u) = b.undo.clone().filter(|u| u.id == id) else { continue };
                    if !ok {
                        b.undo = Some(Undo { state: UndoState::Failed, until: now + UNDO_FAILED, ..u });
                        continue;
                    }
                    b.undo = None;
                    // open again, here and in the triage (the item on screen again)
                    let key = u.row.row().key().to_string();
                    let focus = b.focus.as_mut().filter(|f| f.view == u.view);
                    let triage = focus.is_some();
                    if let Some(f) = focus {
                        f.unsettle(&key);
                    }
                    if let Some(v) = b.views.get_mut(&u.view) {
                        v.local.unsettle(&key);
                        v.local.answered.retain(|k| *k != key);
                        if !triage {
                            v.local.end = false;
                        }
                    }
                }
                Some(Sent::BringBack { view, key }) => {
                    if let Some(v) = b.views.get_mut(&view) {
                        if ok {
                            let seen = v.seen.clone();
                            if let Some(s) = seen {
                                v.brought_back(&s, &key);
                            }
                        } else {
                            v.bringing.retain(|k| *k != key);
                            v.error = Some("Não deu para trazer de volta.");
                        }
                    }
                    if ok {
                        b.refresh(ctx, now);
                    }
                }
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
        // a summary seen first in this run: what this device kept of it ("Feito hoje" across a restart)
        let mut v = self.brief.views.remove(&key).unwrap_or_else(|| View { local: store::load(&key).unwrap_or_default(), ..View::default() });
        // the summary built again (the continuous triage asks for it): what came back opens again, and the triage open
        // on it grows
        merge_into(&mut v, self.brief.focus.as_mut().filter(|f| f.view == key), b, Instant::now());
        let mut out = Out::default();
        if !v.preset {
            v.preset = true;
            if let Ok(how) = std::env::var("DECO_BRIEF") {
                out.preset = preset(&mut v, b, &how, en, &key, now_ms);
            }
        }
        // the keys: T opens the triage (its focus mode has its own; "Continuar" after a stop); over the rows J/K, and E
        // S D M Enter Esc on the focused one; never while typing, under a dialog, or with the triage open
        let queue = triage_rows(b, &v.local.gone).len();
        // "Tudo em dia" only when nothing is waiting (a row that arrives since takes the summary back)
        let end = v.local.end && queue == 0;
        if owns && self.brief.focus.is_none() && !self.keys_elsewhere(ui.ctx()) {
            let shown = if end { vec![] } else { v.shown_rows(b) };
            let focused = v.focus.as_ref().is_some_and(|k| shown.iter().any(|r| r.key() == k));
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
                        Key::T => queue > 0,
                        Key::J | Key::K => !shown.is_empty(),
                        _ => focused,
                    };
                    wanted && i.consume_key(egui::Modifiers::NONE, *k)
                })
                .map(|(_, mine)| mine)
            });
            match pressed {
                Some(Key::T) => out.start = true,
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
        if end && v.local.end_seen {
            self.brief_end_line(ui, &mut v, counts, w, en, p);
        } else if end {
            v.end_shown = true;
            let dismissed = dismissed_list(b, &v.local).len();
            self.brief_end_card(ui, &mut v, counts, dismissed, w, en, p);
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
        if out.start && v.start_triage(b) {
            // the triage opens over the room (triage_focus.rs), the queue as it is now; a new one reads its threads again
            self.brief.focus = crate::triage_focus::Focus::start(&key, b, &v.local.gone, chrono::Local::now().date_naive());
            self.brief.preview.reset();
            // the summary is built again now, then each minute while it is open (brief_tick)
            self.brief.refresh_at = Some(Instant::now());
            self.brief.room_seen = 0;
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
        if let Some(d) = out.bring.filter(|d| !v.bringing.contains(&d.key)) {
            v.error = None;
            if scripted() {
                v.brought_back(b, &d.key);
            } else {
                v.bringing.push(d.key.clone());
                self.brief.send(Sent::BringBack { view: key.clone(), key: d.key.clone() }, Op::Undismiss { book: d.book, thread: d.thread, via: "list" }, &ctx);
            }
        }
        // the newest summary's state, kept on this device
        if self.brief.drawn.as_ref().is_some_and(|(_, k)| *k == key) {
            v.stored = store::save(&key, &v.local, &v.stored);
        }
        self.brief.views.insert(key.clone(), v);
        if let Some((row, did, state)) = out.preset.undo {
            self.brief.offer_undo(&key, row, did, Instant::now());
            if let Some(u) = self.brief.undo.as_mut() {
                u.state = state;
                // the screenshots: it stays
                u.until = Instant::now() + Duration::from_secs(3600);
            }
        }
        if let Some((f, end)) = out.preset.focus {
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
        self.brief_more_at(ui, r, icon, text, hit, true, p)
    }

    /// `brief_more`, with or without the line over it (none for "N dispensadas · ver" alone, out of a box).
    #[allow(clippy::too_many_arguments)]
    fn brief_more_at(&mut self, ui: &mut egui::Ui, r: Rect, icon: Option<Icon>, text: String, hit: &str, line: bool, p: &Palette) -> bool {
        if line {
            ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, p.border));
        }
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
            // after you did something today: "Continuar triagem" with "Feito hoje: N · N esperando" (decocms/chat#1763)
            let done = done_today(&v.local.receipts);
            let bt = Button::new(say(en, if done > 0 { "Continuar triagem" } else { "Triar agora" })).size(Size::Lg).leading(Icon::List).kbd("T");
            let bs = bt.measure(ui);
            let m = triage_minutes(queue).to_string();
            let meta = if done > 0 {
                sayf(en, "Feito hoje: {d} · {n} esperando", &[("d", &done.to_string()), ("n", &queue.to_string())])
            } else if queue == 1 {
                sayf(en, "1 item · uns {m} min · opcional", &[("m", &m)])
            } else {
                sayf(en, "{n} itens · uns {m} min · opcional", &[("n", &queue.to_string()), ("m", &m)])
            };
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
                out.start = true;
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
        // "N dispensadas · ver": what you dismissed privately today (decocms/chat#1763)
        let dismissed = dismissed_list(b, &v.local);
        let dismissed_line = !dismissed.is_empty() && !v.show_dismissed;
        let dismissed_text = if dismissed.len() == 1 { say(en, "1 dispensada · ver").to_string() } else { sayf(en, "{n} dispensadas · ver", &[("n", &dismissed.len().to_string())]) };
        // ---- Precisa de você: 3 rows, "+N mais", "Dispensar N paradas…", "N dispensadas · ver" ----
        if !g.needs.is_empty() {
            let shown: Vec<&Need> = g.needs.iter().copied().take(if v.more[0] { usize::MAX } else { NEEDS_ROWS }).collect();
            let more = g.needs.len() > NEEDS_ROWS;
            let sweep_line = !sweep.is_empty() && !v.sweeping;
            let h = HEAD_H + ROW_H * shown.len() as f32 + MORE_H * (usize::from(more) + usize::from(sweep_line) + usize::from(dismissed_line)) as f32;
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
                y += MORE_H;
                let text = if sweep.len() == 1 { say(en, "Dispensar 1 parada…").to_string() } else { sayf(en, "Dispensar {n} paradas…", &[("n", &sweep.len().to_string())]) };
                if self.brief_more(ui, r, Some(Icon::BellOff), text, "brief_sweep_open", p) {
                    v.open_sweep(b);
                }
            }
            if dismissed_line {
                let r = Rect::from_min_size(pos2(bx.left(), y), vec2(w, MORE_H));
                if self.brief_more(ui, r, Some(Icon::EyeOff), dismissed_text.clone(), "brief_dismissed_open", p) {
                    (v.show_dismissed, v.sweeping, v.focus) = (true, false, None);
                }
            }
            outline(ui, bx, p);
            ui.add_space(10.0);
        } else if dismissed_line {
            // nothing needs you: the line alone, under the summary's top, with no box
            let (r, _) = ui.allocate_exact_size(vec2(w, MORE_H), Sense::hover());
            if self.brief_more_at(ui, r, Some(Icon::EyeOff), dismissed_text, "brief_dismissed_open", false, p) {
                (v.show_dismissed, v.sweeping, v.focus) = (true, false, None);
            }
            ui.add_space(10.0);
        }
        // ---- Dispensadas hoje: each row with "Trazer de volta" ----
        if v.show_dismissed && !dismissed.is_empty() {
            self.brief_dismissed(ui, v, b, &dismissed, w, en, now_ms, out, p);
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

    /// "Tudo em dia" (mock v5, note 6): Dex with no background, "Feito hoje: N", the counts, "O que vem agora" (with
    /// "Ver as dispensadas" when you dismissed some today) and "Voltar ao resumo". No confetti.
    #[allow(clippy::too_many_arguments)]
    fn brief_end_card(&mut self, ui: &mut egui::Ui, v: &mut View, counts: Counts, dismissed: usize, w: f32, en: bool, p: &Palette) {
        let (img_w, img_h) = (132.0, 97.0);
        let tx_w = w - 16.0 - img_w - 14.0 - 16.0;
        let head = wrapped(ui, say(en, "Tudo em dia"), crate::ds::font(16.0, crate::ds::weight::SEMIBOLD), p.foreground, tx_w);
        let done = done_today(&v.local.receipts);
        let line = Some(wrapped(ui, sayf(en, "Feito hoje: {n}", &[("n", &done.to_string())]), crate::ds::font(13.0, crate::ds::weight::REGULAR), p.muted_fg, tx_w));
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
        // "Ver as dispensadas", underlined, after the sentence (on a line of its own when it doesn't fit)
        let link = (dismissed > 0).then(|| ui.painter().layout_no_wrap(say(en, "Ver as dispensadas").into(), crate::ds::font(13.0, crate::ds::weight::REGULAR), p.muted_fg));
        let next_w = w - 32.0 - 26.0;
        let last_row_w = next.rows.last().map_or(0.0, |r| r.rect().right());
        let link_inline = link.as_ref().is_some_and(|l| last_row_w + 6.0 + l.size().x <= next_w);
        let link_h = match &link {
            Some(l) if !link_inline => l.size().y + 2.0,
            _ => 0.0,
        };
        let back = Button::new(say(en, "Voltar ao resumo")).variant(Variant::Outline).size(Size::Sm);
        let bs = back.measure(ui);
        let foot_h = 12.0 + next.size().y + link_h + 10.0 + bs.y + 14.0;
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
        let last_row = next.rows.last().map(|r| r.rect());
        ui.painter().galley(pos2(bx.left() + 42.0, ny), next, p.muted_fg);
        if let Some(l) = link {
            let at = match (link_inline, last_row) {
                (true, Some(r)) => pos2(bx.left() + 42.0 + r.right() + 6.0, ny + r.center().y - l.size().y / 2.0),
                _ => pos2(bx.left() + 42.0, ny + nh + 2.0),
            };
            let lr = Rect::from_min_size(at, l.size());
            let resp = ui.interact(lr, egui::Id::new("brief_dismissed_link"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            let c = if resp.hovered() { p.foreground } else { p.muted_fg };
            ui.painter().galley_with_override_text_color(lr.min, l, c);
            ui.painter().hline(lr.x_range(), lr.bottom(), Stroke::new(1.0, c));
            self.hits.insert("brief_dismissed_link".into(), lr);
            if resp.clicked() {
                v.back_to_summary();
                v.show_dismissed = true;
            }
        }
        let br = Rect::from_min_size(pos2(bx.left() + 16.0, ny + nh + link_h + 10.0), bs);
        self.hits.insert("brief_back".into(), br);
        if place(ui, br, "end_back", back).clicked() {
            v.back_to_summary();
        }
        outline(ui, bx, p);
        self.hits.insert("brief_end".into(), bx);
    }

    /// "Dispensadas hoje" (web SmartBrief `data-brief-dismissed`, mock v9): in place, under "Precisa de você". Its title,
    /// the line that says where they went, ✕; each row the room's icon, the title, "Sala · dispensada há X" and
    /// "Trazer de volta" (`thread.undismiss` via list: the row says "voltou: você trouxe de volta").
    #[allow(clippy::too_many_arguments)]
    fn brief_dismissed(&mut self, ui: &mut egui::Ui, v: &mut View, b: &Brief, list: &[Dismissed], w: f32, en: bool, now_ms: i64, out: &mut Out, p: &Palette) {
        let tg = wrapped(ui, say(en, "Dispensadas hoje"), crate::ds::body(crate::ds::weight::SEMIBOLD), p.foreground, w - 12.0 - 40.0);
        let dg = wrapped(
            ui,
            say(en, "Saíram do Inbox só para você. Voltam sozinhas quando alguém precisar de você, ou agora, se trouxer de volta."),
            crate::ds::font(12.5, crate::ds::weight::REGULAR),
            p.muted_fg,
            w - 12.0 - 40.0,
        );
        let top_h = 10.0 + tg.size().y + 2.0 + dg.size().y + 10.0;
        let (bx, _) = ui.allocate_exact_size(vec2(w, top_h + ROW_H * list.len() as f32), Sense::hover());
        fill(ui, bx, p);
        let tgh = tg.size().y;
        ui.painter().galley(pos2(bx.left() + 12.0, bx.top() + 10.0), tg, p.foreground);
        ui.painter().galley(pos2(bx.left() + 12.0, bx.top() + 12.0 + tgh), dg, p.muted_fg);
        // ✕ (IconButton icon-sm)
        let xr = Rect::from_min_size(pos2(bx.right() - 8.0 - 28.0, bx.top() + 6.0), Vec2::splat(28.0));
        let xresp = ui.interact(xr, egui::Id::new(("brief_dismissed_close", &b.day)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if xresp.hovered() {
            ui.painter().rect_filled(xr, radius::MD, p.accent);
        }
        icons::paint(ui.painter(), Rect::from_center_size(xr.center(), Vec2::splat(16.0)), Icon::X, 16.0, p.muted_fg);
        self.hits.insert("brief_dismissed_close".into(), xr);
        if xresp.ds_tooltip(say(en, "Fechar")).clicked() {
            v.show_dismissed = false;
        }
        let mut y = bx.top() + top_h;
        let font = crate::ds::body(crate::ds::weight::REGULAR);
        for (i, d) in list.iter().enumerate() {
            let r = Rect::from_min_size(pos2(bx.left() + 1.0, y), vec2(w - 2.0, ROW_H));
            ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, p.border));
            y += ROW_H;
            let bt = Button::new(say(en, "Trazer de volta")).variant(Variant::Outline).size(Size::Xs).leading(Icon::ReplyBack).enabled(!v.bringing.contains(&d.key));
            let bw = bt.measure(ui).x;
            let br = Rect::from_center_size(pos2(r.right() - 8.0 - bw / 2.0, r.center().y), vec2(bw, Size::Xs.height()));
            let icon = self.rooms.iter().find(|x| x.room_id == d.book).and_then(|x| x.icon);
            let tile = Rect::from_center_size(pos2(r.left() + 20.0, r.center().y), Vec2::splat(16.0));
            crate::avatar::paint_room(ui.ctx(), ui.painter(), tile, &d.room, 4.0, icon.map(|ic| (d.book.as_str(), ic)));
            let tx = tile.right() + 10.0;
            let tw = br.left() - 10.0 - tx;
            let t1 = galley(ui, d.title.clone(), font.clone(), p.foreground, tw);
            let sub = format!("{} · {}", d.room, sayf(en, "dispensada há {t}", &[("t", &ago_at(d.since, now_ms))]));
            let t2 = galley(ui, sub, crate::ds::meta(), p.muted_fg, tw);
            let top = r.center().y - (t1.size().y + t2.size().y) / 2.0;
            let (cut, h1) = (t1.elided, t1.size().y);
            ui.painter().galley(pos2(tx, top), t1, p.foreground);
            ui.painter().galley(pos2(tx, top + h1), t2, p.muted_fg);
            let tresp = ui.interact(Rect::from_min_max(r.min, pos2(br.left() - 4.0, r.bottom())), egui::Id::new(("brief_dismissed_row", &d.key)), Sense::hover());
            if cut {
                tresp.on_hover_text(d.title.clone());
            }
            self.hits.insert(format!("brief_dismissed_row_{i}"), r);
            self.hits.insert(format!("brief_bring_back_{i}"), br);
            if place(ui, br, ("bring_back", &d.key), bt).clicked() {
                out.bring = Some(d.clone());
            }
        }
        outline(ui, bx, p);
        self.hits.insert("brief_dismissed".into(), bx);
    }

    /// The 5 s "Desfazer" (web UndoBar, mock v9), over the room's card at its foot: what happened ("Concluída · <título>")
    /// and "Desfazer Z"; failed, "Não deu para desfazer." with "Tentar de novo" and ✕. Over the triage it is centred on
    /// the item, not on its thread column. Z, ⌘Z or Ctrl+Z when no text field has the keys (Shift and Alt never).
    /// Drawn each frame after the triage (main.rs), in the smart Inbox only.
    pub(crate) fn brief_undo(&mut self, ctx: &egui::Context, surface: Rect, p: &Palette) {
        if !self.in_smart() {
            return;
        }
        let Some(u) = self.brief.undo.clone() else { return };
        let en = crate::i18n::english();
        // the key, when nothing else has the keyboard
        if u.state != UndoState::Sending && !self.keys_elsewhere(ctx) {
            let pressed = ctx.input_mut(|i| {
                let m = i.modifiers;
                let hit = i.key_pressed(egui::Key::Z) && !m.shift && !m.alt;
                if hit {
                    i.consume_key(m, egui::Key::Z);
                }
                hit
            });
            if pressed {
                self.brief.run_undo(ctx);
                return;
            }
        }
        let triage = self.brief.focus.is_some();
        let cx = if triage { surface.left() + (surface.width() - crate::triage_focus::ASIDE_W.min((surface.width()) * 0.45)) / 2.0 } else { surface.center().x };
        let (icon, word) = match u.did {
            Did::Done => (Icon::Check, say(en, "Concluída")),
            Did::Snoozed => (Icon::Clock, say(en, "Adiada")),
            Did::Kept => (Icon::X, say(en, "Mantida aberta")),
            _ => (Icon::BellOff, say(en, "Dispensada")),
        };
        let failed = u.state == UndoState::Failed;
        let c = crate::ds::colors(ctx);
        let text_font = crate::ds::font(14.0, crate::ds::weight::REGULAR);
        let max_w = (surface.width() - 24.0).min(560.0);
        let button = if failed {
            Button::new(say(en, "Tentar de novo")).variant(Variant::Ghost).size(Size::Sm)
        } else {
            Button::new(say(en, "Desfazer")).variant(Variant::Ghost).size(Size::Sm).leading(Icon::ReplyBack).kbd("Z").enabled(u.state != UndoState::Sending)
        };
        let id = egui::Id::new("brief_undo");
        egui::Area::new(id).order(egui::Order::Foreground).fixed_pos(surface.min).constrain(false).show(ctx, |ui| {
            let bs = button.measure(ui);
            let close_w = if failed { 4.0 + 28.0 } else { 0.0 };
            let fixed = 14.0 + 16.0 + 8.0 + 8.0 + bs.x + close_w + 6.0;
            let mut job = LayoutJob::default();
            if failed {
                job.append(say(en, "Não deu para desfazer."), 0.0, TextFormat::simple(text_font.clone(), p.foreground));
            } else {
                job.append(word, 0.0, TextFormat::simple(crate::ds::font(14.0, crate::ds::weight::MEDIUM), p.foreground));
                job.append(&format!(" · {}", u.row.row().title()), 0.0, TextFormat::simple(text_font.clone(), p.muted_fg));
            }
            job.wrap = TextWrapping::truncate_at_width((max_w - fixed).max(40.0));
            let text = ui.fonts_mut(|f| f.layout_job(job));
            let wd = fixed + text.size().x;
            let rect = Rect::from_center_size(pos2(cx, surface.bottom() - 80.0 - 20.0), vec2(wd, 44.0));
            let painter = ui.painter().clone();
            painter.extend(crate::ds::elevation::outer(rect, 12.0, &crate::ds::elevation::SHADOW_LG));
            painter.rect_filled(rect, 12.0, p.muted);
            painter.rect_stroke(rect, 12.0, Stroke::new(1.0, c.hairline), egui::StrokeKind::Outside);
            let cy = rect.center().y;
            let mut x = rect.left() + 14.0;
            let (ic, ic_c) = if failed { (Icon::CircleAlert, p.destructive_text) } else { (icon, p.muted_fg) };
            icons::paint(&painter, Rect::from_center_size(pos2(x + 8.0, cy), Vec2::splat(16.0)), ic, 16.0, ic_c);
            x += 16.0 + 8.0;
            let tw = text.size().x;
            painter.galley(pos2(x, cy - text.size().y / 2.0), text, p.foreground);
            x += tw + 8.0;
            let br = Rect::from_min_size(pos2(x, cy - bs.y / 2.0), bs);
            self.hits.insert("brief_undo".into(), rect);
            self.hits.insert(if failed { "brief_undo_retry".into() } else { "brief_undo_button".into() }, br);
            if place(ui, br, "brief_undo_button", button).clicked() {
                self.brief.run_undo(ctx);
            }
            if failed {
                let xr = Rect::from_min_size(pos2(br.right() + 4.0, cy - 14.0), Vec2::splat(28.0));
                let resp = ui.interact(xr, egui::Id::new("brief_undo_close"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                if resp.hovered() {
                    painter.rect_filled(xr, radius::MD, p.accent);
                }
                icons::paint(&painter, Rect::from_center_size(xr.center(), Vec2::splat(16.0)), Icon::X, 16.0, p.muted_fg);
                self.hits.insert("brief_undo_close".into(), xr);
                if resp.ds_tooltip(say(en, "Fechar")).clicked() {
                    self.brief.undo = None;
                }
            }
        });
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
    fn what_came_back_opens_again_and_only_with_a_new_ask_or_a_newer_line() {
        let b = brief();
        let mut v = View::default();
        v.merge(&b);
        // Concluir on e1 (ask a40), Não fechar on e5 (its line at 0)
        v.conclude(Row::Need(&b.needs[0]));
        v.keep(Row::Done(&b.done[0]));
        let at = v.local.receipts[1].at.unwrap();
        assert_eq!(v.local.receipts[0].refs, ["a40"]);
        // the same summary again: nothing comes back
        let mut same = b.clone();
        same.at = 1;
        assert_eq!(v.merge(&same), Some(vec![]));
        assert_eq!(v.merge(&same), None, "merged already");
        // a new ask on e1, a newer line on e5
        let mut again = same.clone();
        again.needs[0].refs.push("a41".into());
        again.done[0].since = at + 1000;
        assert_eq!(v.merge(&again), Some(vec!["r/e1".into(), "r/e5".into()]));
        assert!(v.local.gone.is_empty());
        assert_eq!(v.local.answered, ["r/e1", "r/e5"]);
        // "Feito hoje" still counts both
        assert_eq!(done_today(&v.local.receipts), 2);
        // a new "voltou" brings one back too; a receipt with no `at` never does
        let r = Receipt { at: Some(0), ..Receipt::new("r/e2", "Frete", Did::Dismissed) };
        let mut n = b.needs[1].clone();
        assert!(!came_back(Row::Need(&n), &Receipt { back: Some("agent".into()), ..r.clone() }));
        n.back = Some("restored".into());
        assert!(came_back(Row::Need(&n), &Receipt { back: Some("agent".into()), ..r.clone() }));
        assert!(!came_back(Row::Need(&n), &Receipt { at: None, ..r }));
    }

    /// `brief()` with an ask on e4, which "Dispensar N paradas…" offers too (with e30, past the card).
    fn stale() -> Brief {
        let mut b = brief();
        b.needs[3].refs = vec!["d1".into()];
        b.sweep[0].refs = vec!["d1".into()];
        b
    }

    /// `b` built again, with `change`.
    fn again(b: &Brief, change: impl FnOnce(&mut Brief)) -> Brief {
        let mut b = Brief { at: b.at + 1, ..b.clone() };
        change(&mut b);
        b
    }

    fn sweep_all(v: &mut View, b: &Brief) -> Act {
        v.open_sweep(b);
        v.confirm_sweep(b, false, 7).expect("rows to dismiss")
    }

    #[test]
    fn a_new_ask_after_dispensar_n_brings_back_that_row_only() {
        let b = stale();
        let mut v = View::default();
        v.merge(&b);
        sweep_all(&mut v, &b);
        // the same rows again, or the ask you had then already settled: nothing comes back
        let same = again(&b, |_| ());
        assert_eq!(v.merge(&same), Some(vec![]));
        let settled = again(&same, |b| b.needs[3].refs.clear());
        assert_eq!(v.merge(&settled), Some(vec![]));
        // a new ask on e4: it alone is open again, with "voltou: nova resposta"
        let asked = again(&settled, |b| b.needs[3].refs = vec!["d1".into(), "d2".into()]);
        assert_eq!(v.merge(&asked), Some(vec!["r/e4".into()]));
        assert_eq!((v.local.gone.clone(), v.local.answered.clone()), (vec!["r/e30".to_string()], vec!["r/e4".to_string()]));
        assert_eq!(done_today(&v.local.receipts), 2, "what you did still counts");
        // then the other one, by itself (it was past the card)
        let both = again(&asked, |b| {
            let e30 = Need { key: "r/e30".into(), thread: "e30".into(), refs: vec!["f1".into()], ..b.needs[0].clone() };
            b.needs.push(e30);
        });
        assert_eq!(v.merge(&both), Some(vec!["r/e30".into()]));
    }

    #[test]
    fn a_new_voltou_after_dispensar_n_brings_it_back_and_the_one_it_had_does_not() {
        let mut b = stale();
        b.needs[3].back = Some("agent".into());
        let mut v = View::default();
        v.merge(&b);
        sweep_all(&mut v, &b);
        let same = again(&b, |_| ());
        assert_eq!(v.merge(&same), Some(vec![]));
        let called = again(&same, |b| b.needs[3].back = Some("mention".into()));
        assert_eq!(v.merge(&called), Some(vec!["r/e4".into()]));
    }

    #[test]
    fn a_newer_line_or_an_ask_after_concluir_todas_brings_back_that_row_only() {
        let b = brief();
        let mut v = View::default();
        v.merge(&b);
        v.conclude_all(&b, false, 1).expect("three rows");
        let same = again(&b, |_| ());
        assert_eq!(v.merge(&same), Some(vec![]));
        let line = again(&same, |b| b.done[0].since = now() + 60_000);
        assert_eq!(v.merge(&line), Some(vec!["r/e5".into()]));
        // e6 needs you now
        let ask = again(&line, |b| {
            let e6 = b.done.remove(1);
            let need = Need { key: e6.key, thread: e6.thread, refs: vec!["g1".into()], ..b.needs[0].clone() };
            b.needs.push(need);
        });
        assert_eq!(v.merge(&ask), Some(vec!["r/e6".into()]));
        assert_eq!(v.local.gone, ["r/e8"]);
        assert_eq!(done_today(&v.local.receipts), 3);
    }

    #[test]
    fn a_thread_settled_again_counts_once_in_feito_hoje() {
        let b = stale();
        let mut v = View::default();
        v.merge(&b);
        // after a batch: two threads, then one of them again
        sweep_all(&mut v, &b);
        let asked = again(&b, |b| b.needs[3].refs.push("d2".into()));
        v.merge(&asked);
        v.conclude(Row::Need(&asked.needs[3]));
        assert_eq!(receipt_counts(&v.local.receipts), Counts { done: 1, dismissed: 1, ..Counts::default() });
        // after an action of its own
        v.snooze(Row::Need(&asked.needs[0]), 9);
        let more = again(&asked, |b| b.needs[0].refs.push("a41".into()));
        assert_eq!(v.merge(&more), Some(vec!["r/e1".into()]));
        v.conclude(Row::Need(&more.needs[0]));
        assert_eq!(receipt_counts(&v.local.receipts), Counts { done: 2, dismissed: 1, ..Counts::default() });
        // "Lembrar" twice
        v.reminded("r/e7", "Webhook", "Bia");
        v.local.gone.retain(|k| k != "r/e7");
        v.reminded("r/e7", "Webhook", "Bia");
        assert_eq!(done_today(&v.local.receipts), 4);
    }

    #[test]
    fn desfazer_on_a_row_that_came_back_from_a_batch_leaves_the_others_settled() {
        let b = stale();
        let mut v = View::default();
        v.merge(&b);
        assert!(sweep_all(&mut v, &b).row.is_none(), "a batch has no Desfazer");
        let asked = again(&b, |b| b.needs[3].refs.push("d2".into()));
        v.merge(&asked);
        assert!(v.conclude(Row::Need(&asked.needs[3])).row.is_some());
        // "Desfazer" (brief_tick, Sent::Undo): e4 is open, e30 is not
        v.local.unsettle("r/e4");
        assert_eq!((v.local.gone.clone(), done_today(&v.local.receipts)), (vec!["r/e30".to_string()], 1));
        let same = again(&asked, |_| ());
        assert_eq!(v.merge(&same), Some(vec![]));
    }

    #[test]
    fn a_refusal_after_a_batch_keeps_what_you_did_before() {
        let b = stale();
        let mut v = View::default();
        v.merge(&b);
        // the batch itself refused: all its rows are open, nothing counts
        let a = sweep_all(&mut v, &b);
        v.put_back(&a.keys, &a.receipts, &a.before);
        assert!(v.local.gone.is_empty() && v.local.receipts.is_empty());
        // e4 came back from a batch, and its next action is refused: the two still count, once each
        sweep_all(&mut v, &b);
        let asked = again(&b, |b| b.needs[3].refs.push("d2".into()));
        v.merge(&asked);
        let a = v.snooze(Row::Need(&asked.needs[3]), 9);
        v.put_back(&a.keys, &a.receipts, &a.before);
        assert_eq!(v.local.gone, ["r/e30"]);
        assert_eq!(receipt_counts(&v.local.receipts), Counts { dismissed: 2, ..Counts::default() });
    }

    #[test]
    fn trazer_de_volta_takes_one_row_out_of_its_batch_and_the_last_takes_the_batch() {
        let b = stale();
        let mut v = View::default();
        sweep_all(&mut v, &b);
        v.brought_back(&b, "r/e4");
        assert_eq!((v.local.gone.clone(), done_today(&v.local.receipts)), (vec!["r/e30".to_string()], 1));
        v.brought_back(&b, "r/e30");
        assert!(v.local.gone.is_empty() && v.local.receipts.is_empty());
    }

    #[test]
    fn a_batch_kept_on_disk_comes_back_too_and_one_from_before_only_counts() {
        let b = stale();
        let mut v = View::default();
        sweep_all(&mut v, &b);
        let text = serde_json::to_string(&v.local.receipts).unwrap();
        let mut kept = View { local: Local { gone: v.local.gone.clone(), receipts: serde_json::from_str(&text).unwrap(), ..Local::default() }, ..View::default() };
        let asked = again(&b, |b| b.needs[3].refs.push("d2".into()));
        assert_eq!(kept.merge(&asked), Some(vec!["r/e4".into()]));
        // saved by an older version: it loads and counts, its rows stay out
        let old = json!([{"key": "sweep:2:1", "title": "2 dispensadas", "did": "Dismissed", "n": 2, "who": null, "until": null, "at": 1, "refs": [], "back": null}]);
        let mut old = View { local: Local { gone: vec!["r/e4".into(), "r/e30".into()], receipts: serde_json::from_value(old).unwrap(), ..Local::default() }, ..View::default() };
        assert_eq!(old.merge(&asked), Some(vec![]));
        assert_eq!(done_today(&old.local.receipts), 2);
    }

    #[test]
    fn the_queue_takes_fresh_keys_right_after_the_item_on_screen() {
        let k = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(grow_queue(&k(&["a", "b", "c"]), 1, &k(&["x", "a"])), (k(&["b", "x", "a", "c"]), 0));
        assert_eq!(grow_queue(&k(&["a", "b"]), 0, &k(&["a"])), (k(&["a", "b"]), 0));
        assert_eq!(grow_queue(&k(&["a", "b"]), 1, &k(&["y"])), (k(&["a", "b", "y"]), 1));
        assert_eq!(grow_queue(&[], 0, &k(&["y"])), (k(&["y"]), 0));
    }

    #[test]
    fn desfazer_goes_back_by_action_and_never_for_a_main_a_reply_or_a_batch() {
        assert_eq!(undo_step(Did::Done, "e1"), Some(UndoStep::Reopen));
        assert_eq!(undo_step(Did::Dismissed, "e1"), Some(UndoStep::Undismiss));
        assert_eq!(undo_step(Did::Snoozed, "main"), Some(UndoStep::Unsnooze));
        assert_eq!(undo_step(Did::Kept, "e5"), Some(UndoStep::Unkeep));
        assert_eq!((undo_step(Did::Done, "main"), undo_step(Did::Dismissed, "main"), undo_step(Did::Replied, "e1")), (None, None, None));
        assert_eq!(undo_op("r", "e1", UndoStep::Undismiss, 9), Op::Undismiss { book: "r".into(), thread: "e1".into(), via: "undo" });
        assert_eq!(undo_op("r", "e1", UndoStep::Unsnooze, 9), Op::Unsnooze { book: "r".into(), thread: "e1".into(), now: 9 });
        assert_eq!(undo_op("r", "e1", UndoStep::Reopen, 9), Op::Reopen { book: "r".into(), thread: "e1".into() });
        let b = brief();
        let mut v = View::default();
        // one row: its row rides with the act; a batch has none
        assert!(v.snooze(Row::Need(&b.needs[0]), 5).row.is_some());
        assert!(v.conclude_all(&b, false, 1).unwrap().row.is_none());
        // undone: open again
        v.local.unsettle("r/e1");
        assert!(!v.local.gone.contains(&"r/e1".to_string()) && v.local.receipts.iter().all(|r| r.key != "r/e1"));
    }

    #[test]
    fn the_dismissed_list_is_todays_plus_what_left_here_minus_what_came_back() {
        let mut b = brief();
        b.dismissed = serde_json::from_value(json!([
            {"key": "r/e20", "book": "r", "room": "Vendas", "thread": "e20", "title": "Antiga", "since": 5},
            {"key": "r/e2", "book": "r", "room": "Design", "thread": "e2", "title": "Frete", "since": 4}
        ]))
        .unwrap();
        let mut v = View::default();
        // e2 is in the summary again (it came back): not listed
        assert_eq!(dismissed_list(&b, &v.local).iter().map(|d| d.key.as_str()).collect::<Vec<_>>(), ["r/e20"]);
        // dismissed here: first; a main never (its waits were cleared)
        v.dismiss(Row::Need(&b.needs[0]));
        v.dismiss(Row::Need(&b.needs[2]));
        let l = dismissed_list(&b, &v.local);
        assert_eq!(l.iter().map(|d| d.key.as_str()).collect::<Vec<_>>(), ["r/e1", "r/e20"]);
        assert_eq!(l[0].title, "Plano do Q1");
        // "Trazer de volta" on e1: back in the summary, out of the list
        v.show_dismissed = true;
        v.brought_back(&b, "r/e1");
        assert!(!v.local.gone.contains(&"r/e1".to_string()));
        assert_eq!(dismissed_list(&b, &v.local).len(), 1);
        v.brought_back(&b, "r/e20");
        assert!(!v.show_dismissed, "the list closes once empty");
        assert_eq!(back_text("restored", false), Some("você trouxe de volta"));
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
        v.put_back(&a.keys, &a.receipts, &a.before);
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
    fn the_end_is_tudo_em_dia_only_when_nothing_waits() {
        let b = brief();
        let mut v = View::default();
        assert!(v.start_triage(&b));
        v.exit_triage(&b, crate::triage_focus::Exit { gone: vec!["r/e1".into()], receipts: vec![Receipt::new("r/e1", "Plano", Did::Done)], waiting: false });
        // stopped midway: the summary as it is ("Continuar triagem"), no "X de Y" card
        assert!(!v.local.end);
        assert_eq!(done_today(&v.local.receipts), 1);
        let all: Vec<Receipt> = triage_rows(&b, &[]).iter().map(|r| Receipt::new(r.key(), r.title(), Did::Done)).collect();
        v.exit_triage(&b, crate::triage_focus::Exit { gone: vec![], receipts: all, waiting: false });
        assert!(v.local.end);
        // a row that arrives since takes the summary back
        let mut again = b.clone();
        again.stuck.push(serde_json::from_value(json!({"key": "r/e40", "book": "r", "room": "P", "thread": "e40", "title": "Nova", "since": 0})).unwrap());
        v.merge(&again);
        assert!(!v.local.end);
        v.back_to_summary();
        assert!(v.local.end_seen);
        let c = Counts { done: 4, snoozed: 3, replied: 1, dismissed: 3, kept: 1 };
        assert_eq!(count_line(c, false), "4 concluídas · 3 adiadas · 1 respondida · 3 dispensadas · 1 mantida aberta");
        assert_eq!(next_line(Counts::default(), false), "O próximo resumo chega amanhã às 9h.");
        assert_eq!(next_line(Counts { dismissed: 1, ..c }, true), "The snoozed ones come back tomorrow at 9am, in the next summary. The dismissed one comes back when someone needs you.");
    }
}
