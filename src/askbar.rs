//! Your Claude's questions in the composer's place (web `web/features/composer/ComposerAsk.svelte`, `AskInput.svelte`
//! and the pill of `Composer.svelte`), and the same one-click answer on a ⏸ message's own buttons (web
//! `PermissionAsk.svelte`). What a question says and which ones wait is asks.rs; here is the state between frames
//! (`Bar`), its drawing (`bar_ui`, no App: the tests click it), and what a choice sends (`Plan`, one job, in order).
//!
//! A click approves a command that runs on someone's computer, so: everything the hook sent is on screen first, one
//! choice is one answer (nothing is taken while one is on its way, a retry is the same send), a rule that failed
//! approves nothing, and a request that just took the composer's place takes no key or click for `GUARD` (you were
//! typing, or clicking the composer).

use crate::asks::{self, Ask, Input, Rule, State};
use crate::ds::button::{Button, Size, Variant};
use crate::ds::tooltip::DsTooltip;
use crate::ds::{self, radius};
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::jobs::{self, Job};
use crate::probe::Hits;
use crate::theme::Palette;
use crate::{App, Cmd, View};
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Align2, Color32, FontFamily, FontId, Frame, Key, Margin, Rect, Sense, Stroke, Vec2, pos2, vec2};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// How long a request that just appeared takes no click, and how long the keyboard must rest before its keys count.
const GUARD: Duration = Duration::from_millis(400);

// ---- what a choice sends ----

/// An answer to one question: its message, its thread, the text, and the id a retry repeats.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub id: i64,
    pub thread: String,
    pub text: String,
    pub client_id: String,
}

impl Answer {
    fn command(&self) -> Value {
        json!({"t": "msg", "thread": self.thread, "text": self.text, "files": [], "reply_to": self.id, "client_id": self.client_id, "sent_via": crate::actions::SENT_VIA})
    }
}

/// What one choice asks of the room, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Plan {
    /// The answers, one by one: the first that fails stops the rest.
    Answers(Vec<Answer>),
    /// "Aprovar sempre": the rule, and only once the room has it, the approval (None: kept for "Enviar tudo").
    Always(i64, Rule, Option<Answer>),
    /// The x or Esc: these questions closed without an answer.
    Dismiss(Vec<i64>),
}

/// What became of a plan.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    /// The questions the room took (answered or closed).
    pub done: Vec<i64>,
    /// The question whose rule was made and whose approval is kept, not sent.
    pub ruled: Option<i64>,
    pub failed: Option<&'static str>,
}

const NOT_SENT: &str = "Não deu pra enviar. Tente de novo.";
const NO_RULE: &str = "Não deu pra criar a regra. Tente de novo.";
const NOT_CLOSED: &str = "Não deu pra fechar. Tente de novo.";

impl Plan {
    /// What its failure says when nothing of it went (no session).
    fn failure(&self) -> &'static str {
        match self {
            Plan::Answers(_) => NOT_SENT,
            Plan::Always(..) => NO_RULE,
            Plan::Dismiss(_) => NOT_CLOSED,
        }
    }

    /// Sends it with `send` (one room command at a time, true when the room took it).
    pub fn run(&self, mut send: impl FnMut(Value) -> bool) -> Outcome {
        let mut out = Outcome::default();
        match self {
            Plan::Answers(list) => {
                for a in list {
                    if !send(a.command()) {
                        out.failed = Some(NOT_SENT);
                        break;
                    }
                    out.done.push(a.id);
                }
            }
            Plan::Always(id, rule, answer) => {
                if !send(rule.command("approveRule.add")) {
                    out.failed = Some(NO_RULE); // no rule, no approval
                    return out;
                }
                match answer {
                    Some(a) if send(a.command()) => out.done.push(a.id),
                    Some(_) => out.failed = Some(NOT_SENT),
                    None => out.ruled = Some(*id),
                }
            }
            Plan::Dismiss(ids) => {
                for id in ids {
                    if send(json!({"t": "ask.dismiss", "id": id})) {
                        out.done.push(*id);
                    } else {
                        out.failed = Some(NOT_CLOSED);
                    }
                }
            }
        }
        out
    }
}

// ---- the state of one thread's requests ----

/// Which tab of several requests is on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Ask(i64),
    Review,
}

/// A row of the request on screen (web ComposerAsk `rows`).
#[derive(Clone, Debug, PartialEq)]
enum Row {
    /// The option at this index.
    Option(usize),
    /// "Aprovar sempre para …", right after Aprovar.
    Always,
    /// "Outra coisa…": the composer takes over.
    Other,
}

fn rows(a: &Ask) -> Vec<Row> {
    let mut list: Vec<Row> = (0..a.choices.options.len()).map(Row::Option).collect();
    if let Some(at) = a.choices.options.iter().position(|o| o == "Aprovar").filter(|_| a.rule.is_some() && !a.choices.multi) {
        list.insert(at + 1, Row::Always);
    }
    list.push(Row::Other);
    list
}

/// An option's label: a permission's come from the hook in Portuguese; what is sent stays in it.
fn option_label(o: &str) -> &str {
    match o {
        "Aprovar" => tr("Aprovar"),
        "Negar" => tr("Negar"),
        o => o,
    }
}

/// What the person did on the request this frame.
#[derive(Clone, Debug, PartialEq)]
enum Did {
    Choose(usize),
    Focus(i32),
    Go(Tab),
    Step(i32),
    /// A multi-select's "Enviar" / "Próxima".
    Confirm,
    SendAll,
    Dismiss,
}

/// What `Bar::apply` leaves for the App to do.
#[derive(Clone, Debug, PartialEq)]
enum Effect {
    Send(Plan),
    /// The composer answers this question, starting from this text (a multi-select's picks).
    Type(i64, String),
}

/// One thread's requests between frames.
#[derive(Debug, Default)]
pub struct Bar {
    tab: Option<Tab>,
    /// The row ↑↓ are on (Enter picks it).
    focus: usize,
    /// A multi-select's picks, by question.
    picked: HashMap<i64, Vec<usize>>,
    /// Several questions: the answers kept for "Enviar tudo".
    answers: HashMap<i64, String>,
    /// One client id per question until the room takes its answer: a retry is the same send.
    client_ids: HashMap<i64, String>,
    /// What the room took: off the screen before its own update comes.
    sent: HashSet<i64>,
    pub sending: bool,
    failed: Option<&'static str>,
    /// A question whose rule was just made: its "Aprovar" is kept on the next frame.
    ruled: Option<i64>,
    /// Long field values opened with a click.
    opened: HashSet<(i64, usize)>,
    /// The only question on screen, or None with several.
    alone: Option<i64>,
    /// The pass it was last drawn in, when it appeared, when a key was last pressed, and whether keys count.
    drawn: Option<u64>,
    appeared: Option<Instant>,
    last_key: Option<Instant>,
    armed: bool,
    /// The composer had the keyboard when the request took its place: it gets it back.
    had_focus: bool,
}

impl Bar {
    fn client_id(&mut self, id: i64) -> String {
        self.client_ids.entry(id).or_insert_with(crate::actions::client_id).clone()
    }

    /// The questions changed (one answered elsewhere, a new one): what was kept for the gone ones goes.
    fn keep(&mut self, open: &[Ask]) {
        let there = |id: &i64| open.iter().any(|a| a.id == *id);
        self.answers.retain(|id, _| there(id));
        self.picked.retain(|id, _| there(id));
        match self.tab {
            Some(Tab::Ask(id)) if !there(&id) => self.tab = None,
            Some(Tab::Review) if open.len() < 2 => self.tab = None,
            _ => {}
        }
        if let Some(id) = self.ruled.take().filter(there) {
            self.kept(open, id, "Aprovar".into());
        }
    }

