// SPDX-License-Identifier: AGPL-3.0-or-later
//! The TypeScript types of the rasters that the PDF module's `normalizePdf`
//! and `extractLaPostePdf` return. They are declared here and not in
//! `pdf_bindings.rs`, whose `#[wasm_bindgen]` items are all exported
//! functions (`tests/engine_api.rs` reads them).
use wasm_bindgen::prelude::*;

#[wasm_bindgen(typescript_custom_section)]
const PDF_TYPES: &str = r#"
/**
 * A PDF page rendered to grey pixels: one byte a pixel, 0 for black and 255 for white, row by row, `rasterWidth` by
 * `rasterHeight`. `page` and `sourcePage` both give the PDF page, counted from 1; the size is the page's, in
 * micrometres.
 */
export interface PdfPage {
    page: number;
    sourcePage: number;
    widthUm: number;
    heightUm: number;
    rasterWidth: number;
    rasterHeight: number;
    pixels: Uint8Array;
}

/** A La Poste stamp cut out of a PDF page: a `PdfPage` of the stamp's size, with its slot on the sheet, from 1. */
export interface LaPosteStamp extends PdfPage {
    slot: number;
}
"#;
