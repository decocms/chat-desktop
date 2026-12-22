//! The welcome's end, in the room it turned into: one dialog over the room, "Sua sala está pronta" (web
//! features/welcome/WelcomeLanding.svelte, decocms/chat#1583; mock v3 approved by Pamela, deco.chat thread 88c30e5a).
//!
//! - Header: the room's tile with a green check, "Sua sala está pronta", the room's name and what it is about.
//! - Your agent's card, live from the call (welcome.rs `welcome_land`, the `onb_land` answer) and the room's messages:
//!   chamando → chamei → lendo a sala (after 20 s) → já respondeu, or not in the room ("Ligar aqui"), or the call
//!   failed; @chat's welcome when you skipped your agent ("Conectar o seu agent").
//! - "Chame quem trabalha nisso com você": "Copiar link de convite" ("Copiado" for 2 s) and "Convidar por e-mail",
//!   which opens one row of comma-separated emails; "Enviar" posts each to `/api/books/<id>/members`, as the invite
//!   dialog (invite_dialog.rs).
//! - "Ir para a sala →" alone in the footer; it, ✕, Esc and the overlay close the dialog.
//!
//! Only for the visit that landed (kept in memory): it shows once. "Começando a sala" (room_start.rs) is closed for
//! that room when the welcome lands, so it is not under the dialog and does not come back after it.

use crate::App;
use crate::ds::button::{Button, Variant};
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::theme::Palette;
use egui::text::LayoutJob;
use egui::{Align, Color32, Frame, Layout, Margin, RichText, Sense, TextFormat, vec2};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How long the room waits for your agent's answer before it says your agent is reading the room (web READING_AFTER_MS).
const READING_AFTER: Duration = Duration::from_secs(20);
/// "Copiado" stays this long.
const COPIED_FOR: Duration = Duration::from_secs(2);

/// Your agent's call. Calling: the app asks for its seat and posts your request; Called: your request is in the room
/// and your agent has a seat there that is on; Away: your request is in the room, but no computer of yours can open your
/// agent there now; Failed: no request.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Call {
    Calling,
    Called,
    Away,
    Failed,
}

pub struct Agent {
    pub kind: &'static str,
    pub name: String,
    pub call: Call,
    /// When your request was posted.
    pub sent_at: Option<Instant>,
}

/// What the card says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    Calling,
    Called,
    Reading,
    Answered,
    Away,
    Failed,
    Skipped,
}

pub struct Landing {
    pub room: String,
    pub title: String,
    pub idea: String,
    /// None: you skipped your agent (or it was not online): @chat welcomes you.
    pub agent: Option<Agent>,
    /// The newest agent message when the dialog first drew: an agent's message after it is the answer.
    seen_agent: Option<i64>,
    copied: Option<Instant>,
    mail_open: bool,
    emails: String,
    sending: bool,
    /// (sent, the line under the e-mail row).
    result: Option<(bool, String)>,
}

impl Landing {
    pub fn new(room: String, title: String, idea: String, agent: Option<(&'static str, String)>) -> Self {
        Landing {
            room,
            title,
            idea,
            agent: agent.map(|(kind, name)| Agent { kind, name, call: Call::Calling, sent_at: None }),
            seen_agent: None,
            copied: None,
            mail_open: false,
            emails: String::new(),
            sending: false,
            result: None,
        }
    }
}

/// The card's stage from the call, whether an agent answered, and how long ago the request went.
pub fn stage(agent: Option<&Agent>, answered: bool, now: Instant) -> Stage {
    let Some(a) = agent else { return Stage::Skipped };
    match a.call {
        Call::Calling => Stage::Calling,
        Call::Away => Stage::Away,
        Call::Failed => Stage::Failed,
        Call::Called if answered => Stage::Answered,
        Call::Called if a.sent_at.is_some_and(|t| now.saturating_duration_since(t) > READING_AFTER) => Stage::Reading,
        Call::Called => Stage::Called,
    }
}

/// The card's two lines.
fn head(s: Stage) -> (&'static str, &'static str) {
    match s {
        Stage::Calling => ("Chamando o seu @{agent}…", "Estou deixando o seu pedido na sala."),
        Stage::Called => ("Chamei o seu @{agent} pra começar a sala com você", "A resposta aparece na conversa, ao vivo."),
        Stage::Reading => ("O seu @{agent} está lendo a sala…", "Seu pedido foi enviado. A resposta aparece na conversa, ao vivo."),
        Stage::Answered => ("O seu @{agent} já respondeu na sala", "O doc tem um primeiro rascunho e as threads estão na lista."),
        Stage::Away => ("O seu @{agent} ainda não está nesta sala", "Ligue ele aqui: ele lê o pedido que deixei."),
        Stage::Failed => ("Não consegui chamar o seu @{agent}", "Chame ele com @ no campo da conversa."),
        Stage::Skipped => ("Boas-vindas à {room}!", "Aqui você conversa com o seu time, e o doc da sala guarda o que importa."),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    Done,
    Now,
    Wait,
}

/// The steps under the card (the mock's), by stage.
pub fn steps(s: Stage) -> &'static [(&'static str, Step)] {
    match s {
        Stage::Calling => &[("Sala criada", Step::Done), ("Enviando o seu pedido", Step::Now), ("Doc e primeiras threads", Step::Wait)],
        Stage::Called | Stage::Reading => &[
            ("Sala criada", Step::Done),
            ("Pedido enviado: boas-vindas, rascunho do doc e 2–3 threads", Step::Done),
            ("O @{agent} escreve o doc e propõe as threads", Step::Now),
        ],
        Stage::Answered => &[("Sala criada", Step::Done), ("Pedido enviado", Step::Done), ("Doc e threads começados", Step::Done)],
        _ => &[],
    }
}

