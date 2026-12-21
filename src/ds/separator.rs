//! The web's Separator (decocms/chat web/lib/studio/Separator.svelte): a 1 px hairline in `border` between groups,
//! across the width (horizontal) or the height (vertical) it is given.

use super::colors;
use egui::{Rect, Response, Sense, Stroke, Ui, vec2};

/// A full-width horizontal hairline (`h-px w-full bg-border`).
pub fn separator(ui: &mut Ui) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    paint(ui.painter(), rect, ui.ctx());
    resp
}

/// The hairline along `rect`: horizontal when it is wider than tall, else vertical.
pub fn paint(painter: &egui::Painter, rect: Rect, ctx: &egui::Context) {
    let c = colors(ctx).border;
    if rect.width() >= rect.height() {
        painter.hline(rect.x_range(), rect.center().y, Stroke::new(1.0, c));
    } else {
        painter.vline(rect.center().x, rect.y_range(), Stroke::new(1.0, c));
    }
}
