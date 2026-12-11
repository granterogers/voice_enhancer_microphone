//! Dynamic de-hiss: turns the top of the spectrum down whenever it holds little more than the
//! microphone's own hiss, and opens instantly for sibilants and other real high-frequency sound.
//!
//! Mask-based denoisers (DeepFilterNet, RNNoise) remove hiss well in pauses but let most of it
//! through *while the user speaks*, because speech opens their high bands too. Cheap USB
//! condenser mics hiss at −60…−55 dBFS, which is clearly audible under a voice once the chain's
//! compressor and leveler lift it. This stage keys on the hiss floor of the **raw** microphone
//! (measured before the denoiser, where the hiss is still there to measure) and applies downward
//! expansion through a **dynamic high shelf**. At 0 dB a shelf is exactly the identity, so while
//! the band is open the stage passes the signal bit for bit, phase included (a crossover split,
//! `lp + g·hp`, is flat in magnitude but rotates the phase of everything near the split all the
//! time, which cost 20 dB of SI-SDR in the eval for no audible gain). A shelf never boosts, so
//! cutting leaves no bump below the corner either (a subtractive split does: up to +2 dB around
//! 3.5–5 kHz, which reads as harshness).

use crate::biquad::{Biquad, Coefs};
use crate::util::{pow_to_db, tc_coef};

/// Default crossover: everything above this is "hiss territory" (speech presence lives below it).
/// The chain runs a second instance at [`TOP_SPLIT_HZ`], so the very top (where voices have
/// little energy but hiss is as loud as anywhere) stays down even while sibilants open the band
/// below it.
pub const SPLIT_HZ: f32 = 4500.0;
pub const TOP_SPLIT_HZ: f32 = 10_000.0;
/// Expansion starts this far above the raw hiss floor.
const THRESHOLD_ABOVE_FLOOR_DB: f32 = 8.0;
/// Downward expansion slope below the threshold (gain dB per dB of level).
const SLOPE: f32 = 1.5;
/// Hiss that leaks through the denoiser sits near the raw floor. A band far *below* it means the
/// denoiser has already removed that noise (loud babble, fans) and what is left is voice: the
/// cut fades out between these two distances below the floor.
const FADE_BELOW_FLOOR_DB: (f32, f32) = (14.0, 22.0);

/// Coefficients are recomputed from the smoothed gain this often (samples).
const COEF_EVERY: usize = 16;

#[derive(Clone, Debug)]
pub struct Dehiss {
    /// Sidechain: the raw microphone's high band.
    raw_hp: Biquad,
    /// Level detector on the main path (2nd-order Butterworth high-pass, two sections).
    det: [Biquad; 2],
    /// The dynamic shelf (identity while open).
    shelf: Biquad,
    cos_w: f64,
    alpha: f64,
    floor_db: f32,
    floor_seeded: bool,
    floor_up: f32,
    floor_down: f32,
    max_cut_db: f32,
    gain: f32,
    open_coef: f32,
    close_coef: f32,
    target: f32,
    /// Last block's reduction (dB, ≤ 0) for the meters.
    pub block_gr_db: f32,
}

impl Dehiss {
    /// `split_hz`: shelf corner; `max_cut_db`: the most the band above it is turned down (0
    /// disables the stage).
    pub fn new(split_hz: f32, max_cut_db: f32, fs: f32) -> Self {
        let blocks_per_s = fs / crate::BLOCK as f32;
        let w0 = 2.0 * std::f64::consts::PI * (split_hz as f64).min(fs as f64 * 0.45) / fs as f64;
        Self {
            raw_hp: Biquad::new(Coefs::highpass(split_hz, 0.707, fs)),
            det: [Biquad::new(Coefs::highpass(split_hz, 0.707, fs)); 2],
            shelf: Biquad::new(Coefs::IDENTITY),
            cos_w: w0.cos(),
            // Shelf slope S = 1 (as `Coefs::high_shelf`).
            alpha: w0.sin() / 2.0 * 2f64.sqrt(),
            floor_db: -70.0,
            floor_seeded: false,
            // The floor follows quiet blocks down quickly and creeps up slowly through speech.
            floor_up: 1.0 / blocks_per_s,
            floor_down: 20.0 / blocks_per_s,
            max_cut_db: max_cut_db.clamp(0.0, 30.0),
            gain: 1.0,
            // Open within ~2 ms (sibilants keep their edge); close over ~60 ms (no pumping).
            open_coef: tc_coef(0.002, fs),
            close_coef: tc_coef(0.060, fs),
            target: 1.0,
            block_gr_db: 0.0,
        }
    }

