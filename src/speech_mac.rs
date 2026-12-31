//! macOS: "Ditar texto"'s live words (dictation.rs `Event::Partial`), as the web shows the browser's SpeechRecognition
//! while you speak. The Speech framework's SFSpeechRecognizer, on this Mac only (`requiresOnDeviceRecognition`), hears
//! the dictation's own audio (call/media.rs `dictation_capture`'s 16 kHz chunks, appended as AVAudioPCMBuffers): one
//! microphone, the calls' echo cancelling included. Whisper still refines the text at the end (dictation.rs).
//!
//! macOS 26's SpeechAnalyzer / SpeechTranscriber are Swift-only (no Objective-C headers, so no objc2 bindings) and this
//! app has no Swift; SFSpeechRecognizer runs on every macOS the app does (11+). Apple's server recognition is not used
//! (`live_plan`): no on-device model for the language = Whisper alone, as on Windows and Linux.
//!
//! The permission (Info.plist's NSSpeechRecognitionUsageDescription, written by bundle.sh with the microphone's) is
//! asked on the first dictation, after the microphone's, while the recording goes on: its audio waits for the answer
//! and is recognized once allowed. Refused, restricted, no usage text (`cargo run`: asking would abort the app) or a
//! scripted run: nothing live, nothing said.

// used by dictation.rs's recording, which only a build with `calls` has
#![cfg_attr(not(feature = "calls"), allow(dead_code))]

use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::NSObjectProtocol;
use objc2::{AllocAnyThread, sel};
use objc2_avf_audio::{AVAudioFormat, AVAudioPCMBuffer};
use objc2_foundation::{NSBundle, NSError, NSLocale, NSOperationQueue, NSString, ns_string};
use objc2_speech::{
    SFSpeechAudioBufferRecognitionRequest, SFSpeechRecognitionResult, SFSpeechRecognitionTask, SFSpeechRecognitionTaskHint, SFSpeechRecognizer,
    SFSpeechRecognizerAuthorizationStatus,
};

use crate::dictation::{Event, Heard, LivePlan, RATE, live_plan};

/// Audio is appended 100 ms at a time (the capture's chunks are 10 ms).
const BATCH: usize = RATE as usize / 10;
/// What waits for the permission's answer: 30 s; past it, the newest is dropped.
const WAITING_MAX: usize = RATE as usize * 30;
/// A recognition that ended (final, no speech, an error) starts again with the next audio, this often per dictation.
const RESTARTS: u32 = 20;

enum Mode {
    /// The system's prompt is up: the audio waits.
    Asking(Receiver<bool>),
    On,
    Off,
}

/// What the result handler (on the recognizer's queue) shares with the recording's thread.
struct Shared {
    ticket: u64,
    tx: Sender<(u64, Event)>,
    heard: Mutex<Heard>,
    /// The running recognition's number: a handler of an older one (cancelled) says nothing.
    run: AtomicU64,
    /// 0 running, 1 ended by itself: the next audio starts another.
    ended: AtomicU8,
}

/// One dictation's live recognizer, made with its first audio and dropped with the recording (its recognition
/// cancelled: the words freeze when it stops, and Whisper's replace them).
pub struct Live {
    mode: Mode,
    recognizer: Option<Retained<SFSpeechRecognizer>>,
    format: Option<Retained<AVAudioFormat>>,
    request: Option<Retained<SFSpeechAudioBufferRecognitionRequest>>,
    task: Option<Retained<SFSpeechRecognitionTask>>,
    /// The handlers' queue (the recognizer's default is the main queue, the UI's).
    _queue: Option<Retained<NSOperationQueue>>,
    shared: Arc<Shared>,
    pending: Vec<i16>,
    restarts: u32,
}

impl Live {
    /// For speech in `locale` ("pt-BR"), its words sent as `Event::Partial` on `tx` with `ticket`.
    pub fn new(scripted: bool, locale: &str, ticket: u64, tx: Sender<(u64, Event)>) -> Self {
        let shared = Arc::new(Shared { ticket, tx, heard: Mutex::new(Heard::default()), run: AtomicU64::new(0), ended: AtomicU8::new(0) });
        let mut live = Self { mode: Mode::Off, recognizer: None, format: None, request: None, task: None, _queue: None, shared, pending: Vec::new(), restarts: 0 };
        // without the usage text, asking for the permission aborts the app (TCC): nothing of Speech is touched then
        let usage = NSBundle::mainBundle().objectForInfoDictionaryKey(ns_string!("NSSpeechRecognitionUsageDescription")).is_some();
        let recognizer = (!scripted && usage)
            .then(|| unsafe { SFSpeechRecognizer::initWithLocale(SFSpeechRecognizer::alloc(), &NSLocale::localeWithLocaleIdentifier(&NSString::from_str(locale))) })
            .flatten()
            // for a language it lacks it falls back to the keyboard's: that is not the dictation's
            .filter(|r| same_language(&unsafe { r.locale() }.localeIdentifier().to_string(), locale));
        let on_device = recognizer.as_ref().is_some_and(|r| unsafe { r.supportsOnDeviceRecognition() });
        let status = if on_device { unsafe { SFSpeechRecognizer::authorizationStatus() }.0 } else { -1 };
        let plan = live_plan(scripted, usage, on_device, status);
        if !scripted {
            eprintln!("dictation: live text {plan:?} (locale {locale}, usage text {usage}, on device {on_device}, permission {status})");
        }
        live.mode = match plan {
            LivePlan::Off => return live,
            LivePlan::Use => Mode::On,
            LivePlan::Ask => {
                let (tx, rx) = std::sync::mpsc::channel();
                let answer = RcBlock::new(move |s: SFSpeechRecognizerAuthorizationStatus| {
                    let _ = tx.send(s == SFSpeechRecognizerAuthorizationStatus::Authorized);
                });
                unsafe { SFSpeechRecognizer::requestAuthorization(&answer) };
                Mode::Asking(rx)
            }
        };
        let queue = NSOperationQueue::new();
        queue.setMaxConcurrentOperationCount(1);
        if let Some(r) = &recognizer {
            unsafe { r.setQueue(&queue) };
        }
        live._queue = Some(queue);
        live.recognizer = recognizer;
        live.format = unsafe { AVAudioFormat::initStandardFormatWithSampleRate_channels(AVAudioFormat::alloc(), RATE as f64, 1) };
        live
    }

