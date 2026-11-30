//! deco.chat desktop on GPUI (Metal, Core Text). The data layer is the egui app's, shared by path: the person's
//! session (`person.rs`), the live room sockets (`live.rs`) and the shapes they fill (`api.rs`).

#[allow(dead_code)]
#[path = "../../src/api.rs"]
mod api;
#[allow(dead_code)]
#[path = "../../src/i18n.rs"]
mod i18n;
#[allow(dead_code)]
#[path = "../../src/live.rs"]
mod live;
#[allow(dead_code)]
#[path = "../../src/person.rs"]
mod person;

mod chat;
mod images;
mod rows;
mod shims;
mod shot;
mod theme;

pub use shims::{avatar, composer};

use gpui_kit::*;
use std::borrow::Cow;

actions!(deco_chat, [Quit]);

fn main() {
    gpui_kit::application().with_assets(gpui_kit::assets::AllAssets).run(|cx| {
        gpui_kit::init(cx);
        let _ = cx.text_system().add_fonts(vec![
            Cow::Borrowed(include_bytes!("../../assets/Inter-Regular.ttf").as_slice()),
            Cow::Borrowed(include_bytes!("../../assets/Inter-SemiBold.ttf").as_slice()),
        ]);
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.set_menus(vec![Menu { name: "deco.chat".into(), items: vec![MenuItem::action("Quit deco.chat", Quit)], disabled: false }]);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(1360.), px(860.)), cx)),
            window_min_size: Some(size(px(720.), px(480.))),
            titlebar: Some(TitlebarOptions { title: Some("deco.chat".into()), appears_transparent: true, traffic_light_position: Some(point(px(9.), px(9.))) }),
            // The display's own rate (120 Hz on ProMotion) also in Low Power Mode and under thermal pressure, where
            // GPUI's defaults drop to 30 and 60 fps. An inactive window keeps its 30 fps default.
            low_power_frame_interval: None,
            thermal_frame_interval: None,
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| chat::Chat::new(window, cx))).expect("failed to open the window");
        cx.activate(true);
    });
}
