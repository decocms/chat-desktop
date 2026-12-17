//! The menu bar icon: this app is the deco.chat menu bar app's shell (decocms/chat tray/src/main.rs, minus Tauri).
//! The shell has no logic: it runs the core (`deco-chat watch --menu` / `deco-chat tray`) as a child, draws the menu
//! the core writes, one JSON line per menu, `{"menu":[{id,label,checked?,enabled?}|{"sep":true}],"icon":"on"|"off"}`,
//! and writes one line per click, `{"click":id}`. Two things differ from the tray app: the core's "open" (Abrir o
//! deco.chat) shows this window instead of the browser, and a local "Abrir no navegador" under it sends the core
//! that "open" (the core opens its own server). The core's stdout ending (Sair, a crash) quits the app. A click on the
//! icon, left or right, opens the panel (panel.rs), which draws the core's menu items itself; Linux (ksni) keeps the
//! text menu.
//! By default (tray_menu.rs; `DECO_TRAY_MENU=0` goes back to the core's menu) the menu is built here instead: the core
//! still runs as `watch --menu` (the agents' supervisor; it ends when our stdin closes) but its menu lines are ignored,
//! its clicks are ours (the update: app_update.rs; "Entrar": the bundled `deco-chat login`; "Sair da conta": the
//! person's logout). Its end still quits the app.

use serde::Deserialize;
use std::io::{BufRead, BufReader, Write};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use crate::tray_menu;
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Item {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub label: String,
    pub checked: Option<bool>,
    pub enabled: Option<bool>,
    #[serde(default)]
    pub sep: bool,
}

#[derive(Deserialize)]
struct Frame {
    menu: Vec<Item>,
    icon: Option<String>,
}

/// Whether the window is on screen (a restart brings it back the same way).
fn window_visible() -> bool {
    #[cfg(target_os = "macos")]
    return crate::mac::main_visible();
    #[cfg(not(target_os = "macos"))]
    true
}

/// `DECO_UPDATE_DEMO=offer|downloading[:<0..1>]|verifying|ready|later|failed|applying|flow`: the update card in that
/// state, nothing downloaded or applied (screenshots, the visual check). `flow` walks through a download in 8 s and
/// back, again and again.
fn demo(menu: &mut tray_menu::Menu) {
    let Ok(v) = std::env::var("DECO_UPDATE_DEMO") else { return };
    let (state, arg) = v.split_once(':').unwrap_or((&v, ""));
    menu.latest = demo_version();
    menu.line = tray_menu::Line::Checked;
    match state {
        "downloading" | "verifying" | "flow" => {
            menu.click_download();
            let f: f32 = arg.parse().unwrap_or(0.42);
            menu.downloaded((56_298_659.0 * f) as u64, 56_298_659);
            if state == "verifying" {
                menu.downloaded(56_298_659, 56_298_659);
                menu.verifying();
            }
        }
        "ready" | "later" => {
            menu.ready(&demo_version());
            if state == "later" {
                menu.click_later();
            }
        }
        "failed" => {
            menu.click_download();
            menu.download_failed();
        }
        "applying" => {
            menu.ready(&demo_version());
            menu.click_restart();
        }
        _ => {}
    }
}

/// The demo's new version: this build's with the patch one up, so the card shows whatever the app's version is.
fn demo_version() -> String {
    let v = env!("CARGO_PKG_VERSION");
    match v.rsplit_once('.').and_then(|(head, patch)| Some((head, patch.parse::<u64>().ok()?))) {
        Some((head, patch)) => format!("{head}.{}", patch + 1),
        None => v.into(),
    }
}

/// `flow`'s download at `t` seconds: 6 s of bytes, 1 s of checking, ready for 3 s, then again.
pub fn demo_flow(menu: &mut tray_menu::Menu, t: f32) {
    let t = t % 10.0;
    let total = 56_298_659u64;
    if t < 7.0 {
        if menu.line != tray_menu::Line::Downloading {
            menu.line = tray_menu::Line::Checked;
            menu.click_download();
        }
        let f = (t / 6.0).min(1.0);
        // a real download's pace: quick, a slow patch, quick again
        let eased = f - 0.08 * (f * std::f32::consts::TAU).sin();
        menu.downloaded((total as f32 * eased.clamp(0.0, 1.0)) as u64, total);
        if t >= 6.0 {
            menu.verifying();
        }
    } else if menu.line != tray_menu::Line::Staged {
        menu.ready(&demo_version());
    }
}

/// The core's open item (it would open the browser): here it shows the window.
pub const OPEN: &str = "open";
/// Ours, under it: the browser, through the core's own "open".
pub const BROWSER: &str = "desktop:browser";

/// A frame line from the core, or None (not a frame).
fn parse(line: &str) -> Option<(Vec<Item>, bool)> {
    let f: Frame = serde_json::from_str(line).ok()?;
    Some((f.menu, f.icon.as_deref() == Some("on")))
}

/// The core's update line when a click on it does something now: "Instalar atualização · <v>" (or "Tentar de novo"
/// after a failed one), "Pronto · Reiniciar agora", "Reabrir para concluir…". Not "Procurar atualizações",
/// "Atualizado", "Instalando…", "Baixando…".
pub fn update_item(menu: &[Item]) -> Option<&Item> {
    menu.iter().find(|i| !i.sep && matches!(i.id.as_str(), "update" | "relaunch" | "restart") && i.enabled != Some(false))
}

/// What the menu shows: the core's items, and "Abrir no navegador" after its open item.
pub fn with_browser(menu: &[Item]) -> Vec<Item> {
    let mut out = Vec::with_capacity(menu.len() + 1);
    for i in menu {
        out.push(i.clone());
        if !i.sep && i.id == OPEN {
            out.push(Item { id: BROWSER.into(), label: crate::i18n::tr("Abrir no navegador").into(), checked: None, enabled: None, sep: false });
        }
    }
    out
}

/// The CLI the app runs: `DECO_CHAT_TRAY_CORE` (or its old name; words split by spaces, the whole core command), else
/// `DECO_CHAT_TRAY_CLI` (tests: a fake CLI taken as the bundled one, so it is probed and given `watch …`), else the
/// `deco-chat` binary next to this app's executable (or its old name; the release, .github/workflows/release.yml,
/// ships it there).
enum Cli {
    Spec(Vec<String>),
    Bundled(std::path::PathBuf),
}

fn cli() -> Option<Cli> {
    if let Ok(spec) = std::env::var("DECO_CHAT_TRAY_CORE").or_else(|_| std::env::var("VIBEBOOK_TRAY_CORE")) {
        let words: Vec<String> = spec.split_whitespace().map(String::from).collect();
        return (!words.is_empty()).then_some(Cli::Spec(words));
    }
    if let Some(bin) = std::env::var_os("DECO_CHAT_TRAY_CLI") {
        // set, even empty: never the real CLI next to the executable (main.rs starts a scripted run's core on it)
        return (!bin.is_empty()).then(|| Cli::Bundled(bin.into()));
    }
    let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let found = ["deco-chat", "vibebook"].iter().map(|name| dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX))).find(|p| p.exists())?;
    Some(Cli::Bundled(found))
}

/// The core's command (tray/src/main.rs `core_command`): DECO_CHAT_TRAY_CORE's words as they are; else the bundled CLI
/// as `watch --app` (the menu built here, `own`, and a CLI that has it: `supports_app`) or `watch --menu`, with
/// DECO_CHAT_HERDR_DIR=<its dir> (its `hc`) and DECO_CHAT_TRAY_VERSION (`app_version`). Unlike the Tauri tray, never
/// `deco-chat tray` from PATH: the app has its own CLI, and a build without one (`cargo run`, a local
/// `scripts/bundle.sh` without `APP_CLI`) beside the installed app would be a second icon.
fn core_command(own: bool) -> Option<Command> {
    Some(no_window(match cli()? {
        Cli::Spec(words) => {
            let mut cmd = Command::new(&words[0]);
            cmd.args(&words[1..]);
            cmd
        }
        Cli::Bundled(bin) => {
            let mode = watch_mode(own, || bundled_mode(&bin, probe_cache(), supports_app));
            eprintln!("tray: deco-chat watch {mode}");
            bundled_command(&bin, mode)?
        }
    }))
}

/// The bundled CLI as `watch <mode>`, with DECO_CHAT_HERDR_DIR (its folder: its `hc`) and DECO_CHAT_TRAY_VERSION.
fn bundled_command(bin: &std::path::Path, mode: &str) -> Option<Command> {
    let dir = bin.parent()?.to_path_buf();
    let mut cmd = Command::new(bin);
    cmd.args(["watch", mode]).env("DECO_CHAT_HERDR_DIR", &dir).env("DECO_CHAT_TRAY_VERSION", app_version(&dir));
    Some(cmd)
}

