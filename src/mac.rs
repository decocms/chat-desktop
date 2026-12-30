//! The bits of AppKit egui doesn't reach: the native open panel (the composer's "Anexar arquivo"), a ⌘V watch,
//! because egui-winit drops ⌘V when the clipboard holds an image and no text (no event reaches egui at all), and the
//! notification outputs notify.rs decides on: the Dock badge, the chime (AudioServices) and banners (UNUserNotificationCenter).

use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSWindowButton, NSWorkspace};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

static PASTED: AtomicBool = AtomicBool::new(false);

/// NSOpenPanel, many files, no folders. Runs modally on the main thread (egui's frame is there).
pub fn pick_files() -> Vec<PathBuf> {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSModalResponseOK, NSOpenPanel};
    let Some(mtm) = MainThreadMarker::new() else { return vec![] };
    let panel = NSOpenPanel::openPanel(mtm);
    panel.setAllowsMultipleSelection(true);
    panel.setCanChooseDirectories(false);
    panel.setCanChooseFiles(true);
    if panel.runModal() != NSModalResponseOK {
        return vec![];
    }
    panel.URLs().iter().filter_map(|u| u.path()).map(|p| PathBuf::from(p.to_string())).collect()
}

/// Watches key-downs in this app for ⌘V (the event still goes on to winit). Install once, on the main thread.
pub fn watch_paste() {
    use block2::RcBlock;
    use objc2_app_kit::{NSEvent, NSEventMask, NSEventModifierFlags};
    use std::ptr::NonNull;
    let block = RcBlock::new(|e: NonNull<NSEvent>| -> *mut NSEvent {
        let ev = unsafe { e.as_ref() };
        let cmd = ev.modifierFlags().contains(NSEventModifierFlags::Command);
        if cmd && ev.charactersIgnoringModifiers().is_some_and(|c| c.to_string().eq_ignore_ascii_case("v")) {
            PASTED.store(true, Ordering::Relaxed);
        }
        e.as_ptr()
    });
    // SAFETY: the block returns the event it was given (a valid pointer); the monitor lives for the whole app.
    let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &block) };
    std::mem::forget(monitor);
}

/// Whether ⌘V was pressed since the last call.
pub fn take_paste() -> bool {
    PASTED.swap(false, Ordering::Relaxed)
}

/// Hands freed malloc pages back to the system (decodes leave tens of MB freed but still counted). Cheap; every 15 s.
pub fn release_free_memory() {
    unsafe extern "C" {
        fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
    }
    // SAFETY: a libSystem call; a null zone means all zones, goal 0 means as much as possible.
    unsafe {
        malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
    }
}

// ---- notifications: notify.rs decides, these only draw and post ----

/// The Dock icon's badge: a number, or None to take it off. Main thread only (no-op elsewhere).
pub fn dock_badge(label: Option<&str>) {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;
    use objc2_foundation::NSString;
    let Some(mtm) = MainThreadMarker::new() else { return };
    let label = label.map(NSString::from_str);
    NSApplication::sharedApplication(mtm).dockTile().setBadgeLabel(label.as_deref());
}

/// What the Dock shows now (the demo run prints it).
pub fn dock_badge_label() -> Option<String> {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;
    let mtm = MainThreadMarker::new()?;
    NSApplication::sharedApplication(mtm).dockTile().badgeLabel().map(|l| l.to_string())
}

/// A system sound by name (/System/Library/Sounds/<name>.aiff): the in-app chime. Played by the system's sound server
/// (AudioServicesPlaySystemSound), not in this process: NSSound opened the audio here, and on macOS 26 that made
/// coreaudiod ask for the microphone in the app's name (with Info.plist's NSMicrophoneUsageDescription: the TCC
/// prompt, the main thread held until it was answered, then the chime). Fire and forget, never blocks.
pub fn play_sound(name: &str) {
    if let Some(id) = sound_id(name) {
        unsafe { AudioServicesPlaySystemSound(id) }
    }
}

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AudioServicesCreateSystemSoundID(url: *const std::ffi::c_void, out: *mut u32) -> i32;
    fn AudioServicesPlaySystemSound(id: u32);
}

/// The sound's id, made once per name (kept for the app's life).
fn sound_id(name: &str) -> Option<u32> {
    use objc2_foundation::{NSString, NSURL};
    static IDS: std::sync::Mutex<Vec<(String, u32)>> = std::sync::Mutex::new(Vec::new());
    let mut ids = IDS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, id)) = ids.iter().find(|(n, _)| n == name) {
        return Some(*id);
    }
    let path = format!("/System/Library/Sounds/{name}.aiff");
    if !std::path::Path::new(&path).exists() {
        return None;
    }
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path));
    let mut id = 0;
    // NSURL is toll-free bridged to CFURLRef
    let status = unsafe { AudioServicesCreateSystemSoundID(objc2::rc::Retained::as_ptr(&url).cast(), &mut id) };
    (status == 0).then(|| ids.push((name.to_string(), id)))?;
    Some(id)
}

/// One banner. `id` names it in Notification Center (a newer one with the same id replaces it, like the web push's
/// tag) and comes back from `take_clicks`; `group` stacks a room's banners together.
pub struct Banner {
    pub id: String,
    pub group: String,
    pub title: String,
    pub body: String,
    pub sound: bool,
}

