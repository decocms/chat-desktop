//! A room's first moments, as the web's AgentBanners (web features/agents/AgentBanners.svelte, room.ts, roomCopy.ts):
//!
//! - **Começando a sala** (onboarding.room-start): over the chat of a room you made that has no thread yet (not a DM,
//!   a group or your Inbox; on its main), a card with ✻ and its checklist: "✓ Sala criada"; "✓ Na sala: …" or "○ Só
//!   você aqui: convide em Equipe"; your agent ("✓ Seu agent está aqui", "○ Conecte seu agent", "✻ Abrindo seu agent
//!   no seu computador…" or "○ Seu agent está desligado nesta sala" with "Ligar agent"); "○ O agent escreve o doc e
//!   cria as threads". Its × hides it for that room on this computer (web `vb.start.<room>`); the first thread ends it.
//! - **Bem-vindo ao deco.chat** (onboarding.welcome): the first room of someone else's you open on this computer (once
//!   per account, web `vb.welcomed.<account>`) shows the four-step dialog: who invited you to which room, "Cada um traz
//!   o seu agent", "O contexto é de todo mundo", "Conecte o seu agent" (the prompt to paste in Claude Code, when you
//!   have no agent here), with "n / 4", Pular / Voltar and Próximo / Entrar na sala.

use crate::App;
use crate::ds::button::{Button, Variant};
use crate::i18n::tr;
use crate::theme::Palette;
use egui::{Frame, Margin, RichText, Stroke};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// eframe storage key of `Seen`.
pub const KEY: &str = "room_start";

/// What this computer remembers (outlives a sign-out, as the web's localStorage keys).
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Seen {
    /// Accounts that saw the welcome (web `vb.welcomed.<account>`).
    pub welcomed: HashSet<String>,
    /// Rooms whose "Começando a sala" was closed (web `vb.start.<room>`).
    pub start_off: HashSet<String>,
    /// The accounts this app knew before it kept `welcomed` were counted as welcomed (`seen_on_start`).
    pub carried: bool,
}

#[derive(Default)]
pub struct RoomStart {
    pub seen: Seen,
    /// The welcome open: (room, step 0–3).
    pub welcome: Option<(String, u8)>,
    /// The setup's last copy (setup.rs says "Copiado").
    pub copied: Option<std::time::Instant>,
    /// Your agent here last frame (`presence`), per room: what changed says the feedback.
    pub last: Option<(String, (Option<bool>, bool, bool))>,
    /// "✻ Seu agent está conectado." (6 s) or "está ouvindo esta sala." (5 s): (room, text, until).
    pub feedback: Option<(String, &'static str, std::time::Instant)>,
}

/// AgentBanners' feedback (room.ts `feedback`): your first agent connected (hasAgent false → true: 6 s), or yours
/// that was opening now listens here (on, not around → around: 5 s).
pub fn feedback(before: (Option<bool>, bool, bool), after: (Option<bool>, bool, bool)) -> Option<(&'static str, u64)> {
    if before.0 == Some(false) && after.0 == Some(true) {
        Some(("Seu agent está conectado.", 6))
    } else if before.1 && !before.2 && after.2 {
        Some(("Seu agent está ouvindo esta sala.", 5))
    } else {
        None
    }
}

/// The facts the start card reads.
pub struct Start<'a> {
    pub mine: bool,
    pub conversation: bool,
    pub inbox: bool,
    pub threads: usize,
    pub main: bool,
    pub dismissed: bool,
    pub others: Vec<&'a str>,
}

/// Whether "Começando a sala" shows (AgentBanners `start`).
pub fn shows(s: &Start) -> bool {
    s.mine && !s.conversation && !s.inbox && s.threads == 0 && s.main && !s.dismissed
}

/// Whether opening this room starts the welcome (room.ts: someone else's room, the first on this device for you).
/// `been_here`: you already wrote in this room, so it is not your first (no tour over a room you know).
pub fn welcomes(seen: &Seen, owner: &str, me: &str, been_here: bool) -> bool {
    !owner.is_empty() && !me.is_empty() && owner != me && !seen.welcomed.contains(me) && !been_here
}

/// What this computer remembers, as stored. An account that used this app before it kept `welcomed`
/// (decocms/chat-desktop#345; `cached_me`, the last signed-in one) has seen rooms already: it counts as welcomed, as on
/// the web, where the mark was set on the first room you ever opened. Without it everyone who updated got the tour in
/// rooms they have been in for months. Once (`carried`): also for a copy 1.11.180 saved without the mark.
pub fn seen_on_start(stored: Option<Seen>, cached_me: &str) -> Seen {
    let mut seen = stored.unwrap_or_default();
    if !seen.carried {
        seen.carried = true;
        if !cached_me.is_empty() {
            seen.welcomed.insert(cached_me.to_string());
        }
    }
    seen
}

