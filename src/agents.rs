//! The sidebar foot's agent picker, as the web's (agents/AgentFoot.svelte + AgentPersonas.svelte): ⌃⌄ on "Seu agent"
//! opens a popover above the row (w-72, p-1.5, rounded 16, shadow-md). With your agents (personas) it is "Seus agents
//! nesta sala": each one's logo and status dot, @name, "Claude Code · <computer>", and its switch for this room; your
//! hand-opened sessions the same; then "Adicionar agent", which opens "Conectar agent" (the web's AgentAddWizard, a
//! dialog with three ways, each one line and its action: on your computer, a row per computer with the agents installed
//! on it → the name → `POST /api/books/<id>/room-agents {machine, kind, name}`, plus the setup command to copy and the
//! Windows .msi; in the cloud, Configurar; in an open session, Copiar prompt). Without agents: the room's sandboxes with
//! their switches, then the same row to the dialog. Equipe (people.rs) has no switch: only here. Every switch is `POST /api/books/<id>/delivery {on, agent|machine}` as the person, then the room's
//! agents are read again. Data: the room's `GET /api/books/<id>/agents` (People's read, `nav.agents`).

use crate::App;
use crate::ds::radius;
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::theme::{self, Palette};
use crate::ds::tooltip::DsTooltip;
use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, Vec2, pos2, vec2};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const KINDS: [(&str, &str); 4] = [("claude", "Claude Code"), ("codex", "Codex"), ("agy", "Antigravity"), ("opencode", "OpenCode")];
/// The kinds the runner opens today.
const RUNS: [&str; 2] = ["claude", "codex"];
/// The popover's narrowest width: below it the rows' two lines and switch no longer fit.
const MIN_W: f32 = 240.0;

#[derive(Default)]
pub struct Picker {
    pub open: bool,
    /// Equipe's "Seus agents" popover, from a click on your row (people.rs `team_agents`).
    pub team: bool,
    /// "Adicionar agent", while its dialog is open.
    pub wizard: Option<Wizard>,
    /// What was just copied (its button says ✓ Copiado for 1.5 s).
    copied: Option<(&'static str, Instant)>,
}

/// One row of the list: an agent of yours (persona) or a session you opened by hand.
#[derive(Debug, PartialEq)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub kind: String,
    /// The switch: the person's intent only (the server no longer turns it off when the agent fails).
    pub on: bool,
    pub listening: bool,
    pub online: bool,
    /// The one short line under the @name: its status (`status_line`), its client when it listens, its computer when
    /// you have more than one.
    pub line: String,
    /// The key the switch sends to /delivery: "agent".
    pub key: &'static str,
    /// One of your agents in the room (`mine`): it can be removed. A session opened by hand cannot.
    pub mine: bool,
    /// Its context use here, 0–100 (the `callable` row's `context`).
    pub ctx: Option<u8>,
    /// Its status: the server's (`status`), else worked out here from an older server's fields.
    pub status: Status,
}

/// The kinds of an agent's status (decocms/chat shared/agentStatus.ts `AgentStatusKind`).
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Kind {
    Listening,
    Working,
    Starting,
    Retrying,
    Asleep,
    Login,
    Ask,
    Stuck,
    Update,
    Install,
    Closed,
    Off,
}

/// on: it listens (green). warn: the app handles it (amber, a spinner). off: nothing to do (grey). bad: it needs you (red).
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Tone {
    On,
    Warn,
    Off,
    Bad,
}

/// A row's one button (`AgentStatusAction`).
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Action {
    /// Fazer login: brings its terminal to the front (`POST /api/books/<id>/focus`).
    Login,
    /// Abrir o {agent}: the same.
    Open,
    /// Tentar de novo: `POST /api/books/<id>/room-agents/<agent>/retry`.
    Retry,
    /// Atualizar: the app's own update when it has one, else copies `npm i -g @decocms/chat@latest`.
    Update,
    /// Instalar: copies the client's install command.
    Install,
}

/// The status of one agent (the server's `status` in each `mine` row of `GET /api/books/<id>/agents`).
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct Status {
    pub kind: Kind,
    pub tone: Tone,
    pub action: Option<Action>,
    pub needs_you: bool,
}

impl Status {
    fn of(kind: Kind) -> Status {
        let (tone, action) = match kind {
            Kind::Listening | Kind::Working => (Tone::On, None),
            Kind::Starting | Kind::Retrying => (Tone::Warn, None),
            Kind::Asleep | Kind::Off => (Tone::Off, None),
            Kind::Login => (Tone::Bad, Some(Action::Login)),
            Kind::Ask => (Tone::Bad, Some(Action::Open)),
            Kind::Stuck => (Tone::Bad, Some(Action::Retry)),
            Kind::Update => (Tone::Bad, Some(Action::Update)),
            Kind::Install => (Tone::Bad, Some(Action::Install)),
            Kind::Closed => (Tone::Bad, None),
        };
        Status { kind, tone, action, needs_you: tone == Tone::Bad }
    }

    /// The server's `status` (None when it sends none, an older server, or a kind this app does not know).
    pub fn parse(v: &Value) -> Option<Status> {
        let kind = match v["kind"].as_str()? {
            "listening" => Kind::Listening,
            "working" => Kind::Working,
            "starting" => Kind::Starting,
            "retrying" => Kind::Retrying,
            "asleep" => Kind::Asleep,
            "login" => Kind::Login,
            "ask" => Kind::Ask,
            "stuck" => Kind::Stuck,
            "update" => Kind::Update,
            "install" => Kind::Install,
            "closed" => Kind::Closed,
            "off" => Kind::Off,
            _ => return None,
        };
        let base = Status::of(kind);
        let tone = match v["tone"].as_str() {
            Some("on") => Tone::On,
            Some("warn") => Tone::Warn,
            Some("off") => Tone::Off,
            Some("bad") => Tone::Bad,
            _ => base.tone,
        };
        let action = match v["action"].as_str() {
            Some("login") => Some(Action::Login),
            Some("open") => Some(Action::Open),
            Some("retry") => Some(Action::Retry),
            Some("update") => Some(Action::Update),
            Some("install") => Some(Action::Install),
            _ => None,
        };
        let needs_you = v["needs_you"].as_bool().unwrap_or(tone == Tone::Bad);
        Some(Status { kind, tone, action, needs_you })
    }
}

/// The status line of a kind (the contract's table, pt keys in i18n.rs): `agent` is the client's name.
pub fn status_line(kind: Kind, agent: &str) -> String {
    let pt = match kind {
        Kind::Listening => "ouvindo",
        Kind::Working => "trabalhando",
        Kind::Starting => "abrindo…",
        Kind::Retrying => "reconectando…",
        Kind::Asleep => "computador dormindo",
        Kind::Login => "pede login",
        Kind::Ask => "espera sua resposta",
        Kind::Stuck => "não reconectou",
        Kind::Update => "desatualizado",
        Kind::Install => "{agent} não instalado",
        Kind::Closed => "fechado",
        Kind::Off => "desligado",
    };
    crate::i18n::trf(pt, &[("agent", agent)])
}

/// A button's label.
pub fn action_label(a: Action, agent: &str) -> String {
    match a {
        Action::Login => tr("Fazer login").into(),
        Action::Open => crate::i18n::trf("Abrir o {agent}", &[("agent", agent)]),
        Action::Retry => tr("Tentar de novo").into(),
        // "Atualizar" is "Refresh" elsewhere (i18n.rs): here it updates
        Action::Update => (if crate::i18n::english() { "Update" } else { "Atualizar" }).into(),
        Action::Install => tr("Instalar").into(),
    }
}

/// The command "Atualizar" copies when the app has no update of its own to offer.
pub const UPDATE_COMMAND: &str = "npm i -g @decocms/chat@latest";

/// The command "Instalar" copies: the client of this kind on a computer of this platform (`win32`, `darwin`, `linux`;
/// None: this computer's).
pub fn install_command(kind: &str, platform: Option<&str>) -> &'static str {
    let windows = platform.map_or(cfg!(windows), |p| p == "win32");
    match kind {
        "codex" => "npm i -g @openai/codex",
        _ if windows => "irm https://claude.ai/install.ps1 | iex",
        _ => "curl -fsSL https://claude.ai/install.sh | bash",
    }
}

/// The summary under "Seus agents" (shared/agentStatus.ts `agentStatusSummary`): how many listen, connect, need you.
pub fn summary(all: &[Status]) -> String {
    if all.iter().all(|s| s.kind == Kind::Off) {
        return tr("desligados nesta sala").into();
    }
    let count = |f: &dyn Fn(&Status) -> bool| all.iter().filter(|s| f(s)).count();
    let (on, busy, need) = (count(&|s| s.tone == Tone::On), count(&|s| s.tone == Tone::Warn), count(&|s| s.needs_you));
    let n = |k: usize| k.to_string();
    let parts: Vec<String> = [
        (on > 0).then(|| crate::i18n::trf("{n} ouvindo", &[("n", &n(on))])),
        (busy > 0).then(|| crate::i18n::trf("{n} conectando", &[("n", &n(busy))])),
        // the web's: "2 precisa de você" in pt, "2 need you" in en
        (need > 0).then(|| if need > 1 && crate::i18n::english() { format!("{need} need you") } else { crate::i18n::trf("{n} precisa de você", &[("n", &n(need))]) }),
    ]
    .into_iter()
    .flatten()
    .collect();
    if parts.is_empty() { tr("ligados · esperando o computador").into() } else { parts.join(" · ") }
}

/// Its computer does not have its client: one of yours that a runner opens (`managed`, a kind it opens), on a computer
/// whose check-in lists its agents (`kinds`, CLI 1.10.x and newer) without this kind. An older computer that sends no
/// `kinds` never counts. The list is up to an hour old (or a check-in, ~4 min, after an open finds the client).
fn lacks(p: &Value, machines: &[Value]) -> bool {
    let kind = p["kind"].as_str().unwrap_or("");
    p["managed"] != false
        && RUNS.contains(&kind)
        && machines.iter().find(|m| m["id"].is_string() && m["id"] == p["machine"]).and_then(|m| m["kinds"].as_object()).is_some_and(|k| !k.contains_key(kind))
}