/// Permission: 0 not asked yet, 1 asking, 2 allowed, 3 refused (System Settings → Notifications changes it; the next
/// launch asks again and macOS answers without a dialog).
static AUTH: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
/// Banners waiting for the permission's answer.
static QUEUE: std::sync::Mutex<Vec<Banner>> = std::sync::Mutex::new(vec![]);
/// Ids of the banners clicked since the last `take_clicks`.
static CLICKS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(vec![]);
/// Wakes the UI when a banner is clicked (the delegate runs outside egui's frame).
static WAKE: std::sync::OnceLock<egui::Context> = std::sync::OnceLock::new();

/// The banner tray.rs posts the first time it installs the deco look for the Herdr app; its click switches Herdr to it.
pub const HERDR_LOOK: &str = "herdr-look";

/// `herdr-app do layout.switch --name deco` (the Herdr app's own command; it is the app's binary): the first one found.
fn herdr_use_deco() {
    let home = std::env::var("HOME").unwrap_or_default();
    let bins = [format!("{home}/.local/bin/herdr-app"), "/opt/homebrew/bin/herdr-app".into(), "/usr/local/bin/herdr-app".into(),
                "/Applications/Herdr.app/Contents/MacOS/Herdr".into(), format!("{home}/Applications/Herdr.app/Contents/MacOS/Herdr")];
    match bins.iter().find(|b| std::path::Path::new(b).exists()) {
        Some(b) => {
            let r = std::process::Command::new(b).args(["do", "layout.switch", "--name", "deco"]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
            eprintln!("herdr: switch to the deco layout: {}", if r.is_ok() { "asked" } else { "failed" });
        }
        None => eprintln!("herdr: no herdr-app to switch the layout"),
    }
}

/// Banners need a bundle with an id (`scripts/bundle.sh`): outside one (`cargo run`) UNUserNotificationCenter throws
/// an Objective-C exception, which would abort the app.
pub fn banners_supported() -> bool {
    objc2_foundation::NSBundle::mainBundle().bundleIdentifier().is_some()
}

mod delegate {
    use objc2::rc::Retained;
    use objc2::runtime::NSObject;
    use objc2::{AllocAnyThread, define_class, msg_send};
    use objc2_foundation::NSObjectProtocol;
    use objc2_user_notifications::{UNNotification, UNNotificationPresentationOptions, UNNotificationResponse, UNUserNotificationCenter, UNUserNotificationCenterDelegate};

    define_class!(
        // SAFETY: NSObject has no subclassing requirements and this class has no Drop.
        #[unsafe(super(NSObject))]
        #[name = "DecoChatNotificationDelegate"]
        pub struct Delegate;

        unsafe impl NSObjectProtocol for Delegate {}

        unsafe impl UNUserNotificationCenterDelegate for Delegate {
            /// The app is frontmost: show it anyway (notify.rs only posts what should be seen).
            #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
            fn will_present(&self, _center: &UNUserNotificationCenter, _n: &UNNotification, done: &block2::DynBlock<dyn Fn(UNNotificationPresentationOptions)>) {
                done.call((UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List | UNNotificationPresentationOptions::Sound,));
            }

            /// A click: macOS brings the app forward; the frame opens the room (notify.rs `clicked`).
            #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
            fn did_receive(&self, _center: &UNUserNotificationCenter, response: &UNNotificationResponse, done: &block2::DynBlock<dyn Fn()>) {
                let id = response.notification().request().identifier().to_string();
                if id == super::HERDR_LOOK {
                    super::herdr_use_deco();
                    done.call(());
                    return;
                }
                super::CLICKS.lock().unwrap_or_else(|e| e.into_inner()).push(id);
                if let Some(ctx) = super::WAKE.get() {
                    ctx.request_repaint();
                }
                done.call(());
            }
        }
    );

    impl Delegate {
        pub fn new() -> Retained<Self> {
            let this = Self::alloc().set_ivars(());
            // SAFETY: NSObject's init on a freshly allocated object.
            unsafe { msg_send![super(this), init] }
        }
    }
}

/// Hooks banner clicks (once, at start; a click that launched the app arrives right after). No-op outside a bundle.
pub fn notifications_start(ctx: &egui::Context) {
    use objc2::runtime::ProtocolObject;
    use objc2_user_notifications::UNUserNotificationCenter;
    if !banners_supported() || WAKE.set(ctx.clone()).is_err() {
        return;
    }
    let d = delegate::Delegate::new();
    UNUserNotificationCenter::currentNotificationCenter().setDelegate(Some(ProtocolObject::from_ref(&*d)));
    std::mem::forget(d); // the center holds its delegate weakly: this one lives as long as the app    read_permission();
}

/// The permission as macOS has it now, without asking (no dialog): a refusal shows its help in the account menu
/// (notify.rs `prefs_ui`, web NotifyOffer's "Bloqueadas no navegador") before any banner was tried. Read at start and
/// when that menu opens (System Settings may have changed it).
pub fn read_permission() {
    use block2::RcBlock;
    use objc2_user_notifications::{UNAuthorizationStatus, UNNotificationSettings, UNUserNotificationCenter};
    use std::sync::atomic::Ordering;
    if !banners_supported() {
        return;
    }
    let answer = RcBlock::new(|settings: std::ptr::NonNull<UNNotificationSettings>| {
        // SAFETY: the center passes a valid settings object for the block's call.
        let status = unsafe { settings.as_ref() }.authorizationStatus();
        if status == UNAuthorizationStatus::Denied {
            AUTH.store(3, Ordering::Release);
        } else if status == UNAuthorizationStatus::NotDetermined {
            // never asked (or reset): the next banner asks
            let _ = AUTH.compare_exchange(3, 0, Ordering::AcqRel, Ordering::Acquire);
        } else {
            // allowed now (also after a refusal turned on in System Settings): what waits for the answer goes out
            if AUTH.swap(2, Ordering::AcqRel) == 1 {
                std::mem::take(&mut *QUEUE.lock().unwrap_or_else(|e| e.into_inner())).iter().for_each(post);
            }
        }
        if let Some(ctx) = WAKE.get() {
            ctx.request_repaint();
        }
    });
    UNUserNotificationCenter::currentNotificationCenter().getNotificationSettingsWithCompletionHandler(&answer);
}

/// macOS refused this app's banners (its "Não permitir", or deco.chat's Notifications off in System Settings).
pub fn banners_refused() -> bool {
    AUTH.load(std::sync::atomic::Ordering::Acquire) == 3
}

/// "Como permitir": System Settings on deco.chat's Notifications pane (the list of apps on an older macOS).
pub fn open_notification_settings() {
    let id = objc2_foundation::NSBundle::mainBundle().bundleIdentifier().map(|i| i.to_string()).unwrap_or_default();
    let url = format!("x-apple.systempreferences:com.apple.Notifications-Settings.extension?id={id}");
    let _ = std::process::Command::new("open").arg(url).spawn();
}

/// Posts a banner; the first one asks for permission (macOS asks once per app, then answers at once).
pub fn banner(b: Banner) {
    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_foundation::NSError;
    use objc2_user_notifications::{UNAuthorizationOptions, UNUserNotificationCenter};
    use std::sync::atomic::Ordering;
    if !banners_supported() {
        return;
    }
    match AUTH.load(Ordering::Acquire) {
        2 => return post(&b),
        3 => return,
        _ => QUEUE.lock().unwrap_or_else(|e| e.into_inner()).push(b),
    }
    if AUTH.compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire).is_err() {
        return; // already asking: the answer posts the queue
    }
    let answer = RcBlock::new(|ok: Bool, _err: *mut NSError| {
        AUTH.store(if ok.as_bool() { 2 } else { 3 }, Ordering::Release);
        let queued = std::mem::take(&mut *QUEUE.lock().unwrap_or_else(|e| e.into_inner()));
        if ok.as_bool() {
            queued.iter().for_each(post);
        } else {
            eprintln!("notify: banners not allowed (System Settings → Notifications → deco.chat)");
        }
    });
    let options = UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound | UNAuthorizationOptions::Badge;
    UNUserNotificationCenter::currentNotificationCenter().requestAuthorizationWithOptions_completionHandler(options, &answer);
}

