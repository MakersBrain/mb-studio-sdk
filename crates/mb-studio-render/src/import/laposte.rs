// SPDX-License-Identifier: AGPL-3.0-or-later
//! The stamps of a La Poste sheet: the formats of the sheets, and the crop
//! of each occupied slot out of an A4 page rendered to grey pixels (story
//! E3-05, lifted from `v5::laposte`, which re-exports it).
//!
//! With the `model` and `import-pdf` features, [`import`] renders a PDF's
//! pages with [`super::pdf`] and returns each stamp as a grey PNG, as
//! `Engine.importLaPoste` does.
use super::GrayRaster;
use std::fmt;

/// The grid of a sheet format, in micrometres from the page's top left
/// corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Format {
    /// Slots a row.
    pub columns: u8,
    /// Rows of slots.
    pub rows: u8,
    /// From the page's left edge to the first column.
    pub left_um: i64,
    /// From the page's top edge to the first row.
    pub top_um: i64,
    /// From one column to the next.
    pub column_pitch_um: i64,
    /// From one row to the next.
    pub row_pitch_um: i64,
}

/// A PDF page rendered to grey pixels, as [`super::pdf`] renders it.
#[derive(Debug, Clone)]
pub struct NormalizedPage {
    /// The page of the PDF, counted from 1.
    pub page: u32,
    /// The page's width.
    pub width_um: i64,
    /// The page's height.
    pub height_um: i64,
    /// The page's pixels.
    pub raster: GrayRaster,
}

/// A stamp cut out of a page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stamp {
    /// The page of the PDF, counted from 1.
    pub page: u32,
    /// The slot of the sheet, counted from 1 in reading order.
    pub slot: u16,
    /// The stamp's width, [`STAMP_WIDTH_UM`].
    pub width_um: i64,
    /// The stamp's height, [`STAMP_HEIGHT_UM`].
    pub height_um: i64,
    /// The stamp's pixels.
    pub raster: GrayRaster,
}

/// Why an extraction is refused. The texts are those `v5::laposte` gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtractError {
    /// A format [`format()`] does not know, as it was given.
    Format(String),
    /// A page that is not A4, within 1.5 mm.
    NotA4 {
        /// The page, counted from 1.
        page: u32,
        /// Its width.
        width_um: i64,
        /// Its height.
        height_um: i64,
    },
    /// A page numbered 0.
    PageNumber,
    /// A raster that does not hold its pixels.
    Raster,
    /// No occupied slot on any page.
    Empty,
}

impl fmt::Display for ExtractError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Format(code) => write!(f, "unknown La Poste format: {code}"),
            Self::NotA4 {
                page,
                width_um,
                height_um,
            } => write!(f, "page {page} is not A4: {width_um}x{height_um} um"),
            Self::PageNumber => f.write_str("source page provenance must be one-based"),
            Self::Raster => f.write_str("normalized page raster is invalid"),
            Self::Empty => f.write_str("no occupied stamps found"),
        }
    }
}

impl std::error::Error for ExtractError {}

/// A stamp's width: 63.5 mm.
pub const STAMP_WIDTH_UM: i64 = 63_500;
/// A stamp's height: 33.9 mm.
pub const STAMP_HEIGHT_UM: i64 = 33_900;

/// The grid of the sheet format `code`, whatever its case: `L24A` (also
/// `L24A_SHEET` and `SHEET`), `L24B`, `L21A`, `L18A`, `L16A`, `L14A` or
/// `L12A`.
pub fn format(code: &str) -> Option<Format> {
    Some(match code.to_ascii_uppercase().as_str() {
        "L24A" | "L24A_SHEET" | "SHEET" => f(3, 8, 7200, 13100, 66000, 33900),
        "L24B" => f(3, 8, 5000, 3500, 68250, 36700),
        "L21A" => f(3, 7, 7200, 17200, 66000, 38100),
        "L18A" => f(3, 6, 7200, 15100, 66000, 46600),
        "L16A" => f(2, 8, 22500, 13500, 101600, 33900),
        "L14A" => f(2, 7, 22500, 17200, 101600, 38100),
        "L12A" => f(2, 6, 22500, 25600, 101600, 42300),
        _ => return None,
    })
}
const fn f(
    columns: u8,
    rows: u8,
    left_um: i64,
    top_um: i64,
    column_pitch_um: i64,
    row_pitch_um: i64,
) -> Format {
    Format {
        columns,
        rows,
        left_um,
        top_um,
        column_pitch_um,
        row_pitch_um,
    }
}

/// The occupied stamps of the sheet format `code` on every page, page by
/// page in slot order.
///
/// # Errors
///
/// The first fault: an unknown format, then for each page in turn a page
/// numbered 0, a raster that does not hold its pixels or a page that is not
/// A4, and [`ExtractError::Empty`] when no slot is occupied.
pub fn extract(pages: &[NormalizedPage], code: &str) -> Result<Vec<Stamp>, ExtractError> {
    let fmt = format(code).ok_or_else(|| ExtractError::Format(code.into()))?;
    let mut out = Vec::new();
    for p in pages {
        stamps_of_page(p, fmt, &mut out)?;
    }
    if out.is_empty() {
        Err(ExtractError::Empty)
    } else {
        Ok(out)
    }
}

