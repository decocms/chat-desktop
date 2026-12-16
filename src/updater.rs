//! The update in place (Thales, Dec 2026: "Nova versão" made the app flash, close and reopen). Before, a click ran the
//! server's setup.sh, which killed the app at once (and everything under its Contents/MacOS), replaced the bundle, ran
//! its other steps and `open`ed the new one: a window gone for many seconds, a fresh one with nothing restored.
//! Now the app keeps running while it gets the new version:
//! 1. `stage` (a worker thread, tray.rs): the release's file from `/api/tray/latest`'s `assets` (GitHub, as setup.sh
//!    takes it), with its bytes counted for the progress bar, checked against the release's `SHA256SUMS.txt`, then
//!    unpacked and checked (macOS: the version in Info.plist, the app's and the CLI's executables, `codesign --verify`)
//!    into a folder beside the running app (`.deco.chat-update`, same volume, so the swap is a rename). Nothing that
//!    runs is touched; a failure leaves the running app as it was ("Tentar de novo").
//! 2. "Pronto · Reiniciar agora" (or the next normal quit): the window closes the normal way (eframe saves the room, the
//!    thread and the window's frame), and a helper (this same executable, `--apply-update`, in a session of its own)
//!    waits for the app and its core to end, swaps the bundles in one step (macOS `renamex_np` RENAME_SWAP: there is no
//!    moment without an app) and opens the new one with `--updated` (it fades in on its first frame, on the same room).
//!    herdr-core (`hc`, the Claudes' terminals) is never stopped. The old bundle stays in the folder as `previous.app`
//!    until nothing runs from it.
//! - Linux (an AppImage): the same download beside the AppImage; applying is a rename over it, then the new one runs.
//! - Windows: the .msi is staged; "Reiniciar agora" runs it (`msiexec /passive`) once the app ended, then opens the app.
//!
//! Without a place to stage (a dev build, a folder this user can't write, a .deb) the app updates as before (app_update.rs).

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

/// The staging folder's name, beside the app (or the AppImage).
pub const STAGE_DIR: &str = ".deco.chat-update";
/// What the folder keeps between launches: the version staged (so a restart later still finds it).
const STAGED_JSON: &str = "staged.json";

/// The newest release as `/api/tray/latest` gives it (`{version, tag, assets: {<key>: <url>}}`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Release {
    pub version: String,
    pub assets: HashMap<String, String>,
}

fn is_version(v: &str) -> bool {
    let p: Vec<&str> = v.split('.').collect();
    p.len() == 3 && p.iter().all(|x| !x.is_empty() && x.len() <= 4 && x.bytes().all(|b| b.is_ascii_digit()))
}

/// The release from the feed's answer, or None (no valid version).
pub fn release_of(body: &str) -> Option<Release> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    let version = v["version"].as_str()?.trim();
    if !is_version(version) {
        return None;
    }
    let assets = v["assets"]
        .as_object()
        .map(|o| o.iter().filter_map(|(k, u)| Some((k.clone(), u.as_str()?.to_string()))).collect())
        .unwrap_or_default();
    Some(Release { version: version.to_string(), assets })
}

/// The release file for this computer (setup.sh's names): the .app's tarball on macOS, the AppImage on Linux (only
/// when this runs from one), the .msi on Windows.
pub fn asset_key(os: &str, arch: &str, appimage: bool) -> Option<&'static str> {
    match (os, arch) {
        ("macos", "aarch64") => Some("macos-aarch64.app.tar.gz"),
        ("macos", "x86_64") => Some("macos-x86_64.app.tar.gz"),
        ("linux", "x86_64") if appimage => Some("linux-x86_64.AppImage"),
        ("windows", "x86_64") => Some("windows-x86_64.msi"),
        _ => None,
    }
}

/// Whether the app may download `url`: GitHub's releases over https (setup.sh's rule), or a loopback server when the
/// origin is one (tests, local dev).
pub fn trusted_asset(url: &str, origin: &str) -> bool {
    url.starts_with("https://github.com/") || (crate::app_update::loopback(origin) && crate::app_update::loopback(url))
}

/// The release's checksums, beside its file: `.../download/v1.2.3/deco.chat-x` → `.../download/v1.2.3/SHA256SUMS.txt`.
pub fn sums_url(asset: &str) -> Option<String> {
    let (dir, file) = asset.rsplit_once('/')?;
    (!file.is_empty() && !dir.ends_with('/')).then(|| format!("{dir}/SHA256SUMS.txt"))
}

/// The sha256 (lowercase hex) of `file` in a `sha256sum` listing (`<hex>  <name>` or `<hex> *<name>`).
pub fn sum_for(sums: &str, file: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let (hex, name) = l.trim().split_once(char::is_whitespace)?;
        let name = name.trim_start().trim_start_matches('*');
        (name == file && hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit())).then(|| hex.to_ascii_lowercase())
    })
}

/// What this app replaces when it applies.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// macOS: the running .app bundle.
    MacApp(PathBuf),
    /// Linux: the AppImage file this runs from (`APPIMAGE`).
    AppImage(PathBuf),
    /// Windows: the installed executable (the .msi replaces its folder).
    Msi(PathBuf),
}

/// Where and how this app stages and applies an update.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub target: Target,
    /// The staging folder (same volume as the target on macOS and Linux).
    pub dir: PathBuf,
    /// The release file's key in the feed's assets.
    pub key: &'static str,
}

impl Plan {
    /// This app's plan, or None: it updates as before (app_update.rs). Scripted runs stage only with
    /// `DECO_UPDATE_APP=<a test bundle or AppImage>` (never the installed app).
    pub fn here() -> Option<Plan> {
        let exe = std::env::current_exe().ok()?;
        let test = std::env::var_os("DECO_UPDATE_APP").map(PathBuf::from);
        if !crate::cache_on() && test.is_none() {
            return None;
        }
        let os = std::env::consts::OS;
        let appimage = std::env::var_os("APPIMAGE").map(PathBuf::from);
        let key = asset_key(os, std::env::consts::ARCH, appimage.is_some() || (os == "linux" && test.is_some()))?;
        let target = match os {
            "macos" => Target::MacApp(test.or_else(|| crate::app_update::owner_app(&exe, &dirs::home_dir()?))?),
            "linux" => Target::AppImage(test.or(appimage)?),
            "windows" => Target::Msi(test.unwrap_or(exe)),
            _ => return None,
        };
        Plan::for_target(target, key)
    }

