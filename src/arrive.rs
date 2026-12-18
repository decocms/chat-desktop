//! A new row of the chat pops in (web chat/arrivals.ts + Chat.svelte `animate-row-arrive`): its height opens from 0,
//! it fades in and grows from 96 % at its top, 360 ms on `--vb-ease-out-quint`. Your message arrives as you send it;
//! the room's copy that replaces it has the same key (its client_id), so it does not pop in again.
//!
//! A row arrives when it is newer than every row drawn before it in the same room and thread. These do not:
//! - the rows of the first draw of a room or thread (a switch to another one too),
//! - older rows a page loads above (lower ids),
//! - a row drawn again (an edit, a receipt, a reaction: the same key),
//! - a batch of more than ARRIVAL_BATCH new rows at once (a catch-up after a reconnect, not a live append),
//! - rows drawn while the room is not live (the cache), and the first live draw after it.

use crate::ds::motion;
use egui::emath::TSTransform;
use egui::{Rect, Ui, UiBuilder, pos2, vec2};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// More new rows than this at once is a catch-up: no motion.
pub const ARRIVAL_BATCH: usize = 3;
/// `--animate-row-arrive: row-arrive 360ms var(--vb-ease-out-quint)`.
pub const ARRIVE: Duration = Duration::from_millis(360);
/// `--vb-ease-out-quint`.
pub const EASE_OUT_QUINT: [f32; 4] = [0.23, 1.0, 0.32, 1.0];
/// An unsent row while it goes (Message.svelte `opacity-55` on the quote and the row, `transition-opacity duration-200`).
pub const SENDING_OPACITY: f32 = 0.55;
pub const FADE_SECS: f32 = 0.2;

/// A row for `see`: its key (`c:<client_id>` for yours, `m:<id>`) and the id it is ordered by (an unsent one: just
/// after the room's newest).
pub struct Seen<'a> {
    pub key: &'a str,
    pub id: f64,
}

#[derive(Default)]
pub struct Arrivals {
    scope: String,
    newest: f64,
    was_live: bool,
    drawn: HashSet<String>,
    /// The rows popping in, since when.
    fresh: HashMap<String, Instant>,
    /// Each popping row's full height, from the frame before (its first frame opens from 0 anyway).
    heights: HashMap<String, f32>,
}

impl Arrivals {
    /// The rows of `scope` (room:thread) drawn this frame, oldest first: which of them arrived. Gives the same answer
    /// when it is called again with the same rows.
    pub fn see(&mut self, scope: &str, rows: &[Seen], live: bool, motion: bool, now: Instant) {
        let top = rows.iter().map(|r| r.id).fold(f64::NEG_INFINITY, f64::max);
        let settled = self.was_live;
        self.was_live = live;
        let before = std::mem::replace(&mut self.drawn, rows.iter().map(|r| r.key.to_string()).collect());
        if scope != self.scope {
            self.scope = scope.to_string();
            self.newest = top;
            self.fresh.clear();
            self.heights.clear();
            return;
        }
        let added: Vec<&Seen> = rows.iter().filter(|r| r.id > self.newest && !before.contains(r.key)).collect();
        if motion && live && settled && added.len() <= ARRIVAL_BATCH {
            for r in added {
                self.fresh.entry(r.key.to_string()).or_insert(now);
            }
        }
        self.newest = self.newest.max(top);
        // done, or no longer drawn: a plain row again
        self.fresh.retain(|k, at| self.drawn.contains(k) && now.duration_since(*at) < ARRIVE && motion);
        self.heights.retain(|k, _| self.fresh.contains_key(k));
    }

    /// How far `key` is into its arrival (0..1, linear), or None when it is a plain row.
    pub fn progress(&self, key: &str, now: Instant) -> Option<f32> {
        self.fresh.get(key).map(|at| (now.duration_since(*at).as_secs_f32() / ARRIVE.as_secs_f32()).min(1.0))
    }

    pub fn height(&self, key: &str) -> f32 {
        self.heights.get(key).copied().unwrap_or(0.0)
    }

    pub fn set_height(&mut self, key: &str, h: f32) {
        if self.fresh.contains_key(key) {
            self.heights.insert(key.to_string(), h);
        }
    }
}

/// Draws a row with `add`, popping in when `t` (its progress) is given: clipped to its opening height (`full`, its
/// height the frame before), faded and scaled from 96 % at its top centre. Returns what `add` did and the row's full
/// height.
pub fn row<R>(ui: &mut Ui, t: Option<f32>, full: f32, add: impl FnOnce(&mut Ui) -> R) -> (R, f32) {
    let Some(t) = t else {
        let top = ui.cursor().top();
        let r = add(ui);
        return (r, ui.cursor().top() - top);
    };
    ui.ctx().request_repaint();
    let e = motion::bezier(EASE_OUT_QUINT, t);
    let at = ui.cursor().min;
    let w = ui.available_width();
    let mut child = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(at, vec2(w, f32::INFINITY))).layout(*ui.layout()));
    let clip = Rect::from_min_max(pos2(ui.clip_rect().left(), at.y), pos2(ui.clip_rect().right(), at.y + full * e));
    child.set_clip_rect(clip.intersect(ui.clip_rect()));
    child.multiply_opacity(e);
    let s = 0.96 + 0.04 * e;
    let origin = pos2(at.x + w / 2.0, at.y);
    let r = child.with_visual_transform(TSTransform::new(origin.to_vec2() * (1.0 - s), s), add).inner;
    let h = child.min_rect().height();
    ui.allocate_space(vec2(w, h * e));
    (r, h)
}
