// SPDX-License-Identifier: AGPL-3.0-or-later
//! The text frames of story E4-10, `mb_studio_render::layout::layout_frame`,
//! on the MakersBrain fork of parley: every overflow mode at every vertical
//! alignment against the frame fixture, insets, the content box clamped at
//! 0, the lines a frame keeps, shrink-to-fit's search and its fixed-scale
//! fallback, auto-height, overflow, the cache, and a 5,000-word story shrunk
//! into an A6 frame.
//!
//! The faces are the subsets of DejaVu Sans in `fixtures/layout/fonts/`, and
//! the frames those of `fixtures/layout/frames/document.json` (that folder's
//! README). The crate archive, which cannot build `text-layout`, leaves this
//! file and the fixtures out.
//!
//! `UPDATE_LAYOUT=1 cargo test -p mb-studio-render --features text-layout
//! --test layout_frame` rewrites `fixtures/layout/frames/layouts.json`.
//! The timing of the 5,000-word story is checked in a release build:
//! `cargo test -p mb-studio-render --features text-layout --release --test
//! layout_frame -- --nocapture five_thousand`.
use std::time::Instant;

use mb_studio_render::layout::{
    FontSources, FrameContext, FrameLayout, LayoutErrorCode, LayoutRequest, MAX_SHRINK_LAYOUTS,
    Overflow, TextEngine, TextFrame, VerticalAlign, layout_frame,
};
use mb_studio_render::model::{
    Container, DocumentLimits, Element, Font, Story, StudioDocument, validate_value,
};
use mb_studio_render::store::{ResourceStore, sha256_hex};
use serde_json::{Value, json};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/layout");

/// A document's fonts and the store that holds their bytes.
struct Fonts {
    fonts: Vec<Font>,
    store: ResourceStore,
}

impl Fonts {
    /// `f400` and `f700`, DejaVu Sans Book and Bold, as the fixture
    /// document names them.
    fn dejavu() -> Self {
        let mut store = ResourceStore::new();
        let mut fonts = Vec::new();
        for (id, file, weight) in [
            ("f400", "dejavu-sans-400.ttf", 400),
            ("f700", "dejavu-sans-700.ttf", 700),
        ] {
            let bytes = std::fs::read(format!("{FIXTURES}/fonts/{file}")).expect("a face");
            let sha256 = sha256_hex(&bytes);
            store
                .put(&sha256, "font/ttf", bytes)
                .expect("the store takes the face");
            fonts.push(
                serde_json::from_value(json!({
                    "id": id, "family": "DejaVu Sans", "weight": weight, "style": "normal",
                    "source": { "resource": sha256 },
                }))
                .expect("a font"),
            );
        }
        Self { fonts, store }
    }

    fn sources(&self) -> FontSources<'_> {
        FontSources {
            store: Some(&self.store),
            resources: &[],
        }
    }

    /// `story` laid out in `frame` by `engine`, at the fixed `scale` if any.
    fn frame(
        &self,
        engine: &mut TextEngine,
        frame: &TextFrame,
        story: &Story,
        scale: Option<u16>,
    ) -> FrameLayout {
        self.try_frame(engine, frame, story, scale)
            .expect("the frame lays out")
    }

    fn try_frame(
        &self,
        engine: &mut TextEngine,
        frame: &TextFrame,
        story: &Story,
        scale: Option<u16>,
    ) -> Result<FrameLayout, mb_studio_render::layout::LayoutError> {
        layout_frame(
            frame,
            story,
            &self.fonts,
            &mut FrameContext {
                engine,
                sources: self.sources(),
                scale,
                dpi: None,
            },
        )
    }
}

/// A story in `f400` at 4 mm unless `defaults` say otherwise, with `runs`
/// when not `null`.
fn story(defaults: Value, text: &str, runs: Value) -> Story {
    let mut merged = json!({ "font": "f400", "size": 4000 });
    for (key, value) in defaults.as_object().expect("defaults") {
        merged[key] = value.clone();
    }
    let mut story = json!({ "id": "story", "defaults": merged, "text": text });
    if !runs.is_null() {
        story["runs"] = runs;
    }
    serde_json::from_value(story).expect("a story")
}

fn frame(width: u64, height: u64, inset: u64, overflow: Overflow) -> TextFrame {
    TextFrame {
        width,
        height,
        inset,
        overflow,
        vertical_align: VerticalAlign::Top,
    }
}

const WRAP: &str =
    "Speckled stoneware mug, wheel thrown and fired to cone 6 with a matte white glaze.";
const LINES: &str = "Speckled mug\nStoneware, 350 ml\nCone 6, matte white glaze";

fn document() -> StudioDocument {
    let text =
        std::fs::read_to_string(format!("{FIXTURES}/frames/document.json")).expect("the document");
    validate_value(
        serde_json::from_str(&text).expect("JSON"),
        Container::Package,
        &DocumentLimits::default(),
    )
    .unwrap_or_else(|errors| panic!("{errors:?}"))
}

fn overflow_name(overflow: Overflow) -> &'static str {
    match overflow {
        Overflow::NoWrap => "no-wrap",
        Overflow::WordWrap => "word-wrap",
        Overflow::Clip => "clip",
        Overflow::ShrinkToFit => "shrink-to-fit",
        Overflow::AutoHeight => "auto-height",
    }
}

fn align_name(align: VerticalAlign) -> &'static str {
    match align {
        VerticalAlign::Top => "top",
        VerticalAlign::Middle => "middle",
        VerticalAlign::Bottom => "bottom",
    }
}