/// `watch --app` (decocms/chat#909: the supervisor without a menu, ending with our stdin) when the menu is built here
/// and the CLI has it (`bundled`: `bundled_mode`); else `--menu` (the core's menu: `DECO_TRAY_MENU=0`, or an older CLI,
/// whose menu lines the menu built here ignores). The probe runs only when the menu is built here.
fn watch_mode(own: bool, bundled: impl FnOnce() -> &'static str) -> &'static str {
    if own { bundled() } else { "--menu" }
}

/// How long `deco-chat help watch` may take: a CLI that doesn't answer by then counts as one without `--app`. Typically
/// far less; the first run of a new binary can be slower (macOS checks it), and the log line says how long it took.
const PROBE_WAIT: Duration = Duration::from_secs(3);

/// Where the probe's answer is kept between launches (`DECO_CACHE_DIR`, else the OS cache dir in a normal run; None in
/// a scripted run without `DECO_CACHE_DIR`).
fn probe_cache() -> Option<std::path::PathBuf> {
    let dir = std::env::var_os("DECO_CACHE_DIR").map(std::path::PathBuf::from);
    dir.or_else(|| crate::cache_on().then(dirs::cache_dir).flatten().map(|d| d.join("deco-chat-desktop"))).map(|d| d.join("watch-app.txt"))
}

/// The binary as the probe saw it: path, size and modification time (an update replaces it: another key).
fn cli_key(bin: &std::path::Path) -> Option<String> {
    let m = std::fs::metadata(bin).ok()?;
    let at = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    Some(format!("{}\t{}\t{at}", bin.display(), m.len()))
}

/// The bundled CLI's mode with the menu built here, never waiting on the CLI at start: the answer kept for this very
/// binary (`cache`: `<key>\t<1|0>`), else `--menu` now (every CLI has it; from decocms/chat#911 on it is `--app`'s old
/// name, and before #909 the core's menu, whose lines the menu built here ignores) while `probe` runs on a thread and
/// keeps its answer for the next launch. No cache file (a scripted run): the probe at start, as before (bounded).
fn bundled_mode(bin: &std::path::Path, cache: Option<std::path::PathBuf>, probe: fn(&std::path::Path) -> Option<bool>) -> &'static str {
    let mode = |yes: bool| if yes { "--app" } else { "--menu" };
    let Some(file) = cache else { return mode(probe(bin).unwrap_or(false)) };
    let Some(key) = cli_key(bin) else { return "--menu" };
    let kept = std::fs::read_to_string(&file).ok().and_then(|s| s.trim_end().rsplit_once('\t').filter(|(k, _)| *k == key).map(|(_, v)| v == "1"));
    if let Some(yes) = kept {
        return mode(yes);
    }
    let bin = bin.to_path_buf();
    std::thread::spawn(move || {
        // only an answer is kept: a probe that timed out or failed to start (a busy first run) probes again next time
        let Some(yes) = probe(&bin) else { return };
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // whole or not at all (a second app writing too, a crash): a temp file of this process, then a rename
        let tmp = file.with_extension(format!("tmp{}", std::process::id()));
        if std::fs::write(&tmp, format!("{key}\t{}\n", if yes { 1 } else { 0 })).is_ok() {
            let _ = std::fs::rename(&tmp, &file);
        }
    });
    "--menu"
}

/// Whether the bundled CLI has `watch --app`: its `help watch` names it; None when the help gave no answer (it didn't
/// start, failed or timed out). The help prints and exits; it starts no runner and installs nothing (the CLI's start-up
/// bookkeeping is the same as any command's).
fn supports_app(bin: &std::path::Path) -> Option<bool> {
    let started = Instant::now();
    let yes = probe_help(Command::new(bin), PROBE_WAIT).map(|help| names_app(&help));
    let said = match yes {
        Some(true) => "names --app",
        Some(false) => "has no --app",
        None => "gave no answer",
    };
    eprintln!("tray: deco-chat help watch {said} in {} ms", started.elapsed().as_millis());
    yes
}

/// `cmd help watch`'s stdout, or None when it doesn't start, fails, or hasn't printed and exited within `wait` (then
/// it is killed and reaped).
fn probe_help(mut cmd: Command, wait: Duration) -> Option<String> {
    use std::io::Read;
    let deadline = Instant::now() + wait;
    cmd.args(["help", "watch"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = no_window(cmd).spawn().ok()?;
    let Some(mut out) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    };
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut b = Vec::new();
        let ok = out.read_to_end(&mut b).is_ok();
        let _ = tx.send(ok.then(|| String::from_utf8_lossy(&b).into_owned()));
    });
    let help = rx.recv_timeout(deadline.saturating_duration_since(Instant::now())).ok().flatten();
    // its stdout closed: it should be exiting; still bounded by the same deadline
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if help.is_some() && Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    help.filter(|_| status.is_some_and(|s| s.success()))
}

/// `watch`'s usage line (`  deco-chat watch [--verbose] [--json] [--menu | --app]`) names the flag `--app` (not
/// `--apple`; an older CLI's whole help had `deco-chat herdr --app`, another command's).
fn names_app(help: &str) -> bool {
    help.lines().filter(|l| l.trim_start().starts_with("deco-chat watch ")).any(|l| {
        l.match_indices("--app").any(|(i, m)| !l[i + m.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '-' || c == '_'))
    })
}

/// The agents' login ("Entrar no deco.chat…" of the menu built here): the bundled CLI's `login` (its own loopback OAuth,
/// `session.json`), or DECO_CHAT_TRAY_CORE's words + `login` (tests: bench/fake-core.sh writes a fake session).
fn login_command() -> Option<Command> {
    let mut cmd = cli_command()?;
    // nothing of it reaches the log (the browser's link, whatever it prints): its exit code says how it went
    cmd.arg("login").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    Some(no_window(cmd))
}

/// The bundled CLI (or DECO_CHAT_TRAY_CORE's words), no arguments yet.
fn cli_command() -> Option<Command> {
    Some(match cli()? {
        Cli::Spec(words) => {
            let mut cmd = Command::new(&words[0]);
            cmd.args(&words[1..]);
            cmd
        }
        Cli::Bundled(bin) => Command::new(bin),
    })
}

/// This computer's CLI never had a session: no `session.json` in its home (a first run, or after `deco-chat logout`).
fn cli_first(home: &std::path::Path) -> bool {
    !home.join("session.json").exists()
}

/// The CLI's session ran out (`expires_at`, ms, passed): its runner refreshes it well before, so a session still out
/// after a minute is one the CLI could not refresh.
fn cli_session_stale(home: &std::path::Path, now_ms: u64) -> bool {
    let Ok(raw) = std::fs::read_to_string(home.join("session.json")) else { return false };
    let v: serde_json::Value = serde_json::from_str(&raw).unwrap_or_default();
    v["expires_at"].as_u64().is_some_and(|e| e + 60_000 < now_ms)
}

/// Windows: a console program started from this (windowed) app would open a console window; CREATE_NO_WINDOW.
#[cfg_attr(not(windows), allow(unused_mut))]
fn no_window(mut cmd: Command) -> Command {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
    cmd
}

/// The app's version for the core (its version line; the update line compares it with the newest deco.chat release,
/// /api/tray/latest, and with the app on disk): the bundle's CFBundleShortVersionString (`exe_dir` is Contents/MacOS;
/// the release sets it to Cargo.toml's version), else the one the build was given (`DECO_CHAT_APP_VERSION`: scripts/package.sh on Windows and
/// Linux, which have no Info.plist), else this crate's.
fn app_version(exe_dir: &std::path::Path) -> String {
    std::fs::read_to_string(exe_dir.join("../Info.plist"))
        .ok()
        .and_then(|p| crate::app_update::plist_version(&p))
        .unwrap_or_else(|| option_env!("DECO_CHAT_APP_VERSION").unwrap_or(env!("CARGO_PKG_VERSION")).into())
}

/// The version people see (the sidebar foot's corner): `app_version` of this executable's bundle, read once.
pub fn shown_version() -> &'static str {
    static V: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    V.get_or_init(|| {
        let dir = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.to_path_buf())).unwrap_or_default();
        app_version(&dir)
    })
}

/// The deco look for the Herdr app (herdr.dev): `herdr/` ships in the bundle's Contents/Resources/herdr (scripts/bundle.sh),
/// and at launch it goes into ~/.config/herdr-app (or $HERDR_APP_HOME) when Herdr is set up there and the copy there is
/// of another app version (stamp `mods/deco/.installed`). herdr/install.sh copies deco's own files only: it never
/// switches the shown layout or theme, and never touches settings.json or keys.json. In the background; once per
/// version. Not on Windows (a sh script) nor where the bundle has no Resources/herdr (`cargo run`, AppImage).
pub fn install_herdr_look() {
    let Some(exe_dir) = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.to_path_buf())) else { return };
    let dest = match std::env::var_os("HERDR_APP_HOME") {
        Some(d) => std::path::PathBuf::from(d),
        None => match std::env::var_os("HOME") {
            Some(h) => std::path::Path::new(&h).join(".config/herdr-app"),
            None => return,
        },
    };
    let src = exe_dir.join("../Resources/herdr");
    if cfg!(windows) || !src.join("install.sh").exists() {
        return;
    }
    let version = app_version(&exe_dir);
    // Herdr can be installed after this app: look again every 5 minutes until its folder shows up (one stat each).
    std::thread::spawn(move || loop {
        if dest.is_dir() {
            if let Some((ok, first)) = herdr_look(&src, &dest, &version) {
                eprintln!("herdr: deco look {version} {}", if ok { "installed" } else { "not installed (install.sh failed)" });
                // the first time on this computer: say so, a click switches Herdr to it (mac.rs HERDR_LOOK)
                #[cfg(target_os = "macos")]
                if ok && first {
                    crate::mac::banner(crate::mac::Banner {
                        id: crate::mac::HERDR_LOOK.into(),
                        group: "herdr".into(),
                        title: crate::i18n::tr("Tema deco.chat no Herdr").into(),
                        body: crate::i18n::tr("Clique pra usar o layout deco no app Herdr.").into(),
                        sound: false,
                    });
                }
                #[cfg(not(target_os = "macos"))]
                let _ = first;
            }
            return;
        }
        std::thread::sleep(std::time::Duration::from_secs(300));
    });
}

