//! Decisões (inside the Doc pane, from the doc bar's ⋯) and the right pane's Lembretes, as the web's
//! (web/features/decisions/DecisionsPanel.svelte and model.ts, reminders/RemindersPanel.svelte and session.ts), from
//! the room state's `decisions` and `reminders`. Writes go as the person: `decision.del`, `reminder.enable`,
//! `reminder.delete` by `room.command`; a new or edited reminder is the room file `reminders/<name>.md` (uploaded as
//! the web does), which the server reads its schedule from. Nothing is drawn as done before the room says so: a write
//! waits ("Aguardando confirmação…") until the room's own list shows it, 10 s at most (`Writes`).
//! (The web has no separate board any more: a thread's tasks and status are the board, written elsewhere.)

use crate::App;
use crate::dayline;
use crate::ds::button::{Button, Size, Variant};
use crate::ds::dialog::{self, Dialog};
use crate::ds::{self, elevation, radius, weight};
use crate::i18n::{english, tr, trf};
use crate::icons::{self, Icon};
use crate::jobs::{self, Job};
use crate::md::semibold;
use crate::panels::{field, pane_header};
use crate::person;
use crate::theme::Palette;
use chrono::{DateTime, Datelike, Local, NaiveDate};
use egui::text::{LayoutJob, TextFormat};
use egui::{Align2, Color32, FontId, Frame, Galley, Key, Margin, Rect, RichText, Sense, Shape, Vec2, pos2, vec2};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// REMINDER_ / DECISION_CONFIRMATION_TIMEOUT: how long the room's own list may take after the server said yes.
const CONFIRM: Duration = Duration::from_secs(10);
const UNCONFIRMED: &str = "Ainda não recebi a confirmação. Confira antes de tentar de novo.";
/// A reminder's name in the form (`maxlength`).
const NAME_MAX: usize = 60;

/// What a write asked for, as the room's list will show it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Want {
    Gone,
    On(bool),
}

#[derive(Debug)]
struct Wait {
    seq: u64,
    want: Want,
    /// When the server said yes.
    ack: Option<Instant>,
}

/// The rows with a write on its way, and what went wrong with the last one of each.
#[derive(Default)]
struct Writes {
    waits: HashMap<String, Wait>,
    issues: HashMap<String, String>,
}

impl Writes {
    /// False: this row has a write on its way already.
    fn start(&mut self, id: &str, want: Want, seq: u64) -> bool {
        if self.waits.contains_key(id) {
            return false;
        }
        self.issues.remove(id);
        self.waits.insert(id.into(), Wait { seq, want, ack: None });
        true
    }

    /// The server's answer to write `seq` (an answer to an older one changes nothing). True = it said yes.
    fn answered(&mut self, id: &str, seq: u64, error: Option<&str>, now: Instant) -> bool {
        let Some(w) = self.waits.get_mut(id).filter(|w| w.seq == seq) else { return false };
        match error {
            None => w.ack = Some(now),
            Some(e) => {
                self.waits.remove(id);
                self.issues.insert(id.into(), e.into());
            }
        }
        error.is_none()
    }

    /// The room's list, every frame: `row` is None for a row it no longer has, else whether it is on.
    fn sync(&mut self, row: impl Fn(&str) -> Option<bool>, now: Instant) {
        let issues = &mut self.issues;
        self.waits.retain(|id, w| {
            let done = match w.want {
                Want::Gone => row(id).is_none(),
                Want::On(v) => w.ack.is_some() && row(id) == Some(v),
            };
            let late = !done && w.ack.is_some_and(|at| now.duration_since(at) >= CONFIRM);
            if late {
                issues.insert(id.clone(), tr(UNCONFIRMED).into());
            }
            !done && !late
        });
        self.issues.retain(|id, _| row(id).is_some());
    }

    fn pending(&self, id: &str) -> bool {
        self.waits.contains_key(id)
    }
}

/// The reminder being written.
#[derive(Clone, Debug, Default, PartialEq)]
struct Draft {
    name: String,
    text: String,
    /// The file exists: its name stays.
    fixed: bool,
}

#[derive(Default)]
pub struct Board {
    /// The room all of this is about (`enter`).
    room: String,
    /// Every write and every opened form has its number: a late answer never lands on another one.
    seq: u64,
    decisions: Writes,
    rems: Writes,
    /// The decision whose delete is being confirmed, and the one deleted (the bench's verdict).
    confirm: Option<i64>,
    deleted: Option<i64>,
    draft: Option<Draft>,
    form: u64,
    /// The upload this room's form waits for.
    saving: Option<u64>,
    /// (room, name) of every upload on its way: the same file is never written twice at once.
    uploads: HashSet<(String, String)>,
    issue: Option<String>,
    focus_text: bool,
    /// Reminders whose text is unfolded, and the one whose delete is being confirmed.
    opened: Vec<String>,
    confirm_rem: Option<String>,
    /// The last reminder saved (the bench's verdict).
    saved: Option<String>,
}

impl Board {
    /// Another room: its own form, questions and waits (the web's sessions are one room's).
    fn enter(&mut self, room: &str) {
        if self.room != room {
            *self = Board { room: room.into(), seq: self.seq, uploads: std::mem::take(&mut self.uploads), ..Default::default() };
        }
    }