/// A frame's layout as `fixtures/layout/frames/layouts.json` holds it.
fn record(id: &str, frame: &TextFrame, laid: &FrameLayout) -> Value {
    let metrics = laid.metrics();
    let lines: Vec<Value> = laid
        .story
        .lines()
        .enumerate()
        .map(|(index, (paragraph, line))| {
            let text = line.text.offset_by(paragraph.start);
            json!({
                "text": [text.start.utf16, text.end.utf16],
                "kept": index < laid.kept,
                "x": line.x,
                "baseline": laid.baseline(paragraph, line),
                "height": line.height,
                "width": line.width,
                "naturalWidth": line.natural_width,
            })
        })
        .collect();
    let mut metrics_json = json!({
        "lines": metrics.lines.iter().map(|line| json!({
            "start": line.text.start.utf16,
            "end": line.text.end.utf16,
            "baseline": line.baseline,
            "width": line.width,
        })).collect::<Vec<_>>(),
        "height": metrics.height,
        "overflows": metrics.overflows,
    });
    if let Some(scale) = metrics.scale {
        metrics_json["scale"] = json!(scale);
    }
    json!({
        "frame": id,
        "overflow": overflow_name(frame.overflow),
        "verticalAlign": align_name(frame.vertical_align),
        "box": [frame.width, frame.height],
        "inset": frame.inset,
        "content": [laid.content.x, laid.content.y, laid.content.width, laid.content.height],
        "top": laid.top,
        "frameHeight": laid.frame_height,
        "clipped": laid.clipped,
        "kept": laid.kept,
        "dropped": laid.dropped(),
        "layouts": laid.layouts,
        "metrics": metrics_json,
        "lines": lines,
    })
}

/// Acceptance criterion 1: each overflow mode at each vertical alignment,
/// and the frames with an inset, keep the layouts
/// `fixtures/layout/frames/layouts.json` holds; story E4-12 draws the same
/// frames in the scene (the folder's README).
#[test]
fn every_overflow_mode_and_vertical_alignment_keeps_its_frame_layout() {
    let fonts = Fonts::dejavu();
    let document = document();
    let page = &document.pages[0];
    let mut engine = TextEngine::new();
    let mut records = Vec::new();
    let mut seen = Vec::new();
    for element in &page.elements {
        let Element::Text { id, story, .. } = element else {
            panic!("only text frames");
        };
        let frame = TextFrame::of(element).expect("a text frame");
        let story = document
            .stories
            .iter()
            .find(|candidate| candidate.id.as_str() == story.as_str())
            .expect("the frame's story");
        let laid = layout_frame(
            &frame,
            story,
            &document.fonts,
            &mut FrameContext {
                engine: &mut engine,
                sources: fonts.sources(),
                scale: None,
                dpi: None,
            },
        )
        .expect("the frame lays out");
        seen.push((frame.overflow, frame.vertical_align));
        records.push(record(id.as_str(), &frame, &laid).to_string());
    }
    for overflow in [
        Overflow::NoWrap,
        Overflow::WordWrap,
        Overflow::Clip,
        Overflow::ShrinkToFit,
        Overflow::AutoHeight,
    ] {
        for align in [
            VerticalAlign::Top,
            VerticalAlign::Middle,
            VerticalAlign::Bottom,
        ] {
            assert!(seen.contains(&(overflow, align)), "{overflow:?} {align:?}");
        }
    }
    let written = format!("[\n{}\n]\n", records.join(",\n"));
    let path = format!("{FIXTURES}/frames/layouts.json");
    if std::env::var_os("UPDATE_LAYOUT").is_some() {
        std::fs::write(&path, &written).expect("write the fixture");
    }
    assert!(
        std::fs::read_to_string(&path).expect("the fixture") == written,
        "fixtures/layout/frames/layouts.json differs from this layout; rerun with \
         UPDATE_LAYOUT=1 and review the change"
    );
}

/// Acceptance criterion 3: a frame with an inset lays out at its width less
/// both insets: its lines are those of a frame that size without one, in a
/// content box moved by the inset, in every overflow mode.
#[test]
fn a_frame_with_an_inset_lays_out_at_its_width_less_both_insets() {
    let fonts = Fonts::dejavu();
    let mut engine = TextEngine::new();
    let wrap = story(json!({ "align": "justify" }), WRAP, Value::Null);
    let lines = story(
        json!({ "align": "center", "lineHeight": 1100 }),
        LINES,
        Value::Null,
    );
    for (overflow, story) in [
        (Overflow::NoWrap, &lines),
        (Overflow::WordWrap, &wrap),
        (Overflow::Clip, &lines),
        (Overflow::ShrinkToFit, &lines),
        (Overflow::AutoHeight, &wrap),
    ] {
        for align in [
            VerticalAlign::Top,
            VerticalAlign::Middle,
            VerticalAlign::Bottom,
        ] {
            let inset = 2_500;
            let with = TextFrame {
                vertical_align: align,
                ..frame(40_000 + 2 * inset, 13_000 + 2 * inset, inset, overflow)
            };
            let without = TextFrame {
                vertical_align: align,
                ..frame(40_000, 13_000, 0, overflow)
            };
            let a = fonts.frame(&mut engine, &with, story, None);
            let b = fonts.frame(&mut engine, &without, story, None);
            let at = format!("{overflow:?} {align:?}");
            assert_eq!(a.content.width, 40_000.0, "{at}");
            assert_eq!((a.content.x, a.content.y), (2_500.0, 2_500.0), "{at}");
            assert_eq!((b.content.x, b.content.y), (0.0, 0.0), "{at}");
            assert_eq!(a.content.height, b.content.height, "{at}");
            assert_eq!(
                (&a.story.paragraphs, a.story.height),
                (&b.story.paragraphs, b.story.height),
                "{at}"
            );
            assert_eq!((a.top, a.kept, a.scale), (b.top, b.kept, b.scale), "{at}");
            assert_eq!(a.metrics().lines, b.metrics().lines, "{at}");
            assert_eq!(a.height, b.height + 5_000.0, "{at}");
            if overflow == Overflow::AutoHeight {
                assert_eq!(a.frame_height, b.frame_height + 5_000.0, "{at}");
            } else {
                assert_eq!(a.frame_height, 18_000.0, "{at}");
            }
        }
    }
}

