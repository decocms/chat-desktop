//! The app's own update (deco.chat Desktop.app, this repo's release): a click in the app instead of running install.sh
//! again. A JSON manifest (`{version, url, sha256, notes}`, written by scripts/release.sh next to the zip) is read at
//! start and every 4 h; with a newer version the sidebar foot shows the web's UpdateRow. Its click downloads the zip
//! (progress in the row), checks its sha256, unzips it with `ditto`, checks the new bundle (our bundle id, the
//! manifest's version, an intact signature), drops the download quarantine, swaps it with the running bundle in one
//! rename (`renamex_np` RENAME_SWAP, on the bundle's own volume) and reopens on it (update.rs `reopen`).
//!
//! Feed: `DECO_UPDATE_FEED` (http(s) or file://, for tests), else the newest GitHub release of decocms/chat-desktop
//! (public: anonymous downloads). Off: on Windows and Linux, outside a .app (`cargo run`), in the deco.chat app (a
//! `deco-chat` beside the executable: the core owns its updates, as in update.rs), in a translocated app (read-only),
//! in another app's bundle, with `DECO_UPDATE=0`, and in scripted runs unless `DECO_UPDATE_FEED` names a feed.

use anyhow::{Context as _, Result, anyhow, bail};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The bundle id of this app (scripts/bundle.sh); install.sh replaces only an app with this id, and so does this.
pub const BUNDLE_ID: &str = "com.decocms.chat.desktop";
const EVERY: Duration = Duration::from_secs(4 * 3600);

/// The newest release of this repo: `releases/latest/download/<asset>` redirects to the asset of the release marked
/// latest (no API, no token).
/// Only arm64 builds are released (scripts/release.sh): another build has no feed, so no update.
fn default_feed() -> Option<String> {
    cfg!(target_arch = "aarch64").then(|| "https://github.com/decocms/chat-desktop/releases/latest/download/latest-macos-arm64.json".into())
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Manifest {
    pub version: String,
    /// The zip; relative to the feed's own URL when it has no scheme.
    pub url: String,
    pub sha256: String,
    #[serde(default)]
    pub notes: String,
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Manifest> {
        let m: Manifest = serde_json::from_str(text).context("manifest")?;
        if version(&m.version).is_none() {
            bail!("manifest: version {:?} is not x.y.z", m.version);
        }
        if m.sha256.len() != 64 || !m.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            bail!("manifest: sha256 is not 64 hex digits");
        }
        if m.url.is_empty() {
            bail!("manifest: no url");
        }
        Ok(m)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Idle,
    Available(Manifest),
    /// Percent downloaded.
    Downloading(Manifest, u8),
    Installing(Manifest),
    /// Swapped: reopen on the next frame.
    Ready,
    Failed(Manifest, String),
}

/// What the foot's update row says: title, subtitle, whether a click acts, hover text.
pub struct Row {
    pub title: String,
    pub sub: String,
    pub clickable: bool,
    pub hover: String,
}

pub fn row_of(s: &State) -> Option<Row> {
    use crate::i18n::{tr, trf};
    let hover = |m: &Manifest| format!("deco.chat Desktop {}{}", m.version, if m.notes.is_empty() { String::new() } else { format!("\n{}", m.notes) });
    Some(match s {
        State::Idle => return None,
        State::Available(m) => Row { title: tr("Nova versão").into(), sub: tr("Clique pra atualizar").into(), clickable: true, hover: hover(m) },
        State::Downloading(m, pct) => Row { title: tr("Atualizando").into(), sub: trf("Baixando… {n}%", &[("n", &pct.to_string())]), clickable: false, hover: hover(m) },
        State::Installing(m) => Row { title: tr("Atualizando").into(), sub: tr("Instalando…").into(), clickable: false, hover: hover(m) },
        State::Ready => Row { title: tr("Atualizando").into(), sub: tr("Reabrindo…").into(), clickable: false, hover: String::new() },
        State::Failed(_, e) => Row { title: tr("Não deu pra atualizar").into(), sub: tr("Tentar de novo").into(), clickable: true, hover: e.clone() },
    })
}

/// `x.y.z` (a leading `v`, `-pre` and `+build` allowed) → its numbers and its pre-release identifiers (none for a
/// release).
fn version(v: &str) -> Option<([u64; 3], Vec<&str>)> {
    let v = v.trim().trim_start_matches('v');
    let v = v.split('+').next()?;
    let (core, pre) = match v.split_once('-') {
        Some((c, p)) => (c, p.split('.').collect::<Vec<_>>()),
        None => (v, vec![]),
    };
    if pre.iter().any(|i| i.is_empty()) {
        return None;
    }
    let mut n = [0u64; 3];
    let parts: Vec<&str> = core.split('.').collect();
    if parts.is_empty() || parts.len() > 3 {
        return None;
    }
    for (i, p) in parts.iter().enumerate() {
        n[i] = p.parse().ok()?;
    }
    Some((n, pre))
}

/// Pre-release precedence (SemVer 11.4): a release beats any pre-release; identifiers left to right, numbers
/// numerically and below words, words in ASCII order; a longer list beats its own prefix.
fn pre_cmp(a: &[&str], b: &[&str]) -> std::cmp::Ordering {
    use std::cmp::Ordering::*;
    match (a.is_empty(), b.is_empty()) {
        (true, true) => return Equal,
        (true, false) => return Greater,
        (false, true) => return Less,
        _ => {}
    }
    for (x, y) in a.iter().zip(b) {
        let o = match (x.parse::<u64>(), y.parse::<u64>()) {
            (Ok(x), Ok(y)) => x.cmp(&y),
            (Ok(_), Err(_)) => Less,
            (Err(_), Ok(_)) => Greater,
            _ => x.cmp(y),
        };
        if o != Equal {
            return o;
        }
    }
    a.len().cmp(&b.len())
}

/// Whether `candidate` is newer than `current` by SemVer precedence (unparseable never is).
pub fn newer(candidate: &str, current: &str) -> bool {
    match (version(candidate), version(current)) {
        (Some((a, ap)), Some((b, bp))) => a > b || (a == b && pre_cmp(&ap, &bp).is_gt()),
        _ => false,
    }
}

/// What a fetched manifest makes of the state: None to leave it (an install under way, or nothing new). Idle and
/// Available follow the feed; a failed update takes a manifest that differs from the one that failed (a corrected
/// release), so "Tentar de novo" uses it.
fn next_state(s: &State, m: &Manifest, current: &str) -> Option<State> {
    let fresh = if newer(&m.version, current) { State::Available(m.clone()) } else { State::Idle };
    let take = match s {
        State::Idle | State::Available(_) => true,
        State::Failed(failed, _) => failed != m,
        _ => false,
    };
    (take && fresh != *s).then_some(fresh)
}

/// Whether the process `pid` still runs (a staging folder of a live update is never removed).
fn pid_alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        // SAFETY: kill with signal 0 only checks that the process exists and may be signalled.
        let r = unsafe { libc::kill(pid as libc::pid_t, 0) };
        r == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        false
    }
}

