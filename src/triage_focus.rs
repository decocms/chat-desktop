//! "Triar agora" as a focus mode (decocms/chat#1618, #1643, #1648: web TriageFocus.svelte and SmartBrief.svelte; spec
//! chat-ux inbox.triage-focus, mock v8, Pamela in thread 2ab5c1c0): one item at a time over the room and its sidebar,
//! the rail still beside it.
//!
//! - Top: "Triagem" at the left; ‹ dots › "k de n" in the middle (no item names; a dot per item: the one on screen in the
//!   foreground, a handled one muted); "esc Sair" at the right.
//! - Centre: the room and what to do ("Vendas · revisar"), the stamp of what you did ("concluída", "adiada"…), the title
//!   (a click opens the thread), "Resumo da thread" (the thread doc's **Agora:** paragraph from the server, else the
//!   summary's own line) and "Arquivos" (the pull requests the thread names, its files). Under it: E Concluir, S Adiar
//!   (Amanhã 9h 1, Segunda 9h 2, Escolher… 3: a day on the calendar, at 9h), R Responder, M Manter aberta on a "parece
//!   concluída", and "K J navegar".
//! - Right: the thread (triage_thread.rs: the chat's own rows, read-only, "Abrir a thread"), then "Responder na
//!   thread…": R puts the cursor there, 2-3 short answers show while you reply, Enter sends and goes on, Esc cancels.
//! - Keys: E, S, R, M, J/K and ← → (K goes back without undoing: the item keeps its stamp), ↵ opens the thread, Esc
//!   closes the reply or the menu first, then leaves. When nothing open is left, it leaves by itself (450 ms).
//! - The exit: back to the chat. The summary shows the receipts and "Fim da triagem · …" in place, and the snackbar says
//!   "Triagem: 1 concluída, 1 adiada · Desfazer". What you settled (E, S, M) goes to the server only when the snackbar
//!   is over; Desfazer brings it all back. A reply goes at once.
//!
//! The phone's sheet and its swipe are the web's only (no phone here). The pure parts (`Focus`'s moves, `next_open`,
//! `monday_at9`, `triage_text`, `summary`, `suggestions`) are unit-tested below. `DECO_BRIEF=triage|triage-top|
//! triage-done|triage-snooze|triage-reply|end` opens it in that state (screenshots `brief-triage*`, `brief-end`).

use crate::App;
use crate::brief::{self, Brief, Counts, Did, DoneRow, Op, Receipt, Row, say, sayf};
use crate::ds::{self, radius};
use crate::icons::{self, Icon};
use crate::theme::Palette;
use chrono::{Datelike, NaiveDate, TimeZone};
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Color32, Id, Rect, Sense, Stroke, Vec2, pos2, vec2};
use std::time::{Duration, Instant};

/// When nothing open is left, the triage leaves this long after the last action (web advance's 450 ms).
pub const LEAVE: Duration = Duration::from_millis(450);
/// The thread's column (web w-[28.75rem]).
pub const ASIDE_W: f32 = 460.0;
/// The item's column at most (web max-w-[42.5rem]).
const ITEM_W: f32 = 680.0;

/// "Adiar"'s menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Snooze {
    Closed,
    Menu,
    /// "Escolher…": the calendar.
    Picking,
}

/// A key of the focus mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FKey {
    E,
    S,
    R,
    M,
    J,
    K,
    Left,
    Right,
    Enter,
    Esc,
    One,
    Two,
    Three,
}

/// What a key asks of the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    None,
    Exit,
    /// Open the item's thread (the focus mode leaves first).
    Open,
    /// R: the cursor goes into "Responder na thread…".
    Reply,
}

/// The triage while it is open.
pub struct Focus {
    /// The summary it came from ("room:msg", brief.rs `View`).
    pub view: String,
    /// The summary as it was when it started (shared with the frame that draws it).
    pub brief: std::rc::Rc<Brief>,
    /// The queue when it started.
    pub keys: Vec<String>,
    pub at: usize,
    /// What you did to each item here, in order (its stamp).
    pub did: Vec<(String, Did)>,
    receipts: Vec<Receipt>,
    /// E, S and M: sent after the exit's "Desfazer".
    held: Vec<(String, Op)>,
    pub snooze: Snooze,
    /// The calendar's month.
    pub month: NaiveDate,
    pub replying: bool,
    pub text: String,
    pub sending: bool,
    pub error: Option<&'static str>,
    /// Nothing open is left: it leaves then.
    pub leave_at: Option<Instant>,
    /// The reply field's height last frame.
    field_h: f32,
}

/// What the exit gives the summary (brief.rs `View::exit_triage`).
#[derive(Debug, PartialEq)]
pub struct Exit {
    /// "Triagem: 1 concluída, 1 adiada".
    pub text: String,
    /// The replies: they went already.
    pub gone: Vec<String>,
    pub receipts: Vec<Receipt>,
    /// What waits for "Desfazer".
    pub held_keys: Vec<String>,
    pub held_receipts: Vec<Receipt>,
    pub op: Option<Op>,
}

/// In the triage, the item after `at` that is still open, around the end; None: nothing open is left (web nextOpen).
pub fn next_open(keys: &[String], at: usize, open: impl Fn(&str) -> bool) -> Option<usize> {
    (1..=keys.len()).map(|step| (at + step) % keys.len()).find(|&i| open(&keys[i]))
}

/// "Segunda 9h": the next Monday (never today), 9:00 on this computer (web nextMondayAt9).
pub fn monday_at9<Tz: TimeZone>(now: chrono::DateTime<Tz>) -> i64 {
    let ahead = (8 - now.weekday().number_from_monday() as i64) % 7;
    let day = now.date_naive() + chrono::Duration::days(if ahead == 0 { 7 } else { ahead });
    at9(&now.timezone(), day).unwrap_or(now.timestamp_millis() + 7 * 86_400_000)
}

/// 9:00 of `day` in `tz` (ms).
pub fn at9<Tz: TimeZone>(tz: &Tz, day: NaiveDate) -> Option<i64> {
    tz.from_local_datetime(&day.and_hms_opt(9, 0, 0)?).earliest().map(|t| t.timestamp_millis())
}

