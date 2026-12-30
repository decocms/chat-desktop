//! A person's photo when they have one (web PersonAvatar.svelte), else their generated face (web/lib/components/boring.ts `beam`, from
//! Boring Avatars, MIT): the same email gives the same face on both. Rasterized once per (email, pixel size) into a
//! texture kept in egui's memory. Rooms get the `marble` tile (blurred brand-colour shapes) the same way, or their
//! icon when they have one. Photos and icons are fetched as the person, cached by path and version in memory and on disk.

use egui::{Color32, ColorImage, Context, Painter, Pos2, Rect, TextureHandle, TextureOptions, vec2};
use std::collections::HashMap;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const PALETTE: [u32; 6] = [0xd0ec1a, 0x07401a, 0xa595ff, 0xffc116, 0x69daec, 0x151042];

fn hash_code(s: &str) -> u32 {
    let mut h: i32 = 0;
    for c in s.encode_utf16() {
        h = (h << 5).wrapping_sub(h).wrapping_add(c as i32);
    }
    (h as i64).unsigned_abs() as u32
}

fn digit(n: impl Into<u64>, place: u32) -> u64 {
    (n.into() / 10u64.pow(place)) % 10
}

fn unit(n: impl Into<u64>, range: u64, place: u32) -> f32 {
    let n = n.into();
    let v = (n % range) as f32;
    if place > 0 && digit(n, place) % 2 == 0 { -v } else { v }
}

