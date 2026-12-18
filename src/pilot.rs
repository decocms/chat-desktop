//! Deco Pilot (experimental): an entry that opens the Deco Pilot app (decocms/deco-pilot, a Swift app that sees the
//! screen and drives the mouse and keyboard) and a brake that stops it without asking it or its model.
//!
//! Only for the people with `/api/me` `flags.pilot` (decocms/chat src/flags.ts, the Worker var `DECO_PILOT`; off for
//! everyone by default) and only on macOS. Without the flag nothing of this shows and nothing runs.
//! - The sidebar's foot gets a card (panels.rs `foot_cards`): "Deco Pilot (experimental)" · Abrir. While the Pilot runs
//!   the card turns red with Parar, and the menu bar panel gets "Parar o Deco Pilot" (main.rs `panel_frame`).
//! - ⌃⌥⎋ anywhere (a Carbon hot key: no permission asked) stops it too, with this window hidden.
//! - Stopping kills the Pilot's process group (the app and the `claude` it runs) and then force-terminates the app: the
//!   task ends at once, whatever it was doing. It never goes through the Pilot's own stop or its model.
//! - The app is not bundled here yet: decocms/deco-pilot is private, and this app is public (MIT). This opens the
//!   installed one: `DECO_PILOT_APP`, then `Contents/Helpers/Deco Pilot.app` beside this app (the later bundled
//!   helper), then what LaunchServices knows by bundle id, then /Applications and ~/Applications. It is opened with
//!   `open`, so macOS gives it its own permissions (Accessibility, Screen Recording), not deco.chat's.
//!
//! `DECO_PILOT_DEMO=idle|missing|opening|running|stopped|failed` (scripted runs only) shows a state for screenshots
//! without looking for or touching any app. `DECO_PILOT=1` (scripted runs only) turns the flag on for real, with
//! `DECO_PILOT_APP` pointing at a stand-in app (the end-to-end test below).

use crate::ds::{self, radius};
use crate::i18n::tr;
use crate::icons::{self, Icon};
use crate::theme::Palette;
use crate::tray::Item;
use egui::{Align2, Rect, Sense, Stroke, Vec2, pos2};
use serde_json::Value;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// The Pilot's bundle ids: the deco one it is moving to, and the one it ships with today.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // only macOS looks for it
pub const BUNDLE_IDS: [&str; 2] = ["com.decocms.pilot", "local.ventura.voo4"];
/// The bundle's name on disk.
pub const APP_NAME: &str = "Deco Pilot.app";
/// The stop shortcut, as shown.
pub const STOP_KEYS: &str = "⌃⌥⎋";
/// The menu bar panel's items.
pub const MENU_OPEN: &str = "pilot:open";
pub const MENU_STOP: &str = "pilot:stop";
/// Opening waits this long for the app to show up in the running apps, then says it did not open.
const OPEN_WAIT: Duration = Duration::from_secs(20);
/// "Parado" and "Não abriu" stay this long.
const NOTICE: Duration = Duration::from_secs(6);

/// May this person see the Pilot here? /api/me `flags.pilot`, on macOS only.
pub fn allowed(flags: &Value) -> bool {
    cfg!(target_os = "macos") && flags["pilot"] == Value::Bool(true)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    /// Installed, not running: "Abrir".
    Idle,
    /// No Deco Pilot.app found.
    Missing,
    /// `open` ran; waiting for the app to run.
    Opening,
    /// The app runs: the red card, Parar, ⌃⌥⎋.
    Running,
    /// Stopped (here, by ⌃⌥⎋, or it quit by itself): "Parado", for NOTICE.
    Stopped,
    /// It did not start within OPEN_WAIT (or `open` failed): "Não abriu", for NOTICE.
    Failed,
}

/// The next state from what the last look saw: is the app running, is it installed, how long the state has lasted.
pub fn next(state: State, running: bool, installed: bool, held: Duration) -> State {
    let rest = if installed { State::Idle } else { State::Missing };
    match (state, running) {
        (_, true) => State::Running,
        (State::Opening, false) if held < OPEN_WAIT => State::Opening,
        (State::Opening, false) => State::Failed,
        (State::Running, false) => State::Stopped,
        (State::Stopped | State::Failed, false) if held < NOTICE => state,
        _ => rest,
    }
}

/// What a click on the card asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Click {
    Open,
    Stop,
}

