//! Tokens copied from deco.chat's web/styles/tailwind.css (light :root, dark [data-theme=dark]).

use egui::Color32;

#[derive(Clone, Copy)]
pub struct Palette {
    pub background: Color32,
    pub foreground: Color32,
    pub card: Color32,
    pub muted: Color32,
    pub muted_fg: Color32,
    pub subtle_fg: Color32,
    pub accent: Color32,
    pub border: Color32,
    pub input: Color32,
    pub primary: Color32,
    pub primary_fg: Color32,
    pub sidebar: Color32,
    pub sidebar_accent: Color32,
    pub link: Color32,
    pub brand: Color32,
    pub brand_fg: Color32,
    pub claude_name: Color32,
    /// Chart categorical slots 1-8 (the dataviz reference palette, validated on this surface).
    pub series: [Color32; 8],
    /// Delta text: a good change and a bad one.
    pub good: Color32,
    pub bad: Color32,
    /// The room surface's outline (the web's rounded card over the chrome).
    pub edge: Color32,
    /// The web's green "Marcar feito".
    pub success: Color32,
}

const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

pub const LIGHT: Palette = Palette {
    background: hex(0xfefdfb),
    foreground: hex(0x0a0a09),
    card: hex(0xfffffd),
    muted: hex(0xf5f4f2),
    muted_fg: hex(0x676664),
    subtle_fg: hex(0xa4a3a1),
    accent: hex(0xf5f4f2),
    border: hex(0xedecea),
    input: hex(0xe4e3e1),
    primary: hex(0x0a0a09),
    primary_fg: hex(0xffffff),
    sidebar: hex(0xfaf9f7),
    sidebar_accent: hex(0xedecea),
    link: hex(0x216bf2),
    brand: hex(0xd0ec1a),
    brand_fg: hex(0x07401a),
    claude_name: hex(0xa84a25),
    series: [hex(0x257de0), hex(0xf47230), hex(0x00b894), hex(0xf2a600), hex(0xee7fac), hex(0x008a17), hex(0x6a4ce2), hex(0xec4647)],
    good: hex(0x006c10),
    bad: hex(0xc62f30),
    edge: hex(0xdedddb),
    success: hex(0x009a41),
};

pub const DARK: Palette = Palette {
    background: hex(0x101010),
    foreground: hex(0xf2f2f2),
    card: hex(0x181818),
    muted: hex(0x1d1d1d),
    muted_fg: hex(0x868686),
    subtle_fg: hex(0x636363),
    accent: hex(0x242424),
    border: hex(0x242424),
    input: hex(0x292929),
    primary: hex(0xc4c4c4),
    primary_fg: hex(0x090909),
    sidebar: hex(0x0c0c0c),
    sidebar_accent: hex(0x1d1d1d),
    link: hex(0x739eff),
    brand: hex(0xd0ec1a),
    brand_fg: hex(0x07401a),
    claude_name: hex(0xe07f55),
    series: [hex(0x338ced), hex(0xe76624), hex(0x00a888), hex(0xd28e05), hex(0xe24d8b), hex(0x0aac23), hex(0x9887ef), hex(0xeb6263)],
    good: hex(0x53c556),
    bad: hex(0xeb6263),
    edge: hex(0x242424),
    success: hex(0x006a1e),
};

/// Agent provider from the `via`/model name, same regexes as web/lib/components/agent.ts.
pub fn agent_glyph(via: &str) -> (&'static str, Color32, Color32) {
    let v = via.to_lowercase();
    if v.contains("codex") || v.contains("gpt") || v.contains("openai") {
        ("◎", hex(0x111111), Color32::WHITE)
    } else if v.contains("gemini") || v.contains("antigravity") {
        ("✦", hex(0x4f7cf0), Color32::WHITE)
    } else if v.contains("cursor") {
        ("▲", hex(0x2b2b2b), Color32::WHITE)
    } else if v.contains("copilot") {
        ("◉", hex(0x6e40c9), Color32::WHITE)
    } else {
        ("✻", hex(0xd97757), Color32::WHITE)
    }
}

/// Stable soft colour for a person's initials avatar.
pub fn person_color(key: &str) -> Color32 {
    const SWATCH: [u32; 8] = [
        0x8b5cf6, 0x0ea5e9, 0x10b981, 0xf59e0b, 0xef4444, 0xec4899, 0x6366f1, 0x14b8a6,
    ];
    let h = key.bytes().fold(5381u32, |h, b| h.wrapping_mul(33) ^ b as u32);
    hex(SWATCH[(h % 8) as usize])
}

pub fn initials(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|w| w.chars().find(|c| c.is_alphanumeric()))
        .take(2)
        .flat_map(char::to_uppercase)
        .collect()
}

/// `a` moved towards `b` by `t` (0..1): the web's `bg-x/NN` over a known background.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}
