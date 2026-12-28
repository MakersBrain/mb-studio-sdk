// SPDX-License-Identifier: AGPL-3.0-or-later
//! The La Poste stamps of v5: the version-neutral
//! [`crate::import::laposte`], which moved there from this module (story
//! E3-05, E2 question 2), under the names the v5 code and `mb-studio-wasm`
//! have always used.
pub use crate::import::laposte::{
    ExtractError, Format, NormalizedPage, STAMP_HEIGHT_UM, STAMP_WIDTH_UM, Stamp, extract, format,
};