    pub fn set_max_cut_db(&mut self, db: f32) {
        self.max_cut_db = db.clamp(0.0, 30.0);
    }

    /// Estimated hiss level of the raw microphone above the corner (dBFS).
    pub fn floor_db(&self) -> f32 {
        self.floor_db
    }

    /// Feed one block of the raw microphone (after the high-pass, before the denoiser).
    pub fn analyze_raw(&mut self, raw: &[f32]) {
        if raw.is_empty() {
            return;
        }
        let mut e = 0.0f32;
        for &x in raw {
            let h = self.raw_hp.tick(x);
            e += h * h;
        }
        let level = pow_to_db(e / raw.len() as f32);
        if !self.floor_seeded {
            self.floor_seeded = true;
            self.floor_db = level;
        } else if level < self.floor_db {
            self.floor_db = (self.floor_db - self.floor_down).max(level);
        } else {
            self.floor_db += self.floor_up;
        }
        self.floor_db = self.floor_db.clamp(-110.0, -20.0);
    }

    /// RBJ high shelf for a linear gain `g` (≤ 1): A = 10^(dB/40) = √g. At g = 1 the numerator
    /// equals the denominator, so the filter is exactly the identity.
    fn shelf_coefs(&self, g: f32) -> Coefs {
        let a = (g.max(1e-4) as f64).sqrt();
        let c = self.cos_w;
        let sq = 2.0 * a.sqrt() * self.alpha;
        let a0 = (a + 1.0) - (a - 1.0) * c + sq;
        Coefs {
            b0: (a * ((a + 1.0) + (a - 1.0) * c + sq) / a0) as f32,
            b1: (-2.0 * a * ((a - 1.0) + (a + 1.0) * c) / a0) as f32,
            b2: (a * ((a + 1.0) + (a - 1.0) * c - sq) / a0) as f32,
            a1: (2.0 * ((a - 1.0) - (a + 1.0) * c) / a0) as f32,
            a2: (((a + 1.0) - (a - 1.0) * c - sq) / a0) as f32,
        }
    }

