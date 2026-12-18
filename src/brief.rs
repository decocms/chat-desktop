//! chat's summary of the day in the smart Inbox (decocms/chat#1355: shared/inboxBrief.ts, web/features/smart-inbox/
//! SmartBrief.svelte and brief.ts). When you open your Inbox the server posts it there as chat (author "ai", shown as
//! @vibe here), once a day, and edits the same message when its data changes. The message carries a plain native card
//! (one link per row) for clients that don't know it, and the summary itself in the card's state (`inbox_brief`): this
//! module reads that state and draws it as the web does, in place of the card and the message's text.
//!
//! - The greeting with the counts ("Bom dia, Ana. **4 precisam de você**, 2 parecem concluídas e 1 está parada.").
//! - "Precisa de você": one row per conversation (room icon, title, "decidir · há 6 min"); a click opens the thread.
//! - "N parecem concluídas" with its proofs (a click lists them) and "Concluir N".
//! - Each stuck thread ("X · parada há 3 d", whom you wait on and your last line) with "Lembrar {nome}": it shows the
//!   line it would send ("@bia consegue dar uma olhada aqui?") and sends it only after "Enviar".
//! - "Triar agora" (T): one row at a time ("3 de 5"), E concluir, S adiar até amanhã, R responder, J próxima, Esc sair.
//!   Each row that leaves folds into a one-line receipt; the end is one muted line ("Fim da triagem · …").
//! - Concluir and Adiar wait 5 s with "Desfazer" before they reach the server; a newer action, or leaving, sends the
//!   waiting one at once. A failure puts the rows back with "Não deu certo. Tente de novo.".
//!
//! The routes are the web's (no new endpoint): Concluir = `POST /api/books/<id>/threads/<epic>/done` for each thread
//! (404: done already) and `POST /api/waits/resolve-many` for its waits; Adiar = `POST /api/smart-inbox/snooze
//! {book_id, thread, until}` (tomorrow 9:00 here); Lembrar = the room command `msg` in that thread, as the person.
//!
//! The text is in this module's own table (`COPY`, as the web's inboxBrief.ts `T`), not in i18n.rs: the count phrases
//! ("{n} precisam de você") are also keys of the asks' foot line in another open PR (#232), and one key twice in
//! i18n.rs' table fails its test once both land.
//!
//! The pure parts (`of`, `groups`, `triage_rows`, `View`'s transitions, `headline`, `end_line`, the receipts) are
//! unit-tested below. `DECO_BRIEF=triage|end|remind|proofs` opens the newest summary in that state (screenshots:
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

/// The triage's rows, most urgent first: what needs you, then what is stuck (what looks done has its own button).
pub fn triage_rows<'a>(b: &'a Brief, gone: &[String]) -> Vec<Row<'a>> {
    let g = groups(b, gone);
    g.needs.into_iter().map(Row::Need).chain(g.stuck.into_iter().map(Row::Stuck)).collect()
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
}

/// An action held for its "Desfazer".
#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    pub label: String,
    pub keys: Vec<String>,
    pub receipts: Vec<Receipt>,
    pub op: Op,
    pub due: Instant,
}

/// A key the summary takes: T starts the triage; in it E, S, R, J and Esc.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    T,
    E,
    S,
    R,
    J,
    Esc,
}

/// One summary on screen: its local state, the action waiting for its "Desfazer", and what is open.
#[derive(Debug, Default)]
pub struct View {
    pub local: Local,
    pub pending: Option<Pending>,
    /// "+N mais" opened.
    pub all_needs: bool,
    /// The proofs' list opened.
    pub proofs: bool,
    /// The stuck row whose "Lembrar" asks to confirm.
    pub asking: Option<String>,
    /// "Enviar" on its way.
    pub sending: bool,
    /// "Não deu certo. Tente de novo."
    pub error: bool,
    /// `DECO_BRIEF` ran.
    preset: bool,
}

