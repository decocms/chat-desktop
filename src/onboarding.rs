//! The guided onboarding (Rafael, Dec 2026): after the login (login.rs), once per account,
//!
//! 1. **Boas-vindas**: what deco.chat is, in three lines, and who you are: your name (filled with /api/me's) and your
//!    @ (filled with the one the server made, `GET /auth/profile/<email>`), by the web's rules (`HANDLE_RE`,
//!    shared/schemas.ts; agent names are taken, shared/agentNames.ts). Saved with the web's routes: `POST /api/me
//!    {name}` and `POST /api/me/handle {handle}` (409 `taken`, 400 `invalid`). The server has no "is it free?"
//!    route, so a taken @ shows when Continuar saves it.
//! 2. **Salas**: the rooms open to your company that you did not join (`GET /api/org/rooms`, as the rail's
//!    "Salas da empresa", company.rs), all of them in a tall list with a search; each row's Entrar joins at once
//!    (`POST /api/books/<id>/request`), the room goes on the rail and the row says "Na sala". "Criar uma sala" opens
//!    a field to start one (`POST /api/books/start {text}`, "Nova sala"'s). Skipped when there is nothing to join and
//!    you have rooms already.
//! 3. **Agent** (paper cut 5, after the web's welcome, decocms/chat#1312 web/features/welcome): "Conecte o seu agent",
//!    Claude Code or Codex, then a live status line with a presence dot: "Esperando o Claude Code…" → "Conectando…" →
//!    "Online ✓". This computer is checked first (local_agents.rs): not installed → "Como instalar"; not logged in →
//!    "Entre no Claude Code" and the command; the CLI without a session → "Conectar" (its login). Once this computer
//!    reports the agent (`machines[].kinds` of the Inbox room's `GET /api/books/<id>/agents`, read every 3 s), it is
//!    added as yours in one go (`POST /api/books/<id>/room-agents`, the wizard's step 2, with the next free name). After
//!    60 s without it, "Não apareceu?" and what to check. "Pular por agora", small and grey, on the right.
//! 4. **Tour**: a spotlight over each area of the app (the cube's inbox, the rooms, the room's topics, the composer,
//!    the doc, your agent, Nova sala, Buscar, the guide) with a card beside it; stops that are not on screen are passed.
//!
//! The steps' header counts the steps shown ("Passo n de 3", or of 2 without Salas); the tour has its bars, no second
//! count (paper cut 22).
//!
//! Finished or skipped, it is kept per account (eframe storage `onboarding`, not an account key: signing out keeps
//! it); the rail's 📖 menu has "Ver o tour" to see the tour again. It starts after a login made in this
//! window (an update never shows it to someone already signed in) and only in a normal launch; `DECO_ONBOARDING=
//! welcome|taken|rooms[:<id>,…][@<scroll>]|agent[:claude|codex][@<seconds since the pick>]|tour|tour:<n>` opens a
//! step in a scripted run (screenshots).

use crate::App;
use crate::Cmd;
use crate::api::RoomRef;
use crate::company::{OrgRoom, corporate_domain};
use crate::ds::button::{Button, Size as BtnSize, Variant};
use crate::ds::dialog::{self, Dialog};
use crate::ds::elevation::{self, SHADOW_LG};
use crate::ds::float::{self, Align, Side};
use crate::ds::input::{self, Input};
use crate::ds::{self, weight};
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::jobs::Job;
use crate::local_agents::{self, Here, Local};
use crate::login::{self, Art};
use crate::theme::Palette;
use egui::{Align2, Color32, Context, Id, Key, Order, Rect, Sense, Stroke, StrokeKind, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// eframe storage: email → how the onboarding ended.
pub const KEY: &str = "onboarding";

/// Where the onboarding is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Welcome,
    Rooms,
    /// Connect your agent (Claude Code or Codex).
    Agent,
    /// The tour at stop `n` of `STOPS`.
    Tour(usize),
}

/// What the person did on a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Continue,
    Skip,
    Back,
}

/// How it ended (kept per account).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    Completed,
    Skipped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    Go(Step),
    Finish(Outcome),
}

/// The flow. `rooms_step`: there is something to join, or no room yet. `stops[i]`: tour stop `i` is on screen. The
/// Agent step always comes before the tour.
pub fn advance(step: Step, action: Action, rooms_step: bool, stops: &[bool]) -> Next {
    let tour = || stops.iter().position(|&on| on).map_or(Next::Finish(Outcome::Completed), |i| Next::Go(Step::Tour(i)));
    match (step, action) {
        (Step::Welcome, Action::Continue | Action::Skip) if rooms_step => Next::Go(Step::Rooms),
        (Step::Welcome, Action::Continue | Action::Skip) => Next::Go(Step::Agent),
        (Step::Welcome, Action::Back) => Next::Go(Step::Welcome),
        (Step::Rooms, Action::Continue | Action::Skip) => Next::Go(Step::Agent),
        (Step::Rooms, Action::Back) => Next::Go(Step::Welcome),
        (Step::Agent, Action::Continue | Action::Skip) => tour(),
        (Step::Agent, Action::Back) if rooms_step => Next::Go(Step::Rooms),
        (Step::Agent, Action::Back) => Next::Go(Step::Welcome),
        (Step::Tour(i), Action::Continue) => {
            (i + 1..stops.len()).find(|&j| stops[j]).map_or(Next::Finish(Outcome::Completed), |j| Next::Go(Step::Tour(j)))
        }
        (Step::Tour(i), Action::Back) => Next::Go(Step::Tour((0..i).rev().find(|&j| stops[j]).unwrap_or(i))),
        (Step::Tour(_), Action::Skip) => Next::Finish(Outcome::Skipped),
    }
}

/// The header's "Passo n de total": the steps shown before the tour (Salas only when it has something).
pub fn step_count(step: Step, rooms_step: bool) -> (u32, u32) {
    let total = if rooms_step { 3 } else { 2 };
    let n = match step {
        Step::Welcome => 1,
        Step::Rooms => 2,
        Step::Agent | Step::Tour(_) => total,
    };
    (n, total)
}

// ---- the agent (paper cut 5) ----

/// Where your agent is, for the Agent step's status line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentState {
    /// Not installed on this computer: "Como instalar".
    Missing,
    /// Installed, not logged in: "Entre no Claude Code" and the command.
    LoggedOut,
    /// The CLI has no session here: "Conectar" (its login).
    NoComputer,
    /// Waiting for this computer to report it.
    Waiting,
    /// Being added (or added, not online yet; or the CLI's login is open).
    Connecting,
    /// Online, with its @name.
    Online(String),
}

/// One of your agents of `kind` in the room's agents read: its @name and whether it is online.
fn yours_of(data: Option<&Value>, kind: &str) -> Vec<(String, bool)> {
    data.map(crate::agents::yours).unwrap_or_default().iter().filter(|a| a["kind"] == kind).map(|a| (a["name"].as_str().unwrap_or(kind).to_string(), a["online"] == true)).collect()
}

/// The status line's state, from the room's agents read (`data`), this computer's check (`local`), the CLI's session
/// (`cli_in`, `cli_opening`: its login runs) and an add on its way (`adding`).
pub fn agent_state(kind: &str, data: Option<&Value>, local: Option<&Local>, cli_in: bool, cli_opening: bool, adding: bool) -> AgentState {
    let mine = yours_of(data, kind);
    if let Some((name, _)) = mine.iter().find(|(_, on)| *on) {
        return AgentState::Online(name.clone());
    }
    match local.map(Local::here) {
        Some(Here::Missing) => return AgentState::Missing,
        Some(Here::LoggedOut) => return AgentState::LoggedOut,
        Some(Here::Ready) | None => {}
    }
    if !cli_in {
        return if cli_opening { AgentState::Connecting } else { AgentState::NoComputer };
    }
    if adding || !mine.is_empty() { AgentState::Connecting } else { AgentState::Waiting }
}

/// The computer to add the agent on: online, not a sandbox, with `kind` installed; this one (`here`) first.
pub fn machine_for(data: &Value, kind: &str, here: &str) -> Option<String> {
    let ok: Vec<&Value> = data["machines"].as_array()?.iter().filter(|m| m["online"] == true && m["kind"] != "sandbox" && m["kinds"].get(kind).is_some_and(|v| !v.is_null())).collect();
    ok.iter().find(|m| m["name"] == here).or(ok.first()).and_then(|m| m["id"].as_str()).map(String::from)
}

/// How long before "Não apareceu?" (the web's LATE_MS).
pub const LATE: Duration = Duration::from_secs(60);

/// The Agent step's state.
#[derive(Default)]
pub struct AgentStep {
    pub pick: Option<&'static str>,
    picked_at: Option<Instant>,
    /// The room the agent is added in and read from: your Inbox (else your first room).
    room: Option<String>,
    asked_room: bool,
    /// The room's `GET /api/books/<id>/agents`, newest.
    data: Option<Value>,
    reading: bool,
    next_read: Option<Instant>,
    next_local: Option<Instant>,
    adding: bool,
    /// Added once in this onboarding (never twice, even before the read shows it).
    added: bool,
    failed: bool,
}

// ---- the @ (the web's rules) ----

/// Why an @ can't be yours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandleNote {
    /// Not 2–24 of a-z, 0-9, ".", "_", "-" starting with a letter or digit.
    Invalid,
    /// Someone has it (the server's 409), or it is an agent's name.
    Taken,
}

