//! The right pane's Equipe (Team: people and their agents, you first), as the web's member list
//! (web/features/people/PeoplePanel.svelte with `members`) in Pamela's v3 (Dec 2026): a card with "Convidar pessoas"
//! (→ an email field) and "Aberta pra @<domain>" (a switch: `POST /api/books/<id>/org {open}` as the person, read with
//! `GET` of the same route, which also says the domain), then Online — N / Offline — N (dimmed) / Convidados — N, one
//! row per person: face with a presence dot, the name ("você" after yours) and, on the right, their agents as small marks
//! (`GET /api/books/<id>/agents`, refetched on `/realtime` `agents`), overlapping, each with a status dot: green
//! listening, amber working (an ack `doing`), gray off. The email shows on the row's hover; a mark's hover shows its
//! card (@name da Pessoa · Claude Code, Status, Modelo, Máquina, Contexto). Under your row only "+ Conectar agent" (the
//! dialog, agents.rs `open_wizard`): no switch in the list. A click on your row (its hover says "Seus agents ›") opens
//! "Seus agents" beside it (mock v4): the sidebar foot's own list with each agent's switch for this room
//! (agents.rs `picker_body`, one code path) and "+ Conectar agent".
//! Presence, invites and both reads are live only; without a person session it is the member list.
//! Row actions as the web's (people/PeoplePanel.svelte, api.ts), as the person over HTTP: a name opens your DM with
//! them (`POST /api/friends`, `open_dm`, also behind a message author's photo and name); on hover, an invite's "copiar" (the invite message to the clipboard) and "reenviar"
//! (`POST /members` again), × removes someone or cancels an invite (`DELETE /api/books/<id>/members/<email>`, after the
//! web's confirm); "Pedindo pra entrar" lists access requests with "liberar" and × (`POST /requests {email, ok}`).

use crate::App;
use crate::ds::{self, radius};
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::jobs::{self, Job};
use crate::live_ui::{ago, pretty_model};
use crate::theme::{self, Palette};
use crate::ds::tooltip::{DsTooltip, Side, Tip};
use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, Vec2, pos2, vec2};
use serde_json::{Value, json};
use std::collections::HashSet;

/// Equipe at a wide column, a design question for the team (Rafael, Dec 2026), behind `DECO_TEAM_WIDE`: `a` snaps
/// the column to 360 while Equipe is on screen (main.rs), `b` keeps the width and draws the people as a grid of cards
/// when the column is wide. Unset: today's behaviour (the column at most 330 while Equipe is on screen). For scripted
/// runs only (the screenshots that compare them), as AGENTS.md has every `DECO_*` but the tray's escape hatch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TeamWide {
    Snap,
    Grid,
}

pub fn team_wide() -> Option<TeamWide> {
    team_wide_of(std::env::var("DECO_TEAM_WIDE").ok().as_deref())
}

fn team_wide_of(v: Option<&str>) -> Option<TeamWide> {
    match v {
        Some("a") => Some(TeamWide::Snap),
        Some("b") => Some(TeamWide::Grid),
        _ => None,
    }
}

/// Option B's grid: how many card columns fit `w` (cards at least 200 wide, 8 apart); 1 = the list.
pub fn grid_columns(w: f32) -> usize {
    (((w + 8.0) / 208.0).floor() as usize).max(1)
}

/// Equipe's Online list with you first (web people/model.ts peopleModel): "+ Conectar agent" goes under your row.
pub fn you_first(mut list: Vec<String>, me: &str) -> Vec<String> {
    list.sort_by_key(|e| e != me);
    list
}

/// One agent of a person (web room-sidebar/model.ts PresenceRow): a mark on their Equipe row.
#[derive(Debug, PartialEq)]
pub struct AgentRow {
    pub name: Option<String>,
    /// What picks its mark: its kind or model.
    pub via: String,
    /// The model a process of it reports; None = no process here.
    pub who: Option<String>,
    pub repo: Option<String>,
    /// The computer it runs on, when the room says (only yours: another person's processes don't).
    pub machine: Option<String>,
    pub on: bool,
    pub listening: bool,
    pub seen_at: Option<i64>,
    /// Context use, 0–100.
    pub ctx: Option<u8>,
    pub all_rooms: bool,
    /// {tokens, window, limits: {five_hour|seven_day: {p, r}}} or null: the hover card's meters.
    pub context: Value,
    pub usage: Value,
}

fn ctx_percent(c: &Value) -> Option<u8> {
    let (t, w) = (c["tokens"].as_f64()?, c["window"].as_f64()?);
    Some(if w > 0.0 { (t / w * 100.0).round().clamp(0.0, 100.0) as u8 } else { 0 })
}

/// Short token counts (web compactTokens): 1.2M, 180k.
fn compact_tokens(v: f64) -> String {
    if v >= 1e6 { format!("{}M", (v / 1e5).round() / 10.0) } else { format!("{}k", (v / 1000.0).round()) }
}

fn projection(week: bool, pct: f64, reset: f64, at: f64, now: f64) -> Option<(f32, String)> {
    let (length, first, step) = if week { (604800., 86400., 3600.) } else { (18000., 3600., 600.) };
    let passed = at - (reset - length);
    if reset <= now || passed < first || passed >= length || (now - at).abs() > 3600. || pct >= 100. {
        return None;
    }
    let fraction = passed / length;
    let end = pct / fraction;
    let text = if end > 105. {
        let out = reset - length + passed * 100. / pct;
        if out <= now { return None; }
        let near = (out / step).round() * step;
        let time = chrono::DateTime::from_timestamp((if near > now { near } else { near + step }) as i64, 0)?.with_timezone(&chrono::Local);
        let mut when = time.format("%H:%M").to_string();
        if week { when = format!("{} {when}", weekday(time.format("%u").to_string().parse().ok()?)); }
        trf("No ritmo atual, acaba em {time}", &[("time", &when)])
    } else if end >= 95. {
        tr("No ritmo").to_owned()
    } else {
        let by = if fraction < 0.5 { 5. } else { 1. };
        let left = ((100. - end) / by).round() * by;
        trf("No ritmo atual, sobra cerca de {left}%", &[("left", &left.to_string())])
    };
    Some((fraction as f32, text))
}

#[test]
fn plan_forecast() {
    let now = 1800000000.;
    assert_eq!(projection(false, 50., now + 9000., now, now).unwrap().0, 0.5);
    assert!(projection(true, 20., now + 302400., now, now).unwrap().1.contains("60%"));
    assert!(projection(false, 50., now + 9000., now, now + 3601.).is_none());
    assert!(projection(false, 25., now + 17000., now, now).is_none());
}

/// The hover card's meters (web contextSections): context, then the plan's limits not yet reset. (label, %, detail)
pub fn context_sections(c: &Value, now_ms: i64) -> Vec<(&'static str, u8, String)> {
    card_sections(c, &Value::Null, now_ms).into_iter().map(|(l,p,d,_)| (l,p,d)).collect()
}

type CardMeter = (&'static str, u8, String, Option<(f32, String)>);

fn card_sections(c: &Value, usage: &Value, now_ms: i64) -> Vec<CardMeter> {
    let now = now_ms as f64 / 1000.;
    let at = usage["at"].as_f64().map(|ms| ms / 1000.).filter(|at| {
        !["five_hour", "seven_day"].iter().any(|k| usage[*k]["resets_at"].as_f64().is_some_and(|r| r > 0. && r <= *at))
    });
    let mut out = Vec::new();
    if let Some(pct) = ctx_percent(c) {
        out.push((tr("Contexto"), pct, format!("{pct}% · {}/{}", compact_tokens(c["tokens"].as_f64().unwrap_or(0.0)), compact_tokens(c["window"].as_f64().unwrap_or(0.0))), None));
    }
    for key in ["five_hour", "seven_day"] {
        let l = &c["limits"][key];
        let label = if key == "five_hour" { tr("Sessão de 5h") } else { tr("Semana") };
        let reading = &usage[key];
        let (p, r, pace) = if let (Some(p), Some(r)) = (reading["pct"].as_f64(), reading["resets_at"].as_f64()) {
            let p = p.clamp(0., 100.);
            if r == 0. {
                out.push((label, p.round() as u8, format!("{}%", p.round()), None));
                continue;
            }
            (p, r as i64, at.and_then(|t| projection(key == "seven_day", p, r, t, now)))
        } else if let (Some(p), Some(r)) = (l["p"].as_f64(), l["r"].as_i64()) {
            (p, r, None)
        } else { continue };
        if r as f64 <= now { continue; }
        let Some(at) = chrono::DateTime::from_timestamp(r, 0).map(|t| t.with_timezone(&chrono::Local)) else { continue };
        let at = if key == "five_hour" { at.format("%H:%M").to_string() } else { format!("{} {}", weekday(at.format("%u").to_string().parse().unwrap_or(1)), at.format("%H:%M")) };
        out.push((label, p.round().clamp(0.0, 100.0) as u8, trf("{p}% · reseta {at}", &[("p", &(p.round() as i64).to_string()), ("at", &at)]), pace));
    }
    out
}

/// toLocaleDateString's short weekday, 1 = Monday.
fn weekday(n: usize) -> &'static str {
    let pt = ["seg", "ter", "qua", "qui", "sex", "sáb", "dom"];
    let en = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    (if crate::i18n::english() { en } else { pt })[(n.clamp(1, 7)) - 1]
}