/// One of your agents' status: the server's `status`; from an older server (no `status`), worked out from its fields as
/// before: off (its switch, or it went off because its computer lacks its client: install), listening, a computer
/// without its client (install), opening (its computer online), its computer asleep.
fn status_of(p: &Value, on: bool, listening: bool, machines: &[Value]) -> Status {
    if let Some(s) = Status::parse(&p["status"]) {
        return s;
    }
    let lacking = lacks(p, machines) || (!on && p["off_reason"] == "missing");
    Status::of(if listening && on {
        Kind::Listening
    } else if lacking {
        Kind::Install
    } else if !on {
        Kind::Off
    } else if p["online"] == true {
        Kind::Starting
    } else {
        Kind::Asleep
    })
}

/// The summary under "Seus agents" for the room's list: every row of yours.
pub fn head_summary(v: &Value, me: &str) -> String {
    summary(&rows(v, me).into_iter().map(|r| r.status).collect::<Vec<_>>())
}

/// A row's status dot: green listening, amber the app handles it, grey nothing to do, red it needs you.
pub fn row_dot(r: &Row, p: &Palette) -> Color32 {
    tone_color(r.status.tone, p)
}

fn tone_color(t: Tone, p: &Palette) -> Color32 {
    match t {
        Tone::On => p.brand,
        Tone::Warn => p.warning,
        Tone::Off => p.muted_fg,
        Tone::Bad => p.destructive,
    }
}

/// You have more than one computer (not counting the room's sandboxes): only then a row names its computer.
fn many_computers(v: &Value) -> bool {
    let mut ids: Vec<String> = v["machines"].as_array().into_iter().flatten().filter(|m| m["kind"] != "sandbox").map(|m| s(&m["id"])).collect();
    ids.extend(yours(v).iter().filter_map(|p| p["machine"].as_str().map(String::from)));
    ids.sort();
    ids.dedup();
    ids.len() > 1
}

/// The line under the @name: the status, its client when it listens (the mock's "ouvindo · Claude Code"), its computer
/// when you have more than one.
fn row_line(st: &Status, kind: &str, machine: &str, many: bool) -> String {
    let agent = kind_name(kind);
    let mut parts = vec![status_line(st.kind, agent)];
    if st.tone == Tone::On && !agent.is_empty() {
        parts.push(agent.to_string());
    }
    if many && !machine.is_empty() {
        parts.push(machine_name(machine));
    }
    parts.join(" · ")
}

fn ctx_of(c: &Value) -> Option<u8> {
    let (t, w) = (c["tokens"].as_f64()?, c["window"].as_f64()?);
    (w > 0.0).then(|| (t / w * 100.0).round().clamp(0.0, 100.0) as u8)
}

fn s(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

pub(crate) fn kind_name(k: &str) -> &str {
    KINDS.iter().find(|(id, _)| *id == k).map_or(k, |(_, n)| n)
}

/// A computer that reports an address for a name (192.168.…) reads as "Computador".
fn machine_name(n: &str) -> String {
    let ip = n.split('.').count() == 4 && n.split('.').all(|x| !x.is_empty() && x.len() <= 3 && x.bytes().all(|b| b.is_ascii_digit()));
    if ip || n.eq_ignore_ascii_case("localhost") { tr("Computador").into() } else { n.into() }
}

/// The web's freeName: the kind, then kind-2, kind-3…
pub(crate) fn free_name(kind: &str, taken: &[String]) -> String {
    (1..).map(|i| if i == 1 { kind.to_string() } else { format!("{kind}-{i}") }).find(|n| !taken.contains(n)).unwrap_or_default()
}

/// Your agents in this room (the server's `mine`, src/api.ts; `personas` before 1.10.10).
pub(crate) fn yours(v: &Value) -> Vec<Value> {
    v["mine"].as_array().or(v["personas"].as_array()).cloned().unwrap_or_default()
}

/// Your rows in the room's `callable` list (shared/callable.ts).
fn mine<'a>(v: &'a Value, me: &str) -> Vec<&'a Value> {
    v["callable"].as_array().map(|a| a.iter().filter(|r| r["email"] == me).collect()).unwrap_or_default()
}

/// AgentPersonas' list: your agents (with their row's switch; one whose name a sandbox here took, still listed), then
/// your sessions opened by hand.
pub fn rows(v: &Value, me: &str) -> Vec<Row> {
    let personas = yours(v);
    let machines = v["machines"].as_array().cloned().unwrap_or_default();
    let many = many_computers(v);
    let rows = mine(v, me);
    let mut out: Vec<Row> = rows
        .iter()
        .filter(|r| r["source"] == "agent")
        .filter_map(|r| {
            let p = personas.iter().find(|p| p["id"] == r["id"])?;
            let (on, listening) = (r["on"] == true, r["listening"] == true);
            let status = status_of(p, on, listening, &machines);
            let kind = s(&r["kind"]);
            Some(Row {
                id: s(&r["id"]),
                name: s(&r["name"]),
                line: row_line(&status, &kind, p["machine_name"].as_str().unwrap_or(""), many),
                kind,
                on,
                listening,
                online: p["online"] == true,
                key: "agent",
                mine: true,
                ctx: ctx_of(&r["context"]),
                status,
            })
        })
        .collect();
    // one whose name a sandbox here took: listed, its line says so
    for p in &personas {
        if !out.iter().any(|r| r.id == s(&p["id"])) {
            let (on, listening) = (p["on"] == true, p["listening"] == true);
            out.push(Row {
                id: s(&p["id"]),
                name: s(&p["name"]),
                kind: s(&p["kind"]),
                on,
                listening,
                online: p["online"] == true,
                line: tr("um sandbox desta sala já usa esse nome: renomeie").into(),
                key: "agent",
                mine: true,
                ctx: None,
                status: status_of(p, on, listening, &machines),
            });
        }
    }
    // your sessions opened by hand: no runner opens them again, so one that stopped listening is "closed"
    for r in rows.iter().filter(|r| r["source"] == "session") {
        let m = machines.iter().find(|m| m["id"] == r["machine"]).and_then(|m| m["name"].as_str()).unwrap_or("");
        let (on, listening) = (r["on"] == true, r["listening"] == true);
        let status = Status::parse(&r["status"]).unwrap_or_else(|| Status::of(if !on { Kind::Off } else if listening { Kind::Listening } else { Kind::Closed }));
        let kind = s(&r["kind"]);
        out.push(Row {
            id: s(&r["id"]),
            name: s(&r["name"]),
            line: row_line(&status, &kind, m, many),
            kind,
            on,
            listening,
            online: true,
            key: "agent",
            mine: false,
            ctx: ctx_of(&r["context"]),
            status,
        });
    }
    out
}

fn has_personas(v: &Value, me: &str) -> bool {
    mine(v, me).iter().any(|r| r["source"] == "agent") || !yours(v).is_empty()
}

/// The machines listed under the agents: the sandboxes only, as AgentFoot's (chat #587). Computers are never listed:
/// they are the wizard's step 1 cards.
fn listed(v: &Value) -> Vec<Value> {
    v["machines"].as_array().map(|a| a.iter().filter(|m| m["kind"] == "sandbox").cloned().collect()).unwrap_or_default()
}

/// AgentFoot's `empty`: no sandbox here and no agent of yours (the foot's "Conectar", which opens the wizard).
pub(crate) fn empty(v: &Value, me: &str) -> bool {
    listed(v).is_empty() && !has_personas(v, me)
}

/// AgentFoot's `foot` and the row's line under "Seu agent": none / off / working / listening (· N%) / opening / down /
/// paused, and the status dot's colour (None = the dashed tile).
pub fn foot(v: Option<&Value>, me: &str, busy: bool, p: &Palette) -> (String, Option<Color32>) {
    let Some(v) = v else { return (tr("não conectado").into(), None) };
    if empty(v, me) {
        return (tr("não conectado").into(), None);
    }
    let rows = mine(v, me);
    let personas = yours(v);
    // your agents' statuses (the server's, or worked out as before), with their client
    let yours: Vec<(Status, bool, String)> = self::rows(v, me).into_iter().filter(|r| r.mine).map(|r| (r.status, r.on, r.kind)).collect();
    // (on, online, a computer)
    let mut on: Vec<(bool, bool, bool)> = rows
        .iter()
        .filter(|r| r["source"] == "agent")
        .map(|r| {
            let p = personas.iter().find(|p| p["id"] == r["id"]);
            (r["on"] == true, p.is_some_and(|p| p["online"] == true), true)
        })
        .collect();
    on.extend(rows.iter().filter(|r| r["source"] == "session" && r["on"] == true).map(|_| (true, true, true)));
    on.extend(listed(v).iter().map(|m| (m["on"] == true, m["online"] == true, m["kind"] != "sandbox")));
    on.retain(|x| x.0);
    let live: Vec<&&Value> = rows.iter().filter(|r| r["listening"] == true && r["process"].is_string()).collect();
    let line = |st: &Status, kind: &str| status_line(st.kind, kind_name(kind));
    if on.is_empty() {
        // an older server turned its switch off because its computer does not have its client (CLI 1.10.180): say so
        if let Some((st, _, kind)) = yours.iter().find(|x| x.0.kind == Kind::Install) {
            return (line(st, kind), Some(p.destructive));
        }
        return (tr("desligado nesta sala").into(), Some(p.muted_fg));
    }
    if !live.is_empty() {
        if busy {
            return (tr("trabalhando").into(), Some(p.brand));
        }
        if live.len() > 1 {
            return (crate::i18n::trf("{n} ouvindo", &[("n", &live.len().to_string())]), Some(p.brand));
        }
        let c = &live[0]["context"];
        let pct = match (c["tokens"].as_f64(), c["window"].as_f64()) {
            (Some(t), Some(w)) if w > 0.0 => Some((t / w * 100.0).round() as i64),
            _ => None,
        };
        return (pct.map_or_else(|| tr("ouvindo").to_string(), |n| format!("{} · {n}%", tr("ouvindo"))), Some(p.brand));
    }
    // none listens: the first of yours that needs you says what (red), else one the app reconnects on its own
    if let Some((st, _, kind)) = yours.iter().find(|x| x.1 && x.0.needs_you) {
        return (line(st, kind), Some(p.destructive));
    }
    if let Some((st, _, kind)) = yours.iter().find(|x| x.1 && x.0.kind == Kind::Retrying) {
        return (line(st, kind), Some(p.warning));
    }
    // "Abrindo…" only for an agent its computer can open (one that needs you was said above)
    if on.iter().any(|x| x.1) {
        return (tr("Abrindo o Claude Code…").into(), Some(p.warning));
    }
    if on.iter().any(|x| x.2) { (tr("computador offline").into(), Some(p.warning)) } else { (tr("pausado").into(), Some(p.muted_fg)) }
}