    fn next(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    fn open_form(&mut self, draft: Draft) {
        self.form = self.next();
        (self.draft, self.issue, self.focus_text) = (Some(draft), None, true);
    }

    fn close_form(&mut self) {
        self.form = self.next();
        (self.draft, self.issue) = (None, None);
    }

    /// "Salvar": the file to upload (its name, its text, the upload's number), or None when there is nothing to send.
    fn submit(&mut self) -> Option<(String, String, u64)> {
        let d = self.draft.as_ref()?;
        let name = file_name(&d.name);
        if self.saving.is_some() || name.is_empty() || d.text.trim().is_empty() {
            return None;
        }
        let text = d.text.clone();
        if !self.uploads.insert((self.room.clone(), name.clone())) {
            self.issue = Some(tr("Um envio deste lembrete ainda está em andamento. Aguarde antes de salvar novamente.").into());
            return None;
        }
        let up = self.next();
        (self.saving, self.issue) = (Some(up), None);
        Some((name, text, up))
    }

    /// The upload's answer: `{room, name, text, up, form, error | reminder}`. It closes the form it came from when the
    /// server read the schedule and nothing was typed meanwhile; else the form stays, with the reason.
    fn uploaded(&mut self, a: &Value) {
        let name = a["name"].as_str().unwrap_or("");
        self.uploads.remove(&(a["room"].as_str().unwrap_or("").to_string(), name.to_string()));
        if self.saving.is_none() || self.saving != a["up"].as_u64() {
            return; // another room's, or asked before this room was left
        }
        self.saving = None;
        if a["form"].as_u64() != Some(self.form) {
            return;
        }
        let Some(d) = self.draft.as_mut() else { return };
        if let Some(e) = a["error"].as_str() {
            self.issue = Some(e.into());
            return;
        }
        let read = &a["reminder"];
        if !read.is_object() {
            self.issue = Some(tr("Não recebi a confirmação do agendamento. Confira antes de tentar de novo.").into());
            return;
        }
        // the file is there: its name is fixed, what was typed meanwhile stays
        let same = file_name(&d.name) == name;
        if same {
            (d.name, d.fixed) = (name.into(), true);
        }
        if read["ok"] != true {
            self.issue = Some(read["error"].as_str().filter(|e| !e.is_empty()).unwrap_or("failed").into());
            return;
        }
        self.saved = Some(name.into());
        if same && d.text == a["text"].as_str().unwrap_or("") {
            self.draft = None;
        }
    }
}

/// A failed write in the web's words (`issueText`): no connection, no answer in time, else what the server said.
fn issue_text(e: &anyhow::Error) -> String {
    let net = e.chain().find_map(|c| c.downcast_ref::<reqwest::Error>());
    match person::rpc_error(e).map(|r| r.message.as_str()) {
        Some("offline" | "disconnected") => tr("sem conexão").into(),
        Some("timeout" | "unconfirmed") => tr(UNCONFIRMED).into(),
        Some(said) => said.into(),
        None if net.is_some_and(|n| n.is_timeout()) => tr(UNCONFIRMED).into(),
        None if net.is_some_and(|n| n.is_connect() || n.is_request()) => tr("sem conexão").into(),
        None if person::is_expired(e) => person::Expired.to_string(),
        None => format!("{}", e.root_cause()),
    }
}

fn decisions(app: &App) -> Vec<Value> {
    app.room
        .as_ref()
        .and_then(|r| r.live.as_ref())
        .map(|l| l.decisions.clone())
        .unwrap_or_default()
}

fn reminders(app: &App) -> Vec<Value> {
    app.room
        .as_ref()
        .and_then(|r| r.live.as_ref())
        .map(|l| l.reminders.clone())
        .unwrap_or_default()
}

/// The web's reminderFileName: no `.md`, no slashes.
pub fn file_name(name: &str) -> String {
    let n = name.trim();
    let n = n.strip_suffix(".md").or(n.strip_suffix(".MD")).unwrap_or(n);
    n.replace(['/', '\\'], "-")
}

pub(crate) fn empty(ui: &mut egui::Ui, title: &str, text: &str, p: &Palette) {
    ui.add_space(24.0);
    ui.vertical_centered(|ui| {
        ui.label(
            RichText::new(title)
                .font(semibold(15.0))
                .color(p.foreground),
        );
        ui.add_space(4.0);
        ui.label(RichText::new(text).size(13.0).color(p.muted_fg));
    });
    ui.add_space(12.0);
}

fn name_of(app: &App, email: &str) -> String {
    app.room.as_ref().and_then(|r| r.live.as_ref()).map_or_else(
        || email.split('@').next().unwrap_or(email).to_string(),
        |l| l.name(email),
    )
}

fn local(ms: &Value) -> Option<DateTime<Local>> {
    DateTime::from_timestamp_millis(ms.as_f64()? as i64).map(|t| t.with_timezone(&Local))
}

/// A reminder's next run (`toLocaleString`, weekday short): "sex., 18 de dez., 08:05", "Fri, Dec 18, 08:05 AM".
fn next_run(t: DateTime<Local>, en: bool) -> String {
    format!("{}, {}", dayline::short_label(t.date_naive(), en), t.format(if en { "%I:%M %p" } else { "%H:%M" }))
}

/// The line under a reminder's name: its schedule, its next run while it is on, its owner. One the server could not
/// read has only its owner.
fn rem_meta(r: &Value, owner: &str, en: bool) -> String {
    let by = trf("de {who}", &[("who", owner)]);
    let set = |k: &str| r[k].as_str().filter(|s| !s.is_empty());
    if set("error").is_some() {
        return by;
    }
    let next = local(&r["next_at"]).filter(|_| r["enabled"] == true);
    let next = next.map(|t| format!(" · {}", trf("próximo {when}", &[("when", &next_run(t, en))]))).unwrap_or_default();
    format!("{}{next} · {by}", set("every").or(set("cron")).unwrap_or(""))
}

/// The timeline's date line: "Hoje", "Ontem", the weekday and day this year, else the date with its year.
fn day_label(d: NaiveDate, today: NaiveDate, en: bool) -> String {
    match (today - d).num_days() {
        0 => tr("Hoje").into(),
        1 => tr("Ontem").into(),
        _ if d.year() == today.year() => dayline::short_label(d, en),
        _ => dayline::year_label(d, en),
    }
}

/// The log newest first, by local day (model.ts `decisionDays`).
fn decision_days(list: &[Value]) -> Vec<(NaiveDate, Vec<(&Value, DateTime<Local>)>)> {
    let mut days: Vec<(NaiveDate, Vec<_>)> = vec![];
    for d in list.iter().rev() {
        let Some(at) = local(&d["ts"]) else { continue };
        match days.last_mut() {
            Some((day, items)) if *day == at.date_naive() => items.push((d, at)),
            _ => days.push((at.date_naive(), vec![(d, at)])),
        }
    }
    days
}

/// Text laid out at a line height, wrapped at `w`.
fn lines(ui: &egui::Ui, s: &str, font: FontId, line: f32, color: Color32, w: f32) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(s.to_string(), TextFormat { font_id: font, color, line_height: Some(line), ..Default::default() });
    job.wrap.max_width = w.max(1.0);
    ui.painter().layout_job(job)
}

/// Paints `g` with its box's corner at `at`, as a browser places it.
fn put(ui: &egui::Ui, at: egui::Pos2, g: Arc<Galley>) {
    let at = at + vec2(0.0, ds::half_leading(&g));
    ui.painter().galley(at, g, Color32::PLACEHOLDER);
}

