// SPDX-License-Identifier: AGPL-3.0-or-later
//! A text frame laid out (story E4-10): its story in the frame's content
//! box, fitted as its `overflow` says, with the lines it keeps placed by its
//! `verticalAlign`.
//!
//! - **The content box** is the frame's box less `inset` on each side, its
//!   width and height clamped at 0, so a frame whose inset meets in its
//!   middle lays its story out at width 0 rather than failing
//!   (`layout.out_of_range`, which a negative width would give, stays
//!   unreachable from a document; story E4-14). Lines are laid out in its
//!   width; x counts from its left edge, y from its top.
//! - **Wrapping.** `word-wrap` and `auto-height` wrap lines in the content
//!   box's width; `no-wrap`, `clip` and `shrink-to-fit` lay out one line
//!   per paragraph, as the canvas does (mb-studio's `ui/canvas/text-fit.ts`,
//!   `textStyle`) and as v5 does a text with runs (`v5/render/runs.rs`,
//!   `lay_out`), so that a label set to shrink keeps its one line. v5 draws
//!   a text without runs (`v5/render.rs`, `text_embedded`) on one line, its
//!   line feeds included; no corpus frame has one, and the difference
//!   belongs on story E4-22's re-baseline list.
//! - **Kept lines.** Every frame but an `auto-height` one keeps the lines
//!   whose baseline lies inside the content box, and always the first, and
//!   is drawn clipped to its box, as v5 keeps and clips them
//!   (`v5/render.rs`, `lines_with_baseline_inside`; `runs.rs`, `lay_out`)
//!   and the canvas clips them (`text-fit.ts`, `clipsText`). An
//!   `auto-height` frame keeps every line and is as tall as its story plus
//!   both insets.
//! - **Vertical alignment** places the kept lines in the content box: their
//!   top at its top, their middle at its middle, or their bottom at its
//!   bottom, above its top when they are taller than it, as v5 places them.
//! - **Shrink-to-fit** never wraps (decision 14 of the E4 stories). It
//!   finds the largest scale, in permille, at most 1000, at which the story
//!   fits, by bisection on one scale of every run's size, in at most
//!   [`MAX_SHRINK_LAYOUTS`] layouts; letter spacing does not scale, as in v5.
//!   The story fits (decision 16) when every line is as narrow as the
//!   content box, no line after the first has its baseline below it (so
//!   none is dropped), and its text height is as short as it: from the top
//!   of its first line's text to the lowest bottom of any line's text, a
//!   line's text being its largest size tall and centred in its line box.
//!   Without a line height that is the story's height; with one, the
//!   story's height less the half-leading above its first line and below
//!   its last (at a line height of 1000 or more; below it, the lowest bottom
//!   of any line's text). One line fits when its largest size is as short as
//!   the box, as v5 fits a text without runs (`v5/render.rs`,
//!   `text_embedded`) and the canvas fits every text (`text-fit.ts`,
//!   `fittedFontSize` and `runsFit`); v5's text with runs fits whole line
//!   boxes (`runs.rs`), so such a frame bound by its height takes the
//!   canvas's size, larger than v5 printed it. The scale's layouts are
//!   measured, not read back, and only the scale found is read back; a
//!   failing layout stops at its first paragraph that does not fit, and the
//!   engine keeps what each layout measured, in a cache of its own beside
//!   the paragraph cache, so laying the frame out again lays out nothing.
//!   When the story does not fit at 1 permille it is laid out there, and
//!   drops its lines as above. [`FrameContext::scale`] lays a shrink-to-fit
//!   frame out at a scale the caller gives instead, in one layout: the
//!   editor's fallback for a frame whose search misses the keystroke budget,
//!   such as a story of many paragraphs (mb-studio's E4-40 record).
//! - **Overflow.** [`FrameLayout::overflows`] is true when a line is
//!   dropped, when the story is shrunk, or when a frame that clips keeps a
//!   line wider than its content box, which the clip cuts.
//! - **The bitmap face.** A story whose every run is in the built-in
//!   `bitmap-8x8` face is laid out in whole dots at [`FrameContext::dpi`],
//!   as v5 lays it out and the scene draws it (story E4-11): v5's breakers,
//!   its kept lines and placement, and its shrink-to-fit one dot at a time,
//!   whose rules for a story without runs and for one with runs decision 16
//!   keeps. The module documentation of `layout/bitmap.rs` says how its
//!   lines become a [`FrameLayout`].
//! - **The bitmap face beside an outline face** (story E4-51, decision 19
//!   of the E4 stories). A story that mixes them is laid out as a story in
//!   outline faces, by parley, at [`FrameContext::dpi`], which it needs:
//!   each piece of its text in the bitmap face between two break
//!   opportunities is an inline box of whole cells at that dpi, read back
//!   as one cluster per character on whole dots of the content box
//!   (`layout/mixed.rs`), and each line with such a cluster has its
//!   baseline moved to the nearest dot of the content box, its outline
//!   glyphs with it, once the frame has placed its lines. Shrink-to-fit
//!   scales a run in the face with the others, its size rounded to dots
//!   after.
//!
//! Lengths are micrometres in `f32`, as the paragraphs' (E4-09), never
//! rounded to dots but a story's in the bitmap face, which are whole dots
//! at the frame's dpi: the frame's own lengths, whole micrometres, are
//! converted as the layout converts sizes, and a scene that draws the frame
//! rounds what it emits with its own conversions (`scene::build`,
//! `coordinate` and `point`).

use std::collections::HashMap;
use std::sync::Arc;

use super::bitmap::{self, FACE};
use super::cache::{Cached, Key};
use super::error::{LayoutError, LayoutErrorCode};
use super::mixed::{self, Cells};
use super::paragraph::{self, Built, Fit, Frame};
use super::story::{self, Paragraph, ResolvedRun};
use super::types::{
    Hyphen, Line, LineEnd, ParagraphLayout, PlacedParagraph, StoryLayout, TextRange,
};
use super::{FontSources, LayoutRequest, TextEngine, key, place};
use crate::bitmap::frame::{StoryFaces, story_faces};
use crate::model::generated::{ElementOverflow, ElementVerticalAlign};
use crate::model::{Element, Font, FontSource, Story};

/// The most layouts a shrink-to-fit search makes: one at 1000 permille, then
/// a bisection of the 1,000 scales below it in at most ten.
pub const MAX_SHRINK_LAYOUTS: u32 = 11;

