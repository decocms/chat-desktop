//! The sender's create screen for broadcasts ("Novo comunicado", decocms/chat web/features/broadcasts/
//! BroadcastComposer.svelte, composer.ts, model.ts, api.ts; shared/broadcast.ts). One message to a group, where each
//! person gets their own thread in the DM with you and marks it done. Two steps in one dialog, as the web's:
//!
//! 1. Para: chips for your company's domains (`GET /api/broadcasts/domains`, `?from=room` when a room's menu opened
//!    it: the server's open event), rooms you are in (not a DM, a smart Inbox or a chat channel; a group conversation
//!    is a room here) and people (your rooms' people and connections, then the server's search past the 200 of
//!    /api/me: `GET /api/broadcasts/people?q=`, 250 ms after the last key, two letters at least). The server resolves
//!    the list as you pick (`POST /api/broadcasts/preview {audience}`, 300 ms after the last change): the count, each
//!    person with why they are in it and a button that takes them out, and who is left out and why ("Desfazer" on the
//!    ones you took out). The caps (200 people, 10 a day) are on screen; the server's refusals show as it words them.
//! 2. Mensagem: Título (200), Mensagem (4000), Feito or Ciente, an optional due day (a month calendar, from today).
//!    "Enviar para N pessoas" waits 5 s with "Desfazer" (closing the dialog is Desfazer too), then sends once
//!    (`POST /api/broadcasts`): the draft's `client_id` makes a retry return the first broadcast. Sent, the app reads
//!    `GET /api/broadcasts/<id>` and opens its tracker thread in your smart Inbox.
//!
//! The draft stays in memory while the dialog is closed, until it is sent, one per account (origin + email), as the
//! web's one dialog per page. Entries: "Novo comunicado" on top of the + (Nova mensagem) and "Comunicado para a sala"
//! in a room's menu, which adds that room's chip.
//!
//! The text is in this module's own table (`COPY`), as broadcast_track.rs does.
//! `DECO_BROADCAST=pick|write|undo` opens the dialog with a scripted draft (screenshots: scripts/screenshots.sh
//! `broadcast-new*`, bench/session-mock.py mode `smart`).

use crate::App;
use crate::ds::button::{Button, Size, Variant};
use crate::ds::dialog::Dialog;
use crate::ds::input::{self, Input};
use crate::ds::radius;
use crate::ds::tooltip::DsTooltip;
use crate::icons::{self, Icon};
use crate::theme::{self, Palette};
use chrono::{Datelike, NaiveDate};
use egui::{Color32, CornerRadius, Frame, Margin, RichText, Sense, Stroke, Vec2, pos2, vec2};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};

/// shared/broadcast.ts BROADCAST_MAX_PEOPLE, BROADCAST_DAY_MAX, BROADCAST_TITLE_MAX, BROADCAST_BODY_MAX.
pub const MAX_PEOPLE: u32 = 200;
pub const DAY_MAX: u32 = 10;
pub const TITLE_MAX: usize = 200;
pub const BODY_MAX: usize = 4000;
/// The "Desfazer" time after "Enviar" (web composer.ts BROADCAST_UNDO_MS).
pub const UNDO_SECS: f64 = 5.0;
/// `md:max-w-xl`.
const WIDTH: f32 = 576.0;
/// The reasons someone is left out, in the web's order (shared/broadcast.ts BROADCAST_EXCLUDED).
const EXCLUDED: [&str; 5] = ["self", "bot", "removed", "no_account", "out_of_reach"];

const COPY: &[(&str, &str)] = &[
    ("Novo comunicado", "New announcement"),
    ("Comunicado para a sala", "Announcement to the room"),
    ("Cada pessoa recebe uma thread na DM com você e marca quando fizer.", "Each person gets a thread in their DM with you and marks it when done."),
    ("Para 1 pessoa", "To 1 person"),
    ("Para {n} pessoas", "To {n} people"),
    ("Fechar", "Close"),
    ("Para", "To"),
    ("Todos de @{domain}", "Everyone at @{domain}"),
    ("Sala: {room}", "Room: {room}"),
    ("Tirar {name}", "Remove {name}"),
    ("Buscar pessoas, salas ou @domínio", "Search people, rooms or @domain"),
    ("sua empresa", "your company"),
    ("membros", "members"),
    ("Digite mais uma letra", "Type one more letter"),
    ("Ninguém que você pode chamar na DM com esse nome", "Nobody you can DM by that name"),
    ("Ninguém escolhido ainda", "Nobody picked yet"),
    ("1 pessoa", "1 person"),
    ("{n} pessoas", "{n} people"),
    (
        "No máximo {max} pessoas por comunicado e {day} comunicados por dia. Só quem você já pode chamar na DM.",
        "At most {max} people per announcement and {day} announcements a day. Only people you can already DM.",
    ),
    ("São {n} pessoas: o máximo é {max}. Tire uma regra ou algumas pessoas.", "That is {n} people: the most is {max}. Take out a rule or some people."),
    ("Tirar {name} da lista", "Take {name} out of the list"),
    ("e mais {n}", "and {n} more"),
    ("Excluídos ({n})", "Left out ({n})"),
    ("você", "you"),
    ("bot ou agent", "bot or agent"),
    ("removido por você", "removed by you"),
    ("sem conta", "no account"),
    ("fora do seu alcance", "out of your reach"),
    ("escolhido por você", "picked by you"),
    ("uma sala", "a room"),
    ("Desfazer", "Undo"),
    ("Cancelar", "Cancel"),
    ("Escrever", "Write"),
    ("Título", "Title"),
    ("Ex.: Ligar o 2FA até sexta", "E.g. Turn on 2FA by Friday"),
    ("Mensagem", "Message"),
    ("O que cada pessoa precisa saber ou fazer", "What each person needs to know or do"),
    ("Feito", "Done"),
    ("Ciente", "Got it"),
    ("prazo {date}", "due {date}"),
    ("Prazo (opcional)", "Due date (optional)"),
    ("Tirar o prazo", "Remove the due date"),
    ("Cada pessoa confirma com Ciente que leu.", "Each person confirms with Got it that they read it."),
    ("Cada pessoa marca Feito quando terminar.", "Each person marks Done when they finish."),
    (
        "Cada uma recebe na DM com você e é avisada uma vez. As respostas ficam só entre vocês dois.",
        "Each one gets it in their DM with you and is notified once. Replies stay between the two of you.",
    ),
    ("Enviando para {n} pessoas em {s} s", "Sending to {n} people in {s} s"),
    ("Voltar", "Back"),
    ("Enviar para 1 pessoa", "Send to 1 person"),
    ("Enviar para {n} pessoas", "Send to {n} people"),
    ("Não deu para carregar a prévia.", "Couldn't load the preview."),
    ("Não deu para enviar o comunicado.", "Couldn't send the announcement."),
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

// ---- the draft and the server's list (pure) ----

/// A person you picked or found: email and name (the name may be empty).
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    pub email: String,
    pub name: String,
}

