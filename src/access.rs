//! A room's link you can't open yet, as the web's access page (web features/auth/AccessPage.svelte, session.ts
//! `createAccessSession`; server src/access.ts `roomAccess`). The room refused you (`Ev::NoAccess`) and you were not
//! removed from it: the app reads where you stand with it (`GET /auth/room/<id>`, shared/schemas.ts AccessContext) and
//! draws the web's page for that state:
//!
//! - `missing`: "Sala não encontrada", "O link pode estar errado, ou a sala não existe mais." and "Abrir o deco.chat"
//!   (the home).
//! - `invited`: "{who} te chamou pra esta sala. …", "Entrar na sala" (`POST /api/books/<id>/invite {yes: true}`, then
//!   the room opens) and "Recusar" (`{yes: false}`: "Convite recusado.").
//! - `ask`: "Você entrou como {email}. …" and "Pedir acesso" (`POST /api/books/<id>/request`, then read again).
//! - `asked`: "✓ Pedido enviado." and "Quando liberarem, …", read again every 15 s (the web's poll): let in, it opens.
//! - `member`: the room opens.
//!
//! The title is the room's (else "Peça permissão para entrar nesta sala"). A failed read says "Algo deu errado. Tenta de
//! novo." with "Tentar novamente"; a failed answer says it over its buttons. A room you were removed from keeps the
//! web's RoomStatus (main.rs `no_access_ui`).

use crate::App;
use crate::ds::button::{Button, Variant};
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::jobs::Job;
use crate::theme::Palette;
use egui::{RichText, Sense, vec2};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// The web's poll while a request waits (session.ts `schedule`).
pub const POLL: Duration = Duration::from_secs(15);

/// Where you stand with a room (shared/schemas.ts AccessContext).
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Context {
    pub state: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    /// state "invited": who invited you (name, else email).
    #[serde(default)]
    pub inviter: Option<String>,
}

/// The access page of one room.
#[derive(Default)]
pub struct Access {
    /// The room it is about; another room starts over.
    pub room: String,
    pub context: Option<Context>,
    pub loading: bool,
    /// An answer (ask, yes, no) on its way.
    pub busy: bool,
    pub error: bool,
    pub declined: bool,
    /// When `asked` reads again.
    pub poll_at: Option<Instant>,
    /// Answers for an older room (or page) land on nothing.
    generation: u64,
}

/// What the page's buttons do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Home,
    Retry,
    Ask,
    Answer(bool),
}

/// The jobs this page sends (panels.rs routes their answers here).
pub fn answers(kind: &str) -> bool {
    matches!(kind, "room_access" | "room_access_ask" | "room_access_answer")
}

impl Access {
    /// The page for `room`: a new room forgets the last one's state. True when it should be read.
    pub fn show(&mut self, room: &str) -> bool {
        if self.room != room {
            self.generation += 1;
            *self = Access { room: room.to_string(), generation: self.generation, ..Default::default() };
            return true;
        }
        !self.loading && !self.busy && self.poll_at.is_some_and(|t| Instant::now() >= t)
    }

    /// Off the page: the next refusal reads again.
    pub fn forget(&mut self) {
        self.generation += 1;
        *self = Access { generation: self.generation, ..Default::default() };
    }

    fn title(&self) -> String {
        match &self.context {
            Some(c) if c.state == "missing" => tr("Sala não encontrada").to_string(),
            Some(Context { title: Some(t), .. }) if !t.is_empty() => t.clone(),
            _ => tr("Peça permissão para entrar nesta sala").to_string(),
        }
    }
}