/// Runs `src/install.sh` into `dest` unless `dest` has this version's stamp: None when it was already there, else
/// (it worked, no stamp of any version was there before: the first install on this computer).
fn herdr_look(src: &std::path::Path, dest: &std::path::Path, version: &str) -> Option<(bool, bool)> {
    let stamp = dest.join("mods/deco/.installed");
    let before = std::fs::read_to_string(&stamp).ok();
    if before.as_deref().is_some_and(|v| v.trim() == version) {
        return None;
    }
    let ok = Command::new("/bin/sh")
        .arg(src.join("install.sh"))
        .env("HERDR_APP_HOME", dest)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    Some((ok && std::fs::write(&stamp, version).is_ok(), before.is_none()))
}

/// Set before a close that must really quit (the update's reopen, a timed run): otherwise closing hides.
static QUIT: AtomicBool = AtomicBool::new(false);

/// Closes the window and quits, even with the menu bar icon.
pub fn quit(ctx: &egui::Context) {
    QUIT.store(true, Ordering::Relaxed);
    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
}

/// Whether `quit` was asked (a close then really closes).
pub fn quitting() -> bool {
    QUIT.load(Ordering::Relaxed)
}

/// Shows the window with its Dock icon (un-minimized); `focus` brings it forward (never in scripted runs).
/// Always the root window: called from the panel's pass or from win.rs's wake thread, `send_viewport_cmd` would aim
/// at whichever viewport is drawing.
pub fn show(ctx: &egui::Context, focus: bool) {
    eprintln!("tray: show the window");
    ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Minimized(false));
    show_window(ctx, focus);
}

/// Hides the window and its Dock icon: the app stays in the menu bar.
pub fn hide(ctx: &egui::Context) {
    eprintln!("tray: hide the window (menu bar only)");
    #[cfg(target_os = "macos")]
    let _ = ctx;
    #[cfg(target_os = "macos")]
    crate::mac::hide_window();
    #[cfg(not(target_os = "macos"))]
    ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Visible(false));
}

/// The window on screen: macOS through the app (mac.rs: Dock icon, unhide); elsewhere the window itself.
pub fn show_window(ctx: &egui::Context, focus: bool) {
    #[cfg(target_os = "macos")]
    let _ = ctx;
    #[cfg(target_os = "macos")]
    crate::mac::show_window(focus);
    #[cfg(not(target_os = "macos"))]
    {
        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Visible(true));
        if focus {
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
        }
    }
}

/// The core's process as the app talks to it: its stdin (clicks), its menu lines, the last line it wrote on stderr.
struct Core {
    stdin: ChildStdin,
    frames: Receiver<Option<(Vec<Item>, bool)>>,
    /// Its last stderr line (it is also copied to the app's log): what a failed start says.
    last_err: std::sync::Arc<std::sync::Mutex<String>>,
    started: Instant,
    /// The app asked it to end (Sair, a restart): its end is not a failure.
    ending: bool,
}

/// A core that ends this soon after its start failed to start (paper cut 16): the window stays with the error.
pub const CORE_START_WINDOW: Duration = Duration::from_secs(20);

/// Starts the core (`cmd`) with its stdout read on a thread (menu lines, then None when it ends) and its stderr copied
/// to the app's log, its last line kept.
fn spawn_core(mut cmd: Command, ctx: &egui::Context) -> Option<Core> {
    let mut child = match cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("tray: no menu bar core ({:?}): {e}", cmd.get_program());
            return None;
        }
    };
    let stdin = child.stdin.take()?;
    let stdout = child.stdout.take()?;
    let last_err = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    if let Some(err) = child.stderr.take() {
        let keep = last_err.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                eprintln!("{line}");
                if !line.trim().is_empty() {
                    *keep.lock().unwrap() = line.trim().chars().take(300).collect();
                }
            }
        });
    }
    let (tx, frames) = channel();
    let wake = ctx.clone();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Some(f) = parse(&line) {
                tx.send(Some(f)).ok();
                wake.request_repaint();
            }
        }
        let status = child.wait();
        eprintln!("tray: the core ended ({status:?})");
        tx.send(None).ok();
        wake.request_repaint();
    });
    Some(Core { stdin, frames, last_err, started: Instant::now(), ending: false })
}

/// What the end of the core means: within `CORE_START_WINDOW` of its start, and not asked for, it failed to start
/// (the window shows why, with "Tentar de novo"); later it is the old rule (the app quits with it, and the LaunchAgent
/// / systemd unit starts both again).
pub fn core_end(asked: bool, ran: Duration) -> Act {
    if !asked && ran < CORE_START_WINDOW { Act::CoreFailed } else { Act::Quit }
}

pub struct Tray {
    core: Core,
    clicks: Receiver<String>,
    click_tx: std::sync::mpsc::Sender<String>,
    icon: Option<TrayIcon>,
    /// Clicks on the icon (the panel, panel.rs): the icon's rect, physical pixels [x, y, w, h], top-left origin.
    panel: Receiver<[f32; 4]>,
    panel_tx: std::sync::mpsc::Sender<[f32; 4]>,
    /// The menu as drawn (without our "Abrir no navegador"): the core's last one, or the one built here.
    pub menu: Vec<Item>,
    lit: Option<bool>,
    /// The menu built here (the default); None: the core's (`DECO_TRAY_MENU=0`).
    own: Option<Own>,
    /// What the next tick does (a click that quits: Reabrir, Sair).
    pending: Option<Act>,
    own_menu: bool,
    wake: egui::Context,
    /// The core failed to start: its last words (the window shows them with "Tentar de novo").
    pub down: Option<String>,
}

/// What the frame should do after `tick`.
#[derive(Debug, PartialEq)]
pub enum Act {
    Show,
    Quit,
    /// "Sair da conta": the account's rooms leave the screen, memory and disk, as for another account (main.rs).
    SignedOut,
    /// The core ended right after its start (herdr-core or the CLI could not run): the window shows it, never a silent
    /// quit (paper cut 16).
    CoreFailed,
}

/// What the menu built here hears from its threads.
enum Event {
    /// `/api/tray/latest` answered (None: no version): for a click's check (`loud`) or the quiet one (with its count).
    Latest { loud: bool, seen: u64, latest: Option<crate::updater::Release> },
    /// The staging worker of download `n` (updater.rs `stage`).
    Stage(u64, crate::updater::Step),
    /// setup.sh ended (install `n`): it stopped before it replaced this app.
    SetupEnded(u64),
    /// 5 minutes after install `n` started and this app still runs: check again.
    Recheck(u64),
    /// The agents' login ended (`deco-chat login`), true = exit 0: read the CLI's session again.
    LoginEnded(bool),
}

/// The menu built here (tray_menu.rs) and the work behind its clicks (app_update.rs).
struct Own {
    menu: tray_menu::Menu,
    who: tray_menu::Who,
    /// The CLI's folder (its session, app-update.log, app-updated.json).
    home: std::path::PathBuf,
    /// macOS: this app's bundle (Reabrir).
    bundle: Option<std::path::PathBuf>,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    wake: egui::Context,
    next_quiet: Instant,
    next_read: Instant,
    logging_in: bool,
    /// A `deco-chat call inbox` (an older CLI's way to say its login is gone) ran last then.
    probed: Option<Instant>,
    /// The banner "the agents are disconnected" was posted (once a run).
    told: bool,
    /// Installs started (a Recheck of an older one is dropped).
    installs: u64,
    /// setup.sh still runs: no second install, no recheck over it.
    setup_running: bool,
    /// Where this app stages updates (updater.rs); None: setup.sh / the download page, as before.
    plan: Option<crate::updater::Plan>,
    /// The newest release read (its files' links).
    release: Option<crate::updater::Release>,
    /// Downloads started (a step of an older one is dropped).
    stages: u64,
    /// `DECO_UPDATE_DEMO=flow`: when it started.
    demo_flow: Option<Instant>,
}

