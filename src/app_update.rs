//! The app's own update, for the menu built in Rust (tray_menu.rs; on unless `DECO_TRAY_MENU=0`): what the CLI's
//! `watch --menu` does today (decocms/chat cli/deco-chat.ts `menuCore`, cli/cliUpdate.ts), ported without its CLI
//! steps. It reads the newest release from `<origin>/api/tray/latest` (straight over HTTPS, no hub) and installs it:
//! - macOS: the server's `setup.sh`, as the CLI runs it (`setup_command`: downloaded to a file first, so a failed
//!   download is a failure), detached in a session of its own (setup.sh kills every process under the app's
//!   Contents/MacOS, the app included), with the PATH of a login shell's usual dirs (the app's is /usr/bin:/bin and
//!   setup.sh needs claude, herdr…) and `DECO_CHAT_APP` = the app that runs (setup.sh replaces it where it is). Its
//!   output goes to `<cli home>/app-update.log`; `app-updated.json` ({to, at}) tells the new app to say "Atualizado".
//! - Linux: the same setup.sh, only from an AppImage (it replaces ~/.local/bin/deco.chat.AppImage and restarts the
//!   systemd unit). The person's npm CLI is theirs: never updated here. A .deb (or a dev build) opens /download.
//! - Windows: `<origin>/download` in the browser.
//! Also here: `link_cli` (the CLI's linkCli: ~/.local/bin/deco-chat and vibebook → the app's own CLI on macOS) and the
//! CLI session's account (the icon's on/off and "Entrar no deco.chat…").

use std::path::{Path, PathBuf};
use std::process::Child;
#[cfg(unix)]
use std::process::{Command, Stdio};

/// How long the app waits for the feed.
const FEED_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);
/// `app-updated.json` older than this is stale (the CLI's 15 min): no "Atualizado".
pub const UPDATED_FRESH_MS: u64 = 15 * 60_000;

/// The CLI's folder (cli/legacy.ts resolveHome): `DECO_CHAT_HOME`, `VIBEBOOK_HOME`, else ~/.deco-chat (an old
/// ~/.vibebook while the CLI hasn't moved it).
pub fn cli_home() -> PathBuf {
    if let Some(h) = std::env::var_os("DECO_CHAT_HOME").or_else(|| std::env::var_os("VIBEBOOK_HOME")) {
        return PathBuf::from(h);
    }
    let home = dirs::home_dir().unwrap_or_default();
    let (neu, old) = (home.join(".deco-chat"), home.join(".vibebook"));
    if !neu.exists() && old.exists() { old } else { neu }
}