/// The page (web AccessPage.svelte): its title, its text and its buttons for the state.
pub fn page(ui: &mut egui::Ui, a: &Access, p: &Palette) -> Option<Act> {
    let mut act = None;
    let button = |ui: &mut egui::Ui, label: &str, variant: Variant, enabled: bool| ui.add_enabled(enabled, Button::new(label).variant(variant)).clicked();
    let muted = |ui: &mut egui::Ui, text: &str| {
        ui.label(RichText::new(text).size(crate::ds::text::SM.size).color(p.muted_fg));
    };
    ui.vertical_centered(|ui| {
        ui.set_max_width(ui.available_width().min(480.0));
        ui.add_space((ui.available_height() / 2.0 - 90.0).max(24.0));
        let (r, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
        icons::paint(ui.painter(), r, Icon::Lock, 28.0, p.muted_fg);
        ui.add_space(12.0);
        ui.label(RichText::new(a.title()).size(crate::ds::text::BASE.size).color(p.foreground).strong());
        ui.add_space(12.0);
        let state = a.context.as_ref().map(|c| c.state.as_str());
        match (state, &a.context) {
            (None, _) if a.loading || !a.error => muted(ui, tr("Carregando…")),
            (None, _) => {}
            (Some("missing"), _) => {
                muted(ui, tr("O link pode estar errado, ou a sala não existe mais."));
                ui.add_space(12.0);
                if button(ui, tr("Abrir o deco.chat"), Variant::Default, true) {
                    act = Some(Act::Home);
                }
            }
            (Some("ask"), Some(c)) => {
                muted(ui, &trf("Você entrou como {email}. Quem está na sala vê seu pedido e libera.", &[("email", c.email.as_deref().unwrap_or(""))]));
                ui.add_space(12.0);
                if button(ui, tr("Pedir acesso"), Variant::Default, !a.busy) {
                    act = Some(Act::Ask);
                }
            }
            (Some("invited"), Some(c)) if !a.declined => {
                muted(ui, &trf("{who} te chamou pra esta sala. Você só entra se quiser: até lá, nada dela chega em você.", &[("who", c.inviter.as_deref().unwrap_or(""))]));
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    // centred pair: the row's own width is unknown until drawn, so start from a known one
                    let w = 260.0f32.min(ui.available_width());
                    ui.add_space(((ui.available_width() - w) / 2.0).max(0.0));
                    if button(ui, tr("Entrar na sala"), Variant::Default, !a.busy) {
                        act = Some(Act::Answer(true));
                    }
                    if button(ui, tr("Recusar"), Variant::Outline, !a.busy) {
                        act = Some(Act::Answer(false));
                    }
                });
            }
            (Some("invited"), _) => muted(ui, tr("Convite recusado.")),
            (Some("asked"), _) => {
                ui.label(RichText::new(format!("✓ {}", tr("Pedido enviado."))).size(crate::ds::text::SM.size).color(p.foreground));
                muted(ui, tr("Quando liberarem, você recebe um email com o link, e esta página abre a sala."));
            }
            _ => {}
        }
        if a.error {
            ui.add_space(8.0);
            ui.label(RichText::new(tr("Algo deu errado. Tenta de novo.")).size(crate::ds::text::SM.size).color(p.destructive));
            if !matches!(state, Some("ask" | "invited")) {
                ui.add_space(8.0);
                if button(ui, tr("Tentar novamente"), Variant::Outline, !a.loading) {
                    act = Some(Act::Retry);
                }
            }
        }
    });
    act
}

impl App {
    /// The refused room's page: read it when it is new to the page (or its poll is due), draw it, do what it asks.
    pub(crate) fn access_page(&mut self, ui: &mut egui::Ui, room: &str, p: &Palette) {
        if self.access.show(room) {
            self.access_load();
        }
        if let Some(t) = self.access.poll_at {
            ui.ctx().request_repaint_after(t.saturating_duration_since(Instant::now()));
        }
        match page(ui, &self.access, p) {
            Some(Act::Home) => self.go_home(false),
            Some(Act::Retry) => self.access_load(),
            Some(Act::Ask) => self.access_write("room_access_ask", format!("/api/books/{room}/request"), json!({})),
            Some(Act::Answer(yes)) => self.access_write("room_access_answer", format!("/api/books/{room}/invite"), json!({ "yes": yes })),
            None => {}
        }
    }

    fn access_load(&mut self) {
        let a = &mut self.access;
        (a.loading, a.error, a.poll_at) = (true, false, None);
        let (generation, path) = (a.generation, format!("/auth/room/{}", a.room));
        self.nav.jobs.write(Job::Write("room_access"), crate::jobs::origin(), move |pe| Ok(json!({ "generation": generation, "v": pe.get(&path)? })));
    }

