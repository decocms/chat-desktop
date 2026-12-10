//! macOS: emoji as Apple's, as the web shows them in a Mac browser. CoreText draws the system's Apple Color Emoji
//! (/System/Library/Fonts/Apple Color Emoji.ttc, sbix bitmaps) into an RGBA bitmap at run time: nothing of Apple's is
//! bundled. `emoji.rs` asks here first and falls back to Twemoji (a sequence the font doesn't draw as one glyph, or no
//! font).

use egui::ColorImage;
use objc2_core_foundation::{CFAttributedString, CFDictionary, CFRetained, CFString, CFType};
use objc2_core_graphics::{CGBitmapContextCreate, CGColorSpace, CGContext, CGImageAlphaInfo, CGImageByteOrderInfo, kCGColorSpaceSRGB};
use objc2_core_text::{CTFont, CTLine, CTRun, kCTFontAttributeName};
use std::sync::OnceLock;

const NAME: &str = "AppleColorEmoji";

/// The font, once (a CTFont is thread-safe); None when the system has none.
fn font() -> Option<&'static CFRetained<CTFont>> {
    struct Font(CFRetained<CTFont>);
    // SAFETY: CTFont is immutable and documented thread-safe.
    unsafe impl Send for Font {}
    unsafe impl Sync for Font {}
    static FONT: OnceLock<Option<Font>> = OnceLock::new();
    FONT.get_or_init(|| {
        // SAFETY: a valid name, no matrix.
        let f = unsafe { CTFont::with_name(&CFString::from_static_str(NAME), 64.0, std::ptr::null()) };
        // CTFontCreateWithName gives a stand-in (Helvetica / LastResort) for a missing font
        (unsafe { f.post_script_name() }.to_string() == NAME).then_some(Font(f))
    })
    .as_ref()
    .map(|f| &f.0)
}

