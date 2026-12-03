//! The design system's foundations, generated from the web's own sources (scripts/gen-tokens.ts → tokens.rs):
//! color tokens (light/dark), the radius, type and weight scales as the web redefines them, and the spacing unit.
//! `theme::Palette` reads its colors from here; new code takes radii, sizes and weights from here too.

pub mod tokens;

#[cfg(test)]
mod tests {
    use super::tokens::{self, radius, text, weight};
    use sha2::{Digest, Sha256};

    fn hex(b: &[u8]) -> String {
        Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
    }

    /// tokens.rs is what scripts/gen-tokens.ts writes from the vendored sources: a source (or the generator) changed
    /// without regenerating, or tokens.rs was edited by hand, fails here. Fix: `bun scripts/gen-tokens.ts`.
    #[test]
    fn tokens_match_their_sources() {
        let inputs: [(&str, &[u8]); 3] = [
            ("assets/ds/studio-tokens.json", include_bytes!("../../assets/ds/studio-tokens.json")),
            ("assets/ds/tailwind.css", include_bytes!("../../assets/ds/tailwind.css")),
            ("scripts/gen-tokens.ts", include_bytes!("../../scripts/gen-tokens.ts")),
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

    /// The web's redefinitions this module exists for (web/styles/tailwind.css @theme inline).
    #[test]
    fn web_scales() {
        assert_eq!((weight::REGULAR, weight::MEDIUM, weight::SEMIBOLD, weight::BOLD), (400, 500, 500, 600));
        assert_eq!([radius::SM, radius::MD, radius::LG, radius::XL, radius::XL2], [6.0, 8.0, 10.0, 14.0, 18.0]);
        assert_eq!((radius::CONTROL, radius::SURFACE, radius::BUTTON), (10.0, 16.0, 9999.0));
        assert_eq!((text::XS2.size, text::XS2.line_height), (11.0, 16.0));
        assert_eq!((text::XS.size, text::XS.line_height), (12.0, 16.0));
        assert_eq!((text::SM.size, text::SM.line_height), (14.0, 20.0));
        assert_eq!((text::BASE.size, text::BASE.line_height), (15.0, 23.0));
    }
}
