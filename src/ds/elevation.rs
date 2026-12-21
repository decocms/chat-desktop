//! The web's box shadows (decocms/chat web/styles/tailwind.css `--vb-shadow-*`, `--vb-edge-*`, `--vb-glass-*`) and the
//! focus ring (chat-ux areas/ds/focus-ring.md), painted with egui shapes. The glass colors are not in the generated
//! tokens (gen-tokens.ts reads colors the Studio CSS shares; these are the chat's own): they live here, with their
//! source line, until the generator learns them.
//!
//! CSS blur radius → egui blur width: CSS blurs with a gaussian of σ = blur/2; egui ramps linearly over its width.
//! Matching the 10–90 % spans (2.56σ vs 0.8 × width) gives width = 1.6 × blur.

use super::tokens::Colors;
use egui::epaint::RectShape;
use egui::{Color32, CornerRadius, Painter, Rect, Shape, Stroke, StrokeKind, vec2};

/// One CSS `box-shadow` layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Css {
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Color32,
    pub inset: bool,
}

const fn drop(y: f32, blur: f32, a: u8) -> Css {
    Css { x: 0.0, y, blur, spread: 0.0, color: Color32::from_black_alpha(a), inset: false }
}

const fn ring(color: Color32) -> Css {
    Css { x: 0.0, y: 0.0, blur: 0.0, spread: 1.0, color, inset: false }
}

const fn alpha(a: f32) -> u8 {
    (a * 255.0 + 0.5) as u8
}

/// `shadow-md` (the same in both themes): `0 4px 12px oklch(0 0 0/.06), 0 2px 4px oklch(0 0 0/.04)`.
pub const SHADOW_MD: [Css; 2] = [drop(4.0, 12.0, alpha(0.06)), drop(2.0, 4.0, alpha(0.04))];
/// `shadow-lg`: `0 8px 32px /.08, 0 4px 12px /.06` (a submenu).
pub const SHADOW_LG: [Css; 2] = [drop(8.0, 32.0, alpha(0.08)), drop(4.0, 12.0, alpha(0.06))];

/// Tailwind's `drop-shadow-md` (a chart's hover card): `0 3px 3px rgb(0 0 0/.12)`.
pub const DROP_SHADOW_MD: [Css; 1] = [drop(3.0, 3.0, alpha(0.12))];

/// One arbitrary `box-shadow` layer, as a web class writes it (`shadow-[0_2px_10px_-4px_rgb(0_0_0/0.12)]`).
pub const fn css(y: f32, blur: f32, spread: f32, a: f32) -> Css {
    Css { x: 0.0, y, blur, spread, color: Color32::from_black_alpha(alpha(a)), inset: false }
}

/// `frame` drawn with `shadows` under it (egui's Frame holds one blurred layer; the web's shadows have several):
/// the shadow's slot is taken before the frame paints, and filled once its rect is known. `r`: the frame's radius.
pub fn framed<R>(ui: &mut egui::Ui, frame: egui::Frame, r: f32, shadows: &[Css], add: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
    let slot = ui.painter().add(Shape::Noop);
    let out = frame.show(ui, add);
    ui.painter().set(slot, Shape::Vec(outer(out.response.rect, r, shadows)));
    out
}

/// `shadow-edge`: light `0 0 0 1px #0000001c, 0 1px 2px #0000000d` (tailwind.css:149-151); dark
/// `0 0 0 1px var(--vb-border), 0 2px 2px #0000001a, 0 4px 4px #0000001a, 0 8px 8px #0000001a` (:336-339).
pub fn edge(dark: bool, c: &Colors) -> Vec<Css> {
    if dark {
        vec![ring(c.border), drop(2.0, 2.0, 0x1a), drop(4.0, 4.0, 0x1a), drop(8.0, 8.0, 0x1a)]
    } else {
        vec![ring(Color32::from_black_alpha(0x1c)), drop(1.0, 2.0, 0x0d)]
    }
}

