//! A Tauri-equivalent shell for bench/mem.ts: one window, one WKWebView (wry, as Tauri uses on macOS) at a URL.
//! `cargo build --release --example webview && target/release/examples/webview <url> [w h]` (the bench runs it on
//! macOS; Windows builds it too; Linux has no wry, so there it does nothing).
#![cfg_attr(target_os = "linux", allow(dead_code, unused_imports))]
#[cfg(not(target_os = "linux"))]
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::{Window, WindowId};
#[cfg(not(target_os = "linux"))]
use wry::{WebView, WebViewBuilder};

#[cfg(target_os = "linux")]
fn main() {}

#[cfg(not(target_os = "linux"))]
struct App {
    url: String,
    size: (f64, f64),
    window: Option<Window>,
    view: Option<WebView>,
}

#[cfg(not(target_os = "linux"))]
impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        let attrs = Window::default_attributes().with_title("webview").with_inner_size(winit::dpi::LogicalSize::new(self.size.0, self.size.1)).with_active(false);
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

/// Runs the shell as a child that is its own "responsible process" (what TCC and WebKit attribute to). WebKit's XPC
/// helpers (WebContent, GPU, Networking) are children of launchd; their responsible pid is how bench/mem.ts tells this
/// shell's helpers from any other app's (without this they all point at the terminal that started the bench). This
/// process only waits (the bench leaves it out); the child exits when it goes. A Tauri app launched from the Dock is
/// its own responsible process already. (POSIX_SPAWN_SETEXEC with the disclaim flag starts no WebKit helpers.)
#[cfg(target_os = "macos")]
fn disclaimed() {
    use std::ffi::{CString, c_char, c_int, c_void};
    unsafe extern "C" {
        fn posix_spawnattr_init(a: *mut *mut c_void) -> c_int;
        fn responsibility_spawnattrs_setdisclaim(a: *mut *mut c_void, d: c_int) -> c_int;
        fn posix_spawn(pid: *mut i32, path: *const c_char, fa: *const c_void, a: *const *mut c_void, argv: *const *const c_char, envp: *const *const c_char) -> c_int;
        fn waitpid(pid: i32, status: *mut c_int, options: c_int) -> i32;
        fn getppid() -> i32;
        static environ: *const *const c_char;
    }
    if std::env::var_os("WEBVIEW_DISCLAIMED").is_some() {
        // the child: leave with the parent (the bench stops the parent)
        let parent = unsafe { getppid() };
        std::thread::spawn(move || {
            while unsafe { getppid() } == parent {
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            std::process::exit(0);
        });
        return;
    }
    let args: Vec<CString> = std::env::args().map(|s| CString::new(s).unwrap()).collect();
    let mut argv: Vec<*const c_char> = args.iter().map(|s| s.as_ptr()).collect();
    argv.push(std::ptr::null());
    let exe = CString::new(std::env::current_exe().unwrap().into_os_string().into_encoded_bytes()).unwrap();
    // SAFETY: single-threaded here; attr, exe and argv outlive the calls.
    let status = unsafe {
        std::env::set_var("WEBVIEW_DISCLAIMED", "1");
        let mut attr = std::ptr::null_mut();
        posix_spawnattr_init(&mut attr);
        responsibility_spawnattrs_setdisclaim(&mut attr, 1);
        let mut pid = 0;
        if posix_spawn(&mut pid, exe.as_ptr(), std::ptr::null(), &attr, argv.as_ptr(), environ) != 0 {
            return; // could not spawn: run here, undisclaimed
        }
        let mut status = 0;
        waitpid(pid, &mut status, 0);
        status
    };
    std::process::exit(if status == 0 { 0 } else { 1 });
}

#[cfg(not(target_os = "linux"))]
fn main() {
    #[cfg(target_os = "macos")]
    disclaimed();
    let a: Vec<String> = std::env::args().collect();
    let n = |i: usize, d: f64| a.get(i).and_then(|s| s.parse().ok()).unwrap_or(d);
    let url = a.get(1).cloned().unwrap_or("about:blank".into());
    let mut app = App { url, size: (n(2, 1360.0), n(3, 860.0)), window: None, view: None };
    // never takes the keyboard from the person at the Mac: no Dock icon, never frontmost, the window opens without focus
    #[cfg(target_os = "macos")]
    let el = {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        EventLoop::builder().with_activation_policy(ActivationPolicy::Accessory).with_activate_ignoring_other_apps(false).build().unwrap()
    };
    #[cfg(not(target_os = "macos"))]
    let el = EventLoop::new().unwrap();
    el.run_app(&mut app).unwrap();
}
