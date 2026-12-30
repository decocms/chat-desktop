//! Where you are, once (web room-shell/PlacePill, app-navigation/tints.ts `placePill`, RailRing, room-layout/threadsBox,
//! decocms/chat#1784; Pamela, deco.chat thread a2bc8406, mock "sidebar-box"): the top bar's pill (the place's icon, ringed
//! in its colour, and its name on a wash of it), the same ring around the open tile on the rail, the threads' box under the
//! bar, and a thread row's icon. The Inbox is the cube, round and purple; a room has its own colour (room_tint.rs).

use crate::ds::radius;
use crate::theme::Palette;
use egui::{pos2, Color32, Rect, Stroke, StrokeKind, Vec2};

/// The top bar's height.
pub const BAR_H: f32 = 52.0;
/// The threads' box: its width and its gap to the surface, the bar and the chat.
pub const BOX_W: f32 = 272.0;
pub const BOX_GAP: f32 = 8.0;
/// The column the open box takes.
pub const BOX_COLUMN: f32 = BOX_W + 2.0 * BOX_GAP;
/// The box's padding, inside its hairline.
pub const BOX_PAD: f32 = 8.0;

/// The box in the room's surface, under the bar; `shown` 0..1 while it slides out to the left.
pub fn box_rect(surface: Rect, shown: f32) -> Rect {
    let top = surface.top() + BAR_H + BOX_GAP;
    let left = surface.left() + BOX_GAP - BOX_COLUMN * (1.0 - shown);
    Rect::from_min_max(pos2(left, top), pos2(left + BOX_W, (surface.bottom() - BOX_GAP).max(top)))
}

/// The box's fill and hairline.
pub fn paint_box(painter: &egui::Painter, rect: Rect, p: &Palette) {
    painter.rect(rect, radius::XL, p.background, Stroke::new(1.0, p.border), StrokeKind::Inside);
}

/// The palette inside the box: it lies on the page, so what is drawn "in the sidebar's colour" takes the page's.
pub fn box_palette(p: &Palette) -> Palette {
    Palette { sidebar: p.background, ..*p }
}

/// How a place shows its colour: the pill's wash (14 %), the ring around its icon (50 %, none without a colour) and the
/// rail's ring (50 %, else the hairline's grey).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub wash: Color32,
    pub ring: Option<Color32>,
    pub rail: Color32,
}

pub fn look(tint: Option<&str>, p: &Palette) -> Look {
    match crate::rail::tint_color(tint) {
        Some(c) => Look { wash: c.gamma_multiply(0.14), ring: Some(c.gamma_multiply(0.5)), rail: c.gamma_multiply(0.5) },
        None => Look { wash: p.muted, ring: None, rail: p.border },
    }
}

/// The Inbox's colour.
pub const INBOX_TINT: &str = "purple";

/// The open place's ring on the rail: 3 px of its colour, 3 px out of its 36 px tile; round on the cube.
pub fn rail_ring(painter: &egui::Painter, tile: Rect, tint: Option<&str>, round: bool, p: &Palette) {
    let r = tile.expand(6.0);
    let corner = if round { r.width() / 2.0 } else { 16.0 };
    painter.rect_stroke(r, corner, Stroke::new(3.0, look(tint, p).rail), StrokeKind::Inside);
}

pub enum Icon<'a> {
    Cube,
    Room { id: &'a str, icon: Option<u64> },
}

pub struct Pill<'a> {
    pub title: &'a str,
    pub tint: Option<&'a str>,
    pub icon: Icon<'a>,
}

pub const PILL_H: f32 = 32.0;
/// What the pill has besides its name: 6, the 20 px icon, 8, and 10 after the name.
pub const PILL_AROUND: f32 = 6.0 + 20.0 + 8.0 + 10.0;
/// The widest the pill gets (`max-w-56`).
pub const PILL_MAX: f32 = 224.0;
/// The pill with no room for its name: the icon alone.
pub const PILL_ICON_ONLY: f32 = 6.0 + 20.0 + 6.0;

