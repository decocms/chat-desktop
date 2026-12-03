//! Colour emoji: egui's fonts draw emoji in monochrome, so every emoji is a Twemoji 72×72 PNG (CC-BY 4.0,
//! assets/emoji/LICENSE.txt; all of Twemoji packed in assets/emoji/twemoji.bin by scripts/twemoji.sh), drawn as
//! an image: the picker, suggestions and reactions directly (`paint`), and all text through `install`'s end-of-pass
//! hook, which swaps each emoji glyph of every painted galley for its image.

use egui::epaint::{Shape, TextShape};
use egui::layers::ShapeIdx;
use egui::text::Galley;
use egui::{Color32, ColorImage, Context, Rect, TextureHandle, TextureId, TextureOptions, Ui, pos2, vec2};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, Weak};

/// (shortcode, emoji): the web's shortcode vocabulary (decocms/chat shared/emoji.ts).
pub const EMOJI: &[(&str, &str)] = &[
    ("100", "💯"),
    ("point_up", "☝️"),
    ("point_up_2", "👆"),
    ("point_down", "👇"),
    ("point_left", "👈"),
    ("point_right", "👉"),
    ("+1", "👍"),
    ("thumbsup", "👍"),
    ("-1", "👎"),
    ("thumbsdown", "👎"),
    ("ok_hand", "👌"),
    ("clap", "👏"),
    ("pray", "🙏"),
    ("raised_hands", "🙌"),
    ("wave", "👋"),
    ("muscle", "💪"),
    ("eyes", "👀"),
    ("fire", "🔥"),
    ("rocket", "🚀"),
    ("tada", "🎉"),
    ("heart", "❤️"),
    ("heart_eyes", "😍"),
    ("smile", "😄"),
    ("smiley", "😃"),
    ("grin", "😁"),
    ("joy", "😂"),
    ("rofl", "🤣"),
    ("laughing", "😆"),
    ("sweat_smile", "😅"),
    ("wink", "😉"),
    ("blush", "😊"),
    ("slightly_smiling_face", "🙂"),
    ("upside_down_face", "🙃"),
    ("thinking_face", "🤔"),
    ("thinking", "🤔"),
    ("neutral_face", "😐"),
    ("expressionless", "😑"),
    ("unamused", "😒"),
    ("roll_eyes", "🙄"),
    ("face_with_rolling_eyes", "🙄"),
    ("grimacing", "😬"),
    ("sweat", "😓"),
    ("cry", "😢"),
    ("sob", "😭"),
    ("scream", "😱"),
    ("rage", "😡"),
    ("angry", "😠"),
    ("sunglasses", "😎"),
    ("nerd_face", "🤓"),
    ("sleeping", "😴"),
    ("exploding_head", "🤯"),
    ("partying_face", "🥳"),
    ("shrug", "🤷"),
    ("facepalm", "🤦"),
    ("white_check_mark", "✅"),
    ("heavy_check_mark", "✔️"),
    ("check", "✔️"),
    ("x", "❌"),
    ("warning", "⚠️"),
    ("no_entry", "⛔"),
    ("question", "❓"),
    ("exclamation", "❗"),
    ("bulb", "💡"),
    ("memo", "📝"),
    ("pushpin", "📌"),
    ("link", "🔗"),
    ("lock", "🔒"),
    ("unlock", "🔓"),
    ("key", "🔑"),
    ("bug", "🐛"),
    ("wrench", "🔧"),
    ("hammer", "🔨"),
    ("gear", "⚙️"),
    ("zap", "⚡"),
    ("star", "⭐"),
    ("sparkles", "✨"),
    ("boom", "💥"),
    ("hourglass", "⌛"),
    ("alarm_clock", "⏰"),
    ("calendar", "📅"),
    ("chart_with_upwards_trend", "📈"),
    ("chart_with_downwards_trend", "📉"),
    ("moneybag", "💰"),
    ("money_with_wings", "💸"),
    ("dart", "🎯"),
    ("trophy", "🏆"),
    ("coffee", "☕"),
    ("beer", "🍺"),
    ("pizza", "🍕"),
    ("see_no_evil", "🙈"),
    ("hugs", "🤗"),
    ("hugging_face", "🤗"),
    ("handshake", "🤝"),
    ("crossed_fingers", "🤞"),
    ("writing_hand", "✍️"),
    ("skull", "💀"),
    ("ghost", "👻"),
    ("robot_face", "🤖"),
    ("robot", "🤖"),
    ("brain", "🧠"),
    ("speech_balloon", "💬"),
    ("mag", "🔍"),
    ("computer", "💻"),
    ("iphone", "📱"),
    ("package", "📦"),
    ("construction", "🚧"),
    ("rotating_light", "🚨"),
    ("sos", "🆘"),
    ("green_heart", "💚"),
    ("blue_heart", "💙"),
    ("purple_heart", "💜"),
    ("yellow_heart", "💛"),
    ("broken_heart", "💔"),
    ("dog", "🐶"),
    ("cat", "🐱"),
    ("sun", "☀️"),
    ("rainbow", "🌈"),
    ("rain", "🌧️"),
    ("snowflake", "❄️"),
    ("earth_americas", "🌎"),
    ("brazil", "🇧🇷"),
    ("flag-br", "🇧🇷"),
    ("checkered_flag", "🏁"),
    ("arrow_up", "⬆️"),
    ("arrow_down", "⬇️"),
    ("arrow_right", "➡️"),
    ("arrow_left", "⬅️"),
    ("heavy_plus_sign", "➕"),
    ("heavy_minus_sign", "➖"),
    ("red_circle", "🔴"),
    ("large_green_circle", "🟢"),
    ("green_circle", "🟢"),
    ("large_yellow_circle", "🟡"),
    ("yellow_circle", "🟡"),
    ("white_circle", "⚪"),
    ("black_circle", "⚫"),
];

