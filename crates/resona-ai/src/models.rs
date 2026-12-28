//! Locating model files.
//!
//! DeepFilterNet archives are either embedded at build time (feature `embed-models`) or loaded
//! from disk: `$RESONA_MODELS_DIR`, `<exe dir>/models`, or the build-time `models/dl` directory.
//! The frozen Silero VAD graph (1.3 MB, MIT) lives in the repository and is always embedded.

use std::path::PathBuf;

pub const DFN3_LL: &str = "DeepFilterNet3_ll_onnx.tar.gz";
pub const DFN3: &str = "DeepFilterNet3_onnx.tar.gz";
/// 3D-Speaker CAM++ (VoxCeleb, Apache-2.0) speaker-embedding model, ONNX from sherpa-onnx.
pub const CAMPP: &str = "3dspeaker_speech_campplus_sv_en_voxceleb_16k.onnx";

pub static SILERO_FROZEN: &[u8] = include_bytes!("../../../models/silero_vad_v6.2_16k_frozen.onnx");

#[cfg(feature = "embed-models")]
fn embedded(name: &str) -> Option<&'static [u8]> {
    match name {
        DFN3_LL => Some(include_bytes!(concat!(
            env!("RESONA_BUILD_MODELS_DIR"),
            "/DeepFilterNet3_ll_onnx.tar.gz"
        ))),
        DFN3 => Some(include_bytes!(concat!(
            env!("RESONA_BUILD_MODELS_DIR"),
            "/DeepFilterNet3_onnx.tar.gz"
        ))),
        CAMPP => Some(include_bytes!(concat!(
            env!("RESONA_BUILD_MODELS_DIR"),
            "/3dspeaker_speech_campplus_sv_en_voxceleb_16k.onnx"
        ))),
        _ => None,
    }
}

#[cfg(not(feature = "embed-models"))]
fn embedded(_name: &str) -> Option<&'static [u8]> {
    None
}

/// Candidate directories, in priority order.
pub fn search_dirs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Ok(d) = std::env::var("RESONA_MODELS_DIR") {
        v.push(PathBuf::from(d));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            v.push(dir.join("models"));
            v.push(dir.join("resources").join("models"));
        }
    }
    v.push(PathBuf::from(env!("RESONA_BUILD_MODELS_DIR")));
    v
}

/// Load model archive bytes by file name.
pub fn load(name: &str) -> anyhow::Result<std::borrow::Cow<'static, [u8]>> {
    if let Some(b) = embedded(name) {
        return Ok(std::borrow::Cow::Borrowed(b));
    }
    for d in search_dirs() {
        let p = d.join(name);
        if p.exists() {
            return Ok(std::borrow::Cow::Owned(std::fs::read(&p)?));
        }
    }
    anyhow::bail!(
        "model {name} not found (searched {:?}); run models/fetch.sh",
        search_dirs()
    )
}

/// True if the model can be loaded without error.
pub fn available(name: &str) -> bool {
    embedded(name).is_some() || search_dirs().iter().any(|d| d.join(name).exists())
}
