// SPDX-License-Identifier: AGPL-3.0-or-later
//! A text frame whose every run is in the built-in bitmap face (story
//! E4-11): laid out in whole dots at the frame's dpi by the rules v5 and the
//! scene share (`bitmap.rs`), then given as a [`FrameLayout`] in
//! micrometres, a dot being `25,400 / dpi` µm, so that the editor reads its
//! lines as it reads any frame's.
//!
//! - **The content box** is the frame's box less its inset on each side, as
//!   for any frame; the bitmap face lays the story out in it rounded to
//!   whole dots, at least one each way, as v5 places a box
//!   (`v5/render.rs`, `placement_px`).
//! - **Lines.** A story has one paragraph per line feed, as any story, each
//!   one [`PlacedParagraph`]. A story without runs lays each paragraph out
//!   as v5 lays out a text without runs (decision 21 of the E4 stories,
//!   story E4-51): a frame that does not wrap draws its first characters on
//!   one line, and one that wraps breaks it at white space, its words one
//!   space apart. A story without runs and without a line feed is v5's text
//!   without runs dot for dot, its defaults' `align` and `lineHeight` setting
//!   it. `justify` sets the lines left, as v5 could not justify them, and the
//!   paragraph's [`ParagraphLayout::align`] says so: `Left`.
//! - **Spans and clusters.** Each span's face is `bitmap-8x8`; its size is
//!   the em its cells are drawn at, `8 x scale` dots, its ascent that and its
//!   descent 0. Each character is one cluster, one cell wide; a character
//!   outside ASCII, which the face lacks, is
//!   [`MISSING`](ClusterFlags::MISSING) and draws nothing. There are no
//!   glyphs: the scene draws the cells ([`BitmapText`](crate::scene::BitmapText)).
//! - **Cells.** [`FrameLayout::bitmap`] holds what the scene draws the cells
//!   with, which each piece carries (story E4-14, decision 19 of the E4
//!   stories): the dot, each run's scale, advance, slant and underline, and
//!   each cluster's 8 by 8 bits, those of the character the scene draws in
//!   its cell (a space for the white space between two words of a story
//!   without runs that wraps).
//! - **Shrink-to-fit** steps one dot at a time, as v5 does, never wrapping:
//!   a story without runs steps its glyphs' scale down while its widest
//!   paragraph, one line, is wider than the box, or its lines, from the
//!   first one's cell top to the last one's baseline, are taller than the
//!   box or drop a line (for one paragraph, v5's rule: a glyph taller than
//!   the box), and a story
//!   with runs steps its largest size down while a line is wider than the
//!   box or the line boxes are taller than it, every size scaled alike
//!   (decision 16 keeps both rules). [`FrameLayout::scale`] is the scale
//!   kept over the scale the size gives, or the largest size kept over the
//!   largest size, in permille. [`FrameContext::scale`] is checked and
//!   otherwise not read: the steps cost no layout of a paragraph.
//! - **Kept lines and placement** are v5's, in dots: the lines whose
//!   baseline is in the box and the first, placed by the vertical alignment
//!   in the box, the half dot rounded towards zero. An `auto-height` frame
//!   keeps every line and places them in its box as stored, as v5 does, and
//!   [`FrameLayout::frame_height`] is the larger of that box's height and
//!   the story's plus both insets, as v5 measures it (`auto_height_dots`).
//! - **Overflow.** [`FrameLayout::overflows`] is true when a line is
//!   dropped, the story is shrunk, a kept line is wider than the content
//!   box, or a line of a story without runs that does not wrap lost the
//!   characters whole cells do not hold.

use std::sync::Arc;

use super::error::{LayoutError, LayoutErrorCode};
use super::frame::{
    BitmapCells, BitmapRun, ContentBox, FrameContext, FrameLayout, Overflow, TextFrame,
    VerticalAlign,
};
use super::story::{self, ResolvedRun};
use super::types::{
    Align, Cluster, ClusterFlags, Line, LineEnd, ParagraphLayout, PlacedParagraph, Span,
    StoryLayout, TextOffset, TextRange,
};
use crate::bitmap::frame::{Frame, FrameLine, FrameText, RunCells, lay_out_frame};
use crate::bitmap::{self, End};
use crate::model::Story;
use crate::model::generated::StoryDefaultsAlign;

