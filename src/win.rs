//! The bits of Win32 egui doesn't reach (mac.rs's counterpart): the open dialog (the composer's "Anexar arquivo"), a
//! Ctrl+V watch, because egui-winit drops Ctrl+V when the clipboard holds an image and no text (no event reaches egui
//! at all), and one app per person: a second launch shows the first one's window and quits (a Dock click on macOS).
//! Also the taskbar button's number (ITaskbarList3::SetOverlayIcon, mac.rs `dock_badge`'s counterpart).

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use windows_sys::core::BOOL;
use windows_sys::core::{GUID, HRESULT};
use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, WAIT_OBJECT_0};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS, DeleteObject,
};
use windows_sys::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx};
use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
use windows_sys::Win32::System::Threading::{CreateEventW, GetCurrentProcessId, INFINITE, SetEvent, WaitForSingleObject};
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_ALLOWMULTISELECT, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OPENFILENAMEW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetActiveWindow, GetKeyState, VK_CONTROL};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, DestroyIcon, GetForegroundWindow, GetSystemMetrics, GetWindowThreadProcessId, HICON, ICONINFO,
    MB_ICONASTERISK, SM_CXSMICON, SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
};

/// The tray icon at `icon` (physical pixels) with the work area and the scale of the monitor it is on.
pub fn taskbar_anchor(icon: egui::Rect) -> Option<crate::panel::TaskbarAnchor> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows_sys::Win32::UI::WindowsAndMessaging::USER_DEFAULT_SCREEN_DPI;

    let point = POINT { x: icon.center().x as i32, y: icon.center().y as i32 };
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let (mut dpi_x, mut dpi_y) = (0, 0);
    // SAFETY: Win32 writes to the initialized monitor info and DPI outputs.
    unsafe {
        let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
        if monitor.is_null()
            || GetMonitorInfoW(monitor, &mut info) == 0
            || GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) < 0
            || dpi_x == 0
        {
            return None;
        }
    }
    let work = info.rcWork;
    Some(crate::panel::TaskbarAnchor {
        icon,
        work: egui::Rect::from_min_max(
            egui::pos2(work.left as f32, work.top as f32),
            egui::pos2(work.right as f32, work.bottom as f32),
        ),
        scale: dpi_x as f32 / USER_DEFAULT_SCREEN_DPI as f32,
    })
}

/// The panel's window, by its title, among those of the calling (UI) thread; hidden or not. None before it is made.
fn panel_window() -> Option<HWND> {
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumThreadWindows, GetWindowTextW};

    unsafe extern "system" fn visit(w: HWND, out: isize) -> BOOL {
        let mut title = [0u16; 64];
        // SAFETY: `title` is writable, and `out` points to the caller's local HWND.
        unsafe {
            let n = GetWindowTextW(w, title.as_mut_ptr(), title.len() as i32);
            if !title[..n as usize].iter().copied().eq(crate::panel::TITLE.encode_utf16()) {
                return 1;
            }
            *(out as *mut HWND) = w;
        }
        0
    }
    let mut w: HWND = std::ptr::null_mut();
    // SAFETY: the enumeration is synchronous, so `w` outlives it.
    unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(visit), (&raw mut w) as isize) };
    (!w.is_null()).then_some(w)
}

/// Puts the panel's window at `to` (physical pixels), unless it is there. Not egui's OuterPosition and InnerSize: those
/// are in points of the monitor the window is still on, wrong on the way to one with another scale.
pub fn place_panel(to: egui::Rect) {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowRect, SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER};

    let Some(w) = panel_window() else { return };
    let [x, y, width, height] = [to.left(), to.top(), to.width(), to.height()].map(|v| v.round() as i32);
    let mut now = RECT::default();
    // SAFETY: the window belongs to this thread and `now` is writable.
    unsafe {
        let known = GetWindowRect(w, &mut now) != 0;
        if !known || [now.left, now.top, now.right - now.left, now.bottom - now.top] != [x, y, width, height] {
            SetWindowPos(w, std::ptr::null_mut(), x, y, width, height, SWP_NOACTIVATE | SWP_NOZORDER);
        }
    }
}

