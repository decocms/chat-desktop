//! A Tauri-equivalent shell for bench/mem.ts: one window, one WKWebView (wry, as Tauri uses on macOS) at a URL.
//! `cargo build --release --example webview && target/release/examples/webview <url> [w h]`
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::{Window, WindowId};
use wry::{WebView, WebViewBuilder};

struct App {
    url: String,
    size: (f64, f64),
    window: Option<Window>,
    view: Option<WebView>,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        let attrs = Window::default_attributes().with_title("webview").with_inner_size(winit::dpi::LogicalSize::new(self.size.0, self.size.1));
        let w = el.create_window(attrs).unwrap();
        self.view = Some(WebViewBuilder::new().with_url(&self.url).build(&w).unwrap());
        self.window = Some(w);
    }
    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, e: WindowEvent) {
        if let WindowEvent::CloseRequested = e {
            el.exit()
        }
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let n = |i: usize, d: f64| a.get(i).and_then(|s| s.parse().ok()).unwrap_or(d);
    let url = a.get(1).cloned().unwrap_or("about:blank".into());
    let mut app = App { url, size: (n(2, 1360.0), n(3, 860.0)), window: None, view: None };
    EventLoop::new().unwrap().run_app(&mut app).unwrap();
}