fn pick(n: impl Into<u64>) -> Color32 {
    let n = n.into();
    let v = PALETTE[n as usize % PALETTE.len()];
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

struct Beam {
    background: Color32,
    wrapper: Color32,
    /// translate, rotation (degrees about 18,18), scale
    wt: (f32, f32, f32, f32),
    round: bool,
    face: Color32,
    /// translate, rotation (degrees about 18,18)
    ft: (f32, f32, f32),
    smile: bool,
    mouth: f32,
    eyes: (f32, f32),
}

fn beam(name: &str) -> Beam {
    let n = hash_code(name);
    let wrapper = pick(n);
    let pre_x = unit(n, 10, 1);
    let x = if pre_x < 5.0 { pre_x + 4.0 } else { pre_x };
    let pre_y = unit(n, 10, 2);
    let y = if pre_y < 5.0 { pre_y + 4.0 } else { pre_y };
    let eyes = unit(n, 5, 0);
    let yiq = (299 * wrapper.r() as u32 + 587 * wrapper.g() as u32 + 114 * wrapper.b() as u32) / 1000;
    Beam {
        background: pick(n + 13),
        wrapper,
        wt: (x, y, unit(n, 360, 0), 1.0 + unit(n, 3, 0) / 10.0),
        round: digit(n, 1) % 2 == 0,
        face: if yiq >= 128 { Color32::BLACK } else { Color32::WHITE },
        ft: (if x > 6.0 { x / 2.0 } else { unit(n, 8, 1) }, if y > 6.0 { y / 2.0 } else { unit(n, 7, 2) }, unit(n, 10, 3)),
        smile: digit(n, 2) % 2 == 0,
        mouth: 19.0 + unit(n, 3, 0),
        eyes: (14.0 - eyes, 20.0 + eyes),
    }
}

/// Undo `translate(tx ty) rotate(deg 18 18)` on a point.
fn untransform(p: (f32, f32), tx: f32, ty: f32, deg: f32) -> (f32, f32) {
    let (x, y) = (p.0 - tx - 18.0, p.1 - ty - 18.0);
    let (s, c) = (-deg.to_radians()).sin_cos();
    (x * c - y * s + 18.0, x * s + y * c + 18.0)
}

fn in_round_rect(p: (f32, f32), x0: f32, y0: f32, w: f32, h: f32, r: f32) -> bool {
    let r = r.min(w / 2.0).min(h / 2.0);
    let qx = (p.0 - (x0 + w / 2.0)).abs() - (w / 2.0 - r);
    let qy = (p.1 - (y0 + h / 2.0)).abs() - (h / 2.0 - r);
    if qx > 0.0 && qy > 0.0 { qx * qx + qy * qy <= r * r } else { qx <= r && qy <= r }
}

fn seg_dist(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    ((p.0 - a.0 - t * dx).powi(2) + (p.1 - a.1 - t * dy).powi(2)).sqrt()
}

impl Beam {
    /// The colour at a point of the 36×36 canvas (already inside the circle).
    fn at(&self, p: (f32, f32), curve: &[(f32, f32)]) -> Color32 {
        let f = untransform(p, self.ft.0, self.ft.1, self.ft.2);
        let eye = |x: f32| in_round_rect(f, x, 14.0, 1.5, 2.0, 1.0);
        let mouth = if self.smile {
            curve.windows(2).any(|w| seg_dist(f, w[0], w[1]) <= 0.5)
        } else {
            f.1 >= self.mouth && ((f.0 - 18.0) / 5.0).powi(2) + ((f.1 - self.mouth) / 3.75).powi(2) <= 1.0
        };
        if eye(self.eyes.0) || eye(self.eyes.1) || mouth {
            return self.face;
        }
        let w = untransform(p, self.wt.0, self.wt.1, self.wt.2);
        let s = self.wt.3; // scale about the origin, after the rotation
        if in_round_rect((w.0 / s, w.1 / s), 0.0, 0.0, 36.0, 36.0, if self.round { 36.0 } else { 6.0 }) {
            self.wrapper
        } else {
            self.background
        }
    }

    fn image(&self, px: usize) -> ColorImage {
        let m = self.mouth;
        // the smile: M15 m c2 1 4 1 6 0, as a polyline
        let curve: Vec<(f32, f32)> = (0..=16)
            .map(|i| {
                let t = i as f32 / 16.0;
                let u = 1.0 - t;
                let bx = u * u * u * 15.0 + 3.0 * u * u * t * 17.0 + 3.0 * u * t * t * 19.0 + t * t * t * 21.0;
                let by = u * u * u * m + 3.0 * u * u * t * (m + 1.0) + 3.0 * u * t * t * (m + 1.0) + t * t * t * m;
                (bx, by)
            })
            .collect();
        const SS: usize = 4;
        let mut pixels = Vec::with_capacity(px * px);
        for y in 0..px {
            for x in 0..px {
                let (mut r, mut g, mut b, mut a) = (0u32, 0u32, 0u32, 0u32);
                for sy in 0..SS {
                    for sx in 0..SS {
                        let cx = (x as f32 + (sx as f32 + 0.5) / SS as f32) * 36.0 / px as f32;
                        let cy = (y as f32 + (sy as f32 + 0.5) / SS as f32) * 36.0 / px as f32;
                        if (cx - 18.0).powi(2) + (cy - 18.0).powi(2) > 18.0 * 18.0 {
                            continue;
                        }
                        let c = self.at((cx, cy), &curve);
                        (r, g, b, a) = (r + c.r() as u32, g + c.g() as u32, b + c.b() as u32, a + 255);
                    }
                }
                let n = (SS * SS) as u32;
                // premultiplied: the colour sums already carry the coverage
                pixels.push(Color32::from_rgba_premultiplied((r / n) as u8, (g / n) as u8, (b / n) as u8, (a / n) as u8));
            }
        }
        ColorImage { size: [px, px], pixels, source_size: vec2(px as f32, px as f32) }
    }
}

/// A room's tile (web boring.ts `marble` in OrgAvatar.svelte): on an 80×80 canvas, two blurred shapes over the
/// background, the second blended as overlay. Returns the colour grid, `px` wide.
fn marble(name: &str, px: usize) -> Vec<[f32; 3]> {
    let n = hash_code(name) as u64;
    let part = |i: u64| {
        let k = n * (i + 1);
        (pick(n + i), unit(k, 8, 1), unit(k, 8, 2), 1.2 + unit(k, 4, 0) / 10.0, unit(k, 360, 1))
    };
    let (a, b, c) = (part(0), part(1), part(2));
    let rgb = |c: Color32| [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0];
    const P1: [(f32, f32); 7] = [(32.414, 59.35), (50.376, 70.5), (72.5, 70.5), (72.5, -0.5), (33.728, -0.5), (26.5, 13.381), (45.557, 40.461)];
    const P2: [(f32, f32); 9] = [(22.216, 24.0), (0.0, 46.75), (14.108, 84.879), (78.0, 86.0), (74.919, 26.724), (52.541, 30.729), (65.513, 50.915), (42.163, 78.31), (22.215, 24.0)];
    // coverage of a polygon under translate(tx ty) rotate(deg 40 40) scale(s), blurred (σ 7 in the shape's units)
    let layer = |poly: &[(f32, f32)], tx: f32, ty: f32, deg: f32, s: f32| -> Vec<f32> {
        let (sn, cs) = (-deg.to_radians()).sin_cos();
        let mut m: Vec<f32> = (0..px * px)
            .map(|i| {
                let (x, y) = ((i % px) as f32 + 0.5, (i / px) as f32 + 0.5);
                let (x, y) = (x * 80.0 / px as f32 - tx - 40.0, y * 80.0 / px as f32 - ty - 40.0);
                let (x, y) = ((x * cs - y * sn + 40.0) / s, (x * sn + y * cs + 40.0) / s);
                let mut inside = false;
                for k in 0..poly.len() {
                    let (a, b) = (poly[k], poly[(k + 1) % poly.len()]);
                    if (a.1 > y) != (b.1 > y) && x < a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0) {
                        inside = !inside;
                    }
                }
                inside as u8 as f32
            })
            .collect();
        blur(&mut m, px, 7.0 * s * px as f32 / 80.0);
        m
    };
    let l1 = layer(&P1, b.1, b.2, b.4, c.3);
    let l2 = layer(&P2, c.1, c.2, c.4, c.3);
    let (bg, f1, f2) = (rgb(a.0), rgb(b.0), rgb(c.0));
    (0..px * px)
        .map(|i| {
            let mut o = [0.0; 3];
            for k in 0..3 {
                let base = bg[k] + (f1[k] - bg[k]) * l1[i];
                let ov = if base < 0.5 { 2.0 * base * f2[k] } else { 1.0 - 2.0 * (1.0 - base) * (1.0 - f2[k]) };
                o[k] = base + (ov - base) * l2[i];
            }
            o
        })
        .collect()
}

