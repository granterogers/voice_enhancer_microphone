//! The user's voiceprints for "only my voice", one per microphone, in `voiceprints.json` in the
//! app's data directory. A voiceprint is 512 numbers describing how a voice sounds; it can't be
//! turned back into audio, it never leaves the PC, and "Forget my voice" deletes the file.

use crate::settings::write_atomic;
use resona_engine::voiceid::Voiceprint;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct VoiceStore {
    dir: Option<PathBuf>,
    /// Microphone name → voiceprint.
    prints: BTreeMap<String, Voiceprint>,
}

impl VoiceStore {
    pub fn path(dir: &Path) -> PathBuf {
        dir.join("voiceprints.json")
    }

    /// Load from `dir` (missing or unreadable → none learned yet).
    pub fn load(dir: &Path) -> Self {
        let prints = std::fs::read_to_string(Self::path(dir))
            .ok()
            .and_then(|s| serde_json::from_str::<BTreeMap<String, Voiceprint>>(&s).ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|(_, p)| p.emb.len() == resona_ai::speaker::EMB_DIM)
            .collect();
        Self {
            dir: Some(dir.to_path_buf()),
            prints,
        }
    }

    pub fn get(&self, mic: &str) -> Option<&Voiceprint> {
        self.prints.get(mic)
    }

    /// Add what was just learned on `mic`: merged with an earlier voiceprint from the same mic,
    /// otherwise new. Returns the voiceprint now in use.
    pub fn learn(&mut self, mic: &str, p: Voiceprint) -> Voiceprint {
        let merged = match self.prints.get(mic) {
            Some(old) => old.merged(&p),
            None => p,
        };
        self.prints.insert(mic.to_string(), merged.clone());
        self.save();
        merged
    }

    /// Forget every voiceprint (and delete the file).
    pub fn forget(&mut self) {
        self.prints.clear();
        if let Some(d) = &self.dir {
            let _ = std::fs::remove_file(Self::path(d));
        }
    }

    pub fn is_empty(&self) -> bool {
        self.prints.is_empty()
    }

    fn save(&self) {
        let Some(d) = &self.dir else { return };
        match serde_json::to_string(&self.prints) {
            Ok(s) => {
                if let Err(e) = write_atomic(&Self::path(d), s.as_bytes()) {
                    log::warn!("couldn't save voiceprints: {e:#}");
                }
            }
            Err(e) => log::warn!("couldn't encode voiceprints: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vp(x: f32, secs: f32) -> Voiceprint {
        let mut emb = vec![0.0; resona_ai::speaker::EMB_DIM];
        emb[0] = x;
        emb[1] = (1.0 - x * x).sqrt();
        Voiceprint {
            emb,
            self_mean: 0.7,
            self_low: 0.65,
            speech_secs: secs,
        }
    }

    #[test]
    fn one_voiceprint_per_mic_saved_merged_and_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = VoiceStore::load(dir.path());
        assert!(s.is_empty());
        s.learn("Headset", vp(1.0, 5.0));
        s.learn("Laptop mic", vp(0.0, 4.0));
        // A second enrolment on the same mic is merged, weighted by speech.
        let m = s.learn("Headset", vp(0.0, 5.0));
        assert!((m.emb[0] - m.emb[1]).abs() < 1e-5, "{:?}", &m.emb[..2]);
        assert_eq!(m.speech_secs, 10.0);
        let again = VoiceStore::load(dir.path());
        assert_eq!(again.get("Headset"), Some(&m));
        assert!(again.get("Laptop mic").is_some());
        assert!(again.get("USB mic").is_none());
        let mut again = again;
        again.forget();
        assert!(!VoiceStore::path(dir.path()).exists());
        assert!(VoiceStore::load(dir.path()).is_empty());
    }
}