/// egui-winit enables the native shadow on frameless Windows viewports even with
/// has_shadow(false). The panel paints its own shadow, so keep its entire window client-side.
pub fn install_panel_frame_handler() {
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WM_NCCALCSIZE,
        WM_NCDESTROY,
    };

    // One panel per UI thread, hidden between clicks. A recreated window needs its own handler.
    thread_local! { static INSTALLED: Cell<bool> = const { Cell::new(false) }; }
    // Every draw retries until it works; this only keeps the log to one line per window.
    thread_local! { static LOGGED: Cell<HWND> = const { Cell::new(std::ptr::null_mut()) }; }
    if INSTALLED.get() {
        return;
    }

    unsafe extern "system" fn frame(w: HWND, msg: u32, wp: usize, lp: isize, id: usize, _: usize) -> isize {
        if msg == WM_NCCALCSIZE && wp != 0 {
            return 0;
        }
        // SAFETY: the subclass is attached to this HWND until its destruction.
        unsafe {
            if msg == WM_NCDESTROY {
                INSTALLED.set(false);
                RemoveWindowSubclass(w, Some(frame), id);
            }
            DefSubclassProc(w, msg, wp, lp)
        }
    }

    let Some(w) = panel_window() else { return };
    // SAFETY: the window belongs to this thread, and `frame` lives as long as the program.
    unsafe {
        let flags = SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER;
        let tried = LOGGED.with(|logged| {
            attach_frame(
                w,
                logged,
                || SetWindowSubclass(w, Some(frame), 0, 0) != 0,
                || match SetWindowPos(w, std::ptr::null_mut(), 0, 0, 0, 0, flags) {
                    0 => Err(std::io::Error::last_os_error()),
                    _ => Ok(()),
                },
                || {
                    RemoveWindowSubclass(w, Some(frame), 0);
                },
            )
        });
        match tried {
            Ok(()) => INSTALLED.set(true),
            Err(Some(why)) => eprintln!("panel: {why}"),
            Err(None) => {}
        }
    }
}

/// One try at the panel's frame handler. The subclass goes on first (SWP_FRAMECHANGED sends the WM_NCCALCSIZE it
/// answers) and comes off when the frame change fails, so the next draw starts over. `Err` carries what to log: the
/// first failure of a window only (`logged`).
fn attach_frame(
    w: HWND,
    logged: &Cell<HWND>,
    subclass: impl FnOnce() -> bool,
    reframe: impl FnOnce() -> std::io::Result<()>,
    remove: impl FnOnce(),
) -> Result<(), Option<String>> {
    let why = if !subclass() {
        "SetWindowSubclass failed".to_string()
    } else if let Err(error) = reframe() {
        remove();
        format!("SetWindowPos failed: {error}")
    } else {
        logged.set(std::ptr::null_mut());
        return Ok(());
    };
    Err((logged.replace(w) != w).then_some(why))
}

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

/// Whether Ctrl+V went down since the last call (once a frame) while deco.chat is the foreground app. GetKeyState is
/// this thread's key state as of the messages it has read, so the frame the key press wakes sees it; it also sees a
/// Ctrl+V typed in Discord or WhatsApp while a repaint runs here, hence the foreground check (mac.rs's local monitor
/// only hears the app's own keys).
pub fn take_paste() -> bool {
    // SAFETY: plain Win32 calls, no pointers.
    let down = unsafe { GetKeyState(VK_CONTROL as i32) < 0 && GetKeyState(b'V' as i32) < 0 };
    let was = V_DOWN.swap(down, Ordering::Relaxed);
    down && !was && foreground_is_ours()
}

