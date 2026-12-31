//! The web's room-app "Compartilhar" (ShareButton.svelte), backed by the same person-scoped API: the two links of the
//! app (the room with the app beside, the app alone) and who sees it (Privado / Público). A Sala privada's app never
//! gets a public link (decocms/chat src/share.ts `private_share`): no choice there, one muted line instead.
use anyhow::{Context as _, Result, bail};
use egui::{Rect, Response, Ui};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::ds::button::{Button, Size, Variant};
use crate::ds::float::{Align, Side};
use crate::ds::popover::Popover;
use crate::ds::sp;
use crate::i18n::tr;
use crate::icons::Icon;
use crate::{App, jobs::Job};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Target {
    room: String,
    file: String,
    tool: String,
    account: String,
}

impl Target {
    pub(crate) fn for_file(room: &str, account: &str, file: &Value) -> Option<Self> {
        let id = file["id"].as_str().filter(|id| !id.is_empty())?;
        let tool = file["name"].as_str()?.strip_prefix("apps/")?.strip_suffix(".html")?;
        (file["type"] == "text/html" && crate::apps::valid_name(tool) && !room.is_empty() && !account.is_empty()).then(|| Self {
            room: room.into(),
            file: id.into(),
            tool: tool.into(),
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

/// The two links that "Compartilhar" copies (web share.ts appShareLinks): the room with the app open beside the chat
/// (members only; the room's access page for anyone else), and the app alone, full page: the public link of a public
/// app, else /b/<room>/apps/<name> (decocms/chat src/index.ts: members only).
pub(crate) fn share_links(origin: &str, room: &str, tool: &str, public: Option<&str>) -> Option<(String, String)> {
    let in_room = crate::links::app_link(origin, room, None, tool)?;
    let alone = public.map(String::from).unwrap_or_else(|| {
        format!("{}/b/{}/apps/{}", origin.trim_end_matches('/'), crate::person::url_encode(room), crate::person::url_encode(tool))
    });
    Some((in_room, alone))
}

/// The menu's width: its longest hint ("Só o app, para qualquer pessoa com o link") on one line between the icons.
const MENU_W: f32 = sp(88.0);
/// The menu's padding: `p-3`, as the web's.
const MENU_PAD: f32 = sp(3.0);
/// The rows' side padding (Button's `px-3` with an icon): the titles start at the rows' icons.
const ROW_PAD: f32 = sp(3.0);

/// "Quem vê este app": Privado and Público, or nothing in a Sala privada (web share.ts appShareVisibility).
fn visibility_choices(private_room: bool) -> &'static [(bool, Icon, &'static str, &'static str)] {
    if private_room {
        return &[];
    }
    &[(false, Icon::Lock, "Privado", "Só quem está na sala"), (true, Icon::Globe, "Público", "Qualquer pessoa com o link")]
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
    /// The app's room is a Sala privada (/api/me `private`).
    fn private_room(&self, target: &Target) -> bool {
        self.rooms.iter().any(|r| r.room_id == target.room && r.private)
    }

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
                    Request::Publish => self.say(tr("Não deu para criar o link.")),
                    Request::Revoke(_) => self.say(tr("Não deu para desativar o link.")),
                }
                Status::Unavailable
            }
        };
        self.nav.app_shares.insert(target, state);
    }

    /// `labeled`: the open app's top bar says "Compartilhar"; the chat card's is the icon (or "Público").
    fn app_share_widget(&self, target: &Target, labeled: bool) -> Button {
        let status = self.nav.app_shares.get(target);
        let private_room = self.private_room(target);
        let public = !private_room && status.and_then(Status::link).is_some();
        let privacy = if private_room {
            tr("Sala privada: só membros abrem este app")
        } else if public {
            tr("Público: qualquer pessoa com o link")
        } else if matches!(status, Some(Status::Ready(None))) {
            tr("Privado: só quem está na sala")
        } else {
            tr("Quem vê este app")
        };
        let tip = format!("{} · {privacy}", tr("Compartilhar"));
        let button = if labeled {
            Button::new(tr("Compartilhar")).leading(Icon::Forward).size(Size::Sm)
        } else if public {
            Button::new(tr("Público")).leading(Icon::Forward).size(Size::Sm)
        } else {
            Button::icon(Icon::Forward, tr("Compartilhar"))
        };
        button.variant(if public { Variant::Brand } else { Variant::Ghost }).tooltip(tip)
    }

    pub(crate) fn app_share_width(&self, ui: &Ui, target: &Target) -> f32 {
        self.app_share_widget(target, false).measure(ui).x
    }

    pub(crate) fn app_share_button(&mut self, ui: &mut Ui, target: &Target, rect: Option<Rect>) -> Response {
        let button = self.app_share_widget(target, rect.is_none());
        let response = if let Some(rect) = rect { ui.put(rect, button) } else { ui.add(button) };
        self.hits.insert(if rect.is_none() { "app_share_bar" } else { "app_share" }.into(), response.rect);
        let private_room = self.private_room(target);
        if !private_room && self.nav.app_shares.get(target).and_then(Status::link).is_some() {
            let colors = crate::ds::colors(ui.ctx());
            let dot = response.rect.right_top() + egui::vec2(-2.0, 3.0);
            ui.painter().circle_filled(dot, 4.0, colors.background);
            ui.painter().circle_filled(dot, 3.0, colors.brand_foreground);
        }
        // A Sala privada's app has no public link: nothing to ask.
        if !private_room && ui.is_rect_visible(response.rect) && (response.clicked() || !self.nav.app_shares.contains_key(target)) {
            self.request_app_share(target, Request::State);
        }
        let state = if private_room { None } else { self.nav.app_shares.get(target).cloned() };
        let mut change = None;
        let mut copy = None;
        let _ = Popover::toggle(&response)
            .configure(|p| p.align(Align::End).side(Side::Bottom, 6.0).width(Some(MENU_W)).pad(egui::Vec2::splat(MENU_PAD)))
            .show(|ui| {
                let muted = crate::ds::colors(ui.ctx()).muted_foreground;
                // `gap-1` between the rows (web `grid gap-1`); a title adds 4 of its own: `mb-2` as the web's
                ui.spacing_mut().item_spacing.y = sp(1.0);
                // web ShareButton: a section's title is `text-xs font-semibold text-muted-foreground`, each row holds its
                // icon, its label over its hint and its trailing icon (Button::description). The title starts where the
                // rows' icons do (`px-3`).
                let title = |ui: &mut Ui, text: &'static str| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        ui.add_space(ROW_PAD);
                        ui.label(egui::RichText::new(tr(text)).font(crate::ds::font(crate::ds::text::XS.size, crate::ds::weight::SEMIBOLD)).color(muted));
                    });
                    ui.add_space(sp(1.0));
                };
                title(ui, "Compartilhar");
                let public = state.as_ref().and_then(Status::link).map(|l| l.url.as_str());
                if let Some((in_room, alone)) = share_links(&crate::jobs::origin(), &target.room, &target.tool, public) {
                    let alone_hint = if public.is_some() { "Só o app, para qualquer pessoa com o link" } else { "Só o app, para quem está na sala" };
                    for (hit, icon, label, hint, url) in [
                        ("app_share_room", Icon::LayoutRight, "Link do app na sala", "Abre a sala com o app ao lado", in_room),
                        ("app_share_direct", Icon::LinkExternal, "Link direto do app", alone_hint, alone),
                    ] {
                        let row = ui.add(Button::new(tr(label)).description(tr(hint)).leading(icon).trailing(Icon::Copy).variant(Variant::Menu).full_width().tooltip(url.clone()));
                        self.hits.insert(hit.into(), row.rect);
                        if row.clicked() {
                            copy = Some(url);
                        }
                    }
                }
                ui.add_space(sp(3.0)); // with the `gap-1`: `mt-4` between the two groups
                if private_room {
                    let line = ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        ui.add_space(ROW_PAD);
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                        crate::icons::paint(ui.painter(), r, Icon::Lock, 14.0, muted);
                        ui.label(egui::RichText::new(tr("Sala privada: só membros abrem este app")).font(crate::ds::meta()).color(muted));
                    });
                    self.hits.insert("app_share_private_room".into(), line.response.rect);
                } else {
                    title(ui, "Quem vê este app");
                }
                let ready = if let Some(Status::Ready(link)) = &state { Some(link.as_ref()) } else { None };
                let link = ready.flatten();
                for &(is_public, icon, label, hint) in visibility_choices(private_room) {
                    let active = ready.is_some() && is_public == link.is_some();
                    let choice = Button::new(tr(label)).description(tr(hint)).leading(icon).variant(Variant::Menu).full_width().selected(active)
                        .enabled(ready.is_some());
                    let choice = if active { choice.trailing(Icon::Check) } else { choice };
                    let hit = ui.add(choice);
                    self.hits.insert(if is_public { "app_share_public" } else { "app_share_private" }.into(), hit.rect);
                    if hit.clicked() && !active {
                        change = if is_public { Some(Request::Publish) } else { link.map(|l| Request::Revoke(l.token.clone())) };
                    }
                }
                if matches!(state, Some(Status::Unavailable)) {
                    ui.label(tr("Não deu para carregar o link."));
                    if ui.add(Button::new(tr("Tentar de novo")).size(Size::Sm)).clicked() {
                        change = Some(Request::State);
                    }
                }
            });
        if let Some(url) = copy
            && self.copy_url(url)
        {
            ui.ctx().data_mut(|d| d.insert_temp(response.id.with("ds_popover_open"), false));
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
    use crate::i18n::tr_in;

    // A Sala privada's app never gets a public link: its popover offers no Público (nor Privado).
    #[test]
    fn private_room_has_no_public_choice() {
        let labels = |p| visibility_choices(p).iter().map(|c| c.2).collect::<Vec<_>>();
        assert_eq!(labels(false), ["Privado", "Público"]);
        assert!(labels(true).is_empty());
    }

    // A row wider than the menu pushes its trailing icon out of the others' column (at 288 the longest hints did).
    #[test]
    fn every_row_fits_the_menu() {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let mut out = ctx.run_ui(Default::default(), |ui| {
            for (label, hint) in [
                ("Link do app na sala", "Abre a sala com o app ao lado"),
                ("Link direto do app", "Só o app, para quem está na sala"),
                ("Link direto do app", "Só o app, para qualquer pessoa com o link"),
                ("Privado", "Só quem está na sala"),
                ("Público", "Qualquer pessoa com o link"),
            ] {
                for en in [false, true] {
                    let row = Button::new(tr_in(en, label)).description(tr_in(en, hint)).leading(Icon::Lock).trailing(Icon::Copy).variant(Variant::Menu);
                    let (w, room) = (row.measure(ui).x, MENU_W - 2.0 * MENU_PAD);
                    assert!(w <= room, "{hint} (en: {en}): {w} in {room}");
                }
            }
        });
        out.textures_delta.clear();
    }

    // The hint is painted inside the row, so the row itself has to say it to a screen reader.
    #[test]
    fn a_row_announces_its_label_and_its_hint() {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        ctx.enable_accesskit();
        let mut out = ctx.run_ui(Default::default(), |ui| {
            ui.add(Button::new("Público").description("Qualquer pessoa com o link").leading(Icon::Globe).variant(Variant::Menu));
            ui.add(Button::new("Copiar").variant(Variant::Menu));
        });
        out.textures_delta.clear();
        let tree = out.platform_output.accesskit_update.expect("the accessibility tree");
        let said: Vec<&str> = tree.nodes.iter().filter_map(|(_, n)| n.label()).collect();
        assert!(said.contains(&"Público, Qualquer pessoa com o link"), "{said:?}");
        assert!(said.contains(&"Copiar"), "a row with no hint says its label: {said:?}");
    }

    // "Compartilhar" copies these two links; the web's scripts/share-links.test.ts checks the same ones.
    #[test]
    fn share_links_room_and_direct() {
        let o = "https://chat.decocms.com";
        let (room, alone) = share_links(o, "aaaaaaaaaaaa", "resumo", None).unwrap();
        assert_eq!(room, "https://chat.decocms.com/b/aaaaaaaaaaaa#app:room/resumo");
        assert_eq!(alone, "https://chat.decocms.com/b/aaaaaaaaaaaa/apps/resumo");
        let public = format!("{o}/s/{}", "t".repeat(43));
        assert_eq!(share_links(o, "aaaaaaaaaaaa", "resumo", Some(&public)).unwrap().1, public);
    }
}
