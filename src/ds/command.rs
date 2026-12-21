//! The design system's Command (web lib/studio/command.ts and Command*.svelte): a list you filter by typing. Its parts,
//! as the web's: the input with its search icon over a line (`CommandInput`, `CommandDialog`'s h-12), a group's heading
//! (`CommandGroup`: px-2 py-1.5 text-xs medium muted), an item (`commandItemVariants`: min-h-8 rounded-sm px-2 py-1.5
//! gap-2 text-sm, the selected one on `accent`; size lg: min-h-11 rounded-lg px-2.5 py-2 gap-3), the empty line
//! (`CommandEmpty`: px-4 py-4 centred text-sm muted), the separator and a shortcut (`CommandShortcut`: xs muted
//! tracking-widest, at the end). The caller keeps the query, the selection and the keys.

use crate::icons::{self, Icon};
use egui::{Align, Frame, Layout, Rect, Response, Sense, Stroke, Ui, UiBuilder, pos2, vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Size {
    #[default]
    Default,
    /// `size="lg"`: rows with a face and two lines (the forward picker).
    Lg,
}

impl Size {
    /// (min height, side padding, gap, the selection's radius).
    pub fn metrics(self) -> (f32, f32, f32, f32) {
        match self {
            Size::Default => (32.0, 8.0, 8.0, super::radius::SM),
            Size::Lg => (44.0, 10.0, 12.0, super::radius::LG),
        }
    }
}

/// `CommandDialog`'s input: h-12, the search icon (16, muted) at px-3, the field, a line under it. The field's
/// response (focus it, read `changed`).
pub fn input(ui: &mut Ui, w: f32, text: &mut String, id: egui::Id, hint: &str) -> Response {
    let c = super::colors(ui.ctx());
    let (head, _) = ui.allocate_exact_size(vec2(w, 48.0), Sense::hover());
    icons::paint(ui.painter(), Rect::from_center_size(pos2(head.left() + 12.0 + 8.0, head.center().y), egui::Vec2::splat(16.0)), Icon::Search, 16.0, c.muted_foreground);
    let field = Rect::from_min_max(pos2(head.left() + 12.0 + 16.0 + 8.0, head.top()), pos2(head.right() - 12.0, head.bottom()));
    let mut fui = ui.new_child(UiBuilder::new().max_rect(field).layout(Layout::left_to_right(Align::Center)));
    fui.visuals_mut().weak_text_color = Some(c.muted_foreground);
    let body = super::body(super::weight::REGULAR);
    let edit = fui.add(
        egui::TextEdit::singleline(text)
            .id(id)
            .hint_text(egui::RichText::new(hint).font(body.clone()))
            .font(body)
            .frame(Frame::NONE)
            .desired_width(field.width()),
    );
    ui.painter().hline(head.x_range(), head.bottom(), Stroke::new(1.0, c.border));
    edit
}

/// A group's heading (`[data-command-group-heading]`), inside the group's p-1.
pub fn heading(ui: &mut Ui, w: f32, text: &str) -> Rect {
    let c = super::colors(ui.ctx());
    let (h, _) = ui.allocate_exact_size(vec2(w, 28.0), Sense::hover());
    let g = ui.painter().layout_no_wrap(text.into(), super::font(super::text::XS.size, super::weight::MEDIUM), c.muted_foreground);
    ui.painter().galley(super::text_pos(h.left() + 4.0 + 8.0, h.center().y, &g), g, c.muted_foreground);
    h
}

/// An item's box, `h` tall (at least the size's min), inside the group's p-1: the response and the content box (after
/// its padding). `selected`: the keyboard's row (or the pointer's) on `accent`.
pub fn item(ui: &mut Ui, w: f32, h: f32, size: Size, selected: bool, sense: Sense) -> (Response, Rect) {
    let (min_h, pad, _, r) = size.metrics();
    let (row, resp) = ui.allocate_exact_size(vec2(w, h.max(min_h)), sense);
    let inner = row.shrink2(vec2(4.0, 0.0));
    if selected {
        ui.painter().rect_filled(inner, r, super::colors(ui.ctx()).accent);
    }
    (resp, inner.shrink2(vec2(pad, 0.0)))
}

/// `CommandEmpty`: px-4 py-4, centred, text-sm muted.
pub fn empty(ui: &mut Ui, w: f32, text: &str) -> Rect {
    let c = super::colors(ui.ctx());
    let g = ui.painter().layout(text.into(), super::body(super::weight::REGULAR), c.muted_foreground, w - 32.0);
    let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y + 32.0), Sense::hover());
    ui.painter().galley(pos2(r.center().x - g.size().x / 2.0, r.top() + 16.0), g, c.muted_foreground);
    r
}

/// `CommandSeparator`: a 1 px border line, edge to edge (-mx-1 of the group's p-1).
#[allow(dead_code)]
pub fn separator(ui: &mut Ui, w: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, super::colors(ui.ctx()).border);
}

/// `CommandShortcut`: the keys at the item's end (xs, muted, tracking-widest).
#[allow(dead_code)]
pub fn shortcut(ui: &Ui, inner: Rect, keys: &str) -> Rect {
    let c = super::colors(ui.ctx());
    let mut job = egui::text::LayoutJob::default();
    let f = egui::text::TextFormat { font_id: super::font(super::text::XS.size, super::weight::REGULAR), color: c.muted_foreground, extra_letter_spacing: 0.1 * super::text::XS.size, ..Default::default() };
    job.append(keys, 0.0, f);
    let g = ui.painter().layout_job(job);
    let at = pos2(inner.right() - g.size().x, inner.center().y - g.size().y / 2.0);
    let r = Rect::from_min_size(at, g.size());
    ui.painter().galley(at, g, c.muted_foreground);
    r
}
