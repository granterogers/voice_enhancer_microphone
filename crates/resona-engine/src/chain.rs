//! The fixed DSP part of the signal chain (everything except the neural denoiser).
//!
//! Order: trim + DC → high-pass → [denoiser + VAD, in `ml`] → gate analysis and look-ahead delay →
//! expander → de-hiss → mud/boxy cut → de-esser → compressor → warmth → presence → air →
//! saturation → leveler → true-peak limiter → **gate gain** (last, so closed is exactly zero and
//! no stage after it can lift residual noise). Corrective EQ comes before the compressor, tone EQ
//! after it so boosts don't drive it. De-hiss measures the hiss floor on the raw input.

use crate::delay::DelayLine;
use crate::params::EngineParams;
use resona_dsp::biquad::{BandKind, EqBand, Highpass3};
use resona_dsp::compressor::{Compressor, CompressorParams};
use resona_dsp::dc::{DcBlocker, Gain};
use resona_dsp::deesser::DeEsser;
use resona_dsp::dehiss::Dehiss;
use resona_dsp::expander::Expander;
use resona_dsp::gate::Gate;
use resona_dsp::leveler::Leveler;
use resona_dsp::limiter::Limiter;
use resona_dsp::saturator::Saturator;
use resona_dsp::smooth::BypassFade;
use resona_dsp::{BLOCK, SAMPLE_RATE};

/// The expander starts this far above the learnt noise floor.
const EXPANDER_ABOVE_FLOOR_DB: f32 = 8.0;

pub struct Chain {
    trim: Gain,
    dc: DcBlocker,
    hp: Highpass3,
    hp_fade: BypassFade,
    pub gate: Gate,
    pub expander: Expander,
    pub dehiss: Dehiss,
    dehiss_top: Dehiss,
    mud: EqBand,
    boxy: EqBand,
    warmth: EqBand,
    presence: EqBand,
    air: EqBand,
    deesser: DeEsser,
    deess_fade: BypassFade,
    pub comp: Compressor,
    comp_fade: BypassFade,
    sat: Saturator,
    pub leveler: Leveler,
    lev_fade: BypassFade,
    pub limiter: Limiter,
    lim_fade: BypassFade,
    lim_dry: DelayLine,
    dry: [f32; BLOCK],
    air_allowed: bool,
    p: EngineParams,
}

impl Chain {
    pub fn new(p: &EngineParams) -> Self {
        let fs = SAMPLE_RATE;
        let e = &p.eq;
        let limiter = Limiter::new(p.limiter_ceiling_db, 1.5, 50.0, fs);
        let lat = limiter.latency();
        let mut gate = Gate::new(p.gate, fs);
        gate.set_output_latency(lat);
        let mut c = Self {
            trim: Gain::new(p.input_trim_db, fs),
            dc: DcBlocker::new(10.0, fs),
            hp: Highpass3::new(p.hp_hz, fs),
            hp_fade: BypassFade::new(p.hp_enabled, fs),
            gate,
            expander: Expander::new(fs),
            dehiss: Dehiss::new(resona_dsp::dehiss::SPLIT_HZ, Self::dehiss_db(p), fs),
            dehiss_top: Dehiss::new(resona_dsp::dehiss::TOP_SPLIT_HZ, Self::dehiss_db(p), fs),
            mud: EqBand::new(
                BandKind::Peak,
                e.mud_hz,
                e.mud_q,
                e.mud_db,
                e.mud_enabled,
                fs,
            ),
            boxy: EqBand::new(
                BandKind::Peak,
                e.boxy_hz,
                e.boxy_q,
                e.boxy_db,
                e.boxy_enabled,
                fs,
            ),
            warmth: EqBand::new(
                BandKind::LowShelf,
                e.warmth_hz,
                0.707,
                e.warmth_db,
                e.warmth_enabled,
                fs,
            ),
            presence: EqBand::new(
                BandKind::Peak,
                e.presence_hz,
                e.presence_q,
                e.presence_db,
                e.presence_enabled,
                fs,
            ),
            air: EqBand::new(
                BandKind::HighShelf,
                e.air_hz,
                0.707,
                e.air_db,
                e.air_enabled,
                fs,
            ),
            deesser: DeEsser::new(p.deesser_max_db, fs),
            deess_fade: BypassFade::new(p.deesser_enabled, fs),
            comp: Compressor::new(Self::comp_params(p), fs),
            comp_fade: BypassFade::new(p.comp.enabled, fs),
            sat: Saturator::new(
                if p.sat_enabled { p.sat_wet } else { 0.0 },
                if p.sat_enabled { p.exciter_db } else { -100.0 },
                fs,
            ),
            leveler: Leveler::new(p.leveler_target_db, p.leveler_range_db, 2.0, fs),
            lev_fade: BypassFade::new(p.leveler_enabled, fs),
            limiter,
            lim_fade: BypassFade::new(p.limiter_enabled, fs),
            lim_dry: DelayLine::new(lat, lat),
            dry: [0.0; BLOCK],
            air_allowed: true,
            p: *p,
        };
        c.apply(p);
        c
    }

    fn dehiss_db(p: &EngineParams) -> f32 {
        if p.dehiss_enabled {
            p.dehiss_db
        } else {
            0.0
        }
    }

    fn comp_params(p: &EngineParams) -> CompressorParams {
        CompressorParams {
            threshold_db: p.comp.threshold_db,
            ratio: p.comp.ratio,
            knee_db: p.comp.knee_db,
            attack_ms: p.comp.attack_ms,
            release_ms: p.comp.release_ms,
            auto_makeup: true,
            makeup_db: 0.0,
        }
    }