    /// The recording's next chunk (16 kHz mono).
    pub fn feed(&mut self, pcm: &[i16]) {
        if let Mode::Asking(rx) = &self.mode {
            match rx.try_recv() {
                Ok(true) => self.mode = Mode::On,
                Ok(false) | Err(TryRecvError::Disconnected) => return self.off("the speech recognition permission was refused"),
                Err(TryRecvError::Empty) => {}
            }
        }
        match self.mode {
            Mode::Off => return,
            Mode::Asking(_) => {
                let room = WAITING_MAX.saturating_sub(self.pending.len()).min(pcm.len());
                self.pending.extend_from_slice(&pcm[..room]);
                return;
            }
            Mode::On => self.pending.extend_from_slice(pcm),
        }
        if self.pending.len() < BATCH {
            return;
        }
        if self.task.is_none() || self.shared.ended.load(Ordering::SeqCst) != 0 {
            if self.task.is_some() {
                self.restarts += 1;
                if self.restarts > RESTARTS {
                    return self.off("the recognizer kept ending");
                }
            }
            if !self.start() {
                return self.off("the recognizer did not start");
            }
        }
        let (Some(format), Some(request)) = (&self.format, &self.request) else { return self.off("no audio format") };
        let n = self.pending.len();
        let Some(buffer) = (unsafe { AVAudioPCMBuffer::initWithPCMFormat_frameCapacity(AVAudioPCMBuffer::alloc(), format, n as u32) }) else {
            return self.off("no audio buffer");
        };
        unsafe {
            // the standard format: 32-bit float, one channel's plane
            let plane = buffer.floatChannelData();
            if plane.is_null() {
                return self.off("no float audio");
            }
            let out = std::slice::from_raw_parts_mut((*plane).as_ptr(), n);
            for (o, s) in out.iter_mut().zip(&self.pending) {
                *o = *s as f32 / 32768.0;
            }
            buffer.setFrameLength(n as u32);
            request.appendAudioPCMBuffer(&buffer);
        }
        self.pending.clear();
    }

    /// A recognition on this Mac, its results to the dictation; the last one cancelled.
    fn start(&mut self) -> bool {
        self.cancel();
        let Some(recognizer) = &self.recognizer else { return false };
        let request = unsafe { SFSpeechAudioBufferRecognitionRequest::new() };
        unsafe {
            request.setShouldReportPartialResults(true);
            request.setRequiresOnDeviceRecognition(true);
            request.setTaskHint(SFSpeechRecognitionTaskHint::Dictation);
            // macOS 13+
            if request.respondsToSelector(sel!(setAddsPunctuation:)) {
                request.setAddsPunctuation(true);
            }
        }
        let run = self.shared.run.fetch_add(1, Ordering::SeqCst) + 1;
        self.shared.ended.store(0, Ordering::SeqCst);
        // what the last recognition heard stays: the new one's words come after it
        self.shared.heard.lock().unwrap_or_else(|e| e.into_inner()).end();
        let shared = self.shared.clone();
        let handler = RcBlock::new(move |result: *mut SFSpeechRecognitionResult, error: *mut NSError| {
            if shared.run.load(Ordering::SeqCst) != run {
                return;
            }
            if let Some(r) = unsafe { result.as_ref() } {
                let text = unsafe { r.bestTranscription().formattedString() }.to_string();
                let last = unsafe { r.isFinal() };
                // the end of an utterance (macOS 11.3+): the next results may hold only the new words
                let mark = r.respondsToSelector(sel!(speechRecognitionMetadata)) && unsafe { r.speechRecognitionMetadata() }.is_some();
                let all = shared.heard.lock().unwrap_or_else(|e| e.into_inner()).take(&text, last || mark);
                let _ = shared.tx.send((shared.ticket, Event::Partial(all)));
                if last {
                    shared.ended.store(1, Ordering::SeqCst);
                }
            }
            if let Some(e) = unsafe { error.as_ref() } {
                // no speech yet, or the recognizer's own end: the next audio starts another (RESTARTS at most)
                eprintln!("dictation: live recognizer: {} ({} {})", e.localizedDescription(), e.domain(), e.code());
                shared.ended.store(1, Ordering::SeqCst);
            }
        });
        let task = unsafe { recognizer.recognitionTaskWithRequest_resultHandler(&request, &handler) };
        self.request = Some(request);
        self.task = Some(task);
        true
    }

    fn cancel(&mut self) {
        self.shared.run.fetch_add(1, Ordering::SeqCst);
        if let Some(t) = self.task.take() {
            unsafe { t.cancel() };
        }
        if let Some(r) = self.request.take() {
            unsafe { r.endAudio() };
        }
    }

    fn off(&mut self, why: &str) {
        eprintln!("dictation: live text off: {why}");
        self.mode = Mode::Off;
        self.pending = Vec::new();
        self.cancel();
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// "pt_BR" / "pt-BR" against "pt-BR": the same language.
fn same_language(got: &str, want: &str) -> bool {
    let lang = |s: &str| s.split(['-', '_']).next().unwrap_or("").to_lowercase();
    lang(got) == lang(want)
}