/// The agent's tile: its kind's mark on its colour.
pub(crate) fn logo(painter: &egui::Painter, r: Rect, kind: &str, dim: bool, p: &Palette) {
    let fade = |c: Color32| if dim { theme::mix(p.popover, c, 0.5) } else { c };
    let radius = if r.width() > 28.0 { 8.0 } else { 6.0 };
    let (glyph, bg, fg) = theme::agent_glyph(kind, p);
    painter.rect_filled(r, radius, fade(bg));
    painter.text(r.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(if r.width() > 28.0 { 14.0 } else { 12.0 }), fade(fg));
}

/// The status dot at the tile's corner (size-2.5, ring-2 of the popover).
fn dot(painter: &egui::Painter, tile: Rect, c: Color32, p: &Palette) {
    let at = tile.right_bottom() - vec2(3.0, 3.0);
    painter.circle_filled(at, 7.0, p.popover);
    painter.circle_filled(at, 5.0, c);
}

/// Two lines (text-sm medium over text-xs muted) from `x`, centred on `cy`, cut at `right`.
fn two_lines(ui: &egui::Ui, x: f32, cy: f32, right: f32, top: &str, sub: &str, top_c: Color32, sub_c: Color32) {
    for (t, size, y, c) in [(top, 14.0, cy - 8.0, top_c), (sub, 12.0, cy + 10.0, sub_c)] {
        let mut job = egui::text::LayoutJob::simple_singleline(t.into(), FontId::proportional(size), c);
        job.wrap = egui::text::TextWrapping::truncate_at_width((right - x).max(10.0));
        let g = ui.fonts_mut(|f| f.layout_job(job));
        ui.painter().galley(pos2(x, y - g.size().y / 2.0), g, c);
    }
}

impl App {
    /// The popover over the foot's agent row `anchor` (side top, align start, 8 pt off, as wide as the row). `toggled`: the row was clicked
    /// this frame. `DECO_AGENTS_OPEN=1` holds it open (the bench's state).
    pub(crate) fn agent_picker(&mut self, ctx: &egui::Context, anchor: Rect, toggled: bool, p: &Palette) {
        if toggled {
            self.picker.open = !self.picker.open;
            // No agent and no computer yet: the foot's "Conectar" opens the dialog, as the web's.
            let empty = self.room_id.as_ref().and_then(|r| self.nav.agents.as_ref().filter(|(x, _)| x == r)).is_none_or(|(_, v)| empty(v, &self.me));
            if empty && self.picker.open {
                self.open_wizard();
            }
        }
        self.add_wizard(ctx, p);
        if std::env::var_os("DECO_AGENTS_OPEN").is_some() && self.room_id.is_some() {
            self.picker.open = true;
        }
        if !self.picker.open {
            return;
        }
        let Some(room) = self.room_id.clone() else { return };
        let me = self.me.clone();
        let data = self.nav.agents.as_ref().filter(|(r, _)| *r == room).map(|(_, v)| v.clone()).unwrap_or(Value::Null);
        let area = egui::Area::new(egui::Id::new("agent_picker"))
            .order(egui::Order::Foreground)
            .pivot(Align2::LEFT_BOTTOM)
            .fixed_pos(pos2(anchor.left(), anchor.top() - 8.0))
            .show(ctx, |ui| {
                // a popover: shadow-md (web PopoverContent)
                crate::ds::elevation::framed(
                    ui,
                    egui::Frame::new().fill(p.popover).stroke(Stroke::new(1.0, p.border)).corner_radius(radius::SURFACE).inner_margin(6.0),
                    radius::SURFACE,
                    &crate::ds::elevation::SHADOW_MD,
                    |ui| {
                        // As wide as the foot's row that opens it, both edges aligned: never over the sidebar's edge (the web's
                        // w-72 fits its wider sidebar; the app's is narrower). 14 = inner margin and stroke, both sides.
                        ui.set_width(anchor.width().max(MIN_W) - 14.0);
                        ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
                        self.picker_body(ui, &data, &room, &me, false, p);
                    });
            });
        let rect = area.response.rect;
        self.hits.insert("agents_popover".into(), rect);
        let (click, at, esc) = ctx.input(|i| (i.pointer.any_click(), i.pointer.interact_pos(), i.key_pressed(egui::Key::Escape)));
        let outside = click && at.is_some_and(|q| !rect.contains(q) && !anchor.contains(q));
        if (esc || outside) && std::env::var_os("DECO_AGENTS_OPEN").is_none() {
            self.picker = Picker::default();
        }
    }

