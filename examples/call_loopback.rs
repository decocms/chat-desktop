//! Calls spike (phase 0): is LiveKit's `libwebrtc` crate (Google libwebrtc) a usable WebRTC engine for this app?
//!
//! Two PeerConnections in one process, connected by handing offer/answer/ICE candidates to each other in memory (no
//! server, no SFU). Peer A sends one Opus audio track; peer B receives it. Every 500 ms B's `inbound-rtp` stats are
//! printed (bytes, packets, audioLevel) with the RMS of the PCM B's sink decodes. Exit 0 once audio flowed; after
//! `--secs` without it, print TIMEOUT and exit 1.
//!
//! The source is a synthetic 440 Hz tone (default) or a 16-bit PCM WAV (`--wav <file>`), pushed through a
//! `NativeAudioSource`. The real microphone is used only with `--mic` (the platform ADM: CoreAudio, WASAPI,
//! Pulse/ALSA), never by default: scripted and CI runs stay on the synthetic ADM, which needs no audio device.
//!
//! `--apm` also checks the audio processing module (AEC3 + AGC + NS + high-pass), see `apm_check`.
//!
//! ```text
//! cargo run --release --features calls --example call_loopback -- [--secs 15] [--wav f.wav] [--mic] [--apm]
//! ```
//!
//! How to turn the APM on in the app:
//! - Microphone through the platform ADM (`--mic` here; phase 1's path): `acquire_platform_adm()`,
//!   `set_adm_recording_enabled(true)` and `create_device_audio_track()`. webrtc-sys creates that source with
//!   `AudioOptions {echo_cancellation, auto_gain_control, noise_suppression} = true`, and the factory is built with
//!   `BuiltinAudioProcessingBuilder`, so the mic goes through AEC3/AGC/NS like Chrome's; the far-end reference for
//!   AEC is what the same ADM plays (so playout must go through the ADM too: `set_adm_playout_enabled(true)`).
//! - Audio we capture ourselves (a `NativeAudioSource`): libwebrtc does not process it. Run it through
//!   `libwebrtc::native::apm::AudioProcessingModule` first (10 ms frames; what is played goes to
//!   `process_reverse_stream`), as `apm_check` does.

use std::f32::consts::PI;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use libwebrtc::audio_source::native::NativeAudioSource;
use libwebrtc::audio_stream::native::NativeAudioStream;
use libwebrtc::native::apm::AudioProcessingModule;
use libwebrtc::peer_connection_factory::native::PeerConnectionFactoryExt;
use libwebrtc::peer_connection::TrackEvent;
use libwebrtc::prelude::*;
use libwebrtc::stats::RtcStats;
use tokio::sync::mpsc;
use tokio_stream::StreamExt;

const RATE: u32 = 48_000;
const FRAME: usize = (RATE / 100) as usize; // 10 ms

struct Args {
    secs: u64,
    wav: Option<String>,
    mic: bool,
    apm: bool,
}

fn args() -> Args {
    let mut a = Args { secs: 15, wav: None, mic: false, apm: false };
    let mut it = std::env::args().skip(1);
    while let Some(x) = it.next() {
        match x.as_str() {
            "--secs" => a.secs = it.next().and_then(|v| v.parse().ok()).expect("--secs <n>"),
            "--wav" => a.wav = Some(it.next().expect("--wav <file>")),
            "--mic" => a.mic = true,
            "--apm" => a.apm = true,
            _ => {
                eprintln!("usage: call_loopback [--secs N] [--wav file.wav] [--mic] [--apm]");
                std::process::exit(2);
            }
        }
    }
    a
}