    /// The question on screen (None: Revisar).
    fn current<'a>(&self, open: &'a [Ask]) -> Option<&'a Ask> {
        match self.tab {
            Some(Tab::Review) if open.len() > 1 => None,
            Some(Tab::Ask(id)) => open.iter().find(|a| a.id == id).or(open.first()),
            _ => open.first(),
        }
    }

    fn go(&mut self, tab: Tab) {
        (self.tab, self.failed, self.focus) = (Some(tab), None, 0);
    }

    /// The question on screen answered: sent at once when it is the only one, else kept and on to the next without one.
    fn answer(&mut self, open: &[Ask], a: &Ask, text: String) -> Option<Effect> {
        if text.trim().is_empty() {
            return None;
        }
        if open.len() == 1 {
            let client_id = self.client_id(a.id);
            return Some(Effect::Send(Plan::Answers(vec![Answer { id: a.id, thread: a.thread.clone(), text, client_id }])));
        }
        self.kept(open, a.id, text);
        None
    }

    fn kept(&mut self, open: &[Ask], id: i64, text: String) {
        self.answers.insert(id, text);
        let at = open.iter().position(|o| o.id == id).map_or(0, |i| i + 1);
        let next = open[at..].iter().chain(&open[..at]).find(|o| !self.answers.contains_key(&o.id));
        self.go(next.map_or(Tab::Review, |o| Tab::Ask(o.id)));
    }

    /// The picks of a multi-select as one text, in the question's order (web answerText).
    fn picks(&self, a: &Ask) -> String {
        let mut at = self.picked.get(&a.id).cloned().unwrap_or_default();
        at.sort();
        at.iter().filter_map(|i| a.choices.options.get(*i)).cloned().collect::<Vec<_>>().join(" · ")
    }

    /// What the person did, on these questions: nothing while an answer is on its way.
    fn apply(&mut self, open: &[Ask], did: Did) -> Option<Effect> {
        if self.sending {
            return None;
        }
        let current = self.current(open).cloned();
        match did {
            Did::Go(tab) => self.go(tab),
            Did::Step(by) if open.len() > 1 => {
                let tabs: Vec<Tab> = open.iter().map(|a| Tab::Ask(a.id)).chain([Tab::Review]).collect();
                let on = current.map_or(Tab::Review, |a| Tab::Ask(a.id));
                let at = tabs.iter().position(|t| *t == on).unwrap_or(0) as i32;
                self.go(tabs[(at + by).rem_euclid(tabs.len() as i32) as usize]);
            }
            Did::Step(_) => {}
            Did::Focus(by) => {
                if let Some(a) = current {
                    self.focus = (self.focus as i32 + by).rem_euclid(rows(&a).len() as i32) as usize;
                }
            }
            Did::Choose(i) => {
                let a = current?;
                let row = rows(&a).get(i).cloned()?;
                self.focus = i;
                match row {
                    Row::Other => return Some(Effect::Type(a.id, if a.choices.multi { self.picks(&a) } else { String::new() })),
                    Row::Always => {
                        let rule = a.rule.clone()?;
                        let answer = (open.len() == 1).then(|| Answer { id: a.id, thread: a.thread.clone(), text: "Aprovar".into(), client_id: self.client_id(a.id) });
                        return Some(Effect::Send(Plan::Always(a.id, rule, answer)));
                    }
                    Row::Option(at) if a.choices.multi => {
                        let picks = self.picked.entry(a.id).or_default();
                        match picks.iter().position(|p| *p == at) {
                            Some(i) => {
                                picks.remove(i);
                            }
                            None => picks.push(at),
                        }
                    }
                    Row::Option(at) => return self.answer(open, &a, a.choices.options[at].clone()),
                }
            }
            Did::Confirm => {
                let a = current?;
                return self.answer(open, &a, self.picks(&a));
            }
            Did::SendAll => {
                let mut list = vec![];
                for a in open {
                    if let Some(text) = self.answers.get(&a.id).cloned() {
                        list.push(Answer { id: a.id, thread: a.thread.clone(), text, client_id: self.client_id(a.id) });
                    }
                }
                return (!list.is_empty()).then_some(Effect::Send(Plan::Answers(list)));
            }
            Did::Dismiss => return Some(Effect::Send(Plan::Dismiss(open.iter().map(|a| a.id).collect()))),
        }
        None
    }

    /// The room answered a plan.
    fn landed(&mut self, out: &Outcome) {
        (self.sending, self.failed, self.ruled) = (false, out.failed, out.ruled);
        for id in &out.done {
            self.sent.insert(*id);
            self.answers.remove(id);
        }
        if !out.done.is_empty() {
            (self.tab, self.focus) = (None, 0);
        }
    }
}

/// Every thread's requests, and the ⏸ messages' own buttons.
#[derive(Default)]
pub struct Asks {
    /// By `room:thread`, and `room:thread#message` for a message's own buttons.
    bars: HashMap<String, Bar>,
    /// The thread whose request is in the composer's place this frame.
    pub shown: Option<String>,
}

impl Asks {
    pub fn card(&self, scope: &str) -> (bool, Option<&'static str>) {
        self.bars.get(scope).map_or((false, None), |b| (b.sending || !b.sent.is_empty(), b.failed))
    }
}

// ---- keys ----

/// The request's key this frame, taken from the others: exact keys only, and a held key answers once.
fn key(ctx: &egui::Context, count: usize, several: bool, review: bool, focus: usize) -> Option<Did> {
    const DIGITS: [Key; 9] = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
    let mut did = None;
    ctx.input_mut(|i| {
        i.events.retain(|e| {
            let egui::Event::Key { key, pressed: true, repeat, modifiers, .. } = e else { return true };
            if !modifiers.is_none() {
                return true;
            }
            let what = match key {
                Key::Escape => Did::Dismiss,
                Key::ArrowLeft if several => Did::Step(-1),
                Key::ArrowRight if several => Did::Step(1),
                Key::Enter if review => Did::SendAll,
                _ if review => return true,
                Key::Enter => Did::Choose(focus),
                Key::ArrowUp => Did::Focus(-1),
                Key::ArrowDown => Did::Focus(1),
                k => match DIGITS.iter().take(count).position(|d| d == k) {
                    Some(n) => Did::Choose(n),
                    None => return true,
                },
            };
            let moves = matches!(what, Did::Focus(_) | Did::Step(_));
            if did.is_none() && (!repeat || moves) {
                did = Some(what);
            }
            false
        });
    });
    did
}

// ---- drawing ----

fn medium(size: f32) -> FontId {
    ds::font(size, ds::weight::MEDIUM)
}

fn one_line(ui: &egui::Ui, text: &str, font: FontId, color: Color32, w: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = TextWrapping::truncate_at_width(w.max(8.0));
    ui.fonts_mut(|f| f.layout_job(job))
}

/// What the permission will do: a command or one value as code, an object as "key: value" rows (web AskInput). Long
/// words wrap, so nothing scrolls sideways.
fn input_ui(ui: &mut egui::Ui, input: &Input, id: i64, opened: &mut HashSet<(i64, usize)>, p: &Palette) {
    let mono = |text: &str, color: Color32, w: f32| {
        let mut job = LayoutJob::single_section(text.to_string(), TextFormat { line_height: Some(20.0), valign: egui::Align::Center, ..TextFormat::simple(FontId::new(12.0, FontFamily::Monospace), color) });
        job.wrap = TextWrapping { max_width: w, break_anywhere: true, ..Default::default() };
        job
    };
    // laid out here: in a row egui's Label drops the job's width, and a long URL pushed the buttons off the screen
    let laid = |ui: &egui::Ui, text: &str, w: f32| ui.fonts_mut(|f| f.layout_job(mono(text, p.foreground, w)));
    match input {
        Input::None => {}
        Input::Code(text) => {
            let g = laid(ui, text, ui.available_width());
            ui.add(egui::Label::new(g).selectable(true));
        }
        Input::Fields(fields) => {
            let w = ui.available_width();
            let keys: Vec<_> = fields.iter().map(|(k, _)| ui.fonts_mut(|f| f.layout_job(mono(k, p.muted_fg, w * 0.4)))).collect();
            let key_w = keys.iter().map(|g| g.size().x).fold(0.0, f32::max).ceil();
            ui.spacing_mut().item_spacing = vec2(12.0, 4.0);
            for (n, ((_, value), g)) in fields.iter().zip(keys).enumerate() {
                let long = value.chars().count() > asks::FIELD_LIMIT;
                let text = if long && !opened.contains(&(id, n)) { asks::cut(value, asks::FIELD_LIMIT) } else { value.clone() };
                ui.horizontal_top(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(key_w, g.size().y), Sense::hover());
                    ui.painter().galley(r.min, g, p.muted_fg);
                    let label = egui::Label::new(laid(ui, &text, w - key_w - 12.0));
                    if !long {
                        ui.add(label.selectable(true));
                    } else if ui.add(label.selectable(false).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(value.as_str()).clicked() && !opened.remove(&(id, n)) {
                        opened.insert((id, n));
                    }
                });
            }
        }
    }
}

