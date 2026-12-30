//! Motion shared by the DS primitives: the web's easing curves, the reduced-motion switch, and the exit
//! "afterimage" that lets a closed surface (menu, popover, dialog) animate out after its owner stopped drawing it.
//!
//! The web animates the exit with tw-animate-css `animate-out` while bits-ui keeps the content mounted. egui has no
//! mounted content once the caller stops calling `show`, so each open surface records the shapes of its layer every
//! frame (`record`); the first frame it is not drawn, `paint_exits` (called once at the end of the app's frame) replays
//! that last picture on a layer of its own, fading and shrinking it towards its origin. Reduced motion and scripted runs
//! record nothing: the surface closes at once, as the tooltip does.

use egui::emath::TSTransform;
use egui::epaint::{ClippedShape, Shape};
use egui::{Context, Id, LayerId, Order, Pos2};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The frame of an animation that loops for as long as its state lasts (a spinner, an agent's turning ✻, the loading
/// pulse): one step every `STEP` (~7 fps), each drawn with `stepped(t)`, and the next frame asked for exactly when the
/// step changes. Each frame lays out and paints the whole window, so a mark that asked for every frame kept the main
/// thread busy for as long as an agent worked (75–90 % CPU on a 120 Hz screen; 30 fps still cost up to 83 % on Gui's M3
/// Max, 1.11.206). Input still repaints at once (those frames draw the same step). Only while the window has the focus:
/// in the background the marks stay where they are and nothing repaints for them (~47 % CPU before, 1.11.206); the
/// focus coming back repaints and they turn again. Scripted runs drive their own frames (probe.rs sets the focus).
pub fn loop_frame(ctx: &Context) {
    if ctx.input(|i| i.focused) {
        // egui wakes a frame's predicted time before the delay asked: added back, the frame lands on the step (else
        // it lands just before it, draws the old step again and asks for a second frame at once)
        let (t, dt) = ctx.input(|i| (i.time, i.predicted_dt as f64));
        ctx.request_repaint_after(Duration::from_secs_f64((stepped(t) + STEP - t).max(0.0) + dt));
    }
}

/// Seconds between two frames of a looping mark.
pub const STEP: f64 = 0.15;

/// `t` held at the start of its step: what a looping mark draws. A frame woken a few ms before the step (the OS timer
/// is not exact) draws the next one already, so one step is one frame.
pub fn stepped(t: f64) -> f64 {
    ((t + 0.005) / STEP).floor() * STEP
}

/// The turn of an agent's ✻ at `t`, 0..1: 1/24 of a turn a step. Its 8 spokes look the same every 1/8 turn, so a
/// bigger step (a whole turn a second is 0.15 a step) would look still or turning back.
pub fn star_turn(t: f64) -> f32 {
    ((stepped(t) / STEP).round() as u64 % 24) as f32 / 24.0
}

/// CSS `ease` = cubic-bezier(.25, .1, .25, 1): tw-animate-css's default (menus, popovers, the dialog's overlay).
pub const EASE: [f32; 4] = [0.25, 0.1, 0.25, 1.0];
/// `--vb-ease-out-cubic` = cubic-bezier(.215, .61, .355, 1): the button's color transition.
pub const EASE_OUT_CUBIC: [f32; 4] = [0.215, 0.61, 0.355, 1.0];
/// The dialog's `ease-[cubic-bezier(0.22,1,0.36,1)]`.
pub const EASE_DIALOG: [f32; 4] = [0.22, 1.0, 0.36, 1.0];
/// Tailwind's default `transition` timing, cubic-bezier(.4, 0, .2, 1): the input's background and ring.
pub const EASE_TW: [f32; 4] = [0.4, 0.0, 0.2, 1.0];

/// tw-animate-css `animate-in`/`animate-out` default duration (menus, popovers, the dialog's overlay, the tooltip).
pub const FLOAT_SECS: f64 = 0.15;
/// The dialog's `duration-300`.
pub const DIALOG_SECS: f64 = 0.3;
/// `duration-150` of the button's and input's color transitions.
pub const COLOR_SECS: f32 = 0.15;

/// A CSS cubic-bezier timing function evaluated at `t` (0..1).
pub fn bezier(curve: [f32; 4], t: f32) -> f32 {
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let [x1, y1, x2, y2] = curve;
    let bez = |a: f32, b: f32, s: f32| 3.0 * a * (1.0 - s).powi(2) * s + 3.0 * b * (1.0 - s) * s * s + s * s * s;
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if bez(x1, x2, mid) < t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    bez(y1, y2, (lo + hi) / 2.0)
}

pub fn ease_out_cubic(t: f32) -> f32 {
    bezier(EASE_OUT_CUBIC, t)
}

pub fn ease_tw(t: f32) -> f32 {
    bezier(EASE_TW, t)
}

/// A value easing towards `target` over `secs` on `curve`; a new target starts from where it is now. Still (at the
/// target at once) with reduced motion or in scripted runs. Repaints while it moves.
pub fn tween(ctx: &Context, id: Id, target: f32, secs: f32, curve: [f32; 4]) -> f32 {
    #[derive(Clone, Copy)]
    struct Run {
        from: f32,
        to: f32,
        at: f64,
    }
    let now = ctx.input(|i| i.time);
    let secs = if reduce_motion() { 0.0 } else { secs };
    let at = |r: &Run| {
        let t = if secs <= 0.0 { 1.0 } else { ((now - r.at) as f32 / secs).clamp(0.0, 1.0) };
        (r.from + (r.to - r.from) * bezier(curve, t), t)
    };
    let run = ctx.data_mut(|d| {
        let run = match d.get_temp::<Run>(id) {
            Some(r) if r.to == target => r,
            Some(r) => Run { from: at(&r).0, to: target, at: now },
            None => Run { from: target, to: target, at: now },
        };
        d.insert_temp(id, run);
        run
    });
    let (v, t) = at(&run);
    if t < 1.0 {
        ctx.request_repaint();
    }
    v
}

/// Scripted runs stay still (the bench's web runs with reduced motion), and so does the system setting. Asked by
/// every button, field and surface each frame, so the answer is kept for a second (the setting is an OS call).
pub fn reduce_motion() -> bool {
    static CACHE: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    match *cache {
        Some((at, on)) if at.elapsed() < Duration::from_secs(1) => on,
        _ => {
            // DECO_MOTION=1: a scripted run that moves (a picture of a frame of an animation)
            let scripted = (std::env::var_os("DECO_SCREENSHOT").is_some() || std::env::var_os("DECO_PROBE").is_some()) && std::env::var_os("DECO_MOTION").is_none();
            let on = scripted || system_reduce_motion();
            *cache = Some((Instant::now(), on));
            on
        }
    }
}

#[cfg(target_os = "macos")]
fn system_reduce_motion() -> bool {
    crate::mac::reduce_motion()
}

#[cfg(windows)]
fn system_reduce_motion() -> bool {
    crate::win::reduce_motion()
}

/// Linux: GNOME's `enable-animations` off, or KDE's animation speed at 0 (`AnimationDurationFactor`), read by their
/// own tools off the UI thread every 10 s (a subprocess each frame would cost too much); motion plays until known.
#[cfg(not(any(target_os = "macos", windows)))]
fn system_reduce_motion() -> bool {
    use std::sync::atomic::{AtomicBool, Ordering};
    static ON: AtomicBool = AtomicBool::new(false);
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        std::thread::spawn(|| {
            let out = |cmd: &str, args: &[&str]| {
                std::process::Command::new(cmd).args(args).output().ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            };
            loop {
                let gnome = out("gsettings", &["get", "org.gnome.desktop.interface", "enable-animations"]);
                let kde = out("kreadconfig6", &["--group", "KDE", "--key", "AnimationDurationFactor"])
                    .or_else(|| out("kreadconfig5", &["--group", "KDE", "--key", "AnimationDurationFactor"]));
                ON.store(linux_reduced(gnome.as_deref(), kde.as_deref()), Ordering::Relaxed);
                std::thread::sleep(Duration::from_secs(10));
            }
        });
    });
    ON.load(Ordering::Relaxed)
}

