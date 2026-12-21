//! The right pane's Equipe (Team: people and their agents, you first), as the web's member list
//! (web/features/people/PeoplePanel.svelte with `members`) in Pamela's v3 (Dec 2026): a card with "Convidar pessoas"
//! (→ an email field) and "Aberta pra @<domain>" (a switch: `POST /api/books/<id>/org {open}` as the person, read with
//! `GET` of the same route, which also says the domain), then Online — N / Offline — N (dimmed) / Convidados — N, one
//! row per person: face with a presence dot, the name ("você" after yours) and, on the right, one chip of their agents
//! (`GET /api/books/<id>/agents`, refetched on `/realtime` `agents`; Pamela's design "B", decocms/chat#1374): the most
//! active agent's mark with its status dot (green listening, amber working: an ack `doing`, gray off) and "+N". The
//! email shows on the row's hover; the chip's hover opens "Agents de <Nome> · N" (`agents_card`: the lead with "Uso",
//! pace and context, the others compact; plan usage only on yours). After the chip, the row's hover shows a direct
//! remove icon (user-minus, "Remover da sala") in a slot every row keeps. Under your row only "+ Conectar agent" (the
//! dialog, agents.rs `open_wizard`): no switch in the list. A click on your row (its hover says "Seus agents ›") opens
//! "Seus agents" beside it (mock v4): the sidebar foot's own list with each agent's switch for this room
//! (agents.rs `picker_body`, one code path) and "+ Conectar agent".
//! Presence, invites and both reads are live only; without a person session it is the member list.
//! Row actions as the web's (people/PeoplePanel.svelte, api.ts), as the person over HTTP: a name opens your DM with
//! them (`POST /api/friends`, `open_dm`, also behind a message author's photo and name); on hover, an invite's "copiar" (the invite message to the clipboard) and "reenviar"
//! (`POST /members` again), the user-minus icon removes someone and × cancels an invite (`DELETE /api/books/<id>/members/<email>`, after the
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

/// Equipe at a wide column (Rafael, Dec 2026), behind `DECO_TEAM_WIDE`: `b` draws the people as a grid of cards when
/// the column is wide. Unset: the list. The column has one width for every pane (web #1455, Gimenes msg 3035): the old
/// option A, which narrowed it for Equipe, and the 330 limit are gone. For scripted runs only (the screenshots), as
/// AGENTS.md has every `DECO_*` but the tray's escape hatch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TeamWide {
    Grid,
}

pub fn team_wide() -> Option<TeamWide> {
    (std::env::var("DECO_TEAM_WIDE").ok().as_deref() == Some("b")).then_some(TeamWide::Grid)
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

/// One agent of a person (web room-sidebar/model.ts PresenceRow): one of their agents in Equipe (their chip, their card).
#[derive(Clone, Debug, PartialEq)]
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
    /// Its plan usage as its runner last reported it (shared/subscriptionUsage.ts UsageEntry: {five_hour, seven_day:
    /// {pct, resets_at}, at, plan, account: {email, plan, org}}), or null. Only your own agents say it (the room's
    /// `mine`), so only they show "Uso" in Equipe's card (web agentLive `usage`).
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
        // web agentLive: your persona by its id, else by its @name
        let usage = |r: &Value| {
            let persona = personas.iter().find(|p| p["id"].is_string() && p["id"] == r["id"]).or_else(|| personas.iter().find(|p| p["name"].is_string() && p["name"] == r["name"]));
            persona.map_or(Value::Null, |p| p["usage"].clone())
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
                        usage: usage(r),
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
    /// The lead first (`by_activity`): the chip shows it, and "+N" for the rest.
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
    TeamRow { email: email.into(), you: email == me, marks: by_activity(marks.collect()), connect: email == me && live }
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

/// An agent's tile with its status dot (web TeamMarkTile): 20 in a chip, 28 in the card; the dot rings in `ring`
/// (the surface under it). An agent that is off is faded.
fn paint_tile(painter: &egui::Painter, r: Rect, via: &str, st: MarkState, ring: Color32, p: &Palette) {
    paint_mark(painter, r, via, p);
    if st == MarkState::Off {
        painter.rect_filled(r, if r.width() > 24.0 { 8.0 } else { 6.0 }, ring.gamma_multiply(0.3));
    }
    let c = r.right_bottom() + vec2(1.0, 1.0);
    painter.circle_filled(c, 6.0, ring);
    painter.circle_filled(c, 4.0, st.color(p));
}

/// A row's head in "Agents de …": the 28 tile, the @name over "client · machine", and the status at the right (a dot
/// and its word: "trabalhando" in amber's dot when it works).
fn card_head(ui: &mut egui::Ui, w: f32, a: &AgentRow, st: MarkState, ring: Color32, p: &Palette) {
    let (r, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
    let tile = Rect::from_min_size(r.min, Vec2::splat(28.0));
    paint_tile(ui.painter(), tile, &a.via, st, ring, p);
    let status = ui.painter().layout_no_wrap(mark_status(a, st).into(), crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), p.foreground);
    let sx = r.right() - status.size().x;
    ui.painter().circle_filled(pos2(sx - 7.0, r.top() + 9.0), 3.0, st.color(p));
    ui.painter().galley(pos2(sx, r.top() + 9.0 - status.size().y / 2.0), status, p.foreground);
    let text_w = (sx - 16.0 - (tile.right() + 10.0)).max(20.0);
    for (i, (text, font, color)) in [(mark_name(a), ds::font(crate::ds::text::SM.size, ds::weight::MEDIUM), p.foreground), (mark_where(a), crate::ds::font(crate::ds::text::XS2.size, crate::ds::weight::REGULAR), p.muted_fg)].into_iter().enumerate() {
        let mut job = egui::text::LayoutJob::simple_singleline(text, font, color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(if i == 0 { text_w } else { w - 38.0 });
        let g = ui.painter().layout_job(job);
        ui.painter().galley(pos2(tile.right() + 10.0, if i == 0 { r.top() } else { r.top() + 17.0 }), g, color);
    }
}

/// A "Uso" bar (web AgentUsage): the percent used in brand, on `track`, with the pace tick (how much of the window
/// had passed: 2 × 6, foreground) when there is one.
fn usage_bar(painter: &egui::Painter, bar: Rect, m: &UsageMeter, track: Color32, stale: bool, p: &Palette) {
    let fade = |c: Color32| if stale { c.gamma_multiply(0.6) } else { c };
    let r = bar.height() / 2.0;
    painter.rect_filled(bar, r, fade(track));
    painter.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * m.pct as f32 / 100.0, bar.height())), r, fade(p.brand));
    if let Some(pace) = &m.pace {
        let x = bar.left() + bar.width() * (pace.pace as f32 / 100.0).clamp(0.0, 1.0);
        painter.rect_filled(Rect::from_min_size(pos2(x - 1.0, bar.center().y - 3.0), vec2(2.0, 6.0)), 1.0, fade(p.foreground));
    }
}