/// One numbered row (web ComposerAsk `option`): min-h-9 rounded-lg bg-background, a 20 px numbered box, the label.
#[allow(clippy::too_many_arguments)]
fn row_ui(ui: &mut egui::Ui, n: usize, label: &str, on: bool, focus: bool, enabled: bool, hits: &mut Hits, p: &Palette) -> bool {
    let w = ui.available_width();
    let fade = |c: Color32| if enabled { c } else { c.gamma_multiply(0.6) };
    let mut job = LayoutJob::single_section(label.to_string(), TextFormat { line_height: Some(20.0), valign: egui::Align::Center, ..TextFormat::simple(ds::body(ds::weight::REGULAR), fade(p.foreground)) });
    job.wrap.max_width = (w - 24.0 - 20.0 - 12.0).max(8.0);
    let g = ui.fonts_mut(|f| f.layout_job(job));
    let (r, resp) = ui.allocate_exact_size(vec2(w, (g.size().y + 16.0).max(36.0)), if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    hits.insert(format!("ask_option_{n}"), r);
    let hot = enabled && (resp.hovered() || resp.has_focus() || focus);
    let fill = if on { crate::theme::mix(p.background, p.primary, 0.1) } else { p.background };
    let edge = if on { p.primary } else if hot { p.border } else { Color32::TRANSPARENT };
    let pa = ui.painter();
    pa.rect(r, radius::LG, fill, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
    let num = Rect::from_center_size(pos2(r.left() + 12.0 + 10.0, r.center().y), Vec2::splat(20.0));
    if on {
        pa.rect_filled(num, radius::SM, p.primary);
        icons::paint(pa, num, Icon::Check, 12.0, p.primary_fg);
    } else {
        pa.rect_stroke(num, radius::SM, Stroke::new(1.0, fade(p.border)), egui::StrokeKind::Inside);
        if n < 9 {
            pa.text(num.center(), Align2::CENTER_CENTER, n + 1, ds::meta(), fade(p.muted_fg));
        }
    }
    pa.galley(pos2(num.right() + 12.0, r.center().y - g.size().y / 2.0), g, p.foreground);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// The tabs of several requests (web `data-ask-tabs`): a number or ✓ and the tool, then Revisar.
fn tabs_ui(ui: &mut egui::Ui, bar: &Bar, open: &[Ask], hits: &mut Hits, p: &Palette) -> Option<Did> {
    let mut did = None;
    let on = bar.current(open).map_or(Tab::Review, |a| Tab::Ask(a.id));
    ui.scope(|ui| {
        ui.set_max_width(ui.available_width() - 28.0); // the x
        egui::ScrollArea::horizontal().id_salt("ask_tabs").auto_shrink([false, true]).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let tabs = open.iter().enumerate().map(|(i, a)| {
                    let lead = if bar.answers.contains_key(&a.id) { Err(Icon::Check) } else { Ok((i + 1).to_string()) };
                    (Tab::Ask(a.id), lead, a.view.subject(), format!("ask_tab_{i}"))
                });
                for (tab, lead, label, hit) in tabs.chain([(Tab::Review, Err(Icon::List), tr("Revisar").to_string(), "ask_tab_review".to_string())]) {
                    let here = tab == on;
                    let font = medium(12.0);
                    let number = lead.as_ref().ok().map(|n| ui.fonts_mut(|f| f.layout_no_wrap(n.clone(), font.clone(), Color32::PLACEHOLDER)));
                    let lead_w = number.as_ref().map_or(12.0, |g| g.size().x);
                    let g = one_line(ui, &label, font, Color32::PLACEHOLDER, 160.0 - 20.0 - lead_w - 6.0);
                    let (r, resp) = ui.allocate_exact_size(vec2(10.0 + lead_w + 6.0 + g.size().x + 10.0, 28.0), Sense::click());
                    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, here, &label));
                    let fg = if here { p.background } else if resp.hovered() { p.foreground } else { p.muted_fg };
                    ui.painter().rect(r, 14.0, if here { p.foreground } else { p.background }, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                    let at = pos2(r.left() + 10.0, r.center().y);
                    match (number, lead) {
                        (Some(n), _) => {
                            ui.painter().galley(pos2(at.x, at.y - n.size().y / 2.0), n, fg);
                        }
                        (None, Err(icon)) => icons::paint(ui.painter(), Rect::from_center_size(at + vec2(6.0, 0.0), Vec2::splat(12.0)), icon, 12.0, fg),
                        _ => {}
                    }
                    ui.painter().galley(pos2(at.x + lead_w + 6.0, at.y - g.size().y / 2.0), g, fg);
                    hits.insert(hit, r);
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        did = Some(Did::Go(tab));
                    }
                }
            });
        });
    });
    did
}

/// Revisar (web `data-ask-review`): each question with its answer, then "Enviar tudo".
fn review_ui(ui: &mut egui::Ui, bar: &Bar, open: &[Ask], hits: &mut Hits, p: &Palette) -> Option<Did> {
    let mut did = None;
    ui.spacing_mut().item_spacing.y = 8.0;
    ui.label(egui::RichText::new(tr("Revise suas respostas")).font(medium(14.0)).color(p.foreground));
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        for (i, a) in open.iter().enumerate() {
            let w = ui.available_width();
            let (r, resp) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click());
            ui.painter().rect_filled(r, radius::LG, if resp.hovered() { p.accent } else { p.background });
            let name = one_line(ui, &a.view.subject(), ds::body(ds::weight::REGULAR), p.muted_fg, w * 0.5);
            let pen = Rect::from_center_size(pos2(r.right() - 12.0 - 7.0, r.center().y), Vec2::splat(14.0));
            icons::paint(ui.painter(), pen, Icon::Pencil, 14.0, p.foreground);
            let room = pen.left() - 8.0 - (r.left() + 12.0 + name.size().x + 8.0);
            ui.painter().galley(pos2(r.left() + 12.0, r.center().y - name.size().y / 2.0), name, p.muted_fg);
            let said = match bar.answers.get(&a.id) {
                Some(t) => one_line(ui, option_label(t), medium(14.0), p.foreground, room),
                None => {
                    let mut job = LayoutJob::default();
                    job.append(tr("sem resposta"), 0.0, TextFormat { italics: true, ..TextFormat::simple(ds::body(ds::weight::REGULAR), p.muted_fg) });
                    ui.fonts_mut(|f| f.layout_job(job))
                }
            };
            ui.painter().galley(pos2(pen.left() - 8.0 - said.size().x, r.center().y - said.size().y / 2.0), said, p.foreground);
            hits.insert(format!("ask_review_{i}"), r);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                did = Some(Did::Go(Tab::Ask(a.id)));
            }
        }
    });
    ui.horizontal(|ui| {
        if open.iter().any(|a| !bar.answers.contains_key(&a.id)) {
            ui.label(egui::RichText::new(tr("Só as respondidas vão agora.")).font(ds::meta()).color(p.muted_fg));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let label = if bar.sending { tr("Enviando…") } else { tr("Enviar tudo") };
            let b = ui.add(Button::new(label).size(Size::Sm).enabled(!bar.answers.is_empty() && !bar.sending));
            hits.insert("ask_send_all".into(), b.rect);
            if b.clicked() {
                did = Some(Did::SendAll);
            }
        });
    });
    did
}