fn post(b: &Banner) {
    use objc2_foundation::NSString;
    use objc2_user_notifications::{UNMutableNotificationContent, UNNotificationRequest, UNNotificationSound, UNUserNotificationCenter};
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(&b.title));
    content.setBody(&NSString::from_str(&b.body));
    content.setThreadIdentifier(&NSString::from_str(&b.group));
    if b.sound {
        content.setSound(Some(&UNNotificationSound::defaultSound()));
    }
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&NSString::from_str(&b.id), &content, None);
    UNUserNotificationCenter::currentNotificationCenter().addNotificationRequest_withCompletionHandler(&request, None);
}

/// The ids of the banners clicked since the last call.
pub fn take_clicks() -> Vec<String> {
    std::mem::take(&mut *CLICKS.lock().unwrap_or_else(|e| e.into_inner()))
}

// ---- the menu bar mode (tray.rs): Dock icon on/off, and the reopen event ----

// Hiding and showing go through the app (⌘H's hide/unhide), not only the window: in an app that is not active (a
// scripted run; at login) ordering the window out or in alone was not what the window server showed (its window list
// kept an ordered-out window on screen, or an ordered-in one off it), while hide/unhide matched it every time.

/// Shows the window and its Dock icon (activation policy Regular). `activate` brings the app forward too (a person
/// asked to open it); scripted runs never do.
pub fn show_window(activate: bool) {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
    let Some(mtm) = MainThreadMarker::new() else { return };
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    for w in app.windows().iter().filter(|w| is_main(w)) {
        w.setAlphaValue(1.0); // see `window_alpha`
        w.orderFrontRegardless(); // eframe's window (status bar items can't become main)
        if activate {
            w.makeKeyAndOrderFront(None);
        }
    }
    app.unhideWithoutActivation();
    if activate {
        #[allow(deprecated)] // `activate` is macOS 14+; this one works everywhere and still does it
        app.activateIgnoringOtherApps(true);
    }
}

/// eframe's main window: not the menu bar panel (panel.rs, told by its title); status bar items can't become main.
fn is_main(w: &objc2_app_kit::NSWindow) -> bool {
    w.canBecomeMainWindow() && w.title().to_string() != crate::panel::TITLE
}

