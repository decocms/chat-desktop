//! The call's media engine (cargo feature `calls`): LiveKit's `libwebrtc` crate, Google's libwebrtc (the engine of
//! Chrome), used only as a WebRTC peer of the Cloudflare Realtime SFU (no LiveKit server). One PeerConnection per call,
//! as session.ts: STUN `stun.cloudflare.com:3478`, the mic as a sendonly Opus transceiver, the others' voices and the
//! screen watched received on transceivers the SFU's offers add. The screen's frames are decoded on the engine's
//! runtime (`NativeVideoStream`, a one-frame queue) to RGBA and handed to the hub's slot: never through the UI thread,
//! dropped rather than queued. My shared screen: libwebrtc's `DesktopCapturer` on a thread of its own (30 frames a
//! second, BGRA → I420, down to 1080p at most: session.ts SCREEN_LIMITS) into a screencast `NativeVideoSource`; on macOS
//! the system's picker (ScreenCaptureKit) chooses, after the Screen Recording permission is asked. A scripted run never
//! captures a real screen: a moving test picture instead.
//!
//! Audio devices (phase 1: the system's default input and output): the platform ADM (CoreAudio, WASAPI,
//! PulseAudio/ALSA). webrtc-sys builds the device track with echo cancellation, noise suppression and gain control on
//! (AEC3/NS/AGC2, as Chrome's), and the far end that AEC needs is what the same ADM plays, so the others' voices play
//! through it too. A scripted run never opens the microphone or the speaker: its voice is the WAV in `DECO_CALL_AUDIO`
//! (looped) or silence, through a `NativeAudioSource`, and libwebrtc's synthetic device plays nothing.
//!
//! The thread rule (phase 0): libwebrtc calls its callbacks on its own threads; they only call the hub's `on`, which
//! sends a message. The futures (offer, answer, stats) are awaited with `block_on` on the call's thread, on a runtime
//! of the engine's own (one worker: the file source's 10 ms pump runs there).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use libwebrtc::audio_source::native::NativeAudioSource;
use libwebrtc::desktop_capturer::{CaptureError, DesktopCaptureSourceType, DesktopCapturer, DesktopCapturerOptions, DesktopFrame};
use libwebrtc::native::yuv_helper;
use libwebrtc::video_source::native::NativeVideoSource;
use libwebrtc::peer_connection::PeerConnectionState;
use libwebrtc::peer_connection_factory::native::PeerConnectionFactoryExt;
use libwebrtc::prelude::*;
use libwebrtc::stats::RtcStats;
use libwebrtc::video_stream::native::NativeVideoStream;
use tokio_stream::StreamExt;

use super::hub::{Ev, Frame, FrameSink, Inbound, Link, Media, MicDenied, NewMedia, Share, ShareRefused, ShareSource, Stats};

const STUN: &str = "stun:stun.cloudflare.com:3478";
const RATE: u32 = 48_000;

struct Engine {
    rt: tokio::runtime::Runtime,
    factory: PeerConnectionFactory,
}

/// One engine per process: libwebrtc's factory (its threads, the audio device) and the runtime its futures run on.
fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(|| {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).thread_name("call-rt").enable_all().build().expect("call runtime");
        let factory = rt.block_on(async { PeerConnectionFactory::default() });
        Engine { rt, factory }
    })
}

/// Where the call's voice comes from.
#[derive(Clone, Debug)]
pub enum Source {
    /// The system's default microphone (the platform ADM, with AEC/NS/AGC), and the others played on its default output.
    Device,
    /// A 16-bit PCM WAV, looped (scripted runs: `DECO_CALL_AUDIO`); nothing played.
    File(std::path::PathBuf),
    /// Silence (a scripted run without a file); nothing played.
    Silence,
}

/// The engine for each call: the real devices, unless the run is scripted (never the real mic in an automated run).
pub fn new_media(scripted: bool) -> NewMedia {
    let source = match std::env::var_os("DECO_CALL_AUDIO") {
        Some(f) if scripted => Source::File(f.into()),
        _ if scripted => Source::Silence,
        _ => Source::Device,
    };
    Box::new(move || Box::new(Rtc::new(source.clone())))
}

