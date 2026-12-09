//! WAV I/O (any rate/channels in, 48 kHz mono f32 inside).

use anyhow::Context;
use resona_dsp::resample::Sinc;
use std::path::Path;

/// Read a WAV file and convert it to 48 kHz mono f32.
pub fn read_48k_mono(path: &Path) -> anyhow::Result<Vec<f32>> {
    let mut r = hound::WavReader::open(path).with_context(|| format!("open {}", path.display()))?;
    let spec = r.spec();
    let ch = spec.channels as usize;
    let raw: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1u64 << (spec.bits_per_sample - 1)) as f32;
            r.samples::<i32>()
                .map(|s| s.map(|v| v as f32 * scale))
                .collect::<Result<_, _>>()?
        }
    };
    let mono: Vec<f32> = raw
        .chunks(ch)
        .map(|f| f.iter().sum::<f32>() / ch as f32)
        .collect();
    Ok(resample(&mono, spec.sample_rate, 48_000))
}

pub fn resample(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to {
        return x.to_vec();
    }
    let mut s = Sinc::new(from as f64, to as f64, 8192);
    let mut out = Vec::with_capacity((x.len() as f64 * to as f64 / from as f64) as usize + 64);
    let mut tmp = vec![0.0f32; 65_536];
    let pad = vec![0.0f32; s.latency_in() as usize + 8];
    for chunk in x.chunks(4096).chain(std::iter::once(&pad[..])) {
        let mut off = 0;
        loop {
            let pushed = s.push(&chunk[off..]);
            off += pushed;
            let n = s.pull(&mut tmp);
            out.extend_from_slice(&tmp[..n]);
            if off >= chunk.len() || (pushed == 0 && n == 0) {
                break;
            }
        }
    }
    out.truncate((x.len() as f64 * to as f64 / from as f64).round() as usize);
    out
}

/// Write 48 kHz mono, 16-bit PCM (dithered-free; values are clamped).
pub fn write_48k_mono(path: &Path, x: &[f32]) -> anyhow::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec)?;
    for &v in x {
        w.write_sample((v.clamp(-1.0, 1.0) * 32_767.0).round() as i16)?;
    }
    w.finalize()?;
    Ok(())
}

/// Write 48 kHz mono f32 (lossless, for evaluation).
pub fn write_48k_mono_f32(path: &Path, x: &[f32]) -> anyhow::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(path, spec)?;
    for &v in x {
        w.write_sample(v)?;
    }
    w.finalize()?;
    Ok(())
}
