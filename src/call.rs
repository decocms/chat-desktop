//! Calls engine (phase 0 spike, cargo feature `calls`, off by default): only enough of libwebrtc wired into the app
//! that the release binary carries the engine a call needs, so its size is measured for real (LTO would drop an
//! unused dependency). `deco-chat-desktop call-engine` builds the PeerConnection the web's session.ts builds for the
//! Cloudflare Realtime SFU (STUN stun.cloudflare.com, one sendonly audio transceiver fed by a native source) and
//! prints its offer's audio lines. No network: the offer goes nowhere. Phase 1 replaces this with src/call/.

use libwebrtc::audio_source::native::NativeAudioSource;
use libwebrtc::peer_connection_factory::native::PeerConnectionFactoryExt;
use libwebrtc::prelude::*;

pub fn engine_check() -> anyhow::Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    rt.block_on(async {
        let factory = PeerConnectionFactory::default();
        let mut config = RtcConfiguration::default();
        config.ice_servers = vec![IceServer {
            urls: vec!["stun:stun.cloudflare.com:3478".into()],
            username: String::new(),
            password: String::new(),
        }];
        let pc = factory.create_peer_connection(config)?;
        let opts = AudioSourceOptions { echo_cancellation: true, noise_suppression: true, auto_gain_control: true };
        let track = factory.create_audio_track("mic", NativeAudioSource::new(opts, 48_000, 1, 0));
        let init = RtpTransceiverInit {
            direction: RtpTransceiverDirection::SendOnly,
            stream_ids: vec!["mic".into()],
            send_encodings: vec![],
        };
        pc.add_transceiver(MediaStreamTrack::Audio(track), init)?;
        let offer = pc.create_offer(OfferOptions::default()).await?;
        for line in offer.to_string().lines().filter(|l| l.starts_with("m=audio") || l.contains("opus")) {
            println!("{line}");
        }
        pc.close();
        Ok(())
    })
}
