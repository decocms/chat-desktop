//! The app's icons: the official Untitled UI SVGs the web draws (`assets/icons/<name>.svg`, copied from decocms/chat
//! `web/lib/studio/icons.ts`, i.e. @untitledui/icons 0.0.23; see assets/icons/README.md), built into the binary.
//! Each is rasterized with resvg once per (icon, size in pixels) — the size in points × the painter's pixels per
//! point, so it stays crisp at any zoom and on HiDPI — in white, kept as an egui texture and tinted with the
//! caller's colour when painted (the SVGs' `currentColor`). A filled icon sets the `<svg>`'s `fill` to the colour,
//! as the web's `<Icon fill="currentColor">`. Untitled UI has no read receipt's double tick, quote or pause: those
//! three are still drawn with the painter.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use egui::{Color32, ColorImage, Context, Id, Painter, Pos2, Rect, Shape, Stroke, TextureHandle, TextureOptions, pos2, vec2};
use resvg::{tiny_skia, usvg};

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
    /// The composer's formatting bar: untitled-ui bold-01, italic-01, underline-01, strikethrough-01, code-01,
    /// code-square-01; TextQuote is drawn (Untitled UI has no quote icon).
    Bold,
    Italic,
    Underline,
    Strikethrough,
    TextQuote,
    Code,
    SquareCode,
    /// untitled-ui feather, shopping-cart-01, trophy-01, plane, lightbulb-02 and heart: the emoji picker's categories
    /// (web emojiCatalog.ts EMOJI_CATEGORIES).
    Feather,
    ShoppingCart,
    Trophy,
    Plane,
    Lightbulb,
    Heart,
    Search,
    /// untitled-ui zap: the sidebar's Webhooks (web RoomMenu / ThreadMenu).
    Zap,
    UserPlus,
    /// untitled-ui user-01: the conversation search's people filter (web RoomSearchField).
    User,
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
    /// untitled-ui alert-circle: an unsent message, an error.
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
    /// untitled-ui bell-off-01: a room whose notifications are quiet (mute.rs).
    BellOff,
    /// The web's chevron-selector-vertical (a picker's ⌃⌄).
    ChevronsUpDown,
    /// The Tema control: automatic (contrast), light (sun), dark (moon).
    Contrast,
    Sun,
    /// untitled-ui sunset: the briefing's date line in the afternoon (the sun before noon, the moon at night).
    Sunset,
    Moon,
    /// untitled-ui volume-max (the call badge's speaker).
    Volume,
    /// untitled-ui phone, phone-hang-up and microphone-off-01: a room's call (CallControls, CallSidebarRow,
    /// CallPanel). PR #57's call lines add a `Phone` of their own: fold the two together when both are in.
    CallPhone,
    HangUp,
    MicOff,
    /// The web's app-laptop and untitled-ui cloud-01 (the agent picker's Computador / Nuvem).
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
    /// untitled-ui layout-left (the web's room sidebar toggle): the top bar's ◧ that closes and opens the sidebar.
    LayoutLeft,
    /// untitled-ui align-left (the web's rail names button): the rail's names, not to be read as the sidebar's ◧.
    AlignLeft,
    /// untitled-ui list: "Revisar", your answers to several questions of your Claude (askbar.rs).
    List,
    Play,
    Pause,
    /// untitled-ui alert-triangle, rocket-01 and phone: a notice row's issue and deploy, a call line.
    AlertTriangle,
    Rocket,
    Phone,
    Upload,
    /// untitled-ui share-06 (the web's "Encaminhar").
    Forward,
    /// untitled-ui folder-plus and settings-01 (Nova pasta, Configurações da pasta…).
    FolderPlus,
    Settings,
    /// untitled-ui home-02, stars-01 and phone-01 (the settings' menu: Início, Agents, Este aparelho).
    Home,
    Stars,
    Device,
    /// untitled-ui corner-down-right and chevron-up: the Inbox summary's "respondendo" receipt and its "Mostrar menos"
    /// (brief.rs).
    CornerDownRight,
    ChevronUp,
}

