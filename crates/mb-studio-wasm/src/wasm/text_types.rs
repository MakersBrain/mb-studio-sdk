// SPDX-License-Identifier: AGPL-3.0-or-later
//! The TypeScript type of what `measureText` returns (story E4-14, decisions
//! 19 and 23 of the E4 stories). It is declared here and not in `bindings.rs`, whose
//! `#[wasm_bindgen]` items are all exported functions (`tests/engine_api.rs`
//! reads them).
use wasm_bindgen::prelude::*;

#[wasm_bindgen(typescript_custom_section)]
const TEXT_TYPES: &str = r#"
/**
 * What `measureText` returns (story E4-14, decisions 19 and 23 of the E4 stories). `metrics` is the JSON of mb-studio's
 * `TextMetrics`; with `table: true` in the request, its `table` holds the editor's table's lines, `layouts` and
 * `cached`, and no clusters. `clusters`, present only with `table: true`, holds the table's clusters, six numbers a
 * cluster in the table's order (line by line, each line's left to right): its UTF-16 start and end, the index of its
 * line, its x and its advance in micrometres (the layout's `f32`, exactly), and its flags, a sum of bits (1 right to
 * left, 2 space, 4 word start, 8 soft wrap, 16 ligature continuation, 32 missing, 64 control). `cells`, present only
 * when a piece is in the built-in bitmap face (decision 19), holds those pieces' cells in the metrics' order (line by
 * line, each line's pieces in order, each piece's cells left to right), eight bytes a cell: its rows, top first, the
 * least significant bit of each leftmost; a character outside ASCII is eight zeros. Each such piece's `bitmap` gives
 * the index of its first cell, `first`, and how many it has, `count`.
 */
export interface MeasuredText {
    metrics: string;
    clusters?: Float64Array;
    cells?: Uint8Array;
}
"#;
