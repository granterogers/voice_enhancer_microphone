//! Engine parameters, built-in presets and the four "Simple mode" controls.

use resona_ai::DenoiserKind;
use resona_dsp::gate::GateParams;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EqParams {
    pub mud_enabled: bool,
    pub mud_db: f32,
    pub mud_hz: f32,
    pub mud_q: f32,
    pub boxy_enabled: bool,
    pub boxy_db: f32,
    pub boxy_hz: f32,
    pub boxy_q: f32,
    pub warmth_enabled: bool,
    pub warmth_db: f32,
    pub warmth_hz: f32,
    pub presence_enabled: bool,
    pub presence_db: f32,
    pub presence_hz: f32,
    pub presence_q: f32,
    pub air_enabled: bool,
    pub air_db: f32,
    pub air_hz: f32,
}

impl Default for EqParams {
    fn default() -> Self {
        Self {
            mud_enabled: true,
            mud_db: -1.0,
            mud_hz: 350.0,
            mud_q: 1.0,
            boxy_enabled: false,
            boxy_db: -2.0,
            boxy_hz: 900.0,
            boxy_q: 1.4,
            warmth_enabled: true,
            warmth_db: 4.5,
            warmth_hz: 180.0,
            presence_enabled: true,
            presence_db: 2.4,
            presence_hz: 3000.0,
            presence_q: 0.9,
            // Off by default: a shelf at 11 kHz mostly lifts mic hiss (docs/DECISIONS.md).
            air_enabled: false,
            air_db: 2.0,
            air_hz: 11_000.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CompParams {
    pub enabled: bool,
    pub threshold_db: f32,
    pub ratio: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub knee_db: f32,
}

impl Default for CompParams {
    fn default() -> Self {
        Self {
            enabled: true,
            threshold_db: -24.0,
            ratio: 3.0,
            attack_ms: 10.0,
            release_ms: 100.0,
            knee_db: 6.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EngineParams {
    pub input_trim_db: f32,
    pub hp_enabled: bool,
    pub hp_hz: f32,
    pub denoiser: DenoiserKind,
    pub denoise_enabled: bool,
    pub atten_limit_db: f32,
    pub gate: GateParams,
    /// Dynamic de-hiss after the denoiser (see `resona_dsp::dehiss`).
    pub dehiss_enabled: bool,
    /// Most the highs are turned down when they hold only mic hiss (dB).
    pub dehiss_db: f32,
    pub eq: EqParams,
    pub deesser_enabled: bool,
    pub deesser_max_db: f32,
    pub comp: CompParams,
    pub sat_enabled: bool,
    pub sat_wet: f32,
    pub exciter_db: f32,
    pub leveler_enabled: bool,
    pub leveler_target_db: f32,
    pub leveler_range_db: f32,
    pub limiter_enabled: bool,
    pub limiter_ceiling_db: f32,
    /// Global A/B bypass: pass the (time-aligned) raw input.
    pub bypass_all: bool,
}

impl Default for EngineParams {
    fn default() -> Self {
        Self {
            input_trim_db: 0.0,
            hp_enabled: true,
            hp_hz: 80.0,
            denoiser: DenoiserKind::Dfn3Ll,
            denoise_enabled: true,
            atten_limit_db: 35.0,
            gate: GateParams::default(),
            dehiss_enabled: true,
            dehiss_db: 15.0,
            eq: EqParams::default(),
            deesser_enabled: true,
            deesser_max_db: 6.0,
            comp: CompParams::default(),
            sat_enabled: true,
            sat_wet: 0.24,
            // The >3 kHz exciter re-creates the hiss the denoiser removed: off by default.
            exciter_db: -100.0,
            leveler_enabled: true,
            leveler_target_db: -18.0,
            leveler_range_db: 6.0,
            limiter_enabled: true,
            limiter_ceiling_db: -1.0,
            bypass_all: false,
        }
    }
}

impl EngineParams {
    /// Clamp every field into its documented range (defends against hand-edited JSON).
    pub fn sanitized(mut self) -> Self {
        fn c(v: f32, lo: f32, hi: f32, d: f32) -> f32 {
            if v.is_finite() {
                v.clamp(lo, hi)
            } else {
                d
            }
        }
        let d = Self::default();
        self.input_trim_db = c(self.input_trim_db, -24.0, 24.0, 0.0);
        self.hp_hz = c(self.hp_hz, 20.0, 300.0, d.hp_hz);
        self.atten_limit_db = c(self.atten_limit_db, 10.0, 100.0, d.atten_limit_db);
        let g = &mut self.gate;
        let gd = GateParams::default();
        g.open_margin_db = c(g.open_margin_db, 6.0, 20.0, gd.open_margin_db);
        g.vad_open = c(g.vad_open, 0.05, 0.99, gd.vad_open);
        g.vad_stay = c(g.vad_stay, 0.01, 0.99, gd.vad_stay);
        g.lookahead_ms = c(g.lookahead_ms, 0.0, 20.0, gd.lookahead_ms);
        g.attack_ms = c(g.attack_ms, 0.5, 20.0, gd.attack_ms);
        g.hold_ms = c(g.hold_ms, 100.0, 1500.0, gd.hold_ms);
        g.release_ms = c(g.release_ms, 50.0, 1000.0, gd.release_ms);
        g.range_db = c(g.range_db, -60.0, 0.0, gd.range_db);
        g.mute_after_ms = c(g.mute_after_ms, 500.0, 30_000.0, gd.mute_after_ms);
        let e = &mut self.eq;
        let ed = EqParams::default();
        for (v, dv) in [
            (&mut e.mud_db, ed.mud_db),
            (&mut e.boxy_db, ed.boxy_db),
            (&mut e.warmth_db, ed.warmth_db),
            (&mut e.presence_db, ed.presence_db),
            (&mut e.air_db, ed.air_db),
        ] {
            *v = c(*v, -12.0, 12.0, dv);
        }
        for (v, lo, hi, dv) in [
            (&mut e.mud_hz, 100.0, 1000.0, ed.mud_hz),
            (&mut e.boxy_hz, 300.0, 2000.0, ed.boxy_hz),
            (&mut e.warmth_hz, 60.0, 400.0, ed.warmth_hz),
            (&mut e.presence_hz, 1500.0, 8000.0, ed.presence_hz),
            (&mut e.air_hz, 6000.0, 16_000.0, ed.air_hz),
            (&mut e.mud_q, 0.3, 5.0, ed.mud_q),
            (&mut e.boxy_q, 0.3, 5.0, ed.boxy_q),
            (&mut e.presence_q, 0.3, 5.0, ed.presence_q),
        ] {
            *v = c(*v, lo, hi, dv);
        }
        self.deesser_max_db = c(self.deesser_max_db, 0.0, 12.0, d.deesser_max_db);
        self.dehiss_db = c(self.dehiss_db, 0.0, 30.0, d.dehiss_db);
        let cp = &mut self.comp;
        let cd = CompParams::default();
        cp.threshold_db = c(cp.threshold_db, -50.0, 0.0, cd.threshold_db);
        cp.ratio = c(cp.ratio, 1.0, 20.0, cd.ratio);
        cp.attack_ms = c(cp.attack_ms, 0.1, 100.0, cd.attack_ms);
        cp.release_ms = c(cp.release_ms, 10.0, 1000.0, cd.release_ms);
        cp.knee_db = c(cp.knee_db, 0.0, 24.0, cd.knee_db);
        self.sat_wet = c(self.sat_wet, 0.0, 1.0, d.sat_wet);
        self.exciter_db = c(self.exciter_db, -100.0, -6.0, d.exciter_db);
        self.leveler_target_db = c(self.leveler_target_db, -36.0, -6.0, d.leveler_target_db);
        self.leveler_range_db = c(self.leveler_range_db, 0.0, 12.0, d.leveler_range_db);
        self.limiter_ceiling_db = c(self.limiter_ceiling_db, -12.0, 0.0, d.limiter_ceiling_db);
        self
    }

    /// Read the four friendly controls back out of the parameters.
    pub fn simple(&self) -> SimpleControls {
        SimpleControls {
            noise_removal: ((self.atten_limit_db - 10.0) / 50.0).clamp(0.0, 1.0),
            sensitivity: ((20.0 - self.gate.open_margin_db) / 14.0).clamp(0.0, 1.0),
            richness: ((self.eq.warmth_db - 1.0) / 5.0).clamp(0.0, 1.0),
            loudness: ((self.leveler_target_db + 24.0) / 12.0).clamp(0.0, 1.0),
        }
    }

    /// Apply the four friendly controls (each 0..1).
    pub fn apply_simple(&mut self, s: SimpleControls) {
        let s = s.clamped();
        self.atten_limit_db = 10.0 + 50.0 * s.noise_removal;
        self.gate.open_margin_db = 20.0 - 14.0 * s.sensitivity;
        self.gate.vad_open = 0.75 - 0.4 * s.sensitivity;
        self.gate.vad_stay = (self.gate.vad_open - 0.15).max(0.1);
        // Richness is body and warmth (low shelf, gentle harmonics) with only a little presence:
        // turning it up must never turn up hiss.
        self.eq.warmth_db = 1.0 + 5.0 * s.richness;
        self.eq.presence_db = 1.0 + 2.0 * s.richness;
        if self.sat_enabled {
            self.sat_wet = 0.1 + 0.2 * s.richness;
        }
        self.leveler_target_db = -24.0 + 12.0 * s.loudness;
    }
}

/// The four Simple-mode controls, each 0..1.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SimpleControls {
    pub noise_removal: f32,
    pub sensitivity: f32,
    pub richness: f32,
    pub loudness: f32,
}

impl SimpleControls {
    pub fn clamped(self) -> Self {
        let c = |v: f32| {
            if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                0.5
            }
        };
        Self {
            noise_removal: c(self.noise_removal),
            sensitivity: c(self.sensitivity),
            richness: c(self.richness),
            loudness: c(self.loudness),
        }
    }
}

/// A named preset as stored on disk (`%APPDATA%\Resona\presets\*.json`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub builtin: bool,
    pub params: EngineParams,
}

impl Preset {
    pub fn from_json(s: &str) -> anyhow::Result<Self> {
        let mut p: Preset = serde_json::from_str(s)?;
        anyhow::ensure!(
            p.id.len() <= 64 && p.name.len() <= 64,
            "preset id/name too long"
        );
        anyhow::ensure!(!p.id.is_empty(), "empty preset id");
        p.params = p.params.sanitized();
        Ok(p)
    }
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("preset serializes")
    }
}

fn preset(id: &str, name: &str, desc: &str, f: impl FnOnce(&mut EngineParams)) -> Preset {
    let mut p = EngineParams::default();
    f(&mut p);
    Preset {
        id: id.into(),
        name: name.into(),
        description: desc.into(),
        builtin: true,
        params: p,
    }
}

/// The built-in presets, in display order. The first is the default.
pub fn builtin_presets() -> Vec<Preset> {
    vec![
        preset(
            "quiet-room",
            "Quiet room",
            "The reference sound: balanced removal for a home office.",
            |_| {},
        ),
        preset(
            "cafe",
            "Café",
            "Strong noise removal for chatter, cups and espresso machines.",
            |p| {
                p.atten_limit_db = 50.0;
                p.gate.open_margin_db = 12.0;
                p.gate.vad_open = 0.6;
                p.gate.vad_stay = 0.45;
                // Background voices are the noise here: ignore anything well below the user.
                p.gate.talker_rel_db = 16.0;
                p.eq.boxy_enabled = true;
                // Removing babble also removes 3–5 dB of the user's speech energy; give the
                // leveler room to restore it (eval: café loudness −20.6 → −19.1 LUFS).
                p.leveler_range_db = 12.0;
            },
        ),
        preset(
            "co-working",
            "Co-working",
            "Removes nearby voices and keyboards; tighter auto-mute.",
            |p| {
                p.atten_limit_db = 40.0;
                p.gate.open_margin_db = 12.0;
                p.gate.vad_open = 0.55;
                p.gate.hold_ms = 350.0;
                p.gate.talker_rel_db = 18.0;
            },
        ),
        preset(
            "speaker",
            "Speaker mode",
            "For laptop speakers: keeps Teams/Zoom echo cancellation happy.",
            |p| {
                p.sat_enabled = false;
                p.comp.ratio = 2.0;
                p.comp.threshold_db = -20.0;
                p.gate.range_db = -15.0;
                p.hp_hz = 100.0;
            },
        ),
        preset(
            "bluetooth",
            "Bluetooth",
            "Tuned for 16 kHz hands-free headsets.",
            |p| {
                p.eq.air_enabled = false;
                p.eq.presence_db = 4.0;
                p.eq.presence_hz = 3000.0;
                p.deesser_enabled = false;
                p.hp_hz = 100.0;
            },
        ),
        preset(
            "studio",
            "Studio",
            "DeepFilterNet3 full model (+20 ms) and broadcast compression.",
            |p| {
                p.denoiser = DenoiserKind::Dfn3;
                p.comp.ratio = 4.0;
                p.comp.threshold_db = -26.0;
            },
        ),
        preset(
            "battery",
            "Battery saver",
            "RNNoise: a fraction of the CPU, still clean.",
            |p| {
                p.denoiser = DenoiserKind::Rnnoise;
                p.sat_enabled = false;
            },
        ),
    ]
}

/// Default ("Quiet room" with the spec's default parameters).
pub fn default_preset_id() -> &'static str {
    "quiet-room"
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn presets_roundtrip() {
        for p in builtin_presets() {
            let j = p.to_json();
            let q = Preset::from_json(&j).unwrap();
            assert_eq!(p.params.sanitized(), q.params);
        }
    }
    #[test]
    fn simple_roundtrip() {
        let mut p = EngineParams::default();
        let s = SimpleControls {
            noise_removal: 0.3,
            sensitivity: 0.8,
            richness: 0.6,
            loudness: 0.4,
        };
        p.apply_simple(s);
        let r = p.simple();
        assert!((r.noise_removal - 0.3).abs() < 1e-5);
        assert!((r.sensitivity - 0.8).abs() < 1e-5);
        assert!((r.richness - 0.6).abs() < 1e-5);
        assert!((r.loudness - 0.4).abs() < 1e-5);
    }
    #[test]
    fn sanitize_rejects_garbage() {
        let mut p = EngineParams::default();
        p.comp.ratio = f32::NAN;
        p.hp_hz = 1e9;
        let s = p.sanitized();
        assert_eq!(s.comp.ratio, 3.0);
        assert_eq!(s.hp_hz, 300.0);
    }
    #[test]
    fn partial_json_uses_defaults() {
        let p =
            Preset::from_json(r#"{"id":"x","name":"X","params":{"atten_limit_db":20}}"#).unwrap();
        assert_eq!(p.params.atten_limit_db, 20.0);
        assert_eq!(p.params.comp, CompParams::default());
    }
}
