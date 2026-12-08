//! Back and forward, like a browser's history (the web's router pushes an entry for every room, thread and the home):
//! a visit records where you were and drops what back had left; back and forward trade the place you are in.

pub struct Stack<P> {
    back: Vec<P>,
    forward: Vec<P>,
}

impl<P> Default for Stack<P> {
    fn default() -> Self {
        Self { back: vec![], forward: vec![] }
    }
}

impl<P: PartialEq> Stack<P> {
    /// A new navigation away from `from`: back returns there; forward is gone, as in a browser.
    pub fn visit(&mut self, from: P) {
        self.back.push(from);
        self.forward.clear();
    }

    /// Where back goes from `here` (None: nowhere; `here` is left untouched).
    pub fn back(&mut self, here: P) -> Option<P> {
        // a place equal to this one (left next to it by a forgotten room) isn't a step
        while self.back.last() == Some(&here) {
            self.back.pop();
        }
        let to = self.back.pop()?;
        self.forward.push(here);
        Some(to)
    }

    /// Back with nothing behind that still moved (a thread up to its room): forward returns to `here`.
    pub fn left(&mut self, here: P) {
        self.forward.push(here);
    }

    /// Where forward goes from `here`: what the last back left.
    pub fn forward(&mut self, here: P) -> Option<P> {
        while self.forward.last() == Some(&here) {
            self.forward.pop();
        }
        let to = self.forward.pop()?;
        self.back.push(here);
        Some(to)
    }

    /// Drops the places `keep` refuses from both ways (a room archived or left); two equal places that end up next to
    /// each other count once.
    pub fn retain(&mut self, keep: impl Fn(&P) -> bool) {
        for v in [&mut self.back, &mut self.forward] {
            v.retain(|p| keep(p));
            v.dedup();
        }
    }

    /// Every place either way.
    pub fn places(&self) -> impl Iterator<Item = &P> {
        self.back.iter().chain(&self.forward)
    }

    /// The oldest place back can reach.
    pub fn oldest(&self) -> Option<&P> {
        self.back.first()
    }
}

/// A two-finger horizontal swipe from egui's wheel events: right (natural scrolling) of 120 pt or more is back, left is
/// forward, once per gesture. winit reports the momentum after the fingers lift (`momentumPhase` Began/Ended) as a second
/// Start..End, so a Start right after an End continues the same gesture instead of starting one (it counted twice: back
/// went back two places).
pub struct Swipe {
    /// Points moved this gesture; NaN outside one, after a vertical move, or once it fired.
    dx: f32,
    /// When the last gesture's fingers lifted (egui input time, s).
    ended: f64,
}

impl Default for Swipe {
    fn default() -> Self {
        Self { dx: f32::NAN, ended: f64::NEG_INFINITY }
    }
}

impl Swipe {
    /// The momentum starts within a frame or two of the lift; a new gesture needs the fingers down again.
    const MOMENTUM: f64 = 0.25;

    /// One wheel event at `now`: Some(true) = back, Some(false) = forward.
    pub fn feed(&mut self, phase: egui::TouchPhase, delta: egui::Vec2, now: f64) -> Option<bool> {
        match phase {
            egui::TouchPhase::Start if now - self.ended > Self::MOMENTUM => self.dx = 0.0,
            egui::TouchPhase::Start => {}
            egui::TouchPhase::Move if delta.y.abs() > delta.x.abs() => self.dx = f32::NAN,
            egui::TouchPhase::Move => self.dx += delta.x,
            egui::TouchPhase::End | egui::TouchPhase::Cancel => {
                self.ended = now;
                if self.dx.abs() >= 120.0 {
                    let back = self.dx > 0.0;
                    self.dx = f32::NAN;
                    return Some(back);
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_swipe_and_its_momentum_go_back_once() {
        use egui::{TouchPhase::*, vec2};
        let mut s = Swipe::default();
        let gesture = |s: &mut Swipe, t: f64, dx: f32| {
            let mut out = vec![s.feed(Start, vec2(0.0, 0.0), t)];
            out.extend((0..4).map(|i| s.feed(Move, vec2(dx / 4.0, 1.0), t + 0.01 * i as f64)));
            out.push(s.feed(End, vec2(0.0, 0.0), t + 0.05));
            out.into_iter().flatten().collect::<Vec<_>>()
        };
        // fingers 150 pt right, then macOS's momentum (Start..End again at once, 300 pt more): one back
        assert_eq!(gesture(&mut s, 0.0, 150.0), [true]);
        assert_eq!(gesture(&mut s, 0.06, 300.0), [] as [bool; 0]);
        // a short swipe whose momentum carries it past 120: one back, when it gets there
        assert_eq!(gesture(&mut s, 2.0, 80.0), [] as [bool; 0]);
        assert_eq!(gesture(&mut s, 2.06, 80.0), [true]);
        // a new gesture later: counts again; left is forward; vertical scrolling is neither
        assert_eq!(gesture(&mut s, 4.0, 150.0), [true]);
        assert_eq!(gesture(&mut s, 6.0, -150.0), [false]);
        assert_eq!(s.feed(Start, vec2(0.0, 0.0), 8.0), None);
        assert_eq!(s.feed(Move, vec2(200.0, 300.0), 8.01), None);
        assert_eq!(s.feed(End, vec2(0.0, 0.0), 8.02), None);
    }

    #[test]
    fn back_and_forward_walk_the_visits_and_a_new_visit_drops_forward() {
        let mut h = Stack::default();
        h.visit("home");
        h.visit("a");
        // at b: back to a, back home, forward to a, forward to b, nothing further
        assert_eq!(h.back("b"), Some("a"));
        assert_eq!(h.back("a"), Some("home"));
        assert_eq!(h.back("home"), None);
        assert_eq!(h.forward("home"), Some("a"));
        assert_eq!(h.forward("a"), Some("b"));
        assert_eq!(h.forward("b"), None);
        assert_eq!(h.back("b"), Some("a"));
        h.visit("a");
        assert_eq!(h.forward("c"), None);
        assert_eq!(h.oldest(), Some(&"home"));
    }

    #[test]
    fn a_forgotten_place_leaves_both_ways() {
        let mut h = Stack::default();
        for p in ["home", "a", "gone", "a"] {
            h.visit(p);
        }
        assert_eq!(h.back("b"), Some("a"));
        h.retain(|p| *p != "gone");
        // home, a | b: the two a's around "gone" are one now
        assert_eq!(h.places().copied().collect::<Vec<_>>(), ["home", "a", "b"]);
        assert_eq!(h.back("a"), Some("home"), "the a next to here isn't a step");
    }
}