/// "Seus agents"' head (seus-agents mock, Dec 2026): the compact title and "#sala · " the summary of your agents here
/// (agents.rs `head_summary`: "1 ouvindo · 1 precisa de você").
pub fn team_agents_head(room_title: &str, summary: &str) -> (&'static str, String) {
    (tr("Seus agents"), format!("#{room_title} · {summary}"))
}

/// A person's agents for their chip and card (web teamMarks.ts byActivity): the most active first (working, then
/// listening, then off), else in the room's order. The first is the lead: its mark and its dot are the chip's.
pub fn by_activity(mut marks: Vec<(AgentRow, MarkState)>) -> Vec<(AgentRow, MarkState)> {
    let rank = |s: MarkState| match s {
        MarkState::Working => 0,
        MarkState::Listening => 1,
        MarkState::Off => 2,
    };
    marks.sort_by_key(|(_, st)| rank(*st)); // stable: the room's order within a state
    marks
}

/// An agent's name in Equipe's card: "@claude", or its client when its process said no @name.
pub fn mark_name(a: &AgentRow) -> String {
    a.name.as_ref().map_or_else(|| kind_label(&a.via).to_string(), |n| format!("@{n}"))
}

/// The line under its name (web TeamAgentsCard `where`): "Claude Code · MacBook da Ana".
pub fn mark_where(a: &AgentRow) -> String {
    std::iter::once(kind_label(&a.via).to_string()).chain(a.machine.clone()).collect::<Vec<_>>().join(" · ")
}

/// Its status beside it (web teamMarks.ts markStatus): working, listening, off (its switch here) or offline (on, but
/// not listening). Working is the amber dot and this word: there is no "Fazendo agora" (Pamela, mock "B" v3).
pub fn mark_status(a: &AgentRow, st: MarkState) -> &'static str {
    match st {
        MarkState::Working => tr("trabalhando"),
        MarkState::Listening => tr("ouvindo"),
        MarkState::Off if !a.on => tr("desligado"),
        MarkState::Off => tr("offline"),
    }
}

/// "visto agora" / "visto há 3 h" (web profile copy `agentSeen`), from its process's last sign of life.
fn seen(a: &AgentRow) -> Option<String> {
    let t = a.seen_at?;
    let when = ago(t);
    Some(if when == "agora" { tr("visto agora").to_string() } else { trf("visto há {ago}", &[("ago", &when)]) })
}

