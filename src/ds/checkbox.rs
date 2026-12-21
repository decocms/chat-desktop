//! The web's Checkbox (decocms/chat web/lib/studio/Checkbox.svelte, @decocms/ui `Checkbox`): a 16 px box, radius 4, a
//! 1.5 px inset line in `input` (30 % foreground over it on hover), filled with `primary` when checked, the tick drawn
//! along its path in 300 ms (the web's stroke-dash animation), a minus when indeterminate, the focus ring on the keyboard
//! focus, half opacity when disabled. Reduced motion: no animation.

use super::motion::{ease_tw, reduce_motion};
use super::{colors, elevation};
use crate::theme;
use egui::{Color32, CursorIcon, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType, pos2};

/// `size-4`.
pub const SIZE: f32 = 16.0;
/// `rounded-[4px]`.
const RADIUS: f32 = 4.0;
/// The tick's draw (`duration-300`).
const DRAW_SECS: f32 = 0.3;

/// The tick's points in the web's 21 × 21 viewBox (`M5,10.75 L8.5,14.25 L19.4,2.3`), over `rect`; the last one inset
/// to stay in the box (the web's path runs on into the box's outline, drawn in the same colour as the fill).
fn tick(rect: Rect) -> [Pos2; 3] {
    let at = |x: f32, y: f32| pos2(rect.left() + x / 21.0 * rect.width(), rect.top() + y / 21.0 * rect.height());
    [at(5.0, 10.75), at(8.5, 14.25), at(16.0, 6.0)]
}

/// The first `t` (0–1) of the tick's length.
pub fn partial_tick(pts: [Pos2; 3], t: f32) -> Vec<Pos2> {
    let (a, b) = ((pts[1] - pts[0]).length(), (pts[2] - pts[1]).length());
    let len = (a + b) * t.clamp(0.0, 1.0);
    if len <= a {
        vec![pts[0], pts[0] + (pts[1] - pts[0]) * (len / a.max(1e-6))]
    } else {
        vec![pts[0], pts[1], pts[1] + (pts[2] - pts[1]) * ((len - a) / b.max(1e-6))]
    }
}

/// Paints the box in `rect` (16 × 16): `t` the checked amount (0–1), `hover`, `indeterminate`, `invalid`.
pub fn paint(painter: &Painter, rect: Rect, t: f32, hover: bool, indeterminate: bool, invalid: bool, enabled: bool, ctx: &egui::Context) {
    let c = colors(ctx);
    let fade = |col: Color32| if enabled { col } else { col.gamma_multiply(0.5) };
    let line = if invalid { c.destructive } else if hover { theme::mix(c.input, c.foreground, 0.3) } else { c.input };
    let on = t > 0.0 || indeterminate;
    if on {
        painter.rect_filled(rect, RADIUS, fade(c.primary.gamma_multiply(if indeterminate { 1.0 } else { t.min(1.0) })));
    }
    painter.rect_stroke(rect, RADIUS, Stroke::new(1.5, fade(if on && !invalid { c.primary } else { line })), StrokeKind::Inside);
    if indeterminate {
        let y = rect.center().y;
        painter.line_segment([pos2(rect.left() + 4.5, y), pos2(rect.right() - 4.5, y)], Stroke::new(1.5, fade(c.primary_foreground)));
    } else if t > 0.0 {
        painter.add(Shape::line(partial_tick(tick(rect), t), Stroke::new(1.6, fade(c.primary_foreground))));
    }
}

/// How checked the box at `id` is now (0–1): the tick draws in 300 ms, at once with reduced motion.
pub fn amount(ctx: &egui::Context, id: egui::Id, on: bool) -> f32 {
    ctx.animate_bool_with_time_and_easing(id.with("ds_checkbox"), on, if reduce_motion() { 0.0 } else { DRAW_SECS }, ease_tw)
}

/// A checkbox with no label (the row around it names it: `label` is its accessible name). A click (or Space with the
/// focus) flips `checked` and marks it changed.
pub fn checkbox(ui: &mut Ui, checked: &mut bool, label: &str) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::splat(SIZE), Sense::click());
    if resp.clicked() {
        *checked = !*checked;
        resp.mark_changed();
    }
    let on = *checked;
    resp.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), on, label));
    let ctx = ui.ctx().clone();
    let t = ctx.animate_bool_with_time_and_easing(resp.id.with("ds_checkbox"), on, if reduce_motion() { 0.0 } else { DRAW_SECS }, ease_tw);
    paint(ui.painter(), rect, t, resp.hovered(), false, false, ui.is_enabled(), &ctx);
    if resp.has_focus() && elevation::keyboard_focus(&ctx) {
        elevation::focus_ring(ui.painter(), rect, RADIUS, colors(&ctx).ring);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tick_draws_along_its_path() {
        let r = Rect::from_min_size(Pos2::ZERO, Vec2::splat(21.0));
        let pts = tick(r);
        assert_eq!(partial_tick(pts, 0.0), vec![pts[0], pts[0]]);
        assert_eq!(partial_tick(pts, 1.0).len(), 3);
        assert!((partial_tick(pts, 1.0)[2] - pts[2]).length() < 1e-3);
        let half = partial_tick(pts, 0.5);
        assert!(half.last().unwrap().x > pts[1].x, "half way is past the corner: the long stroke is most of it");
    }
}
