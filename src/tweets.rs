//! Posts on X that a message links to, and their cards (web features/link-preview/tweets.ts, TweetCard.svelte): under
//! the message, the author (32 px round photo, the name, "@handle · date"), "Abrir no X", the text and the media, on a
//! `secondary-hover` card (`rounded-2xl p-3 space-y-2`, at most 448 wide). At most two per message. The server reads
//! each post from X's public embed data (GET /api/tweets/:id), asked once per id; a rate limit or a network failure
//! is asked again later. Nothing shows until the post arrives, nor when X has none: the link in the message stays.
//! A video or a GIF shows its still frame (no player in this app yet); a click there opens the post.

use crate::ds::{self, weight};
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::theme::Palette;
use egui::{ColorImage, Context, CornerRadius, Rect, Sense, TextureHandle, TextureOptions, Ui, Vec2, pos2, vec2};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// At most this many cards under one message.
pub const MAX_TWEETS: usize = 2;
/// `max-w-md`.
const MAX_W: f32 = 448.0;

/// The ids of the posts on X that `text` links to, in order, without repeats (tweets.ts STATUS: http(s), www./mobile.,
/// x.com or twitter.com, a handle or `i`/`i/web`, /status or /statuses, the id's digits).
pub fn ids(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("http") {
        let s = &rest[at..];
        rest = &rest[at + 4..];
        let Some(s) = s.strip_prefix("https://").or_else(|| s.strip_prefix("http://")) else { continue };
        let s = s.strip_prefix("www.").or_else(|| s.strip_prefix("mobile.")).unwrap_or(s);
        let Some(s) = s.strip_prefix("x.com/").or_else(|| s.strip_prefix("twitter.com/")) else { continue };
        let s = if let Some(t) = s.strip_prefix("i/web/") {
            t
        } else {
            let handle = s.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').count();
            if handle == 0 || handle > 15 || s.as_bytes().get(handle) != Some(&b'/') {
                continue;
            }
            &s[handle + 1..]
        };
        let Some(s) = s.strip_prefix("statuses/").or_else(|| s.strip_prefix("status/")) else { continue };
        let id: String = s.chars().take_while(char::is_ascii_digit).take(20).collect();
        if !id.is_empty() && !out.contains(&id) {
            out.push(id);
            if out.len() >= MAX_TWEETS {
                break;
            }
        }
    }
    out
}