/// The E4-09 amendment for E4-14: an inset that meets in the frame's middle
/// clamps the content box at 0, so the layout lays out at width 0 rather than
/// failing with `layout.out_of_range`, which only a negative width reaches.
#[test]
fn an_inset_past_the_middle_clamps_the_content_box_at_zero() {
    let fonts = Fonts::dejavu();
    let mut engine = TextEngine::new();
    let story = story(json!({}), "Mug", Value::Null);
    for overflow in [
        Overflow::NoWrap,
        Overflow::WordWrap,
        Overflow::Clip,
        Overflow::ShrinkToFit,
        Overflow::AutoHeight,
    ] {
        let laid = fonts.frame(
            &mut engine,
            &frame(6_000, 10_000, 4_000, overflow),
            &story,
            None,
        );
        assert_eq!(laid.content.width, 0.0, "{overflow:?}");
        assert_eq!((laid.content.x, laid.content.y), (4_000.0, 4_000.0));
        // Every letter is wider than the box: cut where the frame clips,
        // drawn past it where it grows.
        assert_eq!(
            laid.overflows,
            overflow != Overflow::AutoHeight,
            "{overflow:?}"
        );
        match overflow {
            // Wrapped at width 0, each letter is a line.
            Overflow::WordWrap | Overflow::AutoHeight => {
                assert_eq!(laid.story.lines().count(), 3, "{overflow:?}");
            }
            _ => assert_eq!(laid.story.lines().count(), 1, "{overflow:?}"),
        }
        match overflow {
            Overflow::AutoHeight => {
                assert_eq!(laid.kept, 3);
                assert_eq!(laid.content.height, laid.story.height);
                assert_eq!(laid.frame_height, laid.story.height + 8_000.0);
            }
            _ => {
                // 10 mm less twice 4 mm.
                assert_eq!(laid.content.height, 2_000.0, "{overflow:?}");
                assert_eq!(laid.kept, 1, "{overflow:?}");
            }
        }
        if overflow == Overflow::ShrinkToFit {
            // Nothing fits a box with no room: the smallest scale.
            assert_eq!(laid.scale, Some(1));
        }
    }
    // An inset past both middles clamps the height too.
    let laid = fonts.frame(
        &mut engine,
        &frame(6_000, 6_000, 4_000, Overflow::Clip),
        &story,
        None,
    );
    assert_eq!((laid.content.width, laid.content.height), (0.0, 0.0));
    assert_eq!(laid.kept, 1);
    assert_eq!(laid.top, 0.0);
    let laid = fonts.frame(
        &mut engine,
        &TextFrame {
            vertical_align: VerticalAlign::Bottom,
            ..frame(6_000, 6_000, 4_000, Overflow::Clip)
        },
        &story,
        None,
    );
    assert_eq!(laid.top, -laid.story.height);

    // The layout itself still refuses a negative width.
    let request = LayoutRequest {
        story: &story,
        fonts: &fonts.fonts,
        sources: fonts.sources(),
        width: -1.0,
        wrap: true,
        scale: 1.0,
    };
    assert_eq!(
        engine.lay_out(&request).expect_err("a negative width").code,
        LayoutErrorCode::OutOfRange
    );
}

/// Story E4-10 task 2: a frame that clips keeps its first line and each
/// after it whose baseline is in the content box, as v5 keeps them, and its
/// vertical alignment places the kept lines.
#[test]
fn a_frame_keeps_the_lines_whose_baseline_is_inside_and_places_them() {
    let fonts = Fonts::dejavu();
    let mut engine = TextEngine::new();
    let wrap = story(json!({}), WRAP, Value::Null);
    for overflow in [Overflow::WordWrap, Overflow::NoWrap, Overflow::Clip] {
        let story = if overflow == Overflow::WordWrap {
            wrap.clone()
        } else {
            story(json!({ "lineHeight": 1300 }), LINES, Value::Null)
        };
        for height in [1_000u64, 4_000, 7_999, 8_000, 8_001, 15_000, 40_000] {
            for align in [
                VerticalAlign::Top,
                VerticalAlign::Middle,
                VerticalAlign::Bottom,
            ] {
                let frame = TextFrame {
                    vertical_align: align,
                    ..frame(36_000, height, 0, overflow)
                };
                let laid = fonts.frame(&mut engine, &frame, &story, None);
                let at = format!("{overflow:?} {height} {align:?}");
                let all: Vec<_> = laid.story.lines().collect();
                let expected = 1 + all[1..]
                    .iter()
                    .take_while(|(paragraph, line)| paragraph.top + line.baseline <= height as f32)
                    .count();
                assert_eq!(laid.kept, expected, "{at}");
                assert!(laid.clipped, "{at}");
                assert_eq!(
                    laid.overflows,
                    laid.dropped() > 0
                        || laid.lines().any(|(_, line)| line.natural_width > 36_000.0),
                    "{at}"
                );
                let bottom = all
                    .get(laid.kept)
                    .map_or(laid.story.height, |(paragraph, line)| {
                        paragraph.top + line.top
                    });
                let room = height as f32 - bottom;
                assert_eq!(
                    laid.top,
                    match align {
                        VerticalAlign::Top => 0.0,
                        VerticalAlign::Middle => room / 2.0,
                        VerticalAlign::Bottom => room,
                    },
                    "{at}"
                );
                let metrics = laid.metrics();
                assert_eq!(metrics.lines.len(), laid.kept, "{at}");
                for (line, (paragraph, laid_line)) in metrics.lines.iter().zip(&all) {
                    assert_eq!(line.baseline, laid.top + paragraph.top + laid_line.baseline);
                }
            }
        }
    }
}