pub struct Rtc {
    source: Source,
    pc: Option<PeerConnection>,
    track: Option<RtcAudioTrack>,
    mic: Option<RtpTransceiver>,
    /// The file/silence pump (scripted runs).
    pump: Option<tokio::task::JoinHandle<()>>,
    /// The screen watched: its decoder.
    video: Option<tokio::task::JoinHandle<()>>,
    /// My shared screen.
    out: Option<Outgoing>,
    /// The hub's events (a capture that ended).
    on: Option<Arc<dyn Fn(Ev) + Send + Sync>>,
    /// The platform ADM is held by this call (released on close).
    adm: bool,
}

/// My shared screen: the source its capture thread feeds (stopped by `stop`), and its transceiver once pushed.
struct Outgoing {
    source: NativeVideoSource,
    stop: Arc<AtomicBool>,
    sender: Option<RtpTransceiver>,
}

impl Rtc {
    pub fn new(source: Source) -> Self {
        Self { source, pc: None, track: None, mic: None, pump: None, video: None, out: None, on: None, adm: false }
    }

    fn pc(&self) -> Result<&PeerConnection> {
        self.pc.as_ref().ok_or_else(|| anyhow!("no connection"))
    }
}

impl Media for Rtc {
    fn open_mic(&mut self) -> std::result::Result<(), MicDenied> {
        let e = engine();
        let track = match &self.source {
            Source::Device => {
                mic_permission().map_err(MicDenied)?;
                if !e.factory.acquire_platform_adm() {
                    return Err(MicDenied("o dispositivo de áudio não abriu".into()));
                }
                self.adm = true;
                if e.factory.recording_devices() <= 0 {
                    return Err(MicDenied("nenhum microfone".into()));
                }
                e.factory.set_adm_recording_enabled(true);
                e.factory.set_adm_playout_enabled(true);
                e.factory.create_device_audio_track("mic")
            }
            src => {
                let (rate, pcm) = match src {
                    Source::File(f) => read_wav(f).map_err(|e| MicDenied(format!("{}: {e:#}", f.display())))?,
                    _ => (RATE, vec![0i16; RATE as usize / 100]),
                };
                e.factory.set_adm_recording_enabled(false);
                let opts = AudioSourceOptions { echo_cancellation: false, noise_suppression: false, auto_gain_control: false };
                let source = NativeAudioSource::new(opts, rate, 1, 0);
                let feed = source.clone();
                let per = (rate / 100) as usize;
                self.pump = Some(e.rt.spawn(async move {
                    let mut tick = tokio::time::interval(Duration::from_millis(10));
                    let mut pos = 0;
                    loop {
                        tick.tick().await;
                        let chunk: Vec<i16> = (0..per).map(|i| pcm[(pos + i) % pcm.len()]).collect();
                        pos = (pos + per) % pcm.len();
                        let frame = AudioFrame { data: chunk.into(), sample_rate: rate, num_channels: 1, samples_per_channel: per as u32 };
                        if feed.capture_frame(&frame).await.is_err() {
                            return;
                        }
                    }
                }));
                e.factory.create_audio_track("mic", source)
            }
        };
        self.track = Some(track);
        Ok(())
    }

    fn connect(&mut self, on: Box<dyn Fn(Ev) + Send + Sync>) -> Result<()> {
        let mut config = RtcConfiguration::default();
        config.ice_servers = vec![IceServer { urls: vec![STUN.into()], username: String::new(), password: String::new() }];
        let pc = engine().factory.create_peer_connection(config).context("PeerConnection")?;
        let on: Arc<dyn Fn(Ev) + Send + Sync> = Arc::from(on);
        self.on = Some(on.clone());
        let state = on.clone();
        pc.on_connection_state_change(Some(Box::new(move |s| match s {
            PeerConnectionState::Connected => state(Ev::Link(Link::Up)),
            PeerConnectionState::Disconnected => state(Ev::Link(Link::Down)),
            PeerConnectionState::Failed => state(Ev::Link(Link::Failed)),
            _ => {}
        })));
        pc.on_track(Some(Box::new(move |t: libwebrtc::peer_connection::TrackEvent| {
            if let Some(mid) = t.transceiver.mid() {
                on(Ev::Track(mid));
            }
        })));
        self.pc = Some(pc);
        Ok(())
    }

