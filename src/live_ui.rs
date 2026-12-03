//! What only the live room gives, drawn as the web draws it: the footer under a message (web chat/MessageFooter.svelte:
//! ack lines "✻ claude-2 de ana está fazendo isso · agora", and the readers' faces with ✓/✓✓), who is working in a
//! thread (chat/model.ts threadWorkers), the rail's badges (app-navigation/RailRoom.svelte), your presence dot, the
//! older-page request when the list is scrolled to the top, and the bench checks of all that.

use crate::api::{Message, Room, RoomRef};
use crate::ds::radius;
use crate::live::{Ack, Extra, Receipt, agent_of};
use crate::md::bold;
use crate::probe::Hits;
use crate::theme::{self, Palette};
use crate::ds::tooltip::DsTooltip;
use egui::{Color32, FontId, Rect, Sense, Vec2, pos2, vec2};
use std::collections::{HashMap, HashSet};

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn ts(m: &Message) -> i64 {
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

pub struct Status {
    ack: Ack,
    /// blocked, doing, done or waiting (an idle ack is a face: `passed`).
    kind: &'static str,
    owners: Vec<String>,
}

#[derive(Default)]
pub struct Footer {
    statuses: Vec<Status>,
    /// (receipt, read): read = it read this message, else it got it.
    readers: Vec<(Receipt, bool)>,
    /// Agents that looked and did nothing (idle acks): a face beside the readers.
    passed: Vec<Ack>,
}

/// The web's messageFooters for one thread: each agent's latest ack under its message, each reader's face (people and
/// agents) under the last message of someone else they saw, one "seen" per run of messages from the same person.
pub fn footers(room: &Room, thread: &str) -> HashMap<i64, Footer> {
    let Some(live) = &room.live else { return HashMap::new() };
    let now = now_ms();
    let mut out: HashMap<i64, Footer> = HashMap::new();
    let (mut latest, mut seen) = (HashSet::new(), HashSet::new());
    let mut acks = live.acks.clone();
    acks.sort_by_key(|a| -a.ts);
    for ack in acks {
        let key = (ack.msg_id, agent_of(&ack.name, &ack.who), ack.email.clone());
        if !latest.insert(key.clone()) || ack.status == "dismissed" {
            continue;
        }
        // dedup in task order: a HashSet's order is random per instance, and this runs every frame, so the names shuffled
        let mut uniq = HashSet::new();
        let owners: Vec<String> = room
            .epics
            .iter()
            .filter(|e| e.from_message_id == Some(ack.msg_id) && !e.archived)
            .flat_map(|e| e.tasks.iter().filter(|t| !t.done).filter_map(|t| t.owner.as_deref().map(|o| crate::person(o).0)))
            .filter(|o| uniq.insert(o.clone()))
            .collect();
        let kind = match ack.status.as_str() {
            "blocked" => "blocked",
            "doing" if now - ack.ts < 20 * 60_000 => "doing",
            "done" => "done",
            _ if !owners.is_empty() => "waiting",
            _ => "idle",
        };
        seen.insert(key);
        let f = out.entry(ack.msg_id).or_default();
        if kind == "idle" {
            f.passed.push(ack);
        } else {
            f.statuses.push(Status { ack, kind, owners });
        }
    }
    let list: Vec<&Message> = room.messages.iter().filter(|m| thread_of(m) == thread && m.tag.as_deref() != Some("fire")).collect();
    let mut readers: Vec<Receipt> = vec![];
    for r in &live.receipts {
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
        let own = |m: &Message| email_of(m) == r.email && m.by_agent != r.person;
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
            to.readers.iter().any(|(r, _)| agent_of(&r.name, &r.who) == who && r.email == email) || to.passed.iter().any(|p| agent_of(&p.name, &p.who) == who && p.email == email)
        };
        for (r, _) in readers {
            if !has(to, &agent_of(&r.name, &r.who), &r.email) {
                let read = r.read >= b.id;
                to.readers.push((r, read));
            }
        }
        for p in passed {
            if !has(to, &agent_of(&p.name, &p.who), &p.email) {
                to.passed.push(p);
            }
        }
    }
    for f in out.values_mut() {
        f.readers.sort_by_key(|(r, read)| (!read, !r.person));
    }
    out
}

