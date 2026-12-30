//! The herdr-core (`hc`) of an app version that still shipped it (macOS and Linux, before 1.11.230). Agents that run in it
//! when the app updates stay there until they end, and the CLI's runner needs an `hc` to see them: with none it opens no
//! agent at all, because it could open one twice (decocms/chat cli/terminalHost.ts `earlierSessions`: "wait"). So the
//! CLI gets the old one in `DECO_CHAT_HERDR_DIR` for as long as a herdr-core runs. New agents still open in the CLI's own
//! terminals: the CLI takes the `hc` of that folder only for the sessions that are already there.
use std::path::{Path, PathBuf};

/// The folder for `DECO_CHAT_HERDR_DIR`: the app's own (`own`), or the one with the old `hc` while a herdr-core runs.
pub fn dir(own: &Path) -> PathBuf {
    if own.join(if cfg!(windows) { "hc.exe" } else { "hc" }).exists() {
        return own.into(); // Windows: the app ships it
    }
    let Some(keep) = dirs::cache_dir().map(|d| d.join("deco-chat-desktop").join("old-hc")) else { return own.into() };
    let previous = crate::updater::Plan::here().map(|p| p.previous().join("Contents/MacOS/hc"));
    keep_hc(&crate::updater::ps(), &keep, previous.as_deref(), Path::new("/proc")).unwrap_or_else(|| own.into())
}

/// The pid of a herdr-core that runs, from `ps`: `<path>/hc serve`, or on macOS `<path>/hc --hc-launchd <socket>`. There
/// a herdr-core that an app starts moves itself to a launchd job, and its command line never says `serve`
/// (herdr-core src/platform/macos_launchd.rs `detach`).
fn core(ps: &str) -> Option<u32> {
    ps.lines().find_map(|l| {
        let (pid, cmd) = l.trim().split_once(char::is_whitespace)?;
        let cmd = cmd.trim();
        let program = cmd.strip_suffix(" serve").or_else(|| Some(cmd.split_once(" --hc-launchd ")?.0))?;
        matches!(program.rsplit('/').next(), Some("hc" | "herdr-core")).then(|| pid.parse().ok())?
    })
}

/// Puts the old `hc` in `keep` and gives `keep`; None (and no `keep`) when no herdr-core runs or its program is gone.
/// Linux: a link to the program of the core that runs, which works after the package or the AppImage took the file away.
/// macOS: a copy of the one in the bundle that the update replaced (`previous`), which the updater deletes.
fn keep_hc(ps: &str, keep: &Path, previous: Option<&Path>, proc: &Path) -> Option<PathBuf> {
    let hc = keep.join("hc");
    let Some(pid) = core(ps) else {
        let _ = std::fs::remove_dir_all(keep);
        return None;
    };
    let running = proc.join(pid.to_string()).join("exe");
    let done = std::fs::create_dir_all(keep).and_then(|()| {
        #[cfg(target_os = "linux")]
        if std::fs::metadata(&running).is_ok() {
            let _ = std::fs::remove_file(&hc);
            return std::os::unix::fs::symlink(&running, &hc);
        }
        let _ = &running;
        match previous.filter(|p| p.is_file()) {
            // beside it, then renamed: a copy cut short is never the `hc`
            Some(p) => std::fs::copy(p, keep.join("hc.part")).and_then(|_| std::fs::rename(keep.join("hc.part"), &hc)),
            None => Ok(()),
        }
    });
    if let Err(e) = done {
        eprintln!("old hc: {e}");
    }
    hc.exists().then(|| keep.into())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("deco-old-hc-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }
    const RUNS: &str = "    7 /sbin/init\n  42 /Users/ana b/Applications/deco.chat.app/Contents/MacOS/hc serve\n  43 /x/hc hold --socket /y.sock\n";
    /// macOS: the app started it.
    const LAUNCHD: &str = "  42 /Users/ana b/Applications/deco.chat.app/Contents/MacOS/hc --hc-launchd /tmp/hc-launchd-1-2-3/ready\n  43 /x/hc hold --socket /y.sock\n";

    #[test]
    fn the_core_is_the_program_that_serves() {
        assert_eq!(core(RUNS), Some(42));
        assert_eq!(core(LAUNCHD), Some(42));
        assert_eq!(core("44 /x/nothc --hc-launchd /tmp/hc-launchd-1-2-3/ready"), None);
        assert_eq!(core("9 /home/a/.local/bin/herdr-core serve"), Some(9));
        assert_eq!(core("43 /x/hc hold --socket /y.sock\n44 /x/nothc serve\n45 vim hc"), None);
    }

    #[test]
    fn the_replaced_bundles_hc_stays_while_its_core_runs() {
        for (name, runs) in [("mac", RUNS), ("mac-launchd", LAUNCHD)] {
            stays_while_it_runs(name, runs);
        }
    }

    fn stays_while_it_runs(name: &str, runs: &str) {
        let root = folder(name);
        let (keep, prev) = (root.join("old-hc"), root.join("previous.app/Contents/MacOS/hc"));
        std::fs::create_dir_all(prev.parent().unwrap()).unwrap();
        std::fs::write(&prev, b"old").unwrap();
        let no_proc = root.join("no-proc");
        assert_eq!(keep_hc(runs, &keep, Some(&prev), &no_proc), Some(keep.clone()));
        // the updater deletes the replaced bundle; the next starts still have the copy
        std::fs::remove_dir_all(root.join("previous.app")).unwrap();
        assert_eq!(keep_hc(runs, &keep, Some(&prev), &no_proc), Some(keep.clone()));
        assert_eq!(std::fs::read(keep.join("hc")).unwrap(), b"old");
        // the core ended: no hc any more
        assert_eq!(keep_hc("7 /sbin/init", &keep, Some(&prev), &no_proc), None);
        assert!(!keep.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn no_hc_to_keep_leaves_the_apps_folder() {
        let root = folder("none");
        assert_eq!(keep_hc(RUNS, &root.join("old-hc"), None, &root.join("no-proc")), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_links_the_running_program_even_when_its_file_is_gone() {
        let root = folder("linux");
        let program = root.join("hc");
        std::fs::copy("/bin/sleep", &program).unwrap();
        let mut child = std::process::Command::new(&program).arg("30").spawn().unwrap();
        std::fs::remove_file(&program).unwrap();
        let keep = root.join("old-hc");
        let ps = format!("{} {} serve\n", child.id(), program.display());
        assert_eq!(keep_hc(&ps, &keep, None, Path::new("/proc")), Some(keep.clone()));
        assert!(std::process::Command::new(keep.join("hc")).arg("0").status().unwrap().success());
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(&root);
    }
}
