//! A room archived for everyone (web shared/roomArchive.ts, room-shell/RoomScene.svelte; chat-ux navigation.leave-archive):
//! read-only. On top, the "Sala arquivada" banner with who archived it and when, and Restaurar (any member); in the
//! composer's place, "Sala arquivada: só leitura." with "Restaurar para escrever". The room's meta carries it (the
//! state's `book.archived`, the `meta` event: live.rs `Extra::archived`). Restaurar is `POST /api/books/<id>/archive
//! {archived: false, scope: "room"}`; the room's `meta` event then takes the banner and the composer's notice away.

use crate::App;
use crate::ds::button::{Button, Variant};
use crate::i18n::{self, tr, trf};
use crate::icons::{self, Icon};
use crate::theme::Palette;
use egui::{Frame, Margin, Stroke, vec2};

/// The banner's "when" (web `toLocaleDateString(…, {day: "numeric", month: "short"})`): "21 de dez." or "Dec 21".
pub fn when(at_ms: i64, en: bool) -> String {
    use chrono::{Datelike, TimeZone};
    let Some(d) = chrono::Local.timestamp_millis_opt(at_ms).single() else { return String::new() };
    let m = d.month0() as usize;
    if en {
        const EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        format!("{} {}", EN[m], d.day())
    } else {
        const PT: [&str; 12] = ["jan.", "fev.", "mar.", "abr.", "mai.", "jun.", "jul.", "ago.", "set.", "out.", "nov.", "dez."];
        format!("{} de {}", d.day(), PT[m])
    }
}

/// Who archived it, as the banner says it (web RoomScene `archivedBy`): "Você", else the first name, else the email's
/// name.
pub fn who(by: &str, me: &str, name: Option<&str>, en: bool) -> String {
    if !me.is_empty() && by == me {
        return i18n::tr_in(en, "Você").to_string();
    }
    name.and_then(|n| n.split_whitespace().next()).filter(|n| !n.is_empty()).map(str::to_string).unwrap_or_else(|| by.split('@').next().unwrap_or_default().to_string())
}

impl App {
    /// The open room's archive for everyone: when, and who did it. None: not archived (or not read live yet).
    pub(crate) fn room_archived(&self) -> Option<(i64, String)> {
        self.room.as_ref().filter(|r| Some(r.room_id.as_str()) == self.room_id.as_deref()).and_then(|r| r.live.as_ref()).and_then(|l| l.archived.clone())
    }

    /// Restaurar: the room back for everyone.
    fn restore_room(&mut self) {
        let Some(id) = self.room_id.clone() else { return };
        if self.room_menu.restoring {
            return;
        }
        if self.person_write("room_restore", id.clone(), move |pe| pe.api_post(&format!("/api/books/{id}/archive"), crate::room_menu::archive_body(false, true))) {
            (self.room_menu.restoring, self.room_menu.restore_issue) = (true, None);
        }
    }

    /// "Sala arquivada" on top of the chat (`mx-4 mt-3 rounded-lg border bg-muted px-4 py-3`).
    pub(crate) fn archived_banner(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let Some((at, by)) = self.room_archived() else { return };
        let en = i18n::english();
        let me = self.me_email();
        let name = self.room.as_ref().and_then(|r| r.live.as_ref()).and_then(|l| l.names.get(&by).cloned());
        let line = trf("{who} arquivou em {when}. Fora da busca geral e do Inbox; agents e lembretes pausados.", &[("who", &who(&by, &me, name.as_deref(), en)), ("when", &when(at, en))]);
        let mut restore = false;
        let outer = Frame::new().fill(p.background).inner_margin(Margin { left: 16, right: 16, top: 12, bottom: 0 });
        egui::Panel::top("room_archived").frame(outer).show_separator_line(false).resizable(false).show(ui, |ui| {
            let r = Frame::new().fill(p.muted).stroke(Stroke::new(1.0, p.border)).corner_radius(crate::ds::radius::LG).inner_margin(Margin::symmetric(16, 12)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    let (icon, _) = ui.allocate_exact_size(vec2(16.0, 16.0), egui::Sense::hover());
                    icons::paint(ui.painter(), icon, Icon::Archive, 16.0, p.muted_fg);
                    let button = Button::new(tr("Restaurar")).leading(Icon::ReplyBack).enabled(!self.room_menu.restoring);
                    let bw = button.measure(ui).x;
                    let text_w = (ui.available_width() - bw - 12.0).max(80.0);
                    ui.vertical(|ui| {
                        ui.set_width(text_w);
                        ui.label(egui::RichText::new(tr("Sala arquivada")).font(crate::ds::body(crate::ds::weight::MEDIUM)).color(p.foreground));
                        ui.label(egui::RichText::new(line).size(crate::ds::text::SM.size).color(p.muted_fg));
                        if let Some(e) = &self.room_menu.restore_issue {
                            ui.label(egui::RichText::new(e.as_str()).size(crate::ds::text::SM.size).color(p.destructive));
                        }
                    });
                    let b = ui.add(button);
                    self.hits.insert("room_restore".into(), b.rect);
                    restore = b.clicked();
                });
            });
            self.hits.insert("room_archived".into(), r.response.rect);
        });
        if restore {
            self.restore_room();
        }
    }

    /// The composer's place in an archived room (`m-3 rounded-lg border-dashed px-4 py-2`): true when it took it.
    pub(crate) fn archived_composer(&mut self, ui: &mut egui::Ui, p: &Palette) -> bool {
        if self.room_archived().is_none() {
            return false;
        }
        let mut restore = false;
        egui::Panel::bottom("archived_composer").frame(Frame::new().fill(p.background).inner_margin(Margin::same(12))).show_separator_line(false).show(ui, |ui| {
            let r = Frame::new().inner_margin(Margin::symmetric(16, 8)).show(ui, |ui| {
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    let (icon, _) = ui.allocate_exact_size(vec2(16.0, 16.0), egui::Sense::hover());
                    icons::paint(ui.painter(), icon, Icon::Archive, 16.0, p.muted_fg);
                    let button = Button::new(tr("Restaurar para escrever")).variant(Variant::Outline).enabled(!self.room_menu.restoring);
                    let bw = button.measure(ui).x;
                    let text_w = (ui.available_width() - bw - 12.0).max(80.0);
                    ui.add_sized(vec2(text_w, 20.0), egui::Label::new(egui::RichText::new(tr("Sala arquivada: só leitura.")).size(crate::ds::text::SM.size).color(p.muted_fg)).halign(egui::Align::LEFT).wrap());
                    let b = ui.add(button);
                    self.hits.insert("archived_composer_restore".into(), b.rect);
                    restore = b.clicked();
                });
            });
            crate::agents::dashed_round(ui.painter(), r.response.rect, crate::ds::radius::LG, Stroke::new(1.0, p.border));
            self.hits.insert("archived_composer".into(), r.response.rect);
        });
        if restore {
            self.restore_room();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_archived_it() {
        assert_eq!(who("a@x.com", "a@x.com", Some("Ana Lima"), false), "Você");
        assert_eq!(who("b@x.com", "a@x.com", Some("Bia Souza"), false), "Bia");
        assert_eq!(who("caio@x.com", "a@x.com", None, false), "caio");
    }

    #[test]
    fn when_is_day_and_short_month() {
        // noon UTC: the same day in every zone from -11 to +11
        let at = chrono::NaiveDate::from_ymd_opt(2026, 12, 21).unwrap().and_hms_opt(12, 0, 0).unwrap().and_utc().timestamp_millis();
        assert_eq!(when(at, false), "21 de dez.");
        assert_eq!(when(at, true), "Dec 21");
    }
}
