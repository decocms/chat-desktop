//! A room's colour (web shared/roomTint.ts and rooms/iconTint.ts, decocms/chat#1784): the member's pick, else the colour
//! kept with the icon (`icon_tint`), else the room colour nearest to the icon's main colour, worked out here once per
//! icon version (avatar.rs), else, for a room with no icon, the one nearest to the marble its title draws.

use crate::api::RoomRef;
use crate::rail::TINTS;

/// The OKLCH hue of each room colour, in `TINTS`' order.
const TINT_HUES: [f64; 6] = [248.0, 155.0, 95.0, 50.0, 350.0, 300.0];

/// Below this chroma a pixel is grey: it says nothing about the colour.
const GREY: f64 = 0.04;

/// The side, in pixels, a picture is read at.
const SIDE: u32 = 48;

fn linear(channel: u8) -> f64 {
    let c = channel as f64 / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// An sRGB colour's OKLCH chroma and hue (degrees).
fn oklch(r: u8, g: u8, b: u8) -> (f64, f64) {
    let (r, g, b) = (linear(r), linear(g), linear(b));
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    let a = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
    let bb = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
    (a.hypot(bb), (bb.atan2(a).to_degrees() + 360.0) % 360.0)
}

fn hue_distance(a: f64, b: f64) -> f64 {
    let d = (a - b).abs() % 360.0;
    if d > 180.0 { 360.0 - d } else { d }
}

/// The room colour nearest to a picture's main colour: each pixel votes for the colour with the nearest hue, weighted by
/// its chroma, so a saturated part wins over a pale one. `rgba`: 4 bytes each, not premultiplied. None: grey or clear.
pub fn nearest(rgba: &[u8]) -> Option<&'static str> {
    // in the order of the first vote: on a tie the first one voted wins, as in the web's Map
    let mut score: Vec<(usize, f64)> = vec![];
    for px in rgba.chunks_exact(4).filter(|px| px[3] >= 128) {
        let (chroma, hue) = oklch(px[0], px[1], px[2]);
        if chroma < GREY {
            continue;
        }
        let mut best = (0, f64::INFINITY);
        for (i, h) in TINT_HUES.iter().enumerate() {
            let d = hue_distance(hue, *h);
            if d < best.1 {
                best = (i, d);
            }
        }
        match score.iter_mut().find(|(i, _)| *i == best.0) {
            Some((_, s)) => *s += chroma,
            None => score.push((best.0, chroma)),
        }
    }
    let mut top = (None, 0.0);
    for (i, s) in score {
        if s > top.1 {
            top = (Some(TINTS[i]), s);
        }
    }
    top.0
}

/// A decoded picture's colour, read at 48 × 48 like the web's.
pub fn of_image(img: &egui::ColorImage) -> Option<&'static str> {
    // egui's pixels are premultiplied: scaled as they are, a clear pixel does not tint its neighbours
    let raw: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
    let buf = image::RgbaImage::from_raw(img.size[0] as u32, img.size[1] as u32, raw)?;
    if buf.width() == 0 || buf.height() == 0 {
        return None;
    }
    let small = image::imageops::resize(&buf, SIDE, SIDE, image::imageops::FilterType::Triangle);
    let rgba: Vec<u8> = small.pixels().flat_map(|p| egui::Color32::from_rgba_premultiplied(p[0], p[1], p[2], p[3]).to_srgba_unmultiplied()).collect();
    nearest(&rgba)
}

/// The colour of an icon about to be uploaded: the `x-icon-tint` header's value (none when it is grey).
pub fn of_bytes(bytes: &[u8]) -> Option<&'static str> {
    of_image(&crate::emoji::decode_max(bytes, 128)?)
}

/// The marble of a room with no icon: its background counts most.
pub fn of_marble(title: &str) -> Option<&'static str> {
    let [a, b, c] = crate::avatar::marble_colors(title);
    let rgba: Vec<u8> = [a, a, a, b, b, c].iter().flat_map(|c| c.to_array()).collect();
    nearest(&rgba)
}

