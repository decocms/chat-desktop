//! The sender's side of a broadcast ("Comunicados", decocms/chat#1382: web/features/broadcasts/BroadcastTracker.svelte,
//! BroadcastPanel.svelte, model.ts; shared/broadcast.ts `BroadcastTrack`). When you send a broadcast, your smart Inbox
//! gets a line from chat ("**Comunicado: …** Enviado para N pessoas.") with a thread of its own. The server keeps a
//! plain native card on that line for clients that don't know it, and the tracking state in the card's state
//! (`broadcast_track`). This module reads that state and draws the tracking card in place of the native card, as the
//! web does:
//!
//! - "N pessoas · prazo sex., 19/12 · enviado 14:02", a progress bar with "**2 feitos** · 3 pendentes", the line
//!   "leram 4 · responderam 1 · dispensados 1", and "Faltam: Bia, Caio, Davi +2".
//! - "Ver todos": a dialog with one row per person (face, name, state and time, their last reply), the filters
//!   Pendentes / Feitos (Cientes) / Com resposta / Fora da conta (only when anyone is out). A row opens the person's
//!   thread in your DM with them. "Dispensar" takes a pending person out of the count, with "Desfazer"; a dismissed
//!   person has "Trazer de volta".
//! - "Lembrar N pendentes" (once in 24 h: then "Lembrar de novo {quando}") and "Encerrar" (with a question), on the
//!   card and at the foot of "Ver todos"; a closed one says "Encerrado {quando}".
//!
//! The routes are the web's (no new endpoint): `GET /api/broadcasts/<id>` (`?from=panel` when "Ver todos" opens, its
//! event; again with no `from` each time the card's `rev` grows while it is open), `POST /api/broadcasts/<id>/nudge`
//! (429 `{next_at}`: too soon), `POST /api/broadcasts/<id>/close`, `POST /api/broadcasts/<id>/dismiss {email, undo?}`.
//! A refusal names the action that failed ("Não deu para carregar.", "Não deu para lembrar.", …); the server's `error`
//! text goes to the log, never to the card.
//!
//! The text is in this module's own table (`COPY`), as brief.rs does, so it stays apart from i18n.rs.
//! `DECO_TRACK=panel|close|dismissed` opens the newest card in that state (screenshots: scripts/screenshots.sh
//! `track*`, bench/session-mock.py mode `smart-track`).

use crate::App;
use crate::ds::button::{Button, Size, Variant};
use crate::ds::dialog::{self, Dialog};
use crate::ds::radius;
use crate::icons::{self, Icon};
use crate::theme::{self, Palette};
use chrono::{Datelike, TimeZone};
use egui::{Color32, CornerRadius, Frame, Margin, RichText, Sense, Stroke, Vec2, vec2};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};

/// The key of the tracking state in its message's card state (shared/broadcast.ts BROADCAST_TRACK_KEY).
pub const STATE_KEY: &str = "broadcast_track";
/// "Lembrar pendentes" works once in this long (shared/broadcast.ts BROADCAST_NUDGE_MS).
pub const NUDGE_MS: i64 = 24 * 60 * 60 * 1000;
/// The widest the card gets (web max-w-[40rem]).
const MAX_W: f32 = 640.0;

// ---- the card's state, as the server keeps it ----

/// A JSON number of ms (Date.now()), whole or not, or null.
fn ms_opt<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<i64>, D::Error> {
    Ok(Option::<f64>::deserialize(d)?.map(|v| v as i64))
}
fn ms<'de, D: serde::Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
    Ok(Option::<f64>::deserialize(d)?.unwrap_or(0.0) as i64)
}
fn num<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    Ok(Option::<f64>::deserialize(d)?.unwrap_or(0.0).max(0.0) as u32)
}

/// shared/broadcast.ts BroadcastCounts. `pending` and `done`: delivered people still counted; `read`, `replied`:
/// everyone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Counts {
    #[serde(deserialize_with = "num")]
    pub queued: u32,
    #[serde(deserialize_with = "num")]
    pub failed: u32,
    #[serde(deserialize_with = "num")]
    pub pending: u32,
    #[serde(deserialize_with = "num")]
    pub done: u32,
    #[serde(deserialize_with = "num")]
    pub read: u32,
    #[serde(deserialize_with = "num")]
    pub replied: u32,
    #[serde(deserialize_with = "num")]
    pub dismissed: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Person {
    pub email: String,
    pub name: Option<String>,
}

/// shared/broadcast.ts BroadcastTrack.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Track {
    pub id: String,
    pub title: String,
    /// "done" or "ack" (Ciente).
    pub mode: String,
    /// YYYY-MM-DD.
    pub due: Option<String>,
    #[serde(deserialize_with = "num")]
    pub total: u32,
    #[serde(deserialize_with = "ms")]
    pub created_at: i64,
    #[serde(deserialize_with = "ms_opt")]
    pub closed_at: Option<i64>,
    #[serde(deserialize_with = "ms_opt")]
    pub nudged_at: Option<i64>,
    pub counts: Counts,
    /// Up to three pending people, by name.
    pub pending: Vec<Person>,
    #[serde(deserialize_with = "ms")]
    pub rev: i64,
}

impl Track {
    pub fn ack(&self) -> bool {
        self.mode == "ack"
    }
}

/// The tracking state of a message's card (shared/broadcast.ts trackOf), or None: not a tracking card.
pub fn of(card: &Value) -> Option<Track> {
    let parsed;
    let card = match card {
        Value::String(s) if s.contains(STATE_KEY) => {
            parsed = serde_json::from_str::<Value>(s).ok()?;
            &parsed
        }
        v => v,
    };
    let t = card.get("state")?.get(STATE_KEY)?;
    if t["v"].as_f64() != Some(1.0) || !t["id"].is_string() || !t["total"].is_number() || !t["counts"].is_object() || !t["pending"].is_array() {
        return None;
    }
    serde_json::from_value(t.clone()).ok()
}

