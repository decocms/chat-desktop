//! The web's Slider (decocms/chat web/lib/studio/Slider.svelte, from @decocms/ui on bits-ui): a 4 px `muted` track
//! (`h-1 rounded-full`), the part up to the value in `primary`, and a 16 px white thumb (`size-4 bg-[#fff]
//! shadow-edge`) that grows to 110 % on hover and while dragged. Its grab target is 40 px (`after:-inset-3`). Keys as
//! Radix: ← ↓ one step down, → ↑ one up, Page Up / Page Down ten, Home / End the ends. Disabled: 50 % and inert. The
//! focus ring is for the keyboard only. One thumb (the web's `value` is an array; the call's volume, its one use,
//! has one).

use super::{colors, elevation, is_dark};
use egui::{CursorIcon, Key, Rect, Response, Sense, Ui, WidgetInfo, pos2, vec2};

/// `size-4`.
pub const THUMB: f32 = 16.0;
/// `h-1`.
pub const TRACK: f32 = 4.0;
/// `py-2` around the thumb: the row's height.
pub const HEIGHT: f32 = THUMB + 16.0;

/// `value` moved by `steps` steps of `step`, snapped to the grid from `min` and kept in `min..=max` (the web's `page`).
pub fn stepped(value: f64, steps: f64, min: f64, max: f64, step: f64) -> f64 {
    let moved = value + steps * step;
    let snapped = ((moved - min) / step).round() * step + min;
    snapped.clamp(min, max)
}

/// The value at `x` on a track from `left` to `right` (the thumb's centre travels the whole track), snapped.
pub fn at(x: f32, left: f32, right: f32, min: f64, max: f64, step: f64) -> f64 {
    let t = ((x - left) / (right - left).max(1.0)).clamp(0.0, 1.0) as f64;
    stepped(min + t * (max - min), 0.0, min, max, step)
}

/// A slider as wide as the space; drags, clicks on the track and keys move `value` (and mark it changed). `label` is
/// the thumb's accessible name (`thumbLabel`).
pub fn slider(ui: &mut Ui, value: &mut f64, min: f64, max: f64, step: f64, enabled: bool, label: &str) -> Response {
    let ctx = ui.ctx().clone();
    let c = colors(&ctx);
    let (rect, mut resp) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), if enabled { Sense::click_and_drag() } else { Sense::hover() });
    let (left, right) = (rect.left() + THUMB / 2.0, rect.right() - THUMB / 2.0);
    let before = *value;
    if enabled {
        if let Some(p) = resp.interact_pointer_pos().filter(|_| resp.dragged() || resp.clicked() || resp.is_pointer_button_down_on()) {
            *value = at(p.x, left, right, min, max, step);
            resp.request_focus();
        }
        if resp.has_focus() {
            let (down, up, pd, pu, home, end) = ui.input(|i| {
                (
                    i.key_pressed(Key::ArrowLeft) || i.key_pressed(Key::ArrowDown),
                    i.key_pressed(Key::ArrowRight) || i.key_pressed(Key::ArrowUp),
                    i.key_pressed(Key::PageDown),
                    i.key_pressed(Key::PageUp),
                    i.key_pressed(Key::Home),
                    i.key_pressed(Key::End),
                )
            });
            let steps = [(down, -1.0), (up, 1.0), (pd, -10.0), (pu, 10.0)].iter().filter(|(k, _)| *k).map(|(_, s)| s).sum::<f64>();
            if steps != 0.0 {
                *value = stepped(*value, steps, min, max, step);
            }
            if home {
                *value = min;
            }
            if end {
                *value = max;
            }
        }
    }
    if *value != before {
        resp.mark_changed();
    }
    let v = *value;
    resp.widget_info(|| WidgetInfo::slider(enabled, v, label));
    let t = (((*value - min) / (max - min).max(f64::EPSILON)) as f32).clamp(0.0, 1.0);
    let painter = ui.painter();
    let dim = |col: egui::Color32| if enabled { col } else { col.gamma_multiply(0.5) };
    let track = Rect::from_min_max(pos2(rect.left(), rect.center().y - TRACK / 2.0), pos2(rect.right(), rect.center().y + TRACK / 2.0));
    painter.rect_filled(track, TRACK / 2.0, dim(c.muted));
    let x = left + (right - left) * t;
    let range = Rect::from_min_max(track.min, pos2(x, track.max.y));
    if range.width() > 0.0 {
        painter.rect_filled(range, TRACK / 2.0, dim(c.primary));
    }
    // the thumb: hover and press scale it to 110 % (150 ms)
    let grow = enabled && (resp.hovered() || resp.dragged());
    let s = ctx.animate_bool_with_time(resp.id.with("ds_slider_grow"), grow, if super::motion::reduce_motion() { 0.0 } else { 0.15 });
    let r = THUMB / 2.0 * (1.0 + 0.1 * s);
    let thumb = Rect::from_center_size(pos2(x, rect.center().y), vec2(r * 2.0, r * 2.0));
    painter.extend(elevation::outer(thumb, r, &elevation::edge(is_dark(&ctx), c)));
    painter.circle_filled(thumb.center(), r, dim(egui::Color32::WHITE));
    if resp.has_focus() && elevation::keyboard_focus(&ctx) {
        elevation::focus_ring(painter, thumb, r, c.ring);
    }
    if enabled {
        let cursor = if resp.dragged() { CursorIcon::Grabbing } else { CursorIcon::Grab };
        resp = resp.on_hover_cursor(cursor);
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_clicks_land_on_the_grid_as_the_web() {
        // Page Up: ten steps, snapped, kept in range (Slider.svelte `page`)
        assert_eq!(stepped(40.0, 10.0, 0.0, 100.0, 1.0), 50.0);
        assert_eq!(stepped(95.0, 10.0, 0.0, 100.0, 1.0), 100.0);
        assert_eq!(stepped(3.0, -10.0, 0.0, 100.0, 1.0), 0.0);
        assert_eq!(stepped(0.3, 1.0, 0.0, 1.0, 0.25), 0.5);
        // a click at a third of the track
        assert_eq!(at(110.0, 10.0, 310.0, 0.0, 100.0, 1.0), 33.0);
        assert_eq!(at(-50.0, 10.0, 310.0, 0.0, 100.0, 5.0), 0.0);
        assert_eq!(at(999.0, 10.0, 310.0, 0.0, 100.0, 5.0), 100.0);
    }
}