    /// The popover's list, or (`team`) the same in the Inbox's "Seus agents" (smart_inbox.rs) and in Equipe's popover on
    /// your row (people.rs `team_agents`): no title, and "Conectar agent". One code path for every switch of yours.
    pub(crate) fn picker_body(&mut self, ui: &mut egui::Ui, v: &Value, room: &str, me: &str, team: bool, p: &Palette) {
        let w = ui.available_width();
        let writes = self.live && !self.nav.busy;
        let personas = has_personas(v, me);
        let machines = listed(v);
        let empty = empty(v, me);
        let title = |ui: &mut egui::Ui, t: &str| {
            let (r, _) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
            ui.painter().text(pos2(r.left() + 8.0, r.top() + 14.0), Align2::LEFT_CENTER, t, crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), p.muted_fg);
        };
        let mut switched: Option<(&'static str, String, bool)> = None;
        let mut removed: Option<String> = None;
        let mut edited: Option<(String, String)> = None;
        let mut acted: Option<(Action, String, String)> = None;
        if personas {
            if !team {
                // the mock's head: "Seus agents" over "#sala · 1 ouvindo · 1 precisa de você"
                let (r, _) = ui.allocate_exact_size(vec2(w, 40.0), Sense::hover());
                let sub = self.room.as_ref().filter(|x| x.room_id == room).map_or_else(|| head_summary(v, me), |x| format!("#{} · {}", x.title, head_summary(v, me)));
                ui.painter().text(pos2(r.left() + 8.0, r.top() + 12.0), Align2::LEFT_CENTER, tr("Seus agents"), crate::ds::font(14.0, crate::ds::weight::SEMIBOLD), p.foreground);
                let mut job = egui::text::LayoutJob::simple_singleline(sub, FontId::proportional(12.0), p.muted_fg);
                job.wrap = egui::text::TextWrapping::truncate_at_width(w - 16.0);
                let g = ui.fonts_mut(|f| f.layout_job(job));
                ui.painter().galley(pos2(r.left() + 8.0, r.top() + 29.0 - g.size().y / 2.0), g, p.muted_fg);
                self.hits.insert("agents_summary".into(), r);
            }
            // In Equipe your rows carry the usage the others' rows show (context · N %, its bar, the hover card).
            let usage = if team { crate::people::agent_rows(v, me, me) } else { vec![] };
            for (i, row) in rows(v, me).iter().enumerate() {
                let u = usage.iter().find(|a| a.name.as_deref() == Some(row.name.as_str()));
                let ctx = u.and_then(|a| a.ctx);
                // at most one button, under the line (the mock's .btn: 24 tall, bg-muted)
                let action = row.status.action;
                let extra = if action.is_some() { 30.0 } else { 0.0 };
                let (r, _) = ui.allocate_exact_size(vec2(w, if ctx.is_some() { 50.0 } else { 44.0 } + extra), Sense::hover());
                let cy = r.top() + 22.0;
                let hot = ui.rect_contains_pointer(r);
                if hot {
                    ui.painter().rect_filled(r, radius::MD, p.accent);
                }
                let tile = Rect::from_center_size(pos2(r.left() + 24.0, cy), Vec2::splat(32.0));
                logo(ui.painter(), tile, &row.kind, !row.on, p);
                dot(ui.painter(), tile, row_dot(row, p), p);
                // The switch, the pencil and the trash sit on the @name's line (AgentRows.svelte, decocms/chat#1551
                // review): the status under it takes the row's whole width, so they never squeeze it.
                let ny = cy - 8.0;
                let sw = Rect::from_min_size(pos2(r.right() - 4.0 - 32.0, ny - 9.0), vec2(32.0, 18.0));
                let fg = if row.on { p.foreground } else { p.muted_fg };
                // The trash (AgentRows.svelte): on the row's hover, left of its switch; every agent of yours here.
                let trash = Rect::from_center_size(pos2(sw.left() - 18.0, ny), Vec2::splat(24.0));
                // its pencil, left of the trash: "Editar agent" (AgentAddWizard `edit`: the name)
                let pencil = trash.translate(vec2(-26.0, 0.0));
                let removable = hot && writes && row.mine;
                let right = if removable { pencil.left() - 4.0 } else { sw.left() - 8.0 };
                if removable {
                    let e = ui.interact(pencil, egui::Id::new(("agent_edit", &row.id)), Sense::click());
                    icons::paint(ui.painter(), pencil, Icon::Pencil, 16.0, if e.hovered() { p.foreground } else { p.muted_fg });
                    if e.ds_tooltip(&format!("{} @{}", tr("Editar agent"), row.name)).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        edited = Some((row.id.clone(), row.name.clone()));
                    }
                    let t = ui.interact(trash, egui::Id::new(("agent_remove", &row.id)), Sense::click());
                    let c = if t.hovered() { p.destructive } else { p.muted_fg };
                    icons::paint(ui.painter(), trash, Icon::Trash, 16.0, c);
                    if t.ds_tooltip(tr("Remover")).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        removed = Some(row.id.clone());
                    }
                }
                // the line: muted while the app handles it, strong (foreground) only when it needs you; a spinner
                // before it while it opens or reconnects
                let x = tile.right() + 10.0;
                let strong = row.status.needs_you;
                let line_c = if strong { p.foreground } else { p.muted_fg };
                let spin = matches!(row.status.kind, Kind::Starting | Kind::Retrying);
                let lx = if spin { x + 14.0 } else { x };
                if spin {
                    let t = ui.input(|i| i.time);
                    crate::ds::spinner::paint(ui.painter(), pos2(x + 5.0, cy + 10.0), 10.0, p.muted_fg, crate::ds::spinner::angle(t, false));
                    ui.ctx().request_repaint_after(Duration::from_millis(50));
                }
                for (t, font, y, c) in [
                    (format!("@{}", row.name), crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::REGULAR), cy - 8.0, fg),
                    (row.line.clone(), crate::ds::font(crate::ds::text::XS.size, if strong { crate::ds::weight::MEDIUM } else { crate::ds::weight::REGULAR }), cy + 10.0, line_c),
                ] {
                    let line = y > cy;
                    let left = if line { lx } else { x };
                    // the status: one line on the whole width, cut with … (its full text on hover)
                    let end = if line { r.right() - 8.0 } else { right };
                    let full = t.clone();
                    let mut job = egui::text::LayoutJob::simple_singleline(t, font, c);
                    job.wrap = egui::text::TextWrapping::truncate_at_width((end - left).max(10.0));
                    let g = ui.fonts_mut(|f| f.layout_job(job));
                    let rect = Rect::from_min_size(pos2(left, y - g.size().y / 2.0), g.size());
                    ui.painter().galley(rect.min, g, c);
                    if line {
                        ui.interact(rect, egui::Id::new(("agent_line", &row.id)), Sense::hover()).ds_tooltip(&full);
                    }
                    if i == 0 && line {
                        self.hits.insert("agent_line".into(), rect);
                    }
                }
                if let Some(a) = action {
                    // its one button: Button secondary xs (web AgentRows)
                    use crate::ds::button::{Button, Size, Variant};
                    let button = Button::new(action_label(a, kind_name(&row.kind))).variant(Variant::Secondary).size(Size::Xs).enabled(writes).id(egui::Id::new(("agent_action", &row.id)));
                    let b = Rect::from_min_size(pos2(x, cy + 22.0), button.measure(ui));
                    let resp = ui.put(b, button);
                    if i == 0 {
                        self.hits.insert("agent_action".into(), b);
                    }
                    if resp.clicked() {
                        acted = Some((a, row.id.clone(), row.kind.clone()));
                    }
                }
                if let Some(n) = ctx {
                    crate::people::meter(ui.painter(), Rect::from_min_max(pos2(x, r.bottom() - 7.0), pos2(sw.right(), r.bottom() - 3.0)), n, p);
                }
                if let (Some(a), true) = (u, hot) {
                    self.agent_card(ui.ctx(), r, a, tr("você"), p);
                }
                // the switch: the intent only (it stays on when the agent fails)
                crate::people::switch(ui.painter(), sw, row.on, writes, p);
                let b = ui.interact(sw, egui::Id::new(("agent_switch", &row.id)), if writes { Sense::click() } else { Sense::hover() });
                if i == 0 {
                    self.hits.insert("agent_switch".into(), sw);
                }
                if b.ds_tooltip(crate::i18n::trf("{name} nesta sala", &[("name", &format!("@{}", row.name))])).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    switched = Some((row.key, row.id.clone(), !row.on));
                }
            }
            if self.add_row(ui, w, tr(if team { "Conectar agent" } else { "Adicionar agent" }), p) {
                return;
            }
        }
        if !empty {
            if !personas && machines.len() > 1 {
                title(ui, tr("Ouvindo nesta sala"));
            }
            for m in &machines {
                let (r, resp) = ui.allocate_exact_size(vec2(w, 44.0), Sense::hover());
                if resp.hovered() {
                    ui.painter().rect_filled(r, radius::MD, p.accent);
                }
                let on = m["on"] == true;
                let tile = Rect::from_center_size(pos2(r.left() + 24.0, r.center().y), Vec2::splat(32.0));
                let fade = |c: Color32| if on { c } else { theme::mix(p.popover, c, 0.5) };
                ui.painter().rect_filled(tile, radius::MD, fade(p.muted));
                icons::paint(ui.painter(), tile, Icon::Cloud, 16.0, fade(p.foreground));
                dot(ui.painter(), tile, if m["online"] == true { p.brand } else { p.muted_fg }, p);
                let sub = if !on {
                    tr("desligado nesta sala")
                } else if m["online"] != true {
                    tr("pausado")
                } else {
                    tr("online")
                };
                let sw = Rect::from_min_size(pos2(r.right() - 8.0 - 32.0, r.center().y - 9.0), vec2(32.0, 18.0));
                two_lines(ui, tile.right() + 10.0, r.center().y, sw.left() - 8.0, &machine_name(m["name"].as_str().unwrap_or("")), sub, if on { p.foreground } else { p.muted_fg }, p.muted_fg);
                crate::people::switch(ui.painter(), sw, on, writes, p);
                let b = ui.interact(sw, egui::Id::new(("machine_switch", s(&m["id"]))), if writes { Sense::click() } else { Sense::hover() });
                if b.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    switched = Some(("machine", s(&m["id"]), !on));
                }
            }
        }
        // no agent of yours: the row to the dialog, under the sandboxes ("Conectar outro") or alone
        if !personas && self.add_row(ui, w, tr(if empty { "Conectar agent" } else { "Conectar outro" }), p) {
            return;
        }
        if let Some((key, id, on)) = switched {
            self.deliver(room, key, &id, on);
        }
        if let Some(id) = removed {
            self.remove(room, &id);
        }
        if let Some((id, name)) = edited {
            self.open_edit(id, name);
        }
        if let Some((a, id, kind)) = acted {
            self.status_action(ui.ctx(), a, room, &id, &kind, v);
        }
    }

    /// A row's one button: login and open bring its terminal to the front on its computer (`POST /api/books/<id>/focus`),
    /// retry relaunches it without touching its switch (`POST /api/books/<id>/room-agents/<agent>/retry`), update runs
    /// the app's own update when it has one (else copies the CLI's), install copies the client's install command.
    fn status_action(&mut self, ctx: &egui::Context, a: Action, room: &str, id: &str, kind: &str, v: &Value) {
        let rid = room.to_string();
        match a {
            Action::Login | Action::Open => {
                self.person_write("agent_focus", format!("{room} {id}"), move |pe| pe.api_post(&format!("/api/books/{rid}/focus"), json!({})));
            }
            Action::Retry => {
                let aid = id.to_string();
                self.person_write("agent_retry", format!("{room} {id}"), move |pe| pe.api_post(&format!("/api/books/{rid}/room-agents/{aid}/retry"), json!({})));
            }
            Action::Update => match self.foot_update() {
                Some(crate::tray_menu::View::Offer { id }) => self.foot_update_click(&id),
                _ => ctx.copy_text(UPDATE_COMMAND.into()),
            },
            Action::Install => {
                // its computer's platform when the server says it (an older server's off_detail), else this computer's
                let p = yours(v).into_iter().find(|p| p["id"] == id);
                let platform = p.as_ref().and_then(|p| p["platform"].as_str().or(p["off_detail"].as_str()).map(String::from));
                ctx.copy_text(install_command(kind, platform.as_deref()).into());
            }
        }
    }

    /// "Editar agent" (web AgentRows' pencil → AgentAddWizard `edit`): the dialog at the agent's name, over a closed
    /// popover.
    fn open_edit(&mut self, id: String, name: String) {
        self.picker.open = false;
        self.picker.team = false;
        self.picker.wizard = Some(Wizard { step: Step::Edit, edit: Some(id), name, focus: true, ..Default::default() });
    }

    /// The list's last row: + and its label; a click opens "Conectar agent" (true: the caller stops drawing).
    fn add_row(&mut self, ui: &mut egui::Ui, w: f32, label: &str, p: &Palette) -> bool {
        let (r, resp) = ui.allocate_exact_size(vec2(w, 40.0), Sense::click());
        let hot = resp.hovered();
        if hot {
            ui.painter().rect_filled(r, radius::MD, p.accent);
        }
        let c = if hot { p.foreground } else { p.muted_fg };
        icons::paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 24.0, r.center().y), Vec2::splat(16.0)), Icon::Plus, 16.0, c);
        ui.painter().text(pos2(r.left() + 50.0, r.center().y), Align2::LEFT_CENTER, label, crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::REGULAR), c);
        self.hits.insert("agent_add".into(), r);
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.open_wizard();
            return true;
        }
        false
    }

    /// A switch: shown at once, then the room's agents are read again (an error reads them again too, which puts it back).
    fn deliver(&mut self, room: &str, key: &'static str, id: &str, on: bool) {
        if let Some((r, v)) = self.nav.agents.as_mut().filter(|(r, _)| r == room) {
            let _ = r;
            for list in ["callable", "mine", "personas", "machines"] {
                if let Some(a) = v[list].as_array_mut() {
                    for x in a.iter_mut().filter(|x| x["id"] == id) {
                        x["on"] = json!(on);
                        if !on {
                            x["listening"] = json!(false);
                        }
                    }
                }
            }
        }
        let (rid, target) = (room.to_string(), id.to_string());
        self.person_write("delivery", format!("{room} {key} {id} {on}"), move |pe| {
            pe.api_post(&format!("/api/books/{rid}/delivery"), json!({"on": on, key: target}))
        });
    }

    /// Remove one of your agents from the room (src/agentAdmin.ts removeAgent): its row leaves at once, its runner closes
    /// its terminal; then the room's agents are read again (an error reads them again too, which puts it back).
    fn remove(&mut self, room: &str, id: &str) {
        if let Some((_, v)) = self.nav.agents.as_mut().filter(|(r, _)| r == room) {
            for list in ["callable", "mine", "personas"] {
                if let Some(a) = v[list].as_array_mut() {
                    a.retain(|x| x["id"] != id);
                }
            }
        }
        let (rid, aid) = (room.to_string(), id.to_string());
        self.person_write("agent_remove", format!("{room} {id}"), move |pe| pe.api_delete(&format!("/api/books/{rid}/room-agents/{aid}")));
    }

    /// "Conectar agent" (the web's AgentAddWizard): opens the dialog on its three ways, over a closed popover.
    pub(crate) fn open_wizard(&mut self) {
        self.picker.open = false;
        self.picker.team = false;
        self.picker.wizard = Some(Wizard::default());
    }

    /// The dialog, once a frame while it is open (a modal over the window). `DECO_ADD_AGENT=1|2|edit` holds it open at
    /// that step (2: the first agent of the first computer that has one picked; `other`, the old third step, is 1; edit:
    /// "Editar agent" on the first of your agents), for
    /// screenshots and the bench.
    pub(crate) fn add_wizard(&mut self, ctx: &egui::Context, p: &Palette) {
        let hold = std::env::var("DECO_ADD_AGENT").ok();
        let Some(room) = self.room_id.clone() else { return };
        if hold.is_some() && self.picker.wizard.is_none() {
            self.picker.wizard = Some(Wizard::default());
        }
        let Some(mut w) = self.picker.wizard.take() else { return };
        let me = self.me.clone();
        let v = self.nav.agents.as_ref().filter(|(r, _)| *r == room).map(|(_, v)| v.clone()).unwrap_or(Value::Null);
        let cards = cards(&v);
        let taken: Vec<String> = rows(&v, &me).into_iter().map(|r| r.name).collect();
        if hold.as_deref() == Some("2")
            && w.step == Step::Pick
            && let Some((m, k)) = cards.iter().find_map(|c| c.agents.iter().find(|a| a.ok).map(|a| (c.id.clone(), a.kind)))
        {
            w.choose(m, k, &taken);
        }
        // DECO_ADD_AGENT=edit: "Editar agent" on the first of your agents here
        if hold.as_deref() == Some("edit")
            && w.step == Step::Pick
            && let Some(r) = rows(&v, &me).into_iter().find(|r| r.mine)
        {
            w = Wizard { step: Step::Edit, edit: Some(r.id), name: r.name, focus: true, ..Default::default() };
        }
        let width = (ctx.content_rect().width() - 32.0 - 48.0).clamp(240.0, 464.0);
        let mut close = false;
        let mut add = false;
        let mut way: Option<&'static str> = None;
        let busy = self.nav.busy;
        let copied = self.picker.copied.filter(|(_, t)| t.elapsed() < Duration::from_millis(1500)).map(|(k, _)| k);
        let origin = crate::jobs::origin();
        let setup = setup_command(&origin);
        let copy_label = |k: &str| if copied == Some(k) { format!("✓ {}", tr("Copiado")) } else { tr("Copiar").to_string() };
        // AgentAddWizard: the DS Dialog (glass, scrim, ✕)
        let modal = crate::ds::dialog::Dialog::new("add_agent").width(width + 2.0 * crate::ds::dialog::PAD).show(ctx, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            // the name step: ‹ back to the three ways
            if w.step == Step::Name {
                let (row, _) = ui.allocate_exact_size(vec2(width - 36.0, 28.0), Sense::hover());
                let b = Rect::from_center_size(pos2(row.left() + 8.0, row.center().y), Vec2::splat(28.0));
                let r = ui.interact(b, egui::Id::new("add_agent_back"), Sense::click()).ds_tooltip(tr("Voltar")).on_hover_cursor(egui::CursorIcon::PointingHand);
                if r.hovered() {
                    ui.painter().circle_filled(b.center(), 14.0, p.accent);
                }
                icons::paint(ui.painter(), b, Icon::ChevronLeft, 16.0, p.muted_fg);
                if r.clicked() {
                    w.back();
                }
                ui.add_space(18.0);
            }
            let heading = |ui: &mut egui::Ui, title: &str, desc: &str| {
                ui.add(egui::Label::new(egui::RichText::new(title).size(crate::ds::text::XL2.size).color(p.foreground)).wrap());
                ui.add_space(6.0);
                ui.add(egui::Label::new(egui::RichText::new(desc).size(crate::ds::text::XS.size).color(p.muted_fg)).wrap());
                ui.add_space(16.0);
            };
            match w.step {
                Step::Pick => {
                    heading(ui, tr("Conectar agent"), tr("Ele ouve esta sala e responde quando alguém chama."));
                    // 1. No seu computador: its computers (a click picks the agent → the name), the setup command, the .msi
                    way_card(ui, p, |ui| {
                        let iw = width - 28.0;
                        ui.set_width(iw);
                        ui.spacing_mut().item_spacing = vec2(0.0, 8.0);
                        way_head(ui, iw, Icon::Laptop, tr("No seu computador"), tr("Pelo app deco.chat ou por um comando no terminal."), None, p);
                        for c in &cards {
                            if let Some(k) = computer_row(ui, c, iw, w.open.as_deref() == Some(c.id.as_str()), p) {
                                match k {
                                    Pick::Kind(k) => w.choose(c.id.clone(), k, &taken),
                                    Pick::Toggle => w.open = if w.open.as_deref() == Some(c.id.as_str()) { None } else { Some(c.id.clone()) },
                                }
                            }
                        }
                        if command_box(ui, iw, &setup, &copy_label("setup"), "add_agent_setup", p) {
                            way = Some("computer");
                        }
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            ui.label(egui::RichText::new(tr("Outro computador? Rode o comando nele.")).size(crate::ds::text::XS.size).color(p.muted_fg));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let l = ui.add(egui::Label::new(egui::RichText::new(tr("Windows: baixar .msi")).size(crate::ds::text::XS.size).color(p.muted_fg).underline()).sense(Sense::click()));
                                self.hits.insert("add_agent_msi".into(), l.rect);
                                if l.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    way = Some("msi");
                                }
                            });
                        });
                    });
                    ui.add_space(10.0);
                    // 2. Na nuvem · 3. Numa sessão aberta: one line and a button each
                    let prompt = if copied == Some("prompt") { format!("✓ {}", tr("Copiado")) } else { tr("Copiar prompt").to_string() };
                    for (key, icon, title, line, button) in [
                        ("sandbox", Icon::Cloud, tr("Na nuvem"), tr("Uma máquina por sala, ~US$0,13/h."), tr("Configurar").to_string()),
                        ("once", Icon::Copy, tr("Numa sessão aberta"), tr("Cole num Claude Code já aberto."), prompt),
                    ] {
                        way_card(ui, p, |ui| {
                            let iw = width - 28.0;
                            ui.set_width(iw);
                            if let Some(b) = way_head(ui, iw, icon, title, line, Some(&button), p) {
                                self.hits.insert(format!("add_agent_{key}"), b.rect);
                                if b.clicked() {
                                    way = Some(key);
                                }
                            }
                        });
                        ui.add_space(10.0);
                    }
                    // at the foot: "Fila e status" (agent_queue.rs, web AgentQueue), when there is something to show
                    self.agent_queue(ui, width, p);
                }
                Step::Name => {
                    heading(ui, tr("Dê um nome"), tr("É o @ dele em todas as salas. Ele já começa ligado nesta sala."));
                    let picked = cards.iter().find(|c| c.id == w.machine);
                    let version = picked.and_then(|c| c.agents.iter().find(|a| a.kind == w.kind)).and_then(|a| a.version.clone()).filter(|v| !v.is_empty());
                    // the chip: the agent, its version · the computer
                    let (chip, _) = ui.allocate_exact_size(vec2(width, 36.0), Sense::hover());
                    ui.painter().rect_filled(chip, radius::CONTROL, p.muted);
                    let cy = chip.center().y;
                    logo(ui.painter(), Rect::from_center_size(pos2(chip.left() + 22.0, cy), Vec2::splat(24.0)), &w.kind, false, p);
                    let mut x = chip.left() + 42.0;
                    let put = |ui: &egui::Ui, x: &mut f32, t: &str, font: FontId, c: Color32| {
                        let g = ui.painter().layout_no_wrap(t.into(), font, c);
                        let wd = g.size().x;
                        ui.painter().galley(pos2(*x, cy - g.size().y / 2.0), g, c);
                        *x += wd + 8.0;
                    };
                    put(ui, &mut x, kind_name(&w.kind), crate::md::semibold(crate::ds::text::SM.size), p.foreground);
                    if let Some(v) = &version {
                        put(ui, &mut x, &format!("v{v}"), crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), p.muted_fg);
                    }
                    put(ui, &mut x, "·", crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), p.muted_fg);
                    icons::paint(ui.painter(), Rect::from_center_size(pos2(x + 8.0, cy), Vec2::splat(16.0)), Icon::Laptop, 16.0, p.foreground);
                    x += 24.0;
                    put(ui, &mut x, picked.map_or("", |c| c.name.as_str()), crate::md::semibold(crate::ds::text::SM.size), p.foreground);
                    ui.add_space(16.0);
                    add |= name_field(ui, &mut w, width, p);
                    ui.add_space(16.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let ready = !busy && !w.name.trim().is_empty();
                        let b = ui.add_enabled_ui(ready, |ui| crate::panels::button(ui, if busy { tr("Adicionando…") } else { tr("Adicionar") }, true, p)).inner;
                        self.hits.insert("add_agent_save".into(), b.rect);
                        add |= b.clicked();
                        if ghost(ui, tr("Voltar"), p).clicked() {
                            w.back();
                        }
                    });
                }
                // the pencil of one of your agents (AgentAddWizard `edit`): its name, Salvar
                Step::Edit => {
                    heading(ui, tr("Editar agent"), tr("O nome é o @ dele em todas as salas."));
                    add |= name_field(ui, &mut w, width, p);
                    ui.add_space(16.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let ready = !busy && !w.name.trim().is_empty();
                        let b = ui.add_enabled_ui(ready, |ui| crate::panels::button(ui, tr("Salvar"), true, p)).inner;
                        self.hits.insert("edit_agent_save".into(), b.rect);
                        add |= b.clicked();
                        if ghost(ui, tr("Cancelar"), p).clicked() {
                            close = true;
                        }
                    });
                }
            }
        });
        self.hits.insert("add_agent".into(), modal.rect);
        if modal.close {
            close = true;
        }
        if let Some(key) = way {
            self.connect_way(ctx, key, &room);
        }
        if add && let Some(aid) = w.edit.clone().filter(|_| w.step == Step::Edit) {
            let wanted = w.name.trim().trim_start_matches('@').to_string();
            if !wanted.is_empty() && !busy {
                w.error = None;
                let rid = room.clone();
                self.person_write("agent_rename", format!("{room} {aid}"), move |pe| pe.api_patch(&format!("/api/books/{rid}/room-agents/{aid}"), json!({ "name": wanted })));
            }
        } else if add {
            let wanted = w.name.trim().trim_start_matches('@').to_string();
            if !wanted.is_empty() && !w.machine.is_empty() && !busy {
                w.error = None;
                let body = json!({"machine": w.machine, "kind": w.kind, "name": wanted});
                let rid = room.clone();
                self.person_write("persona", format!("{room} {body}"), move |pe| pe.api_post(&format!("/api/books/{rid}/room-agents"), body));
            }
        }
        if !close || hold.is_some() {
            self.picker.wizard = Some(w);
        }
    }

    /// "Conectar" for this computer: the CLI's login (the menu's "Entrar no deco.chat…"), which opens the browser.
    pub(crate) fn connect_this_computer(&mut self) {
        if let Some(t) = self.tray.as_mut() {
            t.click("login");
        }
    }

    /// "Verificar de novo": this computer's agents checked again here (the doctor, local_agents.rs), and the room's list
    /// read again. The CLI keeps what is installed for an hour (decocms/chat cli `kindsMemo`): when this computer's card
    /// says none and the check now finds one, its core starts again, so the CLI reads them anew.
    pub(crate) fn recheck_agents(&mut self, ctx: &egui::Context, cards: &[Card]) {
        self.local.recheck(ctx);
        self.nav.agents_for = None;
        let here = crate::local_agents::machine_name();
        let empty_here = cards.iter().any(|c| (c.name == here || cards.len() == 1) && c.state == "empty");
        let found = crate::local_agents::detect().iter().any(|l| l.installed);
        if empty_here && found && let Some(t) = self.tray.as_mut() {
            eprintln!("agents: an agent is installed here now; the core starts again to report it");
            t.restart_core();
        }
    }

    /// One of the dialog's ways: copy the setup command, download the Windows installer, open the cloud settings in the
    /// browser, copy the connect prompt.
    fn connect_way(&mut self, ctx: &egui::Context, key: &str, room: &str) {
        let origin = crate::jobs::origin();
        match key {
            "computer" => {
                ctx.copy_text(setup_command(&origin));
                self.picker.copied = Some(("setup", Instant::now()));
            }
            "msi" => {
                let _ = crate::open_url(MSI);
            }
            "sandbox" => {
                let _ = crate::open_url(&format!("{origin}/settings?room={room}#cloud"));
            }
            _ => {
                ctx.copy_text(connect_prompt(&origin, room));
                self.picker.copied = Some(("prompt", Instant::now()));
            }
        }
    }

    /// A write of the picker came back (panels.rs's job loop): read the room's agents again; a new agent closes the form,
    /// an error shows in it (the web's words for 409 and 400).
    pub(crate) fn picker_wrote(&mut self, kind: &str, err: Option<&str>) {
        self.nav.agents_for = None;
        if kind != "persona" && kind != "agent_rename" {
            return;
        }
        match err {
            None => {
                // added: the dialog closes and your list shows it (the web opens its accordion)
                if self.picker.wizard.take().is_some() {
                    self.picker.open = true;
                }
            }
            Some(e) => {
                // "Ligar como @nome" in the Inbox's "Seus agents" (smart_inbox.rs): no wizard to say it
                if self.picker.wizard.is_none() {
                    self.smart.ligar_failed = true;
                }
                if let Some(a) = self.picker.wizard.as_mut() {
                    a.error = Some(
                        if e.contains("already") {
                            tr("Você já tem um agent com esse nome.")
                        } else if e.contains("lowercase") {
                            tr("Use letras minúsculas, números e -.")
                        } else {
                            tr("Não deu certo. Tente de novo.")
                        }
                        .into(),
                    );
                }
            }
        }
    }
}