impl View {
    /// Hides `keys` with their receipts now and holds `op` for 5 s; the action that was waiting comes back, to send now.
    pub fn later(&mut self, label: String, keys: Vec<String>, receipts: Vec<Receipt>, op: Op, now: Instant) -> Option<Pending> {
        let flushed = self.pending.take();
        self.error = false;
        self.local.gone.extend(keys.iter().cloned());
        self.local.receipts.extend(receipts.iter().cloned());
        self.pending = Some(Pending { label, keys, receipts, op, due: now + UNDO });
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
        let refs = if let Row::Need(n) = row { n.refs.clone() } else { vec![] };
        let op = Op::Done(vec![DoneRow { book: row.book().into(), thread: row.thread().into(), refs }]);
        self.later(say(en, "Concluída").into(), vec![row.key().into()], vec![Receipt::new(row.key(), row.title(), Did::Done)], op, now)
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
        let out = match key {
            Key::E => (self.conclude(row, en, now), None),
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
    ("1 entregue pelo agent", "1 delivered by the agent"),
    ("{n} entregues pelo agent", "{n} delivered by the agent"),
    ("{n} com as tarefas feitas", "{n} with their tasks done"),
    ("{n} “pronto pra fechar”", "{n} “ready to close”"),
    ("tarefas feitas", "tasks done"),
    ("entregue pelo agent", "delivered by the agent"),
    ("Concluir {n}", "Complete {n}"),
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
    ("Não deu certo. Tente de novo.", "That didn't work. Try again."),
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

/// Under "N parecem concluídas": how many by each proof.
pub fn proofs_line(done: &[&Done], en: bool) -> String {
    let n = |p: Proof| done.iter().filter(|d| d.proof == p).count();
    let (delivered, tasks, said) = (n(Proof::Delivered), n(Proof::Tasks), n(Proof::Said));
    [
        match delivered {
            0 => String::new(),
            1 => say(en, "1 entregue pelo agent").into(),
            k => sayf(en, "{n} entregues pelo agent", &[("n", &k.to_string())]),
        },
        if tasks > 0 { sayf(en, "{n} com as tarefas feitas", &[("n", &tasks.to_string())]) } else { String::new() },
        if said > 0 { sayf(en, "{n} “pronto pra fechar”", &[("n", &said.to_string())]) } else { String::new() },
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" · ")
}

/// A receipt's word after its title.
pub fn did_text(r: &Receipt, en: bool) -> String {
    match r.did {
        Did::Done if r.n.is_some() => say(en, "em lote").into(),
        Did::Done => say(en, "concluída").into(),
        Did::Snoozed => say(en, "adiada até amanhã").into(),
        Did::Replied => say(en, "respondendo").into(),
        Did::Reminded => sayf(en, "lembrei {name}", &[("name", r.who.as_deref().unwrap_or(""))]),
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
}

impl Default for Briefs {
    fn default() -> Self {
        let (tx, rx) = channel();
        Briefs { views: HashMap::new(), owner: None, drawn: None, next: 0, sent: HashMap::new(), tx, rx }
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
        "triage" | "end" => {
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
        "remind" => v.asking = b.stuck.iter().find(|s| s.who.is_some()).map(|s| s.key.clone()),
        "proofs" => v.proofs = true,
        _ => {}
    }
}

/// A key cap inside a button (the web's KBD_CLASS): bordered, 11 px.
fn kbd(painter: &egui::Painter, r: Rect, k: &str, fg: Color32, border: Color32) {
    painter.rect_stroke(r, radius::SM - 2.0, Stroke::new(1.0, border), egui::StrokeKind::Inside);
    painter.text(r.center(), Align2::CENTER_CENTER, k, FontId::proportional(11.0), fg);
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
                        v.error = true;
                    }
                }
                Some(Sent::Remind { view, key, title, who }) => {
                    if let Some(v) = b.views.get_mut(&view) {
                        (v.sending, v.asking) = (false, None);
                        if ok {
                            v.reminded(&key, &title, &who);
                        } else {
                            v.error = true;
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
        // the keys: T, then E S R J Esc in the triage; never while typing or under a dialog
        if owns && !self.keys_elsewhere(ui.ctx()) {
            let pressed = ui.input_mut(|i| {
                let none = egui::Modifiers::NONE;
                [(egui::Key::T, Key::T), (egui::Key::E, Key::E), (egui::Key::S, Key::S), (egui::Key::R, Key::R), (egui::Key::J, Key::J), (egui::Key::Escape, Key::Esc)]
                    .into_iter()
                    .find(|(k, mine)| {
                        let wanted = if v.local.triage.is_some() { *mine != Key::T } else { *mine == Key::T && !triage_rows(b, &v.local.gone).is_empty() };
                        wanted && i.consume_key(none, *k)
                    })
                    .map(|(_, mine)| mine)
            });
            match pressed {
                Some(Key::T) => out.start = true,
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
        // the action waiting for its 5 s: "✓ Concluída  ↶ Desfazer"
        if let Some(label) = v.pending.as_ref().map(|p| p.label.clone()) {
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
        if v.error {
            ui.label(egui::RichText::new(say(en, "Não deu certo. Tente de novo.")).color(p.destructive));
        }
        if out.start {
            out.send.extend(v.start_triage(b));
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
            v.error = false;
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
        // N parecem concluídas: the proofs, and one "Concluir N"
        if !g.done.is_empty() {
            let row_h = 56.0;
            let list_h = if v.proofs { 41.0 * g.done.len() as f32 } else { 0.0 };
            let (bx, _) = ui.allocate_exact_size(vec2(w, row_h + list_h), Sense::hover());
            ui.painter().rect_filled(bx, radius::SURFACE, p.card);
            let top = Rect::from_min_size(bx.min, vec2(w, row_h));
            let mark = Rect::from_center_size(pos2(top.left() + 28.0, top.center().y), Vec2::splat(32.0));
            ui.painter().rect_filled(mark, radius::CONTROL, p.success.gamma_multiply(0.12));
            icons::paint(ui.painter(), mark, Icon::Check, 16.0, p.success);
            let bt = Button::new(sayf(en, "Concluir {n}", &[("n", &g.done.len().to_string())])).variant(Variant::Outline).size(Size::Sm);
            let bw = bt.measure(ui).x;
            let br = Rect::from_center_size(pos2(top.right() - 12.0 - bw / 2.0, top.center().y), vec2(bw, Size::Sm.height()));
            let text_l = mark.right() + 12.0;
            let text_r = br.left() - 12.0;
            let tr_ = Rect::from_min_max(pos2(text_l, top.top() + 6.0), pos2(text_r, top.bottom() - 6.0));
            let tresp = ui.interact(tr_, egui::Id::new(("brief_proofs", &b.day)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            self.hits.insert("brief_done_proofs".into(), tr_);
            let t1 = galley(ui, count(en, g.done.len(), "{n} parece concluída", "{n} parecem concluídas"), crate::ds::body(crate::ds::weight::MEDIUM), p.foreground, text_r - text_l);
            let t2 = galley(ui, proofs_line(&g.done, en), crate::ds::meta(), p.muted_fg, text_r - text_l);
            ui.painter().galley(pos2(text_l, top.center().y - 17.0), t1, p.foreground);
            ui.painter().galley(pos2(text_l, top.center().y + 2.0), t2, p.muted_fg);
            if tresp.clicked() {
                v.proofs = !v.proofs;
            }
            let resp = ui.put(br, bt);
            self.hits.insert("brief_conclude".into(), br);
            if resp.clicked() {
                out.send.extend(v.conclude_all(b, en, now, now_ms as u64));
            }
            if v.proofs {
                for (i, &d) in g.done.iter().enumerate() {
                    let r = Rect::from_min_size(pos2(bx.left(), top.bottom() + i as f32 * 41.0), vec2(w, 41.0));
                    ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, p.border));
                    let resp = hot(ui, r.shrink2(vec2(1.0, 0.0)).with_min_y(r.top() + 1.0).with_max_y(r.bottom() - if i + 1 == g.done.len() { 2.0 } else { 0.0 }), egui::Id::new(("brief_proof", &d.key)), p);
                    let proof = match d.proof {
                        Proof::Said => format!("“{}”", d.quote.as_deref().unwrap_or("")),
                        Proof::Tasks => say(en, "tarefas feitas").into(),
                        Proof::Delivered => say(en, "entregue pelo agent").into(),
                    };
                    let pg = galley(ui, proof, crate::ds::meta(), p.muted_fg, w * 0.5);
                    let px = r.right() - 12.0 - pg.size().x;
                    ui.painter().galley(pos2(px, r.center().y - pg.size().y / 2.0), pg, p.muted_fg);
                    let tg = galley(ui, d.title.clone(), crate::ds::body(crate::ds::weight::REGULAR), p.foreground, px - 12.0 - (r.left() + 12.0));
                    ui.painter().galley(pos2(r.left() + 12.0, r.center().y - tg.size().y / 2.0), tg, p.foreground);
                    self.hits.insert(format!("brief_proof_{i}"), r);
                    if resp.clicked() {
                        out.open = Some(open(Row::Done(d)));
                    }
                }
            }
            boxed(ui, bx, p);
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
                if ui.put(br, bt).clicked() {
                    (v.asking, v.error) = (Some(s.key.clone()), false);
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
                if ui.put(cr, cancel).clicked() {
                    v.asking = None;
                }
                if ui.put(sr, send).clicked() && !v.sending {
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
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let label = say(en, "Triar agora");
                let font = crate::ds::body(crate::ds::weight::MEDIUM);
                let lg = ui.painter().layout_no_wrap(label.into(), font, p.primary_fg);
                let (r, resp) = ui.allocate_exact_size(vec2(12.0 + 14.0 + 6.0 + lg.size().x + 6.0 + 16.0 + 10.0, 28.0), Sense::click());
                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                let c = crate::ds::colors(ui.ctx());
                ui.painter().rect_filled(r, 14.0, if resp.hovered() { c.primary_hover } else { c.primary });
                icons::paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 19.0, r.center().y), Vec2::splat(14.0)), Icon::List, 14.0, p.primary_fg);
                ui.painter().galley(pos2(r.left() + 32.0, r.center().y - lg.size().y / 2.0), lg.clone(), p.primary_fg);
                let k = Rect::from_center_size(pos2(r.right() - 10.0 - 8.0, r.center().y), vec2(16.0, 16.0));
                kbd(ui.painter(), k, "T", p.primary_fg, p.primary_fg.gamma_multiply(0.3));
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
        // the row's card: room · what to do, the progress; the title and its line; the keys
        let line = match row {
            Row::Need(n) => n.line.as_ref().map(|l| format!("{}{l}", n.who.as_ref().map(|w| format!("{w}: ")).unwrap_or_default())),
            Row::Stuck(s) => Some(format!(
                "{}{}",
                s.who.as_ref().map(|who| sayf(en, "espera {name}", &[("name", &who.name)])).unwrap_or_default(),
                s.line.as_ref().map(|l| format!(" · {}: {l}", say(en, "você"))).unwrap_or_default()
            ))
            .filter(|s| !s.is_empty()),
            Row::Done(_) => None,
        };
        let line_g = line.map(|l| {
            let mut job = LayoutJob::simple(l, crate::ds::body(crate::ds::weight::REGULAR), p.muted_fg, w - 32.0);
            job.wrap.max_rows = 3;
            ui.fonts_mut(|f| f.layout_job(job))
        });
        let title_g = {
            let mut job = LayoutJob::simple(row.title().to_string(), crate::ds::font(16.0, crate::ds::weight::SEMIBOLD), p.foreground, w - 32.0);
            job.wrap.max_rows = 2;
            ui.fonts_mut(|f| f.layout_job(job))
        };
        let head_h = 32.0;
        let body_h = 8.0 + title_g.size().y + line_g.as_ref().map_or(0.0, |g| 4.0 + g.size().y) + 12.0;
        let foot_h = 40.0;
        let (card, _) = ui.allocate_exact_size(vec2(w, head_h + body_h + foot_h), Sense::hover());
        self.hits.insert("brief_card".into(), card);
        let dark = crate::ds::is_dark(ui.ctx());
        let shadow = egui::epaint::Shadow { offset: [0, 2], blur: 8, spread: 0, color: Color32::from_black_alpha(if dark { 70 } else { 18 }) };
        ui.painter().add(shadow.as_shape(card, radius::SURFACE));
        ui.painter().rect_filled(card, radius::SURFACE, p.card);
        let hy = card.top() + 12.0 + 8.0;
        let icon = self.rooms.iter().find(|x| x.room_id == row.book()).and_then(|x| x.icon);
        let tile = Rect::from_center_size(pos2(card.left() + 16.0 + 8.0, hy), Vec2::splat(16.0));
        crate::avatar::paint_room(ui.ctx(), ui.painter(), tile, row.room(), 4.0, icon.map(|ic| (row.book(), ic)));
        let prog = ui.painter().layout_no_wrap(sayf(en, "{i} de {n}", &[("i", &at.to_string()), ("n", &of.to_string())]), crate::ds::meta(), p.muted_fg);
        let px = card.right() - 16.0 - prog.size().x;
        self.hits.insert("brief_progress".into(), Rect::from_min_size(pos2(px, hy - prog.size().y / 2.0), prog.size()));
        ui.painter().galley(pos2(px, hy - prog.size().y / 2.0), prog, p.muted_fg);
        let bar = Rect::from_min_max(pos2(px - 8.0 - 96.0, hy - 2.0), pos2(px - 8.0, hy + 2.0));
        ui.painter().rect_filled(bar, 2.0, theme::mix(p.card, p.foreground, 0.1));
        let fill = bar.width() * at as f32 / of.max(1) as f32;
        ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2(fill, bar.height())), 2.0, p.foreground);
        let what = match row {
            Row::Need(n) => verb(n.verb, en).to_string(),
            _ => sayf(en, "parada há {t}", &[("t", &ago_at(row.since(), now_ms))]),
        };
        let hg = galley(ui, format!("{} · {what}", row.room()), crate::ds::meta(), p.muted_fg, bar.left() - 8.0 - (tile.right() + 8.0));
        ui.painter().galley(pos2(tile.right() + 8.0, hy - hg.size().y / 2.0), hg, p.muted_fg);
        let mut y = card.top() + head_h + 8.0;
        let th = title_g.size().y;
        ui.painter().galley(pos2(card.left() + 16.0, y), title_g, p.foreground);
        y += th;
        if let Some(g) = line_g {
            ui.painter().galley(pos2(card.left() + 16.0, y + 4.0), g, p.muted_fg);
        }
        let foot = Rect::from_min_max(pos2(card.left(), card.bottom() - foot_h), card.max);
        ui.painter().with_clip_rect(foot).rect_filled(card.shrink(1.0), radius::SURFACE, theme::mix(p.card, p.muted, 0.4));
        ui.painter().hline(foot.x_range(), foot.top(), Stroke::new(1.0, p.border));
        let mut x = foot.left() + 8.0;
        let mut pressed = None;
        let keys = [("E", "Concluir", Key::E, true), ("S", "Adiar", Key::S, false), ("R", "Responder", Key::R, false), ("J", "Próxima", Key::J, false)];
        let c = crate::ds::colors(ui.ctx());
        let mut key_button = |ui: &mut egui::Ui, x: f32, k: &str, label: &str, strong: bool, id: &str| -> (f32, bool) {
            let font = crate::ds::font(crate::ds::META, if strong { crate::ds::weight::SEMIBOLD } else { crate::ds::weight::REGULAR });
            let color = if strong { p.foreground } else { p.muted_fg };
            let lg = ui.painter().layout_no_wrap(label.into(), font, color);
            let kw = (ui.painter().layout_no_wrap(k.into(), FontId::proportional(11.0), color).size().x + 8.0).max(16.0);
            let r = Rect::from_min_size(pos2(x, foot.center().y - 12.0), vec2(8.0 + kw + 6.0 + lg.size().x + 8.0, 24.0));
            let resp = ui.interact(r, egui::Id::new(("brief_key", id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.hovered() {
                ui.painter().rect_filled(r, 12.0, c.accent);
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
            let kg = ui.painter().layout_no_wrap("esc".into(), FontId::proportional(11.0), p.muted_fg);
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

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Datelike;

    const NOW: i64 = 1_766_000_000_000;

    /// The web's screens' summary (scripts/screens.ts --inbox-brief): 4 needs, 2 done, 1 stuck.
    fn card() -> Value {
        let need = |k: &str, verb: &str, ago: i64, refs: &[&str]| {
            json!({"key": format!("r1/{k}"), "book": "r1", "room": "Produto", "thread": k, "title": format!("T {k}"), "since": NOW - ago * 60000, "verb": verb, "who": "Bia", "line": "sobe hoje?", "refs": refs, "msg": 31})
        };
        json!({
            "root": "card",
            "elements": {"card": {"type": "Card", "props": {"title": "Resumo do dia"}, "children": []}},
            "state": {"inbox_brief": {
                "v": 1, "day": "2026-12-17", "at": NOW as f64, "name": "Ana",
                "needs": [need("e1", "decide", 6, &["a40"]), need("e2", "approve", 3, &["b2"]), need("e3", "review", 180, &["t9"]), need("e4", "reply", 12, &["m31", "u1"])],
                "done": [
                    {"key": "r1/e5", "book": "r1", "room": "Produto", "thread": "e5", "title": "Review #1308", "since": NOW, "proof": "delivered"},
                    {"key": "r1/e6", "book": "r1", "room": "Produto", "thread": "e6", "title": "Paridade", "since": NOW, "proof": "said", "quote": "pronto pra fechar."}
                ],
                "stuck": [{"key": "r1/e7", "book": "r1", "room": "Produto", "thread": "e7", "title": "Webhook do PR feed", "since": NOW - 3 * 86_400_000,
                           "who": {"email": "bia.souza@example.test", "name": "Bia", "handle": "bia-souza"}, "line": "Bia, é por sala."}],
                "total": {"needs": 4, "done": 2, "stuck": 1}
            }}
        })
    }

    fn brief() -> Brief {
        of(&card()).expect("a summary")
    }

    fn text(pieces: &[(String, bool)]) -> String {
        pieces.iter().map(|(t, _)| t.as_str()).collect()
    }

    #[test]
    fn reads_the_summary_from_the_cards_state_and_nothing_else() {
        let b = brief();
        assert_eq!((b.needs.len(), b.done.len(), b.stuck.len()), (4, 2, 1));
        assert_eq!(b.needs[0].verb, Verb::Decide);
        assert_eq!(b.needs[3].refs, ["m31", "u1"]);
        assert_eq!(b.done[1].proof, Proof::Said);
        assert_eq!(b.stuck[0].who.as_ref().unwrap().handle.as_deref(), Some("bia-souza"));
        // the card as a string (a message read over /mcp) reads the same
        assert_eq!(of(&Value::String(card().to_string())), Some(b));
        // not a summary: another card, an unknown version, a list that is not one
        assert_eq!(of(&json!({"root": "card", "elements": {}})), None);
        let mut v2 = card();
        v2["state"]["inbox_brief"]["v"] = json!(2);
        assert_eq!(of(&v2), None);
        let mut broken = card();
        broken["state"]["inbox_brief"]["needs"] = json!({});
        assert_eq!(of(&broken), None);
    }

    #[test]
    fn the_headline_counts_what_is_left_and_bolds_the_needs_outside_the_triage() {
        let b = brief();
        let g = groups(&b, &[]);
        let h = headline(g.total, b.name.as_deref(), 8, false, false);
        assert_eq!(text(&h), "Bom dia, Ana. 4 precisam de você, 2 parecem concluídas e 1 está parada.");
        assert_eq!(h.iter().filter(|(_, s)| *s).map(|(t, _)| t.as_str()).collect::<Vec<_>>(), ["4 precisam de você"]);
        assert!(headline(g.total, None, 8, false, true).iter().all(|(_, s)| !s), "no bold in the triage");
        let gone: Vec<String> = ["r1/e1", "r1/e2", "r1/e3", "r1/e5", "r1/e6"].map(String::from).to_vec();
        let g = groups(&b, &gone);
        assert_eq!(text(&headline(g.total, Some("Ana"), 14, false, false)), "Boa tarde, Ana. 1 precisa de você e 1 está parada.");
        assert_eq!(text(&headline(Total::default(), None, 20, false, false)), "Boa noite. Nada esperando você agora.");
        assert_eq!(text(&headline(groups(&b, &[]).total, Some("Ana"), 8, true, false)), "Good morning, Ana. 4 need you, 2 look done and 1 is stuck.");
    }

    #[test]
    fn groups_leave_out_what_left_and_keep_the_uncapped_totals() {
        let mut b = brief();
        b.total.done = 45; // 40 kept in the card, 45 in all
        let g = groups(&b, &["r1/e5".into()]);
        assert_eq!(g.done.len(), 1);
        assert_eq!(g.total.done, 44);
        assert_eq!(g.total.needs, 4);
        // the triage: what needs you, then what is stuck; never what looks done
        let keys: Vec<&str> = triage_rows(&b, &["r1/e2".into()]).iter().map(|r| r.key()).collect();
        assert_eq!(keys, ["r1/e1", "r1/e3", "r1/e4", "r1/e7"]);
        assert_eq!((triage_minutes(1), triage_minutes(5), triage_minutes(8)), (1, 3, 4));
    }

    #[test]
    fn the_triage_goes_one_row_at_a_time_and_each_one_done_becomes_a_receipt() {
        let b = brief();
        let now = Instant::now();
        let mut v = View::default();
        assert_eq!(v.start_triage(&b), None);
        let at = |v: &View| current(&b, &v.local).map(|(r, i)| (r.key().to_string(), i + 1));
        assert_eq!(at(&v), Some(("r1/e1".into(), 1)));
        assert_eq!(v.local.triage.as_ref().unwrap().keys.len(), 5, "\"1 de 5\"");
        // E: done, held 5 s with the thread's waits
        let (sent, open) = v.act(&b, Key::E, 0, false, now);
        assert_eq!((sent, open), (None, None));
        let p = v.pending.clone().unwrap();
        assert_eq!(p.op, Op::Done(vec![DoneRow { book: "r1".into(), thread: "e1".into(), refs: vec!["a40".into()] }]));
        assert_eq!(p.due, now + UNDO);
        assert_eq!(at(&v), Some(("r1/e2".into(), 2)));
        // S: the waiting E goes now; the row is snoozed until the time given
        let (sent, _) = v.act(&b, Key::S, 42, false, now);
        assert_eq!(sent.map(|p| p.keys), Some(vec!["r1/e1".to_string()]));
        assert_eq!(v.pending.as_ref().unwrap().op, Op::Snooze { book: "r1".into(), thread: "e2".into(), until: 42 });
        // J: on, nothing sent
        v.act(&b, Key::J, 0, false, now);
        assert_eq!(at(&v), Some(("r1/e4".into(), 4)));
        // R: the row leaves as "respondendo" and its thread opens
        let (_, open) = v.act(&b, Key::R, 0, false, now);
        assert_eq!(open.map(|r| r.key()), Some("r1/e4"));
        assert_eq!(at(&v), Some(("r1/e7".into(), 5)));
        let receipts: Vec<(String, Did)> = v.local.receipts.iter().map(|r| (r.title.clone(), r.did)).collect();
        assert_eq!(receipts, [("T e1".to_string(), Did::Done), ("T e2".into(), Did::Snoozed), ("T e4".into(), Did::Replied)]);
        assert_eq!(v.local.receipts.iter().map(|r| did_text(r, false)).collect::<Vec<_>>(), ["concluída", "adiada até amanhã", "respondendo"]);
        // the last one skipped: the end, with what was left for later
        v.act(&b, Key::J, 0, false, now);
        assert_eq!(at(&v), None);
        let left = triage_rows(&b, &v.local.gone).len();
        assert_eq!(left, 2, "e3 (skipped) and e7");
        assert_eq!(end_line(receipt_counts(&v.local.receipts), left, false), "1 concluída, 1 adiada, 1 respondida, 2 para depois · próximo resumo amanhã");
        // Esc: out of the triage, its receipts kept
        v.act(&b, Key::Esc, 0, false, now);
        assert!(v.local.triage.is_none());
    }

    #[test]
    fn undo_brings_the_row_back_as_the_current_one_and_sends_nothing() {
        let b = brief();
        let now = Instant::now();
        let mut v = View::default();
        v.start_triage(&b);
        v.act(&b, Key::J, 0, false, now);
        v.act(&b, Key::E, 0, false, now);
        assert_eq!(current(&b, &v.local).map(|(r, _)| r.key()), Some("r1/e3"));
        v.undo();
        assert!(v.pending.is_none());
        assert!(v.local.gone.is_empty() && v.local.receipts.is_empty());
        assert_eq!(current(&b, &v.local).map(|(r, _)| r.key()), Some("r1/e2"));
        // its 5 s: not due before, due after
        v.act(&b, Key::S, 1, false, now);
        assert_eq!(v.due(now + Duration::from_secs(4)), None);
        assert!(v.due(now + UNDO).is_some());
        assert!(v.pending.is_none());
    }

    #[test]
    fn concluir_n_takes_every_done_row_in_one_receipt_and_a_failure_puts_them_back() {
        let b = brief();
        let now = Instant::now();
        let mut v = View::default();
        let p = v.conclude_all(&b, false, now, 7);
        assert_eq!(p, None);
        let held = v.pending.clone().unwrap();
        assert_eq!(held.label, "2 concluídas");
        assert_eq!(held.keys, ["r1/e5", "r1/e6"]);
        assert_eq!(held.receipts[0].n, Some(2));
        assert_eq!(did_text(&held.receipts[0], false), "em lote");
        assert!(matches!(&held.op, Op::Done(rows) if rows.len() == 2 && rows.iter().all(|r| r.refs.is_empty())));
        assert!(groups(&b, &v.local.gone).done.is_empty());
        assert_eq!(receipt_counts(&v.local.receipts), Counts { done: 2, snoozed: 0, replied: 0 });
        v.put_back(&held.keys, &held.receipts);
        assert_eq!(groups(&b, &v.local.gone).done.len(), 2);
        assert!(v.local.receipts.is_empty());
        // nothing to conclude: nothing held
        let mut none = View { local: Local { gone: vec!["r1/e5".into(), "r1/e6".into()], ..Default::default() }, ..Default::default() };
        none.conclude_all(&b, false, now, 8);
        assert!(none.pending.is_none());
    }

    #[test]
    fn lembrar_mentions_the_person_and_its_receipt_moves_the_triage_on() {
        let b = brief();
        let who = b.stuck[0].who.clone().unwrap();
        assert_eq!(remind_text(&who, false), "@bia-souza consegue dar uma olhada aqui?");
        assert_eq!(remind_tag(&Who { handle: None, ..who.clone() }), "@bia.souza");
        let mut v = View::default();
        v.start_triage(&b);
        for _ in 0..4 {
            v.act(&b, Key::J, 0, false, Instant::now());
        }
        v.reminded("r1/e7", "Webhook do PR feed", "Bia");
        assert_eq!(current(&b, &v.local), None);
        assert_eq!(did_text(v.local.receipts.last().unwrap(), false), "lembrei Bia");
        assert_eq!(receipt_counts(&v.local.receipts).replied, 1, "a reminder counts as a reply");
        assert_eq!(end_line(receipt_counts(&v.local.receipts), 0, false), "1 respondida · próximo resumo amanhã");
        assert_eq!(end_line(Counts::default(), 0, true), "next summary tomorrow");
    }

    #[test]
    fn rows_and_proofs_read_as_the_web() {
        let b = brief();
        let g = groups(&b, &[]);
        assert_eq!(proofs_line(&g.done, false), "1 entregue pelo agent · 1 “pronto pra fechar”");
        assert_eq!(format!("{} · {}", verb(b.needs[0].verb, false), sayf(false, "há {t}", &[("t", &ago_at(b.needs[0].since, NOW))])), "decidir · há 6 min");
        assert_eq!(ago_at(NOW - 3 * 86_400_000, NOW), "3 d");
        assert_eq!(row(&b, "r1/e6").map(|r| r.title()), Some("Paridade"));
        assert_eq!(row(&b, "nope"), None);
    }

    #[test]
    fn snooze_goes_to_tomorrow_at_nine() {
        let tz = chrono::FixedOffset::west_opt(3 * 3600).unwrap();
        let now = tz.with_ymd_and_hms(2026, 12, 17, 23, 30, 0).unwrap();
        let at = tz.timestamp_millis_opt(tomorrow_at9(now)).unwrap();
        assert_eq!((at.day(), at.hour(), at.minute()), (18, 9, 0));
        let now = tz.with_ymd_and_hms(2026, 12, 31, 8, 0, 0).unwrap();
        let at = tz.timestamp_millis_opt(tomorrow_at9(now)).unwrap();
        assert_eq!((at.year(), at.month(), at.day()), (2027, 1, 1));
    }

    #[test]
    fn every_word_has_its_english_once() {
        let mut keys: Vec<&str> = COPY.iter().map(|(k, _)| *k).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), COPY.len(), "a key twice in COPY");
        let code = include_str!("brief.rs");
        for (i, _) in code.match_indices("say") {
            let rest = &code[i + 3..];
            let Some(rest) = rest.strip_prefix('(').or_else(|| rest.strip_prefix("f(")) else { continue };
            let Some(rest) = rest.strip_prefix("en, \"").or_else(|| rest.strip_prefix("false, \"")).or_else(|| rest.strip_prefix("true, \"")) else { continue };
            let lit = &rest[..rest.find('"').unwrap()];
            assert!(COPY.iter().any(|(k, _)| *k == lit), "no English for {lit:?}");
        }
    }
}