/// The face name of the bitmap face's spans.
pub(super) const FACE: &str = "bitmap-8x8";

/// Lays `story`, every run of which is in the bitmap face, out in `frame`
/// (see the module documentation).
pub(super) fn layout_frame(
    frame: &TextFrame,
    story: &Story,
    context: &FrameContext<'_>,
) -> Result<FrameLayout, LayoutError> {
    let dpi = context
        .dpi
        .filter(|dpi| *dpi > 0)
        .ok_or(LayoutError::new(LayoutErrorCode::BitmapNoDpi))?;
    if context
        .scale
        .is_some_and(|permille| !(1..=1000).contains(&permille))
    {
        return Err(LayoutError::new(LayoutErrorCode::OutOfRange));
    }
    let runs = resolved_runs(story)?;
    let inset = i128::from(frame.inset);
    let inside = |length: u64| (i128::from(length) - 2 * inset).max(0);
    let on_dots = |micrometres: i128| {
        bitmap::dots(i64::try_from(micrometres).unwrap_or(i64::MAX), dpi).max(1)
    };
    let laid = lay_out_frame(
        story,
        Frame {
            width: on_dots(inside(frame.width)),
            height: on_dots(inside(frame.height)),
            overflow: match frame.overflow {
                Overflow::NoWrap => bitmap::Overflow::NoWrap,
                Overflow::WordWrap => bitmap::Overflow::WordWrap,
                Overflow::Clip => bitmap::Overflow::Clip,
                Overflow::ShrinkToFit => bitmap::Overflow::ShrinkToFit,
                Overflow::AutoHeight => bitmap::Overflow::AutoHeight,
            },
            vertical: match frame.vertical_align {
                VerticalAlign::Top => bitmap::Align::Start,
                VerticalAlign::Middle => bitmap::Align::Middle,
                VerticalAlign::Bottom => bitmap::Align::End,
            },
            dpi,
        },
    );
    let micrometres = |dots: i64| dots as f32 * 25_400.0 / f32::from(dpi);
    let (story_layout, cells) = story_layout(story, &runs, &laid, &micrometres);

    let width = inside(frame.width) as f32;
    let both_insets = 2.0 * frame.inset as f32;
    let auto_height = frame.overflow == Overflow::AutoHeight;
    let content = ContentBox {
        x: frame.inset as f32,
        y: frame.inset as f32,
        width,
        height: if auto_height {
            story_layout.height
        } else {
            inside(frame.height) as f32
        },
    };
    let content_width = on_dots(inside(frame.width));
    let clipped = frame.overflow.clips();
    let cut = clipped
        && laid.lines[..laid.kept]
            .iter()
            .any(|line| line.width > content_width);
    let height = story_layout.height + both_insets;
    Ok(FrameLayout {
        content,
        top: laid.lines.first().map_or(0.0, |line| micrometres(line.top)),
        kept: laid.kept,
        clipped,
        frame_height: if auto_height {
            height.max(frame.height as f32)
        } else {
            frame.height as f32
        },
        height,
        scale: laid.scale,
        overflows: laid.kept < laid.lines.len() || laid.shrunk || laid.truncated || cut,
        layouts: laid.layouts,
        story: story_layout,
        bitmap: Some(BitmapCells {
            dot: dot(dpi),
            dpi,
            runs: laid
                .styles
                .iter()
                .map(|style| Some(bitmap_run(style)))
                .collect(),
            cells,
        }),
    })
}

/// The side of one dot at `dpi`, in micrometres, to whole nanometres, as
/// the scene holds a [`BitmapText`](crate::scene::BitmapText)'s `dot`
/// (`scene::code::on_dots`).
pub(super) fn dot(dpi: u16) -> f64 {
    (25_400.0 / f64::from(dpi) * 1000.0).round() / 1000.0
}

/// How a run's cells are drawn, as the scene draws them
/// (`scene/bitmap.rs`): its scale, its cells' advance, the slant of an
/// italic run, and an underline `scale` dots thick.
fn bitmap_run(style: &RunCells) -> BitmapRun {
    let scale = u32::try_from(style.scale).unwrap_or(u32::MAX);
    BitmapRun {
        scale,
        advance: style.cell(),
        slant: if style.italic {
            u16::try_from(bitmap::SLANT_PERMILLE).unwrap_or(0)
        } else {
            0
        },
        underline: style.underline.then_some(scale),
    }
}

