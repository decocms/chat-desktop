//! A poll in a message (web chat-interactive/PollView.svelte): a card 448 wide at most, the question and how many votes,
//! then each option as a row that fills the card: its share as a bar, ✓ on yours, the trophy on what won a closed poll,
//! the faces of who voted (their names on a resting pointer) and the percentage.

use crate::ds::button::{Button, Size, Variant};
use crate::ds::float::{self, Align};
use crate::ds::tooltip::Side;
use crate::ds::{self, elevation, motion, radius, weight};
use crate::i18n::{tr, trf};
use crate::icons::{self, Icon};
use crate::md::BRAND_PURPLE;
use crate::theme::Palette;
use egui::{Align2, Frame, Id, Margin, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use serde_json::Value;

/// `max-w-md`, and the tile card's `p-4` and `gap-3`.
const WIDTH: f32 = 448.0;
const PAD: f32 = 16.0;
const GAP: f32 = 12.0;
/// A row: `min-h-9` inside its 1 px border; `gap-1.5` between rows; `border px-3`, `gap-2` inside.
const ROW_H: f32 = 38.0;
const ROW_GAP: f32 = 6.0;
const ROW_PAD: f32 = 13.0;
const ICON: f32 = 16.0;
/// A voter's face, 4 px under the one before (`size-[18px] -space-x-1`), at most 3 and then "+N".
const FACE: f32 = 18.0;
const FACE_STEP: f32 = 14.0;
const FACES: usize = 3;
/// How long the pointer rests on the faces before the names open (HoverCard `delay`).
const REST: f64 = 0.4;

/// One option, ready to draw.
#[derive(Debug, PartialEq)]
pub struct Row {
    pub label: String,
    pub voters: Vec<String>,
    pub percent: usize,
    pub mine: bool,
    /// The most voted of a closed poll (more than one on a tie).
    pub winner: bool,
}

/// The poll's question, rows and state, from the room's `polls` entry.
#[derive(Debug, PartialEq)]
pub struct Poll {
    pub question: String,
    pub rows: Vec<Row>,
    pub closed: bool,
    pub author: String,
}

impl Poll {
    pub fn read(v: &Value, me: &str) -> Poll {
        let closed = v["closed"].as_bool().unwrap_or(false);
        let votes = |i: usize| -> Vec<String> { v["votes"][i].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default() };
        let options: Vec<(String, Vec<String>)> = v["options"].as_array().into_iter().flatten().enumerate().map(|(i, o)| (o.as_str().unwrap_or("").to_string(), votes(i))).collect();
        let sum: usize = options.iter().map(|o| o.1.len()).sum();
        let max = options.iter().map(|o| o.1.len()).max().unwrap_or(0);
        let rows = options
            .into_iter()
            .map(|(label, voters)| Row {
                label,
                percent: if sum > 0 { (100 * voters.len() + sum / 2) / sum } else { 0 },
                mine: voters.iter().any(|x| x == me),
                winner: closed && !voters.is_empty() && voters.len() == max,
                voters,
            })
            .collect();
        Poll { question: v["question"].as_str().unwrap_or("").into(), rows, closed, author: v["author"].as_str().unwrap_or("").into() }
    }

    /// Every vote counts, also the second one of a person in a poll of many answers.
    pub fn votes(&self) -> usize {
        self.rows.iter().map(|r| r.voters.len()).sum()
    }
}

fn votes_text(n: usize) -> String {
    if n == 1 { tr("1 voto").into() } else { trf("{n} votos", &[("n", &n.to_string())]) }
}

/// What was done on the card, and where its parts are.
#[derive(Default)]
pub struct Out {
    pub vote: Option<usize>,
    pub close: bool,
    pub card: Option<Rect>,
    pub rows: Vec<Rect>,
    /// The voters' faces of each option that has any.
    pub faces: Vec<(usize, Rect)>,
    pub close_rect: Option<Rect>,
}

/// Draws the card of the poll `id`. `name`: a person's name in the room.
pub fn show(ui: &mut Ui, id: &str, poll: &Poll, can_vote: bool, can_close: bool, name: impl Fn(&str) -> String, p: &Palette) -> Out {
    let mut out = Out::default();
    let w = ui.available_width().min(WIDTH);
    let dark = ds::is_dark(ui.ctx());
    let bg = ui.painter().add(egui::Shape::Noop);
    let card = Frame::new().inner_margin(Margin::same(PAD as i8)).show(ui, |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let inner = w - 2.0 * PAD;
        ui.set_width(inner);
        // the question wraps beside the count, both on one baseline
        let count = ui.painter().layout_no_wrap(votes_text(poll.votes()), ds::meta(), p.muted_fg);
        let title = ds::font(ds::BODY, weight::MEDIUM);
        let mut job = egui::text::LayoutJob::simple(poll.question.clone(), title, p.foreground, (inner - count.size().x - GAP).max(40.0));
        job.sections.iter_mut().for_each(|s| s.format.line_height = Some(20.0));
        let question = ui.painter().layout_job(job);
        let (head, _) = ui.allocate_exact_size(vec2(inner, question.size().y.max(20.0)), Sense::hover());
        ui.painter().galley(ds::text_pos(head.left(), head.center().y, &question), question, p.foreground);
        ui.painter().galley(pos2(head.right() - count.size().x, head.top() + 10.5 - count.size().y / 2.0), count, p.muted_fg);
        ui.add_space(GAP);
        for (i, row) in poll.rows.iter().enumerate() {
            if i > 0 {
                ui.add_space(ROW_GAP);
            }
            option(ui, id, i, row, can_vote, inner, &name, p, &mut out);
        }
        if poll.closed {
            ui.add_space(GAP);
            let g = ui.painter().layout_no_wrap(tr("Votação encerrada").into(), ds::meta(), p.muted_fg);
            let (r, _) = ui.allocate_exact_size(vec2(inner, 16.0), Sense::hover());
            ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, p.muted_fg);
        } else if can_close {
            ui.add_space(GAP);
            // -ml-2: its text in line with the rows, the card not moved by it
            let button = Button::new(tr("Encerrar votação")).variant(Variant::Ghost).size(Size::Xs).color(p.muted_fg).hover(p.accent, p.foreground).id(Id::new(("poll_close", id)));
            let (line, _) = ui.allocate_exact_size(vec2(inner, 24.0), Sense::hover());
            let at = Rect::from_min_size(line.min - vec2(8.0, 0.0), button.measure(ui));
            let b = ui.new_child(egui::UiBuilder::new().max_rect(at)).add(button);
            out.close_rect = Some(b.rect);
            out.close = b.clicked();
        }
    });
    let rect = card.response.rect;
    ui.painter().set(bg, egui::Shape::Vec(elevation::surface(rect, radius::SURFACE, p.card, None, &elevation::edge(dark, ds::colors(ui.ctx())))));
    out.card = Some(rect);
    out
}

