// SPDX-License-Identifier: AGPL-3.0-or-later
//! The soft hyphen fixes that the MakersBrain fork of parley carries (story
//! E4-01): linebender/parley#999, with which a line that breaks at a soft
//! hyphen draws a hyphen and counts its width, and the fork's one-line fix on
//! top of it, which keeps that line in its box when the soft hyphen is the
//! line's first break opportunity and overflow-wrap allows emergency breaks.
//!
//! Both tests fail with crates.io's parley 0.14.0, which draws nothing at a
//! soft hyphen, so they fail without the workspace's `[patch.crates-io]`; the
//! corpus test also fails with #999 alone. The crate archive, which resolves
//! crates.io's parley, leaves this file out (`exclude` in `Cargo.toml`).
//!
//! The text is laid out as spike S2's parley engine lays it out: one layout per
//! paragraph, sizes in micrometres, no quantisation, overflow-wrap `anywhere`,
//! with DejaVu Sans 400 and 700 (`tests/soft_hyphen/README.md`).
use parley::fontique::{Blob, Collection, CollectionOptions, SourceCache};
use parley::{
    FontContext, FontFamily, FontStyle, FontWeight, Layout, LayoutContext, OverflowWrap,
    PositionedLayoutItem, StyleProperty,
};
use serde_json::Value;
use std::sync::Arc;

const SHY: char = '\u{00AD}';
const FAMILY: &str = "DejaVu Sans";
/// Micrometres, as S2 checked: positions are `f32` micrometres in boxes of
/// millimetres.
const TOLERANCE: f32 = 0.5;
/// DejaVu Sans 400 and 700, by the frames' `font` index.
const WEIGHTS: [f32; 2] = [400.0, 700.0];

/// One run of a frame, resolved against its defaults, with its byte range.
struct Run {
    start: usize,
    end: usize,
    font: usize,
    size: f32,
    italic: bool,
    letter_spacing: f32,
}

/// A frame of S2's corpus: its name, text and runs.
struct Frame {
    name: String,
    text: String,
    runs: Vec<Run>,
}

impl Frame {
    /// A frame of `frames.json`, its runs resolved as S2's `Element::resolved_runs`
    /// resolves them.
    fn from_json(value: &Value) -> Self {
        let name = value["name"].as_str().expect("name").to_owned();
        let text = value["text"].as_str().expect("text").to_owned();
        let defaults = &value["defaults"];
        let field =
            |style: &Value, key: &str| style.get(key).or_else(|| defaults.get(key)).cloned();
        let resolve = |start: usize, end: usize, style: &Value| Run {
            start,
            end,
            font: field(style, "font").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
            size: field(style, "size")
                .and_then(|v| v.as_f64())
                .unwrap_or(4000.0) as f32,
            italic: field(style, "italic")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            letter_spacing: field(style, "letterSpacing")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0) as f32,
        };
        let listed = value["runs"].as_array().expect("runs");
        let runs = if listed.is_empty() {
            vec![resolve(0, text.len(), &Value::Null)]
        } else {
            let mut at = 0;
            listed
                .iter()
                .map(|run| {
                    let len = run["text"].as_str().expect("run text").len();
                    let resolved = resolve(at, at + len, run);
                    at += len;
                    resolved
                })
                .collect()
        };
        assert_eq!(
            runs.last().map(|run| run.end),
            Some(text.len()),
            "{name}: the runs cover the text"
        );
        Self { name, text, runs }
    }

    /// A frame of one run.
    fn plain(text: &str, font: usize, size: f32) -> Self {
        let runs = vec![Run {
            start: 0,
            end: text.len(),
            font,
            size,
            italic: false,
            letter_spacing: 0.0,
        }];
        Self {
            name: text.to_owned(),
            text: text.to_owned(),
            runs,
        }
    }

    /// The paragraphs, split at line feeds, as byte ranges.
    fn paragraphs(&self) -> Vec<(usize, usize)> {
        let mut start = 0;
        self.text
            .split('\n')
            .map(|part| {
                let range = (start, start + part.len());
                start += part.len() + 1;
                range
            })
            .collect()
    }

    /// The run that holds the byte at `at`.
    fn run_at(&self, at: usize) -> &Run {
        self.runs
            .iter()
            .find(|run| run.start <= at && at < run.end)
            .expect("a run holds every byte")
    }
}

/// The two faces in a font collection of their own, without system fonts.
struct Typesetter {
    fonts: FontContext,
    layouts: LayoutContext<()>,
}

