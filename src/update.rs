//! Always the newest build: when the app's own executable is replaced on disk (`scripts/bundle.sh` + a copy to
//! /Applications), the app saves its state and reopens itself — only after 10 s without input, and in the
//! background (`open -g`) unless its window has focus, so it never takes the keyboard from another app.
//! Not in the deco.chat app (a `deco-chat` beside the executable): there the core's update line owns updates (setup.sh
//! stops this app and opens the new one; "Reabrir para concluir" when it could not), and an `open -n` of our own would
//! be a second copy beside the one the core opens.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

struct Watch {
    exe: PathBuf,
    bundle: PathBuf,
    built: SystemTime,
    seen: Option<SystemTime>, // the newer mtime, once seen
    stable_since: Instant,
    checked: Instant,
    input: Instant,
}

static WATCH: Mutex<Option<Option<Watch>>> = Mutex::new(None);
/// Set once a reopen is on its way (this watch's or selfupdate.rs's), so the other never starts a second one.
static REOPENING: AtomicBool = AtomicBool::new(false);

/// Reopens `bundle` once this process is gone and quits (even with the menu bar icon). A detached shell waits a second,
/// then `open -n` (in the background unless the window has focus). `direct` (scripted runs, selfupdate.rs's test):
/// the shell execs the bundle's executable instead, with this run's environment, never a normal launch; its pid
/// (the shell's, kept by exec) is logged so a test can stop it.
pub fn reopen(ctx: &egui::Context, bundle: &std::path::Path, direct: bool) {
    if REOPENING.swap(true, Ordering::Relaxed) {
        return;
    }
    let mut sh = std::process::Command::new("sh");
    if direct {
        sh.args(["-c", "sleep 1; exec \"$0\""]).arg(bundle.join("Contents/MacOS/deco-chat-desktop"));
    } else {
        let bg = if ctx.input(|i| i.focused) { "" } else { "-g" };
        sh.args(["-c", &format!("sleep 1; open {bg} -n \"$0\"")]).arg(bundle);
    }
    match sh.spawn() {
        Ok(child) => {
            eprintln!("update: reopening {} (pid {})", bundle.display(), child.id());
            crate::tray::quit(ctx);
        }
        Err(e) => {
            eprintln!("update: could not reopen {}: {e}", bundle.display());
            REOPENING.store(false, Ordering::Relaxed);
        }
    }
}

fn start() -> Option<Watch> {
    let exe = std::env::current_exe().ok()?;
    if exe.with_file_name("deco-chat").exists() {
        return None;
    }
    let bundle = exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app"))?.to_path_buf();
    let built = std::fs::metadata(&exe).ok()?.modified().ok()?;
    let now = Instant::now();
    Some(Watch { exe, bundle, built, seen: None, stable_since: now, checked: now, input: now })
}

/// Called every frame; cheap (a stat every 2 s). Off in scripted runs and outside a .app bundle (`cargo run`).
pub fn tick(ctx: &egui::Context, enabled: bool) {
    if !enabled {
        return;
    }
    let mut g = WATCH.lock().unwrap_or_else(|e| e.into_inner());
    let Some(w) = g.get_or_insert_with(start) else { return };
    let now = Instant::now();
    if ctx.input(|i| !i.events.is_empty()) {
        w.input = now;
    }
    if now - w.checked >= Duration::from_secs(2) {
        w.checked = now;
        if let Some(m) = std::fs::metadata(&w.exe).ok().and_then(|m| m.modified().ok()).filter(|m| *m != w.built) {
            if w.seen != Some(m) {
                (w.seen, w.stable_since) = (Some(m), now); // still being copied? wait until it stops changing
            }
        }
    }
    let ready = w.seen.is_some() && now - w.stable_since >= Duration::from_secs(3) && now - w.input >= Duration::from_secs(10);
    if ready && !REOPENING.load(Ordering::Relaxed) {
        eprintln!("update: {} changed, reopening", w.exe.display());
        w.seen = None;
        w.built = SystemTime::now();
        let bundle = w.bundle.clone();
        drop(g);
        reopen(ctx, &bundle, false);
        // a reopen that could not start leaves the watch armed (the exe still differs from `built`): look again
        ctx.request_repaint_after(Duration::from_secs(2));
        return;
    }
    drop(g);
    ctx.request_repaint_after(Duration::from_secs(2));
}