/// `shadow-edge-raised` (a listbox over the composer): light `edge-ring, 0 1px 2px #0000000d, 0 4px 12px #0000000f`
/// (tailwind.css:152-153); dark `edge-ring, 0 4px 8px #00000026, 0 16px 32px -8px #00000040` (:340-341).
pub fn edge_raised(dark: bool, c: &Colors) -> Vec<Css> {
    if dark {
        vec![ring(c.border), drop(4.0, 8.0, 0x26), Css { spread: -8.0, ..drop(16.0, 32.0, 0x40) }]
    } else {
        vec![ring(Color32::from_black_alpha(0x1c)), drop(1.0, 2.0, 0x0d), drop(4.0, 12.0, 0x0f)]
    }
}

/// `--vb-glass` (tailwind.css:160 / :344): the dialog's and glass popover's fill.
pub fn glass(dark: bool) -> Color32 {
    if dark { Color32::from_rgba_unmultiplied(0x1c, 0x1c, 0x1c, 0xb8) } else { Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 0xdb) }
}

/// `shadow-glass-panel` = `inset 0 0 0 1px var(--vb-glass-rim), var(--vb-glass-shadow)` (tailwind.css:773, 162-165, 346-347).
pub fn glass_panel(dark: bool) -> Vec<Css> {
    let rim = if dark { Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 0x14) } else { Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 0xe6) };
    let inset = Css { inset: true, ..ring(rim) };
    if dark {
        vec![inset, ring(Color32::from_black_alpha(0x40)), drop(24.0, 64.0, 0x66)]
    } else {
        vec![inset, ring(Color32::from_black_alpha(0x0d)), drop(2.0, 6.0, 0x08), drop(24.0, 64.0, 0x1a)]
    }
}

/// A translucent (premultiplied) color over an opaque `bg`: what it shows there.
pub fn over(fg: Color32, bg: Color32) -> Color32 {
    let a = fg.a() as f32 / 255.0;
    let ch = |f: u8, b: u8| (f as f32 + b as f32 * (1.0 - a)).round().min(255.0) as u8;
    Color32::from_rgb(ch(fg.r(), bg.r()), ch(fg.g(), bg.g()), ch(fg.b(), bg.b()))
}

/// egui's blur width for a CSS blur radius.
pub fn blur_width(css_blur: f32) -> f32 {
    css_blur * 1.6
}

/// The outer layers of `shadows` around a `rect` with corner radius `r`, as shapes (CSS paints them under the fill).
pub fn outer(rect: Rect, r: f32, shadows: &[Css]) -> Vec<Shape> {
    // CSS lists the top layer first: paint from the last
    let mut out = vec![];
    for s in shadows.iter().rev().filter(|s| !s.inset) {
        if s.blur == 0.0 && s.x == 0.0 && s.y == 0.0 {
            out.push(Shape::Rect(RectShape::stroke(rect, r, Stroke::new(s.spread, s.color), StrokeKind::Outside)));
            continue;
        }
        let shape = RectShape::filled(rect.translate(vec2(s.x, s.y)).expand(s.spread), CornerRadius::from(r + s.spread), s.color)
            .with_blur_width(blur_width(s.blur));
        out.push(Shape::Rect(shape));
    }
    out
}

/// The inset layers (`inset 0 0 0 1px` rings), as shapes: they go over the fill.
pub fn inset(rect: Rect, r: f32, shadows: &[Css]) -> Vec<Shape> {
    shadows.iter().filter(|s| s.inset).map(|s| Shape::Rect(RectShape::stroke(rect, r, Stroke::new(s.spread, s.color), StrokeKind::Inside))).collect()
}

/// A box as the web draws it: outer shadows, fill, a 1 px `border` (inside, as CSS), inset shadows.
pub fn surface(rect: Rect, r: f32, fill: Color32, border: Option<Color32>, shadows: &[Css]) -> Vec<Shape> {
    let mut out = outer(rect, r, shadows);
    out.push(Shape::Rect(RectShape::filled(rect, r, fill)));
    if let Some(b) = border {
        out.push(Shape::Rect(RectShape::stroke(rect, r, Stroke::new(1.0, b), StrokeKind::Inside)));
    }
    out.extend(inset(rect, r, shadows));
    out
}

