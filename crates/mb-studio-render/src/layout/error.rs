// SPDX-License-Identifier: AGPL-3.0-or-later
//! Why a story could not be laid out.

use std::fmt;

/// Why [`TextEngine::lay_out`](super::TextEngine::lay_out) refused a story.
///
/// The engine's `measureText` (story E4-14, `mb-studio-wasm`) reports the
/// ones a valid request can reach under wire codes of their own:
/// `resource.missing`, `layout.font_unreadable`, `layout.font_too_large`,
/// `layout.out_of_range` and `layout.bitmap_pending`, each in
/// `fixtures/engine-errors.json`. The ones its request checks refuse first,
/// `layout.unknown_font`, `layout.story_runs` and `resource.hash_mismatch`,
/// it reports as `document.invalid`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LayoutErrorCode {
    /// Neither the resource store nor the document's resources hold the
    /// bytes of a font's resource: `resource.missing`, the code the store's
    /// readers give.
    ResourceMissing,
    /// The document's `dataBase64` for a font's resource is not the bytes
    /// its `sha256` names: `resource.hash_mismatch`, the code the store
    /// gives such bytes. Validation refuses such a document first.
    ResourceHashMismatch,
    /// A font's bytes are not a TrueType, OpenType, WOFF or WOFF2 face.
    FontUnreadable,
    /// A WOFF or WOFF2 face unwraps, or says in its headers that it
    /// unwraps, to more than
    /// [`MAX_RESOURCE_BYTES`](crate::store::MAX_RESOURCE_BYTES), or the
    /// first face of a collection takes more.
    FontTooLarge,
    /// The story's defaults or one of its runs names a font that is not
    /// among the fonts the layout was given.
    UnknownFont,
    /// A run is in the built-in `bitmap-8x8` face, which only
    /// [`layout_frame`](super::layout_frame) lays out, in whole dots (story
    /// E4-11), and only in a story whose every run is in it: a story that
    /// mixes it with an outline face is not laid out yet (story E4-51,
    /// decision 19 of the E4 stories).
    BitmapPending,
    /// A story in the bitmap face is laid out in a frame without a dpi
    /// ([`FrameContext::dpi`](super::FrameContext::dpi)): the face is laid
    /// out in whole dots (story E4-11), as the engine's `measureText` needs
    /// a dpi for it (E2-41).
    BitmapNoDpi,
    /// The story's runs do not join to exactly its text (rule 4 of
    /// `schema/studio-v6.md`).
    StoryRuns,
    /// The width is not finite or is negative, or the scale is not finite
    /// and above 0.
    OutOfRange,
}

impl LayoutErrorCode {
    /// The code, such as `layout.font_unreadable`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ResourceMissing => "resource.missing",
            Self::ResourceHashMismatch => "resource.hash_mismatch",
            Self::FontUnreadable => "layout.font_unreadable",
            Self::FontTooLarge => "layout.font_too_large",
            Self::UnknownFont => "layout.unknown_font",
            Self::BitmapPending => "layout.bitmap_pending",
            Self::BitmapNoDpi => "layout.bitmap_no_dpi",
            Self::StoryRuns => "layout.story_runs",
            Self::OutOfRange => "layout.out_of_range",
        }
    }

    /// A fixed English sentence for the code, which never holds document
    /// data.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::ResourceMissing => "The engine does not hold the font's resource.",
            Self::ResourceHashMismatch => "The font's data does not have its resource's SHA-256.",
            Self::FontUnreadable => "The font is not a TrueType, OpenType, WOFF or WOFF2 face.",
            Self::FontTooLarge => "The font unwraps to more bytes than the engine accepts.",
            Self::UnknownFont => "The story names a font the layout was not given.",
            Self::BitmapPending => {
                "The layout lays out the bitmap face only in a text frame, and not yet beside an \
                 outline face."
            }
            Self::BitmapNoDpi => {
                "Text in the bitmap face needs a dpi: it is laid out in whole dots."
            }
            Self::StoryRuns => "The story's runs do not join to its text.",
            Self::OutOfRange => "The layout's width or scale is out of range.",
        }
    }
}

impl fmt::Display for LayoutErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One reason a story could not be laid out: a code and where, as indices
/// only, never document data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LayoutError {
    /// What is wrong.
    pub code: LayoutErrorCode,
    /// The index of the font in the fonts the layout was given, for an
    /// error on one font (E4-14 reports `/fonts/<i>/source/resource`).
    pub font: Option<usize>,
    /// The index of the run in the story's `runs`, for an error on one run;
    /// `None` with a font error of the story's defaults.
    pub run: Option<usize>,
}

impl LayoutError {
    pub(super) const fn new(code: LayoutErrorCode) -> Self {
        Self {
            code,
            font: None,
            run: None,
        }
    }

    /// The code's fixed sentence.
    #[must_use]
    pub const fn message(&self) -> &'static str {
        self.code.message()
    }
}

impl fmt::Display for LayoutError {
    /// The code, its sentence, and where.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.code.message())?;
        match (self.font, self.run) {
            (Some(font), Some(run)) => write!(f, " (font {font}, run {run})"),
            (Some(font), None) => write!(f, " (font {font})"),
            (None, Some(run)) => write!(f, " (run {run})"),
            (None, None) => Ok(()),
        }
    }
}

impl std::error::Error for LayoutError {}