/// The manifest's `url` against the feed's URL: absolute stays, relative is next to the feed.
fn resolve(feed: &str, url: &str) -> String {
    if url.contains("://") {
        return url.into();
    }
    match feed.rfind('/') {
        Some(i) => format!("{}/{}", &feed[..i], url.trim_start_matches("./")),
        None => url.into(),
    }
}

/// A body to read: a file:// path, or an http(s) response; with its length when known.
fn open(url: &str, timeout: Duration) -> Result<(Box<dyn Read + Send>, Option<u64>)> {
    if let Some(path) = url.strip_prefix("file://") {
        let f = std::fs::File::open(path).with_context(|| format!("open {path}"))?;
        let len = f.metadata().ok().map(|m| m.len());
        return Ok((Box::new(f), len));
    }
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        bail!("unsupported URL {url}");
    }
    let r = crate::person::http()?.get(url).timeout(timeout).send()?.error_for_status()?;
    let len = r.content_length();
    Ok((Box::new(r), len))
}

fn fetch_manifest(feed: &str) -> Result<Manifest> {
    let (body, _) = open(feed, Duration::from_secs(30))?;
    let mut text = String::new();
    body.take(1 << 20).read_to_string(&mut text)?;
    Manifest::parse(&text)
}

/// Copies `body` into `dest`, hashing as it goes, and keeps it only when its sha256 is `want` (else deletes it).
/// `progress` gets the percent done when the length is known.
fn download(mut body: impl Read, len: Option<u64>, dest: &Path, want: &str, mut progress: impl FnMut(u8)) -> Result<()> {
    let mut run = || -> Result<()> {
        let mut f = std::fs::File::create(dest)?;
        let mut h = Sha256::new();
        let (mut done, mut buf, mut last) = (0u64, vec![0u8; 64 << 10], 255u8);
        loop {
            let n = body.read(&mut buf)?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
            f.write_all(&buf[..n])?;
            done += n as u64;
            if let Some(total) = len.filter(|t| *t > 0) {
                let pct = (done * 100 / total).min(100) as u8;
                if pct != last {
                    last = pct;
                    progress(pct);
                }
            }
        }
        f.sync_all()?;
        let got: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if !got.eq_ignore_ascii_case(want.trim()) {
            bail!("sha256 mismatch: got {got}, the manifest says {want}");
        }
        Ok(())
    };
    let r = run();
    if r.is_err() {
        let _ = std::fs::remove_file(dest);
    }
    r
}

