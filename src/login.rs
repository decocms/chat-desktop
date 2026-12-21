//! The login screen, first step of the guided onboarding (onboarding.rs). Figma "Branding Exploration Nov 26",
//! node 410-2087: the deco green (`brand-green-dark`, #07401a) with the brand's lightning bolt at 10 % lime and a
//! rough edge (its `feTurbulence` texture, exported from Figma as `assets/onboarding/bolt.png`), Dex at the bottom
//! left (`dex.webp`), and a white card in the middle: the deco logo (48), "Boas-vindas ao deco.chat" (24 medium),
//! the line under it (16 muted), 40 apart, and "Entrar com a deco" as a 56 px pill. A normal launch with no person
//! session shows only this, never a half-working app; the button runs the loopback OAuth in the browser (person.rs)
//! and the app goes live as soon as it returns.
//!
//! While the browser is open the person is never stuck on it (Pamela, Dec 2026: closing the browser left the app
//! waiting with nothing to click): the button becomes "Abrir o navegador de novo" (the same login's page again) and
//! "Cancelar" takes the screen back; after 5 minutes the login ends by itself ("O login no navegador expirou.").
//! With more than one browser on the Mac, "Abrir em" picks which one (browsers.rs); picked while waiting, the page
//! opens there at once.
//!
//! A failed login is a pill under the card (Figma 410-2164: `destructive` on its 6 % tint, the triangle icon, radius
//! 20): what happened in words a person reads (`Issue`), "Tentar de novo" at its right, and "Ver detalhes" for the
//! raw error, folded by default.

use crate::ds::button::{self, Button, Size as BtnSize, Variant};
use crate::ds::motion::{COLOR_SECS, ease_out_cubic, reduce_motion};
use crate::ds::tooltip::DsTooltip;
use crate::ds::{self, radius, weight};
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::md::semibold;
use crate::theme::{Palette, mix};
use eframe::egui::{self, Align2, Color32, Context, FontId, Id, Rect, Sense, Stroke, TextureHandle, Vec2, pos2, vec2};

#[derive(Default)]
pub struct State {
    /// The network thread said whether a person session exists.
    pub checked: bool,
    /// The browser login is open (person.rs `login_begin`; "Cancelar" and the 5-minute wait end it).
    pub waiting: bool,
    pub error: Option<String>,
    /// The raw error is unfolded under its message.
    details: bool,
}

/// The brand pictures from the Figma frame, decoded once per context.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Art {
    /// The deco mark, positive (lime in a green outline): on white. 192 px for a 48 pt slot.
    Logo,
    /// The negative mark (green in a lime outline, Figma `deco logo` name=d, type=outline, color=negative): on the
    /// green and on dark surfaces.
    LogoNegative,
    /// The bolt over the green, the frame's right side (1477 × 1800, 2×).
    Bolt,
    /// Dex, the capybara, cut as the frame shows him (1330 × 566, 2×).
    Dex,
}

impl Art {
    fn bytes(self) -> &'static [u8] {
        match self {
            Art::Logo => include_bytes!("../assets/onboarding/logo.png"),
            Art::LogoNegative => include_bytes!("../assets/onboarding/logo-negative.png"),
            Art::Bolt => include_bytes!("../assets/onboarding/bolt.png"),
            Art::Dex => include_bytes!("../assets/onboarding/dex.webp"),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Art::Logo => "onboarding-logo",
            Art::LogoNegative => "onboarding-logo-negative",
            Art::Bolt => "onboarding-bolt",
            Art::Dex => "onboarding-dex",
        }
    }
}

/// `a`'s texture (loaded on first use, kept in the context's memory).
pub fn art(ctx: &Context, a: Art) -> TextureHandle {
    let id = Id::new(("onboarding_art", a.name()));
    if let Some(t) = ctx.data(|d| d.get_temp::<TextureHandle>(id)) {
        return t;
    }
    let img = image::load_from_memory(a.bytes()).expect("assets/onboarding").into_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let t = ctx.load_texture(a.name(), egui::ColorImage::from_rgba_unmultiplied(size, &img), egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    t
}

/// The brand green (`--vb-brand-green-dark`), the same in both themes.
pub fn green(ctx: &Context) -> Color32 {
    ds::colors(ctx).brand_foreground
}

/// The green and its bolt over `rect` (the bolt's height is the rect's, at its right edge, as in the frame).
pub fn backdrop(ui: &egui::Ui, rect: Rect) {
    let ctx = ui.ctx();
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, 0.0, green(ctx));
    let bolt = art(ctx, Art::Bolt);
    let [w, h] = bolt.size().map(|v| v as f32);
    let size = vec2(rect.height() * w / h, rect.height());
    // the export's last column is the frame's edge, a lighter line: left out
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0 - 2.0 / w, 1.0));
    painter.image(bolt.id(), Rect::from_min_size(pos2(rect.right() - size.x, rect.top()), size), uv, Color32::WHITE);
}

