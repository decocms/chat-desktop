//! Which browser the login opens in (Pamela, Dec 2026: "seria bom poder escolher um navegador se tiver mais de um").
//! macOS lists the apps LaunchServices has for `https` (NSWorkspace), the system's default first, and opens the
//! chosen one with `open -a`; the choice is the device's, kept in the app's storage (`KEY`). Windows and Linux open
//! the system's default only (`open_url`): no list, so the login screen shows no picker there.

use std::sync::{Mutex, OnceLock};

/// The storage key of the chosen browser (its app path; absent: the system's default).
pub const KEY: &str = "login_browser";

/// A browser that can open the login.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Browser {
    /// What the picker reads ("Safari", "Google Chrome").
    pub name: String,
    /// What opens it (macOS: the .app's path).
    pub path: String,
}

static CHOSEN: Mutex<Option<String>> = Mutex::new(None);

/// The browsers on this machine, the system's default first (read once per process). Empty where there is no
/// choice (Windows, Linux).
pub fn installed() -> &'static [Browser] {
    static LIST: OnceLock<Vec<Browser>> = OnceLock::new();
    LIST.get_or_init(list)
}

#[cfg(target_os = "macos")]
fn list() -> Vec<Browser> {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSString, NSURL};
    let Some(url) = NSURL::URLWithString(&NSString::from_str("https://chat.decocms.com")) else { return Vec::new() };
    let ws = NSWorkspace::sharedWorkspace();
    let default = ws.URLForApplicationToOpenURL(&url).and_then(|u| u.path()).map(|p| p.to_string());
    let mut out: Vec<Browser> = Vec::new();
    for path in default.into_iter().chain(ws.URLsForApplicationsToOpenURL(&url).iter().filter_map(|u| u.path()).map(|p| p.to_string())) {
        let name = std::path::Path::new(&path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        // one row per app, even with two copies of it (the first, the default's, wins)
        if !name.is_empty() && !out.iter().any(|b| b.name == name) {
            out.push(Browser { name, path });
        }
    }
    out
}

#[cfg(not(target_os = "macos"))]
fn list() -> Vec<Browser> {
    Vec::new()
}

/// The chosen browser's index in `installed()` (the default, 0, when none is chosen or it is gone).
pub fn chosen() -> usize {
    let c = CHOSEN.lock().unwrap_or_else(|e| e.into_inner());
    c.as_deref().and_then(|p| installed().iter().position(|b| b.path == p)).unwrap_or(0)
}

/// What `KEY` keeps ("" for the default).
pub fn chosen_path() -> String {
    CHOSEN.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

/// Picks `path` ("" or an app that is gone: the default).
pub fn choose(path: &str) {
    *CHOSEN.lock().unwrap_or_else(|e| e.into_inner()) = Some(path.to_string()).filter(|p| !p.is_empty());
}

/// Opens `url` in the chosen browser, else the system's default.
pub fn open(url: &str) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    if let Some(b) = Some(chosen()).filter(|&i| i != 0).and_then(|i| installed().get(i)) {
        let mut child = std::process::Command::new("open").arg("-a").arg(&b.path).arg(url).spawn()?;
        std::thread::spawn(move || child.wait());
        return Ok(());
    }
    crate::open_url(url)
}