pub struct Pilot {
    /// /api/me `flags.pilot` (or a demo).
    pub allowed: bool,
    state: State,
    since: Instant,
    next_look: Instant,
    demo: Option<State>,
    /// DECO_PILOT=1 in a scripted run: on whatever /api/me says.
    forced: bool,
    /// ⌃⌥⎋ registered: while the flag is on (or the Pilot runs), given back to other apps when both end.
    hotkey: bool,
    /// Just stopped here: a look before this ignores an app LaunchServices still lists (no red flash).
    quiet_until: Instant,
}

impl Default for Pilot {
    fn default() -> Self {
        let now = Instant::now();
        Self { allowed: false, state: State::Idle, since: now, next_look: now, demo: None, forced: false, hotkey: false, quiet_until: now }
    }
}

impl Pilot {
    /// `demo`: DECO_PILOT_DEMO; `on`: DECO_PILOT=1. main.rs reads both only in scripted runs.
    pub fn new(demo: Option<&str>, on: bool) -> Self {
        let demo = demo.and_then(|d| match d {
            "idle" => Some(State::Idle),
            "missing" => Some(State::Missing),
            "opening" => Some(State::Opening),
            "running" => Some(State::Running),
            "stopped" => Some(State::Stopped),
            "failed" => Some(State::Failed),
            _ => None,
        });
        Self { allowed: on || demo.is_some(), state: demo.unwrap_or(State::Idle), demo, forced: on, ..Default::default() }
    }

    pub fn state(&self) -> State {
        self.state
    }

    /// The flag from /api/me. Turned off while the Pilot runs, it is not stopped (the person may still need the brake):
    /// the card stays until it stops.
    pub fn set_allowed(&mut self, on: bool) {
        if self.demo.is_none() && !self.forced {
            self.allowed = on;
        }
    }

    /// Shown: the flag is on, or the Pilot still runs after it went off.
    pub fn shown(&self) -> bool {
        self.allowed || self.state == State::Running
    }

    fn set(&mut self, s: State, now: Instant) {
        if s != self.state {
            self.state = s;
            self.since = now;
        }
    }

    /// Each frame (main.rs `logic`, also while the window is hidden): ⌃⌥⎋, then a look at the running apps once a second
    /// while it opens or runs, every 5 s otherwise. The time to the next look, for a repaint; None = nothing to do.
    pub fn tick(&mut self, ctx: &egui::Context, now: Instant) -> Option<Duration> {
        if self.demo.is_some() || !(self.allowed || self.state == State::Running) {
            return None;
        }
        if hotkey::take() {
            // the handler already stopped it (`hotkey`): only the card's state here
            self.stopped(now);
        }
        if now >= self.next_look {
            if !self.hotkey {
                self.hotkey = hotkey::register(ctx); // a failure (another app owns the keys) tries again at the next look
            }
            let running = sys::running() && now >= self.quiet_until;
            let installed = running || find_app().is_some();
            let s = next(self.state, running, installed, now - self.since);
            self.set(s, now);
            let every = if matches!(self.state, State::Opening | State::Running | State::Stopped | State::Failed) { 1 } else { 5 };
            self.next_look = now + Duration::from_secs(every);
        }
        Some(self.next_look.saturating_duration_since(now))
    }

    /// Frames with the flag off and the Pilot not running (main.rs `logic`, after `tick` returned None): ⌃⌥⎋ goes back to
    /// the other apps.
    pub fn release(&mut self) {
        if self.hotkey && !self.shown() {
            hotkey::unregister();
            self.hotkey = false;
        }
    }

    fn stopped(&mut self, now: Instant) {
        self.set(State::Stopped, now);
        self.quiet_until = now + Duration::from_secs(2);
        self.next_look = now + Duration::from_secs(1);
    }

    /// "Abrir": opens the installed app (`open`, so it runs as itself).
    pub fn open(&mut self, now: Instant) {
        if self.demo.is_some() {
            return;
        }
        let Some(app) = find_app() else {
            self.set(State::Missing, now);
            return;
        };
        let s = if sys::open(&app) { State::Opening } else { State::Failed };
        eprintln!("pilot: open {} ({s:?})", app.display());
        self.set(s, now);
        self.next_look = now + Duration::from_secs(1);
    }

    /// "Parar" (the card, the menu bar panel): kill it now.
    pub fn stop(&mut self, now: Instant) {
        if self.demo.is_some() {
            return;
        }
        let n = sys::stop();
        eprintln!("pilot: stopped {n} app(s)");
        self.stopped(now);
    }

