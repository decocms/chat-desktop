//! The update's card at the sidebar's foot (and its line in the menu bar panel): "Nova versão", then the download, then
//! "Pronto" with "Reiniciar" (Thales, Dec 2026: an update at Slack's or Discord's level, the app never closing on its
//! own). States: tray_menu.rs `View`.
//! Pam, decocms/chat thread 1497d9bb (mock approved, msgs 10530 and 10583; the web's UpdateRow.svelte and
//! WhatsNewDialog.svelte, decocms/chat#1762): one neutral row in the design system's look, the lime on the icon's tile,
//! the title, a line under it and a Button xs on the right. "Nova versão" · "Atualizar"; "Baixando · 38%" with a slim bar
//! at the card's foot (no button); "Pronto" · "Reiniciar". The line under the title is "O que há de novo" when the
//! release has notes (updater.rs `notes_between`, every version skipped counts), which opens the dialog for who wants
//! it: Dex's launch art as its title, then one line and one sentence per item, a list that scrolls, "Depois" and
//! "Atualizar agora" (or "Reiniciar agora"). Without notes the line is the version, with no caption.

use crate::ds::button::{Button, Size as BtnSize, Variant};
use crate::ds::dialog::Dialog;
use crate::ds::tooltip::DsTooltip;
use crate::ds::{self, elevation, radius};
use crate::i18n::{english, tr};
use crate::icons::{self, Icon};
use crate::theme::{self, Palette};
use crate::tray_menu::{Relogin, View};
use crate::updater::Item;
use egui::{Align2, Color32, Painter, Rect, Sense, Stroke, Vec2, pos2, vec2};

/// Whether `v` draws a card (the foot keeps room for it).
pub fn shows(v: &View) -> bool {
    !matches!(v, View::Ready { later: true, .. })
}

/// The row: 6 pt around a 28 pt tile and the two lines (the web's `py-1.5`).
const ROW: f32 = 44.0;
/// The download's bar under the two lines (a 3 pt bar 6 pt over the foot, clear of the link).
const BAR_ROOM: f32 = 10.0;

/// The card's height (the foot reserves it and 2 pt more); 0 when nothing shows.
pub fn card_height(_ctx: &egui::Context, v: &View, _width: f32) -> f32 {
    match v {
        _ if !shows(v) => 0.0,
        View::Downloading { .. } => ROW + BAR_ROOM,
        _ => ROW,
    }
}

/// "Atualizar" (the i18n table's "Atualizar" is the web's Refresh).
fn update_word() -> &'static str {
    if english() { "Update" } else { "Atualizar" }
}

/// Whether "O que há de novo" is open, and the frame its dialog was drawn last (the home's foot can draw over a room's:
/// one dialog a frame).
fn wn_key() -> egui::Id {
    egui::Id::new("update_whats_new")
}

fn wn_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(wn_key())).unwrap_or(false) || std::env::var_os("DECO_WHATS_NEW").is_some_and(|v| v == "1") && !ctx.data(|d| d.get_temp::<bool>(wn_key().with("closed"))).unwrap_or(false)
}

fn set_wn_open(ctx: &egui::Context, on: bool) {
    ctx.data_mut(|d| {
        d.insert_temp(wn_key(), on);
        if !on {
            d.insert_temp(wn_key().with("closed"), true);
        }
    });
}

/// The neutral card (`bg-card shadow-edge rounded-lg`) and the 28 pt tile at its left with `icon` (lime: `bg-brand`).
fn frame(painter: &Painter, rect: Rect, icon: Icon, ctx: &egui::Context, p: &Palette) {
    let (c, dark) = (ds::colors(ctx), ds::is_dark(ctx));
    elevation::paint_outer(painter, rect, radius::MD, &elevation::edge(dark, c));
    painter.rect_filled(rect, radius::MD, p.card);
    let tile = Rect::from_min_size(pos2(rect.left() + 8.0, rect.top() + (ROW - 28.0) / 2.0), Vec2::splat(28.0));
    painter.rect_filled(tile, radius::MD, p.brand);
    icons::paint(painter, tile, icon, 16.0, ds::tokens::LIGHT.brand_green_dark);
}

