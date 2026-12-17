//! The update's card at the sidebar's foot (and its line in the menu bar panel): "Nova versão", then the download as
//! a slim lime bar, then "Pronto · Reiniciar agora" (Thales, Dec 2026: an update at Slack's or Discord's level, the
//! app never closing on its own). Calm: nothing moves but the bar with the bytes, so no frames of its own (the
//! capybara that walked on the bar is gone, Thales: "não ficou legal"). States: tray_menu.rs `View`.

use crate::ds::tooltip::DsTooltip;
use crate::ds::{self, radius};
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::theme::{self, Palette};
use crate::tray_menu::{Relogin, View};
use egui::{Align2, Color32, Painter, Rect, Sense, Stroke, Vec2, pos2, vec2};

/// The card's height (the foot reserves it and 2 pt more); 0 when nothing shows.
pub fn card_height(v: &View) -> f32 {
    match v {
        View::Ready { later: true, .. } => 0.0,
        View::Downloading { .. } => 48.0,
        _ => 48.0,
    }
}

/// The slim bar: `frac` of `track` filled (None: size unknown, the track alone; the MB beside it count), lime.
pub fn track(painter: &Painter, track: Rect, frac: Option<f32>, p: &Palette, dark: bool) {
    let h = track.height();
    painter.rect_filled(track, h / 2.0, theme::mix(p.border, p.muted_fg, 0.25));
    let fill = if dark { p.brand } else { theme::mix(p.brand, Color32::from_rgb(0x07, 0x40, 0x1a), 0.2) };
    if let Some(f) = frac.map(|f| f.clamp(0.0, 1.0)).filter(|f| *f > 0.0) {
        painter.rect_filled(Rect::from_min_size(track.min, vec2((track.width() * f).max(h), h)), h / 2.0, fill);
    }
}

/// The 28 pt tile at a card's left with `icon` in it, the card's text starting 44 pt in.
fn tile(painter: &Painter, rect: Rect, icon: Icon, fill: Color32, fg: Color32) {
    let tile = Rect::from_center_size(pos2(rect.left() + 24.0, rect.center().y), Vec2::splat(28.0));
    painter.rect_filled(tile, radius::MD, fill);
    icons::paint(painter, tile, icon, 16.0, fg);
}

/// "12 de 56 MB".
pub fn megabytes(got: u64, total: u64) -> String {
    let mb = |b: u64| (b as f64 / 1_000_000.0).round() as u64;
    if total == 0 { format!("{} MB", mb(got)) } else { format!("{} {} {} MB", mb(got), tr("de"), mb(total)) }
}