impl HandleNote {
    pub fn message(self) -> &'static str {
        match self {
            HandleNote::Invalid => tr("Use 2 a 24 letras, números, ponto, _ ou -."),
            HandleNote::Taken => tr("Alguém já usa esse @."),
        }
    }
}

/// What the server makes of what you typed (src/profile.ts setHandle): trimmed, no leading @, lowercase, no accents.
pub fn normalize_handle(typed: &str) -> String {
    plain(typed.trim().trim_start_matches('@'))
}

/// Lowercase without the accents (the server's NFD and dropping U+0300–U+036F), every other character kept.
fn plain(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            'ý' | 'ÿ' => 'y',
            c => c,
        })
        .collect()
}

/// shared/agentNames.ts `AGENT_HANDLE`: `agent`, `claude`, `codex`, alone or with `-<1 to 3 digits>`.
fn agent_handle(h: &str) -> bool {
    ["agent", "claude", "codex"].iter().any(|base| {
        h.strip_prefix(base).is_some_and(|rest| rest.is_empty() || rest.strip_prefix('-').is_some_and(|n| (1..=3).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit())))
    })
}

/// shared/schemas.ts `HANDLE_RE` (`^[a-z0-9][a-z0-9._-]{1,23}$`) on the normalized @, and the agents' names.
pub fn check_handle(typed: &str) -> Result<String, HandleNote> {
    let h = normalize_handle(typed);
    let lead = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    let ok = (2..=24).contains(&h.len()) && h.bytes().next().is_some_and(lead) && h.bytes().all(|b| lead(b) || matches!(b, b'.' | b'_' | b'-'));
    match (ok, agent_handle(&h)) {
        (false, _) => Err(HandleNote::Invalid),
        (true, true) => Err(HandleNote::Taken),
        (true, false) => Ok(h),
    }
}

/// The server's default @ (src/profile.ts `slug`), for when the profile can't be read: the name (or the email's
/// user) without accents, every other run of characters a "-", at most 24, "pessoa" when nothing is left.
pub fn suggest_handle(name: &str, email: &str) -> String {
    let base = if name.trim().is_empty() { email.split('@').next().unwrap_or("") } else { name };
    let mut out = String::new();
    for c in plain(base).chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let s: String = out.trim_matches('-').chars().take(24).collect();
    let s = s.trim_end_matches('-').to_string();
    if s.is_empty() { "pessoa".into() } else { s }
}

/// The name as POST /api/me keeps it: one line, at most 60.
fn clean_name(n: &str) -> Option<String> {
    let n = n.split_whitespace().collect::<Vec<_>>().join(" ");
    (!n.is_empty() && n.chars().count() <= 60).then_some(n)
}

// ---- the rooms ----

/// Where a room's Entrar is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Join {
    Joining,
    Joined,
    Failed,
}

/// The rooms the search finds: every word of it in the title, without case or accents.
pub fn matching<'a>(rooms: &'a [OrgRoom], search: &str) -> Vec<&'a OrgRoom> {
    let words: Vec<String> = plain(search).split_whitespace().map(String::from).collect();
    rooms.iter().filter(|r| {
        let title = plain(&r.title);
        words.iter().all(|w| title.contains(w.as_str()))
    }).collect()
}

// ---- the tour ----

pub struct Stop {
    /// The area's rect in `App::hits`.
    pub key: &'static str,
    pub title: &'static str,
    pub body: &'static str,
}

pub const STOPS: [Stop; 9] = [
    Stop { key: "rail_home", title: "Caixa de entrada", body: "Menções, pedidos e respostas dos agents, de todas as salas, chegam aqui." },
    Stop { key: "rail_rooms", title: "Suas salas", body: "Cada quadrado é uma sala. Clique com o botão direito pra editar, mover pra uma pasta ou arquivar." },
    Stop { key: "sidebar", title: "Tópicos", body: "Cada assunto da sala vira um tópico, com dono e status." },
    Stop { key: "composer", title: "Escreva aqui", body: "Sua mensagem vai pra sala toda. Com @, você chama uma pessoa ou um agent." },
    Stop { key: "doc", title: "O doc da sala", body: "O que a sala decidiu fica escrito aqui. Pessoas e agents editam o mesmo doc." },
    Stop { key: "agent_foot", title: "Seu agent", body: "Aqui você vê se seu agent está online. Clique pra ligar ou desligar ele nesta sala." },
    Stop { key: "rail_new", title: "Nova sala", body: "Um projeto novo começa aqui. Quem você citar recebe o convite." },
    Stop { key: "rail_search", title: "Buscar", body: "Procure salas, mensagens e pessoas. Atalho: {key}K." },
    Stop { key: "rail_guide", title: "Guia e tour", body: "Aqui ficam o guia do deco.chat e este tour, se quiser ver de novo." },
];

/// Which stops are on screen this frame.
pub fn stops_on(hits: &crate::probe::Hits) -> Vec<bool> {
    STOPS.iter().map(|s| hits.get(s.key).is_some_and(|r| r.is_positive())).collect()
}

#[derive(Default)]
pub struct Onboarding {
    pub step: Option<Step>,
    /// A login just happened in this window: the account's onboarding starts once /api/me says who it is.
    pub pending: bool,
    /// /api/me answered in this process (the email on screen before it may be the cache's).
    pub me_seen: bool,
    /// How it ended, per account.
    pub seen: BTreeMap<String, Outcome>,
    name: String,
    name_was: String,
    handle: String,
    handle_was: String,
    note: Option<HandleNote>,
    /// /auth/profile was asked (its @ fills the field).
    profile_asked: bool,
    busy: bool,
    error: Option<String>,
    /// The company's rooms you can join (None: on their way). Joined ones stay, marked in `joins`.
    rooms: Option<Vec<OrgRoom>>,
    /// Each room's Entrar, by id.
    joins: BTreeMap<String, Join>,
    /// The rooms list's search.
    search: String,
    /// "Criar uma sala" opened the field.
    creating: bool,
    new_room: String,
    /// A scripted run's scroll of the rooms list (DECO_ONBOARDING `rooms:…@<px>`), used once.
    scroll: Option<f32>,
    /// Frames the tour's stop has been off screen (passed after a few: a room may still be opening).
    missing: u32,
    /// DECO_ONBOARDING, until it ran.
    forced: Option<String>,
    /// The Agent step.
    pub agent: AgentStep,
}

impl Onboarding {
    pub fn new(seen: BTreeMap<String, Outcome>) -> Self {
        Onboarding { seen, forced: std::env::var("DECO_ONBOARDING").ok().filter(|v| !v.is_empty()), ..Default::default() }
    }

    /// Whether onboarding may run in this process: a normal launch, or a scripted one that asked for it.
    pub fn allowed(cache_on: bool) -> bool {
        cache_on || std::env::var_os("DECO_ONBOARDING").is_some()
    }
}

impl App {
    fn onb_origin() -> String {
        crate::jobs::origin()
    }

    /// Opens the onboarding at `step` (the welcome fills itself from /api/me and the profile).
    pub(crate) fn onboarding_start(&mut self, step: Step) {
        let o = &mut self.onb;
        (o.step, o.busy, o.error, o.missing) = (Some(step), false, None, 0);
        if matches!(step, Step::Welcome | Step::Rooms) {
            o.name = self.my_name.clone();
            o.name_was = self.my_name.clone();
            if o.handle.is_empty() {
                o.handle = suggest_handle(&self.my_name, &self.me);
            }
            if !o.profile_asked && !self.me.is_empty() {
                o.profile_asked = true;
                let path = format!("/auth/profile/{}", crate::person::url_encode(&self.me));
                self.nav.jobs.write(Job::Write("onb_profile"), Self::onb_origin(), move |pe| pe.get(&path));
            }
            if self.onb.rooms.is_none() {
                self.onboarding_read_rooms();
            }
        }
        if step == Step::Agent {
            self.onb.agent.next_read = None;
            self.onb.agent.next_local = None;
        }
    }

    fn onboarding_read_rooms(&mut self) {
        if corporate_domain(&self.me).is_none() {
            self.onb.rooms = Some(Vec::new()); // no company: nothing to join
            return;
        }
        self.nav.jobs.write(Job::Write("onb_rooms"), Self::onb_origin(), |pe| pe.get("/api/org/rooms"));
    }

    /// Once /api/me said who you are: a login made here starts this account's onboarding, once.
    fn onboarding_me(&mut self) {
        if self.onb.pending && self.onb.me_seen && self.live && !self.me.is_empty() {
            self.onb.pending = false;
            if self.onb.seen.contains_key(&self.me) || self.onb.step.is_some() {
                return;
            }
            self.onboarding_start(Step::Welcome);
        }
    }

    /// The rail's 📖 menu: "Ver o tour".
    pub(crate) fn tour_again(&mut self) {
        let stops = stops_on(&self.hits);
        let first = stops.iter().position(|&on| on).unwrap_or(0);
        self.onboarding_start(Step::Tour(first));
    }

    fn onboarding_go(&mut self, action: Action) {
        let Some(step) = self.onb.step else { return };
        match advance(step, action, self.onb_rooms_step(), &stops_on(&self.hits)) {
            Next::Go(s) => self.onboarding_start(s),
            Next::Finish(outcome) => {
                self.onb.step = None;
                if !self.me.is_empty() {
                    self.onb.seen.insert(self.me.clone(), outcome);
                }
            }
        }
    }

