//! The home as the place you work (web TaskWorkspace): on a live session the open Inbox item is its thread, read
//! as a peek of its own (`Cmd::Work`, live.rs `Worker::work`: `room.here` peek + `room.get`, no read, no presence), cut to the
//! stretch around the ask (EXCERPT messages before and after, the asked message on a muted fill), with the item's
//! actions and the thread's composer under it. Your Claude's question takes the composer's place (web ComposerAsk,
//! one question: numbered options, "Outra coisa…" hands over to the composer). The demo (no server) keeps the item
//! card (`inbox_detail`).

use crate::api::{Message, Room};
use crate::ds::button::{Button, Size as ButtonSize, Variant};
use crate::ds::radius;
use crate::ds::tooltip::DsTooltip;
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::inbox::{self, Kind};
use crate::md::{self, semibold};
use crate::theme::{self, Palette};
use crate::{App, Cmd};
use egui::{Align, Align2, FontId, Frame, Key, Layout, Margin, Rect, RichText, Sense, Stroke, Vec2, pos2, vec2};
use serde_json::json;
use std::time::{Duration, Instant};

/// Messages kept on each side of the asked one (web EXCERPT); with none asked, the last 2×EXCERPT.
pub const EXCERPT: usize = 10;
/// The peek has not answered by then: the conversation could not be opened (web phase "gone").
const GIVE_UP: Duration = Duration::from_secs(20);

/// The open item's thread on the home.
#[derive(Default)]
pub struct Work {
    /// The thread as the peek sent it last (any thread: `at` says which one is wanted).
    pub room: Option<Room>,
    /// The (room, thread) asked of the peek.
    pub at: Option<(String, String)>,
    /// The item drawn (its scroll and picker reset when it changes).
    key: String,
    since: Option<Instant>,
    /// To scroll once the conversation is drawn: to the asked message, else (None inside) to the end.
    scroll: Option<Option<i64>>,
    pub draft: String,
    /// `r`: the composer takes the keyboard on the next frame.
    pub focus: bool,
    /// "Outra coisa…": the composer is shown in the question's place (its text answers the question).
    typing: bool,
    /// The question was drawn in the composer's place last frame (Esc hands over to the composer, not closing).
    pub asking: bool,
    /// The answer area's height last frame (it sits at the foot, the conversation above it).
    answer_h: f32,
    /// The pass it was last drawn in: not drawn for a while (the home closed, no item open), the peek closes.
    drawn: u64,
}

impl Work {
    /// `cmd` (a message) left from this composer: the item drawn now, at the room and thread it went to.
    pub fn holds(&self, cmd: &inbox::Command) -> bool {
        self.key == cmd.card && self.at.as_ref().is_some_and(|(b, t)| b == &cmd.book && t == &cmd.thread)
    }

    /// "Outra coisa…" / Esc: the composer takes the question's place and the keyboard.
    pub fn type_answer(&mut self) {
        self.typing = true;
        self.focus = true;
        self.asking = false;
    }
}

/// The stretch of `ids` around `anchor` (web TaskWorkspace `range`): from..to.
pub fn excerpt(ids: &[i64], anchor: Option<i64>) -> (usize, usize) {
    match anchor.and_then(|a| ids.iter().position(|&i| i == a)) {
        Some(at) => (at.saturating_sub(EXCERPT), (at + EXCERPT + 1).min(ids.len())),
        None => (ids.len().saturating_sub(EXCERPT * 2), ids.len()),
    }
}

/// Your Claude's question on this item, when it is one the picker answers: its message id and options.
pub fn question(c: &inbox::Card) -> Option<(i64, Vec<String>)> {
    let w = c.wait.as_ref().filter(|_| c.kind == Kind::Claude)?;
    let id = w.r#ref.strip_prefix('a')?.parse().ok()?;
    let ch = c.choices.as_ref().filter(|ch| !ch.multi && !ch.closed && !ch.options.is_empty())?;
    Some((id, ch.options.clone()))
}

/// What the composer sends to the thread (web Composer `msg`); a reply to the question when it answers one.
pub fn message(card: &inbox::Card, book: &str, thread: &str, text: &str, reply_to: Option<i64>, client_id: &str) -> inbox::Command {
    let mut cmd = json!({"t": "msg", "thread": thread, "text": text, "files": [], "client_id": client_id});
    if let Some(id) = reply_to {
        cmd["reply_to"] = json!(id);
    }
    inbox::Command { card: card.key.clone(), book: book.to_string(), thread: thread.to_string(), cmd, hide: String::new(), notice: "" }
}

