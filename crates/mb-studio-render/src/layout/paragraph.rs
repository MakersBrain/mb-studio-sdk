// SPDX-License-Identifier: AGPL-3.0-or-later
//! One paragraph laid out with parley, and its lines, clusters and glyphs
//! read back into [`ParagraphLayout`].
//!
//! A layout is two steps: [`build`] shapes the paragraph and breaks it into
//! lines, and [`read`] reads the lines, clusters and glyphs back. Between
//! them, [`measure`] gives what a shrink-to-fit search compares to the frame
//! (story E4-10), the widest line, the height, where the lines' text lies
//! and their baselines, without reading the rest back: the same values, bit
//! for bit, as the paragraph's [`Fit::of`] once read.
//!
//! A paragraph with text in the built-in bitmap face (story E4-51) is laid
//! out with that text as inline boxes of whole cells (`mixed.rs`), and read
//! back with one cluster per character of it.

use std::ops::Range;
use std::sync::Arc;

use parley::{
    Alignment, AlignmentOptions, BreakReason, FontContext, FontFamily, InlineBox, Layout,
    LayoutContext, OverflowWrap, PositionedLayoutItem, StyleProperty, TextWrapMode, VerticalAlign,
};

use super::fonts::Faces;
use super::mixed::{self, Boxes, Cells};
use super::story::{Paragraph, ResolvedRun};
use super::types::{
    Align, Cluster, ClusterFlags, Glyph, GlyphRun, Hyphen, Line, LineEnd, ParagraphLayout, Span,
    TextOffset, TextRange,
};

/// What a story's paragraphs share in a layout: the box's width and whether
/// lines wrap in it, the scale of the sizes, and the dpi of the cells of
/// text in the bitmap face.
#[derive(Debug, Clone, Copy)]
pub(super) struct Frame {
    /// Micrometres.
    pub(super) width: f32,
    pub(super) wrap: bool,
    pub(super) scale: f32,
    /// The dpi text in the bitmap face is laid out at, in whole dots (story
    /// E4-51): none outside a frame, where a run in that face is refused.
    pub(super) dpi: Option<u16>,
}

/// UTF-16 offsets of a paragraph's byte offsets.
enum Utf16 {
    /// An ASCII text, where they are equal.
    Ascii,
    /// The UTF-16 offset of each byte offset (meaningful at character
    /// boundaries).
    Table(Vec<u32>),
}

impl Utf16 {
    fn new(text: &str) -> Self {
        if text.is_ascii() {
            return Self::Ascii;
        }
        let mut table = vec![0; text.len() + 1];
        let mut units = 0;
        for (byte, character) in text.char_indices() {
            table[byte..byte + character.len_utf8()].fill(units);
            units += character.len_utf16() as u32;
        }
        table[text.len()] = units;
        Self::Table(table)
    }

    fn offset(&self, byte: usize) -> TextOffset {
        TextOffset {
            byte: byte as u32,
            utf16: match self {
                Self::Ascii => byte as u32,
                Self::Table(table) => table[byte.min(table.len() - 1)],
            },
        }
    }

    fn range(&self, bytes: Range<usize>) -> TextRange {
        TextRange {
            start: self.offset(bytes.start),
            end: self.offset(bytes.end),
        }
    }
}

/// What a shrink-to-fit search reads of a paragraph's layout, in
/// micrometres from the paragraph's top (decision 16 of the E4 stories). A
/// line's text is its largest size tall, centred in its line box: the line
/// box itself without a line height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Fit {
    /// The largest [`Line::natural_width`] of its lines.
    pub(super) widest: f32,
    /// [`ParagraphLayout::height`].
    pub(super) height: f32,
    /// The top of its first line's text: half its line box less its largest
    /// size, 0 without a line height, negative below 1000 permille.
    pub(super) lead: f32,
    /// The lowest bottom of a line's text: its top plus half of its line
    /// box and its largest size.
    pub(super) text_bottom: f32,
    /// The lowest [`Line::baseline`] of its lines.
    pub(super) baseline: f32,
    /// The lowest [`Line::baseline`] of its lines after the first, 0 with
    /// one line.
    pub(super) later_baseline: f32,
}

impl Fit {
    /// The fit of a paragraph that is read back.
    pub(super) fn of(layout: &ParagraphLayout) -> Self {
        let mut fit = Self::empty(layout.height);
        for (index, line) in layout.lines.iter().enumerate() {
            let size = if line.clusters.is_empty() {
                largest_size(&layout.spans, [0].into_iter())
            } else {
                largest_size(
                    &layout.spans,
                    layout.clusters[line.clusters.start as usize..line.clusters.end as usize]
                        .iter()
                        .map(|cluster| cluster.span),
                )
            };
            fit.add_line(index, line.top, line.height, size, line.baseline);
            fit.widest = fit.widest.max(line.natural_width);
        }
        fit
    }

    fn empty(height: f32) -> Self {
        Self {
            widest: 0.0,
            height,
            lead: 0.0,
            text_bottom: 0.0,
            baseline: 0.0,
            later_baseline: 0.0,
        }
    }

