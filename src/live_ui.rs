//! What only the live room gives, drawn as the web draws it: the footer under a message (web chat/MessageFooter.svelte:
//! ack lines "✻ claude-2 de ana está fazendo isso · agora", and the readers' faces with ✓/✓✓), who is working in a
//! thread (chat/model.ts threadWorkers), the rail's badges (app-navigation/RailRoom.svelte), your presence dot, the
//! older-page request when the list is scrolled to the top, and the bench checks of all that.

use crate::api::{Message, Room, RoomRef};
use crate::ds::badge::{Badge, Size as BadgeSize, Variant};
use crate::ds::{self, radius};
use crate::icons::{self, Icon};
use crate::live::{Ack, Extra, Receipt, agent_of};
use crate::md::{bold, semibold};
use crate::probe::Hits;
use crate::theme::{self, Palette};
use egui::{Color32, FontId, Rect, Sense, Vec2, pos2, vec2};
use std::collections::{HashMap, HashSet};

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn ts(m: &Message) -> i64 {
    chrono::DateTime::parse_from_rfc3339(&m.at).map_or(0, |t| t.timestamp_millis())
}

fn thread_of(m: &Message) -> &str {
    m.epic_id.as_deref().unwrap_or("main")
}

fn email_of(m: &Message) -> String {
    crate::person(&m.from).1
}

/// "Claude Opus 5.5" from "claude-opus-5-5" (web chat/model.ts prettyModel); anything else as it is.
pub fn pretty_model(v: &str) -> String {
    let parts: Vec<&str> = v.split('-').collect();
    match parts.as_slice() {
        ["claude", fam @ ("opus" | "sonnet" | "haiku" | "fable"), a, b, rest @ ..]
            if a.parse::<u32>().is_ok() && b.parse::<u32>().is_ok() && rest.len() <= 1 =>
        {
            format!("Claude {}{} {a}.{b}", fam[..1].to_uppercase(), &fam[1..])
        }
        _ => v.to_string(),
    }
}

/// "agora", "5 min", "2 h", "3 d" (web room-scope controller `ago`).
pub fn ago(ts: i64) -> String {
    let m = ((now_ms() - ts) as f64 / 60000.0).round() as i64;
    match m {
        ..1 => "agora".into(),
        1..60 => format!("{m} min"),
        60..1440 => format!("{} h", (m as f64 / 60.0).round()),
        _ => format!("{} d", (m as f64 / 1440.0).round()),
    }
}

/// What an ack line says under its message (web MessageFooter `data-ack-state`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AckLine {
    /// "⏸ claude de ana espera você no terminal: <note> · agora", in the warning colour.
    Blocked,
    /// "✻ claude de ana está fazendo isso · agora", the mark turning.
    Doing,
    /// "⏳ aguardando Bia": the request became a thread whose open tasks wait on their owners.
    Waiting,
    /// "– claude de ana parou · 25 min" and "Pedir de novo": your own request that the agent took and went quiet on
    /// (`Status::resume`; web MessageFooter, model.ts resumeStatuses).
    Stopped,
}

/// How an agent that is a face (not a line) left the message: it looked and passed, or it finished (its reply says so).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Passed {
    Idle,
    Done,
}

#[derive(Clone)]
pub struct Status {
    ack: Ack,
    kind: AckLine,
    owners: Vec<String>,
    resume: Option<Resume>,
}

/// Your request that an agent stopped on (web MessageStatus `resume`): `tag` is the agent's full @form for the reply,
/// `tries` how many times you asked again since its last sign. `off`: the agent is yours and switched off here (the
/// button turns it on instead).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resume {
    pub tag: String,
    pub tries: usize,
    pub off: bool,
}

/// How long a "Pedir de novo" reads as "está fazendo isso" while the agent has not acked it yet (web RESUME_WAIT).
pub const RESUME_WAIT_MS: i64 = 5 * 60_000;
/// After this many tries with no answer the line says "sem resposta" (the button stays; web RESUME_TRIES).
pub const RESUME_TRIES: usize = 2;

/// A click on a footer's resume button this frame (`take_resume`).
#[derive(Clone, Debug)]
pub enum ResumeAct {
    /// "Pedir de novo": reply to message `msg` with "@<tag> retoma isto?".
    Ask { msg: i64, tag: String },
    /// "Ligar <agent>": that agent of yours, by its ack, gets its switch here turned on.
    TurnOn(Ack),
}

fn resume_key() -> egui::Id {
    egui::Id::new("live_ui_resume_act")
}

/// The resume button clicked since the last call, if any.
pub fn take_resume(ctx: &egui::Context) -> Option<ResumeAct> {
    ctx.data_mut(|d| {
        let act = d.get_temp::<ResumeAct>(resume_key());
        if act.is_some() {
            d.remove::<ResumeAct>(resume_key());
        }
        act
    })
}

#[derive(Default, Clone)]
pub struct Footer {
    /// "Pedir de novo" went and the room has not answered it yet: its button waits (main.rs, the `answers` in flight).
    pub asking: bool,
    statuses: Vec<Status>,
    /// (receipt, read): read = it read this message, else it got it.
    readers: Vec<(Receipt, bool)>,
    /// Agents that looked and did nothing, or finished: a face beside the readers ("parou" / "terminou" in Visto por).
    passed: Vec<(Ack, Passed)>,
}

/// How an agent left a message (web ackStatuses): blocked on you, at work, done, waiting on others' tasks, or stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    Blocked,
    Doing,
    Done,
    Waiting,
    Idle,
}

/// Each message's latest ack per agent, with what it means now and, for one that waits, on whom. Dismissed ones out.
pub fn works(room: &Room, now: i64) -> Vec<(Ack, Work, Vec<String>)> {
    let mut acks = room.live.as_ref().map(|l| l.acks.clone()).unwrap_or_default();
    acks.sort_by_key(|a| -a.ts);
    let mut latest = HashSet::new();
    acks.retain(|a| latest.insert((a.msg_id, agent_of(&a.name, &a.who), a.email.clone())) && a.status != "dismissed");
    // the threads each message started, indexed once: a scan of every thread per ack took 17 % of a frame in a room
    // with ~2,000 threads (27bb021889d1, 1.11.223), and this runs every frame
    let mut started: HashMap<i64, Vec<&crate::api::Epic>> = HashMap::new();
    for e in room.epics.iter().filter(|e| !e.archived) {
        if let Some(id) = e.from_message_id {
            started.entry(id).or_default().push(e);
        }
    }
    let owners = |id: i64| {
        // dedup in task order: a HashSet's order is random per instance, and this runs every frame, so the names shuffled
        let mut uniq = HashSet::new();
        let tasks = started.get(&id).into_iter().flatten().flat_map(|e| &e.tasks);
        tasks.filter(|t| !t.done).filter_map(|t| t.owner.as_deref().map(|o| crate::person(o).0)).filter(|o| uniq.insert(o.clone())).collect::<Vec<_>>()
    };
    let state = |a: Ack| {
        let owners = owners(a.msg_id);
        let work = match a.status.as_str() {
            "blocked" => Work::Blocked,
            "doing" if now - a.ts < DOING_FRESH_MS => Work::Doing,
            "done" => Work::Done,
            _ if !owners.is_empty() => Work::Waiting,
            _ => Work::Idle,
        };
        (a, work, owners)
    };
    acks.into_iter().map(state).collect()
}

/// The receipts under `thread`'s messages (web chat/model.ts footerReceipts): every agent's, and each person's "seen" in
/// this thread (`Extra::seen`), so a person "leu" only what they looked at here. A server without `seen`: its person
/// rows (`p:<email>`, one point for the whole room), as before.
pub fn footer_receipts(live: &Extra, thread: &str) -> Vec<Receipt> {
    let Some(seen) = &live.seen else { return live.receipts.clone() };
    let agents = live.receipts.iter().filter(|r| !r.person).cloned();
    let people = seen.iter().filter(|s| s.thread == thread).map(|s| Receipt { email: s.email.clone(), read: s.read, delivered: s.read, person: true, ..Default::default() });
    agents.chain(people).collect()
}

