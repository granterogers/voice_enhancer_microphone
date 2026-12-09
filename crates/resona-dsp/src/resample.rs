//! Resamplers and the clock-drift controller.
//!
//! * [`Hermite`]: 4-point cubic Hermite, variable ratio; used for drift compensation (ratio ≈ 1).
//! * [`Sinc`]: windowed-sinc polyphase, arbitrary ratio; used for device format conversion
//!   (8/16/44.1/96 kHz ↔ 48 kHz).
//! * [`Decimate3`]: 48 → 16 kHz for the VAD.
//! * [`DriftController`]: PI controller that steers a resampling ratio to hold a ring-buffer fill.
//!
//! All have fixed capacity set at construction; `push`/`pull` never allocate.

/// Streaming linear input buffer with fractional read position.
#[derive(Clone, Debug)]
struct Fifo {
    buf: Vec<f32>,
    len: usize,
}

impl Fifo {
    fn new(cap: usize, history: usize) -> Self {
        Self {
            buf: vec![0.0; cap],
            len: history,
        }
    }
    fn push(&mut self, x: &[f32]) -> usize {
        let n = x.len().min(self.buf.len() - self.len);
        self.buf[self.len..self.len + n].copy_from_slice(&x[..n]);
        self.len += n;
        n
    }
    fn discard(&mut self, n: usize) {
        let n = n.min(self.len);
        self.buf.copy_within(n..self.len, 0);
        self.len -= n;
    }
}

/// 4-point cubic Hermite variable-ratio resampler. `ratio` = input samples consumed per output.
#[derive(Clone, Debug)]
pub struct Hermite {
    f: Fifo,
    pos: f64, // index of x[i] where output lies between i and i+1; history keeps i-1
}

impl Hermite {
    pub fn new(capacity: usize) -> Self {
        // Start with one sample of (zero) history so x[i-1] exists.
        Self {
            f: Fifo::new(capacity + 4, 1),
            pos: 1.0,
        }
    }
    pub fn push(&mut self, x: &[f32]) -> usize {
        self.f.push(x)
    }
    /// Input samples buffered but not yet consumed.
    pub fn buffered(&self) -> f64 {
        self.f.len as f64 - self.pos
    }
    #[inline]
    fn hermite(xm1: f32, x0: f32, x1: f32, x2: f32, t: f32) -> f32 {
        let c0 = x0;
        let c1 = 0.5 * (x1 - xm1);
        let c2 = xm1 - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
        let c3 = 0.5 * (x2 - xm1) + 1.5 * (x0 - x1);
        ((c3 * t + c2) * t + c1) * t + c0
    }
    /// Produce up to `out.len()` samples. Returns how many were written.
    pub fn pull(&mut self, out: &mut [f32], ratio: f64) -> usize {
        let mut n = 0;
        while n < out.len() {
            let i = self.pos.floor() as usize;
            if i + 2 >= self.f.len {
                break;
            }
            let t = (self.pos - i as f64) as f32;
            let b = &self.f.buf;
            out[n] = Self::hermite(b[i - 1], b[i], b[i + 1], b[i + 2], t);
            n += 1;
            self.pos += ratio;
        }
        let drop = (self.pos.floor() as usize)
            .saturating_sub(1)
            .min(self.f.len);
        if drop > 0 {
            self.f.discard(drop);
            self.pos -= drop as f64;
        }
        n
    }
}

/// Windowed-sinc polyphase resampler for arbitrary (slowly varying) ratios.
#[derive(Clone, Debug)]
pub struct Sinc {
    f: Fifo,
    pos: f64,
    taps: usize,
    phases: usize,
    table: Vec<f32>, // (phases + 1) * taps
    nominal_ratio: f64,
}

