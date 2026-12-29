// SPDX-License-Identifier: AGPL-3.0-or-later
//! Text in the built-in bitmap face beside an outline face (story E4-51,
//! decision 19 of the E4 stories): parley lays the paragraph out, each piece
//! of its text in the bitmap face an inline box of whole cells at the
//! layout's dpi.
//!
//! - **Cells.** A run in the bitmap face draws each character in a cell of
//!   whole dots, by story E4-11's rules (`bitmap.rs`): its size, scaled with
//!   the others, rounded to dots with a minimum of 8; its glyphs' scale
//!   `size / 8`, at least 1; a cell `8 x scale` dots wide plus the letter
//!   spacing in dots, at least 1, which does not scale. A character outside
//!   ASCII takes its cell and draws nothing.
//! - **Boxes.** The paragraph's text in the bitmap face is cut where the
//!   text has a soft wrap opportunity, by parley's own line break analysis of
//!   the paragraph's text (UAX #14, as parley breaks outline text), and each
//!   piece becomes one inline box as wide as its cells, which parley lays out
//!   in place of a U+FFFC OBJECT REPLACEMENT CHARACTER. A piece may hold the
//!   characters of several runs in the face. parley gives every box an
//!   opportunity on both sides; between a box and the outline text beside it
//!   where the paragraph's text has none, a U+2060 WORD JOINER stands in the
//!   text parley lays out, and an override of parley's breaks takes away the
//!   opportunities on either side of every word joiner, which UAX #14 gives
//!   none of anyway. So a line breaks inside text in the bitmap face only
//!   where its text has a break opportunity, as in an outline run. A box is
//!   never broken: a piece wider than the line overflows it, where an
//!   outline word would break anywhere, and the spaces a piece ends with
//!   count in its line's width, where an outline line's hang past it.
//! - **Read back** (`paragraph.rs`), each box becomes one cluster per
//!   character, each in its run's span, of the face `bitmap-8x8`, its size
//!   the cells' height, its ascent that height and its descent 0, as E4-11's
//!   layout reports it. The first cluster of a box after outline text, or at
//!   a line's start, has its left edge rounded to the nearest dot of the
//!   content box, and each cell then follows the one before by its advance
//!   in whole dots, so that the boxes of a line that touch keep their cells
//!   touching. Outline glyphs keep parley's positions; the outline cluster
//!   before a box ends where the box's first cell starts, and the one after
//!   it starts where its last cell ends, so that a line's clusters still
//!   tile it. The word joiners draw nothing and are left out of the
//!   clusters, and every offset is the paragraph's text's.

use std::ops::Range;

use parley::{LineBreakContext, LineBreakOverrideFn};
use parley_engine::{Analysis, AnalysisDataSources, AnalysisOptions, Analyzer};

use super::story::ResolvedRun;
use crate::bitmap;

/// The character parley lays an inline box out in place of.
const OBJECT: char = '\u{FFFC}';

/// The character that keeps a box and the outline text beside it on one
/// line.
const JOINER: char = '\u{2060}';

/// The schema's largest length, in micrometres, within which sizes and
/// letter spacing are read, as story E4-11 reads them.
const MAX_LENGTH: i64 = 100_000_000;

/// How a run in the bitmap face draws its characters, in dots at a
/// layout's dpi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Cells {
    /// The dots each of a glyph's bits covers, across and down.
    pub(crate) scale: i64,
    /// The letter spacing after each cell.
    pub(crate) spacing: i64,
}

impl Cells {
    /// The cells of `run`, in the bitmap face, at `scale` (a shrink-to-fit
    /// frame's, else 1) and `dpi`: its size scaled as an outline run's is,
    /// then rounded to dots with a minimum of 8, as E4-11 rounds it; its
    /// letter spacing, which does not scale, rounded to dots.
    pub(crate) fn of(run: &ResolvedRun, scale: f32, dpi: u16) -> Self {
        let size = i64::try_from(run.size)
            .unwrap_or(MAX_LENGTH)
            .min(MAX_LENGTH);
        let dots = if scale == 1.0 {
            bitmap::text_size(size, dpi)
        } else {
            // As the layout scales an outline run's size, in `f32`, then to
            // dots, halves away from zero.
            #[allow(clippy::cast_precision_loss)]
            let micrometres = f64::from(size as f32 * scale);
            #[allow(clippy::cast_possible_truncation)]
            let dots = (micrometres * f64::from(dpi) / 25_400.0).round() as i64;
            dots.max(8)
        };
        Self {
            scale: bitmap::scale(dots),
            spacing: bitmap::dots(run.letter_spacing.clamp(-MAX_LENGTH, MAX_LENGTH), dpi),
        }
    }

    /// The advance of each cell.
    pub(crate) fn advance(self) -> i64 {
        bitmap::cell(self.scale, self.spacing)
    }

