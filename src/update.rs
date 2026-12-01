//! Always the newest build, two ways.
//!
//! 1. The watch: when the app's own executable is replaced on disk (`scripts/dev-install.sh`, a copy to /Applications),
//!    the app saves its state and reopens itself — only after 10 s without input, and in the background (`open -g`)
//!    unless its window has focus, so it never takes the keyboard from another app.
//! 2. The release check (the web's UpdateRow, user-center/UpdateRow.svelte): a thread reads the manifest at
//!    [`MANIFEST_URL`] (`DECO_UPDATE_URL` overrides it) at launch and every 30 min, off the UI loop:
//!    `{"version": "0.4.0", "url": "<zip>", "sha256": "<hex>", "notes": "…"}`. A version greater than this build's
//!    (`CARGO_PKG_VERSION`, semver) puts "Nova versão · Clique pra atualizar" at the top of the sidebar's foot
//!    ([`card`]); offline, a 404 or a bad manifest only log. The click downloads the zip (redirects followed), checks
//!    its sha256, extracts it next to the running bundle (`ditto -x -k`, as scripts/install.sh), checks the bundle id
//!    and version in its Info.plist, drops the download quarantine, swaps it in with two renames (the old one goes
//!    back if the second fails, and is deleted only once the new one is in place) and reopens (the watch's reopen).
//!    The bundle is the running app's own (from `current_exe`), never a fixed /Applications path; a build under
//!    `target/` is never replaced (`DECO_UPDATE_IN_TARGET=1` allows it, tests). `DECO_UPDATE_AUTO=1` starts the
//!    install as soon as a newer version is found (tests). The check runs in a normal launch from a .app outside
//!    `target/`, and in any run with `DECO_UPDATE_URL`.

use crate::i18n;
use crate::icons::{self, Icon};
use crate::probe::Hits;
use crate::theme::Palette;
use egui::{Color32, FontId, Rect, Sense, Vec2, pos2, vec2};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, Once, OnceLock};
use std::time::{Duration, Instant, SystemTime};

/// Where the newest release is described. PENDING the hosting decision (a public releases repo, a bucket or a
/// route: decocms/chat-desktop is private, so the app can't read its releases). Until that URL exists it 404s
/// and the check stays quiet (one log line per try).
pub const MANIFEST_URL: &str = "https://github.com/decocms/chat-desktop-releases/releases/latest/download/latest.json";
const CHECK_EVERY: Duration = Duration::from_secs(30 * 60);
const BUNDLE_ID: &str = "com.decocms.chat.desktop";
/// A release zip is ~10 MB; anything past this is not ours.
const MAX_ZIP: u64 = 512 * 1024 * 1024;

// ---- 1. the watch ----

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
/// Set once a reopen is on its way: the watch and the self-update never both reopen.
static REOPENING: AtomicBool = AtomicBool::new(false);