/// Does `story` fit a content box `width` by `height` at `permille`, by
/// decision 16 of the E4 stories? Every line is as narrow as the box, no
/// line after the first has its baseline below it, and the text, from the
/// top of the first line's text to the lowest bottom of a line's text, is as
/// short as it, a line's text being its largest size tall and centred in its
/// line box. Laid out at that scale by the fixed-scale fallback, which the
/// search's own layouts agree with, and read from the lines it reads back.
fn fits_at(
    fonts: &Fonts,
    engine: &mut TextEngine,
    story: &Story,
    width: u64,
    height: u64,
    permille: u16,
) -> bool {
    let laid = fonts.frame(
        engine,
        &frame(width, height, 0, Overflow::ShrinkToFit),
        story,
        Some(permille),
    );
    let (width, height) = (width as f32, height as f32);
    let mut text_top = None;
    let mut text_bottom = 0.0f32;
    for (index, (paragraph, line)) in laid.story.lines().enumerate() {
        let layout = &paragraph.layout;
        let size = if line.clusters.is_empty() {
            layout.spans[0].size
        } else {
            layout.clusters[line.clusters.start as usize..line.clusters.end as usize]
                .iter()
                .map(|cluster| layout.spans[cluster.span as usize].size)
                .fold(0.0, f32::max)
        };
        if line.natural_width > width || (index > 0 && paragraph.top + line.baseline > height) {
            return false;
        }
        text_top.get_or_insert(paragraph.top + (line.height - size) / 2.0);
        text_bottom = text_bottom.max(paragraph.top + (line.top + (line.height + size) / 2.0));
    }
    text_bottom - text_top.unwrap_or(0.0) <= height
}

/// The shrink-to-fit stories the search is checked on: one line, three
/// paragraphs with runs of three sizes and letter spacing, a word longer
/// than any box, and S2's 45 shrink-to-fit frames.
fn shrink_cases() -> Vec<(String, Story, u64, u64)> {
    let mut cases = vec![
        (
            "one line".to_owned(),
            story(
                json!({ "lineHeight": 1100 }),
                "Speckled stoneware mug",
                Value::Null,
            ),
            30_000,
            8_000,
        ),
        (
            "runs".to_owned(),
            story(
                json!({ "lineHeight": 1200, "letterSpacing": 120 }),
                LINES,
                json!([
                    { "text": "Speckled mug", "font": "f700", "size": 9000 },
                    { "text": "\nStoneware, 350 ml\n", "size": 3000 },
                    { "text": "Cone 6, matte white glaze", "size": 4200, "letterSpacing": 0 },
                ]),
            ),
            41_000,
            12_000,
        ),
        (
            "height binds".to_owned(),
            story(json!({}), "a\nb\nc\nd\ne\nf\ng\nh", Value::Null),
            100_000,
            10_000,
        ),
        (
            "a long word".to_owned(),
            story(json!({ "size": 20_000 }), &"m".repeat(400), Value::Null),
            5_000,
            30_000,
        ),
    ];
    let text = std::fs::read_to_string(format!("{FIXTURES}/s2/frames-200.json")).expect("S2");
    let frames: Value = serde_json::from_str(&text).expect("JSON");
    for frame in frames.as_array().expect("frames") {
        if frame["overflow"] != "shrink-to-fit" {
            continue;
        }
        let defaults = &frame["defaults"];
        cases.push((
            frame["name"].as_str().expect("name").to_owned(),
            story(
                json!({
                    "font": if defaults["font"] == 1 { "f700" } else { "f400" },
                    "size": defaults["size"], "align": defaults["align"],
                    "lineHeight": defaults["lineHeight"],
                }),
                frame["text"].as_str().expect("text"),
                Value::Null,
            ),
            frame["width"].as_u64().expect("width"),
            frame["height"].as_u64().expect("height"),
        ));
    }
    cases
}

/// Story E4-10 task 3: shrink-to-fit finds the largest permille, at most
/// 1000, at which the story fits the box (`fits_at`), in at most 11
/// layouts, and reports it; the story is shrunk only when it does not fit
/// at 1000.
#[test]
fn shrink_to_fit_finds_the_largest_scale_that_fits_in_at_most_11_layouts() {
    let fonts = Fonts::dejavu();
    let mut engine = TextEngine::new();
    let mut shrunk = 0;
    for (name, story, width, height) in shrink_cases() {
        let laid = fonts.frame(
            &mut engine,
            &frame(width, height, 0, Overflow::ShrinkToFit),
            &story,
            None,
        );
        let permille = laid.scale.expect("a scale");
        assert!((1..=1000).contains(&permille), "{name}");
        assert!(
            laid.layouts <= MAX_SHRINK_LAYOUTS,
            "{name}: {}",
            laid.layouts
        );
        let fits = fits_at(&fonts, &mut engine, &story, width, height, permille);
        if permille == 1000 {
            assert!(fits, "{name}");
            assert_eq!(laid.layouts, 1, "{name}");
            assert!(!laid.overflows, "{name}");
        } else {
            shrunk += 1;
            assert!(laid.overflows, "{name}");
            assert!(
                !fits_at(&fonts, &mut engine, &story, width, height, permille + 1),
                "{name}: {} fits",
                permille + 1
            );
            if permille > 1 {
                assert!(fits, "{name} at {permille}");
                assert_eq!(laid.dropped(), 0, "{name}");
            }
        }
        // One line per paragraph.
        assert_eq!(
            laid.story.lines().count(),
            story.text.split('\n').count(),
            "{name}"
        );
        // Every run's size is scaled alike, and letter spacing is not.
        for paragraph in &laid.story.paragraphs {
            for span in &paragraph.layout.spans {
                assert!(span.size > 0.0, "{name}");
            }
        }
    }
    assert!(shrunk >= 27, "{shrunk} stories shrunk");

    // The runs case scales each run's size by the scale.
    let (_, runs, width, height) = shrink_cases().swap_remove(1);
    let laid = fonts.frame(
        &mut engine,
        &frame(width, height, 0, Overflow::ShrinkToFit),
        &runs,
        None,
    );
    let scale = f32::from(laid.scale.expect("a scale")) / 1000.0;
    let sizes: Vec<f32> = laid
        .story
        .paragraphs
        .iter()
        .flat_map(|paragraph| paragraph.layout.spans.iter().map(|span| span.size))
        .collect();
    assert_eq!(sizes[0], 9000.0 * scale);
    assert!(sizes.contains(&(3000.0 * scale)) && sizes.contains(&(4200.0 * scale)));
    let spacing: Vec<f32> = laid
        .story
        .paragraphs
        .iter()
        .flat_map(|paragraph| {
            paragraph
                .layout
                .spans
                .iter()
                .map(|span| span.letter_spacing)
        })
        .collect();
    assert!(spacing.contains(&120.0) && spacing.contains(&0.0));
}

