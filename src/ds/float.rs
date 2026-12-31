//! The floating surface under the web's DropdownMenuContent, ContextMenuContent and PopoverContent (bits-ui over
//! floating-ui): placed on a side of its anchor with `sideOffset`, aligned start/center/end, flipped to the other side
//! when it has no room and shifted to stay on screen; enters in 150 ms `ease` (opacity 0 → 1, scale .95 → 1 from the
//! anchor's side, 8 px slide from the anchor) and leaves the same way (opacity and scale only); reduced motion: neither.
//! A press outside it (and outside its anchor) or Esc dismisses it; the caller stops drawing it.

use super::elevation::{self, Css};
use super::motion::{self, EASE, FLOAT_SECS, Leave, reduce_motion};
pub use super::tooltip::Side;
use egui::{Area, Color32, Context, Id, Key, LayerId, Order, Pos2, Rect, Shape, Ui, Vec2, pos2, vec2};

/// floating-ui `align` (bits-ui menus default to `start`, popovers to `center`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
}

/// Where the surface goes and the point it grows from (`--bits-*-content-transform-origin`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub rect: Rect,
    pub side: Side,
    pub origin: Pos2,
}

/// floating-ui `offset(sideOffset)`, `flip()`, `shift()` (kept inside `bounds`), and the alignment along the side.
pub fn place(anchor: Rect, size: Vec2, side: Side, align: Align, offset: f32, bounds: Rect) -> Placed {
    let along = |lo: f32, hi: f32, len: f32| match align {
        Align::Start => lo,
        Align::Center => (lo + hi - len) / 2.0,
        Align::End => hi - len,
    };
    let at = |side: Side| -> Rect {
        let min = match side {
            Side::Bottom => pos2(along(anchor.left(), anchor.right(), size.x), anchor.bottom() + offset),
            Side::Top => pos2(along(anchor.left(), anchor.right(), size.x), anchor.top() - offset - size.y),
            Side::Right => pos2(anchor.right() + offset, along(anchor.top(), anchor.bottom(), size.y)),
            Side::Left => pos2(anchor.left() - offset - size.x, along(anchor.top(), anchor.bottom(), size.y)),
        };
        Rect::from_min_size(min, size)
    };
    let fits = |side: Side, r: Rect| match side {
        Side::Top => r.top() >= bounds.top(),
        Side::Bottom => r.bottom() <= bounds.bottom(),
        Side::Right => r.right() <= bounds.right(),
        Side::Left => r.left() >= bounds.left(),
    };
    // Room neither under nor over (a tall panel from the middle of a short window): beside the anchor, as floating-ui's
    // `fallbackAxisSideDirection`, so the panel doesn't open under the pointer.
    let beside: &[Side] = if matches!(side, Side::Top | Side::Bottom) && size.y <= bounds.height() { &[Side::Right, Side::Left] } else { &[] };
    let side = [side, side.opposite()].iter().chain(beside).copied().find(|s| fits(*s, at(*s))).unwrap_or(side);
    let mut rect = at(side);
    let shift = |lo: f32, hi: f32, min: f32, max: f32| if hi > max { (max - hi).max(min - lo) } else if lo < min { min - lo } else { 0.0 };
    rect = match side {
        Side::Top | Side::Bottom => rect.translate(vec2(shift(rect.left(), rect.right(), bounds.left(), bounds.right()), 0.0)),
        Side::Left | Side::Right => rect.translate(vec2(0.0, shift(rect.top(), rect.bottom(), bounds.top(), bounds.bottom()))),
    };
    // Room on no side: over its anchor rather than cut, 8 from the edge.
    if matches!(side, Side::Top | Side::Bottom) && !fits(side, rect) {
        let edge = ((bounds.height() - size.y) / 2.0).clamp(0.0, 8.0);
        rect = rect.translate(vec2(0.0, shift(rect.top(), rect.bottom(), bounds.top() + edge, bounds.bottom() - edge)));
    }
    let cross = |lo: f32, hi: f32| match align {
        Align::Start => lo,
        Align::Center => (lo + hi) / 2.0,
        Align::End => hi,
    };
    let origin = match side {
        Side::Bottom => pos2(cross(rect.left(), rect.right()), rect.top()),
        Side::Top => pos2(cross(rect.left(), rect.right()), rect.bottom()),
        Side::Right => pos2(rect.left(), cross(rect.top(), rect.bottom())),
        Side::Left => pos2(rect.right(), cross(rect.top(), rect.bottom())),
    };
    Placed { rect, side, origin }
}

/// The surface's look.
#[derive(Clone, Debug)]
pub struct Surface {
    pub fill: Color32,
    pub border: Option<Color32>,
    pub radius: f32,
    pub pad: Vec2,
    pub shadows: Vec<Css>,
    /// `min-w-*` (outer).
    pub min_width: f32,
    /// `w-*` (outer), else the content's width.
    pub width: Option<f32>,
}

/// Where it goes.
#[derive(Clone, Copy, Debug)]
pub struct Anchor {
    pub rect: Rect,
    pub side: Side,
    pub align: Align,
    pub offset: f32,
}

pub struct Shown<R> {
    pub inner: R,
    /// The surface's rect (screen points, at rest).
    pub rect: Rect,
    /// Esc, or a press outside it and its anchor: the caller closes it.
    pub dismissed: bool,
}

#[derive(Clone, Copy, Default)]
struct State {
    since: f64,
    pass: u64,
    size: Vec2,
}

/// The surfaces drawn this pass (a parent's press-outside check skips its submenus).
#[derive(Clone, Default)]
struct Drawn {
    pass: u64,
    rects: Vec<Rect>,
}

