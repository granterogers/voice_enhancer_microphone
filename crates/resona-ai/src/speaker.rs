//! Speaker embeddings for "only my voice": 3D-Speaker's CAM++ trained on VoxCeleb
//! (`iic/speech_campplus_sv_en_voxceleb_16k`, Apache-2.0; ONNX export from sherpa-onnx), run with
//! tract on 16 kHz audio.
//!
//! Features follow Kaldi's `compute-fbank-feats` defaults as the model was trained on them: 25 ms
//! Povey windows every 10 ms, DC removal, pre-emphasis 0.97, 512-point power spectrum, 80 mel
//! bands from 20 Hz to 8 kHz, natural log, no dither; then each band's mean over the window is
//! removed. Samples are in [-1, 1] (the model's `normalize_samples` = 1).
//!
//! An embedding is a 512-dimensional vector, normalised here to unit length so the cosine
//! similarity of two embeddings is their dot product. Same speaker ≈ 0.5–0.8, different speakers
//! ≈ 0–0.4 on one second of speech.

use crate::models;
use tract_onnx::prelude::*;

pub const SPK_RATE: usize = 16_000;
pub const EMB_DIM: usize = 512;
const FRAME: usize = 400;
const SHIFT: usize = 160;
const NFFT: usize = 512;
const MELS: usize = 80;
/// The model runs on exactly one second of audio (98 frames): tract mis-shapes this graph's
/// pooling with a symbolic length. Shorter clips are repeated to fill it, longer ones split.
pub const WIN_SAMPLES: usize = SPK_RATE;
const WIN_FRAMES: usize = 98;

type Plan = SimplePlan<TypedFact, Box<dyn TypedOp>, Graph<TypedFact, Box<dyn TypedOp>>>;

pub type Embedding = [f32; EMB_DIM];

pub struct SpeakerEmbedder {
    plan: Plan,
    /// Mel filters as (first bin, weights).
    banks: Vec<(usize, Vec<f32>)>,
    window: [f32; FRAME],
    fft: std::sync::Arc<dyn realfft::RealToComplex<f32>>,
    fft_in: Vec<f32>,
    fft_out: Vec<realfft::num_complex::Complex<f32>>,
    fft_scratch: Vec<realfft::num_complex::Complex<f32>>,
    feats: Vec<f32>,
}

/// Number of feature frames in `n` samples (Kaldi `snip_edges`).
pub fn frames(n: usize) -> usize {
    if n < FRAME {
        0
    } else {
        1 + (n - FRAME) / SHIFT
    }
}

fn mel(f: f64) -> f64 {
    1127.0 * (1.0 + f / 700.0).ln()
}