/// "Entre no Claude Code" and how: the command, then what to type in it.
pub(crate) fn login_words(kind: &str) -> (String, String) {
    let name = kind_name(kind);
    let title = crate::i18n::trf("Entre no {agent}", &[("agent", name)]);
    let how = if kind == "codex" {
        tr("Rode no terminal e siga o login. Depois, Verificar de novo.").to_string()
    } else {
        tr("Rode no terminal e digite /login. Depois, Verificar de novo.").to_string()
    };
    (title, how)
}

/// The dialog's name field (step 2 and "Editar agent"): "Nome", the field with its @, the rule and the error. True
/// when Enter was pressed in it.
fn name_field(ui: &mut egui::Ui, w: &mut Wizard, width: f32, p: &Palette) -> bool {
    ui.label(egui::RichText::new(tr("Nome")).size(crate::ds::text::XS.size).color(p.muted_fg));
    ui.add_space(6.0);
    let id = egui::Id::new("add_agent_name");
    let field = egui::TextEdit::singleline(&mut w.name)
        .id(id)
        .desired_width(width)
        .margin(egui::Margin { left: 28, right: 10, top: 8, bottom: 8 })
        .font(crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::REGULAR));
    let resp = ui.add(field);
    ui.painter().text(pos2(resp.rect.left() + 12.0, resp.rect.center().y), Align2::LEFT_CENTER, "@", FontId::proportional(14.0), p.muted_fg);
    if std::mem::take(&mut w.focus) {
        resp.request_focus();
        if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), id) {
            let end = egui::text::CCursor::new(w.name.chars().count());
            st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), end)));
            st.store(ui.ctx(), id);
        }
    }
    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    ui.add_space(6.0);
    ui.label(egui::RichText::new(tr("Use letras minúsculas, números e -.")).size(crate::ds::text::XS.size).color(p.muted_fg));
    if let Some(e) = &w.error {
        ui.add_space(6.0);
        ui.label(egui::RichText::new(e).size(crate::ds::text::XS.size).color(p.destructive));
    }
    enter
}