    /// Takes in the line `index` of the paragraph, whose box is `height`
    /// tall at `top`, whose largest size is `size`, and whose baseline is
    /// `baseline`, all from the paragraph's top.
    fn add_line(&mut self, index: usize, top: f32, height: f32, size: f32, baseline: f32) {
        if index == 0 {
            self.lead = (height - size) / 2.0;
        } else {
            self.later_baseline = self.later_baseline.max(baseline);
        }
        self.text_bottom = self.text_bottom.max(top + (height + size) / 2.0);
        self.baseline = self.baseline.max(baseline);
    }
}

/// A paragraph that parley has shaped and broken into lines, before its
/// lines, clusters and glyphs are read back.
pub(super) struct Built {
    layout: Layout<u32>,
    /// The spans, with the face's ascent and descent read from the layout.
    spans: Vec<Span>,
    /// For a justified paragraph, each cluster's advance before
    /// justification, in visual order line by line.
    natural: Option<Vec<f32>>,
    /// The paragraph's text in the bitmap face, as inline boxes, and the
    /// dpi of their cells (story E4-51).
    boxes: Option<(Boxes, u16)>,
}

/// Lays out `paragraph`, whose runs, resolved, are `runs`, with faces that
/// `faces` holds and has registered in `fonts`.
pub(super) fn lay_out(
    layouts: &mut LayoutContext<u32>,
    fonts: &mut FontContext,
    faces: &Faces,
    paragraph: &Paragraph<'_>,
    runs: &[ResolvedRun],
    frame: Frame,
) -> ParagraphLayout {
    read(
        build(layouts, fonts, faces, paragraph, runs, frame),
        paragraph,
        faces,
        frame,
    )
}