/// The request on screen (web ComposerAsk: COMPOSER_BOX p-3 gap-3); what the person did on it. `keys`: nothing else has
/// the keyboard. `now`: the guard's clock.
fn bar_ui(ui: &mut egui::Ui, bar: &mut Bar, open: &[Ask], keys: bool, now: Instant, hits: &mut Hits, p: &Palette) -> Option<Did> {
    let ctx = ui.ctx().clone();
    bar.keep(open);
    let alone = (open.len() == 1).then(|| open[0].id);
    let pass = ctx.cumulative_pass_nr();
    if bar.drawn.is_none_or(|d| d + 2 < pass) || (alone.is_some() && bar.alone != alone) {
        (bar.appeared, bar.last_key, bar.armed, bar.focus) = (Some(now), Some(now), false, 0);
    }
    (bar.drawn, bar.alone) = (Some(pass), alone);
    let since = |t: Option<Instant>| t.map_or(GUARD, |t| now.saturating_duration_since(t));
    let ready = since(bar.appeared) >= GUARD;
    if !bar.armed {
        if ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Key { .. } | egui::Event::Text(_)))) {
            bar.last_key = Some(now);
        }
        bar.armed = since(bar.last_key) >= GUARD;
        ctx.request_repaint_after(GUARD);
    }
    let current = bar.current(open).cloned();
    let list = current.as_ref().map(rows).unwrap_or_default();
    let mut did = if keys && bar.armed && !bar.sending { key(&ctx, list.len(), open.len() > 1, current.is_none(), bar.focus) } else { None };
    let c = ds::colors(&ctx);
    let mut clicked = None;
    let card = Frame::new().fill(p.muted).corner_radius(radius::XL).inner_margin(Margin::same(12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 12.0;
        if open.len() > 1 {
            clicked = tabs_ui(ui, bar, open, hits, p);
        }
        let Some(a) = &current else {
            clicked = review_ui(ui, bar, open, hits, p).or(clicked.take());
            return;
        };
        // the head: a clock in a 24 px box, the title and the tool after it
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let (b, _) = ui.allocate_exact_size(vec2(24.0, 26.0), Sense::hover());
            let b = Rect::from_min_size(b.min + vec2(0.0, 2.0), Vec2::splat(24.0));
            ui.painter().rect_filled(b, radius::SM, p.background);
            icons::paint(ui.painter(), b, Icon::Clock, 14.0, p.muted_fg);
            let mut job = LayoutJob::default();
            let line = |font, color| TextFormat { line_height: Some(24.0), valign: egui::Align::Center, ..TextFormat::simple(font, color) };
            job.append(tr(a.view.kind.title()), 0.0, line(medium(14.0), p.foreground));
            if !a.view.header.is_empty() {
                job.append(&format!(" · {}", a.view.header), 0.0, line(ds::body(ds::weight::REGULAR), p.muted_fg));
            }
            job.wrap.max_width = ui.available_width() - if open.len() > 1 { 0.0 } else { 28.0 };
            let g = ui.fonts_mut(|f| f.layout_job(job));
            ui.label(g);
        });
        // all the hook sent about it, before the buttons: what it does, and the input
        let (about, input) = if a.view.kind == asks::Kind::Permission { asks::parts(&a.view.body, &a.view.header) } else { (a.view.body.clone(), Input::None) };
        if !about.is_empty() || input != Input::None {
            Frame::new().fill(p.background).corner_radius(radius::LG).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let max = ctx.content_rect().height() * 0.35;
                egui::ScrollArea::vertical().id_salt(("ask_body", a.id)).max_height(max).auto_shrink([false, true]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    if !about.is_empty() {
                        crate::md::chat(ui, &about, p);
                    }
                    input_ui(ui, &input, a.id, &mut bar.opened, p);
                });
            });
        }
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for (n, row) in list.iter().enumerate() {
                let (label, on) = match row {
                    Row::Option(at) => {
                        let o = &a.choices.options[*at];
                        let on = if a.choices.multi { bar.picked.get(&a.id).is_some_and(|l| l.contains(at)) } else { bar.answers.get(&a.id) == Some(o) };
                        (option_label(o).to_string(), on)
                    }
                    Row::Always => (a.rule.as_ref().map(Rule::always_label).unwrap_or_default(), false),
                    Row::Other => (tr("Outra coisa…").to_string(), false),
                };
                if row_ui(ui, n, &label, on, bar.focus == n, !bar.sending, hits, p) {
                    clicked = Some(Did::Choose(n));
                }
                if *row == Row::Always {
                    hits.insert("ask_always".into(), hits[&format!("ask_option_{n}")]);
                }
            }
        });
        ui.horizontal(|ui| {
            let hint = if open.len() > 1 { "1–9 escolhe · ←/→ muda de pedido · Esc fecha" } else { "1–9 escolhe · Enter confirma · Esc fecha" };
            ui.label(egui::RichText::new(tr(hint)).font(ds::meta()).color(p.muted_fg));
            if a.choices.multi {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let some = bar.picked.get(&a.id).is_some_and(|l| !l.is_empty());
                    let b = ui.add(Button::new(tr(if open.len() > 1 { "Próxima" } else { "Enviar" })).size(Size::Sm).enabled(some && !bar.sending));
                    hits.insert("ask_confirm".into(), b.rect);
                    if b.clicked() {
                        clicked = Some(Did::Confirm);
                    }
                });
            }
        });
        if bar.sending {
            ui.label(egui::RichText::new(tr("Enviando…")).font(ds::meta()).color(p.muted_fg));
        }
        if let Some(e) = bar.failed {
            ui.label(egui::RichText::new(tr(e)).font(ds::meta()).color(p.destructive));
        }
    });
    let r = card.response.rect;
    hits.insert("ask_bar".into(), r);
    let at = Rect::from_min_size(pos2(r.right() - 10.0 - 24.0, r.top() + 10.0), Vec2::splat(24.0));
    let x = Button::icon(Icon::X, tr("Fechar sem responder")).size(Size::IconXs).color(p.muted_fg).hover(c.secondary_hover, p.foreground).enabled(!bar.sending);
    if ui.put(at, x).clicked() {
        clicked = Some(Did::Dismiss);
    }
    hits.insert("ask_close".into(), at);
    // the arrow keys pass the rows by; a click is this frame's own
    if did.is_none() {
        did = clicked.filter(|_| ready);
    }
    did
}

impl App {
    /// The questions of your Claude that wait in the open thread and were not answered from here yet.
    fn open_asks(&self) -> Vec<Ask> {
        let Some(room) = self.room.as_ref() else { return vec![] };
        let (scope, thread) = (self.thread_key(), self.open_thread());
        let sent = self.asks.bars.get(&scope).map(|b| &b.sent);
        let mut open = asks::thread(room, &thread, crate::live_ui::now_ms()).open;
        // a typed answer on its way (or "Não enviada" in the thread) takes its question away too
        open.retain(|a| !sent.is_some_and(|s| s.contains(&a.id)) && !self.outbox.thread(&room.room_id, &thread).any(|i| i.reply_to == Some(a.id)));
        open
    }

    fn open_thread(&self) -> String {
        match &self.view {
            View::Main => "main".into(),
            View::Epic(e) => e.clone(),
        }
    }

