//! A keyed list's rows slide to their new places when the order changes (web lib/components/flipList.ts, FLIP), so a
//! thread that jumps to the top of the room's list on a new message is seen moving there: each row that moved is drawn
//! from where it was to its new place in `SECS` (220 ms, the web's cubic-bezier(0.23, 1, 0.32, 1)). A slide still
//! running starts the next one from where the row is drawn. Another list (another room, chip or search) does not slide
//! (the web's `forget`), nor anything with reduced motion (the system's, `ds::motion::reduce_motion`).
//!
//! egui lays the rows out where they are now; `Flip::row` says how far from there to draw one, and `shift` moves the
//! shapes the row painted by that much (their clip stays: the list's).

use crate::ds::motion;
use egui::emath::TSTransform;
use egui::layers::ShapeIdx;
use egui::{Context, Id, LayerId, vec2};
use std::collections::HashMap;

/// web FLIP_MS.
const SECS: f64 = 0.22;
/// web `cubic-bezier(0.23, 1, 0.32, 1)`.
const EASE: [f32; 4] = [0.23, 1.0, 0.32, 1.0];

#[derive(Clone, Copy, Debug)]
struct Slot {
    /// Its place in the list (from the list's top), as laid out.
    y: f32,
    /// How far from `y` it was drawn when its slide started, and when (0: none).
    from: f32,
    at: f64,
    /// The frame that saw it last.
    seen: u64,
}

impl Slot {
    fn offset(&self, now: f64) -> f32 {
        let t = ((now - self.at) / SECS) as f32;
        if t >= 1.0 { 0.0 } else { self.from * (1.0 - motion::bezier(EASE, t)) }
    }
}

/// One list's rows, kept in egui's memory under the list's id.
#[derive(Clone, Default)]
pub struct Flip {
    scope: String,
    frame: u64,
    rows: HashMap<String, Slot>,
}

impl Flip {
    /// The list `id` showing `scope` (its room, chip, search) this frame: another scope forgets the places.
    pub fn begin(ctx: &Context, id: Id, scope: &str) {
        ctx.data_mut(|d| {
            let f = d.get_temp_mut_or_default::<Flip>(id);
            if f.scope != scope {
                f.scope = scope.to_string();
                f.rows.clear();
            }
            f.frame += 1;
            let frame = f.frame;
            // rows that left the list go (they come back without a slide)
            f.rows.retain(|_, s| s.seen + 1 >= frame);
        });
    }

    /// Row `key` laid out `y` from the list's top: how far from there to draw it now.
    pub fn row(ctx: &Context, id: Id, key: &str, y: f32) -> f32 {
        let now = ctx.input(|i| i.time);
        let still = motion::reduce_motion();
        let dy = ctx.data_mut(|d| {
            let f = d.get_temp_mut_or_default::<Flip>(id);
            let frame = f.frame;
            let slot = f.rows.entry(key.to_string()).or_insert(Slot { y, from: 0.0, at: 0.0, seen: frame });
            if !still && (slot.y - y).abs() >= 1.0 {
                // it moved: from where it is drawn now (mid-slide too) to its new place
                let drawn = slot.y + slot.offset(now);
                *slot = Slot { y, from: drawn - y, at: now, seen: frame };
            }
            slot.y = y;
            slot.seen = frame;
            if still { 0.0 } else { slot.offset(now) }
        });
        if dy != 0.0 {
            ctx.request_repaint();
        }
        dy
    }

    /// Where the next shape of `layer` goes: a row's first.
    pub fn mark(ctx: &Context, layer: LayerId) -> ShapeIdx {
        ctx.graphics(|g| g.get(layer).map_or(ShapeIdx(0), |l| l.next_idx()))
    }

    /// Moves the shapes of `layer` from `start` (`mark`) down by `dy`, their clip as it was.
    pub fn shift(ctx: &Context, layer: LayerId, start: ShapeIdx, dy: f32) {
        if dy == 0.0 {
            return;
        }
        let t = TSTransform::from_translation(vec2(0.0, dy));
        ctx.graphics_mut(|g| {
            let Some(list) = g.get_mut(layer) else { return };
            for i in start.0..list.next_idx().0 {
                list.mutate_shape(ShapeIdx(i), |c| c.shape.transform(t));
            }
        });
    }
}