/// The setup command "No seu computador" copies (setup.sh installs the app and its CLI on a Mac or Linux).
fn setup_command(origin: &str) -> String {
    format!("curl -fsSL {origin}/setup.sh | sh")
}

/// "Windows: baixar .msi": the newest release's installer (release.yml names it so).
const MSI: &str = "https://github.com/decocms/chat-desktop/releases/latest/download/deco.chat-windows-x86_64.msi";

/// The web's connectPrompt: what "Numa sessão aberta" copies.
pub(crate) fn connect_prompt(origin: &str, room: &str) -> String {
    format!("Read {origin}/llms.txt and set up deco.chat for this project. Room: {origin}/b/{room}")
}

#[derive(Default, Debug, PartialEq, Clone, Copy)]
pub enum Step {
    /// "Conectar agent": the three ways (your computers, the cloud, an open session).
    #[default]
    Pick,
    /// The name of the agent picked on a computer, filled with the next free one.
    Name,
    /// "Editar agent": the name of one of your agents (`Wizard::edit`).
    Edit,
}

/// "Conectar agent" (web agents/AgentAddWizard.svelte): the ways, then the name.
#[derive(Default)]
pub struct Wizard {
    pub step: Step,
    /// The computer whose agents are unfolded (one with more than one agent to pick).
    open: Option<String>,
    machine: String,
    kind: String,
    name: String,
    /// Step 2 just opened: focus the name with it selected.
    focus: bool,
    /// The agent being edited (its id), at `Step::Edit`.
    edit: Option<String>,
    pub error: Option<String>,
}

impl Wizard {
    fn choose(&mut self, machine: String, kind: &str, taken: &[String]) {
        self.machine = machine;
        self.kind = kind.into();
        self.name = free_name(kind, taken);
        self.error = None;
        self.focus = true;
        self.step = Step::Name;
    }
    fn back(&mut self) {
        self.error = None;
        self.step = Step::Pick;
    }
}

/// An agent a computer offers in step 1.
#[derive(Debug, PartialEq)]
pub struct Offer {
    pub kind: &'static str,
    /// Its version ("" when the app does not say), None when it is not installed.
    pub version: Option<String>,
    pub ok: bool,
}

/// A computer's card in step 1 (web agents/wizard.ts `wizardCards`).
#[derive(Debug, PartialEq)]
pub struct Card {
    pub id: String,
    pub name: String,
    pub online: bool,
    pub seen_at: Option<i64>,
    /// "ready", "offline" (the app is not running there) or "empty" (no agent the runner opens is installed).
    pub state: &'static str,
    pub agents: Vec<Offer>,
    /// An older app that does not send its installed agents: Claude is assumed, with a note to update.
    pub old_app: bool,
}

/// One card per computer (no cloud sandboxes), the usable ones first, each group in the server's order.
pub fn cards(v: &Value) -> Vec<Card> {
    let mut out: Vec<Card> = v["machines"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["kind"] != "sandbox")
        .map(|m| {
            let online = m["online"] == true;
            let kinds = m["kinds"].as_object();
            let agents: Vec<Offer> = RUNS
                .iter()
                .map(|&kind| {
                    let version = match kinds {
                        None => (kind == "claude").then(String::new),
                        Some(k) => k.get(kind).and_then(Value::as_str).map(String::from),
                    };
                    Offer { kind, ok: online && version.is_some(), version }
                })
                .collect();
            let state = if !online { "offline" } else if agents.iter().any(|a| a.ok) { "ready" } else { "empty" };
            Card { id: s(&m["id"]), name: machine_name(m["name"].as_str().unwrap_or("")), online, seen_at: m["seen_at"].as_f64().map(|t| t as i64), state, agents, old_app: kinds.is_none() }
        })
        .collect();
    out.sort_by_key(|c| c.state != "ready");
    out
}

