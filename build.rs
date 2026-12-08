// The `calls` feature (off by default) on macOS, and the exe's icon on Windows.
//
// macOS: libwebrtc.a holds Objective-C categories and static initializers (RTCH264ProfileLevelId.mm) that the linker
// drops without `-ObjC`, and the process then aborts at start. webrtc-sys asks for it from its own build script, but
// Cargo ignores `rustc-link-arg` from a dependency, so the final binary has to ask (LiveKit's .cargo/config.toml does
// the same). Windows needs `-C target-feature=+crt-static` (libwebrtc is built with /MT): that one can't come from a
// build script, so CI and the release pass it in RUSTFLAGS. Linux: libwebrtc's screen capture (DesktopCapturer: the
// X11 one, and the PipeWire/portal one built in beside it) calls GLib/GIO, which webrtc-sys does not link; the same
// glib headers' package (libglib2.0-dev) has them.
//
// Windows: the exe carries assets/icon.ico as its first icon resource. The taskbar, a pin, Explorer, the installer's
// Start menu shortcut and the decochat:// DefaultIcon ("…exe",0) all read it from there; without it they show a blank page.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=assets/icon.ico");
        winresource::WindowsResource::new().set_icon("assets/icon.ico").compile().expect("embed assets/icon.ico");
    }
    let calls = std::env::var_os("CARGO_FEATURE_CALLS").is_some();
    if calls && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rustc-link-arg=-ObjC");
    }
    if calls && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        for lib in ["gio-2.0", "gobject-2.0", "glib-2.0"] {
            println!("cargo:rustc-link-lib=dylib={lib}");
        }
    }
}
