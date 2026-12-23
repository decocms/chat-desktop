//! "Fila e status" at the foot of "Adicionar agent" (web features/agents/AgentQueue.svelte, model.ts `agentQueue`):
//! closed, and only when the room has something to show. Inside (a DS Collapsible): what you asked here in the last
//! 48 h that no agent of yours closed (fazendo, na fila, espera você no terminal), 4 at first and "Mostrar mais";
//! a click opens its message, × takes it out of the queue (`ack.dismiss`, optimistic); then your "Aprovar sempre" rules.

use crate::App;
use crate::api::{Message, Room};
use crate::ds::button::{Button, Size, Variant};
use crate::ds::{self, collapsible};
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::theme::Palette;
use egui::{Sense, pos2, vec2};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Queued,
    Doing,
    Blocked,
}

impl Phase {
    pub fn label(self) -> &'static str {
        match self {
            Phase::Blocked => "espera você no terminal",
            Phase::Doing => "fazendo",
            Phase::Queued => "na fila",
        }
    }
}

/// A permission question of an agent (web chat/privacy.ts permissionAsk): ⏸, Aprovar / Negar.
fn permission_ask(m: &Message) -> bool {
    m.by_agent && m.text.starts_with('⏸') && m.choices.as_ref().is_some_and(|c| c.to_string().contains(r#""options":["Aprovar","Negar"]"#))
}

/// agentQueue: your messages here (not an agent's, not a system line, not an answer to a question, with text, from the
/// last 48 h, not a reply to a permission ask) that no ack of yours closed (done, idle, dismissed); blocked, doing or
/// queued by your acks.
pub fn queue<'a>(room: &'a Room, me: &str, now: i64) -> Vec<(&'a Message, Phase)> {
    let live = room.live.as_ref();
    let origins: &[Message] = live.map_or(&[], |l| l.origins.as_slice());
    let mut mine: HashMap<i64, HashSet<&str>> = HashMap::new();
    for a in live.map_or(&[][..], |l| l.acks.as_slice()) {
        if a.email == me {
            mine.entry(a.msg_id).or_default().insert(a.status.as_str());
        }
    }
    let by_id: HashMap<i64, &Message> = room.messages.iter().chain(origins).map(|m| (m.id, m)).collect();
    let mut seen = HashSet::new();
    room.messages
        .iter()
        .chain(origins)
        .filter(|m| seen.insert(m.id))
        .filter(|m| {
            !m.by_agent
                && crate::person(&m.from).1 == me
                && m.tag.is_none()
                && !m.answers_ask
                && !m.text.is_empty()
                && crate::live_ui::ts(m) > now - 48 * 3_600_000
                && !m.reply_to.and_then(|r| by_id.get(&r)).is_some_and(|p| permission_ask(p))
        })
        .filter_map(|m| {
            let s = mine.get(&m.id);
            let has = |k: &str| s.is_some_and(|s| s.contains(k));
            if has("done") || has("idle") || has("dismissed") {
                None
            } else {
                Some((m, if has("blocked") { Phase::Blocked } else if has("doing") { Phase::Doing } else { Phase::Queued }))
            }
        })
        .collect()
}

impl App {
    /// The section, under the three ways of "Adicionar agent".
    pub(crate) fn agent_queue(&mut self, ui: &mut egui::Ui, width: f32, p: &Palette) {
        let Some(room) = self.room.clone() else { return };
        let me = self.me_email();
        let dismissed = self.queue_dismissed.clone();
        let items: Vec<(Message, Phase)> = queue(&room, &me, crate::live_ui::now_ms()).into_iter().filter(|(m, _)| !dismissed.contains(&m.id)).map(|(m, ph)| (m.clone(), ph)).collect();
        let rules = room.live.as_ref().and_then(|l| l.approve_rules.as_ref()).is_some_and(|r| !r.is_empty());
        if items.is_empty() && !rules {
            return;
        }
        let c = ds::colors(ui.ctx());
        let id = egui::Id::new(("agent_queue", &room.room_id));
        // border-t, the trigger: h-9, ▸ turning, "Fila e status", "N na fila"
        let top = ui.cursor().min.y;
        ui.painter().hline(ui.cursor().min.x..=ui.cursor().min.x + width, top, egui::Stroke::new(1.0, c.border));
        ui.add_space(4.0);
        let (row, resp) = ui.allocate_exact_size(vec2(width, 36.0), Sense::click());
        self.hits.insert("agent_queue_toggle".into(), row);
        let open = collapsible::is_open(ui, id);
        let ink = if resp.hovered() { c.foreground } else { c.muted_foreground };
        icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(row.left() + 12.0, row.center().y), vec2(16.0, 16.0)), if open { Icon::ChevronDown } else { Icon::ChevronRight }, 16.0, ink);
        ui.painter().text(pos2(row.left() + 28.0, row.center().y), egui::Align2::LEFT_CENTER, tr("Fila e status"), ds::body(ds::weight::REGULAR), ink);
        if !items.is_empty() {
            let n = crate::i18n::trf("{n} na fila", &[("n", &items.len().to_string())]);
            ui.painter().text(pos2(row.right() - 4.0, row.center().y), egui::Align2::RIGHT_CENTER, n, ds::font(crate::ds::text::XS.size, ds::weight::REGULAR), ink);
        }
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            collapsible::toggle(ui, id);
        }
        let mut go: Option<(i64, String)> = None;
        let mut out: Option<i64> = None;
        let shown_n = ui.data(|d| d.get_temp::<usize>(id.with("shown"))).unwrap_or(4);
        let mut next_n = shown_n;
        let titles: HashMap<String, String> = room.epics.iter().map(|e| (e.id.clone(), e.title.clone())).collect();
        collapsible::content(ui, id, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.add_space(4.0);
            ui.label(egui::RichText::new(tr("Fila do seu agent")).font(ds::font(crate::ds::text::XS.size, ds::weight::MEDIUM)).color(c.muted_foreground));
            if items.is_empty() {
                ui.label(egui::RichText::new(tr("Nada na fila.")).size(crate::ds::text::XS.size).color(c.muted_foreground));
            }
            for (m, phase) in items.iter().take(shown_n) {
                let (r, row) = ui.allocate_exact_size(vec2(width, 32.0), Sense::click());
                let x = egui::Rect::from_center_size(pos2(r.right() - 14.0, r.center().y), vec2(28.0, 28.0));
                let xr = ui.interact(x, id.with(("out", m.id)), Sense::click());
                if row.hovered() && !xr.hovered() {
                    ui.painter().rect_filled(egui::Rect::from_min_max(r.min, pos2(x.left() - 4.0, r.max.y)), ds::radius::MD, c.accent);
                }
                let tail = ui.painter().layout_no_wrap(tr(phase.label()).into(), ds::font(crate::ds::text::XS.size, ds::weight::REGULAR), c.muted_foreground);
                let text: String = m.text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(120).collect();
                let mut job = egui::text::LayoutJob::simple_singleline(text, ds::body(ds::weight::REGULAR), c.foreground);
                job.wrap = egui::text::TextWrapping::truncate_at_width((x.left() - 12.0 - 8.0 - tail.size().x - r.left() - 8.0).max(20.0));
                let g = ui.painter().layout_job(job);
                ui.painter().galley(pos2(r.left() + 8.0, r.center().y - g.size().y / 2.0), g, c.foreground);
                ui.painter().galley(pos2(x.left() - 12.0 - tail.size().x, r.center().y - tail.size().y / 2.0), tail, c.muted_foreground);
                if xr.hovered() {
                    ui.painter().rect_filled(x, ds::radius::MD, c.accent);
                }
                icons::paint(ui.painter(), x, Icon::X, 16.0, c.muted_foreground);
                let thread = m.epic_id.clone().unwrap_or_else(|| "main".into());
                let where_ = titles.get(&thread).cloned().unwrap_or_else(|| tr("sala principal").into());
                if crate::ds::tooltip::DsTooltip::ds_tooltip(xr.on_hover_cursor(egui::CursorIcon::PointingHand), tr("Tirar da fila (já resolvido)")).clicked() {
                    out = Some(m.id);
                } else if crate::ds::tooltip::DsTooltip::ds_tooltip(row.on_hover_cursor(egui::CursorIcon::PointingHand), where_).clicked() {
                    go = Some((m.id, thread));
                }
            }
            if items.len() > shown_n && ui.add(Button::new(format!("{} ({})", tr("Mostrar mais"), items.len() - shown_n)).variant(Variant::Ghost).size(Size::Sm)).clicked() {
                next_n = shown_n + 20;
            }
            if shown_n > 4 && ui.add(Button::new(tr("Mostrar menos")).variant(Variant::Ghost).size(Size::Sm)).clicked() {
                next_n = 4;
            }
            ui.add_space(8.0);
            // your "Aprovar sempre" rules (askbar.rs, as Equipe shows them)
            self.approve_rules(ui, p);
            ui.add_space(8.0);
        });
        ui.data_mut(|d| d.insert_temp(id.with("shown"), next_n));
        if let Some(mid) = out {
            // optimistic: the row leaves at once; the room's ack confirms it
            self.queue_dismissed.insert(mid);
            self.act("ack.dismiss", serde_json::json!({"id": mid}), None);
        }
        if let Some((mid, thread)) = go {
            self.picker.wizard = None;
            self.jump_to(mid, Some(thread));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(id: i64, from: &str, text: &str, at: i64) -> Message {
        Message { id, from: from.into(), text: text.into(), at: chrono::DateTime::from_timestamp_millis(at).unwrap().to_rfc3339(), ..Default::default() }
    }

    #[test]
    fn the_queue_is_what_you_asked_and_no_agent_of_yours_closed() {
        let now = 100 * 3_600_000;
        let ack = |msg_id, status: &str| crate::live::Ack { msg_id, email: "ana@x".into(), status: status.into(), ..Default::default() };
        let mut room = Room { room_id: "r".into(), ..Default::default() };
        room.messages = vec![
            msg(1, "Ana <ana@x>", "faz o deploy", now - 1000),
            msg(2, "Ana <ana@x>", "corrige o login", now - 1000),
            msg(3, "Ana <ana@x>", "revisa o PR", now - 1000),
            msg(4, "Ana <ana@x>", "antiga", now - 49 * 3_600_000),
            msg(5, "Bia <bia@x>", "de outra pessoa", now - 1000),
            Message { tag: Some("presence".into()), ..msg(6, "Ana <ana@x>", "entrou", now - 1000) },
            Message { answers_ask: true, ..msg(7, "Ana <ana@x>", "Aprovar", now - 1000) },
        ];
        room.live = Some(crate::live::Extra { acks: vec![ack(1, "doing"), ack(2, "done"), ack(3, "blocked")], ..Default::default() });
        let q: Vec<(i64, Phase)> = queue(&room, "ana@x", now).into_iter().map(|(m, p)| (m.id, p)).collect();
        assert_eq!(q, vec![(1, Phase::Doing), (3, Phase::Blocked)]);
        room.live = None;
        assert_eq!(queue(&room, "ana@x", now).len(), 3, "no acks: all three wait in the queue");
    }

    #[test]
    fn phases_read_like_the_web() {
        assert_eq!(Phase::Blocked.label(), "espera você no terminal");
        assert_eq!(Phase::Doing.label(), "fazendo");
        assert_eq!(Phase::Queued.label(), "na fila");
    }
}