/// Draws the card for `v` in `rect` (from `card_height`), `salt` its widget ids. The item a click sends (`update`,
/// `restart`, `later`, …), if one was clicked.
pub fn card(ui: &mut egui::Ui, rect: Rect, v: &View, salt: &str, p: &Palette) -> Option<String> {
    let painter = ui.painter().clone();
    let dark = ui.visuals().dark_mode;
    let brand_fg = Color32::from_rgb(0x07, 0x40, 0x1a); // --vb-brand-foreground
    let dim = |c: Color32| Color32::from_rgb((c.r() as f32 * 0.95) as u8, (c.g() as f32 * 0.95) as u8, (c.b() as f32 * 0.95) as u8); // hover:brightness-95
    let id = egui::Id::new((salt, "update_card"));
    let tx = rect.left() + 44.0;
    match v {
        View::Ready { later: true, .. } => None,
        View::Offer { id: item } => {
            let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            painter.rect_filled(rect, radius::MD, if resp.hovered() { dim(p.brand) } else { p.brand });
            tile(&painter, rect, Icon::Refresh, brand_fg, p.brand);
            painter.text(pos2(tx, rect.center().y - 8.0), Align2::LEFT_CENTER, tr("Nova versão"), ds::body(ds::weight::SEMIBOLD), brand_fg);
            painter.text(pos2(tx, rect.center().y + 9.0), Align2::LEFT_CENTER, tr("Clique pra atualizar"), ds::meta(), brand_fg);
            resp.clicked().then(|| item.clone())
        }
        View::Downloading { frac, got, total, verifying, .. } => {
            painter.rect(rect, radius::MD, p.background, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
            let (l, r) = (rect.left() + 12.0, rect.right() - 12.0);
            let title = if *verifying { tr("Verificando atualização…") } else { tr("Baixando atualização…") };
            painter.text(pos2(l, rect.top() + 15.0), Align2::LEFT_CENTER, title, ds::body(ds::weight::SEMIBOLD), p.foreground);
            let right = match frac {
                _ if *verifying => String::new(),
                Some(f) => format!("{}%", (f * 100.0).floor() as u32),
                None => megabytes(*got, *total),
            };
            painter.text(pos2(r, rect.top() + 15.0), Align2::RIGHT_CENTER, right, ds::meta(), p.muted_fg);
            let bar = Rect::from_min_max(pos2(l, rect.bottom() - 15.0), pos2(r, rect.bottom() - 10.0));
            track(&painter, bar, if *verifying { Some(1.0) } else { *frac }, p, dark);
            ui.interact(rect, id, Sense::hover()).ds_tooltip(megabytes(*got, *total));
            None
        }
        View::Ready { version, .. } => {
            let later = egui::Rect::from_min_max(pos2(rect.right() - 64.0, rect.top()), rect.max);
            let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            let lresp = ui.interact(later, id.with("later"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            painter.rect_filled(rect, radius::MD, if resp.hovered() && !lresp.hovered() { dim(p.brand) } else { p.brand });
            tile(&painter, rect, Icon::Check, brand_fg, p.brand);
            painter.text(pos2(tx, rect.center().y - 8.0), Align2::LEFT_CENTER, tr("Pronto · Reiniciar agora"), ds::body(ds::weight::SEMIBOLD), brand_fg);
            painter.text(pos2(tx, rect.center().y + 9.0), Align2::LEFT_CENTER, format!("deco.chat {version}"), ds::meta(), brand_fg);
            let g = painter.layout_no_wrap(tr("Depois").into(), ds::meta(), brand_fg);
            let at = pos2(rect.right() - 12.0 - g.size().x, rect.center().y + 9.0 - g.size().y / 2.0);
            if lresp.hovered() {
                painter.hline(at.x..=at.x + g.size().x, at.y + g.size().y, Stroke::new(1.0, brand_fg));
            }
            painter.galley(at, g, brand_fg);
            if lresp.clicked() {
                Some("later".into())
            } else {
                resp.clicked().then(|| "restart".into())
            }
        }
        View::Applying => {
            painter.rect_filled(rect, radius::MD, p.brand);
            tile(&painter, rect, Icon::Refresh, brand_fg, p.brand);
            painter.text(pos2(tx, rect.center().y - 8.0), Align2::LEFT_CENTER, tr("Reiniciando…"), ds::body(ds::weight::SEMIBOLD), brand_fg);
            painter.text(pos2(tx, rect.center().y + 9.0), Align2::LEFT_CENTER, tr("Volta na mesma sala"), ds::meta(), brand_fg);
            None
        }
        View::Failed => {
            let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            painter.rect(rect, radius::MD, if resp.hovered() { p.sidebar_accent } else { p.background }, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
            tile(&painter, rect, Icon::CircleAlert, p.muted, p.muted_fg);
            painter.text(pos2(tx, rect.center().y - 8.0), Align2::LEFT_CENTER, tr("Não deu para baixar"), ds::body(ds::weight::SEMIBOLD), p.foreground);
            painter.text(pos2(tx, rect.center().y + 9.0), Align2::LEFT_CENTER, tr("Tentar de novo"), ds::meta(), p.link);
            resp.clicked().then(|| "update".into())
        }
    }
}

/// The agents' card's height in a foot (tray_menu.rs `Relogin`), 0 when they are fine.
pub fn relogin_height(r: Relogin) -> f32 {
    match r {
        Relogin::Fine => 0.0,
        Relogin::Failed => 88.0,
        _ => 72.0,
    }
}

/// The agents' card ("Os agents desta máquina estão desconectados"), over your agent's row: the line, the error after a
/// failed try, and "Reconectar" (the whole card is the button) or "Abrindo o navegador…". True = clicked.
pub fn relogin_card(ui: &mut egui::Ui, rect: Rect, r: Relogin, first: bool, salt: &str, p: &Palette) -> bool {
    let painter = ui.painter().clone();
    let can = matches!(r, Relogin::Needed | Relogin::Failed);
    let resp = ui.interact(rect, egui::Id::new((salt, "relogin_card", ui.layer_id())) /* the home draws a foot over the room's: one id per layer */, if can { Sense::click() } else { Sense::hover() });
    let resp = if can { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
    painter.rect(rect, radius::MD, if resp.hovered() && can { p.sidebar_accent } else { p.background }, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    let t = Rect::from_min_size(pos2(rect.left() + 10.0, rect.top() + 10.0), Vec2::splat(28.0));
    painter.rect_filled(t, radius::MD, p.muted);
    icons::paint(&painter, t, Icon::CircleAlert, 16.0, p.warning);
    let (tx, w) = (rect.left() + 44.0, rect.width() - 56.0);
    // a first run (the CLI never had a session) is asked to connect, not told it is disconnected (paper cut 1)
    let (line, action) = crate::tray_menu::relogin_words(first);
    let g = painter.layout(line.into(), ds::body(ds::weight::SEMIBOLD), p.foreground, w);
    let mut y = rect.top() + 10.0;
    painter.galley(pos2(tx, y), g.clone(), p.foreground);
    y += g.size().y.min(36.0) + 4.0;
    if r == Relogin::Failed {
        painter.text(pos2(tx, y), Align2::LEFT_TOP, if first { tr("Não deu para conectar") } else { tr("Não deu para reconectar") }, ds::meta(), p.destructive);
        y += 16.0;
    }
    let (action, c) = if can { (action, p.link) } else { (tr("Abrindo o navegador…"), p.muted_fg) };
    painter.text(pos2(tx, y), Align2::LEFT_TOP, action, ds::meta(), c);
    can && resp.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shapes(frac: Option<f32>) -> Vec<egui::Shape> {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(Default::default(), |ui| {
            track(ui.painter(), Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 5.0)), frac, &theme::LIGHT, false);
        });
        out.textures_delta.clear();
        out.shapes.into_iter().map(|c| c.shape).collect()
    }

    /// The bar is the track and its fill, nothing more (no sprite on it); the fill follows the download.
    #[test]
    fn track_is_the_bar_alone() {
        assert_eq!(shapes(None).len(), 1, "size unknown: the track alone");
        assert_eq!(shapes(Some(0.0)).len(), 1);
        let s = shapes(Some(0.42));
        assert_eq!(s.len(), 2, "track + fill");
        let fill = s[1].visual_bounding_rect();
        assert!((fill.width() - 84.0).abs() < 0.6, "{fill:?}");
        assert!(s.iter().all(|s| s.visual_bounding_rect().height() <= 5.5), "nothing above the bar");
    }

    /// No state asks for frames of its own: what changes is the download, whose progress wakes the app.
    #[test]
    fn no_frames_of_its_own() {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let states = [
            View::Offer { id: "update".into() },
            View::Downloading { version: "1".into(), frac: None, got: 0, total: 0, verifying: false },
            View::Downloading { version: "1".into(), frac: Some(0.42), got: 1, total: 2, verifying: false },
            View::Ready { version: "1".into(), later: false },
            View::Applying,
            View::Failed,
        ];
        for v in &states {
            // the first passes lay out fonts and sizes; the third is a steady frame
            for _ in 0..3 {
                let mut out = ctx.run_ui(Default::default(), |ui| {
                    let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(260.0, card_height(v)));
                    card(ui, rect, v, "t", &theme::LIGHT);
                });
                out.textures_delta.clear();
            }
            assert!(!ctx.has_requested_repaint(), "{v:?} keeps repainting");
        }
    }

    /// The agents' card: room in the foot only while they are off; clicks only when "Reconectar" shows.
    #[test]
    fn relogin_card_states() {
        assert_eq!(relogin_height(Relogin::Fine), 0.0);
        assert!(relogin_height(Relogin::Failed) > relogin_height(Relogin::Needed), "the error line takes room");
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        for r in [Relogin::Needed, Relogin::Opening, Relogin::Failed] {
            for _ in 0..3 {
                let mut out = ctx.run_ui(Default::default(), |ui| {
                    let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(256.0, relogin_height(r)));
                    assert!(!relogin_card(ui, rect, r, false, "t", &theme::LIGHT), "no click, no login");
                });
                out.textures_delta.clear();
            }
            assert!(!ctx.has_requested_repaint(), "{r:?} keeps repainting");
        }
    }

    #[test]
    fn card_heights() {
        assert_eq!(card_height(&View::Offer { id: "update".into() }), 48.0);
        assert_eq!(card_height(&View::Downloading { version: "1".into(), frac: None, got: 0, total: 0, verifying: false }), 48.0, "no room for a sprite over the bar");
        assert_eq!(card_height(&View::Ready { version: "1".into(), later: false }), 48.0);
        assert_eq!(card_height(&View::Ready { version: "1".into(), later: true }), 0.0, "Depois: the card steps aside");
        assert_eq!(megabytes(12_400_000, 56_298_659), format!("12 {} 56 MB", tr("de")));
        assert_eq!(megabytes(3_000_000, 0), "3 MB");
    }
}