impl Pick {
    pub fn label(&self) -> &str {
        if self.name.trim().is_empty() { &self.email } else { &self.name }
    }
}

/// The draft's "Para" (web model.ts BroadcastDraftAudience): what you picked, before the server resolves it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Audience {
    pub people: Vec<Pick>,
    pub domains: Vec<String>,
    /// Rooms: id and title.
    pub rooms: Vec<(String, String)>,
    /// People you took out of the list, by email.
    pub exclude: Vec<String>,
}

impl Audience {
    /// Nothing picked yet: no preview to ask for.
    pub fn is_empty(&self) -> bool {
        self.people.is_empty() && self.domains.is_empty() && self.rooms.is_empty()
    }
    /// The request's audience (shared/schemas.ts BroadcastAudience).
    pub fn body(&self) -> Value {
        json!({
            "people": self.people.iter().map(|p| p.email.as_str()).collect::<Vec<_>>(),
            "domains": self.domains,
            "rooms": self.rooms.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(),
            "exclude": self.exclude,
        })
    }
}

/// Every word of `query` is in `text` (accents and case ignored): web model.ts `matches`.
pub fn matches(text: &str, query: &str) -> bool {
    let hay = crate::composer::fold(text);
    crate::composer::fold(query).split_whitespace().all(|w| hay.contains(w))
}

/// The search's people (web model.ts mergePeople): the ones the app knows, then the server's, each once, without the
/// ones already picked and without you; at most `max`.
pub fn merge_people(local: &[Pick], server: &[Pick], picked: &[Pick], me: &str, max: usize) -> Vec<Pick> {
    let mut seen: Vec<&str> = vec![me];
    seen.extend(picked.iter().map(|p| p.email.as_str()));
    let mut out: Vec<Pick> = vec![];
    for p in local.iter().chain(server) {
        if seen.contains(&p.email.as_str()) {
            continue;
        }
        seen.push(&p.email);
        out.push(p.clone());
        if out.len() >= max {
            break;
        }
    }
    out
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Recipient {
    pub email: String,
    pub name: Option<String>,
    pub via: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Excluded {
    pub email: String,
    pub name: Option<String>,
    pub reason: String,
}

/// `POST /api/broadcasts/preview`'s answer (shared/schemas.ts BroadcastPreviewResult).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Preview {
    pub count: u32,
    pub max: u32,
    pub over: bool,
    pub recipients: Vec<Recipient>,
    pub excluded: Vec<Excluded>,
    pub excluded_count: HashMap<String, u32>,
}

fn shown_name(name: &Option<String>, email: &str) -> String {
    name.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| email.to_string())
}

