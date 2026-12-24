// SPDX-License-Identifier: AGPL-3.0-or-later
//! The TypeScript type of the error every export throws (story E2-36), the
//! wire error of section 8.2 of the architecture review plan, as mb-studio's
//! `EngineError` reads it. It is declared here and not in `bindings.rs`,
//! whose `#[wasm_bindgen]` items are all exported functions
//! (`tests/engine_api.rs` reads them).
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
}

/**
 * What every export that can fail throws: a plain object of version 1, a dotted lower-case code of
 * fixtures/engine-errors.json, the code's fixed English message and, where it helps, details.
 */
export interface StudioError {
    version: 1;
    code: string;
    message: string;
    details?: StudioErrorDetails;
}
"#;