/// A usage meter `n` % full: green, yellow from 60 %, red from 80 % (the runner compacts a free Claude at 75 %).
pub(crate) fn meter(painter: &egui::Painter, bar: Rect, n: u8, p: &Palette) {
    let tone = if n >= 80 { p.bad } else if n >= 60 { p.series[3] } else { p.brand };
    let r = bar.height() / 2.0;
    painter.rect_filled(bar, r, p.muted);
    painter.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * n as f32 / 100.0, bar.height())), r, tone);
}

/// The web's inviteMessage: the room link and the agent setup, to paste in WhatsApp.
pub fn invite_message(title: &str, room: &str, email: &str, origin: &str) -> String {
    let url = format!("{origin}/b/{room}");
    format!(
        "{}\n\n{}\n{}\n\nRead {origin}/llms.txt and set up deco.chat for this project. Room: {url}",
        trf("Te convidei pra sala \"{title}\" no deco.chat: {url}", &[("title", title), ("url", &url)]),
        trf("1. Entra com {email} (o convite chegou nesse email).", &[("email", email)]),
        tr("2. Manda isto pro seu Claude Code:"),
    )
}

/// A small text button (the web's Button xs, ghost or secondary) ending at `right`; its rect.
fn xs_button(painter: &egui::Painter, right: f32, cy: f32, label: &str, fill: Option<Color32>, p: &Palette) -> Rect {
    let g = painter.layout_no_wrap(label.into(), ds::body(ds::weight::MEDIUM), p.foreground);
    let r = Rect::from_min_max(pos2(right - g.size().x - 12.0, cy - 12.0), pos2(right, cy + 12.0));
    if let Some(f) = fill {
        painter.rect_filled(r, radius::SM, f);
    }
    painter.galley(r.center() - g.size() / 2.0, g, p.foreground);
    r
}

fn s(v: &Value) -> Option<String> {
    v.as_str().filter(|x| !x.is_empty()).map(String::from)
}

/// The web's presenceRows: yours are the room's `callable` list (each @name once, its switch); another person's are
/// the processes the room sees, listening first, a non-listening model+repo once, at least 3 (more if more listen here).
pub fn agent_rows(data: &Value, email: &str, me: &str) -> Vec<AgentRow> {
    let agents = data["agents"].as_array().cloned().unwrap_or_default();
    if email == me {
        let personas = crate::agents::yours(data);
        let machines = data["machines"].as_array().cloned().unwrap_or_default();
        let machine = |r: &Value| {
            let named = personas.iter().find(|p| p["id"] == r["id"]).and_then(|p| s(&p["machine_name"]));
            named.or_else(|| machines.iter().find(|m| m["id"].is_string() && m["id"] == r["machine"]).and_then(|m| s(&m["name"])))
        };
        if let Some(callable) = data["callable"].as_array() {
            return callable
                .iter()
                .filter(|r| r["email"] == email)
                .map(|r| {
                    let process = agents.iter().find(|a| a["id"].is_string() && a["id"] == r["process"]);
                    AgentRow {
                        name: s(&r["name"]),
                        via: r["kind"].as_str().unwrap_or("").into(),
                        who: process.and_then(|a| s(&a["who"])),
                        repo: process.and_then(|a| s(&a["repo"])),
                        machine: machine(r),
                        on: r["on"].as_bool().unwrap_or(true),
                        listening: r["listening"].as_bool().unwrap_or(false),
                        seen_at: process.and_then(|a| a["seen_at"].as_i64()),
                        ctx: ctx_percent(&r["context"]),
                        all_rooms: process.is_some_and(|a| a["all_rooms"] == true),
                        context: r["context"].clone(),
                        usage: data["mine"].as_array().and_then(|mine| mine.iter().find(|m| r["id"].is_string() && m["id"] == r["id"]))
                            .map(|m| m["usage"].clone()).unwrap_or_default(),
                    }
                })
                .collect();
        }
    }
    let mut mine: Vec<&Value> = agents.iter().filter(|a| a["email"] == email).collect();
    mine.sort_by_key(|a| !a["listening"].as_bool().unwrap_or(false)); // stable: listening first
    let listeners = mine
        .iter()
        .filter(|a| a["listening"] == true && a["all_rooms"] != true && !a["who"].as_str().unwrap_or("").to_lowercase().contains("haiku"))
        .count();
    let mut seen = HashSet::new();
    mine.into_iter()
        .filter(|a| {
            let id = format!("{}{}", pretty_model(a["who"].as_str().unwrap_or("")), a["repo"].as_str().unwrap_or(""));
            seen.insert(id) || a["listening"] == true
        })
        .take(listeners.max(3))
        .map(|a| AgentRow {
            name: s(&a["name"]),
            via: a["who"].as_str().unwrap_or("").into(),
            who: s(&a["who"]),
            repo: s(&a["repo"]),
            machine: None,
            on: true,
            listening: a["listening"].as_bool().unwrap_or(false),
            seen_at: a["seen_at"].as_i64(),
            ctx: ctx_percent(&a["context"]),
            all_rooms: a["all_rooms"] == true,
            context: a["context"].clone(),
            usage: Value::Null,
        })
        .collect()
}

/// A mark's status dot: green listening, amber working, gray off (Equipe v3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkState {
    Listening,
    Working,
    Off,
}

impl MarkState {
    pub fn color(self, p: &Palette) -> Color32 {
        match self {
            MarkState::Listening => p.brand,
            MarkState::Working => p.warning,
            MarkState::Off => p.muted_fg,
        }
    }
}

/// A mark's dot: off when it is switched off here or not listening; working when an ack of its owner's agent (that
/// @name, or any when the ack names none) says `doing` (agents.rs `working`); else listening.
pub fn mark_state(a: &AgentRow, owner: &str, working: &[(String, Option<String>)]) -> MarkState {
    if !a.on || !a.listening {
        return MarkState::Off;
    }
    let owner = owner.to_lowercase();
    let busy = working.iter().any(|(e, n)| *e == owner && n.as_deref().is_none_or(|n| a.name.as_deref() == Some(n)));
    if busy { MarkState::Working } else { MarkState::Listening }
}

/// One person's row in Equipe: their marks, and what goes under it.
#[derive(Debug, PartialEq)]
pub struct TeamRow {
    pub email: String,
    pub you: bool,
    pub marks: Vec<(AgentRow, MarkState)>,
    /// "+ Conectar agent" under it: your row, with a session. Nothing else goes under a row (no switch: those stay in
    /// the sidebar foot), and nothing under another person's.
    pub connect: bool,
}

/// The row of `email` (agents: the room's `GET …/agents`, None before it came): yours lists your @names (the room's
/// `callable`, on or off), another person's the processes the room sees (`agent_rows`).
pub fn team_row(email: &str, me: &str, agents: Option<&Value>, working: &[(String, Option<String>)], live: bool) -> TeamRow {
    let marks = agents.map(|v| agent_rows(v, email, me)).unwrap_or_default().into_iter().map(|a| {
        let st = mark_state(&a, email, working);
        (a, st)
    });
    TeamRow { email: email.into(), you: email == me, marks: marks.collect(), connect: email == me && live }
}

/// The product a mark is (the tooltip's second line), from its kind or model.
pub fn kind_label(via: &str) -> &'static str {
    let v = via.to_lowercase();
    if v.contains("codex") || v.contains("gpt") || v.contains("openai") {
        "Codex"
    } else if v.contains("gemini") || v.contains("antigravity") || v == "agy" {
        "Antigravity"
    } else if v.contains("opencode") {
        "OpenCode"
    } else if v.contains("cursor") {
        "Cursor"
    } else {
        "Claude Code"
    }
}