impl Own {
    fn new(ctx: &egui::Context, app: &str, updated: Option<(String, u64)>) -> Own {
        let (tx, rx) = channel();
        let exe = std::env::current_exe().unwrap_or_default();
        let mut menu = tray_menu::Menu::new(app);
        if let Some((to, at)) = updated {
            menu.updated(&to, at, crate::live_ui::now_ms() as u64, Instant::now());
        }
        let home = crate::app_update::cli_home();
        // a version staged by an earlier run (its restart was put off): ready at once
        let plan = crate::updater::Plan::here();
        if let Some(p) = &plan {
            let staged = p.staged_version();
            let old = staged.as_ref().is_some_and(|v| !crate::app_update::newer(v, &menu.app));
            if let Some(v) = staged.filter(|_| !old) {
                eprintln!("update: deco.chat {v} is staged in {}", p.dir.display());
                menu.ready(&v);
            }
            // the bundle an update left aside, once nothing runs from it; a staged version this app already is (or
            // passed) goes too
            let p = p.clone();
            std::thread::spawn(move || if old { p.clear() } else { p.clear_previous() });
        }
        demo(&mut menu);
        // the menu redraws as time passes ("Atualizado" → "Procurar…", the CLI's session, a reopen waiting) also while
        // the window is hidden: a frame every 15 s, as the core's menu line did
        let wake = ctx.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(15));
            wake.request_repaint();
        });
        Own {
            menu,
            who: tray_menu::Who { person: None, cli: crate::app_update::cli_account(&home), relogin: tray_menu::Relogin::Fine, first: cli_first(&home) },
            home,
            bundle: if cfg!(target_os = "macos") { crate::app_update::bundle_of(&exe) } else { None },
            tx,
            rx,
            wake: ctx.clone(),
            next_quiet: Instant::now(),
            next_read: Instant::now(),
            logging_in: false,
            probed: None,
            told: false,
            installs: 0,
            setup_running: false,
            plan,
            release: None,
            stages: 0,
            demo_flow: std::env::var("DECO_UPDATE_DEMO").is_ok_and(|v| v == "flow").then(Instant::now),
        }
    }

    fn send_later(&self, after: Duration, e: Event) {
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        std::thread::spawn(move || {
            std::thread::sleep(after);
            tx.send(e).ok();
            wake.request_repaint();
        });
    }

    /// Reads `/api/tray/latest` on a thread.
    fn fetch(&self, loud: bool, seen: u64) {
        let (tx, wake, origin) = (self.tx.clone(), self.wake.clone(), crate::jobs::origin());
        std::thread::spawn(move || {
            let latest = crate::app_update::fetch_release(&origin);
            eprintln!("update: newest deco.chat {}", latest.as_ref().map_or("not read", |r| r.version.as_str()));
            tx.send(Event::Latest { loud, seen, latest }).ok();
            wake.request_repaint();
        });
    }

    /// Time passes and threads answer: the menu to draw and the icon's state.
    fn tick(&mut self) -> (Vec<Item>, bool) {
        let now = Instant::now();
        while let Ok(e) = self.rx.try_recv() {
            match e {
                Event::Latest { loud, seen, latest } => {
                    let version = latest.as_ref().map(|r| r.version.clone());
                    if latest.is_some() {
                        self.release = latest;
                    }
                    if loud { self.menu.checked(version, now) } else { self.menu.quiet(seen, version, now) }
                }
                Event::Stage(n, step) if n == self.stages => match step {
                    crate::updater::Step::Bytes { got, total } => self.menu.downloaded(got, total),
                    crate::updater::Step::Verifying => self.menu.verifying(),
                    crate::updater::Step::Ready(v) => self.menu.ready(&v),
                    crate::updater::Step::Failed(e) => {
                        eprintln!("update: the download failed: {e}");
                        self.menu.download_failed();
                    }
                },
                Event::Stage(..) => {}
                Event::SetupEnded(n) if n == self.installs => {
                    self.setup_running = false;
                    self.menu.setup_ended();
                }
                // 5 minutes on and this app still runs: check again, unless setup.sh is still at it (its end says)
                Event::Recheck(n) if n == self.installs && !self.setup_running => self.check(),
                Event::SetupEnded(_) | Event::Recheck(_) => {}
                Event::LoginEnded(ok) => {
                    self.logging_in = false;
                    self.next_read = now;
                    if self.who.relogin != tray_menu::Relogin::Fine {
                        // a new session.json: the CLI's watch restarts the runner by itself
                        if ok {
                            crate::api::CLI_REFUSED.store(false, std::sync::atomic::Ordering::Relaxed);
                        }
                        self.who.relogin = if ok { tray_menu::Relogin::Fine } else { tray_menu::Relogin::Failed };
                    }
                }
            }
        }
        // without a click: at start and every hour; it only lights "Instalar atualização"
        if now >= self.next_quiet {
            self.next_quiet = now + tray_menu::QUIET_EVERY;
            if let Some(seen) = self.menu.quiet_start() {
                self.fetch(false, seen);
            }
        }
        if let Some(t0) = self.demo_flow {
            demo_flow(&mut self.menu, t0.elapsed().as_secs_f32());
            self.wake.request_repaint_after(Duration::from_millis(50));
        }
        self.menu.tick(now);
        if now >= self.next_read {
            self.next_read = now + Duration::from_secs(15);
            self.who.cli = crate::app_update::cli_account(&self.home);
            self.who.first = cli_first(&self.home);
            self.read_relogin(now);
            self.menu.on_disk = self.bundle.as_deref().map(|b| crate::app_update::on_disk(b, &self.menu.app)).unwrap_or_default();
        }
        (self.menu.items(&self.who), tray_menu::Menu::icon_on(&self.who))
    }

    fn check(&mut self) {
        if self.menu.click_check() {
            self.fetch(true, 0);
        }
    }

    /// "Instalar atualização": where this app stages updates, the download beside it (updater.rs); else setup.sh
    /// (macOS; Linux's AppImage) or the download page (Windows; a .deb).
    fn update(&mut self) {
        if self.setup_running {
            return;
        }
        if let Some(url) = self.asset() {
            return self.download(url);
        }
        let Some(to) = self.menu.click_update() else { return };
        let origin = crate::jobs::origin();
        if crate::app_update::how_here() == crate::app_update::How::Page {
            eprintln!("update: opening {origin}/download");
            let _ = crate::open_url(&format!("{origin}/download"));
            self.menu.page_opened();
            return;
        }
        // a script from the server runs here: only over https (or loopback, local dev); scripted runs (tests) only
        // from a loopback origin (a fake setup.sh), never the real one
        if !crate::app_update::trusted(&origin, crate::cache_on()) {
            eprintln!("update: setup.sh not run from {origin} (https only; loopback in scripted runs)");
            self.menu.setup_ended();
            return;
        }
        self.installs += 1;
        let n = self.installs;
        let setup = crate::app_update::Setup::here(&origin);
        eprintln!("update: setup.sh from {origin} ({} -> {to}), log in {}", self.menu.app, setup.log_file().display());
        match setup.start(&self.menu.app, &to, crate::live_ui::now_ms() as u64) {
            Ok(mut child) => {
                self.setup_running = true;
                let (tx, wake) = (self.tx.clone(), self.wake.clone());
                std::thread::spawn(move || {
                    // bounded: a hung setup.sh is killed (by its pid) and the line offers "Tentar de novo"
                    match crate::app_update::wait_setup(&mut child, crate::app_update::SETUP_LIMIT) {
                        Some(status) => {
                            let code = status.code().map_or("?".to_string(), |c| c.to_string());
                            setup.note(&format!("exit {code}"));
                            eprintln!("update: setup.sh ended ({code}) before it replaced this app");
                        }
                        None => {
                            let mins = crate::app_update::SETUP_LIMIT.as_secs() / 60;
                            setup.note(&format!("still running after {mins} min: killed"));
                            eprintln!("update: setup.sh still ran after {mins} min: killed");
                        }
                    }
                    tx.send(Event::SetupEnded(n)).ok();
                    wake.request_repaint();
                });
                self.send_later(tray_menu::RECHECK_AFTER, Event::Recheck(n));
            }
            Err(e) => {
                setup.note(&format!("error: {e}"));
                eprintln!("update: setup.sh did not start: {e}");
                self.menu.setup_ended();
            }
        }
    }

    /// The release file this app stages, when it stages updates and the newest release has one it trusts.
    fn asset(&self) -> Option<String> {
        let plan = self.plan.as_ref()?;
        let release = self.release.as_ref().filter(|r| r.version == self.menu.latest)?;
        let url = release.assets.get(plan.key)?;
        crate::updater::trusted_asset(url, &crate::jobs::origin()).then(|| url.clone())
    }

    /// The download on a worker thread: progress, then ready (or failed), as `Event::Stage`.
    fn download(&mut self, url: String) {
        let (Some(plan), Some(to)) = (self.plan.clone(), self.menu.click_download()) else { return };
        self.stages += 1;
        let n = self.stages;
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        eprintln!("update: downloading deco.chat {to} from {url} into {}", plan.dir.display());
        std::thread::spawn(move || {
            let mut on = |step: crate::updater::Step| {
                tx.send(Event::Stage(n, step)).ok();
                wake.request_repaint();
            };
            if let Err(e) = crate::updater::stage(&plan, &to, &url, &mut on) {
                on(crate::updater::Step::Failed(e));
            }
        });
    }

    /// "Reiniciar agora": the staged version goes in once this app has ended the normal way (its room, thread and
    /// window saved by eframe), then it opens again (`reopen`). True when the caller should quit now.
    fn restart(&mut self, reopen: crate::updater::Reopen) -> bool {
        let Some(plan) = self.plan.clone() else { return false };
        let Some(to) = self.menu.click_restart() else { return false };
        let log = self.home.join("app-update.log");
        match crate::updater::apply(&plan, reopen, &log) {
            Ok(()) => {
                // the new app says "Atualizado" (app-updated.json, as after setup.sh)
                let _ = crate::app_update::write_updated(&self.home, &to, crate::live_ui::now_ms() as u64);
                eprintln!("update: restarting into deco.chat {to}");
                true
            }
            Err(e) => {
                eprintln!("update: the restart did not start: {e}");
                self.menu.restart_failed();
                false
            }
        }
    }

    /// A normal quit with a version staged: it goes in once this app has ended (no reopen). Not on Windows (its .msi
    /// asks for an administrator: only on a click).
    fn apply_on_quit(&mut self) {
        let Some(plan) = self.plan.clone() else { return };
        if self.menu.line != tray_menu::Line::Staged || matches!(plan.target, crate::updater::Target::Msi(_)) {
            return;
        }
        let to = self.menu.staged.clone();
        match crate::updater::apply(&plan, crate::updater::Reopen::No, &self.home.join("app-update.log")) {
            Ok(()) => {
                let _ = crate::app_update::write_updated(&self.home, &to, crate::live_ui::now_ms() as u64);
                self.menu.line = tray_menu::Line::Applying;
                eprintln!("update: deco.chat {to} goes in as the app quits");
            }
            Err(e) => eprintln!("update: not applied on quit: {e}"),
        }
    }

    /// "Entrar no deco.chat…" / "Reconectar": the agents' login, the bundled `deco-chat login` (not the window's person
    /// login). It opens the browser itself and waits on its loopback callback; only a click starts it.
    fn login(&mut self) {
        if self.logging_in {
            return;
        }
        let failed = |o: &mut Own| {
            if o.who.relogin != tray_menu::Relogin::Fine {
                o.who.relogin = tray_menu::Relogin::Failed;
            }
        };
        let Some(mut cmd) = login_command() else { return failed(self) };
        match cmd.spawn() {
            Ok(mut child) => {
                self.logging_in = true;
                if self.who.relogin != tray_menu::Relogin::Fine {
                    self.who.relogin = tray_menu::Relogin::Opening;
                }
                let (tx, wake) = (self.tx.clone(), self.wake.clone());
                std::thread::spawn(move || {
                    let status = child.wait();
                    eprintln!("tray: deco-chat login ended ({status:?})");
                    tx.send(Event::LoginEnded(status.is_ok_and(|s| s.success()))).ok();
                    wake.request_repaint();
                });
            }
            Err(e) => {
                eprintln!("tray: deco-chat login did not start: {e}");
                failed(self);
            }
        }
    }

    /// Every read (15 s): is the agents' login refused? The CLI's `needs-login.json`, else (an older CLI) what its
    /// last failed call said; a session that ran out unrefreshed is asked once a minute with `deco-chat call inbox`
    /// (on a thread; it also clears the state when the CLI answers again).
    fn read_relogin(&mut self, now: Instant) {
        use std::sync::atomic::Ordering::Relaxed;
        let marker = self.home.join("needs-login.json").exists();
        let stale = !marker && cli_session_stale(&self.home, crate::live_ui::now_ms() as u64);
        if (stale || crate::api::CLI_REFUSED.load(Relaxed)) && !self.logging_in && self.probed.is_none_or(|t| now >= t + Duration::from_secs(60)) {
            self.probed = Some(now);
            if let Some(mut cmd) = cli_command() {
                cmd.args(["call", "inbox"]).stdin(Stdio::null());
                let mut cmd = no_window(cmd);
                let wake = self.wake.clone();
                std::thread::spawn(move || {
                    crate::api::cli_call_said(cmd.output());
                    wake.request_repaint();
                });
            }
        }
        let refused = marker || crate::api::CLI_REFUSED.load(Relaxed);
        match (refused, self.who.relogin) {
            (true, tray_menu::Relogin::Fine) => {
                eprintln!("tray: the CLI's login was refused; its agents are off until Reconectar");
                self.who.relogin = tray_menu::Relogin::Needed;
                self.tell();
            }
            (false, tray_menu::Relogin::Needed | tray_menu::Relogin::Failed) => self.who.relogin = tray_menu::Relogin::Fine,
            _ => {}
        }
    }

    /// One banner, the first time a run sees the agents' login refused (never the browser: that takes a click).
    fn tell(&mut self) {
        if std::mem::replace(&mut self.told, true) {
            return;
        }
        #[cfg(target_os = "macos")]
        if crate::mac::banners_supported() {
            // a first run (no session ever) is asked to connect, not told its login expired (paper cut 1)
            let (title, _) = tray_menu::relogin_words(self.who.first);
            let body = if self.who.first { crate::i18n::tr("Clique em Conectar no deco.chat.") } else { crate::i18n::tr("Clique em Reconectar no deco.chat.") };
            crate::mac::banner(crate::mac::Banner {
                id: "cli-relogin".into(),
                group: "cli-relogin".into(),
                title: title.into(),
                body: body.into(),
                sound: false,
            });
        }
    }
}

