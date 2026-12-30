//! The sidebar foot's agent picker, as the web's (agents/AgentFoot.svelte + AgentPersonas.svelte): ⌃⌄ on "Seu agent"
//! opens a popover above the row (w-72, p-1.5, rounded 16, shadow-md). With your agents (personas) it is "Seus agents
//! nesta sala": each one's logo and status dot, @name, "Claude Code · <computer>", and its switch for this room; your
//! hand-opened sessions the same; then "Adicionar agent", which opens its dialog (the web's AgentAddWizard as 1B,
//! Pamela, deco.chat thread 0d4fa0f9): one box with this computer (or the first one that can open an agent), its agent
//! and Trazer → `POST /api/books/<id>/room-agents {machine, kind, name}` with the next free name → "@nome está
//! chegando"; "Usar o Codex", "Outro computador" (the computers that are on, the off ones folded); "Outras formas": the
//! onboarding's prompt (and the Windows .msi) and the cloud's Configurar. Without agents: the room's sandboxes with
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
    /// The agent whose "Atualizar" / "Instalar" just copied its command (the button says Copiado for 1.5 s).
    copied_row: Option<(String, Instant)>,
}

/// One row of the list: an agent of yours (persona) or a session you opened by hand.
#[derive(Debug, PartialEq)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub kind: String,
    /// The switch: its person's intent only (decocms/chat#1589: a drop never turns it off).
    pub on: bool,
    pub listening: bool,
    pub online: bool,
    /// The one short line under the @name (`status_line`): its status, then, while it answers, its client ("sessão"
    /// when opened by hand) and its computer when you have more than one. A row whose name a sandbox took says so.
    pub line: String,
    /// The key the switch sends to /delivery: "agent".
    pub key: &'static str,
    /// One of your agents in the room (`mine`): it can be removed. A session opened by hand cannot.
    pub mine: bool,
    /// Its context use here, 0–100 (the `callable` row's `context`).
    pub ctx: Option<u8>,
    /// Its status (decocms/chat shared/agentStatus.ts, `agent_status`): the dot, the line's tone, the one button.
    pub status: Status,
    /// The command "Atualizar" / "Instalar" copies (agentStatusCommand), for a status with that button.
    pub command: Option<&'static str>,
    /// A sandbox of this room has its name: its line says so, in place of a status.
    pub taken: bool,
}

/// decocms/chat shared/agentStage.ts `AgentStage`: how far an agent that is on got.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Stage {
    Off,
    Sending,
    Opening,
    Starting,
    Waiting,
    Reconnecting,
    Working,
    Listening,
    Failed,
}

/// decocms/chat shared/agentStage.ts `STAGE_WAIT` (ms): how long each stage may take before it failed.
const WAIT_SENDING: i64 = 45_000;
const WAIT_OPENING: i64 = 60_000;
const WAIT_STARTING: i64 = 120_000;
const WAIT_WAITING: i64 = 120_000;
const WAIT_RECONNECTING: i64 = 7 * 60_000;
/// decocms/chat shared/agentStage.ts `RELAUNCH_MAX`: past it the server stops opening a failed agent again until its
/// person turns it on again (or its computer wakes, or it listens).
pub const RELAUNCH_MAX: i64 = 8;

/// decocms/chat shared/agentStage.ts `agentStage`, ported: the stage of one of your agents (a `mine` row of
/// `GET /api/books/<id>/agents`) at `now` (ms), and why it failed. Ages use the server's clock when it is ahead.
pub fn agent_stage(p: &Value, now: i64) -> (Stage, Option<&'static str>) {
    let yes = |k: &str| p[k] == true;
    // a JS truthy number: 0 and null are none
    let at = |k: &str| p[k].as_f64().map(|x| x as i64).filter(|x| *x != 0);
    if !yes("on") {
        return (Stage::Off, None);
    }
    if yes("listening") {
        return (Stage::Listening, None);
    }
    if yes("working") {
        return (Stage::Working, None);
    }
    let server = at("server_now").unwrap_or(0);
    let age = |t: i64| (now - t).max(server - t);
    if at("down_at").is_some_and(|d| age(d) <= WAIT_RECONNECTING) {
        return (Stage::Reconnecting, None);
    }
    let managed = p["managed"] != false;
    // its session stopped: for a runner's agent only a session of this turn on counts
    if yes("ended") && (yes("ran") || !managed) {
        return (Stage::Failed, Some("ended"));
    }
    let sw = at("switched_at").unwrap_or(0);
    if !managed {
        return if sw != 0 && age(sw) <= WAIT_WAITING {
            (Stage::Waiting, None)
        } else {
            (Stage::Failed, Some(if yes("ran") { "ended" } else { "session" }))
        };
    }
    if !yes("online") {
        return (Stage::Failed, Some("offline"));
    }
    if yes("cli_old") {
        return (Stage::Failed, Some("cli"));
    }
    // a stage counts only for the switch's latest turn on
    let started = at("started_at").filter(|t| *t >= sw);
    let got = at("runner_at").filter(|t| *t >= sw);
    if let Some(t) = started {
        return if age(t) > WAIT_STARTING {
            (Stage::Failed, Some(if yes("bound") { "listen" } else if yes("ran") { "ended" } else { "bind" }))
        } else {
            (Stage::Starting, None)
        };
    }
    if let Some(t) = got {
        return if age(t) > WAIT_OPENING { (Stage::Failed, Some("runner")) } else { (Stage::Opening, None) };
    }
    if sw == 0 || age(sw) > WAIT_SENDING { (Stage::Failed, Some("runner")) } else { (Stage::Sending, None) }
}

/// decocms/chat shared/agentStatus.ts `AgentStatusKind`: the status line of one of your agents (Pamela, deco.chat
/// thread 7320b629).
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Kind {
    /// Its own session waits on the room.
    Listening,
    /// Its own session works on a message.
    Working,
    /// Its computer's runner opens it (sending, opening, starting).
    Starting,
    /// A session opened by hand, switched on: the app waits for it to call.
    Waiting,
    /// It dropped (or did not start) and the server opens it again with a growing wait.
    Retrying,
    /// Its computer is offline or its hub dropped (a laptop that sleeps): it comes back on its own.
    Asleep,
    /// The server opened it again RELAUNCH_MAX times and stopped: only its person starts it again.
    Stuck,
    /// Its computer's deco.chat is too old to open it.
    Update,
    /// Its computer does not have its client.
    Install,
    /// A session opened by hand whose terminal closed: no switch, only edit and remove.
    Closed,
    /// Its person turned it off here.
    Off,
}

/// on: it answers (brand dot). wait: the app handles it (amber dot, muted line). off: nothing to do (grey). bad: it
/// needs you (red dot, strong line).
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Tone {
    On,
    Wait,
    Off,
    Bad,
}

/// A row's one button: retry turns it off and on again (a new launch, its relaunches start over); update and install
/// copy the command its computer needs.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Action {
    Retry,
    Update,
    Install,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct Status {
    pub kind: Kind,
    pub tone: Tone,
    pub action: Option<Action>,
}

impl Status {
    pub fn of(kind: Kind) -> Status {
        let tone = match kind {
            Kind::Listening | Kind::Working => Tone::On,
            Kind::Starting | Kind::Waiting | Kind::Retrying => Tone::Wait,
            Kind::Asleep | Kind::Off => Tone::Off,
            Kind::Stuck | Kind::Update | Kind::Install | Kind::Closed => Tone::Bad,
        };
        let action = match kind {
            Kind::Stuck => Some(Action::Retry),
            Kind::Update => Some(Action::Update),
            Kind::Install => Some(Action::Install),
            _ => None,
        };
        Status { kind, tone, action }
    }

    /// It needs its person (agentStatus.ts `needsYou`): the header counts it as "precisa de você", its dot is red and
    /// its line strong.
    pub fn needs_you(&self) -> bool {
        self.tone == Tone::Bad
    }

    /// It opens or reconnects: a spinner before its line (AgentRows `spin`).
    pub fn spins(&self) -> bool {
        matches!(self.kind, Kind::Starting | Kind::Retrying)
    }

    /// Opened by hand and its session is gone: no switch can bring it back (AgentRows `down`), only edit and remove.
    pub fn down(&self) -> bool {
        self.kind == Kind::Closed
    }
}

/// decocms/chat shared/agentStatus.ts `agentStatus`, ported: the status of one of your agents (a `mine` row) at `now`
/// (ms), from its stage and, for a runner's agent that failed since it last listened, the server's optional `retries`
/// and `fail_reason` (older servers send neither).
pub fn agent_status(p: &Value, now: i64) -> Status {
    let (stage, reason) = agent_stage(p, now);
    let managed = p["managed"] != false;
    // opened by hand, its session gone: no switch can bring it back (on: it needs you; off: nothing to do here)
    if !managed && p["bound"] != true && matches!(stage, Stage::Off | Stage::Failed) {
        return if stage == Stage::Off { Status { kind: Kind::Closed, tone: Tone::Off, action: None } } else { Status::of(Kind::Closed) };
    }
    let kind = match stage {
        Stage::Off => Kind::Off,
        Stage::Listening => Kind::Listening,
        Stage::Working => Kind::Working,
        _ if stage == Stage::Reconnecting || reason == Some("offline") => Kind::Asleep,
        _ if reason == Some("cli") => Kind::Update,
        // opened by hand: no runner opens it again; waiting for its session, or its terminal closed
        _ if !managed => {
            if stage == Stage::Waiting {
                Kind::Waiting
            } else {
                Kind::Closed
            }
        }
        _ => {
            let retries = p["retries"].as_f64().map_or(0, |n| n as i64);
            if p["fail_reason"] == "missing" && retries > 0 {
                Kind::Install
            } else if retries > RELAUNCH_MAX {
                Kind::Stuck
            } else if stage == Stage::Failed || retries > 0 {
                Kind::Retrying
            } else {
                Kind::Starting
            }
        }
    };
    Status::of(kind)
}

/// decocms/chat shared/agentStageText.ts `agentStatusText` (pt keys, English in i18n.rs): the line of a status. With
/// `machine` (the row names computers), a status about the computer names it.
pub fn status_text(kind: Kind, agent: &str, machine: Option<&str>) -> String {
    status_text_in(crate::i18n::english(), kind, agent, machine)
}

/// `status_text` in the language `en` picks (tests check both).
pub fn status_text_in(en: bool, kind: Kind, agent: &str, machine: Option<&str>) -> String {
    let named = machine.and_then(|_| match kind {
        Kind::Asleep => Some("{machine} dormindo · volta sozinho"),
        Kind::Update => Some("deco.chat desatualizado em {machine}"),
        Kind::Install => Some("{agent} não instalado em {machine}"),
        _ => None,
    });
    let line = named.unwrap_or(match kind {
        Kind::Listening => "ouvindo",
        Kind::Working => "trabalhando",
        Kind::Starting => "abrindo o {agent}…",
        Kind::Waiting => "esperando a sessão do {agent}…",
        Kind::Retrying => "reconectando sozinho…",
        Kind::Asleep => "computador dormindo · volta sozinho",
        Kind::Stuck => "não conseguiu reconectar",
        Kind::Update => "deco.chat desatualizado",
        Kind::Install => "{agent} não instalado",
        Kind::Closed => "sessão fechada · reabra no terminal",
        Kind::Off => "desligado",
    });
    crate::i18n::trf_in(en, line, &[("agent", agent), ("machine", machine.unwrap_or(""))])
}

/// agentStatusButton: a button's label. "Atualizar" is "Refresh" elsewhere in i18n.rs: here it updates.
pub fn action_label(a: Action) -> String {
    match a {
        Action::Retry => tr("Tentar de novo").into(),
        Action::Update => (if crate::i18n::english() { "Update" } else { "Atualizar" }).into(),
        Action::Install => tr("Instalar").into(),
    }
}

/// agentStatusCommand: what "Atualizar" and "Instalar" copy, the deco.chat CLI or the client for its computer's
/// platform (`fail_detail` of a `missing` report: `win32`, `darwin`, `linux`; none: the macOS/Linux one).
pub fn action_command(a: Action, kind: &str, platform: Option<&str>) -> &'static str {
    match (a, kind) {
        (Action::Retry, _) => "",
        (Action::Update, _) => "npm i -g @decocms/chat@latest",
        (_, "claude") if platform == Some("win32") => "irm https://claude.ai/install.ps1 | iex",
        (_, "claude") => "curl -fsSL https://claude.ai/install.sh | bash",
        (_, "codex") => "npm i -g @openai/codex",
        _ => "",
    }
}

