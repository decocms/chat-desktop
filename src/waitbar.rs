//! The thread's waits on you over a room's composer (web Composer.svelte + ComposerAsk.svelte, waits/doneAction.ts,
//! chat #921). The highest wait of the open thread (b › m, then the oldest) starts folded as a pill over the
//! composer: its icon, its title and "Responder". The pill opens the bar in the composer's place: the title, the
//! wait's text and its numbered actions (1–9, ↑/↓ and Enter, Esc writes):
//!   m  a message for you:   Responder (your reply resolves it) · Feito (resolves it, with Desfazer)
//!   b  your agent stuck:    Responder · Feito
//! Responder hands over to the composer (a reply to the message that waits); the pill comes back over it. ✓ Feito
//! leaves at once and waits 5 s for Desfazer before `POST /api/waits/resolve` (sent at once when you leave the
//! thread or quit). Every wait in /api/me is the reader's own, so Feito only ever shows to the person the wait is
//! for. Not on the home (its workspace has its own item actions).
//! A task of yours in review (t) has no bar and no actions ("Pedido de ok", decocms/chat#1660, Pamela, deco.chat
//! thread 3bf05c29): a chip over the composer goes to the agent's message that asks for the ok (the wait's
//! `about.msg`), scrolled to the middle and lit as a `#m` link (jump.rs); with several, each click goes to the next
//! one, the oldest first (`review_jumps`, `review_chip`). You answer the agent there, in the conversation.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use egui::{Align2, Color32, FontId, Frame, Key, Margin, Rect, Sense, Stroke, Vec2, pos2, vec2};
use serde_json::{Value, json};

use crate::api::Wait;
use crate::ds::radius;
use crate::i18n::{tr, tr_in, trf_in};
use crate::icons::{self, Icon};
use crate::md::semibold;
use crate::theme::Palette;
use crate::{App, View};

/// ✓ Feito's window for Desfazer (web UNDO_MS).
pub const UNDO: Duration = Duration::from_secs(5);

/// The kinds the bar handles in a room, highest first (web firstDone(waits, ["b", "m"])).
const ROOM_KINDS: [char; 2] = ['b', 'm'];

/// What a t wait's `about` says that the chip reads (decocms/chat shared/reviewAsk.ts `ReviewAsk`), every part
/// optional: the agent that asks for the ok (its @name, no `@`) and the id of its message that asks. The `about` also
/// carries a summary and a link, which no surface here shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Review {
    pub agent: Option<String>,
    pub msg: Option<i64>,
}

/// A t wait's ask (web `reviewAsk`): an older row has no `about`, and a value that is not this JSON says nothing.
pub fn review(about: Option<&str>) -> Review {
    let Some(v) = about.and_then(|a| serde_json::from_str::<Value>(a).ok()).filter(Value::is_object) else { return Review::default() };
    Review { agent: v["agent"].as_str().filter(|s| !s.is_empty()).map(String::from), msg: v["msg"].as_i64().filter(|id| *id > 0) }
}

