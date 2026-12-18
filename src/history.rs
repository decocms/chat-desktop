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
