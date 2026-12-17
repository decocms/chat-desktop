//! The home as the place you work (web TaskWorkspace): on a live session the open Inbox item's thread, drawn by the
//! room's own conversation and composer (`App::messages`, `App::composer`) on a RoomCtx of its own: the same rows,
//! reactions, hover toolbar, quote, edit, cards, polls, attachments, @ / # / emoji, every action going to the item's
//! room. The room is read as a peek of its own (`Cmd::Work`, live.rs `Worker::work`: `room.here` peek + `room.get`,
//! no presence) that reads its thread (`reads`, web `?peek=1&reads=1`: opening a row reads it, here and in the room) and written through the same connection (`Live::send`). The item's actions sit over
//! the composer; your Claude's question takes the composer's place (web ComposerAsk, one question: numbered options,
//! "Outra coisa…" hands over to the composer, as a reply to it). The demo (no server) keeps the item card
//! (`inbox_detail`).

use crate::ds::button::{Button, Size as ButtonSize, Variant};
use crate::ds::radius;
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::inbox::{self, Kind};
use crate::md::{self, semibold};
use crate::theme::Palette;
use crate::{App, Cmd, RoomCtx};
use egui::{Align, Align2, FontId, Frame, Key, Layout, Margin, Rect, RichText, Sense, Stroke, Vec2, pos2, vec2};
use std::time::{Duration, Instant};

/// The peek has not answered by then: the conversation could not be opened (web phase "gone").
const GIVE_UP: Duration = Duration::from_secs(20);

/// The open item's thread on the home.
#[derive(Default)]
pub struct Work {
    /// The (room, thread) asked of the peek.
    pub at: Option<(String, String)>,
    /// Its conversation and composer state (swapped in while the pane draws: `App::swap_room_ctx`).
    pub ctx: RoomCtx,
    /// The item drawn (its scroll and picker reset when it changes).
    key: String,
    since: Option<Instant>,
    /// "Outra coisa…": the composer is shown in the question's place (its text answers the question).
    pub(crate) typing: bool,
    /// The question was drawn in the composer's place last frame (Esc hands over to the composer, not closing).
    pub asking: bool,
    /// The pass it was last drawn in: not drawn for a while (the home closed, no item open), the peek closes.
    drawn: u64,
}

impl Work {
    /// `r`: the thread's composer takes the keyboard on the next frame.
    pub fn focus(&mut self) {
        self.ctx.focus_composer = true;
    }

    /// "Outra coisa…" / Esc: the composer takes the question's place and the keyboard, as a reply to it.
    pub fn type_answer(&mut self, question: Option<i64>) {
        self.typing = true;
        self.asking = false;
        self.ctx.focus_composer = true;
        if question.is_some() {
            self.ctx.acts.reply = question;
        }
    }
}

/// Your Claude's question on this item, when it is one the picker answers: its message id and options.
pub fn question(c: &inbox::Card) -> Option<(i64, Vec<String>)> {
    let w = c.wait.as_ref().filter(|_| c.kind == Kind::Claude)?;
    let id = w.r#ref.strip_prefix('a')?.parse().ok()?;
    let ch = c.choices.as_ref().filter(|ch| !ch.multi && !ch.closed && !ch.options.is_empty())?;
    Some((id, ch.options.clone()))
}

impl App {
    /// Once a frame: the pane not drawn for two passes lets its peek go (web: the workspace unmounts).
    pub(crate) fn work_frame(&mut self, ctx: &egui::Context) {
        if self.work.at.is_some() && self.work.drawn + 2 < ctx.cumulative_pass_nr() {
            self.work.at = None;
            self.work.ctx = RoomCtx::default();
            self.work.key.clear();
            self.work.asking = false;
            self.tx.send(Cmd::Work(None)).ok();
        }
    }

