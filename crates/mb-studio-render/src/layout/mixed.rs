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
//!   where its text has a break opportunity, as in an outline run.
//! - **Long words.** In a frame that wraps, a piece whose characters, its
//!   trailing white space left out, are wider than the frame's content box
//!   is cut into one box per character, its trailing white space with its
//!   last character, word joiners between them: parley breaks a line between
//!   two of them only where nothing else on the line can break, as it breaks
//!   an outline word anywhere, so that such a word starts a line of its own
//!   and each of its lines holds as many whole cells as fit, as v5 breaks it
//!   (`bitmap::wrap`).
//! - **Direction.** A box is left to right, as v5 draws the face. In a
//!   paragraph that holds right-to-left text, each stretch of boxes stands
//!   between two U+200E LEFT-TO-RIGHT MARKs, so that the bidi algorithm sets
//!   its boxes left to right, in their order, and the paragraph's direction
//!   is set as its own text gives it, the text in the face included. The
//!   override keeps each mark with its box and breaks before the first mark
//!   and after the last one only where the paragraph's text breaks.
//! - **Read back** (`paragraph.rs`), each box becomes one cluster per
//!   character, each in its run's span, of the face `bitmap-8x8`, its size
//!   the cells' height, its ascent that height and its descent 0, as E4-11's
//!   layout reports it. The first cluster of a box after outline text, or at
//!   a line's start, has its left edge rounded to the nearest dot of the
//!   content box, and each cell then follows the one before by its advance
//!   in whole dots, so that the boxes of a line that touch keep their cells
//!   touching. The outline cluster before a box ends where the box's first
//!   cell starts, and the one after it starts where its last cell ends, so
//!   that a line's clusters still tile it; outline glyphs keep parley's x,
//!   and move up or down by less than half a dot with their line's
//!   baseline, which a line with a box sets on a whole dot (`frame.rs`).
//!   The word joiners and marks draw nothing and are left out of the
//!   clusters, and every offset is the paragraph's text's.
//! - **Line ends.** The white space a box ends with is part of the box, so
//!   parley counts it when it breaks the line, where an outline line's white
//!   space hangs past it. When that box ends a line, the line is aligned as
//!   if the white space hung: set right or centred, it moves right by the
//!   free space the white space leaves, or by half of it; justified, its
//!   word separators share that space; and its width leaves it out. Not in
//!   a paragraph set right to left.

use std::ops::Range;

use parley::{BaseDirection, LineBreakContext, LineBreakOverrideFn};
use parley_engine::{Analysis, AnalysisDataSources, AnalysisOptions, Analyzer};

use super::story::ResolvedRun;
use crate::bitmap;

/// The character parley lays an inline box out in place of.
const OBJECT: char = '\u{FFFC}';

/// The character that keeps a box and the outline text beside it on one
/// line.
const JOINER: char = '\u{2060}';

/// The character that sets a stretch of boxes left to right.
const MARK: char = '\u{200E}';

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
        Self::new(run.size, run.letter_spacing, scale, dpi)
    }

    /// [`Cells::of`] a run of `size` and `letter_spacing` micrometres.
    pub(crate) fn new(size: u64, letter_spacing: i64, scale: f32, dpi: u16) -> Self {
        let size = i64::try_from(size).unwrap_or(MAX_LENGTH).min(MAX_LENGTH);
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
            spacing: bitmap::dots(letter_spacing.clamp(-MAX_LENGTH, MAX_LENGTH), dpi),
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
    /// A left-to-right mark, which is not in the paragraph's text.
    Mark,
    /// The box of this index, in place of its characters.
    Box(usize),
}

/// One piece of the text parley lays out.
#[derive(Debug, Clone)]
struct Segment {
    /// Its byte range in the text parley lays out.
    laid: Range<usize>,
    /// Its byte range in the paragraph's text: empty for a word joiner or
    /// a mark.
    paragraph: Range<usize>,
    kind: Kind,
    /// The span it is styled as: a word joiner, as the text it keeps the
    /// box beside, a mark as its box.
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
    /// Word joiners and marks only, which draw nothing.
    Added,
    /// The box of this index.
    Box(usize),
}

