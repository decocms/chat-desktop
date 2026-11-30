//! Colour emoji: egui's fonts draw emoji in monochrome, so the web's shortcode vocabulary (decocms/chat
//! shared/emoji.ts) comes as Twemoji 72×72 PNGs (CC-BY 4.0, assets/emoji/LICENSE.txt), drawn as images:
//! the composer's picker and `:sho` suggestions, and reactions.
// ponytail: only the web's ~126 emoji; an emoji outside them falls back to the font's monochrome glyph.

use egui::{Color32, ColorImage, Context, Rect, TextureHandle, TextureOptions, Ui};
use std::collections::HashMap;
use std::sync::Mutex;

/// (shortcode, emoji, PNG)
pub const EMOJI: &[(&str, &str, &[u8])] = &[
    ("100", "💯", include_bytes!("../assets/emoji/1f4af.png")),
    ("point_up", "☝️", include_bytes!("../assets/emoji/261d.png")),
    ("point_up_2", "👆", include_bytes!("../assets/emoji/1f446.png")),
    ("point_down", "👇", include_bytes!("../assets/emoji/1f447.png")),
    ("point_left", "👈", include_bytes!("../assets/emoji/1f448.png")),
    ("point_right", "👉", include_bytes!("../assets/emoji/1f449.png")),
    ("+1", "👍", include_bytes!("../assets/emoji/1f44d.png")),
    ("thumbsup", "👍", include_bytes!("../assets/emoji/1f44d.png")),
    ("-1", "👎", include_bytes!("../assets/emoji/1f44e.png")),
    ("thumbsdown", "👎", include_bytes!("../assets/emoji/1f44e.png")),
    ("ok_hand", "👌", include_bytes!("../assets/emoji/1f44c.png")),
    ("clap", "👏", include_bytes!("../assets/emoji/1f44f.png")),
    ("pray", "🙏", include_bytes!("../assets/emoji/1f64f.png")),
    ("raised_hands", "🙌", include_bytes!("../assets/emoji/1f64c.png")),
    ("wave", "👋", include_bytes!("../assets/emoji/1f44b.png")),
    ("muscle", "💪", include_bytes!("../assets/emoji/1f4aa.png")),
    ("eyes", "👀", include_bytes!("../assets/emoji/1f440.png")),
    ("fire", "🔥", include_bytes!("../assets/emoji/1f525.png")),
    ("rocket", "🚀", include_bytes!("../assets/emoji/1f680.png")),
    ("tada", "🎉", include_bytes!("../assets/emoji/1f389.png")),
    ("heart", "❤️", include_bytes!("../assets/emoji/2764.png")),
    ("heart_eyes", "😍", include_bytes!("../assets/emoji/1f60d.png")),
    ("smile", "😄", include_bytes!("../assets/emoji/1f604.png")),
    ("smiley", "😃", include_bytes!("../assets/emoji/1f603.png")),
    ("grin", "😁", include_bytes!("../assets/emoji/1f601.png")),
    ("joy", "😂", include_bytes!("../assets/emoji/1f602.png")),
    ("rofl", "🤣", include_bytes!("../assets/emoji/1f923.png")),
    ("laughing", "😆", include_bytes!("../assets/emoji/1f606.png")),
    ("sweat_smile", "😅", include_bytes!("../assets/emoji/1f605.png")),
    ("wink", "😉", include_bytes!("../assets/emoji/1f609.png")),
    ("blush", "😊", include_bytes!("../assets/emoji/1f60a.png")),
    ("slightly_smiling_face", "🙂", include_bytes!("../assets/emoji/1f642.png")),
    ("upside_down_face", "🙃", include_bytes!("../assets/emoji/1f643.png")),
    ("thinking_face", "🤔", include_bytes!("../assets/emoji/1f914.png")),
    ("thinking", "🤔", include_bytes!("../assets/emoji/1f914.png")),
    ("neutral_face", "😐", include_bytes!("../assets/emoji/1f610.png")),
    ("expressionless", "😑", include_bytes!("../assets/emoji/1f611.png")),
    ("unamused", "😒", include_bytes!("../assets/emoji/1f612.png")),
    ("roll_eyes", "🙄", include_bytes!("../assets/emoji/1f644.png")),
    ("face_with_rolling_eyes", "🙄", include_bytes!("../assets/emoji/1f644.png")),
    ("grimacing", "😬", include_bytes!("../assets/emoji/1f62c.png")),
    ("sweat", "😓", include_bytes!("../assets/emoji/1f613.png")),
    ("cry", "😢", include_bytes!("../assets/emoji/1f622.png")),
    ("sob", "😭", include_bytes!("../assets/emoji/1f62d.png")),
    ("scream", "😱", include_bytes!("../assets/emoji/1f631.png")),
    ("rage", "😡", include_bytes!("../assets/emoji/1f621.png")),
    ("angry", "😠", include_bytes!("../assets/emoji/1f620.png")),
    ("sunglasses", "😎", include_bytes!("../assets/emoji/1f60e.png")),
    ("nerd_face", "🤓", include_bytes!("../assets/emoji/1f913.png")),
    ("sleeping", "😴", include_bytes!("../assets/emoji/1f634.png")),
    ("exploding_head", "🤯", include_bytes!("../assets/emoji/1f92f.png")),
    ("partying_face", "🥳", include_bytes!("../assets/emoji/1f973.png")),
    ("shrug", "🤷", include_bytes!("../assets/emoji/1f937.png")),
    ("facepalm", "🤦", include_bytes!("../assets/emoji/1f926.png")),
    ("white_check_mark", "✅", include_bytes!("../assets/emoji/2705.png")),
    ("heavy_check_mark", "✔️", include_bytes!("../assets/emoji/2714.png")),
    ("check", "✔️", include_bytes!("../assets/emoji/2714.png")),
    ("x", "❌", include_bytes!("../assets/emoji/274c.png")),
    ("warning", "⚠️", include_bytes!("../assets/emoji/26a0.png")),
    ("no_entry", "⛔", include_bytes!("../assets/emoji/26d4.png")),
    ("question", "❓", include_bytes!("../assets/emoji/2753.png")),
    ("exclamation", "❗", include_bytes!("../assets/emoji/2757.png")),
    ("bulb", "💡", include_bytes!("../assets/emoji/1f4a1.png")),
    ("memo", "📝", include_bytes!("../assets/emoji/1f4dd.png")),
    ("pushpin", "📌", include_bytes!("../assets/emoji/1f4cc.png")),
    ("link", "🔗", include_bytes!("../assets/emoji/1f517.png")),
    ("lock", "🔒", include_bytes!("../assets/emoji/1f512.png")),
    ("unlock", "🔓", include_bytes!("../assets/emoji/1f513.png")),
    ("key", "🔑", include_bytes!("../assets/emoji/1f511.png")),
    ("bug", "🐛", include_bytes!("../assets/emoji/1f41b.png")),
    ("wrench", "🔧", include_bytes!("../assets/emoji/1f527.png")),
    ("hammer", "🔨", include_bytes!("../assets/emoji/1f528.png")),
    ("gear", "⚙️", include_bytes!("../assets/emoji/2699.png")),
    ("zap", "⚡", include_bytes!("../assets/emoji/26a1.png")),
    ("star", "⭐", include_bytes!("../assets/emoji/2b50.png")),
    ("sparkles", "✨", include_bytes!("../assets/emoji/2728.png")),
    ("boom", "💥", include_bytes!("../assets/emoji/1f4a5.png")),
    ("hourglass", "⌛", include_bytes!("../assets/emoji/231b.png")),
    ("alarm_clock", "⏰", include_bytes!("../assets/emoji/23f0.png")),
    ("calendar", "📅", include_bytes!("../assets/emoji/1f4c5.png")),
    ("chart_with_upwards_trend", "📈", include_bytes!("../assets/emoji/1f4c8.png")),
    ("chart_with_downwards_trend", "📉", include_bytes!("../assets/emoji/1f4c9.png")),
    ("moneybag", "💰", include_bytes!("../assets/emoji/1f4b0.png")),
    ("money_with_wings", "💸", include_bytes!("../assets/emoji/1f4b8.png")),
    ("dart", "🎯", include_bytes!("../assets/emoji/1f3af.png")),
    ("trophy", "🏆", include_bytes!("../assets/emoji/1f3c6.png")),
    ("coffee", "☕", include_bytes!("../assets/emoji/2615.png")),
    ("beer", "🍺", include_bytes!("../assets/emoji/1f37a.png")),
    ("pizza", "🍕", include_bytes!("../assets/emoji/1f355.png")),
    ("see_no_evil", "🙈", include_bytes!("../assets/emoji/1f648.png")),
    ("hugs", "🤗", include_bytes!("../assets/emoji/1f917.png")),
    ("hugging_face", "🤗", include_bytes!("../assets/emoji/1f917.png")),
    ("handshake", "🤝", include_bytes!("../assets/emoji/1f91d.png")),
    ("crossed_fingers", "🤞", include_bytes!("../assets/emoji/1f91e.png")),
    ("writing_hand", "✍️", include_bytes!("../assets/emoji/270d.png")),
    ("skull", "💀", include_bytes!("../assets/emoji/1f480.png")),
    ("ghost", "👻", include_bytes!("../assets/emoji/1f47b.png")),
    ("robot_face", "🤖", include_bytes!("../assets/emoji/1f916.png")),
    ("robot", "🤖", include_bytes!("../assets/emoji/1f916.png")),
    ("brain", "🧠", include_bytes!("../assets/emoji/1f9e0.png")),
    ("speech_balloon", "💬", include_bytes!("../assets/emoji/1f4ac.png")),
    ("mag", "🔍", include_bytes!("../assets/emoji/1f50d.png")),
    ("computer", "💻", include_bytes!("../assets/emoji/1f4bb.png")),
    ("iphone", "📱", include_bytes!("../assets/emoji/1f4f1.png")),
    ("package", "📦", include_bytes!("../assets/emoji/1f4e6.png")),
    ("construction", "🚧", include_bytes!("../assets/emoji/1f6a7.png")),
    ("rotating_light", "🚨", include_bytes!("../assets/emoji/1f6a8.png")),
    ("sos", "🆘", include_bytes!("../assets/emoji/1f198.png")),
    ("green_heart", "💚", include_bytes!("../assets/emoji/1f49a.png")),
    ("blue_heart", "💙", include_bytes!("../assets/emoji/1f499.png")),
    ("purple_heart", "💜", include_bytes!("../assets/emoji/1f49c.png")),
    ("yellow_heart", "💛", include_bytes!("../assets/emoji/1f49b.png")),
    ("broken_heart", "💔", include_bytes!("../assets/emoji/1f494.png")),
    ("dog", "🐶", include_bytes!("../assets/emoji/1f436.png")),
    ("cat", "🐱", include_bytes!("../assets/emoji/1f431.png")),
    ("sun", "☀️", include_bytes!("../assets/emoji/2600.png")),
    ("rainbow", "🌈", include_bytes!("../assets/emoji/1f308.png")),
    ("rain", "🌧️", include_bytes!("../assets/emoji/1f327.png")),
    ("snowflake", "❄️", include_bytes!("../assets/emoji/2744.png")),
    ("earth_americas", "🌎", include_bytes!("../assets/emoji/1f30e.png")),
    ("brazil", "🇧🇷", include_bytes!("../assets/emoji/1f1e7-1f1f7.png")),
    ("flag-br", "🇧🇷", include_bytes!("../assets/emoji/1f1e7-1f1f7.png")),
    ("checkered_flag", "🏁", include_bytes!("../assets/emoji/1f3c1.png")),
    ("arrow_up", "⬆️", include_bytes!("../assets/emoji/2b06.png")),
    ("arrow_down", "⬇️", include_bytes!("../assets/emoji/2b07.png")),
    ("arrow_right", "➡️", include_bytes!("../assets/emoji/27a1.png")),
    ("arrow_left", "⬅️", include_bytes!("../assets/emoji/2b05.png")),
    ("heavy_plus_sign", "➕", include_bytes!("../assets/emoji/2795.png")),
    ("heavy_minus_sign", "➖", include_bytes!("../assets/emoji/2796.png")),
    ("red_circle", "🔴", include_bytes!("../assets/emoji/1f534.png")),
    ("large_green_circle", "🟢", include_bytes!("../assets/emoji/1f7e2.png")),
    ("green_circle", "🟢", include_bytes!("../assets/emoji/1f7e2.png")),
    ("large_yellow_circle", "🟡", include_bytes!("../assets/emoji/1f7e1.png")),
    ("yellow_circle", "🟡", include_bytes!("../assets/emoji/1f7e1.png")),
    ("white_circle", "⚪", include_bytes!("../assets/emoji/26aa.png")),
    ("black_circle", "⚫", include_bytes!("../assets/emoji/26ab.png")),
];

