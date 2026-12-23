//! The thread's waits on you over a room's composer (web Composer.svelte + ComposerAsk.svelte, waits/doneAction.ts,
//! chat #921). The highest wait of the open thread (b › m › t, then the oldest) starts folded as a pill over the
//! composer: its icon, its title and "Responder". The pill opens the bar in the composer's place: the title, the
//! wait's text and its numbered actions (1–9, ↑/↓ and Enter, Esc writes):
//!   m  a message for you:   Responder (your reply resolves it) · Feito (resolves it, with Desfazer)
//!   b  your agent stuck:    Responder · Feito
//!   t  your task in review ("Pedido de ok", its own card: `review_card`): Aprovar (task done) · Pedir ajuste (a line
//!      to the agent in the thread, then the task back to doing) · Depois (folds it)
//! Responder hands over to the composer (a reply to the message that waits); the pill comes back over it. ✓ Feito
//! leaves at once and waits 5 s for Desfazer before `POST /api/waits/resolve` (sent at once when you leave the
//! thread or quit). Aprovar / Devolver are the room's `task.status`. Every wait in /api/me is the reader's own, so
//! Feito only ever shows to the person the wait is for. Not on the home (its workspace has its own item actions).

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use egui::{Align2, Color32, FontId, Frame, Key, Margin, Rect, Sense, Stroke, Vec2, pos2, vec2};
use serde_json::{Value, json};

use crate::api::Wait;
use crate::ds::radius;
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::md::semibold;
use crate::theme::Palette;
use crate::{App, View};

/// ✓ Feito's window for Desfazer (web UNDO_MS).
pub const UNDO: Duration = Duration::from_secs(5);

/// The kinds the bar handles in a room, highest first (web firstDone(waits, ["b", "m", "t"])).
const ROOM_KINDS: [char; 3] = ['b', 'm', 't'];

/// What a t wait's `about` says (decocms/chat shared/reviewAsk.ts `ReviewAsk`), every part optional: the agent that put
/// the task in review (its @name, no `@`), one line of what it delivered, the delivery's link and its post (Pedir ajuste
/// and Pedir o link answer it, so the agent gets them).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Review {
    pub agent: Option<String>,
    pub summary: Option<String>,
    pub url: Option<String>,
    pub msg: Option<i64>,
}

/// A t wait's ask (web `reviewAsk`): an older row has no `about`, and a value that is not this JSON says nothing.
pub fn review(about: Option<&str>) -> Review {
    let Some(v) = about.and_then(|a| serde_json::from_str::<Value>(a).ok()).filter(Value::is_object) else { return Review::default() };
    let text = |k: &str| v[k].as_str().filter(|s| !s.is_empty()).map(String::from);
    Review {
        agent: text("agent"),
        summary: text("summary"),
        url: text("url").filter(|u| u.starts_with("https://") || u.starts_with("http://")),
        msg: v["msg"].as_i64(),
    }
}

/// The agent's name as the card says it (web `reviewAgentName`): "claude" → "Claude".
pub fn agent_name(agent: &str) -> String {
    let mut c = agent.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// What an action does (web DoneEffect, the kinds a room's bar uses).
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// The composer takes the turn (its reply resolves the wait on the server).
    Compose,
    /// The wait is done here: `undo`, after Desfazer's window.
    Resolve { undo: bool },
    /// A room command as the person (`task.status`).
    Command(Value),
    /// Pedir ajuste: the field for what should change, in the buttons' place.
    Adjust,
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
        Some('t') => "Uma tarefa sua em revisão",
        _ => "",
    }
}

/// The pill's and the bar's icon (web BADGE_ICON: b alert-circle, m at-sign, t check).
fn icon(w: &Wait) -> Icon {
    match kind(w) {
        Some('b') => Icon::CircleAlert,
        Some('t') => Icon::Check,
        _ => Icon::AtSign,
    }
}

