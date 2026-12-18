//! The web's Select (decocms/chat web/lib/studio/SelectTrigger.svelte, SelectContent, SelectItem), `size="sm"`: a
//! field 32 high that looks like an Input, its choice at the left and a 14 px chevron at the right; it opens the DS
//! menu under it, as wide as the field, the current option marked with a ✓ at the right.

use super::elevation;
use super::input::{Size, fill};
use super::menu::{Dropdown, Item, is_open};
use super::motion::{COLOR_SECS, ease_tw, reduce_motion};
use super::{colors, font, is_dark, radius, text, text_pos, weight};
use crate::icons::{self, Icon};
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{CursorIcon, Id, Rect, Sense, Ui, Vec2, WidgetInfo, WidgetType, pos2, vec2};

/// Rows shown before the menu scrolls.
const ROWS: usize = 10;

/// `shown`: what the field reads; the option chosen this frame comes back.
pub fn select(ui: &mut Ui, id: Id, shown: &str, options: &[String], current: Option<usize>) -> Option<usize> {
    let ctx = ui.ctx().clone();
    let (c, dark) = (colors(&ctx), is_dark(&ctx));
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), Size::Sm.height()), Sense::hover());
    let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, true, shown));
    let t = ctx.animate_bool_with_time_and_easing(id.with("ds_select_hover"), resp.hovered(), if reduce_motion() { 0.0 } else { COLOR_SECS }, ease_tw);
    let bg = fill(c, dark, false, false).lerp_to_gamma(fill(c, dark, true, false), t);
    let painter = ui.painter();
    painter.extend(elevation::surface(rect, radius::CONTROL, bg, None, &elevation::edge(dark, c)));
    let sm = text::SM;
    let mut job = LayoutJob::single_section(shown.to_owned(), TextFormat { font_id: font(sm.size, weight::REGULAR), color: c.foreground, line_height: Some(sm.line_height), ..Default::default() });
    job.wrap = TextWrapping::truncate_at_width((rect.width() - 12.0 - 6.0 - 14.0 - 12.0).max(0.0));
    let g = painter.layout_job(job);
    painter.galley(text_pos(rect.left() + 12.0, rect.center().y, &g), g, c.foreground);
    icons::paint(painter, Rect::from_center_size(pos2(rect.right() - 12.0 - 7.0, rect.center().y), Vec2::splat(14.0)), Icon::ChevronDown, 14.0, c.muted_foreground);
    if resp.has_focus() && elevation::keyboard_focus(&ctx) {
        elevation::focus_ring(painter, rect, radius::CONTROL, c.ring);
    }
    let picked = Dropdown::new(&resp)
        .width(rect.width())
        .show(|m| {
            m.scroll(ROWS, options.len(), |m| {
                let mut picked = None;
                for (i, o) in options.iter().enumerate() {
                    if m.item(Item::new(o.as_str()).current(current == Some(i))).clicked() {
                        picked = Some(i);
                    }
                }
                picked
            })
        })
        .flatten();
    if is_open(&ctx, id) {
        // opened from the keyboard, the field would keep the focus: Enter would close the menu, not choose
        ctx.memory_mut(|m| m.surrender_focus(id));
    }
    picked
}