    /// Your Claude's request in the composer's place: true when it was drawn (the composer is not, its draft kept).
    /// Not while the composer answers one of them ("Outra coisa…", `ask_pill` over it) nor with an expired session.
    pub(crate) fn ask_bar(&mut self, ui: &mut egui::Ui, p: &Palette) -> bool {
        let scope = self.thread_key();
        let open = self.open_asks();
        let ctx = ui.ctx().clone();
        if open.is_empty() || self.expired || open.iter().any(|a| Some(a.id) == self.acts.reply) {
            if open.is_empty() && self.asks.bars.get_mut(&scope).is_some_and(|b| std::mem::take(&mut b.had_focus)) {
                self.focus_composer = true;
            }
            self.asks.shown = self.asks.shown.take().filter(|s| *s != scope);
            return false;
        }
        ctx.request_repaint_after(Duration::from_secs(30)); // one too old to answer leaves by itself
        // its keys, when nothing else has them (over the home, the home itself does not count: panels.rs leaves them)
        let keys = !if self.elsewhere { self.keys_taken(&ctx) } else { self.keys_elsewhere(&ctx) };
        let composer = egui::Id::from("composer");
        let typing = ctx.memory(|m| m.has_focus(composer));
        if typing {
            ctx.memory_mut(|m| m.surrender_focus(composer));
        }
        let margin = if self.comp.floating { Margin { left: 16, right: 16, top: 12, bottom: 16 } } else { Margin { left: 16, right: 24, top: 4, bottom: 8 } };
        let mut bar = self.asks.bars.remove(&scope).unwrap_or_default();
        bar.had_focus |= typing;
        let did = egui::Panel::bottom("composer_ask")
            .frame(Frame::new().fill(p.background).inner_margin(margin))
            .show_separator_line(false)
            .show(ui, |ui| bar_ui(ui, &mut bar, &open, keys, Instant::now(), &mut self.hits, p))
            .inner;
        let effect = did.and_then(|d| bar.apply(&open, d));
        self.asks.bars.insert(scope.clone(), bar);
        self.asks.shown = Some(scope.clone());
        match effect {
            Some(Effect::Send(plan)) => self.ask_send(scope, plan),
            Some(Effect::Type(id, prefill)) => {
                self.acts.reply = Some(id);
                if self.draft.trim().is_empty() && !prefill.is_empty() {
                    self.draft = prefill;
                }
                self.focus_composer = true;
            }
            None => {}
        }
        true
    }