/// How a frame fits its story (`overflow`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Overflow {
    /// One line per paragraph, kept while its baseline is in the box.
    NoWrap,
    /// Lines wrapped in the box's width, kept while their baseline is in
    /// the box.
    WordWrap,
    /// One line per paragraph, kept while its baseline is in the box, as
    /// `no-wrap`.
    Clip,
    /// One line per paragraph, every run's size scaled down until the story
    /// fits the box.
    ShrinkToFit,
    /// Lines wrapped in the box's width, every one kept, the frame as tall
    /// as its story plus both insets.
    AutoHeight,
}

impl Overflow {
    /// Whether lines wrap in the content box's width.
    #[must_use]
    pub const fn wraps(self) -> bool {
        matches!(self, Self::WordWrap | Self::AutoHeight)
    }

    /// Whether the frame keeps only the lines whose baseline is in its
    /// content box, and is drawn clipped to its box: every mode but
    /// `auto-height`.
    #[must_use]
    pub const fn clips(self) -> bool {
        !matches!(self, Self::AutoHeight)
    }
}

/// Where a frame places the lines it keeps (`verticalAlign`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum VerticalAlign {
    /// Their top at the content box's top.
    #[default]
    Top,
    /// Their middle at the content box's middle.
    Middle,
    /// Their bottom at the content box's bottom.
    Bottom,
}

/// What the layout reads of a text frame: its box's size, its inset, how it
/// fits its story and where it places its lines. Lengths are whole
/// micrometres, as the document holds them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TextFrame {
    /// The box's width.
    pub width: u64,
    /// The box's height. An `auto-height` frame's laid-out height is its
    /// story's instead ([`FrameLayout::frame_height`]).
    pub height: u64,
    /// The space between the box and its content box, on each side.
    pub inset: u64,
    /// How the frame fits its story.
    pub overflow: Overflow,
    /// Where it places its lines.
    pub vertical_align: VerticalAlign,
}

impl TextFrame {
    /// The frame `element` is, or `None` when it is not a text frame. A
    /// frame set along a path (story E4-13) gives its box all the same.
    #[must_use]
    pub fn of(element: &Element) -> Option<Self> {
        let Element::Text {
            transform,
            inset,
            overflow,
            vertical_align,
            ..
        } = element
        else {
            return None;
        };
        Some(Self {
            width: transform.width.0.get(),
            height: transform.height.0.get(),
            inset: u64::try_from(inset.0).unwrap_or(0),
            overflow: match overflow {
                ElementOverflow::NoWrap => Overflow::NoWrap,
                ElementOverflow::WordWrap => Overflow::WordWrap,
                ElementOverflow::Clip => Overflow::Clip,
                ElementOverflow::ShrinkToFit => Overflow::ShrinkToFit,
                ElementOverflow::AutoHeight => Overflow::AutoHeight,
            },
            vertical_align: match vertical_align {
                ElementVerticalAlign::Top => VerticalAlign::Top,
                ElementVerticalAlign::Middle => VerticalAlign::Middle,
                ElementVerticalAlign::Bottom => VerticalAlign::Bottom,
            },
        })
    }
}

/// What lays a frame out: the engine, where the bytes of the fonts'
/// resources are, and, for the editor's fallback, a fixed scale.
#[derive(Debug)]
pub struct FrameContext<'a> {
    /// The engine, whose faces and paragraph cache the layout uses.
    pub engine: &'a mut TextEngine,
    /// Where the bytes of the fonts' resources are.
    pub sources: FontSources<'a>,
    /// Lays a `shrink-to-fit` frame out at this scale, in permille from 1 to
    /// 1000, in one layout, without searching (story E4-10 task 6): the
    /// editor's fallback for a frame whose search misses the keystroke
    /// budget, such as a story of many paragraphs, which lays the frame out
    /// at its current scale while the user types and searches when typing
    /// pauses (mb-studio's E4-40 record). The frame's lines are kept, placed
    /// and reported as at a scale the search found. A frame of another
    /// overflow ignores it, and so does a story in the bitmap face, whose
    /// steps lay no paragraph out.
    pub scale: Option<u16>,
    /// The resolution, in dots per inch, that a story in the built-in bitmap
    /// face is laid out at, in whole dots (story E4-11): the request's
    /// `dpi`, which a story in the face needs (E2-41). A story in outline
    /// faces does not read it.
    pub dpi: Option<u16>,
}

/// A frame's content box: its box less its inset on each side, in
/// micrometres from the box's top left corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContentBox {
    /// Its left edge: the inset.
    pub x: f32,
    /// Its top edge: the inset.
    pub y: f32,
    /// The width lines are laid out in: the box's less both insets, at
    /// least 0.
    pub width: f32,
    /// Its height: the box's less both insets, at least 0; for an
    /// `auto-height` frame, its story's.
    pub height: f32,
}

/// A text frame laid out ([`layout_frame`]).
#[derive(Debug, Clone, PartialEq)]
pub struct FrameLayout {
    /// The story laid out in the content box's width, at
    /// [`scale`](FrameLayout::scale) for a shrink-to-fit frame: every line,
    /// the dropped ones included, which the editor's fallback may show
    /// while the user types. Its x count from the content box's left edge,
    /// and its y from the story's top, which is [`top`](FrameLayout::top)
    /// below the content box's top.
    pub story: StoryLayout,
    /// The content box.
    pub content: ContentBox,
    /// The y of the story's top below the content box's top, where the
    /// frame's vertical alignment places the lines it keeps: negative when
    /// they are taller than the box and not set at its top.
    pub top: f32,
    /// How many of the story's lines the frame keeps, in order
    /// ([`StoryLayout::lines`]): the first, and each after it whose
    /// baseline is in the content box, or every line of an `auto-height`
    /// frame. The others are dropped.
    pub kept: usize,
    /// Whether the frame is drawn clipped to its box: every overflow but
    /// `auto-height`.
    pub clipped: bool,
    /// The frame's height as it is drawn: its box's, or for an
    /// `auto-height` frame its [`height`](FrameLayout::height); for a story
    /// in the bitmap face, the larger of its box's height and its height, as
    /// v5 measures it (story E4-11).
    pub frame_height: f32,
    /// The height the story needs at the content box's width, plus both
    /// insets (`TextMetrics.height`): what an `auto-height` frame's height
    /// is (E4-38). For a shrink-to-fit frame at the scale it found, it can
    /// exceed the frame by the half-leading above the first line and below
    /// the last, which the fit leaves out, while `overflows` stays false.
    pub height: f32,
    /// A shrink-to-fit frame's scale, in permille from 1 to 1000
    /// (`TextMetrics.scale`); `None` for another overflow.
    pub scale: Option<u16>,
    /// Whether the story does not fit the frame (`TextMetrics.overflows`):
    /// a line is dropped, the story is shrunk, or a frame that clips keeps
    /// a line wider than its content box.
    pub overflows: bool,
    /// How many times the story was laid out: 1, or up to
    /// [`MAX_SHRINK_LAYOUTS`] for a shrink-to-fit search. The paragraphs
    /// laid out are the story's [`layouts`](StoryLayout::layouts).
    pub layouts: u32,
    /// For a story with text in the built-in bitmap face, what its cells
    /// are drawn with, which each of its pieces in the face carries
    /// ([`TextPiece::bitmap`], story E4-14); `None` for a story in outline
    /// faces only.
    pub bitmap: Option<BitmapCells>,
}

