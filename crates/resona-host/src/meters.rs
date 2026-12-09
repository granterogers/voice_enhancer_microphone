//! Turns the engine's 100 Hz meter frames into ~30 Hz UI frames (peaks held, RMS averaged).

use resona_engine::{GateState, MeterFrame};
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct UiMeters {
    pub in_peak_db: f32,
    pub in_rms_db: f32,
    pub out_peak_db: f32,
    pub out_rms_db: f32,
    pub gate: GateState,
    pub gate_gain: f32,
    pub vad: f32,
    pub comp_gr_db: f32,
    pub limiter_gr_db: f32,
    pub deesser_gr_db: f32,
    pub leveler_db: f32,
    pub noise_floor_db: f32,
}

fn db(v: f32) -> f32 {
    if v > 1e-6 {
        (20.0 * v.log10()).max(-120.0)
    } else {
        -120.0
    }
}

#[derive(Default)]
pub struct MeterAggregator {
    n: u32,
    in_peak: f32,
    in_ms: f64,
    out_peak: f32,
    out_ms: f64,
    comp: f32,
    lim: f32,
    dees: f32,
    vad: f32,
    last: Option<MeterFrame>,
}

impl MeterAggregator {
    pub fn push(&mut self, f: &MeterFrame) {
        self.n += 1;
        self.in_peak = self.in_peak.max(f.in_peak);
        self.out_peak = self.out_peak.max(f.out_peak);
        self.in_ms += (f.in_rms as f64).powi(2);
        self.out_ms += (f.out_rms as f64).powi(2);
        self.comp = self.comp.max(f.comp_gr_db);
        self.lim = self.lim.max(f.limiter_gr_db);
        self.dees = self.dees.max(f.deesser_gr_db);
        self.vad = self.vad.max(f.vad);
        self.last = Some(*f);
    }

    /// The frame since the last call, or `None` if no engine frame arrived.
    pub fn take(&mut self) -> Option<UiMeters> {
        let last = self.last?;
        let n = self.n.max(1) as f64;
        let m = UiMeters {
            in_peak_db: db(self.in_peak),
            in_rms_db: db((self.in_ms / n).sqrt() as f32),
            out_peak_db: db(self.out_peak),
            out_rms_db: db((self.out_ms / n).sqrt() as f32),
            gate: last.gate(),
            gate_gain: last.gate_gain,
            vad: self.vad,
            comp_gr_db: self.comp,
            limiter_gr_db: self.lim,
            deesser_gr_db: self.dees,
            leveler_db: last.leveler_db,
            noise_floor_db: last.noise_floor_db,
        };
        *self = Self::default();
        Some(m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aggregates_peaks_and_power() {
        let mut a = MeterAggregator::default();
        assert!(a.take().is_none());
        a.push(&MeterFrame {
            in_peak: 0.5,
            in_rms: 0.1,
            out_rms: 0.0,
            ..Default::default()
        });
        a.push(&MeterFrame {
            in_peak: 0.25,
            in_rms: 0.0,
            out_rms: 0.0,
            ..Default::default()
        });
        let m = a.take().unwrap();
        assert!((m.in_peak_db - -6.02).abs() < 0.05);
        // mean power of 0.1² and 0 → rms 0.0707 → −23 dB
        assert!((m.in_rms_db - -23.01).abs() < 0.05);
        assert_eq!(m.out_rms_db, -120.0);
        assert!(a.take().is_none(), "reset after take");
    }
}
