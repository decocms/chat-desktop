//! The design system's avatar tile (web lib/studio/avatar.ts + AvatarTile.svelte): the size scale with each square's
//! radius, the name's initials on its colour (tint for squares, solid for circles, or muted), the hairline around a
//! picture and the ink ring of a selected one. What a subject shows (a person's face, a room's marble, an agent's mark)
//! is avatar.rs (the web's lib/components/avatar.ts `avatarOf`); this draws the tile they all sit in.

use super::tokens::Colors;
use egui::{Align2, Color32, Painter, Rect, Stroke, StrokeKind};

/// `avatarVariants` size: (side, square radius, initials size). The web's whole scale, some sizes unused here yet.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Xs3,
    Xs2,
    Xs,
    Sm,
    Md,
    Base,
    Lg,
    Chat,
    Xl,
    Xl2,
    Xl3,
}

impl Size {
    /// (`size-*`, the square's `rounded-*`, the initials' `text-*`).
    pub fn metrics(self) -> (f32, f32, f32) {
        match self {
            Size::Xs3 => (12.0, 3.0, 7.0),
            Size::Xs2 => (16.0, 6.0, 9.0),
            Size::Xs => (24.0, 10.0, 10.0),
            Size::Sm => (32.0, 10.0, 12.0),
            Size::Md => (36.0, 11.0, 14.0),
            Size::Base => (40.0, 14.0, 14.0),
            Size::Lg => (48.0, 14.0, 17.0),
            Size::Chat => (56.0, 18.0, 20.0),
            Size::Xl => (64.0, 18.0, 24.0),
            Size::Xl2 => (80.0, 22.0, 31.0),
            Size::Xl3 => (128.0, 36.0, 52.0),
        }
    }

    pub fn side(self) -> f32 {
        self.metrics().0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Circle,
    Square,
}

/// `AvatarTone`: `solid` fills with the brand colour, `tint` with its tint; circles default to solid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Tint,
    Solid,
}

/// The tile's radius for `shape` at `size`.
pub fn radius(shape: Shape, size: Size) -> f32 {
    match shape {
        Shape::Circle => size.side() / 2.0,
        Shape::Square => size.metrics().1,
    }
}

/// `getInitials`: "Ana Souza" → "AS", "Acme" → "A", "" → "?".
pub fn initials(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    let first = words.first().and_then(|w| w.chars().next());
    let last = if words.len() > 1 { words.last().and_then(|w| w.chars().next()) } else { None };
    let s: String = first.into_iter().chain(last).collect::<String>().to_uppercase();
    if s.is_empty() { "?".into() } else { s }
}

/// `getColorFromString`'s pick: JavaScript's `hash = charCode + ((hash << 5) - hash)` over UTF-16 units. Only `<<`
/// truncates to 32 bits; the sum stays a (whole) double, so it is kept in i64 here.
fn pick(input: &str) -> usize {
    let mut hash: i64 = 0;
    for u in input.encode_utf16() {
        hash = u as i64 + ((hash as i32).wrapping_shl(5) as i64 - hash);
    }
    (hash.unsigned_abs() % 4) as usize
}

/// The tile's (fill, ink) for `input` in `tone` (`AVATAR_COLORS`), or `MUTED_COLOR`.
pub fn colors(input: &str, tone: Tone, muted: bool, dark: bool, c: &Colors) -> (Color32, Color32) {
    if muted {
        return (c.muted, c.muted_foreground);
    }
    let brand = [c.brand, c.brand_purple, c.brand_yellow, c.brand_blue];
    let ink_dark = [c.brand_green_dark, c.brand_purple_dark, c.brand_yellow_dark, c.brand_blue_dark];
    let tint = [c.brand_lime_tint, c.brand_purple_tint, c.brand_yellow_tint, c.brand_blue_tint];
    let i = pick(input);
    match tone {
        Tone::Solid => (brand[i], ink_dark[i]),
        // dark: bg-brand-*/20, text-brand-*
        Tone::Tint if dark => (brand[i].gamma_multiply(0.2), brand[i]),
        Tone::Tint => (tint[i], ink_dark[i]),
    }
}

/// The initials tile (AvatarFallback with a string): `name`'s initials, `font-medium`, on its colour.
pub fn paint_initials(painter: &Painter, rect: Rect, shape: Shape, size: Size, name: &str, tone: Option<Tone>, muted: bool) {
    let ctx = painter.ctx();
    let tone = tone.unwrap_or(if shape == Shape::Circle { Tone::Solid } else { Tone::Tint });
    let (fill, ink) = colors(name, tone, muted, super::is_dark(ctx), super::colors(ctx));
    let r = radius(shape, size) * rect.width() / size.side();
    painter.rect_filled(rect, r, fill);
    let text = size.metrics().2 * rect.width() / size.side();
    painter.text(rect.center(), Align2::CENTER_CENTER, initials(name), super::font(text, super::weight::MEDIUM), ink);
}

/// `outline-1 -outline-offset-1 outline-hairline` on a tile showing a picture: a white logo doesn't dissolve into the page.
pub fn hairline(painter: &Painter, rect: Rect, r: f32) {
    let c = super::colors(painter.ctx()).hairline;
    painter.rect_stroke(rect, r, Stroke::new(1.0, c), StrokeKind::Inside);
}

/// `selected`: `outline-2 outline-offset-0 outline-foreground`, an ink ring outside the tile.
pub fn selected_ring(painter: &Painter, rect: Rect, r: f32) {
    let c = super::colors(painter.ctx()).foreground;
    painter.rect_stroke(rect, r, Stroke::new(2.0, c), StrokeKind::Outside);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_as_the_web() {
        assert_eq!(initials("Ana Souza"), "AS");
        assert_eq!(initials("Acme"), "A");
        assert_eq!(initials("  ana  maria souza "), "AS");
        assert_eq!(initials(""), "?");
        assert_eq!(initials("élio"), "É");
    }

    #[test]
    fn colour_pick_matches_javascript() {
        // node: getColorFromString's index for each (Math.abs(hash) % 4)
        for (s, i) in [("chat", 0), ("Ana Souza", 0), ("", 0), ("Produto", 1), ("Bia Teste", 3), ("uma sala com um nome bem comprido", 1)] {
            assert_eq!(pick(s), i, "{s}");
        }
    }

    #[test]
    fn square_radii_follow_the_scale() {
        assert_eq!(radius(Shape::Square, Size::Base), 14.0); // rounded-xl
        assert_eq!(radius(Shape::Square, Size::Xl), 18.0); // rounded-[1.125rem]
        assert_eq!(radius(Shape::Circle, Size::Sm), 16.0);
    }
}
