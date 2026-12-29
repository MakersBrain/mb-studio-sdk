// SPDX-License-Identifier: AGPL-3.0-or-later
//! Text layout with parley (story E4-09): a story's paragraphs broken into
//! lines in a frame's width, with their clusters and glyphs placed, in
//! micrometres.
//!
//! [`TextEngine::lay_out`] lays out one story in one width. The story is
//! read after the record's values are in place: its `{{field}}`
//! expressions are the caller's to fill. Each paragraph (the text between
//! line feeds) is one parley layout:
//!
//! - its runs resolved against the story's defaults: face, size in
//!   micrometres times the layout's scale (never rounded to dots) and
//!   letter spacing; colour, italic and underline do not move a glyph and
//!   are read from the run ([`PlacedParagraph::run`]);
//! - its own `align` and `lineHeight` over the defaults'; with a line
//!   height, each line is the largest size times it, with the tallest ascent
//!   plus descent centred in it as CSS centres them; without one, the v4
//!   layout: lines one size apart, the first baseline one size below the top;
//! - wrapping lines at break opportunities and, for a word wider than the
//!   box, anywhere (`overflow-wrap: anywhere`), or, unwrapped, only at
//!   forced breaks; a line that wraps at a soft hyphen draws its face's
//!   U+2010, else its U+002D, else nothing, and two or more soft hyphens in
//!   a row count as one.
//!
//! The faces are the document's font resources (TrueType, OpenType, WOFF
//! and WOFF2), read from the resource store or the document's own
//! resources ([`FontSources`]), each registered once in a font collection
//! that discovers no system font. A character its run's face lacks draws
//! that face's `.notdef` and is marked [`ClusterFlags::MISSING`]: there is
//! no fallback across fonts (decision 10). The built-in bitmap face is laid
//! out by [`layout_frame`] alone, in whole dots at the frame's dpi: a story
//! whose every run is in it as v5 lays it out (story E4-11), and a story
//! that mixes it with an outline face by parley, each piece of its text in
//! the bitmap face between two break opportunities an inline box of whole
//! cells (story E4-51, `mixed.rs`). [`TextEngine::lay_out`], which has no
//! dpi, refuses a run in it ([`LayoutErrorCode::BitmapNoDpi`]). Latin, Greek
//! and Cyrillic are the scripts 1.0 supports; parley's `complex-scripts`
//! breaking stays off, and right-to-left text is laid out but not tested
//! (decision 11).
//!
//! The engine keeps each paragraph's layout in a bounded cache under a key
//! of all that changes it (text, spans, settings, width, wrap, scale and
//! faces), so a keystroke lays out the one paragraph it changes.
//!
//! [`layout_frame`] lays out a text frame (story E4-10): its story in the
//! frame's box less its inset, wrapped or not as its `overflow` says,
//! shrunk to fit or grown to its story's height, with the lines it keeps
//! placed by its `verticalAlign` ([`FrameLayout`], and [`TextMetrics`] for
//! the editor); a story in the bitmap face, in whole dots at the frame's
//! dpi, as v5 lays it out (story E4-11), and beside an outline face, its
//! cells on whole dots (story E4-51).
//!
//! [`layout_on_path`] lays out a text frame set along a path (story E4-13):
//! its story on one line, each character placed along the path from the
//! frame's start offset by the middle of its advance, as SVG's `textPath`
//! places it ([`PathLayout`]); the scene turns each to the path's tangent.

mod bitmap;
mod cache;
mod error;
mod fonts;
mod frame;
mod mixed;
mod paragraph;
mod path;
#[cfg(all(test, feature = "v5"))]
mod shrink_v5;
mod story;
mod types;

use std::sync::Arc;

use parley::fontique::{Collection, CollectionOptions, SourceCache};
use parley::{FontContext, LayoutContext};

