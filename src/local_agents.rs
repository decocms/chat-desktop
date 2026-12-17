//! The agents on this computer, as the app sees them itself (Rafael, Dec 2026, onboarding paper cuts 7 and 18): is
//! Claude Code / Codex installed here, and is it logged in? The server's list (`machines[].kinds`, sent by the CLI) says
//! only "installed", and the CLI keeps that answer for an hour; an agent installed but never logged in opens, asks for a
//! login nobody sees, and the foot said "Abrindo o Claude Code…" for good. Nothing here runs the agents or reads a
//! secret: only whether a file is there (and, on macOS in a normal launch, whether the Keychain has Claude Code's item,
//! by its name, without its data).
//!
//! - Installed: its binary on PATH or in the folders the CLI's agentDirs look in (app_update.rs `agent_path`).
//! - Claude Code logged in: `ANTHROPIC_API_KEY` / `CLAUDE_CODE_OAUTH_TOKEN`, `<config>/.credentials.json`, an
//!   `oauthAccount` or `primaryApiKey` in `~/.claude.json` (or `<CLAUDE_CONFIG_DIR>/.claude.json`), or the Keychain's
//!   "Claude Code-credentials" item.
//! - Codex logged in: `OPENAI_API_KEY`, or `<CODEX_HOME or ~/.codex>/auth.json`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// The two agents the runner opens.
pub const KINDS: [&str; 2] = ["claude", "codex"];

/// One agent on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Local {
    pub kind: &'static str,
    pub installed: bool,
    pub logged_in: bool,
}

/// What a kind's status is here, in the order the onboarding asks for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Here {
    /// Not installed on this computer.
    Missing,
    /// Installed, never logged in (or logged out).
    LoggedOut,
    Ready,
}

impl Local {
    pub fn here(&self) -> Here {
        match (self.installed, self.logged_in) {
            (false, _) => Here::Missing,
            (true, false) => Here::LoggedOut,
            (true, true) => Here::Ready,
        }
    }
}

/// Where to read how to install it.
pub fn install_url(kind: &str) -> &'static str {
    match kind {
        "codex" => "https://developers.openai.com/codex/cli",
        _ => "https://docs.claude.com/en/docs/claude-code/setup",
    }
}

/// What to run to log in: the command, then (Claude) what to type in it.
pub fn login_command(kind: &str) -> &'static str {
    match kind {
        "codex" => "codex login",
        _ => "claude",
    }
}

/// The environment and files a check reads (a test hands its own).
pub struct Env<'a> {
    pub home: &'a Path,
    pub var: &'a dyn Fn(&str) -> Option<String>,
    /// The Keychain's item for Claude Code is there (macOS, normal launch only).
    pub keychain: &'a dyn Fn() -> bool,
}

fn set(e: &Env, k: &str) -> bool {
    (e.var)(k).is_some_and(|v| !v.trim().is_empty())
}

/// The folders to look for a binary in: PATH, then the CLI's agentDirs.
fn dirs(e: &Env) -> Vec<PathBuf> {
    let path = (e.var)("PATH").unwrap_or_default();
    let sep = if cfg!(windows) { ';' } else { ':' };
    let mut out: Vec<PathBuf> = path.split(sep).filter(|d| !d.is_empty()).map(PathBuf::from).collect();
    for d in [".local/bin", ".claude/local", ".bun/bin", ".npm-global/bin", ".volta/bin"] {
        out.push(e.home.join(d));
    }
    if !cfg!(windows) {
        out.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    }
    out
}

fn on_path(e: &Env, name: &str) -> bool {
    let names: Vec<String> = if cfg!(windows) { ["exe", "cmd", "bat"].iter().map(|x| format!("{name}.{x}")).collect() } else { vec![name.to_string()] };
    dirs(e).iter().any(|d| names.iter().any(|n| d.join(n).is_file()))
}

fn claude_logged_in(e: &Env) -> bool {
    if set(e, "ANTHROPIC_API_KEY") || set(e, "CLAUDE_CODE_OAUTH_TOKEN") {
        return true;
    }
    let config = (e.var)("CLAUDE_CONFIG_DIR").filter(|v| !v.is_empty()).map(PathBuf::from);
    let dir = config.clone().unwrap_or_else(|| e.home.join(".claude"));
    if dir.join(".credentials.json").is_file() {
        return true;
    }
    let state = config.map_or_else(|| e.home.join(".claude.json"), |c| c.join(".claude.json"));
    let account = std::fs::read_to_string(state).ok().and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok()).is_some_and(|v| {
        let has = |k: &str| v.get(k).is_some_and(|x| !x.is_null() && x != "");
        has("oauthAccount") || has("primaryApiKey")
    });
    account || (e.keychain)()
}

fn codex_logged_in(e: &Env) -> bool {
    if set(e, "OPENAI_API_KEY") {
        return true;
    }
    let dir = (e.var)("CODEX_HOME").filter(|v| !v.is_empty()).map_or_else(|| e.home.join(".codex"), PathBuf::from);
    dir.join("auth.json").is_file()
}

/// Both agents, as `e` sees them.
pub fn detect_in(e: &Env) -> Vec<Local> {
    KINDS
        .iter()
        .map(|&kind| {
            let installed = on_path(e, kind);
            let logged_in = match kind {
                "codex" => codex_logged_in(e),
                _ => claude_logged_in(e),
            };
            Local { kind, installed, logged_in }
        })
        .collect()
}