    /// The home's right pane for the open item `c` on a live session (web TaskWorkspace).
    pub(crate) fn workspace(&mut self, ui: &mut egui::Ui, right: Rect, c: &inbox::Card, p: &Palette) {
        let at = c.target();
        self.work.asking = false;
        self.work.drawn = ui.ctx().cumulative_pass_nr();
        if self.work.at.as_ref() != Some(&at) || self.work.key != c.key {
            // another item at the same room and thread: no skeleton (another thread waits for its own read)
            let room = self.work.ctx.room.take().filter(|r| r.room_id == at.0 && r.live.as_ref().is_some_and(|l| l.thread == at.1));
            self.work.ctx = RoomCtx::at(&at.0, &at.1, c.message_id);
            self.work.ctx.room = room;
            self.work.key = c.key.clone();
            self.work.typing = false;
            if self.work.at.as_ref() != Some(&at) {
                self.work.since = Some(Instant::now());
                self.tx.send(Cmd::Work(Some(at.clone()))).ok();
            }
            self.work.at = Some(at.clone());
        }
        let painter = ui.painter().clone();
        // header (h-14, border-b, pl-5 pr-3, gap-2.5): the room's mark, "room › thread", the room link, ✕
        let head = Rect::from_min_size(right.min, vec2(right.width(), 56.0));
        painter.hline(right.x_range(), head.bottom() - 0.5, Stroke::new(1.0, p.border));
        let cy = head.center().y;
        let icon = self.rooms.iter().find(|r| r.room_id == c.book).and_then(|r| r.icon);
        let mark = Rect::from_center_size(pos2(head.left() + 20.0 + 10.0, cy), Vec2::splat(20.0));
        crate::avatar::paint_room(ui.ctx(), &painter, mark, &c.room, 5.0, icon.map(|v| (c.book.as_str(), v)));
        let mut hui = ui.new_child(egui::UiBuilder::new().id_salt("work_head").max_rect(Rect::from_min_max(pos2(mark.right() + 10.0, head.top()), pos2(head.right() - 12.0, head.bottom()))).layout(Layout::right_to_left(Align::Center)));
        hui.spacing_mut().item_spacing.x = 4.0;
        let close = hui.add(Button::icon(Icon::X, tr("Fechar")).size(ButtonSize::IconSm).color(p.muted_fg).hover(p.accent, p.foreground));
        self.hits.insert("work_close".into(), close.rect);
        let open = hui.add(Button::new(tr("Ver a conversa inteira na sala")).variant(Variant::Ghost).size(ButtonSize::Sm).leading(Icon::LinkExternal));
        self.hits.insert("home_open".into(), open.rect);
        let loaded = self.work.ctx.room.clone();
        let thread = match &loaded {
            _ if at.1 == "main" => tr("Sala principal").to_string(),
            Some(r) => r.epics.iter().find(|e| e.id == at.1).map(|e| e.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| c.place.clone()),
            None => c.place.clone(),
        };
        let mut job = egui::text::LayoutJob::default();
        let font = FontId::proportional(14.0);
        job.append(&c.room, 0.0, egui::TextFormat::simple(font.clone(), p.muted_fg));
        if !thread.is_empty() {
            job.append("›", 6.0, egui::TextFormat::simple(font.clone(), p.subtle_fg));
            job.append(&thread, 6.0, egui::TextFormat::simple(semibold(14.0), p.foreground));
        }
        job.wrap = egui::text::TextWrapping::truncate_at_width((open.rect.left() - 12.0 - (mark.right() + 10.0)).max(8.0));
        let g = ui.fonts_mut(|f| f.layout_job(job));
        painter.galley(pos2(mark.right() + 10.0, cy - g.size().y / 2.0), g, p.foreground);
        if close.clicked() {
            self.inbox.closed = true;
        }
        if open.clicked() {
            self.open_card(c);
            return;
        }
        let body = Rect::from_min_max(pos2(right.left(), head.bottom()), right.max);
        if loaded.is_none() && self.work.since.is_some_and(|s| s.elapsed() > GIVE_UP) {
            painter.text(pos2(body.center().x, body.top() + 32.0 + 10.0), Align2::CENTER_CENTER, tr("Não foi possível abrir esta conversa."), FontId::proportional(14.0), p.muted_fg);
            return;
        }
        if loaded.is_none() {
            ui.ctx().request_repaint_after(Duration::from_millis(500)); // to give up in time
        }
        let mut chat = ui.new_child(egui::UiBuilder::new().id_salt("work_chat").max_rect(body));
        chat.set_clip_rect(body);
        // a link clicked before this pane (the list's) is the frame's, not this room's
        let earlier = md::take_click();
        // the room's conversation and composer, on the item's room (every action goes there)
        let mut room_ctx = std::mem::take(&mut self.work.ctx);
        self.swap_room_ctx(&mut room_ctx);
        let ask = question(c).filter(|_| !self.work.typing && !self.inbox.gone);
        self.work.asking = ask.is_some();
        match &ask {
            Some((_, options)) => {
                egui::Panel::bottom("work_ask")
                    .frame(Frame::new().fill(p.background).inner_margin(Margin { left: 16, right: 24, top: 4, bottom: 8 }))
                    .show_separator_line(false)
                    .show(&mut chat, |ui| self.work_ask(ui, c, options, p));
            }
            None if self.room.is_some() => self.composer(&mut chat, p),
            None => {}
        }
        // the item's actions over the composer (px-4 pb-1); the question's own options stand for its buttons
        if self.room.is_some() {
            egui::Panel::bottom("work_actions")
                .frame(Frame::new().fill(p.background).inner_margin(Margin { left: 24, right: 24, top: 8, bottom: 4 }))
                .show_separator_line(false)
                .show(&mut chat, |ui| {
                    ui.set_width(ui.available_width());
                    self.item_actions(ui, c, ask.is_none());
                });
        }
        self.messages(&mut chat, p);
        self.confirms(ui.ctx(), p);
        self.swap_room_ctx(&mut room_ctx);
        self.work.ctx = room_ctx;
        // a link here (a message's, a card's) points into the item's room, not the open one: it goes there
        if let Some(href) = md::take_click() {
            self.link_in(&at.0, &href);
        }
        if let Some(href) = earlier {
            md::click(href);
        }
        // a thread card, ↩, a DM: navigation asked for while the item's room was drawn
        for f in std::mem::take(&mut self.later) {
            f(self);
        }
    }