    /// The menu bar panel's rows: Parar while it runs, the entry while the flag is on; before "Abrir o deco.chat".
    pub fn menu(&self, mut menu: Vec<Item>) -> Vec<Item> {
        let item = |id: &str, label: String| Item { id: id.into(), label, checked: None, enabled: None, sep: false };
        let add = match self.state {
            State::Running => item(MENU_STOP, format!("{} · {STOP_KEYS}", tr("Parar o Deco Pilot"))),
            State::Idle | State::Failed | State::Stopped if self.allowed => item(MENU_OPEN, tr("Deco Pilot (experimental)").into()),
            _ => return menu,
        };
        if !menu.iter().any(|i| !i.sep) {
            // no menu bar menu yet: the panel's own fallback (panel.rs `menu_rows`), so ours is not the only row
            let row = |id: &str, label: &'static str| Item { sep: id.is_empty(), ..item(id, tr(label).into()) };
            menu = vec![row(crate::tray::OPEN, "Abrir o deco.chat"), row("", ""), row("quit", "Sair")];
        }
        let at = menu.iter().position(|i| i.id == crate::tray::OPEN).unwrap_or(menu.len());
        menu.insert(at, add);
        menu
    }
}

/// The card's height in the foot (0 = none).
pub fn height(pilot: &Pilot) -> f32 {
    match (pilot.shown(), pilot.state) {
        (false, _) => 0.0,
        (true, State::Running) => 96.0,
        (true, _) => 56.0,
    }
}