/// The account of the CLI's session (`session.json`: the access token is `<email>:<grant>:<secret>`, the CLI's
/// loggedInAs), read locally; None without a session. The token is never kept or printed.
pub fn cli_account(home: &Path) -> Option<String> {
    let raw = std::fs::read_to_string(home.join("session.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let who = v["access_token"].as_str()?.split(':').next()?;
    let mut parts = who.split('@');
    let ok = matches!((parts.next(), parts.next(), parts.next()), (Some(a), Some(b), None) if !a.is_empty() && !b.is_empty())
        && !who.chars().any(char::is_whitespace);
    ok.then(|| who.to_string())
}

/// x.y.z as numbers (a missing or bad part is 0).
fn parts(v: &str) -> [u64; 3] {
    let mut out = [0; 3];
    for (i, p) in v.trim().split('.').take(3).enumerate() {
        out[i] = p.parse().unwrap_or(0);
    }
    out
}

/// Version `a` is newer than `b`.
pub fn newer(a: &str, b: &str) -> bool {
    parts(a) > parts(b)
}

fn is_version(v: &str) -> bool {
    let p: Vec<&str> = v.split('.').collect();
    p.len() == 3 && p.iter().all(|x| !x.is_empty() && x.len() <= 4 && x.bytes().all(|b| b.is_ascii_digit()))
}

/// The same read, with the release's files (updater.rs downloads the one for this computer).
pub fn fetch_release(origin: &str) -> Option<crate::updater::Release> {
    let url = format!("{}/api/tray/latest", origin.trim_end_matches('/'));
    let client = reqwest::blocking::Client::builder().timeout(FEED_TIMEOUT).build().ok()?;
    let res = client.get(&url).send().map_err(|e| eprintln!("update: {url}: {e}")).ok()?;
    if !res.status().is_success() {
        eprintln!("update: {url}: {}", res.status());
        return None;
    }
    crate::updater::release_of(&res.text().ok()?)
}

/// The shell command that runs the server's setup.sh (cli/cliUpdate.ts setupCommand, plus curl's time limits: a stalled
/// download of the small script ends, so "Instalando…" can't stay forever): saved to a file first, so a failed download
/// is a failure (with `curl | sh`, sh ran nothing and exited 0).
#[cfg_attr(not(unix), allow(dead_code))] // setup.sh's: Setup::start (unix)
pub fn setup_command(origin: &str) -> String {
    let url = format!("{}/setup.sh", origin.trim_end_matches('/')).replace('\'', "");
    format!("f=$(mktemp) && curl -fsSL --connect-timeout 20 --max-time 120 '{url}' -o \"$f\" && sh \"$f\"; c=$?; rm -f \"$f\"; exit $c")
}

/// Where CLIs install besides PATH (the CLI's agentDirs): an app started at login has a short PATH, and setup.sh
/// must find deco-chat, claude and herdr (Gimenes #6057). Duplicates dropped, order kept.
#[cfg_attr(not(unix), allow(dead_code))] // setup.sh's: Setup::start (unix)
pub fn agent_path(path: &str, home: &Path) -> String {
    let h = |p: &str| home.join(p).to_string_lossy().into_owned();
    let mut dirs: Vec<String> = path.split(':').filter(|d| !d.is_empty()).map(String::from).collect();
    dirs.extend([h(".local/bin"), h(".claude/local"), h(".bun/bin"), h(".npm-global/bin"), h(".deco-chat/bin"), h(".vibebook/bin")]);
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"].map(String::from));
    let mut seen = std::collections::HashSet::new();
    dirs.retain(|d| seen.insert(d.clone()));
    dirs.join(":")
}

/// The `.app` bundle an executable runs from (…/X.app/Contents/MacOS/exe), if any.
pub fn bundle_of(exe: &Path) -> Option<PathBuf> {
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let app = contents.parent()?;
    (macos.file_name()? == "MacOS" && contents.file_name()? == "Contents" && app.extension()? == "app").then(|| app.to_path_buf())
}

/// The installed deco.chat app this executable is (the CLI's ownerApp): deco.chat.app in ~/Applications (setup.sh)
/// or /Applications (the .dmg). A dev build (target/…) or another copy owns nothing: no links, no DECO_CHAT_APP.
pub fn owner_app(exe: &Path, home: &Path) -> Option<PathBuf> {
    let app = bundle_of(exe)?;
    (app == home.join("Applications/deco.chat.app") || app == Path::new("/Applications/deco.chat.app")).then_some(app)
}

/// CFBundleShortVersionString of an Info.plist's text.
pub fn plist_version(plist: &str) -> Option<String> {
    let after = plist.split("<key>CFBundleShortVersionString</key>").nth(1)?;
    let v = after.trim_start().strip_prefix("<string>")?.split("</string>").next()?.trim();
    (!v.is_empty()).then(|| v.to_string())
}

/// macOS: a newer version in the bundle on disk than the app that runs (an install replaced the files but this app
/// still runs, Gimenes #6029): "Reabrir para concluir". Empty otherwise.
pub fn on_disk(bundle: &Path, running: &str) -> String {
    std::fs::read_to_string(bundle.join("Contents/Info.plist"))
        .ok()
        .and_then(|p| plist_version(&p))
        .filter(|v| is_version(v) && newer(v, running))
        .unwrap_or_default()
}

/// Makes `<home>/.local/bin/deco-chat` and its old name `vibebook` links to `binary` (the app's own CLI), replacing a
/// file or another link there (install.sh's link, an older app): a new link beside it, then a rename over it, so there
/// is no moment without a deco-chat. A folder there is left alone. Returns the links it changed; never fails.
#[cfg(unix)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // macOS only (tray.rs); tested on every unix
pub fn link_cli(binary: &Path, home: &Path) -> Vec<PathBuf> {
    let dir = home.join(".local/bin");
    let mut changed = vec![];
    for name in ["deco-chat", "vibebook"] {
        let link = dir.join(name);
        let meta = std::fs::symlink_metadata(&link).ok();
        if meta.as_ref().is_some_and(|m| m.file_type().is_symlink()) && std::fs::read_link(&link).is_ok_and(|t| t == binary) {
            continue;
        }
        if meta.as_ref().is_some_and(|m| m.is_dir()) {
            continue;
        }
        let tmp = dir.join(format!("{name}.deco-chat-{}", std::process::id()));
        let done = std::fs::create_dir_all(&dir)
            .and_then(|_| {
                let _ = std::fs::remove_file(&tmp);
                std::os::unix::fs::symlink(binary, &tmp)
            })
            .and_then(|_| std::fs::rename(&tmp, &link));
        match done {
            Ok(()) => changed.push(link),
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                eprintln!("update: {} not linked: {e}", link.display());
            }
        }
    }
    changed
}

/// `app-updated.json` ({to, at}), read and deleted: an update of this app is under way or just done. Read before the
/// CLI starts (an older `watch --menu` deletes it first).
pub fn take_updated(home: &Path) -> Option<(String, u64)> {
    let f = home.join("app-updated.json");
    let raw = std::fs::read_to_string(&f).ok()?;
    let _ = std::fs::remove_file(&f);
    let v: serde_json::Value = serde_json::from_str(&raw).ok()?;
    Some((v["to"].as_str()?.to_string(), v["at"].as_u64().unwrap_or(0)))
}

/// 0600 file (the CLI's writePrivate).
#[cfg_attr(not(unix), allow(dead_code))] // setup.sh's: Setup::start (unix)
fn write_private(f: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = f.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut o = std::fs::OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    o.write(true).create(true).truncate(true).open(f)?.write_all(text.as_bytes())
}

pub fn write_updated(home: &Path, to: &str, at_ms: u64) -> std::io::Result<()> {
    write_private(&home.join("app-updated.json"), &serde_json::json!({ "to": to, "at": at_ms }).to_string())
}

/// How "Instalar atualização" installs here.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum How {
    /// The server's setup.sh, detached (macOS; Linux from an AppImage).
    Setup,
    /// `<origin>/download` in the browser (Windows; Linux without an AppImage: a .deb, a dev build).
    Page,
}