impl Typesetter {
    fn new() -> Self {
        let mut fonts = FontContext {
            collection: Collection::new(CollectionOptions {
                shared: false,
                system_fonts: false,
            }),
            source_cache: SourceCache::default(),
        };
        for face in ["dejavu-sans-400.ttf", "dejavu-sans-700.ttf"] {
            let path = format!("{}/tests/soft_hyphen/{face}", env!("CARGO_MANIFEST_DIR"));
            let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
            let added = fonts
                .collection
                .register_fonts(Blob::new(Arc::new(bytes)), None);
            assert_eq!(added.len(), 1, "{face} is one family");
        }
        Self {
            fonts,
            layouts: LayoutContext::new(),
        }
    }

    /// One layout per paragraph of `frame`, broken at `width` micrometres.
    fn lay_out(
        &mut self,
        frame: &Frame,
        width: Option<f32>,
        wrap: OverflowWrap,
    ) -> Vec<(usize, Layout<()>)> {
        frame
            .paragraphs()
            .into_iter()
            .map(|(start, end)| {
                let text = &frame.text[start..end];
                let mut builder = self
                    .layouts
                    .ranged_builder(&mut self.fonts, text, 1.0, false);
                builder.push_default(StyleProperty::FontFamily(FontFamily::named(FAMILY)));
                builder.push_default(StyleProperty::FontSize(
                    frame.run_at(start.min(frame.text.len() - 1)).size,
                ));
                builder.push_default(StyleProperty::OverflowWrap(wrap));
                for run in &frame.runs {
                    let (from, to) = (run.start.max(start), run.end.min(end));
                    if from >= to {
                        continue;
                    }
                    let range = from - start..to - start;
                    builder.push(StyleProperty::FontSize(run.size), range.clone());
                    builder.push(
                        StyleProperty::FontWeight(FontWeight::new(WEIGHTS[run.font])),
                        range.clone(),
                    );
                    if run.italic {
                        builder.push(StyleProperty::FontStyle(FontStyle::Italic), range.clone());
                    }
                    if run.letter_spacing != 0.0 {
                        builder.push(StyleProperty::LetterSpacing(run.letter_spacing), range);
                    }
                }
                let mut layout = builder.build(text);
                layout.break_all_lines(width);
                (start, layout)
            })
            .collect()
    }

    /// The width of `text` set on one line in one face.
    fn width(&mut self, text: &str, font: usize, size: f32) -> f32 {
        let layouts = self.lay_out(&Frame::plain(text, font, size), None, OverflowWrap::Normal);
        layouts[0].1.width()
    }

    /// The glyph parley shapes for U+2010 HYPHEN in a face.
    fn hyphen(&mut self, font: usize) -> u32 {
        let layouts = self.lay_out(
            &Frame::plain("\u{2010}", font, 4000.0),
            None,
            OverflowWrap::Normal,
        );
        let line = layouts[0].1.get(0).expect("one line");
        last_glyph(&line).expect("U+2010 has a glyph")
    }
}

/// The last glyph of a line, in visual order (the corpus is left to right).
fn last_glyph(line: &parley::Line<'_, ()>) -> Option<u32> {
    line.items()
        .filter_map(|item| match item {
            PositionedLayoutItem::GlyphRun(run) => {
                run.positioned_glyphs().last().map(|glyph| glyph.id)
            }
            PositionedLayoutItem::InlineBox(_) => None,
        })
        .last()
}

/// The width a line takes in its box: its advance without trailing spaces.
fn line_width(line: &parley::Line<'_, ()>) -> f32 {
    let metrics = line.metrics();
    metrics.advance - metrics.hanging_advance
}

/// The lines of one paragraph, as (text, width, last glyph).
fn lines(text: &str, layout: &Layout<()>) -> Vec<(String, f32, Option<u32>)> {
    layout
        .lines()
        .map(|line| {
            (
                text[line.text_range()].to_owned(),
                line_width(&line),
                last_glyph(&line),
            )
        })
        .collect()
}