/// The Keychain's "Claude Code-credentials" item is there (its attributes only: no password, no prompt). Only in a
/// normal launch: a scripted run with its own HOME must not see the person's Keychain.
fn keychain_has_claude() -> bool {
    #[cfg(target_os = "macos")]
    {
        if !crate::cache_on() {
            return false;
        }
        std::process::Command::new("/usr/bin/security")
            .args(["find-generic-password", "-s", "Claude Code-credentials"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }
    #[cfg(not(target_os = "macos"))]
    false
}

/// Both agents on this computer, now (file checks, and one `security` call on macOS: call it off the UI thread).
pub fn detect() -> Vec<Local> {
    let home = dirs::home_dir().unwrap_or_default();
    let var = |k: &str| std::env::var(k).ok();
    detect_in(&Env { home: &home, var: &var, keychain: &keychain_has_claude })
}

/// This computer's name as the CLI reports it (`hostname()` without `.local`), to know its card in the server's list.
pub fn machine_name() -> String {
    static NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    NAME.get_or_init(|| {
        let raw = std::env::var("DECO_MACHINE_NAME").ok().or_else(|| std::env::var("COMPUTERNAME").ok()).or_else(|| {
            std::process::Command::new("hostname").output().ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        });
        raw.unwrap_or_default().trim_end_matches(".local").to_string()
    })
    .clone()
}

/// The check, kept between frames: `refresh` starts one on a thread, `get` reads the newest answer.
#[derive(Clone, Default)]
pub struct Check {
    found: Arc<Mutex<Option<Vec<Local>>>>,
    running: Arc<Mutex<bool>>,
}

impl Check {
    /// Starts a check (one at a time); the frame after it ends shows it.
    pub fn refresh(&self, ctx: &egui::Context) {
        {
            let mut r = self.running.lock().unwrap();
            if *r {
                return;
            }
            *r = true;
        }
        let (found, running, ctx) = (self.found.clone(), self.running.clone(), ctx.clone());
        std::thread::spawn(move || {
            let now = detect();
            *found.lock().unwrap() = Some(now);
            *running.lock().unwrap() = false;
            ctx.request_repaint();
        });
    }

    /// The newest answer, None before the first one.
    pub fn get(&self) -> Option<Vec<Local>> {
        self.found.lock().unwrap().clone()
    }

    /// One kind's answer.
    pub fn of(&self, kind: &str) -> Option<Local> {
        self.get()?.into_iter().find(|l| l.kind == kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::collections::HashMap;

    // the detection checks need an executable bit: unix only (CI builds Windows with -D warnings)
    #[cfg(unix)]
    fn temp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("deco-local-agents-{}-{}", std::process::id(), crate::random_bytes(6).iter().map(|b| format!("{b:02x}")).collect::<String>()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[cfg(unix)]
    fn run(home: &Path, vars: &[(&str, String)], keychain: bool) -> Vec<(&'static str, Here)> {
        let map: HashMap<String, String> = vars.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
        let var = move |k: &str| map.get(k).cloned();
        let kc = move || keychain;
        detect_in(&Env { home, var: &var, keychain: &kc }).into_iter().map(|l| (l.kind, l.here())).collect()
    }

    #[cfg(unix)]
    fn exe(p: &Path) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(p, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Paper cut 18: an agent installed but not logged in is told apart from a missing one and a ready one.
    #[cfg(unix)]
    #[test]
    fn installed_and_logged_in_are_told_apart() {
        let home = temp();
        let bin = home.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let path = ("PATH", bin.display().to_string());
        assert_eq!(run(&home, std::slice::from_ref(&path), false), [("claude", Here::Missing), ("codex", Here::Missing)]);
        exe(&bin.join("claude"));
        exe(&bin.join("codex"));
        assert_eq!(run(&home, std::slice::from_ref(&path), false), [("claude", Here::LoggedOut), ("codex", Here::LoggedOut)]);
        // Claude Code's state file with an account; Codex's auth.json
        std::fs::write(home.join(".claude.json"), r#"{"numStartups": 3, "oauthAccount": {"emailAddress": "a@x.test"}}"#).unwrap();
        std::fs::create_dir_all(home.join(".codex")).unwrap();
        std::fs::write(home.join(".codex/auth.json"), "{}").unwrap();
        assert_eq!(run(&home, std::slice::from_ref(&path), false), [("claude", Here::Ready), ("codex", Here::Ready)]);
        // a state file without an account is not a login
        std::fs::write(home.join(".claude.json"), r#"{"numStartups": 1, "oauthAccount": null}"#).unwrap();
        assert_eq!(run(&home, std::slice::from_ref(&path), false)[0], ("claude", Here::LoggedOut));
        // the Keychain's item, an API key
        assert_eq!(run(&home, std::slice::from_ref(&path), true)[0], ("claude", Here::Ready));
        assert_eq!(run(&home, &[path.clone(), ("ANTHROPIC_API_KEY", "k".into())], false)[0], ("claude", Here::Ready));
        // the CLI's agentDirs too: ~/.claude/local with an empty PATH
        let other = temp();
        std::fs::create_dir_all(other.join(".claude/local")).unwrap();
        exe(&other.join(".claude/local/claude"));
        assert_eq!(run(&other, &[("PATH", String::new())], false)[0], ("claude", Here::LoggedOut));
        let _ = std::fs::remove_dir_all(home);
        let _ = std::fs::remove_dir_all(other);
    }

    #[test]
    fn install_links_and_login_commands() {
        assert!(install_url("claude").starts_with("https://docs.claude.com/"));
        assert!(install_url("codex").starts_with("https://developers.openai.com/"));
        assert_eq!(login_command("codex"), "codex login");
        assert_eq!(login_command("claude"), "claude");
    }
}