    fn access_write(&mut self, kind: &'static str, path: String, body: Value) {
        if self.access.busy || self.access.loading {
            return;
        }
        let generation = self.access.generation;
        (self.access.busy, self.access.error) = (true, false);
        let yes = body["yes"].as_bool();
        if !self.person_write(kind, self.access.room.clone(), move |pe| pe.api_post(&path, body).map(|_| json!({ "generation": generation, "yes": yes }))) {
            self.access.busy = false; // a probe that doesn't write swallowed it
        }
    }

    /// A read or an answer of the access page landed (web session.ts `load`, `ask`, `answer`).
    pub(crate) fn access_answered(&mut self, kind: &str, r: Result<Value, String>) {
        if kind != "room_access" {
            self.nav.busy = false; // person_write's
        }
        let generation = r.as_ref().ok().and_then(|v| v["generation"].as_u64());
        if generation.is_some_and(|g| g != self.access.generation) {
            return; // another room's
        }
        let room = self.access.room.clone();
        match (kind, r) {
            ("room_access", Ok(v)) => {
                self.access.loading = false;
                match serde_json::from_value::<Context>(v["v"].clone()) {
                    Ok(c) => {
                        self.access.poll_at = (c.state == "asked").then(|| Instant::now() + POLL);
                        let member = c.state == "member";
                        self.access.context = Some(c);
                        if member {
                            self.tx.send(crate::Cmd::Room(room)).ok();
                        }
                    }
                    Err(_) => self.access.error = true,
                }
            }
            ("room_access", Err(_)) => {
                (self.access.loading, self.access.error) = (false, true);
            }
            (_, Err(e)) => {
                eprintln!("error: {kind}: {e}");
                (self.access.busy, self.access.error) = (false, true);
            }
            ("room_access_ask", Ok(_)) => {
                self.access.busy = false;
                self.access_load(); // the web goes to the room again: its page says "Pedido enviado."
            }
            (_, Ok(v)) => {
                self.access.busy = false;
                if v["yes"].as_bool() == Some(true) {
                    self.tx.send(crate::Cmd::Me).ok();
                    self.tx.send(crate::Cmd::Room(room)).ok();
                } else {
                    self.access.declined = true;
                    self.tx.send(crate::Cmd::Me).ok();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_room_starts_over_and_reads() {
        let mut a = Access::default();
        assert!(a.show("r1"));
        a.context = Some(Context { state: "ask".into(), ..Default::default() });
        assert!(!a.show("r1"), "the same room is not read again by itself");
        assert!(a.show("r2"));
        assert!(a.context.is_none());
    }

    #[test]
    fn asked_reads_again_when_its_poll_is_due() {
        let mut a = Access::default();
        a.show("r1");
        a.poll_at = Some(Instant::now() + POLL);
        assert!(!a.show("r1"));
        a.poll_at = Some(Instant::now() - Duration::from_secs(1));
        assert!(a.show("r1"));
        a.loading = true;
        assert!(!a.show("r1"), "one read at a time");
    }

    #[test]
    fn the_title_is_the_web_pages() {
        let mut a = Access::default();
        assert_eq!(a.title(), tr("Peça permissão para entrar nesta sala"));
        a.context = Some(Context { state: "missing".into(), title: Some("x".into()), ..Default::default() });
        assert_eq!(a.title(), tr("Sala não encontrada"));
        a.context = Some(Context { state: "invited".into(), title: Some("Vendas".into()), inviter: Some("Ana".into()), ..Default::default() });
        assert_eq!(a.title(), "Vendas");
    }

    #[test]
    fn reads_the_servers_context() {
        let c: Context = serde_json::from_value(json!({"state": "invited", "title": "Vendas", "email": "eu@x", "inviter": "Ana"})).unwrap();
        assert_eq!((c.state.as_str(), c.inviter.as_deref()), ("invited", Some("Ana")));
        let c: Context = serde_json::from_value(json!({"state": "missing", "title": null, "email": "eu@x"})).unwrap();
        assert_eq!(c.title, None);
    }
}
