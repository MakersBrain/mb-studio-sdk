// SPDX-License-Identifier: AGPL-3.0-or-later
//! What a layout returns: a story's paragraphs, each with its lines, its
//! clusters and its glyphs, in micrometres.

use std::ops::{Add, Range};
use std::sync::Arc;

/// A position in a text, counted both in UTF-8 bytes (Rust's `str`
/// indices, which the scene's glyph runs use) and in UTF-16 code units (the
/// units of the editor's selection and of `TextMetrics`, E4-14). Within a
/// [`ParagraphLayout`] it counts from the paragraph's start; add
/// [`PlacedParagraph::start`] for the story's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TextOffset {
    /// UTF-8 bytes.
    pub byte: u32,
    /// UTF-16 code units.
    pub utf16: u32,
}

impl Add for TextOffset {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            byte: self.byte + other.byte,
            utf16: self.utf16 + other.utf16,
        }
    }
}

/// A range of a text, between two [`TextOffset`]s.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct TextRange {
    /// The first position in the range.
    pub start: TextOffset,
    /// The position after the range.
    pub end: TextOffset,
}

impl TextRange {
    /// The byte range, to index the text with.
    #[must_use]
    pub fn bytes(&self) -> Range<usize> {
        self.start.byte as usize..self.end.byte as usize
    }

    /// The range moved by `offset`, such as from a paragraph's start to the
    /// story's.
    #[must_use]
    pub fn offset_by(&self, offset: TextOffset) -> Self {
        Self {
            start: self.start + offset,
            end: self.end + offset,
        }
    }
}

/// A paragraph's alignment, from its own settings or the story's defaults
/// (`left` when neither sets one).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Align {
    /// Lines start at the box's left edge.
    #[default]
    Left,
    /// Lines are centred in the box.
    Center,
    /// Lines end at the box's right edge.
    Right,
    /// Every line but a paragraph's last is spread to the box's width by
    /// stretching its word separators; the last starts at the left edge.
    Justify,
}

/// The story's layout: each paragraph, placed one under the other.
#[derive(Debug, Clone, PartialEq)]
pub struct StoryLayout {
    /// The paragraphs, in the story's order: the text between line feeds,
    /// in every face (decision 21 of the E4 stories, story E4-51).
    pub paragraphs: Vec<PlacedParagraph>,
    /// The height of all the lines, in micrometres: the sum of the
    /// paragraphs' heights.
    pub height: f32,
    /// How many paragraphs this layout laid out; the others came from the
    /// cache.
    pub layouts: u32,
}

impl StoryLayout {
    /// Every line, in order, with its paragraph.
    pub fn lines(&self) -> impl Iterator<Item = (&PlacedParagraph, &Line)> + '_ {
        self.paragraphs.iter().flat_map(|paragraph| {
            paragraph
                .layout
                .lines
                .iter()
                .map(move |line| (paragraph, line))
        })
    }
}

/// One paragraph of a [`StoryLayout`]: where it starts in the story's text
/// and on the page, and its layout, which the cache shares between the
/// layouts that hold the same paragraph.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedParagraph {
    /// Where the paragraph's text starts in the story's text.
    pub start: TextOffset,
    /// The y of the paragraph's top, in micrometres from the top of the
    /// story's first line.
    pub top: f32,
    /// The index in the story's `runs` of the paragraph's first span (see
    /// [`PlacedParagraph::run`]), or `None` when the story has no runs and
    /// its defaults style the whole text.
    pub first_run: Option<usize>,
    /// The paragraph's layout. Its offsets count from the paragraph's start
    /// and its y from the paragraph's top.
    pub layout: Arc<ParagraphLayout>,
}

impl PlacedParagraph {
    /// The index in the story's `runs` of the run that `span` stands for,
    /// whose colour, underline and italic the scene draws; `None` when the
    /// story has no runs.
    #[must_use]
    pub fn run(&self, span: u32) -> Option<usize> {
        self.first_run.map(|first| first + span as usize)
    }
}

/// One paragraph laid out: its spans, lines, clusters, glyphs and glyph
/// runs. Lengths are micrometres; x counts from the left of the box the
/// paragraph is laid out in, and y from the paragraph's top.
#[derive(Debug, Clone, PartialEq)]
pub struct ParagraphLayout {
    /// The story's runs that style the paragraph, in order, each as it is
    /// laid out (see [`Span`]). An empty paragraph has one span, the run of
    /// the line feed that ends it, or that ends the paragraph before it.
    pub spans: Vec<Span>,
    /// The lines, top first. An empty paragraph has one line, so that a
    /// caret has a place on it.
    pub lines: Vec<Line>,
    /// The clusters of every line, line by line, each line's in visual
    /// order (left to right).
    pub clusters: Vec<Cluster>,
    /// The glyphs of every line, line by line, each line's in visual order.
    pub glyphs: Vec<Glyph>,
    /// The glyph runs of every line, line by line: consecutive glyphs of one
    /// span.
    pub glyph_runs: Vec<GlyphRun>,
    /// The paragraph's alignment.
    pub align: Align,
    /// The height of its lines.
    pub height: f32,
}

