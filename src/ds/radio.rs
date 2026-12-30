//! The design system's RadioGroup item (web lib/studio/RadioGroupItem.svelte): a 16 px circle, a 1.5 px `input` ring
//! (30 % toward the foreground on hover); checked, filled `primary` with a 6 px `primary-foreground` dot that grows in
//! (200 ms, the web's overshoot). Its label beside it, both one click target, as `<Label>` around the item.

use super::motion::reduce_motion;
use super::{colors, elevation, font, text, weight};
use egui::{Id, Response, Sense, Stroke, Ui, WidgetInfo, WidgetType, pos2, vec2};

/// One option: true when it was picked this frame.
pub fn item(ui: &mut Ui, id: Id, checked: bool, label: &str, enabled: bool) -> Response {
    let c = colors(ui.ctx());
    let g = ui.painter().layout(label.to_owned(), font(text::SM.size, weight::REGULAR), c.foreground, (ui.available_width() - 24.0).max(40.0));
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y.max(20.0)), Sense::hover());
    let resp = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, enabled, checked, label));
    let circle = egui::Rect::from_center_size(pos2(rect.left() + 8.0, rect.center().y), vec2(16.0, 16.0));
    let painter = ui.painter();
    let a = if enabled { 1.0 } else { 0.5 };
    let ring = if resp.hovered() && enabled { c.foreground.gamma_multiply(0.3).blend(c.input) } else { c.input };
    let t = ui.ctx().animate_bool_with_time(id.with("radio"), checked, if reduce_motion() { 0.0 } else { 0.2 });
    if checked {
        painter.circle_filled(circle.center(), 8.0, c.primary.gamma_multiply(a));
    } else {
        painter.circle_stroke(circle.center(), 7.25, Stroke::new(1.5, ring.gamma_multiply(a)));
    }
    if t > 0.0 {
        painter.circle_filled(circle.center(), 3.0 * t, c.primary_foreground.gamma_multiply(a));
    }
    if resp.has_focus() && elevation::keyboard_focus(ui.ctx()) {
        elevation::focus_ring(painter, circle, 8.0, c.ring);
    }
    painter.galley(pos2(circle.right() + 8.0, rect.center().y - g.size().y / 2.0), g, c.foreground.gamma_multiply(a));
    resp.on_hover_cursor(if enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::NotAllowed })
}
