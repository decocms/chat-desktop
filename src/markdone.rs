//! "Isso foi entregue. Marcar a thread como feita?": the web composer's mark-done request (composer/asks.ts
//! offersMarkDone, threadLaunched, pendingAgentQuestion; ComposerAsk.svelte done-mode; Composer.svelte).
//!
//! A thread of yours whose tasks are all done, still open, with no agent question waiting, asks to be marked done in
//! the composer's place. It opens expanded only when an agent's launch (`shipped: true`) is the thread's last word;
//! otherwise it starts as the pill over the composer. Keys: 1 / Enter "Marcar feito" (the status menu's "Feito"),
//! 2 "Ainda não" (not again in this thread until the app restarts, as the web's tab session), 3 / Esc the composer.

use crate::api::{Epic, Message, Room, Task};
use crate::ds::radius;
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::inbox::choices_of;
use crate::theme::Palette;
use crate::{App, TaskAct};
use egui::{Align2, Color32, Frame, Key, Margin, Sense, Stroke, pos2, vec2};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// How long a "Marcar feito" waits for the room to show the thread done before the request may come back (the
/// write failed or was refused).
const MARK_WAIT: Duration = Duration::from_secs(15);

/// The request's state across frames, by `key` (you, the room and the thread).
#[derive(Default)]
pub struct MarkDone {
    /// "Ainda não" (web sessionStorage `deco-chat:mark-done-dismissed`): this run of the app.
    dismissed: HashSet<String>,
    /// "Marcar feito" sent, when: the request goes at once, the room's update confirms (or, still open after
    /// MARK_WAIT, it comes back).
    marked: HashMap<String, Instant>,
    /// The collapsed request opened by its pill, for this composer scope.
    opened: Option<String>,
    /// "Outra coisa…" / Esc: the composer takes the turn, the pill brings the request back.
    typing: Option<String>,
    /// The focused option (↑/↓), for Enter.
    focus: usize,
    /// The thread whose request is open now: another one (or the same one again) starts on the first option.
    shown: Option<String>,
}

/// The key of a thread for "Ainda não" (asks.ts markDoneKey): your account, the room and the thread.
pub fn key(me: &str, room: &str, thread: &str) -> String {
    format!("{me}:{room}:{thread}")
}

/// Closed: done, dismissed or archived.
fn epic_done(e: &Epic) -> bool {
    e.archived || e.status == "done" || e.status == "dismissed"
}

/// A task's status, or its `done` from an older server that sends no status.
fn task_done(t: &Task) -> bool {
    if t.status.is_empty() { t.done } else { t.status == "done" }
}

fn in_thread<'a>(room: &'a Room, thread: &'a str) -> impl Iterator<Item = &'a Message> {
    room.messages.iter().filter(move |m| m.epic_id.as_deref() == Some(thread) && !m.deleted)
}

/// The thread, still open, when you are a member of the room (asks.ts: "Only a member can mark it",
/// `room.members.includes(room.me)`; not only its owner).
fn open_epic<'a>(room: &'a Room, thread: &str, me: &str) -> Option<&'a Epic> {
    if thread == "main" || !crate::is_member(&room.members, me) {
        return None;
    }
    room.epics.iter().find(|e| e.id == thread).filter(|e| !epic_done(e))
}

/// asks.ts offersMarkDone: your thread, still open, with tasks and every one of them done.
pub fn offers(room: &Room, thread: &str, me: &str) -> bool {
    open_epic(room, thread, me).is_some_and(|e| !e.tasks.is_empty() && e.tasks.iter().all(task_done))
}

/// asks.ts pendingAgentQuestion: an agent's question with options here that nobody answered and nobody closed.
pub fn pending_question(room: &Room, thread: &str) -> bool {
    in_thread(room, thread).any(|m| {
        m.by_agent
            && m.choices.as_ref().and_then(|c| choices_of(Some(&c.to_string()))).is_some_and(|c| !c.closed)
            && crate::actions::answer_of(room, m).is_none()
    })
}

