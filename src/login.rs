//! The login screen (web/features/auth/LoginPage.svelte in AuthFrame): a normal launch with no person session
//! shows only this, never a half-working app. "Entrar com a deco" runs the loopback OAuth in the browser
//! (person.rs); the app goes live as soon as it returns.

use crate::{i18n::tr, md::semibold, theme::Palette};
use eframe::egui::{self, Align2, Color32, FontId, Rect, Sense, Stroke, TextureHandle, Vec2, pos2, vec2};

#[derive(Default)]
pub struct State {
    /// The network thread said whether a person session exists.
    pub checked: bool,
    /// The browser login is open.
    pub waiting: bool,
    pub error: Option<String>,
    logo: Option<TextureHandle>,
}

/// Draws the screen; true when "Entrar com a deco" was clicked.
pub fn screen(ui: &mut egui::Ui, p: &Palette, s: &mut State) -> bool {
    let full = ui.max_rect();
    ui.painter().rect_filled(full, 0.0, p.background);
    crate::window_drag(ui, Rect::from_min_max(full.min, pos2(full.max.x, full.min.y + 40.0)), "login_drag");
    let logo = s.logo.get_or_insert_with(|| {
        let img = image::load_from_memory(include_bytes!("../assets/icon.png")).expect("assets/icon.png").into_rgba8();
        let size = [img.width() as usize, img.height() as usize];
        ui.ctx().load_texture("login-logo", egui::ColorImage::from_rgba_unmultiplied(size, &img), Default::default())
    });
    // AuthFrame: a card, max-w-md (448), p-8, gap-6, centred
    let (pad, gap, w) = (32.0, 24.0, 448f32.min(full.width() - 32.0));
    let body = w - 2.0 * pad;
    let err_h = s.error.as_ref().map_or(0.0, |_| gap + 40.0);
    let h = pad + 32.0 + gap + 32.0 + gap + 24.0 + gap + 36.0 + err_h + pad;
    let card = Rect::from_center_size(full.center(), vec2(w, h));
    let painter = ui.painter();
    painter.rect(card, 12.0, p.card, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    let x = card.left() + pad;
    let mut y = card.top() + pad;
    // brand: logo + deco.chat (text-lg semibold)
    let img = Rect::from_min_size(pos2(x, y), Vec2::splat(32.0));
    painter.image(logo.id(), img, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    painter.text(pos2(x + 40.0, y + 16.0), Align2::LEFT_CENTER, "deco.chat", semibold(18.0), p.foreground);
    y += 32.0 + gap;
    painter.text(pos2(x, y + 16.0), Align2::LEFT_CENTER, tr("Entrar"), semibold(24.0), p.foreground);
    y += 32.0 + gap;
    let line = if s.waiting { tr("Continue no navegador para entrar…") } else if s.checked { tr("Suas salas e seus amigos te esperando.") } else { tr("Carregando…") };
    painter.text(pos2(x, y + 12.0), Align2::LEFT_CENTER, line, FontId::proportional(14.0), p.muted_fg);
    y += 24.0 + gap;
    let button = Rect::from_min_size(pos2(x, y), vec2(body, 36.0));
    let ready = s.checked && !s.waiting;
    let r = ui.interact(button, egui::Id::new("login_button"), if ready { Sense::click() } else { Sense::hover() });
    let fill = if !ready { p.primary.gamma_multiply(0.5) } else if r.hovered() { p.primary.gamma_multiply(0.9) } else { p.primary };
    painter.rect_filled(button, 8.0, fill);
    painter.text(button.center(), Align2::CENTER_CENTER, tr("Entrar com a deco"), semibold(14.0), p.primary_fg);
    if ready {
        r.clone().on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    if let Some(e) = &s.error {
        let at = pos2(x, button.bottom() + gap);
        let galley = painter.layout(e.clone(), FontId::proportional(13.0), p.bad, body);
        painter.galley(at, galley, p.bad);
    }
    if !s.checked || s.waiting {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
    }
    ready && r.clicked()
}