/// Shapes `paragraph` and breaks it into lines in `frame`, its runs,
/// resolved, being `runs`, with faces that `faces` holds and has registered
/// in `fonts`.
pub(super) fn build(
    layouts: &mut LayoutContext<u32>,
    fonts: &mut FontContext,
    faces: &Faces,
    paragraph: &Paragraph<'_>,
    runs: &[ResolvedRun],
    frame: Frame,
) -> Built {
    let text: &str = &paragraph.text;
    let utf16 = Utf16::new(text);
    let paragraph_runs = &runs[paragraph.runs.clone()];
    let ranges: Vec<Range<usize>> = paragraph_runs
        .iter()
        .map(|run| {
            let within = run.within(&paragraph.range);
            within.start - paragraph.range.start..within.end - paragraph.range.start
        })
        .collect();
    // The cells of each run in the bitmap face, which only a layout at a
    // dpi holds (`story::resolve_runs`).
    let cells: Vec<Option<Cells>> = paragraph_runs
        .iter()
        .map(|run| match frame.dpi {
            Some(dpi) if run.bitmap => Some(Cells::of(run, frame.scale, dpi)),
            _ => None,
        })
        .collect();
    let dpi = frame.dpi.unwrap_or(1);
    let mut spans: Vec<Span> = paragraph_runs
        .iter()
        .zip(&ranges)
        .zip(&cells)
        .map(|((run, range), cells)| match cells {
            // Its size the cells' height, its ascent too, its descent 0, as
            // story E4-11's layout reports text in the face.
            Some(cells) => {
                let size = mixed::micrometres(cells.height(), dpi);
                Span {
                    text: utf16.range(range.clone()),
                    face: Arc::clone(&run.face),
                    size,
                    letter_spacing: mixed::micrometres(cells.spacing, dpi),
                    ascent: size,
                    descent: 0.0,
                }
            }
            None => {
                let size = run.size as f32 * frame.scale;
                Span {
                    text: utf16.range(range.clone()),
                    face: Arc::clone(&run.face),
                    size,
                    letter_spacing: run.letter_spacing as f32,
                    // Read from the shaped runs below; parley's fallback
                    // metrics until then.
                    ascent: size * 0.8,
                    descent: size * 0.2,
                }
            }
        })
        .collect();
    let boxes = if cells.iter().any(Option::is_some) {
        let spans: Vec<(Range<usize>, Option<Cells>)> =
            ranges.iter().cloned().zip(cells.iter().copied()).collect();
        Boxes::new(
            text,
            &spans,
            mixed::Cut {
                width: frame.wrap.then_some(frame.width),
                dpi,
            },
        )
    } else {
        None
    };
    // parley shapes a box's U+FFFC, and the empty text of a paragraph in the
    // bitmap face, in the story's first outline face: it has no other, and
    // the box's own advance and the span's metrics stand in for what it
    // would read of that face.
    let outline = runs
        .iter()
        .find(|run| !run.bitmap)
        .and_then(|run| faces.get(&run.face));
    let laid: &str = boxes.as_ref().map_or(text, |boxes| boxes.text.as_str());

    let mut builder = layouts.ranged_builder(fonts, laid, 1.0, false);
    let (overflow_wrap, wrap_mode) = if frame.wrap {
        (OverflowWrap::Anywhere, TextWrapMode::Wrap)
    } else {
        (OverflowWrap::Normal, TextWrapMode::NoWrap)
    };
    builder.push_default(StyleProperty::OverflowWrap(overflow_wrap));
    builder.push_default(StyleProperty::TextWrapMode(wrap_mode));
    for (index, span) in spans.iter().enumerate() {
        // Every outline face was registered before the paragraph was laid
        // out. A box takes no letter spacing: its cells hold theirs.
        let (face, letter_spacing) = match cells[index] {
            Some(_) => (outline, 0.0),
            None => (faces.get(&span.face), span.letter_spacing),
        };
        let Some(face) = face else {
            continue;
        };
        let range = match &boxes {
            Some(boxes) => boxes.span_range(index, &ranges[index]),
            None => span.text.bytes(),
        };
        let properties = [
            StyleProperty::Brush(index as u32),
            StyleProperty::FontFamily(FontFamily::named(&face.family)),
            StyleProperty::FontSize(span.size),
            // The face's own attributes, so that parley takes it as it is.
            // Italic is not asked of parley: E4-12 slants a run set italic
            // in a face whose style is normal, as v5 does.
            StyleProperty::FontWeight(face.weight),
            StyleProperty::FontStyle(face.style),
            StyleProperty::FontWidth(face.width),
            StyleProperty::LetterSpacing(letter_spacing),
        ];
        for property in properties {
            if index == 0 {
                builder.push_default(property);
            } else if !range.is_empty() {
                builder.push(property, range.clone());
            }
        }
    }
    if let Some(boxes) = &boxes {
        for (id, piece) in boxes.boxes.iter().enumerate() {
            builder.push_inline_box(InlineBox {
                id: id as u64,
                index: piece.laid,
                width: mixed::micrometres(piece.width, dpi),
                // A line's height and baseline are v5's, from its spans
                // (`vertical_metrics`), not parley's: a box needs no height.
                height: 0.0,
                baseline: None,
                vertical_align: VerticalAlign::BASELINE,
            });
        }
        if let Some(direction) = boxes.direction {
            builder.set_base_direction(direction);
            builder.set_line_break_override(Some(mixed::MARKED));
        } else if boxes.joined {
            builder.set_line_break_override(Some(mixed::JOINED));
        }
    }
    let mut layout = builder.build(laid);

    // A justified line's word spacing is its separators' advance less their
    // advance unjustified, so the lines are broken unjustified first; the
    // alignment changes no break.
    let natural = (paragraph.align == Align::Justify).then(|| {
        layout.set_alignment(Alignment::Left, AlignmentOptions::default());
        layout.break_all_lines(Some(frame.width));
        layout
            .lines()
            .flat_map(|line| {
                line.runs()
                    .flat_map(|run| run.visual_clusters().map(|cluster| cluster.advance()))
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<f32>>()
    });
    layout.set_alignment(
        match paragraph.align {
            Align::Left => Alignment::Left,
            Align::Center => Alignment::Center,
            Align::Right => Alignment::Right,
            Align::Justify => Alignment::Justify,
        },
        AlignmentOptions::default(),
    );
    // Unwrapped lines are still aligned in the box: they break only at
    // forced breaks, and one wider than the box starts at its left edge, as
    // CSS starts an overflowing line.
    layout.break_all_lines(Some(frame.width));

    // The root style is the first span's, whose metrics an empty paragraph
    // takes; each span then takes the metrics of the first run it is seen
    // in, line by line in visual order. A span in the bitmap face keeps its
    // cells' height.
    if let (Some(metrics), Some(span)) = (
        layout.root_span_metrics(),
        spans
            .first_mut()
            .filter(|_| cells.first().is_some_and(Option::is_none)),
    ) {
        span.ascent = metrics.ascent;
        span.descent = metrics.descent;
    }
    let mut seen: Vec<bool> = cells.iter().map(Option::is_some).collect();
    for line in layout.lines() {
        for run in line.runs() {
            let run_metrics = run.font_metrics();
            for cluster in run.visual_clusters() {
                let span = cluster.style().brush as usize;
                if let Some(seen) = seen.get_mut(span).filter(|seen| !**seen) {
                    *seen = true;
                    spans[span].ascent = run_metrics.ascent;
                    spans[span].descent = run_metrics.descent;
                }
            }
        }
    }
    Built {
        layout,
        spans,
        natural,
        boxes: boxes.map(|boxes| (boxes, dpi)),
    }
}

/// The fit of `built` as [`read`] would give it ([`Fit::of`]), without
/// reading its clusters and glyphs back.
pub(super) fn measure(built: &Built, paragraph: &Paragraph<'_>) -> Fit {
    let mut fit = Fit::empty(0.0);
    let mut top = 0.0f32;
    let mut lines = 0usize;
    // The spans of each line's clusters, as `read` takes them.
    let mut used: Vec<u32> = Vec::new();
    for line in built.layout.lines() {
        let metrics = line.metrics();
        let hang = built.boxes.as_ref().map_or(0.0, |(boxes, dpi)| {
            boxes.hang(line.runs().map(|run| run.text_range()), *dpi)
        });
        fit.widest = fit
            .widest
            .max(metrics.advance - metrics.hanging_advance - hang);
        used.clear();
        for run in line.runs() {
            for cluster in run.visual_clusters() {
                match built
                    .boxes
                    .as_ref()
                    .map(|(boxes, _)| boxes.cluster(cluster.text_range()))
                {
                    None | Some(mixed::Cluster::Text(_)) => used.push(cluster.style().brush),
                    Some(mixed::Cluster::Added) => {}
                    Some(mixed::Cluster::Box(index)) => {
                        let boxes = &built.boxes.as_ref().expect("boxes").0;
                        used.extend(
                            boxes.boxes[index]
                                .characters
                                .iter()
                                .map(|character| character.span),
                        );
                    }
                }
            }
        }
        let (height, baseline, size) = if used.is_empty() {
            vertical_metrics(&built.spans, [0].into_iter(), paragraph.line_height)
        } else {
            vertical_metrics(&built.spans, used.iter().copied(), paragraph.line_height)
        };
        fit.add_line(lines, top, height, size, top + baseline);
        top += height;
        lines += 1;
    }
    if lines == 0 {
        let (height, baseline, size) =
            vertical_metrics(&built.spans, [0].into_iter(), paragraph.line_height);
        fit.add_line(0, 0.0, height, size, baseline);
        top = height;
    }
    fit.height = top;
    fit
}

/// Reads `built`, the layout of `paragraph` in `frame`, back into its lines,
/// clusters and glyphs.
pub(super) fn read(
    built: Built,
    paragraph: &Paragraph<'_>,
    faces: &Faces,
    frame: Frame,
) -> ParagraphLayout {
    let Built {
        layout,
        spans,
        natural,
        boxes,
    } = built;
    let text: &str = &paragraph.text;
    let utf16 = Utf16::new(text);
    let mut out = ParagraphLayout {
        spans: Vec::new(),
        lines: Vec::with_capacity(layout.len().max(1)),
        clusters: Vec::new(),
        glyphs: Vec::new(),
        glyph_runs: Vec::new(),
        align: paragraph.align,
        height: 0.0,
    };
    let mut natural_index = 0;
    let mut top = 0.0f32;
    for line in layout.lines() {
        let metrics = line.metrics();
        let cluster_start = out.clusters.len() as u32;
        let glyph_start = out.glyphs.len() as u32;
        let glyph_run_start = out.glyph_runs.len() as u32;
        // The white space that ends the line's last box hangs past the line
        // (`mixed.rs`): the line is aligned as if it were not there, which
        // parley does not know.
        let hang = boxes.as_ref().map_or(0.0, |(boxes, dpi)| {
            boxes.hang(line.runs().map(|run| run.text_range()), *dpi)
        });
        let Hung { shift, spread } = Hung::of(&line, paragraph.align, hang);
        let mut x = metrics.offset + metrics.inline_min_coord + shift;
        let line_x = x;
        let mut word_spacing = 0.0f32;
        // Where the glyphs of the clusters from each index on move right,
        // past the word separators that `spread` widens.
        let mut steps: Vec<(u32, f32)> = Vec::new();
        // The clusters, in visual order, and the cluster of each glyph:
        // [`DROPPED`] for a word joiner's or a mark's, which is left out.
        let mut owners: Vec<u32> = Vec::new();
        let mut kept = 0u32;
        // Where the box before ends, in dots, while the clusters are a box's.
        let mut box_end: Option<i64> = None;
        // The glyphs of the word joiners and marks just read, left to right,
        // which the next cluster may take.
        let mut pending: Option<Carried> = None;
        for run in line.runs() {
            for cluster in run.visual_clusters() {
                let span = cluster.style().brush;
                let index = out.clusters.len() as u32;
                let first_glyph = glyph_start + kept;
                let range = match boxes
                    .as_ref()
                    .map(|(boxes, _)| boxes.cluster(cluster.text_range()))
                {
                    None => cluster.text_range(),
                    Some(mixed::Cluster::Text(range)) => range,
                    Some(mixed::Cluster::Added) => {
                        // Shaped into the character before it, as a ligature
                        // of two clusters sharing its advance, a word joiner
                        // or a mark gives its share back to that
                        // character's cluster; after a box, the cluster
                        // after the box takes it.
                        if box_end.is_none()
                            && let Some(before) = out.clusters[cluster_start as usize..].last_mut()
                        {
                            before.advance += cluster.advance();
                        }
                        let first = owners.len();
                        let mut missing = false;
                        for glyph in cluster.glyphs() {
                            missing |= glyph.id == 0;
                            owners.push(DROPPED);
                        }
                        // A face without the joiner, and without a space
                        // to stand for it, shapes it into the character
                        // beside it: the joiner's cluster starts the
                        // ligature and holds its glyphs, the character's
                        // continues it without any. The character takes
                        // them, the cluster before this one right to left,
                        // the next one left to right.
                        if owners.len() > first {
                            let carried = Carried {
                                owners: first..owners.len(),
                                missing,
                            };
                            let before = out.clusters.len() as u32;
                            match out.clusters[cluster_start as usize..]
                                .last_mut()
                                .filter(|before| cluster.is_rtl() && continues(before))
                            {
                                Some(before_cluster) => {
                                    kept += carried.take(before_cluster, before - 1, &mut owners);
                                }
                                None => {
                                    pending = Some(match pending.take() {
                                        Some(pending) => Carried {
                                            owners: pending.owners.start..carried.owners.end,
                                            missing: pending.missing || carried.missing,
                                        },
                                        None => carried,
                                    });
                                }
                            }
                        }
                        natural_index += usize::from(natural.is_some());
                        x += cluster.advance();
                        continue;
                    }
                    Some(mixed::Cluster::Box(piece)) => {
                        // The glyphs of the joiners before a box are their
                        // own, left out.
                        pending = None;
                        let (boxes, dpi) = boxes.as_ref().expect("boxes");
                        let start = box_end.unwrap_or_else(|| {
                            // The box's left edge on the nearest dot; the
                            // cluster before it ends there, its glyphs
                            // where parley placed them, so that the line's
                            // clusters still tile it.
                            let start = dots(x, *dpi);
                            if let Some(before) = out.clusters[cluster_start as usize..].last_mut()
                            {
                                before.advance += mixed::micrometres(start, *dpi) - x;
                            }
                            start
                        });
                        box_end = Some(box_clusters(
                            &mut out.clusters,
                            &boxes.boxes[piece],
                            start,
                            *dpi,
                            BoxContext {
                                text,
                                utf16: &utf16,
                                glyphs: first_glyph,
                                soft_wrap: cluster.is_soft_line_break(),
                            },
                        ));
                        natural_index += usize::from(natural.is_some());
                        x += cluster.advance();
                        continue;
                    }
                };
                // After a box, the cluster starts where the box's last cell
                // ends and ends where parley ends it.
                let at = box_end
                    .take()
                    .zip(boxes.as_ref())
                    .map_or(x, |(end, (_, dpi))| mixed::micrometres(end, *dpi));
                let mut missing = false;
                // The glyphs of the joiners before it, if the face shaped
                // them into this character.
                let carried = pending.take().filter(|_| {
                    cluster.glyphs().next().is_none() && cluster.is_ligature_continuation()
                });
                if let Some(carried) = &carried {
                    missing = carried.missing;
                    kept += carried.assign(index, &mut owners);
                }
                for glyph in cluster.glyphs() {
                    missing |= glyph.id == 0;
                    owners.push(index);
                    kept += 1;
                }
                // A control character, such as a tab, which the face draws
                // as its `.notdef`, is drawn as nothing, by the scene as by
                // the canvas: it is not missing from the face.
                let control = text
                    .get(range.clone())
                    .is_some_and(|text| !text.is_empty() && text.chars().all(char::is_control));
                let missing = missing && !control;
                let mut flags = ClusterFlags::default();
                for (on, flag) in [
                    (cluster.is_rtl(), ClusterFlags::RTL),
                    (cluster.is_space_or_nbsp(), ClusterFlags::SPACE),
                    (cluster.is_word_boundary(), ClusterFlags::WORD_START),
                    (cluster.is_soft_line_break(), ClusterFlags::SOFT_WRAP),
                    (
                        cluster.is_ligature_continuation() && carried.is_none(),
                        ClusterFlags::LIGATURE_CONTINUATION,
                    ),
                    (missing, ClusterFlags::MISSING),
                    (control, ClusterFlags::CONTROL),
                ] {
                    if on {
                        flags = flags.union(flag);
                    }
                }
                let mut advance = cluster.advance();
                if spread > 0.0 && flags.contains(ClusterFlags::SPACE) {
                    advance += spread;
                    let total = steps.last().map_or(0.0, |(_, total)| *total) + spread;
                    steps.push((index + 1, total));
                }
                if let Some(natural) = &natural {
                    if let Some(unjustified) = natural
                        .get(natural_index)
                        .filter(|_| flags.contains(ClusterFlags::SPACE))
                    {
                        word_spacing = word_spacing.max(advance - unjustified);
                    }
                    natural_index += 1;
                }
                out.clusters.push(Cluster {
                    text: utf16.range(range),
                    x: at,
                    advance: advance + x - at,
                    span,
                    glyphs: first_glyph..glyph_start + kept,
                    flags,
                });
                x += advance;
            }
        }
        let width = x - line_x - metrics.hanging_advance - hang;

        // The glyphs, placed by parley; each line's glyph runs yield them in
        // the clusters' visual order.
        let mut glyph_index = 0usize;
        let mut step = 0usize;
        let mut moved = shift;
        for item in line.items() {
            let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                continue;
            };
            let first = out.glyphs.len() as u32;
            let parley_baseline = glyph_run.baseline();
            for glyph in glyph_run.positioned_glyphs() {
                let cluster = owners.get(glyph_index).copied().unwrap_or(cluster_start);
                glyph_index += 1;
                if cluster == DROPPED {
                    continue;
                }
                while let Some((_, total)) = steps.get(step).filter(|(from, _)| *from <= cluster) {
                    moved = shift + total;
                    step += 1;
                }
                out.glyphs.push(Glyph {
                    id: glyph.id,
                    x: glyph.x + moved,
                    // Moved to the line's baseline below.
                    y: glyph.y - parley_baseline,
                    cluster,
                });
            }
            if out.glyphs.len() as u32 == first && boxes.is_some() {
                // A run of word joiners or marks alone.
                continue;
            }
            out.glyph_runs.push(GlyphRun {
                span: glyph_run.style().brush,
                glyphs: first..out.glyphs.len() as u32,
            });
        }
        debug_assert_eq!(glyph_index, owners.len());

        let range = match &boxes {
            Some((boxes, _)) => boxes.paragraph_range(line.text_range()),
            None => line.text_range(),
        };
        let end = match line.break_reason() {
            BreakReason::None => LineEnd::Paragraph,
            BreakReason::Explicit => LineEnd::Break,
            BreakReason::Regular | BreakReason::Emergency => {
                soft_hyphen_end(text, &range, &out, cluster_start, &spans, faces)
                    .unwrap_or(LineEnd::Wrap)
            }
        };
        let (height, baseline, _) = if out.clusters.len() as u32 == cluster_start {
            vertical_metrics(&spans, [0].into_iter(), paragraph.line_height)
        } else {
            vertical_metrics(
                &spans,
                out.clusters[cluster_start as usize..]
                    .iter()
                    .map(|c| c.span),
                paragraph.line_height,
            )
        };
        for glyph in &mut out.glyphs[glyph_start as usize..] {
            glyph.y += top + baseline;
        }
        out.lines.push(Line {
            text: utf16.range(range),
            clusters: cluster_start..out.clusters.len() as u32,
            glyph_runs: glyph_run_start..out.glyph_runs.len() as u32,
            top,
            height,
            baseline: top + baseline,
            x: line_x,
            width,
            natural_width: metrics.advance - metrics.hanging_advance - hang,
            word_spacing,
            end,
        });
        top += height;
    }
    if out.lines.is_empty() {
        // An empty paragraph, if parley gives it no line: one line for the
        // caret, in the root span's face (the span of the line feed).
        let (height, baseline, _) =
            vertical_metrics(&spans, [0].into_iter(), paragraph.line_height);
        let x = match paragraph.align {
            Align::Left | Align::Justify => 0.0,
            Align::Center => frame.width / 2.0,
            Align::Right => frame.width,
        };
        out.lines.push(Line {
            text: TextRange::default(),
            clusters: 0..0,
            glyph_runs: 0..0,
            top: 0.0,
            height,
            baseline,
            x,
            width: 0.0,
            natural_width: 0.0,
            word_spacing: 0.0,
            end: LineEnd::Paragraph,
        });
        top = height;
    }
    out.height = top;
    out.spans = spans;
    out
}

/// The owner of the glyph of a word joiner or a mark, which is left out.
const DROPPED: u32 = u32::MAX;

/// How a line whose last box ends with white space moves, so that it is
/// aligned as if that white space hung past it.
struct Hung {
    /// How far the whole line moves right, in micrometres: the free space
    /// the white space leaves, or half of it, in a line set right or
    /// centred.
    shift: f32,
    /// How much wider each word separator becomes in a justified line, in
    /// micrometres: that free space shared among them.
    spread: f32,
}

impl Hung {
    /// How `line`, set `align`, moves, `hang` micrometres of white space
    /// ending its last box.
    fn of(line: &parley::Line<'_, u32>, align: Align, hang: f32) -> Self {
        let none = Self {
            shift: 0.0,
            spread: 0.0,
        };
        if hang <= 0.0 || align == Align::Left {
            return none;
        }
        // The free space parley aligns the line in, and what the white
        // space adds to it; parley does not align a line without free space.
        let metrics = line.metrics();
        let free = metrics.inline_max_coord - metrics.inline_min_coord - metrics.advance
            + metrics.hanging_advance;
        let extra = (free + hang).max(0.0) - free.max(0.0);
        match align {
            Align::Left => none,
            Align::Right => Self {
                shift: extra,
                spread: 0.0,
            },
            Align::Center => Self {
                shift: extra / 2.0,
                spread: 0.0,
            },
            // parley justifies a line that wraps, at its word separators,
            // which are its spaces: a box holds none.
            Align::Justify => {
                if !matches!(
                    line.break_reason(),
                    BreakReason::Regular | BreakReason::Emergency
                ) {
                    return none;
                }
                let separators = line
                    .runs()
                    .flat_map(|run| {
                        run.visual_clusters()
                            .map(|cluster| cluster.is_space_or_nbsp())
                    })
                    .filter(|space| *space)
                    .count();
                if separators == 0 {
                    return none;
                }
                Self {
                    shift: 0.0,
                    spread: extra / separators as f32,
                }
            }
        }
    }
}

/// The glyphs of word joiners and marks, which the character a face shaped
/// them into takes.
struct Carried {
    /// Their places among the line's owners of glyphs, [`DROPPED`] until a
    /// cluster takes them.
    owners: Range<usize>,
    /// Whether one is the face's `.notdef`.
    missing: bool,
}

impl Carried {
    /// Gives the glyphs to the cluster at `index`; gives how many.
    fn assign(&self, index: u32, owners: &mut [u32]) -> u32 {
        owners[self.owners.clone()].fill(index);
        self.owners.len() as u32
    }

    /// Gives the glyphs to `cluster`, at `index`, the line's last cluster,
    /// which continued their ligature and now holds them; gives how many.
    fn take(&self, cluster: &mut Cluster, index: u32, owners: &mut [u32]) -> u32 {
        let count = self.assign(index, owners);
        cluster.glyphs.end += count;
        cluster.flags = cluster.flags.without(ClusterFlags::LIGATURE_CONTINUATION);
        if self.missing {
            cluster.flags = cluster.flags.union(ClusterFlags::MISSING);
        }
        count
    }
}

/// Whether `cluster` continues a ligature without a glyph of its own.
fn continues(cluster: &Cluster) -> bool {
    cluster.glyphs.is_empty() && cluster.flags.contains(ClusterFlags::LIGATURE_CONTINUATION)
}

/// `micrometres` from the content box's left edge, rounded to its nearest
/// dot at `dpi`.
#[allow(clippy::cast_possible_truncation)]
fn dots(micrometres: f32, dpi: u16) -> i64 {
    (f64::from(micrometres) * f64::from(dpi) / 25_400.0).round() as i64
}

/// What [`box_clusters`] reads of the paragraph.
struct BoxContext<'a> {
    /// The paragraph's text.
    text: &'a str,
    utf16: &'a Utf16,
    /// The index the next glyph would have: a box draws none.
    glyphs: u32,
    /// Whether the line wraps after the box.
    soft_wrap: bool,
}

