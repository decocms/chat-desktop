//! A room never seen, while its socket connects: the web's RoomSkeleton (room-shell/RoomSkeleton.svelte) in the room's
//! own frame, so nothing moves when the state lands: message rows (40 px face, name and time, text lines), thread rows
//! in the sidebar, a few doc lines. Bars are the web's Skeleton (`bg-secondary-hover animate-pulse rounded-md`): the secondary-hover token, a 2 s pulse,
//! still with reduced motion.

use crate::theme::Palette;
use egui::{Align2, Color32, Painter, Rect, pos2, vec2};

/// The bars' opacity at `t` seconds: 1 → 0.5 → 1 over 2 s; `still` (reduced motion, web tailwind.css): whole, no pulse.
fn pulse(t: f64, still: bool) -> f32 {
    if still { 1.0 } else { 0.75 + 0.25 * ((t % 2.0) as f32 * std::f32::consts::PI).cos() }
}

/// The bars' colour at this instant (`pulse`); keeps frames coming while it pulses.
pub fn ink(ctx: &egui::Context, _p: &Palette) -> Color32 {
    let still = crate::ds::motion::reduce_motion();
    if !still {
        ctx.request_repaint_after(std::time::Duration::from_millis(33));
    }
    crate::ds::colors(ctx).secondary_hover.gamma_multiply(pulse(ctx.input(|i| i.time), still))
}

/// A bar: the web Skeleton's `rounded-md` (8 px; a thinner bar is a pill).
fn bar(painter: &Painter, x: f32, y: f32, w: f32, h: f32, c: Color32) {
    painter.rect_filled(Rect::from_min_size(pos2(x, y), vec2(w, h)), crate::ds::radius::MD.min(h / 2.0), c);
}

/// The chat column: the room's mark and name over "Carregando…" in the middle, three message rows at the bottom.
pub fn messages(painter: &Painter, area: Rect, title: &str, c: Color32, p: &Palette) {
    let mid = pos2(area.center().x, area.top() + (area.height() - 3.0 * 84.0) / 2.0);
    let mark = Rect::from_center_size(mid - vec2(0.0, 30.0), vec2(48.0, 48.0));
    painter.rect_filled(mark, crate::ds::radius::XL, c);
    if !title.is_empty() {
        painter.text(mid + vec2(0.0, 12.0), Align2::CENTER_CENTER, title, crate::md::semibold(crate::ds::text::BASE.size), p.foreground);
    }
    let label = crate::i18n::tr("Carregando…");
    painter.text(mid + vec2(0.0, 38.0), Align2::CENTER_CENTER, label, crate::ds::font(crate::ds::text::SM.size, crate::ds::weight::REGULAR), p.muted_fg.gamma_multiply(c.a() as f32 / 255.0));
    let mut y = area.bottom() - 3.0 * 84.0 - 16.0;
    let x = area.left() + 12.0;
    let body = area.width() - 24.0 - 56.0;
    for (name, line, more) in [(96.0, 0.6, 0.4), (128.0, 0.8, 0.0), (80.0, 0.5, 0.0)] {
        painter.circle_filled(pos2(x + 20.0, y + 4.0 + 20.0), 20.0, c);
        let bx = x + 56.0;
        bar(painter, bx, y + 8.0, name, 12.0, c);
        bar(painter, bx + name + 8.0, y + 9.0, 40.0, 10.0, c);
        bar(painter, bx, y + 28.0, body * line, 12.0, c);
        if more > 0.0 {
            bar(painter, bx, y + 48.0, body * more, 12.0, c);
        }
        y += 84.0;
    }
}

/// The sidebar's thread rows (EpicTree): a face, a title bar, the status circle; `l`..`r` is the row's span.
pub fn threads(painter: &Painter, l: f32, r: f32, top: f32, c: Color32) {
    for (i, w) in [0.6, 0.4, 0.5].into_iter().enumerate() {
        let cy = top + 20.0 + 44.0 * i as f32;
        painter.circle_filled(pos2(l + 21.0, cy), 12.0, c);
        bar(painter, l + 43.0, cy - 5.0, (r - 30.0 - (l + 43.0)) * w, 10.0, c);
        painter.circle_filled(pos2(r - 16.0, cy), 7.0, c);
    }
}

/// One Inbox row's height in its skeleton (py-2.5 around a 20 px title line, 2 px, an 18 px preview line).
pub const INBOX_ROW: f32 = 60.0;

/// The Inbox list's rows while it loads (web InboxSkeleton): a 32 px face, the title bar (h-3, staggered widths) with
/// the time's (h-2.5 w-7) at the end, then the preview's bar (h-2.5); px-3, no dividers. `l`..`r` is the list's span.
pub fn inbox_rows(painter: &Painter, l: f32, r: f32, top: f32, rows: usize, c: Color32) {
    const TITLE: [f32; 8] = [0.75, 0.5, 2.0 / 3.0, 0.6, 0.8, 0.4, 0.5, 0.75];
    const PREVIEW: [f32; 8] = [11.0 / 12.0, 0.75, 0.8, 2.0 / 3.0, 5.0 / 6.0, 0.6, 0.75, 0.8];
    for i in 0..rows {
        let y = top + INBOX_ROW * i as f32 + 10.0;
        painter.circle_filled(pos2(l + 12.0 + 16.0, y + 16.0), 16.0, c);
        let x = l + 12.0 + 32.0 + 10.0;
        let span = (r - 12.0 - x).max(0.0);
        // the title line (h-5): the title's bar, the time's at the end (ml-auto, gap-1.5)
        bar(painter, r - 12.0 - 28.0, y + 10.0 - 5.0, 28.0, 10.0, c);
        bar(painter, x, y + 10.0 - 6.0, (span * TITLE[i % 8]).min(span - 28.0 - 6.0).max(0.0), 12.0, c);
        // the preview line (h-[18px])
        bar(painter, x, y + 20.0 + 2.0 + 9.0 - 5.0, span * PREVIEW[i % 8], 10.0, c);
    }
}

/// The doc pane: a heading and three lines.
pub fn doc(painter: &Painter, area: Rect, c: Color32) {
    let (x, w) = (area.left() + 16.0, area.width() - 32.0);
    let mut y = area.top() + 16.0;
    for (f, h) in [(0.4, 16.0), (1.0, 12.0), (5.0 / 6.0, 12.0), (0.6, 12.0)] {
        bar(painter, x, y, w * f, h, c);
        y += h + 12.0;
    }
}