/// The lead's account line (web TeamAgentsCard `plan`, agentLive.ts usageAccount): the plan's email, its plan
/// (capitalized; Codex's `plan_type` when the account has none) and the model, the ones known.
pub fn account_line(a: &AgentRow) -> Option<String> {
    let acc = &a.usage["account"];
    let plan = s(&acc["plan"]).or_else(|| s(&a.usage["plan"])).map(|p| {
        let mut c = p.chars();
        c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
    });
    let model = a.who.as_deref().map(|w| pretty_model(w).trim_start_matches("Claude ").to_string());
    let parts: Vec<String> = [s(&acc["email"]), plan, model].into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// The lead's foot: its machine · visto (web TeamAgentsCard `foot`).
pub fn foot_line(a: &AgentRow) -> Option<String> {
    let parts: Vec<String> = [a.machine.clone(), seen(a)].into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// A compact row without usage: "Sem uso informado" (only your own agents, which could report it) · visto.
pub fn fallback_line(a: &AgentRow, mine: bool) -> Option<String> {
    let parts: Vec<String> = [mine.then(|| tr("Sem uso informado").to_string()), seen(a)].into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// The card's head (web teamAgentsOf "Agents de {person}"): the text before and after the person's name, which the
/// card draws in the foreground between them.
pub fn agents_of() -> (String, String) {
    let t = tr("Agents de {person}");
    let (before, after) = t.split_once("{person}").unwrap_or((t, ""));
    (before.to_string(), after.to_string())
}

/// What a plan window's pace says (web planPace.ts PlanPace): `pace` is the share of the window that had passed when
/// the usage was read (0–100), then `left` percent over at the reset, on pace, or `out` of plan at about that time.
#[derive(Clone, Debug, PartialEq)]
pub enum PaceState {
    Left(i64),
    On,
    Out(i64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlanPace {
    pub pace: f64,
    pub state: PaceState,
}

const HOUR_MS: i64 = 3_600_000;
/// Usage older than this reads as stale: dimmed, and no projection (planPace.ts USAGE_STALE).
const USAGE_STALE: i64 = HOUR_MS;

/// web planPace: the pace and projection of one window (`five_hour` or `seven_day`), read at `at` (ms). None = no
/// projection: the window just started, the reading is old (or ahead), the window reset after it, the reset is
/// unknown, or the plan is already used up.
pub fn plan_pace(key: &str, pct: f64, resets_at: i64, at: i64, now: i64) -> Option<PlanPace> {
    let (length, first, step) = if key == "five_hour" { (5 * HOUR_MS, HOUR_MS, HOUR_MS / 6) } else { (7 * 24 * HOUR_MS, 24 * HOUR_MS, HOUR_MS) };
    let reset = resets_at * 1000;
    let passed = at - (reset - length);
    if resets_at == 0 || reset <= now || passed < first || passed >= length || (now - at).abs() > USAGE_STALE || pct >= 100.0 {
        return None;
    }
    let pace = passed as f64 / length as f64 * 100.0;
    let end = pct / pace * 100.0;
    let state = if end > 105.0 {
        let out = (reset - length) as f64 + passed as f64 * 100.0 / pct;
        if out <= now as f64 {
            return None;
        }
        let near = ((out / step as f64).round() as i64) * step;
        PaceState::Out(if near > now { near } else { near + step })
    } else if end >= 95.0 {
        PaceState::On
    } else {
        let by = if pace < 50.0 { 5.0 } else { 1.0 };
        PaceState::Left((((100.0 - end) / by).round() * by) as i64)
    };
    Some(PlanPace { pace, state })
}

/// One bar of "Uso" (web agents/model.ts UsageMeter): 5h or Semana, its percent, its reset ("17:00", "sex 17:00")
/// and its pace.
#[derive(Clone, Debug, PartialEq)]
pub struct UsageMeter {
    pub key: &'static str,
    pub pct: u8,
    pub resets: String,
    pub pace: Option<PlanPace>,
}

/// web usageMeters: the windows not yet reset, and whether the reading is stale (over an hour old). None = nothing
/// to show (no usage: another person's agent, or yours before its runner reported).
pub fn usage_meters(usage: &Value, now: i64) -> Option<(Vec<UsageMeter>, bool)> {
    let at = usage["at"].as_f64()? as i64;
    let keys = ["five_hour", "seven_day"];
    // a window that had already reset at `at` says those numbers are older than they look: no projection for any
    let old = keys.iter().any(|k| usage[*k]["resets_at"].as_f64().is_some_and(|r| r > 0.0 && (r * 1000.0) as i64 <= at));
    let meters: Vec<UsageMeter> = keys
        .iter()
        .filter_map(|&key| {
            let w = &usage[key];
            let pct = w["pct"].as_f64()?.clamp(0.0, 100.0);
            let resets_at = w["resets_at"].as_f64().filter(|r| *r > 0.0).map_or(0, |r| r as i64);
            if resets_at != 0 && resets_at * 1000 < now {
                return None;
            }
            let resets = chrono::DateTime::from_timestamp(resets_at, 0).filter(|_| resets_at != 0).map(|t| t.with_timezone(&chrono::Local)).map_or_else(String::new, |t| {
                if key == "five_hour" { t.format("%H:%M").to_string() } else { format!("{} {}", weekday(t.format("%u").to_string().parse().unwrap_or(1)), t.format("%H:%M")) }
            });
            let pace = if old { None } else { plan_pace(key, pct, resets_at, at, now) };
            Some(UsageMeter { key, pct: pct.round() as u8, resets, pace })
        })
        .collect();
    (!meters.is_empty()).then_some((meters, now - at > USAGE_STALE))
}

/// web planPace.ts outWhen: "às 16h", "quinta às 15h" (the 5 hours: only the time).
fn out_when(key: &str, out: i64) -> String {
    let Some(t) = chrono::DateTime::from_timestamp_millis(out).map(|t| t.with_timezone(&chrono::Local)) else { return String::new() };
    let (h, m) = (t.format("%H").to_string().parse::<u32>().unwrap_or(0), t.format("%M").to_string().parse::<u32>().unwrap_or(0));
    let en = crate::i18n::english();
    let time = if en {
        let (n, ap) = match h {
            0 => (12, "AM"),
            1..12 => (h, "AM"),
            12 => (12, "PM"),
            _ => (h - 12, "PM"),
        };
        if m > 0 { format!("at {n}:{m:02} {ap}") } else { format!("at {n} {ap}") }
    } else {
        format!("{} {h}h{}", if h < 2 { "à" } else { "às" }, if m > 0 { format!("{m:02}") } else { String::new() })
    };
    if key == "five_hour" { time } else { format!("{} {time}", crate::smart_inbox::weekday(out, en)) }
}

/// The projection's sentence under a bar (web AgentUsage paceText).
pub fn pace_sentence(key: &str, pace: &PlanPace) -> String {
    match pace.state {
        PaceState::Left(n) => trf("No ritmo atual, sobra cerca de {left}%", &[("left", &n.to_string())]),
        PaceState::On => tr("No ritmo").to_string(),
        PaceState::Out(at) => trf("No ritmo atual, acaba {when}", &[("when", &out_when(key, at))]),
    }
}

/// A meter's label: "5h" or "Semana".
pub fn meter_label(key: &str) -> &'static str {
    if key == "five_hour" { tr("5h") } else { tr("Semana") }
}

/// The web's Switch (studio/Switch.svelte): 32 × 18, the thumb 14.
pub(crate) fn switch(painter: &egui::Painter, r: Rect, on: bool, enabled: bool, p: &Palette) {
    let fade = |c: Color32| if enabled { c } else { theme::mix(p.background, c, 0.5) };
    let track = if on { p.primary } else { theme::mix(p.background, p.foreground, 0.15) };
    painter.rect_filled(r, radius::FULL, fade(track));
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
    /// Called every frame (the sidebar's foot, People): a read goes only when its room changed, after a debounced
    /// `agents` notice, or after an own agent write (`agents_for` cleared); one agents read at a time.
    pub(crate) fn people_reads(&mut self, room: &str) {
        let now = std::time::Instant::now();
        if self.nav.agents_reads.take_due(now) {
            self.nav.agents_for = None;
        }
        if !self.live || self.nav.read_after.is_some_and(|t| now < t) {
            return;
        }
        for (kind, asked) in [("org", self.nav.org_for.clone()), ("agents", self.nav.agents_for.clone())] {
            if asked.as_deref() == Some(room) || (kind == "agents" && self.nav.agents_reads.flight) {
                continue;
            }
            if kind == "agents" {
                self.nav.agents_reads.flight = true;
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
                crate::ds::name(&deny_resp, tr("Recusar"));
                if deny_resp.hovered() {
                    ui.painter().rect_filled(deny, radius::SM, p.muted);
                }
                icons::paint(ui.painter(), deny.shrink(5.0), Icon::X, 14.0, p.muted_fg);
                let ok = xs_button(ui.painter(), deny.left() - 4.0, row.center().y, tr("liberar"), Some(p.muted), p);
                let ok_resp = ui.interact(ok, egui::Id::new(("req_ok", &email)), Sense::click());
                crate::ds::name(&ok_resp, tr("liberar"));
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
        ui.painter().rect(card, radius::XL, p.card, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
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
        let mut tip: Option<(Rect, Vec<(AgentRow, MarkState)>, String, bool, String)> = None;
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
                // right to left (Pamela, mock "B" v3): the remove slot, then the agents' chip. The slot keeps its place
                // on every person's row, so nothing moves under the pointer; its button shows on the row's hover
                // (the bench's target shows it), never on your own row. An invite keeps its × "Cancelar convite".
                let mut x = row.right() - 4.0;
                let declined = live.is_some_and(|l| l.declined.contains(email));
                let can_remove = self.live && *email != me && live.is_some_and(|l| l.owner != *email) && !declined;
                if key != "invited" {
                    let slot = Rect::from_center_size(pos2(x - 12.0, row.center().y), Vec2::splat(24.0));
                    if can_remove && (hot || mine) {
                        let xresp = ui.interact(slot, egui::Id::new(("member_rm", email)), Sense::click());
                        crate::ds::name(&xresp, tr("Remover da sala"));
                        if xresp.hovered() {
                            ui.painter().rect_filled(slot, radius::SM, theme::mix(p.accent, p.bad, 0.15));
                        }
                        icons::paint(ui.painter(), slot.shrink(5.0), Icon::UserMinus, 14.0, if xresp.hovered() { p.bad } else { p.muted_fg });
                        self.hits.insert(format!("team_remove_{email}"), slot);
                        if mine {
                            self.hits.insert("target_remove".into(), slot);
                        }
                        let xresp = xresp.on_hover_cursor(egui::CursorIcon::PointingHand).ds_tip(Tip::new(tr("Remover da sala")).side(Side::Bottom, 4.0));
                        if writes && xresp.clicked() {
                            self.acts.confirm = Some(crate::actions::Confirm::People { email: email.clone(), deny: false, invited: false });
                        }
                    }
                    x = slot.left() - 4.0;
                }
                // the chip (web AgentMarks): the lead agent's mark (20, its status dot) and a muted "+N" when there are
                // more, bordered then (and on hover); its hover opens "Agents de <Nome> · N" beside it
                let mut on_mark = false;
                if let Some((lead, st)) = row_model.marks.first() {
                    let more = row_model.marks.len() - 1;
                    let plus = (more > 0).then(|| crate::ds::tabular(ui.painter(), format!("+{more}"), crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), p.muted_fg));
                    let cw = 4.0 + 20.0 + plus.as_ref().map_or(4.0, |g| 4.0 + g.size().x + 6.0);
                    let chip = Rect::from_min_size(pos2(x - cw, row.center().y - 14.0), vec2(cw, 28.0));
                    let over = ui.rect_contains_pointer(chip);
                    let held = ui.ctx().data(|d| d.get_temp::<String>(egui::Id::new("team_card_of"))).as_deref() == Some(email.as_str())
                        && ui.ctx().data(|d| d.get_temp::<Rect>(egui::Id::new("team_card_rect"))).is_some_and(|r| ui.ctx().pointer_hover_pos().is_some_and(|q| r.contains(q)));
                    if more > 0 || over || held {
                        ui.painter().rect_stroke(chip, radius::SM, Stroke::new(1.0, if over || held { theme::mix(p.border, p.foreground, 0.25) } else { p.border }), egui::StrokeKind::Inside);
                    }
                    let tile = Rect::from_min_size(pos2(chip.left() + 4.0, chip.center().y - 10.0), Vec2::splat(20.0));
                    paint_tile(ui.painter(), tile, &lead.via, *st, bg, p);
                    if let Some(g) = plus {
                        ui.painter().galley(pos2(tile.right() + 4.0, chip.center().y - g.size().y / 2.0), g, p.muted_fg);
                    }
                    self.hits.insert(format!("team_chip_{email}"), chip);
                    self.hits.insert(format!("team_mark_{email}_0"), chip);
                    self.hits.entry("agent_presence".into()).or_insert(chip);
                    if over || held {
                        tip = Some((chip, row_model.marks.clone(), name_of(email), row_model.you, email.clone()));
                        on_mark = true;
                    }
                    x = chip.left() - 8.0;
                }
                // an invite: × cancels it, at the row's right
                if key == "invited" && can_remove && (hot || mine) {
                    let xr = Rect::from_center_size(pos2(x - 12.0, row.center().y), Vec2::splat(24.0));
                    let xresp = ui.interact(xr, egui::Id::new(("member_rm", email)), Sense::click());
                    if xresp.hovered() {
                        ui.painter().rect_filled(xr, radius::SM, theme::mix(p.accent, p.bad, 0.15));
                    }
                    icons::paint(ui.painter(), xr.shrink(5.0), Icon::X, 14.0, p.bad);
                    if mine {
                        self.hits.insert("target_remove".into(), xr);
                    }
                    if writes && xresp.ds_tooltip(tr("Cancelar convite")).clicked() {
                        self.acts.confirm = Some(crate::actions::Confirm::People { email: email.clone(), deny: false, invited: true });
                    }
                    x = xr.left() - 2.0;
                }
                if key == "invited" && !declined && self.live && (hot || mine) {
                    let rr = xs_button(ui.painter(), x, row.center().y, tr("reenviar"), None, p);
                    let rresp = ui.interact(rr, egui::Id::new(("member_resend", email)), Sense::click());
                    crate::ds::name(&rresp, tr("reenviar"));
                    let cr = xs_button(ui.painter(), rr.left() - 2.0, row.center().y, tr("copiar"), None, p);
                    let cresp = ui.interact(cr, egui::Id::new(("member_copy", email)), Sense::click());
                    crate::ds::name(&cresp, tr("copiar"));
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
                    let g = ui.painter().layout_no_wrap(t.into(), crate::ds::font(crate::ds::text::XS2.size, crate::ds::weight::REGULAR), p.muted_fg);
                    let b = Rect::from_min_size(pos2(x - 4.0 - g.size().x - 12.0, row.center().y - 9.0), vec2(g.size().x + 12.0, 18.0));
                    ui.painter().rect_filled(b, radius::FULL, p.muted);
                    ui.painter().galley(b.center() - g.size() / 2.0, g, p.muted_fg);
                    x = b.left() - 4.0;
                }
                // your row's hover: the short hint "Seus agents ›", muted, left of the marks
                if row_model.you && self.live && hot && !on_mark {
                    let g = ui.painter().layout_no_wrap(format!("{} ›", tr("Seus agents")), crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), p.muted_fg);
                    let gs = g.size();
                    if x - gs.x - 8.0 > row.left() + 140.0 {
                        ui.painter().galley(pos2(x - gs.x, row.center().y - gs.y / 2.0), g, p.muted_fg);
                        x -= gs.x + 8.0;
                    }
                }
                // the name (and "você" after yours): a link to your DM with them (the web's `onopen`), not for an invite or yourself
                let name = name_of(email);
                let left = face.right() + 10.0;
                let you = row_model.you.then(|| ui.painter().layout_no_wrap(tr("você").into(), crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), p.muted_fg));
                let text_w = (x - left - you.as_ref().map_or(0.0, |g| g.size().x + 6.0)).max(20.0);
                let mut job = egui::text::LayoutJob::simple_singleline(name.clone(), ds::font(crate::ds::text::SM.size, ds::weight::MEDIUM), p.foreground);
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
        match tip {
            Some((chip, marks, person, you, email)) => self.agents_card(ui.ctx(), chip, &marks, &person, you, &email, p),
            None => ui.ctx().data_mut(|d| d.remove::<String>(egui::Id::new("team_card_of"))),
        }
        match you_row {
            Some(r) if self.picker.team => self.team_agents(ui.ctx(), r, room, id, &agents.unwrap_or(Value::Null), &me, p),
            _ => self.picker.team = false,
        }
    }

    /// "Seus agents" (mock v4): a popover beside your row (on its left, the pane being at the window's right edge) with
    /// a compact title, "#sala · " the summary of your agents, then the sidebar foot's own list (agents.rs `picker_body`: each agent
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
                // a popover: shadow-md (web PopoverContent)
                crate::ds::elevation::framed(
                    ui,
                    egui::Frame::new().fill(p.popover).stroke(Stroke::new(1.0, p.border)).corner_radius(radius::SURFACE).inner_margin(6.0),
                    radius::SURFACE,
                    &crate::ds::elevation::SHADOW_MD,
                    |ui| {
                        ui.set_width(w - 14.0);
                        ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
                        let (head, _) = ui.allocate_exact_size(vec2(w - 14.0, 44.0), Sense::hover());
                        let (title, sub) = team_agents_head(&room.title, &crate::agents::head_summary(v, me));
                        ui.painter().text(pos2(head.left() + 10.0, head.top() + 14.0), Align2::LEFT_CENTER, title, ds::font(crate::ds::text::SM.size, ds::weight::SEMIBOLD), p.foreground);
                        ui.painter().text(pos2(head.left() + 10.0, head.top() + 32.0), Align2::LEFT_CENTER, sub, crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), p.muted_fg);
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
        ui.painter().text(pos2(bx.right() + 10.0, r.center().y), Align2::LEFT_CENTER, tr("Conectar agent"), ds::font(crate::ds::text::SM.size, ds::weight::REGULAR), c);
        self.hits.insert("team_connect".into(), r);
        resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    }

    /// "Agents de <Nome> · N" (web TeamAgentsCard, Pamela's mock "B" v3), beside the chip (on its left, w 320): the lead
    /// (the most active) expanded on a muted block: its head, account · plan · model, "Uso" (5h and Semana with the
    /// pace tick and the projection), Contexto, machine · visto. The others compact: their head and one line of 5h and
    /// Semana bars, or "Sem uso informado · visto…". Plan usage only shows for your own agents (only they report it).
    /// No "Fazendo agora": working is the amber dot and "trabalhando". It stays open while the pointer is on it.
    #[allow(clippy::too_many_arguments)]
    fn agents_card(&mut self, ctx: &egui::Context, chip: Rect, marks: &[(AgentRow, MarkState)], person: &str, mine: bool, email: &str, p: &Palette) {
        let w = 320.0;
        let now = crate::live_ui::now_ms();
        let inner = w - 16.0;
        let screen = ctx.content_rect();
        let area = egui::Area::new(egui::Id::new("team_agents_card"))
            .order(egui::Order::Tooltip)
            .pivot(Align2::RIGHT_TOP)
            .fixed_pos(pos2(chip.left() - 6.0, (chip.top() - 8.0).max(screen.top() + 8.0)))
            .constrain(true)
            .interactable(false)
            .show(ctx, |ui| {
                // a popover: shadow-md (web PopoverContent)
                crate::ds::elevation::framed(
                    ui,
                    egui::Frame::new().fill(p.popover).stroke(Stroke::new(1.0, p.border)).corner_radius(radius::SURFACE).inner_margin(8.0),
                    radius::SURFACE,
                    &crate::ds::elevation::SHADOW_MD,
                    |ui| {
                        ui.set_width(inner);
                        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                        // the head: "Agents de " muted, the person in foreground, the count at the right
                        let (h, _) = ui.allocate_exact_size(vec2(inner, 26.0), Sense::hover());
                        let (before, after) = agents_of();
                        let mut job = egui::text::LayoutJob::default();
                        let f = crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::REGULAR);
                        job.append(&before, 0.0, egui::TextFormat::simple(f.clone(), p.muted_fg));
                        job.append(person, 0.0, egui::TextFormat::simple(ds::font(crate::ds::text::SM.size, ds::weight::MEDIUM), p.foreground));
                        job.append(&after, 0.0, egui::TextFormat::simple(f.clone(), p.muted_fg));
                        job.wrap = egui::text::TextWrapping::truncate_at_width(inner - 40.0);
                        let g = ui.painter().layout_job(job);
                        ui.painter().galley(pos2(h.left() + 4.0, h.center().y - g.size().y / 2.0 - 2.0), g, p.foreground);
                        ui.painter().text(pos2(h.right() - 4.0, h.center().y - 2.0), Align2::RIGHT_CENTER, marks.len().to_string(), f, p.muted_fg);
                        let Some((lead, st)) = marks.first() else { return };
                        // the lead, expanded, on a muted block
                        egui::Frame::new().fill(p.muted).corner_radius(radius::MD).inner_margin(10.0).show(ui, |ui| {
                            let iw = inner - 20.0;
                            ui.set_width(iw);
                            ui.spacing_mut().item_spacing = vec2(0.0, 6.0);
                            card_head(ui, iw, lead, *st, p.muted, p);
                            let sub = |ui: &mut egui::Ui, text: String| {
                                let mut job = egui::text::LayoutJob::simple_singleline(text, crate::ds::font(crate::ds::text::XS2.size, crate::ds::weight::REGULAR), p.muted_fg);
                                job.wrap = egui::text::TextWrapping::truncate_at_width(iw - 38.0);
                                let g = ui.painter().layout_job(job);
                                let (r, _) = ui.allocate_exact_size(vec2(iw, g.size().y), Sense::hover());
                                ui.painter().galley(pos2(r.left() + 38.0, r.top()), g, p.muted_fg);
                            };
                            if let Some(line) = account_line(lead) {
                                sub(ui, line);
                            }
                            if let Some((meters, stale)) = usage_meters(&lead.usage, now) {
                                let fade = |c: Color32| if stale { c.gamma_multiply(0.6) } else { c };
                                let (r, _) = ui.allocate_exact_size(vec2(iw, 14.0), Sense::hover());
                                ui.painter().text(pos2(r.left() + 38.0, r.center().y), Align2::LEFT_CENTER, tr("Uso"), ds::font(crate::ds::text::XS2.size, ds::weight::SEMIBOLD), fade(p.foreground));
                                for m in &meters {
                                    let label = if m.resets.is_empty() { meter_label(m.key).to_string() } else { format!("{} · {}", meter_label(m.key), trf("renova {when}", &[("when", &m.resets)])) };
                                    let (r, _) = ui.allocate_exact_size(vec2(iw, 14.0), Sense::hover());
                                    ui.painter().text(pos2(r.left() + 38.0, r.center().y), Align2::LEFT_CENTER, label, crate::ds::font(crate::ds::text::XS2.size, crate::ds::weight::REGULAR), fade(p.muted_fg));
                                    ui.painter().text(pos2(r.right(), r.center().y), Align2::RIGHT_CENTER, format!("{}%", m.pct), crate::ds::font(crate::ds::text::XS2.size, crate::ds::weight::REGULAR), fade(p.foreground));
                                    let (bar, _) = ui.allocate_exact_size(vec2(iw, 6.0), Sense::hover());
                                    usage_bar(ui.painter(), Rect::from_min_max(pos2(bar.left() + 38.0, bar.center().y - 2.0), pos2(bar.right(), bar.center().y + 2.0)), m, p.background, stale, p);
                                    if let Some(pace) = &m.pace {
                                        let c = if matches!(pace.state, PaceState::Out(_)) { p.warning } else { p.foreground };
                                        let (r, _) = ui.allocate_exact_size(vec2(iw, 14.0), Sense::hover());
                                        ui.painter().text(pos2(r.left() + 38.0, r.center().y), Align2::LEFT_CENTER, pace_sentence(m.key, pace), crate::ds::font(crate::ds::text::XS2.size, crate::ds::weight::REGULAR), fade(c));
                                    }
                                }
                            }
                            if let Some(n) = lead.ctx {
                                let (r, _) = ui.allocate_exact_size(vec2(iw, 14.0), Sense::hover());
                                ui.painter().text(pos2(r.left() + 38.0, r.center().y), Align2::LEFT_CENTER, tr("Contexto"), crate::ds::font(crate::ds::text::XS2.size, crate::ds::weight::REGULAR), p.muted_fg);
                                ui.painter().text(pos2(r.right(), r.center().y), Align2::RIGHT_CENTER, format!("{n}%"), crate::ds::font(crate::ds::text::XS2.size, crate::ds::weight::REGULAR), p.foreground);
                                let (bar, _) = ui.allocate_exact_size(vec2(iw, 4.0), Sense::hover());
                                let bar = Rect::from_min_max(pos2(bar.left() + 38.0, bar.top()), bar.max);
                                ui.painter().rect_filled(bar, radius::FULL, p.background);
                                ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * n as f32 / 100.0, bar.height())), 2.0, p.muted_fg);
                            }
                            if let Some(line) = foot_line(lead) {
                                sub(ui, line);
                            }
                        });
                        // the others, compact
                        for (a, st) in &marks[1..] {
                            ui.add_space(4.0);
                            let (rule, _) = ui.allocate_exact_size(vec2(inner, 1.0), Sense::hover());
                            ui.painter().hline(rule.x_range(), rule.center().y, Stroke::new(1.0, p.border));
                            egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
                                let iw = inner - 20.0;
                                ui.set_width(iw);
                                ui.spacing_mut().item_spacing = vec2(0.0, 6.0);
                                card_head(ui, iw, a, *st, p.popover, p);
                                if let Some((meters, stale)) = usage_meters(&a.usage, now) {
                                    let (r, _) = ui.allocate_exact_size(vec2(iw, 14.0), Sense::hover());
                                    let half = (iw - 38.0 - 16.0) / 2.0;
                                    for (i, m) in meters.iter().enumerate() {
                                        let x0 = r.left() + 38.0 + i as f32 * (half + 16.0);
                                        let fade = |c: Color32| if stale { c.gamma_multiply(0.6) } else { c };
                                        let lg = ui.painter().layout_no_wrap(meter_label(m.key).into(), crate::ds::font(crate::ds::text::XS2.size, crate::ds::weight::REGULAR), fade(p.muted_fg));
                                        let pg = ui.painter().layout_no_wrap(format!("{}%", m.pct), crate::ds::font(crate::ds::text::XS2.size, crate::ds::weight::REGULAR), fade(p.foreground));
                                        let (lw, pw) = (lg.size().x, pg.size().x);
                                        ui.painter().galley(pos2(x0, r.center().y - lg.size().y / 2.0), lg, p.muted_fg);
                                        ui.painter().galley(pos2(x0 + half - pw, r.center().y - pg.size().y / 2.0), pg, p.foreground);
                                        let bar = Rect::from_min_max(pos2(x0 + lw + 6.0, r.center().y - 2.0), pos2(x0 + half - pw - 6.0, r.center().y + 2.0));
                                        if bar.width() > 8.0 {
                                            usage_bar(ui.painter(), bar, m, p.muted, stale, p);
                                        }
                                    }
                                } else if let Some(line) = fallback_line(a, mine) {
                                    let mut job = egui::text::LayoutJob::simple_singleline(line, crate::ds::font(crate::ds::text::XS2.size, crate::ds::weight::REGULAR), p.muted_fg);
                                    job.wrap = egui::text::TextWrapping::truncate_at_width(iw - 38.0);
                                    let g = ui.painter().layout_job(job);
                                    let (r, _) = ui.allocate_exact_size(vec2(iw, g.size().y), Sense::hover());
                                    ui.painter().galley(pos2(r.left() + 38.0, r.top()), g, p.muted_fg);
                                }
                            });
                        }
                    });
            });
        let rect = area.response.rect;
        self.hits.insert("agent_card".into(), rect);
        self.hits.insert("team_agents_card".into(), rect);
        // keep it open while the pointer crosses to it and stays on it (the web HoverCard's)
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new("team_card_of"), email.to_string());
            d.insert_temp(egui::Id::new("team_card_rect"), Rect::from_min_max(rect.min, pos2(chip.right(), rect.max.y.max(chip.bottom()))));
        });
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

