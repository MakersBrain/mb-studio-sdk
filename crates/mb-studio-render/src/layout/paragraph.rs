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

use std::ops::Range;
use std::sync::Arc;

use parley::{
    Alignment, AlignmentOptions, BreakReason, FontContext, FontFamily, Layout, LayoutContext,
    OverflowWrap, PositionedLayoutItem, StyleProperty, TextWrapMode,
};

use super::fonts::Faces;
use super::story::{Paragraph, ResolvedRun};
use super::types::{
    Align, Cluster, ClusterFlags, Glyph, GlyphRun, Hyphen, Line, LineEnd, ParagraphLayout, Span,
    TextOffset, TextRange,
};

/// What a story's paragraphs share in a layout: the box's width and whether
/// lines wrap in it, and the scale of the sizes.
#[derive(Debug, Clone, Copy)]
pub(super) struct Frame {
    /// Micrometres.
    pub(super) width: f32,
    pub(super) wrap: bool,
    pub(super) scale: f32,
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
    let mut spans: Vec<Span> = runs[paragraph.runs.clone()]
        .iter()
        .map(|run| {
            let within = run.within(&paragraph.range);
            let size = run.size as f32 * frame.scale;
            Span {
                text: utf16.range(
                    within.start - paragraph.range.start..within.end - paragraph.range.start,
                ),
                face: Arc::clone(&run.face),
                size,
                letter_spacing: run.letter_spacing as f32,
                // Read from the shaped runs below; parley's fallback metrics
                // until then.
                ascent: size * 0.8,
                descent: size * 0.2,
            }
        })
        .collect();

    let mut builder = layouts.ranged_builder(fonts, text, 1.0, false);
    let (overflow_wrap, wrap_mode) = if frame.wrap {
        (OverflowWrap::Anywhere, TextWrapMode::Wrap)
    } else {
        (OverflowWrap::Normal, TextWrapMode::NoWrap)
    };
    builder.push_default(StyleProperty::OverflowWrap(overflow_wrap));
    builder.push_default(StyleProperty::TextWrapMode(wrap_mode));
    for (index, span) in spans.iter().enumerate() {
        // Every face was registered before the paragraph was laid out.
        let Some(face) = faces.get(&span.face) else {
            continue;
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
            StyleProperty::LetterSpacing(span.letter_spacing),
        ];
        for property in properties {
            if index == 0 {
                builder.push_default(property);
            } else if !span.text.bytes().is_empty() {
                builder.push(property, span.text.bytes());
            }
        }
    }
    let mut layout = builder.build(text);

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
    // in, line by line in visual order.
    if let (Some(metrics), Some(span)) = (layout.root_span_metrics(), spans.first_mut()) {
        span.ascent = metrics.ascent;
        span.descent = metrics.descent;
    }
    let mut seen = vec![false; spans.len()];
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
        fit.widest = fit.widest.max(metrics.advance - metrics.hanging_advance);
        used.clear();
        for run in line.runs() {
            used.extend(run.visual_clusters().map(|cluster| cluster.style().brush));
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
        let mut x = metrics.offset + metrics.inline_min_coord;
        let line_x = x;
        let mut word_spacing = 0.0f32;
        // The clusters, in visual order, and the cluster of each glyph.
        let mut owners: Vec<u32> = Vec::new();
        for run in line.runs() {
            for cluster in run.visual_clusters() {
                let span = cluster.style().brush;
                let index = out.clusters.len() as u32;
                let first_glyph = glyph_start + owners.len() as u32;
                let mut missing = false;
                for glyph in cluster.glyphs() {
                    missing |= glyph.id == 0;
                    owners.push(index);
                }
                // A control character, such as a tab, which the face draws
                // as its `.notdef`, is drawn as nothing, by the scene as by
                // the canvas: it is not missing from the face.
                let control = text
                    .get(cluster.text_range())
                    .is_some_and(|text| !text.is_empty() && text.chars().all(char::is_control));
                let missing = missing && !control;
                let mut flags = ClusterFlags::default();
                for (on, flag) in [
                    (cluster.is_rtl(), ClusterFlags::RTL),
                    (cluster.is_space_or_nbsp(), ClusterFlags::SPACE),
                    (cluster.is_word_boundary(), ClusterFlags::WORD_START),
                    (cluster.is_soft_line_break(), ClusterFlags::SOFT_WRAP),
                    (
                        cluster.is_ligature_continuation(),
                        ClusterFlags::LIGATURE_CONTINUATION,
                    ),
                    (missing, ClusterFlags::MISSING),
                    (control, ClusterFlags::CONTROL),
                ] {
                    if on {
                        flags = flags.union(flag);
                    }
                }
                let advance = cluster.advance();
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
                    text: utf16.range(cluster.text_range()),
                    x,
                    advance,
                    span,
                    glyphs: first_glyph..glyph_start + owners.len() as u32,
                    flags,
                });
                x += advance;
            }
        }
        let width = x - line_x - metrics.hanging_advance;

        // The glyphs, placed by parley; each line's glyph runs yield them in
        // the clusters' visual order.
        let mut glyph_index = 0usize;
        for item in line.items() {
            let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                continue;
            };
            let first = out.glyphs.len() as u32;
            let parley_baseline = glyph_run.baseline();
            for glyph in glyph_run.positioned_glyphs() {
                let cluster = owners.get(glyph_index).copied().unwrap_or(cluster_start);
                glyph_index += 1;
                out.glyphs.push(Glyph {
                    id: glyph.id,
                    x: glyph.x,
                    // Moved to the line's baseline below.
                    y: glyph.y - parley_baseline,
                    cluster,
                });
            }
            out.glyph_runs.push(GlyphRun {
                span: glyph_run.style().brush,
                glyphs: first..out.glyphs.len() as u32,
            });
        }
        debug_assert_eq!(glyph_index, owners.len());

        let range = line.text_range();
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
            natural_width: metrics.advance - metrics.hanging_advance,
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
                    let runs = engine.prepare(&request).expect("the story's runs");
                    let frame_of = Frame { width, wrap, scale };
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