/// A paragraph with text in the bitmap face as parley lays it out: its text
/// with each box's U+FFFC, the word joiners and the marks, and the boxes.
#[derive(Debug, Clone)]
pub(crate) struct Boxes {
    /// The text parley lays out.
    pub(crate) text: String,
    segments: Vec<Segment>,
    pub(crate) boxes: Vec<BitmapBox>,
    /// Whether a word joiner stands in the text, so that the override of
    /// parley's breaks is needed.
    pub(crate) joined: bool,
    /// The paragraph's direction, as its own text gives it, when the text
    /// holds right-to-left text: then each stretch of boxes stands between
    /// two marks, and [`MARKED`] overrides parley's breaks.
    pub(crate) direction: Option<BaseDirection>,
    /// The paragraph's text's length in bytes.
    len: usize,
}

/// Where [`Boxes::new`] cuts a paragraph's text in the bitmap face.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Cut {
    /// The width of the frame's content box in micrometres, when the frame
    /// wraps: a piece wider than it is cut into one box per character.
    pub(crate) width: Option<f32>,
    /// The dpi of the cells.
    pub(crate) dpi: u16,
}

/// The pieces of one stretch of runs in the bitmap face, before they are
/// boxes.
type Pieces = Vec<(Vec<BoxCharacter>, Range<usize>)>;

impl Boxes {
    /// The boxes of `text`, a paragraph's text, whose spans have the byte
    /// ranges and, in the bitmap face, the cells of `spans`, cut as `cut`
    /// says; `None` when no span in the bitmap face holds a character.
    pub(crate) fn new(
        text: &str,
        spans: &[(Range<usize>, Option<Cells>)],
        cut: Cut,
    ) -> Option<Self> {
        let has_box = spans
            .iter()
            .any(|(range, cells)| cells.is_some() && !range.is_empty());
        if !has_box {
            return None;
        }
        let analysed = analyse(text);
        let opportunity = |at: usize| analysed.opportunities.binary_search(&at).is_ok();
        let mut boxes = Self {
            text: String::with_capacity(text.len() + 8),
            segments: Vec::new(),
            boxes: Vec::new(),
            joined: false,
            direction: analysed.direction,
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
                    boxes.added(Kind::Joiner, stretch.start, index - 1);
                }
                let pieces = pieces(text, &spans[index..end], index, &opportunity);
                let first = pieces
                    .first()
                    .and_then(|(characters, _)| characters.first())
                    .map_or(index, |character| character.span as usize);
                if boxes.direction.is_some() {
                    boxes.added(Kind::Mark, stretch.start, first);
                }
                for (characters, range) in pieces {
                    boxes.piece(characters, range, cut);
                }
                if boxes.direction.is_some() {
                    let last = boxes.boxes.last().map_or(first, BitmapBox::span);
                    boxes.added(Kind::Mark, stretch.end, last);
                }
                if stretch.end < text.len() && !opportunity(stretch.end) {
                    boxes.added(Kind::Joiner, stretch.end, end);
                }
            }
            index = end;
        }
        Some(boxes)
    }

    /// Adds a word joiner or a mark, at `at` of the paragraph's text, in
    /// span `span`.
    fn added(&mut self, kind: Kind, at: usize, span: usize) {
        let character = if kind == Kind::Mark { MARK } else { JOINER };
        self.push(kind, at..at, character.encode_utf8(&mut [0; 4]), span);
    }

    /// Adds the box of `characters`, at `range` of the paragraph's text; in
    /// a frame that wraps, if they are wider than its content box, their
    /// trailing white space left out, one box per character, word joiners
    /// between them, the trailing white space with the last.
    fn piece(&mut self, mut characters: Vec<BoxCharacter>, range: Range<usize>, cut: Cut) {
        let trailing = characters
            .iter()
            .rev()
            .take_while(|character| character.character.is_whitespace())
            .count();
        let words = characters.len() - trailing;
        let wide = cut.width.is_some_and(|width| {
            let cells = characters[..words]
                .iter()
                .map(|character| character.advance)
                .fold(0, i64::saturating_add);
            micrometres(cells, cut.dpi) > width
        });
        if !wide || words < 2 {
            self.close(characters, range);
            return;
        }
        let tail = characters.split_off(words - 1);
        for character in characters {
            let span = character.span as usize;
            let range = character.range.clone();
            self.close(vec![character], range.clone());
            self.added(Kind::Joiner, range.end, span);
        }
        let start = tail.first().map_or(range.end, |last| last.range.start);
        self.close(tail, start..range.end);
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
                Kind::Joiner | Kind::Mark | Kind::Box(_) => segment.laid.start,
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
                Kind::Joiner | Kind::Mark => segment.paragraph.start,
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

    /// The width of the white space that ends the last box of a line, in
    /// micrometres at `dpi`, when that box ends the line, `runs` being the
    /// line's runs in visual order: 0 when another cluster ends it, or in a
    /// paragraph set right to left, whose lines end on their left. That
    /// white space hangs past the line, as an outline line's does.
    pub(crate) fn hang(&self, runs: impl Iterator<Item = Range<usize>>, dpi: u16) -> f32 {
        if self.direction == Some(BaseDirection::Rtl) {
            return 0.0;
        }
        // A box is a run of its own: its U+FFFC alone.
        let mut last = None;
        for run in runs {
            match self.cluster(run) {
                Cluster::Added => {}
                Cluster::Box(index) => last = Some(index),
                Cluster::Text(_) => last = None,
            }
        }
        let Some(piece) = last.map(|index| &self.boxes[index]) else {
            return 0.0;
        };
        let dots = piece
            .characters
            .iter()
            .rev()
            .take_while(|character| character.character.is_whitespace())
            .map(|character| character.advance)
            .fold(0, i64::saturating_add);
        micrometres(dots, dpi)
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
        let added = self.segments[first.min(self.segments.len())..]
            .iter()
            .take_while(|segment| segment.laid.start < laid.end)
            .all(|segment| matches!(segment.kind, Kind::Joiner | Kind::Mark));
        if added && !laid.is_empty() {
            Cluster::Added
        } else {
            Cluster::Text(self.paragraph_range(laid))
        }
    }
}