/// The snackbar's words: "Triagem: 1 concluída, 1 adiada" (web exitTriage).
pub fn triage_text(c: Counts, en: bool) -> String {
    let one_many = |n: usize, one: &'static str, many: &'static str| match n {
        0 => String::new(),
        1 => say(en, one).into(),
        k => sayf(en, many, &[("n", &k.to_string())]),
    };
    let parts = [
        one_many(c.done, "1 concluída", "{n} concluídas"),
        one_many(c.snoozed, "1 adiada", "{n} adiadas"),
        one_many(c.replied, "1 respondida", "{n} respondidas"),
        one_many(c.kept, "1 mantida aberta", "{n} mantidas abertas"),
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(", ");
    sayf(en, "Triagem: {did}", &[("did", &parts)])
}

/// "Resumo da thread": the thread doc's **Agora:** paragraph from the server; without one, the summary's own line
/// (web TriageFocus `summary`).
pub fn summary(row: Row, agora: Option<&str>, en: bool) -> String {
    if let Some(a) = agora.filter(|a| !a.trim().is_empty()) {
        return a.trim().to_string();
    }
    match row {
        Row::Need(n) => match &n.line {
            Some(l) => format!("{}{l}", n.who.as_ref().map(|w| format!("{w}: ")).unwrap_or_default()),
            None => n.title.clone(),
        },
        Row::Done(d) => brief::proof_text(d, en),
        Row::Stuck(s) => {
            let parts: Vec<String> = [
                s.who.as_ref().map(|w| sayf(en, "espera {name}", &[("name", &w.name)])),
                s.line.as_ref().map(|l| format!("{}: {l}", say(en, "você"))),
            ]
            .into_iter()
            .flatten()
            .collect();
            if parts.is_empty() { s.title.clone() } else { parts.join(" · ") }
        }
    }
}

/// What to do there: "revisar", "parece concluída", "parada há 3 d".
pub fn place(row: Row, now_ms: i64, en: bool) -> String {
    match row {
        Row::Need(n) => brief::verb(n.verb, en).into(),
        Row::Done(_) => say(en, "parece concluída").into(),
        Row::Stuck(_) => sayf(en, "parada há {t}", &[("t", &brief::ago_at(row.since(), now_ms))]),
    }
}

/// 2-3 short answers, shown only while you reply (web TriageFocus `suggestions`).
pub fn suggestions(row: Row, en: bool) -> Vec<String> {
    match row {
        Row::Need(_) => vec![say(en, "Pode seguir.").into(), say(en, "Vou olhar e volto aqui.").into(), say(en, "Me explica melhor?").into()],
        Row::Done(_) => vec![say(en, "Pode fechar.").into(), say(en, "Falta algo?").into()],
        Row::Stuck(s) => s.who.as_ref().map(|w| brief::remind_text(w, en)).into_iter().chain([say(en, "Ainda precisa disso?").to_string()]).collect(),
    }
}

/// An item's stamp: its icon and word.
pub fn stamp(did: Did, en: bool) -> (Icon, &'static str) {
    match did {
        Did::Done => (Icon::Check, say(en, "concluída")),
        Did::Snoozed => (Icon::Clock, say(en, "adiada")),
        Did::Kept => (Icon::X, say(en, "mantida aberta")),
        Did::Replied | Did::Reminded => (Icon::CornerDownRight, say(en, "respondida")),
    }
}

impl Focus {
    /// "Triar agora": the queue as it is now (what needs you, then what looks done, then what is stuck). None: empty.
    pub fn start(view: &str, b: &Brief, gone: &[String], today: NaiveDate) -> Option<Focus> {
        let keys: Vec<String> = brief::triage_rows(b, gone).iter().map(|r| r.key().to_string()).collect();
        if keys.is_empty() {
            return None;
        }
        Some(Focus {
            view: view.into(),
            brief: std::rc::Rc::new(b.clone()),
            keys,
            at: 0,
            did: vec![],
            receipts: vec![],
            held: vec![],
            snooze: Snooze::Closed,
            month: today.with_day(1).unwrap_or(today),
            replying: false,
            text: String::new(),
            sending: false,
            error: None,
            leave_at: None,
            field_h: 0.0,
        })
    }

    /// The item on screen.
    pub fn row(&self) -> Option<Row<'_>> {
        brief::row(&self.brief, self.keys.get(self.at)?)
    }

    /// The item after the one on screen (its thread is read ahead).
    pub fn next_row(&self) -> Option<Row<'_>> {
        brief::row(&self.brief, self.keys.get(self.at + 1)?)
    }

    /// What you did to item `i` here.
    pub fn did_at(&self, i: usize) -> Option<Did> {
        let k = self.keys.get(i)?;
        self.did.iter().rev().find(|(x, _)| x == k).map(|(_, d)| *d)
    }

    /// To item `i` (‹ ›, the dots, J/K): the reply and the menu close. False: there is none, or it is on screen.
    pub fn go(&mut self, i: usize) -> bool {
        if i >= self.keys.len() || i == self.at {
            return false;
        }
        self.at = i;
        self.fresh();
        true
    }

    /// A new item starts clean.
    fn fresh(&mut self) {
        self.replying = false;
        self.text.clear();
        self.snooze = Snooze::Closed;
        self.error = None;
    }

    /// E (Done), S (Snoozed, `until`) or M (Kept, only on a "parece concluída"): the item leaves the queue, and goes on to
    /// the next one still open. False: it was handled already, or M on another kind.
    pub fn settle(&mut self, did: Did, until: Option<i64>, now: Instant) -> bool {
        let Some(row) = self.row() else { return false };
        if self.did_at(self.at).is_some() || (did == Did::Kept && !matches!(row, Row::Done(_))) {
            return false;
        }
        let (book, thread, key) = (row.book().to_string(), row.thread().to_string(), row.key().to_string());
        let op = match did {
            Did::Done => Op::Done(vec![DoneRow { book, thread, refs: if let Row::Need(n) = row { n.refs.clone() } else { vec![] } }]),
            Did::Kept => Op::Keep { book, thread },
            Did::Snoozed => Op::Snooze { book, thread, until: until.unwrap_or_default() },
            Did::Replied | Did::Reminded => return false,
        };
        let receipt = Receipt { until: until.filter(|_| did == Did::Snoozed), ..Receipt::new(&key, row.title(), did) };
        self.receipts.push(receipt);
        self.held.push((key.clone(), op));
        self.did.push((key, did));
        self.error = None;
        self.advance(now);
        true
    }

    /// Your reply to `key` went: it leaves the queue, and the triage goes on when it is the one on screen.
    pub fn replied(&mut self, key: &str, now: Instant) {
        let Some(row) = brief::row(&self.brief, key) else { return };
        self.receipts.push(Receipt::new(key, row.title(), Did::Replied));
        self.did.push((key.into(), Did::Replied));
        if self.keys.get(self.at).is_some_and(|k| k == key) {
            self.advance(now);
        }
    }

    fn advance(&mut self, now: Instant) {
        let did: Vec<String> = self.did.iter().map(|(k, _)| k.clone()).collect();
        match next_open(&self.keys, self.at, |k| !did.iter().any(|d| d == k)) {
            Some(j) => {
                self.at = j;
                self.fresh();
            }
            None => {
                self.fresh();
                self.leave_at = Some(now + LEAVE);
            }
        }
    }

    /// A key: `tomorrow` and `monday` are Adiar's 9:00s.
    pub fn key(&mut self, k: FKey, tomorrow: i64, monday: i64, now: Instant) -> Effect {
        if self.snooze != Snooze::Closed {
            match k {
                FKey::One if self.snooze == Snooze::Menu => {
                    self.settle(Did::Snoozed, Some(tomorrow), now);
                }
                FKey::Two if self.snooze == Snooze::Menu => {
                    self.settle(Did::Snoozed, Some(monday), now);
                }
                FKey::Three if self.snooze == Snooze::Menu => self.snooze = Snooze::Picking,
                FKey::Esc => self.snooze = Snooze::Closed,
                _ => {}
            }
            return Effect::None;
        }
        if self.replying {
            if k == FKey::Esc {
                self.replying = false;
                self.text.clear();
            }
            return Effect::None;
        }
        let open = self.did_at(self.at).is_none() && self.leave_at.is_none();
        match k {
            FKey::Esc => return Effect::Exit,
            FKey::Enter => return Effect::Open,
            FKey::J | FKey::Right => {
                self.go(self.at + 1);
            }
            FKey::K | FKey::Left => {
                if let Some(i) = self.at.checked_sub(1) {
                    self.go(i);
                }
            }
            FKey::E if open => {
                self.settle(Did::Done, None, now);
            }
            FKey::M if open => {
                self.settle(Did::Kept, None, now);
            }
            FKey::S if open => self.snooze = Snooze::Menu,
            FKey::R if open => {
                self.replying = true;
                return Effect::Reply;
            }
            _ => {}
        }
        Effect::None
    }

    /// Leaving: what it did, for the summary and the snackbar.
    pub fn exit(self, en: bool) -> Exit {
        let held_keys: Vec<String> = self.held.iter().map(|(k, _)| k.clone()).collect();
        let (held_receipts, receipts): (Vec<Receipt>, Vec<Receipt>) = self.receipts.into_iter().partition(|r| held_keys.contains(&r.key) && r.did != Did::Replied);
        let all: Vec<Receipt> = held_receipts.iter().chain(&receipts).cloned().collect();
        let text = triage_text(brief::receipt_counts(&all), en);
        let mut ops: Vec<Op> = self.held.into_iter().map(|(_, op)| op).collect();
        let op = match ops.len() {
            0 => None,
            1 => ops.pop(),
            _ => Some(Op::Many(ops)),
        };
        Exit { text, gone: receipts.iter().map(|r| r.key.clone()).collect(), receipts, held_keys, held_receipts, op }
    }
}