impl Tray {
    /// Starts the core; None (logged) when it can't run: the app works as before, without a menu bar icon.
    /// Main thread, after the event loop started (App::new).
    pub fn start(ctx: &egui::Context) -> Option<Tray> {
        let own_menu = tray_menu::enabled();
        let cmd = core_command(own_menu)?;
        // the menu built here: an update's note (app-updated.json) is read before the core starts (an older
        // `watch --menu` deletes it first), and the app's CLI is linked on PATH (the CLI's linkCli)
        let own = own_menu.then(|| {
            let updated = crate::app_update::take_updated(&crate::app_update::cli_home());
            #[cfg(target_os = "macos")]
            link_own_cli();
            let exe_dir = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.to_path_buf())).unwrap_or_default();
            eprintln!("tray: the menu is built here (DECO_TRAY_MENU=0: the CLI's)");
            Own::new(ctx, &app_version(&exe_dir), updated)
        });
        let core = spawn_core(cmd, ctx)?;
        // muda calls this on the main thread when an item is clicked; the frame acts on it
        let (click_tx, clicks) = channel();
        let (tx, wake) = (click_tx.clone(), ctx.clone());
        MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
            tx.send(e.id.0).ok();
            wake.request_repaint();
        }));
        // a click, left or right, opens the panel (panel.rs: it has the menu's items); Linux (ksni) keeps the menu
        let (panel_tx, panel) = channel();
        let (tx, wake) = (panel_tx.clone(), ctx.clone());
        TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
            if let Some(rect) = panel_click(&e) {
                tx.send(rect).ok();
                wake.request_repaint();
            }
        }));
        let loading = [Item { id: "loading".into(), label: "deco.chat…".into(), checked: None, enabled: Some(false), sep: false }];
        let icon = TrayIconBuilder::new()
            .with_id("main")
            .with_icon(icon(false))
            .with_icon_as_template(true)
            .with_tooltip("deco.chat")
            .with_menu(Box::new(menu_of(&loading)))
            .with_menu_on_left_click(cfg!(target_os = "linux"))
            .with_menu_on_right_click(cfg!(target_os = "linux"))
            .build()
            .map_err(|e| eprintln!("tray: no menu bar icon: {e}"))
            .ok();
        let mut t = Tray { core, clicks, click_tx, icon, panel, panel_tx, menu: vec![], lit: None, own, pending: None, own_menu, wake: ctx.clone(), down: None };
        if let Some(o) = t.own.as_mut() {
            let (menu, on) = o.tick();
            t.draw(menu, on);
        }
        Some(t)
    }

    /// The person signed in in the window (the menu's account line and "Sair da conta"), each frame.
    pub fn set_person(&mut self, person: Option<String>) {
        if let Some(o) = self.own.as_mut() {
            o.who.person = person.filter(|p| !p.is_empty());
        }
    }

    /// An event on the icon as the menu bar sends it (tests: DECO_TRAY_CLICK's `left` / `right`).
    pub fn icon_event(&self, e: &TrayIconEvent) {
        if let Some(rect) = panel_click(e) {
            self.panel_tx.send(rect).ok();
        }
    }

    /// Draws `menu` in the menu bar's menu (only when it changed) and lights the icon.
    fn draw(&mut self, menu: Vec<Item>, on: bool) {
        if self.own.is_some() && menu != self.menu {
            // what the menu says, once per change (the log, and the scripted tray steps' check)
            let rows: Vec<&str> = menu.iter().filter(|i| !i.sep).map(|i| i.label.as_str()).collect();
            eprintln!("tray: menu [{}] icon {}", rows.join(" | "), if on { "on" } else { "off" });
        }
        if let Some(t) = &self.icon {
            if self.own.is_none() || menu != self.menu {
                t.set_menu(Some(Box::new(menu_of(&with_browser(&menu)))));
            }
            if self.lit != Some(on) {
                t.set_icon(Some(icon(on))).ok();
                t.set_icon_as_template(true);
                self.lit = Some(on);
            }
        }
        self.menu = menu;
    }

    /// Each frame (also while the window is hidden): redraw the menu on a new frame line (or as the menu built here
    /// changes), act on clicks.
    pub fn tick(&mut self) -> Option<Act> {
        let mut act = self.pending.take();
        while let Ok(f) = self.core.frames.try_recv() {
            match f {
                // the menu built here ignores the core's lines
                Some(_) if self.own.is_some() => {}
                Some((menu, on)) => self.draw(menu, on),
                // the core ended (Sair, a crash): the app quits with it, as always, so the agents' supervisor never
                // stops while the menu looks fine (the LaunchAgent / systemd unit starts both again). Right after its
                // start, it failed to start: the window says so, with "Tentar de novo".
                None => match core_end(self.core.ending, self.core.started.elapsed()) {
                    Act::CoreFailed => {
                        let why = self.core.last_err.lock().unwrap().clone();
                        eprintln!("tray: the core failed to start: {why}");
                        self.down = Some(why);
                        return Some(Act::CoreFailed);
                    }
                    a => return Some(a),
                },
            }
        }
        while let Ok(id) = self.clicks.try_recv() {
            self.click(&id);
            act = self.pending.take().or(act);
        }
        // after the clicks, so a click's state ("Procurando…", "Instalando…") draws on its own frame
        if let Some(o) = self.own.as_mut() {
            let (menu, on) = o.tick();
            self.draw(menu, on);
        }
        act
    }

    /// The newest click on the icon since the last call: the icon's rect (physical pixels [x, y, w, h]).
    pub fn panel_click(&self) -> Option<[f32; 4]> {
        self.panel.try_iter().last()
    }

    /// Whether the menu bar took the icon (close-to-tray and `--menu-bar` need a way back).
    pub fn has_icon(&self) -> bool {
        self.icon.is_some()
    }

    /// A click on a menu item, as if from the menu (tests: DECO_TRAY_CLICK).
    pub fn menu_click(&self, id: &str) {
        self.click_tx.send(id.to_string()).ok();
    }

    /// A click on the item `id` (the menu, the panel's rows, the sidebar's Nova versão row). The core's menu: open
    /// shows this window, our browser item sends the core its open, the rest go to the core. The menu built here acts
    /// itself.
    pub fn click(&mut self, id: &str) {
        let route = route(self.own.is_some(), id);
        if self.own.is_some() {
            eprintln!("tray: {id}");
        }
        if let Some(a) = act_after(&route) {
            self.pending = Some(a);
        }
        match route {
            Route::Show => {}
            Route::Core(id) => self.send(&id),
            Route::Browser => {
                let _ = crate::open_url(&crate::jobs::origin());
            }
            // Sair: the core too (it stops the agents' runner it started), then the app
            Route::Quit => self.send("quit"),
            Route::Logout => {
                // off the UI thread: a refresh in flight holds the session's lock for its HTTP call, and the server is
                // told (the refresh token revoked)
                let origin = crate::jobs::origin();
                crate::person::Person::end_now();
                std::thread::spawn(move || crate::person::Person::logout(&origin));
            }
            Route::Unknown => eprintln!("tray: no such item: {id}"),
            r => {
                let Some(o) = self.own.as_mut() else { return };
                match r {
                    Route::Check => o.check(),
                    Route::Update => o.update(),
                    Route::Login => o.login(),
                    Route::Later => o.menu.click_later(),
                    Route::Restart => {
                        let reopen = if window_visible() { crate::updater::Reopen::Window } else { crate::updater::Reopen::MenuBar };
                        if o.restart(reopen) {
                            self.pending = Some(Act::Quit);
                        }
                    }
                    Route::Relaunch => match o.bundle.as_deref() {
                        // the app on disk opens a second after this one quits
                        Some(b) if !o.menu.on_disk.is_empty() => match crate::app_update::relaunch(b) {
                            Ok(()) => self.pending = Some(Act::Quit),
                            Err(e) => eprintln!("tray: reopen failed: {e}"),
                        },
                        _ => {}
                    },
                    _ => {}
                }
            }
        }
    }

    /// What the foot's card and the panel draw for the update (tray_menu.rs `View`); with the core's menu, its update
    /// line as an offer.
    pub fn update_view(&self) -> Option<tray_menu::View> {
        match &self.own {
            Some(o) => o.menu.view(),
            None => update_item(&self.menu).map(|i| tray_menu::View::Offer { id: i.id.clone() }),
        }
    }

    /// Starts the core again: "Tentar de novo" after it failed to start, or (agents.rs) to have the CLI read what is
    /// installed here anew. A running core is asked to end first (`watch --app` ends with its stdin).
    pub fn restart_core(&mut self) {
        let Some(cmd) = core_command(self.own_menu) else { return };
        self.core.ending = true;
        let _ = self.core.stdin.write_all(format!("{}\n", serde_json::json!({ "click": "quit" })).as_bytes());
        let _ = self.core.stdin.flush();
        let wake = self.wake.clone();
        match spawn_core(cmd, &wake) {
            Some(core) => {
                eprintln!("tray: the core starts again");
                // the old one's stdin closes as it drops: it ends
                self.core = core;
                self.down = None;
            }
            None => self.down = Some(crate::i18n::tr("O app não conseguiu abrir o deco-chat que vem com ele.").into()),
        }
    }

    /// The agents' login, for the foot's card (main.rs); Fine without the menu built here.
    pub fn relogin(&self) -> tray_menu::Relogin {
        self.own.as_ref().map_or(tray_menu::Relogin::Fine, |o| o.who.relogin)
    }

    /// This computer's CLI never had a session (the agents' card and dialog say "Conecte", not "desconectados").
    pub fn relogin_first(&self) -> bool {
        self.own.as_ref().is_some_and(|o| o.who.first)
    }

    /// The CLI's login (its browser page) is running.
    pub fn cli_logging_in(&self) -> bool {
        self.own.as_ref().is_some_and(|o| o.logging_in)
    }

    /// The CLI has a session (this computer's agents can connect).
    pub fn cli_signed_in(&self) -> bool {
        self.own.as_ref().is_some_and(|o| o.who.cli.is_some())
    }

    /// The app quits the normal way (App::on_exit): a staged version goes in once it has ended.
    pub fn on_quit(&mut self) {
        if let Some(o) = self.own.as_mut() {
            o.apply_on_quit();
        }
    }

    /// Sends `{"click":id}` to the core.
    fn send(&mut self, id: &str) {
        let line = format!("{}\n", serde_json::json!({ "click": id }));
        if id == "quit" {
            self.core.ending = true;
        }
        if let Err(e) = self.core.stdin.write_all(line.as_bytes()).and_then(|_| self.core.stdin.flush()) {
            eprintln!("tray: click {id} not sent: {e}");
        }
    }
}