/// The web's messageFooters for one thread: each agent's latest ack under its message, each reader's face (people and
/// agents) under the last message of someone else they saw, one "seen" per run of messages from the same person.
pub fn footers(room: &Room, thread: &str) -> HashMap<i64, Footer> {
    let Some(live) = &room.live else { return HashMap::new() };
    let mut out: HashMap<i64, Footer> = HashMap::new();
    let mut seen = HashSet::new();
    let now = now_ms();
    for (ack, work, owners, resume) in resumed(room, now, works(room, now)) {
        seen.insert((ack.msg_id, agent_of(&ack.name, &ack.who), ack.email.clone()));
        let f = out.entry(ack.msg_id).or_default();
        // An agent that passed, or finished (its reply says so), is a face beside the receipts, not a line (web: no
        // "✓ claude-2 fez isso" line). Your own request it stopped on keeps its line, with "Pedir de novo".
        match (work, resume) {
            (Work::Idle, Some(r)) => f.statuses.push(Status { ack, kind: AckLine::Stopped, owners, resume: Some(r) }),
            (Work::Blocked, _) => f.statuses.push(Status { ack, kind: AckLine::Blocked, owners, resume: None }),
            (Work::Doing, _) => f.statuses.push(Status { ack, kind: AckLine::Doing, owners, resume: None }),
            (Work::Waiting, _) => f.statuses.push(Status { ack, kind: AckLine::Waiting, owners, resume: None }),
            (Work::Done, _) => f.passed.push((ack, Passed::Done)),
            (Work::Idle, None) => f.passed.push((ack, Passed::Idle)),
        }
    }
    let list: Vec<&Message> = room.messages.iter().filter(|m| thread_of(m) == thread && m.tag.as_deref() != Some("fire")).collect();
    let mut readers: Vec<Receipt> = vec![];
    for r in &footer_receipts(live, thread) {
        match readers.iter_mut().find(|o| agent_of(&o.name, &o.who) == agent_of(&r.name, &r.who) && o.email == r.email) {
            Some(o) => (o.read, o.delivered) = (o.read.max(r.read), o.delivered.max(r.delivered)),
            None => readers.push(r.clone()),
        }
    }
    for r in readers {
        // your own read point is not news to you; nobody's face sits on their own message
        if r.person && r.email == live.me {
            continue;
        }
        let upto = r.read.max(r.delivered);
        // a person's face stays on the conversation, off the system lines; an agent's there is who the line woke
        let own = |m: &Message| (email_of(m) == r.email && m.by_agent != r.person) || (r.person && crate::notices::is_system(m));
        let Some(m) = list.iter().rev().find(|m| m.id <= upto && !own(m)) else { continue };
        if seen.contains(&(m.id, agent_of(&r.name, &r.who), r.email.clone())) {
            continue;
        }
        let read = r.read >= m.id;
        out.entry(m.id).or_default().readers.push((r, read));
    }
    // one "seen" per run: readers and passed move to the run's last message (statuses stay where they are)
    for w in list.windows(2) {
        let (a, b) = (w[0], w[1]);
        if !crate::continues(a, b) {
            continue;
        }
        let Some(from) = out.get_mut(&a.id) else { continue };
        let (readers, passed) = (std::mem::take(&mut from.readers), std::mem::take(&mut from.passed));
        if from.statuses.is_empty() {
            out.remove(&a.id);
        }
        let to = out.entry(b.id).or_default();
        let has = |to: &Footer, who: &str, email: &str| {
            to.readers.iter().any(|(r, _)| agent_of(&r.name, &r.who) == who && r.email == email) || to.passed.iter().any(|(p, _)| agent_of(&p.name, &p.who) == who && p.email == email)
        };
        for (r, _) in readers {
            if !has(to, &agent_of(&r.name, &r.who), &r.email) {
                let read = r.read >= b.id;
                to.readers.push((r, read));
            }
        }
        for p in passed {
            if !has(to, &agent_of(&p.0.name, &p.0.who), &p.0.email) {
                to.passed.push(p);
            }
        }
    }
    for f in out.values_mut() {
        f.readers.sort_by_key(|(r, read)| (!read, !r.person));
    }
    out
}

/// "Pedir de novo" (Pamela, deco.chat thread 3a2c316c; web chat/model.ts resumeStatuses). A request of yours that an
/// agent took ("doing") and then went quiet on, with no message of that agent since, keeps a "– X parou" line with the
/// button, only for you. Your replies to the request that mention that agent are its tries: the agent's acks on them
/// count for the request (the try shows no line of its own), so the request says "está fazendo isso" again, and a try
/// it did not ack yet reads as "doing" for RESUME_WAIT_MS. Other people see the agent's face, as before.
pub fn resumed(room: &Room, now: i64, works: Vec<(Ack, Work, Vec<String>)>) -> Vec<(Ack, Work, Vec<String>, Option<Resume>)> {
    let mut out: Vec<Option<(Ack, Work, Vec<String>, Option<Resume>)>> = works.into_iter().map(|(a, w, o)| Some((a, w, o, None))).collect();
    let Some(live) = &room.live else { return out.into_iter().flatten().collect() };
    let me = live.me.as_str();
    let mine = |m: &Message| !me.is_empty() && !m.by_agent && !m.deleted && email_of(m) == me;
    let by_id: HashMap<i64, &Message> = room.messages.iter().map(|m| (m.id, m)).collect();
    // the requests in the order they were written: a try (a later reply) never claims its request's acks
    let mut requests: Vec<i64> = out.iter().flatten().map(|(a, ..)| a.msg_id).filter(|id| by_id.get(id).is_some_and(|m| mine(m))).collect();
    requests.sort_unstable();
    requests.dedup();
    for id in requests {
        let mut replies: Vec<&Message> = room.messages.iter().filter(|m| m.reply_to == Some(id) && mine(m)).collect();
        replies.sort_by_key(|m| (ts(m), m.id));
        let here: Vec<usize> = (0..out.len()).filter(|&i| out[i].as_ref().is_some_and(|(a, ..)| a.msg_id == id && a.status == "doing")).collect();
        for i in here {
            let Some((ack, work, owners, _)) = out[i].clone() else { continue };
            let agent = agent_of(&ack.name, &ack.who);
            let email = ack.email.clone();
            let same = |a: &Ack| agent_of(&a.name, &a.who) == agent && a.email == email;
            let tag = crate::composer::agent_tag(&agent, &email, &live.handles);
            let aid = ack.agent_id.clone().filter(|a| !a.is_empty());
            let aid = aid.as_deref();
            let tries: Vec<&Message> = replies
                .iter()
                .copied()
                .filter(|m| aid.is_some_and(|a| m.mention_agents.iter().any(|x| x == a)) || m.text.to_lowercase().contains(&format!("@{tag}")))
                .collect();
            // the tries' acks are the request's: off their own messages, into its chain
            let mut last = (ack, work, owners);
            for m in &tries {
                for slot in out.iter_mut() {
                    let take = slot.as_ref().is_some_and(|(a, ..)| a.msg_id == m.id && same(a));
                    if take && let Some((a, w, o, _)) = slot.take() && a.ts > last.0.ts {
                        last = (a, w, o);
                    }
                }
            }
            let asked = tries.last().map_or(0, |m| ts(m));
            let since = last.0.ts.max(asked);
            // it answered after its last sign: it did not stop, it just never said done
            let answered = room.messages.iter().any(|m| {
                m.by_agent
                    && email_of(m) == email
                    && ts(m) > since
                    && match (aid, m.agent_id.as_deref()) {
                        (Some(a), Some(b)) => a == b,
                        _ => m.via.as_deref() == Some(agent.as_str()),
                    }
            });
            let resume = Resume { tag: tag.clone(), tries: tries.len(), off: false };
            let (mut a, w, o) = last;
            // the line stays under the request, whichever message the last ack was on
            a.msg_id = id;
            out[i] = Some(if answered {
                (a, w, o, None)
            } else if asked > a.ts {
                a.ts = asked;
                if now - asked < RESUME_WAIT_MS { (a, Work::Doing, o, None) } else { (a, Work::Idle, o, Some(resume)) }
            } else if w == Work::Idle {
                // quiet since its last ack (a "doing" over 20 minutes old, or the router passing on a try): it stopped
                (a, w, o, Some(resume))
            } else {
                (a, w, o, None)
            });
        }
    }
    out.into_iter().flatten().collect()
}

/// Marks each footer's resume buttons: `asking(msg)` while a "Pedir de novo" to that message is on its way, `off(ack)`
/// when that agent is one of yours and switched off here ("Ligar <agent>" in place of "Pedir de novo").
pub fn mark_resume(footers: &mut HashMap<i64, Footer>, asking: impl Fn(i64) -> bool, off: impl Fn(&Ack) -> bool) {
    for (id, f) in footers.iter_mut() {
        f.asking = asking(*id);
        for s in &mut f.statuses {
            if let Some(r) = &mut s.resume {
                r.off = off(&s.ack);
            }
        }
    }
}

/// The footer of a row of system lines (web systemFooter): every line's faces, one per agent or person. A reader keeps
/// its latest read point and an ack its newest; an agent at work on one line did not stop on another.
pub fn system_footer(ids: &[i64], footers: &HashMap<i64, Footer>) -> Footer {
    let mut out = Footer::default();
    let same = |a: &Ack, b: &Ack| agent_of(&a.name, &a.who) == agent_of(&b.name, &b.who) && a.email == b.email;
    for f in ids.iter().filter_map(|id| footers.get(id)) {
        for (r, read) in &f.readers {
            match out.readers.iter_mut().find(|(o, _)| agent_of(&o.name, &o.who) == agent_of(&r.name, &r.who) && o.email == r.email) {
                Some(o) if r.read.max(r.delivered) >= o.0.read.max(o.0.delivered) => *o = (r.clone(), *read || o.1),
                Some(_) => {}
                None => out.readers.push((r.clone(), *read)),
            }
        }
        for s in &f.statuses {
            match out.statuses.iter_mut().find(|o| same(&o.ack, &s.ack)) {
                Some(o) if s.ack.ts >= o.ack.ts => *o = s.clone(),
                Some(_) => {}
                None => out.statuses.push(s.clone()),
            }
        }
        for p in &f.passed {
            match out.passed.iter_mut().find(|o| same(&o.0, &p.0)) {
                Some(o) if p.0.ts >= o.0.ts => *o = p.clone(),
                Some(_) => {}
                None => out.passed.push(p.clone()),
            }
        }
    }
    let Footer { statuses, readers, passed, .. } = &mut out;
    passed.retain(|(p, _)| !statuses.iter().any(|s| same(&s.ack, p)));
    readers.sort_by_key(|(r, read)| (!read, !r.person));
    out
}

/// An agent as its rows sign ("claude-2 de Ana"), from its @name or its model.
pub fn agent_signature(name: &Option<String>, who: &str, email: &str, live: &Extra) -> String {
    let via = name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| pretty_model(who));
    crate::mention::agent_of_person(&via, email, &live.name(email))
}