/// The menu bar panel opens: the app comes forward so the panel takes the keyboard (and a click elsewhere takes it
/// away: the panel closes). A main window hidden in the menu bar stays hidden: ordered out before the app unhides.
/// The panel joins every Space and full-screen apps, like a menu.
pub fn reveal_panel() {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSWindowCollectionBehavior};
    let Some(mtm) = MainThreadMarker::new() else { return };
    let app = NSApplication::sharedApplication(mtm);
    for w in app.windows().iter().filter(|w| w.title().to_string() == crate::panel::TITLE) {
        w.setCollectionBehavior(NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::FullScreenAuxiliary | NSWindowCollectionBehavior::Transient);
    }
    if app.isHidden() {
        for w in app.windows().iter().filter(|w| is_main(w)) {
            w.orderOut(None);
        }
        app.unhideWithoutActivation();
    }
    #[allow(deprecated)] // see show_window
    app.activateIgnoringOtherApps(true);
}

/// Whether the main window is on screen (the app not hidden, the window not ordered out).
pub fn main_visible() -> bool {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;
    let Some(mtm) = MainThreadMarker::new() else { return true };
    let app = NSApplication::sharedApplication(mtm);
    !app.isHidden() && app.windows().iter().any(|w| is_main(&w) && w.isVisible())
}

/// Hides the window and its Dock icon (Accessory: the menu bar icon stays): the app hides, as with ⌘H. Opening it
/// again (Finder, Dock, a notification) unhides it, as any hidden app.
pub fn hide_window() {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;
    let Some(mtm) = MainThreadMarker::new() else { return };
    NSApplication::sharedApplication(mtm).hide(None);
    set_accessory();
}

/// The app's windows, right before eframe drops them (a real quit: "Reiniciar" of an update, "Sair"). winit closes a
/// window with its view still the first responder, and AppKit can then throw an NSRangeException ("Cannot remove an
/// observer … nextResponder") in the next display cycle, which ends the app with a crash report: emilk/egui#8717
/// (macOS 27.0), rust-windowing/winit#4764 (Macs with a Touch Bar; these are its steps). Remove it once our winit has
/// that fix.
pub fn before_close() {
    use objc2::runtime::AnyClass;
    use objc2::{MainThreadMarker, msg_send};
    use objc2_app_kit::NSApplication;
    let Some(mtm) = MainThreadMarker::new() else { return };
    for w in NSApplication::sharedApplication(mtm).windows().iter() {
        // only winit's windows (this one, the menu bar panel): the menu bar icon's window is AppKit's. Not an exact name:
        // winit observes its windows, and AppKit then calls their class NSKVONotifying_WinitWindow
        if !w.class().name().to_string_lossy().contains("WinitWindow") {
            continue;
        }
        w.makeFirstResponder(None);
        w.orderOut(None);
    }
    if let Some(transaction) = AnyClass::get(c"CATransaction") {
        // SAFETY: `+[CATransaction flush]` takes nothing and returns nothing; this is the main thread.
        let () = unsafe { msg_send![transaction, flush] };
    }
}

/// Started hidden: eframe shows its window once the first frame is painted, before the app can hide; at alpha 0 that
/// one frame shows nothing. `show_window` sets it back to 1.
pub fn window_alpha(alpha: f64) {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;
    let Some(mtm) = MainThreadMarker::new() else { return };
    for w in NSApplication::sharedApplication(mtm).windows().iter().filter(|w| is_main(w)) {
        w.setAlphaValue(alpha);
    }
}

/// No Dock icon (the menu bar icon stays).
pub fn set_accessory() {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
    let Some(mtm) = MainThreadMarker::new() else { return };
    NSApplication::sharedApplication(mtm).setActivationPolicy(NSApplicationActivationPolicy::Accessory);
}

static REOPEN: AtomicBool = AtomicBool::new(false);
static REOPEN_WAKE: std::sync::OnceLock<egui::Context> = std::sync::OnceLock::new();

/// Opening the app again while it runs (Dock, Finder, Spotlight, `open`) sends it a reopen event. winit's
/// application delegate has no `applicationShouldHandleReopen:hasVisibleWindows:`, so it is added to that class here
/// (once, at start, on the main thread): the next frame shows the window (`take_reopen`).
pub fn watch_reopen(ctx: &egui::Context) {
    use objc2::runtime::{AnyClass, AnyObject, Bool, Sel};
    if REOPEN_WAKE.set(ctx.clone()).is_err() {
        return;
    }
    extern "C-unwind" fn should_reopen(_this: &AnyObject, _sel: Sel, _app: &AnyObject, _visible: Bool) -> Bool {
        REOPEN.store(true, Ordering::Relaxed);
        if let Some(ctx) = REOPEN_WAKE.get() {
            ctx.request_repaint();
        }
        Bool::YES
    }
    let Some(cls) = AnyClass::get(c"WinitApplicationDelegate") else {
        eprintln!("tray: no winit application delegate, reopen not handled");
        return;
    };
    // SAFETY: the function matches the selector's signature (self, _cmd, NSApplication*, BOOL) -> BOOL; the class is
    // winit's, registered before the app starts, and does not implement this method (class_addMethod would refuse).
    unsafe {
        let imp: objc2::runtime::Imp = std::mem::transmute(should_reopen as extern "C-unwind" fn(&AnyObject, Sel, &AnyObject, Bool) -> Bool);
        let types = if cfg!(target_arch = "aarch64") { c"B@:@B" } else { c"c@:@c" };
        objc2::ffi::class_addMethod(cls as *const AnyClass as *mut AnyClass, objc2::sel!(applicationShouldHandleReopen:hasVisibleWindows:), imp, types.as_ptr());
    }
}

/// Whether the app was opened again since the last call.
pub fn take_reopen() -> bool {
    REOPEN.swap(false, Ordering::Relaxed)
}