/// Why a person is in the list (web model.ts viaLabel): "escolhido por você", "@domain" or the room's name.
pub fn via_label(via: &[String], rooms: &[(String, String)], en: bool) -> String {
    via.iter()
        .filter_map(|v| {
            if v == "manual" {
                Some(say(en, "escolhido por você").to_string())
            } else if let Some(d) = v.strip_prefix("domain:") {
                Some(format!("@{d}"))
            } else {
                v.strip_prefix("room:").map(|id| rooms.iter().find(|(r, _)| r == id).map_or_else(|| say(en, "uma sala").to_string(), |(_, t)| t.clone()))
            }
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Why someone was left out, in words (web model.ts excludedLabel).
pub fn excluded_label(reason: &str, en: bool) -> &'static str {
    match reason {
        "self" => say(en, "você"),
        "bot" => say(en, "bot ou agent"),
        "removed" => say(en, "removido por você"),
        "no_account" => say(en, "sem conta"),
        _ => say(en, "fora do seu alcance"),
    }
}

/// "Excluídos (4): você · 2 fora do seu alcance · 1 removido por você" (web model.ts excludedSummary); "" with nobody.
pub fn excluded_summary(p: &Preview, en: bool) -> String {
    let total: u32 = p.excluded_count.values().sum();
    if total == 0 {
        return String::new();
    }
    let parts: Vec<String> = EXCLUDED
        .iter()
        .filter_map(|r| {
            let n = p.excluded_count.get(*r).copied().unwrap_or(0);
            (n > 0).then(|| if *r == "self" { excluded_label(r, en).to_string() } else { format!("{n} {}", excluded_label(r, en)) })
        })
        .collect();
    format!("{}: {}", sayf(en, "Excluídos ({n})", &[("n", &total.to_string())]), parts.join(" · "))
}

/// "1 pessoa" / "{n} pessoas" and the other count words with a one.
fn count_word(n: u32, one: &'static str, many: &'static str, en: bool) -> String {
    if n == 1 { say(en, one).to_string() } else { sayf(en, many, &[("n", &n.to_string())]) }
}

/// The send's body (shared/schemas.ts BroadcastCreateBody).
pub fn send_body(client_id: &str, title: &str, body: &str, ack: bool, due: Option<&str>, a: &Audience) -> Value {
    json!({
        "client_id": client_id,
        "title": title.trim(),
        "body": body.trim(),
        "mode": if ack { "ack" } else { "done" },
        "due": due,
        "audience": a.body(),
    })
}

/// A field's text cut to `max` characters (the web's `maxlength`).
fn cap(s: &mut String, max: usize) {
    if s.chars().count() > max {
        *s = s.chars().take(max).collect();
    }
}

// ---- the requests ----

#[derive(Clone)]
enum Op {
    Domains { from_room: bool },
    People { q: String },
    Preview { key: String },
    Send { body: Value },
    /// The sent broadcast's tracker thread in your smart Inbox.
    Tracker { id: String },
}

enum Answer {
    Domains(Vec<String>),
    People { q: String, list: Vec<Pick> },
    Preview { key: String, out: Result<Preview, String> },
    Sent(Result<String, String>),
    Tracker(Option<(String, String)>),
}

fn refusal(v: &Value) -> String {
    v["error"].as_str().unwrap_or("").to_string()
}

fn run(pe: &mut crate::person::Person, op: &Op) -> anyhow::Result<Answer> {
    Ok(match op {
        Op::Domains { from_room } => {
            let v = pe.get(if *from_room { "/api/broadcasts/domains?from=room" } else { "/api/broadcasts/domains" })?;
            Answer::Domains(v["domains"].as_array().map(|a| a.iter().filter_map(|d| d.as_str().map(String::from)).collect()).unwrap_or_default())
        }
        Op::People { q } => {
            let v = pe.get(&format!("/api/broadcasts/people?q={}", crate::person::url_encode(q)))?;
            let list = v["people"]
                .as_array()
                .map(|a| a.iter().filter_map(|p| Some(Pick { email: p["email"].as_str()?.to_string(), name: p["name"].as_str().unwrap_or("").to_string() })).collect())
                .unwrap_or_default();
            Answer::People { q: q.clone(), list }
        }
        Op::Preview { key } => {
            let audience: Value = serde_json::from_str(key).unwrap_or_default();
            let (status, v) = pe.api_post_status("/api/broadcasts/preview", json!({ "audience": audience }))?;
            let out = if (200..300).contains(&status) { serde_json::from_value::<Preview>(v).map_err(|_| String::new()) } else { Err(refusal(&v)) };
            Answer::Preview { key: key.clone(), out }
        }
        Op::Send { body } => {
            let (status, v) = pe.api_post_status("/api/broadcasts", body.clone())?;
            Answer::Sent(match v["id"].as_str() {
                Some(id) if (200..300).contains(&status) => Ok(id.to_string()),
                _ => Err(refusal(&v)),
            })
        }
        Op::Tracker { id } => {
            let v = pe.get(&format!("/api/broadcasts/{}", crate::person::url_encode(id)))?;
            let t = &v["broadcast"]["tracker"];
            Answer::Tracker(t["book_id"].as_str().zip(t["thread"].as_str()).map(|(b, th)| (b.to_string(), th.to_string())))
        }
    })
}

/// What a request that never got an answer (the network, a 5xx) means for its op.
fn lost(op: &Op) -> Answer {
    match op {
        Op::Domains { .. } => Answer::Domains(vec![]),
        Op::People { q } => Answer::People { q: q.clone(), list: vec![] },
        Op::Preview { key } => Answer::Preview { key: key.clone(), out: Err(String::new()) },
        Op::Send { .. } => Answer::Sent(Err(String::new())),
        Op::Tracker { .. } => Answer::Tracker(None),
    }
}

#[derive(Clone, Copy, PartialEq, Default)]
enum Step {
    #[default]
    Audience,
    Write,
}

/// The dialog's state: the draft (kept until sent) and what the screen is waiting on.
pub struct Compose {
    pub open: bool,
    /// Whose draft this is (origin + email): another account starts a new one.
    owner: String,
    step: Step,
    audience: Audience,
    title: String,
    body: String,
    ack: bool,
    due: Option<String>,
    client_id: String,
    query: String,
    /// Your company's domains (asked once per opening).
    domains: Vec<String>,
    domains_asked: bool,
    from_room: bool,
    /// The server's people for `found_q`.
    found: Vec<Pick>,
    found_q: String,
    /// The search to ask, and when (250 ms after the last key); the one asked.
    want_q: Option<(String, f64)>,
    asked_q: String,
    preview: Option<Preview>,
    preview_error: String,
    preview_busy: bool,
    /// The audience to resolve, and when (300 ms after the last change); the one asked.
    want_key: String,
    want_at: f64,
    asked_key: String,
    send_at: Option<f64>,
    sending: bool,
    send_error: String,
    due_open: bool,
    month: Option<NaiveDate>,
    focus_field: bool,
    /// DECO_BROADCAST=undo: the countdown, held (screenshots).
    undo_script: bool,
    tx: Sender<Answer>,
    rx: Receiver<Answer>,
}

impl Default for Compose {
    fn default() -> Self {
        let (tx, rx) = channel();
        Compose {
            open: false,
            owner: String::new(),
            step: Step::Audience,
            audience: Audience::default(),
            title: String::new(),
            body: String::new(),
            ack: false,
            due: None,
            client_id: crate::actions::client_id(),
            query: String::new(),
            domains: vec![],
            domains_asked: false,
            from_room: false,
            found: vec![],
            found_q: String::new(),
            want_q: None,
            asked_q: String::new(),
            preview: None,
            preview_error: String::new(),
            preview_busy: false,
            want_key: String::new(),
            want_at: 0.0,
            asked_key: String::new(),
            send_at: None,
            sending: false,
            send_error: String::new(),
            due_open: false,
            month: None,
            focus_field: false,
            undo_script: false,
            tx,
            rx,
        }
    }
}

impl Compose {
    /// A new draft (after a send, or for another account); the channel stays.
    fn reset(&mut self) {
        let (tx, rx) = (self.tx.clone(), std::mem::replace(&mut self.rx, channel().1));
        *self = Compose { tx, rx, open: self.open, owner: self.owner.clone(), ..Compose::default() };
    }

    fn ask(&self, op: Op, ctx: &egui::Context) {
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        let origin = crate::jobs::origin();
        std::thread::spawn(move || {
            let out = crate::person::saved(&origin, |pe| run(pe, &op)).unwrap_or_else(|e| {
                eprintln!("error: broadcast compose: {e:#}");
                lost(&op)
            });
            let _ = tx.send(out);
            ctx.request_repaint();
        });
    }

    fn locked(&self) -> bool {
        self.send_at.is_some() || self.sending
    }

    fn count(&self) -> u32 {
        self.preview.as_ref().map_or(0, |p| p.count)
    }

    fn over(&self) -> bool {
        self.preview.as_ref().is_some_and(|p| p.over)
    }

    fn ready(&self) -> bool {
        !self.title.trim().is_empty() && !self.body.trim().is_empty() && self.count() > 0 && !self.over()
    }
}

/// What the dialog asked of the app this frame.
#[derive(Default)]
struct Out {
    ops: Vec<Op>,
    close: bool,
}

/// A muted line, wrapped.
fn muted(ui: &mut egui::Ui, text: impl Into<String>, p: &Palette) {
    ui.add(egui::Label::new(RichText::new(text.into()).font(crate::ds::meta()).color(p.muted_fg)).wrap());
}

fn error_line(ui: &mut egui::Ui, text: &str, p: &Palette) {
    ui.add(egui::Label::new(RichText::new(text).font(crate::ds::meta()).color(p.destructive)).wrap());
}

/// A chip of the "Para" (web Badge outline lg): a face for a person, the label and its ✕.
fn chip(ui: &mut egui::Ui, key: &str, label: &str, face: Option<&str>, tip: String, locked: bool, p: &Palette) -> (egui::Rect, bool) {
    let mut job = egui::text::LayoutJob::simple_singleline(label.to_string(), crate::ds::meta(), p.foreground);
    job.wrap = egui::text::TextWrapping::truncate_at_width(192.0);
    let g = ui.fonts_mut(|f| f.layout_job(job));
    let lead = if face.is_some() { 20.0 } else { 0.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(8.0 + lead + g.size().x + 4.0 + 16.0 + 4.0, 26.0), Sense::hover());
    ui.painter().rect(rect, radius::XL, p.background, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    if let Some(email) = face {
        crate::avatar::paint(ui.ctx(), ui.painter(), egui::Rect::from_center_size(pos2(rect.left() + 14.0, rect.center().y), Vec2::splat(16.0)), email);
    }
    ui.painter().galley(pos2(rect.left() + 8.0 + lead, rect.center().y - g.size().y / 2.0), g, p.foreground);
    let x = egui::Rect::from_center_size(pos2(rect.right() - 12.0, rect.center().y), Vec2::splat(16.0));
    let r = ui.interact(x, egui::Id::new(("bc_chip_x", key)), if locked { Sense::hover() } else { Sense::click() });
    let r = r.on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(tip);
    if r.hovered() && !locked {
        ui.painter().circle_filled(x.center(), 8.0, p.accent);
    }
    icons::paint(ui.painter(), x, Icon::X, 12.0, if r.hovered() { p.foreground } else { p.muted_fg });
    (rect, r.clicked() && !locked)
}

/// A row of the suggestions (web navRow list, min-h-10): an icon or a face, a line (and a second, muted), a note at
/// the right.
fn pick_row(ui: &mut egui::Ui, key: (&str, &str), icon: Option<Icon>, face: Option<&str>, line: &str, sub: Option<&str>, note: Option<&str>, p: &Palette) -> egui::Response {
    let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
    let resp = ui.interact(row, egui::Id::new(("bc_row", key)), Sense::click()).union(resp).on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.hovered() {
        ui.painter().rect_filled(row, radius::CONTROL, p.accent);
    }
    let mut x = row.left() + 8.0;
    if let Some(i) = icon {
        icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(x + 8.0, row.center().y), Vec2::splat(16.0)), i, 16.0, p.foreground);
        x += 24.0;
    }
    if let Some(email) = face {
        crate::avatar::paint(ui.ctx(), ui.painter(), egui::Rect::from_center_size(pos2(x + 12.0, row.center().y), Vec2::splat(24.0)), email);
        x += 32.0;
    }
    let note_g = note.map(|n| ui.painter().layout_no_wrap(n.to_string(), crate::ds::meta(), p.muted_fg));
    let right = row.right() - 8.0 - note_g.as_ref().map_or(0.0, |g| g.size().x + 8.0);
    let tw = (right - x).max(10.0);
    let lay = |text: &str, font: egui::FontId, color: Color32| {
        let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(tw);
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let g1 = lay(line, crate::ds::body(crate::ds::weight::REGULAR), p.foreground);
    let g2 = sub.map(|s| lay(s, crate::ds::meta(), p.muted_fg));
    let h = g1.size().y + g2.as_ref().map_or(0.0, |g| g.size().y);
    let mut y = row.center().y - h / 2.0;
    let h1 = g1.size().y;
    ui.painter().galley(pos2(x, y), g1, p.foreground);
    y += h1;
    if let Some(g) = g2 {
        ui.painter().galley(pos2(x, y), g, p.muted_fg);
    }
    if let Some(g) = note_g {
        ui.painter().galley(pos2(row.right() - 8.0 - g.size().x, row.center().y - g.size().y / 2.0), g, p.muted_fg);
    }
    resp
}

const MONTHS_PT: [&str; 12] = ["janeiro", "fevereiro", "março", "abril", "maio", "junho", "julho", "agosto", "setembro", "outubro", "novembro", "dezembro"];
const MONTHS_EN: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS_PT: [&str; 7] = ["D", "S", "T", "Q", "Q", "S", "S"];
const DAYS_EN: [&str; 7] = ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"];

fn add_months(d: NaiveDate, n: i32) -> NaiveDate {
    let m = d.year() * 12 + d.month0() as i32 + n;
    NaiveDate::from_ymd_opt(m.div_euclid(12), m.rem_euclid(12) as u32 + 1, 1).unwrap_or(d)
}

/// The due day's calendar (web Calendar, single): a month, ‹ ›, days before today disabled. The picked day, if any.
pub(crate) fn calendar(ui: &mut egui::Ui, month: &mut NaiveDate, first: NaiveDate, selected: Option<NaiveDate>, en: bool, p: &Palette) -> Option<NaiveDate> {
    let mut picked = None;
    Frame::new().fill(p.card).stroke(Stroke::new(1.0, p.border)).corner_radius(CornerRadius::same(radius::CONTROL as u8)).inner_margin(Margin::same(8)).show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
        let cell = 32.0;
        ui.set_width(cell * 7.0 + 12.0);
        ui.horizontal(|ui| {
            let prev = ui.add(Button::new("").leading(Icon::ArrowLeft).variant(Variant::Ghost).size(Size::IconXs).enabled(*month > first.with_day(1).unwrap_or(first)).id(egui::Id::new("bc_cal_prev")));
            let name = if en { MONTHS_EN[month.month0() as usize] } else { MONTHS_PT[month.month0() as usize] };
            let label = if en { format!("{name} {}", month.year()) } else { format!("{name} de {}", month.year()) };
            let w = ui.available_width() - 28.0;
            ui.allocate_ui_with_layout(vec2(w, 24.0), egui::Layout::centered_and_justified(egui::Direction::LeftToRight), |ui| {
                ui.label(RichText::new(label).font(crate::ds::body(crate::ds::weight::MEDIUM)).color(p.foreground));
            });
            let next = ui.add(Button::new("").leading(Icon::ArrowRight).variant(Variant::Ghost).size(Size::IconXs).id(egui::Id::new("bc_cal_next")));
            if prev.clicked() {
                *month = add_months(*month, -1);
            }
            if next.clicked() {
                *month = add_months(*month, 1);
            }
        });
        let names = if en { DAYS_EN } else { DAYS_PT };
        ui.horizontal(|ui| {
            for d in names {
                let (r, _) = ui.allocate_exact_size(vec2(cell, 20.0), Sense::hover());
                ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, d, crate::ds::meta(), p.muted_fg);
            }
        });
        let lead = month.weekday().num_days_from_sunday() as i64;
        let start = *month - chrono::Duration::days(lead);
        for week in 0..6 {
            let row_start = start + chrono::Duration::days(week * 7);
            if week > 0 && row_start.month() != month.month() {
                break;
            }
            ui.horizontal(|ui| {
                for i in 0..7 {
                    let day = row_start + chrono::Duration::days(i);
                    let (r, resp) = ui.allocate_exact_size(Vec2::splat(cell), Sense::click());
                    if day.month() != month.month() {
                        continue;
                    }
                    let ok = day >= first;
                    let on = selected == Some(day);
                    let resp = ui.interact(r, egui::Id::new(("bc_cal_day", day.to_string())), if ok { Sense::click() } else { Sense::hover() }).union(resp);
                    if on {
                        ui.painter().rect_filled(r, radius::CONTROL, p.primary);
                    } else if ok && resp.hovered() {
                        ui.painter().rect_filled(r, radius::CONTROL, p.accent);
                    }
                    let color = if on {
                        p.primary_fg
                    } else if ok {
                        p.foreground
                    } else {
                        theme::mix(p.muted_fg, p.card, 0.5)
                    };
                    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, day.day().to_string(), crate::ds::body(crate::ds::weight::REGULAR), color);
                    if ok && resp.clicked() {
                        picked = Some(day);
                    }
                }
            });
        }
    });
    picked
}