/// Three box blurs ≈ a gaussian of `sigma` px, edges clamped.
fn blur(m: &mut [f32], px: usize, sigma: f32) {
    let r = ((sigma * sigma * 4.0 + 1.0).sqrt() / 2.0).round().max(1.0) as isize; // 3 passes of width 2r+1 ≈ σ
    let mut tmp = vec![0.0; m.len()];
    for _ in 0..3 {
        for y in 0..px {
            for x in 0..px {
                let mut sum = 0.0;
                for d in -r..=r {
                    let xx = (x as isize + d).clamp(0, px as isize - 1) as usize;
                    sum += m[y * px + xx];
                }
                tmp[y * px + x] = sum / (2 * r + 1) as f32;
            }
        }
        for y in 0..px {
            for x in 0..px {
                let mut sum = 0.0;
                for d in -r..=r {
                    let yy = (y as isize + d).clamp(0, px as isize - 1) as usize;
                    sum += tmp[yy * px + x];
                }
                m[y * px + x] = sum / (2 * r + 1) as f32;
            }
        }
    }
}

fn icon_path(room: &str) -> String {
    format!("/api/books/{}/icon", room.chars().filter(char::is_ascii_alphanumeric).collect::<String>())
}

/// The room colour nearest to a room's icon (room_tint.rs), once the icon is here; asks for it when it is not.
pub fn room_icon_tint(ctx: &Context, room: &str, v: u64) -> Option<&'static str> {
    let key = (icon_path(room), v);
    if let Some(tint) = ICON_TINTS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(&key)) {
        return *tint;
    }
    texture(ctx, &key.0, v);
    None
}