impl SpeakerEmbedder {
    /// Load the model (≈30 MB, a second or so): call off the audio thread.
    pub fn new() -> anyhow::Result<Self> {
        let bytes = models::load(models::CAMPP)?;
        let mut model = tract_onnx::onnx().model_for_read(&mut std::io::Cursor::new(&*bytes))?;
        model.set_input_fact(0, f32::fact([1, WIN_FRAMES, MELS]).into())?;
        let plan = model.into_optimized()?.into_runnable()?;
        // Kaldi mel banks: triangles on the mel scale over bins 0..NFFT/2 (Nyquist excluded).
        let (lo, hi) = (mel(20.0), mel(SPK_RATE as f64 / 2.0));
        let d = (hi - lo) / (MELS + 1) as f64;
        let mut banks = Vec::with_capacity(MELS);
        for m in 0..MELS {
            let (l, c, r) = (
                lo + m as f64 * d,
                lo + (m + 1) as f64 * d,
                lo + (m + 2) as f64 * d,
            );
            let mut first = None;
            let mut w = Vec::new();
            for k in 0..NFFT / 2 {
                let f = mel(SPK_RATE as f64 * k as f64 / NFFT as f64);
                if f > l && f < r {
                    first.get_or_insert(k);
                    w.push(if f <= c {
                        (f - l) / (c - l)
                    } else {
                        (r - f) / (r - c)
                    } as f32);
                } else if first.is_some() {
                    break;
                }
            }
            banks.push((first.unwrap_or(0), w));
        }
        let mut window = [0.0f32; FRAME];
        for (i, w) in window.iter_mut().enumerate() {
            let h = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / (FRAME - 1) as f64).cos();
            *w = h.powf(0.85) as f32;
        }
        let fft = realfft::RealFftPlanner::<f32>::new().plan_fft_forward(NFFT);
        Ok(Self {
            plan,
            banks,
            window,
            fft_in: fft.make_input_vec(),
            fft_out: fft.make_output_vec(),
            fft_scratch: fft.make_scratch_vec(),
            fft,
            feats: Vec::new(),
        })
    }

    /// Log-mel features of `pcm` (16 kHz) into `self.feats` (frames × 80), mean removed per band.
    fn features(&mut self, pcm: &[f32]) -> usize {
        let n = frames(pcm.len());
        self.feats.clear();
        self.feats.resize(n * MELS, 0.0);
        let mut spec = [0.0f32; NFFT / 2 + 1];
        for i in 0..n {
            let f = &pcm[i * SHIFT..i * SHIFT + FRAME];
            let mean = f.iter().sum::<f32>() / FRAME as f32;
            let mut prev = f[0] - mean;
            for (j, (&v, &w)) in f.iter().zip(&self.window).enumerate() {
                let x = v - mean;
                // Kaldi pre-emphasis: x[0] -= 0.97 x[0]; x[j] -= 0.97 x[j-1].
                self.fft_in[j] = (x - 0.97 * prev) * w;
                prev = x;
            }
            self.fft_in[FRAME..].fill(0.0);
            self.fft
                .process_with_scratch(&mut self.fft_in, &mut self.fft_out, &mut self.fft_scratch)
                .expect("fft sizes");
            for (p, c) in spec.iter_mut().zip(&self.fft_out) {
                *p = c.norm_sqr();
            }
            let row = &mut self.feats[i * MELS..(i + 1) * MELS];
            for (m, (first, w)) in self.banks.iter().enumerate() {
                let e: f32 = w.iter().zip(&spec[*first..]).map(|(a, b)| a * b).sum();
                row[m] = e.max(f32::EPSILON).ln();
            }
        }
        if n > 0 {
            for m in 0..MELS {
                let mean = (0..n).map(|i| self.feats[i * MELS + m]).sum::<f32>() / n as f32;
                for i in 0..n {
                    self.feats[i * MELS + m] -= mean;
                }
            }
        }
        n
    }

    /// Unit-length embedding of `pcm` (16 kHz, at least 0.3 s).
    pub fn embed(&mut self, pcm: &[f32]) -> anyhow::Result<Embedding> {
        let n = self.features(pcm);
        anyhow::ensure!(
            n >= 30,
            "need at least 0.3 s of audio for a voice embedding"
        );
        let mut e = [0.0f32; EMB_DIM];
        if n <= WIN_FRAMES {
            // Repeat the frames to fill the window (mean and spread over time are unchanged).
            let mut t = Tensor::zero::<f32>(&[1, WIN_FRAMES, MELS])?;
            let d = t.as_slice_mut::<f32>()?;
            for i in 0..WIN_FRAMES {
                let k = i % n;
                d[i * MELS..(i + 1) * MELS].copy_from_slice(&self.feats[k * MELS..(k + 1) * MELS]);
            }
            self.run(t, &mut e)?;
        } else {
            // Whole windows, the last one ending at the end; average their embeddings.
            let mut start = 0;
            loop {
                let s = start.min(n - WIN_FRAMES);
                let t = Tensor::from_shape(
                    &[1, WIN_FRAMES, MELS],
                    &self.feats[s * MELS..(s + WIN_FRAMES) * MELS],
                )?;
                self.run(t, &mut e)?;
                if s + WIN_FRAMES >= n {
                    break;
                }
                start += WIN_FRAMES;
            }
        }
        normalise(&mut e);
        Ok(e)
    }

    /// Run one window and add its unit-length embedding to `acc`.
    fn run(&mut self, t: Tensor, acc: &mut Embedding) -> anyhow::Result<()> {
        let out = self.plan.run(tvec!(t.into()))?;
        let v = out[0].to_array_view::<f32>()?;
        let mut e = [0.0f32; EMB_DIM];
        for (o, x) in e.iter_mut().zip(v.iter()) {
            *o = *x;
        }
        normalise(&mut e);
        acc.iter_mut().zip(e.iter()).for_each(|(a, b)| *a += b);
        Ok(())
    }
}

/// Scale to unit length (no-op for a zero vector).
pub fn normalise(e: &mut [f32]) {
    let n = e.iter().map(|x| x * x).sum::<f32>().sqrt();
    if n > 0.0 {
        e.iter_mut().for_each(|x| *x /= n);
    }
}

/// Cosine similarity of two unit-length embeddings.
pub fn similarity(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_count_follows_kaldi() {
        assert_eq!(frames(399), 0);
        assert_eq!(frames(400), 1);
        assert_eq!(frames(16_000), 98);
    }
}