/// The running app's .app (None under `cargo run`).
fn bundle() -> Option<PathBuf> {
    static B: OnceLock<Option<PathBuf>> = OnceLock::new();
    B.get_or_init(|| {
        let exe = std::env::current_exe().ok()?;
        Some(exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app"))?.to_path_buf())
    })
    .clone()
}

fn start() -> Option<Watch> {
    let exe = std::env::current_exe().ok()?;
    let bundle = bundle()?;
    let built = std::fs::metadata(&exe).ok()?.modified().ok()?;
    let now = Instant::now();
    Some(Watch { exe, bundle, built, seen: None, stable_since: now, checked: now, input: now })
}

/// Called every frame; cheap (a stat every 2 s, a lock). `normal`: not a scripted run (the watch is off in those
/// and outside a .app bundle, `cargo run`). Also starts the release check once, and acts on its state.
pub fn tick(ctx: &egui::Context, normal: bool) {
    release_tick(ctx, normal);
    if !normal {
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
        if let Some(m) = std::fs::metadata(&w.exe).ok().and_then(|m| m.modified().ok()).filter(|m| *m != w.built)
            && w.seen != Some(m)
        {
            (w.seen, w.stable_since) = (Some(m), now); // still being copied? wait until it stops changing
        }
    }
    let ready = w.seen.is_some() && now - w.stable_since >= Duration::from_secs(3) && now - w.input >= Duration::from_secs(10);
    if ready && reopen(ctx, &w.bundle, normal) {
        eprintln!("update: {} changed, reopening", w.exe.display());
        w.seen = None;
        w.built = SystemTime::now();
    }
    drop(g);
    ctx.request_repaint_after(Duration::from_secs(2));
}

/// Reopens `bundle` once this process is gone (a detached shell) and closes the window (eframe saves first).
/// A scripted run (tests) hands its environment to the new process: `open` would start it with launchd's (the
/// person's HOME and session).
fn reopen(ctx: &egui::Context, bundle: &Path, normal: bool) -> bool {
    if REOPENING.swap(true, Ordering::SeqCst) {
        return false;
    }
    let mut args: Vec<String> = vec!["-n".into()];
    if !ctx.input(|i| i.focused) {
        args.push("-g".into());
    }
    if !normal {
        for (k, v) in std::env::vars() {
            if k.starts_with("DECO_") || ["HOME", "VIBEBOOK_HOME", "LANG", "LC_ALL", "LC_MESSAGES"].contains(&k.as_str()) {
                args.extend(["--env".into(), format!("{k}={v}")]);
            }
        }
    }
    let spawned = Command::new("sh").args(["-c", "sleep 1; exec open \"$@\"", "sh"]).args(&args).arg(bundle).spawn();
    if spawned.is_err() {
        REOPENING.store(false, Ordering::SeqCst);
        return false;
    }
    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    true
}

// ---- 2. the release check ----

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Manifest {
    pub version: String,
    pub url: String,
    pub sha256: String,
    #[serde(default)]
    pub notes: String,
}

/// Why an install stopped: `what` is the card's line (an i18n key), `detail` the log's.
#[derive(Clone, Debug)]
pub struct Fail {
    pub what: &'static str,
    pub detail: String,
}

const DOWNLOAD: &str = "Não deu pra baixar";
const SHA: &str = "Download inválido (sha256)";
const UNPACK: &str = "O pacote não abriu";
const NOT_OURS: &str = "Pacote de outro app";
const WRONG_VERSION: &str = "Versão do pacote errada";
const NO_WRITE: &str = "Sem permissão na pasta";
const SWAP: &str = "Não deu pra trocar o app";
const LOCAL_BUILD: &str = "Build local (target/)";
const NO_BUNDLE: &str = "Fora de um .app";

fn fail(what: &'static str, detail: impl std::fmt::Display) -> Fail {
    Fail { what, detail: detail.to_string() }
}

#[derive(Clone, Debug)]
enum Status {
    Idle,
    Available(Manifest),
    Downloading(Option<f32>),
    Installing,
    Failed(Manifest, Fail),
    /// In place: reopen it.
    Installed(PathBuf),
}

static STATE: Mutex<Status> = Mutex::new(Status::Idle);

fn state() -> Status {
    STATE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn set(ctx: &egui::Context, s: Status) {
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) = s;
    ctx.request_repaint();
}

/// The manifest's URL when the check runs: always with `DECO_UPDATE_URL`; else only a normal launch from a .app
/// outside `target/` (not `cargo run`, not a local bundle.sh build, not the benches and screenshots).
fn manifest_url(normal: bool) -> Option<String> {
    if let Ok(u) = std::env::var("DECO_UPDATE_URL") {
        return Some(u).filter(|u| !u.is_empty());
    }
    (normal && bundle().is_some_and(|b| !in_target(&b))).then(|| MANIFEST_URL.to_string())
}

fn release_tick(ctx: &egui::Context, normal: bool) {
    static CHECK: Once = Once::new();
    CHECK.call_once(|| {
        if let Some(url) = manifest_url(normal) {
            let ctx = ctx.clone();
            let _ = std::thread::Builder::new().name("update-check".into()).spawn(move || {
                loop {
                    match check(&url) {
                        Ok(m) => offer(&ctx, m),
                        Err(e) => eprintln!("update: check {url}: {e}"),
                    }
                    std::thread::sleep(CHECK_EVERY);
                }
            });
        }
    });
    let s = state();
    if matches!(s, Status::Available(_)) && std::env::var_os("DECO_UPDATE_AUTO").is_some() {
        static AUTO: Once = Once::new();
        AUTO.call_once(|| start_install(ctx));
    }
    if let Status::Installed(b) = &s
        && reopen(ctx, b, normal)
    {
        eprintln!("update: installed in {}, reopening", b.display());
    }
}

/// GETs and parses the manifest (blocking: the check's thread).
fn check(url: &str) -> Result<Manifest, String> {
    let http = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;
    let body = http.get(url).send().and_then(|r| r.error_for_status()).and_then(|r| r.bytes()).map_err(|e| e.to_string())?;
    parse_manifest(&body)
}

/// A manifest the app can act on: a semver version, an https zip URL (http only on loopback, tests), a 64-hex sha256.
fn parse_manifest(body: &[u8]) -> Result<Manifest, String> {
    let m: Manifest = serde_json::from_slice(body).map_err(|e| format!("not a manifest: {e}"))?;
    if Version::parse(&m.version).is_none() {
        return Err(format!("version {:?} is not semver", m.version));
    }
    let url = reqwest::Url::parse(&m.url).map_err(|e| format!("url {:?}: {e}", m.url))?;
    let loopback = matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
    if !(url.scheme() == "https" || url.scheme() == "http" && loopback) {
        return Err(format!("url {:?} is not https", m.url));
    }
    if m.sha256.len() != 64 || !m.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("sha256 {:?} is not 64 hex digits", m.sha256));
    }
    Ok(m)
}