/// Where an icon's pixels come from.
#[derive(Clone, Copy)]
enum Source {
    /// A vendored SVG (its Untitled UI name, its markup), stroked in the colour.
    Svg(&'static str, &'static str),
    /// The same, its `fill` the colour too (the web's `fill="currentColor"`).
    Filled(&'static str, &'static str),
    /// Not in Untitled UI: drawn with the painter (`drawn`).
    Drawn(&'static str, Drawn),
}

/// The icons Untitled UI doesn't have.
#[derive(Clone, Copy)]
enum Drawn {
    CheckCheck,
    TextQuote,
    Pause,
}

/// `assets/icons/<name>.svg`, built in.
macro_rules! svg {
    ($name:literal) => {
        Source::Svg($name, include_str!(concat!("../assets/icons/", $name, ".svg")))
    };
}

macro_rules! filled {
    ($name:literal) => {
        Source::Filled($name, include_str!(concat!("../assets/icons/", $name, ".svg")))
    };
}

impl Icon {
    fn source(self) -> Source {
        match self {
            Icon::Bold => svg!("bold-01"),
            Icon::Italic => svg!("italic-01"),
            Icon::Underline => svg!("underline-01"),
            Icon::Strikethrough => svg!("strikethrough-01"),
            Icon::TextQuote => Source::Drawn("text-quote", Drawn::TextQuote),
            Icon::Code => svg!("code-01"),
            Icon::SquareCode => svg!("code-square-01"),
            Icon::Feather => svg!("feather"),
            Icon::ShoppingCart => svg!("shopping-cart-01"),
            Icon::Trophy => svg!("trophy-01"),
            Icon::Plane => svg!("plane"),
            Icon::Lightbulb => svg!("lightbulb-02"),
            Icon::Heart => svg!("heart"),
            Icon::Search => svg!("search-md"),
            Icon::Zap => svg!("zap"),
            Icon::UserPlus => svg!("user-plus-01"),
            Icon::User => svg!("user-01"),
            Icon::Users => svg!("users-01"),
            Icon::Doc => svg!("file-02"),
            Icon::MoreV => svg!("dots-vertical"),
            Icon::Plus => svg!("plus"),
            Icon::Minus => svg!("minus"),
            Icon::Smile => svg!("face-smile"),
            Icon::Mic => svg!("microphone-01"),
            Icon::ArrowUp => svg!("arrow-up"),
            Icon::ArrowDown => svg!("arrow-down"),
            Icon::ArrowLeft => svg!("arrow-left"),
            Icon::ArrowRight => svg!("arrow-right"),
            Icon::CircleCheck => svg!("check-circle"),
            Icon::CircleAlert => svg!("alert-circle"),
            Icon::Circle => svg!("circle"),
            Icon::ChevronDown => svg!("chevron-down"),
            Icon::ChevronLeft => svg!("chevron-left"),
            Icon::ChevronRight => svg!("chevron-right"),
            Icon::Check => svg!("check"),
            Icon::CheckCheck => Source::Drawn("check-check", Drawn::CheckCheck),
            Icon::ReplyBack => svg!("reverse-left"),
            Icon::Copy => svg!("copy-01"),
            Icon::Branch => svg!("git-branch-01"),
            Icon::Folder => svg!("folder"),
            Icon::Inbox => svg!("inbox-01"),
            Icon::Grid => svg!("grid-01"),
            Icon::Pin => svg!("pin-02"),
            Icon::Trash => svg!("trash-01"),
            Icon::X => svg!("x"),
            Icon::Pencil => svg!("pencil-01"),
            Icon::Expand => svg!("expand-01"),
            Icon::Shrink => svg!("minimize-01"),
            Icon::MoreH => svg!("dots-horizontal"),
            Icon::Flag => svg!("flag-01"),
            Icon::Bell => svg!("bell-01"),
            Icon::BellOff => svg!("bell-off-01"),
            Icon::ChevronsUpDown => svg!("chevron-selector-vertical"),
            Icon::Contrast => svg!("contrast-01"),
            Icon::Sun => svg!("sun"),
            Icon::Sunset => svg!("sunset"),
            Icon::Moon => svg!("moon-01"),
            Icon::Volume => svg!("volume-max"),
            Icon::CallPhone => svg!("phone"),
            Icon::HangUp => svg!("phone-hang-up"),
            Icon::MicOff => svg!("microphone-off-01"),
            Icon::Laptop => svg!("app-laptop"),
            Icon::Cloud => svg!("cloud-01"),
            Icon::LinkExternal => svg!("link-external-01"),
            Icon::Refresh => svg!("refresh-cw-01"),
            Icon::MessageCircle => svg!("message-circle-01"),
            Icon::Paperclip => svg!("paperclip"),
            Icon::AtSign => svg!("at-sign"),
            Icon::Download => svg!("download-01"),
            Icon::Hash => svg!("hash-02"),
            Icon::Lock => svg!("lock-01"),
            Icon::Poll => svg!("bar-chart-square-02"),
            Icon::Link => svg!("link-01"),
            Icon::Star => svg!("star-01"),
            Icon::StarFilled => filled!("star-01"),
            Icon::Archive => svg!("archive"),
            Icon::LogOut => svg!("log-out-01"),
            Icon::SwitchVertical => svg!("switch-vertical-01"),
            Icon::Camera => svg!("camera-01"),
            Icon::Target => svg!("target-04"),
            Icon::BookOpen => svg!("book-open-01"),
            Icon::Clock => svg!("clock"),
            Icon::Eye => svg!("eye"),
            Icon::Globe => svg!("globe-02"),
            Icon::File => svg!("file-02"),
            Icon::FileText => svg!("file-06"),
            Icon::LayoutRight => svg!("layout-right"),
            Icon::LayoutLeft => svg!("layout-left"),
            Icon::AlignLeft => svg!("align-left"),
            Icon::List => svg!("list"),
            Icon::Play => filled!("play"),
            Icon::Pause => Source::Drawn("pause", Drawn::Pause),
            Icon::AlertTriangle => svg!("alert-triangle"),
            Icon::Upload => svg!("upload-01"),
            Icon::Rocket => svg!("rocket-01"),
            Icon::Phone => svg!("phone"),
            Icon::Forward => svg!("share-06"),
            Icon::FolderPlus => svg!("folder-plus"),
            Icon::Settings => svg!("settings-01"),
            Icon::Home => svg!("home-02"),
            Icon::Stars => svg!("stars-01"),
            Icon::Device => svg!("phone-01"),
            Icon::CornerDownRight => svg!("corner-down-right"),
            Icon::ChevronUp => svg!("chevron-up"),
        }
    }