/// 16-bit PCM WAV → (sample rate, mono samples). Enough for a test file; anything else is refused.
fn read_wav(path: &str) -> (u32, Vec<i16>) {
    let b = std::fs::read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    assert!(b.len() > 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WAVE", "{path}: not a WAV");
    let (mut i, mut fmt, mut data) = (12, None, None);
    while i + 8 <= b.len() {
        let len = u32::from_le_bytes(b[i + 4..i + 8].try_into().unwrap()) as usize;
        let body = &b[i + 8..(i + 8 + len).min(b.len())];
        match &b[i..i + 4] {
            b"fmt " => fmt = Some(body),
            b"data" => data = Some(body),
            _ => {}
        }
        i += 8 + len + (len & 1);
    }
    let fmt = fmt.expect("WAV without fmt");
    let (format, channels) = (u16::from_le_bytes([fmt[0], fmt[1]]), u16::from_le_bytes([fmt[2], fmt[3]]) as usize);
    let rate = u32::from_le_bytes(fmt[4..8].try_into().unwrap());
    let bits = u16::from_le_bytes([fmt[14], fmt[15]]);
    assert!(format == 1 && bits == 16 && channels >= 1, "{path}: only 16-bit PCM WAV");
    let pcm: Vec<i16> = data.expect("WAV without data").chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
    let mono = pcm.chunks_exact(channels).map(|f| (f.iter().map(|&s| s as i32).sum::<i32>() / channels as i32) as i16).collect();
    (rate, mono)
}

fn rms(s: &[i16]) -> f64 {
    if s.is_empty() {
        return 0.0;
    }
    (s.iter().map(|&x| (x as f64 / 32768.0).powi(2)).sum::<f64>() / s.len() as f64).sqrt()
}

/// Wire one side's ICE candidates to the other: queued until the other side has its remote description.
fn trickle(from: &PeerConnection, name: &'static str) -> mpsc::UnboundedReceiver<IceCandidate> {
    let (tx, rx) = mpsc::unbounded_channel();
    from.on_ice_candidate(Some(Box::new(move |c: IceCandidate| {
        // Type and protocol only: CI logs are public, the addresses stay out of them.
        let sdp = c.candidate();
        let typ = sdp.split(" typ ").nth(1).and_then(|t| t.split(' ').next()).unwrap_or("?");
        let proto = sdp.split(' ').nth(2).unwrap_or("?");
        println!("ice {name}: {proto} {typ} candidate");
        let _ = tx.send(c);
    })));
    rx
}

fn forward(mut rx: mpsc::UnboundedReceiver<IceCandidate>, to: PeerConnection) {
    tokio::spawn(async move {
        while let Some(c) = rx.recv().await {
            if let Err(e) = to.add_ice_candidate(c).await {
                eprintln!("add_ice_candidate: {e}");
            }
        }
    });
}

/// AEC check without any device: a far-end signal (noise) goes to `process_reverse_stream` as if played on the
/// speaker; the near end is that signal 40 ms later at -6 dB (the echo) plus a little noise of its own. After the
/// filter converges the output energy must drop well below the input's (ERLE). Then all four modules are turned on
/// together to show they can be.
fn apm_check() -> bool {
    let mut seed = 0x1234_5678u32;
    let mut noise = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        ((seed >> 16) as i16 as f32) / 32768.0
    };
    let secs = 8;
    let delay = FRAME * 4; // 40 ms
    let far: Vec<i16> = (0..RATE as usize * secs).map(|_| (noise() * 8000.0) as i16).collect();
    let mut apm = AudioProcessingModule::new(true, false, false, false);
    let (mut e_in, mut e_out) = (0.0f64, 0.0f64);
    for (k, chunk) in far.chunks_exact(FRAME).enumerate() {
        let mut rev = chunk.to_vec();
        apm.process_reverse_stream(&mut rev, RATE as i32, 1).expect("process_reverse_stream");
        let start = k * FRAME;
        let mut near: Vec<i16> = (0..FRAME)
            .map(|i| {
                let echo = if start + i >= delay { far[start + i - delay] as f32 * 0.5 } else { 0.0 };
                (echo + noise() * 30.0) as i16
            })
            .collect();
        let before = near.iter().map(|&x| (x as f64).powi(2)).sum::<f64>();
        let _ = apm.set_stream_delay_ms(40);
        apm.process_stream(&mut near, RATE as i32, 1).expect("process_stream");
        if start >= RATE as usize * (secs - 3) {
            // the last 3 s, after convergence
            e_in += before;
            e_out += near.iter().map(|&x| (x as f64).powi(2)).sum::<f64>();
        }
    }
    let erle = 10.0 * (e_in / e_out.max(1.0)).log10();
    println!("apm: AEC3 echo return loss enhancement over the last 3 s = {erle:.1} dB");
    let mut all = AudioProcessingModule::new(true, true, true, true);
    let mut buf = vec![0i16; FRAME];
    let ok_all = all.process_reverse_stream(&mut buf.clone(), RATE as i32, 1).is_ok()
        && all.process_stream(&mut buf, RATE as i32, 1).is_ok();
    println!("apm: AEC + AGC + high-pass + NS together: {}", if ok_all { "ok" } else { "FAILED" });
    erle > 10.0 && ok_all
}

