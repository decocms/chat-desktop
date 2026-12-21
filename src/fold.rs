//! A long message folded (web features/chat/MessageFold.svelte): a body taller than 420 px (`max-h-107`, its 8 px
//! padding counted) shows its first 420 px fading out over the last 56 (`mask … calc(100%-3.5rem)`), and a row under
//! it, a hairline each side of a 14 px ⌄, opens it ("Expandir mensagem") over 320 ms (`ease-[.22,.78,.23,1]`, none
//! with reduced motion) and closes it again ("Recolher mensagem", the chevron turned). What the cap hides takes no
//! click (egui's clip). A jump to the message (search, a reply link) opens it first (`vb:message-unfold`).

use crate::ds::{self, motion::reduce_motion};
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::theme::Palette;
use egui::{Color32, CursorIcon, Id, Mesh, Rect, Sense, Shape, Stroke, Ui, UiBuilder, WidgetInfo, WidgetType, pos2, vec2};

/// The cap: `h-107` less the content's `p-1` top and bottom.
pub const CAP: f32 = 420.0;
/// The mask's fade (`3.5rem`).
const FADE: f32 = 56.0;
/// `duration-320`.
const FOLD_SECS: f32 = 0.32;
/// The toggle row (`min-h-7`).
const TOGGLE_H: f32 = 28.0;

/// The web's `cubic-bezier(.22,.78,.23,1)`, solved for x.
fn ease(t: f32) -> f32 {
    let (x1, y1, x2, y2) = (0.22_f32, 0.78_f32, 0.23_f32, 1.0_f32);
    let bez = |a: f32, b: f32, s: f32| 3.0 * a * s * (1.0 - s).powi(2) + 3.0 * b * s * s * (1.0 - s) + s.powi(3);
    let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if bez(x1, x2, mid) < t { lo = mid } else { hi = mid }
    }
    bez(y1, y2, (lo + hi) / 2.0)
}

/// How much of a body `full` tall shows: all of it when it fits; else the cap, opened by `t` (0–1) toward the whole.
pub fn shown(full: f32, t: f32) -> Option<f32> {
    (full > CAP).then(|| CAP + (full - CAP) * t.clamp(0.0, 1.0))
}

/// Draws `add` folded when `enabled` and longer than the cap (its height read last frame), with the toggle row
/// under it. `reveal` opens it (a jump landing on the message).
pub fn fold<R>(ui: &mut Ui, id: Id, enabled: bool, reveal: bool, p: &Palette, add: impl FnOnce(&mut Ui) -> R) -> R {
    if !enabled {
        return add(ui);
    }
    let key = id.with("fold");
    let (mut open, full): (bool, f32) = ui.data(|d| d.get_temp(key)).unwrap_or((false, 0.0));
    open |= reveal;
    let ctx = ui.ctx().clone();
    let t = ctx.animate_bool_with_time_and_easing(key.with("t"), open, if reduce_motion() { 0.0 } else { FOLD_SECS }, ease);
    let cut = shown(full, t).filter(|_| t < 1.0);
    let top = ui.cursor().min;
    let width = ui.available_width();
    let mut child = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(top, vec2(width, 100_000.0))).layout(*ui.layout()));
    if let Some(h) = cut {
        // reaches 4 px to the sides (the web's -m-1 / p-1): a button's ring at the body's edge isn't cut
        let clip = ui.clip_rect().intersect(Rect::from_min_max(pos2(top.x - 4.0, top.y - 4.0), pos2(top.x + width + 4.0, top.y + h)));
        child.set_clip_rect(clip);
    }
    let out = add(&mut child);
    let body = child.min_rect();
    let h = body.height();
    if (h - full).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(key, (open, h)));
        ctx.request_repaint();
    }
    let used = cut.map_or(h, |c| c.min(h));
    ui.allocate_rect(Rect::from_min_size(top, vec2(body.width().max(1.0), used)), Sense::hover());
    if shown(h, t).is_none() {
        if open {
            ui.data_mut(|d| d.insert_temp(key, (false, h)));
        }
        return out;
    }
    // the mask: the last 56 px shown fade out (while it is capped or moving)
    if cut.is_some() {
        let bottom = top.y + used;
        let fade = Rect::from_min_max(pos2(top.x - 4.0, bottom - FADE), pos2(top.x + width + 4.0, bottom));
        let mut mesh = Mesh::default();
        let (clear, bg) = (Color32::TRANSPARENT, p.background);
        mesh.colored_vertex(fade.left_top(), clear);
        mesh.colored_vertex(fade.right_top(), clear);
        mesh.colored_vertex(fade.right_bottom(), bg);
        mesh.colored_vertex(fade.left_bottom(), bg);
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        ui.painter().with_clip_rect(ui.clip_rect()).add(Shape::mesh(mesh));
    }
    // the toggle: a hairline each side of the chevron
    let (row, resp) = ui.allocate_exact_size(vec2(width, TOGGLE_H), Sense::click());
    let label = if open { tr("Recolher mensagem") } else { tr("Expandir mensagem") };
    resp.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, open, label));
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let c = ds::colors(&ctx);
    let ink = if resp.hovered() { p.foreground } else { p.muted_fg };
    let mid = row.center();
    let line = Stroke::new(1.0, c.border);
    ui.painter().hline(row.left()..=mid.x - 15.0, mid.y, line);
    ui.painter().hline(mid.x + 15.0..=row.right(), mid.y, line);
    icons::paint(ui.painter(), Rect::from_center_size(mid, vec2(14.0, 14.0)), if t > 0.5 { Icon::ChevronUp } else { Icon::ChevronDown }, 14.0, ink);
    if resp.has_focus() && ds::elevation::keyboard_focus(&ctx) {
        ds::elevation::focus_ring(ui.painter(), row, ds::radius::CONTROL, c.ring);
    }
    if resp.clicked() {
        open = !open;
    }
    ui.data_mut(|d| d.insert_temp(key, (open, h)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_body_over_the_cap_folds() {
        assert_eq!(shown(CAP, 0.0), None, "420 fits");
        assert_eq!(shown(800.0, 0.0), Some(CAP));
        assert_eq!(shown(800.0, 1.0), Some(800.0));
        assert_eq!(shown(800.0, 0.5), Some(610.0));
    }

    #[test]
    fn the_curve_runs_from_0_to_1() {
        assert!(ease(0.0).abs() < 1e-3 && (ease(1.0) - 1.0).abs() < 1e-3);
        assert!(ease(0.5) > 0.8, "fast out, slow in: most of it in the first half");
    }
}