    /// The height of each glyph, `8 x scale`.
    pub(crate) fn height(self) -> i64 {
        bitmap::GLYPH.saturating_mul(self.scale)
    }
}

/// `dots` at `dpi`, in micrometres, as story E4-11's layout converts them.
#[allow(clippy::cast_precision_loss)]
pub(crate) fn micrometres(dots: i64, dpi: u16) -> f32 {
    dots as f32 * 25_400.0 / f32::from(dpi)
}

/// What a piece of the text parley lays out stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// The paragraph's own text, in an outline face.
    Text,
    /// A word joiner, which is not in the paragraph's text.
    Joiner,
    /// The box of this index, in place of its characters.
    Box(usize),
}

/// One piece of the text parley lays out.
#[derive(Debug, Clone)]
struct Segment {
    /// Its byte range in the text parley lays out.
    laid: Range<usize>,
    /// Its byte range in the paragraph's text: empty for a word joiner.
    paragraph: Range<usize>,
    kind: Kind,
    /// The span it is styled as: a word joiner, as the outline text it
    /// keeps the box beside.
    span: usize,
}

/// One character of a [`BitmapBox`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BoxCharacter {
    /// Its byte range in the paragraph's text.
    pub(crate) range: Range<usize>,
    pub(crate) character: char,
    /// Its span, in the paragraph's spans.
    pub(crate) span: u32,
    /// The advance of its cell, in dots.
    pub(crate) advance: i64,
}

/// One inline box: a piece of the paragraph's text in the bitmap face
/// between two of its break opportunities.
#[derive(Debug, Clone)]
pub(crate) struct BitmapBox {
    /// The offset of its U+FFFC in the text parley lays out.
    pub(crate) laid: usize,
    /// Its characters, in order.
    pub(crate) characters: Vec<BoxCharacter>,
    /// Its width in dots: its cells' advances.
    pub(crate) width: i64,
}

impl BitmapBox {
    /// The span of its first character, the span its U+FFFC is styled as.
    pub(crate) fn span(&self) -> usize {
        self.characters
            .first()
            .map_or(0, |character| character.span as usize)
    }
}

/// What a cluster parley read back from the text it laid out stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Cluster {
    /// Text of the paragraph, at this byte range of it.
    Text(Range<usize>),
    /// Word joiners only, which draw nothing.
    Joiner,
    /// The box of this index.
    Box(usize),
}

/// A paragraph with text in the bitmap face as parley lays it out: its text
/// with each box's U+FFFC and the word joiners, and the boxes.
#[derive(Debug, Clone)]
pub(crate) struct Boxes {
    /// The text parley lays out.
    pub(crate) text: String,
    segments: Vec<Segment>,
    pub(crate) boxes: Vec<BitmapBox>,
    /// Whether a word joiner stands in the text, so that the override of
    /// parley's breaks is needed.
    pub(crate) joined: bool,
    /// The paragraph's text's length in bytes.
    len: usize,
}

impl Boxes {
    /// The boxes of `text`, a paragraph's text, whose spans have the byte
    /// ranges and, in the bitmap face, the cells of `spans`; `None` when no
    /// span in the bitmap face holds a character.
    pub(crate) fn new(text: &str, spans: &[(Range<usize>, Option<Cells>)]) -> Option<Self> {
        let has_box = spans
            .iter()
            .any(|(range, cells)| cells.is_some() && !range.is_empty());
        if !has_box {
            return None;
        }
        let opportunities = opportunities(text);
        let opportunity = |at: usize| opportunities.binary_search(&at).is_ok();
        let mut boxes = Self {
            text: String::with_capacity(text.len() + 8),
            segments: Vec::new(),
            boxes: Vec::new(),
            joined: false,
            len: text.len(),
        };
        let mut index = 0;
        while index < spans.len() {
            let (range, cells) = &spans[index];
            if cells.is_none() {
                boxes.push(Kind::Text, range.clone(), &text[range.clone()], index);
                index += 1;
                continue;
            }
            // The spans in the bitmap face that follow one another.
            let end = spans[index..]
                .iter()
                .position(|(_, cells)| cells.is_none())
                .map_or(spans.len(), |count| index + count);
            let stretch = range.start..spans[end - 1].0.end;
            if !stretch.is_empty() {
                // After outline text, where the text has no opportunity.
                if stretch.start > 0 && !opportunity(stretch.start) {
                    boxes.push(
                        Kind::Joiner,
                        stretch.start..stretch.start,
                        JOINER.encode_utf8(&mut [0; 4]),
                        index - 1,
                    );
                }
                boxes.cut(text, &spans[index..end], index, &opportunity);
                if stretch.end < text.len() && !opportunity(stretch.end) {
                    boxes.push(
                        Kind::Joiner,
                        stretch.end..stretch.end,
                        JOINER.encode_utf8(&mut [0; 4]),
                        end,
                    );
                }
            }
            index = end;
        }
        Some(boxes)
    }

