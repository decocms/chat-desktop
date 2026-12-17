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
    /// Each kind of agent's tile, mark and name (`--vb-agent-*`), in `Agent`'s order.
    pub agents: [AgentInk; 6],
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

/// One kind of agent's colours: the tile, the mark on it and its name as text.
#[derive(Clone, Copy)]
pub struct AgentInk {
    pub tile: Color32,
    pub mark: Color32,
    pub name: Color32,
}

const fn ink(tile: Color32, mark: Color32, name: Color32) -> AgentInk {
    AgentInk { tile, mark, name }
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
        agents: [
            ink(t.agent_claude, t.agent_claude_foreground, t.agent_claude_text),
            ink(t.agent_codex, t.agent_codex_foreground, t.agent_codex_text),
            ink(t.agent_gemini, t.agent_gemini_foreground, t.agent_gemini_text),
            ink(t.agent_cursor, t.agent_cursor_foreground, t.agent_cursor_text),
            ink(t.agent_copilot, t.agent_copilot_foreground, t.agent_copilot_text),
            ink(t.agent_opencode, t.agent_opencode_foreground, t.agent_opencode_text),
        ],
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

/// The palette of the context's current theme, where the caller has none at hand.
pub fn of(ctx: &egui::Context) -> &'static Palette {
    if crate::ds::is_dark(ctx) { &DARK } else { &LIGHT }
}

/// Which coding agent it is (the web's AgentProvider).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Agent {
    Claude,
    Codex,
    Gemini,
    Cursor,
    Copilot,
    OpenCode,
}

/// The agent behind a `via`, kind or model name: the same rules as web/lib/components/agent.ts `agentProvider`.
pub fn agent(via: &str) -> Agent {
    let v = via.to_lowercase();
    let o_model = || v.split(|c: char| !c.is_alphanumeric() && c != '_').any(|w| matches!(w.as_bytes(), [b'o', b'1'..=b'9']));
    if v.contains("codex") || v.contains("gpt") || v.contains("openai") || o_model() {
        Agent::Codex
    } else if v.contains("gemini") || v.contains("antigravity") || v == "agy" {
        Agent::Gemini
    } else if v.contains("cursor") {
        Agent::Cursor
    } else if v.contains("copilot") {
        Agent::Copilot
    } else if v.contains("opencode") {
        Agent::OpenCode
    } else {
        Agent::Claude
    }
}

/// An agent's mark alone (the web's AGENT_MARKS).
pub fn agent_mark(via: &str) -> &'static str {
    match agent(via) {
        Agent::Claude => "✻",
        Agent::Codex => "◎",
        Agent::Gemini => "✦",
        Agent::Cursor => "▲",
        Agent::Copilot => "◉",
        Agent::OpenCode => "▣",
    }
}

/// An agent's mark, its tile's colour and the mark's colour in the theme of `p` (the web's AGENT_TILES).
pub fn agent_glyph(via: &str, p: &Palette) -> (&'static str, Color32, Color32) {
    let c = p.agents[agent(via) as usize];
    (agent_mark(via), c.tile, c.mark)
}

/// An agent's name as text, in its colour (the web's AGENT_NAMES).
pub fn agent_name(via: &str, p: &Palette) -> Color32 {
    p.agents[agent(via) as usize].name
}

/// `a` moved towards `b` by `t` (0..1): the web's `bg-x/NN` over a known background.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_agents_are_the_webs() {
        // web/lib/components/agent.ts: the kinds, the models and clients older messages carry, and the default
        for (via, mark) in [
            ("claude", "✻"), ("deco-chat CLI", "✻"), ("", "✻"), ("codex-2", "◎"), ("GPT-5", "◎"), ("o3", "◎"), ("openai o1 mini", "◎"),
            ("gemini", "✦"), ("agy", "✦"), ("Antigravity", "✦"), ("cursor", "▲"), ("GitHub Copilot", "◉"), ("opencode", "▣"), ("foo3", "✻"),
        ] {
            assert_eq!(agent_mark(via), mark, "{via}");
        }
    }

    #[test]
    fn an_agent_is_drawn_in_the_themes_colours() {
        let of = |via, p| { let (_, tile, mark) = agent_glyph(via, p); (tile, mark, agent_name(via, p)) };
        // (tile, mark, name) of web/styles/tailwind.css --vb-agent-*, light then dark
        for (via, light, dark) in [
            ("claude", (0xd97757, 0xffffff, 0xa84a25), (0xe07f55, 0xffffff, 0xe07f55)),
            ("codex", (0x111111, 0xffffff, 0x111111), (0xececec, 0x111111, 0xececec)),
            ("gemini", (0x4f7cf0, 0xffffff, 0x2f5fd6), (0x4f7cf0, 0xffffff, 0x7c9ef5)),
            ("cursor", (0x2b2b2b, 0xffffff, 0x2b2b2b), (0xd9d9d9, 0x111111, 0xd9d9d9)),
            ("copilot", (0x6e40c9, 0xffffff, 0x6e40c9), (0x6e40c9, 0xffffff, 0xa283e6)),
            ("opencode", (0x211e1e, 0xffffff, 0x211e1e), (0xf1ecec, 0x211e1e, 0xf1ecec)),
        ] {
            let rgb = |(a, b, c)| (hex(a), hex(b), hex(c));
            assert_eq!(of(via, &LIGHT), rgb(light), "{via}, light");
            assert_eq!(of(via, &DARK), rgb(dark), "{via}, dark");
        }
    }
}