/// The three colours of a title's marble: its background, first and second parts.
pub fn marble_colors(title: &str) -> [Color32; 3] {
    let n = hash_code(title) as u64;
    [pick(n), pick(n + 1), pick(n + 2)]
}

/// A room's tile in `rect`, rounded by `radius` (points): its icon (`(room id, version)`) once fetched, else the
/// marble its title draws (web rooms/RoomAvatar.svelte). True when the icon was drawn.
pub fn paint_room(ctx: &Context, painter: &Painter, rect: Rect, title: &str, radius: f32, icon: Option<(&str, u64)>) -> bool {
    if let Some(tex) = icon.and_then(|(room, v)| texture(ctx, &icon_path(room), v)) {
        // object-fit: cover, clipped to the rounded square, with the web's hairline so a white logo keeps its edge
        let [w, h] = tex.size().map(|n| n as f32);
        let (sx, sy) = if w > h { (h / w, 1.0) } else { (1.0, w / h) };
        let uv = Rect::from_center_size(egui::pos2(0.5, 0.5), vec2(sx, sy));
        painter.add(egui::epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(tex.id(), uv));
        let hairline = if ctx.theme() == egui::Theme::Dark { Color32::from_white_alpha(0x1a) } else { Color32::from_black_alpha(0x0f) };
        painter.rect_stroke(rect, radius, egui::Stroke::new(1.0, hairline), egui::StrokeKind::Inside);
        return true;
    }
    paint_marble(ctx, painter, rect, title, radius);
    false
}

/// A bot's picture (`/api/books/<room>/<picture>`, web HookAvatar.svelte) in `rect`, cover-cropped and rounded by
/// `radius`, once fetched. False while it loads or when it has none (a 404: not asked again this session; a new picture
/// is a new path): the caller draws the default tile. Asked without a version, as the web's chat does.
pub fn paint_picture(ctx: &Context, painter: &Painter, rect: Rect, path: &str, radius: f32) -> bool {
    let Some(tex) = texture(ctx, path, 0) else { return false };
    let [w, h] = tex.size().map(|n| n as f32);
    let (sx, sy) = if w > h { (h / w, 1.0) } else { (1.0, w / h) };
    let uv = Rect::from_center_size(egui::pos2(0.5, 0.5), vec2(sx, sy));
    painter.add(egui::epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(tex.id(), uv));
    crate::ds::avatar::hairline(painter, rect, radius); // a picture, not a drawn mark: its hairline (AvatarTile)
    true
}

/// An archived room's image (web ArchivedPanel: `h-24 w-full grayscale-60`): its marble as wide as `rect`, cut to the
/// middle band (`preserveAspectRatio="xMidYMid slice"`), 60 % towards grey. Blurred shapes: 160 px wide is enough.
pub fn paint_band(ctx: &Context, painter: &Painter, rect: Rect, title: &str, radius: f32) {
    const PX: usize = 160;
    let id = egui::Id::new(("marble_band", title));
    let tex = ctx.data(|d| d.get_temp::<TextureHandle>(id)).unwrap_or_else(|| {
        let pixels = marble(title, PX).into_iter().map(|c| {
            let [r, g, b] = grayscale(c, 0.6).map(|v| (v * 255.0).round() as u8);
            Color32::from_rgb(r, g, b)
        });
        let img = ColorImage { size: [PX, PX], pixels: pixels.collect(), source_size: vec2(PX as f32, PX as f32) };
        let t = ctx.load_texture(format!("marble-band-{title}"), img, TextureOptions::LINEAR);
        ctx.data_mut(|d| d.insert_temp(id, t.clone()));
        t
    });
    let uv = Rect::from_center_size(egui::pos2(0.5, 0.5), vec2(1.0, (rect.height() / rect.width()).min(1.0)));
    painter.add(egui::epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(tex.id(), uv));
}