/// The pill's name, cut to what `width` (the whole pill's) leaves it; None when that is too little for a bit of it.
fn name(ui: &egui::Ui, title: &str, width: f32, p: &Palette) -> Option<std::sync::Arc<egui::Galley>> {
    let room = width.min(PILL_MAX) - PILL_AROUND;
    let mut job = egui::text::LayoutJob::simple_singleline(title.to_string(), crate::ds::body(crate::ds::weight::SEMIBOLD), p.foreground);
    job.wrap = egui::text::TextWrapping::truncate_at_width(room.max(0.0));
    let g = ui.painter().layout_job(job);
    (!g.elided || room >= crate::CRUMB_NAME_MIN).then_some(g)
}

/// How wide the pill is in `width`.
pub fn pill_width(ui: &egui::Ui, title: &str, width: f32, p: &Palette) -> f32 {
    name(ui, title, width, p).map_or(PILL_ICON_ONLY, |g| PILL_AROUND + g.size().x)
}

/// Draws the pill in `rect` (as wide as `pill_width` said). True when its name fits (cut or not), false for the icon alone.
pub fn paint_pill(ui: &egui::Ui, rect: Rect, width: f32, pill: &Pill, p: &Palette) -> bool {
    let painter = ui.painter();
    let look = look(pill.tint, p);
    painter.rect_filled(rect, 10.0, look.wash);
    let icon = Rect::from_min_size(pos2(rect.left() + 6.0, rect.center().y - 10.0), Vec2::splat(20.0));
    let round = matches!(pill.icon, Icon::Cube);
    match pill.icon {
        // the rail's cube at rest: its canvas is 48 around a 36 px tile (cube.rs)
        Icon::Cube => _ = painter.add(crate::cube::callback(Rect::from_center_size(icon.center(), Vec2::splat(20.0 * 48.0 / 36.0)), &crate::cube::Spin::default(), ui.visuals().dark_mode)),
        Icon::Room { id, icon: v } => _ = crate::avatar::paint_room(ui.ctx(), painter, icon, pill.title, radius::MD, v.map(|v| (id, v))),
    }
    if let Some(ring) = look.ring {
        painter.rect_stroke(icon.expand(2.0), if round { 12.0 } else { radius::MD + 2.0 }, Stroke::new(2.0, ring), StrokeKind::Outside);
    }
    let Some(g) = name(ui, pill.title, width, p) else { return false };
    painter.galley(pos2(icon.right() + 8.0, rect.center().y - g.size().y / 2.0), g, p.foreground);
    true
}

/// What a list row's face draws with (main.rs `inbox_item_at`): `painter` fades a done thread's, `solid` does not (the
/// rings, in the row's own fill `bg`).
pub struct RowFace<'a> {
    pub painter: &'a egui::Painter,
    pub solid: &'a egui::Painter,
    pub rect: Rect,
    pub bg: Color32,
}

/// The two halves of a thread row's 32 px slot: the room top left, who opened it bottom right.
pub fn row_icon_rects(slot: Rect) -> (Rect, Rect) {
    let s = Vec2::splat(21.0);
    (Rect::from_min_size(slot.min, s), Rect::from_min_size(slot.max - s, s))
}