    fn push_mic(&mut self, muted: bool) -> Result<(String, String)> {
        let track = self.track.clone().ok_or_else(|| anyhow!("no microphone"))?;
        track.set_enabled(!muted);
        let pc = self.pc()?.clone();
        let init = RtpTransceiverInit { direction: RtpTransceiverDirection::SendOnly, stream_ids: vec!["mic".into()], send_encodings: vec![] };
        let t = pc.add_transceiver(MediaStreamTrack::Audio(track), init).context("addTransceiver")?;
        let rt = &engine().rt;
        let offer = rt.block_on(pc.create_offer(OfferOptions::default())).context("createOffer")?;
        rt.block_on(pc.set_local_description(offer.clone())).context("setLocalDescription")?;
        let mid = t.mid().unwrap_or_default();
        self.mic = Some(t);
        Ok((mid, offer.to_string()))
    }

    fn remote(&mut self, kind: &str, sdp: &str) -> Result<()> {
        let kind: SdpType = kind.parse().map_err(|e: &str| anyhow!("{e}: {kind}"))?;
        let desc = SessionDescription::parse(sdp, kind).map_err(|e| anyhow!("{e}"))?;
        engine().rt.block_on(self.pc()?.set_remote_description(desc)).context("setRemoteDescription")?;
        Ok(())
    }

    fn answer(&mut self) -> Result<String> {
        let pc = self.pc()?.clone();
        let rt = &engine().rt;
        let answer = rt.block_on(pc.create_answer(AnswerOptions::default())).context("createAnswer")?;
        rt.block_on(pc.set_local_description(answer.clone())).context("setLocalDescription")?;
        Ok(answer.to_string())
    }

    fn limit_mic(&mut self, max_bps: u64) {
        let Some(t) = &self.mic else { return };
        let sender = t.sender();
        let mut p = sender.parameters();
        if let Some(e) = p.encodings.first_mut() {
            e.max_bitrate = Some(max_bps);
            // a sender that refuses it sends at its own rate (the web's catch)
            let _ = sender.set_parameters(p);
        }
    }

    fn mute(&mut self, muted: bool) {
        if let Some(t) = &self.track {
            t.set_enabled(!muted);
        }
    }

    fn stats(&mut self) -> Stats {
        let Some(pc) = self.pc.clone() else { return Stats::default() };
        let got = engine().rt.block_on(async { tokio::time::timeout(Duration::from_secs(2), pc.get_stats()).await });
        let mut s = Stats::default();
        let shared = self.out.as_ref().and_then(|o| o.sender.as_ref()).and_then(|t| t.mid());
        for st in got.ok().and_then(Result::ok).unwrap_or_default() {
            match st {
                RtcStats::InboundRtp(i) => {
                    // the budget counts every byte received, a screen's too (session.ts reportUsage)
                    s.received += i.inbound.bytes_received;
                    if i.stream.kind == "audio" {
                        s.inbound.push(Inbound { mid: i.inbound.mid.clone(), email: String::new(), bytes: i.inbound.bytes_received, packets: i.received.packets_received, level: i.inbound.audio_level });
                    }
                }
                RtcStats::OutboundRtp(o) if shared.as_deref() == Some(o.outbound.mid.as_str()) => s.screen_sent += o.sent.bytes_sent,
                _ => {}
            }
        }
        s
    }

    fn open_screen(&mut self, what: &Share) -> std::result::Result<(), ShareRefused> {
        self.stop_screen();
        // never a real screen in a scripted run
        let what = if matches!(self.source, Source::Device) { what.clone() } else { Share::Synthetic };
        if what != Share::Synthetic {
            screen_permission();
        }
        // its black keepalive is a tokio task: made inside the engine's runtime
        let source = {
            let _rt = engine().rt.enter();
            NativeVideoSource::new(VideoResolution { width: MAX_W as u32, height: MAX_H as u32 }, true)
        };
        let stop = Arc::new(AtomicBool::new(false));
        let (first, came) = std::sync::mpsc::channel();
        let (feed, halt, on) = (source.clone(), stop.clone(), self.on.clone());
        std::thread::Builder::new().name("call-screen".into()).spawn(move || capture(what, feed, halt, first, on)).map_err(|e| ShareRefused(format!("thread: {e}")))?;
        // the system's picker waits for the person
        match came.recv_timeout(Duration::from_secs(120)) {
            Ok(Ok(())) => {
                self.out = Some(Outgoing { source, stop, sender: None });
                Ok(())
            }
            Ok(Err(why)) => {
                stop.store(true, Ordering::SeqCst);
                Err(ShareRefused(why))
            }
            Err(_) => {
                stop.store(true, Ordering::SeqCst);
                Err(ShareRefused("TIMEOUT: no screen frame in 2 minutes".into()))
            }
        }
    }