// ---- drawing ----

fn galley(ui: &egui::Ui, text: impl Into<String>, font: egui::FontId, color: Color32, width: f32, rows: usize) -> std::sync::Arc<egui::Galley> {
    let mut job = LayoutJob::simple(text.into(), font, color, width.max(1.0));
    if rows > 0 {
        job.wrap.max_rows = rows;
    }
    ui.fonts_mut(|f| f.layout_job(job))
}

fn line(ui: &egui::Ui, text: impl Into<String>, font: egui::FontId, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = LayoutJob::simple_singleline(text.into(), font, color);
    job.wrap = TextWrapping::truncate_at_width(width.max(1.0));
    ui.fonts_mut(|f| f.layout_job(job))
}

/// A key cap (web KBD_CLASS): bordered, 11 px.
fn kbd(ui: &egui::Ui, at: egui::Pos2, k: &str, p: &Palette) -> f32 {
    let g = ui.painter().layout_no_wrap(k.into(), ds::font(ds::text::XS2.size, ds::weight::REGULAR), p.muted_fg);
    let w = (g.size().x + 8.0).max(16.0);
    let r = Rect::from_min_size(pos2(at.x, at.y - 8.0), vec2(w, 16.0));
    ui.painter().rect_stroke(r, radius::SM - 2.0, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    ui.painter().galley(r.center() - g.size() / 2.0, g, p.muted_fg);
    w
}

/// A ghost button with a key cap before its word (web Button ghost sm + kbd), its left at `x`, centred on `cy`.
#[allow(clippy::too_many_arguments)]
fn key_button(ui: &mut egui::Ui, x: f32, cy: f32, k: &str, label: &str, quiet: bool, enabled: bool, id: &str, hits: &mut crate::probe::Hits, p: &Palette) -> (Rect, bool) {
    let color = if quiet { p.muted_fg } else { p.foreground };
    let lg = ui.painter().layout_no_wrap(label.into(), ds::font(ds::META + 1.0, ds::weight::MEDIUM), color);
    let kw = (ui.painter().layout_no_wrap(k.into(), ds::font(ds::text::XS2.size, ds::weight::REGULAR), color).size().x + 8.0).max(16.0);
    let r = Rect::from_min_size(pos2(x, cy - 16.0), vec2(10.0 + kw + 6.0 + lg.size().x + 10.0, 32.0));
    let resp = ui.interact(r, Id::new(("triage_key", id)), if enabled { Sense::click() } else { Sense::hover() });
    let resp = if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
    ui.scope(|ui| {
        if !enabled {
            ui.multiply_opacity(0.5);
        }
        if resp.hovered() && enabled {
            ui.painter().rect_filled(r, radius::CONTROL, p.accent);
        }
        kbd(ui, pos2(r.left() + 10.0, r.center().y), k, p);
        ui.painter().galley(pos2(r.left() + 10.0 + kw + 6.0, r.center().y - lg.size().y / 2.0), lg, color);
    });
    hits.insert(format!("triage_key_{id}"), r);
    (r, resp.clicked() && enabled)
}

/// A round 28 px icon button (web IconButton icon-sm rounded-full).
fn round(ui: &mut egui::Ui, center: egui::Pos2, icon: Icon, enabled: bool, id: &str, tip: &str, p: &Palette) -> (Rect, bool) {
    let r = Rect::from_center_size(center, Vec2::splat(28.0));
    let resp = ui.interact(r, Id::new(("triage_round", id)), if enabled { Sense::click() } else { Sense::hover() });
    if enabled && resp.hovered() {
        ui.painter().circle_filled(r.center(), 14.0, p.accent);
    }
    let c = if enabled { p.muted_fg } else { p.muted_fg.gamma_multiply(0.4) };
    icons::paint(ui.painter(), Rect::from_center_size(r.center(), Vec2::splat(16.0)), icon, 16.0, c);
    let clicked = enabled && resp.on_hover_text(tip).clicked();
    (r, clicked)
}

/// A small uppercase label (web LABEL: 11 px, 500, muted).
fn label(ui: &egui::Ui, at: egui::Pos2, text: &str, p: &Palette) -> f32 {
    let g = ui.painter().layout_no_wrap(text.to_uppercase(), ds::font(11.0, ds::weight::MEDIUM), p.muted_fg);
    let h = g.size().y;
    ui.painter().galley(at, g, p.muted_fg);
    h
}

impl App {
    /// The focus mode over the room and its sidebar (`surface`: the room's card, the rail stays beside it), while it is
    /// open. Drawn before the sidebar and the room, so its keys are taken first.
    pub(crate) fn triage_focus(&mut self, ctx: &egui::Context, surface: Rect, p: &Palette) {
        let Some(mut f) = self.brief.focus.take() else { return };
        let en = crate::i18n::english();
        let now = Instant::now();
        let now_ms = crate::live_ui::now_ms();
        if !self.in_smart() {
            // the rail took you elsewhere: it ends as Esc does
            self.triage_exit(ctx, f, None);
            return;
        }
        if let Some(t) = f.leave_at {
            if now >= t {
                self.triage_exit(ctx, f, None);
                return;
            }
            ctx.request_repaint_after(t - now);
        }
        let local = chrono::Local::now();
        let (tomorrow, monday) = (brief::tomorrow_at9(local), monday_at9(local));
        let field_id = Id::new("triage_reply_field");
        let mut effect = Effect::None;
        let mut send = false;
        // the keys: its own while it is open, before the chat and the sidebar's lists see them; never under a dialog
        let blocked = self.nav.dialog.is_some() || self.acts.confirm.is_some() || self.nav.search.open || ctx.memory(|m| m.top_modal_layer()).is_some();
        // the reply closed (Esc, or the item went on after it was sent): the cursor leaves its field
        if !f.replying && ctx.memory(|m| m.has_focus(field_id)) {
            ctx.memory_mut(|m| m.surrender_focus(field_id));
        }
        if !blocked {
            let typing = ctx.memory(|m| m.has_focus(field_id));
            if typing {
                // Enter sends and goes on, Shift+Enter breaks the line, Esc cancels
                if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) {
                    send = true;
                } else if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                    f.key(FKey::Esc, tomorrow, monday, now);
                    ctx.memory_mut(|m| m.surrender_focus(field_id));
                }
            } else {
                let keys = [
                    (egui::Key::E, FKey::E),
                    (egui::Key::S, FKey::S),
                    (egui::Key::R, FKey::R),
                    (egui::Key::M, FKey::M),
                    (egui::Key::J, FKey::J),
                    (egui::Key::K, FKey::K),
                    (egui::Key::ArrowLeft, FKey::Left),
                    (egui::Key::ArrowRight, FKey::Right),
                    (egui::Key::Enter, FKey::Enter),
                    (egui::Key::Escape, FKey::Esc),
                    (egui::Key::Num1, FKey::One),
                    (egui::Key::Num2, FKey::Two),
                    (egui::Key::Num3, FKey::Three),
                ];
                // with the menu open, the menu keeps ↑ ↓ and Enter; its 1 2 3 and Esc are ours
                let menu = f.snooze != Snooze::Closed;
                let pressed = ctx.input_mut(|i| keys.into_iter().find(|(k, mine)| (!menu || matches!(mine, FKey::One | FKey::Two | FKey::Three | FKey::Esc)) && i.consume_key(egui::Modifiers::NONE, *k)).map(|(_, m)| m));
                if let Some(k) = pressed {
                    effect = f.key(k, tomorrow, monday, now);
                }
            }
        }
        // the thread of the item on screen and of the next one; the Agora paragraphs of the whole queue (one request)
        let queue: Vec<(String, String)> = f.keys.iter().filter_map(|k| brief::row(&f.brief, k)).map(|r| (r.book().to_string(), r.thread().to_string())).collect();
        self.brief.preview.want_peeks(&queue, ctx);
        if let Some(r) = f.row() {
            self.brief.preview.want(r.book(), r.thread(), r.room(), ctx);
        }
        if let Some(r) = f.next_row() {
            self.brief.preview.want(r.book(), r.thread(), r.room(), ctx);
        }
        let mut open = matches!(effect, Effect::Open);
        if effect == Effect::Reply {
            ctx.memory_mut(|m| m.request_focus(field_id));
        }
        let mut leave = effect == Effect::Exit;
        egui::Area::new(Id::new("triage_focus"))
            .order(egui::Order::Middle)
            .fixed_pos(surface.min)
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_clip_rect(surface);
                // the whole room's card: nothing under it answers the pointer
                let (rect, _) = ui.allocate_exact_size(surface.size(), Sense::click());
                let edge = ds::elevation::edge(ds::is_dark(ctx), ds::colors(ctx));
                for s in ds::elevation::surface(rect, radius::SURFACE, p.background, None, &edge) {
                    ui.painter().add(s);
                }
                self.hits.insert("triage_focus".into(), rect);
                // ---- the top: Triagem · ‹ dots › k de n · esc Sair ----
                let head = Rect::from_min_size(rect.min, vec2(rect.width(), 52.0));
                ui.painter().hline(head.x_range(), head.bottom(), Stroke::new(1.0, p.border));
                icons::paint(ui.painter(), Rect::from_center_size(pos2(head.left() + 24.0, head.center().y), Vec2::splat(16.0)), Icon::Inbox, 16.0, p.muted_fg);
                let tg = ui.painter().layout_no_wrap(say(en, "Triagem").into(), ds::font(13.0, ds::weight::REGULAR), p.muted_fg);
                ui.painter().galley(pos2(head.left() + 40.0, head.center().y - tg.size().y / 2.0), tg, p.muted_fg);
                {
                    let n = f.keys.len();
                    let pos = sayf(en, "{i} de {n}", &[("i", &(f.at + 1).to_string()), ("n", &n.to_string())]);
                    let pg = ui.painter().layout_no_wrap(pos, ds::font(13.0, ds::weight::REGULAR), p.muted_fg);
                    let dot_w = ((head.width() - 480.0) / n.max(1) as f32 - 4.0).clamp(6.0, 20.0);
                    let dots_w = n as f32 * (dot_w + 4.0) - 4.0;
                    let total = 28.0 + 10.0 + dots_w + 10.0 + pg.size().x + 10.0 + 28.0;
                    let mut x = head.center().x - total / 2.0;
                    let cy = head.center().y;
                    let (r, prev) = round(ui, pos2(x + 14.0, cy), Icon::ChevronLeft, f.at > 0, "prev", say(en, "Anterior (K)"), p);
                    self.hits.insert("triage_prev".into(), r);
                    if prev {
                        f.go(f.at - 1);
                    }
                    x += 38.0;
                    let mut go_to = None;
                    for i in 0..n {
                        let hit = Rect::from_min_size(pos2(x, cy - 6.0), vec2(dot_w, 12.0));
                        let resp = ui.interact(hit, Id::new(("triage_dot", i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                        let c = if i == f.at {
                            p.foreground
                        } else if f.did_at(i).is_some() {
                            p.muted_fg
                        } else if resp.hovered() {
                            p.subtle_fg
                        } else {
                            p.accent
                        };
                        ui.painter().rect_filled(Rect::from_center_size(hit.center(), vec2(dot_w, 4.0)), radius::FULL, c);
                        if resp.clicked() {
                            go_to = Some(i);
                        }
                        x += dot_w + 4.0;
                    }
                    self.hits.insert("triage_dots".into(), Rect::from_min_max(pos2(x - dots_w - 4.0, cy - 6.0), pos2(x - 4.0, cy + 6.0)));
                    if let Some(i) = go_to {
                        f.go(i);
                    }
                    x += 6.0;
                    let pr = Rect::from_min_size(pos2(x, cy - pg.size().y / 2.0), pg.size());
                    ui.painter().galley(pr.min, pg, p.muted_fg);
                    self.hits.insert("triage_position".into(), pr);
                    x += pr.width() + 10.0;
                    let (r, next) = round(ui, pos2(x + 14.0, cy), Icon::ChevronRight, f.at + 1 < n, "next", say(en, "Próxima (J)"), p);
                    self.hits.insert("triage_next".into(), r);
                    if next {
                        f.go(f.at + 1);
                    }
                }
                {
                    // esc Sair
                    let lg = ui.painter().layout_no_wrap(say(en, "Sair").into(), ds::font(ds::META, ds::weight::REGULAR), p.muted_fg);
                    let kw = (ui.painter().layout_no_wrap("esc".into(), ds::font(ds::text::XS2.size, ds::weight::REGULAR), p.muted_fg).size().x + 8.0).max(16.0);
                    let w = 8.0 + kw + 6.0 + lg.size().x + 8.0;
                    let r = Rect::from_min_size(pos2(head.right() - 12.0 - w, head.center().y - 12.0), vec2(w, 24.0));
                    let resp = ui.interact(r, Id::new("triage_exit"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                    if resp.hovered() {
                        ui.painter().rect_filled(r, radius::CONTROL, p.accent);
                    }
                    kbd(ui, pos2(r.left() + 8.0, r.center().y), "esc", p);
                    ui.painter().galley(pos2(r.left() + 8.0 + kw + 6.0, r.center().y - lg.size().y / 2.0), lg, p.muted_fg);
                    self.hits.insert("triage_exit".into(), r);
                    leave |= resp.clicked();
                }
                let body = Rect::from_min_max(pos2(rect.left(), head.bottom() + 1.0), rect.max);
                let aside_w = ASIDE_W.min(body.width() * 0.45);
                let aside = Rect::from_min_max(pos2(body.right() - aside_w, body.top()), body.max);
                let main = Rect::from_min_max(body.min, pos2(aside.left(), body.bottom()));
                ui.painter().vline(aside.left(), aside.y_range(), Stroke::new(1.0, p.border));
                let brief = f.brief.clone();
                let Some(row) = f.keys.get(f.at).and_then(|k| brief::row(&brief, k)) else { return };
                let did = f.did_at(f.at);
                let (book, thread, title) = (row.book().to_string(), row.thread().to_string(), row.title().to_string());
                // ---- the item ----
                let foot_h = 48.0;
                let item_area = Rect::from_min_max(main.min, pos2(main.right(), main.bottom() - foot_h));
                let mut item_ui = ui.new_child(egui::UiBuilder::new().max_rect(item_area).id_salt(("triage_item", f.at)));
                egui::ScrollArea::vertical().id_salt(("triage_item_scroll", f.at)).auto_shrink(false).show(&mut item_ui, |ui| {
                    let w = (item_area.width() - 80.0).min(ITEM_W);
                    let x0 = item_area.center().x - w / 2.0;
                    ui.add_space(32.0);
                    // the room and what to do, and the stamp of what you did here
                    let (hr, _) = ui.allocate_exact_size(vec2(item_area.width(), 20.0), Sense::hover());
                    let tile = Rect::from_center_size(pos2(x0 + 8.0, hr.center().y), Vec2::splat(16.0));
                    let icon = self.rooms.iter().find(|x| x.room_id == book).and_then(|x| x.icon);
                    crate::avatar::paint_room(ctx, ui.painter(), tile, row.room(), 4.0, icon.map(|ic| (book.as_str(), ic)));
                    let hg = line(ui, format!("{} · {}", row.room(), place(row, now_ms, en)), ds::font(12.0, ds::weight::REGULAR), p.muted_fg, w - 24.0 - 140.0);
                    let hx = tile.right() + 8.0;
                    let hw = hg.size().x;
                    ui.painter().galley(pos2(hx, hr.center().y - hg.size().y / 2.0), hg, p.muted_fg);
                    if let Some(d) = did {
                        let (ic, word) = stamp(d, en);
                        let sg = ui.painter().layout_no_wrap(word.into(), ds::font(12.0, ds::weight::MEDIUM), p.foreground);
                        let sr = Rect::from_min_size(pos2(hx + hw + 8.0, hr.center().y - 10.0), vec2(6.0 + 12.0 + 4.0 + sg.size().x + 8.0, 20.0));
                        ui.painter().rect_filled(sr, radius::SM, p.secondary);
                        icons::paint(ui.painter(), Rect::from_center_size(pos2(sr.left() + 12.0, sr.center().y), Vec2::splat(12.0)), ic, 12.0, p.foreground);
                        ui.painter().galley(pos2(sr.left() + 22.0, sr.center().y - sg.size().y / 2.0), sg, p.foreground);
                        self.hits.insert("triage_stamp".into(), sr);
                    }
                    ui.add_space(18.0);
                    // the title: a click opens the thread (Cecília)
                    let tg = galley(ui, title.clone(), ds::font(20.0, ds::weight::SEMIBOLD), p.foreground, w, 3);
                    let (tr, _) = ui.allocate_exact_size(vec2(item_area.width(), tg.size().y), Sense::hover());
                    let trect = Rect::from_min_size(pos2(x0, tr.top()), tg.size());
                    let tresp = ui.interact(trect, Id::new("triage_title"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(say(en, "Abrir a thread"));
                    ui.painter().galley(trect.min, tg.clone(), p.foreground);
                    if tresp.hovered() {
                        for r in &tg.rows {
                            let y = trect.top() + r.rect().bottom() - 2.0;
                            ui.painter().hline(trect.left() + r.rect().left()..=trect.left() + r.rect().right(), y, Stroke::new(1.0, p.foreground));
                        }
                    }
                    self.hits.insert("triage_title".into(), trect);
                    open |= tresp.clicked();
                    ui.add_space(18.0);
                    // Resumo da thread
                    let (lr, _) = ui.allocate_exact_size(vec2(item_area.width(), 16.0), Sense::hover());
                    label(ui, pos2(x0, lr.top()), say(en, "Resumo da thread"), p);
                    ui.add_space(8.0);
                    let peek = self.brief.preview.peek(&book, &thread);
                    let text = summary(row, peek.and_then(|k| k.summary.as_deref()), en);
                    let mut job = LayoutJob::default();
                    job.append(&text, 0.0, TextFormat { line_height: Some(23.0), ..TextFormat::simple(ds::font(15.0, ds::weight::REGULAR), p.foreground) });
                    job.wrap.max_width = w;
                    let sg = ui.fonts_mut(|f| f.layout_job(job));
                    let (sr, _) = ui.allocate_exact_size(vec2(item_area.width(), sg.size().y), Sense::hover());
                    ui.painter().galley(pos2(x0, sr.top()), sg, p.foreground);
                    self.hits.insert("triage_summary".into(), Rect::from_min_size(pos2(x0, sr.top()), vec2(w, sr.height())));
                    // Arquivos: the pull requests the thread names, its files
                    if let Some(k) = peek.filter(|k| !k.prs.is_empty() || !k.files.is_empty()) {
                        ui.add_space(18.0);
                        let (lr, _) = ui.allocate_exact_size(vec2(item_area.width(), 16.0), Sense::hover());
                        label(ui, pos2(x0, lr.top()), say(en, "Arquivos"), p);
                        ui.add_space(8.0);
                        let chips: Vec<(Icon, String, String, Option<String>)> = k
                            .prs
                            .iter()
                            .map(|pr| (Icon::Branch, format!("{}#{}", pr.repo, pr.n), say(en, "Pull request").to_string(), Some(pr.url.clone())))
                            .chain(k.files.iter().map(|fl| (Icon::File, String::new(), fl.name.clone(), None)))
                            .collect();
                        let cw = (w - 10.0) / 2.0;
                        for (i, pair) in chips.chunks(2).enumerate() {
                            let (rr, _) = ui.allocate_exact_size(vec2(item_area.width(), 56.0), Sense::hover());
                            for (j, (ic, top, name, url)) in pair.iter().enumerate() {
                                let cr = Rect::from_min_size(pos2(x0 + j as f32 * (cw + 10.0), rr.top()), vec2(cw, 56.0));
                                let resp = ui.interact(cr, Id::new(("triage_chip", i, j)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                                for s in ds::elevation::surface(cr, 12.0, if resp.hovered() { p.accent } else { p.card }, None, &edge) {
                                    ui.painter().add(s);
                                }
                                if top.is_empty() {
                                    icons::paint(ui.painter(), Rect::from_center_size(pos2(cr.left() + 22.0, cr.center().y), Vec2::splat(16.0)), *ic, 16.0, p.muted_fg);
                                    let ng = line(ui, name.clone(), ds::body(ds::weight::REGULAR), p.foreground, cw - 50.0);
                                    ui.painter().galley(pos2(cr.left() + 38.0, cr.center().y - ng.size().y / 2.0), ng, p.foreground);
                                } else {
                                    icons::paint(ui.painter(), Rect::from_center_size(pos2(cr.left() + 20.0, cr.top() + 18.0), Vec2::splat(12.0)), *ic, 12.0, p.muted_fg);
                                    let tg = line(ui, top.clone(), ds::font(12.0, ds::weight::REGULAR), p.muted_fg, cw - 44.0);
                                    ui.painter().galley(pos2(cr.left() + 30.0, cr.top() + 18.0 - tg.size().y / 2.0), tg, p.muted_fg);
                                    let ng = line(ui, name.clone(), ds::body(ds::weight::MEDIUM), p.foreground, cw - 28.0);
                                    ui.painter().galley(pos2(cr.left() + 14.0, cr.top() + 38.0 - ng.size().y / 2.0), ng, p.foreground);
                                }
                                self.hits.insert(format!("triage_chip_{}", i * 2 + j), cr);
                                if resp.clicked() {
                                    match url {
                                        Some(u) => crate::md::click(u.clone()),
                                        // a file opens in its thread (the room's viewer)
                                        None => open = true,
                                    }
                                }
                            }
                            ui.add_space(10.0);
                        }
                    }
                    ui.add_space(24.0);
                });
                // ---- the keys under the item ----
                let foot = Rect::from_min_max(pos2(main.left(), main.bottom() - foot_h), main.max);
                ui.painter().hline(foot.x_range(), foot.top(), Stroke::new(1.0, p.border));
                let cy = foot.center().y;
                let free = did.is_none() && f.leave_at.is_none();
                let mut x = foot.left() + 12.0;
                let mut s_rect = None;
                let mut buttons: Vec<(&str, &str, FKey, bool)> = vec![("E", "Concluir", FKey::E, false), ("S", "Adiar", FKey::S, false), ("R", "Responder", FKey::R, false)];
                if matches!(row, Row::Done(_)) {
                    buttons.push(("M", "Manter aberta", FKey::M, true));
                }
                for (k, word, fk, quiet) in buttons {
                    let (r, clicked) = key_button(ui, x, cy, k, say(en, word), quiet, free, k, &mut self.hits, p);
                    if fk == FKey::S {
                        s_rect = Some(r);
                    }
                    x = r.right() + 4.0;
                    if clicked {
                        if fk == FKey::S && f.snooze != Snooze::Closed {
                            f.snooze = Snooze::Closed;
                        } else if f.key(fk, tomorrow, monday, now) == Effect::Reply {
                            ctx.memory_mut(|m| m.request_focus(field_id));
                        }
                    }
                }
                // K J navegar, at the right; an error before it
                {
                    let ng = ui.painter().layout_no_wrap(say(en, "navegar").into(), ds::font(12.0, ds::weight::REGULAR), p.muted_fg);
                    let nx = foot.right() - 16.0 - ng.size().x;
                    ui.painter().galley(pos2(nx, cy - ng.size().y / 2.0), ng, p.muted_fg);
                    let jx = nx - 6.0 - 16.0;
                    kbd(ui, pos2(jx, cy), "J", p);
                    kbd(ui, pos2(jx - 4.0 - 16.0, cy), "K", p);
                    if let Some(e) = f.error {
                        let eg = line(ui, say(en, e), ds::font(12.0, ds::weight::REGULAR), p.destructive_text, (jx - 40.0 - x).max(10.0));
                        ui.painter().galley(pos2(jx - 40.0 - eg.size().x, cy - eg.size().y / 2.0), eg, p.destructive_text);
                    }
                }
                // ---- Adiar: Amanhã 9h, Segunda 9h, Escolher… ----
                if let (Some(sr), true) = (s_rect, f.snooze != Snooze::Closed) {
                    let picking = f.snooze == Snooze::Picking;
                    let today = local.date_naive();
                    let mut month = f.month;
                    let shown = crate::ds::menu::Menu::new(Id::new("triage_snooze"), sr).side(crate::ds::float::Side::Top, 4.0).width(if picking { 260.0 } else { 224.0 }).show(ctx, |m| {
                        if picking {
                            crate::broadcast_compose::calendar(m.ui, &mut month, today, None, en, p).and_then(|d| at9(&chrono::Local, d))
                        } else {
                            let mut until = None;
                            for (i, word) in ["Amanhã 9h", "Segunda 9h", "Escolher…"].into_iter().enumerate() {
                                let item = crate::ds::menu::Item::new(say(en, word)).icon(if i == 2 { Icon::Calendar } else { Icon::Clock }).shortcut((i + 1).to_string());
                                let item = if i == 2 { item.keep_open() } else { item };
                                if m.item(item).clicked() {
                                    match i {
                                        0 => until = Some(tomorrow),
                                        1 => until = Some(monday),
                                        _ => f.snooze = Snooze::Picking,
                                    }
                                }
                            }
                            until
                        }
                    });
                    f.month = month;
                    self.hits.insert("triage_snooze".into(), shown.rect);
                    if let Some(until) = shown.inner {
                        f.snooze = Snooze::Closed;
                        f.settle(Did::Snoozed, Some(until), now);
                    } else if shown.close {
                        f.snooze = Snooze::Closed;
                    }
                }
                // ---- the thread, and the reply under it ----
                let chips = if f.replying { suggestions(row, en) } else { vec![] };
                let field_h = f.field_h.max(28.0).min(120.0);
                let box_h = (field_h + 20.0).max(48.0);
                let reply_h = 8.0 + if chips.is_empty() { 0.0 } else { 32.0 } + box_h + if f.replying { 28.0 } else { 0.0 } + 12.0;
                let panel = Rect::from_min_max(pos2(aside.left() + 1.0, aside.top() + 4.0), pos2(aside.right(), aside.bottom() - reply_h));
                self.hits.insert("triage_thread".into(), panel);
                open |= self.triage_thread_ui(ui, panel, &book, &thread, en, p);
                let mut y = panel.bottom() + 8.0;
                let (lx, rx) = (aside.left() + 12.0, aside.right() - 12.0);
                if !chips.is_empty() {
                    let mut cx = lx;
                    for (i, s) in chips.iter().enumerate() {
                        let g = ui.painter().layout_no_wrap(s.clone(), ds::font(12.0, ds::weight::MEDIUM), p.foreground);
                        let r = Rect::from_min_size(pos2(cx, y), vec2(g.size().x + 20.0, 24.0));
                        if r.right() > rx {
                            break;
                        }
                        let resp = ui.interact(r, Id::new(("triage_suggestion", i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                        ui.painter().rect_filled(r, radius::FULL, if resp.hovered() { p.accent } else { p.background });
                        ui.painter().rect_stroke(r, radius::FULL, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                        ui.painter().galley(r.center() - g.size() / 2.0, g, p.foreground);
                        self.hits.insert(format!("triage_suggestion_{i}"), r);
                        if resp.clicked() {
                            f.text = s.clone();
                            ctx.memory_mut(|m| m.request_focus(field_id));
                        }
                        cx = r.right() + 6.0;
                    }
                    y += 32.0;
                }
                let bx = Rect::from_min_max(pos2(lx, y), pos2(rx, y + box_h));
                ui.painter().rect_filled(bx, 12.0, p.muted);
                if f.replying {
                    ui.painter().rect_stroke(bx, 12.0, Stroke::new(1.0, p.muted_fg), egui::StrokeKind::Outside);
                }
                self.hits.insert("triage_reply".into(), bx);
                let field_rect = Rect::from_min_max(pos2(bx.left() + 14.0, bx.top() + 10.0), pos2(bx.right() - 48.0, bx.bottom() - 10.0));
                let mut fu = ui.new_child(egui::UiBuilder::new().max_rect(field_rect).id_salt("triage_reply_ui"));
                let enabled = did.is_none() && !f.sending && f.leave_at.is_none();
                let resp = fu.add_enabled(
                    enabled,
                    egui::TextEdit::multiline(&mut f.text)
                        .id(field_id)
                        .frame(egui::Frame::NONE)
                        .desired_rows(1)
                        .desired_width(field_rect.width())
                        .font(ds::body(ds::weight::REGULAR))
                        .hint_text(egui::RichText::new(say(en, "Responder na thread…")).color(p.subtle_fg)),
                );
                f.field_h = resp.rect.height();
                if resp.has_focus() {
                    f.replying = true;
                }
                let sc = pos2(bx.right() - 24.0, bx.bottom() - 24.0);
                let can = !f.text.trim().is_empty() && !f.sending && did.is_none();
                let sr = Rect::from_center_size(sc, Vec2::splat(32.0));
                let sresp = ui.interact(sr, Id::new("triage_send"), if can { Sense::click() } else { Sense::hover() });
                ui.painter().circle_filled(sc, 16.0, if can { p.primary } else { p.primary.gamma_multiply(0.4) });
                icons::paint(ui.painter(), Rect::from_center_size(sc, Vec2::splat(16.0)), Icon::ArrowUp, 16.0, p.primary_fg);
                self.hits.insert("triage_send".into(), sr);
                send |= can && sresp.on_hover_text(say(en, "Enviar")).clicked();
                if f.replying {
                    let hy = bx.bottom() + 16.0;
                    let w = kbd(ui, pos2(lx, hy), "↵", p);
                    let g = ui.painter().layout_no_wrap(say(en, "enviar e ir pra próxima").into(), ds::font(12.0, ds::weight::REGULAR), p.muted_fg);
                    ui.painter().galley(pos2(lx + w + 6.0, hy - g.size().y / 2.0), g, p.muted_fg);
                    let g = ui.painter().layout_no_wrap(say(en, "cancelar").into(), ds::font(12.0, ds::weight::REGULAR), p.muted_fg);
                    let cx = rx - g.size().x;
                    ui.painter().galley(pos2(cx, hy - g.size().y / 2.0), g, p.muted_fg);
                    let ew = ui.painter().layout_no_wrap("esc".into(), ds::font(ds::text::XS2.size, ds::weight::REGULAR), p.muted_fg).size().x + 8.0;
                    kbd(ui, pos2(cx - 6.0 - ew, hy), "esc", p);
                }
            });
        // the reply: sent now, as you in the thread (the room command `msg`); it goes on when it went
        if send && !f.sending && !f.text.trim().is_empty() && f.did_at(f.at).is_none() {
            if let Some(r) = f.row() {
                let (key, book, thread) = (r.key().to_string(), r.book().to_string(), r.thread().to_string());
                f.sending = true;
                f.error = None;
                self.brief.reply(&key, &book, &thread, f.text.trim().to_string(), ctx);
            }
        }
        if open {
            let target = f.row().map(|r| (r.book().to_string(), r.thread().to_string()));
            self.triage_exit(ctx, f, target);
        } else if leave {
            self.triage_exit(ctx, f, None);
        } else {
            self.brief.focus = Some(f);
        }
    }

    /// Back to the chat (or into the item's thread): the summary shows the receipts and the end in place, and the
    /// snackbar says what was done, with "Desfazer" for what is not sent yet (web exitTriage).
    pub(crate) fn triage_exit(&mut self, ctx: &egui::Context, f: Focus, open: Option<(String, String)>) {
        let en = crate::i18n::english();
        let now = Instant::now();
        let view = f.view.clone();
        let x = f.exit(en);
        let said = !x.receipts.is_empty() || x.op.is_some();
        let undo = x.op.is_some();
        let text = x.text.clone();
        if let Some(v) = self.brief.views.get_mut(&view)
            && let Some(flushed) = v.exit_triage(x, now)
        {
            self.brief.send_pending(&view, flushed, ctx);
        }
        if said {
            self.snack.note(text, undo, now);
            if undo && let Some(s) = self.snack.shown.as_mut() {
                s.retry = Some(crate::snackbar::Retry::Brief(view));
            }
        }
        if let Some((book, thread)) = open {
            self.smart.beside = (thread != "main").then(|| book.clone());
            self.open_room_at(&book, &thread);
        }
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn brief() -> Brief {
        serde_json::from_value(json!({
            "day": "2026-12-23", "at": 0, "name": "Ana",
            "needs": [
                {"key": "r/e1", "book": "r", "room": "Produto", "thread": "e1", "title": "Plano do Q1", "since": 0, "verb": "decide", "who": "chat", "line": "fecho?", "refs": ["a40"]},
                {"key": "r/e2", "book": "r", "room": "Design", "thread": "e2", "title": "Frete", "since": 0, "verb": "approve"}
            ],
            "done": [{"key": "r/e5", "book": "r", "room": "Produto", "thread": "e5", "title": "Review", "since": 0, "proof": "delivered"}],
            "stuck": [{"key": "r/e7", "book": "r", "room": "Produto", "thread": "e7", "title": "Webhook", "since": 0,
                       "who": {"email": "bia@x.test", "name": "Bia", "handle": "bia"}, "line": "troca até sexta?"}],
            "total": {"needs": 2, "done": 1, "stuck": 1}
        }))
        .expect("a brief")
    }

    fn focus() -> Focus {
        Focus::start("room:1", &brief(), &[], NaiveDate::from_ymd_opt(2026, 12, 23).unwrap()).expect("a queue")
    }

    #[test]
    fn the_queue_is_needs_then_done_then_stuck_without_what_left() {
        let f = focus();
        assert_eq!(f.keys, ["r/e1", "r/e2", "r/e5", "r/e7"]);
        let g = Focus::start("v", &brief(), &["r/e1".into(), "r/e2".into(), "r/e5".into(), "r/e7".into()], NaiveDate::default());
        assert!(g.is_none());
    }

    #[test]
    fn next_open_wraps_around_and_says_when_nothing_is_left() {
        let keys: Vec<String> = ["a", "b", "c"].map(String::from).into();
        assert_eq!(next_open(&keys, 0, |_| true), Some(1));
        assert_eq!(next_open(&keys, 2, |_| true), Some(0));
        assert_eq!(next_open(&keys, 1, |k| k == "a"), Some(0));
        assert_eq!(next_open(&keys, 1, |_| false), None);
    }

    #[test]
    fn j_k_and_the_arrows_move_without_wrapping_and_k_does_not_undo() {
        let mut f = focus();
        let now = Instant::now();
        assert_eq!(f.key(FKey::K, 1, 2, now), Effect::None);
        assert_eq!(f.at, 0);
        assert_eq!(f.key(FKey::E, 1, 2, now), Effect::None);
        assert_eq!((f.at, f.did_at(0)), (1, Some(Did::Done)));
        f.key(FKey::Left, 1, 2, now);
        assert_eq!(f.at, 0);
        // the stamp stays; E again does nothing
        f.key(FKey::E, 1, 2, now);
        assert_eq!((f.at, f.held.len()), (0, 1));
        f.key(FKey::Right, 1, 2, now);
        f.key(FKey::J, 1, 2, now);
        f.key(FKey::J, 1, 2, now);
        f.key(FKey::J, 1, 2, now);
        assert_eq!(f.at, 3);
        assert!(!f.go(4));
        assert!(f.go(1));
    }

    #[test]
    fn m_keeps_open_only_a_row_that_looks_done() {
        let mut f = focus();
        let now = Instant::now();
        f.key(FKey::M, 1, 2, now);
        assert_eq!(f.did_at(0), None);
        f.go(2);
        f.key(FKey::M, 1, 2, now);
        assert_eq!(f.did_at(2), Some(Did::Kept));
        assert_eq!(f.held[0].1, Op::Keep { book: "r".into(), thread: "e5".into() });
        // on to the next one still open: the stuck one
        assert_eq!(f.at, 3);
    }

    #[test]
    fn s_opens_the_menu_and_1_2_3_pick_a_time() {
        let mut f = focus();
        let now = Instant::now();
        f.key(FKey::S, 100, 200, now);
        assert_eq!(f.snooze, Snooze::Menu);
        // the other keys wait while the menu is open
        f.key(FKey::E, 100, 200, now);
        assert_eq!(f.did_at(0), None);
        f.key(FKey::Two, 100, 200, now);
        assert_eq!((f.snooze, f.did_at(0), f.at), (Snooze::Closed, Some(Did::Snoozed), 1));
        assert_eq!(f.held[0].1, Op::Snooze { book: "r".into(), thread: "e1".into(), until: 200 });
        f.key(FKey::S, 100, 200, now);
        f.key(FKey::Three, 100, 200, now);
        assert_eq!(f.snooze, Snooze::Picking);
        f.key(FKey::One, 100, 200, now);
        assert_eq!(f.did_at(1), None);
        f.key(FKey::Esc, 100, 200, now);
        assert_eq!(f.snooze, Snooze::Closed);
    }

    #[test]
    fn esc_closes_the_reply_first_then_leaves() {
        let mut f = focus();
        let now = Instant::now();
        assert_eq!(f.key(FKey::R, 1, 2, now), Effect::Reply);
        f.text = "Pode seguir.".into();
        // keys go to the field while you reply
        assert_eq!(f.key(FKey::E, 1, 2, now), Effect::None);
        assert_eq!(f.key(FKey::Esc, 1, 2, now), Effect::None);
        assert!(!f.replying && f.text.is_empty());
        assert_eq!(f.key(FKey::Esc, 1, 2, now), Effect::Exit);
        assert_eq!(f.key(FKey::Enter, 1, 2, now), Effect::Open);
    }

    #[test]
    fn the_last_open_item_leaves_by_itself() {
        let mut f = focus();
        let now = Instant::now();
        for _ in 0..3 {
            f.key(FKey::E, 1, 2, now);
        }
        assert!(f.leave_at.is_none());
        f.replied("r/e7", now);
        assert_eq!(f.leave_at, Some(now + LEAVE));
    }

    #[test]
    fn the_exit_holds_what_was_settled_and_counts_it_all() {
        let mut f = focus();
        let now = Instant::now();
        f.key(FKey::E, 1, 2, now);
        f.key(FKey::S, 1, 2, now);
        f.key(FKey::One, 1, 2, now);
        f.replied("r/e5", now);
        let x = f.exit(false);
        assert_eq!(x.text, "Triagem: 1 concluída, 1 adiada, 1 respondida");
        assert_eq!(x.held_keys, ["r/e1", "r/e2"]);
        assert_eq!(x.gone, ["r/e5"]);
        assert_eq!(x.receipts.len(), 1);
        assert_eq!(x.held_receipts[1].until, Some(1));
        let Some(Op::Many(ops)) = x.op else { panic!("two ops") };
        assert_eq!(ops[0], Op::Done(vec![DoneRow { book: "r".into(), thread: "e1".into(), refs: vec!["a40".into()] }]));
        // nothing done: no op
        assert_eq!(focus().exit(true).op, None);
    }

    #[test]
    fn the_snackbar_text_in_both_languages() {
        let c = Counts { done: 2, snoozed: 0, replied: 0, kept: 1 };
        assert_eq!(triage_text(c, false), "Triagem: 2 concluídas, 1 mantida aberta");
        assert_eq!(triage_text(c, true), "Triage: 2 completed, 1 kept open");
    }

    #[test]
    fn monday_is_never_today() {
        let tz = chrono::FixedOffset::west_opt(3 * 3600).unwrap();
        // Wed 23 Dec 2026 → Mon 28; Mon 28 → Mon 4 Jan
        let wed = tz.with_ymd_and_hms(2026, 12, 23, 15, 0, 0).unwrap();
        assert_eq!(monday_at9(wed), tz.with_ymd_and_hms(2026, 12, 28, 9, 0, 0).unwrap().timestamp_millis());
        let mon = tz.with_ymd_and_hms(2026, 12, 28, 8, 0, 0).unwrap();
        assert_eq!(monday_at9(mon), tz.with_ymd_and_hms(2027, 1, 4, 9, 0, 0).unwrap().timestamp_millis());
        let sun = tz.with_ymd_and_hms(2026, 12, 27, 22, 0, 0).unwrap();
        assert_eq!(monday_at9(sun), tz.with_ymd_and_hms(2026, 12, 28, 9, 0, 0).unwrap().timestamp_millis());
    }

    #[test]
    fn the_summary_is_the_agora_else_the_rows_own_line_and_the_answers_by_kind() {
        let b = brief();
        let need = brief::row(&b, "r/e1").unwrap();
        assert_eq!(summary(need, Some(" Falta a meta. "), false), "Falta a meta.");
        assert_eq!(summary(need, None, false), "chat: fecho?");
        assert_eq!(summary(brief::row(&b, "r/e2").unwrap(), None, false), "Frete");
        assert_eq!(summary(brief::row(&b, "r/e7").unwrap(), Some(""), false), "espera Bia · você: troca até sexta?");
        assert_eq!(suggestions(need, false).len(), 3);
        assert_eq!(suggestions(brief::row(&b, "r/e5").unwrap(), false), ["Pode fechar.", "Falta algo?"]);
        assert_eq!(suggestions(brief::row(&b, "r/e7").unwrap(), false), ["@bia consegue dar uma olhada aqui?", "Ainda precisa disso?"]);
    }
}
