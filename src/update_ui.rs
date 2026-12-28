//! The update's card at the sidebar's foot (and its line in the menu bar panel): "Nova versão", then the download as
//! a slim lime bar, then "Pronto · Reiniciar agora" (Thales, Dec 2026: an update at Slack's or Discord's level, the
//! app never closing on its own). Calm: nothing moves but the bar with the bytes, so no frames of its own (the
//! capybara that walked on the bar is gone, Thales: "não ficou legal"). States: tray_menu.rs `View`.
//! "Nova versão" and "Pronto" list what is new under their lines (Gui, Dec 2026: "1-3 bullet points, short, describing new
//! features", a reason to update): the release's notes and those of every version skipped (updater.rs `notes_between`),
//! each on one line (a longer one ends in "…"). The pointer on the card, or the keyboard's focus, grows it upward and
//! shows every bullet whole (Gui: "no hover o cardzinho aumenta de tamanho e aí mostra tudo"): the foot is anchored at
//! the sidebar's bottom, so its top rises over the end of the list above, whose rows stay put. Without notes the card
//! is as before.

use crate::ds::tooltip::DsTooltip;
use crate::ds::{self, radius};
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::theme::{self, Palette};
use crate::tray_menu::{Relogin, View};
use egui::{Align2, Color32, Painter, Rect, Sense, Stroke, Vec2, pos2, vec2};

/// Whether `v` draws a card (the foot keeps room for it).
pub fn shows(v: &View) -> bool {
    !matches!(v, View::Ready { later: true, .. })
}

/// The card's height in a card `width` wide (the foot reserves it and 2 pt more); 0 when nothing shows. 48, and its
/// bullets' lines and 6 pt under them: one line each at rest, all of them while `open`, eased between (150 ms).
pub fn card_height(ctx: &egui::Context, v: &View, width: f32) -> f32 {
    match v {
        _ if !shows(v) => 0.0,
        View::Offer { notes, .. } | View::Ready { notes, .. } if !notes.is_empty() => {
            let h = |full| 48.0 + note_galleys(ctx, notes, width, Color32::PLACEHOLDER, full).iter().map(|g| g.size().y + NOTE_GAP).sum::<f32>() + 4.0;
            let t = ds::motion::tween(ctx, open_key().with("t"), if open(ctx) { 1.0 } else { 0.0 }, ds::motion::COLOR_SECS, ds::motion::EASE_OUT_CUBIC);
            if t > 0.0 { egui::lerp(h(false)..=h(true), t) } else { h(false) }
        }
        _ => 48.0,
    }
}

/// Between two bullets.
const NOTE_GAP: f32 = 2.0;

/// Whether the card shows its bullets whole: a card had the pointer or the keyboard's focus on it last frame. One state
/// for every foot (the home's foot can draw over a room's), so each frame ORs what its cards saw.
fn open_key() -> egui::Id {
    egui::Id::new("update_card_open")
}

fn open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<(u64, bool)>(open_key())).is_some_and(|(_, o)| o)
}

/// A card saw the pointer or the focus on it (`on`) this frame; a repaint when that changes what the card shows.
fn set_open(ctx: &egui::Context, on: bool) {
    let frame = ctx.cumulative_frame_nr();
    let (was, now) = ctx.data_mut(|d| {
        let (f, o) = d.get_temp::<(u64, bool)>(open_key()).unwrap_or((0, false));
        let now = if f == frame { o || on } else { on };
        d.insert_temp(open_key(), (frame, now));
        (o, now)
    });
    if was != now {
        ctx.request_repaint();
    }
}

/// The bullets' text laid out for a card `width` wide: in the text's column after the dot, one line each ending in
/// "…" (egui's overflow character), or whole when `full`.
fn note_galleys(ctx: &egui::Context, notes: &[String], width: f32, fg: Color32, full: bool) -> Vec<std::sync::Arc<egui::Galley>> {
    let w = (width - 44.0 - 10.0 - 12.0).max(40.0);
    notes
        .iter()
        .map(|n| {
            let mut job = egui::text::LayoutJob::simple(n.clone(), ds::meta(), fg, w);
            job.wrap.max_rows = if full { usize::MAX } else { 1 };
            job.wrap.break_anywhere = false;
            ctx.fonts_mut(|f| f.layout_job(job))
        })
        .collect()
}