/// Sends the app the reopen message the way AppKit does (tests: DECO_TRAY_CLICK's `reopen`).
pub fn simulate_reopen() {
    use objc2::MainThreadMarker;
    use objc2::runtime::{AnyObject, Bool};
    use objc2_app_kit::NSApplication;
    let Some(mtm) = MainThreadMarker::new() else { return };
    let app = NSApplication::sharedApplication(mtm);
    let Some(d) = app.delegate() else { return };
    let d: &AnyObject = d.as_ref();
    // SAFETY: the selector watch_reopen added: (NSApplication*, BOOL) -> BOOL.
    let _: Bool = unsafe { objc2::msg_send![d, applicationShouldHandleReopen: &*app, hasVisibleWindows: Bool::NO] };
}

/// Where the menu bar panel goes on a click of the icon: the cursor's x (it is on the icon) and the bottom of the menu
/// bar of the screen under it, plus that screen's left and right edges; logical points, top-left origin of the main
/// screen (winit's). tray-icon's click rect came back with a flipped y on a Mac with more than one screen.
pub fn panel_anchor() -> Option<(f32, f32, f32, f32)> {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSEvent, NSScreen};
    let mtm = MainThreadMarker::new()?;
    let at = NSEvent::mouseLocation();
    let screens = NSScreen::screens(mtm);
    let top = screens.firstObject()?.frame();
    let primary_h = top.origin.y + top.size.height;
    let screen = screens.iter().find(|s| {
        let f = s.frame();
        at.x >= f.origin.x && at.x <= f.origin.x + f.size.width && at.y >= f.origin.y && at.y <= f.origin.y + f.size.height
    })?;
    let (f, v) = (screen.frame(), screen.visibleFrame());
    let bar_bottom = primary_h - (v.origin.y + v.size.height);
    Some((at.x as f32, bar_bottom as f32, f.origin.x as f32, (f.origin.x + f.size.width) as f32))
}

/// Puts the menu bar panel's window (panel.rs TITLE) under the menu bar at the cursor's x from `panel_anchor`, in
/// AppKit's own coordinates: egui's OuterPosition is converted with the window's scale, which is wrong on a Mac whose
/// screens have different densities (the panel landed far to the right).
pub fn place_panel(anchor: (f32, f32, f32, f32), margin: f32) {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSScreen};
    use objc2_foundation::NSPoint;
    let Some(mtm) = MainThreadMarker::new() else { return };
    let Some(primary) = NSScreen::screens(mtm).firstObject() else { return };
    let top = primary.frame();
    let primary_h = top.origin.y + top.size.height;
    let (x, bar, left, right) = anchor;
    for w in NSApplication::sharedApplication(mtm).windows().iter().filter(|w| w.title().to_string() == crate::panel::TITLE) {
        let width = w.frame().size.width as f32;
        let left_x = (x - width / 2.0).clamp(left, (right - width).max(left));
        w.setFrameTopLeftPoint(NSPoint::new(left_x as f64, primary_h - (bar - margin + 4.0) as f64));
    }
}

/// The system accent colour (System Settings → Appearance), sRGB: the menu bar panel's highlighted row, as NSMenu's.
pub fn accent() -> Option<[u8; 3]> {
    use objc2_app_kit::{NSColor, NSColorSpace};
    let c = NSColor::controlAccentColor().colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())?;
    let b = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Some([b(c.redComponent()), b(c.greenComponent()), b(c.blueComponent())])
}

/// The menu bar icon stays highlighted while the panel is open, as a menu bar extra's (Control Center), and goes back
/// when it closes. tray-icon highlights it on a mouse down without a menu and clears it only on a left mouse up, so
/// after a right click it would stay lit. The icon's button sits a few views down in the app's status bar window
/// (NSStatusBarContentView → NSView → NSStatusBarButton on macOS 26). Returns how many buttons it set.
pub fn status_highlight(on: bool) -> usize {
    use objc2::MainThreadMarker;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_app_kit::{NSApplication, NSButton, NSView};
    fn walk(v: Retained<NSView>, on: bool, depth: u8) -> usize {
        let subs = v.subviews();
        if let Ok(b) = v.downcast::<NSButton>() {
            b.highlight(on);
            return 1;
        }
        if depth == 0 {
            return 0;
        }
        subs.iter().map(|s| walk(s, on, depth - 1)).sum()
    }
    let Some(mtm) = MainThreadMarker::new() else { return 0 };
    let mut n = 0;
    for w in NSApplication::sharedApplication(mtm).windows().iter() {
        let obj: &AnyObject = &w;
        if obj.class().name().to_string_lossy().contains("StatusBar") {
            n += w.contentView().map_or(0, |v| walk(v, on, 4));
        }
    }
    n
}

/// The system's "Reduce motion" (Accessibility → Display): the web's `prefers-reduced-motion`.
pub fn reduce_motion() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

/// The traffic lights' left edge and pitch over the rail (main.rs RAIL_W): Tahoe's own (x 9, 23 apart) reach x 69,
/// past a narrow rail; these end 8 pt before the room card.
pub const LIGHTS_X: f64 = 8.0;
pub const LIGHTS_PITCH: f64 = 21.0;

/// Where button `i` (close, minimize, zoom) goes.
pub fn light_x(i: usize) -> f64 {
    LIGHTS_X + LIGHTS_PITCH * i as f64
}