    /// The Salas step has something: rooms to join, or none of your own yet.
    fn onb_rooms_step(&self) -> bool {
        self.rooms.is_empty() || self.onb.rooms.as_ref().is_none_or(|r| !r.is_empty())
    }

    /// An onboarding job answered (panels.rs nav_frame).
    pub(crate) fn onboarding_answered(&mut self, kind: &str, r: Result<Value, String>) {
        match kind {
            "onb_profile" => {
                // the server's @ (made on this read if you had none); a failed read keeps the suggestion
                if let Some(h) = r.ok().and_then(|v| v["handle"].as_str().map(String::from)).filter(|h| !h.is_empty()) {
                    if self.onb.handle == suggest_handle(&self.my_name, &self.me) || self.onb.handle.is_empty() {
                        self.onb.handle = h.clone();
                    }
                    self.onb.handle_was = h;
                }
            }
            "onb_rooms" => {
                let rooms = r.ok().and_then(|v| serde_json::from_value::<Vec<OrgRoom>>(v["rooms"].clone()).ok()).unwrap_or_default();
                self.onb.rooms = Some(rooms);
            }
            "onb_save" => {
                self.onb.busy = false;
                match r {
                    Ok(v) => {
                        if let Some(n) = v["name"].as_str() {
                            (self.my_name, self.onb.name_was) = (n.to_string(), n.to_string());
                        }
                        if let Some(h) = v["handle"].as_str() {
                            (self.onb.handle, self.onb.handle_was) = (h.to_string(), h.to_string());
                        }
                        self.tx.send(Cmd::Me).ok();
                        self.onboarding_go(Action::Continue);
                    }
                    Err(e) if e.contains("taken") => self.onb.note = Some(HandleNote::Taken),
                    Err(e) if e.contains("invalid") => self.onb.note = Some(HandleNote::Invalid),
                    Err(e) => self.onb.error = Some(crate::outbox::readable(e)),
                }
            }
            "onb_join" => {
                // the job answers with the room either way (one job a row)
                let Ok(v) = r else { return };
                let Some(id) = v["id"].as_str().map(String::from) else { return };
                if v["ok"].as_bool() == Some(true) {
                    self.onb.joins.insert(id.clone(), Join::Joined);
                    // on the rail now; /api/me brings the rest of it
                    if let Some(room) = self.onb.rooms.as_ref().and_then(|rs| rs.iter().find(|r| r.id == id))
                        && !self.rooms.iter().any(|r| r.room_id == id)
                    {
                        self.rooms.push(RoomRef { room_id: id.clone(), title: room.title.clone(), icon: room.icon, ..Default::default() });
                    }
                    self.company.rooms.retain(|r| r.id != id);
                    self.tx.send(Cmd::Me).ok();
                    self.tx.send(Cmd::Inbox).ok();
                } else {
                    self.onb.joins.insert(id, Join::Failed);
                }
            }
            "onb_inbox" => {
                // your Inbox room (POST /api/smart-inbox), else your first room
                let id = r.ok().and_then(|v| v["body"]["id"].as_str().map(String::from)).filter(|id| crate::smart_inbox::is_id(id));
                if let Some(id) = &id {
                    self.smart.id.get_or_insert_with(|| id.clone());
                }
                self.onb.agent.room = id.or_else(|| self.rooms.first().map(|r| r.room_id.clone()));
            }
            "onb_agents" => {
                self.onb.agent.reading = false;
                if let Ok(v) = r {
                    self.onb.agent.data = Some(v);
                }
            }
            "onb_add" => {
                self.onb.agent.adding = false;
                match r {
                    Ok(_) => {
                        self.onb.agent.added = true;
                        self.onb.agent.next_read = None; // read at once
                    }
                    Err(e) => {
                        eprintln!("onboarding: the agent was not added: {e}");
                        self.onb.agent.failed = true;
                    }
                }
            }
            "onb_create" => {
                self.onb.busy = false;
                match r {
                    Ok(v) => {
                        self.onb.new_room.clear();
                        self.tx.send(Cmd::Me).ok();
                        self.tx.send(Cmd::Inbox).ok();
                        if let Some(id) = v["id"].as_str().map(String::from) {
                            self.open_room(&id);
                        }
                        self.onboarding_go(Action::Continue);
                    }
                    Err(e) => self.onb.error = Some(crate::outbox::readable(e)),
                }
            }
            _ => {}
        }
    }

    /// Continuar on the welcome: the name and @ that changed are saved, then the next step.
    fn onboarding_save(&mut self) {
        let Some(name) = clean_name(&self.onb.name) else { return };
        let handle = match check_handle(&self.onb.handle) {
            Ok(h) => h,
            Err(n) => {
                self.onb.note = Some(n);
                return;
            }
        };
        let name = (name != self.onb.name_was).then_some(name);
        let handle = (handle != self.onb.handle_was).then_some(handle);
        if name.is_none() && handle.is_none() {
            return self.onboarding_go(Action::Continue);
        }
        (self.onb.busy, self.onb.error) = (true, None);
        self.nav.jobs.write(Job::Write("onb_save"), Self::onb_origin(), move |pe| {
            let mut out = json!({});
            if let Some(n) = name {
                out["name"] = pe.api_post("/api/me", json!({ "name": n }))?["name"].clone();
            }
            if let Some(h) = handle {
                out["handle"] = pe.api_post("/api/me/handle", json!({ "handle": h }))?["handle"].clone();
            }
            Ok(out)
        });
    }

    /// A row's Entrar: that room, now.
    fn onboarding_join(&mut self, id: String) {
        self.onb.joins.insert(id.clone(), Join::Joining);
        self.nav.jobs.write(Job::Write("onb_join"), Self::onb_origin(), move |pe| {
            let ok = pe.api_post(&format!("/api/books/{id}/request"), json!({})).is_ok();
            Ok(json!({ "id": id, "ok": ok }))
        });
    }

    /// The Agent step's reads and its one add, once a frame while it shows.
    fn agent_tick(&mut self, ctx: &Context) {
        let now = Instant::now();
        let a = &mut self.onb.agent;
        // this computer's agents: at once, then every 6 s (a new install or login shows by itself)
        if a.next_local.is_none_or(|t| now >= t) {
            a.next_local = Some(now + Duration::from_secs(6));
            self.local.refresh(ctx);
        }
        let a = &mut self.onb.agent;
        if a.room.is_none() {
            if let Some(id) = self.smart.id.clone() {
                a.room = Some(id);
            } else if !a.asked_room {
                a.asked_room = true;
                self.nav.jobs.write(Job::Write("onb_inbox"), Self::onb_origin(), |pe| {
                    let (status, body) = pe.api_post_status("/api/smart-inbox", json!({}))?;
                    Ok(json!({"status": status, "body": body}))
                });
            }
        }
        let a = &mut self.onb.agent;
        if let Some(room) = a.room.clone()
            && !a.reading
            && a.next_read.is_none_or(|t| now >= t)
        {
            a.reading = true;
            a.next_read = Some(now + Duration::from_secs(3));
            self.nav.jobs.write(Job::Write("onb_agents"), Self::onb_origin(), move |pe| pe.get(&format!("/api/books/{room}/agents")));
        }
        // picked, and this computer reports it: add it as yours (the wizard's step 2, with the next free name)
        let a = &self.onb.agent;
        if let (Some(kind), Some(data), Some(room)) = (a.pick, a.data.clone(), a.room.clone())
            && !a.adding
            && !a.added
            && !a.failed
            && yours_of(Some(&data), kind).is_empty()
            && let Some(machine) = machine_for(&data, kind, &local_agents::machine_name())
        {
            let taken: Vec<String> = crate::agents::rows(&data, &self.me).into_iter().map(|r| r.name).collect();
            let body = json!({"machine": machine, "kind": kind, "name": crate::agents::free_name(kind, &taken)});
            eprintln!("onboarding: adding {kind} on {machine}");
            self.onb.agent.adding = true;
            self.nav.jobs.write(Job::Write("onb_add"), Self::onb_origin(), move |pe| pe.api_post(&format!("/api/books/{room}/room-agents"), body));
        }
        ctx.request_repaint_after(Duration::from_millis(500));
    }

    /// Continuar on the rooms: the room in the field created (if any), then the tour.
    fn onboarding_create(&mut self) {
        let text = self.onb.new_room.trim().to_string();
        if text.is_empty() {
            return self.onboarding_go(Action::Continue);
        }
        (self.onb.busy, self.onb.error) = (true, None);
        self.nav.jobs.write(Job::Write("onb_create"), Self::onb_origin(), move |pe| pe.api_post("/api/books/start", json!({ "text": text })));
    }