/// A string value of an Info.plist's text (XML, as scripts/bundle.sh writes it).
pub fn plist_string(plist: &str, key: &str) -> Option<String> {
    let after = plist.split(&format!("<key>{key}</key>")).nth(1)?;
    let v = after.trim_start().strip_prefix("<string>")?.split("</string>").next()?.trim();
    (!v.is_empty()).then(|| v.to_string())
}

fn bundle_info(app: &Path, key: &str) -> Option<String> {
    plist_string(&std::fs::read_to_string(app.join("Contents/Info.plist")).ok()?, key)
}

/// Exchanges two paths on the same volume: after it, `a` holds what was at `b` and `b` what was at `a`. One atomic
/// rename on macOS (RENAME_SWAP); elsewhere (or a volume without it) three renames, undone if the second fails.
fn swap(a: &Path, b: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::ffi::OsStrExt;
        let ca = std::ffi::CString::new(a.as_os_str().as_bytes())?;
        let cb = std::ffi::CString::new(b.as_os_str().as_bytes())?;
        // SAFETY: two NUL-terminated paths that live through the call.
        if unsafe { libc::renamex_np(ca.as_ptr(), cb.as_ptr(), libc::RENAME_SWAP) } == 0 {
            return Ok(());
        }
        let e = std::io::Error::last_os_error();
        if !matches!(e.raw_os_error(), Some(libc::ENOTSUP) | Some(libc::EINVAL)) {
            return Err(e);
        }
    }
    let tmp = a.with_extension("swap");
    std::fs::rename(b, &tmp)?;
    if let Err(e) = std::fs::rename(a, b) {
        let _ = std::fs::rename(&tmp, b);
        return Err(e);
    }
    std::fs::rename(&tmp, a)
}