/// macOS: setup.sh. Linux: setup.sh only when this runs from an AppImage (`APPIMAGE`, set by its runtime). Windows: the
/// download page.
pub fn how(os: &str, appimage: bool) -> How {
    match os {
        "macos" => How::Setup,
        "linux" if appimage => How::Setup,
        _ => How::Page,
    }
}

pub fn how_here() -> How {
    how(std::env::consts::OS, std::env::var_os("APPIMAGE").is_some())
}

/// A loopback origin (tests: scripted runs install only from one).
pub fn loopback(origin: &str) -> bool {
    let rest = origin.split_once("://").map_or(origin, |x| x.1);
    let host = if rest.starts_with("[::1]") { "[::1]" } else { rest.split(['/', ':']).next().unwrap_or("") };
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
}

/// Whether setup.sh may be downloaded from `origin` and run: https (a normal launch), or loopback (local dev; the only
/// one a scripted run, `normal` false, takes: a fake setup.sh).
pub fn trusted(origin: &str, normal: bool) -> bool {
    loopback(origin) || (normal && origin.starts_with("https://"))
}

/// One update by setup.sh.
pub struct Setup {
    pub origin: String,
    /// The CLI's folder: app-update.log and app-updated.json go there.
    pub home: PathBuf,
    /// The person's home (PATH's extra dirs).
    pub user_home: PathBuf,
    /// The app that runs (setup.sh replaces it there); None: setup.sh picks (an older app's menu does the same).
    pub app: Option<PathBuf>,
    /// The PATH this app got.
    pub path: String,
}

impl Setup {
    pub fn here(origin: &str) -> Setup {
        let exe = std::env::current_exe().unwrap_or_default();
        let user_home = dirs::home_dir().unwrap_or_default();
        Setup {
            origin: origin.to_string(),
            home: cli_home(),
            app: if cfg!(target_os = "macos") { owner_app(&exe, &user_home) } else { None },
            user_home,
            path: std::env::var("PATH").unwrap_or_default(),
        }
    }

    pub fn log_file(&self) -> PathBuf {
        self.home.join("app-update.log")
    }