impl Footer {
    /// ✓✓: a person read it (web MessageFooter `personRead`, as the phone apps draw it). An agent's read (its Claude's
    /// read_room) is its own row in "Visto por", and alone leaves one ✓.
    pub fn person_read(&self) -> bool {
        self.readers.iter().any(|(r, read)| r.person && *read)
    }

    /// The names for "Visto por Ana, Bia e claude de Ana".
    pub fn seen_by(&self, live: &Extra) -> Vec<String> {
        self.readers.iter().map(|(r, _)| if r.person { live.name(&r.email) } else { agent_signature(&r.name, &r.who, &r.email, live) }).collect()
    }

    /// `faces` of a row of system lines: the agents at work there too, before the ones that passed (web footerFaces
    /// `working`).
    pub fn system_faces(&self) -> Vec<(String, Option<String>)> {
        let mut all = Footer { statuses: vec![], readers: self.readers.clone(), passed: self.statuses.iter().map(|s| (s.ack.clone(), Passed::Idle)).collect(), asking: false };
        all.passed.extend(self.passed.iter().cloned());
        all.faces()
    }

    /// One face per reader, then per agent that passed and isn't a reader: (email, the agent's kind or None for a person).
    fn faces(&self) -> Vec<(String, Option<String>)> {
        let mut faces: Vec<(String, Option<String>)> = self.readers.iter().map(|(r, _)| (r.email.clone(), (!r.person).then(|| r.kind.clone().unwrap_or_else(|| r.who.clone())))).collect();
        for (a, _) in &self.passed {
            if !self.readers.iter().any(|(r, _)| agent_of(&r.name, &r.who) == agent_of(&a.name, &a.who) && r.email == a.email) {
                faces.push((a.email.clone(), Some(a.kind.clone().unwrap_or_else(|| a.who.clone()))));
            }
        }
        faces
    }
}

/// An agent's mark turning (the web's `animate-spin`), centred on `c`: the ✻ as 8 spokes (a rotated glyph turns around
/// its text box, off its own centre); other marks as they are. True when it turns (the caller keeps repainting).
pub fn spin_mark(painter: &egui::Painter, c: egui::Pos2, size: f32, glyph: &str, color: Color32, t: f64) -> bool {
    if glyph != "✻" {
        painter.text(c, egui::Align2::CENTER_CENTER, glyph, FontId::proportional(size), color);
        return false;
    }
    let still = crate::ds::motion::reduce_motion();
    let a0 = if still { 0.0 } else { crate::ds::motion::star_turn(t) } * std::f32::consts::TAU;
    for k in 0..4 {
        let d = Vec2::angled(a0 + k as f32 * std::f32::consts::FRAC_PI_4) * (size * 0.36);
        painter.line_segment([c - d, c + d], egui::Stroke::new(size / 8.0, color));
    }
    !still
}

/// An agent's 16 or 20 pt face as the web's (AgentMark `tint`): its provider's tile with the mark, and its person's
/// photo in a corner, ringed in `ring` (the page or the popover).
fn agent_face(ui: &egui::Ui, painter: &egui::Painter, tile: Rect, kind: &str, email: &str, ring: Color32, corner: egui::Pos2, photo: f32, ring_w: f32) {
    let (glyph, bg, fg) = theme::agent_glyph(kind, theme::of(ui.ctx()));
    // Avatar.svelte's square is `rounded-lg` whatever its size: at 16 and 20 px that is a disc
    painter.rect_filled(tile, radius::LG.min(tile.width() / 2.0), bg);
    painter.text(tile.center(), egui::Align2::CENTER_CENTER, glyph, FontId::proportional(tile.width() / 2.0), fg);
    painter.circle_filled(corner, photo / 2.0 + ring_w, ring);
    crate::avatar::paint(ui.ctx(), painter, Rect::from_center_size(corner, Vec2::splat(photo)), email);
}

/// How wide `stack` draws `n` faces: 3 at most, then "+N", 16 px each and 4 over the one before.
pub fn stack_width(n: usize) -> f32 {
    if n == 0 { 0.0 } else { 16.0 + 12.0 * (n.min(4) - 1) as f32 }
}

/// The faces in a row from `at` (the left edge, the middle line), ringed in `ring` (web AvatarStack `xs`, ReaderFace).
pub fn stack(ui: &egui::Ui, at: egui::Pos2, faces: &[(String, Option<String>)], ring: Color32, p: &Palette) {
    let painter = ui.painter();
    for (i, (email, kind)) in faces.iter().take(3).enumerate() {
        let face = Rect::from_min_size(pos2(at.x + 12.0 * i as f32, at.y - 8.0), Vec2::splat(16.0));
        match kind {
            None => {
                painter.circle_filled(face.center(), 9.5, ring);
                crate::avatar::paint(ui.ctx(), painter, face, email);
            }
            Some(k) => {
                painter.circle_filled(face.center(), 9.5, ring);
                agent_face(ui, painter, face, k, email, ring, face.left_bottom() + vec2(2.0, -2.0), 8.0, 1.0);
            }
        }
    }
    if faces.len() > 3 {
        let c = pos2(at.x + 36.0 + 8.0, at.y);
        painter.circle_filled(c, 10.0, ring);
        painter.circle_filled(c, 8.0, p.muted);
        painter.text(c, egui::Align2::CENTER_CENTER, format!("+{}", faces.len() - 3), semibold(8.0), p.muted_fg);
    }
}

/// The open "Visto por" popover (one in the room at a time, web MessageFooter's `open.id`): which footer, opened by a
/// click (it stays) or by the pointer (after OPEN_DELAY on the faces; it closes CLOSE_DELAY after the pointer leaves
/// both the faces and the popover), or dismissed (Esc, a press outside, a second click). `rect` is the popover's while
/// it is on screen, and only then: the hover bridge never reopens it from where it used to be.
#[derive(Clone, Copy, Default)]
struct SeenPop {
    id: Option<egui::Id>,
    opened: bool,
    dismissed: bool,
    inside: bool,
    entered_at: Option<f64>,
    left_at: Option<f64>,
    rect: Option<Rect>,
}

/// MessageFooter's hover intent (CLOSE_DELAY), and the hover's wait before it opens (a pointer passing over the faces
/// opens nothing).
const CLOSE_DELAY: f64 = 0.18;
const OPEN_DELAY: f64 = 0.12;

/// The footer painted right-aligned on the 24 px line `rect` (the message body's width): ack lines, then the faces
/// (a ghost button that opens "Visto por"). `key`: the message's id. Returns the left edge of what it painted, so the
/// reaction chips on the same line stop before it.
pub fn footer(ui: &mut egui::Ui, rect: Rect, key: i64, f: &Footer, live: &Extra, p: &Palette, hits: &mut Hits) -> f32 {
    let who = |name: &Option<String>, model: &str, email: &str| {
        let via = name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| pretty_model(model));
        crate::mention::agent_of_person(&via, email, &live.name(email))
    };
    let painter = &ui.painter().clone();
    let y = rect.center().y;
    let mut x = rect.right();
    let faces = f.faces();
    if !faces.is_empty() {
        let fid = ui.id().with(("seen_faces", key));
        // the button's px-1: faces, "+N" and the check inside 4 pt from its edges, 16 pt faces 4 pt over each other
        let right = x - 4.0;
        let check = (!f.readers.is_empty()).then(|| {
            let read = f.person_read();
            let g = painter.layout_no_wrap(if read { "✓✓" } else { "✓" }.into(), bold(7.0), p.muted_fg);
            // tracking -0.25em: the two checks overlap
            let w = (g.size().x - if read { 2.0 } else { 0.0 } + 7.0).max(12.0);
            (Rect::from_min_max(pos2(right - w, y + 8.0 - 12.0), pos2(right, y + 8.0)), g, read)
        });
        let more = faces.len().saturating_sub(3);
        let shown = faces.len().min(3) + (more > 0) as usize;
        let last_right = check.as_ref().map_or(right, |c| c.0.left() + 4.0);
        let first_left = last_right - 16.0 - 12.0 * (shown - 1) as f32;
        let button = Rect::from_min_max(pos2(first_left - 4.0, y - 12.0), pos2(rect.right(), y + 12.0));
        let resp = ui.interact(button, fid, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        crate::ds::name(&resp, crate::i18n::tr("Visto por"));
        if resp.hovered() {
            painter.rect_filled(button, radius::CONTROL, p.accent);
        }
        let ring = if resp.hovered() { p.accent } else { p.background };
        stack(ui, pos2(first_left, y), &faces, ring, p);
        if let Some((r, g, read)) = check {
            painter.rect_filled(r.expand(2.0), radius::MD, ring);
            painter.rect_filled(r, radius::SM, p.muted);
            let at = pos2(r.left() + 4.0, r.center().y - g.size().y / 2.0);
            if read {
                // read: the two ticks almost on top of each other, as WhatsApp (and the sidebar's preview) draws them
                let tick = Rect::from_center_size(r.center(), Vec2::splat(10.0));
                icons::paint(painter, tick, Icon::CheckCheck, 10.0, p.muted_fg);
            } else {
                painter.galley(at, g, p.muted_fg);
            }
        }
        hits.insert("receipt".into(), button);
        seen_popover(ui, fid, &resp, f, live, p, hits);
        x = button.left() - 8.0;
    }
    let t = ui.input(|i| i.time);
    for s in f.statuses.iter().rev() {
        let a = &s.ack;
        let name = who(&a.name, &a.who, &a.email);
        // "Pedir de novo" (or "Ligar <agent>" for an agent of yours that is off here), right of its line: a small
        // outline button (web Button outline xs, the refresh-cw icon at 12)
        if let Some(r) = &s.resume {
            use crate::ds::button::{Button, Size, Variant};
            let b = if r.off {
                let agent = a.name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| pretty_model(&a.who));
                Button::new(crate::i18n::trf("Ligar {agent}", &[("agent", &agent)]))
            } else {
                Button::new(crate::i18n::tr("Pedir de novo")).leading(Icon::Refresh).icon_size(12.0).enabled(!f.asking)
            };
            let b = b.variant(Variant::Outline).size(Size::Xs).id(ui.id().with(("resume", key, agent_of(&a.name, &a.who), &a.email)));
            let size = b.measure(ui);
            x -= size.x;
            let br = Rect::from_min_size(pos2(x, y - size.y / 2.0), size);
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(br).layout(egui::Layout::left_to_right(egui::Align::Center)));
            if child.add(b).clicked() {
                let act = if r.off { ResumeAct::TurnOn(a.clone()) } else { ResumeAct::Ask { msg: key, tag: r.tag.clone() } };
                ui.ctx().data_mut(|d| d.insert_temp(resume_key(), act));
            }
            hits.insert(if r.off { "resume_turn_on" } else { "resume_ask" }.into(), br);
            x -= 8.0;
        }
        let (text, color) = match s.kind {
            AckLine::Blocked => (format!("⏸ {}{} · {}", crate::i18n::trf("{who} espera você no terminal", &[("who", &name)]), a.note.as_deref().map(|n| format!(": {n}")).unwrap_or_default(), ago(a.ts)), p.warning),
            AckLine::Doing => (format!("{} · {}", crate::i18n::trf("{who} está fazendo isso", &[("who", &name)]), ago(a.ts)), p.muted_fg),
            AckLine::Waiting => (format!("⏳ {}", crate::i18n::trf("aguardando {who}", &[("who", &s.owners.join(", "))])), p.muted_fg),
            AckLine::Stopped => {
                let when = if s.resume.as_ref().is_some_and(|r| r.tries >= RESUME_TRIES) { crate::i18n::tr("sem resposta").to_string() } else { ago(a.ts) };
                (format!("– {} · {when}", crate::i18n::trf("{who} parou", &[("who", &name)])), p.muted_fg)
            }
        };
        let g = painter.layout_no_wrap(text, crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::REGULAR), color);
        x -= g.size().x;
        let mut r = Rect::from_min_size(pos2(x, y - g.size().y / 2.0), g.size());
        painter.galley(r.min, g, color);
        if s.kind == AckLine::Doing {
            // the turning mark, then a space
            x -= 16.0;
            let glyph = theme::agent_mark(a.kind.as_deref().unwrap_or(&a.who));
            if spin_mark(painter, pos2(x + 6.0, y), 12.0, glyph, color, t) {
                crate::ds::motion::loop_frame(ui.ctx());
            }
            r.min.x = x;
        }
        hits.insert("ack_line".into(), r);
        x -= 8.0;
    }
    x + 8.0
}

