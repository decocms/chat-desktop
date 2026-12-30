//! The Apps pane's connections (web apps/AppsPanel.svelte, apps/session.ts, apps/api.ts): "Conectar app" opens a
//! form (the MCP server's URL, the line on sign-in, "Quem pode usar": Só minha / Da sala) that creates the room's
//! connection; each connection you made has "Remover" (after "Remover a conexão {name}? Os apps dela saem da sala."),
//! every one "Atualizar"; one you signed into on its own login says "Você entrou em {host} com a sua conta." with
//! "Sair". Writes: `POST /api/books/<room>/connections {url, scope}`, `DELETE …/connections/<cid>`,
//! `POST …/connections/<cid>/refresh`, `POST …/connections/<cid>/signout`; each answer reads the list again.

use crate::App;
use crate::ds::button::{Button, Size as BtnSize, Variant};
use crate::ds::dialog::{self, Dialog};
use crate::ds::input::Input;
use crate::i18n::{tr, trf};
use crate::jobs::{self, Job};
use crate::theme::Palette;
use egui::{Frame, Margin, RichText, Stroke, Ui};
use serde_json::{Value, json};

/// The form and the writes (web apps/session.ts `form`, `draft`, `pending`).
#[derive(Default)]
pub struct Connect {
    /// The form open: its URL and scope ("me" | "room").
    pub form: Option<(String, &'static str)>,
    pub busy: bool,
    pub error: Option<String>,
    /// "Remover conexão": (id, title).
    pub remove: Option<(String, String)>,
    /// A new connection's sign-in went to the browser: back in the window, the pane reads its apps again.
    pub signin_sent: bool,
}

/// The kinds of the writes (panels.rs's job loop sends their answers to `connections_answered`).
pub fn answers(kind: &str) -> bool {
    kind.starts_with("apps_")
}

/// A URL the server can take: https (http only for a local server), at most 2000 chars.
pub fn valid_url(u: &str) -> bool {
    let u = u.trim();
    u.len() <= 2000 && (u.starts_with("https://") || u.starts_with("http://localhost") || u.starts_with("http://127.0.0.1")) && u.len() > "https://".len()
}

impl App {
    fn connections_write(&mut self, kind: &'static str, f: impl FnOnce(&mut crate::person::Person) -> anyhow::Result<Value> + Send + 'static) {
        self.nav.connect.busy = true;
        self.nav.connect.error = None;
        self.nav.jobs.write(Job::Write(kind), jobs::origin(), f);
    }

    /// A write answered: the list is read again (and the form closes once its connection is made).
    pub(crate) fn connections_answered(&mut self, kind: &'static str, r: Result<Value, String>) {
        let c = &mut self.nav.connect;
        c.busy = false;
        match r {
            Ok(v) => {
                if kind == "apps_connect" {
                    c.form = None;
                    // a server that wants its own login lists no tools before it: its consent page in the browser, as
                    // the web's AppsPanel `connect` (navigate to `signinUrl` on `needs_sign_in`)
                    let cid = v["connection"]["id"].as_str().filter(|_| v["connection"]["needs_sign_in"] == true);
                    if let (Some(room), Some(cid)) = (self.room_id.as_deref(), cid) {
                        c.signin_sent = crate::open_url(&crate::apps::signin_url(&jobs::origin(), room, cid)).is_ok();
                    }
                }
                c.remove = None;
            }
            // never the server's words (those go to the log): the action that failed (snackbar.rs, the translator)
            Err(e) => {
                let action = match kind {
                    "apps_connect" => "Não deu para conectar o app.",
                    "apps_refresh" => "Não deu para atualizar o app.",
                    "apps_signout" => "Não deu para sair do app.",
                    _ => "Não deu para remover o app.",
                };
                c.error = Some(crate::snackbar::log_text(kind, &e, action).into());
            }
        }
        if let Some(rid) = self.room_id.clone() {
            self.nav.jobs.write(Job::Read("connections"), jobs::origin(), move |pe| Ok(json!({"room": rid, "v": pe.get(&format!("/api/books/{rid}/connections"))?})));
        }
    }