/// asks.ts threadLaunched: the thread's last message is an agent's `shipped: true`, no task is open and no question
/// waits. `done: true` alone does not count; a later post by anyone undoes it.
pub fn launched(room: &Room, thread: &str, me: &str) -> bool {
    let Some(epic) = open_epic(room, thread, me) else { return false };
    if pending_question(room, thread) || !epic.tasks.iter().all(task_done) {
        return false;
    }
    in_thread(room, thread).max_by_key(|m| m.id).is_some_and(|m| m.by_agent && m.shipped)
}

/// What the composer shows for the open thread.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ask {
    /// No request: the plain composer.
    None,
    /// The request, expanded in the composer's place.
    Open,
    /// The composer, with the pill that brings the request back.
    Pill,
}

impl MarkDone {
    /// Composer.svelte `markDone`, `folded` and `chatting`, for the thread `thread` of `room` (the composer `scope`).
    /// `busy`: the composer has your text or the keyboard, so a launch's request starts as the pill.
    pub fn ask(&mut self, room: Option<&Room>, thread: &str, me: &str, scope: &str, busy: bool) -> Ask {
        let a = self.ask_now(room, thread, me, scope, busy, Instant::now());
        let k = room.map(|r| key(me, &r.room_id, thread));
        if a != Ask::Open {
            self.shown = None;
        } else if self.shown != k {
            (self.shown, self.focus) = (k, 0);
        }
        a
    }

    fn ask_now(&mut self, room: Option<&Room>, thread: &str, me: &str, scope: &str, busy: bool, now: Instant) -> Ask {
        let Some(room) = room else { return Ask::None };
        let k = key(me, &room.room_id, thread);
        let fast = launched(room, thread, me);
        // a mark the room never showed (still open after the wait): the request may come back
        if self.marked.get(&k).is_some_and(|at| now.duration_since(*at) >= MARK_WAIT) {
            self.marked.remove(&k);
        }
        let on = !self.marked.contains_key(&k) && !self.dismissed.contains(&k) && !pending_question(room, thread) && (fast || offers(room, thread, me));
        if !on {
            // the web's effect: no request, no open pill or typing turn left behind for it
            if self.opened.as_deref() == Some(scope) {
                self.opened = None;
            }
            if self.typing.as_deref() == Some(scope) {
                self.typing = None;
            }
            return Ask::None;
        }
        // a launch opens it expanded, unless you are writing: then the pill, as after "Outra coisa…"
        if fast && busy && self.shown.as_deref() != Some(k.as_str()) && self.opened.as_deref() != Some(scope) {
            self.typing = Some(scope.to_string());
        }
        let folded = !fast && self.opened.as_deref() != Some(scope);
        if folded || self.typing.as_deref() == Some(scope) { Ask::Pill } else { Ask::Open }
    }
}

const OPTIONS: [&str; 3] = ["Marcar feito", "Ainda não", "Outra coisa…"];

impl App {
    /// The thread of the open view and the composer scope, for `MarkDone::ask`.
    pub(crate) fn mark_done_ask(&mut self, scope: &str, busy: bool) -> Ask {
        let thread = match &self.view {
            crate::View::Main => return Ask::None,
            crate::View::Epic(e) => e.clone(),
        };
        let me = self.me_email();
        self.comp.mark.ask(self.room.as_ref(), &thread, &me, scope, busy)
    }

    fn mark_choose(&mut self, ctx: &egui::Context, i: usize, scope: &str) {
        let (Some(room), crate::View::Epic(thread)) = (self.room.as_ref(), &self.view) else { return };
        let (k, thread) = (key(&self.me_email(), &room.room_id, thread), thread.clone());
        self.comp.mark.focus = i;
        match i {
            0 => {
                self.comp.mark.marked.insert(k, Instant::now());
                self.task_write(&thread, TaskAct::Status("done"));
            }
            1 => {
                self.comp.mark.dismissed.insert(k);
            }
            _ => {
                self.comp.mark.typing = Some(scope.to_string());
                self.comp.mark.opened = None;
                ctx.memory_mut(|m| m.request_focus(egui::Id::from("composer")));
            }
        }
    }