/// The foot's card (over your agent's row, as the agents' card): the entry, or the brake while it runs (the line, then
/// a red Parar as wide as the card).
pub fn card(ui: &mut egui::Ui, rect: Rect, state: State, salt: &str, p: &Palette) -> Option<Click> {
    let painter = ui.painter().clone();
    let running = state == State::Running;
    let can_open = matches!(state, State::Idle | State::Failed | State::Stopped);
    let id = egui::Id::new((salt, "pilot_card", ui.layer_id()));
    let resp = ui.interact(rect, id, if can_open { Sense::click() } else { Sense::hover() });
    let resp = if can_open { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
    let fill = if resp.hovered() && can_open { p.sidebar_accent } else { p.background };
    let edge = if running { p.destructive } else { p.border };
    painter.rect(rect, radius::MD, fill, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
    let head = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 52.0));
    let tile = Rect::from_min_size(pos2(head.left() + 10.0, head.center().y - 14.0), Vec2::splat(28.0));
    painter.rect_filled(tile, radius::MD, if running { p.destructive } else { p.muted });
    icons::paint(&painter, tile, Icon::Plane, 16.0, if running { p.destructive_fg } else { p.foreground });
    let tx = tile.right() + 10.0;
    let w = head.right() - 10.0 - tx;
    let title = if running { tr("Deco Pilot no controle") } else { tr("Deco Pilot (experimental)") };
    let (line, c) = match state {
        State::Idle => (tr("Abrir").to_string(), p.link),
        State::Missing => (tr("Instale o Deco Pilot.app em Aplicativos").to_string(), p.muted_fg),
        State::Opening => (tr("Abrindo…").to_string(), p.muted_fg),
        State::Running => (format!("{STOP_KEYS} {}", tr("para em qualquer app")), p.muted_fg),
        State::Stopped => (tr("Parado · Abrir de novo").to_string(), p.link),
        State::Failed => (tr("Não abriu · Tentar de novo").to_string(), p.destructive),
    };
    for (text, font, color, dy) in [(title.to_string(), ds::body(ds::weight::SEMIBOLD), p.foreground, -8.0), (line, ds::meta(), c, 9.0)] {
        let mut job = egui::text::LayoutJob::simple_singleline(text, font, color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(w);
        let g = ui.fonts_mut(|f| f.layout_job(job));
        painter.galley(pos2(tx, head.center().y + dy - g.size().y / 2.0), g, color);
    }
    if running {
        // Parar: the brake, as wide as the card, while it runs
        let pill = Rect::from_min_max(pos2(rect.left() + 10.0, head.bottom()), pos2(rect.right() - 10.0, rect.bottom() - 10.0));
        let stop = ui.interact(pill, id.with("stop"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        painter.rect_filled(pill, radius::MD, if stop.hovered() { crate::theme::mix(p.destructive, p.foreground, 0.15) } else { p.destructive });
        painter.text(pill.center(), Align2::CENTER_CENTER, tr("Parar"), ds::body(ds::weight::MEDIUM), p.destructive_fg);
        return stop.clicked().then_some(Click::Stop);
    }
    (can_open && resp.clicked()).then_some(Click::Open)
}

/// Where the Pilot is installed, in order: DECO_PILOT_APP, the helper beside this app, LaunchServices by bundle id,
/// /Applications, ~/Applications.
pub fn find_app() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok();
    let home = dirs::home_dir();
    candidates(std::env::var_os("DECO_PILOT_APP").map(PathBuf::from), exe.as_deref(), sys::by_bundle_id(), home.as_deref()).into_iter().find(|p| p.join("Contents/Info.plist").is_file())
}

/// The places `find_app` tries, in order (pure, for the tests).
fn candidates(env: Option<PathBuf>, exe: Option<&std::path::Path>, by_id: Option<PathBuf>, home: Option<&std::path::Path>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = env.into_iter().collect();
    // <deco.chat.app>/Contents/MacOS/<exe> → <deco.chat.app>/Contents/Helpers/Deco Pilot.app
    if let Some(contents) = exe.and_then(|e| e.parent()).and_then(|m| m.parent()) {
        out.push(contents.join("Helpers").join(APP_NAME));
    }
    out.extend(by_id);
    out.push(PathBuf::from("/Applications").join(APP_NAME));
    if let Some(h) = home {
        out.push(h.join("Applications").join(APP_NAME));
    }
    out
}

#[cfg(target_os = "macos")]
mod sys {
    use super::BUNDLE_IDS;
    use objc2_app_kit::{NSRunningApplication, NSWorkspace};
    use objc2_foundation::NSString;
    use std::path::{Path, PathBuf};

    fn apps() -> Vec<objc2::rc::Retained<NSRunningApplication>> {
        BUNDLE_IDS.iter().flat_map(|id| NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(id)).to_vec()).collect()
    }

    pub fn running() -> bool {
        apps().iter().any(|a| !a.isTerminated())
    }

    pub fn by_bundle_id() -> Option<PathBuf> {
        let ws = NSWorkspace::sharedWorkspace();
        BUNDLE_IDS.iter().find_map(|id| ws.URLForApplicationWithBundleIdentifier(&NSString::from_str(id))).and_then(|u| u.path()).map(|p| PathBuf::from(p.to_string()))
    }

    /// `open` (LaunchServices), waited for on a thread so it leaves no zombie; a refusal is in the log, and the card
    /// says "Não abriu" when the app never shows up.
    pub fn open(app: &Path) -> bool {
        let Ok(mut child) = std::process::Command::new("/usr/bin/open").arg(app).spawn() else { return false };
        std::thread::spawn(move || match child.wait() {
            Ok(s) if !s.success() => eprintln!("pilot: open exited {s}"),
            _ => {}
        });
        true
    }

    /// Kills every running Pilot and everything it started (the `claude` it runs, and theirs). Foundation's `Process`
    /// puts each child in a process group of its own, so the app's group alone misses them. The tree is frozen first
    /// (SIGSTOP on the app, then on each process as it is found), so nothing in it can start a new process that would
    /// outlive the app; then each one is killed with its group, and the app last. The count of apps found.
    pub fn stop() -> usize {
        // SAFETY (this function): plain syscalls on pids above 1 found under the Pilot; never our own group
        let mine = unsafe { libc::getpgrp() };
        let found = apps();
        for a in &found {
            // -[NSRunningApplication processIdentifier] returns a pid_t (the binding needs objc2-app-kit's `libc`)
            let pid: libc::pid_t = unsafe { objc2::msg_send![&**a, processIdentifier] };
            if pid <= 1 {
                a.forceTerminate();
                continue;
            }
            unsafe { libc::kill(pid, libc::SIGSTOP) };
            for child in frozen_descendants(pid) {
                unsafe {
                    let group = libc::getpgid(child);
                    if group == child && group != mine {
                        libc::killpg(group, libc::SIGKILL);
                    }
                    libc::kill(child, libc::SIGKILL);
                }
            }
            unsafe { libc::kill(pid, libc::SIGKILL) };
            a.forceTerminate();
        }
        found.len()
    }

    /// The processes under `pid` (children, theirs, …), at most 256, each stopped (SIGSTOP) as it is found.
    fn frozen_descendants(pid: libc::pid_t) -> Vec<libc::pid_t> {
        let mut out = vec![];
        let mut todo = vec![pid];
        while let Some(p) = todo.pop() {
            let mut buf = [0 as libc::pid_t; 256];
            // SAFETY: the buffer and its size in bytes; the call returns how many pids it wrote
            let n = unsafe { libc::proc_listchildpids(p, buf.as_mut_ptr().cast(), std::mem::size_of_val(&buf) as libc::c_int) };
            for &c in buf.iter().take(n.max(0) as usize) {
                if c > 1 && !out.contains(&c) && out.len() < 256 {
                    // SAFETY: a pid above 1 that is the Pilot's (or its children's) child
                    unsafe { libc::kill(c, libc::SIGSTOP) };
                    out.push(c);
                    todo.push(c);
                }
            }
        }
        out
    }
}

#[cfg(not(target_os = "macos"))]
mod sys {
    use std::path::{Path, PathBuf};
    pub fn running() -> bool {
        false
    }
    pub fn by_bundle_id() -> Option<PathBuf> {
        None
    }
    pub fn open(_: &Path) -> bool {
        false
    }
    pub fn stop() -> usize {
        0
    }
}

/// ⌃⌥⎋: a Carbon hot key (RegisterEventHotKey needs no permission, unlike a global key monitor). Its handler runs on
/// the main thread's run loop and stops the Pilot right there, then wakes the UI.
#[cfg(target_os = "macos")]
mod hotkey {
    use std::ffi::c_void;
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};

    static HIT: AtomicBool = AtomicBool::new(false);
    static CTX: OnceLock<egui::Context> = OnceLock::new();
    /// The handler, installed once; the hot key while registered.
    static HANDLER: OnceLock<bool> = OnceLock::new();
    static KEY: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

    #[repr(C)]
    struct EventTypeSpec {
        class: u32,
        kind: u32,
    }
    #[repr(C)]
    #[derive(Default)]
    struct EventHotKeyId {
        signature: u32,
        id: u32,
    }
    type Handler = extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32;

    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C" {
        fn GetApplicationEventTarget() -> *mut c_void;
        // ItemCount and ByteCount are `unsigned long`: usize
        fn InstallEventHandler(target: *mut c_void, handler: Handler, n: usize, types: *const EventTypeSpec, data: *mut c_void, out: *mut *mut c_void) -> i32;
        fn RegisterEventHotKey(code: u32, modifiers: u32, id: EventHotKeyId, target: *mut c_void, options: u32, out: *mut *mut c_void) -> i32;
        fn UnregisterEventHotKey(key: *mut c_void) -> i32;
        fn GetEventParameter(event: *mut c_void, name: u32, kind: u32, actual_kind: *mut u32, size: usize, actual_size: *mut usize, data: *mut c_void) -> i32;
    }

    const CLASS_KEYBOARD: u32 = u32::from_be_bytes(*b"keyb");
    const HOT_KEY_PRESSED: u32 = 5;
    const PARAM_DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");
    const TYPE_HOT_KEY_ID: u32 = u32::from_be_bytes(*b"hkid");
    const NOT_HANDLED: i32 = -9874; // eventNotHandledErr
    const SIGNATURE: u32 = u32::from_be_bytes(*b"dcpl");
    const KEY_ESCAPE: u32 = 53;
    const CONTROL: u32 = 1 << 12;
    const OPTION: u32 = 1 << 11;

    extern "C" fn pressed(_call: *mut c_void, event: *mut c_void, _data: *mut c_void) -> i32 {
        let mut id = EventHotKeyId::default();
        // SAFETY: Carbon fills `id` (its size given) from the event it passed us
        let read = unsafe {
            GetEventParameter(event, PARAM_DIRECT_OBJECT, TYPE_HOT_KEY_ID, std::ptr::null_mut(), std::mem::size_of::<EventHotKeyId>(), std::ptr::null_mut(), (&raw mut id).cast())
        };
        if read != 0 || id.signature != SIGNATURE || id.id != 1 {
            return NOT_HANDLED; // another hot key of this app: not ours
        }
        let n = super::sys::stop();
        eprintln!("pilot: {} stopped {n} app(s)", super::STOP_KEYS);
        if n == 0 {
            return 0; // nothing ran: no "Parado"
        }
        HIT.store(true, Ordering::SeqCst);
        if let Some(c) = CTX.get() {
            c.request_repaint();
        }
        0
    }

    /// On the main thread. False when the keys could not be taken (another app owns them): the card's Parar and the
    /// Pilot's own ⌃⌥⎋ remain.
    pub fn register(ctx: &egui::Context) -> bool {
        CTX.get_or_init(|| ctx.clone());
        // SAFETY: Carbon calls on the main thread (egui's frame); `spec` is read during the call; the handler lives as
        // long as the app
        let installed = *HANDLER.get_or_init(|| unsafe {
            let spec = EventTypeSpec { class: CLASS_KEYBOARD, kind: HOT_KEY_PRESSED };
            let mut handler = std::ptr::null_mut();
            let e = InstallEventHandler(GetApplicationEventTarget(), pressed, 1, &spec, std::ptr::null_mut(), &mut handler);
            if e != 0 {
                eprintln!("pilot: no hot key handler ({e})");
            }
            e == 0
        });
        if !installed {
            return false;
        }
        let mut key = std::ptr::null_mut();
        // SAFETY: as above; the ref is kept until `unregister`
        let e = unsafe { RegisterEventHotKey(KEY_ESCAPE, CONTROL | OPTION, EventHotKeyId { signature: SIGNATURE, id: 1 }, GetApplicationEventTarget(), 0, &mut key) };
        if e != 0 || key.is_null() {
            eprintln!("pilot: {} not registered ({e})", super::STOP_KEYS);
            return false;
        }
        KEY.store(key, Ordering::SeqCst);
        true
    }

    pub fn unregister() {
        let key = KEY.swap(std::ptr::null_mut(), Ordering::SeqCst);
        if !key.is_null() {
            // SAFETY: the ref RegisterEventHotKey gave, unregistered once
            unsafe { UnregisterEventHotKey(key) };
        }
    }

    /// Was it pressed (and did it stop something) since the last call?
    pub fn take() -> bool {
        HIT.swap(false, Ordering::SeqCst)
    }
}