/// Pushes one cluster for each character of `piece`, the first at `start`
/// dots, each after the one before by its advance in whole dots; gives
/// where the last one ends, in dots.
fn box_clusters(
    clusters: &mut Vec<Cluster>,
    piece: &mixed::BitmapBox,
    start: i64,
    dpi: u16,
    context: BoxContext<'_>,
) -> i64 {
    let mut pen = start;
    let last = piece.characters.len().saturating_sub(1);
    for (at, character) in piece.characters.iter().enumerate() {
        let space = character.character.is_whitespace();
        let after_space = context.text[..character.range.start]
            .chars()
            .next_back()
            .is_none_or(char::is_whitespace);
        let mut flags = ClusterFlags::default();
        for (on, flag) in [
            (
                matches!(character.character, ' ' | '\u{A0}'),
                ClusterFlags::SPACE,
            ),
            (!space && after_space, ClusterFlags::WORD_START),
            (context.soft_wrap && at == last, ClusterFlags::SOFT_WRAP),
            // Outside ASCII, a character takes its cell and draws nothing.
            (!character.character.is_ascii(), ClusterFlags::MISSING),
        ] {
            if on {
                flags = flags.union(flag);
            }
        }
        clusters.push(Cluster {
            text: context.utf16.range(character.range.clone()),
            x: mixed::micrometres(pen, dpi),
            advance: mixed::micrometres(character.advance, dpi),
            span: character.span,
            glyphs: context.glyphs..context.glyphs,
            flags,
        });
        pen = pen.saturating_add(character.advance);
    }
    pen
}