    /// Process one block of the main path in place.
    pub fn process(&mut self, buf: &mut [f32]) {
        if buf.is_empty() {
            return;
        }
        // Level of the high band in this block decides the target gain.
        let mut e = 0.0f32;
        for &x in buf.iter() {
            let h0 = self.det[0].tick(x);
            let h = self.det[1].tick(h0);
            e += h * h;
        }
        let level = pow_to_db(e / buf.len() as f32);
        let d = level - self.floor_db;
        let gain_db = if self.max_cut_db <= 0.0 {
            0.0
        } else {
            let cut = ((d - THRESHOLD_ABOVE_FLOOR_DB) * SLOPE).clamp(-self.max_cut_db, 0.0);
            let (near, far) = FADE_BELOW_FLOOR_DB;
            cut * ((d + far) / (far - near)).clamp(0.0, 1.0)
        };
        self.target = crate::db_to_lin(gain_db);
        if self.gain >= 1.0 && self.target >= 1.0 {
            // Open: the shelf is the identity; keep it that way without touching the samples.
            self.shelf = Biquad::new(Coefs::IDENTITY);
            self.block_gr_db = 0.0;
            return;
        }
        let mut min_g = 1.0f32;
        for chunk in buf.chunks_mut(COEF_EVERY) {
            let c = if self.target > self.gain {
                self.open_coef
            } else {
                self.close_coef
            };
            // Per-sample smoothing, applied over the chunk at once.
            self.gain = self.target + c.powi(chunk.len() as i32) * (self.gain - self.target);
            if self.target >= 1.0 && self.gain > 0.999 {
                self.gain = 1.0;
            }
            min_g = min_g.min(self.gain);
            self.shelf.c = self.shelf_coefs(self.gain);
            for x in chunk.iter_mut() {
                *x = self.shelf.tick(*x);
            }
        }
        self.gain = crate::util::flush(self.gain);
        self.block_gr_db = crate::util::lin_to_db(min_g).min(0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SAMPLE_RATE as FS;

    fn noise(seed: &mut u32, n: usize, amp: f32) -> Vec<f32> {
        (0..n)
            .map(|_| {
                *seed ^= *seed << 13;
                *seed ^= *seed >> 17;
                *seed ^= *seed << 5;
                (*seed as f32 / u32::MAX as f32 * 2.0 - 1.0) * amp
            })
            .collect()
    }

    /// Level above 8 kHz (well inside the high band).
    fn hf_db(x: &[f32]) -> f32 {
        let mut a = Biquad::new(Coefs::highpass(8000.0, 0.707, FS));
        let mut b = Biquad::new(Coefs::highpass(8000.0, 0.707, FS));
        let e: f32 = x.iter().map(|&v| b.tick(a.tick(v)).powi(2)).sum::<f32>() / x.len() as f32;
        pow_to_db(e)
    }

    fn sine(f: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| 0.3 * (2.0 * std::f32::consts::PI * f * i as f32 / FS).sin())
            .collect()
    }

    fn run(d: &mut Dehiss, x: &[f32]) -> Vec<f32> {
        let mut y = x.to_vec();
        for (raw, b) in x.chunks(480).zip(y.chunks_mut(480)) {
            d.analyze_raw(raw);
            d.process(b);
        }
        y
    }

    fn rms_db(x: &[f32]) -> f32 {
        pow_to_db(x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32)
    }

    /// Disabled, the stage is the identity; fully cut, nothing below the corner gets louder.
    #[test]
    fn flat_when_open_and_no_bump_when_cutting() {
        for f in [200.0, 1000.0, 3000.0, 3500.0, 4500.0, 6000.0, 10_000.0] {
            let x = sine(f, 48_000);
            let y = run(&mut Dehiss::new(SPLIT_HZ, 0.0, FS), &x);
            let d = rms_db(&y[24_000..]) - rms_db(&x[24_000..]);
            assert!(
                d.abs() < 0.1,
                "{f} Hz changed by {d:.2} dB with the stage off"
            );
        }
        // Forced full cut: nothing below the split may get louder.
        for f in [1000.0, 2500.0, 3500.0, 4000.0] {
            let x = sine(f, 48_000);
            let mut d = Dehiss::new(SPLIT_HZ, 15.0, FS);
            d.floor_db = 0.0; // everything counts as hiss
            d.floor_seeded = true;
            d.floor_up = 0.0;
            d.floor_down = 0.0;
            let mut y = x.clone();
            for b in y.chunks_mut(480) {
                d.process(b);
            }
            let g = rms_db(&y[24_000..]) - rms_db(&x[24_000..]);
            assert!(g < 0.1, "{f} Hz boosted by {g:.2} dB while cutting");
        }
    }

    #[test]
    fn turns_hiss_down_and_opens_for_loud_highs() {
        let mut d = Dehiss::new(SPLIT_HZ, 15.0, FS);
        let mut s = 1;
        // 3 s of pure hiss: the high band should end up well down.
        let hiss = noise(&mut s, 48_000 * 3, 0.002);
        let y = run(&mut d, &hiss);
        let tail = 48_000;
        let cut = hf_db(&y[y.len() - tail..]) - hf_db(&hiss[hiss.len() - tail..]);
        assert!(cut < -10.0, "hiss reduced by only {cut:.1} dB");
        // A loud 8 kHz burst (a sibilant) passes at full level.
        let burst: Vec<f32> = (0..4800)
            .map(|i| 0.2 * (2.0 * std::f32::consts::PI * 8000.0 * i as f32 / FS).sin())
            .collect();
        let raw: Vec<f32> = burst
            .iter()
            .zip(noise(&mut s, 4800, 0.002))
            .map(|(a, b)| a + b)
            .collect();
        let y = run(&mut d, &raw);
        let loss = hf_db(&y[960..]) - hf_db(&raw[960..]);
        assert!(loss > -0.5, "sibilant lost {loss:.1} dB");
    }

    /// After a denoiser has pushed loud noise far below the raw floor, the band holds voice:
    /// leave it alone (cutting it made voices dull in cafés).
    #[test]
    fn leaves_denoised_highs_alone_under_loud_noise() {
        let mut d = Dehiss::new(SPLIT_HZ, 15.0, FS);
        let mut s = 7;
        let loud = noise(&mut s, 48_000 * 2, 0.05);
        let quiet: Vec<f32> = noise(&mut s, 48_000 * 2, 0.002);
        let mut y = quiet.clone();
        for (raw, b) in loud.chunks(480).zip(y.chunks_mut(480)) {
            d.analyze_raw(raw);
            d.process(b);
        }
        let n = 48_000;
        let g = hf_db(&y[y.len() - n..]) - hf_db(&quiet[quiet.len() - n..]);
        assert!(g > -0.5, "denoised highs cut by {g:.1} dB");
    }

    #[test]
    fn low_band_level_untouched() {
        let x = sine(200.0, 48_000);
        let y = run(&mut Dehiss::new(SPLIT_HZ, 15.0, FS), &x);
        let d = rms_db(&y[24_000..]) - rms_db(&x[24_000..]);
        assert!(d.abs() < 0.05, "200 Hz changed by {d:.2} dB");
    }
}