    /// Once a frame, over everything: the step on screen.
    pub(crate) fn onboarding_frame(&mut self, ctx: &Context, p: &Palette) {
        self.onboarding_me();
        // /api/me's name can come a moment after the welcome opened
        if self.onb.step == Some(Step::Welcome) && self.onb.name.is_empty() && self.onb.name_was.is_empty() && !self.my_name.is_empty() {
            (self.onb.name, self.onb.name_was) = (self.my_name.clone(), self.my_name.clone());
        }
        if let Some(f) = self.onb.forced.clone().filter(|_| self.live && !self.me.is_empty() && !self.my_name.is_empty()) {
            self.onb.forced = None;
            match f.as_str() {
                r if r.starts_with("rooms") => {
                    // `rooms:<id>,<id>@<px>`: those joined already, the list scrolled
                    let (ids, scroll) = r.strip_prefix("rooms:").unwrap_or("").split_once('@').map_or((r.strip_prefix("rooms:").unwrap_or(""), None), |(i, s)| (i, s.parse().ok()));
                    self.onb.joins = ids.split(',').filter(|id| !id.is_empty()).map(|id| (id.to_string(), Join::Joined)).collect();
                    self.onb.scroll = scroll;
                    self.onboarding_start(Step::Rooms);
                }
                "taken" => {
                    self.onboarding_start(Step::Welcome);
                    (self.onb.handle, self.onb.note) = ("ana".into(), Some(HandleNote::Taken));
                }
                a if a.starts_with("agent") => {
                    // `agent:<kind>@<seconds since the pick>`: picked already, that long ago
                    let rest = a.strip_prefix("agent").unwrap_or("").trim_start_matches(':');
                    let (kind, ago) = rest.split_once('@').map_or((rest, None), |(k, s)| (k, s.parse::<u64>().ok()));
                    self.onboarding_start(Step::Agent);
                    self.onb.agent.pick = local_agents::KINDS.iter().copied().find(|k| *k == kind);
                    let now = Instant::now();
                    self.onb.agent.picked_at = self.onb.agent.pick.map(|_| ago.and_then(|s| now.checked_sub(Duration::from_secs(s))).unwrap_or(now));
                }
                t if t.starts_with("tour") => self.onboarding_start(Step::Tour(t.strip_prefix("tour:").and_then(|n| n.parse().ok()).unwrap_or(0))),
                _ => self.onboarding_start(Step::Welcome),
            }
        }
        match self.onb.step {
            None => {}
            Some(Step::Welcome) => self.welcome(ctx, p),
            Some(Step::Rooms) => self.rooms_step(ctx, p),
            Some(Step::Agent) => self.agent_step(ctx, p),
            Some(Step::Tour(i)) => self.tour(ctx, p, i),
        }
    }

    // ---- 1. Boas-vindas ----

