//! The web's Popover (decocms/chat web/lib/studio/PopoverContent.svelte; spec: chat-ux areas/ds/popover.md): a panel
//! anchored to a button that stays until dismissed. `default`: `popover` fill, 1 px `border`, `shadow-md`, radius 16
//! (`--vb-studio-surface-radius`), padding 16, width 288 (`w-72`), 4 from its trigger, centered. `glass`: `glass` fill
//! (blur 32 on the web; here the tint alone), the `glass-rim` inset ring and `glass-shadow`, radius 14, padding 14 × 12.
//! Motion and dismissal: `float.rs`.
//!
//! Use: `Popover::toggle(&trigger).show(|ui| …)` (the trigger's click opens and closes it) or
//! `Popover::new(id, anchor).show(ctx, |ui| …)` with the open state held by the caller.

use super::elevation::{self, SHADOW_MD};
use super::float::{self, Align, Anchor, Side, Surface};
use super::tokens::Colors;
use super::{colors, is_dark, radius};
use egui::{Context, Id, Rect, Response, Ui, Vec2, vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    Default,
    Glass,
}

/// `w-72`.
pub const WIDTH: f32 = 288.0;

pub fn surface(v: Variant, c: &Colors, dark: bool) -> Surface {
    match v {
        Variant::Default => Surface {
            fill: c.popover,
            border: Some(c.border),
            radius: radius::SURFACE,
            pad: Vec2::splat(16.0),
            shadows: SHADOW_MD.to_vec(),
            min_width: 0.0,
            width: Some(WIDTH),
        },
        Variant::Glass => Surface {
            // no backdrop blur behind a popover here: the tint is made opaque enough to read on its own
            fill: elevation::over(elevation::glass(dark), c.popover),
            border: None,
            radius: radius::XL,
            pad: vec2(14.0, 12.0),
            shadows: elevation::glass_panel(dark),
            min_width: 0.0,
            width: Some(WIDTH),
        },
    }
}

pub struct Shown<R> {
    pub inner: R,
    pub dismissed: bool,
    pub rect: Rect,
}

#[must_use]
pub struct Popover {
    id: Id,
    anchor: Anchor,
    variant: Variant,
    width: Option<f32>,
    pad: Option<Vec2>,
}

impl Popover {
    /// Under `anchor`, centered, 4 below.
    pub fn new(id: Id, anchor: Rect) -> Self {
        Popover { id, anchor: Anchor { rect: anchor, side: Side::Bottom, align: Align::Center, offset: 4.0 }, variant: Variant::Default, width: Some(WIDTH), pad: None }
    }

    pub fn variant(mut self, v: Variant) -> Self {
        self.variant = v;
        self
    }

    pub fn side(mut self, side: Side, offset: f32) -> Self {
        self.anchor.side = side;
        self.anchor.offset = offset;
        self
    }

    pub fn align(mut self, a: Align) -> Self {
        self.anchor.align = a;
        self
    }

    /// `w-*`; `None` = the content's width.
    pub fn width(mut self, w: Option<f32>) -> Self {
        self.width = w;
        self
    }

    /// The padding (a call site's `p-0`, `p-1`…).
    pub fn pad(mut self, p: Vec2) -> Self {
        self.pad = Some(p);
        self
    }

    pub fn show<R>(self, ctx: &Context, add: impl FnOnce(&mut Ui) -> R) -> Shown<R> {
        let mut s = surface(self.variant, colors(ctx), is_dark(ctx));
        s.width = self.width;
        if let Some(p) = self.pad {
            s.pad = p;
        }
        let shown = float::show(ctx, self.id, self.anchor, &s, add);
        Shown { inner: shown.inner, dismissed: shown.dismissed, rect: shown.rect }
    }

    /// The popover of `trigger`: its click opens and closes it.
    pub fn toggle(trigger: &Response) -> Toggle {
        Toggle { trigger: trigger.clone(), pop: Popover::new(trigger.id.with("ds_popover"), trigger.rect) }
    }
}

pub struct Toggle {
    trigger: Response,
    pop: Popover,
}

impl Toggle {
    pub fn configure(mut self, f: impl FnOnce(Popover) -> Popover) -> Self {
        self.pop = f(self.pop);
        self
    }

    pub fn show<R>(self, add: impl FnOnce(&mut Ui) -> R) -> Option<R> {
        let ctx = self.trigger.ctx.clone();
        let key = self.trigger.id.with("ds_popover_open");
        let mut open = ctx.data(|d| d.get_temp::<bool>(key)).unwrap_or(false);
        if self.trigger.clicked() {
            open = !open;
        }
        if !open {
            ctx.data_mut(|d| d.insert_temp(key, false));
            return None;
        }
        let shown = self.pop.show(&ctx, add);
        ctx.data_mut(|d| d.insert_temp(key, !shown.dismissed));
        Some(shown.inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ds::tokens::{DARK, LIGHT};

    #[test]
    fn default_and_glass() {
        let s = surface(Variant::Default, &LIGHT, false);
        assert_eq!((s.fill, s.border, s.radius, s.pad, s.width), (LIGHT.popover, Some(LIGHT.border), 16.0, Vec2::splat(16.0), Some(288.0)));
        let g = surface(Variant::Glass, &DARK, true);
        assert_eq!((g.radius, g.pad, g.border), (14.0, vec2(14.0, 12.0), None));
        assert!(g.shadows[0].inset);
    }
}