/// The characters of `spans`, the spans in the bitmap face from `first` on,
/// cut at their text's break opportunities, each piece with its byte range
/// in `text`.
fn pieces(
    text: &str,
    spans: &[(Range<usize>, Option<Cells>)],
    first: usize,
    opportunity: &impl Fn(usize) -> bool,
) -> Pieces {
    let mut pieces = Vec::new();
    let mut characters: Vec<BoxCharacter> = Vec::new();
    let mut start = spans.first().map_or(0, |(range, _)| range.start);
    for (offset, (range, cells)) in spans.iter().enumerate() {
        let advance = cells.map_or(0, Cells::advance);
        for (at, character) in text[range.clone()].char_indices() {
            let at = range.start + at;
            if at > start && opportunity(at) {
                pieces.push((std::mem::take(&mut characters), start..at));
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
        pieces.push((characters, start..end));
    }
    pieces
}

/// What [`analyse`] finds in a paragraph's text.
struct Analysed {
    /// The byte offsets before which the text has a soft wrap opportunity,
    /// in order.
    opportunities: Vec<usize>,
    /// The paragraph's direction, when the text holds right-to-left text.
    direction: Option<BaseDirection>,
}

/// The soft wrap opportunities of `text` and its direction, by parley's own
/// analysis, as parley breaks a text with the default line break settings
/// and sets its direction from its first strong character.
fn analyse(text: &str) -> Analysed {
    let mut analysis = Analysis::new();
    Analyzer::new().analyze(
        text,
        &AnalysisOptions::default(),
        &mut analysis,
        &AnalysisDataSources::new(None),
    );
    let opportunities = text
        .char_indices()
        .zip(analysis.char_info())
        .filter(|(_, info)| info.is_soft_wrap_opportunity())
        .map(|((at, _), _)| at)
        .collect();
    // parley keeps no levels for a text all left to right.
    let direction = (!analysis.bidi_levels().is_empty()).then(|| {
        if analysis.paragraph_level().is_rtl() {
            BaseDirection::Rtl
        } else {
            BaseDirection::Ltr
        }
    });
    Analysed {
        opportunities,
        direction,
    }
}

/// parley's override of its breaks: no opportunity on either side of a
/// word joiner, which keeps a box beside its outline text where that text
/// has none (UAX #14 gives a word joiner none either, LB11).
fn joined(context: LineBreakContext) -> Option<bool> {
    join(context.before, context.after)
}

/// [`joined`] between `before` and `after`.
fn join(before: char, after: char) -> Option<bool> {
    (before == JOINER || after == JOINER).then_some(false)
}

/// [`joined`], as parley's builder takes it.
pub(crate) static JOINED: &LineBreakOverrideFn = &(joined as fn(LineBreakContext) -> Option<bool>);

/// parley's override of its breaks in a paragraph whose stretches of boxes
/// stand between marks: [`joined`]'s, and none between a mark and its box.
/// Before a stretch's first mark and after its last one, where no word
/// joiner stands, the paragraph's text has an opportunity, which UAX #14
/// would move or take away (LB9 joins a mark to the character before it).
/// A mark of the paragraph's own text, before which UAX #14 gives no
/// opportunity, has one there too.
fn marked(context: LineBreakContext) -> Option<bool> {
    mark(context.before_before, context.before, context.after)
}

/// [`marked`] between `before`, after `before_before`, and `after`.
fn mark(before_before: Option<char>, before: char, after: char) -> Option<bool> {
    if let Some(join) = join(before, after) {
        Some(join)
    } else if (before == MARK && after == OBJECT) || (before == OBJECT && after == MARK) {
        Some(false)
    } else if after == MARK || (before == MARK && before_before == Some(OBJECT)) {
        Some(true)
    } else {
        None
    }
}

/// [`marked`], as parley's builder takes it.
pub(crate) static MARKED: &LineBreakOverrideFn = &(marked as fn(LineBreakContext) -> Option<bool>);

#[cfg(test)]
mod tests {
    use super::*;

    fn cells() -> Option<Cells> {
        Some(Cells {
            scale: 1,
            spacing: 0,
        })
    }

    /// A frame that does not wrap, at 254 dpi, where a dot is 100 µm.
    const UNWRAPPED: Cut = Cut {
        width: None,
        dpi: 254,
    };

    /// Each box's characters.
    fn texts(boxes: &Boxes) -> Vec<String> {
        boxes
            .boxes
            .iter()
            .map(|b| b.characters.iter().map(|c| c.character).collect())
            .collect()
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
        let boxes = Boxes::new(text, &spans, UNWRAPPED).expect("boxes");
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
        assert_eq!(boxes.cluster(2..5), Cluster::Added);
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

    /// A word of two characters wider than a frame that wraps is a box per
    /// character, a word joiner between them; one character alone stays one
    /// box, however wide. At 254 dpi a cell of scale 1 is 800 µm wide.
    #[test]
    fn a_word_of_two_characters_wider_than_the_frame_is_a_box_per_character() {
        let narrow = Cut {
            width: Some(1000.0),
            dpi: 254,
        };
        let boxes = Boxes::new("ab", &[(0..2, cells())], narrow).expect("boxes");
        assert_eq!(texts(&boxes), ["a", "b"]);
        assert_eq!(boxes.text, "\u{FFFC}\u{2060}\u{FFFC}");
        let wide = Cut {
            width: Some(1600.0),
            dpi: 254,
        };
        let boxes = Boxes::new("ab", &[(0..2, cells())], wide).expect("boxes");
        assert_eq!(texts(&boxes), ["ab"]);
        let one = Cut {
            width: Some(500.0),
            dpi: 254,
        };
        let boxes = Boxes::new("a", &[(0..1, cells())], one).expect("boxes");
        assert_eq!(texts(&boxes), ["a"]);
        assert_eq!(boxes.text, "\u{FFFC}");
    }

    /// A span in the face that starts no box, inside one or empty at the end
    /// of its stretch, styles the empty range of the text parley lays out
    /// where it stands: after the box it falls in, before the outline text
    /// that follows.
    #[test]
    fn a_span_in_the_face_without_a_box_styles_where_it_stands() {
        let text = "AA plain words, AA";
        let spans = [
            (0..2, None),
            (2..11, cells()),
            (11..16, cells()),
            (16..16, cells()),
            (16..18, None),
        ];
        let boxes = Boxes::new(text, &spans, UNWRAPPED).expect("boxes");
        assert_eq!(boxes.text, "AA\u{2060}\u{FFFC}\u{FFFC}\u{FFFC}AA");
        assert_eq!(boxes.span_range(2, &(11..16)), 11..11);
        assert_eq!(boxes.span_range(3, &(16..16)), 14..14);
        assert_eq!(boxes.span_range(4, &(16..18)), 14..16);
    }

    /// Text in the face after a space of outline text needs no joiner: the
    /// text has an opportunity there; a paragraph without a character in the
    /// face has no boxes.
    #[test]
    fn a_box_after_a_space_needs_no_joiner() {
        let boxes =
            Boxes::new("AA BB", &[(0..3, None), (3..5, cells())], UNWRAPPED).expect("boxes");
        assert_eq!(boxes.text, "AA \u{FFFC}");
        assert!(!boxes.joined);
        assert!(Boxes::new("AA", &[(0..2, None), (2..2, cells())], UNWRAPPED).is_none());
    }

    /// In a paragraph that holds right-to-left text, each stretch of boxes
    /// stands between two marks, inside the word joiners, each mark styled
    /// as its box, and the paragraph takes the direction its own text gives
    /// it; a paragraph all left to right has no marks.
    #[test]
    fn a_stretch_of_boxes_beside_right_to_left_text_stands_between_marks() {
        // `שלום` is 8 bytes; `abc d` in the face, cut after its space.
        let text = "שלום abc d";
        let boxes = Boxes::new(text, &[(0..9, None), (9..14, cells())], UNWRAPPED).expect("boxes");
        assert_eq!(boxes.direction, Some(BaseDirection::Rtl));
        assert_eq!(boxes.text, "שלום \u{200E}\u{FFFC}\u{FFFC}\u{200E}");
        assert_eq!(texts(&boxes), ["abc ", "d"]);
        assert!(!boxes.joined);
        // The marks map to where they stand and draw nothing.
        assert_eq!(boxes.cluster(9..12), Cluster::Added);
        assert_eq!(boxes.paragraph_offset(9), 9);
        assert_eq!(boxes.paragraph_offset(18), 14);
        assert_eq!(boxes.span_range(1, &(9..14)), 9..21);
        // Text in the face first: left to right, as its own text is.
        let text = "abcשלום";
        let boxes = Boxes::new(text, &[(0..3, cells()), (3..11, None)], UNWRAPPED).expect("boxes");
        assert_eq!(boxes.direction, Some(BaseDirection::Ltr));
        assert_eq!(boxes.text, "\u{200E}\u{FFFC}\u{200E}\u{2060}שלום");
        assert!(boxes.joined);
        assert_eq!(boxes.cluster(0..3), Cluster::Added);
        assert_eq!(boxes.cluster(6..12), Cluster::Added);
        assert_eq!(boxes.cluster(12..14), Cluster::Text(3..5));
        // The joiner is styled as the text after the box, a mark as its box.
        assert_eq!(boxes.span_range(0, &(0..3)), 0..9);
        assert_eq!(boxes.span_range(1, &(3..11)), 9..20);
        let text = "שלוםabc";
        let boxes = Boxes::new(text, &[(0..8, None), (8..11, cells())], UNWRAPPED).expect("boxes");
        assert_eq!(boxes.text, "שלום\u{2060}\u{200E}\u{FFFC}\u{200E}");
        assert_eq!(boxes.span_range(0, &(0..8)), 0..11);
        assert_eq!(boxes.span_range(1, &(8..11)), 11..20);
        let boxes =
            Boxes::new("ab cd", &[(0..3, None), (3..5, cells())], UNWRAPPED).expect("boxes");
        assert_eq!(boxes.direction, None);
        assert_eq!(boxes.text, "ab \u{FFFC}");
    }

    /// In a frame that wraps, a piece wider than the content box, its
    /// trailing white space left out, is one box per character, word
    /// joiners between them, the white space with the last; one as wide as
    /// the box, one of a character, and any in a frame that does not wrap,
    /// stay whole.
    #[test]
    fn a_piece_wider_than_the_frame_is_a_box_per_character() {
        // `abcdef ` in the face: six cells of 8 dots, 4.8 mm at 254 dpi.
        let text = "xx abcdef yy";
        let spans = [(0..3, None), (3..10, cells()), (10..12, None)];
        let cut = |width: f32| Cut {
            width: Some(width),
            dpi: 254,
        };
        let boxes = Boxes::new(text, &spans, cut(4799.0)).expect("boxes");
        assert_eq!(
            boxes.text,
            "xx \u{FFFC}\u{2060}\u{FFFC}\u{2060}\u{FFFC}\u{2060}\u{FFFC}\u{2060}\u{FFFC}\u{2060}\u{FFFC}yy"
        );
        assert_eq!(texts(&boxes), ["a", "b", "c", "d", "e", "f "]);
        assert!(boxes.joined);
        assert_eq!(boxes.boxes[5].width, 16);
        // Each box maps back to its characters, each joiner to where it
        // stands.
        assert_eq!(boxes.paragraph_range(3..6), 3..4);
        assert_eq!(boxes.cluster(6..9), Cluster::Added);
        assert_eq!(boxes.paragraph_offset(6), 4);
        assert_eq!(boxes.paragraph_range(33..36), 8..10);
        for width in [4800.0, 100_000.0] {
            let boxes = Boxes::new(text, &spans, cut(width)).expect("boxes");
            assert_eq!(texts(&boxes), ["abcdef "], "{width}");
        }
        let boxes = Boxes::new(text, &spans, UNWRAPPED).expect("boxes");
        assert_eq!(texts(&boxes), ["abcdef "]);
        let boxes = Boxes::new(
            "xx a yy",
            &[(0..3, None), (3..5, cells()), (5..7, None)],
            cut(1.0),
        )
        .expect("boxes");
        assert_eq!(texts(&boxes), ["a "]);
    }

    /// The overrides of parley's breaks: none beside a word joiner; with
    /// marks, none between a mark and its box, and one before the first
    /// mark and after the last; elsewhere, UAX #14's.
    #[test]
    fn the_overrides_break_beside_joiners_and_marks() {
        for (before, after) in [(JOINER, 'a'), ('a', JOINER), (JOINER, MARK), (MARK, JOINER)] {
            assert_eq!(join(before, after), Some(false));
            assert_eq!(mark(Some(OBJECT), before, after), Some(false));
        }
        assert_eq!(join('a', 'b'), None);
        assert_eq!(join(OBJECT, MARK), None);
        assert_eq!(mark(None, MARK, OBJECT), Some(false));
        assert_eq!(mark(None, OBJECT, MARK), Some(false));
        assert_eq!(mark(None, ' ', MARK), Some(true));
        assert_eq!(mark(Some(OBJECT), MARK, 'a'), Some(true));
        assert_eq!(mark(Some('a'), MARK, 'b'), None);
        assert_eq!(mark(None, MARK, 'b'), None);
        assert_eq!(mark(None, 'a', 'b'), None);
        assert_eq!(mark(None, OBJECT, OBJECT), None);
    }
}