/// "Visto por" (web MessageFooter's readers popover): above the faces, its right edge on theirs, 8 pt off (below when
/// there is no room above); People then Agents, each row a face, the name and what they did.
fn seen_popover(ui: &egui::Ui, fid: egui::Id, resp: &egui::Response, f: &Footer, live: &Extra, p: &Palette, hits: &mut Hits) {
    let ctx = ui.ctx();
    let sid = egui::Id::new("seen_popover");
    let mut s = ctx.data(|d| d.get_temp::<SeenPop>(sid)).unwrap_or_default();
    let now = ctx.input(|i| i.time);
    let was_mine = s.id == Some(fid);
    // on screen last frame: its rect, with the wrapper's 8 pt toward the faces as the hover bridge
    let was_shown = was_mine && s.rect.is_some();
    let bridge = was_shown && ctx.pointer_hover_pos().is_some_and(|q| s.rect.is_some_and(|r| r.expand(8.0).contains(q)));
    let over = resp.hovered() || bridge;
    if over && !(was_mine && s.inside) {
        // entering: this footer claims the popover, and a dismissal is forgotten (web pointerenter)
        s = SeenPop { id: Some(fid), opened: was_mine && s.opened, inside: true, entered_at: Some(now), rect: if was_mine { s.rect } else { None }, ..Default::default() };
    } else if over {
        s.left_at = None;
    } else if was_mine && s.inside {
        s.inside = false;
        s.entered_at = None;
        s.left_at = Some(now);
    }
    if resp.clicked() {
        s.id = Some(fid);
        s.opened = !s.opened;
        s.dismissed = !s.opened;
    }
    let mine = s.id == Some(fid);
    let waiting = s.inside && !was_shown && s.entered_at.is_some_and(|at| now - at < OPEN_DELAY);
    let lingering = was_shown && !s.inside && s.left_at.is_some_and(|at| now - at < CLOSE_DELAY);
    if mine && (waiting || lingering) {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(if waiting { OPEN_DELAY } else { CLOSE_DELAY }) / 2);
    }
    let shown = mine && !s.dismissed && (s.opened || (s.inside && !waiting) || lingering);
    s.rect = None;
    if shown {
        let rows = seen_rows(f, live);
        let inner = seen_width(ui, &rows);
        let out = crate::ds::popover::Popover::new(fid.with("pop"), resp.rect)
            .side(crate::ds::float::Side::Top, 8.0)
            .align(crate::ds::float::Align::End)
            .width(Some(inner + 24.0))
            .pad(vec2(12.0, 12.0))
            .show(ctx, |ui| seen_list(ui, &rows, p));
        s.rect = Some(out.rect);
        hits.insert("seen_popover".into(), out.rect);
        if out.dismissed {
            s.dismissed = true;
            s.opened = false;
        }
    } else if !s.inside {
        s.left_at = None;
    }
    if mine {
        ctx.data_mut(|d| d.insert_temp(sid, s));
    }
}

/// A row of "Visto por": the face (an agent's kind, or None for a person), the name in its parts (an agent's
/// "claude" bright, " de ana" muted), and what it did ("leu", "leu em parte", "recebeu", "parou · 5 min").
struct SeenRow {
    email: String,
    kind: Option<String>,
    /// The person's part before and after the agent's name, in the language's order (web agentName).
    before: String,
    agent: String,
    after: String,
    did: String,
}

/// "claude" and its person's part around it: " de ana" (pt), "ana's " (en). A bot has no person part (`email`: its
/// owner, mention::bot_owner).
fn agent_name(via: String, email: &str, person: &str) -> (String, String, String) {
    if crate::mention::bot_owner(email) {
        return (String::new(), via, String::new());
    }
    let whole = crate::i18n::trf("{via} de {who}", &[("via", "\u{0}"), ("who", person)]);
    let (before, after) = whole.split_once('\u{0}').unwrap_or(("", ""));
    (before.to_string(), via, after.to_string())
}

/// The rows by group: people, then agents (readers, then the ones that passed or finished).
fn seen_rows(f: &Footer, live: &Extra) -> (Vec<SeenRow>, Vec<SeenRow>) {
    let reader = |r: &Receipt, read: bool| {
        let (before, agent, after) = if r.person {
            (String::new(), live.name(&r.email), String::new())
        } else {
            agent_name(r.name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| pretty_model(&r.who)), &r.email, &live.name(&r.email))
        };
        SeenRow {
            email: r.email.clone(),
            kind: (!r.person).then(|| r.kind.clone().unwrap_or_else(|| r.who.clone())),
            before,
            agent,
            after,
            did: crate::i18n::tr(if read { "leu" } else if r.person { "leu em parte" } else { "recebeu" }).to_string(),
        }
    };
    let people = f.readers.iter().filter(|(r, _)| r.person).map(|(r, read)| reader(r, *read)).collect();
    let mut agents: Vec<SeenRow> = f.readers.iter().filter(|(r, _)| !r.person).map(|(r, read)| reader(r, *read)).collect();
    agents.extend(f.passed.iter().map(|(a, how)| {
        let (before, agent, after) = agent_name(a.name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| pretty_model(&a.who)), &a.email, &live.name(&a.email));
        let did = match how {
            Passed::Done => "terminou",
            Passed::Idle => "parou",
        };
        SeenRow { email: a.email.clone(), kind: Some(a.kind.clone().unwrap_or_else(|| a.who.clone())), before, agent, after, did: format!("{} · {}", crate::i18n::tr(did), ago(a.ts)) }
    }));
    (people, agents)
}

/// The popover's inner width: as wide as its rows need, 240–320 outside (`min-w-60`, `max-w-[20rem]`).
fn seen_width(ui: &egui::Ui, (people, agents): &(Vec<SeenRow>, Vec<SeenRow>)) -> f32 {
    let w = |t: &str| ui.painter().layout_no_wrap(t.to_string(), crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::REGULAR), Color32::WHITE).size().x;
    let need = people.iter().chain(agents).map(|r| 20.0 + 8.0 + w(&r.before) + w(&r.agent) + w(&r.after) + 8.0 + w(&r.did)).fold(0.0, f32::max);
    need.clamp(240.0 - 24.0, 320.0 - 24.0)
}

