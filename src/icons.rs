//! The few Lucide icons the chrome uses (the web's icon set), drawn with egui's painter from their
//! 24-unit paths: no icon font to load. Stroke 2 units, as Lucide's.
// ponytail: hand-traced subset; embed a Lucide font when the list grows past a screen (GAPS #24).

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, vec2};

#[derive(Clone, Copy)]
pub enum Icon {
    Search,
    User,
    UserPlus,
    Users,
    Doc,
    MoreV,
    Plus,
    Smile,
    Mic,
    ArrowUp,
    ArrowLeft,
    ArrowRight,
    CircleCheck,
    Circle,
    ChevronDown,
    ChevronUp,
    ChevronLeft,
    ChevronRight,
    Check,
    ReplyBack,
    Copy,
    Branch,
    /// untitled-ui folder (a rail folder, open; the room menu's Mover ▸ <pasta>).
    Folder,
    Grid,
    Pin,
    Trash,
    X,
    Pencil,
    Expand,
    Shrink,
    MoreH,
    Flag,
    Bell,
    Share,
    /// The web's chevron-selector-vertical (a picker's ⌃⌄).
    ChevronsUpDown,
    /// The Tema control: automatic (contrast), light (sun), dark (moon).
    Contrast,
    Sun,
    Moon,
    /// Untitled UI clock and eye: a thread's Fazendo and Requer ação (web room-sidebar/model.ts epicStatusLooks).
    Clock,
    Eye,
    /// untitled-ui volume-max (the call badge's speaker).
    Volume,
    /// untitled-ui laptop-01 and cloud-01 (the agent picker's Computador / Nuvem).
    Laptop,
    Cloud,
    /// untitled-ui link-external-01 (a doc app's "Abrir no painel Apps").
    LinkExternal,
    /// untitled-ui refresh-cw-01 (the foot's "Nova versão").
    Refresh,
    /// untitled-ui message-circle-01 (an open thread in the home's Inbox).
    MessageCircle,
    /// paperclip (the composer's "Anexar arquivo").
    Paperclip,
    /// at-sign (the composer's "Mencionar alguém").
    AtSign,
    /// download-01 (a message file's "Baixar").
    Download,
    /// hash-02 (the composer's "Mencionar sala").
    Hash,
    Lock,
    /// bar-chart-square-02 (the composer's "Criar votação").
    Poll,
}

