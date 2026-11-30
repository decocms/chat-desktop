//! `DECO_PROBE=<check>`: the parity bench's interaction checks (bench/bench.ts). Once the room has loaded,
//! it feeds a scripted input sequence into egui (one batch per frame, through eframe's raw_input_hook),
//! then main.rs judges the app's state and prints `{"probe":…,"pass":…,"detail":…}` and exits.
//! Targets come from `hits`: rects the UI records under stable names while it draws.

use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, TouchPhase, Vec2, vec2};
use std::collections::{HashMap, VecDeque};

pub type Hits = HashMap<String, Rect>;

/// One frame's input, or a target found by name when the script gets there (a toolbar drawn only on hover, a menu
/// drawn only once opened): `At(name, true)` clicks its centre, `At(name, false)` only moves the pointer there.
pub enum Step {
    Ev(Vec<Event>),
    At(String, bool),
}

pub struct Probe {
    pub name: String,
    frames: Option<VecDeque<Step>>,
    /// Frames spent waiting on an `At` target.
    waited: u32,
    pub left: u32,
    /// A number the verdict compares against (doc width before a drag, scroll offset before a wheel).
    pub before: f32,
    /// What Enter sent: the probe swallows posts, nothing reaches the server.
    pub sent: Option<String>,
}

pub fn click(at: Pos2) -> Vec<Vec<Event>> {
    let b = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    vec![vec![Event::PointerMoved(at)], vec![b(true)], vec![b(false)]]
}

pub fn key(k: Key, m: Modifiers) -> Vec<Vec<Event>> {
    let e = |pressed| Event::Key { key: k, physical_key: None, pressed, repeat: false, modifiers: m };
    vec![vec![e(true)], vec![e(false)]]
}

fn drag(from: Pos2, dx: f32) -> Vec<Vec<Event>> {
    let b = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    let mut f = vec![vec![Event::PointerMoved(from)], vec![b(from, true)]];
    for i in 1..=6 {
        f.push(vec![Event::PointerMoved(from + vec2(dx * i as f32 / 6.0, 0.0))]);
    }
    f.push(vec![b(from + vec2(dx, 0.0), false)]);
    f
}

fn wheel(at: Pos2, delta: Vec2) -> Vec<Vec<Event>> {
    let w = |phase, d| Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: d, phase, modifiers: Modifiers::NONE };
    let mut f = vec![vec![Event::PointerMoved(at)], vec![w(TouchPhase::Start, Vec2::ZERO)]];
    for _ in 0..6 {
        f.push(vec![w(TouchPhase::Move, delta / 6.0)]);
    }
    f.push(vec![w(TouchPhase::End, Vec2::ZERO)]);
    f
}

impl Probe {
    pub fn from_env() -> Option<Self> {
        let name = std::env::var("DECO_PROBE").ok()?;
        Some(Self { name, frames: None, waited: 0, left: 20, before: f32::NAN, sent: None })
    }

    pub fn started(&self) -> bool {
        self.frames.is_some()
    }

    /// Builds the script once the targets are on screen; None while one is missing (keeps waiting).
    pub fn start(&mut self, hits: &Hits) -> bool {
        let at = |k: &str| hits.get(k).map(|r| r.center());
        let messages = at("messages");
        let script: Option<Vec<Vec<Event>>> = match self.name.as_str() {
            "back_cmd_bracket" => Some(key(Key::OpenBracket, Modifiers::COMMAND)),
            "back_mouse_button" => messages.map(|m| {
                let b = |pressed| Event::PointerButton { pos: m, button: PointerButton::Extra1, pressed, modifiers: Modifiers::NONE };
                vec![vec![Event::PointerMoved(m)], vec![b(true)], vec![b(false)]]
            }),
            // natural scrolling: fingers moving right move the content right (positive x)
            "back_swipe" => messages.map(|m| wheel(m, vec2(240.0, 0.0))),
            "doc_drag_resize" => at("doc_handle").map(|h| drag(h, -120.0)),
            "doc_resize_clamp" => at("doc_handle").map(|h| drag(h, 2000.0)),
            "doc_width_persists" => match (at("doc_handle"), at("doc_toggle")) {
                (Some(h), Some(t)) => Some([drag(h, -100.0), click(t), vec![vec![]; 4], click(t)].concat()),
                _ => None,
            },
            "doc_toggle_button" => at("doc_toggle").map(click),
            "thread_back_button" => at("thread_back").map(click),
            "messages_scroll" => messages.map(|m| wheel(m, vec2(0.0, 600.0))),
            // up past the first loaded message: the live list asks the socket for the page before it
            "older_on_scroll" => messages.map(|m| [wheel(m, vec2(0.0, 30000.0)), vec![vec![]; 4], wheel(m, vec2(0.0, 30000.0))].concat()),
            "composer_enter_sends" => at("composer").map(|c| {
                [click(c), vec![vec![Event::Text("enviado pelo bench".into())]], key(Key::Enter, Modifiers::NONE)].concat()
            }),
            "composer_shift_enter_newline" => at("composer").map(|c| {
                [
                    click(c),
                    vec![vec![Event::Text("a".into())]],
                    key(Key::Enter, Modifiers::SHIFT),
                    vec![vec![Event::Text("b".into())]],
                ]
                .concat()
            }),
            "epic_open_from_sidebar" => at("epic_row").map(click),
            "task_toggle" => at("task_check").map(click),
            "thread_card_opens" => at("thread_card").map(click),
            "message_hover_toolbar" => at("message").map(|m| vec![vec![Event::PointerMoved(m)], vec![], vec![]]),
            name if name.starts_with("write_") => {
                let steps = crate::actions::probe_script(name);
                self.frames = Some(steps.into());
                return true;
            }
            _ => Some(vec![]),
        };
        match script {
            Some(s) => {
                self.frames = Some(s.into_iter().map(Step::Ev).collect());
                true
            }
            None => false,
        }
    }

    /// The next frame's events; None once the script is over. A named target not drawn yet waits (up to 10 s).
    pub fn next(&mut self, hits: &Hits) -> Option<Vec<Event>> {
        let q = self.frames.as_mut()?;
        match q.pop_front()? {
            Step::Ev(e) => Some(e),
            Step::At(name, press) => match hits.get(&name).filter(|r| r.is_positive()) {
                Some(r) => {
                    let c = r.center();
                    let f = if press { click(c) } else { vec![vec![Event::PointerMoved(c)], vec![], vec![]] };
                    for e in f.into_iter().rev() {
                        q.push_front(Step::Ev(e));
                    }
                    Some(vec![])
                }
                None => {
                    self.waited += 1;
                    if self.waited > 600 {
                        self.report(false, &format!("target {name} was never drawn"));
                    }
                    q.push_front(Step::At(name, press));
                    Some(vec![])
                }
            },
        }
    }

    pub fn report(&self, pass: bool, detail: &str) -> ! {
        let j = serde_json::json!({"probe": self.name, "pass": pass, "detail": detail});
        println!("{j}");
        std::process::exit(0)
    }
}