/// shared/schemas.ts TweetResult.
#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Tweet {
    pub id: String,
    pub url: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub ts: i64,
    pub author: Author,
    #[serde(default)]
    pub media: Vec<Media>,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Author {
    pub name: String,
    pub handle: String,
    #[serde(default)]
    pub avatar: String,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Media {
    /// photo, video or gif.
    pub kind: String,
    pub url: String,
    #[serde(default)]
    pub poster: Option<String>,
    #[serde(default)]
    pub width: f32,
    #[serde(default)]
    pub height: f32,
}

/// "21 de dez. de 2026" / "Dec 21, 2026" (toLocaleDateString, day numeric, month short, year numeric).
pub fn date(ms: i64, en: bool) -> String {
    use chrono::{Datelike, TimeZone};
    let Some(t) = chrono::Local.timestamp_millis_opt(ms).single() else { return String::new() };
    const PT: [&str; 12] = ["jan.", "fev.", "mar.", "abr.", "mai.", "jun.", "jul.", "ago.", "set.", "out.", "nov.", "dez."];
    const EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let m = t.month0() as usize;
    if en { format!("{} {}, {}", EN[m], t.day(), t.year()) } else { format!("{} de {} de {}", t.day(), PT[m], t.year()) }
}

// ---- loading ----

enum Post {
    Fetching,
    Done(Option<Tweet>),
    /// A rate limit or the network: asked again after a minute.
    Failed(Instant),
}

enum Pic {
    Fetching,
    Decoded(ColorImage),
    Ready(TextureHandle),
    Failed,
}

enum Job {
    Post(String),
    Pic(String),
}

static POSTS: Mutex<Option<HashMap<String, Post>>> = Mutex::new(None);
static PICS: Mutex<Option<HashMap<String, Pic>>> = Mutex::new(None);
static QUEUE: OnceLock<Mutex<Sender<(Job, Context)>>> = OnceLock::new();

fn ask(job: Job, ctx: &Context) {
    let q = QUEUE.get_or_init(|| {
        let (tx, rx) = channel::<(Job, Context)>();
        std::thread::spawn(move || {
            for (job, ctx) in rx {
                match job {
                    Job::Post(id) => {
                        let got = crate::person::saved(&crate::jobs::origin(), |p| p.get(&format!("/api/tweets/{id}")));
                        let slot = match got {
                            Ok(v) => Post::Done(serde_json::from_value::<Tweet>(v).ok()),
                            Err(e) if format!("{e:#}").contains("429") => Post::Failed(Instant::now()),
                            Err(e) if format!("{e:#}").contains("404") => Post::Done(None),
                            Err(_) => Post::Failed(Instant::now()),
                        };
                        POSTS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(id, slot);
                    }
                    Job::Pic(url) => {
                        // X's own CDN, as the web's <img referrerpolicy=no-referrer>: no session
                        let bytes = crate::person::http().and_then(|c| Ok(c.get(&url).send()?.error_for_status()?.bytes()?.to_vec()));
                        let slot = bytes.ok().and_then(|b| crate::emoji::decode_max(&b, 900)).map_or(Pic::Failed, Pic::Decoded);
                        PICS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(url, slot);
                    }
                }
                ctx.request_repaint();
            }
        });
        Mutex::new(tx)
    });
    let _ = q.lock().unwrap_or_else(|e| e.into_inner()).send((job, ctx.clone()));
}

/// The post, once here (None while it comes, or when X has none).
fn post(ctx: &Context, id: &str) -> Option<Tweet> {
    let mut g = POSTS.lock().unwrap_or_else(|e| e.into_inner());
    let map = g.get_or_insert_with(HashMap::new);
    match map.get(id) {
        Some(Post::Done(t)) => return t.clone(),
        Some(Post::Fetching) => return None,
        Some(Post::Failed(at)) if at.elapsed() < Duration::from_secs(60) => return None,
        _ => {}
    }
    map.insert(id.to_string(), Post::Fetching);
    drop(g);
    ask(Job::Post(id.to_string()), ctx);
    None
}

/// A picture of the post, once here.
fn pic(ctx: &Context, url: &str) -> Option<TextureHandle> {
    if url.is_empty() {
        return None;
    }
    let mut g = PICS.lock().unwrap_or_else(|e| e.into_inner());
    let map = g.get_or_insert_with(HashMap::new);
    match map.remove(url) {
        Some(Pic::Ready(t)) => {
            map.insert(url.to_string(), Pic::Ready(t.clone()));
            Some(t)
        }
        Some(Pic::Decoded(img)) => {
            let t = ctx.load_texture(format!("tweet-{url}"), img, TextureOptions::LINEAR);
            map.insert(url.to_string(), Pic::Ready(t.clone()));
            Some(t)
        }
        Some(s @ (Pic::Fetching | Pic::Failed)) => {
            map.insert(url.to_string(), s);
            None
        }
        None => {
            map.insert(url.to_string(), Pic::Fetching);
            drop(g);
            ask(Job::Pic(url.to_string()), ctx);
            None
        }
    }
}

// ---- the card ----

/// `img` into `rect`: `contain` (letterboxed on `bg-muted`) or `cover` (cropped), corners `r`.
fn image(ui: &Ui, rect: Rect, tex: Option<&TextureHandle>, cover: bool, r: f32, p: &Palette) {
    ui.painter().rect_filled(rect, r, p.muted);
    let Some(t) = tex else { return };
    let size = t.size_vec2();
    let (shown, uv) = if cover {
        // crop the texture to the rect's aspect
        let (ta, ra) = (size.x / size.y, rect.width() / rect.height());
        let uv = if ta > ra {
            let w = ra / ta;
            Rect::from_min_max(pos2((1.0 - w) / 2.0, 0.0), pos2((1.0 + w) / 2.0, 1.0))
        } else {
            let h = ta / ra;
            Rect::from_min_max(pos2(0.0, (1.0 - h) / 2.0), pos2(1.0, (1.0 + h) / 2.0))
        };
        (rect, uv)
    } else {
        let s = (rect.width() / size.x).min(rect.height() / size.y);
        (Rect::from_center_size(rect.center(), size * s), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)))
    };
    egui::Image::new((t.id(), shown.size())).uv(uv).corner_radius(CornerRadius::same(r as u8)).paint_at(ui, shown);
}