/// CSS `filter: grayscale(amount)` (Filter Effects' matrix).
fn grayscale(c: [f32; 3], amount: f32) -> [f32; 3] {
    let grey = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    c.map(|v| (v + (grey - v) * amount).clamp(0.0, 1.0))
}

fn paint_marble(ctx: &Context, painter: &Painter, rect: Rect, title: &str, radius: f32) {
    let ppp = ctx.pixels_per_point();
    let px = (rect.width() * ppp).round().max(4.0) as usize;
    let r = radius * ppp;
    let id = egui::Id::new(("marble", title, px, r as u32));
    let tex = ctx.data(|d| d.get_temp::<TextureHandle>(id)).unwrap_or_else(|| {
        let colors = marble(title, px);
        let edge = px as f32;
        let pixels = (0..px * px)
            .map(|i| {
                let (x, y) = ((i % px) as f32 + 0.5, (i / px) as f32 + 0.5);
                // rounded-square coverage, 1 px of anti-aliasing
                let qx = (x - edge / 2.0).abs() - (edge / 2.0 - r);
                let qy = (y - edge / 2.0).abs() - (edge / 2.0 - r);
                let d = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r;
                let a = (0.5 - d).clamp(0.0, 1.0);
                let c = colors[i];
                let v = |k: usize| (c[k] * a * 255.0).round() as u8;
                Color32::from_rgba_premultiplied(v(0), v(1), v(2), (a * 255.0).round() as u8)
            })
            .collect();
        let img = ColorImage { size: [px, px], pixels, source_size: vec2(px as f32, px as f32) };
        let t = ctx.load_texture(format!("marble-{title}-{px}"), img, TextureOptions::LINEAR);
        ctx.data_mut(|d| d.insert_temp(id, t.clone()));
        t
    });
    painter.image(tex.id(), rect, Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0)), Color32::WHITE);
}

// ---- pictures: room icons (`/api/books/<id>/icon`) and people's photos (`/api/avatar/<email>`), `?v=<version>`,
// fetched as the person, kept in memory and on disk ----

enum Slot {
    Fetching,
    Decoded(ColorImage),
    Ready(TextureHandle),
    /// Retried a minute later, or at once when the connection comes back (`retry_failed`): a brief negative cache, no
    /// retry storm, and no picture lost for the session.
    Failed(Instant),
    /// The server said 403 or 404 (not yours to see, or none): never asked again for this version this session. A new
    /// version (a changed icon) is another key, so it still loads.
    Denied,
}

/// Whether `texture` asks the server again for a picture in this slot (none: never asked).
fn wants_fetch(slot: Option<&Slot>) -> bool {
    match slot {
        None => true,
        Some(Slot::Failed(at)) => at.elapsed() >= Duration::from_secs(60),
        Some(Slot::Fetching | Slot::Decoded(_) | Slot::Ready(_) | Slot::Denied) => false,
    }
}

/// A 403 or a 404 from the server: asking again will not change the answer.
fn denied(e: &anyhow::Error) -> bool {
    e.chain().filter_map(|c| c.downcast_ref::<reqwest::Error>()).filter_map(reqwest::Error::status).any(|s| final_status(s.as_u16()))
}

fn final_status(code: u16) -> bool {
    matches!(code, 403 | 404)
}

/// You just joined `room` (an invite's yes, the company list's Entrar): an icon refused while you were not in it (a
/// 403) is asked again.
pub fn joined(room: &str) {
    let path = icon_path(room);
    if let Some(m) = IMAGES.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        m.retain(|(p, _), s| *p != path || !matches!(s, Slot::Failed(_) | Slot::Denied));
    }
}

/// The connection came back (live.rs): the pictures that failed for a passing reason are asked again at their next
/// draw, without waiting out their minute. 403s and 404s stay as they are.
pub fn retry_failed() {
    if let Some(m) = IMAGES.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        m.retain(|_, s| !matches!(s, Slot::Failed(_)));
    }
}

