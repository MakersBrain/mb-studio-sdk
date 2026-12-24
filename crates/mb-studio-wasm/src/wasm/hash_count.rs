// SPDX-License-Identifier: AGPL-3.0-or-later
//! The export of a test build (feature `hash-count`, story E2-35), apart from
//! `bindings.rs`, whose exports are the package's and which
//! `tests/engine_api.rs` reads.
use wasm_bindgen::prelude::*;

/// How many resources the module has hashed: the store's puts and the hash
/// checks of document validation.
#[wasm_bindgen(js_name=resourceHashCount)]
pub fn resource_hash_count() -> f64 {
    super::resource_hash_count() as f64
}
