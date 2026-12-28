// SPDX-License-Identifier: AGPL-3.0-or-later
//! Memory-safe, pure-Rust PDF normalisation for native and browser/WASM
//! callers: a PDF's pages rendered to opaque grey pixels with hayro (story
//! E3-05, lifted from `v5::pdf_import`, which re-exports [`PdfImportError`]
//! and wraps [`normalize`]).
//!
//! [`render_pages`] renders the pages a caller picks, one at a time, within
//! [`Limits`] for the untrusted bytes, the page count, the raster work and
//! the grey pixels rendered. With the `model` feature, [`import`] returns the
//! pages as `Engine.importPdf` does.
//!
//! [`Limits`] do not bound what reading a PDF costs: hayro bounds neither the
//! bytes a stream inflates to nor the size of an image a page embeds, so a
//! PDF of a few kilobytes can take gigabytes of memory, or never finish. In
//! WebAssembly the PDF module of `mb-studio-wasm` bounds it: its memory stops
//! at 512 MiB, and the package's wrapper runs each call in a worker of its
//! own within a time limit (story E3-51). Natively nothing bounds it: a
//! native caller that takes untrusted PDFs runs the import in a child
//! process with a memory limit, such as `RLIMIT_AS` on Linux, and a timeout,
//! and kills it past them.
use super::GrayRaster;
use super::laposte::NormalizedPage;
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{RenderCache, RenderSettings};
use std::fmt;

/// Why a PDF is refused. The texts are those `v5::pdf_import` gave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PdfImportError {
    /// A PDF that names `/Encrypt`.
    Encrypted,
    /// A PDF hayro cannot read, or a page without a positive finite size.
    Invalid,
    /// A PDF without a page.
    Empty,
    /// A PDF, a resolution or a page over the limits, or a resolution or a
    /// limit of zero.
    TooLarge,
}

impl fmt::Display for PdfImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Encrypted => "encrypted/password-protected PDFs are unsupported",
            Self::Invalid => "PDF is malformed or unsupported",
            Self::Empty => "PDF contains no pages",
            Self::TooLarge => "PDF exceeds normalization limits",
        })
    }
}

impl std::error::Error for PdfImportError {}

/// The bounds of a PDF import: the v5 processing limits it reads
/// (`v5::limits::ProcessingLimits`, whose defaults these are).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Bytes of the PDF (`max_resource_bytes`).
    pub max_bytes: usize,
    /// Pages of the PDF (`max_pages`), whichever pages are rendered.
    pub max_pages: u32,
    /// Pixels of one rendered page (`max_canvas_pixels`).
    pub max_page_pixels: u64,
    /// Pixels of all the rendered pages (`max_total_pixels`).
    pub max_total_pixels: u64,
    /// Bytes of grey pixels of all the rendered pages (`max_output_bytes`).
    pub max_grey_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_bytes: 8 * 1024 * 1024,
            max_pages: 100,
            max_page_pixels: 100_000_000,
            max_total_pixels: 400_000_000,
            max_grey_bytes: 128 * 1024 * 1024,
        }
    }
}

/// Normalize PDF pages, or the first page only, to opaque grayscale at an
/// injected DPI, within `limits`.
///
/// # Errors
///
/// Those of [`render_pages`].
pub fn normalize(
    bytes: Vec<u8>,
    dpi: u16,
    first_page_only: bool,
    limits: &Limits,
) -> Result<Vec<NormalizedPage>, PdfImportError> {
    let mut pages = Vec::new();
    render_pages(
        bytes,
        dpi,
        limits,
        |count| {
            Ok(if first_page_only {
                vec![0]
            } else {
                (0..count).collect()
            })
        },
        |page| {
            pages.push(page);
            Ok(())
        },
    )?;
    Ok(pages)
}