/// (API path without the query, version)
type Key = (String, u64);
static IMAGES: Mutex<Option<HashMap<Key, Slot>>> = Mutex::new(None);
/// The room colour of each icon fetched (room_tint.rs), worked out on the fetch thread.
static ICON_TINTS: Mutex<Option<HashMap<Key, Option<&'static str>>>> = Mutex::new(None);
static QUEUE: OnceLock<Mutex<Sender<(Key, Context)>>> = OnceLock::new();
/// email (trimmed, lowercased) → picture version, from the room states' `avatars` and /api/me (PersonAvatar's `version`).
static VERSIONS: Mutex<Option<HashMap<String, u64>>> = Mutex::new(None);

fn avatar_key(email: &str) -> String {
    email.trim().to_lowercase()
}

/// Picture versions learnt from a room (`avatars`) or /api/me. Merged: a version only moves forward.
// ponytail: a removed photo stays until restart (rooms list only members with one); clear on absence if that matters.
pub fn learn<'a>(pairs: impl IntoIterator<Item = (&'a str, u64)>) {
    let mut g = VERSIONS.lock().unwrap_or_else(|e| e.into_inner());
    let map = g.get_or_insert_with(HashMap::new);
    for (email, v) in pairs {
        if v > 0 {
            let e = map.entry(avatar_key(email)).or_default();
            *e = (*e).max(v);
        }
    }
}

/// /api/me's versions: yours, and your friends', requests', inviters' and the people you share rooms with.
pub fn learn_me(me: &serde_json::Value) {
    let one = |p: &'_ serde_json::Value| -> Option<(String, u64)> { Some((p["email"].as_str()?.to_string(), p["avatar"].as_f64()? as u64)) };
    let lists = ["friends", "requests", "people"].iter().filter_map(|k| me[*k].as_array()).flatten();
    let mut all: Vec<(String, u64)> = std::iter::once(me).chain(lists).filter_map(one).collect();
    all.extend(crate::invites::faces(me));
    learn(all.iter().map(|(e, v)| (e.as_str(), *v)));
}

/// The picture's texture when it is here; otherwise asks the fetch thread for it once (the fallback stays meanwhile).
fn texture(ctx: &Context, path: &str, v: u64) -> Option<TextureHandle> {
    let key = (path.to_string(), v);
    let mut g = IMAGES.lock().unwrap_or_else(|e| e.into_inner());
    let map = g.get_or_insert_with(HashMap::new);
    match map.remove(&key) {
        Some(Slot::Ready(t)) => {
            map.insert(key, Slot::Ready(t.clone()));
            return Some(t);
        }
        Some(Slot::Decoded(img)) => {
            // mipmapped: a 128 px photo drawn at 16–40 pt stays smooth
            let opts = TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..TextureOptions::LINEAR };
            let t = ctx.load_texture(format!("img-{path}-{v}"), img, opts);
            map.insert(key, Slot::Ready(t.clone()));
            return Some(t);
        }
        Some(s) if !wants_fetch(Some(&s)) => {
            map.insert(key, s);
            return None;
        }
        _ => {}
    }
    map.insert(key.clone(), Slot::Fetching);
    let q = QUEUE.get_or_init(|| {
        let (tx, rx) = channel::<(Key, Context)>();
        // one thread for every picture, one request at a time: each (path, version) is fetched once per session
        std::thread::spawn(move || {
            for ((path, v), ctx) in rx {
                let slot = match fetch(&path, v) {
                    Ok(img) => {
                        if path.starts_with("/api/books/") && path.ends_with("/icon") {
                            let tint = crate::room_tint::of_image(&img);
                            ICON_TINTS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert((path.clone(), v), tint);
                        }
                        Slot::Decoded(img)
                    }
                    Err(Some(e)) if denied(&e) => Slot::Denied,
                    Err(_) => Slot::Failed(Instant::now()),
                };
                if let Some(m) = IMAGES.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                    m.insert((path, v), slot);
                }
                ctx.request_repaint();
            }
        });
        Mutex::new(tx)
    });
    let _ = q.lock().unwrap_or_else(|e| e.into_inner()).send((key, ctx.clone()));
    None
}

