//! `DECO_DS_GALLERY=1`: the design system's foundations on one screen (the seed of the desktop's storybook). Every
//! color token as a light | dark swatch pair, the radius scale, the type scale at each weight, the spacing unit and the
//! tooltip (pinned open on each side; the page's theme shows it inverted).
//! With DECO_SCREENSHOT it saves the PNG and exits (DECO_THEME picks the page's theme; the swatches show both).
//! `DECO_DS_GALLERY=components`: the primitives (button, icon button, menu, context menu, popover, input, textarea,
//! dialog) in each state, live (hover and keys work) with the states a pointer can't hold pinned.
//! `DECO_DS_GALLERY=richtext`: a message's rich text (src/md.rs): an agent's Markdown, a person's text, jumbo emoji.
//! `DECO_DS_GALLERY=icons`: every `Icon` (src/icons.rs) at the sizes the app draws them (12 to 24), with its Untitled UI name.

use super::button::{Button, Pin, Size, Variant};
use super::dialog::{self, Dialog};
use super::input::{self, Input};
use super::menu::{Item, Kind, Menu};
use super::popover::{self, Popover};
use super::tokens::{self, COLOR_NAMES};
use super::tooltip::{self, Side, Tip};
use super::{font, italic, radius, sp, text, text_pos, weight};
use crate::icons::Icon;
use crate::theme::Palette;
use egui::text::{LayoutJob, TextFormat};
use egui::{Align2, Color32, FontId, Rect, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

/// The window size the gallery is laid out for (points), used when DECO_SIZE is not set.
pub const SIZE: [f32; 2] = [1440.0, 900.0];

pub fn enabled() -> bool {
    std::env::var_os("DECO_DS_GALLERY").is_some()
}

/// The components page (`DECO_DS_GALLERY=components`).
pub fn components_page() -> bool {
    std::env::var("DECO_DS_GALLERY").is_ok_and(|v| v == "components")
}

/// The rich text page (`DECO_DS_GALLERY=richtext`).
pub fn richtext_page() -> bool {
    std::env::var("DECO_DS_GALLERY").is_ok_and(|v| v == "richtext")
}

/// The icons page (`DECO_DS_GALLERY=icons`).
pub fn icons_page() -> bool {
    std::env::var("DECO_DS_GALLERY").is_ok_and(|v| v == "icons")
}

pub fn show(ui: &mut Ui, p: &Palette, dark: bool) {
    if icons_page() {
        icons(ui, p, dark);
        return;
    }
    if components_page() {
        components(ui, p, dark);
        return;
    }
    if richtext_page() {
        richtext(ui, p, dark);
        return;
    }
    let full = ui.max_rect();
    let painter = ui.painter().clone();
    painter.rect_filled(full, 0.0, p.background);
    let left = full.left() + sp(8.0);
    let right = full.right() - sp(8.0);
    let top = full.top() + sp(6.0);

    // title
    painter.text(pos2(left, top), Align2::LEFT_TOP, "Design system", font(text::XL2.size, weight::SEMIBOLD), p.foreground);
    let meta = format!(
        "{} · Studio CSS {} · src/ds/tokens.rs (bun scripts/gen-tokens.ts)",
        if dark { "dark" } else { "light" },
        &tokens::STUDIO_SHA256[..12]
    );
    painter.text(pos2(right, top + 8.0), Align2::RIGHT_TOP, meta, font(text::XS.size, weight::REGULAR), p.muted_fg);
    let top = top + text::XL2.line_height + sp(5.0);
    let split = left + (right - left) * 0.56;

    // colors (left column): light | dark pairs, four columns
    let mut y = heading(&painter, p, left, top, "Color", &format!("{} tokens · light | dark", COLOR_NAMES.len()));
    let cols = 4;
    let gap = sp(2.0);
    let cell_w = ((split - sp(8.0) - left) - gap * (cols as f32 - 1.0)) / cols as f32;
    let cell_h = 34.0;
    let (lights, darks) = (tokens::LIGHT.all(), tokens::DARK.all());
    for (i, ((name, l), (_, d))) in lights.iter().zip(darks.iter()).enumerate() {
        let x = left + (i % cols) as f32 * (cell_w + gap);
        let cy = y + (i / cols) as f32 * (cell_h + gap);
        let sw = Rect::from_min_size(pos2(x, cy + 2.0), vec2(44.0, 26.0));
        let r = radius::SM as u8;
        // each half over its own theme's background, so a translucent token (hairline, scrim) shows as it looks there
        let (lh, dh) = (Rect::from_min_max(sw.min, pos2(sw.center().x, sw.max.y)), Rect::from_min_max(pos2(sw.center().x, sw.min.y), sw.max));
        let (lr, dr) = (egui::CornerRadius { nw: r, sw: r, ne: 0, se: 0 }, egui::CornerRadius { ne: r, se: r, nw: 0, sw: 0 });
        painter.rect_filled(lh, lr, tokens::LIGHT.background);
        painter.rect_filled(lh, lr, *l);
        painter.rect_filled(dh, dr, tokens::DARK.background);
        painter.rect_filled(dh, dr, *d);
        painter.rect_stroke(sw, radius::SM, Stroke::new(1.0, p.border), StrokeKind::Inside);
        let tx = sw.right() + sp(2.0);
        painter.text(pos2(tx, cy), Align2::LEFT_TOP, *name, font(text::XS2.size, weight::MEDIUM), p.foreground);
        painter.text(pos2(tx, cy + 15.0), Align2::LEFT_TOP, hex(*l) + " " + &hex(*d), font(text::XS2.size, weight::REGULAR), p.muted_fg);
    }

    // radius (right column)
    let left = split;
    y = heading(&painter, p, left, top, "Radius", "rounded-* in px (button = pill)");
    let per_row = 7;
    for (i, (name, r)) in radius::SCALE.into_iter().enumerate() {
        let x = left + (i % per_row) as f32 * 80.0;
        let by = y + (i / per_row) as f32 * 84.0;
        let box_ = Rect::from_min_size(pos2(x, by), vec2(60.0, 52.0));
        painter.rect(box_, r, p.muted, Stroke::new(1.0, p.border), StrokeKind::Inside);
        let label = if r >= 9999.0 { format!("{name} pill") } else { format!("{name} {r}") };
        painter.text(pos2(box_.center().x, box_.bottom() + 5.0), Align2::CENTER_TOP, label, font(text::XS.size, weight::MEDIUM), p.foreground);
    }
    y += radius::SCALE.len().div_ceil(per_row) as f32 * 84.0 + sp(2.0);

    // type: each step at 400 / 500 (font-medium = font-semibold) / 600 (font-bold) / italic, on its line height
    y = heading(&painter, p, left, y, "Type", "regular 400 · medium = semibold 500 · bold 600 · italic");
    let label_w = 112.0;
    for (name, t) in text::SCALE {
        let row = Rect::from_min_size(pos2(left, y), vec2(right - left, t.line_height));
        painter.rect_filled(row, 0.0, p.muted.gamma_multiply(0.6)); // the line box
        painter.text(
            pos2(left + 6.0, row.center().y),
            Align2::LEFT_CENTER,
            format!("{name}  {}/{}", t.size, t.line_height),
            font(text::XS2.size, weight::MEDIUM),
            p.muted_fg,
        );
        let mut job = LayoutJob::default();
        let fmt = |f: FontId| TextFormat {
            font_id: f,
            color: p.foreground,
            line_height: Some(t.line_height),
            extra_letter_spacing: t.tracking_em * t.size,
            valign: egui::Align::Center,
            ..Default::default()
        };
        let sample = if t.size <= 20.0 { "Sala principal" } else { "Sala" };
        for (i, f) in [font(t.size, weight::REGULAR), font(t.size, weight::MEDIUM), font(t.size, weight::BOLD), italic(t.size)].into_iter().enumerate() {
            if i > 0 {
                job.append("  ", 0.0, fmt(font(t.size, weight::REGULAR)));
            }
            job.append(sample, 0.0, fmt(f));
        }
        job.wrap.max_width = right - left - label_w;
        job.wrap.max_rows = 1;
        let g = painter.layout_job(job);
        painter.galley(text_pos(left + label_w, row.center().y, &g), g, p.foreground);
        y += t.line_height + 3.0;
    }
    y += sp(4.0);

    // spacing
    y = heading(&painter, p, left, y, "Spacing", &format!("unit {} px · p-1 … p-16", super::SPACING));
    let mut x = left;
    for n in [1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0] {
        let w = sp(n);
        let bar = Rect::from_min_size(pos2(x, y), vec2(w, 20.0));
        painter.rect_filled(bar, 2.0, p.brand);
        painter.text(pos2(x, bar.bottom() + 5.0), Align2::LEFT_TOP, format!("{n}·{w}"), font(text::XS2.size, weight::REGULAR), p.muted_fg);
        x += w.max(30.0) + sp(4.0);
    }

    y += 20.0 + 5.0 + text::XS2.line_height + sp(3.0);

    // tooltip (right column, under Spacing; the color grid ends above the foot on the left): each one pinned open next
    // to a 32 px ghost trigger
    let hy = y;
    painter.text(pos2(left, hy), Align2::LEFT_TOP, "Tooltip", font(text::LG.size, weight::SEMIBOLD), p.foreground);
    let trigger = |c: egui::Pos2| {
        let r = Rect::from_center_size(c, vec2(32.0, 32.0));
        painter.rect_filled(r, radius::MD, p.muted);
        r
    };
    let examples = [
        (25.0, 75.0, Tip::new("Versões do doc").side(Side::Bottom, 0.0)),
        (90.0, 75.0, Tip::new("Responder")),
        (240.0, 75.0, Tip::new("Ana, Bruno e você reagiram").lead("👍").side(Side::Top, 6.0)),
        (500.0, 75.0, Tip::new("Copiar a mensagem de convite (link da sala + setup do agent) para mandar no WhatsApp").max_width(320.0)),
        (200.0, 140.0, Tip::new("Ciente").side(Side::Left, 0.0)),
        (230.0, 140.0, Tip::new("Buscar (⌘K)").side(Side::Right, 8.0)),
        (
            400.0,
            135.0,
            Tip::new("Sala principal").note("Planejamento do lançamento").meta("2 esperando você · mensagens novas de pessoas").side(Side::Right, 8.0).max_width(256.0),
        ),
    ];
    let bounds = Rect::from_min_max(pos2(left, full.top()), pos2(right, full.bottom()));
    for (dx, dy, tip) in examples {
        tooltip::paint_static(&painter, trigger(pos2(left + dx, hy + dy)), &tip, p, bounds);
    }
}

/// Puts `b` at `at` (its own size); returns its width.
fn put(ui: &mut Ui, at: egui::Pos2, b: Button) -> f32 {
    let size = b.measure(ui);
    ui.put(Rect::from_min_size(at, size), b);
    size.x
}

fn components(ui: &mut Ui, p: &Palette, dark: bool) {
    let ctx = ui.ctx().clone();
    let full = ui.max_rect();
    let painter = ui.painter().clone();
    painter.rect_filled(full, 0.0, p.background);
    let left = full.left() + sp(8.0);
    let right = full.right() - sp(8.0);
    let top = full.top() + sp(6.0);
    painter.text(pos2(left, top), Align2::LEFT_TOP, "Components", font(text::XL2.size, weight::SEMIBOLD), p.foreground);
    painter.text(
        pos2(right, top + 8.0),
        Align2::RIGHT_TOP,
        format!("{} · src/ds/{{button,menu,popover,input,dialog}}.rs · live; pinned: hover, pressed, focus", if dark { "dark" } else { "light" }),
        font(text::XS.size, weight::REGULAR),
        p.muted_fg,
    );
    let mut y = top + text::XL2.line_height + sp(5.0);

    // buttons: one row per variant, its states across
    y = heading(&painter, p, left, y, "Button", "pill · 14/20 at 500 · 150 ms ease-out-cubic · press −1 px · disabled 40 % · focus ring 2 px +2");
    let cols = ["rest", "hover", "pressed", "focus", "disabled", "selected"];
    let col_x = |i: usize| left + 150.0 + i as f32 * 128.0;
    for (i, c) in cols.iter().enumerate() {
        painter.text(pos2(col_x(i), y), Align2::LEFT_TOP, *c, font(text::XS2.size, weight::MEDIUM), p.muted_fg);
    }
    y += 22.0;
    let variants = [
        ("default", Variant::Default, "Criar", false),
        ("secondary", Variant::Secondary, "Copiar", false),
        ("outline", Variant::Outline, "Cancelar", true),
        ("ghost", Variant::Ghost, "Ver mais", false),
        ("ghost-destructive", Variant::GhostDestructive, "Remover", false),
        ("destructive", Variant::Destructive, "Apagar", false),
        ("success", Variant::Success, "Marcar feito", false),
        ("brand", Variant::Brand, "Começar", false),
        ("link", Variant::Link, "Abrir", false),
        ("tab", Variant::Tab, "Abertas", true),
    ];
    for (name, v, label, selectable) in variants {
        painter.text(pos2(left, y + 8.0), Align2::LEFT_TOP, name, font(text::XS.size, weight::MEDIUM), p.foreground);
        let mk = || Button::new(label).variant(v);
        put(ui, pos2(col_x(0), y), mk());
        put(ui, pos2(col_x(1), y), mk().pin(Pin::Hover));
        put(ui, pos2(col_x(2), y), mk().pin(Pin::Pressed));
        put(ui, pos2(col_x(3), y), mk().pin(Pin::Focus));
        put(ui, pos2(col_x(4), y), mk().enabled(false));
        if selectable {
            put(ui, pos2(col_x(5), y), mk().selected(true));
        }
        y += 40.0;
    }
    // sizes and icon buttons
    y += 6.0;
    painter.text(pos2(left, y + 12.0), Align2::LEFT_TOP, "sizes", font(text::XS.size, weight::MEDIUM), p.foreground);
    let mut x = col_x(0);
    for (s, name) in [(Size::Xs, "xs 24"), (Size::Sm, "sm 28"), (Size::Default, "default 32"), (Size::Lg, "lg 40"), (Size::Xl, "xl 48")] {
        let b = Button::new(name).variant(Variant::Outline).size(s).leading(Icon::Plus);
        let h = s.height();
        x += put(ui, pos2(x, y + (48.0 - h) / 2.0), b) + 10.0;
    }
    x += 16.0;
    let more = Button::icon(Icon::MoreV, "Mais ações").tooltip_side(super::tooltip::Side::Bottom, 0.0);
    x += put(ui, pos2(x, y + 10.0), more) + 10.0;
    for (s, v) in [(Size::IconXs, Variant::Ghost), (Size::IconSm, Variant::Ghost), (Size::Icon, Variant::Ghost), (Size::IconSm, Variant::Outline), (Size::Icon, Variant::Default)] {
        let b = Button::icon(Icon::MoreH, "Mais").variant(v).size(s);
        let h = s.height();
        let b = if v == Variant::Ghost && s == Size::Icon { b.pin(Pin::Hover) } else { b };
        x += put(ui, pos2(x, y + (48.0 - h) / 2.0), b) + 10.0;
    }

    // live triggers: a dropdown and a glass popover (click them)
    let ly = y + 58.0;
    painter.text(pos2(left, ly + 8.0), Align2::LEFT_TOP, "live", font(text::XS.size, weight::MEDIUM), p.foreground);
    let open = super::menu::is_open(&ctx, egui::Id::new("gallery_status"));
    let b = Button::new("Status").variant(Variant::Outline).size(Size::Sm).trailing(Icon::ChevronDown).selected(open).tooltip("Abre um DropdownMenu").min_width(96.0);
    let bs = b.measure(ui);
    let trig = ui.put(Rect::from_min_size(pos2(col_x(0), ly), bs), b);
    let trig = ui.interact(trig.rect, egui::Id::new("gallery_status"), egui::Sense::click()).union(trig);
    super::menu::Dropdown::new(&trig).align(super::float::Align::Start).side(super::float::Side::Bottom, 4.0).min_width(180.0).show(|m| {
        m.label("Status");
        let _ = m.item(Item::new("A fazer").inset());
        let _ = m.item(Item::new("Fazendo").current(true));
        let _ = m.item(Item::new("Fixar (fica aberto)").keep_open());
        if m.item(Item::new("Fechar")).clicked() {
            m.close();
        }
    });
    let b = Button::new("Popover glass").variant(Variant::Secondary).size(Size::Sm);
    let bs = b.measure(ui);
    let trig = ui.put(Rect::from_min_size(pos2(col_x(1) + 20.0, ly), bs), b);
    Popover::toggle(&trig)
        .configure(|pop| pop.variant(popover::Variant::Glass).side(super::float::Side::Bottom, 6.0).width(Some(240.0)).pad(vec2(14.0, 12.0)))
        .show(|ui| {
            ui.label(egui::RichText::new("Vidro: glass + rim + glass-shadow").color(p.foreground));
            ui.add_space(8.0);
            ui.add(Button::new("Ver tudo").variant(Variant::Ghost).size(Size::Sm).full_width());
        });

    // menus (right column)
    let mx = left + 950.0;
    let my = top + text::XL2.line_height + sp(5.0);
    heading(&painter, p, mx, my, "Menu", "popover · border · shadow-md · r 10 · items 32");
    let anchor = Rect::from_min_size(pos2(mx, my + 30.0), vec2(0.0, 0.0));
    Menu::new(egui::Id::new("gallery_menu"), anchor).show(&ctx, |m| {
        m.label("Mensagem");
        let _ = m.item(Item::new("Copiar texto").icon(Icon::Copy).shortcut("⌘C"));
        let _ = m.item(Item::new("Responder em thread").icon(Icon::Branch).pin_highlight());
        let _ = m.item(Item::new("Editar").icon(Icon::Pencil).enabled(false));
        m.submenu(Item::new("Mover").icon(Icon::Folder), |m| {
            let _ = m.item(Item::new("Clientes"));
            let _ = m.item(Item::new("Interno"));
        });
        m.separator();
        let _ = m.item(Item::new("Banners").checked(true));
        let _ = m.item(Item::new("Som").checked(false));
        m.separator();
        let _ = m.item(Item::new("Apagar").icon(Icon::Trash).destructive());
    });
    let cx = mx + 250.0;
    painter.text(pos2(cx, my + 30.0), Align2::LEFT_TOP, "context · r 8 · items r 6", font(text::XS.size, weight::MEDIUM), p.muted_fg);
    Menu::new(egui::Id::new("gallery_context"), Rect::from_min_size(pos2(cx, my + 50.0), Vec2::ZERO)).kind(Kind::Context).show(&ctx, |m| {
        let _ = m.item(Item::new("Silenciar"));
        let _ = m.item(Item::new("Marcar como lida").pin_highlight());
        let _ = m.item(Item::new("Sair da sala").destructive().pin_highlight());
    });

    // popover with inputs
    let py = my + 360.0;
    heading(&painter, p, mx, py, "Popover", "r 16 · p 16 · w 288");
    let mut a = String::from("Planejamento");
    let pop = Popover::new(egui::Id::new("gallery_popover"), Rect::from_min_size(pos2(mx, py + 26.0), Vec2::ZERO)).align(super::float::Align::Start).show(&ctx, |ui| {
        ui.label(egui::RichText::new("Fixar um link").font(font(text::SM.size, weight::MEDIUM)).color(p.foreground));
        ui.add_space(8.0);
        Input::new(&mut a).id(egui::Id::new("gallery_pop_input")).show(ui);
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.add(Button::new("Fixar").size(Size::Sm));
            ui.add(Button::new("Cancelar").variant(Variant::Ghost).size(Size::Sm));
        });
    });
    let _ = (pop.inner, pop.rect, pop.dismissed); // pinned open: nothing closes it

    // inputs (left, under the buttons)
    let iy = y + 108.0;
    heading(&painter, p, left, iy, "Input · Textarea", "36 · r 10 · shadow-edge · hover sidebar · focus ring · invalid");
    let fields = [("rest", false, false, false), ("focus", true, false, false), ("invalid", false, true, false), ("disabled", false, false, true)];
    for (i, (name, focus, invalid, disabled)) in fields.into_iter().enumerate() {
        let x = left + i as f32 * 220.0;
        painter.text(pos2(x, iy + 28.0), Align2::LEFT_TOP, name, font(text::XS2.size, weight::MEDIUM), p.muted_fg);
        let mut s = if i == 0 { String::new() } else { String::from("deco.cx") };
        let r = Rect::from_min_size(pos2(x, iy + 48.0), vec2(200.0, 36.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
            ui.add_enabled_ui(!disabled, |ui| {
                let mut f = Input::new(&mut s).hint("Nome da pasta").id(egui::Id::new(("gallery_input", i))).invalid(invalid);
                if focus {
                    f = f.pin_focus();
                }
                f.show(ui);
            });
        });
    }
    let mut t = String::from("O que é e com quem?\nViagem pra SP com o time");
    let r = Rect::from_min_size(pos2(left, iy + 100.0), vec2(420.0, input::AREA_MIN_H));
    ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
        Input::area(&mut t).id(egui::Id::new("gallery_area")).show(ui);
    });
    let mut s = String::new();
    let r = Rect::from_min_size(pos2(left + 440.0, iy + 100.0), vec2(200.0, 32.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
        Input::new(&mut s).size(input::Size::Sm).width(200.0).hint("sm 32").id(egui::Id::new("gallery_sm")).show(ui);
    });

    // checkbox · chip · separator · spinner (under the textarea)
    let cy = iy + 100.0 + input::AREA_MIN_H + 24.0;
    heading(&painter, p, left, cy, "Checkbox · Chip · Separator · Spinner", "16 r 4 tick 300 ms · chip sm 24 / lg 36 card edge · 1 px border · 1 turn/s");
    let r = Rect::from_min_size(pos2(left, cy + 32.0), vec2(640.0, 40.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(r).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        let mut on = true;
        super::checkbox::checkbox(ui, &mut on, "on");
        let mut off = false;
        super::checkbox::checkbox(ui, &mut off, "off");
        ui.add(super::chip::Chip::new("Trecho citado").icon(Icon::TextQuote));
        ui.add(super::chip::Chip::new("Abrir app").icon(Icon::Laptop).size(super::chip::Size::Lg).sense_click());
        ui.add(super::spinner::Spinner::new().size(16.0));
        ui.add(super::spinner::Spinner::new().size(super::checkbox::SIZE * 1.75));
    });
    // Badge: every tone, the three sizes, an icon in the tone
    let r = Rect::from_min_size(pos2(left, cy + 92.0), vec2(640.0, 28.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(r).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
        use super::badge::{Badge, Size as B, Variant as V};
        ui.spacing_mut().item_spacing.x = 8.0;
        for (t, v) in [("3/5", V::Default), ("muted", V::Muted), ("entregue", V::Success), ("atenção", V::Warning), ("urgente", V::Destructive), ("agent", V::Agent), ("info", V::Info), ("novo", V::Brand)] {
            ui.add(Badge::new(t).variant(v));
        }
        ui.add(Badge::new("sm").variant(V::Success).size(B::Sm));
        ui.add(Badge::new("lg").variant(V::Agent).size(B::Lg).icon(Icon::Check));
    });
    // EmptyState: inline, the error tone and its action
    let r = Rect::from_min_size(pos2(left, cy + 128.0), vec2(320.0, 260.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
        super::empty_state::EmptyState::new("Não deu para carregar")
            .icon(Icon::X)
            .description("A conexão caiu. Tente de novo.")
            .size(super::empty_state::Size::Inline)
            .tone(super::empty_state::Tone::Error)
            .action(None, "Tentar de novo")
            .show(ui, |_| {});
    });
    let r = Rect::from_min_size(pos2(left, cy + 80.0), vec2(640.0, 1.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
        super::separator::separator(ui);
    });
    // Avatar: initials on the four tints (squares), solid (circles), muted; the size scale; a selected one
    {
        use super::avatar::{Shape, Size as A, Tone, paint_initials, radius as ar, selected_ring};
        let mut x = left + 340.0;
        let y = cy + 140.0;
        for name in ["Ana Souza", "Produto", "Bia Teste", "deco"] {
            paint_initials(&painter, Rect::from_min_size(pos2(x, y), vec2(40.0, 40.0)), Shape::Square, A::Base, name, None, false);
            paint_initials(&painter, Rect::from_min_size(pos2(x, y + 48.0), vec2(40.0, 40.0)), Shape::Circle, A::Base, name, Some(Tone::Solid), false);
            x += 48.0;
        }
        paint_initials(&painter, Rect::from_min_size(pos2(x, y), vec2(40.0, 40.0)), Shape::Square, A::Base, "Acme", None, true);
        let sel = Rect::from_min_size(pos2(x, y + 48.0), vec2(40.0, 40.0));
        paint_initials(&painter, sel, Shape::Square, A::Base, "Acme", None, false);
        selected_ring(&painter, sel, ar(Shape::Square, A::Base));
        let mut x = left + 340.0;
        for s in [A::Xs2, A::Xs, A::Sm, A::Md, A::Base, A::Lg, A::Chat] {
            let side = s.side();
            paint_initials(&painter, Rect::from_min_size(pos2(x, y + 100.0 + 56.0 - side), vec2(side, side)), Shape::Square, s, "Sala Teste", None, false);
            x += side + 8.0;
        }
    }

    // Slider (right of the menu): live, at 40 and 75, and disabled
    {
        let sx = right - 176.0;
        let sy = top + 236.0;
        painter.text(pos2(sx, sy), Align2::LEFT_TOP, "Slider · track 4 · thumb 16 edge", font(text::XS.size, weight::MEDIUM), p.muted_fg);
        for (i, (v, on)) in [(40.0, true), (75.0, true), (20.0, false)].into_iter().enumerate() {
            let key = egui::Id::new(("gallery_slider", i));
            let mut value: f64 = ctx.data(|d| d.get_temp(key)).unwrap_or(v);
            let r = Rect::from_min_size(pos2(sx, sy + 24.0 + i as f32 * 40.0), vec2(176.0, super::slider::HEIGHT));
            ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
                super::slider::slider(ui, &mut value, 0.0, 100.0, 1.0, on, "Volume");
            });
            ctx.data_mut(|d| d.insert_temp(key, value));
        }
    }

    // dialog over a scrim box (bottom right)
    let dbox = Rect::from_min_max(pos2(mx - 20.0, py + 250.0), pos2(right, full.bottom() - sp(4.0)));
    painter.text(pos2(dbox.left(), dbox.top() - 20.0), Align2::LEFT_TOP, "Dialog · glass · r 18 · p 24 · title 22/500", font(text::XS.size, weight::MEDIUM), p.muted_fg);
    painter.rect_filled(dbox, radius::LG, p.sidebar);
    for k in 0..6 {
        painter.text(pos2(dbox.left() + 16.0, dbox.top() + 14.0 + k as f32 * 22.0), Align2::LEFT_TOP, "Sala principal · mensagens por trás do vidro", font(text::SM.size, weight::REGULAR), p.muted_fg);
    }
    painter.rect_filled(dbox, radius::LG, if dark { tokens::DARK.scrim } else { tokens::LIGHT.scrim });
    let d = Dialog::new("gallery_dialog")
        .busy(false)
        .title("Apagar mensagem?")
        .description("Ela some para todo mundo e fica \"Mensagem apagada\" no lugar.")
        .width(dbox.width() - 48.0)
        .preview(dbox.center())
        .show(&ctx, |ui| {
            dialog::footer(ui, |ui| {
                ui.add(Button::new("Apagar").variant(Variant::Destructive));
                ui.add(Button::new("Cancelar").variant(Variant::Outline));
            });
        });
    let _ = (d.inner, d.close); // pinned open
}