/// Renders the pages of a PDF that `select` picks, given the PDF's page
/// count, as indices from 0 in the order to render them, each to opaque
/// grey pixels at `dpi`, and hands each to `each` before rendering the next.
/// A page is numbered from 1, as PDF viewers number it. The PDF is checked
/// before anything is parsed beyond its limits: its bytes, a `/Encrypt`,
/// then its page count, before `select` runs; and each page's pixels, and
/// the pixels and grey bytes of the pages so far, before it is rendered.
///
/// # Errors
///
/// The first fault, as [`PdfImportError`]: a `dpi` or a limit of 0 or more
/// bytes than `limits.max_bytes` (`TooLarge`), a PDF that names `/Encrypt`
/// (`Encrypted`), one hayro cannot read (`Invalid`), one without a page
/// (`Empty`) or of more pages than `limits.max_pages` (`TooLarge`); then
/// `select`'s; then for each page, a size that is not positive and finite
/// (`Invalid`), a raster under a pixel or over 65,535 pixels a side or the
/// pixel and byte limits (`TooLarge`), and `each`'s. An index past the last
/// page is `Invalid`.
pub fn render_pages<E: From<PdfImportError>>(
    bytes: Vec<u8>,
    dpi: u16,
    limits: &Limits,
    select: impl FnOnce(usize) -> Result<Vec<usize>, E>,
    mut each: impl FnMut(NormalizedPage) -> Result<(), E>,
) -> Result<(), E> {
    if dpi == 0
        || limits.max_bytes == 0
        || limits.max_page_pixels == 0
        || limits.max_total_pixels == 0
        || limits.max_pages == 0
        || limits.max_grey_bytes == 0
        || bytes.len() > limits.max_bytes
    {
        return Err(PdfImportError::TooLarge.into());
    }
    if bytes
        .windows(b"/Encrypt".len())
        .any(|window| window == b"/Encrypt")
    {
        return Err(PdfImportError::Encrypted.into());
    }
    let pdf = Pdf::new(bytes).map_err(|_| PdfImportError::Invalid)?;
    if pdf.pages().is_empty() {
        return Err(PdfImportError::Empty.into());
    }
    let max_pages = usize::try_from(limits.max_pages).unwrap_or(usize::MAX);
    if pdf.pages().len() > max_pages {
        return Err(PdfImportError::TooLarge.into());
    }
    let selected = select(pdf.pages().len())?;
    let cache = RenderCache::new();
    let interpreter = InterpreterSettings::default();
    let mut total_pixels = 0_u64;
    let mut grayscale_bytes = 0_usize;
    for index in selected {
        let page = pdf.pages().get(index).ok_or(PdfImportError::Invalid)?;
        let (points_w, points_h) = page.render_dimensions();
        if !points_w.is_finite() || !points_h.is_finite() || points_w <= 0.0 || points_h <= 0.0 {
            return Err(PdfImportError::Invalid.into());
        }
        let width = (f64::from(points_w) * f64::from(dpi) / 72.0).round();
        let height = (f64::from(points_h) * f64::from(dpi) / 72.0).round();
        if width < 1.0
            || height < 1.0
            || width > f64::from(u16::MAX)
            || height > f64::from(u16::MAX)
        {
            return Err(PdfImportError::TooLarge.into());
        }
        let width = width as u16;
        let height = height as u16;
        let page_pixels = u64::from(width)
            .checked_mul(u64::from(height))
            .ok_or(PdfImportError::TooLarge)?;
        if page_pixels > limits.max_page_pixels {
            return Err(PdfImportError::TooLarge.into());
        }
        total_pixels = total_pixels
            .checked_add(page_pixels)
            .filter(|pixels| *pixels <= limits.max_total_pixels)
            .ok_or(PdfImportError::TooLarge)?;
        let page_grayscale_bytes =
            usize::try_from(page_pixels).map_err(|_| PdfImportError::TooLarge)?;
        grayscale_bytes = grayscale_bytes
            .checked_add(page_grayscale_bytes)
            .filter(|bytes| *bytes <= limits.max_grey_bytes)
            .ok_or(PdfImportError::TooLarge)?;
        let pixmap = hayro::render(
            page,
            &cache,
            &interpreter,
            &RenderSettings {
                x_scale: dpi as f32 / 72.0,
                y_scale: dpi as f32 / 72.0,
                width: Some(width),
                height: Some(height),
                bg_color: WHITE,
            },
        );
        let pixels = pixmap
            .data()
            .iter()
            .map(|pixel| {
                ((77 * u32::from(pixel.r)
                    + 150 * u32::from(pixel.g)
                    + 29 * u32::from(pixel.b)
                    + 128)
                    / 256) as u8
            })
            .collect();
        each(NormalizedPage {
            // Public provenance is one-based, matching PDF viewers and the CLI.
            page: index as u32 + 1,
            width_um: (f64::from(points_w) * 25_400.0 / 72.0).round() as i64,
            height_um: (f64::from(points_h) * 25_400.0 / 72.0).round() as i64,
            raster: GrayRaster {
                width: u32::from(pixmap.width()),
                height: u32::from(pixmap.height()),
                pixels,
            },
        })?;
    }
    Ok(())
}