/// The variation selector U+FE0F is optional in typed text: compare without it.
fn bare(s: &str) -> String {
    s.chars().filter(|&c| c != '\u{fe0f}').collect()
}

/// The PNG of this emoji, if it is one of the set.
pub fn png(emoji: &str) -> Option<&'static [u8]> {
    let b = bare(emoji);
    EMOJI.iter().find(|(_, e, _)| bare(e) == b).map(|(_, _, png)| *png)
}

/// One row per emoji (the first shortcode of each), for the picker: all, or those whose shortcodes contain `query`.
pub fn picks(query: &str) -> Vec<(&'static str, &'static str)> {
    let q = query.trim().to_lowercase().replace(':', "");
    let mut out: Vec<(&str, &str)> = vec![];
    for (name, emoji, _) in EMOJI {
        if out.iter().any(|(e, _)| e == emoji) {
            continue;
        }
        if q.is_empty() || EMOJI.iter().any(|(n, e, _)| e == emoji && n.contains(&q)) {
            out.push((emoji, name));
        }
    }
    out
}

/// Slack's `:sho` before the caret (the web's emojiTyped): 2+ of [a-z0-9_+-] after a space, `(` or the start, not
/// closed by a second `:`. Returns where the `:` sits (char index) and up to 8 (emoji, shortcode), names that start
/// with the query first, then the shortest.
pub fn typed(text: &str, caret: usize) -> Option<(usize, Vec<(&'static str, &'static str)>)> {
    let before: Vec<char> = text.chars().take(caret).collect();
    let mut i = before.len();
    while i > 0 && matches!(before[i - 1], 'a'..='z' | '0'..='9' | '_' | '+' | '-') {
        i -= 1;
    }
    let q: String = before[i..].iter().collect();
    if !(2..=40).contains(&q.len()) || i == 0 || before[i - 1] != ':' {
        return None;
    }
    if i >= 2 && !matches!(before[i - 2], ' ' | '\n' | '\t' | '(') {
        return None;
    }
    let mut names: Vec<&(&str, &str, &[u8])> = EMOJI.iter().filter(|(n, _, _)| n.contains(q.as_str())).collect();
    names.sort_by_key(|(n, _, _)| (!n.starts_with(q.as_str()), n.len()));
    let mut items: Vec<(&str, &str)> = vec![];
    for (n, e, _) in names {
        if !items.iter().any(|(x, _)| x == e) && items.len() < 8 {
            items.push((e, n));
        }
    }
    (!items.is_empty()).then_some((i - 1, items))
}

