//! "Triar agora" as a focus mode (decocms/chat#1618, #1643, #1648: web TriageFocus.svelte and SmartBrief.svelte; spec
//! chat-ux inbox.triage-focus, mock v8, Pamela in thread 2ab5c1c0): one item at a time over the room and its sidebar,
//! the rail still beside it.
//!
//! - Top: "Triagem" at the left; ‹ "Feito hoje: N · N esperando" › in the middle (a continuous queue: what gets a new
//!   answer while it is open joins it, next, with "voltou: nova resposta"; decocms/chat#1763); "esc Sair" at the right.
//! - Centre: the room and what to do ("Vendas · revisar"), the stamp of what you did ("concluída", "adiada"…), the title
//!   (a click opens the thread), "Resumo da thread" (the thread doc's **Agora:** paragraph from the server, else the
//!   summary's own line) and "Arquivos" (the pull requests the thread names, its files). Under it: E Concluir, S Adiar
//!   (Amanhã 9h 1, Segunda 9h 2, Escolher… 3: a day on the calendar, at 9h), R Responder, D Dispensar (yours only, until
//!   someone needs you; deco.chat thread 732daf8a), M Manter aberta (always there; off, with why, unless the item looks
//!   done), and the quiet line "Dá para voltar a um item com K ou ← e escolher outra ação.". Too narrow for one row,
//!   the keys wrap and the foot grows. A thread that came back says why next to its room ("voltou: …").
//! - Right: the thread (triage_thread.rs: the chat's own rows, read-only, "Abrir a thread"), then "Responder na
//!   thread…": R puts the cursor there, 2-3 short answers show while you reply, Enter sends and goes on, Esc cancels.
//! - Keys: E, S, R, D, M, J/K and ← → (K goes back: the item keeps its stamp, and another action can take its place), ↵
//!   opens the thread, Esc closes the reply or the menu first, then leaves. When nothing open is left, it leaves by itself
//!   (450 ms).
//! - E, S, D and M go to the server at once, as a reply does, with 5 s of "Desfazer" (brief.rs `brief_undo`). The
//!   item gets its stamp and the triage goes on once the server took it; a failure says "Não deu para salvar." on that
//!   item, and it stays open. Another action on a handled item first takes back what the server lets go of: a done
//!   thread opens again (`epic.status doing`), a snooze ends (`until` now); a kept one or a reply stays as it is. A
//!   dismissed one can only still be concluded.
//! - The exit: back to the chat. The summary shows "Tudo em dia" in place when nothing waits, else itself with
//!   "Continuar triagem"; no snackbar.
//!
//! The phone's sheet and its swipe are the web's only (no phone here). The pure parts (`Focus`'s moves, `next_open`,
//! `monday_at9`, `summary`, `suggestions`) are unit-tested below. `DECO_BRIEF=triage|triage-top|
//! triage-done|triage-back|triage-dismiss|triage-snooze|triage-reply|end*` opens it in that state (screenshots
//! `brief-triage*`, `brief-end*`).

use crate::App;
use crate::brief::{self, Brief, Did, DoneRow, Op, OwnedRow, Receipt, Row, say, sayf};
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
    D,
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
    /// One per item handled: its last action.
    receipts: Vec<Receipt>,
    /// E, S, D and M to send now (the app takes them each frame, brief.rs `Briefs::save`).
    pub outbox: Vec<Save>,
    /// The items whose action is on its way: their keys wait for the answer.
    saving: Vec<String>,
    /// The items whose action the server refused: "Não deu para salvar." on them.
    unsaved: Vec<String>,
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
    /// The rows of the queue as the summary had them: one you settled leaves the summary built again, and the triage
    /// still shows it with its stamp.
    rows: std::collections::HashMap<String, OwnedRow>,
    /// Came back with a new answer after you acted on them (brief.rs `came_back`): "voltou: nova resposta".
    pub answered: Vec<String>,
}

/// E, S, D or M on an item, sent at once: its receipt once the server took it.
#[derive(Clone, Debug, PartialEq)]
pub struct Save {
    pub receipt: Receipt,
    pub op: Op,
    /// The item, for its "Desfazer".
    pub row: Option<OwnedRow>,
}

/// What the exit gives the summary (brief.rs `View::exit_triage`): every item handled, as it was left (all sent).
#[derive(Debug, PartialEq)]
pub struct Exit {
    pub gone: Vec<String>,
    pub receipts: Vec<Receipt>,
    /// An action still on its way: its answer reaches the summary (brief.rs `brief_tick`).
    pub waiting: bool,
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
        Did::Dismissed => (Icon::BellOff, say(en, "dispensada até precisar de você")),
    }
}

impl Focus {
    /// "Triar agora": the queue as it is now (what needs you, then what looks done, then what is stuck). None: empty.
    pub fn start(view: &str, b: &Brief, gone: &[String], today: NaiveDate) -> Option<Focus> {
        let queue = brief::triage_rows(b, gone);
        let keys: Vec<String> = queue.iter().map(|r| r.key().to_string()).collect();
        if keys.is_empty() {
            return None;
        }
        let rows = queue.iter().map(|r| (r.key().to_string(), r.owned())).collect();
        Some(Focus {
            view: view.into(),
            brief: std::rc::Rc::new(b.clone()),
            keys,
            at: 0,
            did: vec![],
            receipts: vec![],
            outbox: vec![],
            saving: vec![],
            unsaved: vec![],
            snooze: Snooze::Closed,
            month: today.with_day(1).unwrap_or(today),
            replying: false,
            text: String::new(),
            sending: false,
            error: None,
            leave_at: None,
            field_h: 0.0,
            rows,
            answered: vec![],
        })
    }