/// The search fits the content box, not the frame's box, and a story
/// exactly as tall as its content box, or exactly as wide, fits at 1000.
#[test]
fn shrink_to_fit_fits_the_content_box_and_a_story_exactly_its_size() {
    let fonts = Fonts::dejavu();
    let mut engine = TextEngine::new();
    // Four paragraphs of 4 mm, lines one size apart, are 16 mm tall: a
    // 3 mm inset leaves 14 mm, which binds at 875, as in a frame the size
    // of the content box.
    let four = story(json!({}), "a\nb\nc\nd", Value::Null);
    let inset = fonts.frame(
        &mut engine,
        &frame(100_000, 20_000, 3_000, Overflow::ShrinkToFit),
        &four,
        None,
    );
    let plain = fonts.frame(
        &mut engine,
        &frame(94_000, 14_000, 0, Overflow::ShrinkToFit),
        &four,
        None,
    );
    assert_eq!((inset.scale, plain.scale), (Some(875), Some(875)));
    assert_eq!(inset.story.paragraphs, plain.story.paragraphs);
    assert_eq!(inset.metrics().lines, plain.metrics().lines);
    assert_eq!(inset.height, plain.height + 6_000.0);
    assert_eq!(inset.dropped(), 0);

    // As tall as the box: two lines of 4 mm in 8 mm, one in 4 mm.
    for (text, height) in [("a\nb", 8_000), ("Mug", 4_000)] {
        let laid = fonts.frame(
            &mut engine,
            &frame(100_000, height, 0, Overflow::ShrinkToFit),
            &story(json!({}), text, Value::Null),
            None,
        );
        assert_eq!(laid.story.height, height as f32, "{text:?}");
        assert_eq!(laid.scale, Some(1000), "{text:?}");
        assert_eq!(laid.layouts, 1, "{text:?}");
        assert!(!laid.overflows, "{text:?}");
    }

    // As tall as the box by its text (decision 16): two lines of 4 mm at a
    // line height of 1200 are 9.6 mm of line boxes, but their text runs
    // from the first line's text, 0.4 mm down, to the second's bottom, 9.2
    // mm down: 8.8 mm, which fits 8,800 µm at 1000 and not 8,799.
    let two = story(json!({ "lineHeight": 1200 }), "a\nb", Value::Null);
    let exact = fonts.frame(
        &mut engine,
        &frame(100_000, 8_800, 0, Overflow::ShrinkToFit),
        &two,
        None,
    );
    assert_eq!(exact.story.height, 9_600.0);
    assert_eq!((exact.scale, exact.layouts), (Some(1000), 1));
    assert!(!exact.overflows);
    assert_eq!(exact.dropped(), 0);
    let short = fonts.frame(
        &mut engine,
        &frame(100_000, 8_799, 0, Overflow::ShrinkToFit),
        &two,
        None,
    );
    assert_eq!(short.scale, Some(999));
    assert!(short.overflows);
    assert!(fits_at(&fonts, &mut engine, &two, 100_000, 8_800, 1000));
    assert!(!fits_at(&fonts, &mut engine, &two, 100_000, 8_799, 1000));

    // As wide as the box: an empty story, 0 wide, in a content box that
    // its inset leaves 0 wide.
    let laid = fonts.frame(
        &mut engine,
        &frame(6_000, 20_000, 3_000, Overflow::ShrinkToFit),
        &story(json!({}), "", Value::Null),
        None,
    );
    assert_eq!(laid.content.width, 0.0);
    assert_eq!(laid.scale, Some(1000));
    assert!(!laid.overflows);
}

/// Decision 16: a one-line frame bound by its height keeps the size v5
/// prints a text without runs at and the canvas shows every text at, its
/// size as tall as the box, whatever the line height and the vertical
/// alignment, with runs or without; below a line height of 1000 the size
/// still fits the box.
#[test]
fn a_frame_bound_by_its_height_keeps_the_size_v5_and_the_canvas_give_it() {
    let fonts = Fonts::dejavu();
    let mut engine = TextEngine::new();
    let alignments = [
        VerticalAlign::Top,
        VerticalAlign::Middle,
        VerticalAlign::Bottom,
    ];
    for line_height in [Some(1200), Some(1100), None] {
        let defaults = match line_height {
            Some(permille) => json!({ "lineHeight": permille }),
            None => json!({}),
        };
        for runs in [Value::Null, json!([{ "text": "Mug", "font": "f700" }])] {
            let mug = story(defaults.clone(), "Mug", runs.clone());
            for vertical_align in alignments {
                let laid = fonts.frame(
                    &mut engine,
                    &TextFrame {
                        vertical_align,
                        ..frame(30_000, 4_000, 0, Overflow::ShrinkToFit)
                    },
                    &mug,
                    None,
                );
                let case = format!("{line_height:?}, runs {runs}, {vertical_align:?}");
                assert_eq!(laid.scale, Some(1000), "{case}");
                assert!(!laid.overflows, "{case}");
                assert_eq!(laid.dropped(), 0, "{case}");
                let size = laid.story.paragraphs[0].layout.spans[0].size;
                assert_eq!(size, 4_000.0, "{case}");
            }
        }
    }

    // A 5 mm size at a line height of 600 is 5 mm of text in a 3 mm line
    // box: in a 4 mm box it shrinks to 4 mm, at 800.
    let tight = story(
        json!({ "size": 5000, "lineHeight": 600 }),
        "Mug",
        Value::Null,
    );
    let laid = fonts.frame(
        &mut engine,
        &frame(30_000, 4_000, 0, Overflow::ShrinkToFit),
        &tight,
        None,
    );
    assert_eq!(laid.scale, Some(800));
    assert!(laid.overflows);
    assert_eq!(laid.dropped(), 0);
    assert_eq!(laid.story.paragraphs[0].layout.spans[0].size, 4_000.0);
}