/// How long after an `agents` notice its read goes (web personal-channel.ts onAgents's 600 ms).
pub(crate) const AGENTS_NOTICE_WAIT: std::time::Duration = std::time::Duration::from_millis(600);

/// When the room's agents (`GET /api/books/<id>/agents`) are read again, as the web: once per room opening
/// (agents/room.ts sync's first attach), on the `agents` notice for this room or "*" after 600 ms, a later one
/// restarting the wait (application/personal-channel.ts onAgents), and never twice at once (room.ts refresh shares
/// `readPromise`). A failed read goes again after 10, 20, 40 s, then waits for a notice or the next opening (it went
/// every 10 s for as long as it failed).
#[derive(Debug, Default)]
pub(crate) struct AgentsReads {
    /// The notice's read is due at this time.
    pub due: Option<std::time::Instant>,
    /// A read is out.
    pub flight: bool,
    /// The room whose reads failed, and how many times in a row.
    pub fails: Option<(String, u32)>,
}

impl AgentsReads {
    /// An `agents` notice for `book` ("*": every room) with `open` the room read: true when it schedules a read.
    pub fn notice(&mut self, book: &str, open: Option<&str>, now: std::time::Instant) -> bool {
        if book != "*" && open != Some(book) {
            return false;
        }
        self.due = Some(now + AGENTS_NOTICE_WAIT);
        true
    }