pub use cache::{MAX_CACHED_BYTES, MAX_CACHED_PARAGRAPHS};
pub use error::{LayoutError, LayoutErrorCode};
pub use fonts::FontSources;
pub use frame::{
    BitmapCells, BitmapPiece, BitmapRun, ContentBox, FrameContext, FrameLayout, MAX_SHRINK_LAYOUTS,
    Overflow, TableCluster, TableLine, TextFrame, TextLine, TextMetrics, TextPiece, TextTable,
    VerticalAlign, layout_frame,
};
pub use path::{AlongPath, PathCharacter, PathLayout, layout_on_path};
pub use types::{
    Align, Cluster, ClusterFlags, Glyph, GlyphRun, Hyphen, Line, LineEnd, ParagraphLayout, Piece,
    PlacedParagraph, Span, StoryLayout, TextOffset, TextRange,
};

use crate::model::{Font, Story};
use cache::{Cache, Key, SpanKey};
use fonts::Faces;
use paragraph::Frame;
use story::{Paragraph, ResolvedRun};

/// What to lay out: a story, its fonts and where their bytes are, and the
/// frame's width.
#[derive(Debug, Clone, Copy)]
pub struct LayoutRequest<'a> {
    /// The story, with the record's values in place.
    pub story: &'a Story,
    /// The document's fonts, which the story's runs name by id.
    pub fonts: &'a [Font],
    /// Where the bytes of the fonts' resources are.
    pub sources: FontSources<'a>,
    /// The width lines are laid out in, in micrometres: the frame's, less
    /// its inset.
    pub width: f32,
    /// Whether lines wrap in the width; unwrapped, they break only at line
    /// separators, and are still aligned in the width.
    pub wrap: bool,
    /// What the run's sizes are multiplied by (a shrink-to-fit frame's
    /// fitted scale, story E4-10); 1 otherwise. Letter spacing is not
    /// scaled.
    pub scale: f32,
}

/// How many paragraphs an engine has laid out, and how many layouts its
/// cache served, since it was made.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LayoutCounters {
    /// Paragraphs laid out, a shrink-to-fit search's included, which shape a
    /// paragraph and measure it at each scale they try ([`layout_frame`]).
    pub layouts: u64,
    /// Paragraphs served from the cache, laid out or, in a shrink-to-fit
    /// search, measured.
    pub hits: u64,
}

/// A text layout engine: the faces it has met, parley's contexts, and the
/// paragraph cache. Each module instance holds its own (S3).
pub struct TextEngine {
    fonts: FontContext,
    layouts: LayoutContext<u32>,
    faces: Faces,
    cache: Cache,
    /// What shrink-to-fit searches measured ([`layout_frame`]).
    fits: Cache,
    /// What [`layout_frame`] keeps of the cached paragraphs of the last
    /// frames it laid out that mix the bitmap face with an outline face
    /// (story E4-51).
    placements: frame::Placements,
    counters: LayoutCounters,
}

impl std::fmt::Debug for TextEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextEngine")
            .field("faces", &self.faces)
            .field("cached", &self.cache.len())
            .field("fits", &self.fits.len())
            .field("counters", &self.counters)
            .finish_non_exhaustive()
    }
}

impl Default for TextEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl TextEngine {
    /// An engine that holds no face and has laid nothing out.
    #[must_use]
    pub fn new() -> Self {
        Self {
            fonts: new_font_context(),
            layouts: LayoutContext::new(),
            faces: Faces::default(),
            cache: Cache::default(),
            fits: Cache::fits(),
            placements: frame::Placements::default(),
            counters: LayoutCounters::default(),
        }
    }

    /// Lays out `request`'s story, paragraph by paragraph, from the cache
    /// where it holds a paragraph's layout.
    ///
    /// # Errors
    ///
    /// A [`LayoutError`] when the width or scale is out of range, the
    /// story's runs do not join to its text, a run names a font that is not
    /// among the fonts, or a face's bytes are missing or unreadable. A run
    /// in the built-in bitmap face is refused with
    /// [`LayoutErrorCode::BitmapNoDpi`]: its cells are whole dots, and only
    /// [`layout_frame`] lays it out, at a frame's dpi. A layout either lays
    /// out the whole story or nothing.
    pub fn lay_out(&mut self, request: &LayoutRequest<'_>) -> Result<StoryLayout, LayoutError> {
        self.lay_out_in(request, None)
    }