/// The PNG of this emoji (all of `emoji` is one, U+FE0F optional), if Twemoji has it.
pub fn png(emoji: &str) -> Option<&'static [u8]> {
    whole(emoji).map(|id| set().pngs[id as usize])
}

/// Twemoji, indexed: codepoints → id, id → PNG.
struct Set {
    ids: HashMap<Vec<u32>, u32>,
    pngs: Vec<&'static [u8]>,
    longest: usize,
}

fn set() -> &'static Set {
    static SET: OnceLock<Set> = OnceLock::new();
    SET.get_or_init(|| {
        static BLOB: &[u8] = include_bytes!("../assets/emoji/twemoji.bin");
        let n = u32::from_le_bytes(BLOB[..4].try_into().unwrap()) as usize;
        let (index, mut data) = (std::str::from_utf8(&BLOB[4..4 + n]).unwrap_or(""), &BLOB[4 + n..]);
        let mut s = Set { ids: HashMap::new(), pngs: vec![], longest: 0 };
        for line in index.lines() {
            let Some((name, len)) = line.split_once(' ') else { continue };
            let Ok(len) = len.parse::<usize>() else { continue };
            let Some((png, rest)) = data.split_at_checked(len) else { break };
            data = rest;
            let cps: Vec<u32> = name.split('-').filter_map(|h| u32::from_str_radix(h, 16).ok()).collect();
            s.longest = s.longest.max(cps.len());
            s.ids.insert(cps, s.pngs.len() as u32);
            s.pngs.push(png);
        }
        s
    })
}

/// Text-style symbols that draw as emoji even without U+FE0F (Unicode's Emoji_Presentation below U+1F000).
/// Every other symbol below U+1F000 (↗ ▶ ☑ © …, the UI's glyphs) needs the U+FE0F, as in a browser.
const PRESENTATION: &[(u32, u32)] = &[
    (0x231A, 0x231B), (0x23E9, 0x23EC), (0x23F0, 0x23F0), (0x23F3, 0x23F3), (0x25FD, 0x25FE), (0x2614, 0x2615),
    (0x2648, 0x2653), (0x267F, 0x267F), (0x2693, 0x2693), (0x26A1, 0x26A1), (0x26AA, 0x26AB), (0x26BD, 0x26BE),
    (0x26C4, 0x26C5), (0x26CE, 0x26CE), (0x26D4, 0x26D4), (0x26EA, 0x26EA), (0x26F2, 0x26F3), (0x26F5, 0x26F5),
    (0x26FA, 0x26FA), (0x26FD, 0x26FD), (0x2705, 0x2705), (0x270A, 0x270B), (0x2728, 0x2728), (0x274C, 0x274C),
    (0x274E, 0x274E), (0x2753, 0x2755), (0x2757, 0x2757), (0x2795, 0x2797), (0x27B0, 0x27B0), (0x27BF, 0x27BF),
    (0x2B1B, 0x2B1C), (0x2B50, 0x2B50), (0x2B55, 0x2B55),
];

