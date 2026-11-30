//! A person's generated face, as the web draws it without a picture (web/lib/components/boring.ts `beam`, from
//! Boring Avatars, MIT): the same email gives the same face on both. Rasterized once per (email, pixel size) into a
//! texture kept in egui's memory.

use egui::{Color32, ColorImage, Context, Painter, Pos2, Rect, TextureHandle, TextureOptions, vec2};

const PALETTE: [u32; 6] = [0xd0ec1a, 0x07401a, 0xa595ff, 0xffc116, 0x69daec, 0x151042];

fn hash_code(s: &str) -> u32 {
    let mut h: i32 = 0;
    for c in s.encode_utf16() {
        h = (h << 5).wrapping_sub(h).wrapping_add(c as i32);
    }
    (h as i64).unsigned_abs() as u32
}

fn digit(n: u32, place: u32) -> u32 {
    (n / 10u32.pow(place)) % 10
}

fn unit(n: u32, range: u32, place: u32) -> f32 {
    let v = (n % range) as f32;
    if place > 0 && digit(n, place) % 2 == 0 { -v } else { v }
}

fn pick(n: u32) -> Color32 {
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

/// The face of `email` (trimmed, lowercased, as the web seeds it), round, in `rect`.
pub fn paint(ctx: &Context, painter: &Painter, rect: Rect, email: &str) {
    let key = email.trim().to_lowercase();
    let px = (rect.width() * ctx.pixels_per_point()).round().max(4.0) as usize;
    let id = egui::Id::new(("beam", &key, px));
    let tex = ctx.data(|d| d.get_temp::<TextureHandle>(id)).unwrap_or_else(|| {
        let t = ctx.load_texture(format!("beam-{key}-{px}"), beam(&key).image(px), TextureOptions::LINEAR);
        ctx.data_mut(|d| d.insert_temp(id, t.clone()));
        t
    });
    painter.image(tex.id(), rect, Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0)), Color32::WHITE);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn faces_match_the_web() {
        // values from the web's boring.ts beam()
        let b = beam("ana@example.test");
        assert_eq!((b.background, b.wrapper, b.face), (Color32::from_rgb(0x15, 0x10, 0x42), Color32::from_rgb(0x69, 0xda, 0xec), Color32::BLACK));
        assert_eq!((b.wt.0, b.wt.1, b.wt.2), (-2.0, 6.0, 346.0));
        assert!((b.wt.3 - 1.1).abs() < 1e-6 && b.round && !b.smile);
        assert_eq!((b.ft, b.mouth, b.eyes), ((-2.0, 5.0, -6.0), 20.0, (13.0, 21.0)));
        let g = beam("gui@deco.cx");
        assert_eq!((g.wt.0, g.wt.1, g.wt.2, g.round, g.face), (5.0, 5.0, 311.0, false, Color32::WHITE));
        assert_eq!((g.ft, g.mouth), ((7.0, 5.0, 1.0), 21.0));
    }
}