/// What a click on a computer's row asks: that agent (its only one, or one of its unfolded rows), or to fold / unfold
/// a computer with more than one.
enum Pick {
    Kind(&'static str),
    Toggle,
}

/// What a computer's row says beside its name: the agents it can open ("Claude Code · Codex"), else why none.
pub fn computer_line(c: &Card) -> String {
    match c.state {
        "offline" => c.seen_at.map_or_else(|| tr("offline").to_string(), |t| format!("{} · {}", tr("offline"), crate::i18n::trf("visto {ago}", &[("ago", &crate::live_ui::ago(t))]))),
        "empty" => tr("nenhum agent instalado").into(),
        _ => c.agents.iter().filter(|a| a.ok).map(|a| kind_name(a.kind)).collect::<Vec<_>>().join(" · "),
    }
}

/// One computer in "No seu computador" (bg-muted, rounded 10, 40 high): laptop + online dot, its name, its agents, ›.
/// One agent: a click picks it. More: a click unfolds a row per agent under it. Offline or none: not clickable, faded.
fn computer_row(ui: &mut egui::Ui, c: &Card, w: f32, open: bool, p: &Palette) -> Option<Pick> {
    let ready: Vec<&Offer> = c.agents.iter().filter(|a| a.ok).collect();
    let usable = !ready.is_empty();
    let (r, resp) = ui.allocate_exact_size(vec2(w, 40.0), if usable { Sense::click() } else { Sense::hover() });
    let fade = |col: Color32| if usable { col } else { theme::mix(p.muted, col, 0.55) };
    ui.painter().rect_filled(r, radius::CONTROL, if usable && resp.hovered() { p.accent } else { p.muted });
    let icon = Rect::from_center_size(pos2(r.left() + 20.0, r.center().y), Vec2::splat(16.0));
    icons::paint(ui.painter(), icon, Icon::Laptop, 16.0, fade(p.muted_fg));
    let at = icon.right_bottom() + vec2(1.0, 0.0);
    ui.painter().circle_filled(at, 5.0, p.muted);
    ui.painter().circle_filled(at, 3.5, if c.online { p.brand } else { p.muted_fg });
    let x = icon.right() + 10.0;
    let right = r.right() - if usable { 34.0 } else { 12.0 };
    // the name keeps at least half the row; the agents' line takes what is left, cut with …
    let line = computer_line(c);
    let lw = ui.painter().layout_no_wrap(line.clone(), crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), p.muted_fg).size().x;
    let mut job = egui::text::LayoutJob::simple_singleline(c.name.clone(), crate::md::semibold(crate::ds::text::SM.size), fade(p.foreground));
    job.wrap = egui::text::TextWrapping::truncate_at_width((right - x - lw - 10.0).max((right - x) / 2.0));
    let gn = ui.fonts_mut(|f| f.layout_job(job));
    let nw = gn.size().x;
    ui.painter().galley(pos2(x, r.center().y - gn.size().y / 2.0), gn, p.foreground);
    let mut job = egui::text::LayoutJob::simple_singleline(line, crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), p.muted_fg);
    job.wrap = egui::text::TextWrapping::truncate_at_width((right - x - nw - 10.0).max(10.0));
    let gs = ui.fonts_mut(|f| f.layout_job(job));
    ui.painter().galley(pos2(x + nw + 10.0, r.center().y - gs.size().y / 2.0), gs, p.muted_fg);
    if usable {
        let chev = if open { Icon::ChevronDown } else { Icon::ChevronRight };
        icons::paint(ui.painter(), Rect::from_center_size(pos2(r.right() - 18.0, r.center().y), Vec2::splat(16.0)), chev, 16.0, p.muted_fg);
    }
    let mut out = None;
    if resp.on_hover_cursor(if usable { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default }).clicked() && usable {
        out = Some(if ready.len() == 1 { Pick::Kind(ready[0].kind) } else { Pick::Toggle });
    }
    if open && ready.len() > 1 {
        for a in ready {
            let (r, resp) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(r, radius::CONTROL, p.accent);
            }
            logo(ui.painter(), Rect::from_center_size(pos2(r.left() + 20.0, r.center().y), Vec2::splat(22.0)), a.kind, false, p);
            ui.painter().text(pos2(r.left() + 40.0, r.center().y), Align2::LEFT_CENTER, kind_name(a.kind), crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::REGULAR), p.foreground);
            let v = a.version.as_deref().filter(|v| !v.is_empty()).map(|v| format!("v{v}")).unwrap_or_default();
            ui.painter().text(pos2(r.right() - 34.0, r.center().y), Align2::RIGHT_CENTER, v, crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), p.muted_fg);
            icons::paint(ui.painter(), Rect::from_center_size(pos2(r.right() - 18.0, r.center().y), Vec2::splat(16.0)), Icon::ChevronRight, 16.0, p.muted_fg);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                out = Some(Pick::Kind(a.kind));
            }
        }
    }
    out
}

/// A way's card (web AgentAddWizard: bg-card, rounded-surface, p-3.5, shadow-edge, its ring the edge's).
fn way_card<R>(ui: &mut egui::Ui, p: &Palette, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
    let edge = crate::ds::elevation::edge(crate::ds::is_dark(ui.ctx()), crate::ds::colors(ui.ctx()));
    crate::ds::elevation::framed(ui, egui::Frame::new().fill(p.card).corner_radius(radius::SURFACE).inner_margin(14.0), radius::SURFACE, &edge, add)
}

/// A way's head: its icon tile (32, bg-muted), its title over its one line, and its button on the right (the response).
fn way_head(ui: &mut egui::Ui, w: f32, icon: Icon, title: &str, line: &str, button: Option<&str>, p: &Palette) -> Option<egui::Response> {
    use crate::ds::button::{Button, Size, Variant};
    // its button: Button secondary sm (web AgentAddWizard)
    let make = |b: &str| Button::new(b).variant(Variant::Secondary).size(Size::Sm).id(egui::Id::new(("way", title)));
    let bw = button.map_or(0.0, |b| make(b).measure(ui).x);
    let (r, _) = ui.allocate_exact_size(vec2(w, 36.0), Sense::hover());
    let tile = Rect::from_min_size(pos2(r.left(), r.center().y - 16.0), Vec2::splat(32.0));
    ui.painter().rect_filled(tile, radius::MD, p.muted);
    icons::paint(ui.painter(), tile, icon, 16.0, p.foreground);
    let right = r.right() - if button.is_some() { bw + 10.0 } else { 0.0 };
    for (t, font, c, y) in [(title, crate::md::semibold(crate::ds::text::SM.size), p.foreground, r.center().y - 9.0), (line, crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), p.muted_fg, r.center().y + 9.0)] {
        let mut job = egui::text::LayoutJob::simple_singleline(t.into(), font, c);
        job.wrap = egui::text::TextWrapping::truncate_at_width((right - tile.right() - 12.0).max(20.0));
        let g = ui.fonts_mut(|f| f.layout_job(job));
        ui.painter().galley(pos2(tile.right() + 12.0, y - g.size().y / 2.0), g, c);
    }
    let label = button?;
    let b = Rect::from_center_size(pos2(r.right() - bw / 2.0, r.center().y), vec2(bw, Size::Sm.height()));
    Some(ui.put(b, make(label)))
}

/// A command in a muted box (monospace, cut with …) with its copy button on the right; true on the button's click.
fn command_box(ui: &mut egui::Ui, w: f32, cmd: &str, label: &str, hit: &str, p: &Palette) -> bool {
    let (r, _) = ui.allocate_exact_size(vec2(w, 40.0), Sense::hover());
    ui.painter().rect_filled(r, radius::CONTROL, p.muted);
    // its copy: Button secondary sm with copy-01 (web AgentAddWizard `cmd`), 6 px from the box's right (pr-1.5)
    let button = crate::ds::button::Button::new(label).variant(crate::ds::button::Variant::Secondary).size(crate::ds::button::Size::Sm).leading(Icon::Copy).id(egui::Id::new(("command_copy", hit)));
    let bs = button.measure(ui);
    let b = Rect::from_center_size(pos2(r.right() - 6.0 - bs.x / 2.0, r.center().y), bs);
    let resp = ui.put(b, button);
    let mut job = egui::text::LayoutJob::simple_singleline(cmd.into(), FontId::monospace(12.0), p.foreground);
    job.wrap = egui::text::TextWrapping::truncate_at_width((b.left() - r.left() - 20.0).max(20.0));
    let gc = ui.fonts_mut(|f| f.layout_job(job));
    ui.painter().galley(pos2(r.left() + 12.0, r.center().y - gc.size().y / 2.0), gc, p.foreground);
    resp.clicked()
}

/// A ghost button (web `<Button variant="ghost">`).
fn ghost(ui: &mut egui::Ui, label: &str, _p: &Palette) -> egui::Response {
    ui.add(crate::ds::button::Button::new(label).variant(crate::ds::button::Variant::Ghost))
}

/// A rounded rectangle's outline, dashed (the web's `border-dashed`): Equipe's "Conectar agent" box.
pub(crate) fn dashed_round(painter: &egui::Painter, r: Rect, radius: f32, stroke: Stroke) {
    let mut pts = vec![];
    for (cx, cy, a0) in [(r.right() - radius, r.top() + radius, -90.0f32), (r.right() - radius, r.bottom() - radius, 0.0), (r.left() + radius, r.bottom() - radius, 90.0), (r.left() + radius, r.top() + radius, 180.0)] {
        for i in 0..=8 {
            let a = (a0 + i as f32 * 90.0 / 8.0).to_radians();
            pts.push(pos2(cx + radius * a.cos(), cy + radius * a.sin()));
        }
    }
    pts.push(pts[0]);
    painter.extend(egui::Shape::dashed_line(&pts, stroke, 4.0, 3.0));
}

/// The web's agentQueue + agentMark "busy": a message of yours (48 h, text, not an agent's) that one of your agents is
/// doing (a `doing` ack and no done / idle / dismissed one).
pub fn busy(room: &crate::api::Room, me: &str, now_ms: i64) -> bool {
    let Some(live) = room.live.as_ref() else { return false };
    room.messages.iter().any(|m| {
        let ts = chrono::DateTime::parse_from_rfc3339(&m.at).map_or(0, |t| t.timestamp_millis());
        if m.by_agent || m.text.is_empty() || crate::person(&m.from).1 != me || ts < now_ms - 48 * 3_600_000 {
            return false;
        }
        let acks: Vec<&str> = live.acks.iter().filter(|a| a.msg_id == m.id && a.email == me).map(|a| a.status.as_str()).collect();
        acks.contains(&"doing") && !acks.iter().any(|s| matches!(*s, "done" | "idle" | "dismissed" | "blocked"))
    })
}