/// The emoji starting at `chars[i]`, the longest Twemoji has: (its id, how many chars it takes, a U+FE0F after it
/// too). In `text`, a text-style symbol alone is not one.
fn at(chars: &[char], i: usize, text: bool) -> Option<(u32, usize)> {
    let c = chars[i] as u32;
    // emoji start at U+203C ‼, or are a keycap (# * 0-9), © or ®
    if c < 0x203C && !matches!(chars[i], '#' | '*' | '0'..='9' | '©' | '®') {
        return None;
    }
    let s = set();
    let end = chars.len().min(i + s.longest + 4);
    let mut cps: Vec<u32> = Vec::with_capacity(end - i);
    for j in (i + 1..=end).rev() {
        let raw = &chars[i..j];
        cps.clear();
        cps.extend(raw.iter().map(|&c| c as u32));
        let id = s.ids.get(&cps).or_else(|| {
            cps.retain(|&c| c != 0xFE0F);
            s.ids.get(&cps)
        });
        let Some(&id) = id else { continue };
        let fe0f = raw.contains(&'\u{fe0f}') || chars.get(j) == Some(&'\u{fe0f}');
        // one text-style symbol alone stays text
        if text && cps.len() == 1 && c < 0x1F000 && !fe0f && !PRESENTATION.iter().any(|&(a, b)| (a..=b).contains(&c)) {
            return None;
        }
        return Some((id, j - i + usize::from(chars.get(j) == Some(&'\u{fe0f}'))));
    }
    None
}

/// The emoji of `chars`: (first char, chars taken, id).
pub fn runs(chars: &[char]) -> Vec<(usize, usize, u32)> {
    let mut out = vec![];
    let mut i = 0;
    while i < chars.len() {
        match at(chars, i, true) {
            Some((id, n)) => {
                out.push((i, n, id));
                i += n;
            }
            None => i += 1,
        }
    }
    out
}

/// How many emoji `text` is (1–3), or 0 when it holds anything else or more than three (web chat/jumboEmoji.ts:
/// whitespace between them is fine; a flag, a skin tone or a ZWJ family is one).
pub fn jumbo_count(text: &str) -> usize {
    let chars: Vec<char> = text.chars().collect();
    // three ZWJ families with skin tones are ~30 chars; anything far longer is not 1–3 emoji
    if text.trim().is_empty() || chars.len() > 64 {
        return 0;
    }
    let mut covered = vec![false; chars.len()];
    let mut count = 0;
    for (i, n, _) in runs(&chars) {
        // a text-style symbol (©, a digit) never runs alone in `runs`, but a keycap or a pictograph does
        covered[i..i + n].iter_mut().for_each(|c| *c = true);
        count += 1;
    }
    let rest_is_space = chars.iter().zip(&covered).all(|(c, &cov)| cov || c.is_whitespace() || *c == '\u{fe0f}');
    if rest_is_space && count <= 3 { count } else { 0 }
}

/// The id when all of `s` is one emoji.
fn whole(s: &str) -> Option<u32> {
    let chars: Vec<char> = s.trim().chars().collect();
    (!chars.is_empty()).then(|| at(&chars, 0, false)).flatten().filter(|&(_, n)| n == chars.len()).map(|(id, _)| id)
}

/// One row per emoji (the first shortcode of each), for the picker: all, or those whose shortcodes contain `query`.
pub fn picks(query: &str) -> Vec<(&'static str, &'static str)> {
    let q = query.trim().to_lowercase().replace(':', "");
    let mut out: Vec<(&str, &str)> = vec![];
    for (name, emoji) in EMOJI {
        if out.iter().any(|(e, _)| e == emoji) {
            continue;
        }
        if q.is_empty() || EMOJI.iter().any(|(n, e)| e == emoji && n.contains(&q)) {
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
    let mut names: Vec<&(&str, &str)> = EMOJI.iter().filter(|(n, _)| n.contains(q.as_str())).collect();
    names.sort_by_key(|(n, _)| (!n.starts_with(q.as_str()), n.len()));
    let mut items: Vec<(&str, &str)> = vec![];
    for (n, e) in names {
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

static TEXTURES: Mutex<Option<HashMap<u32, TextureHandle>>> = Mutex::new(None);

/// The emoji's texture, decoded on first use (mipmapped: 72 px drawn at 14 to 44 px).
fn texture(ctx: &Context, id: u32) -> Option<TextureId> {
    let mut t = TEXTURES.lock().unwrap_or_else(|e| e.into_inner());
    let map = t.get_or_insert_with(HashMap::new);
    if let Some(h) = map.get(&id) {
        return Some(h.id());
    }
    let opts = TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..TextureOptions::LINEAR };
    let h = ctx.load_texture(format!("emoji-{id}"), decode(set().pngs[id as usize])?, opts);
    let tid = h.id();
    map.insert(id, h);
    Some(tid)
}

const UV: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));

/// Paints the emoji in `rect` (colour when Twemoji has it, else the font's glyph).
pub fn paint(ui: &Ui, rect: Rect, emoji: &str) {
    match whole(emoji).and_then(|id| texture(ui.ctx(), id)) {
        Some(t) => {
            ui.painter().image(t, rect, UV, Color32::WHITE);
        }
        None => {
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, emoji, egui::FontId::proportional(rect.height() * 0.85), ui.visuals().text_color());
        }
    }
}