    /// The plan for `target`: its staging folder must be writable (an admin's /Applications isn't for everyone: then
    /// None, and setup.sh's way, which falls back to ~/Applications).
    pub fn for_target(target: Target, key: &'static str) -> Option<Plan> {
        let dir = match &target {
            Target::MacApp(p) | Target::AppImage(p) => p.parent()?.join(STAGE_DIR),
            Target::Msi(_) => dirs::cache_dir()?.join("deco-chat-desktop").join("update"),
        };
        std::fs::create_dir_all(&dir).ok()?;
        let probe = dir.join(format!(".w{}", std::process::id()));
        std::fs::write(&probe, b"").ok()?;
        let _ = std::fs::remove_file(&probe);
        Some(Plan { target, dir, key })
    }

    /// The staged new version's path in the folder.
    pub fn staged(&self) -> PathBuf {
        self.dir.join(match self.target {
            Target::MacApp(_) => "deco.chat.app",
            Target::AppImage(_) => "deco.chat.AppImage",
            Target::Msi(_) => "deco.chat.msi",
        })
    }

    /// The old bundle after a swap, until nothing runs from it.
    pub fn previous(&self) -> PathBuf {
        self.dir.join("previous.app")
    }

    /// The version staged and still whole (its file is there; on macOS its Info.plist says that version), or None.
    pub fn staged_version(&self) -> Option<String> {
        let raw = std::fs::read_to_string(self.dir.join(STAGED_JSON)).ok()?;
        let v: serde_json::Value = serde_json::from_str(&raw).ok()?;
        let version = v["version"].as_str().filter(|v| is_version(v))?.to_string();
        let staged = self.staged();
        let whole = match self.target {
            Target::MacApp(_) => plist_version_of(&staged).as_deref() == Some(version.as_str()),
            _ => staged.is_file(),
        };
        whole.then_some(version)
    }

    /// Clears what a staging left (a part file, an unpack folder, a staged version), and the previous bundle when
    /// nothing runs from it any more.
    pub fn clear(&self) {
        let _ = std::fs::remove_file(self.dir.join(STAGED_JSON));
        let _ = std::fs::remove_file(self.dir.join("download.part"));
        let _ = remove_any(&self.dir.join("unpack"));
        let _ = remove_any(&self.staged());
        self.clear_previous();
    }

    /// Removes `previous.app` unless something still runs from it (herdr-core's `hc` keeps the Claudes' terminals and
    /// may run from the old bundle until it restarts).
    pub fn clear_previous(&self) {
        let prev = self.previous();
        if prev.exists() && leftovers(&ps(), &prev, std::process::id(), true).is_empty() {
            let _ = remove_any(&prev);
        }
    }
}

fn remove_any(p: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => std::fs::remove_dir_all(p),
        Ok(_) => std::fs::remove_file(p),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

fn plist_version_of(app: &Path) -> Option<String> {
    crate::app_update::plist_version(&std::fs::read_to_string(app.join("Contents/Info.plist")).ok()?)
}

/// What the staging worker tells the UI.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Bytes downloaded of `total` (0 = unknown).
    Bytes { got: u64, total: u64 },
    /// Downloaded: checking the sum and the bundle.
    Verifying,
    /// Staged: this version waits for a restart.
    Ready(String),
    Failed(String),
}

/// How long a download may take in all (a stalled one ends as a failure, "Tentar de novo").
const DOWNLOAD_LIMIT: std::time::Duration = std::time::Duration::from_secs(30 * 60);

fn client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(20))
        .timeout(DOWNLOAD_LIMIT)
        .build()
        .map_err(|e| e.to_string())
}

/// Downloads `url` into `to`, hashing as it goes; `on` hears the bytes (at most every 60 ms, and at the end). The sha256
/// (hex) of what was written.
pub fn download(url: &str, to: &Path, on: &mut dyn FnMut(Step)) -> Result<String, String> {
    use sha2::Digest;
    use std::io::Write;
    let res = client()?.get(url).send().map_err(|e| format!("{url}: {e}"))?;
    if !res.status().is_success() {
        return Err(format!("{url}: {}", res.status()));
    }
    let total = res.content_length().unwrap_or(0);
    let mut res = res;
    let mut out = std::io::BufWriter::new(std::fs::File::create(to).map_err(|e| format!("{}: {e}", to.display()))?);
    let mut hash = sha2::Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let (mut got, mut told) = (0u64, std::time::Instant::now() - std::time::Duration::from_secs(1));
    on(Step::Bytes { got: 0, total });
    loop {
        let n = res.read(&mut buf).map_err(|e| format!("download: {e}"))?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n]).map_err(|e| format!("{}: {e}", to.display()))?;
        hash.update(&buf[..n]);
        got += n as u64;
        if told.elapsed() >= std::time::Duration::from_millis(60) {
            told = std::time::Instant::now();
            on(Step::Bytes { got, total });
        }
    }
    out.flush().map_err(|e| format!("{}: {e}", to.display()))?;
    if total > 0 && got != total {
        return Err(format!("download ended at {got} of {total} bytes"));
    }
    on(Step::Bytes { got, total: total.max(got) });
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// The release's checksum for `url`'s file (its SHA256SUMS.txt).
fn expected_sum(url: &str) -> Result<String, String> {
    let sums = sums_url(url).ok_or("no checksum file for this release")?;
    let res = client()?.get(&sums).send().map_err(|e| format!("{sums}: {e}"))?;
    if !res.status().is_success() {
        return Err(format!("{sums}: {}", res.status()));
    }
    let text = res.text().map_err(|e| format!("{sums}: {e}"))?;
    let file = url.rsplit('/').next().unwrap_or_default();
    sum_for(&text, file).ok_or_else(|| format!("{file} is not in {sums}"))
}