impl App {
    /// Opens "Novo comunicado" (web openBroadcastComposer): `room` (a room's menu) joins the draft as a chip.
    pub(crate) fn open_broadcast(&mut self, room: Option<(String, String)>) {
        let owner = format!("{}|{}", crate::jobs::origin(), self.me);
        let c = &mut self.compose;
        if c.owner != owner {
            c.reset();
            c.owner = owner;
        }
        c.open = true;
        c.focus_field = true;
        if let Some(room) = room {
            c.from_room = true;
            if !c.locked() {
                c.step = Step::Audience;
                if !c.audience.rooms.iter().any(|(id, _)| *id == room.0) {
                    c.audience.rooms.push(room);
                }
            }
        }
    }

    /// The rooms you can name (web model.ts audienceRooms): rooms and group conversations, never a DM, a smart Inbox or
    /// a chat channel.
    fn broadcast_rooms(&self) -> Vec<(String, String)> {
        let ok = |id: &str| !crate::smart_inbox::is_id(id) && !crate::chat_channel::is_id(id) && !crate::live::is_dm_id(id);
        let mut out: Vec<(String, String)> = self.rooms.iter().filter(|r| ok(&r.room_id)).map(|r| (r.room_id.clone(), if r.title.trim().is_empty() { r.room_id.clone() } else { r.title.trim().to_string() })).collect();
        for g in &self.groups {
            if ok(&g.room.room_id) {
                let t = g.room.title.trim();
                out.push((g.room.room_id.clone(), if t.is_empty() { g.names() } else { t.to_string() }));
            }
        }
        out
    }