#[cfg(not(target_os = "macos"))]
mod hotkey {
    pub fn register(_: &egui::Context) -> bool {
        false
    }
    pub fn unregister() {}
    pub fn take() -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const S: Duration = Duration::from_secs(1);

    #[test]
    fn the_flag_is_pilot_true_only() {
        assert_eq!(allowed(&json!({"pilot": true})), cfg!(target_os = "macos"));
        for f in [json!({}), json!({"pilot": false}), json!({"pilot": "true"}), json!({"calls": true}), Value::Null] {
            assert!(!allowed(&f), "{f}");
        }
    }

    #[test]
    fn states_follow_the_running_app() {
        use State::*;
        assert_eq!(next(Idle, true, true, S), Running, "opened by hand: the brake shows");
        assert_eq!(next(Idle, false, false, S), Missing);
        assert_eq!(next(Missing, false, true, S), Idle, "installed meanwhile");
        assert_eq!(next(Opening, false, true, 5 * S), Opening);
        assert_eq!(next(Opening, false, true, OPEN_WAIT), Failed);
        assert_eq!(next(Opening, true, true, S), Running);
        assert_eq!(next(Running, false, true, S), Stopped, "it quit, or was stopped");
        assert_eq!(next(Stopped, false, true, S), Stopped);
        assert_eq!(next(Stopped, false, true, NOTICE), Idle);
        assert_eq!(next(Failed, false, false, NOTICE), Missing);
        assert_eq!(next(Stopped, true, true, S), Running, "opened again");
    }