/// A room's thread in a list (web ThreadRow `data-row-icon="thread"`): the room (a rounded square) and, over it, the
/// person who opened the thread, ringed 2 px in the row's fill. An agent's thread shows its person.
pub fn paint_row_icon(f: &RowFace, room: (&str, &str, Option<u64>), opener: &str) {
    let (id, title, icon) = room;
    let (tile, face) = row_icon_rects(f.rect);
    crate::avatar::paint_room(f.painter.ctx(), f.painter, tile, title, radius::MD, icon.map(|v| (id, v)));
    f.solid.circle_filled(face.center(), face.width() / 2.0 + 2.0, f.bg);
    crate::avatar::paint(f.painter.ctx(), f.painter, face, opener);
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;

    fn shapes(draw: impl FnMut(&mut egui::Ui)) -> Vec<egui::Shape> {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let mut out = ctx.run_ui(Default::default(), draw);
        // the frame's font atlas is never uploaded here: clear it, or dropping it panics (epaint TexturesDelta)
        out.textures_delta.clear();
        out.shapes.into_iter().map(|s| s.shape).collect()
    }

    fn strokes(s: &[egui::Shape]) -> Vec<(Rect, Stroke)> {
        s.iter().filter_map(|s| if let egui::Shape::Rect(r) = s { (r.stroke.width > 0.0).then_some((r.rect, r.stroke)) } else { None }).collect()
    }

    #[test]
    fn the_box_is_272_wide_8_from_the_frame_and_the_bar() {
        let surface = Rect::from_min_size(pos2(70.0, 8.0), vec2(824.0, 546.0));
        let b = box_rect(surface, 1.0);
        assert_eq!((b.left() - surface.left(), b.width(), b.top() - surface.top(), surface.bottom() - b.bottom()), (8.0, 272.0, 60.0, 8.0));
        // shut: all of it past the surface's left edge
        assert!(box_rect(surface, 0.0).right() <= surface.left());
    }

    #[test]
    fn a_place_wears_its_colour_and_a_grey_one_has_no_ring() {
        let p = crate::theme::LIGHT;
        let orange = crate::ds::tokens::LIGHT.room_tint_orange;
        assert_eq!(look(Some("orange"), &p), Look { wash: orange.gamma_multiply(0.14), ring: Some(orange.gamma_multiply(0.5)), rail: orange.gamma_multiply(0.5) });
        for none in [None, Some("teal")] {
            assert_eq!(look(none, &p), Look { wash: p.muted, ring: None, rail: p.border });
        }
    }

    /// The pill says the place's name once, 32 px high and never past 224; its ring is 2 px out of the 20 px icon.
    #[test]
    fn the_pill_names_the_place_and_rings_its_icon() {
        let p = crate::theme::LIGHT;
        for (title, tint) in [("Lançamento loja", Some("pink")), ("Uma sala com um nome comprido demais para a barra", None)] {
            let mut width = 0.0;
            let s = shapes(|ui| {
                width = pill_width(ui, title, 600.0, &p);
                let rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(width, PILL_H));
                assert!(paint_pill(ui, rect, 600.0, &Pill { title, tint, icon: Icon::Room { id: "r1", icon: None } }, &p));
            });
            assert!(width <= PILL_MAX, "{width}");
            assert_eq!(s.iter().filter(|s| matches!(s, egui::Shape::Text(t) if t.galley.text() == title)).count(), 1);
            let icon = Rect::from_min_size(pos2(16.0, 16.0), Vec2::splat(20.0));
            let ring = look(tint, &p).ring.map(|c| (icon.expand(2.0), Stroke::new(2.0, c)));
            assert_eq!(strokes(&s), ring.into_iter().collect::<Vec<_>>());
        }
    }

    #[test]
    fn with_no_room_for_the_name_the_pill_is_its_icon() {
        let p = crate::theme::LIGHT;
        shapes(|ui| {
            assert_eq!(pill_width(ui, "Lançamento loja", 60.0, &p), PILL_ICON_ONLY);
            // a short name that fits stays, however little room there is
            assert!(pill_width(ui, "RH", 70.0, &p) > PILL_ICON_ONLY);
        });
    }

    #[test]
    fn the_rails_ring_is_3_px_3_out_of_the_tile() {
        let p = crate::theme::LIGHT;
        let tile = Rect::from_min_size(pos2(20.0, 20.0), Vec2::splat(36.0));
        let s = shapes(|ui| rail_ring(ui.painter(), tile, Some("purple"), true, &p));
        let (r, stroke) = strokes(&s)[0];
        // inside `r`: 6 out less its own 3 leaves the 3 px gap
        assert_eq!((r, stroke.width, stroke.color), (tile.expand(6.0), 3.0, crate::ds::tokens::LIGHT.room_tint_purple.gamma_multiply(0.5)));
    }

    #[test]
    fn a_row_has_the_room_top_left_and_its_opener_bottom_right() {
        let slot = Rect::from_min_size(pos2(12.0, 10.0), Vec2::splat(32.0));
        let (room, face) = row_icon_rects(slot);
        assert_eq!((room.min, room.width(), face.max, face.width()), (slot.min, 21.0, slot.max, 21.0));
        let bg = crate::theme::LIGHT.sidebar_accent;
        let s = shapes(|ui| {
            let painter = ui.painter().clone();
            paint_row_icon(&RowFace { painter: &painter, solid: &painter, rect: slot, bg }, ("r1", "Loja", None), "ana@example.test");
        });
        assert!(s.iter().any(|s| matches!(s, egui::Shape::Circle(c) if c.fill == bg && c.center == face.center() && c.radius == 12.5)));
    }
}