    /// `DECO_BROADCAST=pick|write|undo`: the dialog with a scripted draft, once (screenshots).
    fn broadcast_scripted(&mut self) {
        static ONCE: std::sync::Once = std::sync::Once::new();
        let Ok(state) = std::env::var("DECO_BROADCAST") else { return };
        if self.rooms.is_empty() {
            return;
        }
        ONCE.call_once(|| {
            let room = self.broadcast_rooms().into_iter().next();
            self.open_broadcast(room);
            let c = &mut self.compose;
            if let Some((email, name)) = self.contacts.iter().find(|(e, _)| *e != self.me) {
                c.audience.people.push(Pick { email: email.clone(), name: name.clone() });
            }
            if state != "pick" {
                c.step = Step::Write;
                c.title = "Ligar o 2FA até sexta".into();
                c.body = "Oi! Ative a verificação em duas etapas na sua conta até sexta. Leva 2 minutos.".into();
                c.due = Some((chrono::Local::now().date_naive() + chrono::Duration::days(2)).to_string());
                c.undo_script = state == "undo";
            }
        });
    }

    /// "Novo comunicado": the dialog, when open; the answers of its requests every frame (a send's tracker opens the
    /// thread after the dialog closed).
    pub(crate) fn broadcast_compose_ui(&mut self, ctx: &egui::Context, p: &Palette) {
        let en = crate::i18n::english();
        self.broadcast_scripted();
        let mut open_at: Option<(String, String)> = None;
        let mut follow: Vec<Op> = vec![];
        while let Ok(a) = self.compose.rx.try_recv() {
            let c = &mut self.compose;
            match a {
                Answer::Domains(d) => c.domains = d,
                Answer::People { q, list } => {
                    if q == c.query.trim() {
                        (c.found, c.found_q) = (list, q);
                    }
                }
                Answer::Preview { key, out } => {
                    if key == c.want_key {
                        c.preview_busy = false;
                        match out {
                            Ok(pv) => (c.preview, c.preview_error) = (Some(pv), String::new()),
                            // the action that failed, never the server's words (those go to the log)
                            Err(e) => {
                                eprintln!("broadcast preview: {e}");
                                (c.preview, c.preview_error) = (None, say(en, "Não deu para carregar a prévia.").into());
                            }
                        }
                    }
                }
                Answer::Sent(Ok(id)) => {
                    c.sending = false;
                    c.reset();
                    c.open = false;
                    follow.push(Op::Tracker { id });
                }
                Answer::Sent(Err(e)) => {
                    c.sending = false;
                    eprintln!("broadcast send: {e}");
                    c.send_error = say(en, "Não deu para enviar o comunicado.").into();
                }
                Answer::Tracker(t) => open_at = t,
            }
        }
        for op in follow {
            self.compose.ask(op, ctx);
        }
        if let Some((book, thread)) = open_at {
            // the tracker thread opens beside the Inbox's list, as the tracking card's rows do (broadcast_track.rs)
            self.smart.beside = (thread != "main").then(|| book.clone());
            self.open_room_at(&book, &thread);
        }
        if !self.compose.open {
            // closing during the 5 s is "Desfazer"
            self.compose.send_at = None;
            self.compose.domains_asked = false;
            self.compose.from_room = false;
            return;
        }
        let now = ctx.input(|i| i.time);
        let rooms = self.broadcast_rooms();
        let me = self.me.clone();
        let contacts: Vec<Pick> = self.contacts.iter().map(|(e, n)| Pick { email: e.clone(), name: n.clone() }).collect();
        let mut out = Out::default();
        let c = &mut self.compose;

        // your company's domains, once per opening (the server's open event, and from where)
        if !c.domains_asked {
            c.domains_asked = true;
            out.ops.push(Op::Domains { from_room: c.from_room });
        }
        // the server's people search: 250 ms after the last key, two letters at least
        let typed = c.query.trim().to_string();
        if typed.chars().count() < 2 {
            (c.want_q, c.found) = (None, vec![]);
            c.asked_q.clear();
        } else if c.want_q.as_ref().is_none_or(|(q, _)| *q != typed) {
            c.want_q = Some((typed.clone(), now + 0.25));
        }
        if let Some((q, at)) = c.want_q.clone()
            && c.asked_q != q
        {
            if now >= at {
                c.asked_q = q.clone();
                out.ops.push(Op::People { q });
            } else {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(at - now));
            }
        }
        // the live list: 300 ms after the last change
        if c.audience.is_empty() {
            (c.preview, c.preview_busy) = (None, false);
            c.preview_error.clear();
            c.want_key.clear();
            c.asked_key.clear();
        } else {
            let key = c.audience.body().to_string();
            if key != c.want_key {
                (c.want_key, c.want_at, c.preview_busy) = (key, now + 0.3, true);
            }
            if c.asked_key != c.want_key {
                if now >= c.want_at {
                    c.asked_key = c.want_key.clone();
                    out.ops.push(Op::Preview { key: c.want_key.clone() });
                } else {
                    ctx.request_repaint_after(std::time::Duration::from_secs_f64(c.want_at - now));
                }
            }
        }
        // the 5 s of "Desfazer", then the one request
        if let Some(at) = c.send_at {
            if now >= at {
                c.send_at = None;
                c.sending = true;
                out.ops.push(Op::Send { body: send_body(&c.client_id, &c.title, &c.body, c.ack, c.due.as_deref(), &c.audience) });
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(250));
            }
        }
        if std::mem::take(&mut c.undo_script) && c.send_at.is_none() && !c.sending {
            c.send_at = Some(now + 3600.0);
        }

        let count = c.count();
        let description = match c.step {
            Step::Audience => say(en, "Cada pessoa recebe uma thread na DM com você e marca quando fizer.").to_string(),
            Step::Write => count_word(count, "Para 1 pessoa", "Para {n} pessoas", en),
        };
        let mut hits: Vec<(String, egui::Rect)> = vec![];
        let modal = Dialog::new("broadcast_compose").title(say(en, "Novo comunicado")).description(description).close_label(say(en, "Fechar")).width(WIDTH).show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            match c.step {
                Step::Audience => audience_step(ui, c, &rooms, &contacts, &me, en, &mut out, &mut hits, p),
                Step::Write => write_step(ui, c, now, en, &mut hits, p),
            }
        });
        hits.push(("broadcast_compose".into(), modal.rect));
        for (k, r) in hits {
            self.hits.insert(k, r);
        }
        let c = &mut self.compose;
        if modal.close || out.close {
            c.open = false;
            c.send_at = None;
            c.due_open = false;
        }
        for op in out.ops {
            c.ask(op, ctx);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn audience_step(ui: &mut egui::Ui, c: &mut Compose, rooms: &[(String, String)], contacts: &[Pick], me: &str, en: bool, out: &mut Out, hits: &mut Vec<(String, egui::Rect)>, p: &Palette) {
    let locked = c.locked();
    input::label(ui, say(en, "Para"));
    if !c.audience.is_empty() {
        let mut drop: Option<(u8, usize)> = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            for (i, d) in c.audience.domains.iter().enumerate() {
                let (r, x) = chip(ui, &format!("d:{d}"), &sayf(en, "Todos de @{domain}", &[("domain", d)]), None, sayf(en, "Tirar {name}", &[("name", &format!("@{d}"))]), locked, p);
                hits.push(("broadcast_chip".into(), r));
                if x {
                    drop = Some((0, i));
                }
            }
            for (i, (id, title)) in c.audience.rooms.iter().enumerate() {
                let (r, x) = chip(ui, &format!("r:{id}"), &sayf(en, "Sala: {room}", &[("room", title)]), None, sayf(en, "Tirar {name}", &[("name", title)]), locked, p);
                hits.push(("broadcast_chip".into(), r));
                if x {
                    drop = Some((1, i));
                }
            }
            for (i, person) in c.audience.people.iter().enumerate() {
                let (r, x) = chip(ui, &format!("p:{}", person.email), person.label(), Some(&person.email), sayf(en, "Tirar {name}", &[("name", person.label())]), locked, p);
                hits.push(("broadcast_chip".into(), r));
                if x {
                    drop = Some((2, i));
                }
            }
        });
        match drop {
            Some((0, i)) => _ = c.audience.domains.remove(i),
            Some((1, i)) => _ = c.audience.rooms.remove(i),
            Some((_, i)) => _ = c.audience.people.remove(i),
            None => {}
        }
        ui.add_space(8.0);
    }
    let was_empty = c.query.is_empty();
    let field = Input::new(&mut c.query).hint(say(en, "Buscar pessoas, salas ou @domínio")).id(egui::Id::new("broadcast_to")).show(ui).response.response;
    hits.push(("broadcast_to".into(), field.rect));
    if std::mem::take(&mut c.focus_field) {
        field.request_focus();
    }
    let backspace = field.has_focus() && was_empty && ui.input(|i| i.key_pressed(egui::Key::Backspace));
    if backspace && !locked {
        c.audience.people.pop();
    }
    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    let typed = c.query.trim().to_string();
    let local: Vec<Pick> = if typed.is_empty() { vec![] } else { contacts.iter().filter(|p| matches(&format!("{} {}", p.name, p.email), &typed)).cloned().collect() };
    let server: &[Pick] = if c.found_q == typed { &c.found } else { &[] };
    let people = if typed.is_empty() { vec![] } else { merge_people(&local, server, &c.audience.people, me, 8) };
    let room_hits: Vec<(String, String)> = rooms
        .iter()
        .filter(|(id, title)| !c.audience.rooms.iter().any(|(r, _)| r == id) && (typed.is_empty() || matches(title, &typed)))
        .take(if typed.is_empty() { 3 } else { 4 })
        .cloned()
        .collect();
    let domain_hits: Vec<String> = c.domains.iter().filter(|d| !c.audience.domains.contains(d) && (typed.is_empty() || matches(&format!("@{d}"), &typed))).cloned().collect();
    let mut add_person: Option<Pick> = None;
    let mut add_room: Option<(String, String)> = None;
    let mut add_domain: Option<String> = None;
    if enter && !locked {
        if let Some(p) = people.first() {
            add_person = Some(p.clone());
        } else if !typed.is_empty() && let Some(r) = room_hits.first() {
            add_room = Some(r.clone());
        } else if !typed.is_empty() && let Some(d) = domain_hits.first() {
            add_domain = Some(d.clone());
        }
    }
    if !domain_hits.is_empty() || !room_hits.is_empty() || !people.is_empty() || !typed.is_empty() {
        ui.add_space(4.0);
        egui::ScrollArea::vertical().id_salt("bc_suggest").max_height(224.0).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for d in &domain_hits {
                let r = pick_row(ui, ("d", d), Some(Icon::Globe), None, &sayf(en, "Todos de @{domain}", &[("domain", d)]), None, Some(say(en, "sua empresa")), p);
                hits.push(("broadcast_add_domain".into(), r.rect));
                if r.clicked() && !locked {
                    add_domain = Some(d.clone());
                }
            }
            for (id, title) in &room_hits {
                let r = pick_row(ui, ("r", id), Some(Icon::Hash), None, &sayf(en, "Sala: {room}", &[("room", title)]), None, Some(say(en, "membros")), p);
                hits.push(("broadcast_add_room".into(), r.rect));
                if r.clicked() && !locked {
                    add_room = Some((id.clone(), title.clone()));
                }
            }
            for person in &people {
                let r = pick_row(ui, ("p", &person.email), None, Some(&person.email), person.label(), Some(&person.email), None, p);
                hits.push(("broadcast_add_person".into(), r.rect));
                if r.clicked() && !locked {
                    add_person = Some(person.clone());
                }
            }
            if !typed.is_empty() && people.is_empty() && room_hits.is_empty() && domain_hits.is_empty() {
                Frame::new().inner_margin(Margin::symmetric(8, 4)).show(ui, |ui| {
                    muted(ui, if typed.chars().count() < 2 { say(en, "Digite mais uma letra") } else { say(en, "Ninguém que você pode chamar na DM com esse nome") }, p);
                });
            }
        });
    }
    // a pick clears the search and gives the field its focus back (web addPerson / addRoom / addDomain)
    let added = add_person.is_some() || add_room.is_some() || add_domain.is_some();
    if let Some(person) = add_person {
        c.audience.exclude.retain(|e| *e != person.email);
        c.audience.people.push(person);
    }
    if let Some(r) = add_room {
        c.audience.rooms.push(r);
    }
    if let Some(d) = add_domain {
        c.audience.domains.push(d);
    }
    if added {
        c.query.clear();
        c.focus_field = true;
    }

    // Quem recebe: the server's list
    ui.add_space(12.0);
    let top = ui.cursor().top();
    ui.painter().hline(ui.max_rect().x_range(), top, Stroke::new(1.0, p.border));
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        let head = if c.audience.is_empty() {
            say(en, "Ninguém escolhido ainda").to_string()
        } else if let Some(pv) = &c.preview {
            count_word(pv.count, "1 pessoa", "{n} pessoas", en)
        } else {
            String::new()
        };
        ui.label(RichText::new(head).font(crate::ds::body(crate::ds::weight::MEDIUM)).color(p.foreground));
        if c.preview_busy {
            ui.add(crate::ds::spinner::Spinner::new().size(14.0).color(p.muted_fg));
        }
    });
    ui.add_space(8.0);
    muted(ui, sayf(en, "No máximo {max} pessoas por comunicado e {day} comunicados por dia. Só quem você já pode chamar na DM.", &[("max", &MAX_PEOPLE.to_string()), ("day", &DAY_MAX.to_string())]), p);
    if !c.preview_error.is_empty() {
        ui.add_space(8.0);
        error_line(ui, &c.preview_error, p);
    }
    let count = c.count();
    if c.over() {
        ui.add_space(8.0);
        error_line(ui, &sayf(en, "São {n} pessoas: o máximo é {max}. Tire uma regra ou algumas pessoas.", &[("n", &count.to_string()), ("max", &MAX_PEOPLE.to_string())]), p);
    }
    let mut exclude: Option<String> = None;
    let mut restore: Option<String> = None;
    if let Some(pv) = &c.preview {
        let all_rooms: Vec<(String, String)> = rooms.iter().chain(c.audience.rooms.iter()).cloned().collect();
        if !pv.recipients.is_empty() {
            ui.add_space(8.0);
            egui::ScrollArea::vertical().id_salt("bc_recipients").max_height(256.0).auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for r in &pv.recipients {
                    let name = shown_name(&r.name, &r.email);
                    let w = ui.available_width();
                    let (row, _) = ui.allocate_exact_size(vec2(w, 40.0), Sense::hover());
                    crate::avatar::paint(ui.ctx(), ui.painter(), egui::Rect::from_center_size(pos2(row.left() + 20.0, row.center().y), Vec2::splat(24.0)), &r.email);
                    let x = row.left() + 40.0;
                    let tw = (row.right() - x - 40.0).max(10.0);
                    let lay = |text: String, font: egui::FontId, color: Color32| {
                        let mut job = egui::text::LayoutJob::simple_singleline(text, font, color);
                        job.wrap = egui::text::TextWrapping::truncate_at_width(tw);
                        ui.fonts_mut(|f| f.layout_job(job))
                    };
                    let g1 = lay(name.clone(), crate::ds::body(crate::ds::weight::REGULAR), p.foreground);
                    let g2 = lay(via_label(&r.via, &all_rooms, en), crate::ds::meta(), p.muted_fg);
                    let y = row.center().y - (g1.size().y + g2.size().y) / 2.0;
                    let h1 = g1.size().y;
                    ui.painter().galley(pos2(x, y), g1, p.foreground);
                    ui.painter().galley(pos2(x, y + h1), g2, p.muted_fg);
                    let slot = egui::Rect::from_center_size(pos2(row.right() - 16.0, row.center().y), Vec2::splat(24.0));
                    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(slot).layout(egui::Layout::right_to_left(egui::Align::Center)));
                    let b = child
                        .add(Button::new("").variant(Variant::Ghost).size(Size::IconXs).leading(Icon::UserMinus).enabled(!locked).id(egui::Id::new(("bc_exclude", &r.email))))
                        .on_hover_text(sayf(en, "Tirar {name} da lista", &[("name", &name)]));
                    hits.push(("broadcast_exclude".into(), b.rect));
                    if b.clicked() {
                        exclude = Some(r.email.clone());
                    }
                }
                if pv.count as usize > pv.recipients.len() {
                    Frame::new().inner_margin(Margin::symmetric(8, 4)).show(ui, |ui| {
                        muted(ui, sayf(en, "e mais {n}", &[("n", &(pv.count as usize - pv.recipients.len()).to_string())]), p);
                    });
                }
            });
        }
        let summary = excluded_summary(pv, en);
        if !summary.is_empty() {
            ui.add_space(8.0);
            let r = Frame::new().fill(theme::mix(p.card, p.muted, 0.5)).corner_radius(CornerRadius::same(radius::CONTROL as u8)).inner_margin(Margin::symmetric(8, 6)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 4.0;
                muted(ui, summary, p);
                for x in pv.excluded.iter().filter(|x| x.reason != "self") {
                    ui.horizontal(|ui| {
                        let line = format!("{} · {}", shown_name(&x.name, &x.email), excluded_label(&x.reason, en));
                        let w = ui.available_width() - if x.reason == "removed" { 90.0 } else { 0.0 };
                        let mut job = egui::text::LayoutJob::simple_singleline(line, crate::ds::meta(), p.muted_fg);
                        job.wrap = egui::text::TextWrapping::truncate_at_width(w.max(10.0));
                        let g = ui.fonts_mut(|f| f.layout_job(job));
                        let (r, _) = ui.allocate_exact_size(vec2(w.max(10.0), 24.0), Sense::hover());
                        ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, p.muted_fg);
                        if x.reason == "removed" {
                            let b = ui.add(Button::new(say(en, "Desfazer")).variant(Variant::Ghost).size(Size::Xs).enabled(!locked).id(egui::Id::new(("bc_restore", &x.email))));
                            hits.push(("broadcast_restore".into(), b.rect));
                            if b.clicked() {
                                restore = Some(x.email.clone());
                            }
                        }
                    });
                }
            });
            hits.push(("broadcast_excluded".into(), r.response.rect));
        }
    }
    if let Some(e) = exclude
        && !c.audience.exclude.contains(&e)
    {
        c.audience.exclude.push(e);
    }
    if let Some(e) = restore {
        c.audience.exclude.retain(|x| *x != e);
    }

    ui.add_space(12.0);
    let top = ui.cursor().top();
    ui.painter().hline(ui.max_rect().x_range(), top, Stroke::new(1.0, p.border));
    ui.add_space(12.0);
    let can = c.preview.is_some() && count > 0 && !c.over() && !c.preview_busy;
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let next = ui.add(Button::new(say(en, "Escrever")).trailing(Icon::ArrowRight).enabled(can).id(egui::Id::new("bc_next")));
        hits.push(("broadcast_next".into(), next.rect));
        let cancel = ui.add(Button::new(say(en, "Cancelar")).variant(Variant::Ghost).id(egui::Id::new("bc_cancel")));
        if cancel.clicked() {
            out.close = true;
        }
        if next.clicked() && can {
            c.step = Step::Write;
        }
    });
}

