//! "Hear it as a caller would": runs Resona's output through what a call actually does to it, so
//! the monitor and "Hear yourself" playback can sound like the far end of a Teams, Zoom or Meet
//! call rather than an idealised local copy.
//!
//! * **Call** and **Weak connection** encode and decode with the real Opus codec (libopus, VoIP
//!   mode, 20 ms packets) at bitrates and bandwidths calls run at. Meet and Discord use Opus;
//!   Teams (SILK/Satin) and Zoom (a SILK-derived codec) use codecs of the same kind and bitrate
//!   class. The weak connection also loses packets, concealed by Opus as a receiver would.
//! * **Phone dial-in** is the public phone network: 300–3400 Hz, 8 kHz G.711 μ-law.
//!
//! What it can't reproduce: each call app's own noise suppression and gain control (which is why
//! setup asks you to turn theirs to Low/Off) and the listener's speakers.
//!
//! Runs on the tap worker thread, never the audio thread.

use resona_dsp::biquad::{Biquad, Coefs};
use serde::{Deserialize, Serialize};

const FS: f32 = 48_000.0;
/// Opus packet: 20 ms at 48 kHz.
const FRAME: usize = 960;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListenAs {
    /// Exactly what Resona sends to the call app.
    #[default]
    Direct,
    /// A Teams / Zoom / Meet call on a good connection: Opus 24 kbit/s, super-wideband (12 kHz).
    Call,
    /// A poor connection: Opus 12 kbit/s, wideband (8 kHz), 5 % of packets lost and concealed.
    WeakCall,
    /// Phone dial-in to a meeting: 300–3400 Hz, G.711 μ-law at 8 kHz.
    Phone,
}

impl ListenAs {
    /// Extra delay this simulation adds (packetisation and codec look-ahead), in ms.
    pub fn latency_ms(self) -> f32 {
        match self {
            ListenAs::Direct => 0.0,
            // 20 ms packet + 6.5 ms Opus VoIP look-ahead.
            ListenAs::Call | ListenAs::WeakCall => 26.5,
            // Filter group delay, roughly.
            ListenAs::Phone => 1.0,
        }
    }
}

pub struct CallSim {
    kind: ListenAs,
    opus: Option<OpusPath>,
    phone: Option<PhonePath>,
}

impl CallSim {
    pub fn new(kind: ListenAs) -> anyhow::Result<Self> {
        Ok(Self {
            kind,
            opus: match kind {
                ListenAs::Call => Some(OpusPath::new(24_000, opus::Bandwidth::Superwideband, 0)?),
                ListenAs::WeakCall => Some(OpusPath::new(12_000, opus::Bandwidth::Wideband, 5)?),
                _ => None,
            },
            phone: (kind == ListenAs::Phone).then(PhonePath::new),
        })
    }

    pub fn kind(&self) -> ListenAs {
        self.kind
    }

    /// Feed 48 kHz mono samples; the simulated far-end signal is appended to `out` (in whole
    /// 20 ms packets for the Opus profiles, so it can lag the input by up to one packet).
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if let Some(o) = self.opus.as_mut() {
            o.process(input, out);
        } else if let Some(p) = self.phone.as_mut() {
            p.process(input, out);
        } else {
            out.extend_from_slice(input);
        }
    }
}

struct OpusPath {
    enc: opus::Encoder,
    dec: opus::Decoder,
    pending: Vec<f32>,
    packet: Vec<u8>,
    decoded: Vec<f32>,
    loss_pct: u32,
    rng: u32,
}

impl OpusPath {
    fn new(bitrate: i32, bandwidth: opus::Bandwidth, loss_pct: u32) -> anyhow::Result<Self> {
        let mut enc = opus::Encoder::new(48_000, opus::Channels::Mono, opus::Application::Voip)?;
        enc.set_bitrate(opus::Bitrate::Bits(bitrate))?;
        enc.set_bandwidth(bandwidth)?;
        if loss_pct > 0 {
            enc.set_inband_fec(true)?;
            enc.set_packet_loss_perc(loss_pct as i32)?;
        }
        Ok(Self {
            enc,
            dec: opus::Decoder::new(48_000, opus::Channels::Mono)?,
            pending: Vec::with_capacity(FRAME * 2),
            packet: vec![0; 1500],
            decoded: vec![0.0; FRAME],
            loss_pct,
            rng: 0x9E37_79B9,
        })
    }

    fn lost(&mut self) -> bool {
        // xorshift32: a fixed, repeatable loss pattern.
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        self.loss_pct > 0 && self.rng % 100 < self.loss_pct
    }

    fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        self.pending.extend_from_slice(input);
        let mut start = 0;
        while self.pending.len() - start >= FRAME {
            let frame = &self.pending[start..start + FRAME];
            start += FRAME;
            let n = self
                .enc
                .encode_float(frame, &mut self.packet)
                .unwrap_or_default();
            // A lost packet is decoded from nothing: Opus conceals it as a receiver would.
            let lost = self.lost();
            let pkt: &[u8] = if lost || n == 0 {
                &[]
            } else {
                &self.packet[..n]
            };
            let got = self
                .dec
                .decode_float(pkt, &mut self.decoded, false)
                .unwrap_or(0);
            out.extend_from_slice(&self.decoded[..got]);
            out.resize(out.len() + FRAME - got, 0.0);
        }
        self.pending.drain(..start);
    }
}