    fn push_screen(&mut self) -> Result<(String, String)> {
        let pc = self.pc()?.clone();
        let out = self.out.as_mut().ok_or_else(|| anyhow!("no screen"))?;
        let track = engine().factory.create_video_track("screen", out.source.clone());
        let init = RtpTransceiverInit { direction: RtpTransceiverDirection::SendOnly, stream_ids: vec!["screen".into()], send_encodings: vec![] };
        let t = pc.add_transceiver(MediaStreamTrack::Video(track), init).context("addTransceiver")?;
        let rt = &engine().rt;
        let offer = rt.block_on(pc.create_offer(OfferOptions::default())).context("createOffer")?;
        rt.block_on(pc.set_local_description(offer.clone())).context("setLocalDescription")?;
        let mid = t.mid().unwrap_or_default();
        out.sender = Some(t);
        Ok((mid, offer.to_string()))
    }

    fn rollback(&mut self) -> Result<()> {
        let desc = SessionDescription::parse("", SdpType::Rollback).map_err(|e| anyhow!("{e}"))?;
        engine().rt.block_on(self.pc()?.set_local_description(desc)).context("rollback")?;
        Ok(())
    }

    fn limit_screen(&mut self, max_bps: u64) {
        let Some(t) = self.out.as_ref().and_then(|o| o.sender.as_ref()) else { return };
        let sender = t.sender();
        let mut p = sender.parameters();
        if let Some(e) = p.encodings.first_mut() {
            e.max_bitrate = Some(max_bps);
            e.max_framerate = Some(30.0);
            // with little bandwidth a screen keeps its sharpness (text), not its motion
            p.set_degradation_preference(DegradationPreference::MaintainResolution);
            let _ = sender.set_parameters(p);
        }
    }

    fn stop_screen(&mut self) {
        if let Some(o) = self.out.take() {
            // the thread ends within a frame; not joined (a capturer stuck in the system must not hold the call)
            o.stop.store(true, Ordering::SeqCst);
            if let Some(t) = o.sender {
                let _ = t.sender().set_track(None);
            }
        }
    }

    fn watch(&mut self, mid: &str, sink: FrameSink) -> Result<()> {
        self.unwatch();
        let t = self.pc()?.transceivers().into_iter().find(|t| t.mid().as_deref() == Some(mid)).ok_or_else(|| anyhow!("no transceiver {mid}"))?;
        let Some(MediaStreamTrack::Video(track)) = t.receiver().track() else { return Err(anyhow!("{mid} carries no video")) };
        let mid = mid.to_string();
        self.video = Some(engine().rt.spawn(async move {
            let mut frames = NativeVideoStream::new(track);
            while let Some(f) = frames.next().await {
                let (w, h) = (f.buffer.width(), f.buffer.height());
                if w == 0 || h == 0 {
                    continue;
                }
                // libyuv's ABGR is R, G, B, A in memory: egui's RGBA
                let mut rgba = vec![0u8; w as usize * h as usize * 4];
                f.buffer.to_argb(VideoFormatType::ABGR, &mut rgba, w * 4, w as i32, h as i32);
                sink(Frame { mid: mid.clone(), size: [w as usize, h as usize], rgba });
            }
        }));
        Ok(())
    }

    fn unwatch(&mut self) {
        if let Some(v) = self.video.take() {
            v.abort();
        }
    }

    fn close(&mut self) {
        if let Some(p) = self.pump.take() {
            p.abort();
        }
        self.unwatch();
        self.stop_screen();
        if let Some(pc) = self.pc.take() {
            pc.close();
        }
        self.mic = None;
        self.track = None;
        if std::mem::take(&mut self.adm) {
            let f = &engine().factory;
            f.set_adm_recording_enabled(false);
            f.release_platform_adm();
        }
    }
}

impl Drop for Rtc {
    fn drop(&mut self) {
        self.close();
    }
}