    /// The notice's wait is over and no read is out (one that is out waits for it): read again.
    pub fn take_due(&mut self, now: std::time::Instant) -> bool {
        if self.flight || self.due.is_none_or(|t| now < t) {
            return false;
        }
        self.due = None;
        true
    }

    /// `room`'s read failed: the wait before the next one, None for no more retries.
    pub fn failed(&mut self, room: &str) -> Option<std::time::Duration> {
        let n = match &mut self.fails {
            Some((r, n)) if r == room => {
                *n += 1;
                *n
            }
            _ => {
                self.fails = Some((room.to_string(), 1));
                1
            }
        };
        (n <= 3).then(|| std::time::Duration::from_secs(10 << (n - 1)))
    }
}

#[cfg(test)]
mod agents_reads_tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn a_burst_of_notices_is_one_read_600ms_after_the_last() {
        let (mut r, t0) = (AgentsReads::default(), Instant::now());
        for i in 0..20 {
            assert!(r.notice("*", Some("a"), t0 + Duration::from_millis(100 * i)));
        }
        let last = t0 + Duration::from_millis(1900);
        assert!(!r.take_due(last + Duration::from_millis(599)));
        assert!(r.take_due(last + AGENTS_NOTICE_WAIT));
        assert!(!r.take_due(last + Duration::from_secs(5)), "one read per burst");
    }

    #[test]
    fn another_rooms_notice_reads_nothing() {
        let (mut r, t0) = (AgentsReads::default(), Instant::now());
        assert!(!r.notice("b", Some("a"), t0));
        assert!(!r.take_due(t0 + Duration::from_secs(1)));
        assert!(r.notice("a", Some("a"), t0));
    }

    #[test]
    fn a_read_out_is_shared_then_the_notice_reads_once() {
        let (mut r, t0) = (AgentsReads::default(), Instant::now());
        r.flight = true;
        r.notice("a", Some("a"), t0);
        assert!(!r.take_due(t0 + Duration::from_secs(1)), "waits for the read that is out");
        r.flight = false;
        assert!(r.take_due(t0 + Duration::from_secs(1)));
        assert!(!r.take_due(t0 + Duration::from_secs(2)));
    }

    #[test]
    fn failed_reads_back_off_then_stop() {
        let mut r = AgentsReads::default();
        let waits: Vec<_> = (0..5).map(|_| r.failed("a")).collect();
        assert_eq!(waits, [Some(Duration::from_secs(10)), Some(Duration::from_secs(20)), Some(Duration::from_secs(40)), None, None]);
        assert_eq!(r.failed("b"), Some(Duration::from_secs(10)), "another room starts over");
    }
}
