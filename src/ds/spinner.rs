//! The one spinner (web lib/studio/Spinner.svelte, spinner.ts; @decocms/ui `spinner.tsx`): a ring at 20 % of its
//! colour with an arc of it on top, the same drawing as the web's SVG (viewBox 100: the ring 9 units thick, the arc from
//! about 10 o'clock to 2 o'clock, round ends), one turn a second. Under reduced motion it slows to 1.5 s a turn instead
//! of stopping (Studio: it carries information). Its colour is the text's around it (`color`, default muted).
//! A drop-in for `egui::Spinner`: `Spinner::new().size(14.0).color(c)`.

use egui::{Color32, Pos2, Response, Sense, Shape, Stroke, Ui, Vec2, Widget};
use std::f32::consts::PI;

/// The SVG's arc, in degrees clockwise from 3 o'clock (y down): its start near the top, its end right of it.
const ARC_FROM: f32 = -100.0;
const ARC_TO: f32 = -15.0;
/// The ring's thickness over the spinner's size (the SVG's 9.1 of 100).
const THICK: f32 = 0.091;

/// Seconds a turn: 1, or 1.5 with reduced motion (spinner.ts `motion-reduce:[animation-duration:1.5s]`).
pub fn period(reduced: bool) -> f64 {
    if reduced { 1.5 } else { 1.0 }
}

/// The arc's turn at `t` seconds, radians, in the looping marks' steps (motion::loop_frame).
pub fn angle(t: f64, reduced: bool) -> f32 {
    let (p, t) = (period(reduced), super::motion::stepped(t));
    ((t % p) / p) as f32 * 2.0 * PI
}

/// Paints the spinner centred at `c`, `size` across, at turn `turn` (radians).
pub fn paint(painter: &egui::Painter, c: Pos2, size: f32, color: Color32, turn: f32) {
    let w = (size * THICK).max(1.0);
    let r = size / 2.0 - w / 2.0;
    painter.circle_stroke(c, r, Stroke::new(w, color.gamma_multiply(0.2)));
    let n = 24;
    let (a, b) = (ARC_FROM.to_radians() + turn, ARC_TO.to_radians() + turn);
    let pts: Vec<Pos2> = (0..=n).map(|i| {
        let t = a + (b - a) * i as f32 / n as f32;
        c + Vec2::new(t.cos(), t.sin()) * r
    }).collect();
    // round ends, as the SVG's
    painter.circle_filled(pts[0], w / 2.0, color);
    painter.circle_filled(pts[n], w / 2.0, color);
    painter.add(Shape::line(pts, Stroke::new(w, color)));
}

pub struct Spinner {
    size: Option<f32>,
    color: Option<Color32>,
}

impl Spinner {
    pub fn new() -> Self {
        Self { size: None, color: None }
    }
    pub fn size(mut self, size: f32) -> Self {
        self.size = Some(size);
        self
    }
    pub fn color(mut self, color: Color32) -> Self {
        self.color = Some(color);
        self
    }
}

impl Widget for Spinner {
    fn ui(self, ui: &mut Ui) -> Response {
        // size-7 (28) is the web's default; the text's height where none is given, as egui's
        let size = self.size.unwrap_or_else(|| ui.style().spacing.interact_size.y);
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
        if ui.is_rect_visible(rect) {
            super::motion::loop_frame(ui.ctx());
            let reduced = super::motion::reduce_motion();
            let color = self.color.unwrap_or_else(|| super::colors(ui.ctx()).muted_foreground);
            paint(ui.painter(), rect.center(), size, color, angle(ui.input(|i| i.time), reduced));
        }
        resp
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_turn_a_second_slower_with_reduced_motion() {
        assert!(angle(0.0, false).abs() < 1e-6);
        assert!((angle(0.6, false) - 1.2 * PI).abs() < 1e-4);
        assert_eq!(angle(0.46, false), angle(0.59, false), "held within a step");
        assert!(angle(3.0, false).abs() < 1e-4, "whole turns are back at the start");
        assert!((angle(0.75, true) - PI).abs() < 1e-4, "1.5 s a turn: half of it at 0.75 s");
        assert!(angle(0.5, true) > 0.0, "reduced motion still turns");
    }
}
