// SPDX-License-Identifier: AGPL-3.0-or-later
//! The TypeScript types of what `exportDocument` returns (story E4-24): the
//! file with its notices, and the notice, in the shape of the wire error,
//! with the union of its codes, which `tests/engine_errors.rs` checks
//! against `NoticeCode::ALL`. They are declared here and not in
//! `bindings.rs`, whose `#[wasm_bindgen]` items are all exported functions
//! (`tests/engine_api.rs` reads them).
use wasm_bindgen::prelude::*;

#[wasm_bindgen(typescript_custom_section)]
const EXPORT_TYPES: &str = r#"
/** Every code an export's notices have, in the order of `noticeCodes` in fixtures/engine-errors.json. */
export type StudioNoticeCode =
    | "export.font_outlined"
    | "export.font_unembeddable";

/** What a notice is about. Unlike an error's details, they may hold a value from the document. */
export interface StudioNoticeDetails {
    /** The family of the document's font, as the document names it, at most 128 code points (`[...font].length`), for `export.font_outlined` and `export.font_unembeddable`. */
    font?: string;
}

/**
 * What a file could not keep as its document asks (story E4-24), in the shape of `StudioError`: `export.font_outlined`
 * when text in the font family of `details.font` is drawn as outlines because the font does not allow embedding, and
 * `export.font_unembeddable` when it is because the file cannot embed the font, such as one with malformed tables.
 * The message holds `{font}`, for the host to replace with that family.
 */
export interface StudioNotice {
    version: 1;
    code: StudioNoticeCode;
    message: string;
    details: StudioNoticeDetails;
}

/**
 * What `exportDocument` returns (story E4-24, decision 23 of the E4 stories): the file's bytes, copied once, and its
 * notices, each once, in the order the pages first meet them.
 */
export interface ExportedFile {
    bytes: Uint8Array;
    notices: StudioNotice[];
}
"#;