    /// Appends `== <time> <line>` to app-update.log (the CLI's `note`).
    pub fn note(&self, line: &str) {
        use std::io::Write;
        let mut o = std::fs::OpenOptions::new();
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
        if let Ok(mut f) = o.append(true).create(true).open(self.log_file()) {
            let _ = writeln!(f, "== {} {line}", chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ"));
        }
    }

    /// Starts setup.sh for `from` → `to`: app-update.log emptied and its first line written, app-updated.json saved, then
    /// `sh -c <setup_command>` in a session of its own (setsid: setup.sh kills this app; its child must outlive it),
    /// output into the log, stdin closed. The caller waits for it on a thread: an exit means it stopped before it
    /// replaced this app.
    #[cfg(unix)]
    pub fn start(&self, from: &str, to: &str, now_ms: u64) -> std::io::Result<Child> {
        use std::os::unix::process::CommandExt;
        std::fs::create_dir_all(&self.home)?;
        write_private(&self.log_file(), "")?;
        write_updated(&self.home, to, now_ms)?;
        let command = setup_command(&self.origin);
        self.note(&format!("app {from} -> {to}: {command}"));
        let log = std::fs::OpenOptions::new().append(true).open(self.log_file())?;
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", &command])
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log)
            .env("PATH", agent_path(&self.path, &self.user_home))
            // empty when no app owns the CLI, so an inherited value never names a stale app (setup.sh reads empty as unset)
            .env("DECO_CHAT_APP", self.app.as_deref().map(Path::as_os_str).unwrap_or_default());
        // SAFETY: setsid is async-signal-safe and touches no memory of this process.
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        cmd.spawn()
    }

    #[cfg(not(unix))]
    pub fn start(&self, _from: &str, _to: &str, _now_ms: u64) -> std::io::Result<Child> {
        let _ = (&self.origin, &self.user_home, &self.app, &self.path);
        Err(std::io::Error::other("setup.sh runs on macOS and Linux only"))
    }
}

/// How long setup.sh may run. It replaces this app (and quits it) well within this on any network; still running by
/// then, it hangs (a stuck download of the app, a prompt nobody sees): killed, and the line offers "Tentar de novo".
pub const SETUP_LIMIT: std::time::Duration = std::time::Duration::from_secs(15 * 60);

/// Waits for setup.sh (`child`, from `Setup::start`) at most `limit`: its exit status, or None when it was still
/// running by then. Then it is killed by its pid: the whole process group it leads (setsid made its pid the group's,
/// so curl and sh's children go with it), and reaped.
pub fn wait_setup(child: &mut Child, limit: std::time::Duration) -> Option<std::process::ExitStatus> {
    let deadline = std::time::Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) if std::time::Instant::now() < deadline => std::thread::sleep(std::time::Duration::from_millis(250)),
            _ => break,
        }
    }
    #[cfg(unix)]
    if let Ok(pid) = libc::pid_t::try_from(child.id()) {
        // SAFETY: a signal to the group this child leads (its own pid, captured at spawn and not reaped yet)
        unsafe { libc::kill(-pid, libc::SIGKILL) };
    }
    let _ = child.kill();
    let _ = child.wait();
    None
}

/// macOS "Reabrir para concluir": the app on disk opens once this one has quit (detached, it outlives us). It waits
/// for this pid to end (a quit that saves the cache or sends an Undo's resolve takes more than a second, and an `open`
/// that reaches the old app only brings it forward), 30 s at most, then opens it anyway.
#[cfg(unix)]
pub fn relaunch(bundle: &Path) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    let mut cmd = Command::new("/bin/sh");
    cmd.args(["-c", RELAUNCH, "sh", &std::process::id().to_string()]).arg(bundle);
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // SAFETY: as in Setup::start.
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    cmd.spawn().map(|_| ())
}

/// `sh -c RELAUNCH sh <pid> <bundle>`: waits up to 30 s for <pid> to end, then opens <bundle>.
#[cfg_attr(not(unix), allow(dead_code))]
const RELAUNCH: &str = r#"i=0; while kill -0 "$1" 2>/dev/null && [ $i -lt 150 ]; do sleep 0.2; i=$((i+1)); done; sleep 0.3; exec open "$2""#;

#[cfg(not(unix))]
pub fn relaunch(_bundle: &Path) -> std::io::Result<()> {
    Err(std::io::Error::other("no reopen here"))
}
