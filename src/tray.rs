//! The menu bar icon: this app is the deco.chat menu bar app's shell (decocms/chat tray/src/main.rs, minus Tauri).
//! The shell has no logic: it runs the core (`deco-chat watch --menu` / `deco-chat tray`) as a child, draws the menu
//! the core writes, one JSON line per menu, `{"menu":[{id,label,checked?,enabled?}|{"sep":true}],"icon":"on"|"off"}`,
//! and writes one line per click, `{"click":id}`. Two things differ from the tray app: the core's "open" (Abrir o
//! deco.chat) shows this window instead of the browser, and a local "Abrir no navegador" under it sends the core
//! that "open" (the core opens its own server). The core's stdout ending (Sair, a crash) quits the app. A click on the
//! icon, left or right, opens the panel (panel.rs), which draws the core's menu items itself; Linux (ksni) keeps the
//! text menu.

use serde::Deserialize;
use std::io::{BufRead, BufReader, Write};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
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
/// after a failed one), "Reabrir para concluir…". Not "Procurar atualizações", "Atualizado", "Instalando…".
pub fn update_item(menu: &[Item]) -> Option<&Item> {
    menu.iter().find(|i| !i.sep && (i.id == "update" || i.id == "relaunch") && i.enabled != Some(false))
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

/// The core's command (tray/src/main.rs `core_command`): DECO_CHAT_TRAY_CORE (or its old name; words split by
/// spaces); else the `deco-chat` binary next to this app's executable (or its old name; the deco.chat release,
/// .github/workflows/release.yml, ships it there) as `watch --menu`, with DECO_CHAT_HERDR_DIR=<that dir> (its `hc`) and
/// DECO_CHAT_TRAY_VERSION (`app_version`). Unlike the Tauri tray, never `deco-chat tray` from PATH: the app has its own
/// CLI, and a build without one (`cargo run`, a local `scripts/bundle.sh` without `APP_CLI`) beside the installed app would be a
/// second icon.
fn core_command() -> Option<Command> {
    let spec = std::env::var("DECO_CHAT_TRAY_CORE").or_else(|_| std::env::var("VIBEBOOK_TRAY_CORE")).ok();
    if spec.is_none() {
        let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
        let cli = ["deco-chat", "vibebook"].iter().map(|name| dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX))).find(|p| p.exists())?;
        let mut cmd = Command::new(cli);
        cmd.args(["watch", "--menu"]).env("DECO_CHAT_HERDR_DIR", &dir).env("DECO_CHAT_TRAY_VERSION", app_version(&dir));
        return Some(no_window(cmd));
    }
    let spec = spec?;
    let mut words = spec.split_whitespace();
    let mut cmd = Command::new(words.next().unwrap_or("deco-chat"));
    cmd.args(words);
    Some(no_window(cmd))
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
        .and_then(|p| plist_version(&p))
        .unwrap_or_else(|| option_env!("DECO_CHAT_APP_VERSION").unwrap_or(env!("CARGO_PKG_VERSION")).into())
}

/// CFBundleShortVersionString of an Info.plist's text (XML, as scripts/bundle.sh writes it; the core reads it the
/// same way).
fn plist_version(plist: &str) -> Option<String> {
    let after = plist.split("<key>CFBundleShortVersionString</key>").nth(1)?;
    let v = after.trim_start().strip_prefix("<string>")?.split("</string>").next()?.trim();
    (!v.is_empty()).then(|| v.to_string())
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

pub struct Tray {
    stdin: ChildStdin,
    frames: Receiver<Option<(Vec<Item>, bool)>>,
    clicks: Receiver<String>,
    click_tx: std::sync::mpsc::Sender<String>,
    icon: Option<TrayIcon>,
    /// Clicks on the icon (the panel, panel.rs): the icon's rect, physical pixels [x, y, w, h], top-left origin.
    panel: Receiver<[f32; 4]>,
    panel_tx: std::sync::mpsc::Sender<[f32; 4]>,
    /// The core's last menu (without our item).
    pub menu: Vec<Item>,
    lit: Option<bool>,
}

/// What the frame should do after `tick`.
pub enum Act {
    Show,
    Quit,
}

impl Tray {
    /// Starts the core; None (logged) when it can't run: the app works as before, without a menu bar icon.
    /// Main thread, after the event loop started (App::new).
    pub fn start(ctx: &egui::Context) -> Option<Tray> {
        let mut cmd = core_command()?;
        let mut child = match cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn() {
            Ok(c) => c,
            Err(e) => {
                eprintln!("tray: no menu bar core ({:?}): {e}", cmd.get_program());
                return None;
            }
        };
        let stdin = child.stdin.take()?;
        let stdout = child.stdout.take()?;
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
            eprintln!("tray: the core ended ({status:?}), quitting");
            tx.send(None).ok();
            wake.request_repaint();
        });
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
        Some(Tray { stdin, frames, clicks, click_tx, icon, panel, panel_tx, menu: vec![], lit: None })
    }

    /// An event on the icon as the menu bar sends it (tests: DECO_TRAY_CLICK's `left` / `right`).
    pub fn icon_event(&self, e: &TrayIconEvent) {
        if let Some(rect) = panel_click(e) {
            self.panel_tx.send(rect).ok();
        }
    }

    /// Each frame (also while the window is hidden): redraw the menu on a new frame line, act on clicks.
    pub fn tick(&mut self) -> Option<Act> {
        let mut act = None;
        while let Ok(f) = self.frames.try_recv() {
            let Some((menu, on)) = f else { return Some(Act::Quit) };
            if let Some(t) = &self.icon {
                t.set_menu(Some(Box::new(menu_of(&with_browser(&menu)))));
                if self.lit != Some(on) {
                    t.set_icon(Some(icon(on))).ok();
                    t.set_icon_as_template(true);
                    self.lit = Some(on);
                }
            }
            self.menu = menu;
        }
        while let Ok(id) = self.clicks.try_recv() {
            match id.as_str() {
                OPEN => act = Some(Act::Show),
                BROWSER => self.click(OPEN),
                _ => self.click(&id),
            }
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

    /// Sends `{"click":id}` to the core.
    pub fn click(&mut self, id: &str) {
        let line = format!("{}\n", serde_json::json!({ "click": id }));
        if let Err(e) = self.stdin.write_all(line.as_bytes()).and_then(|_| self.stdin.flush()) {
            eprintln!("tray: click {id} not sent: {e}");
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
        assert_eq!(plist_version(plist).as_deref(), Some("1.10.14"));
        assert_eq!(plist_version("<dict><key>CFBundleName</key><string>x</string></dict>"), None);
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