#[cfg(feature = "model")]
pub use v6::import;

/// `Engine.importPdf`.
#[cfg(feature = "model")]
mod v6 {
    use std::collections::BTreeSet;

    use super::{Limits, PdfImportError, render_pages};
    use crate::import::content::{model, size};
    use crate::import::{
        ImportError, ImportedContent, ImportedPage, ImportedResource, grey_png, selection,
    };
    use crate::model::generated::{Element, ElementFit, Millidegrees, Permille, Transform, Um};

    /// The opacity of an element drawn as it is: 1,000 permille.
    const OPAQUE: Permille = Permille(1000);

    /// `pages` of a PDF, counted from 1 and in their order, or every page,
    /// rendered at `dpi` as `normalize` renders them, as v6 content: each
    /// page of its size in micrometres with one image element that covers
    /// it, stretched to it, whose resource is the page's grey pixels as a PNG
    /// of `dpi`. The element's id is `pdf-page-<page>`, from the page's
    /// number, so that an import gives the same ids each time; the editor
    /// gives each element a new id when it inserts it, as it does for a
    /// paste. The resources are each once, by hash. Each page's pixels are
    /// dropped once its PNG is made.
    ///
    /// # Errors
    ///
    /// The first fault: the PDF's ([`render_pages`]); a listed page that is
    /// 0, listed twice or past the last page; then for each page in turn its
    /// rendering's, a size the model cannot hold (over 100 m or under a
    /// micrometre a side), and a PNG over the 50 MiB of a resource.
    pub fn import(
        bytes: Vec<u8>,
        dpi: u16,
        pages: Option<&[u32]>,
        limits: &Limits,
    ) -> Result<ImportedContent, ImportError> {
        let mut content = ImportedContent {
            pages: Vec::new(),
            resources: Vec::new(),
        };
        let mut known = BTreeSet::new();
        render_pages(
            bytes,
            dpi,
            limits,
            |count| selection(pages, count),
            |page| {
                let page_size =
                    size(page.width_um, page.height_um).ok_or(ImportError::PageSize {
                        page: page.page,
                        too_large: page.width_um > 0 && page.height_um > 0,
                    })?;
                let png = grey_png(&page.raster, dpi)
                    .map_err(|_| ImportError::Pdf(PdfImportError::TooLarge))?;
                let number = page.page;
                drop(page);
                let image = ImportedResource::png(png)?;
                let sha256 = image.resource.sha256.clone();
                if known.insert(sha256.to_string()) {
                    content.resources.push(image);
                }
                let element = Element::Image {
                    constraints: None,
                    crop: None,
                    fit: ElementFit::Stretch,
                    id: model(&format!("pdf-page-{number}"))?,
                    locked: false,
                    name: None,
                    opacity: OPAQUE,
                    raster_hint: None,
                    resource: sha256,
                    transform: Transform {
                        height: page_size.height,
                        rotation: Millidegrees(0),
                        width: page_size.width,
                        x: Um(0),
                        y: Um(0),
                    },
                    visible: true,
                };
                content.pages.push(ImportedPage {
                    source_page: number,
                    size: page_size,
                    elements: vec![element],
                });
                Ok(())
            },
        )?;
        Ok(content)
    }
}