#[allow(clippy::too_many_arguments)]
fn option(ui: &mut Ui, id: &str, i: usize, row: &Row, can_vote: bool, w: f32, name: &impl Fn(&str) -> String, p: &Palette, out: &mut Out) {
    let ctx = ui.ctx().clone();
    let key = Id::new(("poll_opt", id, i));
    let marked = row.winner || row.mine;
    // ✓ and the trophy fade in and move the label over
    let mark = motion::tween(&ctx, key.with("check"), if marked { 1.0 } else { 0.0 }, 0.15, motion::EASE);
    let pct_color = if row.mine { p.purple_text } else { p.muted_fg };
    let pct = ui.painter().layout_no_wrap(format!("{}%", row.percent), ds::font(12.0, if row.mine { weight::SEMIBOLD } else { weight::REGULAR }), pct_color);
    let shown = row.voters.len().min(FACES) + usize::from(row.voters.len() > FACES);
    let faces_w = if shown == 0 { 0.0 } else { FACE + FACE_STEP * (shown - 1) as f32 };
    let right = pct.size().x + 8.0 + if shown > 0 { faces_w + 8.0 } else { 0.0 };
    let text_w = (w - 2.0 * ROW_PAD - right - (ICON + 8.0) * mark).max(40.0);
    let mut job = egui::text::LayoutJob::simple(row.label.clone(), ds::font(ds::BODY, if row.mine { weight::MEDIUM } else { weight::REGULAR }), p.foreground, text_w);
    job.sections.iter_mut().for_each(|s| s.format.line_height = Some(20.0));
    let label = ui.painter().layout_job(job);
    let (r, _) = ui.allocate_exact_size(vec2(w, ROW_H.max(label.size().y + 18.0)), Sense::hover());
    let resp = ui.interact(r, key, if can_vote { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, can_vote, row.mine, format!("{}: {} ({}%)", row.label, votes_text(row.voters.len()), row.percent)));
    // smooth, never moving the layout: the hover's fill in 150 ms, your pick's colour fading in, the bar growing to its
    // share in 220 ms ease-out (still with reduced motion)
    let hover = motion::tween(&ctx, key.with("hover"), if resp.hovered() && can_vote { 1.0 } else { 0.0 }, motion::COLOR_SECS, motion::EASE);
    let picked = motion::tween(&ctx, key.with("mine"), if row.mine { 1.0 } else { 0.0 }, 0.2, motion::EASE_OUT_CUBIC);
    let share = motion::tween(&ctx, key.with("bar"), row.percent as f32 / 100.0, 0.22, motion::EASE_OUT_CUBIC);
    let rest = p.muted.lerp_to_gamma(ds::colors(&ctx).secondary_hover, hover);
    let fill = rest.lerp_to_gamma(BRAND_PURPLE.gamma_multiply(0.15 + 0.05 * hover), picked);
    let bar = p.input.lerp_to_gamma(BRAND_PURPLE.gamma_multiply(0.25), picked);
    ui.painter().rect_filled(r, radius::LG, fill);
    if share > 0.0 {
        // the bar ends straight, cut by the row's corners only (overflow-hidden)
        let inside = r.shrink(1.0);
        let cut = Rect::from_min_size(inside.min, vec2(inside.width() * share, inside.height()));
        ui.painter().with_clip_rect(ui.clip_rect().intersect(cut)).rect_filled(inside, radius::LG - 1.0, bar);
    }
    ui.painter().rect_stroke(r, radius::LG, Stroke::new(1.0, BRAND_PURPLE.gamma_multiply(0.6 * picked)), StrokeKind::Inside);
    if mark > 0.0 {
        let at = Rect::from_center_size(pos2(r.left() + ROW_PAD + ICON / 2.0, r.center().y), Vec2::splat(ICON));
        let color = if row.mine { p.purple_text } else { p.foreground };
        icons::paint(ui.painter(), at, if row.winner { Icon::Trophy } else { Icon::Check }, ICON, color.gamma_multiply(mark));
    }
    ui.painter().galley(ds::text_pos(r.left() + ROW_PAD + (ICON + 8.0) * mark, r.center().y, &label), label, p.foreground);
    ui.painter().galley(pos2(r.right() - ROW_PAD - pct.size().x, r.center().y - pct.size().y / 2.0), pct.clone(), pct_color);
    if resp.has_focus() && elevation::keyboard_focus(&ctx) {
        elevation::focus_ring(ui.painter(), r, radius::LG, ds::colors(&ctx).ring);
    }
    if shown > 0 {
        // over the row: resting on the faces says who voted, a click there does not vote
        let at = Rect::from_min_size(pos2(r.right() - ROW_PAD - pct.size().x - 8.0 - faces_w, r.center().y - FACE / 2.0), vec2(faces_w, FACE));
        let who = ui.interact(at, key.with("faces"), Sense::click());
        who.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, trf("Quem votou em {label}", &[("label", &row.label)])));
        faces(ui, at, &row.voters, p);
        if who.has_focus() && elevation::keyboard_focus(&ctx) {
            elevation::focus_ring(ui.painter(), at, FACE / 2.0, ds::colors(&ctx).ring);
        }
        voters_card(&ctx, key.with("card"), &who, row, name, p);
        out.faces.push((i, at));
    }
    if can_vote && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        out.vote = Some(i);
    }
    out.rows.push(r);
}

