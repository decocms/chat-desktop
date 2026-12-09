//! The few Lucide icons the chrome uses (the web's icon set), drawn with egui's painter from their
//! 24-unit paths: no icon font to load. Stroke 2 units, as Lucide's.
// ponytail: hand-traced subset; embed a Lucide font when the list grows past a screen (GAPS #24).

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, vec2};

/// Declares `Icon` and `Icon::ALL` from one list, so ALL always holds every variant (the gallery and the tests walk it).
macro_rules! icons {
    ($($(#[doc = $doc:literal])* $v:ident,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Icon {
            $($(#[doc = $doc])* $v,)*
        }

        impl Icon {
            /// Every icon, in declaration order.
            pub const ALL: &'static [Icon] = &[$(Icon::$v,)*];
        }
    };
}

icons! {
    /// Lucide bold / italic / underline / strikethrough / text-quote / code / square-code: the composer's
    /// formatting bar.
    Bold,
    Italic,
    Underline,
    Strikethrough,
    TextQuote,
    Code,
    SquareCode,
    Search,
    /// Lucide zap: the sidebar's Webhooks.
    Zap,
    UserPlus,
    Users,
    Doc,
    MoreV,
    Plus,
    Minus,
    Smile,
    Mic,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    CircleCheck,
    /// Lucide circle-alert (the web's alert-circle): an unsent message, an error.
    CircleAlert,
    Circle,
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    Check,
    /// A read receipt as WhatsApp draws it: two ticks almost on top of each other, the back one only a second stroke.
    CheckCheck,
    ReplyBack,
    Copy,
    Branch,
    /// untitled-ui folder (a rail folder, open; the room menu's Mover ▸ <pasta>).
    Folder,
    /// untitled-ui inbox-01 (the DM sidebar's "Caixa de entrada" row).
    Inbox,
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
    /// Lucide bell-off: a room whose notifications are quiet (mute.rs).
    BellOff,
    /// The web's chevron-selector-vertical (a picker's ⌃⌄).
    ChevronsUpDown,
    /// The Tema control: automatic (contrast), light (sun), dark (moon).
    Contrast,
    Sun,
    Moon,
    /// untitled-ui volume-max (the call badge's speaker).
    Volume,
    /// untitled-ui phone, phone-hang-up and microphone-off-01: a room's call (CallControls, CallSidebarRow,
    /// CallPanel). PR #57's call lines add a `Phone` of their own: fold the two together when both are in.
    CallPhone,
    HangUp,
    MicOff,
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
    /// untitled-ui link-01, archive, log-out-01, switch-vertical-01, camera-01 (the room menu, the edit dialog's
    /// icon badge).
    Link,
    /// untitled-ui star-01: a room out of / in your Favoritos (web FavoriteStar, `fill` currentColor when on).
    Star,
    StarFilled,
    Archive,
    LogOut,
    SwitchVertical,
    Camera,
    /// untitled-ui target-04 (a thread in ⌘K).
    Target,
    /// book-open-01 (the rail's guide).
    BookOpen,
    /// Untitled UI clock and eye: a thread's Fazendo and Em revisão (web room-sidebar/model.ts epicStatusLooks).
    Clock,
    Eye,
    /// untitled-ui globe-02 (a pinned site; the agent browser's live view).
    Globe,
    /// untitled-ui file-02 (a pinned file).
    File,
    /// A page with its corner folded and lines (Untitled UI file-06): text you read.
    FileText,
    /// A box with its right third split off (layout-right): open beside.
    LayoutRight,
    Play,
    Pause,
    /// Lucide triangle-alert, rocket and phone: a notice row's issue and deploy, a call line.
    AlertTriangle,
    Rocket,
    Phone,
}

impl Icon {
    /// The icon's Untitled UI name (the web's `<Icon icon="…">`); `app-` names are the web's own (icons.ts appIcons).
    pub fn name(self) -> &'static str {
        match self {
            Icon::Bold => "bold-01",
            Icon::Italic => "italic-01",
            Icon::Underline => "underline-01",
            Icon::Strikethrough => "strikethrough-01",
            Icon::TextQuote => "text-quote",
            Icon::Code => "code-01",
            Icon::SquareCode => "code-square-01",
            Icon::Search => "search-md",
            Icon::UserPlus => "user-plus-01",
            Icon::Users => "users-01",
            Icon::Doc => "file-02",
            Icon::MoreV => "dots-vertical",
            Icon::Plus => "plus",
            Icon::Minus => "minus",
            Icon::Smile => "face-smile",
            Icon::Mic => "microphone-01",
            Icon::ArrowUp => "arrow-up",
            Icon::ArrowDown => "arrow-down",
            Icon::ArrowLeft => "arrow-left",
            Icon::ArrowRight => "arrow-right",
            Icon::CircleCheck => "check-circle",
            Icon::CircleAlert => "alert-circle",
            Icon::Circle => "circle",
            Icon::ChevronDown => "chevron-down",
            Icon::ChevronLeft => "chevron-left",
            Icon::ChevronRight => "chevron-right",
            Icon::Check => "check",
            Icon::CheckCheck => "check-check",
            Icon::ReplyBack => "reverse-left",
            Icon::Copy => "copy-01",
            Icon::Branch => "git-branch-01",
            Icon::Folder => "folder",
            Icon::Inbox => "inbox-01",
            Icon::Grid => "grid-01",
            Icon::Pin => "pin-02",
            Icon::Trash => "trash-01",
            Icon::X => "x",
            Icon::Pencil => "pencil-01",
            Icon::Expand => "expand-01",
            Icon::Shrink => "minimize-01",
            Icon::MoreH => "dots-horizontal",
            Icon::Flag => "flag-01",
            Icon::Bell => "bell-01",
            Icon::ChevronsUpDown => "chevron-selector-vertical",
            Icon::Contrast => "contrast-01",
            Icon::Sun => "sun",
            Icon::Moon => "moon-01",
            Icon::Volume => "volume-max",
            Icon::CallPhone => "phone",
            Icon::HangUp => "phone-hang-up",
            Icon::MicOff => "microphone-off-01",
            Icon::Laptop => "app-laptop",
            Icon::Cloud => "cloud-01",
            Icon::LinkExternal => "link-external-01",
            Icon::Refresh => "refresh-cw-01",
            Icon::MessageCircle => "message-circle-01",
            Icon::Paperclip => "paperclip",
            Icon::AtSign => "at-sign",
            Icon::Download => "download-01",
            Icon::Hash => "hash-02",
            Icon::Lock => "lock-01",
            Icon::Poll => "bar-chart-square-02",
            Icon::Link => "link-01",
            Icon::Star => "star-01",
            Icon::StarFilled => "star-01",
            Icon::Archive => "archive",
            Icon::LogOut => "log-out-01",
            Icon::SwitchVertical => "switch-vertical-01",
            Icon::Camera => "camera-01",
            Icon::Target => "target-04",
            Icon::BookOpen => "book-open-01",
            Icon::Clock => "clock",
            Icon::Eye => "eye",
            Icon::Globe => "globe-02",
            Icon::File => "file-02",
            Icon::FileText => "file-06",
            Icon::LayoutRight => "layout-right",
            Icon::Play => "play",
            Icon::Pause => "pause",
            Icon::AlertTriangle => "alert-triangle",
            Icon::Rocket => "rocket-01",
            Icon::Phone => "phone",
        }
    }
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
        Icon::Minus => {
            line(&[(5.0, 12.0), (19.0, 12.0)]);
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
        Icon::ArrowDown => {
            line(&[(5.0, 12.0), (12.0, 19.0), (19.0, 12.0)]);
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
        Icon::AlertTriangle => {
            line(&[(12.0, 3.5), (21.5, 20.0), (2.5, 20.0), (12.0, 3.5)]);
            line(&[(12.0, 9.0), (12.0, 13.0)]);
            dot(12.0, 16.8);
        }
        Icon::Rocket => {
            line(&[(12.0, 15.0), (9.0, 12.0), (11.0, 8.0), (15.0, 4.5), (22.0, 2.0), (20.5, 8.0), (16.0, 13.0), (12.0, 15.0)]);
            line(&[(9.0, 12.0), (4.0, 12.0), (6.0, 8.5), (11.0, 8.0)]);
            line(&[(12.0, 15.0), (12.0, 20.0), (15.5, 18.0), (16.0, 13.0)]);
            line(&[(4.5, 16.5), (2.5, 21.5), (7.5, 19.5), (7.4, 16.6), (4.5, 16.5)]);
        }
        Icon::Phone => {
            line(&[
                (22.0, 16.9), (22.0, 20.0), (20.0, 22.0), (15.0, 20.5), (11.2, 18.9), (8.0, 16.0), (5.2, 12.9), (3.5, 9.0), (2.1, 4.1),
                (4.1, 2.0), (7.1, 2.0), (9.1, 3.7), (9.8, 6.5), (9.4, 8.6), (8.1, 9.9), (11.0, 13.5), (14.1, 15.9), (15.4, 14.6),
                (17.5, 14.2), (20.3, 14.9), (22.0, 16.9),
            ]);
        }
        Icon::CircleCheck => {
            circle(12.0, 12.0, 10.0);
            line(&[(9.0, 12.0), (11.0, 14.0), (15.0, 10.0)]);
        }
        Icon::CircleAlert => {
            circle(12.0, 12.0, 10.0);
            line(&[(12.0, 8.0), (12.0, 12.0)]);
            line(&[(12.0, 16.0), (12.01, 16.0)]);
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
        Icon::ChevronLeft => {
            line(&[(15.0, 18.0), (9.0, 12.0), (15.0, 6.0)]);
        }
        Icon::ChevronRight => {
            line(&[(9.0, 18.0), (15.0, 12.0), (9.0, 6.0)]);
        }
        Icon::Check => {
            line(&[(20.0, 6.0), (9.0, 17.0), (4.0, 12.0)]);
        }
        Icon::CheckCheck => {
            // the front tick whole; the back one 4.5 to its right, its short leg a stub just past the front's long stroke
            line(&[(1.5, 12.5), (6.5, 17.5), (17.0, 6.0)]);
            line(&[(9.75, 16.25), (11.0, 17.5), (21.5, 6.0)]);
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
        Icon::CallPhone | Icon::HangUp => {
            // the handset; hung up = turned 135° (the web's phone-hang-up lies flat, its ends down)
            const PHONE: &[(f32, f32)] = &[
                (22.0, 16.9), (22.0, 20.0), (20.0, 22.0), (15.0, 20.5), (11.2, 18.9), (8.0, 16.0), (5.2, 12.9), (3.5, 9.0), (2.1, 4.1),
                (4.1, 2.0), (7.1, 2.0), (9.1, 3.7), (9.8, 6.5), (9.4, 8.6), (8.1, 9.9), (11.0, 13.5), (14.1, 15.9), (15.4, 14.6),
                (17.5, 14.2), (20.3, 14.9), (22.0, 16.9),
            ];
            let turn = if matches!(icon, Icon::HangUp) { 135f32.to_radians() } else { 0.0 };
            let (sin, cos) = turn.sin_cos();
            let pts: Vec<(f32, f32)> = PHONE
                .iter()
                .map(|&(x, y)| {
                    let (dx, dy) = (x - 12.0, y - 12.0);
                    let k = if turn == 0.0 { 1.0 } else { 0.86 };
                    (12.0 + k * (dx * cos - dy * sin), 12.0 + k * (dx * sin + dy * cos) + if turn == 0.0 { 0.0 } else { 1.5 })
                })
                .collect();
            line(&pts);
        }
        Icon::MicOff => {
            line(&[(15.0, 9.3), (15.0, 5.0), (14.1, 2.9), (12.0, 2.0), (9.9, 2.9), (9.0, 5.0), (9.0, 9.0)]);
            line(&[(9.0, 9.0), (9.0, 12.0), (9.9, 14.1), (12.0, 15.0), (13.9, 14.3)]);
            line(&[(19.0, 10.0), (19.0, 12.0), (18.3, 14.7)]);
            line(&[(5.0, 10.0), (5.0, 12.0), (7.0, 16.9), (12.0, 19.0), (16.2, 17.6)]);
            line(&[(12.0, 19.0), (12.0, 22.0)]);
            line(&[(2.0, 2.0), (22.0, 22.0)]);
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
        Icon::BellOff => {
            arc(12.0, 8.0, 6.0, 180.0, 360.0);
            line(&[(6.0, 8.0), (6.0, 13.0), (3.0, 17.0), (21.0, 17.0), (18.0, 13.0), (18.0, 8.0)]);
            arc(12.0, 19.5, 2.0, 0.0, 180.0);
            line(&[(2.0, 2.0), (22.0, 22.0)]);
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
        Icon::Folder => {
            line(&[(2.0, 7.0), (2.0, 5.0), (3.2, 3.2), (9.5, 3.0), (10.7, 3.6), (13.0, 7.0)]);
            p.rect_stroke(Rect::from_min_max(at(2.0, 7.0), at(22.0, 21.0)), 3.0 * s, st, egui::StrokeKind::Middle);
        }
        Icon::Clock => {
            circle(12.0, 12.0, 10.0);
            line(&[(12.0, 6.0), (12.0, 12.0), (16.0, 14.0)]);
        }
        Icon::Bold => {
            line(&[(6.0, 12.0), (15.0, 12.0)]);
            arc(15.0, 16.0, 4.0, 270.0, 450.0);
            line(&[(15.0, 20.0), (7.0, 20.0), (6.0, 19.0), (6.0, 5.0), (7.0, 4.0), (14.0, 4.0)]);
            arc(14.0, 8.0, 4.0, 270.0, 450.0);
        }
        Icon::Italic => {
            line(&[(19.0, 4.0), (10.0, 4.0)]);
            line(&[(14.0, 20.0), (5.0, 20.0)]);
            line(&[(15.0, 4.0), (9.0, 20.0)]);
        }
        Icon::Underline => {
            line(&[(6.0, 4.0), (6.0, 10.0)]);
            arc(12.0, 10.0, 6.0, 180.0, 0.0);
            line(&[(18.0, 10.0), (18.0, 4.0)]);
            line(&[(4.0, 20.0), (20.0, 20.0)]);
        }
        Icon::Strikethrough => {
            line(&[(16.0, 4.0), (9.0, 4.0)]);
            arc(9.0, 7.0, 3.0, 270.0, 160.5);
            arc(14.0, 16.0, 4.0, 270.0, 450.0);
            line(&[(14.0, 20.0), (6.0, 20.0)]);
            line(&[(4.0, 12.0), (20.0, 12.0)]);
        }
        Icon::TextQuote => {
            line(&[(17.0, 6.0), (3.0, 6.0)]);
            line(&[(21.0, 12.0), (8.0, 12.0)]);
            line(&[(21.0, 18.0), (8.0, 18.0)]);
            line(&[(3.0, 12.0), (3.0, 18.0)]);
        }
        Icon::Code => {
            line(&[(16.0, 18.0), (22.0, 12.0), (16.0, 6.0)]);
            line(&[(8.0, 6.0), (2.0, 12.0), (8.0, 18.0)]);
        }
        Icon::SquareCode => {
            p.rect_stroke(Rect::from_min_max(at(3.0, 3.0), at(21.0, 21.0)), 2.0 * s, st, egui::StrokeKind::Middle);
            line(&[(10.0, 9.0), (7.0, 12.0), (10.0, 15.0)]);
            line(&[(14.0, 9.0), (17.0, 12.0), (14.0, 15.0)]);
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
        Icon::Globe => {
            circle(12.0, 12.0, 10.0);
            line(&[(2.0, 12.0), (22.0, 12.0)]);
            // the meridian: a lens 8 wide (lucide's 14.5-radius arcs)
            let lens: Vec<(f32, f32)> = (0..=16).map(|i| {
                let t = (i as f32 / 16.0) * std::f32::consts::PI;
                (12.0 + 4.0 * t.sin(), 2.0 + 20.0 * (1.0 - t.cos()) / 2.0)
            }).collect();
            line(&lens);
            let back: Vec<(f32, f32)> = lens.iter().map(|&(x, y)| (24.0 - x, y)).collect();
            line(&back);
        }
        Icon::File => {
            line(&[(14.0, 2.0), (6.0, 2.0), (4.0, 4.0), (4.0, 20.0), (6.0, 22.0), (18.0, 22.0), (20.0, 20.0), (20.0, 8.0), (14.0, 2.0)]);
            line(&[(14.0, 2.0), (14.0, 8.0), (20.0, 8.0)]);
        }
        Icon::FileText => {
            line(&[(14.0, 2.0), (8.8, 2.0), (6.0, 2.4), (4.4, 4.0), (4.0, 6.8), (4.0, 17.2), (4.4, 20.0), (6.0, 21.6), (8.8, 22.0), (15.2, 22.0), (18.0, 21.6), (19.6, 20.0), (20.0, 17.2), (20.0, 8.0), (14.0, 2.0)]);
            line(&[(14.0, 2.3), (14.0, 6.4), (14.1, 7.5), (14.6, 7.9), (15.6, 8.0), (19.7, 8.0)]);
            line(&[(16.0, 13.0), (8.0, 13.0)]);
            line(&[(16.0, 17.0), (8.0, 17.0)]);
            line(&[(10.0, 9.0), (8.0, 9.0)]);
        }
        Icon::LayoutRight => {
            p.rect_stroke(Rect::from_min_max(at(3.0, 3.0), at(21.0, 21.0)), 4.5 * s, st, egui::StrokeKind::Middle);
            line(&[(15.0, 3.0), (15.0, 21.0)]);
        }
        Icon::Play => {
            // Untitled UI play: a rounded triangle, filled
            p.add(Shape::convex_polygon(vec![at(7.0, 4.5), at(19.5, 12.0), at(7.0, 19.5)], color, Stroke::new(1.5 * s, color)));
        }
        Icon::Pause => {
            p.rect_filled(Rect::from_min_max(at(6.0, 4.0), at(10.0, 20.0)), 1.0 * s, color);
            p.rect_filled(Rect::from_min_max(at(14.0, 4.0), at(18.0, 20.0)), 1.0 * s, color);
        }
        Icon::Inbox => {
            line(&[(9.0, 4.0), (15.0, 4.0), (17.4, 4.5), (18.6, 6.6), (21.6, 12.2), (22.0, 13.4), (22.0, 16.5), (21.4, 18.8), (19.6, 19.7), (17.0, 20.0), (7.0, 20.0), (4.4, 19.7), (2.6, 18.8), (2.0, 16.5), (2.0, 13.4), (2.4, 12.2), (5.4, 6.6), (6.6, 4.5), (9.0, 4.0)]);
            line(&[(2.5, 12.0), (5.9, 12.0), (7.2, 12.6), (8.3, 13.7), (9.1, 14.0), (14.9, 14.0), (15.7, 13.7), (16.8, 12.6), (18.1, 12.0), (21.5, 12.0)]);
        }
        Icon::Zap => {
            line(&[(4.0, 14.0), (13.5, 3.0), (11.0, 10.0), (20.0, 10.0), (10.5, 21.0), (13.0, 14.0), (4.0, 14.0)]);
        }
        Icon::Link => {
            line(&[(12.71, 18.36), (11.29, 19.78), (9.0, 21.0), (6.0, 21.0), (4.2, 19.8), (3.0, 18.0), (3.0, 15.0), (4.22, 12.71), (5.64, 11.29)]);
            line(&[(18.36, 12.71), (19.78, 11.29), (21.0, 9.0), (21.0, 6.0), (19.8, 4.2), (18.0, 3.0), (15.0, 3.0), (12.71, 4.22), (11.29, 5.64)]);
            line(&[(8.5, 15.5), (15.5, 8.5)]);
        }
        Icon::Star | Icon::StarFilled => {
            // untitled-ui star-01: five points (outer) and the five corners between them (inner)
            let outer = [(12.0, 2.6), (21.4, 9.6), (17.9, 20.4), (6.1, 20.4), (2.6, 9.6)];
            let inner = [(14.9, 8.1), (17.1, 14.2), (12.0, 17.4), (6.9, 14.2), (9.1, 8.1)];
            if matches!(icon, Icon::StarFilled) {
                // not convex as a whole: the inner pentagon, then a triangle per point
                p.add(Shape::convex_polygon(inner.iter().map(|&(x, y)| at(x, y)).collect(), color, Stroke::NONE));
                for i in 0..5 {
                    let tri = [inner[(i + 4) % 5], outer[i], inner[i]];
                    p.add(Shape::convex_polygon(tri.iter().map(|&(x, y)| at(x, y)).collect(), color, Stroke::NONE));
                }
            }
            p.add(Shape::closed_line((0..5).flat_map(|i| [outer[i], inner[i]]).map(|(x, y)| at(x, y)).collect(), st));
        }
        Icon::Archive => {
            p.rect_stroke(Rect::from_min_max(at(3.0, 3.0), at(21.0, 8.0)), 1.0 * s, st, egui::StrokeKind::Middle);
            line(&[(4.0, 8.0), (4.0, 19.0), (5.0, 21.0), (19.0, 21.0), (20.0, 19.0), (20.0, 8.0)]);
            line(&[(10.0, 12.0), (14.0, 12.0)]);
        }
        Icon::LogOut => {
            line(&[(16.0, 17.0), (21.0, 12.0), (16.0, 7.0)]);
            line(&[(21.0, 12.0), (9.0, 12.0)]);
            line(&[(9.0, 3.0), (5.0, 3.0), (3.6, 3.6), (3.0, 5.0), (3.0, 19.0), (3.6, 20.4), (5.0, 21.0), (9.0, 21.0)]);
        }
        Icon::SwitchVertical => {
            line(&[(7.0, 4.0), (7.0, 20.0)]);
            line(&[(3.0, 8.0), (7.0, 4.0), (11.0, 8.0)]);
            line(&[(17.0, 20.0), (17.0, 4.0)]);
            line(&[(13.0, 16.0), (17.0, 20.0), (21.0, 16.0)]);
        }
        Icon::Camera => {
            line(&[(2.0, 8.4), (2.6, 7.0), (4.0, 6.4), (6.4, 6.4), (8.0, 5.0), (9.0, 3.0), (15.0, 3.0), (16.0, 5.0), (17.6, 6.4), (20.0, 6.4), (21.4, 7.0), (22.0, 8.4), (22.0, 19.0), (21.4, 20.4), (20.0, 21.0), (4.0, 21.0), (2.6, 20.4), (2.0, 19.0), (2.0, 8.4)]);
            circle(12.0, 13.5, 4.5);
        }
        Icon::Target => {
            line(&[(16.0, 8.0), (16.0, 5.0), (19.0, 2.0), (20.0, 4.0), (22.0, 5.0), (19.0, 8.0), (16.0, 8.0), (12.0, 12.0)]);
            arc(12.0, 12.0, 10.0, 0.0, 270.0);
            arc(12.0, 12.0, 5.0, 0.0, 270.0);
        }
        Icon::BookOpen => {
            line(&[(12.00, 9.40), (11.56, 5.18), (9.82, 3.44), (5.60, 3.00), (5.20, 3.00), (3.09, 3.22), (2.22, 4.09), (2.00, 6.20), (2.00, 14.80), (2.22, 16.91), (3.09, 17.78), (5.20, 18.00), (6.57, 18.00), (9.02, 18.17), (10.40, 18.91), (11.20, 19.81), (12.00, 21.00)]);
            line(&[(12.00, 9.40), (12.44, 5.18), (14.18, 3.44), (18.40, 3.00), (18.80, 3.00), (20.91, 3.22), (21.78, 4.09), (22.00, 6.20), (22.00, 14.80), (21.78, 16.91), (20.91, 17.78), (18.80, 18.00), (17.43, 18.00), (14.98, 18.17), (13.60, 18.91), (12.80, 19.81), (12.00, 21.00)]);
            line(&[(12.0, 9.4), (12.0, 21.0)]);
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