/// A paragraph over the width left.
fn para(ui: &mut egui::Ui, s: &str, font: FontId, line: f32, color: Color32, w: f32) -> Rect {
    let g = lines(ui, s, font, line, color, w);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y), Sense::hover());
    put(ui, r.min, g);
    r
}

/// Draws `w` at `r` without moving what comes next in `ui` (`Ui::put` puts the cursor under the widget).
fn over(ui: &mut egui::Ui, r: Rect, w: impl egui::Widget) -> egui::Response {
    ui.new_child(egui::UiBuilder::new().max_rect(r)).put(r, w)
}

/// The web's Card: `card` with `shadow-edge`, radius 16.
fn card<R>(ui: &mut egui::Ui, pad: i8, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
    let bg = ui.painter().add(Shape::Noop);
    let r = Frame::new().inner_margin(Margin::same(pad)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        add(ui)
    });
    let c = ds::colors(ui.ctx());
    let edge = elevation::edge(ds::is_dark(ui.ctx()), c);
    ui.painter().set(bg, Shape::Vec(elevation::surface(r.response.rect, radius::SURFACE, c.card, None, &edge)));
    r
}

/// What was answered to a question on screen.
#[derive(Default, Clone, Copy)]
pub(crate) struct Answer {
    pub yes: bool,
    pub no: bool,
}

/// The web's ConfirmDialog: the question, what it is about, Cancelar and the action. `busy` = the action was asked
/// for and its answer is awaited; `error` = why it did not happen.
#[allow(clippy::too_many_arguments)]
pub(crate) fn confirm(app: &mut App, ctx: &egui::Context, hit: &str, title: &str, about: &str, action: &str, variant: Variant, busy: bool, error: Option<&str>) -> Answer {
    let mut out = Answer::default();
    let shown = Dialog::new(hit).alert().busy(busy).title(title).description(about).show(ctx, |ui| {
        if let Some(e) = error {
            let w = ui.available_width();
            para(ui, e, ds::body(weight::REGULAR), 20.0, ds::colors(ui.ctx()).destructive, w);
        }
        dialog::footer(ui, |ui| {
            let ok = ui.add(Button::new(action).variant(variant).enabled(!busy));
            app.hits.insert(hit.into(), ok.rect);
            out.yes = !busy && (ok.clicked() || ui.input(|i| i.key_pressed(Key::Enter)));
            out.no = ui.add(Button::new(tr("Cancelar")).variant(Variant::Outline).enabled(!busy)).clicked();
        });
    });
    out.no |= shown.close && !out.yes;
    out
}

/// A piece of an entry's meta line.
enum Bit {
    Text(Arc<Galley>),
    Face,
}

impl App {
    fn board_enter(&mut self) {
        let room = self.room_id.clone().unwrap_or_default();
        self.board.enter(&room);
    }

    /// A command about one row, as the person: the answer comes back with its row and number (`board_answered`).
    fn row_cmd(&mut self, kind: &'static str, id: String, seq: u64, cmd: Value) {
        let Some(room) = self.room_id.clone() else { return };
        let origin = jobs::origin();
        self.nav.jobs.run(Job::Write(kind), move || {
            let out = person::with(&origin, |pe| pe.command(&room, cmd));
            Ok(json!({"id": id, "seq": seq, "error": out.err().map(|e| issue_text(&e))}))
        });
    }

    /// The answer to `decision.del` or `reminder.*` (from panels' job drain).
    pub(crate) fn board_answered(&mut self, kind: &'static str, r: Result<Value, String>) {
        let Ok(v) = r else { return };
        let (id, seq) = (v["id"].as_str().unwrap_or(""), v["seq"].as_u64().unwrap_or(0));
        let writes = if kind == "decision_del" { &mut self.board.decisions } else { &mut self.board.rems };
        let yes = writes.answered(id, seq, v["error"].as_str(), Instant::now());
        // the reminder's question closes with the server's yes; the decision's when the room's log loses it
        if yes && kind == "reminder_cmd" && self.board.confirm_rem.as_deref() == Some(id) {
            self.board.confirm_rem = None;
        }
    }