impl ParagraphLayout {
    /// The pieces of `line`: its clusters in visual order, grouped while
    /// they have one span, either all are or none is
    /// [`MISSING`](ClusterFlags::MISSING), and either all are or none is
    /// [`CONTROL`](ClusterFlags::CONTROL) (spike S2's piece mode, which the
    /// canvas draws one SVG `<text>` per piece in, and E4-14's pieces). A
    /// ligature's continuation stays in the piece of the cluster that starts
    /// the ligature, which holds its glyph, even where it is of the next
    /// run, so that no piece starts inside a glyph.
    pub fn pieces<'a>(&'a self, line: &'a Line) -> impl Iterator<Item = Piece> + 'a {
        let clusters = &self.clusters[line.clusters.start as usize..line.clusters.end as usize];
        let mut index = 0;
        std::iter::from_fn(move || {
            let first = clusters.get(index)?;
            let missing = first.flags.contains(ClusterFlags::MISSING);
            let control = first.flags.contains(ClusterFlags::CONTROL);
            let start = index;
            index += 1;
            while let Some(next) = clusters.get(index) {
                let apart = next.span != first.span
                    || next.flags.contains(ClusterFlags::MISSING) != missing
                    || next.flags.contains(ClusterFlags::CONTROL) != control;
                if apart && !next.flags.contains(ClusterFlags::LIGATURE_CONTINUATION) {
                    break;
                }
                index += 1;
            }
            let group = &clusters[start..index];
            let text = TextRange {
                start: group.iter().map(|c| c.text.start).min()?,
                end: group.iter().map(|c| c.text.end).max()?,
            };
            let last = group.last()?;
            Some(Piece {
                span: first.span,
                clusters: line.clusters.start + start as u32..line.clusters.start + index as u32,
                text,
                x: first.x,
                width: last.x + last.advance - first.x,
                missing,
                control,
            })
        })
    }
}

/// One run of the story as a paragraph lays it out: the face, the size and
/// the letter spacing that the layout reads. Colour, underline and italic
/// do not change the layout and are read from the run itself
/// ([`PlacedParagraph::run`]); so the cache serves a paragraph that differs
/// only in those.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    /// The span's part of the paragraph's text.
    pub text: TextRange,
    /// The SHA-256 of the face's resource, or `bitmap-8x8` for the built-in
    /// bitmap face, whose size is the em its cells are drawn at, its ascent
    /// that and its descent 0 (story E4-11).
    pub face: Arc<str>,
    /// The size, the em, in micrometres: the run's size times the layout's
    /// scale.
    pub size: f32,
    /// The extra advance after each character, in micrometres, which the
    /// scale does not change.
    pub letter_spacing: f32,
    /// Distance from the baseline up to the top of the face's ascent, at
    /// [`size`](Span::size).
    pub ascent: f32,
    /// Distance from the baseline down to the bottom of the face's descent,
    /// at [`size`](Span::size).
    pub descent: f32,
}

/// One line of a paragraph.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// The line's text: its trailing spaces included, the paragraph's line
    /// feed not.
    pub text: TextRange,
    /// Its clusters, in [`ParagraphLayout::clusters`].
    pub clusters: Range<u32>,
    /// Its glyph runs, in [`ParagraphLayout::glyph_runs`].
    pub glyph_runs: Range<u32>,
    /// The y of the top of the line box.
    pub top: f32,
    /// The line box's height, the distance from this line's baseline to the
    /// next one's.
    pub height: f32,
    /// The y of the baseline.
    pub baseline: f32,
    /// The x of the left edge of the line's first cluster, after alignment.
    pub x: f32,
    /// How wide the line is in its box, justification included and its
    /// hanging spaces left out: the box's width on a justified line.
    pub width: f32,
    /// The width the line breaker measured: [`width`](Line::width) without
    /// justification, which shrink-to-fit and no-wrap compare to the box
    /// (spike S2's width).
    pub natural_width: f32,
    /// The extra advance that justification gives each word separator of
    /// the line (its spaces and no-break spaces, the hanging ones left out):
    /// 0 unless the paragraph is justified and the line is not its last.
    pub word_spacing: f32,
    /// Why the line ends.
    pub end: LineEnd,
}

/// Why a line ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LineEnd {
    /// The paragraph ends: the paragraph's last line.
    Paragraph,
    /// A line separator inside the paragraph, such as U+2028.
    Break,
    /// The line wraps at a break opportunity, or anywhere in a word that
    /// does not fit (`overflow-wrap: anywhere`).
    Wrap,
    /// The line wraps at a soft hyphen (U+00AD), which then draws the
    /// character it gives as the line's last glyph.
    SoftHyphen(Hyphen),
}

