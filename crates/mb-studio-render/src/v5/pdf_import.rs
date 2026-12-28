// SPDX-License-Identifier: AGPL-3.0-or-later
//! Memory-safe, pure-Rust PDF normalization for native and browser/WASM callers.
//!
//! The normalization moved to the version-neutral [`crate::import::pdf`]
//! (story E3-05); this module re-exports its error and wraps it under the
//! names and limits it has always had.
pub use crate::import::pdf::PdfImportError;
use crate::import::pdf::{self, Limits};
use crate::v5::{laposte::NormalizedPage, limits::ProcessingLimits};

/// Normalize PDF pages to opaque grayscale at an injected DPI.
pub fn normalize(
    bytes: Vec<u8>,
    dpi: u16,
    first_page_only: bool,
    max_pixels_per_page: u64,
) -> Result<Vec<NormalizedPage>, PdfImportError> {
    let limits = ProcessingLimits {
        max_canvas_pixels: max_pixels_per_page,
        max_total_pixels: max_pixels_per_page
            .saturating_mul(u64::from(ProcessingLimits::default().max_pages)),
        ..ProcessingLimits::default()
    };
    normalize_with_limits(bytes, dpi, first_page_only, &limits)
}

/// Normalize PDF pages with explicit bounds for untrusted encoded input,
/// parsed page count, raster work, and retained grayscale output.
pub fn normalize_with_limits(
    bytes: Vec<u8>,
    dpi: u16,
    first_page_only: bool,
    limits: &ProcessingLimits,
) -> Result<Vec<NormalizedPage>, PdfImportError> {
    pdf::normalize(bytes, dpi, first_page_only, &import_limits(limits))
}

/// The limits of [`crate::import::pdf`] that a PDF import reads of the
/// processing limits.
pub fn import_limits(limits: &ProcessingLimits) -> Limits {
    Limits {
        max_bytes: limits.max_resource_bytes,
        max_pages: limits.max_pages,
        max_page_pixels: limits.max_canvas_pixels,
        max_total_pixels: limits.max_total_pixels,
        max_grey_bytes: limits.max_output_bytes,
    }
}
