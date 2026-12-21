//! `deco-chat doctor --json` (decocms/chat#1420, cli/doctor.ts): what this computer has for deco.chat, read from the
//! CLI the app bundles. The first run's waiting card (welcome.rs) and Adicionar agent read their "what's missing" from
//! it: the agent not installed, installed but not logged in, this computer's CLI without a login. `--fix` installs
//! what needs no sudo (Claude Code with Anthropic's installer, Node.js in ~/.deco-chat/node, the deco-chat plugin);
//! the logins stay the person's.
//!
//! Feature-detected: a CLI before #1420 has no `doctor` (its answer is not the report's JSON), and then the app falls
//! back to its own file checks (local_agents.rs). It never reads a token: the report holds only paths, versions and
//! "logged in or not".

use serde::Deserialize;
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// One line of the report.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Check {
    pub id: String,
    pub status: Status,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub detail: String,
    /// The command that fixes it, as the CLI says it (`claude auth login`, `deco-chat doctor --fix (or: …)`).
    #[serde(default)]
    pub fix: Option<String>,
    /// `--fix` can do it (no sudo).
    #[serde(default)]
    pub fixable: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Ok,
    Warn,
    Fail,
    Skip,
}

/// `deco-chat doctor --json`'s answer.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Report {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub version: String,
    pub checks: Vec<Check>,
}

/// What the report says of one agent here: installed, logged in (None: it could not tell).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AgentHere {
    pub installed: bool,
    pub logged_in: Option<bool>,
}

impl Report {
    /// The report from the CLI's stdout; None when it is not one (a CLI without `doctor` prints its usage or an
    /// unknown-command line).
    pub fn parse(out: &str) -> Option<Report> {
        let start = out.find('{')?;
        serde_json::from_str::<Report>(out[start..].trim()).ok().filter(|r| !r.checks.is_empty())
    }

    pub fn check(&self, id: &str) -> Option<&Check> {
        self.checks.iter().find(|c| c.id == id)
    }

    /// `claude` / `codex` and their `-login` lines. "skip" is "not installed" (the doctor's "this computer has Codex"
    /// and "optional"); "warn" on the agent is installed with a gap (PATH, two installs).
    pub fn agent(&self, kind: &str) -> Option<AgentHere> {
        let c = self.check(kind)?;
        let installed = matches!(c.status, Status::Ok | Status::Warn);
        let logged_in = self.check(&format!("{kind}-login")).and_then(|l| match l.status {
            Status::Ok => Some(true),
            Status::Fail => Some(false),
            Status::Warn | Status::Skip => None,
        });
        Some(AgentHere { installed, logged_in: if installed { logged_in } else { Some(false) } })
    }

    /// `--fix` can install `kind` here (Claude Code only: Codex comes from npm, brew or its installer).
    pub fn can_install(&self, kind: &str) -> bool {
        self.check(kind).is_some_and(|c| c.status == Status::Fail && c.fixable)
    }

    /// What `--fix` would do for `kind` and that is still missing: the agent itself, its plugin, Node.js for the hooks.
    pub fn fixable_for(&self, kind: &str) -> Vec<&Check> {
        let plugin = format!("{kind}-plugin");
        self.checks.iter().filter(|c| c.fixable && matches!(c.status, Status::Fail | Status::Warn) && (c.id == kind || c.id == plugin || c.id == "node")).collect()
    }

    /// The command that logs `kind` in, as the doctor says it (`claude auth login`, `codex login`).
    pub fn login_fix(&self, kind: &str) -> Option<&str> {
        self.check(&format!("{kind}-login")).and_then(|c| c.fix.as_deref()).filter(|f| !f.contains("doctor"))
    }
}

/// How long `doctor --json` may take (it runs `claude auth status`, `codex login status` and two reachability checks).
pub const READ_WAIT: Duration = Duration::from_secs(25);
/// How long `doctor --fix` may take (Anthropic's installer downloads Claude Code; the plugin clones from GitHub).
pub const FIX_WAIT: Duration = Duration::from_secs(600);

/// What a run gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Report(Report),
    /// The CLI ran and its answer is not a report: no `doctor` in it (a CLI before decocms/chat#1420).
    Unsupported,
    /// No CLI, it did not start, or it timed out.
    Failed,
}

/// Whether the bundled CLI has `doctor`: its `help doctor` names it. `help` prints and exits before the CLI does anything
/// else (cli/deco-chat.ts `main`: `helpTopic` first), so an older CLI is never run with an unknown command. None: no
/// answer (no CLI, it did not start, or it timed out).
pub fn supported(cli: Option<Command>) -> Option<bool> {
    let mut cmd = cli?;
    cmd.args(["help", "doctor"]);
    let help = capture(cmd, Duration::from_secs(5))?;
    Some(help.lines().any(|l| l.trim_start().starts_with("deco-chat doctor")))
}

/// `<cli> doctor --json [--fix]`, bounded by `wait`. `cli` is the bundled CLI (tray.rs `doctor_command`). The doctor
/// exits 1 when a check fails: its stdout is the report all the same.
pub fn run(cli: Option<Command>, fix: bool, wait: Duration) -> Answer {
    let Some(mut cmd) = cli else { return Answer::Failed };
    cmd.arg("doctor").arg("--json");
    if fix {
        cmd.arg("--fix");
    }
    let started = Instant::now();
    let text = capture(cmd, wait);
    eprintln!("doctor: {} in {} ms", if fix { "--fix" } else { "--json" }, started.elapsed().as_millis());
    match text {
        None => Answer::Failed,
        Some(t) => Report::parse(&t).map_or(Answer::Unsupported, Answer::Report),
    }
}

/// `cmd`'s stdout once it exits (any exit code), or None when it does not start or runs past `wait` (then it is
/// killed). Its stderr (the installers' progress) is not read.
fn capture(mut cmd: Command, wait: Duration) -> Option<String> {
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = cmd.spawn().ok()?;
    let Some(mut out) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    };
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = out.read_to_end(&mut b);
        let _ = tx.send(String::from_utf8_lossy(&b).into_owned());
    });
    let text = rx.recv_timeout(wait).ok();
    if text.is_none() {
        let _ = child.kill();
    }
    let _ = child.wait();
    text
}
