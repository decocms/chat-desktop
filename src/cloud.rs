//! Configurações › Agents na nuvem (web features/sandboxes/CloudSettings.svelte, SandboxPanel.svelte, session.ts,
//! credentials.ts): the room the sandboxes listen to (a Select of your rooms), your Freestyle key and your Claude
//! token (each "conectado" with Remover, which asks first; or the command that makes it, Copiar and a field to save
//! it), the room's sandboxes (☁ name, state · US$/h, its cost or "Estimativa indisponível", the error and the log;
//! Pausar / Ligar, Rodar setup, Remover after a confirm) and "Criar sandbox" (at most 3, with the key). The terminal
//! is the web's (xterm over a socket): its button opens this page in the browser.
//!
//! Reads `GET /api/books/<room>/sandboxes` ({connected, claude, sandboxes}); writes `POST|DELETE /api/freestyle`,
//! `POST|DELETE /api/claude-token`, `POST /api/books/<room>/sandboxes {name}`, `POST /api/sandboxes/<id>/start|pause|
//! setup`, `DELETE /api/sandboxes/<id>`; each answer reads the list again.

use crate::App;
use crate::ds::button::{Button, Size as BtnSize, Variant};
use crate::ds::dialog::{self, Dialog};
use crate::ds::input::Input;
use crate::ds::{self, radius};
use crate::i18n::tr;
use crate::jobs::{self, Job};
use crate::theme::Palette;
use egui::{Frame, Margin, RichText, Stroke, Ui};
use serde_json::{Value, json};
use std::collections::HashMap;

/// At most this many sandboxes per person in a room (web `createLimit`).
pub const MAX: usize = 3;

/// A sandbox card (shared/schemas.ts SandboxCard).
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub id: String,
    pub name: Option<String>,
    pub ready: bool,
    pub state: String,
    pub error: Option<String>,
    pub log: Option<String>,
    pub rate: f64,
    pub cost: f64,
    pub cost_unknown: bool,
}

/// SandboxesResult.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct List {
    pub connected: bool,
    pub claude: bool,
    pub sandboxes: Vec<Card>,
}

pub fn parse(v: &Value) -> Option<List> {
    let cards = v["sandboxes"].as_array()?.iter().filter_map(|c| {
        Some(Card {
            id: c["id"].as_str()?.into(),
            name: c["name"].as_str().map(Into::into),
            ready: c["ready"].as_bool().unwrap_or(false),
            state: c["state"].as_str().unwrap_or("unknown").into(),
            error: c["error"].as_str().map(Into::into),
            log: c["log"].as_str().map(Into::into),
            rate: c["rate"].as_f64().unwrap_or(0.0),
            cost: c["cost"].as_f64().unwrap_or(0.0),
            cost_unknown: c["cost_unknown"].as_bool().unwrap_or(false),
        })
    });
    Some(List { connected: v["connected"].as_bool()?, claude: v["claude"].as_bool()?, sandboxes: cards.collect() })
}

/// The state's words (copy.ts `sandboxStateText`).
pub fn state_text(state: &str) -> &'static str {
    match state {
        "running" => tr("rodando"),
        "stopped" => tr("parado"),
        "paused" => tr("pausado"),
        "starting" => tr("ligando"),
        "pausing" => tr("pausando"),
        "deleted" => tr("apagado no Freestyle"),
        "creating" => tr("criando"),
        "error" => tr("com problema"),
        _ => tr("estado desconhecido"),
    }
}

/// US$ as the web's Intl currency format: "US$ 0,13" (pt) / "$0.13" (en).
pub fn usd(v: f64) -> String {
    if crate::i18n::english() { format!("${v:.2}") } else { format!("US$ {}", format!("{v:.2}").replace('.', ",")) }
}

/// What asks first.
#[derive(Clone, Debug, PartialEq)]
pub enum Confirm {
    Sandbox(String),
    Key,
    Token,
}