    /// The icon's Untitled UI name (the web's `<Icon icon="…">`); `app-` names are the web's own (icons.ts appIcons).
    pub fn name(self) -> &'static str {
        match self.source() {
            Source::Svg(name, _) | Source::Filled(name, _) | Source::Drawn(name, _) => name,
        }
    }
}

/// Draws `icon` centred in `rect` at `size` points.
pub fn paint(p: &Painter, rect: Rect, icon: Icon, size: f32, color: Color32) {
    match icon.source() {
        Source::Svg(_, svg) => image(p, rect, icon, svg, false, size, color),
        Source::Filled(_, svg) => image(p, rect, icon, svg, true, size, color),
        Source::Drawn(_, d) => drawn(p, rect, d, size, color),
    }
}

/// The rasterized icons of one egui context, by (icon, side in pixels).
type Cache = Arc<Mutex<HashMap<(Icon, u32), TextureHandle>>>;

fn image(p: &Painter, rect: Rect, icon: Icon, svg: &str, fill: bool, size: f32, color: Color32) {
    let ppp = p.pixels_per_point();
    let px = (size * ppp).round().max(1.0) as u32;
    let side = px as f32 / ppp;
    // on whole pixels, so the texture's pixels are the screen's
    let snap = |v: f32| (v * ppp).round() / ppp;
    let min = pos2(snap(rect.center().x - side / 2.0), snap(rect.center().y - side / 2.0));
    let tex = texture(p.ctx(), icon, svg, fill, px);
    p.image(tex.id(), Rect::from_min_size(min, vec2(side, side)), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), color);
}

