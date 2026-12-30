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
/// Inside it, where a new version downloads and is checked before it replaces the staged one (a version already staged
/// stays whole and appliable until then).
const INCOMING: &str = "incoming";
/// What the folder keeps between launches: the version staged (so a restart later still finds it).
const STAGED_JSON: &str = "staged.json";

/// The newest release as `/api/tray/latest` gives it (`{version, tag, assets: {<key>: <url>}, notes?}`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Release {
    pub version: String,
    pub assets: HashMap<String, String>,
    /// What is new, release by release, newest first (the feed's `notes`: the newest releases' `release-notes/<version>.json`
    /// of this repo, carried by each release's release.json). Empty from an older server: the card looks as before.
    pub notes: Vec<Note>,
}

/// One release's bullets for the update card: 1-3 short lines that say why to update, in Portuguese and English, and,
/// when the release has them, one sentence per line (`pt_desc`/`en_desc`, by position; "" for a line without one) for
/// "O que há de novo" (Pam, decocms/chat thread 1497d9bb).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Note {
    pub version: String,
    pub pt: Vec<String>,
    pub en: Vec<String>,
    pub pt_desc: Vec<String>,
    pub en_desc: Vec<String>,
}

/// One thing that is new: its line and its sentence ("" when the notes have none).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub title: String,
    pub desc: String,
}

/// The most items "O que há de novo" lists, all the versions skipped included (its list scrolls).
pub const NOTES_MAX: usize = 12;
/// Lines per release (release-notes/<version>.json has 1-3).
const LINES_MAX: usize = 3;