/// What the desktops answer: GNOME's `false` (animations off) or KDE's factor 0.
#[cfg_attr(any(target_os = "macos", windows), allow(dead_code))]
fn linux_reduced(gnome: Option<&str>, kde: Option<&str>) -> bool {
    gnome.is_some_and(|g| g.trim() == "false") || kde.and_then(|k| k.trim().parse::<f32>().ok()).is_some_and(|f| f == 0.0)
}

/// One frame of an enter/exit: opacity and scale (around an origin) plus a slide in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub opacity: f32,
    pub scale: f32,
    pub slide: egui::Vec2,
}

impl Frame {
    /// The layer transform that scales around `origin` and slides.
    pub fn transform(&self, origin: Pos2) -> TSTransform {
        TSTransform::new(origin.to_vec2() * (1.0 - self.scale) + self.slide, self.scale)
    }
}

/// tw-animate-css `animate-in` at `elapsed`: from (opacity 0, `scale`, `slide`) to rest over `secs` along `curve`.
/// `animate` false (reduced motion) is at rest from the start.
pub fn enter(elapsed: f64, secs: f64, curve: [f32; 4], scale: f32, slide: egui::Vec2, animate: bool) -> Frame {
    let t = if animate { (elapsed / secs).clamp(0.0, 1.0) as f32 } else { 1.0 };
    let e = bezier(curve, t);
    Frame { opacity: e, scale: scale + (1.0 - scale) * e, slide: slide * (1.0 - e) }
}