/// One emoji's advance in em (😀's).
fn em() -> f64 {
    static EM: OnceLock<f64> = OnceLock::new();
    *EM.get_or_init(|| {
        let Some(font) = font() else { return 1.0 };
        // SAFETY: plain CoreText calls on valid objects.
        unsafe {
            let key: &CFString = kCTFontAttributeName;
            let attrs = CFDictionary::<CFString, CFType>::from_slices(&[key], &[font.as_ref()]);
            let Some(s) = CFAttributedString::new(None, Some(&CFString::from_str("😀")), Some(attrs.as_opaque())) else { return 1.0 };
            let w = CTLine::with_attributed_string(&s).typographic_bounds(std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
            if w > 0.0 { w / font.size() } else { 1.0 }
        }
    })
}

/// `text` laid out in the emoji font at `size`, when the font draws all of it as one glyph (a ZWJ family or a flag the
/// font has no ligature for is several, a symbol it lacks comes from another font).
fn line(text: &str, size: f64) -> Option<CFRetained<CTLine>> {
    let font = font()?;
    // SAFETY: plain CoreText calls on valid objects.
    unsafe {
        let font = font.copy_with_attributes(size, std::ptr::null(), None);
        let key: &CFString = kCTFontAttributeName;
        let attrs = CFDictionary::<CFString, CFType>::from_slices(&[key], &[font.as_ref()]);
        let s = CFAttributedString::new(None, Some(&CFString::from_str(text)), Some(attrs.as_opaque()))?;
        let line = CTLine::with_attributed_string(&s);
        let runs = line.glyph_runs();
        // one run of the emoji font one emoji wide (a ligature may leave a zero-width glyph after it: 👩‍❤️‍👨)
        let width = line.typographic_bounds(std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
        if line.glyph_count() < 1 || runs.count() != 1 || !(width > 0.0 && width < size * em() * 1.3) {
            return None;
        }
        let run: CFRetained<CTRun> = CFRetained::cast_unchecked(CFRetained::retain(std::ptr::NonNull::new(runs.value_at_index(0) as *mut CTRun)?));
        let ran = run.attributes();
        let ran: &CFDictionary<CFString, CTFont> = ran.cast_unchecked();
        (ran.get(key)?.post_script_name().to_string() == NAME).then_some(line)
    }
}

/// `line` drawn with its origin at (`x`, `y`) (CG: from the bottom left) on a `w`×`w` premultiplied RGBA canvas.
fn draw(line: &CTLine, w: usize, x: f64, y: f64) -> Option<Vec<u8>> {
    let mut data = vec![0u8; w * w * 4];
    // SAFETY: `data` outlives the context (dropped at the end of this block) and is w*w*4 bytes, rows of w*4.
    unsafe {
        let space = CGColorSpace::with_name(Some(kCGColorSpaceSRGB))?;
        let info = CGImageByteOrderInfo::Order32Big.0 | CGImageAlphaInfo::PremultipliedLast.0;
        let ctx: CFRetained<CGContext> = CGBitmapContextCreate(data.as_mut_ptr().cast(), w, w, 8, w * 4, Some(&space), info)?;
        CGContext::set_text_position(Some(&ctx), x, y);
        line.draw(&ctx);
        CGContext::flush(Some(&ctx));
    }
    Some(data)
}

/// The ink's box in a `w`-wide RGBA canvas (rows top down): x0, y0, x1, y1.
fn ink(data: &[u8], w: usize) -> Option<(usize, usize, usize, usize)> {
    let (mut x0, mut y0, mut x1, mut y1) = (w, w, 0, 0);
    for (k, px) in data.chunks_exact(4).enumerate() {
        if px[3] > 8 {
            let (x, y) = (k % w, k / w);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
        }
    }
    (x1 > x0).then_some((x0, y0, x1, y1))
}

/// `text` drawn by Apple Color Emoji in a `px`×`px` square (premultiplied RGBA): the glyph's advance across it, the art
/// centred (sbix bitmaps sit above the line's middle, and one that reaches past the advance shrinks to fit);
/// None when the font can't draw it as one emoji.
pub fn raster(text: &str, px: usize) -> Option<ColorImage> {
    let px = px.clamp(8, 512);
    // the advance is ~1 em at any size: measured at the size asked, then the size that makes it `px`
    let probe = line(text, px as f64)?;
    // SAFETY: no out-pointers.
    let width = unsafe { probe.typographic_bounds(std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) };
    if !(width > 0.0) {
        return None;
    }
    let mut size = px as f64 * px as f64 / width;
    // drawn on a canvas twice as wide to see where the ink really goes (CoreText's image bounds are the advance's
    // for bitmaps), shrunk once when it is wider or taller than the square
    let w = px * 2;
    let (data, (x0, y0, x1, y1)) = loop {
        let l = line(text, size)?;
        let data = draw(&l, w, px as f64 / 2.0, px as f64 * 0.75)?;
        let b = ink(&data, w)?;
        let big = (b.2 - b.0).max(b.3 - b.1);
        if big <= px || size < 1.0 {
            break (data, b);
        }
        size *= px as f64 / big as f64 * 0.98;
    };
    // the px square centred on the ink
    let (cx, cy) = ((x0 + x1) / 2, (y0 + y1) / 2);
    let (left, top) = (cx.saturating_sub(px / 2).min(w - px), cy.saturating_sub(px / 2).min(w - px));
    let mut out = Vec::with_capacity(px * px * 4);
    for y in top..top + px {
        out.extend_from_slice(&data[(y * w + left) * 4..(y * w + left + px) * 4]);
    }
    Some(ColorImage::from_rgba_premultiplied([px, px], &out))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The art's box in the square (x0, y0, x1, y1), from the alpha.
    fn ink(img: &ColorImage) -> (usize, usize, usize, usize) {
        let [w, h] = img.size;
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
        for y in 0..h {
            for x in 0..w {
                if img.pixels[y * w + x].a() > 16 {
                    (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
                }
            }
        }
        (x0, y0, x1, y1)
    }

    #[test]
    fn draws_apple_emoji() {
        if font().is_none() {
            return; // a Mac without the font: emoji.rs falls back to Twemoji
        }
        for e in ["😀", "👍🏽", "👨‍👩‍👧", "👩‍❤️‍👨", "🫡", "🫠", "🇧🇷", "1️⃣", "❤️", "🚀"] {
            let img = raster(e, 64).unwrap_or_else(|| panic!("{e} drew"));
            let (x0, y0, x1, y1) = ink(&img);
            eprintln!("{e} {x0},{y0} {x1},{y1}");
            // in the square, about centred, filling most of it
            assert!(x1 - x0 >= 44 && y1 - y0 >= 30, "{e}: {x0},{y0} {x1},{y1}");
            assert!((x0 as i32 - (64 - x1) as i32).abs() <= 6 && (y0 as i32 - (64 - y1) as i32).abs() <= 8, "{e} centred: {x0},{y0} {x1},{y1}");
        }
        assert!(raster("a", 64).is_none(), "not an emoji: not the emoji font's glyph");
        assert!(raster("🚀🚀", 64).is_none(), "two emoji are not one");
    }
}