/// What a failed login means for the person, from the raw error (person.rs `login` and reqwest's words).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Issue {
    /// No network, the server's address, a refused or timed out connection.
    Offline,
    /// The browser said no (`access_denied`, the person closed the consent).
    Cancelled,
    /// The browser login was left open for 5 minutes.
    TimedOut,
    /// The server answered, but not as a login needs (a 5xx, no `person` scope, a broken register).
    Server,
    Unknown,
}

impl Issue {
    pub fn of(raw: &str) -> Issue {
        let r = raw.to_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| r.contains(w));
        if has(&["login recusado", "access_denied", "login cancelado"]) {
            Issue::Cancelled
        } else if has(&["não terminou em 5 minutos", "5 minutos"]) {
            Issue::TimedOut
        } else if has(&["connection refused", "connect error", "error sending request", "dns error", "sem endereço", "timed out", "network is unreachable", "os error"]) {
            Issue::Offline
        } else if has(&["escopo", "registro sem client_id", "sem access_token", " 50", "502", "503", "504", "500"]) {
            Issue::Server
        } else {
            Issue::Unknown
        }
    }

    /// The pill's words.
    pub fn message(self) -> &'static str {
        match self {
            Issue::Offline => tr("Não consegui conectar ao deco.chat. Confira sua internet."),
            Issue::Cancelled => tr("Você cancelou o login no navegador."),
            Issue::TimedOut => tr("O login no navegador expirou."),
            Issue::Server => tr("O deco.chat está com problema agora. Tente daqui a pouco."),
            Issue::Unknown => tr("Não deu pra entrar."),
        }
    }
}

/// `pill`'s height for `msg` (and the raw error, unfolded) in `width`.
fn pill_layout(ui: &egui::Ui, msg: &str, raw: Option<&str>, width: f32, p: &Palette) -> (std::sync::Arc<egui::Galley>, Option<std::sync::Arc<egui::Galley>>, f32) {
    // icon 24 + gap 8 at the left, "Tentar de novo" (≈ 120) + gap 12 at the right, padding 16
    let text_w = (width - 32.0 - 32.0 - 132.0).max(80.0);
    let g = ui.painter().layout(msg.to_owned(), ds::font(crate::ds::text::BASE.size, weight::REGULAR), p.destructive, text_w);
    let raw = raw.map(|r| ui.painter().layout(r.to_owned(), FontId::monospace(12.0), p.muted_fg, width - 32.0 - 32.0));
    // the text row (≥ 32 for the button), the "Ver detalhes" line (20), the raw block
    let h = 16.0 + g.size().y.max(32.0) + 4.0 + 20.0 + raw.as_ref().map_or(0.0, |r| 8.0 + r.size().y) + 12.0;
    (g, raw, h)
}

/// What the screen asks for this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    None,
    /// "Entrar com a deco" or "Tentar de novo".
    Login,
    /// "Abrir o navegador de novo" (or another browser picked) while the login waits.
    Reopen,
    /// "Cancelar": back to "Entrar com a deco".
    Cancel,
}

