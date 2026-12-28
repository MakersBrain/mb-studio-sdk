// SPDX-License-Identifier: AGPL-3.0-or-later
//! The TypeScript types of the rasters that the PDF module's `normalizePdf`
//! and `extractLaPostePdf` return, and of the v6 content that `importPdf` and
//! `importLaPoste` return (story E3-05). They are declared here and not in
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

/** A width and a height in micrometres, a `Size` of the v6 schema. */
export interface ImportedSize {
    width: number;
    height: number;
}

/**
 * An image an import made, with its bytes, ready for `putResource` and the blob store: a grey PNG whose pixel density
 * is the import's dpi. `resource` is a `Resource` of the v6 schema without `dataBase64` or a name; its `sha256` is that
 * of `bytes`. An `ImportedResource` of mb-studio's engine contract.
 */
export interface ImportedResource {
    resource: {
        sha256: string;
        mediaType: "image/png";
        byteLength: number;
    };
    bytes: Uint8Array;
}

/**
 * The image element of an imported page, an image `Element` of the v6 schema: it covers the page, stretched to it, and
 * shows the resource of hash `resource`. Its id, `pdf-page-<page>`, comes from the page, so that an import gives the
 * same ids each time; the editor gives the element a new id when it inserts it, as for a paste.
 */
export interface ImportedImage {
    type: "image";
    id: string;
    resource: string;
    fit: "stretch";
    locked: boolean;
    opacity: number;
    visible: boolean;
    transform: { x: number; y: number; width: number; height: number; rotation: number };
}

/** A page of the PDF, counted from 1, of its size, rendered as one image element: an `ImportedPage` of mb-studio. */
export interface ImportedPage {
    sourcePage: number;
    size: ImportedSize;
    elements: ImportedImage[];
}

/**
 * What `importPdf` returns, an `ImportedContent` of mb-studio's engine contract: the pages asked for, in their order,
 * and the resources their images show, each once, in the order they first appear.
 */
export interface ImportedContent {
    pages: ImportedPage[];
    resources: ImportedResource[];
}

/**
 * A stamp `importLaPoste` returns, a `LaPosteStamp` of mb-studio's engine contract: its page and its slot on the
 * sheet, both counted from 1, its size, 63.5 by 33.9 mm, and its grey pixels as a PNG.
 */
export interface ImportedStamp {
    sourcePage: number;
    slot: number;
    size: ImportedSize;
    image: ImportedResource;
}
"#;