    /// Cuts the characters of `spans`, the spans in the bitmap face from
    /// `first` on, at their text's break opportunities, each piece a box.
    fn cut(
        &mut self,
        text: &str,
        spans: &[(Range<usize>, Option<Cells>)],
        first: usize,
        opportunity: &impl Fn(usize) -> bool,
    ) {
        let mut characters: Vec<BoxCharacter> = Vec::new();
        let mut start = spans.first().map_or(0, |(range, _)| range.start);
        for (offset, (range, cells)) in spans.iter().enumerate() {
            let advance = cells.map_or(0, Cells::advance);
            for (at, character) in text[range.clone()].char_indices() {
                let at = range.start + at;
                if at > start && opportunity(at) {
                    self.close(std::mem::take(&mut characters), start..at);
                    start = at;
                }
                characters.push(BoxCharacter {
                    range: at..at + character.len_utf8(),
                    character,
                    span: (first + offset) as u32,
                    advance,
                });
            }
        }
        if let Some(last) = characters.last() {
            let end = last.range.end;
            self.close(characters, start..end);
        }
    }

    /// Adds the box of `characters`, at `range` of the paragraph's text.
    fn close(&mut self, characters: Vec<BoxCharacter>, range: Range<usize>) {
        let span = characters
            .first()
            .map_or(0, |character| character.span as usize);
        let width = characters
            .iter()
            .map(|character| character.advance)
            .fold(0, i64::saturating_add);
        let index = self.boxes.len();
        let laid = self.text.len();
        self.push(
            Kind::Box(index),
            range,
            OBJECT.encode_utf8(&mut [0; 4]),
            span,
        );
        self.boxes.push(BitmapBox {
            laid,
            characters,
            width,
        });
    }

    fn push(&mut self, kind: Kind, paragraph: Range<usize>, laid: &str, span: usize) {
        self.joined |= kind == Kind::Joiner;
        let start = self.text.len();
        self.text.push_str(laid);
        self.segments.push(Segment {
            laid: start..self.text.len(),
            paragraph,
            kind,
            span,
        });
    }

    /// The byte range, in the text parley lays out, of the span `span`,
    /// whose range in the paragraph's text is `range`: its segments', the
    /// word joiners it keeps beside a box included.
    pub(crate) fn span_range(&self, span: usize, range: &Range<usize>) -> Range<usize> {
        let mut out: Option<Range<usize>> = None;
        for segment in self.segments.iter().filter(|segment| segment.span == span) {
            out = Some(match out {
                Some(out) => out.start.min(segment.laid.start)..out.end.max(segment.laid.end),
                None => segment.laid.clone(),
            });
        }
        out.unwrap_or_else(|| {
            let at = self.laid_offset(range.start);
            at..at
        })
    }

    /// The offset in the text parley lays out of `at`, an offset of the
    /// paragraph's text.
    fn laid_offset(&self, at: usize) -> usize {
        self.segments
            .iter()
            .find(|segment| segment.paragraph.end > at || segment.paragraph.start >= at)
            .map_or(self.text.len(), |segment| match segment.kind {
                Kind::Text => segment.laid.start + at.saturating_sub(segment.paragraph.start),
                Kind::Joiner | Kind::Box(_) => segment.laid.start,
            })
    }

    /// The offset in the paragraph's text of `laid`, an offset of the text
    /// parley lays out at a character boundary: a box's start is its first
    /// character's, a word joiner is where it stands.
    pub(crate) fn paragraph_offset(&self, laid: usize) -> usize {
        let index = self
            .segments
            .partition_point(|segment| segment.laid.end <= laid);
        match self.segments.get(index) {
            None => self.len,
            Some(segment) => match segment.kind {
                Kind::Text => segment.paragraph.start + (laid - segment.laid.start),
                Kind::Joiner => segment.paragraph.start,
                Kind::Box(_) if laid == segment.laid.start => segment.paragraph.start,
                Kind::Box(_) => segment.paragraph.end,
            },
        }
    }

    /// The byte range in the paragraph's text of `laid`, a byte range of the
    /// text parley lays out.
    pub(crate) fn paragraph_range(&self, laid: Range<usize>) -> Range<usize> {
        self.paragraph_offset(laid.start)..self.paragraph_offset(laid.end)
    }