/// The items of an update from `app` to `to`: those of every release above `app` up to `to`, newest first, in English
/// when `en` (a release without English gives its Portuguese), repeated lines once, at most `NOTES_MAX`.
pub fn notes_between(notes: &[Note], app: &str, to: &str, en: bool) -> Vec<Item> {
    let mut picked: Vec<&Note> = notes
        .iter()
        .filter(|n| crate::app_update::newer(&n.version, app) && !crate::app_update::newer(&n.version, to))
        .collect();
    let key = |v: &str| v.split('.').map(|x| x.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>();
    picked.sort_by_key(|n| std::cmp::Reverse(key(&n.version)));
    let mut out: Vec<Item> = Vec::new();
    for n in picked {
        let (lines, descs) = if en && !n.en.is_empty() { (&n.en, &n.en_desc) } else { (&n.pt, &n.pt_desc) };
        for (i, l) in lines.iter().enumerate() {
            if out.len() < NOTES_MAX && !out.iter().any(|o| &o.title == l) {
                out.push(Item { title: l.clone(), desc: descs.get(i).cloned().unwrap_or_default() });
            }
        }
    }
    out
}

/// The feed's `notes` (`[{version, pt: [..], en: [..], pt_desc?: [..], en_desc?: [..]}]`), what can be read of it: a bad
/// entry is skipped, never the release. A line left out takes its sentence with it, so the two never shift.
pub fn notes_of(v: &serde_json::Value) -> Vec<Note> {
    let clean = |l: Option<&str>| l.map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
    let lines = |v: &serde_json::Value, d: &serde_json::Value| -> (Vec<String>, Vec<String>) {
        let ds = d.as_array().cloned().unwrap_or_default();
        let pairs: Vec<(String, String)> = v
            .as_array()
            .map(|a| {
                a.iter()
                    .enumerate()
                    .map(|(i, l)| (clean(l.as_str()), clean(ds.get(i).and_then(|d| d.as_str()))))
                    .filter(|(l, _)| !l.is_empty() && l.chars().count() <= 120)
                    .take(LINES_MAX)
                    .map(|(l, d)| (l, if d.chars().count() <= 200 { d } else { String::new() }))
                    .collect()
            })
            .unwrap_or_default();
        let descs = if pairs.iter().any(|(_, d)| !d.is_empty()) { pairs.iter().map(|(_, d)| d.clone()).collect() } else { Vec::new() };
        (pairs.into_iter().map(|(l, _)| l).collect(), descs)
    };
    v.as_array()
        .map(|a| {
            a.iter()
                .take(50)
                .filter_map(|n| {
                    let version = n["version"].as_str()?.trim();
                    let (pt, pt_desc) = lines(&n["pt"], &n["pt_desc"]);
                    let (en, en_desc) = lines(&n["en"], &n["en_desc"]);
                    let note = Note { version: version.to_string(), pt, en, pt_desc, en_desc };
                    (is_version(version) && !note.pt.is_empty()).then_some(note)
                })
                .collect()
        })
        .unwrap_or_default()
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
    Some(Release { version: version.to_string(), assets, notes: notes_of(&v["notes"]) })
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

    /// Where a download and its unpacking go until they are checked.
    pub fn incoming(&self) -> PathBuf {
        self.dir.join(INCOMING)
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
        let _ = remove_any(&self.incoming());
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

/// Gets `version` from `url` into the plan's folder, telling `on` how it goes. Never touches the running app. It
/// downloads and checks in `incoming/`; only a whole, checked version replaces the one staged before (`promote`), so a
/// failure leaves that one staged and appliable, and clears only `incoming/`.
pub fn stage(plan: &Plan, version: &str, url: &str, on: &mut dyn FnMut(Step)) -> Result<(), String> {
    let done = stage_inner(plan, version, url, on);
    if done.is_err() {
        let _ = remove_any(&plan.incoming());
    }
    done
}

fn stage_inner(plan: &Plan, version: &str, url: &str, on: &mut dyn FnMut(Step)) -> Result<(), String> {
    let incoming = plan.incoming();
    let _ = remove_any(&incoming);
    std::fs::create_dir_all(&incoming).map_err(|e| format!("{}: {e}", incoming.display()))?;
    let want = expected_sum(url)?;
    let part = incoming.join("download.part");
    let got = download(url, &part, on)?;
    on(Step::Verifying);
    if got != want {
        return Err(format!("checksum mismatch: {got}, release says {want}"));
    }
    let checked = match plan.target {
        Target::MacApp(_) => {
            let unpack = incoming.join("unpack");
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
            app
        }
        Target::AppImage(_) | Target::Msi(_) => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
            }
            part
        }
    };
    promote(plan, &checked, version, &want)?;
    let _ = remove_any(&incoming);
    on(Step::Ready(version.to_string()));
    Ok(())
}

/// A checked new version (`checked`, in `incoming/`) takes the staged one's place: staged.json is taken away first (so
/// no moment names one version over the other's file), then one rename (a file: over the old one; a bundle: macOS
/// RENAME_SWAP, else two renames with the first undone, as `swap`), then staged.json names the new version. On an
/// error before the rename the old version is still staged as it was.
pub fn promote(plan: &Plan, checked: &Path, version: &str, sha256: &str) -> Result<(), String> {
    let staged = plan.staged();
    let json = plan.dir.join(STAGED_JSON);
    let old_note = std::fs::read(&json).ok();
    let _ = std::fs::remove_file(&json);
    let moved = if checked.is_dir() && staged.exists() {
        swap(&staged, checked, &plan.incoming().join("replaced"))
    } else {
        std::fs::rename(checked, &staged)
    };
    if let Err(e) = moved {
        if let Some(n) = old_note {
            let _ = std::fs::write(&json, n); // the old version is where it was: staged again
        }
        return Err(format!("{}: {e}", staged.display()));
    }
    let note = serde_json::json!({ "version": version, "sha256": sha256 }).to_string();
    let tmp = plan.dir.join(format!("{STAGED_JSON}.tmp"));
    std::fs::write(&tmp, note).and_then(|_| std::fs::rename(&tmp, &json)).map_err(|e| e.to_string())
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
    use std::io::Write;

    #[test]
    fn notes_keep_each_sentence_with_its_line() {
        let v = serde_json::json!([
            {"version": "1.2.3", "pt": ["", "Dois", "Três"], "pt_desc": ["zero", "frase dois", 3], "en": ["Two"]},
            {"version": "1.2.2", "pt": ["Um"], "en": ["One"], "en_desc": ["about one"]},
        ]);
        let n = notes_of(&v);
        assert_eq!(n[0].pt, vec!["Dois", "Três"]);
        assert_eq!(n[0].pt_desc, vec!["frase dois", ""]);
        assert!(n[0].en_desc.is_empty());
        assert!(n[1].pt_desc.is_empty());
        let pt = notes_between(&n, "1.2.1", "1.2.3", false);
        assert_eq!(pt.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(), vec!["Dois", "Três", "Um"]);
        assert_eq!(pt[0].desc, "frase dois");
        let en = notes_between(&n, "1.2.1", "1.2.3", true);
        assert_eq!(en, vec![Item { title: "Two".into(), desc: "".into() }, Item { title: "One".into(), desc: "about one".into() }]);
    }

    /// A loopback server for one release: `SHA256SUMS.txt` with `body`'s sum, then the file, cut after `send` bytes
    /// of it (its Content-Length still says all of it).
    fn server(body: &'static [u8], send: usize) -> String {
        use sha2::Digest;
        let sum: String = sha2::Sha256::digest(body).iter().map(|b| format!("{b:02x}")).collect();
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut c in l.incoming().flatten().take(2) {
                let mut req = [0u8; 2048];
                let n = c.read(&mut req).unwrap_or(0);
                let sums = String::from_utf8_lossy(&req[..n]).contains("SHA256SUMS.txt");
                let (len, out): (usize, Vec<u8>) = if sums {
                    let t = format!("{sum}  deco.chat-linux-x86_64.AppImage\n").into_bytes();
                    (t.len(), t)
                } else {
                    (body.len(), body[..send].to_vec())
                };
                let _ = write!(c, "HTTP/1.1 200 OK\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n");
                let _ = c.write_all(&out);
            }
        });
        format!("http://127.0.0.1:{port}/download/v1.0.2/deco.chat-linux-x86_64.AppImage")
    }

    /// An AppImage plan in a fresh folder with 1.0.1 staged (its file says "x").
    fn with_x_staged(name: &str) -> (Plan, PathBuf) {
        let root = std::env::temp_dir().join(format!("deco-stage-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let app = root.join("deco.chat.AppImage");
        std::fs::write(&app, b"running").unwrap();
        let plan = Plan::for_target(Target::AppImage(app), "linux-x86_64.AppImage").unwrap();
        std::fs::write(plan.staged(), b"x").unwrap();
        std::fs::write(plan.dir.join(STAGED_JSON), r#"{"version":"1.0.1","sha256":""}"#).unwrap();
        assert_eq!(plan.staged_version().as_deref(), Some("1.0.1"));
        (plan, root)
    }

    #[test]
    fn a_newer_version_that_fails_mid_download_leaves_the_staged_one_appliable() {
        let (plan, root) = with_x_staged("fail");
        let url = server(b"the new version, all of it", 7);
        assert!(stage(&plan, "1.0.2", &url, &mut |_| {}).is_err());
        assert_eq!(plan.staged_version().as_deref(), Some("1.0.1"));
        assert_eq!(std::fs::read(plan.staged()).unwrap(), b"x");
        assert!(!plan.incoming().exists());
        // and it still applies
        apply(&plan, Reopen::No, &root.join("log")).unwrap();
        assert_eq!(std::fs::read(root.join("deco.chat.AppImage")).unwrap(), b"x");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_newer_version_replaces_the_staged_one_once_checked() {
        let (plan, root) = with_x_staged("ok");
        let body: &'static [u8] = b"the new version, all of it";
        let url = server(body, body.len());
        let mut steps = vec![];
        stage(&plan, "1.0.2", &url, &mut |s| steps.push(s)).unwrap();
        assert_eq!(steps.last(), Some(&Step::Ready("1.0.2".into())));
        assert_eq!(plan.staged_version().as_deref(), Some("1.0.2"));
        assert_eq!(std::fs::read(plan.staged()).unwrap(), body);
        assert!(!plan.incoming().exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn promote_swaps_a_staged_bundle_for_the_checked_one() {
        let (plan, root) = with_x_staged("bundle");
        // a bundle (a folder) staged, and a checked one in incoming/
        std::fs::remove_file(plan.staged()).unwrap();
        std::fs::create_dir_all(plan.staged()).unwrap();
        std::fs::write(plan.staged().join("v"), b"1.0.1").unwrap();
        let checked = plan.incoming().join("unpack/deco.chat.app");
        std::fs::create_dir_all(&checked).unwrap();
        std::fs::write(checked.join("v"), b"1.0.2").unwrap();
        promote(&plan, &checked, "1.0.2", "").unwrap();
        assert_eq!(std::fs::read(plan.staged().join("v")).unwrap(), b"1.0.2");
        let note = std::fs::read_to_string(plan.dir.join(STAGED_JSON)).unwrap();
        assert!(note.contains("\"1.0.2\""), "{note}");
        let _ = std::fs::remove_dir_all(&root);
    }
}