/// From the disk cache (`<cache>/deco-chat-desktop/images/<path>-<version>`), else the server (saved there once it
/// decodes). A photo comes back square and round, 128 px. The server's error when it refused (none: the bytes did not
/// decode).
fn fetch(path: &str, v: u64) -> Result<ColorImage, Option<anyhow::Error>> {
    let photo = path.starts_with("/api/avatar/");
    let decode = |b: &[u8]| if photo { round_photo(b) } else { crate::emoji::decode_max(b, 128) };
    let name = format!("{}-{v}", path.trim_start_matches('/').replace('/', "_"));
    // version 0 (a bot's picture, asked without one): never from or to the disk, or a changed one would stay old
    let file = (v > 0).then(|| dirs::cache_dir().map(|d| d.join("deco-chat-desktop/images").join(name))).flatten();
    if let Some(img) = file.as_ref().and_then(|f| std::fs::read(f).ok()).and_then(|b| decode(&b)) {
        return Ok(img);
    }
    let query = if v > 0 { format!("{path}?v={v}") } else { path.to_string() };
    let bytes = crate::person::get_bytes(&crate::jobs::origin(), &query).map_err(|e| {
        eprintln!("{path}: {e:#}");
        Some(e)
    })?;
    let img = decode(&bytes).ok_or(None)?;
    if let Some(f) = file {
        let _ = f.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(f, &bytes);
    }
    Ok(img)
}

/// object-fit: cover into a 128 px square, clipped to its circle (½ px of anti-aliasing).
fn round_photo(bytes: &[u8]) -> Option<ColorImage> {
    const N: u32 = 128;
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let side = img.width().min(img.height());
    if side == 0 {
        return None;
    }
    let sq = image::imageops::crop_imm(&img, (img.width() - side) / 2, (img.height() - side) / 2, side, side).to_image();
    let mut img = image::imageops::resize(&sq, N, N, image::imageops::FilterType::Triangle);
    let c = N as f32 / 2.0;
    for (x, y, p) in img.enumerate_pixels_mut() {
        let d = ((x as f32 + 0.5 - c).powi(2) + (y as f32 + 0.5 - c).powi(2)).sqrt();
        p[3] = (p[3] as f32 * (c - d + 0.5).clamp(0.0, 1.0)).round() as u8;
    }
    Some(ColorImage::from_rgba_unmultiplied([N as usize; 2], img.as_raw()))
}

/// encodeURIComponent (the web's avatarUrl).
fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// A group conversation's face (web GroupAvatar, decocms/chat#1094): its first two other people on the diagonal of the
/// square a DM's face takes (`rect`), each 8 pt smaller than it, the first at the top left, the second over it at the
/// bottom right with a 2 pt ring of the surface (`ring`). So a group row lines up with the DM rows beside it.
pub fn paint_group(ctx: &Context, painter: &Painter, rect: Rect, faces: &[&str], ring: Color32) {
    let s = (rect.width().min(rect.height()) - 8.0).max(4.0);
    if let Some(first) = faces.first() {
        paint(ctx, painter, Rect::from_min_size(rect.min, vec2(s, s)), first);
    }
    if let Some(second) = faces.get(1) {
        let r = Rect::from_min_size(rect.max - vec2(s, s), vec2(s, s));
        painter.circle_filled(r.center(), s / 2.0 + 2.0, ring);
        paint(ctx, painter, r, second);
    }
}