/// Moves the main window's traffic lights over the rail (see LIGHTS_X), and keeps them there. AppKit lays them out
/// again on every resize, zoom, full-screen or key change, and that layout often comes after the egui frame that
/// moved them; an idle window draws no frame after it, so the lights stayed at AppKit's x 9 / 32 / 55, the green one
/// 3 pt from the room card's edge, until the next input (Thales: "o background do menu sidebar está encostando nos
/// botões da janela"). So each button also watches its own frame (NSViewFrameDidChangeNotification) and, when AppKit
/// moves it, goes back on the next turn of the main queue: not inside the notification, where AppKit's layout sets it
/// again right after. Runs every frame (cheap: it only moves a button that isn't there, and watches each one once).
pub fn place_traffic_lights() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    for w in NSApplication::sharedApplication(mtm).windows().iter().filter(|w| is_main(w)) {
        for (i, k) in [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton].into_iter().enumerate() {
            let Some(b) = w.standardWindowButton(k) else { continue };
            watch_light(&b);
            let mut origin = b.frame().origin;
            let x = light_x(i);
            if (origin.x - x).abs() > 0.1 {
                origin.x = x;
                b.setFrameOrigin(origin);
            }
        }
    }
}

/// Once per button: a frame change AppKit makes puts the lights back (place_traffic_lights) on the main queue.
fn watch_light(b: &objc2_app_kit::NSButton) {
    use objc2::rc::Retained;
    use objc2::runtime::{NSObjectProtocol, ProtocolObject};
    use objc2_app_kit::NSViewFrameDidChangeNotification;
    use objc2_foundation::{NSNotification, NSNotificationCenter};
    use std::cell::RefCell;
    use std::ptr::NonNull;
    type Observer = Retained<ProtocolObject<dyn NSObjectProtocol>>;
    thread_local! {
        /// The buttons watched (by address) and their observers, kept for the app's life (AppKit keeps the buttons).
        static WATCHED: RefCell<Vec<(usize, Observer)>> = const { RefCell::new(vec![]) };
    }
    let key = b as *const _ as usize;
    if WATCHED.with_borrow(|w| w.iter().any(|(k, _)| *k == key)) {
        return;
    }
    b.setPostsFrameChangedNotifications(true);
    let block = block2::RcBlock::new(|_: NonNull<NSNotification>| {
        dispatch2::DispatchQueue::main().exec_async(place_traffic_lights);
    });
    // SAFETY: `b` is an NSView (the notification's object type); the block only queues work on the main queue, so it
    // is fine from any thread.
    let token = unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(Some(NSViewFrameDidChangeNotification), Some(b), None, &block)
    };
    WATCHED.with_borrow_mut(|w| w.push((key, token)));
}

/// `DECO_PROBE=traffic_lights`: the window is resized, zoomed and moved by AppKit itself (as a drag or the green
/// button would), and the lights are read from the main queue some time after each, between egui frames: they must be
/// at x 8 / 29 / 50 every time (`light_x`), not where AppKit's layout puts them. Prints the probe line and exits.
/// Needs no room or account (main.rs keeps this probe out of the probe loop, whose repaints would hide the bug).
pub fn lights_probe() {
    use dispatch2::DispatchQueue;
    use objc2_foundation::{NSPoint, NSRect, NSSize};
    use std::time::Duration;
    static ONCE: std::sync::Once = std::sync::Once::new();
    fn on_main(f: impl FnOnce(&objc2_app_kit::NSWindow) + Send + 'static) {
        DispatchQueue::main().exec_async(move || {
            let Some(mtm) = MainThreadMarker::new() else { return };
            if let Some(w) = NSApplication::sharedApplication(mtm).windows().iter().find(|w| is_main(w)) {
                f(&w);
            }
        });
    }
    ONCE.call_once(|| {
        std::thread::spawn(|| {
            type Step = (&'static str, fn(&objc2_app_kit::NSWindow));
            let steps: [Step; 4] = [
                ("resize", |w| w.setContentSize(NSSize::new(1037.0, 703.0))),
                ("zoom", |w| w.zoom(None)),
                ("unzoom", |w| w.zoom(None)),
                ("move+resize", |w| w.setFrame_display(NSRect::new(NSPoint::new(40.0, 40.0), NSSize::new(960.0, 640.0)), true)),
            ];
            let (tx, rx) = std::sync::mpsc::channel::<String>();
            std::thread::sleep(Duration::from_millis(1500));
            for (name, step) in steps {
                on_main(step);
                std::thread::sleep(Duration::from_millis(900));
                let tx = tx.clone();
                on_main(move |w| {
                    let xs: Vec<f64> = [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton]
                        .into_iter()
                        .filter_map(|k| w.standardWindowButton(k).map(|b| b.frame().origin.x))
                        .collect();
                    tx.send(format!("{name}: x {xs:?}")).ok();
                });
                std::thread::sleep(Duration::from_millis(100));
            }
            drop(tx);
            let seen: Vec<String> = rx.iter().collect();
            let want = format!("x {:?}", (0..3).map(light_x).collect::<Vec<_>>());
            let pass = seen.len() == 4 && seen.iter().all(|s| s.ends_with(&want));
            let detail = format!("want {want}; {}", seen.join("; "));
            println!("{}", serde_json::json!({"probe": "traffic_lights", "pass": pass, "detail": detail}));
            std::process::exit(0);
        });
    });
}

// ---- the Edit menu: ⌘C, ⌘V, ⌘X, ⌘A, ⌘Z and ⇧⌘Z in room apps' webviews ----

// AppKit turns these keys into the Edit menu's actions (copy:, paste:…) sent to the first responder; a WKWebView
// (apps.rs) copies only on `copy:`, and winit's default menu has no Edit menu, so ⌘C in a room app did nothing. A
// menu item with a matching key equivalent takes the key before keyDown:, even disabled, and winit's view answers
// no `copy:` (egui reads the key itself), so items bound straight to `copy:` would take ⌘C and ⌘V from egui's text
// fields. The items go to `edit_menu::Target` instead: eframe's own view gets the key as before, any other focused
// view (the webview, a field of the open panel) gets the standard action.

/// Adds Editar after winit's app menu. Once, at start, on the main thread.
pub fn edit_menu_start() {
    use crate::i18n::tr;
    use objc2::runtime::AnyObject;
    use objc2::{MainThreadOnly, sel};
    use objc2_app_kit::{NSEventModifierFlags, NSMenu, NSMenuItem};
    use objc2_foundation::NSString;
    let Some(mtm) = MainThreadMarker::new() else { return };
    let Some(bar) = NSApplication::sharedApplication(mtm).mainMenu() else { return };
    let target = edit_menu::Target::new();
    let t: &AnyObject = &target;
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(tr("Editar")));
    let cmd = NSEventModifierFlags::Command;
    let items = [
        Some((tr("Desfazer"), sel!(undo:), "z", cmd)),
        Some((tr("Refazer"), sel!(redo:), "z", cmd | NSEventModifierFlags::Shift)),
        None,
        Some((tr("Recortar"), sel!(cut:), "x", cmd)),
        Some((tr("Copiar"), sel!(copy:), "c", cmd)),
        Some((tr("Colar"), sel!(paste:), "v", cmd)),
        Some((tr("Selecionar tudo"), sel!(selectAll:), "a", cmd)),
    ];
    for i in items {
        let Some((title, action, key, mods)) = i else {
            menu.addItem(&NSMenuItem::separatorItem(mtm));
            continue;
        };
        // SAFETY: the action is one of Target's methods (each takes the sender); the target outlives the item.
        let item = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(title), Some(action), &NSString::from_str(key)) };
        item.setKeyEquivalentModifierMask(mods);
        unsafe { item.setTarget(Some(t)) };
        menu.addItem(&item);
    }
    let edit = NSMenuItem::new(mtm);
    edit.setSubmenu(Some(&menu));
    bar.addItem(&edit);
    std::mem::forget(target); // items hold their target weakly: this one lives as long as the app
}