/// The microphone's permission (macOS TCC: AVCaptureDevice). Not asked yet: asked now (the system's prompt, with
/// Info.plist's NSMicrophoneUsageDescription), waiting up to 2 minutes for the answer. Denied or restricted: Err, and
/// the UI says where to allow it. Windows and Linux ask nothing per app (Windows' privacy switch shows as no device).
#[cfg(target_os = "macos")]
fn mic_permission() -> std::result::Result<(), String> {
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, Bool};
    use objc2_foundation::NSString;
    #[link(name = "AVFoundation", kind = "framework")]
    unsafe extern "C" {
        static AVMediaTypeAudio: &'static NSString;
    }
    let cls = AnyClass::get(c"AVCaptureDevice").ok_or("AVFoundation indisponível")?;
    // AVAuthorizationStatus: 0 not determined, 1 restricted, 2 denied, 3 authorized
    let status: isize = unsafe { msg_send![cls, authorizationStatusForMediaType: AVMediaTypeAudio] };
    match status {
        3 => Ok(()),
        0 => {
            let (tx, rx) = std::sync::mpsc::channel();
            let block = block2::RcBlock::new(move |granted: Bool| {
                let _ = tx.send(granted.as_bool());
            });
            let _: () = unsafe { msg_send![cls, requestAccessForMediaType: AVMediaTypeAudio, completionHandler: &*block] };
            match rx.recv_timeout(Duration::from_secs(120)) {
                Ok(true) => Ok(()),
                Ok(false) => Err("acesso ao microfone negado".into()),
                Err(_) => Err("TIMEOUT: sem resposta ao pedido do microfone".into()),
            }
        }
        _ => Err("acesso ao microfone negado nos Ajustes do Sistema".into()),
    }
}

#[cfg(not(target_os = "macos"))]
fn mic_permission() -> std::result::Result<(), String> {
    Ok(())
}

/// The most a shared screen sends (session.ts SCREEN_LIMITS: 1080p, 30 frames a second).
const MAX_W: i32 = 1920;
const MAX_H: i32 = 1080;
const FRAME_EVERY: Duration = Duration::from_millis(33);

/// `w` × `h` fitted in 1920 × 1080, even sides (I420's chroma).
fn fit(w: i32, h: i32) -> (i32, i32) {
    let k = (MAX_W as f64 / w as f64).min(MAX_H as f64 / h as f64).min(1.0);
    let even = |x: f64| ((x as i32) & !1).max(2);
    (even(w as f64 * k), even(h as f64 * k))
}

/// What can be shared: on macOS the system's picker (ScreenCaptureKit lists nothing to an app); elsewhere each screen,
/// then each window with a title, and the system's picker where neither is listed (Wayland's portal).
pub fn share_sources() -> Vec<ShareSource> {
    if cfg!(target_os = "macos") {
        return vec![ShareSource { share: Share::Picker, title: String::new() }];
    }
    let list = |kind, share: fn(u64) -> Share| -> Vec<ShareSource> {
        DesktopCapturer::new(DesktopCapturerOptions::new(kind)).map(|c| c.get_source_list().into_iter().map(|s| ShareSource { share: share(s.id()), title: s.title() }).collect()).unwrap_or_default()
    };
    let mut out = list(DesktopCaptureSourceType::Screen, Share::Screen);
    out.extend(list(DesktopCaptureSourceType::Window, Share::Window).into_iter().filter(|s| !s.title.trim().is_empty()));
    if out.is_empty() && cfg!(target_os = "linux") {
        out.push(ShareSource { share: Share::Picker, title: String::new() });
    }
    out
}