impl Sinc {
    /// `in_rate` → `out_rate`. `capacity` = max input samples buffered.
    pub fn new(in_rate: f64, out_rate: f64, capacity: usize) -> Self {
        let ratio = in_rate / out_rate;
        let cutoff = (1.0 / ratio).min(1.0) * 0.92;
        let base_taps = 32usize;
        let taps = ((base_taps as f64 / cutoff.min(1.0)).ceil() as usize + 1) & !1;
        let phases = 256usize;
        let mut table = vec![0.0f32; (phases + 1) * taps];
        let half = taps as f64 / 2.0;
        for p in 0..=phases {
            let frac = p as f64 / phases as f64;
            let mut sum = 0.0;
            for k in 0..taps {
                // tap k multiplies x[i + k - half + 1], evaluated at i + frac
                let t = (k as f64 - (half - 1.0)) - frac;
                let x = t * cutoff;
                let s = if x.abs() < 1e-12 {
                    1.0
                } else {
                    (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x)
                };
                let wpos = (t + half) / taps as f64;
                let w = if (0.0..=1.0).contains(&wpos) {
                    0.42 - 0.5 * (2.0 * std::f64::consts::PI * wpos).cos()
                        + 0.08 * (4.0 * std::f64::consts::PI * wpos).cos()
                } else {
                    0.0
                };
                let v = s * w;
                table[p * taps + k] = v as f32;
                sum += v;
            }
            for k in 0..taps {
                table[p * taps + k] = (table[p * taps + k] as f64 / sum) as f32;
            }
        }
        let hist = taps / 2;
        Self {
            f: Fifo::new(capacity + taps * 2, hist),
            pos: hist as f64,
            taps,
            phases,
            table,
            nominal_ratio: ratio,
        }
    }
    pub fn ratio(&self) -> f64 {
        self.nominal_ratio
    }
    /// Input samples that must be buffered ahead of the output point (look-ahead latency).
    pub fn latency_in(&self) -> f64 {
        self.taps as f64 / 2.0
    }
    pub fn push(&mut self, x: &[f32]) -> usize {
        self.f.push(x)
    }
    pub fn pull(&mut self, out: &mut [f32]) -> usize {
        self.pull_with_ratio(out, self.nominal_ratio)
    }
    pub fn pull_with_ratio(&mut self, out: &mut [f32], ratio: f64) -> usize {
        let half = self.taps / 2;
        let mut n = 0;
        while n < out.len() {
            let i = self.pos.floor() as usize;
            if i + half >= self.f.len {
                break;
            }
            let frac = (self.pos - i as f64) * self.phases as f64;
            let p = frac.floor() as usize;
            let a = (frac - p as f64) as f32;
            let start = i + 1 - half;
            let x = &self.f.buf[start..start + self.taps];
            let t0 = &self.table[p * self.taps..(p + 1) * self.taps];
            let t1 = &self.table[(p + 1) * self.taps..(p + 2) * self.taps];
            let mut acc0 = 0.0f32;
            let mut acc1 = 0.0f32;
            for k in 0..self.taps {
                acc0 += x[k] * t0[k];
                acc1 += x[k] * t1[k];
            }
            out[n] = acc0 + a * (acc1 - acc0);
            n += 1;
            self.pos += ratio;
        }
        let drop = (self.pos.floor() as usize)
            .saturating_sub(half)
            .min(self.f.len);
        if drop > 0 {
            self.f.discard(drop);
            self.pos -= drop as f64;
        }
        n
    }
}

/// 48 kHz → 16 kHz decimator (FIR low-pass at 7 kHz, 48 taps).
#[derive(Clone, Debug)]
pub struct Decimate3 {
    taps: [f32; 48],
    hist: [f32; 48],
    pos: usize,
    phase: usize,
}

impl Default for Decimate3 {
    fn default() -> Self {
        Self::new()
    }
}

impl Decimate3 {
    pub fn new() -> Self {
        let mut taps = [0.0f32; 48];
        let fc = 7000.0 / 48_000.0;
        let mut sum = 0.0;
        for (k, t) in taps.iter_mut().enumerate() {
            let m = k as f64 - 23.5;
            let s = (2.0 * std::f64::consts::PI * fc * m).sin() / (std::f64::consts::PI * m);
            let w = 0.42 - 0.5 * (2.0 * std::f64::consts::PI * k as f64 / 47.0).cos()
                + 0.08 * (4.0 * std::f64::consts::PI * k as f64 / 47.0).cos();
            *t = (s * w) as f32;
            sum += *t as f64;
        }
        for t in taps.iter_mut() {
            *t = (*t as f64 / sum) as f32;
        }
        Self {
            taps,
            hist: [0.0; 48],
            pos: 0,
            phase: 0,
        }
    }
    /// Push 48 kHz input; write 16 kHz samples into `out`, returning how many.
    pub fn process(&mut self, input: &[f32], out: &mut [f32]) -> usize {
        let mut n = 0;
        for &x in input {
            self.hist[self.pos] = x;
            self.pos = (self.pos + 1) % 48;
            self.phase += 1;
            if self.phase == 3 {
                self.phase = 0;
                if n < out.len() {
                    let mut acc = 0.0;
                    for k in 0..48 {
                        acc += self.taps[k] * self.hist[(self.pos + k) % 48];
                    }
                    out[n] = acc;
                    n += 1;
                }
            }
        }
        n
    }
}

/// PI controller that keeps a ring-buffer fill level at `target` samples by nudging the
/// resampling ratio (input per output) within ±`max_dev` (0.003 = ±0.3 %).
#[derive(Clone, Debug)]
pub struct DriftController {
    target: f64,
    kp: f64,
    ki: f64,
    integ: f64,
    max_dev: f64,
    smoothed: f64,
    ratio: f64,
}