/// An agent's mark: its kind's glyph on its colour, in the theme of `p` (#231: Codex shows in dark too).
fn paint_mark(painter: &egui::Painter, r: Rect, via: &str, p: &Palette) {
    let (glyph, bg, fg) = theme::agent_glyph(via, p);
    painter.rect_filled(r, if r.width() > 24.0 { 8.0 } else { 6.0 }, bg);
    painter.text(r.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(if r.width() > 24.0 { 15.0 } else { 12.0 }), fg);
}

/// "Seus agents"' head (mock v4): the compact title and "#sala · só muda aqui" (the switches act on this room only).
pub fn team_agents_head(room_title: &str) -> (&'static str, String) {
    (tr("Seus agents"), trf("#{room} · só muda aqui", &[("room", room_title)]))
}

/// A mark's card (hover): its title, then (label, value) lines; an unknown model, computer or context is left out.
pub fn mark_card(a: &AgentRow, st: MarkState, owner: &str, you: bool) -> (String, Vec<(&'static str, String)>) {
    let agent = a.name.clone().unwrap_or_else(|| kind_label(&a.via).split(' ').next().unwrap_or("agent").to_lowercase());
    let title = if you { format!("@{agent}") } else { trf("@{agent} da {person}", &[("agent", &agent), ("person", owner.split_whitespace().next().unwrap_or(owner))]) };
    let status = match st {
        MarkState::Listening => tr("ouvindo").to_string(),
        MarkState::Working => tr("trabalhando").to_string(),
        MarkState::Off if !a.on => tr("desligado nesta sala").to_string(),
        MarkState::Off => a.seen_at.map_or_else(|| tr("não ouvindo").to_string(), |t| trf("visto há {ago}", &[("ago", &ago(t))])),
    };
    let mut lines = vec![(tr("Status"), status)];
    if let Some(who) = &a.who {
        lines.push((tr("Modelo"), pretty_model(who).trim_start_matches("Claude ").to_string()));
    }
    if let Some(m) = &a.machine {
        lines.push((tr("Máquina"), m.clone()));
    }
    if let Some(n) = a.ctx {
        lines.push((tr("Contexto"), format!("{n}%")));
    }
    (title, lines)
}

/// The web's Switch (studio/Switch.svelte): 32 × 18, the thumb 14.
pub(crate) fn switch(painter: &egui::Painter, r: Rect, on: bool, enabled: bool, p: &Palette) {
    let fade = |c: Color32| if enabled { c } else { theme::mix(p.background, c, 0.5) };
    let track = if on { p.primary } else { theme::mix(p.background, p.foreground, 0.15) };
    painter.rect_filled(r, 9.0, fade(track));
    let x = if on { r.right() - 9.0 } else { r.left() + 9.0 };
    painter.circle_filled(pos2(x, r.center().y), 7.0, fade(p.background));
}

/// A line under the access card: a refusal is red, a write that went through (the DM request's "Pedido enviado…")
/// is a plain muted line, never the error color. A sent invite says so in the web's pill at the window's foot
/// (invite_dialog.rs `sent_notice`), not here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Ok,
    Bad,
}

