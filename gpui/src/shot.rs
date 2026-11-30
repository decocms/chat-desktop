//! `DECO_SCREENSHOT=<png>`: the app's own window as a PNG, then quit (layout checks without Screen Recording
//! permission: a process may always capture its own windows). CoreGraphics, ImageIO and the Objective-C runtime
//! by hand, so the build takes no crate for it.

use std::ffi::{CString, c_char, c_void};

#[repr(C)]
struct Rect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGWindowListCreateImage(bounds: Rect, list: u32, window: u32, image: u32) -> *mut c_void;
    fn CGImageRelease(image: *mut c_void);
}

#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    fn CGImageDestinationCreateWithURL(url: *const c_void, kind: *const c_void, count: usize, options: *const c_void) -> *mut c_void;
    fn CGImageDestinationAddImage(dest: *mut c_void, image: *mut c_void, properties: *const c_void);
    fn CGImageDestinationFinalize(dest: *mut c_void) -> bool;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringCreateWithCString(alloc: *const c_void, s: *const c_char, encoding: u32) -> *const c_void;
    fn CFURLCreateWithFileSystemPath(alloc: *const c_void, path: *const c_void, style: isize, dir: u8) -> *const c_void;
    fn CFRelease(v: *const c_void);
}

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> *mut c_void;
    fn sel_registerName(name: *const c_char) -> *mut c_void;
    fn objc_msgSend();
}

const UTF8: u32 = 0x0800_0100;

unsafe fn send<R>(obj: *mut c_void, sel: &str) -> R {
    let sel = CString::new(sel).unwrap();
    let f: unsafe extern "C" fn(*mut c_void, *mut c_void) -> R = unsafe { std::mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
    unsafe { f(obj, sel_registerName(sel.as_ptr())) }
}

/// The number of this app's first visible window.
fn window_number() -> Option<u32> {
    unsafe {
        let app: *mut c_void = send(objc_getClass(c"NSApplication".as_ptr()), "sharedApplication");
        let windows: *mut c_void = send(app, "windows");
        let count: usize = send(windows, "count");
        let at: unsafe extern "C" fn(*mut c_void, *mut c_void, usize) -> *mut c_void = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        for i in 0..count {
            let w = at(windows, sel_registerName(c"objectAtIndex:".as_ptr()), i);
            let visible: bool = send(w, "isVisible");
            if visible {
                let n: isize = send(w, "windowNumber");
                return u32::try_from(n).ok();
            }
        }
        None
    }
}

pub fn save(path: &str) -> Result<(), String> {
    let window = window_number().ok_or("no visible window")?;
    let cstr = |s: &str| CString::new(s).map_err(|e| e.to_string());
    unsafe {
        // CGRectNull, kCGWindowListOptionIncludingWindow, kCGWindowImageBoundsIgnoreFraming | kCGWindowImageBestResolution
        let image = CGWindowListCreateImage(Rect { x: f64::INFINITY, y: f64::INFINITY, w: 0.0, h: 0.0 }, 1 << 3, window, 1 | (1 << 3));
        if image.is_null() {
            return Err("the window gave no image".into());
        }
        let (p, png) = (cstr(path)?, cstr("public.png")?);
        let p = CFStringCreateWithCString(std::ptr::null(), p.as_ptr(), UTF8);
        let png = CFStringCreateWithCString(std::ptr::null(), png.as_ptr(), UTF8);
        let url = CFURLCreateWithFileSystemPath(std::ptr::null(), p, 0, 0);
        let dest = CGImageDestinationCreateWithURL(url, png, 1, std::ptr::null());
        let ok = !dest.is_null() && {
            CGImageDestinationAddImage(dest, image, std::ptr::null());
            CGImageDestinationFinalize(dest)
        };
        if !dest.is_null() {
            CFRelease(dest);
        }
        CFRelease(url);
        CFRelease(png);
        CFRelease(p);
        CGImageRelease(image);
        if ok { Ok(()) } else { Err(format!("could not write {path}")) }
    }
}