/// A person, as the web's PersonAvatar: their photo when they have one (a version learnt from a room or /api/me) and
/// it is here, else the face their email draws (trimmed, lowercased, as the web seeds it), round, in `rect`.
/// True when the photo was drawn.
pub fn paint(ctx: &Context, painter: &Painter, rect: Rect, email: &str) -> bool {
    if matches!(email, "ai" | "@vibe") {
        let id = egui::Id::new("chat-avatar");
        let texture = ctx.data(|d| d.get_temp::<TextureHandle>(id)).unwrap_or_else(|| {
            let png = image::load_from_memory(include_bytes!("../assets/chat-avatar.png"))
                .expect("the embedded chat avatar")
                .into_rgba8();
            let pixels = ColorImage::from_rgba_unmultiplied([png.width() as usize, png.height() as usize], png.as_raw());
            let texture = ctx.load_texture("chat-avatar", pixels, TextureOptions::LINEAR);
            ctx.data_mut(|d| d.insert_temp(id, texture.clone()));
            texture
        });
        // chat's mark is a square picture: rounded as the official channel's (chat_channel::paint), a fifth of its side
        let uv = Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0));
        painter.add(egui::epaint::RectShape::filled(rect, rect.width() * 0.2, Color32::WHITE).with_texture(texture.id(), uv));
        return false;
    }
    let key = avatar_key(email);
    let v = VERSIONS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(&key).copied());
    let uv = Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0));
    if let Some(tex) = v.and_then(|v| texture(ctx, &format!("/api/avatar/{}", encode(&key)), v)) {
        painter.image(tex.id(), rect, uv, Color32::WHITE);
        crate::ds::avatar::hairline(painter, rect, rect.width() / 2.0);
        return true;
    }
    let px = (rect.width() * ctx.pixels_per_point()).round().max(4.0) as usize;
    let id = egui::Id::new(("beam", &key, px));
    let tex = ctx.data(|d| d.get_temp::<TextureHandle>(id)).unwrap_or_else(|| {
        let t = ctx.load_texture(format!("beam-{key}-{px}"), beam(&key).image(px), TextureOptions::LINEAR);
        ctx.data_mut(|d| d.insert_temp(id, t.clone()));
        t
    });
    painter.image(tex.id(), rect, uv, Color32::WHITE);
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_403_or_404_is_never_asked_again() {
        assert!(final_status(403) && final_status(404));
        assert!(!final_status(500) && !final_status(502) && !final_status(429), "a server hiccup is retried");
        assert!(!denied(&anyhow::anyhow!("connection refused")), "so is the network");
        assert!(!wants_fetch(Some(&Slot::Denied)));
    }

    #[test]
    fn a_passing_failure_waits_a_minute_or_the_reconnect() {
        assert!(wants_fetch(None));
        assert!(!wants_fetch(Some(&Slot::Fetching)));
        assert!(!wants_fetch(Some(&Slot::Failed(Instant::now()))));
        assert!(wants_fetch(Some(&Slot::Failed(Instant::now() - Duration::from_secs(61)))));
        let key = |p: &str| (p.to_string(), 7);
        IMAGES.lock().unwrap().get_or_insert_with(HashMap::new).extend([(key("/t/failed"), Slot::Failed(Instant::now())), (key("/t/denied"), Slot::Denied)]);
        retry_failed();
        let g = IMAGES.lock().unwrap();
        let m = g.as_ref().unwrap();
        assert!(!m.contains_key(&key("/t/failed")), "asked again at its next draw");
        assert!(matches!(m.get(&key("/t/denied")), Some(Slot::Denied)), "a 403 stays");
    }

    #[test]
    fn joining_a_room_asks_its_refused_icon_again() {
        let key = |room: &str| (icon_path(room), 9);
        IMAGES.lock().unwrap().get_or_insert_with(HashMap::new).extend([(key("joined1"), Slot::Denied), (key("other1"), Slot::Denied)]);
        joined("joined1");
        let g = IMAGES.lock().unwrap();
        let m = g.as_ref().unwrap();
        assert!(!m.contains_key(&key("joined1")), "a member now: asked again");
        assert!(matches!(m.get(&key("other1")), Some(Slot::Denied)), "another room's 403 stays");
    }
}