/// The title (one line, cut with "…" before `right`) and, under it, the version or "O que há de novo" (a link: true when
/// it was clicked).
fn lines(ui: &mut egui::Ui, rect: Rect, id: egui::Id, title: &str, version: Option<&str>, notes: bool, right: f32, p: &Palette) -> bool {
    let painter = ui.painter().clone();
    let tx = rect.left() + 44.0;
    let cy = rect.top() + ROW / 2.0;
    let mut job = egui::text::LayoutJob::simple_singleline(title.to_string(), ds::body(ds::weight::SEMIBOLD), p.foreground);
    job.wrap = egui::text::TextWrapping::truncate_at_width((right - tx).max(20.0));
    let g = painter.layout_job(job);
    let alone = !notes && version.is_none();
    painter.galley(pos2(tx, if alone { cy } else { cy - 8.0 } - g.size().y / 2.0), g, p.foreground);
    if notes {
        let g = painter.layout_no_wrap(tr("O que há de novo").into(), ds::meta(), p.muted_fg);
        let at = pos2(tx, cy + 8.0 - g.size().y / 2.0);
        let hit = Rect::from_min_size(at, g.size()).expand2(vec2(2.0, 2.0));
        let resp = ui.interact(hit, id.with("whats_new"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let fg = if resp.hovered() { p.foreground } else { p.muted_fg };
        let line = if resp.hovered() { fg } else { theme::mix(p.muted_fg, p.card, 0.6) };
        painter.hline(at.x..=at.x + g.size().x, at.y + g.size().y + 1.0, Stroke::new(1.0, line));
        painter.galley(at, g, fg);
        resp.clicked()
    } else {
        if let Some(v) = version {
            painter.text(pos2(tx, cy + 8.0), Align2::LEFT_CENTER, v, ds::meta(), p.muted_fg);
        }
        false
    }
}

/// The Button xs at the card's right, vertically in the row: its response.
fn button(ui: &mut egui::Ui, rect: Rect, id: egui::Id, label: &str) -> (egui::Response, f32) {
    let b = Button::new(label).size(BtnSize::Xs).variant(Variant::Default).id(id.with("button"));
    let w = b.measure(ui).x;
    let r = Rect::from_min_size(pos2(rect.right() - 6.0 - w, rect.top() + (ROW - 24.0) / 2.0), vec2(w, 24.0));
    (ui.put(r, b), r.left())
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

/// "12 de 56 MB".
pub fn megabytes(got: u64, total: u64) -> String {
    let mb = |b: u64| (b as f64 / 1_000_000.0).round() as u64;
    if total == 0 { format!("{} MB", mb(got)) } else { format!("{} {} {} MB", mb(got), tr("de"), mb(total)) }
}

/// Draws the card for `v` in `rect` (from `card_height`), `salt` its widget ids, and "O que há de novo" when it is open.
/// The item a click sends (`update`, `restart`, …), if one was clicked.
pub fn card(ui: &mut egui::Ui, rect: Rect, v: &View, salt: &str, p: &Palette) -> Option<String> {
    let ctx = ui.ctx().clone();
    let painter = ui.painter().clone();
    let dark = ui.visuals().dark_mode;
    let id = egui::Id::new((salt, "update_card"));
    let out = match v {
        View::Ready { later: true, .. } => None,
        View::Offer { id: item, notes, .. } => {
            // the whole card updates too (a bigger target; DECO_TRAY_CLICK's row); the link and the button are on top
            let card = ui.interact(rect, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            frame(&painter, rect, Icon::Refresh, &ctx, p);
            let (b, left) = button(ui, rect, id, update_word());
            if lines(ui, rect, id, tr("Nova versão"), None, !notes.is_empty(), left - 8.0, p) {
                set_wn_open(&ctx, true);
            }
            (b.clicked() || card.clicked()).then(|| item.clone())
        }
        View::Downloading { frac, got, total, verifying, notes, .. } => {
            frame(&painter, rect, Icon::Refresh, &ctx, p);
            let title = match frac {
                _ if *verifying => format!("{}…", tr("Verificando")),
                Some(f) => format!("{} · {}%", tr("Baixando"), (f * 100.0).floor() as u32),
                None => format!("{} · {}", tr("Baixando"), megabytes(*got, *total)),
            };
            if lines(ui, rect, id, &title, None, !notes.is_empty(), rect.right() - 8.0, p) {
                set_wn_open(&ctx, true);
            }
            let bar = Rect::from_min_max(pos2(rect.left() + 8.0, rect.bottom() - 9.0), pos2(rect.right() - 8.0, rect.bottom() - 6.0));
            track(&painter, bar, if *verifying { Some(1.0) } else { *frac }, p, dark);
            ui.interact(Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + 18.0)), id.with("tip"), Sense::hover()).ds_tooltip(megabytes(*got, *total));
            None
        }
        View::Ready { version, notes, .. } => {
            let card = ui.interact(rect, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            frame(&painter, rect, Icon::Refresh, &ctx, p);
            let (b, left) = button(ui, rect, id, tr("Reiniciar"));
            let v = format!("deco.chat {version}");
            if lines(ui, rect, id, tr("Pronto"), Some(&v), !notes.is_empty(), left - 8.0, p) {
                set_wn_open(&ctx, true);
            }
            (b.clicked() || card.clicked()).then(|| "restart".into())
        }
        View::Applying => {
            frame(&painter, rect, Icon::Refresh, &ctx, p);
            lines(ui, rect, id, tr("Reiniciando…"), Some(tr("Volta na mesma sala")), false, rect.right() - 8.0, p);
            None
        }
        View::Failed => {
            let card = ui.interact(rect, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            frame(&painter, rect, Icon::CircleAlert, &ctx, p);
            let (b, left) = button(ui, rect, id, update_word());
            lines(ui, rect, id, tr("Não deu para baixar"), Some(tr("Tentar de novo")), false, left - 8.0, p);
            (b.clicked() || card.clicked()).then(|| "update".into())
        }
    };
    out.or_else(|| whats_new(&ctx, v, p))
}

/// The launch art (decocms/chat public/whats-new/dex-launch.webp: Dex in Figueiredo's style, the sky on its left holds
/// the title).
const LAUNCH: &[u8] = include_bytes!("../assets/whats-new/dex-launch.webp");

/// A dialog's picture, from the app's own files, loaded once under `key`.
pub(crate) fn art(ctx: &egui::Context, key: &'static str, bytes: &[u8]) -> egui::TextureHandle {
    let id = egui::Id::new(("dialog_art", key));
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return t;
    }
    let img = image::load_from_memory(bytes).expect(key).into_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let t = ctx.load_texture(key, egui::ColorImage::from_rgba_unmultiplied(size, &img), egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    t
}

/// The dialog's width (the web's `md:max-w-[480px]`), the art's height (`md:h-44`), its most height (`max-h-[min(560px,90dvh)]`).
const WN_WIDTH: f32 = 480.0;
const ART_H: f32 = 176.0;
const WN_MAX_H: f32 = 560.0;

/// "O que há de novo", when it is open (once a frame): the item its main button sends, if clicked.
fn whats_new(ctx: &egui::Context, v: &View, p: &Palette) -> Option<String> {
    if !wn_open(ctx) {
        return None;
    }
    let frame_nr = ctx.cumulative_frame_nr();
    if ctx.data(|d| d.get_temp::<u64>(wn_key().with("frame"))) == Some(frame_nr) {
        return None;
    }
    ctx.data_mut(|d| d.insert_temp(wn_key().with("frame"), frame_nr));
    let items: Vec<Item> = match v {
        View::Offer { notes, .. } | View::Ready { notes, .. } | View::Downloading { notes, .. } => notes.clone(),
        _ => Vec::new(),
    };
    if items.is_empty() {
        set_wn_open(ctx, false);
        return None;
    }
    let (version, main, send): (Option<&str>, &str, Option<String>) = match v {
        View::Offer { id, version, .. } => (Some(version.as_str()).filter(|v| !v.is_empty()), tr("Atualizar agora"), Some(id.clone())),
        View::Ready { version, .. } => (Some(version.as_str()), tr("Reiniciar agora"), Some("restart".into())),
        View::Downloading { version, .. } => (Some(version.as_str()), tr("Atualizar agora"), None),
        _ => (None, tr("Atualizar agora"), None),
    };
    let screen = ctx.content_rect();
    let max_h = WN_MAX_H.min(screen.height() - 40.0);
    let brand_fg = ds::tokens::LIGHT.brand_green_dark;
    let mut clicked = None;
    let mut later = false;
    let shown = Dialog::new("whats_new").width(WN_WIDTH).pad(0.0).close_label(tr("Fechar")).show(ctx, |ui| {
        let w = ui.available_width();
        // the art, flush at the top, cut from the left (the art's sky is on its left)
        let (strip, _) = ui.allocate_exact_size(vec2(w, ART_H), Sense::hover());
        let tex = art(ctx, "whats-new-art", LAUNCH);
        let [iw, ih] = tex.size().map(|x| x as f32);
        let shown_w = iw * ART_H / ih;
        let uv_left = if shown_w > w { 1.0 - w / shown_w } else { 0.0 };
        let painter = ui.painter().with_clip_rect(strip);
        let top = egui::CornerRadius { nw: ds::dialog::RADIUS as u8, ne: ds::dialog::RADIUS as u8, sw: 0, se: 0 };
        painter.add(egui::epaint::RectShape::filled(strip, top, Color32::WHITE).with_texture(tex.id(), Rect::from_min_max(pos2(uv_left, 0.0), pos2(1.0, 1.0))));
        // the ✕ (the dialog's own, drawn over this) on a light disc, so it reads over the art (web: `bg-card/70`)
        let x = pos2(strip.right() - ds::dialog::CLOSE_INSET - ds::dialog::CLOSE / 2.0, strip.top() + ds::dialog::CLOSE_INSET + ds::dialog::CLOSE / 2.0);
        painter.circle_filled(x, ds::dialog::CLOSE / 2.0, p.card.gamma_multiply(0.75));
        let title = painter.layout_no_wrap(tr("O que há de novo").into(), ds::font(20.0, ds::weight::BOLD), brand_fg);
        let sub = version.map(|v| painter.layout_no_wrap(format!("{} {v}", tr("Versão")), ds::body(ds::weight::REGULAR), brand_fg.gamma_multiply(0.8)));
        let total = title.size().y + sub.as_ref().map_or(0.0, |g| g.size().y + 2.0);
        let mut y = strip.center().y - total / 2.0;
        let th = title.size().y;
        painter.galley(pos2(strip.left() + 24.0, y), title, brand_fg);
        y += th + 2.0;
        if let Some(g) = sub {
            painter.galley(pos2(strip.left() + 24.0, y), g, brand_fg);
        }
        // the list: only it scrolls; the art and the buttons stay
        let foot_h = 57.0;
        egui::ScrollArea::vertical().max_height((max_h - ART_H - foot_h).max(80.0)).auto_shrink([false, true]).show(ui, |ui| {
            ui.set_width(w);
            ui.add_space(4.0);
            for (i, it) in items.iter().enumerate() {
                let tw = w - 48.0;
                let tg = ui.painter().layout(it.title.clone(), ds::body(ds::weight::SEMIBOLD), p.foreground, tw);
                let dg = (!it.desc.is_empty()).then(|| ui.painter().layout(it.desc.clone(), ds::body(ds::weight::REGULAR), p.muted_fg, tw));
                let h = 12.0 + tg.size().y + dg.as_ref().map_or(0.0, |g| 2.0 + g.size().y) + 12.0;
                let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
                if i > 0 {
                    ui.painter().hline(r.left() + 24.0..=r.right() - 24.0, r.top(), Stroke::new(1.0, p.border));
                }
                let th = tg.size().y;
                ui.painter().galley(pos2(r.left() + 24.0, r.top() + 12.0), tg, p.foreground);
                if let Some(g) = dg {
                    ui.painter().galley(pos2(r.left() + 24.0, r.top() + 14.0 + th), g, p.muted_fg);
                }
            }
            ui.add_space(4.0);
        });
        // the foot: a line, then Depois and the main action at the right
        let (foot, _) = ui.allocate_exact_size(vec2(w, foot_h), Sense::hover());
        ui.painter().hline(foot.x_range(), foot.top(), Stroke::new(1.0, p.border));
        let mut row = ui.new_child(egui::UiBuilder::new().max_rect(foot.shrink2(vec2(16.0, 12.0))).layout(egui::Layout::right_to_left(egui::Align::Center)));
        row.spacing_mut().item_spacing.x = 8.0;
        if row.add(Button::new(main).enabled(send.is_some()).id(egui::Id::new("whats_new_main"))).clicked() {
            clicked = send.clone();
        }
        if row.add(Button::new(tr("Depois")).variant(Variant::Secondary).id(egui::Id::new("whats_new_later"))).clicked() {
            later = true;
        }
    });
    if shown.close || later || clicked.is_some() {
        set_wn_open(ctx, false);
    }
    clicked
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