    #[test]
    fn the_card_shows_with_the_flag_or_while_it_runs() {
        let mut p = Pilot::default();
        assert_eq!(height(&p), 0.0, "no flag: nothing");
        p.set_allowed(true);
        assert!(height(&p) > 0.0);
        p.state = State::Running;
        p.set_allowed(false);
        assert!(p.shown(), "the flag went off while it runs: the brake stays");
        assert!(height(&p) > 56.0);
        p.state = State::Idle;
        assert_eq!(height(&p), 0.0);
    }

    #[test]
    fn a_demo_holds_its_state_and_touches_nothing() {
        let mut p = Pilot::new(Some("running"), false);
        assert!(p.allowed);
        p.set_allowed(false);
        assert!(p.allowed);
        p.stop(Instant::now());
        p.open(Instant::now());
        assert_eq!(p.state(), State::Running);
        assert!(p.tick(&egui::Context::default(), Instant::now()).is_none());
        assert!(!Pilot::new(Some("nope"), false).allowed);
        assert!(!Pilot::new(None, false).allowed);
        let mut forced = Pilot::new(None, true);
        forced.set_allowed(false);
        assert!(forced.allowed, "DECO_PILOT=1 in a scripted run holds against /api/me");
    }

    fn ids(m: &[Item]) -> Vec<String> {
        m.iter().map(|i| i.id.clone()).collect()
    }

