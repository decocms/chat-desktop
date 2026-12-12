//! The app's palette: the web's color tokens (src/ds/tokens.rs, generated from web/styles/tailwind.css and the Studio
//! tokens) under the names the UI code uses.

use crate::ds::tokens::{self, Colors};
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
    /// The web's `text-warning` (a thread's Fazendo clock) and `text-brand-purple-text` (Em revisão eye).
    pub warning: Color32,
    pub purple_text: Color32,
    /// The web's `bg-secondary` (a private app link's chip).
    pub secondary: Color32,
    /// The red notification number (Count: bg-destructive, text-destructive-foreground).
    pub destructive: Color32,
    pub destructive_fg: Color32,
    /// The web's text-agent-claude (the rail's turning ✻).
    pub agent_claude: Color32,
    /// bg-popover (light #fffffd, dark oklch(22% 0 0)).
    pub popover: Color32,
    /// bg-special: a request's dot and verb in the Inbox's list (Pamela's v2), never a number.
    pub special: Color32,
    /// bg-highlight: a row a briefing button or name points at.
    pub highlight: Color32,
}

const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// The palette from the generated tokens (src/ds/tokens.rs), plus the few colors that are not web tokens.
const fn from_tokens(t: &Colors, good: Color32, bad: Color32, edge: Color32) -> Palette {
    Palette {
        background: t.background,
        foreground: t.foreground,
        card: t.card,
        muted: t.muted,
        muted_fg: t.muted_foreground,
        subtle_fg: t.subtle_foreground,
        accent: t.accent,
        border: t.border,
        input: t.input,
        primary: t.primary,
        primary_fg: t.primary_foreground,
        sidebar: t.sidebar,
        sidebar_accent: t.sidebar_accent,
        link: t.link,
        brand: t.brand,
        claude_name: t.agent_claude_text,
        series: [t.series_1, t.series_2, t.series_3, t.series_4, t.series_5, t.series_6, t.series_7, t.series_8],
        good,
        bad,
        edge,
        success: t.success,
        warning: t.warning,
        purple_text: t.brand_purple_text,
        secondary: t.secondary,
        destructive: t.destructive,
        destructive_fg: t.destructive_foreground,
        agent_claude: t.agent_claude,
        popover: t.popover,
        special: t.special,
        highlight: t.highlight,
    }
}

// good/bad: the dataviz reference's delta text; edge: the room card's outline. Not tokens of the web.
pub const LIGHT: Palette = from_tokens(&tokens::LIGHT, hex(0x006c10), hex(0xc62f30), hex(0xdedddb));
pub const DARK: Palette = from_tokens(&tokens::DARK, hex(0x53c556), hex(0xeb6263), hex(0x242424));

/// Agent provider from the `via`/model name, same regexes as web/lib/components/agent.ts.
pub fn agent_glyph(via: &str) -> (&'static str, Color32, Color32) {
    let v = via.to_lowercase();
    if v.contains("codex") || v.contains("gpt") || v.contains("openai") {
        ("◎", hex(0x111111), Color32::WHITE)
    } else if v.contains("gemini") || v.contains("antigravity") || v == "agy" {
        ("✦", hex(0x4f7cf0), Color32::WHITE)
    } else if v.contains("cursor") {
        ("▲", hex(0x2b2b2b), Color32::WHITE)
    } else if v.contains("copilot") {
        ("◉", hex(0x6e40c9), Color32::WHITE)
    } else {
        ("✻", hex(0xd97757), Color32::WHITE)
    }
}

/// `a` moved towards `b` by `t` (0..1): the web's `bg-x/NN` over a known background.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}