/// One person of GET /api/broadcasts/<id> (shared/schemas.ts BroadcastRecipient).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Recipient {
    pub email: String,
    pub name: Option<String>,
    /// queued, cancelled, failed, pending, done, dismissed.
    pub status: String,
    pub error: Option<String>,
    pub book_id: Option<String>,
    pub thread: Option<String>,
    #[serde(deserialize_with = "ms_opt")]
    pub read_at: Option<i64>,
    #[serde(deserialize_with = "ms_opt")]
    pub replied_at: Option<i64>,
    pub last_reply: Option<String>,
    #[serde(deserialize_with = "ms_opt")]
    pub done_at: Option<i64>,
}

/// GET /api/broadcasts/<id>: the broadcast's id and close, and its people.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Detail {
    pub id: String,
    pub closed_at: Option<i64>,
    pub recipients: Vec<Recipient>,
}

fn detail_of(v: &Value) -> Option<Detail> {
    let b = v.get("broadcast")?;
    let recipients = v.get("recipients")?.as_array()?.iter().filter_map(|r| serde_json::from_value(r.clone()).ok()).collect();
    Some(Detail { id: b["id"].as_str()?.to_string(), closed_at: b["closed_at"].as_f64().map(|v| v as i64), recipients })
}

// ---- the model (web model.ts) ----

/// "Ver todos"'s filters. Out: dismissed, not delivered, cancelled; shown only when anyone is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Filter {
    Pending,
    Done,
    Replied,
    Out,
}
pub const FILTERS: [Filter; 4] = [Filter::Pending, Filter::Done, Filter::Replied, Filter::Out];

pub fn in_filter(r: &Recipient, f: Filter) -> bool {
    match f {
        Filter::Pending => r.status == "pending" || r.status == "queued",
        Filter::Done => r.status == "done",
        Filter::Replied => r.replied_at.is_some(),
        Filter::Out => matches!(r.status.as_str(), "dismissed" | "failed" | "cancelled"),
    }
}

pub fn filter_count(rows: &[Recipient], f: Filter) -> usize {
    rows.iter().filter(|r| in_filter(r, f)).count()
}

/// The filter "Ver todos" opens on: Pendentes while anyone is pending, else Feitos, else Com resposta.
pub fn first_filter(rows: &[Recipient]) -> Filter {
    if filter_count(rows, Filter::Pending) > 0 {
        Filter::Pending
    } else if filter_count(rows, Filter::Done) > 0 {
        Filter::Done
    } else {
        Filter::Replied
    }
}

/// The people still counted: delivered or on the way, not dismissed and not failed.
pub fn active(c: &Counts) -> u32 {
    c.done + c.pending + c.queued
}

/// The card's progress, 0..1: done of the people still counted.
pub fn progress(c: &Counts) -> f32 {
    c.done as f32 / active(c).max(1) as f32
}

/// How many "Lembrar pendentes" reaches: the delivered people not done and not dismissed. "Ver todos" passes its rows,
/// which change at once on "Dispensar".
pub fn nudge_count(c: &Counts, rows: Option<&[Recipient]>) -> u32 {
    rows.map_or(c.pending, |r| r.iter().filter(|r| r.status == "pending").count() as u32)
}

/// When "Lembrar pendentes" works again, from the card's `nudged_at`: None, now.
pub fn nudge_next_at(nudged_at: Option<i64>, now: i64) -> Option<i64> {
    nudged_at.filter(|at| now - at < NUDGE_MS).map(|at| at + NUDGE_MS)
}

const WEEK_PT: [&str; 7] = ["dom.", "seg.", "ter.", "qua.", "qui.", "sex.", "sáb."];
const WEEK_EN: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

fn weekday(d: chrono::Weekday, en: bool) -> &'static str {
    let i = d.num_days_from_sunday() as usize;
    if en { WEEK_EN[i] } else { WEEK_PT[i] }
}

/// The due day as the web's dueLabel: "sex., 19/12", "Fri, 12/19". Not a day: as it came.
pub fn due_label(due: &str, en: bool) -> String {
    let Ok(d) = chrono::NaiveDate::parse_from_str(due, "%Y-%m-%d") else {
        return due.to_string();
    };
    let w = weekday(d.weekday(), en);
    if en { format!("{w}, {:02}/{:02}", d.month(), d.day()) } else { format!("{w}, {:02}/{:02}", d.day(), d.month()) }
}

/// A time as the web's whenLabel: "14:02" today, "ter. 15:10" this week, "12/12 15:10" before (en: "03:10 PM").
pub fn when_label<Tz: TimeZone>(ts: i64, now: chrono::DateTime<Tz>, en: bool) -> String
where
    Tz::Offset: Copy + std::fmt::Display,
{
    let Some(at) = now.timezone().timestamp_millis_opt(ts).single() else {
        return String::new();
    };
    let time = if en { at.format("%I:%M %p").to_string() } else { at.format("%H:%M").to_string() };
    if at.date_naive() == now.date_naive() {
        return time;
    }
    let day = if now.timestamp_millis() - ts < 6 * 86_400_000 {
        weekday(at.weekday(), en).to_string()
    } else if en {
        format!("{:02}/{:02}", at.month(), at.day())
    } else {
        format!("{:02}/{:02}", at.day(), at.month())
    };
    format!("{day} {time}")
}

fn when(ts: i64, en: bool) -> String {
    when_label(ts, chrono::Local::now(), en)
}