    /// Algorithmic latency of the DSP part (gate look-ahead + limiter look-ahead), in samples.
    pub fn latency(&self) -> usize {
        self.gate.latency() + self.limiter.latency()
    }

    /// Disable the air shelf when the capture device is narrow-band (≤ 16 kHz, e.g. Bluetooth HFP).
    pub fn set_input_rate(&mut self, rate: u32) {
        self.air_allowed = rate > 16_000;
        let p = self.p;
        self.apply(&p);
    }

    pub fn apply(&mut self, p: &EngineParams) {
        self.p = *p;
        self.trim.set_db(p.input_trim_db);
        self.hp.set_freq(p.hp_hz);
        self.hp_fade.set_enabled(p.hp_enabled);
        self.gate.set_params(p.gate);
        self.expander.enabled = p.expander_enabled;
        self.dehiss.set_max_cut_db(Self::dehiss_db(p));
        self.dehiss_top.set_max_cut_db(Self::dehiss_db(p));
        let e = &p.eq;
        self.mud.set(e.mud_hz, e.mud_q, e.mud_db);
        self.mud.set_enabled(e.mud_enabled);
        self.boxy.set(e.boxy_hz, e.boxy_q, e.boxy_db);
        self.boxy.set_enabled(e.boxy_enabled);
        self.warmth.set(e.warmth_hz, 0.707, e.warmth_db);
        self.warmth.set_enabled(e.warmth_enabled);
        self.presence
            .set(e.presence_hz, e.presence_q, e.presence_db);
        self.presence.set_enabled(e.presence_enabled);
        self.air.set(e.air_hz, 0.707, e.air_db);
        self.air.set_enabled(e.air_enabled && self.air_allowed);
        self.deesser.max_reduction_db = p.deesser_max_db;
        self.deess_fade.set_enabled(p.deesser_enabled);
        self.comp.set_params(Self::comp_params(p));
        self.comp_fade.set_enabled(p.comp.enabled);
        if p.sat_enabled {
            self.sat.set(p.sat_wet, p.exciter_db);
        } else {
            self.sat.set_off();
        }
        self.leveler
            .set_target(p.leveler_target_db, p.leveler_range_db);
        self.lev_fade.set_enabled(p.leveler_enabled);
        self.limiter.set_ceiling_db(p.limiter_ceiling_db);
        self.lim_fade.set_enabled(p.limiter_enabled);
    }

    /// Stages 1–2. Returns after trim + DC (input meter tap) and high-pass.
    pub fn process_pre(&mut self, buf: &mut [f32]) -> resona_dsp::meter::Level {
        self.trim.process(buf);
        self.dc.process(buf);
        let level = resona_dsp::meter::Level::measure(buf);
        Self::faded(&mut self.hp_fade, &mut self.dry, buf, |b| {
            self.hp.process(b)
        });
        self.dehiss.analyze_raw(buf);
        self.dehiss_top.analyze_raw(buf);
        level
    }

    fn faded(
        fade: &mut BypassFade,
        dry: &mut [f32; BLOCK],
        buf: &mut [f32],
        f: impl FnOnce(&mut [f32]),
    ) {
        if fade.fully_bypassed() {
            fade.advance(buf.len());
        } else if fade.fully_enabled() {
            f(buf);
        } else {
            let n = buf.len();
            dry[..n].copy_from_slice(buf);
            f(buf);
            fade.mix(&dry[..n], buf);
        }
    }

    /// Everything after the denoiser. `vad` is the speech probability for this block.
    pub fn process_post(&mut self, buf: &mut [f32], vad: f32) {
        self.gate.set_vad(vad);
        self.gate.analyze(buf);
        self.gate.delay(buf);
        // Residue between words: expand below the learnt (post-denoiser) floor + 8 dB.
        self.expander
            .set_threshold_db(self.gate.floor.floor_db() + EXPANDER_ABOVE_FLOOR_DB);
        self.expander.process(buf);
        self.dehiss_top.process(buf);
        self.dehiss.process(buf);
        self.mud.process(buf);
        self.boxy.process(buf);
        Self::faded(&mut self.deess_fade, &mut self.dry, buf, |b| {
            self.deesser.process(b)
        });
        Self::faded(&mut self.comp_fade, &mut self.dry, buf, |b| {
            self.comp.process(b)
        });
        self.warmth.process(buf);
        self.presence.process(buf);
        self.air.process(buf);
        self.sat.process(buf);
        // The leveler only learns on confirmed speech that is being transmitted.
        self.leveler.set_frozen(!self.gate.speech_at_output());
        Self::faded(&mut self.lev_fade, &mut self.dry, buf, |b| {
            self.leveler.process(b)
        });
        // Limiter: bypass keeps the look-ahead delay so the crossfade stays aligned.
        // The dry delay line always runs so a later crossfade never replays stale audio.
        let n = buf.len();
        let (dry, _) = self.dry.split_at_mut(n);
        self.lim_dry.process(buf, dry);
        self.limiter.process(buf);
        if !self.lim_fade.fully_enabled() {
            self.lim_fade.mix(dry, buf);
        }
        self.gate.apply(buf);
    }

    pub fn deesser_gr_db(&self) -> f32 {
        if self.deess_fade.fully_bypassed() {
            0.0
        } else {
            self.deesser.block_gr_db
        }
    }
    pub fn comp_gr_db(&self) -> f32 {
        if self.comp_fade.fully_bypassed() {
            0.0
        } else {
            self.comp.block_gr_db
        }
    }
    pub fn limiter_gr_db(&self) -> f32 {
        if self.lim_fade.fully_bypassed() {
            0.0
        } else {
            self.limiter.block_gr_db
        }
    }
}