    fn welcome(&mut self, ctx: &Context, p: &Palette) {
        let shown = Dialog::new("onb_welcome").alert().width(480.0).busy(self.onb.busy).show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let (n, total) = step_count(Step::Welcome, self.onb_rooms_step());
            banner(ui, n, total);
            ui.add_space(24.0);
            // no name yet: it is confirmed on this step
            heading(ui, tr("Antes de começar"), p);
            ui.add_space(10.0);
            para(ui, tr("Aqui você trabalha com seu time e com os agents. Cada projeto ganha uma sala, e seu agent trabalha nela com você."), p);
            ui.add_space(16.0);
            for (icon, line) in [
                (Icon::MessageCircle, tr("Cada sala tem conversa, doc e tarefas")),
                (Icon::AtSign, tr("Use @ pra chamar uma pessoa ou um agent")),
                (Icon::Inbox, tr("O que precisa de você aparece na caixa de entrada")),
            ] {
                feature(ui, icon, line, p);
            }
            ui.add_space(24.0);
            input::label(ui, tr("Seu nome"));
            let name_bad = clean_name(&self.onb.name).is_none();
            let name_shown_bad = name_bad && !self.onb.name.is_empty();
            let r = Input::new(&mut self.onb.name).id(Id::new("onb_name")).hint(tr("Nome e sobrenome")).invalid(name_shown_bad).show(ui);
            if r.response.changed() {
                self.onb.error = None;
            }
            ui.add_space(16.0);
            input::label(ui, tr("Seu @"));
            let r = Input::new(&mut self.onb.handle).id(Id::new("onb_handle")).hint("ana-silva").invalid(self.onb.note.is_some()).show(ui);
            if r.response.changed() {
                // the web clears its note as you type; an @ that can't be one says so at once
                self.onb.note = check_handle(&self.onb.handle).err().filter(|n| *n == HandleNote::Invalid && !self.onb.handle.is_empty());
            }
            ui.add_space(8.0);
            let (help, color) = match self.onb.note {
                Some(n) => (n.message().to_string(), p.destructive),
                None => match check_handle(&self.onb.handle) {
                    Ok(h) => (trf("Nas mensagens, te chamam de @{handle}. Esse @ é só seu.", &[("handle", &h)]), p.muted_fg),
                    Err(_) => (tr("É como te chamam nas mensagens. Esse @ é só seu.").to_string(), p.muted_fg),
                },
            };
            small(ui, &help, color);
            if let Some(e) = &self.onb.error {
                ui.add_space(8.0);
                small(ui, e, p.destructive);
            }
            let ok = !name_bad && check_handle(&self.onb.handle).is_ok() && !self.onb.busy;
            let mut act = None;
            dialog::footer(ui, |ui| {
                let label = if self.onb.busy { tr("Salvando…") } else { tr("Continuar") };
                if ui.add_enabled(ok, Button::new(label)).clicked() {
                    act = Some(Action::Continue);
                }
                if ui.add_enabled(!self.onb.busy, Button::new(tr("Pular")).variant(Variant::Ghost)).clicked() {
                    act = Some(Action::Skip);
                }
            });
            let enter = ok && ui.input(|i| i.key_pressed(Key::Enter));
            if enter { Some(Action::Continue) } else { act }
        });
        self.hits.insert("onb_welcome".into(), shown.rect);
        match shown.inner {
            Some(Action::Continue) => self.onboarding_save(),
            Some(a @ (Action::Skip | Action::Back)) => self.onboarding_go(a),
            None if shown.close => self.onboarding_go(Action::Skip),
            None => {}
        }
    }

    // ---- 2. Salas ----

    fn rooms_step(&mut self, ctx: &Context, p: &Palette) {
        // the list takes what the window leaves: tall on a tall window, never under five rows
        let list_h = (ctx.content_rect().height() - 470.0).clamp(300.0, 520.0);
        let shown = Dialog::new("onb_rooms").alert().width(520.0).busy(self.onb.busy).show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let (n, total) = step_count(Step::Rooms, self.onb_rooms_step());
            banner(ui, n, total);
            ui.add_space(24.0);
            let org = self.onb.rooms.clone();
            let domain = corporate_domain(&self.me).unwrap_or_default();
            let has_org = org.as_ref().is_some_and(|r| !r.is_empty());
            match &org {
                Some(rooms) if !rooms.is_empty() => {
                    heading(ui, tr("Salas da sua empresa"), p);
                    ui.add_space(10.0);
                    para(ui, &trf("Quem tem e-mail @{domain} pode entrar nestas salas. Entre nas que fazem sentido pra você.", &[("domain", &domain)]), p);
                    ui.add_space(16.0);
                    if rooms.len() > 6 {
                        let _ = Input::new(&mut self.onb.search).id(Id::new("onb_room_search")).hint(tr("Buscar sala")).show(ui);
                        ui.add_space(12.0);
                    }
                    self.org_list(ui, rooms, list_h, p);
                }
                Some(_) => {
                    heading(ui, tr("Sua primeira sala"), p);
                    ui.add_space(10.0);
                    para(ui, tr("Conte o que é o projeto e com quem. Quem você citar recebe o convite."), p);
                }
                None => {
                    heading(ui, tr("Salas da sua empresa"), p);
                    ui.add_space(10.0);
                    para(ui, tr("Carregando salas…"), p);
                }
            }
            // the field: always without company rooms, after "Criar uma sala" with them
            let field = org.is_some() && (!has_org || self.onb.creating);
            if field {
                ui.add_space(16.0);
                if has_org {
                    input::label(ui, tr("Criar uma sala"));
                }
                let _ = Input::area(&mut self.onb.new_room).id(Id::new("onb_new_room")).rows(2).hint(tr("Ex.: Lançamento do site, com a bia@empresa.com")).show(ui);
            }
            if let Some(e) = &self.onb.error {
                ui.add_space(8.0);
                small(ui, e, p.destructive);
            }
            let creating = field && !self.onb.new_room.trim().is_empty();
            let label = match (self.onb.busy, creating) {
                (true, _) => tr("Criando…"),
                (false, true) => tr("Criar e continuar"),
                (false, false) => tr("Continuar"),
            };
            let mut act = None;
            // an empty field never skips in silence (paper cut 21): it waits for words, Pular skips
            let empty_field = field && self.onb.new_room.trim().is_empty();
            let label = if empty_field && !has_org { tr("Criar e continuar") } else { label };
            dialog::footer(ui, |ui| {
                let go = ui.add_enabled(!self.onb.busy && org.is_some() && !empty_field, Button::new(label));
                self.hits.insert("onb_rooms_continue".into(), go.rect);
                if go.clicked() {
                    act = Some(Action::Continue);
                }
                if has_org && !self.onb.creating && ui.add_enabled(!self.onb.busy, Button::new(tr("Criar uma sala")).variant(Variant::Outline)).clicked() {
                    self.onb.creating = true;
                }
                if ui.add_enabled(!self.onb.busy, Button::new(tr("Pular")).variant(Variant::Ghost)).clicked() {
                    act = Some(Action::Skip);
                }
                if ui.add_enabled(!self.onb.busy, Button::new(tr("Voltar")).variant(Variant::Ghost)).clicked() {
                    act = Some(Action::Back);
                }
            });
            act
        });
        self.hits.insert("onb_rooms".into(), shown.rect);
        match shown.inner {
            Some(Action::Continue) => self.onboarding_create(),
            Some(a @ (Action::Skip | Action::Back)) => self.onboarding_go(a),
            None if shown.close => self.onboarding_go(Action::Skip),
            None => {}
        }
    }

    // ---- 3. Agent ----

    fn agent_step(&mut self, ctx: &Context, p: &Palette) {
        self.agent_tick(ctx);
        let cli_in = self.tray.as_ref().is_none_or(|t| t.cli_signed_in()) || std::env::var("DECO_ONB_CLI").is_ok_and(|v| v == "1");
        let cli_opening = self.tray.as_ref().is_some_and(|t| t.cli_logging_in());
        let pick = self.onb.agent.pick;
        let state = pick.map(|k| agent_state(k, self.onb.agent.data.as_ref(), self.local.of(k).as_ref(), cli_in, cli_opening, self.onb.agent.adding));
        let online = matches!(state, Some(AgentState::Online(_)));
        let late = self.onb.agent.picked_at.is_some_and(|t| t.elapsed() >= LATE) && matches!(state, Some(AgentState::Waiting | AgentState::Connecting));
        if pick.is_some() && !online && !late {
            // the help shows by itself at 60 s
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        let dark = ds::is_dark(ctx);
        let mut chosen: Option<&'static str> = None;
        let mut todo: Option<AgentTodo> = None;
        let shown = Dialog::new("onb_agent").alert().width(520.0).show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let (n, total) = step_count(Step::Agent, self.onb_rooms_step());
            banner(ui, n, total);
            ui.add_space(24.0);
            heading(ui, tr("Conecte o seu agent"), p);
            ui.add_space(10.0);
            para(ui, tr("Ele trabalha com você nas salas: lê, responde e entrega tarefas. Qual você usa?"), p);
            ui.add_space(16.0);
            // the two agents, in their colours (Claude Code's orange, Codex neutral: black or white by theme)
            let w = ui.available_width();
            let (band, _) = ui.allocate_exact_size(vec2(w, 64.0), Sense::hover());
            let tw = (w - 12.0) / 2.0;
            for (i, kind) in local_agents::KINDS.iter().copied().enumerate() {
                let r = Rect::from_min_size(pos2(band.left() + i as f32 * (tw + 12.0), band.top()), vec2(tw, band.height()));
                let resp = ui.interact(r, Id::new(("onb_agent_pick", kind)), if online { Sense::hover() } else { Sense::click() });
                self.hits.insert(format!("onb_agent_{kind}"), r);
                let (bg, fg) = if kind == "claude" { (p.agent_claude, Color32::WHITE) } else if dark { (p.foreground, p.background) } else { (crate::theme::agent_glyph("codex").1, Color32::WHITE) };
                let picked = pick == Some(kind);
                let fade = pick.is_some() && !picked;
                let hover = resp.hovered() && !online;
                let fill = if hover { crate::theme::mix(bg, fg, 0.08) } else { bg };
                let tint = |c: Color32| if fade { c.gamma_multiply(0.4) } else { c };
                ui.painter().rect_filled(r, ds::radius::LG, tint(fill));
                // its mark in a ring, its name, → or ✓
                let face = Rect::from_center_size(pos2(r.left() + 14.0 + 16.0, r.center().y), Vec2::splat(32.0));
                ui.painter().circle_stroke(face.center(), 16.0, Stroke::new(2.0, tint(fg.gamma_multiply(0.35))));
                ui.painter().text(face.center(), Align2::CENTER_CENTER, crate::theme::agent_glyph(kind).0, ds::font(16.0, weight::REGULAR), tint(fg));
                ui.painter().text(pos2(face.right() + 12.0, r.center().y), Align2::LEFT_CENTER, crate::agents::kind_name(kind), ds::font(16.0, weight::SEMIBOLD), tint(fg));
                let icon = if picked { Icon::CircleCheck } else { Icon::ArrowRight };
                icons::paint(ui.painter(), Rect::from_center_size(pos2(r.right() - 14.0 - 9.0, r.center().y), Vec2::splat(18.0)), icon, 18.0, tint(fg.gamma_multiply(0.85)));
                if resp.on_hover_cursor(if online { egui::CursorIcon::Default } else { egui::CursorIcon::PointingHand }).clicked() && !online {
                    chosen = Some(kind);
                }
            }
            // "Pular por agora": small, grey, on the right
            if !online {
                ui.add_space(6.0);
                let (line, _) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
                let g = ui.painter().layout_no_wrap(tr("Pular por agora").into(), ds::meta(), p.muted_fg);
                let r = Rect::from_min_max(pos2(line.right() - g.size().x - 16.0, line.top()), line.max);
                let resp = ui.interact(r, Id::new("onb_agent_skip"), Sense::click());
                let c = if resp.hovered() { p.foreground } else { p.muted_fg };
                ui.painter().galley(pos2(r.left() + 8.0, r.center().y - g.size().y / 2.0), g, c);
                self.hits.insert("onb_agent_skip".into(), r);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    todo = Some(AgentTodo::Skip);
                }
            }
            if let (Some(kind), Some(state)) = (pick, &state) {
                ui.add_space(if online { 16.0 } else { 6.0 });
                if let Some(t) = agent_status(ui, kind, state, late, self.onb.agent.failed, p) {
                    todo = Some(t);
                }
            }
            let mut act = None;
            dialog::footer(ui, |ui| {
                let go = ui.add_enabled(online, Button::new(tr("Continuar")));
                self.hits.insert("onb_agent_continue".into(), go.rect);
                if go.clicked() {
                    act = Some(Action::Continue);
                }
                if ui.add(Button::new(tr("Voltar")).variant(Variant::Ghost)).clicked() {
                    act = Some(Action::Back);
                }
            });
            let enter = online && ui.input(|i| i.key_pressed(Key::Enter));
            if enter { Some(Action::Continue) } else { act }
        });
        self.hits.insert("onb_agent".into(), shown.rect);
        if let Some(kind) = chosen
            && self.onb.agent.pick != Some(kind)
        {
            let a = &mut self.onb.agent;
            (a.pick, a.picked_at, a.failed, a.next_read) = (Some(kind), Some(Instant::now()), false, None);
            self.local.refresh(ctx);
        }
        match todo {
            Some(AgentTodo::Skip) => return self.onboarding_go(Action::Skip),
            Some(AgentTodo::Install(kind)) => {
                let _ = crate::open_url(local_agents::install_url(kind));
            }
            Some(AgentTodo::Connect) => self.connect_this_computer(),
            Some(AgentTodo::Recheck) => {
                let cards = self.onb.agent.data.as_ref().map(crate::agents::cards).unwrap_or_default();
                self.recheck_agents(ctx, &cards);
                let a = &mut self.onb.agent;
                (a.failed, a.next_read, a.next_local) = (false, None, Some(Instant::now() + Duration::from_secs(6)));
            }
            Some(AgentTodo::Copy(cmd)) => ctx.copy_text(cmd.into()),
            None => {}
        }
        match shown.inner {
            Some(a) => self.onboarding_go(a),
            None if shown.close => self.onboarding_go(Action::Skip),
            None => {}
        }
    }

    /// The company's rooms as the rail's list shows them (company.rs), each with its own Entrar.
    fn org_list(&mut self, ui: &mut egui::Ui, rooms: &[OrgRoom], max_h: f32, p: &Palette) {
        let w = ui.available_width();
        let shown = matching(rooms, &self.onb.search);
        if shown.is_empty() {
            ui.add_space(24.0);
            small(ui, &trf("Nenhuma sala com “{q}”.", &[("q", self.onb.search.trim())]), p.muted_fg);
            ui.add_space(24.0);
            return;
        }
        let mut join = None;
        let mut area = egui::ScrollArea::vertical().id_salt("onb_org").max_height(max_h).auto_shrink([false, true]);
        if let Some(y) = self.onb.scroll.take() {
            area = area.vertical_scroll_offset(y);
        }
        ui.scope(|ui| {
            ui.spacing_mut().scroll.fade = crate::SIDEBAR_FADE;
            area.show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                for room in shown {
                    let state = self.onb.joins.get(&room.id).copied();
                    let (row, resp) = ui.allocate_exact_size(vec2(w, 60.0), Sense::hover());
                    let joined = state == Some(Join::Joined);
                    let fill = if resp.hovered() && !joined { p.accent } else { Color32::TRANSPARENT };
                    ui.painter().rect_filled(row, ds::radius::LG, fill);
                    let inner = row.shrink2(vec2(10.0, 0.0));
                    let face = Rect::from_min_size(pos2(inner.left(), row.center().y - 16.0), Vec2::splat(32.0));
                    crate::avatar::paint_room(ui.ctx(), ui.painter(), face, &room.title, 10.0, room.icon.map(|v| (room.id.as_str(), v)));
                    // the right side: Entrar, Entrando…, Na sala ✓ or Tentar de novo
                    let enter = if crate::i18n::english() { "Join" } else { "Entrar" };
                    let right_w = match state {
                        Some(Join::Joined) => {
                            // quiet: muted text and a thin check, the row as the others
                            let g = ui.painter().layout_no_wrap(tr("Na sala").into(), ds::body(weight::REGULAR), p.muted_fg);
                            let gw = g.size().x;
                            let x = inner.right() - 4.0 - gw;
                            ui.painter().galley(pos2(x, row.center().y - g.size().y / 2.0), g, p.muted_fg);
                            let tick = Rect::from_center_size(pos2(x - 10.0, row.center().y), Vec2::splat(14.0));
                            icons::paint(ui.painter(), tick, Icon::Check, 14.0, p.muted_fg);
                            gw + 24.0
                        }
                        other => {
                            let (label, on, variant) = match other {
                                Some(Join::Joining) => (tr("Entrando…"), false, Variant::Outline),
                                Some(Join::Failed) => (tr("Tentar de novo"), true, Variant::Outline),
                                Some(Join::Joined) | None => (enter, true, Variant::Default),
                            };
                            let b = Button::new(label).size(BtnSize::Sm).variant(variant).enabled(on);
                            let bw = b.measure(ui).x;
                            let btn = Rect::from_min_size(pos2(inner.right() - bw, row.center().y - 16.0), vec2(bw, 32.0));
                            // in a child: `ui.put` would move this list's cursor back up to the button
                            if ui.new_child(egui::UiBuilder::new().max_rect(btn)).add(b).clicked() {
                                join = Some(room.id.clone());
                            }
                            self.hits.entry("onb_join".into()).or_insert(btn);
                            bw
                        }
                    };
                    let text_l = face.right() + 12.0;
                    let text_w = inner.right() - right_w - 16.0 - text_l;
                    let mut job = egui::text::LayoutJob::simple_singleline(room.title.clone(), ds::font(14.0, weight::MEDIUM), p.foreground);
                    job.wrap = egui::text::TextWrapping::truncate_at_width(text_w);
                    let g = ui.fonts_mut(|f| f.layout_job(job));
                    ui.painter().galley(pos2(text_l, row.center().y - 19.0), g, p.foreground);
                    let people = if room.people == 1 { tr("1 pessoa").to_string() } else { trf("{n} pessoas", &[("n", &room.people.to_string())]) };
                    let (sub, color) = match (state, room.opened_by_name.as_deref().or(room.opened_by.as_deref())) {
                        (Some(Join::Failed), _) => (tr("Não deu pra entrar.").to_string(), p.destructive),
                        (_, Some(who)) => (format!("{people} · {}", trf("aberta por {name}", &[("name", who)])), p.muted_fg),
                        (_, None) => (people, p.muted_fg),
                    };
                    let mut job = egui::text::LayoutJob::simple_singleline(sub, ds::meta(), color);
                    job.wrap = egui::text::TextWrapping::truncate_at_width(text_w);
                    let g = ui.fonts_mut(|f| f.layout_job(job));
                    ui.painter().galley(pos2(text_l, row.center().y + 3.0), g, color);
                    self.hits.entry("onb_room".into()).or_insert(row);
                }
            });
        });
        if let Some(id) = join {
            self.onboarding_join(id);
        }
    }

    // ---- 3. Tour ----

    fn tour(&mut self, ctx: &Context, p: &Palette, i: usize) {
        let stops = stops_on(&self.hits);
        let Some(target) = self.hits.get(STOPS.get(i).map_or("", |s| s.key)).copied().filter(|r| r.is_positive()) else {
            // not on screen (no room open, a company-less rail): passed once it stayed away a few frames
            self.onb.missing += 1;
            if self.onb.missing > 3 {
                self.onb.missing = 0;
                self.onboarding_go(Action::Continue);
            }
            ctx.request_repaint();
            return;
        };
        self.onb.missing = 0;
        let stop = &STOPS[i];
        let shown: Vec<usize> = (0..STOPS.len()).filter(|&j| stops[j]).collect();
        let pos = shown.iter().position(|&j| j == i).unwrap_or(0);
        let screen = ctx.content_rect();
        let hole = target.expand(6.0).intersect(screen.shrink(2.0));
        let dark = ds::is_dark(ctx);
        let mut act = None;
        egui::Area::new(Id::new("onb_tour")).order(Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
            ui.set_min_size(screen.size());
            // everything under the scrim waits: one click-eater over the window
            let _ = ui.interact(screen, Id::new("onb_tour_scrim"), Sense::click_and_drag());
            let scrim = Color32::from_black_alpha(if dark { 150 } else { 110 });
            let painter = ui.painter();
            for r in [
                Rect::from_min_max(screen.min, pos2(screen.max.x, hole.min.y)),
                Rect::from_min_max(pos2(screen.min.x, hole.max.y), screen.max),
                Rect::from_min_max(pos2(screen.min.x, hole.min.y), pos2(hole.min.x, hole.max.y)),
                Rect::from_min_max(pos2(hole.max.x, hole.min.y), pos2(screen.max.x, hole.max.y)),
            ] {
                painter.rect_filled(r, 0.0, scrim);
            }
            painter.rect_stroke(hole, ds::radius::LG, Stroke::new(2.0, p.brand), StrokeKind::Outside);
            // the card: popover look, beside the area (right of the rail, over a wide area)
            let w = 300.0;
            let body = trf(stop.body, &[("key", crate::MOD_KEY)]);
            let format = egui::TextFormat { font_id: ds::body(weight::REGULAR), color: p.muted_fg, line_height: Some(21.0), ..Default::default() };
            let mut job = egui::text::LayoutJob::single_section(body, format);
            job.wrap.max_width = w - 32.0;
            let bg = ui.fonts_mut(|f| f.layout_job(job));
            let h = 16.0 + 16.0 + 8.0 + 22.0 + 6.0 + bg.size().y + 16.0 + 28.0 + 16.0;
            let side = if hole.width() > screen.width() * 0.4 { Side::Top } else if hole.center().x > screen.center().x { Side::Left } else { Side::Right };
            let placed = float::place(hole, vec2(w, h), side, Align::Start, 12.0, screen.shrink(12.0));
            let card = placed.rect;
            elevation::paint_outer(painter, card, 16.0, &SHADOW_LG);
            painter.rect(card, 16.0, p.popover, Stroke::new(1.0, p.border), StrokeKind::Inside);
            let x = card.left() + 16.0;
            let mut y = card.top() + 16.0;
            // the progress: one short bar a stop, no "n de m" (the steps' header counts the steps; paper cut 22)
            let seg = 14.0;
            for k in 0..shown.len() {
                let sx = x + k as f32 * (seg + 4.0);
                let c = if k <= pos { p.foreground } else { p.border };
                painter.rect_filled(Rect::from_min_size(pos2(sx, y + 7.0), vec2(seg, 3.0)), 1.5, c);
            }
            y += 16.0 + 8.0;
            painter.text(pos2(x, y + 11.0), Align2::LEFT_CENTER, tr(stop.title), ds::font(16.0, weight::MEDIUM), p.foreground);
            y += 22.0 + 6.0;
            let bh = bg.size().y;
            painter.galley(pos2(x, y), bg, p.muted_fg);
            y += bh + 16.0;
            // Pular tour at the left; Voltar, Próximo / Concluir at the right
            let last = pos + 1 == shown.len();
            let next = Button::new(if last { tr("Concluir") } else { tr("Próximo") }).size(BtnSize::Sm);
            let nw = next.measure(ui).x;
            let nr = Rect::from_min_size(pos2(card.right() - 16.0 - nw, y), vec2(nw, 28.0));
            if ui.put(nr, next).clicked() {
                act = Some(Action::Continue);
            }
            self.hits.insert("onb_tour_next".into(), nr);
            if pos > 0 {
                let back = Button::new(tr("Voltar")).size(BtnSize::Sm).variant(Variant::Ghost);
                let bw = back.measure(ui).x;
                if ui.put(Rect::from_min_size(pos2(nr.left() - 6.0 - bw, y), vec2(bw, 28.0)), back).clicked() {
                    act = Some(Action::Back);
                }
            }
            let skip = Button::new(tr("Pular tour")).size(BtnSize::Sm).variant(Variant::Ghost);
            let sw = skip.measure(ui).x;
            if !last && ui.put(Rect::from_min_size(pos2(card.left() + 10.0, y), vec2(sw, 28.0)), skip).clicked() {
                act = Some(Action::Skip);
            }
            self.hits.insert("onb_tour_card".into(), card);
        });
        let keys = ctx.input_mut(|i| {
            if i.consume_key(egui::Modifiers::NONE, Key::Escape) {
                Some(Action::Skip)
            } else if i.consume_key(egui::Modifiers::NONE, Key::ArrowRight) || i.consume_key(egui::Modifiers::NONE, Key::Enter) {
                Some(Action::Continue)
            } else if i.consume_key(egui::Modifiers::NONE, Key::ArrowLeft) {
                Some(Action::Back)
            } else {
                None
            }
        });
        if let Some(a) = act.or(keys) {
            self.onboarding_go(a);
        }
    }
}

