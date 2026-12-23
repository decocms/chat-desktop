//! The count badge (web StateBadge: `h-[18px] min-w-[18px] rounded-full bg-destructive text-[11px]
//! font-mono font-semibold tabular-nums`, decocms/chat#1409: CommitMono, so a thread's "@" has the digits' size and
//! baseline): a true circle for one or two digits, a pill only for "99+", the label centred on
//! its ink (a galley's box carries the font's ascent and descent, so centring the box leaves digits high or low).
//! The rail, the sidebars and the home's tabs all draw this one.

use crate::theme::Palette;
use egui::epaint::Galley;
use egui::{Color32, Painter, Pos2, Rect, pos2, vec2};
use std::sync::Arc;

/// The badge's height (and a circle's width).
pub const SIZE: f32 = 18.0;
/// The rail's, over a 36 pt tile's corner (railBadges.ts RAIL_COUNT: h-4 min-w-4, text-2xs).
pub const SMALL: f32 = 16.0;

/// What a count reads: past 99, "99+".
pub fn label(n: u64) -> String {
    if n > 99 { "99+".into() } else { n.to_string() }
}

/// The box the galley's glyphs actually cover, relative to the galley's origin.
pub fn ink(g: &Galley) -> Rect {
    let mut r = Rect::NOTHING;
    for row in &g.rows {
        for gl in &row.row.glyphs {
            let min = row.pos + gl.pos.to_vec2() + gl.uv_rect.offset;
            r = r.union(Rect::from_min_size(min, gl.uv_rect.size));
        }
    }
    if r.is_positive() { r } else { Rect::from_min_size(Pos2::ZERO, g.size()) }
}

/// Paints `g` with its ink centred on `c` (snapped to the pixel grid: crisp digits).
pub fn galley_centred(painter: &Painter, c: Pos2, g: Arc<Galley>, color: Color32) {
    let at = c - ink(&g).center().to_vec2();
    let ppp = painter.pixels_per_point();
    painter.galley(pos2((at.x * ppp).round() / ppp, (at.y * ppp).round() / ppp), g, color);
}

/// A badge of `text` centred on `c`, `ring` (a 2 px ring of the surface under it) where it overlaps a tile. Its rect.
pub fn paint(painter: &Painter, c: Pos2, text: &str, d: f32, ring: Option<Color32>, p: &Palette) -> Rect {
    let g = super::tabular(painter, text, text_font(d), p.destructive_fg);
    let w = measure(painter, text, d);
    let rect = Rect::from_center_size(c, vec2(w, d));
    if let Some(ring) = ring {
        painter.rect_filled(rect.expand(2.0), d / 2.0 + 2.0, ring);
    }
    painter.rect_filled(rect, d / 2.0, p.destructive);
    // CommitMono has only its 400 (assets/CommitMono.md): the web's font-semibold, drawn twice a pixel apart
    let px = 1.0 / painter.pixels_per_point();
    galley_centred(painter, rect.center(), g.clone(), p.destructive_fg);
    galley_centred(painter, rect.center() + vec2(px, 0.0), g, p.destructive_fg);
    rect
}

/// A count's badge with its right edge at `right`, centred on `cy`.
pub fn count_at_right(painter: &Painter, right: f32, cy: f32, n: u64, ring: Option<Color32>, p: &Palette) -> Rect {
    let text = label(n);
    let w = measure(painter, &text, SIZE);
    paint(painter, pos2(right - w / 2.0, cy), &text, SIZE, ring, p)
}

fn text_font(d: f32) -> egui::FontId {
    egui::FontId::monospace(if d < SIZE { 10.0 } else { 11.0 })
}

/// The width a badge of `text` takes at height `d`: `d` (a circle) up to two characters, else a pill.
pub fn measure(painter: &Painter, text: &str, d: f32) -> f32 {
    if text.chars().count() <= 2 {
        return d;
    }
    let g = super::tabular(painter, text, text_font(d), Color32::WHITE);
    (ink(&g).width() + 10.0).max(d)
}

/// The rail's badge over a tile, its bottom right at `corner`, ringed in `ring`.
pub fn corner(painter: &Painter, corner: Pos2, n: u64, ring: Color32, p: &Palette) -> Rect {
    let text = label(n);
    let w = measure(painter, &text, SMALL);
    paint(painter, corner - vec2(w / 2.0, SMALL / 2.0), &text, SMALL, Some(ring), p)
}

// ---- Badge (web studio/badge.ts, Badge.svelte, BadgeDot.svelte) ----

/// A status, a count or a tag: the same card-white pill with an edge for all (like `Chip`). A tone doesn't paint the
/// pill: it colours a 6 px dot before the text (or the leading icon, when there is one).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Variant {
    #[default]
    Default,
    Muted,
    Success,
    Warning,
    Destructive,
    Agent,
    Info,
    Brand,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Size {
    /// `h-4.5 gap-1 px-1.5 text-[0.6875rem]`.
    Sm,
    /// `h-5.5 px-2 text-xs gap-1.5`.
    #[default]
    Default,
    /// `h-6 px-2.5 text-sm`, its icon 14.
    Lg,
}

