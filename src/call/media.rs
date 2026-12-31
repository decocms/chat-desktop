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

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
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

use super::{AudioDevice, AudioDevices};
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
    /// The microphone and the output chosen ("" = the system's), and what the ADM uses now.
    want: (String, String),
    used: Option<(String, String)>,
}

/// My shared screen: the source its capture thread feeds (stopped by `stop`), and its transceiver once pushed.
struct Outgoing {
    source: NativeVideoSource,
    stop: Arc<AtomicBool>,
    sender: Option<RtpTransceiver>,
}

impl Rtc {
    pub fn new(source: Source) -> Self {
        Self { source, pc: None, track: None, mic: None, pump: None, video: None, out: None, on: None, adm: false, want: Default::default(), used: None }
    }

    /// The devices chosen, on the open ADM: one that is recording or playing stops, changes and starts again.
    fn apply_devices(&mut self) {
        if !self.adm || self.used.as_ref() == Some(&self.want) {
            return;
        }
        let f = &engine().factory;
        let (mic, speaker) = self.want.clone();
        let was = self.used.replace(self.want.clone()).unwrap_or_default();
        if was.0 != mic {
            let on = f.recording_is_initialized();
            if on {
                f.stop_recording();
            }
            // the system's: the ADM's first (its default); a device unplugged since: the system's too
            if mic.is_empty() || !f.set_recording_device_by_guid(&mic) {
                f.set_recording_device(0);
            }
            if on {
                f.init_recording();
                f.start_recording();
            }
        }
        if was.1 != speaker {
            let on = f.playout_is_initialized();
            if on {
                f.stop_playout();
            }
            if speaker.is_empty() || !f.set_playout_device_by_guid(&speaker) {
                f.set_playout_device(0);
            }
            if on {
                f.init_playout();
                f.start_playout();
            }
        }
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
                self.apply_devices();
                e.factory.set_adm_recording_enabled(true);
                e.factory.set_adm_playout_enabled(true);
                e.factory.create_device_audio_track("mic")
            }
            src => {
                e.factory.set_adm_recording_enabled(false);
                let (track, pump) = file_track(src, "mic").map_err(MicDenied)?;
                self.pump = Some(pump);
                track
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
                // my microphone (the device track's source): its level for the speaking mark and the meter
                RtcStats::MediaSource(m) if m.source.kind == "audio" => s.mic_level = s.mic_level.max(m.audio.audio_level),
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
        match came.recv_timeout(Duration::from_secs(90)) {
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
                Err(ShareRefused("TIMEOUT: no screen frame in 90 s".into()))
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
            // the thread ends within a frame; not joined (a capturer stuck in the system must not hold the call). The
            // sender keeps its track, which gets no more frames (the web's track.stop()); the SFU closes the mid. Not
            // set_track(None): webrtc-sys 0.3.55 dereferences the null track.
            o.stop.store(true, Ordering::SeqCst);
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

    fn silence(&mut self, mid: &str, on: bool) {
        let Ok(pc) = self.pc() else { return };
        if let Some(t) = pc.transceivers().into_iter().find(|t| t.mid().as_deref() == Some(mid))
            && let Some(MediaStreamTrack::Audio(track)) = t.receiver().track()
        {
            // a disabled remote audio track plays at volume 0 (AudioRtpReceiver)
            track.set_enabled(!on);
        }
    }

    fn use_devices(&mut self, mic: &str, speaker: &str) {
        if matches!(self.source, Source::Device) {
            self.want = (mic.to_string(), speaker.to_string());
            self.apply_devices();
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
        self.used = None;
        if std::mem::take(&mut self.adm) {
            release_adm();
        }
    }
}

/// One holder of the platform ADM lets it go; the microphone stops only when nobody holds it (a dictation can outlive
/// the call, and the call a dictation).
fn release_adm() {
    let f = &engine().factory;
    f.release_platform_adm();
    if f.platform_adm_ref_count() <= 0 {
        f.set_adm_recording_enabled(false);
    }
}

/// A scripted voice: the WAV (looped) or silence, pushed through a `NativeAudioSource` every 10 ms on the engine's
/// runtime (the pump, aborted by the caller).
fn file_track(src: &Source, label: &str) -> std::result::Result<(RtcAudioTrack, tokio::task::JoinHandle<()>), String> {
    let e = engine();
    let (rate, pcm) = match src {
        Source::File(f) => read_wav(f).map_err(|e| format!("{}: {e:#}", f.display()))?,
        _ => (RATE, vec![0i16; RATE as usize / 100]),
    };
    let opts = AudioSourceOptions { echo_cancellation: false, noise_suppression: false, auto_gain_control: false };
    let source = NativeAudioSource::new(opts, rate, 1, 0);
    let feed = source.clone();
    let per = (rate / 100) as usize;
    let pump = e.rt.spawn(async move {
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
    });
    Ok((e.factory.create_audio_track(label, source), pump))
}

/// Why dictation's microphone gave nothing.
#[derive(Debug)]
pub enum DictationError {
    /// Refused (macOS permission) or no input device: "Sem acesso ao microfone.".
    Denied(String),
    /// The engine, or past `max` samples: "Não deu para ditar.".
    Failed(String),
}

/// Dictation's microphone (dictation.rs): the calls' own device track (the platform ADM, AEC/NS/AGC, the macOS
/// permission; scripted runs: `DECO_CALL_AUDIO` or silence, never the real mic) sent through two PeerConnections in
/// this process (Opus over host candidates, no server: examples/call_loopback.rs), and the receiving side's PCM read at
/// 16 kHz mono (`NativeAudioStream`): libwebrtc hands the device's audio only to a send stream. The received track is
/// off (volume 0: the sink still gets the audio, before the mix's gain), so nothing is played, also during a call; with
/// no call the ADM's playout stays off. `opened` is called with the first audio, `hear` with each chunk as it comes
/// (macOS's live recognizer, speech_mac.rs: the same microphone). `ctl`: 0 records, 1 stops and returns the samples, 2
/// drops them (`Ok(None)`). Blocks the calling thread.
pub fn dictation_capture(
    scripted: bool,
    ctl: &AtomicU8,
    max: usize,
    opened: &dyn Fn(),
    hear: &mut dyn FnMut(&[i16]),
) -> std::result::Result<Option<Vec<i16>>, DictationError> {
    use libwebrtc::audio_stream::native::NativeAudioStream;
    use libwebrtc::peer_connection::TrackEvent;
    let e = engine();
    let source = match std::env::var_os("DECO_CALL_AUDIO") {
        Some(f) if scripted => Source::File(f.into()),
        _ if scripted => Source::Silence,
        _ => Source::Device,
    };
    let mut adm = false;
    let mut pump = None;
    let track = match &source {
        Source::Device => {
            mic_permission().map_err(DictationError::Denied)?;
            let alone = e.factory.platform_adm_ref_count() <= 0;
            if !e.factory.acquire_platform_adm() {
                return Err(DictationError::Failed("o dispositivo de áudio não abriu".into()));
            }
            adm = true;
            if e.factory.recording_devices() <= 0 {
                release_adm();
                return Err(DictationError::Denied("nenhum microfone".into()));
            }
            if alone {
                e.factory.set_adm_playout_enabled(false); // no call: nothing to play
            }
            e.factory.set_adm_recording_enabled(true);
            e.factory.create_device_audio_track("dictation")
        }
        src => {
            let (track, p) = file_track(src, "dictation").map_err(DictationError::Failed)?;
            pump = Some(p);
            track
        }
    };
    let done = |pcs: &[&PeerConnection], pump: Option<tokio::task::JoinHandle<()>>| {
        for pc in pcs {
            pc.close();
        }
        if let Some(p) = pump {
            p.abort();
        }
        if adm {
            release_adm();
        }
    };
    let failed = |why: String| DictationError::Failed(why);
    let config = RtcConfiguration::default(); // host candidates only: both ends are this process
    let (a, b) = match (e.factory.create_peer_connection(config.clone()), e.factory.create_peer_connection(config)) {
        (Ok(a), Ok(b)) => (a, b),
        _ => {
            done(&[], pump);
            return Err(failed("PeerConnection".into()));
        }
    };
    let (pcm_tx, pcm_rx) = std::sync::mpsc::channel::<Vec<i16>>();
    let rt = e.rt.handle().clone();
    b.on_track(Some(Box::new(move |ev: TrackEvent| {
        if let MediaStreamTrack::Audio(t) = ev.track {
            t.set_enabled(false); // never played
            let tx = pcm_tx.clone();
            rt.spawn(async move {
                let mut stream = NativeAudioStream::new(t, crate::dictation::RATE as i32, 1);
                while let Some(f) = stream.next().await {
                    if tx.send(f.data.to_vec()).is_err() {
                        return;
                    }
                }
            });
        }
    })));
    // each side's candidates to the other, once both descriptions are set
    let trickle = |from: &PeerConnection| {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<IceCandidate>();
        from.on_ice_candidate(Some(Box::new(move |c: IceCandidate| {
            let _ = tx.send(c);
        })));
        rx
    };
    let (ca, cb) = (trickle(&a), trickle(&b));
    let negotiated = (|| -> Result<()> {
        let init = RtpTransceiverInit { direction: RtpTransceiverDirection::SendOnly, stream_ids: vec!["dictation".into()], send_encodings: vec![] };
        a.add_transceiver(MediaStreamTrack::Audio(track), init).context("addTransceiver")?;
        let offer = e.rt.block_on(a.create_offer(OfferOptions::default())).context("createOffer")?;
        e.rt.block_on(a.set_local_description(offer.clone())).context("a local")?;
        e.rt.block_on(b.set_remote_description(offer)).context("b remote")?;
        let answer = e.rt.block_on(b.create_answer(AnswerOptions::default())).context("createAnswer")?;
        e.rt.block_on(b.set_local_description(answer.clone())).context("b local")?;
        e.rt.block_on(a.set_remote_description(answer)).context("a remote")?;
        Ok(())
    })();
    if let Err(why) = negotiated {
        done(&[&a, &b], pump);
        return Err(failed(format!("{why:#}")));
    }
    for (mut rx, to) in [(ca, b.clone()), (cb, a.clone())] {
        e.rt.spawn(async move {
            while let Some(c) = rx.recv().await {
                let _ = to.add_ice_candidate(c).await;
            }
        });
    }
    let mut pcm: Vec<i16> = Vec::new();
    let mut heard = false;
    let mut stopped_at: Option<std::time::Instant> = None;
    loop {
        match ctl.load(Ordering::SeqCst) {
            2 => {
                done(&[&a, &b], pump);
                return Ok(None);
            }
            // after Parar de ditar, what is still in the pipe (Opus and the jitter buffer) for 200 ms
            1 if stopped_at.is_none() => stopped_at = Some(std::time::Instant::now()),
            _ => {}
        }
        if stopped_at.is_some_and(|t| t.elapsed() >= Duration::from_millis(200)) {
            done(&[&a, &b], pump);
            return Ok(Some(pcm));
        }
        match pcm_rx.recv_timeout(Duration::from_millis(20)) {
            Ok(chunk) => {
                if !heard {
                    heard = true;
                    opened();
                }
                if stopped_at.is_none() {
                    hear(&chunk);
                }
                pcm.extend_from_slice(&chunk);
                if pcm.len() > max {
                    done(&[&a, &b], pump);
                    return Err(failed("a gravação passou do limite da transcrição".into()));
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                done(&[&a, &b], pump);
                return Err(failed("o áudio parou".into()));
            }
        }
    }
}

impl Drop for Rtc {
    fn drop(&mut self) {
        self.close();
    }
}

/// The microphones and outputs of the platform's audio device (open while in a call; before, none), each once by
/// name. The system's own entry (macOS and Linux list it first as "default…"; Windows' "communications") is left out:
/// the menu has its own "Padrão do sistema" (devices.ts ALIASES).
pub fn audio_devices() -> AudioDevices {
    let f = &engine().factory;
    if !f.is_platform_adm_active() {
        return AudioDevices::default();
    }
    let list = |n: i16, name: &dyn Fn(u16) -> String, guid: &dyn Fn(u16) -> String| {
        let mut out: Vec<AudioDevice> = vec![];
        for i in 0..n.max(0) as u16 {
            let (label, guid) = (name(i), guid(i));
            // the name is the id kept (macOS's ids are CoreAudio numbers that change; a name is found again by
            // `set_*_by_guid`, which matches names too)
            let id = if label.is_empty() { guid.clone() } else { label.clone() };
            let alias = ["default", "communications"].contains(&guid.as_str()) || id.is_empty() || label.to_lowercase().starts_with("default");
            if !alias && !out.iter().any(|d| d.id == id) {
                out.push(AudioDevice { id, label });
            }
        }
        out
    };
    AudioDevices {
        inputs: list(f.recording_devices(), &|i| f.recording_device_name(i), &|i| f.recording_device_guid(i)),
        outputs: list(f.playout_devices(), &|i| f.playout_device_name(i), &|i| f.playout_device_guid(i)),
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
/// then each window with a title (Wayland lists nothing: its portal needs libwebrtc's glib loop, not built here).
pub fn share_sources() -> Vec<ShareSource> {
    if cfg!(target_os = "macos") {
        return vec![ShareSource { share: Share::Picker, title: String::new() }];
    }
    let list = |kind, share: fn(u64) -> Share| -> Vec<ShareSource> {
        DesktopCapturer::new(DesktopCapturerOptions::new(kind)).map(|c| c.get_source_list().into_iter().map(|s| ShareSource { share: share(s.id()), title: s.title() }).collect()).unwrap_or_default()
    };
    let mut out = list(DesktopCaptureSourceType::Screen, Share::Screen);
    out.extend(list(DesktopCaptureSourceType::Window, Share::Window).into_iter().filter(|s| !s.title.trim().is_empty()));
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
        #[cfg(target_os = "macos")]
        _ => (DesktopCaptureSourceType::Generic, None),
        #[cfg(not(target_os = "macos"))]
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

/// `deco-chat-desktop dictation-engine`: `dictation_capture` as a scripted run (DECO_CALL_AUDIO or silence) for 1.5 s.
/// Fails without audio, with less than a second of it, or (with a WAV) when what came out is silence.
pub fn dictation_check() -> Result<()> {
    let ctl = std::sync::Arc::new(AtomicU8::new(0));
    let stop = ctl.clone();
    let opened = std::sync::Arc::new(AtomicBool::new(false));
    let seen = opened.clone();
    let t0 = std::time::Instant::now();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1500));
        stop.store(1, Ordering::SeqCst);
    });
    let pcm = dictation_capture(true, &ctl, crate::dictation::SAMPLES_MAX, &move || seen.store(true, Ordering::SeqCst), &mut |_| {})
        .map_err(|e| anyhow!("{e:?}"))?
        .ok_or_else(|| anyhow!("no audio"))?;
    let rms = (pcm.iter().map(|&x| (x as f64 / 32768.0).powi(2)).sum::<f64>() / pcm.len().max(1) as f64).sqrt();
    let secs = pcm.len() as f64 / crate::dictation::RATE as f64;
    println!("dictation: opened={} samples={} ({secs:.2} s at 16 kHz) rms={rms:.3} in {:.1} s", opened.load(Ordering::SeqCst), pcm.len(), t0.elapsed().as_secs_f32());
    if !opened.load(Ordering::SeqCst) || secs < 1.0 {
        anyhow::bail!("TIMEOUT: less than a second of audio came out");
    }
    if std::env::var_os("DECO_CALL_AUDIO").is_some() && rms < 0.01 {
        anyhow::bail!("the WAV came out as silence");
    }
    let wav = crate::dictation::wav(&pcm, crate::dictation::RATE);
    println!("dictation: WAV {} bytes (server limit {})", wav.len(), crate::dictation::AUDIO_MAX);
    Ok(())
}