    /// [`Self::lay_out`], a run in the bitmap face laid out in cells of
    /// whole dots at `dpi` where it is given (story E4-51).
    fn lay_out_in(
        &mut self,
        request: &LayoutRequest<'_>,
        dpi: Option<u16>,
    ) -> Result<StoryLayout, LayoutError> {
        let runs = self.prepare(request, dpi.is_some())?;
        let has_runs = !request.story.runs.is_empty();
        let frame = Frame {
            width: request.width,
            wrap: request.wrap,
            scale: request.scale,
            dpi,
        };
        let mut layout = StoryLayout {
            paragraphs: Vec::new(),
            height: 0.0,
            layouts: 0,
        };
        for paragraph in story::paragraphs(request.story, &runs) {
            let key = key(&paragraph, &runs, frame);
            let laid = match self.cache.get(&key) {
                Some(laid) => {
                    self.counters.hits += 1;
                    laid
                }
                None => {
                    let laid = Arc::new(paragraph::lay_out(
                        &mut self.layouts,
                        &mut self.fonts,
                        &self.faces,
                        &paragraph,
                        &runs,
                        frame,
                    ));
                    self.counters.layouts += 1;
                    layout.layouts += 1;
                    self.cache.insert(key, Arc::clone(&laid));
                    laid
                }
            };
            place(&mut layout, &paragraph, has_runs, laid);
        }
        Ok(layout)
    }

    /// The story's runs, resolved, once the request's width and scale are
    /// checked and every outline face its runs name is registered; a run in
    /// the bitmap face only where `bitmap` lets the layout lay it out.
    fn prepare(
        &mut self,
        request: &LayoutRequest<'_>,
        bitmap: bool,
    ) -> Result<Vec<ResolvedRun>, LayoutError> {
        if !(request.width.is_finite() && request.width >= 0.0)
            || !(request.scale.is_finite() && request.scale > 0.0)
        {
            return Err(LayoutError::new(LayoutErrorCode::OutOfRange));
        }
        let runs = story::resolve_runs(request.story, request.fonts, bitmap)?;
        let has_runs = !request.story.runs.is_empty();
        for (index, run) in runs.iter().enumerate().filter(|(_, run)| !run.bitmap) {
            self.faces
                .load(&mut self.fonts, &run.face, &request.sources)
                .map_err(|code| LayoutError {
                    code,
                    font: Some(run.font),
                    run: has_runs.then_some(index),
                })?;
        }
        Ok(runs)
    }

    /// How many paragraphs the engine has laid out, and how many its cache
    /// served.
    #[must_use]
    pub fn counters(&self) -> LayoutCounters {
        self.counters
    }

    /// How many paragraph layouts the cache holds. What shrink-to-fit
    /// searches measured ([`layout_frame`]) is kept apart, within bounds of
    /// its own, and not counted.
    #[must_use]
    pub fn cached(&self) -> usize {
        self.cache.len()
    }

    /// About how many bytes the cached layouts take, within
    /// [`MAX_CACHED_BYTES`].
    #[must_use]
    pub fn cached_bytes(&self) -> usize {
        self.cache.bytes()
    }

    /// The sfnt bytes of the face of the resource whose SHA-256 is
    /// `sha256`, once a layout has met it: a WOFF or WOFF2 face unwrapped,
    /// a collection's first face on its own, as the layout reads it. A
    /// backend draws a scene's glyph runs, whose `font` is that SHA-256,
    /// from these bytes (`scene::GlyphOutlines`, story E4-12). `None` for a
    /// resource no layout of this engine has read, or whose bytes are no
    /// face.
    #[must_use]
    pub fn face_data(&self, sha256: &str) -> Option<&[u8]> {
        self.faces.get(sha256).map(|face| face.data.as_slice())
    }

