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

#[cfg(test)]
mod tests {
    use super::*;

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
