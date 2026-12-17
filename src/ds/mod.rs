//! The design system's foundations, generated from the web's own sources (scripts/gen-tokens.ts → tokens.rs):
//! color tokens (light/dark), the radius, type and weight scales as the web redefines them, and the spacing unit.
//! `theme::Palette` reads its colors from here; new code takes radii, sizes and weights from here too.

pub mod badge;
pub mod button;
pub mod dialog;
pub mod elevation;
pub mod float;
pub mod gallery;
pub mod input;
pub mod menu;
pub mod motion;
pub mod popover;
pub mod select;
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

#[cfg(test)]
mod tests {
    use super::tokens;
    use super::*;
    use sha2::{Digest, Sha256};

    fn hex(b: &[u8]) -> String {
        Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
    }

    /// tokens.rs is what scripts/gen-tokens.ts writes from the vendored sources: a source (or the generator) changed
    /// without regenerating, or tokens.rs was edited by hand, fails here. Fix: `bun scripts/gen-tokens.ts`.
    #[test]
    fn tokens_match_their_sources() {
        let inputs: [(&str, &[u8]); 4] = [
            ("assets/ds/studio-tokens.json", include_bytes!("../../assets/ds/studio-tokens.json")),
            ("assets/ds/tailwind.css", include_bytes!("../../assets/ds/tailwind.css")),
            ("scripts/gen-tokens.ts", include_bytes!("../../scripts/gen-tokens.ts")),
            ("scripts/ds-css.ts", include_bytes!("../../scripts/ds-css.ts")),
        ];
        for ((path, bytes), (gen_path, gen_hash)) in inputs.iter().zip(tokens::SOURCES.iter()) {
            assert_eq!(path, gen_path);
            assert_eq!(&hex(bytes), gen_hash, "{path} changed since tokens.rs was generated: run `bun scripts/gen-tokens.ts`");
        }
        let file = include_str!("tokens.rs");
        let (body, last) = file.trim_end_matches('\n').rsplit_once('\n').unwrap();
        let want = last.strip_prefix("// body-sha256: ").expect("tokens.rs ends with its body-sha256 line");
        assert_eq!(hex(format!("{body}\n").as_bytes()), want, "tokens.rs was edited by hand: run `bun scripts/gen-tokens.ts`");
        let css = std::str::from_utf8(inputs[1].1).unwrap();
        assert!(css.contains(&format!("Studio source digest: {}", tokens::STUDIO_SHA256)));
    }

    /// assets/ds/source.json names the decocms/chat commit the vendored files are from: refreshing one without
    /// recording where it came from fails here. Fix: `bun scripts/web-tokens.ts pull`, which does both.
    #[test]
    fn the_sources_say_which_web_commit_they_are() {
        let source: serde_json::Value = serde_json::from_str(include_str!("../../assets/ds/source.json")).unwrap();
        assert_eq!(source["repo"], "decocms/chat");
        let commit = source["commit"].as_str().unwrap();
        assert!(commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit()), "a full commit: {commit}");
        for (name, bytes) in [
            ("studio-tokens.json", &include_bytes!("../../assets/ds/studio-tokens.json")[..]),
            ("tailwind.css", &include_bytes!("../../assets/ds/tailwind.css")[..]),
        ] {
            assert_eq!(source["files"][name]["sha256"], hex(bytes), "{name} is not the one of {commit}: run `bun scripts/web-tokens.ts pull`");
        }
    }

    /// Code is drawn in the web's font-mono, and the marks CommitMono has never depend on the system's fonts.
    #[test]
    fn code_is_commit_mono() {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        ctx.run_ui(Default::default(), |_| {}).textures_delta.clear();
        let families = ctx.fonts(|f| f.definitions().families.clone());
        assert_eq!(families[&FontFamily::Monospace][0], "commit-mono");
        assert!(families[&FontFamily::Monospace].iter().any(|f| f == "Hack"), "a fallback for what the subset lacks");
        for f in [FontFamily::Proportional, family(500), family(600)] {
            assert!(families[&f].iter().any(|f| f == "commit-mono"), "{f:?}");
        }
        // an advance of 0.6 em (Hack's is 0.602)
        let w = ctx.fonts_mut(|f| f.glyph_width(&FontId::monospace(1000.0), 'm'));
        assert!((w - 600.0).abs() < 0.5, "{w}");
    }

    /// The web's redefinitions this module exists for (web/styles/tailwind.css @theme inline).
    #[test]
    fn web_scales() {
        assert_eq!((weight::REGULAR, weight::MEDIUM, weight::SEMIBOLD, weight::BOLD), (400, 500, 500, 600));
        assert_eq!([radius::SM, radius::MD, radius::LG, radius::XL, radius::XL2], [6.0, 8.0, 10.0, 14.0, 18.0]);
        assert_eq!((radius::CONTROL, radius::SURFACE, radius::BUTTON), (10.0, 16.0, 9999.0));
        assert_eq!((text::XS2.size, text::XS2.line_height), (11.0, 16.0));
        assert_eq!((text::XS.size, text::XS.line_height), (12.0, 16.0));
        assert_eq!((text::SM.size, text::SM.line_height), (14.0, 20.0));
        assert_eq!((BODY, META), (14.0, 12.0));
        assert_eq!((text::BASE.size, text::BASE.line_height), (15.0, 23.0));
        assert_eq!(sp(3.0), 12.0);
        assert_eq!(family(weight::SEMIBOLD), family(weight::MEDIUM));
        assert_ne!(family(weight::BOLD), family(weight::MEDIUM));
        assert_eq!(family(weight::REGULAR), FontFamily::Proportional);
    }
}