/// How the cells of a story in the built-in bitmap face are drawn, as the
/// scene draws them ([`BitmapText`](crate::scene::BitmapText), story E4-11),
/// for its pieces (story E4-14, decision 19 of the E4 stories).
#[derive(Debug, Clone, PartialEq)]
pub struct BitmapCells {
    /// The side of one dot in micrometres, at the dpi the face is laid out
    /// at ([`FrameContext::dpi`]), to whole nanometres: the scene's
    /// `BitmapText::dot` at that dpi.
    pub dot: f64,
    /// The dpi the face is laid out at ([`FrameContext::dpi`]), on whose
    /// dots the story's lengths lie, which gives them back as whole dots
    /// ([`BitmapPiece::x`] and [`BitmapPiece::baseline`]).
    pub dpi: u16,
    /// How each run draws its cells, by its index in the story's `runs`
    /// ([`TextPiece::run`]); one, the defaults', for a story without runs.
    /// `None` for a run in an outline face, beside the bitmap face (story
    /// E4-51).
    pub runs: Vec<Option<BitmapRun>>,
    /// The bits of each cluster, paragraph by paragraph
    /// ([`StoryLayout::paragraphs`]), each paragraph's in the order of its
    /// [`ParagraphLayout::clusters`]: the rows of the character the cluster
    /// draws in its cell, as [`BitmapPiece::cells`] gives them; `None` for
    /// a cluster in an outline face.
    pub cells: Vec<Vec<Option<[u8; 8]>>>,
}

/// How one run of a story in the bitmap face draws its cells, in dots
/// ([`BitmapCells::runs`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BitmapRun {
    /// [`BitmapPiece::scale`].
    pub scale: u32,
    /// [`BitmapPiece::advance`].
    pub advance: i64,
    /// [`BitmapPiece::slant`].
    pub slant: u16,
    /// [`BitmapPiece::underline`].
    pub underline: Option<u32>,
}

impl FrameLayout {
    /// The lines the frame keeps, in order, with their paragraph.
    pub fn lines(&self) -> impl Iterator<Item = (&PlacedParagraph, &Line)> + '_ {
        self.story.lines().take(self.kept)
    }

    /// How many lines the frame drops.
    #[must_use]
    pub fn dropped(&self) -> usize {
        self.story.lines().count() - self.kept
    }

    /// The baseline of `line`, of `paragraph`, in micrometres below the
    /// content box's top.
    #[must_use]
    pub fn baseline(&self, paragraph: &PlacedParagraph, line: &Line) -> f32 {
        self.top + paragraph.top + line.baseline
    }

    /// The editor's table of the lines the frame keeps and their clusters
    /// (story E4-14 task 6).
    #[must_use]
    pub fn table(&self) -> TextTable {
        let mut table = TextTable {
            lines: Vec::new(),
            clusters: Vec::new(),
        };
        let lines = self
            .story
            .paragraphs
            .iter()
            .enumerate()
            .flat_map(|(index, paragraph)| {
                paragraph
                    .layout
                    .lines
                    .iter()
                    .map(move |line| (index, paragraph, line))
            })
            .take(self.kept);
        for (paragraph_index, paragraph, line) in lines {
            let index = table.lines.len();
            let top = self.top + paragraph.top;
            table.lines.push(TableLine {
                text: line.text.offset_by(paragraph.start),
                top: top + line.top,
                height: line.height,
                baseline: top + line.baseline,
                x: line.x,
                width: line.width,
                paragraph: paragraph_index,
            });
            let clusters = line.clusters.start as usize..line.clusters.end as usize;
            table
                .clusters
                .extend(
                    paragraph.layout.clusters[clusters]
                        .iter()
                        .map(|cluster| TableCluster {
                            text: cluster.text.offset_by(paragraph.start),
                            line: index,
                            x: cluster.x,
                            advance: cluster.advance,
                            flags: cluster.flags,
                        }),
                );
        }
        table
    }

    /// The frame's layout as `TextMetrics` gives it to the editor (mb-studio's
    /// `engine.ts`), each line with its pieces (story E4-14).
    #[must_use]
    pub fn metrics(&self) -> TextMetrics {
        let lines = self
            .story
            .paragraphs
            .iter()
            .enumerate()
            .flat_map(|(index, paragraph)| {
                paragraph
                    .layout
                    .lines
                    .iter()
                    .map(move |line| (index, paragraph, line))
            })
            .take(self.kept);
        TextMetrics {
            lines: lines
                .map(|(index, paragraph, line)| {
                    let baseline = self.baseline(paragraph, line);
                    TextLine {
                        text: line.text.offset_by(paragraph.start),
                        baseline,
                        width: line.width,
                        pieces: pieces(paragraph, line, baseline, self.bitmap.as_ref(), index),
                    }
                })
                .collect(),
            height: self.height,
            overflows: self.overflows,
            scale: self.scale,
        }
    }
}

