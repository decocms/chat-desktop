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
    let g = painter.layout_no_wrap(text.to_owned(), text_font(d), p.destructive_fg);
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
    let g = painter.layout_no_wrap(text.to_owned(), text_font(d), Color32::WHITE);
    (ink(&g).width() + 10.0).max(d)
}

/// The rail's badge over a tile, its bottom right at `corner`, ringed in `ring`.
pub fn corner(painter: &Painter, corner: Pos2, n: u64, ring: Color32, p: &Palette) -> Rect {
    let text = label(n);
    let w = measure(painter, &text, SMALL);
    paint(painter, corner - vec2(w / 2.0, SMALL / 2.0), &text, SMALL, Some(ring), p)
}
