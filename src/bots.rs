//! People's "Bots" (web hooks/BotsSection.svelte, hooks/botsApi.ts): the room's channel bots, each with its picture,
//! its name, the BOT tag and × "Remover {name}" (after "Remover bot"), and "+" "Adicionar bot": a name and an https
//! URL; the answer brings the token and the signing secret once, shown with "Copiar" until "Pronto". Never in a DM.
//! A bot card's "Gerenciar" opens People, where this section is. Reads `GET /api/books/<room>/bots`; writes
//! `POST …/bots {name, url}` and `DELETE …/bots/<id>`.

use crate::App;
use crate::ds::button::{Button, Size as BtnSize, Variant};
use crate::ds::dialog::{self, Dialog};
use crate::ds::input::Input;
use crate::ds::tooltip::DsTooltip;
use crate::ds::{self, radius};
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::jobs::{self, Job};
use crate::theme::Palette;
use egui::{Align2, Rect, RichText, Sense, Ui, Vec2, pos2, vec2};
use serde_json::{Value, json};

/// A bot of the room's list (shared/schemas.ts `Bot`).
#[derive(Clone, Debug, PartialEq)]
pub struct Bot {
    pub id: String,
    pub name: String,
    pub avatar_url: Option<String>,
}

/// What the install answered once (`InstalledBot`): the bot, the @ asked for when a person has it, the secrets.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Made {
    pub name: String,
    pub asked: Option<String>,
    pub token: Option<String>,
    pub signing_secret: Option<String>,
}

/// "Adicionar bot": the fields, then what the install answered.
#[derive(Clone, Default)]
pub struct Form {
    pub name: String,
    pub url: String,
    pub error: Option<String>,
    pub made: Option<Made>,
    /// The secret just copied ("token" | "signing"): its button says "Copiado".
    pub copied: Option<&'static str>,
}

#[derive(Default)]
pub struct Bots {
    /// The room the list is of, and the list (None: being read).
    pub room: Option<String>,
    pub list: Option<Vec<Bot>>,
    pub load_failed: bool,
    pub error: Option<String>,
    pub busy: bool,
    pub form: Option<Form>,
    /// "Remover bot": the bot asked about.
    pub ask: Option<Bot>,
}

/// The kinds of the reads and writes (panels.rs's job loop sends their answers to `bots_answered`).
pub fn answers(kind: &str) -> bool {
    kind.starts_with("bots_")
}

fn parse_bot(v: &Value) -> Option<Bot> {
    Some(Bot {
        id: v["id"].as_str()?.to_string(),
        name: v["name"].as_str().unwrap_or("").to_string(),
        avatar_url: v["avatar_url"].as_str().filter(|s| !s.is_empty()).map(String::from),
    })
}

/// `GET …/bots`: `{bots: [Bot]}`.
pub fn parse(v: &Value) -> Vec<Bot> {
    v["bots"].as_array().map(|a| a.iter().filter_map(parse_bot).collect()).unwrap_or_default()
}

/// The web's `botUrlProblem`: https on port 443 (`{bot_id}` may stand in the path or the query, not the host).
pub fn url_problem(raw: &str) -> bool {
    let Some(rest) = raw.trim().strip_prefix("https://") else { return true };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = authority.rsplit('@').next().unwrap_or("");
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) if !host_port.ends_with(']') => (h, p),
        _ => (host_port, ""),
    };
    host.is_empty() || host.contains(['{', '}', ' ']) || !(port.is_empty() || port == "443")
}

/// A 409 `handle_taken` (web `takenText`): whose the @ is, and the suggestion when there is one.
pub fn taken_text(v: &Value) -> Option<String> {
    if v["error"] != "handle_taken" {
        return None;
    }
    let handle = v["handle"].as_str().unwrap_or("");
    Some(if v["taken_by"] == "reserved" {
        trf("@{handle} é reservado pelo deco.chat.", &[("handle", handle)])
    } else {
        match v["suggestion"].as_str() {
            Some(s) => trf("@{handle} já está em uso. Que tal @{suggestion}?", &[("handle", handle), ("suggestion", s)]),
            None => trf("@{handle} já está em uso.", &[("handle", handle)]),
        }
    })
}