/// The pieces of `line`, of `paragraph`, the story's paragraph `index`, as
/// [`TextLine::pieces`] gives them, each of a story in the bitmap face with
/// its cells from `bitmap` and its x and the line's `baseline` in dots.
fn pieces(
    paragraph: &PlacedParagraph,
    line: &Line,
    baseline: f32,
    bitmap: Option<&BitmapCells>,
    index: usize,
) -> Vec<TextPiece> {
    let hyphen = match line.end {
        LineEnd::SoftHyphen(hyphen) => Some(hyphen),
        _ => None,
    };
    paragraph
        .layout
        .pieces(line)
        .map(|piece| {
            let run = paragraph.run(piece.span);
            TextPiece {
                text: piece.text.offset_by(paragraph.start),
                x: piece.x,
                width: piece.width,
                run,
                word_spacing: line.word_spacing,
                // The soft hyphen the line wraps at is its last character,
                // and the hyphen it draws belongs to its cluster.
                hyphen: hyphen.filter(|_| piece.text.end == line.text.end),
                missing: piece.missing,
                control: piece.control,
                bitmap: bitmap.and_then(|bitmap| {
                    let style = bitmap.runs.get(run.unwrap_or(0)).copied().flatten()?;
                    let clusters = piece.clusters.start as usize..piece.clusters.end as usize;
                    Some(BitmapPiece {
                        dot: bitmap.dot,
                        x: whole_dots(piece.x, bitmap.dpi),
                        baseline: whole_dots(baseline, bitmap.dpi),
                        scale: style.scale,
                        advance: style.advance,
                        slant: style.slant,
                        underline: style.underline,
                        cells: bitmap.cells.get(index)?.get(clusters)?.to_vec(),
                    })
                }),
            }
        })
        .collect()
}

/// `micrometres`, a length of a story in the bitmap face, which lies on the
/// dots of `dpi`, as those dots. The layout gives the face's whole dots as
/// `f32` micrometres, within a tenth of a micrometre of the dot in a box
/// narrower than a metre, far less than half a dot at any dpi, so rounding
/// gives the dot back. Dividing by [`BitmapCells::dot`] would not: rounded
/// to nanometres, the dot is off by up to half a nanometre, which adds up
/// to nearly a dot over 300 mm at 2400 dpi.
fn whole_dots(micrometres: f32, dpi: u16) -> i64 {
    #[allow(clippy::cast_possible_truncation)]
    let dots = (f64::from(micrometres) * f64::from(dpi) / 25_400.0).round() as i64;
    dots
}

/// A frame's layout as the editor reads it: mb-studio's `TextMetrics`
/// (`engine.ts`), which `measureText` returns (story E4-14).
#[derive(Debug, Clone, PartialEq)]
pub struct TextMetrics {
    /// The lines the frame keeps, in order.
    pub lines: Vec<TextLine>,
    /// [`FrameLayout::height`].
    pub height: f32,
    /// [`FrameLayout::overflows`].
    pub overflows: bool,
    /// [`FrameLayout::scale`].
    pub scale: Option<u16>,
}

/// One line of [`TextMetrics`]: mb-studio's `TextLine`.
#[derive(Debug, Clone, PartialEq)]
pub struct TextLine {
    /// Its text, in the story's text laid out: `start` and `end` are its
    /// UTF-16 offsets.
    pub text: TextRange,
    /// Its baseline, in micrometres below the content box's top.
    pub baseline: f32,
    /// Its width in the box ([`Line::width`]).
    pub width: f32,
    /// Its pieces, left to right (story E4-14): spike S2's piece mode, which
    /// the canvas draws one SVG `<text>` per piece in (E4-37), and from which
    /// the agent route builds its v5 text (E4-35).
    pub pieces: Vec<TextPiece>,
}

/// One piece of a [`TextLine`] ([`ParagraphLayout::pieces`](super::ParagraphLayout::pieces)):
/// consecutive clusters of the line, in visual order, of one run, which
/// either all have a glyph in the run's face or all lack one.
///
/// A piece covers its characters as the story's text holds them: soft
/// hyphens (U+00AD) included, which draw nothing, but for the one a line
/// wraps at, which draws [`hyphen`](TextPiece::hyphen); a line's trailing
/// spaces included.
#[derive(Debug, Clone, PartialEq)]
pub struct TextPiece {
    /// Its text, in the story's text laid out: `start` and `end` are its
    /// UTF-16 offsets.
    pub text: TextRange,
    /// The left edge of its first cluster, in micrometres from the content
    /// box's left edge, the line's alignment included.
    pub x: f32,
    /// From its first cluster's left edge to its last one's right edge, in
    /// micrometres: letter spacing, justification and the hyphen at a soft
    /// hyphen the line wraps at included.
    pub width: f32,
    /// The index in the story's `runs` of its run, whose colour, underline
    /// and italic it is drawn with; `None` when the story has no runs and
    /// its defaults style the whole text.
    pub run: Option<usize>,
    /// The extra advance, in micrometres, that justification gives each of
    /// the line's word separators ([`Line::word_spacing`]): 0 but on a
    /// justified line that is not its paragraph's last. The same for every
    /// piece of a line.
    pub word_spacing: f32,
    /// What the line ends with when it wraps at a soft hyphen, on the piece
    /// that ends with that soft hyphen: U+2010, else U+002D, else nothing,
    /// as its face has them ([`Hyphen`]). `None` on every other piece.
    pub hyphen: Option<Hyphen>,
    /// Whether its run's face has no glyph for its characters, which it
    /// draws as the face's `.notdef` (decision 10): the canvas draws them in
    /// its fallback face, and the text inspector shows its notice (E4-37).
    pub missing: bool,
    /// Whether its characters are control characters only
    /// ([`ClusterFlags::CONTROL`](super::ClusterFlags::CONTROL)), such as a
    /// tab: they take the advance of the face's `.notdef` and draw nothing,
    /// in the scene (story E4-12) and on the canvas. Never
    /// [`missing`](TextPiece::missing).
    pub control: bool,
    /// For a piece in the built-in bitmap face, what the canvas draws its
    /// cells with, as the scene draws them (story E4-14, decision 19 of the
    /// E4 stories); `None` in an outline face.
    pub bitmap: Option<BitmapPiece>,
}

