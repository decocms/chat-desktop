//! The web's room-app link control (ShareButton.svelte), backed by the same person-scoped API.
use anyhow::{Context as _, Result, bail};
use egui::{Rect, Response, Ui};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::ds::button::{Button, Size, Variant};
use crate::ds::float::{Align, Side};
use crate::ds::popover::Popover;
use crate::i18n::tr;
use crate::icons::Icon;
use crate::{App, jobs::Job};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Target {
    room: String,
    file: String,
    account: String,
}

impl Target {
    pub(crate) fn for_file(room: &str, account: &str, file: &Value) -> Option<Self> {
        let id = file["id"].as_str().filter(|id| !id.is_empty())?;
        let tool = file["name"].as_str()?.strip_prefix("apps/")?.strip_suffix(".html")?;
        (file["type"] == "text/html" && crate::apps::valid_name(tool) && !room.is_empty() && !account.is_empty()).then(|| Self {
            room: room.into(),
            file: id.into(),
            account: account.into(),
        })
    }

    pub(crate) fn for_open_app(room: &str, account: &str, name: &str, files: &[Value]) -> Option<Self> {
        let exact = format!("apps/{name}.html");
        let flat = format!("apps_{name}.html");
        // Resolve the same newest HTML the viewer reads. The server only shares the canonical room app.
        let file = files.iter().find(|f| f["name"] == exact.as_str() || f["name"] == flat.as_str())?;
        Self::for_file(room, account, file)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Request {
    State,
    Publish,
    Revoke(String),
}

#[derive(Clone, Deserialize)]
pub(crate) struct Link {
    url: String,
    token: String,
}

#[derive(Clone)]
pub(crate) enum Status {
    Pending(Option<Link>),
    Ready(Option<Link>),
    Unavailable,
}

impl Status {
    fn link(&self) -> Option<&Link> {
        match self {
            Self::Pending(link) | Self::Ready(link) => link.as_ref(),
            Self::Unavailable => None,
        }
    }
}

fn share_link(value: &Value, origin: &str) -> Result<()> {
    let link: Link = serde_json::from_value(value.clone()).context("invalid app share response")?;
    let token = &link.token;
    if token.len() != 43
        || !token.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
        || link.url != format!("{origin}/s/{token}")
    {
        bail!("invalid app share link");
    }
    Ok(())
}

fn request(origin: &str, target: &Target, action: &Request) -> Result<Value> {
    crate::person::saved(origin, |person| {
        let link = match action {
            Request::State => {
                use crate::person::url_encode;
                let path = format!("/api/share?book={}&fid={}", url_encode(&target.room), url_encode(&target.file));
                person.get(&path)?.get("link").cloned().context("missing app share state")?
            }
            Request::Publish => person.api_post("/api/share", json!({ "book": target.room, "fid": target.file }))?,
            Request::Revoke(token) => {
                person.api_delete(&format!("/api/share/{}", crate::person::url_encode(token)))?;
                return Ok(Value::Null);
            }
        };
        if !link.is_null() || matches!(action, Request::Publish) {
            share_link(&link, origin)?;
        }
        Ok(link)
    })
}

impl App {
    fn request_app_share(&mut self, target: &Target, action: Request) {
        let status = self.nav.app_shares.get(target);
        if matches!(status, Some(Status::Pending(_))) {
            return;
        }
        let last = status.and_then(Status::link).cloned();
        self.nav.app_shares.insert(target.clone(), Status::Pending(last));
        let origin = crate::jobs::origin();
        let target = target.clone();
        self.nav.jobs.run(Job::AppShare(target.clone(), action.clone()), move || request(&origin, &target, &action));
    }

    pub(crate) fn app_share_answered(&mut self, target: Target, action: Request, answer: Result<Value, String>) {
        if target.account != self.me_email() {
            self.nav.app_shares.remove(&target);
            return;
        }
        let state = match answer.and_then(|v| serde_json::from_value::<Option<Link>>(v).map_err(|e| e.to_string())) {
            Ok(link) => {
                if matches!(action, Request::Publish) {
                    if let Some(link) = &link {
                        if self.copy_url(link.url.clone()) {
                            self.say(tr("Link copiado. Qualquer pessoa com o link vê este app."));
                        } else {
                            self.say(tr("Link criado. Qualquer pessoa com o link vê este app."));
                        }
                    }
                } else if matches!(action, Request::Revoke(_)) {
                    self.say(tr("Link desativado"));
                }
                Status::Ready(link)
            }
            Err(_) => {
                match action {
                    Request::State => {}
                    Request::Publish => self.say(tr("Não consegui criar o link.")),
                    Request::Revoke(_) => self.say(tr("Não consegui desativar o link.")),
                }
                Status::Unavailable
            }
        };
        self.nav.app_shares.insert(target, state);
    }

    fn app_share_widget(&self, target: &Target) -> Button {
        let status = self.nav.app_shares.get(target);
        if status.and_then(Status::link).is_some() {
            return Button::new(tr("Público"))
                .leading(Icon::Link)
                .size(Size::Sm)
                .variant(Variant::Brand)
                .tooltip(tr("Público: qualquer pessoa com o link"));
        }
        let tip = if matches!(status, Some(Status::Ready(None))) { tr("Privado: só quem está na sala") } else { tr("Quem vê este app") };
        Button::icon(Icon::Link, tr("Quem vê este app")).variant(Variant::Ghost).tooltip(tip)
    }

    pub(crate) fn app_share_width(&self, ui: &Ui, target: &Target) -> f32 {
        self.app_share_widget(target).measure(ui).x
    }

    pub(crate) fn app_share_button(&mut self, ui: &mut Ui, target: &Target, rect: Option<Rect>) -> Response {
        let button = self.app_share_widget(target);
        let response = if let Some(rect) = rect { ui.put(rect, button) } else { ui.add(button) };
        self.hits.insert("app_share".into(), response.rect);
        if self.nav.app_shares.get(target).and_then(Status::link).is_some() {
            let colors = crate::ds::colors(ui.ctx());
            let dot = response.rect.right_top() + egui::vec2(-2.0, 3.0);
            ui.painter().circle_filled(dot, 4.0, colors.background);
            ui.painter().circle_filled(dot, 3.0, colors.brand_foreground);
        }
        if ui.is_rect_visible(response.rect) && (response.clicked() || !self.nav.app_shares.contains_key(target)) {
            self.request_app_share(target, Request::State);
        }
        let state = self.nav.app_shares.get(target).cloned();
        let mut change = None;
        let mut copy = None;
        let _ = Popover::toggle(&response)
            .configure(|p| p.align(Align::End).side(Side::Bottom, 6.0).width(Some(288.0)))
            .show(|ui| {
                ui.label(egui::RichText::new(tr("Quem vê este app")).font(crate::ds::body(crate::ds::weight::SEMIBOLD)));
                let ready = if let Some(Status::Ready(link)) = &state { Some(link.as_ref()) } else { None };
                let link = ready.flatten();
                for (is_public, icon, label, hint) in [
                    (false, Icon::Lock, "Privado", "Só quem está na sala"),
                    (true, Icon::Globe, "Público", "Qualquer pessoa com o link"),
                ] {
                    let active = ready.is_some() && is_public == link.is_some();
                    let choice = Button::new(tr(label)).leading(icon).variant(Variant::Menu).full_width().selected(active)
                        .enabled(ready.is_some() && !active).tooltip(tr(hint));
                    let choice = if active { choice.trailing(Icon::Check) } else { choice };
                    let hit = ui.add(choice);
                    self.hits.insert(if is_public { "app_share_public" } else { "app_share_private" }.into(), hit.rect);
                    ui.label(egui::RichText::new(tr(hint)).font(crate::ds::meta()).color(crate::ds::colors(ui.ctx()).muted_foreground));
                    if hit.clicked() {
                        change = if is_public { Some(Request::Publish) } else { link.map(|l| Request::Revoke(l.token.clone())) };
                    }
                }
                if let Some(link) = link {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let copy_button = Button::new(tr("Copiar")).size(Size::Sm);
                        let width = (ui.available_width() - copy_button.measure(ui).x - ui.spacing().item_spacing.x).max(60.0);
                        ui.add(egui::TextEdit::singleline(&mut link.url.as_str()).desired_width(width));
                        if ui.add(copy_button).clicked() {
                            copy = Some(link.url.clone());
                        }
                    });
                    if ui.add(Button::new(tr("Desativar link")).size(Size::Sm).variant(Variant::GhostDestructive)).clicked() {
                        change = Some(Request::Revoke(link.token.clone()));
                    }
                }
                if matches!(state, Some(Status::Unavailable)) {
                    ui.label(tr("Não consegui consultar o link."));
                    if ui.add(Button::new(tr("Tentar novamente")).size(Size::Sm)).clicked() {
                        change = Some(Request::State);
                    }
                }
            });
        if let Some(url) = copy {
            self.copy_url(url);
        }
        if let Some(action) = change {
            self.request_app_share(target, action);
        }
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_canonical_room_html_apps_have_a_share_target() {
        let html = |name| json!({"id": "a1", "name": name, "type": "text/html"});
        let app = html("apps/report.html");
        assert!(Target::for_file("room", "me", &app).is_some());
        for name in ["report.html", "apps_report.html", "apps/report.HTML", "apps/sub/report.html"] {
            assert!(Target::for_file("room", "me", &html(name)).is_none());
        }
        let binary = json!({"id": "a2", "name": "apps/report.html", "type": "application/octet-stream"});
        assert!(Target::for_file("room", "me", &binary).is_none());
        assert!(Target::for_open_app("room", "me", "report", &[html("apps_report.html"), app]).is_none());
    }

    #[test]
    fn share_responses_are_bound_to_the_server_and_public_path() {
        let token = "a".repeat(43);
        let origin = "https://chat.decocms.com";
        assert!(share_link(&json!({"url": format!("{origin}/s/{token}"), "token": token}), origin).is_ok());
        assert!(share_link(&json!({"url": format!("https://other.example/s/{token}"), "token": token}), origin).is_err());
        assert!(share_link(&json!({"url": format!("{origin}/b/{token}"), "token": token}), origin).is_err());
    }
}