fn write_step(ui: &mut egui::Ui, c: &mut Compose, now: f64, en: bool, hits: &mut Vec<(String, egui::Rect)>, p: &Palette) {
    let locked = c.locked();
    let count = c.count();
    input::label(ui, say(en, "Título"));
    ui.add_enabled_ui(!locked, |ui| {
        let r = Input::new(&mut c.title).hint(say(en, "Ex.: Ligar o 2FA até sexta")).id(egui::Id::new("broadcast_title")).show(ui).response.response;
        hits.push(("broadcast_title".into(), r.rect));
        if std::mem::take(&mut c.focus_field) && c.title.is_empty() {
            r.request_focus();
        }
    });
    cap(&mut c.title, TITLE_MAX);
    ui.add_space(12.0);
    input::label(ui, say(en, "Mensagem"));
    ui.add_enabled_ui(!locked, |ui| {
        let r = Input::area(&mut c.body).rows(5).hint(say(en, "O que cada pessoa precisa saber ou fazer")).id(egui::Id::new("broadcast_body")).show(ui).response.response;
        hits.push(("broadcast_body".into(), r.rect));
    });
    cap(&mut c.body, BODY_MAX);
    ui.add_space(12.0);
    let today = chrono::Local::now().date_naive();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        // Feito / Ciente (web ToggleGroup segmented: a muted track, the picked one raised)
        Frame::new().fill(p.muted).corner_radius(CornerRadius::same(radius::CONTROL as u8)).inner_margin(Margin::same(2)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal(|ui| {
                for (ack, label) in [(false, "Feito"), (true, "Ciente")] {
                    let b = ui.add(Button::new(say(en, label)).variant(if c.ack == ack { Variant::Outline } else { Variant::Ghost }).size(Size::Xs).enabled(!locked).id(egui::Id::new(("bc_mode", ack))));
                    hits.push((format!("broadcast_mode_{}", if ack { "ack" } else { "done" }), b.rect));
                    if b.clicked() {
                        c.ack = ack;
                    }
                }
            });
        });
        ui.add_space(8.0);
        let due_label = c.due.as_deref().map_or_else(|| say(en, "Prazo (opcional)").to_string(), |d| sayf(en, "prazo {date}", &[("date", &crate::broadcast_track::due_label(d, en))]));
        let b = ui.add(Button::new(due_label).variant(Variant::Outline).size(Size::Sm).leading(Icon::Clock).enabled(!locked).id(egui::Id::new("bc_due")));
        hits.push(("broadcast_due".into(), b.rect));
        if b.clicked() {
            c.due_open = !c.due_open;
            c.month = Some(c.due.as_deref().and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()).unwrap_or(today).with_day(1).unwrap_or(today));
        }
        if c.due.is_some() {
            let x = ui.add(Button::new("").variant(Variant::Ghost).size(Size::IconXs).leading(Icon::X).enabled(!locked).id(egui::Id::new("bc_due_x"))).on_hover_text(say(en, "Tirar o prazo"));
            if x.clicked() {
                c.due = None;
            }
        }
    });
    if c.due_open && !locked {
        ui.add_space(8.0);
        let mut month = c.month.unwrap_or(today);
        let selected = c.due.as_deref().and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok());
        if let Some(day) = calendar(ui, &mut month, today, selected, en, p) {
            c.due = Some(day.to_string());
            c.due_open = false;
        }
        c.month = Some(month);
    }
    ui.add_space(12.0);
    let hint = format!(
        "{} {}",
        if c.ack { say(en, "Cada pessoa confirma com Ciente que leu.") } else { say(en, "Cada pessoa marca Feito quando terminar.") },
        say(en, "Cada uma recebe na DM com você e é avisada uma vez. As respostas ficam só entre vocês dois.")
    );
    muted(ui, hint, p);
    if !c.send_error.is_empty() {
        ui.add_space(8.0);
        error_line(ui, &c.send_error, p);
    }
    ui.add_space(12.0);
    let top = ui.cursor().top();
    ui.painter().hline(ui.max_rect().x_range(), top, Stroke::new(1.0, p.border));
    ui.add_space(12.0);
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if let Some(at) = c.send_at {
            let undo = ui.add(Button::new(say(en, "Desfazer")).variant(Variant::Outline).id(egui::Id::new("bc_undo")));
            hits.push(("broadcast_undo".into(), undo.rect));
            if undo.clicked() {
                c.send_at = None;
            }
            let left = ((at - now).ceil() as i64).clamp(1, UNDO_SECS as i64);
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.label(RichText::new(sayf(en, "Enviando para {n} pessoas em {s} s", &[("n", &count.to_string()), ("s", &left.to_string())])).font(crate::ds::body(crate::ds::weight::REGULAR)).color(p.foreground));
            });
        } else {
            let label = count_word(count, "Enviar para 1 pessoa", "Enviar para {n} pessoas", en);
            let ready = c.ready();
            let send = ui.add(Button::new(label).enabled(ready && !c.sending).id(egui::Id::new("bc_send")));
            hits.push(("broadcast_send".into(), send.rect));
            if c.sending {
                ui.add(crate::ds::spinner::Spinner::new().size(14.0).color(p.muted_fg));
            }
            let back = ui.add(Button::new(say(en, "Voltar")).variant(Variant::Ghost).leading(Icon::ArrowLeft).enabled(!c.sending).id(egui::Id::new("bc_back")));
            if back.clicked() {
                c.step = Step::Audience;
                c.due_open = false;
            }
            if send.clicked() && ready && !c.sending {
                c.send_error.clear();
                c.due_open = false;
                c.send_at = Some(now + UNDO_SECS);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(e: &str, n: &str) -> Pick {
        Pick { email: e.into(), name: n.into() }
    }

    #[test]
    fn merges_people_once_without_picked_or_me() {
        let local = [pick("a@x.com", "Ana"), pick("me@x.com", "Me")];
        let server = [pick("a@x.com", "Ana"), pick("b@x.com", "Bia"), pick("c@x.com", "Caio")];
        let got = merge_people(&local, &server, &[pick("c@x.com", "Caio")], "me@x.com", 8);
        assert_eq!(got, vec![pick("a@x.com", "Ana"), pick("b@x.com", "Bia")]);
    }

    #[test]
    fn labels_via_and_excluded() {
        let rooms = vec![("r1".to_string(), "Time".to_string())];
        assert_eq!(via_label(&["manual".into(), "domain:deco.cx".into(), "room:r1".into(), "room:zz".into()], &rooms, false), "escolhido por você · @deco.cx · Time · uma sala");
        let mut p = Preview::default();
        p.excluded_count.insert("self".into(), 1);
        p.excluded_count.insert("out_of_reach".into(), 2);
        p.excluded_count.insert("removed".into(), 1);
        assert_eq!(excluded_summary(&p, false), "Excluídos (4): você · 1 removido por você · 2 fora do seu alcance");
        assert_eq!(excluded_summary(&Preview::default(), false), "");
    }

    #[test]
    fn body_and_matches() {
        let a = Audience { people: vec![pick("a@x.com", "Ana")], domains: vec!["x.com".into()], rooms: vec![("r1".into(), "Time".into())], exclude: vec!["b@x.com".into()] };
        let b = send_body("abcdef1234567890", " Oi ", "Texto ", true, Some("2026-12-19"), &a);
        assert_eq!(b["mode"], "ack");
        assert_eq!(b["title"], "Oi");
        assert_eq!(b["audience"]["rooms"][0], "r1");
        assert!(matches("Sala: Operações", "opera"));
        assert!(!matches("Ana", "bia"));
        let mut s = "é".repeat(5);
        cap(&mut s, 3);
        assert_eq!(s.chars().count(), 3);
    }
}