/// What a check found: a newer version shows the card (unless an install of it is under way); an older or equal one
/// hides it.
fn offer(ctx: &egui::Context, m: Manifest) {
    let mine = env!("CARGO_PKG_VERSION");
    let newer = is_newer(&m.version, mine);
    eprintln!("update: {} is {} (this is {mine})", m.version, if newer { "newer" } else { "not newer" });
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    match (&*g, newer) {
        (Status::Failed(old, _), true) if *old == m => return, // the card keeps its error; a click tries again
        (Status::Idle | Status::Available(_) | Status::Failed(..), true) => *g = Status::Available(m),
        (Status::Available(_) | Status::Failed(..), false) => *g = Status::Idle,
        _ => return, // an install under way
    }
    drop(g);
    ctx.request_repaint();
}

/// The click (or `DECO_UPDATE_AUTO`): download, check and swap on a thread of its own.
fn start_install(ctx: &egui::Context) {
    let m = match state() {
        Status::Available(m) | Status::Failed(m, _) => m,
        _ => return,
    };
    set(ctx, Status::Downloading(None));
    let ctx = ctx.clone();
    let _ = std::thread::Builder::new().name("update-install".into()).spawn(move || {
        eprintln!("update: installing {} from {}", m.version, m.url);
        let r = bundle().ok_or_else(|| fail(NO_BUNDLE, "not running from a .app")).and_then(|b| {
            install(&m, &b, |s| set(&ctx, s))?;
            Ok(b)
        });
        match r {
            Ok(b) => set(&ctx, Status::Installed(b)),
            Err(f) => {
                eprintln!("update: {} ({})", f.what, f.detail);
                set(&ctx, Status::Failed(m, f));
            }
        }
    });
}

fn in_target(bundle: &Path) -> bool {
    bundle.components().any(|c| c.as_os_str() == "target")
}