/// A galley with its emoji glyphs collapsed, and the images to draw in their place (galley coordinates, emoji id).
type Swapped = Option<(Arc<Galley>, Vec<(Rect, u32)>)>;

/// UTF-8 of every emoji (and of U+FE0F, U+20E3) has a byte from 0xE2 up: text without one is left alone.
fn maybe(text: &str) -> bool {
    text.bytes().any(|b| b >= 0xE2)
}

/// The emoji of `galley`: each one's glyphs collapse to a point (positions, not colours: selection and
/// override colours rewrite those) and its image takes their place, the font's size, on the text's baseline.
/// A sequence the font has no ligature for (👨‍👩‍👧, 🇧🇷: a glyph per part) takes one emoji's width, the rest of its
/// row moves left by the difference. None when it has no emoji Twemoji has.
// ponytail: wrapping, cursor and selection keep the font's widths, so after such a sequence they sit a little
// right of the drawn text; give egui real glyphs for them (a font with the ligatures) if that shows.
fn swap(galley: &Galley) -> Swapped {
    if !maybe(&galley.job.text) {
        return None;
    }
    // egui's glyphs are one per char (but a `\n` ending a row), yet a glyph's `chr` is its shaping cluster's first
    // char: the chars come from the text
    let text: Vec<char> = galley.job.text.chars().collect();
    let mut start = 0;
    let mut out = galley.clone();
    let mut images = vec![];
    for placed in &mut out.rows {
        let count = placed.row.glyphs.len();
        let chars = &text[start.min(text.len())..(start + count).min(text.len())];
        start += count + usize::from(placed.ends_with_newline);
        let runs = runs(chars);
        if runs.is_empty() || chars.len() != count {
            continue;
        }
        let at = placed.pos.to_vec2();
        let row = Arc::make_mut(&mut placed.row);
        let glyph_vertices = row.visuals.glyph_vertex_range.clone();
        // each glyph's 4 vertices (none for a blank)
        let quad = |g: &egui::epaint::text::Glyph| {
            let v = g.first_vertex as usize;
            (!g.uv_rect.is_nothing() && glyph_vertices.contains(&v)).then(|| v..(v + 4).min(glyph_vertices.end))
        };
        // glyphs `from..to` move left by `shift`
        let slide = |row: &mut egui::epaint::text::Row, from: usize, to: usize, shift: f32| {
            for k in from..to {
                let g = &mut row.glyphs[k];
                g.pos.x -= shift;
                if let Some(q) = quad(g) {
                    row.visuals.mesh.vertices[q].iter_mut().for_each(|v| v.pos.x -= shift);
                }
            }
        };
        let mut shift = 0.0;
        let mut moved = 0;
        for (i, n, id) in runs {
            if shift != 0.0 {
                slide(row, moved, i, shift);
            }
            let (first, last) = (&row.glyphs[i], &row.glyphs[i + n - 1]);
            let span = last.pos.x + last.advance_width - first.pos.x;
            // the font's size: egui's row height is 1.21× it for Inter
            // ponytail: Hack (code spans) gets a size off by a few %; read the section's FontId if it shows
            let size = first.font_height / 1.21;
            let side = size * 1.1;
            // one emoji's width; a narrow text glyph (the 1 of 1️⃣, a symbol font's ❤) widens to the image's
            let width = first.advance_width.min(span);
            let width = if width < side * 0.8 { side } else { width };
            // the text's baseline: egui centres a fallback face (Noto, Menlo) in the line, off the primary font's baseline
            let same = |g: &&egui::epaint::text::Glyph| g.font_face_ascent == g.font_ascent && g.font_height == first.font_height;
            let baseline = row.glyphs.iter().find(same).map_or_else(
                || first.pos.y - first.font_face_ascent - 0.5 * (first.font_height - first.font_face_height) + first.font_ascent,
                |g| g.pos.y,
            );
            let center = pos2(first.pos.x - shift + width / 2.0, baseline - size * 0.32);
            images.push((Rect::from_center_size(center + at, vec2(side, side)), id));
            for k in i..i + n {
                if let Some(q) = quad(&row.glyphs[k]) {
                    let p = row.visuals.mesh.vertices[q.start].pos;
                    row.visuals.mesh.vertices[q].iter_mut().for_each(|v| v.pos = p);
                }
            }
            moved = i + n;
            shift += (span - width).round(); // whole points keep the glyphs on the pixel grid
        }
        if shift != 0.0 {
            slide(row, moved, count, shift);
        }
    }
    (!images.is_empty()).then(|| (Arc::new(out), images))
}

