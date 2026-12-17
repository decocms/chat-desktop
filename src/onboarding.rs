//! What comes after a login (Rafael, Dec 2026), once per account: the first run is a chat with @chat (welcome.rs,
//! the web's welcome, decocms/chat#1312 web/features/welcome), no dialogs and no step counter. This file keeps what
//! the chat shares with the rest of the app:
//!
//! - **Your agent** (paper cut 5): this computer is checked first (local_agents.rs): not installed → "Como instalar";
//!   not logged in → "Entre no Claude Code" and the command; the CLI without a session → "Conectar" (its login). Once
//!   this computer reports the agent (`machines[].kinds` of the Inbox room's `GET /api/books/<id>/agents`, read every
//!   3 s), it is added as yours in one go (`POST /api/books/<id>/room-agents`, Adicionar agent's step 2, with the next
//!   free name): "Esperando…" → "Conectando…" → "Online ✓", with no copy and paste.
//! - **The company's rooms** you can join (`GET /api/org/rooms`, as the rail's "Salas da empresa", company.rs), each
//!   with its own Entrar (`POST /api/books/<id>/request`), and a new room (`POST /api/books/start {text}`).
//! - **The tour**: a spotlight over each area of the app with a card beside it. It no longer runs after the first run
//!   (the chat says how the app works, and the app comes in around it); the rail's 📖 menu still has "Ver o tour".
//!
//! Kept per account (eframe storage `onboarding`, not an account key: signing out keeps it). It starts after a login
//! made in this window (an update never shows it to someone already signed in) and only in a normal launch.
//! `DECO_ONBOARDING=chat[:<flags>]|tour|tour:<n>` opens it in a scripted run (screenshots; welcome.rs has the flags).

use crate::App;
use crate::Cmd;
use crate::api::RoomRef;
use crate::company::{OrgRoom, corporate_domain};
use crate::ds::button::{Button, Size as BtnSize, Variant};
use crate::ds::elevation::{self, SHADOW_LG};
use crate::ds::float::{self, Align, Side};
use crate::ds::{self, weight};
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::jobs::Job;
use crate::local_agents::{self, Here, Local};
use crate::theme::Palette;
use crate::welcome::{Chat, Said};
use egui::{Align2, Color32, Context, Id, Key, Order, Rect, Sense, Stroke, StrokeKind, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// eframe storage: email → how the first run ended.
pub const KEY: &str = "onboarding";

/// What the person did on a tour stop.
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
    /// The tour at this stop.
    Go(usize),
    Finish(Outcome),
}