/// PNG/JPEG bytes → an egui image (Twemoji, thumbnails, the file viewer).
pub fn decode(bytes: &[u8]) -> Option<ColorImage> {
    decode_max(bytes, u32::MAX)
}

/// Decoded and shrunk to fit `max` px: a 2880 px screenshot as a full RGBA texture costs ~75 MB (bench/mem.ts).
pub fn decode_max(bytes: &[u8], max: u32) -> Option<ColorImage> {
    let img = image::load_from_memory(bytes).ok()?;
    let img = if img.width() > max || img.height() > max { img.thumbnail(max, max) } else { img };
    let img = img.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, img.as_raw()))
}

static TEXTURES: Mutex<Option<HashMap<&'static str, TextureHandle>>> = Mutex::new(None);

/// The emoji's texture, decoded once.
fn texture(ctx: &Context, emoji: &str) -> Option<TextureHandle> {
    let (_, key, png) = EMOJI.iter().find(|(_, e, _)| bare(e) == bare(emoji))?;
    let mut t = TEXTURES.lock().unwrap_or_else(|e| e.into_inner());
    let map = t.get_or_insert_with(HashMap::new);
    if let Some(h) = map.get(key) {
        return Some(h.clone());
    }
    let h = ctx.load_texture(format!("emoji-{key}"), decode(png)?, TextureOptions::LINEAR);
    map.insert(key, h.clone());
    Some(h)
}