/// What a click on item `id` does: with the core's menu (`own` false) open shows the window and everything else goes
/// to the core (our browser item as its `open`); with the menu built here each item is ours.
#[derive(Debug, PartialEq)]
enum Route {
    Show,
    Core(String),
    Browser,
    Check,
    Update,
    Relaunch,
    Restart,
    Later,
    Login,
    Logout,
    Quit,
    Unknown,
}

/// What the frame does after a click's route: Abrir shows the window, Sair quits, "Sair da conta" clears the account
/// from the window (`Act::SignedOut`: its rooms leave the screen at once, not only the session).
fn act_after(route: &Route) -> Option<Act> {
    match route {
        Route::Show => Some(Act::Show),
        Route::Quit => Some(Act::Quit),
        Route::Logout => Some(Act::SignedOut),
        _ => None,
    }
}

fn route(own: bool, id: &str) -> Route {
    if id == OPEN {
        return Route::Show;
    }
    if !own {
        return Route::Core(if id == BROWSER { OPEN } else { id }.to_string());
    }
    match id {
        BROWSER => Route::Browser,
        "check" => Route::Check,
        "update" => Route::Update,
        "relaunch" => Route::Relaunch,
        "restart" => Route::Restart,
        "later" => Route::Later,
        "login" => Route::Login,
        "logout" => Route::Logout,
        "quit" => Route::Quit,
        _ => Route::Unknown,
    }
}

