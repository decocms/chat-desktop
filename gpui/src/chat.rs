//! The window: rail of rooms, sidebar of threads, the open thread's messages with the composer, and the doc beside it.
//! Sizes follow the web (rail 68, sidebar 272, top bar 52, doc 380), like the egui app.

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
    rows: Rc<Vec<Row>>,
    /// The (room, thread) the rows belong to: a different one resets the scroll.
    rows_of: (String, String),
    scroller: Entity<MessageScrollerState>,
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
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 10).submit_on_enter(true).placeholder(tr("Escreva uma mensagem…")));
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
            rows: Rc::new(vec![]),
            rows_of: Default::default(),
            scroller,
            input,
            doc_open: true,
            images,
            fps: std::env::var_os("DECO_FPS").map(|_| (std::time::Instant::now(), 0)),
            _subs: subs,
        };
        this.apply_theme(window, cx);
        if let Ok(file) = std::env::var("DECO_FIXTURE") {
            // A read_room answer on disk: draws one room with no session and no network (screenshots, layout work).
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

    /// The open thread's rows from the room. New messages at the end keep the scroll; anything else starts at the end.
    fn rebuild_rows(&mut self, cx: &mut Context<Self>) {
        let Some(room) = &self.room else { return };
        let rows = rows::build(room, &self.thread, &self.p);
        let key = (room.room_id.clone(), self.thread.clone());
        let old: Vec<i64> = self.rows.iter().map(|r| r.id).collect();
        let grew = key == self.rows_of && rows.len() >= old.len() && rows.iter().zip(&old).all(|(r, id)| r.id == *id);
        let (added, total) = (rows.len().saturating_sub(old.len()), rows.len());
        self.rows = Rc::new(rows);
        self.rows_of = key;
        self.scroller.update(cx, |s, cx| {
            if grew {
                if added > 0 {
                    s.append(added, cx);
                }
                s.remeasure(cx); // an edit, a reaction or a photo changes a row's height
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

    // ---- drawing ----

    fn icon_button(&self, id: &'static str, icon: IconName, cx: &mut Context<Self>, on: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static) -> Stateful<Div> {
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
            .child(Icon::new(icon).with_size(px(16.)))
            .on_click(cx.listener(move |this, _, window, cx| on(this, window, cx)))
    }

    fn rail(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.p;
        div()
            .id("rail")
            .w(px(68.))
            .h_full()
            .flex_shrink_0()
            .pt(px(48.)) // under the traffic lights
            .pb_3()
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .overflow_y_scroll()
            .children(self.rooms.iter().enumerate().map(|(i, r)| {
                let open = self.room_id.as_deref() == Some(&r.room_id);
                let icon = r.icon.and_then(|v| self.images.get(&format!("/api/books/{}/icon?v={v}", r.room_id)));
                let initial: SharedString = r.title.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_default().into();
                let id = r.room_id.clone();
                let unread = r.unread.is_some();
                div()
                    .id(("room", i))
                    .relative()
                    .size(px(40.))
                    .flex_shrink_0()
                    .cursor_pointer()
                    .when(open, |d| d.child(div().absolute().left(px(-14.)).top(px(10.)).w(px(4.)).h(px(20.)).rounded_r(px(4.)).bg(p.foreground)))
                    .child(match icon {
                        Some(image) => img(image).size(px(40.)).rounded(px(12.)).into_any_element(),
                        None => div()
                            .size(px(40.))
                            .rounded(px(12.))
                            .bg(theme::tint(&r.room_id))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(white())
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(initial)
                            .into_any_element(),
                    })
                    .when(unread && !open, |d| {
                        d.child(div().absolute().top(px(-3.)).right(px(-3.)).size(px(12.)).rounded_full().border_2().border_color(p.sidebar).bg(if r.unread.as_deref() == Some("human") { p.bad } else { p.subtle_fg }))
                    })
                    .hover(|s| s.opacity(0.85))
                    .on_click(cx.listener(move |this, _, _, cx| this.open_room(&id, cx)))
            }))
    }

    fn thread_row(&self, id: &str, title: SharedString, dot: Option<Hsla>, unread: bool, ix: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.p;
        let open = self.thread == id;
        let id = id.to_string();
        div()
            .id(("thread", ix))
            .h(px(32.))
            .mx_2()
            .px_2()
            .flex()
            .items_center()
            .gap_2()
            .rounded(px(8.))
            .cursor_pointer()
            .text_size(px(14.))
            .text_color(if open || unread { p.foreground } else { p.muted_fg })
            .when(unread, |d| d.font_weight(FontWeight::SEMIBOLD))
            .when(open, |d| d.bg(p.sidebar_accent))
            .hover(|s| s.bg(p.sidebar_accent))
            .child(match dot {
                Some(c) => div().size(px(8.)).mx(px(4.)).flex_shrink_0().rounded_full().bg(c).into_any_element(),
                None => Icon::new(IconName::Hash).with_size(px(16.)).into_any_element(),
            })
            .child(div().flex_1().min_w_0().truncate().child(title))
            .on_click(cx.listener(move |this, _, _, cx| this.open_thread(&id, cx)))
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.p;
        let title: SharedString = self
            .room
            .as_ref()
            .map(|r| r.title.clone())
            .or_else(|| self.rooms.iter().find(|r| Some(&r.room_id) == self.room_id.as_ref()).map(|r| r.title.clone()))
            .unwrap_or_default()
            .into();
        let unread = self.room.as_ref().and_then(|r| r.live.as_ref()).map(|l| l.unread.clone()).unwrap_or_default();
        let epics: Vec<&Epic> = self.room.as_ref().map(|r| Epic::sidebar_order(r.epics.iter().filter(|e| !e.archived))).unwrap_or_default();
        let status = |e: &Epic| match e.status.as_str() {
            "doing" => p.link,
            "review" => gpui_kit::rgb(0xf2a600).into(),
            "done" => p.success,
            _ => p.subtle_fg,
        };
        let me: SharedString = if self.my_name.is_empty() { self.me.split('@').next().unwrap_or("").to_string().into() } else { self.my_name.clone().into() };
        let initial: SharedString = me.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default().into();
        let theme_icon = match self.theme {
            ThemeChoice::Auto => IconName::SunMoon,
            ThemeChoice::Light => IconName::Sun,
            ThemeChoice::Dark => IconName::Moon,
        };
        div()
            .w(px(272.))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .child(div().h(px(52.)).flex_shrink_0().px_4().flex().items_center().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child(div().truncate().child(title)))
            .child(
                div()
                    .id("threads")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .pb_2()
                    .child(self.thread_row("main", tr("Principal").into(), None, unread.contains("main"), 0, cx))
                    .when(!epics.is_empty(), |d| d.child(div().px_4().pt_3().pb_1().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(p.subtle_fg).child("Threads")))
                    .children(epics.iter().enumerate().map(|(i, e)| self.thread_row(&e.id, e.title.clone().into(), Some(status(e)), unread.contains(&e.id), i + 1, cx))),
            )
            .child(
                div()
                    .h(px(56.))
                    .flex_shrink_0()
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .border_t_1()
                    .border_color(p.border)
                    .child(rows::face(&self.images, &self.me, &initial, 32.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).truncate().child(me))
                            .child(div().text_size(px(12.)).text_color(p.muted_fg).child(if self.online { "Online" } else if self.live.is_some() { tr("Reconectando…") } else { "Offline" })),
                    )
                    .child(self.icon_button("theme", theme_icon, cx, |this, window, cx| this.cycle_theme(window, cx))),
            )
    }

    fn top_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.p;
        let epic = self.epic().map(|e| SharedString::from(e.title.clone()));
        div()
            .h(px(52.))
            .flex_shrink_0()
            .px_4()
            .flex()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(p.border)
            .when(epic.is_some(), |d| d.child(self.icon_button("back", IconName::ArrowLeft, cx, |this, _, cx| this.open_thread("main", cx))))
            .child(div().flex_1().min_w_0().truncate().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child(epic.unwrap_or_else(|| tr("Principal").into())))
            .child(self.icon_button("doc", IconName::PanelRight, cx, |this, _, cx| {
                this.doc_open = !this.doc_open;
                cx.notify();
            }))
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
                    Some(row) => div().px_3().child(rows::render(row, &p, &images, open.clone())).into_any_element(),
                    None => div().into_any_element(),
                })
                .with_jump_button_label(tr("Ir pro fim")),
            )
            .into_any_element()
    }

    fn composer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.p;
        let empty = self.input.read(cx).value().trim().is_empty();
        div().flex_shrink_0().px_6().pb_4().pt_1().child(
            div()
                .flex()
                .items_end()
                .gap_2()
                .p_2()
                .rounded(px(16.))
                .border_1()
                .border_color(p.input)
                .bg(p.card)
                .shadow_sm()
                .child(div().flex_1().min_w_0().child(Textarea::new(&self.input).appearance(false).bordered(false)))
                .child(
                    div()
                        .id("send")
                        .size(px(32.))
                        .flex_shrink_0()
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(if empty { p.muted } else { p.primary })
                        .text_color(if empty { p.subtle_fg } else { p.primary_fg })
                        .when(!empty, |d| d.cursor_pointer())
                        .child(Icon::new(IconName::ArrowUp).with_size(px(16.)))
                        .on_click(cx.listener(|this, _, window, cx| this.send(window, cx))),
                ),
        )
    }

    fn doc(&self) -> impl IntoElement {
        let p = self.p;
        let (title, text): (SharedString, SharedString) = match (self.epic(), &self.room) {
            (Some(e), _) => (e.title.clone().into(), e.doc.clone().unwrap_or_default().into()),
            (None, Some(r)) => (r.title.clone().into(), r.doc.clone().into()),
            _ => Default::default(),
        };
        div()
            .w(px(380.))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .border_l_1()
            .border_color(p.border)
            .child(div().h(px(52.)).flex_shrink_0().px_4().flex().items_center().gap_2().border_b_1().border_color(p.border).text_color(p.muted_fg).child(Icon::new(IconName::FileText).with_size(px(16.))).child(div().truncate().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(p.foreground).child(title)))
            .child(div().id("doc").flex_1().min_h_0().overflow_y_scroll().p_4().text_size(px(14.)).line_height(px(22.)).child(if text.is_empty() {
                div().text_color(p.muted_fg).child(tr("Sem doc ainda.")).into_any_element()
            } else {
                TextView::markdown(ElementId::Name(format!("doc-{}-{}", self.rows_of.0, self.thread).into()), text).selectable(true).into_any_element()
            }))
    }

    fn login_screen(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.p;
        div().size_full().flex().items_center().justify_center().child(
            div()
                .w(px(360.))
                .p_8()
                .rounded(px(16.))
                .border_1()
                .border_color(p.border)
                .bg(p.card)
                .shadow_lg()
                .flex()
                .flex_col()
                .items_center()
                .gap_3()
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
        root.flex().child(self.rail(cx)).child(self.sidebar(cx)).child(
            // The room surface: the web's rounded card over the chrome.
            div().flex_1().min_w_0().h_full().pt_2().pr_2().pb_2().child(
                div()
                    .size_full()
                    .flex()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(p.edge)
                    .bg(p.background)
                    .overflow_hidden()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(self.top_bar(cx))
                            .when_some(self.notice.clone(), |d, n| d.child(div().px_4().py_1p5().text_size(px(12.)).bg(theme::alpha(p.bad, 0.1)).text_color(p.bad).child(n)))
                            .child(self.messages(cx))
                            .child(self.composer(cx)),
                    )
                    .when(self.doc_open, |d| d.child(self.doc())),
            ),
        )
    }
}