/// The footer row under a message (web MessageFooter): ack lines, then up to 3 faces (readers, then agents that
/// passed), "+N", and the ✓ / ✓✓ pill tucked at the last face's bottom right, at the row's right.
impl Footer {
    /// Only faces (no ack line): with no reaction either, the row hangs in the gap under the message and takes no
    /// height (web Message.svelte `facesOnly`).
    pub fn faces_only(&self) -> bool {
        self.statuses.is_empty() && !(self.readers.is_empty() && self.passed.is_empty())
    }
}

/// The footer painted right-aligned on the 24 px line `rect` (the message body's width): ack lines, then the faces.
/// Returns the left edge of what it painted, so the reaction chips on the same line stop before it.
pub fn footer(ui: &egui::Ui, rect: Rect, f: &Footer, live: &Extra, p: &Palette, hits: &mut Hits) -> f32 {
    let who = |name: &Option<String>, model: &str, email: &str| format!("{} de {}", name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| pretty_model(model)), live.name(email));
    let painter = ui.painter();
    let y = rect.center().y;
    let mut x = rect.right() - 4.0;
    // (email, agent kind or None for a person)
    let mut faces: Vec<(String, Option<String>)> = f.readers.iter().map(|(r, _)| (r.email.clone(), (!r.person).then(|| r.kind.clone().unwrap_or_else(|| r.who.clone())))).collect();
    for a in &f.passed {
        if !f.readers.iter().any(|(r, _)| agent_of(&r.name, &r.who) == agent_of(&a.name, &a.who) && r.email == a.email) {
            faces.push((a.email.clone(), Some(a.kind.clone().unwrap_or_else(|| a.who.clone()))));
        }
    }
    if !faces.is_empty() {
        let right = x;
        let check = (!f.readers.is_empty()).then(|| {
            let read = f.readers.iter().any(|r| r.1);
            let g = painter.layout_no_wrap(if read { "✓✓" } else { "✓" }.into(), bold(8.0), p.muted_fg);
            let w = (g.size().x + 7.0).max(14.0);
            x -= w;
            (Rect::from_min_size(pos2(x, y), vec2(w, 14.0)), g)
        });
        let more = faces.len().saturating_sub(3);
        let shown = faces.len().min(3) + (more > 0) as usize;
        // the last face's center sits 4 pt left of the check's edge (-ml-1); each earlier one 14 pt further (-ml-1.5)
        let last = if check.is_some() { x - 4.0 + 4.0 } else { x - 10.0 };
        let first = last - 14.0 * (shown - 1) as f32;
        for (i, (email, kind)) in faces.iter().take(3).enumerate() {
            let c = pos2(first + 14.0 * i as f32, y);
            painter.circle_filled(c, 12.0, p.background);
            crate::avatar::paint(ui.ctx(), painter, Rect::from_center_size(c, Vec2::splat(20.0)), email);
            if let Some(k) = kind {
                let (glyph, bg, fg) = theme::agent_glyph(k);
                let mc = c + vec2(-8.0, 8.0);
                painter.circle_filled(mc, 6.5, p.background);
                painter.circle_filled(mc, 5.0, bg);
                painter.text(mc, egui::Align2::CENTER_CENTER, glyph, FontId::proportional(6.0), fg);
            }
        }
        if more > 0 {
            let c = pos2(last, y);
            painter.circle_filled(c, 12.0, p.background);
            painter.circle_filled(c, 10.0, p.muted);
            painter.text(c, egui::Align2::CENTER_CENTER, format!("+{more}"), FontId::proportional(9.0), p.muted_fg);
        }
        if let Some((r, g)) = check {
            painter.rect_filled(r.expand(2.0), 9.0, p.background);
            painter.rect_filled(r, 7.0, p.muted);
            painter.galley(r.center() - g.size() / 2.0, g, p.muted_fg);
        }
        x = first - 12.0;
        let faces_rect = Rect::from_min_max(pos2(x, rect.top()), pos2(right, rect.bottom()));
        hits.insert("receipt".into(), faces_rect);
        {
            let mut lines: Vec<String> = f
                .readers
                .iter()
                .map(|(r, read)| {
                    let name = if r.person { live.name(&r.email) } else { who(&r.name, &r.who, &r.email) };
                    format!("{name} · {}", if *read { "leu" } else if r.person { "leu em parte" } else { "recebeu" })
                })
                .collect();
            lines.extend(f.passed.iter().map(|a| format!("{} · parou · {}", who(&a.name, &a.who, &a.email), ago(a.ts))));
            // on the faces, not the whole footer row, so it opens over what the pointer is on; registered every frame so
            // its Escape dismissal resets when the pointer leaves and its accessible description is always there
            ui.interact(faces_rect, ui.id().with(("receipt", rect.top() as i64)), Sense::hover()).ds_tooltip(lines.join("\n"));
        }
        x -= 8.0;
    }
    for s in f.statuses.iter().rev() {
        let a = &s.ack;
        let name = who(&a.name, &a.who, &a.email);
        let (text, color) = match s.kind {
            "blocked" => (format!("⏸ {name} espera você no terminal{} · {}", a.note.as_deref().map(|n| format!(": {n}")).unwrap_or_default(), ago(a.ts)), p.series[3]),
            "doing" => (format!("{} {name} está fazendo isso · {}", theme::agent_glyph(a.kind.as_deref().unwrap_or(&a.who)).0, ago(a.ts)), p.muted_fg),
            "done" => (format!("✓ {name} fez isso"), p.muted_fg),
            _ => (format!("⏳ aguardando {}", s.owners.join(", ")), p.muted_fg),
        };
        let g = ui.painter().layout_no_wrap(text, FontId::proportional(12.0), color);
        x -= g.size().x;
        let r = Rect::from_min_size(pos2(x, y - g.size().y / 2.0), g.size());
        hits.insert("ack_line".into(), r);
        ui.painter().galley(r.min, g, color);
        x -= 8.0;
    }
    x + 8.0
}