/// The story's runs as the layout's paragraphs read them, each in the
/// bitmap face; the defaults as one run when the story has none.
fn resolved_runs(story: &Story) -> Result<Vec<ResolvedRun>, LayoutError> {
    let text = story.text.as_str();
    let defaults = &story.defaults;
    let run = |range, size: Option<u64>, letter_spacing: Option<i64>| ResolvedRun {
        range,
        font: 0,
        face: Arc::from(FACE),
        bitmap: true,
        size: size.unwrap_or(defaults.size.0.get()),
        letter_spacing: letter_spacing
            .or(defaults.letter_spacing.map(|spacing| spacing.0))
            .unwrap_or(0),
    };
    if story.runs.is_empty() {
        return Ok(vec![run(0..text.len(), None, None)]);
    }
    let mut at = 0;
    let mut runs = Vec::with_capacity(story.runs.len());
    for each in &story.runs {
        let end = at + each.text.len();
        if text.get(at..end) != Some(each.text.as_str()) {
            return Err(LayoutError::new(LayoutErrorCode::StoryRuns));
        }
        runs.push(run(
            at..end,
            each.size.map(|size| size.0.get()),
            each.letter_spacing.map(|spacing| spacing.0),
        ));
        at = end;
    }
    if at != text.len() {
        return Err(LayoutError::new(LayoutErrorCode::StoryRuns));
    }
    Ok(runs)
}

/// UTF-16 offsets of a text's byte offsets, read mostly forward.
struct Utf16<'t> {
    text: &'t str,
    byte: usize,
    utf16: u32,
}

impl Utf16<'_> {
    /// The offset of byte `byte`, a character boundary.
    fn at(&mut self, byte: usize) -> TextOffset {
        if byte < self.byte {
            self.byte = 0;
            self.utf16 = 0;
        }
        let units: usize = self.text[self.byte..byte]
            .chars()
            .map(char::len_utf16)
            .sum();
        self.byte = byte;
        self.utf16 += units as u32;
        TextOffset {
            byte: byte as u32,
            utf16: self.utf16,
        }
    }
}

/// What one placed paragraph covers.
struct Group<'l> {
    /// Its byte range in the story's text.
    range: std::ops::Range<usize>,
    /// The runs that style it, in the resolved runs.
    runs: std::ops::Range<usize>,
    align: Align,
    lines: &'l [FrameLine],
}

/// `offset` counted from `start`.
fn from(offset: TextOffset, start: TextOffset) -> TextOffset {
    TextOffset {
        byte: offset.byte - start.byte,
        utf16: offset.utf16 - start.utf16,
    }
}

