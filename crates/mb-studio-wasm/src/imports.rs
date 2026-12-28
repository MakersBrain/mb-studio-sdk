// SPDX-License-Identifier: AGPL-3.0-or-later
//! The imports of v6 (story E3-05), in the PDF module: [`import_pdf`], which
//! `Engine.importPdf` calls, and [`import_laposte`], `Engine.importLaPoste`.
//! They return what the editor inserts, in v6 terms: pages of image elements
//! and La Poste stamps whose images are grey PNGs, each with its bytes and
//! its SHA-256, ready for `putResource` and the blob store, where
//! `normalizePdf` and `extractLaPostePdf` return grey pixels that the editor
//! encodes as PNGs itself.
//!
//! Both render the PDF with the version-neutral
//! `mb_studio_render::import::pdf`, which `normalizePdf` and
//! `extractLaPostePdf` render with too, within the limits of those two
//! ([`crate::normalize_pdf`]): 16 MiB of input (`request.too_large`), 8 MiB of
//! PDF, 100 pages, and 33,554,432 pixels, a quarter of the 128 MiB output
//! limit, for one page and for all the pages rendered (`pdf.too_large`). A page `importPdf` returns is an image, so its
//! pixels stay within the 25 megapixels of an image the renderer draws too,
//! and its size within the 100 m of a v6 page. Each page is dropped once its
//! PNG is made, or its stamps cut and encoded.
use mb_studio_render::import::{self, ImportError, ImportedContent, LaPosteStamp};
use mb_studio_render::v5::pdf_import;
use std::num::NonZeroU16;

use crate::{
    ErrorCode, ErrorDetails, StudioError, invalid_json, laposte_error, pdf_error, pdf_limits,
    processing_limits,
};

/// The dpi of `importLaPoste` without one: 203, that of the thermal printers.
pub const DEFAULT_LAPOSTE_DPI: u16 = 203;

/// `PdfImportOptions` of mb-studio's `engine/engine.ts`.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct PdfImportOptionsWire {
    dpi: NonZeroU16,
    #[serde(default)]
    pages: Option<Vec<u32>>,
}

/// `LaPosteImportOptions` of mb-studio's `engine/engine.ts`.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct LaPosteImportOptionsWire {
    format: String,
    #[serde(default)]
    dpi: Option<NonZeroU16>,
    #[serde(default)]
    pages: Option<Vec<u32>>,
}

/// The options of an import, after the PDF's bytes are checked against the
/// input limit: `request.invalid_json` for options that do not parse, and
/// for an empty `pages`, which would import nothing.
fn options<T: serde::de::DeserializeOwned>(
    options_json: &str,
    pages: impl FnOnce(&T) -> Option<&[u32]>,
) -> Result<T, StudioError> {
    let options: T = serde_json::from_str(options_json).map_err(invalid_json)?;
    if pages(&options).is_some_and(<[u32]>::is_empty) {
        return Err(StudioError::new(
            ErrorCode::RequestInvalidJson,
            "an import of no page",
        ));
    }
    Ok(options)
}

/// An import refused: the PDF's and the extraction's codes, as
/// `normalizePdf` and `extractLaPostePdf` give them; `request.invalid_json`,
/// with the index in `pages`, for a listed page that is 0, listed twice or
/// not in the PDF; `pdf.too_large`, with the page's index, for a page over
/// 100 m, and `pdf.invalid` for one under a micrometre; `pdf.too_large` for
/// an image over the 50 MiB of a resource.
fn import_error(error: ImportError) -> StudioError {
    let text = error.to_string();
    let page_index = |page: u32| usize::try_from(page.saturating_sub(1)).unwrap_or(usize::MAX);
    match error {
        ImportError::Pdf(error) => pdf_error(error),
        ImportError::LaPoste(error) => laposte_error(error),
        ImportError::Page { item } => StudioError::new(ErrorCode::RequestInvalidJson, text)
            .with_details(ErrorDetails::item(item)),
        ImportError::PageSize { page, too_large } => StudioError::new(
            if too_large {
                ErrorCode::PdfTooLarge
            } else {
                ErrorCode::PdfInvalid
            },
            text,
        )
        .with_details(ErrorDetails::page(page_index(page))),
        ImportError::ImageTooLarge => StudioError::new(ErrorCode::PdfTooLarge, text),
    }
}

/// `Engine.importPdf`: the pages of a PDF that `optionsJson`
/// (`PdfImportOptions`, `{"dpi": 300, "pages": [1]}`) names, counted from 1
/// and in their order, or every page, rendered at its `dpi` as
/// `normalizePdf` renders them. Each page has its size in micrometres and one
/// image element that covers it, stretched to it, whose resource is the
/// page's grey pixels as a PNG of that dpi; the element's id is
/// `pdf-page-<page>`, and the editor gives it a new id when it inserts it, as
/// for a paste. The resources are each once, by hash.
///
/// # Errors
///
/// The first fault: `request.too_large` for PDF bytes over the input limit;
/// `request.invalid_json` for options that do not parse or an empty `pages`;
/// the PDF import's codes; `request.invalid_json`, with the index in `pages`,
/// for a listed page that is 0, listed twice or past the last page; then for
/// each page `pdf.too_large` over the pixel limits, and `pdf.too_large` or
/// `pdf.invalid`, with the page, for a size the model cannot hold.
pub fn import_pdf(bytes: Vec<u8>, options_json: &str) -> Result<ImportedContent, StudioError> {
    let limits = pdf_limits(&bytes)?;
    let options: PdfImportOptionsWire = options(options_json, |options: &PdfImportOptionsWire| {
        options.pages.as_deref()
    })?;
    let mut limits = pdf_import::import_limits(&limits);
    limits.max_page_pixels = limits
        .max_page_pixels
        .min(processing_limits().max_resource_pixels);
    import::pdf::import(bytes, options.dpi.get(), options.pages.as_deref(), &limits)
        .map_err(import_error)
}

/// `Engine.importLaPoste`: the occupied stamps of the La Poste sheet format
/// of `optionsJson` (`LaPosteImportOptions`, `{"format": "L24A", "dpi": 203,
/// "pages": [1]}`, `dpi` 203 when absent) on the pages it names, counted from
/// 1 and in their order, or on every page, page by page in slot order: the
/// page and slot of each, both from 1, its size, 63.5 by 33.9 mm, and its
/// grey pixels as a PNG of that dpi, which decodes to the pixels
/// `extractLaPostePdf` returns for the stamp.
///
/// # Errors
///
/// The first fault: `request.too_large` for PDF bytes over the input limit;
/// `request.invalid_json` for options that do not parse or an empty `pages`;
/// `laposte.unknown_format`, before the PDF is read; the PDF import's codes;
/// `request.invalid_json` for a listed page as for [`import_pdf`]; then for
/// each page `pdf.too_large` over the pixel limits and `laposte.not_a4`, with
/// the page; and `laposte.no_stamps` when the pages hold none.
pub fn import_laposte(
    bytes: Vec<u8>,
    options_json: &str,
) -> Result<Vec<LaPosteStamp>, StudioError> {
    let limits = pdf_limits(&bytes)?;
    let options: LaPosteImportOptionsWire =
        options(options_json, |options: &LaPosteImportOptionsWire| {
            options.pages.as_deref()
        })?;
    let dpi = options.dpi.map_or(DEFAULT_LAPOSTE_DPI, NonZeroU16::get);
    import::laposte::import(
        bytes,
        &options.format,
        dpi,
        options.pages.as_deref(),
        &pdf_import::import_limits(&limits),
    )
    .map_err(import_error)
}
