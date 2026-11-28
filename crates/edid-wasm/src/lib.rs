//! Thin wasm-bindgen layer over `edid-core`. No EDID logic lives here.

use wasm_bindgen::prelude::*;

/// Crate version, so the frontend can show which generator built a file.
#[wasm_bindgen]
pub fn version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}