/// Draws the screen.
pub fn screen(ui: &mut egui::Ui, p: &Palette, s: &mut State) -> Act {
    let full = ui.max_rect();
    let ctx = ui.ctx().clone();
    backdrop(ui, full);
    crate::window_drag(ui, Rect::from_min_max(full.min, pos2(full.max.x, full.min.y + 40.0)), "login_drag");
    // Dex at the bottom left: 665 × 283 in a 900 high frame, smaller with the window
    let dex = art(&ctx, Art::Dex);
    let k = (full.height() / 900.0).clamp(0.55, 1.0);
    let dex_size = vec2(665.0, 283.0) * k;
    ui.painter().image(dex.id(), Rect::from_min_size(pos2(full.left(), full.bottom() - dex_size.y), dex_size), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);

    // the card: px-40 py-64, 40 between logo / words / button, radius 24
    let w = 520f32.min(full.width() - 32.0);
    let (pad_x, pad_y, gap) = (40.0, 64.0, 40.0);
    let body = w - 2.0 * pad_x;
    // "Abrir em" under the button with more than one browser: 12 + its field (32)
    let browsers = crate::browsers::installed();
    let picker = s.checked && browsers.len() > 1;
    // then the sign-up hint (12 + its line, 20), or "Cancelar" while the browser is open (12 + 40)
    let foot = if s.waiting { 12.0 + 40.0 } else { 12.0 + 20.0 };
    let card_h = pad_y + 48.0 + gap + 32.0 + 8.0 + 24.0 + gap + 56.0 + if picker { 12.0 + 32.0 } else { 0.0 } + foot + pad_y;
    let issue = s.error.as_deref().map(Issue::of);
    let pill = issue.map(|i| pill_layout(ui, i.message(), s.error.as_deref().filter(|_| s.details), w, p));
    let total = card_h + pill.as_ref().map_or(0.0, |(_, _, h)| 8.0 + h);
    let card = Rect::from_min_size(pos2(full.center().x - w / 2.0, full.center().y - total / 2.0), vec2(w, card_h));
    let painter = ui.painter().clone();
    crate::ds::elevation::paint_outer(&painter, card, radius::XL3, &crate::ds::elevation::SHADOW_LG);
    painter.rect_filled(card, radius::XL3, p.card);
    let x = card.left() + pad_x;
    let mut y = card.top() + pad_y;
    // the positive mark on the white card, the negative one on the dark card
    let mark = if ds::is_dark(&ctx) { Art::LogoNegative } else { Art::Logo };
    painter.image(art(&ctx, mark).id(), Rect::from_min_size(pos2(x, y), Vec2::splat(48.0)), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    y += 48.0 + gap;
    painter.text(pos2(x, y + 16.0), Align2::LEFT_CENTER, tr("Boas-vindas ao deco.chat"), ds::font(crate::ds::text::XL2.size, weight::MEDIUM), p.foreground);
    y += 32.0 + 8.0;
    let line = if s.waiting {
        tr("Continue no navegador para entrar…")
    } else if s.checked {
        // for someone new and someone back alike (Rafael, Dec 2026: "seus amigos te esperando" was wrong for a new account)
        tr("Converse com seu time e com os agents.")
    } else {
        tr("Carregando…")
    };
    painter.text(pos2(x, y + 12.0), Align2::LEFT_CENTER, line, ds::font(crate::ds::text::BASE.size, weight::REGULAR), p.muted_fg);
    y += 24.0 + gap;

    // "Entrar com a deco": the frame's 56 px pill (the DS's primary colors; Button's largest size is 48); while the
    // browser is open, "Abrir o navegador de novo"
    let btn = Rect::from_min_size(pos2(x, y), vec2(body, 56.0));
    let ready = s.checked;
    let r = ui.interact(btn, Id::new("login_button"), if ready { Sense::click() } else { Sense::hover() });
    let c = ds::colors(&ctx);
    let t = ctx.animate_bool_with_time_and_easing(Id::new("login_button_hover"), ready && r.hovered(), if reduce_motion() { 0.0 } else { COLOR_SECS }, ease_out_cubic);
    let rest = button::look(Variant::Default, false, false, c, ds::is_dark(&ctx));
    let hover = button::look(Variant::Default, true, false, c, ds::is_dark(&ctx));
    let fill = rest.fill.lerp_to_gamma(hover.fill, t);
    painter.rect_filled(btn, radius::BUTTON.min(28.0), if ready { fill } else { fill.gamma_multiply(0.5) });
    let label = if s.waiting { tr("Abrir o navegador de novo") } else { tr("Entrar com a deco") };
    painter.text(btn.center(), Align2::CENTER_CENTER, label, ds::font(crate::ds::text::BASE.size, weight::MEDIUM), rest.fg);
    if ready {
        r.clone().on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    let mut act = match (ready && r.clicked(), s.waiting) {
        (false, _) => Act::None,
        (true, false) => Act::Login,
        (true, true) => Act::Reopen,
    };
    let mut y = btn.bottom();
    // "Abrir em [Safari ▾]": the system's default first; the choice is kept (browsers.rs)
    if picker {
        let row = Rect::from_min_size(pos2(x, y + 12.0), vec2(body, 32.0));
        let lg = painter.layout_no_wrap(tr("Abrir em").to_owned(), ds::font(crate::ds::text::SM.size, weight::REGULAR), p.muted_fg);
        painter.galley(pos2(x, row.center().y - lg.size().y / 2.0), lg.clone(), p.muted_fg);
        let field = Rect::from_min_max(pos2(x + lg.size().x + 12.0, row.top()), row.max);
        let names: Vec<String> = browsers.iter().map(|b| b.name.clone()).collect();
        let at = crate::browsers::chosen();
        let picked = ui.new_child(egui::UiBuilder::new().max_rect(field)).push_id("login_browser", |ui| crate::ds::select::select(ui, Id::new("login_browser"), &names[at], &names, Some(at))).inner;
        if let Some(i) = picked.filter(|&i| i != at) {
            crate::browsers::choose(&browsers[i].path);
            // picked while the browser is open: the page goes to the new one now
            if s.waiting {
                act = Act::Reopen;
            }
        }
        y = row.bottom();
    }
    if s.waiting {
        // "Cancelar": the login ends, the screen goes back to "Entrar com a deco"
        let at = Rect::from_min_size(pos2(x, y + 12.0), vec2(body, 40.0));
        let cancel = Button::new(tr("Cancelar")).variant(Variant::Outline).size(BtnSize::Lg).full_width();
        if ui.new_child(egui::UiBuilder::new().max_rect(at)).add(cancel).clicked() {
            act = Act::Cancel;
        }
    } else {
        // the same login makes the account: say so to someone new
        painter.text(pos2(x, y + 12.0 + 10.0), Align2::LEFT_CENTER, tr("Primeira vez? Sua conta é criada nesse mesmo login."), ds::font(13.0, weight::REGULAR), p.muted_fg);
    }

    if let Some((msg, raw, h)) = pill {
        let rect = Rect::from_min_size(pos2(card.left(), card.bottom() + 8.0), vec2(w, h));
        let tint = mix(p.card, p.destructive, if ds::is_dark(&ctx) { 0.14 } else { 0.06 });
        painter.rect_filled(rect, radius::XL2, tint);
        let row_h = msg.size().y.max(32.0);
        let row_c = rect.top() + 16.0 + row_h / 2.0;
        icons::paint(&painter, Rect::from_center_size(pos2(rect.left() + 16.0 + 12.0, row_c), Vec2::splat(24.0)), Icon::AlertTriangle, 22.0, p.destructive);
        let tx = rect.left() + 16.0 + 24.0 + 8.0;
        painter.galley(pos2(tx, row_c - msg.size().y / 2.0), msg, p.destructive);
        // "Tentar de novo": a small outline pill at the row's right
        let retry = Button::new(tr("Tentar de novo")).variant(Variant::Outline).size(BtnSize::Sm);
        let bw = retry.measure(ui).x;
        let at = Rect::from_min_size(pos2(rect.right() - 16.0 - bw, row_c - 14.0), vec2(bw, 28.0));
        if ui.new_child(egui::UiBuilder::new().max_rect(at)).add_enabled_ui(ready && !s.waiting, |ui| retry.show(ui)).inner.clicked() {
            act = Act::Login;
        }
        // "Ver detalhes" / "Ocultar detalhes": the raw error, for whoever helps
        let fold = if s.details { tr("Ocultar detalhes") } else { tr("Ver detalhes") };
        let fy = rect.top() + 16.0 + row_h + 4.0;
        let fg = painter.layout_no_wrap(fold.to_owned(), ds::font(crate::ds::text::XS.size, weight::MEDIUM), p.muted_fg);
        let fr = Rect::from_min_size(pos2(tx, fy), vec2(fg.size().x, 20.0));
        let fresp = ui.interact(fr, Id::new("login_details"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let fc = if fresp.hovered() { p.foreground } else { p.muted_fg };
        painter.galley(pos2(fr.left(), fr.center().y - fg.size().y / 2.0), fg, fc);
        if fresp.hovered() {
            painter.hline(fr.x_range(), fr.center().y + 8.0, Stroke::new(1.0, fc));
        }
        if fresp.clicked() {
            s.details = !s.details;
        }
        if let Some(raw) = raw {
            let rr = Rect::from_min_size(pos2(tx, fr.bottom() + 8.0), raw.size());
            ui.interact(rr, Id::new("login_raw"), Sense::hover()).ds_tooltip(tr("O erro original, pra mandar pra quem for te ajudar."));
            painter.galley(rr.min, raw, p.muted_fg);
        }
    }
    if !s.checked || s.waiting {
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }
    act
}

/// The session expired while the app was open (person.rs `Expired`): a calm bar over the composer, in the web's look
/// (a bordered card, rounded 12, the warning dot, a small primary button), never the raw error. The room stays on its
/// cache; "Entrar de novo" runs the same browser login as the screen above; while it waits, "Abrir o navegador de
/// novo" and "Cancelar" (never stuck on the browser). What was clicked, and the main button's rect.
pub fn session_bar(ui: &mut egui::Ui, p: &Palette, s: &State) -> (Act, Rect) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 48.0), Sense::hover());
    let painter = ui.painter();
    painter.rect(rect, radius::XL, p.card, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    let label = semibold(crate::ds::text::SM.size);
    let g = painter.layout_no_wrap(if s.waiting { tr("Abrir o navegador de novo") } else { tr("Entrar de novo") }.into(), label.clone(), p.primary_fg);
    let button = Rect::from_min_size(pos2(rect.right() - 10.0 - g.size().x - 24.0, rect.center().y - 15.0), vec2(g.size().x + 24.0, 30.0));
    let r = ui.interact(button, egui::Id::new("session_relogin"), Sense::click());
    let fill = if r.hovered() { crate::theme::mix(p.primary, p.background, 0.15) } else { p.primary };
    let painter = ui.painter().clone();
    painter.rect_filled(button, radius::MD, fill);
    painter.galley(button.center() - g.size() / 2.0, g, p.primary_fg);
    let mut act = match (r.clicked(), s.waiting) {
        (false, _) => Act::None,
        (true, false) => Act::Login,
        (true, true) => Act::Reopen,
    };
    r.on_hover_cursor(egui::CursorIcon::PointingHand);
    // "Cancelar" at the button's left while the browser is open
    let mut text_right = button.left();
    if s.waiting {
        let cancel = Button::new(tr("Cancelar")).variant(Variant::Ghost).size(BtnSize::Sm);
        let cw = cancel.measure(ui).x;
        let at = Rect::from_min_size(pos2(button.left() - 6.0 - cw, rect.center().y - 14.0), vec2(cw, 28.0));
        if ui.new_child(egui::UiBuilder::new().max_rect(at)).add(cancel).clicked() {
            act = Act::Cancel;
        }
        text_right = at.left();
    }
    let dot = pos2(rect.left() + 18.0, rect.center().y);
    painter.circle_filled(dot, 4.0, if s.error.is_some() { p.bad } else { p.warning });
    // the title, then why or what to do (the browser is open; the login failed), cut to the room left by the button
    let (sub, sub_c) = match (&s.error, s.waiting) {
        // the why (OAuth, network) only on hover: the bar stays calm
        (Some(_), _) => (tr("Não deu pra entrar. Tente de novo."), p.bad),
        (None, true) => (tr("Continue no navegador para entrar…"), p.muted_fg),
        (None, false) => (tr("Entre de novo pra enviar e receber mensagens."), p.muted_fg),
    };
    let mut job = egui::text::LayoutJob::default();
    job.append(tr("Sua sessão expirou"), 0.0, egui::TextFormat::simple(label, p.foreground));
    job.append(&format!(" · {sub}"), 0.0, egui::TextFormat::simple(crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::REGULAR), sub_c));
    job.wrap = egui::text::TextWrapping::truncate_at_width(text_right - 12.0 - (dot.x + 12.0));
    let g = ui.fonts_mut(|f| f.layout_job(job));
    ui.painter().galley(pos2(dot.x + 12.0, rect.center().y - g.size().y / 2.0), g, p.foreground);
    if let Some(e) = &s.error {
        ui.interact(rect, egui::Id::new("session_bar_why"), Sense::hover()).ds_tooltip(e);
    }
    if s.waiting {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
    }
    (act, button)
}
