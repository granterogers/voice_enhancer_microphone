//! Preset import must never panic, and anything it accepts must round-trip and sanitize to finite,
//! in-range parameters.
#![no_main]
use libfuzzer_sys::fuzz_target;
use resona_engine::Preset;

fuzz_target!(|data: &[u8]| {
    let Ok(s) = std::str::from_utf8(data) else {
        return;
    };
    if let Ok(p) = Preset::from_json(s) {
        let q = p.params.sanitized();
        assert!(q.input_trim_db.is_finite() && q.atten_limit_db.is_finite());
        let json = p.to_json();
        let back = Preset::from_json(&json).expect("round-trip");
        assert_eq!(back.id, p.id);
    }
});
