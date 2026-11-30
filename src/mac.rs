//! The bits of AppKit egui doesn't reach: the native open panel (the composer's "Anexar arquivo") and a ⌘V watch,
//! because egui-winit drops ⌘V when the clipboard holds an image and no text (no event reaches egui at all).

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
