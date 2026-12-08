//! The update's card at the sidebar's foot (and its line in the menu bar panel): "Nova versão", then the download as
//! a slim bar with a capybara walking on it, then "Pronto · Reiniciar agora" with the capybara sitting under a yuzu
//! (Thales, Dec 2026: an update at Slack's or Discord's level, the app never closing on its own). The capybara is drawn
//! here in egui shapes (no picture): a 4-frame walk, still with reduced motion (its place on the bar still follows the
//! download). States: tray_menu.rs `View`.

use crate::ds::tooltip::DsTooltip;
use crate::ds::{self, radius};
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::theme::{self, Palette};
use crate::tray_menu::View;
use egui::{Align2, Color32, CornerRadius, Painter, Pos2, Rect, Sense, Stroke, Vec2, pos2, vec2};

/// The card's height (the foot reserves it and 2 pt more); 0 when nothing shows.
pub fn card_height(v: &View) -> f32 {
    match v {
        View::Ready { later: true, .. } => 0.0,
        View::Downloading { .. } => 66.0,
        _ => 48.0,
    }
}

/// The capybara's pose.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pose {
    /// Walking, frame 0..4.
    Walk(u8),
    /// Sitting, a yuzu on its head when `yuzu`.
    Sit { yuzu: bool },
}

/// The walk's frame at `t` seconds (8 a second), 0 when still.
pub fn walk_frame(t: f64, still: bool) -> u8 {
    if still { 0 } else { ((t * 8.0) as u64 % 4) as u8 }
}

/// The capybara's colours: warm browns, a touch lighter on dark surfaces.
struct Fur {
    body: Color32,
    shade: Color32,
    face: Color32,
    eye: Color32,
}

fn fur(dark: bool) -> Fur {
    if dark {
        Fur { body: Color32::from_rgb(0xC0, 0x8A, 0x58), shade: Color32::from_rgb(0x8E, 0x62, 0x3A), face: Color32::from_rgb(0xA8, 0x76, 0x48), eye: Color32::from_rgb(0x24, 0x18, 0x10) }
    } else {
        Fur { body: Color32::from_rgb(0xA2, 0x6E, 0x3E), shade: Color32::from_rgb(0x74, 0x4C, 0x28), face: Color32::from_rgb(0x8C, 0x5C, 0x30), eye: Color32::from_rgb(0x26, 0x1A, 0x12) }
    }
}

/// Draws the capybara facing right, its feet on `ground` (the middle of its feet), `s` times 30×18 pt.
pub fn capybara(painter: &Painter, ground: Pos2, s: f32, pose: Pose, dark: bool) {
    let f = fur(dark);
    let at = |x: f32, y: f32| pos2(ground.x + x * s, ground.y + y * s);
    let rect = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(at(x0, y0), at(x1, y1));
    let r = |v: f32| CornerRadius::same((v * s).round().clamp(0.0, 255.0) as u8);
    match pose {
        Pose::Walk(frame) => {
            // legs: (x, stride) per leg, far ones behind the body in the shade; frames 0/2 stride, 1/3 pass (lifted)
            let stride = [1.6, 0.0, -1.6, 0.0][frame as usize % 4];
            let lift = if frame % 2 == 1 { 1.0 } else { 0.0 };
            let bob = if frame % 2 == 1 { -0.6 } else { 0.0 };
            let leg = |x: f32, dx: f32, up: f32, c: Color32| painter.rect_filled(rect(x + dx - 1.4, -6.0 + bob, x + dx + 1.4, -up), r(1.2), c);
            leg(-9.0, -stride, 0.0, f.shade); // far back
            leg(4.0, stride, lift, f.shade); // far front
            // body: a barrel, its back a little higher behind
            painter.rect_filled(rect(-13.0, -14.5 + bob, 7.0, -4.0 + bob), r(5.2), f.body);
            painter.circle_filled(at(-9.5, -10.0 + bob), 5.2 * s, f.body);
            // head: long and boxy, the muzzle blunt, a touch darker
            painter.rect_filled(rect(2.0, -17.5 + bob, 13.0, -8.0 + bob), r(4.0), f.body);
            painter.rect_filled(rect(8.5, -15.5 + bob, 15.0, -8.0 + bob), r(3.2), f.face);
            painter.circle_filled(at(4.0, -17.2 + bob), 1.9 * s, f.shade); // ear
            painter.circle_filled(at(8.6, -14.0 + bob), 1.05 * s, f.eye); // eye
            painter.rect_filled(rect(13.0, -13.6 + bob, 14.6, -12.2 + bob), r(0.7), f.eye); // nostril
            leg(-6.0, stride, lift, f.body); // near back
            leg(6.5, -stride, 0.0, f.body); // near front
        }
        Pose::Sit { yuzu } => {
            // haunch on the ground, front legs straight, head up
            painter.circle_filled(at(-7.5, -5.0), 5.0 * s, f.shade);
            painter.rect_filled(rect(-12.5, -13.5, 6.0, -1.0), r(5.6), f.body);
            painter.rect_filled(rect(2.5, -6.0, 5.2, 0.0), r(1.2), f.body);
            painter.rect_filled(rect(-0.5, -6.0, 2.2, 0.0), r(1.2), f.shade);
            painter.rect_filled(rect(1.5, -19.5, 12.5, -10.0), r(4.0), f.body);
            painter.rect_filled(rect(8.0, -17.5, 14.5, -10.0), r(3.2), f.face);
            painter.circle_filled(at(3.5, -19.0), 1.9 * s, f.shade);
            // eyes closed, content: a short line
            painter.line_segment([at(7.4, -15.6), at(9.6, -15.6)], Stroke::new(1.1 * s, f.eye));
            painter.rect_filled(rect(12.5, -15.6, 14.1, -14.2), r(0.7), f.eye);
            if yuzu {
                painter.circle_filled(at(7.0, -22.4), 2.9 * s, Color32::from_rgb(0xF2, 0xA6, 0x1E));
                painter.circle_filled(at(6.2, -23.3), 0.9 * s, Color32::from_rgb(0xFA, 0xC8, 0x5A));
                painter.add(egui::Shape::convex_polygon(vec![at(7.6, -25.0), at(10.2, -26.2), at(8.6, -24.2)], Color32::from_rgb(0x4C, 0x9A, 0x2A), Stroke::NONE));
            }
        }
    }
}