/// agentStatusCounts + agentStatusSummary: the line under "Seus agents", what needs you first ("1 precisa de você ·
/// 1 ouvindo · 1 reconectando"; the sidebar cuts a long line at its end). "desligados nesta sala" only when you turned
/// them all off; None with nothing to count.
pub fn status_summary(all: &[Status]) -> Option<String> {
    status_summary_in(crate::i18n::english(), all)
}

/// `status_summary` in the language `en` picks.
pub fn status_summary_in(en: bool, all: &[Status]) -> Option<String> {
    let n = |f: &dyn Fn(&Status) -> bool| all.iter().filter(|s| f(s)).count();
    let need = n(&|s| s.needs_you());
    let listening = n(&|s| s.tone == Tone::On);
    let opening = n(&|s| matches!(s.kind, Kind::Starting | Kind::Waiting));
    let retrying = n(&|s| s.kind == Kind::Retrying);
    let asleep = n(&|s| s.kind == Kind::Asleep);
    if need + listening + opening + retrying + asleep == 0 {
        return (n(&|s| s.kind == Kind::Off) > 0).then(|| crate::i18n::tr_in(en, "desligados nesta sala").to_string());
    }
    let part = |c: usize, key: &'static str| (c > 0).then(|| crate::i18n::trf_in(en, key, &[("n", &c.to_string())]));
    let parts: Vec<String> = [
        part(need, if need == 1 { "{n} precisa de você" } else { "{n} precisam de você" }),
        part(listening, "{n} ouvindo"),
        part(opening, "{n} abrindo"),
        part(retrying, "{n} reconectando"),
        part(asleep, "{n} dormindo"),
    ]
    .into_iter()
    .flatten()
    .collect();
    Some(parts.join(" · "))
}

/// Name the computer only when you have more than one (Pamela, thread 7320b629; the web also names it on a phone):
/// your agents here are on more than one computer.
fn names_machines(personas: &[Value]) -> bool {
    let mut ids: Vec<&str> = personas.iter().filter_map(|p| p["machine"].as_str().filter(|m| !m.is_empty())).collect();
    ids.sort_unstable();
    ids.dedup();
    ids.len() > 1
}

/// AgentRows' line under the @name: the status, then while it answers its client, "sessão" when opened by hand, and
/// its computer when the rows name computers.
fn status_line(st: Status, kind: &str, managed: bool, machine: Option<&str>) -> String {
    let label = status_text(st.kind, kind_name(kind), machine);
    if st.tone != Tone::On {
        return label;
    }
    let mut rest = vec![kind_name(kind).to_string()];
    if !managed {
        rest.push(tr("sessão").into());
    }
    rest.extend(machine.map(String::from));
    format!("{label} · {}", rest.join(" · "))
}

/// A row's status dot: brand listening, amber the app opens or reconnects it, grey nothing to do, red it needs you.
pub fn row_dot(r: &Row, p: &Palette) -> Color32 {
    tone_color(r.status.tone, p)
}

fn tone_color(t: Tone, p: &Palette) -> Color32 {
    match t {
        Tone::On => p.brand,
        Tone::Wait => p.warning,
        Tone::Off => p.muted_fg,
        Tone::Bad => p.destructive,
    }
}

fn ctx_of(c: &Value) -> Option<u8> {
    let (t, w) = (c["tokens"].as_f64()?, c["window"].as_f64()?);
    (w > 0.0).then(|| (t / w * 100.0).round().clamp(0.0, 100.0) as u8)
}

fn s(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

/// web agents/wizard.ts `openingClient`: the client being opened when every row opening is of one known kind.
fn opening_client(kinds: &[Option<&str>]) -> Option<&'static str> {
    let (first, rest) = kinds.split_first()?;
    let kind = (*first)?;
    let name = KINDS.iter().find(|(id, _)| *id == kind)?.1;
    rest.iter().all(|k| *k == Some(kind)).then_some(name)
}