/// Pushes the occupied stamps of `fmt` on one page onto `out`, in slot
/// order: what [`extract`] does for each page.
///
/// # Errors
///
/// A page numbered 0, a raster that does not hold its pixels, or a page that
/// is not A4.
pub fn stamps_of_page(
    p: &NormalizedPage,
    fmt: Format,
    out: &mut Vec<Stamp>,
) -> Result<(), ExtractError> {
    if p.page == 0 {
        return Err(ExtractError::PageNumber);
    }
    if !p.raster.holds_its_pixels() {
        return Err(ExtractError::Raster);
    }
    if (p.width_um - 210_000).abs() > 1500 || (p.height_um - 297_000).abs() > 1500 {
        return Err(ExtractError::NotA4 {
            page: p.page,
            width_um: p.width_um,
            height_um: p.height_um,
        });
    }
    for slot in 0..fmt.columns as u16 * fmt.rows as u16 {
        let col = slot % fmt.columns as u16;
        let row = slot / fmt.columns as u16;
        let left = fmt.left_um + col as i64 * fmt.column_pitch_um;
        let top = fmt.top_um + row as i64 * fmt.row_pitch_um;
        let x0 = scale(left, p.raster.width, p.width_um);
        let y0 = scale(top, p.raster.height, p.height_um);
        let x1 = scale(left + STAMP_WIDTH_UM, p.raster.width, p.width_um);
        let y1 = scale(top + STAMP_HEIGHT_UM, p.raster.height, p.height_um);
        let raster = crop(&p.raster, x0, y0, x1, y1);
        if has_ink(&raster) {
            out.push(Stamp {
                page: p.page,
                slot: slot + 1,
                width_um: STAMP_WIDTH_UM,
                height_um: STAMP_HEIGHT_UM,
                raster,
            })
        }
    }
    Ok(())
}
fn scale(um: i64, pixels: u32, total: i64) -> u32 {
    ((um as i128 * pixels as i128 + total as i128 / 2) / total as i128).clamp(0, pixels as i128)
        as u32
}
fn crop(r: &GrayRaster, x0: u32, y0: u32, x1: u32, y1: u32) -> GrayRaster {
    let w = x1.saturating_sub(x0);
    let h = y1.saturating_sub(y0);
    let mut out = GrayRaster::new(w, h, 255);
    for y in 0..h {
        let src = ((y0 + y) * r.width + x0) as usize;
        let dst = (y * w) as usize;
        out.pixels[dst..dst + w as usize].copy_from_slice(&r.pixels[src..src + w as usize])
    }
    out
}
fn has_ink(r: &GrayRaster) -> bool {
    let inset = (r.width.min(r.height) as f64 * 0.02).round().max(1.0) as u32;
    if r.width <= 2 * inset || r.height <= 2 * inset {
        return false;
    }
    let mut n = 0usize;
    for y in inset..r.height - inset {
        for x in inset..r.width - inset {
            n += (r.pixels[(y * r.width + x) as usize] < 250) as usize
        }
    }
    let area = (r.width - 2 * inset) as usize * (r.height - 2 * inset) as usize;
    n >= 8.max((area as f64 * 0.001).round() as usize)
}

#[cfg(all(feature = "model", feature = "import-pdf"))]
pub use v6::import;

/// `Engine.importLaPoste`.
#[cfg(all(feature = "model", feature = "import-pdf"))]
mod v6 {
    use super::{ExtractError, format, stamps_of_page};
    use crate::import::content::size;
    use crate::import::{ImportError, ImportedResource, LaPosteStamp, grey_png, pdf, selection};

    /// The occupied stamps of the sheet format `code` on `pages` of a PDF,
    /// counted from 1 and in their order, or on every page, rendered at
    /// `dpi`: page by page in slot order, each with its size and its grey
    /// pixels as a PNG of `dpi`, which decodes to the pixels [`super::extract`]
    /// cuts. Each page is dropped once its stamps are cut and encoded.
    ///
    /// # Errors
    ///
    /// The first fault: an unknown format, before the PDF is read; the
    /// PDF's ([`pdf::render_pages`]); a listed page that is 0, listed twice
    /// or past the last page; then for each page in turn its rendering's or
    /// its extraction's (not A4); and no stamp on the pages.
    pub fn import(
        bytes: Vec<u8>,
        code: &str,
        dpi: u16,
        pages: Option<&[u32]>,
        limits: &pdf::Limits,
    ) -> Result<Vec<LaPosteStamp>, ImportError> {
        let fmt = format(code).ok_or_else(|| ExtractError::Format(code.into()))?;
        let mut out = Vec::new();
        let mut found = Vec::new();
        pdf::render_pages(
            bytes,
            dpi,
            limits,
            |count| selection(pages, count),
            |page| {
                stamps_of_page(&page, fmt, &mut found)?;
                drop(page);
                for stamp in found.drain(..) {
                    let png = grey_png(&stamp.raster, dpi)
                        .map_err(|_| ImportError::Pdf(pdf::PdfImportError::TooLarge))?;
                    // A stamp is 63.5 by 33.9 mm, which the model holds.
                    let size = size(stamp.width_um, stamp.height_um)
                        .ok_or(ImportError::Pdf(pdf::PdfImportError::Invalid))?;
                    out.push(LaPosteStamp {
                        source_page: stamp.page,
                        slot: stamp.slot,
                        size,
                        image: ImportedResource::png(png)?,
                    });
                }
                Ok(())
            },
        )?;
        if out.is_empty() {
            Err(ExtractError::Empty.into())
        } else {
            Ok(out)
        }
    }
}