/// The story laid out, in micrometres from the story's top: one
/// [`PlacedParagraph`] per paragraph, or one for a story without runs and
/// without a line feed; with the bits of each paragraph's clusters
/// ([`BitmapCells::cells`]).
fn story_layout(
    story: &Story,
    runs: &[ResolvedRun],
    laid: &FrameText,
    micrometres: &impl Fn(i64) -> f32,
) -> (StoryLayout, Vec<Vec<Option<[u8; 8]>>>) {
    let text = story.text.as_str();
    let mut offsets = Utf16 {
        text,
        byte: 0,
        utf16: 0,
    };
    let story_top = laid.lines.first().map_or(0, |line| line.top);
    let groups: Vec<Group<'_>> = if laid.by_paragraph {
        let paragraphs = story::paragraphs(story, runs);
        let mut groups = Vec::with_capacity(paragraphs.len());
        let mut first = 0;
        for (index, paragraph) in paragraphs.iter().enumerate() {
            let count = laid.lines[first..]
                .iter()
                .take_while(|line| line.paragraph == index)
                .count();
            groups.push(Group {
                range: paragraph.range.clone(),
                runs: paragraph.runs.clone(),
                // The face sets `justify` left.
                align: match paragraph.align {
                    Align::Justify => Align::Left,
                    align => align,
                },
                lines: &laid.lines[first..first + count],
            });
            first += count;
        }
        groups
    } else {
        let align = match story.defaults.align {
            None | Some(StoryDefaultsAlign::Left | StoryDefaultsAlign::Justify) => Align::Left,
            Some(StoryDefaultsAlign::Center) => Align::Center,
            Some(StoryDefaultsAlign::Right) => Align::Right,
        };
        vec![Group {
            range: 0..text.len(),
            runs: 0..1,
            align,
            lines: laid.lines.as_slice(),
        }]
    };
    let mut paragraphs = Vec::with_capacity(groups.len());
    let mut cells = Vec::with_capacity(groups.len());
    for Group {
        range,
        runs: styled_by,
        align,
        lines,
    } in groups
    {
        let start = offsets.at(range.start);
        let paragraph_top = lines.first().map_or(story_top, |line| line.top);
        let spans = styled_by
            .clone()
            .map(|index| {
                let run = &runs[index];
                let part = run.range.start.clamp(range.start, range.end)
                    ..run.range.end.clamp(range.start, range.end);
                let style = laid.styles[index.min(laid.styles.len() - 1)];
                let em = micrometres(bitmap::GLYPH * style.scale);
                Span {
                    text: TextRange {
                        start: from(offsets.at(part.start), start),
                        end: from(offsets.at(part.end), start),
                    },
                    face: Arc::from(FACE),
                    size: em,
                    letter_spacing: micrometres(style.spacing),
                    ascent: em,
                    descent: 0.0,
                }
            })
            .collect();
        let mut placed_lines = Vec::with_capacity(lines.len());
        let mut clusters = Vec::new();
        let mut bits = Vec::new();
        for line in lines {
            let first_cluster = clusters.len() as u32;
            let mut previous_space = true;
            for piece in &line.pieces {
                let span = piece
                    .run
                    .map_or(0, |run| run.saturating_sub(styled_by.start) as u32);
                for (at, (bytes, character)) in (0_i64..).zip(&piece.characters) {
                    let space = matches!(character, ' ' | '\u{00A0}');
                    let mut flags = ClusterFlags::default();
                    if space {
                        flags = flags.union(ClusterFlags::SPACE);
                    }
                    if !character.is_whitespace() && previous_space {
                        flags = flags.union(ClusterFlags::WORD_START);
                    }
                    if !character.is_ascii() {
                        flags = flags.union(ClusterFlags::MISSING);
                    }
                    previous_space = character.is_whitespace();
                    bits.push(bitmap::glyph(*character));
                    clusters.push(Cluster {
                        text: TextRange {
                            start: from(offsets.at(bytes.start), start),
                            end: from(offsets.at(bytes.end), start),
                        },
                        x: micrometres(piece.x.saturating_add(at.saturating_mul(piece.cell))),
                        advance: micrometres(piece.cell),
                        span,
                        glyphs: 0..0,
                        flags,
                    });
                }
            }
            let end = match line.end {
                End::Paragraph => LineEnd::Paragraph,
                End::Wrap => LineEnd::Wrap,
            };
            if end == LineEnd::Wrap
                && let Some(last) = clusters[first_cluster as usize..].last_mut()
            {
                last.flags = last.flags.union(ClusterFlags::SOFT_WRAP);
            }
            let text = match (
                clusters[first_cluster as usize..].first(),
                clusters[first_cluster as usize..].last(),
            ) {
                (Some(first), Some(last)) => TextRange {
                    start: first.text.start,
                    end: last.text.end,
                },
                _ => {
                    let at = from(offsets.at(line.range.start), start);
                    TextRange { start: at, end: at }
                }
            };
            placed_lines.push(Line {
                text,
                clusters: first_cluster..clusters.len() as u32,
                glyph_runs: 0..0,
                top: micrometres(line.top - paragraph_top),
                height: micrometres(line.pitch),
                baseline: micrometres(line.baseline - paragraph_top),
                x: micrometres(line.x),
                width: micrometres(line.width),
                natural_width: micrometres(line.width),
                word_spacing: 0.0,
                end,
            });
        }
        let height = micrometres(lines.iter().map(|line| line.pitch).sum());
        cells.push(bits);
        paragraphs.push(PlacedParagraph {
            start,
            top: micrometres(paragraph_top - story_top),
            first_run: (!story.runs.is_empty()).then_some(styled_by.start),
            layout: Arc::new(ParagraphLayout {
                spans,
                lines: placed_lines,
                clusters,
                glyphs: Vec::new(),
                glyph_runs: Vec::new(),
                align,
                height,
            }),
        });
    }
    let layout = StoryLayout {
        layouts: paragraphs.len() as u32,
        paragraphs,
        height: micrometres(laid.height),
    };
    (layout, cells)
}