/// The slim bar with the capybara on it: `frac` of `track` filled (None: unknown size, the capybara paces), the
/// capybara at the fill's head, walking (`t` seconds; still when `still`).
#[allow(clippy::too_many_arguments)]
pub fn track(painter: &Painter, track: Rect, frac: Option<f32>, t: f64, still: bool, s: f32, p: &Palette, dark: bool) {
    let h = track.height();
    painter.rect_filled(track, h / 2.0, theme::mix(p.border, p.muted_fg, 0.25));
    let fill = if dark { p.brand } else { theme::mix(p.brand, Color32::from_rgb(0x07, 0x40, 0x1a), 0.2) };
    let (lo, hi) = (track.left() + 14.0 * s, track.right() - 16.0 * s);
    let x = match frac {
        Some(f) => {
            let f = f.clamp(0.0, 1.0);
            if f > 0.0 {
                painter.rect_filled(Rect::from_min_size(track.min, vec2((track.width() * f).max(h), h)), h / 2.0, fill);
            }
            track.left() + track.width() * f - 6.0 * s
        }
        None if still => track.center().x,
        None => track.center().x + (t * 1.2).sin() as f32 * (track.width() / 2.0 - 20.0 * s),
    };
    capybara(painter, pos2(x.clamp(lo, hi.max(lo)), track.top() + 0.5), s, Pose::Walk(walk_frame(t, still)), dark);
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
    let still = ds::motion::reduce_motion();
    let t = ui.input(|i| i.time);
    let brand_fg = Color32::from_rgb(0x07, 0x40, 0x1a); // --vb-brand-foreground
    let dim = |c: Color32| Color32::from_rgb((c.r() as f32 * 0.95) as u8, (c.g() as f32 * 0.95) as u8, (c.b() as f32 * 0.95) as u8); // hover:brightness-95
    let id = egui::Id::new((salt, "update_card"));
    let tx = rect.left() + 44.0;
    match v {
        View::Ready { later: true, .. } => None,
        View::Offer { id: item } => {
            let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            painter.rect_filled(rect, radius::MD, if resp.hovered() { dim(p.brand) } else { p.brand });
            let tile = Rect::from_center_size(pos2(rect.left() + 24.0, rect.center().y), Vec2::splat(28.0));
            painter.rect_filled(tile, radius::MD, brand_fg);
            icons::paint(&painter, tile, Icon::Refresh, 16.0, p.brand);
            painter.text(pos2(tx, rect.center().y - 8.0), Align2::LEFT_CENTER, tr("Nova versão"), ds::body(ds::weight::SEMIBOLD), brand_fg);
            painter.text(pos2(tx, rect.center().y + 9.0), Align2::LEFT_CENTER, tr("Clique pra atualizar"), ds::meta(), brand_fg);
            resp.clicked().then(|| item.clone())
        }
        View::Downloading { frac, got, total, verifying, .. } => {
            painter.rect(rect, radius::MD, p.background, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
            let (l, r) = (rect.left() + 12.0, rect.right() - 12.0);
            let title = if *verifying { tr("Verificando atualização…") } else { tr("Baixando atualização…") };
            painter.text(pos2(l, rect.top() + 16.0), Align2::LEFT_CENTER, title, ds::body(ds::weight::SEMIBOLD), p.foreground);
            let right = match frac {
                _ if *verifying => String::new(),
                Some(f) => format!("{}%", (f * 100.0).floor() as u32),
                None => megabytes(*got, *total),
            };
            painter.text(pos2(r, rect.top() + 16.0), Align2::RIGHT_CENTER, right, ds::meta(), p.muted_fg);
            let bar = Rect::from_min_max(pos2(l, rect.bottom() - 14.0), pos2(r, rect.bottom() - 9.0));
            track(&painter, bar, if *verifying { Some(1.0) } else { *frac }, t, still, 1.05, p, dark);
            if !still {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(80));
            }
            ui.interact(rect, id, Sense::hover()).ds_tooltip(megabytes(*got, *total));
            None
        }
        View::Ready { version, .. } => {
            let later = egui::Rect::from_min_max(pos2(rect.right() - 64.0, rect.top()), rect.max);
            let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            let lresp = ui.interact(later, id.with("later"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            painter.rect_filled(rect, radius::MD, if resp.hovered() && !lresp.hovered() { dim(p.brand) } else { p.brand });
            capybara(&painter, pos2(rect.left() + 23.0, rect.center().y + 11.0), 0.95, Pose::Sit { yuzu: true }, false);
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
            capybara(&painter, pos2(rect.left() + 24.0, rect.center().y + 9.0), 0.9, Pose::Walk(walk_frame(t, still)), false);
            painter.text(pos2(tx, rect.center().y - 8.0), Align2::LEFT_CENTER, tr("Reiniciando…"), ds::body(ds::weight::SEMIBOLD), brand_fg);
            painter.text(pos2(tx, rect.center().y + 9.0), Align2::LEFT_CENTER, tr("Volta na mesma sala"), ds::meta(), brand_fg);
            if !still {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(80));
            }
            None
        }
        View::Failed => {
            let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            painter.rect(rect, radius::MD, if resp.hovered() { p.sidebar_accent } else { p.background }, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
            capybara(&painter, pos2(rect.left() + 23.0, rect.center().y + 10.0), 0.95, Pose::Sit { yuzu: false }, dark);
            painter.text(pos2(tx, rect.center().y - 8.0), Align2::LEFT_CENTER, tr("Não deu para baixar"), ds::body(ds::weight::SEMIBOLD), p.foreground);
            painter.text(pos2(tx, rect.center().y + 9.0), Align2::LEFT_CENTER, tr("Tentar de novo"), ds::meta(), p.link);
            resp.clicked().then(|| "update".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shapes(pose: Pose) -> Vec<egui::Shape> {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(Default::default(), |ui| {
            capybara(ui.painter(), pos2(100.0, 100.0), 1.0, pose, false);
        });
        out.textures_delta.clear();
        out.shapes.into_iter().map(|c| c.shape).collect()
    }

    /// The capybara stands on the ground and fits its 30×18 box (with the yuzu, 30×27) in every frame.
    #[test]
    fn capybara_fits_its_box() {
        for pose in [Pose::Walk(0), Pose::Walk(1), Pose::Walk(2), Pose::Walk(3), Pose::Sit { yuzu: false }, Pose::Sit { yuzu: true }] {
            let s = shapes(pose);
            assert!(s.len() >= 9, "{pose:?}: {} shapes", s.len());
            let b = s.iter().map(|s| s.visual_bounding_rect()).fold(Rect::NOTHING, |a, b| a.union(b));
            assert!(b.left() >= 100.0 - 18.5 && b.right() <= 100.0 + 15.5, "{pose:?}: {b:?}");
            assert!((b.bottom() - 100.0).abs() <= 0.6, "{pose:?} stands on the ground: {b:?}");
            let top = if pose == (Pose::Sit { yuzu: true }) { 27.0 } else { 21.0 };
            assert!(b.top() >= 100.0 - top, "{pose:?}: {b:?}");
        }
        // the walk moves its legs
        assert_ne!(shapes(Pose::Walk(0)), shapes(Pose::Walk(2)));
    }

    #[test]
    fn walk_cycle() {
        assert_eq!(walk_frame(0.0, false), 0);
        assert_eq!(walk_frame(0.13, false), 1);
        assert_eq!(walk_frame(0.5, false), 0, "4 frames, 8 a second");
        assert_eq!(walk_frame(0.38, true), 0, "still with reduced motion");
    }

    #[test]
    fn card_heights() {
        assert_eq!(card_height(&View::Offer { id: "update".into() }), 48.0);
        assert_eq!(card_height(&View::Downloading { version: "1".into(), frac: None, got: 0, total: 0, verifying: false }), 66.0);
        assert_eq!(card_height(&View::Ready { version: "1".into(), later: false }), 48.0);
        assert_eq!(card_height(&View::Ready { version: "1".into(), later: true }), 0.0, "Depois: the card steps aside");
        assert_eq!(megabytes(12_400_000, 56_298_659), format!("12 {} 56 MB", tr("de")));
        assert_eq!(megabytes(3_000_000, 0), "3 MB");
    }
}