/// A line that wraps after a soft hyphen: the hyphen the line's last
/// cluster, the soft hyphen, draws (its face's U+2010, else U+002D, else
/// none; the fork's breaker gives it as the cluster's glyph).
fn soft_hyphen_end(
    text: &str,
    range: &Range<usize>,
    out: &ParagraphLayout,
    cluster_start: u32,
    spans: &[Span],
    faces: &Faces,
) -> Option<LineEnd> {
    if !text[range.clone()].ends_with('\u{AD}') {
        return None;
    }
    let shy = range.end - '\u{AD}'.len_utf8();
    let cluster = out.clusters[cluster_start as usize..]
        .iter()
        .find(|cluster| cluster.text.bytes().contains(&shy))?;
    let face = faces.get(&spans.get(cluster.span as usize)?.face)?;
    let drawn = out
        .glyphs
        .get(cluster.glyphs.start as usize..cluster.glyphs.end as usize);
    let hyphen = match face.hyphen_glyph {
        Some(glyph) if drawn.is_some_and(|glyphs| glyphs.iter().any(|g| g.id == glyph)) => {
            face.hyphen
        }
        _ => Hyphen::None,
    };
    Some(LineEnd::SoftHyphen(hyphen))
}

/// The height of a line whose clusters are of `used` spans, its baseline
/// below its top, and its largest size, as v5 lays out a line
/// (`v5/render/runs.rs`): with a line height, the largest size times it,
/// with the tallest ascent plus descent centred in it as CSS centres them
/// (half-leading); without, the v4 layout, the largest size, with the
/// baseline at its bottom.
fn vertical_metrics(
    spans: &[Span],
    used: impl Iterator<Item = u32> + Clone,
    line_height: Option<i64>,
) -> (f32, f32, f32) {
    let size = largest_size(spans, used.clone());
    let (mut ascent, mut descent) = (0.0f32, 0.0f32);
    for span in used.filter_map(|span| spans.get(span as usize)) {
        ascent = ascent.max(span.ascent);
        descent = descent.max(span.descent);
    }
    match line_height {
        Some(permille) => {
            let height = size * (permille as f32 / 1000.0);
            (height, (height - ascent - descent) / 2.0 + ascent, size)
        }
        None => (size, size, size),
    }
}