/// Paints the emoji in `rect` (colour when it is one of the set, else the font's glyph).
pub fn paint(ui: &Ui, rect: Rect, emoji: &str) {
    match texture(ui.ctx(), emoji) {
        Some(t) => {
            let uv = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            ui.painter().image(t.id(), rect, uv, Color32::WHITE);
        }
        None => {
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, emoji, egui::FontId::proportional(rect.height() * 0.85), ui.visuals().text_color());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn table_and_lookups() {
        assert!(EMOJI.len() > 100);
        assert!(EMOJI.iter().all(|(_, _, png)| decode(png).is_some_and(|i| i.size == [72, 72])));
        assert!(png("👍").is_some());
        assert!(png("❤").is_some() && png("❤️").is_some()); // with or without U+FE0F
        assert_eq!(picks("").len(), EMOJI.iter().map(|(_, e, _)| e).collect::<std::collections::HashSet<_>>().len());
        assert_eq!(picks("thumbs")[0].0, "👍");
        let (at, items) = typed("oi :thu", 7).unwrap();
        assert_eq!(at, 3);
        assert_eq!(items[0].0, "👍");
        assert!(typed("a:thu", 5).is_none()); // not after a word
        assert!(typed("oi :s", 5).is_none()); // 2+ letters
    }
}