/// What a piece in the built-in bitmap face draws ([`TextPiece::bitmap`]):
/// its cells, as the scene's [`BitmapText`](crate::scene::BitmapText) draws
/// them (story E4-11), so that the canvas draws the dots the label prints
/// (E4-37, decision 19 of the E4 stories).
///
/// Its first cell's left edge is [`x`](Self::x) dots right of the content
/// box's left edge, and cell `i`'s `i` times [`advance`](Self::advance) dots
/// right of that, each standing on the line's [`baseline`](Self::baseline):
/// a cell's top-left bit's top-left dot is `8 x scale` dots above it. The
/// dots count from the content box's top left corner, which the scene
/// places on whole dots of the page as it places a box
/// (`scene::code::placement`), and the frame's box, on dots too, clips
/// them.
#[derive(Debug, Clone, PartialEq)]
pub struct BitmapPiece {
    /// The side of one dot in micrometres, at the dpi the face is laid out
    /// at, to whole nanometres: the scene's `BitmapText::dot`.
    pub dot: f64,
    /// The piece's [`x`](TextPiece::x) in whole dots of the dpi the face is
    /// laid out at, from the content box's left edge.
    pub x: i64,
    /// Its line's [`baseline`](TextLine::baseline) in whole dots, from the
    /// content box's top edge.
    pub baseline: i64,
    /// The dots each of a cell's 8 by 8 bits covers, across and down.
    pub scale: u32,
    /// The advance of each cell, in dots: `8 x scale` plus the run's letter
    /// spacing in dots, at least 1.
    pub advance: i64,
    /// How far an italic run's cells lean, in permille: each row of dots
    /// moves right by its height above the baseline times `slant / 1000`,
    /// rounded towards zero; 213 for an italic run, as v5 slants it, else 0.
    pub slant: u16,
    /// The underline's thickness in dots, from the baseline down, across
    /// every cell of the piece; `None` when the run is not underlined. Like
    /// the scene's rule, it covers the piece's trailing spaces.
    pub underline: Option<u32>,
    /// The eight rows of bits of each character, one a cluster, left to
    /// right: top first, the least significant bit leftmost, as the scene's
    /// `BitmapCell::rows`; `None` for a character outside ASCII, which the
    /// face lacks and which draws nothing. A space and a control character
    /// light no bit. In a story without runs that wraps, one space stands
    /// for the white space between two words, as one cluster.
    pub cells: Vec<Option<[u8; 8]>>,
}

/// The editor's table of a frame's layout (story E4-14 task 6, mb-studio's
/// E4-40 record), from which its helpers place the caret and the selection
/// without calling the engine (E4-41): the lines the frame keeps, and their
/// clusters in visual order.
#[derive(Debug, Clone, PartialEq)]
pub struct TextTable {
    /// The lines the frame keeps, in order: [`TextMetrics::lines`]'s.
    pub lines: Vec<TableLine>,
    /// The clusters of those lines, line by line, each line's left to
    /// right.
    pub clusters: Vec<TableCluster>,
}

/// One line of a [`TextTable`]. Lengths are micrometres; x counts from the
/// content box's left edge and y from its top, the frame's vertical
/// alignment included.
#[derive(Debug, Clone, PartialEq)]
pub struct TableLine {
    /// Its text, in the story's text laid out, its trailing spaces
    /// included.
    pub text: TextRange,
    /// The top of its line box.
    pub top: f32,
    /// Its line box's height: from its baseline to the next line's.
    pub height: f32,
    /// Its baseline.
    pub baseline: f32,
    /// The left edge of its first cluster, after alignment ([`Line::x`]).
    pub x: f32,
    /// Its width, justification included and its hanging spaces left out
    /// ([`Line::width`]).
    pub width: f32,
    /// The index of its paragraph in the story: the text between line
    /// feeds.
    pub paragraph: usize,
}

/// One cluster of a [`TextTable`]: a grapheme, on either side of which the
/// caret can stand ([`Cluster`](super::Cluster)).
#[derive(Debug, Clone, PartialEq)]
pub struct TableCluster {
    /// Its text, in the story's text laid out. A soft hyphen that a line
    /// wraps at keeps its own range, and the hyphen it draws, with its
    /// width, belongs to it (the fork's soft hyphen fix, story E4-01).
    pub text: TextRange,
    /// The index of its line in [`TextTable::lines`].
    pub line: usize,
    /// Its left edge, from the content box's left edge.
    pub x: f32,
    /// Its advance, letter spacing and justification included; the clusters
    /// of a ligature share its advance evenly.
    pub advance: f32,
    /// Its flags: right to left, a space, a word's start, the end of a line
    /// that wraps, a ligature's continuation, missing from its face, and a
    /// control character.
    pub flags: super::ClusterFlags,
}

/// Lays out `story`, the story `frame` shows, whose runs name `fonts`, in the
/// frame (see the module documentation).
///
/// # Errors
///
/// What [`TextEngine::lay_out`] refuses: a font whose bytes are missing or
/// unreadable, and on a story that validation refuses first, runs that do
/// not join to the text or a font not among `fonts`. A story with text in
/// the bitmap face without a [`FrameContext::dpi`] is
/// [`LayoutErrorCode::BitmapNoDpi`]. A [`FrameContext::scale`] that is not
/// from 1 to 1000 is [`LayoutErrorCode::OutOfRange`]; a frame's own lengths
/// never are.
pub fn layout_frame(
    frame: &TextFrame,
    story: &Story,
    fonts: &[Font],
    context: &mut FrameContext<'_>,
) -> Result<FrameLayout, LayoutError> {
    // A story whose every run is in the bitmap face is laid out in whole
    // dots (story E4-11); one that mixes faces by parley, its text in the
    // bitmap face in whole cells at the frame's dpi (story E4-51).
    let dpi = match story_faces(story, fonts) {
        Ok(StoryFaces::Bitmap) => return bitmap::layout_frame(frame, story, context),
        Ok(StoryFaces::Mixed) => Some(
            context
                .dpi
                .filter(|dpi| *dpi > 0)
                .ok_or(LayoutError::new(LayoutErrorCode::BitmapNoDpi))?,
        ),
        _ => None,
    };
    let inset = i128::from(frame.inset);
    let inside = |length: u64| (i128::from(length) - 2 * inset).max(0) as f32;
    let width = inside(frame.width);
    let request = LayoutRequest {
        story,
        fonts,
        sources: context.sources,
        width,
        wrap: frame.overflow.wraps(),
        scale: 1.0,
    };
    let (story, scale, layouts) = match (frame.overflow, context.scale) {
        (Overflow::ShrinkToFit, Some(permille)) => {
            if !(1..=1000).contains(&permille) {
                return Err(LayoutError::new(LayoutErrorCode::OutOfRange));
            }
            let request = LayoutRequest {
                scale: scale_of(permille),
                ..request
            };
            (context.engine.lay_out_in(&request, dpi)?, Some(permille), 1)
        }
        (Overflow::ShrinkToFit, None) => {
            let (story, permille, layouts) =
                context.engine.shrink(&request, inside(frame.height), dpi)?;
            (story, Some(permille), layouts)
        }
        _ => (context.engine.lay_out_in(&request, dpi)?, None, 1),
    };
    let mut story = story;

    let both_insets = 2.0 * frame.inset as f32;
    let auto_height = frame.overflow == Overflow::AutoHeight;
    let content = ContentBox {
        x: frame.inset as f32,
        y: frame.inset as f32,
        width,
        height: if auto_height {
            story.height
        } else {
            inside(frame.height)
        },
    };
    // The first line, and each after it whose baseline is in the box.
    let lines = story.lines().count();
    let kept = if frame.overflow.clips() {
        1 + story
            .lines()
            .skip(1)
            .take_while(|(paragraph, line)| paragraph.top + line.baseline <= content.height)
            .count()
    } else {
        lines
    };
    // The kept lines end where the first dropped one starts.
    let bottom = story
        .lines()
        .nth(kept)
        .map_or(story.height, |(paragraph, line)| paragraph.top + line.top);
    let top = match frame.vertical_align {
        VerticalAlign::Top => 0.0,
        VerticalAlign::Middle => (content.height - bottom) / 2.0,
        VerticalAlign::Bottom => content.height - bottom,
    };
    let clipped = frame.overflow.clips();
    let cut = clipped
        && story
            .lines()
            .take(kept)
            .any(|(_, line)| line.natural_width > content.width);
    let height = story.height + both_insets;
    let bitmap = match dpi {
        Some(dpi) => {
            let cells = place_mixed(
                &mut story,
                request.story,
                top,
                dpi,
                &mut context.engine.placements,
            );
            Some(mixed_cells(
                request.story,
                fonts,
                cells,
                scale.map_or(1.0, scale_of),
                dpi,
            ))
        }
        None => None,
    };
    Ok(FrameLayout {
        content,
        top,
        kept,
        clipped,
        frame_height: if auto_height {
            height
        } else {
            frame.height as f32
        },
        height,
        overflows: kept < lines || scale.is_some_and(|permille| permille < 1000) || cut,
        scale,
        layouts,
        story,
        bitmap,
    })
}