fn texture(ctx: &Context, icon: Icon, svg: &str, fill: bool, px: u32) -> TextureHandle {
    let cache = ctx.data_mut(|d| d.get_temp_mut_or_default::<Cache>(Id::new("icons::cache")).clone());
    let mut map = cache.lock().unwrap_or_else(|e| e.into_inner());
    map.entry((icon, px))
        .or_insert_with(|| ctx.load_texture(format!("icon-{}-{px}", icon.name()), raster(svg, fill, px), TextureOptions::LINEAR))
        .clone()
}

/// The SVG in white (premultiplied alpha) on a `px` square: the painter's tint gives it its colour.
fn raster(svg: &str, fill: bool, px: u32) -> ColorImage {
    let mut text = svg.replace("currentColor", "#ffffff");
    if fill {
        text = text.replacen(r#"fill="none""#, r##"fill="#ffffff""##, 1);
    }
    let mut pixmap = tiny_skia::Pixmap::new(px, px).expect("an icon is at least 1 px");
    // A vendored file that doesn't parse leaves the square empty; the test `every_icon_has_ink` catches it.
    if let Ok(tree) = usvg::Tree::from_str(&text, &usvg::Options::default(), &usvg::Resolvers::default()) {
        let k = px as f32 / tree.size().width();
        resvg::render(&tree, tiny_skia::Transform::from_scale(k, k), &mut pixmap.as_mut());
    }
    ColorImage::from_rgba_premultiplied([px as usize, px as usize], pixmap.data())
}

/// The icons Untitled UI doesn't have, from their 24-unit paths. Stroke 2 units, as the SVGs'.
fn drawn(p: &Painter, rect: Rect, icon: Drawn, size: f32, color: Color32) {
    let c = rect.center();
    let s = size / 24.0;
    let at = |x: f32, y: f32| c + vec2((x - 12.0) * s, (y - 12.0) * s);
    let st = Stroke::new((2.0 * s).max(1.1), color);
    let line = |pts: &[(f32, f32)]| p.add(Shape::line(pts.iter().map(|&(x, y)| at(x, y)).collect::<Vec<Pos2>>(), st));
    match icon {
        Drawn::CheckCheck => {
            // A read receipt as WhatsApp draws it: the front tick whole; the back one 4.5 to its right, its short leg
            // a stub just past the front's long stroke
            line(&[(1.5, 12.5), (6.5, 17.5), (17.0, 6.0)]);
            line(&[(9.75, 16.25), (11.0, 17.5), (21.5, 6.0)]);
        }
        Drawn::TextQuote => {
            // Lucide text-quote
            line(&[(17.0, 6.0), (3.0, 6.0)]);
            line(&[(21.0, 12.0), (8.0, 12.0)]);
            line(&[(21.0, 18.0), (8.0, 18.0)]);
            line(&[(3.0, 12.0), (3.0, 18.0)]);
        }
        Drawn::Pause => {
            // two bars, filled as the play beside it
            p.rect_filled(Rect::from_min_max(at(6.0, 4.0), at(10.0, 20.0)), 1.0 * s, color);
            p.rect_filled(Rect::from_min_max(at(14.0, 4.0), at(18.0, 20.0)), 1.0 * s, color);
        }
    }
}

/// Allocates a `size` square in the layout and draws the icon in it.
pub fn icon(ui: &mut egui::Ui, icon: Icon, size: f32, color: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover());
    paint(ui.painter(), rect, icon, size, color);
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha(img: &ColorImage, x: usize, y: usize) -> u8 {
        img.pixels[y * img.size[0] + x].a()
    }

    #[test]
    fn every_icon_has_ink() {
        for &icon in Icon::ALL {
            let svg = match icon.source() {
                Source::Svg(_, svg) | Source::Filled(_, svg) => svg,
                Source::Drawn(..) => continue,
            };
            assert!(usvg::Tree::from_str(svg, &usvg::Options::default(), &usvg::Resolvers::default()).is_ok(), "{icon:?}: {} does not parse", icon.name());
            let img = raster(svg, false, 16);
            assert!(img.pixels.iter().any(|p| p.a() > 0), "{icon:?}: {} draws nothing", icon.name());
        }
    }

    #[test]
    fn the_vendored_svgs_are_the_web_markup() {
        // Icon.svelte's <svg> attributes, so a file pasted from elsewhere (with its own fill or width) is caught.
        for &icon in Icon::ALL {
            if let Source::Svg(_, svg) | Source::Filled(_, svg) = icon.source() {
                assert!(
                    svg.starts_with(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d=""#),
                    "{icon:?}"
                );
            }
        }
    }

    #[test]
    fn every_vendored_file_is_used() {
        let used: Vec<&str> = Icon::ALL.iter().map(|i| i.name()).collect();
        for f in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/icons")).unwrap() {
            let name = f.unwrap().file_name().into_string().unwrap();
            if let Some(stem) = name.strip_suffix(".svg") {
                assert!(used.contains(&stem), "assets/icons/{name} is not used by any Icon");
            }
        }
    }

    #[test]
    fn the_star_is_round_and_fills_as_the_web() {
        let Source::Svg(_, star) = Icon::Star.source() else { panic!("star-01 is an SVG") };
        let (outline, solid) = (raster(star, false, 48), raster(star, true, 48));
        // the middle is empty in the outline, painted in the favourite
        assert_eq!(alpha(&outline, 24, 26), 0);
        assert!(alpha(&solid, 24, 26) > 200);
        // star-01's top point is round: at 48 px its first row of ink (y 3) is a cap 4 px wide, then it fills in
        assert_eq!((0..48).filter(|&x| alpha(&outline, x, 2) > 0).count(), 0);
        assert_eq!((0..48).filter(|&x| alpha(&outline, x, 3) > 0).count(), 4);
    }

    #[test]
    fn textures_are_made_once_per_icon_and_pixel_size() {
        let ctx = Context::default();
        let frame = |ppp: f32| {
            let mut input = egui::RawInput::default();
            input.viewports.entry(input.viewport_id).or_default().native_pixels_per_point = Some(ppp);
            let mut out = ctx.run_ui(input, |ui| {
                let r = Rect::from_min_size(pos2(10.0, 10.0), vec2(16.0, 16.0));
                for _ in 0..3 {
                    paint(ui.painter(), r, Icon::Link, 16.0, Color32::RED);
                    paint(ui.painter(), r, Icon::Star, 16.0, Color32::RED);
                    paint(ui.painter(), r, Icon::StarFilled, 16.0, Color32::RED);
                    paint(ui.painter(), r, Icon::CheckCheck, 16.0, Color32::RED);
                }
            });
            out.textures_delta.clear();
        };
        let count = || ctx.data_mut(|d| d.get_temp_mut_or_default::<Cache>(Id::new("icons::cache")).lock().unwrap().len());
        frame(1.0);
        assert_eq!(count(), 3);
        frame(1.0);
        assert_eq!(count(), 3, "a second frame rasterizes nothing");
        frame(2.0);
        assert_eq!(count(), 6, "HiDPI gets its own 32 px textures");
    }
}