/// `animate-out` at `elapsed`: from rest to (opacity 0, `scale`) — the web's exits only fade and shrink.
pub fn exit(elapsed: f64, secs: f64, curve: [f32; 4], scale: f32) -> Frame {
    let e = bezier(curve, (elapsed / secs).clamp(0.0, 1.0) as f32);
    Frame { opacity: 1.0 - e, scale: 1.0 + (scale - 1.0) * e, slide: egui::Vec2::ZERO }
}

/// How a recorded surface leaves.
#[derive(Clone, Copy, Debug)]
pub struct Leave {
    pub secs: f64,
    pub curve: [f32; 4],
    pub scale: f32,
    pub origin: Pos2,
}

#[derive(Clone)]
struct Afterimage {
    key: Id,
    pass: u64,
    shapes: Arc<Vec<ClippedShape>>,
    leave: Leave,
    /// When it stopped being drawn (set by `paint_exits`).
    gone: Option<f64>,
}

fn store_id() -> Id {
    Id::new("ds_afterimages")
}

/// Records what `layer` holds now as `key`'s last picture (call after drawing it, every frame it is open).
pub fn record(ctx: &Context, key: Id, layer: LayerId, leave: Leave) {
    if reduce_motion() {
        return;
    }
    // paint callbacks (the dialog's backdrop blur) are left out: opacity doesn't reach them, so they would stay at
    // full strength while the rest fades
    let shapes: Vec<ClippedShape> = ctx.graphics(|g| {
        g.get(layer).map(|l| l.all_entries().filter(|s| !matches!(s.shape, Shape::Callback(_))).cloned().collect()).unwrap_or_default()
    });
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        let list = d.get_temp_mut_or_default::<Vec<Afterimage>>(store_id());
        list.retain(|a| a.key != key);
        list.push(Afterimage { key, pass, shapes: Arc::new(shapes), leave, gone: None });
    });
}

/// Replays every recorded surface that was not drawn this pass, fading it out; call once at the end of a frame.
pub fn paint_exits(ctx: &Context) {
    let pass = ctx.cumulative_pass_nr();
    let now = ctx.input(|i| i.time);
    let mut list = ctx.data_mut(|d| std::mem::take(d.get_temp_mut_or_default::<Vec<Afterimage>>(store_id())));
    list.retain_mut(|a| {
        if a.pass == pass {
            return true;
        }
        let since = *a.gone.get_or_insert(now);
        let elapsed = now - since;
        if elapsed >= a.leave.secs {
            return false;
        }
        let f = exit(elapsed, a.leave.secs, a.leave.curve, a.leave.scale);
        let layer = LayerId::new(Order::Foreground, a.key.with("ds_exit"));
        let mut painter = ctx.layer_painter(layer);
        painter.set_opacity(f.opacity);
        for s in a.shapes.iter() {
            painter.with_clip_rect(s.clip_rect).add(s.shape.clone());
        }
        ctx.set_transform_layer(layer, f.transform(a.leave.origin));
        ctx.request_repaint();
        true
    });
    ctx.data_mut(|d| {
        let cur = d.get_temp_mut_or_default::<Vec<Afterimage>>(store_id());
        // anything recorded while we replayed (none today) stays
        list.append(cur);
        *cur = list;
    });
}