/// The actions for a wait, the main one first, "Outra coisa…" last when none hands over to the composer (web
/// doneActions + ComposerAsk waitActions).
pub fn actions(w: &Wait) -> Vec<Action> {
    let id = w.r#ref.get(1..).unwrap_or("");
    let mut list = match kind(w) {
        Some('m' | 'b') => vec![
            Action { label: "Responder", effect: Effect::Compose, primary: true },
            Action { label: "Feito", effect: Effect::Resolve { undo: true }, primary: false },
        ],
        // Depois folds the card into the pill, as Esc does for every wait
        Some('t') => {
            return vec![
                Action { label: "Aprovar", effect: Effect::Command(json!({"t": "task.status", "id": id, "status": "done"})), primary: true },
                Action { label: "Pedir ajuste", effect: Effect::Adjust, primary: false },
                Action { label: "Depois", effect: Effect::Compose, primary: false },
            ];
        }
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

/// A task of yours in review: its card stays over the composer, which stays free to write (the other kinds' bar takes
/// the composer's place).
pub fn is_review(w: &Wait) -> bool {
    kind(w) == Some('t')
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

/// A wait write on its way (web: a command's `sending`, a resolve's commit).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sent {
    /// ✓ Feito's `/api/waits/resolve`: the wait is off the bar already; a refusal brings it back.
    Resolve,
    /// Aprovar / Pedir ajuste: the bar stays, busy ("Enviando…"), until it lands (then the wait leaves) or is refused
    /// (then the error shows on it).
    Command,
    /// Pedir o link: a message in the thread; busy the same, and the wait stays once it lands.
    Post,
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
    /// The writes on their way, by wait (room/ref): each answer is its own wait's (a Feito's resolve and another
    /// wait's Aprovar can be in flight together).
    pub sending: HashMap<String, Sent>,
    /// The wait whose command the server refused: "Não deu para enviar." on its open bar (web failed).
    failed: Option<String>,
    /// Pedir ajuste open on a t wait (room/ref) and what is typed; `adjust_focus` puts the caret in it once.
    adjust: Option<(String, String)>,
    adjust_focus: bool,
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

    /// The write for `k` answered (web runWait / Composer resolved): a command that landed takes the wait off; one
    /// refused shows the error on the bar, still open; a refused resolve brings the wait back (the web shows no error
    /// for it either: Composer's commit only drops it from doneHere).
    pub fn answered(&mut self, k: &str, ok: bool) {
        match (self.sending.remove(k), ok) {
            (Some(Sent::Command), true) => {
                self.done.insert(k.to_string());
                self.adjust = self.adjust.take().filter(|(a, _)| a != k);
            }
            (Some(Sent::Command | Sent::Post), false) => self.failed = Some(k.to_string()),
            (Some(Sent::Post), true) => {}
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
            // Aprovar / Devolver: the task's status sent once, landed, the wait off the bar
            "write_waitbar_approve" => {
                if !ended && !late {
                    return None;
                }
                steps == ["send", "landed"] && self.wbar.trace[0].1.ends_with("done") && show == "none"
            }
            // Pedir ajuste: its field, the line sent and then the task back to doing, landed, the wait off the bar
            "write_waitbar_return" => {
                if !ended && !late {
                    return None;
                }
                steps == ["adjust", "send", "landed"] && self.wbar.trace[1].1.ends_with("doing") && show == "none"
            }
            // Outra coisa… / Esc: the composer back, the pill over it, nothing sent
            "waitbar_other" | "waitbar_esc" => steps == ["compose"] && show == "pill" && self.hits.contains_key("composer") && !self.hits.contains_key("wait_bar"),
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

    /// The pill's words: its title and the muted call after it. A t wait: "Claude pede seu ok · <task>" (2+ in the
    /// thread: "· N tarefas"; no agent known: "Um agent pede seu ok") and "Revisar".
    fn pill_words(&self, w: &Wait) -> (String, &'static str) {
        if kind(w) != Some('t') {
            return (tr(title(w)).to_string(), tr("Responder"));
        }
        let who = match review(w.about.as_deref()).agent {
            Some(a) => trf("{agent} pede seu ok", &[("agent", &agent_name(&a))]),
            None => tr("Um agent pede seu ok").to_string(),
        };
        let n = self.waits.iter().filter(|x| x.book_id == w.book_id && x.thread == w.thread && kind(x) == Some('t') && !self.wbar.done.contains(&key(&x.book_id, &x.r#ref))).count();
        let what = if n > 1 { trf("{n} tarefas", &[("n", &n.to_string())]) } else { w.text.split_whitespace().collect::<Vec<_>>().join(" ") };
        (format!("{who} · {what}"), tr("Revisar"))
    }

    /// The pill over the composer (web data-ask-pill): h-7 rounded-full border bg-muted px-2.5, text-xs medium, its
    /// icon, the title, and "Responder" muted. A click opens the bar.
    pub(crate) fn wait_pill(&mut self, ui: &mut egui::Ui, w: &Wait, p: &Palette) {
        let font = crate::ds::font(12.0, crate::ds::weight::MEDIUM);
        let (words, call) = self.pill_words(w);
        let title = ui.fonts_mut(|f| f.layout_no_wrap(words.clone(), font.clone(), p.foreground));
        let more = ui.fonts_mut(|f| f.layout_no_wrap(call.to_string(), font.clone(), p.muted_fg));
        let full = 10.0 + 12.0 + 6.0 + title.size().x + 6.0 + more.size().x + 10.0;
        let width = full.min(ui.available_width());
        ui.add_space(4.0); // pt-2, the composer's own pt-1 above it
        let (r, resp) = ui.allocate_exact_size(vec2(width, 28.0), Sense::click());
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        let pa = ui.painter();
        pa.rect(r, r.height() / 2.0, if resp.hovered() { p.accent } else { p.muted }, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
        let mut x = r.left() + 10.0;
        icons::paint(pa, Rect::from_center_size(pos2(x + 6.0, r.center().y), Vec2::splat(12.0)), icon(w), 12.0, p.foreground);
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
        crate::parity::mark(ui, "waits.pill.title", Rect::from_min_size(at, title.size()));
        pa.galley(at, title, p.foreground);
        x += tw + 6.0;
        let at = pos2(x, r.center().y - more.size().y / 2.0);
        crate::parity::mark(ui, "waits.pill.more", Rect::from_min_size(at, more.size()));
        pa.galley(at, more, p.muted_fg);
        self.hits.insert("wait_pill".into(), r);
        crate::parity::mark(ui, "waits.pill", r); // web [data-ask-pill]
        if resp.clicked() {
            if let Some((room, thread)) = self.wait_scope() {
                let scope = format!("{room}:{thread}");
                (self.wbar.opened, self.wbar.chat_in, self.wbar.focus_at, self.wbar.adjust) = (Some(scope), None, 0, None);
            }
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
        if kind(w) == Some('t') {
            return self.review_card(ui, w, p);
        }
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
            // web: "Enviando…" (text-xs muted) while its command is on its way, the error (text-xs destructive) after
            if busy {
                ui.label(egui::RichText::new(tr("Enviando…")).size(12.0).color(p.muted_fg));
            }
            if self.wbar.failed.as_deref() == Some(k.as_str()) {
                ui.label(egui::RichText::new(tr("Não deu para enviar.")).size(12.0).color(p.destructive_text));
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
        self.wbar.failed = None;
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
            Effect::Command(cmd) => {
                // web runWait: the bar stays (busy) until the room answers; the wait leaves once it lands
                self.wait_commit();
                let book = room.clone();
                let what = cmd["t"].as_str().unwrap_or("command");
                self.wait_trace(format!("send {what} {}", cmd["status"].as_str().unwrap_or("")));
                self.wait_send(k, Sent::Command, "wait_command", move |pe| pe.command(&book, cmd).map(|_| Value::Null));
            }
            Effect::Adjust => {
                self.wbar.adjust = Some((k, String::new()));
                self.wbar.adjust_focus = true;
                self.wait_trace(format!("adjust {}", w.r#ref));
            }
        }
    }

    /// A line in the wait's thread as the person, an answer to the agent's post when the ask names it (Pedir ajuste,
    /// Pedir o link); with `status`, the task's status after it lands (Pedir ajuste: back to doing).
    fn review_send(&mut self, w: &Wait, ask: &Review, text: String, status: Option<&'static str>) {
        let Some((room, _)) = self.wait_scope() else { return };
        let k = key(&room, &w.r#ref);
        self.wbar.failed = None;
        self.wait_commit();
        let mut msg = json!({"t": "msg", "thread": w.thread, "text": text, "files": [], "client_id": crate::actions::client_id(), "sent_via": crate::actions::SENT_VIA});
        if let Some(id) = ask.msg {
            msg["reply_to"] = json!(id);
        }
        let id = w.r#ref.get(1..).unwrap_or("").to_string();
        match status {
            Some(status) => {
                self.wait_trace(format!("send task.status {status}"));
                self.wait_send(k, Sent::Command, "wait_command", move |pe| {
                    pe.command(&room, msg)?;
                    pe.command(&room, json!({"t": "task.status", "id": id, "status": status})).map(|_| Value::Null)
                });
            }
            None => {
                self.wait_trace("send msg".into());
                self.wait_send(k, Sent::Post, "wait_command", move |pe| pe.command(&room, msg).map(|_| Value::Null));
            }
        }
    }

    /// A task of yours in review, the card in the composer's place ("Pedido de ok", decocms/chat web ComposerAsk; the
    /// ask in the wait's `about`): the agent's mark and "<Agent> terminou uma tarefa sua e pede seu ok" with the time,
    /// the task's title (14/24 medium), what it delivered (muted, 2 lines), the delivery's link (GitHub's chip, else
    /// Prévia; none: "Sem link da entrega · Pedir o link"), then Aprovar (1) · Pedir ajuste (2) · Depois (Esc). Pedir
    /// ajuste turns the buttons into a field (Enviar; Esc goes back).
    fn review_card(&mut self, ui: &mut egui::Ui, w: &Wait, p: &Palette) {
        use crate::ds::button::{Button, Variant};
        let ask = review(w.about.as_deref());
        let agent = ask.agent.as_deref().map(agent_name);
        let k = self.room_id.as_deref().map(|r| key(r, &w.r#ref)).unwrap_or_default();
        let busy = self.wbar.sending.contains_key(&k);
        let mut adjusting = self.wbar.adjust.as_ref().filter(|(a, _)| *a == k).map(|(_, t)| t.clone());
        let list = actions(w);
        let (mut chose, mut cancel, mut send, mut ask_link, mut open) = (None::<usize>, false, false, false, None::<String>);
        let none = egui::Modifiers::NONE;
        if adjusting.is_some() {
            // Esc in the field: back to the buttons (before the field sees it)
            cancel = !busy && ui.input_mut(|i| i.consume_key(none, Key::Escape));
        } else if !busy && !self.keys_elsewhere(ui.ctx()) {
            ui.input_mut(|i| {
                chose = if i.consume_key(none, Key::Num1) {
                    Some(0)
                } else if i.consume_key(none, Key::Num2) {
                    Some(1)
                } else if i.consume_key(none, Key::Escape) {
                    Some(2)
                } else {
                    None
                };
            });
        }
        let xs = crate::ds::font(12.0, crate::ds::weight::REGULAR);
        let xs_medium = crate::ds::font(12.0, crate::ds::weight::MEDIUM);
        let card = Frame::new().fill(p.muted).corner_radius(radius::XL).inner_margin(Margin::same(12)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            // the head: the agent's mark (avatar 2xs), who asks, when
            let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
            let tile = Rect::from_min_size(pos2(head.left(), head.center().y - 8.0), Vec2::splat(16.0));
            let tile_r = crate::ds::avatar::radius(crate::ds::avatar::Shape::Square, crate::ds::avatar::Size::Xs2);
            match ask.agent.as_deref() {
                Some(a) => {
                    let (glyph, bg, fg) = crate::theme::agent_glyph(a, p);
                    ui.painter().rect_filled(tile, tile_r, bg);
                    ui.painter().text(tile.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(10.0), fg);
                }
                None => {
                    ui.painter().rect_filled(tile, tile_r, p.background);
                    icons::paint(ui.painter(), tile.shrink(2.0), Icon::Check, 12.0, p.muted_fg);
                }
            }
            let ago = crate::live_ui::ago(w.ts);
            let when = ui.fonts_mut(|f| f.layout_no_wrap(if ago == "agora" { tr("agora").to_string() } else { ago }, xs.clone(), p.muted_fg));
            let mut job = egui::text::LayoutJob::default();
            match &agent {
                Some(a) => {
                    job.append(a, 0.0, egui::TextFormat::simple(semibold(12.0), p.foreground));
                    job.append(&format!(" {}", tr("terminou uma tarefa sua e pede seu ok")), 0.0, egui::TextFormat::simple(xs.clone(), p.muted_fg));
                }
                None => job.append(tr("Um agent terminou uma tarefa sua e pede seu ok"), 0.0, egui::TextFormat::simple(xs.clone(), p.muted_fg)),
            }
            job.wrap = egui::text::TextWrapping::truncate_at_width((head.right() - when.size().x - 8.0 - (tile.right() + 8.0)).max(8.0));
            let words = ui.fonts_mut(|f| f.layout_job(job));
            ui.painter().galley(pos2(tile.right() + 8.0, head.center().y - words.size().y / 2.0), words, p.foreground);
            ui.painter().galley(pos2(head.right() - when.size().x, head.center().y - when.size().y / 2.0), when, p.muted_fg);
            // the task's title: 14/24 medium, 2 lines at most
            let mut job = egui::text::LayoutJob::simple(w.text.split_whitespace().collect::<Vec<_>>().join(" "), crate::ds::font(14.0, crate::ds::weight::MEDIUM), p.foreground, ui.available_width());
            job.wrap.max_rows = 2;
            job.sections.iter_mut().for_each(|s| s.format.line_height = Some(24.0));
            let g = ui.fonts_mut(|f| f.layout_job(job));
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y), Sense::hover());
            crate::parity::mark(ui, "waits.bar.title", Rect::from_min_size(r.min, g.size()));
            ui.painter().galley(r.min, g, p.foreground);
            // what it delivered and its link, in a box of the background (rounded-lg px-3 py-2.5)
            ui.add_space(4.0);
            let inner = Frame::new().fill(p.background).corner_radius(radius::LG).inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 6.0;
            if let Some(summary) = &ask.summary {
                let mut job = egui::text::LayoutJob::simple(summary.clone(), FontId::proportional(14.0), p.muted_fg, ui.available_width());
                job.wrap.max_rows = 2;
                job.sections.iter_mut().for_each(|s| s.format.line_height = Some(20.0));
                let g = ui.fonts_mut(|f| f.layout_job(job));
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y), Sense::hover());
                crate::parity::mark(ui, "waits.bar.text", Rect::from_min_size(r.min, g.size()));
                ui.painter().galley(r.min, g, p.muted_fg);
            }
            // the delivery's link
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
            match ask.url.as_deref() {
                Some(url) => {
                    // the chat's GitHub chip (md.rs github_chip): rounded-full border bg-muted px-2 py-0.5, text-xs medium,
                    // GitHub's 16 px mark and `owner/repo #N`; another link: "Prévia" and the external-link icon
                    let gh = crate::github::parse(url);
                    let label = gh.as_ref().map_or_else(|| tr("Prévia").to_string(), |l| l.label());
                    let g = ui.fonts_mut(|f| f.layout_no_wrap(label, xs_medium.clone(), p.foreground));
                    let chip = Rect::from_min_size(pos2(row.left(), row.center().y - 11.0), vec2(8.0 + 16.0 + 4.0 + g.size().x + 8.0, 22.0));
                    let resp = ui.interact(chip, egui::Id::new("wait_review_link"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(url);
                    let pa = ui.painter();
                    pa.rect(chip, chip.height() / 2.0, p.muted, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                    let (icon_at, text_at) = match gh {
                        Some(_) => (Rect::from_min_size(pos2(chip.left() + 8.0, chip.center().y - 8.0), Vec2::splat(16.0)), chip.left() + 8.0 + 16.0 + 4.0),
                        None => (Rect::from_min_size(pos2(chip.right() - 8.0 - 16.0, chip.center().y - 8.0), Vec2::splat(16.0)), chip.left() + 8.0),
                    };
                    let tw = g.size().x;
                    let at = pos2(text_at, chip.center().y - g.size().y / 2.0);
                    pa.galley(at, g, p.foreground);
                    if resp.hovered() {
                        pa.hline(at.x..=at.x + tw, at.y + 15.0, Stroke::new(1.0, p.foreground.gamma_multiply(0.35)));
                    }
                    match crate::github::parse(url) {
                        Some(_) => crate::github::paint_mark(ui.ctx(), ui.painter(), icon_at, p.foreground),
                        None => icons::paint(ui.painter(), icon_at.shrink(2.0), Icon::LinkExternal, 12.0, p.foreground),
                    }
                    self.hits.insert("wait_review_link".into(), chip);
                    if resp.clicked() {
                        open = Some(url.to_string());
                    }
                }
                None => {
                    // "Sem link da entrega · Pedir o link": a line in the thread asks the agent for it
                    let pa = ui.painter();
                    icons::paint(pa, Rect::from_center_size(pos2(row.left() + 7.0, row.center().y), Vec2::splat(14.0)), Icon::Link, 14.0, p.muted_fg);
                    let g = ui.fonts_mut(|f| f.layout_no_wrap(tr("Sem link da entrega ·").to_string(), xs.clone(), p.muted_fg));
                    let x = row.left() + 14.0 + 6.0;
                    let gw = g.size().x;
                    ui.painter().galley(pos2(x, row.center().y - g.size().y / 2.0), g, p.muted_fg);
                    let b = ui.fonts_mut(|f| f.layout_no_wrap(tr("Pedir o link").to_string(), xs_medium.clone(), p.foreground));
                    let br = Rect::from_min_size(pos2(x + gw + 4.0, row.center().y - b.size().y / 2.0), b.size());
                    let resp = ui.interact(br, egui::Id::new("wait_ask_link"), if busy { Sense::hover() } else { Sense::click() });
                    let resp = if busy { resp } else { resp.on_hover_cursor(egui::CursorIcon::PointingHand) };
                    let ink = if busy { p.foreground.gamma_multiply(0.6) } else { p.foreground };
                    ui.painter().hline(br.x_range(), br.bottom(), Stroke::new(1.0, if resp.hovered() { ink } else { ink.gamma_multiply(0.35) }));
                    ui.painter().galley(br.min, b, ink);
                    self.hits.insert("wait_ask_link".into(), br);
                    ask_link = resp.clicked();
                }
            }
            });
            crate::parity::mark(ui, "waits.bar.delivery", inner.response.rect);
            ui.add_space(8.0);
            match adjusting.as_mut() {
                None => {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let approve = Button::new(tr("Aprovar")).kbd("1").enabled(!busy).show(ui);
                        let adjust = Button::new(tr("Pedir ajuste")).variant(Variant::Outline).kbd("2").enabled(!busy).show(ui);
                        let later = Button::new(tr("Depois")).variant(Variant::Ghost).enabled(!busy);
                        ui.add_space((ui.available_width() - later.measure(ui).x).max(0.0));
                        let later = later.show(ui);
                        for (i, r) in [&approve, &adjust, &later].into_iter().enumerate() {
                            self.hits.insert(format!("wait_action_{i}"), r.rect);
                            crate::parity::mark(ui, &format!("waits.bar.label{i}"), r.rect);
                            if r.clicked() {
                                chose = Some(i);
                            }
                        }
                    });
                }
                Some(text) => {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let enviar = Button::new(tr("Enviar")).enabled(!busy && !text.trim().is_empty());
                        let room = ui.available_width() - enviar.measure(ui).x - 8.0;
                        let id = egui::Id::new("wait_adjust");
                        let out = crate::ds::input::Input::new(text).hint(tr("O que ajustar?")).id(id).size(crate::ds::input::Size::Sm).width(room).show(ui);
                        if std::mem::take(&mut self.wbar.adjust_focus) {
                            out.response.request_focus();
                        }
                        let enter = out.response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                        self.hits.insert("wait_adjust".into(), out.response.rect);
                        let r = enviar.show(ui);
                        self.hits.insert("wait_adjust_send".into(), r.rect);
                        send = (r.clicked() || enter) && !busy && !text.trim().is_empty();
                    });
                    let to = match &agent {
                        Some(a) => trf("Vai pro {agent} nesta thread · Esc cancela", &[("agent", a)]),
                        None => tr("Vai pro agent nesta thread · Esc cancela").to_string(),
                    };
                    ui.label(egui::RichText::new(to).font(xs.clone()).color(p.muted_fg));
                }
            }
            // web: "Enviando…" (text-xs muted) while its write is on its way, the error (text-xs destructive) after
            if busy {
                ui.label(egui::RichText::new(tr("Enviando…")).size(12.0).color(p.muted_fg));
            }
            if self.wbar.failed.as_deref() == Some(k.as_str()) {
                ui.label(egui::RichText::new(tr("Não deu para enviar.")).size(12.0).color(p.destructive_text));
            }
        });
        self.hits.insert("wait_bar".into(), card.response.rect);
        crate::parity::mark(ui, "waits.bar", card.response.rect); // web [data-composer-ask] > div (COMPOSER_BOX)
        if let Some(text) = adjusting.clone() {
            if let Some((_, t)) = self.wbar.adjust.as_mut().filter(|(a, _)| *a == k) {
                *t = text;
            }
        }
        if cancel {
            self.wbar.adjust = None;
            self.wbar.failed = None;
        }
        if let Some(url) = open {
            self.card_link_in(&url, None);
        }
        let title = w.text.split_whitespace().collect::<Vec<_>>().join(" ");
        if send {
            let reason = adjusting.unwrap_or_default().trim().to_string();
            self.review_send(w, &ask, format!("“{title}”: {reason}"), Some("doing"));
        } else if ask_link {
            self.review_send(w, &ask, trf("“{title}”: manda o link da entrega?", &[("title", &title)]), None);
        }
        if let Some(a) = chose.and_then(|i| list.get(i)).cloned() {
            self.wait_act(w, a);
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
        assert_eq!(labels("tk9"), ["Aprovar", "Pedir ajuste", "Depois"], "a task in review: Depois folds it, no Outra coisa…");
        assert!(labels("a4").is_empty() && labels("e1").is_empty() && labels("ue1").is_empty(), "not the room bar's");
        let t = actions(&w("tk9", "main", 0));
        assert_eq!(t[0].effect, Effect::Command(json!({"t": "task.status", "id": "k9", "status": "done"})));
        assert_eq!(t[1].effect, Effect::Adjust);
        assert_eq!(t[2].effect, Effect::Compose);
        assert_eq!(actions(&w("m1", "main", 0))[1].effect, Effect::Resolve { undo: true });
        assert_eq!(title(&w("b1", "main", 0)), "Seu agent espera você no terminal");
    }

    #[test]
    fn the_bar_shows_the_threads_highest_wait_then_the_oldest() {
        let waits = [w("m5", "main", 50), w("tk1", "main", 10), w("m2", "main", 20), w("b9", "e1", 5), w("ue2", "main", 1)];
        let none = HashSet::new();
        assert_eq!(first(&waits, "r1", "main", &none).map(|w| w.r#ref.as_str()), Some("m2"), "m before t, the oldest m");
        assert_eq!(first(&waits, "r1", "e1", &none).map(|w| w.r#ref.as_str()), Some("b9"));
        assert!(first(&waits, "r2", "main", &none).is_none(), "another room's");
        let done: HashSet<String> = [key("r1", "m2"), key("r1", "m5")].into_iter().collect();
        assert_eq!(first(&waits, "r1", "main", &done).map(|w| w.r#ref.as_str()), Some("tk1"), "done here: the next one");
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
        // Feito on m2 (its window closing as Aprovar goes), Aprovar on tk9: both on their way
        let mut b = WaitBar::default();
        let (m, t) = (key("r1", "m2"), key("r1", "tk9"));
        b.done.insert(m.clone());
        b.sending.insert(m.clone(), Sent::Resolve);
        b.sending.insert(t.clone(), Sent::Command);
        assert!(!b.done.contains(&t), "a command's wait stays on the bar (busy) until it lands");
        b.keep_listed(&[w("m2", "main", 0), w("tk9", "main", 0)]);
        assert!(b.done.contains(&m), "in flight: still hidden");
        b.answered(&t, false);
        assert_eq!(b.failed.as_deref(), Some(t.as_str()), "the error on the command's own bar");
        assert!(b.done.contains(&m) && b.sending.contains_key(&m), "the other write untouched");
        b.answered(&m, true);
        assert!(b.sending.is_empty() && b.done.contains(&m), "the resolve landed: hidden until /api/me drops it");
        b.keep_listed(&[w("tk9", "main", 0)]);
        assert!(b.done.is_empty(), "m2 left /api/me; tk9 was never hidden");
        b.sending.insert(t.clone(), Sent::Command);
        b.answered(&t, true);
        assert!(b.done.contains(&t), "a command that landed takes its wait off");
    }
}