/// One of the known room colours; anything else is no colour.
pub fn known(tint: Option<&str>) -> Option<&'static str> {
    TINTS.iter().find(|t| Some(**t) == tint).copied()
}

/// The colour a room shows. None while its icon is still on its way, when it can't be read, and when it is grey.
pub fn shown(ctx: &egui::Context, room: &RoomRef) -> Option<&'static str> {
    known(room.tint.as_deref()).or_else(|| known(room.icon_tint.as_deref())).or_else(|| match room.icon {
        Some(v) => crate::avatar::room_icon_tint(ctx, &room.room_id, v),
        None => of_marble(&room.title),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Deserialize)]
    struct Fixture {
        oklch: Vec<(String, f64, f64)>,
        flat: Vec<(String, Option<String>)>,
        mixed: Vec<(String, Option<String>)>,
        marbles: Vec<(String, Option<String>)>,
    }

    fn bytes(hex: &str) -> Vec<u8> {
        (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap()).collect()
    }

    /// `room_tint.json` is what decocms/chat 4fe17f9's shared/roomTint.ts and lib/components/boring.ts answered (run with
    /// bun): colours, pictures of a few pixels and marbles.
    #[test]
    fn the_colours_are_the_webs() {
        let f: Fixture = serde_json::from_str(include_str!("fixtures/room_tint.json")).unwrap();
        assert!(f.flat.len() > 100 && f.mixed.len() > 50 && f.marbles.len() > 20);
        for (hex, chroma, hue) in f.oklch {
            let c = bytes(&hex);
            let (gc, gh) = oklch(c[0], c[1], c[2]);
            assert!((gc - chroma).abs() < 1e-9 && hue_distance(gh, hue) < 1e-6, "{hex}: {gc} {gh}, web {chroma} {hue}");
        }
        for (hex, want) in f.flat.iter().chain(&f.mixed) {
            assert_eq!(nearest(&bytes(hex)), want.as_deref(), "{hex}");
        }
        for (title, want) in f.marbles {
            assert_eq!(of_marble(&title), want.as_deref(), "{title:?}");
        }
    }

    #[test]
    fn the_pick_wins_then_the_icons_colour_then_the_marble() {
        let ctx = egui::Context::default();
        let room = |tint: Option<&str>, icon_tint: Option<&str>| RoomRef { title: "Aluguéis".into(), tint: tint.map(Into::into), icon_tint: icon_tint.map(Into::into), ..Default::default() };
        assert_eq!(shown(&ctx, &room(Some("green"), Some("purple"))), Some("green"));
        assert_eq!(shown(&ctx, &room(None, Some("purple"))), Some("purple"));
        assert_eq!(shown(&ctx, &room(Some("teal"), Some("purple"))), Some("purple"));
        assert_eq!(shown(&ctx, &room(None, Some("teal"))), Some("yellow"));
        // a server that does not send it
        assert_eq!(shown(&ctx, &room(None, None)), Some("yellow"));
    }

    #[test]
    fn a_pictures_colour_ignores_its_clear_and_grey_parts() {
        let mut img = image::RgbaImage::from_pixel(120, 60, image::Rgba([200, 200, 200, 255]));
        for (x, _, p) in img.enumerate_pixels_mut() {
            if x < 40 {
                *p = image::Rgba([0x16, 0xa3, 0x4a, 255]);
            } else if x < 80 {
                *p = image::Rgba([0xec, 0x48, 0x99, 0]);
            }
        }
        let mut png = std::io::Cursor::new(vec![]);
        img.write_to(&mut png, image::ImageFormat::Png).unwrap();
        assert_eq!(of_bytes(png.get_ref()), Some("green"));
        assert_eq!(of_bytes(b"not a picture"), None);
    }
}