/// The tone of `nav.notice`, from the write it answers (`nav.wrote`): ok only when that write had no error.
pub fn notice_tone(wrote: Option<&(&'static str, Option<String>)>) -> Tone {
    match wrote {
        Some((_, None)) => Tone::Ok,
        _ => Tone::Bad,
    }
}

pub fn tone_color(t: Tone, p: &Palette) -> Color32 {
    match t {
        Tone::Ok => p.muted_fg,
        Tone::Bad => p.bad,
    }
}

/// The bench's `write_open_org`: the switch was clicked and the server answered that the room is open to the domain.
pub fn org_verdict(nav: &crate::panels::Nav, waited: bool) -> Option<(bool, String)> {
    let sent = nav.swallowed.as_deref().is_some_and(|s| s.starts_with("org "));
    let org = nav.org.as_ref().map(|(_, v)| v.clone());
    let open = org.as_ref().is_some_and(|o| o["org"].is_string() && o["org"] == o["domain"]);
    let detail = format!("write {:?}, org {org:?}, error {:?}", nav.swallowed, nav.org_err);
    match () {
        _ if nav.org_err.is_some() => Some((false, detail)),
        _ if sent && open && !nav.busy => Some((true, detail)),
        _ if waited => Some((false, detail)),
        _ => None,
    }
}

/// The bench's other People writes (`write_people_<kind>`): the write went and came back without an error.
pub fn people_verdict(nav: &crate::panels::Nav, kind: &str, waited: bool) -> Option<(bool, String)> {
    let sent = nav.swallowed.as_deref().is_some_and(|s| s.starts_with(&format!("{kind} ")));
    let detail = format!("write {:?}, answer {:?}", nav.swallowed, nav.wrote);
    match &nav.wrote {
        Some((k, None)) if *k == kind && sent => Some((true, detail)),
        Some((_, Some(_))) => Some((false, detail)),
        _ if waited => Some((false, detail)),
        _ => None,
    }
}

impl App {
    /// Opens your DM with someone (the web's `onopen`): `POST /api/friends`, then the room it answers opens.
    pub(crate) fn open_dm(&mut self, email: &str) {
        let who = email.to_string();
        self.person_write("dm", who.clone(), move |pe| pe.api_post("/api/friends", json!({"email": who})));
    }

    /// One of People's writes about someone, as the person (web people/api.ts createPeopleRequest).
    pub(crate) fn people_write(&mut self, action: &'static str, email: &str) {
        let Some(room) = self.room_id.clone() else { return };
        let who = email.to_string();
        self.nav.status = None;
        self.person_write(action, format!("{room} {who}"), move |pe| match action {
            "remove" => pe.api_delete(&format!("/api/books/{room}/members/{}", crate::person::url_encode(&who))),
            "approve" | "deny" => pe.api_post(&format!("/api/books/{room}/requests"), json!({"email": who, "ok": action == "approve"})),
            _ => pe.api_post(&format!("/api/books/{room}/members"), json!({"email": who})), // resend: the invite again
        });
    }

    /// The reads People needs for the open room, once per room (live only: they go as the person).
    pub(crate) fn people_reads(&mut self, room: &str) {
        if !self.live || self.nav.read_after.is_some_and(|t| std::time::Instant::now() < t) {
            return;
        }
        for (kind, asked) in [("org", self.nav.org_for.clone()), ("agents", self.nav.agents_for.clone())] {
            if asked.as_deref() == Some(room) {
                continue;
            }
            let id = room.to_string();
            if kind == "org" {
                self.nav.org_for = Some(id.clone());
                self.nav.org_err = None;
            } else {
                self.nav.agents_for = Some(id.clone());
            }
            self.nav.jobs.write(Job::Read(kind), jobs::origin(), move |pe| Ok(json!({"room": id, "v": pe.get(&format!("/api/books/{id}/{kind}"))?})));
        }
    }

    pub(crate) fn people(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let (Some(room), Some(id)) = (self.room.clone(), self.room_id.clone()) else { return };
        self.people_reads(&id);
        let live = room.live.as_ref();
        let w = ui.available_width();
        // the bench's write checks name the person they act on (DECO_PROBE_MSG): their row's actions are `target_*`
        let target = self.probe.as_ref().and_then(|_| std::env::var("DECO_PROBE_MSG").ok());
        let writes = self.live && !self.nav.busy;

        // ---- "Pedindo pra entrar": access requests, liberar / × (confirmed) ----
        let requests = live.map(|l| l.requests.clone()).unwrap_or_default();
        if !requests.is_empty() {
            let (h, _) = ui.allocate_exact_size(vec2(w, 28.0), Sense::hover());
            ui.painter().text(pos2(h.left() + 8.0, h.center().y), Align2::LEFT_CENTER, tr("Pedindo pra entrar"), ds::body(ds::weight::MEDIUM), p.muted_fg);
            for a in &requests {
                let email = a["email"].as_str().unwrap_or("").to_string();
                let (row, _) = ui.allocate_exact_size(vec2(w, 44.0), Sense::hover());
                if ui.rect_contains_pointer(row) {
                    ui.painter().rect_filled(row, radius::MD, p.accent);
                }
                let face = Rect::from_center_size(pos2(row.left() + 18.0, row.center().y), Vec2::splat(20.0));
                crate::avatar::paint(ui.ctx(), ui.painter(), face, &email);
                let x = row.right() - 4.0;
                let deny = Rect::from_center_size(pos2(x - 12.0, row.center().y), Vec2::splat(24.0));
                let deny_resp = ui.interact(deny, egui::Id::new(("req_deny", &email)), Sense::click());
                if deny_resp.hovered() {
                    ui.painter().rect_filled(deny, radius::SM, p.muted);
                }
                icons::paint(ui.painter(), deny.shrink(5.0), Icon::X, 14.0, p.muted_fg);
                let ok = xs_button(ui.painter(), deny.left() - 4.0, row.center().y, tr("liberar"), Some(p.muted), p);
                let ok_resp = ui.interact(ok, egui::Id::new(("req_ok", &email)), Sense::click());
                let ago_s = a["ts"].as_i64().map(ago).unwrap_or_default();
                let left = row.left() + 36.0;
                let room_for = (ok.left() - 8.0 - left).max(20.0);
                for (i, (text, size, color)) in [(s(&a["name"]).unwrap_or_else(|| email.clone()), 14.0, p.foreground), (format!("{email} · {}", trf("pediu {ago}", &[("ago", &ago_s)])), 12.0, p.muted_fg)].into_iter().enumerate() {
                    let mut job = egui::text::LayoutJob::simple_singleline(text, FontId::proportional(size), color);
                    job.wrap = egui::text::TextWrapping::truncate_at_width(room_for);
                    let g = ui.painter().layout_job(job);
                    ui.painter().galley(pos2(left, row.center().y + if i == 0 { -18.0 } else { 1.0 }), g, color);
                }
                if target.as_deref() == Some(email.as_str()) {
                    self.hits.insert("target_approve".into(), ok);
                    self.hits.insert("target_deny".into(), deny);
                }
                if writes && ok_resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.people_write("approve", &email);
                }
                if writes && deny_resp.ds_tooltip(trf("Recusar {email}", &[("email", &email)])).clicked() {
                    self.acts.confirm = Some(crate::actions::Confirm::People { email: email.clone(), deny: true, invited: false });
                }
            }
            ui.add_space(24.0);
        }

        // ---- the access card: invite, open to the company ----
        let org = self.nav.org.as_ref().filter(|(r, _)| *r == id).map(|(_, v)| v.clone());
        let domain = org.as_ref().and_then(|o| s(&o["domain"])).filter(|_| !id.starts_with("dm"));
        let rows = 1 + domain.is_some() as usize;
        let card = Rect::from_min_size(ui.cursor().min, vec2(w, 40.0 * rows as f32));
        ui.painter().rect(card, 12.0, p.card, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
        let (r0, resp) = ui.allocate_exact_size(vec2(w, 40.0), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(r0.shrink(1.0), egui::CornerRadius { nw: 11, ne: 11, sw: if rows == 1 { 11 } else { 0 }, se: if rows == 1 { 11 } else { 0 } }, p.accent);
        }
        icons::paint(ui.painter(), Rect::from_center_size(pos2(r0.left() + 20.0, r0.center().y), Vec2::splat(16.0)), Icon::UserPlus, 16.0, p.muted_fg);
        ui.painter().text(pos2(r0.left() + 36.0, r0.center().y), Align2::LEFT_CENTER, tr("Convidar pessoas"), ds::body(ds::weight::REGULAR), p.foreground);
        self.hits.insert("invite_toggle".into(), r0);
        // the web's InviteDialog (src/invite_dialog.rs)
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.open_invite();
        }
        if let Some(d) = &domain {
            let open = org.as_ref().is_some_and(|o| o["org"].is_string());
            let (r1, resp) = ui.allocate_exact_size(vec2(w, 40.0), Sense::click());
            ui.painter().hline(r1.x_range(), r1.top(), Stroke::new(1.0, p.border));
            icons::paint(ui.painter(), Rect::from_center_size(pos2(r1.left() + 20.0, r1.center().y), Vec2::splat(16.0)), Icon::Users, 16.0, p.muted_fg);
            ui.painter().text(pos2(r1.left() + 36.0, r1.center().y), Align2::LEFT_CENTER, trf("Aberta pra @{domain}", &[("domain", d)]), ds::body(ds::weight::REGULAR), p.foreground);
            let sw = Rect::from_min_size(pos2(r1.right() - 12.0 - 32.0, r1.center().y - 9.0), vec2(32.0, 18.0));
            let enabled = !self.nav.busy;
            switch(ui.painter(), sw, open, enabled, p);
            if enabled {
                self.hits.insert("org_switch".into(), sw);
            }
            if enabled && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                let room = id.clone();
                self.person_write("org", format!("{room} {}", !open), move |pe| pe.api_post(&format!("/api/books/{room}/org"), json!({"open": !open})));
            }
        }
        let notice = self.nav.notice.as_ref().map(|n| (n, notice_tone(self.nav.wrote.as_ref())));
        for (line, tone) in self.nav.org_err.as_ref().map(|e| (e, Tone::Bad)).into_iter().chain(notice) {
            ui.add_space(4.0);
            ui.label(egui::RichText::new(line).font(ds::body(ds::weight::REGULAR)).color(tone_color(tone, p)));
        }
        if let Some(line) = &self.nav.status {
            ui.add_space(4.0);
            ui.label(egui::RichText::new(line).font(ds::body(ds::weight::REGULAR)).color(p.muted_fg));
        }
        ui.add_space(16.0);

        self.team_list(ui, &room, &id, p);
    }

    /// Equipe's people: Online / Offline / Convidados, one row each (`team_row`), "+ Conectar agent" under yours. No
    /// switch and no agent list here: the per-room on/off is the sidebar foot's ("Seus agents", agents.rs picker_body).
    fn team_list(&mut self, ui: &mut egui::Ui, room: &crate::api::Room, id: &str, p: &Palette) {
        let live = room.live.as_ref();
        let me = self.me_email();
        let names = crate::panels::names(room);
        let name_of = |e: &str| match live {
            Some(l) => l.name(e),
            None => names.get(e).cloned().unwrap_or_else(|| e.split('@').next().unwrap_or(e).to_string()),
        };
        let w = ui.available_width();
        let target = self.probe.as_ref().and_then(|_| std::env::var("DECO_PROBE_MSG").ok());
        let writes = self.live && !self.nav.busy;
        let invited: Vec<String> = live.map(|l| l.invited.clone()).unwrap_or_default();
        let joined: Vec<String> = room.members.iter().map(|m| m.split(' ').next().unwrap_or(m).to_string()).filter(|e| !invited.contains(e)).collect();
        let online = self.online_now(); // the DM rows' rule too (App::online_now)
        let here = |e: &String| *e == me || online.contains(&e.to_lowercase());
        let groups = [
            ("online", tr("Online"), you_first(joined.iter().filter(|e| here(e)).cloned().collect(), &me)),
            ("offline", tr("Offline"), joined.iter().filter(|e| !here(e)).cloned().collect()),
            ("invited", tr("Convidados"), invited.clone()),
        ];
        let agents = self.nav.agents.as_ref().filter(|(r, _)| *r == id).map(|(_, v)| v.clone());
        // option B (DECO_TEAM_WIDE=b) on a wide column: cards in a grid; your card opens "Seus agents" as your row does
        let grid = team_wide() == Some(TeamWide::Grid) && grid_columns(w) >= 2;
        let working = crate::agents::working(room, crate::live_ui::now_ms());
        let mut first = true;
        let mut tip: Option<(Rect, AgentRow, MarkState, String, bool)> = None;
        let mut you_row: Option<Rect> = None;
        for (key, title, list) in groups {
            if list.is_empty() {
                continue;
            }
            ui.add_space(if first { -4.0 } else { 8.0 }); // + egui's item spacing: the web's pt-1 / pt-4
            first = false;
            let (h, _) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
            ui.painter().text(pos2(h.left() + 8.0, h.center().y - 1.0), Align2::LEFT_CENTER, format!("{title} — {}", list.len()), ds::body(ds::weight::SEMIBOLD), p.muted_fg);
            if grid {
                if let Some(r) = self.people_cards(ui, key, &list, agents.as_ref(), &name_of, p) {
                    you_row = Some(r);
                }
                continue;
            }
            for email in &list {
                let row_model = if key == "invited" { TeamRow { email: email.clone(), you: false, marks: vec![], connect: false } } else { team_row(email, &me, agents.as_ref(), &working, self.live) };
                // your row is a button: it opens "Seus agents" (mock v4), the switches of the sidebar foot beside it
                let (row, resp) = ui.allocate_exact_size(vec2(w, 40.0), if row_model.you && self.live { Sense::click() } else { Sense::hover() });
                let hot = ui.rect_contains_pointer(row) || (row_model.you && self.picker.team);
                let bg = if hot { p.accent } else { p.background };
                if hot {
                    ui.painter().rect_filled(row, radius::MD, p.accent);
                }
                let face = Rect::from_center_size(pos2(row.left() + 22.0, row.center().y), Vec2::splat(28.0));
                crate::avatar::paint(ui.ctx(), ui.painter(), face, email);
                if key != "invited" {
                    let c = face.right_bottom() - vec2(3.0, 3.0);
                    ui.painter().circle_filled(c, 6.0, bg);
                    ui.painter().circle_filled(c, 4.5, if key == "online" { p.brand } else { p.subtle_fg });
                }
                let mine = target.as_deref() == Some(email.as_str());
                // the agents' marks at the row's right (20, rounded 6, ringed in the row's colour), each 4 over the one
                // before it; their dots drawn after them all, so an overlapped mark still shows its state
                let mut x = row.right() - 4.0;
                let n = row_model.marks.len();
                let mut on_mark = false;
                if n > 0 {
                    let x0 = x - 4.0 - (20.0 + (n - 1) as f32 * 16.0);
                    let rects: Vec<Rect> = (0..n).map(|i| Rect::from_min_size(pos2(x0 + i as f32 * 16.0, row.center().y - 10.0), Vec2::splat(20.0))).collect();
                    let pointer = ui.ctx().pointer_hover_pos();
                    let over = rects.iter().rposition(|r| pointer.is_some_and(|q| r.expand(2.0).contains(q)) && ui.rect_contains_pointer(row));
                    for (i, ((a, _), r)) in row_model.marks.iter().zip(&rects).enumerate() {
                        let painter = ui.painter();
                        painter.rect_filled(r.expand(2.0), 8.0, bg);
                        paint_mark(painter, *r, &a.via, p);
                        if over == Some(i) {
                            painter.rect_stroke(r.expand(3.5), 9.0, Stroke::new(1.5, p.foreground), egui::StrokeKind::Inside);
                        }
                        self.hits.insert(format!("team_mark_{email}_{i}"), *r);
                        self.hits.entry("agent_presence".into()).or_insert(*r);
                    }
                    for ((_, st), r) in row_model.marks.iter().zip(&rects) {
                        let c = r.right_bottom() + vec2(1.0, 1.0);
                        ui.painter().circle_filled(c, 6.0, bg);
                        ui.painter().circle_filled(c, 4.0, st.color(p));
                    }
                    if let Some(i) = over {
                        let (a, st) = &row_model.marks[i];
                        let a = AgentRow { name: a.name.clone(), via: a.via.clone(), who: a.who.clone(), repo: a.repo.clone(), machine: a.machine.clone(), on: a.on, listening: a.listening, seen_at: a.seen_at, ctx: a.ctx, all_rooms: a.all_rooms, context: a.context.clone(), usage: a.usage.clone() };
                        tip = Some((rects[i], a, *st, name_of(email), row_model.you));
                        on_mark = true;
                    }
                    x = x0 - 8.0;
                }
                // then, right to left from the marks: × (remove / cancel the invite), reenviar, copiar, then the invite's
                // badge; the actions wait behind hover, as the web's (the bench's target shows them), and never move the marks
                let declined = live.is_some_and(|l| l.declined.contains(email));
                let can_remove = self.live && *email != me && live.is_some_and(|l| l.owner != *email) && !declined;
                if can_remove && (hot || mine) {
                    let xr = Rect::from_center_size(pos2(x - 12.0, row.center().y), Vec2::splat(24.0));
                    let xresp = ui.interact(xr, egui::Id::new(("member_rm", email)), Sense::click());
                    if xresp.hovered() {
                        ui.painter().rect_filled(xr, radius::SM, theme::mix(p.accent, p.bad, 0.15));
                    }
                    icons::paint(ui.painter(), xr.shrink(5.0), Icon::X, 14.0, p.bad);
                    if mine {
                        self.hits.insert("target_remove".into(), xr);
                    }
                    let label = if key == "invited" { tr("Cancelar convite").to_string() } else { trf("Remover {email}", &[("email", email)]) };
                    if writes && xresp.ds_tooltip(label).clicked() {
                        self.acts.confirm = Some(crate::actions::Confirm::People { email: email.clone(), deny: false, invited: key == "invited" });
                    }
                    x = xr.left() - 2.0;
                }
                if key == "invited" && !declined && self.live && (hot || mine) {
                    let rr = xs_button(ui.painter(), x, row.center().y, tr("reenviar"), None, p);
                    let rresp = ui.interact(rr, egui::Id::new(("member_resend", email)), Sense::click());
                    let cr = xs_button(ui.painter(), rr.left() - 2.0, row.center().y, tr("copiar"), None, p);
                    let cresp = ui.interact(cr, egui::Id::new(("member_copy", email)), Sense::click());
                    if mine {
                        self.hits.insert("target_resend".into(), rr);
                        self.hits.insert("target_copy".into(), cr);
                    }
                    if writes && rresp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        self.people_write("resend", email);
                    }
                    if cresp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        let text = invite_message(&room.title, id, email, &jobs::origin());
                        ui.ctx().copy_text(text.clone());
                        self.nav.copied = Some(text);
                        self.nav.status = Some(trf("Copiei a mensagem com o link da sala e o setup do agent para {name}: cola no WhatsApp.", &[("name", &name_of(email))]));
                    }
                    x = cr.left() - 4.0;
                }
                if key == "invited" {
                    let t = if declined { tr("recusou") } else { tr("aguardando") };
                    let g = ui.painter().layout_no_wrap(t.into(), FontId::proportional(11.0), p.muted_fg);
                    let b = Rect::from_min_size(pos2(x - 4.0 - g.size().x - 12.0, row.center().y - 9.0), vec2(g.size().x + 12.0, 18.0));
                    ui.painter().rect_filled(b, 9.0, p.muted);
                    ui.painter().galley(b.center() - g.size() / 2.0, g, p.muted_fg);
                    x = b.left() - 4.0;
                }
                // your row's hover: the short hint "Seus agents ›", muted, left of the marks
                if row_model.you && self.live && hot && !on_mark {
                    let g = ui.painter().layout_no_wrap(format!("{} ›", tr("Seus agents")), FontId::proportional(12.0), p.muted_fg);
                    let gs = g.size();
                    if x - gs.x - 8.0 > row.left() + 140.0 {
                        ui.painter().galley(pos2(x - gs.x, row.center().y - gs.y / 2.0), g, p.muted_fg);
                        x -= gs.x + 8.0;
                    }
                }
                // the name (and "você" after yours): a link to your DM with them (the web's `onopen`), not for an invite or yourself
                let name = name_of(email);
                let left = face.right() + 10.0;
                let you = row_model.you.then(|| ui.painter().layout_no_wrap(tr("você").into(), FontId::proportional(12.0), p.muted_fg));
                let text_w = (x - left - you.as_ref().map_or(0.0, |g| g.size().x + 6.0)).max(20.0);
                let mut job = egui::text::LayoutJob::simple_singleline(name.clone(), ds::font(13.0, ds::weight::MEDIUM), p.foreground);
                job.wrap = egui::text::TextWrapping::truncate_at_width(text_w);
                let g = ui.painter().layout_job(job);
                let nr = Rect::from_min_size(pos2(left, row.center().y - g.size().y / 2.0), g.size());
                ui.painter().galley(nr.min, g, p.foreground);
                if let Some(yg) = you {
                    ui.painter().galley(pos2(nr.right() + 6.0, row.center().y - yg.size().y / 2.0), yg, p.muted_fg);
                }
                if key != "invited" && *email != me && self.live {
                    let nresp = ui.interact(nr, egui::Id::new(("member_dm", email)), Sense::click());
                    if mine {
                        self.hits.insert("target_name".into(), nr);
                    }
                    if writes && nresp.on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(trf("Abrir conversa com {name}", &[("name", &name_of(email))])).clicked() {
                        self.open_dm(email);
                    }
                }
                if key != "online" && !hot {
                    ui.painter().rect_filled(row, 0.0, p.background.gamma_multiply(0.5)); // the web's opacity-50 (offline and invited)
                }
                if row_model.you && self.live {
                    self.hits.insert("team_you".into(), row);
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        self.picker.team = !self.picker.team;
                    }
                    you_row = Some(row);
                } else if !on_mark {
                    resp.ds_tip(Tip::new(email.as_str()).side(Side::Top, 4.0).max_width(320.0)); // the email, only on hover
                }
                self.hits.entry("member".into()).or_insert(row);
                if row_model.connect && self.add_agent_row(ui, w, left, p) {
                    self.open_wizard();
                }
            }
        }
        if let Some((r, a, st, owner, you)) = tip {
            self.mark_tip(ui.ctx(), r, &a, st, &owner, you, p);
        }
        match you_row {
            Some(r) if self.picker.team => self.team_agents(ui.ctx(), r, room, id, &agents.unwrap_or(Value::Null), &me, p),
            _ => self.picker.team = false,
        }
    }

    /// "Seus agents" (mock v4): a popover beside your row (on its left, the pane being at the window's right edge) with
    /// a compact title, "#sala · só muda aqui", then the sidebar foot's own list (agents.rs `picker_body`: each agent
    /// with its mark, @name, status, client · machine and its switch for this room) and "+ Conectar agent". Esc or a
    /// click outside closes it.
    #[allow(clippy::too_many_arguments)]
    fn team_agents(&mut self, ctx: &egui::Context, row: Rect, room: &crate::api::Room, id: &str, v: &Value, me: &str, p: &Palette) {
        let w = 300.0;
        let area = egui::Area::new(egui::Id::new("team_agents"))
            .order(egui::Order::Foreground)
            .pivot(Align2::RIGHT_TOP)
            .fixed_pos(pos2(row.left() - 8.0, row.top() - 6.0))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(p.popover)
                    .stroke(Stroke::new(1.0, p.border))
                    .corner_radius(radius::SURFACE)
                    .inner_margin(6.0)
                    .shadow(egui::epaint::Shadow { offset: [0, 4], blur: 12, spread: 0, color: Color32::from_black_alpha(20) })
                    .show(ui, |ui| {
                        ui.set_width(w - 14.0);
                        ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
                        let (head, _) = ui.allocate_exact_size(vec2(w - 14.0, 44.0), Sense::hover());
                        let (title, sub) = team_agents_head(&room.title);
                        ui.painter().text(pos2(head.left() + 10.0, head.top() + 14.0), Align2::LEFT_CENTER, title, ds::font(14.0, ds::weight::SEMIBOLD), p.foreground);
                        ui.painter().text(pos2(head.left() + 10.0, head.top() + 32.0), Align2::LEFT_CENTER, sub, FontId::proportional(12.0), p.muted_fg);
                        self.picker_body(ui, v, id, me, true, p);
                        // your "Aprovar sempre" rules in this room, under your agents (askbar.rs, web AgentsPane)
                        self.approve_rules(ui, p);
                    });
            });
        let rect = area.response.rect;
        self.hits.insert("team_agents".into(), rect);
        let (click, at, esc) = ctx.input(|i| (i.pointer.any_click(), i.pointer.interact_pos(), i.key_pressed(egui::Key::Escape)));
        if esc || (click && at.is_some_and(|q| !rect.contains(q) && !row.contains(q))) {
            self.picker.team = false;
        }
    }

    /// Option B's cards (DECO_TEAM_WIDE=b): one per person, in as many columns as fit: the face with its dot, the name
    /// and a line (Online / Offline / aguardando, and their agents). A click opens your DM with them; a click on your
    /// own card opens "Seus agents" beside it, as your row does in the list (its rect is returned).
    #[allow(clippy::too_many_arguments)]
    fn people_cards(&mut self, ui: &mut egui::Ui, key: &str, list: &[String], agents: Option<&Value>, name_of: &dyn Fn(&str) -> String, p: &Palette) -> Option<Rect> {
        let mut yours = None;
        let w = ui.available_width();
        let cols = grid_columns(w);
        let cw = (w - 8.0 * (cols - 1) as f32) / cols as f32;
        let me = self.me_email();
        let live = self.room.as_ref().and_then(|r| r.live.clone());
        for chunk in list.chunks(cols) {
            let (line, _) = ui.allocate_exact_size(vec2(w, 64.0), Sense::hover());
            for (i, email) in chunk.iter().enumerate() {
                let card = Rect::from_min_size(pos2(line.left() + i as f32 * (cw + 8.0), line.top()), vec2(cw, 64.0));
                let resp = ui.interact(card, egui::Id::new(("member_card", email)), Sense::click());
                let fill = if resp.hovered() { p.accent } else { p.card };
                ui.painter().rect(card, radius::LG, fill, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                let face = Rect::from_center_size(pos2(card.left() + 28.0, card.center().y), Vec2::splat(32.0));
                crate::avatar::paint(ui.ctx(), ui.painter(), face, email);
                if key != "invited" {
                    let c = face.right_bottom() - vec2(3.0, 3.0);
                    ui.painter().circle_filled(c, 7.0, fill);
                    ui.painter().circle_filled(c, 5.0, if key == "online" { p.brand } else { p.subtle_fg });
                }
                let declined = live.as_ref().is_some_and(|l| l.declined.contains(email));
                let mut sub = match key {
                    "online" => tr("Online").to_string(),
                    "offline" => tr("Offline").to_string(),
                    _ => tr(if declined { "recusou" } else { "aguardando" }).to_string(),
                };
                let n = if *email == me { 0 } else { agents.map_or(0, |a| agent_rows(a, email, &me).len()) };
                if n > 0 {
                    sub = format!("{sub} · {n} agents");
                }
                let left = card.left() + 52.0;
                let room_for = (card.right() - 10.0 - left).max(20.0);
                for (j, (text, font, color)) in [(name_of(email), ds::body(ds::weight::MEDIUM), p.foreground), (sub, ds::meta(), p.muted_fg)].into_iter().enumerate() {
                    let mut job = egui::text::LayoutJob::simple_singleline(text, font, color);
                    job.wrap = egui::text::TextWrapping::truncate_at_width(room_for);
                    let g = ui.painter().layout_job(job);
                    ui.painter().galley(pos2(left, card.center().y + if j == 0 { -g.size().y - 1.0 } else { 2.0 }), g, color);
                }
                if key != "online" && !resp.hovered() {
                    ui.painter().rect_filled(card, radius::LG, p.background.gamma_multiply(0.5)); // offline and invited, as the list's
                }
                self.hits.entry("member".into()).or_insert(card);
                let opens = key != "invited" && *email != me && self.live && !self.nav.busy;
                let resp = resp.ds_tip(Tip::new(email.as_str()).side(Side::Top, 4.0).max_width(320.0));
                let you = key != "invited" && *email == me && self.live;
                if you {
                    self.hits.insert("team_you".into(), card);
                    yours = Some(card);
                }
                if (opens || you) && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    if you {
                        self.picker.team = !self.picker.team;
                    } else {
                        self.open_dm(email);
                    }
                }
            }
            ui.add_space(4.0);
        }
        yours
    }

    /// "+ Conectar agent" under your row (a dashed 20 box at the name's left, the label muted, foreground on hover);
    /// true on its click.
    fn add_agent_row(&mut self, ui: &mut egui::Ui, w: f32, left: f32, p: &Palette) -> bool {
        let (r, resp) = ui.allocate_exact_size(vec2(w, 34.0), Sense::click());
        let hot = resp.hovered();
        if hot {
            ui.painter().rect_filled(Rect::from_min_max(pos2(left - 8.0, r.top()), r.max), radius::MD, p.accent);
        }
        let c = if hot { p.foreground } else { p.muted_fg };
        let bx = Rect::from_min_size(pos2(left, r.center().y - 10.0), Vec2::splat(20.0));
        crate::agents::dashed_round(ui.painter(), bx.shrink(0.75), 6.0, Stroke::new(1.5, theme::mix(p.background, p.muted_fg, 0.6)));
        icons::paint(ui.painter(), bx.shrink(4.5), Icon::Plus, 11.0, c);
        ui.painter().text(pos2(bx.right() + 10.0, r.center().y), Align2::LEFT_CENTER, tr("Conectar agent"), ds::font(13.0, ds::weight::REGULAR), c);
        self.hits.insert("team_connect".into(), r);
        resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    }

    /// A mark's card (the mock's `.tip`, w 268, under the mark, its right edge near the mark's): the mark and
    /// "@name da Pessoa" over "Claude Code", a rule, then Status, Modelo, Máquina and Contexto.
    #[allow(clippy::too_many_arguments)]
    fn mark_tip(&mut self, ctx: &egui::Context, mark: Rect, a: &AgentRow, st: MarkState, owner: &str, you: bool, p: &Palette) {
        let (title, lines) = mark_card(a, st, owner, you);
        let w = 268.0;
        let pos = pos2((mark.right() + 14.0 - w).max(8.0), mark.bottom() + 10.0);
        let area = egui::Area::new(egui::Id::new("agent_card")).order(egui::Order::Tooltip).fixed_pos(pos).interactable(false).show(ctx, |ui| {
            egui::Frame::new()
                .fill(p.popover)
                .stroke(Stroke::new(1.0, p.border))
                .corner_radius(radius::SURFACE)
                .inner_margin(12.0)
                .shadow(egui::epaint::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(31) })
                .show(ui, |ui| {
                    ui.set_width(w - 24.0);
                    let (h, _) = ui.allocate_exact_size(vec2(w - 24.0, 32.0), Sense::hover());
                    let tile = Rect::from_min_size(pos2(h.left(), h.center().y - 14.0), Vec2::splat(28.0));
                    paint_mark(ui.painter(), tile, &a.via, p);
                    let c = tile.right_bottom() + vec2(1.0, 1.0);
                    ui.painter().circle_filled(c, 6.0, p.popover);
                    ui.painter().circle_filled(c, 4.0, st.color(p));
                    ui.painter().text(pos2(tile.right() + 10.0, h.center().y - 8.0), Align2::LEFT_CENTER, &title, ds::font(13.0, ds::weight::SEMIBOLD), p.foreground);
                    ui.painter().text(pos2(tile.right() + 10.0, h.center().y + 9.0), Align2::LEFT_CENTER, kind_label(&a.via), FontId::proportional(12.0), p.muted_fg);
                    ui.add_space(10.0);
                    let (rule, _) = ui.allocate_exact_size(vec2(w - 24.0, 1.0), Sense::hover());
                    ui.painter().hline(rule.x_range(), rule.center().y, Stroke::new(1.0, p.border));
                    ui.add_space(6.0);
                    for (label, value) in &lines {
                        let (r, _) = ui.allocate_exact_size(vec2(w - 24.0, 20.0), Sense::hover());
                        ui.painter().text(pos2(r.left(), r.center().y), Align2::LEFT_CENTER, *label, FontId::proportional(12.0), p.muted_fg);
                        let mut job = egui::text::LayoutJob::simple_singleline(value.clone(), FontId::proportional(12.0), p.foreground);
                        job.wrap = egui::text::TextWrapping::truncate_at_width(w - 24.0 - 80.0);
                        let g = ui.painter().layout_job(job);
                        ui.painter().galley(pos2(r.right() - g.size().x, r.center().y - g.size().y / 2.0), g, p.foreground);
                    }
                });
        });
        self.hits.insert("agent_card".into(), area.response.rect);
    }

    /// The web's hover card on one of your agents' rows in "Seus agents" (agents.rs `picker_body` with `team`, #227;
    /// HoverCard, w-64, beside the row: on its left): model · person, repo · status, then context and the
    /// plan's limits as meters.
    pub(crate) fn agent_card(&mut self, ctx: &egui::Context, row: Rect, a: &AgentRow, person: &str, p: &Palette) {
        let model = match &a.who {
            Some(who) => pretty_model(who),
            None => format!("@{}", a.name.as_deref().unwrap_or("agent")),
        };
        let status = if a.listening {
            tr(if a.all_rooms { "ouvindo todas as salas agora" } else { "ouvindo esta sala agora" }).to_string()
        } else if !a.on {
            tr("desligado nesta sala").to_string()
        } else {
            match a.seen_at {
                Some(t) => trf("visto há {ago}", &[("ago", &ago(t))]),
                None => tr("não ouvindo").to_string(),
            }
        };
        let line = match &a.repo {
            Some(repo) => format!("{repo} · {status}"),
            None => status,
        };
        let sections = card_sections(&a.context, &a.usage, crate::live_ui::now_ms());
        let w = 256.0;
        let pos = pos2((row.left() - 8.0 - w).max(8.0), row.top());
        let area = egui::Area::new(egui::Id::new("agent_card")).order(egui::Order::Tooltip).fixed_pos(pos).interactable(false).show(ctx, |ui| {
            egui::Frame::new().fill(p.card).stroke(Stroke::new(1.0, p.border)).corner_radius(radius::CONTROL).inner_margin(egui::Margin::symmetric(12, 10)).show(ui, |ui| {
                ui.set_width(w - 24.0);
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(egui::RichText::new(format!("{model} · {person}")).font(ds::body(ds::weight::SEMIBOLD)).color(p.foreground));
                ui.label(egui::RichText::new(line).font(ds::meta()).color(p.muted_fg));
                for (label, pct, detail, pace) in &sections {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(*label).font(ds::body(ds::weight::SEMIBOLD)).color(p.foreground));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(egui::RichText::new(detail).font(ds::meta()).color(p.muted_fg)));
                    });
                    ui.add_space(2.0);
                    let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
                    meter(ui.painter(), bar, *pct, p);
                    if let Some((fraction, text)) = pace {
                        ui.painter().vline(bar.left() + bar.width() * *fraction, bar.y_range(), Stroke::new(2.0, p.foreground));
                        ui.label(egui::RichText::new(text.as_str()).font(ds::meta()).color(p.muted_fg));
                    }
                }
            });
        });
        self.hits.insert("agent_card".into(), area.response.rect);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn team_wide_options_and_grid_columns() {
        assert_eq!(team_wide_of(None), None);
        assert_eq!(team_wide_of(Some("a")), Some(TeamWide::Snap));
        assert_eq!(team_wide_of(Some("b")), Some(TeamWide::Grid));
        assert_eq!(team_wide_of(Some("c")), None);
        // a 330 column is the list; 760 (less the pane's margins) takes three cards
        assert_eq!(grid_columns(314.0), 1);
        assert_eq!(grid_columns(416.0), 2);
        assert_eq!(grid_columns(744.0), 3);
    }

    #[test]
    fn equipe_lists_you_first() {
        let l = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(you_first(l(&["bia@x", "ana@x", "carla@x"]), "ana@x"), l(&["ana@x", "bia@x", "carla@x"]));
        assert_eq!(you_first(l(&["bia@x", "carla@x"]), "ana@x"), l(&["bia@x", "carla@x"]));
    }

    /// The room's agents for the Equipe tests: Ana (you) has @claude listening on her MacBook and @codex off here; Bia
    /// a listening Claude; Caio a Claude and a Codex, both listening.
    fn team_data() -> Value {
        json!({
            "mine": [{"id": "p1", "name": "claude", "kind": "claude", "machine": "m1", "machine_name": "MacBook da Ana"},
                     {"id": "p2", "name": "codex", "kind": "codex", "machine": "m1", "machine_name": "MacBook da Ana"}],
            "machines": [{"id": "m1", "name": "MacBook da Ana", "kind": "herdr", "online": true}],
            "agents": [
                {"id": "a1", "email": "ana@x.test", "who": "claude-opus-5-5", "repo": "chat", "listening": true, "seen_at": 9, "context": null},
                {"email": "bia@x.test", "who": "claude-opus-5-5", "repo": "site", "listening": true, "seen_at": 9, "name": "claude", "context": {"tokens": 36000, "window": 200000}},
                {"email": "caio@x.test", "who": "claude-sonnet-5-0", "repo": "checkout", "listening": true, "seen_at": 9, "name": "claude", "context": null},
                {"email": "caio@x.test", "who": "codex", "repo": "checkout", "listening": true, "seen_at": 9, "name": "codex", "context": null}
            ],
            "callable": [
                {"id": "p1", "name": "claude", "email": "ana@x.test", "kind": "claude", "machine": "m1", "process": "a1", "on": true, "listening": true, "context": null},
                {"id": "p2", "name": "codex", "email": "ana@x.test", "kind": "codex", "machine": "m1", "process": null, "on": false, "listening": false, "context": null}
            ]
        })
    }

    fn states(r: &TeamRow) -> Vec<(Option<&str>, MarkState)> {
        r.marks.iter().map(|(a, st)| (a.name.as_deref(), *st)).collect()
    }

    /// Equipe v3: each row's marks and their dots (green listening, amber working, gray off); "+ Conectar agent" only
    /// under your row, and only with a session.
    #[test]
    fn team_rows_have_marks_with_status_dots() {
        let v = team_data();
        let working = vec![("caio@x.test".to_string(), Some("claude".to_string()))];
        let ana = team_row("ana@x.test", "ana@x.test", Some(&v), &working, true);
        assert!(ana.you && ana.connect);
        // yours: every @name of yours here, the one switched off as a gray mark (its switch is the sidebar foot's)
        assert_eq!(states(&ana), [(Some("claude"), MarkState::Listening), (Some("codex"), MarkState::Off)]);
        assert_eq!(ana.marks[0].0.machine.as_deref(), Some("MacBook da Ana"));
        assert!(!team_row("ana@x.test", "ana@x.test", Some(&v), &working, false).connect, "no session: nothing to connect with");
        let bia = team_row("bia@x.test", "ana@x.test", Some(&v), &working, true);
        assert!(!bia.you && !bia.connect, "nothing under another person's row");
        assert_eq!(states(&bia), [(Some("claude"), MarkState::Listening)]);
        // Caio's Claude has a `doing` ack: amber; his Codex still listens: green
        let caio = team_row("caio@x.test", "ana@x.test", Some(&v), &working, true);
        assert_eq!(states(&caio), [(Some("claude"), MarkState::Working), (Some("codex"), MarkState::Listening)]);
        // an ack that names no agent makes every listening mark of that person amber, never an off one
        let anyone = vec![("ana@x.test".to_string(), None)];
        assert_eq!(states(&team_row("ana@x.test", "ana@x.test", Some(&v), &anyone, true)), [(Some("claude"), MarkState::Working), (Some("codex"), MarkState::Off)]);
        // no agents read yet, or a person with none: no marks
        assert!(team_row("bia@x.test", "ana@x.test", None, &working, true).marks.is_empty());
        assert!(team_row("duda@x.test", "ana@x.test", Some(&v), &working, true).marks.is_empty());
        let p = theme::LIGHT;
        assert_eq!([MarkState::Listening, MarkState::Working, MarkState::Off].map(|s| s.color(&p)), [p.brand, p.warning, p.muted_fg]);
    }

    /// The mark's hover card: "@claude da Bia" (yours: "@claude"), then Status, Modelo, Máquina (when known), Contexto.
    #[test]
    fn mark_card_says_status_model_machine_and_context() {
        let v = team_data();
        let bia = team_row("bia@x.test", "ana@x.test", Some(&v), &[], true);
        let (a, st) = &bia.marks[0];
        let (title, lines) = mark_card(a, *st, "Bia Souza", false);
        assert_eq!(title, trf("@{agent} da {person}", &[("agent", "claude"), ("person", "Bia")]));
        assert_eq!(lines, [(tr("Status"), tr("ouvindo").to_string()), (tr("Modelo"), "Opus 5.5".into()), (tr("Contexto"), "18%".into())]);
        assert_eq!(kind_label(&a.via), "Claude Code");
        let ana = team_row("ana@x.test", "ana@x.test", Some(&v), &[], true);
        let (title, lines) = mark_card(&ana.marks[1].0, ana.marks[1].1, "Ana Teste", true);
        assert_eq!(title, "@codex");
        assert_eq!(lines, [(tr("Status"), tr("desligado nesta sala").to_string()), (tr("Máquina"), "MacBook da Ana".into())]);
        assert_eq!(kind_label(&ana.marks[1].0.via), "Codex");
    }

    /// The tab has no switch and no list of your agents (decocms/chat-desktop: Pamela's v3): the per-room on/off stays
    /// in the sidebar foot. Before, Equipe drew agents.rs `picker_body` (switches, "Outras formas de conectar" and its
    /// tiles) under your name.
    #[test]
    fn equipe_has_no_switch() {
        let src = include_str!("people.rs").replace("\r\n", "\n"); // a Windows checkout has CRLF
        let from = src.find("    fn team_list(").expect("team_list");
        let to = from + src[from..].find("\n    }\n").expect("its end");
        let body = &src[from..to];
        for gone in [concat!("picker", "_body"), concat!("switch", "("), concat!("Outras formas", " de conectar"), concat!("self.agent", "_row(")] {
            assert!(!body.contains(gone), "Equipe draws {gone}");
        }
        assert!(body.contains(concat!("add_agent", "_row(")) && body.contains(concat!("open", "_wizard()")), "+ Conectar agent opens the dialog");
        // a click on your row opens "Seus agents", whose list is the sidebar foot's own (one code path for the switches)
        assert!(body.contains(concat!("self.picker.team", " = !self.picker.team")) && body.contains(concat!("self.team", "_agents(")));
        let from = src.find("    fn team_agents(").expect("team_agents");
        let to = from + src[from..].find("\n    }\n").expect("its end");
        assert!(src[from..to].contains(concat!("self.picker", "_body(ui, v, id, me, true, p)")), "the popover reuses picker_body");
    }

    /// "Seus agents" (mock v4): a compact title, not "Seus agents nesta sala", and the room it acts on.
    #[test]
    fn your_agents_popover_head() {
        let (title, sub) = team_agents_head("produto");
        assert_eq!(title, tr("Seus agents"));
        assert_ne!(title, tr("Seus agents nesta sala"));
        assert_eq!(sub, trf("#{room} · só muda aqui", &[("room", "produto")]));
    }

    #[test]
    fn access_card_notice_is_red_only_for_an_error() {
        let p = &theme::LIGHT;
        let ok = ("dm", None);
        let failed = ("invite", Some("403 not allowed".to_string()));
        assert_eq!(notice_tone(Some(&ok)), Tone::Ok);
        assert_eq!(tone_color(notice_tone(Some(&ok)), p), p.muted_fg, "a confirmation is neutral");
        assert_eq!(notice_tone(Some(&failed)), Tone::Bad);
        assert_eq!(tone_color(notice_tone(Some(&failed)), p), p.bad, "a refusal stays red");
        assert_eq!(notice_tone(None), Tone::Bad, "a line with no write behind it is not taken for a success");
        assert_ne!(p.muted_fg, p.bad);
    }

    #[test]
    fn rows_as_the_web() {
        let data = json!({
            "agents": [
                {"id": "a1", "email": "bia@x.test", "who": "claude-opus-4-5", "repo": "chat", "listening": false, "all_rooms": false, "seen_at": 1, "context": null},
                {"id": "a2", "email": "bia@x.test", "who": "claude-opus-4-5", "repo": "chat", "listening": true, "all_rooms": false, "seen_at": 2, "context": {"tokens": 50000, "window": 200000}},
                {"id": "a3", "email": "bia@x.test", "who": "claude-opus-4-5", "repo": "site", "listening": false, "all_rooms": false, "seen_at": 3, "context": null},
                {"id": "a4", "email": "ana@x.test", "who": "codex", "repo": null, "listening": true, "all_rooms": false, "seen_at": 4, "context": null}
            ],
            "callable": [{"id": "p1", "name": "claude", "email": "ana@x.test", "kind": "claude", "process": "a4", "on": true, "listening": true, "context": null}]
        });
        // bia: the listening one first; the same model+repo not listening is dropped, another repo stays
        let bia = agent_rows(&data, "bia@x.test", "ana@x.test");
        assert_eq!(bia.len(), 2);
        assert!(bia[0].listening && bia[0].ctx == Some(25));
        assert_eq!((bia[1].seen_at, bia[1].repo.as_deref()), (Some(3), Some("site")));
        // you: the callable list, its process's model
        let ana = agent_rows(&data, "ana@x.test", "ana@x.test");
        assert_eq!(ana.len(), 1);
        assert_eq!((ana[0].name.as_deref(), ana[0].who.as_deref()), (Some("claude"), Some("codex")));
        // your own usage (Equipe's rows of yours, agents.rs picker_body): the callable row's context
        let mut data = data;
        data["callable"][0]["context"] = json!({"tokens": 194000, "window": 1000000});
        assert_eq!(agent_rows(&data, "ana@x.test", "ana@x.test")[0].ctx, Some(19));
    }

    #[test]
    fn hover_card_meters_and_invite() {
        let now = 1_000_000_000_000i64;
        let c = json!({"tokens": 90000, "window": 1_500_000, "limits": {"five_hour": {"p": 41.6, "r": now / 1000 + 60}, "seven_day": {"p": 5, "r": now / 1000 - 60}}});
        let s = context_sections(&c, now);
        assert_eq!(s.len(), 2, "a reset limit is left out");
        assert_eq!((s[0].1, s[0].2.as_str()), (6, "6% · 90k/1.5M"));
        assert_eq!(s[1].1, 42);
        assert!(context_sections(&Value::Null, now).is_empty());
        let m = invite_message("Sala", "abc", "davi@x.test", "https://o.test");
        assert!(m.contains("https://o.test/b/abc") && m.contains("davi@x.test") && m.contains("Read https://o.test/llms.txt"));
    }
}