type Cache = HashMap<usize, (Weak<Galley>, Swapped)>;

/// Galleys already swapped, by address: egui keeps a galley while its text is drawn, so most frames only look up.
static SWAPPED: Mutex<Option<Cache>> = Mutex::new(None);

/// Each text shape with emoji in `shape` becomes its swapped galley and the images over it, in place.
fn colour(ctx: &Context, shape: &mut Shape, cache: &mut Cache) {
    match shape {
        Shape::Vec(shapes) => shapes.iter_mut().for_each(|s| colour(ctx, s, cache)),
        Shape::Text(text) if text.angle == 0.0 && maybe(&text.galley.job.text) => {
            let key = Arc::as_ptr(&text.galley) as usize;
            let swapped = match cache.get(&key).filter(|(w, _)| w.strong_count() > 0) {
                Some((_, s)) => s.clone(),
                None => {
                    let s = swap(&text.galley);
                    cache.insert(key, (Arc::downgrade(&text.galley), s.clone()));
                    s
                }
            };
            let Some((galley, images)) = swapped else { return };
            let tint = Color32::WHITE.gamma_multiply(text.opacity_factor);
            let mut shapes = vec![Shape::Text(TextShape { galley, ..text.clone() })];
            shapes.extend(images.iter().filter_map(|&(r, id)| Some(Shape::image(texture(ctx, id)?, r.translate(text.pos.to_vec2()), UV, tint))));
            *shape = Shape::Vec(shapes);
        }
        _ => {}
    }
}

fn has_text(shape: &Shape) -> bool {
    match shape {
        Shape::Vec(s) => s.iter().any(has_text),
        Shape::Text(t) => maybe(&t.galley.job.text),
        _ => false,
    }
}

