//! The window, drawn as the egui app draws it (which follows the web): the rail of rooms, then one rounded surface
//! with the room's sidebar (271), the open thread (top bar 52, messages, composer) and the doc pane (380).
//! Every list is virtualized: the rail and the sidebar on GPUI's `list`, the messages on the kit's MessageScroller.

use crate::api::{Epic, Room, RoomRef};
use crate::i18n::tr;
use crate::images::Images;
use crate::live::{self, Live};
use crate::person::{self, Person};
use crate::rows::{self, Row};
use crate::theme::{self, Palette};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui_kit::component::text::TextView;
use gpui_kit::component::{Icon, Sizable as _, Theme, ThemeMode};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::json;
use std::rc::Rc;

enum Ev {
    Live(live::Out),
    Image(String, Vec<u8>),
    Login(Result<(), String>),
}

#[derive(Clone, Copy, PartialEq)]
enum ThemeChoice {
    Auto,
    Light,
    Dark,
}

/// A sidebar row, ready to draw.
struct ThreadRow {
    id: String,
    title: SharedString,
    owner: String,
    status: String,
    /// done / all tasks; None without tasks (a 36 px row, else 40).
    tasks: Option<f32>,
    unread: bool,
    selected: bool,
}

struct RailRow {
    id: String,
    title: String,
    icon: Option<u64>,
    unread: Option<String>,
    selected: bool,
}

pub struct Chat {
    p: Palette,
    theme: ThemeChoice,
    origin: String,
    tx: async_channel::Sender<Ev>,
    live: Option<Live>,
    logging_in: bool,
    notice: Option<SharedString>,
    me: String,
    my_name: String,
    online: bool,
    rooms: Vec<RoomRef>,
    room_id: Option<String>,
    room: Option<Room>,
    /// "main" or an epic id.
    thread: String,
    /// The sidebar's Mine / Open / Done.
    filter: &'static str,
    rows: Rc<Vec<Row>>,
    /// The (room, thread) the rows belong to: a different one resets the scroll.
    rows_of: (String, String),
    scroller: Entity<MessageScrollerState>,
    rail_list: ListState,
    thread_list: ListState,
    input: Entity<TextareaState>,
    doc_open: bool,
    images: Rc<Images>,
    /// `DECO_FPS=1`: redraws every frame and prints the frames drawn each second (what the display link gives).
    fps: Option<(std::time::Instant, u32)>,
    _subs: Vec<Subscription>,
}

fn origin() -> String {
    std::env::var("DECO_ORIGIN").unwrap_or_else(|_| "https://chat.decocms.com".into()).trim_end_matches('/').to_string()
}

fn client_id() -> String {
    use std::io::Read;
    let mut b = [0u8; 8];
    let _ = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b));
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn hex(v: u32) -> Hsla {
    gpui_kit::rgb(v).into()
}

/// A thread's status mark and colour (web EpicTree, the egui sidebar).
fn status_mark(status: &str, p: &Palette) -> (IconName, Hsla) {
    match status {
        "doing" => (IconName::Circle, hex(0xf2a600)),
        "review" => (IconName::Circle, hex(0x6a4ce2)),
        "done" | "dismissed" => (IconName::CircleCheck, p.success),
        _ => (IconName::Circle, p.muted_fg),
    }
}

fn icon(name: IconName, size: f32, color: Hsla) -> Icon {
    Icon::new(name).with_size(px(size)).text_color(color)
}

/// A room's tile: its icon once here, else a tinted initial.
// ponytail: the web's marble (boring.ts) for rooms with no icon; the egui app has it in avatar.rs.
fn room_tile(images: &Images, id: &str, title: &str, icon: Option<u64>, size: f32, radius: f32) -> AnyElement {
    match icon.and_then(|v| images.get(&format!("/api/books/{id}/icon?v={v}"))) {
        Some(image) => img(image).size(px(size)).rounded(px(radius)).flex_shrink_0().into_any_element(),
        None => div()
            .size(px(size))
            .flex_shrink_0()
            .rounded(px(radius))
            .bg(theme::tint(id))
            .flex()
            .items_center()
            .justify_center()
            .text_color(white())
            .text_size(px(size * 0.44))
            .font_weight(FontWeight::SEMIBOLD)
            .child(SharedString::from(title.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_default()))
            .into_any_element(),
    }
}

/// The rail's cube (the web draws a lit 3D cube on a canvas, RailCube.svelte): three shaded faces of a hexagon.
fn cube() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |bounds, _, window, _| {
            let (c, r) = (bounds.center(), 14.0f32);
            let (dx, dy) = (px(r * 0.866), px(r * 0.5));
            let at = |x: Pixels, y: Pixels| point(c.x + x, c.y + y);
            let (top, bottom) = (at(px(0.), px(-r)), at(px(0.), px(r)));
            let (ur, lr, ll, ul) = (at(dx, -dy), at(dx, dy), at(-dx, dy), at(-dx, -dy));
            for (quad, angle, from, to) in [([top, ur, c, ul], 90., 0xa9c8ff, 0xb3a3ff), ([ul, c, bottom, ll], 180., 0xa6e3f0, 0x8fd94e), ([c, ur, lr, bottom], 180., 0xffe36b, 0xff9d45)] {
                let mut path = PathBuilder::fill();
                path.move_to(quad[0]);
                for pt in &quad[1..] {
                    path.line_to(*pt);
                }
                path.close();
                if let Ok(path) = path.build() {
                    window.paint_path(path, linear_gradient(angle, linear_color_stop(hex(from), 0.), linear_color_stop(hex(to), 1.)));
                }
            }
        },
    )
    .size(px(32.))
}