fn install(m: &Manifest, bundle: &Path, set: impl Fn(Status)) -> Result<(), Fail> {
    if in_target(bundle) && std::env::var_os("DECO_UPDATE_IN_TARGET").is_none() {
        return Err(fail(LOCAL_BUILD, format!("{} is a build under target/", bundle.display())));
    }
    let tmp = std::env::temp_dir().join(format!("deco-chat-update-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| fail(DOWNLOAD, format!("{}: {e}", tmp.display())))?;
    let zip = tmp.join("update.zip");
    let r = download(&m.url, &zip, |f| set(Status::Downloading(f))).and_then(|()| {
        set(Status::Installing);
        apply(&zip, &m.sha256, &m.version, bundle)
    });
    let _ = std::fs::remove_dir_all(&tmp);
    r
}

/// The zip at `url` into `to` (reqwest follows redirects), reporting the fraction done when the size is known.
fn download(url: &str, to: &Path, mut progress: impl FnMut(Option<f32>)) -> Result<(), Fail> {
    let http = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(600))
        .build()
        .map_err(|e| fail(DOWNLOAD, e))?;
    let mut res = http.get(url).send().and_then(|r| r.error_for_status()).map_err(|e| fail(DOWNLOAD, e))?;
    let total = res.content_length().filter(|n| *n > 0);
    if total.is_some_and(|n| n > MAX_ZIP) {
        return Err(fail(DOWNLOAD, format!("{} bytes is too big", total.unwrap_or(0))));
    }
    let mut file = std::fs::File::create(to).map_err(|e| fail(DOWNLOAD, format!("{}: {e}", to.display())))?;
    let (mut buf, mut got, mut shown) = (vec![0u8; 64 * 1024], 0u64, u64::MAX);
    loop {
        let n = res.read(&mut buf).map_err(|e| fail(DOWNLOAD, e))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| fail(DOWNLOAD, e))?;
        got += n as u64;
        if got > MAX_ZIP {
            return Err(fail(DOWNLOAD, "the download is too big"));
        }
        if let Some(t) = total.filter(|t| got * 100 / t != shown) {
            shown = got * 100 / t;
            progress(Some(got as f32 / t as f32));
        }
    }
    file.flush().map_err(|e| fail(DOWNLOAD, e))?;
    if total.is_some_and(|t| t != got) {
        return Err(fail(DOWNLOAD, format!("got {got} of {} bytes", total.unwrap_or(0))));
    }
    Ok(())
}

fn sha256_hex(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// The local half of an install: `zip`'s sha256 must be `sha256`; it is extracted next to `bundle` (same volume:
/// the swap is two renames), the app inside must be ours at `version`, then it takes `bundle`'s place.
fn apply(zip: &Path, sha256: &str, version: &str, bundle: &Path) -> Result<(), Fail> {
    let got = sha256_hex(zip).map_err(|e| fail(SHA, e))?;
    if !got.eq_ignore_ascii_case(sha256) {
        return Err(fail(SHA, format!("expected {sha256}, got {got}")));
    }
    let (dir, name) = match (bundle.parent(), bundle.file_name()) {
        (Some(d), Some(n)) => (d, n.to_string_lossy().into_owned()),
        _ => return Err(fail(NO_BUNDLE, bundle.display())),
    };
    let pid = std::process::id();
    let stage = dir.join(format!(".{name}.new-{pid}"));
    let _ = std::fs::remove_dir_all(&stage);
    std::fs::create_dir(&stage).map_err(|e| fail(NO_WRITE, format!("{}: {e}", dir.display())))?;
    let r = unpack(zip, &stage).and_then(|app| {
        check_bundle(&app, version)?;
        // not notarized: a quarantined app would not open (scripts/install.sh does the same)
        let _ = Command::new("xattr").args(["-dr", "com.apple.quarantine"]).arg(&app).status();
        swap(&app, bundle, &dir.join(format!(".{name}.old-{pid}")))
    });
    let _ = std::fs::remove_dir_all(&stage);
    r
}

/// `ditto -x -k` (as install.sh), then the one .app at the top of what came out.
fn unpack(zip: &Path, into: &Path) -> Result<PathBuf, Fail> {
    let out = Command::new("/usr/bin/ditto").args(["-x", "-k"]).arg(zip).arg(into).output().map_err(|e| fail(UNPACK, e))?;
    if !out.status.success() {
        return Err(fail(UNPACK, String::from_utf8_lossy(&out.stderr).trim()));
    }
    let apps: Vec<PathBuf> = std::fs::read_dir(into)
        .map_err(|e| fail(UNPACK, e))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_dir() && p.extension().is_some_and(|e| e == "app"))
        .collect();
    match &apps[..] {
        [app] => Ok(app.clone()),
        _ => Err(fail(UNPACK, format!("{} .app in the zip, want 1", apps.len()))),
    }
}

