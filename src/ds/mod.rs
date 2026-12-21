//! The design system's foundations, generated from the web's own sources (scripts/gen-tokens.ts → tokens.rs):
//! color tokens (light/dark), the radius, type and weight scales as the web redefines them, and the spacing unit.
//! `theme::Palette` reads its colors from here; new code takes radii, sizes and weights from here too.

pub mod avatar;
pub mod badge;
pub mod button;
pub mod card;
pub mod checkbox;
pub mod chip;
pub mod collapsible;
pub mod command;
pub mod empty_state;
pub mod dialog;
pub mod elevation;
pub mod float;
pub mod gallery;
pub mod input;
pub mod menu;
pub mod motion;
pub mod popover;
pub mod radio;
pub mod slider;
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

/// `tabular-nums`: `text` laid out with every digit as wide as the widest one, so a count or a time that changes does
/// not shift what is beside it. egui reads no OpenType features (Inter's `tnum`), so each digit sits centred in the
/// widest digit's advance: half the difference before it, half after.
pub fn tabular(painter: &egui::Painter, text: impl Into<String>, font: FontId, color: egui::Color32) -> std::sync::Arc<Galley> {
    let text: String = text.into();
    let widths: Vec<f32> = painter.ctx().fonts_mut(|f| ('0'..='9').map(|d| f.glyph_width(&font, d)).collect());
    let widest = widths.iter().copied().fold(0.0, f32::max);
    let format = egui::text::TextFormat::simple(font, color);
    let mut job = egui::text::LayoutJob::default();
    let (mut run, mut pending) = (String::new(), 0.0);
    for ch in text.chars() {
        let Some(d) = ch.to_digit(10) else {
            run.push(ch);
            continue;
        };
        if !run.is_empty() {
            job.append(&std::mem::take(&mut run), std::mem::take(&mut pending), format.clone());
        }
        let half = (widest - widths[d as usize]) / 2.0;
        job.append(&ch.to_string(), std::mem::take(&mut pending) + half, format.clone());
        pending = half;
    }
    job.append(&run, pending, format);
    painter.layout_job(job)
}

/// A hand-drawn clickable's accessible name (the web's `aria-label`): what VoiceOver, NVDA and Orca read for it. A DS
/// widget names itself, and a tooltip names an unnamed one (tooltip.rs); this is for the rest.
pub fn name(resp: &egui::Response, label: &str) {
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, resp.enabled(), label));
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

#[cfg(test)]
mod tests {
    #[test]
    fn tabular_digits_share_one_width() {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let mut widths = Vec::new();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let font = super::meta();
            for t in ["11 min", "88 min", "10 min"] {
                widths.push(super::tabular(ui.painter(), t, font.clone(), egui::Color32::WHITE).size().x);
            }
            let plain = ui.painter().layout_no_wrap("11 min".into(), font.clone(), egui::Color32::WHITE).size().x;
            let wide = ui.painter().layout_no_wrap("88 min".into(), font, egui::Color32::WHITE).size().x;
            assert!(plain < wide, "Inter's digits are proportional: {plain} vs {wide}");
        });
        out.textures_delta.clear();
        assert!((widths[0] - widths[1]).abs() < 0.01 && (widths[1] - widths[2]).abs() < 0.01, "{widths:?}");
    }
}
