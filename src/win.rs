//! The bits of Win32 egui doesn't reach (mac.rs's counterpart): the open dialog (the composer's "Anexar arquivo"), a
//! Ctrl+V watch, because egui-winit drops Ctrl+V when the clipboard holds an image and no text (no event reaches egui
//! at all), and one app per person: a second launch shows the first one's window and quits (a Dock click on macOS).

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject};
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_ALLOWMULTISELECT, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OPENFILENAMEW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetActiveWindow, GetKeyState, VK_CONTROL};
use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW};

/// The open dialog, many files. Modal on the main thread (egui's frame is there).
pub fn pick_files() -> Vec<PathBuf> {
    let mut buf = vec![0u16; 32 * 1024];
    // SAFETY: OPENFILENAMEW is plain data (null pointers, None hook); the fields the dialog needs are set below.
    let mut o: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    o.lStructSize = size_of::<OPENFILENAMEW>() as u32;
    // Owned by our window, so a click on it can't bury the dialog under a window that can't repaint meanwhile.
    // SAFETY: plain Win32 call, no pointers.
    o.hwndOwner = unsafe { GetActiveWindow() };
    o.lpstrFile = buf.as_mut_ptr();
    o.nMaxFile = buf.len() as u32;
    o.Flags = OFN_ALLOWMULTISELECT | OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR;
    // SAFETY: `o` points at `buf`, which outlives the call.
    if unsafe { GetOpenFileNameW(&mut o) } == 0 {
        return vec![];
    }
    selection(&buf)
}

/// The dialog's answer: one full path, or the folder and then each file name; NUL-separated, two NULs at the end.
fn selection(buf: &[u16]) -> Vec<PathBuf> {
    let mut parts = buf.split(|&c| c == 0).take_while(|p| !p.is_empty()).map(|p| PathBuf::from(OsString::from_wide(p)));
    let Some(first) = parts.next() else { return vec![] };
    let rest: Vec<PathBuf> = parts.map(|name| first.join(name)).collect();
    if rest.is_empty() { vec![first] } else { rest }
}

static V_DOWN: AtomicBool = AtomicBool::new(false);

/// Whether Ctrl+V went down since the last call (once a frame). GetKeyState is this thread's key state as of the
/// messages it has read, so the frame the key press wakes sees it.
pub fn take_paste() -> bool {
    // SAFETY: plain Win32 calls, no pointers.
    let down = unsafe { GetKeyState(VK_CONTROL as i32) < 0 && GetKeyState(b'V' as i32) < 0 };
    let was = V_DOWN.swap(down, Ordering::Relaxed);
    down && !was
}

/// The first launch's wake event (a HANDLE), 0 when there is none.
static WAKE: AtomicUsize = AtomicUsize::new(0);

/// Whether deco.chat already runs in this session: then it is told to show its window and this launch should quit.
/// Otherwise this launch keeps the event and `on_wake` listens to it.
pub fn already_running() -> bool {
    let name: Vec<u16> = "Local\\deco.chat-desktop".encode_utf16().chain(Some(0)).collect();
    // SAFETY: `name` is NUL-terminated and outlives the call; null attributes are the defaults.
    let h = unsafe { CreateEventW(std::ptr::null(), 0, 0, name.as_ptr()) };
    if h.is_null() {
        return false; // no event: run without the check
    }
    // SAFETY: plain Win32 calls on the handle just created.
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe { SetEvent(h) };
        return true;
    }
    WAKE.store(h as usize, Ordering::Relaxed);
    false
}

/// Shows the window each time a later launch sets the wake event.
pub fn on_wake(ctx: egui::Context) {
    let h = WAKE.load(Ordering::Relaxed);
    if h == 0 {
        return;
    }
    std::thread::spawn(move || {
        // SAFETY: the handle lives as long as the process (never closed).
        while unsafe { WaitForSingleObject(h as HANDLE, INFINITE) } == WAIT_OBJECT_0 {
            crate::tray::show(&ctx, true);
            ctx.request_repaint();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_selection() {
        let w = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        assert_eq!(selection(&w("C:\\a\\one.png\0\0")), [PathBuf::from("C:\\a\\one.png")]);
        assert_eq!(selection(&w("C:\\a\0one.png\0two.pdf\0\0")), [PathBuf::from("C:\\a\\one.png"), PathBuf::from("C:\\a\\two.pdf")]);
        assert!(selection(&w("\0\0")).is_empty());
    }
}

/// Settings → Accessibility → Visual effects → "Animation effects" off: the web's `prefers-reduced-motion`.
pub fn reduce_motion() -> bool {
    let mut on: BOOL = 1;
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL to the pointer given; `on` lives across the call.
    let ok = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&mut on as *mut BOOL).cast(), 0) };
    ok != 0 && on == 0
}