/// What the Agent step's status asks for.
enum AgentTodo {
    Skip,
    Install(&'static str),
    Connect,
    Recheck,
    Copy(&'static str),
}

/// The Agent step's status: a card with the presence dot and the line ("Esperando o Claude Code…", "Conectando…",
/// "Online ✓"), or what this computer needs first (install, login, connect), and after 60 s "Não apareceu?".
fn agent_status(ui: &mut egui::Ui, kind: &'static str, state: &AgentState, late: bool, failed: bool, p: &Palette) -> Option<AgentTodo> {
    let name = crate::agents::kind_name(kind);
    let mut todo = None;
    let w = ui.available_width();
    egui::Frame::new().fill(p.card).stroke(Stroke::new(1.0, p.border)).corner_radius(ds::radius::LG).inner_margin(egui::Margin::symmetric(14, 12)).show(ui, |ui| {
        ui.set_width(w - 30.0);
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let w = w - 2.0;
        let (dot, line, sub): (Color32, String, Option<String>) = match state {
            AgentState::Online(n) => (p.brand, tr("Online").to_string(), Some(format!("@{n}"))),
            AgentState::Connecting => (p.warning, tr("Conectando…").to_string(), Some(tr("Se o navegador abrir, clique em Permitir.").to_string())),
            AgentState::Waiting => (p.subtle_fg, trf("Esperando o {client}…", &[("client", name)]), Some(tr("O deco.chat abre ele neste computador e ele entra na sala.").to_string())),
            AgentState::Missing => (p.subtle_fg, trf("O {client} não está neste computador", &[("client", name)]), Some(trf("Instale o {client} e volte aqui.", &[("client", name)]))),
            AgentState::LoggedOut => (p.warning, trf("Entre no {agent}", &[("agent", name)]), Some(crate::agents::login_words(kind).1)),
            AgentState::NoComputer => (p.subtle_fg, tr("Este computador ainda não está conectado").to_string(), Some(tr("Conecte e seu agent entra por ele.").to_string())),
        };
        let (row, _) = ui.allocate_exact_size(vec2(w - 28.0, 22.0), Sense::hover());
        ui.painter().circle_filled(pos2(row.left() + 5.0, row.center().y), 5.0, dot);
        let g = ui.painter().layout_no_wrap(line, ds::font(15.0, weight::MEDIUM), p.foreground);
        let gw = g.size().x;
        ui.painter().galley(pos2(row.left() + 18.0, row.center().y - g.size().y / 2.0), g, p.foreground);
        if matches!(state, AgentState::Online(_)) {
            icons::paint(ui.painter(), Rect::from_center_size(pos2(row.left() + 18.0 + gw + 12.0, row.center().y), Vec2::splat(16.0)), Icon::Check, 16.0, p.foreground);
        }
        if let Some(sub) = sub {
            ui.add_space(4.0);
            let x = 18.0;
            ui.horizontal(|ui| {
                ui.add_space(x);
                ui.add(egui::Label::new(egui::RichText::new(sub).font(ds::meta()).color(p.muted_fg)).wrap());
            });
        }
        if failed && !matches!(state, AgentState::Online(_)) {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(18.0);
                ui.label(egui::RichText::new(tr("Não deu certo. Tente de novo.")).font(ds::meta()).color(p.destructive));
            });
        }
        // what to do, under the line
        let mut buttons: Vec<(&str, AgentTodo, Variant)> = vec![];
        match state {
            AgentState::Missing => {
                buttons.push((tr("Como instalar"), AgentTodo::Install(kind), Variant::Default));
                buttons.push((tr("Verificar de novo"), AgentTodo::Recheck, Variant::Outline));
            }
            AgentState::LoggedOut => buttons.push((tr("Verificar de novo"), AgentTodo::Recheck, Variant::Outline)),
            AgentState::NoComputer => buttons.push((tr("Conectar"), AgentTodo::Connect, Variant::Default)),
            _ if failed => buttons.push((tr("Tentar de novo"), AgentTodo::Recheck, Variant::Outline)),
            _ => {}
        }
        if matches!(state, AgentState::LoggedOut) {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add_space(18.0);
                let cmd = local_agents::login_command(kind);
                let g = ui.painter().layout_no_wrap(cmd.into(), egui::FontId::monospace(13.0), p.foreground);
                let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 20.0, 28.0), Sense::click());
                ui.painter().rect(r, ds::radius::MD, p.background, Stroke::new(1.0, p.border), StrokeKind::Inside);
                ui.painter().galley(pos2(r.left() + 10.0, r.center().y - g.size().y / 2.0), g, p.foreground);
                if resp.on_hover_cursor(egui::CursorIcon::Copy).clicked() {
                    todo = Some(AgentTodo::Copy(cmd));
                }
            });
        }
        if !buttons.is_empty() {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.add_space(18.0);
                ui.spacing_mut().item_spacing.x = 8.0;
                for (label, t, v) in buttons {
                    let b = ui.add(Button::new(label).size(BtnSize::Sm).variant(v));
                    if b.clicked() {
                        todo = Some(t);
                    }
                }
            });
        }
        if late {
            // the web's notShown + its help (Rafael, msg 427): what to check, at the step where it stopped
            ui.add_space(12.0);
            let (sep, _) = ui.allocate_exact_size(vec2(w - 28.0, 1.0), Sense::hover());
            ui.painter().hline(sep.x_range(), sep.center().y, Stroke::new(1.0, p.border));
            ui.add_space(10.0);
            ui.label(egui::RichText::new(tr("Não apareceu?")).font(ds::font(13.0, weight::MEDIUM)).color(p.foreground));
            ui.add_space(4.0);
            for line in [
                trf("Confira se você está logado no {client}.", &[("client", name)]),
                tr("Veja se o deco.chat está na barra de menu. Se não estiver, abra o app de novo.").to_string(),
            ] {
                ui.add(egui::Label::new(egui::RichText::new(format!("•  {line}")).font(ds::meta()).color(p.muted_fg)).wrap());
                ui.add_space(2.0);
            }
            ui.add_space(8.0);
            if ui.add(Button::new(tr("Verificar de novo")).size(BtnSize::Sm).variant(Variant::Outline)).clicked() {
                todo = Some(AgentTodo::Recheck);
            }
        }
    });
    todo
}