/// The first three faces, each over the one before with the card's colour around it, then "+N".
fn faces(ui: &Ui, at: Rect, voters: &[String], p: &Palette) {
    let slot = |k: usize| Rect::from_min_size(pos2(at.left() + FACE_STEP * k as f32, at.top()), Vec2::splat(FACE));
    for (k, email) in voters.iter().take(FACES).enumerate() {
        ui.painter().circle_filled(slot(k).center(), FACE / 2.0 + 1.5, p.card);
        crate::avatar::paint(ui.ctx(), ui.painter(), slot(k), email);
    }
    if voters.len() > FACES {
        let r = slot(FACES);
        ui.painter().circle_filled(r.center(), FACE / 2.0 + 1.5, p.card);
        ui.painter().circle_filled(r.center(), FACE / 2.0, p.muted);
        ui.painter().text(r.center(), Align2::CENTER_CENTER, format!("+{}", voters.len() - FACES), ds::font(9.0, weight::MEDIUM), p.muted_fg);
    }
}

/// The web's HoverCard over the faces (w-64, above them): "Café · 2 votos", then each voter's face and name.
fn voters_card(ctx: &egui::Context, id: Id, trigger: &egui::Response, row: &Row, name: &impl Fn(&str) -> String, p: &Palette) {
    let now = ctx.input(|i| i.time);
    let on = trigger.hovered() || trigger.has_focus() && elevation::keyboard_focus(ctx);
    if !on {
        return ctx.data_mut(|d| d.remove::<f64>(id));
    }
    let since = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(id, || now));
    if trigger.hovered() && now - since < REST {
        return ctx.request_repaint_after_secs((REST - (now - since)) as f32);
    }
    const W: f32 = 256.0;
    let size = vec2(W, 20.0 + 16.0 + 12.0 + 24.0 * row.voters.len() as f32 + 10.0 * row.voters.len().saturating_sub(1) as f32);
    let at = float::place(trigger.rect, size, Side::Top, Align::Center, 8.0, ctx.content_rect().shrink(8.0)).rect;
    egui::Area::new(id).order(egui::Order::Tooltip).fixed_pos(at.min).interactable(false).show(ctx, |ui| {
        ui.painter().add(egui::Shape::Vec(elevation::surface(at, radius::SURFACE, ds::colors(ctx).popover, None, &elevation::edge_raised(ds::is_dark(ctx), ds::colors(ctx)))));
        let x = at.left() + 12.0;
        let painter = ui.painter().with_clip_rect(at);
        painter.text(pos2(x, at.top() + 18.0), Align2::LEFT_CENTER, format!("{} · {}", row.label, votes_text(row.voters.len())), ds::font(12.0, weight::MEDIUM), p.foreground);
        for (k, email) in row.voters.iter().enumerate() {
            let face = Rect::from_min_size(pos2(x, at.top() + 10.0 + 16.0 + 12.0 + 34.0 * k as f32), Vec2::splat(24.0));
            crate::avatar::paint(ctx, &painter, face, email);
            painter.text(pos2(face.right() + 8.0, face.center().y), Align2::LEFT_CENTER, name(email), ds::meta(), p.foreground);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn draw(poll: &Poll, width: f32, click: Option<egui::Pos2>) -> Out {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let mut out = Out::default();
        for k in 0..4 {
            let button = |pressed| egui::Event::PointerButton { pos: click.unwrap_or_default(), button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            let events = match (click, k) {
                (Some(at), 1) => vec![egui::Event::PointerMoved(at)],
                (Some(_), 2) => vec![button(true), button(false)],
                _ => vec![],
            };
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 700.0))), time: Some(k as f64 * 0.1), focused: true, events, ..Default::default() };
            let mut done = ctx.run_ui(input, |ui| {
                ui.set_max_width(width);
                let o = show(ui, "p1", poll, true, true, |e| e.to_string(), &crate::theme::LIGHT);
                let vote = out.vote.take().or(o.vote);
                out = Out { vote, ..o };
            });
            done.textures_delta.clear();
        }
        out
    }

    fn closed() -> Value {
        json!({"question": "Onde almoçar?", "options": ["Na sala", "Fora", "Cada um por si"], "closed": true, "author": "ana@x.test",
            "votes": [["caio@x.test"], ["ana@x.test", "bia@x.test"], []]})
    }

    #[test]
    fn counts_every_vote_and_gives_the_trophy_only_when_closed() {
        let p = Poll::read(&closed(), "ana@x.test");
        assert_eq!(p.rows.iter().map(|r| (r.percent, r.mine, r.winner)).collect::<Vec<_>>(), [(33, false, false), (67, true, true), (0, false, false)]);
        let mut open = closed();
        open["closed"] = json!(false);
        assert!(Poll::read(&open, "ana@x.test").rows.iter().all(|r| !r.winner));
        // two answers of one person are two votes (it said how many people voted)
        let many = json!({"question": "", "options": ["a", "b"], "multi": true, "votes": [["bia@x.test"], ["bia@x.test"]]});
        assert_eq!(Poll::read(&many, "").votes(), 2);
    }

    #[test]
    fn options_fill_the_card_6_apart() {
        let out = draw(&Poll::read(&closed(), "ana@x.test"), 700.0, None);
        let card = out.card.unwrap();
        assert_eq!((card.left(), card.width()), (0.0, 448.0));
        for r in &out.rows {
            assert_eq!((r.left() - card.left(), card.right() - r.right(), r.height()), (16.0, 16.0, 38.0));
        }
        assert!(out.rows.windows(2).all(|w| w[1].top() - w[0].bottom() == 6.0), "{:?}", out.rows);
        // "Encerrar votação" starts 8 px before the rows and moves nothing
        let mut open = closed();
        open["closed"] = json!(false);
        let open = draw(&Poll::read(&open, ""), 700.0, None);
        assert_eq!((open.card.unwrap().left(), open.close_rect.unwrap().left()), (card.left(), card.left() + 8.0));
        // a narrow chat: the card is as wide as it, never wider
        assert_eq!(draw(&Poll::read(&closed(), ""), 300.0, None).card.unwrap().width(), 300.0);
    }

    #[test]
    fn faces_show_who_voted_and_do_not_vote() {
        let p = Poll::read(&json!({"question": "?", "options": ["a", "b", "c"], "votes": [["1@x", "2@x", "3@x", "4@x", "5@x"], ["1@x"], []]}), "");
        let out = draw(&p, 700.0, None);
        // three faces and "+2", 14 apart; one face; none
        assert_eq!(out.faces.iter().map(|(i, r)| (*i, r.width())).collect::<Vec<_>>(), [(0, 60.0), (1, 18.0)]);
        let (row, faces) = (out.rows[0], out.faces[0].1);
        assert_eq!(draw(&p, 700.0, Some(faces.center())).vote, None);
        assert_eq!(draw(&p, 700.0, Some(row.left_center() + vec2(30.0, 0.0))).vote, Some(0));
    }

    #[test]
    fn a_long_option_wraps_inside_its_row() {
        let p = Poll::read(&json!({"question": "?", "options": ["palavra ".repeat(20), "b"], "votes": [[], []]}), "");
        let out = draw(&p, 300.0, None);
        assert!(out.rows[0].height() > 60.0 && out.rows[1].height() == 38.0);
    }
}