/// The bullets under the card's two lines, in the text's column (`tx`), a dot on each one's first line: whole while the
/// card is open, cut to the card while it grows.
fn notes(ctx: &egui::Context, painter: &Painter, rect: Rect, tx: f32, notes: &[String], fg: Color32) {
    let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    let mut y = rect.top() + 46.0;
    for g in note_galleys(ctx, notes, rect.width(), fg, open(ctx)) {
        let row = g.rows.first().map_or(16.0, |r| r.height());
        painter.circle_filled(pos2(tx + 2.5, y + row / 2.0), 1.75, fg);
        let h = g.size().y;
        painter.galley(pos2(tx + 10.0, y), g, fg);
        y += h + NOTE_GAP;
    }
}

/// The slim bar: `frac` of `track` filled (None: size unknown, the track alone; the MB beside it count), lime.
pub fn track(painter: &Painter, track: Rect, frac: Option<f32>, p: &Palette, dark: bool) {
    let h = track.height();
    painter.rect_filled(track, h / 2.0, theme::mix(p.border, p.muted_fg, 0.25));
    let fill = if dark { p.brand } else { theme::mix(p.brand, crate::ds::tokens::LIGHT.brand_green_dark, 0.2) };
    if let Some(f) = frac.map(|f| f.clamp(0.0, 1.0)).filter(|f| *f > 0.0) {
        painter.rect_filled(Rect::from_min_size(track.min, vec2((track.width() * f).max(h), h)), h / 2.0, fill);
    }
}

/// The 28 pt tile at a card's left with `icon` in it (in its first 48 pt), the card's text starting 44 pt in.
fn tile(painter: &Painter, rect: Rect, icon: Icon, fill: Color32, fg: Color32) {
    let tile = Rect::from_center_size(pos2(rect.left() + 24.0, rect.top() + 24.0), Vec2::splat(28.0));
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
    let brand_fg = crate::ds::tokens::LIGHT.brand_green_dark; // --vb-brand-green-dark
    let dim = |c: Color32| Color32::from_rgb((c.r() as f32 * 0.95) as u8, (c.g() as f32 * 0.95) as u8, (c.b() as f32 * 0.95) as u8); // hover:brightness-95
    let id = egui::Id::new((salt, "update_card"));
    let tx = rect.left() + 44.0;
    let cy = rect.top() + 24.0; // the middle of the two lines (of the whole card without bullets)
    match v {
        View::Ready { later: true, .. } => None,
        View::Offer { id: item, notes: lines } => {
            let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            set_open(ui.ctx(), !lines.is_empty() && (ui.rect_contains_pointer(rect) || resp.has_focus()));
            painter.rect_filled(rect, radius::MD, if resp.hovered() { dim(p.brand) } else { p.brand });
            tile(&painter, rect, Icon::Refresh, brand_fg, p.brand);
            painter.text(pos2(tx, cy - 8.0), Align2::LEFT_CENTER, tr("Nova versão"), ds::body(ds::weight::SEMIBOLD), brand_fg);
            painter.text(pos2(tx, cy + 9.0), Align2::LEFT_CENTER, tr("Clique pra atualizar"), ds::meta(), brand_fg);
            notes(ui.ctx(), &painter, rect, tx, lines, brand_fg);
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
        View::Ready { version, notes: lines, .. } => {
            let later = egui::Rect::from_min_max(pos2(rect.right() - 64.0, rect.top()), pos2(rect.right(), rect.top() + 48.0));
            let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            let lresp = ui.interact(later, id.with("later"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            set_open(ui.ctx(), !lines.is_empty() && (ui.rect_contains_pointer(rect) || resp.has_focus() || lresp.has_focus()));
            painter.rect_filled(rect, radius::MD, if resp.hovered() && !lresp.hovered() { dim(p.brand) } else { p.brand });
            tile(&painter, rect, Icon::Check, brand_fg, p.brand);
            painter.text(pos2(tx, cy - 8.0), Align2::LEFT_CENTER, tr("Pronto · Reiniciar agora"), ds::body(ds::weight::SEMIBOLD), brand_fg);
            painter.text(pos2(tx, cy + 9.0), Align2::LEFT_CENTER, format!("deco.chat {version}"), ds::meta(), brand_fg);
            notes(ui.ctx(), &painter, rect, tx, lines, brand_fg);
            let g = painter.layout_no_wrap(tr("Depois").into(), ds::meta(), brand_fg);
            let at = pos2(rect.right() - 12.0 - g.size().x, cy + 9.0 - g.size().y / 2.0);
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