    /// Decisões: one timeline, newest first, grouped by day; an entry goes to its message, × deletes after a confirm.
    pub(crate) fn decisions_pane(&mut self, ui: &mut egui::Ui, p: &Palette) {
        self.board_enter();
        let list = decisions(self);
        let has = |id: &str| list.iter().any(|d| d["id"].as_i64().is_some_and(|n| n.to_string() == id)).then_some(true);
        self.board.decisions.sync(has, Instant::now());
        if !self.board.decisions.waits.is_empty() {
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        pane_header(ui, tr("Decisões"), Some(list.len()), p);
        if list.is_empty() {
            self.board.confirm = None;
            let about = tr("O que a sala decide e cada aprovação, com quem decidiu e quando, pra ninguém precisar caçar no chat.");
            let ask = tr("Lê a conversa desta sala e registra as decisões que a gente já tomou.");
            if crate::pane::empty(ui, Icon::Flag, tr("Nenhuma decisão ainda"), about, None, Some(ask)).ask {
                self.ask_claude(ui.ctx(), ask);
            }
            return;
        }
        ui.add_space(8.0);
        let (today, en) = (Local::now().date_naive(), english());
        let days = decision_days(&list);
        let mut go = None;
        for (i, (day, items)) in days.iter().enumerate() {
            // the day: a small dot on the line, the date
            let top = if i == 0 { 8.0 } else { 24.0 };
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), top + 20.0 + 12.0), Sense::hover());
            let x = r.left() + 26.0;
            let from = if i == 0 { r.top() + 18.0 } else { r.top() };
            ui.painter().rect_filled(Rect::from_min_max(pos2(x - 0.5, from), pos2(x + 0.5, r.bottom() + 6.0)), 0.0, p.border);
            ui.painter().circle_filled(pos2(x, r.top() + top + 10.0), 4.0, p.border);
            let g = lines(ui, &day_label(*day, today, en), ds::body(weight::MEDIUM), 20.0, p.muted_fg, r.width() - 64.0);
            put(ui, pos2(r.left() + 50.0, r.top() + top), g);
            for (k, (d, at)) in items.iter().enumerate() {
                if k > 0 {
                    ui.add_space(12.0);
                }
                let last = i + 1 == days.len() && k + 1 == items.len();
                go = self.decision_entry(ui, d, *at, last, p).or(go);
            }
        }
        if let Some(msg) = go {
            self.jump_to(msg, None);
        }
        self.decision_question(ui.ctx(), &list);
    }

    /// One entry; returns the message a click goes to.
    fn decision_entry(&mut self, ui: &mut egui::Ui, d: &Value, at: DateTime<Local>, last: bool, p: &Palette) -> Option<i64> {
        let id = d["id"].as_i64().unwrap_or(-1);
        let key = id.to_string();
        let c = ds::colors(ui.ctx());
        let approval = d["kind"] == "approval";
        let (icon, label, tone) = if approval { (Icon::Check, "aprovado", c.success) } else { (Icon::Flag, "decidido", c.special) };
        let full = ui.available_width();
        let w = full - 50.0 - 12.0 - 28.0 - 14.0;
        let small = |ui: &egui::Ui, s: &str| lines(ui, s, ds::meta(), 16.0, p.muted_fg, w);
        let said = |s: &Value| s.as_str().filter(|s| !s.is_empty()).map(String::from);
        let (email, via) = (said(&d["email"]), said(&d["via"]));
        // measured first: the hover's fill and the line go under the text
        let text = lines(ui, d["text"].as_str().unwrap_or(""), ds::body(weight::REGULAR), 20.0, p.foreground, w);
        let mut bits = vec![Bit::Text(small(ui, &format!("{} ·", tr(label))))];
        match &email {
            Some(e) => {
                bits.push(Bit::Face);
                let agent = via.as_ref().map(|_| format!(" · {}", tr("via agent"))).unwrap_or_default();
                bits.push(Bit::Text(small(ui, &format!("{}{agent} ·", name_of(self, e)))));
            }
            None => bits.push(Bit::Text(small(ui, &format!("{} ·", d["who"].as_str().unwrap_or(""))))),
        }
        bits.push(Bit::Text(small(ui, &at.format(if english() { "%-I:%M %p" } else { "%-H:%M" }).to_string())));
        let sizes: Vec<Vec2> = bits.iter().map(|b| if let Bit::Text(g) = b { g.size() } else { vec2(18.0, 16.0) }).collect();
        let (places, meta_h) = flow(&sizes, 4.0, w);
        let mut notes = vec![];
        if self.board.decisions.pending(&key) {
            notes.push(small(ui, tr("Aguardando confirmação…")));
        }
        if let Some(e) = self.board.decisions.issues.get(&key) {
            notes.push(lines(ui, e, ds::body(weight::REGULAR), 20.0, c.destructive, w));
        }
        let notes_h: f32 = notes.iter().map(|g| 4.0 + g.size().y).sum();
        let h = (text.size().y + 6.0 + meta_h + notes_h).max(24.0) + 24.0;
        let (r, _) = ui.allocate_exact_size(vec2(full, h), Sense::hover());
        self.hits.insert("decision_row".into(), r);
        let col = Rect::from_min_size(r.min + vec2(50.0, 12.0), vec2(w, h - 24.0));
        let msg = d["msg"].as_i64().filter(|m| *m > 0);
        let jump = msg.map(|_| ui.interact(col, egui::Id::new(("decision_jump", id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand));
        let x_id = egui::Id::new(("decision_del", id));
        let focused = jump.as_ref().is_some_and(|j| j.has_focus()) || ui.memory(|m| m.has_focus(x_id));
        let hover = ui.rect_contains_pointer(r);
        if hover {
            ui.painter().rect_filled(r, radius::LG, p.muted);
        }
        if jump.as_ref().is_some_and(|j| j.has_focus()) && elevation::keyboard_focus(ui.ctx()) {
            elevation::focus_ring(ui.painter(), col, radius::SM, c.ring);
        }
        let x = r.left() + 26.0;
        let to = if last { r.top() + 24.0 } else { r.bottom() + 6.0 };
        ui.painter().rect_filled(Rect::from_min_max(pos2(x - 0.5, r.top() - 6.0), pos2(x + 0.5, to)), 0.0, p.border);
        let node = pos2(x, r.top() + 24.0);
        ui.painter().circle_filled(node, 12.0, p.border);
        ui.painter().circle_filled(node, 11.0, p.background);
        icons::paint(ui.painter(), Rect::from_center_size(node, Vec2::splat(13.0)), icon, 13.0, tone);
        let mut y = col.top() + text.size().y + 6.0;
        put(ui, col.min, text);
        for (b, at) in bits.into_iter().zip(places) {
            let at = pos2(col.left(), y) + at;
            match b {
                Bit::Text(g) => put(ui, at, g),
                Bit::Face => {
                    let face = Rect::from_min_size(at, Vec2::splat(16.0));
                    ui.painter().circle_filled(face.center(), 9.5, p.background);
                    crate::avatar::paint(ui.ctx(), ui.painter(), face, email.as_deref().unwrap_or(""));
                    if let Some(via) = said(&d["agent_kind"]).or(via.clone()) {
                        let (glyph, bg, fg) = crate::theme::agent_glyph(&via, p);
                        let badge = face.right_bottom() + vec2(-2.0, -2.0);
                        ui.painter().circle_filled(badge, 7.5, p.background);
                        ui.painter().circle_filled(badge, 6.0, bg);
                        ui.painter().text(badge, Align2::CENTER_CENTER, glyph, FontId::proportional(7.0), fg);
                    }
                }
            }
        }
        y += meta_h;
        for g in notes {
            let h = g.size().y;
            put(ui, pos2(col.left(), y + 4.0), g);
            y += 4.0 + h;
        }
        // × shows on the row's hover or focus
        let waits = self.board.decisions.pending(&key);
        let xr = Rect::from_min_size(pos2(r.right() - 14.0 - 28.0, r.top() + 8.0), Vec2::splat(28.0));
        self.hits.insert("decision_del".into(), xr);
        let mut x_ui = ui.new_child(egui::UiBuilder::new().max_rect(xr));
        if !(hover || focused || waits) {
            x_ui.multiply_opacity(0.0);
        }
        if x_ui.put(xr, Button::icon(Icon::X, tr("Apagar registro")).id(x_id).enabled(!waits)).clicked() {
            self.board.confirm = Some(id);
            return None;
        }
        jump.filter(|j| j.clicked()).and(msg)
    }

    /// "Apagar esse registro?": open until the room's log has lost it.
    fn decision_question(&mut self, ctx: &egui::Context, list: &[Value]) {
        let Some(id) = self.board.confirm else { return };
        let Some(d) = list.iter().find(|d| d["id"].as_i64() == Some(id)) else {
            self.board.confirm = None;
            return;
        };
        let key = id.to_string();
        let (busy, issue) = (self.board.decisions.pending(&key), self.board.decisions.issues.get(&key).cloned());
        let about = d["text"].as_str().unwrap_or("");
        let a = confirm(self, ctx, "decision_confirm", tr("Apagar esse registro?"), about, tr("Apagar registro"), Variant::Destructive, busy, issue.as_deref());
        if a.no {
            self.board.confirm = None;
        } else if a.yes {
            let seq = self.board.next();
            if self.board.decisions.start(&key, Want::Gone, seq) {
                self.board.deleted = Some(id);
                self.row_cmd("decision_del", key, seq, json!({"t": "decision.del", "id": id}));
            }
        }
    }

    /// Lembretes: the room's reminders as cards (name.md, schedule, owner, on/off, edit, delete) and the form
    /// that saves `reminders/<name>.md`.
    pub(crate) fn reminders_pane(&mut self, ui: &mut egui::Ui, p: &Palette) {
        self.board_enter();
        let list = reminders(self);
        let row = |id: &str| list.iter().find(|r| r["id"] == id).map(|r| r["enabled"] == true);
        self.board.rems.sync(row, Instant::now());
        if !self.board.rems.waits.is_empty() {
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
        ui.set_clip_rect(ui.clip_rect().expand2(vec2(4.0, 0.0))); // the cards' edge is outside them
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add_space(4.0); // the web's p-4 (the pane gives 12)
        let head = pane_header(ui, tr("Lembretes"), Some(list.len()), p);
        let writing = self.board.draft.is_some();
        let mut new = false;
        if !list.is_empty() {
            let mut w = head.width();
            if !writing {
                let b = Button::new(tr("Novo lembrete")).leading(Icon::Plus);
                let size = b.measure(ui);
                let r = Rect::from_min_size(pos2(head.right() - size.x, head.top()), size);
                new = over(ui, r, b).clicked();
                self.hits.insert("rem_new".into(), r);
                w -= size.x + 8.0;
            }
            para(ui, tr("Quando o lembrete roda, o chat publica o texto aqui para seu agent."), ds::body(weight::REGULAR), 20.0, p.muted_fg, w);
        }
        ui.add_space(16.0);
        if writing {
            self.reminder_form(ui, p);
            ui.add_space(16.0);
        } else if list.is_empty() {
            let about = tr("Algo que roda num horário. Na hora, o chat posta o texto na sala e seu Claude faz.");
            let ask = tr("Todo dia útil às 8h, posta um resumo do que mudou nesta sala.");
            let out = crate::pane::empty(ui, Icon::Clock, tr("Nenhum lembrete ainda"), about, Some((Icon::Plus, tr("Novo lembrete"))), Some(ask));
            if let Some(r) = out.at {
                self.hits.insert("rem_new".into(), r);
            }
            new = out.action;
            if out.ask {
                self.ask_claude(ui.ctx(), ask);
            }
        }
        if new {
            self.board.open_form(Draft::default());
        }
        for r in &list {
            self.reminder_card(ui, r, p);
            ui.add_space(12.0);
        }
        self.reminder_question(ui.ctx(), &list);
    }

    fn reminder_card(&mut self, ui: &mut egui::Ui, r: &Value, p: &Palette) {
        let c = ds::colors(ui.ctx());
        let id = r["id"].as_str().unwrap_or("").to_string();
        let name = r["name"].as_str().filter(|n| !n.is_empty());
        let text = r["text"].as_str().unwrap_or("");
        let on = r["enabled"] == true;
        let error = r["error"].as_str().filter(|e| !e.is_empty());
        let open = self.board.opened.contains(&id);
        let pending = self.board.rems.pending(&id);
        let body = ds::body(weight::REGULAR);
        let meta = rem_meta(r, &name_of(self, r["owner"].as_str().unwrap_or("")), english());
        let shown = card(ui, 16, |ui| {
            let w = ui.available_width();
            // the name and its line: one button that unfolds the text
            let title = name.map_or_else(|| text.to_string(), |n| format!("{n}.md"));
            let title = lines(ui, &title, ds::body(weight::MEDIUM), 20.0, p.foreground, w - 32.0);
            let meta = lines(ui, &meta, ds::meta(), 20.0, p.muted_fg, w - 32.0);
            let (row, resp) = ui.allocate_exact_size(vec2(w, 4.0 + title.size().y + 4.0 + meta.size().y + 4.0), Sense::click());
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            self.hits.insert("rem_open".into(), row);
            if resp.hovered() {
                ui.painter().rect_filled(row, radius::CONTROL, p.accent);
            }
            if resp.has_focus() && elevation::keyboard_focus(ui.ctx()) {
                elevation::focus_ring(ui.painter(), row, radius::CONTROL, c.ring);
            }
            let arrow = Rect::from_min_size(row.min + vec2(4.0, 6.0), Vec2::splat(16.0));
            icons::paint(ui.painter(), arrow, if open { Icon::ChevronDown } else { Icon::ChevronRight }, 16.0, p.muted_fg);
            let below = row.top() + 4.0 + title.size().y + 4.0;
            put(ui, row.min + vec2(28.0, 4.0), title);
            put(ui, pos2(row.left() + 28.0, below), meta);
            if resp.clicked() {
                if open {
                    self.board.opened.retain(|o| o != &id);
                } else {
                    self.board.opened.push(id.clone());
                }
            }
            ui.add_space(28.0);
            if let Some(e) = error {
                let g = lines(ui, e, body.clone(), 20.0, c.destructive, w - 24.0);
                let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y), Sense::hover());
                self.hits.insert("rem_error".into(), r);
                icons::paint(ui.painter(), Rect::from_min_size(r.min + vec2(0.0, 1.0), Vec2::splat(16.0)), Icon::AlertTriangle, 16.0, c.destructive);
                put(ui, r.min + vec2(24.0, 0.0), g);
                ui.add_space(16.0);
            }
            if open {
                Frame::new().fill(p.muted).corner_radius(radius::CONTROL).inner_margin(Margin::same(12)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let w = ui.available_width();
                    para(ui, text, FontId::monospace(ds::BODY), 20.0, p.foreground, w);
                });
                ui.add_space(16.0);
            }
            self.reminder_controls(ui, r, &id, name, (on, error.is_none() && !pending, pending), p);
            let issue = self.board.rems.issues.get(&id).cloned();
            if pending {
                ui.add_space(28.0);
                para(ui, tr("Aguardando confirmação…"), ds::meta(), 16.0, p.muted_fg, w);
            }
            if let Some(e) = issue {
                ui.add_space(if pending { 16.0 } else { 28.0 });
                para(ui, &e, body.clone(), 20.0, c.destructive, w);
            }
        });
        if name.is_some() && name == self.board.saved.as_deref() {
            self.hits.insert("rem_saved".into(), shown.response.rect);
        }
    }

    /// The card's last row: the switch and its label, Editar (a reminder that is a file), Apagar lembrete.
    fn reminder_controls(&mut self, ui: &mut egui::Ui, r: &Value, id: &str, name: Option<&str>, (on, usable, pending): (bool, bool, bool), p: &Palette) {
        let w = ui.available_width();
        let ghost = |label: &str| Button::new(label).variant(Variant::Ghost).size(Size::Sm);
        let (edit, del) = (name.map(|_| ghost(tr("Editar"))), ghost(tr("Apagar lembrete")).enabled(!pending));
        let (ew, dw) = (edit.as_ref().map_or(0.0, |b| b.measure(ui).x + 8.0), del.measure(ui).x);
        let label = lines(ui, tr("Ligado"), ds::body(weight::MEDIUM), 14.0, p.foreground, w);
        let left = 32.0 + 8.0 + label.size().x;
        let wraps = left + 8.0 + ew + dw > w; // flex-wrap: the buttons go under the switch
        let (row, _) = ui.allocate_exact_size(vec2(w, if wraps { 18.0 + 8.0 + 28.0 } else { 28.0 }), Sense::hover());
        let y = if wraps { row.top() + 9.0 } else { row.center().y };
        let sw = Rect::from_min_size(pos2(row.left(), y - 9.0), vec2(32.0, 18.0));
        self.hits.insert("rem_on".into(), sw);
        let hit = Rect::from_min_size(sw.min, vec2(left, 18.0)); // the label turns it too
        let resp = ui.interact(hit, egui::Id::new(("rem_on", id)), if usable { Sense::click() } else { Sense::hover() });
        crate::people::switch(ui.painter(), sw, on, usable, p);
        if resp.has_focus() && elevation::keyboard_focus(ui.ctx()) {
            elevation::focus_ring(ui.painter(), sw, 9.0, ds::colors(ui.ctx()).ring);
        }
        put(ui, pos2(sw.right() + 8.0, y - 7.0), label);
        if usable && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            let seq = self.board.next();
            if self.board.rems.start(id, Want::On(!on), seq) {
                self.row_cmd("reminder_cmd", id.into(), seq, json!({"t": "reminder.enable", "id": id, "on": !on}));
            }
        }
        let top = row.bottom() - 28.0;
        let mut x = if wraps { row.left() } else { row.right() - ew - dw };
        if let (Some(b), Some(n)) = (edit, name) {
            let at = Rect::from_min_size(pos2(x, top), vec2(ew - 8.0, 28.0));
            self.hits.insert("rem_edit".into(), at);
            if over(ui, at, b).clicked() {
                self.board.open_form(Draft { name: n.into(), text: r["text"].as_str().unwrap_or("").into(), fixed: true });
            }
            x += ew;
        }
        let at = Rect::from_min_size(pos2(x, top), vec2(dw, 28.0));
        self.hits.insert("rem_del".into(), at);
        if over(ui, at, del).clicked() {
            self.board.confirm_rem = Some(id.into());
        }
    }

    /// "Apagar este lembrete?": open until the server says yes.
    fn reminder_question(&mut self, ctx: &egui::Context, list: &[Value]) {
        let Some(id) = self.board.confirm_rem.clone() else { return };
        let Some(r) = list.iter().find(|r| r["id"] == id.as_str()) else {
            self.board.confirm_rem = None;
            return;
        };
        let text = r["text"].as_str().unwrap_or("");
        let about = r["name"].as_str().filter(|n| !n.is_empty()).map_or_else(|| text.to_string(), |n| format!("{n}.md"));
        let (busy, issue) = (self.board.rems.pending(&id), self.board.rems.issues.get(&id).cloned());
        let a = confirm(self, ctx, "rem_confirm", tr("Apagar este lembrete?"), &about, tr("Apagar lembrete"), Variant::Destructive, busy, issue.as_deref());
        if a.no {
            self.board.confirm_rem = None;
        } else if a.yes {
            let seq = self.board.next();
            if self.board.rems.start(&id, Want::Gone, seq) {
                self.row_cmd("reminder_cmd", id.clone(), seq, json!({"t": "reminder.delete", "id": id}));
            }
        }
    }

    fn reminder_form(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let (mut save, mut cancel) = (false, false);
        let saving = self.board.saving.is_some();
        let focus = std::mem::take(&mut self.board.focus_text);
        let shown = card(ui, 20, |ui| {
            let Some(d) = self.board.draft.as_mut() else { return };
            let before = d.clone();
            ds::input::label(ui, tr("Nome"));
            let r = if d.fixed {
                let mut shown = d.name.clone(); // readonly: it looks the same and takes nothing
                field(ui, &mut shown, "", "rem_name", 1)
            } else {
                field(ui, &mut d.name, tr("nome, ex.: relatorio-diario"), "rem_name", 1)
            };
            if d.name.chars().count() > NAME_MAX {
                d.name = d.name.chars().take(NAME_MAX).collect();
            }
            save |= r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            self.hits.insert("rem_name".into(), r.rect);
            ui.add_space(16.0);
            ds::input::label(ui, tr("Texto do lembrete"));
            let r = field(ui, &mut d.text, tr("Diga quando e o quê. Ex.: Todo dia às 8h: puxe os números de ontem e poste aqui o que mudou."), "rem_text", 3);
            if focus {
                r.request_focus();
            }
            self.hits.insert("rem_text".into(), r.rect);
            if *d != before {
                self.board.issue = None; // what went wrong was about the text before
            }
            if let Some(e) = &self.board.issue {
                ui.add_space(16.0);
                let w = ui.available_width();
                let r = para(ui, e, ds::body(weight::REGULAR), 20.0, ds::colors(ui.ctx()).destructive, w);
                self.hits.insert("rem_issue".into(), r);
            }
            ui.add_space(16.0);
            ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let s = ui.add(Button::new(tr("Salvar")).enabled(!saving));
                self.hits.insert("rem_save".into(), s.rect);
                save |= s.clicked();
                cancel = ui.add(Button::new(tr("Cancelar")).variant(Variant::Outline)).clicked();
                if saving {
                    ui.add(egui::Spinner::new().size(14.0).color(p.muted_fg));
                }
            });
        });
        self.hits.insert("rem_form".into(), shown.response.rect);
        if cancel {
            return self.board.close_form();
        }
        if !save {
            return;
        }
        // a required field left empty takes the focus, as the browser's check does
        if let Some(d) = self.board.draft.as_ref().filter(|_| !saving) {
            let empty = if file_name(&d.name).is_empty() { Some("rem_name") } else { d.text.trim().is_empty().then_some("rem_text") };
            if let Some(id) = empty {
                ui.memory_mut(|m| m.request_focus(egui::Id::new(id)));
            }
        }
        let Some((name, text, up)) = self.board.submit() else { return };
        let (room, form, origin) = (self.board.room.clone(), self.board.form, jobs::origin());
        self.nav.jobs.run(Job::Write("reminder"), move || {
            let file = format!("reminders/{name}.md");
            let out = person::with(&origin, |pe| pe.upload(&room, &file, "text/markdown", text.clone().into_bytes()));
            let mut a = json!({"room": room, "name": name, "text": text, "up": up, "form": form});
            match out {
                Ok(v) => a["reminder"] = v["reminder"].clone(),
                Err(e) => a["error"] = json!(issue_text(&e)),
            }
            Ok(a)
        });
    }

    /// The reminder upload's answer (from panels' job drain).
    pub(crate) fn reminder_saved(&mut self, r: Result<Value, String>) {
        if let Ok(a) = r {
            self.board.uploaded(&a);
        }
    }
}