/// The foot's "opening" line (web roomCopy `footOpening` / `footOpeningAgent`): "Abrindo o Codex…", else "Abrindo seu
/// agent…".
pub(crate) fn opening_text(kinds: &[Option<&str>]) -> String {
    opening_client(kinds).map_or_else(|| tr("Abrindo seu agent…").to_string(), |c| crate::i18n::trf("Abrindo o {client}…", &[("client", c)]))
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
/// your sessions opened by hand. Each with its status now (AgentRows, decocms/chat#1616).
pub fn rows(v: &Value, me: &str) -> Vec<Row> {
    rows_at(v, me, crate::live_ui::now_ms())
}

/// `rows` at `now` (ms): the stages' time limits read it.
pub fn rows_at(v: &Value, me: &str, now: i64) -> Vec<Row> {
    let personas = yours(v);
    let machines = v["machines"].as_array().cloned().unwrap_or_default();
    let named = names_machines(&personas);
    let rows = mine(v, me);
    let mut out: Vec<Row> = rows
        .iter()
        .filter(|r| r["source"] == "agent")
        .filter_map(|r| {
            let p = personas.iter().find(|p| p["id"] == r["id"])?;
            // its row's switch and listening (the @ list's), with its computer's state from `mine` (AgentRows `agents`)
            let mut q = p.clone();
            q["on"] = r["on"].clone();
            q["listening"] = r["listening"].clone();
            let kind = r["kind"].as_str().or(p["kind"].as_str()).unwrap_or("");
            let status = agent_status(&q, now);
            let machine = named.then(|| machine_name(p["machine_name"].as_str().unwrap_or("")));
            Some(Row {
                id: s(&r["id"]),
                name: s(&r["name"]),
                kind: kind.to_string(),
                on: r["on"] == true,
                listening: r["listening"] == true,
                online: p["online"] == true,
                line: status_line(status, kind, p["managed"] != false, machine.as_deref()),
                key: "agent",
                mine: true,
                ctx: ctx_of(&r["context"]),
                command: status.action.filter(|a| *a != Action::Retry).map(|a| action_command(a, kind, p["fail_detail"].as_str())),
                status,
                taken: false,
            })
        })
        .collect();
    for p in &personas {
        if !out.iter().any(|r| r.id == s(&p["id"])) {
            let machine = machine_name(p["machine_name"].as_str().unwrap_or(""));
            out.push(Row {
                id: s(&p["id"]),
                name: s(&p["name"]),
                kind: s(&p["kind"]),
                on: p["on"] == true,
                listening: p["listening"] == true,
                online: p["online"] == true,
                line: [tr("um sandbox desta sala já usa esse nome: renomeie").to_string(), machine].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · "),
                key: "agent",
                mine: true,
                ctx: None,
                status: agent_status(p, now),
                command: None,
                taken: true,
            });
        }
    }
    // a session opened by hand that the server lists apart (older servers): it answers, or the app waits for it
    for r in rows.iter().filter(|r| r["source"] == "session") {
        let m = machines.iter().find(|m| m["id"] == r["machine"]).and_then(|m| m["name"].as_str()).unwrap_or(tr("Computador"));
        let kind = r["kind"].as_str().unwrap_or("");
        let status = Status::of(if r["on"] != true {
            Kind::Off
        } else if r["listening"] == true {
            Kind::Listening
        } else {
            Kind::Waiting
        });
        let machine = named.then(|| machine_name(m));
        out.push(Row {
            id: s(&r["id"]),
            name: s(&r["name"]),
            kind: kind.to_string(),
            on: r["on"] == true,
            listening: r["listening"] == true,
            online: true,
            line: status_line(status, kind, false, machine.as_deref()),
            key: "agent",
            mine: false,
            ctx: ctx_of(&r["context"]),
            status,
            command: None,
            taken: false,
        });
    }
    out
}

/// Your agent's row in this room that acked (web room-scope controller `ownAgentRow`, from `callable`): by its id when
/// the ack has one and the row is an agent, else by its @name. What its switch sends to /delivery (a sandbox by its
/// machine), and whether it is on.
pub fn own_row(v: &Value, me: &str, ack: &crate::live::Ack) -> Option<(&'static str, String, bool)> {
    if me.is_empty() || ack.email != me {
        return None;
    }
    let name = crate::live::agent_of(&ack.name, &ack.who);
    let aid = ack.agent_id.as_deref().filter(|a| !a.is_empty());
    let row = mine(v, me).into_iter().find(|r| match aid {
        Some(a) if r["source"] == "agent" => r["id"] == a,
        _ => r["name"].as_str() == Some(name.as_str()),
    })?;
    let machine = s(&row["machine"]);
    let target = if row["source"] == "sandbox" && !machine.is_empty() { ("machine", machine) } else { ("agent", s(&row["id"])) };
    Some((target.0, target.1, row["on"] == true))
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

/// The row under "Seu agent" at the sidebar's foot (AgentFoot `rowSub`): its line, its dot's colour (None = the dashed
/// tile), strong (one of your agents needs you: the dot is red and the line in the foreground), and whether it is
/// opening Claude Code (main.rs says "desconectado · entre de novo" then, when the agents' login was refused).
#[derive(Debug, PartialEq)]
pub struct Foot {
    pub text: String,
    pub dot: Option<Color32>,
    pub strong: bool,
    pub opening_claude: bool,
}

/// AgentFoot's `foot` state (none / off / working / listening / opening / down / paused).
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum FootState {
    None,
    Off,
    Working,
    Listening,
    Opening,
    Down,
    Paused,
}

/// AgentFoot's `summary` of the foot's state, and that state.
fn foot_summary(v: &Value, me: &str, busy: bool) -> (String, FootState) {
    if empty(v, me) {
        return (tr("não conectado").into(), FootState::None);
    }
    let rows = mine(v, me);
    let personas = yours(v);
    // (on, online, a computer)
    let mut on: Vec<(bool, bool, bool)> = rows
        .iter()
        .filter(|r| r["source"] == "agent")
        .map(|r| (r["on"] == true, personas.iter().find(|p| p["id"] == r["id"]).is_some_and(|p| p["online"] == true), true))
        .collect();
    on.extend(rows.iter().filter(|r| r["source"] == "session" && r["on"] == true).map(|_| (true, true, true)));
    on.extend(listed(v).iter().map(|m| (m["on"] == true, m["online"] == true, m["kind"] != "sandbox")));
    on.retain(|x| x.0);
    let live: Vec<&&Value> = rows.iter().filter(|r| r["listening"] == true && r["process"].is_string()).collect();
    if on.is_empty() {
        return (tr("desligado nesta sala").into(), FootState::Off);
    }
    if !live.is_empty() {
        if busy {
            return (tr("trabalhando").into(), FootState::Working);
        }
        if live.len() > 1 {
            return (crate::i18n::trf("{n} ouvindo", &[("n", &live.len().to_string())]), FootState::Listening);
        }
        let pct = ctx_of(&live[0]["context"]);
        return (pct.map_or_else(|| tr("ouvindo").to_string(), |n| format!("{} · {n}%", tr("ouvindo"))), FootState::Listening);
    }
    // the client being opened (Codex, Claude Code…), from its row's kind; mixed or unknown = "your agent" (web AgentFoot)
    if on.iter().any(|x| x.1) {
        let kinds: Vec<Option<&str>> = rows.iter().filter(|r| r["on"] == true && r["listening"] != true).map(|r| r["kind"].as_str()).collect();
        return (opening_text(&kinds), FootState::Opening);
    }
    if on.iter().any(|x| x.2) { (tr("computador offline").into(), FootState::Down) } else { (tr("pausado").into(), FootState::Paused) }
}

/// AgentFoot's row under "Seu agent" (decocms/chat#1616): one agent says its own status ("reconectando sozinho…"),
/// more say their counts with what needs you first ("1 precisa de você · 1 ouvindo"); listening alone "ouvindo · N%".
pub fn foot(v: Option<&Value>, me: &str, busy: bool, p: &Palette) -> Foot {
    foot_at(v, me, busy, crate::live_ui::now_ms(), p)
}

pub fn foot_at(v: Option<&Value>, me: &str, busy: bool, now: i64, p: &Palette) -> Foot {
    let Some(v) = v else { return Foot { text: tr("não conectado").into(), dot: None, strong: false, opening_claude: false } };
    let (summary, state) = foot_summary(v, me, busy);
    let personas = yours(v);
    let statuses: Vec<Status> = personas.iter().map(|p| agent_status(p, now)).collect();
    let needs = statuses.iter().any(Status::needs_you);
    let only = (statuses.len() == 1).then(|| statuses[0]);
    let opening_claude = state == FootState::Opening && summary == opening_text(&[Some("claude")]);
    let text = if (state == FootState::Listening && only.is_some_and(|s| s.tone == Tone::On)) || state == FootState::Working || statuses.is_empty() {
        summary
    } else if let Some(s) = only.filter(|s| s.kind != Kind::Off) {
        status_text(s.kind, kind_name(personas[0]["kind"].as_str().unwrap_or("claude")), None)
    } else {
        status_summary(&statuses).unwrap_or(summary)
    };
    let dot = match state {
        FootState::None => None,
        _ if needs => Some(p.destructive),
        FootState::Working | FootState::Listening => Some(p.brand),
        FootState::Opening => Some(p.warning),
        // its computer sleeps: it comes back on its own, grey as its rows (Pamela, thread 7320b629)
        FootState::Off | FootState::Down | FootState::Paused => Some(p.muted_fg),
    };
    Foot { text, dot, strong: needs, opening_claude }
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
    /// your row (people.rs `team_agents`): no title, and "Adicionar agent". One code path for every switch of yours.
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
        let mut retried: Option<String> = None;
        if personas {
            if !team {
                title(ui, tr("Seus agents nesta sala"));
            }
            // In Equipe your rows carry the usage the others' rows show (context · N %, its bar, the hover card).
            let usage = if team { crate::people::agent_rows(v, me, me) } else { vec![] };
            for (i, row) in rows(v, me).iter().enumerate() {
                let u = usage.iter().find(|a| a.name.as_deref() == Some(row.name.as_str()));
                let ctx = u.and_then(|a| a.ctx);
                // AgentRows: the name and the switch, the status on the whole width under it, the one button on its own
                // line
                let action = row.status.action.filter(|_| !row.taken);
                let (r, _) = ui.allocate_exact_size(vec2(w, 44.0 + if action.is_some() { 30.0 } else { 0.0 } + if ctx.is_some() { 6.0 } else { 0.0 }), Sense::hover());
                let cy = r.top() + 22.0;
                let hot = ui.rect_contains_pointer(r);
                if hot {
                    ui.painter().rect_filled(r, radius::MD, p.accent);
                }
                let tile = Rect::from_center_size(pos2(r.left() + 24.0, cy), Vec2::splat(32.0));
                logo(ui.painter(), tile, &row.kind, !row.on, p);
                let c = row_dot(row, p);
                dot(ui.painter(), tile, c, p);
                let down = row.status.down();
                // the switch, pencil and trash on the name's line: the status under it takes the row's whole width
                let sw = Rect::from_min_size(pos2(r.right() - 4.0 - 32.0, cy - 8.0 - 9.0), vec2(32.0, 18.0));
                let fg = if row.on { p.foreground } else { p.muted_fg };
                // The trash (AgentRows.svelte): on the row's hover, left of its switch; every agent of yours here. A
                // session closed by hand has no switch: its pencil and trash stay, where the switch was.
                let trash = if down { Rect::from_center_size(pos2(sw.right() - 12.0, sw.center().y), Vec2::splat(24.0)) } else { Rect::from_center_size(pos2(sw.left() - 18.0, sw.center().y), Vec2::splat(24.0)) };
                // its pencil, left of the trash: "Editar agent" (AgentAddWizard `edit`: the name)
                let pencil = trash.translate(vec2(-26.0, 0.0));
                let removable = (hot || down) && writes && row.mine;
                let right = if removable { pencil.left() - 4.0 } else if down { r.right() - 8.0 } else { sw.left() - 8.0 };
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
                let x = tile.right() + 10.0;
                let mut job = egui::text::LayoutJob::simple_singleline(format!("@{}", row.name), crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::MEDIUM), fg);
                job.wrap = egui::text::TextWrapping::truncate_at_width((right - x).max(10.0));
                let g = ui.fonts_mut(|f| f.layout_job(job));
                ui.painter().galley(pos2(x, cy - 8.0 - g.size().y / 2.0), g, fg);
                // its status under the name, on the row's whole width: one line cut with …, its full text on
                // hover; muted while the app handles it, strong only when it needs you; a spinner while it opens or
                // reconnects
                let bad = row.status.needs_you() && !row.taken;
                let (line_c, weight) = if bad || row.taken { (p.foreground, if bad { crate::ds::weight::MEDIUM } else { crate::ds::weight::REGULAR }) } else { (p.muted_fg, crate::ds::weight::REGULAR) };
                let line_right = r.right() - 8.0;
                let mut lx = x;
                if row.status.spins() && !row.taken {
                    let reduced = crate::ds::motion::reduce_motion();
                    crate::ds::spinner::paint(ui.painter(), pos2(lx + 5.0, cy + 10.0), 10.0, p.muted_fg, crate::ds::spinner::angle(ui.input(|i| i.time), reduced));
                    crate::ds::motion::loop_frame(ui.ctx());
                    lx += 14.0;
                }
                let mut job = egui::text::LayoutJob::simple_singleline(row.line.clone(), crate::ds::font(crate::ds::text::XS.size, weight), line_c);
                job.wrap = egui::text::TextWrapping::truncate_at_width((line_right - lx).max(10.0));
                let g = ui.fonts_mut(|f| f.layout_job(job));
                let line_r = Rect::from_min_size(pos2(lx, cy + 10.0 - g.size().y / 2.0), g.size());
                ui.painter().galley(line_r.min, g, line_c);
                if i == 0 {
                    self.hits.insert("agent_status".into(), line_r);
                }
                ui.interact(line_r, egui::Id::new(("agent_status", &row.id)), Sense::hover()).ds_tooltip(&row.line);
                if let Some(n) = ctx {
                    crate::people::meter(ui.painter(), Rect::from_min_max(pos2(x, r.bottom() - 7.0), pos2(sw.right(), r.bottom() - 3.0)), n, p);
                }
                if let (Some(a), true) = (u, hot) {
                    self.agent_card(ui.ctx(), r, a, tr("você"), p);
                }
                if !down {
                    crate::people::switch(ui.painter(), sw, row.on, writes, p);
                    let b = ui.interact(sw, egui::Id::new(("agent_switch", &row.id)), if writes { Sense::click() } else { Sense::hover() });
                    if i == 0 {
                        self.hits.insert("agent_switch".into(), sw);
                    }
                    if b.ds_tooltip(crate::i18n::trf("{name} nesta sala", &[("name", &format!("@{}", row.name))])).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        switched = Some((row.key, row.id.clone(), !row.on));
                    }
                }
                // the one button, only when you must act: "Tentar de novo" turns it off and on again, "Atualizar" and
                // "Instalar" copy the command its computer needs
                if let Some(a) = action {
                    let copied = self.picker.copied_row.as_ref().is_some_and(|(id, t)| *id == row.id && t.elapsed() < Duration::from_millis(1500));
                    let label = if copied { tr("Copiado").to_string() } else { action_label(a) };
                    let mut b = crate::ds::button::Button::new(label).variant(crate::ds::button::Variant::Outline).size(crate::ds::button::Size::Xs).enabled(a != Action::Retry || writes);
                    if let Some(cmd) = row.command.filter(|c| !c.is_empty()) {
                        b = b.tooltip(crate::i18n::trf("Copia o comando: {command}", &[("command", cmd)]));
                    }
                    let size = b.measure(ui);
                    let br = Rect::from_min_size(pos2(x, cy + 22.0), size);
                    if i == 0 {
                        self.hits.insert("agent_action".into(), br);
                    }
                    if ui.put(br, b).clicked() {
                        match (a, row.command) {
                            (Action::Retry, _) => retried = Some(row.id.clone()),
                            (_, Some(cmd)) => {
                                ui.ctx().copy_text(cmd.to_string());
                                self.picker.copied_row = Some((row.id.clone(), Instant::now()));
                            }
                            _ => {}
                        }
                    }
                    if copied {
                        ui.ctx().request_repaint_after(Duration::from_millis(200));
                    }
                }
            }
            if self.add_row(ui, w, tr("Adicionar agent"), p) {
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
        // no agent of yours: the row to the dialog, under the sandboxes ("Adicionar outro") or alone
        if !personas && self.add_row(ui, w, tr(if empty { "Adicionar agent" } else { "Adicionar outro" }), p) {
            return;
        }
        if let Some((key, id, on)) = switched {
            self.deliver(room, key, &id, on);
        }
        if let Some(id) = removed {
            self.remove(room, &id);
        }
        if let Some(id) = retried {
            self.retry(room, &id);
        }
        if let Some((id, name)) = edited {
            self.open_edit(id, name);
        }
    }

    /// "Editar agent" (web AgentRows' pencil → AgentAddWizard `edit`): the dialog at the agent's name, over a closed
    /// popover.
    fn open_edit(&mut self, id: String, name: String) {
        self.picker.open = false;
        self.picker.team = false;
        self.picker.wizard = Some(Wizard { step: Step::Edit, edit: Some(id), was: name.clone(), name, focus: true, ..Default::default() });
    }

    /// The list's last row: + and its label; a click opens "Adicionar agent" (true: the caller stops drawing).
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

    /// "Ligar <agent>" under your request that an agent of yours stopped on (live_ui `ResumeAct::TurnOn`): the same
    /// switch as its row in "Seus agents", on.
    pub(crate) fn turn_on_agent(&mut self, ack: &crate::live::Ack) {
        let (Some(room), me) = (self.room_id.clone(), self.me_email()) else { return };
        if !self.live || self.nav.busy {
            return;
        }
        let row = self.nav.agents.as_ref().filter(|(r, _)| *r == room).and_then(|(_, v)| own_row(v, &me, ack));
        if let Some((key, id, false)) = row {
            self.deliver(&room, key, &id, true);
        }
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

    /// "Tentar de novo" (AgentFoot `retry`): off and on again, a new launch (decocms/chat src/seatSwitch.ts): its runner
    /// opens it fresh and its relaunches start over. Both in one write, in order; then the room's agents are read again.
    fn retry(&mut self, room: &str, id: &str) {
        let (rid, target) = (room.to_string(), id.to_string());
        self.person_write("delivery", format!("{room} agent {id} retry"), move |pe| {
            pe.api_post(&format!("/api/books/{rid}/delivery"), json!({"on": false, "agent": target}))?;
            pe.api_post(&format!("/api/books/{rid}/delivery"), json!({"on": true, "agent": target}))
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

    /// "Adicionar agent" (the web's AgentAddWizard): opens the dialog on its three ways, over a closed popover.
    pub(crate) fn open_wizard(&mut self) {
        self.picker.open = false;
        self.picker.team = false;
        self.picker.wizard = Some(Wizard::default());
    }

    /// The dialog, once a frame while it is open (a modal over the window), from `overlays` (panels.rs): every place
    /// that opens it (the foot, Equipe's "+ Adicionar agent", the Inbox) gets it, with the sidebar closed too (the foot
    /// is not drawn then). `DECO_ADD_AGENT=1|2|edit` holds it open at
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
        // DECO_ADD_AGENT=list|off|sheet|cloud|bringing|failed|arrived: that state of 1B, for the prints (once)
        if let Some(h) = hold.as_deref().filter(|_| w.step == Step::Pick && w.bringing.is_empty() && w.failed.is_empty()) {
            let first = cards.iter().find_map(|c| c.agents.iter().find(|a| a.ok).map(|a| (c.id.clone(), a.kind)));
            match (h, first) {
                ("list", _) => w.step = Step::List,
                ("off", _) => (w.step, w.show_off) = (Step::List, true),
                ("sheet", _) => w.step = Step::Sheet,
                ("cloud", _) => w.step = Step::Cloud,
                ("bringing", Some((m, k))) => w.bring(m, k, &taken),
                ("failed", Some((m, k))) => {
                    w.bring(m, k, &taken);
                    w.bringing.clear();
                    w.failed = w.machine.clone();
                    w.error = Some(tr("Não deu para salvar o agent.").into());
                }
                ("arrived", Some((m, k))) => {
                    w.bring(m, k, &taken);
                    w.bringing.clear();
                    w.step = Step::Arrived;
                }
                _ => {}
            }
        }
        // DECO_ADD_AGENT=edit: "Editar agent" on the first of your agents here
        if hold.as_deref() == Some("edit")
            && w.step == Step::Pick
            && let Some(r) = rows(&v, &me).into_iter().find(|r| r.mine)
        {
            w = Wizard { step: Step::Edit, edit: Some(r.id), was: r.name.clone(), name: r.name, focus: true, ..Default::default() };
        }
        // the repo folder (AgentAddWizard `local`): when the picked computer, or the edited agent's, is this one (its
        // runner answers /where), the room's folder here, filled once from the runner's answer
        let editing = w.edit.as_deref().and_then(|id| v["mine"].as_array()?.iter().find(|x| x["id"] == id)).cloned();
        let machine = match w.step {
            Step::Edit => editing.as_ref().and_then(|x| x["machine"].as_str()).unwrap_or_default().to_string(),
            _ => String::new(),
        };
        // an agent opened by hand in a terminal: the runner did not open it, so it does not reopen it
        let hand = w.step == Step::Edit && editing.as_ref().is_some_and(|x| x["managed"] != true);
        let wh = (w.step == Step::Edit).then(|| crate::runner::where_for(ctx, &room, &self.room_title())).flatten();
        let local = wh.as_ref().filter(|x| x.folder.is_some() && crate::runner::on_this_computer(x, &machine, &self.me_email()));
        if let Some(x) = local
            && !w.filled
        {
            w.folder = if w.step == Step::Edit { crate::runner::path(x, None) } else { crate::runner::prefill(x) };
            w.filled = true;
        }
        // a folder save answered: a refusal shows under the field; saved, the add or the rename goes on
        if let Some((rx, restart)) = w.saving.take() {
            match rx.try_recv() {
                Err(std::sync::mpsc::TryRecvError::Empty) => w.saving = Some((rx, restart)),
                Err(_) => w.folder_error = Some(crate::runner::error_text("failed")),
                Ok(crate::runner::Saved::Refused { code, profile }) => {
                    if !restart {
                        w.sent = Default::default(); // nothing was saved
                    }
                    if profile {
                        w.profile_error = Some(crate::runner::profile_error_text(&code));
                    } else {
                        w.folder_error = Some(crate::runner::error_text(&code));
                    }
                }
                Ok(crate::runner::Saved::Ok { folder, running }) => {
                    crate::runner::forget(&room);
                    if restart {
                        self.picker.wizard = None;
                        return;
                    }
                    w.saved = Some(w.folder.trim().to_string());
                    w.running = running && !hand && w.step == Step::Edit;
                    if let (Some(x), Some(folder)) = (local, &folder) {
                        w.folder = crate::runner::path(x, Some(folder));
                        w.saved = Some(w.folder.clone());
                    }
                    // the runner's answer to the next /where shows it
                    w.profile = None;
                    w.resume = true;
                }
            }
        }
        let width = (ctx.content_rect().width() - 32.0 - 48.0).clamp(240.0, 464.0);
        let mut close = false;
        let mut add = false;
        let mut way: Option<&'static str> = None;
        let mut bring: Option<(String, &'static str)> = None;
        let mut recheck = false;
        let mut connect = false;
        let busy = self.nav.busy;
        let copied = self.picker.copied.filter(|(_, t)| t.elapsed() < Duration::from_millis(1500)).map(|(k, _)| k);
        // the onboarding's prompt (web PromptLine, Pamela, thread 84a670d1): the AI installs and connects everything
        let prompt = self.in_app_prompt(Some(room.as_str()));
        let prompt_label = if copied == Some("prompt") { format!("✓ {}", tr("Copiado")) } else { tr("Copiar prompt").to_string() };
        // AgentAddWizard: the DS Dialog (glass, scrim, ✕)
        let modal = crate::ds::dialog::Dialog::new("add_agent").width(width + 2.0 * crate::ds::dialog::PAD).show(ctx, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            // the other ways and the list: ‹ back to the box, on its own line over the title
            if matches!(w.step, Step::List | Step::Sheet | Step::Cloud) {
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
                    heading(ui, tr("Trazer seu agent pra esta sala"), tr("Ele ouve esta sala e responde quando alguém chama."));
                    let iw = width - 28.0;
                    let here = crate::local_agents::machine_name();
                    let ready: Vec<&Card> = cards.iter().filter(|c| c.state == "ready").collect();
                    // the box: this computer when it can open an agent, else the first one that can
                    let hero = ready.iter().find(|c| c.name == here).or(ready.first()).copied();
                    if let Some(c) = hero {
                        let kinds: Vec<&'static str> = c.agents.iter().filter(|a| a.ok).map(|a| a.kind).collect();
                        let kind = w.swap.filter(|k| kinds.contains(k)).unwrap_or(kinds[0]);
                        let at = if c.name == here { tr("neste computador").to_string() } else { crate::i18n::trf("em {machine}", &[("machine", &c.name)]) };
                        let line = format!("{} · {at} · online", kind_name(kind));
                        let label = if w.bringing == c.id { tr("Trazendo") } else if w.failed == c.id { tr("Tentar de novo") } else { tr("Trazer") };
                        way_card(ui, p, |ui| {
                            ui.set_width(iw);
                            let b = bring_head(ui, iw, kind, &format!("@{}", free_name(kind, &taken)), &line, label, w.bringing.is_empty() && !busy, p);
                            self.hits.insert("add_agent_bring".into(), b.rect);
                            if b.clicked() {
                                bring = Some((c.id.clone(), kind));
                            }
                        });
                        ui.add_space(8.0);
                        if let Some(e) = w.error.as_deref().filter(|_| w.failed == c.id) {
                            note(ui, e, p.bad, iw);
                        } else if w.bringing == c.id {
                            note(ui, &crate::i18n::trf("Ligando em {machine}. Leva uns segundos; pode fechar.", &[("machine", &c.name)]), p.muted_fg, iw);
                        }
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 14.0;
                            if let Some(other) = kinds.iter().find(|k| **k != kind)
                                && link(ui, &crate::i18n::trf("Usar o {agent}", &[("agent", kind_name(other))]), "add_agent_swap", &mut self.hits)
                            {
                                w.swap = Some(other);
                            }
                            if cards.len() > 1 && link(ui, tr("Outro computador"), "add_agent_other", &mut self.hits) {
                                w.error = None;
                                w.step = Step::List;
                            }
                        });
                    } else {
                        // no computer can open an agent: the box says why (Falta a IA, the app closed, not connected)
                        let empty = cards.iter().find(|c| c.state == "empty" && c.name == here).or(cards.iter().find(|c| c.state == "empty"));
                        let off = cards.iter().find(|c| c.state == "offline");
                        way_card(ui, p, |ui| {
                            ui.set_width(iw);
                            let b = if let Some(c) = empty {
                                let t = if c.name == here { tr("Falta a IA neste computador").to_string() } else { crate::i18n::trf("Falta a IA em {machine}", &[("machine", &c.name)]) };
                                way_head(ui, iw, Icon::Laptop, &t, tr("Não achamos o Claude Code nem o Codex"), Some(tr("Verificar de novo")), p)
                            } else if let Some(c) = off {
                                way_head(ui, iw, Icon::Laptop, tr("Abra o app deco.chat no seu computador"), &computer_line(c), None, p)
                            } else {
                                way_head(ui, iw, Icon::Laptop, tr("Conecte este computador"), tr("Entre no deco.chat aqui e ele abre o seu agent."), Some(tr("Conectar")), p)
                            };
                            if let Some(b) = b {
                                self.hits.insert("add_agent_none".into(), b.rect);
                                if b.clicked() {
                                    if empty.is_some() { recheck = true } else { connect = true }
                                }
                            }
                        });
                        ui.add_space(8.0);
                        if empty.is_some() {
                            note(ui, tr("Instale o Claude Code ou o Codex e ele aparece aqui."), p.muted_fg, iw);
                        } else if off.is_some() {
                            waiting(ui, tr("Quando ele abrir, o Trazer aparece aqui."), iw, p);
                        }
                    }
                    ui.add_space(14.0);
                    ui.label(egui::RichText::new(tr("Outras formas")).size(crate::ds::text::XS.size).color(p.muted_fg));
                    ui.add_space(6.0);
                    if path_card(ui, iw, Icon::Copy, tr("Em outro computador"), tr("Copie um prompt e cole na IA de lá"), "add_agent_sheet", &mut self.hits, p) {
                        w.step = Step::Sheet;
                    }
                    ui.add_space(8.0);
                    if path_card(ui, iw, Icon::Cloud, tr("Na nuvem"), tr("Sem computador ligado · ~US$0,13/h"), "add_agent_cloud", &mut self.hits, p) {
                        w.step = Step::Cloud;
                    }
                    ui.add_space(10.0);
                    // at the foot: "Fila e status" (agent_queue.rs, web AgentQueue), when there is something to show
                    self.agent_queue(ui, width, p);
                }
                Step::List => {
                    heading(ui, tr("Escolha o computador"), tr("O agent roda no computador, não aqui."));
                    ui.spacing_mut().item_spacing = vec2(0.0, 6.0);
                    for c in cards.iter().filter(|c| c.state != "offline") {
                        let kind = c.agents.iter().find(|a| a.ok).map(|a| a.kind);
                        let label = if w.bringing == c.id { tr("Trazendo") } else if w.failed == c.id { tr("Tentar de novo") } else { tr("Trazer") };
                        if let Some(b) = machine_row(ui, c, width, kind.map(|_| label), w.bringing.is_empty() && !busy, p) {
                            self.hits.insert(format!("add_agent_row_{}", c.id), b.rect);
                            if b.clicked() && let Some(k) = kind {
                                bring = Some((c.id.clone(), k));
                            }
                        }
                    }
                    if let Some(e) = w.error.as_deref().filter(|_| !w.failed.is_empty()) {
                        note(ui, e, p.bad, width);
                    }
                    let off: Vec<&Card> = cards.iter().filter(|c| c.state == "offline").collect();
                    if !off.is_empty() {
                        let chev = if w.show_off { Icon::ChevronDown } else { Icon::ChevronRight };
                        let t = crate::i18n::trf("{n} desligados", &[("n", &off.len().to_string())]);
                        let (r, resp) = ui.allocate_exact_size(vec2(width, 28.0), Sense::click());
                        icons::paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 8.0, r.center().y), Vec2::splat(14.0)), chev, 14.0, p.muted_fg);
                        ui.painter().text(pos2(r.left() + 22.0, r.center().y), Align2::LEFT_CENTER, t, crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), p.muted_fg);
                        self.hits.insert("add_agent_off".into(), r);
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            w.show_off = !w.show_off;
                        }
                        if w.show_off {
                            for c in off {
                                machine_row(ui, c, width, None, false, p);
                            }
                        }
                    }
                }
                Step::Sheet => {
                    heading(ui, tr("Conectar seu agent"), tr("Cole este prompt na IA do outro computador: ela instala, entra nesta sala e fica ouvindo."));
                    if prompt_box(ui, width, &prompt, &prompt_label, p, &mut self.hits) {
                        way = Some("prompt");
                    }
                    ui.add_space(12.0);
                    for (i, t) in [tr("Abra o Claude Code ou o Codex no outro computador."), tr("Cole o prompt."), tr("Quando o deco.chat abrir no navegador, clique em Permitir.")].iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            ui.label(egui::RichText::new((i + 1).to_string()).size(crate::ds::text::XS.size).color(p.muted_fg));
                            ui.label(egui::RichText::new(*t).size(crate::ds::text::SM.size).color(p.foreground));
                        });
                        ui.add_space(8.0);
                    }
                    ui.add_space(4.0);
                    waiting(ui, tr("Esperando seu agent… pode fechar, eu aviso quando ele chegar."), width, p);
                    ui.add_space(6.0);
                    if link(ui, tr("Windows: baixar .msi"), "add_agent_msi", &mut self.hits) {
                        way = Some("msi");
                    }
                }
                Step::Cloud => {
                    heading(ui, tr("Na nuvem"), tr("Uma máquina só pra esta sala. Roda com o seu computador desligado."));
                    way_card(ui, p, |ui| {
                        ui.set_width(width - 28.0);
                        ui.spacing_mut().item_spacing = vec2(0.0, 8.0);
                        for t in [tr("Pago por hora: cerca de US$0,13, na sua conta do freestyle.sh."), tr("Pede a chave do freestyle.sh e o login do Claude uma vez.")] {
                            ui.add(egui::Label::new(egui::RichText::new(t).size(crate::ds::text::SM.size).color(p.foreground)).wrap());
                        }
                    });
                    ui.add_space(16.0);
                    ui.allocate_ui_with_layout(vec2(width, 32.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let b = crate::panels::button(ui, tr("Configurar a nuvem"), true, p);
                        self.hits.insert("add_agent_sandbox".into(), b.rect);
                        if b.clicked() {
                            way = Some("sandbox");
                        }
                    });
                }
                Step::Arrived => {
                    let name = format!("@{}", w.name);
                    heading(ui, &crate::i18n::trf("{name} está chegando", &[("name", &name)]), &crate::i18n::trf("Ele está abrindo no computador e começa ouvindo esta sala. Chame com {name}.", &[("name", &name)]));
                    let machine = cards.iter().find(|c| c.id == w.machine).map_or(String::new(), |c| c.name.clone());
                    way_card(ui, p, |ui| {
                        let iw = width - 28.0;
                        ui.set_width(iw);
                        let line = format!("{} · {}", kind_name(&w.kind), crate::i18n::trf("em {machine}", &[("machine", &machine)]));
                        agent_head(ui, iw, &w.kind, &name, &line, p);
                    });
                    ui.add_space(8.0);
                    if link(ui, tr("Ver onde ele roda"), "add_agent_where", &mut self.hits) {
                        w.show_where = !w.show_where;
                    }
                    if w.show_where {
                        ui.add_space(6.0);
                        note(ui, &crate::i18n::trf("O app deco.chat abriu o agent num terminal em {machine}.", &[("machine", &machine)]), p.muted_fg, width);
                    }
                    ui.add_space(16.0);
                    ui.allocate_ui_with_layout(vec2(width, 32.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let b = crate::panels::button(ui, tr("Fechar"), true, p);
                        self.hits.insert("add_agent_done".into(), b.rect);
                        if b.clicked() {
                            close = true;
                            self.picker.open = true;
                        }
                    });
                }
                // the pencil of one of your agents (AgentAddWizard `edit`): its name, Salvar
                Step::Edit => {
                    heading(ui, tr("Editar agent"), tr("O nome é o @ dele em todas as salas."));
                    // its picture left of the name (AgentAddWizard `data-agent-picture`): the tile opens the file
                    // picker, the trash removes it
                    let kind = editing.as_ref().and_then(|x| x["kind"].as_str()).unwrap_or_default().to_string();
                    let version = editing.as_ref().and_then(|x| x["avatar"].as_f64()).filter(|v| *v > 0.0).map(|v| v as u64);
                    let aid = w.edit.clone().unwrap_or_default();
                    let path = version.map(|v| crate::api::agent_avatar_path(&room, &aid, Some(v)));
                    let pic_busy = busy || w.saving.is_some();
                    let (enter, pic) = name_field(ui, &mut w, width, Some(Picture { kind: &kind, path: path.as_deref(), busy: pic_busy }), p);
                    add |= enter;
                    if let Some(pic) = pic {
                        self.agent_picture(&mut w, &room, &aid, pic);
                    }
                    if let Some(x) = local {
                        ui.add_space(16.0);
                        self.hits.extend(folder_field(ui, &mut w, x, width, hand, p));
                        if kind == "claude" && !hand {
                            self.hits.extend(profile_field(ui, &mut w, x, width, p));
                        }
                    }
                    // the runner's agent runs in another folder: "Religar nessa pasta" (POST /folder with restart)
                    if w.running {
                        let (says, again) = match w.sent.profile {
                            None => (tr("O agent está ligado em outra pasta."), tr("Religar nessa pasta")),
                            Some(_) => (tr("O agent está ligado com a pasta ou o perfil de antes."), tr("Religar agora")),
                        };
                        ui.add_space(12.0);
                        egui::Frame::new().fill(p.muted).corner_radius(radius::CONTROL).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
                            ui.set_width(width - 20.0);
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(says).size(crate::ds::text::XS.size).color(p.foreground));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let b = crate::ds::button::Button::new(again).variant(crate::ds::button::Variant::Outline).size(crate::ds::button::Size::Xs).show(ui);
                                    self.hits.insert("folder_restart".into(), b.rect);
                                    if b.clicked() && w.saving.is_none() {
                                        w.folder_error = None;
                                        w.profile_error = None;
                                        w.saving = Some((save_in_background(&room, &w.sent, true), true));
                                    }
                                });
                            });
                        });
                    }
                    ui.add_space(16.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let busy = busy || w.saving.is_some();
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
        if recheck {
            self.recheck_agents(ctx, &cards);
        }
        if connect {
            self.connect_this_computer();
        }
        // Trazer: added at once with the next free name (`POST room-agents`); its answer moves on (picker_wrote)
        if let Some((m, k)) = bring.filter(|_| !busy && w.bringing.is_empty()) {
            w.bring(m, k, &taken);
            let body = json!({"machine": w.machine, "kind": w.kind, "name": w.name});
            let rid = room.clone();
            self.person_write("persona", format!("{room} {body}"), move |pe| pe.api_post(&format!("/api/books/{rid}/room-agents"), body));
        }
        add |= std::mem::take(&mut w.resume);
        // a changed folder or profile first (a refusal stops here), so the runner opens the agent with it (AgentAddWizard
        // saveHere)
        let change = local.map(|x| w.change(x)).unwrap_or_default();
        if add && !change.is_empty() {
            if w.saving.is_none() && !busy && !w.name.trim().is_empty() {
                w.folder_error = None;
                w.profile_error = None;
                w.running = false;
                w.saving = Some((save_in_background(&room, &change, false), false));
                w.sent = crate::runner::Change { path: change.path.or(w.sent.path.take()), profile: change.profile.or(w.sent.profile.take()) };
            }
            add = false;
        }
        if add && let Some(aid) = w.edit.clone().filter(|_| w.step == Step::Edit) {
            let wanted = w.name.trim().trim_start_matches('@').to_string();
            if wanted == w.was.trim_start_matches('@') {
                // only the folder changed: done, unless the agent runs in another folder
                close |= !w.running;
            } else if !wanted.is_empty() && !busy {
                w.error = None;
                let rid = room.clone();
                self.person_write("agent_rename", format!("{room} {aid}"), move |pe| pe.api_patch(&format!("/api/books/{rid}/room-agents/{aid}"), json!({ "name": wanted })));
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

    /// The onboarding's prompt from inside the app (web prompt.ts `inAppPrompt`, Pamela, thread 84a670d1): for the AI
    /// picked in the welcome, else Claude, in your language, listening in `room` (`--room`, never `--take`).
    pub(crate) fn in_app_prompt(&self, room: Option<&str>) -> String {
        crate::welcome_prompt::in_app_prompt(self.onb.agent.pick, crate::i18n::english(), &crate::jobs::origin(), &self.me_email(), room)
    }

    /// One of the dialog's ways: copy the onboarding's prompt, download the Windows installer, open the cloud settings
    /// in the browser.
    fn connect_way(&mut self, ctx: &egui::Context, key: &str, room: &str) {
        let origin = crate::jobs::origin();
        match key {
            "msi" => {
                let _ = crate::open_url(MSI);
            }
            "sandbox" => {
                let _ = crate::open_url(&format!("{origin}/settings?room={room}#cloud"));
            }
            _ => {
                ctx.copy_text(self.in_app_prompt(Some(room)));
                self.picker.copied = Some(("prompt", Instant::now()));
            }
        }
    }

    /// A write of the picker came back (panels.rs's job loop): read the room's agents again; a new agent closes the form,
    /// an error shows in it (the web's words for 409 and 400).
    pub(crate) fn picker_wrote(&mut self, kind: &str, err: Option<&str>) {
        self.nav.agents_for = None;
        // "Trocar imagem" / "Remover imagem": the dialog stays; a refusal says so in it
        if kind == "agent_avatar" {
            if let (Some(e), Some(w)) = (err, self.picker.wizard.as_mut()) {
                w.error = Some(crate::snackbar::log_text(kind, e, "Não deu para trocar a imagem.").into());
            }
            return;
        }
        if kind != "persona" && kind != "agent_rename" {
            return;
        }
        match err {
            None => {
                // the folder saved while the agent runs in another one: the dialog stays, with "Religar nessa pasta"
                if self.picker.wizard.as_ref().is_some_and(|w| w.running) {
                    return;
                }
                // Trazer answered: "@nome está chegando" (1B); a rename closes the dialog and your list shows it
                if let Some(w) = self.picker.wizard.as_mut()
                    && kind == "persona"
                    && w.step != Step::Edit
                {
                    w.bringing.clear();
                    w.step = Step::Arrived;
                } else if self.picker.wizard.take().is_some() {
                    self.picker.open = true;
                }
            }
            Some(e) => {
                // "Ligar como @nome" in the Inbox's "Seus agents" (smart_inbox.rs): no wizard to say it
                if self.picker.wizard.is_none() {
                    self.smart.ligar_failed = true;
                }
                if let Some(a) = self.picker.wizard.as_mut() {
                    if !a.bringing.is_empty() {
                        a.failed = std::mem::take(&mut a.bringing);
                    }
                    a.error = Some(
                        if e.contains("already") {
                            tr("Você já tem um agent com esse nome.")
                        } else if e.contains("lowercase") {
                            tr("Use letras minúsculas, números e -.")
                        } else {
                            crate::snackbar::log_text(kind, e, if kind == "agent_rename" { "Não deu para renomear o agent." } else { "Não deu para salvar o agent." })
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

/// POST /folder off the UI thread.
fn save_in_background(room: &str, change: &crate::runner::Change, restart: bool) -> std::sync::mpsc::Receiver<crate::runner::Saved> {
    let (tx, rx) = std::sync::mpsc::channel();
    let (room, change) = (room.to_string(), change.clone());
    std::thread::spawn(move || {
        let _ = tx.send(crate::runner::save_folder(&room, &change, restart));
    });
    rx
}

/// The repo folder (web AgentFolderField under "Pasta do repo"): the empty-folder warning, the path field, the runner's
/// suggestions as chips (a chip fills the field, it does not save), then the refusal or the hint.
fn folder_field(ui: &mut egui::Ui, w: &mut Wizard, x: &crate::runner::Where, width: f32, hand: bool, p: &Palette) -> Vec<(String, Rect)> {
    let mut hits = Vec::new();
    let xs = crate::ds::text::XS.size;
    ui.label(egui::RichText::new(tr("Pasta do repo")).size(xs).color(p.muted_fg));
    ui.add_space(6.0);
    if w.folder.trim() == crate::runner::path(x, None) && crate::runner::empty(x) {
        let warn = crate::ds::colors(ui.ctx()).warning;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
            icons::paint(ui.painter(), r, Icon::AlertTriangle, 14.0, warn);
            ui.label(egui::RichText::new(tr("Pasta vazia, sem repo: o agent não vai ver seu código.")).size(xs).color(p.foreground));
        });
        ui.add_space(6.0);
    }
    let field = egui::TextEdit::singleline(&mut w.folder)
        .id(egui::Id::new("add_agent_folder"))
        .hint_text(tr("Cole o caminho do repo"))
        .desired_width(width)
        .margin(egui::Margin::symmetric(10, 6))
        .font(FontId::monospace(xs));
    let field = ui.add(field);
    if field.changed() {
        w.folder_error = None;
        w.running = false;
    }
    let chips = crate::runner::suggestions(x);
    if !chips.is_empty() {
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(width);
            let hits = &mut hits;
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            for (i, s) in chips.iter().enumerate() {
                let shown = crate::runner::path(x, Some(s));
                let r = ui.add(crate::ds::chip::Chip::new(shown.clone()).icon(Icon::Folder).sense_click()).on_hover_text(s);
                hits.push((format!("folder_chip_{i}"), r.rect));
                if r.clicked() {
                    w.folder = shown;
                    w.folder_error = None;
                    w.running = false;
                }
            }
        });
    }
    ui.add_space(6.0);
    match w.folder_error {
        Some(e) => ui.label(egui::RichText::new(e).size(xs).color(p.destructive)),
        None => ui.add(egui::Label::new(egui::RichText::new(tr(if hand {
            "Você abriu este agent à mão num terminal: ele segue na pasta em que roda. Esta pasta vale para os agents que o deco.chat abrir nesta sala neste computador."
        } else {
            "O agent abre nessa pasta neste computador."
        })).size(xs).color(p.muted_fg)).wrap()),
    };
    hits.push(("agent_folder".into(), field.rect));
    hits
}

/// The room's Claude Code profile (web AgentAddWizard `data-agent-profile`), optional: a configuration folder with another
/// claude.ai account. Nothing when the runner has no profiles.
fn profile_field(ui: &mut egui::Ui, w: &mut Wizard, x: &crate::runner::Where, width: f32, p: &Palette) -> Option<(String, Rect)> {
    let saved = crate::runner::path(x, Some(x.profile.as_deref()?));
    let xs = crate::ds::text::XS.size;
    ui.add_space(16.0);
    ui.label(egui::RichText::new(tr("Perfil do Claude Code (opcional)")).size(xs).color(p.muted_fg));
    ui.add_space(6.0);
    let mut value = w.profile.clone().unwrap_or(saved);
    let field = egui::TextEdit::singleline(&mut value)
        .id(egui::Id::new("add_agent_profile"))
        .hint_text("~/.claude")
        .desired_width(width)
        .margin(egui::Margin::symmetric(10, 6))
        .font(FontId::monospace(xs));
    let field = ui.add(field);
    if field.changed() {
        w.profile = Some(value);
        w.profile_error = None;
        w.running = false;
    }
    ui.add_space(6.0);
    let (says, color) = match w.profile_error {
        Some(e) => (e, p.destructive),
        None => (tr("Pasta de configuração com outra conta do claude.ai. Vazio: ~/.claude. A conversa atual não vai junto."), p.muted_fg),
    };
    ui.add(egui::Label::new(egui::RichText::new(says).size(xs).color(color)).wrap());
    Some(("agent_profile".into(), field.rect))
}

/// "Editar agent"'s picture beside the name: the agent's kind (its tile without a picture), its picture's path, busy.
struct Picture<'a> {
    kind: &'a str,
    path: Option<&'a str>,
    busy: bool,
}

/// What was asked of the picture: a new one (the file picker), or none.
#[derive(Debug, PartialEq)]
enum Pic {
    Change,
    Remove,
}

/// A picture the room takes for an agent (web hooks/api.ts avatarProblem): PNG, JPEG or WebP by its first bytes, up to
/// 256 KB; its content type, or None.
fn picture_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() > 256 * 1024 {
        return None;
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

impl App {
    /// "Trocar imagem" (a file picked: `PUT /api/books/<room>/room-agents/<id>/avatar`, the bytes as they are) or
    /// "Remover imagem" (`DELETE` there), as AgentAddWizard `setPicture`; the room's agents are read again after.
    fn agent_picture(&mut self, w: &mut Wizard, room: &str, aid: &str, pic: Pic) {
        let path = format!("/api/books/{}/room-agents/{}/avatar", crate::person::url_encode(room), crate::person::url_encode(aid));
        w.error = None;
        match pic {
            Pic::Remove => {
                self.person_write("agent_avatar", format!("{room} {aid}"), move |pe| pe.api_delete(&path));
            }
            Pic::Change => {
                let Some(file) = crate::pick::files().into_iter().next() else { return };
                let bytes = std::fs::read(&file).unwrap_or_default();
                match picture_type(&bytes) {
                    Some(mime) => {
                        self.person_write("agent_avatar", format!("{room} {aid}"), move |pe| pe.api_put_bytes(&path, mime, bytes));
                    }
                    None => w.error = Some(tr("Use uma imagem PNG, JPEG ou WebP, até 256 KB.").into()),
                }
            }
        }
    }
}

/// The dialog's name field (step 2 and "Editar agent"): "Nome", the field with its @ (and, editing, the agent's
/// picture before it), the rule and the error. True when Enter was pressed in it; what was asked of the picture.
fn name_field(ui: &mut egui::Ui, w: &mut Wizard, width: f32, picture: Option<Picture>, p: &Palette) -> (bool, Option<Pic>) {
    ui.label(egui::RichText::new(tr("Nome")).size(crate::ds::text::XS.size).color(p.muted_fg));
    ui.add_space(6.0);
    let id = egui::Id::new("add_agent_name");
    let mut pic = None;
    let resp = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let mut left = width;
            if let Some(pc) = &picture {
                // AgentLogo md (32), rounded-lg; the trash (icon-sm, ghost) only when it has a picture
                let (tile, r) = ui.allocate_exact_size(Vec2::splat(32.0), if pc.busy { Sense::hover() } else { Sense::click() });
                let r = r.on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(tr("Trocar imagem"));
                if !pc.path.is_some_and(|path| crate::avatar::paint_picture(ui.ctx(), ui.painter(), tile, path, 8.0)) {
                    let (glyph, bg, fg) = theme::agent_glyph(pc.kind, p);
                    ui.painter().rect_filled(tile, 8.0, bg);
                    ui.painter().text(tile.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(15.0), fg);
                }
                if r.clicked() {
                    pic = Some(Pic::Change);
                }
                left -= 40.0;
                if pc.path.is_some() {
                    let (b, r) = ui.allocate_exact_size(Vec2::splat(28.0), if pc.busy { Sense::hover() } else { Sense::click() });
                    let r = r.on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(tr("Remover imagem"));
                    if r.hovered() {
                        ui.painter().rect_filled(b, radius::MD, p.accent);
                    }
                    icons::paint(ui.painter(), b, Icon::Trash, 16.0, if r.hovered() { p.foreground } else { p.muted_fg });
                    if r.clicked() {
                        pic = Some(Pic::Remove);
                    }
                    left -= 36.0;
                }
            }
            let field = egui::TextEdit::singleline(&mut w.name)
                .id(id)
                .desired_width(left)
                .margin(egui::Margin { left: 28, right: 10, top: 8, bottom: 8 })
                .font(crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::REGULAR));
            ui.add(field)
        })
        .inner;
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
    (enter, pic)
}

/// "Windows: baixar .msi": the newest release's installer (release.yml names it so).
const MSI: &str = "https://github.com/decocms/chat-desktop/releases/latest/download/deco.chat-windows-x86_64.msi";

#[derive(Default, Debug, PartialEq, Clone, Copy)]
pub enum Step {
    /// "Adicionar agent" as 1B (Pamela, deco.chat thread 0d4fa0f9): one box with this computer (or the first one
    /// that can open an agent) and Trazer, the other ways under it.
    #[default]
    Pick,
    /// "Outro computador": the computers that are on, each with Trazer; the off ones folded.
    List,
    /// "Em outro computador": the onboarding's prompt and three steps.
    Sheet,
    /// "Na nuvem": what it costs, then Configurar a nuvem (the browser).
    Cloud,
    /// After Trazer: "@nome está chegando", where it runs folded.
    Arrived,
    /// "Editar agent": the name of one of your agents (`Wizard::edit`).
    Edit,
}

/// "Adicionar agent" (web agents/AgentAddWizard.svelte): the ways, then the name.
#[derive(Default)]
pub struct Wizard {
    pub step: Step,
    machine: String,
    kind: String,
    name: String,
    /// Step 2 just opened: focus the name with it selected.
    focus: bool,
    /// The agent being edited (its id), at `Step::Edit`.
    edit: Option<String>,
    /// Its name when the dialog opened (an unchanged name is not renamed).
    was: String,
    pub error: Option<String>,
    /// The repo folder field (on this computer), filled once from the runner's /where.
    folder: String,
    filled: bool,
    /// The runner's refusal, in the web's words.
    folder_error: Option<&'static str>,
    /// POST /folder in flight (true: "Religar nessa pasta").
    saving: Option<(std::sync::mpsc::Receiver<crate::runner::Saved>, bool)>,
    /// The field's value the runner last saved, and the folder it answered.
    saved: Option<String>,
    /// The Claude Code profile typed here; None: the runner's saved one shows.
    profile: Option<String>,
    /// The runner's refusal of the profile, in the web's words.
    profile_error: Option<&'static str>,
    /// What the saves changed: "Religar" sends it again with restart.
    sent: crate::runner::Change,
    /// The folder saved: go on with the add or the rename.
    resume: bool,
    /// Saved while the runner's agent runs in another folder or profile.
    running: bool,
    /// The computer whose Trazer is in flight, and the one whose Trazer failed (its button says Tentar de novo).
    bringing: String,
    failed: String,
    /// "Usar o Codex": the agent picked in the box, when not its first.
    swap: Option<&'static str>,
    /// The list's off computers unfolded; the last step's "Ver onde ele roda" open.
    show_off: bool,
    show_where: bool,
}

impl Wizard {
    /// The folder and the profile typed here that the runner does not have yet.
    fn change(&self, x: &crate::runner::Where) -> crate::runner::Change {
        let path = self.folder.trim();
        let new = !path.is_empty() && path != crate::runner::path(x, None) && self.saved.as_deref() != Some(path);
        let had = x.profile.as_deref().map(|f| crate::runner::path(x, Some(f)));
        let profile = self.profile.as_deref().map(str::trim).filter(|f| had.as_deref().is_some_and(|h| h != *f));
        crate::runner::Change { path: new.then(|| path.to_string()), profile: profile.map(String::from) }
    }

    /// Trazer: that agent on that computer, with the next free name (no name step: the pencil renames it).
    fn bring(&mut self, machine: String, kind: &str, taken: &[String]) {
        self.machine = machine.clone();
        self.kind = kind.into();
        self.name = free_name(kind, taken);
        self.error = None;
        self.failed.clear();
        self.bringing = machine;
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

/// What a computer's row says beside its name: the agents it can open ("Claude Code · Codex"), else why none.
pub fn computer_line(c: &Card) -> String {
    match c.state {
        "offline" => c.seen_at.map_or_else(|| tr("offline").to_string(), |t| format!("{} · {}", tr("offline"), crate::i18n::trf("visto {ago}", &[("ago", &crate::live_ui::ago(t))]))),
        "empty" => tr("nenhum agent instalado").into(),
        _ => c.agents.iter().filter(|a| a.ok).map(|a| kind_name(a.kind)).collect::<Vec<_>>().join(" · "),
    }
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
    // the title on one line, cut with … (a label); the line under it says what the way is: it wraps, and the head
    // grows with it (never cut)
    let text_w = (w - if button.is_some() { bw + 10.0 } else { 0.0 } - 32.0 - 12.0).max(20.0);
    let tg = crate::welcome::one_line(ui.painter(), title, crate::md::semibold(crate::ds::text::SM.size), p.foreground, text_w);
    let lg = ui.painter().layout(line.into(), crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), p.muted_fg, text_w);
    let block = tg.size().y + 2.0 + lg.size().y;
    let (r, _) = ui.allocate_exact_size(vec2(w, (block + 4.0).max(36.0)), Sense::hover());
    let tile = Rect::from_min_size(pos2(r.left(), r.center().y - 16.0), Vec2::splat(32.0));
    ui.painter().rect_filled(tile, radius::MD, p.muted);
    icons::paint(ui.painter(), tile, icon, 16.0, p.foreground);
    let top = r.center().y - block / 2.0;
    let line_top = top + tg.size().y + 2.0;
    ui.painter().galley(pos2(tile.right() + 12.0, top), tg, p.foreground);
    ui.painter().galley(pos2(tile.right() + 12.0, line_top), lg, p.muted_fg);
    let label = button?;
    let b = Rect::from_center_size(pos2(r.right() - bw / 2.0, r.center().y), vec2(bw, Size::Sm.height()));
    Some(ui.put(b, make(label)))
}

/// The prompt in a box two lines high that scrolls, with "Copiar prompt" over its corner; a click on the box copies too
/// (web PromptLine `box`, Pamela, thread 0d4fa0f9 msg 10589). True on a click of either.
fn prompt_box(ui: &mut egui::Ui, w: f32, prompt: &str, label: &str, p: &Palette, hits: &mut std::collections::HashMap<String, Rect>) -> bool {
    use crate::ds::button::{Button, Size, Variant};
    const LINE: f32 = 22.0;
    let (r, resp) = ui.allocate_exact_size(vec2(w, 2.0 * LINE + 16.0), Sense::click());
    ui.painter().rect_filled(r, radius::CONTROL, p.muted);
    let button = Button::new(label).variant(Variant::Default).size(Size::Sm).leading(Icon::Copy).id(egui::Id::new("add_agent_prompt"));
    let bs = button.measure(ui);
    let b = Rect::from_min_size(pos2(r.right() - 6.0 - bs.x, r.top() + 6.0), bs);
    // the text: 12 px monospace on 22 px lines, wrapped left of the button, two lines then a scroll
    let text = Rect::from_min_max(pos2(r.left() + 12.0, r.top() + 8.0), pos2(b.left() - 12.0, r.bottom() - 8.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(text));
    child.set_clip_rect(text.intersect(ui.clip_rect()));
    egui::ScrollArea::vertical().id_salt("add_agent_prompt_scroll").max_height(text.height()).auto_shrink([false, false]).show(&mut child, |ui| {
        ui.set_width(text.width());
        let mut job = egui::text::LayoutJob::single_section(prompt.to_string(), egui::TextFormat { font_id: FontId::monospace(12.0), color: p.foreground, line_height: Some(LINE), ..Default::default() });
        job.wrap.max_width = text.width();
        ui.label(job);
    });
    let copy = ui.put(b, button);
    // `put` moved the cursor to the button's foot: back under the whole box
    ui.advance_cursor_after_rect(r);
    hits.insert("add_agent_prompt".into(), b);
    hits.insert("add_agent_prompt_box".into(), r);
    let box_click = resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
    copy.clicked() || box_click
}

/// The box of 1B (web AgentAddWizard `data-agent-wizard-hero`): the agent's logo (32), @name over its one line, and
/// Trazer (Button default sm) on the right.
fn bring_head(ui: &mut egui::Ui, w: f32, kind: &str, title: &str, line: &str, button: &str, enabled: bool, p: &Palette) -> egui::Response {
    use crate::ds::button::{Button, Size, Variant};
    let make = || Button::new(button).variant(Variant::Default).size(Size::Sm).enabled(enabled).id(egui::Id::new("add_agent_bring"));
    let bw = make().measure(ui).x;
    let r = agent_head(ui, w - bw - 10.0, kind, title, line, p);
    let b = Rect::from_center_size(pos2(r.left() + w - bw / 2.0, r.center().y), vec2(bw, Size::Sm.height()));
    let resp = ui.put(b, make());
    ui.advance_cursor_after_rect(r);
    resp
}

/// An agent's head: its logo (32), @name on one line, its line under it (cut with …); the rect it took.
fn agent_head(ui: &mut egui::Ui, w: f32, kind: &str, title: &str, line: &str, p: &Palette) -> Rect {
    let text_w = (w - 32.0 - 12.0).max(20.0);
    let tg = crate::welcome::one_line(ui.painter(), title, crate::md::semibold(crate::ds::text::SM.size), p.foreground, text_w);
    let lg = crate::welcome::one_line(ui.painter(), line, crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), p.muted_fg, text_w);
    let block = tg.size().y + 2.0 + lg.size().y;
    let (r, _) = ui.allocate_exact_size(vec2(w, (block + 4.0).max(36.0)), Sense::hover());
    let tile = Rect::from_min_size(pos2(r.left(), r.center().y - 16.0), Vec2::splat(32.0));
    logo(ui.painter(), tile, kind, false, p);
    let top = r.center().y - block / 2.0;
    let line_top = top + tg.size().y + 2.0;
    ui.painter().galley(pos2(tile.right() + 12.0, top), tg, p.foreground);
    ui.painter().galley(pos2(tile.right() + 12.0, line_top), lg, p.muted_fg);
    r
}

/// A line under a box, at its edge (an error, Trazendo, a hint): xs, wraps.
fn note(ui: &mut egui::Ui, text: &str, color: Color32, w: f32) {
    ui.scope(|ui| {
        ui.set_max_width(w);
        ui.add(egui::Label::new(egui::RichText::new(text).size(crate::ds::text::XS.size).color(color)).wrap());
    });
    ui.add_space(6.0);
}

/// A wait under a box: a small spinner and its line.
fn waiting(ui: &mut egui::Ui, text: &str, w: f32, p: &Palette) {
    ui.horizontal(|ui| {
        ui.set_max_width(w);
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.add(crate::ds::spinner::Spinner::new().size(12.0));
        ui.label(egui::RichText::new(text).size(crate::ds::text::XS.size).color(p.muted_fg));
    });
}

/// An underlined xs link (web AgentAddWizard `LINK`); true on its click.
fn link(ui: &mut egui::Ui, text: &str, hit: &str, hits: &mut std::collections::HashMap<String, Rect>) -> bool {
    let p = crate::ds::colors(ui.ctx()).muted_foreground;
    let l = ui.add(egui::Label::new(egui::RichText::new(text).size(crate::ds::text::XS.size).color(p).underline()).sense(Sense::click()));
    hits.insert(hit.into(), l.rect);
    l.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// One of "Outras formas" (web AgentAddWizard `path`): the way's card, its head and › on the right; true on its click.
fn path_card(ui: &mut egui::Ui, w: f32, icon: Icon, title: &str, line: &str, hit: &str, hits: &mut std::collections::HashMap<String, Rect>, p: &Palette) -> bool {
    let card = way_card(ui, p, |ui| {
        ui.set_width(w);
        way_head(ui, w - 24.0, icon, title, line, None, p);
    });
    let r = card.response.rect;
    icons::paint(ui.painter(), Rect::from_center_size(pos2(r.right() - 22.0, r.center().y), Vec2::splat(16.0)), Icon::ChevronRight, 16.0, p.muted_fg);
    hits.insert(hit.into(), r);
    ui.interact(r, egui::Id::new(("add_agent_path", hit)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// A computer in "Outro computador" (web AgentAddWizard `machineRow`): bg-muted, 40 high, laptop + dot, its name, and
/// on the right Trazer (Button secondary xs) when it can open an agent, else why not ("sem agent", "visto 2 d").
fn machine_row(ui: &mut egui::Ui, c: &Card, w: f32, button: Option<&str>, enabled: bool, p: &Palette) -> Option<egui::Response> {
    use crate::ds::button::{Button, Size, Variant};
    let (r, _) = ui.allocate_exact_size(vec2(w, 40.0), Sense::hover());
    let fade = |col: Color32| if c.online { col } else { theme::mix(p.muted, col, 0.55) };
    ui.painter().rect_filled(r, radius::CONTROL, p.muted);
    let icon = Rect::from_center_size(pos2(r.left() + 20.0, r.center().y), Vec2::splat(16.0));
    icons::paint(ui.painter(), icon, Icon::Laptop, 16.0, fade(p.muted_fg));
    let at = icon.right_bottom() + vec2(1.0, 0.0);
    ui.painter().circle_filled(at, 5.0, p.muted);
    ui.painter().circle_filled(at, 3.5, if c.online { p.brand } else { p.muted_fg });
    let x = icon.right() + 10.0;
    let mut right = r.right() - 12.0;
    let mut out = None;
    if let Some(label) = button {
        let make = Button::new(label).variant(Variant::Secondary).size(Size::Xs).enabled(enabled).id(egui::Id::new(("add_agent_row", &c.id)));
        let bw = make.measure(ui).x;
        let b = Rect::from_center_size(pos2(r.right() - 8.0 - bw / 2.0, r.center().y), vec2(bw, Size::Xs.height()));
        out = Some(ui.put(b, make));
        ui.advance_cursor_after_rect(r);
        right = b.left() - 10.0;
    } else {
        let meta = match c.state {
            "offline" => c.seen_at.map_or_else(|| tr("offline").to_string(), |t| crate::i18n::trf("visto {ago}", &[("ago", &crate::live_ui::ago(t))])),
            _ => tr("sem agent").to_string(),
        };
        let g = ui.painter().layout_no_wrap(meta, crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::REGULAR), p.muted_fg);
        let gw = g.size().x;
        ui.painter().galley(pos2(r.right() - 12.0 - gw, r.center().y - g.size().y / 2.0), g, p.muted_fg);
        right -= gw + 10.0;
    }
    let mut job = egui::text::LayoutJob::simple_singleline(c.name.clone(), crate::md::semibold(crate::ds::text::SM.size), fade(p.foreground));
    job.wrap = egui::text::TextWrapping::truncate_at_width((right - x).max(20.0));
    let gn = ui.fonts_mut(|f| f.layout_job(job));
    ui.painter().galley(pos2(x, r.center().y - gn.size().y / 2.0), gn, p.foreground);
    out
}

/// A ghost button (web `<Button variant="ghost">`).
fn ghost(ui: &mut egui::Ui, label: &str, _p: &Palette) -> egui::Response {
    ui.add(crate::ds::button::Button::new(label).variant(crate::ds::button::Variant::Ghost))
}

/// A rounded rectangle's outline, dashed (the web's `border-dashed`): Equipe's "Adicionar agent" box.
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
    use super::opening_client;

    #[test]
    fn the_wizard_sends_only_a_typed_profile() {
        let mut w = super::Wizard { folder: "~/r".into(), ..Default::default() };
        let mut x = crate::runner::Where { folder: Some("/h/r".into()), home: Some("/h".into()), profile: Some("/h/.p".into()), ..Default::default() };
        assert!(w.change(&x).is_empty());
        w.profile = Some("~/.p".into());
        assert!(w.change(&x).is_empty());
        w.profile = Some(" ".into());
        assert_eq!(w.change(&x), crate::runner::Change { path: None, profile: Some(String::new()) });
        w.folder = "~/other".into();
        assert_eq!(w.change(&x).path.as_deref(), Some("~/other"));
        // a runner with no profiles never gets one
        x.profile = None;
        assert_eq!(w.change(&x).profile, None);
    }

    // The status line of "Seus agents" (decocms/chat#1616, scripts/agent-status.test.ts): the switch is the person's
    // intent, the status one short line under the name, and only a status that needs the person has a button.
    use super::{Action, Kind, RELAUNCH_MAX, Status, Tone, action_command, agent_status, status_text};
    use crate::i18n::tr;

    /// The tests read pt (the keys) and en whatever the machine's language: `status_text_in` / `status_summary_in`.
    fn status_summary(all: &[Status]) -> Option<String> {
        super::status_summary_in(false, all)
    }
    use serde_json::{Value, json};

    const NOW: i64 = 1_800_000_000_000;

    /// A runner's agent on an online computer, switched on a minute ago, with `p` over it.
    fn row(p: Value) -> Value {
        let mut r = json!({"on": true, "online": true, "listening": false, "managed": true, "switched_at": NOW - 60_000, "server_now": NOW});
        for (k, v) in p.as_object().unwrap() {
            r[k] = v.clone();
        }
        r
    }
    fn kind(p: Value) -> Status {
        agent_status(&row(p), NOW)
    }
    fn st(kind: Kind, tone: Tone, action: Option<Action>) -> Status {
        Status { kind, tone, action }
    }

    #[test]
    fn listening_and_working_are_on_with_no_button() {
        assert_eq!(kind(json!({"listening": true})), st(Kind::Listening, Tone::On, None));
        assert_eq!(kind(json!({"working": true})), st(Kind::Working, Tone::On, None));
    }

    #[test]
    fn off_is_only_the_persons_switch() {
        assert_eq!(kind(json!({"on": false})), st(Kind::Off, Tone::Off, None));
        // a drop never shows as off: the switch stays on and the line says what happens
        assert_eq!(kind(json!({"ended": true, "ran": true, "retries": 1})).kind, Kind::Retrying);
    }

    #[test]
    fn a_runners_agent_that_opens_says_so() {
        for p in [
            json!({"switched_at": NOW - 2_000}),
            json!({"switched_at": NOW - 6_000, "runner_at": NOW - 4_000}),
            json!({"switched_at": NOW - 20_000, "runner_at": NOW - 18_000, "started_at": NOW - 15_000}),
        ] {
            assert_eq!(kind(p), st(Kind::Starting, Tone::Wait, None));
        }
    }

    #[test]
    fn a_computer_that_sleeps_comes_back_on_its_own() {
        assert_eq!(kind(json!({"online": false})), st(Kind::Asleep, Tone::Off, None));
        assert_eq!(kind(json!({"online": false, "down_at": NOW - 30_000, "switched_at": NOW - 3_600_000})), st(Kind::Asleep, Tone::Off, None));
        // asleep wins over a parked count
        assert_eq!(kind(json!({"online": false, "retries": RELAUNCH_MAX + 1, "fail_reason": "ended"})).kind, Kind::Asleep);
    }

    #[test]
    fn a_dropped_agent_that_the_server_opens_again_is_reconnecting() {
        assert_eq!(kind(json!({"switched_at": NOW - 600_000, "runner_at": NOW - 590_000, "started_at": NOW - 580_000})), st(Kind::Retrying, Tone::Wait, None));
        // in a relaunch's wait (switched_at in the future)
        assert_eq!(kind(json!({"switched_at": NOW + 4 * 60_000, "retries": 3, "fail_reason": "ended"})), st(Kind::Retrying, Tone::Wait, None));
        assert_eq!(kind(json!({"switched_at": NOW - 6_000, "runner_at": NOW - 4_000, "retries": 2, "fail_reason": "bind"})).kind, Kind::Retrying);
        assert_eq!(kind(json!({"retries": RELAUNCH_MAX, "fail_reason": "ended", "switched_at": NOW})).kind, Kind::Retrying);
        assert!(kind(json!({"retries": 1})).spins() && kind(json!({})).spins(), "a spinner while it opens or reconnects");
    }

    #[test]
    fn past_relaunch_max_it_needs_the_person() {
        let s = kind(json!({"retries": RELAUNCH_MAX + 1, "fail_reason": "ended", "switched_at": NOW - 3_600_000}));
        assert_eq!(s, st(Kind::Stuck, Tone::Bad, Some(Action::Retry)));
        assert!(s.needs_you());
    }

    #[test]
    fn an_old_deco_chat_and_a_missing_client_need_the_person_with_one_button() {
        assert_eq!(kind(json!({"cli_old": true})), st(Kind::Update, Tone::Bad, Some(Action::Update)));
        assert_eq!(kind(json!({"retries": RELAUNCH_MAX + 1, "fail_reason": "missing", "switched_at": NOW + 60_000})), st(Kind::Install, Tone::Bad, Some(Action::Install)));
        // an older server sends neither retries nor fail_reason: no install without a report
        assert_eq!(kind(json!({"fail_reason": "missing", "switched_at": NOW - 2_000})).kind, Kind::Starting);
    }

    #[test]
    fn a_session_opened_by_hand_waits_then_closes() {
        assert_eq!(kind(json!({"managed": false, "switched_at": NOW - 10_000})), st(Kind::Waiting, Tone::Wait, None));
        let closed = kind(json!({"managed": false, "switched_at": NOW - 3_600_000, "ended": true}));
        assert_eq!(closed, st(Kind::Closed, Tone::Bad, None));
        assert!(closed.down(), "no switch");
        assert_eq!(kind(json!({"managed": false, "on": false})), st(Kind::Closed, Tone::Off, None));
        assert_eq!(kind(json!({"managed": false, "on": false, "bound": true})).kind, Kind::Off);
    }

    #[test]
    fn the_lines_and_buttons_of_the_approved_table() {
        let line = |k: Kind, m: Option<&str>| super::status_text_in(false, k, "Claude Code", m);
        assert_eq!(line(Kind::Listening, None), "ouvindo");
        assert_eq!(line(Kind::Asleep, None), "computador dormindo · volta sozinho");
        assert_eq!(line(Kind::Starting, None), "abrindo o Claude Code…");
        assert_eq!(line(Kind::Waiting, None), "esperando a sessão do Claude Code…");
        assert_eq!(line(Kind::Retrying, None), "reconectando sozinho…");
        assert_eq!(line(Kind::Stuck, None), "não conseguiu reconectar");
        assert_eq!(line(Kind::Update, None), "deco.chat desatualizado");
        assert_eq!(line(Kind::Install, None), "Claude Code não instalado");
        assert_eq!(line(Kind::Closed, None), "sessão fechada · reabra no terminal");
        assert_eq!(line(Kind::Off, None), "desligado");
        // the computer only when the row names computers
        assert_eq!(line(Kind::Asleep, Some("Mac de teste")), "Mac de teste dormindo · volta sozinho");
        assert_eq!(line(Kind::Install, Some("PC")), "Claude Code não instalado em PC");
        assert_eq!(line(Kind::Listening, Some("Mac de teste")), "ouvindo");
        assert_eq!(super::status_text_in(true, Kind::Install, "Claude Code", Some("PC")), "Claude Code not installed on PC");
        assert_eq!(super::status_summary_in(true, &[Status::of(Kind::Stuck), Status::of(Kind::Listening)]).as_deref(), Some("1 needs you · 1 listening"));
        let en = |k: &'static str| crate::i18n::tr_in(true, k);
        assert_eq!(en("reconectando sozinho…"), "reconnecting on its own…");
        assert_eq!(en("computador dormindo · volta sozinho"), "computer asleep · comes back on its own");
        assert_eq!(en("não conseguiu reconectar"), "couldn't reconnect");
        assert_eq!(en("Tentar de novo"), "Try again");
        assert_eq!(en("Instalar"), "Install");
    }

    #[test]
    fn the_commands_that_atualizar_and_instalar_copy() {
        assert_eq!(action_command(Action::Update, "claude", None), "npm i -g @decocms/chat@latest");
        assert!(action_command(Action::Install, "claude", Some("darwin")).contains("install.sh"));
        assert!(action_command(Action::Install, "claude", Some("win32")).contains("install.ps1"));
        assert_eq!(action_command(Action::Install, "codex", None), "npm i -g @openai/codex");
    }

    #[test]
    fn the_header_counts_what_needs_you_first() {
        let all = [kind(json!({"listening": true})), kind(json!({"retries": 1, "fail_reason": "ended", "switched_at": NOW + 60_000})), kind(json!({"retries": RELAUNCH_MAX + 1, "fail_reason": "ended"}))];
        assert_eq!(status_summary(&all).as_deref(), Some("1 precisa de você · 1 ouvindo · 1 reconectando"));
        let two = [kind(json!({"cli_old": true})), kind(json!({"cli_old": true}))];
        assert_eq!(status_summary(&two).as_deref(), Some("2 precisam de você"));
        let off = [kind(json!({"on": false})), kind(json!({"on": false}))];
        assert_eq!(status_summary(&off).as_deref(), Some("desligados nesta sala"));
        assert_eq!(status_summary(&[off[0], off[1], kind(json!({"online": false}))]).as_deref(), Some("1 dormindo"));
        assert_eq!(status_summary(&[]), None);
    }

    #[test]
    fn a_row_has_one_line_and_names_the_computer_only_with_more_than_one() {
        let me = "ana@example.test";
        let data = |two: bool| {
            json!({
                "mine": [
                    {"id": "a1", "name": "claude", "kind": "claude", "machine": "m1", "machine_name": "MacBook", "managed": true, "online": true, "on": true, "switched_at": NOW - 600_000, "server_now": NOW, "retries": RELAUNCH_MAX + 1, "fail_reason": "ended"},
                    {"id": "a2", "name": "claude-2", "kind": "claude", "machine": if two { "m2" } else { "m1" }, "machine_name": "PC", "managed": true, "online": true, "on": true, "server_now": NOW, "retries": 1, "fail_reason": "missing", "fail_detail": "win32"},
                    {"id": "a3", "name": "codex", "kind": "codex", "machine": "m1", "machine_name": "MacBook", "managed": true, "online": true, "on": true}
                ],
                "callable": [
                    {"id": "a1", "email": me, "source": "agent", "name": "claude", "kind": "claude", "on": true, "listening": false},
                    {"id": "a2", "email": me, "source": "agent", "name": "claude-2", "kind": "claude", "on": true, "listening": false},
                    {"id": "a3", "email": me, "source": "agent", "name": "codex", "kind": "codex", "on": true, "listening": true, "process": "p3"}
                ],
                "machines": []
            })
        };
        let rows = super::rows_at(&data(false), me, NOW);
        let cc = "Claude Code";
        let listening = |m: &str| format!("{} · Codex{m}", tr("ouvindo"));
        assert_eq!(rows.iter().map(|r| r.line.clone()).collect::<Vec<_>>(), [status_text(Kind::Stuck, cc, None), status_text(Kind::Install, cc, None), listening("")]);
        assert!(rows.iter().all(|r| r.on), "the switch stays on: a failure is a line, never a switch that looks off");
        assert_eq!(rows[1].command, Some("irm https://claude.ai/install.ps1 | iex"), "the installer for its computer's platform");
        assert_eq!(rows[0].command, None, "Tentar de novo copies nothing");
        let rows = super::rows_at(&data(true), me, NOW);
        assert_eq!(rows.iter().map(|r| r.line.clone()).collect::<Vec<_>>(), [status_text(Kind::Stuck, cc, None), status_text(Kind::Install, cc, Some("PC")), listening(" · MacBook")]);
    }

    #[test]
    fn the_foot_says_what_needs_you_first() {
        let me = "ana@example.test";
        let p = crate::theme::LIGHT;
        let v = json!({
            "mine": [
                {"id": "a1", "name": "claude", "kind": "claude", "machine": "m1", "online": true, "on": true, "server_now": NOW, "retries": RELAUNCH_MAX + 1, "fail_reason": "ended"},
                {"id": "a2", "name": "codex", "kind": "codex", "machine": "m1", "online": true, "on": true, "listening": true}
            ],
            "callable": [
                {"id": "a1", "email": me, "source": "agent", "name": "claude", "kind": "claude", "on": true, "listening": false},
                {"id": "a2", "email": me, "source": "agent", "name": "codex", "kind": "codex", "on": true, "listening": true, "process": "p2"}
            ],
            "machines": []
        });
        let f = super::foot_at(Some(&v), me, false, NOW, &p);
        assert_eq!(Some(f.text), super::status_summary(&[Status::of(Kind::Stuck), Status::of(Kind::Listening)]));
        assert!(f.strong);
        assert_eq!(f.dot, Some(p.destructive));
        // one agent: its own line
        let one = json!({"mine": [{"id": "a1", "name": "claude", "kind": "claude", "machine": "m1", "online": true, "on": true, "server_now": NOW, "switched_at": NOW + 60_000, "retries": 2, "fail_reason": "ended"}],
                         "callable": [{"id": "a1", "email": me, "source": "agent", "name": "claude", "kind": "claude", "on": true, "listening": false}], "machines": []});
        let f = super::foot_at(Some(&one), me, false, NOW, &p);
        assert_eq!((f.text, f.strong, f.dot), (status_text(Kind::Retrying, "Claude Code", None), false, Some(p.warning)));
    }

    #[test]
    fn an_agent_picture_is_png_jpeg_or_webp_up_to_256_kb() {
        use super::picture_type;
        assert_eq!(picture_type(b"\x89PNG\r\n\x1a\nrest"), Some("image/png"));
        assert_eq!(picture_type(&[0xFF, 0xD8, 0xFF, 0xE0, 0]), Some("image/jpeg"));
        assert_eq!(picture_type(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(picture_type(b"GIF89a"), None, "a GIF is not taken");
        let mut big = b"\x89PNG\r\n\x1a\n".to_vec();
        big.resize(256 * 1024 + 1, 0);
        assert_eq!(picture_type(&big), None, "over 256 KB");
    }

    #[test]
    fn the_agent_picture_comes_from_the_roster_version() {
        use crate::api::agent_picture;
        let v = serde_json::json!({"roster": [{"agent_id": "a_1", "avatar": 7}, {"agent_id": "a_2", "avatar": null}], "mine": [{"id": "a_3", "avatar": 2}]});
        assert_eq!(agent_picture("r1", Some("a_1"), Some(&v)).as_deref(), Some("/api/books/r1/agent-avatar/a_1?v=7"));
        assert_eq!(agent_picture("r1", Some("a_2"), Some(&v)), None, "no version: its kind's tile");
        assert_eq!(agent_picture("r1", Some("a_3"), Some(&v)).as_deref(), Some("/api/books/r1/agent-avatar/a_3?v=2"));
        assert_eq!(agent_picture("r1", None, Some(&v)), None);
    }

    #[test]
    fn opening_names_one_known_client() {
        assert_eq!(opening_client(&[Some("codex")]), Some("Codex"));
        assert_eq!(opening_client(&[Some("claude"), Some("claude")]), Some("Claude Code"));
        assert_eq!(opening_client(&[Some("claude"), Some("codex")]), None);
        assert_eq!(opening_client(&[None]), None);
        assert_eq!(opening_client(&[Some("other")]), None);
        assert_eq!(opening_client(&[]), None);
    }
}
