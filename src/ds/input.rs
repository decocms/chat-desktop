//! The web's Input and Textarea (decocms/chat web/lib/studio/input.ts, Input.svelte, Textarea.svelte; spec: chat-ux
//! areas/ds/input.md, textarea.md). No border: the box is `--vb-studio-input-background` (light `card`, dark `input`
//! at 30 %) with `shadow-edge`, radius 10 (`--vb-studio-control-radius`), hover `sidebar`; text 14/20 `foreground`,
//! placeholder `subtle-foreground`, selection `primary` / `primary-foreground`. Focus (any focus: a text field is
//! always `:focus-visible`) = the 2 px `ring` outline 2 px outside. Invalid: `destructive` at 10 % with a 1 px inset
//! `destructive` ring (in place of the edge), and a `destructive` focus outline. Input: 36 high (`sm` 32), padding 12 ×
//! 4 (the text centered); Textarea: from 64 high, padding 12 × 8, grows with its text. Background moves in 150 ms
//! (Tailwind's default curve).
//!
//! Use: `Input::new(&mut s).hint("Pasta").id(id).show(ui)`, `Input::area(&mut s)` for the Textarea.

use super::elevation::{self, focus_ring};
use super::motion::{COLOR_SECS, ease_tw, reduce_motion};
use super::tokens::Colors;
use super::{colors, font, is_dark, radius, text, weight};
use egui::text_edit::TextEditOutput;
use egui::{Color32, Frame, Id, Margin, RichText, Shape, Stroke, StrokeKind, TextEdit, Ui, vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    /// `h-[var(--vb-studio-control-height)]` = 36.
    Default,
    /// `h-8`.
    Sm,
}

impl Size {
    pub fn height(self) -> f32 {
        match self {
            Size::Default => 36.0,
            Size::Sm => 32.0,
        }
    }
}

/// The Textarea's `min-h-16`.
pub const AREA_MIN_H: f32 = 64.0;

/// The box's fill: rest, hovered (or read-only), invalid.
pub fn fill(c: &Colors, dark: bool, hovered: bool, invalid: bool) -> Color32 {
    if invalid {
        c.destructive.gamma_multiply(0.1)
    } else if hovered {
        c.sidebar
    } else if dark {
        c.input.gamma_multiply(0.3)
    } else {
        c.card
    }
}

#[must_use]
pub struct Input<'t> {
    text: &'t mut String,
    hint: String,
    id: Option<Id>,
    size: Size,
    area: bool,
    rows: usize,
    invalid: bool,
    width: Option<f32>,
    pin_focus: bool,
}

impl<'t> Input<'t> {
    /// A one-line Input.
    pub fn new(text: &'t mut String) -> Self {
        Input { text, hint: String::new(), id: None, size: Size::Default, area: false, rows: 2, invalid: false, width: None, pin_focus: false }
    }

    /// A Textarea (from 64 high, growing with its text).
    pub fn area(text: &'t mut String) -> Self {
        Input { area: true, ..Input::new(text) }
    }

    pub fn hint(mut self, h: impl Into<String>) -> Self {
        self.hint = h.into();
        self
    }

    pub fn id(mut self, id: Id) -> Self {
        self.id = Some(id);
        self
    }

    pub fn size(mut self, s: Size) -> Self {
        self.size = s;
        self
    }

    /// A Textarea's starting rows (its height never goes under 64).
    pub fn rows(mut self, n: usize) -> Self {
        self.rows = n;
        self
    }

    /// `aria-invalid`.
    pub fn invalid(mut self, on: bool) -> Self {
        self.invalid = on;
        self
    }

    pub fn width(mut self, w: f32) -> Self {
        self.width = Some(w);
        self
    }

    /// Drawn focused (the gallery).
    pub fn pin_focus(mut self) -> Self {
        self.pin_focus = true;
        self
    }