/// `flex-wrap` with `gap` between the pieces of a row and none between rows: where each goes, and how high it all is.
fn flow(sizes: &[Vec2], gap: f32, w: f32) -> (Vec<Vec2>, f32) {
    let (mut x, mut y, mut row) = (0.0, 0.0, 0.0_f32);
    let mut out = vec![];
    for s in sizes {
        if x > 0.0 && x + s.x > w {
            (x, y, row) = (0.0, y + row, 0.0);
        }
        out.push(vec2(x, y));
        x += s.x + gap;
        row = row.max(s.y);
    }
    (out, y + row)
}

/// The bench's decisions and reminders checks (DECO_PROBE): None = not there yet.
pub fn verdict(app: &App, name: &str, waited: bool) -> Option<(bool, String)> {
    let out = |ok: bool, d: String| if ok || waited { Some((ok, d)) } else { None };
    match name {
        "decisions_panel" => {
            let ids: Vec<i64> = decisions(app)
                .iter()
                .filter_map(|d| d["id"].as_i64())
                .collect();
            // deleted from the log inside the Doc pane (doc bar ⋯ → Decisões), not a pane of its own
            let gone = app.doc.decisions && app.show_doc && app.board.deleted.is_some_and(|d| !ids.contains(&d));
            out(
                gone,
                format!("in doc: {}, deleted {:?}, left {ids:?}", app.doc.decisions, app.board.deleted),
            )
        }
        "reminders_panel" => {
            let names: Vec<String> = reminders(app)
                .iter()
                .filter_map(|r| r["name"].as_str().map(String::from))
                .collect();
            let ok = app.board.draft.is_none()
                && names.iter().any(|n| n == "lembrete-do-desktop")
                && app.hits.contains_key("rem_saved");
            out(
                ok,
                format!(
                    "reminders: {names:?}, form open: {}",
                    app.board.draft.is_some()
                ),
            )
        }
        _ => Some((false, format!("unknown probe {name}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn reminder_file_names_as_the_web() {
        assert_eq!(file_name(" relatorio.md "), "relatorio");
        assert_eq!(file_name("a/b\\c"), "a-b-c");
    }

    /// Nothing is done because the server said yes: the room's own list says so, within 10 s.
    #[test]
    fn a_write_waits_for_the_rooms_own_list() {
        let t = Instant::now();
        let mut w = Writes::default();
        assert!(w.start("r1", Want::On(false), 1));
        assert!(!w.start("r1", Want::Gone, 2), "one at a time for each row");
        w.sync(|_| Some(false), t);
        assert!(w.pending("r1"), "the list agrees, the server has not answered");
        assert!(w.answered("r1", 1, None, t));
        w.sync(|_| Some(true), t);
        assert!(w.pending("r1"), "the list is still the old one");
        w.sync(|_| Some(false), t);
        assert!(!w.pending("r1") && w.issues.is_empty());
        // late
        assert!(w.start("r1", Want::On(true), 3) && w.answered("r1", 3, None, t));
        w.sync(|_| Some(false), t + Duration::from_millis(9_900));
        assert!(w.pending("r1"));
        w.sync(|_| Some(false), t + CONFIRM);
        assert!(!w.pending("r1"));
        assert_eq!(w.issues["r1"], tr(UNCONFIRMED));
        // refused: the server's words, until the next try
        assert!(w.start("r1", Want::Gone, 4) && w.issues.is_empty());
        assert!(!w.answered("r1", 3, Some("velha"), t), "an older write's answer");
        assert!(!w.answered("r1", 4, Some("só o dono apaga"), t));
        assert_eq!(w.issues["r1"], "só o dono apaga");
        // deleted, says the server: the row stays and waits until the list is without it
        assert!(w.start("r1", Want::Gone, 6) && w.answered("r1", 6, None, t));
        w.sync(|_| Some(true), t);
        assert!(w.pending("r1"), "the row is still in the list");
        w.sync(|_| None, t);
        assert!(!w.pending("r1") && w.issues.is_empty());
        // someone else deleted it: nothing left to say about it
        assert!(w.start("r2", Want::Gone, 5));
        w.sync(|_| None, t);
        assert!(!w.pending("r2") && w.issues.is_empty());
    }

    fn writing(name: &str, text: &str) -> Board {
        let mut b = Board::default();
        b.enter("sala");
        b.open_form(Draft { name: name.into(), text: text.into(), fixed: false });
        b
    }

    fn answer(b: &Board, (name, text, up): (String, String, u64), more: Value) -> Value {
        let mut a = json!({"room": "sala", "name": name, "text": text, "up": up, "form": b.form});
        a.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        a
    }

    #[test]
    fn the_form_closes_only_when_the_schedule_was_read() {
        let mut b = writing("resumo.md", "Todo dia às 8h: resumo");
        let up = b.submit().unwrap();
        assert_eq!(up.0, "resumo");
        assert!(b.submit().is_none(), "one upload at a time");
        b.uploaded(&answer(&b, up, json!({"reminder": {"ok": false, "error": "não achei o horário"}})));
        assert_eq!(b.issue.as_deref(), Some("não achei o horário"));
        assert_eq!(b.draft, Some(Draft { name: "resumo".into(), text: "Todo dia às 8h: resumo".into(), fixed: true }), "the file is there: its name stays");
        let up = b.submit().unwrap();
        assert_eq!(b.issue, None);
        b.uploaded(&answer(&b, up, json!({})));
        assert_eq!(b.issue.as_deref(), Some(tr("Não recebi a confirmação do agendamento. Confira antes de tentar de novo.")));
        let up = b.submit().unwrap();
        b.uploaded(&answer(&b, up, json!({"error": "sem conexão"})));
        assert_eq!((b.issue.as_deref(), b.draft.is_some()), (Some("sem conexão"), true));
        let up = b.submit().unwrap();
        b.uploaded(&answer(&b, up, json!({"reminder": {"ok": true}})));
        assert_eq!((b.draft.as_ref(), b.saved.as_deref()), (None, Some("resumo")));
    }

    #[test]
    fn what_is_typed_while_it_goes_is_kept() {
        let mut b = writing("resumo", "a");
        let up = b.submit().unwrap();
        b.draft.as_mut().unwrap().text = "a, e mais".into();
        b.uploaded(&answer(&b, up, json!({"reminder": {"ok": true}})));
        assert_eq!(b.draft, Some(Draft { name: "resumo".into(), text: "a, e mais".into(), fixed: true }));
        // a form opened meanwhile is another one
        let up = b.submit().unwrap();
        let late = answer(&b, up, json!({"reminder": {"ok": false, "error": "x"}}));
        b.open_form(Draft::default());
        b.uploaded(&late);
        assert_eq!((b.draft.clone(), b.issue.clone(), b.saving), (Some(Draft::default()), None, None));
    }

    #[test]
    fn the_same_file_is_never_sent_twice_at_once() {
        let mut b = writing("resumo", "a");
        let up = b.submit().unwrap();
        let late = answer(&b, up, json!({"reminder": {"ok": true}}));
        b.enter("outra");
        assert!(b.draft.is_none() && b.saving.is_none());
        b.enter("sala");
        b.open_form(Draft { name: "resumo".into(), text: "b".into(), fixed: false });
        assert!(b.submit().is_none());
        assert_eq!(b.issue.as_deref(), Some(tr("Um envio deste lembrete ainda está em andamento. Aguarde antes de salvar novamente.")));
        b.uploaded(&late);
        assert!(b.draft.is_some(), "an answer from before never closes this form");
        assert!(b.submit().is_some());
    }

    #[test]
    fn a_reminders_line_says_when_and_whose() {
        let next = Local.with_ymd_and_hms(2026, 12, 18, 8, 5, 0).unwrap();
        let r = |error: Value, on: bool| json!({"every": "todo dia útil às 8h", "cron": "5 8 * * 1-5", "enabled": on, "next_at": next.timestamp_millis(), "error": error});
        let by = trf("de {who}", &[("who", "Ana Teste")]);
        let run = trf("próximo {when}", &[("when", "sex., 18 de dez., 08:05")]);
        assert_eq!(rem_meta(&r(Value::Null, true), "Ana Teste", false), format!("todo dia útil às 8h · {run} · {by}"));
        assert_eq!(rem_meta(&r(Value::Null, false), "Ana Teste", false), format!("todo dia útil às 8h · {by}"), "off: no next run");
        assert_eq!(rem_meta(&r(json!("não achei o horário"), true), "Ana Teste", false), by);
        assert_eq!(next_run(next, true), "Fri, Dec 18, 08:05 AM");
    }

    #[test]
    fn the_log_goes_by_day_newest_first() {
        let at = |m, d, h| Local.with_ymd_and_hms(2026, m, d, h, 0, 0).unwrap().timestamp_millis();
        let list = [json!({"id": 1, "ts": at(12, 14, 9)}), json!({"id": 2, "ts": at(12, 16, 9)}), json!({"id": 3, "ts": at(12, 17, 9)}), json!({"id": 4, "ts": at(12, 17, 15)})];
        let days = decision_days(&list);
        let ids: Vec<Vec<i64>> = days.iter().map(|(_, l)| l.iter().map(|(d, _)| d["id"].as_i64().unwrap()).collect()).collect();
        assert_eq!(ids, [vec![4, 3], vec![2], vec![1]]);
        let today = NaiveDate::from_ymd_opt(2026, 12, 17).unwrap();
        let label = |d: NaiveDate| day_label(d, today, false);
        assert_eq!([label(days[0].0), label(days[1].0), label(days[2].0)], [tr("Hoje"), tr("Ontem"), "seg., 14 de dez."]);
        assert_eq!(label(NaiveDate::from_ymd_opt(2025, 12, 18).unwrap()), "18 de dez. de 2025");
    }

    #[test]
    fn the_meta_line_wraps_between_its_pieces() {
        let s = [vec2(55.0, 16.0), vec2(18.0, 16.0), vec2(120.0, 16.0), vec2(30.0, 16.0)];
        assert_eq!(flow(&s, 4.0, 243.0), (vec![vec2(0.0, 0.0), vec2(59.0, 0.0), vec2(81.0, 0.0), vec2(205.0, 0.0)], 16.0));
        let (at, h) = flow(&s, 4.0, 210.0);
        assert_eq!((at[3], h), (vec2(0.0, 16.0), 32.0));
    }
}
