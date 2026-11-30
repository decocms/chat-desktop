//! The bits of AppKit egui doesn't reach: the native open panel (the composer's "Anexar arquivo"), a ⌘V watch,
//! because egui-winit drops ⌘V when the clipboard holds an image and no text (no event reaches egui at all), and the
//! notification outputs notify.rs decides on: the Dock badge, the chime (NSSound) and banners (UNUserNotificationCenter).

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

/// The Dock icon's badge: a number, "•", or None to take it off. Main thread only (no-op elsewhere).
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

/// A system sound by name (/System/Library/Sounds): the in-app chime. An NSSound already playing is not restarted.
pub fn play_sound(name: &str) {
    use objc2_app_kit::NSSound;
    use objc2_foundation::NSString;
    if let Some(s) = NSSound::soundNamed(&NSString::from_str(name)) {
        s.play();
    }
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
    std::mem::forget(d); // the center holds its delegate weakly: this one lives as long as the app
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
            eprintln!("notify: banners not allowed (System Settings → Notifications → deco.chat Desktop)");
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