fn heading(painter: &egui::Painter, p: &Palette, left: f32, y: f32, title: &str, note: &str) -> f32 {
    let g = painter.layout_no_wrap(title.into(), font(text::LG.size, weight::SEMIBOLD), p.foreground);
    let w = g.size().x;
    painter.galley(pos2(left, y), g, p.foreground);
    painter.text(pos2(left + w + sp(3.0), y + 5.0), Align2::LEFT_TOP, note, font(text::SM.size, weight::REGULAR), p.muted_fg);
    y + text::LG.line_height + sp(3.0)
}

fn hex(c: Color32) -> String {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    if a == 255 { format!("#{r:02x}{g:02x}{b:02x}") } else { format!("#{r:02x}{g:02x}{b:02x}{a:02x}") }
}

/// An agent's Markdown with every block the web's RichNodes styles.
const RICH_SAMPLE: &str = r#"Feito, @gimenes. O build passou com `cargo test` e **171 testes**; o _diff_ ficou ~~grande~~ pequeno.

> Uma citação: o web usa `border-l-2` e o texto apagado.
> Segunda linha da citação.

1. Primeiro passo
2. Segundo passo com [um link](https://deco.chat)

```rust
fn main() {
    println!("uma linha bem comprida que passa da largura do bloco e rola de lado em vez de quebrar a linha");
}
```

| Área | Web | Desktop |
|:--|:-:|--:|
| Código | p-3 · 12/20 | igual |
| Citação | my-3 · pl-3 | igual |

---

Fim, com @vibe e @valls."#;

fn richtext(ui: &mut Ui, p: &Palette, dark: bool) {
    let full = ui.max_rect();
    ui.painter().rect_filled(full, 0.0, p.background);
    crate::md::set_mentions(&["g@x @gimenes".into(), "v@x @valls".into()], &Default::default(), "v@x");
    let left = full.left() + sp(8.0);
    let top = full.top() + sp(6.0);
    let col = 560.0;
    ui.painter().text(pos2(left, top), Align2::LEFT_TOP, "Rich text", font(text::XL2.size, weight::SEMIBOLD), p.foreground);
    ui.painter().text(pos2(full.right() - sp(8.0), top + 8.0), Align2::RIGHT_TOP, format!("{} · src/md.rs · rich-text/RichNodes.svelte", if dark { "dark" } else { "light" }), font(text::XS.size, weight::REGULAR), p.muted_fg);
    let y = top + text::XL2.line_height + sp(5.0);
    let agent = Rect::from_min_size(pos2(left, y), vec2(col, full.bottom() - y - sp(6.0)));
    ui.scope_builder(egui::UiBuilder::new().max_rect(agent), |ui| crate::md::chat(ui, RICH_SAMPLE, p));
    let x = left + col + sp(12.0);
    let person = Rect::from_min_size(pos2(x, y), vec2(col, 300.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(person), |ui| {
        ui.spacing_mut().item_spacing.y = sp(4.0);
        crate::md::label(ui, crate::md::person_text("Uma pessoa: oi @gimenes e @valls, veja `npm i` e https://deco.chat/x", p));
        crate::md::chat(ui, "👍", p);
        crate::md::chat(ui, "🎉 🚀", p);
        crate::md::label(ui, crate::md::person_text("ok 👍 (texto com emoji: tamanho normal)", p));
    });
}

/// The sizes the app draws its icons at (points), smallest to largest.
const ICON_SIZES: [f32; 6] = [12.0, 14.0, 16.0, 18.0, 20.0, 24.0];

/// Every icon in a cell per size, three columns of rows: its variant, its Untitled UI name, then the sizes.
fn icons(ui: &mut Ui, p: &Palette, dark: bool) {
    let full = ui.max_rect();
    let painter = ui.painter().clone();
    painter.rect_filled(full, 0.0, p.background);
    let left = full.left() + sp(8.0);
    let top = full.top() + sp(6.0);
    painter.text(pos2(left, top), Align2::LEFT_TOP, "Icons", font(text::XL2.size, weight::SEMIBOLD), p.foreground);
    let note = format!("{} · {} icons · src/icons.rs · sizes {}", if dark { "dark" } else { "light" }, Icon::ALL.len(), ICON_SIZES.map(|s| s.to_string()).join(" / "));
    painter.text(pos2(full.right() - sp(8.0), top + 8.0), Align2::RIGHT_TOP, note, font(text::XS.size, weight::REGULAR), p.muted_fg);
    let y0 = top + text::XL2.line_height + sp(5.0);
    let rows = Icon::ALL.len().div_ceil(3);
    let col_w = (full.width() - sp(16.0)) / 3.0;
    let row_h = ((full.bottom() - y0 - sp(4.0)) / rows as f32).min(30.0);
    for (i, &icon) in Icon::ALL.iter().enumerate() {
        let x = left + col_w * (i / rows) as f32;
        let y = y0 + row_h * (i % rows) as f32;
        let mid = y + row_h / 2.0;
        painter.text(pos2(x, mid), Align2::LEFT_CENTER, format!("{icon:?}"), font(text::XS.size, weight::MEDIUM), p.foreground);
        painter.text(pos2(x + 112.0, mid), Align2::LEFT_CENTER, icon.name(), font(text::XS.size, weight::REGULAR), p.muted_fg);
        let mut cx = x + 262.0;
        for size in ICON_SIZES {
            let cell = Rect::from_center_size(pos2(cx + 14.0, mid), Vec2::splat(size));
            crate::icons::paint(&painter, cell, icon, size, p.foreground);
            cx += 32.0;
        }
    }
}
