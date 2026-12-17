//! The web's Switch (decocms/chat web/lib/studio/Switch.svelte) with its Label: a 32 × 18 pill, `primary` when on,
//! `foreground` at 15 % when off, and a 14 px thumb that slides 14 px. The label (14 px, 500) is 8 px after it and
//! clicks it too.

use super::motion::{COLOR_SECS, ease_tw, reduce_motion};
use super::tokens::Colors;
use super::{colors, elevation, font, half_leading, is_dark, text, weight};
use egui::{Color32, CursorIcon, Rect, Response, Sense, Ui, Vec2, WidgetInfo, WidgetType, pos2, vec2};

/// `h-[1.125rem] w-8`.
pub const SIZE: Vec2 = vec2(32.0, 18.0);
/// `size-3.5`.
pub const THUMB: f32 = 14.0;
/// `gap-2`.
const GAP: f32 = 8.0;

/// The pill's and the thumb's colors.
pub fn look(on: bool, c: &Colors, dark: bool) -> (Color32, Color32) {
    let track = if on { c.primary } else { c.foreground.gamma_multiply(0.15) };
    let thumb = match (dark, on) {
        (false, _) => c.background,
        (true, false) => c.foreground,
        (true, true) => c.primary_foreground,
    };
    (track, thumb)
}

/// The switch and its label; a click on either (or Space/Enter with the focus) flips `on` and marks it changed.
pub fn switch(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let ctx = ui.ctx().clone();
    let (c, dark) = (colors(&ctx), is_dark(&ctx));
    let sm = text::SM;
    let mut job = egui::text::LayoutJob::simple(label.to_owned(), font(sm.size, weight::MEDIUM), c.foreground, (ui.available_width() - SIZE.x - GAP).max(0.0));
    job.sections.iter_mut().for_each(|s| s.format.line_height = Some(sm.line_height));
    let g = (!label.is_empty()).then(|| ui.painter().layout_job(job));
    // a one-line label is `leading-none`: the row is the pill's 18 px
    let lines = g.as_ref().map_or(0.0, |g| if g.rows.len() > 1 { g.size().y } else { 0.0 });
    let size = vec2(SIZE.x + g.as_ref().map_or(0.0, |g| GAP + g.size().x), SIZE.y.max(lines));
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let checked = *on;
    resp.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, checked, label));
    let t = ctx.animate_bool_with_time_and_easing(resp.id.with("ds_switch"), checked, if reduce_motion() { 0.0 } else { COLOR_SECS }, ease_tw);
    let (off_look, on_look) = (look(false, c, dark), look(true, c, dark));
    let pill = Rect::from_min_size(pos2(rect.left(), rect.center().y - SIZE.y / 2.0), SIZE);
    let painter = ui.painter();
    painter.rect_filled(pill, SIZE.y / 2.0, off_look.0.lerp_to_gamma(on_look.0, t));
    let thumb = pos2(pill.left() + 2.0 + THUMB / 2.0 + THUMB * t, pill.center().y);
    painter.circle_filled(thumb, THUMB / 2.0 + 1.0, Color32::from_black_alpha(15));
    painter.circle_filled(thumb, THUMB / 2.0, off_look.1.lerp_to_gamma(on_look.1, t));
    if let Some(g) = g {
        painter.galley(pos2(pill.right() + GAP, rect.center().y - g.size().y / 2.0 + half_leading(&g)), g, c.foreground);
    }
    if resp.has_focus() && elevation::keyboard_focus(&ctx) {
        elevation::focus_ring(painter, pill, SIZE.y / 2.0, c.ring);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ds::tokens::{DARK, LIGHT};

    #[test]
    fn looks() {
        assert_eq!(look(false, &LIGHT, false), (LIGHT.foreground.gamma_multiply(0.15), LIGHT.background));
        assert_eq!(look(true, &LIGHT, false), (LIGHT.primary, LIGHT.background));
        assert_eq!(look(false, &DARK, true), (DARK.foreground.gamma_multiply(0.15), DARK.foreground));
        assert_eq!(look(true, &DARK, true), (DARK.primary, DARK.primary_foreground));
    }
}