/// What [`layout_frame`] keeps of the paragraphs of the stories that mix
/// the bitmap face with an outline face (story E4-51) it laid out last, so
/// that a frame laid out again from the engine's cache neither reads its
/// cells again nor copies its paragraphs to move their lines on dots: by
/// the address of each paragraph's cached layout, for as long as the cache
/// holds it and the frame is among the last [`KEPT_LAYOUTS`] laid out.
#[derive(Debug, Default)]
pub(super) struct Placements {
    by_layout: HashMap<usize, Placed>,
    /// How many frames that mix the faces were laid out.
    layouts: u64,
}

impl Placements {
    /// Forgets every paragraph.
    pub(super) fn clear(&mut self) {
        self.by_layout.clear();
    }
}

/// How many frames that mix the faces [`Placements`] keeps the paragraphs
/// of: a layout of the frames of a page, each laid out again as the editor
/// changes one, reads each from what it kept. Each frame's paragraphs are
/// kept as moved, a copy of their cached layout beyond the cache's bytes.
const KEPT_LAYOUTS: u64 = 8;

/// One paragraph of [`Placements`].
#[derive(Debug)]
struct Placed {
    /// The paragraph's layout as the cache holds it, its address the key.
    source: Arc<ParagraphLayout>,
    /// The bits of its clusters ([`BitmapCells::cells`]).
    cells: Vec<Option<[u8; 8]>>,
    /// Its layout with its lines on whole dots ([`on_dots`]), the source's
    /// when none moves, for the distance of its top below the content box's
    /// top, as bits, and the dpi it was last placed at.
    placed: Option<(u32, u16, Arc<ParagraphLayout>)>,
    /// The count of [`Placements::layouts`] that last read it.
    used: u64,
}

/// Moves each line of `story`, laid out from `source`, on whole dots at
/// `dpi` ([`on_dots`]), the story's top being `top` below the content box's
/// top, and gives the bits of each paragraph's clusters
/// ([`BitmapCells::cells`]), from what `placements` kept where it can.
fn place_mixed(
    story: &mut StoryLayout,
    source: &Story,
    top: f32,
    dpi: u16,
    placements: &mut Placements,
) -> Vec<Vec<Option<[u8; 8]>>> {
    let text = source.text.as_str();
    let layouts = placements.layouts;
    let mut cells = Vec::with_capacity(story.paragraphs.len());
    for paragraph in &mut story.paragraphs {
        let at = top + paragraph.top;
        let paragraph_text = text
            .get(paragraph.start.byte as usize..)
            .unwrap_or_default();
        // A layout that only this story holds is not cached: moved where it
        // is.
        if Arc::strong_count(&paragraph.layout) == 1 {
            cells.push(cluster_cells(&paragraph.layout, paragraph_text));
            if let Some(shifts) = shifts(&paragraph.layout, at, dpi) {
                on_dots(Arc::make_mut(&mut paragraph.layout), &shifts);
            }
            continue;
        }
        // What is kept holds its source: no other layout takes its address.
        let address = Arc::as_ptr(&paragraph.layout) as usize;
        let entry = placements
            .by_layout
            .entry(address)
            .or_insert_with(|| Placed {
                source: Arc::clone(&paragraph.layout),
                cells: cluster_cells(&paragraph.layout, paragraph_text),
                placed: None,
                used: layouts,
            });
        entry.used = layouts;
        cells.push(entry.cells.clone());
        match &entry.placed {
            Some((bits, placed_dpi, layout)) if *bits == at.to_bits() && *placed_dpi == dpi => {
                paragraph.layout = Arc::clone(layout);
            }
            _ => {
                let mut layout = Arc::clone(&entry.source);
                if let Some(shifts) = shifts(&layout, at, dpi) {
                    on_dots(Arc::make_mut(&mut layout), &shifts);
                }
                entry.placed = Some((at.to_bits(), dpi, Arc::clone(&layout)));
                paragraph.layout = layout;
            }
        }
    }
    placements.layouts += 1;
    placements.by_layout.retain(|_, placed| {
        layouts - placed.used < KEPT_LAYOUTS && Arc::strong_count(&placed.source) > 1
    });
    cells
}

