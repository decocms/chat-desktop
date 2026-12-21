//! The web's Collapsible (decocms/chat web/lib/studio/Collapsible*.svelte over bits-ui): a trigger that opens and
//! closes its content, the content's height animated (`animate-collapsible-down/up`, 200 ms ease-out; a plain toggle
//! with reduced motion). The content is measured the frame it draws, clipped to the height shown while it moves.

use super::motion::{ease_out_cubic, reduce_motion};
use egui::{Id, Rect, Sense, Ui, UiBuilder, pos2, vec2};

/// `duration-200`.
const SECS: f32 = 0.2;

/// Whether the collapsible `id` is open (closed at first, as the web's default).
pub fn is_open(ui: &Ui, id: Id) -> bool {
    ui.data(|d| d.get_temp::<(bool, f32)>(id.with("collapsible"))).is_some_and(|s| s.0)
}

/// Opens or closes it.
pub fn toggle(ui: &Ui, id: Id) {
    let key = id.with("collapsible");
    ui.data_mut(|d| {
        let s: (bool, f32) = d.get_temp(key).unwrap_or((false, 0.0));
        d.insert_temp(key, (!s.0, s.1));
    });
}

/// The height shown for content `full` tall at `t` (0 closed, 1 open).
pub fn shown(full: f32, t: f32) -> f32 {
    full * t.clamp(0.0, 1.0)
}

/// CollapsibleContent: draws `add` while open or moving, its height animated.
pub fn content(ui: &mut Ui, id: Id, add: impl FnOnce(&mut Ui)) {
    let key = id.with("collapsible");
    let (open, full): (bool, f32) = ui.data(|d| d.get_temp(key)).unwrap_or((false, 0.0));
    let t = ui.ctx().animate_bool_with_time_and_easing(key.with("t"), open, if reduce_motion() { 0.0 } else { SECS }, ease_out_cubic);
    if t <= 0.0 {
        return;
    }
    let top = ui.cursor().min;
    let width = ui.available_width();
    let mut child = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(top, vec2(width, 100_000.0))).layout(*ui.layout()));
    // until it is measured, nothing shows (the first frame opens from 0)
    let h_shown = if t < 1.0 { shown(full, t) } else { f32::INFINITY };
    child.set_clip_rect(ui.clip_rect().intersect(Rect::from_min_max(pos2(top.x - 4.0, top.y), pos2(top.x + width + 4.0, top.y + h_shown))));
    add(&mut child);
    let h = child.min_rect().height();
    if (h - full).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(key, (open, h)));
        ui.ctx().request_repaint();
    }
    ui.allocate_rect(Rect::from_min_size(top, vec2(width, h_shown.min(h))), Sense::hover());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_height_follows_the_motion() {
        assert_eq!(shown(120.0, 0.0), 0.0);
        assert_eq!(shown(120.0, 0.5), 60.0);
        assert_eq!(shown(120.0, 1.0), 120.0);
    }
}