fn run(cmd: &str, args: &[&std::ffi::OsStr]) -> Result<()> {
    let out = std::process::Command::new(cmd).args(args).output().with_context(|| cmd.to_string())?;
    if !out.status.success() {
        bail!("{cmd} failed: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

/// Download, check, unzip and swap `bundle` for the manifest's app. Works in a folder beside the bundle (same volume,
/// so the swap is a rename), removed at the end whatever happens; the old app ends up there and goes with it.
fn install(m: &Manifest, feed: &str, bundle: &Path, progress: impl FnMut(u8), installing: impl FnOnce()) -> Result<()> {
    let parent = bundle.parent().ok_or_else(|| anyhow!("no folder above {}", bundle.display()))?;
    let stage = parent.join(format!(".deco-chat-update-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&stage);
    std::fs::create_dir(&stage).with_context(|| format!("no permission to write in {}", parent.display()))?;
    let r = (|| -> Result<()> {
        let zip = stage.join("app.zip");
        let (body, len) = open(&resolve(feed, &m.url), Duration::from_secs(600))?;
        download(body, len, &zip, &m.sha256, progress)?;
        installing();
        let out = stage.join("x");
        run("ditto", &["-x".as_ref(), "-k".as_ref(), zip.as_os_str(), out.as_os_str()])?;
        let apps: Vec<PathBuf> = std::fs::read_dir(&out)?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "app") && p.is_dir())
            .collect();
        let [new] = apps.as_slice() else { bail!("the zip holds {} apps, not one", apps.len()) };
        let id = bundle_info(new, "CFBundleIdentifier");
        if id.as_deref() != Some(BUNDLE_ID) {
            bail!("the zip's app is {id:?}, not {BUNDLE_ID}");
        }
        let v = bundle_info(new, "CFBundleShortVersionString");
        if v.as_deref() != Some(m.version.as_str()) {
            bail!("the zip's app is version {v:?}, the manifest says {}", m.version);
        }
        // not notarized: a quarantined app would be blocked (or translocated) when it opens
        let _ = run("xattr", &["-dr".as_ref(), "com.apple.quarantine".as_ref(), new.as_os_str()]);
        if cfg!(target_os = "macos") {
            run("codesign", &["--verify".as_ref(), "--deep".as_ref(), "--strict".as_ref(), new.as_os_str()])?;
        }
        swap(new, bundle).with_context(|| format!("swap {}", bundle.display()))?;
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&stage);
    r
}

pub struct Updater {
    state: Arc<Mutex<State>>,
    bundle: PathBuf,
    feed: String,
    /// Reopen the new executable directly with this run's environment (scripted runs: never a normal launch).
    direct: bool,
}

impl Updater {
    /// None when off (see the module's doc). Starts the check thread: now, then every 4 h.
    pub fn start(ctx: &egui::Context, scripted: bool) -> Option<Updater> {
        let explicit = std::env::var("DECO_UPDATE_FEED").ok().filter(|f| !f.is_empty());
        if !cfg!(target_os = "macos") || std::env::var_os("DECO_UPDATE").is_some_and(|v| v == "0") || (scripted && explicit.is_none()) {
            return None;
        }
        let exe = std::env::current_exe().ok()?;
        if exe.with_file_name("deco-chat").exists() {
            return None; // the deco.chat app: the core's update line
        }
        let bundle = exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app"))?.to_path_buf();
        if bundle.to_string_lossy().contains("/AppTranslocation/") {
            eprintln!("self-update: off, the app runs translocated (move it to Applications)");
            return None;
        }
        if bundle_info(&bundle, "CFBundleIdentifier").as_deref() != Some(BUNDLE_ID) {
            return None;
        }
        let current = bundle_info(&bundle, "CFBundleShortVersionString").unwrap_or_else(|| env!("CARGO_PKG_VERSION").into());
        let Some(feed) = explicit.or_else(default_feed) else {
            eprintln!("self-update: off, no release for this architecture ({})", std::env::consts::ARCH);
            return None;
        };
        // what an update that died half-way (a crash, a power cut) left beside the bundle; never the folder of an
        // update another copy of the app is running now
        if let Some(Ok(entries)) = bundle.parent().map(std::fs::read_dir) {
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                let Some(pid) = name.strip_prefix(".deco-chat-update-") else { continue };
                if pid.parse::<u32>().is_ok_and(|p| !pid_alive(p)) {
                    let _ = std::fs::remove_dir_all(e.path());
                }
            }
        }
        eprintln!("self-update: {current} at {}, feed {feed}", bundle.display());
        let state = Arc::new(Mutex::new(State::Idle));
        let (st, f, c) = (state.clone(), feed.clone(), ctx.clone());
        std::thread::Builder::new()
            .name("self-update".into())
            .spawn(move || loop {
                match fetch_manifest(&f) {
                    Ok(m) => {
                        let mut s = st.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(next) = next_state(&s, &m, &current) {
                            eprintln!("self-update: {}", if newer(&m.version, &current) { format!("{} available", m.version) } else { format!("{current} is the newest ({})", m.version) });
                            *s = next;
                            c.request_repaint();
                        }
                    }
                    Err(e) => eprintln!("self-update: check failed: {e:#}"),
                }
                std::thread::sleep(EVERY);
            })
            .ok()?;
        Some(Updater { state, bundle, feed, direct: scripted })
    }

    pub fn row(&self) -> Option<Row> {
        row_of(&self.state.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// The row's click: install (or try again).
    pub fn click(&self, ctx: &egui::Context) {
        let m = match &*self.state.lock().unwrap_or_else(|e| e.into_inner()) {
            State::Available(m) | State::Failed(m, _) => m.clone(),
            _ => return,
        };
        eprintln!("self-update: installing {}", m.version);
        *self.state.lock().unwrap_or_else(|e| e.into_inner()) = State::Downloading(m.clone(), 0);
        let (st, feed, bundle, c) = (self.state.clone(), self.feed.clone(), self.bundle.clone(), ctx.clone());
        std::thread::spawn(move || {
            let set = |s: State| {
                *st.lock().unwrap_or_else(|e| e.into_inner()) = s;
                c.request_repaint();
            };
            let r = install(&m, &feed, &bundle, |pct| set(State::Downloading(m.clone(), pct)), || set(State::Installing(m.clone())));
            match r {
                Ok(()) => {
                    eprintln!("self-update: {} installed at {}", m.version, bundle.display());
                    set(State::Ready);
                }
                Err(e) => {
                    eprintln!("self-update: failed: {e:#}");
                    set(State::Failed(m.clone(), format!("{e:#}")));
                }
            }
        });
    }

    /// Every frame: once swapped, reopen on the new app.
    pub fn frame(&self, ctx: &egui::Context) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if *s == State::Ready {
            *s = State::Idle; // once
            drop(s);
            crate::update::reopen(ctx, &self.bundle, self.direct);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA_ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    #[test]
    fn versions() {
        assert!(newer("0.4.0", "0.3.0"));
        assert!(newer("0.3.10", "0.3.9"), "numbers, not text");
        assert!(newer("1.0.0", "0.99.99"));
        assert!(newer("v0.3.1", "0.3.0"));
        assert!(newer("0.3.0", "0.3.0-beta.1"), "a release beats its pre-release");
        assert!(!newer("0.3.0", "0.3.0"));
        assert!(!newer("0.2.9", "0.3.0"));
        assert!(!newer("0.3.0-beta", "0.3.0"));
        assert!(!newer("0.3.0+build.7", "0.3.0"));
        assert!(newer("0.4", "0.3.9"), "missing parts are 0");
        // pre-releases of one version (SemVer 11.4)
        assert!(newer("1.2.0-beta.2", "1.2.0-beta.1"));
        assert!(newer("1.2.0-beta.10", "1.2.0-beta.9"), "numeric identifiers compare as numbers");
        assert!(newer("1.2.0-beta", "1.2.0-alpha.5"));
        assert!(newer("1.2.0-alpha.1", "1.2.0-alpha"), "a longer list beats its prefix");
        assert!(newer("1.2.0-rc", "1.2.0-9"), "words above numbers");
        assert!(!newer("1.2.0-beta.1", "1.2.0-beta.1") && !newer("1.2.0-beta.1", "1.2.0-beta.2"));
        assert!(!newer("1.2.0-", "1.1.0") && !newer("1.2.0-a..b", "1.1.0"), "empty identifiers are invalid");
        assert!(!newer("garbage", "0.3.0") && !newer("0.4.0", "garbage") && !newer("1.2.3.4", "0.1.0"));
    }

    #[test]
    fn manifest() {
        let m = Manifest::parse(&format!(r#"{{"version":"0.4.0","url":"deco.chat-0.4.0-arm64.zip","sha256":"{SHA_ABC}","notes":"x"}}"#)).unwrap();
        assert_eq!((m.version.as_str(), m.notes.as_str()), ("0.4.0", "x"));
        assert!(Manifest::parse(&format!(r#"{{"version":"0.4.0","url":"u","sha256":"{SHA_ABC}"}}"#)).unwrap().notes.is_empty());
        assert!(Manifest::parse(r#"{"version":"0.4.0","url":"u","sha256":"abc"}"#).is_err(), "short sha");
        assert!(Manifest::parse(&format!(r#"{{"version":"latest","url":"u","sha256":"{SHA_ABC}"}}"#)).is_err());
        assert!(Manifest::parse(&format!(r#"{{"version":"0.4.0","url":"","sha256":"{SHA_ABC}"}}"#)).is_err());
        assert!(Manifest::parse(r#"{"version":"0.4.0"}"#).is_err());
        assert!(Manifest::parse("<html>").is_err());
    }

    #[test]
    fn urls() {
        let feed = "https://github.com/decocms/chat-desktop/releases/latest/download/latest-macos-arm64.json";
        assert_eq!(resolve(feed, "deco.chat-0.4.0-arm64.zip"), "https://github.com/decocms/chat-desktop/releases/latest/download/deco.chat-0.4.0-arm64.zip");
        assert_eq!(resolve(feed, "https://x.test/a.zip"), "https://x.test/a.zip");
        assert_eq!(resolve("file:///tmp/feed/latest.json", "./a.zip"), "file:///tmp/feed/a.zip");
        if cfg!(target_arch = "aarch64") {
            assert_eq!(default_feed().as_deref(), Some("https://github.com/decocms/chat-desktop/releases/latest/download/latest-macos-arm64.json"));
        } else {
            assert_eq!(default_feed(), None, "no release for this architecture");
        }
    }

    #[test]
    fn sha_checked() {
        let dir = std::env::temp_dir().join(format!("deco-selfupdate-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("a.zip");
        let mut seen = vec![];
        download(&b"abc"[..], Some(3), &dest, &SHA_ABC.to_uppercase(), |p| seen.push(p)).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"abc");
        assert_eq!(seen.last(), Some(&100));
        let e = download(&b"abd"[..], Some(3), &dest, SHA_ABC, |_| {}).unwrap_err();
        assert!(e.to_string().contains("sha256 mismatch"), "{e}");
        assert!(!dest.exists(), "a bad download is deleted");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn swaps() {
        let dir = std::env::temp_dir().join(format!("deco-selfupdate-swap-{}", std::process::id()));
        let (a, b) = (dir.join("new/x.app"), dir.join("Applications/x.app"));
        for (p, v) in [(&a, "new"), (&b, "old")] {
            std::fs::create_dir_all(p).unwrap();
            std::fs::write(p.join("v"), v).unwrap();
        }
        swap(&a, &b).unwrap();
        assert_eq!(std::fs::read_to_string(b.join("v")).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(a.join("v")).unwrap(), "old");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn plist() {
        let p = "<dict>\n  <key>CFBundleIdentifier</key><string>com.decocms.chat.desktop</string>\n  <key>CFBundleShortVersionString</key>\n  <string>0.3.0</string>\n</dict>";
        assert_eq!(plist_string(p, "CFBundleIdentifier").as_deref(), Some(BUNDLE_ID));
        assert_eq!(plist_string(p, "CFBundleShortVersionString").as_deref(), Some("0.3.0"));
        assert_eq!(plist_string(p, "CFBundleName"), None);
    }

    #[test]
    fn feed_refreshes_state() {
        let m = |v: &str, sha: &str| Manifest { version: v.into(), url: "u".into(), sha256: sha.into(), notes: String::new() };
        let bad = m("0.4.0", &"0".repeat(64));
        let fixed = m("0.4.0", SHA_ABC);
        assert_eq!(next_state(&State::Idle, &bad, "0.3.0"), Some(State::Available(bad.clone())));
        assert_eq!(next_state(&State::Available(bad.clone()), &bad, "0.3.0"), None, "nothing new");
        assert_eq!(next_state(&State::Available(bad.clone()), &m("0.3.0", SHA_ABC), "0.3.0"), Some(State::Idle), "withdrawn");
        let failed = State::Failed(bad.clone(), "sha256 mismatch".into());
        assert_eq!(next_state(&failed, &bad, "0.3.0"), None, "the same manifest: the error stays");
        assert_eq!(next_state(&failed, &fixed, "0.3.0"), Some(State::Available(fixed.clone())), "a corrected release replaces it");
        assert_eq!(next_state(&State::Downloading(bad.clone(), 10), &fixed, "0.3.0"), None, "never during an install");
        assert_eq!(next_state(&State::Installing(bad.clone()), &fixed, "0.3.0"), None);
        assert_eq!(next_state(&State::Ready, &fixed, "0.3.0"), None);
    }

    // unix only: the updater runs on macOS, and elsewhere `pid_alive` is a stub
    #[cfg(unix)]
    #[test]
    fn live_pids() {
        assert!(pid_alive(std::process::id()));
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let pid = child.id();
        child.wait().unwrap();
        assert!(!pid_alive(pid), "a reaped child is gone");
    }

    #[test]
    fn rows() {
        let m = Manifest { version: "0.4.0".into(), url: "u".into(), sha256: SHA_ABC.into(), notes: String::new() };
        assert!(row_of(&State::Idle).is_none());
        assert!(row_of(&State::Available(m.clone())).unwrap().clickable);
        assert!(!row_of(&State::Downloading(m.clone(), 42)).unwrap().clickable);
        assert!(row_of(&State::Downloading(m.clone(), 42)).unwrap().sub.contains("42%"));
        assert!(!row_of(&State::Installing(m.clone())).unwrap().clickable);
        assert!(!row_of(&State::Ready).unwrap().clickable);
        let f = row_of(&State::Failed(m, "sha256 mismatch".into())).unwrap();
        assert!(f.clickable && f.hover.contains("sha256"));
    }
}