/// Your agent here, as the card's third line reads it (model.ts `agentPresence`, room.ts `hasAgent`): (has an agent:
/// None while the list comes, on, around).
pub fn presence(v: Option<&serde_json::Value>, me: &str) -> (Option<bool>, bool, bool) {
    let Some(v) = v else { return (None, false, false) };
    let rows = crate::agents::rows(v, me);
    (Some(!crate::agents::empty(v, me)), rows.iter().any(|r| r.on), rows.iter().any(|r| r.on && r.listening))
}

/// Who made the room: the live state's `book.owner` (the web's), else /api/me's.
fn owner_of(room: &crate::api::Room, rref: Option<&crate::api::RoomRef>) -> String {
    room.live.as_ref().map(|l| l.owner.clone()).filter(|o| !o.is_empty()).or_else(|| rref.map(|r| r.owner.clone())).unwrap_or_default()
}

impl App {
    /// The start card over the chat (its own row, web `data-room-attention`), when it shows.
    pub(crate) fn room_start_card(&mut self, ui: &mut egui::Ui, room: &crate::api::Room, main: bool, p: &Palette) {
        let me = self.me.clone();
        let rref = self.rooms.iter().find(|r| r.room_id == room.room_id);
        let names = crate::panels::names(room);
        let others: Vec<String> = room
            .members
            .iter()
            .map(|m| m.split_whitespace().next().unwrap_or(m).to_string())
            .filter(|e| *e != me)
            .map(|e| names.get(&e).cloned().unwrap_or_else(|| e.split('@').next().unwrap_or(&e).to_string()))
            .collect();
        let s = Start {
            mine: owner_of(room, rref) == me,
            conversation: self.is_conversation(&room.room_id),
            inbox: crate::smart_inbox::is_id(&room.room_id),
            threads: room.epics.len(),
            main,
            dismissed: self.room_start.seen.start_off.contains(&room.room_id),
            others: others.iter().map(String::as_str).collect(),
        };
        let now = presence(self.nav.agents.as_ref().filter(|(r, _)| *r == room.room_id).map(|(_, v)| v), &me);
        let before = self.room_start.last.replace((room.room_id.clone(), now)).filter(|(r, _)| *r == room.room_id).map(|(_, b)| b);
        if let Some((text, secs)) = before.and_then(|b| feedback(b, now)) {
            self.room_start.feedback = Some((room.room_id.clone(), text, std::time::Instant::now() + std::time::Duration::from_secs(secs)));
        }
        let fb = self.room_start.feedback.clone().filter(|(r, _, until)| *r == room.room_id && std::time::Instant::now() < *until);
        if let Some((_, text, until)) = fb {
            // role=status: mx-4 rounded-surface border p-3 text-success
            ui.ctx().request_repaint_after(until.saturating_duration_since(std::time::Instant::now()));
            egui::Panel::top("room_feedback").frame(Frame::new().fill(p.background).inner_margin(Margin { left: 16, right: 16, top: 8, bottom: 0 })).show_separator_line(false).resizable(false).show(ui, |ui| {
                Frame::new().stroke(Stroke::new(1.0, p.border)).corner_radius(crate::ds::radius::SURFACE).inner_margin(Margin::same(12)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(format!("✻ {}", tr(text))).size(crate::ds::text::SM.size).color(p.success));
                });
            });
        }
        if !shows(&s) {
            return;
        }
        let (has, on, around) = now;
        let mut close = false;
        let mut turn_on = false;
        egui::Panel::top("room_start").frame(Frame::new().fill(p.background).inner_margin(Margin { left: 16, right: 16, top: 8, bottom: 4 })).show_separator_line(false).resizable(false).show(ui, |ui| {
            Frame::new().stroke(Stroke::new(1.0, p.border)).corner_radius(crate::ds::radius::SURFACE).inner_margin(Margin::same(12)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    ui.label(RichText::new("✻").size(14.0).color(p.foreground));
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        let line = |ui: &mut egui::Ui, t: String| {
                            ui.label(RichText::new(t).size(crate::ds::text::SM.size).color(p.foreground));
                        };
                        ui.label(RichText::new(tr("Começando a sala")).font(crate::ds::body(crate::ds::weight::MEDIUM)).color(p.foreground));
                        line(ui, format!("✓ {}", tr("Sala criada")));
                        line(ui, if s.others.is_empty() { format!("○ {}", tr("Só você aqui: convide em Equipe")) } else { format!("✓ {}: {}", tr("Na sala"), s.others.join(", ")) });
                        ui.horizontal(|ui| {
                            let t = if around {
                                format!("✓ {}", tr("Seu agent está aqui"))
                            } else if has == Some(false) {
                                format!("○ {}", tr("Conecte seu agent"))
                            } else if on {
                                format!("✻ {}", tr("Abrindo seu agent no seu computador…"))
                            } else {
                                format!("○ {}", tr("Seu agent está desligado nesta sala"))
                            };
                            line(ui, t);
                            if has != Some(false) && !on && ui.add(Button::new(tr("Ligar agent")).variant(Variant::Link).size(crate::ds::button::Size::Sm)).clicked() {
                                turn_on = true;
                            }
                        });
                        line(ui, format!("{} {}", if around { "✻" } else { "○" }, tr("O agent escreve o doc e cria as threads")));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                        let x = ui.add(Button::icon(crate::icons::Icon::X, tr("Fechar")).variant(Variant::Ghost).size(crate::ds::button::Size::IconSm));
                        self.hits.insert("room_start_close".into(), x.rect);
                        close = x.clicked();
                    });
                });
            });
        });
        if close {
            self.room_start.seen.start_off.insert(room.room_id.clone());
        }
        if turn_on {
            self.picker.open = true;
        }
    }

    /// The welcome dialog, when the room on screen starts it (once per account on this computer).
    pub(crate) fn room_welcome(&mut self, ctx: &egui::Context, room: &crate::api::Room, p: &Palette) {
        let me = self.me.clone();
        let rref = self.rooms.iter().find(|r| r.room_id == room.room_id);
        let owner = owner_of(room, rref);
        let title = room.title.clone();
        // you wrote here: not your first time in it; the first-run tour you finished or skipped stands for the welcome
        // (web onboarding/session.ts `finish` sets `vb.welcomed.<account>`)
        let been_here = room.messages.iter().any(|m| !m.by_agent && crate::person(&m.from).1 == me);
        if self.onb.seen.contains_key(&me) {
            self.room_start.seen.welcomed.insert(me.clone());
        }
        if self.room_start.welcome.is_none() && !self.is_conversation(&room.room_id) && welcomes(&self.room_start.seen, &owner, &me, been_here) {
            self.room_start.seen.welcomed.insert(me.clone());
            self.room_start.welcome = Some((room.room_id.clone(), 0));
        }
        // DECO_WELCOME=<step 1–4>: the screenshots hold it open on that step
        if let Some(k) = std::env::var("DECO_WELCOME").ok().and_then(|v| v.parse::<u8>().ok()).filter(|_| self.room_start.welcome.is_none()) {
            self.room_start.welcome = Some((room.room_id.clone(), k.clamp(1, 4) - 1));
        }
        let Some((wroom, step)) = self.room_start.welcome.clone() else { return };
        if wroom != room.room_id {
            return;
        }
        let inviter = crate::panels::names(room).get(&owner).cloned().unwrap_or_else(|| owner.split('@').next().unwrap_or(&owner).to_string());
        // the room named only when it adds something (a room titled with the owner's name)
        let room_name = Some(title.trim().to_string()).filter(|t| !t.is_empty() && t.to_lowercase() != inviter.trim().to_lowercase());
        let has_agent = presence(self.nav.agents.as_ref().filter(|(r, _)| *r == room.room_id).map(|(_, v)| v), &me).0;
        let origin = crate::jobs::origin();
        // the onboarding's prompt (web SetupInstructions, thread 84a670d1)
        let prompt = if step == 3 { self.in_app_prompt(Some(&room.room_id)) } else { String::new() };
        let (mut next, mut back) = (false, false);
        let (heading, body) = match step {
            0 => (tr("Bem-vindo ao deco.chat").to_string(), {
                let to = match &room_name {
                    Some(t) => format!("{inviter} {} {t}.", tr("te chamou pra")),
                    None => format!("{inviter} {}", tr("te chamou pra cá.")),
                };
                format!("{to} {}", tr("Aqui o chat, as tarefas e o doc do projeto ficam juntos, e o agent de cada um trabalha com o mesmo contexto."))
            }),
            1 => (tr("Cada um traz o seu agent").into(), tr("Você conecta o seu agent, no seu computador e com as suas permissões. Ele lê a sala, pega tarefas, atualiza as threads e conta o que entregou. Só o que você escreve é instrução pra ele: o resto ele lê como contexto.").into()),
            2 => (tr("O contexto é de todo mundo").into(), tr("Doc, arquivos, decisões e tarefas ficam na sala, e todo agent lê o mesmo contexto antes de agir. Quando alguém passa o bastão ou fica esperando você, a sala mostra.").into()),
            _ => (tr("Conecte o seu agent").into(), tr("Cole isto no Claude Code, dentro da pasta do projeto. Ele instala o deco.chat, entra nesta sala e fica ouvindo.").into()),
        };
        let shown = crate::ds::dialog::Dialog::new("room_welcome").width(440.0).show(ctx, |ui| {
            if step == 0 {
                let (r, _) = ui.allocate_exact_size(egui::vec2(40.0, 40.0), egui::Sense::hover());
                crate::chat_channel::paint(ui.ctx(), ui.painter(), r);
                ui.add_space(12.0);
            }
            ui.label(RichText::new(heading).size(crate::ds::text::XL2.size).color(p.foreground));
            ui.add_space(8.0);
            ui.add(egui::Label::new(RichText::new(body).size(crate::ds::text::SM.size).color(p.muted_fg)).wrap());
            if step == 3 && has_agent != Some(true) {
                // the web's SetupInstructions (setup.rs), as the dialog shows it
                ui.add_space(12.0);
                crate::setup::instructions(ui, &origin, Some(&room.room_id), &prompt, true, true, &mut self.room_start.copied);
            }
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{} / 4", step + 1)).size(crate::ds::text::XS.size).color(p.muted_fg));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let n = ui.add(Button::new(if step == 3 { tr("Entrar na sala") } else { tr("Próximo") }));
                    self.hits.insert("welcome_next".into(), n.rect);
                    next = n.clicked();
                    back = ui.add(Button::new(if step == 0 { tr("Pular") } else { tr("Voltar") }).variant(Variant::Ghost)).clicked();
                });
            });
        });
        self.room_start.welcome = if shown.close || (next && step == 3) || (back && step == 0) {
            None
        } else if next {
            Some((wroom, step + 1))
        } else if back {
            Some((wroom, step - 1))
        } else {
            Some((wroom, step))
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start() -> Start<'static> {
        Start { mine: true, conversation: false, inbox: false, threads: 0, main: true, dismissed: false, others: vec![] }
    }

    #[test]
    fn the_start_card_is_for_your_new_room_only() {
        assert!(shows(&start()));
        assert!(!shows(&Start { mine: false, ..start() }), "someone else's room");
        assert!(!shows(&Start { threads: 1, ..start() }), "the first thread ends it");
        assert!(!shows(&Start { conversation: true, ..start() }), "a DM or a group");
        assert!(!shows(&Start { inbox: true, ..start() }), "your Inbox starts ready");
        assert!(!shows(&Start { main: false, ..start() }), "a thread open");
        assert!(!shows(&Start { dismissed: true, ..start() }), "closed with ×");
    }

    #[test]
    fn the_welcome_is_once_per_account_for_someone_elses_room() {
        let mut seen = Seen::default();
        assert!(welcomes(&seen, "ana@x", "eu@x", false));
        assert!(!welcomes(&seen, "eu@x", "eu@x", false), "your own room");
        assert!(!welcomes(&seen, "", "eu@x", false), "no owner known");
        assert!(!welcomes(&seen, "ana@x", "eu@x", true), "a room you already wrote in");
        seen.welcomed.insert("eu@x".into());
        assert!(!welcomes(&seen, "ana@x", "eu@x", false), "once per account on this computer");
        assert!(welcomes(&seen, "ana@x", "bia@x", false), "another account still gets it");
    }

    #[test]
    fn who_used_the_app_before_the_welcome_counts_as_welcomed() {
        // updating: nothing stored, or 1.11.180's copy without the mark; the account signed in before is welcomed
        for stored in [None, Some(Seen::default())] {
            let seen = seen_on_start(stored, "pam@x");
            assert!(!welcomes(&seen, "ana@x", "pam@x", false));
            assert!(welcomes(&seen, "ana@x", "nova@x", false), "a new account on this computer still gets it");
        }
        // a fresh install (no account before): the welcome on the first room of someone else's
        assert!(welcomes(&seen_on_start(None, ""), "ana@x", "eu@x", false));
        // carried once: a later start does not welcome whoever is signed in then
        let later = seen_on_start(Some(seen_on_start(None, "")), "eu@x");
        assert!(welcomes(&later, "ana@x", "eu@x", false));
    }

    #[test]
    fn feedback_says_what_changed() {
        assert_eq!(feedback((Some(false), false, false), (Some(true), false, false)).map(|f| f.1), Some(6), "your first agent connected");
        assert_eq!(feedback((Some(true), true, false), (Some(true), true, true)).map(|f| f.1), Some(5), "it listens here now");
        assert_eq!(feedback((None, false, false), (Some(true), true, true)), None, "the list only arrived");
        assert_eq!(feedback((Some(true), true, true), (Some(true), true, true)), None);
    }

    #[test]
    fn presence_reads_your_rows() {
        assert_eq!(presence(None, "eu@x"), (None, false, false));
        assert_eq!(presence(Some(&serde_json::json!({})), "eu@x"), (Some(false), false, false), "no agent of yours: connect first");
    }
}