fn plist_value(plist: &Path, key: &str) -> Option<String> {
    let out = Command::new("/usr/bin/plutil").args(["-extract", key, "raw", "-o", "-"]).arg(plist).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Ours (bundle id), at the manifest's version (else the card would come back after the reopen), with its executable.
fn check_bundle(app: &Path, version: &str) -> Result<(), Fail> {
    let plist = app.join("Contents/Info.plist");
    let id = plist_value(&plist, "CFBundleIdentifier").unwrap_or_default();
    if id != BUNDLE_ID {
        return Err(fail(NOT_OURS, format!("CFBundleIdentifier {id:?}")));
    }
    let v = plist_value(&plist, "CFBundleShortVersionString").unwrap_or_default();
    if Version::parse(&v).is_none() || Version::parse(&v) != Version::parse(version) {
        return Err(fail(WRONG_VERSION, format!("the app inside is {v:?}, the manifest says {version:?}")));
    }
    let exe = plist_value(&plist, "CFBundleExecutable").unwrap_or_default();
    if exe.is_empty() || !app.join("Contents/MacOS").join(&exe).is_file() {
        return Err(fail(NOT_OURS, format!("no executable {exe:?}")));
    }
    Ok(())
}

/// `new` takes `bundle`'s place: `bundle` → `old`, `new` → `bundle` (on failure `old` goes back), then `old` goes.
fn swap(new: &Path, bundle: &Path, old: &Path) -> Result<(), Fail> {
    // only ever our own app (install.sh's guard)
    if bundle.exists() && plist_value(&bundle.join("Contents/Info.plist"), "CFBundleIdentifier").as_deref() != Some(BUNDLE_ID) {
        return Err(fail(SWAP, format!("{} is another app", bundle.display())));
    }
    let _ = std::fs::remove_dir_all(old);
    std::fs::rename(bundle, old).map_err(|e| fail(if e.kind() == std::io::ErrorKind::PermissionDenied { NO_WRITE } else { SWAP }, e))?;
    if let Err(e) = std::fs::rename(new, bundle) {
        let back = std::fs::rename(old, bundle);
        return Err(fail(SWAP, format!("{e} (old app put back: {back:?})")));
    }
    if let Err(e) = std::fs::remove_dir_all(old) {
        eprintln!("update: could not remove {}: {e}", old.display());
    }
    Ok(())
}

// ---- semver (precedence only: https://semver.org/#spec-item-11) ----

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Ident {
    // numeric identifiers sort before alphanumeric ones
    Num(u64),
    Alpha(String),
}

#[derive(Debug, PartialEq, Eq)]
struct Version {
    core: [u64; 3],
    pre: Vec<Ident>,
}

impl Version {
    /// `MAJOR.MINOR.PATCH[-pre][+build]`, a leading `v` allowed; anything else is None.
    fn parse(s: &str) -> Option<Version> {
        let s = s.trim();
        let s = s.strip_prefix('v').unwrap_or(s);
        let s = s.split_once('+').map_or(s, |(v, _)| v);
        let (core_s, pre_s) = match s.split_once('-') {
            Some((c, p)) => (c, Some(p)),
            None => (s, None),
        };
        let mut parts = core_s.split('.');
        let mut core = [0u64; 3];
        for n in &mut core {
            let p = parts.next()?;
            if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) || (p.len() > 1 && p.starts_with('0')) {
                return None;
            }
            *n = p.parse().ok()?;
        }
        if parts.next().is_some() {
            return None;
        }
        let pre = match pre_s {
            None => Vec::new(),
            Some(p) => p
                .split('.')
                .map(|id| match id {
                    "" => None,
                    _ if !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') => None,
                    _ if id.bytes().all(|b| b.is_ascii_digit()) => id.parse().ok().map(Ident::Num),
                    _ => Some(Ident::Alpha(id.to_string())),
                })
                .collect::<Option<Vec<_>>>()?,
        };
        Some(Version { core, pre })
    }
}

impl Ord for Version {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        // a pre-release is older than its release; between pre-releases, field by field (a shorter prefix is older)
        self.core.cmp(&o.core).then_with(|| match (self.pre.is_empty(), o.pre.is_empty()) {
            (true, true) => std::cmp::Ordering::Equal,
            (true, false) => std::cmp::Ordering::Greater,
            (false, true) => std::cmp::Ordering::Less,
            (false, false) => self.pre.cmp(&o.pre),
        })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}

/// `candidate` is a greater semver than `current`; false when either is not semver.
fn is_newer(candidate: &str, current: &str) -> bool {
    matches!((Version::parse(candidate), Version::parse(current)), (Some(a), Some(b)) if a > b)
}