    /// Over the composer while it answers a request ("Outra coisa…"): the request, "voltar pro pedido", and that a
    /// text to a permission counts as Negar (web `data-ask-pill`, `data-ask-deny-hint`).
    pub(crate) fn ask_pill(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let open = self.open_asks();
        let Some(a) = open.iter().find(|a| Some(a.id) == self.acts.reply) else { return };
        let mut title = tr(a.view.kind.title()).to_string();
        if !a.view.header.is_empty() {
            title = format!("{title} · {}", a.view.header);
        }
        let back = ui.fonts_mut(|f| f.layout_no_wrap(tr("voltar pro pedido").to_string(), medium(12.0), p.muted_fg));
        let count = (open.len() > 1).then(|| ui.fonts_mut(|f| f.layout_no_wrap(open.len().to_string(), medium(12.0), p.background)));
        let count_w = count.as_ref().map_or(0.0, |g| g.size().x + 12.0 + 6.0);
        let fixed = 10.0 + 12.0 + 6.0 + count_w + 6.0 + back.size().x + 10.0;
        let g = one_line(ui, &title, medium(12.0), p.foreground, ui.available_width() - fixed);
        ui.add_space(4.0);
        let click = ui
            .horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                let (r, resp) = ui.allocate_exact_size(vec2(fixed + g.size().x, 28.0), Sense::click());
                let pa = ui.painter();
                pa.rect(r, 14.0, if resp.hovered() { p.accent } else { p.muted }, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                icons::paint(pa, Rect::from_center_size(pos2(r.left() + 16.0, r.center().y), Vec2::splat(12.0)), Icon::Clock, 12.0, p.foreground);
                let mut x = r.left() + 28.0;
                let tw = g.size().x;
                pa.galley(pos2(x, r.center().y - g.size().y / 2.0), g, p.foreground);
                x += tw + 6.0;
                if let Some(n) = count {
                    let b = Rect::from_min_size(pos2(x, r.center().y - 8.0), vec2(n.size().x + 12.0, 16.0));
                    pa.rect_filled(b, 8.0, p.foreground);
                    pa.galley(b.center() - n.size() / 2.0, n, p.background);
                    x = b.right() + 6.0;
                }
                pa.galley(pos2(x, r.center().y - back.size().y / 2.0), back, p.muted_fg);
                self.hits.insert("ask_pill".into(), r);
                if a.view.kind != asks::Kind::Question {
                    ui.label(egui::RichText::new(tr("O texto conta como Negar (o hook só repassa a decisão).")).font(ds::meta()).color(p.muted_fg));
                }
                resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
            })
            .inner;
        ui.add_space(8.0);
        if click {
            self.acts.reply = None;
        }
    }

    /// A ⏸ message's own buttons (web PermissionAsk): Aprovar, "Aprovar sempre…", Negar answer at once.
    pub(crate) fn ask_card(&mut self, ui: &mut egui::Ui, id: i64, thread: &str, rule: Option<Rule>, p: &Palette) {
        let scope = format!("{}:{thread}#{id}", self.room_id.as_deref().unwrap_or(""));
        let (busy, failed) = self.asks.card(&scope);
        let mut did: Option<Option<Rule>> = None;
        let mut text = "Aprovar";
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(8.0);
            let mut pill = |ui: &mut egui::Ui, label: String, v: Variant, key: &str, hit: &str| {
                let r = ui.add(Button::in_message(label).variant(v).enabled(!busy).id(egui::Id::new(("perm", id, key))));
                self.hits.insert(hit.into(), r.rect);
                r.clicked()
            };
            if pill(ui, tr("Aprovar").into(), Variant::Default, "Aprovar", "perm_aprovar") {
                did = Some(None);
            }
            if let Some(r) = &rule
                && pill(ui, r.always_label(), Variant::Outline, "always", "perm_always")
            {
                did = Some(Some(r.clone()));
            }
            if pill(ui, tr("Negar").into(), Variant::Outline, "Negar", "perm_negar") {
                (did, text) = (Some(None), "Negar");
            }
        });
        if let Some(e) = failed {
            ui.label(egui::RichText::new(tr(e)).font(ds::meta()).color(p.destructive));
        } else if busy {
            ui.label(egui::RichText::new(tr("Enviando…")).font(ds::meta()).color(p.muted_fg));
        }
        if let Some(rule) = did.filter(|_| !busy) {
            let bar = self.asks.bars.entry(scope.clone()).or_default();
            let a = Answer { id, thread: thread.into(), text: text.into(), client_id: bar.client_id(id) };
            let plan = match rule {
                Some(r) => Plan::Always(id, r, Some(a)),
                None => Plan::Answers(vec![a]),
            };
            self.ask_send(scope, plan);
        }
    }

    /// Sends a plan as the person, its commands in order in one job; the answer comes back by its scope, whatever room
    /// is open by then. A probe records it instead, but the bench's `write_` ones.
    fn ask_send(&mut self, scope: String, plan: Plan) {
        let Some(room) = self.room_id.clone() else { return };
        if let Some(pr) = self.probe.as_mut() {
            let mut sent = vec![];
            plan.run(|cmd| {
                sent.push(cmd.to_string());
                true
            });
            pr.sent = Some(sent.join("\n"));
            if !crate::actions::probe_writes(&pr.name) {
                return;
            }
        }
        let bar = self.asks.bars.entry(scope.clone()).or_default();
        (bar.sending, bar.failed) = (true, None);
        let (origin, failure) = (jobs::origin(), plan.failure());
        self.nav.jobs.run(Job::Ask(scope), move || {
            let out = crate::person::saved(&origin, |pe| {
                Ok(plan.run(|cmd| match pe.command(&room, cmd) {
                    Ok(_) => true,
                    Err(e) => {
                        eprintln!("error: ask: {e:#}");
                        false
                    }
                }))
            })
            .unwrap_or(Outcome { failed: Some(failure), ..Default::default() });
            Ok(json!({"done": out.done, "ruled": out.ruled, "failed": out.failed}))
        });
    }

    /// The room answered `ask_send`.
    pub(crate) fn ask_sent(&mut self, scope: &str, r: Result<Value, String>) {
        let v = r.unwrap_or_else(|e| json!({"failed": e}));
        let out = Outcome {
            done: v["done"].as_array().map(|a| a.iter().filter_map(Value::as_i64).collect()).unwrap_or_default(),
            ruled: v["ruled"].as_i64(),
            failed: v["failed"].as_str().map(|f| [NO_RULE, NOT_CLOSED].into_iter().find(|k| *k == f).unwrap_or(NOT_SENT)),
        };
        self.asks.bars.entry(scope.into()).or_default().landed(&out);
        if self.probe.is_some() {
            match out.failed {
                Some(e) => self.error = Some(e.into()),
                None => self.acts.done += 1,
            }
        }
        if self.nav.home && !out.done.is_empty() {
            self.tx.send(Cmd::Home(true)).ok(); // what it cleared leaves the Inbox
        }
    }

    /// An answered or closed question's line in the thread (web AskLine: mt-2, under the message text; 14 px, the app's size, its time at 12), or a
    /// run of approvals as one (AskRun).
    pub(crate) fn ask_line(&mut self, ui: &mut egui::Ui, id: i64, run: &[&asks::Done], above: f32, row_w: f32, p: &Palette) {
        let hhmm = |d: Option<&&asks::Done>| d.and_then(|d| crate::local_time(&d.at)).map(|t| t.format("%H:%M").to_string()).unwrap_or_default();
        let (icon, head, rest) = if run.len() > 1 {
            let (head, rest) = asks::approvals_text(run);
            (Icon::Check, head, rest)
        } else {
            let icon = match run[0].state {
                State::Denied | State::Dismissed => Icon::X,
                State::Terminal => Icon::Clock,
                State::Approved | State::Answered => Icon::Check,
            };
            (icon, run[0].text(), run[0].view.subject())
        };
        let (from, to) = (hhmm(run.first()), hhmm(run.last()));
        let time = if from == to { to } else { format!("{from}–{to}") };
        ui.add_space(above);
        let (r, _) = ui.allocate_exact_size(vec2(row_w, 20.0), Sense::hover());
        let x = r.left() + 68.0; // pl-17, the text's column
        icons::paint(ui.painter(), Rect::from_center_size(pos2(x + 7.0, r.center().y), Vec2::splat(14.0)), icon, 14.0, p.muted_fg);
        let tail = ui.fonts_mut(|f| f.layout_no_wrap(format!(" · {time}"), ds::meta(), p.muted_fg));
        let room = r.right() - 12.0 - (x + 20.0) - tail.size().x;
        let mut job = LayoutJob::default();
        job.append(&head, 0.0, TextFormat::simple(ds::body(ds::weight::MEDIUM), p.foreground));
        job.append(&format!(" · {rest}"), 0.0, TextFormat::simple(ds::body(ds::weight::REGULAR), p.muted_fg));
        job.wrap = TextWrapping::truncate_at_width(room.max(8.0));
        let g = ui.fonts_mut(|f| f.layout_job(job));
        let w = g.size().x;
        ui.painter().galley(pos2(x + 20.0, r.center().y - g.size().y / 2.0), g, p.foreground);
        ui.painter().galley(pos2(x + 20.0 + w, r.center().y - tail.size().y / 2.0), tail, p.muted_fg);
        self.hits.insert(format!("ask_line_{id}"), r);
    }

    /// Your "Aprovar sempre" rules in this room, under your agents in Equipe's "Seus agents" (people.rs `team_agents`; web AgentsPane `data-approve-rules`): what
    /// each approves, how often, and × to remove it. Nothing from a server without rules.
    pub(crate) fn approve_rules(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let Some(rules) = self.room.as_ref().and_then(|r| r.live.as_ref()).and_then(|l| l.approve_rules.as_ref()) else { return };
        let rules: Vec<_> = rules.iter().filter_map(Rule::saved).collect();
        let w = ui.available_width();
        let text = |ui: &mut egui::Ui, s: String, font: FontId, c: Color32| {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.add(egui::Label::new(egui::RichText::new(s).font(font).color(c)).wrap());
            });
        };
        ui.add_space(12.0);
        let n = if rules.is_empty() { String::new() } else { format!(" {}", rules.len()) };
        text(ui, format!("{}{n}", tr("Aprovar sempre")), medium(14.0), p.foreground);
        text(ui, tr("Pedidos de permissão dos seus agents que a sala aprova sozinha. As regras são suas e valem só nesta sala.").into(), ds::meta(), p.muted_fg);
        ui.add_space(4.0);
        let busy = self.nav.busy || !self.live;
        let mut remove = None;
        for (i, (rule, hits, last)) in rules.iter().enumerate() {
            let room = w - 28.0 - 8.0 - 32.0;
            // whole, on as many lines as it takes: the host at its end is what the rule is limited to
            let mut job = LayoutJob::simple(rule.text(), FontId::new(12.0, FontFamily::Monospace), p.foreground, room);
            job.wrap.break_anywhere = true;
            let name = ui.fonts_mut(|f| f.layout_job(job));
            let used_h = 16.0;
            let (r, _) = ui.allocate_exact_size(vec2(w, 16.0 + name.size().y + used_h), Sense::hover());
            if ui.rect_contains_pointer(r) {
                ui.painter().rect_filled(r, radius::MD, p.accent);
            }
            icons::paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 16.0, r.center().y), Vec2::splat(14.0)), Icon::Zap, 14.0, p.muted_fg);
            let at = Rect::from_center_size(pos2(r.right() - 16.0, r.center().y), Vec2::splat(24.0));
            let name_h = name.size().y;
            ui.painter().galley(pos2(r.left() + 32.0, r.top() + 8.0), name, p.foreground);
            let used = match (hits, last) {
                (0, _) => tr("ainda não usada").to_string(),
                (n, None) => crate::i18n::trf("aprovou {n}", &[("n", &n.to_string())]),
                (n, Some(t)) => format!("{} · {}", crate::i18n::trf("aprovou {n}", &[("n", &n.to_string())]), crate::live_ui::ago(*t)),
            };
            let used = one_line(ui, &used, ds::meta(), p.muted_fg, room);
            ui.painter().galley(pos2(r.left() + 32.0, r.top() + 8.0 + name_h + 1.0), used, p.muted_fg);
            if ui.put(at, Button::icon(Icon::X, tr("Remover regra")).size(Size::IconXs).color(p.muted_fg).enabled(!busy)).clicked() {
                remove = Some(rule.clone());
            }
            self.hits.insert(format!("rule_remove_{i}"), at);
        }
        if rules.is_empty() {
            text(ui, tr("Nenhuma regra. Use “Aprovar sempre” num pedido de permissão do seu agent.").into(), ds::meta(), p.muted_fg);
        }
        if let (Some(rule), Some(room)) = (remove, self.room_id.clone()) {
            let cmd = rule.command("approveRule.del");
            // the room sends the list without it (`approveRules`); a refusal shows as any other write's
            self.person_write("approve_rule", cmd.to_string(), move |pe| pe.command(&room, cmd).map(|_| Value::Null));
        }
    }

    /// The foot's line for your agents' questions, in any room (web InboxShortcut): "2 precisam de você · Abrir Inbox".
    /// It answers nothing: a click opens the Inbox. Not in the Inbox itself.
    pub(crate) fn asks_foot_height(&self) -> f32 {
        if self.in_smart() || self.nav.home || asks::waiting(&self.waits) == 0 { 0.0 } else { 40.0 }
    }

    pub(crate) fn asks_foot(&mut self, ui: &mut egui::Ui, l: f32, r: f32, top: f32, p: &Palette) -> f32 {
        let h = self.asks_foot_height();
        if h == 0.0 {
            return 0.0;
        }
        let n = asks::waiting(&self.waits);
        let row = Rect::from_min_max(pos2(l + 4.0, top + 2.0), pos2(r - 4.0, top + h - 2.0));
        let resp = ui.interact(row, egui::Id::new("asks_foot"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let hot = resp.hovered();
        if hot {
            ui.painter().rect_filled(row, radius::LG, p.sidebar_accent);
        }
        ui.painter().circle_filled(pos2(row.left() + 13.0, row.center().y), 3.0, p.destructive);
        let mut job = LayoutJob::default();
        let count = crate::i18n::trf(if n == 1 { "{n} precisa de você" } else { "{n} precisam de você" }, &[("n", &n.to_string())]);
        job.append(&format!("{count} · "), 0.0, TextFormat::simple(ds::meta(), if hot { p.foreground } else { p.muted_fg }));
        job.append(tr("Abrir Inbox"), 0.0, TextFormat::simple(medium(12.0), p.foreground));
        job.wrap = TextWrapping::truncate_at_width(row.width() - 22.0 - 10.0);
        let g = ui.fonts_mut(|f| f.layout_job(job));
        ui.painter().galley(pos2(row.left() + 22.0, row.center().y - g.size().y / 2.0), g, p.foreground);
        self.hits.insert("asks_foot".into(), row);
        if resp.clicked() {
            self.cube_click();
        }
        h
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asks::tests::{NOW, msg, permission, room};
    use crate::theme::LIGHT;

    const PLAN_TEXT: &str = "⏸ Seu Claude quer seguir com este plano:\n\n1. Ler";

    fn yes_no() -> Option<Value> {
        Some(json!({"options": ["Aprovar", "Negar"]}))
    }
    fn bash(id: i64) -> crate::api::Message {
        permission(id, "Bash", "shopify theme push --live", json!({"tool": "Bash", "hosts": []}))
    }
    fn site(id: i64) -> crate::api::Message {
        permission(id, "navigate", "https://a.test/x", json!({"tool": "navigate", "hosts": ["a.test"]}))
    }
    fn open(messages: Vec<crate::api::Message>) -> Vec<Ask> {
        asks::thread(&room(messages), "main", NOW).open
    }

    /// A request on screen, drawn frame by frame with no App. `now` moves only when a test says so: a slow machine
    /// must not let the guard pass between two frames.
    struct Screen {
        ctx: egui::Context,
        bar: Bar,
        hits: Hits,
        open: Vec<Ask>,
        keys: bool,
        now: Instant,
    }

    impl Screen {
        /// Drawn and past its guard.
        fn new(open: Vec<Ask>) -> Self {
            let mut s = Self::fresh(open);
            s.rest();
            s
        }
        fn fresh(open: Vec<Ask>) -> Self {
            let ctx = egui::Context::default();
            crate::install_fonts(&ctx);
            let mut s = Self { ctx, bar: Bar::default(), hits: Hits::new(), open, keys: true, now: Instant::now() };
            s.frame(vec![]);
            s
        }
        /// The guard passed and nothing was pressed meanwhile.
        fn rest(&mut self) {
            self.now += GUARD;
            assert_eq!(self.frame(vec![]).0, None);
        }
        fn frame(&mut self, events: Vec<egui::Event>) -> (Option<Effect>, String) {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(700.0, 700.0))), events, ..Default::default() };
            let mut did = None;
            let Self { ctx, bar, hits, open, keys, now } = self;
            let mut out = ctx.run_ui(input, |ui| {
                hits.clear();
                did = bar_ui(ui, bar, open, *keys, *now, hits, &LIGHT).or(did.take());
            });
            out.textures_delta.clear();
            let mut texts = String::new();
            fn read(s: &egui::Shape, out: &mut String) {
                match s {
                    egui::Shape::Text(t) => out.push_str(&format!("{}\n", t.galley.text())),
                    egui::Shape::Vec(v) => v.iter().for_each(|s| read(s, out)),
                    _ => {}
                }
            }
            out.shapes.iter().for_each(|s| read(&s.shape, &mut texts));
            (did.and_then(|d| self.bar.apply(&self.open, d)), texts)
        }
        fn click(&mut self, hit: &str) -> Option<Effect> {
            let pos = self.hits.get(hit).unwrap_or_else(|| panic!("{hit} on screen: {:?}", self.hits.keys())).center();
            let b = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
            [vec![egui::Event::PointerMoved(pos)], vec![b(true)], vec![b(false)]].into_iter().filter_map(|e| self.frame(e).0).next()
        }
        fn press(&mut self, key: Key) -> Option<Effect> {
            self.frame(vec![key_event(key, true, egui::Modifiers::NONE), key_event(key, false, egui::Modifiers::NONE)]).0
        }
    }
    fn key_event(key: Key, pressed: bool, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }
    }
    /// What an effect sends when the room takes everything.
    fn sent(e: Option<Effect>) -> Vec<Value> {
        let Some(Effect::Send(plan)) = e else { panic!("nothing sent: {e:?}") };
        let mut all = vec![];
        plan.run(|c| {
            all.push(c);
            true
        });
        for c in &mut all {
            c.as_object_mut().unwrap().remove("client_id");
        }
        all
    }
    fn says(id: i64, text: &str) -> Value {
        json!({"t": "msg", "thread": "main", "text": text, "files": [], "reply_to": id, "sent_via": crate::actions::SENT_VIA})
    }

    #[test]
    fn one_click_answers_and_the_command_was_on_screen() {
        for (hit, text) in [("ask_option_0", "Aprovar"), ("ask_option_1", "Negar")] {
            let mut s = Screen::new(open(vec![bash(1)]));
            let seen = s.frame(vec![]).1;
            let title = format!("{} · Bash", tr("Seu Claude pede permissão"));
            for t in [title.as_str(), "shopify theme push --live", tr("Aprovar"), tr("Negar"), tr("Outra coisa…"), tr("1–9 escolhe · Enter confirma · Esc fecha")] {
                assert!(seen.contains(t), "{t}: {seen}");
            }
            assert!(!seen.contains("Só vale a resposta") && !seen.contains(tr("Aprovar sempre")), "{seen}");
            assert_eq!(sent(s.click(hit)), [says(1, text)], "one click, no dialog");
        }
    }

    #[test]
    fn always_makes_the_rule_then_approves_and_says_its_scope() {
        let mut s = Screen::new(open(vec![site(1)]));
        assert!(s.frame(vec![]).1.contains(&crate::i18n::trf("Aprovar sempre para {target}", &[("target", "a.test")])));
        assert_eq!(sent(s.click("ask_always")), [json!({"t": "approveRule.add", "tool": "navigate", "host": "a.test"}), says(1, "Aprovar")]);
        // it is the second number, Negar the third
        let mut s = Screen::new(open(vec![site(1)]));
        assert_eq!(sent(s.press(Key::Num3)), [says(1, "Negar")]);
    }

    #[test]
    fn a_rule_the_room_refuses_approves_nothing() {
        let a = Answer { id: 1, thread: "main".into(), text: "Aprovar".into(), client_id: "c".into() };
        let plan = Plan::Always(1, Rule { tool: "navigate".into(), host: None }, Some(a));
        let mut tried = vec![];
        let out = plan.run(|c| {
            tried.push(c["t"].as_str().unwrap().to_string());
            false
        });
        assert_eq!(tried, ["approveRule.add"], "no approval after a refusal");
        assert_eq!(out, Outcome { failed: Some(NO_RULE), ..Default::default() });
    }

    #[test]
    fn the_keys_choose_move_and_close() {
        let mut s = Screen::new(open(vec![bash(1)]));
        assert_eq!(sent(s.press(Key::Num1)), [says(1, "Aprovar")]);
        let mut s = Screen::new(open(vec![bash(1)]));
        assert_eq!(s.press(Key::ArrowDown), None);
        assert_eq!(sent(s.press(Key::Enter)), [says(1, "Negar")]);
        let mut s = Screen::new(open(vec![bash(1)]));
        assert_eq!(sent(s.press(Key::Escape)), [json!({"t": "ask.dismiss", "id": 1})], "closed, not answered");
        let mut s = Screen::new(open(vec![bash(1)]));
        assert_eq!(sent(s.click("ask_close")), [json!({"t": "ask.dismiss", "id": 1})]);
        let mut s = Screen::new(open(vec![bash(1)]));
        assert_eq!(s.press(Key::ArrowUp), None);
        assert_eq!(s.press(Key::Enter), Some(Effect::Type(1, String::new())), "↑ from the first row is Outra coisa…");
        assert_eq!(s.press(Key::Num4), None, "there are three rows");
    }

    /// You were typing, or clicking the composer, when the request took its place: that approves nothing.
    #[test]
    fn a_request_that_just_appeared_takes_no_key_and_no_click() {
        let mut s = Screen::fresh(open(vec![bash(1)]));
        assert_eq!((s.press(Key::Num1), s.press(Key::Enter), s.click("ask_option_0")), (None, None, None));
        // still typing after the guard: the keyboard must rest first; a click counts
        s.now += GUARD;
        assert_eq!(s.press(Key::Enter), None);
        assert_eq!(sent(s.click("ask_option_0")), [says(1, "Aprovar")]);
        // another question in its place starts over
        let mut s = Screen::new(open(vec![bash(1)]));
        s.open = open(vec![bash(2)]);
        assert_eq!((s.press(Key::Num1), s.press(Key::Num1)), (None, None));
        s.rest();
        assert_eq!(sent(s.press(Key::Num1)), [says(2, "Aprovar")]);
    }

    #[test]
    fn a_held_key_a_shortcut_and_a_key_of_something_else_answer_nothing() {
        // Enter held since before the request: egui says each one after the first is a repeat
        let mut s = Screen::fresh(open(vec![bash(1)]));
        let held = || vec![key_event(Key::Enter, true, egui::Modifiers::NONE)];
        assert_eq!(s.frame(held()).0, None);
        s.rest();
        assert_eq!((s.frame(held()).0, s.frame(held()).0), (None, None));
        let mut s = Screen::new(open(vec![bash(1)]));
        for m in [egui::Modifiers::COMMAND, egui::Modifiers::SHIFT, egui::Modifiers::ALT] {
            assert_eq!(s.frame(vec![key_event(Key::Num1, true, m), key_event(Key::Num1, false, m)]).0, None);
        }
        s.keys = false; // a text field, a dialog, a menu
        assert_eq!((s.press(Key::Num1), s.press(Key::Escape)), (None, None));
    }

    #[test]
    fn one_answer_while_it_goes_and_a_retry_is_the_same_send() {
        let mut s = Screen::new(open(vec![bash(1)]));
        let Some(Effect::Send(Plan::Answers(first))) = s.click("ask_option_0") else { panic!() };
        s.bar.sending = true;
        assert!(s.frame(vec![]).1.contains(tr("Enviando…")));
        assert_eq!((s.click("ask_option_0"), s.press(Key::Num1), s.click("ask_close")), (None, None, None));
        s.bar.landed(&Outcome { failed: Some(NOT_SENT), ..Default::default() });
        assert!(s.frame(vec![]).1.contains(tr("Não deu pra enviar. Tente de novo.")));
        let Some(Effect::Send(Plan::Answers(again))) = s.click("ask_option_0") else { panic!() };
        assert_eq!(first, again, "the same client_id: the room keeps one answer");
    }

    #[test]
    fn several_are_kept_and_reviewed_before_they_go() {
        let mut s = Screen::new(open(vec![bash(1), site(2), msg(3, PLAN_TEXT, yes_no())]));
        assert!(s.frame(vec![]).1.contains(tr("1–9 escolhe · ←/→ muda de pedido · Esc fecha")));
        assert_eq!(s.click("ask_option_0"), None, "kept, not sent");
        assert_eq!(s.bar.current(&s.open).unwrap().id, 2, "on to the next one");
        s.frame(vec![]);
        assert_eq!(s.press(Key::ArrowRight), None);
        assert_eq!(s.press(Key::Num2), None);
        assert_eq!(s.bar.current(&s.open).unwrap().id, 2, "back to the one left");
        assert_eq!(s.press(Key::ArrowLeft), None);
        assert_eq!(s.press(Key::ArrowLeft), None);
        let seen = s.frame(vec![]).1;
        for t in [tr("Revise suas respostas"), tr("sem resposta"), tr("Só as respondidas vão agora."), tr("Enviar tudo")] {
            assert!(seen.contains(t), "{t}: {seen}");
        }
        assert_eq!(sent(s.click("ask_send_all")), [says(1, "Aprovar"), says(3, "Negar")]);
        // "Aprovar sempre" with others waiting: the rule now, its Aprovar kept
        s.bar.go(Tab::Ask(2));
        s.frame(vec![]);
        assert_eq!(sent(s.click("ask_always")), [json!({"t": "approveRule.add", "tool": "navigate", "host": "a.test"})]);
        s.bar.landed(&Outcome { ruled: Some(2), ..Default::default() });
        s.frame(vec![]);
        assert_eq!(s.bar.answers[&2], "Aprovar");
        assert_eq!(sent(s.press(Key::Escape)), [1, 2, 3].map(|id| json!({"t": "ask.dismiss", "id": id})), "Esc closes them all");
    }

    #[test]
    fn one_answered_elsewhere_leaves_with_its_kept_answer() {
        let mut s = Screen::new(open(vec![bash(1), site(2)]));
        s.click("ask_option_0");
        s.open = open(vec![site(2)]);
        s.frame(vec![]);
        assert!(s.bar.answers.is_empty());
        s.rest();
        assert_eq!(sent(s.press(Key::Num1)), [says(2, "Aprovar")]);
    }

    #[test]
    fn a_failure_stops_the_answers_but_not_the_closing() {
        let a = |id| Answer { id, thread: "main".into(), text: "Aprovar".into(), client_id: id.to_string() };
        let mut n = 0;
        let mut second_fails = |_: Value| {
            n += 1;
            n != 2
        };
        assert_eq!(Plan::Answers(vec![a(1), a(2), a(3)]).run(&mut second_fails), Outcome { done: vec![1], failed: Some(NOT_SENT), ruled: None });
        n = 0;
        let mut second_fails = |_: Value| {
            n += 1;
            n != 2
        };
        assert_eq!(Plan::Dismiss(vec![1, 2, 3]).run(&mut second_fails), Outcome { done: vec![1, 3], failed: Some(NOT_CLOSED), ruled: None });
    }

    #[test]
    fn a_question_of_several_picks_sends_them_in_order() {
        let q = msg(1, "❓ Seu Claude pergunta · **Cores**\nQuais?", Some(json!({"options": ["Azul", "Verde", "Roxo"], "multi": true})));
        let mut s = Screen::new(open(vec![q]));
        assert_eq!((s.press(Key::Num3), s.press(Key::Num1), s.press(Key::Num2), s.press(Key::Num2)), (None, None, None, None));
        assert_eq!(s.press(Key::Num4), Some(Effect::Type(1, "Azul · Roxo".into())), "Outra coisa… takes the picks along");
        assert_eq!(sent(s.click("ask_confirm")), [says(1, "Azul · Roxo")]);
    }

    #[test]
    fn long_values_open_on_a_click() {
        let long = "x".repeat(300);
        let m = permission(1, "mcp__x__fill", &json!({"tabId": 3, "value": long}).to_string(), json!({"tool": "mcp__x__fill", "hosts": []}));
        let mut s = Screen::new(open(vec![m]));
        let seen = s.frame(vec![]).1;
        assert!(seen.contains("tabId") && seen.contains(&format!("{}…", "x".repeat(119))) && !seen.contains(&long) && !seen.contains('{'), "{seen}");
        s.bar.opened.insert((1, 1));
        assert!(s.frame(vec![]).1.contains(&long));
    }

    /// Whatever it asks, the buttons stay on screen: a long URL or command wraps instead of widening the request.
    #[test]
    fn a_long_value_never_pushes_the_buttons_off_the_screen() {
        let long = format!("https://a.test/{}", "x".repeat(600));
        let fields = json!({"tabId": 3, "url": long}).to_string();
        for (tool, input) in [("navigate", fields.as_str()), ("Bash", &long), (&long, "x")] {
            let mut s = Screen::new(open(vec![permission(1, tool, input, json!({"tool": tool, "hosts": []}))]));
            s.bar.opened.insert((1, 1));
            s.frame(vec![]);
            for hit in ["ask_bar", "ask_option_0", "ask_option_1", "ask_close"] {
                assert!(s.hits[hit].right() <= 700.0, "{hit} {:?}", s.hits[hit]);
            }
        }
    }
}