/// One person's state, as the panel's row says it: "feito sex. 10:02", "pendente · leu ter. 15:10", "pendente · não
/// leu", "dispensado", "não entregue".
pub fn recipient_state(r: &Recipient, ack: bool, en: bool, when: &dyn Fn(i64) -> String) -> String {
    match r.status.as_str() {
        "done" => match r.done_at {
            None => say(en, if ack { "ciente" } else { "feito" }).into(),
            Some(at) => sayf(en, if ack { "ciente {when}" } else { "feito {when}" }, &[("when", &when(at))]),
        },
        "pending" => format!(
            "{} · {}",
            say(en, "pendente"),
            r.read_at.map_or_else(|| say(en, "não leu").to_string(), |at| sayf(en, "leu {when}", &[("when", &when(at))]))
        ),
        "queued" => say(en, "enviando").into(),
        "dismissed" => say(en, "dispensado").into(),
        "cancelled" => say(en, "não enviado: encerrado antes").into(),
        _ if r.error.as_deref() == Some("out_of_reach") => say(en, "não entregue: fora do seu alcance").into(),
        _ => say(en, "não entregue").into(),
    }
}

/// The card's count line, each side in its number: ("2 feitos", "3 pendentes"), ("1 ciente", "1 pendente").
pub fn count_labels(c: &Counts, ack: bool, en: bool) -> (String, String) {
    let waiting = c.pending + c.queued;
    let done = match (ack, c.done) {
        (true, 1) => say(en, "1 ciente").into(),
        (true, n) => sayf(en, "{n} cientes", &[("n", &n.to_string())]),
        (false, 1) => say(en, "1 feito").into(),
        (false, n) => sayf(en, "{n} feitos", &[("n", &n.to_string())]),
    };
    let waiting = if waiting == 1 { say(en, "1 pendente").into() } else { sayf(en, "{n} pendentes", &[("n", &waiting.to_string())]) };
    (done, waiting)
}

/// "N pessoas · prazo sex., 19/12 · enviado 14:02" (`people`: the card's still counted, the panel's total).
pub fn head_line(people: u32, due: Option<&str>, created_at: i64, en: bool) -> String {
    let mut parts = vec![if people == 1 { say(en, "1 pessoa").to_string() } else { sayf(en, "{n} pessoas", &[("n", &people.to_string())]) }];
    if let Some(d) = due {
        parts.push(sayf(en, "prazo {date}", &[("date", &due_label(d, en))]));
    }
    parts.push(sayf(en, "enviado {when}", &[("when", &when(created_at, en))]));
    parts.join(" · ")
}

/// "leram 4 · responderam 1 · enviando 2 · não entregue 1 · dispensados 1" (the last three only when any).
pub fn tally_line(c: &Counts, en: bool) -> String {
    let n = |k: &'static str, v: u32| sayf(en, k, &[("n", &v.to_string())]);
    let mut parts = vec![n("leram {n}", c.read), n("responderam {n}", c.replied)];
    for (k, v) in [("enviando {n}", c.queued), ("não entregue {n}", c.failed), ("dispensados {n}", c.dismissed)] {
        if v > 0 {
            parts.push(n(k, v));
        }
    }
    parts.join(" · ")
}

/// "Bia, Caio, Davi +2": the card's first pending people, and how many more.
pub fn waiting_names(t: &Track) -> String {
    let names: Vec<String> = t
        .pending
        .iter()
        .map(|p| p.name.as_deref().map(str::trim).filter(|n| !n.is_empty()).map_or_else(|| p.email.split('@').next().unwrap_or("").to_string(), str::to_string))
        .collect();
    let more = (t.counts.pending as usize).saturating_sub(t.pending.len());
    format!("{}{}", names.join(", "), if more > 0 { format!(" +{more}") } else { String::new() })
}

/// A dismissed person (or one brought back) as the panel shows them at once: back, they are done, pending or queued.
pub fn after_dismiss(r: &mut Recipient, back: bool) {
    r.status = if !back {
        "dismissed"
    } else if r.done_at.is_some() {
        "done"
    } else if r.book_id.is_some() {
        "pending"
    } else {
        "queued"
    }
    .into();
}

// ---- the copy (web application/copy.ts) ----

