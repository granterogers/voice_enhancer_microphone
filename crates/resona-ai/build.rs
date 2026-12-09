use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-env-changed=RESONA_MODELS_DIR");
    let dir = std::env::var("RESONA_MODELS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../models/dl")
        });
    let dir = dir.canonicalize().unwrap_or(dir);
    println!("cargo:rustc-env=RESONA_BUILD_MODELS_DIR={}", dir.display());
    if std::env::var("CARGO_FEATURE_EMBED_MODELS").is_ok() {
        for f in [
            "DeepFilterNet3_ll_onnx.tar.gz",
            "DeepFilterNet3_onnx.tar.gz",
        ] {
            let p = dir.join(f);
            println!("cargo:rerun-if-changed={}", p.display());
            if !p.exists() {
                panic!(
                    "feature `embed-models` needs {} — run models/fetch.sh (or fetch.ps1) first",
                    p.display()
                );
            }
        }
    }
}