/// Who works in this thread (web threadWorkers): agents with a fresh "doing" ack on its messages; in an epic with no
/// ack, its last agent message under 3 minutes old (unless the latest ack closed it). (kind, "claude-2 de ana", email).
// ponytail: leaves out work moved from the main thread into an epic (ackEpic); add when agents start doing that here.
pub fn workers(room: &Room, thread: &str) -> Vec<(String, String, String)> {
    let Some(live) = &room.live else { return vec![] };
    let now = now_ms();
    let epic = room.epics.iter().find(|e| e.id == thread);
    if epic.is_some_and(|e| e.archived) {
        return vec![];
    }
    let branched: HashSet<i64> = room.epics.iter().filter(|e| Some(&e.id) != epic.map(|e| &e.id)).filter_map(|e| e.from_message_id).collect();
    let mut ids: HashSet<i64> = room.messages.iter().chain(live.origins.iter()).filter(|m| thread_of(m) == thread && !branched.contains(&m.id)).map(|m| m.id).collect();
    ids.extend(epic.and_then(|e| e.from_message_id));
    let mut acks: Vec<&Ack> = live.acks.iter().filter(|a| ids.contains(&a.msg_id)).collect();
    acks.sort_by_key(|a| -a.ts);
    let mut keys = HashSet::new();
    acks.retain(|a| keys.insert((a.msg_id, agent_of(&a.name, &a.who), a.email.clone())));
    let label = |name: &Option<String>, who: &str, email: &str| format!("{} de {}", name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| pretty_model(who)), live.name(email));
    let mut out: Vec<(String, String, String)> = vec![];
    let mut seen = HashSet::new();
    for a in acks.iter().filter(|a| a.status == "doing" && now - a.ts < 20 * 60_000) {
        if seen.insert((agent_of(&a.name, &a.who), a.email.clone())) {
            out.push((a.kind.clone().unwrap_or_else(|| a.who.clone()), label(&a.name, &a.who, &a.email), a.email.clone()));
        }
    }
    if !out.is_empty() || epic.is_none() || acks.iter().find(|a| a.status != "dismissed").is_some_and(|a| a.status == "done") || acks.first().is_some_and(|a| a.status == "dismissed") {
        return out;
    }
    match room.messages.iter().rev().find(|m| thread_of(m) == thread && m.by_agent) {
        Some(m) if m.tag.as_deref() != Some("done") && now - ts(m) < 3 * 60_000 => {
            let email = email_of(m);
            vec![(m.from_agent.clone().unwrap_or_default(), format!("{} de {}", m.via.clone().unwrap_or_else(|| "Agent".into()), live.name(&email)), email)]
        }
        _ => vec![],
    }
}