const COPY: &[(&str, &str)] = &[
    ("1 pessoa", "1 person"),
    ("{n} pessoas", "{n} people"),
    ("prazo {date}", "due {date}"),
    ("enviado {when}", "sent {when}"),
    ("leram {n}", "read {n}"),
    ("responderam {n}", "replied {n}"),
    ("enviando {n}", "sending {n}"),
    ("não entregue {n}", "not delivered {n}"),
    ("dispensados {n}", "dismissed {n}"),
    ("Faltam", "Still to do"),
    ("Ver todos", "See all"),
    ("Lembrar 1 pendente", "Remind 1 pending"),
    ("Lembrar {n} pendentes", "Remind {n} pending"),
    ("Lembrete enviado. De novo {when}", "Reminder sent. Again {when}"),
    ("Lembrar de novo {when}", "Remind again {when}"),
    ("Encerrar", "Close"),
    ("Encerrado {when}", "Closed {when}"),
    ("Encerrar o comunicado?", "Close the announcement?"),
    (
        "Ninguém mais recebe nem é lembrado, e os pendentes saem de “Esperam por você”. As threads continuam.",
        "Nobody else gets it or is reminded, and the pending people leave “Waiting on you”. The threads stay.",
    ),
    ("Cancelar", "Cancel"),
    ("Fechar", "Close"),
    ("1 ciente", "1 got it"),
    ("{n} cientes", "{n} got it"),
    ("1 feito", "1 done"),
    ("{n} feitos", "{n} done"),
    ("1 pendente", "1 pending"),
    ("{n} pendentes", "{n} pending"),
    ("Comunicado: {title}", "Announcement: {title}"),
    ("Pendentes", "Pending"),
    ("Cientes", "Got it"),
    ("Feitos", "Done"),
    ("Com resposta", "Replied"),
    ("Fora da conta", "Not counted"),
    ("Carregando…", "Loading…"),
    ("Ninguém pendente.", "Nobody pending."),
    ("Ninguém marcou ainda.", "Nobody marked it yet."),
    ("Ninguém respondeu ainda.", "Nobody replied yet."),
    ("Ninguém fora da conta.", "Nobody out of the count."),
    ("Dispensar {name}", "Dismiss {name}"),
    ("Trazer de volta", "Bring back"),
    ("{name} saiu da conta: sem lembrete e sem pendência.", "{name} left the count: no reminder and nothing pending."),
    ("Desfazer", "Undo"),
    ("ciente", "got it"),
    ("feito", "done"),
    ("ciente {when}", "got it {when}"),
    ("feito {when}", "done {when}"),
    ("pendente", "pending"),
    ("leu {when}", "read {when}"),
    ("não leu", "not read"),
    ("enviando", "sending"),
    ("dispensado", "dismissed"),
    ("não enviado: encerrado antes", "not sent: closed before"),
    ("não entregue: fora do seu alcance", "not delivered: out of your reach"),
    ("não entregue", "not delivered"),
    ("Não deu para carregar.", "Couldn't load."),
    ("Não deu para lembrar.", "Couldn't send the reminder."),
    ("Não deu para encerrar.", "Couldn't close it."),
    ("Não deu para dispensar.", "Couldn't dismiss."),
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

// ---- the requests ----

enum Op {
    /// GET /api/broadcasts/<id>; `panel`: "Ver todos" opened (`?from=panel`).
    Get { panel: bool },
    Nudge,
    Close,
    Dismiss { email: String, name: String, back: bool },
}

enum Answer {
    Detail(Detail),
    /// Nudged: how many, and when it works again. Too soon: only when.
    Nudged { nudged: Option<u32>, next_at: Option<i64> },
    Closed,
    Dismissed { email: String, name: String, back: bool },
    /// The server's text when it sent one.
    Failed { what: &'static str, text: String },
}

fn run(pe: &mut crate::person::Person, id: &str, op: &Op) -> anyhow::Result<Answer> {
    let base = format!("/api/broadcasts/{}", crate::person::url_encode(id));
    let refused = |what: &'static str, v: &Value| Answer::Failed { what, text: v["error"].as_str().unwrap_or("").to_string() };
    Ok(match op {
        Op::Get { panel } => {
            let v = pe.get(&format!("{base}{}", if *panel { "?from=panel" } else { "" }))?;
            match detail_of(&v) {
                Some(d) => Answer::Detail(d),
                None => refused("get", &v),
            }
        }
        Op::Nudge => {
            let (status, v) = pe.api_post_status(&format!("{base}/nudge"), json!({}))?;
            match status {
                429 => Answer::Nudged { nudged: None, next_at: v["next_at"].as_f64().map(|t| t as i64).filter(|t| *t > 0) },
                200..300 => Answer::Nudged { nudged: Some(v["nudged"].as_f64().unwrap_or(0.0) as u32), next_at: v["next_at"].as_f64().map(|t| t as i64) },
                _ => refused("nudge", &v),
            }
        }
        Op::Close => {
            let (status, v) = pe.api_post_status(&format!("{base}/close"), json!({}))?;
            if (200..300).contains(&status) { Answer::Closed } else { refused("close", &v) }
        }
        Op::Dismiss { email, name, back } => {
            let mut body = json!({"email": email});
            if *back {
                body["undo"] = json!(true);
            }
            let (status, v) = pe.api_post_status(&format!("{base}/dismiss"), body)?;
            if (200..300).contains(&status) {
                Answer::Dismissed { email: email.clone(), name: name.clone(), back: *back }
            } else {
                refused("dismiss", &v)
            }
        }
    })
}

// ---- the state of each card while the app runs ----

/// One card's state (by broadcast id): what the web keeps in BroadcastTracker's and BroadcastPanel's `$state`.
#[derive(Default)]
pub struct View {
    preset: bool,
    panel: bool,
    /// "Ver todos" asked with `from=panel` since it opened.
    opened: bool,
    /// The `rev` the panel last asked for.
    read_rev: Option<i64>,
    detail: Option<Detail>,
    loading: bool,
    load_error: String,
    filter: Option<Filter>,
    busy: Option<String>,
    undo: Option<(String, String)>,
    row_error: String,
    nudge_busy: bool,
    nudge_at: Option<i64>,
    nudged: Option<u32>,
    error: String,
    closing: bool,
    close_busy: bool,
    close_error: String,
    /// DECO_TRACK=dismissed: the first pending person is dismissed (here only) once the people are read.
    fake_dismiss: bool,
}

pub struct Tracks {
    views: HashMap<String, View>,
    /// The newest card drawn: the scripted state (DECO_TRACK) goes to it.
    newest: Option<i64>,
    tx: Sender<(String, anyhow::Result<Answer>)>,
    rx: Receiver<(String, anyhow::Result<Answer>)>,
}

impl Default for Tracks {
    fn default() -> Self {
        let (tx, rx) = channel();
        Tracks { views: HashMap::new(), newest: None, tx, rx }
    }
}

impl Tracks {
    fn send(&self, id: &str, op: Op, ctx: &egui::Context) {
        let (tx, ctx, id) = (self.tx.clone(), ctx.clone(), id.to_string());
        let origin = crate::jobs::origin();
        std::thread::spawn(move || {
            let out = crate::person::saved(&origin, |pe| run(pe, &id, &op));
            if let Err(e) = &out {
                eprintln!("error: broadcast {id}: {e:#}");
            }
            let _ = tx.send((id, out));
            ctx.request_repaint();
        });
    }

    /// The answers that came back, into their cards.
    fn take(&mut self, en: bool) {
        while let Ok((id, out)) = self.rx.try_recv() {
            let Some(v) = self.views.get_mut(&id) else { continue };
            // the action that failed, never the server's words (those go to the log)
            let failed = |what: &str, text: &str| {
                eprintln!("broadcast {what}: {text}");
                say(
                    en,
                    match what {
                        "get" => "Não deu para carregar.",
                        "nudge" => "Não deu para lembrar.",
                        "close" => "Não deu para encerrar.",
                        _ => "Não deu para dispensar.",
                    },
                )
                .to_string()
            };
            match out {
                Ok(Answer::Detail(mut d)) => {
                    if std::mem::take(&mut v.fake_dismiss)
                        && let Some(r) = d.recipients.iter_mut().find(|r| r.status == "pending")
                    {
                        after_dismiss(r, false);
                        v.undo = Some((r.email.clone(), r.name.clone().unwrap_or_else(|| r.email.clone())));
                    }
                    (v.detail, v.loading, v.load_error) = (Some(d), false, String::new());
                }
                Ok(Answer::Nudged { nudged, next_at }) => {
                    v.nudge_busy = false;
                    v.nudge_at = next_at;
                    if nudged.is_some() {
                        v.nudged = nudged;
                    }
                }
                Ok(Answer::Closed) => (v.close_busy, v.closing) = (false, false),
                Ok(Answer::Dismissed { email, name, back }) => {
                    v.busy = None;
                    if let Some(r) = v.detail.as_mut().and_then(|d| d.recipients.iter_mut().find(|r| r.email == email)) {
                        after_dismiss(r, back);
                    }
                    v.undo = (!back).then_some((email, name));
                }
                Ok(Answer::Failed { what, text }) => match what {
                    "get" => (v.loading, v.load_error) = (false, failed(what, &text)),
                    "nudge" => (v.nudge_busy, v.error) = (false, failed(what, &text)),
                    "close" => (v.close_busy, v.close_error) = (false, failed(what, &text)),
                    _ => (v.busy, v.row_error) = (None, failed(what, &text)),
                },
                Err(e) => {
                    if v.loading {
                        (v.loading, v.load_error) = (false, failed("get", &e.to_string()));
                    }
                    if v.nudge_busy {
                        (v.nudge_busy, v.error) = (false, failed("nudge", &e.to_string()));
                    }
                    if v.close_busy {
                        (v.close_busy, v.close_error) = (false, failed("close", &e.to_string()));
                    }
                    if v.busy.take().is_some() {
                        v.row_error = failed("dismiss", &e.to_string());
                    }
                }
            }
        }
    }
}

/// What a card's draw asked of the app.
#[derive(Default)]
struct Out {
    ops: Vec<Op>,
    open: Option<(String, String)>,
}

/// A muted line, wrapped.
fn muted(ui: &mut egui::Ui, text: impl Into<String>, p: &Palette) -> egui::Response {
    ui.add(egui::Label::new(RichText::new(text.into()).font(crate::ds::meta()).color(p.muted_fg)).wrap())
}

impl App {
    /// A broadcast's tracking card, in a message of your smart Inbox, in place of its native card (web
    /// BroadcastTracker). `msg`: the message's id, so the newest card takes the scripted state.
    pub(crate) fn track_ui(&mut self, ui: &mut egui::Ui, msg: i64, t: &Track, p: &Palette) {
        let en = crate::i18n::english();
        let ctx = ui.ctx().clone();
        self.tracks.take(en);
        if self.tracks.newest.is_none_or(|m| msg > m) {
            self.tracks.newest = Some(msg);
        }
        let mut v = self.tracks.views.remove(&t.id).unwrap_or_default();
        if !v.preset && self.tracks.newest == Some(msg) {
            v.preset = true;
            match std::env::var("DECO_TRACK").as_deref() {
                Ok("panel") => v.panel = true,
                Ok("dismissed") => (v.panel, v.fake_dismiss) = (true, true),
                Ok("close") => v.closing = true,
                _ => {}
            }
        }
        let now = crate::live_ui::now_ms();
        let next_at = v.nudge_at.unwrap_or(0).max(nudge_next_at(t.nudged_at, now).unwrap_or(0));
        let next_at = (next_at > now).then_some(next_at);
        if let Some(at) = next_at {
            ctx.request_repaint_after(std::time::Duration::from_millis((at - now).clamp(1000, 60_000) as u64));
        }
        let mut out = Out::default();
        let w = ui.available_width().min(MAX_W);
        let c = t.counts;
        let card = Frame::new()
            .fill(p.card)
            .stroke(Stroke::new(1.0, p.border))
            .corner_radius(CornerRadius::same(radius::SURFACE as u8))
            .show(ui, |ui| {
                ui.set_width(w - 2.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                Frame::new().inner_margin(Margin { left: 12, right: 12, top: 12, bottom: 0 }).show(ui, |ui| {
                    muted(ui, head_line(active(&c), t.due.as_deref(), t.created_at, en), p);
                    ui.add_space(8.0);
                    // the progress and "2 feitos · 3 pendentes"
                    ui.horizontal(|ui| {
                        let (done, waiting) = count_labels(&c, t.ack(), en);
                        let mut job = egui::text::LayoutJob::default();
                        let fmt = |w: u16| egui::TextFormat::simple(crate::ds::body(w), p.foreground);
                        job.append(&done, 0.0, fmt(crate::ds::weight::SEMIBOLD));
                        job.append(&format!(" · {waiting}"), 0.0, fmt(crate::ds::weight::REGULAR));
                        let gal = ui.fonts_mut(|f| f.layout_job(job));
                        let bar_w = (ui.available_width() - gal.size().x - 8.0).max(24.0);
                        let (r, _) = ui.allocate_exact_size(vec2(bar_w, gal.size().y), Sense::hover());
                        let track = egui::Rect::from_center_size(r.center(), vec2(r.width(), 8.0));
                        ui.painter().rect_filled(track, radius::FULL, theme::mix(p.muted, p.foreground, 0.08));
                        let fill = progress(&c);
                        if fill > 0.0 {
                            ui.painter().rect_filled(track.with_max_x(track.left() + track.width() * fill), radius::FULL, p.foreground);
                        }
                        let (tr, _) = ui.allocate_exact_size(gal.size(), Sense::hover());
                        ui.painter().galley(tr.min, gal, p.foreground);
                    });
                    ui.add_space(4.0);
                    muted(ui, tally_line(&c, en), p);
                    if !t.pending.is_empty() {
                        ui.add_space(8.0);
                        let mut job = egui::text::LayoutJob::default();
                        job.append(&format!("{}: ", say(en, "Faltam")), 0.0, egui::TextFormat::simple(crate::ds::body(crate::ds::weight::REGULAR), p.muted_fg));
                        job.append(&waiting_names(t), 0.0, egui::TextFormat::simple(crate::ds::body(crate::ds::weight::REGULAR), p.foreground));
                        job.wrap = egui::text::TextWrapping::truncate_at_width(ui.available_width());
                        ui.label(job);
                    }
                });
                ui.add_space(12.0);
                // the foot: Ver todos, Lembrar, Encerrar (web border-t bg-muted/40)
                let top = ui.cursor().top();
                let (x0, x1) = (ui.max_rect().left(), ui.max_rect().right());
                let foot = Frame::new().fill(theme::mix(p.card, p.muted, 0.4)).inner_margin(Margin::symmetric(8, 6)).corner_radius(CornerRadius {
                    nw: 0,
                    ne: 0,
                    sw: radius::SURFACE as u8 - 1,
                    se: radius::SURFACE as u8 - 1,
                });
                foot.show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let note = ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                        let all = ui.add(Button::new(say(en, "Ver todos")).variant(Variant::Ghost).size(Size::Xs).leading(Icon::Users).id(egui::Id::new(("track_all", &t.id))));
                        self.hits.insert("track_all".into(), all.rect);
                        if all.clicked() {
                            v.panel = true;
                        }
                        self.track_actions(ui, &mut v, t, false, nudge_count(&c, None), next_at, en, &mut out, p)
                    });
                    if let Some(n) = note.inner {
                        ui.horizontal(|ui| {
                            ui.add_space(8.0);
                            muted(ui, n, p);
                        });
                    }
                });
                ui.painter().hline(x0..=x1, top, Stroke::new(1.0, p.border));
                if !v.error.is_empty() {
                    Frame::new().inner_margin(Margin { left: 12, right: 12, top: 4, bottom: 8 }).show(ui, |ui| {
                        ui.label(RichText::new(&v.error).font(crate::ds::meta()).color(p.destructive));
                    });
                }
            });
        self.hits.insert("track_card".into(), card.response.rect);
        if v.panel {
            self.track_panel(&ctx, &mut v, t, next_at, en, &mut out, p);
        } else {
            (v.opened, v.read_rev, v.undo, v.filter) = (false, None, None, None);
            v.row_error.clear();
        }
        if v.closing {
            let mut yes = false;
            let mut no = false;
            let modal = Dialog::new(("track_close", &t.id))
                .alert()
                .busy(v.close_busy)
                .title(say(en, "Encerrar o comunicado?"))
                .description(say(en, "Ninguém mais recebe nem é lembrado, e os pendentes saem de “Esperam por você”. As threads continuam."))
                .show(&ctx, |ui| {
                    if !v.close_error.is_empty() {
                        ui.label(RichText::new(&v.close_error).font(crate::ds::meta()).color(p.destructive));
                    }
                    let a = dialog::confirm_footer(ui, say(en, "Encerrar"), Variant::Destructive, v.close_busy);
                    self.hits.insert("track_close_ok".into(), a.action);
                    (yes, no) = (a.yes, a.no);
                });
            if yes && !v.close_busy {
                v.close_busy = true;
                v.close_error.clear();
                out.ops.push(Op::Close);
            } else if no || modal.close && !v.close_busy {
                v.closing = false;
                v.close_error.clear();
            }
        }
        for op in out.ops {
            self.tracks.send(&t.id, op, &ctx);
        }
        self.tracks.views.insert(t.id.clone(), v);
        if let Some((book, thread)) = out.open {
            // a thread opens beside the Inbox's list, as the summary's rows do (brief.rs)
            self.smart.beside = (thread != "main").then(|| book.clone());
            self.open_room_at(&book, &thread);
        }
    }

    /// "Lembrar N pendentes" (and when it works again) and "Encerrar", or "Encerrado {quando}": the card's foot and the
    /// panel's (web BroadcastTracker's `actions` snippet).
    #[allow(clippy::too_many_arguments)]
    /// The line under it ("Lembrar de novo {quando}") comes back, for the caller to draw under the row.
    fn track_actions(&mut self, ui: &mut egui::Ui, v: &mut View, t: &Track, in_panel: bool, pending: u32, next_at: Option<i64>, en: bool, out: &mut Out, p: &Palette) -> Option<String> {
        let size = if in_panel { Size::Sm } else { Size::Xs };
        // a narrow card (web @max-sm): Encerrar keeps the first row, Lembrar goes to a row of its own under it
        let stack = !in_panel && t.closed_at.is_none() && ui.available_width() < 300.0;
        if stack {
            self.track_close_btn(ui, v, t, in_panel, size, en);
            ui.end_row();
        }
        if let Some(at) = t.closed_at {
            ui.add_space(4.0);
            let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
            icons::paint(ui.painter(), r, Icon::X, 14.0, p.muted_fg);
            muted(ui, sayf(en, "Encerrado {when}", &[("when", &when(at, en))]), p);
            return None;
        }
        let label = if pending == 1 { say(en, "Lembrar 1 pendente").to_string() } else { sayf(en, "Lembrar {n} pendentes", &[("n", &pending.to_string())]) };
        let nudge = ui.add(
            Button::new(label)
                .variant(if in_panel { Variant::Default } else { Variant::Ghost })
                .size(size)
                .leading(Icon::Bell)
                .enabled(!v.nudge_busy && next_at.is_none() && pending > 0)
                .id(egui::Id::new(("track_nudge", &t.id, in_panel))),
        );
        self.hits.insert(if in_panel { "track_panel_nudge" } else { "track_nudge" }.into(), nudge.rect);
        if nudge.clicked() && !v.nudge_busy && next_at.is_none() && pending > 0 {
            v.nudge_busy = true;
            v.error.clear();
            out.ops.push(Op::Nudge);
        }
        if !stack {
            self.track_close_btn(ui, v, t, in_panel, size, en);
        }
        next_at.map(|at| {
            let w = if v.nudged.is_some() { "Lembrete enviado. De novo {when}" } else { "Lembrar de novo {when}" };
            sayf(en, w, &[("when", &when(at, en))])
        })
    }

    /// "Encerrar", at the row's right end; it asks first.
    fn track_close_btn(&mut self, ui: &mut egui::Ui, v: &mut View, t: &Track, in_panel: bool, size: Size, en: bool) {
        let close = ui
            .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add(Button::new(say(en, "Encerrar")).variant(Variant::Ghost).size(size).leading(Icon::X).id(egui::Id::new(("track_close_btn", &t.id, in_panel))))
            })
            .inner;
        self.hits.insert(if in_panel { "track_panel_close" } else { "track_close" }.into(), close.rect);
        if close.clicked() {
            v.closing = true;
        }
    }

    /// "Ver todos" (web BroadcastPanel): the people, by filter, each opening their thread; Dispensar / Trazer de volta.
    #[allow(clippy::too_many_arguments)]
    fn track_panel(&mut self, ctx: &egui::Context, v: &mut View, t: &Track, next_at: Option<i64>, en: bool, out: &mut Out, p: &Palette) {
        // read on open (with its event) and again on each change of the card (rev) while open
        if v.read_rev != Some(t.rev) {
            let first = !v.opened;
            v.opened = true;
            v.read_rev = Some(t.rev);
            v.loading = v.detail.as_ref().is_none_or(|d| d.id != t.id);
            out.ops.push(Op::Get { panel: first });
        }
        let rows: Vec<Recipient> = v.detail.as_ref().filter(|d| d.id == t.id).map(|d| d.recipients.clone()).unwrap_or_default();
        let closed = v.detail.as_ref().and_then(|d| d.closed_at).or(t.closed_at).is_some();
        let shown = v.filter.unwrap_or_else(|| first_filter(&rows));
        let label = |f: Filter| match f {
            Filter::Pending => say(en, "Pendentes"),
            Filter::Done => say(en, if t.ack() { "Cientes" } else { "Feitos" }),
            Filter::Replied => say(en, "Com resposta"),
            Filter::Out => say(en, "Fora da conta"),
        };
        let head = head_line(t.total, t.due.as_deref(), t.created_at, en);
        let have = v.detail.as_ref().is_some_and(|d| d.id == t.id);
        let modal = Dialog::new(("track_panel", &t.id))
            .title(sayf(en, "Comunicado: {title}", &[("title", &t.title)]))
            .description(head)
            .close_label(say(en, "Fechar"))
            .width(576.0)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                // the filters (Fora da conta only when anyone is out)
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for f in FILTERS {
                        let n = filter_count(&rows, f);
                        if f == Filter::Out && n == 0 {
                            continue;
                        }
                        let on = shown == f;
                        let b = ui.add(
                            Button::new(format!("{} {n}", label(f)))
                                .variant(if on { Variant::Secondary } else { Variant::Ghost })
                                .size(Size::Xs)
                                .id(egui::Id::new(("track_filter", &t.id, f as u8))),
                        );
                        self.hits.insert(format!("track_filter_{}", f as u8), b.rect);
                        if b.clicked() {
                            v.filter = Some(f);
                        }
                    }
                });
                ui.add_space(12.0);
                if v.loading && !have {
                    ui.add_space(12.0);
                    muted(ui, say(en, "Carregando…"), p);
                    ui.add_space(12.0);
                } else if !v.load_error.is_empty() && !have {
                    ui.add_space(12.0);
                    ui.label(RichText::new(&v.load_error).color(p.destructive));
                    ui.add_space(12.0);
                } else {
                    let list: Vec<&Recipient> = rows.iter().filter(|r| in_filter(r, shown)).collect();
                    if list.is_empty() {
                        let empty = match shown {
                            Filter::Pending => "Ninguém pendente.",
                            Filter::Done => "Ninguém marcou ainda.",
                            Filter::Replied => "Ninguém respondeu ainda.",
                            Filter::Out => "Ninguém fora da conta.",
                        };
                        ui.add_space(24.0);
                        ui.vertical_centered(|ui| muted(ui, say(en, empty), p));
                        ui.add_space(24.0);
                    } else {
                        egui::ScrollArea::vertical().max_height(384.0).auto_shrink([false, true]).show(ui, |ui| {
                            for r in list {
                                self.track_row(ui, v, t, r, closed, en, out, p);
                            }
                        });
                    }
                }
                if let Some((email, name)) = v.undo.clone() {
                    ui.add_space(12.0);
                    Frame::new().fill(theme::mix(p.card, p.muted, 0.5)).corner_radius(CornerRadius::same(radius::CONTROL as u8)).inner_margin(Margin::symmetric(8, 6)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            muted(ui, sayf(en, "{name} saiu da conta: sem lembrete e sem pendência.", &[("name", &name)]), p);
                            let undo = ui.add(Button::new(say(en, "Desfazer")).variant(Variant::Ghost).size(Size::Xs).id(egui::Id::new(("track_undo", &t.id))));
                            self.hits.insert("track_undo".into(), undo.rect);
                            if undo.clicked() && v.busy.is_none() {
                                v.busy = Some(email.clone());
                                v.row_error.clear();
                                out.ops.push(Op::Dismiss { email, name, back: true });
                            }
                        });
                    });
                }
                if !v.row_error.is_empty() {
                    ui.add_space(8.0);
                    ui.label(RichText::new(&v.row_error).font(crate::ds::meta()).color(p.destructive));
                }
                ui.add_space(12.0);
                let top = ui.cursor().top();
                ui.painter().hline(ui.max_rect().x_range(), top, Stroke::new(1.0, p.border));
                ui.add_space(12.0);
                let note = ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                    let pending = nudge_count(&t.counts, have.then_some(rows.as_slice()));
                    self.track_actions(ui, v, t, true, pending, next_at, en, out, p)
                });
                if let Some(n) = note.inner {
                    ui.add_space(4.0);
                    muted(ui, n, p);
                }
            });
        self.hits.insert("track_panel".into(), modal.rect);
        if modal.close {
            v.panel = false;
        }
    }

    /// One person of "Ver todos": face, name, state and time, last reply; the row opens their thread.
    #[allow(clippy::too_many_arguments)]
    fn track_row(&mut self, ui: &mut egui::Ui, v: &mut View, t: &Track, r: &Recipient, closed: bool, en: bool, out: &mut Out, p: &Palette) {
        let name = r.name.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| r.email.clone());
        let state = recipient_state(r, t.ack(), en, &|ts| when(ts, en));
        let h = if r.last_reply.is_some() { 58.0 } else { 42.0 };
        let w = ui.available_width();
        let action_w = match r.status.as_str() {
            _ if closed => 0.0,
            "pending" | "queued" => 32.0,
            "dismissed" => 120.0,
            _ => 0.0,
        };
        let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
        let row = rect.with_max_x(rect.right() - action_w);
        let target = r.book_id.clone().zip(r.thread.clone());
        let resp = ui.interact(row, egui::Id::new(("track_person", &t.id, &r.email)), if target.is_some() { Sense::click() } else { Sense::hover() });
        if target.is_some() && resp.hovered() {
            ui.painter().rect_filled(row, radius::CONTROL, theme::mix(p.card, p.accent, 0.6));
        }
        let resp = if target.is_some() { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
        if resp.clicked()
            && let Some((book, thread)) = target
        {
            v.panel = false;
            out.open = Some((book, thread));
        }
        let face = egui::Rect::from_min_size(egui::pos2(row.left() + 8.0, row.top() + 8.0), Vec2::splat(24.0));
        crate::avatar::paint(ui.ctx(), ui.painter(), face, &r.email);
        let x = face.right() + 10.0;
        let tw = (row.right() - x - 8.0).max(10.0);
        let line = |text: String, font: egui::FontId, color: Color32| {
            let mut job = egui::text::LayoutJob::simple_singleline(text, font, color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(tw);
            ui.fonts_mut(|f| f.layout_job(job))
        };
        let g1 = line(name.clone(), crate::ds::body(crate::ds::weight::MEDIUM), p.foreground);
        let g2 = line(state, crate::ds::meta(), p.muted_fg);
        let mut y = row.top() + 5.0;
        let h1 = g1.size().y;
        ui.painter().galley(egui::pos2(x, y), g1, p.foreground);
        y += h1;
        let h2 = g2.size().y;
        ui.painter().galley(egui::pos2(x, y), g2, p.muted_fg);
        y += h2;
        if let Some(reply) = &r.last_reply {
            let ic = egui::Rect::from_min_size(egui::pos2(x, y + 2.0), Vec2::splat(12.0));
            icons::paint(ui.painter(), ic, Icon::CornerDownRight, 12.0, p.muted_fg);
            let mut job = egui::text::LayoutJob::simple_singleline(format!("“{reply}”"), crate::ds::meta(), p.foreground);
            job.wrap = egui::text::TextWrapping::truncate_at_width((tw - 16.0).max(10.0));
            let g3 = ui.fonts_mut(|f| f.layout_job(job));
            ui.painter().galley(egui::pos2(x + 16.0, y), g3, p.foreground);
        }
        if action_w > 0.0 {
            let slot = egui::Rect::from_min_max(egui::pos2(rect.right() - action_w, rect.top()), rect.max);
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(slot).layout(egui::Layout::right_to_left(egui::Align::Center)));
            let busy = v.busy.as_deref() == Some(r.email.as_str());
            let back = r.status == "dismissed";
            let b = if back {
                child.add(Button::new(say(en, "Trazer de volta")).variant(Variant::Ghost).size(Size::Xs).enabled(!busy).id(egui::Id::new(("track_back", &t.id, &r.email))))
            } else {
                child
                    .add(Button::new("").variant(Variant::Ghost).size(Size::IconXs).leading(Icon::UserMinus).enabled(!busy).id(egui::Id::new(("track_dismiss", &t.id, &r.email))))
                    .on_hover_text(sayf(en, "Dispensar {name}", &[("name", &name)]))
            };
            self.hits.entry(if back { "track_back".into() } else { "track_dismiss".into() }).or_insert(b.rect);
            if b.clicked() && v.busy.is_none() {
                v.busy = Some(r.email.clone());
                v.row_error.clear();
                out.ops.push(Op::Dismiss { email: r.email.clone(), name: name.clone(), back });
            }
        }
    }
}
