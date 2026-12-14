//! Calibrate's talking step waits for the user's first word instead of a fixed 3 s window.

use resona_engine::offline::OfflineSession;
use resona_engine::{CalibrationPhase, DenoiserKind, EngineParams};

const FS: usize = 48_000;

/// Quiet room: deterministic white noise around -60 dBFS.
fn room(secs: f32) -> Vec<f32> {
    let mut x: u32 = 0x1234_5678;
    (0..(secs * FS as f32) as usize)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((x >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.002
        })
        .collect()
}

/// A voice-band "talker" around -20 dBFS.
fn talk(secs: f32) -> Vec<f32> {
    (0..(secs * FS as f32) as usize)
        .map(|i| {
            let t = i as f32 / FS as f32;
            0.09 * ((2.0 * std::f32::consts::PI * 520.0 * t).sin()
                + 0.6 * (2.0 * std::f32::consts::PI * 1310.0 * t).sin())
        })
        .collect()
}

/// Denoiser off: a steady test tone is exactly what it's built to remove.
fn session() -> OfflineSession {
    let p = EngineParams {
        denoiser: DenoiserKind::Off,
        ..EngineParams::default()
    };
    OfflineSession::new(p, false).unwrap()
}

#[test]
fn a_late_start_is_still_measured() {
    // The talking step starts reading `speech` 3 s in (after the quiet step): 6 s more of silence
    // (the user reading ahead, clearing their throat), then they talk.
    let mut speech = room(9.0);
    speech.extend(talk(6.0));
    let mut s = session();
    let trim = s.calibrate_with_speech(&room(3.0), &speech);
    let st = s.controller.status();
    assert_eq!(st.calibration, CalibrationPhase::Done);
    assert!(
        st.calib_talker_db.is_finite() && st.calib_talker_db > st.calib_floor_db + 20.0,
        "talker {} floor {}",
        st.calib_talker_db,
        st.calib_floor_db
    );
    assert!(trim.abs() < 6.0, "trim {trim}");
    assert_eq!(st.calib_progress, 1.0);
}

#[test]
fn silence_ends_with_nothing_learned_about_the_voice() {
    let mut s = session();
    let trim = s.calibrate_with_speech(&room(3.0), &room(30.0));
    let st = s.controller.status();
    assert_eq!(
        st.calibration,
        CalibrationPhase::Done,
        "gave up after the wait"
    );
    assert!(st.calib_talker_db.is_nan());
    assert_eq!(trim, 0.0);
    assert!(st.calib_floor_db.is_finite(), "the room was still measured");
}