    pub fn show(self, ui: &mut Ui) -> TextEditOutput {
        let ctx = ui.ctx().clone();
        let (c, dark) = (colors(&ctx), is_dark(&ctx));
        let enabled = ui.is_enabled();
        let bg = ui.painter().add(Shape::Noop);
        let sm = text::SM;
        // one line: the font's own row centred in the control (egui's row is shorter than the CSS line-height, so
        // padding by `line_height` left the text high)
        let row_h = ui.fonts_mut(|f| f.row_height(&font(sm.size, weight::REGULAR)));
        let pad_y = if self.area { 8.0 } else { ((self.size.height() - row_h) / 2.0).round().max(0.0) };
        let width = self.width.unwrap_or_else(|| ui.available_width());
        let out = ui.scope(|ui| {
            let v = ui.visuals_mut();
            v.selection.bg_fill = c.primary;
            v.selection.stroke = Stroke::new(1.0, c.primary_foreground);
            v.text_cursor.stroke = Stroke::new(1.5, c.foreground);
            v.override_text_color = Some(if enabled { c.foreground } else { c.subtle_foreground });
            let hint = RichText::new(self.hint.clone()).color(c.subtle_foreground).font(font(sm.size, weight::REGULAR));
            let frame = Frame::NONE.inner_margin(Margin::symmetric(12, pad_y as i8));
            let mut te = if self.area {
                TextEdit::multiline(self.text).desired_rows(self.rows).min_size(vec2(0.0, AREA_MIN_H))
            } else {
                TextEdit::singleline(self.text).min_size(vec2(0.0, self.size.height()))
            };
            te = te.hint_text(hint).font(font(sm.size, weight::REGULAR)).frame(frame).desired_width(width); // the outer width (egui counts the margin in it): `w-full`
            if let Some(id) = self.id {
                te = te.id(id);
            }
            te.show(ui)
        });
        let out = out.inner;
        let rect = out.response.rect;
        let hovered = enabled && out.response.hovered();
        let t = ctx.animate_bool_with_time_and_easing(out.response.id.with("ds_input_hover"), hovered, if reduce_motion() { 0.0 } else { COLOR_SECS }, ease_tw);
        let f = fill(c, dark, false, self.invalid).lerp_to_gamma(fill(c, dark, true, self.invalid), if self.invalid { 0.0 } else { t });
        let r = radius::CONTROL;
        let shapes = if self.invalid {
            vec![
                Shape::rect_filled(rect, r, f),
                Shape::Rect(egui::epaint::RectShape::stroke(rect, r, Stroke::new(1.0, c.destructive), StrokeKind::Inside)),
            ]
        } else {
            elevation::surface(rect, r, f, None, &elevation::edge(dark, c))
        };
        ui.painter().set(bg, Shape::Vec(shapes));
        if out.response.has_focus() || self.pin_focus {
            focus_ring(ui.painter(), rect, r, if self.invalid { c.destructive } else { c.ring });
        }
        out
    }
}

/// The web's Label (`text-sm leading-none font-medium`) with the field's `gap-2` (8) under it.
pub fn label(ui: &mut Ui, text: &str) {
    label_gap(ui, text, 8.0);
}

/// The same with `gap` under it.
pub fn label_gap(ui: &mut Ui, text: &str, gap: f32) {
    let c = colors(ui.ctx());
    let g = ui.painter().layout_no_wrap(text.to_owned(), font(text::SM.size, weight::MEDIUM), c.foreground);
    let (r, _) = ui.allocate_exact_size(vec2(g.size().x, text::SM.size), egui::Sense::hover());
    ui.painter().galley(egui::pos2(r.left(), r.center().y - g.size().y / 2.0), g, c.foreground);
    ui.add_space(gap);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ds::tokens::{DARK, LIGHT};

    #[test]
    fn sizes_and_fills() {
        assert_eq!((Size::Default.height(), Size::Sm.height(), AREA_MIN_H), (36.0, 32.0, 64.0));
        assert_eq!(fill(&LIGHT, false, false, false), LIGHT.card);
        assert_eq!(fill(&DARK, true, false, false), DARK.input.gamma_multiply(0.3));
        assert_eq!(fill(&LIGHT, false, true, false), LIGHT.sidebar);
        assert_eq!(fill(&LIGHT, false, true, true), LIGHT.destructive.gamma_multiply(0.1));
        assert_eq!(radius::CONTROL, 10.0);
    }
}
