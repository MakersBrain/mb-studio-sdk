// SPDX-License-Identifier: AGPL-3.0-or-later
//! Why the scene builder refused a page, or an element of it.

use std::fmt;

#[cfg(all(feature = "text-layout", mb_studio_forks))]
use crate::layout::{LayoutError, LayoutErrorCode};

/// Why [`build_page`](super::build_page) refused a page.
///
/// The codes whose names end in `Pending` are what the scene does not draw
/// yet: [`TextPending`](Self::TextPending), in a build that cannot lay text
/// out, and the layout's `layout.bitmap_pending`
/// ([`Layout`](Self::Layout)), until stories E4-11 and E4-51.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SceneErrorCode {
    /// No page of the document has the id the call gives.
    UnknownPage,
    /// No output profile of the document has the id the call gives
    /// ([`build_page_by_id`](super::build_page_by_id)).
    UnknownProfile,
    /// The profile's `media.printableBounds` do not lie inside the page,
    /// which rule 11 of `schema/studio-v6.md` requires of every page the
    /// profile outputs. Checked for every page the scene draws, so also for
    /// a page of a zone batch, whose document is not validated again.
    PrintableBounds,
    /// A swatch, resource or zone reference names nothing, or a text frame's
    /// story or path does, or its path is not a path element of the page,
    /// which [`validate`](crate::model::validate) refuses.
    Reference,
    /// A length or a coordinate of the scene would be further from 0 than
    /// [`MAX_COORDINATE`](super::MAX_COORDINATE), 10^12 µm, or another value
    /// is outside what a valid document holds: a profile's `dpi` of 0 or
    /// above 65,535, or a colour that is not hex text. A valid document can
    /// reach the bound, but only through a path whose points lie far outside
    /// its box: the schema bounds every length to 10^8 µm, but not a path's
    /// coordinates, which are fractions of its box.
    OutOfRange,
    /// The page has more element placements than
    /// [`MAX_PLACEMENTS`](super::MAX_PLACEMENTS): its elements, each drawn
    /// again in every zone that clones its own; or its placed SVGs draw more
    /// path commands than [`MAX_SVG_COMMANDS`](super::MAX_SVG_COMMANDS) or
    /// nest deeper than [`MAX_SVG_NESTING`](super::MAX_SVG_NESTING); or a
    /// text frame in the bitmap face draws a glyph whose cell has more dots
    /// than the page, which v5 refuses as `render.too_large` (story E4-11).
    Limit,
    /// The bytes of an image's or a placed SVG's resource are neither in the
    /// document's `dataBase64` nor in the resource store
    /// ([`SceneOptions::store`](super::SceneOptions::store)).
    ResourceMissing,
    /// An image's or a placed SVG's resource cannot be read: an image whose
    /// header or pixels do not decode as PNG or JPEG, an SVG that is not
    /// UTF-8, does not parse or refers to anything outside itself (as v5
    /// refuses it, `v5/resources.rs`), or a media type the scene does not
    /// read.
    Resource,
    /// An image, placed or embedded in a placed SVG, has more pixels than
    /// [`MAX_IMAGE_PIXELS`](super::MAX_IMAGE_PIXELS), 25 megapixels.
    ImageTooLarge,
    /// A barcode's data cannot be encoded in its barcode type, as v5's
    /// encoders refuse it (story E4-08): the engine's `render.barcode`.
    Barcode,
    /// A QR code's data is empty or more than a QR code holds at its error
    /// correction level (story E4-08): the engine's `render.qr`.
    Qr,
    /// A fitted QR code, in a scene with a dpi, has fewer dots than its
    /// modules and quiet zone, one dot each (story E4-08): the engine's
    /// `render.qr_too_small`. [`SceneError::dots`] gives the dots it needs.
    QrTooSmall,
    /// A text frame, in a build without the `text-layout` feature, which
    /// lays text out: the crate archive, while the parley fork is patched
    /// in (decision 8 of the E4 stories). With it, the scene draws text
    /// frames (story E4-12), set along a path too (story E4-13), and never
    /// gives this code. A frame all in the bitmap face is drawn in every
    /// build (story E4-11), along a path or not, as it is set straight; one
    /// that mixes it with an outline face is pending in every build until
    /// story E4-51.
    TextPending,
    /// A text frame whose story could not be laid out (story E4-12): the
    /// layout's own error, with the index of the font or the run it is on.
    /// Its code is the layout's ([`LayoutErrorCode::as_str`]), such as
    /// `resource.missing` for a font whose bytes are not available or
    /// `layout.font_unreadable`. `layout.bitmap_pending`, a story that mixes
    /// the bitmap face with an outline face, which story E4-51 lays out, is
    /// one of what the scene does not draw yet
    /// ([`is_pending`](Self::is_pending)); a story all in the bitmap face
    /// never reaches the layout here (story E4-11).
    #[cfg(all(feature = "text-layout", mb_studio_forks))]
    Layout(LayoutError),
}