/// The agent's name as the chip says it (web `reviewAgentName`): "claude" → "Claude".
pub fn agent_name(agent: &str) -> String {
    let mut c = agent.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// The thread's tasks of yours in review that have a message to go to (web doneAction.ts `reviewJumps`): each t wait
/// whose `about` names the agent's ask, with that message's id, the oldest ask first (each click on the chip goes to
/// the next one). A wait with no message (an older row, a review a person chose with no agent post) is not in the
/// chip: the Inbox still lists it. Not one done here a moment ago.
pub fn review_jumps<'a>(waits: &'a [Wait], room: &str, thread: &str, done: &HashSet<String>) -> Vec<(&'a Wait, i64)> {
    let mut jumps: Vec<(&Wait, i64)> = waits
        .iter()
        .filter(|w| w.book_id == room && w.thread == thread && w.r#ref.starts_with('t') && !done.contains(&key(room, &w.r#ref)))
        .filter_map(|w| review(w.about.as_deref()).msg.map(|m| (w, m)))
        .collect();
    jumps.sort_by_key(|(_, m)| *m);
    jumps
}

/// The chip's words (web doneAction.ts `reviewChip`): "<Agent> pede seu ok · <task>" for one (no agent named: "Um
/// agent"), "N esperando você" for two or more; then its muted call, "Ver", or "Próximo" once a click went to one of
/// several (web `jumpAt > 0`).
pub fn review_chip(jumps: &[(&Wait, i64)], at: usize, en: bool) -> (String, &'static str) {
    let Some((first, _)) = jumps.first() else { return (String::new(), "") };
    let call = tr_in(en, if jumps.len() > 1 && at > 0 { "Próximo" } else { "Ver" });
    if jumps.len() > 1 {
        return (trf_in(en, "{n} esperando você", &[("n", &jumps.len().to_string())]), call);
    }
    let name = review(first.about.as_deref()).agent.map(|a| agent_name(&a)).unwrap_or_else(|| tr_in(en, "Um agent").to_string());
    let task = first.text.split_whitespace().collect::<Vec<_>>().join(" ");
    (format!("{} · {task}", trf_in(en, "{name} pede seu ok", &[("name", &name)])), call)
}

/// A pill over the composer (web data-ask-pill, data-review-chip): h-7 rounded-full border bg-muted (accent under the
/// pointer) px-2.5, text-xs medium: a 12 px icon, the words (cut to fit) and the call muted after them. `mark`: the
/// parity check's names (`<mark>`, `<mark>.title`, `<mark>.more`).
fn pill(ui: &mut egui::Ui, icon: Icon, words: String, call: &str, mark: Option<&str>, p: &Palette) -> egui::Response {
    let font = crate::ds::font(12.0, crate::ds::weight::MEDIUM);
    let title = ui.fonts_mut(|f| f.layout_no_wrap(words.clone(), font.clone(), p.foreground));
    let more = ui.fonts_mut(|f| f.layout_no_wrap(call.to_string(), font.clone(), p.muted_fg));
    let full = 10.0 + 12.0 + 6.0 + title.size().x + 6.0 + more.size().x + 10.0;
    let width = full.min(ui.available_width());
    let (r, resp) = ui.allocate_exact_size(vec2(width, 28.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let pa = ui.painter();
    pa.rect(r, r.height() / 2.0, if resp.hovered() { p.accent } else { p.muted }, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    let mut x = r.left() + 10.0;
    icons::paint(pa, Rect::from_center_size(pos2(x + 6.0, r.center().y), Vec2::splat(12.0)), icon, 12.0, p.foreground);
    x += 12.0 + 6.0;
    let room_for_title = (r.right() - 10.0 - more.size().x - 6.0 - x).max(0.0);
    let title = if title.size().x > room_for_title {
        let mut job = egui::text::LayoutJob::simple_singleline(words, font, p.foreground);
        job.wrap = egui::text::TextWrapping::truncate_at_width(room_for_title);
        ui.fonts_mut(|f| f.layout_job(job))
    } else {
        title
    };
    let tw = title.size().x;
    let at = pos2(x, r.center().y - title.size().y / 2.0);
    if let Some(m) = mark {
        crate::parity::mark(ui, &format!("{m}.title"), Rect::from_min_size(at, title.size()));
    }
    pa.galley(at, title, p.foreground);
    x += tw + 6.0;
    let at = pos2(x, r.center().y - more.size().y / 2.0);
    if let Some(m) = mark {
        crate::parity::mark(ui, &format!("{m}.more"), Rect::from_min_size(at, more.size()));
        crate::parity::mark(ui, m, r); // web [data-ask-pill]
    }
    pa.galley(at, more, p.muted_fg);
    resp
}

/// What an action does (web DoneEffect, the kinds a room's bar uses).
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// The composer takes the turn (its reply resolves the wait on the server).
    Compose,
    /// The wait is done here: `undo`, after Desfazer's window.
    Resolve { undo: bool },
}

/// One button of the bar (web DoneAction).
#[derive(Clone, Debug, PartialEq)]
pub struct Action {
    /// In Portuguese (`tr` translates it).
    pub label: &'static str,
    pub effect: Effect,
    /// The main action: drawn in the foreground; the others muted (but Compose).
    pub primary: bool,
}

/// A wait's kind, when the room's bar handles it.
fn kind(w: &Wait) -> Option<char> {
    w.r#ref.chars().next().filter(|k| ROOM_KINDS.contains(k))
}

/// The bar's title (web doneTitle), in Portuguese.
pub fn title(w: &Wait) -> &'static str {
    match kind(w) {
        Some('b') => "Seu agent espera você no terminal",
        Some('m') => "Uma mensagem pra você",
        _ => "",
    }
}

/// The pill's and the bar's icon (web BADGE_ICON: b alert-circle, m at-sign; t check, the review chip's).
fn icon(w: &Wait) -> Icon {
    match kind(w) {
        Some('b') => Icon::CircleAlert,
        _ => Icon::AtSign,
    }
}

/// The actions for a wait, the main one first, "Outra coisa…" last when none hands over to the composer (web
/// doneActions + ComposerAsk waitActions).
pub fn actions(w: &Wait) -> Vec<Action> {
    let mut list = match kind(w) {
        Some('m' | 'b') => vec![
            Action { label: "Responder", effect: Effect::Compose, primary: true },
            Action { label: "Feito", effect: Effect::Resolve { undo: true }, primary: false },
        ],
        _ => vec![],
    };
    if !list.is_empty() && !list.iter().any(|a| a.effect == Effect::Compose) {
        list.push(Action { label: "Outra coisa…", effect: Effect::Compose, primary: false });
    }
    list
}

/// The thread's wait the bar shows: the highest kind, then the oldest; not one done here a moment ago.
pub fn first<'a>(waits: &'a [Wait], room: &str, thread: &str, done: &HashSet<String>) -> Option<&'a Wait> {
    waits
        .iter()
        .filter(|w| w.book_id == room && w.thread == thread && kind(w).is_some() && !done.contains(&key(room, &w.r#ref)))
        .min_by_key(|w| (kind(w).and_then(|k| ROOM_KINDS.iter().position(|x| *x == k)), w.ts))
}

/// A wait's key here (web `${room}/${ref}`: a ref is unique only in its room).
pub fn key(room: &str, r: &str) -> String {
    format!("{room}/{r}")
}

/// ✓ Feito held for Desfazer.
pub struct Undo {
    pub key: String,
    pub book_id: String,
    pub r#ref: String,
    pub thread: String,
    pub at: Instant,
}

/// A wait write on its way (web: a resolve's commit).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sent {
    /// ✓ Feito's `/api/waits/resolve`: the wait is off the bar already; a refusal brings it back.
    Resolve,
}

/// The bar's state across frames.
#[derive(Default)]
pub struct WaitBar {
    /// The (room:thread) whose pill was opened into the bar.
    opened: Option<String>,
    /// The (room:thread) whose composer has the turn (Responder, Esc): the pill over it.
    chat_in: Option<String>,
    /// Waits done here (room/ref): off the bar and every list at once (`App::waits`), until /api/me no longer has them.
    pub done: HashSet<String>,
    /// The waits `done` took out of `App::waits`, to put back if Desfazer or a refusal brings them back.
    held: HashMap<String, Wait>,
    /// ✓ Feito waiting for Desfazer.
    pub undo: Option<Undo>,
    /// The focused action (↑/↓, Enter).
    focus_at: usize,
    /// The writes on their way, by wait (room/ref): each answer is its own wait's (two Feitos' resolves can be in
    /// flight together).
    pub sending: HashMap<String, Sent>,
    /// The review chip: the ask its next click goes to (an index into `review_jumps`), and the asks it was counted
    /// for (room:thread and their ids): another set starts again at the oldest (web Composer `jumpAt`, `jumpKey`).
    review_at: usize,
    review_for: String,
    /// DECO_WAITBAR read (at the first wait shown).
    env_done: bool,
    /// Under a probe: what the bar did, and when (the interaction checks' verdicts read it).
    pub trace: Vec<(Instant, String)>,
}

impl WaitBar {
    /// /api/me answered: a wait it no longer lists needs no hiding.
    pub fn keep_listed(&mut self, waits: &[Wait]) {
        let listed: HashSet<String> = waits.iter().map(|w| key(&w.book_id, &w.r#ref)).collect();
        let held = self.undo.as_ref().map(|u| u.key.clone());
        self.done.retain(|k| listed.contains(k) || Some(k) == held.as_ref() || self.sending.contains_key(k));
        let done = &self.done;
        self.held.retain(|k, _| done.contains(k));
    }

    /// `waits` (a fresh /api/me list) without the ones done here: what every list and number reads.
    pub fn without_done(&self, mut waits: Vec<Wait>) -> Vec<Wait> {
        waits.retain(|w| !self.done.contains(&key(&w.book_id, &w.r#ref)));
        waits
    }

    /// Makes `waits` agree with `done` for `k` (web resolve intent: the wait leaves every list while it is held, and
    /// comes back when Desfazer or a refusal lets it go): out of the list into `held`, or back from it.
    pub fn sync(&mut self, waits: &mut Vec<Wait>, k: &str) {
        if self.done.contains(k) {
            if let Some(i) = waits.iter().position(|w| key(&w.book_id, &w.r#ref) == k) {
                self.held.insert(k.to_string(), waits.remove(i));
            }
        } else if let Some(w) = self.held.remove(k)
            && !waits.iter().any(|x| key(&x.book_id, &x.r#ref) == k)
        {
            waits.push(w);
        }
    }

    /// The write for `k` answered (web Composer resolved): a refused resolve brings the wait back (the web shows no
    /// error for it either: Composer's commit only drops it from doneHere).
    pub fn answered(&mut self, k: &str, ok: bool) {
        match (self.sending.remove(k), ok) {
            (Some(Sent::Resolve), false) => {
                self.done.remove(k);
            }
            (Some(Sent::Resolve), true) | (None, _) => {}
        }
    }

    /// `DECO_WAITBAR=open` (the parity check): the first pill shown opens, once.
    fn open_from_env(&mut self, scope: &str) {
        if !self.env_done {
            self.env_done = true;
            if std::env::var("DECO_WAITBAR").is_ok_and(|v| v == "open") {
                self.opened = Some(scope.to_string());
            }
        }
    }
}

/// What the composer's slot shows for the open thread.
pub enum Show {
    /// No wait: the composer alone (with the Desfazer line, if any).
    None,
    /// The pill over the composer.
    Pill(Wait),
    /// The bar in the composer's place.
    Bar(Wait),
}

impl App {
    /// A step of the bar, kept for the probe's verdict (nothing kept otherwise).
    fn wait_trace(&mut self, s: String) {
        if self.probe.is_some() {
            self.wbar.trace.push((Instant::now(), s));
        }
    }

    /// The interaction checks' verdicts (DECO_PROBE=…waitbar…, scripts in probe.rs, the server's side in
    /// bench/waitbar.ts): None while a write is on its way, or Desfazer's window still open.
    pub(crate) fn wait_verdict(&mut self, name: &str, late: bool) -> Option<(bool, String)> {
        let show = match self.wait_show() {
            Show::None => "none",
            Show::Pill(_) => "pill",
            Show::Bar(_) => "bar",
        };
        let steps: Vec<&str> = self.wbar.trace.iter().map(|(_, s)| s.split(' ').next().unwrap_or("")).collect();
        let ended = steps.last().is_some_and(|s| *s == "landed" || *s == "failed");
        let at = |k: &str| self.wbar.trace.iter().find(|(_, s)| s.starts_with(k)).map(|(t, _)| *t);
        let held = at("hold").zip(at("send")).map(|(h, s)| s.duration_since(h));
        let detail = format!("shows {show}, trace {:?}, held {held:?}, view {:?}", self.wbar.trace.iter().map(|(_, s)| s.as_str()).collect::<Vec<_>>(), self.view);
        let pass = match name {
            // Esc: the composer back, the pill over it, nothing sent
            "waitbar_esc" => steps == ["compose"] && show == "pill" && self.hits.contains_key("composer") && !self.hits.contains_key("wait_bar"),
            // a task of yours in review with no ask to go to (a person chose the review): no pill, no bar, no chip
            "waitbar_review_none" => steps.is_empty() && show == "none" && !self.hits.contains_key("review_chip") && self.hits.contains_key("composer"),
            // Feito, Desfazer: the same wait back, folded as the pill (the web's Composer forgets `opened` once the thread
            // has no wait); nothing sent once its window would have closed
            "write_waitbar_undo" => {
                if at("undo").is_some_and(|t| t.elapsed() < UNDO + Duration::from_secs(1)) && !late {
                    return None;
                }
                steps == ["hold", "undo"] && show == "pill" && self.nav.swallowed.is_none()
            }
            // Feito, no Desfazer: sent when its 5 s close (not before), landed, the wait gone
            "write_waitbar_feito" => {
                if !ended && !late {
                    return None;
                }
                steps == ["hold", "send", "landed"] && held.is_some_and(|d| d >= UNDO && d < UNDO + Duration::from_secs(2)) && show == "none"
            }
            // Feito, then out of the thread: sent at once (well before 5 s), landed
            "write_waitbar_leave" => {
                if !ended && !late {
                    return None;
                }
                steps == ["hold", "send", "landed"] && held.is_some_and(|d| d < Duration::from_secs(2)) && self.view == View::Main
            }
            _ => return Some((false, format!("no verdict for {name}"))),
        };
        Some((pass, detail))
    }

    fn wait_scope(&self) -> Option<(String, String)> {
        let room = self.room_id.clone()?;
        let thread = match &self.view {
            View::Main => "main".to_string(),
            View::Epic(e) => e.clone(),
        };
        Some((room, thread))
    }

    /// The open thread's wait, folded or open (web Composer: holding, folded, chatting).
    pub(crate) fn wait_show(&mut self) -> Show {
        let Some((room, thread)) = self.wait_scope().filter(|_| !self.nav.home) else { return Show::None };
        let scope = format!("{room}:{thread}");
        let Some(w) = first(&self.waits, &room, &thread, &self.wbar.done).cloned() else {
            (self.wbar.opened, self.wbar.chat_in) = (None, None);
            return Show::None;
        };
        self.wbar.open_from_env(&scope);
        let folded = self.wbar.opened.as_deref() != Some(&scope);
        if folded || self.wbar.chat_in.as_deref() == Some(&scope) { Show::Pill(w) } else { Show::Bar(w) }
    }

    /// Once a frame: Desfazer's window closed, or you left its thread: ✓ Feito goes to the server.
    pub(crate) fn wait_frame(&mut self, ctx: &egui::Context) {
        let here = self.wait_scope();
        let Some(u) = &self.wbar.undo else { return };
        let left = here.as_ref().is_none_or(|(r, t)| *r != u.book_id || *t != u.thread) || self.nav.home;
        if left || u.at.elapsed() >= UNDO {
            self.wait_commit();
        } else {
            ctx.request_repaint_after(UNDO.saturating_sub(u.at.elapsed()));
        }
    }

    /// `wbar.sync` on the app's list, and the numbers again.
    fn wait_sync(&mut self, k: &str) {
        self.wbar.sync(&mut self.waits, k);
        self.recount();
    }

    /// Sends what Desfazer held (its window closed, the thread left, the app quitting).
    pub(crate) fn wait_commit(&mut self) {
        let Some(u) = self.wbar.undo.take() else { return };
        self.wait_trace(format!("send resolve {}", u.r#ref));
        let body = json!({"book_id": u.book_id, "ref": u.r#ref, "thread": u.thread});
        self.wait_send(u.key, Sent::Resolve, "wait_resolve", move |pe| pe.api_post("/api/waits/resolve", body));
    }

    /// A wait's write, as the person. Its answer names its wait (`{key, error?}`), so writes in flight together each
    /// settle their own. `nav.busy` is left as it was: the bar has its own busy state, and another panel's write on its
    /// way must not be re-enabled by this one's answer.
    fn wait_send(&mut self, k: String, how: Sent, kind: &'static str, f: impl FnOnce(&mut crate::person::Person) -> anyhow::Result<Value> + Send + 'static) {
        let busy = self.nav.busy;
        let key = k.clone();
        let sent = self.person_write(kind, k.clone(), move |pe| {
            Ok(match f(pe) {
                Ok(_) => json!({"key": key}),
                Err(e) => json!({"key": key, "error": e.to_string()}),
            })
        });
        self.nav.busy = busy;
        if sent {
            self.wbar.sending.insert(k, how);
        } else if how == Sent::Resolve {
            // not sent (a check that doesn't write): the wait is not left hidden for a resolve that never goes
            self.wbar.done.remove(&k);
            self.wait_sync(&k);
        }
    }

    /// A wait write answered (panels.rs nav_frame). An Err here is the person's session itself (no login): every
    /// wait write on its way went through it, so each is refused.
    pub(crate) fn wait_wrote(&mut self, r: Result<Value, String>) {
        let (keys, error) = match &r {
            Ok(v) => (v["key"].as_str().map(String::from).into_iter().collect(), v["error"].as_str().map(String::from)),
            Err(e) => (self.wbar.sending.keys().cloned().collect::<Vec<_>>(), Some(e.clone())),
        };
        self.wait_trace(match &error {
            None => "landed".into(),
            Some(e) => format!("failed {e}"),
        });
        if let Some(e) = &error {
            eprintln!("error: wait: {e}");
        }
        for k in keys {
            self.wbar.answered(&k, error.is_none());
            self.wait_sync(&k);
        }
    }

    /// The pill over the composer (web data-ask-pill): its icon, the title, and "Responder" muted. A click opens the
    /// bar.
    pub(crate) fn wait_pill(&mut self, ui: &mut egui::Ui, w: &Wait, p: &Palette) {
        let r = pill(ui, icon(w), tr(title(w)).to_string(), tr("Responder"), Some("waits.pill"), p);
        self.hits.insert("wait_pill".into(), r.rect);
        if r.clicked() {
            if let Some((room, thread)) = self.wait_scope() {
                let scope = format!("{room}:{thread}");
                (self.wbar.opened, self.wbar.chat_in, self.wbar.focus_at) = (Some(scope), None, 0);
            }
        }
    }

    /// The open thread's tasks of yours in review with an ask to go to (`review_jumps`): each ask's message, the oldest
    /// first, and the task's wait (for the chip's words). A new set (another thread, an ask more or less) starts the
    /// chip again at the oldest (web Composer `jumpKey`).
    fn review_asks(&mut self) -> Vec<(Wait, i64)> {
        let Some((room, thread)) = self.wait_scope().filter(|_| !self.nav.home) else { return vec![] };
        let jumps: Vec<(Wait, i64)> = review_jumps(&self.waits, &room, &thread, &self.wbar.done).into_iter().map(|(w, m)| (w.clone(), m)).collect();
        let set = format!("{room}:{thread}:{}", jumps.iter().map(|(_, m)| m.to_string()).collect::<Vec<_>>().join(","));
        if self.wbar.review_for != set {
            (self.wbar.review_for, self.wbar.review_at) = (set, 0);
        }
        jumps
    }

    /// Whether the open thread has the review chip ("Pedido de ok"): the composer draws it beside the wait's pill.
    pub(crate) fn has_review_chip(&mut self) -> bool {
        !self.review_asks().is_empty()
    }

    /// The review chip over the composer (web Composer data-review-chip, decocms/chat#1660): the pill's look, the t
    /// badge's check, "<Agent> pede seu ok · <task>" or "N esperando você", and "Ver" (or "Próximo") muted. A click
    /// goes to the next ask as a `#m` link does (jump.rs `jump_to`: the thread scrolls it to the middle and lights it),
    /// then the one after, the oldest first, round again after the last.
    pub(crate) fn review_chip_ui(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let asks = self.review_asks();
        if asks.is_empty() {
            return;
        }
        let at = self.wbar.review_at % asks.len();
        let (words, call) = {
            let jumps: Vec<(&Wait, i64)> = asks.iter().map(|(w, m)| (w, *m)).collect();
            review_chip(&jumps, at, crate::i18n::english())
        };
        let r = pill(ui, Icon::Check, words, call, None, p);
        self.hits.insert("review_chip".into(), r.rect);
        if r.clicked() {
            let (w, msg) = &asks[at];
            self.wbar.review_at = (at + 1) % asks.len();
            self.wait_trace(format!("jump {} {msg}", w.r#ref));
            self.jump_to(*msg, Some(w.thread.clone()).filter(|t| t != "main"));
        }
    }

    /// "✓ Feito · Desfazer" under the pill while ✓ Feito's window is open (web data-done-undo): px-2 pt-2 text-xs.
    pub(crate) fn wait_undo_line(&mut self, ui: &mut egui::Ui, p: &Palette) {
        if self.wbar.undo.is_none() {
            return;
        }
        ui.add_space(4.0);
        let font = FontId::proportional(12.0);
        let done = ui.fonts_mut(|f| f.layout_no_wrap(tr("Feito").to_string(), font.clone(), p.muted_fg));
        let undo = ui.fonts_mut(|f| f.layout_no_wrap(tr("Desfazer").to_string(), crate::ds::font(12.0, crate::ds::weight::MEDIUM), p.foreground));
        let h = done.size().y.max(16.0);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
        let pa = ui.painter();
        icons::paint(pa, Rect::from_center_size(pos2(r.left() + 6.0, r.center().y), Vec2::splat(12.0)), Icon::Check, 12.0, p.muted_fg);
        let x = r.left() + 12.0 + 8.0;
        let dw = done.size().x;
        pa.galley(pos2(x, r.center().y - done.size().y / 2.0), done, p.muted_fg);
        let b = Rect::from_min_size(pos2(x + dw + 8.0, r.center().y - undo.size().y / 2.0), undo.size());
        let resp = ui.interact(b, egui::Id::new("wait_undo"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.hovered() {
            ui.painter().hline(b.x_range(), b.bottom(), Stroke::new(1.0, p.foreground));
        }
        ui.painter().galley(b.min, undo, p.foreground);
        self.hits.insert("wait_undo".into(), b);
        if resp.clicked() {
            if let Some(u) = self.wbar.undo.take() {
                self.wbar.done.remove(&u.key);
                self.wait_sync(&u.key);
                self.wait_trace(format!("undo {}", u.r#ref));
            }
        }
    }

    /// The bar in the composer's place (web ComposerAsk's wait: COMPOSER_FRAME, COMPOSER_BOX p-3 gap-3): a 24 px icon
    /// box (bg-background, destructive for b, else the brand purple), the title (medium, 24 px line) and the wait's
    /// text (muted, 20 px lines, 3 at most), the actions (38 tall rounded-lg bg-background, a 20 px numbered box) and
    /// the keys' hint (16 px line).
    pub(crate) fn wait_bar(&mut self, ui: &mut egui::Ui, w: &Wait, p: &Palette) {
        let list = actions(w);
        let n = list.len();
        let mut chose: Option<usize> = None;
        let k = self.room_id.as_deref().map(|r| key(r, &w.r#ref)).unwrap_or_default();
        let busy = self.wbar.sending.contains_key(&k);
        // its keys only when nothing else has them: a text field, a dialog, a menu or popup, ⌘K, the switcher
        if !busy && !self.keys_elsewhere(ui.ctx()) {
            let keys = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
            ui.input_mut(|i| {
                if let Some(k) = keys.iter().take(n).position(|&k| i.consume_key(egui::Modifiers::NONE, k)) {
                    chose = Some(k);
                } else if i.consume_key(egui::Modifiers::NONE, Key::ArrowDown) {
                    self.wbar.focus_at = (self.wbar.focus_at + 1) % n.max(1);
                } else if i.consume_key(egui::Modifiers::NONE, Key::ArrowUp) {
                    self.wbar.focus_at = (self.wbar.focus_at + n.max(1) - 1) % n.max(1);
                } else if i.consume_key(egui::Modifiers::NONE, Key::Enter) {
                    chose = Some(self.wbar.focus_at.min(n.saturating_sub(1)));
                } else if i.consume_key(egui::Modifiers::NONE, Key::Escape) {
                    chose = list.iter().position(|a| a.effect == Effect::Compose);
                }
            });
        }
        let accent = if w.r#ref.starts_with('b') { p.destructive } else { p.purple_text };
        let card = Frame::new().fill(p.muted).corner_radius(radius::XL).inner_margin(Margin::same(12)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 12.0;
            // the head: icon box, title, text
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.add_space(0.0);
                let (b, _) = ui.allocate_exact_size(vec2(24.0, 26.0), Sense::hover());
                let b = Rect::from_min_size(b.min + vec2(0.0, 2.0), Vec2::splat(24.0));
                ui.painter().rect_filled(b, radius::MD, p.background);
                icons::paint(ui.painter(), b, icon(w), 14.0, accent);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let head = ui.fonts_mut(|f| f.layout(tr(title(w)).to_string(), semibold(14.0), p.foreground, ui.available_width()));
                    let (hr, _) = ui.allocate_exact_size(vec2(ui.available_width(), head.size().y.max(24.0)), Sense::hover());
                    let at = pos2(hr.left(), hr.center().y - head.size().y / 2.0);
                    crate::parity::mark(ui, "waits.bar.title", Rect::from_min_size(at, head.size()));
                    ui.painter().galley(at, head, p.foreground);
                    if !w.text.is_empty() {
                        let mut job = egui::text::LayoutJob::simple(w.text.clone(), FontId::proportional(14.0), p.muted_fg, ui.available_width());
                        job.wrap.max_rows = 3;
                        // text-sm's 20 px lines
                        job.sections.iter_mut().for_each(|s| s.format.line_height = Some(20.0));
                        let g = ui.fonts_mut(|f| f.layout_job(job));
                        let (tr_, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y), Sense::hover());
                        crate::parity::mark(ui, "waits.bar.text", Rect::from_min_size(tr_.min, g.size()));
                        ui.painter().galley(tr_.min, g, p.muted_fg);
                    }
                });
            });
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                for (i, a) in list.iter().enumerate() {
                    // py-2 around a 20 px line, and its 1 px border: 38
                    let (row, r) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), if busy { Sense::hover() } else { Sense::click() });
                    let r = r.on_hover_cursor(if busy { egui::CursorIcon::Default } else { egui::CursorIcon::PointingHand });
                    self.hits.insert(format!("wait_action_{i}"), row);
                    let fade = if busy { 0.6 } else { 1.0 };
                    let edge = if (r.hovered() && !busy) || self.wbar.focus_at == i { p.border } else { Color32::TRANSPARENT };
                    let pa = ui.painter();
                    pa.rect(row, radius::LG, p.background, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
                    let num = Rect::from_center_size(pos2(row.left() + 12.0 + 10.0, row.center().y), Vec2::splat(20.0));
                    pa.rect_stroke(num, radius::MD, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                    if i < 9 {
                        pa.text(num.center(), Align2::CENTER_CENTER, (i + 1).to_string(), FontId::proportional(12.0), p.muted_fg.gamma_multiply(fade));
                    }
                    let muted = !a.primary && a.effect != Effect::Compose;
                    let color = if muted { p.muted_fg } else { p.foreground }.gamma_multiply(fade);
                    let mut job = egui::text::LayoutJob::simple_singleline(tr(a.label).to_string(), FontId::proportional(14.0), color);
                    job.wrap = egui::text::TextWrapping::truncate_at_width((row.right() - 12.0 - (num.right() + 12.0)).max(8.0));
                    let g = ui.fonts_mut(|f| f.layout_job(job));
                    let at = pos2(num.right() + 12.0, row.center().y - g.size().y / 2.0);
                    crate::parity::mark(ui, &format!("waits.bar.label{i}"), Rect::from_min_size(at, g.size()));
                    crate::parity::mark(ui, &format!("waits.bar.num{i}"), num.shrink(4.0));
                    pa.galley(at, g, color);
                    if r.clicked() {
                        chose = Some(i);
                    }
                }
            });
            // web: "Enviando…" (text-xs muted) while its write is on its way
            if busy {
                ui.label(egui::RichText::new(tr("Enviando…")).size(12.0).color(p.muted_fg));
            }
            // text-xs on its 16 px line
            let hint = ui.fonts_mut(|f| f.layout_no_wrap(tr("1–9 escolhe · Enter confirma · Esc escreve").to_string(), FontId::proportional(12.0), p.muted_fg));
            let (hr, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
            let at = pos2(hr.left(), hr.center().y - hint.size().y / 2.0);
            crate::parity::mark(ui, "waits.bar.hint", Rect::from_min_size(at, hint.size()));
            ui.painter().galley(at, hint, p.muted_fg);
        });
        self.hits.insert("wait_bar".into(), card.response.rect);
        crate::parity::mark(ui, "waits.bar", card.response.rect); // web [data-composer-ask] > div (COMPOSER_BOX)
        if let Some(a) = chose.and_then(|i| list.get(i)).cloned() {
            self.wbar.focus_at = chose.unwrap_or(0);
            self.wait_act(w, a);
        }
    }

    /// One action of the bar (web ComposerAsk runWait).
    fn wait_act(&mut self, w: &Wait, a: Action) {
        let Some((room, thread)) = self.wait_scope() else { return };
        let k = key(&room, &w.r#ref);
        match a.effect {
            Effect::Compose => {
                // Responder: a reply to the message that waits (m, b), else a message in the thread
                let id: Option<i64> = w.r#ref.get(1..).and_then(|s| s.parse().ok()).filter(|_| w.r#ref.starts_with(['m', 'b']));
                let shown = id.filter(|id| self.room.as_ref().is_some_and(|r| r.messages.iter().any(|m| m.id == *id)));
                if shown.is_some() {
                    self.acts.reply = shown;
                }
                self.wbar.chat_in = Some(format!("{room}:{thread}"));
                self.focus_composer = true;
                self.wait_trace(format!("compose {}", w.r#ref));
            }
            Effect::Resolve { undo } => {
                self.wait_commit(); // an earlier one's window closes as this one opens
                self.wbar.done.insert(k.clone());
                self.wait_sync(&k);
                self.wait_trace(format!("hold {}", w.r#ref));
                self.wbar.undo = Some(Undo { key: k, book_id: room, r#ref: w.r#ref.clone(), thread: w.thread.clone(), at: Instant::now() });
                if !undo {
                    self.wait_commit();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(r: &str, thread: &str, ts: i64) -> Wait {
        Wait { book_id: "r1".into(), r#ref: r.into(), thread: thread.into(), text: "oi".into(), ts, ..Default::default() }
    }

    #[test]
    fn the_rules_per_kind_as_the_webs_done_action() {
        let labels = |r: &str| actions(&w(r, "main", 0)).into_iter().map(|a| a.label).collect::<Vec<_>>();
        assert_eq!(labels("m12"), ["Responder", "Feito"]);
        assert_eq!(labels("b3"), ["Responder", "Feito"]);
        assert!(labels("tk9").is_empty(), "a task in review has no card: its chip goes to the agent's ask");
        assert!(labels("a4").is_empty() && labels("e1").is_empty() && labels("ue1").is_empty(), "not the room bar's");
        assert_eq!(actions(&w("m1", "main", 0))[1].effect, Effect::Resolve { undo: true });
        assert_eq!(title(&w("b1", "main", 0)), "Seu agent espera você no terminal");
    }

    #[test]
    fn the_bar_shows_the_threads_highest_wait_then_the_oldest() {
        let waits = [w("m5", "main", 50), w("tk1", "main", 10), w("m2", "main", 20), w("b9", "e1", 5), w("ue2", "main", 1)];
        let none = HashSet::new();
        assert_eq!(first(&waits, "r1", "main", &none).map(|w| w.r#ref.as_str()), Some("m2"), "the oldest m");
        assert_eq!(first(&waits, "r1", "e1", &none).map(|w| w.r#ref.as_str()), Some("b9"));
        assert!(first(&waits, "r2", "main", &none).is_none(), "another room's");
        let done: HashSet<String> = [key("r1", "m2"), key("r1", "m5")].into_iter().collect();
        assert!(first(&waits, "r1", "main", &done).is_none(), "done here, and a task in review is not the bar's");
    }

    #[test]
    fn done_here_stays_off_until_me_drops_it() {
        let mut b = WaitBar::default();
        b.done.insert(key("r1", "m2"));
        b.done.insert(key("r1", "m3"));
        b.keep_listed(&[w("m2", "main", 0)]);
        assert_eq!(b.done.len(), 1, "m3 left /api/me: nothing to hide");
        b.sending.insert(key("r1", "m2"), Sent::Resolve);
        b.answered(&key("r1", "m2"), false);
        assert!(b.done.is_empty() && b.sending.is_empty(), "a refused resolve brings it back");
    }

    #[test]
    fn done_leaves_every_list_and_desfazer_brings_it_back() {
        let mut b = WaitBar::default();
        let mut waits = vec![w("m2", "main", 0), w("b3", "e1", 1)];
        let k = key("r1", "m2");
        b.done.insert(k.clone());
        b.sync(&mut waits, &k);
        assert_eq!(waits.iter().map(|w| w.r#ref.as_str()).collect::<Vec<_>>(), ["b3"], "off the list the Inbox and the rooms read");
        assert_eq!(b.without_done(vec![w("m2", "main", 0), w("b3", "e1", 1)]).len(), 1, "/api/me before the resolve lands: still off");
        b.done.remove(&k);
        b.sync(&mut waits, &k);
        assert!(waits.iter().any(|w| w.r#ref == "m2"), "Desfazer (or a refusal): back everywhere");
        b.sync(&mut waits, &k);
        assert_eq!(waits.len(), 2, "never twice");
    }

    #[test]
    fn writes_in_flight_together_settle_their_own_wait() {
        // Feito on m2 (its window closing as Feito on b3 opens): both resolves on their way
        let mut b = WaitBar::default();
        let (m, t) = (key("r1", "m2"), key("r1", "b3"));
        for k in [&m, &t] {
            b.done.insert(k.clone());
            b.sending.insert(k.clone(), Sent::Resolve);
        }
        b.keep_listed(&[w("m2", "main", 0), w("b3", "main", 0)]);
        assert!(b.done.contains(&m) && b.done.contains(&t), "in flight: still hidden");
        b.answered(&t, false);
        assert!(!b.done.contains(&t), "a refused resolve brings its own wait back");
        assert!(b.done.contains(&m) && b.sending.contains_key(&m), "the other write untouched");
        b.answered(&m, true);
        assert!(b.sending.is_empty() && b.done.contains(&m), "the resolve landed: hidden until /api/me drops it");
        b.keep_listed(&[w("b3", "main", 0)]);
        assert!(b.done.is_empty(), "m2 left /api/me");
    }

    fn review_wait(r: &str, thread: &str, about: Option<&str>, text: &str) -> Wait {
        Wait { about: about.map(String::from), text: text.into(), ..w(r, thread, 0) }
    }

    #[test]
    fn the_review_about_names_the_agent_and_its_ask() {
        assert_eq!(review(Some(r#"{"agent":"claude","summary":"s","url":"https://x.test","msg":42}"#)), Review { agent: Some("claude".into()), msg: Some(42) });
        assert_eq!(review(None), Review::default(), "an older row: no about");
        assert_eq!(review(Some("not json")), Review::default());
        assert_eq!(review(Some(r#"{"agent":"","msg":0}"#)), Review::default(), "an empty agent and no message say nothing");
        assert_eq!(agent_name("claude"), "Claude");
        assert_eq!(agent_name(""), "");
    }

    #[test]
    fn the_chip_goes_to_each_ask_oldest_first_and_skips_reviews_with_none() {
        let waits = [
            review_wait("tk2", "e1", Some(r#"{"agent":"codex","msg":90}"#), "Segunda"),
            review_wait("tk1", "e1", Some(r#"{"agent":"claude","msg":40}"#), "Primeira"),
            review_wait("tk3", "e1", None, "Sem pedido"),
            review_wait("tk4", "e2", Some(r#"{"msg":7}"#), "Outra thread"),
            review_wait("m5", "e1", None, "Uma menção"),
        ];
        let none = HashSet::new();
        let jumps = review_jumps(&waits, "r1", "e1", &none);
        assert_eq!(jumps.iter().map(|(w, m)| (w.r#ref.as_str(), *m)).collect::<Vec<_>>(), [("tk1", 40), ("tk2", 90)], "by the ask's id; no about.msg, no entry");
        assert!(review_jumps(&waits, "r2", "e1", &none).is_empty(), "another room's");
        let done: HashSet<String> = [key("r1", "tk1")].into_iter().collect();
        assert_eq!(review_jumps(&waits, "r1", "e1", &done).len(), 1, "done here: off the chip");
        // the words: one ask, two or more, "Ver" then "Próximo" once a click went to one of several
        assert_eq!(review_chip(&jumps, 0, false), ("2 esperando você".to_string(), "Ver"));
        assert_eq!(review_chip(&jumps, 1, false).1, "Próximo");
        assert_eq!(review_chip(&jumps, 1, true), ("2 waiting for you".to_string(), "Next"));
        let one = review_jumps(&waits, "r1", "e2", &none);
        assert_eq!(review_chip(&one, 0, false), ("Um agent pede seu ok · Outra thread".to_string(), "Ver"), "no agent named");
        assert_eq!(review_chip(&one, 1, false).1, "Ver", "one ask: always Ver");
        assert_eq!(review_chip(&jumps[1..], 0, false).0, "Codex pede seu ok · Segunda");
        assert_eq!(review_chip(&jumps[..1], 0, true).0, "Claude asks for your ok · Primeira");
        assert_eq!(review_chip(&[], 0, false), (String::new(), ""));
    }
}