/// Forgets `key`'s picture: it closes without an exit (e.g. replaced by another surface in place).
pub fn forget(ctx: &Context, key: Id) {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Vec<Afterimage>>(store_id()).retain(|a| a.key != key));
}

#[cfg(test)]
mod loop_tests {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    /// The repaint a frame that draws a looping mark asks for: Some(delay) or None.
    fn asked(focused: bool) -> Option<Duration> {
        let ctx = egui::Context::default();
        let got = Arc::new(Mutex::new(None));
        let g = got.clone();
        ctx.set_request_repaint_callback(move |r| *g.lock().unwrap() = Some(r.delay));
        let input = || egui::RawInput { focused, time: Some(0.0), ..Default::default() };
        // egui's own first frames ask for more (layout, fonts): settled before the mark
        for _ in 0..5 {
            *got.lock().unwrap() = None;
            ctx.run_ui(input(), |_| {}).textures_delta.clear();
        }
        assert_eq!(got.lock().unwrap().take(), None, "settled: nothing asks for a frame");
        ctx.run_ui(input(), |ui| super::loop_frame(ui.ctx())).textures_delta.clear();
        got.lock().unwrap().take()
    }

    /// A looping mark asks for its next step's frame (~150 ms, not 30 fps) in front, and none in the background.
    #[test]
    fn loops_in_steps_only_with_the_focus() {
        let d = asked(true).expect("focused: a frame for the next step");
        assert!(d >= Duration::from_millis(140) && d <= Duration::from_millis(151), "at a step's start: the next one, not 30 fps: {d:?}");
        assert_eq!(asked(false), None, "background: no frames for a looping mark");
    }

    #[test]
    fn steps_hold_and_turn() {
        use super::{STEP, star_turn, stepped};
        assert_eq!(stepped(0.10), 0.0);
        assert_eq!(stepped(STEP - 0.002), STEP, "woken just before the step: draws it");
        assert_eq!(star_turn(0.0), 0.0);
        assert_eq!(star_turn(STEP), 1.0 / 24.0, "a 24th of a turn a step");
        assert_eq!(star_turn(24.0 * STEP), 0.0, "and round again");
    }
}

#[cfg(test)]
mod linux_tests {
    #[test]
    fn linux_reads_gnome_and_kde() {
        assert!(super::linux_reduced(Some("false\n"), None), "GNOME: animations off");
        assert!(!super::linux_reduced(Some("true\n"), None));
        assert!(super::linux_reduced(None, Some("0\n")), "KDE: speed 0");
        assert!(!super::linux_reduced(None, Some("1\n")));
        assert!(!super::linux_reduced(None, None), "not known: motion plays");
    }
}

#[cfg(test)]
mod guard {
    /// Every egui animation with its own duration (egui's `animation_time` is already 0 with reduced motion, but an
    /// explicit time is not) says what it does with reduced motion on the same call: 0 s, or a `still` picture.
    #[test]
    fn every_timed_animation_stills_with_reduced_motion() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut stack = vec![dir];
        let mut bad = vec![];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                    continue;
                }
                if p.extension().is_none_or(|x| x != "rs") {
                    continue;
                }
                let text = std::fs::read_to_string(&p).unwrap();
                for (i, line) in text.lines().enumerate() {
                    let timed = ["animate_bool_with_time", "animate_value_with_time"].iter().any(|f| line.contains(&format!("{f}(")) || line.contains(&format!("{f}_and_easing(")));
                    let still = ["reduce_motion()", "reduce {", "still"].iter().any(|w| line.contains(w));
                    if timed && !still && !line.trim_start().starts_with("//") {
                        bad.push(format!("{}:{}", p.display(), i + 1));
                    }
                }
            }
        }
        assert!(bad.is_empty(), "animations that ignore reduced motion: {bad:?}");
    }
}