/// The page's state.
#[derive(Default)]
pub struct Cloud {
    /// The room picked (None: the one you came from, else the first).
    pub picked: Option<String>,
    /// The room the list was read for and its answer.
    pub read: Option<(String, Result<List, String>)>,
    pub loading: bool,
    pub key: String,
    pub token: String,
    /// The write on its way.
    pub busy: Option<&'static str>,
    pub failed: bool,
    pub notice: Option<&'static str>,
    pub confirm: Option<Confirm>,
    pub shown_logs: HashMap<String, bool>,
}

/// The jobs' kinds: the list, then the writes.
const KINDS: [&str; 9] = ["cloud_list", "cloud_key", "cloud_token", "cloud_rm_key", "cloud_rm_token", "cloud_create", "cloud_power", "cloud_setup", "cloud_remove"];

impl App {
    /// The rooms the sandboxes can listen to (not DMs, not groups), and the one on screen.
    fn cloud_rooms(&self) -> (Vec<(String, String)>, Option<String>) {
        let rooms: Vec<(String, String)> = self.rooms.iter().filter(|r| !self.is_conversation(&r.room_id)).map(|r| (r.room_id.clone(), r.title.clone())).collect();
        let here = self.room_id.clone();
        let id = [self.settings.cloud.picked.clone(), here, rooms.first().map(|r| r.0.clone())].into_iter().flatten().find(|id| rooms.iter().any(|r| &r.0 == id));
        (rooms, id)
    }

    fn cloud_list(&mut self, room: &str) {
        let c = &mut self.settings.cloud;
        c.loading = true;
        let path = format!("/api/books/{}/sandboxes", crate::person::url_encode(room));
        let room = room.to_string();
        if c.read.as_ref().is_none_or(|(r, _)| *r != room) {
            c.read = Some((room, Err(String::new())));
            c.read.as_mut().unwrap().1 = Err("loading".into());
        }
        self.nav.jobs.write(Job::Write("cloud_list"), jobs::origin(), move |pe| pe.get(&path));
    }

    fn cloud_write(&mut self, kind: &'static str, f: impl FnOnce(&mut crate::person::Person) -> anyhow::Result<Value> + Send + 'static) {
        let c = &mut self.settings.cloud;
        (c.busy, c.failed, c.notice) = (Some(kind), false, None);
        self.nav.jobs.write(Job::Write(kind), jobs::origin(), f);
    }

    /// A cloud job answered: true when `kind` is one.
    pub(crate) fn cloud_answered(&mut self, kind: &str, r: &Result<Value, String>) -> bool {
        if !KINDS.contains(&kind) {
            return false;
        }
        let (_, room) = self.cloud_rooms();
        let c = &mut self.settings.cloud;
        if kind == "cloud_list" {
            c.loading = false;
            if let (Some(room), Some((at, _))) = (room.clone(), c.read.as_ref()) {
                if *at == room {
                    let got = r.as_ref().map_err(|e| e.clone()).and_then(|v| parse(v).ok_or_else(|| "invalid".into()));
                    // a failed re-read keeps what was shown
                    if got.is_ok() || c.read.as_ref().is_none_or(|(_, l)| l.is_err()) {
                        c.read = Some((room, got));
                    }
                }
            }
            return true;
        }
        c.busy = None;
        match r {
            Ok(_) => {
                c.notice = match kind {
                    "cloud_key" | "cloud_token" => Some("Credencial salva."),
                    "cloud_rm_key" | "cloud_rm_token" => Some("Credencial removida."),
                    "cloud_setup" => Some("Preparando a máquina. Isso pode levar alguns minutos."),
                    _ => None,
                };
                c.confirm = None;
            }
            Err(e) => {
                eprintln!("cloud: {kind}: {e}");
                c.failed = true;
            }
        }
        if let Some(room) = room {
            self.cloud_list(&room);
        }
        true
    }