/// Equipe's amber marks: whose agent is doing a line now. (owner email, the agent's @name when its ack says it) for every
/// ack of a recent line (48 h, text, not an agent's) that says `doing` and no done / idle / dismissed / blocked from the
/// same agent; `busy` is the same rule for your own lines and agents.
pub fn working(room: &crate::api::Room, now_ms: i64) -> Vec<(String, Option<String>)> {
    let Some(live) = room.live.as_ref() else { return vec![] };
    let mut out: Vec<(String, Option<String>)> = vec![];
    for m in &room.messages {
        let ts = chrono::DateTime::parse_from_rfc3339(&m.at).map_or(0, |t| t.timestamp_millis());
        if m.by_agent || m.text.is_empty() || ts < now_ms - 48 * 3_600_000 {
            continue;
        }
        let acks: Vec<&crate::live::Ack> = live.acks.iter().filter(|a| a.msg_id == m.id && !a.email.is_empty()).collect();
        for a in acks.iter().filter(|a| a.status == "doing") {
            let same = |b: &&&crate::live::Ack| b.email == a.email && b.agent == a.agent && b.name == a.name;
            let ended = acks.iter().filter(same).any(|b| matches!(b.status.as_str(), "done" | "idle" | "dismissed" | "blocked"));
            let who = (a.email.to_lowercase(), a.name.clone().filter(|n| !n.is_empty()));
            if !ended && !out.contains(&who) {
                out.push(who);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: &str = "ana@example.test";

    /// The words below are pt-BR (the keys): Idioma's choice, not the test machine's language.
    fn pt() {
        crate::i18n::choose(Some("pt"));
    }

    /// One agent of yours: (id, on, listening, online, machine, status).
    type Agent<'a> = (&'a str, bool, bool, bool, &'a str, Option<Value>);

    /// A room's `GET /api/books/<id>/agents` with these agents of yours.
    fn room(agents: &[Agent], machines: Value) -> Value {
        let mine: Vec<Value> = agents
            .iter()
            .map(|(id, on, listening, online, machine, status)| {
                let mut p = json!({"id": id, "name": id, "kind": "claude", "machine": machine, "machine_name": format!("Mac {machine}"),
                    "managed": true, "online": online, "on": on, "listening": listening});
                if let Some(s) = status {
                    p["status"] = s.clone();
                }
                p
            })
            .collect();
        let callable: Vec<Value> = mine
            .iter()
            .map(|p| json!({"id": p["id"], "email": ME, "source": "agent", "name": p["name"], "kind": "claude", "machine": p["machine"], "on": p["on"], "listening": p["listening"]}))
            .collect();
        json!({"mine": mine, "callable": callable, "machines": machines})
    }

    fn one_mac() -> Value {
        json!([{"id": "m1", "name": "Mac m1", "kind": "app", "online": true, "kinds": {"claude": "2.1.0"}}])
    }

    fn st(kind: &str, tone: &str, action: Option<&str>) -> Option<Value> {
        let mut v = json!({"kind": kind, "tone": tone, "needs_you": tone == "bad"});
        if let Some(a) = action {
            v["action"] = json!(a);
        }
        Some(v)
    }

    /// The server's status wins: a switch it left on with a stuck agent says "não reconectou" with one button,
    /// Tentar de novo, and its switch stays on (the intent).
    #[test]
    fn the_servers_status_is_the_line_and_the_one_button() {
        pt();
        let v = room(&[("claude", true, false, true, "m1", st("stuck", "bad", Some("retry")))], one_mac());
        let r = &rows(&v, ME)[0];
        assert!(r.on, "the switch is the intent: on");
        assert_eq!(r.status, Status { kind: Kind::Stuck, tone: Tone::Bad, action: Some(Action::Retry), needs_you: true });
        assert_eq!(r.line, "não reconectou");
        let v = room(&[("claude", true, false, true, "m1", st("login", "bad", Some("login")))], one_mac());
        assert_eq!(rows(&v, ME)[0].line, "pede login");
        assert_eq!(action_label(Action::Login, "Claude Code"), "Fazer login");
        assert_eq!(action_label(Action::Open, "Claude Code"), "Abrir o Claude Code");
        // retrying: amber, no button
        let v = room(&[("claude", true, false, true, "m1", st("retrying", "warn", None))], one_mac());
        let r = &rows(&v, ME)[0];
        assert_eq!((r.status.tone, r.status.action, r.line.as_str()), (Tone::Warn, None, "reconectando…"));
        // listening: its client after the line
        let v = room(&[("claude", true, true, true, "m1", st("listening", "on", None))], one_mac());
        assert_eq!(rows(&v, ME)[0].line, "ouvindo · Claude Code");
    }

    /// No "desligou: …" and no fix any more: an older server's off_reason only says "desligado" (or install when its
    /// computer lacks its client), one short line.
    #[test]
    fn an_older_server_falls_back_to_the_fields_without_red_logs() {
        pt();
        let mut v = room(&[("claude", false, false, true, "m1", None)], one_mac());
        v["mine"][0]["off_reason"] = json!("ended");
        v["mine"][0]["off_detail"] = json!("some screen");
        let r = &rows(&v, ME)[0];
        assert_eq!((r.status.kind, r.line.as_str()), (Kind::Off, "desligado"));
        assert!(!r.line.contains("desligou") && !r.line.contains("caiu"));
        // on, online, not listening yet: opening
        let v = room(&[("claude", true, false, true, "m1", None)], one_mac());
        assert_eq!(rows(&v, ME)[0].status.kind, Kind::Starting);
        assert_eq!(rows(&v, ME)[0].line, "abrindo…");
        // on, its computer offline: asleep, grey
        let v = room(&[("claude", true, false, false, "m1", None)], one_mac());
        assert_eq!(rows(&v, ME)[0].status, Status::of(Kind::Asleep));
        // its computer lacks Claude Code (kinds): install, one button
        let v = room(&[("claude", true, false, true, "m1", None)], json!([{"id": "m1", "name": "PC", "kind": "app", "online": true, "kinds": {"codex": "1"}}]));
        assert_eq!(rows(&v, ME)[0].status.action, Some(Action::Install));
        // switched off by an older server because the client is missing
        let mut v = room(&[("claude", false, false, true, "m1", None)], one_mac());
        v["mine"][0]["off_reason"] = json!("missing");
        assert_eq!(rows(&v, ME)[0].status.kind, Kind::Install);
        // listening
        let v = room(&[("claude", true, true, true, "m1", None)], one_mac());
        assert_eq!(rows(&v, ME)[0].status, Status::of(Kind::Listening));
    }

    /// The computer is named only when you have more than one.
    #[test]
    fn the_computer_is_named_only_with_more_than_one() {
        pt();
        let v = room(&[("claude", true, false, true, "m1", st("login", "bad", Some("login")))], one_mac());
        assert!(!rows(&v, ME)[0].line.contains("Mac m1"));
        let two = json!([{"id": "m1", "name": "Mac m1", "kind": "app", "online": true}, {"id": "m2", "name": "Mac m2", "kind": "app", "online": true}]);
        let v = room(&[("claude", true, false, true, "m1", st("login", "bad", Some("login")))], two);
        assert_eq!(rows(&v, ME)[0].line, "pede login · Mac m1");
        // a sandbox is not a computer of yours
        let sandbox = json!([{"id": "m1", "name": "Mac m1", "kind": "app", "online": true}, {"id": "s1", "name": "box", "kind": "sandbox", "online": true}]);
        let v = room(&[("claude", true, true, true, "m1", None)], sandbox);
        assert_eq!(rows(&v, ME)[0].line, "ouvindo · Claude Code");
    }

    /// The header summary (shared/agentStatus.ts agentStatusSummary).
    #[test]
    fn the_summary_counts_listening_connecting_and_needs_you() {
        pt();
        let s = |k| Status::of(k);
        assert_eq!(summary(&[s(Kind::Off), s(Kind::Off)]), "desligados nesta sala");
        assert_eq!(summary(&[]), "desligados nesta sala");
        assert_eq!(summary(&[s(Kind::Listening), s(Kind::Working), s(Kind::Retrying), s(Kind::Login)]), "2 ouvindo · 1 conectando · 1 precisa de você");
        assert_eq!(summary(&[s(Kind::Asleep), s(Kind::Off)]), "ligados · esperando o computador");
        assert_eq!(summary(&[s(Kind::Starting)]), "1 conectando");
        let v = room(&[("a", true, true, true, "m1", st("listening", "on", None)), ("b", true, false, true, "m1", st("ask", "bad", Some("open")))], one_mac());
        assert_eq!(head_summary(&v, ME), "1 ouvindo · 1 precisa de você");
    }

    /// Every kind has its words in both languages, and a kind or tone this app does not know falls back.
    #[test]
    fn every_kind_has_words_and_unknown_kinds_fall_back() {
        pt();
        use crate::i18n::trf_in;
        for k in [Kind::Listening, Kind::Working, Kind::Starting, Kind::Retrying, Kind::Asleep, Kind::Login, Kind::Ask, Kind::Stuck, Kind::Update, Kind::Install, Kind::Closed, Kind::Off] {
            assert!(!status_line(k, "Codex").is_empty());
            assert_eq!(Status::of(k).needs_you, Status::of(k).tone == Tone::Bad);
        }
        assert_eq!(trf_in(true, "{agent} não instalado", &[("agent", "Codex")]), "Codex not installed");
        assert_eq!(trf_in(true, "computador dormindo", &[]), "computer asleep");
        assert_eq!(Status::parse(&json!({"kind": "dancing", "tone": "on"})), None);
        assert_eq!(Status::parse(&Value::Null), None);
        // the server's tone and action are taken as sent
        assert_eq!(Status::parse(&json!({"kind": "closed", "tone": "bad", "needs_you": true})), Some(Status::of(Kind::Closed)));
    }

    /// Install copies the client's command for its computer's platform; update, the CLI's.
    #[test]
    fn install_and_update_commands() {
        pt();
        assert_eq!(install_command("codex", Some("win32")), "npm i -g @openai/codex");
        assert_eq!(install_command("claude", Some("win32")), "irm https://claude.ai/install.ps1 | iex");
        assert_eq!(install_command("claude", Some("darwin")), "curl -fsSL https://claude.ai/install.sh | bash");
        assert_eq!(UPDATE_COMMAND, "npm i -g @decocms/chat@latest");
    }

    /// The foot's line: a stuck agent that stays on says so in red, never "Abrindo o Claude Code…" for ever.
    #[test]
    fn the_foot_says_what_needs_you() {
        pt();
        let p = crate::theme::LIGHT;
        let v = room(&[("claude", true, false, true, "m1", st("stuck", "bad", Some("retry")))], one_mac());
        assert_eq!(foot(Some(&v), ME, false, &p), ("não reconectou".to_string(), Some(p.destructive)));
        let v = room(&[("claude", true, false, true, "m1", st("retrying", "warn", None))], one_mac());
        assert_eq!(foot(Some(&v), ME, false, &p), ("reconectando…".to_string(), Some(p.warning)));
        // an older server: as before
        let v = room(&[("claude", true, false, true, "m1", None)], one_mac());
        assert_eq!(foot(Some(&v), ME, false, &p).0, "Abrindo o Claude Code…");
    }
}