/// Decision 16: at the scale a search finds, no line is dropped, at line
/// heights from 500 to 2000 permille, in boxes that bind on height: a line
/// whose baseline would fall below the box makes the scale too large. At
/// 500, three lines' boxes as tall as the box would leave the last line's
/// baseline about a tenth of the size below it, and the line dropped.
#[test]
fn a_shrink_to_fit_frame_drops_no_line_at_the_scale_it_finds() {
    let fonts = Fonts::dejavu();
    let mut engine = TextEngine::new();
    for line_height in [500, 1000, 1200, 1500, 2000] {
        for (text, width, height) in [(LINES, 200_000, 5_000), ("Mug", 30_000, 3_000)] {
            let tall = story(json!({ "lineHeight": line_height }), text, Value::Null);
            let laid = fonts.frame(
                &mut engine,
                &frame(width, height, 0, Overflow::ShrinkToFit),
                &tall,
                None,
            );
            let case = format!("{text:?} at {line_height}");
            let permille = laid.scale.expect("a scale");
            assert!(permille < 1000, "{case}");
            assert_eq!(laid.dropped(), 0, "{case} at {permille}");
            // Bound by its height: every line is narrower than the box.
            assert!(
                laid.story
                    .lines()
                    .all(|(_, line)| line.natural_width < width as f32),
                "{case}"
            );
            assert!(
                fits_at(&fonts, &mut engine, &tall, width, height, permille),
                "{case}"
            );
            assert!(
                !fits_at(&fonts, &mut engine, &tall, width, height, permille + 1),
                "{case}"
            );
        }
    }
}

/// Story E4-10 task 6: the editor's fallback lays a shrink-to-fit frame out
/// at the scale it gives, in one layout, as the search lays it out at that
/// scale; a scale outside 1 to 1000 is refused, and a frame of another
/// overflow ignores it.
#[test]
fn a_fixed_scale_lays_a_shrink_to_fit_frame_out_once() {
    let fonts = Fonts::dejavu();
    let story = story(json!({ "lineHeight": 1100 }), LINES, Value::Null);
    let shrink = frame(30_000, 10_000, 1_000, Overflow::ShrinkToFit);
    let mut engine = TextEngine::new();
    let searched = fonts.frame(&mut engine, &shrink, &story, None);
    let permille = searched.scale.expect("a scale");
    assert!(searched.layouts > 1);

    let mut cold = TextEngine::new();
    let fixed = fonts.frame(&mut cold, &shrink, &story, Some(permille));
    assert_eq!(fixed.layouts, 1);
    assert_eq!(fixed.story.layouts, 3);
    assert_eq!(cold.counters().layouts, 3);
    assert_eq!(
        fixed,
        FrameLayout {
            layouts: 1,
            story: mb_studio_render::layout::StoryLayout {
                layouts: 3,
                ..searched.story.clone()
            },
            ..searched.clone()
        }
    );

    // While the user types, the frame keeps its scale, overflowing.
    let longer = story_with_text(&story, &format!("{LINES} and a longer line"));
    let typed = fonts.frame(&mut cold, &shrink, &longer, Some(permille));
    assert_eq!((typed.layouts, typed.story.layouts), (1, 1));
    assert_eq!(typed.scale, Some(permille));
    assert!(typed.overflows);
    assert!(
        typed
            .metrics()
            .lines
            .iter()
            .any(|line| line.width > 28_000.0)
    );

    // At 1000, a story that fits does not overflow.
    let short = story_with_text(&story, "Mug");
    let laid = fonts.frame(&mut cold, &shrink, &short, Some(1000));
    assert!(!laid.overflows);

    for out in [0, 1001] {
        assert_eq!(
            fonts
                .try_frame(&mut cold, &shrink, &story, Some(out))
                .expect_err("out of range")
                .code,
            LayoutErrorCode::OutOfRange
        );
    }
    let wrap = frame(30_000, 10_000, 0, Overflow::WordWrap);
    let given = fonts.frame(&mut cold, &wrap, &story, Some(500));
    let plain = fonts.frame(&mut cold, &wrap, &story, None);
    assert_eq!(given.scale, None);
    assert_eq!(given.story.paragraphs, plain.story.paragraphs);
    assert_eq!(given.metrics(), plain.metrics());
}

fn story_with_text(story: &Story, text: &str) -> Story {
    let mut value = serde_json::to_value(story).expect("a story");
    value["text"] = json!(text);
    serde_json::from_value(value).expect("a story")
}

/// Story E4-10 task 4: an auto-height frame keeps every line, is as tall as
/// its story plus both insets, is not clipped, and its alignment has no room
/// to move its lines.
#[test]
fn auto_height_is_the_story_plus_both_insets() {
    let fonts = Fonts::dejavu();
    let mut engine = TextEngine::new();
    let story = story(json!({ "lineHeight": 1250 }), WRAP, Value::Null);
    for height in [1_000, 50_000] {
        for align in [
            VerticalAlign::Top,
            VerticalAlign::Middle,
            VerticalAlign::Bottom,
        ] {
            let laid = fonts.frame(
                &mut engine,
                &TextFrame {
                    vertical_align: align,
                    ..frame(30_000, height, 1_200, Overflow::AutoHeight)
                },
                &story,
                None,
            );
            assert!(laid.story.lines().count() > 3);
            assert_eq!(laid.kept, laid.story.lines().count());
            assert_eq!(laid.top, 0.0);
            assert!(!laid.clipped && !laid.overflows);
            assert_eq!(laid.height, laid.story.height + 2_400.0);
            assert_eq!(laid.frame_height, laid.height);
            assert_eq!(laid.content.height, laid.story.height);
            assert_eq!(laid.metrics().height, laid.height);
            assert_eq!(laid.scale, None);
        }
    }
}