/// The capture thread of a share: frames into `feed` until `stop`; the first one (or why there is none) on `first`;
/// a capture that ends by itself tells the hub (`Ev::ShareEnded`).
fn capture(what: Share, feed: NativeVideoSource, stop: Arc<AtomicBool>, first: std::sync::mpsc::Sender<std::result::Result<(), String>>, on: Option<Arc<dyn Fn(Ev) + Send + Sync>>) {
    if what == Share::Synthetic {
        let _ = first.send(Ok(()));
        let mut n = 0usize;
        while !stop.load(Ordering::SeqCst) {
            let mut frame = VideoFrame { rotation: VideoRotation::VideoRotation0, timestamp_us: 0, frame_metadata: None, buffer: I420Buffer::new(1280, 720) };
            let (sy, _, _) = frame.buffer.strides();
            let (y, u, v) = frame.buffer.data_mut();
            // a light grey picture with a dark bar that moves: it changes, so it is never idle
            y.fill(200);
            u.fill(128);
            v.fill(128);
            let x0 = (n * 8) % 1200;
            for row in y.chunks_mut(sy as usize) {
                row[x0..x0 + 80].fill(40);
            }
            feed.capture_frame(&frame);
            n += 1;
            std::thread::sleep(FRAME_EVERY);
        }
        return;
    }
    let (kind, id) = match what {
        Share::Screen(id) => (DesktopCaptureSourceType::Screen, Some(id)),
        Share::Window(id) => (DesktopCaptureSourceType::Window, Some(id)),
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        _ => (DesktopCaptureSourceType::Generic, None),
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        _ => (DesktopCaptureSourceType::Screen, None),
    };
    let mut opts = DesktopCapturerOptions::new(kind);
    opts.set_include_cursor(true);
    let Some(mut capturer) = DesktopCapturer::new(opts) else {
        let _ = first.send(Err("no screen capturer on this system".into()));
        return;
    };
    let source = match id {
        Some(id) => match capturer.get_source_list().into_iter().find(|s| s.id() == id) {
            Some(s) => Some(s),
            None => {
                let _ = first.send(Err(format!("source {id} is gone")));
                return;
            }
        },
        None => None,
    };
    let failed = Arc::new(AtomicBool::new(false));
    let fail = failed.clone();
    let mut first = Some(first);
    capturer.start_capture(source, move |r: std::result::Result<DesktopFrame, CaptureError>| match r {
        Ok(f) => {
            let (w, h) = (f.width(), f.height());
            if w < 2 || h < 2 {
                return;
            }
            let mut i420 = I420Buffer::new(w as u32, h as u32);
            let (sy, su, sv) = i420.strides();
            let (y, u, v) = i420.data_mut();
            yuv_helper::argb_to_i420(f.data(), f.stride(), y, sy, u, su, v, sv, w, h);
            let (tw, th) = fit(w, h);
            let buffer = if (tw, th) == (w, h) { i420 } else { i420.scale(tw, th) };
            feed.capture_frame(&VideoFrame { rotation: VideoRotation::VideoRotation0, timestamp_us: 0, frame_metadata: None, buffer });
            if let Some(tx) = first.take() {
                let _ = tx.send(Ok(()));
            }
        }
        Err(CaptureError::Temporary) => {}
        Err(CaptureError::Permanent) => {
            fail.store(true, Ordering::SeqCst);
            if let Some(tx) = first.take() {
                let _ = tx.send(Err("the screen can't be captured (permission, or the picker closed)".into()));
            }
        }
    });
    while !stop.load(Ordering::SeqCst) && !failed.load(Ordering::SeqCst) {
        capturer.capture_frame();
        std::thread::sleep(FRAME_EVERY);
    }
    if failed.load(Ordering::SeqCst) && !stop.load(Ordering::SeqCst)
        && let Some(on) = on
    {
        on(Ev::ShareEnded);
    }
}

/// The Screen Recording permission (macOS TCC): not given yet, the system is asked (its prompt points to System
/// Settings; it counts only after the app restarts). Nothing is decided here: a capture without it fails, and the UI
/// says where to allow it. Windows and Linux ask nothing per app.
#[cfg(target_os = "macos")]
fn screen_permission() {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGPreflightScreenCaptureAccess() -> bool;
        fn CGRequestScreenCaptureAccess() -> bool;
    }
    if !unsafe { CGPreflightScreenCaptureAccess() } {
        let asked = unsafe { CGRequestScreenCaptureAccess() };
        eprintln!("call: Screen Recording permission asked: {asked}");
    }
}

#[cfg(not(target_os = "macos"))]
fn screen_permission() {}