impl Chat {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let origin = origin();
        let (tx, rx) = async_channel::unbounded::<Ev>();
        cx.spawn(async move |this, cx| {
            while let Ok(ev) = rx.recv().await {
                if this.update(cx, |this, cx| this.on_event(ev, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();

        let images = {
            let tx = tx.clone();
            Rc::new(Images::new(origin.clone(), move |path, bytes| {
                let _ = tx.send_blocking(Ev::Image(path, bytes));
            }))
        };
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 10).submit_on_enter(true).placeholder(tr("Mensagem…")));
        let scroller = cx.new(|cx| MessageScrollerState::new(0, cx));
        let subs = vec![
            cx.subscribe_in(&input, window, |this: &mut Self, _, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { shift: false, .. } = ev {
                    this.send(window, cx);
                }
            }),
            cx.observe_window_appearance(window, |this, window, cx| {
                if this.theme == ThemeChoice::Auto {
                    this.apply_theme(window, cx);
                }
            }),
        ];

        let mut this = Self {
            p: theme::light(),
            theme: match std::env::var("DECO_THEME").as_deref() {
                Ok("light") => ThemeChoice::Light,
                Ok("dark") => ThemeChoice::Dark,
                _ => ThemeChoice::Auto,
            },
            origin,
            tx,
            live: None,
            logging_in: false,
            notice: None,
            me: String::new(),
            my_name: String::new(),
            online: false,
            rooms: vec![],
            room_id: std::env::var("DECO_ROOM").ok(),
            room: None,
            thread: std::env::var("DECO_EPIC").unwrap_or_else(|_| "main".into()),
            filter: "open",
            rows: Rc::new(vec![]),
            rows_of: Default::default(),
            scroller,
            rail_list: ListState::new(0, ListAlignment::Top, px(200.)),
            thread_list: ListState::new(0, ListAlignment::Top, px(200.)),
            input,
            doc_open: true,
            images,
            fps: std::env::var_os("DECO_FPS").map(|_| (std::time::Instant::now(), 0)),
            _subs: subs,
        };
        this.apply_theme(window, cx);
        if let Ok(out) = std::env::var("DECO_SCREENSHOT") {
            let wait: u64 = std::env::var("DECO_SHOT_WAIT_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(4000);
            cx.spawn(async move |_, cx| {
                cx.background_executor().timer(std::time::Duration::from_millis(wait)).await;
                if let Err(e) = crate::shot::save(&out) {
                    eprintln!("screenshot: {e}");
                }
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        }
        if let Ok(file) = std::env::var("DECO_FIXTURE") {
            // A read_room answer on disk: draws one room with no session and no network (layout work).
            match std::fs::read_to_string(&file).map_err(|e| e.to_string()).and_then(|s| serde_json::from_str::<Room>(&s).map_err(|e| e.to_string())) {
                Ok(room) => {
                    this.rooms = vec![RoomRef { room_id: room.room_id.clone(), title: room.title.clone(), ..Default::default() }];
                    this.room_id = Some(room.room_id.clone());
                    this.me = "fixture".into();
                    this.set_room(room, cx);
                }
                Err(e) => this.notice = Some(format!("{file}: {e}").into()),
            }
        } else if let Some(p) = Person::load(&this.origin) {
            this.start_live(p);
        }
        this
    }

    fn start_live(&mut self, person: Person) {
        let tx = self.tx.clone();
        let live = live::spawn(person, move |out| {
            let _ = tx.send_blocking(Ev::Live(out));
        });
        if let Some(id) = &self.room_id {
            live.open(id);
            if self.thread != "main" {
                live.thread(&self.thread);
            }
        }
        self.live = Some(live);
    }

    fn login(&mut self, cx: &mut Context<Self>) {
        if self.logging_in {
            return;
        }
        self.logging_in = true;
        self.notice = None;
        let (origin, tx) = (self.origin.clone(), self.tx.clone());
        // Blocks on the browser's redirect (up to 5 minutes): its own thread.
        std::thread::spawn(move || {
            let r = person::with(&origin, |_| Ok(())).map_err(|e| format!("{e:#}"));
            let _ = tx.send_blocking(Ev::Login(r));
        });
        cx.notify();
    }

    fn on_event(&mut self, ev: Ev, cx: &mut Context<Self>) {
        match ev {
            Ev::Login(r) => {
                self.logging_in = false;
                match r.ok().and_then(|_| Person::load(&self.origin)) {
                    Some(p) => self.start_live(p),
                    None => self.notice = Some(tr("Não deu pra entrar. Tente de novo.").into()),
                }
            }
            Ev::Image(path, bytes) => self.images.put(path, bytes),
            Ev::Live(out) => match out {
                live::Out::Me(e) => self.me = e,
                live::Out::Name(n) => self.my_name = n,
                live::Out::Online(on) => self.online = on,
                live::Out::Rooms(rooms) => {
                    self.rooms = rooms;
                    if self.room_id.is_none() {
                        if let Some(first) = self.rooms.first().map(|r| r.room_id.clone()) {
                            self.open_room(&first, cx);
                        }
                    }
                }
                live::Out::Room(room) => {
                    if self.room_id.as_deref() == Some(&room.room_id) {
                        self.notice = None;
                        self.set_room(room, cx);
                    }
                }
                live::Out::Error(e) => self.notice = Some(e.into()),
                live::Out::Done(_) | live::Out::Agents(_) => {}
            },
        }
        cx.notify();
    }

    fn set_room(&mut self, room: Room, cx: &mut Context<Self>) {
        self.room = Some(room);
        self.rebuild_rows(cx);
    }

    /// The open thread's rows from the room. New messages at the end keep the scroll (the list follows its tail when
    /// it is there); another thread, or older messages before the first, start at the end.
    fn rebuild_rows(&mut self, cx: &mut Context<Self>) {
        let Some(room) = &self.room else { return };
        let rows = rows::build(room, &self.thread, &self.p);
        let key = (room.room_id.clone(), self.thread.clone());
        // message ids only: the last row may be the "working" banner (id -1), which comes and goes
        let ids = |rows: &[Row]| rows.iter().map(|r| r.id).filter(|id| *id >= 0).collect::<Vec<_>>();
        let (old, new) = (ids(&self.rows), ids(&rows));
        let (old_total, total) = (self.rows.len(), rows.len());
        let grew = key == self.rows_of && !old.is_empty() && new.starts_with(&old);
        self.rows = Rc::new(rows);
        self.rows_of = key;
        self.scroller.update(cx, |s, cx| {
            if grew && s.item_count() == old_total {
                if (old_total, old.len()) != (total, new.len()) {
                    s.splice(old.len()..old_total, total - old.len(), cx);
                }
                // an edit, a reaction, an ack line or a photo changes a row's height; at the end, stay at the end
                let tail = s.is_following_tail();
                s.remeasure(cx);
                if tail {
                    s.scroll_to_end(cx);
                }
            } else {
                s.reset(total, cx);
                s.scroll_to_end(cx);
            }
        });
    }

    fn open_room(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.room_id.as_deref() == Some(id) && self.room.is_some() {
            return;
        }
        self.room_id = Some(id.to_string());
        self.room = None;
        self.thread = "main".into();
        self.rows = Rc::new(vec![]);
        self.rows_of = Default::default();
        self.scroller.update(cx, |s, cx| s.reset(0, cx));
        if let Some(l) = &self.live {
            l.open(id);
        }
        cx.notify();
    }

    fn open_thread(&mut self, thread: &str, cx: &mut Context<Self>) {
        if self.thread == thread {
            return;
        }
        self.thread = thread.to_string();
        if let Some(l) = &self.live {
            l.thread(thread);
        }
        self.rebuild_rows(cx);
        cx.notify();
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        let Some(live) = &self.live else {
            self.notice = Some(tr("Sem sessão: entre pra postar.").into());
            cx.notify();
            return;
        };
        live.send(json!({"t": "msg", "thread": self.thread, "text": text, "files": [], "client_id": client_id()}));
        self.input.update(cx, |s, cx| s.set_value("", window, cx));
        self.scroller.update(cx, |s, cx| s.scroll_to_end(cx));
    }

    fn apply_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dark = match self.theme {
            ThemeChoice::Light => false,
            ThemeChoice::Dark => true,
            ThemeChoice::Auto => matches!(window.appearance(), WindowAppearance::Dark | WindowAppearance::VibrantDark),
        };
        let p = if dark { theme::dark() } else { theme::light() };
        self.p = p;
        // The kit's own widgets (the input, Markdown, scrollbars) take the same tokens.
        Theme::change(if dark { ThemeMode::Dark } else { ThemeMode::Light }, None, cx);
        Theme::update(cx, |t| {
            t.font_family = "Inter".into();
            t.font_size = px(14.);
            let c = &mut t.colors;
            c.background = p.background;
            c.foreground = p.foreground;
            c.muted = p.muted;
            c.muted_foreground = p.muted_fg;
            c.accent = p.accent;
            c.accent_foreground = p.foreground;
            c.border = p.border;
            c.input = p.input;
            c.link = p.link;
            c.link_hover = p.link;
            c.link_active = p.link;
            c.primary = p.primary;
            c.primary_foreground = p.primary_fg;
            c.popover = p.card;
            c.popover_foreground = p.foreground;
            c.caret = p.foreground;
            c.ring = p.input;
        });
        self.rebuild_rows(cx); // name colours come from the palette
        cx.notify();
    }

    fn cycle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.theme = match self.theme {
            ThemeChoice::Auto => ThemeChoice::Light,
            ThemeChoice::Light => ThemeChoice::Dark,
            ThemeChoice::Dark => ThemeChoice::Auto,
        };
        self.apply_theme(window, cx);
    }

    fn epic(&self) -> Option<&Epic> {
        self.room.as_ref()?.epics.iter().find(|e| e.id == self.thread)
    }

    fn room_title(&self) -> String {
        self.room.as_ref().map(|r| r.title.clone()).or_else(|| self.rooms.iter().find(|r| Some(&r.room_id) == self.room_id.as_ref()).map(|r| r.title.clone())).unwrap_or_default()
    }

    // ---- drawing ----

    /// A 32 px ghost icon button (the web's IconButton size="icon"): muted glyph, hover fill.
    fn icon_button(&self, id: &'static str, name: IconName, size: f32, cx: &mut Context<Self>, on: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static) -> Stateful<Div> {
        let p = self.p;
        div()
            .id(id)
            .size(px(32.))
            .flex_shrink_0()
            .rounded(px(8.))
            .flex()
            .items_center()
            .justify_center()
            .text_color(p.muted_fg)
            .cursor_pointer()
            .hover(|s| s.bg(p.sidebar_accent).text_color(p.foreground))
            .child(Icon::new(name).with_size(px(size)))
            .on_click(cx.listener(move |this, _, window, cx| on(this, window, cx)))
    }

    fn rail(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = self.p;
        let rows: Rc<Vec<RailRow>> = Rc::new(
            self.rooms
                .iter()
                .map(|r| RailRow { id: r.room_id.clone(), title: r.title.clone(), icon: r.icon, unread: r.unread.clone(), selected: self.room_id.as_deref() == Some(&r.room_id) })
                .collect(),
        );
        if self.rail_list.item_count() != rows.len() {
            self.rail_list.reset(rows.len());
        }
        let (images, weak) = (self.images.clone(), cx.weak_entity());
        div()
            .w(px(68.))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .items_center()
            // the cube is Home; its centre sits 42 px down, the rule 62.5
            .child(div().h(px(62.)).w_full().pt(px(26.)).flex().justify_center().child(cube()))
            .child(div().w(px(24.)).h(px(1.)).flex_shrink_0().bg(p.border))
            .child(
                list(self.rail_list.clone(), move |ix, _, _| {
                    let Some(r) = rows.get(ix) else { return div().into_any_element() };
                    let (id, weak) = (r.id.clone(), weak.clone());
                    let dot = match r.unread.as_deref() {
                        _ if r.selected => None,
                        Some("human") => Some(p.foreground),
                        Some("agent") => Some(p.muted_fg),
                        _ => None,
                    };
                    // 36 px tiles 10 apart; the first one 11 under the rule
                    let top = if ix == 0 { 11. } else { 5. };
                    div()
                        .id(("room", ix))
                        .group("rail-row")
                        .relative()
                        .w(px(68.))
                        .h(px(top + 41.))
                        .pt(px(top))
                        .flex()
                        .justify_center()
                        .cursor_pointer()
                        .child(room_tile(&images, &r.id, &r.title, r.icon, 36., 11.))
                        .when(r.selected, |d| d.child(div().absolute().left_0().top(px(top + 6.)).w(px(3.)).h(px(24.)).rounded_r(px(2.)).bg(p.foreground)))
                        .when(!r.selected, |d| d.child(div().absolute().left_0().top(px(top + 14.)).w(px(4.)).h(px(8.)).rounded_r(px(2.)).bg(p.muted_fg).invisible().group_hover("rail-row", |s| s.visible())))
                        .when_some(dot, |d, c| d.child(div().absolute().left(px(8.)).top(px(top + 12.)).size(px(12.)).rounded_full().bg(p.sidebar).p(px(2.)).child(div().size(px(8.)).rounded_full().bg(c))))
                        .on_click(move |_, _, cx| {
                            let _ = weak.update(cx, |this, cx| this.open_room(&id, cx));
                        })
                        .into_any_element()
                })
                .flex_1()
                .w_full(),
            )
            // bottom: home (grid), search (⌘K), new room
            // ponytail: drawn only; the egui app opens Home, ⌘K and Nova sala from them.
            .child(
                div()
                    .flex_shrink_0()
                    .pb(px(12.))
                    .pt(px(4.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(4.))
                    .child(self.icon_button("rail-grid", IconName::LayoutGrid, 18., cx, |_, _, _| {}))
                    .child(self.icon_button("rail-search", IconName::Search, 18., cx, |_, _, _| {}))
                    .child(self.icon_button("rail-new", IconName::Plus, 18., cx, |_, _, _| {})),
            )
    }

    /// The web's room sidebar (room-sidebar/Sidebar.svelte, navigation/EpicTree.svelte): the room's name on a 52 px
    /// bar (it opens the main thread), Mine / Open / Done over the threads, one row per thread (owner's face, title,
    /// task bar, status), "Fixados", and at the foot a card with your agent and you.
    fn sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = self.p;
        let title: SharedString = self.room_title().into();
        let room_id = self.room_id.clone().unwrap_or_default();
        let room_icon = self.rooms.iter().find(|r| r.room_id == room_id).and_then(|r| r.icon);
        let unread = self.room.as_ref().and_then(|r| r.live.as_ref()).map(|l| l.unread.clone()).unwrap_or_default();
        let (me, filter) = (self.me.clone(), self.filter);
        let done = |e: &Epic| e.archived || e.status == "done" || e.status == "dismissed";
        let rows: Rc<Vec<ThreadRow>> = Rc::new(
            self.room
                .as_ref()
                .map(|r| {
                    Epic::sidebar_order(r.epics.iter().filter(|e| match filter {
                        "mine" => !done(e) && e.owner.as_deref().is_some_and(|o| rows::person(o).1 == me),
                        "done" => done(e),
                        _ => !done(e),
                    }))
                })
                .unwrap_or_default()
                .into_iter()
                .map(|e| ThreadRow {
                    id: e.id.clone(),
                    title: e.title.clone().into(),
                    owner: rows::person(e.owner.as_deref().unwrap_or("")).1,
                    status: e.status.clone(),
                    tasks: (!e.tasks.is_empty()).then(|| e.tasks.iter().filter(|t| t.done).count() as f32 / e.tasks.len() as f32),
                    unread: unread.contains(&e.id),
                    selected: self.thread == e.id,
                })
                .collect(),
        );
        // the threads, then one last item: Fixados
        if self.thread_list.item_count() != rows.len() + 1 {
            self.thread_list.reset(rows.len() + 1);
        }
        let pins: Rc<Vec<SharedString>> = Rc::new(
            self.room.as_ref().map(|r| r.pins.iter().map(|pin| pin["title"].as_str().filter(|t| !t.is_empty()).or(pin["ref"].as_str()).unwrap_or("").to_string().into()).collect()).unwrap_or_default(),
        );
        let (images, weak) = (self.images.clone(), cx.weak_entity());

        // the foot: your agent and you, in a muted card
        let live = self.room.as_ref().and_then(|r| r.live.as_ref());
        let working = live.is_some_and(|l| l.acks.iter().any(|a| a.email == self.me && a.status == "doing" && chrono::Utc::now().timestamp_millis() - a.ts < 20 * 60_000));
        let has_agent = live.is_some_and(|l| l.receipts.iter().any(|r| r.email == self.me && !r.person));
        // ponytail: listening / off / computer offline come from /api/books/<id>/agents (people.rs in the egui app).
        let (agent_status, agent_dot) = match (working, has_agent) {
            (true, _) => (tr("trabalhando"), Some(p.brand)),
            (_, true) => (tr("ouvindo"), Some(p.brand)),
            _ => (tr("não conectado"), None),
        };
        let name: SharedString = if !self.my_name.is_empty() { self.my_name.clone().into() } else { live.map(|l| l.name(&self.me)).unwrap_or_else(|| self.me.clone()).into() };
        let connected = live.is_none_or(|l| l.connected);
        let status = if self.live.is_none() { "Offline" } else if connected && self.room.is_some() { "Online" } else { tr("Reconectando…") };
        let foot_bg = theme::alpha(p.sidebar_accent, 0.5);

        div()
            .w(px(271.))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(p.sidebar)
            .border_r_1()
            .border_color(p.border)
            // the room's bar: icon, name; opens the main thread
            .child(
                div().h(px(52.)).flex_shrink_0().pl(px(9.)).pr(px(8.)).flex().items_center().border_b_1().border_color(p.border).child(
                    div()
                        .id("room-home")
                        .h(px(36.))
                        .flex_1()
                        .min_w_0()
                        .pl(px(8.))
                        .pr(px(2.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .rounded(px(8.))
                        .cursor_pointer()
                        .hover(|s| s.bg(p.sidebar_accent))
                        .child(room_tile(&self.images, &room_id, &title, room_icon, 24., 7.))
                        .child(div().flex_1().min_w_0().truncate().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(div().size(px(28.)).flex().items_center().justify_center().child(icon(IconName::Share, 16., p.muted_fg)))
                        .on_click(cx.listener(|this, _, _, cx| this.open_thread("main", cx))),
                ),
            )
            // Mine / Open / Done
            .child(
                div().flex_shrink_0().pt(px(11.)).pb(px(8.)).pl(px(9.)).pr(px(8.)).child(div().h(px(32.)).p(px(4.)).rounded(px(16.)).bg(p.muted).flex().children([("mine", "Mine"), ("open", "Open"), ("done", "Done")].map(|(key, label)| {
                    let on = self.filter == key;
                    div()
                        .id(key)
                        .flex_1()
                        .h(px(24.))
                        .rounded(px(12.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(14.))
                        .text_color(if on { p.foreground } else { p.muted_fg })
                        .when(on, |d| d.bg(p.card))
                        .cursor_pointer()
                        .hover(|s| s.text_color(p.foreground))
                        .child(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.filter = key;
                            cx.notify();
                        }))
                }))),
            )
            .child(
                list(self.thread_list.clone(), move |ix, _, _| {
                    let Some(r) = rows.get(ix) else {
                        // Fixados
                        return div()
                            .pl(px(9.))
                            .pr(px(8.))
                            .pt(px(21.))
                            .pb_2()
                            .flex()
                            .flex_col()
                            .child(div().h(px(28.)).pl(px(8.)).pr(px(6.)).flex().items_center().justify_between().text_size(px(12.5)).text_color(p.muted_fg).child(tr("Fixados")).child(icon(IconName::Plus, 16., p.foreground)))
                            .children(pins.iter().map(|t| div().h(px(32.)).pl(px(10.)).flex().items_center().gap(px(10.)).text_size(px(14.)).child(icon(IconName::Pin, 16., p.muted_fg)).child(div().truncate().child(t.clone()))))
                            .when(pins.is_empty(), |d| d.child(div().h(px(36.)).pl(px(11.)).flex().items_center().gap(px(10.)).rounded(px(10.)).border_1().border_dashed().border_color(p.input).text_size(px(14.)).text_color(p.muted_fg).child(icon(IconName::Pin, 16., p.muted_fg)).child(tr("Fixar site, repo ou app"))))
                            .into_any_element();
                    };
                    let (id, weak) = (r.id.clone(), weak.clone());
                    let (mark, mark_color) = status_mark(&r.status, &p);
                    div()
                        .pl(px(9.))
                        .pr(px(8.))
                        .pb(px(2.))
                        .child(
                            div()
                                .id(("thread", ix))
                                .relative()
                                .h(px(if r.tasks.is_some() { 40. } else { 36. }))
                                .pl(px(9.))
                                .pr(px(8.))
                                .flex()
                                .items_center()
                                .gap(px(11.))
                                .rounded(px(10.))
                                .cursor_pointer()
                                .when(r.selected, |d| d.bg(p.sidebar_accent))
                                .hover(|s| s.bg(p.sidebar_accent))
                                .child(rows::face(&images, &r.owner, 24.))
                                .child(div().flex_1().min_w_0().truncate().text_size(px(14.)).when(r.selected || r.unread, |d| d.font_weight(FontWeight::SEMIBOLD)).when(r.tasks.is_some(), |d| d.pb(px(2.))).child(r.title.clone()))
                                .child(icon(mark, 16., mark_color))
                                .when_some(r.tasks, |d, n| {
                                    d.child(div().absolute().left(px(44.)).right(px(11.)).top(px(33.)).h(px(3.)).rounded(px(2.)).bg(theme::alpha(p.foreground, 0.1)).child(div().h_full().w(relative(n)).rounded(px(2.)).bg(p.foreground)))
                                })
                                .on_click(move |_, _, cx| {
                                    let _ = weak.update(cx, |this, cx| this.open_thread(&id, cx));
                                }),
                        )
                        .into_any_element()
                })
                .flex_1()
                .w_full(),
            )
            .child(
                div().flex_shrink_0().pl(px(9.)).pr(px(8.)).pb(px(8.)).pt(px(8.)).child(
                    div()
                        .h(px(102.))
                        .p(px(4.))
                        .rounded(px(12.))
                        .bg(foot_bg)
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        // 1: your agent
                        .child(
                            div()
                                .h(px(48.))
                                .px(px(10.))
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .rounded(px(8.))
                                .hover(|s| s.bg(p.sidebar_accent))
                                .child(match agent_dot {
                                    Some(dot) => div()
                                        .relative()
                                        .size(px(28.))
                                        .flex_shrink_0()
                                        .rounded(px(8.))
                                        .bg(theme::agent("claude").1)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_color(white())
                                        .text_size(px(14.))
                                        .child("✻")
                                        .child(div().absolute().right(px(-3.)).bottom(px(-3.)).size(px(12.)).rounded_full().bg(p.sidebar).p(px(1.5)).child(div().size(px(9.)).rounded_full().bg(dot))),
                                    None => div().size(px(28.)).flex_shrink_0().rounded(px(8.)).border_1().border_dashed().border_color(p.muted_fg).flex().items_center().justify_center().text_color(p.muted_fg).text_size(px(13.)).child("✻"),
                                })
                                .child(div().flex_1().min_w_0().flex().flex_col().child(div().text_size(px(14.)).line_height(px(18.)).child(tr("Seu agent"))).child(div().text_size(px(12.)).line_height(px(16.)).text_color(p.muted_fg).child(agent_status)))
                                .child(icon(IconName::ChevronsUpDown, 16., p.muted_fg)),
                        )
                        // 2: you (the web's row opens Settings; here it cycles the theme: auto, light, dark)
                        .child(
                            div()
                                .id("account")
                                .h(px(44.))
                                .px(px(10.))
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .rounded(px(8.))
                                .cursor_pointer()
                                .hover(|s| s.bg(p.sidebar_accent))
                                .child(div().relative().child(rows::face(&self.images, &self.me, 28.)).child(div().absolute().right(px(-2.)).bottom(px(-2.)).size(px(12.)).rounded_full().bg(p.muted).p(px(1.5)).child(div().size(px(9.)).rounded_full().bg(if status == "Online" { p.brand } else { p.subtle_fg }))))
                                .child(div().flex_1().min_w_0().flex().flex_col().child(div().text_size(px(14.)).line_height(px(18.)).truncate().child(name)).child(div().text_size(px(12.)).line_height(px(16.)).text_color(p.muted_fg).child(status)))
                                .on_click(cx.listener(|this, _, window, cx| this.cycle_theme(window, cx))),
                        ),
                ),
            )
    }

    /// "Buscar em <sala>": a muted 32 px field with the search icon.
    // ponytail: drawn only; the egui app filters the messages as you type.
    fn search_field(&self, w: f32) -> Div {
        let p = self.p;
        div()
            .w(px(w))
            .h(px(32.))
            .flex_shrink_0()
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded_full()
            .bg(p.muted)
            .text_color(p.muted_fg)
            .child(icon(IconName::Search, 16., p.muted_fg))
            .child(div().flex_1().min_w_0().truncate().text_size(px(14.)).child(SharedString::from(format!("Buscar em {}", self.room_title()))))
            .child(icon(IconName::User, 14., p.muted_fg))
    }

    /// A 32 px pane button: a raised pill while its pane is open (the web's pressed pane button).
    fn pane_pill(&self, id: &'static str, name: IconName, label: &'static str, bold: bool, count: Option<SharedString>, on: bool) -> Stateful<Div> {
        let p = self.p;
        let c = if on { p.foreground } else { p.muted_fg };
        div()
            .id(id)
            .h(px(32.))
            .flex_shrink_0()
            .pl(px(13.))
            .pr(px(15.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded_full()
            .border_1()
            .border_color(if on { p.edge } else { transparent_black() })
            .when(on, |d| d.bg(p.card))
            .when(!on, |d| d.hover(|s| s.bg(p.sidebar_accent)))
            .cursor_pointer()
            .text_size(px(14.))
            .text_color(c)
            .child(icon(name, 16., c))
            .child(div().when(bold, |d| d.font_weight(FontWeight::SEMIBOLD)).child(label))
            .when_some(count, |d, n| d.child(div().text_size(px(13.)).text_color(p.muted_fg).child(n)))
    }

    fn top_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = self.p;
        let epic = self.epic().cloned();
        let count = epic.as_ref().filter(|e| !e.tasks.is_empty()).map(|e| SharedString::from(format!("{}/{}", e.tasks.iter().filter(|t| t.done).count(), e.tasks.len())));
        div()
            .h(px(52.))
            .flex_shrink_0()
            .pl(px(16.))
            .pr(px(15.))
            .flex()
            .items_center()
            .gap(px(8.))
            .border_b_1()
            .border_color(p.border)
            .map(|d| match &epic {
                Some(e) => {
                    let current = if e.status == "dismissed" { "done" } else { e.status.as_str() };
                    let (label, fg) = match current {
                        "doing" => ("Fazendo", hex(0xf2a600)),
                        "review" => ("Requer ação", hex(0x6a4ce2)),
                        "done" => ("Feito", p.success),
                        _ => ("A fazer", p.muted_fg),
                    };
                    let bg = if matches!(current, "doing" | "review" | "done") { theme::alpha(fg, 0.15) } else { p.muted };
                    let (mark, _) = status_mark(current, &p);
                    d.child(self.icon_button("back", IconName::ArrowLeft, 16., cx, |this, _, cx| this.open_thread("main", cx)))
                        .child(rows::face(&self.images, &rows::person(e.owner.as_deref().unwrap_or("")).1, 24.))
                        .child(div().min_w(px(40.)).flex_shrink(1.).truncate().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(SharedString::from(e.title.clone())))
                        // ponytail: the status menu and "Marcar feito" are drawn only (the egui app writes them).
                        .child(div().h(px(24.)).flex_shrink_0().px(px(8.)).flex().items_center().gap(px(4.)).rounded_full().bg(bg).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(fg).child(icon(mark, 14., fg)).child(label).child(icon(IconName::ChevronDown, 12., fg)))
                        .when(current != "done", |d| d.child(div().h(px(24.)).flex_shrink_0().px(px(8.)).flex().items_center().gap(px(4.)).rounded_full().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(p.success).child(icon(IconName::CircleCheck, 14., p.success)).child(tr("Marcar feito"))))
                        .child(div().flex_1())
                        .child(self.search_field(176.))
                }
                None => d.child(div().w(px(4.))).child(self.search_field(320.)).child(div().flex_1()),
            })
            .child(self.pane_pill("doc-toggle", IconName::FileText, "Doc", true, count, self.doc_open).on_click(cx.listener(|this, _, _, cx| {
                this.doc_open = !this.doc_open;
                cx.notify();
            })))
            .child(self.pane_pill("people", IconName::Users, tr("Pessoas"), false, None, false))
            .child(div().w(px(4.)))
            .child(self.icon_button("more", IconName::EllipsisVertical, 16., cx, |_, _, _| {}))
    }

    fn messages(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.p;
        if self.room.is_none() {
            return div().flex_1().flex().items_center().justify_center().text_color(p.muted_fg).child(tr("Carregando…")).into_any_element();
        }
        if self.rows.is_empty() {
            return div().flex_1().flex().items_center().justify_center().text_color(p.muted_fg).child(tr("Nenhuma mensagem ainda.")).into_any_element();
        }
        let (rows, images, weak) = (self.rows.clone(), self.images.clone(), cx.weak_entity());
        let open: Rc<dyn Fn(&str, &mut Window, &mut App)> = Rc::new(move |id: &str, _: &mut Window, cx: &mut App| {
            let _ = weak.update(cx, |this, cx| this.open_thread(id, cx));
        });
        div()
            .flex_1()
            .min_h_0()
            .child(
                MessageScroller::new("messages", self.scroller.clone(), move |ix, _, _| match rows.get(ix) {
                    Some(row) => div().px(px(24.)).when(ix == 0, |d| d.pt_3()).when(ix + 1 == rows.len(), |d| d.pb_3()).child(rows::render(row, &p, &images, open.clone())).into_any_element(),
                    None => div().into_any_element(),
                })
                .with_jump_button_label(tr("Ir pro fim")),
            )
            .into_any_element()
    }

    /// The web's composer: `+`, the text, emoji, microphone, send.
    fn composer(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = self.p;
        let empty = self.input.read(cx).value().trim().is_empty();
        let ghost = |name: IconName| div().size(px(32.)).flex_shrink_0().flex().items_center().justify_center().rounded(px(8.)).child(icon(name, 18., p.muted_fg));
        div().flex_shrink_0().px(px(16.)).pb(px(8.)).pt(px(4.)).child(
            div()
                .min_h(px(54.))
                .flex()
                .items_end()
                .gap(px(4.))
                .px(px(8.))
                .py(px(10.))
                .rounded(px(16.))
                .border_1()
                .border_color(p.edge)
                .bg(p.muted)
                // ponytail: `+` (attach), emoji and the microphone are drawn only.
                .child(ghost(IconName::Plus))
                .child(div().flex_1().min_w_0().child(Textarea::new(&self.input).appearance(false).bordered(false)))
                .child(ghost(IconName::FaceSlightlySmiling))
                .child(ghost(IconName::Mic))
                .child(
                    div()
                        .id("send")
                        .size(px(32.))
                        .flex_shrink_0()
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(if empty { p.muted_fg } else { p.primary })
                        .text_color(p.primary_fg)
                        .when(!empty, |d| d.cursor_pointer())
                        .child(Icon::new(IconName::ArrowUp).with_size(px(16.)))
                        .on_click(cx.listener(|this, _, window, cx| this.send(window, cx))),
                ),
        )
    }

    /// The doc pane: the web's bar (title, "Atual (ao vivo) ⌄", edit, expand, ⋯), then the doc; a thread's tasks sit
    /// where its "## Tarefas" heading is.
    fn doc(&self) -> impl IntoElement + use<> {
        let p = self.p;
        let epic = self.epic();
        let (title, text): (SharedString, String) = match (epic, &self.room) {
            (Some(e), _) => (e.title.clone().into(), e.doc.clone().unwrap_or_default()),
            (None, Some(r)) => (r.title.clone().into(), r.doc.clone()),
            _ => Default::default(),
        };
        // the doc around its "## Tarefas" list: the tasks block replaces that list
        let (before, after) = match (epic.filter(|e| !e.tasks.is_empty()), text.find("## Tarefas")) {
            (Some(_), Some(i)) => {
                let rest = &text[i..];
                let end = rest.char_indices().skip(1).find(|(j, _)| rest[*j..].starts_with("\n## ") || rest[*j..].starts_with("\n# ")).map(|(j, _)| j).unwrap_or(rest.len());
                (text[..i].to_string(), rest[end..].to_string())
            }
            _ => (text.clone(), String::new()),
        };
        let key = format!("{}-{}", self.rows_of.0, self.thread);
        let md = |part: &str, text: String| TextView::markdown(ElementId::Name(format!("doc-{part}-{key}").into()), text).selectable(true);
        let ghost = |name: IconName| div().size(px(32.)).flex_shrink_0().flex().items_center().justify_center().child(icon(name, 16., p.muted_fg));
        let tasks = epic.filter(|e| !e.tasks.is_empty()).map(|e| {
            let done = e.tasks.iter().filter(|t| t.done).count();
            div()
                .py_3()
                .px(px(12.))
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child(tr("Tarefas")))
                        .child(div().h(px(22.)).px(px(8.)).flex().items_center().rounded_full().border_1().border_color(p.border).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child(format!("{done}/{}", e.tasks.len())))
                        .child(div().flex_1())
                        .child(div().w(px(96.)).h(px(3.)).rounded(px(2.)).bg(theme::alpha(p.foreground, 0.1)).child(div().h_full().w(relative(done as f32 / e.tasks.len() as f32)).rounded(px(2.)).bg(p.foreground))),
                )
                // ponytail: read-only; toggling, adding and owners are in the egui app's tasks_block.
                .children(e.tasks.iter().map(|t| {
                    let owner = t.owner.as_deref().map(|o| rows::person(o).0).unwrap_or_default();
                    div()
                        .flex()
                        .gap_3()
                        .child(div().mt(px(1.)).size(px(16.)).flex_shrink_0().rounded(px(4.)).border_1().border_color(if t.done { p.foreground } else { p.input }).when(t.done, |d| d.bg(p.foreground)).flex().items_center().justify_center().when(t.done, |d| d.child(icon(IconName::Check, 12., p.background))))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(div().text_size(px(14.)).line_height(px(18.)).when(t.done, |d| d.line_through().text_color(p.muted_fg)).child(SharedString::from(t.title.clone())))
                                .when(!owner.is_empty(), |d| d.child(div().flex().items_center().gap_1().text_size(px(12.)).text_color(p.muted_fg).child(SharedString::from(owner)).child(icon(IconName::ChevronDown, 12., p.muted_fg)))),
                        )
                }))
        });
        div()
            .w(px(380.))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .border_l_1()
            .border_color(p.border)
            .child(
                div()
                    .h(px(52.))
                    .flex_shrink_0()
                    .pl(px(16.))
                    .pr(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .border_b_1()
                    .border_color(p.border)
                    .child(div().flex_1().min_w_0().truncate().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(title))
                    // ponytail: versions, editing and expand are drawn only (doc_edit.rs in the egui app).
                    .child(div().h(px(32.)).flex_shrink_0().px(px(10.)).flex().items_center().gap(px(6.)).rounded(px(10.)).border_1().border_color(p.border).text_size(px(14.)).child(tr("Atual (ao vivo)")).child(icon(IconName::ChevronDown, 14., p.muted_fg)))
                    .child(ghost(IconName::Pencil))
                    .child(ghost(IconName::Maximize2))
                    .when(epic.is_some(), |d| d.child(ghost(IconName::Ellipsis))),
            )
            .child(div().id("doc").flex_1().min_h_0().overflow_y_scroll().px(px(16.)).py(px(16.)).text_size(px(14.)).line_height(px(24.)).map(|d| {
                if text.is_empty() {
                    return d.child(div().text_color(p.muted_fg).child(tr("Sem doc ainda.")));
                }
                d.child(md("a", before)).when_some(tasks, |d, t| d.child(t)).when(!after.is_empty(), |d| d.child(md("b", after)))
            }))
    }

    fn login_screen(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = self.p;
        div().size_full().flex().items_center().justify_center().child(
            div()
                .w(px(360.))
                .p_8()
                .rounded(px(12.))
                .border_1()
                .border_color(p.border)
                .bg(p.card)
                .flex()
                .flex_col()
                .items_center()
                .gap_3()
                .child(cube())
                .child(div().text_size(px(22.)).font_weight(FontWeight::SEMIBOLD).child("deco.chat"))
                .child(div().text_size(px(14.)).text_color(p.muted_fg).text_center().child(if self.logging_in { tr("Termine o login no navegador…") } else { tr("Entre com a sua conta deco.") }))
                .child(
                    div()
                        .id("login")
                        .mt_2()
                        .h(px(40.))
                        .w_full()
                        .rounded(px(10.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(if self.logging_in { p.muted } else { p.primary })
                        .text_color(if self.logging_in { p.muted_fg } else { p.primary_fg })
                        .font_weight(FontWeight::SEMIBOLD)
                        .cursor_pointer()
                        .child(if self.logging_in { tr("Aguardando…") } else { tr("Entrar") })
                        .on_click(cx.listener(|this, _, _, cx| this.login(cx))),
                )
                .when_some(self.notice.clone(), |d, n| d.child(div().text_size(px(12.)).text_color(p.bad).text_center().child(n))),
        )
    }
}

impl Render for Chat {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some((since, frames)) = &mut self.fps {
            *frames += 1;
            if since.elapsed().as_secs_f32() >= 1.0 {
                eprintln!("fps {:.0}", *frames as f32 / since.elapsed().as_secs_f32());
                (*since, *frames) = (std::time::Instant::now(), 0);
            }
            window.request_animation_frame();
        }
        let p = self.p;
        let root = div().size_full().bg(p.sidebar).text_color(p.foreground).font_family("Inter").text_size(px(14.));
        if self.live.is_none() && self.room.is_none() {
            return root.child(self.login_screen(cx));
        }
        let (rail, sidebar) = (self.rail(cx).into_any_element(), self.sidebar(cx).into_any_element());
        root.flex().child(rail).child(
            // The room surface: the web's rounded card over the chrome, the sidebar inside it.
            div().flex_1().min_w_0().h_full().pt(px(8.)).pr(px(8.)).pb(px(8.)).child(
                div().size_full().flex().rounded(px(12.)).border_1().border_color(p.edge).bg(p.background).overflow_hidden().child(sidebar).child(
                    div().flex_1().min_w_0().h_full().flex().flex_col().child(self.top_bar(cx)).child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .flex()
                                    .flex_col()
                                    .when_some(self.notice.clone(), |d, n| d.child(div().px_4().py_1p5().text_size(px(12.)).bg(theme::alpha(p.bad, 0.1)).text_color(p.bad).child(n)))
                                    .child(self.messages(cx))
                                    .child(self.composer(cx)),
                            )
                            .when(self.doc_open, |d| d.child(self.doc())),
                    ),
                ),
            ),
        )
    }
}
