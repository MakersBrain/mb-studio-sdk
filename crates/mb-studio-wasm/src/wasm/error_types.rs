// SPDX-License-Identifier: AGPL-3.0-or-later
//! The TypeScript type of the error every export throws (story E2-36), the
//! wire error of section 8.2 of the architecture review plan, as mb-studio's
//! `EngineError` reads it, and the union of its codes, which
//! `tests/engine_errors.rs` checks against `ErrorCode::ALL`. It is declared
//! here and not in `bindings.rs`, whose `#[wasm_bindgen]` items are all
//! exported functions (`tests/engine_api.rs` reads them).
use wasm_bindgen::prelude::*;

#[wasm_bindgen(typescript_custom_section)]
const ERROR_TYPES: &str = r#"
/** Where an error is: indices and a JSON pointer, never a value from the request. */
export interface StudioErrorDetails {
    /** Index of the item in the request: a label of a sheet, or a zone selection of a zone batch. */
    item?: number;
    /** Index of the page in the request, such as a page of a PDF. */
    page?: number;
    /** Index of the action in a protocol plan; the Studio module never sets it. */
    action?: number;
    /** A JSON pointer into the document, such as `/elements/3`. */
    field?: string;
    /** The printer dots a QR code fitted to its box needs at least, for `render.qr_too_small`. */
    dots?: number;
    /** The limit a print job is over, for `print.too_large`: the whole request or one document; or the limit an isolated PDF import ran out of, for `pdf.too_large`: the PDF module's memory or the import's time. */
    limit?: "request" | "document" | "memory" | "time";
    /** The bytes of the request or the document over the limit, for `print.too_large`. */
    bytes?: number;
    /** The limit in bytes, for `print.too_large`. */
    limitBytes?: number;
}

/** Every code the exports throw, in the order of fixtures/engine-errors.json. */
export type StudioErrorCode =
    | "request.too_large"
    | "request.invalid_json"
    | "request.empty_batch"
    | "request.too_many_documents"
    | "document.invalid"
    | "document.limit_exceeded"
    | "render.too_large"
    | "render.resource"
    | "render.barcode"
    | "render.qr"
    | "render.qr_too_small"
    | "render.font"
    | "template.unclosed"
    | "template.unknown_field"
    | "template.unknown_transform"
    | "template.too_large"
    | "template.invalid_value"
    | "materialize.invalid_document"
    | "materialize.template"
    | "materialize.limit_exceeded"
    | "batch.no_zones"
    | "batch.duplicate_zone"
    | "batch.unknown_zone"
    | "sheet.invalid_dpi"
    | "sheet.empty_job"
    | "sheet.empty_layout"
    | "sheet.invalid_layout_id"
    | "sheet.invalid_paper"
    | "sheet.invalid_grid"
    | "sheet.slot_outside_paper"
    | "sheet.overlapping_slots"
    | "sheet.invalid_first_slot"
    | "sheet.label_size_mismatch"
    | "sheet.raster_too_large"
    | "sheet.limit_exceeded"
    | "sheet.geometry_overflow"
    | "sheet.invalid_document"
    | "sheet.render_failed"
    | "pdf.too_large"
    | "pdf.encrypted"
    | "pdf.invalid"
    | "pdf.empty"
    | "laposte.unknown_format"
    | "laposte.not_a4"
    | "laposte.no_stamps"
    | "resource.missing"
    | "resource.hash_mismatch"
    | "resource.too_large"
    | "resource.store_full"
    | "print.too_large"
    | "export.unsupported"
    | "render.unsupported"
    | "layout.font_unreadable"
    | "layout.font_too_large"
    | "layout.out_of_range"
    | "layout.bitmap_pending";

/**
 * What every export that can fail throws: a plain object of version 1, a dotted lower-case code of
 * fixtures/engine-errors.json, the code's fixed English message and, where it helps, details.
 */
export interface StudioError {
    version: 1;
    code: StudioErrorCode;
    message: string;
    details?: StudioErrorDetails;
}
"#;