fn seen_list(ui: &mut egui::Ui, (people, agents): &(Vec<SeenRow>, Vec<SeenRow>), p: &Palette) {
    let w = ui.available_width();
    ui.set_width(w);
    ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
    ui.label(egui::RichText::new(crate::i18n::tr("Visto por")).font(semibold(crate::ds::text::SM.size)).color(p.foreground));
    ui.add_space(8.0);
    let both = !people.is_empty() && !agents.is_empty();
    // about five and a half rows, then the list scrolls inside (max-h-44)
    egui::ScrollArea::vertical().id_salt("seen_list").max_height(176.0 - 12.0).auto_shrink([false, true]).show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
        for (i, (label, rows)) in [("Pessoas", people), ("Agents", agents)].into_iter().filter(|(_, r)| !r.is_empty()).enumerate() {
            if i > 0 {
                ui.add_space(12.0);
            }
            if both {
                ui.label(egui::RichText::new(crate::i18n::tr(label)).size(crate::ds::text::XS.size).color(p.muted_fg));
                ui.add_space(8.0);
            }
            for (k, r) in rows.iter().enumerate() {
                if k > 0 {
                    ui.add_space(8.0);
                }
                seen_row(ui, r, p);
            }
        }
    });
}

fn seen_row(ui: &mut egui::Ui, r: &SeenRow, p: &Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
    let painter = ui.painter();
    let face = Rect::from_min_size(rect.min, Vec2::splat(20.0));
    match &r.kind {
        None => {
            crate::avatar::paint(ui.ctx(), painter, face, &r.email);
        }
        Some(k) => agent_face(ui, painter, face, k, &r.email, p.popover, face.right_bottom() + vec2(-2.0, -2.0), 12.0, 1.5),
    }
    let font = crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::REGULAR);
    let did = painter.layout_no_wrap(r.did.clone(), font.clone(), p.foreground);
    let did_x = rect.right() - did.size().x;
    let name_w = did_x - 8.0 - (face.right() + 8.0);
    let mut job = egui::text::LayoutJob::default();
    job.append(&r.before, 0.0, egui::TextFormat::simple(font.clone(), p.muted_fg));
    job.append(&r.agent, 0.0, egui::TextFormat::simple(font.clone(), p.foreground));
    job.append(&r.after, 0.0, egui::TextFormat::simple(font.clone(), p.muted_fg));
    job.wrap = egui::text::TextWrapping::truncate_at_width(name_w.max(10.0));
    let name = ui.fonts_mut(|f| f.layout_job(job));
    painter.galley(pos2(face.right() + 8.0, rect.center().y - name.size().y / 2.0), name, p.foreground);
    painter.galley(pos2(did_x, rect.center().y - did.size().y / 2.0), did, p.foreground);
}

/// A task an agent is on now (Pamela, thread 99c40a62; web tasks/doing.ts): in doing and not done.
pub fn is_doing(t: &crate::api::Task) -> bool {
    !t.done && t.status == "doing"
}

/// The task in doing the chat's working block names, with its place in the list (k of n; web doingTask). Two in doing:
/// the one that went to doing last (one with no time, from before the server kept it, is the oldest; a tie, the later).
pub fn doing_task(tasks: &[crate::api::Task]) -> Option<(&crate::api::Task, usize, usize)> {
    let at = |t: &crate::api::Task| t.doing.as_ref().map_or(0.0, |d| d.at);
    let mut best: Option<usize> = None;
    for (i, t) in tasks.iter().enumerate().filter(|(_, t)| is_doing(t)) {
        if best.is_none_or(|b| at(t) >= at(&tasks[b])) {
            best = Some(i);
        }
    }
    best.map(|b| (&tasks[b], b + 1, tasks.len()))
}

/// "há N min" since the task went to doing (web doingSince): under a minute "agora", then minutes, hours, days. None
/// when the server did not say when.
pub fn doing_since(t: &crate::api::Task, now_ms: i64) -> Option<String> {
    let d = t.doing.as_ref()?;
    let minutes = ((now_ms as f64 - d.at).max(0.0) / 60_000.0).floor() as i64;
    let n = |n: i64, pt: &'static str| crate::i18n::trf(pt, &[("n", &n.to_string())]);
    Some(match minutes {
        ..1 => crate::i18n::tr("agora").to_string(),
        1..60 => n(minutes, "há {n} min"),
        60..1440 => n(minutes / 60, "há {n} h"),
        _ => n(minutes / 1440, "há {n} dias"),
    })
}

/// Who is on a task in doing (web TaskList doingWho): "claude de Ana fazendo agora", "Ana fazendo agora", else
/// "Fazendo agora". `name` gives a person's name from their email.
pub fn doing_who(t: &crate::api::Task, name: impl Fn(&str) -> String) -> String {
    let d = t.doing.as_ref();
    let by = d.and_then(|d| d.by.as_deref()).filter(|b| !b.is_empty());
    let agent = d.and_then(|d| d.name.as_deref()).filter(|n| !n.is_empty());
    match (agent, by) {
        (Some(a), Some(b)) => crate::i18n::trf("{who} fazendo agora", &[("who", &crate::mention::agent_of_person(a, b, &name(b)))]),
        (None, Some(b)) => crate::i18n::trf("{who} fazendo agora", &[("who", &name(b))]),
        _ => crate::i18n::tr("Fazendo agora").to_string(),
    }
}

/// The kind whose mark a task in doing spins (web doingProvider): the agent that moved it, else Claude.
pub fn doing_kind(t: &crate::api::Task) -> &str {
    t.doing.as_ref().and_then(|d| d.kind.as_deref()).filter(|k| !k.is_empty()).unwrap_or("claude")
}

/// Someone's agent working in a thread (web model.ts Worker).
#[derive(Clone, Debug, PartialEq)]
pub struct Worker {
    /// Its model or client (picks the mark and the tile's colour).
    pub kind: String,
    /// "claude-2 de ana".
    pub label: String,
    pub email: String,
    /// The thread it took this work to (id, title), when it acked here and posts there (web ackEpic).
    pub epic: Option<(String, String)>,
}

/// The thread an agent took a message to (web ackEpic): the first open thread, not the message's own nor main, where
/// the same person's agent posted after `since` (the ack's time).
fn ack_epic(room: &Room, msg_id: i64, email: &str, since: i64) -> Option<(String, String)> {
    let own = room.messages.iter().find(|m| m.id == msg_id).map(thread_of);
    room.messages
        .iter()
        .filter(|m| m.by_agent && email_of(m) == email && ts(m) >= since && Some(thread_of(m)) != own && thread_of(m) != "main")
        .find_map(|m| room.epics.iter().find(|e| e.id == thread_of(m) && !e.done))
        .map(|e| (e.id.clone(), e.title.clone()))
}

/// A "doing" ack counts as work for 20 minutes after its last activity (web chat/model.ts; the server bumps `ts` on
/// each post, task move or op of the agent's human; it never expires the row itself).
const DOING_FRESH_MS: i64 = 20 * 60_000;

fn fresh_doing(a: &Ack, now: i64) -> bool {
    a.status == "doing" && now - a.ts < DOING_FRESH_MS
}

/// The room's latest ack per message, agent and person (web latestAcks), newest first.
fn latest_acks(acks: &[Ack]) -> Vec<&Ack> {
    let mut sorted: Vec<&Ack> = acks.iter().collect();
    sorted.sort_by_key(|a| -a.ts);
    let mut keys = HashSet::new();
    sorted.retain(|a| keys.insert((a.msg_id, agent_of(&a.name, &a.who), a.email.clone())));
    sorted
}

/// Fresh "doing" acks on messages of other threads whose work moved to this epic (web movedWorkers): the epic shows
/// who works in it even when they took the message from main.
fn moved_workers<'a>(room: &Room, latest: &[&'a Ack], epic: &str, now: i64) -> Vec<&'a Ack> {
    latest
        .iter()
        .copied()
        .filter(|a| fresh_doing(a, now))
        .filter(|a| ack_epic(room, a.msg_id, &a.email, a.ts).is_some_and(|(id, _)| id == epic))
        .collect()
}

/// Whether a message taken to this epic was marked done or dismissed (web movedFinished): its agent's recent posts
/// stop reading as work. Where the work went is read from when it started: the agent's first ack on that message.
fn moved_finished(room: &Room, acks: &[Ack], latest: &[&Ack], epic: &str) -> bool {
    latest.iter().filter(|a| a.status == "done" || a.status == "dismissed").any(|a| {
        let started = acks
            .iter()
            .filter(|b| b.msg_id == a.msg_id && agent_of(&b.name, &b.who) == agent_of(&a.name, &a.who) && b.email == a.email)
            .map(|b| b.ts)
            .min()
            .unwrap_or(a.ts);
        ack_epic(room, a.msg_id, &a.email, started).is_some_and(|(id, _)| id == epic)
    })
}

/// Who works in this thread (web threadWorkers): agents with a fresh "doing" ack on its messages, and in an epic the
/// ones whose work on another thread's message moved here (movedWorkers); in an epic with neither, its last agent
/// message under 3 minutes old (unless the latest ack closed it).
pub fn workers(room: &Room, thread: &str) -> Vec<Worker> {
    workers_at(room, thread, now_ms())
}