/// Draws `icon` centred in `rect` at `size` px.
pub fn paint(p: &Painter, rect: Rect, icon: Icon, size: f32, color: Color32) {
    let c = rect.center();
    let s = size / 24.0;
    let at = |x: f32, y: f32| c + vec2((x - 12.0) * s, (y - 12.0) * s);
    let st = Stroke::new((2.0 * s).max(1.1), color);
    let line = |pts: &[(f32, f32)]| p.add(Shape::line(pts.iter().map(|&(x, y)| at(x, y)).collect(), st));
    let circle = |x: f32, y: f32, r: f32| p.circle_stroke(at(x, y), r * s, st);
    let dot = |x: f32, y: f32| p.circle_filled(at(x, y), 1.25 * s.max(0.8), color);
    // arc of centre (x, y), radius r, from a0 to a1 degrees (0 = right, 90 = down)
    let arc = |x: f32, y: f32, r: f32, a0: f32, a1: f32| {
        let pts: Vec<Pos2> = (0..=12)
            .map(|i| {
                let a = (a0 + (a1 - a0) * i as f32 / 12.0).to_radians();
                at(x + r * a.cos(), y + r * a.sin())
            })
            .collect();
        p.add(Shape::line(pts, st));
    };
    match icon {
        Icon::Paperclip => {
            line(&[(21.44, 11.05), (12.25, 20.24)]);
            arc(8.0, 16.0, 6.0, 45.0, 225.0);
            line(&[(3.76, 11.75), (12.33, 3.18)]);
            arc(15.165, 6.01, 4.0, 225.0, 405.0);
            line(&[(18.0, 8.84), (9.41, 17.41)]);
            arc(7.995, 15.995, 2.0, 45.0, 225.0);
            line(&[(6.58, 14.58), (15.07, 6.1)]);
        }
        Icon::AtSign => {
            circle(12.0, 12.0, 4.0);
            line(&[(16.0, 8.0), (16.0, 13.0)]);
            arc(19.0, 13.0, 3.0, 180.0, 0.0);
            line(&[(22.0, 13.0), (22.0, 12.0)]);
            arc(12.0, 12.0, 10.0, 360.0, 53.13);
        }
        Icon::Hash => {
            line(&[(4.0, 9.0), (20.0, 9.0)]);
            line(&[(4.0, 15.0), (20.0, 15.0)]);
            line(&[(10.0, 3.0), (8.0, 21.0)]);
            line(&[(16.0, 3.0), (14.0, 21.0)]);
        }
        Icon::Lock => {
            // lock-01: the body, and the shackle over it
            p.rect_stroke(Rect::from_min_max(at(4.0, 11.0), at(20.0, 21.5)), 3.0 * s, st, egui::StrokeKind::Middle);
            line(&[(7.0, 11.0), (7.0, 8.0)]);
            arc(12.0, 8.0, 5.0, 180.0, 360.0);
            line(&[(17.0, 8.0), (17.0, 11.0)]);
        }
        Icon::Poll => {
            p.rect_stroke(Rect::from_min_max(at(3.0, 3.0), at(21.0, 21.0)), 3.0 * s, st, egui::StrokeKind::Middle);
            line(&[(8.0, 13.0), (8.0, 17.0)]);
            line(&[(12.0, 8.0), (12.0, 17.0)]);
            line(&[(16.0, 11.0), (16.0, 17.0)]);
        }
        Icon::Download => {
            line(&[(21.0, 15.0), (21.0, 19.0), (19.0, 21.0), (5.0, 21.0), (3.0, 19.0), (3.0, 15.0)]);
            line(&[(7.0, 10.0), (12.0, 15.0), (17.0, 10.0)]);
            line(&[(12.0, 15.0), (12.0, 3.0)]);
        }
        Icon::Search => {
            circle(11.0, 11.0, 8.0);
            line(&[(21.0, 21.0), (16.65, 16.65)]);
        }
        Icon::User => {
            circle(12.0, 7.0, 4.0);
            line(&[(5.0, 21.0), (5.0, 19.0)]);
            arc(9.0, 19.0, 4.0, 180.0, 270.0);
            line(&[(9.0, 15.0), (15.0, 15.0)]);
            arc(15.0, 19.0, 4.0, 270.0, 360.0);
            line(&[(19.0, 19.0), (19.0, 21.0)]);
        }
        // untitled-ui user-plus-01: the person a little left, a + at the bottom right
        Icon::UserPlus => {
            circle(10.0, 7.0, 4.0);
            line(&[(3.0, 21.0), (3.0, 19.0)]);
            arc(7.0, 19.0, 4.0, 180.0, 270.0);
            line(&[(7.0, 15.0), (12.0, 15.0)]);
            line(&[(19.0, 15.0), (19.0, 21.0)]);
            line(&[(16.0, 18.0), (22.0, 18.0)]);
        }
        Icon::Users => {
            circle(9.0, 7.0, 4.0);
            line(&[(2.0, 21.0), (2.0, 19.0)]);
            arc(6.0, 19.0, 4.0, 180.0, 270.0);
            line(&[(6.0, 15.0), (12.0, 15.0)]);
            arc(12.0, 19.0, 4.0, 270.0, 360.0);
            line(&[(16.0, 19.0), (16.0, 21.0)]);
            arc(16.0, 7.0, 3.9, -75.0, 75.0);
            arc(18.0, 19.0, 4.0, 290.0, 360.0);
            line(&[(22.0, 19.0), (22.0, 21.0)]);
        }
        Icon::Doc => {
            p.rect_stroke(Rect::from_min_max(at(5.0, 3.0), at(19.0, 21.0)), 2.0 * s, st, egui::StrokeKind::Middle);
            line(&[(9.0, 8.0), (15.0, 8.0)]);
            line(&[(9.0, 12.0), (15.0, 12.0)]);
            line(&[(9.0, 16.0), (13.0, 16.0)]);
        }
        Icon::MoreV => {
            dot(12.0, 5.0);
            dot(12.0, 12.0);
            dot(12.0, 19.0);
        }
        Icon::Trash => {
            line(&[(3.0, 6.0), (21.0, 6.0)]);
            line(&[(19.0, 6.0), (18.0, 20.0), (17.0, 21.0), (7.0, 21.0), (6.0, 20.0), (5.0, 6.0)]);
            line(&[(8.0, 6.0), (8.0, 4.0), (9.0, 3.0), (15.0, 3.0), (16.0, 4.0), (16.0, 6.0)]);
        }
        Icon::Plus => {
            line(&[(5.0, 12.0), (19.0, 12.0)]);
            line(&[(12.0, 5.0), (12.0, 19.0)]);
        }
        Icon::Smile => {
            circle(12.0, 12.0, 10.0);
            arc(12.0, 11.0, 4.5, 30.0, 150.0);
            dot(9.0, 9.0);
            dot(15.0, 9.0);
        }
        Icon::Mic => {
            p.rect_stroke(Rect::from_min_max(at(9.0, 2.0), at(15.0, 15.0)), 3.0 * s, st, egui::StrokeKind::Middle);
            line(&[(19.0, 10.0), (19.0, 11.0)]);
            arc(12.0, 11.0, 7.0, 0.0, 180.0);
            line(&[(5.0, 11.0), (5.0, 10.0)]);
            line(&[(12.0, 18.0), (12.0, 22.0)]);
        }
        Icon::ArrowUp => {
            line(&[(5.0, 12.0), (12.0, 5.0), (19.0, 12.0)]);
            line(&[(12.0, 5.0), (12.0, 19.0)]);
        }
        Icon::ArrowLeft => {
            line(&[(12.0, 19.0), (5.0, 12.0), (12.0, 5.0)]);
            line(&[(5.0, 12.0), (19.0, 12.0)]);
        }
        Icon::ArrowRight => {
            line(&[(12.0, 5.0), (19.0, 12.0), (12.0, 19.0)]);
            line(&[(5.0, 12.0), (19.0, 12.0)]);
        }
        Icon::CircleCheck => {
            circle(12.0, 12.0, 10.0);
            line(&[(9.0, 12.0), (11.0, 14.0), (15.0, 10.0)]);
        }
        Icon::Circle => {
            circle(12.0, 12.0, 10.0);
        }
        Icon::MessageCircle => {
            // the bubble, open at its bottom left where the tail is
            arc(12.0, 12.0, 9.0, 150.0, 480.0);
            line(&[(4.2, 16.5), (3.0, 21.0), (7.5, 19.8)]);
        }
        Icon::ChevronDown => {
            line(&[(6.0, 9.0), (12.0, 15.0), (18.0, 9.0)]);
        }
        Icon::ChevronUp => {
            line(&[(6.0, 15.0), (12.0, 9.0), (18.0, 15.0)]);
        }
        Icon::ChevronLeft => {
            line(&[(15.0, 18.0), (9.0, 12.0), (15.0, 6.0)]);
        }
        Icon::ChevronRight => {
            line(&[(9.0, 18.0), (15.0, 12.0), (9.0, 6.0)]);
        }
        Icon::Check => {
            line(&[(20.0, 6.0), (9.0, 17.0), (4.0, 12.0)]);
        }
        Icon::ReplyBack => {
            line(&[(9.0, 14.0), (4.0, 9.0), (9.0, 4.0)]);
            line(&[(4.0, 9.0), (14.5, 9.0)]);
            arc(14.5, 14.5, 5.5, -90.0, 90.0);
            line(&[(14.5, 20.0), (11.0, 20.0)]);
        }
        Icon::Copy => {
            p.rect_stroke(Rect::from_min_max(at(8.0, 8.0), at(22.0, 22.0)), 2.0 * s, st, egui::StrokeKind::Middle);
            line(&[(4.0, 16.0), (4.0, 16.0)]);
            arc(4.0, 14.0, 2.0, 90.0, 180.0);
            line(&[(2.0, 14.0), (2.0, 4.0)]);
            arc(4.0, 4.0, 2.0, 180.0, 270.0);
            line(&[(4.0, 2.0), (14.0, 2.0)]);
            arc(14.0, 4.0, 2.0, 270.0, 360.0);
        }
        Icon::Share => {
            // lucide share: an open box, an arrow up out of it
            line(&[(4.0, 12.0), (4.0, 20.0)]);
            arc(6.0, 20.0, 2.0, 90.0, 180.0);
            line(&[(6.0, 22.0), (18.0, 22.0)]);
            arc(18.0, 20.0, 2.0, 0.0, 90.0);
            line(&[(20.0, 20.0), (20.0, 12.0)]);
            line(&[(16.0, 6.0), (12.0, 2.0), (8.0, 6.0)]);
            line(&[(12.0, 2.0), (12.0, 15.0)]);
        }
        Icon::Pin => {
            // the web's pin-02: lucide's pin turned 45° (head up-right, needle down-left)
            let k = std::f32::consts::FRAC_1_SQRT_2;
            let turn = |pts: &[(f32, f32)]| pts.iter().map(|&(x, y)| (12.0 + (x - y) * k, 12.0 + (x + y - 24.0) * k)).collect::<Vec<_>>();
            line(&turn(&[(12.0, 17.0), (12.0, 22.0)]));
            line(&turn(&[(9.0, 10.76), (9.0, 4.0), (15.0, 4.0), (15.0, 10.76)]));
            line(&turn(&[(9.0, 10.76), (5.0, 15.0), (19.0, 15.0), (15.0, 10.76)]));
            line(&turn(&[(8.0, 4.0), (16.0, 4.0)]));
        }
        Icon::Grid => {
            for (x, y) in [(3.0, 3.0), (14.0, 3.0), (3.0, 14.0), (14.0, 14.0)] {
                p.rect_stroke(Rect::from_min_max(at(x, y), at(x + 7.0, y + 7.0)), 1.5 * s, st, egui::StrokeKind::Middle);
            }
        }
        Icon::X => {
            line(&[(18.0, 6.0), (6.0, 18.0)]);
            line(&[(6.0, 6.0), (18.0, 18.0)]);
        }
        Icon::Pencil => {
            line(&[(17.0, 3.0), (21.0, 7.0), (7.5, 20.5), (2.0, 22.0), (3.5, 16.5), (17.0, 3.0)]);
            line(&[(15.0, 5.0), (19.0, 9.0)]);
        }
        Icon::LinkExternal => {
            line(&[(15.0, 3.0), (21.0, 3.0), (21.0, 9.0)]);
            line(&[(21.0, 3.0), (12.0, 12.0)]);
            line(&[(10.0, 5.0), (7.0, 5.0)]);
            arc(7.0, 9.0, 4.0, 180.0, 270.0);
            line(&[(3.0, 9.0), (3.0, 17.0)]);
            arc(7.0, 17.0, 4.0, 90.0, 180.0);
            line(&[(7.0, 21.0), (15.0, 21.0)]);
            arc(15.0, 17.0, 4.0, 0.0, 90.0);
            line(&[(19.0, 17.0), (19.0, 14.0)]);
        }
        Icon::Refresh => {
            arc(12.0, 12.0, 9.0, 195.0, 360.0);
            line(&[(3.0, 4.0), (3.0, 10.0), (9.0, 10.0)]);
            arc(12.0, 12.0, 9.0, 15.0, 180.0);
            line(&[(21.0, 20.0), (21.0, 14.0), (15.0, 14.0)]);
        }
        Icon::Expand => {
            line(&[(15.0, 3.0), (21.0, 3.0), (21.0, 9.0)]);
            line(&[(9.0, 21.0), (3.0, 21.0), (3.0, 15.0)]);
            line(&[(21.0, 3.0), (14.0, 10.0)]);
            line(&[(3.0, 21.0), (10.0, 14.0)]);
        }
        Icon::Shrink => {
            line(&[(4.0, 14.0), (10.0, 14.0), (10.0, 20.0)]);
            line(&[(20.0, 10.0), (14.0, 10.0), (14.0, 4.0)]);
            line(&[(14.0, 10.0), (21.0, 3.0)]);
            line(&[(3.0, 21.0), (10.0, 14.0)]);
        }
        Icon::MoreH => {
            dot(5.0, 12.0);
            dot(12.0, 12.0);
            dot(19.0, 12.0);
        }
        Icon::Flag => {
            line(&[(4.0, 22.0), (4.0, 3.0)]);
            line(&[(4.0, 3.0), (8.0, 2.0), (12.0, 3.5), (16.0, 5.0), (20.0, 4.0), (20.0, 15.0), (16.0, 16.0), (12.0, 14.5), (8.0, 13.0), (4.0, 14.0)]);
        }
        Icon::Volume => {
            line(&[(10.0, 4.5), (6.0, 8.0), (2.5, 8.0), (2.5, 16.0), (6.0, 16.0), (10.0, 19.5), (10.0, 4.5)]);
            arc(11.0, 12.0, 6.0, -42.0, 42.0);
            arc(10.0, 12.0, 11.0, -40.0, 40.0);
        }
        Icon::Laptop => {
            p.rect_stroke(Rect::from_min_max(at(4.0, 4.0), at(20.0, 16.0)), 2.0 * s, st, egui::StrokeKind::Middle);
            line(&[(2.0, 20.0), (22.0, 20.0)]);
        }
        Icon::Cloud => {
            arc(8.0, 14.0, 4.5, 90.0, 270.0);
            arc(12.5, 10.5, 5.5, 200.0, 340.0);
            arc(17.0, 14.5, 4.0, 270.0, 450.0);
            line(&[(8.0, 18.5), (17.0, 18.5)]);
        }
        Icon::Bell => {
            arc(12.0, 8.0, 6.0, 180.0, 360.0);
            line(&[(6.0, 8.0), (6.0, 13.0), (3.0, 17.0), (21.0, 17.0), (18.0, 13.0), (18.0, 8.0)]);
            arc(12.0, 19.5, 2.0, 0.0, 180.0);
        }
        Icon::ChevronsUpDown => {
            line(&[(7.0, 15.0), (12.0, 20.0), (17.0, 15.0)]);
            line(&[(7.0, 9.0), (12.0, 4.0), (17.0, 9.0)]);
        }
        Icon::Contrast => {
            circle(12.0, 12.0, 9.0);
            let half: Vec<Pos2> = (0..=12).map(|i| (-90.0 + 15.0 * i as f32).to_radians()).map(|a| at(12.0 + 9.0 * a.cos(), 12.0 + 9.0 * a.sin())).collect();
            p.add(Shape::convex_polygon(half, color, Stroke::NONE));
        }
        Icon::Sun => {
            circle(12.0, 12.0, 4.0);
            for (x0, y0, x1, y1) in [(12.0, 2.0, 12.0, 4.0), (12.0, 20.0, 12.0, 22.0), (2.0, 12.0, 4.0, 12.0), (20.0, 12.0, 22.0, 12.0), (4.93, 4.93, 6.34, 6.34), (17.66, 17.66, 19.07, 19.07), (6.34, 17.66, 4.93, 19.07), (19.07, 4.93, 17.66, 6.34)] {
                line(&[(x0, y0), (x1, y1)]);
            }
        }
        Icon::Moon => {
            arc(12.0, 12.0, 9.0, 270.0, 0.0);
            arc(16.5, 7.5, 6.36, 225.0, 45.0);
        }
        Icon::Clock => {
            circle(12.0, 12.0, 10.0);
            line(&[(12.0, 6.0), (12.0, 12.0), (16.0, 14.0)]);
        }
        Icon::Eye => {
            // the almond from (2, 12) to (22, 12), 7 units up and down
            let lid = |sign: f32| (0..=16).map(|i| {
                let t = i as f32 / 8.0 - 1.0;
                (12.0 + 10.0 * t, 12.0 + sign * 7.0 * (1.0 - t * t).powf(0.75))
            }).collect::<Vec<_>>();
            line(&lid(-1.0));
            line(&lid(1.0));
            circle(12.0, 12.0, 3.0);
        }
        Icon::Folder => {
            line(&[(2.0, 7.0), (2.0, 5.0), (3.2, 3.2), (9.5, 3.0), (10.7, 3.6), (13.0, 7.0)]);
            p.rect_stroke(Rect::from_min_max(at(2.0, 7.0), at(22.0, 21.0)), 3.0 * s, st, egui::StrokeKind::Middle);
        }
        Icon::Branch => {
            line(&[(6.0, 3.0), (6.0, 15.0)]);
            circle(18.0, 6.0, 3.0);
            circle(6.0, 18.0, 3.0);
            arc(9.0, 9.0, 9.0, 0.0, 90.0);
        }
    }
}

/// Allocates a `size` square in the layout and draws the icon in it.
pub fn icon(ui: &mut egui::Ui, icon: Icon, size: f32, color: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover());
    paint(ui.painter(), rect, icon, size, color);
    resp
}
