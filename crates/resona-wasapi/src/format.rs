//! Device sample formats ↔ interleaved f32. Pure Rust so it is unit-tested on every platform.

/// The sample encodings WASAPI shared-mode endpoints use in practice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum SampleKind {
    F32,
    I16,
    /// 24-bit packed in 3 bytes.
    I24,
    /// 24 valid bits in a 32-bit container (left-justified, low byte zero).
    I24In32,
    I32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct DeviceFormat {
    pub rate: u32,
    pub channels: u16,
    pub kind: SampleKind,
}

impl DeviceFormat {
    pub fn bytes_per_sample(&self) -> usize {
        match self.kind {
            SampleKind::I16 => 2,
            SampleKind::I24 => 3,
            SampleKind::F32 | SampleKind::I24In32 | SampleKind::I32 => 4,
        }
    }
    pub fn block_align(&self) -> usize {
        self.bytes_per_sample() * self.channels as usize
    }

    /// Classify a format from its WAVEFORMATEX(TENSIBLE) fields. `float` is true for
    /// WAVE_FORMAT_IEEE_FLOAT or the IEEE-float subformat GUID.
    pub fn classify(
        rate: u32,
        channels: u16,
        bits: u16,
        valid_bits: u16,
        float: bool,
    ) -> Option<Self> {
        let kind = match (float, bits, valid_bits) {
            (true, 32, _) => SampleKind::F32,
            (false, 16, _) => SampleKind::I16,
            (false, 24, _) => SampleKind::I24,
            (false, 32, 24) => SampleKind::I24In32,
            (false, 32, _) => SampleKind::I32,
            _ => return None,
        };
        (channels > 0 && rate > 0).then_some(Self {
            rate,
            channels,
            kind,
        })
    }

    /// Decode `bytes` (whole frames) into interleaved f32. Returns the number of samples written.
    pub fn to_f32(&self, bytes: &[u8], out: &mut [f32]) -> usize {
        let bps = self.bytes_per_sample();
        let n = (bytes.len() / bps).min(out.len());
        match self.kind {
            SampleKind::F32 => {
                for (o, c) in out[..n].iter_mut().zip(bytes.chunks_exact(4)) {
                    *o = f32::from_le_bytes([c[0], c[1], c[2], c[3]]);
                }
            }
            SampleKind::I16 => {
                for (o, c) in out[..n].iter_mut().zip(bytes.chunks_exact(2)) {
                    *o = i16::from_le_bytes([c[0], c[1]]) as f32 / 32_768.0;
                }
            }
            SampleKind::I24 => {
                for (o, c) in out[..n].iter_mut().zip(bytes.chunks_exact(3)) {
                    let v = i32::from_le_bytes([0, c[0], c[1], c[2]]) >> 8;
                    *o = v as f32 / 8_388_608.0;
                }
            }
            SampleKind::I24In32 | SampleKind::I32 => {
                for (o, c) in out[..n].iter_mut().zip(bytes.chunks_exact(4)) {
                    *o = i32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f32 / 2_147_483_648.0;
                }
            }
        }
        n
    }

    /// Encode interleaved f32 into `bytes` (clamped to full scale). Returns bytes written.
    pub fn from_f32(&self, src: &[f32], bytes: &mut [u8]) -> usize {
        let bps = self.bytes_per_sample();
        let n = src.len().min(bytes.len() / bps);
        let clamp = |v: f32| {
            if v.is_finite() {
                v.clamp(-1.0, 1.0)
            } else {
                0.0
            }
        };
        match self.kind {
            SampleKind::F32 => {
                for (s, c) in src[..n].iter().zip(bytes.chunks_exact_mut(4)) {
                    c.copy_from_slice(&clamp(*s).to_le_bytes());
                }
            }
            SampleKind::I16 => {
                for (s, c) in src[..n].iter().zip(bytes.chunks_exact_mut(2)) {
                    let v = (clamp(*s) * 32_767.0).round() as i16;
                    c.copy_from_slice(&v.to_le_bytes());
                }
            }
            SampleKind::I24 => {
                for (s, c) in src[..n].iter().zip(bytes.chunks_exact_mut(3)) {
                    let v = (clamp(*s) * 8_388_607.0).round() as i32;
                    let b = v.to_le_bytes();
                    c.copy_from_slice(&b[..3]);
                }
            }
            SampleKind::I24In32 | SampleKind::I32 => {
                for (s, c) in src[..n].iter().zip(bytes.chunks_exact_mut(4)) {
                    let v = (clamp(*s) as f64 * 2_147_483_647.0).round() as i32;
                    let v = if self.kind == SampleKind::I24In32 {
                        v & !0xff
                    } else {
                        v
                    };
                    c.copy_from_slice(&v.to_le_bytes());
                }
            }
        }
        n * bps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(kind: SampleKind, tol: f32) {
        let f = DeviceFormat {
            rate: 48_000,
            channels: 2,
            kind,
        };
        let src: Vec<f32> = (0..256).map(|i| ((i as f32) * 0.07).sin() * 0.9).collect();
        let mut bytes = vec![0u8; src.len() * f.bytes_per_sample()];
        assert_eq!(f.from_f32(&src, &mut bytes), bytes.len());
        let mut back = vec![0.0f32; src.len()];
        assert_eq!(f.to_f32(&bytes, &mut back), src.len());
        for (a, b) in src.iter().zip(&back) {
            assert!((a - b).abs() <= tol, "{kind:?}: {a} vs {b}");
        }
    }

    #[test]
    fn all_kinds_roundtrip() {
        roundtrip(SampleKind::F32, 0.0);
        roundtrip(SampleKind::I16, 1.0 / 16_000.0);
        roundtrip(SampleKind::I24, 1e-6);
        roundtrip(SampleKind::I24In32, 1e-6);
        roundtrip(SampleKind::I32, 1e-6);
    }

    #[test]
    fn negative_full_scale_and_clamping() {
        let f = DeviceFormat {
            rate: 48_000,
            channels: 1,
            kind: SampleKind::I24,
        };
        let mut b = [0u8; 9];
        f.from_f32(&[-1.0, 2.0, f32::NAN], &mut b);
        let mut o = [0.0f32; 3];
        f.to_f32(&b, &mut o);
        assert!(
            (o[0] + 1.0).abs() < 1e-6 && (o[1] - 1.0).abs() < 1e-6 && o[2] == 0.0,
            "{o:?}"
        );
    }

    #[test]
    fn classify() {
        assert_eq!(
            DeviceFormat::classify(48_000, 2, 32, 32, true)
                .unwrap()
                .kind,
            SampleKind::F32
        );
        assert_eq!(
            DeviceFormat::classify(44_100, 1, 32, 24, false)
                .unwrap()
                .kind,
            SampleKind::I24In32
        );
        assert_eq!(
            DeviceFormat::classify(16_000, 1, 16, 16, false)
                .unwrap()
                .kind,
            SampleKind::I16
        );
        assert!(DeviceFormat::classify(48_000, 2, 8, 8, false).is_none());
    }
}
