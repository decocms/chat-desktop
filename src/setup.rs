//! How to bring your agent (web features/agents/SetupInstructions.svelte, copy.ts): on a `card` with a border
//! (`rounded-surface p-4 space-y-3`), the title, the onboarding's prompt line (your AI installs the app and connects it,
//! no terminal; Pamela, thread 84a670d1: in place of the install line and of "Só esta sessão do Claude Code"), the
//! Windows .msi, "esperando seu agent conectar…" while it waits, then the fold "Claude.ai ou outro cliente" (the
//! connector URL, `claude mcp add`, the full guide). A copy says "Copiado".

use crate::ds::button::{Button, Size, Variant};
use crate::ds::{self, radius, weight};
use crate::i18n::tr;
use egui::{Frame, Margin, RichText, Stroke, Ui};
use std::time::{Duration, Instant};

/// Draws the instructions; `prompt` is the onboarding's (`App::in_app_prompt`), `copied` when the last copy was (its
/// "Copiado" shows 2 s).
pub fn instructions(ui: &mut Ui, origin: &str, room: Option<&str>, prompt: &str, intro: bool, waiting: bool, copied: &mut Option<Instant>) {
    let c = ds::colors(ui.ctx());
    let mut copy: Option<String> = None;
    let muted = |s: &str, size: f32| RichText::new(s).size(size).color(c.muted_foreground);
    Frame::new().fill(c.card).stroke(Stroke::new(1.0, c.border)).corner_radius(radius::SURFACE).inner_margin(Margin::same(16)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 12.0;
        if intro {
            ui.label(RichText::new(tr(if room.is_some() { "Traga seu agent pra esta sala" } else { "Conecte seu agent" })).font(ds::font(crate::ds::text::BASE.size, weight::SEMIBOLD)).color(c.foreground));
        }
        // the onboarding's prompt (web PromptLine): one line, Copiar prompt
        ui.add(egui::Label::new(muted(tr("Cole este prompt numa conversa nova do Claude ou do ChatGPT: ele instala e conecta tudo pra você, sem terminal."), 14.0)).wrap());
        if prompt_line(ui, prompt, &c) {
            copy = Some(prompt.to_string());
        }
        if ui.add(egui::Label::new(RichText::new(tr("Windows: baixar .msi")).size(crate::ds::text::XS.size).underline().color(c.foreground)).sense(egui::Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            let _ = crate::open_url(&format!("{origin}/download"));
        }
        if copied.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) {
            ui.label(muted(tr("Copiado"), 14.0));
            ui.ctx().request_repaint_after(Duration::from_millis(500));
        }
        if waiting {
            ui.label(muted(tr("esperando seu agent conectar…"), 12.0));
        }
        egui::CollapsingHeader::new(RichText::new(tr("Claude.ai ou outro cliente")).size(crate::ds::text::SM.size).color(c.foreground)).id_salt("setup_other").show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            let mcp = format!("{origin}/mcp");
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Claude.ai:").strong().size(crate::ds::text::SM.size).color(c.foreground));
                ui.label(RichText::new(tr("Configurações → Conectores → Adicionar conector personalizado, e cole")).size(crate::ds::text::SM.size).color(c.foreground));
                ui.label(RichText::new(&mcp).monospace().size(crate::ds::text::SM.size).color(c.foreground));
                if ui.add(Button::new(tr("Copiar")).variant(Variant::Ghost).size(Size::Sm)).clicked() {
                    copy = Some(mcp.clone());
                }
            });
            let add = format!("claude mcp add --transport http deco-chat {origin}/mcp");
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(tr("Claude Code só com o conector:")).size(crate::ds::text::SM.size).color(c.foreground));
                ui.label(RichText::new(&add).monospace().size(crate::ds::text::SM.size).color(c.foreground));
                if ui.add(Button::new(tr("Copiar")).variant(Variant::Ghost).size(Size::Sm)).clicked() {
                    copy = Some(add.clone());
                }
            });
            if ui.add(egui::Label::new(RichText::new(tr("Guia completo (llms.txt) →")).size(crate::ds::text::SM.size).underline().color(c.foreground)).sense(egui::Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                let _ = crate::open_url(&format!("{origin}/llms.txt"));
            }
        });
    });
    if let Some(s) = copy {
        ui.ctx().copy_text(s);
        *copied = Some(Instant::now());
    }
}

/// The prompt on one truncated line in a muted box, "Copiar prompt" at its right (web welcome/PromptLine.svelte); true
/// when the button was clicked.
fn prompt_line(ui: &mut Ui, prompt: &str, c: &ds::tokens::Colors) -> bool {
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 40.0), egui::Sense::hover());
    ui.painter().rect_filled(r, radius::CONTROL, c.muted);
    let button = Button::new(tr("Copiar prompt")).variant(Variant::Secondary).size(Size::Sm).leading(crate::icons::Icon::Copy).id(egui::Id::new("setup_prompt_copy"));
    let bs = button.measure(ui);
    let b = egui::Rect::from_center_size(egui::pos2(r.right() - 6.0 - bs.x / 2.0, r.center().y), bs);
    let clicked = ui.put(b, button).clicked();
    let line = prompt.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut job = egui::text::LayoutJob::simple_singleline(line, egui::FontId::monospace(12.0), c.foreground);
    job.wrap = egui::text::TextWrapping::truncate_at_width((b.left() - r.left() - 20.0).max(20.0));
    let g = ui.fonts_mut(|f| f.layout_job(job));
    ui.painter().galley(egui::pos2(r.left() + 12.0, r.center().y - g.size().y / 2.0), g, c.foreground);
    clicked
}