impl SceneErrorCode {
    /// The code, such as `scene.unknown_page`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnknownPage => "scene.unknown_page",
            Self::UnknownProfile => "scene.unknown_profile",
            Self::PrintableBounds => "scene.printable_bounds",
            Self::Reference => "scene.reference",
            Self::OutOfRange => "scene.out_of_range",
            Self::Limit => "scene.limit",
            Self::ResourceMissing => "scene.resource_missing",
            Self::Resource => "scene.resource",
            Self::ImageTooLarge => "scene.image_too_large",
            Self::Barcode => "scene.barcode",
            Self::Qr => "scene.qr",
            Self::QrTooSmall => "scene.qr_too_small",
            Self::TextPending => "scene.text_pending",
            #[cfg(all(feature = "text-layout", mb_studio_forks))]
            Self::Layout(error) => error.code.as_str(),
        }
    }

    /// A fixed English sentence for the code, which never holds document
    /// data. Internal: the engine maps these errors to its own when it draws
    /// through the scene (story E4-19). The sentences of
    /// [`Barcode`](Self::Barcode), [`Qr`](Self::Qr) and
    /// [`QrTooSmall`](Self::QrTooSmall) are those of the engine's codes they
    /// map to; that of `QrTooSmall` holds the placeholder `{dots}`, for
    /// [`SceneError::dots`].
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::UnknownPage => "The page is not in the document.",
            Self::UnknownProfile => "The output profile is not in the document.",
            Self::PrintableBounds => {
                "The output profile's printable bounds are not inside the page."
            }
            Self::Reference => "A reference names nothing in the document.",
            Self::OutOfRange => {
                "A length or coordinate is over a thousand kilometres, or a value is outside what \
                 a valid document holds."
            }
            Self::Limit => {
                "The page draws more elements, its placed SVGs more paths, or its bitmap text \
                 larger glyphs than the scene holds."
            }
            Self::ResourceMissing => "An image's or an SVG's bytes are not available.",
            Self::Resource => "An image or an SVG cannot be read.",
            Self::ImageTooLarge => "An image is over 25 megapixels.",
            Self::Barcode => "A barcode's data cannot be encoded in its barcode type.",
            Self::Qr => "A QR code's data is not valid or is too long.",
            Self::QrTooSmall => {
                "This QR code needs at least {dots} printer dots. Enlarge it or shorten its data."
            }
            Self::TextPending => "The scene does not draw text yet.",
            #[cfg(all(feature = "text-layout", mb_studio_forks))]
            Self::Layout(error) => error.code.message(),
        }
    }

    /// Whether the code is one of what the scene does not draw yet, which
    /// [`build_page_partial`](super::build_page_partial) collects instead of
    /// refusing the page.
    #[must_use]
    pub const fn is_pending(self) -> bool {
        match self {
            Self::TextPending => true,
            #[cfg(all(feature = "text-layout", mb_studio_forks))]
            Self::Layout(error) => matches!(error.code, LayoutErrorCode::BitmapPending),
            _ => false,
        }
    }
}

impl fmt::Display for SceneErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One reason the scene builder refused a page: a code and where, as indices
/// only, never document data, and for a fitted QR code that is too small the
/// dots it needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SceneError {
    /// What is wrong.
    pub code: SceneErrorCode,
    /// The index of the page in `pages`, once the page is found.
    pub page: Option<usize>,
    /// The index of the element in the page's `elements`, when the error is
    /// on one element.
    pub element: Option<usize>,
    /// The dots a fitted QR code needs, its modules and quiet zone, for
    /// [`SceneErrorCode::QrTooSmall`].
    pub dots: Option<u32>,
}

impl SceneError {
    pub(super) const fn new(code: SceneErrorCode) -> Self {
        Self {
            code,
            page: None,
            element: None,
            dots: None,
        }
    }

    /// The code's fixed sentence, with its placeholder.
    #[must_use]
    pub const fn message(&self) -> &'static str {
        self.code.message()
    }
}

impl fmt::Display for SceneError {
    /// The code, its sentence with the dots in it, and where.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = self.code.message();
        match self.dots {
            Some(dots) => write!(
                f,
                "{}: {}",
                self.code,
                message.replace("{dots}", &dots.to_string())
            )?,
            None => write!(f, "{}: {message}", self.code)?,
        }
        match (self.page, self.element) {
            (Some(page), Some(element)) => write!(f, " (page {page}, element {element})"),
            (Some(page), None) => write!(f, " (page {page})"),
            _ => Ok(()),
        }
    }
}

impl std::error::Error for SceneError {}