/// The tour from stop `i`. `stops[i]`: stop `i` is on screen (the others are passed).
pub fn advance(i: usize, action: Action, stops: &[bool]) -> Next {
    match action {
        Action::Continue => (i + 1..stops.len()).find(|&j| stops[j]).map_or(Next::Finish(Outcome::Completed), Next::Go),
        Action::Back => Next::Go((0..i).rev().find(|&j| stops[j]).unwrap_or(i)),
        Action::Skip => Next::Finish(Outcome::Skipped),
    }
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
pub fn yours_of(data: Option<&Value>, kind: &str) -> Vec<(String, bool)> {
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
    pub picked_at: Option<Instant>,
    /// The room the agent is added in and read from: your Inbox (else your first room).
    pub room: Option<String>,
    pub asked_room: bool,
    /// The room's `GET /api/books/<id>/agents`, newest.
    pub data: Option<Value>,
    pub reading: bool,
    pub next_read: Option<Instant>,
    pub next_local: Option<Instant>,
    pub adding: bool,
    /// Added once in this onboarding (never twice, even before the read shows it).
    pub added: bool,
    pub failed: bool,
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
    /// The tour at this stop (the rail's 📖 "Ver o tour").
    pub tour: Option<usize>,
    /// The first run's chat (welcome.rs) while it is on screen.
    pub chat: Option<Chat>,
    /// A login just happened in this window: the account's first run starts once /api/me says who it is.
    pub pending: bool,
    /// /api/me answered in this process (the email on screen before it may be the cache's).
    pub me_seen: bool,
    /// How it ended, per account.
    pub seen: BTreeMap<String, Outcome>,
    /// The chat once it is over: your DM with @chat, its lines, per account (eframe storage `welcome::DM_KEY`).
    pub dm: BTreeMap<String, Vec<Said>>,
    /// When the DM took the window (its sidebar and chat come in, welcome.rs `DM_IN`).
    pub dm_at: Option<Instant>,
    /// The company's rooms you can join (None: on their way). Joined ones stay, marked in `joins`.
    pub rooms: Option<Vec<OrgRoom>>,
    /// Each room's Entrar, by id.
    pub joins: BTreeMap<String, Join>,
    /// The rooms list's search.
    pub search: String,
    /// Frames the tour's stop has been off screen (passed after a few: a room may still be opening).
    missing: u32,
    /// DECO_ONBOARDING, until it ran.
    forced: Option<String>,
    /// Your agent.
    pub agent: AgentStep,
}

impl Onboarding {
    pub fn new(seen: BTreeMap<String, Outcome>, dm: BTreeMap<String, Vec<Said>>) -> Self {
        Onboarding { seen, dm, forced: std::env::var("DECO_ONBOARDING").ok().filter(|v| !v.is_empty()), ..Default::default() }
    }

    /// Whether the first run may start in this process: a normal launch, or a scripted one that asked for it.
    pub fn allowed(cache_on: bool) -> bool {
        cache_on || std::env::var_os("DECO_ONBOARDING").is_some()
    }

    /// The chat or the tour is on screen (the agents' dialog waits, paper cut 3).
    pub fn active(&self) -> bool {
        self.tour.is_some() || self.chat.is_some()
    }
}

impl App {
    fn onb_origin() -> String {
        crate::jobs::origin()
    }

    pub(crate) fn onboarding_read_rooms(&mut self) {
        if corporate_domain(&self.me).is_none() {
            self.onb.rooms = Some(Vec::new()); // no company: nothing to join
            return;
        }
        self.nav.jobs.write(Job::Write("onb_rooms"), Self::onb_origin(), |pe| pe.get("/api/org/rooms"));
    }

    /// Once /api/me said who you are: a login made here starts this account's first run, once.
    fn onboarding_me(&mut self) {
        if self.onb.pending && self.onb.me_seen && self.live && !self.me.is_empty() {
            self.onb.pending = false;
            if self.onb.seen.contains_key(&self.me) || self.onb.active() {
                return;
            }
            self.welcome_start("");
        }
    }

    /// The rail's 📖 menu: "Ver o tour".
    pub(crate) fn tour_again(&mut self) {
        let stops = stops_on(&self.hits);
        self.onb.tour = Some(stops.iter().position(|&on| on).unwrap_or(0));
        self.onb.missing = 0;
    }

    fn tour_go(&mut self, action: Action) {
        let Some(i) = self.onb.tour else { return };
        match advance(i, action, &stops_on(&self.hits)) {
            Next::Go(j) => self.onb.tour = Some(j),
            Next::Finish(_) => self.onb.tour = None,
        }
    }

    /// An onboarding job answered (panels.rs nav_frame).
    pub(crate) fn onboarding_answered(&mut self, kind: &str, r: Result<Value, String>) {
        match kind {
            "onb_rooms" => {
                let rooms = r.ok().and_then(|v| serde_json::from_value::<Vec<OrgRoom>>(v["rooms"].clone()).ok()).unwrap_or_default();
                self.onb.rooms = Some(rooms);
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
            "onb_create" => self.welcome_created(r),
            _ => {}
        }
    }

    /// A row's Entrar: that room, now.
    pub(crate) fn onboarding_join(&mut self, id: String) {
        self.onb.joins.insert(id.clone(), Join::Joining);
        self.nav.jobs.write(Job::Write("onb_join"), Self::onb_origin(), move |pe| {
            let ok = pe.api_post(&format!("/api/books/{id}/request"), json!({})).is_ok();
            Ok(json!({ "id": id, "ok": ok }))
        });
    }

    /// The agent's reads and its one add (the welcome's waiting card), once a frame while it waits.
    pub(crate) fn agent_tick(&mut self, ctx: &Context) {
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

    /// The company's rooms as the rail's list shows them (company.rs), each with its own Entrar.
    pub(crate) fn org_list(&mut self, ui: &mut egui::Ui, rooms: &[OrgRoom], max_h: f32, p: &Palette) {
        let w = ui.available_width();
        let shown = matching(rooms, &self.onb.search);
        if shown.is_empty() {
            ui.add_space(24.0);
            ui.label(egui::RichText::new(trf("Nenhuma sala com “{q}”.", &[("q", self.onb.search.trim())])).font(ds::meta()).color(p.muted_fg));
            ui.add_space(24.0);
            return;
        }
        let mut join = None;
        // in a chat line (a horizontal row) the list takes its own height, up to `max_h`, not the row's
        let tall = (shown.len() as f32 * 64.0).min(max_h);
        let area = egui::ScrollArea::vertical().id_salt("onb_org").max_height(max_h).min_scrolled_height(tall).auto_shrink([false, true]);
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


    /// Once a frame, over everything: the tour, and what starts the first run.
    pub(crate) fn onboarding_frame(&mut self, ctx: &Context, p: &Palette) {
        self.onboarding_me();
        if let Some(f) = self.onb.forced.clone().filter(|_| self.live && !self.me.is_empty()) {
            self.onb.forced = None;
            match f.as_str() {
                t if t.starts_with("tour") => self.onb.tour = Some(t.strip_prefix("tour:").and_then(|n| n.parse().ok()).unwrap_or(0)),
                c => self.welcome_start(c.strip_prefix("chat").unwrap_or("").trim_start_matches(':')),
            }
        }
        if let Some(i) = self.onb.tour {
            self.tour(ctx, p, i);
        }
    }

    // ---- the tour ----

    fn tour(&mut self, ctx: &Context, p: &Palette, i: usize) {
        let stops = stops_on(&self.hits);
        let Some(target) = self.hits.get(STOPS.get(i).map_or("", |s| s.key)).copied().filter(|r| r.is_positive()) else {
            // not on screen (no room open, a company-less rail): passed once it stayed away a few frames
            self.onb.missing += 1;
            if self.onb.missing > 3 {
                self.onb.missing = 0;
                self.tour_go(Action::Continue);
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
            self.tour_go(a);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [bool; STOPS.len()] = [true; STOPS.len()];

    #[test]
    fn the_tour_passes_stops_off_screen_and_ends() {
        let mut on = ALL;
        on[0] = false; // no inbox cube?
        on[3] = false; // no room open: no composer
        on[4] = false; // nor its doc
        assert_eq!(advance(2, Action::Continue, &on), Next::Go(5));
        assert_eq!(advance(5, Action::Back, &on), Next::Go(2));
        assert_eq!(advance(1, Action::Back, &on), Next::Go(1), "the first stop has no Voltar");
        assert_eq!(advance(8, Action::Continue, &on), Next::Finish(Outcome::Completed));
        assert_eq!(advance(3, Action::Skip, &on), Next::Finish(Outcome::Skipped));
    }

    /// Paper cut 22: no step counter anywhere (the first run is a chat); the tour has its bars, no "n de m".
    #[test]
    fn nothing_counts_steps() {
        assert!(!include_str!("onboarding.rs").contains(&["\"{n} de ", "{total}\""].concat()), "the tour draws no count of its own");
        assert!(!include_str!("welcome.rs").contains(&["Passo {n}", " de {total}"].concat()), "the chat has no step counter");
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