/// The largest size of the `used` spans.
fn largest_size(spans: &[Span], used: impl Iterator<Item = u32>) -> f32 {
    used.filter_map(|span| spans.get(span as usize))
        .fold(0.0f32, |size, span| size.max(span.size))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{Fit, Frame, build, measure, read};
    use crate::layout::{FontSources, LayoutRequest, TextEngine, story};
    use crate::model::{Font, Story};
    use crate::store::{ResourceStore, sha256_hex};

    const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/layout");

    /// S2's frame as a v6 story, its `font` 0 and 1 being `f0` and `f1`.
    fn s2_story(frame: &Value) -> Story {
        let copy = |from: &Value, keys: &[&str]| {
            let mut to = json!({});
            for &key in keys {
                if let Some(value) = from.get(key) {
                    to[key] = match value.as_u64() {
                        Some(index) if key == "font" => json!(format!("f{index}")),
                        _ => value.clone(),
                    };
                }
            }
            to
        };
        let mut story = json!({
            "id": "story",
            "text": frame["text"],
            "defaults": copy(
                &frame["defaults"],
                &["font", "size", "align", "lineHeight", "letterSpacing", "italic", "underline"],
            ),
        });
        let runs: Vec<Value> = frame["runs"]
            .as_array()
            .expect("runs")
            .iter()
            .map(|run| {
                let mut out = copy(
                    run,
                    &["font", "size", "italic", "underline", "letterSpacing"],
                );
                out["text"] = run["text"].clone();
                out
            })
            .collect();
        if !runs.is_empty() {
            story["runs"] = json!(runs);
        }
        let paragraphs: Vec<Value> = frame["paragraphs"]
            .as_array()
            .expect("paragraphs")
            .iter()
            .map(|settings| copy(settings, &["align", "lineHeight"]))
            .collect();
        if !paragraphs.is_empty() {
            story["paragraphs"] = json!(paragraphs);
        }
        serde_json::from_value(story).expect("a story")
    }

    /// What a shrink-to-fit search measures of a paragraph is what its layout
    /// read back gives, bit for bit, wrapped and unwrapped, at two scales, on
    /// each of S2's 200 frames: the search's scale is the scale whose layout
    /// the frame then shows.
    #[test]
    fn measure_gives_what_the_layout_read_back_gives() {
        let mut store = ResourceStore::new();
        let mut fonts: Vec<Font> = Vec::new();
        for (index, file) in ["dejavu-sans-400.ttf", "dejavu-sans-700.ttf"]
            .iter()
            .enumerate()
        {
            let bytes = std::fs::read(format!("{FIXTURES}/fonts/{file}")).expect("a face");
            let sha256 = sha256_hex(&bytes);
            store
                .put(&sha256, "font/ttf", bytes)
                .expect("the store takes the face");
            fonts.push(
                serde_json::from_value(json!({
                    "id": format!("f{index}"), "family": "DejaVu Sans",
                    "weight": if index == 0 { 400 } else { 700 }, "style": "normal",
                    "source": { "resource": sha256 },
                }))
                .expect("a font"),
            );
        }
        let frames: Vec<Value> = serde_json::from_str(
            &std::fs::read_to_string(format!("{FIXTURES}/s2/frames-200.json")).expect("S2"),
        )
        .expect("JSON");
        assert_eq!(frames.len(), 200);
        let mut engine = TextEngine::new();
        let (mut paragraphs, mut hanging, mut leading, mut several) = (0, 0, 0, 0);
        for frame in &frames {
            let story = s2_story(frame);
            let width = frame["width"].as_f64().expect("width") as f32;
            for wrap in [true, false] {
                for scale in [1.0, 0.437] {
                    let request = LayoutRequest {
                        story: &story,
                        fonts: &fonts,
                        sources: FontSources {
                            store: Some(&store),
                            resources: &[],
                        },
                        width,
                        wrap,
                        scale,
                    };
                    let runs = engine.prepare(&request, false).expect("the story's runs");
                    let frame_of = Frame {
                        width,
                        wrap,
                        scale,
                        dpi: None,
                    };
                    for paragraph in story::paragraphs(&story, &runs) {
                        let built = build(
                            &mut engine.layouts,
                            &mut engine.fonts,
                            &engine.faces,
                            &paragraph,
                            &runs,
                            frame_of,
                        );
                        hanging += usize::from(
                            built
                                .layout
                                .lines()
                                .any(|line| line.metrics().hanging_advance > 0.0),
                        );
                        let measured = measure(&built, &paragraph);
                        let read_back = Fit::of(&read(built, &paragraph, &engine.faces, frame_of));
                        let name = frame["name"].as_str().expect("a name");
                        let bits = |fit: Fit| {
                            [
                                fit.widest,
                                fit.height,
                                fit.lead,
                                fit.text_bottom,
                                fit.baseline,
                                fit.later_baseline,
                            ]
                            .map(f32::to_bits)
                        };
                        assert_eq!(
                            bits(measured),
                            bits(read_back),
                            "{name}, wrap {wrap}, scale {scale}: {measured:?} against {read_back:?}"
                        );
                        paragraphs += 1;
                        leading += usize::from(measured.lead != 0.0);
                        several += usize::from(measured.later_baseline > 0.0);
                    }
                }
            }
        }
        // Wrapped lines that end in spaces, which hang past the box and which
        // neither counts in the line's width, are among them.
        assert!(hanging > 100, "{hanging} paragraphs with a hanging line");
        assert!(paragraphs >= 800, "{paragraphs} paragraphs");
        // Paragraphs with a line height, whose text lies inside its line box,
        // and paragraphs of several lines are among them too.
        assert!(leading > 100, "{leading} paragraphs with a line height");
        assert!(several > 100, "{several} paragraphs of several lines");
    }
}