    /// The row of a key: the summary's as it is now, else as it was when it joined the queue.
    pub fn row_of(&self, key: &str) -> Option<Row<'_>> {
        brief::row(&self.brief, key).or_else(|| self.rows.get(key).map(|r| r.row()))
    }

    /// The item on screen.
    pub fn row(&self) -> Option<Row<'_>> {
        self.row_of(self.keys.get(self.at)?)
    }

    /// The item after the one on screen (its thread is read ahead).
    pub fn next_row(&self) -> Option<Row<'_>> {
        self.row_of(self.keys.get(self.at + 1)?)
    }

    /// One receipt per item handled here (its last action).
    pub fn receipts(&self) -> &[Receipt] {
        &self.receipts
    }

    /// "N esperando": the items still open, the one on screen included.
    pub fn waiting(&self) -> usize {
        self.keys.iter().filter(|k| !self.did.iter().any(|(d, _)| d == *k)).count()
    }

    /// The summary built again (the continuous queue, web mergeBrief + growQueue): what came back (`back`) is open again
    /// with "voltou: nova resposta", and it and the summary's new rows go right after the item on screen. When nothing
    /// was open and it was about to leave, it stays, on the next one.
    pub fn merge(&mut self, b: &Brief, back: &[String], gone: &[String], now: Instant) {
        self.brief = std::rc::Rc::new(b.clone());
        for k in back {
            self.did.retain(|(d, _)| d != k);
            self.receipts.retain(|r| r.key != *k);
            self.unsaved.retain(|u| u != k);
            if !self.answered.contains(k) {
                self.answered.push(k.clone());
            }
        }
        let rows = brief::triage_rows(b, gone);
        let fresh: Vec<String> = rows.iter().map(|r| r.key().to_string()).filter(|k| !self.keys.contains(k) || back.contains(k)).collect();
        for r in rows.iter().filter(|r| fresh.iter().any(|k| k == r.key())) {
            self.rows.insert(r.key().to_string(), r.owned());
        }
        if fresh.is_empty() {
            return;
        }
        (self.keys, self.at) = brief::grow_queue(&self.keys, self.at, &fresh);
        if self.leave_at.take().is_some() {
            self.advance(now);
        }
    }

    /// "Desfazer" went: the item is open again, on screen.
    pub fn unsettle(&mut self, key: &str) {
        self.did.retain(|(d, _)| d != key);
        self.receipts.retain(|r| r.key != key);
        self.unsaved.retain(|u| u != key);
        if let Some(i) = self.keys.iter().position(|k| k == key) {
            self.at = i;
            self.fresh();
        }
        self.leave_at = None;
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

    /// The item on screen waits for the server (its E, S or M on its way).
    pub fn saving_here(&self) -> bool {
        self.keys.get(self.at).is_some_and(|k| self.saving.contains(k))
    }

    /// "Não deu para salvar." on the item on screen.
    pub fn unsaved_here(&self) -> bool {
        self.keys.get(self.at).is_some_and(|k| self.unsaved.contains(k))
    }

    /// E (Done), S (Snoozed, `until`), D (Dismissed) or M (Kept, only on a "parece concluída") on the item on screen:
    /// into `outbox`, to send now. On a handled item it takes back first what the server lets go of (a done thread opens
    /// again, a snooze ends at `now_ms`). False: the same action again (S may pick another time), M on another kind,
    /// anything but E after D (a dismissal has no way back but its own return; web canSettle), or the item's last action
    /// still on its way.
    pub fn settle(&mut self, did: Did, until: Option<i64>, now_ms: i64) -> bool {
        let Some(row) = self.row() else { return false };
        let prev = self.did_at(self.at);
        let key = row.key().to_string();
        if self.saving.contains(&key)
            || (did == Did::Kept && !matches!(row, Row::Done(_)))
            || (prev == Some(did) && did != Did::Snoozed)
            || (prev == Some(Did::Dismissed) && did != Did::Done)
        {
            return false;
        }
        let (book, thread) = (row.book().to_string(), row.thread().to_string());
        let op = match did {
            Did::Done => Op::Done(vec![DoneRow { book: book.clone(), thread: thread.clone(), refs: if let Row::Need(n) = row { n.refs.clone() } else { vec![] } }]),
            Did::Kept => Op::Keep { book: book.clone(), thread: thread.clone() },
            Did::Snoozed => Op::Snooze { book: book.clone(), thread: thread.clone(), until: until.unwrap_or_default() },
            Did::Dismissed => Op::Dismiss { rows: vec![DoneRow { book: book.clone(), thread: thread.clone(), refs: row.refs() }], via: "triage" },
            Did::Replied | Did::Reminded => return false,
        };
        let back = match prev {
            Some(Did::Done) if thread != "main" => Some(Op::Reopen { book, thread }),
            Some(Did::Snoozed) if did != Did::Snoozed => Some(Op::Snooze { book, thread, until: now_ms }),
            _ => None,
        };
        let op = match back {
            Some(b) => Op::Many(vec![b, op]),
            None => op,
        };
        let receipt = Receipt { until: until.filter(|_| did == Did::Snoozed), ..Receipt::of(row, did, now_ms) };
        let owned = row.owned();
        self.unsaved.retain(|k| *k != key);
        self.saving.push(key);
        self.outbox.push(Save { receipt, op, row: Some(owned) });
        self.snooze = Snooze::Closed;
        self.error = None;
        true
    }

    /// The server's answer to an E, S or M: the item gets its stamp and the triage goes on (when it is the one on
    /// screen); refused, the item stays as it was, with "Não deu para salvar.".
    pub fn saved(&mut self, r: Receipt, ok: bool, now: Instant) {
        self.saving.retain(|k| *k != r.key);
        if !ok {
            self.unsaved.push(r.key);
            return;
        }
        let key = r.key.clone();
        self.did.push((key.clone(), r.did));
        self.receipts.retain(|x| x.key != key);
        self.receipts.push(r);
        if self.keys.get(self.at).is_some_and(|k| *k == key) {
            self.advance(now);
        }
    }

    /// The screenshots' states (brief.rs `preset`): what waits in `outbox` taken as if the server had said yes.
    pub fn all_saved(&mut self, now: Instant) {
        for s in std::mem::take(&mut self.outbox) {
            self.saved(s.receipt, true, now);
        }
    }

    /// Your reply to `key` went: it leaves the queue, and the triage goes on when it is the one on screen.
    pub fn replied(&mut self, key: &str, now: Instant) {
        self.reply_landed(key);
        self.go_on(key, now);
    }

    /// Your reply's copy is in the thread: the item gets "respondida" (the triage stays on it a beat).
    pub fn reply_landed(&mut self, key: &str) {
        let Some(row) = self.row_of(key) else { return };
        let r = Receipt::of(row, Did::Replied, brief::now());
        self.receipts.retain(|x| x.key != key);
        self.receipts.push(r);
        self.did.retain(|(k, _)| k != key);
        self.did.push((key.into(), Did::Replied));
    }

    /// After the beat: on to the next open item, when the replied one is still on screen.
    pub fn go_on(&mut self, key: &str, now: Instant) {
        self.sending = false;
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

    /// A key: `tomorrow` and `monday` are Adiar's 9:00s, `now_ms` the time a snooze taken back ends.
    pub fn key(&mut self, k: FKey, tomorrow: i64, monday: i64, now_ms: i64) -> Effect {
        if self.snooze != Snooze::Closed {
            match k {
                FKey::One if self.snooze == Snooze::Menu => {
                    self.settle(Did::Snoozed, Some(tomorrow), now_ms);
                }
                FKey::Two if self.snooze == Snooze::Menu => {
                    self.settle(Did::Snoozed, Some(monday), now_ms);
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
        // a handled item takes another action too; not while its last one is on its way, nor once the triage leaves
        // a reply on its way: the item's other actions wait for it (web TriageFocus `replying`)
        let open = self.leave_at.is_none() && !self.saving_here() && !self.sending;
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
                self.settle(Did::Done, None, now_ms);
            }
            FKey::D if open => {
                self.settle(Did::Dismissed, None, now_ms);
            }
            FKey::M if open => {
                self.settle(Did::Kept, None, now_ms);
            }
            FKey::S if open && self.did_at(self.at) != Some(Did::Dismissed) => self.snooze = Snooze::Menu,
            FKey::R if open && self.did_at(self.at).is_none() => {
                self.replying = true;
                return Effect::Reply;
            }
            _ => {}
        }
        Effect::None
    }

    /// Leaving: what it did, for the summary.
    pub fn exit(self) -> Exit {
        Exit { gone: self.receipts.iter().map(|r| r.key.clone()).collect(), receipts: self.receipts, waiting: !self.saving.is_empty() }
    }
}

/// A `msg` command's thread.
fn thread_of(cmd: &serde_json::Value) -> String {
    cmd["thread"].as_str().unwrap_or("main").to_string()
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
fn key_button(ui: &mut egui::Ui, x: f32, cy: f32, k: &str, label: &str, quiet: bool, enabled: bool, tip: Option<&str>, id: &str, hits: &mut crate::probe::Hits, p: &Palette) -> (Rect, bool) {
    let color = if quiet { p.muted_fg } else { p.foreground };
    let lg = ui.painter().layout_no_wrap(label.into(), ds::font(ds::META + 1.0, ds::weight::MEDIUM), color);
    let r = Rect::from_min_size(pos2(x, cy - 16.0), vec2(key_button_w(ui, k, label), 32.0));
    let kw = r.width() - 10.0 - 6.0 - lg.size().x - 10.0;
    let resp = ui.interact(r, Id::new(("triage_key", id)), if enabled { Sense::click() } else { Sense::hover() });
    let resp = if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
    let resp = match tip {
        Some(t) => resp.on_hover_text(t),
        None => resp,
    };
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

/// A key button's width: its cap, its word, the padding.
fn key_button_w(ui: &egui::Ui, k: &str, label: &str) -> f32 {
    let lw = ui.painter().layout_no_wrap(label.into(), ds::font(ds::META + 1.0, ds::weight::MEDIUM), Color32::WHITE).size().x;
    let kw = (ui.painter().layout_no_wrap(k.into(), ds::font(ds::text::XS2.size, ds::weight::REGULAR), Color32::WHITE).size().x + 8.0).max(16.0);
    10.0 + kw + 6.0 + lw + 10.0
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
        let field_id = crate::composer::triage_composer_id();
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
                // the room composer has Enter (its @ list, else send and go on) and Shift+Enter; Esc cancels
                if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                    f.key(FKey::Esc, tomorrow, monday, now_ms);
                    ctx.memory_mut(|m| m.surrender_focus(field_id));
                }
            } else {
                let keys = [
                    (egui::Key::E, FKey::E),
                    (egui::Key::S, FKey::S),
                    (egui::Key::R, FKey::R),
                    (egui::Key::D, FKey::D),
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
                    effect = f.key(k, tomorrow, monday, now_ms);
                }
            }
        }
        // the thread of the item on screen and of the next one; the Agora paragraphs of the whole queue (one request)
        let queue: Vec<(String, String)> = f.keys.iter().filter_map(|k| f.row_of(k)).map(|r| (r.book().to_string(), r.thread().to_string())).collect();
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
                    // ‹ Feito hoje: N · N esperando › (a continuous queue: no dots, no "k de n"; decocms/chat#1763)
                    let n = f.keys.len();
                    let done = self.brief.views.get(&f.view).map_or(0, |v| brief::done_today(&v.local.receipts));
                    let mut job = LayoutJob::default();
                    job.append(&sayf(en, "Feito hoje: {n}", &[("n", &done.to_string())]), 0.0, TextFormat::simple(ds::font(13.0, ds::weight::REGULAR), p.foreground));
                    job.append(" · ", 0.0, TextFormat::simple(ds::font(13.0, ds::weight::REGULAR), p.muted_fg));
                    job.append(&sayf(en, "{n} esperando", &[("n", &f.waiting().to_string())]), 0.0, TextFormat::simple(ds::font(13.0, ds::weight::REGULAR), p.muted_fg));
                    let pg = ui.fonts_mut(|fo| fo.layout_job(job));
                    let total = 28.0 + 10.0 + pg.size().x + 10.0 + 28.0;
                    let mut x = head.center().x - total / 2.0;
                    let cy = head.center().y;
                    let (r, prev) = round(ui, pos2(x + 14.0, cy), Icon::ChevronLeft, f.at > 0, "prev", say(en, "Anterior (K)"), p);
                    self.hits.insert("triage_prev".into(), r);
                    if prev {
                        f.go(f.at - 1);
                    }
                    x += 38.0;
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
                let rows_kept = f.keys.get(f.at).and_then(|k| f.row_of(k)).map(|r| r.owned());
                let Some(kept) = rows_kept else { return };
                let row = kept.row();
                let did = f.did_at(f.at);
                let (book, thread, title) = (row.book().to_string(), row.thread().to_string(), row.title().to_string());
                // ---- the keys under the item, laid out first: E S R D M and the quiet line, in rows when narrow ----
                // a handled item takes another action (not the one it has; S may pick another time; after D only E), not
                // a reply
                let free = f.leave_at.is_none() && !f.saving_here() && !f.sending;
                let is_done = matches!(row, Row::Done(_));
                let keep_tip = if is_done { say(en, "Manter aberta (M)") } else { say(en, "M só vale para o que parece concluída") };
                let buttons: [(&str, &str, FKey, bool, Option<&str>); 5] = [
                    ("E", "Concluir", FKey::E, false, None),
                    ("S", "Adiar", FKey::S, false, None),
                    ("R", "Responder", FKey::R, false, None),
                    ("D", "Dispensar", FKey::D, false, Some(say(en, "Sai do seu Inbox e volta quando alguém precisar de você"))),
                    ("M", "Manter aberta", FKey::M, true, Some(keep_tip)),
                ];
                let widths: Vec<f32> = buttons.iter().map(|(k, word, ..)| key_button_w(ui, k, say(en, word))).collect();
                let room_w = main.width() - 24.0;
                let rows = crate::actions::wrap_rows(&widths, room_w, 4.0);
                let last_w: f32 = rows.last().map_or(0.0, |r| widths[r.clone()].iter().sum::<f32>() + 4.0 * (r.len().max(1) - 1) as f32);
                let hint_text = f.error.or(f.unsaved_here().then_some("Não deu para salvar."));
                // the quiet line, whole: at the right of the last row when it fits there, else on its own row(s)
                let hint_shown = match hint_text {
                    Some(e) => say(en, e),
                    None => say(en, "Dá para voltar a um item com K ou ← e escolher outra ação."),
                };
                let hint_font = ds::font(12.0, ds::weight::REGULAR);
                let hint_w = ui.fonts_mut(|fo| fo.layout_no_wrap(hint_shown.to_string(), hint_font.clone(), p.muted_fg)).size().x;
                let hint_alone = room_w - last_w - 16.0 < hint_w;
                let hint_h = if hint_alone {
                    ui.fonts_mut(|fo| fo.layout(hint_shown.to_string(), hint_font.clone(), p.muted_fg, room_w)).size().y
                } else {
                    0.0
                };
                let foot_h = 8.0 + 40.0 * rows.len() as f32 + if hint_alone { (hint_h + 22.0).max(40.0) } else { 0.0 };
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
                    // a thread that came back: "↶ voltou: nova resposta" (back with a new answer while you triage), or
                    // "↶ voltou: seu agent pede ok", while it is open here
                    let answered = f.answered.iter().any(|k| k == row.key());
                    let reason = match row {
                        _ if answered => Some(say(en, "nova resposta")),
                        Row::Need(n) => n.back.as_deref().and_then(|b| brief::back_text(b, en)),
                        _ => None,
                    };
                    if let (Some(reason), None) = (reason, did) {
                        let cg = line(ui, format!("{}: {reason}", say(en, "voltou")), ds::font(11.0, ds::weight::REGULAR), p.link, (x0 + w - (hx + hw + 8.0) - 21.0).max(10.0));
                        let pill = Rect::from_min_size(pos2(hx + hw + 8.0, hr.center().y - 8.0), vec2(cg.size().x + 21.0, 16.0));
                        ui.painter().rect_filled(pill, radius::FULL, p.link.gamma_multiply(0.15));
                        icons::paint(ui.painter(), Rect::from_center_size(pos2(pill.left() + 9.5, pill.center().y), Vec2::splat(11.0)), Icon::ReplyBack, 11.0, p.link);
                        ui.painter().galley(pos2(pill.left() + 16.0, pill.center().y - cg.size().y / 2.0), cg, p.link);
                        self.hits.insert("triage_back".into(), pill);
                    }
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
                let mut s_rect = None;
                let mut x = foot.left() + 12.0;
                let mut cy = foot.top() + 4.0 + 20.0;
                for (ri, range) in rows.iter().enumerate() {
                    (x, cy) = (foot.left() + 12.0, foot.top() + 4.0 + 20.0 + 40.0 * ri as f32);
                    for &(k, word, fk, quiet, tip) in &buttons[range.clone()] {
                        let enabled = free
                            && match fk {
                                FKey::E => did != Some(Did::Done),
                                FKey::S => did != Some(Did::Dismissed),
                                FKey::D => did != Some(Did::Dismissed),
                                FKey::M => is_done && did != Some(Did::Kept) && did != Some(Did::Dismissed),
                                FKey::R => did.is_none(),
                                _ => true,
                            };
                        let (r, clicked) = key_button(ui, x, cy, k, say(en, word), quiet, enabled, tip, k, &mut self.hits, p);
                        if fk == FKey::S {
                            s_rect = Some(r);
                        }
                        x = r.right() + 4.0;
                        if clicked {
                            if fk == FKey::S && f.snooze != Snooze::Closed {
                                f.snooze = Snooze::Closed;
                            } else if f.key(fk, tomorrow, monday, now_ms) == Effect::Reply {
                                ctx.memory_mut(|m| m.request_focus(field_id));
                            }
                        }
                    }
                }
                // the quiet line at the right of the last row (its own row when there is no room), or the error there
                {
                    let color = if hint_text.is_some() { p.destructive_text } else { p.muted_fg };
                    let hr = if hint_alone {
                        let hg = ui.fonts_mut(|fo| fo.layout(hint_shown.to_string(), hint_font.clone(), color, room_w));
                        let at = pos2(foot.left() + 12.0, cy + 20.0 + ((hint_h + 22.0).max(40.0) - hg.size().y) / 2.0);
                        let hr = Rect::from_min_size(at, hg.size());
                        ui.painter().galley(hr.min, hg, color);
                        hr
                    } else {
                        let hg = line(ui, hint_shown, hint_font.clone(), color, foot.right() - 12.0 - x - 12.0);
                        let hr = Rect::from_min_size(pos2(foot.right() - 12.0 - hg.size().x, cy - hg.size().y / 2.0), hg.size());
                        ui.painter().galley(hr.min, hg, color);
                        hr
                    };
                    self.hits.insert("triage_hint".into(), hr);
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
                        f.settle(Did::Snoozed, Some(until), now_ms);
                    } else if shown.close {
                        f.snooze = Snooze::Closed;
                    }
                }
                // ---- the thread, and the reply under it ----
                let chips = if f.replying { suggestions(row, en) } else { vec![] };
                // the room's composer, as tall as it drew last frame (it grows with the text and its files)
                let box_h = f.field_h.max(56.0).min(aside.height() * 0.5);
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
                self.hits.insert("triage_reply".into(), bx);
                // R: the room's own composer for the item's room and thread (its @ list, # rooms, emoji, files), as
                // "Nova thread" binds it (decocms/chat#1677; Pamela m7815, m7825)
                let enabled = did.is_none() && !f.sending && f.leave_at.is_none();
                if let Some(r) = f.row() {
                    let (book, thread) = (r.book().to_string(), r.thread().to_string());
                    let mut cu = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(bx.min, pos2(rx, aside.bottom()))).id_salt("triage_reply_ui"));
                    if !enabled {
                        cu.disable();
                    }
                    f.field_h = self.triage_composer(&mut cu, &book, &thread, bx, &mut f.text, p);
                }
                if ctx.memory(|m| m.has_focus(field_id)) {
                    f.replying = true;
                }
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
        // the reply: the room's optimistic send (outbox.rs): in the thread at once, "respondida" once its copy is there
        send |= std::mem::take(&mut self.brief.reply_send);
        if send && !f.sending && f.did_at(f.at).is_none() {
            self.triage_reply_send(&mut f, ctx);
        }
        if let Some(retry) = self.brief.reply_retry.take() {
            self.triage_reply_retry(&mut f, retry, ctx);
        }
        self.triage_reply_wait(&mut f, now, ctx);
        self.brief.reply_scope = f.row().map(|r| (r.book().to_string(), r.thread().to_string()));
        // E, S and M: sent now; the item gets its stamp once the server took it (brief.rs `brief_tick`)
        for s in std::mem::take(&mut f.outbox) {
            self.brief.save(&f.view, s, ctx);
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

    /// The room composer (composer.rs `composer`) drawn as the triage's reply, for `book`'s thread `thread`: that room
    /// in the open room's place, the reply's draft, files and suggestions in the composer's, for this one drawing; all
    /// of it put back after (as new_thread.rs `new_thread_composer`). Its @ list is the room's members (the open room's
    /// copy, else the one read before; a room not read yet is read now). Returns the height it took.
    pub(crate) fn triage_composer(&mut self, ui: &mut egui::Ui, book: &str, thread: &str, host: Rect, text: &mut String, p: &Palette) -> f32 {
        // the thread's messages as read (the triage's preview) give the @ list its names
        let seen = self.brief.preview.room(book, thread);
        let picked = match &self.room {
            Some(r) if r.room_id == book => None,
            _ => {
                let cached = self.cache.list().iter().find(|r| r.room_id == book).map(|r| (r.title.clone(), r.members.clone()));
                if cached.is_none() && self.brief.reply_warm.insert(book.to_string()) {
                    self.tx.send(crate::Cmd::Warm(vec![book.to_string()])).ok();
                }
                let (title, mut members) = cached.unwrap_or_default();
                for m in seen.iter().flat_map(|s| s.members.iter()) {
                    if !members.contains(m) {
                        members.push(m.clone());
                    }
                }
                let messages = seen.map(|s| s.messages).unwrap_or_default();
                Some(Some(crate::api::Room { room_id: book.to_string(), title, members, messages, ..Default::default() }))
            }
        };
        let mut comp = self.brief.reply_comp.take().unwrap_or_else(crate::composer::Composer::triage);
        // the @ list opens above the field, over the thread (the field is at the card's foot)
        comp.suggestions = crate::composer::Suggestions::Panel(host);
        std::mem::swap(&mut self.comp, &mut comp);
        std::mem::swap(&mut self.draft, text);
        let reply = self.acts.reply.take();
        let error = self.error.take();
        let focus = std::mem::take(&mut self.focus_composer);
        let room_id = std::mem::replace(&mut self.room_id, Some(book.to_string()));
        let open = picked.map(|r| std::mem::replace(&mut self.room, r.map(std::sync::Arc::new)));
        let top = ui.cursor().top();
        (self.launching, self.triage_composing) = (true, true);
        self.composer(ui, p);
        (self.launching, self.triage_composing) = (false, false);
        let h = ui.min_rect().bottom() - top;
        if let Some(open) = open {
            self.room = open;
        }
        self.room_id = room_id;
        (self.error, self.acts.reply, self.focus_composer) = (error, reply, focus);
        std::mem::swap(&mut self.draft, text);
        std::mem::swap(&mut self.comp, &mut comp);
        self.brief.reply_comp = Some(comp);
        h
    }

    /// An upload of the triage reply's composer (its ids from TRIAGE_UPLOADS).
    pub(crate) fn triage_uploaded(&mut self, id: u64, r: Result<serde_json::Value, String>) {
        if let Some(c) = self.brief.reply_comp.as_mut() {
            c.uploaded(id, r);
        }
    }

    /// Enter or ↑ in the reply: the room's optimistic send (outbox.rs, web composer/outbox.ts). The message is at the
    /// end of the thread at once, faded with "enviando…"; the item's other actions wait; it goes as the person by
    /// `room.command msg` with its client_id.
    fn triage_reply_send(&mut self, f: &mut Focus, ctx: &egui::Context) {
        let Some(r) = f.row() else { return };
        let (key, book, thread) = (r.key().to_string(), r.book().to_string(), r.thread().to_string());
        let comp = self.brief.reply_comp.get_or_insert_with(crate::composer::Composer::triage);
        let text = comp.composed(&f.text).trim().to_string();
        let Some(files) = comp.ready_files() else {
            comp.error = Some(crate::outbox::error_text("attachments-pending"));
            return;
        };
        if text.is_empty() && files.is_empty() {
            return;
        }
        let item = crate::outbox::Item::new(&thread, &text, files, None);
        let (cmd, client) = (item.command(), item.client_id.clone());
        self.outbox.push(&book, item);
        comp.sent();
        f.text.clear();
        (f.sending, f.error) = (true, None);
        self.brief.reply_wait = Some(brief::ReplyWait { key, book: book.clone(), thread, client, acked: None, landed: None });
        // scripted runs never post (screenshots): DECO_REPLY_DEMO=failed is the room's no at once; =sent its yes, with
        // the thread's copy of it (the triage then holds on "respondida"); else it stays "enviando…"
        if std::env::var("DECO_BRIEF").is_ok_and(|b| b.starts_with("triage-reply")) || self.probe.is_some() {
            let client = self.brief.reply_wait.as_ref().map(|w| w.client.clone()).unwrap_or_default();
            match std::env::var("DECO_REPLY_DEMO").as_deref() {
                Ok("failed") => {
                    self.outbox.answer(&client, Err("failed".into()), Instant::now());
                    (f.sending, self.brief.reply_wait) = (false, None);
                }
                Ok("sent") => {
                    let room = self.brief.preview.room(&book, &thread_of(&cmd));
                    let copy = room.and_then(|r| self.unsent_rows(&r, &thread_of(&cmd)).into_iter().last()).map(|(mut m, _)| {
                        m.id = crate::triage_thread::ID_SHIFT * 2;
                        m
                    });
                    if let Some(m) = copy {
                        self.brief.preview.echo(&book, &thread_of(&cmd), m);
                    }
                    if let Some(w) = self.brief.reply_wait.as_mut() {
                        w.acked = Some(Instant::now());
                    }
                }
                _ => {}
            }
            return;
        }
        self.brief.reply(&book, cmd, ctx);
    }

    /// "Tentar de novo" on the reply's failed row: the same `msg` (its client_id), and the wait again.
    fn triage_reply_retry(&mut self, f: &mut Focus, (book, cmd): (String, serde_json::Value), ctx: &egui::Context) {
        let Some(r) = f.row().filter(|r| r.book() == book && cmd["thread"].as_str() == Some(r.thread())) else { return };
        let (key, thread) = (r.key().to_string(), r.thread().to_string());
        let client = cmd["client_id"].as_str().unwrap_or_default().to_string();
        (f.sending, f.error) = (true, None);
        self.brief.reply_wait = Some(brief::ReplyWait { key, book: book.clone(), thread, client, acked: None, landed: None });
        self.brief.reply(&book, cmd, ctx);
    }

    /// The reply the server took: once the thread's copy (same client_id) is read, it takes the sending row's place, the
    /// item gets "respondida", and after REPLY_BEAT the triage goes on (web TriageFocus + triageReply.ts).
    fn triage_reply_wait(&mut self, f: &mut Focus, now: Instant, ctx: &egui::Context) {
        let Some(mut w) = self.brief.reply_wait.clone() else { return };
        if let (Some(acked), None) = (w.acked, w.landed) {
            let me = self.me_email();
            if let Some(ms) = self.brief.preview.messages(&w.book, &w.thread) {
                self.outbox.settle(&w.book, ms, &me);
            }
            // no copy in time (a re-read that failed): the server took it, so it counts
            if self.outbox.has(&w.client) && now.saturating_duration_since(acked) >= brief::REPLY_COPY_WAIT {
                self.outbox.discard_sent(&w.client);
            }
            if !self.outbox.has(&w.client) {
                w.landed = Some(now);
                f.reply_landed(&w.key);
                // "Feito hoje" counts it at once; a reply has no "Desfazer", and the one before it goes
                if let (Some(v), Some(r)) = (self.brief.views.get_mut(&f.view), f.receipts().iter().find(|r| r.key == w.key)) {
                    v.triage_receipt(r.clone());
                }
                self.brief.undo = None;
                self.brief.refresh_soon();
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(250));
            }
        }
        match w.landed {
            Some(t) if now >= t + brief::REPLY_BEAT && std::env::var("DECO_REPLY_DEMO").as_deref() != Ok("sent") => {
                self.brief.reply_wait = None;
                f.go_on(&w.key, now);
            }
            Some(t) => {
                ctx.request_repaint_after(t + brief::REPLY_BEAT - now);
                self.brief.reply_wait = Some(w);
            }
            None => self.brief.reply_wait = Some(w),
        }
    }

    /// Back to the chat (or into the item's thread): the summary shows the receipts and the end in place. Everything
    /// went already; no snackbar (no "Desfazer" at the end: Pamela, m7349).
    pub(crate) fn triage_exit(&mut self, ctx: &egui::Context, f: Focus, open: Option<(String, String)>) {
        let view = f.view.clone();
        self.brief.reply_scope = None;
        self.brief.reply_wait = None;
        let b = f.brief.clone();
        let x = f.exit();
        if let Some(v) = self.brief.views.get_mut(&view) {
            v.exit_triage(&b, x);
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

    /// The key, then the server's yes to what it sent.
    fn press(f: &mut Focus, k: FKey, tomorrow: i64, monday: i64) -> Effect {
        let e = f.key(k, tomorrow, monday, 50);
        f.all_saved(Instant::now());
        e
    }

    #[test]
    fn j_k_and_the_arrows_move_without_wrapping_and_k_does_not_undo() {
        let mut f = focus();
        assert_eq!(press(&mut f, FKey::K, 1, 2), Effect::None);
        assert_eq!(f.at, 0);
        assert_eq!(press(&mut f, FKey::E, 1, 2), Effect::None);
        assert_eq!((f.at, f.did_at(0)), (1, Some(Did::Done)));
        press(&mut f, FKey::Left, 1, 2);
        assert_eq!(f.at, 0);
        // the stamp stays; E again sends nothing
        f.key(FKey::E, 1, 2, 50);
        assert!(f.outbox.is_empty());
        assert_eq!((f.at, f.did_at(0)), (0, Some(Did::Done)));
        press(&mut f, FKey::Right, 1, 2);
        press(&mut f, FKey::J, 1, 2);
        press(&mut f, FKey::J, 1, 2);
        press(&mut f, FKey::J, 1, 2);
        assert_eq!(f.at, 3);
        assert!(!f.go(4));
        assert!(f.go(1));
    }

    #[test]
    fn e_s_and_m_go_out_at_once_and_stamp_only_once_the_server_took_them() {
        let mut f = focus();
        let now = Instant::now();
        f.key(FKey::E, 1, 2, 50);
        let done = Op::Done(vec![DoneRow { book: "r".into(), thread: "e1".into(), refs: vec!["a40".into()] }]);
        assert_eq!(f.outbox.iter().map(|s| s.op.clone()).collect::<Vec<_>>(), [done]);
        // on its way: no stamp yet, the item stays, its keys wait
        assert_eq!((f.at, f.did_at(0), f.saving_here()), (0, None, true));
        f.key(FKey::S, 1, 2, 50);
        assert_eq!((f.snooze, f.outbox.len()), (Snooze::Closed, 1));
        let s = f.outbox.pop().unwrap();
        f.saved(s.receipt, true, now);
        assert_eq!((f.at, f.did_at(0), f.saving_here()), (1, Some(Did::Done), false));
    }

    #[test]
    fn a_refused_action_says_so_on_its_item_and_leaves_it_open() {
        let mut f = focus();
        let now = Instant::now();
        f.key(FKey::E, 1, 2, 50);
        let s = f.outbox.pop().unwrap();
        f.saved(s.receipt, false, now);
        assert_eq!((f.at, f.did_at(0), f.unsaved_here(), f.saving_here()), (0, None, true, false));
        // still open: E again goes, and the error leaves
        f.key(FKey::E, 1, 2, 50);
        assert_eq!((f.outbox.len(), f.unsaved_here()), (1, false));
        // a refusal that comes back after you moved on: on that item, not on the one on screen
        f.go(1);
        let s = f.outbox.pop().unwrap();
        f.saved(s.receipt, false, now);
        assert!(!f.unsaved_here());
        f.go(0);
        assert!(f.unsaved_here());
    }

    #[test]
    fn back_on_a_handled_item_another_action_takes_back_what_the_server_lets_go() {
        let mut f = focus();
        // e1 done, then K and Adiar: it opens again, then snoozes
        press(&mut f, FKey::E, 1, 2);
        press(&mut f, FKey::K, 1, 2);
        f.key(FKey::S, 100, 200, 50);
        f.key(FKey::Two, 100, 200, 50);
        let snooze = |until| Op::Snooze { book: "r".into(), thread: "e1".into(), until };
        assert_eq!(f.outbox[0].op, Op::Many(vec![Op::Reopen { book: "r".into(), thread: "e1".into() }, snooze(200)]));
        f.all_saved(Instant::now());
        assert_eq!(f.did_at(0), Some(Did::Snoozed));
        // snoozed, then another time: only the new time; then E: the snooze ends now, then done
        f.go(0);
        f.key(FKey::S, 100, 200, 50);
        f.key(FKey::One, 100, 200, 50);
        assert_eq!(f.outbox[0].op, snooze(100));
        f.all_saved(Instant::now());
        f.go(0);
        f.key(FKey::E, 1, 2, 50);
        let done = Op::Done(vec![DoneRow { book: "r".into(), thread: "e1".into(), refs: vec!["a40".into()] }]);
        assert_eq!(f.outbox[0].op, Op::Many(vec![snooze(50), done]));
        f.all_saved(Instant::now());
        // a kept one: Concluir needs nothing taken back; R is for an open item only
        f.go(2);
        press(&mut f, FKey::M, 1, 2);
        f.go(2);
        assert_eq!(f.key(FKey::R, 1, 2, 50), Effect::None);
        f.key(FKey::E, 1, 2, 50);
        assert_eq!(f.outbox[0].op, Op::Done(vec![DoneRow { book: "r".into(), thread: "e5".into(), refs: vec![] }]));
        f.all_saved(Instant::now());
        // one receipt per item, its last action
        let x = f.exit();
        assert_eq!(x.receipts.iter().map(|r| (r.key.as_str(), r.did)).collect::<Vec<_>>(), [("r/e1", Did::Done), ("r/e5", Did::Done)]);
    }

    #[test]
    fn a_reply_on_its_way_holds_the_item_then_respondida_stays_a_beat_before_going_on() {
        let mut f = focus();
        let now = Instant::now();
        // sent: the item's other actions wait (web TriageFocus `replying`)
        f.sending = true;
        f.key(FKey::E, 1, 2, 50);
        assert!(f.did_at(0).is_none() && f.saving.is_empty(), "E waits while the reply goes");
        // the thread's copy came: "respondida", still on the item
        f.reply_landed("r/e1");
        assert_eq!(f.did_at(0), Some(Did::Replied));
        assert_eq!((f.at, f.sending), (0, true));
        // after the beat: on to the next open item, the actions back
        f.go_on("r/e1", now);
        assert_eq!((f.at, f.sending), (1, false));
        assert_eq!(f.receipts.iter().filter(|r| r.did == Did::Replied).count(), 1);
    }

    #[test]
    fn a_refused_reply_gets_no_stamp_and_the_actions_come_back() {
        let mut f = focus();
        f.sending = true;
        // brief_tick on the room's no: sending off, nothing stamped
        f.sending = false;
        assert!(f.did_at(0).is_none());
        press(&mut f, FKey::E, 1, 2);
        assert_eq!(f.did_at(0), Some(Did::Done));
    }

    #[test]
    fn d_dismisses_privately_and_after_it_only_e_is_left() {
        let mut f = focus();
        f.key(FKey::D, 1, 2, 50);
        let dismiss = |thread: &str, refs: Vec<String>| Op::Dismiss { rows: vec![DoneRow { book: "r".into(), thread: thread.into(), refs }], via: "triage" };
        assert_eq!(f.outbox[0].op, dismiss("e1", vec!["a40".into()]));
        f.all_saved(Instant::now());
        assert_eq!((f.did_at(0), f.at), (Some(Did::Dismissed), 1));
        // back on it: S, M and D again send nothing; E concludes it
        f.go(0);
        for k in [FKey::S, FKey::D, FKey::M] {
            f.key(k, 1, 2, 50);
        }
        assert_eq!((f.outbox.len(), f.snooze), (0, Snooze::Closed));
        f.key(FKey::E, 1, 2, 50);
        assert_eq!(f.outbox[0].op, Op::Done(vec![DoneRow { book: "r".into(), thread: "e1".into(), refs: vec!["a40".into()] }]));
        f.all_saved(Instant::now());
        // D on a concluded item opens it again first; on a snoozed one, the snooze ends first
        f.go(0);
        f.key(FKey::D, 1, 2, 50);
        assert_eq!(f.outbox[0].op, Op::Many(vec![Op::Reopen { book: "r".into(), thread: "e1".into() }, dismiss("e1", vec!["a40".into()])]));
        f.all_saved(Instant::now());
        f.go(1);
        f.key(FKey::S, 100, 200, 50);
        f.key(FKey::One, 100, 200, 50);
        f.all_saved(Instant::now());
        f.go(1);
        f.key(FKey::D, 1, 2, 50);
        assert_eq!(f.outbox[0].op, Op::Many(vec![Op::Snooze { book: "r".into(), thread: "e2".into(), until: 50 }, dismiss("e2", vec![])]));
        assert_eq!(stamp(Did::Dismissed, false).1, "dispensada até precisar de você");
    }

    #[test]
    fn m_keeps_open_only_a_row_that_looks_done() {
        let mut f = focus();
        press(&mut f, FKey::M, 1, 2);
        assert!(f.outbox.is_empty());
        assert_eq!(f.did_at(0), None);
        f.go(2);
        f.key(FKey::M, 1, 2, 50);
        assert_eq!(f.outbox[0].op, Op::Keep { book: "r".into(), thread: "e5".into() });
        f.all_saved(Instant::now());
        assert_eq!(f.did_at(2), Some(Did::Kept));
        // on to the next one still open: the stuck one
        assert_eq!(f.at, 3);
    }

    #[test]
    fn s_opens_the_menu_and_1_2_3_pick_a_time() {
        let mut f = focus();
        press(&mut f, FKey::S, 100, 200);
        assert_eq!(f.snooze, Snooze::Menu);
        // the other keys wait while the menu is open
        press(&mut f, FKey::E, 100, 200);
        assert_eq!(f.did_at(0), None);
        f.key(FKey::Two, 100, 200, 50);
        assert_eq!(f.outbox[0].op, Op::Snooze { book: "r".into(), thread: "e1".into(), until: 200 });
        f.all_saved(Instant::now());
        assert_eq!((f.snooze, f.did_at(0), f.at), (Snooze::Closed, Some(Did::Snoozed), 1));
        press(&mut f, FKey::S, 100, 200);
        press(&mut f, FKey::Three, 100, 200);
        assert_eq!(f.snooze, Snooze::Picking);
        press(&mut f, FKey::One, 100, 200);
        assert_eq!(f.did_at(1), None);
        press(&mut f, FKey::Esc, 100, 200);
        assert_eq!(f.snooze, Snooze::Closed);
    }

    #[test]
    fn esc_closes_the_reply_first_then_leaves() {
        let mut f = focus();
        assert_eq!(f.key(FKey::R, 1, 2, 50), Effect::Reply);
        f.text = "Pode seguir.".into();
        // keys go to the field while you reply
        assert_eq!(f.key(FKey::E, 1, 2, 50), Effect::None);
        assert!(f.outbox.is_empty());
        assert_eq!(f.key(FKey::Esc, 1, 2, 50), Effect::None);
        assert!(!f.replying && f.text.is_empty());
        assert_eq!(f.key(FKey::Esc, 1, 2, 50), Effect::Exit);
        assert_eq!(f.key(FKey::Enter, 1, 2, 50), Effect::Open);
    }

    #[test]
    fn the_last_open_item_leaves_by_itself() {
        let mut f = focus();
        let now = Instant::now();
        for _ in 0..3 {
            press(&mut f, FKey::E, 1, 2);
        }
        assert!(f.leave_at.is_none());
        f.replied("r/e7", now);
        assert_eq!(f.leave_at, Some(now + LEAVE));
    }

    #[test]
    fn the_exit_hands_the_summary_every_item_handled_with_nothing_left_to_send() {
        let mut f = focus();
        let now = Instant::now();
        press(&mut f, FKey::E, 1, 2);
        f.key(FKey::S, 1, 2, 50);
        press(&mut f, FKey::One, 1, 2);
        f.replied("r/e5", now);
        let x = f.exit();
        assert_eq!(x.gone, ["r/e1", "r/e2", "r/e5"]);
        assert_eq!(x.receipts[1].until, Some(1));
        let mut v = crate::brief::View::default();
        v.exit_triage(&brief(), x);
        // e7 still waits: no "Tudo em dia", the summary with "Continuar triagem"
        assert!(!v.local.end);
        assert_eq!(v.local.receipts.len(), 3);
        // nothing done: no end
        let mut v = crate::brief::View::default();
        v.exit_triage(&brief(), focus().exit());
        assert!(!v.local.end);
        // everything handled: "Tudo em dia"
        let mut f = focus();
        for _ in 0..4 {
            press(&mut f, FKey::E, 1, 2);
        }
        let mut v = crate::brief::View::default();
        v.exit_triage(&brief(), f.exit());
        assert!(v.local.end);
    }

    #[test]
    fn the_queue_grows_with_what_came_back_and_new_rows_next_and_stays_when_it_was_leaving() {
        let mut f = focus();
        let now = Instant::now();
        // e1 done (an ask a40 then); on e2 now
        press(&mut f, FKey::E, 1, 2);
        assert_eq!(f.at, 1);
        // built again: e1 has a new ask, and a new row e9 joined
        let mut b = brief();
        b.needs[0].refs.push("a41".into());
        b.needs.push(serde_json::from_value(json!({"key": "r/e9", "book": "r", "room": "Vendas", "thread": "e9", "title": "Novo", "since": 0, "verb": "reply"})).unwrap());
        let mut v = crate::brief::View::default();
        for r in f.receipts() {
            v.triage_receipt(r.clone());
        }
        v.merge(&brief());
        let back = v.merge(&b).expect("a newer summary");
        assert_eq!(back, ["r/e1"]);
        f.merge(&b, &back, &v.local.gone, now);
        // both right after the item on screen; e1 open again with "voltou: nova resposta"
        assert_eq!(f.keys, ["r/e2", "r/e1", "r/e9", "r/e5", "r/e7"]);
        assert_eq!((f.at, f.did_at(1), f.answered.as_slice()), (0, None, &["r/e1".to_string()][..]));
        assert_eq!(f.waiting(), 5);
        // everything handled: it was leaving; a new row keeps it open, on that row
        let mut f = focus();
        for _ in 0..4 {
            press(&mut f, FKey::E, 1, 2);
        }
        assert!(f.leave_at.is_some());
        let mut b = brief();
        b.stuck.push(serde_json::from_value(json!({"key": "r/e8", "book": "r", "room": "Produto", "thread": "e8", "title": "Outra", "since": 0})).unwrap());
        let gone: Vec<String> = f.keys.clone();
        f.merge(&b, &[], &gone, now);
        assert!(f.leave_at.is_none());
        assert_eq!(f.row().map(|r| r.key()), Some("r/e8"));
        // a settled row that left the summary still shows with its stamp
        let empty: Brief = serde_json::from_value(json!({"day": "d", "at": 0, "needs": [], "done": [], "stuck": [], "total": {"needs": 0, "done": 0, "stuck": 0}})).unwrap();
        f.merge(&empty, &[], &gone, now);
        f.go(0);
        assert_eq!((f.row().map(|r| r.title().to_string()), f.did_at(0)), (Some("Plano do Q1".into()), Some(Did::Done)));
    }

    #[test]
    fn an_undo_opens_the_item_again_on_screen() {
        let mut f = focus();
        press(&mut f, FKey::E, 1, 2);
        press(&mut f, FKey::D, 1, 2);
        assert_eq!(f.at, 2);
        // the save carries its row, for "Desfazer"
        f.key(FKey::M, 1, 2, 50);
        assert_eq!(f.outbox[0].row.as_ref().map(|r| r.row().key().to_string()), Some("r/e5".into()));
        f.all_saved(Instant::now());
        f.unsettle("r/e1");
        assert_eq!((f.at, f.did_at(0), f.leave_at), (0, None, None));
        assert_eq!(f.receipts().iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["r/e2", "r/e5"]);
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
