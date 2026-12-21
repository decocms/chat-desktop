//! The web's EmptyState (decocms/chat web/lib/studio/EmptyState.svelte, empty-state.ts): nothing here yet, nothing
//! matched, or it failed. A column centred (`gap-4 text-center`, `py-16` for a whole view, `py-8` inline): the icon's
//! 40 px tile (`rounded-xl`, its 20 px glyph; `muted` / muted text, or the destructive's 10 % tint and colour for
//! `error`), the title (14/500, foreground) and its description (14, muted) in a 320 px column `gap-1`, then the action
//! (Button `sm`) and whatever the caller adds (PaneEmpty's "Peça pro seu Claude").

use super::button::{Button, Size as ButtonSize};
use super::{colors, radius, weight};
use crate::icons::{self, Icon};
use egui::{Color32, Response, RichText, Sense, Ui, Vec2};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Size {
    /// The whole view is empty (`py-16`).
    #[default]
    Page,
    /// A list inside a card or panel (`py-8`).
    Inline,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Tone {
    #[default]
    Default,
    Error,
}

/// Its vertical padding (`py-16` / `py-8`).
pub fn pad(size: Size) -> f32 {
    match size {
        Size::Page => 64.0,
        Size::Inline => 32.0,
    }
}

/// The tile's (fill, glyph) colours.
pub fn tile_colors(tone: Tone, c: &super::tokens::Colors) -> (Color32, Color32) {
    match tone {
        Tone::Default => (c.muted, c.muted_foreground),
        Tone::Error => (c.destructive.gamma_multiply(0.10), c.destructive),
    }
}

pub struct EmptyState<'a> {
    title: &'a str,
    description: Option<&'a str>,
    icon: Option<Icon>,
    size: Size,
    tone: Tone,
    action: Option<(Option<Icon>, &'a str)>,
}

impl<'a> EmptyState<'a> {
    pub fn new(title: &'a str) -> Self {
        Self { title, description: None, icon: None, size: Size::Page, tone: Tone::Default, action: None }
    }
    pub fn description(mut self, d: &'a str) -> Self {
        self.description = Some(d);
        self
    }
    pub fn icon(mut self, i: Icon) -> Self {
        self.icon = Some(i);
        self
    }
    pub fn size(mut self, s: Size) -> Self {
        self.size = s;
        self
    }
    pub fn tone(mut self, t: Tone) -> Self {
        self.tone = t;
        self
    }
    /// The next step's button (`buttonProps`, size sm), its leading icon if any.
    pub fn action(mut self, icon: Option<Icon>, label: &'a str) -> Self {
        self.action = Some((icon, label));
        self
    }

    /// Draws it; `more` adds under it (`children`, its own 16 px gap-4 first). The action's response, when there is one.
    pub fn show(self, ui: &mut Ui, more: impl FnOnce(&mut Ui)) -> Option<Response> {
        let c = colors(ui.ctx());
        let w = ui.available_width().min(320.0);
        let mut out = None;
        ui.add_space(pad(self.size));
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if let Some(icon) = self.icon {
                let (tile, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                let (fill, ink) = tile_colors(self.tone, c);
                ui.painter().rect_filled(tile, radius::XL, fill);
                icons::paint(ui.painter(), tile, icon, 20.0, ink);
                ui.add_space(16.0);
            }
            let line = |s: &str, w: u16, color: Color32| RichText::new(s).font(super::body(w)).line_height(Some(20.0)).color(color);
            ui.scope(|ui| {
                ui.set_max_width(w + 4.0); // the same words per line as the web's max-w-xs
                ui.label(line(self.title, weight::MEDIUM, c.foreground));
                if let Some(d) = self.description {
                    ui.add_space(4.0);
                    ui.label(line(d, weight::REGULAR, c.muted_foreground));
                }
            });
            if let Some((icon, label)) = self.action {
                ui.add_space(16.0);
                let mut b = Button::new(label).size(ButtonSize::Sm);
                if let Some(i) = icon {
                    b = b.leading(i);
                }
                out = Some(ui.add(b));
            }
            more(ui);
        });
        ui.add_space(pad(self.size));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tones_and_sizes_are_the_webs() {
        assert_eq!((pad(Size::Page), pad(Size::Inline)), (64.0, 32.0));
        let c = &crate::ds::tokens::LIGHT;
        assert_eq!(tile_colors(Tone::Default, c), (c.muted, c.muted_foreground));
        assert_eq!(tile_colors(Tone::Error, c).1, c.destructive);
    }
}
