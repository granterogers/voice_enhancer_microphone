# Third-party code

## `deep_filter/` — libDF (DeepFilterNet)

* Source: <https://github.com/Rikorose/DeepFilterNet>, directory `libDF/` (`main`, matching tag v0.5.6).
* Licence: MIT OR Apache-2.0 (both licence texts are in this directory).
* Why vendored: the crates.io `deep_filter` package stops at 0.2.5 (DeepFilterNet2 era). Current libDF
  is only available as a git dependency, and git dependencies drag optional git-only crates (hdf5)
  into the lockfile.
* Changes: trimmed to `lib.rs`, `tract.rs`, `transforms.rs`, `logging.rs`; removed the dataset, C-API
  and WASM module declarations; new `Cargo.toml` with only the `tract` feature set, pinned to the
  tract version upstream's lockfile uses (`=0.21.4`); added a crate-level lint allowance. No
  algorithmic changes.
* Formatting and lints are not enforced on this directory (`cargo fmt`/`clippy` in CI target the
  Resona crates).
