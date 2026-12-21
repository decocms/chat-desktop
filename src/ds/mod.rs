//! The design system's foundations, generated from the web's own sources (scripts/gen-tokens.ts → tokens.rs):
//! color tokens (light/dark), the radius, type and weight scales as the web redefines them, and the spacing unit.
//! `theme::Palette` reads its colors from here; new code takes radii, sizes and weights from here too.

pub mod badge;
pub mod button;
pub mod checkbox;
pub mod chip;
pub mod collapsible;
pub mod empty_state;
pub mod dialog;
pub mod elevation;
pub mod float;
pub mod gallery;
pub mod input;
pub mod menu;
pub mod motion;
pub mod popover;
pub mod select;
pub mod separator;
pub mod spinner;
pub mod switch;
pub mod tokens;
pub mod tooltip;

use egui::{FontFamily, FontId, Galley, Pos2, pos2};

pub use tokens::{SPACING, radius, text, weight};

/// The egui family for a weight. Inter is embedded at 400, 500 and 600 (the only weights the web uses: its
/// `font-medium` and `font-semibold` are both 500, `font-bold` is 600); anything else snaps to the nearest one.
pub fn family(w: u16) -> FontFamily {
    if w >= 550 {
        FontFamily::Name(SEMIBOLD_FAMILY.into())
    } else if w >= 450 {
        FontFamily::Name(MEDIUM_FAMILY.into())
    } else {
        FontFamily::Proportional
    }
}

/// The app's text size (Rafael's rule, AGENTS.md "Type size"): names, row titles, previews, list labels, menu
/// items, buttons, messages: `text-sm`, 14 px. Other sizes only for the listed exceptions.
pub const BODY: f32 = text::SM.size;
/// Timestamps and metadata (a time, "Online", a count beside a label, an email under a name): `text-xs`, 12 px.
pub const META: f32 = text::XS.size;

/// Body text at weight `w`.
pub fn body(w: u16) -> FontId {
    font(BODY, w)
}

/// Metadata text (regular).
pub fn meta() -> FontId {
    font(META, weight::REGULAR)
}

/// `size` px at weight `w`.
pub fn font(size: f32, w: u16) -> FontId {
    FontId::new(size, family(w))
}

/// Inter Italic at 400 (the web's `italic`; egui's `.italics()` only slants the regular).
pub fn italic(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(ITALIC_FAMILY.into()))
}

/// How far below where egui puts it a galley laid out with a `line_height` must go so its text sits where a browser
/// puts it. egui sets a row's baseline at the font's ascent and leaves all of the leading (`line_height` − the font's
/// own height) below the glyphs; CSS splits it, half above and half below. So a label centred by its galley sat high:
/// 1.5 px in a 32 px button (14/20). Negative when the line is shorter than the font (CSS's negative half-leading),
/// 0 for a galley without a line height. Every DS text drawn at a line height goes through `text_pos` or this.
pub fn half_leading(g: &Galley) -> f32 {
    g.rows.iter().flat_map(|r| r.glyphs.first()).next().map_or(0.0, |gl| (gl.line_height - gl.font_height) / 2.0)
}

/// Where to paint `g` with its line box centred on `center_y` at `x`: the box's middle on the centre, the glyphs in it
/// as CSS places them (`half_leading`). For Inter that centres the capitals' ink.
pub fn text_pos(x: f32, center_y: f32, g: &Galley) -> Pos2 {
    pos2(x, center_y - g.size().y / 2.0 + half_leading(g))
}

/// The color tokens of the context's current theme.
pub fn colors(ctx: &egui::Context) -> &'static tokens::Colors {
    if is_dark(ctx) { &tokens::DARK } else { &tokens::LIGHT }
}

pub fn is_dark(ctx: &egui::Context) -> bool {
    ctx.theme() == egui::Theme::Dark
}

/// Tailwind spacing: `sp(3.0)` = `p-3` = 12 px.
pub const fn sp(n: f32) -> f32 {
    n * SPACING
}

/// Font family names installed by main.rs `install_fonts`.
pub const MEDIUM_FAMILY: &str = "medium";
pub const SEMIBOLD_FAMILY: &str = "semibold";
pub const ITALIC_FAMILY: &str = "italic";
