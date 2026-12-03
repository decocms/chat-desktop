//! `DECO_DS_GALLERY=1`: the design system's foundations on one screen (the seed of the desktop's storybook). Every
//! color token as a light | dark swatch pair, the radius scale, the type scale at each weight, the spacing unit and the
//! tooltip (pinned open on each side; the page's theme shows it inverted).
//! With DECO_SCREENSHOT it saves the PNG and exits (DECO_THEME picks the page's theme; the swatches show both).

use super::tokens::{self, COLOR_NAMES};
use super::tooltip::{self, Side, Tip};
use super::{font, italic, radius, sp, text, weight};
use crate::theme::Palette;
use egui::text::{LayoutJob, TextFormat};
use egui::{Align2, Color32, FontId, Rect, Stroke, StrokeKind, Ui, pos2, vec2};

/// The window size the gallery is laid out for (points), used when DECO_SIZE is not set.
pub const SIZE: [f32; 2] = [1440.0, 900.0];

pub fn enabled() -> bool {
    std::env::var_os("DECO_DS_GALLERY").is_some()
}

pub fn show(ui: &mut Ui, p: &Palette, dark: bool) {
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
        painter.galley(pos2(left + label_w, row.center().y - g.size().y / 2.0), g, p.foreground);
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

    // tooltip (a row across the foot): each pinned open next to a 32 px ghost trigger
    let left = full.left() + sp(8.0);
    let y = full.bottom() - 112.0;
    painter.text(pos2(left, y), Align2::LEFT_TOP, "Tooltip", font(text::LG.size, weight::SEMIBOLD), p.foreground);
    for (i, note) in ["inverted · 12/16 500 · 8×4", "radius 10 · arrow 10 · no delay", "top · right 8 (rail) · bottom (doc)"].iter().enumerate() {
        painter.text(pos2(left, y + text::LG.line_height + 4.0 + 18.0 * i as f32), Align2::LEFT_TOP, *note, font(text::SM.size, weight::REGULAR), p.muted_fg);
    }
    let trigger = |c: egui::Pos2| {
        let r = Rect::from_center_size(c, vec2(32.0, 32.0));
        painter.rect_filled(r, radius::MD, p.muted);
        r
    };
    let cy = y + 52.0;
    let examples = [
        (300.0, Tip::new("Responder")),
        (450.0, Tip::new("Ana, Bruno e você reagiram").lead("👍").side(Side::Top, 6.0)),
        (620.0, Tip::new("Versões do doc").side(Side::Bottom, 0.0)),
        (730.0, Tip::new("Ciente").side(Side::Left, 0.0)),
        (760.0, Tip::new("Buscar (⌘K)").side(Side::Right, 8.0)),
        (
            900.0,
            Tip::new("Sala principal").note("Planejamento do lançamento").meta("2 esperando você · mensagens novas de pessoas").side(Side::Right, 8.0).max_width(256.0),
        ),
        (1330.0, Tip::new("Copiar a mensagem de convite (link da sala + setup do agent) para mandar no WhatsApp").max_width(320.0)),
    ];
    let bounds = full.shrink2(vec2(sp(8.0), 0.0));
    for (dx, tip) in examples {
        tooltip::paint_static(&painter, trigger(pos2(left + dx, cy)), &tip, p, bounds);
    }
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