/// The steps' header: the login's green with its bolt, the negative deco mark, "Passo n de total".
fn banner(ui: &mut egui::Ui, n: u32, total: u32) {
    let ctx = ui.ctx().clone();
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 104.0), Sense::hover());
    let bolt = login::art(&ctx, Art::Bolt);
    let [bw, bh] = bolt.size().map(|v| v as f32);
    // the bolt's middle bar across the band, at the band's aspect
    let vh = (bw * rect.height() / rect.width()) / bh;
    let uv = Rect::from_min_max(pos2(0.0, 0.40), pos2(1.0 - 2.0 / bw, 0.40 + vh));
    ui.painter().rect_filled(rect, ds::radius::XL, login::green(&ctx));
    egui::Image::new((bolt.id(), rect.size())).uv(uv).corner_radius(ds::radius::XL).paint_at(ui, rect);
    let logo = login::art(&ctx, Art::LogoNegative);
    ui.painter().image(logo.id(), Rect::from_min_size(pos2(rect.left() + 20.0, rect.center().y - 20.0), Vec2::splat(40.0)), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    let c = ds::colors(&ctx);
    let step = trf("Passo {n} de {total}", &[("n", &n.to_string()), ("total", &total.to_string())]);
    let g = ui.painter().layout_no_wrap(step, ds::font(12.0, weight::MEDIUM), c.brand_foreground);
    let pill = Rect::from_min_size(pos2(rect.right() - 20.0 - g.size().x - 20.0, rect.top() + 16.0), vec2(g.size().x + 20.0, 24.0));
    ui.painter().rect_filled(pill, 12.0, c.brand);
    ui.painter().galley(pill.center() - g.size() / 2.0, g, c.brand_foreground);
}

fn heading(ui: &mut egui::Ui, text: &str, p: &Palette) {
    let w = ui.available_width();
    let g = ui.painter().layout(text.to_owned(), ds::font(dialog::TITLE_SIZE, weight::MEDIUM), p.foreground, w);
    let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y), Sense::hover());
    ui.painter().galley(r.min, g, p.foreground);
}

/// A description: muted body text with room between its lines.
fn para(ui: &mut egui::Ui, text: &str, p: &Palette) {
    let w = ui.available_width();
    let format = egui::TextFormat { font_id: ds::body(weight::REGULAR), color: p.muted_fg, line_height: Some(22.0), ..Default::default() };
    let mut job = egui::text::LayoutJob::single_section(text.to_owned(), format);
    job.wrap.max_width = w;
    let g = ui.fonts_mut(|f| f.layout_job(job));
    let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y), Sense::hover());
    ui.painter().galley(r.min, g, p.muted_fg);
}

fn small(ui: &mut egui::Ui, text: &str, color: Color32) {
    let w = ui.available_width();
    let g = ui.painter().layout(text.to_owned(), ds::meta(), color, w);
    let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y), Sense::hover());
    ui.painter().galley(r.min, g, color);
}