/// Whether the foreground window is one of this process's (the main window or a popout).
fn foreground_is_ours() -> bool {
    let mut pid = 0u32;
    // SAFETY: GetWindowThreadProcessId writes one u32 to `pid`, which lives across the call; a null HWND writes nothing.
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut pid) };
    // SAFETY: plain Win32 call, no pointers.
    pid == unsafe { GetCurrentProcessId() }
}

/// The first launch's wake event (a HANDLE), 0 when there is none.
static WAKE: AtomicUsize = AtomicUsize::new(0);

/// Whether deco.chat already runs in this session: then it is told to show its window (on `link`, this launch's
/// `decochat://` argument) and this launch should quit. Otherwise this launch keeps the event and `on_wake` listens to it.
pub fn already_running(link: Option<&str>) -> bool {
    let name: Vec<u16> = "Local\\deco.chat-desktop".encode_utf16().chain(Some(0)).collect();
    // SAFETY: `name` is NUL-terminated and outlives the call; null attributes are the defaults.
    let h = unsafe { CreateEventW(std::ptr::null(), 0, 0, name.as_ptr()) };
    if h.is_null() {
        return false; // no event: run without the check
    }
    // SAFETY: plain Win32 calls on the handle just created.
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        // the event carries nothing: the link waits in a file of the person's own for the first launch to take
        if let (Some(link), Some(path)) = (link, handoff()) {
            let _ = std::fs::create_dir_all(path.parent().unwrap_or(&path)).and_then(|_| std::fs::write(&path, link));
        }
        unsafe { SetEvent(h) };
        return true;
    }
    WAKE.store(h as usize, Ordering::Relaxed);
    // a link left for an app that was quitting: never read, it would open on the next plain launch's wake
    let _ = handoff().map(std::fs::remove_file);
    false
}

/// Where a later launch leaves its `decochat://` link (%APPDATA%\deco-chat-desktop, beside the session).
fn handoff() -> Option<PathBuf> {
    Some(dirs::data_dir()?.join("deco-chat-desktop").join("open-link"))
}

/// Shows the window each time a later launch sets the wake event, on the link it left (`applinks::from_scheme` checks
/// it again: the file is only the person's, but its words are still a URL from outside).
pub fn on_wake(ctx: egui::Context) {
    let h = WAKE.load(Ordering::Relaxed);
    if h == 0 {
        return;
    }
    std::thread::spawn(move || {
        // SAFETY: the handle lives as long as the process (never closed).
        while unsafe { WaitForSingleObject(h as HANDLE, INFINITE) } == WAIT_OBJECT_0 {
            // moved aside before it is read, so a link written meanwhile waits for its own wake instead of being deleted
            let left = handoff().and_then(|p| {
                let taken = p.with_extension("taken");
                std::fs::rename(&p, &taken).ok()?;
                let s = std::fs::read_to_string(&taken).ok();
                let _ = std::fs::remove_file(&taken);
                s
            });
            if let Some(link) = left.as_deref().and_then(|s| crate::applinks::from_scheme(s.trim())) {
                crate::applinks::opened(link);
            }
            crate::tray::show(&ctx, true);
            ctx.request_repaint();
        }
    });
}

/// The chime (notify.rs): the sound scheme's Asterisk, played without waiting (it says nothing when sounds are off).
#[cfg_attr(test, allow(dead_code))]
pub fn chime() {
    // SAFETY: plain Win32 call, no pointers.
    unsafe { MessageBeep(MB_ICONASTERISK) };
}

/// Settings → Accessibility → Visual effects → "Animation effects" off: the web's `prefers-reduced-motion`.
pub fn reduce_motion() -> bool {
    let mut on: BOOL = 1;
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL to the pointer given; `on` lives across the call.
    let ok = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&mut on as *mut BOOL).cast(), 0) };
    ok != 0 && on == 0
}

