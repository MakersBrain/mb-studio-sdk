// SPDX-License-Identifier: AGPL-3.0-or-later
//! Imports, for any document version (story E3-05, E2 question 2): a PDF's
//! pages rendered to grey pixels and the stamps of a La Poste sheet cut out
//! of them.
//!
//! The code came from `v5/laposte.rs` and `v5/pdf_import.rs` unchanged, but
//! for hand-written `Display`s of its errors (the same texts), the limits of
//! [`pdf`], which are its own [`pdf::Limits`], and a page selection, so that
//! it depends on nothing of the v5 code. `v5::laposte` re-exports
//! [`laposte`], and `v5::pdf_import` re-exports [`pdf::PdfImportError`] and
//! wraps [`pdf::normalize`] under the names and limits it has always had, so
//! the v5 functions give the results they gave. [`GrayRaster`], the grey
//! pixels of a rendered page, moved here from `v5::raster`, which re-exports
//! it and keeps its dithering.
//!
//! [`laposte`] builds with the `model` or `v5` feature; [`pdf`] needs
//! `import-pdf`, which brings hayro. With `model` too, [`pdf::import`] and
//! [`laposte::import`] return what `Engine.importPdf` and
//! `Engine.importLaPoste` return, in v6 terms: [`ImportedContent`], pages of
//! image elements whose resources carry their bytes keyed by hash, and
//! [`LaPosteStamp`]s. Each image is a grey PNG that [`grey_png`] encodes.

pub mod laposte;
#[cfg(feature = "import-pdf")]
pub mod pdf;

/// Grey pixels, one byte each, 0 for black and 255 for white, row by row,
/// `width` by `height`: a PDF page as [`pdf`] renders it, a stamp as
/// [`laposte`] cuts it, and the canvas the v5 renderer draws on
/// (`v5::raster`, which adds its dithering and its checked constructor).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrayRaster {
    /// Pixels a row.
    pub width: u32,
    /// Rows.
    pub height: u32,
    /// `width` times `height` bytes.
    pub pixels: Vec<u8>,
}

impl GrayRaster {
    /// A raster of `width` by `height` pixels of the value `white`.
    pub fn new(width: u32, height: u32, white: u8) -> Self {
        Self {
            width,
            height,
            pixels: vec![white; width as usize * height as usize],
        }
    }

    /// Whether the raster has a pixel and holds `width` times `height` of
    /// them, as `v5::raster`'s `validate` checks it.
    pub(crate) fn holds_its_pixels(&self) -> bool {
        self.width != 0
            && self.height != 0
            && u64::from(self.width)
                .checked_mul(u64::from(self.height))
                .and_then(|pixels| usize::try_from(pixels).ok())
                .is_some_and(|pixels| pixels == self.pixels.len())
    }
}

/// The PNG of a grey raster, eight bits a pixel, with the pixel density of
/// `dpi`, through the encoder of the v5 PNG export
/// (`v5::export::png_with_limits`) and its sRGB chunk. Its one-bit depth and
/// unfiltered rows suit only one-bit pixels, and for grey pixels the
/// encoder's balanced compression is both faster and smaller than the
/// export's high one: the two pages of `fixtures/pdf-import/vector-a4.pdf`
/// at 300 dpi encode in 49 ms to 199 KB natively, against 135 ms and 209 KB.
///
/// # Errors
///
/// The encoder's, which a raster that holds its pixels never gives.
#[cfg(feature = "import-pdf")]
pub fn grey_png(raster: &GrayRaster, dpi: u16) -> Result<Vec<u8>, png::EncodingError> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, raster.width, raster.height);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Balanced);
        encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
        let ppm = (u32::from(dpi) * 10_000 + 127) / 254;
        encoder.set_pixel_dims(Some(png::PixelDimensions {
            xppu: ppm,
            yppu: ppm,
            unit: png::Unit::Meter,
        }));
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&raster.pixels)?;
        writer.finish()?;
    }
    Ok(out)
}

#[cfg(all(feature = "model", feature = "import-pdf"))]
pub use content::{ImportError, ImportedContent, ImportedPage, ImportedResource, LaPosteStamp};

/// The results of `Engine.importPdf` and `Engine.importLaPoste` in v6 terms.
#[cfg(all(feature = "model", feature = "import-pdf"))]
pub(crate) mod content {
    use std::fmt;
    use std::num::NonZeroU64;

    use serde::Serialize;

    use super::laposte::ExtractError;
    use super::pdf::PdfImportError;
    use crate::model::generated::{Element, Resource, Size, UmPositive};

    /// The bytes a resource has at most: the schema's `byteLength` maximum,
    /// 50 MiB.
    pub(super) const MAX_RESOURCE_BYTES: u64 = 52_428_800;

    /// A resource with its bytes, keyed by their SHA-256: an image the
    /// import made, ready for `putResource` and the blob store. It
    /// serialises as its `resource` alone; the bindings add the bytes.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
    pub struct ImportedResource {
        /// `image/png`, its length and its SHA-256, without a name: the
        /// editor names what it inserts, as today.
        pub resource: Resource,
        /// The PNG.
        #[serde(skip)]
        pub bytes: Vec<u8>,
    }