/// Checks an unpacked deco.chat.app: Info.plist says `version`, the app's executable and its CLI are there and
/// executable, and (macOS) its signature holds (`codesign --verify --deep --strict`: the release's ad hoc signature
/// seals every file, so a damaged or half-unpacked bundle fails).
pub fn verify_app(app: &Path, version: &str) -> Result<(), String> {
    let got = plist_version_of(app).ok_or("the new app has no version")?;
    if got != version {
        return Err(format!("the new app is {got}, not {version}"));
    }
    for exe in ["deco-chat-desktop", "deco-chat"] {
        let f = app.join("Contents/MacOS").join(exe);
        if !executable(&f) {
            return Err(format!("the new app has no {exe}"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        let ok = std::process::Command::new("/usr/bin/codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(app)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map_err(|e| format!("codesign: {e}"))?
            .success();
        if !ok {
            return Err("the new app's signature does not hold".into());
        }
    }
    Ok(())
}

fn executable(f: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(f).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        f.is_file()
    }
}

/// Gets `version` from `url` into the plan's folder, telling `on` how it goes. Never touches the running app; on a
/// failure the folder is cleared (no half-staged version stays).
pub fn stage(plan: &Plan, version: &str, url: &str, on: &mut dyn FnMut(Step)) -> Result<(), String> {
    let done = stage_inner(plan, version, url, on);
    if done.is_err() {
        plan.clear();
    }
    done
}

fn stage_inner(plan: &Plan, version: &str, url: &str, on: &mut dyn FnMut(Step)) -> Result<(), String> {
    plan.clear();
    std::fs::create_dir_all(&plan.dir).map_err(|e| format!("{}: {e}", plan.dir.display()))?;
    let want = expected_sum(url)?;
    let part = plan.dir.join("download.part");
    let got = download(url, &part, on)?;
    on(Step::Verifying);
    if got != want {
        return Err(format!("checksum mismatch: {got}, release says {want}"));
    }
    let staged = plan.staged();
    match plan.target {
        Target::MacApp(_) => {
            let unpack = plan.dir.join("unpack");
            std::fs::create_dir_all(&unpack).map_err(|e| e.to_string())?;
            let ok = std::process::Command::new("tar")
                .arg("-xzf")
                .arg(&part)
                .arg("-C")
                .arg(&unpack)
                .status()
                .map_err(|e| format!("tar: {e}"))?
                .success();
            if !ok {
                return Err("couldn't unpack the new app".into());
            }
            let app = unpack.join("deco.chat.app");
            #[cfg(target_os = "macos")]
            let _ = std::process::Command::new("/usr/bin/xattr").args(["-dr", "com.apple.quarantine"]).arg(&app).status();
            verify_app(&app, version)?;
            std::fs::rename(&app, &staged).map_err(|e| format!("{}: {e}", staged.display()))?;
            let _ = std::fs::remove_dir_all(&unpack);
            let _ = std::fs::remove_file(&part);
        }
        Target::AppImage(_) | Target::Msi(_) => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
            }
            std::fs::rename(&part, &staged).map_err(|e| format!("{}: {e}", staged.display()))?;
        }
    }
    let note = serde_json::json!({ "version": version, "sha256": want }).to_string();
    std::fs::write(plan.dir.join(STAGED_JSON), note).map_err(|e| e.to_string())?;
    on(Step::Ready(version.to_string()));
    Ok(())
}

// ---- applying ----

/// `ps -axo pid=,command=` (unix), for `leftovers`.
pub fn ps() -> String {
    #[cfg(unix)]
    {
        std::process::Command::new("ps").args(["-axo", "pid=,command="]).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
    }
    #[cfg(not(unix))]
    {
        String::new()
    }
}

/// The processes (from `ps`) that run a program of `app` (its Contents/MacOS), but not `me` and, unless `with_hc`,
/// not herdr-core (`hc`: the Claudes' terminals run in it; the helper never stops it, it restarts it after the swap:
/// `restart_hc`).
pub fn leftovers(ps: &str, app: &Path, me: u32, with_hc: bool) -> Vec<u32> {
    let dir = format!("{}/Contents/MacOS/", app.display());
    let hc = format!("{dir}hc");
    ps.lines()
        .filter_map(|l| {
            let (pid, cmd) = l.trim().split_once(char::is_whitespace)?;
            let pid: u32 = pid.parse().ok()?;
            let cmd = cmd.trim_start();
            let is_hc = cmd == hc || cmd.starts_with(&format!("{hc} "));
            (pid != me && cmd.starts_with(&dir) && (with_hc || !is_hc)).then_some(pid)
        })
        .collect()
}

/// Whether `ps` shows herdr-core running from `app`'s own `hc` (the core or its holders). Only then does the swap leave
/// a core whose build is gone: hc tells builds apart by the file (dev, inode, mtime, size), so after the swap the old
/// core starts `hc hold` from the same path, now the new binary, and refuses it ("holder build … is not current"); the
/// runner then gets "no holder" for every new terminal. An hc from elsewhere (on PATH, `DECO_CHAT_HC`: the CLI's
/// `findHc` takes those first) is not the app's to restart.
#[cfg_attr(not(unix), allow(dead_code))] // the helper's (unix); Windows checks in its script (`msi_script`)
pub fn runs_app_hc(ps: &str, app: &Path) -> bool {
    let hc = format!("{}/Contents/MacOS/hc", app.display());
    ps.lines().any(|l| {
        let cmd = l.trim().split_once(char::is_whitespace).map_or("", |(_, c)| c.trim_start());
        cmd == hc || cmd.starts_with(&format!("{hc} "))
    })
}

/// How long `hc server restart` may take (it returns once the old core has exited; herdr-core waits up to 30 s).
#[cfg(unix)]
const HC_RESTART_LIMIT: std::time::Duration = std::time::Duration::from_secs(20);

/// After the swap: `<app>/Contents/MacOS/hc server restart` (the new hc), so the core runs the new build and takes the
/// new holders; the Claudes' terminals keep running (herdr-core: "programs keep running"). Only when `runs_app_hc`;
/// never blocks the update: a failure or `HC_RESTART_LIMIT` is noted and the reopen goes on. What it did, for the log.
#[cfg(unix)]
fn restart_hc(app: &Path, ps: &str) -> String {
    if !runs_app_hc(ps, app) {
        return "hc: none runs from the app, nothing to restart".into();
    }
    let hc = app.join("Contents/MacOS/hc");
    if !executable(&hc) {
        return format!("hc: {} is not there, not restarted", hc.display());
    }
    let child = std::process::Command::new(&hc)
        .args(["server", "restart"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => return format!("hc: server restart failed to start: {e}"),
    };
    let mut status = None;
    wait_until(HC_RESTART_LIMIT, || {
        status = child.try_wait().ok().flatten();
        status.is_some()
    });
    match status {
        Some(s) if s.success() => "hc: server restarted on the new build".into(),
        Some(s) => format!("hc: server restart ended with {s}"),
        None => {
            let _ = child.kill();
            let _ = child.wait();
            format!("hc: server restart took over {} s: left as it is", HC_RESTART_LIMIT.as_secs())
        }
    }
}

/// Puts `staged` where `app` is and the old app at `previous`, in one step where the volume can (macOS APFS:
/// `renamex_np` RENAME_SWAP); else two renames, the first undone if the second fails. Either way there is always a
/// whole app at `app`.
#[cfg_attr(not(unix), allow(dead_code))] // the helper's (unix); tested everywhere
pub fn swap(app: &Path, staged: &Path, previous: &Path) -> std::io::Result<()> {
    let _ = remove_any(previous);
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::ffi::OsStrExt;
        let c = |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(std::io::Error::other);
        let (a, s) = (c(app)?, c(staged)?);
        // SAFETY: two NUL-terminated paths that outlive the call.
        if unsafe { libc::renamex_np(s.as_ptr(), a.as_ptr(), libc::RENAME_SWAP) } == 0 {
            // `staged` now holds the old app
            return std::fs::rename(staged, previous);
        }
    }
    std::fs::rename(app, previous)?;
    if let Err(e) = std::fs::rename(staged, app) {
        let _ = std::fs::rename(previous, app);
        return Err(e);
    }
    Ok(())
}

/// After the swap, how the app comes back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reopen {
    /// Not at all (applied on quit).
    No,
    /// With its window (the restart from the window).
    Window,
    /// In the menu bar only (the restart from the menu bar panel while the window was hidden).
    MenuBar,
}