    /// "Conectar app" (`small`: the header's outline sm, else the empty pane's default) and, open, its form.
    pub(crate) fn connect_button(&mut self, ui: &mut Ui, small: bool) {
        if self.nav.connect.form.is_some() {
            return;
        }
        let b = Button::new(tr("Conectar app"));
        let b = if small { b.variant(Variant::Outline).size(BtnSize::Sm) } else { b };
        let r = ui.add(b);
        self.hits.insert("apps_connect".into(), r.rect);
        if r.clicked() {
            self.nav.connect.form = Some((String::new(), "me"));
        }
    }

    /// The form (web AppsPanel `<form>`: rounded-control border p-3 space-y-3).
    pub(crate) fn connect_form(&mut self, ui: &mut Ui, room: &str, p: &Palette) {
        let Some((mut url, mut scope)) = self.nav.connect.form.clone() else { return };
        let busy = self.nav.connect.busy;
        let (mut cancel, mut go) = (false, false);
        Frame::new().stroke(Stroke::new(1.0, p.border)).corner_radius(crate::ds::radius::CONTROL).inner_margin(Margin::same(12)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 12.0;
            ui.label(RichText::new(tr("URL do servidor MCP")).font(crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::MEDIUM)).color(p.foreground));
            let out = Input::new(&mut url).id(egui::Id::new("apps_url")).hint("https://…/mcp").show(ui);
            go |= out.response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.add(egui::Label::new(RichText::new(tr("Sem token aqui: se o servidor pedir login, cada pessoa entra com a própria conta dela, e o deco.chat só diz quem é e de qual sala.")).size(crate::ds::text::XS.size).color(p.muted_fg)).wrap());
            ui.label(RichText::new(tr("Quem pode usar")).font(crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::MEDIUM)).color(p.foreground));
            for (value, label) in [("me", tr("Só minha: só eu e meus agents")), ("room", tr("Da sala: todo mundo vê; cada um entra com a própria conta"))] {
                if crate::ds::radio::item(ui, egui::Id::new(("apps_scope", value)), scope == value, label, !busy).clicked() {
                    scope = value;
                }
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                cancel = ui.add(Button::new(tr("Cancelar")).variant(Variant::Outline).enabled(!busy)).clicked();
                let r = ui.add(Button::new(if busy { tr("Conectando…") } else { tr("Conectar") }).enabled(!busy && valid_url(&url)));
                self.hits.insert("apps_connect_go".into(), r.rect);
                go |= r.clicked();
            });
        });
        if cancel {
            self.nav.connect.form = None;
            self.nav.connect.error = None;
            return;
        }
        self.nav.connect.form = Some((url.clone(), scope));
        if go && !busy && valid_url(&url) {
            let path = format!("/api/books/{}/connections", crate::person::url_encode(room));
            let url = url.trim().to_string();
            self.connections_write("apps_connect", move |pe| pe.api_post(&path, json!({ "url": url, "scope": scope })));
        }
    }

    /// "Entre pra abrir este app" (web AppFrame's `signin` EmptyState): the connection's title and host from the room's
    /// list (its id while that list is not read), the lock, "Entrar". True: "Entrar" was clicked.
    pub(crate) fn app_signin(&mut self, ui: &mut Ui, cid: &str, _p: &Palette) -> bool {
        let c = self.nav.connections.as_ref().and_then(|(_, v)| v["connections"].as_array()?.iter().find(|c| c["id"] == cid).cloned());
        let field = |k: &str| c.as_ref().and_then(|c| c[k].as_str()).filter(|s| !s.is_empty()).unwrap_or(cid).to_string();
        let (conn, host) = (field("title"), field("host"));
        let about = trf("{conn} pede que você entre com a sua conta do {host}. Depois o app abre aqui.", &[("conn", &conn), ("host", &host)]);
        let mut go = false;
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() / 2.0 - 120.0).max(0.0)); // items-center justify-center
            let state = crate::ds::empty_state::EmptyState::new(tr("Entre pra abrir este app")).icon(crate::icons::Icon::Lock).description(&about).action(None, tr("Entrar"));
            if let Some(r) = state.show(ui, |_| {}) {
                self.hits.insert("app_signin".into(), r.rect);
                go = r.clicked();
            }
        });
        go
    }

    /// A connection's header actions and its signed-in line (web AppsPanel `data-connection-card` header).
    pub(crate) fn connection_actions(&mut self, ui: &mut Ui, room: &str, c: &Value, p: &Palette) {
        let (id, title, host) = (c["id"].as_str().unwrap_or("").to_string(), c["title"].as_str().unwrap_or("").to_string(), c["host"].as_str().unwrap_or("").to_string());
        let busy = self.nav.connect.busy;
        let base = format!("/api/books/{}/connections/{}", crate::person::url_encode(room), crate::person::url_encode(&id));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if ui.add(Button::new(tr("Atualizar")).variant(Variant::Ghost).size(BtnSize::Sm).enabled(!busy)).clicked() {
                let path = format!("{base}/refresh");
                self.connections_write("apps_refresh", move |pe| pe.api_post(&path, json!({})));
            }
            if c["mine"] == true {
                let r = ui.add(Button::new(tr("Remover")).variant(Variant::Ghost).size(BtnSize::Sm).enabled(!busy));
                self.hits.insert("apps_remove".into(), r.rect);
                if r.clicked() {
                    self.nav.connect.remove = Some((id.clone(), title.clone()));
                }
            }
        });
        if c["signed_in"] == true {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(trf("Você entrou em {host} com a sua conta.", &[("host", &host)])).size(crate::ds::text::XS.size).color(p.muted_fg));
                // the web's Button variant link at text-xs: underlined, in the line's size
                let out = RichText::new(tr("Sair")).size(crate::ds::text::XS.size).color(p.foreground).underline();
                if ui.add_enabled(!busy, egui::Label::new(out).sense(egui::Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    let path = format!("{base}/signout");
                    self.connections_write("apps_signout", move |pe| pe.api_post(&path, json!({})));
                }
            });
        }
    }

    /// "Remover conexão" (web ConfirmDialog).
    pub(crate) fn connection_remove_confirm(&mut self, ctx: &egui::Context) {
        let Some((id, title)) = self.nav.connect.remove.clone() else { return };
        let Some(room) = self.room_id.clone() else { return };
        let busy = self.nav.connect.busy;
        let (mut yes, mut no) = (false, false);
        let modal = Dialog::new("apps_remove").alert().title(tr("Remover conexão")).description(trf("Remover a conexão {name}? Os apps dela saem da sala.", &[("name", &title)])).busy(busy).show(ctx, |ui| {
            let a = dialog::confirm_footer(ui, tr("Remover"), Variant::Destructive, busy);
            self.hits.insert("apps_remove_ok".into(), a.action);
            (yes, no) = (a.yes, a.no);
        });
        if no || modal.close && !yes {
            self.nav.connect.remove = None;
        } else if yes && !busy {
            let path = format!("/api/books/{}/connections/{}", crate::person::url_encode(&room), crate::person::url_encode(&id));
            self.connections_write("apps_delete", move |pe| pe.api_delete(&path));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_url_is_https_or_local() {
        assert!(valid_url("https://mcp.example.com/mcp"));
        assert!(valid_url(" http://localhost:3000/mcp "));
        assert!(!valid_url("http://example.com/mcp"));
        assert!(!valid_url("https://"));
        assert!(!valid_url("ftp://x"));
        assert!(answers("apps_connect") && !answers("settings_x"));
    }
}