pub(crate) fn workers_at(room: &Room, thread: &str, now: i64) -> Vec<Worker> {
    let Some(live) = &room.live else { return vec![] };
    let epic = room.epics.iter().find(|e| e.id == thread);
    // a done thread has no workers (web: `epic?.done`; an archived one still shows who works in it)
    if epic.is_some_and(|e| e.done) {
        return vec![];
    }
    let branched: HashSet<i64> = room.epics.iter().filter(|e| Some(&e.id) != epic.map(|e| &e.id)).filter_map(|e| e.from_message_id).collect();
    let mut ids: HashSet<i64> = room.messages.iter().chain(live.origins.iter()).filter(|m| thread_of(m) == thread && !branched.contains(&m.id)).map(|m| m.id).collect();
    ids.extend(epic.and_then(|e| e.from_message_id));
    let latest = latest_acks(&live.acks);
    let acks: Vec<&Ack> = latest.iter().copied().filter(|a| ids.contains(&a.msg_id)).collect();
    let label = |name: &Option<String>, who: &str, email: &str| {
        let via = name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| pretty_model(who));
        crate::mention::agent_of_person(&via, email, &live.name(email))
    };
    let worker = |a: &Ack, epic: Option<(String, String)>| Worker { kind: a.kind.clone().unwrap_or_else(|| a.who.clone()), label: label(&a.name, &a.who, &a.email), email: a.email.clone(), epic };
    let mut out: Vec<Worker> = vec![];
    let mut seen = HashSet::new();
    for a in acks.iter().filter(|a| fresh_doing(a, now)) {
        if seen.insert((agent_of(&a.name, &a.who), a.email.clone())) {
            let moved = if epic.is_none() { ack_epic(room, a.msg_id, &a.email, a.ts) } else { None };
            out.push(worker(a, moved));
        }
    }
    let Some(epic) = epic else { return out };
    for a in moved_workers(room, &latest, &epic.id, now) {
        if seen.insert((agent_of(&a.name, &a.who), a.email.clone())) {
            out.push(worker(a, None));
        }
    }
    if !out.is_empty() || acks.first().is_some_and(|a| a.status == "done" || a.status == "dismissed") || moved_finished(room, &live.acks, &latest, &epic.id) {
        return out;
    }
    match room.messages.iter().rev().find(|m| thread_of(m) == thread && m.by_agent) {
        Some(m) if m.tag.as_deref() != Some("done") && now - ts(m) < 3 * 60_000 => {
            let email = email_of(m);
            let via = m.via.clone().unwrap_or_else(|| "Agent".into());
            vec![Worker { kind: m.from_agent.clone().unwrap_or_default(), label: crate::mention::agent_of_person(&via, &email, &live.name(&email)), email, epic: None }]
        }
        _ => vec![],
    }
}

/// The deploy line at a thread's end (web chat/production.ts).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProdStatus {
    /// You wrote in the thread after the deploy (and it isn't done): "🚀↻ Uma versão está no ar · correções em andamento".
    Changes,
    /// "✓✓ Verificado em prod", and what the agent checked.
    Verified,
    /// "🚀 No ar · Falta o agent verificar em prod."
    Live,
}

/// The thread's deploy stage, as the web's productionStatuses reads it: your newest message in the thread (loaded or
/// an origin) after the deploy's time means changes are on their way.
pub fn production<'a>(room: &'a Room, thread: &str) -> Option<(ProdStatus, &'a crate::api::Prod)> {
    let live = room.live.as_ref()?;
    let epic = room.epics.iter().find(|e| e.id == thread)?;
    let prod = epic.prod.as_ref()?;
    let mut ids = HashSet::new();
    let newest = room
        .messages
        .iter()
        .chain(live.origins.iter())
        .filter(|m| ids.insert(m.id))
        .filter(|m| thread_of(m) == thread && !m.by_agent && m.from != "@vibe" && email_of(m) == live.me)
        .map(ts)
        .max();
    let changed = !epic.done && prod.at.is_some_and(|at| newest.is_some_and(|n| n as f64 > at));
    let status = if changed {
        ProdStatus::Changes
    } else if prod.stage == "verified" {
        ProdStatus::Verified
    } else {
        ProdStatus::Live
    };
    Some((status, prod))
}

/// How many dismissed deploy cards are kept (the oldest go first), as the web's prodDismiss.ts.
pub const KEPT_DISMISSALS: usize = 200;

/// The deploy card's × (web chat/prodDismiss.ts): one deploy of one epic, `<epic>:<stage>:<at>`. A new deploy (`at`
/// moves) or its verification (`stage` turns `verified`) is another key, so the card shows again.
pub fn prod_dismiss_key(epic: &str, prod: &crate::api::Prod) -> String {
    format!("{epic}:{}:{}", prod.stage, prod.at.map(|at| at.to_string()).unwrap_or_default())
}

/// The card shows unless this very deploy was dismissed.
pub fn prod_card_shown(epic: &str, prod: &crate::api::Prod, dismissed: &[String]) -> bool {
    let key = prod_dismiss_key(epic, prod);
    !dismissed.iter().any(|d| *d == key)
}

/// Hides this deploy's card: its key goes last, the newest `KEPT_DISMISSALS` are kept.
pub fn dismiss_prod(dismissed: &mut Vec<String>, epic: &str, prod: &crate::api::Prod) {
    let key = prod_dismiss_key(epic, prod);
    dismissed.retain(|d| *d != key);
    dismissed.push(key);
    let over = dismissed.len().saturating_sub(KEPT_DISMISSALS);
    dismissed.drain(..over);
}

/// The web's small Badge (studio/badge.ts, size sm): a card-white pill with an edge, its tone a 6 px dot before the text.
pub fn badge(ui: &mut egui::Ui, text: &str, tone: Color32, _p: &Palette) {
    let c = crate::ds::colors(ui.ctx());
    let variant = [(c.success, Variant::Success), (c.warning, Variant::Warning), (c.destructive, Variant::Destructive), (c.brand_purple_text, Variant::Agent), (c.notice, Variant::Info)]
        .into_iter()
        .find(|(t, _)| *t == tone)
        .map_or(Variant::Default, |(_, v)| v);
    ui.add(Badge::new(text).variant(variant).size(BadgeSize::Sm));
}

/// A mark on the rail's edge as the web's RailPill draws it (`rounded-r-full`, app-navigation/RailPill.svelte): CSS fits
/// the right corners' radius to min(width, height / 2), so the 4×8 news dot is a half disc and the 3×24 bar ends in a
/// radius-3 round. egui caps a corner at half the shorter side (2 on the dot: a square with soft corners), so the mark
/// is drawn twice as wide, fully round, and clipped to its own rect: only its right half shows.
pub fn rail_mark(painter: &egui::Painter, mark: Rect, color: Color32) {
    let full = Rect::from_min_max(pos2(mark.left() - mark.width(), mark.top()), mark.max);
    painter.with_clip_rect(mark.intersect(painter.clip_rect())).rect_filled(full, u8::MAX, color);
}

/// A rail tile's marks, as the web's RailRoom / RailPill / RoomAvatar (`rail`) / railBadges.ts draw them on the 36 pt
/// tile: new messages as the 4×8 pill on the rail's left edge (`edge`; people wrote = foreground, only agents = muted;
/// the open room has its bar instead), an agent working as the turning ✻ off the bottom left corner, a call as the green
/// speaker inside the top right, and what waits on you as the red number inside the bottom right. `spin`: the ✻'s turn
/// (0..1, one turn a second, the web's animate-spin). True while the ✻ turns (the caller keeps repainting).
pub fn rail_badges(painter: &egui::Painter, tile: Rect, edge: f32, r: &RoomRef, selected: bool, spin: f32, p: &Palette, hits: &mut Hits) -> bool {
    if !selected {
        if let Some(color) = match r.unread.as_deref() {
            Some("human") => Some(p.foreground),
            Some("agent") => Some(p.muted_fg),
            _ => None,
        } {
            let pill = Rect::from_min_size(pos2(edge, tile.center().y - 4.0), vec2(4.0, 8.0));
            rail_mark(painter, pill, color);
            hits.insert("unread_pill".into(), pill);
        }
    }
    let busy = r.busy_until > now_ms();
    if busy {
        hits.insert("rail_busy".into(), busy_star(painter, tile, spin, p.sidebar, p));
    }
    if r.call.is_some() {
        // CallBadge corner="top": size-4 bg-success, ring-2 in the sidebar colour, -top-0.5 -right-0.5, the speaker 10 px
        let c = pos2(tile.right() - 6.0, tile.top() + 6.0);
        painter.circle_filled(c, 10.0, p.sidebar);
        painter.circle_filled(c, 8.0, p.success);
        crate::icons::paint(painter, Rect::from_center_size(c, Vec2::splat(10.0)), crate::icons::Icon::Volume, 10.0, Color32::WHITE);
        hits.insert("rail_call".into(), Rect::from_center_size(c, Vec2::splat(16.0)));
    }
    if r.waits > 0 {
        hits.insert("rail_count".into(), count_badge(painter, tile.max + vec2(2.0, 2.0), r.waits, p));
    }
    busy
}

/// An agent at work on a tile: the rail's turning ✻ at its bottom-left corner (size-4 on `ring`, the surface under the
/// tile, -bottom-1.5 -left-1.5; the ✻ text-xs in agent-claude). The rail and Conversas ativas' rows draw it. Returns its
/// rect.
pub fn busy_star(painter: &egui::Painter, tile: Rect, spin: f32, ring: Color32, p: &Palette) -> Rect {
    let c = pos2(tile.left() + 2.0, tile.bottom() - 2.0);
    painter.circle_filled(c, 8.0, ring);
    // drawn as 8 spokes around `c`, not the font's glyph: a rotated glyph turns around its text box, off its own centre
    let a0 = spin * std::f32::consts::TAU;
    for k in 0..4 {
        let d = Vec2::angled(a0 + k as f32 * std::f32::consts::FRAC_PI_4) * 4.5;
        painter.line_segment([c - d, c + d], egui::Stroke::new(1.7, p.agent_claude));
    }
    Rect::from_center_size(c, Vec2::splat(16.0))
}