impl Reopen {
    fn arg(self) -> &'static str {
        match self {
            Reopen::No => "no",
            Reopen::Window => "window",
            Reopen::MenuBar => "menu-bar",
        }
    }

    #[cfg_attr(not(unix), allow(dead_code))] // the helper's (unix)
    fn parse(s: &str) -> Option<Reopen> {
        Some(match s {
            "no" => Reopen::No,
            "window" => Reopen::Window,
            "menu-bar" => Reopen::MenuBar,
            _ => return None,
        })
    }

    /// The new app's arguments: `--updated` (it fades in), and `--menu-bar` when it comes back hidden.
    pub fn args(self) -> Vec<&'static str> {
        match self {
            Reopen::MenuBar => vec!["--updated", "--menu-bar"],
            _ => vec!["--updated"],
        }
    }
}

/// The helper's arguments: `--apply-update <pid> <app> <staged> <previous> <reopen>`.
pub fn helper_args(pid: u32, plan: &Plan, app: &Path, reopen: Reopen) -> Vec<std::ffi::OsString> {
    vec![
        "--apply-update".into(),
        pid.to_string().into(),
        app.into(),
        plan.staged().into(),
        plan.previous().into(),
        reopen.arg().into(),
    ]
}

/// Applies the staged version once this app has ended: macOS starts the helper (this executable, detached), Linux
/// renames the AppImage now (the running one keeps its file) and reopens it after we end, Windows runs the .msi after
/// we end. The caller then quits the normal way.
pub fn apply(plan: &Plan, reopen: Reopen, log: &Path) -> std::io::Result<()> {
    let pid = std::process::id();
    match &plan.target {
        Target::MacApp(app) => {
            let exe = std::env::current_exe()?;
            let mut cmd = std::process::Command::new(exe);
            cmd.args(helper_args(pid, plan, app, reopen)).env("DECO_UPDATE_LOG", log);
            detach(&mut cmd);
            cmd.spawn().map(|_| ())
        }
        Target::AppImage(file) => {
            std::fs::rename(plan.staged(), file)?;
            let _ = std::fs::remove_file(plan.dir.join(STAGED_JSON));
            if reopen == Reopen::No {
                return Ok(());
            }
            let mut cmd = std::process::Command::new("/bin/sh");
            cmd.args(["-c", WAIT_THEN_RUN, "sh", &pid.to_string()]).arg(file).args(reopen.args());
            detach(&mut cmd);
            cmd.spawn().map(|_| ())
        }
        Target::Msi(exe) => {
            if reopen == Reopen::No {
                return Ok(()); // the .msi asks for an administrator: only when the person clicks, never on quit
            }
            let mut cmd = std::process::Command::new("powershell");
            cmd.args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &msi_script(pid, &plan.staged(), exe)]);
            detach(&mut cmd);
            cmd.spawn().map(|_| ())
        }
    }
}

/// `sh -c WAIT_THEN_RUN sh <pid> <program> <args…>`: waits up to 30 s for <pid> to end, then runs the program.
#[cfg_attr(not(unix), allow(dead_code))]
const WAIT_THEN_RUN: &str = r#"p=$1; shift; i=0; while kill -0 "$p" 2>/dev/null && [ $i -lt 150 ]; do sleep 0.2; i=$((i+1)); done; exec "$@""#;

/// Windows: wait for the app, install the .msi without questions (its own progress window), restart the app's `hc`
/// when it still runs (as `restart_hc` on macOS: the installed hc.exe is another file now; at most 20 s), open the
/// app again.
pub fn msi_script(pid: u32, msi: &Path, exe: &Path) -> String {
    let q = |p: &Path| p.display().to_string().replace('\'', "''");
    // beside the exe (by hand: a Windows path read on any system, for the test)
    let exe_s = exe.display().to_string();
    let hc = PathBuf::from(format!("{}hc.exe", exe_s.rfind(['\\', '/']).map_or("", |i| &exe_s[..=i])));
    format!(
        "Wait-Process -Id {pid} -Timeout 30 -ErrorAction SilentlyContinue; $p = Start-Process msiexec -ArgumentList '/i','\"{}\"','/passive','/norestart' -Wait -PassThru; if ($p.ExitCode -in 0,3010) {{ Remove-Item -LiteralPath '{}' -ErrorAction SilentlyContinue; $hc = '{}'; if (Get-Process -Name hc -ErrorAction SilentlyContinue | Where-Object {{ $_.Path -eq $hc }}) {{ $r = Start-Process -FilePath $hc -ArgumentList 'server','restart' -WindowStyle Hidden -PassThru -ErrorAction SilentlyContinue; if ($r -and -not $r.WaitForExit(20000)) {{ $r.Kill() }} }} }}; Start-Process -FilePath '{}' -ArgumentList '--updated'",
        q(msi),
        q(msi),
        q(hc.as_path()),
        q(exe)
    )
}