/// macOS (the CLI's linkCli, owner apps only): ~/.local/bin/deco-chat and vibebook link to this app's own CLI, so the
/// room Claudes and the plugin's hooks run it. Only for the installed deco.chat.app (~/Applications, /Applications).
#[cfg(target_os = "macos")]
fn link_own_cli() {
    let (Ok(exe), Some(home)) = (std::env::current_exe(), dirs::home_dir()) else { return };
    let Some(app) = crate::app_update::owner_app(&exe, &home) else { return };
    let bin = app.join("Contents/MacOS/deco-chat");
    if bin.exists() {
        let changed = crate::app_update::link_cli(&bin, &home);
        if !changed.is_empty() {
            eprintln!("tray: linked {} to this app's deco-chat", changed.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", "));
        }
    }
}

/// A click on the icon that opens the panel: left or right, on release (one surface, no separate text menu); the icon's
/// rect, physical pixels [x, y, w, h]. Linux (ksni) has no click rect and keeps the menu: None.
pub fn panel_click(e: &TrayIconEvent) -> Option<[f32; 4]> {
    match e {
        TrayIconEvent::Click { rect, button: MouseButton::Left | MouseButton::Right, button_state: MouseButtonState::Up, .. } if cfg!(not(target_os = "linux")) => {
            Some([rect.position.x as f32, rect.position.y as f32, rect.size.width as f32, rect.size.height as f32])
        }
        _ => None,
    }
}

/// A click on the icon (tests), at `rect` (physical pixels [x, y, w, h]).
pub fn click_event(button: MouseButton, state: MouseButtonState, rect: [f32; 4]) -> TrayIconEvent {
    use tray_icon::dpi::{PhysicalPosition, PhysicalSize};
    let position = PhysicalPosition::new(rect[0] as f64, rect[1] as f64);
    TrayIconEvent::Click {
        id: tray_icon::TrayIconId("main".into()),
        position,
        rect: tray_icon::Rect { position, size: PhysicalSize::new(rect[2] as u32, rect[3] as u32) },
        button,
        button_state: state,
    }
}

fn menu_of(items: &[Item]) -> Menu {
    let menu = Menu::new();
    for i in items {
        let enabled = i.enabled.unwrap_or(true);
        let r = if i.sep {
            menu.append(&PredefinedMenuItem::separator())
        } else if let Some(checked) = i.checked {
            menu.append(&CheckMenuItem::with_id(i.id.as_str(), &i.label, enabled, checked, None))
        } else {
            menu.append(&MenuItem::with_id(i.id.as_str(), &i.label, enabled, None))
        };
        r.ok();
    }
    menu
}