    /// Drops each face whose resource `keep` does not keep, with its bytes,
    /// and forgets each resource it refused that `keep` does not keep; a
    /// later layout reads a dropped face again from its sources. Returns how
    /// many faces it dropped.
    ///
    /// The engine's faces are copies of their resources' bytes, outside the
    /// resource store's ceiling, so a module that drops resources from its
    /// store drops their faces too (story E4-14, after E2-47's
    /// `retainResources`). The font collection and parley's layout context,
    /// which may hold a face's data, are made anew with the faces kept; the
    /// cached layouts stay, as they hold no face's data and a face read again
    /// from the same bytes lays them out the same.
    pub fn retain_faces(&mut self, keep: impl Fn(&str) -> bool) -> usize {
        let dropped = self.faces.retain(&keep);
        if dropped > 0 {
            let mut fonts = new_font_context();
            self.faces.register_again(&mut fonts);
            self.fonts = fonts;
            self.layouts = LayoutContext::new();
        }
        dropped
    }

    /// How many faces the engine holds.
    #[must_use]
    pub fn faces(&self) -> usize {
        self.faces.len()
    }

    /// How many families the engine's font collection registers: one a face
    /// it holds, each under the SHA-256 of its resource, as long as
    /// [`retain_faces`](Self::retain_faces) makes the collection anew with
    /// the faces it keeps. For tests.
    #[doc(hidden)]
    #[must_use]
    pub fn registered_families(&mut self) -> usize {
        self.fonts.collection.family_names().count()
    }

    /// Drops every cached layout, and what searches measured; the faces
    /// stay.
    pub fn clear_cache(&mut self) {
        self.cache.clear();
        self.fits.clear();
        self.placements.clear();
    }
}

/// The sfnt face in a font resource's bytes, as an engine reads it
/// ([`TextEngine::face_data`]): for the PDF and SVG backends, which draw a
/// scene's glyph runs from the document's fonts when the engine that laid
/// them out is not lent to them (stories E4-23 and E4-29). `None` when the
/// bytes hold no face the engine reads.
#[cfg(all(feature = "model", feature = "v5"))]
pub(crate) fn face_sfnt(bytes: Vec<u8>) -> Option<Vec<u8>> {
    fonts::sfnt(bytes).ok()
}

/// A font context whose collection discovers no system font: only the
/// documents' faces.
fn new_font_context() -> FontContext {
    FontContext {
        collection: Collection::new(CollectionOptions {
            shared: false,
            system_fonts: false,
        }),
        source_cache: SourceCache::default(),
    }
}

/// The cache key of `paragraph`, whose runs, resolved, are `runs`, laid out
/// in `frame`.
fn key(paragraph: &Paragraph<'_>, runs: &[ResolvedRun], frame: Frame) -> Key {
    let runs = &runs[paragraph.runs.clone()];
    Key {
        text: paragraph.text.as_ref().into(),
        spans: runs
            .iter()
            .map(|run| SpanKey {
                len: run.within(&paragraph.range).len() as u32,
                face: Arc::clone(&run.face),
                size: run.size,
                letter_spacing: run.letter_spacing,
            })
            .collect(),
        align: paragraph.align,
        line_height: paragraph.line_height,
        width: frame.width.to_bits(),
        scale: frame.scale.to_bits(),
        wrap: frame.wrap,
        dpi: frame.dpi.filter(|_| runs.iter().any(|run| run.bitmap)),
    }
}

/// Places `laid`, the layout of `paragraph`, under the paragraphs `layout`
/// holds.
fn place(
    layout: &mut StoryLayout,
    paragraph: &Paragraph<'_>,
    has_runs: bool,
    laid: Arc<ParagraphLayout>,
) {
    let top = layout.height;
    layout.height += laid.height;
    layout.paragraphs.push(PlacedParagraph {
        start: paragraph.start,
        top,
        first_run: has_runs.then_some(paragraph.runs.start),
        layout: laid,
    });
}