/// A child that outlives this app: its own session (unix), no console (Windows).
fn detach(cmd: &mut std::process::Command) {
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: setsid is async-signal-safe and touches no memory of this process.
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW only: with DETACHED_PROCESS (no console at all) Windows PowerShell 5.1 exits before running a
        // line, so "Reiniciar agora" closed the app and nothing installed or reopened it. The child outlives the app
        // either way: Windows ends a child with its parent only through a kill-on-close job.
        cmd.creation_flags(0x0800_0000);
    }
}

#[cfg(unix)]
fn alive(pid: u32) -> bool {
    // SAFETY: signal 0 only checks that the process exists.
    libc::pid_t::try_from(pid).is_ok_and(|p| unsafe { libc::kill(p, 0) } == 0)
}

#[cfg(unix)]
fn signal(pid: u32, sig: libc::c_int) {
    if let Ok(p) = libc::pid_t::try_from(pid) {
        // SAFETY: a signal to a pid read from ps a moment ago.
        unsafe { libc::kill(p, sig) };
    }
}

/// Waits until `done` or `limit`, every 100 ms. True when done.
#[cfg(unix)]
fn wait_until(limit: std::time::Duration, mut done: impl FnMut() -> bool) -> bool {
    let end = std::time::Instant::now() + limit;
    loop {
        if done() {
            return true;
        }
        if std::time::Instant::now() >= end {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// `deco-chat-desktop --apply-update <pid> <app> <staged> <previous> <reopen>` (macOS): the helper `apply` starts. Exit
/// code 0 when the new app is in place.
#[cfg(unix)]
pub fn run_helper(args: &[String]) -> i32 {
    let log_to = std::env::var_os("DECO_UPDATE_LOG").map(PathBuf::from);
    let note = |line: &str| {
        use std::io::Write;
        eprintln!("update: {line}");
        if let Some(f) = &log_to
            && let Ok(mut o) = std::fs::OpenOptions::new().append(true).create(true).open(f)
        {
            let _ = writeln!(o, "== {} {line}", chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ"));
        }
    };
    let [pid, app, staged, previous, reopen] = args else {
        note("apply: bad arguments");
        return 2;
    };
    let (Ok(pid), Some(reopen)) = (pid.parse::<u32>(), Reopen::parse(reopen)) else {
        note("apply: bad arguments");
        return 2;
    };
    let (app, staged, previous) = (PathBuf::from(app), PathBuf::from(staged), PathBuf::from(previous));
    let me = std::process::id();
    // 1. the app ends the normal way (it saves its state; its core ends with it)
    if !wait_until(std::time::Duration::from_secs(30), || !alive(pid)) {
        note("apply: the app still runs after 30 s: stopped");
        signal(pid, libc::SIGTERM);
        wait_until(std::time::Duration::from_secs(5), || !alive(pid));
    }
    // 2. its core and the runner (deco-chat watch …) go too, so the new app's is the only one; hc stays (the Claudes'
    // terminals), and is restarted on the new build after the swap (step 3)
    if !wait_until(std::time::Duration::from_secs(10), || leftovers(&ps(), &app, me, false).is_empty()) {
        for p in leftovers(&ps(), &app, me, false) {
            signal(p, libc::SIGTERM);
        }
        if !wait_until(std::time::Duration::from_secs(3), || leftovers(&ps(), &app, me, false).is_empty()) {
            for p in leftovers(&ps(), &app, me, false) {
                signal(p, libc::SIGKILL);
            }
        }
    }
    // 3. the swap (the staged app was checked when staged; it must still be whole)
    let ok = plist_version_of(&staged).is_some() && {
        match swap(&app, &staged, &previous) {
            Ok(()) => true,
            Err(e) => {
                note(&format!("apply: swap failed: {e}"));
                false
            }
        }
    };
    if ok {
        let _ = std::fs::remove_file(staged.parent().unwrap_or(Path::new("/")).join(STAGED_JSON));
        note(&format!("apply: {} is the new version", app.display()));
        note(&format!("apply: {}", restart_hc(&app, &ps())));
    } else {
        note("apply: the staged app is not whole: the app stays as it was");
    }
    // 4. back (the new app, or the old one when the swap didn't happen)
    if reopen != Reopen::No {
        let opener = std::env::var_os("DECO_UPDATE_OPEN").unwrap_or_else(|| "/usr/bin/open".into());
        let status = std::process::Command::new(opener).arg(&app).arg("--args").args(reopen.args()).status();
        if !status.is_ok_and(|s| s.success()) {
            note(&format!("apply: open {} failed", app.display()));
        }
    }
    if ok { 0 } else { 1 }
}

#[cfg(not(unix))]
pub fn run_helper(_args: &[String]) -> i32 {
    2
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::io::Write;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("updater-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn reads_the_release() {
        let r = release_of(r#"{"version":"1.11.31","tag":"v1.11.31","assets":{"macos-aarch64.app.tar.gz":"https://github.com/decocms/chat-desktop/releases/download/v1.11.31/deco.chat-macos-aarch64.app.tar.gz","x":3},"cli":"1.10.98"}"#).unwrap();
        assert_eq!(r.version, "1.11.31");
        assert_eq!(r.assets.len(), 1, "a non-string link is dropped");
        assert!(r.assets["macos-aarch64.app.tar.gz"].ends_with("deco.chat-macos-aarch64.app.tar.gz"));
        assert_eq!(release_of(r#"{"version":"1.11.31"}"#).unwrap().assets.len(), 0);
        assert_eq!(release_of(r#"{"version":"1.11.31; rm -rf /"}"#), None);
        assert_eq!(release_of("<html>"), None);
    }

    #[test]
    fn files_per_system() {
        assert_eq!(asset_key("macos", "aarch64", false), Some("macos-aarch64.app.tar.gz"));
        assert_eq!(asset_key("macos", "x86_64", false), Some("macos-x86_64.app.tar.gz"));
        assert_eq!(asset_key("linux", "x86_64", true), Some("linux-x86_64.AppImage"));
        assert_eq!(asset_key("linux", "x86_64", false), None, "a .deb or a dev build: the old way");
        assert_eq!(asset_key("windows", "x86_64", false), Some("windows-x86_64.msi"));
        assert_eq!(asset_key("linux", "aarch64", true), None);
        assert!(trusted_asset("https://github.com/decocms/chat-desktop/releases/download/v1/deco.chat-x", "https://chat.decocms.com"));
        assert!(!trusted_asset("http://github.com/x", "https://chat.decocms.com"), "never plain http");
        assert!(!trusted_asset("https://evil.test/x", "https://chat.decocms.com"));
        assert!(!trusted_asset("http://127.0.0.1:9/x", "https://chat.decocms.com"), "loopback only for a loopback origin");
        assert!(trusted_asset("http://127.0.0.1:9/x", "http://127.0.0.1:8798"));
    }

    #[test]
    fn checksums() {
        let url = "https://github.com/decocms/chat-desktop/releases/download/v1.11.30/deco.chat-macos-aarch64.app.tar.gz";
        assert_eq!(sums_url(url).as_deref(), Some("https://github.com/decocms/chat-desktop/releases/download/v1.11.30/SHA256SUMS.txt"));
        assert_eq!(sums_url("https://github.com/"), None);
        let a = "9bfe58c5256ad000f6c27fcd1eefb265ac0dd824d42bc9f0a6762796dc8b9157";
        let sums = format!("{}  deco.chat-linux-x86_64.AppImage\n{}  deco.chat-macos-aarch64.app.tar.gz\n", "0".repeat(64), a.to_uppercase());
        assert_eq!(sum_for(&sums, "deco.chat-macos-aarch64.app.tar.gz").as_deref(), Some(a));
        assert_eq!(sum_for(&format!("{a} *deco.chat-x.msi"), "deco.chat-x.msi").as_deref(), Some(a), "binary mode");
        assert_eq!(sum_for(&sums, "deco.chat-macos-aarch64.dmg"), None);
        assert_eq!(sum_for("abc  deco.chat-x", "deco.chat-x"), None, "not a sha256");
    }

    #[test]
    fn processes_of_the_app() {
        let app = Path::new("/Applications/deco.chat.app");
        let ps = "  926 /Applications/deco.chat.app/Contents/MacOS/deco-chat-desktop\n  940 /Applications/deco.chat.app/Contents/MacOS/deco-chat watch --app\n  947 /Applications/deco.chat.app/Contents/MacOS/hc --hc-launchd /tmp/x/ready\n  989 /Applications/deco.chat.app/Contents/MacOS/hc hold --socket /x.sock\n  990 claude --resume x\n 1200 /Applications/deco.chat.app/Contents/MacOS/deco-chat-desktop --apply-update 926 /Applications/deco.chat.app a b window\n 1300 /Users/ana/Applications/deco.chat.app/Contents/MacOS/deco-chat hub\n";
        assert_eq!(leftovers(ps, app, 1200, false), vec![926, 940], "not hc (the Claudes), not the helper itself, not another copy");
        assert_eq!(leftovers(ps, app, 1200, true), vec![926, 940, 947, 989]);
        assert!(leftovers("", app, 1, true).is_empty());
    }

    /// The old core keeps running after the swap: it is restarted only when it runs from the app's own hc.
    #[test]
    fn restarts_only_the_apps_hc() {
        let app = Path::new("/Applications/deco.chat.app");
        let core = "  947 /Applications/deco.chat.app/Contents/MacOS/hc --hc-launchd /tmp/x/ready\n";
        let hold = "  989 /Applications/deco.chat.app/Contents/MacOS/hc hold --socket /x.sock\n";
        let others = "  926 /Applications/deco.chat.app/Contents/MacOS/deco-chat-desktop\n  300 /opt/homebrew/bin/hc --hc-launchd /tmp/y\n  301 /Users/ana/Applications/deco.chat.app/Contents/MacOS/hc hold\n  302 /Applications/deco.chat.app/Contents/MacOS/hcx\n";
        assert!(runs_app_hc(core, app));
        assert!(runs_app_hc(&format!("{others}{hold}"), app), "its holders too");
        assert!(!runs_app_hc(others, app), "an hc from PATH or another copy is not the app's");
        assert!(!runs_app_hc("", app));
    }

    /// No hc of the app runs: the helper starts nothing and says so (never blocks the update).
    #[cfg(unix)]
    #[test]
    fn no_hc_no_restart() {
        let d = temp("nohc");
        let app = d.join("deco.chat.app");
        fake_app(&app, "1.0.1");
        assert_eq!(restart_hc(&app, ""), "hc: none runs from the app, nothing to restart");
        let ps = format!("  9 {}/Contents/MacOS/hc --hc-launchd /tmp/r\n", app.display());
        assert!(restart_hc(&app, &ps).contains("is not there"), "the new app has no hc: nothing to run");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The new app's hc gets `server restart`; one that fails is only noted and the update goes on. (macOS: the helper's
    /// system; a script written and run at once can fail with ETXTBSY on Linux while other tests fork.)
    #[cfg(target_os = "macos")]
    #[test]
    fn restarts_the_apps_hc() {
        use std::os::unix::fs::PermissionsExt;
        let d = temp("hc");
        let app = d.join("deco.chat.app");
        fake_app(&app, "1.0.1");
        let hc = app.join("Contents/MacOS/hc");
        let said = d.join("said");
        std::fs::write(&hc, format!("#!/bin/sh\necho \"$@\" > '{}'\n", said.display())).unwrap();
        std::fs::set_permissions(&hc, std::fs::Permissions::from_mode(0o755)).unwrap();
        let ps = format!("  9 {} --hc-launchd /tmp/r\n", hc.display());
        assert_eq!(restart_hc(&app, &ps), "hc: server restarted on the new build");
        assert_eq!(std::fs::read_to_string(&said).unwrap().trim(), "server restart");
        std::fs::write(&hc, "#!/bin/sh\nexit 3\n").unwrap();
        assert!(restart_hc(&app, &ps).starts_with("hc: server restart ended with"), "a failure is only noted");
        let _ = std::fs::remove_dir_all(&d);
    }

    fn fake_app(at: &Path, version: &str) {
        let macos = at.join("Contents/MacOS");
        std::fs::create_dir_all(&macos).unwrap();
        std::fs::write(at.join("Contents/Info.plist"), format!("<dict>\n<key>CFBundleShortVersionString</key>\n<string>{version}</string>\n</dict>\n")).unwrap();
        for exe in ["deco-chat-desktop", "deco-chat"] {
            std::fs::write(macos.join(exe), "#!/bin/sh\n").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(macos.join(exe), std::fs::Permissions::from_mode(0o755)).unwrap();
            }
        }
    }

    /// The swap: the new app where the old was, the old one aside; the running app's path is never empty.
    #[test]
    fn swaps_the_bundles() {
        let d = temp("swap");
        let (app, staged, prev) = (d.join("deco.chat.app"), d.join(".u/deco.chat.app"), d.join(".u/previous.app"));
        fake_app(&app, "1.0.0");
        fake_app(&staged, "1.0.1");
        fake_app(&prev, "0.9.0"); // a leftover from an older update goes first
        swap(&app, &staged, &prev).unwrap();
        assert_eq!(plist_version_of(&app).as_deref(), Some("1.0.1"));
        assert_eq!(plist_version_of(&prev).as_deref(), Some("1.0.0"));
        assert!(!staged.exists());
        // nothing staged: an error, and the app stays
        assert!(swap(&app, &d.join(".u/none.app"), &prev).is_err());
        assert_eq!(plist_version_of(&app).as_deref(), Some("1.0.1"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn checks_the_new_app() {
        let d = temp("verify");
        let app = d.join("deco.chat.app");
        fake_app(&app, "1.0.1");
        assert_eq!(verify_app(&app, "1.0.2").unwrap_err(), "the new app is 1.0.1, not 1.0.2");
        std::fs::remove_file(app.join("Contents/MacOS/deco-chat")).unwrap();
        assert_eq!(verify_app(&app, "1.0.1").unwrap_err(), "the new app has no deco-chat");
        #[cfg(target_os = "macos")]
        {
            fake_app(&app, "1.0.1");
            assert!(verify_app(&app, "1.0.1").unwrap_err().contains("signature"), "an unsigned bundle fails");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A loopback release: `/r/<file>` and `/r/SHA256SUMS.txt`, `n` requests.
    #[cfg(unix)]
    fn serve(files: Vec<(String, Vec<u8>)>, n: usize) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            for s in l.incoming().take(n).flatten() {
                let mut s = s;
                let mut buf = [0u8; 4096];
                let got = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..got]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("").to_string();
                match files.iter().find(|(p, _)| *p == path) {
                    Some((_, body)) => {
                        let _ = write!(s, "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
                        let _ = s.write_all(body);
                    }
                    None => {
                        let _ = write!(s, "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
                    }
                }
            }
        });
        format!("http://{addr}")
    }

    #[cfg(unix)]
    fn sha(b: &[u8]) -> String {
        use sha2::Digest;
        sha2::Sha256::digest(b).iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Linux's way (a single file) end to end against a loopback release: progress, the sum checked, staged, then
    /// applied over the "AppImage" with no reopen.
    #[cfg(unix)]
    #[test]
    fn stages_and_applies_a_file() {
        let d = temp("file");
        let image = d.join("deco.chat.AppImage");
        std::fs::write(&image, b"old").unwrap();
        let plan = Plan::for_target(Target::AppImage(image.clone()), "linux-x86_64.AppImage").unwrap();
        let body: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        let sums = format!("{}  deco.chat-linux-x86_64.AppImage\n", sha(&body));
        let origin = serve(vec![("/r/SHA256SUMS.txt".into(), sums.into_bytes()), ("/r/deco.chat-linux-x86_64.AppImage".into(), body.clone())], 2);
        let mut steps = vec![];
        stage(&plan, "1.0.1", &format!("{origin}/r/deco.chat-linux-x86_64.AppImage"), &mut |s| steps.push(s)).unwrap();
        assert_eq!(steps.first(), Some(&Step::Bytes { got: 0, total: body.len() as u64 }));
        assert!(steps.contains(&Step::Bytes { got: body.len() as u64, total: body.len() as u64 }), "{steps:?}");
        assert_eq!(&steps[steps.len() - 2..], [Step::Verifying, Step::Ready("1.0.1".into())]);
        assert_eq!(plan.staged_version().as_deref(), Some("1.0.1"));
        assert_eq!(std::fs::read(&image).unwrap(), b"old", "the running file is untouched while staging");
        apply(&plan, Reopen::No, &d.join("log")).unwrap();
        assert_eq!(std::fs::read(&image).unwrap(), body);
        assert_eq!(plan.staged_version(), None, "applied: nothing staged any more");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A damaged download (its sum is not the release's) leaves nothing staged, and the running app alone.
    #[cfg(unix)]
    #[test]
    fn a_bad_sum_stages_nothing() {
        let d = temp("badsum");
        let image = d.join("deco.chat.AppImage");
        std::fs::write(&image, b"old").unwrap();
        let plan = Plan::for_target(Target::AppImage(image.clone()), "linux-x86_64.AppImage").unwrap();
        let sums = format!("{}  deco.chat-linux-x86_64.AppImage\n", "a".repeat(64));
        let origin = serve(vec![("/r/SHA256SUMS.txt".into(), sums.into_bytes()), ("/r/deco.chat-linux-x86_64.AppImage".into(), b"tampered".to_vec())], 2);
        let err = stage(&plan, "1.0.1", &format!("{origin}/r/deco.chat-linux-x86_64.AppImage"), &mut |_| {}).unwrap_err();
        assert!(err.contains("checksum mismatch"), "{err}");
        assert_eq!(plan.staged_version(), None);
        assert!(!plan.staged().exists() && !plan.dir.join("download.part").exists(), "no half-staged file");
        assert_eq!(std::fs::read(&image).unwrap(), b"old");
        // no checksum file: a failure too (never an unchecked file)
        let origin = serve(vec![], 1);
        assert!(stage(&plan, "1.0.1", &format!("{origin}/r/deco.chat-linux-x86_64.AppImage"), &mut |_| {}).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// macOS end to end on a temp "installed" app: a real tarball of a signed (ad hoc) bundle from a loopback release,
    /// staged beside the app, then the helper waits for the "app" (a sleep) to end, swaps, and "opens" it (a fake open).
    #[cfg(target_os = "macos")]
    #[test]
    fn stages_and_swaps_an_app() {
        use std::os::unix::fs::PermissionsExt;
        let d = temp("mac");
        let app = d.join("Applications/deco.chat.app");
        fake_app(&app, "1.0.0");
        // the new app: Mach-O executables (copies of /usr/bin/true), signed ad hoc, as the release's
        let build = d.join("build/deco.chat.app");
        fake_app(&build, "1.0.1");
        for exe in ["deco-chat-desktop", "deco-chat"] {
            std::fs::copy("/usr/bin/true", build.join("Contents/MacOS").join(exe)).unwrap();
        }
        let signed = std::process::Command::new("/usr/bin/codesign").args(["--force", "--deep", "-s", "-"]).arg(&build).output().unwrap();
        assert!(signed.status.success(), "{}", String::from_utf8_lossy(&signed.stderr));
        let tgz = d.join("app.tar.gz");
        // as release.yml packs it: xz under the .tar.gz name, which the updater's `tar -xzf` reads (bsdtar detects xz)
        assert!(std::process::Command::new("tar").args(["--options", "xz:compression-level=9", "-cJf"]).arg(&tgz).arg("-C").arg(d.join("build")).arg("deco.chat.app").status().unwrap().success());
        let body = std::fs::read(&tgz).unwrap();
        let sums = format!("{}  deco.chat-macos-aarch64.app.tar.gz\n", sha(&body));
        let origin = serve(vec![("/r/SHA256SUMS.txt".into(), sums.into_bytes()), ("/r/deco.chat-macos-aarch64.app.tar.gz".into(), body)], 2);
        let plan = Plan::for_target(Target::MacApp(app.clone()), "macos-aarch64.app.tar.gz").unwrap();
        assert_eq!(plan.dir, d.join("Applications").join(STAGE_DIR));
        let mut last = None;
        stage(&plan, "1.0.1", &format!("{origin}/r/deco.chat-macos-aarch64.app.tar.gz"), &mut |s| last = Some(s)).unwrap();
        assert_eq!(last, Some(Step::Ready("1.0.1".into())));
        assert_eq!(plan.staged_version().as_deref(), Some("1.0.1"));
        assert_eq!(plist_version_of(&app).as_deref(), Some("1.0.0"), "the running app is untouched while staging");
        // the helper: the "app" ends after a moment, then the swap and the reopen
        let opened = d.join("opened");
        let open = d.join("open");
        std::fs::write(&open, format!("#!/bin/sh\necho \"$@\" > '{}'\n", opened.display())).unwrap();
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut running = std::process::Command::new("sleep").arg("1").spawn().unwrap();
        let pid = running.id();
        let reaper = std::thread::spawn(move || running.wait());
        // SAFETY (env): this test's own variables, read by run_helper on this thread only
        unsafe { std::env::set_var("DECO_UPDATE_OPEN", &open) };
        let args: Vec<String> = helper_args(pid, &plan, &app, Reopen::Window)[1..].iter().map(|a| a.to_string_lossy().into_owned()).collect();
        let t = std::time::Instant::now();
        assert_eq!(run_helper(&args), 0);
        assert!(t.elapsed() >= std::time::Duration::from_millis(700), "it waited for the app to end");
        reaper.join().unwrap().unwrap();
        assert_eq!(plist_version_of(&app).as_deref(), Some("1.0.1"));
        assert_eq!(plist_version_of(&plan.previous()).as_deref(), Some("1.0.0"));
        assert_eq!(plan.staged_version(), None);
        assert_eq!(std::fs::read_to_string(&opened).unwrap().trim(), format!("{} --args --updated", app.display()));
        plan.clear_previous();
        assert!(!plan.previous().exists(), "nothing runs from it: removed");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn reopen_arguments() {
        assert_eq!(Reopen::Window.args(), ["--updated"]);
        assert_eq!(Reopen::MenuBar.args(), ["--updated", "--menu-bar"]);
        for r in [Reopen::No, Reopen::Window, Reopen::MenuBar] {
            assert_eq!(Reopen::parse(r.arg()), Some(r));
        }
        let s = msi_script(42, Path::new(r"C:\Users\ana\AppData\Local\deco-chat-desktop\update\deco.chat.msi"), Path::new(r"C:\Program Files\deco.chat\deco-chat-desktop.exe"));
        assert!(s.starts_with("Wait-Process -Id 42"), "{s}");
        assert!(s.contains("'/passive','/norestart'") && s.ends_with("-ArgumentList '--updated'"), "{s}");
        assert!(s.contains("ExitCode -in 0,3010"), "3010 (installed, reboot pending) is a success: {s}");
        let hc = s.find(r"$hc = 'C:\Program Files\deco.chat\hc.exe'").expect(&s);
        assert!(s.contains("-ArgumentList 'server','restart'") && hc < s.find("Start-Process -FilePath 'C:").unwrap(), "hc restarts before the app opens: {s}");
    }

    /// The restart's PowerShell, spawned as `apply` spawns it, really runs its script (DETACHED_PROCESS killed it).
    #[cfg(windows)]
    #[test]
    fn detached_powershell_runs() {
        let d = temp("detach");
        let said = d.join("ran.txt");
        let mut cmd = std::process::Command::new("powershell");
        let script = format!("Set-Content -LiteralPath '{}' -Value ok", said.display());
        cmd.args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &script]);
        detach(&mut cmd);
        cmd.spawn().unwrap().wait().unwrap();
        assert_eq!(std::fs::read_to_string(&said).unwrap_or_default().trim(), "ok");
    }
}