/// Every emoji of every text in colour: at the end of each pass the text shapes that may hold emoji are taken out
/// of their layers, swapped (`colour`) and put back where they were (same layer, same order, same clip).
pub fn install(ctx: &Context) {
    ctx.on_end_pass(
        "emoji",
        Arc::new(|ui| {
            let ctx = ui.ctx();
            let mut layers: Vec<egui::LayerId> = ctx.memory(|m| m.layer_ids().collect());
            // the background and the DS tooltips' layer (painted, not an Area: memory may not list it)
            for layer in [egui::LayerId::background(), crate::ds::tooltip::layer()] {
                if !layers.contains(&layer) {
                    layers.push(layer);
                }
            }
            // out under the graphics lock; textures load through the context, so outside it
            let mut taken = vec![];
            ctx.graphics_mut(|g| {
                for &layer in &layers {
                    let Some(list) = g.get_mut(layer) else { continue };
                    for i in 0..list.next_idx().0 {
                        list.mutate_shape(ShapeIdx(i), |c| {
                            if has_text(&c.shape) {
                                taken.push((layer, i, c.clip_rect, std::mem::replace(&mut c.shape, Shape::Noop)));
                            }
                        });
                    }
                }
            });
            if taken.is_empty() {
                return;
            }
            {
                let mut c = SWAPPED.lock().unwrap_or_else(|e| e.into_inner());
                let cache = c.get_or_insert_with(HashMap::new);
                cache.retain(|_, (w, _)| w.strong_count() > 0);
                for (_, _, _, shape) in &mut taken {
                    colour(ctx, shape, cache);
                }
            }
            ctx.graphics_mut(|g| {
                for (layer, i, clip, shape) in taken {
                    if let Some(list) = g.get_mut(layer) {
                        list.set(ShapeIdx(i), clip, shape);
                    }
                }
            });
        }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn table_and_lookups() {
        assert!(EMOJI.len() > 100);
        assert!(EMOJI.iter().all(|(_, e)| png(e).and_then(decode).is_some_and(|i| i.size == [72, 72])));
        assert!(png("👍").is_some());
        assert!(png("❤").is_some() && png("❤️").is_some()); // with or without U+FE0F
        assert_eq!(picks("").len(), EMOJI.iter().map(|(_, e)| e).collect::<std::collections::HashSet<_>>().len());
        assert_eq!(picks("thumbs")[0].0, "👍");
        let (at, items) = typed("oi :thu", 7).unwrap();
        assert_eq!(at, 3);
        assert_eq!(items[0].0, "👍");
        assert!(typed("a:thu", 5).is_none()); // not after a word
        assert!(typed("oi :s", 5).is_none()); // 2+ letters
    }

    fn id(hex: &str) -> u32 {
        let cps: Vec<u32> = hex.split('-').map(|h| u32::from_str_radix(h, 16).unwrap()).collect();
        set().ids[&cps]
    }

    #[test]
    fn runs_take_whole_sequences() {
        let chars: Vec<char> = "a 🦸 🫠 🚀 👍🏽 👨‍👩‍👧 🇧🇷 1️⃣ ❤️ ↗ ▶ ☑ © ✓ ⏰".chars().collect();
        let got: Vec<u32> = runs(&chars).into_iter().map(|(_, _, id)| id).collect();
        let want = ["1f9b8", "1fae0", "1f680", "1f44d-1f3fd", "1f468-200d-1f469-200d-1f467", "1f1e7-1f1f7", "31-20e3", "2764", "23f0"];
        assert_eq!(got, want.map(id)); // the UI's text symbols (↗ ▶ ☑ © ✓) stay text
    }

    /// One frame with `text` in a 14 pt label, through `install`: the shapes drawn.
    fn frame(text: &str) -> Vec<egui::epaint::ClippedShape> {
        let ctx = Context::default();
        crate::install_fonts(&ctx);
        install(&ctx);
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 400.0))), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| {
            ui.label(egui::RichText::new(text).size(14.0));
        });
        out.textures_delta.clear();
        out.shapes
    }

    #[test]
    fn text_emoji_draw_as_images() {
        let shapes = frame("oi 🦸 🫠 🚀 👍🏽 👨‍👩‍👧 🇧🇷 1️⃣ ❤️ ✅ fim");
        let (text, images) = shapes
            .iter()
            .find_map(|c| match &c.shape {
                Shape::Vec(v) => match v.as_slice() {
                    [Shape::Text(t), rest @ ..] => Some((t.clone(), rest.to_vec())),
                    _ => None,
                },
                _ => None,
            })
            .expect("the label became text + images");
        assert_eq!(images.len(), 9, "every emoji is an image, none fell back to the glyph");
        let top = images[0].visual_bounding_rect().top();
        assert!(images.iter().all(|i| (i.visual_bounding_rect().top() - top).abs() < 0.01), "one line, whichever font had the glyph");
        let row = &text.galley.rows[0];
        let baseline = row.pos.y + row.row.glyphs[0].pos.y;
        for img in &images {
            assert!(matches!(img, Shape::Mesh(m) if m.texture_id != egui::TextureId::default()), "an image: {img:?}");
            let r = img.visual_bounding_rect().translate(-text.pos.to_vec2());
            assert!((14.5..=16.5).contains(&r.width()), "{r:?}"); // 14 pt text: ~15.5 pt emoji
            assert!(r.bottom() > baseline && r.bottom() < baseline + 5.0, "on the baseline: {r:?} {baseline}");
        }
        // 👨‍👩‍👧 (three glyphs in the font) takes one emoji's width: 🇧🇷 follows a space later
        let gap = images[5].visual_bounding_rect().left() - images[4].visual_bounding_rect().right();
        assert!((2.0..8.0).contains(&gap), "{gap}");
        // the emoji glyphs collapsed to nothing, the letters kept theirs
        let mesh = &row.row.visuals.mesh;
        let width = |g: &egui::epaint::text::Glyph| {
            let v = g.first_vertex as usize;
            mesh.vertices[v + 1].pos.x - mesh.vertices[v].pos.x
        };
        assert!(width(&row.row.glyphs[0]) > 0.0);
        assert_eq!(width(&row.row.glyphs[3]), 0.0); // 🦸
        // text without emoji stays a plain text shape
        assert!(frame("sem emoji ↗ ✓").iter().all(|c| !matches!(c.shape, Shape::Vec(_))));
    }
}