    /// What the cluster of the text parley lays out at `laid` stands for.
    pub(crate) fn cluster(&self, laid: Range<usize>) -> Cluster {
        let first = self
            .segments
            .partition_point(|segment| segment.laid.end <= laid.start);
        if let Some(Segment {
            kind: Kind::Box(index),
            ..
        }) = self.segments.get(first)
        {
            return Cluster::Box(*index);
        }
        let joiners = self.segments[first.min(self.segments.len())..]
            .iter()
            .take_while(|segment| segment.laid.start < laid.end)
            .all(|segment| segment.kind == Kind::Joiner);
        if joiners && !laid.is_empty() {
            Cluster::Joiner
        } else {
            Cluster::Text(self.paragraph_range(laid))
        }
    }
}

/// The byte offsets of `text` before which it has a soft wrap opportunity,
/// in order, by parley's own analysis, as parley breaks a text with the
/// default line break settings.
fn opportunities(text: &str) -> Vec<usize> {
    let mut analysis = Analysis::new();
    Analyzer::new().analyze(
        text,
        &AnalysisOptions::default(),
        &mut analysis,
        &AnalysisDataSources::new(None),
    );
    text.char_indices()
        .zip(analysis.char_info())
        .filter(|(_, info)| info.is_soft_wrap_opportunity())
        .map(|((at, _), _)| at)
        .collect()
}

/// parley's override of its breaks: no opportunity on either side of a
/// word joiner, which keeps a box beside its outline text where that text
/// has none (UAX #14 gives a word joiner none either, LB11).
fn joined(context: LineBreakContext) -> Option<bool> {
    (context.before == JOINER || context.after == JOINER).then_some(false)
}

/// [`joined`], as parley's builder takes it.
pub(crate) static JOINED: &LineBreakOverrideFn = &(joined as fn(LineBreakContext) -> Option<bool>);

#[cfg(test)]
mod tests {
    use super::*;

    fn cells() -> Option<Cells> {
        Some(Cells {
            scale: 1,
            spacing: 0,
        })
    }

    /// A box per piece between break opportunities, the pieces of two runs
    /// in the face joined where their text has no opportunity, and a word
    /// joiner where the outline text beside a box has none.
    #[test]
    fn boxes_are_cut_at_break_opportunities() {
        let text = "AA plain words, AA";
        // `AA` outline, ` plain wo` bitmap, `rds, ` bitmap, `AA` outline.
        let spans = [
            (0..2, None),
            (2..11, cells()),
            (11..16, cells()),
            (16..18, None),
        ];
        let boxes = Boxes::new(text, &spans).expect("boxes");
        // ` ` | `plain ` | `words, `: no opportunity after `AA`, before the
        // space, so a joiner; one after the last space, before `AA`.
        assert_eq!(boxes.text, "AA\u{2060}\u{FFFC}\u{FFFC}\u{FFFC}AA");
        assert!(boxes.joined);
        let pieces: Vec<String> = boxes
            .boxes
            .iter()
            .map(|b| b.characters.iter().map(|c| c.character).collect())
            .collect();
        assert_eq!(pieces, [" ", "plain ", "words, "]);
        assert_eq!(boxes.boxes[2].characters[0].span, 1);
        assert_eq!(boxes.boxes[2].characters[2].span, 2);
        assert_eq!(boxes.boxes[1].width, 48);
        // Offsets map back to the paragraph's text.
        assert_eq!(boxes.paragraph_offset(2), 2);
        assert_eq!(boxes.paragraph_offset(5), 2);
        assert_eq!(boxes.paragraph_offset(8), 3);
        assert_eq!(boxes.paragraph_offset(14), 16);
        assert_eq!(boxes.paragraph_offset(boxes.text.len()), 18);
        assert_eq!(boxes.cluster(2..5), Cluster::Joiner);
        assert_eq!(boxes.cluster(5..8), Cluster::Box(0));
        assert_eq!(boxes.cluster(0..1), Cluster::Text(0..1));
        assert_eq!(boxes.cluster(1..5), Cluster::Text(1..2));
        // The joiner is styled as the outline text before it, and a box as
        // its first character's span, so that the second run in the face
        // styles nothing.
        assert_eq!(boxes.span_range(0, &(0..2)), 0..5);
        assert_eq!(boxes.span_range(1, &(2..11)), 5..14);
        assert_eq!(boxes.span_range(2, &(11..16)), 11..11);
        assert_eq!(boxes.span_range(3, &(16..18)), 14..16);
    }

    /// Text in the face after a space of outline text needs no joiner: the
    /// text has an opportunity there; a paragraph without a character in the
    /// face has no boxes.
    #[test]
    fn a_box_after_a_space_needs_no_joiner() {
        let boxes = Boxes::new("AA BB", &[(0..3, None), (3..5, cells())]).expect("boxes");
        assert_eq!(boxes.text, "AA \u{FFFC}");
        assert!(!boxes.joined);
        assert!(Boxes::new("AA", &[(0..2, None), (2..2, cells())]).is_none());
    }
}