/// How far each line of `layout` moves so that, the paragraph's top being
/// `at` below the content box's top, its baseline is on the nearest dot at
/// `dpi` when it holds a cluster in the bitmap face (story E4-51): the
/// cells' bottom is on whole dots, as their left edges are. A line moves by
/// less than half a dot. `None` when no line moves.
fn shifts(layout: &ParagraphLayout, at: f32, dpi: u16) -> Option<Vec<f32>> {
    let bitmap: Vec<bool> = layout
        .spans
        .iter()
        .map(|span| span.face.as_ref() == FACE)
        .collect();
    let shifts: Vec<f32> = layout
        .lines
        .iter()
        .map(|line| {
            let clusters =
                &layout.clusters[line.clusters.start as usize..line.clusters.end as usize];
            if !clusters
                .iter()
                .any(|cluster| bitmap.get(cluster.span as usize) == Some(&true))
            {
                return 0.0;
            }
            let exact = at + line.baseline;
            #[allow(clippy::cast_possible_truncation)]
            let dots = (f64::from(exact) * f64::from(dpi) / 25_400.0).round() as i64;
            mixed::micrometres(dots, dpi) - exact
        })
        .collect();
    shifts.iter().any(|shift| *shift != 0.0).then_some(shifts)
}

/// Moves each line of `layout` by its `shifts`, its baseline and its
/// glyphs.
fn on_dots(layout: &mut ParagraphLayout, shifts: &[f32]) {
    for (index, shift) in shifts.iter().copied().enumerate() {
        if shift == 0.0 {
            continue;
        }
        let line = &mut layout.lines[index];
        line.baseline += shift;
        let runs = line.glyph_runs.start as usize..line.glyph_runs.end as usize;
        for run in &layout.glyph_runs[runs] {
            for glyph in &mut layout.glyphs[run.glyphs.start as usize..run.glyphs.end as usize] {
                glyph.y += shift;
            }
        }
    }
}

/// The bits of each cluster of `layout`, a paragraph whose text is `text`
/// (and what follows it): the rows of the character a cluster in the
/// bitmap face draws, `None` for a cluster in an outline face.
fn cluster_cells(layout: &ParagraphLayout, text: &str) -> Vec<Option<[u8; 8]>> {
    let bitmap: Vec<bool> = layout
        .spans
        .iter()
        .map(|span| span.face.as_ref() == FACE)
        .collect();
    layout
        .clusters
        .iter()
        .map(|cluster| {
            if !bitmap.get(cluster.span as usize).copied().unwrap_or(false) {
                return None;
            }
            text.get(cluster.text.start.byte as usize..)?
                .chars()
                .next()
                .and_then(crate::bitmap::glyph)
        })
        .collect()
}

/// What the cells of a story laid out from `source` at `scale` and `dpi`,
/// a story that mixes the bitmap face with an outline face, are drawn with
/// (story E4-51): each run in the face as story E4-11 draws it, and each
/// cluster in the face the bits of its character, `cells`.
fn mixed_cells(
    source: &Story,
    fonts: &[Font],
    cells: Vec<Vec<Option<[u8; 8]>>>,
    scale: f32,
    dpi: u16,
) -> BitmapCells {
    let defaults = &source.defaults;
    // Each run as the layout resolved it, which it did without error.
    let run =
        |font: Option<&str>, size: Option<u64>, spacing: Option<i64>, index: Option<usize>| {
            let id = font.unwrap_or(defaults.font.as_str());
            let builtin = fonts
                .iter()
                .find(|candidate| candidate.id.as_str() == id)
                .is_some_and(|font| matches!(font.source, FontSource::Builtin(_)));
            builtin.then(|| {
                let cells = Cells::new(
                    size.unwrap_or(defaults.size.0.get()),
                    spacing
                        .or(defaults.letter_spacing.map(|spacing| spacing.0))
                        .unwrap_or(0),
                    scale,
                    dpi,
                );
                let own = index.and_then(|index| source.runs.get(index));
                let italic = own.and_then(|run| run.italic).or(defaults.italic);
                let underline = own.and_then(|run| run.underline).or(defaults.underline);
                let glyph_scale = u32::try_from(cells.scale).unwrap_or(u32::MAX);
                BitmapRun {
                    scale: glyph_scale,
                    advance: cells.advance(),
                    slant: if italic.unwrap_or(false) {
                        u16::try_from(crate::bitmap::SLANT_PERMILLE).unwrap_or(0)
                    } else {
                        0
                    },
                    underline: underline.unwrap_or(false).then_some(glyph_scale),
                }
            })
        };
    let runs = if source.runs.is_empty() {
        vec![run(None, None, None, None)]
    } else {
        source
            .runs
            .iter()
            .enumerate()
            .map(|(index, own)| {
                run(
                    own.font.as_ref().map(|id| id.as_str()),
                    own.size.map(|size| size.0.get()),
                    own.letter_spacing.map(|spacing| spacing.0),
                    Some(index),
                )
            })
            .collect()
    };
    BitmapCells {
        dot: bitmap::dot(dpi),
        dpi,
        runs,
        cells,
    }
}

/// The scale `permille` stands for, as layouts and the cache take it.
fn scale_of(permille: u16) -> f32 {
    f32::from(permille) / 1000.0
}

/// One paragraph of a [`Probe`].
enum Part {
    /// Laid out and read back, from the cache.
    Laid(Arc<ParagraphLayout>),
    /// Laid out and measured by this probe, and kept under its key.
    Built(Box<Built>, Key),
    /// Measured before, by the search of an earlier layout of the frame,
    /// whose fit the cache of fits keeps under its key.
    Measured(Key),
}

/// The story laid out at one scale of a shrink-to-fit search, paragraph by
/// paragraph until one does not fit, or to its end. Lengths are from the
/// story's top.
struct Probe {
    permille: u16,
    parts: Vec<Part>,
    /// The height of its paragraphs.
    height: f32,
    /// The top of the story's first line's text.
    text_top: f32,
    /// The lowest bottom of a line's text so far.
    text_bottom: f32,
    /// The lowest baseline so far of a line after the story's first.
    baseline: f32,
    /// Whether the story so far fits the content box (decision 16): every
    /// line as narrow as it, no line after the first with its baseline
    /// below it, and the text as short as it.
    fits: bool,
}

/// What a shrink-to-fit search lays out at each scale it tries: the story's
/// paragraphs, their runs, and the content box.
struct Search<'s> {
    paragraphs: Vec<Paragraph<'s>>,
    runs: Vec<ResolvedRun>,
    has_runs: bool,
    width: f32,
    height: f32,
    /// The dpi of a story with text in the bitmap face.
    dpi: Option<u16>,
}

