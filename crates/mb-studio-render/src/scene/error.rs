// SPDX-License-Identifier: AGPL-3.0-or-later
//! Why the scene builder refused a page, or an element of it.

use std::fmt;

/// Why [`build_page`](super::build_page) refused a page.
///
/// The codes whose names end in `Pending` are what the scene does not draw
/// yet. Each goes when the story that draws it lands, and none is left after
/// story E4-13.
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
    /// A swatch, resource or zone reference names nothing, which
    /// [`validate`](crate::model::validate) refuses.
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
    /// nest deeper than [`MAX_SVG_NESTING`](super::MAX_SVG_NESTING).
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
    /// A polygon or a star, whose corners story E4-05 computes.
    ShapePending,
    /// A barcode or a QR code, which story E4-08 draws.
    CodePending,
    /// A text frame, whose lines stories E4-11 (the bitmap face) and E4-12
    /// (outline faces) draw.
    TextPending,
    /// A text frame set along a path, which story E4-13 draws.
    TextPathPending,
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
            Self::ShapePending => "scene.shape_pending",
            Self::CodePending => "scene.code_pending",
            Self::TextPending => "scene.text_pending",
            Self::TextPathPending => "scene.text_path_pending",
        }
    }

    /// A fixed English sentence for the code, which never holds document
    /// data. Internal: the engine maps these errors to its own when it draws
    /// through the scene (story E4-19).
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
                "The page draws more elements, or its placed SVGs more paths, than the scene \
                 holds."
            }
            Self::ResourceMissing => "An image's or an SVG's bytes are not available.",
            Self::Resource => "An image or an SVG cannot be read.",
            Self::ImageTooLarge => "An image is over 25 megapixels.",
            Self::ShapePending => "The scene does not draw polygons and stars yet.",
            Self::CodePending => "The scene does not draw barcodes and QR codes yet.",
            Self::TextPending => "The scene does not draw text yet.",
            Self::TextPathPending => "The scene does not draw text along a path yet.",
        }
    }

    /// Whether the code is one of what the scene does not draw yet, which
    /// [`build_page_partial`](super::build_page_partial) collects instead of
    /// refusing the page.
    #[must_use]
    pub const fn is_pending(self) -> bool {
        matches!(
            self,
            Self::ShapePending | Self::CodePending | Self::TextPending | Self::TextPathPending
        )
    }
}

impl fmt::Display for SceneErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One reason the scene builder refused a page: a code and where, as indices
/// only, never document data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SceneError {
    /// What is wrong.
    pub code: SceneErrorCode,
    /// The index of the page in `pages`, once the page is found.
    pub page: Option<usize>,
    /// The index of the element in the page's `elements`, when the error is
    /// on one element.
    pub element: Option<usize>,
}

impl SceneError {
    pub(super) const fn new(code: SceneErrorCode) -> Self {
        Self {
            code,
            page: None,
            element: None,
        }
    }

    /// The code's fixed sentence.
    #[must_use]
    pub const fn message(&self) -> &'static str {
        self.code.message()
    }
}

impl fmt::Display for SceneError {
    /// The code, its sentence, and where.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.code.message())?;
        match (self.page, self.element) {
            (Some(page), Some(element)) => write!(f, " (page {page}, element {element})"),
            (Some(page), None) => write!(f, " (page {page})"),
            _ => Ok(()),
        }
    }
}

impl std::error::Error for SceneError {}