pub fn paint_outer(painter: &Painter, rect: Rect, r: f32, shadows: &[Css]) {
    painter.extend(outer(rect, r, shadows));
}

/// `focus-visible:outline-2 outline-solid outline-ring outline-offset-2`: 2 px of `color`, 2 px outside the box,
/// following its corners.
pub fn focus_ring(painter: &Painter, rect: Rect, r: f32, color: Color32) {
    painter.rect_stroke(rect.expand(2.0), r + 2.0, Stroke::new(2.0, color), StrokeKind::Outside);
    painter.ctx().data_mut(|d| d.get_temp_mut_or_default::<Vec<Rect>>(ringed_id()).push(rect));
}

fn ringed_id() -> egui::Id {
    egui::Id::new("ds_focus_ringed")
}

/// Whether a ring drawn this pass already marks `rect` (a DS widget drew its own, with its own radius).
fn ringed(rings: &[Rect], rect: Rect) -> bool {
    rings.iter().any(|r| r.expand(1.0).contains_rect(rect) || rect.expand(1.0).contains_rect(*r))
}

/// The web's `focus-visible:outline-2 outline-ring outline-offset-2` on every other control: a row, a link, a tile or a
/// hand-drawn button reached with the keyboard gets the same ring as a DS button, around the box it takes. Called once
/// per pass after everything is drawn; text fields (their own focus look) and pointer focus get none.
pub fn paint_focus_fallback(ctx: &egui::Context) {
    let rings = ctx.data_mut(|d| std::mem::take(d.get_temp_mut_or_default::<Vec<Rect>>(ringed_id())));
    if !keyboard_focus(ctx) {
        return;
    }
    let Some(resp) = ctx.memory(|m| m.focused()).and_then(|id| ctx.read_response(id)) else { return };
    // a text field senses drags (selection): it has its own focus look
    if !resp.sense.senses_click() || resp.sense.senses_drag() || ringed(&rings, resp.rect) || !resp.interact_rect.is_positive() {
        return;
    }
    let ring = super::colors(ctx).ring;
    let painter = ctx.layer_painter(egui::LayerId::new(resp.layer_id.order, egui::Id::new("ds_focus_fallback"))).with_clip_rect(resp.interact_rect.expand(4.0));
    let r = super::radius::MD.min(resp.rect.height() / 2.0);
    painter.rect_stroke(resp.rect.expand(2.0), r + 2.0, Stroke::new(2.0, ring), StrokeKind::Outside);
}

fn keyboard_focus_id() -> egui::Id {
    egui::Id::new("ds_keyboard_focus")
}

/// Whether focus came from the keyboard (a Tab since the last pointer press): `:focus-visible` for buttons and items.
/// Text fields show the ring on any focus (the browser's rule), so they don't ask. `track_keyboard_focus` keeps it.
pub fn keyboard_focus(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(keyboard_focus_id())).unwrap_or(false)
}

/// Updates `keyboard_focus` from this frame's input; call once at the start of every frame.
pub fn track_keyboard_focus(ctx: &egui::Context) {
    let id = keyboard_focus_id();
    let (tab, arrows, press) = ctx.input(|i| {
        (
            i.key_pressed(egui::Key::Tab),
            i.key_pressed(egui::Key::ArrowDown) || i.key_pressed(egui::Key::ArrowUp),
            i.pointer.any_pressed(),
        )
    });
    let mut on = ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    if tab || arrows {
        on = true;
    }
    if press {
        on = false;
    }
    ctx.data_mut(|d| d.insert_temp(id, on));
}

#[cfg(test)]
mod focus_tests {
    use egui::{Rect, pos2};

    #[test]
    fn a_widget_ringed_by_the_ds_gets_no_second_ring() {
        let button = Rect::from_min_max(pos2(10.0, 10.0), pos2(42.0, 42.0));
        assert!(super::ringed(&[button], button));
        assert!(super::ringed(&[button.shrink(0.5)], button)); // the DS rings its painted box, the widget may be a hair larger
        assert!(!super::ringed(&[button], button.translate(egui::vec2(40.0, 0.0))));
        assert!(!super::ringed(&[], button));
    }
}
