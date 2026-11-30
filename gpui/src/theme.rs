//! Colour tokens, the same values as the egui app's `src/theme.rs` (copied from deco.chat's web/styles/tailwind.css).

use gpui_kit::{Hsla, Rgba, rgb};

#[derive(Clone, Copy)]
pub struct Palette {
    pub background: Hsla,
    pub foreground: Hsla,
    pub card: Hsla,
    pub muted: Hsla,
    pub muted_fg: Hsla,
    pub subtle_fg: Hsla,
    pub accent: Hsla,
    pub border: Hsla,
    pub input: Hsla,
    pub primary: Hsla,
    pub primary_fg: Hsla,
    pub sidebar: Hsla,
    pub sidebar_accent: Hsla,
    pub link: Hsla,
    pub brand: Hsla,
    pub claude_name: Hsla,
    pub edge: Hsla,
    pub success: Hsla,
    pub bad: Hsla,
    pub dark: bool,
}

fn h(v: u32) -> Hsla {
    rgb(v).into()
}

pub fn light() -> Palette {
    Palette {
        background: h(0xfefdfb),
        foreground: h(0x0a0a09),
        card: h(0xfffffd),
        muted: h(0xf5f4f2),
        muted_fg: h(0x676664),
        subtle_fg: h(0xa4a3a1),
        accent: h(0xf5f4f2),
        border: h(0xedecea),
        input: h(0xe4e3e1),
        primary: h(0x0a0a09),
        primary_fg: h(0xffffff),
        sidebar: h(0xfaf9f7),
        sidebar_accent: h(0xedecea),
        link: h(0x216bf2),
        brand: h(0xd0ec1a),
        claude_name: h(0xa84a25),
        edge: h(0xdedddb),
        success: h(0x009a41),
        bad: h(0xc62f30),
        dark: false,
    }
}

pub fn dark() -> Palette {
    Palette {
        background: h(0x101010),
        foreground: h(0xf2f2f2),
        card: h(0x181818),
        muted: h(0x1d1d1d),
        muted_fg: h(0x868686),
        subtle_fg: h(0x636363),
        accent: h(0x242424),
        border: h(0x242424),
        input: h(0x292929),
        primary: h(0xc4c4c4),
        primary_fg: h(0x090909),
        sidebar: h(0x0c0c0c),
        sidebar_accent: h(0x1d1d1d),
        link: h(0x739eff),
        brand: h(0xd0ec1a),
        claude_name: h(0xe07f55),
        edge: h(0x242424),
        success: h(0x006a1e),
        bad: h(0xeb6263),
        dark: true,
    }
}

/// Agent provider from the `via`/model name, same rules as web/lib/components/agent.ts: glyph, tile colour, family.
pub fn agent(via: &str) -> (&'static str, Hsla, &'static str) {
    let v = via.to_lowercase();
    if v.contains("codex") || v.contains("gpt") || v.contains("openai") {
        ("◎", h(0x111111), "codex")
    } else if v.contains("gemini") || v.contains("antigravity") {
        ("✦", h(0x4f7cf0), "gemini")
    } else if v.contains("cursor") {
        ("▲", h(0x2b2b2b), "cursor")
    } else if v.contains("copilot") {
        ("◉", h(0x6e40c9), "copilot")
    } else {
        ("✻", h(0xd97757), "claude")
    }
}

/// A stable colour for a name (fallback faces and room tiles).
pub fn tint(name: &str) -> Hsla {
    const C: [u32; 8] = [0x257de0, 0xf47230, 0x00b894, 0xf2a600, 0xee7fac, 0x008a17, 0x6a4ce2, 0xec4647];
    let n = name.bytes().fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    h(C[(n % 8) as usize])
}

pub fn alpha(c: Hsla, a: f32) -> Hsla {
    let mut c = c;
    c.a = a;
    c
}

#[allow(dead_code)]
pub fn rgba(c: Hsla) -> Rgba {
    c.into()
}
