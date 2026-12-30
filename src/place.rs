//! The sidebar's place (web list-pills/ListTopBar `place`, app-navigation/tints.ts `placeLook`; Gui's pick, design
//! "C · topo" with the edge, decocms/chat#1770): the sidebar's top row names where it is, the Inbox or a room, with its
//! icon and its name; the place's colour is a 12% wash behind that row, the row's hairline and the sidebar's whole
//! outline. The Inbox takes the brand purple (the cube's top face, the nearest token); a room its own colour; a room
//! with no colour keeps the neutral hairlines and no wash, its row still with the icon and the name.

use crate::theme::Palette;
use egui::{pos2, vec2, Color32, Rect, Stroke};

/// What the row shows first: the rail's cube (the Inbox) or a room's tile (its icon, else its marble).
pub enum Icon<'a> {
    Cube,
    Room { id: &'a str, icon: Option<u64> },
}

pub struct Place<'a> {
    pub title: &'a str,
    /// None: no colour (the neutral hairlines).
    pub color: Option<Color32>,
    pub icon: Icon<'a>,
}

/// The place's colour: the brand purple for the Inbox, else the room's (rail.rs `tint_color`).
pub fn color(tint: Option<&str>, inbox: bool) -> Option<Color32> {
    if inbox { Some(crate::ds::tokens::LIGHT.brand_purple) } else { crate::rail::tint_color(tint) }
}

/// The header row in `head` (the sidebar's whole width): the wash, the hairline, the 36 px icon 12 in and the name after
/// it, up to `end` (where the + starts). The name's rect, for the hits.
pub fn paint_head(ui: &egui::Ui, head: Rect, end: f32, place: &Place, p: &Palette) -> Rect {
    let painter = ui.painter();
    if let Some(c) = place.color {
        painter.rect_filled(head, 0.0, c.gamma_multiply(0.12));
    }
    painter.hline(head.x_range(), head.bottom() - 0.5, Stroke::new(1.0, place.color.unwrap_or(p.border)));
    let tile = Rect::from_center_size(pos2(head.left() + 12.0 + 18.0, head.center().y), vec2(36.0, 36.0));
    match place.icon {
        // the rail's cube at rest, on its 48 px canvas around the tile (cube.rs)
        Icon::Cube => {
            painter.add(crate::cube::callback(Rect::from_center_size(tile.center(), vec2(48.0, 48.0)), &crate::cube::Spin::default(), ui.visuals().dark_mode));
        }
        Icon::Room { id, icon } => {
            crate::avatar::paint_room(ui.ctx(), painter, tile, place.title, crate::ds::radius::LG, icon.map(|v| (id, v)));
        }
    }
    let left = tile.right() + 10.0;
    let mut job = egui::text::LayoutJob::simple_singleline(place.title.to_string(), crate::ds::font(16.0, crate::ds::weight::SEMIBOLD), p.foreground);
    job.wrap = egui::text::TextWrapping { max_width: (end - left).max(0.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    let galley = painter.layout_job(job);
    let at = pos2(left, head.center().y - galley.size().y / 2.0);
    let rect = Rect::from_min_size(at, galley.size());
    painter.galley(at, galley, p.foreground);
    rect
}

/// The sidebar's outline in the place's colour over the card's own (web `outline-1`): its left corners are the
/// card's. `sidebar`: the sidebar's rect, its hairline just past its right edge.
pub fn edge(sidebar: Rect, color: Color32) -> egui::Shape {
    let r = Rect::from_min_max(sidebar.min - vec2(1.0, 1.0), pos2(sidebar.right() + 1.0, sidebar.bottom() + 1.0));
    let s = crate::ds::radius::SURFACE as u8;
    let corners = egui::CornerRadius { nw: s, sw: s, ne: 0, se: 0 };
    egui::epaint::RectShape::stroke(r, corners, Stroke::new(1.0, color), egui::StrokeKind::Inside).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a header and its edge draw, as shapes: the name's text and the outline's colour.
    fn drawn(place: &Place) -> (Vec<String>, Vec<Color32>) {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let p = crate::theme::LIGHT;
        let mut out = ctx.run_ui(Default::default(), |ui| {
            let head = Rect::from_min_size(pos2(0.0, 0.0), vec2(272.0, 52.0));
            paint_head(ui, head, 230.0, place, &p);
            if let Some(c) = place.color {
                ui.painter().add(edge(Rect::from_min_size(pos2(0.0, 0.0), vec2(271.0, 800.0)), c));
            }
        });
        // the frame's font atlas is never uploaded here: clear it, or dropping it panics (epaint TexturesDelta)
        out.textures_delta.clear();
        let (mut texts, mut strokes) = (vec![], vec![]);
        for s in out.shapes {
            match s.shape {
                egui::Shape::Text(t) => texts.push(t.galley.text().to_string()),
                egui::Shape::Rect(r) if r.stroke.width > 0.0 => strokes.push(r.stroke.color),
                _ => {}
            }
        }
        (texts, strokes)
    }

    #[test]
    fn the_inbox_header_says_inbox_and_its_edge_is_the_brand_purple() {
        let purple = crate::ds::tokens::LIGHT.brand_purple;
        assert_eq!(color(None, true), Some(purple));
        let (texts, strokes) = drawn(&Place { title: "Inbox", color: color(None, true), icon: Icon::Cube });
        assert!(texts.iter().any(|t| t == "Inbox"), "{texts:?}");
        assert!(strokes.contains(&purple), "{strokes:?}");
    }

    #[test]
    fn a_room_header_says_its_name_and_its_edge_is_its_colour() {
        let orange = crate::ds::tokens::LIGHT.room_tint_orange;
        assert_eq!(color(Some("orange"), false), Some(orange));
        let (texts, strokes) = drawn(&Place { title: "Lançamento loja", color: color(Some("orange"), false), icon: Icon::Room { id: "r1", icon: None } });
        assert!(texts.iter().any(|t| t == "Lançamento loja"), "{texts:?}");
        assert!(strokes.contains(&orange), "{strokes:?}");
    }

    #[test]
    fn a_room_with_no_colour_still_says_its_name_and_has_no_coloured_edge() {
        assert_eq!(color(None, false), None);
        assert_eq!(color(Some("teal"), false), None);
        let (texts, strokes) = drawn(&Place { title: "Geral", color: None, icon: Icon::Room { id: "r2", icon: None } });
        assert!(texts.iter().any(|t| t == "Geral"), "{texts:?}");
        assert!(strokes.is_empty(), "{strokes:?}");
    }
}