impl App {
    /// Once a frame: the pane not drawn for two passes lets its peek go (web: the workspace unmounts).
    pub(crate) fn work_frame(&mut self, ctx: &egui::Context) {
        if self.work.at.is_some() && self.work.drawn + 2 < ctx.cumulative_pass_nr() {
            self.work.at = None;
            self.work.room = None;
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
        if self.work.at.as_ref() != Some(&at) {
            self.work.at = Some(at.clone());
            self.work.since = Some(Instant::now());
            self.work.draft.clear();
            self.tx.send(Cmd::Work(Some(at.clone()))).ok();
        }
        if self.work.key != c.key {
            self.work.key = c.key.clone();
            self.work.scroll = Some(c.message_id);
            self.work.typing = false;
        }
        let room = self.work.room.clone().filter(|r| r.room_id == at.0 && r.live.as_ref().is_some_and(|l| l.thread == at.1));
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
        let thread = match &room {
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
        // the answer area at the foot (pt-2): the item's actions, then the composer or the question
        let foot = right.bottom() - self.work.answer_h;
        if let Some(room) = &room {
            let area = Rect::from_min_max(pos2(right.left(), foot), pos2(right.right(), right.bottom() + 400.0));
            let mut aui = ui.new_child(egui::UiBuilder::new().id_salt("work_answer").max_rect(area).layout(Layout::top_down(Align::Min)));
            aui.add_space(8.0);
            self.work_answer(&mut aui, c, &at, room, p);
            let h = aui.cursor().top() - foot; // where it ended (its min rect may span the area)
            if (h - self.work.answer_h).abs() > 0.5 {
                self.work.answer_h = h;
                ui.ctx().request_discard("workspace: the answer area's height changed");
                ui.ctx().request_repaint();
            }
        }
        let body = Rect::from_min_max(pos2(right.left(), head.bottom()), pos2(right.right(), if room.is_some() { foot } else { right.bottom() }));
        let Some(room) = room else {
            if self.work.since.is_some_and(|s| s.elapsed() > GIVE_UP) {
                painter.text(pos2(body.center().x, body.top() + 32.0 + 10.0), Align2::CENTER_CENTER, tr("Não foi possível abrir esta conversa."), FontId::proportional(14.0), p.muted_fg);
            } else {
                // three rows (p-6 gap-5): a 32 px face, a name bar, a line
                let ink = crate::skeleton::ink(ui.ctx(), p);
                let (x, w) = (body.left() + 24.0, body.width() - 48.0 - 44.0);
                for i in 0..3 {
                    let y = body.top() + 24.0 + i as f32 * (32.0 + 20.0);
                    painter.circle_filled(pos2(x + 16.0, y + 16.0), 16.0, ink);
                    let bx = x + 44.0;
                    painter.rect_filled(Rect::from_min_size(pos2(bx, y + 2.0), vec2(w * 0.25, 12.0)), 6.0, ink);
                    painter.rect_filled(Rect::from_min_size(pos2(bx, y + 22.0), vec2(w * if i % 2 == 1 { 2.0 / 3.0 } else { 11.0 / 12.0 }, 14.0)), 7.0, ink);
                }
                ui.ctx().request_repaint_after(Duration::from_millis(500)); // to give up in time
            }
            return;
        };
        md::set_mentions(&room.members, &crate::panels::names(&room), &self.me);
        md::set_epics(room.epics.iter().map(|e| (e.id.clone(), e.title.clone())));
        let list: Vec<&Message> = room.messages.iter().filter(|m| m.epic_id.as_deref().unwrap_or("main") == at.1).collect();
        let ids: Vec<i64> = list.iter().map(|m| m.id).collect();
        let (from, to) = excerpt(&ids, c.message_id);
        let mut bui = ui.new_child(egui::UiBuilder::new().id_salt(("work_body", &at)).max_rect(body.shrink2(vec2(8.0, 0.0))));
        bui.set_clip_rect(body);
        let mut more = false;
        let mut link: Option<String> = None;
        egui::ScrollArea::vertical().id_salt(("work_scroll", &at)).auto_shrink(false).show(&mut bui, |ui| {
            let row_w = ui.available_width() - 12.0;
            ui.set_max_width(row_w);
            ui.spacing_mut().item_spacing.y = 0.0;
            if from > 0 {
                ui.add_space(12.0);
                ui.vertical_centered(|ui| ui.label(RichText::new(trf("{n} mensagens antes", &[("n", &from.to_string())])).size(12.0).color(p.muted_fg)));
            }
            ui.add_space(12.0);
            // the room drawn here is not the open one: its rows link out instead of acting (`elsewhere`)
            let was = self.elsewhere.replace(at.1.clone());
            let asked = self.acts.confirm.is_some();
            let earlier = md::take_click(); // a link clicked before this pane (the list's) is the frame's, not ours
            let rects = self.conversation(ui, &room, &at.1, &list[from..to], row_w, c.message_id, p);
            self.elsewhere = was;
            if !asked {
                self.acts.confirm = None; // a confirm its buttons asked for would act in the open room, later
            }
            // a link here (a message's, a card's) points into this room, not the open one: it goes there
            if let Some(href) = md::take_click() {
                link = Some(href);
            }
            if let Some(href) = earlier {
                md::click(href);
            }
            if to < list.len() {
                let text = format!("{} · {}", trf("{n} mensagens depois", &[("n", &(list.len() - to).to_string())]), tr("Ver a conversa inteira na sala"));
                ui.add_space(12.0);
                ui.vertical_centered(|ui| {
                    let r = ui.add(egui::Label::new(RichText::new(text.clone()).size(12.0).color(p.muted_fg)).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand);
                    if r.hovered() {
                        ui.painter().text(r.rect.left_center(), Align2::LEFT_CENTER, &text, FontId::proportional(12.0), p.foreground);
                    }
                    more = r.clicked();
                });
                ui.add_space(12.0);
            }
            ui.add_space(12.0);
            // once, on a frame that is shown (a discarded one, as the answer area settles, would lose it)
            if let Some(target) = self.work.scroll.filter(|_| !ui.ctx().will_discard()) {
                self.work.scroll = None;
                match target.and_then(|t| rects.iter().find(|(id, _)| *id == t)) {
                    Some((_, r)) => ui.scroll_to_rect(*r, Some(Align::Center)),
                    None => ui.scroll_to_cursor(Some(Align::BOTTOM)),
                }
            }
        });
        if more {
            self.open_card(c);
        } else if let Some(href) = link {
            self.link_in(&room.room_id, &href);
        }
    }

    /// Under the conversation: the item's actions (px-4 pb-1), then the question or the composer (px-2 pb-2).
    fn work_answer(&mut self, ui: &mut egui::Ui, c: &inbox::Card, at: &(String, String), room: &Room, p: &Palette) {
        let ask = question(c).filter(|_| !self.work.typing && !self.inbox.gone);
        self.work.asking = ask.is_some();
        Frame::new().inner_margin(Margin { left: 16, right: 16, top: 0, bottom: 4 }).show(ui, |ui| {
            ui.set_width(ui.available_width());
            self.item_actions(ui, c, ask.is_none()); // the question's own options stand for its buttons
        });
        Frame::new().inner_margin(Margin { left: 8, right: 8, top: 4, bottom: 8 }).show(ui, |ui| {
            ui.set_width(ui.available_width());
            match ask {
                Some((_, options)) => self.work_ask(ui, c, &options, p),
                None => {
                    let reply = question(c).map(|(id, _)| id);
                    self.work_composer(ui, c, at, room, reply, p);
                }
            }
        });
    }

    /// The thread's composer (the room's look: a muted card, the field, the send circle), 14 px.
    fn work_composer(&mut self, ui: &mut egui::Ui, c: &inbox::Card, at: &(String, String), _room: &Room, reply: Option<i64>, p: &Palette) {
        let id = egui::Id::new("work_composer");
        if std::mem::take(&mut self.work.focus) {
            ui.memory_mut(|m| m.request_focus(id));
        }
        let focused = ui.memory(|m| m.has_focus(id));
        // Enter sends, Shift+Enter breaks the line (exact match, as the room's composer)
        let mut send = focused && ui.input_mut(|i| {
            let n = i.events.len();
            i.events.retain(|e| !matches!(e, egui::Event::Key { key: Key::Enter, pressed: true, modifiers, .. } if modifiers.is_none()));
            i.events.len() != n
        });
        Frame::new()
            .fill(p.muted)
            .corner_radius(12.0)
            .stroke(Stroke::new(1.0, if focused { p.subtle_fg } else { p.input }))
            .inner_margin(Margin::symmetric(6, 11))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.visuals_mut().weak_text_color = Some(p.subtle_fg);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let out = egui::TextEdit::multiline(&mut self.work.draft)
                        .id(id)
                        .hint_text(RichText::new(tr("Mensagem…")).size(14.0))
                        .font(FontId::proportional(14.0))
                        .frame(Frame::NONE)
                        .margin(Margin { left: 12, right: 6, top: 6, bottom: 6 })
                        .desired_rows(1)
                        .desired_width(ui.available_width() - 36.0)
                        .show(ui);
                    self.hits.insert("work_composer".into(), out.response.rect);
                    let ready = !self.work.draft.trim().is_empty();
                    let (rect, r) = ui.allocate_exact_size(Vec2::splat(32.0), if ready { Sense::click() } else { Sense::hover() });
                    ui.painter().circle_filled(rect.center(), 16.0, if ready { p.primary } else { theme::mix(p.muted, p.primary, 0.4) });
                    icons::paint(ui.painter(), rect, Icon::ArrowUp, 16.0, p.primary_fg);
                    self.hits.insert("work_send".into(), rect);
                    send |= r.ds_tooltip(tr("Enviar")).clicked();
                });
            });
        let text = self.work.draft.trim().to_string();
        if send && !text.is_empty() {
            self.work.draft.clear();
            self.send_command(message(c, &at.0, &at.1, &text, reply, &crate::actions::client_id()));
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
            Some(_) => self.work.type_answer(),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_excerpt_is_ten_around_the_ask_else_the_last_twenty() {
        let ids: Vec<i64> = (1..=50).collect();
        assert_eq!(excerpt(&ids, Some(25)), (14, 35));
        assert_eq!(excerpt(&ids, Some(3)), (0, 13));
        assert_eq!(excerpt(&ids, Some(50)), (39, 50));
        assert_eq!(excerpt(&ids, None), (30, 50));
        assert_eq!(excerpt(&ids, Some(999)), (30, 50)); // not on this page: the end
        assert_eq!(excerpt(&ids[..5], None), (0, 5));
        assert_eq!(excerpt(&[], Some(1)), (0, 0));
    }

    #[test]
    fn a_message_is_no_act_on_its_item_and_comes_back_only_to_its_composer() {
        let cards = crate::inbox::tests::demo_cards();
        let c = &cards[0];
        let mut inbox = crate::inbox::Inbox::default();
        assert!(inbox.act(&c.key)); // an Aprovar on its way
        let m = message(c, "r1", "e7", "oi", None, "cid");
        inbox.acted(&m, true, Instant::now());
        assert!(inbox.acting.contains(&c.key), "still on its way: not clickable again");
        inbox.acted(&m, false, Instant::now());
        assert!(inbox.acting.contains(&c.key) && inbox.hidden.is_empty());
        // a refused text comes back only to the composer it left
        let mut w = Work { key: c.key.clone(), at: Some(("r1".into(), "e7".into())), ..Default::default() };
        assert!(w.holds(&m));
        w.at = Some(("r1".into(), "main".into()));
        assert!(!w.holds(&m), "another thread");
        w.at = Some(("r1".into(), "e7".into()));
        w.key = "other".into();
        assert!(!w.holds(&m), "another item");
    }

    #[test]
    fn the_composer_sends_a_message_and_answers_the_question_as_a_reply() {
        let cards = crate::inbox::tests::demo_cards();
        let c = &cards[0];
        let m = message(c, "r1", "e7", "pode ser amanhã", None, "cid");
        assert_eq!(m.cmd, json!({"t": "msg", "thread": "e7", "text": "pode ser amanhã", "files": [], "client_id": "cid"}));
        assert_eq!((m.book.as_str(), m.thread.as_str(), m.hide.as_str(), m.notice), ("r1", "e7", "", ""));
        let m = message(c, "r1", "main", "outra", Some(52), "cid");
        assert_eq!(m.cmd["reply_to"], json!(52));
        // the picker: your Claude's open single question only
        let q = cards.iter().find(|c| c.kind == Kind::Claude && c.choices.as_ref().is_some_and(|ch| !ch.multi && !ch.closed));
        if let Some(q) = q {
            let (id, options) = question(q).expect("an open question");
            assert!(id > 0 && !options.is_empty());
        }
        assert!(cards.iter().filter(|c| c.kind != Kind::Claude).all(|c| question(c).is_none()));
    }
}