/// The install's answer (`{status, body}`): the bot made, or what to say under the form.
pub fn installed(status: u64, body: &Value) -> Result<(Bot, Made), String> {
    if (200..300).contains(&status) {
        if let Some(bot) = parse_bot(body) {
            let s = |k: &str| body[k].as_str().filter(|s| !s.is_empty()).map(String::from);
            let made = Made { name: bot.name.clone(), asked: s("asked"), token: s("token"), signing_secret: s("signing_secret") };
            return Ok((bot, made));
        }
    }
    Err(taken_text(body).unwrap_or_else(|| tr("Não deu pra adicionar o bot. Tente de novo.").into()))
}

fn path(room: &str) -> String {
    format!("/api/books/{}/bots", crate::person::url_encode(room))
}

impl App {
    /// The list of this room, read once per room (and again by "Tentar de novo").
    fn bots_read(&mut self, room: &str) {
        let b = &mut self.nav.bots;
        b.room = Some(room.to_string());
        b.list = None;
        b.load_failed = false;
        b.error = None;
        b.form = None;
        b.ask = None;
        let (room, path) = (room.to_string(), path(room));
        self.nav.jobs.write(Job::Write("bots_list"), jobs::origin(), move |pe| Ok(json!({"room": room, "v": pe.get(&path)?})));
    }

    /// A read or a write answered.
    pub(crate) fn bots_answered(&mut self, kind: &'static str, r: Result<Value, String>) {
        let here = self.nav.bots.room.clone();
        let b = &mut self.nav.bots;
        match kind {
            "bots_list" => {
                let Ok(v) = r else {
                    b.load_failed = true;
                    return;
                };
                if v["room"].as_str() == here.as_deref() {
                    b.list = Some(parse(&v["v"]));
                }
            }
            "bots_add" => {
                b.busy = false;
                let Some(f) = b.form.as_mut() else { return };
                let got = match &r {
                    Ok(v) => installed(v["status"].as_u64().unwrap_or(0), &v["body"]),
                    Err(_) => Err(tr("Não deu pra adicionar o bot. Tente de novo.").into()),
                };
                match got {
                    Ok((bot, made)) => {
                        f.made = Some(made);
                        f.error = None;
                        b.list.get_or_insert_default().insert(0, bot);
                    }
                    Err(e) => f.error = Some(e),
                }
            }
            _ => {
                b.busy = false;
                let ask = b.ask.take();
                match (r, ask) {
                    (Ok(_), Some(bot)) => {
                        if let Some(l) = b.list.as_mut() {
                            l.retain(|x| x.id != bot.id);
                        }
                        b.error = None;
                    }
                    _ => b.error = Some(tr("Não deu pra remover o bot. Tente de novo.").into()),
                }
            }
        }
    }