/// macOS: the tray app's own icons (decocms/chat tray/icons, MIT), drawn as template images (the menu bar tints them).
/// Elsewhere nothing tints them and the black template vanishes on a dark taskbar: the app icon, grey when signed out.
fn icon(on: bool) -> Icon {
    let img = if cfg!(target_os = "macos") {
        let bytes: &[u8] = if on { include_bytes!("../assets/tray-on.png") } else { include_bytes!("../assets/tray-off.png") };
        image::load_from_memory(bytes).expect("tray icon").into_rgba8()
    } else {
        let app = image::load_from_memory(include_bytes!("../assets/icon.png")).expect("tray icon");
        let app = app.resize(32, 32, image::imageops::FilterType::Triangle);
        if on { app.into_rgba8() } else { app.grayscale().into_rgba8() }
    };
    let (w, h) = img.dimensions();
    Icon::from_rgba(img.into_raw(), w, h).expect("tray icon")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIGNED_IN: &str = r#"{"icon":"on","menu":[{"id":"who","label":"ana@x.test","enabled":false},{"id":"version","label":"deco.chat 0.3.0","enabled":false},{"sep":true},{"id":"update","label":"Instalar atualização · deco.chat 0.4.0"},{"id":"open","label":"Abrir o deco.chat"},{"sep":true},{"id":"quit","label":"Sair"}]}"#;

    #[test]
    fn frames_parse() {
        let (menu, on) = parse(SIGNED_IN).unwrap();
        assert!(on);
        assert_eq!(menu.len(), 7);
        assert!(menu[2].sep);
        assert_eq!(menu[0].enabled, Some(false));
        let (menu, on) = parse(r#"{"icon":"off","menu":[{"id":"login","label":"Entrar"},{"sep":true},{"id":"quit","label":"Sair"}]}"#).unwrap();
        assert!(!on);
        assert_eq!(menu[2].id, "quit");
        assert!(parse("deco.chat: starting").is_none());
        assert!(parse(r#"{"click":"x"}"#).is_none());
    }

    #[test]
    fn update_items() {
        let (menu, _) = parse(SIGNED_IN).unwrap();
        assert_eq!(update_item(&menu).map(|i| i.id.as_str()), Some("update"));
        let line = |item: &str| parse(&format!(r#"{{"menu":[{item},{{"id":"open","label":"Abrir"}}]}}"#)).unwrap().0;
        assert!(update_item(&line(r#"{"id":"check","label":"Procurar atualizações"}"#)).is_none());
        assert!(update_item(&line(r#"{"id":"check","label":"Atualizado","enabled":false}"#)).is_none());
        assert!(update_item(&line(r#"{"id":"update","label":"Instalando atualização…","enabled":false}"#)).is_none());
        assert!(update_item(&line(r#"{"id":"update","label":"O deco.chat não atualizou. Tentar de novo"}"#)).is_some());
        assert_eq!(update_item(&line(r#"{"id":"restart","label":"Pronto · Reiniciar agora · deco.chat 9.9.9"}"#)).map(|i| i.id.as_str()), Some("restart"));
        assert!(update_item(&line(r#"{"id":"update","label":"Baixando atualização… 40%","enabled":false}"#)).is_none());
        assert_eq!(update_item(&line(r#"{"id":"relaunch","label":"Reabrir para concluir a atualização · deco.chat 0.4.0"}"#)).map(|i| i.id.as_str()), Some("relaunch"));
    }

    // install.sh runs under /bin/sh; install_herdr_look never runs it on Windows.
    #[cfg(unix)]
    #[test]
    fn herdr_look_once_per_version() {
        let dest = std::env::temp_dir().join(format!("herdr-look-{}", std::process::id()));
        std::fs::create_dir_all(dest.join("layouts")).unwrap();
        std::fs::write(dest.join("settings.json"), "{\"zoom\":1}").unwrap();
        std::fs::write(dest.join("layouts/mine.json"), "{}").unwrap();
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("herdr");
        assert_eq!(herdr_look(&src, &dest, "1.0.0"), Some((true, true))); // the first install on this computer
        for f in ["layouts/deco.json", "themes/deco-light.json", "themes/deco-dark.json", "mods/deco/main.js", "mods/deco/fonts/Inter-Regular.ttf"] {
            assert!(dest.join(f).exists(), "{f}");
        }
        assert_eq!(herdr_look(&src, &dest, "1.0.0"), None); // same version: nothing runs
        assert_eq!(herdr_look(&src, &dest, "1.0.1"), Some((true, false))); // a new version: again, not the first
        // The person's own files stay as they were.
        assert_eq!(std::fs::read_to_string(dest.join("settings.json")).unwrap(), "{\"zoom\":1}");
        assert!(dest.join("layouts/mine.json").exists());
        std::fs::remove_dir_all(&dest).ok();
    }

    #[test]
    fn bundle_version() {
        let plist = "<dict>\n  <key>CFBundleName</key><string>deco.chat</string>\n  <key>CFBundleShortVersionString</key>\n  <string>1.10.14</string>\n</dict>";
        assert_eq!(crate::app_update::plist_version(plist).as_deref(), Some("1.10.14"));
        assert_eq!(crate::app_update::plist_version("<dict><key>CFBundleName</key><string>x</string></dict>"), None);
        let dir = std::env::temp_dir().join(format!("tray-version-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Contents/MacOS")).unwrap();
        std::fs::write(dir.join("Contents/Info.plist"), plist).unwrap();
        assert_eq!(app_version(&dir.join("Contents/MacOS")), "1.10.14");
        // no Info.plist there: the build's version (package.sh), else the crate's
        assert_eq!(app_version(&dir), option_env!("DECO_CHAT_APP_VERSION").unwrap_or(env!("CARGO_PKG_VERSION")));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn both_clicks_open_the_panel() {
        let at = [1200.0, 0.0, 24.0, 24.0];
        let up = |b| panel_click(&click_event(b, MouseButtonState::Up, at));
        if cfg!(target_os = "linux") {
            assert_eq!(up(MouseButton::Left), None, "Linux keeps the text menu");
            return;
        }
        assert_eq!(up(MouseButton::Left), Some(at));
        assert_eq!(up(MouseButton::Right), Some(at), "a right click opens the same panel, no text menu");
        assert_eq!(up(MouseButton::Middle), None);
        assert_eq!(panel_click(&click_event(MouseButton::Right, MouseButtonState::Down, at)), None, "once, on release");
    }

    #[test]
    fn watch_app_only_with_the_menu_built_here_and_a_cli_that_has_it() {
        assert_eq!(watch_mode(true, || "--app"), "--app");
        assert_eq!(watch_mode(true, || "--menu"), "--menu", "an older CLI: --menu, its lines ignored");
        assert_eq!(watch_mode(false, || panic!("DECO_TRAY_MENU=0 must not probe")), "--menu");
    }

    /// The `help watch` probe is off the start: a binary not seen yet starts `--menu` at once while the probe runs on a
    /// thread and keeps its answer; the next launch of that binary takes it without probing; an updated binary (another
    /// size or time) is probed again. Without a cache file (a scripted run) it probes at start, as before.
    #[test]
    fn the_probe_is_off_the_start_and_kept_per_binary() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static PROBES: AtomicUsize = AtomicUsize::new(0);
        fn slow_yes(_: &std::path::Path) -> Option<bool> {
            std::thread::sleep(Duration::from_millis(1500));
            PROBES.fetch_add(1, Ordering::SeqCst);
            Some(true)
        }
        fn no(_: &std::path::Path) -> Option<bool> {
            Some(false)
        }
        fn no_answer(_: &std::path::Path) -> Option<bool> {
            None
        }
        let dir = std::env::temp_dir().join(format!("deco-probe-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (bin, file) = (dir.join("deco-chat"), dir.join("cache/watch-app.txt"));
        std::fs::write(&bin, "cli 1").unwrap();
        // the kept line for the binary as it is now, once the probe's thread wrote it (10 s at most)
        let kept = |answer: &str| {
            let want = format!("{}\t{answer}", cli_key(&bin).unwrap());
            (0..200).any(|_| {
                std::thread::sleep(Duration::from_millis(50));
                std::fs::read_to_string(&file).is_ok_and(|s| s.trim_end() == want)
            })
        };
        let t = Instant::now();
        assert_eq!(bundled_mode(&bin, Some(file.clone()), slow_yes), "--menu", "not known yet: --menu, every CLI has it");
        assert!(t.elapsed() < Duration::from_millis(500), "the start didn't wait for the probe: {:?}", t.elapsed());
        assert!(kept("1"), "the probe ran on its thread and kept its answer");
        assert_eq!(bundled_mode(&bin, Some(file.clone()), slow_yes), "--app", "the next launch takes the kept answer");
        assert_eq!(PROBES.load(Ordering::SeqCst), 1, "without probing again");
        std::fs::write(&bin, "cli 2, updated").unwrap();
        assert_eq!(bundled_mode(&bin, Some(file.clone()), slow_yes), "--menu", "another binary: not known yet");
        assert!(kept("1"));
        assert_eq!(bundled_mode(&bin, Some(file.clone()), slow_yes), "--app");
        assert_eq!(PROBES.load(Ordering::SeqCst), 2);
        // an older CLI (no --app) is kept as such
        std::fs::write(&bin, "cli 0").unwrap();
        bundled_mode(&bin, Some(file.clone()), no);
        assert!(kept("0"));
        assert_eq!(bundled_mode(&bin, Some(file.clone()), slow_yes), "--menu");
        // no answer (timed out, didn't start) is not kept: the next launch probes again
        std::fs::write(&bin, "cli 3, slow first run").unwrap();
        bundled_mode(&bin, Some(file.clone()), no_answer);
        std::thread::sleep(Duration::from_millis(300));
        assert!(!std::fs::read_to_string(&file).unwrap_or_default().starts_with(&cli_key(&bin).unwrap()), "nothing kept for it");
        // a scripted run without a cache file: the probe at start
        assert_eq!(bundled_mode(&bin, None, no), "--menu");
        assert_eq!(bundled_mode(&bin, None, no_answer), "--menu");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn help_names_app() {
        assert!(names_app("  deco-chat watch [--verbose] [--json] [--menu | --app]\n"));
        assert!(!names_app("  deco-chat herdr --app        the old herdr app mode\n  deco-chat watch [--menu]\n"), "another command's --app");
        assert!(!names_app("with --app (the app) it prints nothing"), "not on watch's usage line");
        assert!(!names_app("  deco-chat watch [--verbose] [--json] [--menu]\n"), "the help of chat before #909");
        assert!(!names_app("  deco-chat watch --apple --app-x --app_y"));
        assert!(!names_app(""));
    }

    // A fake CLI per answer: the new help, the old one, one that hangs, one that fails (never the real CLI).
    #[cfg(unix)]
    #[test]
    fn probes_the_cli_help() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("deco-probe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let fake = |name: &str, body: &str| {
            let p = dir.join(name);
            std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            p
        };
        let new = fake("new", r#"[ "$1 $2" = "help watch" ] && echo '  deco-chat watch [--verbose] [--json] [--menu | --app]'"#);
        let old = fake("old", r#"echo '  deco-chat watch [--verbose] [--json] [--menu]'"#);
        let hangs = fake("hangs", "echo '  deco-chat watch [--app]'; exec sleep 30");
        let fails = fake("fails", "echo '  deco-chat watch [--app]'; exit 2");
        let closes = fake("closes", "echo '  deco-chat watch [--app]'; exec 1>&-; sleep 30");
        // through sh, not exec'd: a file just written can't be exec'd while another test's fork holds it (ETXTBSY)
        let sh = |p: &std::path::Path| {
            let mut c = Command::new("/bin/sh");
            c.arg(p);
            c
        };
        let wait = Duration::from_secs(5);
        assert!(probe_help(sh(&new), wait).is_some_and(|h| names_app(&h)));
        assert!(probe_help(sh(&old), wait).is_some_and(|h| !names_app(&h)));
        assert_eq!(probe_help(sh(&fails), wait), None, "a failed help: --menu");
        assert_eq!(probe_help(Command::new(dir.join("missing")), wait), None);
        let t = Instant::now();
        assert_eq!(probe_help(sh(&hangs), Duration::from_millis(300)), None, "no answer in time: --menu");
        assert!(t.elapsed() < Duration::from_secs(5), "the hung CLI was killed, not waited for");
        let t = Instant::now();
        assert_eq!(probe_help(sh(&closes), Duration::from_millis(300)), None, "stdout closed, still running: killed at the deadline");
        assert!(t.elapsed() < Duration::from_secs(5), "a CLI that closed stdout but kept running was not waited for");
        // the command handed to the spawn carries the mode
        let args = |mode| bundled_command(&new, mode).unwrap().get_args().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>();
        assert_eq!(args("--app"), ["watch", "--app"]);
        assert_eq!(args("--menu"), ["watch", "--menu"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clicks_route_by_menu() {
        // the core's menu: open shows the window, the rest go to the core (the browser item as its open)
        assert_eq!(route(false, OPEN), Route::Show);
        assert_eq!(route(false, BROWSER), Route::Core(OPEN.into()));
        for id in ["update", "check", "relaunch", "login", "quit", "anything"] {
            assert_eq!(route(false, id), Route::Core(id.into()), "{id}");
        }
        // the menu built here: every item is ours, nothing goes to the core but quit (Tray::click sends it)
        assert_eq!(route(true, OPEN), Route::Show);
        assert_eq!(route(true, BROWSER), Route::Browser);
        assert_eq!(route(true, "check"), Route::Check);
        assert_eq!(route(true, "update"), Route::Update);
        assert_eq!(route(true, "relaunch"), Route::Relaunch);
        assert_eq!(route(true, "login"), Route::Login);
        assert_eq!(route(true, "logout"), Route::Logout);
        assert_eq!(route(true, "quit"), Route::Quit);
        assert_eq!(route(true, "who"), Route::Unknown);
        // what the frame does after it: "Sair da conta" clears the account from the window, not only the session
        assert_eq!(act_after(&route(true, "logout")), Some(Act::SignedOut));
        assert_eq!(act_after(&route(true, OPEN)), Some(Act::Show));
        assert_eq!(act_after(&route(true, "quit")), Some(Act::Quit));
        // paper cut 16: a core that ends right after its start failed to start (the window stays); later, or asked
        // to end, the app quits with it as before
        assert_eq!(core_end(false, Duration::from_secs(2)), Act::CoreFailed);
        assert_eq!(core_end(true, Duration::from_secs(2)), Act::Quit);
        assert_eq!(core_end(false, CORE_START_WINDOW + Duration::from_secs(1)), Act::Quit);
        assert_eq!(route(true, "restart"), Route::Restart, "Pronto · Reiniciar agora");
        assert_eq!(route(true, "later"), Route::Later);
        assert_eq!(act_after(&Route::Restart), None, "quits only once the helper started (Tray::click)");
        assert_eq!(act_after(&route(false, "logout")), None, "the core's menu: its click goes to the core");
        assert_eq!(act_after(&route(true, "check")), None);
    }

    #[test]
    fn browser_item_follows_open() {
        let (menu, _) = parse(SIGNED_IN).unwrap();
        let shown = with_browser(&menu);
        let ids: Vec<&str> = shown.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["who", "version", "", "update", "open", BROWSER, "", "quit"]);
        // no open item (signed out): nothing added
        let (menu, _) = parse(r#"{"menu":[{"id":"login","label":"Entrar"},{"sep":true},{"id":"quit","label":"Sair"}]}"#).unwrap();
        assert_eq!(with_browser(&menu).len(), 3);
    }
}