    /// Your Claude's question in the composer's place (web ComposerAsk, one question): the numbered options and
    /// "Outra coisa…" (the composer, whose text answers it). 1–9 pick while nothing has the keyboard.
    fn work_ask(&mut self, ui: &mut egui::Ui, c: &inbox::Card, options: &[String], p: &Palette) {
        let busy = self.inbox.acting.contains(&c.key);
        let mut chose: Option<usize> = None;
        if !busy && ui.ctx().memory(|m| m.focused().is_none()) {
            let keys = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
            chose = ui.input_mut(|i| keys.iter().take(options.len() + 1).position(|&k| i.consume_key(egui::Modifiers::NONE, k)));
        }
        Frame::new().fill(p.muted).corner_radius(12.0).inner_margin(Margin::same(12)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 12.0;
            // the title: a clock in a small box, "Seu Claude pergunta"
            ui.horizontal(|ui| {
                let (b, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                ui.painter().rect_filled(b, 6.0, p.background);
                icons::paint(ui.painter(), b, Icon::Clock, 14.0, p.muted_fg);
                ui.add_space(4.0);
                ui.label(RichText::new(tr("Seu Claude pergunta")).font(semibold(14.0)).color(p.foreground));
            });
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                for (n, label) in options.iter().map(String::as_str).chain([tr("Outra coisa…")]).enumerate() {
                    let other = n == options.len();
                    let w = ui.available_width();
                    let (row, r) = ui.allocate_exact_size(vec2(w, 36.0), if busy { Sense::hover() } else { Sense::click() });
                    self.hits.insert(format!("work_option_{n}"), row);
                    let r = r.on_hover_cursor(if busy { egui::CursorIcon::Default } else { egui::CursorIcon::PointingHand });
                    let fade = if busy { 0.6 } else { 1.0 };
                    let pa = ui.painter();
                    pa.rect(row, radius::MD, p.background, Stroke::new(1.0, if r.hovered() && !busy { p.border } else { egui::Color32::TRANSPARENT }), egui::StrokeKind::Inside);
                    let num = Rect::from_center_size(pos2(row.left() + 12.0 + 10.0, row.center().y), Vec2::splat(20.0));
                    pa.rect_stroke(num, 6.0, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                    if n < 9 {
                        pa.text(num.center(), Align2::CENTER_CENTER, (n + 1).to_string(), FontId::proportional(12.0), p.muted_fg.gamma_multiply(fade));
                    }
                    let mut job = egui::text::LayoutJob::simple_singleline(label.to_string(), FontId::proportional(14.0), p.foreground.gamma_multiply(fade));
                    job.wrap = egui::text::TextWrapping::truncate_at_width((row.right() - 12.0 - (num.right() + 12.0)).max(8.0));
                    let g = ui.fonts_mut(|f| f.layout_job(job));
                    pa.galley(pos2(num.right() + 12.0, row.center().y - g.size().y / 2.0), g, p.foreground);
                    if r.clicked() && !other {
                        chose = Some(n);
                    } else if r.clicked() {
                        chose = Some(options.len());
                    }
                }
            });
            ui.label(RichText::new(tr("1–9 escolhe · Esc escreve")).size(12.0).color(p.muted_fg));
        });
        match chose {
            Some(n) if n < options.len() => self.answer_card(c, &inbox::Act::Choose(options[n].clone())),
            // drawn with the item's conversation swapped in (`App::workspace`): its composer and reply are `self`'s now
            Some(_) => {
                (self.work.typing, self.work.asking) = (true, false);
                self.focus_composer = true;
                self.acts.reply = question(c).map(|q| q.0);
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picker_takes_only_your_claudes_open_single_question() {
        let cards = crate::inbox::tests::demo_cards();
        let q = cards.iter().find(|c| c.kind == Kind::Claude && c.choices.as_ref().is_some_and(|ch| !ch.multi && !ch.closed));
        if let Some(q) = q {
            let (id, options) = question(q).expect("an open question");
            assert!(id > 0 && !options.is_empty());
        }
        assert!(cards.iter().filter(|c| c.kind != Kind::Claude).all(|c| question(c).is_none()));
    }

    #[test]
    fn a_new_item_starts_its_room_at_its_thread_on_its_message() {
        let c = RoomCtx::at("r1", "e7", Some(52));
        assert_eq!(c.room_id.as_deref(), Some("r1"));
        assert_eq!((c.focus_msg, c.jump.as_ref().map(|j| (j.id, j.room.clone())), c.to_bottom), (Some(52), Some((52, Some("r1".into()))), false));
        let c = RoomCtx::at("r1", "main", None);
        assert!(c.to_bottom && c.focus_msg.is_none());
        let mut w = Work::default();
        w.type_answer(Some(52));
        assert_eq!((w.ctx.acts.reply, w.ctx.focus_composer, w.typing), (Some(52), true, true));
    }
}