    /// The section, at the foot of People (web PeoplePanel: not in a DM nor your own room).
    pub(crate) fn bots_section(&mut self, ui: &mut Ui, room: &str, p: &Palette) {
        if room.starts_with("dm") || !self.live {
            return;
        }
        if self.nav.bots.room.as_deref() != Some(room) {
            self.bots_read(room);
        }
        let w = ui.available_width();
        ui.add_space(16.0);
        // SectionHeader: "Bots" and its "+" (IconButton xs, "Adicionar bot")
        let (h, _) = ui.allocate_exact_size(vec2(w, 28.0), Sense::hover());
        ui.painter().text(pos2(h.left() + 8.0, h.center().y), Align2::LEFT_CENTER, tr("Bots"), ds::body(ds::weight::MEDIUM), p.muted_fg);
        let add = Rect::from_center_size(pos2(h.right() - 14.0, h.center().y), Vec2::splat(24.0));
        let r = ui.interact(add, egui::Id::new("bots_add"), Sense::click());
        ds::name(&r, tr("Adicionar bot"));
        if r.hovered() {
            ui.painter().rect_filled(add, radius::SM, p.accent);
        }
        icons::paint(ui.painter(), add.shrink(5.0), Icon::Plus, 14.0, if r.hovered() { p.foreground } else { p.muted_fg });
        self.hits.insert("bots_add".into(), add);
        if r.on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(tr("Adicionar bot")).clicked() {
            self.nav.bots.form = Some(Form::default());
        }
        if let Some(e) = self.nav.bots.error.clone() {
            ui.label(RichText::new(e).size(ds::text::XS.size).color(p.bad));
        }
        if self.nav.bots.load_failed {
            let mut again = false;
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.label(RichText::new(tr("Não deu pra carregar os bots.")).size(ds::text::XS.size).color(p.bad));
                again = ui.add(Button::new(tr("Tentar de novo")).variant(Variant::Ghost).size(BtnSize::Sm)).clicked();
            });
            if again {
                self.bots_read(room);
            }
            return;
        }
        let Some(list) = self.nav.bots.list.clone() else {
            ui.vertical_centered(|ui| ui.add(ds::spinner::Spinner::new().size(12.0)));
            return;
        };
        for (i, bot) in list.iter().enumerate() {
            // a row: min-h-9 px-2 gap-2, the picture size-7 rounded-md, the name, BOT, × (ghost-destructive)
            let (row, _) = ui.allocate_exact_size(vec2(w, 36.0), Sense::hover());
            let face = Rect::from_min_size(pos2(row.left() + 8.0, row.center().y - 14.0), Vec2::splat(28.0));
            let pic = bot.avatar_url.as_deref().is_some_and(|u| crate::avatar::paint_picture(ui.ctx(), ui.painter(), face, u, radius::MD));
            if !pic {
                ui.painter().rect_filled(face, radius::MD, p.primary);
                icons::paint(ui.painter(), Rect::from_center_size(face.center(), Vec2::splat(14.0)), Icon::Zap, 14.0, p.primary_fg);
            }
            let x = Rect::from_center_size(pos2(row.right() - 14.0, row.center().y), Vec2::splat(24.0));
            let xr = ui.interact(x, egui::Id::new(("bot_remove", &bot.id)), Sense::click());
            let label = trf("Remover {name}", &[("name", &bot.name)]);
            ds::name(&xr, &label);
            if xr.hovered() {
                ui.painter().rect_filled(x, radius::SM, crate::theme::mix(p.accent, p.bad, 0.15));
            }
            icons::paint(ui.painter(), x.shrink(5.0), Icon::X, 14.0, if xr.hovered() { p.bad } else { p.muted_fg });
            if i == 0 {
                self.hits.insert("bot_remove".into(), x);
            }
            if xr.on_hover_cursor(egui::CursorIcon::PointingHand).ds_tooltip(&label).clicked() && !self.nav.bots.busy {
                self.nav.bots.error = None;
                self.nav.bots.ask = Some(bot.clone());
            }
            // BOT (web BotTag, "Bot instalado nesta sala")
            let g = ui.painter().layout_no_wrap("BOT".into(), ds::font(10.0, ds::weight::SEMIBOLD), p.background);
            let tag = Rect::from_min_size(pos2(x.left() - 8.0 - g.size().x - 12.0, row.center().y - 7.0), vec2(g.size().x + 12.0, 14.0));
            ui.painter().rect_filled(tag, radius::FULL, p.purple_text);
            ui.painter().galley(pos2(tag.left() + 6.0, tag.center().y - g.size().y / 2.0), g, p.background);
            ui.interact(tag, egui::Id::new(("bot_tag", &bot.id)), Sense::hover()).ds_tooltip(tr("Bot instalado nesta sala"));
            let left = face.right() + 8.0;
            let mut job = egui::text::LayoutJob::simple_singleline(bot.name.clone(), ds::body(ds::weight::REGULAR), p.foreground);
            job.wrap = egui::text::TextWrapping::truncate_at_width((tag.left() - 8.0 - left).max(20.0));
            let g = ui.painter().layout_job(job);
            ui.painter().galley(pos2(left, row.center().y - g.size().y / 2.0), g, p.foreground);
        }
    }

    /// "Adicionar bot" and "Remover bot" (web TitledDialog and ConfirmDialog), over the window.
    pub(crate) fn bots_dialogs(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(room) = self.nav.bots.room.clone() else { return };
        if self.room_id.as_deref() != Some(room.as_str()) {
            self.nav.bots.form = None;
            self.nav.bots.ask = None;
            return;
        }
        let busy = self.nav.bots.busy;
        if let Some(bot) = self.nav.bots.ask.clone() {
            let (mut yes, mut no) = (false, false);
            let about = trf(
                "Remover o bot {name} desta sala? Ele para de receber mensagens daqui e as mensagens antigas ficam na sala. Se esta for a última sala do bot, o bot é apagado e o token deixa de valer.",
                &[("name", &bot.name)],
            );
            let modal = Dialog::new("bot_remove").alert().title(tr("Remover bot")).description(about).busy(busy).show(ctx, |ui| {
                let a = dialog::confirm_footer(ui, tr("Remover"), Variant::Destructive, busy);
                self.hits.insert("bot_remove_ok".into(), a.action);
                (yes, no) = (a.yes, a.no);
            });
            if no || modal.close && !yes {
                self.nav.bots.ask = None;
            } else if yes && !busy {
                self.nav.bots.busy = true;
                let path = format!("{}/{}", path(&room), crate::person::url_encode(&bot.id));
                self.nav.jobs.write(Job::Write("bots_remove"), jobs::origin(), move |pe| pe.api_delete(&path));
            }
        }
        let Some(mut f) = self.nav.bots.form.clone() else { return };
        let (mut go, mut done) = (false, false);
        let modal = Dialog::new("bot_add")
            .title(tr("Adicionar bot"))
            .description(tr("Este bot recebe o que for dirigido a ele nesta sala (só mensagens públicas)."))
            .close_label(tr("Fechar"))
            .width(576.0)
            .busy(busy)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                let w = ui.available_width();
                let wrapped = |ui: &mut Ui, text: &str, color| {
                    ui.add(egui::Label::new(RichText::new(text).size(ds::text::XS.size).color(color)).wrap());
                };
                if let Some(m) = f.made.clone() {
                    // the warning (Alert variant warning), the @ asked for, then each secret with "Copiar"
                    egui::Frame::new().fill(p.warning.gamma_multiply(0.12)).corner_radius(radius::CONTROL).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
                        ui.set_width(w - 20.0);
                        ui.horizontal_top(|ui| {
                            let (ir, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                            icons::paint(ui.painter(), ir, Icon::AlertTriangle, 16.0, p.warning);
                            ui.add(egui::Label::new(RichText::new(tr("Copie agora: o token e o segredo de assinatura aparecem só desta vez. Trate como senha.")).font(ds::body(ds::weight::REGULAR)).color(p.foreground)).wrap());
                        });
                    });
                    ui.add_space(6.0);
                    if let Some(asked) = &m.asked {
                        wrapped(ui, &trf("@{asked} é de uma pessoa, então o bot ficou @{name}.", &[("asked", asked), ("name", &m.name)]), p.muted_fg);
                    }
                    for (key, label, value) in [("token", tr("Token"), m.token.clone()), ("signing", tr("Segredo de assinatura"), m.signing_secret.clone())] {
                        let Some(value) = value else { continue };
                        ui.add_space(6.0);
                        ui.label(RichText::new(label).font(ds::font(ds::text::XS.size, ds::weight::MEDIUM)).color(p.foreground));
                        ui.horizontal(|ui| {
                            egui::Frame::new().fill(p.muted.gamma_multiply(0.5)).stroke(egui::Stroke::new(1.0, p.border)).corner_radius(radius::CONTROL).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
                                ui.set_width(w - 24.0 - 40.0);
                                ui.add(egui::Label::new(RichText::new(&value).monospace().size(ds::text::XS.size).color(p.foreground)).wrap().selectable(true));
                            });
                            let copied = f.copied == Some(key);
                            let b = ui.add(Button::icon(if copied { Icon::Check } else { Icon::Copy }, if copied { tr("Copiado") } else { tr("Copiar") }).size(BtnSize::Icon));
                            self.hits.insert(format!("bot_copy_{key}"), b.rect);
                            if b.clicked() {
                                ui.ctx().copy_text(value.clone());
                                f.copied = Some(key);
                            }
                        });
                    }
                    dialog::footer(ui, |ui| {
                        let b = ui.add(Button::new(tr("Pronto")));
                        self.hits.insert("bot_done".into(), b.rect);
                        done = b.clicked();
                    });
                    return;
                }
                ui.label(RichText::new(tr("Nome do bot")).font(ds::font(ds::text::SM.size, ds::weight::MEDIUM)).color(p.foreground));
                let n = Input::new(&mut f.name).id(egui::Id::new("bot_name")).show(ui);
                if f.name.chars().count() > 40 {
                    f.name = f.name.chars().take(40).collect();
                }
                self.hits.insert("bot_name".into(), n.response.rect);
                ui.add_space(10.0);
                ui.label(RichText::new(tr("URL do bot")).font(ds::font(ds::text::SM.size, ds::weight::MEDIUM)).color(p.foreground));
                let u = Input::new(&mut f.url).id(egui::Id::new("bot_url")).hint("https://exemplo.com/deco").show(ui);
                self.hits.insert("bot_url".into(), u.response.rect);
                go |= u.response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                wrapped(ui, tr("https, porta 443. Recebe os eventos assinados. Use {bot_id} no caminho ou na query para pôr o id do bot na URL (ex.: https://exemplo.com/events/{bot_id})."), p.muted_fg);
                if let Some(e) = &f.error {
                    wrapped(ui, e, p.bad);
                }
                dialog::footer(ui, |ui| {
                    let b = ui.add(Button::new(tr("Adicionar bot")).enabled(!busy));
                    self.hits.insert("bot_submit".into(), b.rect);
                    go |= b.clicked();
                });
            });
        if done || modal.close && !busy {
            self.nav.bots.form = None;
            return;
        }
        if go && !busy && f.made.is_none() {
            if f.name.trim().is_empty() {
                f.error = Some(tr("Dê um nome ao bot.").into());
            } else if url_problem(&f.url) {
                f.error = Some(tr("Use uma URL https (porta 443), como https://exemplo.com/deco.").into());
            } else {
                f.error = None;
                self.nav.bots.busy = true;
                let (path, body) = (path(&room), json!({"name": f.name.trim(), "url": f.url.trim()}));
                self.nav.jobs.write(Job::Write("bots_add"), jobs::origin(), move |pe| {
                    let (status, body) = pe.api_post_status(&path, body)?;
                    Ok(json!({"status": status, "body": body}))
                });
            }
        }
        self.nav.bots.form = Some(f);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_and_the_install_answer() {
        let v = json!({"bots": [{"id": "b1", "name": "deploy", "avatar_url": "/api/books/r/bot-avatar/b1?v=2"}, {"id": "b2", "name": "ci", "avatar_url": null}, {"name": "no id"}]});
        let l = parse(&v);
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].avatar_url.as_deref(), Some("/api/books/r/bot-avatar/b1?v=2"));
        assert_eq!(l[1].avatar_url, None);
        let (bot, made) = installed(200, &json!({"id": "b3", "name": "deploy-bot", "token": "t", "signing_secret": "s", "asked": "deploy"})).unwrap();
        assert_eq!(bot.id, "b3");
        assert_eq!(made, Made { name: "deploy-bot".into(), asked: Some("deploy".into()), token: Some("t".into()), signing_secret: Some("s".into()) });
        assert_eq!(installed(409, &json!({"error": "handle_taken", "handle": "ana", "taken_by": "person", "suggestion": "ana-bot"})).unwrap_err(), trf("@{handle} já está em uso. Que tal @{suggestion}?", &[("handle", "ana"), ("suggestion", "ana-bot")]));
        assert_eq!(installed(409, &json!({"error": "handle_taken", "handle": "chat", "taken_by": "reserved"})).unwrap_err(), trf("@{handle} é reservado pelo deco.chat.", &[("handle", "chat")]));
        assert_eq!(installed(500, &json!({})).unwrap_err(), tr("Não deu pra adicionar o bot. Tente de novo."));
        assert!(answers("bots_add") && !answers("apps_connect"));
    }

    #[test]
    fn a_bot_url_is_https_on_443() {
        assert!(!url_problem("https://exemplo.com/deco"));
        assert!(!url_problem(" https://exemplo.com:443/events/{bot_id} "));
        assert!(!url_problem("https://exemplo.com/e?bot={bot_id}"));
        assert!(url_problem("http://exemplo.com/deco"));
        assert!(url_problem("https://exemplo.com:8443/deco"));
        assert!(url_problem("https://{bot_id}.exemplo.com/deco"));
        assert!(url_problem("https://"));
        assert!(url_problem("exemplo.com"));
    }
}