impl DriftController {
    pub fn new(target_samples: f64, max_dev: f64) -> Self {
        Self {
            target: target_samples,
            kp: 2e-6,
            ki: 2e-8,
            integ: 0.0,
            max_dev,
            smoothed: target_samples,
            ratio: 1.0,
        }
    }
    pub fn target(&self) -> f64 {
        self.target
    }
    pub fn ratio(&self) -> f64 {
        self.ratio
    }
    /// Low-pass filtered fill level the controller acts on (samples).
    pub fn smoothed_fill(&self) -> f64 {
        self.smoothed
    }
    /// Feed the current fill (samples) once per block; returns the ratio to use.
    pub fn update(&mut self, fill: f64) -> f64 {
        self.smoothed += 0.05 * (fill - self.smoothed);
        let err = self.smoothed - self.target;
        self.integ = (self.integ + err).clamp(-self.max_dev / self.ki, self.max_dev / self.ki);
        let dev = (self.kp * err + self.ki * self.integ).clamp(-self.max_dev, self.max_dev);
        self.ratio = 1.0 + dev;
        self.ratio
    }
    pub fn reset(&mut self) {
        self.integ = 0.0;
        self.smoothed = self.target;
        self.ratio = 1.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(f: f64, fs: f64, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (2.0 * std::f64::consts::PI * f * i as f64 / fs).sin() as f32 * 0.5)
            .collect()
    }

    #[test]
    fn hermite_unity_ratio_is_delay() {
        let mut h = Hermite::new(4096);
        let x = sine(440.0, 48_000.0, 1000);
        h.push(&x);
        let mut out = vec![0.0; 2000];
        let n = h.pull(&mut out, 1.0);
        assert!(n >= 990);
        for i in 0..n {
            let want = x[i];
            assert!((out[i] - want).abs() < 1e-6, "{i}");
        }
    }

    #[test]
    fn sinc_converts_16k_to_48k() {
        let x = sine(1000.0, 16_000.0, 16_000);
        let mut s = Sinc::new(16_000.0, 48_000.0, 32_000);
        s.push(&x);
        let mut out = vec![0.0; 48_000];
        let n = s.pull(&mut out);
        assert!(n > 47_000, "{n}");
        // The filter is linear-phase and pre-padded, so output j is input time j / 3.
        let lat = 0.0;
        let mut err = 0.0f64;
        for (i, &o) in out.iter().enumerate().take(n).skip(500) {
            let t = (i as f64 - lat) / 48_000.0;
            let want = (2.0 * std::f64::consts::PI * 1000.0 * t).sin() * 0.5;
            err = err.max((o as f64 - want).abs());
        }
        assert!(err < 0.01, "max err {err}");
    }

    #[test]
    fn sinc_downsamples_96k() {
        let x = sine(1000.0, 96_000.0, 96_000);
        let mut s = Sinc::new(96_000.0, 48_000.0, 100_000);
        s.push(&x);
        let mut out = vec![0.0; 48_000];
        let n = s.pull(&mut out);
        let rms = (out[1000..n].iter().map(|v| v * v).sum::<f32>() / (n - 1000) as f32).sqrt();
        assert!((rms - 0.5 / 2f32.sqrt()).abs() < 0.01);
    }

    #[test]
    fn decimator_passes_speech_band_rejects_aliases() {
        let mut d = Decimate3::new();
        let mut out = vec![0.0; 16_000];
        let n = d.process(&sine(1000.0, 48_000.0, 48_000), &mut out);
        let rms = (out[100..n].iter().map(|v| v * v).sum::<f32>() / (n - 100) as f32).sqrt();
        assert!((rms - 0.3536).abs() < 0.01);
        let mut d = Decimate3::new();
        let n = d.process(&sine(12_000.0, 48_000.0, 48_000), &mut out);
        let rms = (out[100..n].iter().map(|v| v * v).sum::<f32>() / (n - 100) as f32).sqrt();
        assert!(rms < 0.01, "{rms}");
    }

    /// ±500 ppm drift for 10 simulated minutes: fill stays within target ±2 ms, no underruns.
    #[test]
    fn drift_controller_holds_fill() {
        for ppm in [-500.0f64, 500.0] {
            let fs = 48_000.0;
            let target = 480.0; // 10 ms
            let mut ctl = DriftController::new(target, 0.003);
            let mut h = Hermite::new(48_000);
            // Ring between resampler output (producer) and render (consumer).
            let mut ring: f64 = target;
            let mut underruns = 0;
            let mut tmp = vec![0.0f32; 2048];
            let in_block = 480usize; // producer delivers blocks at capture clock
            let render_block = 480.0 * (1.0 + ppm * 1e-6); // consumer takes per producer block
            let mut max_err: f64 = 0.0;
            let blocks = (600.0 * fs / 480.0) as usize;
            let mut carry = 0.0f64;
            let input = vec![0.1f32; in_block];
            for b in 0..blocks {
                h.push(&input);
                let ratio = ctl.update(ring);
                // Resampler produces about in_block / ratio output samples per block.
                let want = (in_block as f64 / ratio + carry).floor() as usize;
                let got = h.pull(&mut tmp[..want.min(2048)], ratio);
                carry = in_block as f64 / ratio + carry - want as f64;
                ring += got as f64;
                ring -= render_block;
                if ring < 0.0 {
                    underruns += 1;
                    ring = 0.0;
                }
                if b > blocks / 20 {
                    max_err = max_err.max((ring - target).abs());
                }
            }
            assert_eq!(underruns, 0);
            assert!(
                max_err < 96.0,
                "{ppm} ppm: max fill error {max_err} samples"
            );
        }
    }
}