/// Public phone network: band-limit to 300–3400 Hz, resample to 8 kHz, G.711 μ-law, back to
/// 48 kHz.
struct PhonePath {
    hp: [Biquad; 2],
    lp_in: [Biquad; 4],
    lp_out: [Biquad; 4],
    phase: usize,
}

/// 8th-order Butterworth low-pass as four biquads (pole-pair Qs).
fn lowpass8(f: f32) -> [Biquad; 4] {
    [0.5098, 0.6013, 0.9000, 2.5629].map(|q| Biquad::new(Coefs::lowpass(f, q, FS)))
}

impl PhonePath {
    fn new() -> Self {
        Self {
            hp: [0.5412, 1.3066].map(|q| Biquad::new(Coefs::highpass(300.0, q, FS))),
            lp_in: lowpass8(3_400.0),
            lp_out: lowpass8(3_400.0),
            phase: 0,
        }
    }

    fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        for &x in input {
            let mut v = x;
            for f in self.hp.iter_mut().chain(self.lp_in.iter_mut()) {
                v = f.tick(v);
            }
            // Keep every 6th sample (48 → 8 kHz), μ-law it, and zero-stuff back up: the output
            // low-pass then interpolates (gain 6 restores the level).
            let y = if self.phase == 0 { mulaw(v) * 6.0 } else { 0.0 };
            self.phase = (self.phase + 1) % 6;
            let mut y = y;
            for f in self.lp_out.iter_mut() {
                y = f.tick(y);
            }
            out.push(y);
        }
    }
}

/// G.711-style μ-law (μ = 255) companding with 8-bit codes.
fn mulaw(x: f32) -> f32 {
    const MU: f32 = 255.0;
    let x = x.clamp(-1.0, 1.0);
    let y = x.signum() * (1.0 + MU * x.abs()).ln() / (1.0 + MU).ln();
    let q = (y * 127.0).round() / 127.0;
    q.signum() * ((1.0 + MU).powf(q.abs()) - 1.0) / MU
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(f: f32, secs: f32, amp: f32) -> Vec<f32> {
        (0..(FS * secs) as usize)
            .map(|i| amp * (2.0 * std::f32::consts::PI * f * i as f32 / FS).sin())
            .collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    /// Run `input` through `kind` in 10 ms blocks, like the tap worker does.
    fn run(kind: ListenAs, input: &[f32]) -> Vec<f32> {
        let mut sim = CallSim::new(kind).unwrap();
        let mut out = Vec::new();
        for block in input.chunks(480) {
            sim.process(block, &mut out);
        }
        out
    }

    #[test]
    fn direct_is_untouched() {
        let x = tone(440.0, 0.1, 0.3);
        assert_eq!(run(ListenAs::Direct, &x), x);
    }

    #[test]
    fn call_keeps_speech_band_and_drops_air() {
        // 1 kHz survives the call codec; 16 kHz (above super-wideband's 12 kHz) doesn't.
        let speech = run(ListenAs::Call, &tone(1_000.0, 1.0, 0.3));
        assert_eq!(speech.len() % FRAME, 0);
        let s = rms(&speech[FRAME * 5..]);
        assert!((0.15..0.3).contains(&s), "1 kHz rms {s}");
        let air = run(ListenAs::Call, &tone(16_000.0, 1.0, 0.3));
        assert!(
            rms(&air[FRAME * 5..]) < 0.03,
            "16 kHz rms {}",
            rms(&air[FRAME * 5..])
        );
    }

    #[test]
    fn weak_call_is_narrower_and_loses_packets() {
        // 10 kHz is inside super-wideband but outside the weak call's wideband (8 kHz).
        let x = tone(10_000.0, 1.0, 0.3);
        let good = rms(&run(ListenAs::Call, &x)[FRAME * 5..]);
        let weak = rms(&run(ListenAs::WeakCall, &x)[FRAME * 5..]);
        assert!(weak < good * 0.5, "weak {weak} vs call {good}");
        let mut p = OpusPath::new(12_000, opus::Bandwidth::Wideband, 5).unwrap();
        let lost = (0..10_000).filter(|_| p.lost()).count();
        assert!((300..700).contains(&lost), "{lost} of 10000 lost");
    }

    #[test]
    fn phone_is_300_to_3400_hz() {
        let level = |f: f32| rms(&run(ListenAs::Phone, &tone(f, 0.5, 0.3))[4_800..]);
        let mid = level(1_000.0);
        assert!((0.15..0.3).contains(&mid), "1 kHz rms {mid}");
        assert!(level(100.0) < mid * 0.2, "100 Hz {}", level(100.0));
        assert!(level(6_000.0) < mid * 0.1, "6 kHz {}", level(6_000.0));
    }

    #[test]
    fn mulaw_round_trip_is_close_and_coarse() {
        for &x in &[0.0f32, 0.001, 0.01, 0.1, 0.5, -0.3, 1.0] {
            let y = mulaw(x);
            assert!(
                (y - x).abs() <= 0.03 * x.abs().max(0.01) + 1e-4,
                "{x} -> {y}"
            );
        }
        // Quantised: nearby inputs share a code.
        assert_eq!(mulaw(0.5), mulaw(0.501));
    }
}