/// Story E4-10 task 5: `overflows` is set when a line is dropped, the story
/// is shrunk, or a frame that clips keeps a line wider than its content box,
/// and only then.
#[test]
fn overflows_when_a_line_is_dropped_or_the_story_shrunk_or_cut() {
    let fonts = Fonts::dejavu();
    let mut engine = TextEngine::new();
    let short = story(json!({}), "Mug", Value::Null);
    let long = story(json!({}), LINES, Value::Null);
    let cases = [
        // (story, frame, overflows)
        (&short, frame(30_000, 10_000, 0, Overflow::NoWrap), false),
        (&short, frame(30_000, 10_000, 0, Overflow::Clip), false),
        (&short, frame(30_000, 10_000, 0, Overflow::WordWrap), false),
        (
            &short,
            frame(30_000, 10_000, 0, Overflow::ShrinkToFit),
            false,
        ),
        (&short, frame(30_000, 1_000, 0, Overflow::AutoHeight), false),
        // Dropped lines.
        (&long, frame(100_000, 6_000, 0, Overflow::NoWrap), true),
        (&long, frame(100_000, 6_000, 0, Overflow::Clip), true),
        // Every line kept, but one cut by the clip.
        (&long, frame(20_000, 20_000, 0, Overflow::NoWrap), true),
        (&long, frame(20_000, 20_000, 0, Overflow::Clip), true),
        // Every line kept and in the box.
        (&long, frame(100_000, 20_000, 0, Overflow::Clip), false),
        // Shrunk.
        (&long, frame(20_000, 20_000, 0, Overflow::ShrinkToFit), true),
        // Wrapped and kept.
        (&long, frame(60_000, 20_000, 0, Overflow::WordWrap), false),
        (&long, frame(20_000, 200_000, 0, Overflow::WordWrap), false),
        (&long, frame(20_000, 6_000, 0, Overflow::WordWrap), true),
        (&long, frame(20_000, 1_000, 0, Overflow::AutoHeight), false),
    ];
    for (story, frame, overflows) in cases {
        let laid = fonts.frame(&mut engine, &frame, story, None);
        assert_eq!(laid.overflows, overflows, "{frame:?}");
        assert_eq!(laid.metrics().overflows, overflows, "{frame:?}");
    }
}

/// A frame laid out again lays nothing out: the cache holds what the search
/// measured at each scale it tried and the layout at the scale it found; and
/// laid out from an empty cache, a frame gives the same layout.
#[test]
fn a_frame_laid_out_again_lays_out_nothing_and_gives_the_same_layout() {
    let fonts = Fonts::dejavu();
    let mut engine = TextEngine::new();
    let cases = shrink_cases();
    let mut first = Vec::new();
    for (_, story, width, height) in &cases {
        first.push(fonts.frame(
            &mut engine,
            &frame(*width, *height, 0, Overflow::ShrinkToFit),
            story,
            None,
        ));
    }
    let before = engine.counters();
    for ((_, story, width, height), first) in cases.iter().zip(&first) {
        let again = fonts.frame(
            &mut engine,
            &frame(*width, *height, 0, Overflow::ShrinkToFit),
            story,
            None,
        );
        assert_eq!(again.story.layouts, 0);
        assert_eq!(
            FrameLayout {
                story: mb_studio_render::layout::StoryLayout {
                    layouts: first.story.layouts,
                    ..again.story.clone()
                },
                ..again
            },
            *first
        );
    }
    assert_eq!(engine.counters().layouts, before.layouts);

    // A keystroke in one paragraph of a frame that shrinks lays out that
    // paragraph alone, at each scale the search tries, and reads it back
    // once.
    let (_, story, width, height) = &cases[1];
    let edited = story_with_text(story, &story.text.replace("350", "355"));
    let mut value = serde_json::to_value(&edited).expect("a story");
    value["runs"][1]["text"] = json!("\nStoneware, 355 ml\n");
    let edited: Story = serde_json::from_value(value).expect("the edited story");
    let before = engine.counters();
    let laid = fonts.frame(
        &mut engine,
        &frame(*width, *height, 0, Overflow::ShrinkToFit),
        &edited,
        None,
    );
    assert_eq!(
        u64::from(laid.story.layouts),
        engine.counters().layouts - before.layouts
    );
    assert!(laid.story.layouts <= laid.layouts + 1);

    // From an empty cache, the same layouts.
    let mut cold = TextEngine::new();
    for ((_, story, width, height), first) in cases.iter().zip(&first) {
        let laid = fonts.frame(
            &mut cold,
            &frame(*width, *height, 0, Overflow::ShrinkToFit),
            story,
            None,
        );
        assert_eq!(laid.scale, first.scale);
        assert_eq!(laid.metrics(), first.metrics());
    }
}

/// What searches measure is kept apart from the paragraph cache: 400
/// searches, which measure some 4,400 paragraphs, more than the cache keeps,
/// leave a layout made before them in it.
#[test]
fn a_search_never_pushes_a_layout_out_of_the_cache() {
    let fonts = Fonts::dejavu();
    let mut engine = TextEngine::new();
    let kept = story(json!({}), WRAP, Value::Null);
    let wrap = frame(30_000, 40_000, 0, Overflow::WordWrap);
    assert_eq!(
        fonts.frame(&mut engine, &wrap, &kept, None).story.layouts,
        1
    );
    let searched = story(json!({}), "Speckled stoneware mug", Value::Null);
    let before = engine.counters().layouts;
    for index in 0..400 {
        let laid = fonts.frame(
            &mut engine,
            &frame(20_000 + index, 4_000, 0, Overflow::ShrinkToFit),
            &searched,
            None,
        );
        assert!(laid.scale.is_some_and(|scale| scale < 1000));
    }
    assert!(engine.counters().layouts - before > 4_096);
    assert!(engine.cached() <= 402);
    assert_eq!(
        fonts.frame(&mut engine, &wrap, &kept, None).story.layouts,
        0
    );
}

/// A 5,000-word story: 50 paragraphs of 100 words from a fixed list, in the
/// faces' characters.
fn five_thousand_words(paragraph: usize) -> String {
    const WORDS: [&str; 36] = [
        "glaze",
        "kiln",
        "cone",
        "stoneware",
        "porcelain",
        "théière",
        "émail",
        "tasse",
        "bol",
        "assiette",
        "the",
        "of",
        "and",
        "a",
        "to",
        "in",
        "is",
        "fired",
        "at",
        "high",
        "temperature",
        "with",
        "matte",
        "finish",
        "handmade",
        "workshop",
        "label",
        "price",
        "small",
        "batch",
        "throwing",
        "wheel",
        "clay",
        "body",
        "speckled",
        "mug",
    ];
    let mut text = String::new();
    let mut seed: u32 = 2026;
    for index in 0..5_000 {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        if index > 0 {
            text.push(if index % paragraph == 0 { '\n' } else { ' ' });
        }
        text.push_str(WORDS[(seed >> 16) as usize % WORDS.len()]);
    }
    text
}