    /// ComposerAsk.svelte done-mode, in the composer's place: COMPOSER_BOX (rounded-xl bg-muted) p-3 gap-3, the
    /// question with a check, then the options (min-h-9 rounded-lg border px-3 py-2 gap-3, a size-5 number) and the keys.
    pub(crate) fn mark_done_request(&mut self, ui: &mut egui::Ui, scope: &str, p: &Palette) {
        let ctx = ui.ctx().clone();
        let mut chosen = None;
        // the window's keys, as the web's svelte:window keydown: not while a field has the keyboard, nor under a
        // dialog, a confirm, a menu, ⌘K or the home (their Enter/Esc are theirs)
        if !self.keys_elsewhere(&ctx) && ctx.memory(|m| m.focused().is_none()) {
            let focus = self.comp.mark.focus;
            ctx.input_mut(|i| {
                for (k, n) in [(Key::Num1, 0), (Key::Num2, 1), (Key::Num3, 2)] {
                    if i.consume_key(egui::Modifiers::NONE, k) {
                        chosen = Some(n);
                    }
                }
                // the digit as typed (⇧ on an AZERTY keyboard, the keypad): its text event
                i.events.retain(|e| match e {
                    egui::Event::Text(t) if matches!(t.as_str(), "1" | "2" | "3") => {
                        chosen = chosen.or(Some(t.parse::<usize>().unwrap_or(3) - 1));
                        false
                    }
                    _ => true,
                });
                if i.consume_key(egui::Modifiers::NONE, Key::Enter) {
                    chosen = Some(focus);
                }
                if i.consume_key(egui::Modifiers::NONE, Key::Escape) {
                    chosen = Some(2);
                }
                if i.consume_key(egui::Modifiers::NONE, Key::ArrowDown) {
                    self.comp.mark.focus = (focus + 1) % OPTIONS.len();
                }
                if i.consume_key(egui::Modifiers::NONE, Key::ArrowUp) {
                    self.comp.mark.focus = (focus + OPTIONS.len() - 1) % OPTIONS.len();
                }
            });
        }
        let card = Frame::new().fill(p.muted).corner_radius(radius::XL).inner_margin(Margin::same(12)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            // the question: a size-6 rounded-md bg-background square with check-circle 14 (text-success), font-medium leading-6
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let (sq, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
                ui.painter().rect_filled(sq, radius::MD, p.background);
                icons::paint(ui.painter(), egui::Rect::from_center_size(sq.center(), vec2(14.0, 14.0)), Icon::CircleCheck, 14.0, p.success);
                let job = egui::text::LayoutJob::simple(tr("Isso foi entregue. Marcar a thread como feita?").into(), crate::ds::font(14.0, 500), p.foreground, ui.available_width());
                let g = ui.fonts_mut(|f| f.layout_job(job));
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y.max(24.0)), Sense::hover());
                ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, p.foreground);
            });
            ui.add_space(12.0);
            for (i, label) in OPTIONS.iter().enumerate() {
                if i > 0 {
                    ui.add_space(4.0);
                }
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
                self.hits.insert(format!("mark_done_{i}"), r);
                let edge = if resp.hovered() { p.border } else { Color32::TRANSPARENT };
                ui.painter().rect(r, radius::LG, p.background, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
                // the focused option: the web's focus-visible outline-2 outline-offset-1 outline-ring
                if self.comp.mark.focus == i {
                    ui.painter().rect_stroke(r.expand(1.0), radius::LG + 1.0, Stroke::new(2.0, crate::ds::colors(ui.ctx()).ring), egui::StrokeKind::Outside);
                }
                // the number: size-5 rounded-md border text-xs (a key badge, 12 px)
                let badge = egui::Rect::from_min_size(pos2(r.left() + 12.0, r.center().y - 10.0), vec2(20.0, 20.0));
                ui.painter().rect_stroke(badge, radius::MD, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                ui.painter().text(badge.center(), Align2::CENTER_CENTER, (i + 1).to_string(), crate::ds::font(12.0, 400), p.muted_fg);
                // "Ainda não" is muted, as the web's option(1, …, muted)
                let color = if i == 1 { p.muted_fg } else { p.foreground };
                ui.painter().text(pos2(badge.right() + 12.0, r.center().y), Align2::LEFT_CENTER, tr(label), crate::ds::font(14.0, 400), color);
                if resp.clicked() {
                    chosen = Some(i);
                }
                if resp.hovered() {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
            }
            ui.add_space(12.0);
            ui.label(egui::RichText::new(tr("1–3 escolhe · Enter confirma · Esc escreve")).size(14.0).color(p.muted_fg));
        });
        self.hits.insert("mark_done".into(), card.response.rect);
        if let Some(i) = chosen {
            self.mark_choose(&ctx, i, scope);
        }
    }

    /// Composer.svelte's pill over the composer: h-7 rounded-full border bg-muted px-2.5, check-circle, "Isso foi
    /// entregue" and a muted "Responder"; a click opens the request.
    pub(crate) fn mark_done_pill(&mut self, ui: &mut egui::Ui, scope: &str, p: &Palette) {
        let font = crate::ds::font(14.0, 500);
        let lay = |t: &str, c| ui.fonts_mut(|f| f.layout_no_wrap(t.to_string(), font.clone(), c));
        let (a, b) = (lay(tr("Isso foi entregue"), p.foreground), lay(tr("Responder"), p.muted_fg));
        let w = 10.0 + 14.0 + 6.0 + a.size().x + 6.0 + b.size().x + 10.0;
        ui.add_space(4.0);
        let (r, resp) = ui.allocate_exact_size(vec2(w.min(ui.available_width()), 28.0), Sense::click());
        self.hits.insert("mark_done_pill".into(), r);
        let fill = if resp.hovered() { p.accent } else { p.muted };
        ui.painter().rect(r, radius::FULL, fill, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
        let mut x = r.left() + 10.0;
        icons::paint(ui.painter(), egui::Rect::from_min_size(pos2(x, r.center().y - 7.0), vec2(14.0, 14.0)), Icon::CircleCheck, 14.0, p.foreground);
        x += 14.0 + 6.0;
        let aw = a.size().x;
        ui.painter().galley(pos2(x, r.center().y - a.size().y / 2.0), a, p.foreground);
        x += aw + 6.0;
        ui.painter().galley(pos2(x, r.center().y - b.size().y / 2.0), b, p.muted_fg);
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.clicked() {
            self.comp.mark.typing = None;
            self.comp.mark.opened = Some(scope.to_string());
        }
        ui.add_space(8.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn room(tasks: &[&str], msgs: Vec<Message>) -> Room {
        let epic: Epic = serde_json::from_value(json!({
            "id": "t1", "title": "Thread",
            "tasks": tasks.iter().enumerate().map(|(i, s)| json!({"id": i.to_string(), "title": "x", "status": s})).collect::<Vec<_>>(),
        }))
        .unwrap();
        let mut r: Room = serde_json::from_value(json!({"room_id": "r1", "title": "Sala"})).unwrap();
        r.members = vec!["me@x.test @me".into()];
        r.epics = vec![epic];
        r.messages = msgs;
        r
    }

    fn msg(id: i64, agent: bool, shipped: bool) -> Message {
        Message { id, epic_id: Some("t1".into()), from: "me@x.test".into(), by_agent: agent, shipped, text: "x".into(), ..Default::default() }
    }

    #[test]
    fn offers_when_every_task_is_done() {
        let me = "me@x.test";
        assert!(offers(&room(&["done", "done"], vec![]), "t1", me));
        assert!(!offers(&room(&["done", "doing"], vec![]), "t1", me), "a task still open");
        assert!(!offers(&room(&[], vec![]), "t1", me), "a thread with no tasks");
        assert!(!offers(&room(&["done"], vec![]), "t1", "other@x.test"), "not a member");
        let mut r = room(&["done"], vec![]);
        r.epics[0].status = "done".into();
        assert!(!offers(&r, "t1", me), "already done");
        r.epics[0].status = "dismissed".into();
        assert!(!offers(&r, "t1", me), "dismissed is closed too");
    }

    #[test]
    fn each_request_starts_on_its_first_option_and_a_writer_gets_the_pill() {
        let me = "me@x.test";
        let shipped = room(&["done"], vec![msg(5, true, true)]);
        let mut m = MarkDone::default();
        assert_eq!(m.ask(Some(&shipped), "t1", me, "r1:t1", false), Ask::Open);
        m.focus = 2;
        assert_eq!(m.ask(Some(&shipped), "t1", me, "r1:t1", false), Ask::Open);
        assert_eq!(m.focus, 2, "kept while it stays open");
        m.ask(None, "t1", me, "r1:t1", false);
        assert_eq!(m.ask(Some(&shipped), "t1", me, "r1:t1", false), Ask::Open);
        assert_eq!(m.focus, 0, "opened again: the first option");
        // writing in the composer when the launch lands: the pill, not the composer taken away
        let mut w = MarkDone::default();
        assert_eq!(w.ask(Some(&shipped), "t1", me, "r1:t1", true), Ask::Pill);
        assert_eq!(w.ask(Some(&shipped), "t1", me, "r1:t1", false), Ask::Pill, "until the pill opens it");
    }

    #[test]
    fn a_mark_the_room_never_shows_lets_it_come_back() {
        let me = "me@x.test";
        let r = room(&["done"], vec![]);
        let mut m = MarkDone::default();
        let t0 = Instant::now();
        m.marked.insert(key(me, "r1", "t1"), t0);
        assert_eq!(m.ask_now(Some(&r), "t1", me, "r1:t1", false, t0 + Duration::from_secs(1)), Ask::None, "waits for the room");
        assert_eq!(m.ask_now(Some(&r), "t1", me, "r1:t1", false, t0 + MARK_WAIT), Ask::Pill, "still open: back");
    }

    #[test]
    fn a_launch_must_be_the_last_word() {
        let me = "me@x.test";
        assert!(launched(&room(&[], vec![msg(1, false, false), msg(2, true, true)]), "t1", me));
        assert!(!launched(&room(&[], vec![msg(2, true, true), msg(3, false, false)]), "t1", me), "a later post undoes it");
        assert!(!launched(&room(&["todo"], vec![msg(2, true, true)]), "t1", me), "an open task");
        assert!(!launched(&room(&[], vec![msg(2, true, false)]), "t1", me), "done alone does not count");
    }

    #[test]
    fn an_agent_question_waiting_hides_it() {
        let me = "me@x.test";
        let mut q = msg(3, true, false);
        q.choices = Some(json!({"options": ["Sim", "Não"]}));
        let r = room(&["done"], vec![q.clone()]);
        assert!(pending_question(&r, "t1"));
        let mut m = MarkDone::default();
        assert_eq!(m.ask(Some(&r), "t1", me, "r1:t1", false), Ask::None);
        q.choices = Some(json!({"options": ["Sim", "Não"], "closed": true}));
        assert_eq!(m.ask(Some(&room(&["done"], vec![q])), "t1", me, "r1:t1", false), Ask::Pill, "a closed question does not wait");
    }

    #[test]
    fn folded_until_opened_and_dismissed_for_good() {
        let me = "me@x.test";
        let scope = "r1:t1";
        let mut m = MarkDone::default();
        let done = room(&["done"], vec![]);
        assert_eq!(m.ask(Some(&done), "t1", me, scope, false), Ask::Pill, "no launch: the pill");
        m.opened = Some(scope.into());
        assert_eq!(m.ask(Some(&done), "t1", me, scope, false), Ask::Open);
        let shipped = room(&["done"], vec![msg(5, true, true)]);
        let mut fresh = MarkDone::default();
        assert_eq!(fresh.ask(Some(&shipped), "t1", me, scope, false), Ask::Open, "a launch opens it");
        fresh.typing = Some(scope.into());
        assert_eq!(fresh.ask(Some(&shipped), "t1", me, scope, false), Ask::Pill, "Esc: the composer, with the pill");
        fresh.dismissed.insert(key(me, "r1", "t1"));
        assert_eq!(fresh.ask(Some(&shipped), "t1", me, scope, false), Ask::None, "Ainda não");
        assert_eq!(fresh.typing, None);
    }
}
