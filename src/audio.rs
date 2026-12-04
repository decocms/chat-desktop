//! A message's audio, played in place (web: the `<audio controls>` under the message). macOS plays it through NSSound
//! (AppKit, already linked: the chime); elsewhere there is no player and the file gets the plain card.

use std::path::Path;

#[cfg(target_os = "macos")]
use objc2::rc::Retained;
#[cfg(target_os = "macos")]
use objc2::AllocAnyThread;
#[cfg(target_os = "macos")]
use objc2_app_kit::NSSound;
#[cfg(target_os = "macos")]
use objc2_foundation::NSString;

/// Whether this system plays audio in the chat.
pub const SUPPORTED: bool = cfg!(target_os = "macos");

/// One file's sound: loaded from its local copy, played, paused and resumed where it stopped, sought.
#[cfg(target_os = "macos")]
pub struct Player {
    sound: Retained<NSSound>,
    /// Paused by the person (resume, not play from the start).
    paused: bool,
}

#[cfg(not(target_os = "macos"))]
#[allow(dead_code)] // never made: no player off macOS (`open` gives none)
pub struct Player(());

#[cfg(target_os = "macos")]
impl Player {
    /// The file at `path` (read when played: by reference), or None when AppKit can't decode it.
    pub fn open(path: &Path) -> Option<Self> {
        let sound = NSSound::initWithContentsOfFile_byReference(NSSound::alloc(), &NSString::from_str(&path.to_string_lossy()), true)?;
        Some(Self { sound, paused: false })
    }

    pub fn playing(&self) -> bool {
        self.sound.isPlaying()
    }

    /// Silent (the bench plays it without a sound on the machine running it).
    pub fn mute(&mut self) {
        self.sound.setVolume(0.0);
    }

    /// Play, pause, or go on from the pause.
    pub fn toggle(&mut self) {
        if self.sound.isPlaying() {
            self.paused = self.sound.pause();
        } else if self.paused {
            self.paused = !self.sound.resume();
        } else {
            self.sound.play();
        }
    }

    /// Stops it (another file started playing, the row went away): back to the start.
    pub fn stop(&mut self) {
        self.sound.stop();
        self.paused = false;
    }

    /// Where it is, in seconds (0 once it ended).
    pub fn position(&self) -> f64 {
        if self.sound.isPlaying() || self.paused { self.sound.currentTime() } else { 0.0 }
    }

    pub fn duration(&self) -> f64 {
        self.sound.duration()
    }

    /// To `secs` from the start; a stopped sound starts playing there (as a click on the web's track).
    pub fn seek(&mut self, secs: f64) {
        let t = secs.clamp(0.0, self.duration());
        if !(self.sound.isPlaying() || self.paused) {
            self.sound.play();
        }
        self.sound.setCurrentTime(t);
    }
}

/// No player off macOS: `open` gives none, so these are never called on one.
#[cfg(not(target_os = "macos"))]
impl Player {
    pub fn open(_path: &Path) -> Option<Self> {
        None
    }

    pub fn playing(&self) -> bool {
        false
    }

    pub fn mute(&mut self) {}

    pub fn toggle(&mut self) {}

    pub fn stop(&mut self) {}

    pub fn position(&self) -> f64 {
        0.0
    }

    pub fn duration(&self) -> f64 {
        0.0
    }

    pub fn seek(&mut self, _secs: f64) {}
}