    impl ImportedResource {
        /// The resource of a PNG's bytes.
        ///
        /// # Errors
        ///
        /// [`ImportError::ImageTooLarge`] for a PNG over 50 MiB.
        pub(super) fn png(bytes: Vec<u8>) -> Result<Self, ImportError> {
            let length = u64::try_from(bytes.len())
                .ok()
                .filter(|length| *length <= MAX_RESOURCE_BYTES)
                .and_then(NonZeroU64::new)
                .ok_or(ImportError::ImageTooLarge)?;
            let resource = Resource {
                byte_length: length,
                data_base64: None,
                media_type: model("image/png")?,
                name: None,
                origin: None,
                sha256: model(&crate::store::sha256_hex(&bytes))?,
            };
            Ok(Self { resource, bytes })
        }
    }

    /// The longest length of the model, the schema's `umPositive` maximum:
    /// 100 m in micrometres.
    pub(super) const MAX_UM: u64 = 100_000_000;

    /// The size of the model for a width and height in micrometres, each
    /// from 1 micrometre to 100 m; `None` for another.
    pub(super) fn size(width_um: i64, height_um: i64) -> Option<Size> {
        let length = |value: i64| {
            u64::try_from(value)
                .ok()
                .filter(|value| *value <= MAX_UM)
                .and_then(NonZeroU64::new)
                .map(UmPositive)
        };
        Some(Size {
            width: length(width_um)?,
            height: length(height_um)?,
        })
    }

    /// A value of the model from a text the import wrote, which matches its
    /// pattern: an id, a hash or a media type.
    pub(super) fn model<T: for<'a> TryFrom<&'a str>>(text: &str) -> Result<T, ImportError> {
        // The texts are the import's own, which match their patterns: a
        // refusal would be a fault of the import, read as the PDF's.
        T::try_from(text).map_err(|_| ImportError::Pdf(PdfImportError::Invalid))
    }

    /// A page of the PDF, as `Engine.importPdf` returns it.
    #[derive(Debug, Clone, PartialEq, Serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct ImportedPage {
        /// The page of the PDF, counted from 1.
        pub source_page: u32,
        /// The page's size in micrometres, as the PDF gives it.
        pub size: Size,
        /// The page rendered as one image element that covers it.
        pub elements: Vec<Element>,
    }

    /// What `Engine.importPdf` returns: the pages and their resources, each
    /// once, keyed by hash (plan 3.7), not a whole document.
    #[derive(Debug, Clone, PartialEq, Serialize)]
    pub struct ImportedContent {
        /// The pages, in the order asked for.
        pub pages: Vec<ImportedPage>,
        /// The resources the pages' images show, in the order they first
        /// appear; two pages of the same pixels share one.
        pub resources: Vec<ImportedResource>,
    }

    /// One stamp cut from a La Poste PDF, as `Engine.importLaPoste` returns
    /// it.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct LaPosteStamp {
        /// The page of the PDF, counted from 1.
        pub source_page: u32,
        /// The slot of the sheet, counted from 1.
        pub slot: u16,
        /// The stamp's size in micrometres, 63.5 by 33.9 mm.
        pub size: Size,
        /// The stamp's grey pixels as a PNG.
        pub image: ImportedResource,
    }

    /// Why an import is refused.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum ImportError {
        /// The PDF's: too large, encrypted, malformed or without a page.
        Pdf(PdfImportError),
        /// The La Poste extraction's: an unknown format, a page that is not
        /// A4, or no stamp.
        LaPoste(ExtractError),
        /// A page the options list that is 0, listed before, or past the
        /// PDF's last page.
        Page {
            /// Its index in the options' `pages`.
            item: usize,
        },
        /// A page whose size the model cannot hold: wider or taller than
        /// 100 m, or narrower or shorter than a micrometre.
        PageSize {
            /// The page, counted from 1.
            page: u32,
            /// Whether it is too large; too small otherwise.
            too_large: bool,
        },
        /// An image whose PNG is over the 50 MiB of a resource.
        ImageTooLarge,
    }

    impl From<PdfImportError> for ImportError {
        fn from(error: PdfImportError) -> Self {
            Self::Pdf(error)
        }
    }

    impl From<ExtractError> for ImportError {
        fn from(error: ExtractError) -> Self {
            Self::LaPoste(error)
        }
    }

    impl fmt::Display for ImportError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            match self {
                Self::Pdf(error) => error.fmt(f),
                Self::LaPoste(error) => error.fmt(f),
                Self::Page { item } => write!(
                    f,
                    "the page at index {item} of the options is 0, listed twice or not a page of the PDF"
                ),
                Self::PageSize {
                    page,
                    too_large: true,
                } => write!(f, "page {page} is larger than a v6 page can be"),
                Self::PageSize { page, .. } => {
                    write!(f, "page {page} is smaller than a v6 page can be")
                }
                Self::ImageTooLarge => {
                    f.write_str("an imported image is larger than a resource can be")
                }
            }
        }
    }

    impl std::error::Error for ImportError {}
}

/// The pages to render of a PDF of `count` pages: `pages`, counted from 1,
/// in their order, or every page; each as its index in the PDF.
///
/// # Errors
///
/// [`ImportError::Page`] for a page that is 0, listed before, or past the
/// last page.
#[cfg(all(feature = "model", feature = "import-pdf"))]
fn selection(pages: Option<&[u32]>, count: usize) -> Result<Vec<usize>, ImportError> {
    let Some(pages) = pages else {
        return Ok((0..count).collect());
    };
    let mut indices = Vec::with_capacity(pages.len().min(count));
    for (item, page) in pages.iter().enumerate() {
        let index = usize::try_from(*page)
            .ok()
            .and_then(|page| page.checked_sub(1))
            .filter(|index| *index < count && !indices.contains(index))
            .ok_or(ImportError::Page { item })?;
        indices.push(index);
    }
    Ok(indices)
}
