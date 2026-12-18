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

/// The doctor's state (doctor.rs): its newest report, whether the bundled CLI has `doctor`, a `--fix` running.
#[derive(Clone, Debug, Default)]
pub struct Doctor {
    pub report: Option<crate::doctor::Report>,
    /// None: not asked yet; Some(false): the bundled CLI has no `doctor` (before decocms/chat#1420), or no CLI at all.
    pub supported: Option<bool>,
    pub at: Option<std::time::Instant>,
    pub running: bool,
    /// `--fix` is running.
    pub fixing: bool,
    /// The last `--fix` ended and something it was asked for is still missing.
    pub fix_failed: bool,
}

fn d_supported_unknown(d: &Arc<Mutex<Doctor>>) -> bool {
    d.lock().unwrap().supported.is_none()
}

/// How long a doctor's report holds before a refresh asks it again (it spawns the agents; the file checks run each time).
pub const DOCTOR_EVERY: std::time::Duration = std::time::Duration::from_secs(30);

/// The check, kept between frames: `refresh` starts one on a thread, `get` reads the newest answer. Each refresh does
/// the file checks; the doctor (`deco-chat doctor --json`) runs when its report is older than `DOCTOR_EVERY`, or at
/// once with `recheck`, and its answer wins where it has one.
#[derive(Clone, Default)]
pub struct Check {
    found: Arc<Mutex<Option<Vec<Local>>>>,
    running: Arc<Mutex<bool>>,
    doctor: Arc<Mutex<Doctor>>,
}

impl Check {
    /// Starts a check (one at a time); the frame after it ends shows it.
    pub fn refresh(&self, ctx: &egui::Context) {
        self.start(ctx, false);
    }

    /// "Verificar de novo": the file checks and the doctor, now.
    pub fn recheck(&self, ctx: &egui::Context) {
        self.start(ctx, true);
    }

    fn start(&self, ctx: &egui::Context, force: bool) {
        {
            let mut r = self.running.lock().unwrap();
            if !*r {
                *r = true;
                let (found, running, ctx) = (self.found.clone(), self.running.clone(), ctx.clone());
                std::thread::spawn(move || {
                    let now = detect();
                    *found.lock().unwrap() = Some(now);
                    *running.lock().unwrap() = false;
                    ctx.request_repaint();
                });
            }
        }
        let mut d = self.doctor.lock().unwrap();
        let stale = d.at.is_none_or(|t| t.elapsed() >= DOCTOR_EVERY);
        if d.running || d.fixing || d.supported == Some(false) || !(stale || force) {
            return;
        }
        d.running = true;
        drop(d);
        let (doctor, ctx) = (self.doctor.clone(), ctx.clone());
        let ask = d_supported_unknown(&self.doctor);
        std::thread::spawn(move || {
            // feature detection first, once: a CLI before decocms/chat#1420 never runs `doctor`
            if ask {
                let yes = crate::doctor::supported(crate::tray::doctor_command());
                eprintln!("doctor: the bundled CLI {}", match yes { Some(true) => "has doctor", Some(false) => "has no doctor (file checks only)", None => "gave no answer" });
                if yes != Some(true) {
                    let mut d = doctor.lock().unwrap();
                    (d.running, d.at) = (false, Some(std::time::Instant::now()));
                    // no answer: asked again later; an answer without doctor: never again in this process
                    if yes == Some(false) || crate::tray::doctor_command().is_none() {
                        d.supported = Some(false);
                    }
                    ctx.request_repaint();
                    return;
                }
                doctor.lock().unwrap().supported = Some(true);
            }
            let answer = crate::doctor::run(crate::tray::doctor_command(), false, crate::doctor::READ_WAIT);
            let mut d = doctor.lock().unwrap();
            d.running = false;
            d.at = Some(std::time::Instant::now());
            match answer {
                crate::doctor::Answer::Report(r) => (d.report, d.supported) = (Some(r), Some(true)),
                crate::doctor::Answer::Unsupported => d.supported = Some(false),
                // no CLI, or it did not answer: the file checks only, and ask again later
                crate::doctor::Answer::Failed => {
                    if d.supported.is_none() && crate::tray::doctor_command().is_none() {
                        d.supported = Some(false);
                    }
                }
            }
            ctx.request_repaint();
        });
    }

    /// `deco-chat doctor --fix`: installs what needs no sudo (Claude Code, its plugin, Node.js), then the report again.
    /// Only when the doctor said it can (`Report::fixable_for`); never twice at once.
    pub fn fix(&self, ctx: &egui::Context, kind: &'static str) {
        let mut d = self.doctor.lock().unwrap();
        if d.fixing || d.report.as_ref().is_none_or(|r| r.fixable_for(kind).is_empty()) {
            return;
        }
        (d.fixing, d.fix_failed) = (true, false);
        drop(d);
        let (doctor, found, ctx) = (self.doctor.clone(), self.found.clone(), ctx.clone());
        std::thread::spawn(move || {
            eprintln!("doctor: --fix for {kind}");
            let answer = crate::doctor::run(crate::tray::doctor_command(), true, crate::doctor::FIX_WAIT);
            *found.lock().unwrap() = Some(detect());
            let mut d = doctor.lock().unwrap();
            d.fixing = false;
            d.at = Some(std::time::Instant::now());
            match answer {
                crate::doctor::Answer::Report(r) => {
                    d.fix_failed = !r.fixable_for(kind).is_empty();
                    d.report = Some(r);
                }
                _ => d.fix_failed = true,
            }
            ctx.request_repaint();
        });
    }

    /// The doctor's state now.
    pub fn doctor(&self) -> Doctor {
        self.doctor.lock().unwrap().clone()
    }

    /// The newest answer, None before the first one: the file checks, with the doctor's word where it has one.
    pub fn get(&self) -> Option<Vec<Local>> {
        let files = self.found.lock().unwrap().clone();
        let d = self.doctor.lock().unwrap();
        let Some(report) = d.report.as_ref() else { return files };
        let mut out = files.unwrap_or_else(|| KINDS.iter().map(|&kind| Local { kind, installed: false, logged_in: false }).collect());
        for l in &mut out {
            if let Some(a) = report.agent(l.kind) {
                // the app's own PATH may miss a folder the doctor finds, or the other way round: installed if either says so
                l.installed |= a.installed;
                if let Some(yes) = a.logged_in.filter(|_| a.installed) {
                    l.logged_in = yes;
                }
            }
        }
        Some(out)
    }

    /// One kind's answer.
    pub fn of(&self, kind: &str) -> Option<Local> {
        self.get()?.into_iter().find(|l| l.kind == kind)
    }
}
