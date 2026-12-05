//! Developer tooling shared by the `cargo xtask` binary and the live integration tests.

pub mod fixtures;
pub mod icon;
pub mod testenv;

use std::path::PathBuf;

/// Root directory of the Cargo workspace.
pub fn workspace_root() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest.parent().map(PathBuf::from).unwrap_or(manifest)
}