#[tokio::main]
async fn main() {
    let a = args();
    let t0 = Instant::now();
    if a.apm && !apm_check() {
        println!("FAIL: the audio processing module did not cancel the echo");
        std::process::exit(1);
    }

    let factory = PeerConnectionFactory::default();
    let config = RtcConfiguration::default(); // host candidates only: both ends are this process
    let pc_a = factory.create_peer_connection(config.clone()).expect("pc a");
    let pc_b = factory.create_peer_connection(config).expect("pc b");
    let cand_a = trickle(&pc_a, "a");
    let cand_b = trickle(&pc_b, "b");
    pc_a.on_connection_state_change(Some(Box::new(|s| println!("pc a: {s:?}"))));
    pc_b.on_connection_state_change(Some(Box::new(|s| println!("pc b: {s:?}"))));

    // B: decode what arrives and measure it.
    let sink_frames = Arc::new(AtomicU64::new(0));
    let sink_rms = Arc::new(AtomicU64::new(0)); // f64 bits, RMS of the latest frame
    {
        let (frames, level) = (sink_frames.clone(), sink_rms.clone());
        // on_track runs on libwebrtc's signaling thread, outside the runtime: spawn through its handle.
        let rt = tokio::runtime::Handle::current();
        pc_b.on_track(Some(Box::new(move |ev: TrackEvent| {
            if let MediaStreamTrack::Audio(track) = ev.track {
                println!("pc b: on_track audio mid={:?}", ev.transceiver.mid());
                let (frames, level) = (frames.clone(), level.clone());
                rt.spawn(async move {
                    let mut stream = NativeAudioStream::new(track, RATE as i32, 1);
                    while let Some(f) = stream.next().await {
                        frames.fetch_add(1, Ordering::Relaxed);
                        level.store(rms(&f.data).to_bits(), Ordering::Relaxed);
                    }
                });
            }
        })));
    }

    // A: the track. Synthetic ADM by default: libwebrtc touches no audio device.
    let mut _source = None;
    let track = if a.mic {
        println!("source: the real microphone (platform ADM, APM on)");
        assert!(factory.acquire_platform_adm(), "platform ADM failed");
        factory.set_adm_recording_enabled(true);
        factory.create_device_audio_track("mic")
    } else {
        let opts = AudioSourceOptions { echo_cancellation: true, noise_suppression: true, auto_gain_control: true };
        let (rate, pcm) = match &a.wav {
            Some(p) => read_wav(p),
            None => (RATE, (0..RATE).map(|i| ((2.0 * PI * 440.0 * i as f32 / RATE as f32).sin() * 0.3 * 32767.0) as i16).collect()),
        };
        println!("source: {} ({} Hz, {:.1} s, looped)", a.wav.as_deref().unwrap_or("440 Hz tone"), rate, pcm.len() as f32 / rate as f32);
        let source = NativeAudioSource::new(opts, rate, 1, 0);
        let src = source.clone();
        let per = (rate / 100) as usize;
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_millis(10));
            let mut pos = 0;
            loop {
                tick.tick().await;
                let chunk: Vec<i16> = (0..per).map(|i| pcm[(pos + i) % pcm.len()]).collect();
                pos = (pos + per) % pcm.len();
                let frame = AudioFrame { data: chunk.into(), sample_rate: rate, num_channels: 1, samples_per_channel: per as u32 };
                if let Err(e) = src.capture_frame(&frame).await {
                    eprintln!("capture_frame: {e}");
                }
            }
        });
        _source = Some(source.clone());
        factory.create_audio_track("mic", source)
    };
    let init = RtpTransceiverInit {
        direction: RtpTransceiverDirection::SendOnly,
        stream_ids: vec!["a".into()],
        send_encodings: vec![],
    };
    pc_a.add_transceiver(MediaStreamTrack::Audio(track), init).expect("add_transceiver");

    // Offer/answer, all in memory.
    let offer = pc_a.create_offer(OfferOptions::default()).await.expect("offer");
    pc_a.set_local_description(offer.clone()).await.expect("a local");
    pc_b.set_remote_description(offer).await.expect("b remote");
    let answer = pc_b.create_answer(AnswerOptions::default()).await.expect("answer");
    pc_b.set_local_description(answer.clone()).await.expect("b local");
    pc_a.set_remote_description(answer).await.expect("a remote");
    let sdp = pc_a.current_remote_description().map(|d| d.to_string()).unwrap_or_default();
    println!("negotiated: {}", sdp.lines().filter(|l| l.starts_with("a=rtpmap")).take(2).collect::<Vec<_>>().join(" | "));
    forward(cand_a, pc_b.clone());
    forward(cand_b, pc_a.clone());

    let deadline = t0 + Duration::from_secs(a.secs);
    let mut tick = tokio::time::interval(Duration::from_millis(500));
    loop {
        tick.tick().await;
        let stats = pc_b.get_stats().await.unwrap_or_default();
        let codec = stats.iter().find_map(|s| match s {
            RtcStats::Codec(c) if c.codec.mime_type.starts_with("audio/") => Some(c.codec.mime_type.clone()),
            _ => None,
        });
        let inbound = stats.iter().find_map(|s| match s {
            RtcStats::InboundRtp(i) if i.stream.kind == "audio" => Some(i.clone()),
            _ => None,
        });
        let frames = sink_frames.load(Ordering::Relaxed);
        let level = f64::from_bits(sink_rms.load(Ordering::Relaxed));
        let elapsed = t0.elapsed().as_secs_f32();
        match &inbound {
            Some(i) => println!(
                "{elapsed:5.1}s inbound-rtp audio {}: bytesReceived={} packetsReceived={} packetsLost={} audioLevel={:.3} totalAudioEnergy={:.4} jitter={:.4} | sink frames={frames} rms={level:.3}",
                codec.as_deref().unwrap_or("?"),
                i.inbound.bytes_received,
                i.received.packets_received,
                i.received.packets_lost,
                i.inbound.audio_level,
                i.inbound.total_audio_energy,
                i.received.jitter,
            ),
            None => println!("{elapsed:5.1}s no inbound-rtp yet (pc b {:?})", pc_b.connection_state()),
        }
        // Flowed: packets arrived, the receiver hears it, and the decoded PCM isn't silence (the mic may be quiet).
        let heard = a.mic || (inbound.as_ref().is_some_and(|i| i.inbound.audio_level > 0.01) && level > 0.01);
        if let Some(i) = &inbound
            && i.received.packets_received >= 50
            && i.inbound.bytes_received > 0
            && heard
        {
            println!("PASS: audio flowed A → B in {elapsed:.1} s");
            pc_a.close();
            pc_b.close();
            std::process::exit(0);
        }
        if Instant::now() >= deadline {
            println!("TIMEOUT: no audio from A at B within {} s", a.secs);
            std::process::exit(1);
        }
    }
}
