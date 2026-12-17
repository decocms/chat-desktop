//! The chips under a message (web chat/MessageReactions.svelte): emoji and count in the order the reactions were first
//! given, yours in purple, then the 🙂 that opens every emoji. The motion is the web's "R2" (tailwind.css
//! `reaction-pop`, `reaction-slot`, `reaction-bump`, `reaction-slot-close`): a new chip pops in while its slot opens, a
//! count that goes up bumps its chip, a chip whose last reaction left folds away. Nothing moves the first time a message
//! is drawn, nor with reduced motion.

use crate::ds::motion::{EASE, EASE_OUT_CUBIC, bezier};
use crate::ds::tooltip::{DsTooltip, Side, Tip};
use crate::ds::{self, elevation, sp, weight};
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::md::BRAND_PURPLE;
use crate::theme::Palette;
use egui::{Color32, Context, Id, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use std::collections::HashMap;

/// The row's height (`h-6`) and the space between chips (`gap-1`).
const H: f32 = 24.0;
const GAP: f32 = 4.0;
/// An emoji's advance at 16 px in the browser, and its drawn size.
const EMOJI_W: f32 = 19.0;
const EMOJI: f32 = 16.0;
/// `border px-2`, then `gap-1.5` between the emoji and the count.
const PAD: f32 = 9.0;
const COUNT_GAP: f32 = 6.0;
/// The add button: its 16 px icon in the same padding.
pub const ADD_W: f32 = 34.0;

const POP: f64 = 0.34;
const SLOT: f64 = 0.3;
const BUMP: f64 = 0.26;
const CLOSE: f64 = 0.26;
/// `--ease-out-quint`.
const OUT_QUINT: [f32; 4] = [0.22, 1.0, 0.36, 1.0];

/// One chip of a message: the emoji and who gave it.
pub type Chip = (String, Vec<String>);

/// The message's chips in the order the room keeps them (the order the reactions were first given).
pub fn chips(reactions: Option<&serde_json::Map<String, serde_json::Value>>) -> Vec<Chip> {
    reactions
        .into_iter()
        .flatten()
        .map(|(e, w)| (e.clone(), w.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect::<Vec<_>>()).unwrap_or_default()))
        .filter(|(_, w)| !w.is_empty())
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Move {
    /// It came after the message was drawn.
    Pop,
    /// Its count went up.
    Bump,
    /// Its last reaction left: where it was, until it folds away.
    Gone(usize),
}

/// A message's chips as last drawn, and what moves since.
#[derive(Clone, Default)]
struct Seen {
    pass: u64,
    counts: Vec<(String, usize)>,
    moves: HashMap<String, (Move, f64)>,
}

fn secs(m: Move) -> f64 {
    match m {
        Move::Pop => POP.max(SLOT),
        Move::Bump => BUMP,
        Move::Gone(_) => CLOSE,
    }
}

impl Seen {
    /// What changed from the chips last drawn to `now`'s. A message drawn for the first time moves nothing.
    fn update(&mut self, counts: Vec<(String, usize)>, now: f64, first: bool) {
        self.moves.retain(|_, (m, at)| now - *at < secs(*m));
        if !first && counts != self.counts {
            for (e, n) in &counts {
                match self.counts.iter().find(|(x, _)| x == e) {
                    None => drop(self.moves.insert(e.clone(), (Move::Pop, now))),
                    Some((_, was)) if n > was => drop(self.moves.insert(e.clone(), (Move::Bump, now))),
                    Some(_) => {}
                }
            }
            for (i, (e, _)) in self.counts.iter().enumerate().filter(|(_, (e, _))| !counts.iter().any(|(x, _)| x == e)) {
                self.moves.insert(e.clone(), (Move::Gone(i), now));
            }
        }
        self.counts = counts;
    }
}

/// (how open its slot is, its scale, its opacity) `t` seconds into `m`.
fn frame(m: Move, t: f64) -> (f32, f32, f32) {
    let k = |secs: f64| (t / secs).clamp(0.0, 1.0) as f32;
    match m {
        Move::Pop => {
            let p = k(POP);
            let scale = if p < 0.55 { 1.15 * bezier(EASE_OUT_CUBIC, p / 0.55) } else { 1.15 - 0.15 * bezier(EASE_OUT_CUBIC, (p - 0.55) / 0.45) };
            (bezier(OUT_QUINT, k(SLOT)), scale, (p / 0.55).min(1.0))
        }
        Move::Bump => {
            let p = k(BUMP);
            (1.0, if p < 0.4 { 1.0 + 0.12 * bezier(EASE_OUT_CUBIC, p / 0.4) } else { 1.12 - 0.12 * bezier(EASE_OUT_CUBIC, (p - 0.4) / 0.6) }, 1.0)
        }
        Move::Gone(_) => {
            let e = bezier(EASE, k(CLOSE));
            (1.0 - e, 1.0, 1.0 - e)
        }
    }
}

/// Whether chips of `id` are still folding away (its row stays for them).
pub fn leaving(ctx: &Context, id: i64) -> bool {
    let now = ctx.input(|i| i.time);
    ctx.data(|d| d.get_temp::<Seen>(seen_id(id))).is_some_and(|s| s.moves.values().any(|(m, at)| matches!(m, Move::Gone(_)) && now - at < CLOSE))
}

fn seen_id(id: i64) -> Id {
    Id::new(("reaction_chips", id))
}

/// The 🙂 after the chips: `shown` while the message is hovered, `open` while its picker is.
#[derive(Clone, Copy)]
pub struct Add {
    pub shown: bool,
    pub open: bool,
}

/// What was done on the chips.
#[derive(Default)]
pub struct Out {
    /// The emoji of the chip clicked.
    pub toggled: Option<String>,
    /// The 🙂 button, when the message takes reactions.
    pub add: Option<Response>,
    /// Each chip, as drawn.
    pub rects: Vec<(String, Rect)>,
}

/// Draws them, wrapping within the width there is. `add`: the 🙂 takes its place after them, drawn
/// or not, so showing it moves nothing. `tip` says who reacted.
pub fn show(ui: &mut Ui, id: i64, chips: &[Chip], me: &str, add: Option<Add>, still: bool, tip: impl Fn(&Chip) -> Tip, p: &Palette) -> Out {
    let mut out = Out::default();
    let (now, pass) = (ui.input(|i| i.time), ui.ctx().cumulative_pass_nr());
    let before = ui.data(|d| d.get_temp::<Seen>(seen_id(id)));
    let first = before.as_ref().is_none_or(|s| s.pass + 1 < pass);
    let mut seen = before.unwrap_or_default();
    seen.update(chips.iter().map(|(e, w)| (e.clone(), w.len())).collect(), now, first || still);
    seen.pass = pass;
    // a chip that just left folds away in its old place
    let mut all: Vec<Chip> = chips.to_vec();
    let mut gone: Vec<(usize, &String)> = seen.moves.iter().filter_map(|(e, (m, _))| if let Move::Gone(at) = m { Some((*at, e)) } else { None }).collect();
    gone.sort();
    for (at, e) in gone {
        all.insert(at.min(all.len()), (e.clone(), vec![]));
    }
    if !seen.moves.is_empty() {
        ui.ctx().request_repaint();
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        for chip in &all {
            let (e, who) = chip;
            let moving = seen.moves.get(e).copied();
            let (open, scale, opacity) = moving.map_or((1.0, 1.0, 1.0), |(m, at)| frame(m, now - at));
            let yours = who.iter().any(|w| w == me);
            let color = if yours { p.purple_text } else { p.muted_fg };
            let font = ds::font(12.0, if yours { weight::SEMIBOLD } else { weight::MEDIUM });
            // `tabular-nums`: each digit as wide as a 0, so a count that changes keeps the chip's width
            let digits = who.len().to_string();
            let count_w = ui.painter().layout_no_wrap("0".repeat(digits.len()), font.clone(), color).size().x;
            let count = ui.painter().layout_no_wrap(digits, font, color);
            let w = 2.0 * PAD + EMOJI_W + COUNT_GAP + count_w;
            let (slot, _) = ui.allocate_exact_size(vec2(w * open, H), Sense::hover());
            let left = matches!(moving, Some((Move::Gone(_), _)));
            let resp = ui.interact(slot, Id::new(("reaction", id, e)), if left { Sense::hover() } else { Sense::click() });
            // it grows from its left edge, its slot clipping it sideways while it opens
            let r = Rect::from_min_size(pos2(slot.left(), slot.center().y - H * scale / 2.0), vec2(w, H) * scale);
            let mut painter = ui.painter().clone();
            if open < 1.0 {
                painter.set_clip_rect(painter.clip_rect().intersect(slot.expand2(vec2(0.0, 4.0))));
            }
            painter.multiply_opacity(opacity);
            let (fill, edge) = if yours {
                (BRAND_PURPLE.gamma_multiply(if resp.hovered() { 0.25 } else { 0.15 }), BRAND_PURPLE.gamma_multiply(0.6))
            } else {
                (p.muted, if resp.hovered() { p.border } else { Color32::TRANSPARENT })
            };
            painter.rect(r, r.height() / 2.0, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
            let at = pos2(r.left() + (PAD + EMOJI_W / 2.0) * scale, r.center().y);
            // a child of its own, which takes no place in the row: the emoji is drawn with the chip's clip and opacity
            let mut own = ui.new_child(egui::UiBuilder::new());
            own.set_clip_rect(painter.clip_rect());
            own.multiply_opacity(opacity);
            crate::emoji::paint(&own, Rect::from_center_size(at, Vec2::splat(EMOJI * scale)), e);
            painter.galley(pos2(r.left() + (PAD + EMOJI_W + COUNT_GAP) * scale + (count_w - count.size().x) / 2.0, r.center().y - count.size().y / 2.0), count, color);
            if resp.has_focus() && elevation::keyboard_focus(ui.ctx()) {
                elevation::focus_ring(ui.painter(), r, H / 2.0, ds::colors(ui.ctx()).ring);
            }
            if left {
                continue;
            }
            out.rects.push((e.clone(), slot));
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).ds_tip(tip(chip)).clicked() {
                out.toggled = Some(e.clone());
            }
        }
        if let Some(Add { shown, open }) = add {
            let (r, _) = ui.allocate_exact_size(vec2(ADD_W, H), Sense::hover());
            let resp = ui.interact(r, Id::new(("reaction_add", id)), Sense::click());
            let focused = resp.has_focus() && elevation::keyboard_focus(ui.ctx());
            let a = ds::motion::tween(ui.ctx(), resp.id.with("shown"), if shown || open || focused { 1.0 } else { 0.0 }, ds::motion::COLOR_SECS, EASE);
            if a > 0.0 {
                let on = resp.hovered() || open;
                let fg = if on { p.foreground } else { p.muted_fg };
                ui.painter().rect(r, H / 2.0, p.muted.gamma_multiply(a), Stroke::new(1.0, if on { p.border.gamma_multiply(a) } else { Color32::TRANSPARENT }), StrokeKind::Inside);
                icons::paint(ui.painter(), Rect::from_center_size(r.center(), Vec2::splat(sp(4.0))), Icon::Smile, 16.0, fg.gamma_multiply(a));
                if focused {
                    elevation::focus_ring(ui.painter(), r, H / 2.0, ds::colors(ui.ctx()).ring);
                }
            }
            out.add = Some(resp.on_hover_cursor(egui::CursorIcon::PointingHand).ds_tip(Tip::new(tr("Reagir a esta mensagem")).side(Side::Top, 6.0)));
        }
    });
    ui.data_mut(|d| d.insert_temp(seen_id(id), seen));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Message;

    /// As the room sends it: an object whose keys are in the order the reactions were given.
    fn message(json: &str) -> Message {
        serde_json::from_str(json).unwrap()
    }

    fn draw(ctx: &Context, time: f64, chips: &[Chip], add: Option<Add>, still: bool) -> Out {
        let mut out = Out::default();
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(600.0, 300.0))), time: Some(time), ..Default::default() };
        let mut done = ctx.run_ui(input, |ui| out = show(ui, 7, chips, "ana@x.test", add, still, |(e, _)| Tip::new(e.clone()), &crate::theme::LIGHT));
        done.textures_delta.clear();
        out
    }

    fn screen() -> Context {
        let ctx = Context::default();
        crate::install_fonts(&ctx);
        ctx
    }

    fn chip(e: &str, n: usize) -> Chip {
        (e.into(), (0..n).map(|i| format!("{i}@x.test")).collect())
    }

    #[test]
    fn chips_keep_the_order_the_reactions_were_given() {
        let m = message(r#"{"id": 1, "at": "", "from": "a", "reactions": {"👍": ["b@x"], "❤️": ["c@x"], "😂": [], "🎉": ["b@x"]}}"#);
        assert_eq!(chips(m.reactions.as_ref()).iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), ["👍", "❤️", "🎉"]);
    }

    #[test]
    fn chips_sit_on_one_line_as_wide_as_the_web() {
        let all = [chip("👍", 2), chip("❤️", 1), chip("🎉", 1)];
        let add = |shown| Some(Add { shown, open: false });
        let (hidden, shown) = (draw(&screen(), 0.0, &all, add(false), true), draw(&screen(), 0.0, &all, add(true), true));
        for (_, r) in &shown.rects {
            // 50.7 x 24 measured on the web
            assert!((r.width() - 50.7).abs() < 1.0 && r.height() == H && r.top() == shown.rects[0].1.top(), "{r:?}");
        }
        assert!(shown.rects.windows(2).all(|w| (w[1].1.left() - w[0].1.right() - GAP).abs() < 0.01));
        // the 🙂 has its place whether it shows or not
        let (a, b) = (hidden.add.unwrap().rect, shown.add.unwrap().rect);
        assert_eq!((a, b.width(), b.top()), (b, ADD_W, shown.rects[0].1.top()));
    }

    #[test]
    fn a_new_chip_opens_and_one_that_left_folds_away() {
        let ctx = screen();
        let (one, two) = ([chip("👍", 1)], [chip("👍", 1), chip("🎉", 1)]);
        let w = |o: &Out, i: usize| o.rects[i].1.width();
        let rest = w(&draw(&ctx, 0.0, &one, None, false), 0);
        assert!(rest > 45.0, "nothing moves the first time a message is drawn");
        let mid = draw(&ctx, 0.05, &two, None, false);
        assert!(w(&mid, 1) < rest / 2.0, "a new chip's slot opens from nothing: {}", w(&mid, 1));
        assert_eq!(w(&draw(&ctx, 0.5, &two, None, false), 1), rest);
        draw(&ctx, 0.6, &one, None, false);
        assert!(leaving(&ctx, 7), "its row stays while it folds");
        draw(&ctx, 1.0, &one, None, false);
        assert!(!leaving(&ctx, 7));
    }

    #[test]
    fn reduced_motion_moves_nothing() {
        let ctx = screen();
        let rest = draw(&ctx, 0.0, &[chip("👍", 1)], None, true).rects[0].1.width();
        assert_eq!(draw(&ctx, 0.05, &[chip("👍", 1), chip("🎉", 1)], None, true).rects[1].1.width(), rest);
        draw(&ctx, 0.1, &[chip("🎉", 1)], None, true);
        assert!(!leaving(&ctx, 7));
    }

    #[test]
    fn motion_is_the_webs() {
        assert_eq!(frame(Move::Pop, 0.0), (0.0, 0.0, 0.0));
        let (_, top, _) = frame(Move::Pop, POP * 0.55);
        assert!((top - 1.15).abs() < 0.01, "{top}");
        assert_eq!(frame(Move::Pop, POP), (1.0, 1.0, 1.0));
        assert!((frame(Move::Bump, BUMP * 0.4).1 - 1.12).abs() < 0.01);
        assert_eq!(frame(Move::Gone(0), CLOSE), (0.0, 1.0, 0.0));
    }
}