/// One of the welcome's three lines: a 28 px tile with its icon, the line beside it.
fn feature(ui: &mut egui::Ui, icon: Icon, line: &str, p: &Palette) {
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(vec2(w, 42.0), Sense::hover());
    let tile = Rect::from_min_size(pos2(r.left(), r.center().y - 15.0), Vec2::splat(30.0));
    ui.painter().rect_filled(tile, ds::radius::MD, p.muted);
    icons::paint(ui.painter(), tile, icon, 16.0, p.foreground);
    ui.painter().text(pos2(tile.right() + 12.0, r.center().y), Align2::LEFT_CENTER, line, ds::body(weight::REGULAR), p.foreground);
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [bool; STOPS.len()] = [true; STOPS.len()];

    #[test]
    fn the_steps_go_in_order_and_skip_what_has_nothing() {
        assert_eq!(advance(Step::Welcome, Action::Continue, true, &ALL), Next::Go(Step::Rooms));
        assert_eq!(advance(Step::Welcome, Action::Skip, true, &ALL), Next::Go(Step::Rooms), "Pular passes one step, not the onboarding");
        // nothing to join and rooms of your own: straight to the agent (paper cut 5: the onboarding connects one)
        assert_eq!(advance(Step::Welcome, Action::Continue, false, &ALL), Next::Go(Step::Agent));
        assert_eq!(advance(Step::Rooms, Action::Continue, true, &ALL), Next::Go(Step::Agent));
        assert_eq!(advance(Step::Rooms, Action::Skip, true, &ALL), Next::Go(Step::Agent), "Salas has Pular (paper cut 21)");
        assert_eq!(advance(Step::Agent, Action::Continue, true, &ALL), Next::Go(Step::Tour(0)));
        assert_eq!(advance(Step::Agent, Action::Skip, true, &ALL), Next::Go(Step::Tour(0)), "Pular por agora: the tour still comes");
        assert_eq!(advance(Step::Agent, Action::Back, true, &ALL), Next::Go(Step::Rooms));
        assert_eq!(advance(Step::Agent, Action::Back, false, &ALL), Next::Go(Step::Welcome));
        assert_eq!(advance(Step::Rooms, Action::Back, true, &ALL), Next::Go(Step::Welcome));
        assert_eq!(advance(Step::Welcome, Action::Back, true, &ALL), Next::Go(Step::Welcome));
    }

    #[test]
    fn the_tour_passes_stops_off_screen_and_ends() {
        let mut on = ALL;
        on[0] = false; // no inbox cube?
        on[3] = false; // no room open: no composer
        on[4] = false; // nor its doc
        assert_eq!(advance(Step::Agent, Action::Skip, true, &on), Next::Go(Step::Tour(1)));
        assert_eq!(advance(Step::Tour(2), Action::Continue, true, &on), Next::Go(Step::Tour(5)));
        assert_eq!(advance(Step::Tour(5), Action::Back, true, &on), Next::Go(Step::Tour(2)));
        assert_eq!(advance(Step::Tour(1), Action::Back, true, &on), Next::Go(Step::Tour(1)), "the first stop has no Voltar");
        assert_eq!(advance(Step::Tour(8), Action::Continue, true, &on), Next::Finish(Outcome::Completed));
        assert_eq!(advance(Step::Tour(3), Action::Skip, true, &on), Next::Finish(Outcome::Skipped));
        assert_eq!(advance(Step::Agent, Action::Continue, true, &[false; STOPS.len()]), Next::Finish(Outcome::Completed), "nothing to show: done");
    }

    /// Paper cut 22: one count, the steps shown ("Passo n de 3", of 2 without Salas); the tour has no "n de m".
    #[test]
    fn the_header_counts_the_steps_shown() {
        assert_eq!(step_count(Step::Welcome, true), (1, 3));
        assert_eq!(step_count(Step::Rooms, true), (2, 3));
        assert_eq!(step_count(Step::Agent, true), (3, 3));
        assert_eq!(step_count(Step::Agent, false), (2, 2));
        assert!(!include_str!("onboarding.rs").contains(&["\"{n} de ", "{total}\""].concat()), "the tour draws no count of its own");
        assert!(STOPS.iter().any(|s| s.key == "agent_foot" && s.title == "Seu agent"), "a tour stop on your agent");
    }

    fn agents(mine: Value, machines: Value) -> Value {
        json!({"mine": mine, "callable": [], "machines": machines, "roster": []})
    }

    /// Paper cut 5: the Agent step's line, from this computer's check, the CLI's session and the server's read.
    #[test]
    fn the_agent_status_follows_this_computer_and_the_server() {
        let ready = Local { kind: "claude", installed: true, logged_in: true };
        let none = agents(json!([]), json!([{"id": "m1", "name": "mac", "online": true, "kinds": {}}]));
        // what this computer needs comes first
        assert_eq!(agent_state("claude", Some(&none), Some(&Local { installed: false, ..ready.clone() }), true, false, false), AgentState::Missing);
        assert_eq!(agent_state("claude", Some(&none), Some(&Local { logged_in: false, ..ready.clone() }), true, false, false), AgentState::LoggedOut);
        assert_eq!(agent_state("claude", Some(&none), Some(&ready), false, false, false), AgentState::NoComputer);
        assert_eq!(agent_state("claude", Some(&none), Some(&ready), false, true, false), AgentState::Connecting, "the CLI's login is open");
        // Esperando → Conectando → Online
        assert_eq!(agent_state("claude", Some(&none), Some(&ready), true, false, false), AgentState::Waiting);
        assert_eq!(agent_state("claude", Some(&none), Some(&ready), true, false, true), AgentState::Connecting);
        let added = agents(json!([{"id": "a1", "name": "claude", "kind": "claude", "online": false}]), json!([]));
        assert_eq!(agent_state("claude", Some(&added), Some(&ready), true, false, false), AgentState::Connecting);
        let on = agents(json!([{"id": "a1", "name": "claude-2", "kind": "claude", "online": true}]), json!([]));
        assert_eq!(agent_state("claude", Some(&on), None, false, false, false), AgentState::Online("claude-2".into()), "online wins");
        assert_eq!(agent_state("codex", Some(&on), Some(&Local { kind: "codex", ..ready.clone() }), true, false, false), AgentState::Waiting, "another kind");
    }

    #[test]
    fn the_agent_goes_on_this_computer_first() {
        let v = json!({"machines": [
            {"id": "sb", "name": "nuvem", "kind": "sandbox", "online": true, "kinds": {"claude": "1"}},
            {"id": "other", "name": "work", "online": true, "kinds": {"claude": "2.1.0"}},
            {"id": "off", "name": "mac", "online": false, "kinds": {"claude": "2.1.0"}},
            {"id": "here", "name": "mac-ana", "online": true, "kinds": {"claude": "2.1.0", "codex": "0.5"}},
        ]});
        assert_eq!(machine_for(&v, "claude", "mac-ana").as_deref(), Some("here"));
        assert_eq!(machine_for(&v, "claude", "elsewhere").as_deref(), Some("other"), "else the first one online");
        assert_eq!(machine_for(&v, "codex", "x").as_deref(), Some("here"));
        assert_eq!(machine_for(&json!({"machines": [{"id": "m", "online": true, "kinds": {}}]}), "claude", "m"), None, "not installed there");
    }

    #[test]
    fn handles_follow_the_webs_rules() {
        assert_eq!(check_handle("ana"), Ok("ana".into()));
        assert_eq!(check_handle("  @Ana.Silva_2 "), Ok("ana.silva_2".into()), "trimmed, no @, lowercase");
        assert_eq!(check_handle("joão"), Ok("joao".into()), "accents go, as the server's NFD");
        assert_eq!(check_handle("a"), Err(HandleNote::Invalid), "2 at least");
        assert_eq!(check_handle(&"a".repeat(24)), Ok("a".repeat(24)));
        assert_eq!(check_handle(&"a".repeat(25)), Err(HandleNote::Invalid), "24 at most");
        assert_eq!(check_handle("-ana"), Err(HandleNote::Invalid), "starts with a letter or digit");
        assert_eq!(check_handle("ana silva"), Err(HandleNote::Invalid));
        assert_eq!(check_handle("ana+1"), Err(HandleNote::Invalid));
        assert_eq!(check_handle(""), Err(HandleNote::Invalid));
        // the agents' names are taken (shared/agentNames.ts AGENT_HANDLE)
        for h in ["claude", "agent", "codex", "claude-2", "agent-123"] {
            assert_eq!(check_handle(h), Err(HandleNote::Taken), "{h}");
        }
        for h in ["claude-1234", "claudette", "agent-x", "my-claude"] {
            assert!(check_handle(h).is_ok(), "{h}");
        }
    }

    #[test]
    fn the_suggested_handle_is_the_servers_slug() {
        assert_eq!(suggest_handle("Ana Teste", "x@y.z"), "ana-teste");
        assert_eq!(suggest_handle("  João  da Silva!! ", "x@y.z"), "joao-da-silva");
        assert_eq!(suggest_handle("", "rafael.valls@deco.cx"), "rafael-valls");
        assert_eq!(suggest_handle("@@@", ""), "pessoa");
        assert_eq!(suggest_handle(&"abc ".repeat(10), ""), "abc-abc-abc-abc-abc-abc");
        assert!(check_handle(&suggest_handle("Maria Clara", "m@c.d")).is_ok());
    }

    #[test]
    fn names_are_kept_as_the_server_keeps_them() {
        assert_eq!(clean_name("  Ana   Teste "), Some("Ana Teste".into()));
        assert_eq!(clean_name("   "), None);
        assert_eq!(clean_name(&"a".repeat(61)), None);
    }

    #[test]
    fn the_rooms_search_finds_every_word_without_accents() {
        let room = |id: &str, title: &str| serde_json::from_value::<OrgRoom>(json!({ "id": id, "title": title })).unwrap();
        let rooms = [room("a", "Lançamento Osklen"), room("b", "Viagem pra SP"), room("c", "Osklen · QA")];
        let ids = |q: &str| matching(&rooms, q).iter().map(|r| r.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(""), ["a", "b", "c"], "no search: all of them");
        assert_eq!(ids("osklen"), ["a", "c"]);
        assert_eq!(ids("lancamento"), ["a"], "accents and case don't matter");
        assert_eq!(ids("osklen qa"), ["c"], "every word");
        assert!(ids("nada").is_empty());
    }

    #[test]
    fn every_stop_has_a_place_and_words() {
        let mut keys: Vec<_> = STOPS.iter().map(|s| s.key).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), STOPS.len());
        let mut hits = crate::probe::Hits::new();
        hits.insert("composer".into(), Rect::from_min_size(pos2(0.0, 0.0), vec2(10.0, 10.0)));
        hits.insert("doc".into(), Rect::NOTHING);
        let on = stops_on(&hits);
        assert_eq!(on.iter().filter(|&&b| b).count(), 1, "an empty rect is not on screen");
        assert!(on[3]);
    }
}
