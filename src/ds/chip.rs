//! The web's Chip (decocms/chat web/lib/studio/Chip.svelte, chip.ts, ported 1:1 from @decocms/ui): a pill on `card`
//! with the edge shadow. `Sm` (24 tall, 8 px sides, gap 6, 12 px muted, 12 px icon) reads as meta; `Lg` (36 tall,
//! 14 px sides, gap 8, 14 px 500 in the foreground, 16 px icon) is the launcher pill. A clickable one (`.sense_click()`)
//! is `accent` on hover, with the pointer and the focus ring.

use super::{colors, elevation, font, is_dark, weight};
use crate::icons::{self, Icon};
use egui::{CursorIcon, Rect, Response, Sense, Ui, Widget, WidgetInfo, WidgetType, pos2, vec2};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Size {
    #[default]
    Sm,
    Lg,
}

/// (height, side padding, gap, text size, icon size).
pub fn metrics(size: Size) -> (f32, f32, f32, f32, f32) {
    match size {
        Size::Sm => (24.0, 8.0, 6.0, 12.0, 12.0),
        Size::Lg => (36.0, 14.0, 8.0, 14.0, 16.0),
    }
}

pub struct Chip {
    text: String,
    icon: Option<Icon>,
    trailing: Option<Icon>,
    size: Size,
    click: bool,
}

impl Chip {
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), icon: None, trailing: None, size: Size::Sm, click: false }
    }
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    /// An icon after the text (a removable chip's ×: the ⇅ menu's active line).
    pub fn trailing(mut self, icon: Icon) -> Self {
        self.trailing = Some(icon);
        self
    }
    pub fn size(mut self, size: Size) -> Self {
        self.size = size;
        self
    }
    /// A button chip (`[button&]:hover:bg-accent`, pointer).
    pub fn sense_click(mut self) -> Self {
        self.click = true;
        self
    }
}

impl Widget for Chip {
    fn ui(self, ui: &mut Ui) -> Response {
        let ctx = ui.ctx().clone();
        let c = colors(&ctx);
        let (h, pad, gap, size, icon) = metrics(self.size);
        let (fg, w) = match self.size {
            Size::Sm => (c.muted_foreground, weight::REGULAR),
            Size::Lg => (c.foreground, weight::MEDIUM),
        };
        let g = ui.painter().layout_no_wrap(self.text.clone(), font(size, w), fg);
        let lead = self.icon.map_or(0.0, |_| icon + gap);
        let trail = self.trailing.map_or(0.0, |_| icon + gap);
        let (rect, resp) = ui.allocate_exact_size(vec2(pad * 2.0 + lead + g.size().x + trail, h), if self.click { Sense::click() } else { Sense::hover() });
        let text = self.text.clone();
        resp.widget_info(|| WidgetInfo::labeled(if self.click { WidgetType::Button } else { WidgetType::Label }, ui.is_enabled(), &text));
        let fill = if self.click && resp.hovered() { c.accent } else { c.card };
        for s in elevation::surface(rect, h / 2.0, fill, None, &elevation::edge(is_dark(&ctx), c)) {
            ui.painter().add(s);
        }
        let mut x = rect.left() + pad;
        if let Some(i) = self.icon {
            icons::paint(ui.painter(), Rect::from_center_size(pos2(x + icon / 2.0, rect.center().y), vec2(icon, icon)), i, icon, fg);
            x += icon + gap;
        }
        let text_w = g.size().x;
        ui.painter().galley(pos2(x, rect.center().y - g.size().y / 2.0), g, fg);
        if let Some(i) = self.trailing {
            let at = x + text_w + gap + icon / 2.0;
            icons::paint(ui.painter(), Rect::from_center_size(pos2(at, rect.center().y), vec2(icon, icon)), i, icon, fg);
        }
        if self.click && resp.has_focus() && elevation::keyboard_focus(&ctx) {
            elevation::focus_ring(ui.painter(), rect, h / 2.0, c.ring);
        }
        if self.click { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_the_webs() {
        assert_eq!(metrics(Size::Sm), (24.0, 8.0, 6.0, 12.0, 12.0));
        assert_eq!(metrics(Size::Lg), (36.0, 14.0, 8.0, 14.0, 16.0));
    }
}