// ---- the card ----

/// The height the card takes at the top of the sidebar's foot (48 + the 2 pt gap), 0 with nothing to show.
pub fn card_height() -> f32 {
    if matches!(state(), Status::Idle) { 0.0 } else { 50.0 }
}

/// The web's UpdateRow (min-h-12 rounded-lg bg-brand, a 28 pt brand-foreground tile with refresh-cw-01, "Nova versão"
/// over "Clique pra atualizar"), drawn in `rect`. While it installs: a spinner and Baixando… / Instalando… /
/// Reabrindo…; an error stays in the card (red), and a click tries again.
pub fn card(ui: &mut egui::Ui, rect: Rect, p: &Palette, hits: &mut Hits) {
    let s = state();
    let (title, sub, busy) = match &s {
        Status::Idle => return,
        Status::Available(_) => (i18n::tr("Nova versão"), i18n::tr("Clique pra atualizar").to_string(), false),
        Status::Downloading(Some(f)) => (i18n::tr("Nova versão"), i18n::trf("Baixando… {n}%", &[("n", &format!("{:.0}", f * 100.0))]), true),
        Status::Downloading(None) => (i18n::tr("Nova versão"), i18n::tr("Baixando…").to_string(), true),
        Status::Installing => (i18n::tr("Nova versão"), i18n::tr("Instalando…").to_string(), true),
        Status::Installed(_) => (i18n::tr("Nova versão"), i18n::tr("Reabrindo…").to_string(), true),
        Status::Failed(_, f) => (i18n::tr("Não deu pra atualizar"), i18n::tr(f.what).to_string(), false),
    };
    let failed = matches!(s, Status::Failed(..));
    let clickable = !busy;
    let resp = ui.interact(rect, egui::Id::new("update_card"), if clickable { Sense::click() } else { Sense::hover() });
    hits.insert("update_card".into(), rect);
    // text-brand-foreground on bg-brand (#07401a on #d0ec1a, both themes); an error on bg-destructive
    let (bg, fg) = if failed { (p.destructive, p.destructive_fg) } else { (p.brand, Color32::from_rgb(0x07, 0x40, 0x1a)) };
    let dim = |c: u8| (c as f32 * 0.95).round() as u8;
    let bg = if clickable && resp.hovered() { Color32::from_rgb(dim(bg.r()), dim(bg.g()), dim(bg.b())) } else { bg }; // hover:brightness-95
    ui.painter().rect_filled(rect, 8.0, bg);
    let tile = Rect::from_center_size(pos2(rect.left() + 10.0 + 14.0, rect.center().y), Vec2::splat(28.0));
    ui.painter().rect_filled(tile, 8.0, fg);
    if busy {
        egui::Spinner::new().size(16.0).color(bg).paint_at(ui, Rect::from_center_size(tile.center(), Vec2::splat(16.0)));
    } else {
        icons::paint(ui.painter(), tile, Icon::Refresh, 16.0, bg);
    }
    let x = tile.right() + 10.0;
    let w = rect.right() - 10.0 - x;
    for (text, font, dy) in [(title.to_string(), crate::md::semibold(14.0), -8.0), (sub, FontId::proportional(12.0), 9.0)] {
        let mut job = egui::text::LayoutJob::simple_singleline(text, font, fg);
        job.wrap = egui::text::TextWrapping::truncate_at_width(w);
        let g = ui.fonts_mut(|f| f.layout_job(job));
        ui.painter().galley(pos2(x, rect.center().y + dy - g.size().y / 2.0), g, fg);
    }
    if let Status::Downloading(Some(f)) = &s {
        let bar = Rect::from_min_size(pos2(rect.left() + 8.0, rect.bottom() - 4.0), vec2((rect.width() - 16.0) * f.clamp(0.0, 1.0), 2.0));
        ui.painter().rect_filled(bar, 1.0, fg);
    }
    let tip = match &s {
        Status::Available(m) if m.notes.trim().is_empty() => format!("deco.chat Desktop {}", m.version),
        Status::Available(m) => format!("deco.chat Desktop {}\n\n{}", m.version, m.notes.trim()),
        Status::Failed(m, f) => format!("deco.chat Desktop {}: {}\n{}", m.version, f.detail, i18n::tr("Clique pra tentar de novo")),
        _ => String::new(),
    };
    let resp = if tip.is_empty() { resp } else { resp.on_hover_text(tip) };
    if resp.on_hover_cursor(if clickable { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default }).clicked() {
        start_install(ui.ctx());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_order() {
        for (a, b) in [
            ("0.4.0", "0.3.0"),
            ("0.3.1", "0.3.0"),
            ("1.0.0", "0.99.99"),
            ("1.10.0", "1.9.0"),
            ("v0.4.0", "0.3.0"),
            ("0.4.0-beta.1", "0.3.0"),
            ("0.4.0", "0.4.0-rc.1"),
            ("0.4.0-beta.11", "0.4.0-beta.2"),
            ("0.4.0-beta", "0.4.0-alpha.9"),
            ("0.4.0-alpha.1", "0.4.0-alpha"),
            ("0.4.0-alpha", "0.4.0-1"),
        ] {
            assert!(is_newer(a, b), "{a} > {b}");
            assert!(!is_newer(b, a), "{b} < {a}");
        }
        assert!(!is_newer("0.3.0", "0.3.0"));
        assert!(!is_newer("0.3.0+build.7", "0.3.0"), "build metadata has no precedence");
        assert!(!is_newer("0.4.0-rc.1", "0.4.0"));
    }

    #[test]
    fn semver_garbage_is_never_newer() {
        for g in ["", "latest", "0.4", "0.4.0.1", "01.0.0", "1.0.0-", "1.0.0-a..b", "1.0.0-a_b", "x.y.z", "-1.0.0", "1.0.0 beta", "99999999999999999999.0.0"] {
            assert!(Version::parse(g).is_none(), "{g:?} parses");
            assert!(!is_newer(g, "0.3.0"), "{g:?} is newer");
            assert!(!is_newer("9.9.9", g), "newer than {g:?}");
        }
    }

    const SHA0: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

    #[test]
    fn manifest_parsing() {
        let ok = format!(r#"{{"version":"0.4.0","url":"https://example.com/d.zip","sha256":"{SHA0}","notes":"x","extra":1}}"#);
        let m = parse_manifest(ok.as_bytes()).unwrap();
        assert_eq!((m.version.as_str(), m.notes.as_str()), ("0.4.0", "x"));
        // notes are optional; a loopback http URL is fine (tests)
        let local = format!(r#"{{"version":"0.4.0","url":"http://127.0.0.1:8765/d.zip","sha256":"{}"}}"#, SHA0.to_uppercase());
        assert_eq!(parse_manifest(local.as_bytes()).unwrap().notes, "");
        for bad in [
            "".to_string(),
            "<html>404</html>".to_string(),
            "[]".to_string(),
            r#"{"version":"0.4.0","url":"https://example.com/d.zip"}"#.to_string(),
            format!(r#"{{"version":"0.4","url":"https://example.com/d.zip","sha256":"{SHA0}"}}"#),
            format!(r#"{{"version":"0.4.0","url":"http://example.com/d.zip","sha256":"{SHA0}"}}"#),
            format!(r#"{{"version":"0.4.0","url":"http://127.0.0.1.evil.com/d.zip","sha256":"{SHA0}"}}"#),
            format!(r#"{{"version":"0.4.0","url":"http://127.0.0.1:@evil.com/d.zip","sha256":"{SHA0}"}}"#),
            format!(r#"{{"version":"0.4.0","url":"not a url","sha256":"{SHA0}"}}"#),
            format!(r#"{{"version":"0.4.0","url":"file:///tmp/d.zip","sha256":"{SHA0}"}}"#),
            r#"{"version":"0.4.0","url":"https://example.com/d.zip","sha256":"abc"}"#.to_string(),
            format!(r#"{{"version":"0.4.0","url":"https://example.com/d.zip","sha256":"{}"}}"#, "z".repeat(64)),
            format!(r#"{{"version":4,"url":"https://example.com/d.zip","sha256":"{SHA0}"}}"#),
        ] {
            assert!(parse_manifest(bad.as_bytes()).is_err(), "{bad:?} parses");
        }
    }

    #[test]
    fn target_builds_are_local() {
        assert!(in_target(Path::new("/Users/x/chat-desktop/target/deco.chat Desktop.app")));
        assert!(!in_target(Path::new("/Applications/deco.chat Desktop.app")));
        assert!(!in_target(Path::new("/Users/x/targets/deco.chat Desktop.app")));
    }

    /// A scratch dir with an installed app at 0.3.0 and a zip of `id` at `version`; returns (dir, installed, zip).
    fn fixture(test: &str, id: &str, version: &str) -> (PathBuf, PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("deco-update-test-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let make = |at: &Path, id: &str, version: &str| {
            std::fs::create_dir_all(at.join("Contents/MacOS")).unwrap();
            std::fs::write(at.join("Contents/MacOS/deco-chat-desktop"), version).unwrap();
            let plist = format!(
                r#"<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd"><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>{id}</string><key>CFBundleExecutable</key><string>deco-chat-desktop</string><key>CFBundleShortVersionString</key><string>{version}</string></dict></plist>"#
            );
            std::fs::write(at.join("Contents/Info.plist"), plist).unwrap();
        };
        let installed = dir.join("Applications/deco.chat Desktop.app");
        make(&installed, BUNDLE_ID, "0.3.0");
        let src = dir.join("build/deco.chat Desktop.app");
        make(&src, id, version);
        let zip = dir.join("update.zip");
        let ok = Command::new("/usr/bin/ditto").args(["-c", "-k", "--keepParent"]).arg(&src).arg(&zip).status().unwrap();
        assert!(ok.success());
        (dir, installed, zip)
    }

    fn installed_version(app: &Path) -> String {
        plist_value(&app.join("Contents/Info.plist"), "CFBundleShortVersionString").unwrap()
    }

    /// Nothing but the app in its folder: no staging or old copy left behind.
    fn alone(app: &Path) -> bool {
        std::fs::read_dir(app.parent().unwrap()).unwrap().count() == 1
    }

    #[test]
    fn apply_swaps_in_the_new_app() {
        let (dir, app, zip) = fixture("ok", BUNDLE_ID, "0.4.0");
        let sha = sha256_hex(&zip).unwrap();
        apply(&zip, &sha.to_uppercase(), "0.4.0", &app).unwrap();
        assert_eq!(installed_version(&app), "0.4.0");
        assert_eq!(std::fs::read_to_string(app.join("Contents/MacOS/deco-chat-desktop")).unwrap(), "0.4.0");
        assert!(alone(&app));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn apply_rejects_a_sha_mismatch() {
        let (dir, app, zip) = fixture("sha", BUNDLE_ID, "0.4.0");
        let e = apply(&zip, SHA0, "0.4.0", &app).unwrap_err();
        assert_eq!(e.what, SHA);
        assert_eq!(installed_version(&app), "0.3.0");
        assert!(alone(&app));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn apply_rejects_another_bundle_id() {
        let (dir, app, zip) = fixture("id", "com.example.other", "0.4.0");
        let e = apply(&zip, &sha256_hex(&zip).unwrap(), "0.4.0", &app).unwrap_err();
        assert_eq!(e.what, NOT_OURS);
        assert_eq!(installed_version(&app), "0.3.0");
        assert!(alone(&app));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn apply_rejects_a_version_other_than_the_manifest() {
        let (dir, app, zip) = fixture("ver", BUNDLE_ID, "0.3.5");
        let e = apply(&zip, &sha256_hex(&zip).unwrap(), "0.4.0", &app).unwrap_err();
        assert_eq!(e.what, WRONG_VERSION);
        assert_eq!(installed_version(&app), "0.3.0");
        assert!(alone(&app));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn apply_rejects_a_zip_that_is_not_a_zip() {
        let (dir, app, _) = fixture("junk", BUNDLE_ID, "0.4.0");
        let junk = dir.join("junk.zip");
        std::fs::write(&junk, b"not a zip").unwrap();
        let e = apply(&junk, &sha256_hex(&junk).unwrap(), "0.4.0", &app).unwrap_err();
        assert_eq!(e.what, UNPACK);
        assert_eq!(installed_version(&app), "0.3.0");
        assert!(alone(&app));
        let _ = std::fs::remove_dir_all(dir);
    }
}
