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

impl<P> Stack<P> {
    /// A new navigation away from `from`: back returns there; forward is gone, as in a browser.
    pub fn visit(&mut self, from: P) {
        self.back.push(from);
        self.forward.clear();
    }

    /// Where back goes from `here` (None: nowhere; `here` is left untouched).
    pub fn back(&mut self, here: P) -> Option<P> {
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
        let to = self.forward.pop()?;
        self.back.push(here);
        Some(to)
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
}