/// (height, side padding, gap, text size, icon size).
pub fn metrics(size: Size) -> (f32, f32, f32, f32, f32) {
    match size {
        Size::Sm => (18.0, 6.0, 4.0, 11.0, 12.0),
        Size::Default => (22.0, 8.0, 6.0, 12.0, 12.0),
        Size::Lg => (24.0, 10.0, 6.0, 14.0, 14.0),
    }
}

/// The tone's colour (`--badge-tone`), None for the plain ones.
pub fn tone(v: Variant, c: &super::tokens::Colors) -> Option<Color32> {
    match v {
        Variant::Default | Variant::Muted => None,
        Variant::Success => Some(c.success),
        Variant::Warning => Some(c.warning),
        Variant::Destructive => Some(c.destructive),
        Variant::Agent => Some(c.brand_purple_text),
        Variant::Info => Some(c.notice),
        // `--color-brand-soft`, the lime itself in dark
        Variant::Brand => Some(if c.background == super::tokens::DARK.background { c.brand } else { c.brand_soft }),
    }
}

pub struct Badge {
    text: String,
    variant: Variant,
    size: Size,
    icon: Option<crate::icons::Icon>,
    /// The text's colour in place of `foreground` (web `class="text-…"`, e.g. a thread card's `text-brand-lime-text`).
    text_color: Option<Color32>,
}

impl Badge {
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), variant: Variant::Default, size: Size::Default, icon: None, text_color: None }
    }
    pub fn variant(mut self, v: Variant) -> Self {
        self.variant = v;
        self
    }
    pub fn size(mut self, s: Size) -> Self {
        self.size = s;
        self
    }
    /// The text in `c` (the web's `text-…` class on a Badge).
    pub fn text_color(mut self, c: Color32) -> Self {
        self.text_color = Some(c);
        self
    }
    /// A leading icon, in the tone (it takes the dot's place).
    pub fn icon(mut self, i: crate::icons::Icon) -> Self {
        self.icon = Some(i);
        self
    }
}

impl Badge {
    /// The size it takes (to leave its room before it is added).
    pub fn size_in(&self, painter: &Painter) -> egui::Vec2 {
        let (h, pad, gap, size, icon) = metrics(self.size);
        let g = painter.layout_no_wrap(self.text.clone(), super::font(size, super::weight::MEDIUM), Color32::WHITE);
        let lead = if self.icon.is_some() { icon + gap } else if tone(self.variant, super::colors(painter.ctx())).is_some() { 6.0 + gap } else { 0.0 };
        vec2(pad * 2.0 + lead + g.size().x, h)
    }
}

impl egui::Widget for Badge {
    fn ui(self, ui: &mut egui::Ui) -> egui::Response {
        let ctx = ui.ctx().clone();
        let c = super::colors(&ctx);
        let (h, pad, gap, size, icon) = metrics(self.size);
        let fg = self.text_color.unwrap_or(if self.variant == Variant::Muted { c.muted_foreground } else { c.foreground });
        let tone = tone(self.variant, c);
        let g = ui.painter().layout_no_wrap(self.text.clone(), super::font(size, super::weight::MEDIUM), fg);
        let lead = if self.icon.is_some() { icon + gap } else if tone.is_some() { 6.0 + gap } else { 0.0 };
        let (rect, resp) = ui.allocate_exact_size(vec2(pad * 2.0 + lead + g.size().x, h), egui::Sense::hover());
        let text = self.text.clone();
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &text));
        for s in super::elevation::surface(rect, h / 2.0, c.card, None, &super::elevation::edge(super::is_dark(&ctx), c)) {
            ui.painter().add(s);
        }
        let mut x = rect.left() + pad;
        if let Some(i) = self.icon {
            crate::icons::paint(ui.painter(), Rect::from_center_size(pos2(x + icon / 2.0, rect.center().y), vec2(icon, icon)), i, icon, tone.unwrap_or(fg));
            x += icon + gap;
        } else if let Some(t) = tone {
            dot(ui.painter(), pos2(x + 3.0, rect.center().y), t);
            x += 6.0 + gap;
        }
        ui.painter().galley(pos2(x, rect.center().y - g.size().y / 2.0), g, fg);
        resp
    }
}

/// BadgeDot: the 6 px status dot, centred at `at`.
pub fn dot(painter: &Painter, at: Pos2, color: Color32) {
    painter.circle_filled(at, 3.0, color);
}

#[cfg(test)]
mod badge_tests {
    use super::*;

    #[test]
    fn sizes_and_tones_are_the_webs() {
        assert_eq!(metrics(Size::Sm).0, 18.0);
        assert_eq!(metrics(Size::Default).0, 22.0);
        assert_eq!(metrics(Size::Lg).0, 24.0);
        let c = &crate::ds::tokens::LIGHT;
        assert_eq!(tone(Variant::Default, c), None);
        assert_eq!(tone(Variant::Success, c), Some(c.success));
        assert_eq!(tone(Variant::Agent, c), Some(c.brand_purple_text));
    }
}