/// The card of post `id` under a message, once it is here: true when drawn.
pub fn card(ui: &mut Ui, id: &str, p: &Palette) -> bool {
    let ctx = ui.ctx().clone();
    let Some(t) = post(&ctx, id) else { return false };
    let c = ds::colors(&ctx);
    let w = ui.available_width().min(MAX_W);
    ui.add_space(4.0); // mt-2 (the body's 4 px spacing is in it)
    egui::Frame::new().fill(c.secondary_hover).corner_radius(crate::ds::radius::SURFACE).inner_margin(12).show(ui, |ui| {
        ui.set_width(w - 24.0);
        ui.spacing_mut().item_spacing.y = 8.0;
        let inner = ui.available_width();
        // header: photo, name and @handle · date, Abrir no X
        let (head, _) = ui.allocate_exact_size(vec2(inner, 32.0), Sense::hover());
        let face = Rect::from_min_size(head.min, Vec2::splat(32.0));
        let tex = pic(&ctx, &t.author.avatar);
        if !t.author.avatar.is_empty() {
            image(ui, face, tex.as_ref(), true, 16.0, p);
        }
        let x = if t.author.avatar.is_empty() { head.left() } else { face.right() + 8.0 };
        let open = Rect::from_min_size(pos2(head.right() - 32.0, head.top()), Vec2::splat(32.0));
        let text_w = (open.left() - 8.0 - x).max(20.0);
        let line = |s: String, size: f32, wt: u16, color| {
            let mut job = egui::text::LayoutJob::simple_singleline(s, ds::font(size, wt), color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(text_w);
            ui.painter().layout_job(job)
        };
        let name = line(t.author.name.clone(), 14.0, weight::SEMIBOLD, c.foreground);
        let when = date(t.ts, crate::i18n::english());
        let sub = line(if when.is_empty() { format!("@{}", t.author.handle) } else { format!("@{} · {when}", t.author.handle) }, 12.0, weight::REGULAR, c.muted_foreground);
        ui.painter().galley(pos2(x, head.center().y - name.size().y + 1.0), name, c.foreground);
        ui.painter().galley(pos2(x, head.center().y + 1.0), sub, c.muted_foreground);
        let o = ui.interact(open, ui.id().with(("tweet_open", id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let o = crate::ds::tooltip::DsTooltip::ds_tooltip(o, tr("Abrir no X"));
        if o.hovered() {
            ui.painter().rect_filled(open, ds::radius::MD, c.input);
        }
        icons::paint(ui.painter(), open, Icon::LinkExternal, 16.0, if o.hovered() { c.foreground } else { c.muted_foreground });
        if o.clicked() {
            let _ = crate::open_url(&t.url);
        }
        if !t.text.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new(&t.text).font(ds::body(weight::REGULAR)).color(c.foreground)).wrap());
        }
        // the media: a video's or a GIF's still frame, else the photos (one contained, more in a square grid)
        let photos: Vec<&Media> = t.media.iter().filter(|m| m.kind == "photo").collect();
        if let Some(clip) = t.media.iter().find(|m| m.kind != "photo") {
            let h = if clip.width > 0.0 { (inner * clip.height / clip.width).min(384.0) } else { 240.0 };
            let (r, resp) = ui.allocate_exact_size(vec2(inner, h), Sense::click());
            image(ui, r, pic(&ctx, clip.poster.as_deref().unwrap_or("")).as_ref(), false, 12.0, p);
            ui.painter().circle_filled(r.center(), 22.0, egui::Color32::from_black_alpha(140));
            icons::paint(ui.painter(), Rect::from_center_size(r.center(), Vec2::splat(20.0)), Icon::Play, 20.0, egui::Color32::WHITE);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                let _ = crate::open_url(&t.url);
            }
        } else if photos.len() == 1 {
            let m = photos[0];
            let h = if m.width > 0.0 { (inner * m.height / m.width).min(384.0) } else { 240.0 };
            let (r, _) = ui.allocate_exact_size(vec2(inner, h), Sense::hover());
            image(ui, r, pic(&ctx, &m.url).as_ref(), false, 12.0, p);
        } else if !photos.is_empty() {
            let side = (inner - 4.0) / 2.0;
            let rows = photos.len().div_ceil(2);
            let (grid, _) = ui.allocate_exact_size(vec2(inner, rows as f32 * side + (rows - 1) as f32 * 4.0), Sense::hover());
            for (i, m) in photos.iter().enumerate() {
                let at = pos2(grid.left() + (i % 2) as f32 * (side + 4.0), grid.top() + (i / 2) as f32 * (side + 4.0));
                image(ui, Rect::from_min_size(at, Vec2::splat(side)), pic(&ctx, &m.url).as_ref(), true, 12.0, p);
            }
        }
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_posts_a_text_links_to() {
        assert_eq!(ids("olha https://x.com/deco_cx/status/1234567890 e https://twitter.com/a/statuses/42?s=20"), vec!["1234567890", "42"]);
        assert_eq!(ids("https://mobile.twitter.com/i/web/status/7 https://www.x.com/i/web/status/7"), vec!["7"], "no repeats");
        assert_eq!(ids("a https://x.com/a/status/1 b https://x.com/b/status/2 c https://x.com/c/status/3"), vec!["1", "2"], "two at most");
        assert!(ids("https://x.com/deco_cx and https://example.com/a/status/1").is_empty());
        assert!(ids("https://x.com/a_handle_way_too_long/status/1").is_empty(), "a handle is 15 at most");
    }

    #[test]
    fn dates_read_like_the_browsers() {
        use chrono::TimeZone;
        let ms = chrono::Local.with_ymd_and_hms(2026, 12, 21, 12, 0, 0).unwrap().timestamp_millis();
        assert_eq!(date(ms, false), "21 de dez. de 2026");
        assert_eq!(date(ms, true), "Dec 21, 2026");
    }

    #[test]
    fn a_post_reads_from_the_servers_json() {
        let v = serde_json::json!({"id": "1", "url": "https://x.com/a/status/1", "text": "oi", "ts": 0,
            "author": {"name": "A", "handle": "a", "avatar": ""}, "media": [{"kind": "photo", "url": "u", "width": 10, "height": 5}]});
        let t: Tweet = serde_json::from_value(v).unwrap();
        assert_eq!((t.author.handle.as_str(), t.media.len()), ("a", 1));
    }
}
