//! The design system's Card (web lib/studio/card.ts, Card.svelte): `bg-card rounded-surface shadow-edge`, padded by
//! its size; an interactive one (it opens something) tints 3 % toward the foreground on hover (160 ms) and takes the
//! focus ring.

use super::elevation::{self, edge, focus_ring, keyboard_focus};
use super::motion::{ease_out_cubic, reduce_motion};
use egui::{Frame, InnerResponse, Margin, Sense, Ui};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Size {
    /// `p-5`: a section on a page (settings, a tab's panel).
    #[default]
    Default,
    /// `gap-3 p-4`: one thing in a grid (a project, a connection, an app).
    Tile,
    /// `p-0`: edge-to-edge rows or media; the children bring their own padding.
    #[allow(dead_code)]
    Flush,
}

impl Size {
    pub fn padding(self) -> f32 {
        match self {
            Size::Default => 20.0,
            Size::Tile => 16.0,
            Size::Flush => 0.0,
        }
    }
}

#[derive(Default)]
pub struct Card {
    size: Size,
    /// Interactive (`interactive`): its id.
    id: Option<egui::Id>,
    radius: Option<f32>,
}

impl Card {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn size(mut self, s: Size) -> Self {
        self.size = s;
        self
    }
    /// It opens something: hover tint, pointer, focus ring; `show`'s response senses the click.
    #[allow(dead_code)]
    pub fn interactive(mut self, id: egui::Id) -> Self {
        self.id = Some(id);
        self
    }
    /// A call site's own radius (`rounded-3xl` on the login card); `rounded-surface` otherwise.
    #[allow(dead_code)]
    pub fn radius(mut self, r: f32) -> Self {
        self.radius = Some(r);
        self
    }

    pub fn show<R>(self, ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
        let ctx = ui.ctx().clone();
        let (c, dark) = (super::colors(&ctx), super::is_dark(&ctx));
        let r = self.radius.unwrap_or(super::radius::SURFACE);
        // the hover tint of the last pass (the card's rect is known only after its content)
        let hover_id = self.id.map(|id| id.with("ds_card_hover"));
        let hovered = hover_id.is_some_and(|id| ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false));
        let t = match hover_id {
            Some(id) => ctx.animate_bool_with_time_and_easing(id.with("t"), hovered, if reduce_motion() { 0.0 } else { 0.16 }, ease_out_cubic),
            None => 0.0,
        };
        let fill = c.card.lerp_to_gamma(crate::theme::mix(c.card, c.foreground, 0.03), t);
        let pad = self.size.padding() as i8;
        let frame = Frame::new().fill(fill).corner_radius(r).inner_margin(Margin::same(pad));
        let mut out = elevation::framed(ui, frame, r, &edge(dark, c), add);
        if let Some(id) = self.id {
            let resp = ui.interact(out.response.rect, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            ctx.data_mut(|d| d.insert_temp(hover_id.unwrap_or(id), resp.hovered()));
            if resp.has_focus() && keyboard_focus(&ctx) {
                focus_ring(ui.painter(), resp.rect, r, c.ring);
            }
            out.response = resp;
        }
        out
    }
}