    #[test]
    fn the_panel_gets_the_entry_or_the_brake_before_open() {
        let item = |id: &str| Item { id: id.into(), label: id.into(), checked: None, enabled: None, sep: false };
        let menu = vec![item("version"), item(crate::tray::OPEN), item("quit")];
        let mut p = Pilot::default();
        assert_eq!(ids(&p.menu(menu.clone())), ["version", "open", "quit"], "no flag: unchanged");
        p.set_allowed(true);
        assert_eq!(ids(&p.menu(menu.clone())), ["version", MENU_OPEN, "open", "quit"]);
        p.state = State::Running;
        p.set_allowed(false);
        let m = p.menu(menu.clone());
        assert_eq!(ids(&m), ["version", MENU_STOP, "open", "quit"], "the brake even with the flag gone");
        assert!(m[1].label.contains(STOP_KEYS));
        p.state = State::Missing;
        p.set_allowed(true);
        assert_eq!(ids(&p.menu(menu)), ["version", "open", "quit"], "nothing to open");
        p.state = State::Running;
        assert_eq!(ids(&p.menu(vec![])), [MENU_STOP, "open", "", "quit"], "no menu bar menu yet: the panel's fallback");
    }

    #[test]
    fn the_app_is_looked_for_in_order() {
        let exe = PathBuf::from("/Applications/deco.chat.app/Contents/MacOS/deco-chat-desktop");
        let got = candidates(Some("/tmp/x/Deco Pilot.app".into()), Some(&exe), Some("/Users/a/Apps/Deco Pilot.app".into()), Some(std::path::Path::new("/Users/a")));
        let want: Vec<PathBuf> = [
            "/tmp/x/Deco Pilot.app",
            "/Applications/deco.chat.app/Contents/Helpers/Deco Pilot.app",
            "/Users/a/Apps/Deco Pilot.app",
            "/Applications/Deco Pilot.app",
            "/Users/a/Applications/Deco Pilot.app",
        ]
        .iter()
        .map(PathBuf::from)
        .collect();
        assert_eq!(got, want);
        assert_eq!(candidates(None, None, None, None), [PathBuf::from("/Applications/Deco Pilot.app")]);
    }

    /// End to end on a Mac, with a stand-in app (never the real Pilot: it is killed): `DECO_PILOT_E2E_APP=<an app whose
    /// bundle id is com.decocms.pilot and that starts a child process> cargo test pilot::tests::e2e -- --ignored`.
    /// Opens it, sees it run, stops it, and checks that its process group (the child too) is gone.
    #[test]
    #[ignore]
    #[cfg(target_os = "macos")]
    fn e2e() {
        let app = PathBuf::from(std::env::var("DECO_PILOT_E2E_APP").expect("DECO_PILOT_E2E_APP"));
        assert!(!sys::running(), "a Pilot already runs here: this test would kill it");
        assert!(sys::open(&app));
        let t0 = Instant::now();
        while !sys::running() {
            assert!(t0.elapsed() < Duration::from_secs(15), "did not start");
            std::thread::sleep(Duration::from_millis(200));
        }
        std::thread::sleep(Duration::from_millis(500)); // its child starts
        let pids = || -> Vec<i32> {
            let out = std::process::Command::new("/usr/bin/pgrep").args(["-f", "sleep 7777|FakePilot"]).output().unwrap();
            String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| l.trim().parse().ok()).collect()
        };
        assert!(pids().len() >= 2, "the app and its child: {:?}", pids());
        let t1 = Instant::now();
        assert_eq!(sys::stop(), 1);
        while sys::running() || !pids().is_empty() {
            assert!(t1.elapsed() < Duration::from_secs(3), "still running: {:?}", pids());
            std::thread::sleep(Duration::from_millis(50));
        }
        eprintln!("stopped in {:?}", t1.elapsed());
    }
}