/// The emails of the row: split at commas, semicolons and spaces, lower case, each once.
pub fn split_emails(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for e in text.split(|c: char| c == ',' || c == ';' || c.is_whitespace()).map(|e| e.trim_matches(|c| c == '<' || c == '>').to_lowercase()) {
        if !e.is_empty() && !out.contains(&e) {
            out.push(e);
        }
    }
    out
}

/// An email the server takes (web people/model.ts `isEmail`).
pub fn is_email(e: &str) -> bool {
    let Some((user, host)) = e.split_once('@') else { return false };
    !user.is_empty() && !host.contains('@') && host.split_once('.').is_some_and(|(a, b)| !a.is_empty() && !b.is_empty()) && !e.contains(char::is_whitespace)
}

/// DECO_LANDING=<stage>[,email]: the screenshots hold the dialog open over the room on screen (once).
static DEMO_DONE: AtomicBool = AtomicBool::new(false);

impl App {
    /// The welcome landed in `room`: the dialog, and "Começando a sala" closed there for good.
    pub(crate) fn landing_start(&mut self, room: &str, title: &str, idea: &str, agent: Option<(&'static str, String)>) {
        self.room_start.seen.start_off.insert(room.to_string());
        self.welcome_landing = Some(Landing::new(room.to_string(), title.to_string(), idea.to_string(), agent));
    }

    /// The call's answer (`onb_land`): your request is in the room, or it is not.
    pub(crate) fn landing_called(&mut self, r: &Result<Value, String>) {
        let Some(a) = self.welcome_landing.as_mut().and_then(|l| l.agent.as_mut()) else { return };
        match r {
            Ok(v) => {
                if let Some(n) = v["agent"].as_str().filter(|n| !n.is_empty()) {
                    a.name = n.to_string();
                }
                a.call = if v["reach"] == false { Call::Away } else { Call::Called };
                a.sent_at = Some(Instant::now());
            }
            Err(_) => a.call = Call::Failed,
        }
    }

    /// The e-mail row's invites answered (`land_invite`).
    pub(crate) fn landing_invited(&mut self, r: Result<Value, String>) {
        self.nav.busy = false;
        let Some(l) = self.welcome_landing.as_mut() else { return };
        l.sending = false;
        let v = r.unwrap_or_else(|e| json!({"sent": [], "failed": [[l.emails.clone(), e]]}));
        let sent: Vec<String> = v["sent"].as_array().into_iter().flatten().filter_map(|e| e.as_str().map(String::from)).collect();
        let failed: Vec<String> = v["failed"].as_array().into_iter().flatten().filter_map(|f| f[0].as_str().map(String::from)).collect();
        l.result = Some(if failed.is_empty() {
            l.emails.clear();
            (true, if sent.len() == 1 { trf("Convite enviado para {who}.", &[("who", &sent[0])]) } else { trf("{n} convites enviados.", &[("n", &sent.len().to_string())]) })
        } else {
            l.emails = failed.join(", ");
            (false, trf("Não consegui convidar {emails}. Tente de novo.", &[("emails", &l.emails)]))
        });
    }

    /// The dialog over the room on screen, when the welcome landed there.
    pub(crate) fn landing_dialog(&mut self, ctx: &egui::Context, room: &crate::api::Room, p: &Palette) {
        if self.welcome_landing.is_none()
            && let Ok(demo) = std::env::var("DECO_LANDING")
            && !DEMO_DONE.swap(true, Ordering::Relaxed)
        {
            let mut l = Landing::new(room.room_id.clone(), room.title.clone(), "lançamento do Q1 com o time de marketing".into(), None);
            let first = demo.split(',').next().unwrap_or("");
            let call = match first {
                "calling" => Some(Call::Calling),
                "away" => Some(Call::Away),
                "failed" => Some(Call::Failed),
                "skipped" => None,
                _ => Some(Call::Called),
            };
            l.agent = call.map(|call| Agent { kind: "claude", name: "Claude".into(), call, sent_at: Some(Instant::now()) });
            if demo.split(',').any(|w| w == "email") {
                (l.mail_open, l.emails) = (true, "bia@example.test, caio@example.test".into());
            }
            self.room_start.seen.start_off.insert(room.room_id.clone());
            self.welcome_landing = Some(l);
        }
        let Some(mut l) = self.welcome_landing.take() else { return };
        if l.room != room.room_id {
            self.welcome_landing = Some(l);
            return;
        }
        let now = Instant::now();
        let newest_agent = room.messages.iter().filter(|m| m.by_agent).map(|m| m.id).max();
        let seen = *l.seen_agent.get_or_insert(newest_agent.unwrap_or(0));
        let answered = newest_agent.is_some_and(|id| id > seen);
        let st = stage(l.agent.as_ref(), answered, now);
        if matches!(st, Stage::Called) {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        let agent_name = l.agent.as_ref().map(|a| a.name.clone()).unwrap_or_default();
        let kind = l.agent.as_ref().map_or("claude", |a| a.kind);
        let copied = l.copied.is_some_and(|t| now.saturating_duration_since(t) < COPIED_FOR);
        if let Some(t) = l.copied.filter(|_| copied) {
            ctx.request_repaint_after(COPIED_FOR.saturating_sub(now.saturating_duration_since(t)));
        }
        let link = format!("{}/b/{}", crate::jobs::origin(), l.room);
        let (mut go, mut connect, mut copy, mut toggle, mut send) = (false, false, false, false, false);
        let sm = crate::ds::text::SM.size;
        let xs = crate::ds::text::XS.size;
        let regular = |size: f32| crate::ds::font(size, crate::ds::weight::REGULAR);
        let medium = |size: f32| crate::ds::font(size, crate::ds::weight::MEDIUM);
        let shown = crate::ds::dialog::Dialog::new("welcome_landing").close_label(tr("Fechar")).show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            // the room, made: its tile with a check (size-10 rounded-xl; the badge size-4.5 with a ring of the card)
            let (tile, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
            crate::avatar::paint_room(ui.ctx(), ui.painter(), tile, &l.title, 12.0, None);
            let badge = tile.right_bottom() - vec2(5.0, 5.0);
            ui.painter().circle_filled(badge, 11.0, p.card);
            ui.painter().circle_filled(badge, 9.0, p.success);
            icons::paint(ui.painter(), egui::Rect::from_center_size(badge, vec2(12.0, 12.0)), Icon::Check, 12.0, Color32::WHITE);
            ui.add_space(12.0);
            ui.label(RichText::new(tr("Sua sala está pronta")).font(medium(crate::ds::dialog::TITLE_SIZE)).color(p.foreground));
            ui.add_space(4.0);
            let mut job = LayoutJob::default();
            job.append(&l.title, 0.0, TextFormat::simple(medium(xs), p.foreground));
            if !l.idea.is_empty() {
                job.append(&format!(" · {}", l.idea), 0.0, TextFormat::simple(regular(xs), p.muted_fg));
            }
            job.wrap.max_width = ui.available_width();
            ui.label(job);
            ui.add_space(crate::ds::dialog::GAP);

            // what happens now: your agent, or @chat (surface-inset: muted, radius 10, p-3)
            Frame::new().fill(p.muted).corner_radius(crate::ds::radius::CONTROL).inner_margin(Margin::same(12)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing = vec2(10.0, 0.0);
                ui.horizontal_top(|ui| {
                    let (mark, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                    if st == Stage::Skipped {
                        crate::chat_channel::paint(ui.ctx(), ui.painter(), mark);
                    } else {
                        crate::agents::logo(ui.painter(), mark, kind, false, p);
                    }
                    let (top, note) = head(st);
                    let button = match st {
                        Stage::Away => Some(tr("Ligar aqui")),
                        _ => None,
                    };
                    let right = if button.is_some() { 96.0 } else { 0.0 };
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width() - right);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        let line = trf(top, &[("agent", &agent_name), ("room", &l.title)]);
                        let at = format!("@{agent_name}");
                        let mut job = LayoutJob::default();
                        let plain = TextFormat::simple(medium(sm), p.foreground);
                        match line.find(&at).filter(|_| st != Stage::Skipped && !agent_name.is_empty()) {
                            Some(i) => {
                                job.append(&line[..i], 0.0, plain.clone());
                                job.append(&at, 0.0, TextFormat::simple(medium(sm), crate::theme::agent_name(kind, p)));
                                job.append(&line[i + at.len()..], 0.0, plain);
                            }
                            None => job.append(&line, 0.0, plain),
                        }
                        job.wrap.max_width = ui.available_width();
                        ui.label(job);
                        ui.add(egui::Label::new(RichText::new(tr(note)).font(regular(xs)).color(p.muted_fg)).wrap());
                    });
                    if let Some(b) = button {
                        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                            connect |= ui.add(Button::new(b).variant(Variant::Outline).size(crate::ds::button::Size::Sm)).clicked();
                        });
                    }
                });
                let list = steps(st);
                if !list.is_empty() {
                    ui.add_space(10.0);
                }
                for (i, (text, step)) in list.iter().enumerate() {
                    if i > 0 {
                        ui.add_space(6.0);
                    }
                    ui.horizontal(|ui| {
                        ui.add_space(42.0);
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let (r, _) = ui.allocate_exact_size(vec2(14.0, 16.0), Sense::hover());
                        let c = r.center();
                        match step {
                            Step::Done => icons::paint(ui.painter(), egui::Rect::from_center_size(c, vec2(14.0, 14.0)), Icon::CircleCheck, 14.0, p.success),
                            Step::Now => {
                                let reduced = crate::ds::motion::reduce_motion();
                                let turn = crate::ds::spinner::angle(ui.input(|i| i.time), reduced);
                                crate::ds::spinner::paint(ui.painter(), c, 12.0, p.foreground, turn);
                                ui.ctx().request_repaint();
                            }
                            Step::Wait => {
                                ui.painter().circle_stroke(c, 6.25, egui::Stroke::new(1.5, p.input));
                            }
                        }
                        let color = if *step == Step::Now { p.foreground } else { p.muted_fg };
                        ui.label(RichText::new(trf(text, &[("agent", &agent_name)])).font(regular(xs)).color(color));
                    });
                }
                if st == Stage::Skipped {
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.add_space(42.0);
                        connect |= ui.add(Button::new(tr("Conectar o seu agent")).leading(Icon::Plus).variant(Variant::Outline).size(crate::ds::button::Size::Sm)).clicked();
                    });
                }
            });
            ui.add_space(crate::ds::dialog::GAP);

            // bring people in
            ui.label(RichText::new(tr("Chame quem trabalha nisso com você")).font(medium(sm)).color(p.foreground));
            ui.add_space(2.0);
            ui.add(egui::Label::new(RichText::new(tr("Quem entra vê a conversa, o doc e as threads da sala.")).font(regular(xs)).color(p.muted_fg)).wrap());
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let c = Button::new(if copied { tr("Copiado") } else { tr("Copiar link de convite") }).leading(if copied { Icon::Check } else { Icon::Link }).variant(Variant::Outline).min_width(196.0);
                let r = ui.add(c);
                self.hits.insert("landing_copy".into(), r.rect);
                copy = r.clicked();
                let m = ui.add(Button::new(tr("Convidar por e-mail")).leading(Icon::Mail).variant(Variant::Outline).selected(l.mail_open));
                self.hits.insert("landing_mail".into(), m.rect);
                toggle = m.clicked();
            });
            if l.mail_open {
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let field_w = ui.available_width() - 88.0;
                    let id = egui::Id::new("welcome_landing_emails");
                    let out = crate::ds::input::Input::new(&mut l.emails).id(id).hint(tr("nome@empresa.com, outro@…")).width(field_w).invalid(l.result.as_ref().is_some_and(|r| !r.0)).show(ui);
                    if out.response.changed() {
                        l.result = None;
                    }
                    if ui.memory(|m| m.data.get_temp::<bool>(id.with("focused")).is_none()) {
                        out.response.request_focus();
                        ui.memory_mut(|m| m.data.insert_temp(id.with("focused"), true));
                    }
                    send |= out.response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let b = ui.add_enabled(!l.sending && !l.emails.trim().is_empty(), Button::new(tr("Enviar")).variant(Variant::Outline).min_width(80.0));
                    self.hits.insert("landing_send".into(), b.rect);
                    send |= b.clicked();
                });
                if let Some((ok, text)) = &l.result {
                    ui.add_space(6.0);
                    ui.add(egui::Label::new(RichText::new(text).font(regular(xs)).color(if *ok { p.success } else { p.destructive })).wrap());
                }
            }

            crate::ds::dialog::footer(ui, |ui| {
                let b = ui.add(Button::new(tr("Ir para a sala")).trailing(Icon::ArrowRight));
                self.hits.insert("landing_go".into(), b.rect);
                go = b.clicked();
            })
        });
        if copy {
            ctx.copy_text(link);
            l.copied = Some(now);
        }
        if toggle {
            l.mail_open = !l.mail_open;
            l.result = None;
            ctx.memory_mut(|m| m.data.remove::<bool>(egui::Id::new("welcome_landing_emails").with("focused")));
        }
        if send && !l.sending {
            let list = split_emails(&l.emails);
            let members: Vec<String> = room.members.iter().filter_map(|m| m.split_whitespace().next()).map(str::to_lowercase).collect();
            let bad: Vec<String> = list.iter().filter(|e| !is_email(e) || members.contains(e)).cloned().collect();
            if !bad.is_empty() {
                l.result = Some((false, trf("Confira estes e-mails: {emails}", &[("emails", &bad.join(", "))])));
            } else if !list.is_empty() {
                l.sending = true;
                l.result = None;
                let rid = l.room.clone();
                let started = self.person_write("land_invite", list.join(","), move |pe| {
                    let (mut sent, mut failed) = (vec![], vec![]);
                    for e in list {
                        match pe.api_post(&format!("/api/books/{rid}/members"), json!({"email": e})) {
                            Ok(_) => sent.push(e),
                            Err(err) => failed.push(json!([e, err.to_string()])),
                        }
                    }
                    Ok(json!({"sent": sent, "failed": failed}))
                });
                if !started {
                    l.sending = false; // a probe that doesn't write swallowed it
                }
            }
        }
        if connect {
            self.picker.open = true;
        }
        if !(go || connect || shown.close) {
            self.welcome_landing = Some(l);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(call: Call, ago: u64) -> Agent {
        Agent { kind: "claude", name: "Claude".into(), call, sent_at: Instant::now().checked_sub(Duration::from_secs(ago)) }
    }

    #[test]
    fn the_card_follows_the_call() {
        let now = Instant::now();
        assert_eq!(stage(None, false, now), Stage::Skipped);
        assert_eq!(stage(Some(&agent(Call::Calling, 0)), false, now), Stage::Calling);
        assert_eq!(stage(Some(&agent(Call::Called, 1)), false, now), Stage::Called);
        assert_eq!(stage(Some(&agent(Call::Called, 30)), false, now), Stage::Reading, "no answer after 20 s");
        assert_eq!(stage(Some(&agent(Call::Called, 30)), true, now), Stage::Answered);
        assert_eq!(stage(Some(&agent(Call::Away, 1)), true, now), Stage::Away);
        assert_eq!(stage(Some(&agent(Call::Failed, 1)), false, now), Stage::Failed);
    }

    #[test]
    fn the_email_row_reads_a_list() {
        assert_eq!(split_emails("Bia@x.com, caio@y.com;bia@x.com  <dan@z.io>"), vec!["bia@x.com", "caio@y.com", "dan@z.io"]);
        assert!(is_email("bia@example.test"));
        assert!(!is_email("bia@"));
        assert!(!is_email("bia"));
        assert!(!is_email("bia@x"));
    }

    #[test]
    fn every_line_has_its_english() {
        for s in [Stage::Calling, Stage::Called, Stage::Reading, Stage::Answered, Stage::Away, Stage::Failed, Stage::Skipped] {
            let (a, b) = head(s);
            for t in [a, b].into_iter().chain(steps(s).iter().map(|x| x.0)) {
                assert_ne!(crate::i18n::tr_in(true, t), t, "{t}");
            }
        }
    }
}