/// ITaskbarList3's vtable up to SetOverlayIcon (windows-sys has the CLSID but no COM interfaces): IUnknown, then
/// ITaskbarList (HrInit, AddTab, DeleteTab, ActivateTab, SetActiveAlt), ITaskbarList2 (MarkFullscreenWindow) and
/// ITaskbarList3's first nine (SetProgressValue … ThumbBarSetImageList); SetOverlayIcon is slot 18.
#[repr(C)]
struct TaskbarVtbl {
    _unknown: [usize; 3],
    hr_init: unsafe extern "system" fn(*mut Taskbar) -> HRESULT,
    _before_overlay: [usize; 14],
    set_overlay_icon: unsafe extern "system" fn(*mut Taskbar, HWND, HICON, *const u16) -> HRESULT,
}

#[repr(C)]
struct Taskbar {
    vtbl: *const TaskbarVtbl,
}

const CLSID_TASKBARLIST: GUID = GUID::from_u128(0x56fdf344_fd6d_11d0_958a_006097c9a090);
const IID_ITASKBARLIST3: GUID = GUID::from_u128(0xea1afb91_9e28_4b86_90e9_9e9f8a5eefaf);

thread_local! {
    /// The main window (remember_window), the taskbar object (made on first use, kept for the process) and the label
    /// asked for before the window was known. egui's thread only.
    static WINDOW: Cell<HWND> = const { Cell::new(std::ptr::null_mut()) };
    static TASKBAR: Cell<*mut Taskbar> = const { Cell::new(std::ptr::null_mut()) };
    static LABEL: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The main window's HWND, from the root viewport's frame (once a frame; cheap). A first or new window gets the label.
pub fn remember_window(frame: &eframe::Frame) {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(h) = frame.window_handle() else { return };
    let RawWindowHandle::Win32(h) = h.as_raw() else { return };
    let hwnd = h.hwnd.get() as HWND;
    if WINDOW.replace(hwnd) != hwnd {
        LABEL.with_borrow(|l| overlay(hwnd, l.as_deref()));
    }
}

/// The taskbar button's number (notify.rs decides, only when it changes): the web's Badging API, which on Windows is
/// this overlay (web notifications/appBadge.ts). None takes it off.
#[cfg_attr(test, allow(dead_code))]
pub fn taskbar_badge(label: Option<&str>) {
    LABEL.set(label.map(str::to_string));
    let hwnd = WINDOW.get();
    if !hwnd.is_null() {
        overlay(hwnd, label);
    }
}

fn overlay(hwnd: HWND, label: Option<&str>) {
    let tb = taskbar();
    if tb.is_null() {
        return;
    }
    let icon = label.map_or(std::ptr::null_mut(), overlay_icon);
    let words: Vec<u16> = label.unwrap_or("").encode_utf16().chain(Some(0)).collect();
    // SAFETY: `tb` is a live ITaskbarList3 (taskbar(), never released); `words` is NUL-terminated and outlives the
    // call; the taskbar keeps its own copy of the icon, so ours is destroyed right after.
    unsafe {
        ((*(*tb).vtbl).set_overlay_icon)(tb, hwnd, icon, words.as_ptr());
        if !icon.is_null() {
            DestroyIcon(icon);
        }
    }
}

/// The TaskbarList object, made once (null when COM or the shell refuses: then no number, as before).
fn taskbar() -> *mut Taskbar {
    if !TASKBAR.get().is_null() {
        return TASKBAR.get();
    }
    let mut p: *mut core::ffi::c_void = std::ptr::null_mut();
    // SAFETY: COM on this thread (S_FALSE / RPC_E_CHANGED_MODE when winit set it up already: fine either way);
    // CoCreateInstance writes one interface pointer to `p`; HrInit is the first call the object wants.
    unsafe {
        CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        if CoCreateInstance(&CLSID_TASKBARLIST, std::ptr::null_mut(), CLSCTX_INPROC_SERVER, &IID_ITASKBARLIST3, &mut p) < 0 || p.is_null() {
            return std::ptr::null_mut();
        }
        let tb = p as *mut Taskbar;
        ((*(*tb).vtbl).hr_init)(tb);
        TASKBAR.set(tb);
        tb
    }
}

/// notify.rs `overlay_pixels` as an HICON at the small icon's size (16 at 100 %, more on a scaled screen).
fn overlay_icon(label: &str) -> HICON {
    // SAFETY: plain Win32 call, no pointers.
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 64) as u32;
    let px = crate::notify::overlay_pixels(label, size);
    // SAFETY: BITMAPINFO is plain data; a top-down 32-bit DIB of size x size, whose bits we fill from `px` (same
    // length); the mask is all zeros (the color's alpha decides); both bitmaps are deleted once the icon has them.
    unsafe {
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size as i32,
            biHeight: -(size as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..std::mem::zeroed()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let color = CreateDIBSection(std::ptr::null_mut(), &bi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        if color.is_null() || bits.is_null() {
            return std::ptr::null_mut();
        }
        std::ptr::copy_nonoverlapping(px.as_ptr(), bits as *mut u32, px.len());
        let zeros = vec![0u8; (size as usize).div_ceil(16) * 2 * size as usize];
        let mask = CreateBitmap(size as i32, size as i32, 1, 1, zeros.as_ptr().cast());
        let info = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&info);
        DeleteObject(color);
        DeleteObject(mask);
        icon
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A window handle to compare, never dereferenced.
    fn window(n: usize) -> HWND {
        std::ptr::without_provenance_mut(n)
    }

    fn refused() -> std::io::Result<()> {
        Err(std::io::Error::other("refused"))
    }

    #[test]
    fn the_anchor_has_the_icons_monitor() {
        let icon = egui::Rect::from_min_size(egui::pos2(100.0, 100.0), egui::vec2(24.0, 24.0));
        let anchor = taskbar_anchor(icon).expect("a monitor");
        assert_eq!(anchor.icon, icon);
        assert!(anchor.scale >= 1.0, "{}", anchor.scale);
        assert!(anchor.work.is_positive());
    }

    #[test]
    fn a_failed_subclass_is_tried_again_and_logged_once() {
        let logged = Cell::new(std::ptr::null_mut());
        let reframe = || -> std::io::Result<()> { panic!("no frame change without the subclass") };
        let remove = || panic!("nothing to remove");
        let first = attach_frame(window(1), &logged, || false, reframe, remove);
        assert_eq!(first, Err(Some("SetWindowSubclass failed".to_string())));

        let mut tried = false;
        let second = attach_frame(window(1), &logged, || { tried = true; false }, reframe, remove);
        assert!(tried);
        assert_eq!(second, Err(None));

        assert_eq!(attach_frame(window(1), &logged, || true, || Ok(()), remove), Ok(()));
    }

    #[test]
    fn a_failed_frame_change_takes_the_subclass_off_and_is_tried_again() {
        let logged = Cell::new(std::ptr::null_mut());
        let mut removed = 0;
        let first = attach_frame(window(1), &logged, || true, refused, || removed += 1);
        assert_eq!(first, Err(Some("SetWindowPos failed: refused".to_string())));
        assert_eq!(attach_frame(window(1), &logged, || true, refused, || removed += 1), Err(None));
        assert_eq!(removed, 2);

        assert_eq!(attach_frame(window(1), &logged, || true, || Ok(()), || removed += 1), Ok(()));
        assert_eq!(removed, 2);
    }

    #[test]
    fn another_window_or_a_failure_after_success_is_logged_again() {
        let logged = Cell::new(std::ptr::null_mut());
        let fail = |w| attach_frame(window(w), &logged, || false, || Ok(()), || {});
        assert!(matches!(fail(1), Err(Some(_))));
        assert!(matches!(fail(2), Err(Some(_))));
        assert_eq!(attach_frame(window(2), &logged, || true, || Ok(()), || {}), Ok(()));
        assert!(matches!(fail(2), Err(Some(_))));
    }
}