/// Whether the keyboard is egui's: the key window's first responder is eframe's view (winit's, the window's content
/// view) or the window itself. None: no key window.
fn egui_has_keys(app: &NSApplication) -> Option<bool> {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    let w = app.keyWindow()?;
    let Some(r) = w.firstResponder() else { return Some(true) };
    let r = Retained::as_ptr(&r).cast::<AnyObject>();
    let view = w.contentView().map(|v| Retained::as_ptr(&v).cast::<AnyObject>());
    Some(view == Some(r) || std::ptr::eq(r, Retained::as_ptr(&w).cast()))
}

/// An Edit item chosen (its key or a click): egui gets the key, as the window would have sent it without the menu
/// (winit's keyDown:, then egui's Copy, Paste…); any other view gets the action through the responder chain.
fn edit_action(action: objc2::runtime::Sel, sender: Option<&objc2::runtime::AnyObject>) {
    use objc2_app_kit::NSEventType;
    let Some(mtm) = MainThreadMarker::new() else { return };
    let app = NSApplication::sharedApplication(mtm);
    if egui_has_keys(&app) == Some(true) {
        let key = app.currentEvent().filter(|e| e.r#type() == NSEventType::KeyDown);
        if let (Some(e), Some(r)) = (key, app.keyWindow().and_then(|w| w.firstResponder())) {
            r.keyDown(&e);
        }
        return;
    }
    // SAFETY: a standard Edit action and its sender; a nil target sends it to the first responder that answers it.
    let _ = unsafe { app.sendAction_to_from(action, None, sender) };
}

/// An Edit item is enabled for a focused AppKit view, and for egui only on its key (a click in the menu has no key
/// to hand egui). A disabled item still takes its key, so egui's must stay enabled.
fn edit_enabled() -> bool {
    use objc2_app_kit::NSEventType;
    let Some(mtm) = MainThreadMarker::new() else { return false };
    let app = NSApplication::sharedApplication(mtm);
    match egui_has_keys(&app) {
        Some(true) => app.currentEvent().is_some_and(|e| e.r#type() == NSEventType::KeyDown),
        Some(false) => true,
        None => false,
    }
}

mod edit_menu {
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, NSObject};
    use objc2::{AllocAnyThread, define_class, msg_send, sel};
    use objc2_foundation::NSObjectProtocol;

    define_class!(
        // SAFETY: NSObject has no subclassing requirements and this class has no Drop.
        #[unsafe(super(NSObject))]
        #[name = "DecoChatEditMenuTarget"]
        pub struct Target;

        unsafe impl NSObjectProtocol for Target {}

        impl Target {
            #[unsafe(method(undo:))]
            fn undo(&self, sender: Option<&AnyObject>) {
                super::edit_action(sel!(undo:), sender);
            }

            #[unsafe(method(redo:))]
            fn redo(&self, sender: Option<&AnyObject>) {
                super::edit_action(sel!(redo:), sender);
            }

            #[unsafe(method(cut:))]
            fn cut(&self, sender: Option<&AnyObject>) {
                super::edit_action(sel!(cut:), sender);
            }

            #[unsafe(method(copy:))]
            fn copy_(&self, sender: Option<&AnyObject>) {
                super::edit_action(sel!(copy:), sender);
            }

            #[unsafe(method(paste:))]
            fn paste(&self, sender: Option<&AnyObject>) {
                super::edit_action(sel!(paste:), sender);
            }

            #[unsafe(method(selectAll:))]
            fn select_all(&self, sender: Option<&AnyObject>) {
                super::edit_action(sel!(selectAll:), sender);
            }

            #[unsafe(method(validateMenuItem:))]
            fn validate(&self, _item: &AnyObject) -> bool {
                super::edit_enabled()
            }
        }
    );

    impl Target {
        pub fn new() -> Retained<Self> {
            let this = Self::alloc().set_ivars(());
            // SAFETY: NSObject's init on a freshly allocated object.
            unsafe { msg_send![super(this), init] }
        }
    }
}

/// `decochat://` links (Info.plist's CFBundleURLTypes): LaunchServices sends them as a GetURL Apple Event, at launch
/// and to the running app. winit 0.30 has no event for it, so a handler of ours takes them. Apple's rule: install it
/// in applicationWillFinishLaunching (AppKit's own handlers are in by then and would replace an earlier one; the launch
/// link comes after it). winit owns the app delegate, so `main` subscribes to that notification before the event loop
/// runs, and the handler installs itself when it comes.
pub fn url_events_start() {
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2::{msg_send, sel};
    use objc2_foundation::NSString;
    let Some(cls) = AnyClass::get(c"NSNotificationCenter") else { return };
    let handler = url_handler::Handler::new();
    let name = NSString::from_str("NSApplicationWillFinishLaunchingNotification");
    // SAFETY: defaultCenter is a class method returning the shared center; willFinishLaunching: is a method of
    // `handler` taking the NSNotification; a nil object means "from any sender".
    unsafe {
        let center: *mut AnyObject = msg_send![cls, defaultCenter];
        if let Some(center) = center.as_ref() {
            let () = msg_send![center, addObserver: &*handler, selector: sel!(willFinishLaunching:), name: &*name, object: None::<&AnyObject>];
        }
    }
    std::mem::forget(handler); // neither the center nor the event manager retains it: it lives as long as the app
}

/// The GetURL handler on NSAppleEventManager: `handler` gets every `decochat://` link from now on.
fn install_get_url(handler: &url_handler::Handler) {
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2::{msg_send, sel};
    // kInternetEventClass and kAEGetURL are both 'GURL'
    const GURL: u32 = u32::from_be_bytes(*b"GURL");
    let Some(cls) = AnyClass::get(c"NSAppleEventManager") else { return };
    // SAFETY: sharedAppleEventManager is a class method returning the shared instance; the selector names a method
    // of `handler` with the (event, reply) signature AppKit calls; FourCharCodes are unsigned ints, as u32.
    unsafe {
        let manager: *mut AnyObject = msg_send![cls, sharedAppleEventManager];
        if let Some(manager) = manager.as_ref() {
            let () = msg_send![manager, setEventHandler: handler, andSelector: sel!(handleGetURLEvent:withReplyEvent:), forEventClass: GURL, andEventID: GURL];
        }
    }
}

mod url_handler {
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, NSObject};
    use objc2::{AllocAnyThread, define_class, msg_send};
    use objc2_foundation::{NSObjectProtocol, NSString};

    define_class!(
        // SAFETY: NSObject has no subclassing requirements and this class has no Drop.
        #[unsafe(super(NSObject))]
        #[name = "DecoChatURLHandler"]
        pub struct Handler;

        unsafe impl NSObjectProtocol for Handler {}

        impl Handler {
            /// AppKit's default event handlers are in: ours replaces its GetURL one (see url_events_start).
            #[unsafe(method(willFinishLaunching:))]
            fn will_finish_launching(&self, _note: &AnyObject) {
                super::install_get_url(self);
            }

            /// The link (the event's direct object) goes to the next frame (applinks::opened, which checks it).
            #[unsafe(method(handleGetURLEvent:withReplyEvent:))]
            fn handle(&self, event: &AnyObject, _reply: Option<&AnyObject>) {
                const DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");
                // SAFETY: NSAppleEventDescriptor's paramDescriptorForKeyword: (AEKeyword) and stringValue.
                let url: Option<Retained<NSString>> = unsafe {
                    let d: Option<Retained<AnyObject>> = msg_send![event, paramDescriptorForKeyword: DIRECT_OBJECT];
                    d.and_then(|d| msg_send![&*d, stringValue])
                };
                if let Some(link) = url.and_then(|u| crate::applinks::from_scheme(&u.to_string())) {
                    crate::applinks::opened(link);
                    if let Some(ctx) = super::REOPEN_WAKE.get() {
                        ctx.request_repaint();
                    }
                }
            }
        }
    );

    impl Handler {
        pub fn new() -> Retained<Self> {
            let this = Self::alloc().set_ivars(());
            // SAFETY: NSObject's init on a freshly allocated object.
            unsafe { msg_send![super(this), init] }
        }
    }
}