fn drawn_id() -> Id {
    Id::new("ds_float_drawn")
}

/// Draws the surface `id` at `anchor` with `add` inside; call every frame while it is open.
/// Where the last pass a float was shown in is kept (any_open).
const ANY_KEY: &str = "ds_float_any";

/// Whether a menu or popover is up: one was shown this pass or the one before (a screen part drawn before the
/// overlays asks during the pass that will show it).
pub fn any_open(ctx: &Context) -> bool {
    let last = ctx.data(|d| d.get_temp::<u64>(Id::new(ANY_KEY)));
    last.is_some_and(|l| l + 1 >= ctx.cumulative_pass_nr())
}

pub fn show<R>(ctx: &Context, id: Id, anchor: Anchor, surface: &Surface, add: impl FnOnce(&mut Ui) -> R) -> Shown<R> {
    let (now, pass) = (ctx.input(|i| i.time), ctx.cumulative_pass_nr());
    let mut st = ctx.data(|d| d.get_temp::<State>(id.with("ds_float"))).unwrap_or_default();
    ctx.data_mut(|d| d.insert_temp(Id::new(ANY_KEY), pass));
    let opening = st.pass + 1 < pass || st.pass == 0;
    if opening {
        st.since = now;
        motion::forget(ctx, id);
    }
    let mut size = st.size;
    if let Some(w) = surface.width {
        size.x = w;
    }
    size.x = size.x.max(surface.min_width);
    let placed = place(anchor.rect, size, anchor.side, anchor.align, anchor.offset, ctx.content_rect());
    let elapsed = now - st.since;
    let animate = !reduce_motion();
    let f = motion::enter(elapsed, FLOAT_SECS, EASE, 0.95, placed.side.towards_trigger() * 8.0, animate);
    if animate && elapsed < FLOAT_SECS {
        ctx.request_repaint();
    }
    let layer = LayerId::new(Order::Foreground, id);
    let before = ctx.data(|d| d.get_temp::<Drawn>(drawn_id())).filter(|d| d.pass == pass).map_or(0, |d| d.rects.len());
    let r = Area::new(id).order(Order::Foreground).fixed_pos(placed.rect.min).constrain(false).show(ctx, |ui| {
        ui.multiply_opacity(f.opacity);
        let bg = ui.painter().add(Shape::Noop);
        let inner_min = (surface.min_width - 2.0 * surface.pad.x).max(0.0);
        let content = egui::Frame::NONE.inner_margin(egui::Margin::symmetric(surface.pad.x as i8, surface.pad.y as i8)).show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.set_min_width(inner_min);
            if let Some(w) = surface.width {
                ui.set_width(w - 2.0 * surface.pad.x);
            }
            add(ui)
        });
        let rect = content.response.rect;
        ui.painter().set(bg, Shape::Vec(elevation::surface(rect, surface.radius, surface.fill, surface.border, &surface.shadows)));
        content.inner
    });
    let rect = r.response.rect;
    ctx.set_transform_layer(layer, f.transform(placed.origin));
    st.size = rect.size();
    st.pass = pass;
    ctx.data_mut(|d| d.insert_temp(id.with("ds_float"), st));
    // children drawn inside `add` registered after `before`
    let kids: Vec<Rect> = ctx.data(|d| d.get_temp::<Drawn>(drawn_id())).filter(|d| d.pass == pass).map(|d| d.rects[before.min(d.rects.len())..].to_vec()).unwrap_or_default();
    ctx.data_mut(|d| {
        let dr = d.get_temp_mut_or_default::<Drawn>(drawn_id());
        if dr.pass != pass {
            *dr = Drawn { pass, rects: vec![] };
        }
        dr.rects.push(rect);
    });
    let pressed_outside = ctx.input(|i| {
        i.pointer.any_pressed()
            && i.pointer.interact_pos().is_some_and(|p| !rect.contains(p) && !anchor.rect.contains(p) && !kids.iter().any(|k| k.contains(p)))
    });
    let esc = kids.is_empty() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
    motion::record(ctx, id, layer, Leave { secs: FLOAT_SECS, curve: EASE, scale: 0.95, origin: placed.origin });
    Shown { inner: r.inner, rect, dismissed: (pressed_outside || esc) && !opening }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The app's Compartilhar from its card in the chat, in the smallest window (900 × 560): 316 high, it fits neither
    // under nor over the card, and it was cut at the window's foot.
    #[test]
    fn a_panel_with_room_neither_under_nor_over_stays_whole() {
        let bounds = Rect::from_min_size(Pos2::ZERO, vec2(900.0, 560.0));
        let card = Rect::from_min_size(pos2(481.0, 321.0), vec2(32.0, 32.0));
        let at = |anchor: Rect, h: f32| place(anchor, vec2(352.0, h), Side::Bottom, Align::End, 6.0, bounds);
        // with room it does not move: under the card, else over it
        assert_eq!((at(card, 200.0).side, at(card, 200.0).rect.top()), (Side::Bottom, 359.0));
        assert_eq!((at(card, 300.0).side, at(card, 300.0).rect.bottom()), (Side::Top, 315.0));
        // no room: beside it
        assert_eq!((at(card, 316.0).side, at(card, 316.0).rect.min), (Side::Right, pos2(519.0, 37.0)));
        // nor beside it (a wide anchor): over it, whole
        let wide = Rect::from_min_size(pos2(200.0, 321.0), vec2(500.0, 32.0));
        assert_eq!((at(wide, 316.0).rect.bottom(), at(wide, 316.0).rect.height()), (552.0, 316.0));
        // taller than the window: from its top
        assert_eq!(at(wide, 700.0).rect.top(), 0.0);
    }
}