/// Acceptance criterion 2: shrink-to-fit of a 5,000-word story, 50
/// paragraphs of 100 words, into an A6 frame (105 by 148 mm) gives the same
/// scale on two runs, each from an empty engine, and takes under 50 ms
/// natively: the median of five runs is checked in a release build, where
/// the test prints the times. The same words as one paragraph, one line of
/// 33,000 characters that shrinks to 1 permille, are timed and printed but
/// not held to 50 ms: each of the 11 layouts shapes the whole line (the
/// folder's README).
#[test]
fn five_thousand_words_shrink_into_an_a6_frame() {
    let fonts = Fonts::dejavu();
    let a6 = frame(105_000, 148_000, 0, Overflow::ShrinkToFit);
    for paragraph in [100, 5_000] {
        let story = story(
            json!({ "lineHeight": 1200, "align": "justify" }),
            &five_thousand_words(paragraph),
            Value::Null,
        );
        assert_eq!(story.text.split_whitespace().count(), 5_000);
        let mut runs = Vec::new();
        for _ in 0..if cfg!(debug_assertions) { 2 } else { 5 } {
            let mut engine = TextEngine::new();
            let started = Instant::now();
            let laid = fonts.frame(&mut engine, &a6, &story, None);
            let took = started.elapsed();
            assert!(laid.layouts <= MAX_SHRINK_LAYOUTS);
            runs.push((laid.scale, took, laid.layouts, laid.story.layouts));
        }
        let scale = runs[0].0;
        assert!(runs.iter().all(|run| run.0 == scale), "{runs:?}");
        let times: Vec<_> = runs.iter().map(|run| run.1).collect();
        let mut sorted = times.clone();
        sorted.sort();
        let median = sorted[sorted.len() / 2];
        eprintln!(
            "5,000 words in {} paragraphs, A6 shrink-to-fit: scale {:?}, {} layouts, {} \
             paragraph layouts; times in order {times:?}, median {median:?}",
            5_000 / paragraph,
            scale,
            runs[0].2,
            runs[0].3,
        );
        if paragraph == 100 && !cfg!(debug_assertions) {
            assert!(
                median.as_millis() < 50,
                "the median of five runs is {median:?}"
            );
        }
    }
}

/// `TextFrame::of` reads a text element's box, inset, overflow and vertical
/// alignment, with the schema's defaults, and nothing else.
#[test]
fn a_text_frame_is_read_from_its_element() {
    let document = document();
    let elements = &document.pages[0].elements;
    let auto = elements
        .iter()
        .find_map(|element| match element {
            Element::Text { id, .. } if id.as_str() == "auto-height-bottom" => {
                TextFrame::of(element)
            }
            _ => None,
        })
        .expect("the frame");
    assert_eq!(
        auto,
        TextFrame {
            width: 36_000,
            height: 5_000,
            inset: 1_500,
            overflow: Overflow::AutoHeight,
            vertical_align: VerticalAlign::Bottom,
        }
    );
    let defaults: Element = serde_json::from_value(json!({
        "id": "t", "type": "text", "story": "s", "overflow": "clip",
        "transform": { "x": 0, "y": 0, "width": 1000, "height": 2000 },
    }))
    .expect("a text frame");
    assert_eq!(
        TextFrame::of(&defaults),
        Some(TextFrame {
            width: 1000,
            height: 2000,
            inset: 0,
            overflow: Overflow::Clip,
            vertical_align: VerticalAlign::Top,
        })
    );
    let shape: Element = serde_json::from_value(json!({
        "id": "r", "type": "rectangle",
        "transform": { "x": 0, "y": 0, "width": 1000, "height": 2000 },
    }))
    .expect("a rectangle");
    assert_eq!(TextFrame::of(&shape), None);
}

/// The layout's errors come through `layout_frame`, with their font and run,
/// in a story that mixes the bitmap face with an outline face too (story
/// E4-51); such a story without a dpi is `layout.bitmap_no_dpi`, as one all
/// in the bitmap face is (`tests/layout_bitmap.rs`).
#[test]
fn layout_errors_come_through_the_frame() {
    let mut fonts = Fonts::dejavu();
    for (id, source) in [
        ("bitmap", json!({ "builtin": "bitmap-8x8" })),
        ("gone", json!({ "resource": "0".repeat(64) })),
    ] {
        fonts.fonts.push(
            serde_json::from_value(json!({
                "id": id, "family": id, "weight": 400, "style": "normal", "source": source,
            }))
            .expect("a font"),
        );
    }
    let mut engine = TextEngine::new();
    let mixed = story(
        json!({}),
        "Mug, cup",
        json!([{ "text": "Mug, " }, { "text": "cup", "font": "bitmap" }]),
    );
    let gone = story(
        json!({}),
        "Mug, cup!",
        json!([
            { "text": "Mug, " },
            { "text": "cup", "font": "bitmap" },
            { "text": "!", "font": "gone" },
        ]),
    );
    for overflow in [Overflow::WordWrap, Overflow::ShrinkToFit] {
        let frame = frame(10_000, 10_000, 0, overflow);
        let error = fonts
            .try_frame(&mut engine, &frame, &mixed, None)
            .expect_err("no dpi");
        assert_eq!(error.code, LayoutErrorCode::BitmapNoDpi);
        let at = |story: &Story, engine: &mut TextEngine| {
            layout_frame(
                &frame,
                story,
                &fonts.fonts,
                &mut FrameContext {
                    engine,
                    sources: fonts.sources(),
                    scale: None,
                    dpi: Some(203),
                },
            )
        };
        assert!(at(&mixed, &mut engine).is_ok());
        let error = at(&gone, &mut engine).expect_err("a missing face");
        assert_eq!(error.code, LayoutErrorCode::ResourceMissing);
        assert_eq!((error.font, error.run), (Some(3), Some(2)));
    }
}
