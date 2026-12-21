//! How to bring your agent (web features/agents/SetupInstructions.svelte, copy.ts): on a `card` with a border
//! (`rounded-surface p-4 space-y-3`), the title, the app first (its install line for the Terminal and Copiar, the
//! Windows .msi), "esperando seu agent conectar…" while it waits, then two folds: "Só esta sessão do Claude Code
//! (avançado)" (the prompt to paste) and "Claude.ai ou outro cliente" (the connector URL, `claude mcp add`, the full
//! guide). A copy says "Copiado".

use crate::ds::button::{Button, Size, Variant};
use crate::ds::{self, radius, weight};
use crate::i18n::tr;
use egui::{Frame, Margin, RichText, Stroke, Ui};
use std::time::{Duration, Instant};

/// The install line (SetupInstructions `install`).
pub fn install(origin: &str) -> String {
    format!("curl -fsSL {origin}/setup.sh | sh")
}

/// The one-session prompt (agents/model.ts connectPrompt).
pub fn connect_prompt(origin: &str, room: Option<&str>) -> String {
    match room {
        Some(r) => format!("Read {origin}/llms.txt and set up deco.chat for this project. Room: {origin}/b/{r}"),
        None => format!("Read {origin}/llms.txt and set up deco.chat for this project."),
    }
}

/// Draws the instructions; `copied` is when the last copy was (its "Copiado" shows 2 s).
pub fn instructions(ui: &mut Ui, origin: &str, room: Option<&str>, intro: bool, waiting: bool, copied: &mut Option<Instant>) {
    let c = ds::colors(ui.ctx());
    let mut copy: Option<String> = None;
    let code = |ui: &mut Ui, s: &str| {
        Frame::new().fill(c.muted).corner_radius(radius::CONTROL).inner_margin(Margin::same(12)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(RichText::new(s).monospace().size(crate::ds::text::XS.size).color(c.foreground)).wrap().selectable(true));
        });
    };
    let muted = |s: &str, size: f32| RichText::new(s).size(size).color(c.muted_foreground);
    Frame::new().fill(c.card).stroke(Stroke::new(1.0, c.border)).corner_radius(radius::SURFACE).inner_margin(Margin::same(16)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 12.0;
        if intro {
            ui.label(RichText::new(tr(if room.is_some() { "Traga seu agent pra esta sala" } else { "Conecte seu agent" })).font(ds::font(crate::ds::text::BASE.size, weight::SEMIBOLD)).color(c.foreground));
        }
        // the app first: it keeps a Claude in each room with no terminal
        ui.add(egui::Label::new(muted(tr("Instale o app deco.chat: cole isto no Terminal do Mac ou do Linux."), 14.0)).wrap());
        let line = install(origin);
        code(ui, &line);
        if ui.add(Button::new(tr("Copiar"))).clicked() {
            copy = Some(line);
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
        egui::CollapsingHeader::new(RichText::new(tr("Só esta sessão do Claude Code (avançado)")).size(crate::ds::text::SM.size).color(c.foreground)).id_salt("setup_session").show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(muted(tr("Cole no Claude Code, na pasta do projeto."), 14.0));
            let prompt = connect_prompt(origin, room);
            code(ui, &prompt);
            if ui.add(Button::new(tr("Copiar")).variant(Variant::Outline).size(Size::Sm)).clicked() {
                copy = Some(prompt);
            }
        });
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lines_are_the_webs() {
        assert_eq!(install("https://chat.example.com"), "curl -fsSL https://chat.example.com/setup.sh | sh");
        assert_eq!(connect_prompt("https://o", Some("r1")), "Read https://o/llms.txt and set up deco.chat for this project. Room: https://o/b/r1");
        assert_eq!(connect_prompt("https://o", None), "Read https://o/llms.txt and set up deco.chat for this project.");
    }
}