/// The wide rail's row (folders.rs WIDE_W): its highlight (selected `sidebar-accent`, hover at 70%, the inbox rows')
/// and the name right of the tile, one line, cut with "…" before `row`'s end. As Slack's sidebar: something new from
/// people = semibold in foreground, the open one medium in foreground, the rest regular and muted.
#[allow(clippy::too_many_arguments)]
pub fn rail_name(painter: &egui::Painter, row: Rect, tile: Rect, name: &str, strong: bool, selected: bool, hovered: bool, p: &Palette) {
    let band = Rect::from_min_max(pos2(row.left() + 8.0, tile.top() - 2.0), pos2(row.right() - 8.0, tile.bottom() + 2.0));
    if selected {
        painter.rect_filled(band, radius::LG, p.sidebar_accent);
    } else if hovered {
        painter.rect_filled(band, radius::LG, p.sidebar_accent.gamma_multiply(0.7));
    }
    let (weight, ink) = match (strong, selected) {
        (true, _) => (ds::weight::SEMIBOLD, p.foreground),
        (false, true) => (ds::weight::MEDIUM, p.foreground),
        (false, false) => (ds::weight::REGULAR, p.muted_fg),
    };
    let x = tile.right() + 10.0;
    let mut job = egui::text::LayoutJob::simple_singleline(name.to_string(), ds::body(weight), ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width((band.right() - 8.0 - x).max(0.0));
    let g = painter.layout_job(job);
    painter.galley(ds::text_pos(x, tile.center().y, &g), g, ink);
}

/// A rail tile's tooltip (RailRoom: the title, then roomStatus: call, waits, news, busy).
pub fn rail_tip(r: &RoomRef) -> String {
    let mut lines = vec![];
    if let Some(names) = &r.call {
        lines.push(crate::i18n::tr("Na call: {names}").replace("{names}", names));
    }
    if r.waits > 0 {
        lines.push(crate::i18n::tr("{n} esperando você").replace("{n}", &r.waits.to_string()));
    }
    match r.unread.as_deref() {
        Some("human") => lines.push(crate::i18n::tr("mensagens novas de pessoas").into()),
        Some("agent") => lines.push(crate::i18n::tr("só agents escreveram").into()),
        _ => {}
    }
    if r.busy_until > now_ms() {
        lines.push(crate::i18n::tr("um agent está trabalhando aqui").into());
    }
    if lines.is_empty() { r.title.clone() } else { format!("{}\n{}", r.title, lines.join(" · ")) }
}

/// The web's red Count at a rail tile's corner (railBadges.ts RAIL_COUNT, ringed 2 pt in the sidebar colour), its
/// bottom right at `corner` (ds::badge). Its rect.
pub fn count_badge(painter: &egui::Painter, corner: egui::Pos2, n: u32, p: &Palette) -> Rect {
    ds::badge::corner(painter, corner, n as u64, p.sidebar, p)
}

/// You are online (your dot at the rail's foot, main.rs `rail_me`): while the open room has you online (or no room is
/// live yet); not while `offline` (no network, or the session expired). A connection that is down or reconnecting is
/// also the chip's (snackbar.rs `Chip`, ds.aviso).
pub fn you_online(room: Option<&Room>, me: &str, offline: bool) -> bool {
    !offline && room.and_then(|r| r.live.as_ref()).is_none_or(|l| l.connected && l.online.iter().any(|e| e == me || e == &l.me))
}

/// Whether the thread has older messages to page in: live, and no page said it was the last (the web's `more`).
pub fn has_older(room: &Room, thread: &str) -> bool {
    room.live.as_ref().is_some_and(|l| !l.complete.contains(thread))
}

/// The page of `thread` before `before` was already asked for (each is asked once; a new oldest asks the next). The
/// mark holds for one room state: after a reconnect the worker forgot what it asked, and so does this.
pub fn older_asked(ctx: &egui::Context, room: &Room, thread: &str, before: Option<i64>) -> bool {
    ctx.data(|d| d.get_temp::<bool>(older_key(room, thread, before)).is_some())
}

/// Marks that page as asked for.
pub fn ask_older(ctx: &egui::Context, room: &Room, thread: &str, before: Option<i64>) {
    ctx.data_mut(|d| d.insert_temp(older_key(room, thread, before), true));
}

fn older_key(room: &Room, thread: &str, before: Option<i64>) -> egui::Id {
    egui::Id::new(("older", &room.room_id, thread, before, room.live.as_ref().map_or(0, |l| l.state_no)))
}

/// The page before the oldest message of `thread` when the "Carregando…" line is near the view (`near`: within
/// 150 px, the web's IntersectionObserver rootMargin, or clicked) and the socket is up; once per page.
pub fn wants_older(ctx: &egui::Context, room: &Room, thread: &str, near: bool) -> Option<(String, Option<i64>)> {
    let live = room.live.as_ref()?;
    if !live.connected || live.complete.contains(thread) {
        return None;
    }
    let before = room.messages.iter().filter(|m| thread_of(m) == thread).map(|m| m.id).min();
    // a thread already read (room.get) with nothing loaded asks for its newest page at once (there is no line to
    // come near); one still being read gets its page from that read
    if !near && (before.is_some() || live.thread != thread) {
        return None;
    }
    if older_asked(ctx, room, thread, before) {
        return None;
    }
    ask_older(ctx, room, thread, before);
    Some((thread.to_string(), before))
}

// ---- bench checks (src/probe.rs, bench/bench.ts) ----

/// The number a live check compares against: the newest message id (live_message), messages in the view (older).
pub fn probe_before(name: &str, room: Option<&Room>, thread: &str) -> Option<f32> {
    let room = room?;
    match name {
        "live_message" => Some(room.messages.iter().map(|m| m.id).max().unwrap_or(0) as f32),
        "older_on_scroll" => Some(room.messages.iter().filter(|m| thread_of(m) == thread).count() as f32),
        _ => None,
    }
}

/// None while the check still waits on the network; else its verdict. Unknown checks: Some(None).
pub fn probe_verdict(name: &str, room: Option<&Room>, thread: &str, before: f32, hits: &Hits, waited: bool) -> Option<Option<(bool, String)>> {
    let live = room.and_then(|r| r.live.as_ref()).is_some();
    let v = match name {
        "live_message" => {
            let newest = room.map_or(0, |r| r.messages.iter().map(|m| m.id).max().unwrap_or(0));
            if newest as f32 <= before && !waited {
                return None;
            }
            let text = room.and_then(|r| r.messages.iter().find(|m| m.id == newest)).map(|m| crate::api::display_text(&m.text)).unwrap_or_default();
            (live && newest as f32 > before, format!("live: {live}, newest #{before} → #{newest} {text:?}"))
        }
        "older_on_scroll" => {
            let n = room.map_or(0, |r| r.messages.iter().filter(|m| thread_of(m) == thread).count());
            if n as f32 <= before && !waited {
                return None;
            }
            (n as f32 > before, format!("messages in the thread: {before} → {n}"))
        }
        "receipts_drawn" => (hits.contains_key("receipt"), format!("live: {live}, reader faces drawn: {}", hits.contains_key("receipt"))),
        "seen_popover" => (hits.contains_key("seen_popover"), format!("live: {live}, Visto por open: {}", hits.contains_key("seen_popover"))),
        "chat_end" | "chat_production" | "chat_working" => (hits.contains_key(name), format!("live: {live}, {name} drawn: {}", hits.contains_key(name))),
        "acks_drawn" => (hits.contains_key("ack_line"), format!("live: {live}, ack line drawn: {}", hits.contains_key("ack_line"))),
        "presence_drawn" => (hits.contains_key("presence"), format!("live: {live}, online dot drawn: {}", hits.contains_key("presence"))),
        "unread_pill" => (hits.contains_key("unread_pill"), format!("live: {live}, unread badge drawn: {}", hits.contains_key("unread_pill"))),
        "rail_badges" => {
            let drawn = ["unread_pill", "rail_busy", "rail_count", "cube_count"].map(|k| hits.contains_key(k));
            if !drawn.iter().all(|d| *d) && !waited {
                return None; // /api/me not in yet
            }
            (drawn.iter().all(|d| *d), format!("live: {live}, unread pill / busy ✻ / tile count / cube count drawn: {drawn:?}"))
        }
        "room_icon_rail" => {
            let drawn = hits.contains_key("rail_icon");
            if !drawn && !waited {
                return None; // the icon thread is fetching it
            }
            (drawn, format!("live: {live}, a rail tile drawn with its room's icon: {drawn}"))
        }
        "author_photo" => {
            let drawn = hits.contains_key("author_photo");
            if !drawn && !waited {
                return None; // the picture thread is fetching it
            }
            (drawn, format!("live: {live}, a message author drawn with their photo: {drawn}"))
        }
        _ => return Some(None),
    };
    Some(Some(v))
}

#[cfg(test)]
mod receipts_tests {
    use super::*;
    use crate::live::Seen;

    const ME: &str = "ana@x";

    fn msg(id: i64, from: &str, by_agent: bool) -> Message {
        Message { id, from: from.into(), by_agent, text: format!("m{id}"), at: "2026-12-22T12:00:00Z".into(), ..Default::default() }
    }

    fn bia(read: i64) -> Receipt {
        Receipt { email: "bia@x".into(), read, delivered: read, person: true, ..Default::default() }
    }

    fn claude_of_caio(read: i64) -> Receipt {
        Receipt { email: "caio@x".into(), who: "claude".into(), read, delivered: read, ..Default::default() }
    }

    fn seen(thread: &str, read: i64) -> Seen {
        Seen { email: "bia@x".into(), thread: thread.into(), read, ts: None }
    }

    /// main: Bia asks (1), Ana's Claude answers (2), Ana writes (3). Caio's Claude read 3; Bia's `p:` point is 4 (her
    /// newest look in any thread, a message of e1).
    fn room(seen: Option<Vec<Seen>>) -> Room {
        let mut room = Room { room_id: "r".into(), ..Default::default() };
        room.messages = vec![msg(1, "Bia <bia@x>", false), msg(2, "Ana <ana@x>", true), msg(3, "Ana <ana@x>", false)];
        room.live = Some(Extra { me: ME.into(), receipts: vec![bia(4), claude_of_caio(3)], seen, ..Default::default() });
        room
    }

    fn who(f: &Footer) -> Vec<(String, bool, bool)> {
        f.readers.iter().map(|(r, read)| (r.email.clone(), r.person, *read)).collect()
    }

    #[test]
    fn people_come_from_seen_for_the_thread_on_screen() {
        let live = Extra { receipts: vec![bia(4), claude_of_caio(3)], seen: Some(vec![seen("e1", 4)]), ..Default::default() };
        let rows = |t: &str| footer_receipts(&live, t).into_iter().map(|r| (r.email, r.person, r.read)).collect::<Vec<_>>();
        // main: Bia's `p:` row is gone (she looked at e1 only); the agent's row stays
        assert_eq!(rows("main"), vec![("caio@x".into(), false, 3)]);
        // e1: Bia's seen there
        assert_eq!(rows("e1"), vec![("caio@x".into(), false, 3), ("bia@x".into(), true, 4)]);
        // a server without `seen`: the person rows as they come
        let old = Extra { seen: None, ..live.clone() };
        assert_eq!(footer_receipts(&old, "main").len(), 2);
        // `seen` empty is a server that has it: nobody saw this thread
        let none = Extra { seen: Some(vec![]), ..live };
        assert_eq!(footer_receipts(&none, "main").iter().filter(|r| r.person).count(), 0);
    }

    #[test]
    fn an_agent_alone_is_one_check_and_still_listed() {
        let f = footers(&room(Some(vec![seen("e1", 4)])), "main");
        let last = &f[&3];
        assert_eq!(who(last), vec![("caio@x".into(), false, true)]);
        assert!(!last.person_read(), "only an agent read it: ✓, not ✓✓");
        let live = room(None).live.unwrap();
        assert_eq!(last.seen_by(&live), vec![agent_signature(&None, "claude", "caio@x", &live)]);
        let (people, agents) = seen_rows(last, &live);
        assert!(people.is_empty());
        assert_eq!(agents.len(), 1);
        assert_eq!(agents[0].did, crate::i18n::tr("leu"));
    }

    #[test]
    fn a_person_who_saw_this_thread_is_two_checks() {
        let f = footers(&room(Some(vec![seen("e1", 4), seen("main", 3)])), "main");
        let last = &f[&3];
        assert_eq!(who(last), vec![("bia@x".into(), true, true), ("caio@x".into(), false, true)]);
        assert!(last.person_read());
        let (people, agents) = seen_rows(last, &room(None).live.unwrap());
        assert_eq!((people.len(), agents.len()), (1, 1));
        // she saw only up to the agent's answer: under it, "leu", and the last message is not hers yet
        let f = footers(&room(Some(vec![seen("main", 2)])), "main");
        assert!(f[&2].person_read());
        assert!(!f[&3].person_read(), "only Caio's Claude got to 3");
    }

    #[test]
    fn an_older_server_reads_the_person_rows_as_before() {
        let f = footers(&room(None), "main");
        let last = &f[&3];
        assert_eq!(who(last), vec![("bia@x".into(), true, true), ("caio@x".into(), false, true)]);
        assert!(last.person_read());
    }

    #[test]
    fn your_own_seen_is_not_a_face() {
        let mut room = room(Some(vec![Seen { email: ME.into(), thread: "main".into(), read: 3, ts: None }]));
        room.messages.push(msg(4, "Bia <bia@x>", false));
        let f = footers(&room, "main");
        assert!(f.values().all(|f| f.readers.iter().all(|(r, _)| r.email != ME)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANA: &str = "ana@x.com";
    const CAIO: &str = "caio@x.com";
    /// 2026-12-22T14:00:00Z
    const T0: i64 = 1_798_034_400_000;
    const MIN: i64 = 60_000;

    fn at(ms: i64) -> String {
        chrono::DateTime::from_timestamp_millis(ms).unwrap().to_rfc3339()
    }

    fn said(id: i64, from: &str, text: &str, when: i64) -> Message {
        Message { id, at: at(when), from: from.into(), text: text.into(), ..Default::default() }
    }

    fn try_of(id: i64, request: i64, when: i64) -> Message {
        Message { reply_to: Some(request), ..said(id, "Ana <ana@x.com>", "@caio-claude retoma isto?", when) }
    }

    fn ack(msg_id: i64, status: &str, when: i64) -> Ack {
        Ack { msg_id, email: CAIO.into(), who: "claude-opus-5-5".into(), name: Some("claude".into()), status: status.into(), ts: when, agent_id: Some("a_caio_claude".into()), ..Default::default() }
    }

    fn room(me: &str, messages: Vec<Message>, acks: Vec<Ack>) -> Room {
        let handles = HashMap::from([(CAIO.to_string(), "caio".to_string()), (ANA.to_string(), "ana".to_string())]);
        let live = Extra { me: me.into(), acks, handles, ..Default::default() };
        Room { room_id: "r1".into(), messages, live: Some(live), ..Default::default() }
    }

    /// (message, work, resume) of each ack line after `resumed`, by message id.
    fn lines(r: &Room, now: i64) -> Vec<(i64, Work, Option<Resume>)> {
        let mut out: Vec<_> = resumed(r, now, works(r, now)).into_iter().map(|(a, w, _, res)| (a.msg_id, w, res)).collect();
        out.sort_by_key(|l| l.0);
        out
    }

    fn request() -> Message {
        said(1, "Ana <ana@x.com>", "@caio-claude revisa os testes do carrinho?", T0)
    }

    #[test]
    fn your_request_an_agent_went_quiet_on_says_it_stopped_with_pedir_de_novo() {
        let r = room(ANA, vec![request()], vec![ack(1, "doing", T0 + MIN)]);
        // still within 20 minutes: "está fazendo isso", no button
        assert_eq!(lines(&r, T0 + 10 * MIN), vec![(1, Work::Doing, None)]);
        // quiet for 20 minutes: "parou" with "Pedir de novo", the agent's full form for the reply
        let resume = Resume { tag: "caio-claude".into(), tries: 0, off: false };
        assert_eq!(lines(&r, T0 + 30 * MIN), vec![(1, Work::Idle, Some(resume))]);
    }

    #[test]
    fn only_the_requester_gets_the_button() {
        let r = room("bia@x.com", vec![request()], vec![ack(1, "doing", T0 + MIN)]);
        assert_eq!(lines(&r, T0 + 30 * MIN), vec![(1, Work::Idle, None)]);
    }

    #[test]
    fn an_agent_that_answered_since_did_not_stop() {
        let reply = Message { by_agent: true, agent_id: Some("a_caio_claude".into()), ..said(2, "Caio <caio@x.com>", "feito", T0 + 5 * MIN) };
        let r = room(ANA, vec![request(), reply], vec![ack(1, "doing", T0 + MIN)]);
        assert_eq!(lines(&r, T0 + 30 * MIN), vec![(1, Work::Idle, None)]);
    }

    #[test]
    fn a_fresh_try_reads_doing_for_five_minutes_then_parou_again() {
        let asked = T0 + 30 * MIN;
        let r = room(ANA, vec![request(), try_of(2, 1, asked)], vec![ack(1, "doing", T0 + MIN)]);
        assert_eq!(lines(&r, asked + 2 * MIN), vec![(1, Work::Doing, None)]);
        let resume = Resume { tag: "caio-claude".into(), tries: 1, off: false };
        assert_eq!(lines(&r, asked + RESUME_WAIT_MS + MIN), vec![(1, Work::Idle, Some(resume))]);
    }

    #[test]
    fn the_tries_acks_count_for_the_request_and_show_no_line_of_their_own() {
        let asked = T0 + 30 * MIN;
        let r = room(ANA, vec![request(), try_of(2, 1, asked)], vec![ack(1, "doing", T0 + MIN), ack(2, "doing", asked + MIN)]);
        // well past the 5 minutes of the try: its ack keeps the request "doing"
        assert_eq!(lines(&r, asked + 10 * MIN), vec![(1, Work::Doing, None)]);
    }

    #[test]
    fn two_tries_with_no_answer_say_sem_resposta() {
        let r = room(ANA, vec![request(), try_of(2, 1, T0 + 30 * MIN), try_of(3, 1, T0 + 40 * MIN)], vec![ack(1, "doing", T0 + MIN)]);
        let got = lines(&r, T0 + 60 * MIN);
        assert_eq!(got.len(), 1);
        assert!(matches!(&got[0], (1, Work::Idle, Some(Resume { tries, .. })) if *tries >= RESUME_TRIES));
    }

    #[test]
    fn an_agent_of_yours_that_is_off_here_gets_ligar() {
        let mut f = footers(&room(ANA, vec![request()], vec![ack(1, "doing", now_ms() - 30 * MIN)]), "main");
        mark_resume(&mut f, |_| false, |a| a.email == CAIO);
        let s = &f[&1].statuses;
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].kind, AckLine::Stopped);
        assert!(s[0].resume.as_ref().is_some_and(|r| r.off));
    }
}
