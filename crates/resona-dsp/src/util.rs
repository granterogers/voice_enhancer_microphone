//! Small numeric helpers.

/// Decibels to linear amplitude.
#[inline]
pub fn db_to_lin(db: f32) -> f32 {
    10f32.powf(db * 0.05)
}

/// Linear amplitude to decibels, floored at -200 dB.
#[inline]
pub fn lin_to_db(x: f32) -> f32 {
    if x <= 1e-10 {
        -200.0
    } else {
        20.0 * x.log10()
    }
}

/// Power (mean square) to decibels.
#[inline]
pub fn pow_to_db(p: f32) -> f32 {
    if p <= 1e-20 {
        -200.0
    } else {
        10.0 * p.log10()
    }
}

/// One-pole coefficient for a time constant in seconds: `y += (1 - a) * (x - y)` with `a` returned.
#[inline]
pub fn tc_coef(tau_s: f32, fs: f32) -> f32 {
    if tau_s <= 0.0 {
        0.0
    } else {
        (-1.0 / (tau_s * fs)).exp()
    }
}

/// Replace NaN/Inf with 0 and flush denormals; clamp to a sane range. Returns true if anything
/// had to be repaired.
#[inline]
pub fn sanitize(buf: &mut [f32]) -> bool {
    let mut bad = false;
    for x in buf.iter_mut() {
        if !x.is_finite() {
            *x = 0.0;
            bad = true;
        } else if x.abs() < 1e-30 {
            *x = 0.0;
        } else if x.abs() > 32.0 {
            *x = x.clamp(-32.0, 32.0);
            bad = true;
        }
    }
    bad
}

/// Flush denormals to zero on the calling thread (FTZ + DAZ on x86/x86_64). Call once at the top of
/// every real-time thread.
#[allow(deprecated)]
pub fn enable_flush_to_zero() {
    #[cfg(all(target_arch = "x86_64", target_feature = "sse"))]
    unsafe {
        use std::arch::x86_64::{_mm_getcsr, _mm_setcsr};
        // FTZ = bit 15, DAZ = bit 6.
        _mm_setcsr(_mm_getcsr() | 0x8040);
    }
}

/// Undenormalise a filter state value.
#[inline(always)]
pub fn flush(x: f32) -> f32 {
    if x.abs() < 1e-25 {
        0.0
    } else {
        x
    }
}

/// RMS of a buffer.
pub fn rms(buf: &[f32]) -> f32 {
    if buf.is_empty() {
        return 0.0;
    }
    (buf.iter().map(|x| x * x).sum::<f32>() / buf.len() as f32).sqrt()
}

/// Peak absolute value of a buffer.
pub fn peak(buf: &[f32]) -> f32 {
    buf.iter().fold(0.0f32, |m, x| m.max(x.abs()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn db_roundtrip() {
        for db in [-60.0, -6.0, 0.0, 6.0] {
            assert!((lin_to_db(db_to_lin(db)) - db).abs() < 1e-4);
        }
    }
    #[test]
    fn sanitize_repairs() {
        let mut b = [f32::NAN, f32::INFINITY, 1e-38, 0.5, 100.0];
        assert!(sanitize(&mut b));
        assert_eq!(b, [0.0, 0.0, 0.0, 0.5, 32.0]);
    }
}