/// The character a line that wraps at a soft hyphen ends with: the face's
/// U+2010 HYPHEN, else its U+002D HYPHEN-MINUS, else none
/// (linebender/parley#999, which the MakersBrain fork carries).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Hyphen {
    /// U+2010 HYPHEN.
    Hyphen,
    /// U+002D HYPHEN-MINUS, in a face without U+2010.
    HyphenMinus,
    /// Nothing, in a face with neither.
    None,
}

impl Hyphen {
    /// The character drawn, if any.
    #[must_use]
    pub const fn char(self) -> Option<char> {
        match self {
            Self::Hyphen => Some('\u{2010}'),
            Self::HyphenMinus => Some('-'),
            Self::None => None,
        }
    }
}

/// One cluster: a grapheme of the text (as parley's `Cluster`), where the
/// caret can stand on either side.
#[derive(Debug, Clone, PartialEq)]
pub struct Cluster {
    /// Its text. A soft hyphen that a line wraps at keeps its own range, and
    /// the hyphen it draws belongs to it.
    pub text: TextRange,
    /// Its left edge.
    pub x: f32,
    /// Its advance, letter spacing and justification included. The clusters
    /// of a ligature share its advance evenly.
    pub advance: f32,
    /// Its span, in [`ParagraphLayout::spans`].
    pub span: u32,
    /// Its glyphs, in [`ParagraphLayout::glyphs`]: none for a ligature's
    /// continuation, whose first cluster holds all the ligature's glyphs,
    /// and for a soft hyphen that does not end a line.
    pub glyphs: Range<u32>,
    /// What else the editor needs to know about it.
    pub flags: ClusterFlags,
}

/// Flags of a [`Cluster`], as E4-40's record lists them for the editor's
/// table, and whether the face lacks the cluster's character.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct ClusterFlags(u8);

impl ClusterFlags {
    /// The cluster's text runs right to left. The bidi level is not kept:
    /// 1.0 lays out right-to-left text without testing it (decision 11).
    pub const RTL: Self = Self(1);
    /// A space or a no-break space.
    pub const SPACE: Self = Self(1 << 1);
    /// A word starts at this cluster (parley's word boundary).
    pub const WORD_START: Self = Self(1 << 2);
    /// The line wraps after this cluster.
    pub const SOFT_WRAP: Self = Self(1 << 3);
    /// The cluster continues a ligature that a cluster before it starts.
    pub const LIGATURE_CONTINUATION: Self = Self(1 << 4);
    /// The cluster's face has no glyph for it and draws its `.notdef`: there
    /// is no fallback across fonts in 1.0 (decision 10). Never a
    /// [`CONTROL`](Self::CONTROL) cluster.
    pub const MISSING: Self = Self(1 << 5);
    /// The cluster's text is control characters only (`char::is_control`),
    /// such as a tab, a vertical tab or U+0085: the scene draws nothing for
    /// it (story E4-12), and the canvas draws nothing either (E4-14), though
    /// the face's `.notdef` keeps its advance.
    pub const CONTROL: Self = Self(1 << 6);

    /// The flags of `self` and `other`.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// The flags of `self` that `other` does not have.
    #[must_use]
    pub(crate) const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// Whether `self` has every flag of `other`.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// The flags as bits: [`RTL`](Self::RTL) is 1,
    /// [`SPACE`](Self::SPACE) 2, [`WORD_START`](Self::WORD_START) 4,
    /// [`SOFT_WRAP`](Self::SOFT_WRAP) 8,
    /// [`LIGATURE_CONTINUATION`](Self::LIGATURE_CONTINUATION) 16,
    /// [`MISSING`](Self::MISSING) 32 and [`CONTROL`](Self::CONTROL) 64.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }
}

/// One glyph, placed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glyph {
    /// The glyph's id in its span's face.
    pub id: u32,
    /// The x of its origin.
    pub x: f32,
    /// The y of its origin: the line's baseline, moved by the glyph's own
    /// vertical offset.
    pub y: f32,
    /// Its cluster, in [`ParagraphLayout::clusters`].
    pub cluster: u32,
}

/// Consecutive glyphs of one line in one span: one face, one size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlyphRun {
    /// The span, in [`ParagraphLayout::spans`].
    pub span: u32,
    /// The glyphs, in [`ParagraphLayout::glyphs`].
    pub glyphs: Range<u32>,
}

/// A piece of a line ([`ParagraphLayout::pieces`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    /// The span of its first cluster: of every cluster but a ligature's
    /// continuation, which may be of the next span.
    pub span: u32,
    /// Its clusters, in [`ParagraphLayout::clusters`].
    pub clusters: Range<u32>,
    /// The text its clusters cover.
    pub text: TextRange,
    /// The left edge of its first cluster.
    pub x: f32,
    /// From its first cluster's left edge to its last one's right edge.
    pub width: f32,
    /// Whether its clusters are [`MISSING`](ClusterFlags::MISSING).
    pub missing: bool,
    /// Whether its clusters are [`CONTROL`](ClusterFlags::CONTROL).
    pub control: bool,
}