    /// The section's card (settings.rs Section::Cloud).
    pub(crate) fn cloud_section(&mut self, ui: &mut Ui, p: &Palette) {
        let (rooms, room) = self.cloud_rooms();
        let Some(room) = room else {
            ui.label(RichText::new(tr("Crie uma sala primeiro: cada sandbox ouve uma sala.")).size(ds::text::SM.size).color(p.muted_fg));
            return;
        };
        if self.settings.cloud.read.as_ref().is_none_or(|(r, _)| *r != room) && !self.settings.cloud.loading {
            self.cloud_list(&room);
        }
        ui.spacing_mut().item_spacing.y = 12.0;
        // Sala: always shown, it names the room these sandboxes listen to
        ui.label(RichText::new(tr("Sala")).font(ds::font(ds::text::SM.size, ds::weight::MEDIUM)).color(p.foreground));
        let titles: Vec<String> = rooms.iter().map(|r| r.1.clone()).collect();
        let at = rooms.iter().position(|r| r.0 == room);
        if let Some(i) = ds::select::select(ui, egui::Id::new("cloud_room"), at.map(|i| titles[i].as_str()).unwrap_or(""), &titles, at) {
            self.settings.cloud.picked = Some(rooms[i].0.clone());
        }
        // Sandboxes · Atualizar
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("Sandboxes")).font(ds::font(ds::text::BASE.size, ds::weight::SEMIBOLD)).color(p.foreground));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let r = ui.add(Button::new(tr("Atualizar")).variant(Variant::Ghost).size(BtnSize::Sm).enabled(!self.settings.cloud.loading));
                if r.clicked() {
                    self.cloud_list(&room);
                }
            });
        });
        let list = match self.settings.cloud.read.as_ref().map(|(_, l)| l.clone()) {
            Some(Ok(l)) => l,
            Some(Err(e)) if e == "loading" || e.is_empty() => {
                ui.label(RichText::new(tr("carregando…")).size(ds::text::SM.size).color(p.muted_fg));
                return;
            }
            _ => {
                ui.label(RichText::new(tr("Não deu para carregar seus sandboxes.")).size(ds::text::SM.size).color(p.destructive));
                return;
            }
        };
        let busy = self.settings.cloud.busy.is_some();
        // the two credentials
        for key in [true, false] {
            let configured = if key { list.connected } else { list.claude };
            let label = if key { tr("Chave do Freestyle") } else { tr("Token do Claude") };
            box_(ui, p, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(label).font(ds::font(ds::text::SM.size, ds::weight::SEMIBOLD)).color(p.foreground));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if configured && ui.add(Button::new(tr("Remover")).variant(Variant::Ghost).size(BtnSize::Sm).enabled(!busy)).clicked() {
                            self.settings.cloud.confirm = Some(if key { Confirm::Key } else { Confirm::Token });
                        }
                        ui.label(RichText::new(if configured { tr("conectado") } else { tr("não configurado") }).size(ds::text::SM.size).color(p.muted_fg));
                    });
                });
                if configured {
                    return;
                }
                let command = if key { "npx freestyle@latest tokens create deco-chat" } else { "claude setup-token" };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(command).monospace().size(ds::text::XS.size).color(p.foreground));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(Button::new(tr("Copiar")).variant(Variant::Outline).size(BtnSize::Sm)).clicked() {
                            ui.ctx().copy_text(command.into());
                            self.settings.cloud.notice = Some("Copiado");
                        }
                    });
                });
                ui.horizontal(|ui| {
                    let save = Button::new(tr("Salvar"));
                    let sw = save.measure(ui).x;
                    let field = if key { &mut self.settings.cloud.key } else { &mut self.settings.cloud.token };
                    let out = Input::new(field).id(egui::Id::new(("cloud_secret", key))).password(true).hint(label).width(ui.available_width() - sw - 8.0).show(ui);
                    let enter = out.response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let go = ui.add(save.enabled(!busy && !field.trim().is_empty())).clicked() || enter && !busy && !field.trim().is_empty();
                    if go {
                        // the secret goes only in the request's body: the field is emptied at once
                        let secret = std::mem::take(field).trim().to_string();
                        if key {
                            self.cloud_write("cloud_key", move |pe| pe.api_post("/api/freestyle", json!({ "key": secret })));
                        } else {
                            self.cloud_write("cloud_token", move |pe| pe.api_post("/api/claude-token", json!({ "token": secret })));
                        }
                    }
                });
            });
        }
        let c = &self.settings.cloud;
        if let Some(n) = c.notice {
            ui.label(RichText::new(tr(n)).size(ds::text::SM.size).color(p.foreground));
        }
        if c.failed {
            ui.label(RichText::new(tr("Não deu para salvar.")).size(ds::text::SM.size).color(p.destructive));
        }
        // the room's sandboxes
        for card in &list.sandboxes {
            box_(ui, p, |ui| {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(RichText::new(format!("☁ {}", card.name.clone().unwrap_or_else(|| tr("Sem nome").into()))).font(ds::font(ds::text::SM.size, ds::weight::SEMIBOLD)).color(p.foreground));
                        ui.label(RichText::new(format!("{} · {}/h", state_text(&card.state), usd(card.rate))).size(ds::text::XS.size).color(p.muted_fg));
                        // the sandbox's own error is the server's text (the log's); the card says it is in trouble
                        if card.error.is_some() {
                            ui.label(RichText::new(tr("Sandbox com problema")).size(ds::text::XS.size).color(p.destructive));
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                        let cost = if card.cost_unknown { tr("Estimativa indisponível").to_string() } else { usd(card.cost) };
                        ui.label(RichText::new(cost).size(ds::text::XS.size).color(p.foreground));
                    });
                });
                if let Some(log) = card.log.as_ref().filter(|_| !card.ready) {
                    let open = self.settings.cloud.shown_logs.get(&card.id).copied().unwrap_or(false);
                    if ui.add(Button::new(tr("Ver log")).variant(Variant::Link).size(BtnSize::Sm)).clicked() {
                        self.settings.cloud.shown_logs.insert(card.id.clone(), !open);
                    }
                    if open {
                        ui.add(egui::Label::new(RichText::new(log).monospace().size(ds::text::XS.size).color(p.foreground)).wrap());
                    }
                }
                let off = busy || !list.connected;
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let id = card.id.clone();
                    if card.state != "deleted" && ui.add(Button::new(tr("Terminal")).size(BtnSize::Sm).enabled(!off)).clicked() {
                        let _ = crate::open_url(&format!("{}/settings?room={}#cloud", jobs::origin(), crate::person::url_encode(&room)));
                    }
                    let power = match card.state.as_str() {
                        "running" => Some(("pause", tr("Pausar"))),
                        "paused" | "stopped" => Some(("start", tr("Ligar"))),
                        _ => None,
                    };
                    if let Some((action, label)) = power {
                        if ui.add(Button::new(label).variant(Variant::Outline).size(BtnSize::Sm).enabled(!off)).clicked() {
                            let path = format!("/api/sandboxes/{}/{action}", crate::person::url_encode(&id));
                            self.cloud_write("cloud_power", move |pe| pe.api_post(&path, json!({})));
                        }
                    }
                    if !card.ready && card.state == "running" && ui.add(Button::new(tr("Rodar setup")).variant(Variant::Outline).size(BtnSize::Sm).enabled(!off)).clicked() {
                        let path = format!("/api/sandboxes/{}/setup", crate::person::url_encode(&id));
                        self.cloud_write("cloud_setup", move |pe| pe.api_post(&path, json!({})));
                    }
                    if ui.add(Button::new(tr("Remover")).variant(Variant::Ghost).size(BtnSize::Sm).enabled(!off)).clicked() {
                        self.settings.cloud.confirm = Some(Confirm::Sandbox(id));
                    }
                });
            });
        }
        if list.sandboxes.is_empty() {
            ui.label(RichText::new(tr("Nenhum sandbox nesta sala.")).size(ds::text::SM.size).color(p.muted_fg));
        }
        if self.settings.cloud.busy.is_some() {
            let t = if self.settings.cloud.busy == Some("cloud_setup") { tr("Preparando a máquina. Isso pode levar alguns minutos.") } else { tr("Aguardando confirmação…") };
            ui.label(RichText::new(t).size(ds::text::SM.size).color(p.muted_fg));
        }
        let can = !busy && list.connected && list.sandboxes.len() < MAX;
        let r = ui.add(Button::new(tr("Criar sandbox")).enabled(can));
        self.hits.insert("cloud_create".into(), r.rect);
        if r.clicked() {
            let path = format!("/api/books/{}/sandboxes", crate::person::url_encode(&room));
            self.cloud_write("cloud_create", move |pe| pe.api_post(&path, json!({})));
        }
        if !list.connected {
            ui.label(RichText::new(tr("Configure a chave do Freestyle para criar uma máquina.")).size(ds::text::XS.size).color(p.muted_fg));
        } else if list.sandboxes.len() >= MAX {
            ui.label(RichText::new(tr("Até 3 sandboxes por pessoa nesta sala.")).size(ds::text::XS.size).color(p.muted_fg));
        }
        ui.label(RichText::new(tr("Rodando, cerca de US$0,13/hora na sua conta; pausado, só o disco.")).size(ds::text::XS.size).color(p.muted_fg));
    }

    /// Remover's confirm (web ConfirmDialog).
    pub(crate) fn cloud_confirm(&mut self, ctx: &egui::Context) {
        let Some(c) = self.settings.cloud.confirm.clone() else { return };
        let (title, body) = match &c {
            Confirm::Sandbox(_) => (tr("Remover sandbox?"), tr("A máquina e seus arquivos serão apagados. Esta ação não pode ser desfeita.")),
            Confirm::Key => (tr("Remover credencial?"), tr("Os sandboxes continuam no Freestyle, mas o deco.chat não poderá ligar, pausar ou abrir o terminal sem a chave.")),
            Confirm::Token => (tr("Remover credencial?"), tr("Sandboxes que já têm o token continuam logados até você apagá-los.")),
        };
        let busy = self.settings.cloud.busy.is_some();
        let (mut yes, mut no) = (false, false);
        let modal = Dialog::new("cloud_confirm").alert().title(title).description(body).busy(busy).show(ctx, |ui| {
            let a = dialog::confirm_footer(ui, tr("Remover"), Variant::Destructive, busy);
            self.hits.insert("cloud_confirm_ok".into(), a.action);
            (yes, no) = (a.yes, a.no);
        });
        if no || modal.close && !yes {
            self.settings.cloud.confirm = None;
        } else if yes && !busy {
            match c {
                Confirm::Sandbox(id) => {
                    let path = format!("/api/sandboxes/{}", crate::person::url_encode(&id));
                    self.cloud_write("cloud_remove", move |pe| pe.api_delete(&path));
                }
                Confirm::Key => self.cloud_write("cloud_rm_key", |pe| pe.api_delete("/api/freestyle")),
                Confirm::Token => self.cloud_write("cloud_rm_token", |pe| pe.api_delete("/api/claude-token")),
            }
        }
    }
}

/// `rounded-surface border border-border p-3 space-y-2`.
fn box_(ui: &mut Ui, p: &Palette, add: impl FnOnce(&mut Ui)) {
    Frame::new().stroke(Stroke::new(1.0, p.border)).corner_radius(radius::SURFACE).inner_margin(Margin::same(12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 8.0;
        add(ui);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_reads_as_the_web() {
        let v = json!({"connected": true, "claude": false, "sandboxes": [
            {"id": "s1", "name": "api", "vm_id": "vm", "ready": false, "state": "running", "log": "...", "created_at": 1, "rate": 0.13, "cost": 1.5},
            {"id": "s2", "name": null, "vm_id": "vm2", "ready": true, "state": "paused", "created_at": null, "rate": 0.0, "cost": 0.0, "cost_unknown": true}]});
        let l = parse(&v).expect("parses");
        assert!(l.connected && !l.claude);
        assert_eq!(l.sandboxes.len(), 2);
        assert!(l.sandboxes[1].cost_unknown && l.sandboxes[1].name.is_none());
        assert_eq!(state_text("paused"), tr("pausado"));
        assert_eq!(state_text("???"), tr("estado desconhecido"));
        assert!(parse(&json!({"sandboxes": []})).is_none());
    }
}