/// The web's small Badge (studio/badge.ts, size sm): a card-white pill with an edge, its tone a 6 px dot before the text.
pub fn badge(ui: &mut egui::Ui, text: &str, tone: Color32, p: &Palette) {
    let g = ui.painter().layout_no_wrap(text.into(), FontId::proportional(11.0), p.foreground);
    let (rect, _) = ui.allocate_exact_size(vec2(g.size().x + 6.0 + 4.0 + 12.0, 18.0), Sense::hover());
    ui.painter().rect_filled(rect, 9.0, p.card);
    ui.painter().rect_stroke(rect, 9.0, egui::Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    ui.painter().circle_filled(pos2(rect.left() + 9.0, rect.center().y), 3.0, tone);
    ui.painter().galley(pos2(rect.left() + 16.0, rect.center().y - g.size().y / 2.0), g, p.foreground);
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
        // size-4 on the sidebar's fill, -bottom-1.5 -left-1.5; the ✻ text-xs in agent-claude, turning
        let c = pos2(tile.left() + 2.0, tile.bottom() - 2.0);
        painter.circle_filled(c, 8.0, p.sidebar);
        // drawn as 8 spokes around `c`, not the font's glyph: a rotated glyph turns around its text box, off its own centre
        let a0 = spin * std::f32::consts::TAU;
        for k in 0..4 {
            let d = Vec2::angled(a0 + k as f32 * std::f32::consts::FRAC_PI_4) * 4.5;
            painter.line_segment([c - d, c + d], egui::Stroke::new(1.7, p.agent_claude));
        }
        hits.insert("rail_busy".into(), Rect::from_center_size(c, Vec2::splat(16.0)));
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

/// The web's red Count at a rail tile's corner (railBadges.ts RAIL_COUNT: h-4 min-w-4 px-1 text-2xs, ringed 2 pt in the
/// sidebar colour), its bottom right at `corner`. Its rect.
pub fn count_badge(painter: &egui::Painter, corner: egui::Pos2, n: u32, p: &Palette) -> Rect {
    let g = painter.layout_no_wrap(n.to_string(), FontId::proportional(11.0), p.destructive_fg);
    let w = (g.size().x + 8.0).max(16.0);
    let rect = Rect::from_min_max(corner - vec2(w, 16.0), corner);
    painter.rect_filled(rect.expand(2.0), radius::CONTROL, p.sidebar);
    painter.rect_filled(rect, radius::MD, p.destructive);
    painter.galley(rect.center() - g.size() / 2.0, g, p.destructive_fg);
    rect
}

/// Your status dot (the sidebar foot): lime while the room socket has you online, muted while it reconnects.
/// `offline`: no network (the app shows its cache): a grey dot and "Offline".
pub fn presence_dot(painter: &egui::Painter, c: egui::Pos2, room: &Room, me: &str, offline: bool, p: &Palette, hits: &mut Hits) -> &'static str {
    let online = !offline && room.live.as_ref().is_none_or(|l| l.connected && l.online.iter().any(|e| e == me || e == &l.me));
    painter.circle_filled(c, 6.0, p.muted);
    painter.circle_filled(c, 4.5, if online { p.brand } else { p.subtle_fg });
    if online && room.live.is_some() {
        hits.insert("presence".into(), Rect::from_center_size(c, Vec2::splat(9.0)));
    }
    if offline { "Offline" } else if online { "Online" } else { "Reconectando…" }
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
    // a thread the socket already opened with nothing loaded asks for its newest page at once (there is no line to
    // come near); one that is still opening gets its page from `thread.open`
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
mod tests {
    use super::*;
    #[test]
    fn models_and_ages() {
        assert_eq!(pretty_model("claude-opus-5-5"), "Claude Opus 5.5");
        assert_eq!(pretty_model("claude-sonnet-4-5-20250929"), "Claude Sonnet 4.5");
        assert_eq!(pretty_model("claude-2"), "claude-2");
        assert_eq!(ago(now_ms()), "agora");
        assert_eq!(ago(now_ms() - 5 * 60_000), "5 min");
    }

    /// Whether `pt` is inside the mark's solid fill (triangles whose corners are all opaque: not the feathered rim).
    fn filled(mark: Rect, pt: egui::Pos2) -> bool {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(Default::default(), |ui| rail_mark(ui.painter(), mark, Color32::BLACK));
        out.textures_delta.clear();
        let cross = |a: egui::Pos2, b: egui::Pos2, c: egui::Pos2| (b - a).x * (c - a).y - (b - a).y * (c - a).x;
        ctx.tessellate(out.shapes, 4.0).into_iter().any(|cp| {
            let egui::epaint::Primitive::Mesh(m) = cp.primitive else { return false };
            cp.clip_rect.contains(pt)
                && m.indices.chunks(3).any(|t| {
                    let [a, b, c] = [0, 1, 2].map(|k| m.vertices[t[k] as usize]);
                    let (d1, d2, d3) = (cross(a.pos, b.pos, pt), cross(b.pos, c.pos, pt), cross(c.pos, a.pos, pt));
                    [a, b, c].iter().all(|v| v.color.a() == 255) && ((d1 >= 0.0 && d2 >= 0.0 && d3 >= 0.0) || (d1 <= 0.0 && d2 <= 0.0 && d3 <= 0.0))
                })
        })
    }

    #[test]
    fn rail_marks_are_rounded_r_full() {
        // the 4×8 news dot: a half disc of radius 4 around the edge's middle (0, 14), as the web's rounded-r-full
        let dot = Rect::from_min_size(pos2(0.0, 10.0), vec2(4.0, 8.0));
        assert!(filled(dot, pos2(1.0, 14.0)) && filled(dot, pos2(3.5, 14.0)) && filled(dot, pos2(0.5, 10.6)));
        // inside a 2 pt corner (the old shape) but 4.5 pt from the disc's centre
        assert!(!filled(dot, pos2(3.4, 11.0)) && !filled(dot, pos2(3.4, 17.0)));
        // nothing left of the edge (the doubled shape is clipped to the mark)
        assert!(!filled(dot, pos2(-1.0, 14.0)));
        // the 3×24 bar: square on the left, a radius-3 round at the right top and bottom
        let bar = Rect::from_min_size(pos2(0.0, 0.0), vec2(3.0, 24.0));
        assert!(filled(bar, pos2(2.7, 12.0)) && filled(bar, pos2(0.2, 0.2)));
        assert!(!filled(bar, pos2(2.6, 0.5)) && !filled(bar, pos2(2.6, 23.5)));
    }
}
