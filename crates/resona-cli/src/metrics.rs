//! Objective metrics.

/// Scale-invariant SDR (dB) of `est` against `reference`.
pub fn si_sdr(est: &[f32], reference: &[f32]) -> f64 {
    let n = est.len().min(reference.len());
    let me = est[..n].iter().map(|&v| v as f64).sum::<f64>() / n as f64;
    let mr = reference[..n].iter().map(|&v| v as f64).sum::<f64>() / n as f64;
    let (mut dot, mut rr) = (0.0, 0.0);
    for i in 0..n {
        let r = reference[i] as f64 - mr;
        dot += (est[i] as f64 - me) * r;
        rr += r * r;
    }
    let a = dot / rr.max(1e-20);
    let (mut t, mut e) = (0.0, 0.0);
    for i in 0..n {
        let s = a * (reference[i] as f64 - mr);
        let d = est[i] as f64 - me - s;
        t += s * s;
        e += d * d;
    }
    10.0 * (t / e.max(1e-20)).log10()
}

/// SNR (dB) of `est` against `reference` (no scaling).
pub fn snr(est: &[f32], reference: &[f32]) -> f64 {
    let n = est.len().min(reference.len());
    let (mut s, mut e) = (0.0, 0.0);
    for i in 0..n {
        s += (reference[i] as f64).powi(2);
        e += (est[i] as f64 - reference[i] as f64).powi(2);
    }
    10.0 * (s / e.max(1e-20)).log10()
}

pub fn energy(x: &[f32]) -> f64 {
    x.iter().map(|&v| (v as f64).powi(2)).sum()
}

pub fn rms_db(x: &[f32]) -> f64 {
    if x.is_empty() {
        return -200.0;
    }
    let e = energy(x) / x.len() as f64;
    if e <= 1e-20 {
        -200.0
    } else {
        10.0 * e.log10()
    }
}

/// Integrated loudness (LUFS, BS.1770 gating) of 48 kHz mono.
#[allow(dead_code)]
pub fn integrated_lufs(x: &[f32]) -> f64 {
    let mut m = ebur128::EbuR128::new(1, 48_000, ebur128::Mode::I).expect("ebur128");
    m.add_frames_f32(x).expect("frames");
    m.loudness_global().unwrap_or(f64::NEG_INFINITY)
}

/// Mean short-term (3 s) loudness over windows where the reference is mostly speech.
pub fn short_term_lufs(x: &[f32], speech_mask: &[bool]) -> f64 {
    let mut m = ebur128::EbuR128::new(1, 48_000, ebur128::Mode::S).expect("ebur128");
    let hop = 4_800; // 100 ms
    let mut vals = Vec::new();
    for (i, c) in x.chunks(hop).enumerate() {
        m.add_frames_f32(c).expect("frames");
        let lo = i.saturating_sub(29);
        let speechy = (lo..=i)
            .filter(|&k| speech_mask.get(k).copied().unwrap_or(false))
            .count();
        if i >= 29 && speechy >= 18 {
            if let Ok(l) = m.loudness_shortterm() {
                if l.is_finite() {
                    vals.push(10f64.powf(l / 10.0));
                }
            }
        }
    }
    if vals.is_empty() {
        f64::NEG_INFINITY
    } else {
        10.0 * (vals.iter().sum::<f64>() / vals.len() as f64).log10()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn si_sdr_basics() {
        let r: Vec<f32> = (0..48_000).map(|i| (i as f32 * 0.01).sin()).collect();
        let scaled: Vec<f32> = r.iter().map(|v| v * 0.3).collect();
        assert!(si_sdr(&scaled, &r) > 100.0);
        let noisy: Vec<f32> = r
            .iter()
            .enumerate()
            .map(|(i, v)| v + if i % 2 == 0 { 0.1 } else { -0.1 })
            .collect();
        let s = si_sdr(&noisy, &r);
        assert!((s - 10.0 * (0.5f64 / 0.01).log10()).abs() < 0.2, "{s}");
    }
}