/// 16-bit PCM WAV → (sample rate, mono samples). Enough for a test file; anything else is refused.
pub fn read_wav(path: &std::path::Path) -> Result<(u32, Vec<i16>)> {
    let b = std::fs::read(path)?;
    anyhow::ensure!(b.len() > 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WAVE", "not a WAV");
    let (mut i, mut fmt, mut data) = (12, None, None);
    while i + 8 <= b.len() {
        let len = u32::from_le_bytes(b[i + 4..i + 8].try_into()?) as usize;
        let body = &b[i + 8..(i + 8 + len).min(b.len())];
        match &b[i..i + 4] {
            b"fmt " => fmt = Some(body),
            b"data" => data = Some(body),
            _ => {}
        }
        i += 8 + len + (len & 1);
    }
    let fmt = fmt.ok_or_else(|| anyhow!("WAV without fmt"))?;
    anyhow::ensure!(fmt.len() >= 16, "WAV fmt too short");
    let (format, channels) = (u16::from_le_bytes([fmt[0], fmt[1]]), u16::from_le_bytes([fmt[2], fmt[3]]) as usize);
    let rate = u32::from_le_bytes(fmt[4..8].try_into()?);
    let bits = u16::from_le_bytes([fmt[14], fmt[15]]);
    anyhow::ensure!(format == 1 && bits == 16 && channels >= 1 && rate >= 8000, "only 16-bit PCM WAV");
    let pcm: Vec<i16> = data.ok_or_else(|| anyhow!("WAV without data"))?.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
    let mono: Vec<i16> = pcm.chunks_exact(channels).map(|f| (f.iter().map(|&s| s as i32).sum::<i32>() / channels as i32) as i16).collect();
    anyhow::ensure!(mono.len() >= (rate / 100) as usize, "WAV shorter than 10 ms");
    Ok((rate, mono))
}

/// `deco-chat-desktop call-engine`: builds the PeerConnection session.ts builds and prints its offer's audio lines (no
/// network, no device): the engine is in the binary and works.
pub fn engine_check() -> Result<()> {
    let mut m = Rtc::new(Source::Silence);
    m.open_mic().map_err(|e| anyhow!(e.0))?;
    m.connect(Box::new(|_| {}))?;
    let (mid, offer) = m.push_mic(false)?;
    println!("mic mid {mid}");
    for line in offer.lines().filter(|l| l.starts_with("m=audio") || l.contains("opus")) {
        println!("{line}");
    }
    m.close();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_test_wav() {
        let dir = std::env::temp_dir().join(format!("deco-call-wav-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("t.wav");
        let pcm: Vec<u8> = (0..1600i16).flat_map(|i| [i, -i]).flat_map(|s| s.to_le_bytes()).collect();
        let mut w = vec![];
        w.extend(b"RIFF");
        w.extend(((36 + pcm.len()) as u32).to_le_bytes());
        w.extend(b"WAVEfmt ");
        w.extend(16u32.to_le_bytes());
        w.extend(1u16.to_le_bytes());
        w.extend(2u16.to_le_bytes());
        w.extend(16000u32.to_le_bytes());
        w.extend((16000u32 * 4).to_le_bytes());
        w.extend(4u16.to_le_bytes());
        w.extend(16u16.to_le_bytes());
        w.extend(b"data");
        w.extend((pcm.len() as u32).to_le_bytes());
        w.extend(&pcm);
        std::fs::write(&f, &w).unwrap();
        let (rate, mono) = read_wav(&f).unwrap();
        assert_eq!((rate, mono.len()), (16000, 1600));
        assert!(mono.iter().all(|&s| s == 0), "stereo folded to mono");
        std::fs::write(&f, b"RIFF....WAVEjunk").unwrap();
        assert!(read_wav(&f).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Two engines in this process, offer and answer handed over in memory as the SFU would: the file source's audio
    /// is received (libwebrtc's synthetic device, no microphone, no speaker).
    #[test]
    fn the_engine_carries_a_file_source_s_voice() {
        let mut a = Rtc::new(Source::Silence);
        a.open_mic().unwrap();
        a.connect(Box::new(|_| {})).unwrap();
        // a tone for A instead of the silence: B must hear something
        let e = engine();
        let source = NativeAudioSource::new(AudioSourceOptions::default(), RATE, 1, 0);
        let feed = source.clone();
        let pump = e.rt.spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_millis(10));
            let mut n = 0u64;
            loop {
                tick.tick().await;
                let chunk: Vec<i16> = (0..480).map(|i| (((n * 480 + i) as f32 * 2.0 * std::f32::consts::PI * 440.0 / RATE as f32).sin() * 9000.0) as i16).collect();
                n += 1;
                let frame = AudioFrame { data: chunk.into(), sample_rate: RATE, num_channels: 1, samples_per_channel: 480 };
                let _ = feed.capture_frame(&frame).await;
            }
        });
        a.track = Some(e.factory.create_audio_track("mic", source));
        let (_, offer) = a.push_mic(false).unwrap();
        let mut b = Rtc::new(Source::Silence);
        b.connect(Box::new(|_| {})).unwrap();
        b.remote("offer", &offer).unwrap();
        let answer = b.answer().unwrap();
        a.remote("answer", &super::super::with_dtx(&answer)).unwrap();
        a.limit_mic(32_000);
        let heard = exchange(a.pc.clone().unwrap(), b.pc.clone().unwrap(), 20, || b.stats().inbound.iter().any(|i| i.packets >= 50 && i.level > 0.01));
        if !heard {
            eprintln!("TIMEOUT: no audio at B: {:?}", b.stats());
        }
        pump.abort();
        a.close();
        b.close();
        assert!(heard);
    }

    /// Host candidates are in neither SDP (no trickle here): hands them over between the two connections until `done`
    /// (polled every 200 ms), for `secs` at most.
    fn exchange(pa: PeerConnection, pb: PeerConnection, secs: u64, mut done: impl FnMut() -> bool) -> bool {
        let e = engine();
        let (ta, tb) = (Arc::new(std::sync::Mutex::new(vec![])), Arc::new(std::sync::Mutex::new(vec![])));
        let (ca, cb) = (ta.clone(), tb.clone());
        pa.on_ice_candidate(Some(Box::new(move |c| ca.lock().unwrap().push(c))));
        pb.on_ice_candidate(Some(Box::new(move |c| cb.lock().unwrap().push(c))));
        let end = std::time::Instant::now() + Duration::from_secs(secs);
        loop {
            for c in std::mem::take(&mut *ta.lock().unwrap()) {
                let _ = e.rt.block_on(pb.add_ice_candidate(c));
            }
            for c in std::mem::take(&mut *tb.lock().unwrap()) {
                let _ = e.rt.block_on(pa.add_ice_candidate(c));
            }
            if done() {
                return true;
            }
            if std::time::Instant::now() > end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// A scripted run's shared screen (the moving test picture: never a real screen) sent by one engine is decoded by
    /// the other (offer and answer handed over in memory, as the SFU would): `watch` gives RGBA frames of it, and the
    /// sender counts the screen's bytes.
    #[test]
    fn the_engine_shares_and_decodes_a_screen() {
        let mut a = Rtc::new(Source::Silence);
        a.connect(Box::new(|_| {})).unwrap();
        a.open_screen(&Share::Screen(1)).unwrap();
        let (mid, offer) = a.push_screen().unwrap();
        let mut b = Rtc::new(Source::Silence);
        b.connect(Box::new(|_| {})).unwrap();
        b.remote("offer", &offer).unwrap();
        let answer = b.answer().unwrap();
        a.remote("answer", &answer).unwrap();
        a.limit_screen(2_500_000);
        let got: Arc<std::sync::Mutex<Option<Frame>>> = Arc::new(std::sync::Mutex::new(None));
        let g = got.clone();
        b.watch(&mid, Arc::new(move |f: Frame| *g.lock().unwrap() = Some(f))).unwrap();
        // the source's first frames may be black (its keepalive before the first capture): wait for the grey
        let grey = |f: &Frame| {
            let [fw, fh] = f.size;
            let px = &f.rgba[(fh / 2 * fw + fw / 2) * 4..][..4];
            f.rgba.len() == fw * fh * 4 && px[..3].iter().all(|&c| (170..=250).contains(&c)) && px[3] == 255
        };
        let seen = exchange(a.pc.clone().unwrap(), b.pc.clone().unwrap(), 20, || got.lock().unwrap().as_ref().is_some_and(grey));
        let sent = a.stats().screen_sent;
        a.stop_screen();
        a.close();
        b.close();
        let last = got.lock().unwrap().take();
        assert!(seen, "TIMEOUT: no grey frame decoded at B: {:?}", last.as_ref().map(|f| (f.size, f.rgba.get(..4).map(<[u8]>::to_vec))));
        assert_eq!(last.unwrap().mid, mid);
        assert!(sent > 0, "the screen's own bytes are counted");
        assert_eq!(fit(5120, 2880), (1920, 1080));
        assert_eq!(fit(1280, 801), (1280, 800));
        assert_eq!(fit(3000, 1000), (1920, 640));
    }
}