impl Search<'_> {
    fn frame(&self, permille: u16) -> Frame {
        Frame {
            width: self.width,
            wrap: false,
            scale: scale_of(permille),
            dpi: self.dpi,
        }
    }
}

impl TextEngine {
    /// Story E4-10 task 3: the largest scale in permille, at most 1000, at
    /// which `request`'s story, unwrapped, fits a content box of the
    /// request's width and of `height` (see the module documentation),
    /// found by bisection; the story laid out at that scale, or at 1
    /// permille when nothing fits, and how many layouts the search made.
    fn shrink(
        &mut self,
        request: &LayoutRequest<'_>,
        height: f32,
        dpi: Option<u16>,
    ) -> Result<(StoryLayout, u16, u32), LayoutError> {
        let request = LayoutRequest {
            wrap: false,
            ..*request
        };
        let runs = self.prepare(&request, dpi.is_some())?;
        let search = Search {
            paragraphs: story::paragraphs(request.story, &runs),
            has_runs: !request.story.runs.is_empty(),
            runs,
            width: request.width,
            height,
            dpi,
        };
        let before = self.counters.layouts;
        let full = self.probe(&search, 1000);
        let mut layouts = 1;
        let probe = if full.fits {
            full
        } else {
            // `lo` fits, or is 0 when no scale tried has; `hi` does not fit.
            let (mut lo, mut hi) = (0u16, 1000u16);
            let mut best = None;
            let mut failed = full;
            while hi - lo > 1 {
                let mid = lo + (hi - lo) / 2;
                let probe = self.probe(&search, mid);
                layouts += 1;
                if probe.fits {
                    lo = mid;
                    best = Some(probe);
                } else {
                    hi = mid;
                    failed = probe;
                }
            }
            match best {
                Some(best) => best,
                None => {
                    // Nothing fits: the layout at 1 permille, which stopped
                    // at its first paragraph that does not fit, to its end.
                    debug_assert_eq!(failed.permille, 1);
                    self.extend(&search, &mut failed, false);
                    failed
                }
            }
        };
        debug_assert!(layouts <= MAX_SHRINK_LAYOUTS);
        let permille = probe.permille;
        let mut story = self.finish(&search, probe);
        story.layouts = (self.counters.layouts - before) as u32;
        Ok((story, permille, layouts))
    }

    /// The story of `search` laid out at `permille`, until a paragraph does
    /// not fit.
    fn probe(&mut self, search: &Search<'_>, permille: u16) -> Probe {
        let mut probe = Probe {
            permille,
            parts: Vec::with_capacity(search.paragraphs.len()),
            height: 0.0,
            text_top: 0.0,
            text_bottom: 0.0,
            baseline: 0.0,
            fits: true,
        };
        self.extend(search, &mut probe, true);
        probe
    }

    /// Lays out the paragraphs of `search` that `probe` has not, at its
    /// scale, and measures them: until one does not fit when `stop`, else
    /// to the story's end. A paragraph whose layout the paragraph cache
    /// holds, or whose fit the cache of fits holds, is not laid out again;
    /// one laid out here leaves its fit in the cache of fits.
    fn extend(&mut self, search: &Search<'_>, probe: &mut Probe, stop: bool) {
        let frame = search.frame(probe.permille);
        for paragraph in &search.paragraphs[probe.parts.len()..] {
            let key = key(paragraph, &search.runs, frame);
            let cached = match self.cache.get(&key) {
                Some(laid) => Some(Cached::Layout(laid)),
                None => self.fits.lookup(&key),
            };
            let (part, fit) = match cached {
                Some(Cached::Layout(laid)) => {
                    self.counters.hits += 1;
                    let fit = Fit::of(&laid);
                    (Part::Laid(laid), fit)
                }
                Some(Cached::Fit(fit)) => {
                    self.counters.hits += 1;
                    (Part::Measured(key), fit)
                }
                None => {
                    let built = paragraph::build(
                        &mut self.layouts,
                        &mut self.fonts,
                        &self.faces,
                        paragraph,
                        &search.runs,
                        frame,
                    );
                    self.counters.layouts += 1;
                    let fit = paragraph::measure(&built, paragraph);
                    self.fits.insert_fit(key.clone(), fit);
                    (Part::Built(Box::new(built), key), fit)
                }
            };
            // The comparisons and sums of the kept-line rule in
            // `layout_frame`, so that a scale that fits drops no line. Each
            // value only grows with the paragraphs, so stopping at the first
            // that does not fit is exact.
            let top = probe.height;
            let first = probe.parts.is_empty();
            if first {
                probe.text_top = fit.lead;
            }
            probe.text_bottom = probe.text_bottom.max(top + fit.text_bottom);
            // The story's first line is always kept; a later paragraph's
            // first line is a line after the first.
            let lowest = if first {
                fit.later_baseline
            } else {
                fit.baseline
            };
            probe.baseline = probe.baseline.max(top + lowest);
            probe.height += fit.height;
            if fit.widest > search.width
                || probe.text_bottom - probe.text_top > search.height
                || probe.baseline > search.height
            {
                probe.fits = false;
            }
            probe.parts.push(part);
            if stop && !probe.fits {
                return;
            }
        }
    }

    /// The story of `probe`, every paragraph of which it laid out, read
    /// back; the paragraphs it read back join the cache.
    fn finish(&mut self, search: &Search<'_>, probe: Probe) -> StoryLayout {
        debug_assert_eq!(probe.parts.len(), search.paragraphs.len());
        let frame = search.frame(probe.permille);
        let mut story = StoryLayout {
            paragraphs: Vec::with_capacity(search.paragraphs.len()),
            height: 0.0,
            layouts: 0,
        };
        for (paragraph, part) in search.paragraphs.iter().zip(probe.parts) {
            let laid = match part {
                Part::Laid(laid) => laid,
                Part::Built(built, key) => {
                    let laid = Arc::new(paragraph::read(*built, paragraph, &self.faces, frame));
                    self.cache.insert(key, Arc::clone(&laid));
                    laid
                }
                Part::Measured(key) => {
                    let laid = Arc::new(paragraph::lay_out(
                        &mut self.layouts,
                        &mut self.fonts,
                        &self.faces,
                        paragraph,
                        &search.runs,
                        frame,
                    ));
                    self.counters.layouts += 1;
                    self.cache.insert(key, Arc::clone(&laid));
                    laid
                }
            };
            place(&mut story, paragraph, search.has_runs, laid);
        }
        debug_assert_eq!(story.height.to_bits(), probe.height.to_bits());
        story
    }
}