/// linebender/parley#999: a line that breaks at a soft hyphen ends with the
/// face's hyphen, and the breaker counts the hyphen's width, both where it
/// takes the break and where it does not.
#[test]
fn a_soft_hyphen_at_a_line_end_draws_a_hyphen_and_counts_its_width() {
    let mut typesetter = Typesetter::new();
    let size = 4200.0;
    let hyphen = typesetter.hyphen(0);
    let soft = typesetter.width("soft", 0, size);
    let hyphen_width = typesetter.width("\u{2010}", 0, size);
    assert!(hyphen_width > 0.0);

    // "soft" and its hyphen fit, "softhyphen" does not: the line breaks at the
    // soft hyphen, draws the hyphen after "soft" and is as wide as both.
    let box_width = soft + hyphen_width + 0.1;
    let text = "soft\u{AD}hyphen";
    let layouts = typesetter.lay_out(
        &Frame::plain(text, 0, size),
        Some(box_width),
        OverflowWrap::Normal,
    );
    let laid = lines(text, &layouts[0].1);
    assert_eq!(laid.len(), 2, "{laid:?}");
    let (first, width, last) = &laid[0];
    assert_eq!(first, "soft\u{AD}");
    assert_eq!(
        *last,
        Some(hyphen),
        "the line ends with the hyphen, glyph {hyphen}: {laid:?}"
    );
    assert!(
        (width - (soft + hyphen_width)).abs() <= TOLERANCE,
        "the line is {width} wide, \"soft\" and the hyphen {}",
        soft + hyphen_width
    );
    assert!(*width <= box_width);

    // "a soft" fits and "a soft" with the hyphen does not: the hyphen counts,
    // so the line breaks at the space instead of passing the box.
    let a_soft = typesetter.width("a soft", 0, size);
    let box_width = a_soft + hyphen_width / 2.0;
    let text = "a soft\u{AD}hyphen";
    let layouts = typesetter.lay_out(
        &Frame::plain(text, 0, size),
        Some(box_width),
        OverflowWrap::Normal,
    );
    let laid = lines(text, &layouts[0].1);
    assert_eq!(laid[0].0, "a ", "{laid:?}");
    let soft_break = laid
        .iter()
        .find(|(text, ..)| text.ends_with(SHY))
        .expect("a break at the soft hyphen");
    assert_eq!(soft_break.2, Some(hyphen), "{laid:?}");
    assert!(soft_break.1 <= box_width, "{laid:?} in {box_width}");
}

/// The fork's fix, on spike S2's narrow-box corpus at box widths of 8 to 17 mm
/// by 0.25 mm, where #999 alone lets a line whose one break opportunity is a
/// soft hyphen pass its box by the hyphen: every line that breaks at a soft
/// hyphen ends with the hyphen of the soft hyphen's face, and no line passes
/// its box, except in `start-and-double`, whose two soft hyphens in a row
/// still pass it at 8 to 11 mm (S2, `data/shy-firstopp.txt`). E4-09 collapses
/// such pairs before layout.
#[test]
fn soft_hyphen_lines_stay_in_narrow_boxes() {
    let mut typesetter = Typesetter::new();
    let hyphens = [typesetter.hyphen(0), typesetter.hyphen(1)];
    let path = format!(
        "{}/tests/soft_hyphen/frames.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let corpus: Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("frames.json")).expect("JSON");
    let frames: Vec<Frame> = corpus
        .as_array()
        .expect("an array")
        .iter()
        .map(Frame::from_json)
        .collect();
    assert_eq!(frames.len(), 33);

    let mut soft_lines = 0;
    let mut lines_laid = 0;
    let mut failures = Vec::new();
    for frame in &frames {
        for step in 0..=36 {
            let box_width = 8000.0 + step as f32 * 250.0;
            for (start, layout) in
                typesetter.lay_out(frame, Some(box_width), OverflowWrap::Anywhere)
            {
                let paragraph = layout.len();
                for (index, line) in layout.lines().enumerate() {
                    lines_laid += 1;
                    let range = line.text_range();
                    let text = &frame.text[start + range.start..start + range.end];
                    let width = line_width(&line);
                    let at = |what: &str| {
                        format!(
                            "{} at {} mm: {:?} {what}",
                            frame.name,
                            box_width / 1000.0,
                            text
                        )
                    };
                    if index + 1 < paragraph && text.ends_with(SHY) {
                        soft_lines += 1;
                        let expected =
                            hyphens[frame.run_at(start + range.end - SHY.len_utf8()).font];
                        let last = last_glyph(&line);
                        if last != Some(expected) {
                            failures.push(at(&format!(
                                "ends with glyph {last:?}, not the hyphen {expected}"
                            )));
                        }
                    }
                    let residual = frame.name == "start-and-double" && box_width <= 11_000.0;
                    if width > box_width + TOLERANCE && !residual {
                        failures.push(at(&format!("is {width} um wide")));
                    }
                }
            }
        }
    }
    assert!(
        soft_lines > 30_000,
        "{soft_lines} lines break at a soft hyphen"
    );
    assert!(
        failures.is_empty(),
        "{} failures in {lines_laid} lines ({soft_lines} at a soft hyphen), the first: {:#?}",
        failures.len(),
        &failures[..failures.len().min(12)]
    );
}
