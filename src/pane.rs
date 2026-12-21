//! What every list in the side panel shares (web lib/components PaneHeader, PaneEmpty): the count in its pill beside
//! the title, and the tab with nothing in it yet (its icon, what will be here, the action, "Peça pro seu Claude").

use crate::App;
use crate::ds::button::Button;
use crate::ds::{self, elevation, radius, text, weight};
use crate::i18n::tr;
use crate::icons::Icon;
use egui::{Align2, Rect, Sense, pos2, vec2};

/// The web's `Badge` (default): a 22 px pill, `card` with `shadow-edge`, 12/500. Its left edge at `x`, centred on `y`.
pub(crate) fn count_pill(ui: &egui::Ui, x: f32, y: f32, n: usize) -> Rect {
    let c = ds::colors(ui.ctx());
    let g = crate::ds::tabular(ui.painter(), n.to_string(), ds::font(text::XS.size, weight::MEDIUM), c.foreground);
    let r = Rect::from_min_size(pos2(x, y - 11.0), vec2((g.size().x + 16.0).max(22.0), 22.0));
    elevation::paint_outer(ui.painter(), r, 11.0, &elevation::edge(ds::is_dark(ui.ctx()), c));
    ui.painter().rect_filled(r, radius::XL, c.card);
    ui.painter().text(r.center(), Align2::CENTER_CENTER, n.to_string(), ds::font(text::XS.size, weight::MEDIUM), c.foreground);
    r
}

/// What was clicked in an empty tab.
#[derive(Default)]
pub(crate) struct EmptyClicks {
    pub action: bool,
    /// Where the action's button is, when there is one.
    pub at: Option<Rect>,
    pub ask: bool,
}

/// An empty tab: the icon's tile, the title, why it helps, then the two ways in (`action`: do it yourself; `ask`: the
/// prompt for your Claude, which a click puts in the composer and never sends).
pub(crate) fn empty(ui: &mut egui::Ui, icon: Icon, title: &str, about: &str, action: Option<(Icon, &str)>, ask: Option<&str>) -> EmptyClicks {
    // PaneEmpty: the DS EmptyState inline, the ask under it (ds/empty_state.rs)
    let mut out = EmptyClicks::default();
    let w = ui.available_width().min(320.0);
    let state = ds::empty_state::EmptyState::new(title).icon(icon).description(about).size(ds::empty_state::Size::Inline);
    state.show(ui, |ui| {
        // the tab's own action (PaneEmpty `buttonComponent`: a default-size button), then the ask (`children`)
        if let Some((icon, label)) = action {
            ui.add_space(16.0);
            let b = ui.add(Button::new(label).leading(icon));
            (out.action, out.at) = (b.clicked(), Some(b.rect));
        }
        if let Some(prompt) = ask {
            ui.add_space(16.0);
            out.ask = ask_box(ui, w, prompt);
        }
    });
    out
}

/// "✻ Peça pro seu Claude “…”", on the agent's tint.
fn ask_box(ui: &mut egui::Ui, w: f32, prompt: &str) -> bool {
    let c = ds::colors(ui.ctx());
    let mut job = egui::text::LayoutJob::simple(format!("“{prompt}”"), ds::body(weight::REGULAR), c.foreground, w - 24.0 - 20.0);
    job.sections[0].format.line_height = Some(19.0); // leading-snug
    let g = ui.painter().layout_job(job);
    let (r, resp) = ui.allocate_exact_size(vec2((g.size().x + 44.0).min(w), 8.0 + 16.0 + g.size().y + 8.0), Sense::click());
    ui.painter().rect_filled(r, radius::XL, c.agent_claude.gamma_multiply(if resp.hovered() { 0.15 } else { 0.10 }));
    ui.painter().text(pos2(r.left() + 12.0, r.top() + 8.0), Align2::LEFT_TOP, "✻", ds::body(weight::SEMIBOLD), c.agent_claude_text);
    ui.painter().text(pos2(r.left() + 32.0, r.top() + 8.0), Align2::LEFT_TOP, tr("Peça pro seu Claude"), ds::meta(), c.muted_foreground);
    ui.painter().galley(pos2(r.left() + 32.0, r.top() + 24.0), g, c.foreground);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// The draft with `prompt` after it (web `addPrompt`, `withDraft`); None when it is there already.
pub(crate) fn with_prompt(draft: &str, prompt: &str) -> Option<String> {
    if draft.contains(prompt) {
        return None;
    }
    let before = draft.trim_end();
    Some(if before.is_empty() { prompt.to_string() } else { format!("{before}\n\n{prompt}") })
}

impl App {
    /// "Peça pro seu Claude": the prompt goes after what is in the open thread's composer, and the composer takes the
    /// focus. Nothing is sent.
    pub(crate) fn ask_claude(&mut self, ctx: &egui::Context, prompt: &str) {
        if let Some(text) = with_prompt(&self.draft, prompt) {
            self.draft = text;
        }
        ctx.memory_mut(|m| m.request_focus(egui::Id::from("composer")));
    }
}
